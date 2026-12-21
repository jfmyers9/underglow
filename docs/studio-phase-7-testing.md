# Studio 7.6 local test report

The 0.1.0 candidates are private test builds from the Phase 7.6 working
tree based on `ac64db7`. The prior CPU-only package is also 0.1.0. Use the
checksums to distinguish them. Both tests used isolated homes, paused
engines and blocked SDK paths. No installed application, service, user
library or physical device was part of the automated test.

| Platform | Candidate | SHA-256 |
|---|---|---|
| macOS 27.3, Apple silicon | Underglow-Studio-0.1.0-arm64.dmg | `974ae53081dc7af36c2a5a6cb71493d988880091e9abf8b3494d8655db4af8bc` |
| Ubuntu 24.04.4, aarch64 VM | Underglow-Studio-0.1.0-linux-aarch64.tar.gz | `035128eb110f17d9aa45a5f7aee8ec611489ff1bbbd0a2f27a70723489facf19` |

The Mac app is ad-hoc signed. The Linux test used WebKitGTK under Xvfb
in a six-vCPU, 8 GiB Ubuntu VM on the same Mac. Native SDK inputs came
from the pinned Mac RGB checkout and previous local packages. The
local-test inventories contain 431 macOS and 485 Linux Rust packages
plus four frontend packages each. Source archives cover 44 and 25
missing crate notice texts respectively. Distribution review remains open.

## Installation, readings and recovery

Both platforms passed the installed WebView, dashboard, backup and
shutdown checks. Linux also passed desktop entry validation, reinstall
and uninstall with saved state preserved. After saving the CPU setup
and adding system metrics, the test compared both private snapshots
byte for byte, opened the v2 CPU setup with the prior engine, restored
the original v1 document, then reopened the preserved v3 dashboard and
verified the CPU setup was still in the library.

Each engine provided four distinct live metric IDs. The charging and
level observations shared one sequence and age. In a separate one-second
spot check, the engine and OS counters agreed to the displayed precision.

| Platform | CPU | Physical RAM | Battery |
|---|---:|---:|---|
| macOS | 100.00% | 68.23% | 100%, charged, charging off |
| Ubuntu VM | 0.33% | 6.09% | No system battery, both readings unavailable |

The Mac was under heavy test load. The comparison used Mach CPU ticks,
`vm_stat`, physical memory size and the power report. Ubuntu used
`/proc/stat`, `/proc/meminfo` and the power supply class. These spot
checks cannot establish behavior across sleep or power transitions.

## Preview timing

The WebView first rendered live CPU and RAM. For repeatable masks the
isolated host then supplied CPU at 50%, RAM at 60% and a battery cycle
of 75% charging, 75% off, 75% with unknown status and no battery.
All 20 DOM key masks matched per run. Timing starts when the host
receives the sample batch and ends at acknowledgment after React commit
and two animation callbacks. It includes the return IPC and excludes
provider polling and physical display scanout. The proposed p95 target
is under 250 ms.

| Final package | Concurrent workload | p95 ms | Maximum ms |
|---|---|---:|---:|
| macOS | Tests and benchmarks | 85.3 | 164.2 |
| macOS | Standalone smoke check | 112.4 | 152.0 |
| Ubuntu VM | Tests and benchmarks | 637.2 | 1,294.5 |
| Ubuntu VM | Standalone smoke check | 171.9 | 715.0 |

The standalone runs met the target. **Ubuntu under load missed it.**
Even the standalone VM had a slow outlier. These short runs include
startup and measure the complete WebView round trip. They do not
isolate the cost of the VM, virtual display or application. Repeat on a
physical Linux desktop before signing off on preview performance.

## Engine frame timing

Each platform ran four isolated release engines at once for ten minutes,
with live providers and a timestamping fake RGB library. Builds and
tests ran concurrently on the same host. The capture used the new
deadline scheduler before the shutdown timeout was added. That change
only affects worker teardown, after capture. Commands and definitions
are in the [Studio build guide](../studio/README.md#native-test-packages).

| OS | Setup | fps | Frames | Mean ms | p95 ms | Max ms | Missed slots | Polls CPU / RAM / battery | RSS change KiB |
|---|---|---:|---:|---:|---:|---:|---:|---|---:|
| macOS | CPU | 30 | 17,999 | 33.336 | 34.421 | 79.321 | 2 | 597 / – / – | −1,648 |
| macOS | Dashboard | 30 | 17,999 | 33.336 | 34.432 | 78.509 | 2 | 597 / 299 / 120 | −1,648 |
| macOS | CPU | 60 | 35,981 | 16.676 | 17.873 | 62.229 | 31 | 597 / – / – | −1,712 |
| macOS | Dashboard | 60 | 35,979 | 16.676 | 17.848 | 68.386 | 33 | 597 / 299 / 120 | −1,664 |
| Ubuntu | CPU | 30 | 17,998 | 33.337 | 33.643 | 70.588 | 13 | 599 / – / – | 0 |
| Ubuntu | Dashboard | 30 | 17,998 | 33.338 | 33.648 | 75.321 | 16 | 599 / 299 / 120 | +12 |
| Ubuntu | CPU | 60 | 35,948 | 16.691 | 17.069 | 77.515 | 123 | 599 / – / – | 0 |
| Ubuntu | Dashboard | 60 | 35,960 | 16.685 | 17.089 | 63.327 | 126 | 599 / 299 / 120 | +12 |

Mean intervals stayed near the target periods. There were occasional
long gaps. The missed-slot estimate counts long gaps even if shorter
intervals follow. It can exceed the net frame deficit. Polls are provider
publication sequence differences during continuous demand. Adding RAM
and battery did not increase CPU publications. Battery polls include
unavailable results. RSS is an endpoint difference, so these runs alone
cannot rule out a leak. USB transfer times remain unmeasured.

## Remaining sign-off

Use the [installed pair checklist](studio-testing.md#test-the-installed-pair).
Keep the existing pilot and use a saved copy. A tester still needs to
complete the uncoached workflow. Physical approval is open for live CPU
and RAM changes, battery and charging transitions, Studio exit, reconnect,
sleep and wake, Pause releasing the 80HE, and pilot recovery. Linux on
physical hardware and other CPU architectures remain untested.
