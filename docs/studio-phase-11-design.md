# Underglow Studio Phase 11 · Conditional layers

**Design and implementation plan** · Baseline `f925a59` · macOS and Linux · Wooting 80HE ANSI

A layer can use one reading to draw and another to decide when to appear.
The first example uses **battery level** to set the speed of a pulse and
**charging state** to decide whether to show it. The planned inspector
will let users build this behavior without writing code.

Phase 11 is ready for local testing when someone can add battery status
to a copy of Temperature wash + CPU, try every state without touching
the keyboard, understand why the arrows are visible or idle, and run the
saved setup with Studio closed. The installed v8 setup keeps its continuous
green pulse until the user explicitly chooses the new behavior.

- [Battery status v9 setup](../examples/battery-context.json) contains only the two battery signals and three arrow layers.
- [Reference cases](phase-11/battery-cases.json) define the expected layer and period for 18 inputs.
- [Implementation sequence](#implementation-sequence) starts with a pure Rust evaluator.

Phase 11.2 implements the [v9 setup contract](setup-format.md#conditional-layers-in-v9).
Phase 11.3 adds the [Show when editor](../studio/README.md#show-a-layer-only-when-a-signal-matches)
for single conditions. The example loads directly in the current engine.
Phase 11.4 adds All/Any editing and the [Battery status starter](../studio/README.md#add-battery-status-to-the-arrows).
Phase 11.5 adds [paired presets](../studio/README.md#try-a-battery-state)
and [condition diagnostics](../studio/README.md#explain-a-hidden-layer).
Phase 11.6 adds [packaged checks and results](studio-phase-11-testing.md)
and the [Battery status trial](studio-testing.md#battery-status-trial).

## Battery behavior

| Charging | Battery level | What appears on all four arrows |
|---|---|---|
| On | Any valid level | Green breathing pulse, faster at a lower level |
| Off | Below 15% | Steady red, `#FF2323` |
| Off | 15% to below 30% | Steady amber, `#FFAA00` |
| Off | 30% or higher | The layer underneath |
| Either reading missing, warming or stale | Any | The layer underneath, with the reason in Studio |

At **exactly 15%** the arrows are amber when charging is off. At
**exactly 30%** the temperature background shows through. At 10% with
charging on, the green pulse wins because both warning rules require
charging off. No other keys change. A setup with no underlying layer
leaves uncovered arrows dark.

Charging means the OS reports active charging. A full laptop on external
power can report **Not charging**. At 100% in that state, the arrows
show the background. The [macOS](../src/battery/macos.rs) and
[Linux](../src/battery/linux.rs) providers expose charging separately from
level. A future **On external power** signal would need its own provider
contract. Never infer unplugged from charging off.

Use pure green `#00FF00` for the starter. The earlier mint preset looked
teal on the physical 80HE. Keep the verified pulse settings, with a
brightness range of 38–255 and a period from 1,500 ms at 0% to 6,000 ms at
100%. A 50% reading gives 3,750 ms. Apply normal layer and global brightness
after rendering. The existing [battery pulse](../examples/battery-pulse.json)
and saved colors stay unchanged.

### Build it from existing visualizations

Use three ordinary layers with the same target, ordered bottom to top
as shown. The two warnings use a color scale with matching endpoint
colors at 0% and 100%. All three renderers read the same battery level.
Each row is independently editable.

| Layer | Renderer | Show when all conditions match |
|---|---|---|
| Low battery | Amber color scale | Charging is off AND level ≥ 15% AND level < 30% |
| Critical battery | Red color scale | Charging is off AND level < 15% |
| Charging pulse | Green signal pulse | Charging is on |

The rules are mutually exclusive. No priority table or special battery
renderer is needed. If a user edits two layers to overlap, the ordinary
[compositor order](setup-format.md) applies. An inactive layer contributes
no pixels. Painting black would hide the wash.

## Studio workflow

1. Open **Temperature wash + CPU** and choose **Add layer → Battery status**.
   Show a preview of the three layers, keys and signals before applying.
   Offer a blank setup path for systems without a weather connection.
2. Reuse a full-range level signal and a charging signal by metric and
   bounds. Ask which to reuse when multiple definitions match. Create
   missing definitions with fresh IDs. Preserve names, custom ranges and
   simulations on existing signals. Reject the entire edit if it would
   exceed the signal or layer limit.
3. If the selected layer is an existing battery pulse on the arrows,
   offer **Replace this pulse**. Explain that leaving an unconditional
   pulse underneath would keep the arrows lit during normal operation.
   Replace only the explicitly selected layer and preserve unrelated
   layers. Otherwise show overlaps and let the user review them.
4. Apply the starter as one undoable **draft** edit. Place the three layers
   above the background, keep the CPU meter intact and select Charging
   pulse. List all three layers in the ordinary inspector. There is no
   hidden link between them after insertion.
5. Use **Try a state** to simulate both readings together. Try charging
   at 10%, not charging at 10%, 15% and 30%, then missing telemetry.
   Show the actual pair of overrides and any other layers sharing them.
   **Return all to Live** clears them. Preserve Steady preview as a
   display preference.
6. **Save as a new copy** keeps the original dashboard. Review enabled
   layers, conditions and source use. Saving selects the copy paused.
   **Resume lighting** uses only live values after explicit confirmation.
   Closing Studio leaves the engine in charge.

### General rule editor

Add **Show when** to the inspector for gradient meters, color scales,
threshold indicators and signal pulses. Keep the layer enable switch,
renderer input, target and condition controls separate. The default is
**Always** within the layer's existing activation.

```text
Low battery                                      Enabled
Color scale       Battery level                  Arrows

Show when         All conditions match
  Charging        is off                           ×
  Battery level   is at least       15  %          ×
  Battery level   is below          30  %          ×
  + Add condition

Visible · Not charging · Battery level 22%
```

- Choose an existing named signal, or create one through Sources.
  Show the signal's unit and current value next to the operator. Offer
  **Is on / Is off** for charging. Use a numeric input with the signal's
  precision for other readings. Changing the renderer input never silently
  retargets a condition.
- Keep incomplete rows local until **Apply**. Validate in Rust and
  make the whole group one undo step. Cancel restores the last accepted
  group. Removing the last row returns to Always. Switching to Always
  explicitly clears stored conditions on Apply.
- Use **All** or **Any** for the entire list. Display the meaning in words.
  Mark impossible intervals on the same signal and warn about overlapping
  layers. Let users inspect each row's value and result. Keep messages
  readable without color, support keyboard navigation and fit the compact
  600 × 525 window.
- Show distinct states for **Disabled**, **Condition false**, **Waiting
  for a reading**, **Renderer idle** and **Active**. An active layer can
  still be covered by one above it. A charging rule can match while the
  pulse waits for level. Name the missing input in that case.

## Rule contract

### Persisted form

Use an optional `show_when` field on [`Layer`](../src/setup.rs).
It gates the four Studio signal renderers. Keep `activation` for the
existing external state, event and transition rules. If both are present,
both must permit output. The inspector shows any external activation as
read-only and preserves it. Existing signal-layer restrictions on
appearance variants and transitions continue to apply.

```json
{
  "show_when": {
    "match": "all",
    "conditions": [
      {"signal_id": "charging", "op": "is-off"},
      {"signal_id": "charge", "op": "gte", "value_milli": 15000},
      {"signal_id": "charge", "op": "lt", "value_milli": 30000}
    ]
  }
}
```

| Field | Contract |
|---|---|
| `show_when` | Omitted means unrestricted. Reject explicit null and empty groups. |
| `match` | Exactly `all` or `any`. One flat list of 1–8 rows. |
| `signal_id` | Stable setup-local ID. May equal the renderer input or recur in a bounded interval. |
| Numeric `op` | `lt`, `lte`, `gt`, `gte`, `eq`, `ne`. Require exactly one integer `value_milli`. |
| Boolean `op` | `is-on`, `is-off`. Allow only for `battery.charging`. No numeric operand. |

Compare the **raw reading** in thousandths of its displayed unit, before
renderer normalization, clamping or rounding. Use
[`ReadingSample::value_milli()`](../src/meter/readings.rs). A system
reading of 1,500 basis points becomes 15,000 thousandths of a percent.
Use 0–100,000 in steps of 10 for percentages. API and command numbers
use the existing signed `Milli` bounds of ±10¹² and steps of one. A field
threshold may exceed the renderer's configured range. Equality compares
the stored integers. Never parse a formatted label to evaluate a rule.

Reject unknown fields, operators, incompatible types, dangling references,
fractional wire values and out-of-range operands even on disabled layers.
Keep the existing 16 signals, 64 layers and 256 KiB document limits.
Validate the full candidate before mutating history, storage or lighting.
A renderer conversion retains conditions and target where compatible.

### Evaluation

Use three results per row and group. Evaluate every row for diagnostics.
A missing, stale, warming or unavailable input yields **Unknown** for
every operator, including `ne` and `is-off`. Zero is a valid ready sample.

| Group | Pass | Fail | Unknown |
|---|---|---|---|
| All | Every row passes | Any row fails | Otherwise |
| Any | Any row passes | Every row fails | Otherwise |

Only **Pass** opens the gate. A known false row can decide All despite
an unknown row. A known true row can decide Any. Do not treat unknown
as false and then invert it. Missing renderer input always suppresses
output, independently of the group.

The first version is stateless. No nested groups, expressions, references
to layers, timers, debounce, hysteresis or rule-triggered actions. A
reading oscillating around a boundary may switch the visible layer on
each publication. Test this explicitly before considering an exit margin.

## Engine and source lifecycle

1. Add a small pure Rust module in `src/signal_condition.rs` with typed
   comparisons, `All` / `Any` reduction and bounded row results. Compile
   each referenced ID to a [`SignalSlot`](../src/meter/readings.rs).
   Reuse the renderer slot when possible. No string lookup, I/O or
   allocation is needed for the comparisons in the frame loop.
2. Add a single layer dependency iterator covering renderer and condition
   references. Use it in `SetupDocument::requires_signal`, `required_fields`,
   compilation, validation, delete checks and source review. Distinguish
   **referenced** across every layer from **required** by enabled layers.
   A disabled layer protects its references and creates no live demand.
3. Capture the existing immutable reading snapshot once. The
   [battery worker](../src/battery/mod.rs) already publishes level and
   charging together. Bind both even if charging occurs only in a rule.
   Age readings before evaluating the frame. Apply per-ID simulation
   overrides only in the private preview. Never combine a new level with
   a retained charging flag from an earlier battery publication.
4. Use one eligibility decision in [`CompiledSetup`](../src/layer_runtime.rs)
   for selection, rendering, inspection, explanations and the
   `visualizations` map. Require layer enabled, existing activation open,
   rule passed, renderer input ready and renderer-specific visibility.
   Preserve existing analog and target checks. The same frame supplies
   evidence and pixels. Reading diagnostics must never advance time.
5. On a closed gate, clear the pulse phase and emit no contribution.
   Reopening starts at low brightness. While open, changes in level
   preserve phase. A hidden threshold indicator keeps tracking its
   existing live and preview bands while readings are healthy. Loss of
   the relevant input clears its band history as today. Test gate
   changes separately from reading loss and external activation expiry.

### Demand and permissions

Enabled layers require **all** their renderer and condition inputs even
while hidden. This prevents a false rule from starving its own next
reading. Deduplicate by metric or typed provider, connection and field.
All fields of one connection share its schedule. The decision to draw
never starts a request or a command.

- Audit [API demand](../src/api_sources/live.rs), [command grants](../src/command_sources/studio.rs)
  and [engine setup checks](../src/engine.rs) through the shared dependency
  iterator. A command used only by a condition still needs review and
  explicit session approval. A false condition cannot be used to bypass
  this requirement. Preserve command restart, revocation and pause behavior.
- Saving validates referenced fields with existing store revisions.
  Resume checks permissions for enabled dependencies. Explain that a
  hidden layer can still consume readings. Display both providers when
  one draws and the other gates. Reading a cached result remains passive.
- Deleting a signal lists every affected layer, including disabled rules.
  Renaming changes labels only. A unit or type change must review affected
  comparisons along with stops and bands. Permit keeping compatible
  numeric values after confirmation, editing them, or canceling. Reject
  incompatible rows until repaired or removed. No automatic unit conversion.

## Storage, protocol and preview

**Compatibility.** Introduce setup v9 and `studio-signal-conditions-v1`.
Keep the outer library, state and control protocol versions unchanged.
Require v9 exactly when any layer has a condition, including a disabled
layer. Removing the last group recalculates the minimum version from
the remaining renderers and signals. Older documents omit the new key
and retain their existing version and output. A higher-version copy
elsewhere in the library can still require the newer engine.

Before crossing into v9, pause and save a private, byte-identical
`state.before-signal-conditions.json` through the existing snapshot path.
Apply the same policy to skipped boundaries, inactive copies and retries.
A failed backup blocks the write. Test restoring the matching state
with the stopped v8 engine using the [rollback procedure](setup-format.md#studio-storage-and-rollback).
Leave source stores and approvals outside the setup.

**Capability checks.** Update engine discovery, Tauri operations and
Studio's save and resume controls together. Require v9, the new feature,
the features for the actual renderer kinds and all needed source
capabilities before requesting a pause. A version equality check for
v8 alone would miss a pulse inside v9. Preserve generation, selected
setup, document, library and provider revision checks. Older engines
can leave Studio in local preview with a clear upgrade message.
The companion and MCP should preserve rules in read-only views and
reject unsupported edits that would drop them. Public sharing stays
within its existing version boundary.

**Frame evidence.** Add an optional `show_when` result to each conditioned
entry of `preview.visualizations` and the Tauri preview frame. The following
fragment shows the charging pulse at 22% while charging is off.

```json
{
  "kind": "signal-pulse",
  "signal_id": "charge",
  "health": "ready",
  "value_bp": 2200,
  "active": false,
  "brightness": null,
  "show_when": {
    "result": "fail",
    "rows": [
      {"index": 0, "signal_id": "charging", "health": "ready", "value_milli": 0, "result": "fail"}
    ]
  }
}
```

Keep renderer health and condition health separate. Use ordered row
indices within a frame generation. On unknown inputs send a null value
and the observed health. Distinguish a disabled layer with no evaluation
from a failed group. Expose the existing activation decision separately
for layers gated by external facts. Derive text from typed results and
the matching draft. Bound the serialized response at maximum document
size. Omit source URLs, headers, commands, outputs and credentials.

**Desktop preview.** Keep [renderer identity](../studio/src/signals.ts)
separate from a new list of all layer inputs. Use the latter for source
usage, demand, stale warnings, review and deletion. Keep 16 unique inputs
within the batch limit, prioritizing enabled dependencies over optional
picker reads. Use the same Rust evaluator in [Tauri](../studio/src-tauri/src/preview.rs)
and the live engine. Preserve the health of each observation through
the preview bridge, which currently accepts nullable system values.
Distinguish a missing sample from a simulated zero.

Add one draft-only operation for a batch of typed overrides. Validate the
whole batch before applying it, increment preview generation once, and
discard stale frames. A simulated unavailable reading is an explicit
override. Clearing it returns to Live. Overrides apply to every consumer
of the selected signal ID, never to another ID sharing the provider.
Keep them out of document history, persistence and hardware output.
Use the existing live-only save and resume checks. An idle pulse needs
no animation loop, but live subscriptions and expiry timers must still
deliver changes that reopen its gate.

## Implementation sequence

Each step ends with a reviewable change and passing tests. The storage
grammar covers the complete rule model before the editor exposes it.

| Phase | Deliverable | Exit check |
|---|---|---|
| **11.1** | Pure Rust evaluator and compiled layer eligibility. Use in-memory conditions and recorded battery snapshots. | All reference cases pass, including exact boundaries, unknown results and phase reset. Legacy frames remain identical. |
| **11.2** | Persist the complete v9 rule model, add dependencies and provider authorization, snapshots, feature discovery and control diagnostics. | Round-trip JSON and TOML. Reopen and roll back a mixed library. A command referenced only by a rule cannot run without approval. |
| **11.3** | Tauri draft and frame support, typed single-condition editor and condition-only source review. | Create a charging-only pulse without code. Undo, save a copy, reopen and resume. Preserve multi-row groups read-only until 11.4. |
| **11.4** | All/Any controls, row editing and the Battery status starter. | Build the same three layers manually and from the starter. Both produce identical results. One Undo restores the previous draft. |
| **11.5** | Atomic simulation presets, row diagnostics and explanation of hidden layers. | Switch 10% from charging off to on without an intermediate frame. Missing data is distinct from zero. Return to Live without altering hardware. |
| **11.6** | Packaged macOS and Linux testing, rollback, performance, usability and authorized 80HE trial. | Record results and remaining gaps by platform. Verify the original setup can be reopened unchanged. |

### Phases 11.1 through 11.5 · Implemented

The [Rust evaluator](../src/signal_condition.rs) now compiles groups
directly from [validated layers](../src/setup.rs). The [runtime](../src/layer_runtime.rs)
collects enabled dependencies before [binding slots](../src/meter/readings.rs).
Live snapshots and private preview overrides refresh the cached results.
Inspection reads each verdict without advancing the animation clock.

The engine uses the same dependencies for API authorization, command
grants and live rendering. Control and desktop previews report row health
and raw values separately from renderer health. Studio checks each
renderer and source capability before asking to pause. Existing rules
survive edits and are visible in the inspector and save review.

The [Show when dialog](../studio/src/ShowWhen.tsx) keeps typed comparisons
local until Apply. A single draft edit can add a missing system signal
and attach it to the layer. Rust validates the candidate and supplies
the preview verdict. Save and Resume identify connections used only by
conditions. The [WebView check](../studio/tests/conditions-smoke.js)
exercises charging simulation, validation, Cancel, Always, Undo and a
saved copy. It also checks both Battery status entry points, explicit pulse
replacement, editing All/Any groups and Undo. The package check reopens
the saved three-layer starter and resumes it on a capture SDK.

The [starter implementation](../studio/src-tauri/src/draft/battery_status.rs)
binds the published example to full-range inputs inside a single draft edit.
The [desktop tests](../studio/src-tauri/src/preview/scale_tests.rs) compare
all keys with a manually built setup at the boundaries and with missing
readings. The editor checks whether comparisons can overlap using the
discrete unit steps. Rust supplies the actual preview and live verdicts.

The [battery presets](../studio/src/BatteryPresets.tsx) submit both inputs
through one draft-only simulation batch. The host validates every ID and
value before changing overrides and advances the preview generation once.
An absent ID uses the live reading, a null override simulates unavailable
data and a number is a simulated reading. The [frame loop](../studio/src/draft.ts)
keeps the previous keyboard image during a switch and withholds old
diagnostics until the matching generation arrives. The [inspector](../studio/src/ShowWhen.tsx)
uses Rust’s ordered verdicts and health, including repeated signal IDs.

The [IPC tests](../tests/setup_edits_cli.rs) cover crossed version
boundaries, an inactive upgrade, backup failure, restart, rollback and
unapproved condition-only sources. On macOS, the previous v8 binary
from `3624f9c` reopened the restored state paused with the original
setup after an isolated mixed v8/v9 library upgrade.

Run these checks from the repository root. They use a synthetic keyboard.
The last check reads the host battery through the live adapter and also
works on machines without a battery.

```sh
cargo test --locked --lib signal_condition::tests
cargo test --locked --test signal_conditions
cargo test --locked --test setup_edits_cli -- studio_v9
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --bin underglow signal_condition_live -- --nocapture
```

The [integration tests](../tests/signal_conditions.rs) check all 20,002
valid battery pairs at basis-point precision and render the 18 reference
cases over a recorded wash and CPU meter. They check every matrix cell,
including missing, warming and stale inputs. They also cover shared API
and command caches, activation, threshold history, and pulse continuity
at 30 and 60 fps. Closing a rule clears the pulse even when no frame
is rendered before it reopens.

### Release checks

| Area | Evidence to collect |
|---|---|
| Rule correctness | Sweep 0–10,000 basis points with both charging states. Verify exactly one expected layer or none. Test contradictory rows, 0, stale charging, missing level, battery absent, recovery, pause and wake. |
| Composition | Compare every matrix cell and named preview key. Include a CPU meter, wash and Escape alert. Test partial opacity, overlap, external activation, layer disable, conversion and reorder. |
| Demand | Use a fake clock and counted providers. Three arrow layers share one battery worker. Shared API fields have one poll schedule. No command launches from inspection, simulation or missing approval. |
| Storage | v1–v8 fixtures, v8 → v9, skipped versions, disabled and inactive copies, invalid IDs and values, stale revisions, failed writes, restart and rollback. Check permission bits and byte equality of backups. |
| Desktop | Test creation from blank and existing layers, cancel, undo, mixed units, relink, keyboard-only editing, compact layout, reduced motion, hidden window recovery and older engine refusal before pause. |
| Packages | Run the existing Studio CI matrix with the new tests and fixtures on macOS and Ubuntu. Verify the visible packaged WebView, capture SDK, install, restart, rollback and uninstall in temporary homes. Record separate physical Linux evidence. |
| Performance | Compare a v8 pulse against the three-layer v9 starter and a maximum-size case at 30 and 60 fps. Record frame gaps, CPU, RSS, publication counts and preview latency. Retain the Phase 10 p95 target under 250 ms from host receipt to paint. |
| Physical | With consent use a new copy on the 80HE. Observe genuine charging and non-charging states when available. Check direction, hue, cadence, background, Studio closed, reconnect, sleep/wake and Pause. Preserve the original setup. Never drain a battery to force a test. |
| First use | Ask a tester to add the indicator, predict 15% and 30%, explain why a full plugged-in laptop may show no pulse, change a threshold, simulate it and recover the original setup unassisted. |

Use recorded readings and capture output for rare cases. For a physical
warning-color check on a healthy battery, temporarily move the cutoffs
around its actual reading in a separate test copy. Record that as a
threshold test. Never send simulated values to the keyboard or label them
as real battery conditions.

### Phase 10 follow-up

The Mac 80HE trial confirmed the [continuous battery pulse](../studio/README.md#make-the-arrows-breathe-with-battery-level)
with a pure green override alongside live weather and CPU. Keep the
remaining visible packaged WebView rerun, Linux v8 package checks and
hardware lifecycle tests on the release checklist. The [10.6 report](studio-phase-10-testing.md)
covers the color scale build. Track later results separately.
