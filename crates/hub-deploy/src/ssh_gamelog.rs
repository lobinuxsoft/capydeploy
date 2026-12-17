//! Game log wrapper on an SSH device: the Agent's script and launch-option
//! injection, plus a remote tail that follows each new run's log file.

use capydeploy_game_log::{LOG_DIR_NAME, WRAPPER_SCRIPT, classify_level};
use capydeploy_hub_ssh::{SshSession, sh_quote};
use capydeploy_protocol::console_log::ConsoleLogEntry;
use capydeploy_steam::CefClient;
use tokio_util::sync::CancellationToken;

use crate::DeployError;
use crate::ssh::{ssh_err, steam_err};
use crate::ssh_steam::connect_steam;

/// Same file name the Agent installs, in the same log directory.
const SCRIPT_NAME: &str = "capydeploy-game-wrapper.sh";

/// Lines longer than this are cut; a game can print anything.
const MAX_LINE_CHARS: usize = 4096;

/// Installs the wrapper script and adds or removes it from the game's launch options.
pub async fn set_wrapper(
    session: &SshSession,
    app_id: u32,
    enabled: bool,
) -> Result<(), DeployError> {
    let ready = connect_steam(session).await?;
    let dir = format!("{}/.local/share/{LOG_DIR_NAME}", ready.layout.home);
    let script = format!("{dir}/{SCRIPT_NAME}");
    let sftp = session.sftp().await.map_err(ssh_err)?;
    sftp.ensure_dir(&dir).await.map_err(ssh_err)?;
    // Rewritten every time so the device always runs this Hub's version.
    sftp.write(&script, WRAPPER_SCRIPT.as_bytes())
        .await
        .map_err(ssh_err)?;
    session.make_executable(&script).await.map_err(ssh_err)?;

    let cef = CefClient::with_endpoint(ready.tunnel.local_addr().to_string());
    let result = if enabled {
        capydeploy_game_log::inject_wrapper(&cef, app_id, &script).await
    } else {
        capydeploy_game_log::strip_wrapper(&cef, app_id, &script).await
    };
    result.map_err(|e| steam_err(capydeploy_steam::SteamError::Cef(e)))
}

/// Polls for a new `game_<appid>_*.log` and tails it, switching on every new
/// run. The PIPE trap kills the tail once the Hub closes the channel.
const TAIL_SCRIPT: &str = r#"d="$HOME/.local/share/capydeploy/logs"
newest() { ls -t "$d"/game_"$1"_*.log 2>/dev/null | head -n1; }
cur=$(newest "$1"); pid=
trap '[ -n "$pid" ] && kill "$pid" 2>/dev/null; exit' PIPE HUP TERM EXIT
while :; do
  n=$(newest "$1")
  if [ -n "$n" ] && [ "$n" != "$cur" ]; then
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    cur="$n"; tail -n +1 -F "$cur" 2>/dev/null & pid=$!
  fi
  echo
  sleep 1
done"#;

/// Streams the game's output until `cancel` fires.
pub async fn tail_game_log(
    session: &SshSession,
    app_id: u32,
    cancel: &CancellationToken,
    mut on_entry: impl FnMut(ConsoleLogEntry),
) -> Result<(), DeployError> {
    let command = format!("sh -c {} sh {app_id}", sh_quote(TAIL_SCRIPT));
    let source = format!("game:{app_id}");
    session
        .exec_lines(&command, cancel, |line| {
            // Empty lines are the script's liveness probe (and blank game output).
            let text: String = line.trim_end().chars().take(MAX_LINE_CHARS).collect();
            if text.is_empty() {
                return;
            }
            on_entry(ConsoleLogEntry {
                timestamp: now_millis(),
                level: classify_level(&text).into(),
                source: source.clone(),
                text,
                url: String::new(),
                line: 0,
                segments: vec![],
            });
        })
        .await
        .map_err(ssh_err)
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}
