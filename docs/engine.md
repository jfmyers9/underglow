# Persistent engine and local controls

The engine owns one RGB session and every mode/input lifecycle. CLI and GUI
clients use the same versioned, user-private Unix socket; no TCP server runs.

```sh
# Foreground engine. A fresh state starts PAUSED, without loading either SDK.
underglow engine
# In another terminal:
underglow control status
underglow control select --preset ripples
underglow control settings --brightness 180 --palette ocean --fps 30
underglow control settings --ripple-base-color 002040 --ripple-color 78ffff
underglow control resume
underglow control pause
underglow control select --preset comet
underglow control settings --speed 100 --fps 30
underglow control resume
underglow control stop
```

Available built-ins: ripples, comet, rainbow, breath, matrix, focus-cockpit,
aurora, embers, tide, orbit, prism, radar, constellation, heatmap, afterimage.
Comet, rainbow, breath, matrix and the six new decorative effects use elapsed-time animation. Root TOML `speed`
and CLI `--speed` are percentages (10–400, default 100); `fps` only controls their
render frequency. At 100%, Matrix moves 7.5 rows/second, Comet 12 keys/second,
rainbow cycles in 30 seconds and breath in 6 seconds. Frames interpolate between
logical animation steps. Live FPS/speed updates do not reset animation phase,
reopen the SDK, or replay commands. Speed persists with the other visual settings.
It also applies to static effects in profiles/scenes; it does not alter ripple
physics, reactive fading/cooling, provider polling, notification lifetimes, or Focus timers. Other status
pulse animations still use their existing timing.

Older configs without `speed` use 100%. Explicit FPS values are preserved, but
no longer act as speed controls for decorative effects. To slow one down, lower
Speed rather than FPS; 50% takes twice as long. Foreground `effect`, `rainbow`,
`signal run`, and `preview effect` accept `--speed`; `preview effect --fps`
samples deterministic frames at `tick / fps` seconds without opening an SDK.

Constellation, Heatmap, and Afterimage use the same single-keyboard 80HE ANSI
typing-key mapping as Ripples. Their input SDK can be overridden with
`analog_sdk_path` under `[signal.reactive]` or `[sources.reactive]`. Only one
analog-input source may exist in a multi-source profile, including mixed modes.
Changing brightness/palette/FPS does not reopen input; pause or mode replacement
clears activity. No activity state is persisted. Hardware-free example profiles
live at `examples/{constellation,heatmap,afterimage}.toml`; use `run --preview`.

For the ripple mode, the optional RGB hex colors keep idle keys lit and blend
pressure-driven waves toward the ripple color. Global brightness scales both.
`control settings --ripple-palette` restores the original black background and
palette-based waves. Color edits persist and update live without restarting the
effect or replaying commands; they are restricted to a single ripple source.
In TOML, use RGB arrays under `[signal.ripples]` or `[sources.ripples]`, as shown
in `examples/ripples.toml`. Omitted colors retain legacy behavior.

For CI or another trusted configuration, use
`control select --config /absolute/path/profile.toml`. Selecting while paused
does not start providers. Selecting while active applies immediately; imported
command presets can execute local commands. Review them first. Settings updates
do not restart the current mode or rerun its command.

## State and ownership

These paths and `WOOTING_*` environment variables intentionally keep their
pre-Underglow names. Reusing the same state and lock files preserves existing
settings and prevents an older Wooting Signals engine and Underglow from writing
to the keyboard simultaneously. Do not rename or delete live lock files.

- macOS: `~/Library/Application Support/wooting-signals/runtime`.
- Linux: `$XDG_STATE_HOME/wooting-signals`, falling back to
  `~/.local/state/wooting-signals`.
- `WOOTING_STATE_DIR` overrides the default directory/lock namespace. Use the
  same value for all app processes. `engine/control --state-dir` changes the
  state/socket location, not the default per-user ownership locks.
