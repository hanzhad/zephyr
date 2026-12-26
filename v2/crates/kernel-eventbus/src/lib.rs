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
        let state = lock_unpoisoned(&self.inner);
        if state.subscribers.is_empty() || state.capacity == Some(0) {
            return Ok(());
        }

        let last_idx = state.subscribers.len() - 1;
        let mut event = Some(event);
        for (idx, entry) in state.subscribers.iter().enumerate() {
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
            let mut buf = lock_unpoisoned(&entry.queue);
            if let Some(cap) = state.capacity {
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

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::kernel::ToastKind;
    use std::sync::Barrier;
    use std::thread;

    fn toast(message: String) -> CoreEvent {
        CoreEvent::Toast {
            kind: ToastKind::Info,
            message,
        }
    }

    #[test]
    fn concurrent_publishers_deliver_identical_fifo_order_to_all_subscribers() {
        const EVENTS_PER_PUBLISHER: usize = 200;

        let bus = EventBus::new();
        let sub_a = bus.subscribe();
        let sub_b = bus.subscribe();
        let barrier = Arc::new(Barrier::new(2));

        let mut handles = Vec::new();
        for publisher_id in 0..2 {
            let bus = bus.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                for i in 0..EVENTS_PER_PUBLISHER {
                    let event = toast(format!("p{publisher_id}-{i}"));
                    bus.publish(event).expect("publish should succeed");
                }
            }));
        }

        for handle in handles {
            handle.join().expect("publisher thread should finish");
        }

        let mut received_a = Vec::with_capacity(EVENTS_PER_PUBLISHER * 2);
        while let Some(event) = sub_a.try_recv() {
            received_a.push(event);
        }

        let mut received_b = Vec::with_capacity(EVENTS_PER_PUBLISHER * 2);
        while let Some(event) = sub_b.try_recv() {
            received_b.push(event);
        }

        assert_eq!(received_a.len(), EVENTS_PER_PUBLISHER * 2);
        assert_eq!(received_a, received_b);
    }
}
