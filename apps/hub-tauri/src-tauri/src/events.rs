//! Background task that forwards `ConnectionEvent`s to the Tauri frontend.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tracing::{debug, warn};

use capydeploy_hub_connection::{ConnectionEvent, ConnectionManager, ConnectionState};
use capydeploy_protocol::console_log::ConsoleLogBatch;
use capydeploy_protocol::constants::MessageType;
use capydeploy_protocol::messages::OperationEvent;
use capydeploy_protocol::telemetry::TelemetryStatusEvent;

use crate::state::HubState;
use crate::types::{
    ConnectionStatusDto, DiscoveredAgentDto, PairingRequiredDto, ReconnectingDto, UploadProgressDto,
};

/// Main event loop that bridges Rust events to the Tauri frontend.
pub async fn event_loop(handle: AppHandle, mgr: Arc<ConnectionManager>) {
    let Some(mut rx) = mgr.take_events().await else {
        warn!("events already taken");
        return;
    };

    mgr.start_discovery(Duration::from_secs(5)).await;
    debug!("event loop started");

    while let Some(event) = rx.recv().await {
        match event {
            ConnectionEvent::AgentFound(agent) => {
                let dto = DiscoveredAgentDto::from(&agent);
                let _ = handle.emit("discovery:agent-found", &dto);
            }

            ConnectionEvent::AgentUpdated(agent) => {
                let dto = DiscoveredAgentDto::from(&agent);
                let _ = handle.emit("discovery:agent-found", &dto);
            }

            ConnectionEvent::AgentLost(id) => {
                let _ = handle.emit("discovery:agent-lost", &id);
            }

            ConnectionEvent::StateChanged { agent_id, state } => {
                let status = match state {
                    ConnectionState::Connected => {
                        if let Some(connected) = mgr.get_connected().await {
                            let dto = ConnectionStatusDto::from_connected(&connected);
                            let _ = handle.emit("connection:changed", &dto);

                            // Emit initial telemetry/console-log status from agent_status
                            // so the frontend doesn't have to wait for a push event.
                            let tel = TelemetryStatusEvent {
                                enabled: connected.status.telemetry_enabled,
                                interval: connected.status.telemetry_interval,
                            };
                            let _ = handle.emit("telemetry:status", &tel);

                            let cl = capydeploy_protocol::console_log::ConsoleLogStatusEvent {
                                enabled: connected.status.console_log_enabled,
                                level_mask: 15, // default mask (LOG|WARN|ERROR|INFO)
                            };
                            let _ = handle.emit("consolelog:status", &cl);

                            continue;
                        }
                        ConnectionStatusDto::disconnected()
                    }
                    _ => {
                        let mut dto = ConnectionStatusDto::disconnected();
                        dto.agent_id = agent_id;
                        dto
                    }
                };
                let _ = handle.emit("connection:changed", &status);
            }

            ConnectionEvent::PairingNeeded {
                agent_id,
                code,
                expires_in,
            } => {
                let dto = PairingRequiredDto {
                    agent_id,
                    code,
                    expires_in,
                };
                let _ = handle.emit("pairing:required", &dto);
            }

            ConnectionEvent::Reconnecting {
                agent_id,
                attempt,
                next_retry_secs,
            } => {
                let dto = ReconnectingDto {
                    agent_id,
                    attempt,
                    next_retry_secs,
                };
                let _ = handle.emit("connection:reconnecting", &dto);
            }

            ConnectionEvent::ProtocolWarning { agent_id, message } => {
                #[derive(serde::Serialize, Clone)]
                struct ProtocolWarningDto {
                    agent_id: String,
                    message: String,
                }
                let dto = ProtocolWarningDto { agent_id, message };
                let _ = handle.emit("protocol:version-warning", &dto);
            }

            ConnectionEvent::AgentEvent {
                agent_id: _,
                msg_type,
                message,
            } => {
                let state = handle.state::<HubState>();

                match msg_type {
                    MessageType::TelemetryData => {
                        if let Some(data) =
                            message.parse_payload::<serde_json::Value>().ok().flatten()
                        {
                            let _ = handle.emit("telemetry:data", &data);
                        }
                    }

                    MessageType::TelemetryStatus => {
                        if let Some(status) = message
                            .parse_payload::<TelemetryStatusEvent>()
                            .ok()
                            .flatten()
                        {
                            let _ = handle.emit("telemetry:status", &status);
                        }
                    }

                    MessageType::ConsoleLogData => {
                        if let Some(batch) =
                            message.parse_payload::<ConsoleLogBatch>().ok().flatten()
                        {
                            let _ = handle.emit("consolelog:data", &batch);
                        }
                    }

                    MessageType::ConsoleLogStatus => {
                        if let Some(status) = message
                            .parse_payload::<capydeploy_protocol::console_log::ConsoleLogStatusEvent>()
                            .ok()
                            .flatten()
                        {
                            let _ = handle.emit("consolelog:status", &status);
                        }
                    }

                    // The deploy pipeline on this side already reports progress for
                    // the whole install. The Agent's own count would make the bar
                    // jump between two scales.
                    MessageType::UploadProgress => {}

                    MessageType::GameLogWrapperStatus => {
                        if let Some(status) = message
                            .parse_payload::<capydeploy_protocol::telemetry::GameLogWrapperStatusEvent>()
                            .ok()
                            .flatten()
                        {
                            let _ = handle.emit("gamelog:status", &status);
                        }
                    }

                    MessageType::OperationEvent => {
                        if let Some(evt) = message.parse_payload::<OperationEvent>().ok().flatten()
                        {
                            // Only a failed install matters here: progress and the
                            // end of the install come from the deploy pipeline, and
                            // deletes report through their own command.
                            if let Some(reason) = install_failure(&evt)
                                && let Some(token) = state.deploy_cancel.lock().await.take()
                            {
                                debug!(
                                    "deploy cancelled: agent sent operation_event status={}",
                                    evt.status
                                );
                                // Say why before the pipeline ends as "cancelled".
                                let dto = UploadProgressDto {
                                    progress: 0.0,
                                    status: "failed".into(),
                                    error: Some(reason),
                                    done: true,
                                };
                                let _ = handle.emit("upload:progress", &dto);
                                token.cancel();
                            }
                        }
                    }

                    _ => {
                        debug!(msg_type = ?msg_type, "unhandled agent event");
                    }
                }
            }
        }
    }
}

