//! Pure-`std`, zero-`unsafe` Linux framebuffer (`/dev/fb0`) scanout writer.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const DEFAULT_FB_PATH: &str = "/dev/fb0";
const DEFAULT_SYSFS_FB_ROOT: &str = "/sys/class/graphics/fb0";

/// Errors returned by Linux framebuffer scanout operations.
#[derive(Debug)]
pub enum DrmError {
    /// An I/O error occurred while reading sysfs metadata or writing the framebuffer.
    Io(io::Error),
    /// A sysfs metadata file contained invalid or unsupported geometry.
    InvalidGeometry(String),
    /// The requested operation is not supported by the active backend.
    Unsupported(String),
    /// The framebuffer reported an unsupported bits-per-pixel value.
    UnsupportedBpp(u32),
    /// The supplied RGBA frame dimensions did not match the framebuffer geometry.
    DimensionMismatch {
        expected_width: u32,
        expected_height: u32,
        actual_width: u32,
        actual_height: u32,
    },
    /// The supplied RGBA buffer length did not match `width * height * 4`.
    BufferLengthMismatch {
        expected_len: usize,
        actual_len: usize,
    },
}

impl fmt::Display for DrmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "framebuffer I/O error: {err}"),
            Self::InvalidGeometry(msg) => write!(f, "invalid framebuffer geometry: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported DRM/EGL operation: {msg}"),
            Self::UnsupportedBpp(bpp) => write!(f, "unsupported framebuffer bits per pixel: {bpp}"),
            Self::DimensionMismatch {
                expected_width,
                expected_height,
                actual_width,
                actual_height,
            } => write!(
                f,
                "frame dimension mismatch: expected {expected_width}x{expected_height}, got {actual_width}x{actual_height}"
            ),
            Self::BufferLengthMismatch {
                expected_len,
                actual_len,
            } => write!(
                f,
                "RGBA buffer length mismatch: expected {expected_len} bytes, got {actual_len}"
            ),
        }
    }
}

impl std::error::Error for DrmError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for DrmError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Pure-`std` Linux framebuffer scanout writer supporting RGB565 (16 bpp) and BGRA8888 (32 bpp).
#[derive(Debug)]
pub struct LinuxFbScanout {
    fb_path: PathBuf,
    width: u32,
    height: u32,
    bpp: u32,
    frame_bytes: usize,
    presented_frames: u64,
    staging: Vec<u8>,
}

impl LinuxFbScanout {
    /// Creates a scanout writer targeting `fb_path` using geometry metadata from `sysfs_fb_root`.
    pub fn new(
        fb_path: impl Into<PathBuf>,
        sysfs_fb_root: impl Into<PathBuf>,
    ) -> Result<Self, DrmError> {
        let fb_path = fb_path.into();
        let sysfs_fb_root = sysfs_fb_root.into();

        let (width, height) = read_virtual_size(&sysfs_fb_root)?;
        let bpp = read_bpp(&sysfs_fb_root)?;
        let bytes_per_pixel = match bpp {
            16 => 2usize,
            32 => 4usize,
            other => return Err(DrmError::UnsupportedBpp(other)),
        };

        let frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(bytes_per_pixel))
            .ok_or_else(|| {
                DrmError::InvalidGeometry(format!(
                    "framebuffer byte size overflow for {width}x{height}@{bpp}bpp"
                ))
            })?;

