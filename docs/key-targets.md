# Named keys and custom groups

## Setup target inspector component

`src/bin/gui/setup_targets.rs` supplies the hardware-free `TargetSelection`
widget for the layer inspector. It is not a new top-level app; mounting it in
the setup editor is JIM-20 integration work. It edits only the selected
`setup::Target` and `SetupDocument.groups`, and returns whether either changed.
Keep its state per stable layer ID (or reset on selection/import). Pass every
other layer target, including disabled layers, to protect shared references;
pass `DeviceInfo::synthetic_80he()` for offline editing. Unsupported device
models/layouts are explicitly rejected without modifying the document.

- Click selects one direct key; Shift/Ctrl/Command-click toggles membership.
  Drag selects intersecting key faces; modifier-drag adds. Empty space does not
  erase selection. Clicking without modifiers explicitly replaces Whole;
  modifying direct keys otherwise preserves zone and custom-group selectors.
- The four physical **Arrow keys** preset, individual function keys, named
  legacy zones, and saved group checkboxes require no TOML. All selectors form
  a union: removing a direct key does not subtract zone/group coverage.
- Use **New group from highlighted target**, name it, edit members on the
  canvas, then **Save group**. Check its group checkbox to assign it to a layer.
  **Edit / rename** uses a draft; Cancel leaves the document unchanged. Blue
  fill shows draft members and gold outlines retain the layer's coverage.
- Renaming repairs references on the selected layer, but is refused if another
  layer uses that group. Deleting any referenced group is refused. Updating
  members intentionally updates the shared group for all users. Duplicate
  names, invalid names/keys, empty groups, and capacity overflow are errors.
- The canvas reuses the runtime layout's matrix coordinates and geometry;
  physical names resolve through the existing canonical key map. Unnamed
  matrix positions are dots, not selectable/invented keys. Whole/legacy zones
  still highlight these positions and count them, matching the compositor.
  Saving such coverage as a named-key group is refused rather than silently
  dropping unnamed cells. Remaps, right Meta, and numpad keys
  have no physical named selector. Hover shows the canonical key/address.
- The legacy `Arrows` zone covers bottom-row columns 13–16. Use **Arrow keys
  (4 physical)** to include ArrowUp.
  Clearing the final selector is visibly invalid, never implicit Whole. The
  enclosing setup editor must validate drafts before persistence/activation.

The component never loads the SDK, starts producers, writes engine state, or
activates physical output. Headless egui input tests exercise clicks,
multi-selection, drag, and dirty reporting; compositor tests compare selected
coverage to rendered pixels. No hardware verification is implied.

Automation scenes can target the whole keyboard, legacy zones, individual
physical keys, or reusable groups. Matrix (or the selected background) keeps
advancing underneath; an overlay only replaces its selected keys.

## Configuration

```toml
[automation.groups]
WASD = ["W", "A", "S", "D"]
agent-strip = ["F1", "F2", "F3", "F4"]

[automation.scenes.agent-a]
keys = ["F1"]
color = [0, 80, 255]

[automation.scenes.focus]
groups = ["WASD"]
kind = "pulse"
color = [255, 160, 0]

[automation.scenes.combined]
zones = ["arrows"]
keys = ["Escape"]
groups = ["agent-strip"]
color = [0, 255, 64]
```

- `zones`, `keys`, and `groups` form a **union**, not an intersection.
- All three absent/empty means whole keyboard, preserving existing profiles.
  `keys = ["F1"]` with no zones selects only F1, never the whole keyboard.
- Duplicate/overlapping selections light each coordinate once. Usual per-key
  priority applies; the first declared rule wins equal-priority conflicts.
- Group definitions are flat key lists, not nested group references. Group names
  are case-sensitive tokens (letters, numbers, `-_.:/`), up to 128 bytes.
