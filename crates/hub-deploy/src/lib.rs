//! Hub game deploy flow: scan, upload, artwork, shortcut creation.
//!
//! This crate implements the **business logic** for deploying games
//! from the Hub to remote Agents. It is a library crate with no UI
//! or transport dependencies — the Hub app provides an `AgentConnection`
//! implementation that bridges to the actual WebSocket client.
//!
//! # Pipeline
//!
//! 1. **Scan** — recursively walk the game directory
//! 2. **Init** — negotiate upload session with the Agent
//! 3. **Upload** — send file chunks with resume support
//! 4. **Artwork** — send local images via binary messages
//! 5. **Complete** — finalize upload and create Steam shortcut

pub mod agent;
pub mod artwork_selector;
pub mod deploy;
pub mod error;
pub mod scanner;
pub mod ssh;
pub mod ssh_gamelog;
pub mod ssh_notify;
pub mod ssh_steam;
pub mod ssh_telemetry;
pub mod types;

// Re-export primary types for convenience.
pub use agent::AgentConnection;
pub use artwork_selector::{
    ArtworkSelector, build_artwork_assignment, build_remote_artwork_config, build_shortcut_config,
    classify_artwork_source, collect_local_artwork, detect_content_type, parse_tags,
};
pub use deploy::DeployOrchestrator;
pub use error::DeployError;
pub use scanner::scan_files_for_upload;
pub use ssh::{DEFAULT_INSTALL_ROOT, SshDeploy, update_artwork as ssh_update_artwork};
pub use ssh_gamelog::{set_wrapper as ssh_set_wrapper, tail_game_log as ssh_tail_game_log};
pub use ssh_notify::notify as ssh_notify;
pub use ssh_telemetry::{TELEMETRY_INTERVAL, stream_telemetry as ssh_stream_telemetry};
pub use ssh_steam::{
    SshGame, delete_game as ssh_delete_game, enable_cef_debug, ensure_steam_running,
    list_games as ssh_list_games,
};
pub use types::{
    ArtworkAssignment, ArtworkSource, CompleteUploadResult, DeployConfig, DeployEvent,
    DeployResult, GameSetup, InitUploadResult, LocalArtwork,
};
