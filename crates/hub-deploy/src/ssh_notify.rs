//! Notifications on the SSH target, so whoever holds the handheld sees what the
//! Hub did. Best effort: a failed notification is logged, never returned.

use capydeploy_hub_ssh::{SshSession, sh_quote};
use capydeploy_steam::CefClient;

use crate::ssh_steam::connect_steam;

/// `k_EClientNotificationType_FriendMessage`: the only toast type verified to
/// show free text in Gaming Mode (41 `RemoteClientConnection` is hidden there).
const TOAST_FRIEND_MESSAGE: u8 = 8;

/// Steam's toast and the desktop notification both truncate long text.
const MAX_BODY: usize = 200;

/// Shows "CapyDeploy: <body>" on the target, as a Steam toast in Gaming Mode
/// or a desktop notification otherwise.
pub async fn notify(session: &SshSession, body: &str) {
    let body: String = body.chars().take(MAX_BODY).collect();
    let result = if in_gaming_mode(session).await {
        steam_toast(session, &body).await
    } else {
        desktop_notify(session, &body).await
    };
    if let Err(e) = result {
        tracing::warn!("failed to notify the device: {e}");
    }
}

/// Newer gamescope runs as `gamescope-wl` (the OneXFly does).
async fn in_gaming_mode(session: &SshSession) -> bool {
    session
        .exec("pgrep -x 'gamescope|gamescope-wl' >/dev/null")
        .await
        .is_ok_and(|out| out.status == 0)
}

async fn desktop_notify(session: &SshSession, body: &str) -> Result<(), String> {
    // A non-interactive SSH shell has no session bus address; the user bus is fixed.
    let cmd = format!(
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus notify-send -a CapyDeploy -i document-send CapyDeploy {}",
        sh_quote(body)
    );
    session.exec_ok(&cmd).await.map(|_| ()).map_err(|e| e.to_string())
}

async fn steam_toast(session: &SshSession, body: &str) -> Result<(), String> {
    let ready = connect_steam(session).await.map_err(|e| e.to_string())?;
    let cef = CefClient::with_endpoint(ready.tunnel.local_addr().to_string());
    let sender = steam_id64(&ready.layout.user_id).unwrap_or(0);
    let bytes = friend_message(body, sender)
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // NotificationStore is Valve-internal: check it before calling it.
    let js = format!(
        "(() => {{ const s = window.NotificationStore; if (typeof s?.OnNotification !== 'function') return false; \
         s.OnNotification(s.m_nNextTestNotificationID++, {TOAST_FRIEND_MESSAGE}, new Uint8Array([{bytes}])); return true; }})()"
    );
    match cef.evaluate(&js).await.map_err(|e| e.to_string())? {
        serde_json::Value::Bool(true) => Ok(()),
        _ => Err("Steam has no NotificationStore".into()),
    }
}

/// SteamID64 of an individual account: the "friend" whose avatar the toast shows.
/// The `icon` field is ignored; an unknown id gets the "?" avatar.
fn steam_id64(account_id: &str) -> Option<u64> {
    const INDIVIDUAL_BASE: u64 = 76_561_197_960_265_728;
    account_id.parse::<u32>().ok().and_then(|id| INDIVIDUAL_BASE.checked_add(u64::from(id)))
}

/// `CClientNotificationFriendMessage { tag = 1, steamid = 2, title = 3, body = 4 }`.
fn friend_message(body: &str, sender: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let sender = sender.to_string();
    for (field, value) in [(1, "capydeploy"), (2, sender.as_str()), (3, "CapyDeploy"), (4, body)] {
        out.push((field << 3) | 2);
        put_varint(&mut out, value.len() as u64);
        out.extend_from_slice(value.as_bytes());
    }
    out
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_bodies_use_varint_lengths() {
        let msg = friend_message(&"x".repeat(150), 0);
        let body_tag = msg.iter().rposition(|b| *b == (4 << 3) | 2).unwrap();
        assert_eq!(&msg[body_tag + 1..body_tag + 3], &[0x96, 0x01]);
    }

    #[test]
    fn account_id_becomes_steam_id64() {
        assert_eq!(steam_id64("301088451"), Some(76_561_198_261_354_179));
        assert_eq!(steam_id64("1;rm"), None);
    }
}
