use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Interval, MissedTickBehavior};
use tvos_protocol::{
    ClientCommand, CommandErrorCode, CoreEvent, PreviewFps, contains_secret_pattern,
    decode_touch_delta, encode_preview_frame, parse_client_command,
};

use crate::backend::CoreBackend;

#[derive(Clone)]
pub struct WsState {
    pub backend: Arc<dyn CoreBackend>,
    pub mirror_keys_to_ws: bool,
}

pub async fn ws_handler(ws: WebSocketUpgrade, State(state): State<WsState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state.backend, state.mirror_keys_to_ws))
}

fn preview_interval(fps: u8) -> Interval {
    let period_ms = if fps == 15 { 67 } else { 100 };
    let mut iv = tokio::time::interval(Duration::from_millis(period_ms));
    iv.set_missed_tick_behavior(MissedTickBehavior::Skip);
    iv
}

async fn next_preview_tick(interval: &mut Option<Interval>) {
    match interval {
        Some(iv) => {
            iv.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

async fn send_preview_frame(socket: &mut WebSocket, backend: &dyn CoreBackend) -> bool {
    if let Some(frame) = backend.capture_preview_frame().await {
        match encode_preview_frame(&frame) {
            Ok(packet) => {
                if socket.send(Message::binary(packet)).await.is_err() {
                    return false;
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to encode 0x02 preview frame");
            }
        }
    }
    true
}

async fn handle_socket(
    mut socket: WebSocket,
    backend: Arc<dyn CoreBackend>,
    mirror_keys_to_ws: bool,
) {
    let mut event_rx = backend.subscribe_events();

    for ev in backend.initial_connect_events() {
        match serde_json::to_string(&ev) {
            Ok(json) => {
                if socket.send(Message::text(json)).await.is_err() {
                    return;
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to serialize initial CoreEvent");
            }
        }
    }

    let mut preview_timer: Option<Interval> = None;
    let (direct_tx, mut direct_rx) = mpsc::unbounded_channel::<Vec<CoreEvent>>();

    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let Some(Ok(msg)) = incoming else {
                    break;
                };
                match msg {
                    Message::Text(text) => {
                        match parse_client_command(text.as_str()) {
                            Ok(ClientCommand::SetPreviewStream { enabled, fps }) => {
                                if enabled {
                                    let fps_num = fps.map(PreviewFps::as_u8).unwrap_or(10);
                                    let mut iv = preview_interval(fps_num);
                                    // Consume the immediate first tick so periodic ticks pace after the immediate capture.
                                    iv.tick().await;
                                    preview_timer = Some(iv);
                                    if !send_preview_frame(&mut socket, backend.as_ref()).await {
                                        break;
                                    }
                                } else {
                                    preview_timer = None;
                                }
                            }
                            Ok(ClientCommand::SendText { tx_id, ref text, .. })
                                if text.chars().count() > 160
                                    || contains_secret_pattern(text) =>
                            {
                                let reason = if text.chars().count() > 160 {
                                    "text exceeds 160 characters"
                                } else {
                                    "secret pattern refused in text"
                                };
                                let err_ev = CoreEvent::CommandError {
                                    tx_id,
                                    code: CommandErrorCode::InvalidCommand,
                                    message: reason.to_owned(),
                                };
                                if let Ok(json) = serde_json::to_string(&err_ev)
                                    && socket.send(Message::text(json)).await.is_err()
                                {
                                    return;
                                }
                            }
                            Ok(cmd) => {
                                let is_async_network_cmd = matches!(
                                    cmd,
                                    ClientCommand::LoadCatalog { .. }
                                        | ClientCommand::LoadVodDetail { .. }
                                        | ClientCommand::SubscribeEpg { .. }
                                );
                                if is_async_network_cmd {
                                    let bg_backend = Arc::clone(&backend);
                                    let bg_tx = direct_tx.clone();
                                    tokio::spawn(async move {
                                        let direct_events = bg_backend.handle_command(cmd).await;
                                        if !direct_events.is_empty() {
                                            let _ = bg_tx.send(direct_events);
                                        }
                                    });
                                } else {
                                    let mirrored_key_json = match &cmd {
                                        ClientCommand::KeyInput { key, repeat }
                                            if mirror_keys_to_ws =>
                                        {
                                            serde_json::to_string(&serde_json::json!({
                                                "type": "KEY_INPUT",
                                                "key": key,
                                                "repeat": repeat,
                                            }))
                                            .ok()
                                        }
                                        _ => None,
                                    };
                                    let direct_events = backend.handle_command(cmd).await;
                                    for ev in direct_events {
                                        if let Ok(json) = serde_json::to_string(&ev)
                                            && socket.send(Message::text(json)).await.is_err()
                                        {
                                            return;
                                        }
                                    }
                                    if let Some(json) = mirrored_key_json
                                        && socket.send(Message::text(json)).await.is_err()
                                    {
                                        return;
                                    }
                                }
                            }
                            Err(parse_err) => {
                                if let Some(err_ev) = parse_err.to_core_event() {
                                    if let Ok(json) = serde_json::to_string(&err_ev)
                                        && socket.send(Message::text(json)).await.is_err()
                                    {
                                        return;
                                    }
                                } else {
                                    tracing::debug!(error = %parse_err, "malformed WS command without txId");
                                }
                            }
                        }
                    }
                    Message::Binary(bytes) => {
                        match decode_touch_delta(bytes.as_ref()) {
                            Ok(frame) => {
                                let _ = backend.handle_touch_delta(frame).await;
                            }
                            Err(err) => {
                                tracing::debug!(error = %err, "ignoring invalid binary WS frame");
                            }
                        }
                    }
                    Message::Ping(payload) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Message::Pong(_) => {}
                    Message::Close(_) => break,
                }
            }
            Some(direct_events) = direct_rx.recv() => {
                for ev in direct_events {
                    if let Ok(json) = serde_json::to_string(&ev)
                        && socket.send(Message::text(json)).await.is_err()
                    {
                        return;
                    }
                }
            }
            broadcast_res = event_rx.recv() => {
                match broadcast_res {
                    Ok(ev) => {
                        if let Ok(json) = serde_json::to_string(&ev)
                            && socket.send(Message::text(json)).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(skipped, "WS client lagged on broadcast channel");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = next_preview_tick(&mut preview_timer) => {
                if !send_preview_frame(&mut socket, backend.as_ref()).await {
                    break;
                }
            }
        }
    }
}
