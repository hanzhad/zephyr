//! In-process publish/subscribe event bus for [`CoreEvent`] fan-out.
//!
//! Pure standard-library implementation with zero I/O, OS, DB, HTTP, or async
//! runtime dependencies. Implements [`kernel_ports::EventPublisher`].

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use contracts::kernel::CoreEvent;
use kernel_ports::{EventPublisher, PortError};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

#[derive(Debug)]
struct SubscriberEntry {
    id: u64,
    queue: Arc<Mutex<VecDeque<CoreEvent>>>,
}

#[derive(Debug, Default)]
struct BusState {
    next_id: u64,
    capacity: Option<usize>,
    subscribers: Vec<SubscriberEntry>,
}

/// Thread-safe, in-process pub/sub fan-out bus for [`CoreEvent`].
///
/// Clones share the same underlying subscriber registry.
#[derive(Clone, Debug, Default)]
pub struct EventBus {
    inner: Arc<Mutex<BusState>>,
}

impl EventBus {
    /// Create an unbounded `EventBus`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a bounded `EventBus` where each subscriber queue retains at most
    /// `capacity` pending events.
    ///
    /// When a slow subscriber's queue is full, the oldest queued event is
    /// evicted so publishing never panics or blocks other subscribers.
    /// A `capacity` of `0` drops events without buffering.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BusState {
                next_id: 0,
                capacity: Some(capacity),
                subscribers: Vec::new(),
            })),
        }
    }

    /// Register a new [`Subscription`] that receives only events published
    /// after this call.
    pub fn subscribe(&self) -> Subscription {
        let mut state = lock_unpoisoned(&self.inner);
        let id = state.next_id;
        state.next_id = state.next_id.wrapping_add(1);
        let queue = match state.capacity {
            Some(cap) => Arc::new(Mutex::new(VecDeque::with_capacity(cap))),
            None => Arc::new(Mutex::new(VecDeque::new())),
        };
        state.subscribers.push(SubscriberEntry {
            id,
            queue: Arc::clone(&queue),
        });
        Subscription {
            id,
            queue,
            bus: Arc::clone(&self.inner),
        }
    }

    /// Return the number of currently active subscribers.
    pub fn subscriber_count(&self) -> usize {
        lock_unpoisoned(&self.inner).subscribers.len()
    }

    /// Fan out `event` to every active subscriber in FIFO order.
    ///
    /// Publishing with zero subscribers is a no-op and always returns `Ok(())`.
    pub fn publish(&self, event: CoreEvent) -> Result<(), PortError> {
        let (capacity, targets): (Option<usize>, Vec<Arc<Mutex<VecDeque<CoreEvent>>>>) = {
            let state = lock_unpoisoned(&self.inner);
            if state.subscribers.is_empty() {
                return Ok(());
            }
            let targets = state
                .subscribers
                .iter()
                .map(|entry| Arc::clone(&entry.queue))
                .collect();
            (state.capacity, targets)
        };

        if capacity == Some(0) {
            return Ok(());
        }

        let last_idx = targets.len() - 1;
        let mut event = Some(event);
        for (idx, queue) in targets.into_iter().enumerate() {
            let item = if idx == last_idx {
                match event.take() {
                    Some(ev) => ev,
                    None => break,
                }
            } else {
                match event.as_ref() {
                    Some(ev) => ev.clone(),
                    None => break,
                }
            };
            let mut buf = lock_unpoisoned(&queue);
            if let Some(cap) = capacity {
                while buf.len() >= cap {
                    buf.pop_front();
                }
            }
            buf.push_back(item);
        }

        Ok(())
    }
}

impl EventPublisher for EventBus {
    fn publish(&self, event: CoreEvent) -> Result<(), PortError> {
        EventBus::publish(self, event)
    }
}

/// Active subscription handle returned by [`EventBus::subscribe`].
///
/// Dropping this handle automatically unsubscribes it from its parent
/// [`EventBus`] without affecting other subscribers.
#[derive(Debug)]
pub struct Subscription {
    id: u64,
    queue: Arc<Mutex<VecDeque<CoreEvent>>>,
    bus: Arc<Mutex<BusState>>,
}

impl Subscription {
    /// Remove and return the next queued event in FIFO order, if any.
    pub fn try_recv(&self) -> Option<CoreEvent> {
        lock_unpoisoned(&self.queue).pop_front()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut state = lock_unpoisoned(&self.bus);
        state.subscribers.retain(|entry| entry.id != self.id);
    }
}
