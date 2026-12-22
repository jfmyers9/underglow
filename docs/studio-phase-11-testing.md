# Phase 11.6 · Battery status package tests

These private ARM64 builds use `0b883eb` plus the Phase 11.6 changes.
Read the [upgrade and rollback instructions](studio-testing.md#before-using-your-existing-library)
before opening a real library. The [Battery status trial](studio-testing.md#battery-status-trial)
takes a tester from a paused starter through simulation, save and hardware checks.

| Package | SHA-256 |
|---|---|
| macOS 27.3 Apple silicon DMG | `2c48a02be13806decb7dd4ee37abaa93004cc10399127f854b505d861495d4d8` |
| Ubuntu 24.04 aarch64 archive | `d411ab0b76f8eabb665b8a05d849fc2842d885d9f8b7037559a8edc12a6d9441` |

The RGB libraries came from pinned SDK `4b6ab3a`. Packaging now checks
for light bar set and reset exports. The Analog libraries came from
the 10.8 Mac and 10.6 Linux test packages. Keep these builds private.
The Mac signature is ad hoc and dependency license review remains open.

## What was tested

- The Mac harness verified and mounted the DMG read-only, copied Studio
  into a temporary Applications directory and checked the relocated bundle.
  Ubuntu ran in a six-vCPU, 8 GiB Lima VM on the Mac with Xvfb and software
  rendering. The archive check covers install, desktop entry validation,
  reinstall and uninstall. Both use disposable homes, fixture weather and
  commands, and capture-only RGB output.
- The packaged WebView exercises Show when, All/Any, replacing a pulse,
  undo, save, reopen, missing inputs, hidden-layer explanations and light
  bar targeting. It switches between 10% charging, 10% off, 15% off, 30%
  off and missing both five times. Each measurement runs from a preset
  click through a paint opportunity with the expected four arrow colors
  or background and all three Low battery verdicts. Steady preview makes
  the pulse color deterministic. These local UI timings exclude sensor
  polling and hardware latency. The p95 limit is 250 ms.
- After restart the Mac reported 100% with charging off. Ubuntu had no
  battery and returned two unavailable readings. Both cases correctly
  left every arrow and all other cells dark. The harness compares live
  samples, active layers, the preview and a subsequent 378-byte SDK frame.
  Pause must release the SDK.
- The rollback check crosses v6 → v8 → v9. The pre-threshold and pre-pulse
  snapshots must preserve the v6 library, and the pre-conditions snapshot
  must preserve v8. The check requires mode 0600 and byte equality.
  It reopens the v8 pulse with the previous Mac package or an Ubuntu
  engine built from `f925a59`, then reopens the v9 starter in the current
  engine. The command, API and connection stores must stay byte-identical.
- The local Studio CI test selection passed 42 frontend and 9 Python tests
  per OS, plus 223 Rust tests on macOS and 222 on Linux. The extra Mac
  test checks the internal battery charging flag. This includes the
  [20,002-pair sweep and composition cases](../tests/signal_conditions.rs).
  Both desktop builds passed formatting and Clippy with warnings denied.

### Packaged preset timing

| WebView | Transitions | p95 | Longest |
|---|---:|---:|---:|
| macOS | 25 | 41 ms | 58 ms |
| Ubuntu under Xvfb | 25 | 40 ms | 42 ms |

Both complete package runs passed, including shutdown and rollback. Earlier
runs caught a duplicate declaration in the timing probe and an expectation
that omitted selection and layer defaults would survive serialization.
CI now checks the embedded scripts for syntax errors. The harness accounts
for the explicit defaults on the wire and still requires byte-exact backups.

## Release engine timing

Run the [package harness](../studio/README.md#native-test-packages) with
`--previous-v8-bin` pointing to the previous package's binary directory.
Build the current release engine, then run the comparison from the repo root.

```sh
cargo build --locked --release --features gui --bins
python3 scripts/studio_benchmark.py --parallel --seconds 180 \
  --profiles battery-pulse battery-context conditions-max
```

Each OS ran six parallel engines after a two-second warmup. Other build
or package checks overlapped these runs. The gap is measured between
capture SDK updates. Missed slots are estimated by rounding gaps to
frame periods. CPU is process time as a percentage of one core. RSS
is sampled every 30 seconds. The delta is final minus initial RSS in KiB.

| OS | Workload | fps | Frames | p95 ms | Max ms | Missed | CPU % | Initial KiB | Δ KiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Mac | v8 pulse | 30 | 5400 | 33.938 | 67.116 | 2 | 1.08 | 8960 | -992 |
| Mac | v8 pulse | 60 | 10794 | 17.358 | 50.033 | 8 | 1.61 | 9008 | -880 |
| Mac | v9 starter | 30 | 5399 | 33.938 | 66.808 | 3 | 1.07 | 9408 | -960 |
| Mac | v9 starter | 60 | 10795 | 17.338 | 50.081 | 7 | 1.81 | 9344 | -1216 |
| Mac | Maximum | 30 | 5399 | 33.961 | 66.910 | 3 | 1.44 | 19936 | -5552 |
| Mac | Maximum | 60 | 10795 | 17.465 | 50.520 | 7 | 2.32 | 18960 | -5872 |
| Ubuntu | v8 pulse | 30 | 5400 | 33.497 | 53.814 | 1 | 0.75 | 7544 | 0 |
| Ubuntu | v8 pulse | 60 | 10799 | 16.884 | 36.613 | 4 | 0.82 | 7520 | 0 |
| Ubuntu | v9 starter | 30 | 5400 | 33.499 | 52.483 | 1 | 0.71 | 7560 | 0 |
| Ubuntu | v9 starter | 60 | 10800 | 16.843 | 32.223 | 3 | 0.83 | 7624 | 0 |
| Ubuntu | Maximum | 30 | 5400 | 33.647 | 42.916 | 0 | 1.55 | 13192 | +12 |
| Ubuntu | Maximum | 60 | 10799 | 16.970 | 36.770 | 4 | 2.16 | 13212 | +12 |

Both battery workloads published level 36 times in each run. The starter
also published charging 36 times. These include unavailable publications
on Ubuntu. The starter remained idle in both environments. The maximum
case kept all 64 pulses active with eight conditions each and 16 signal
IDs sharing CPU and memory providers. Those workers published 179 and
89 times respectively in each run. There were no command starts or HTTP
requests. Occasional gaps reached several frame periods even on the
baseline. Recheck on a quiet host for sustained animation or power testing.

## Mac 80HE follow-up

The installed build from `6bb717f` used a new copy of Temperature wash + CPU
with the three Battery status layers in place of the continuous pulse.
The original setup and source definitions were preserved. At 100% with
charging off, all three rules failed as expected. Across 60 sampled
engine frames, the four arrows matched the 3.8 °C weather wash and the
CPU meter lit one to three keys starting at F1. The tester confirmed steady
teal arrows and a moving meter on the physical 80HE. The new copy stayed
active. This is the v9 use case for [Phase 12](studio-phase-12-design.md).

## Remaining trials

- Observe a first-time user creating the indicator, predicting the 15% and
  30% boundaries, editing and undoing a threshold and returning to Live.
  Check keyboard navigation, reduced motion and hide/show recovery.
- With permission, check natural charging transitions and low-battery
  colors on an 80HE, including hue, cadence and background. Verify USB
  reconnect, sleep/wake, Studio closed, Pause and reopening the original.
  Avoid deliberately discharging the battery.
- Repeat on a Linux laptop with a battery and real USB permissions. This
  VM cannot verify battery hardware, a physical display or USB output.
  Other architectures and distributions require their own builds and tests.
