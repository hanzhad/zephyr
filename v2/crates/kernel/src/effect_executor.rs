//! Generic playback effect executor and [`MediaEvent`] pump for the Zephyr V2 kernel.
//!
//! Strictly generic over [`OsCommandPort`] and [`StreamResolver`] with zero
//! concrete OS crate dependencies. Tracks a per-[`PlaybackGen`] [`AtomicBool`]
//! cancellation flag so cancelled or superseded resolves never invoke
//! [`OsCommandPort::play`] and stale resolve errors are suppressed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use contracts::common::PlaybackGen;
use contracts::kernel::ClientCommand;
use contracts::provider::{ProviderError, ResolvedStream};
use kernel_playback::PlaybackEffect;
use kernel_ports::{MediaEvent, OsCommandPort, PlaySpec};
use kernel_router::RouterCommand;

/// Pure port for resolving a media identifier into a playable [`ResolvedStream`].
///
/// Implementations should observe `cancel` cooperatively to abort in-flight work.
pub trait StreamResolver: Send + Sync {
    /// Resolves `media_id` into a [`ResolvedStream`], honoring `cancel`.
    fn resolve(&self, media_id: &str, cancel: &AtomicBool) -> Result<ResolvedStream, ProviderError>;
}

/// Maps a backend [`MediaEvent`] into a [`RouterCommand`], returning `None` for
/// high-frequency events (such as position ticks) that do not transition router state.
pub fn map_media_event(event: MediaEvent) -> Option<RouterCommand> {
    match event {
        MediaEvent::Started { gen } => Some(RouterCommand::StreamReady {
            gen: PlaybackGen(gen),
        }),
        MediaEvent::Buffering { gen } => Some(RouterCommand::Buffering {
            gen: PlaybackGen(gen),
        }),
        MediaEvent::Position { .. } => None,
        MediaEvent::Paused { gen } => Some(RouterCommand::Client(ClientCommand::Pause {
            expected_gen: PlaybackGen(gen),
        })),
        MediaEvent::Eof { gen } => Some(RouterCommand::Client(ClientCommand::Stop {
            expected_gen: PlaybackGen(gen),
        })),
        MediaEvent::Error { gen, message } => Some(RouterCommand::StreamFailed {
            gen: PlaybackGen(gen),
            error: message,
        }),
    }
}

fn format_provider_error(err: &ProviderError) -> String {
    match err {
        ProviderError::DrmUnsupported { scheme } => {
            format!("unsupported DRM scheme: {scheme:?}")
        }
        ProviderError::AuthRequired { provider } => {
            format!("authentication required for provider {provider:?}")
        }
        ProviderError::VaultLocked { provider } => {
            format!("vault locked for provider {provider:?}")
        }
        ProviderError::RateLimited {
            retry_after_sec: Some(sec),
        } => format!("provider rate limited; retry after {sec}s"),
        ProviderError::RateLimited {
            retry_after_sec: None,
        } => "provider rate limited".to_owned(),
        ProviderError::Network { message } => format!("provider network error: {message}"),
        ProviderError::NotFound { resource } => format!("stream not found: {resource}"),
    }
}

/// Executes [`PlaybackEffect`] descriptors against an injected [`OsCommandPort`]
/// and [`StreamResolver`], forwarding lifecycle updates back to `KernelRouter`.
pub struct EffectExecutor<Os, R>
where
    Os: OsCommandPort + 'static,
    R: StreamResolver + 'static,
{
    os: Arc<Os>,
    resolver: Arc<R>,
    router_tx: Sender<RouterCommand>,
    cancel_flags: HashMap<PlaybackGen, Arc<AtomicBool>>,
    active_gen: Option<PlaybackGen>,
    workers: Vec<JoinHandle<()>>,
}

