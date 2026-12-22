# Underglow

Underglow Studio turns a Wooting keyboard into a live dashboard. Start with CPU
usage on the function row, RAM usage on the number row, and battery level on
the arrow keys. Choose your own keys and colors, simulate readings in the
editor, then save the setup and run it on the keyboard.

Studio is in local testing on macOS and Linux. The physical dashboard workflow
targets the **Wooting 80HE ANSI**. Wootility handles firmware, key bindings,
actuation and onboard profiles.

## Try the system dashboard without a keyboard

Install [Studio's build prerequisites](studio/README.md#run-from-the-repository-root),
then run these commands from the repository root.

```sh
npm --prefix studio ci
make studio-demo
```

1. In Studio, choose **New setup → System dashboard**. CPU fills **F1–F12**,
   RAM fills **1–0**, and battery level fills **↑ ← ↓ →**.
2. Select the CPU meter and set **Simulate** to **50%**. Six function keys
   light in the preview while RAM and battery continue to show live readings
   when available. Try changing the gradient or the target keys. If your
   computer has no battery, you can still simulate a charge level.
3. Choose **Save setup → Save and select**. Reopen the setup from **Library**.
   Saving keeps lighting paused, and reopening starts with live readings.

The demo disables SDK access and deletes its temporary library when you close
it. The [Studio guide](studio/README.md) covers editing meters, adding a
charging indicator, [making the arrows breathe with battery level](studio/README.md#make-the-arrows-breathe-with-battery-level), and using a persistent library.

## Run the dashboard on your keyboard

Use a matching Studio and engine build. Follow the [local test package guide](docs/studio-testing.md)
to install a macOS or Linux test package. For a source checkout, [build the
RGB SDK](docs/hardware.md#build-the-rgb-sdk) and run `make studio`.

1. Open Studio and choose **Start engine** if it is offline. A fresh engine
   starts paused.
2. Create the **System dashboard** in this session, save and select it, then
   choose **Return all to Live** if any signals are simulated.
3. On the connected 80HE ANSI, confirm **Resume lighting** and check for
   **Lighting active**. Closing Studio leaves the engine running.
4. Choose **Pause lighting** to release the keyboard back to Wootility.

The [physical test checklist](docs/studio-testing.md#test-the-installed-pair)
covers key alignment, reconnect and lighting handoff. The macOS and Linux
[package tests](docs/studio-phase-8-testing.md) used a capture-only SDK for
output checks. Physical dashboard validation is ongoing.

## Add weather or another public API

Choose **New setup → Temperature wash** for a whole-keyboard color scale.
Try the offline Berlin recording or select a saved temperature field,
edit the five colors and add a CPU meter above the wash. See the
[installed trial](docs/studio-testing.md#test-a-temperature-wash-on-the-installed-pair)
and [macOS and Linux test results](docs/studio-phase-10-testing.md).

Choose **New setup → Weather dashboard** to map temperature, humidity and
precipitation to keys. For a custom source, use **Sources → + Add web API** to
test a public HTTPS endpoint and select numeric JSON fields. The demo offers
offline examples. Outside the demo, **Enable live updates** lets the engine
fetch fresh readings for setups using that source. See the [public API guide](docs/api-sources.md)
for previewing, saving and managing connections.

For a disk meter, start with a blank setup and choose **Sources → + Add
command → Disk usage**. Try the recorded example, then review a one-time
test before saving the fields. Scheduled runs require separate approval.
To keep the CPU meter, add a [disk alert on Escape](studio/README.md#add-a-disk-alert-on-escape)
above it. The temperature wash shows through until disk usage reaches 80%.
See the [installed disk trial](docs/studio-testing.md#test-a-disk-visualization-on-the-installed-pair).

## Guides

- [Studio editing, saving and packaging](studio/README.md)
- [CLI commands, effects and TOML profiles](docs/cli.md), including [MCP setup editing](docs/cli.md#edit-lighting-setups-through-mcp)
- [Command builder, disk usage and reviewed live readings](docs/command-sources.md)
- [RGB and Analog SDKs, keyboard diagnostics and Wootility handoff](docs/hardware.md)
- [Native companion controller](docs/gui.md) and [persistent engine controls](docs/engine.md)
- [Installation and upgrades](docs/install.md) for existing Underglow or Wooting Signals users
- [Studio development workflow](docs/dev.md#studio-development) and [project roadmap](docs/roadmap.md)

Underglow is an independent project, formerly named Wooting Signals. Existing
state paths and packaged compatibility aliases are documented in the
[upgrade guide](docs/install.md#rename-compatibility).
