# Public API sources

## Connect a source in Studio

Use matching builds of Studio and the engine. Lighting can stay paused.
Opening **Sources** reads local settings and sends no HTTP requests.

1. Choose **Sources → + Add web API**. For **Weather**, name the location,
   review the Berlin coordinates or enter your own, and choose units and
   a refresh interval. **New setup → Weather dashboard** opens the same form
   without replacing your draft.
2. For **Custom API**, enter a public HTTPS URL that returns JSON. A pasted
   query becomes editable rows. The request uses GET. Keep credentials out
   of the URL, path and parameters. Request settings are stored locally.
3. Check the host and choose **Send one request**. **Cancel test** discards
   the result but cannot recall an already sent request. In the development
   simulator, **Test with example data** uses fixed weather or sensor data
   offline. Changing the location does not change the sample.
4. Search field names or expand objects and arrays. Select up to 32 numbers.
   Weather preselects temperature, humidity and 15-minute precipitation when
   available. Text values are hidden. Array positions start at zero and can
   refer to different records if the provider changes the order.
5. Review the fields and choose **Save source** within five minutes of
   starting the test. Editing the request or closing the builder discards
   the test. Studio saves the settings and selected paths with updates off.
   Reopen **Sources** to inspect them or choose **Duplicate and edit**.

**Enable live updates** grants permission for future live use. Review the
host and cadence before confirming. **Disable live updates** revokes that
permission across all setups. Disable an unused source before deleting it.
Enabling an unused source creates no demand. If a running setup already
uses the connection, the affected layers respond to permission changes.

## Temperature wash

Choose **New setup → Temperature wash** to use a saved weather connection.
Studio matches the Open-Meteo preset, the exact path `current.temperature_2m`
and the reported °C or °F unit. It displays the location and cadence before
creating a new draft. **Set up weather** opens the builder with only
temperature preselected after testing. Other fields are optional. A saved
source also offers **Create temperature wash** in its details.

The starter covers the entire 80HE. At −10, 0, 15, 25 and 35 °C it shows
blue, cyan, green, amber and red. The corresponding Fahrenheit positions
are 14, 32, 59, 77 and 95. Edit the stops to change this palette. A meter
over the wash can share the connection and use its own range.

**Try example** uses a local Berlin recording. **Link weather to save**
keeps the draft and lets you replace the example with a saved field.
A fresh response from an enabled source drives the preview. During a
cooldown, **Waiting for weather** shows the estimated time to the next
attempt. Checking the Engine view does not schedule any requests.
Missing readings leave the layer transparent.

## Preview live API signals

Choose a saved source in **Sources**. Enable live updates if you want to
contact the provider. You can also leave updates off and simulate a value.

1. Choose **Use field** beside a saved number. Set a name, display unit
   and minimum and maximum. Enter up to three decimal places. A unit label
   does not convert the provider's number. For Fahrenheit, choose Fahrenheit
   in the weather request before testing and saving.
2. Choose **Add meter** to create a signal and layer together. Alternatively,
   choose **Create signal** to keep a separate signal. To replace the input of
   an existing meter, choose **Linked signal → New signal** in the inspector
   and confirm the replacement. One Undo reverses the combined edit.
3. Change the gradient, targets, range or unit in the editor. The value
   stays visible outside the range. The fill stops at empty or full.
   A missing or stale value leaves the affected meter idle.
4. Choose **Simulate** and drag the slider, type an exact value or choose
   a shortcut. **Live** restores this signal. **Return all to Live** clears
   every simulation. Simulations are private to the draft.

To use the three weather fields together, keep all three selected when
saving the source. Choose **Create weather dashboard** in its details.
This replaces the draft in one undoable edit. If you create the dashboard
immediately after saving with updates off, it uses the test readings as
examples until you return to Live. Test readings never enter the library.

| Field | Suggested range | Keys | Offline example |
| --- | --- | --- | --- |
| Temperature | −10 to 30 °C | F1–F12 | 4.8 °C fills four keys |
| Humidity | 0 to 100% | Number row | 95% fills nine keys |
| Precipitation | 0 to 2 mm per 15 minutes | Arrows | 0 mm fills none. **Try 1 mm** fills two |

The visible editor reads the engine cache up to twice a second. Enabled
meters and the API signal open for inspection request data unless simulated.
All fields from one source share a scheduled request at the configured
interval. Without renewed demand, the lease expires after five seconds.
Closing Studio stops preview demand. Browsing saved fields alone does not
request observations.

## Save, reopen and run

1. Choose **Save setup** and review the connections. Save leaves lighting
   paused. **Save as a new copy** gives the setup a new identity. Copies
   share the same local connections and permissions. Keep the
   [appropriate backup](setup-format.md#studio-storage-and-rollback) for rollback.
   Any color scale requires v6.
2. Open a saved visualization from **Library**. Opening it for inspection
   leaves the keyboard alone. Choose **Select setup** to switch the engine
   to an inactive library entry.
3. Choose **Return all to Live** if any examples or simulations remain.
   Enable the sources required by active layers. Choose **Resume lighting**
   and verify the setup, hosts, refresh intervals and brightness. If another
   client changes the setup, library or sources, reopen the review.
4. The engine now polls and renders without Studio. A temporary outage
   leaves unrelated meters running. **Pause lighting** releases the keyboard
   and persists the pause. Restarting the engine can restore previously
   enabled lighting only while the required approvals still match. The
   simulator always keeps hardware disabled.

## Repair a connection

A missing source or field can be saved for repair. Resume requires each
enabled API layer to resolve to an approved field. Disable the affected
layer to run the rest while repairing it.

- Open **Sources** and choose **Edit shared settings** on the connection.
  Renaming preserves permission. Changing the interval turns updates off
  everywhere until you approve the new cadence.
- For a new endpoint, location or field path, choose **Duplicate and edit**
  or create a new connection. Test and save it. Choose the affected signal
  in **Sources → Your signals → Relink field**. Review the new field and
  confirm. Relinking keeps the range, display unit, gradient and keys.
  Check the units, save the repaired setup and resume when ready.
- Saved setups protect referenced sources from deletion. Relink or remove
  their signals first. Undoing a draft edit leaves source settings intact.

Only public HTTPS APIs are available. Authenticated requests remain
disabled pending packaged credential storage and background access tests.

The engine's `api-dev` command below exercises compiled meters from a
checkout without acquiring the keyboard or starting a background service.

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
  checks default to offline fixtures. Only an explicit local live weather
  check contacts Open-Meteo. Credential probes check service discovery only.
  Authenticated APIs remain disabled pending packaged background access tests.
