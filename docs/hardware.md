# Keyboard hardware and diagnostics

For Studio with a physical 80HE ANSI, start with the [installed system dashboard
checklist](studio-testing.md#test-the-installed-pair). Studio test packages
bundle the SDKs. When running from source, build the RGB SDK below. Use the
Analog SDK for key-travel effects such as Ripples.

## Build the RGB SDK

Underglow loads the official RGB SDK at runtime. Build it from the repository
root using the pinned [Wooting RGB SDK submodule](https://github.com/WootingKb/wooting-rgb-sdk).

The pinned revision (`451f40d`) fixes variable-length multi-report responses.
Older SDK builds can enumerate an 80HE on newer firmware, report
`layout: Unknown` and time out on RGB commands. Rebuild the native library
after updating the submodule.

### macOS

```sh
brew install automake pkg-config hidapi libusb
git submodule update --init --recursive
(cd external/wooting-rgb-sdk/mac && make)
```

### Linux

```sh
# Install your distro packages for pkg-config, gcc, make, and hidapi/hidapi-hidraw headers.
git submodule update --init --recursive
(cd external/wooting-rgb-sdk/linux && make)
```

Linux may also need udev rules or permissions for access to the keyboard's HID
interface.

If SDK discovery fails, pass `--sdk-path` for a foreground command or set
`WOOTING_RGB_SDK_PATH` before starting the engine. For example, on macOS use

```sh
export WOOTING_RGB_SDK_PATH="$PWD/external/wooting-rgb-sdk/mac/libwooting-rgb-sdk.dylib"
```

Use the matching `.so` path on Linux.

## Check the keyboard

Pause lighting in Studio or run `underglow control pause` before opening a
foreground RGB session. Then run these commands from the repository root.

```sh
cargo run -- info
cargo run -- test --brightness 96 --seconds 3
```

## Analog SDK for Ripples

Download and extract the archive for your machine from the
[Analog SDK v0.9.1 release](https://github.com/WootingKb/wooting-analog-sdk/releases/tag/v0.9.1).

| Platform | Archive suffix | Library inside the archive |
| --- | --- | --- |
| Apple Silicon | `aarch64-apple-darwin.tar.gz` | `release/libwooting_analog_sdk_dist.dylib` |
| Intel Mac | `x86_64-apple-darwin.tar.gz` | `release/libwooting_analog_sdk_dist.dylib` |
| Linux x86-64 | `x86_64-unknown-linux-gnu.tar.gz` | `release/libwooting_analog_sdk_dist.so` |

Load the distributable library from the extracted directory. On macOS, follow
the SDK's permission guidance if loading or HID access is blocked. On Linux,
check udev permissions for the keyboard's HID interfaces.

```sh
export WOOTING_ANALOG_SDK_PATH="/absolute/path/to/release/libwooting_analog_sdk_dist.dylib"
cargo run -- toy ripples --palette ocean
# To stop automatically after 20 seconds:
cargo run -- toy ripples --seconds 20 --brightness 180 --fps 30
```

Pass `--analog-sdk-path` to set the path for a single command. Use the matching
`.so` path on Linux.

### Keyboard and input coverage

Ripples, Constellation, Heatmap and Afterimage use a single 80HE ANSI and the
typing block. This includes letters, digits, punctuation, Tab, Caps Lock,
Enter, Backspace, Shift and Space. The light bar has no dedicated mapping. The
public Analog SDK C API lacks v2 physical-position metadata. Validate unusual
firmware remaps and layers on the keyboard. Typing still reaches the focused app.

## Wootility handoff

Wootility handles keyboard configuration. Underglow owns the RGB frame while
active. Pause lighting to release it before editing lighting in Wootility.
Avoid simultaneous writes from competing RGB apps. Foreground commands attempt
to restore lighting and close the SDK on normal exit, Ctrl-C and runtime
errors. Crashes and force-kill can prevent cleanup.

### Hardware findings

Updating the RGB SDK to the pinned revision restored ANSI layout detection
after an earlier timeout persisted with Wootility and its Background Service
stopped. A timed Ripple session was visually confirmed on a macOS 80HE.
Subsequent Comet probes showed stable lighting and visual restoration with
Wootility alone and with its Background Service. Wootility could edit lighting
afterward. In one probe, pressing Mode changed the profile indicator while
Comet continued, and stopping the probe revealed the newly selected profile's
lighting.

These observations cover one macOS setup. Use the Studio checklist to validate
dashboard mapping, reconnect, sleep/wake and handoff on the platforms you test.

## Repeatable coexistence checks

Use `doctor` to check SDK access and cleanup, then observe the keyboard to
verify restoration.

```sh
# Open/check/close RGB, without painting an animation. Analog SDK is not required.
cargo run -- doctor

# Explicit three-second comet probe at low brightness, followed by restore/close.
cargo run -- doctor --probe-rgb --seconds 3 --brightness 48

# Also test the ripple analog backend while the RGB session is open.
# Set WOOTING_ANALOG_SDK_PATH first, or pass --analog-sdk-path.
cargo run -- doctor --probe-rgb --analog --json
```

Opening the RGB SDK initializes a lighting session, and closing it requests
restoration, even without `--probe-rgb`. Pause the engine before running
`doctor`. The optional analog check uses the single-80HE backend and omits
key activity from its report. RGB-only checks require only the RGB SDK.

The report separates enumeration, usable metadata, optional frame writes,
optional analog access, and SDK cleanup acknowledgements. `--json` emits the
report on stdout. Application diagnostics go to stderr. Failure or interruption
exits nonzero, with cleanup attempted before the report. Verify visual
restoration and access separately from SDK reset acknowledgements. SDK calls
may have their own timeout, which can delay interruption. An invalid explicit
`--sdk-path` or `WOOTING_RGB_SDK_PATH` causes the command to fail.

For a coexistence test, repeat the same probe under each condition below.
Start with Wootility idle, then test live lighting edits, App Linking and
profile switches. Manage Wootility and its Background Service manually and
verify which processes are running.

| Scenario | What to observe |
| --- | --- |
| Wootility and Background Service stopped | Baseline communication and restoration |
| Only Wootility running, initially idle | SDK results, stable effect, post-exit editing |
| Only Background Service running | Stable effect; profile switches as a separate case |
| Both running, initially idle | Same checks, then live edits/profile changes separately |
| Ctrl-C during a longer probe | Incomplete probe reported; cleanup acknowledged; normal lighting returns |
| Unplug during a probe, then reconnect | Clear error and cleanup attempt; a fresh command works after reconnect |
| Sleep/wake during a longer probe | Record actual behavior; check recovery and whether pause is respected |

Use `--seconds 30` for interruption/reconnection checks. Do not force a host to
sleep or change profiles without coordinating with the person using it. After
every run, verify both **normal lighting returned** and **Wootility can edit it**.
Run ripples separately to check physical key alignment and document light-bar
behavior.

When comparing results, record OS/architecture, keyboard/firmware, RGB SDK
revision, Wootility version, process state, command/report, and the person's
observations. Repeat on Linux with appropriate HID permissions before claiming
Linux compatibility. Keep the SDK response-size fix in place throughout these
tests.

## Troubleshooting

- `failed to load Wooting RGB SDK`: build the SDK and pass `--sdk-path`, or set `WOOTING_RGB_SDK_PATH`.
- `no Wooting RGB keyboard found`: confirm the keyboard is connected and supported by the RGB SDK.
- No lighting change: try `cargo run -- info`, then a short `test`, and verify OS HID permissions.
- Close/reset warning after an effect: the SDK did not acknowledge `wooting_rgb_close()`. If lighting is not restored, rerun `cargo run -- info`, try a short `test`, or unplug/replug the keyboard.
