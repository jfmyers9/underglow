# Underglow Studio

Studio is a Tauri desktop editor for the Underglow engine. **Editor** works
on a private draft. **Engine** shows the selected setup and actual keyboard
output state. The engine owns the library, system readings, API polling and the keyboard.

Choose **Sources → + Add command** to configure disk usage or a custom
program. [Review, test and approve a command](../docs/command-sources.md)
before choosing **Start live preview**. Add a meter for disk usage on F1–F12,
then save the setup and **Resume lighting**. Closing Studio leaves the engine
running. A command setup reopens paused after engine restart.

## Run from the repository root

Use stable Rust, Node.js 22.12+ with npm, Python 3 for the demo and the
[Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/).
The host embeds the local React build. It needs no dev server or Tauri CLI.

```sh
npm --prefix studio ci
make studio
```

Studio connects to the local engine. If offline, choose **Start engine** to
launch it paused. This leaves login settings alone. A supervised development
session uses its own launcher. Use matching builds of Studio and the engine.
An older running engine may need to be stopped and restarted with the new
binary. If the engine displays a legacy-only profile, use the companion
app's setup adoption flow before saving in Studio.

For a hardware-disabled trial, run `make studio-demo`. It stores changes in
a temporary library that is deleted when the demo closes.

## Connect weather or another public API

Choose **Sources → + Add web API**. Try the Berlin weather preset or paste
a public HTTPS URL into **Custom API**. Review the destination, send one
request, then search the response and select numeric fields to save.
The [connection guide](../docs/api-sources.md) covers permissions and limits.
Saving a source leaves updates off and keeps your draft intact.

