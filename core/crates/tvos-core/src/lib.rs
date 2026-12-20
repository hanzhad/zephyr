//! `tvos-core` — Single-process daemon wiring all tvOS subsystems and HTTP/WebSocket transport.

pub mod cli;
pub mod diagnostics;
pub mod runtime;
pub mod scene_actor;
pub mod seed;

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tvos_protocol::{AbrCap, CoreEvent, PlaybackMode, decode_preview_frame};
use tvos_server::{DEFAULT_PLAYBACK_TICK_MS, ServerConfig, start_server};

pub use cli::Cli;
pub use runtime::{CoreConfig, CoreRuntime};

pub async fn run_daemon(cli: Cli) -> Result<(), String> {
    let bind_addr = cli
        .bind_socket_addr()
        .map_err(|e| format!("invalid --bind address '{}': {e}", cli.bind))?;

    let runtime = CoreRuntime::new(CoreConfig {
        headless: cli.headless,
        drm_device: if cli.headless { None } else { cli.drm.clone() },
        data_dir: cli.data_dir.clone(),
        ram_cap_mb: cli.ram_cap_mb,
        tv_shell_path: cli.tv_shell.clone(),
        sweettv_live: cli.sweettv_live || cli.sweettv_settings.is_some(),
        sweettv_settings: cli.sweettv_settings.clone(),
        youtube_live: cli.youtube_live,
        idle_standby_secs: cli.idle_standby_secs,
    })
    .await?;

    let server = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr,
            remote_dist: cli.remote_dist.clone(),
            playback_tick_interval: Duration::from_millis(DEFAULT_PLAYBACK_TICK_MS),
            mirror_keys_to_ws: cli.mirror_keys_to_ws,
            image_proxy_allowlist: tvos_server::CoreBackend::image_proxy_allowlist(runtime.as_ref()),
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    tracing::info!(addr = %server.local_addr(), "tvos-core daemon listening");

    let notifier = diagnostics::SdNotifier::from_env();
    if let Err(err) = notifier.notify_ready() {
        tracing::warn!(error = %err, "sd_notify READY=1 failed");
    }

    let watchdog_task = notifier.is_enabled().then(|| {
        let wd = notifier.clone();
        tokio::spawn(async move {
            let (probe, thresholds) = (diagnostics::LinuxHardwareProbe::new(), diagnostics::HealthThresholds::default());
            let mut ticker = tokio::time::interval(Duration::from_secs(15));
            loop {
                ticker.tick().await;
                let (p, n) = (probe.clone(), wd.clone());
                let _ = tokio::task::spawn_blocking(move || diagnostics::publish_health_watchdog(&n, &p, &thresholds)).await;
            }
        })
    });

    wait_for_shutdown_signal().await?;

    if let Some(task) = watchdog_task {
        task.abort();
    }
    if let Err(err) = notifier.notify_stopping() {
        tracing::warn!(error = %err, "sd_notify STOPPING=1 failed");
    }
    tracing::info!("shutting down tvos-core daemon");
    server.shutdown().await;
    runtime.shutdown().await;
    if let Err(err) = runtime.quick_resume_store().flush() {
        tracing::warn!(error = %err, "quick_resume WAL flush failed during shutdown");
    }
    drop(runtime);
    Ok(())
}

async fn wait_for_shutdown_signal() -> Result<(), String> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm =
            signal(SignalKind::terminate()).map_err(|e| format!("sigterm handler: {e}"))?;
        tokio::select! {
            res = tokio::signal::ctrl_c() => {
                res.map_err(|e| format!("ctrl_c handler: {e}"))?;
                tracing::info!("received SIGINT");
            }
            _ = sigterm.recv() => {
                tracing::info!("received SIGTERM");
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c()
            .await
            .map_err(|e| format!("ctrl_c handler: {e}"))?;
        tracing::info!("received SIGINT");
        Ok(())
    }
}

pub async fn run_smoke_e2e(cli: Cli) -> Result<(), String> {
    let bind_addr = cli
        .bind_socket_addr()
        .map_err(|e| format!("invalid --bind address '{}': {e}", cli.bind))?;

    let runtime = CoreRuntime::new(CoreConfig {
        headless: cli.headless,
        drm_device: None,
        data_dir: cli.data_dir.clone(),
        ram_cap_mb: cli.ram_cap_mb,
        tv_shell_path: cli.tv_shell.clone(),
        sweettv_live: cli.sweettv_live || cli.sweettv_settings.is_some(),
        sweettv_settings: cli.sweettv_settings.clone(),
        youtube_live: cli.youtube_live,
        idle_standby_secs: 0,
    })
    .await?;

    let server = start_server(
        Arc::clone(&runtime) as Arc<dyn tvos_server::CoreBackend>,
        ServerConfig {
            bind_addr,
            remote_dist: cli.remote_dist.clone(),
            playback_tick_interval: Duration::from_millis(DEFAULT_PLAYBACK_TICK_MS),
            mirror_keys_to_ws: cli.mirror_keys_to_ws,
            image_proxy_allowlist: tvos_server::CoreBackend::image_proxy_allowlist(runtime.as_ref()),
        },
    )
    .await
    .map_err(|e| e.to_string())?;

    let local_addr = server.local_addr();
    let res = run_smoke_checks(local_addr).await;

    server.shutdown().await;
    runtime.shutdown().await;
    res
}

