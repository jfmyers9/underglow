# Underglow CLI guide

Use the CLI to control the persistent engine, validate profiles, and preview
lighting offline. Examples using `cargo run --` start from a source checkout.
With an installed build, use `underglow` in place of `cargo run --`. See
[installation](install.md) for packages and compatibility aliases.

## Control the engine

```sh
cargo run -- engine
# In another terminal:
cargo run -- control select --preset ripples
cargo run -- control resume
cargo run -- control settings --brightness 180 --fps 30
cargo run -- control pause
```

A fresh engine starts paused. Pause releases the keyboard so other apps can
write lighting. Studio and the optional
[native controller](gui.md) share the same engine and saved setup library.
See [engine controls and recovery](engine.md) for details.

## Edit lighting setups through MCP

With a matching local Underglow engine running, register the installed CLI in
your harness. Replace the example path with the absolute path to your binary.
Studio can stay closed.

```sh
codex mcp add underglow -- /absolute/path/to/underglow mcp
claude mcp add --scope user --transport stdio underglow -- /absolute/path/to/underglow mcp
```

For another local stdio client, use that path as the command and `mcp` as its
single argument. The server supports the [2026-07-28 MCP revision](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio)
and the 2025-11-25 and earlier handshake-based revisions through 2024-11-05.
If the engine uses a custom state directory, set the MCP
process's `WOOTING_STATE_DIR` to the same path. The harness uses its own model
and sign-in and receives the setup details and previews requested by its tools.

Try “Move my CPU meter to the number row and show me an amber preview at 75%.”
The server edits targets, gradient colors, and brightness on saved 80HE ANSI
system meters. When you ask the harness to save, it adds a copy to the normal
setup library. A proposal ID can be reused for preview and save while the
stdio process that created it is running. Saved copies can be reopened from
another process. Underglow's existing controls handle selection and activation.

### MCP tools

| Tool | Behavior |
| --- | --- |
| `list_setups` | Lists saved setup IDs, names, layer counts, and `current_setup_id`. |
| `get_setup` | Lists all layers in saved order and returns the editable system meters and setup revision when supported. |
| `get_capabilities` | Lists the supported layout, named keys, and options for editing and simulation. |
| `propose_edit` | Validates a batch of edits against the inspected revision and returns a proposal ID and change summary. |
| `preview_setup` | Renders the proposal at a simulated value and returns a PNG and a list of lit keys. |
| `save_setup_copy` | Saves the reviewed proposal as a new library entry after the user asks to save. |
| `delete_setup` | Deletes one inactive saved setup by ID after an explicit request. |
| `inspect_engine` | Discovers and runs read-only commands from `underglow control`. |
| `change_engine` | Runs the requested engine mutation using the same command parser and validation as `underglow control`. |

To inspect the active setup, pass `current_setup_id` from `list_setups` as
`setup_id` to `get_setup`. The `layers` array includes each layer's ID, name,
renderer kind, enabled state, and target, including disabled and read-only
layers. The `meters` array describes the system gradient meters eligible for
editing. With v10, `read_only_layer_groups` identifies grouped layers.
Grouped meters still render in the preview and keep their links in saved
copies. Only eligible ungrouped meters can be edited through MCP.

If the CLI can read the inventory but cannot decode the full setup
for edits, `get_setup` reports `edit_unavailable_reason` and omits the revision
token. Use an Underglow CLI build that supports the setup format to edit it.

If a proposal becomes stale, reopen the setup and preview it again. Retrying a
save for the same proposal and destination returns the existing result or an
already-saved error. Saving a copy preserves the original setup, current
selection, and lighting state.

`delete_setup` takes an exact `setup_id` from `list_setups`. It rejects the
active setup and unknown IDs. The engine checks the library revision and
current selection again before committing a deletion.

### Use the same operations from MCP and the terminal

Pass each argument after `underglow control` as a separate entry in the MCP
tool's `arguments` array. For example, use `inspect_engine` with
`{"arguments":["--help"]}` to list engine commands or
`{"arguments":["library","--help"]}` for a command group. Use
`change_engine` with `{"arguments":["settings","--brightness","180"]}` to
set brightness. For commands that read JSON on stdin, supply that JSON as
`payload`. Both tools use the engine configured for the MCP session.

From a terminal, the same tool catalog and results are available through
`underglow tools`:

```sh
underglow tools list
underglow tools call list_setups
underglow tools call get_setup '{"setup_id":"cpu-meter"}'
```

