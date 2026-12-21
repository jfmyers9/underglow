# Studio 8.6 local API test report

These are private ARM64 test packages built from the Phase 8.6 working
tree based on `956fc5e`. Both report version 0.1.0. Use the checksum to
identify the build. Start with the [installation and rollback guide](studio-testing.md)
and keep a private backup before testing with an existing library.

| Package | SHA-256 |
|---|---|
| macOS 27.3 Apple silicon DMG | `df669f6b0d20ddddd93bae6c87a57a6fed0045354eec93eac6c28316ac4da680` |
| Ubuntu 24.04.4 aarch64 archive | `c3e6beb11d74520474b037723cc6c9a9513c9951461ccf228915bb5226779369` |

The Mac build used the pinned RGB checkout and the prior package's
Analog SDK. The Linux VM used both SDKs from the 7.6 archive with
Ubuntu's runtime libraries. Both used fresh temporary homes. The Mac
check verified the DMG, mounted it read-only, copied the app out and
verified its ad-hoc signature. Ubuntu used WebKitGTK under Xvfb on a
six-vCPU, 8 GiB VM on the same Mac. Installation, desktop validation,
reinstallation and uninstall preserved the setup, API settings and v4
backup. Neither test started a service or used a physical device.

Both verified the packaged notices, including Open-Meteo attribution,
TLS dependencies and four frontend packages. The Rust inventories cover
433 Mac and 487 Linux packages, with source archives for 44 and 25 crates
respectively missing notice texts. Distribution review remains open.
Only public APIs are enabled. Neither isolated session detected a credential
service. No credential was read, written or needed.

## Installed workflow and recovery

- The compact WebView built a weather visualization from scratch and
  through the starter. It selected an array field with a literal dot and
  slash in its name, simulated precipitation, edited a signed range, undid
  a change, revoked updates, deleted a source and relinked a field. The
  synthetic private string stayed out of the browser, command output
  and saved state.
- The saved weather copy and original shared one local connection.
  The v4 migration snapshot matched the prior library byte for byte.
  Both previous 7.6 engines read the restored v3 dashboard. The new
  engines then reopened the preserved v4 copies with unchanged sources.
  Both also restored v1 and v2. macOS used the previous CPU engine for v2.
- With Studio closed, the packaged engine ran the saved copy against a
  capture-only SDK. The complete 378 bytes matched the control preview.
  All three fields shared a publication. Revoking updates cleared weather
  and Pause released the fixture. Setup and API state files were private.

## Live weather

