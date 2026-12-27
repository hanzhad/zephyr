//! Layer composition state machine over a [`DisplayOutput`] backend.

use contracts::common::RectU32;
pub use contracts::display::CompositorMode;
use contracts::display::{SurfaceError, ViewportSpec};
use display::{DisplayOutput, VideoInteropToken};

/// Manages composition mode, video interop token lifecycle, and surface epochs.
pub struct Compositor<D: DisplayOutput> {
    output: D,
    mode: CompositorMode,
    video_token: Option<VideoInteropToken>,
    surface_epoch: u64,
}

impl<D: DisplayOutput> Compositor<D> {
    /// Creates a new compositor in [`CompositorMode::UiOnly`] with no video token,
    /// initialized to the display output's current surface epoch.
    pub fn new(output: D) -> Self {
        let surface_epoch = output.viewport().surface_epoch;
        Self {
            output,
            mode: CompositorMode::UiOnly,
            video_token: None,
            surface_epoch,
        }
    }

    /// Returns the active composition mode.
    pub fn mode(&self) -> CompositorMode {
        self.mode
    }

    /// Returns the currently attached video interop token, if any.
    pub fn video_token(&self) -> Option<VideoInteropToken> {
        self.video_token
    }

    /// Returns the surface epoch currently tracked by the compositor.
    pub fn surface_epoch(&self) -> u64 {
        self.surface_epoch
    }

    /// Updates the composition mode.
    ///
    /// Transitioning to [`CompositorMode::UiOnly`] clears any attached video token
    /// so exiting video leaves no stale video surface attached.
    pub fn set_mode(&mut self, mode: CompositorMode) {
        self.mode = mode;
        if mode == CompositorMode::UiOnly {
            self.video_token = None;
        }
    }

    /// Attaches or clears the video interop token.
    pub fn set_video_token(&mut self, token: Option<VideoInteropToken>) {
        self.video_token = token;
    }

    /// Presents a frame with `dirty_rects` for the current surface epoch.
    ///
    /// In [`CompositorMode::UiOnly`], no video interop token is ever passed to the output.
    pub fn present(&mut self, dirty_rects: &[RectU32]) -> Result<(), SurfaceError> {
        let interop = match self.mode {
            CompositorMode::UiOnly => None,
            CompositorMode::VideoOnly | CompositorMode::VideoWithOsd => self.video_token.as_ref(),
        };
        self.output
            .present_frame(self.surface_epoch, self.mode, dirty_rects, interop)
    }

    /// Atomically transitions to [`CompositorMode::UiOnly`] (clearing any
    /// attached video interop token) and presents a `UiOnly` frame.
    pub fn exit_to_ui_only(&mut self, dirty_rects: &[RectU32]) -> Result<(), SurfaceError> {
        self.set_mode(CompositorMode::UiOnly);
        self.output
            .present_frame(self.surface_epoch, CompositorMode::UiOnly, dirty_rects, None)
    }

    /// Handles a display context reset by updating the surface epoch and clearing
    /// any stale video interop token bound to the previous epoch.
    pub fn handle_context_reset(&mut self, new_epoch: u64) -> ViewportSpec {
        let viewport = self.output.handle_context_reset(new_epoch);
        self.surface_epoch = viewport.surface_epoch;
        self.video_token = None;
        viewport
    }
}