        Ok(Self {
            fb_path,
            width,
            height,
            bpp,
            frame_bytes,
            presented_frames: 0,
            staging: Vec::new(),
        })
    }

    /// Targets `/dev/fb0` and `/sys/class/graphics/fb0`.
    pub fn default_linux() -> Result<Self, DrmError> {
        Self::new(DEFAULT_FB_PATH, DEFAULT_SYSFS_FB_ROOT)
    }

    /// Framebuffer width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Framebuffer height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Framebuffer bits per pixel (`16` or `32`).
    pub fn bpp(&self) -> u32 {
        self.bpp
    }

    /// Number of successfully presented frames (including `clear_black`).
    pub fn presented_frames(&self) -> u64 {
        self.presented_frames
    }

    /// Converts an RGBA8888 frame to the framebuffer pixel format and writes it from offset 0.
    pub fn present_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), DrmError> {
        if width != self.width || height != self.height {
            return Err(DrmError::DimensionMismatch {
                expected_width: self.width,
                expected_height: self.height,
                actual_width: width,
                actual_height: height,
            });
        }

        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                DrmError::InvalidGeometry(format!(
                    "RGBA buffer size overflow for {width}x{height}"
                ))
            })?;

        if rgba.len() != expected_len {
            return Err(DrmError::BufferLengthMismatch {
                expected_len,
                actual_len: rgba.len(),
            });
        }

        self.staging.clear();
        self.staging.reserve(self.frame_bytes);

        match self.bpp {
            16 => convert_rgba_to_rgb565_le(rgba, &mut self.staging),
            32 => convert_rgba_to_bgra8888(rgba, &mut self.staging),
            other => return Err(DrmError::UnsupportedBpp(other)),
        }

        write_frame(&self.fb_path, &self.staging)?;
        self.presented_frames = self.presented_frames.saturating_add(1);
        Ok(())
    }

    /// Writes a zeroed (black) frame from offset 0 and increments `presented_frames`.
    pub fn clear_black(&mut self) -> Result<(), DrmError> {
        self.staging.clear();
        self.staging.resize(self.frame_bytes, 0);

        write_frame(&self.fb_path, &self.staging)?;
        self.presented_frames = self.presented_frames.saturating_add(1);
        Ok(())
    }
}

fn read_virtual_size(sysfs_fb_root: &Path) -> Result<(u32, u32), DrmError> {
    let raw = fs::read_to_string(sysfs_fb_root.join("virtual_size"))?;
    let trimmed = raw.trim();
    let (w_str, h_str) = trimmed.split_once(',').ok_or_else(|| {
        DrmError::InvalidGeometry(format!("expected virtual_size 'W,H', got '{trimmed}'"))
    })?;

    let width = w_str.trim().parse::<u32>().map_err(|_| {
        DrmError::InvalidGeometry(format!("invalid virtual_size width in '{trimmed}'"))
    })?;
    let height = h_str.trim().parse::<u32>().map_err(|_| {
        DrmError::InvalidGeometry(format!("invalid virtual_size height in '{trimmed}'"))
    })?;

    if width == 0 || height == 0 {
        return Err(DrmError::InvalidGeometry(format!(
            "virtual_size dimensions must be non-zero, got {width}x{height}"
        )));
    }

    Ok((width, height))
}

fn read_bpp(sysfs_fb_root: &Path) -> Result<u32, DrmError> {
    let raw = fs::read_to_string(sysfs_fb_root.join("bits_per_pixel"))?;
    let trimmed = raw.trim();
    trimmed.parse::<u32>().map_err(|_| {
        DrmError::InvalidGeometry(format!("invalid bits_per_pixel value '{trimmed}'"))
    })
}

fn convert_rgba_to_rgb565_le(rgba: &[u8], out: &mut Vec<u8>) {
    for px in rgba.chunks_exact(4) {
        let r5 = u16::from(px[0]) >> 3;
        let g6 = u16::from(px[1]) >> 2;
        let b5 = u16::from(px[2]) >> 3;
        let rgb565 = (r5 << 11) | (g6 << 5) | b5;
        out.extend_from_slice(&rgb565.to_le_bytes());
    }
}

fn convert_rgba_to_bgra8888(rgba: &[u8], out: &mut Vec<u8>) {
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
}

fn write_frame(fb_path: &Path, bytes: &[u8]) -> Result<(), DrmError> {
    let mut file = OpenOptions::new().write(true).open(fb_path)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}
