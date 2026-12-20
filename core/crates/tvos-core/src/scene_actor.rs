use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc as std_mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc as tokio_mpsc, oneshot};
use tvos_protocol::{ClientCommand, ImageProvider, PreviewFrame, TouchDeltaFrame, TvOsHostEvent};
use tvos_scene::{HeadlessRenderer, QuickJsHost, SceneEngine, SceneError, SceneGraph};

/// Optional callback invoked on the scene-actor EGL thread before UI compositing
/// (e.g. `mpv_render_context_render` into `(fbo, width, height)`).
pub type VideoFrameRenderHook = Arc<dyn Fn(i32, i32, i32) + Send + Sync>;

pub enum SceneActorMsg {
    LoadBundle {
        path: PathBuf,
        now_ms: i64,
        initial_events: Vec<TvOsHostEvent>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    DispatchEvent {
        event: TvOsHostEvent,
        now_ms: i64,
    },
    ApplyTouchDelta {
        frame: TouchDeltaFrame,
    },
    HideCursor,
    SetVideoFrameHook {
        hook: Option<VideoFrameRenderHook>,
    },
    CapturePreview {
        drm_masked: bool,
        now_ms: i64,
        timestamp_ms: u32,
        reply: oneshot::Sender<Option<PreviewFrame>>,
    },
    QueryStats {
        reply: oneshot::Sender<(usize, u64)>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

struct DrmFdGuard(Arc<AtomicI32>);

impl Drop for DrmFdGuard {
    fn drop(&mut self) {
        self.0.store(-1, Ordering::SeqCst);
    }
}

#[derive(Clone)]
pub struct SceneActorHandle {
    tx: std_mpsc::Sender<SceneActorMsg>,
    drm_fd: Arc<AtomicI32>,
}

impl SceneActorHandle {
    pub fn spawn(
        image_provider: Arc<dyn ImageProvider>,
        async_cmd_tx: tokio_mpsc::UnboundedSender<ClientCommand>,
    ) -> Result<(Self, JoinHandle<()>), SceneError> {
        Self::spawn_with_drm(image_provider, async_cmd_tx, None)
    }

    pub fn spawn_with_drm(
        image_provider: Arc<dyn ImageProvider>,
        async_cmd_tx: tokio_mpsc::UnboundedSender<ClientCommand>,
        drm_device: Option<PathBuf>,
    ) -> Result<(Self, JoinHandle<()>), SceneError> {
        let drm_fd_cell = Arc::new(AtomicI32::new(-1));
        let actor_drm_fd = Arc::clone(&drm_fd_cell);
        let (init_tx, init_rx) =
            std_mpsc::channel::<Result<std_mpsc::Sender<SceneActorMsg>, SceneError>>();

        let thread_handle = thread::Builder::new()
            .name("tvos-scene-actor".to_owned())
            .spawn(move || {
                let (js_cmd_tx, js_cmd_rx) = std_mpsc::channel::<ClientCommand>();
                let engine_res = match drm_device {
                    Some(ref drm_path) => (|| -> Result<SceneEngine, SceneError> {
                        let js = QuickJsHost::new(Some(js_cmd_tx))?;
                        let scene = SceneGraph::default();
                        let renderer = HeadlessRenderer::new_drm(drm_path, &scene)?;
                        Ok(SceneEngine {
                            js,
                            scene,
                            renderer,
                        })
                    })(),
                    None => SceneEngine::new(Some(js_cmd_tx)),
                };
                let mut engine = match engine_res {
                    Ok(eng) => eng,
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };
                if let Some(fd) = engine.renderer.drm_fd() {
                    actor_drm_fd.store(fd, Ordering::SeqCst);
                }
                let _drm_fd_guard = DrmFdGuard(actor_drm_fd);

                let (actor_tx, actor_rx) = std_mpsc::channel::<SceneActorMsg>();
                if init_tx.send(Ok(actor_tx)).is_err() {
                    return;
                }
                let mut video_frame_hook: Option<VideoFrameRenderHook> = None;

                let drain_js_commands = |rx: &std_mpsc::Receiver<ClientCommand>| {
                    while let Ok(cmd) = rx.try_recv() {
                        let _ = async_cmd_tx.send(cmd);
                    }
                };

                loop {
                    let wait = Duration::from_millis(16);
                    match actor_rx.recv_timeout(wait) {
                        Ok(msg) => match msg {
                            SceneActorMsg::LoadBundle {
                                path,
                                now_ms,
                                initial_events,
                                reply,
                            } => {
                                let res = (|| -> Result<(), String> {
                                    engine
                                        .load_bundle_file(&path, now_ms)
                                        .map_err(|e| e.to_string())?;
                                    for ev in &initial_events {
                                        engine
                                            .dispatch_event(ev, now_ms)
                                            .map_err(|e| e.to_string())?;
                                    }
                                    Ok(())
                                })();
                                drain_js_commands(&js_cmd_rx);
                                let _ = reply.send(res);
                            }
                            SceneActorMsg::DispatchEvent { event, now_ms } => {
                                if let Err(err) = engine.dispatch_event(&event, now_ms) {
                                    tracing::warn!(error = %err, "tv-shell dispatch_event error");
                                }
                                drain_js_commands(&js_cmd_rx);
                            }
                            SceneActorMsg::ApplyTouchDelta { frame } => {
                                engine.scene.apply_touch_delta(&frame);
                            }
                            SceneActorMsg::HideCursor => {
                                engine.scene.set_cursor_overlay(None);
                            }
                            SceneActorMsg::SetVideoFrameHook { hook } => {
                                video_frame_hook = hook;
                            }
                            SceneActorMsg::CapturePreview {
                                drm_masked,
                                now_ms,
                                timestamp_ms,
                                reply,
                            } => {
                                if let Some(ref hook) = video_frame_hook {
                                    hook(
                                        0,
                                        engine.renderer.width() as i32,
                                        engine.renderer.height() as i32,
                                    );
                                }
                                let frame = engine
                                    .capture_preview_frame(
                                        Some(image_provider.as_ref()),
                                        now_ms,
                                        drm_masked,
                                        timestamp_ms,
                                    )
                                    .map_err(|err| {
                                        tracing::warn!(error = %err, "capture_preview_frame failed");
                                        err
                                    })
                                    .ok();
                                let _ = reply.send(frame);
                            }
                            SceneActorMsg::QueryStats { reply } => {
                                let _ = reply.send((
                                    engine.scene.node_count(),
                                    engine.scene.layout_pass_count(),
                                ));
                            }
                            SceneActorMsg::Shutdown { reply } => {
                                let _ = reply.send(());
                                break;
                            }
                        },
                        Err(std_mpsc::RecvTimeoutError::Timeout) => {
                            let now_ms = current_unix_ms();
                            if let Err(err) = engine.tick(now_ms) {
                                tracing::debug!(error = %err, "scene actor timer tick error");
                            }
                            if engine.renderer.is_drm() {
                                if let Some(ref hook) = video_frame_hook {
                                    let _ = engine.renderer.make_current();
                                    hook(
                                        0,
                                        engine.renderer.width() as i32,
                                        engine.renderer.height() as i32,
                                    );
                                }
                                if let Err(err) = engine.render_1080p(
                                    Some(image_provider.as_ref()),
                                    now_ms,
                                    true,
                                ) {
                                    tracing::warn!(error = %err, "DRM scene render failed");
                                } else if let Err(err) = engine.renderer.present_drm_frame() {
                                    tracing::warn!(error = %err, "DRM scene present failed");
                                }
                            }
                            drain_js_commands(&js_cmd_rx);
                        }
                        Err(std_mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| SceneError::QuickJs(format!("spawn scene actor thread: {e}")))?;

        let tx = init_rx
            .recv()
            .map_err(|e| SceneError::QuickJs(format!("scene actor init recv: {e}")))??;

        Ok((
            Self {
                tx,
                drm_fd: drm_fd_cell,
            },
            thread_handle,
        ))
    }

    pub fn drm_fd(&self) -> Option<i32> {
        let fd = self.drm_fd.load(Ordering::SeqCst);
        (fd >= 0).then_some(fd)
    }

    pub fn drm_fd_cell(&self) -> Arc<AtomicI32> {
        Arc::clone(&self.drm_fd)
    }

    pub fn set_video_frame_hook(&self, hook: Option<VideoFrameRenderHook>) {
        let _ = self.tx.send(SceneActorMsg::SetVideoFrameHook { hook });
    }

    pub async fn load_bundle(
        &self,
        path: PathBuf,
        now_ms: i64,
        initial_events: Vec<TvOsHostEvent>,
    ) -> Result<(), String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(SceneActorMsg::LoadBundle {
                path,
                now_ms,
                initial_events,
                reply: reply_tx,
            })
            .map_err(|_| "scene actor closed".to_owned())?;
        reply_rx
            .await
            .map_err(|_| "scene actor reply dropped".to_owned())?
    }

    pub fn dispatch_event(&self, event: TvOsHostEvent, now_ms: i64) {
        let _ = self.tx.send(SceneActorMsg::DispatchEvent { event, now_ms });
    }

    pub fn apply_touch_delta(&self, frame: TouchDeltaFrame) {
        let _ = self.tx.send(SceneActorMsg::ApplyTouchDelta { frame });
    }

    pub fn hide_cursor(&self) {
        let _ = self.tx.send(SceneActorMsg::HideCursor);
    }

    pub async fn capture_preview(
        &self,
        drm_masked: bool,
        now_ms: i64,
        timestamp_ms: u32,
    ) -> Option<PreviewFrame> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(SceneActorMsg::CapturePreview {
                drm_masked,
                now_ms,
                timestamp_ms,
                reply: reply_tx,
            })
            .ok()?;
        reply_rx.await.ok().flatten()
    }

    pub async fn query_stats(&self) -> Option<(usize, u64)> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(SceneActorMsg::QueryStats { reply: reply_tx })
            .ok()?;
        reply_rx.await.ok()
    }

    pub async fn shutdown(&self) {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self
            .tx
            .send(SceneActorMsg::Shutdown { reply: reply_tx })
            .is_ok()
        {
            let _ = reply_rx.await;
        }
    }
}

fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
