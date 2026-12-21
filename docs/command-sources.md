# Command sources in Underglow Studio

Open **Sources → + Add command** with matching Studio and engine builds.
Use one local command to drive multiple signals and gradient meters. The
editor can simulate values offline, show cached readings or request live
updates. Keyboard output uses the saved setup and approved live sources.

## Build a disk source

1. Choose **Disk usage**. Studio defaults to the Data volume on macOS and the
   root filesystem on Linux. **Choose folder** measures the filesystem that
   contains a directory. Studio does not list its files or calculate folder size.
2. **Try example data** previews 44% used and 507.355 GiB available without
   running a program. To measure your own disk, choose **Run once** and
   inspect the native confirmation. Cancel leaves the command unlaunched.
   The simulator always uses recorded values and labels them as examples.
3. Select **Space used**, **Available**, or both. Change the selection as often
   as needed within five minutes. **Save source** keeps only the selected
   fields and leaves scheduled runs off. Closing a draft discards its test.
4. Choose **Allow live runs** and review the native prompt for the program,
   arguments, selected fields, frequency and saved setups. **Show readings**
   requests updates for the panel. Both fields share one invocation. You
   can skip this step when you only want to simulate readings.
5. Choose **Use field** beside **Space used**, keep the 0–100% range, pick
   **F1–F12** and choose **Add meter**. **Create signal** saves the signal
   in the draft without a layer. Select the signal in Sources to add a meter
   later or relink a missing command field.

## Preview and activate a meter

1. Choose **Start live preview** above the keyboard. It requests readings
   from approved commands used by live meters and inspected signals while
   the editor is visible. Opening a setup only observes cached values.
   A test result never supplies live pixels. The recorded 44% example lights
   F1–F5, with Escape and F6–F12 dark. Your actual fill depends on your disk.
2. Choose **Simulate** and try **50%**. The preview fills six keys.
   **Live** restores the measured reading. Simulations stay in the editor
   even if lighting is already running. **Stop live preview** ends preview
   requests. A fresh cached reading may remain visible with its age.
3. **Save setup** shows the commands and enabled meters. Saving leaves
   lighting paused and permissions unchanged. Missing bindings can be saved.
   To fix one, open its signal in Sources and select **Relink command field**.
   Check the replacement unit and range before confirming.
4. Return all signals to **Live**, then **Resume lighting**. Check the
   programs, intervals and enabled meters. **Review in Sources** takes you
   to any signal that needs a field or approval. Disabled and unused signals
   do not require approval. Confirm to start the saved lighting on the 80HE.
5. Close Studio and the engine continues requesting readings for the keyboard.
   **Pause lighting** releases RGB and ends keyboard demand. **Hide readings**
   and **Stop live preview** end the other requests. Preview demand expires
   after five seconds. Use **Stop live runs** in Sources to immediately revoke
   permission for all clients and clear that command’s meters. Other sources
   continue. After reapproval, pause and resume to reconnect those meters.

Keyboard activation is session-only. Restarting the engine leaves a command
setup paused, even after a crash. Review and approve the source again before
resuming. A metadata rename preserves permission. A changed program, disk
identity or invocation, or a failed run, clears it.

A successful reviewed test is required before allowing live runs. If the
test has expired, choose **Run once** again. Engine restart clears grants.
To change the program, choose **View command details → Duplicate and edit**.
Remove references in drafts and saved setups before deleting a source.

## Configure a custom program

Select **Custom program** and choose an executable or enter its absolute path.
Set the working directory. Add one row for each literal argument, including
any spaces. An empty row passes one empty argument. Studio never splits a
command line. Leave secrets out of arguments and paths. These settings are
stored on this computer and may be visible in process listings.

For a fixed value, choose `/usr/bin/printf`, add one argument `42` and
select **Number**. Choose **Run once**. Inspect the exact invocation before
confirming. A test can change files or use your network with your privileges.
Only run software you trust.