Choose **Enable live updates** and confirm the host and cadence to get
live readings. Choose **Use field** beside temperature, set its name, unit
and range, then **Add meter** to preview it on F1–F12. Repeat with humidity
and precipitation. All three fields share one scheduled request. Select
**Simulate** to test a different value without changing the other meters.
For all three meters at once, choose **New setup → Weather dashboard**,
test the source, save all three fields and choose **Create weather dashboard**.
Save the setup, enable updates and return any examples to Live. Review the
connections under **Resume lighting**. The engine keeps requesting updates
after Studio closes. [Repair a binding](../docs/api-sources.md#repair-a-connection)
when an endpoint or field changes.

In `make studio-demo`, use **Weather** or **Sensor example** to exercise
the builder offline. The demo deletes its saved sources on exit.

## Try the system dashboard

Choose **New setup → System dashboard**. The starter shows live readings
and creates a fresh, unsaved copy of the [dashboard](../examples/system-dashboard.json).
CPU fills F1–F12, physical RAM fills the number row and battery level fills
the arrows in the order ↑, ←, ↓, →. Select the battery layer to see the
exact percentage and charging state. The first arrow lights at 25%.

Choose **Sources → Charging**, select one indicator key and choose
**Add meter** to light that key while charging. A full or paused battery on
AC power can report **Off**. If the system has no battery, the affected
meters stay idle. You can still simulate them, save the setup and use CPU
and RAM live. Choose **Return all to Live** before resuming lighting.

## Light the whole keyboard with weather

Choose **New setup → Temperature wash**. Select a saved Open-Meteo
connection and **Create draft**. Studio shows the coordinates, unit,
refresh interval and approval state. A connection used by the active
setup is preselected when there is a single match.

- **Try example** previews the Berlin recording at 4.8 °C without a request.
  Choose **Link weather to save** to keep your edits and bind a saved field.
- **Set up weather** opens the existing connection builder with temperature
  preselected after testing. Save the field, review **Enable live updates**,
  then choose **Create temperature wash**. A temperature-only source works.
- Try the five stops or enter a temperature under **Simulate**. Choose
  **Return all to Live**, review **Save setup**, then **Resume lighting**.
  The engine keeps polling when Studio closes. While waiting for an
  observation, the editor and engine show the next attempt when known.

The wash needs a matching v6 engine. To return to Weather dashboard,
pause lighting, open that setup from **Library**, select it and resume.
The two setups can share a single weather connection and schedule.

## Program the 80HE light bar

Choose **New setup → Light bar dashboard** to try the
[starter](../examples/light-bar-dashboard.json). CPU usage fills LEDs 1–4,
RAM fills 5–8, LED 9 lights green while charging and LED 10 turns red at
85% CPU. The CPU meter and alert share a signal. Simulate 85% on either
layer to try both. Change the alert threshold or relink its signal in the
inspector. The starter leaves the keyboard keys dark.

- Select a layer, then click the narrow bar above the arrow keys. The
  expanded picker shows the final preview color for each LED. Click one
  or drag a range to replace the target. Hold Shift to add or remove LEDs
  without losing other targets. The same picker works in **Edit shared target**.
- Choose **Light bar** or **Select all 10** to use the full strip. An existing
  `LightBar` target still covers the entire bar. A meter now fills ten steps.
  **All keys** and **Entire keyboard** stay separate.
- Choose **＋ Solid light bar color** to add a fixed color above existing
  layers. It starts on the currently selected LEDs or the whole bar. Pick
  LEDs and set a color or hex value in the inspector. Repeat for more colors.
  In a blank setup, click the bar and select LEDs to create the first color.
- Save the setup and resume with the [light-bar SDK](../docs/hardware.md).
  Uncovered LEDs are black while Studio drives the bar. Pause to restore
  the onboard profile.

## Create a color scale

A color scale changes the color of every targeted key together. A gradient
meter changes how many keys fill. You can use both with the same reading.

1. Choose **New setup → Blank setup**, then **Add layer → CPU usage**.
   Select **Color scale**, leave **Entire keyboard** selected and choose
   **Add color scale**. You can also start with an existing signal under
   **Your signals**, or choose **Use field** on a saved API or command.
2. In **Color stops**, choose **Add stop**. Studio splits the widest gap
   and samples its midpoint color. For a 0–100% CPU signal the first new
   stop is at 50%. Set its hex field to `#123456` and press Enter. Select
   **▷** on that row to simulate 50%. At full brightness every key should
   read RGB 18, 52, 86 on hover or focus. Choose **Live** to end simulation.
3. Edit a value directly or drag a handle on the ramp. The arrow keys move
   a focused handle. Hold Alt or Option to move by 0.001. Press Escape to
   cancel a drag or incomplete entry. Use two to eight increasing values.
   Repeated colors are allowed. **Reverse** swaps colors and preserves
   values. Color stops are independent of the meter’s minimum and maximum.
4. Choose **Edit named keys** to restrict coverage and use the keyboard
   presets or drag across keys. Choose **Entire keyboard** to restore the
   full matrix. For a saved Open-Meteo temperature field, the picker also
   offers a five-stop temperature palette in the field’s original unit.
5. To overlay a meter, choose **Add layer**, pick the same CPU signal
   under **Your signals**, then **Add meter** on F1–F12. At 50%, F1–F6
   show the meter while the rest of the keyboard keeps the background.
   If a scale covers the meter, select the scale and choose **Move to bottom**.
6. Choose **Save setup** to review enabled layers, linked signals and keys.
   A setup with any color scale needs a v6-compatible engine. Simulations
   stay private. Return to Live before resuming physical lighting.

## Add a disk alert on Escape

1. Open your Temperature wash and CPU setup. Choose **Add layer** and
   select your saved disk command in **Sources**. Choose **Use field** next
   to **Space used** and keep the 0–100% range. If the setup already has
   this signal, select it directly to share the same reading with its meter.
2. Choose **Threshold indicator → Escape → Add indicator**. The indicator
   starts at the top of the stack. Escape keeps the weather color below
   80%, turns amber at 80% and red at 90%. The CPU meter stays on F1–F12.
3. Select ▷ beside a threshold to simulate its exact value, then
   **Simulate idle** to check the background. Change any value, swatch or
   hex code and add or remove thresholds. Choose **Solid color** to replace
   the background below the first threshold. If the reading expires, the
   indicator disappears even with a solid idle color.
4. Optionally set **Exit margin** to 2. Try 90%, 89%, then 87%. Red persists
   at 89% and clears below 88%. A rising reading still turns red at 90%.
5. Choose **Return all to Live**. Review and approve the saved command for
   this engine session. Use **Save setup → Save as a new copy** to keep
   the original, then **Resume lighting**. After a restart, review and
   approve the command again before resuming.

Saving requires a [v7 engine](../docs/setup-format.md#threshold-indicators-in-v7).
You can simulate the alert without approving any command. The same editor
works with numeric API and system signals.

## Make the arrows breathe with battery level

1. Choose **Add layer → Battery level → Signal pulse**. Leave **Pulse keys**
   on **Arrows** and choose **Add pulse**. If the System dashboard already
   has a battery meter, select it and choose **Convert to signal pulse**
   to reuse its signal and keys.
2. The four arrows breathe green together. Choose **Simulate** and try
   **0%**, **50%** and **100%**. Each breath takes 1.5, 3.75 and 6 seconds
   respectively. Lower charge makes the pulse faster. With no battery
   reading the layer lets the background show through.
3. Choose a color, set the seconds per breath at each end of the signal
   range, and adjust low and high brightness. Reverse the two periods
   to make higher readings pulse faster. **Steady preview** holds pulses
   at peak brightness in Studio only. It starts on if your system requests
   reduced motion.
4. Choose **Return all to Live** to use your computer’s battery again.
   To keep an existing setup intact, save the result as a new copy.
   Saving a pulse requires a [v8 engine](../docs/setup-format.md#signal-pulses-in-v8)
   and upgrades the library. Playback always uses the live animation.

The [battery example](../examples/battery-pulse.json) contains just this
layer. You can also link a pulse to another numeric signal.

## Show a layer only when a signal matches

Try a charging-only pulse on the arrow keys.

1. Choose **＋ Add layer → Battery level → Signal pulse → Arrows → Add pulse**.
2. In the layer inspector, choose **Show when → ＋ Add condition**.
   Select **Charging** and **Is on**, then **Apply**. The ＋ option adds
   Charging to Sources in the same undo step. Battery level still controls
   the pulse speed.
3. Choose **Test signal in Sources → Simulate** and switch Charging on and
   off. Close Sources to see the condition status. When the pulse is hidden,
   the layer beneath it shows through. Return all signals to Live before
   resuming lighting.
4. Save a copy, reopen it from the Library and choose **Resume**. Only the
   rule is saved. The engine uses live readings.

Meters, color scales and threshold indicators have the same controls.
To hide a layer at 30% and above, choose **Battery level → Is below** and
enter **30**. Compare API and command signals in their original units,
even outside the visualization range. Create missing fields in Sources
first. **Edit → Always → Apply** removes a rule and keeps the signal.
Cancel discards unapplied changes.

Review all inputs before resuming. Even a hidden layer can need API
updates or an approved command. Saving a conditional copy upgrades the
library and creates a [rollback snapshot](../docs/setup-format.md#studio-storage-and-rollback)
when crossing into [v9](../docs/setup-format.md#conditional-layers-in-v9).
External activation rules remain read-only and still apply alongside Show when.

### Match several conditions

Choose **Edit → ＋ Add condition** to add up to eight rows. **All** requires
every comparison to pass. **Any** needs just one match. For example, choose
**All** and add **Charging is off**, **Battery level is at least 15%** and
**Battery level is below 30%**. This includes 15% and excludes 30%. With
**Any**, the same comparisons would match every known battery level.

Studio flags impossible comparisons and warns when other enabled layers
can light the same keys. **Apply** commits the rows and any new system signals
in one undo step. **Remove** deletes one row. Removing the last row or
choosing **Always** clears the group on Apply. The selected visualization
keeps its own signal and keys.

### Add Battery status to the arrows

Choose **New setup → Battery status** for a standalone setup. To keep your
existing layers, open your setup and choose **＋ Add layer → Battery status**.
If you already have a continuous battery level pulse on the arrows, select
it first and check **Replace this pulse** in the review. Leaving it underneath
can keep the arrows glowing at normal levels.

The starter reuses full-range battery signals. Choose which one to use when
several match. Custom ranges stay intact and missing signals are added.
Review the overlaps, then apply. One **Undo** reverses the whole edit.

| Battery reading | Result on the four arrows |
|---|---|
| Charging, with a known level | Green pulse, faster at lower levels |
| Not charging, below 15% | Red |
| Not charging, 15% to below 30% | Amber |
| Not charging at 30% or above, or a missing reading | Underlying layer or dark |

Studio adds and selects a [Battery status group](../docs/phase-12/battery-status.v10.json)
above the existing layers. The group header opens **Battery cutoffs**.
Enter **20** for **Critical below** and **35** for **Warning below**.
Check the intervals and colors, then choose **Apply cutoffs**. This changes
all three comparisons in one edit. **Undo** restores both thresholds.
The critical cutoff must exceed 0% and stay below the warning cutoff.
The warning cutoff can reach 100%. Both accept two decimal places.

Change **Critical** or **Low** under **Warning colors** to update both
ends of its constant color scale. **Edit charging pulse** opens the pulse
editor. Use the group name to return to the shared controls. Disabled
members stay disabled until you switch them on.

#### Upgrade an existing Battery status setup

Opening a [flat v9 setup](../examples/battery-context.json) leaves it intact.
Choose **Group** and check just **Charging pulse**, **Critical battery** and
**Low battery**, adjacent in that order from top to bottom. Leave the CPU
meter and Temperature wash unchecked. Review the colors, cutoffs, target
and pulse timing, then choose **Group as Battery status**. Save a copy
to keep the original. If the red and amber limits disagree, Studio shows
both values. Match them in **Show when** or choose a custom group instead.

For an existing custom group with matching roles, select its header and
choose **Group as Battery status**. The review identifies custom links
that the built-in cutoffs will replace. All layer values and bindings stay
intact. Saving a grouped copy requires a v10 engine.

### Group layers and change their target

Choose **Group** next to **Add layer**. Enter a name, check at least two
adjacent signal layers, then choose **Create group**. For example, select
**Charging pulse**, **Critical battery** and **Low battery** in your existing
Battery status setup. Leave the CPU meter and Temperature wash unchecked.
Grouping keeps the current colors, conditions, targets and stacking order.

- Select the group name to edit it. Use the chevron or Left and Right arrow
  keys to collapse and expand. Folding only changes the list in this window.
- Use the header arrows to move the whole group above or below its neighbor.
  Select a child to move it within a custom group. Higher rows render on top.
- Choose **Edit shared target → Light bar → Apply target** to move all three
  layers together. **Undo** restores all previous targets, even when the
  group started with **Mixed** targets. The light bar is separate from
  **Entire keyboard**. Groups containing meters require named keys. The
  selection order is saved and meters still fill in physical keyboard order.
- **On**, **Off** and **Mixed** describe the switches. An enabled layer may
  still be hidden by a condition. Select the header to see each reason.
  **Enable all** and **Disable all** change every member together.
- **Duplicate group** places independent copies above the originals using
  the same signals. **Ungroup** keeps the layers and removes shared links.
  **Delete group** removes its layers and keeps the signals.

Saving a grouped setup requires an engine with [v10 layer groups](../docs/setup-format.md#layer-groups-in-v10).
The first upgrade backs up the library. Opening a flat setup preserves its
format. Removing the last group restores the setup’s minimum format. Other grouped setups in the
library can still require v10. Imported [Battery status groups](../docs/phase-12/battery-status.v10.json)
have fixed roles. Editing an individual condition that breaks a role requires
confirmation to convert the group to a custom group.

### Reuse a visualization in another setup

1. Select the **Battery status** group header. Set **Critical below** to
   20% and **Warning below** to 35%, then choose **Apply cutoffs**.
2. Choose **Save as visualization**, enter **Travel battery**, and choose
   **Save visualization**. Studio saves the applied settings, including
   targets, colors and disabled layers. Pending edits and simulated readings
   stay out of the saved copy. You can also save custom groups with linked
   thresholds. External activation rules prevent capture.
3. Open another setup or start a new one. Choose **Add layer → My
   visualizations → Review** on Travel battery. Check the signals, targets
   and any layers the copy may cover. Keep the original targets or choose
   new ones, then select **Add group**.
4. Edit the new group independently. **Undo** removes the insertion and
   any signals it created in one step. **Save setup** and **Resume lighting**
   remain separate steps.

Studio reuses a system signal with the same metric and range, asks if
several match, and creates one if there’s no match. For API and command
inputs, choose an existing signal with the same provider, unit and bounds.
If none match, use **Open Sources** to create one and return to the review.
Connections, credentials, commands and approvals stay with the destination
setup’s sources.

**My visualizations** is local to this engine. Saving the same name again
creates another entry. Renaming or deleting an entry leaves all inserted
copies intact. Catalog changes persist independently of draft Undo.
An engine without catalog support can still run [compatible grouped setups](../docs/setup-format.md#layer-groups-in-v10).

### Link a battery cutoff

Use these steps for a custom group. New Battery status groups already have
both controls.

1. Choose **Group** and select **Charging pulse**, **Critical battery** and
   **Low battery**. Name the group and choose **Create group**.
2. On the group header, open **Shared thresholds → Link thresholds**.
   Name the control **Critical below**.
3. Check **Critical battery · Battery level < 15%** and
   **Low battery · Battery level ≥ 15%**. Leave the 30% upper limit unchecked.
   Confirm the shared value and choose **Link conditions**. If the two values
   differ, Studio asks for a common replacement.
4. Open **Critical below**, enter **20** and choose **Apply changes**.
   With charging off, 19.99% now shows red and 20% shows amber. The amber
   interval still ends at 30%. **Undo** restores both previous values.

You can also open the control from either member’s **Show when** panel.
**Unlink** keeps every current value. Removing or changing a linked row
requires a review of the links that will be removed. Cancel keeps the draft
intact. Save the setup to keep the links for next time.

Each custom group can have eight shared controls. Each links 2–64 numeric
conditions on the same signal. A repeated comparison on the same layer and
signal is ambiguous. Choose other conditions or edit the duplicates first.
System percentages accept two decimal places. API and command fields accept
three decimal places in the signal’s own unit, including negative values.
For a group saved with the built-in Battery status roles, open **Battery
cutoffs** to adjust the critical and warning limits together.

### Try a battery state

Select the Battery status group or one of its layers. Find **Try a state**
below the keyboard. The examples follow the applied cutoffs and include
one reading 0.01% below each boundary.
If a setup has several battery signals, Studio follows the selected layer’s
bindings. Choose the inputs when the pairing is ambiguous. Each preset changes
both readings together in the private preview.

| Preset | Expected result with the original starter |
|---|---|
| 15% · Charging | Green pulse |
| 14.99% · Off | Red arrows |
| 15% · Off or 29.99% · Off | Amber arrows |
| 30% · Off | Background shows through |
| Missing level, Missing charging or Missing both | Background shows through |

**Off** means the operating system reports no active charging. A plugged-in
laptop with a full battery can report Off. **Steady preview** holds an active
pulse at its peak for easier inspection.

The two readouts show the current values and which inputs are simulated.
Choose a layer under **Shared by** to inspect it. Every layer using either
signal ID sees the override. A different signal from the same source keeps
its own reading. Use **Missing** on a signal monitor to simulate just that
reading being unavailable. This also works for API and command fields.

**Return battery to Live** clears the selected pair. **Return all to Live**
clears all simulations and restores the bundled example for unlinked weather.
Simulations stay out of Undo, saved copies and keyboard output. Clear them
before resuming lighting.

### Explain a hidden layer

Select a layer. The message below the keyboard explains why it is hidden
or idle, including a missing visualization input or a covering layer.
In **Show when**, each row gives its comparison, observed value or health,
and the engine’s **Pass**, **Fail** or **Unknown** result. A stale or missing
reading is unknown, even for **Is off**. A valid zero is still a reading.
With **All**, one failure decides the group. With **Any**, one pass is
enough. A disabled layer has no evaluated rows.

Try **10% · Charging** on Charging pulse, then select **Missing** for Battery
level. Charging still passes, but the pulse needs a level to determine its
speed. The preview explains which input is missing.

## Make a CPU and RAM dashboard

Open **New setup → Blank setup** and edit its name in the toolbar. The
demo opens [CPU and RAM](../examples/cpu-memory.json) with two live meters.
Each named signal can be simulated offline.

1. Choose **Sources** or **Add layer**, then **CPU usage → Add meter**.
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
6. Choose **Sources → RAM usage → Add meter**. The blue-to-violet meter uses
   the number row from 1 through 0. Simulate RAM at 75% to fill seven keys
   while CPU stays live on F1–F12. The system readings in Sources keep
   showing actual measurements, even during simulation.

### Configure and test signals

- **Create signal** saves a named reading and range in the draft without
  adding a layer. **Add meter**, **Add color scale** and **Add indicator** each create both in one undo step. Check the
  suggested target and any overlap warning before adding a layer.
- Choose a signal in the sidebar or under **Your signals** to edit its name,
  reading or range, simulate it or add another layer. Shared edits and
  simulations affect every linked layer. Each layer keeps its own colors,
  keys and brightness. Use **Linked signal** in the inspector to switch an
  existing layer to another signal or choose **New signal…** to create one.
  Remove or reassign all linked layers before deleting a signal.
- For two independent ranges, create a second RAM signal named High RAM with
  minimum 80 and maximum 100. Choose Arrows as its target. At a raw value
  of 90%, the full-range meter is 90% full and High RAM is 50% full.
  Simulate either one while the other continues following the system.
- Simulate **Battery level** at 25% on the arrows or toggle **Charging**
  on and off. Each follows its own live reading when you clear simulation.
- **Live** clears one simulation. **Return all to Live** clears them all.
  Simulations survive range and style changes and saving a copy. They stay
  out of undo history and the library. Changing a signal's reading or deleting
  it clears its simulation. Opening another setup starts with live inputs.

The stack shows the top layer first. The arrows move the selected layer
above or below its neighbors. New scales start at the bottom and meters and indicators at the top.

**Undo** (Cmd/Ctrl+Z outside text fields) steps through up to 40 changes.
**Discard** returns to the last loaded setup or initial blank draft. **Load
active** takes a new copy from the engine. Reconnecting leaves edits intact.
Studio edits gradient meters, color scales, threshold indicators, signal pulses and simple solid layers with named targets. Other layers are preserved and read-only. Their preview uses
synthetic key travel without external events.

The Rust host validates and compiles each accepted draft. The window receives
only editor fields, the named-key layout and rendered frames over a private
channel. Simulated values never go to the engine. Animated backgrounds render
at up to 30 fps while the editor is visible.

## Save, reopen and run on the keyboard

1. Choose **Save setup**. Check the setup name and choose **Save and select**.
   If lighting is running, **Pause and save** releases the keyboard first.
   Choose **Save as a new copy** to keep the previous version. A successful
   save leaves the engine paused. Only the setup and its bindings are stored.
2. Open **Library** and choose **Open** to edit a saved setup. Opening a
   draft leaves physical output unchanged. To run a different saved setup,
   choose **Select setup** and confirm. If another client changes the
   selection or library, reload the active setup or save a new copy.
3. For an 80HE ANSI, [build the RGB SDK](../docs/hardware.md#build-the-rgb-sdk)
   or set `WOOTING_RGB_SDK_PATH` before launching the engine. With a clean,
   selected setup, clear all simulations, choose **Resume lighting** and confirm the
   name and engine brightness. The preview brightness slider stays local.
4. Check for **Lighting active**. If the engine is retrying, check the SDK,
   USB connection, layout and other RGB writers. Use **Pause lighting** to
   cancel retries and release control. If release fails, check the keyboard
   before restarting the engine.

Closing Studio discards unsaved edits and leaves engine intent unchanged.
To release the keyboard with Studio closed, use
`target/debug/underglow control pause` from the repository root with the same
state directory. See [backup and rollback](../docs/setup-format.md#studio-storage-and-rollback)
before using an older engine.

## Try a temporary engine

The demo installs the CPU and RAM setup in a fresh engine with a temporary
state directory and `WOOTING_DEV_SIMULATION=1`. It starts paused and cannot
load either keyboard SDK. Closing the demo stops only its own child engine
and deletes the temporary state.

Copy the printed demo CLI command into another terminal. Keep the printed
`WOOTING_STATE_DIR` prefix and replace `studio-info` with
`studio-samples cpu.usage memory.usage battery.level battery.charging`
to inspect all four readings, or
`preview` to see them alongside the engine's rendered pixels. Match the
engine generation and each metric's sequence when comparing responses.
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

The `live_samples` host command polls at most twice a second
while the editor is visible. Studio requests readings for visible source cards,
the selected live monitor and enabled live layers. The engine reads CPU
every second, RAM every two seconds and both battery fields together every
five seconds. Idle CPU and RAM workers park after five seconds without
demand. Battery demand lasts ten seconds. Readings expire after three
poll intervals. Signals using the same reading share a sample. Each simulated signal gets its own raw value
before the Rust renderer applies its range.

New engines advertise `studio-samples-v1` and `supported_metrics` through
`studio-info`. Older engines still support CPU through `studio-sample`.
Studio checks engine support before pausing to save. Use a matching engine
to save battery signals, including on machines without a battery.

## Verify

```sh
npm --prefix studio test
npm --prefix studio run build
cargo build --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
cargo test --locked --bin underglow -- cpu::tests memory::tests battery:: monitor::tests
cargo test --locked --test gradient_meter --test color_scale --test threshold_indicator --test signal_pulse
cargo test --locked --test setup_edits_cli --test studio_keyboard studio_
```

## Native test packages

For an already-built app, follow the [installation and hardware checklist](../docs/studio-testing.md).
To build a matched package, work from the repository root on the target OS
with Python 3.11+, Node 22.12+ and a current stable Rust toolchain.
Initialize the pinned submodule with `git submodule update --init`. Supply
trusted native builds of the pinned RGB SDK and Analog SDK v0.9.1 for the
target architecture. See the [SDK build](../docs/hardware.md#build-the-rgb-sdk)
and [Analog SDK](../docs/hardware.md#analog-sdk-for-ripples) instructions.

On macOS install Xcode command line tools and the Homebrew hidapi and libusb
dependencies. Use the original SDK inputs, before relocation. The output is
a new directory containing Underglow Studio.app, a disk image, SHA256SUMS
and provenance.json. The default minimum OS is the build host's version.
Use `python3 packaging/studio.py` with the same inputs and `--minimum-os` to
choose an earlier target supported by every binary and library.

```sh
make package-studio RGB_SDK=external/wooting-rgb-sdk/mac/libwooting-rgb-sdk.dylib \
  ANALOG_SDK=/path/to/release/libwooting_analog_sdk_dist.dylib OUTPUT=target/studio-mac
python3 packaging/smoke_studio.py target/studio-mac
```

On Ubuntu 24.04 install the packages in the Studio workflow's
`package-smoke` job plus `build-essential pkg-config libhidapi-dev libudev-dev`.
For Linux architectures without an Analog SDK release binary, build the
tagged v0.9.1 workspace using `cargo build --release --locked -p wooting-analog-sdk --features ffi,dist`
and supply its `target/release/libwooting_analog_sdk.so`. The installer
receives the standard SDK basename. The output is a new archive and
a sibling SHA-256 receipt. Run the test from a graphical session or use Xvfb.

```sh
make package-studio RGB_SDK=external/wooting-rgb-sdk/linux/libwooting-rgb-sdk.so \
  ANALOG_SDK=/path/to/release/libwooting_analog_sdk_dist.so OUTPUT=target/studio-linux.tar.gz
WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 \
  dbus-run-session -- xvfb-run -a python3 packaging/smoke_studio.py target/studio-linux.tar.gz
```

The WebKit overrides apply only to the headless Xvfb test. Leave them
unset for testing on a real desktop. When reusing the SDKs from a previous
Linux build, stage just the two SDK files in their own directory so the
packager resolves system libraries from the current distribution.

Both paths install locked npm dependencies in the checkout, embed the frontend,
build the locked Rust packages, and collect notices. They leave the installed
app and services alone. Run the smoke check only on trusted local artifacts.
The smoke check uses a temporary home. It mounts the DMG read-only or
installs the Linux archive to an isolated prefix. It checks the notices,
private snapshots, live system providers and 20 system dashboard frames.
At the minimum window size the packaged WebView exercises both weather and
sensor examples, redaction, selection, simulation, deletion, saving a copy
and relinking. It reopens the saved weather dashboard after a downgrade
and checks 24 weather masks. Synthetic boundary values stay in the test
host. The timing covers host receipt through React commit, two animation
callbacks and acknowledgment. Compare p95 to 250 ms.

The compact command builder tries recorded disk data, saves two fields,
approves a fixture, starts live preview and checks 20 painted F-key masks.
It simulates 50%, returns to Live, saves and selects the v5 setup, revokes
permission and binds a custom JSON example. The fixture host injects
boundary readings only after receiving a real shared fixture publication.
No native dialog is accepted for an actual program in this UI check.

The output check uses a C compiler and the non-HID RGB fixture. It runs
the WebView's saved copy with Studio closed. It compares the complete SDK
frame with the preview, checks the key positions independently, revokes
updates and verifies release. The normal checks run offline. Outside CI,
add `--live-weather` **only with permission** for one public Berlin test
and one scheduled Open-Meteo refresh. This uses a fresh library and the
same fake keyboard. Never use your installation directory as a test home.

A second output check upgrades the private weather library to v5. It
reviews and tests the disk preset, saves a two-meter setup and checks
that stale or missing approval blocks Resume. Both fields must share one
publication. Stop must clear the frame and Pause must release the SDK.
The check restores the byte-identical v4 snapshot, then reopens the v5
library without grants. Use `--previous-v4-bin /path/to/8.6/bin` for an
actual downgrade. Keep `--engine-only` for a sleeping display or headless
session. It skips all WebView checks, including timing. CI runs the full UI.

The v6 checks exercise **Color scale** from a blank setup, then
**Temperature wash** from an example and a single saved field. After
restart, `--smoke-test wash-rgb` compares all 84 named keys across two
passes of 14 temperatures, with a p95 target below 250 ms. The installed
engine separately compares all 378 RGB bytes at brightness 180 and clears
them on revocation. Supply `--previous-v5-bin /path/to/9.6/bin` for an
actual rollback from a mixed weather and command library.

The v9 checks ungroup **Battery status** in the packaged WebView and compare
all four arrows and the three Low battery verdicts across 25 preset changes.
The target is p95 below 250 ms. The restarted engine uses real battery
readings and a capture SDK. A missing battery should leave the keys dark.
The rollback check verifies private v7, v8 and v9 snapshots, restores the v8
pulse and reopens v9. Supply `--previous-v8-bin /path/to/10.8/bin` to test
the restore on a previous engine. See the [Battery status trial](../docs/studio-testing.md#battery-status-trial).

Outside CI, add **`--live-wash` only with permission** for one public
Berlin connection test and two scheduled readings one minute apart
using the capture SDK. Studio stays closed through the refresh. This
is independent of `--live-weather`, which tests the three-meter dashboard.
Use the [hardware trial](../docs/studio-testing.md#test-a-temperature-wash-on-the-installed-pair)
for physical testing.

Outside CI, add **`--live-disk` only with permission** for one test and one
scheduled run of `/bin/df -Pk /System/Volumes/Data` on macOS or
`/usr/bin/df -Pk /` on Ubuntu. This separate temporary engine uses the
reviewed socket protocol, default volume, capture-only SDK and no API.
It never runs a program from an existing library. For native confirmation
dialogs and physical keys, follow the [disk trial](../docs/studio-testing.md#test-a-disk-visualization-on-the-installed-pair).

Packages built with `packaging/studio.py --fixture`, as in CI, also run the
dashboard from a cold Studio launch. The smoke test uses Studio to start the
engine, edit and simulate the dashboard, then save and reopen a copy. It
checks that Resume is blocked during simulation and that the SDK first opens
after Resume. It verifies live RGB frames after Studio exits, then opens
Studio again and checks that Pause closes the fixture SDK.

Add `--previous-bin /path/to/prior/bin` to open the v2 snapshot with a
trusted CPU-era engine and `--previous-v3-bin /path/to/prior/bin` for the
pre-API system dashboard engine. On macOS use the app's `Contents/MacOS`.
CI verifies restores with the current engine and synthetic SDKs. It never
publishes packages, requests live weather or runs a live disk probe.

For timing, build the release engine and run these from the repository root.

```sh
cargo build --release --locked --features gui --bins
python3 scripts/studio_benchmark.py
python3 scripts/studio_benchmark.py --parallel --profiles system-dashboard command command-stalled
python3 scripts/studio_benchmark.py --parallel --profiles cpu-meter wash wash-stalled
python3 scripts/studio_benchmark.py --parallel --seconds 180 --profiles battery-pulse battery-context conditions-max
```

The default runs six isolated engines in sequence at 30 and 60 fps.
Use `--parallel` for simultaneous runs or `--seconds 13` for a quick
check including one timeout. Use `--profiles cpu-meter system-dashboard`
to repeat the previous baseline. The default compares the system dashboard
against the same providers on separate keys plus three API meters with
healthy and stalled fixture responses. CI mode forces offline transport.
The weather fixture uses a 60-second interval. A stalled worker holds a
permit until cancellation or the ten-second deadline, then backs off.

The second command adds disk usage and available GiB alongside healthy
weather and system signals. The two fields share one 60-second schedule.
The stalled variant holds one scheduled worker until the three-second
deadline and checks that permission is revoked without retries. Timings
cover fixture workers and reading recorded data. No native child or actual
disk I/O is measured by those timings. Command profiles count from Resume
to exclude a possible eleventh interval. The first two seconds precede
the initial RSS and provider samples.

The wash command compares a CPU meter alone with that same meter over
healthy and stalled temperature washes. Each profile runs for ten minutes
at each frame rate. Check the [color scale report](../docs/studio-phase-10-testing.md)
for results and outstanding trials.

The final command compares a v8 pulse, the v9 Battery status starter and
64 active pulses with 512 conditions. It reports per-engine CPU as a
percentage of one core. See the [Phase 11 report](../docs/studio-phase-11-testing.md).

Other profiles start frame capture after a two-second warmup. Scheduled request counts
include warmup and exclude the builder test. The benchmark records peak
concurrent fetches, timeouts, fixture JSON parse time and RSS every 30
seconds. Provider sequence deltas count publications during capture.
Missed slots are estimated by rounding each gap at the fake SDK to whole
frame periods and subtracting one. Record load and run mode. See the
[API results](../docs/studio-phase-8-testing.md), [command results](../docs/studio-phase-9-testing.md) and the
[physical checklist](../docs/studio-testing.md).

The packages are private local tests. See [dependency review](../docs/license-audit.md)
before any distribution. The existing companion release commands are unchanged.
