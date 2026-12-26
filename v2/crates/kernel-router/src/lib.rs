//! Pure dual-lane command bus and router for Zephyr V2 (`kernel-router`).
//!
//! Routes high-priority control commands (`KeyCode::Back` and [`AudioControlCmd`])
//! through a dedicated fast lane ahead of slow catalog and playback commands.
//! Performs zero I/O and has no async runtime dependencies.

use std::collections::VecDeque;
use std::fmt;

use contracts::common::{DeviceId, KeyCode, PlaybackGen};
use contracts::kernel::{
    AudioControlCmd, AudioSnapshot, ClientCommand, CoreEvent, PlaybackPhase, PlaybackSnapshot,
};
use contracts::os::{AudioOutputKind, AudioRoute};
use contracts::provider::{EpgEntry, ProviderId};
use kernel_catalog::{CatalogBackend, CatalogError, CatalogSection, CatalogService, SearchResult};
use kernel_device::{AudioRouteInfo, AudioRouteKind, DeviceError, DevicePorts, DeviceService};
use kernel_eventbus::{EventBus, Subscription};
use kernel_playback::PlaybackService;
use kernel_ports::{ClockPort, PortError};

/// Priority lane used by [`CommandBus`] and [`KernelRouter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Preemptive control lane for `KeyCode::Back` and [`AudioControlCmd`].
    Fast,
    /// Standard lane for playback lifecycle, stream-ready, and catalog requests.
    Slow,
}

/// Catalog query commands dispatched through [`KernelRouter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogRequest {
    Browse {
        provider: ProviderId,
        scope: String,
    },
    Search {
        query: String,
        limit: usize,
    },
    LookupEpg {
        provider: ProviderId,
        channel_id: String,
        day_utc: String,
    },
}

/// Responses produced when [`KernelRouter`] executes a [`CatalogRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogResponse {
    Sections(Vec<CatalogSection>),
    SearchResults(Vec<SearchResult>),
    Epg(Vec<EpgEntry>),
}

/// Unified command envelope accepted by [`CommandBus`] and [`KernelRouter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouterCommand {
    Client(ClientCommand),
    StreamReady { gen: PlaybackGen },
    Catalog(CatalogRequest),
}

/// Errors returned while routing or executing commands in [`KernelRouter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouterError {
    Port(PortError),
    Device(DeviceError),
    Catalog(CatalogError),
}

impl fmt::Display for RouterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port(err) => write!(f, "router port error: {err:?}"),
            Self::Device(err) => write!(f, "router device error: {err}"),
            Self::Catalog(err) => write!(f, "router catalog error: {err}"),
        }
    }
}

impl std::error::Error for RouterError {}

impl From<PortError> for RouterError {
    fn from(err: PortError) -> Self {
        Self::Port(err)
    }
}

impl From<DeviceError> for RouterError {
    fn from(err: DeviceError) -> Self {
        Self::Device(err)
    }
}

impl From<CatalogError> for RouterError {
    fn from(err: CatalogError) -> Self {
        Self::Catalog(err)
    }
}

/// Classifies a [`RouterCommand`] into [`Lane::Fast`] or [`Lane::Slow`].
///
/// `KeyCode::Back` and all [`AudioControlCmd`] variants are routed to the fast
/// lane so they are never starved by slow catalog or playback operations.
pub fn classify_lane(cmd: &RouterCommand) -> Lane {
    match cmd {
        RouterCommand::Client(ClientCommand::HardwareKey(KeyCode::Back))
        | RouterCommand::Client(ClientCommand::AudioControl(_)) => Lane::Fast,
        _ => Lane::Slow,
    }
}

/// Pure two-lane FIFO command queue.
///
/// Always drains [`Lane::Fast`] before [`Lane::Slow`], preserving FIFO order
/// within each lane. Optional per-lane capacities ensure saturation of the
/// slow lane never blocks fast control commands.
#[derive(Debug, Default)]
pub struct CommandBus {
    fast: VecDeque<RouterCommand>,
    slow: VecDeque<RouterCommand>,
    fast_capacity: Option<usize>,
    slow_capacity: Option<usize>,
}

impl CommandBus {
    /// Creates an unbounded two-lane `CommandBus`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a bounded two-lane `CommandBus` with independent per-lane limits.
    pub fn with_capacities(fast_capacity: usize, slow_capacity: usize) -> Self {
        Self {
            fast: VecDeque::with_capacity(fast_capacity),
            slow: VecDeque::with_capacity(slow_capacity),
            fast_capacity: Some(fast_capacity),
            slow_capacity: Some(slow_capacity),
        }
    }

