# Canonical lighting setup format (v1–v10)

`underglow::setup::SetupDocument` is a hardware-independent, typed document.
It can be embedded as optional `[setup]` in the application config; when absent,
legacy signals/profiles are unchanged. Reading a setup never activates
lighting. See [the document example](../examples/layer-setup.toml) and
[a runnable profile](../examples/layers-profile.toml).

## Identity and ordering

Ordinary v1 setups require `schema_version = 1`, `id`, `name`, and `layers`.
`revision` defaults to zero for optimistic editing; loading does not increment it.
IDs are explicit, stable tokens, independent of names, file paths, or position.
Layer IDs must be unique within a setup. Names need not be unique.

`layers` is ordered **bottom to top**. A background is an ordinary always-on,
whole-keyboard layer. Higher enabled, active layers blend over lower ones only on
their target keys. Default normal/255 replaces exactly as before. Black is a color,
not transparency; opacity zero is transparent. Uncovered keys are black
while the engine owns lighting. Pause releases lighting back to the keyboard.
An empty layer stack is valid and does not create an implicit background.

## Numeric signals, gradient meters and color scales

Choose the lowest setup version that represents every layer group, renderer and signal definition,
including unused definitions and signals on disabled layers. The validator
rejects a mismatched version. Studio recalculates it on edits. Opening a
setup preserves its version. The outer config, library, state file and
control protocol all remain at v1.

