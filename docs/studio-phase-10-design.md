# Underglow Studio Phase 10 · Signal visualizations

**Proposal based on `c4011c2` · macOS and Linux · Wooting 80HE ANSI**

The first deliverable is **Temperature wash**. A user opens a new setup,
chooses their existing weather connection and sees one color across the
keyboard. They can change the temperature stops, simulate a cold morning or
a hot afternoon, save a copy and resume on the 80HE. The original Weather
dashboard stays in the library. One temperature observation can drive both
a background color and a foreground meter.

**The first release is ready for local use** when a packaged build can show a live Open-Meteo
temperature on the whole physical keyboard, refresh with Studio closed,
and return to the original dashboard. The remaining Phase 10 work adds
single-signal threshold indicators and pulses through the same picker.
This document describes proposed behavior. It does not change the installed app.

## 1. What the user does

### From the existing weather dashboard

1. Choose **New setup → Temperature wash**. Show compatible saved weather
   connections with their location, unit, update state and cadence. Preselect
   the connection from the active setup when possible. If several others
   match, ask the user to choose. Resolve the actual saved field for
   `current.temperature_2m` using the typed JSON path and the weather preset
   metadata. Display names can change.
2. Choose **Create draft**. Create one signal and one bottom layer as a single
   undoable edit. Reuse the connection and field IDs. Leave the selected
   weather setup, its three meters, polling permission and hardware unchanged.
   Respect the existing unsaved-draft prompt.
3. Show **Temperature · Color scale · Entire keyboard** in the inspector.
   Show the raw reading, unit, age and selected color. A marker on the ramp
   follows the value. At the 4.8 °C recorded example, every key is teal.
   Simulate −10, 0, 15, 25 or 35 °C by selecting a stop. A slider and exact
   value entry also cover intermediate and out-of-range values. **Live**
   clears the simulation. All layers sharing the signal follow it together.
4. Optionally add a CPU meter on F1–F12. Place the meter above the wash.
   At 50% CPU six keys show the meter and the other six retain the weather
   color. A wash added to an existing setup defaults to the bottom. The
   editor lists the top layer first. Warn when an opaque upper layer hides
   another and offer **Move to bottom**.
5. **Save as a new copy** names and selects the new setup after the usual
   pause confirmation. Show the first-v6 compatibility warning before
   pausing. Saving never approves a source. Return simulations to Live,
   then **Resume lighting**. Review the host, cadence, active layers and
   affected keys. Quit Studio and verify the next scheduled update.
6. **Pause lighting** releases RGB. Open the saved Weather dashboard and
   resume to return to the original layout. Deleting the wash must leave a
   shared weather connection intact.

### From scratch or another source

**Sources → Use field → Add visualization** and **Add layer → Choose
signal** converge on one picker. Show two small examples using the same
reading. **Gradient meter** changes how many keys fill. **Color scale**
changes the color of every targeted key. Keep the existing meter shortcut
and default behavior for old drafts. A user can still create a standalone
signal. The picker can link a new layer to an existing named signal.

Without a saved connection, offer **Try example** using the local fixture
and **Set up weather** using the existing API builder. Label the location
and example status. Keep the public Berlin preset as the suggested location.
Require the existing explicit request, field selection, save and live-update
approval steps. Only temperature is required here. Cancel returns to the
original draft. An example may be explored offline, but must be linked to a
saved field before it can be activated. Never persist fixture readings.

### Inspector contract

