//! Steam layout and housekeeping on the target, over SSH.

use crate::exec::sh_quote;
use crate::{SshError, SshSession};

/// File that makes Steam open its CEF debugger on `127.0.0.1:8080`.
pub const CEF_DEBUG_FILE: &str = ".cef-enable-remote-debugging";

/// Steam paths on the target, all resolved to real paths.
#[derive(Debug, Clone)]
pub struct SteamLayout {
    /// `$HOME` with symlinks resolved: on OSTree `/home` points to `/var/home`,
    /// and pressure-vessel cannot launch a shortcut under the symlink (#254).
    pub home: String,
    pub steam_dir: String,
    pub user_id: String,
}

impl SteamLayout {
    pub fn config_dir(&self) -> String {
        format!("{}/userdata/{}/config", self.steam_dir, self.user_id)
    }

    pub fn grid_dir(&self) -> String {
        format!("{}/grid", self.config_dir())
    }

    pub fn shortcuts_vdf(&self) -> String {
        format!("{}/shortcuts.vdf", self.config_dir())
    }

    /// Expands a leading `~` against the real home.
    pub fn expand(&self, path: &str) -> String {
        match path.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", self.home),
            None => path.to_owned(),
        }
    }
}

/// Same candidates as the Decky plugin's `get_steam_dir`, in the same order.
/// Users prefer one that already has shortcuts, else the first numeric id.
const LAYOUT_SCRIPT: &str = r#"set -e
h=$(realpath "$HOME")
echo "HOME=$h"
for d in "$h/.steam/steam" "$h/.local/share/Steam" "$h/.var/app/com.valvesoftware.Steam/.steam/steam"; do
  if [ -d "$d" ]; then s=$(realpath "$d"); echo "STEAM=$s"; break; fi
done
[ -n "$s" ] || exit 0
for u in "$s"/userdata/*/; do
  id=$(basename "$u")
  case "$id" in ''|0|*[!0-9]*) continue;; esac
  if [ -f "$u/config/shortcuts.vdf" ]; then echo "USER=$id"; else echo "ALT=$id"; fi
done"#;

impl SshSession {
    /// Finds Steam and its active user on the target.
    pub async fn steam_layout(&self) -> Result<SteamLayout, SshError> {
        let out = self.exec_ok(LAYOUT_SCRIPT).await?;
        parse_layout(&out)
    }

    /// Whether a Steam client process is running on the target.
    pub async fn steam_running(&self) -> Result<bool, SshError> {
        Ok(self.exec("pgrep -x steam >/dev/null").await?.status == 0)
    }

    /// Whether a gamescope session (Gaming Mode) is running; newer gamescope is `gamescope-wl`.
    pub async fn in_gaming_mode(&self) -> bool {
        self.exec("pgrep -x 'gamescope|gamescope-wl' >/dev/null")
            .await
            .is_ok_and(|out| out.status == 0)
    }

    /// Starts Steam in the user's graphical session. `systemd-run --user` takes
    /// the session's DISPLAY; a plain SSH child would have none.
    pub async fn start_steam(&self) -> Result<(), SshError> {
        self.exec_ok("systemd-run --user --collect --quiet steam")
            .await?;
        Ok(())
    }

    /// Whether Steam was told to open its CEF debugger.
    pub async fn cef_debug_enabled(&self, layout: &SteamLayout) -> Result<bool, SshError> {
        let path = format!("{}/{CEF_DEBUG_FILE}", layout.steam_dir);
        Ok(self
            .exec(&format!("test -e {}", sh_quote(&path)))
            .await?
            .status
            == 0)
    }

    /// Creates the CEF debug file. Takes effect only after Steam restarts.
    pub async fn enable_cef_debug(&self, layout: &SteamLayout) -> Result<(), SshError> {
        let path = format!("{}/{CEF_DEBUG_FILE}", layout.steam_dir);
        self.exec_ok(&format!("touch {}", sh_quote(&path))).await?;
        Ok(())
    }

    /// Marks a file executable.
    pub async fn make_executable(&self, path: &str) -> Result<(), SshError> {
        self.exec_ok(&format!("chmod 755 -- {}", sh_quote(path)))
            .await?;
        Ok(())
    }

    /// Deletes `dir` recursively, only if it sits strictly inside `root`.
    pub async fn remove_within(&self, root: &str, dir: &str) -> Result<(), SshError> {
        if !is_within(root, dir) {
            return Err(SshError::Invalid(format!(
                "refusing to delete outside {root}"
            )));
        }
        self.exec_ok(&format!("rm -rf -- {}", sh_quote(dir)))
            .await?;
        Ok(())
    }
}

fn parse_layout(out: &str) -> Result<SteamLayout, SshError> {
    let mut home = None;
    let mut steam = None;
    let mut user = None;
    let mut alt = None;
    for line in out.lines() {
        match line.split_once('=') {
            Some(("HOME", v)) => home = Some(v),
            Some(("STEAM", v)) => steam = Some(v),
            Some(("USER", v)) if user.is_none() => user = Some(v),
            Some(("ALT", v)) if alt.is_none() => alt = Some(v),
            _ => {}
        }
    }

    let home = home
        .filter(|h| is_absolute(h))
        .ok_or_else(|| SshError::Invalid("could not resolve the home directory".into()))?;
    let steam_dir = steam
        .filter(|s| is_absolute(s))
        .ok_or_else(|| SshError::Invalid("Steam is not installed for this user".into()))?;
    let user_id = user
        .or(alt)
        .filter(|u| !u.is_empty() && u.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| SshError::Invalid("no Steam user has logged in yet".into()))?;

    Ok(SteamLayout {
        home: home.to_owned(),
        steam_dir: steam_dir.to_owned(),
        user_id: user_id.to_owned(),
    })
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') && !path.contains(['\n', '\0'])
}

/// True when `path` is a real descendant of `root` (no `..`, not `root` itself).
pub fn is_within(root: &str, path: &str) -> bool {
    let root = root.trim_end_matches('/');
    is_absolute(root)
        && root.len() > 1
        && path
            .strip_prefix(root)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| !rest.is_empty() && !rest.split('/').any(|p| p == ".." || p == "."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_prefers_user_with_shortcuts() {
        let out =
            "HOME=/var/home/lobby\nSTEAM=/var/home/lobby/.local/share/Steam\nALT=111\nUSER=222\n";
        let layout = parse_layout(out).unwrap();
        assert_eq!(layout.home, "/var/home/lobby");
        assert_eq!(layout.user_id, "222");
        assert_eq!(layout.expand("~/Games"), "/var/home/lobby/Games");
    }

    #[test]
    fn missing_steam_is_an_error() {
        assert!(parse_layout("HOME=/home/x\n").is_err());
        assert!(parse_layout("HOME=/home/x\nSTEAM=/s\nUSER=1;rm\n").is_err());
    }

    #[test]
    fn deletes_stay_inside_root() {
        assert!(is_within("/home/u/Games", "/home/u/Games/Foo"));
        assert!(!is_within("/home/u/Games", "/home/u/Games"));
        assert!(!is_within("/home/u/Games", "/home/u/Games/../.ssh"));
        assert!(!is_within("/home/u/Games", "/home/u/GamesX"));
        assert!(!is_within("/", "/etc"));
    }
}