impl<Os, R> EffectExecutor<Os, R>
where
    Os: OsCommandPort + 'static,
    R: StreamResolver + 'static,
{
    /// Creates a new [`EffectExecutor`] wired to `os`, `resolver`, and `router_tx`.
    pub fn new(os: Arc<Os>, resolver: Arc<R>, router_tx: Sender<RouterCommand>) -> Self {
        Self {
            os,
            resolver,
            router_tx,
            cancel_flags: HashMap::new(),
            active_gen: None,
            workers: Vec::new(),
        }
    }

    /// Executes a single [`PlaybackEffect`].
    pub fn execute(&mut self, effect: PlaybackEffect) {
        self.reap_finished();
        match effect {
            PlaybackEffect::ResolveAndPlay { media_id, gen } => {
                self.cancel_superseded(gen);
                let cancel = Arc::new(AtomicBool::new(false));
                self.cancel_flags.insert(gen, Arc::clone(&cancel));
                self.active_gen = Some(gen);

                let os = Arc::clone(&self.os);
                let resolver = Arc::clone(&self.resolver);
                let router_tx = self.router_tx.clone();
                let handle = thread::spawn(move || {
                    let result = resolver.resolve(&media_id, &cancel);
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    match result {
                        Ok(resolved) => {
                            if cancel.load(Ordering::Acquire) {
                                return;
                            }
                            let spec = PlaySpec {
                                gen: gen.0,
                                url: resolved.uri,
                                start_position_sec: None,
                                headers: Vec::new(),
                            };
                            if let Err(err) = os.play(spec) {
                                if !cancel.load(Ordering::Acquire) {
                                    let _ = router_tx.send(RouterCommand::StreamFailed {
                                        gen,
                                        error: format!("os play failed: {err:?}"),
                                    });
                                }
                            }
                        }
                        Err(err) => {
                            if cancel.load(Ordering::Acquire) {
                                return;
                            }
                            let _ = router_tx.send(RouterCommand::StreamFailed {
                                gen,
                                error: format_provider_error(&err),
                            });
                        }
                    }
                });
                self.workers.push(handle);
            }
            PlaybackEffect::CancelResolve { gen } => {
                self.cancel_gen(gen);
            }
            PlaybackEffect::StopPlayback {
                gen,
                immediate_ui_only,
            } => {
                if !immediate_ui_only {
                    let _ = self.os.stop(gen.0);
                }
            }
            PlaybackEffect::PausePlayback { gen } => {
                let _ = self.os.pause(gen.0);
            }
            PlaybackEffect::ResumePlayback { gen } => {
                let _ = self.os.resume(gen.0);
            }
            PlaybackEffect::SeekPlayback { gen, position_sec } => {
                let _ = self.os.seek(gen.0, position_sec);
            }
        }
    }

    /// Executes an iterator of [`PlaybackEffect`] descriptors in order.
    pub fn execute_all(&mut self, effects: impl IntoIterator<Item = PlaybackEffect>) {
        for effect in effects {
            self.execute(effect);
        }
    }

    /// Maps a backend [`MediaEvent`] and forwards any resulting [`RouterCommand`].
    pub fn pump_media_event(&self, event: MediaEvent) {
        if let Some(cmd) = map_media_event(event) {
            let _ = self.router_tx.send(cmd);
        }
    }

    /// Joins all spawned resolve worker threads.
    pub fn join_all(&mut self) {
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }

    fn cancel_gen(&mut self, gen: PlaybackGen) {
        if let Some(flag) = self.cancel_flags.remove(&gen) {
            flag.store(true, Ordering::Release);
        }
        if self.active_gen == Some(gen) {
            self.active_gen = None;
        }
    }

    fn cancel_superseded(&mut self, next_gen: PlaybackGen) {
        let superseded: Vec<PlaybackGen> = self
            .cancel_flags
            .keys()
            .copied()
            .filter(|g| *g != next_gen)
            .collect();
        for gen in superseded {
            self.cancel_gen(gen);
        }
    }

    fn reap_finished(&mut self) {
        let mut idx = 0;
        while idx < self.workers.len() {
            if self.workers[idx].is_finished() {
                let handle = self.workers.swap_remove(idx);
                let _ = handle.join();
            } else {
                idx += 1;
            }
        }
    }
}

impl<Os, R> Drop for EffectExecutor<Os, R>
where
    Os: OsCommandPort + 'static,
    R: StreamResolver + 'static,
{
    fn drop(&mut self) {
        for (_, flag) in self.cancel_flags.drain() {
            flag.store(true, Ordering::Release);
        }
        self.active_gen = None;
        self.join_all();
    }
}