- Directory mode 0700, socket/state mode 0600. Keep it on a local filesystem
  with advisory locking and atomic rename support. Avoid very long paths:
  Unix socket address lengths are OS-limited.
- One engine per user/namespace. Foreground hardware commands refuse while the
  engine owns hardware. Pausing releases both SDK resources and the hardware
  lock, so foreground diagnostics can run. These locks cannot arbitrate with
  Wootility, other users, or third-party RGB writers.
- Explicit pause/stop persists disabled state. Closing a client does not stop
  the engine. SIGINT/SIGTERM/SIGHUP restore/release but retain enabled intent for
  the next service start. Force-kill cannot guarantee physical restoration.

`state.json` stores a versioned snapshot of the selected TOML and enabled intent.
Input configs are never rewritten. New selections/settings validate before
changing the current mode, then save through a private temporary file, fsync,
and atomic rename. Invalid configs leave the last valid snapshot/runtime intact.
A valid selection whose hardware cannot open remains selected in an error state;
it is not silently rolled back or reported as active. A pause releases hardware
even if disk persistence fails, and reports that failure—disable login startup
until saving works again.

`engine --config PATH` only seeds a previously uninitialized state directory.
Saved settings win on restart. Configuration snapshots are limited to 256 KiB;
socket messages to 1 MiB. Keep tokens in environment references, not TOML.

`engine --paused` preserves the selection and visual settings but overrides saved
enabled intent and persists a paused startup. The development watcher uses this
for engine replacements so rebuilding cannot replay commands or retake hardware.

## Recovery and command safety

SDK/input failures close both resources, report the error, and retry after
1, 2, 4, 8, and 16 seconds. After five retries, explicit resume is required.
If releasing an active session also fails, automatic retries stop rather than
fighting an uncertain device owner; inspect the error before explicitly resuming.
Thirty seconds of stable rendering resets the retry budget. Pause cancels
pending retries. The same path handles a device returning after disconnection;
physical reconnect/sleep behavior still needs platform validation.

For [Studio command meters](command-sources.md#preview-and-activate-a-meter),
Resume checks every enabled command field against its session approval and
the reviewed store revision before opening RGB. The keyboard and visible
previews share one schedule per source. A failed SDK session releases
keyboard demand and requires a manual resume. Restart clears approvals
and leaves command lighting paused. Regular preview requests read only
the latest cached publication.

Presets containing command-pulse (including notification sources) never retry
automatically and always load paused after a process restart: a build/deploy
must not be replayed just because USB failed. Explicit resume authorizes a new run.
Finite modes pause on completion. The engine does not auto-detect Wootility.

GitHub, market, and sports polling run outside the render/control loop, with a
shared limit of four in-flight jobs and no unbounded queue. Pausing cancels new
work and discards results immediately. A request already in flight may finish
under its existing timeout; it keeps its capacity slot until exit. GitHub checks
cancellation between chained requests. Construction and previews start no jobs.
Native SDK calls remain synchronous and may delay interruption until they return.
The GUI keeps its own event loop responsive and reports controller timeouts.
No keyboard presses or travel buffers are logged.

## Protocol

CLI controls emit JSON on stdout and nonzero exit status on failure:
`{ "ok": true, "error": null, "status": { ... } }`.
Status includes schema_version, state (paused/active/retrying/error), enabled,
mode, brightness, palette, fps, speed, last_error, and retry_attempt. Error text can be
present while paused when release/persistence failed; check it before assuming
restoration succeeded.

One newline-delimited JSON request per socket connection:
`{"schema_version":1,"action":"status"}`. Actions are status, pause, resume,
stop, select (config text), and settings (brightness/palette/fps/speed and ripple colors). Unknown
versions/actions/settings are rejected. Same-user access is trusted local
control, including configured command execution. Do not expose this socket over
a network or place it in a shared directory.

See [notifications](notifications.md), [installation](install.md), and
[GUI](gui.md). Automated engine tests use fake native SDKs, not actual HID devices.