Use `underglow tools session` for a multi-step proposal. Send one
`{"name":"get_setup","arguments":{"setup_id":"cpu-meter"}}` request per
line and read one JSON result line. Keep the process open across
`propose_edit`, `preview_setup`, and `save_setup_copy` so they can refer to
the same proposal.

### Verify the workflow with Studio closed

Use the same installed Underglow build and a fresh isolated state directory for
each run. Start the engine paused with `WOOTING_DEV_SIMULATION=1`, seed
[CPU meter](../examples/cpu-meter.json), and leave Studio closed throughout.
Point the MCP subprocess at the same `WOOTING_STATE_DIR`. Run the same exercise
once in Codex and once in Claude Code with local execution.

1. Register the installed executable and verify the tools are discoverable.
   Send the prompt below without prescribing a tool sequence or giving the
   harness a source checkout. The harness completes the edit through MCP.

   > Move the CPU meter from the function row to the number row (1 through 0).
   > Use #78350F, #F59E0B, and #FDE68A for the gradient stops and show me the
   > result at 75%. Let me review it before saving.

2. Check that the proposed diff includes keys and palette. The preview lights
   keys 1–7, with the function row dark. Ask to see 50% and check that keys 1–5
   light. Capture the image where the harness displays it and verify the text
   summary in both harnesses. Check the engine library revision before and after
   the previews and confirm the harness makes no save call during review.
3. Say **Save this as CPU Amber**. Verify exactly one new entry, with a fresh ID,
   the requested targets and palette, and the original signal definition. Compare
   the engine's current selection, paused intent, and original setup with the
   initial snapshot. Restart the harness and engine and reopen the copy via MCP
   to verify persistence and the absence of simulated values in the saved setup.

Add a repeatable protocol test against the isolated engine for invalid keys,
stale revisions, repeated saves, and an unavailable engine. Assert that failed
operations leave the library and runtime state intact. Record the harness and
Underglow versions, OS, tool results, and before/after engine checks for both
real harness runs. Use CLI checks as independent evidence for the test operator.

**Acceptance to date.** On macOS 27.3 arm64, Codex 0.179.0-alpha.5.1 completed
all three turns with Studio closed using a staged Underglow 0.1.0 CLI build.
The tool stream contained PNGs and the expected 75% and 50% key lists. The
isolated engine confirmed that only one new copy was saved, that the original
and pause state were preserved, and that the copy reopened after both processes
restarted. Claude Code 2.1.207 reported the same stdio server connected using an
isolated configuration. Its signed-in editing flow remains unverified. The
stdio protocol and engine integration tests passed.

## Preview lighting offline

```sh
cargo run -- preview effect comet --ticks 3 --format ansi
cargo run -- preview effect comet --ticks 3 --format json
cargo run -- run --config examples/fixture-replay.toml --dry-run --preview --preview-format svg
```

See [keyboard hardware and diagnostics](hardware.md) for SDK setup and
coexistence checks. Offline previews work without either SDK.

## Pressure-driven Ripples

Press deeper for brighter rings, hold to keep emitting and release to let
them fade. Measured key travel drives the effect. Try synthetic input first.

```sh
cargo run -- toy ripples --preview
cargo run -- toy ripples --preview --ticks 24 --format svg > ripples.svg
```

