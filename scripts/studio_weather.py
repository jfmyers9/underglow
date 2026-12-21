"""Exercise Studio's reviewed public weather workflow in an isolated test engine."""
import json
from pathlib import Path
import socket
import time

ROOT = Path(__file__).resolve().parents[1]
HOST = 'api.open-meteo.com'
FIELDS = [('temperature_2m', -10000, 30000), ('relative_humidity_2m', 0, 100000),
          ('precipitation', 0, 2000)]


def request(state, action, **body):
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(6)
        client.connect(str(state / 'control.sock'))
        client.sendall(json.dumps(dict(schema_version=1, action=action, **body)).encode() + b'\n')
        with client.makefile() as stream:
            result = json.loads(stream.readline())
    if not result['ok']:
        raise RuntimeError(f"{action} failed: {result.get('reason') or result.get('error')}")
    return result


def base(state, revision):
    info = request(state, 'studio-info')['studio']
    active = info['active_setup']
    return dict(generation=info['generation'], id=active['id'], revision=active['revision'],
                library_revision=info['library_revision'], source_revision=int(revision))


def wash_document(connection, fields, *, cpu=False, examples=ROOT / 'examples'):
    """Bind the packaged starter by typed path, never by a display label."""
    field, = [f for f in fields if f['path'] == [{'key': 'current'}, {'key': 'temperature_2m'}]]
    if field['unit'] != '°C':
        raise RuntimeError('expected the reviewed Celsius preset')
    doc = json.loads((examples / 'temperature-wash.json').read_text())
    doc['signals'][0].update(connection_id=connection, field_id=field['id'])
    if cpu:
        meter = json.loads((examples / 'cpu-meter.json').read_text())
        doc['signals'].extend(meter['signals'])
        doc['layers'].extend(meter['layers'])
    return doc


def prepare(state, *, live=False, mixed=False, wash=False, examples=ROOT / 'examples'):
    """One builder test with a fixed public preset. A wash saves only temperature."""
    reply = request(state, 'studio-info')
    info = reply['studio']
    offline = 'api-source-fixtures-v1' in info['features']
    if offline != (not live) or reply['status']['state'] != 'paused':
        raise RuntimeError('unexpected transport or lighting mode')

    def api(kind, **kwargs):
        return request(state, 'api', generation=info['generation'], command=dict(kind=kind, **kwargs))['api']

    listing = api('list')
    if listing['sources']:
        raise RuntimeError('expected empty test library')
    form = dict(name='Berlin weather', interval_seconds=900 if live and not wash else 60,
                endpoint=f'https://{HOST}/v1/forecast', weather=True,
                query=[['latitude', '52.52'], ['longitude', '13.41'],
                       ['current', ','.join(k for k, _, _ in FIELDS)], ['timezone', 'UTC'],
                       ['temperature_unit', 'celsius'], ['precipitation_unit', 'mm']])
    ticket = api('test-start', session=dict(editor='package', revision=1), form=form, host=HOST)['ticket']
    deadline = time.monotonic() + 12
    while True:
        page = api('test-result', ticket=ticket, page=0)
        if page['kind'] != 'pending':
            break
        if time.monotonic() >= deadline:
            raise RuntimeError('weather test timed out')
        time.sleep(.05)
    selected = [i for i, node in enumerate(page['nodes']) if node['selectable'] and
                (not wash or (node['path'] == [{'key': 'current'}, {'key': 'temperature_2m'}]
                              and node['unit'] == '°C'))]
    if len(selected) != (1 if wash else 3):
        raise RuntimeError('missing expected weather fields')
    saved = api('save', ticket=ticket, selected=selected, store_revision=listing['store_revision'])
    api('test-cancel', ticket=ticket)
    source, = saved['sources']
    if (source['enabled'] or not source['weather'] or source['host'] != HOST
            or source['interval_seconds'] != form['interval_seconds'] or source['field_count'] != len(selected)):
        raise RuntimeError('unexpected weather configuration or approval')
    identity = source['id']
    fields = api('details', id=identity)['fields']
    doc = (wash_document(identity, fields, cpu=mixed, examples=examples) if wash
           else dashboard_document(identity, fields, mixed))
    guard = dict(id=identity, revision=source['revision'], library_revision=saved['library_revision'])
    enabled = api('enable', guard=guard, host=HOST)
    revision = enabled['store_revision']
    request(state, 'studio-save', expected=base(state, revision), mode='create', document=doc)
    return base(state, revision), page['elapsed_ms']


def dashboard_document(identity, fields, mixed):
    fields = {f['path'][-1]['key']: f for f in fields}
    doc = json.loads((ROOT / 'examples/system-dashboard.json').read_text())
    doc.update(schema_version=4, id='weather', name='Berlin weather')
    doc['signals'] = []
    for layer, (name, low, high) in zip(doc['layers'], FIELDS):
        field = fields[name]
        layer.update(id=name, name=name)
        layer['renderer']['signal_id'] = name
        doc['signals'].append(dict(id=name, name=name, source='api', connection_id=identity,
                                   field_id=field['id'], unit=field['unit'], min_milli=low, max_milli=high))
    if mixed:
        # Keep system providers on disjoint keys alongside all three weather rows.
        original = json.loads((ROOT / 'examples/system-dashboard.json').read_text())
        for signal, layer, keys in zip(original['signals'], original['layers'], ['WASD', 'ZXCV', 'HJKL']):
            layer['target']['keys'] = list(keys)
            doc['signals'].append(signal)
            doc['layers'].append(layer)
    return doc


def wash_frame(value, brightness=180):
    """Independent Celsius reference. The SDK has four padding cells per row."""
    stops = [(-10000, (50, 100, 245)), (0, (34, 211, 238)), (15000, (74, 222, 128)),
             (25000, (245, 158, 11)), (35000, (244, 63, 94))]
    x = min(max(value, stops[0][0]), stops[-1][0])
    for (a, left), (b, right) in zip(stops, stops[1:]):
        if x <= b:
            color = [(l * (b - x) + r * (x - a) + (b - a) // 2) // (b - a)
                     for l, r in zip(left, right)]
            pixel = bytes(channel * brightness // 255 for channel in color)
            return color, (pixel * 17 + bytes(12)) * 6
