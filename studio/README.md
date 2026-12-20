# Underglow Studio

Studio is a Tauri desktop client for the existing Underglow engine. **Meter
preview** simulates a CPU gradient across F1–F12 on an 80HE ANSI. **Engine**
shows the current setup, lighting state, brightness and engine details.
Live CPU measurement, editing, saving and hardware activation are future work.
The existing GUI, service and CLI build independently of Studio.

## Run from the repository root

Use stable Rust, Node.js 22.12+ with npm, Python 3 for the demo and the
[Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/).
The host embeds the local React build. It needs no dev server or Tauri CLI.

```sh
npm --prefix studio ci
make studio
```

The preview works offline. Move **Simulated CPU usage** or select a preset.
At 50%, F1–F6 should light up. Compare 99.99% and 100% to check F12.
**Preview brightness** affects the private preview only. Switching views
keeps both settings until you quit.

The local `preview_meter` command renders the [v2 fixture](../examples/cpu-meter.json)
with the shared Rust compositor and returns twelve RGB values in physical order.
The simulated sample stays in the desktop process.

## Try a temporary engine

Run `make studio-demo` and open **Engine**. The demo starts a fresh engine with `examples/layers-profile.toml`, a temporary
state directory and `WOOTING_DEV_SIMULATION=1`. It starts paused and cannot
load either keyboard SDK. Closing the demo stops only its own child engine
and deletes the temporary state.

To check live updates, copy the printed demo CLI command into another terminal.
Keep the printed `WOOTING_STATE_DIR` prefix and replace `studio-info` with
`settings --brightness 134`. Engine brightness should show 134 / 255 within a few seconds. The preview stays independent.

## Connect to an existing engine

Run `make studio` from the same environment as the engine. If the engine uses
`--state-dir`, set `WOOTING_STATE_DIR` to that path for both Studio and CLI.
Compare with `cargo run --locked -- control studio-info`. Studio leaves the
engine and lighting intent alone when it opens or exits.

The read-only `engine_status` command in the Rust host reads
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
cargo test --locked --test gradient_meter
cargo test --locked --test setup_edits_cli studio_
```
