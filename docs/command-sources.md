# Disk utilization preview

Phase 9.1 adds a developer command to the Rust engine. It renders one frame on
a synthetic 80HE ANSI, then exits. It leaves the installed engine, setup library
and physical lighting alone. Studio editing, saved command sources, recurring
execution and hardware activation are later phases.

## Try a recorded reading

From the repository root, run the following for an offline preview.

```sh
cargo run --locked --bin underglow -- disk-dev --fixture macos-data --format svg > disk.svg
```

Open `disk.svg`. Escape stays dark. F1–F5 light up and F6–F12 stay dark.
The full ramp runs from blue through amber to red. The meter lights
`floor(12 × clamped percentage / 100)` keys. At 3% even F1 stays dark.

| Fixture | Recorded invocation with C locale | Used | Available | Lit keys |
| --- | --- | ---: | ---: | --- |
| `macos-data` | `/bin/df -Pk /System/Volumes/Data` | 44% | 507.355 GiB | F1–F5 |
| `macos-root` | `/bin/df -Pk /` | 3% | 507.355 GiB | None |
| `linux-root` | `/usr/bin/df -Pk /` | 12% | 12.721 GiB | F1 |

[Recorded outputs](../tests/fixtures/commands/) use synthetic device names.
The macOS rows reproduce the original Phase 9 measurements. The Linux row
comes from an Ubuntu 24.04 arm64 VM with GNU coreutils 9.4. The standalone
macOS scalar fixture records `/usr/bin/getconf _NPROCESSORS_ONLN` returning
`12`. Only a unit test consumes it. Malformed examples live beside the reader tests.

## Take one live reading

```sh
cargo run --locked --bin underglow -- disk-dev --live
```

The default output is ANSI. Use `--format svg` to redirect a keyboard preview
to a file or `--format json` to inspect the mount, sample, lit count and raw
row-major RGB frame. The frame includes all SDK padding, 6 rows by 21 columns.
F1–F12 occupy row 0, columns 1–12. The summary for ANSI and SVG goes to stderr.

The Mac preset measures the Data volume. Measuring the root volume can give a
very different percentage on the same Mac. Linux measures the root filesystem.
There is no folder scan or fallback to a parent mount. Either `--live` or a
fixture must be explicit. Live runs are disabled when `CI` or
`WOOTING_DEV_SIMULATION` is set.

## Execution boundary

- The engine accepts only the built-in preset. There is no shell, editable
  argv, generic spawn operation or WebView access. It uses the literal
  arguments shown above, working directory `/`, null stdin and stderr, and
  a cleared environment containing only `PATH=/usr/bin:/bin`, `LC_ALL=C`
  and `LANG=C`.
- The resolved executable must be regular, executable, root-owned and free
  of set-ID bits. It and its ancestors must be root-owned and deny group and
  other writes. The worker compares the open file's device, inode and change
  time with the path before launch and after collection. It checks the target
  directory's device and inode across the run and requires the exact mount in
  the returned row.
- Linux selects `/usr/bin/df`, falling back to `/bin/df` when absent. It
  executes via the open file's `/proc/self/fd` entry and fails closed if that
  fails. macOS launches the fixed system path `/bin/df`. Its metadata checks
  cannot eliminate a privileged swap and restore between checks. Neither
  strategy pins shared libraries or provides a sandbox. Rust's executable
  descriptor closes at exec. An unrelated descriptor explicitly inherited
  without close-on-exec could still be present. Revisit descriptor isolation,
  content identity and native consent before allowing custom executables.
- A worker enforces a three-second deadline, 256 KiB total, 4,096 lines and
  16 KiB per line. Success requires both exit code zero and EOF. Ctrl-C,
  timeout and excess output discard the sample. The worker signals the owned
  process group before reaping its leader, including on natural exit when a
  descendant might hold stdout open. The CLI allows 250 ms for cleanup after
  cancellation or timeout and drops late results. Detached descendants, stuck
  kernel operations and abrupt engine death can defeat cleanup.
- The reader requires a C-locale 1,024-byte block header and one unambiguous
  record. It takes the reported percentage directly and converts available
  KiB to GiB with one integer rounding step, ties away from zero. A dash
  marks only that field unavailable. An invalid record rejects the batch.
  Raw output and diagnostics stay out of the preview and logs.
- One in-memory `FieldBatch` carries `used_percent` and `available_gib`.
  The normal compiled gradient meter uses signed thousandths and clamps only
  the visual fill. A 44% sample is `meter.value_milli = 44000` and the second
  field is `available_gib_milli = 507355`. No setup schema changes are required.

## Regression checks

```sh
cargo test --locked --bin underglow -- command_sources::
cargo test --locked --test disk_command --test managed_connectors --test gradient_meter --test api_sources
```

The lifecycle test compiles the repository's small C fixture with `cc` in a
private temporary directory. Automated checks use fixtures for command output.
Run the live command separately to check the native preset.