/// The reason to show when the Agent reports that an install failed, or `None`
/// for any other operation event.
///
/// `message` is informative on every status ("Installation completed" too), so
/// only the status tells a failure apart.
fn install_failure(evt: &OperationEvent) -> Option<String> {
    let failed = matches!(evt.status.as_str(), "failed" | "error");
    if evt.event_type != "install" || !failed {
        return None;
    }
    Some(if evt.message.is_empty() {
        "The device stopped the install".into()
    } else {
        evt.message.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event_type: &str, status: &str, message: &str) -> OperationEvent {
        OperationEvent {
            event_type: event_type.into(),
            status: status.into(),
            game_name: "Game".into(),
            progress: 0.0,
            message: message.into(),
        }
    }

    #[test]
    fn a_completed_install_with_a_message_is_not_a_failure() {
        // What Agents up to v1.5.7 send after every successful install.
        let evt = event("install", "complete", "Instalación completada");
        assert_eq!(install_failure(&evt), None);
        assert_eq!(install_failure(&event("install", "progress", "")), None);
    }

    #[test]
    fn a_failed_install_keeps_its_reason() {
        assert_eq!(
            install_failure(&event("install", "failed", "Cancelled by user")).as_deref(),
            Some("Cancelled by user")
        );
        assert!(install_failure(&event("install", "error", "")).is_some());
    }

    #[test]
    fn deletes_never_touch_the_install() {
        assert_eq!(install_failure(&event("delete", "error", "boom")), None);
        assert_eq!(install_failure(&event("delete", "complete", "x")), None);
    }
}