async fn run_smoke_checks(addr: std::net::SocketAddr) -> Result<(), String> {
    let ws_url = format!("ws://{addr}/ws");
    let (mut ws, _) = connect_async(&ws_url)
        .await
        .map_err(|e| format!("smoke WS connect: {e}"))?;

    let mut saw_welcome = false;
    let mut saw_system = false;
    let mut saw_cast = false;
    let mut saw_quick_resume = false;
    let mut saw_onboarding = false;
    let mut saw_epg = false;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !(saw_welcome
        && saw_system
        && saw_cast
        && saw_quick_resume
        && saw_onboarding
        && saw_epg)
    {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .map_err(|_| "timeout waiting for initial WS events".to_owned())?
            .ok_or_else(|| "WS closed during startup".to_owned())?
            .map_err(|e| format!("WS recv error: {e}"))?;

        if let Message::Text(txt) = msg
            && let Ok(ev) = serde_json::from_str::<CoreEvent>(&txt)
        {
            match ev {
                CoreEvent::Welcome {
                    protocol_version, ..
                } => {
                    if protocol_version != 1 {
                        return Err(format!("expected protocolVersion 1, got {protocol_version}"));
                    }
                    saw_welcome = true;
                }
                CoreEvent::SystemState { .. } => saw_system = true,
                CoreEvent::CastState { .. } => saw_cast = true,
                CoreEvent::QuickResumeList { .. } => saw_quick_resume = true,
                CoreEvent::OnboardingState { .. } => saw_onboarding = true,
                CoreEvent::EpgSlice { .. } => saw_epg = true,
                _ => {}
            }
        }
    }

    ws.send(Message::Text(
        r#"{"type":"PLAY_CHANNEL","txId":1,"channelId":"ch_stb"}"#.into(),
    ))
    .await
    .map_err(|e| format!("send PLAY_CHANNEL: {e}"))?;

    wait_for_player_state(&mut ws, |p| {
        p.last_ack_tx_id == 1 && p.mode == PlaybackMode::Live
    })
    .await?;

    ws.send(Message::Text(
        r#"{"type":"SET_SPEED","txId":2,"speed":2}"#.into(),
    ))
    .await
    .map_err(|e| format!("send SET_SPEED: {e}"))?;

    wait_for_player_state(&mut ws, |p| {
        p.last_ack_tx_id == 2 && p.abr_cap == Some(AbrCap::P720)
    })
    .await?;

    ws.send(Message::Text(
        r#"{"type":"SET_PREVIEW_STREAM","enabled":true,"fps":10}"#.into(),
    ))
    .await
    .map_err(|e| format!("send SET_PREVIEW_STREAM: {e}"))?;

    let preview_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let msg = tokio::time::timeout_at(preview_deadline, ws.next())
            .await
            .map_err(|_| "timeout waiting for 0x02 preview frame".to_owned())?
            .ok_or_else(|| "WS closed while waiting preview".to_owned())?
            .map_err(|e| format!("WS recv error: {e}"))?;
        if let Message::Binary(bytes) = msg {
            let frame = decode_preview_frame(&bytes)
                .map_err(|e| format!("decode 0x02 frame: {e}"))?;
            if !frame.drm_masked {
                return Err("expected drmMasked = true during encrypted playback".to_owned());
            }
            if !frame.jpeg.starts_with(&[0xFF, 0xD8]) || !frame.jpeg.ends_with(&[0xFF, 0xD9]) {
                return Err("preview frame does not contain valid JPEG markers".to_owned());
            }
            break;
        }
    }

    let health_body = http_get_body(addr, "/health").await?;
    let health_val: serde_json::Value =
        serde_json::from_slice(&health_body).map_err(|e| format!("health json: {e}"))?;
    if health_val["status"] != "ok" || health_val["protocolVersion"] != 1 {
        return Err(format!("unexpected /health payload: {health_val}"));
    }

    let logo_body = http_get_body(addr, "/cache/logo/ch_stb").await?;
    if logo_body.is_empty() {
        return Err("empty /cache/logo/ch_stb body".to_owned());
    }

    let _ = ws.close(None).await;
    tracing::info!(addr = %addr, "smoke-e2e verification passed");
    Ok(())
}

async fn wait_for_player_state<S, F>(ws: &mut S, pred: F) -> Result<(), String>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
    F: Fn(&tvos_protocol::PlayerSnapshot) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .map_err(|_| "timeout waiting for PLAYER_STATE".to_owned())?
            .ok_or_else(|| "WS closed waiting for PLAYER_STATE".to_owned())?
            .map_err(|e| format!("WS recv: {e}"))?;

        if let Message::Text(txt) = msg
            && let Ok(CoreEvent::PlayerState { player }) = serde_json::from_str::<CoreEvent>(&txt)
            && pred(&player)
        {
            return Ok(());
        }
    }
}

async fn http_get_body(addr: std::net::SocketAddr, path: &str) -> Result<Vec<u8>, String> {
    let mut stream = TcpStream::connect(addr)
        .await
        .map_err(|e| format!("HTTP connect {path}: {e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("HTTP write {path}: {e}"))?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| format!("HTTP read {path}: {e}"))?;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| format!("malformed HTTP response for {path}"))?;
    let head = String::from_utf8_lossy(&buf[..split]);
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(format!("non-200 HTTP response for {path}: {head}"));
    }
    Ok(buf[split + 4..].to_vec())
}