| Control | Behavior |
|---|---|
| Visualization | Switch a linked meter to a scale in place. Preserve the layer ID, stack position, name, enabled state, target, brightness, blend and opacity. Offer Entire keyboard explicitly on conversion. |
| Linked signal | Use the existing binding and simulations. Show other layers using this signal before changing its settings. Guard changes of units as described below. |
| Color stops | Display one row per stop with an editable value, unit, swatch, hex input and remove action. Add at an interpolated midpoint, drag within neighbors, or type an exact value. Reverse swaps colors only. |
| Target | Entire keyboard or Selected keys. Keep presets, click, drag, tab and arrow navigation. Show coverage and overlapping layers. Hide meter fill-direction instructions for a scale. |
| Feedback | Show the unscaled color, for example `#2FD7CB`, and final per-key RGB after brightness and overlays on hover or focus. Show the actual value even beyond the scale. |
| Undo | One committed edit per gesture. Keep incomplete text local with inline errors and the last valid frame. Escape cancels. A failed edit cannot mutate the document, history or hardware. |

Converting back to a meter samples the scale at the meter's low, middle
and high values. Warn that the meter keeps three colors. Whole coverage
requires a named selection for a meter. Offer **F1–F12** or **All named
keys** before applying. Undo restores the complete previous layer. Never
silently expand an existing meter's selection or drop unnamed coverage.

## 2. The temperature contract

The following stops are **layer settings**. Use the observed value in its
declared unit. The existing weather dashboard uses −10 to 30 °C for its
temperature meter. A linked scale must still distinguish 30 from 35 °C.
Changing the meter's normalization range leaves the scale alone. The new
starter sets its own signal range to −10 through 35 °C for convenient
simulation. An existing signal keeps its range. For a scale, let the
simulation slider span the union of the signal range and the stop range.
Accept raw field simulations outside the meter range. For system values
enforce the metric domain, including the two legal charging states.

| Stop | Celsius | Fahrenheit | RGB | Hex |
|---|---:|---:|---|---|
| Cold | −10 | 14 | 50, 100, 245 | `#3264F5` |
| Freezing | 0 | 32 | 34, 211, 238 | `#22D3EE` |
| Mild | 15 | 59 | 74, 222, 128 | `#4ADE80` |
| Warm | 25 | 77 | 245, 158, 11 | `#F59E0B` |
| Hot | 35 | 95 | 244, 63, 94 | `#F43F5E` |

Use the Fahrenheit column only for a source verified to report °F.
Equivalent physical temperatures must produce the same color. Changing a
custom unit label performs no numeric conversion. On relink to a different
unit, show the old and new units and require confirmation to replace the
stops with compatible defaults or deliberately keep the numbers. Handle
all affected layers in one edit. Reject incompatible live weather units
using the provider's existing validation. Offer the temperature preset only
for verified temperature fields. Other continuous signals default to two
stops at their declared range endpoints. Boolean signals can use two states.

### Deterministic color selection

- Use signed thousandths of the displayed unit. Field samples already carry
  `Milli`. System samples have hundredths of a percent in `value_bp`, so
  multiply by ten exactly for this renderer. Preserve raw samples in their
  existing protocol formats. Use neither normalized basis points nor
  `lit_count` for color selection.
- Accept 2–8 strictly increasing positions, including negative values.
  Each position must satisfy `Milli::new` and each color must be three
  unsigned bytes. Reject duplicates after decimal conversion, unordered or
  malformed stops, unknown properties, unsupported precision and overflow.
  The editor offers up to three decimal places. Disable insertion if no
  representable midpoint exists. Repeated colors are legal.
- Clamp outside the first and last positions. Return exact stop colors at
  equality. For a sample `x` between `a` and `b`, compute each encoded RGB
  channel using nonnegative integer weights and round nearest, ties up.
  Widen to `i128` before subtraction or multiplication. Let `L` and `R` be
  the channel values at the two stops.

  ```text
  span = b - a
  channel = (L * (b - x) + R * (x - a) + span / 2) / span
  ```

- Evaluate once per layer per frame, then use the existing solid-color
  drawing and compositing path. Apply the combined brightness once with
  `Color::scale`. Preserve opacity, blend mode and the final output ceiling.
  The existing positional gradient helper takes evenly spaced colors and
  an 8-bit index. Keep it unchanged for meters.
- The scale is continuous in temperature. A new live reading takes effect
  on the next frame. Defer timed fades between observations. A renderer
  must never infer intermediate weather data, read a clock or poll a source.