For live input, follow the [Analog SDK instructions](hardware.md#analog-sdk-for-ripples).
Constellation, Heatmap and Afterimage use the same input backend. See
[reactive effects](gui.md#new-effect-choices) and [engine settings](engine.md)
for supported effects, brightness and timing.

## Use a profile with the engine

Profiles are TOML files that let you save a signal, brightness, FPS, timing
and integration settings. Ripples uses the same runtime and configuration as
animations and status modes.

```sh
cargo run -- run --config examples/ripples.toml --dry-run
cargo run -- run --config examples/ripples.toml --preview --preview-format json
# Select the profile and run it in the persistent engine.
cargo run -- control select --config examples/ripples.toml
cargo run -- control resume
```

The example selects `[signal] kind = "ripples"`, brightness 255 (100%), palette `ocean`,
30 FPS, and continuous operation. Set `[signal.ripples] analog_sdk_path` to
override `WOOTING_ANALOG_SDK_PATH`. RGB-only modes never initialize analog
input. The offline Ripples preview uses the engine's renderer with synthetic key travel.

### Configuration compatibility

- `schema_version = 1` is optional. Unversioned profiles use version 1.
  Unsupported versions are rejected, without rewriting files.
- Existing `[signal]`, `[extension]` alias, and source/rule/scene profiles remain
  supported. Omitted brightness defaults to 255 (100%), including in legacy
  profiles. Explicit brightness values in profiles and saved engine settings
  are preserved. CLI and TOML brightness use the 0–255 scale.
- Configured/live frame rates must be 1–120 FPS. A profile may contain at most
  one ripple source because the Analog SDK is process-global.
- Dry-run validates configuration and constructs the selected mode without
  loading SDKs, polling APIs, or starting commands. Preview uses synthetic input.
  JSON/SVG stdout contains only the requested preview.
- Use `control select` and `control resume` for live lighting. Invalid engine
  selections leave the previous configuration in place.

### Validate and preview offline

```sh
cargo run -- run --config examples/underglow.toml --dry-run
cargo run -- run --config examples/command-pulse.toml --dry-run
cargo run -- run --config examples/github-ci.toml --dry-run
cargo run -- run --config examples/focus-cockpit.toml --dry-run
```

```sh
cargo run -- run --config examples/fixture-replay.toml --dry-run --preview
cargo run -- run --config examples/fixture-replay.toml --dry-run --preview --preview-format json
cargo run -- run --config examples/fixture-replay.toml --dry-run --preview --preview-format svg > preview.svg
```

See [the examples directory](../examples/) for ready-to-edit profiles.

The legacy sample paths `examples/wooting-signals.toml`,
`examples/wooting-extension.toml` and `examples/wooting-hack.toml` remain usable.
Use `examples/underglow.toml` for new profiles. A profile using only typed
`[[sources]]`, `[[rules]]` and `[scenes]` uses the profile-v2 runtime.

```sh
cargo run -- run --config examples/profile-v2.toml --dry-run
cargo run -- run --config examples/profile-v2.toml --dry-run --preview --preview-format svg > profile-preview.svg
```

To try the showcase profiles offline, use the same preview flags with
`examples/visual-build-lane.toml`, `examples/visual-ci-stack.toml` or the other
`visual-*.toml` fixture profiles.

## Signal guide

### Command Pulse

Command Pulse uses the exit status of a local command, such as a build or
test, as a lighting signal. Use
[reviewed command sources in Studio](command-sources.md) to configure live
command-backed lighting. The example profile can be validated offline.

```sh
cargo run -- run --config examples/command-pulse.toml --dry-run
```

The command reports these lighting states.

- running: animated progress
- success: success hold
- failure: failure hold
- timeout: timeout alert
- interrupted: Ctrl-C/interrupted hold

### GitHub / CI Beacon

Poll GitHub and show Actions / PR state on keyboard zones.

```sh
cargo run -- run --config examples/github-ci.toml --dry-run
```

Dry-run output shows only the names of token environment variables.

### Focus Cockpit

Render focus and break progress on the function row, with paused, dim, meeting-safe, and overtime modes.

```sh
cargo run -- control select --preset focus-cockpit
cargo run -- control resume
```

### Market Pulse and Sports / Racing Alerts

These poll provider-neutral JSON APIs. Store tokens in environment variables. Dry-run output redacts query strings and token values.

```sh
cargo run -- run --config examples/market-pulse.toml --dry-run
cargo run -- run --config examples/sports-alerts.toml --dry-run
```

The market response uses this shape.

```json
{
  "market_open": true,
  "tickers": [
    {
      "symbol": "WOO",
      "price": 101.0,
      "previous_close": 100.0,
      "change_percent": 1.0
    }
  ]
}
```

The sports or racing response uses this shape.

```json
{
  "events": [
    {
      "id": "race-1",
      "favorite": "WOO",
      "status": "live",
      "score": 2,
      "opponent_score": 1,
      "previous_score": 1
    }
  ]
}
```

### App Aura and Soundwave

App Aura uses manual profiles and requires no macOS Accessibility permission.

```sh
cargo run -- run --config examples/app-aura.toml --preview
```

Soundwave uses manual levels and requires explicit opt-in.

```sh
cargo run -- run --config examples/soundwave.toml --preview
```

Use the [hardware-free disk utilization preview](command-sources.md) to render
a single recorded or live disk sample on F1–F12.
For scheduled samples, follow the [review and approval walkthrough](command-sources.md#review-and-inspect-live-disk-readings)
to inspect disk readings in a paused engine.