    /// Enqueues `cmd` into its classified lane.
    ///
    /// Returns [`PortError::Full`] if the target lane is at capacity.
    pub fn enqueue(&mut self, cmd: RouterCommand) -> Result<Lane, PortError> {
        let lane = classify_lane(&cmd);
        let (queue, cap) = match lane {
            Lane::Fast => (&mut self.fast, self.fast_capacity),
            Lane::Slow => (&mut self.slow, self.slow_capacity),
        };
        if let Some(limit) = cap {
            if queue.len() >= limit {
                return Err(PortError::Full);
            }
        }
        queue.push_back(cmd);
        Ok(lane)
    }

    /// Dequeues the next command, always draining [`Lane::Fast`] before [`Lane::Slow`].
    pub fn dequeue(&mut self) -> Option<(Lane, RouterCommand)> {
        if let Some(cmd) = self.fast.pop_front() {
            return Some((Lane::Fast, cmd));
        }
        self.slow.pop_front().map(|cmd| (Lane::Slow, cmd))
    }

    /// Returns the number of queued commands in the fast lane.
    pub fn fast_len(&self) -> usize {
        self.fast.len()
    }

    /// Returns the number of queued commands in the slow lane.
    pub fn slow_len(&self) -> usize {
        self.slow.len()
    }

    /// Returns `true` when both lanes are empty.
    pub fn is_empty(&self) -> bool {
        self.fast.is_empty() && self.slow.is_empty()
    }
}

/// Coordinates command dispatch across playback, device, and catalog services.
pub struct KernelRouter<D, B, C>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    playback: PlaybackService<EventBus>,
    device: DeviceService<D>,
    catalog: CatalogService<B, C>,
    eventbus: EventBus,
    playback_sub: Subscription,
    bus: CommandBus,
    state_rev: u64,
}

impl<D, B, C> KernelRouter<D, B, C>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    /// Creates a new `KernelRouter` with an unbounded [`CommandBus`].
    pub fn new(
        playback: PlaybackService<EventBus>,
        device: DeviceService<D>,
        catalog: CatalogService<B, C>,
        eventbus: EventBus,
    ) -> Self {
        Self::with_bus(playback, device, catalog, eventbus, CommandBus::new())
    }

    /// Creates a new `KernelRouter` using the supplied [`CommandBus`].
    pub fn with_bus(
        playback: PlaybackService<EventBus>,
        device: DeviceService<D>,
        catalog: CatalogService<B, C>,
        eventbus: EventBus,
        bus: CommandBus,
    ) -> Self {
        let internal_bus = EventBus::new();
        let playback_sub = internal_bus.subscribe();
        let mut internal_playback = PlaybackService::new(internal_bus);
        seed_playback(&mut internal_playback, &playback_sub, playback.snapshot());
        Self {
            playback: internal_playback,
            device,
            catalog,
            eventbus,
            playback_sub,
            bus,
            state_rev: 0,
        }
    }

    /// Returns a reference to the underlying [`PlaybackService`].
    pub fn playback(&self) -> &PlaybackService<EventBus> {
        &self.playback
    }

    /// Returns a reference to the underlying [`DeviceService`].
    pub fn device(&self) -> &DeviceService<D> {
        &self.device
    }

    /// Returns a reference to the underlying [`CatalogService`].
    pub fn catalog(&self) -> &CatalogService<B, C> {
        &self.catalog
    }

    /// Enqueues a command on the appropriate lane of the internal [`CommandBus`].
    pub fn submit(&mut self, cmd: RouterCommand) -> Result<Lane, PortError> {
        self.bus.enqueue(cmd)
    }

    /// Pops and executes the next highest-priority queued command, if any.
    pub fn process_next(&mut self) -> Result<Option<CatalogResponse>, RouterError> {
        let Some((_lane, cmd)) = self.bus.dequeue() else {
            return Ok(None);
        };
        self.execute(cmd)
    }

    /// Drains all currently queued commands, collecting any catalog responses.
    pub fn drain_all(&mut self) -> Result<Vec<CatalogResponse>, RouterError> {
        let mut responses = Vec::new();
        while let Some((_lane, cmd)) = self.bus.dequeue() {
            if let Some(resp) = self.execute(cmd)? {
                responses.push(resp);
            }
        }
        Ok(responses)
    }

    fn execute(&mut self, cmd: RouterCommand) -> Result<Option<CatalogResponse>, RouterError> {
        match cmd {
            RouterCommand::Client(ClientCommand::AudioControl(audio_cmd)) => {
                self.execute_audio_control(audio_cmd)?;
                Ok(None)
            }
            RouterCommand::Client(client_cmd) => {
                self.playback
                    .handle_command(client_cmd)
                    .map_err(RouterError::Port)?;
                self.forward_playback_events()?;
                Ok(None)
            }
            RouterCommand::StreamReady { gen } => {
                self.playback
                    .on_stream_ready(gen)
                    .map_err(RouterError::Port)?;
                self.forward_playback_events()?;
                Ok(None)
            }
            RouterCommand::Catalog(req) => {
                let resp = self.execute_catalog(req)?;
                Ok(Some(resp))
            }
        }
    }

    fn execute_audio_control(&mut self, cmd: AudioControlCmd) -> Result<(), RouterError> {
        match cmd {
            AudioControlCmd::SetVolume { level_pct } => {
                self.device.set_volume(level_pct)?;
            }
            AudioControlCmd::SetMute { muted } => {
                self.device.set_mute(muted)?;
            }
            AudioControlCmd::SelectDevice { device_id } => {
                self.device.select_audio_route(&device_id.0)?;
            }
        }

        let dev_snap = self.device.snapshot();
        let next_rev = self.next_state_rev();
        let event = CoreEvent::AudioState {
            state_rev: next_rev,
            snapshot: AudioSnapshot {
                volume_pct: dev_snap.volume_pct,
                muted: dev_snap.muted,
                active_route: convert_route(&dev_snap.active_route),
                is_fallback: dev_snap.is_fallback,
            },
        };
        self.eventbus.publish(event)?;
        self.state_rev = next_rev;
        Ok(())
    }

    fn next_state_rev(&self) -> u64 {
        self.state_rev.saturating_add(1)
    }

    fn forward_playback_events(&mut self) -> Result<(), RouterError> {
        while let Some(event) = self.playback_sub.try_recv() {
            match event {
                CoreEvent::PlaybackState { snapshot, .. } => {
                    let next_rev = self.next_state_rev();
                    self.eventbus.publish(CoreEvent::PlaybackState {
                        state_rev: next_rev,
                        snapshot,
                    })?;
                    self.state_rev = next_rev;
                }
                CoreEvent::AudioState { snapshot, .. } => {
                    let next_rev = self.next_state_rev();
                    self.eventbus.publish(CoreEvent::AudioState {
                        state_rev: next_rev,
                        snapshot,
                    })?;
                    self.state_rev = next_rev;
                }
                other => {
                    self.eventbus.publish(other)?;
                }
            }
        }
        Ok(())
    }

    fn execute_catalog(&self, req: CatalogRequest) -> Result<CatalogResponse, CatalogError> {
        match req {
            CatalogRequest::Browse { provider, scope } => self
                .catalog
                .browse_sections(&provider, &scope)
                .map(CatalogResponse::Sections),
            CatalogRequest::Search { query, limit } => self
                .catalog
                .search(&query, limit)
                .map(CatalogResponse::SearchResults),
            CatalogRequest::LookupEpg {
                provider,
                channel_id,
                day_utc,
            } => self
                .catalog
                .lookup_epg(&provider, &channel_id, &day_utc)
                .map(CatalogResponse::Epg),
        }
    }
}

