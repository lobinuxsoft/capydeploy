//! Read-only filesystem commands + cancel.

use tauri::State;

use capydeploy_protocol::constants::MessageType;
use capydeploy_protocol::messages::{FsDeleteRequest, FsListResponse, FsRenameRequest};

use crate::state::HubState;

use super::{FsTransferState, list_remote, mkdir_remote, send_and_check, ssh};

#[tauri::command]
pub async fn fs_list(
    state: State<'_, HubState>,
    path: String,
    show_hidden: bool,
) -> Result<FsListResponse, String> {
    list_remote(&state, &path, show_hidden).await
}

#[tauri::command]
pub async fn fs_mkdir(state: State<'_, HubState>, path: String) -> Result<(), String> {
    mkdir_remote(&state, &path).await
}

#[tauri::command]
pub async fn fs_delete(state: State<'_, HubState>, path: String) -> Result<(), String> {
    if let Some(session) = ssh::session(&state).await {
        return ssh::delete(&session, &path).await;
    }
    send_and_check(
        &state,
        MessageType::FsDelete,
        Some(&FsDeleteRequest { path }),
    )
    .await
}

#[tauri::command]
pub async fn fs_rename(
    state: State<'_, HubState>,
    old_path: String,
    new_path: String,
) -> Result<(), String> {
    if let Some(session) = ssh::session(&state).await {
        return ssh::Remote::open(&session)
            .await?
            .rename(&old_path, &new_path)
            .await;
    }
    send_and_check(
        &state,
        MessageType::FsRename,
        Some(&FsRenameRequest { old_path, new_path }),
    )
    .await
}

#[tauri::command]
pub async fn fs_cancel_transfer(fs_state: State<'_, FsTransferState>) -> Result<(), String> {
    let mut guard = fs_state.cancel.lock().await;
    if let Some(token) = guard.take() {
        token.cancel();
    }
    Ok(())
}
