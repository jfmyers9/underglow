# Studio 9.6 local command test report

Both ARM64 packages built from the Phase 9.6 working tree based on
`d782301`. Both still identify as 0.1.0. These are private test builds.
Use the checksum to identify the exact package. See the
[installation and disk trial guide](studio-testing.md#test-a-disk-visualization-on-the-installed-pair)
before using a real library or keyboard.

| Package | SHA-256 |
|---|---|
| macOS 27.3 Apple silicon DMG | `05bd57720e94369cd2903df08fb842f8a08e9f3101fda2fb5f5d83efe0617db0` |
| Ubuntu 24.04.4 aarch64 archive | `0e79f87b826fcc36177c4e8a1dc6488c50e1d545b5cb4ff4ef3940b47bccd09f` |

## Live disk results

Each installed test copy ran exactly one authorized test of the default
disk preset and one scheduled reading after Resume. The harness checked
the invocation before confirming each review. It used a fresh temporary
library, a capture-only RGB SDK, no Analog SDK and no network sources.
Each pair of readings agreed. These are single observations.

| Platform | Used | Available | F1–F12 | Number row | Test | Resume to preview |
|---|---:|---:|---|---|---:|---:|
| macOS Data | 47% | 484.472 GiB | F1–F5 | 1–4 | 52 ms | 60 ms |
| Ubuntu root | 19% | 27.678 GiB | F1–F2 | None | 37 ms | 52 ms |

The first row scales 0–100%, the second 0–1,000 GiB. The Ubuntu
available-space meter was healthy and below the threshold for one key.
The two fields shared sequence 1 and the same age. All 378 RGB bytes
matched the control preview, including the dark Escape key, column 13
and SDK padding. The harness calculated the expected coordinates
independently. Stop cleared both meters while lighting remained active.
Pause closed the capture SDK. Timing includes protocol round trips and
polling every 25 ms. These measurements include work outside the child
process and exclude WebView painting and USB transfers.

## Installation, recovery and safety

- The Mac DMG used the pinned RGB checkout and the previous 8.6 Analog
  SDK. The test verified the checksum and image, mounted it read-only,
  copied the app into a temporary Applications folder and checked the
  ad-hoc signature and library paths. The display was asleep, so the Mac
  used `--engine-only`. The installed Mac WebView remains unverified.
- Ubuntu ran under Xvfb in an isolated six-vCPU, 8 GiB VM on the same
  Mac. It used the 8.6 SDKs with Ubuntu runtime libraries. The archive
  passed checksum and desktop validation. Install, reinstall and uninstall
  preserved the temporary library, definitions and upgrade snapshots.
  Neither platform installed a login service or accessed a physical keyboard.
- Both checked notice hashes, command guidance and weather attribution.
  Inventories included four frontend packages and 433 Mac or 487 Linux
  Rust packages. The archives cover crates without packaged notice text
  (44 Mac, 25 Linux). Distribution review remains open.
- Both exercised v1 through v4, then upgraded a weather library to v5.
  The pre-command snapshot matched the v4 file byte for byte. The actual
  8.6 engines reopened it with the same weather setup and API approval.
  Restoring v5 preserved the command, API and connector stores. Setup,
  command definition and snapshot files were private (0600).
- The recorded 44% and 507.355 GiB filled F1–F5 and 1–5. The builder
  test left the source disabled. Missing approval and a stale source
  revision blocked activation. The saved library remained disabled
  during output. After an offline reapproval and engine shutdown during
  output, an ordinary restart had to stay paused with no test receipt,
  grant, worker, keyboard demand or fresh SDK access.
- macOS passed 759 Rust tests (5 ignored), 24 Studio host tests,
  19 frontend tests and 125 packaging tests (3 skipped). Formatting and
  Clippy passed. The short offline benchmark matrix covered system,
  healthy and stalled API, and healthy and stalled command profiles on
  both platforms. The Linux fixture package also passed the cold-launch
  Studio, save, Resume and Pause flow.

## WebView

On Ubuntu, the installed 600 × 525 editor built a disk source, selected
two fields, approved simulated runs, added a meter, started preview,
simulated 50%, returned to Live, saved and selected the setup, checked
both readings, revoked runs and added a custom JSON meter. Review
confirmation was automated only for fixtures. The simulator checked
two cycles of ten fills, including 8.333% → zero keys, 8.334% → one,
99.999% → eleven and 101% → twelve.

Timings run from host receipt through React commit, two animation
callbacks and acknowledgment. Target p95 is below 250 ms. Figures in
the table are p95 / maximum in milliseconds.

| Ubuntu run | 20 system masks | 24 weather masks | 20 disk masks |
|---|---:|---:|---:|
| Installed during benchmark | 169.9 / 895.1 | 89.1 / 92.9 | 63.2 / 64.1 |
| Installed repeat | 150.9 / 857.1 | 107.6 / 107.6 | 77.3 / 85.0 |
| Installed restart check | 342.5 / 934.3 | 105.4 / 107.6 | 71.7 / 91.0 |
| Separate synthetic SDK build | 973.4 / 1,061.2 | 107.4 / 111.1 | 61.6 / 68.4 |

The earlier loaded Linux development WebView passed all disk masks but
measured 429.7 ms p95 and 494.9 ms maximum. The system dashboard also
missed the target in the restart check and the synthetic build. Repeat under load on a physical
Linux desktop before drawing conclusions about interactive latency.

## Ten-minute release engine runs

Run `python3 scripts/studio_benchmark.py --parallel --profiles system-dashboard command command-stalled`
after a release build. Each host runs six isolated engines. All use the
capture-only SDK. Mixed profiles combine CPU, memory and battery with
three healthy recorded weather fields and two fields on a single disk
schedule. The stall affects only the command worker. Each mixed engine
tests the builder once before measurement. Worker timings include
scheduling and parsing the recorded disk sample. No native process starts
in these benchmarks.

The first Mac run included a 421-second sleep gap. The table uses a
second run with idle system sleep inhibited for the benchmark process.
The Ubuntu VM ran alongside the original Mac tests and builds.

| Host | Profile | fps | Frames | p95 gap ms | Max gap ms | Missed slots | CPU / RAM / battery publications | Disk starts | RSS Δ KiB |
|---|---|---:|---:|---:|---:|---:|---|---:|---:|
| macOS | System | 30 | 18,000 | 34.493 | 51.639 | 1 | 597 / 299 / 120 | 0 | -1,152 |
| macOS | System | 60 | 35,951 | 17.804 | 44.314 | 56 | 597 / 299 / 120 | 0 | -1,200 |
| macOS | Mixed | 30 | 18,000 | 34.523 | 47.952 | 0 | 595 / 298 / 119 | 10 | -1,408 |
| macOS | Mixed | 60 | 35,956 | 17.768 | 46.611 | 48 | 595 / 298 / 119 | 10 | -1,184 |
| macOS | Stalled | 30 | 17,999 | 34.568 | 49.357 | 0 | 595 / 298 / 119 | 1 | -1,216 |
| macOS | Stalled | 60 | 35,964 | 17.746 | 59.844 | 41 | 595 / 298 / 119 | 1 | -1,248 |
| Ubuntu VM | System | 30 | 17,944 | 33.663 | 259.641 | 83 | 599 / 299 / 120 | 0 | 12 |
| Ubuntu VM | System | 60 | 35,811 | 17.042 | 243.144 | 317 | 599 / 299 / 120 | 0 | 12 |
| Ubuntu VM | Mixed | 30 | 17,946 | 33.674 | 261.952 | 86 | 597 / 298 / 119 | 10 | 16 |
| Ubuntu VM | Mixed | 60 | 35,801 | 17.047 | 260.555 | 344 | 597 / 298 / 119 | 10 | 16 |
| Ubuntu VM | Stalled | 30 | 17,947 | 33.669 | 264.975 | 80 | 597 / 298 / 119 | 1 | 20 |
| Ubuntu VM | Stalled | 60 | 35,788 | 17.040 | 263.852 | 326 | 597 / 298 / 119 | 1 | 20 |

Each healthy source started **ten scheduled workers** in 600 seconds,
with a peak of one. The longest healthy worker took 27.71 ms on macOS
and 0.43 ms on Ubuntu. The recorded reader took at most 79.4 µs and
34.9 µs respectively. Stalled workers timed out in 3.001–3.006 seconds
and never retried. System samples continued. Each mixed run counted
11 weather fetches through the final snapshot and shutdown, with at most
one outstanding. A separate scheduler test covered two clients requesting
two fields at 60 fps over ten simulated minutes.

Disk profiles measure frames from Resume and begin sampling provider
counts and resident memory two seconds later. The system baseline starts
after warmup. Ubuntu had no battery and published unavailable readings.
Missed slots come from rounding gaps to frame periods and subtracting
one. They can exceed the net deficit. The VM showed gaps up to 265 ms
even with similar p95 times across all three profiles. The host sleep
and concurrent builds limit comparisons between machines.

## Remaining hands-on checks

Run the [uncoached trial and 80HE checklist](studio-testing.md#test-a-disk-visualization-on-the-installed-pair)
on a copy. Exercise the Mac WebView with a visible window and both
platforms' native review dialogs. Check physical legends, a refresh
with Studio closed, unplug and reconnect, sleep and wake, permission
revocation, handoff to Wootility and return to the weather dashboard.
Repeat on physical Linux under load. No independent tester, physical
keyboard, service upgrade or other CPU architecture was tested here.
