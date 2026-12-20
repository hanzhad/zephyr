use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;

/// Default inactivity timeout (30 minutes) before automatic TV + stick standby.
pub const DEFAULT_IDLE_STANDBY_SECS: u64 = 1800;

#[derive(Debug, Clone, Parser)]
#[command(name = "tvos-core", about = "tvOS Core daemon and runtime")]
pub struct Cli {
    /// Run with headless DRM/audio/CEC/network backends (for WSL2 & CI)
    #[arg(long, default_value_t = false)]
    pub headless: bool,

    /// Optional DRM/KMS device path for live HDMI GBM/EGL scanout (e.g. /dev/dri/card0)
    #[arg(long)]
    pub drm: Option<PathBuf>,

    /// Fetch live SWEET.TV catalog and EPG directly from https://api.sweet.tv/
    #[arg(long, default_value_t = false)]
    pub sweettv_live: bool,

    /// Optional path to SWEET.TV settings.xml containing bearer token (enables live API)
    #[arg(long)]
    pub sweettv_settings: Option<PathBuf>,

    /// Fetch live YouTube catalog directly from YouTube API instead of offline fixtures
    #[arg(long, default_value_t = false)]
    pub youtube_live: bool,

    /// Mirror KEY_INPUT events over /ws so a browser split-screen canvas mirrors remote navigation
    #[arg(long, default_value_t = false)]
    pub mirror_keys_to_ws: bool,

    /// HTTP/WebSocket bind address (e.g. 0.0.0.0:8080 or 127.0.0.1:0)
    #[arg(long, default_value = "0.0.0.0:8080")]
    pub bind: String,

    /// Optional path to compiled tv-shell.js QuickJS bundle
    #[arg(long)]
    pub tv_shell: Option<PathBuf>,

    /// Optional path to built Phone Remote static dist/ directory
    #[arg(long)]
    pub remote_dist: Option<PathBuf>,

    /// Optional persistent data directory for SQLite WAL stores & tmpfs cache
    #[arg(long)]
    pub data_dir: Option<PathBuf>,

    /// Total RamStore memory budget in megabytes (40..=50 MB in production)
    #[arg(long, default_value_t = 45)]
    pub ram_cap_mb: usize,

    /// Auto-standby timeout in seconds after inactivity (0 disables auto-standby)
    #[arg(long, default_value_t = DEFAULT_IDLE_STANDBY_SECS)]
    pub idle_standby_secs: u64,

    /// Run full live HTTP/WS + QuickJS/EGL E2E self-check and exit 0
    #[arg(long, default_value_t = false)]
    pub smoke_e2e: bool,
}

impl Cli {
    pub fn bind_socket_addr(&self) -> Result<SocketAddr, std::net::AddrParseError> {
        self.bind.parse()
    }
}
