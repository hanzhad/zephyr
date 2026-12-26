//! In-process transport implementing command and event delivery with zero network I/O.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};

use contracts::kernel::{ClientCommand, CoreEvent, KernelProtocol};
use kernel_ports::{CommandSink, EventPublisher, PortError};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

#[derive(Debug, Default)]
struct CommandQueueState {
    queue: VecDeque<ClientCommand>,
    closed: bool,
}

#[derive(Debug, Default)]
struct CommandChannel {
    state: Mutex<CommandQueueState>,
    cvar: Condvar,
}

impl CommandChannel {
    fn send(&self, cmd: ClientCommand) -> Result<(), PortError> {
        let mut state = lock_unpoisoned(&self.state);
        if state.closed {
            return Err(PortError::Closed);
        }
        state.queue.push_back(cmd);
        self.cvar.notify_one();
        Ok(())
    }

    fn recv(&self) -> Result<ClientCommand, PortError> {
        let mut state = lock_unpoisoned(&self.state);
        loop {
            if state.closed {
                return Err(PortError::Closed);
            }
            if let Some(cmd) = state.queue.pop_front() {
                return Ok(cmd);
            }
            state = self
                .cvar
                .wait(state)
                .unwrap_or_else(|err| err.into_inner());
        }
    }

    fn close(&self) {
        let mut state = lock_unpoisoned(&self.state);
        if !state.closed {
            state.closed = true;
            state.queue.clear();
            self.cvar.notify_all();
        }
    }
}

#[derive(Debug, Default)]
struct SubscriberState {
    queue: VecDeque<CoreEvent>,
    closed: bool,
}

#[derive(Debug, Default)]
struct SubscriberChannel {
    state: Mutex<SubscriberState>,
    cvar: Condvar,
}

impl SubscriberChannel {
    fn new_closed() -> Self {
        Self {
            state: Mutex::new(SubscriberState {
                queue: VecDeque::new(),
                closed: true,
            }),
            cvar: Condvar::new(),
        }
    }

    fn push(&self, event: CoreEvent) {
        let mut state = lock_unpoisoned(&self.state);
        if state.closed {
            return;
        }
        state.queue.push_back(event);
        self.cvar.notify_one();
    }

    fn recv(&self) -> Result<CoreEvent, PortError> {
        let mut state = lock_unpoisoned(&self.state);
        loop {
            if state.closed {
                return Err(PortError::Closed);
            }
            if let Some(event) = state.queue.pop_front() {
                return Ok(event);
            }
            state = self
                .cvar
                .wait(state)
                .unwrap_or_else(|err| err.into_inner());
        }
    }

    fn close(&self) {
        let mut state = lock_unpoisoned(&self.state);
        if !state.closed {
            state.closed = true;
            state.queue.clear();
            self.cvar.notify_all();
        }
    }
}

#[derive(Debug, Default)]
struct EventHubState {
    closed: bool,
    subscribers: Vec<Weak<SubscriberChannel>>,
}

#[derive(Debug, Default)]
struct EventHub {
    state: Mutex<EventHubState>,
}

impl EventHub {
    fn publish(&self, event: CoreEvent) -> Result<(), PortError> {
        // Hold hub lock while enqueuing so all subscribers observe identical FIFO order.
        let mut state = lock_unpoisoned(&self.state);
        if state.closed {
            return Err(PortError::Closed);
        }
        state.subscribers.retain(|weak| {
            let Some(sub) = weak.upgrade() else {
                return false;
            };
            sub.push(event.clone());
            true
        });
        Ok(())
    }

    fn subscribe(&self) -> Arc<SubscriberChannel> {
        let mut state = lock_unpoisoned(&self.state);
        if state.closed {
            return Arc::new(SubscriberChannel::new_closed());
        }
        let sub = Arc::new(SubscriberChannel::default());
        state.subscribers.push(Arc::downgrade(&sub));
        sub
    }

    fn close(&self) {
        let subscribers = {
            let mut state = lock_unpoisoned(&self.state);
            if state.closed {
                return;
            }
            state.closed = true;
            std::mem::take(&mut state.subscribers)
        };
        for weak in subscribers {
            if let Some(sub) = weak.upgrade() {
                sub.close();
            }
        }
    }
}

/// Cloneable [`CommandSink`] backed by an [`InProcTransport`].
#[derive(Clone, Debug)]
pub struct InProcCommandSink {
    commands: Arc<CommandChannel>,
}

impl CommandSink for InProcCommandSink {
    fn send_command(&self, cmd: ClientCommand) -> Result<(), PortError> {
        self.commands.send(cmd)
    }
}

/// Cloneable [`EventPublisher`] backed by an [`InProcTransport`].
#[derive(Clone, Debug)]
pub struct InProcEventPublisher {
    events: Arc<EventHub>,
}

impl EventPublisher for InProcEventPublisher {
    fn publish(&self, event: CoreEvent) -> Result<(), PortError> {
        self.events.publish(event)
    }
}

/// Subscriber handle receiving [`CoreEvent`] items in FIFO order.
#[derive(Debug)]
pub struct InProcEventSubscriber {
    channel: Arc<SubscriberChannel>,
}

impl InProcEventSubscriber {
    /// Block until the next event arrives or the transport is shut down.
    pub fn recv(&self) -> Result<CoreEvent, PortError> {
        self.channel.recv()
    }
}

/// In-process command and event transport for the Zephyr V2 kernel.
///
/// Uses lock-ordered in-memory queues and condition variables with zero
/// network I/O. Shutdown is idempotent and unblocks all waiting receivers with
/// [`PortError::Closed`].
#[derive(Debug, Default)]
pub struct InProcTransport {
    commands: Arc<CommandChannel>,
    events: Arc<EventHub>,
}

impl InProcTransport {
    /// Create a new open in-process transport.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the wire protocol version spoken by this transport.
    pub fn protocol(&self) -> KernelProtocol {
        KernelProtocol::v1()
    }

    /// Return a cloneable handle for sending client commands to this transport.
    pub fn command_sink(&self) -> InProcCommandSink {
        InProcCommandSink {
            commands: Arc::clone(&self.commands),
        }
    }

    /// Return a cloneable handle for publishing core events to subscribers.
    pub fn event_publisher(&self) -> InProcEventPublisher {
        InProcEventPublisher {
            events: Arc::clone(&self.events),
        }
    }

    /// Block until the next client command arrives or the transport is shut down.
    pub fn recv_command(&self) -> Result<ClientCommand, PortError> {
        self.commands.recv()
    }

    /// Register a new subscriber receiving events published from this point onward.
    pub fn subscribe(&self) -> InProcEventSubscriber {
        InProcEventSubscriber {
            channel: self.events.subscribe(),
        }
    }

    /// Close the transport idempotently and wake all blocked receivers.
    pub fn shutdown(&self) {
        self.commands.close();
        self.events.close();
    }
}