### Reading health

| Input | Scale contribution | Editor |
|---|---|---|
| Ready, including zero | Opaque selected color before layer opacity | Value, unit, age, swatch and clamping indicator when relevant |
| Ready with retry pending | Continue using the still-fresh value until it expires | Age and retry warning |
| First request or cooldown with no sample | Transparent | Waiting, with next permitted refresh when known |
| Missing, disabled, expired, invalid unit or revoked | Transparent, exposing lower layers | Reason and a relevant action such as relink or review |
| Simulated | Same Rust color math in the private editor | Persistent simulation label and Return to Live |

Opaque black from a valid stop is distinct from missing data. The system
must never interpret a missing temperature as freezing. Keep the existing
Open-Meteo cadence, deduplication, backoff, expiry and persisted cooldown.
One connection can supply a wash, a meter and multiple clients without
extra requests. Simulating a signal must not cancel another client's
hardware demand.

**Observed usability issue.** After the Phase 9 physical test the engine
resumed Weather dashboard during a 15-minute cooldown. The keyboard
remained dark for roughly eight minutes until the next request. A full
wash makes that especially confusing. Show **Waiting for weather** and a
countdown in both Editor and Engine when the scheduler knows the delay.
Use the existing optional `FieldReading.next_run_ms` in
`src/api_sources/live.rs`, populated from scheduler time. Omit it when
there is no scheduled demand or no reliable deadline. Treat it as an
estimate, never a trigger for a request. Test that old clients still work.

## 3. Engine, setup and protocol

### Persist a typed renderer

Add `Renderer::ColorScale { signal_id, stops }` to [setup.rs](../src/setup.rs).
The following is the proposed JSON for a complete local setup. Replace
the two illustrative field identifiers with IDs returned by the saved
connection. Keep URLs, approval flags, readings and example state outside
the setup.

```json
{
  "schema_version": 6,
  "revision": 0,
  "id": "temperature-wash",
  "name": "Temperature wash",
  "groups": {},
  "signals": [{
    "id": "temperature",
    "name": "Temperature",
    "source": "api",
    "connection_id": "local-weather-id",
    "field_id": "local-temperature-id",
    "unit": "°C",
    "min_milli": -10000,
    "max_milli": 35000
  }],
  "layers": [{
    "id": "weather-base",
    "name": "Outdoor temperature",
    "enabled": true,
    "brightness": 255,
    "opacity": 255,
    "blend": "normal",
    "activation": {"kind": "always"},
    "target": {"kind": "whole"},
    "renderer": {
      "kind": "color-scale",
      "signal_id": "temperature",
      "stops": [
        {"value_milli": -10000, "color": [50, 100, 245]},
        {"value_milli": 0, "color": [34, 211, 238]},
        {"value_milli": 15000, "color": [74, 222, 128]},
        {"value_milli": 25000, "color": [245, 158, 11]},
        {"value_milli": 35000, "color": [244, 63, 94]}
      ]
    }
  }]
}
```

Validate the linked signal even on disabled layers. Use the same
base-renderer restrictions as meters for variants and transitions. Studio
creates always-active scales. Accept `whole` or a nonempty selection of
distinct named ANSI keys. Defer zone and group editing for scales. Preserve
the existing limits of 16 signals, 64 layers and 256 KiB per setup.

### Share the reading, separate the rendering

1. Add a common `Renderer::signal_id()` accessor. Replace meter-specific
   binding tests in `SetupDocument::required_fields`, `Readings::bind`,
   `CompiledSetup::compile` and all host and frontend dependency checks.
   A disabled first consumer must not suppress a later enabled layer.
   Use the existing provider, connection and field identity for caching.
   A command and an API with matching local IDs remain distinct.