| Setup version | Required content | Example |
|---|---|---|
| 1 | No signals. Omit the `signals` field. | [Layer setup](../examples/layer-setup.toml) |
| 2 | CPU signals only | [CPU meter](../examples/cpu-meter.json) |
| 3 | At least one memory or battery signal, optionally alongside CPU | [System dashboard](../examples/system-dashboard.json) |
| 4 | At least one API field, optionally mixed with system signals | [Studio and engine](api-sources.md) |
| 5 | At least one command field, optionally mixed with API and system signals | [Local command sources](command-sources.md) |
| 6 | At least one color scale, even if disabled, with any supported signal types | [Temperature wash](../examples/temperature-wash.json) |
| 7 | At least one threshold indicator | [Thresholds](#threshold-indicators-in-v7) |
| 8 | At least one signal pulse | [Battery pulse](../examples/battery-pulse.json) |
| 9 | At least one layer with `show_when`, even if disabled | [Battery status](../examples/battery-context.json) |
| 10 | At least one layer group, even if all members are disabled | [Grouped Battery status](#layer-groups-in-v10) |

Versions 2 and 3 accept 1–16 system signals. Each has a unique stable `id`, a
display `name`, `source` set to `system`, a `metric` and integer bounds.
One basis point is 0.01%.

| Metric | Meaning | Bounds |
|---|---|---|
| `cpu.usage` | Whole-machine CPU utilization | `0 <= min_bp < max_bp <= 10000` |
| `memory.usage` | Physical RAM used | Same percentage bounds |
| `battery.level` | Remaining battery capacity | Same percentage bounds |
| `battery.charging` | Charging state | Fixed `min_bp = 0`, `max_bp = 10000` |

Charging uses 0 for off and 10000 for on. A missing reading is unavailable.
The [system dashboard](../examples/system-dashboard.json) uses battery
level on the four arrows alongside the CPU and RAM rows. Charging is an
optional, separate signal. Studio checks that the engine supports each
metric before pausing to save. A missing battery leaves only the affected
meters idle and does not prevent saving or resuming.

A layer with `kind = "gradient-meter"` references the signal by `signal_id`
and supplies exactly three RGB byte triples in `colors`. Multiple layers
can share a signal. Renaming it preserves references. Removing a referenced
definition fails validation, even for a disabled layer.

Select one or more distinct named 80HE ANSI keys. The default is F1–F12.
Zones, groups, variants and crossfades are unsupported for meters. Keys fill
in physical matrix order, left to right within each row, starting at the top.
Click order and selector order have no effect. For example, a 50% meter over
WASD lights W and A. The renderer clamps the input to the configured bounds
and rounds the number of filled keys down. Each position has a fixed color
along the three-stop ramp. A single key lights in the high color at the upper
bound. Earlier v2 builds only accepted F1–F12. Unfilled keys let lower layers
show through. Layer brightness, opacity, blend and the final brightness cap
use the same pipeline as other layers.

### Dashboard reference frames

For the unedited starter, each row below gives the number of lit keys in
matrix order. The number row starts at 1 and ends at 0. The arrows fill
↑, ←, ↓, →. Unlit positions preserve the lower layer.

| CPU | RAM | Battery level | F keys | Number keys | Arrows |
|---|---|---|---:|---:|---:|
| 50% | 60% | 75% | 6 | 6 | 3 |
| 100% | 0% | 25% | 12 | 0 | 1 |
| 99.99% | 99.99% | 99.99% | 11 | 9 | 3 |
| Warming | 100% | Unavailable | 0 | 10 | 0 |
| 50% | Stale | 100% | 6 | 0 | 4 |

For a separate one-key charging meter, charging lights the key in the high
color. Both off and unknown leave the lower layer visible. Inspect
`health` and `value_bp` to distinguish a ready zero from a missing reading.
A level below 25% also fills no arrows. Use more keys for finer steps.

### API signals in v4

The same `signals` array can contain up to 16 definitions in total. System
entries keep their earlier shape. An API entry looks like this, with
illustrative IDs.

```json
{"id":"outside","name":"Outside temperature","source":"api",
 "connection_id":"api-berlin","field_id":"field-temperature",
 "unit":"°C","min_milli":-10000,"max_milli":30000}
```

Use the generated local IDs. The signed bounds are thousandths of the
display unit, within ±1,000,000,000 whole units. The lower bound must be
strictly smaller. Units are labels of up to 32 UTF-8 bytes. An empty label
is valid. A field can drive different signals with different bounds.
The setup contains no endpoint, query, JSON path, approval or readings.

The [Studio editor and engine](api-sources.md) support saving and activating
v4 setups. Disabled meters and unused signals can reference unavailable
fields. An enabled API meter needs a locally approved connection to resume.
The v1 sharing restriction still applies.

### Command signals in v5

```json
{"id":"disk-used","name":"Space used","source":"command",
 "connection_id":"cmd-01","field_id":"field-01",
 "unit":"%","min_milli":0,"max_milli":100000}
```

The IDs here are illustrative. The provider, connection ID and field ID
together identify a reading. Matching IDs from another provider cannot
supply its value. All three signal kinds share the same 16-signal limit
and unique signal ID namespace. Command fields use the v4 numeric bounds.
Executable paths, arguments, selectors and permission flags are invalid
inside setups. Sharing rejects command signals, including unused ones.

Removing the final command signal lets Studio select the minimum earlier
schema. Removing only its layer keeps the field and still requires v5.
Missing local bindings can be saved for repair. Opening a setup only reads
the command cache. [Start live preview or resume lighting](command-sources.md#preview-and-activate-a-meter)
to request scheduled runs from approved sources. Simulation stays local.

### Color scales in v6

A `color-scale` layer maps the current reading to one color across its
target. Put a `gradient-meter` later in the layer list to draw it over the
wash. The two renderers can use the same signal and publication. A meter
can fill at 30 °C while the wash continues changing up to 35 °C.

```toml
target = { kind = "whole" }
[setup.layers.renderer]
kind = "color-scale"
signal_id = "temperature"
stops = [
  { value_milli = -10000, color = [50, 100, 245] },
  { value_milli = 0, color = [34, 211, 238] },
  { value_milli = 15000, color = [74, 222, 128] },
  { value_milli = 25000, color = [245, 158, 11] },
  { value_milli = 35000, color = [244, 63, 94] }
]
```

Use this fragment inside an embedded `[[setup.layers]]` entry with an ID
and name. The referenced signal must exist. The JSON example uses placeholder
local IDs. To replay the recorded Berlin reading without a connection, run
`cargo run --locked --bin underglow -- color-scale-dev` from the repository root.

- Supply 2–8 strictly increasing integer positions in thousandths of the
  source unit, bounded to ±1,000,000,000,000. Each color contains three RGB
  bytes. System percentages use 1000 per percent, so 50% is 50000.
- The renderer clamps at the end stops and linearly interpolates each RGB
  channel between neighbors, rounding ties up. Missing, stale and warming
  samples reveal lower layers. A ready zero or black color still covers the target.
- Use `whole` for the 80HE ANSI 6 × 17 matrix or a `selection` containing
  distinct named keys. SDK padding stays dark. Zones, groups, variants and
  transitions are unsupported for this renderer.
- Removing the last scale restores the minimum version for the remaining
  signal definitions. Local v6 setups retain the v1-only sharing restriction.
  The companion lists scales under `read_only_color_scales` in MCP inspection
  and accepts edits only to system meters.

For weather, **New setup → Temperature wash** binds the saved Open-Meteo
temperature field. The Berlin example must be linked before saving.
Only the field identity, unit, range and layer settings belong in the
setup. The recorded value and simulations remain local to the editor.
See the [installed wash trial](studio-testing.md#test-a-temperature-wash-on-the-installed-pair).

For other signals, choose **Add layer**, select a signal and choose **Color scale**.
New scales start below existing layers. You can also select a meter and
choose **Convert to color scale** to keep its palette and target. Choose **Entire keyboard** to cover the matrix, or
**Edit named keys** to restrict the layer to named positions. When changing a linked
unit, confirm whether to keep the numeric stops or reset every affected
scale to two stops at the new range limits. Neither option converts values. Local simulation is available even
if the engine needs an update. Studio checks for both setup v6 and
`studio-color-scale-v1` before pausing for a v6 save or resuming a v6 setup.

The engine control preview and desktop frame include a `visualizations` map
keyed by layer ID. It reports the signal, health, raw reading, unit and
whether the layer contributes. A scale reports `resolved_rgb` before
brightness and whether the reading was clamped. A meter reports
`normalized_bp` and `lit_count`. Inspect the frame's RGB values for the
result after compositing and brightness. Existing meter diagnostics remain
available. API field readings can include `next_run_ms`, the estimated
delay until the next scheduled request. Reading it does not trigger a poll.

### Threshold indicators in v7

A `threshold-indicator` takes one numeric signal. Place this fragment
inside a layer above the weather wash and CPU meter. Replace `disk-used`
with the ID of the setup's percentage signal.

```toml
target = { kind = "selection", keys = ["Escape"] }
[setup.layers.renderer]
kind = "threshold-indicator"
signal_id = "disk-used"
[setup.layers.renderer.threshold]
bands = [
  { value_milli = 80000, color = [255, 170, 0] },
  { value_milli = 90000, color = [255, 35, 35] }
]
deadband_milli = 0
```

- Supply 1–8 strictly increasing lower bounds in raw thousandths, with
  the same numeric limits, RGB format and target rules as color scales.
  The highest matching bound wins, including equality. Values outside
  the meter range still count. No interpolation occurs.
- Omit `idle_color` to reveal lower layers below the first bound. A supplied
  RGB triplet covers the target even if black. Missing, stale or warming
  readings always reveal lower layers and clear band memory.
- Optional `deadband_milli` is a nonnegative exit margin up to 10¹².
  A crossed bound stays active until the reading falls strictly below
  that bound minus the margin. Entry never uses the margin. Each layer
  keeps independent live and simulated history. Recompiling the setup
  resets history. Neither readings nor history are serialized.
- In `visualizations`, `band` is a zero-based index or null for idle or
  missing data. Check `health` and `resolved_rgb` to distinguish these states.
  A transparent idle indicator reports `active: false`.
- Studio requires setup v7 and `studio-threshold-indicator-v1` before
  pausing to save or resuming. Disabled indicators still require v7.
  Removing the last one restores the minimum version for the remaining
  layers and signals. MCP exposes `read_only_threshold_indicators`.
  Existing command approvals, polling and sharing restrictions still apply.

### Signal pulses in v8

The [battery pulse example](../examples/battery-pulse.json) binds the
four arrows to the system battery level. Its renderer in TOML is

```toml
[setup.layers.renderer]
kind = "signal-pulse"
signal_id = "charge"
[setup.layers.renderer.pulse]
color = [52, 211, 153]
period_at_min_ms = 1500
period_at_max_ms = 6000
low_brightness = 38
high_brightness = 255
```

- Any numeric signal can drive the pulse. Clamp the reading to its range
  and interpolate the full cycle duration linearly between the endpoints,
  rounding to the nearest millisecond. Each endpoint must be 1,000–30,000 ms.
  Either order is valid, including equal endpoints.
- All target keys share one smooth cosine cycle. Brightness moves from
  low to high and back before layer and global brightness are applied.
  Both limits are integers from 0 to 255 and low must be less than high.
  The target may be the whole keyboard or a selection of named keys.
- Playback starts at the low limit. A changed reading preserves phase.
  Missing, warming or stale data clears phase and reveals lower layers.
  When the signal returns the pulse starts at the low limit again.
- The frame's `visualizations` entry includes `period_ms` and `brightness`.
  No phase, reading, simulation or steady preview setting is persisted.
  The older fixed-period `pulse` renderer is unchanged.
- Even a disabled signal pulse requires v8 and `studio-signal-pulse-v1`.
  Removing the last pulse allows Studio to save the lowest version required
  by the remaining layers and signals. MCP exposes `read_only_signal_pulses`.

### Conditional layers in v9

A gradient meter, color scale, threshold indicator or signal pulse may
have one `show_when` group. Omit the key for unconditional visibility.
The [battery example](../examples/battery-context.json) includes a steady
amber layer with the following rule in TOML.

```toml
[setup.layers.show_when]
match = "all"
conditions = [
  { signal_id = "charging", op = "is-off" },
  { signal_id = "charge", op = "gte", value_milli = 15000 },
  { signal_id = "charge", op = "lt", value_milli = 30000 },
]
```

- Use `all` or `any` with one to eight rows. Repeating a setup signal ID
  allows intervals. Empty groups, explicit nulls and unknown keys are invalid.
- Use `is-on` or `is-off` for `battery.charging` and omit `value_milli`.
  Other inputs require `lt`, `lte`, `gt`, `gte`, `eq` or `ne` and an integer
  `value_milli` in raw thousandths before clamping. Percentages use
  0–100000 in steps of 10. Field values allow −10¹² through 10¹².
- Warming, stale and unavailable readings give `unknown`, including for
  `ne` and `is-off`. A failed row decides All. A passing row decides Any.
  Otherwise any unknown row leaves the group unknown. Only a passing group
  can draw, subject to the layer's own activation and renderer input.
  Hidden layers reveal the underlying color. A pulse restarts at its minimum.
- Enabled layers need every input even while hidden. Review API sources
  and approve local commands used only in conditions before resuming.
  Disabled layers keep their references without creating live demand.
- Check for setup v9, `studio-signal-conditions-v1`, each renderer feature
  and the relevant provider capabilities. No readings or grants are saved.
  Removing the final condition group restores the minimum setup version.
  Public setup sharing remains v1 only.

For conditioned layers, `preview.visualizations` reports `activation_active`
separately. An enabled layer also includes `show_when.result` and ordered
`show_when.rows` with `index`, `signal_id`, `health`, `value_milli` and
`result`. Results are `pass`, `fail` or `unknown`. Unavailable values are
null. A disabled layer has no evaluation. Older frames omit both additions.
MCP lists these groups under `read_only_signal_conditions`.

### Layer groups in v10

The optional `layer_groups` array associates existing layers by stable ID.
The `layers` array remains the render stack, bottom to top. Key selections
still use `groups`. Visibility rules still use `show_when`. Group metadata
adds no enable switch, source demand, pixel transform or animation clock.

```toml
[[setup.layer_groups]]
kind = "battery-status"
id = "battery-status"
name = "Battery status"
members = { low = "battery-low", critical = "battery-critical", charging = "battery-charging" }
```

- Omit the array when empty. Require v10 exactly when present. Reject null,
  unknown fields and duplicate group IDs. Each group covers 2–64 adjacent
  signal layers. List groups in stack order. No layer can appear twice.
  Disabled layers are checked too. The 64-layer cap permits 32 pairs.
- A `battery-status` group references three layers in low, critical,
  charging order. They share a target, full-range level and charging
  inputs, full opacity and brightness, normal blending and always-on
  activation. Two constant color scales cover the noncharging intervals
  [critical, warning) and [0, critical). A pulse appears while charging.
  Use All on each member. Match charging off and both bounds on low,
  charging off and the upper bound on critical, and charging on for the pulse.
  The shared cutoff must agree in both rules. Require
  `0 < critical < warning <= 100000` in steps of 10 thousandths of a percent.
- A `custom` group lists member IDs in an array. Its optional `parameters`
  array contains up to eight named links. Each has a unique local `id`,
  a `name`, a `signal_id` and 2–64 `comparisons` of the form
  `{"layer_id":"low","op":"gte"}`. Each must select exactly one numeric
  condition on a member using that signal. All linked values must agree.
  A row can belong to only one link. For example, link one member’s `lt`
  and another’s `gte` to keep a warning boundary consistent.
- Grouped setups require version 10 and `studio-layer-groups-v1` alongside
  the features used by the children. Saving or resuming a conditional
  group also requires `studio-signal-conditions-v1`. MCP reports
  `read_only_layer_groups` and excludes grouped meters from edits.
  Public sharing remains v1 only.

Opening an older setup never groups layers automatically. Remove the last
group and recompute the minimum version to return to a flat document.
The whole library can still require v10 if another grouped copy remains.

### Local visualizations

The optional `studio-visualization-presets-v1` engine capability adds a
private `visualizations.json` alongside `state.json`. Its version 1 envelope
contains a separate revision and up to 64 [items](../src/visualizations.rs).
Each item contains one group, its ordered layers and typed input slots.
Renderer, condition and parameter references use local IDs. System slots
carry a metric and bounds. Field slots carry a provider, unit and bounds.
There are no references back to a preset in a setup. Inserting one creates
ordinary v10 content.

The catalog limit is 768 KiB, with 256 KiB per item. A missing file means an
empty catalog. If the engine refuses to read it, preserve the file before
updating the engine or restoring a matching owner-only backup with both
apps stopped. The engine reads this file only for catalog requests. Setup
loading and lighting continue independently.

### Live readings

The engine samples CPU once a second and physical RAM every two seconds on
demand. CPU needs a first measurement interval. Memory is a point-in-time
ratio of used to total physical RAM, rounded to the nearest basis point.
Linux uses total minus available. macOS counts internal pages less purgeable
pages, plus wired and compressed pages. The ratio excludes swap and process
limits. A failed measurement contributes no pixels. A measured zero is valid.

Battery level and charging share one observation every five seconds on
demand. macOS uses the present internal battery reported by IOPowerSources.
Linux reads system batteries from the [power supply class](https://docs.kernel.org/power/power_supply_class.html)
under `/sys/class/power_supply`, excluding UPS
and peripheral batteries. One battery uses reported capacity or a matched
remaining/full pair. Multiple packs require comparable energy counters
and use the ratio of sums. Charging is on if any pack is charging and off
only when all explicitly report off. Missing status leaves capacity usable.

An unavailable battery reading can include a `reason` of `no_battery`,
`missing_field`, `incompatible_units` or `read_failed`. The worker keeps
checking while there is demand.

```sh
underglow control studio-info
underglow control studio-samples cpu.usage memory.usage battery.level battery.charging
underglow control preview
```

`studio-info` advertises `studio-samples-v1` and a `supported_metrics` list
independent of the setup versions the engine can read. The request takes one
or more distinct supported IDs, up to four. The corresponding socket request
is read-only.

```json
{"schema_version":1,"action":"studio-samples","metrics":["cpu.usage","memory.usage"]}
```

The response contains an engine `generation` and a `samples` map keyed by
the requested IDs. Each entry carries a decimal-string `sequence`, `age_ms`,
`health` and `value_bp`. Compare sequence numbers within the same provider
and engine generation. Warming, stale and unavailable readings have null
values. CPU expires at three seconds, RAM at six and battery readings at
fifteen. A request renews demand for five seconds for CPU and RAM, or ten
seconds for battery, even when lighting is paused. Only enabled signal layers
renew demand from active lighting.

`control preview` returns readings and per-layer `preview.meters` from the
same snapshot used to render the pixels. The meter map excludes color scales, indicators and signal pulses. For CPU consumers it retains the
scalar `sample` also returned by `control studio-sample cpu.usage`.
Simulation stays private to Studio. A setup stores only definitions.
Public sharing remains v1-only.

## Studio storage and rollback

Studio uses the same per-user state directory as the companion app and CLI.
The engine checks the generation, current setup ID, setup revision and library
revision from `control studio-info` before applying a Studio mutation.
`control studio-pause`, `control studio-save` and `control studio-resume` take
`--generation`, `--id`, `--revision` and `--library-revision`. Save also takes
`--mode active` for the current ID, `--mode create` for a fresh ID or
`--mode library` for an existing inactive entry, and reads a setup from stdin.
Save commits the library and selected setup together while paused. Read the
returned identity before any subsequent operation. Resume is always explicit.
If a save acknowledgement is lost, Studio checks the committed identity and
content without resending the write.

For API setups, check for `studio-api-activation-v1` and v4 support.
Pass the reviewed source store revision as `--source-revision` to the
Studio commands. Studio gets this from the local source list. A changed
store invalidates the confirmation before a pause, save or resume.
Plain `control resume` cannot start API layers. A successful activation
records the required source revisions separately in engine state. Engine
restart verifies those revisions before opening the keyboard. A user pause
clears the activation record.

For setups containing command fields pass `--command-revision` from `control studio-info`. For
Resume check `studio-command-activation-v1` and pass that revision whenever
an enabled layer uses a command. Mixed setups require both revisions when
both providers are involved. The engine checks both stores under one lock.
Every required command field must exist and have a current session grant.
Plain `control resume` cannot activate command layers. These setups persist
paused, including mixed setups. No approvals or live readings enter a setup.

Studio checks `setup_versions` and the save and pause features before
requesting a pause. The engine checks the selected setup and the entire
library. Even one inactive setup can require a newer reader. Existing
state must be paused before a version upgrade. The engine saves private
snapshots next to `state.json`, including when running in simulation.

| Upgrade | Copy of the previous state |
|---|---|
| v1 → v2 | `state.before-signals.json` |
| v2 → v3 | `state.before-system-metrics.json` |
| v1 → v3 | Both files contain the same previous v1 state |
| v3 → v4 | `state.before-api-signals.json` |
| v4 → v5 | `state.before-command-signals.json` |
| v5 → v6 | `state.before-color-scales.json` |
| v6 → v7 | `state.before-thresholds.json` |
| v7 → v8 | `state.before-signal-pulses.json` |
| v8 → v9 | `state.before-signal-conditions.json` |
| v9 → v10 | `state.before-layer-groups.json` |
| Any skipped versions | One identical copy for each crossed boundary |

A failed backup blocks the state change. A retry can reuse an identical
backup. A later upgrade with different state preserves the original and
creates a timestamped copy. A fresh installation has no prior state to copy.

For v10 → v9 stop Studio and the engine, preserve the entire runtime
privately and restore the matching `state.before-layer-groups.json` or
timestamped snapshot as `state.json`. A v9 engine cannot read a library
with even one inactive grouped setup. Later edits remain in the preserved
runtime. Reopen paused and check the selected setup before resuming.

For v9 → v8 stop the engine and restore the matching
`state.before-signal-conditions.json` or timestamped snapshot. A v8
engine cannot read a library containing even an inactive conditional setup.
Keep the newer state separately if you want to return to it.

For v8 → v7 restore the matching `state.before-signal-pulses.json` or
timestamped snapshot. A v7 engine cannot open a library containing a pulse.

For v7 → v6 restore the matching `state.before-thresholds.json` or
timestamped snapshot. Saving even an inactive indicator upgrades the library.

For v6 → v5 use the corresponding `state.before-color-scales.json` or
timestamped snapshot from immediately before that upgrade. It covers the active
setup and the entire library, including inactive copies. A v5 engine cannot
read a library containing even a disabled color scale.

For v5 → v4 use `state.before-command-signals.json` even when the
selected setup uses only API or system fields. It snapshots the complete
library before the first command save. The source stores are separate.

To roll back, stop live commands with `underglow control command stop`,
disable API updates and preserve the private `api-sources.json` and
`command-sources.json`. Pause lighting, stop the engine and ensure a service will not
restart it. Preserve the newer `state.json` separately. Copy the appropriate
pre-upgrade snapshot to `state.json` with private permissions (0600), leaving
the original backup and `connections.json` intact. Start the older engine
with `--paused` in the same state directory and verify the selected setup.
Keep the matching `api-cooldowns.json` with the newer source store.
Restoring a snapshot leaves API approvals unchanged and cannot recover
deleted fields. Command approvals and test receipts expire on engine exit. To return to the newer version, stop the earlier engine, restore the
preserved library and matching private source files with mode 0600, and
start the matching engine paused. Check every connection and shared copy
before enabling requests or lighting. Later edits stay in the version
where they were made.

## Layer fields

Each layer has `id`, `name`, `renderer`, `target`, and optional `enabled` (true),
`brightness` (255), `opacity` (255), `blend` (`"normal"`), and `activation` (always).
Brightness and opacity independently use integers 0..255. Unknown blend modes,
out-of-range opacity and unsupported fields are rejected, including on disabled
layers. Older documents without these fields render unchanged.

### Blend contract

`blend` is one of `"normal"`, `"add"`, `"multiply"` (case-sensitive strings).
Composition is bottom-to-top, channel-linear integer RGB, **not gamma-corrected**.
For destination `d`, source `s`, opacity `a`, define `R(n) = floor((n+127)/255)`:

* Normal: `R(d*(255-a) + s*a)` (alpha replacement).
* Add: `min(255, d + R(s*a))` (saturating addition).
* Multiply: `R(d*(255-a) + R(d*s)*a)` (rounded multiply, then alpha interpolation).

Every mode at opacity 0 leaves the destination unchanged. Normal at 255 is exact
replacement, including opaque black; at 128 black dims the advancing underlying
effect, rather than freezing it. Add black is neutral; multiply black at 255
produces black. Multiply over an uncovered black destination remains black.
Targets and activation eligibility apply before blending; lower animations and
facts continue advancing even when obscured. The low-level compositor preserves
signed priority ordering and first-declaration-on-top for equal priorities.
Canonical setups give higher stack indices higher priority.

Logical-layer opacity/blend are shared by every behavior variant; they are not
renderer brightness or per-appearance brightness overrides. Save/Discard,
library persistence and import/export retain these declarative fields without
granting executable connector trust or activating hardware.

Renderer tables use `kind`:

| Kind | Settings |
| --- | --- |
| `effect` | Existing `effect` enum, optional `palette`, `speed` (100; 10..400) |
| `solid` | RGB `color` |
| `pulse` | RGB `color`, `period_ms` (1000; 1..60000) |
| `sweep` | Active RGB `color`, `period_ms`, optional `background` (opaque black) |
| `ripples` | Optional `palette`, or both `base_color` and `ripple_color` |
| `reactive` | `effect` (`constellation`, `heatmap`, `afterimage`), optional `palette` |
| `focus` | `focus_minutes` (25), `break_minutes` (5), `cycles` (1), `start_paused`, `meeting_safe`, `dim` (all false) |

Missing palettes use catalog defaults. Fixed-color effects (including Matrix)
reject explicit palettes. Row test rejects nondefault speed. Two-tone ripples
reject an explicit palette or an incomplete color pair. Focus durations are
bounded to 1..1440 focus minutes, 0..1440 break minutes, and 1..100 cycles.
RGB values require exactly three 0..255 integers. Unsupported fields are errors,
not silently ignored settings. `Renderer::catalog_id()` connects built-in
renderers to the existing shared visualization catalog.
Pulse is a smooth cosine from 64/255 to full intensity over one period. Sweep
sorts target keys by physical x/y and moves a cyclic four-key fading trail over
one period. Its background is explicit: `background = { kind = "solid",
color = [0, 0, 0] }` (the default when omitted), or
`background = { kind = "transparent" }`. Any solid color, including black,
covers the target. Transparent background reveals lower layers; with no lower
layer it is off. The trail fades toward the solid color or through to the lower
layers using renderer coverage, never by treating black RGB as transparency.
Old sweeps and migrated legacy scenes retain exactly their opaque-black look.

Per-key renderer coverage multiplies layer opacity once, using
`R(layer_opacity * coverage)`, then uses the same blend math above. Inspection,
coverage and transitions use that same coverage. Crossfades interpolate
premultiplied color and coverage to avoid dark/color halos. Opaque renderers
retain their previous RGB and blend behavior. These reuse legacy scene
appearances (`period_ms = 2000` for legacy pulse; target key count times 100 ms for legacy sweep).

Targets use `kind = "whole"` or `kind = "selection"`. Selections combine `zones`,
physical `keys`, and named `groups` by union. Empty selections are invalid, never
implicitly whole. Zones are `function`, `alpha`, `navigation`, `arrows`, `system`.
Top-level `groups` maps group IDs to nonempty, flat lists of physical key names.
Named keys reuse the 80HE ANSI mapping (`F1`, `ArrowUp`, `W`, etc.), not OS text
or remappings. `LightBar` selects all ten 80HE indicator LEDs. Select
individual LEDs with `LightBar1` through `LightBar10`. For example,
`keys = ["LightBar3", "LightBar4"]` targets two LEDs. Meters fill in
ascending LED order regardless of selection order. Whole keyboard and
zone targets exclude the bar. Arbitrary coordinates, nested groups, and other
keyboard layouts are not implied by this schema. Layout validation remains a
separate runtime responsibility before applying targets to a device.

Activation tables also use `kind`:

- `always`: no selectors.
- `while-state`: `source`, optional `instance`, optional `state`.
- `on-event`: `source`, optional `instance`, `event`, `duration_ms`.
- `on-transition`: `source`, optional `instance`, optional `from_state`, `state`,
  `duration_ms`.

Transient durations are 1..60000 ms. Missing instance matches any session;
missing while-state state means source presence. Source IDs are external fact
selectors, not executable definitions. Missing/offline sources are allowed and
hide conditional layers. Capability checking and variant behaviors can extend
this neutral activation/appearance split without connector-specific renderers.
Editors can use the separate [source capability registry](source-capabilities.md)
for declared choices and repairable activation warnings; canonical setup
validation remains source-neutral and retains unknown/offline selectors.

The GUI's **Behavior appearances** form edits the selected logical layer's base
condition and its appearances without TOML or rule IDs. Choose Always, While a
source matches (presence or state), When an event occurs, or When a state changes.
Source metadata supplies state/event choices and supported any/exact instance
selectors. Optional live observations are marked **unknown/observed**, never
promoted to supported metadata. Missing or undeclared saved selectors remain
visible with repair warnings; simply opening the form does not rewrite them.
Exact IDs can be typed or chosen from observations and may name ephemeral
producer sessions, not windows or focus. Transient durations are 1..60000 ms.

Select **Base / fallback appearance** to choose whether the base remains visible
offline (Always) or hides with source absence/expiry (While source is present).
Appearances share the layer target and can inherit its brightness or explicitly
override it. Changing an appearance's renderer preserves brightness inheritance.
Add, rename, enable, delete and change appearance priority in the same form;
these are draft edits governed by the existing Save/Discard controls. No form
starts a connector, grants executable trust, or resumes physical lighting.

## Logical behavior variants

### Controlled appearance transitions

An optional logical-layer `transition = { duration_ms = 250, curve = "smooth-step" }`
crossfades between visible selected appearances. Duration is 0..5000 ms; the
default is 0 (instant), preserving old documents and frames. Curves are `linear`
(default) and `smooth-step`. Variants inherit this timing, target, opacity and
blend mode; appearance brightness is applied once before the crossfade, then
logical opacity/blend and the final global safety cap are applied normally.

The shared monotonic evaluation clock drives transitions, not wall time or
animation speed. Paused scenarios freeze the fade; manual steps advance it
deterministically. Each logical layer retains at most two frames: the outgoing
visible frame is frozen while the incoming renderer continues animating. A rapid
retarget starts from the last presented mixed frame, without a flash or nested
transition tree. Preparation is an explicit mutable frame boundary; rendering,
coverage and explanations are read-only and cannot advance or retrigger fades.
Library callers opt into fades by calling `CompiledSetup::prepare_render` once
after observing facts/advancing input and before read-only render/composition or
coverage capture, with the same render context. Existing callers that only
render remain compatible and switch appearances instantly.

Fades never prolong configured appearance deadlines or source leases. Expiry, removal and
unavailable selected input hard-hide the affected appearance (or immediately
show its available fallback). Baseline, resume, generation/reset and document
reconfiguration clear visual history; startup/resume shows current persistent
facts immediately without replaying completion events or old fades. Physical
Pause/Stop releases ownership immediately; it never waits for a visual fade.
No transition starts a connector, reacquires input/RGB SDKs, grants executable
trust, or resumes hardware. The inspector edits duration/curve in the draft;
preview badges distinguish frozen historical pixels from currently matched
conditions. Save/Discard, library storage and declarative sharing retain timing.

`variants` defaults to an empty list (omitted when saving an old setup). Each
strict variant has a stable `id`, editable `name`, `enabled` (default true),
`activation`, `renderer`, and optional `brightness`. IDs are unique **within the
logical layer**, not across the setup. Variants inherit the layer's target;
brightness overrides, rather than multiplies, the layer's value. Disabled
variants are validated too. There are at most 16 variants per layer, within the
same 256 KiB input/output document limit; transient durations remain 1..60000 ms.

Exactly one appearance contributes per logical layer per frame:

1. Active `on-event`/`on-transition` variants outrank persistent variants.
2. Within either class, the **last** active variant in declaration order wins.
3. If none matches, the original layer renderer is a fallback, gated by the
   original layer activation. Disabling a layer hides all its variants.

An absent instance selector means **any matching live instance**. Put idle
before working so any working session beats any number of idle sessions.
Source names and facts are interpreted through generic source conditions.
An always-on fallback deliberately remains visible offline. For a status layer
that hides offline, use source-presence activation on its fallback as below.
`Always` variants likewise deliberately remain visible without a source.

Each transient variant has one bounded occurrence slot: a newer matching
occurrence (from any session) replaces its previous occurrence, not a queue.
Event IDs/cursors are deduplicated by the existing registry/evaluator.

An event must still be fresh when first observed. Once accepted, its canonical
appearance ends at receipt time plus the configured duration (1–60,000 ms),
rather than at the event's freshness deadline. Delayed observations and repeated
batches never restart that window. If the emitting session had a state lease,
removal, expiry or a renewal after an expiry gap ends its appearance immediately,
even while other sessions report. Continuous state renewals keep that session
present but never move the configured animation deadline. Event-only appearances
have the same finite display window without inventing persistent state.

State-transition windows remain capped by the triggering state lease.
Transitions require two observed, contiguous states of the same session; first
appearance, expiry, removal and same-state renewals are not transitions. Expiry
is exclusive. Resume baselines all appearances and discards historical events
and transitions; registry failure clears conditional appearances. The existing
legacy standalone automation evaluator remains lease-capped and unchanged.

For example, one editable build status layer over an arbitrary background:

```toml
schema_version = 1
id = "agent-status"
name = "Agent status"

[[layers]]
id = "background"
name = "Background"
renderer = { kind = "solid", color = [8, 8, 16] }
target = { kind = "whole" }

[[layers]]
id = "sessions"
name = "Agent sessions"
brightness = 180
renderer = { kind = "solid", color = [0, 0, 80] }
target = { kind = "selection", keys = ["F1", "F2"] }
activation = { kind = "while-state", source = "build" }

[[layers.variants]]
id = "idle"
name = "Idle"
activation = { kind = "while-state", source = "build", state = "idle" }
renderer = { kind = "solid", color = [0, 40, 100] }

[[layers.variants]]
id = "working"
name = "Working"
activation = { kind = "while-state", source = "build", state = "working" }
renderer = { kind = "sweep", color = [0, 100, 255], period_ms = 1000 }

[[layers.variants]]
id = "finished"
name = "Finished"
activation = { kind = "on-event", source = "build", event = "finished", duration_ms = 2000 }
renderer = { kind = "pulse", color = [0, 255, 80], period_ms = 600 }
```

The same status item can target any selection or the whole keyboard, and any
catalog renderer can serve as its background or appearance. Mutually exclusive
reactive/ripple variants share one logical input-resource budget; two enabled
logical input-consuming layers are still rejected, even on disjoint targets.
The engine remains the only SDK owner/RGB writer. Compilation, selection, and
preview add no acquisition, producer, trust, or automatic-resume path.

`CompiledSetup::selected_appearance(layer_id)` exposes the selected variant ID
(`None` for fallback), activation, renderer, effective local brightness, and
occurrence start/deadline. An outer `None` means hidden. This is pre-occlusion
data for diagnostics/editors; it does not claim a higher stack layer left keys
visible. `elapsed` is the conditional appearance's evaluator time minus its
activation start; always-on appearances instead use setup elapsed time. Call
`observe` on monotonic registry time to update selection, animation and expiry.

## Validation and safe replacement

`SetupDocument::from_toml()` validates before returning; `to_toml()` validates
before serialization; `replace_from_toml()` assigns only after parsing and
validation succeed, preserving the last valid setup after errors. Public serde
types also support JSON; callers using raw serde must call `validate()` before
accepting the document. Text input should be bounded before raw deserialization.

Limits: 256 KiB document text, 64 layers, 64 groups, 128 keys per selector/group,
5 zones and 64 group references per selection. IDs/selectors are at most 128
bytes of ASCII letters/digits or `-_.:/`; display names are nonempty, at most
128 bytes, and contain no control characters. Disabled layers and unused groups
are also validated. Unknown versions, fields, groups, and keys are rejected.

This data contains no SDK paths, executable definitions, connector trust,
network actions, or physical activation settings. Reading/importing a setup
cannot start a connector or take over keyboard lighting.

## Shared runtime and engine integration

`underglow::layer_runtime::CompiledSetup::compile(&document)` validates data and
resource combinations without acquiring hardware. At most one **enabled**
analog-input layer (ripples or reactive) is currently supported, including across
conditional layers; disjoint masks do not create separate SDK ownership. Disabled
layers still undergo document validation. Physical names and analog renderers
require an 80HE ANSI layout, checked again against the live device.

The runtime reuses the catalog effects, reactive/ripple simulations, focus timer
and renderer, and shared blending compositor. `composition(ctx, elapsed)` exposes
ordered active contributions with masks and stack-index priorities;
`compositor::winning_layer` identifies the top nonzero-opacity eligible layer
(not necessarily the only contributor). `contributing_layers` reports structural
contributors after opaque normal replacement. RGB coincidences, saturation and
rounding do not claim structural obscuration. `render(ctx, elapsed)`
produces one fresh RGB frame, with uncovered keys and non-key cells black.
Global `ctx.brightness` is a safety multiplier: effective brightness is
`layer.brightness * ctx.brightness / 255`, applied once. Layer palette/speed
settings (or catalog palette defaults) are authoritative. After blending, final
RGB channels are clamped to `ctx.brightness` by the same `compose_capped` helper
for live output and coverage/preview capture. This is a ceiling, not a second
multiplier: additive layers cannot exceed global safety brightness and default
normal frames are not double-dimmed.

Pass **unscaled monotonic elapsed** time to `render`/`composition`, not the
legacy global speed-adjusted `ctx.animation_seconds`. Each decorative layer
applies its own speed. Conditional appearances use unscaled time since activation,
not setup age. The binary adapter keeps a separate unscaled clock; focus
durations, conditions and input simulation are never multiplied by global speed.

`advance_input(dt, keys)` accepts in-memory HID pressure samples;
`preview_tick(tick)` supplies a deterministic 100 ms demo, while
`preview_tick_at(tick, dt)` accepts a caller's FPS/time step. Each preview owns a
separate runtime; demo samples never enter the live external registry.
`baseline(snapshot, now)` and `observe(snapshot, events, now)` reuse the existing
AutomationRuntime lease/event/transition semantics. Resume discards historical
events and transitions but retains currently leased persistent state. Missing
sources hide only their conditional layers. Registry failure clears conditions;
input failure hides only input-dependent contributions until input recovers
(the live adapter retries SDK initialization only on the next explicit resume).

`run --config examples/layers-profile.toml --preview --preview-format json`
uses the same pure compiler/renderer as live runs, without either SDK or provider
initialization. Ordinary config previews have no live facts. Engine `control
preview` uses an independent canonical runtime with read-only live facts and
synthetic keyboard input, including while paused. Meters can request live
CPU and RAM samples. Preview leaves lighting and external producers unchanged.
Legacy notifications and automation remain optional overlays.

Live setup programs initialize input only in the existing session lifecycle and
never write RGB themselves: the session remains the sole RGB writer. Engine
pause closes that session, restoring/releasing keyboard lighting and clearing
input/transient state. Hardware-free tests cover lifecycle state and composition;
real SDK restoration still requires a physical-device smoke test.

## GUI drafts and composition preview

The layer editor keeps an applied baseline separate from its local draft.
**Discard draft** restores that baseline. **Save composition** submits the complete
draft with the baseline engine revision; a rejected/stale save retains the draft,
baseline, and error. Status refreshes never overwrite dirty work. Saved documents
use the same canonical persistence format and survive restart.

Save is available only while the connected engine reports paused lighting. It
never resumes lighting: physical activation remains the separate explicit Resume
action. Editing, Discard, and composition preview send no lighting commands.

The full keyboard preview owns an independent `CompiledSetup` and uses its shared
renderer/compositor, including opaque black, stack order, layer targets, palette,
speed, and brightness capped by global brightness. **Live facts** inspects only
the private source endpoint in a bounded background worker; it does not start
providers or read physical input. **Isolated input demo** supplies private demo
keystrokes to the same Focus/reactive/ripple simulations and never mixes in live
facts or publishes synthetic sources. These modes never acquire an SDK lease.
Conditional state expires on the extrapolated engine clock. Load, Save, Discard,
mode changes, stale recovery, and endpoint generation changes baseline event
cursors so old completions cannot replay. Ordinary scoped edits preserve unchanged
runtime state through `CompiledSetup::reconfigure`.

### Isolated source scenarios

**Scenario** supplies private external-v1 facts to that same draft evaluator and
compositor. The source picker and state/event buttons come from the connection's
declared capabilities. Remove a session or let its lease expire to simulate a
disconnect.

Choose a session identity (default `scenario-session`), TTL, and a state or event.
Change source or identity and publish another state to compose independent
channels; the picker never clears other channels. **Edit session** selects a
listed state/event identity for further edits or removal. Any-instance conditions
aggregate sessions, exact conditions select one. The bounded simulated-facts list
shows state leases and retained event occurrences, not invented process health.
State does not renew automatically. Events neither renew state
nor imply successful completion. Removal drops state but preserves leased events
according to the existing evaluator semantics. Descriptor TTL ranges describe
real producer output; test TTLs use the registry's bounded 1..300000 ms range.
Invalid identifiers/TTLs are rejected without changing synthetic facts, leaving
the input editable for repair.

The clock starts **paused**. **Play** advances local monotonic time; **Pause**
freezes at the last evaluated instant, including source expiry, transient
deadlines, and every animation. **+100 ms**, **+1 s**, or **Advance ms** step all
channels synchronously without sleeping. A successful step auto-pauses and drops
unevaluated wall-clock drift. Resuming never catches up paused time. Steps cannot
move time backwards; only reset returns to zero.

The Scenario badge remains visible. **Reset scenario** pauses and clears synthetic
facts, sequences, event cursors and deadlines. **Return to Live** does the same and
baselines the latest real snapshot without replaying historical completions.
Save/Discard/reload also baseline event history. Real `LiveSample` snapshots and
event batches are retained unchanged and never mixed into Scenario. Isolated
input demo remains a separate mode; scenario facts do not imply fake keypresses.
No scenario action publishes to IPC, writes the engine, changes saved drafts or
hardware-enabled intent, starts a producer, acquires SDK ownership, or resumes
lighting. Physical activation still requires explicit Resume.

`underglow::scenarios::Scenario` is a pure private `external::Registry` wrapper.
It exposes `publish_state`, `publish_event`, `remove`, typed `apply(Message)`,
`advance_to`/`advance_by(Duration)`, `now`, `limits`, `snapshot`, non-draining
`events_since(cursor)`, `generation` (reset identity), and `reset`. Its own
sequence generator is shared across all message kinds and source/session
identities, independent of live producers.
Manual typed messages use schema 1 and the same protocol bounds. Time is injected
and cannot go backwards; errors do not consume sequences or mutate facts. Each
preview owns its own registry and compiled runtime. This library supports multiple
independent sources/sessions for deterministic tests and the scenario controls.

Preview's `evaluation_now`, `evaluation_elapsed`, `evaluation_brightness`, and
`evaluation_facts` expose the last rendered evaluation inputs; `sample()` always
remains the unchanged real-only transport, even while Scenario is selected.

## Atomic engine edits

`control setup show` returns `setup: {revision, document}` without migration or
activation. Legacy profiles return revision zero and a null document. Use
`control setup replace --expected-revision 0 < setup.json` to install a complete
declarative draft. Imported revisions are ignored: successful edits/replacements
increment the current local revision even when the setup ID changes.

`control setup edit --expected-revision 0` reads a JSON operation array from stdin:

```json
[{"op":"update","id":"matrix","patch":{"renderer":{"kind":"effect","effect":"aurora","speed":100}}}]
```

Operations are `create {layer,index}`, `update {id,patch}`, `remove {id}`,
`duplicate {id,new_id,index}`, `enable {id,enabled}`, and `reorder {ids}`.
Indices and reorder IDs are **bottom to top**; reorder must include every ID
exactly once. Duplicate requires a caller-supplied fresh ID. Patches accept
`name`, `renderer`, `brightness`, `opacity`, `blend`, `target`, `activation`, and
`variants`, never identity.
Replacing a renderer supplies its complete typed settings, not a partial
renderer object. One transaction supports 1..128 operations; stdin is bounded
to 256 KiB. The outer application config remains bounded to 256 KiB too.

Socket protocol v1 actions are `setup-show`, `setup-edit` with `expected_revision`
and `edits`, and `setup-replace` with `expected_revision` and `document`. Successful
responses include the resulting `setup` object. Stale revisions, unknown IDs,
invalid data/resource combinations, live-device incompatibility, and persistence
errors reject the entire candidate before changing saved or running state.

Only `[setup]` changes: connector executables/trust, sources, notifications, and
global settings remain unchanged. Validation and compilation finish before an
atomic synced-file rename; the engine then adopts the precompiled candidate
without SDK reacquisition or provider initialization. Same-ID unchanged renderers
retain input simulations; unchanged activation conditions retain original
deadlines. New/changed conditions baseline current state without replaying old
events. A post-rename directory-sync failure is reported as a durability warning,
not a rejected edit after the file has already committed.

Live analog-input requirement changes and adopting a setup into a legacy live
program require explicit Pause first. Edits never Resume, and paused edits and
previews never acquire hardware ownership. Runtime adapters forward the canonical
edit hook through notifications/automation without restarting unrelated commands.
