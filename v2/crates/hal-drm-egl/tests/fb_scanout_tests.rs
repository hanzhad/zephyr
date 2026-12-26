//! Offline `[test-writer]` acceptance tests for Slice L2 (`hal_drm_egl`)
//! pure-`std` Linux framebuffer scanout writer.
//!
//! Expected public API additions to `hal_drm_egl`:
//!
//! ```rust
//! use std::path::PathBuf;
//!
//! #[derive(Debug)]
//! pub enum DrmError { /* ... */ }
//!
//! #[derive(Debug)]
//! pub struct LinuxFbScanout { /* ... */ }
//!
//! impl LinuxFbScanout {
//!     pub fn new(
//!         fb_path: impl Into<PathBuf>,
//!         sysfs_fb_root: impl Into<PathBuf>,
//!     ) -> Result<Self, DrmError>;
//!
//!     /// Targets `/dev/fb0` and `/sys/class/graphics/fb0`.
//!     pub fn default_linux() -> Result<Self, DrmError>;
//!
//!     pub fn width(&self) -> u32;
//!     pub fn height(&self) -> u32;
//!     pub fn bpp(&self) -> u32;
//!     pub fn presented_frames(&self) -> u64;
//!
//!     pub fn present_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), DrmError>;
//!     pub fn clear_black(&mut self) -> Result<(), DrmError>;
//! }
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hal_drm_egl::{DrmError, LinuxFbScanout};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before unix epoch")
            .as_nanos();
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "zephyr-hal-fb-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("failed to create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn setup_fb(
    label: &str,
    virtual_size: &str,
    bits_per_pixel: &str,
    initial_fb_bytes: &[u8],
) -> (TempDir, PathBuf, PathBuf) {
    let root = TempDir::new(label);
    let sysfs = root.path().join("sysfs-fb0");
    fs::create_dir_all(&sysfs).expect("failed to create fake sysfs fb dir");
    fs::write(sysfs.join("virtual_size"), virtual_size).expect("failed to write virtual_size");
    fs::write(sysfs.join("bits_per_pixel"), bits_per_pixel)
        .expect("failed to write bits_per_pixel");

    let fb_path = root.path().join("fb0");
    fs::write(&fb_path, initial_fb_bytes).expect("failed to write fake framebuffer file");

    (root, fb_path, sysfs)
}

fn rgba_to_rgb565_le_expected(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((rgba.len() / 4) * 2);
    for px in rgba.chunks_exact(4) {
        let r5 = (u16::from(px[0])) >> 3;
        let g6 = (u16::from(px[1])) >> 2;
        let b5 = (u16::from(px[2])) >> 3;
        let rgb565 = (r5 << 11) | (g6 << 5) | b5;
        out.extend_from_slice(&rgb565.to_le_bytes());
    }
    out
}