2. Extract a borrowed signal reading from [meter/readings.rs](../src/meter/readings.rs)
   and [meter.rs](../src/meter.rs) with health, provider, raw value, unit
   and optional normalization. Preserve `MeterReading` and exact integer
   fill for meters. Add a pure scale evaluator in `src/color_scale.rs`.
   A scale uses the unbounded-by-range reading and the target mask. It
   requires no row ordering or coordinate count to compute its color.
3. In [layer_runtime.rs](../src/layer_runtime.rs) reuse the existing
   `SignalSlot`, readiness check, preview overrides, mask and solid fill.
   Preserve background layers on unavailable readings and the existing
   order of composition. Require the supported device even for a whole-only
   setup. The current named-target check alone can miss this case.
4. Keep acquisition and authorization in the engine. An enabled scale
   creates the same dependencies as an enabled meter. An unused signal or
   disabled layer creates no hardware demand. Keep command preview opt-in,
   live grants, revocation and restart behavior unchanged. Regression-test
   a scale as the only consumer of an API or command signal.

### Entire keyboard has a specific meaning

The current Studio **All keys** button enumerates 84 names from
[key_targets.rs](../src/key_targets.rs). The 80HE runtime layout covers
6 × 17 positions including gaps. A full SDK frame has 6 rows of 21 RGB
triplets. Persist `Target::Whole` for **Entire keyboard**. Use the engine's
whole mask over the 6 × 17 layout and leave SDK padding columns 17–20
black. Do not synthesize 102 named keycaps or assume that every matrix
position corresponds to a separate LED. The light bar has no independent
control in this phase.

Keep a distinct target discriminator in the draft. Studio renders the
named subset and labels whole coverage explicitly. A user switching from
whole to manual editing chooses **Edit named keys** first. Explain that
unnamed positions will be excluded. Preserve **Entire keyboard** as a
one-click return. Verify the actual device for stray illumination, gaps,
Fn and light-bar behavior before declaring hardware support.

### Version, compatibility and recovery

- Add setup v6 and capability `studio-color-scale-v1`. Compute the minimum
  version from **both** signal definitions and renderer kinds. Any scale,
  even disabled, requires v6. Removing the last one recomputes the minimum
  across remaining content. Keep v1–v5 documents byte-compatible on read.
  Leave the outer saved-state and control protocol versions unchanged.
- Add `state.before-color-scales.json` to the engine's paused upgrade
  boundaries. Preserve the exact prior library bytes with mode 0600 on
  first crossing, including skipped versions and inactive copies. Check
  failure, retry and existing snapshot behavior. Stop on backup failure.
  A v6 copy keeps the library at v6 even with a v4 dashboard selected.
- Match Studio and engine capabilities before pause, save or resume.
  Older engines can continue displaying their current setup. Permit
  local simulation but disable incompatible saves with a specific update
  message. Preserve the existing generation, selected revision, library
  revision, API revision and command revision checks. Keep a dirty draft
  on conflict, source change or lost acknowledgment. Never auto-retry
  a mutation. Verify saved state before offering recovery.
- For rollback stop live commands, pause and stop the engine, preserve
  the v6 library and private source stores, and restore the protected
  pre-v6 snapshot with the Phase 9.6 engine. Verify dashboard and disk
  bindings. Restore v6 with the new engine paused. Test that API settings
  remain intact and no command approval comes back.
- Keep companion and MCP handling explicit. Display an unsupported scale
  read-only where editing is unavailable. Reject edits that would drop
  settings. Audit `src/bin/gui/setup_inspector.rs`, `src/mcp/tools.rs`,
  `src/setup_sharing.rs`, configuration import and all exhaustive matches.
  Preserve the v1-only sharing restriction. The v6 example is for local
  storage and testing.

## 4. Studio and preview boundaries

The host owns the canonical document. React sends bounded edits and
displays the resulting frame. Keep this boundary for all visualizations.

