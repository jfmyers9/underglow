# Underglow Studio local test guide

This build is for local testing on a Wooting 80HE ANSI. Keep it private.
The app, engine, companion and helper belong together. Installation does
not start a service, change login settings or grant device access.

## Before using your existing library

Studio shares the Underglow and legacy Wooting Signals state and device
locks. Pause lighting and quit any older controller. Stop its engine before
changing versions. If you previously enabled login startup, use the old
helper to disable it for this test and record that choice. Keep the previous
package. Do not run another RGB writer alongside Underglow.

With the engine stopped, back up the entire runtime directory privately.
It can contain local configuration and connection information.

- macOS uses `~/Library/Application Support/wooting-signals/runtime`.
- Linux uses `$XDG_STATE_HOME/wooting-signals` or `~/.local/state/wooting-signals`.
- If you set `WOOTING_STATE_DIR`, use the same directory for engine,
  Studio and CLI. Never change it to bypass an existing hardware lease.

Older versions may reject even an inactive setup in the library. A paused
upgrade creates a private `state.before-signals.json` for the first numeric
signals and `state.before-system-metrics.json` for memory or battery signals.
Going directly from v1 to v3 creates both. Later upgrades may create
timestamped copies. A backup failure blocks the save. See the
[setup version and rollback guide](setup-format.md#studio-storage-and-rollback).

Before the first v4 save check for enough free space for another private
snapshot. After saving verify `state.before-api-signals.json` exists.
Keep `api-sources.json` and `api-cooldowns.json` with the private backup.
An older engine cannot read a library containing even an inactive v4 copy.

The first v5 upgrade snapshots the entire prior library in
`state.before-command-signals.json`. Keep `command-sources.json` private.
It contains local paths and arguments. Back up `connections.json` too.
No command permissions survive an engine restart.

The first color scale upgrades the library to v6. Verify the private
`state.before-color-scales.json` snapshot before continuing. Even an
inactive v6 copy prevents a 9.6 engine from opening that library. Keep
the matching app and engine together. For a downgrade, follow the
[stopped-engine rollback procedure](setup-format.md#studio-storage-and-rollback).

The first threshold indicator requires v7. Verify the private
`state.before-thresholds.json` snapshot. A 10.6 engine cannot read the
new library. Test [the disk alert](../studio/README.md#add-a-disk-alert-on-escape)
at 79.999%, 80%, 89.999% and 90%. Check that only Escape changes while
the other readings remain steady. Return to Live and check that revoking
command approval clears the indicator and leaves weather and CPU running.

For the [battery pulse](../studio/README.md#make-the-arrows-breathe-with-battery-level),
verify the private `state.before-signal-pulses.json` snapshot before opening a
v8 library again. A 10.7 engine needs the pre-upgrade state. In preview, check
that the four arrows stay in sync and move from a 1.5-second cycle at 0% to
6 seconds at 100%. Steady preview holds the peak and must not affect saved
playback. Run `cargo test --locked --test studio_keyboard studio_live_battery_pulse -- --nocapture`
for an isolated capture with live battery data. Without a battery, verify
that the layer stays inactive. This test uses the fixture RGB library.

**Conditional layers require v9.** Before saving a conditional setup, confirm
the matching engine advertises `studio-signal-conditions-v1` and supports
v9. After the first upgrade verify the private `state.before-signal-conditions.json`
snapshot. An older app cannot open this library even when another setup is
active. To return to v8, stop the engine, preserve the current runtime
separately and restore the matching pre-upgrade state using the
[rollback procedure](setup-format.md#studio-storage-and-rollback). Restoring
an earlier snapshot also rolls back edits made after that snapshot.

**Grouped layers require v10.** New Battery status starters are grouped.
Existing v9 setups remain flat until explicitly grouped. Before saving a [grouped setup](setup-format.md#layer-groups-in-v10),
check for v10 and `studio-layer-groups-v1`. Even an inactive copy requires
the newer reader. Verify the private `state.before-layer-groups.json`
snapshot and follow the [rollback procedure](setup-format.md#studio-storage-and-rollback)
before going back to v9.

Use matching Studio and engine builds for live RAM and battery readings.
The CPU meter still works with older CPU-only engines.

## Reuse a saved group

With a disposable paused library, [save Travel battery](../studio/README.md#reuse-a-visualization-in-another-setup)
at 20% and 35% on the light bar. Open a blank setup and review the preset.
Expect three layers and two new signals. Add the group. Change only this
copy’s critical cutoff to 24%. Add Travel battery again, choosing the arrows.
Expect six layers and two signals, with 20% and 35% on the selected copy.
At 22% off charge the bar should be red and the arrows amber.

Rename and delete the preset. Both instances should remain. One Undo should
remove only the second insertion. The [compact WebView test](../studio/tests/groups-smoke.js)
runs this flow with simulated battery readings. For a custom group with a
condition-only command or API field, verify that review requires an explicit
compatible destination signal and creates no new source or approval.

## Battery status trial

Start with lighting paused. Choose **New setup → Battery status → Create
setup** for a self-contained test without weather or command access.
Alternatively, select the existing battery pulse on your arrows and choose
**Add layer → Battery status**. Review the inputs and other layers sharing
those keys. Choose **Replace this pulse** if the old pulse should disappear
at normal levels. Undo should restore the previous draft in one step.

Confirm the group header is selected. Set critical to 20% and warning to
35%, apply both, and try 19.99%, 20%, 34.99% and 35% with charging off.
Expect red, amber, amber and the underlying layer. At 20% charging, expect
a 2.4-second green pulse. Choose **Return battery to Live**, then **Undo**
once to restore the default cutoffs.

Select Low battery. Under **Try a state**, compare the arrows and three
**Show when** results in order. Off means the system reports no active
charging. A plugged-in laptop at full capacity can report Off.

| Preset | Four arrows | Low battery results |
|---|---|---|
| 15% · Charging | Green pulse | Fail, Pass, Pass |
| 14.99% · Off | Red | Pass, Fail, Pass |
| 15% · Off | Amber | Pass, Pass, Pass |
| 30% · Off | Background | Pass, Pass, Fail |
| Missing both | Background | Unknown, Unknown, Unknown |

With no background the arrows go dark. A meter on F1–F12 should keep
updating. Select Charging pulse and try 15% charging, then choose **Missing**
on Battery level. The charging rule passes while the pulse waits for level.
Check the explanation below the keyboard. Toggle Steady preview, hide and
reopen the window and repeat with the keyboard alone. Use Tab to reach
the presets and Space to apply one. Try editing All to Any, cancel, then
confirm conversion to a custom group, apply and undo. Confirm that the original results return.

Choose **Return all to Live**. On desktops without a battery, expect missing
readings and no battery colors. Save a new copy, close and reopen Studio
and confirm the live values and conditions before choosing **Resume lighting**.
A hidden layer still uses its enabled sources. Review any API and command
dependencies first. Simulations never drive the physical keyboard.

On an authorized 80HE, check the arrows, adjacent keys, optional light bar
and underlying colors. Check the pulse after closing Studio, reopening,
reconnecting USB, and waking the host. Pause to release RGB control.
Record the OS battery status and actual readings. Use naturally occurring
states or move thresholds temporarily in a disposable copy. Record moved
thresholds separately. Do not drain a battery for this test.

## Install on macOS

Check the architecture and minimum OS in `provenance.json`. From the output
directory, verify `shasum -a 256 -c SHA256SUMS`. Open the DMG and drag
**Underglow Studio.app** to Applications. Eject the image before launching.
This local app is ad-hoc signed and unnotarized. Use a trusted local build.
Leave Gatekeeper enabled. Verify the relocated copy with

```sh
codesign --verify --deep --strict "/Applications/Underglow Studio.app"
BIN="/Applications/Underglow Studio.app/Contents/MacOS"
```

## Install on Linux

Use the architecture and distribution used for the build. Ubuntu 24.04
requires Python 3, a graphical session, WebKitGTK 4.1, GTK 3 and normal
desktop libraries. Install missing runtime packages through your distribution.
Check `ldd bin/underglow-studio` on your own trusted extracted build.
WebKitGTK, its subprocesses and GTK plugins come from the host OS.

Verify the sibling checksum file with `sha256sum -c <archive>.sha256`
in its directory. Extract the tarball, enter the extracted `underglow`
directory and run

```sh
python3 install.py install
python3 install.py install --apply
BIN="$HOME/.local/opt/wooting-signals/bin"
```

Launch **Underglow Studio** from the applications menu or run
`"$BIN/underglow-studio"`. The companion has a separate entry. The default
prefix replaces any previous managed installation there. An alternate
`--prefix` must be dedicated and cannot take ownership of another launcher's
desktop entry. Keyboard access may require vendor udev rules. Run as the
desktop user and leave system permissions unchanged during simulation.

## First-use trial

Give a tester the existing CPU setup and ask them to add RAM, simulate a
low battery, save a copy, reopen it and explain which readings would reach
the keyboard. Keep the procedure below out of sight until the trial ends.
Record where the tester hesitates, needs help or mistakes preview for
device output. Get explicit approval before any physical activation.

## Test the installed pair

1. Open Studio. Confirm that the Engine tab is offline or shows the expected
   engine. **Start engine** starts the sibling binary paused. An incompatible
   engine must be stopped first. The companion is `"$BIN/underglow-gui"`.
2. Choose **New setup → Blank setup**, then **Sources → CPU usage → Add meter**.
   Target F1 through F12. In Simulate, check 0%, 25%, 50%, 75%, 99.99% and 100% light
   0, 3, 6, 9, 11 and 12 keys. Check keyboard navigation and resize the window.
   Return CPU to Live. Choose **Sources → RAM usage → Add meter**. Simulate
   RAM at 75%. Check that seven number keys fill while F1–F12 follow CPU.
   Compare the live values in Sources with
   `"$BIN/underglow" control studio-samples cpu.usage memory.usage`.
3. Choose **Save setup → Save as a new copy** while RAM is simulated.
   Check that the simulation badge remains visible, lighting stays paused
   and Resume is blocked. Open the copy in **Library**. Confirm both rows
   are live and the name, gradients, ranges and targets survived. Check
   `"$BIN/underglow" control preview` and restart Studio to verify persistence.
4. While paused, edit a draft and restart the engine. Check that the draft
   survives, a stale save is blocked and you can load active or save a copy.
   Check the companion can read the meter without dropping it.
5. Choose **New setup → System dashboard**. Confirm three meters and an
   unsaved draft. Compare the live values with
   `"$BIN/underglow" control studio-samples cpu.usage memory.usage battery.level battery.charging`.
   Both battery fields should have the same sequence and age. Simulate
   24.99%, 25%, 75% and 100% to light zero, one, three and four arrows.
   CPU and RAM should stay live. Add **Sources → Charging** on a spare
   key. Check the simulated switch, then return all signals to Live.
   With no battery, confirm an idle-layer warning, continued CPU and RAM
   output and a working Save action. Save and reopen the new dashboard.
6. Only with explicit hardware opt-in, clear all simulations and choose **Resume lighting**.
   Verify changing CPU load on F1–F12, RAM on 1–0, battery on the arrows
   and unaffected keys. Check the physical legends as well as the count.
   At 8.34–16.66% CPU, only F1 should light on the top row. At 50%,
   F1 through F6 should light. Escape and the key after F12 should stay
   dark throughout. On a laptop compare the indicator with the OS
   charging state, including when power is connected but charging has stopped.
   Check a missing keyboard, retry, unplug and reconnect. Sleep and wake
   the computer. Confirm old values clear until fresh readings arrive.
   Quit Studio and verify the lighting continues. Reopen Studio and pause,
   or use `"$BIN/underglow" control pause`. Verify Wootility regains control.
   Stop testing if release fails. Record OS, CPU architecture, SDK versions,
   keyboard layout, firmware, brightness, steps and any preview differences.
7. With lighting paused, select the original setup again. Verify the pilot
   settings are intact. Leave lighting paused unless you intend to resume.

## Test a temperature wash on the installed pair

For an independent trial, give a first-time tester a copy of Weather
dashboard and this goal. Make the keyboard follow outdoor temperature,
try a hot day, keep CPU visible on top, then return to the dashboard.
Record wrong turns, help needed and whether they can explain what reaches
the keyboard. Keep the instructions below out of sight until they finish.

1. Record the selected setup, brightness, update interval and lighting
   state. Start paused. Choose **New setup → Temperature wash → Try example**.
   At 4.8 °C expect teal on all 84 named keys. Simulate −10 °C, 0 °C and
   35 °C and expect blue, cyan and red. Check intermediate values and both
   ends of the range. Save and hardware activation require a saved field.
2. Choose **Link weather to save** for an existing connection, or start
   again with **Temperature wash → Set up weather**. Only test a public
   location with permission. Check the host, units and interval, save
   temperature alone and explicitly enable updates if desired. Reusing
   Weather dashboard should offer its connection without another test.
3. Save a new copy and reopen it. After switching every signal back to
   Live, review the host, target and brightness before **Resume lighting**.
   Only proceed with separate permission to use the keyboard. Compare
   Escape, F1–F12, the number row, arrows, Space and modifiers with the
   indicated color. The preview brightness slider affects only Studio.
4. Quit Studio for at least one refresh interval. Compare the API field
   sequence or the age of the reading before and after. A fresh observation
   can have the same temperature. Allow any restart cooldown to finish.
   Check unplug, reconnect, sleep, wake, fresh data and **Pause lighting**.
   Verify that Wootility regains control. Stop if the keyboard is not released.
5. While paused, add a CPU meter above the wash. Simulate 50% CPU and
   check F1–F6 show the meter while F7–F12 retain the wash. Move the
   wash above the meter, then undo. Save a copy. Confirm that simulation
   blocks Resume. Return to Live and check the overlay on hardware with
   permission. On an isolated test connection, disable updates and confirm
   the CPU meter continues. Disabling a shared source affects other setups.
6. Pause, reopen Weather dashboard in **Library**, select it and restore
   its prior lighting state. Verify a fresh reading and correct rows if
   previously active. Keep a record of any steps that needed help.

## Test a disk visualization on the installed pair

For an uncoached trial, ask someone to build a disk usage meter, try a
different fill, save a copy, reopen it and explain how to stop the command
without losing the setup. Record where they get stuck and whether they can
distinguish a test, simulation, preview and keyboard output. Keep the steps
below out of sight. Agree separately on one test, recurring runs and device
access. Use **Try example data** for a first look without executing anything.

1. Start the matching engine paused. Keep the weather setup. Open **New setup
   → Blank setup → Sources → + Add command → Disk usage**. Expect 44% and
   507.355 GiB in the example. Cancel the native **Run once** review and
   confirm nothing ran. For a real test, review the default system program,
   literal arguments, working directory, identity, timeout and schedule.
   Expect `/bin/df -Pk /System/Volumes/Data` on macOS and system `df -Pk /`
   on Linux. The result describes the filesystem, regardless of folder size.
2. Confirm one test. Select **Space used** and **Available** and save the
   source. Scheduled runs should still be off. Choose **Use field** for
   **Space used**, keep 0–100% and **Add meter** on F1–F12. Simulate
   0%, 50% and 100% for 0, 6 and 12 keys. Return to **Live**. A test
   alone must leave the live meter idle.
3. Review **Allow live runs** for the saved source. Start **live preview**.
   With a fresh reading, expect `floor(12 × clamped percentage / 100)`
   function keys starting at F1. A healthy 3% reading lights none. At
   44% expect F1–F5. Add Available on 1–0 with a suitable GiB range and
   CPU on WASD. Both disk readings should refresh together once a minute.
   Try a simulated change to one. Return to Live and stop live preview.
4. Save a copy, reopen it and confirm the bindings, ranges and colors.
   Verify `state.before-command-signals.json` after the first v5 upgrade.
   Restart the engine. The source should be listed with runs off. Review
   one new test and approval before continuing. Opening a setup cannot
   restore its grant. See [command sources](command-sources.md) for
   relinking, custom readers, permissions and limits.
5. With explicit hardware permission, **Resume lighting**. Record the first
   and last lit legends, Escape, the key after F12 and the unaffected CPU
   meter. Quit Studio through a refresh. Reopen it, unplug and reconnect,
   then sleep and wake. Check that stale values disappear. Record any need
   to reapprove or resume. **Stop live runs** must clear disk output while
   CPU continues. **Pause lighting** must release RGB. Check
   `"$BIN/underglow" control command list` for no running or approved
   sources. Observe another interval and confirm no new disk reading.
   Return to the preserved weather setup paused. Check its connection
   settings before authorizing requests.

To revoke every command from a terminal, use
`"$BIN/underglow" control command stop`. Pause alone can leave a Sources
panel or live preview requesting runs. Only approve programs you trust.
They can access files and the network as your user. Keep local arguments,
paths, raw output and private state out of shared reports.

## Test a weather visualization on the installed pair

**Public APIs only.** Test with non-sensitive data. The engine stores the
request, including coordinates and query parameters, on this computer.
Never enter passwords, tokens or keys. The preset uses public coordinates
for Berlin. Weather data by [Open-Meteo](https://open-meteo.com/) under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

For an independent trial give the tester a blank setup and the goal of
making a weather dashboard and a saved copy. Let them try the starter
and build a second meter from scratch. Record where they need help.
Ask which readings are live, what continues after quitting Studio and
how to stop requests while keeping a CPU meter. Keep the steps below
out of sight until the trial ends. Get separate permission for a public
request, ongoing polling and physical output.

1. Start the matching engine paused. Keep the original setup. Choose
   **New setup → Weather dashboard**. Check location, host, units and the
   15-minute cadence. **Send one request** contacts Open-Meteo once.
   Review temperature, relative humidity and precipitation. Save the
   source with updates off, then **Create weather dashboard**. Confirm
   examples are labelled. Simulate the values in the table below.
2. Add CPU on WASD. **Save as a new copy** and reopen it in **Library**.
   Check the range, display units, colors and keys. Verify the examples
   are gone. Review the host and **Enable live updates**. Return all
   signals to Live. Check the three readings against the same observation
   and compare the active setup with `"$BIN/underglow" control preview`.
   Changing a unit label cannot convert Celsius to Fahrenheit.
3. With physical approval, select the saved copy and confirm **Resume
   lighting**. Compare current values at the engine brightness. Check
   F1 and F12, 1 and 0 and ↑ ← ↓ →. Escape and the key beyond F12
   must stay dark. Quit Studio through a scheduled refresh and reopen it.
   Test unplug and reconnect, sleep and wake, and **Pause lighting**.
   Confirm Wootility can take control.
4. Check loss of connectivity during a refresh. A failed refresh may
   retain a still-fresh sample. At expiry only weather should idle. Check
   CPU, then reconnect and wait for the next allowed refresh. Never
   interpret missing data as a measured zero. For a permanent error
   [repair the connection](api-sources.md#repair-a-connection).
5. **Pause lighting** releases RGB. An open live preview can still
   request updates. **Disable live updates** stops new requests across
   every setup using this connection and clears its readings. Check CPU
   still works. Pause, reselect the original setup and stop the engine
   before switching packages.

| °C | Humidity % | mm per 15 min | F keys / numbers / arrows |
|---:|---:|---:|---:|
| 4.8 | 95 | 0 | 4 / 9 / 0 |
| −12 | 0 | 0.499 | 0 / 0 / 0 |
| 0 | 50 | 0.500 | 3 / 5 / 1 |
| 10 | 99.999 | 1.999 | 6 / 9 / 3 |
| 30 | 100 | 2 | 12 / 10 / 4 |
| 10 | unavailable | 1 | 6 / idle / 2 |

Use ranges −10…30 °C, 0…100% and 0…2 mm. Missing humidity is a fixture
case. Compare live keyboard output with current values only. Record
observations, outage and recovery times, and unexpected requests separately
from simulation results. Omit full URLs, response bodies and personal data.

## API connection builder

Run `make studio-demo`, then **Sources → + Add web API**. Test weather with
example data. Search for humidity and clear the search. Verify that all
three selections persist. Edit the connection, test again, review and save.
Close and reopen Sources. Check that the source starts with updates off,
enable it, then disable it and delete it. The original draft should be intact.

In a blank setup, enable the example weather connection and use **Use field**
and **Add meter** for each of its three fields. Expect 4 of 12 function keys,
9 of 10 number keys and no arrows. Simulate 1 mm to light two arrows. Return
to Live and confirm the arrows clear. Mix in CPU on WASD. Change the
temperature range and verify CPU keeps updating. Disable the source and
check that only its live meters go idle. Remove draft references before
deleting the source.

Repeat with **Sensor example**. Expand `sensors`, choose index 1 and select
the literal key `speed.m/s`. Use a range of −5 to 0 and a unit of m/s.
Expect −3.501 m/s and 3 of 12 function keys. The packaged API smoke check
exercises both examples in the minimum window size.
It also creates the weather starter, saves with example data, enables
the source, saves a copy and reopens the original. Confirm a single stored
connection and an exact `state.before-api-signals.json` backup.
For an optional real request, follow the [connection guide](api-sources.md)
outside simulation.

## Offline numeric signal tests

The [Phase 8.2 harness](api-sources.md) can save API definitions locally
and bind them to v4 meters. The Studio system sample protocol is unchanged.
These checks need neither a network connection nor a keyboard.

```sh
cargo test --locked --test api_sources
cargo test --locked --test setup_edits_cli studio_api_sessions
cargo test --locked --test studio_keyboard studio_api_output
npm --prefix studio test
cargo test --locked --bin underglow -- api_sources:: studio_direct_v4
cargo test --locked --lib meter::numeric
cargo test --locked --test gradient_meter numeric::
cargo test --locked --bin underglow studio_weather_
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml weather_host
```

The [Berlin fixture](../tests/fixtures/open_meteo_current.json) contains
weather data by [Open-Meteo](https://open-meteo.com/), licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). It retains the
current readings and units from the [forecast response](https://api.open-meteo.com/v1/forecast?latitude=52.52&longitude=13.41&current=temperature_2m,relative_humidity_2m,precipitation&timezone=UTC)
for 52.52° N, 13.41° E at 2026-12-21 02:45 UTC. Other metadata was removed.
Additional boundary cases are synthetic.

The recorded 4.8 °C lights F1–F4 on a −10 to 30 °C scale, 95% humidity
lights 1–9, and 0 mm leaves the arrows transparent. A simultaneous 50%
CPU reading lights A and S. The renderer, control preview and Studio host
compare those colors against the same reference frame, including the
visible background. Custom units label values without converting them.
For example, −3.5 °C is stored as −3500 thousandths and lights F1 only.

### Replay the whole-keyboard temperature wash

Run these commands from the repository root to preview the Rust color
scale with the same Berlin recording. This compiles the
[v6 setup](../examples/temperature-wash.json) and feeds it the bundled
temperature and unit offline. It leaves Studio, saved setups and keyboard
lighting untouched.

```sh
cargo test --locked --test color_scale
cargo run --locked --bin underglow -- color-scale-dev --format svg > target/temperature-wash.svg
cargo run --locked --bin underglow -- color-scale-dev --format json --brightness 180
```

Open `target/temperature-wash.svg` to see the 80HE matrix. At 4.8 °C,
all six rows of 17 positions should be teal (`#2FD7CB` at full brightness,
`#21978F` at 180). The renderer tests also check that the four padding
columns per SDK row stay black and a half-full CPU meter covers only
F1–F6 of the wash. Omit `--format` for a terminal preview.

### Verify the Temperature wash starter

Run `cargo test --locked --test studio_keyboard temperature_wash` with
local socket access. The test creates an isolated library, saves a wash,
restarts the engine and resumes with a capture-only RGB SDK. It compares
the entire frame with the control preview, overlays a meter on the same
reading, checks that only one poll ran and disables updates to verify
that both layers clear.

Use `--smoke-test wash` in the Studio simulator with a fresh temporary
`WOOTING_STATE_DIR` and `WOOTING_DEV_SIMULATION=1` on both Studio and
the paused development engine. Keep the window visible. This exercises
the offline starter, Undo, a temperature-only source, relinking, update
approval and saving. It uses the Berlin fixture and leaves lighting paused.

For an opt-in hardware check, follow the
[installed wash trial](#test-a-temperature-wash-on-the-installed-pair).
Record the original setup and brightness first. With Studio closed, verify
that the reading sequence advances after the scheduled interval. The color
can stay the same when the temperature is unchanged. Check Escape, the
function and number rows, modifiers, Space and arrows, then pause the wash
and restore the original setup and lighting state.

### Test custom color stops and a meter overlay

Follow [Color scales in v6](setup-format.md#color-scales-in-v6).
Use a blank draft and simulated CPU. At 600 × 525 the keyboard should stay
visible while you scroll the inspector. Check the following before saving.

- With endpoints at 0 and 100, enter 100 for the middle stop. Expect an
  inline error and the last valid colors. Escape should restore 50.
- Enter 49.125, press Enter and undo. Try the arrow keys on the middle
  handle. Drag it toward either neighbor and check that it cannot cross.
  Reverse the colors, remove a stop and undo each change.
- Convert the entire keyboard to an F1–F12 meter and undo. Verify the
  original colors and target. Add a meter above the background, move
  it down, then restore the overlay with **Move to bottom** on the scale.
- Save a copy and reopen it from **Library**. Confirm both layers use the
  same signal and start live. Simulate the middle stop again and compare
  the colors with the original preview.

The desktop simulator's `--smoke-test scale` mode automates creation,
keyboard editing, validation, conversion, stacking and reopening with RGB
checks. Run it only against a paused development engine with a fresh
temporary `WOOTING_STATE_DIR` and `WOOTING_DEV_SIMULATION=1` for both
processes. It writes a setup copy to that test library. The separate
`api` and `command` workflows use fixtures to check field-driven scales.

### Check a converted scale in Studio

Start with a temperature meter on F1–F12. The offline API WebView smoke
test uses the Berlin recording, the default meter palette, a −10 to 30 °C
range and full brightness. Conversion keeps the meter colors, which differ
from the five-stop preset above.

1. Select the meter and choose **Convert to color scale**. All twelve
   function keys should show one color. Choose **Entire keyboard** and
   check that all 84 named keycaps show `#58CFC8` at 4.8 °C.
2. Select **Simulate**. Check 30 °C (`#FF764B`) and −10 °C (`#4F97FF`).
   Hover or focus a key to inspect its final RGB. Simulation stays local.
3. Choose **Return all to Live**. The fixture should restore the original
   wash. With no ready reading, expect lower layers to show through.
4. Choose **Convert to F1–F12 meter**. Only F1–F4 should light up.
   **Undo** should restore the whole-keyboard scale.

Run `cargo test --locked --manifest-path studio/src-tauri/Cargo.toml scale_tests`
to check the desktop protocol offline, including a full meter and a scale
that continues changing above the meter's range.

## Record a test result

Mark each item pass, fail or untested. Include observed and expected values
and any recovery steps. Keep reports free of personal paths and credentials.

| Check | Evidence to record |
|---|---|
| Build | Package checksum, OS, architecture, SDKs, keyboard, layout, firmware, brightness and fps |
| Independent sources | CPU and RAM readings, battery present or absent, charging on, off and unknown |
| Calibration | At 90% RAM, check two ranges of 0–100% and 80–100% read 90% and 50%. Simulate one while the other stays live. Bind two layers to one source, undo a deletion and clear simulations. |
| Save and activation | Pilot and copy, restart, live readings after clearing simulations, explicit Resume |
| Device | Preview match, close Studio, reconnect, sleep and wake, Pause releases control, pilot restored |
| Commands | Review cancellation, one test, two fields, interval, live and simulated fills, restart, revocation and CPU continuity |
| Performance | Ten minutes each of system, mixed healthy and stalled command loads at 30 and 60 fps. Record frame intervals, missed frames, provider counts, memory change and preview latency. |
| Recovery | Snapshot selected, matching earlier package, active setup and library after rollback |

Compare RAM against the same counters as the engine. On Linux use
`(MemTotal - MemAvailable) / MemTotal` in `/proc/meminfo`. On macOS use
`vm_stat` anonymous minus purgeable plus wired and compressor pages, times
page size, divided by `sysctl -n hw.memsize`. Allow for changes between
samples. Compare battery level and charging with the OS power report.
Repeat on a laptop and a machine without a battery. A VM cannot verify
USB behavior or laptop power transitions.

## Stop, uninstall or roll back

Use `"$BIN/underglow" control pause` then `"$BIN/underglow" control stop`
for a Studio-started engine and quit Studio. If a service was enabled,
disable it explicitly with `"$BIN/underglow-service" disable` first.
Confirm no engine remains before replacing files. Move the Mac app aside
or use `python3 install.py uninstall --apply` from the extracted Linux
archive with the same prefix. User state remains on disk.

For a downgrade, stop live commands and disable API updates while the
engine is still running. Preserve the newer runtime directory separately. For
an 8.6 engine use the pre-command snapshot. Restore the
matching private pre-test backup, or copy the appropriate pre-upgrade snapshot
to `state.json` with permissions 0600 while preserving `connections.json`.
Install the older build and start its engine with `--paused`. Verify the
selected setup and library before resuming. Later edits stay in the newer
backup. Re-enable login only if desired using the installed version's helper.
