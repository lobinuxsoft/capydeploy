# Security Policy

## Supported Versions

| Version | Supported |
|---------|-----------|
| Latest  | Yes       |
| Older   | No        |

Only the latest release receives fixes. The Hub and the Agent offer updates
from GitHub Releases, so a fix reaches users through the normal update.

## Reporting a Vulnerability

Please report privately, not in a public issue:

1. Open the repository's **Security** tab and choose **Report a vulnerability**
   (GitHub private vulnerability reporting).
2. Include the version, the platform (Linux, Windows, Steam Deck), what you
   sent or opened, and what happened.

Expected response:

- **Acknowledgment**: within 72 hours
- **Initial assessment**: within 1 week
- **Fix**: depends on complexity; the timeline is shared after the assessment

## Scope

- Hub and Agent application code (Tauri apps under `apps/`)
- WebSocket messages between Hub and Agent (`crates/protocol`, `crates/agent-server`, `crates/hub-connection`)
- TCP file transfer channel (`crates/data-channel`, `crates/transfer`)
- mDNS discovery and pairing
- Steam shortcut and artwork management (`crates/steam`)
- The self-updater (`crates/updater`)

Out of scope: vulnerabilities in third-party dependencies (report them
upstream), user-provided device configuration, and the security of the remote
device itself.

## How the code defends itself

- **No panics on outside input.** Every crate denies `unwrap`, `expect` and
  `panic!` outside tests (`[workspace.lints.clippy]` in `Cargo.toml`), so a
  malformed message, file or archive ends in an error instead of a crash.
- **Fuzzing.** `fuzz/` holds `cargo-fuzz` targets for the parts that read
  outside data: `steam_vdf` (`shortcuts.vdf`), `data_channel_wire` (TCP file
  transfer framing) and `protocol_envelope` (Hub/Agent WebSocket JSON and
  binary frames). Run them with `cargo +nightly fuzz run <target>` from the
  repository root; see `fuzz/README.md`.
- **Dependency audit.** `cargo audit` is clean apart from the advisories listed
  below, each with its reason (also recorded in `.cargo/audit.toml`).
- **CI hardening.** GitHub Actions are pinned by commit SHA and workflows
  default to `permissions: contents: read`; only the release jobs get write
  access.

## Current limitations

- **Pairing and traffic stay on the local network.** Hub and Agent talk over
  plain WebSocket (`ws://`) and TCP on the LAN. A pairing token authenticates the Hub,
  but the traffic is not encrypted. Only pair devices on a network you trust.
- **Pairing tokens** are stored in the user's config directory as plain JSON
  (`capydeploy-hub/tokens.json` on the Hub). Anyone who can read that user's
  files can read them.
- **Steam configuration** (`shortcuts.vdf`, artwork) is modified on the remote
  device by the Agent with the user's own permissions.
- **Release downloads** are checked against the published SHA-256 checksums;
  release assets are not signed.

### Accepted `cargo audit` findings

| Advisory | Crate | Kind | Why it stays |
|----------|-------|------|--------------|
| RUSTSEC-2026-0543 | `chrono` | unmaintained | Only stamps a paired Hub's "last seen" time in the Agent. Replacing it changes the stored timestamp format, so it is left for a separate change. No vulnerability is reported. |

## Recognition

Contributors who responsibly report valid issues will be credited in the
release notes, unless they prefer to stay anonymous.
