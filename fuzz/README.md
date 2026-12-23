# Fuzz targets

Fuzz targets for the code that reads data from outside the app. Each one must
turn any input into `Ok` or `Err`, never a panic.

| Target | What it reads |
|--------|---------------|
| `steam_vdf` | Binary `shortcuts.vdf` (`capydeploy_steam::parse_shortcuts_vdf` and `vdf_tree`), plus a write/parse round trip |
| `data_channel_wire` | TCP file-transfer framing (`capydeploy_data_channel::wire`): token, file headers, checksums, end marker, ack |
| `protocol_envelope` | Hub/Agent WebSocket frames: the JSON `Message` envelope and its payloads, and binary frames (`parse_binary_message`) |

## Running

Needs a nightly toolchain and `cargo-fuzz`:

```sh
rustup toolchain install nightly
cargo install cargo-fuzz
```

From the repository root, run a target for 10 minutes:

```sh
cargo +nightly fuzz run protocol_envelope -O -- -max_total_time=600
```

A crash leaves its input in `fuzz/artifacts/<target>/`. Replay it with
`cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`, fix the bug,
and add the input as a regression test next to the code it broke.

This crate is excluded from the main workspace and is not built by CI.
