# Underglow Studio

Studio is a Tauri desktop client for the existing Underglow engine. **Meter
preview** displays system CPU usage across F1–F12 on an 80HE ANSI. **Engine**
shows the current setup, lighting state, brightness and engine details.
Editing, saving and hardware activation are future work.
The existing GUI, service and CLI build independently of Studio.

## Run from the repository root

Use stable Rust, Node.js 22.12+ with npm, Python 3 for the demo and the
[Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/).
The host embeds the local React build. It needs no dev server or Tauri CLI.

```sh
npm --prefix studio ci
make studio-demo
```

**Live** starts automatically. Allow about a second for the first measurement.
The engine measures utilization across the whole machine once per second.
The meter fills only whole keys, so F1 lights at 8.34% and F1–F6 light at 50%.
An expired or unavailable reading clears the meter and shows a message.

Choose **Simulate** to try the slider or presets, even offline. Compare 99.99%
and 100% to check F12. Switch back to **Live** to follow the engine again.
**Preview brightness** affects the private preview only.

The local `preview_meter` command renders the [v2 fixture](../examples/cpu-meter.json)
with the shared Rust compositor and returns twelve RGB values in physical order.
The simulated sample stays in the desktop process.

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
