# Underglow Studio

Studio is a Tauri desktop editor for the existing Underglow engine. Open a
private copy of the active setup or start a new one. Meter edits and preview
settings stay in memory until the window closes. Studio cannot save or
activate lighting yet. **Engine** shows the setup and output state of the
running engine independently of your draft.

## Run from the repository root

Use stable Rust, Node.js 22.12+ with npm, Python 3 for the demo and the
[Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/).
The host embeds the local React build. It needs no dev server or Tauri CLI.

```sh
npm --prefix studio ci
make studio-demo
```

## Make a CPU meter

The demo opens a copy of the [CPU meter](../examples/cpu-meter.json). Choose
**New setup** for a blank draft. You can also run `make studio` without an
engine and choose **Simulate**.

1. Choose **Sources** or **Add layer**, then **System → CPU usage → Use in Studio**.
   This creates a named signal and a gradient meter above the other layers.
2. Choose **Simulate** and try 50%. Six keys light on the default F1–F12 row.
   Set **Maximum** to 50 and press Enter. At the same input, all twelve fill.
   Ranges accept two decimal places. Invalid values leave the last valid preview intact.
3. Select **WASD** or **Pick new keys** and drag to replace the target.
   Click or drag to toggle more keys. Tab to the keyboard and use the arrow
   keys to move and Space to toggle. Keys fill left to right, row by row.
4. Pick a palette, reverse the ramp, or edit the low, middle and high colors
   with the swatches or hex fields. **Layer brightness** affects that layer.
   **Preview brightness** limits the whole preview.
5. Choose **Live** to use whole-machine CPU usage. The first measurement
   takes about a second. An expired reading clears only the CPU contribution.

**Sources → Add meter** next to an existing signal reuses its name and range.
Each layer keeps its own colors, target and brightness. Change the linked
signal in the inspector. Remove or reassign all linked meters before deleting
a signal in **Sources**. The stack shows the top layer first. The arrows move
the selected meter above or below its neighbors.

**Undo** (Cmd/Ctrl+Z outside text fields) steps through up to 40 changes.
**Discard** returns to the last loaded setup or initial blank draft. **Load
active** takes a new copy from the engine. Reconnecting leaves edits intact.
Existing non-meter layers are preserved and read-only. Their preview uses
synthetic key travel without external events.

The Rust host validates and compiles each accepted draft. The window receives
only editor fields, the named-key layout and rendered frames over a private
channel. Simulated values never go to the engine. Animated backgrounds render
at up to 30 fps while the editor is visible.

## Try a temporary engine

The demo installs the CPU meter setup in a fresh engine with a temporary
state directory and `WOOTING_DEV_SIMULATION=1`. It starts paused and cannot
load either keyboard SDK. Closing the demo stops only its own child engine
and deletes the temporary state.

Copy the printed demo CLI command into another terminal. Keep the printed
`WOOTING_STATE_DIR` prefix and replace `studio-info` with `studio-sample cpu.usage`
to inspect the current observation, or `preview` to see it alongside the
engine's rendered pixels. Compare results with the same generation and sequence.
Use `settings --brightness 134` to check the **Engine** view updates independently
of preview brightness.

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

While **Live** is visible, the host's read-only `cpu_sample` command requests
the latest observation twice per second. All clients and enabled meter layers
share one engine worker. A paused engine stops measuring five seconds after
the last request. Studio drops readings after three seconds and clears them
when the engine restarts.

## Verify

```sh
npm --prefix studio run build
cargo build --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --bin underglow cpu::tests
cargo test --locked --test gradient_meter
cargo test --locked --test setup_edits_cli studio_
```
