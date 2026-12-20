# Underglow Studio

Studio is a read-only Tauri desktop client for the existing Underglow engine.
It shows the current setup, lighting state, brightness and engine details.
The editor, CPU signal and keyboard preview are future work. The existing GUI,
service and CLI continue to build independently of Studio.

## Run from the repository root

Use stable Rust, Node.js 22.12+ with npm, Python 3 for the demo and the
[Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/).
The host embeds the local React build. It needs no dev server or Tauri CLI.

```sh
npm --prefix studio ci
make studio-demo
```

The demo starts a fresh engine with `examples/layers-profile.toml`, a temporary
state directory and `WOOTING_DEV_SIMULATION=1`. It starts paused and cannot
load either keyboard SDK. Closing the demo stops only its own child engine
and deletes the temporary state.

To check live updates, copy the printed demo CLI command into another terminal.
Keep the printed `WOOTING_STATE_DIR` prefix and replace `studio-info` with
`settings --brightness 134`. Studio should show 134 / 255 within a few seconds.

## Connect to an existing engine

Run `make studio` from the same environment as the engine. If the engine uses
`--state-dir`, set `WOOTING_STATE_DIR` to that path for both Studio and CLI.
Compare with `cargo run --locked -- control studio-info`. Studio leaves the
engine and lighting intent alone when it opens or exits.

Studio uses a single local Tauri command, `engine_status`. Its Rust host reads
the same private Unix socket as the CLI and sends only display fields to the
window. Revisions cross the WebView boundary as decimal strings. A visible
window checks every two seconds, drops stale readings on failure and reconnects
automatically. A pre-Studio engine can supply basic status with an upgrade
notice. A protocol mismatch requires matching client and engine builds.

## Verify

```sh
npm --prefix studio run build
cargo build --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --test setup_edits_cli studio_discovery
```