| Boundary | Proposed change |
|---|---|
| Engine control | Keep `preview.rgb` and `preview.meters` unchanged for existing consumers. Add `preview.visualizations[layer_id]` for signal-bound layers. Include kind, signal ID, health, raw value in its existing units, active state and renderer-specific output. A scale reports the resolved pre-brightness RGB or null. Never report a misleading meter fill. |
| Tauri host | In `studio/src-tauri/src/draft.rs`, project an editable layer as a tagged visualization and typed target. Keep unsupported layers intact and read-only. Expose new create, convert, bind, set-stops, set-target and starter edits. Reuse draft generation checks, candidate validation, compilation, undo grouping and save guards. |
| Tauri frame | In `preview.rs` derive per-layer results from the same captured samples and compiled setup that produced the RGB. Retain the existing generation, frame sequence, cache tokens and named-key projection. Use the existing static frame path for the wash. Changing temperature must invalidate a frame even if the meter's normalized result remains 100%. |
| React | In `draft.ts` use a discriminated union for editable renderers. Replace every `layer.meter?.signal` test with a common binding accessor. Update `Editor.tsx`, `Sources.tsx`, `Inspector.tsx`, `Keyboard.tsx`, `SignalPreview.tsx`, `signals.ts` and `SetupActions.tsx` together. Keep view-only layers selectable for inspection. |
| Providers | Reuse `live_samples`, `useLiveSamples.ts` and both reading protocols. Deduplicate requested keys and retain visibility, cancellation and passive command semantics. A new visualization must never create a new fetch loop, subprocess or SDK owner. |

The host can project an editable layer using the following types. Base
metadata is omitted here.

```ts
type Target = { kind: "whole" } | { kind: "selection", keys: string[] }
type Visualization =
  | { kind: "gradient-meter", signal: string, colors: [RGB, RGB, RGB] }
  | { kind: "color-scale", signal: string, stops: { value_milli: number, color: RGB }[] }
type EditableLayer = { id: string, target: Target, visualization: Visualization }
```

Keep potentially large revision tokens as strings. The existing bounded
thousandths fit exactly in JavaScript safe integers. Convert decimal input
with the existing fixed-point validation policy. Have the host generate
stop defaults, conversion samples and the current resolved swatch. The
editor can draw a labeled control ramp, but it must not calculate device
pixels. Do not require a plugin system, user scripting or a new network
interface for two renderer kinds.

At the supported 600 × 525 window size keep the keyboard visible while
editing. Put stop rows in the inspector's scroll region. Offer numeric
entry and keyboard operations for every drag. Pair every color with
text, give each control a stable accessible name, preserve focus on
validation errors and announce value or status changes without reading
every frame aloud.

## 5. Implementation sequence

Each row is a proposed reviewable change. Estimates are engineering days
for one contributor familiar with the project. The first physical demo
lands in 10.5. Package verification closes the first release in 10.6.

