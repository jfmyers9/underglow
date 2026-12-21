# Studio 10.6 local color scale test report

**Both ARM64 packages passed the offline installation, editing, capture and
rollback checks.** These are private test builds based on `d222ed5`. Both
identify as 0.1.0. Match the exact build by checksum and read the
[backup and installation guide](studio-testing.md#before-using-your-existing-library)
before opening a real library.

| Package | SHA-256 |
|---|---|
| macOS 27.3 Apple silicon DMG | `6a111e7e92bbf7cc7b0470c47719f276d2966370d0e95659eba71552ffdee1d2` |
| Ubuntu 24.04.4 aarch64 archive | `693205a141f3bb5aa925d413a489453119aee8c8ca2a717b868dcd09a879320c` |

## Installation and recovery

- The Mac used the pinned RGB checkout and the 9.6 Analog library. The
  harness verified the image and checksum, mounted the DMG read-only,
  copied the app to a temporary Applications directory, ejected the
  image and checked the ad-hoc signature and relocated libraries.
- Ubuntu ran under Xvfb in a six-vCPU, 8 GiB Lima VM on the same Mac.
  Reusing the whole 9.6 library directory exposed conflicting copies
  of `libgcc_s.so.1`. Staging only the two 9.6 SDKs resolved dependencies
  against the current Ubuntu installation. The archive passed checksum,
  desktop entry validation, install, reinstall and uninstall checks.
  The temporary runtime and snapshots survived uninstall.
- Both packages used private test homes. The harness checked for unexpected
  login integration and verified notice hashes and Open-Meteo attribution.
  The inventories contain four frontend packages and 433 Mac or 487 Linux
  Rust packages. Source archives cover 44 Mac and 25 Linux crates without
  packaged license text. Distribution review remains open.
- Each run exercised v1 through v5 before saving a mixed temperature wash
  and disk setup. The private `state.before-color-scales.json` matched the
  v5 library byte for byte. The actual 9.6 engine reopened that snapshot
  paused. The new engine restored the v6 library with the same API, command
  and connector stores. Resume remained blocked without command approval.

## Installed editors and capture

The 600 × 525 WebView checks covered custom stop editing, invalid positions,
keyboard navigation, conversion, undo, layer order, a simulated CPU overlay,
saving a copy and reopening it. The Temperature wash flow tried the
recording, canceled a new draft, saved only temperature, linked the
example, enabled fixture updates, reused the selected connection and
saved the starter.

On restart, the host waited for a real fixture publication before injecting
14 reference temperatures twice. Each frame had to show the expected RGB on
all 84 distinct named keys. The probe includes both clamps, all five stops,
negative values and interpolation above the old meter maximum. Timings
cover host receipt, React commit, two animation callbacks and acknowledgment.
The target is p95 below 250 ms. Entries are p95 / maximum in milliseconds.

| Installed package | 20 system masks | 24 weather masks | 20 disk masks | 28 wash RGB frames |
|---|---:|---:|---:|---:|
| macOS | 99.1 / 151.8 | 63.7 / 64.7 | 59.5 / 59.6 | 92.9 / 104.0 |
| Ubuntu VM, Xvfb software rendering | 90.1 / 112.2 | 110.2 / 115.2 | 94.9 / 116.2 | 180.4 / 295.6 |

The initial Xvfb run got every wash color right but failed timing at
307.8 / 315.3 ms. The WebView reported DRI3 unavailable. The repeat used
`WEBKIT_DISABLE_DMABUF_RENDERER=1` and `WEBKIT_DISABLE_COMPOSITING_MODE=1`
for the test process only. CI uses these flags under Xvfb. Keep standard
settings on physical desktops. The VM result warrants a native Linux test.

With Studio closed, a separate temperature-only fixture at 4.8 °C produced
`#2FD7CB` before brightness and `#21978F` at 180. The independent expected
frame, control preview and capture SDK matched on all 378 bytes, including
102 colored positions and 24 black padding cells. The first confirmed frame
arrived 179 ms after Resume on Mac and 147 ms on Ubuntu, including polling
and capture overhead. Disabling updates cleared the frame. Pause closed
the capture SDK. Neither package accessed a physical keyboard.

## Frame pacing

Run `python3 scripts/studio_benchmark.py --parallel --profiles cpu-meter wash wash-stalled`
after building the release engine. Six engines per host ran with separate
state and timing SDKs. The baseline drives a CPU meter on F1–F12. The
other cases add a whole-keyboard scale with either a healthy Berlin fixture
or a stalled transport. The two-second warmup precedes each 600-second
capture. CPU publications are sequence deltas. Polls include warmup and
shutdown but exclude the builder test. RSS is the final minus initial
resident size. Missed slots are rounded frame gaps minus one, floored at
zero. Both hosts also ran builds and WebViews during the trial.

| Host | Profile | fps | Frames | p95 gap ms | Max gap ms | Missed slots | CPU publications | Polls / timeouts | RSS Δ KiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| macOS | CPU | 30 | 17,995 | 34.375 | 107.526 | 6 | 597 | 0 / 0 | -1,984 |
| macOS | CPU | 60 | 35,968 | 17.834 | 63.596 | 53 | 597 | 0 / 0 | -1,952 |
| macOS | Wash + CPU | 30 | 17,994 | 34.411 | 111.680 | 10 | 597 | 11 / 0 | -1,744 |
| macOS | Wash + CPU | 60 | 35,963 | 17.833 | 95.218 | 53 | 597 | 11 / 0 | -1,840 |
| macOS | Stalled + CPU | 30 | 17,997 | 34.358 | 94.165 | 9 | 597 | 4 / 4 | -1,936 |
| macOS | Stalled + CPU | 60 | 35,964 | 17.840 | 83.605 | 55 | 597 | 4 / 4 | -1,840 |
| Ubuntu VM | CPU | 30 | 17,991 | 33.655 | 146.992 | 14 | 600 | 0 / 0 | 0 |
| Ubuntu VM | CPU | 60 | 35,955 | 16.985 | 142.879 | 65 | 600 | 0 / 0 | 0 |
| Ubuntu VM | Wash + CPU | 30 | 17,992 | 33.660 | 127.398 | 15 | 599 | 11 / 0 | 4 |
| Ubuntu VM | Wash + CPU | 60 | 35,964 | 16.979 | 140.228 | 52 | 599 | 11 / 0 | 0 |
| Ubuntu VM | Stalled + CPU | 30 | 17,992 | 33.651 | 134.830 | 13 | 599 | 4 / 4 | 0 |
| Ubuntu VM | Stalled + CPU | 60 | 35,959 | 17.007 | 135.428 | 61 | 599 | 4 / 4 | 0 |

Across all same-host comparisons, adding the wash changed the p95 frame
gap by at most 0.036 ms. Each healthy run started eleven fetches including
the initial observation and the refresh at the ten-minute boundary. Each
stalled run timed out four times with backoff. No run had more than one
fetch in flight. CPU updates continued at about one per second. Resident
memory ended within 4 KiB of baseline or lower.

The Mac 60 fps maximum rose from 63.6 to 95.2 ms with healthy weather,
while the number of missed slots stayed at 53. Ubuntu had gaps up to
147 ms even with only the meter. These concurrent trials do not isolate
the cause of individual stalls. Repeat on physical hardware without
concurrent builds before drawing conclusions about worst-case latency.

## Regression coverage

On macOS, 779 engine, companion and integration tests passed with five
ignored. All 35 Studio host tests and 28 frontend tests passed. The
packaging suite passed 129 checks with three skips. Formatting, Clippy
and the production frontend build passed.

Local reproductions of the CI package job with synthetic SDKs passed on
both platforms, including cold launch, save, Resume and Pause. Wash p95 /
maximum was 101.6 / 120.3 ms on Mac and 121.1 / 138.4 ms on Ubuntu.
The short timing matrix also covered system, healthy and stalled dashboard
and command profiles. The CI entry point rejected the live wash option
before opening a package.

The simulated clock replays ten minutes at both rates with two clients,
three fields, two layers and palette changes every five seconds. Each
run made ten fetches. The renderer read the shared publication once per
frame. Separate tests cover stale expiry, retries, cooldown, paused and
unapproved commands, failure during upgrade, inactive scales, removing
the last scale and v4 directly to v6.

## Live, hardware and usability checks

The packaged checks used the [recorded Berlin observation](studio-testing.md#replay-the-whole-keyboard-temperature-wash).
The optional `--live-wash` probe remains pending separate permission.
It uses the fixed public Berlin preset for a single connection test and
two scheduled readings one minute apart with a capture-only SDK. Verify
that sequence 1 advances to 2 even if the temperature stays constant.

The earlier 10.5 development engine drove a physical 80HE at brightness
180 through two Berlin readings of 5.7 °C a minute apart with Studio
closed. It reported teal output and restored Weather dashboard. That
exercise used a separate development library.

Use the [installed wash trial](studio-testing.md#test-a-temperature-wash-on-the-installed-pair)
for the independent first-use session and physical checks. Still needed
are an uncoached tester, physical confirmation of the whole board and CPU
overlay, refresh with Studio closed, reconnect, sleep and wake, Pause,
handoff and recovery of the original dashboard on the packaged builds.
Repeat on physical Linux under load. Other architectures, login-service
upgrades, notarization and public distribution remain outside this test.
