"""Reviewed disk preset for isolated Studio package and performance tests."""
import json
import platform
import time

from studio_weather import ROOT, request


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def command(state, generation, kind, **args):
    return request(state, 'command-sources', generation=generation,
                   command=dict(kind=kind, **args))['command']


def base(state, source_revision=None):
    info = request(state, 'studio-info')['studio']
    active = info['active_setup']
    return dict(generation=info['generation'], id=active['id'], revision=active['revision'],
                library_revision=info['library_revision'], command_revision=info['command_revision'],
                source_revision=source_revision)


def expect_blocked(state, expected, reason='source_unavailable'):
    try:
        request(state, 'studio-resume', expected=expected)
    except RuntimeError as exc:
        if str(exc) == 'studio-resume failed: ' + reason:
            return
        raise
    raise RuntimeError('unguarded command activation')


def wait_for(read, pending):
    deadline = time.monotonic() + 8
    while True:
        result = read()
        if result.get('state') != pending:
            return result
        require(time.monotonic() < deadline, 'disk operation timed out')
        time.sleep(.025)


def prepare(state, *, live=False, weather=None):
    """Test once and approve. Only an explicit subsequent Resume creates demand."""
    info = request(state, 'studio-info')
    features = info['studio']['features']
    generation = info['studio']['generation']
    require(info['status']['state'] == 'paused' and
            ('command-fixtures-v1' in features) == (not live) and
            {'studio-command-builder-v1', 'studio-command-activation-v1',
             'studio-readings-v2'} <= set(features), 'unexpected command engine')

    def run(kind, **args):
        return command(state, generation, kind, **args)

    def build(kind, **args):
        return run('build', request=dict(kind=kind, **args))

    listing = run('list')
    require(listing['fixture'] == (not live) and not listing['sources'], 'expected fresh command store')
    form = dict(name='Disk utilization', program='', args=[], working_dir='/',
                interval_seconds=60, timeout_seconds=3, format=dict(kind='disk'))
    token = build('review', form=form, revision=listing['revision'])['token']
    test = wait_for(lambda: build('prepared', token=token), 'pending')
    mac = platform.system() == 'Darwin'
    preset = dict(program='/bin/df' if mac or not live else '/usr/bin/df',
                  args=['-Pk', '/System/Volumes/Data' if mac else '/'], working_dir='/',
                  environment='minimal-c-v1', interval_seconds=60, timeout_seconds=3,
                  reader='df-posix-k-v1', format=dict(kind='disk'), fixture=not live, mount=None)
    require(test['purpose'] == 'test' and all(test[k] == v for k, v in preset.items()),
            'refusing unexpected test invocation')
    start = time.monotonic()
    job = run('confirm', ticket=test['ticket'])['job']
    sample = wait_for(lambda: run('result', job=job), 'running')
    elapsed = round(1000 * (time.monotonic() - start))
    require(sample['state'] == 'ready' and sample['fixture'] == (not live),
            'disk test failed: ' + str(sample.get('reason')))
    if not live:
        require((sample['used_percent_milli'], sample['available_gib_milli']) == (44000, 507355),
                'unexpected disk fixture')
    identity = build('save', job=job, selected=[0, 1])['saved']
    source, = run('list')['sources']
    require(source['tested'] and not source['approved'] and not source['running'],
            'test did not leave the source disabled')
    fields = {f['selector']: f for f in source['fields']}
    template = json.loads((ROOT / 'examples/system-dashboard.json').read_text())
    doc = request(state, 'setup-show')['setup']['document'] if weather else dict(groups={}, signals=[], layers=[])
    doc.update(schema_version=5, id='disk-dashboard', revision=0, name='Disk dashboard')
    keys = []
    for index, (selector, maximum) in enumerate([('used_percent', 100000), ('available_gib', 1000000)]):
        field = fields[selector]
        key = dict(connection_id=identity, field_id=field['field_id'])
        keys.append(dict(provider='command', **key))
        doc['signals'].append(dict(id=selector, name=selector, source='command', **key,
                                   min_milli=0, max_milli=maximum, unit=field['unit']))
        layer = template['layers'][index]
        layer.update(id=selector, name=selector)
        layer['renderer']['signal_id'] = selector
        if weather:
            layer['target']['keys'] = list(('QERTYUIOP', 'BNM')[index])
        doc['layers'].append(layer)
    revision = weather['source_revision'] if weather else None
    request(state, 'studio-save', expected=base(state, revision), mode='create', document=doc)
    expected = base(state, revision)
    # Negative activation probes run only with the recording runner.
    if not live:
        expect_blocked(state, expected)
    review = run('review', connection_id=identity, purpose='live')
    require(review['purpose'] == 'live' and review['connection_id'] == identity == test['connection_id']
            and all(review[k] == test[k] for k in [*preset, 'volume', 'sha256', 'execution_revision'])
            and review['fields'] == source['fields'], 'review changed after test')
    require(run('confirm', ticket=review['ticket'])['state'] == 'approved', 'approval failed')
    if not live:
        expect_blocked(state, dict(expected, command_revision=0), 'source_changed')
    return expected, keys, sample, elapsed
