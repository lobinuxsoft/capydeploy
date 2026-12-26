//! Deploy-related Tauri commands (game setup CRUD + upload).

use std::time::Duration;

use tauri::{AppHandle, Emitter, State};
use tokio::sync::mpsc::Receiver;
use tokio::time::Instant;

use capydeploy_hub_deploy::{DeployEvent, GameSetup};
use capydeploy_updater::progress::DEFAULT_INTERVAL as PROGRESS_INTERVAL;

use crate::agent_adapter::DeployAdapter;
use crate::state::HubState;
use crate::types::UploadProgressDto;

#[tauri::command]
pub async fn get_game_setups(state: State<'_, HubState>) -> Result<Vec<GameSetup>, String> {
    let cfg = state.config.lock().await;
    Ok(cfg.game_setups.clone())
}

#[tauri::command]
pub async fn add_game_setup(
    state: State<'_, HubState>,
    mut setup: GameSetup,
) -> Result<(), String> {
    if setup.id.is_empty() {
        setup.id = uuid::Uuid::new_v4().to_string();
    }
    let mut cfg = state.config.lock().await;
    cfg.game_setups.push(setup);
    cfg.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_game_setup(
    state: State<'_, HubState>,
    id: String,
    setup: GameSetup,
) -> Result<(), String> {
    let mut cfg = state.config.lock().await;
    if let Some(existing) = cfg.game_setups.iter_mut().find(|s| s.id == id) {
        *existing = setup;
        cfg.save().map_err(|e| e.to_string())
    } else {
        Err(format!("game setup '{id}' not found"))
    }
}

#[tauri::command]
pub async fn remove_game_setup(state: State<'_, HubState>, id: String) -> Result<(), String> {
    let mut cfg = state.config.lock().await;
    let len_before = cfg.game_setups.len();
    cfg.game_setups.retain(|s| s.id != id);
    if cfg.game_setups.len() == len_before {
        return Err(format!("game setup '{id}' not found"));
    }
    cfg.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn upload_game(
    app: AppHandle,
    state: State<'_, HubState>,
    id: String,
) -> Result<(), String> {
    let cfg = state.config.lock().await;
    let setup = cfg
        .game_setups
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| format!("game setup '{id}' not found"))?;
    drop(cfg);

    if let Ok(active) = crate::commands::ssh::active(&state).await {
        return upload_over_ssh(app, &state, active, setup).await;
    }

    let connected = state
        .connection_mgr
        .get_connected()
        .await
        .ok_or_else(|| "not connected to any agent".to_string())?;

    let mgr = state.connection_mgr.clone();
    let agent_id = connected.agent.info.id.clone();
    let adapter = DeployAdapter::with_agent_info(mgr, agent_id, &connected);

    let artwork = capydeploy_hub_deploy::build_artwork_assignment(&setup);
    let deploy_config = capydeploy_hub_deploy::DeployConfig { setup, artwork };

    let mut orchestrator = capydeploy_hub_deploy::DeployOrchestrator::new();

    // Store cancel token so the UI can trigger cancellation.
    {
        let mut guard = state.deploy_cancel.lock().await;
        *guard = Some(orchestrator.cancel_token());
    }

    let events_rx = orchestrator.take_events();

    // Keep the forwarder handle so the Completed/Failed event reaches the
    // frontend before the command returns.
    let forwarder = events_rx.map(|rx| spawn_progress_forwarder(app.clone(), rx));

    let results = orchestrator.deploy(deploy_config, vec![&adapter]).await;

    // Clear cancel token now that deploy is done.
    {
        let mut guard = state.deploy_cancel.lock().await;
        *guard = None;
    }

    // Drop the orchestrator (and its events_tx sender) so the forwarder
    // channel closes and the task can drain remaining events.
    drop(orchestrator);
    if let Some(handle) = forwarder {
        let _ = handle.await;
    }

    if let Some(result) = results.first()
        && !result.success
    {
        return Err(result
            .error
            .clone()
            .unwrap_or_else(|| "upload failed".into()));
    }

    Ok(())
}

/// Deploys to the selected SSH device, emitting the same `upload:progress` events.
async fn upload_over_ssh(
    app: AppHandle,
    state: &HubState,
    active: crate::state::ActiveSsh,
    setup: GameSetup,
) -> Result<(), String> {
    let artwork = capydeploy_hub_deploy::build_artwork_assignment(&setup);
    let config = capydeploy_hub_deploy::DeployConfig { setup, artwork };
    let cancel = tokio_util::sync::CancellationToken::new();
    *state.deploy_cancel.lock().await = Some(cancel.clone());

    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let forwarder = spawn_progress_forwarder(app, rx);
    let device_id = active.device.id.clone();
    let deploy = capydeploy_hub_deploy::SshDeploy::new(
        &active.session,
        &device_id,
        &active.device.install_path,
        cancel,
    );
    let result = deploy.deploy(&config, &tx).await;
    if result.is_ok() {
        capydeploy_hub_deploy::ssh_notify(
            &active.session,
            &format!("Installed {}", config.setup.name),
        )
        .await;
    }

    let terminal = match &result {
        Ok(_) => DeployEvent::Completed {
            agent_id: device_id.clone(),
        },
        Err(e) => DeployEvent::Failed {
            agent_id: device_id.clone(),
            error: e.to_string(),
        },
    };
    let _ = tx.send(terminal).await;
    drop(tx);
    let _ = forwarder.await;
    *state.deploy_cancel.lock().await = None;

    result.map(|_| ()).map_err(|e| e.to_string())
}

/// Forwards deploy events to the frontend as `upload:progress`.
fn spawn_progress_forwarder(
    app: AppHandle,
    rx: Receiver<DeployEvent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(forward_progress(rx, PROGRESS_INTERVAL, move |dto| {
        let _ = app.emit("upload:progress", &dto);
    }))
}

/// Sends at most one progress update per `interval`, always the newest one.
///
/// A fast network produces an update every few milliseconds. Each one restarts
/// the progress bar's transition, so sending them all leaves the bar behind the
/// percentage. A held update goes out when the interval ends, so the last step
/// ("Creating shortcut...") is never lost. The end is sent right away.
async fn forward_progress(
    mut rx: Receiver<DeployEvent>,
    interval: Duration,
    mut emit: impl FnMut(UploadProgressDto),
) {
    let mut held: Option<UploadProgressDto> = None;
    let mut next_send = Instant::now();
    loop {
        tokio::select! {
            event = rx.recv() => {
                let Some(event) = event else { break };
                let dto = progress_dto(event);
                if dto.done {
                    held = None;
                    emit(dto);
                } else {
                    held = Some(dto);
                }
            }
            () = tokio::time::sleep_until(next_send), if held.is_some() => {
                if let Some(dto) = held.take() {
                    emit(dto);
                }
                next_send = Instant::now() + interval;
            }
        }
    }
    if let Some(dto) = held {
        emit(dto);
    }
}

fn progress_dto(event: DeployEvent) -> UploadProgressDto {
    match event {
        DeployEvent::Progress {
            progress, status, ..
        } => UploadProgressDto {
            progress,
            status,
            error: None,
            done: false,
        },
        DeployEvent::Completed { .. } => UploadProgressDto {
            progress: 1.0,
            status: "completed".into(),
            error: None,
            done: true,
        },
        DeployEvent::Failed { error, .. } => UploadProgressDto {
            progress: 0.0,
            status: "failed".into(),
            error: Some(error),
            done: true,
        },
    }
}

#[tauri::command]
pub async fn cancel_upload(state: State<'_, HubState>) -> Result<(), String> {
    let mut guard = state.deploy_cancel.lock().await;
    if let Some(token) = guard.take() {
        token.cancel();
        tracing::info!("deploy cancelled by user");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(progress: f64, status: &str) -> DeployEvent {
        DeployEvent::Progress {
            agent_id: "a".into(),
            progress,
            status: status.into(),
        }
    }

    /// Runs the forwarder over `events`, sent `gap` apart.
    async fn forward(
        events: Vec<DeployEvent>,
        gap: Duration,
        interval: Duration,
    ) -> Vec<UploadProgressDto> {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let sender = tokio::spawn(async move {
            for event in events {
                tx.send(event).await.unwrap();
                tokio::time::sleep(gap).await;
            }
        });
        let mut seen = Vec::new();
        forward_progress(rx, interval, |dto| seen.push(dto)).await;
        sender.await.unwrap();
        seen
    }

    #[tokio::test]
    async fn a_burst_becomes_few_updates_and_ends_done() {
        let mut events: Vec<_> = (0..200)
            .map(|i| progress(f64::from(i) / 200.0, "Uploading"))
            .collect();
        events.push(DeployEvent::Completed {
            agent_id: "a".into(),
        });
        let seen = forward(events, Duration::ZERO, Duration::from_secs(60)).await;
        assert!(seen.len() <= 3, "sent {} updates", seen.len());
        assert!(seen.last().unwrap().done);
        assert!(seen.iter().rev().skip(1).all(|dto| !dto.done));
    }

    #[tokio::test]
    async fn a_held_step_goes_out_when_the_interval_ends() {
        // The second step arrives inside the interval and nothing follows it
        // for a while: it must still be shown.
        let events = vec![
            progress(0.85, "Sending"),
            progress(0.9, "Creating shortcut..."),
        ];
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let (seen_tx, mut seen_rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(forward_progress(
            rx,
            Duration::from_millis(50),
            move |dto| {
                let _ = seen_tx.send(dto);
            },
        ));
        for event in events {
            tx.send(event).await.unwrap();
        }
        let last = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let dto = seen_rx.recv().await.unwrap();
                if dto.status == "Creating shortcut..." {
                    break dto;
                }
            }
        })
        .await
        .unwrap();
        assert!((last.progress - 0.9).abs() < f64::EPSILON);
        drop(tx);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn nothing_is_sent_after_a_failure() {
        let events = vec![
            progress(0.5, "Uploading"),
            DeployEvent::Failed {
                agent_id: "a".into(),
                error: "no route".into(),
            },
        ];
        let seen = forward(events, Duration::ZERO, Duration::from_secs(60)).await;
        let last = seen.last().unwrap();
        assert!(last.done);
        assert_eq!(last.error.as_deref(), Some("no route"));
    }
}
