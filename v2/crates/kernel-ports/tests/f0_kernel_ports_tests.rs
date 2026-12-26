//! Wave 0 (`F0`) contract tests for `kernel-ports`.
//!
//! Verifies `OsCommandPort`, `PlaySpec`, and `MediaEvent` exist with the required
//! object-safety and `Send + Sync` bounds.

use kernel_ports::{MediaEvent, OsCommandPort, PlaySpec};

fn assert_send_sync_obj<T: ?Sized + Send + Sync>() {}

fn assert_send_clone_debug<T: Send + Clone + std::fmt::Debug>() {}

#[test]
fn os_command_port_is_object_safe_send_sync() {
    assert_send_sync_obj::<dyn OsCommandPort>();
    assert!(std::mem::size_of::<Option<Box<dyn OsCommandPort>>>() > 0);
}

#[test]
fn play_spec_and_media_event_are_send_clone_debug() {
    assert_send_clone_debug::<PlaySpec>();
    assert_send_clone_debug::<MediaEvent>();
    assert!(std::mem::size_of::<PlaySpec>() > 0);
    assert!(std::mem::size_of::<MediaEvent>() > 0);
}
