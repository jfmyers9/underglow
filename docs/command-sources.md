# Local command sources and disk utilization

Studio can open and save v5 setups with local command signals. Select an
existing command meter to simulate a value, edit its range and unit, or change
its gradient and keys. Choose **Off** to clear the simulation. Command meters
stay offline. Disable any enabled command layers before resuming other lighting.

Phase 9.2 provides a developer tool to create the first local disk definition.
The visual connection builder and recurring execution are still pending.
The separate `disk-dev` command renders one frame on a synthetic 80HE ANSI,
then exits. It leaves the installed engine, setup library and lighting alone.

## Save and reopen a disk definition

This example creates an isolated, private development directory. Both macOS
and Linux use the system disk preset described below. Saving checks the
executable and volume metadata without running `df`.

```sh
cargo build --locked --bin underglow
state=$(mktemp -d /tmp/ug-command.XXXXXXXX)
target/debug/underglow command-dev --state-dir "$state" save-disk \
  --expected-revision 0 --operation-id first-disk
target/debug/underglow command-dev --state-dir "$state" list
```

Use the returned `connection_id` in place of `cmd-…`. The following writes
a standalone setup document in the temporary directory. It does not change
the selected setup or connect to a keyboard.

```sh
target/debug/underglow command-dev --state-dir "$state" setup cmd-… > "$state/disk.json"
```

To try it in Studio, start the development engine in that directory with
`WOOTING_STATE_DIR="$state" WOOTING_DEV_SIMULATION=1 target/debug/underglow engine --paused`.
Use the same environment in a second terminal, run
`target/debug/underglow control setup show`, then pass the returned revision to
`target/debug/underglow control setup replace --expected-revision REV < "$state/disk.json"`.
Start Studio with the same environment and load the active setup.
Simulating 50% should light F1–F6. Saving and reopening clears the simulation
and leaves the engine paused. Stop the temporary engine with
`target/debug/underglow control stop` in the same environment.

### Storage contract

- `command-sources.json` lives in the private runtime directory (0700), with
  mode 0600 and a 256 KiB limit. Save up to 32 disk definitions. Each has
  opaque local IDs for the connection, space used and available GiB. The
  store retains the preset, ordered arguments, working directory, environment
  policy, parser version, file identity, SHA-256 digest and volume identity.
  No grant, test output, readings or simulations are saved.
- Retry a lost creation acknowledgement with the same operation ID and
  name to recover the assigned IDs. Use `command-dev --state-dir "$state"
  configure --help` for changes. Supply the latest store and source revisions.
  A rename preserves the execution revision. A timing change increments it.
  Allowed intervals are 10–86,400 seconds and timeouts are 1–10 seconds,
  strictly shorter than the interval. No timer runs in this phase.
- Writers share a directory lock with API settings and cooldowns. They
  recheck revisions, sync a private temporary file, then rename it atomically.
  Unsafe permissions, links, owner mismatches and invalid records stop access.
  [Setup v5 and rollback](setup-format.md#command-signals-in-v5) describe
  the separate setup file and upgrade snapshots.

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
  field is `available_gib_milli = 507355`. The one-shot preview needs no saved setup.

## Regression checks

```sh
cargo test --locked --bin underglow -- command_sources:: studio_direct_v5
cargo test --locked --test setup_edits_cli -- studio_command_storage
cargo test --locked --test disk_command --test managed_connectors --test gradient_meter --test api_sources
```

The lifecycle test compiles the repository's small C fixture with `cc` in a
private temporary directory. Automated checks use fixtures for command output.
Run the live command separately to check the native preset.
