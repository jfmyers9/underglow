# Public API sources in Phase 8.2

Use the engine's `api-dev` command from a checkout. It exercises the same
compiled meters as Studio without acquiring the keyboard or starting a
background service. The visual connection builder is planned for Phase 8.3.
Only public, unauthenticated HTTPS GET requests are supported.

## Try the offline example

Run these commands in one shell. The disposable directory keeps this test
separate from your Studio library. The fixture uses an array and a property
whose name includes a dot and a slash.

```sh
cargo build --locked --bin underglow
state=$(mktemp -d)
engine=target/debug/underglow
"$engine" api-dev --state-dir "$state" review examples/api-series.json
"$engine" api-dev --state-dir "$state" --fixture tests/fixtures/api-series.json \
  test examples/api-series.json --send-to example.org --save-at 0
"$engine" api-dev --state-dir "$state" list
```

The first JSON line from Test is a short-lived browser preview. The selected
second sensor reads −3.5005 m/s and rounds to −3501 thousandths. The second
line shows store revision 1, source revision 1, a generated `connection_id`
and the generated `field_ids` in selection order. Saving leaves polling off.
Use that connection ID below. Keep `--fixture` on the watch command to
stay offline.

```sh
id='paste the connection_id here'
"$engine" api-dev --state-dir "$state" enable "$id" 1 --host example.org
"$engine" api-dev --state-dir "$state" --fixture tests/fixtures/api-series.json \
  watch "$id" --host example.org --seconds 2
"$engine" api-dev --state-dir "$state" disable "$id" 2
```

A successful watch advances from a null sequence to 1. Add
`--setup path/to/setup.json` to watch a [v4 setup](setup-format.md#api-signals-in-v4)
using those IDs. The harness reports filled key counts in enabled layer
order. It polls only the named connection, only for the duration of the
command, and only when a layer requests it. Without a setup, watch itself
requests the source. The [integration test](../tests/api_sources.rs)
builds a four-key meter with bounds −5 and 0 m/s and checks that one key
lights. It also exercises revision conflicts and disable.

## Try Berlin weather with a real request

Review [the example request](../examples/api-weather.json) first. This
noncommercial demo sends the public Berlin coordinates 52.52, 13.41 to
`api.open-meteo.com`. It never uses the computer's location. Weather data by
[Open-Meteo](https://open-meteo.com/), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The engine rounds measurements to thousandths and converts them into key
counts. Check the [provider's terms](https://open-meteo.com/en/terms)
before using the service in another context.

```sh
weather=$(mktemp -d)
target/debug/underglow api-dev --state-dir "$weather" review examples/api-weather.json
```

Only the next command sends a request. Omit `--save-at 0` to inspect the
response without creating a source. An explicit test never starts polling.

```sh
target/debug/underglow api-dev --state-dir "$weather" \
  test examples/api-weather.json --send-to api.open-meteo.com --save-at 0
```

To try scheduled updates, use the returned connection ID and review the
900-second interval. Enabling approves that revision. Watch requests the
first reading immediately if due. A 12-second watch ends before a second
scheduled request. The three fields share one receipt.

```sh
id='paste the weather connection_id here'
target/debug/underglow api-dev --state-dir "$weather" enable "$id" 1 --host api.open-meteo.com
target/debug/underglow api-dev --state-dir "$weather" watch "$id" --host api.open-meteo.com --seconds 12
target/debug/underglow api-dev --state-dir "$weather" disable "$id" 2
```

Temperature, humidity and precipitation use the provider's current units.
Precipitation is an amount per 900-second interval. An unexpected interval
invalidates that field. The weather adapter checks UTC offset and observation
time separately from receipt age. A historical weather sample can be browsed
in a test but cannot serve as current weather.

## Source and polling rules

- Supply a canonical HTTPS endpoint and separate `query` pairs. Never enter
  credentials or personal secrets. Detection of credential-like query names
  cannot identify every embedded secret. The client checks all DNS answers,
  opens a direct connection to a checked address on port 443, verifies TLS
  for the hostname, and refuses redirects. See the [OWASP destination validation
  guidance](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html)
  and [IPv4](https://www.iana.org/assignments/iana-ipv4-special-registry/) and
  [IPv6](https://www.iana.org/assignments/iana-ipv6-special-registry/) special-use registries.
- Use `{"key":"0"}` for a literal object property and `{"index":0}` for
  the first array element. Array positions can change meaning when records
  reorder. A missing path, nonnumeric value or unit mismatch clears only
  its field. Test shows up to 100 nodes and 128 KiB, hides string values
  and sensitive subtrees, and reports truncation. The parser rejects
  duplicate keys, depth over 16, more than 4,096 nodes and bodies over 512 KiB.
- Keep the directory private (0700). The separate 0600 `api-sources.json`
  stores settings including query parameters, up to 32 sources and 32
  fields per source, within 256 KiB. `api-cooldowns.json` stores admission
  times for live HTTP work. Neither file stores bodies or samples.
  Malformed stores are left untouched. Use a new `operation_id` for a new
  connection. Repeating a successful create with the same operation and
  settings returns the existing IDs without sending another request.
- `--save-at` compares the store revision. Subsequent commands compare
  the source revision. `rename ID REVISION NAME` preserves approval.
  `interval ID REVISION SECONDS` accepts 60–86400 and revokes approval.
  For a new endpoint or path, create a new connection and relink explicitly.
- Live readers share one five-second demand lease. The process allows four
  background HTTP workers. The request deadline is ten seconds. A slow
  system resolver may retain a worker permit past the deadline. Late results
  cannot publish. Transient failures back off. Server cooldowns apply to
  explicit tests too. Permanent failures stop that watch's automatic retries.
  Correct and retest the source before starting another watch.
- Real HTTP is disabled in CI and in the development simulator. Package
  smoke checks use a fixture and report credential service discovery only.
  Authenticated APIs remain disabled pending packaged background access tests.