- Key names are ASCII case-insensitive (`F1` and `f1` match). Ranges and shortcuts
  such as `F1-F4`, `WASD`, and `Ctrl+C` are not key names; enumerate a group.
- At most 64 groups, 128 entries per group, 128 direct keys per scene, and
  64 group references per scene. Empty groups, unknown keys, and missing group
  references are configuration errors, even when no rule currently matches.

See [the complete Matrix example](../examples/automation-key-groups.toml).

## One key per session

Use a rule's existing explicit `instance` selector, rather than automatically
allocating keys based on session arrival order:

```toml
[[automation.rules]]
id = "build-session-a"
source = "build"
instance = "sessionA"
mode = "while-state"
state = "working"
scene = "agent-a"

[[automation.rules]]
id = "build-session-b"
source = "build"
instance = "sessionB"
mode = "while-state"
state = "working"
scene = "agent-b"

[automation.scenes.agent-b]
keys = ["F2"]
color = [255, 0, 120]
```

This matches the **exact identity published by the connector**. It does not
rename a producer session or discover which terminal has focus. Use actual connector
instance IDs in your rules, or a producer configured to publish stable IDs.
An expired/removed instance releases its key back to the current background.
Omitting `instance` aggregates all instances of the selected source as before.

Test F1 without hardware or a running engine:

```sh
cargo run -- diagnostics preview --config examples/automation-key-groups.toml \
  --source build --instance sessionA --state working
```

## Supported physical map

Named selectors currently require **80HE ANSI, 6 rows × 17 columns**. ISO, JIS,
split/unknown layouts, different dimensions, and other keyboard models are
rejected by live device validation, even for currently inactive named scenes.
Whole-keyboard/zone-only profiles retain their existing behavior.

Supported names:

- `A`–`Z`, `0`–`9`, `F1`–`F12` (enumerated individually in config).
- `Escape`, `Mode`, `PrintScreen`, `Pause`.
- `Grave`, `Minus`, `Equal`, `Backspace`, `Tab`, `BracketLeft`,
  `BracketRight`, `Backslash`, `CapsLock`, `Semicolon`, `Quote`, `Enter`,
  `ShiftLeft`, `ShiftRight`, `Comma`, `Period`, `Slash`, `Space`.
- `Insert`, `Home`, `PageUp`, `Delete`, `End`, `PageDown`.
- `ArrowUp`, `ArrowLeft`, `ArrowDown`, `ArrowRight`.
- `ControlLeft`, `MetaLeft`, `AltLeft`, `AltRight`, `ControlRight`, `Fn`.

These names identify physical ANSI positions independently of OS layout and
Wootility remaps. `Mode` uses row 0, column 14 and `Fn` uses row 5, column 12.
Typing positions share the reactive input map. On the 80HE ANSI, Escape is row
0, column 0 and F1 through F12 occupy
columns 1 through 12. The visual gaps between groups take no RGB cells.
Saved setups use key names, so they pick up this mapping automatically.

In Studio, click the indicator bar to expand the ten LED buttons. Click or
drag to replace the target. Shift-click or Shift-drag to add or remove LEDs
while keeping existing keyboard keys. **Target keys → Light bar** selects the
whole strip. Both **All keys** and **Entire keyboard** exclude the strip.

Use `LightBar1` through `LightBar10` individually or `LightBar` for all ten.
The latter expands to ten positions for meters and sweeps. Signal layers
require distinct targets, so use either the shortcut or numbered LEDs.
Live output requires the [pinned SDK](hardware.md). While active, unlit
positions show the lower layers or black. The engine restores the onboard
profile when the last bar layer stops driving it or lighting is paused.

For library callers, validate `AutomationConfig`, call `validate_layout` before
rendering to a device, and use `scene_mask` to resolve groups. Standalone
`Scene::mask()` supports direct keys/zones only and fails closed to an empty
mask for unresolved groups or invalid keys. `AutomationRuntime` caches fully
resolved masks for both rendering and diagnostics.