Each platform made one approved public Berlin test and one scheduled
refresh using the packaged engine's Studio protocol. The live test used
a separate temporary library. Both saw **4.8 °C, 94% and 0 mm** and lit
F1–F4, 1–9 and no arrows. Both complete SDK frames matched the preview.
The [Open-Meteo](https://open-meteo.com/) readings are provided under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The recorded
offline fixture has 95% humidity.

| Platform | Builder test | Resume to first ready control preview |
|---|---:|---:|
| macOS | 285 ms | 313 ms |
| Ubuntu VM | 164 ms | 224 ms |

The first column of timings measures engine test start through result
collection. The second includes activation, a new request and polling the
preview every 50 ms. These are single observations. Neither measures
the time to paint in the WebView.

## WebView latency

The isolated host cycled the [six weather cases](studio-testing.md#test-a-weather-visualization-on-the-installed-pair)
four times after reopening the saved setup. Each run also checked 20
system dashboard masks. Timing covers host receipt through React commit,
two animation callbacks and return IPC. The target is p95 below 250 ms.
The loaded runs overlapped benchmarks and other tests.

| Platform and load | System p95 / max ms | Weather p95 / max ms |
|---|---:|---:|
| macOS, loaded | 80.5 / 131.4 | 67.8 / 79.8 |
| Ubuntu VM, loaded | 567.4 / 723.0 | 258.4 / 275.6 |
| Ubuntu VM, loaded repeat | 732.1 / 778.2 | 120.2 / 124.9 |
| Ubuntu VM, standalone | 175.8 / 887.8 | 144.6 / 185.7 |

All masks passed. Both standalone Linux p95 measurements met the target.
The loaded VM exceeded it on both system runs and one weather run.
The standalone system dashboard also had a long outlier. These data
cannot separate VM scheduling, the virtual display and application work.

## Engine frame timing

Six release engines per OS ran together for ten minutes each at 30 and
60 fps with a timestamping fake SDK. The runs overlapped compilation
and package testing. The system dashboard is the baseline. The other
profiles keep the system providers and add three weather meters on a
single connection. See [benchmark instructions](../studio/README.md#native-test-packages).
These runs used the same engine code as the candidates before adding
the sensor fixture's synthetic redaction markers.

| OS | Profile | fps | Frames | Mean ms | p95 ms | Max ms | Missed slots | CPU / RAM / battery publications | Fetches | Mean parse µs | RSS Δ KiB |
|---|---|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| macOS | system-dashboard | 30 | 17,999 | 33.335 | 34.17 | 66.976 | 4 | 598 / 299 / 120 | 0 | – | -1856 |
| macOS | system-dashboard | 60 | 35,952 | 16.689 | 17.58 | 72.288 | 56 | 598 / 299 / 120 | 0 | – | -1856 |
| macOS | healthy | 30 | 18,000 | 33.333 | 34.173 | 61.901 | 2 | 598 / 299 / 120 | 11 | 8.26 | -1776 |
| macOS | healthy | 60 | 35,944 | 16.693 | 17.609 | 50.16 | 67 | 598 / 299 / 120 | 11 | 8.34 | -1856 |
| macOS | stalled | 30 | 18,000 | 33.333 | 34.193 | 61.557 | 3 | 598 / 299 / 120 | 4 | – | -1920 |
| macOS | stalled | 60 | 35,945 | 16.693 | 17.596 | 47.241 | 69 | 598 / 299 / 120 | 4 | – | -1904 |
| Ubuntu | system-dashboard | 30 | 17,984 | 33.364 | 33.647 | 112.663 | 59 | 599 / 299 / 120 | 0 | – | 12 |
| Ubuntu | system-dashboard | 60 | 35,820 | 16.75 | 17 | 104.977 | 290 | 599 / 299 / 120 | 0 | – | 12 |
| Ubuntu | healthy | 30 | 17,966 | 33.397 | 33.662 | 115.62 | 69 | 599 / 299 / 120 | 11 | 8.61 | 16 |
| Ubuntu | healthy | 60 | 35,813 | 16.754 | 17.028 | 141.094 | 273 | 599 / 299 / 120 | 11 | 30.5 | 16 |
| Ubuntu | stalled | 30 | 17,975 | 33.379 | 33.668 | 111.337 | 62 | 599 / 299 / 120 | 4 | – | 12 |
| Ubuntu | stalled | 60 | 35,802 | 16.759 | 16.988 | 113.193 | 297 | 599 / 299 / 120 | 4 | – | 12 |

Each healthy run had one initial fixture fetch during warmup plus ten
scheduled refreshes at 60-second intervals. Each stalled run had four
ten-second timeouts with backoff. Peak concurrent fetches were one per
mixed engine and zero for system-only engines. Parsing covers the small
weather JSON fixture. The offline clock test separately measured four
polls in an hour with two clients at 60 fps and a 15-minute interval.

System publication counts stayed constant across profiles. The VM
reported no battery, so its battery count includes unavailable results.
The 30-second RSS samples showed no sustained growth over this window.
That cannot rule out a longer-term leak. The slowest individual frame
gap was 141 ms in the VM. Missed slots estimate long intervals and
can exceed the net frame deficit. USB transfer time remains unmeasured.

## Open checks

Run the [uncoached trial and 80HE procedure](studio-testing.md#test-a-weather-visualization-on-the-installed-pair)
on a saved copy. Verify real key legends, a full scheduled refresh after
closing Studio, sustained network loss and recovery, sleep and wake,
reconnect, Pause returning control to Wootility and restoring the pilot.
Repeat latency checks on physical Linux, including under load. Other
architectures, live service upgrades, OS credential access, and physical
battery transitions remain unverified. This is a local test build.
