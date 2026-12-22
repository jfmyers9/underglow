# Underglow roadmap

## Product direction

Underglow Studio makes a Wooting keyboard a dashboard for live readings. The
first experience is the **System dashboard**. It maps CPU to F1–F12, physical
RAM to 1–0, and battery level to the arrows. A user can preview it without a
keyboard, simulate a reading, change the keys or gradient, save a setup and
explicitly enable it on an 80HE ANSI.

The same workflow should carry from system readings to other numeric sources.
Weather is the first public API example. Custom JSON endpoints let users choose
their own fields and set their meter ranges, units and placement. The native
companion and CLI continue to support effects, key-reactive lighting, automation
and engine controls. Wootility handles firmware, key bindings, actuation and
onboard profiles.

## Where Studio stands today

- **System dashboard.** Studio can display CPU, RAM, battery level and charging
  independently. The starter has three meters, with charging available as an
  optional indicator. Each named signal can be simulated while the others stay
  live. A system without a battery can still run CPU and RAM meters.
- **Public APIs.** Studio can test a public HTTPS JSON endpoint, select numeric
  fields and use them in live or simulated meters. Live polling requires
  explicit opt-in. Multiple fields from one connection share a request, and a
  saved copy can reuse that connection.
- **Saved setups and output.** The engine owns the setup library, live readings
  and keyboard session. Studio edits a private draft and simulations stay in
  the editor. A successful Studio save leaves lighting paused. Resuming uses
  the selected setup and live readings. Closing Studio leaves the engine
  running, and pausing releases the RGB session.
- **Test builds.** Local ARM64 packages on macOS and an Ubuntu VM exercised the
  installed editor, setup persistence and rollback. The weather tests compared
  rendered frames against a capture-only SDK. The loaded Linux VM exceeded
  some latency targets. See the
  [system dashboard results](studio-phase-7-testing.md) and
  [API dashboard results](studio-phase-8-testing.md).
- **Command sources.** Studio can build, test and approve a disk preset or a
  custom program with numeric, line count, table or JSON output. Use live or
  simulated readings in a v5 draft and resume approved meters on the keyboard.
  Preview and keyboard output share a schedule. Restart clears grants and
  leaves command lighting paused.
  [Command builder](command-sources.md) · [Installed command tests](studio-phase-9-testing.md)
- **MCP setup editing.** Codex can preview changes to a saved system meter
  and save a copy to the Studio library through the local stdio server.
  Claude Code connected to the server. Its signed-in edit and save trial is
  still open. [MCP workflow and acceptance checks](cli.md#edit-lighting-setups-through-mcp)

## Priorities and acceptance

**Phase 10.8.** Studio supports gradient meters, color scales,
[threshold indicators](../studio/README.md#add-a-disk-alert-on-escape)
and [signal pulses](../studio/README.md#make-the-arrows-breathe-with-battery-level).
The macOS 80HE trial confirmed live weather, CPU and a green battery pulse
together. Keep the remaining package and lifecycle checks on the test plan.

**Phase 11.6 · Conditional layers.** Studio supports [All or Any](../studio/README.md#match-several-conditions)
rules and a [Battery status starter](../studio/README.md#add-battery-status-to-the-arrows).
[Try a state](../studio/README.md#try-a-battery-state) changes both battery
readings together. The inspector reports each comparison and explains
hidden layers. The [Mac 80HE trial](studio-phase-11-testing.md#mac-80he-follow-up)
confirmed that the idle arrows reveal the wash while the CPU meter moves.
Keep charging transitions, low-battery colors, hardware recovery, physical
Linux and first-use checks on the [test plan](studio-testing.md#battery-status-trial).

**Phase 12.5 · My visualizations.** Studio can [group adjacent layers](../studio/README.md#group-layers-and-change-their-target)
and [link numeric conditions](../studio/README.md#link-a-battery-cutoff).
Changing a cutoff updates every linked condition in one edit. The
[Rust v10 format](setup-format.md#layer-groups-in-v10) preserves flat setups
until you group their layers. [Battery status](../studio/README.md#add-battery-status-to-the-arrows)
now starts grouped with critical and warning controls. Existing matching
layers can be upgraded in place. [Save a group](../studio/README.md#reuse-a-visualization-in-another-setup)
and insert independent copies in other setups. Package, performance and
hardware trials are next in the [six-step plan](studio-phase-12-design.md#implementation-sequence).

### 1. Make the system dashboard easy to try and run

Run the [first-use trial](studio-testing.md#first-use-trial) and lead with the
[System dashboard starter](../studio/README.md#try-the-system-dashboard). Check
whether someone can open the starter, change a meter, simulate a low battery,
save and reopen a copy, and explain what will reach the keyboard. Confirm the
preview communicates missing or stale readings and how to return to Live.

On an actual 80HE ANSI, verify legend-to-meter alignment, changes in load and
battery state, and handoff back to Wootility. Check unplug/reconnect and
sleep/wake, including that a paused engine stays paused. Record OS,
architecture, firmware and SDK versions with the observations. Earlier
[ripple and Comet probes](hardware.md#hardware-findings) document handoff on one
macOS setup. The dashboard has its own
[physical test procedure](studio-testing.md#test-the-installed-pair).

### 2. Validate the weather and custom API workflow

Check that a first-time user can make a weather dashboard, add a meter from a
selected field, reopen a saved copy and predict when the next request will
happen. Verify that revoking updates or losing the network affects only the
relevant meters, and that a fresh sample restores them. On hardware, watch a
scheduled refresh after closing Studio and compare output against current
readings. [Weather dashboard checklist](studio-testing.md#test-a-weather-visualization-on-the-installed-pair)

### 3. Validate packages on the platforms we intend to support

Start with the tested macOS and Ubuntu targets and verify installation,
upgrade, rollback and removal on clean machines. Keep user setups and
connections through upgrades. Login startup remains opt-in and respects
persisted pause. Before public distribution, finish SDK and license review,
select minimum supported OS versions, and complete macOS signing and
notarization. Publish platform support based on package and physical keyboard
results. [Local test package guide](studio-testing.md) · [Release requirements](install.md)

## Engine and compatibility

Studio, the native companion, the CLI, and MCP use one local engine. The
engine owns the keyboard session. On pause or shutdown, it attempts to
restore the keyboard's normal lighting and reports release failures.
[Engine behavior](engine.md) · [Hardware diagnostics](hardware.md)

The engine validates versioned setups and saves them atomically. Keep legacy
TOML profiles and Wooting Signals installations usable through documented
migration and rollback paths. The engine stores API connections and local command
definitions separately from the setups that reference them. [Setup format and rollback](setup-format.md#studio-storage-and-rollback)
· [Installation compatibility](install.md#rename-compatibility)

Additional keyboard models and layouts,
multi-keyboard operation and automatic Wootility handoff are longer-term work.
The [ideas catalog](ideas.md) collects older effect ideas.