fn rgba_to_bgra8888_expected(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

#[test]
fn new_parses_virtual_size_and_bpp_16_and_exposes_accessors() {
    let (_tmp, fb_path, sysfs) = setup_fb("new-16", "4,2\n", "16\n", &[0u8; 4 * 2 * 2]);

    let fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 4x2 16bpp scanout");

    assert_eq!(fb.width(), 4);
    assert_eq!(fb.height(), 2);
    assert_eq!(fb.bpp(), 16);
    assert_eq!(fb.presented_frames(), 0);
}

#[test]
fn new_parses_full_hd_virtual_size_and_bpp_32() {
    let (_tmp, fb_path, sysfs) = setup_fb("new-32-fhd", "1920,1080\n", "32\n", &[]);

    let fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 1920x1080 32bpp scanout");

    assert_eq!(fb.width(), 1920);
    assert_eq!(fb.height(), 1080);
    assert_eq!(fb.bpp(), 32);
    assert_eq!(fb.presented_frames(), 0);
}

#[test]
fn default_linux_constructor_has_expected_signature() {
    let constructor: fn() -> Result<LinuxFbScanout, DrmError> = LinuxFbScanout::default_linux;
    let _ = constructor;
}

#[test]
fn present_rgba_converts_to_rgb565_le_writes_at_offset_zero_and_increments_counter() {
    let initial = vec![0xAAu8; 4 * 2 * 2];
    let (_tmp, fb_path, sysfs) = setup_fb("present-16", "4,2\n", "16\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 4x2 16bpp scanout");

    let frame1: Vec<u8> = vec![
        255, 0, 0, 255,       // red   -> 0xF800 -> [0x00, 0xF8]
        0, 255, 0, 255,       // green -> 0x07E0 -> [0xE0, 0x07]
        0, 0, 255, 255,       // blue  -> 0x001F -> [0x1F, 0x00]
        255, 255, 255, 255,   // white -> 0xFFFF -> [0xFF, 0xFF]
        0, 0, 0, 255,         // black -> 0x0000 -> [0x00, 0x00]
        0x12, 0x34, 0x56, 0x78, // arbitrary -> 0x11AA -> [0xAA, 0x11]
        0xFF, 0x80, 0x00, 0x40, // orange
        0x00, 0x80, 0xFF, 0xCC, // azure
    ];

    fb.present_rgba(4, 2, &frame1)
        .expect("present_rgba should succeed for 16bpp");
    assert_eq!(fb.presented_frames(), 1);

    let written1 = fs::read(&fb_path).expect("failed to read fake framebuffer");
    assert_eq!(written1.len(), 4 * 2 * 2);
    assert_eq!(written1, rgba_to_rgb565_le_expected(&frame1));
    assert_eq!(&written1[0..12], &[
        0x00, 0xF8,
        0xE0, 0x07,
        0x1F, 0x00,
        0xFF, 0xFF,
        0x00, 0x00,
        0xAA, 0x11,
    ]);

    // Second frame must overwrite from offset 0 (not append).
    let frame2: Vec<u8> = [0x00, 0xFF, 0x00, 0xFF].repeat(8);
    fb.present_rgba(4, 2, &frame2)
        .expect("second present_rgba should succeed for 16bpp");
    assert_eq!(fb.presented_frames(), 2);

    let written2 = fs::read(&fb_path).expect("failed to read fake framebuffer after overwrite");
    assert_eq!(written2.len(), 4 * 2 * 2);
    assert_eq!(written2, rgba_to_rgb565_le_expected(&frame2));
}

#[test]
fn present_rgba_converts_to_bgra8888_writes_at_offset_zero_and_increments_counter() {
    let initial = vec![0xEEu8; 2 * 2 * 4];
    let (_tmp, fb_path, sysfs) = setup_fb("present-32", "2,2\n", "32\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 2x2 32bpp scanout");

    let frame: Vec<u8> = vec![
        255, 0, 0, 255,
        0, 255, 0, 128,
        0, 0, 255, 64,
        0x12, 0x34, 0x56, 0x78,
    ];

    fb.present_rgba(2, 2, &frame)
        .expect("present_rgba should succeed for 32bpp");
    assert_eq!(fb.presented_frames(), 1);

    let written = fs::read(&fb_path).expect("failed to read fake framebuffer");
    assert_eq!(written.len(), 2 * 2 * 4);
    assert_eq!(written, rgba_to_bgra8888_expected(&frame));
    assert_eq!(written, vec![
        0, 0, 255, 255,
        0, 255, 0, 128,
        255, 0, 0, 64,
        0x56, 0x34, 0x12, 0x78,
    ]);
}

#[test]
fn clear_black_writes_zeroed_bytes_for_16bpp_and_increments_counter() {
    let initial = vec![0xFFu8; 4 * 2 * 2];
    let (_tmp, fb_path, sysfs) = setup_fb("clear-16", "4,2\n", "16\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 4x2 16bpp scanout");
    fb.clear_black()
        .expect("clear_black should succeed for 16bpp");
    assert_eq!(fb.presented_frames(), 1);

    let written = fs::read(&fb_path).expect("failed to read fake framebuffer");
    assert_eq!(written, vec![0u8; 4 * 2 * 2]);
}

#[test]
fn clear_black_writes_zeroed_bytes_for_32bpp_and_increments_counter() {
    let initial = vec![0x55u8; 2 * 2 * 4];
    let (_tmp, fb_path, sysfs) = setup_fb("clear-32", "2,2\n", "32\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 2x2 32bpp scanout");
    fb.clear_black()
        .expect("clear_black should succeed for 32bpp");
    assert_eq!(fb.presented_frames(), 1);

    let written = fs::read(&fb_path).expect("failed to read fake framebuffer");
    assert_eq!(written, vec![0u8; 2 * 2 * 4]);
}

#[test]
fn present_rgba_rejects_dimension_mismatch_without_mutating_fb_or_counter() {
    let initial = vec![0xCCu8; 4 * 2 * 2];
    let (_tmp, fb_path, sysfs) = setup_fb("dim-mismatch", "4,2\n", "16\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 4x2 16bpp scanout");

    let wrong_width: Result<(), DrmError> = fb.present_rgba(2, 2, &vec![0u8; 2 * 2 * 4]);
    assert!(wrong_width.is_err(), "expected error on width mismatch");

    let wrong_height: Result<(), DrmError> = fb.present_rgba(4, 3, &vec![0u8; 4 * 3 * 4]);
    assert!(wrong_height.is_err(), "expected error on height mismatch");

    assert_eq!(fb.presented_frames(), 0);
    assert_eq!(
        fs::read(&fb_path).expect("failed to read fake framebuffer"),
        initial
    );
}

#[test]
fn present_rgba_rejects_buffer_length_mismatch_without_mutating_fb_or_counter() {
    let initial = vec![0xDDu8; 4 * 2 * 2];
    let (_tmp, fb_path, sysfs) = setup_fb("len-mismatch", "4,2\n", "16\n", &initial);

    let mut fb = LinuxFbScanout::new(&fb_path, &sysfs).expect("expected valid 4x2 16bpp scanout");

    let short_buf: Result<(), DrmError> = fb.present_rgba(4, 2, &vec![0u8; 4 * 2 * 4 - 1]);
    assert!(short_buf.is_err(), "expected error on short RGBA buffer");

    let long_buf: Result<(), DrmError> = fb.present_rgba(4, 2, &vec![0u8; 4 * 2 * 4 + 4]);
    assert!(long_buf.is_err(), "expected error on long RGBA buffer");

    assert_eq!(fb.presented_frames(), 0);
    assert_eq!(
        fs::read(&fb_path).expect("failed to read fake framebuffer"),
        initial
    );
}

#[test]
fn new_rejects_unsupported_bpp_and_invalid_or_missing_sysfs() {
    let (_tmp24, fb24, sysfs24) = setup_fb("bpp-24", "4,2\n", "24\n", &[0u8; 4 * 2 * 3]);
    let res24: Result<LinuxFbScanout, DrmError> = LinuxFbScanout::new(&fb24, &sysfs24);
    assert!(res24.is_err(), "expected error for unsupported 24 bpp");

    let (_tmp8, fb8, sysfs8) = setup_fb("bpp-8", "4,2\n", "8\n", &[0u8; 4 * 2]);
    let res8: Result<LinuxFbScanout, DrmError> = LinuxFbScanout::new(&fb8, &sysfs8);
    assert!(res8.is_err(), "expected error for unsupported 8 bpp");

    let (_tmp_zero, fb_zero, sysfs_zero) = setup_fb("zero-size", "0,1080\n", "16\n", &[]);
    let res_zero: Result<LinuxFbScanout, DrmError> = LinuxFbScanout::new(&fb_zero, &sysfs_zero);
    assert!(res_zero.is_err(), "expected error for zero width");

    let missing_root = TempDir::new("missing-sysfs");
    let missing_sysfs = missing_root.path().join("does-not-exist");
    let missing_fb = missing_root.path().join("fb0");
    let res_missing: Result<LinuxFbScanout, DrmError> =
        LinuxFbScanout::new(&missing_fb, &missing_sysfs);
    assert!(res_missing.is_err(), "expected error for missing sysfs dir");
}
