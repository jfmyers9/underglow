# Underglow Studio Phase 12 · Reusable grouped visualizations

**Design and implementation plan** · Baseline `6bb717f` · macOS and Linux · Wooting 80HE ANSI

A user should be able to change **Critical below** from 15% to 20% once,
move the whole indicator from the arrows to the light bar and reuse it in
another setup. At the start of Phase 12 this took two condition edits and three target edits.
Missing one can leave a gap, overlapping warnings or a stray pulse on the arrows.

Start with the [existing Battery status starter](../examples/battery-context.json).
The Mac trial confirmed that the arrows showed the underlying teal wash
while the battery was full and charging was off. The CPU meter kept moving
on F1–F12. The saved v9 setup is the compatibility case for this work.

- [Grouped v10 document](phase-12/battery-status.v10.json) adds a group to the exact v9 starter.
- [Edit and expected results](phase-12/battery-edits.json) exercise 20% and 35% cutoffs on the light bar.
- [Implementation sequence](#implementation-sequence) lists six independently testable steps.

**Implemented through 12.5.** The Rust engine reads v1–v10. Studio now
[groups adjacent layers](../studio/README.md#group-layers-and-change-their-target)
and edits a shared target. [Link thresholds](../studio/README.md#link-a-battery-cutoff)
shares one value across numeric Show when comparisons. See the [storage contract](setup-format.md#layer-groups-in-v10),
[block operations](../src/layer_groups/edit.rs) and
[desktop test](../studio/tests/groups-smoke.js). The Battery status starter
creates a v10 group. [Upgrade an existing trio](../studio/README.md#upgrade-an-existing-battery-status-setup)
after reviewing its current values.
[Shared edits](../src/layer_groups/thresholds.rs) resolve each reference again
on Apply. Battery status groups can edit both cutoffs in one action and
preview the applied boundaries. [My visualizations](../studio/README.md#reuse-a-visualization-in-another-setup)
saves independent copies through the [engine catalog](../src/visualization_store.rs).
The [shared model](../src/visualizations.rs) rewrites references and validates
the complete destination before the editor commits an insertion.

## First use

Open **Temperature wash + CPU + Battery status**. Select the three adjacent
battery layers and choose **Group → Battery status**. Studio checks the actual
signals, rules and renderers. Show a preview of the recognized boundaries,
target and colors before applying. Leave the original untouched until Save.
For a new setup, **Add layer → Battery status** creates this group directly.

```text
Layers                           Battery status
▾ Battery status       3 layers  Live · 100% · Charging off
    Charging pulse               Showing Temperature wash on the arrows
    Critical battery
    Low battery                   Target           [ Arrow keys       ▾ ]
  CPU on F1–F12                  Critical below   [ 15.00 ] %
  Outdoor temperature             Warning below    [ 30.00 ] %

                                 Charging         Green pulse   1.5–6 s
                                 Critical         Red
                                 Low              Amber
                                 Normal           Show layers below

                                 [ Try a state ]  [ Edit individual layers ]
                                 [ Save as visualization ]
```

1. Enter **20%** critical and **35%** warning. The inspector previews
   “Below 20% red · 20% to under 35% amber · 35% and above show through.”
   Apply both values together. A single Undo restores all three comparisons.
2. Choose **Light bar**. Preview the old and new coverage, including other
   layers on those outputs. One Apply changes all three targets. At 22%
   off charge, the bar is amber and the arrows show the wash.
3. Choose **Try a state**. At 20% off charge the bar is amber. Turn charging
   on at the same level and it pulses green every 2.4 seconds. Choose
   **Return all to Live**. Simulations never change the physical output.
4. **Save as visualization** creates a local preset named “Travel battery”.
   Open a different setup, choose **Add layer → My visualizations** and
   insert it with a choice of signals and target. Editing either copy leaves
   the other copy and preset unchanged.
5. **Save setup → Save as a new copy** persists the composition, paused.
   Review dependencies and choose **Resume lighting** for live output.

A **group** is part of one setup. A **preset** is a saved copy for insertion.
A **setup** is still the only thing a user can select for hardware output.
Phase 12 excludes nesting, cross-setup live links, expressions, new renderers,
marketplace sharing and cloud sync.

## Document and runtime contract

Keep [`SetupDocument.layers`](../src/setup.rs) as the sole ordered render
stack. The engine already understands every layer needed here. Introduce
optional `layer_groups` on the strict JSON and TOML wire types. The existing
`groups` map names key selections. The existing `show_when` group combines
conditions on one layer. Neither changes meaning.

```json
{
  "layer_groups": [{
    "id": "battery-status",
    "name": "Battery status",
    "kind": "battery-status",
    "members": {
      "low": "battery-low",
      "critical": "battery-critical",
      "charging": "battery-charging"
    }
  }]
}
```

Use a tagged Rust enum with strict fields for each kind. A battery group
identifies members by role. A custom group lists layer IDs in stack order
and can name shared condition values. Omit `parameters` when no values
are linked. For example, these two comparisons share one cutoff on an
existing signal.

```json
{
  "id": "disk-warnings",
  "name": "Disk warnings",
  "kind": "custom",
  "members": ["disk-warning", "disk-critical"],
  "parameters": [{
    "id": "critical",
    "name": "Critical at",
    "signal_id": "disk",
    "comparisons": [
      {"layer_id": "disk-warning", "op": "lt"},
      {"layer_id": "disk-critical", "op": "gte"}
    ]
  }]
}
```

### Invariants

- A group contains 2–64 distinct adjacent signal layers. Each layer belongs
  to at most one group. The 64-layer cap permits at most 32 groups. Members
  refer only to layer IDs. Reject unknown IDs, duplicate membership, partial
  overlaps, noncontiguous selections and references to groups. Validate
  disabled members too. Refuse a noncontiguous selection without moving it.
- IDs use the existing bounded token rules. Group IDs are unique within
  the setup, parameter IDs within the group. Names use setup label rules.
  Use typed selection IDs so a group and a layer with the same token cannot
  collide. No behavior depends on names, prefixes or translated labels.
- In storage, layers run bottom to top. Custom membership must match that
  order. Battery roles must occupy low, critical, charging in that order.
  Serialize groups in first-member order. The Studio view reverses the
  stack once. A group header occupies its children's place in that view.
- Accept the four signal renderers supported by Studio. Preserve unrelated
  read-only layers. Only offer built-in controls for shapes they can express.
  Use ordinary setup validation for targets, renderer values and source
  references. Retain 16 signals, eight conditions per layer, 256 KiB per
  document, 64 setups, 768 KiB per library and 1 MiB per control frame.
- Omit empty metadata. Reject explicit nulls, empty `layer_groups`, unknown
  fields or kinds, and invalid controls. A document with any group requires
  exactly v10. Undoing or removing the last group recomputes the minimum
  schema from the surviving layers and signals. Ungrouping the example yields
  the original v9 content, apart from ordinary save revision changes.

The group stores no duplicate targets, thresholds, colors, enabled flags or
runtime state. Read these from the children. Validate group invariants after
all layer edits, CLI patches, imports and full replacements. Reject invalid
documents instead of silently dropping metadata or repairing rules.

[CompiledSetup](../src/layer_runtime.rs) still compiles the ordinary layers.
Use the same demand calculation, condition evaluator, pulse clock, threshold
history, alpha blending and light bar output. A group introduces no new
activation gate, worker, permission or frame loop. With identical readings
and time, grouped and ungrouped layers must produce identical RGB, light
bar, per-layer diagnostics and provider requirements. Expanding, renaming
and selecting a group must leave animation and sampling undisturbed.

## Shared edits

### Battery status contract

Resolve properties by member ID and typed signal binding. Accept an existing
trio only when it satisfies all of the following checks. Names and generated
IDs can differ from the fixture.

| Role | Renderer driven by the same battery level | Show when, matching All |
|---|---|---|
| Low | Constant two-stop color scale, default amber | Charging off, level ≥ C, level < W |
| Critical | Constant two-stop color scale, default red | Charging off, level < C |
| Charging | Signal pulse, default green | Charging on |

Use one full-range `battery.level` and one full-range `battery.charging`
signal. Require identical targets, always-on external activation, normal
blend, full opacity and brightness, and no extra conditions. The two scale
stops span 0–100% and have equal RGB within their layer. Preserve customized
colors, valid pulse settings, names and enabled flags. Match rows by meaning
and keep their order for diagnostics. A disabled child remains disabled
and the inspector identifies it. Only an all-enabled trio promises the
complete status behavior.

- **Critical below** reads C from critical `lt` and low `gte`. They must
  agree. **Warning below** reads W from low `lt`. Use integer
  `value_milli` in 10-unit steps (0.01%). Require
  `0 < C < W <= 100000`. Defaults are 15000 and 30000. Validate the final
  pair before replacing any rows. Never round an invalid entry.
- Charging wins at every known level. Missing, stale or warming level or
  charging leaves the underlying color visible. A passing charging rule
  with a missing level still cannot draw a pulse. A plugged-in Mac can
  report charging off at full capacity. Never infer charging from power
  source or level.
- Reuse the [pulse editor](../studio/src/PulseEditor.tsx) for period and
  intensity. A color change to a warning writes both scale endpoints.
  A shared target edit writes the complete target on each member. No
  black fallback layer is added. A whole-keyboard wash excludes the
  separate `LightBar` output, which can therefore be dark at normal levels.
- Keep the [paired presets](../studio/src/BatteryPresets.tsx) bound to the
  group's actual signal IDs. Generate boundary examples at C and W and
  one basis point below each. Keep charging, off and missing controls.
  Use the applied boundaries for labels and predictions, including 0.01%
  critical and 100% warning. Preserve preview overrides on other signals.

| Live or simulated pair | Original 15 / 30 on arrows | Edited 20 / 35 on light bar |
|---|---|---|
| 15%, off | Amber | Red |
| 19.99%, off | Amber | Red |
| 20%, off | Amber | Amber |
| 30%, off | Wash | Amber |
| 35%, off | Wash | Underlying bar |
| 20%, charging | Green, 2.4 s | Green, 2.4 s |
| Missing level or charging | Wash | Underlying bar |

Only the named target changes. F1–F12 keep the CPU meter in both setups.

### Custom groups and individual edits

Choose adjacent editable layers, then **Group**. A custom group can hold
different targets. Display **Mixed** until the user deliberately replaces
all targets. Preserve the entered key order for meters. Disable **Entire
keyboard** if any member requires ordered keys. Never silently retarget
a child or add the light bar to a whole-keyboard selection.

For custom parameters, **Link thresholds** lists numeric Show when rows
on members of the selected group only.
Choose at least two comparisons on the same signal, give the control a
name and confirm the common value. A reference resolves by layer ID,
signal ID and operator. Require exactly one match per reference. Reject
ambiguous repeated operators, boolean rows, unequal stored values and
rows already linked elsewhere. If the original values differ, show both
and require an explicit replacement value before linking. Limit to eight
parameters per group, each with two to 64 distinct references. Reuse v9
numeric validation and units. Reordering rows cannot redirect a link.
Unlinking preserves all current literal values.

**Edit individual layers** expands the group. Keep unlinked edits available.
Route a linked field to its shared control. For structural edits that break
a battery role, offer **Convert to custom group** or Cancel. Conversion
keeps the current children and drops the battery controls. For incompatible
custom edits, offer to unlink the affected parameter. Show what will change
and apply the conversion or unlink and requested edit as one action.
**Ungroup** removes only organization and links. **Delete group** previews
the members it will remove and leaves the signals alone.

## Editing and preview architecture

Extend [the Rust draft](../studio/src-tauri/src/draft.rs) and its
[TypeScript view](../studio/src/draft.ts). Keep validation and ID allocation
in Rust. Implement pure group operations in the shared crate so Tauri,
the engine and tests accept the same documents.

| Operation | Behavior |
|---|---|
| Group, rename, ungroup | Change metadata only. Keep IDs, order, pixels and signal definitions. |
| Move up or down | Swap the full contiguous block with the adjacent group or single layer. Never insert inside another group. Within a custom group, reorder members and the corresponding layer slice together. |
| Duplicate | Allocate new group and member IDs, rewrite links, reuse existing bindings, insert immediately above the original. Show overlap before Apply. |
| Enable all or disable all | Show On, Off or Mixed from member flags. An explicit bulk action sets every child. Undo restores the exact previous flags. Collapsing never disables a layer. |
| Edit target, thresholds or styles | Validate every affected member on a candidate. Commit once. Retain unrelated settings and selection. |
| Remove member | For a custom group, reconcile links explicitly. Dissolve a one-member remainder without deleting its surviving layer. Require conversion before removing a battery role. |
| Insert a preset | Resolve all inputs and allocate IDs first. Add one independent block at the top and select its header. |

Use a discriminated selection, `{kind: "group" | "layer", id}`. Keep
expanded IDs in editor state only. Collapse moves focus from a child to
the header. Undo restores a valid selection or the nearest surviving row.
Provide keyboard actions for selection, reorder, expand and collapse,
labeled buttons, `aria-expanded`, and text alongside every color. Retain
the compact layout and reduced-motion/Steady preview behavior.

All group changes use the existing generation-checked edit path. For
example, the [edit fixture](phase-12/battery-edits.json) carries this payload
inside the current draft request.

```json
{
  "kind": "edit-battery-status",
  "id": "battery-status",
  "critical_milli": 20000,
  "warning_milli": 35000,
  "target": {"kind": "selection", "keys": ["LightBar"]}
}
```

1. Capture the draft generation when review opens. Resolve member IDs
   again on Apply. Reject a stale generation with a fresh review.
2. Clone once, apply the typed patch, recompute minimum version, validate
   and compile the complete candidate. Show an actionable error tied to
   the member or control. Invalid input or Cancel leaves draft, history,
   selection, overrides and the last good preview intact.
3. Publish the accepted document and preview together. Advance generation
   once and append one undo entry to the existing 40-entry history. Keep
   undo coalescing tokens separate from persisted group IDs. Never send a
   series of independent child edits. Ignore frames for older generations.
4. Derive the header summary from the same generation's member readings,
   enabled flags and [visibility explanations](../studio/src/conditions.ts).
   Distinguish disabled, missing inputs, rule mismatch, active and covered.
   For multiple winners show a count. Identify the underlying layer only
   when coverage is known. Keep row-level evidence available. No second
   condition evaluator in React or additional group telemetry stream.

## Reuse across setups

### Local preset catalog

Use a separate engine-owned `visualizations.json` beside the setup library.
Store an envelope with `schema_version: 1`, a monotonically increasing
`revision` and `items`. Each item has an immutable ID, name, one group,
its ordered layers and typed input slots. Use local slot IDs anywhere a
signal is referenced, including conditions and linked parameters. Keep
group and member IDs local to the item. Save defaults for colors, ranges,
targets, cutoffs, enabled flags and pulse settings. Initial limits are
64 items, 256 KiB per item and 768 KiB overall, checked before writing.

A preset includes all and only the signals used by its renderers and
conditions, including disabled children. Build it from the accepted draft, never from simulation
overrides or partially typed fields. A system slot records the metric and
bounds. A field slot records provider kind, unit and numeric bounds, with
a user-facing label. Omit connection IDs, remote field IDs, endpoints,
commands, tokens, grants, live values, samples and external activation
definitions. Require `activation.kind = "always"` for preset capture
and explain which child prevents reuse.

Use an optional `studio-visualization-presets-v1` capability. Add bounded
control requests for list, get, create, rename and delete. List returns
summaries. Fetch a single item for review. Check engine generation and
catalog revision for mutations and recheck the reviewed item before
insertion. Require explicit confirmation before deleting a preset. Save
a new preset instead of overwriting a same-name entry. On a lost reply,
read back the item by ID and compare content before retrying.

Serialize writes under the engine's store lock with owner-only permissions,
a temporary file, sync and atomic rename. Refuse unsafe paths. Missing
catalog means empty. A corrupt or newer catalog disables preset operations
with a recovery message and remains intact. It must never block opening
a valid setup. Catalog edits change neither setup selection nor lighting
and do not pause the engine. They have separate persistence from draft
Undo. Deleting a preset cannot invalidate an inserted copy.

### Insertion and permissions

Extend the [Battery status insertion logic](../studio/src-tauri/src/draft/battery_status.rs)
to share the same resolver with built-in and saved visualizations.

1. Review each slot. Reuse an exact system metric and range match. Ask
   when several match. Create a fresh system definition if none matches.
   For API or command slots require an explicit compatible destination
   signal with the same provider kind, unit and bounds. If absent, guide
   the user to Sources and retry. Never infer a field from name alone.
2. Map each slot once. Reuse its destination ID for every renderer, rule
   and parameter. Allocate fresh noncolliding layer and group IDs. Rewrite
   member and comparison references. Preserve shared signal definitions
   and never change an existing range to force a match.
3. Show the layer and signal counts after insertion, target overlaps and
   external dependencies. For the built-in starter retain **Replace this
   pulse** only for an explicitly chosen eligible ungrouped arrow pulse.
   Leave every other layer intact. Fail as a unit on any unresolved
   binding, incompatible target, stale choice or size limit.
4. Browsing, reviewing or saving presets never initiates external work.
   After Apply, use existing approved preview demand. Enabled members
   include all condition-only dependencies even while hidden. Disabled
   members retain references without adding demand. Deduplicate shared
   provider requests. Never restore command approvals or enable polling
   from a template. Keep explicit setup Save and Resume separate.

## Storage, compatibility and recovery

- Add `LAYER_GROUPS_SCHEMA_VERSION = 10` and
  `studio-layer-groups-v1`. Keep outer state, setup library and control
  protocol versions unchanged. Require v10 and the group feature for
  grouped content, plus each actual renderer, condition and provider
  capability. An engine without the catalog can still run a grouped setup.
- Extend [operations](../studio/src-tauri/src/operations.rs) and the engine
  checks before requesting Pause. On mismatch keep the local preview,
  show the upgrade requirement and leave live output alone. Preserve
  generation, selected ID, document, library and source revision checks.
  Review a concurrent edit again. Keep existing lost-ack readback behavior.
- Opening v1–v9 never synthesizes a group or writes a migration. Offer
  **Group as Battery status** only on a verified, user-selected trio.
  If a cutoff disagrees, explain both values and let the user fix the
  rules first or choose a custom group. Never replace a customized
  trio with the factory starter during recognition.
- Extend the [existing snapshot loop](../src/engine.rs) with
  `state.before-layer-groups.json`. The first v10 save requires paused
  state and an owner-only byte-identical snapshot of the previous state.
  Include inactive documents when computing the highest required version.
  Test skipped boundaries, retries, unsafe files and failed writes.
  A failed snapshot blocks the save. Keep prior backups intact.
- To roll back, stop both apps and the engine, preserve the full runtime
  and restore the matching pre-v10 state before launching v9. Follow
  [the existing procedure](setup-format.md#studio-storage-and-rollback).
  A rollback loses later setup edits unless recovered from the preserved
  runtime. The separate catalog stays untouched.
- Update CLI, companion and MCP readers to preserve metadata. Refuse
  operations that cannot round-trip it safely. Keep grouped edits read-only
  in unsupported clients and preserve the v1 public sharing boundary.

## Implementation sequence

Each step builds on the preceding step. Land the metadata and invariants
before Studio can emit a v10 save. Keep the v9 starter available as the
compatibility fixture throughout.

| Step | Work and main code locations | Exit check |
|---|---|---|
| **12.1 · Rust model and persistence** | Extend [setup](../src/setup.rs), [edits](../src/setup_edits.rs), [library](../src/setup_library.rs), [control](../src/control.rs) and [engine](../src/engine.rs). Add strict group types, validation, version discovery and snapshots. | JSON and TOML round-trip the fixture. Ungroup returns v9. Grouped and flat outputs match. A v9 engine reopens the backup. |
| **12.2 · Group editor** | Extend [draft](../studio/src-tauri/src/draft.rs), [operations](../studio/src-tauri/src/operations.rs), [Editor](../studio/src/Editor.tsx), [Inspector](../studio/src/Inspector.tsx) and [Keyboard](../studio/src/Keyboard.tsx). Add custom groups, selection, collapse, move, duplicate, enable, target, delete and ungroup. | Select three existing layers, move and retarget them together, undo, save and reopen. A v9-only engine refuses the save before Pause. |
| **12.3 · Linked controls** | Implement typed parameter resolution, link review and atomic changes in Rust. Add numeric controls and individual-edit conflict handling to [Show when](../studio/src/ShowWhen.tsx). | One value updates two rules. A duplicate operator, stale generation or invalid bound cannot partially change the draft. Undo restores both. |
| **12.4 · Battery status** | Extend [starter insertion](../studio/src-tauri/src/draft/battery_status.rs), [starter review](../studio/src/BatteryStatus.tsx) and [paired presets](../studio/src/BatteryPresets.tsx). Add role recognition, shared controls and diagnostics. | Convert the existing v9 trio and add a fresh starter. Both pass the default and edited boundary suites, including light bar and mixed wash + CPU. |
| **12.5 · My visualizations** | Add catalog storage and commands, slot binding, capture, review and insertion from [Sources](../studio/src/Sources.tsx). | Insert a saved preset twice in another setup with ID collisions. Changing or deleting the preset leaves both instances independent. No provider work during review. |
| **12.6 · Real-world testing** | Extend [package smoke tests](../packaging/smoke_studio.py), [benchmarks](../scripts/studio_benchmark.py), [CI](../.github/workflows/studio.yml) and the [test guide](studio-testing.md). | Record macOS and Ubuntu results, a first-use trial, v9 rollback and separately authorized 80HE observations. Identify remaining hardware gaps. |

### First change to land in 12.1

Start with a test in `tests/layer_groups.rs` that loads both Battery status
documents, validates them and compares their compiled output. Add a
`layer_groups` module for group types, role checks, parameter reference
resolution and membership validation. Update both directions of
`SetupWire` conversion, all Rust document constructors, supported versions
and the minimum-version calculation. Check empty defaults on legacy
documents and JSON/TOML round trips. Prove an invalid group on a disabled
layer fails before a document can replace the active setup.

Then add persistence, snapshot and protocol tests, including inactive
library entries and older clients. Advertise the capability only after
the engine can validate both kinds and save and restore them safely.
The flat v9 example remains the compatibility fixture for the grouped starter.

## Verification plan

**Rust and storage.** Extend [signal conditions](../tests/signal_conditions.rs)
and [CLI tests](../tests/setup_edits_cli.rs). Compare v9 and v10 at a fixed
clock across [18 default cases](phase-11/battery-cases.json), the 14 edited
cases and every basis point with both charging flags. Repeat missing inputs
as warming, stale and unavailable. Assert all 378 RGB bytes, separate light
bar, pulse period and phase, layer activation, disabled behavior and provider
demand. Include unrelated layers above and below, partial opacity, reorder,
signal relink, multiple groups and an unreachable or malformed member.

**Editor and catalog.** Exercise keyboard-only controls and compact views.
Check one Undo per action, Cancel, discard, stale frames, double insertion,
same-name signals, a full library, command approval expiry, condition-only
fields, catalog corruption and disk write failure. Use counted fake providers
to prove inspection has no side effects. Retest launch against a v9 engine
with active output and verify there is no pause request.

**Performance and hardware.** Compare a flat and grouped starter and a
64-layer stack with 32 custom groups and 512 condition rows at 30 and
60 fps using the [Phase 11 baseline](studio-phase-11-testing.md). Record
CPU, RSS, provider counts, missed slots, p95 and maximum frame gaps.
Measure from an edit through the first painted correct keys and diagnostics.
Target p95 below 250 ms. Report timing separately from incorrect frames.

On an authorized 80HE use a new copy. Verify idle arrows above the wash,
real charging when available, F1–F12, light bar isolation, reconnect,
sleep/wake and Pause. Keep simulations in preview and never drain a
battery to force a warning. Record Linux hardware separately from a VM.
Have a new tester change the red boundary, predict exactly 20%, move the
indicator, save it as a preset and reuse it without editing individual rules.

**12.1 verification.** Removing the metadata and restoring version 9
matches the starter exactly. The Rust tests compare grouped and flat
activation across 20,002 battery input pairs and compare frames over
weather and CPU, including missing inputs. The edited fixture exercises
the separate light bar. The [IPC tests](../tests/setup_edits_cli.rs) cover
active and inactive upgrades, provider review, failed backups and restart.
A disposable paused library also passed v9 → v10 → v9 → v10 on macOS
using the previous packaged engine from `6bb717f` for the v9 reads.
No physical output was required.
