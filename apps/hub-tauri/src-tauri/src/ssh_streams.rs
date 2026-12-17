//! Live streams from the connected SSH device, feeding the same frontend
//! events the Agent produces.

use capydeploy_hub_ssh::SshSession;
use capydeploy_protocol::telemetry::TelemetryStatusEvent;
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;

use crate::state::HubState;

/// Starts every stream; all of them stop when `cancel` fires.
pub fn spawn(app: AppHandle, device_id: String, session: SshSession, cancel: CancellationToken) {
    tokio::spawn(telemetry(app, device_id, session, cancel));
}

async fn telemetry(app: AppHandle, device_id: String, session: SshSession, cancel: CancellationToken) {
    let interval = i32::try_from(capydeploy_hub_deploy::TELEMETRY_INTERVAL).unwrap_or(2);
    let _ = app.emit("telemetry:status", TelemetryStatusEvent { enabled: true, interval });

    // The parser callback is sync; samples cross to async land through a channel.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<serde_json::Value>(8);
    let forward = {
        let app = app.clone();
        let device_id = device_id.clone();
        tokio::spawn(async move {
            while let Some(data) = rx.recv().await {
                let state = app.state::<HubState>();
                state.telemetry_hub.lock().await.process_data(&device_id, &data);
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

    app.state::<HubState>().telemetry_hub.lock().await.remove_agent(&device_id);
    // A cancelled stream belongs to a closed connection: the frontend already
    // reset, and a late "disabled" could land after a reconnect's "enabled".
    if cancel.is_cancelled() {
        return;
    }
    if let Err(e) = result {
        tracing::warn!("SSH telemetry stopped: {e}");
    }
    let _ = app.emit("telemetry:status", TelemetryStatusEvent { enabled: false, interval });
}
