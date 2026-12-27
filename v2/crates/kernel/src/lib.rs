//! Composition root and ingress boundary for the Zephyr V2 kernel.
//!
//! Wires [`KernelRouter`], [`EventBus`], [`InProcTransport`],
//! [`ProviderRegistry`], and generic OS runtime / data bundle ports exclusively
//! via constructor injection. Contains zero concrete HAL, SQLite, or HTTP
//! dependencies.

pub mod effect_executor;

use contracts::kernel::ClientCommand;
use kernel_catalog::CatalogBackend;
use kernel_device::DevicePorts;
use kernel_eventbus::{EventBus, Subscription};
use kernel_ports::{ClockPort, PortError};
use kernel_router::{CatalogResponse, KernelRouter, Lane, RouterCommand, RouterError};
use kernel_transport_inproc::InProcTransport;
use kernel_transport_ws::{decode_command_frame, FrameError};
use provider_registry::ProviderRegistry;

/// Errors returned by kernel ingress and command execution operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KernelError {
    /// Transport or command queue port error.
    #[error("kernel port error: {0:?}")]
    Port(#[from] PortError),
    /// WebSocket frame validation or decoding error.
    #[error("kernel frame error: {0}")]
    Frame(#[from] FrameError),
    /// Router dispatch or service execution error.
    #[error("kernel router error: {0}")]
    Router(#[from] RouterError),
}

/// Ingress boundary accepting client commands from in-process and framed WS transports.
pub trait KernelIngressPort {
    /// Enqueues a typed [`ClientCommand`] onto the appropriate router lane.
    fn submit_command(&mut self, cmd: ClientCommand) -> Result<Lane, KernelError>;

    /// Validates, decodes, and enqueues a versioned WebSocket JSON command frame.
    fn submit_ws_frame(&mut self, raw: &str) -> Result<Lane, KernelError>;

    /// Receives one queued command from the in-process transport and enqueues it.
    fn ingest_one_inproc(&mut self) -> Result<Lane, KernelError>;
}

/// Assembled Zephyr V2 kernel composed solely from injected ports and services.
pub struct Kernel<D, B, C, Os, Data>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    router: KernelRouter<D, B, C>,
    os_runtime: Os,
    data_bundle: Data,
    providers: ProviderRegistry,
    eventbus: EventBus,
    transport: InProcTransport,
    shutdown: bool,
}

impl<D, B, C, Os, Data> Kernel<D, B, C, Os, Data>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    /// Returns `true` after [`Kernel::shutdown`] has been invoked.
    pub fn is_shutdown(&self) -> bool {
        self.shutdown
    }

    /// Idempotently closes the transport and rejects all further ingress.
    pub fn shutdown(&mut self) {
        if self.shutdown {
            return;
        }
        self.shutdown = true;
        self.transport.shutdown();
    }

    /// Returns a reference to the underlying [`KernelRouter`].
    pub fn router(&self) -> &KernelRouter<D, B, C> {
        &self.router
    }

    /// Returns a mutable reference to the underlying [`KernelRouter`].
    pub fn router_mut(&mut self) -> &mut KernelRouter<D, B, C> {
        &mut self.router
    }

    /// Returns a reference to the injected OS runtime bundle.
    pub fn os_runtime(&self) -> &Os {
        &self.os_runtime
    }

    /// Returns a mutable reference to the injected OS runtime bundle.
    pub fn os_runtime_mut(&mut self) -> &mut Os {
        &mut self.os_runtime
    }

    /// Returns a reference to the injected data bundle.
    pub fn data_bundle(&self) -> &Data {
        &self.data_bundle
    }

    /// Returns a reference to the injected [`ProviderRegistry`].
    pub fn providers(&self) -> &ProviderRegistry {
        &self.providers
    }

    /// Returns a reference to the shared [`EventBus`].
    pub fn eventbus(&self) -> &EventBus {
        &self.eventbus
    }

    /// Returns a reference to the [`InProcTransport`].
    pub fn transport(&self) -> &InProcTransport {
        &self.transport
    }

    /// Registers a new [`Subscription`] on the kernel [`EventBus`].
    pub fn subscribe(&self) -> Subscription {
        self.eventbus.subscribe()
    }

    /// Drains all queued commands through [`KernelRouter`], fast lane first.
    pub fn drain_all(&mut self) -> Result<Vec<CatalogResponse>, KernelError> {
        self.router.drain_all().map_err(KernelError::Router)
    }

    /// Processes the single highest-priority queued command, if any.
    pub fn process_next(&mut self) -> Result<Option<CatalogResponse>, KernelError> {
        self.router.process_next().map_err(KernelError::Router)
    }

    fn ensure_open(&self) -> Result<(), KernelError> {
        if self.shutdown {
            Err(KernelError::Port(PortError::Closed))
        } else {
            Ok(())
        }
    }
}

impl<D, B, C, Os, Data> KernelIngressPort for Kernel<D, B, C, Os, Data>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    fn submit_command(&mut self, cmd: ClientCommand) -> Result<Lane, KernelError> {
        self.ensure_open()?;
        self.router
            .submit(RouterCommand::Client(cmd))
            .map_err(KernelError::Port)
    }

    fn submit_ws_frame(&mut self, raw: &str) -> Result<Lane, KernelError> {
        self.ensure_open()?;
        let cmd = decode_command_frame(raw)?;
        self.submit_command(cmd)
    }

    fn ingest_one_inproc(&mut self) -> Result<Lane, KernelError> {
        self.ensure_open()?;
        let cmd = self.transport.recv_command()?;
        self.submit_command(cmd)
    }
}

/// Constructor-injection builder for [`Kernel`].
pub struct KernelBuilder<D, B, C, Os, Data>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    router: KernelRouter<D, B, C>,
    os_runtime: Os,
    data_bundle: Data,
    providers: ProviderRegistry,
    transport: Option<InProcTransport>,
}

impl<D, B, C, Os, Data> KernelBuilder<D, B, C, Os, Data>
where
    D: DevicePorts,
    B: CatalogBackend,
    C: ClockPort,
{
    /// Creates a new builder from the required kernel router, OS runtime, data
    /// bundle, and provider registry.
    pub fn new(
        router: KernelRouter<D, B, C>,
        os_runtime: Os,
        data_bundle: Data,
        providers: ProviderRegistry,
    ) -> Self {
        Self {
            router,
            os_runtime,
            data_bundle,
            providers,
            transport: None,
        }
    }

    /// Retained for builder compatibility; [`Self::build`] always uses the
    /// [`EventBus`] owned by the injected [`KernelRouter`].
    pub fn with_eventbus(self, _eventbus: EventBus) -> Self {
        self
    }

    /// Supplies the [`InProcTransport`] instance.
    pub fn with_transport(mut self, transport: InProcTransport) -> Self {
        self.transport = Some(transport);
        self
    }

    /// Assembles the [`Kernel`] instance.
    ///
    /// Always wires [`Kernel::eventbus`] and [`Kernel::subscribe`] to the exact
    /// [`EventBus`] instance held by the injected [`KernelRouter`].
    pub fn build(self) -> Kernel<D, B, C, Os, Data> {
        let eventbus = self.router.eventbus().clone();
        Kernel {
            router: self.router,
            os_runtime: self.os_runtime,
            data_bundle: self.data_bundle,
            providers: self.providers,
            eventbus,
            transport: self.transport.unwrap_or_default(),
            shutdown: false,
        }
    }
}
