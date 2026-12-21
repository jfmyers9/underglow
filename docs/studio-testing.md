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

Use matching Studio and engine builds for live RAM and battery readings.
The CPU meter still works with older CPU-only engines.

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
   and unaffected keys. On a laptop compare the indicator with the OS
   charging state, including when power is connected but charging has stopped.
   Check a missing keyboard, retry, unplug and reconnect.
   Quit Studio and verify the lighting continues. Reopen Studio and pause,
   or use `"$BIN/underglow" control pause`. Verify Wootility regains control.
   Stop testing if release fails. Record OS, CPU architecture, SDK versions,
   keyboard layout, firmware, brightness, steps and any preview differences.
6. Compare idle CPU and frame timing at 30 and 60 fps over ten minutes with
   the meter enabled and disabled. Keep the same background and brightness.
   Record measurements separately for each supported machine.

## Stop, uninstall or roll back

Use `"$BIN/underglow" control pause` then `"$BIN/underglow" control stop`
for a Studio-started engine and quit Studio. If a service was enabled,
disable it explicitly with `"$BIN/underglow-service" disable` first.
Confirm no engine remains before replacing files. Move the Mac app aside
or use `python3 install.py uninstall --apply` from the extracted Linux
archive with the same prefix. User state remains on disk.

To downgrade, preserve the newer runtime directory separately. Restore the
matching private pre-test backup, or copy the appropriate pre-upgrade snapshot
to `state.json` with permissions 0600 while preserving `connections.json`.
Install the older build and start its engine with `--paused`. Verify the
selected setup and library before resuming. Later edits stay in the newer
backup. Re-enable login only if desired using the installed version's helper.