| Output | Selection |
|---|---|
| Number | One signed number with an optional exact suffix such as `%`. Extra text fails the test. |
| Count lines | Count nonblank lines and optionally omit a header. Empty success gives zero. Line contents stay hidden. |
| Table | Choose whitespace or tab separation. Select numeric cells by row and column. Optionally use unique column headers and explicitly show unique first-column names for stable row selection. Positional indexes start at zero. Duplicate headers, duplicate keys and ragged rows fail. |
| JSON | Browse numeric object properties and array indexes. Strings and sensitive branches stay hidden. An object key named `0` is distinct from array position 0. |

The browser shows up to 100 candidates and stores up to 32 selections per
source. Narrow the program output if a field is outside the preview. Changing
the form requires another reviewed test. Test and live values stay out of the
saved definition. Earlier builds that only support the fixed disk preset may
reject the expanded command store. Back it up before downgrading.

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

## Review and inspect live disk readings

Use the private directory and disk setup above. Stop any test engine already
using that directory. In a terminal with `WOOTING_DEV_SIMULATION` and `CI`
unset, start a paused engine. To practice with the recorded 44% sample
instead, set `WOOTING_DEV_SIMULATION=1` on the engine. Check `command.fixture`
in the response before confirming.

```sh
export WOOTING_STATE_DIR="$state"
target/debug/underglow engine --paused --config examples/layers-profile.toml
```

In a second terminal set `WOOTING_STATE_DIR` to the same temporary directory.
Substitute the saved ID for `cmd-…`. Use the current revision from
`setup show` to select the disk setup if needed.

```sh
ug=target/debug/underglow
id=cmd-…
"$ug" control setup show
"$ug" control setup replace --expected-revision REV < "$WOOTING_STATE_DIR/disk.json"
"$ug" control command list
"$ug" control command review "$id" test
```

Inspect the returned program, ordered arguments, volume, environment policy,
working directory, fingerprint, fields, timeout and interval. A review ticket
is single-use and expires in 60 seconds. To run **one test**, use the returned
`command.ticket`. Poll with the returned `command.job` until ready. Use
`control command cancel JOB` to cancel or discard the test.

```sh
"$ug" control command confirm TEST_TICKET
"$ug" control command result JOB
"$ug" control preview
```

The test stays separate from the live cache. The meter should still be
unavailable. Within five minutes of starting a successful test, request
a **new review** for scheduled execution. Inspect it before confirming.

```sh
"$ug" control command review "$id" live
"$ug" control command confirm LIVE_TICKET
```

Approval alone starts nothing. Each explicit read below requests both
fields and renews five seconds of demand. Keep reading every two seconds
to observe a refresh after the default 60 seconds. A normal preview only
reads the cache. Check `preview.meters.meter` for utilization and lit count.
Both fields use thousandths and share a sequence and age. Press Ctrl-C
to end this loop. The grant stays valid until revoked or the engine exits.

```sh
while "$ug" control command read "$id"; do
  "$ug" control preview
  sleep 2
done
```

Stop one source with the first command below, or revoke all grants and
cancel all jobs with the second. The third shuts down this temporary engine.

```sh
"$ug" control command stop "$id"
"$ug" control command stop
"$ug" control stop
```

### Execution and control contract

- The private socket trusts processes running under the same local account.
  The host keeps test handles and confirmation tickets private. The WebView
  can request a native review. It cannot accept the dialog or launch a process
  itself. The developer CLI can still review and confirm saved sources.
- Schema 1 advertises `studio-command-builder-v1`, `command-sources-v1` and
  `studio-readings-v2`. Check `studio-command-activation-v1` before using
  passive reads or resuming command meters. Set `observe_commands: true`
  on v2 requests to observe command publications without scheduling work.
  A command reading with `hardware: true` has active keyboard demand.
  `command-fixtures-v1` identifies recorded data. A v2 request names the
  engine generation and up to 16 distinct system metrics and fields combined.
  Each field key contains `provider` (`command` or `api`), `connection_id`
  and `field_id`. Send one request at a time, at most twice per second while
  visible. V1 retains its API-only field format.