| Phase | Work and main files | Exit condition | Days |
|---|---|---|---:|
| **10.1 · Rust color scale** | Implement the pure evaluator and bounded stops in `src/color_scale.rs`, export from `src/lib.rs`, factor raw sample access in `src/meter.rs` and `src/meter/readings.rs`. Add `tests/color_scale.rs` using the recorded weather fixture, layout and compositor. | 4.8 °C yields a full teal frame offline. Exact stops, negative values, clipping, health, brightness, overlay and padding tests pass. Existing meters are unchanged. No wire change or device access. | 1–2 |
| **10.2 · Runtime and storage** | Add the v6 renderer in `src/setup.rs`, compile it in `src/layer_runtime.rs`, update demand and inspection, ingress, CLI, companion, MCP and sharing. Add the backup boundary and tests in `src/engine.rs` and `tests/setup_edits_cli.rs`. | A fixture v6 setup round-trips through JSON, TOML and a paused library. Mixed API, system and command layers share samples. A v5 engine reopens the protected snapshot. | 2–3 |
| **10.3 · Engine and desktop protocol** | Advertise capability, add control diagnostics, host edits, target projection and frame metadata. Update `studio/src-tauri/src/{main,draft,preview,operations}.rs` and the corresponding TypeScript types and adapter. Implement API next-run reporting. | A host test can create, simulate and convert the scale. Control and host agree on pixels. Existing editor paths still work and incompatible saves cannot pause the old engine. | 2–3 |
| **10.4 · No-code editor** | Build a visualization picker and stop editor, integrate sources, stack ordering, keyboard selection, simulation, inspector and binding review. Add compact WebView and frontend tests. | From a blank setup a tester can create a scale, edit stops, add a meter overlay, undo conversion and see what will be activated. No network or hardware required. | 3–4 |
| **10.5 · Weather starter and live output** | Add Temperature wash to `Editor.tsx`, integrate `ApiSourceDetail.tsx` and `ApiBuilder.tsx`, support a single saved temperature field, implement cooldown feedback and test guarded save, reopen and Resume in `tests/studio_keyboard.rs`. | A saved connection drives the wash and optional meter with one poll. Full captured output agrees with preview. Verify a live refresh and restore Weather dashboard on the 80HE with opt-in. | 2–3 |
| **10.6 · Installed validation** | Extend `packaging/smoke_studio.py`, `scripts/studio_weather.py`, `scripts/studio_benchmark.py`, the Studio workflow, setup and testing guides. Record evidence in `docs/studio-phase-10-testing.md`. | Both local packages pass offline workflow, rollback and SDK capture. Report live probes, independent usability trial, physical results, regressions and pending checks separately. | 2–3 |

**Plan for 12–18 engineering days** through the first packaged release.
Hardware access and an independent tester determine final sign-off.
Keep the new picker gated until the host and engine agree. Existing
v1–v5 work must be releasable at every step.

### First change to implement

1. Write the expected values in section 6 as literal tests. Start with
   two-stop interpolation, the five-stop weather preset and invalid input.
2. Add a validated stop collection and a pure resolver taking a ready value
   in thousandths. Use the small sorted slice directly. Keep platform I/O,
   setup parsing and timing outside the module.
3. Feed the existing temperature fixture through the same numeric reader.
   Render a whole-layout solid contribution with the resolved color and
   compare the entire output against an independently built expected frame.
4. Add a masked overlay and missing-data cases. Run the existing meter
   suite unchanged. Leave the installed app and private library untouched.

### Remaining Phase 10 visualizations

- **10.7 · Threshold indicator.** Start with the saved disk signal on
  Escape. Propose transparent below 80%, amber at 80% and red at 90%.
  Ordered lower bounds are inclusive. Expose the current band, exact
  boundary simulations, idle state and optional deadband. If enabled,
  deadband applies only on exit. Reset band memory after data loss or a
  binding change. Verify the disk meter and indicator still share one run.
- **10.8 · Signal pulse.** Start with battery level on the arrows. Map
  0–100% to a bounded slow breathing period, for example 1.5–6 seconds,
  with editable low and high brightness and a steady preview option.
  Reuse engine elapsed time and keep phase continuous through a rate
  change. Reset on activation and stop on missing data. Test deterministic
  frames across 30 and 60 fps and avoid abrupt flashes.

Give each later persisted renderer its own capability and minimum schema
boundary if introduced after v6 ships. Repeat the editor, migration,
package and hardware gates for each. Re-estimate after the first end-to-end
trial. Multi-signal conditions, arbitrary expressions, new connectors,
position and history displays, timelines, plugin loading, more keyboards
and public distribution are outside the first release.

## 6. Verification and release gates

### Reference vectors

These expected colors use the five-stop preset at full brightness with
normal blend and full opacity. Test all five exact stops as well.

| Input °C | Expected RGB | Purpose |
|---:|---|---|
| −40 | `#3264F5` | Lower clamp, original value retained |
| −5 | `#2A9CF2` | Negative interpolation and ties |
| 0 | `#22D3EE` | Valid zero |
| 4.8 | `#2FD7CB` | [Recorded weather fixture](../tests/fixtures/open_meteo_current.json) |
| 5.4 | `#30D7C6` | Prior dashboard observation used as a replay case |
| 7.5 | `#36D9B7` | Unequally spaced stops |
| 20 | `#A0BE46` | Green to amber midpoint |
| 30 | `#F56F35` | Existing meter reaches full while the scale continues |
| 32.5 | `#F45749` | Above the existing meter maximum |
| 50 | `#F43F5E` | Upper clamp |

