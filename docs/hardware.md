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

Studio light-bar output uses the optional `wooting_rgb_set_lightbar` and
`wooting_rgb_reset_lightbar` functions. For local testing, build the SDK fork
and supply the resulting library with `WOOTING_RGB_SDK_PATH` when launching
the engine. The standard RGB SDK continues to support key-only setups.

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

If SDK discovery fails, pass `--sdk-path` when starting the engine or set
`WOOTING_RGB_SDK_PATH` in its environment. For example, on macOS use

```sh
export WOOTING_RGB_SDK_PATH="$PWD/external/wooting-rgb-sdk/mac/libwooting-rgb-sdk.dylib"
```

Use the matching `.so` path on Linux.

## Check the keyboard

Use the Studio keyboard status or run `underglow control status` against
the running engine. To test lighting, select a saved effect in Studio,
resume, then pause to verify that the keyboard returns to its previous
lighting.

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
# Start the engine with this environment, then select Ripples in Studio.
cargo run -- engine
```

For a specific Ripples profile, set `analog_sdk_path` under
`[signal.ripples]`. Use the matching `.so` path on Linux.

### Keyboard and input coverage

Ripples, Constellation, Heatmap and Afterimage use a single 80HE ANSI and the
typing block. This includes letters, digits, punctuation, Tab, Caps Lock,
Enter, Backspace, Shift and Space. The public Analog SDK C API lacks v2
physical-position metadata. Validate unusual firmware remaps and layers on the
keyboard. Typing still reaches the focused app.

## Wootility handoff

Wootility handles keyboard configuration. Underglow owns the RGB frame while
active. Pause lighting to release it before editing lighting in Wootility.
Avoid simultaneous writes from competing RGB apps. The engine attempts to
restore lighting and close the SDK on pause, normal shutdown and runtime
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

Use the [Studio hardware checklist](studio-testing.md#test-the-installed-pair)
for a full run. Resume a low-brightness effect, check the engine status and
watch the keyboard. Pause in Studio after each check and verify normal
lighting returns and Wootility can edit it.

| Scenario | What to observe |
| --- | --- |
| Wootility and Background Service stopped | Baseline communication and restoration |
| Wootility or Background Service running | Stable effect and post-pause editing |
| Unplug and reconnect while lighting is running | Engine status, reconnect, and restoration |
| Sleep and wake while lighting is running | Recovery and whether the previous pause state is respected |

Use a Ripples setup to check physical key alignment. Record the host OS,
firmware, SDK and Wootility versions, engine status, and what you saw.

## Troubleshooting

- `failed to load Wooting RGB SDK`: build the SDK and pass `--sdk-path`, or set `WOOTING_RGB_SDK_PATH`.
- `no Wooting RGB keyboard found`: confirm the keyboard is connected and supported by the RGB SDK.
- No lighting change: check `underglow control status` and verify OS HID permissions.
- Lighting did not restore after pausing: check the engine status for a reset error, then unplug and reconnect the keyboard if needed.