fn convert_route(info: &AudioRouteInfo) -> AudioRoute {
    let kind = match info.kind {
        AudioRouteKind::Hdmi => AudioOutputKind::Hdmi,
        AudioRouteKind::Bluetooth => AudioOutputKind::Bluetooth,
        AudioRouteKind::Jack => AudioOutputKind::Jack,
    };
    AudioRoute {
        kind,
        device_id: DeviceId(info.device_id.clone()),
        label: info.label.clone(),
    }
}

fn seed_playback(
    target: &mut PlaybackService<EventBus>,
    sub: &Subscription,
    snap: &PlaybackSnapshot,
) {
    if snap.gen.0 == 0 {
        return;
    }
    let media_id = snap.media_id.clone().unwrap_or_default();
    let _ = target.handle_command(ClientCommand::Play {
        media_id,
        gen: snap.gen,
    });
    if snap.phase == PlaybackPhase::Idle {
        let _ = target.handle_command(ClientCommand::Stop {
            expected_gen: snap.gen,
        });
    } else if matches!(snap.phase, PlaybackPhase::Playing | PlaybackPhase::Paused) {
        let _ = target.on_stream_ready(snap.gen);
        if snap.position_sec > 0 {
            let _ = target.handle_command(ClientCommand::Seek {
                expected_gen: snap.gen,
                position_sec: snap.position_sec,
            });
        }
        if snap.phase == PlaybackPhase::Paused {
            let _ = target.handle_command(ClientCommand::Pause {
                expected_gen: snap.gen,
            });
        }
    }
    while sub.try_recv().is_some() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::data::DataError;
    use kernel_device::NetworkSnapshot;
    use kernel_ports::fake::FakeClock;

    #[derive(Clone, Default)]
    struct TestDevicePorts;

    impl DevicePorts for TestDevicePorts {
        fn apply_volume(&self, _level_pct: u8) -> Result<(), DeviceError> {
            Ok(())
        }

        fn apply_mute(&self, _muted: bool) -> Result<(), DeviceError> {
            Ok(())
        }

        fn select_audio_route(&self, device_id: &str) -> Result<AudioRouteInfo, DeviceError> {
            Ok(AudioRouteInfo {
                kind: AudioRouteKind::Hdmi,
                device_id: device_id.to_owned(),
                label: "HDMI".to_owned(),
            })
        }

        fn network_status(&self) -> Result<NetworkSnapshot, DeviceError> {
            Ok(NetworkSnapshot {
                connected: true,
                interface: Some("eth0".to_owned()),
                ssid: None,
                signal_dbm: None,
            })
        }
    }

    #[derive(Clone, Default)]
    struct TestCatalogBackend;

    impl CatalogBackend for TestCatalogBackend {
        fn browse_sections(
            &self,
            _provider: &ProviderId,
            _scope: &str,
        ) -> Result<Vec<CatalogSection>, DataError> {
            Ok(Vec::new())
        }

        fn search(&self, _query: &str, _limit: usize) -> Result<Vec<SearchResult>, DataError> {
            Ok(Vec::new())
        }

        fn list_epg(
            &self,
            _provider: &ProviderId,
            _channel_id: &str,
            _day_utc: &str,
        ) -> Result<Vec<EpgEntry>, DataError> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn shared_state_rev_is_strictly_monotonic_across_playback_and_audio_events() {
        let eventbus = EventBus::new();
        let sub = eventbus.subscribe();
        let playback = PlaybackService::new(eventbus.clone());
        let device = DeviceService::new(
            TestDevicePorts,
            AudioRouteInfo {
                kind: AudioRouteKind::Hdmi,
                device_id: "hdmi-0".to_owned(),
                label: "HDMI".to_owned(),
            },
        );
        let catalog = CatalogService::new(TestCatalogBackend, FakeClock::new(1_000, 1_000));
        let mut router = KernelRouter::new(playback, device, catalog, eventbus);

        router
            .submit(RouterCommand::Client(ClientCommand::Play {
                media_id: "movie-1".to_owned(),
                gen: PlaybackGen(1),
            }))
            .unwrap();
        router
            .submit(RouterCommand::StreamReady {
                gen: PlaybackGen(1),
            })
            .unwrap();
        router.drain_all().unwrap();

        router
            .submit(RouterCommand::Client(ClientCommand::AudioControl(
                AudioControlCmd::SetVolume { level_pct: 60 },
            )))
            .unwrap();
        router
            .submit(RouterCommand::Client(ClientCommand::AudioControl(
                AudioControlCmd::SetMute { muted: true },
            )))
            .unwrap();
        router
            .submit(RouterCommand::Client(ClientCommand::HardwareKey(
                KeyCode::Back,
            )))
            .unwrap();
        router.drain_all().unwrap();

        let mut revs = Vec::new();
        while let Some(event) = sub.try_recv() {
            match event {
                CoreEvent::PlaybackState { state_rev, .. }
                | CoreEvent::AudioState { state_rev, .. } => revs.push(state_rev),
                _ => {}
            }
        }

        assert_eq!(revs, vec![1, 2, 3, 4, 5]);
        assert!(revs.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn seed_playback_preserves_gen_fence_when_idle() {
        let eventbus = EventBus::new();
        let sub = eventbus.subscribe();
        let mut playback = PlaybackService::new(eventbus.clone());
        playback
            .handle_command(ClientCommand::Play {
                media_id: "movie-5".to_owned(),
                gen: PlaybackGen(5),
            })
            .unwrap();
        playback
            .handle_command(ClientCommand::Stop {
                expected_gen: PlaybackGen(5),
            })
            .unwrap();
        while sub.try_recv().is_some() {}

        let device = DeviceService::new(
            TestDevicePorts,
            AudioRouteInfo {
                kind: AudioRouteKind::Hdmi,
                device_id: "hdmi-0".to_owned(),
                label: "HDMI".to_owned(),
            },
        );
        let catalog = CatalogService::new(TestCatalogBackend, FakeClock::new(1_000, 1_000));
        let mut router = KernelRouter::new(playback, device, catalog, eventbus);

        router
            .submit(RouterCommand::Client(ClientCommand::Play {
                media_id: "stale".to_owned(),
                gen: PlaybackGen(3),
            }))
            .unwrap();
        router.drain_all().unwrap();

        assert_eq!(router.playback().snapshot().phase, PlaybackPhase::Idle);
        assert_eq!(router.playback().snapshot().gen, PlaybackGen(5));
        assert!(sub.try_recv().is_none());
    }
}
