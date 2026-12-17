//! Live streams from the connected SSH device, feeding the same frontend
//! events the Agent produces.

use std::collections::HashMap;
use std::sync::Arc;

use capydeploy_console_log::Collector as ConsoleCollector;
use capydeploy_hub_ssh::SshSession;
use capydeploy_protocol::console_log::{ConsoleLogBatch, ConsoleLogEntry, ConsoleLogStatusEvent};
use capydeploy_protocol::telemetry::{GameLogWrapperStatusEvent, TelemetryStatusEvent};
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;

use crate::state::HubState;

/// Steam's CEF debugger on the device; reached only through the tunnel.
const CEF_PORT: u16 = 8080;

/// Game output buffered between emits; overflow is dropped, never blocks the tail.
const GAME_LOG_QUEUE: usize = 1024;
const GAME_LOG_BATCH: usize = 200;

/// Handles to the device's live streams.
#[derive(Clone)]
pub struct SshStreams {
    pub cancel: CancellationToken,
    pub console: Arc<ConsoleCollector>,
    /// Game log tails by appID, each a child of `cancel`.
    pub game_logs: Arc<tokio::sync::Mutex<HashMap<u32, CancellationToken>>>,
}

/// Starts every stream; all of them stop when `cancel` fires.
pub async fn spawn(app: AppHandle, device_id: String, session: SshSession) -> SshStreams {
    let cancel = CancellationToken::new();
    let emitter = app.clone();
    let send = Box::new(move |batch: ConsoleLogBatch| {
        let _ = emitter.emit("consolelog:data", &batch);
    });
    // Without a tunnel the collector exists (for filter commands) but never starts.
    let console = match session.forward(CEF_PORT).await {
        Ok(tunnel) => {
            let console = Arc::new(ConsoleCollector::with_endpoint(
                send,
                tunnel.local_addr().to_string(),
            ));
            tokio::spawn(console_log(
                app.clone(),
                tunnel,
                Arc::clone(&console),
                cancel.clone(),
            ));
            console
        }
        Err(e) => {
            tracing::warn!("SSH console log unavailable: {e}");
            Arc::new(ConsoleCollector::new(send))
        }
    };
    tokio::spawn(telemetry(app, device_id, session, cancel.clone()));
    SshStreams {
        cancel,
        console,
        game_logs: Arc::default(),
    }
}

/// Status the frontend shows for an SSH console stream.
pub fn console_status(collector: &ConsoleCollector, enabled: bool) -> ConsoleLogStatusEvent {
    ConsoleLogStatusEvent {
        enabled,
        level_mask: collector.get_level_mask(),
    }
}

/// Keeps the tunnel open while the collector streams through it.
async fn console_log(
    app: AppHandle,
    tunnel: capydeploy_hub_ssh::Tunnel,
    console: Arc<ConsoleCollector>,
    cancel: CancellationToken,
) {
    console.start().await;
    let _ = app.emit("consolelog:status", console_status(&console, true));
    cancel.cancelled().await;
    console.stop().await;
    drop(tunnel);
}

async fn telemetry(
    app: AppHandle,
    device_id: String,
    session: SshSession,
    cancel: CancellationToken,
) {
    let interval = i32::try_from(capydeploy_hub_deploy::TELEMETRY_INTERVAL).unwrap_or(2);
    let _ = app.emit(
        "telemetry:status",
        TelemetryStatusEvent {
            enabled: true,
            interval,
        },
    );

    // The parser callback is sync; samples cross to async land through a channel.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<serde_json::Value>(8);
    let forward = {
        let app = app.clone();
        let device_id = device_id.clone();
        tokio::spawn(async move {
            while let Some(data) = rx.recv().await {
                let state = app.state::<HubState>();
                state
                    .telemetry_hub
                    .lock()
                    .await
                    .process_data(&device_id, &data);
                let _ = app.emit("telemetry:data", &data);
            }
        })
    };

    let result = capydeploy_hub_deploy::ssh_stream_telemetry(&session, &cancel, |data| {
        if let Ok(value) = serde_json::to_value(&data) {
            let _ = tx.try_send(value);
        }
    })
    .await;
    drop(tx);
    let _ = forward.await;

    app.state::<HubState>()
        .telemetry_hub
        .lock()
        .await
        .remove_agent(&device_id);
    // A cancelled stream belongs to a closed connection: the frontend already
    // reset, and a late "disabled" could land after a reconnect's "enabled".
    if cancel.is_cancelled() {
        return;
    }
    if let Err(e) = result {
        tracing::warn!("SSH telemetry stopped: {e}");
    }
    let _ = app.emit(
        "telemetry:status",
        TelemetryStatusEvent {
            enabled: false,
            interval,
        },
    );
}

/// Starts or stops following a game's log, and reports the enabled set.
pub async fn set_game_log(
    app: &AppHandle,
    streams: &SshStreams,
    session: &SshSession,
    app_id: u32,
    enabled: bool,
) {
    let mut tails = streams.game_logs.lock().await;
    if let Some(previous) = tails.remove(&app_id) {
        previous.cancel();
    }
    if enabled {
        let cancel = streams.cancel.child_token();
        tails.insert(app_id, cancel.clone());
        tokio::spawn(game_log(app.clone(), session.clone(), app_id, cancel));
    }
    let wrappers = tails.keys().map(|id| (*id, true)).collect();
    let _ = app.emit("gamelog:status", GameLogWrapperStatusEvent { wrappers });
}

/// Batches tailed lines so a chatty game doesn't emit one event per line.
async fn game_log(app: AppHandle, session: SshSession, app_id: u32, cancel: CancellationToken) {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<ConsoleLogEntry>(GAME_LOG_QUEUE);
    let emitter = app.clone();
    let forward = tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut entries = vec![first];
            while entries.len() < GAME_LOG_BATCH
                && let Ok(next) = rx.try_recv()
            {
                entries.push(next);
            }
            let _ = emitter.emit(
                "consolelog:data",
                &ConsoleLogBatch {
                    entries,
                    dropped: 0,
                },
            );
        }
    });
    let result = capydeploy_hub_deploy::ssh_tail_game_log(&session, app_id, &cancel, |entry| {
        let _ = tx.try_send(entry);
    })
    .await;
    drop(tx);
    let _ = forward.await;
    if let Err(e) = result
        && !cancel.is_cancelled()
    {
        tracing::warn!("game log tail for {app_id} stopped: {e}");
    }
}