At global brightness 180 and layer brightness 255, 4.8 °C produces
`[33,151,143]` on every covered cell. For a whole target, construct
the independent expected frame as six rows of 17 of those triplets
followed by four zero triplets. Compare all 378 bytes in Rust, control
preview and the capture SDK. Compare each named host key against its
corresponding triplet. The WebView probe must test RGB values, since
counting lit keys cannot distinguish a blue wash from a red one.

| Gate | Required evidence |
|---|---|
| Math and rendering | Extreme valid `Milli` values, adjacent positions 0.001 apart, repeated colors, sign crossing, Fahrenheit equivalents, 0% CPU, 100% CPU, unavailable, black, brightness zero, partial opacity, blend modes, reversed colors and selection ordering. |
| Composition | Wash below CPU at 50% lights F1–F6 with meter colors. Escape, F7–F12 and all remaining covered cells retain the wash. Disable or revoke weather and verify CPU continues. Reverse the order and verify the upper opaque wash hides the meter. |
| Source lifecycle | Share a connection across three fields, two layers and two clients. At 30 and 60 fps verify one schedule, zero extra requests from palette edits or animation, passive command reads before approval, cooldown after restart, offline retry, stale expiry and recovery. Use a fake clock for long intervals. |
| Compatibility | Exercise v1–v5 fixtures unchanged, v4 directly to v6, mixed v5 to v6, inactive copies, removal of the last scale, invalid documents, source changes during save, failed snapshots, interrupted writes and rollback with the actual 9.6 engine. |
| Editor | Test blank and starter paths, cancellation, existing and missing connections, invalid stops, keyboard-only editing, compact layout, shared simulation, undo, conversion, relink, save a copy, reopen, stale replies and Resume blocked while simulated. |
| Packages | Install into temporary homes. Verify checksums, notices, capture-only SDK, no service edits, uninstall and restore. CI uses fixtures. Separate consent covers a scheduled public weather request and physical output. Keep existing weather attribution. |
| Performance | Ten minutes at 30 and 60 fps each for meter baseline, wash plus CPU and stalled weather plus CPU. Record p95 and maximum gaps, missed slots, RSS, polls and publications. Target p95 under 250 ms from host receipt through painted preview. Investigate material regressions against a same-host baseline. Repeat on physical Linux given the [9.6 VM outliers](studio-phase-9-testing.md). |
| Physical | On the 80HE check the entire board including Escape, F1, F12, number row, arrows, modifiers and Space. Verify the displayed temperature and expected hue, then the overlay. Close Studio through one real refresh and verify sample sequence even if the temperature is unchanged. Test reconnect, sleep, wake and Pause. Restore the original dashboard and wait for fresh weather. |
| Usability | Give a first-time tester the goal of making the whole keyboard follow temperature, trying a hot day and keeping a CPU meter visible. Record wrong turns, need for help, whether they distinguish simulation from hardware and whether they can recover the original dashboard unassisted. |

### Regression commands

Run from the repository root after adding the proposed `color_scale` test
target in 10.1. Add the packaged smoke and timing matrix in 10.6.

```sh
cargo test --locked --test color_scale --test gradient_meter --test api_sources
cargo test --locked --test setup_edits_cli --test studio_keyboard
cargo test --locked --all-features
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
npm --prefix studio test
npm --prefix studio run build
python3 -m unittest discover -s packaging/tests
```

The existing [API guide](api-sources.md), [setup contract](setup-format.md),
[local test procedure](studio-testing.md) and [Studio build guide](../studio/README.md)
remain authoritative until the corresponding implementation ships.
