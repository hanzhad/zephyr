//! Deterministic barrier-based concurrency regression tests for
//! `MpvVideoRenderBridge` handle lifetime safety.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use contracts::display::SurfaceError;
use display::{VideoRenderBridge, VideoRenderTarget};
use player_mpv::render_bridge::{MpvVideoRenderBridge, RenderContextApi, RenderContextHandle};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    RenderEnter(RenderContextHandle),
    RenderExit(RenderContextHandle),
    FreeEnter(RenderContextHandle),
    FreeExit(RenderContextHandle),
}

struct BarrierRenderApi {
    next_handle: Mutex<RenderContextHandle>,
    events: Mutex<Vec<Event>>,
    in_render: AtomicBool,
    free_overlapped_render: AtomicBool,
    render_entered: Arc<Barrier>,
    render_release: Arc<Barrier>,
}

impl BarrierRenderApi {
    fn new(render_entered: Arc<Barrier>, render_release: Arc<Barrier>) -> Self {
        Self {
            next_handle: Mutex::new(0),
            events: Mutex::new(Vec::new()),
            in_render: AtomicBool::new(false),
            free_overlapped_render: AtomicBool::new(false),
            render_entered,
            render_release,
        }
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    fn free_overlapped_render(&self) -> bool {
        self.free_overlapped_render.load(Ordering::SeqCst)
    }
}

impl RenderContextApi for BarrierRenderApi {
    fn create_context(&self, _target_kind: &str) -> Result<RenderContextHandle, SurfaceError> {
        let mut next = self.next_handle.lock().unwrap();
        *next += 1;
        Ok(*next)
    }

    fn free_context(&self, ctx: RenderContextHandle) {
        if self.in_render.load(Ordering::SeqCst) {
            self.free_overlapped_render.store(true, Ordering::SeqCst);
        }
        self.events.lock().unwrap().push(Event::FreeEnter(ctx));
        self.events.lock().unwrap().push(Event::FreeExit(ctx));
    }

    fn has_frame(&self, _ctx: RenderContextHandle) -> bool {
        true
    }

    fn render_frame(
        &self,
        ctx: RenderContextHandle,
        _target: &VideoRenderTarget,
    ) -> Result<bool, SurfaceError> {
        self.in_render.store(true, Ordering::SeqCst);
        self.events.lock().unwrap().push(Event::RenderEnter(ctx));
        self.render_entered.wait();
        self.render_release.wait();
        self.events.lock().unwrap().push(Event::RenderExit(ctx));
        self.in_render.store(false, Ordering::SeqCst);
        Ok(true)
    }

    fn clear_frame(&self, _ctx: RenderContextHandle) {}
}

fn valid_gl_target() -> VideoRenderTarget {
    VideoRenderTarget::GlFbo {
        fbo: 1,
        width: 640,
        height: 360,
    }
}

fn assert_free_after_render(events: &[Event], overlapped: bool) {
    assert!(
        !overlapped,
        "free_context overlapped with an in-flight render_frame: {events:?}"
    );
    let render_exit = events
        .iter()
        .position(|e| *e == Event::RenderExit(1))
        .expect("missing RenderExit(1)");
    let free_enter = events
        .iter()
        .position(|e| *e == Event::FreeEnter(1))
        .expect("missing FreeEnter(1)");
    assert!(
        render_exit < free_enter,
        "free_context(1) preceded completion of render_frame(1): {events:?}"
    );
}

#[test]
fn reset_does_not_overlap_or_precede_in_flight_render_frame() {
    let render_entered = Arc::new(Barrier::new(2));
    let render_release = Arc::new(Barrier::new(2));
    let reset_started = Arc::new(Barrier::new(2));

    let api = Arc::new(BarrierRenderApi::new(
        Arc::clone(&render_entered),
        Arc::clone(&render_release),
    ));
    let bridge = Arc::new(MpvVideoRenderBridge::new(api.clone()));
    bridge.attach_gl().expect("attach_gl");

    let render_bridge = Arc::clone(&bridge);
    let render_thread = thread::spawn(move || render_bridge.render_video(valid_gl_target()));

    render_entered.wait();

    let reset_bridge = Arc::clone(&bridge);
    let reset_started_worker = Arc::clone(&reset_started);
    let reset_thread = thread::spawn(move || {
        reset_started_worker.wait();
        reset_bridge.reset();
    });

    reset_started.wait();
    render_release.wait();

    assert!(render_thread.join().expect("render thread").unwrap());
    reset_thread.join().expect("reset thread");

    let events = api.events();
    assert_free_after_render(&events, api.free_overlapped_render());
    assert_eq!(
        events,
        vec![
            Event::RenderEnter(1),
            Event::RenderExit(1),
            Event::FreeEnter(1),
            Event::FreeExit(1),
        ]
    );
}

#[test]
fn attach_sw_does_not_overlap_or_precede_in_flight_render_frame() {
    let render_entered = Arc::new(Barrier::new(2));
    let render_release = Arc::new(Barrier::new(2));
    let attach_started = Arc::new(Barrier::new(2));

    let api = Arc::new(BarrierRenderApi::new(
        Arc::clone(&render_entered),
        Arc::clone(&render_release),
    ));
    let bridge = Arc::new(MpvVideoRenderBridge::new(api.clone()));
    bridge.attach_gl().expect("attach_gl");

    let render_bridge = Arc::clone(&bridge);
    let render_thread = thread::spawn(move || render_bridge.render_video(valid_gl_target()));

    render_entered.wait();

    let attach_bridge = Arc::clone(&bridge);
    let attach_started_worker = Arc::clone(&attach_started);
    let attach_thread = thread::spawn(move || {
        attach_started_worker.wait();
        attach_bridge.attach_sw()
    });

    attach_started.wait();
    render_release.wait();

    assert!(render_thread.join().expect("render thread").unwrap());
    attach_thread.join().expect("attach_sw thread").expect("attach_sw");

    let events = api.events();
    assert_free_after_render(&events, api.free_overlapped_render());
    assert_eq!(
        events,
        vec![
            Event::RenderEnter(1),
            Event::RenderExit(1),
            Event::FreeEnter(1),
            Event::FreeExit(1),
        ]
    );
}