- Reviews bind the engine, selected setup, library, store and exact definition.
  A rename preserves an existing live grant. Execution changes, identity
  mismatches and Stop revoke it. Restart clears every grant. Emergency Stop
  works with stale generation information and an unreadable store.
- Two workers can run at once, including at most one test. Each connection
  has one shared schedule. Starts reserve the next interval even if demand
  expires or a job is cancelled. Hidden previews should stop requesting
  readings. Hardware holds independent demand until pause, release or
  revocation. Pending work is cancelled once all demand has ended.
  Successful values age out at twice the interval. Missing fields stay
  unavailable. Process or parsing failures clear the batch and require a
  successful new test and live approval.
- A review shows local invocation details. List and ordinary status omit
  them. The engine checks the saved digest on the worker before launching
  and rechecks source identity before publishing. No raw output is retained.

### Storage contract

- `command-sources.json` lives in the private runtime directory (0700), with
  mode 0600 and a 256 KiB limit. Save up to 32 definitions. Each has
  opaque local IDs for the connection and its selected fields. The
  store retains the preset, ordered arguments, working directory, environment
  policy, parser version, file identity, SHA-256 digest and volume identity.
  No grant, test output, readings or simulations are saved.
- Retry a lost creation acknowledgement with the same operation ID and
  name to recover the assigned IDs. Use `command-dev --state-dir "$state"
  configure --help` for changes. Supply the latest store and source revisions.
  A rename preserves the execution revision. A timing change increments it.
  Allowed intervals are 10–86,400 seconds and timeouts are 1–10 seconds,
  strictly shorter than the interval.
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

- The engine passes literal arguments to the reviewed executable with null
  stdin and stderr and a cleared environment containing only
  `PATH=/usr/bin:/bin`, `LC_ALL=C` and `LANG=C`. There is no implicit shell.
  Allow up to 64 arguments and 16 KiB total for paths and arguments. Long
  reviews span multiple native panels. Only the last panel can approve a run.
- Executables must be regular, executable, at most 16 MiB, free of set-ID bits
  and protected against group and other writes. The executable and its parent
  directories must be owned by root or the current user. The system preset
  requires root ownership. The worker rechecks the reviewed file identity and
  SHA-256 digest before launch. A folder target must still resolve to the same
  mount and the returned disk record must match it.
- Linux executes via the verified open file through `/proc/self/fd`. The
  descriptor closes on exec, so interpreter scripts may fail. macOS runs
  the reviewed canonical path. A change between the last check and execution
  can evade path-based checks. Dependencies and helpers are not pinned.
  These checks do not sandbox the program.
- A worker enforces a three-second default deadline, 256 KiB total, 4,096 lines and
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

## Installed testing

Follow the [disk trial](studio-testing.md#test-a-disk-visualization-on-the-installed-pair)
for a real keyboard. A desktop or login service can have a different working
environment from a terminal. The disk preset needs the system utility and
the selected mount. Custom programs must work with the minimal environment
above. On Linux check that `/proc/self/fd` is available. If execution fails,
check the native review, mount and permissions before retesting. Keep the
engine unprivileged. Upgrading a program can change its identity and require
a new definition. Never put a password in a command argument.

## Regression checks

```sh
cargo test --locked --bin underglow -- command_sources:: studio_direct_v5
cargo test --locked --test setup_edits_cli -- studio_command_
cargo test --locked --test studio_keyboard -- studio_command_keyboard
cargo test --locked --manifest-path studio/src-tauri/Cargo.toml
npm --prefix studio test
cargo test --locked --test disk_command --test managed_connectors --test gradient_meter --test api_sources
```

The lifecycle test compiles the repository's small C fixture with `cc` in a
private temporary directory. Automated checks use fixtures for command output.
Run the live command separately to check the native preset.
