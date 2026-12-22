#!/usr/bin/env python3
"""Check a trusted local package with an isolated home, a fake RGB SDK and real WebView."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import studio_commands
import studio_weather


def check(value, message):
    if not value:
        raise RuntimeError(message)


def checksum(path, receipt):
    check(receipt.read_text().strip() == hashlib.sha256(path.read_bytes()).hexdigest() + '  ' + path.name,
          'package checksum mismatch')


def install_mac(package, home):
    dmg, = package.glob('*.dmg')
    checksum(dmg, package / 'SHA256SUMS')
    subprocess.run(['hdiutil', 'verify', '-quiet', dmg], check=True)
    app = home / 'Applications/Underglow Studio.app'
    mount = home / 'image'
    subprocess.run(['hdiutil', 'attach', '-readonly', '-nobrowse', '-mountpoint', mount, dmg], check=True)
    try:
        shutil.copytree(mount / app.name, app, symlinks=True)
    finally:
        subprocess.run(['hdiutil', 'detach', mount], check=True)
    subprocess.run(['codesign', '--verify', '--deep', '--strict', app], check=True)
    info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
    check(info['CFBundleExecutable'] == 'underglow-studio' and info['CFBundleIdentifier'] == 'app.underglow.studio',
          'wrong Mac launcher')
    for path in (app / 'Contents/Frameworks').iterdir():
        linked = subprocess.check_output(['otool', '-L', path], text=True)
        for line in linked.splitlines()[1:]:
            check(line.strip().startswith(('/usr/lib/', '/System/Library/', '@loader_path/')),
                  'unrelocated native dependency: ' + line)
    return app / 'Contents/MacOS', app / 'Contents/Resources/examples'


def check_live_samples(control):
    metrics = ('cpu.usage', 'memory.usage', 'battery.level', 'battery.charging')
    deadline = time.monotonic() + 12
    while True:
        samples = control('studio-samples', *metrics)['samples']
        check(set(samples) == set(metrics), 'wrong sample IDs')
        cpu, ram, level, charging = (samples[key] for key in metrics)
        if all(s['health'] == 'ready' for s in (cpu, ram)) and level['health'] != 'warming':
            preview = control('preview')
            if all(preview['samples'][m]['sequence'] == samples[m]['sequence'] for m in metrics):
                break
        check(time.monotonic() < deadline, 'live providers did not settle')
        time.sleep(.25)
    check(level['sequence'] == charging['sequence'] and level['age_ms'] == charging['age_ms'],
          'battery readings did not share a poll')
    for reading in (level, charging):
        if reading['health'] == 'unavailable':
            check(reading['value_bp'] is None and reading.get('reason'), 'unexplained missing battery')
        else:
            check(reading['health'] == 'ready' and 0 <= reading['value_bp'] <= 10000, 'bad battery')
    check(charging['value_bp'] in (0, 10000, None), 'nonbinary charging value')
    layers = ('cpu-row', 'ram-row', 'battery-arrows', 'indicator')
    for metric, layer, count in zip(metrics, layers, (12, 10, 4, 1)):
        meter = preview['preview']['meters'][layer]
        value = samples[metric]['value_bp']
        check(meter['value_bp'] == value and meter['health'] == samples[metric]['health']
              and meter['lit_count'] == (value or 0) * count // 10000, 'wrong live layer: ' + layer)
    print('Live samples in basis points', {k: s.get('reason') or s['value_bp'] for k, s in samples.items()})


def check_api_sources(folder, home, env):
    """Use the packaged executable, isolated storage and no public network."""
    state = home / 'api-smoke'
    state.mkdir(mode=0o700)
    fixture = ROOT / 'tests/fixtures/api-series.json'
    draft = ROOT / 'examples/api-series.json'

    def api(*args):
        result = subprocess.run([folder / 'underglow', 'api-dev', '--state-dir', state,
                                 '--fixture', fixture, *args], cwd=home, check=True,
                                env=dict(env, WOOTING_DEV_SIMULATION='1'),
                                text=True, capture_output=True, timeout=10)
        check('studio-canary-8' not in result.stdout + result.stderr, 'fixture data in API output')
        return json.loads(result.stdout.splitlines()[-1])

    initial = api('test', draft, '--send-to', 'example.org', '--save-at', '0')['sources'][0]
    check(initial['enabled'] is False, 'save enabled polling')
    identity = initial['connection_id']
    api('enable', identity, '1', '--host', 'example.org')
    check(api('watch', identity, '--host', 'example.org', '--seconds', '2')['sequence'] == 1,
          'packaged API scheduler did not publish a fixture')
    api('disable', identity, '2')
    check(api('list')['sources'][0]['enabled'] is False, 'disable did not persist')
    check((state / 'api-sources.json').stat().st_mode & 0o777 == 0o600, 'nonprivate API store')
    print('Packaged public API fixture passed.')


def probe_credential_service(env):
    # Discovery only. Never enumerate items, unlock a store or read/write a credential.
    # A reachable service is insufficient to enable authentication in the engine.
    mac = platform.system() == 'Darwin'
    command = (['/usr/bin/security', 'default-keychain', '-d', 'user'] if mac else
               ['/usr/bin/gdbus', 'call', '--session', '--dest', 'org.freedesktop.DBus',
                '--object-path', '/org/freedesktop/DBus',
                '--method', 'org.freedesktop.DBus.NameHasOwner', 'org.freedesktop.secrets'])
    try:
        result = subprocess.run(command, env=env, stdout=subprocess.DEVNULL if mac else subprocess.PIPE,
                                stderr=subprocess.DEVNULL, timeout=3)
        detected = result.returncode == 0 and (mac or result.stdout.strip() == b'(true,)')
    except (OSError, subprocess.TimeoutExpired):
        detected = False
    print('Credential service detected', detected, '(public APIs only)')


def capture_sdk(home):
    mac = platform.system() == 'Darwin'
    sdk = home / ('capture.dylib' if mac else 'capture.so')
    if not sdk.exists():
        flags = ['-dynamiclib'] if mac else ['-shared', '-fPIC']
        subprocess.run(['cc', *flags, ROOT / 'tests/fixtures/fake_rgb_sdk.c', '-o', sdk], check=True)
    return sdk


def check_dashboard_flow(folder, home, env):
    """Drive Start, Save, Resume and Pause from the installed Studio WebView."""
    state = home / 'dashboard-flow'
    state.mkdir(mode=0o700)
    socket = state / 'control.sock'
    log = home / 'dashboard.rgb'
    env = dict(env, CI='1', WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(capture_sdk(home)),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), UNDERGLOW_TEST_RGB_LOG=str(log))

    def webview(phase):
        app = subprocess.run([folder / 'underglow-studio', '--smoke-test', phase], cwd=home,
                             env=env, capture_output=True, text=True, timeout=60)
        check(app.returncode == 0 and 'Studio dashboard flow passed' in app.stdout,
              f'Studio {phase} failed: {app.stderr}{app.stdout}')

    def control(*args):
        reply = subprocess.run([folder / 'underglow', 'control', *args], cwd=home, env=env,
                               capture_output=True, text=True, timeout=6)
        check(reply.returncode == 0, reply.stderr + reply.stdout)
        return json.loads(reply.stdout)

    try:
        webview('dashboard-flow')
        check(log.is_file(), 'Resume produced no SDK activity')
        after_studio_exit = log.stat().st_size
        deadline = time.monotonic() + 10
        while log.stat().st_size == after_studio_exit:
            check(time.monotonic() < deadline, 'no RGB output after closing Studio')
            time.sleep(.05)

        saved = control('setup', 'show')
        check(saved['status']['state'] == 'active', 'lighting stopped after closing Studio')
        document = saved['setup']['document']
        check(document['name'] == 'System dashboard copy', 'the saved copy is not selected')
        check(control('library', 'get', document['id'])['library']['document'] == document,
              'saved copy differs from the active dashboard')

        # Physical 80HE ANSI coordinates, independent of Studio's key map.
        layers = {layer['name']: layer['id'] for layer in document['layers']}
        check(set(layers) == {'CPU on F1–F12', 'RAM on 1–0', 'Battery on arrows'},
              'saved copy lost dashboard layers')
        cpu, ram, battery = (layers[name] for name in ('CPU on F1–F12', 'RAM on 1–0', 'Battery on arrows'))
        rows = {cpu: [(0, c) for c in range(1, 13)],
                ram: [(1, c) for c in range(1, 11)],
                battery: [(4, 15), (5, 14), (5, 15), (5, 16)]}
        deadline = time.monotonic() + 10
        while True:
            preview = control('preview')['preview']
            meters = preview['meters']
            check(set(meters) == set(rows), 'saved dashboard has unexpected meters')
            rgb = bytes(preview['rgb'])
            with log.open('rb') as frames:
                frames.seek(after_studio_exit)
                captured = frames.read().splitlines()
            if (meters[cpu]['health'] == meters[ram]['health'] == 'ready'
                    and meters[battery]['health'] != 'warming'
                    and b'frame ' + rgb.hex().encode('ascii') in captured):
                break
            check(time.monotonic() < deadline, 'no live SDK frame matched the dashboard preview')
            time.sleep(.05)
        lit = set()
        for layer, keys in rows.items():
            value = meters[layer]['value_bp'] or 0
            maximum = 100 if layer == ram else 10000
            count = min(value, maximum) * len(keys) // maximum
            check(meters[layer]['lit_count'] == count, f'wrong live fill for {layer}')
            lit.update(keys[:count])
        check(set(rows[ram]) <= lit, 'edited RAM range did not survive save and reopen')
        actual = {divmod(i, 21) for i in range(6 * 21) if any(rgb[i * 3:i * 3 + 3])}
        check(len(rgb) == 6 * 21 * 3 and actual == lit, 'wrong dashboard keys in captured RGB frame')

        webview('dashboard-pause')
        check(control('status')['status']['state'] == 'paused', 'Studio did not pause the engine')
        captures = log.read_text().splitlines()
        check(captures[:2] == ['load', 'open'] and captures.count('open') == captures.count('close') == 1
              and captures[-1] == 'close', 'Pause did not release the single RGB session')
    finally:
        if socket.exists():
            control('stop')
            deadline = time.monotonic() + 10
            while socket.exists():
                check(time.monotonic() < deadline, 'Studio-started engine did not stop')
                time.sleep(.05)
    print('Packaged dashboard passed cold launch, preview, save, RGB capture and Pause.')


def check_weather_output(folder, home, env, *, live):
    """Compare packaged RGB output to preview without loading a vendor SDK."""
    label = 'live' if live else 'fixture'
    state = home / label
    state.mkdir(mode=0o700)
    sdk = capture_sdk(home)
    log = home / (label + '.rgb')
    env = dict(env, WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(sdk),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), UNDERGLOW_TEST_RGB_LOG=str(log))
    args = [folder / 'underglow', 'engine', '--paused']
    if live:
        check('CI' not in env, 'live weather disabled in CI')
        args.extend(['--config', ROOT / 'examples/layers-profile.toml'])
    else:
        env['CI'] = '1'
        for name in ('state.json', 'api-sources.json'):
            shutil.copy2(home / 'runtime' / name, state / name)

    def call(action, **kwargs):
        return studio_weather.request(state, action, **kwargs)

    with subprocess.Popen(args, cwd=home, env=env) as engine:
        try:
            deadline = time.monotonic() + 12
            while not (state / 'control.sock').exists():
                check(engine.poll() is None and time.monotonic() < deadline, 'capture engine failed')
                time.sleep(.05)
            if live:
                expected, elapsed = studio_weather.prepare(state, live=True)
                print('Open-Meteo test completed in', elapsed, 'ms')
            else:
                source_store = json.loads((state / 'api-sources.json').read_text())
                expected = studio_weather.base(state, source_store['revision'])
            generation = expected['generation']
            listing = call('api', generation=generation, command=dict(kind='list'))['api']
            source, = listing['sources']
            check(source['enabled'] and source['host'] == studio_weather.HOST, 'wrong source')
            check(not log.exists(), 'unexpected RGB access before approval')
            started = time.monotonic()
            check(call('studio-resume', expected=expected)['status']['state'] == 'active',
                  'could not start fake RGB')
            while True:
                preview = call('preview')['preview']
                meters = preview['meters']
                if len(meters) == 3 and all(m['health'] == 'ready' for m in meters.values()):
                    break
                check(time.monotonic() - started < 13, 'no fresh weather observation')
                time.sleep(.05)
            latency = round(1000 * (time.monotonic() - started))
            by_unit = {m['unit']: m for m in meters.values()}
            # Physical 80HE ANSI coordinates, independent of Studio's target mapping.
            rows = [[(0, c) for c in range(1, 13)], [(1, c) for c in range(1, 11)],
                    [(4, 15), (5, 14), (5, 15), (5, 16)]]
            lit = set()
            for unit, (_, low, high), row in zip(('°C', '%', 'mm'), studio_weather.FIELDS, rows):
                meter = by_unit[unit]
                n = len(row) * (min(high, max(low, meter['value_milli'])) - low) // (high - low)
                check(meter['lit_count'] == n, 'wrong weather threshold')
                lit.update(row[:n])
            rgb = bytes(preview['rgb'])
            actual = {divmod(i, 21) for i in range(6 * 21) if any(rgb[i * 3:i * 3 + 3])}
            check(len(rgb) == 6 * 21 * 3 and actual == lit, 'weather pixels outside expected keys')
            deadline = time.monotonic() + 3
            while 'frame ' + rgb.hex() not in log.read_text().splitlines():
                check(time.monotonic() < deadline, 'SDK pixels differ from control preview')
                time.sleep(.05)
            keys = [dict(connection_id=source['id'], field_id=f) for f in source['field_ids']]
            readings = call('studio-readings', generation=generation, metrics=[], fields=keys)['fields']
            check(len(readings) == 3 and len({f['age_ms'] for f in readings}) == 1 and
                  all(f['sequence'] == '1' and f['health'] == 'ready' for f in readings),
                  'expected one shared weather publication')
            print(label, 'weather to first ready preview in', latency, 'ms',
                  {unit: (m['value_milli'], m['lit_count']) for unit, m in by_unit.items()})
            guard = dict(id=source['id'], revision=source['revision'], library_revision=listing['library_revision'])
            call('api', generation=generation, command=dict(kind='disable', guard=guard))
            revoked = call('preview')['preview']
            check(not any(revoked['rgb']) and all(m.get('value_milli') is None and m['health'] != 'ready'
                                                  for m in revoked['meters'].values()),
                  'revoked weather remained visible')
            check(call('pause')['status']['state'] == 'paused', 'pause failed')
            check(log.read_text().splitlines()[-1] == 'close', 'RGB fixture not released')
            call('stop')
            check(engine.wait(timeout=10) == 0, 'engine did not exit cleanly')
        finally:
            if engine.poll() is None:
                engine.kill()
    check((state / 'api-cooldowns.json').exists() == live, 'unexpected HTTP admission state')
    for path in state.glob('*.json'):
        check(path.stat().st_mode & 0o777 == 0o600, 'nonprivate state file: ' + path.name)


@contextmanager
def paused_engine(folder, home, env, *, force_pause=True):
    state = Path(env['WOOTING_STATE_DIR'])
    args = [folder / 'underglow', 'engine']
    if force_pause:
        args.append('--paused')
    with subprocess.Popen(args, cwd=home, env=env) as engine:
        try:
            deadline = time.monotonic() + 12
            while not (state / 'control.sock').exists():
                check(engine.poll() is None and time.monotonic() < deadline, 'command engine failed')
                time.sleep(.05)
            reply = studio_weather.request(state, 'studio-info')
            check(reply['status']['state'] == 'paused', 'expected paused startup')
            yield reply['studio']
            studio_weather.request(state, 'stop')
            check(engine.wait(timeout=10) == 0, 'engine did not exit cleanly')
        finally:
            if engine.poll() is None:
                engine.kill()


def check_command_editor(folder, home, env):
    state = home / 'command-ui'
    state.mkdir(mode=0o700)
    env = dict(env, WOOTING_STATE_DIR=str(state), WOOTING_DEV_SIMULATION='1',
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), WOOTING_RGB_SDK_PATH=str(home / 'absent'))
    with paused_engine(folder, home, env) as info:
        app = subprocess.run([folder / 'underglow-studio', '--smoke-test', 'command'], cwd=home,
                             env=env, capture_output=True, text=True, timeout=60)
        check(app.returncode == 0 and 'Studio command builder passed' in app.stdout
              and '20 disk masks passed' in app.stdout, 'command editor failed: ' + app.stderr + app.stdout)
        print(app.stdout.strip())
        doc = studio_weather.request(state, 'setup-show')['setup']['document']
        alert, pulse = doc['layers'][-2:]
        check(doc['schema_version'] == 8 and 'studio-signal-pulse-v1' in info['features']
              and pulse['renderer']['kind'] == 'signal-pulse'
              and pulse['renderer']['pulse']['period_at_max_ms'] == 6000
              and pulse['target']['keys'] == ['ArrowUp', 'ArrowLeft', 'ArrowDown', 'ArrowRight']
              and any(s['id'] == pulse['renderer']['signal_id'] and s.get('metric') == 'battery.level'
                      for s in doc['signals']), 'editor failed to save battery pulse')
        before = state / 'state.before-signal-pulses.json'
        check(before.stat().st_mode & 0o777 == 0o600 and b'threshold-indicator' in before.read_bytes()
              and b'signal-pulse' not in before.read_bytes(), 'missing private pre-pulse snapshot')
        check('studio-threshold-indicator-v1' in info['features']
              and alert['renderer']['kind'] == 'threshold-indicator' and alert['target']['keys'] == ['Escape']
              and alert['renderer']['signal_id'] == doc['layers'][0]['renderer']['signal_id']
              and any(s['id'] == alert['renderer']['signal_id'] and s['source'] == 'command'
                      for s in doc['signals']), 'editor failed to save disk indicator')
        backup = state / 'state.before-thresholds.json'
        check(backup.stat().st_mode & 0o777 == 0o600 and
              backup.read_bytes() == (state / 'state.before-color-scales.json').read_bytes(),
              'v5 to v7 skipped a private snapshot')
        listing = studio_commands.command(state, info['generation'], 'list')
        check(listing['fixture'] and len(listing['sources']) == 2 and
              not any(s['approved'] for s in listing['sources']), 'unexpected command grants')
    with paused_engine(folder, home, env) as restarted:
        check(studio_weather.request(state, 'setup-show')['setup']['document'] == doc,
              'reopening changed the indicator or pulse')
        check(not any(s['approved'] for s in studio_commands.command(state, restarted['generation'], 'list')['sources']),
              'reopening granted command approval')


def check_command_output(folder, home, env, *, live=False, previous=None):
    """Use the isolated weather library for migration, a fresh one for opt-in df."""
    state = home / ('live-disk' if live else 'runtime')
    log = home / (state.name + '.rgb')
    env = dict(env, WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(capture_sdk(home)),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), UNDERGLOW_TEST_RGB_LOG=str(log))
    current = state / 'state.json'
    store = state / 'command-sources.json'
    snapshot = state / 'state.before-command-signals.json'
    if live:
        check('CI' not in env, 'live disk disabled in CI')
        state.mkdir(mode=0o700)
    else:
        env['CI'] = '1'
        v4 = current.read_bytes()
        api = (state / 'api-sources.json').read_bytes()
        connectors = (state / 'connections.json').read_bytes()

    def call(action, **kwargs):
        return studio_weather.request(state, action, **kwargs)

    def await_frame(rgb, offset=0):
        deadline = time.monotonic() + 3
        while 'frame ' + rgb.hex() not in log.read_text()[offset:].splitlines():
            check(time.monotonic() < deadline, 'SDK pixels differ from disk preview')
            time.sleep(.025)

    with paused_engine(folder, home, env) as info:
        if not live:
            weather = call('setup-show')['setup']['document']
        expected, keys, test, elapsed = studio_commands.prepare(state, live=live)
        generation = info['generation']
        disk = call('setup-show')['setup']['document']
        check(not log.exists(), 'unexpected RGB access before disk activation')
        check(not any(call('preview')['preview']['rgb']), 'test supplied live pixels')
        start = time.monotonic()
        check(call('studio-resume', expected=expected)['status']['state'] == 'active', 'resume failed')
        while True:
            preview = call('preview')['preview']
            if all(m['health'] == 'ready' for m in preview['meters'].values()):
                break
            check(time.monotonic() - start < 6, 'disk preset did not publish')
            time.sleep(.025)
        latency = round(1000 * (time.monotonic() - start))
        fields = call('studio-readings-v2', generation=generation, metrics=[],
                      fields=keys, observe_commands=True)['fields']
        check(len(fields) == 2 and fields[0]['age_ms'] == fields[1]['age_ms']
              and all(f['sequence'] == '1' and f['hardware'] and f['health'] == 'ready' for f in fields),
              'expected one shared hardware reading')
        lit = set()
        rows = [('used_percent', 12, 100000), ('available_gib', 10, 1000000)]
        for row, (name, length, maximum) in enumerate(rows):
            meter = preview['meters'][name]
            value = fields[row]['value_milli']
            count = length * min(maximum, max(0, value)) // maximum
            check(meter['value_milli'] == value and meter['lit_count'] == count, 'wrong disk fill')
            if not live:
                check(value == test[name + '_milli'], 'disk fixture changed')
            lit.update((row, col) for col in range(1, count + 1))
        rgb = bytes(preview['rgb'])
        check(len(rgb) == 378 and lit == {divmod(i, 21) for i in range(126) if any(rgb[3*i:3*i+3])},
              'disk pixels outside expected keys')
        await_frame(rgb)
        check(json.loads(current.read_text())['enabled'] is False, 'persisted command activation')
        studio_commands.command(state, generation, 'stop', connection_id=keys[0]['connection_id'])
        offset = log.stat().st_size
        await_frame(bytes(378), offset)
        revoked = call('preview')
        check(revoked['status']['state'] == 'active' and not any(revoked['preview']['rgb'])
              and all(m['health'] == 'unavailable' for m in revoked['preview']['meters'].values()),
              'revoked disk remained visible')
        check(call('studio-pause', expected=expected)['status']['state'] == 'paused', 'pause failed')
        check(log.read_text().splitlines()[-1] == 'close', 'disk RGB fixture not released')
        print('Live' if live else 'Fixture', 'disk test ms', elapsed, 'resume to preview ms', latency,
              'test and scheduled thousandths', [(test[k + '_milli'], f['value_milli'])
                                                 for (k, _, _), f in zip(rows, fields)],
              'lit keys per row', [preview['meters'][k]['lit_count'] for k, _, _ in rows], flush=True)
    check(state.stat().st_mode & 0o777 == 0o700, 'nonprivate command directory')
    for path in (current, store, snapshot):
        check(path.stat().st_mode & 0o777 == 0o600, 'nonprivate ' + path.name)
    v5 = current.read_bytes()
    commands = store.read_bytes()
    check(all(s not in v5 for s in (b'/bin/df', b'-Pk', b'sha256', b'working_dir'))
          and all(s not in commands + v5 for s in (b'"approved"', b'"ticket"', b'"value_milli"', b'"job"')),
          'private invocation, grant or reading persisted in wrong store')
    if live:
        return
    check(snapshot.read_bytes() == v4, 'v5 migration changed the original weather library')
    shutil.copy2(snapshot, current)
    with paused_engine(previous or folder, home, env) as old:
        listing = call('api', generation=old['generation'], command=dict(kind='list'))['api']
        source, = listing['sources']
        check(source['enabled'] and source['host'] == studio_weather.HOST, 'lost weather approval')
        if previous:
            check(4 in old['setup_versions'] and 5 not in old['setup_versions'], 'expected v4 engine')
        check(call('setup-show')['setup']['document'] == weather, 'weather rollback failed')
    current.write_bytes(v5)
    # Exercise an ordinary restart with a grant still active at shutdown.
    # Only the offline fixture can reach this second approval.
    with paused_engine(folder, home, env) as new:
        check(call('setup-show')['setup']['document'] == disk, 'v5 restore failed')
        studio_commands.expect_blocked(state, studio_commands.base(state))

        def run(kind, **args):
            return studio_commands.command(state, new['generation'], kind, **args)

        for purpose in ('test', 'live'):
            review = run('review', connection_id=keys[0]['connection_id'], purpose=purpose)
            check(review['fixture'] is True and review['purpose'] == purpose, 'expected offline review')
            result = run('confirm', ticket=review['ticket'])
            if purpose == 'test':
                ready = studio_commands.wait_for(lambda: run('result', job=result['job']), 'running')
                check(ready['state'] == 'ready', 'fixture retest failed')
            else:
                check(result['state'] == 'approved', 'fixture reapproval failed')
        offset = log.stat().st_size
        call('studio-resume', expected=studio_commands.base(state))
        await_frame(rgb, offset)
    check(log.read_text().splitlines()[-1] == 'close', 'shutdown did not release RGB')
    offset = log.stat().st_size
    with paused_engine(folder, home, env, force_pause=False) as restarted:
        entry, = studio_commands.command(state, restarted['generation'], 'list')['sources']
        check(not any(entry[k] for k in ('tested', 'approved', 'hardware', 'running')), 'grant survived restart')
        studio_commands.expect_blocked(state, studio_commands.base(state))
        check(log.stat().st_size == offset, 'restart reopened RGB')
    check((state / 'connections.json').read_bytes() == connectors and
          (state / 'api-sources.json').read_bytes() == api and store.read_bytes() == commands and
          current.read_bytes() == v5, 'rollback changed library or source stores')
    print('Weather restored with', previous or folder, 'and v5 reopened paused without approvals.')


def battery_status(level, charging):
    if level is None or charging is None:
        return None
    if charging:
        return 'Charging pulse'
    if level < 1500:
        return 'Critical battery'
    if level < 3000:
        return 'Low battery'
    return None


def check_battery_frame(frame, winner):
    check(len(frame) == 6 * 21 * 3, 'wrong frame dimensions')
    arrows = (4 * 21 + 15, 5 * 21 + 14, 5 * 21 + 15, 5 * 21 + 16)
    color = frame[3 * arrows[0]:3 * arrows[0] + 3]
    if winner == 'Charging pulse':
        check(color[0] == color[2] == 0 and color[1] >= 38, 'expected green pulse')
    else:
        expected = {'Low battery': [255, 170, 0], 'Critical battery': [255, 35, 35], None: [0, 0, 0]}
        check(color == bytes(expected[winner]), 'unexpected battery warning color')
    check(all(frame[3*i:3*i+3] == (color if i in arrows else bytes(3)) for i in range(126)),
          'Battery status must affect only the four arrows together')


def check_battery_output(state, saved, log):
    deadline = time.monotonic() + 12
    while True:
        reply = studio_weather.request(state, 'preview')
        level, charging = (reply['samples'][m] for m in ('battery.level', 'battery.charging'))
        if all(s['health'] != 'warming' for s in (level, charging)):
            break
        check(time.monotonic() < deadline, 'battery provider did not settle')
        time.sleep(.1)
    check(level['sequence'] == charging['sequence'], 'inconsistent battery snapshot')
    for reading in (level, charging):
        if reading['health'] == 'unavailable':
            check(reading['value_bp'] is None and reading.get('reason'), 'unexplained missing battery')
        else:
            check(reading['health'] == 'ready' and 0 <= reading['value_bp'] <= 10000, 'bad reading')
    check(charging['value_bp'] in (0, 10000, None), 'nonbinary charging')
    winner = battery_status(level['value_bp'], charging['value_bp'])
    view = reply['preview']
    for layer in saved['layers']:
        check(view['visualizations'][layer['id']]['active'] == (layer['name'] == winner),
              'incorrect active layer for live battery state')
    check_battery_frame(bytes(view['rgb']), winner)
    # A moving pulse can advance between the preview and the next SDK call.
    offset = log.stat().st_size
    while True:
        for line in log.read_bytes()[offset:].splitlines():
            if line.startswith(b'frame ') and len(line) == 6 + 2 * 378:
                check_battery_frame(bytes.fromhex(line[6:].decode()), winner)
                print('Battery status capture:', winner or 'idle', level['health'], charging['health'], flush=True)
                return
        check(time.monotonic() < deadline, 'missing battery capture')
        time.sleep(.08)


def check_scale_editors(folder, home, env):
    """Exercise each editor with a fresh library, separate from rollback tests."""
    for mode, marker in [('scale', 'Studio color scale editor passed'),
                         ('wash', 'Studio temperature wash passed'),
                         ('groups', 'Studio layer groups passed'),
                         ('conditions', 'Studio Show when editor passed')]:
        state = home / (mode + '-ui')
        state.mkdir(mode=0o700)
        simulation = dict(env, WOOTING_STATE_DIR=str(state), WOOTING_DEV_SIMULATION='1',
                          WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), WOOTING_RGB_SDK_PATH=str(home / 'absent'))

        def probe(name, success):
            result = subprocess.run([folder / 'underglow-studio', '--smoke-test', name], cwd=home,
                                    env=simulation, capture_output=True, text=True, timeout=60)
            check(result.returncode == 0 and success in result.stdout,
                  name + ' WebView failed: ' + result.stderr + result.stdout)
            if name == 'conditions':
                check('25 battery presets passed' in result.stdout, 'missing battery preset timings')
            print(result.stdout.strip(), flush=True)

        with paused_engine(folder, home, simulation):
            probe(mode, marker)
            saved = studio_weather.request(state, 'setup-show')['setup']['document']
            if mode == 'groups':
                group, = saved['layer_groups']
                check(saved['schema_version'] == 10 and group['kind'] == 'custom'
                      and group['members'] == [layer['id'] for layer in saved['layers']]
                      and len(group['members']) == 3 and len(saved['signals']) == 2
                      and len(group['parameters']) == 1 and len(group['parameters'][0]['comparisons']) == 2
                      and all(saved['layers'][i]['show_when']['conditions'][1]['value_milli'] == 20000
                              for i in (0, 1))
                      and all(layer['target']['keys'] == ['LightBar'] for layer in saved['layers']),
                      'incorrect saved custom group')
            elif mode == 'conditions':
                ids = {s['metric']: s['id'] for s in saved['signals']}
                level, charging = ids['battery.level'], ids['battery.charging']
                low, critical, pulse = saved['layers']
                off = dict(signal_id=charging, op='is-off')
                below = dict(signal_id=level, op='lt', value_milli=15000)
                check(saved['schema_version'] == 9 and all(
                    layer['renderer']['signal_id'] == level and layer['show_when']['match'] == 'all'
                    for layer in saved['layers']), 'incorrect Battery status inputs')
                check(low['show_when']['conditions'] == [
                    off, dict(signal_id=level, op='gte', value_milli=15000), dict(below, value_milli=30000)
                ] and critical['show_when']['conditions'] == [off, below]
                    and pulse['show_when']['conditions'] == [dict(signal_id=charging, op='is-on')],
                    'missing saved Battery status conditions')
            else:
                check(saved['schema_version'] == 6 and any(layer['renderer']['kind'] == 'color-scale'
                                                           for layer in saved['layers']), 'missing saved scale')
        if mode == 'conditions':
            # Reopen on the engine with real system inputs and a capture-only SDK.
            # An unavailable battery is a valid idle layer on desktop machines.
            log = home / 'conditions.rgb'
            capture = dict(simulation, WOOTING_RGB_SDK_PATH=str(capture_sdk(home)),
                           UNDERGLOW_TEST_RGB_LOG=str(log))
            capture.pop('WOOTING_DEV_SIMULATION')
            with paused_engine(folder, home, capture):
                call = studio_weather.request
                check(call(state, 'setup-show')['setup']['document'] == saved, 'condition changed on restart')
                call(state, 'settings', brightness=255)
                expected = studio_commands.base(state)
                check(call(state, 'studio-resume', expected=expected)['status']['state'] == 'active',
                      'Battery status did not resume')
                check_battery_output(state, saved, log)
                check(call(state, 'pause')['status']['state'] == 'paused'
                      and log.read_text().splitlines()[-1] == 'close', 'Battery status retained RGB')
        if mode == 'wash':
            with paused_engine(folder, home, simulation):
                before = (state / 'state.json').read_bytes()
                probe('wash-rgb', '28 wash RGB frames passed')
                check((state / 'state.json').read_bytes() == before, 'paint probe changed the library')
        check(not (state / 'api-cooldowns.json').exists(), 'unexpected network activity in editor')


def check_scale_rollback(folder, examples, home, env, previous):
    state = home / 'runtime'
    current = state / 'state.json'
    backup = state / 'state.before-color-scales.json'
    env = dict(env, CI='1', WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(home / 'absent'),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'))
    v5 = current.read_bytes()
    stores = {name: (state / name).read_bytes() for name in
              ('api-sources.json', 'command-sources.json', 'connections.json')}

    def active():
        return studio_weather.request(state, 'setup-show')['setup']['document']

    with paused_engine(folder, home, env) as info:
        disk = active()
        check(disk['schema_version'] == 5 and 'studio-color-scale-v1' in info['features'],
              'expected disk setup and v6 engine')
        listing = studio_weather.request(state, 'api', generation=info['generation'], command=dict(kind='list'))['api']
        source, = listing['sources']
        details = studio_weather.request(state, 'api', generation=info['generation'],
                                         command=dict(kind='details', id=source['id']))['api']
        mixed = studio_weather.wash_document(source['id'], details['fields'], examples=examples)
        mixed['signals'].extend(disk['signals'])
        mixed['layers'].extend(disk['layers'])
        mixed.update(id='mixed-wash', name='Weather and disk')
        revision = int(listing['store_revision'])
        studio_weather.request(state, 'studio-save', expected=studio_commands.base(state, revision),
                               mode='create', document=mixed)
        saved = active()
        check(saved['schema_version'] == 6 and saved['layers'] == mixed['layers'], 'wrong mixed setup')
    v6 = current.read_bytes()
    check(backup.read_bytes() == v5 and all(p.stat().st_mode & 0o777 == 0o600 for p in (backup, current)),
          'wrong v6 snapshot contents or permissions')
    shutil.copy2(backup, current)
    with paused_engine(previous or folder, home, env) as old:
        if previous:
            check(5 in old['setup_versions'] and 6 not in old['setup_versions'], 'expected 9.6 engine')
        check(active() == disk, 'v5 rollback failed')
    current.write_bytes(v6)
    with paused_engine(folder, home, env):
        check(active() == saved, 'mixed setup changed on restart')
        studio_commands.expect_blocked(state, studio_commands.base(state, revision))
    check(current.read_bytes() == v6 and backup.read_bytes() == v5 and
          all((state / name).read_bytes() == data for name, data in stores.items()),
          'rollback changed state or provider stores')
    print('v5 restored with', previous or folder, 'and mixed v6 reopened without command approval.', flush=True)


def check_condition_rollback(folder, examples, home, env, previous):
    """Cross skipped schemas, restore the last unconditional setup, then reopen v9."""
    state = home / 'runtime'
    current = state / 'state.json'
    backup = state / 'state.before-signal-conditions.json'
    env = dict(env, CI='1', WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(home / 'absent'),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'))
    stores = {name: (state / name).read_bytes() for name in
              ('api-sources.json', 'command-sources.json', 'connections.json')}

    def active():
        return studio_weather.request(state, 'setup-show')['setup']['document']

    def save(name):
        doc = json.loads((examples / name).read_text())
        studio_weather.request(state, 'studio-save', expected=studio_commands.base(state),
                               mode='create', document=doc)
        saved = active()
        # The wire format expands omitted layer and selection defaults.
        defaults = dict(enabled=True, opacity=255, brightness=255, blend='normal', activation={'kind': 'always'})
        layers = [{**defaults, **layer, 'target': {'groups': [], 'zones': [], **layer['target']}}
                  for layer in doc['layers']]
        check(saved['schema_version'] == doc['schema_version'] and saved['layers'] == layers,
              'wrong packaged setup: ' + name)
        return saved

    v6 = current.read_bytes()
    with paused_engine(folder, home, env):
        pulse = save('battery-pulse.json')
        v8 = current.read_bytes()
        check(not backup.exists(), 'premature v9 snapshot')
        starter = save('battery-context.json')
    v9 = current.read_bytes()
    snapshots = {state / 'state.before-thresholds.json': v6, state / 'state.before-signal-pulses.json': v6,
                 backup: v8, current: v9}

    def verify():
        for path, data in snapshots.items():
            check(path.read_bytes() == data and path.stat().st_mode & 0o777 == 0o600,
                  'incorrect contents or permissions: ' + path.name)
        check(all((state / name).read_bytes() == data for name, data in stores.items()),
              'conditional setup changed provider stores')

    verify()
    shutil.copy2(backup, current)
    with paused_engine(previous or folder, home, env) as old:
        if previous:
            check(8 in old['setup_versions'] and 9 not in old['setup_versions'], 'expected v8 engine')
        check(active() == pulse, 'v8 pulse rollback failed')
    check(current.read_bytes() == v8, 'engine rewrote restored v8 library')
    current.write_bytes(v9)
    with paused_engine(folder, home, env):
        check(active() == starter, 'Battery status changed on restart')
    verify()
    print('v8 restored with', previous or folder, 'and v9 Battery status reopened.', flush=True)


def check_wash_output(folder, examples, home, env, *, live=False):
    """A fresh install with only temperature. No Studio lease spans the live refresh."""
    state = home / ('live-wash' if live else 'fixture-wash')
    state.mkdir(mode=0o700)
    log = home / (state.name + '.rgb')
    env = dict(env, WOOTING_STATE_DIR=str(state), WOOTING_RGB_SDK_PATH=str(capture_sdk(home)),
               WOOTING_ANALOG_SDK_PATH=str(home / 'absent'), UNDERGLOW_TEST_RGB_LOG=str(log))
    if live:
        check('CI' not in env, 'live wash disabled in CI')
    else:
        env['CI'] = '1'

    def call(action, **kwargs):
        return studio_weather.request(state, action, **kwargs)

    def await_frame(rgb, offset):
        deadline = time.monotonic() + 3
        while True:
            with log.open() as stream:
                stream.seek(offset)
                if 'frame ' + rgb.hex() in stream.read().splitlines():
                    return
            check(time.monotonic() < deadline, 'wash did not reach capture SDK')
            time.sleep(.025)

    with paused_engine(folder, home, env) as info:
        call('settings', brightness=180)
        expected, elapsed = studio_weather.prepare(state, live=live, wash=True, examples=examples)
        generation = info['generation']
        listing = call('api', generation=generation, command=dict(kind='list'))['api']
        source, = listing['sources']
        field, = source['field_ids']
        key = dict(connection_id=source['id'], field_id=field)
        check(not log.exists(), 'wash accessed RGB before Resume')
        start = time.monotonic()
        status = call('studio-resume', expected=expected)['status']
        check(status['state'] == 'active' and status['brightness'] == 180, 'wash activation failed')
        for sequence in range(1, 3 if live else 2):
            if sequence == 2:
                time.sleep(max(0, start + 61 - time.monotonic()))
            deadline = time.monotonic() + 13
            while True:
                field, = call('studio-readings', generation=generation, metrics=[], fields=[key])['fields']
                if field['health'] == 'ready' and field['sequence'] == str(sequence):
                    break
                check(not field.get('reason') and time.monotonic() < deadline, 'weather did not refresh')
                time.sleep(.1)
            view = call('preview')['preview']
            layer = view['visualizations']['weather-base']
            value = field['value_milli']
            color, rgb = studio_weather.wash_frame(value)
            check((live or value == 4800) and layer['active'] and layer['value_milli'] == value
                  and layer['resolved_rgb'] == color and bytes(view['rgb']) == rgb, 'wrong wash frame')
            await_frame(rgb, log.stat().st_size)
            print(state.name, 'test ms', elapsed, 'sequence', sequence, 'milli°C', value, 'RGB', list(rgb[:3]),
                  'ms since Resume', round((time.monotonic() - start) * 1000), flush=True)
        guard = dict(id=source['id'], revision=source['revision'], library_revision=listing['library_revision'])
        disabled = call('api', generation=generation, command=dict(kind='disable', guard=guard))['api']
        await_frame(bytes(378), log.stat().st_size)
        check(not any(call('preview')['preview']['rgb']), 'revoked wash still visible')
        call('studio-pause', expected=studio_weather.base(state, disabled['store_revision']))
        check(log.read_text().splitlines()[-1] == 'close', 'wash retained RGB')
    check((state / 'api-cooldowns.json').exists() == live, 'unexpected HTTP admission state')


def exercise(folder, examples, home, env, previous_bin, previous_v3_bin, engine_only):
    for name in ('underglow', 'underglow-gui', 'underglow-service', 'underglow-studio'):
        check(os.access(folder / name, os.X_OK), 'missing executable: ' + name)
    state = home / 'runtime'
    env = dict(env, WOOTING_STATE_DIR=str(state),
               WOOTING_ANALOG_SDK_PATH=str(home / 'missing-analog'),
               WOOTING_RGB_SDK_PATH=str(home / 'missing-rgb'))

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
        check('studio-canary-8' not in result.stdout + result.stderr, 'fixture data in control response')
        check(result.returncode == 0, result.stderr + result.stdout)
        reply = json.loads(result.stdout)
        check(reply['ok'] and reply['status']['state'] == 'paused', 'unexpected engine state')
        return reply

    def save(document):
        info = control('studio-info')['studio']
        active = info['active_setup']
        return control('studio-save', '--generation', info['generation'], '--id', active['id'],
                       '--revision', str(active['revision']), '--library-revision',
                       str(info['library_revision']), '--mode', 'create',
                       data=json.dumps(document))['setup']['document']

    def webview(*args):
        if engine_only:
            if args == ('api',):
                studio_weather.prepare(state)
            return
        app = subprocess.run([folder / 'underglow-studio', '--smoke-test', *args], cwd=home,
                             env=env, capture_output=True, text=True, timeout=40)
        marker = {('weather',): '24 weather masks passed', ('api',): 'Studio API builder passed',
                  ('dashboard',): '20 dashboard masks passed', (): 'CPU and RAM active'}[args]
        check('studio-canary-8' not in app.stdout + app.stderr, 'fixture data in WebView logs')
        check(app.returncode == 0 and marker in app.stdout,
              'WebView did not complete: ' + app.stderr + app.stdout)
        print(app.stdout.strip())
        control('studio-info')

    def verify_saved(expected):
        check(control('setup', 'show')['setup']['document'] == expected, 'wrong active setup')
        check(control('library', 'get', expected['id'])['library']['document'] == expected,
              'library differs from active setup')

    notices = examples.parent / 'notices' if platform.system() == 'Darwin' else examples.parent
    report = json.loads((notices / 'studio-dependencies.json').read_text())
    for name, digest in report['files'].items():
        check(hashlib.sha256((notices / name).read_bytes()).hexdigest() == digest, 'changed notice')
    check('Open-Meteo' in (notices / 'NOTICES.md').read_text() and
          all((notices / n).is_file() for n in ['api-sources.md', 'command-sources.md', 'setup-format.md'])
          and 'system df' in (notices / 'NOTICES.md').read_text(), 'missing source notices')
    crates = report['rust']
    providers = ['sysinfo', 'rustls', 'ring', 'webpki-roots', 'httparse', 'httpdate', 'time']
    if platform.system() == 'Darwin':
        providers.extend(['objc2-core-foundation', 'objc2-io-kit'])
    for provider in providers:
        check(any(c.startswith(provider + '-') for c in crates), 'missing notice for ' + provider)

    if report['fixture'] and not engine_only:
        check_dashboard_flow(folder, home, env)
    check_api_sources(folder, home, env)
    probe_credential_service(env)

    # Both SDK overrides are authoritative missing files. Only the initial
    # saves need normal mode. Every WebView runs against a paused simulation.
    current = state / 'state.json'
    for step in ('save', 'live', 'dashboard', 'v2', 'v1', 'recover', 'v3', 'v4'):
        print('Checking', step, flush=True)
        if step != 'save':
            env['WOOTING_DEV_SIMULATION'] = '1'
        cli = (previous_bin if previous_bin and step == 'v2' else folder) / 'underglow'
        if step == 'v3':
            current.rename(state / 'preserved-v4.json')
            shutil.copy2(state / 'state.before-api-signals.json', current)
            if previous_v3_bin:
                cli = previous_v3_bin / 'underglow'
        if step == 'v4':
            shutil.copy2(state / 'preserved-v4.json', current)
        if step == 'v2':
            current.rename(state / 'preserved-v3.json')
            shutil.copy2(state / 'state.before-system-metrics.json', current)
        if step == 'v1':
            shutil.copy2(state / 'state.before-signals.json', current)
        if step == 'recover':
            shutil.copy2(state / 'preserved-v3.json', current)
        with subprocess.Popen([cli, 'engine', '--paused'], env=env, cwd=home) as engine:
            try:
                deadline = time.monotonic() + 12
                while not (state / 'control.sock').exists():
                    check(engine.poll() is None and time.monotonic() < deadline, 'engine did not start')
                    time.sleep(.05)
                info = control('studio-info')['studio']
                check('studio-save' in info['features'] and
                      ('studio-resume' in info['features']) == (step == 'save'),
                      'wrong engine capabilities')
                if step == 'save':
                    original = control('setup', 'show')['setup']['document']
                    v1 = current.read_bytes()
                    cpu = save(json.loads((examples / 'cpu-meter.json').read_text()))
                    v2 = current.read_bytes()
                    pair = save(json.loads((examples / 'cpu-memory.json').read_text()))
                    for name, data in [('signals', v1), ('system-metrics', v2)]:
                        backup = state / f'state.before-{name}.json'
                        check(backup.read_bytes() == data and backup.stat().st_mode & 0o777 == 0o600,
                              'incorrect snapshot contents or permissions: ' + name)
                elif step == 'live':
                    verify_saved(pair)
                    webview()
                    dashboard = json.loads((examples / 'system-dashboard.json').read_text())
                    dashboard['signals'].append(dict(dashboard['signals'][-1], id='charging',
                                                      name='Charging', metric='battery.charging'))
                    layer = dashboard['layers'][-1]
                    dashboard['layers'].append(dict(layer, id='indicator', name='Charging',
                                                     target={'kind': 'selection', 'keys': ['Space']},
                                                     renderer=dict(layer['renderer'], signal_id='charging')))
                    saved = save(dashboard)
                elif step == 'dashboard':
                    verify_saved(saved)
                    check_live_samples(control)
                    before = current.read_bytes()
                    webview('dashboard')
                    check(current.read_bytes() == before, 'probe changed saved state')
                elif step == 'v2':
                    verify_saved(cpu)
                    if previous_bin:
                        print('CPU setup verified with previous engine', cli)
                elif step == 'v1':
                    check(control('setup', 'show')['setup']['document'] == original, 'v1 rollback failed')
                elif step == 'recover':
                    verify_saved(saved)
                    check(control('library', 'get', cpu['id'])['library']['document'] == cpu,
                          'restoring dashboard lost CPU setup')
                    before = current.read_bytes()
                    webview('api')
                    check((state / 'state.before-api-signals.json').read_bytes() == before,
                          'v4 migration changed original library')
                    check(len(json.loads((state / 'api-sources.json').read_text())['sources']) == 1,
                          'weather copies should share one source')
                    weather = control('setup', 'show')['setup']['document']
                    check(weather['schema_version'] == 4 and len(weather['signals']) == 3,
                          'weather dashboard did not persist')
                    sources = (state / 'api-sources.json').read_bytes()
                    for name in ('state.before-api-signals.json', 'api-sources.json', 'state.json'):
                        file = state / name
                        check(file.stat().st_mode & 0o777 == 0o600, 'nonprivate ' + name)
                        check(b'studio-canary-8' not in file.read_bytes(), 'fixture data on disk')
                    check(b'api.open-meteo.com' not in current.read_bytes(), 'URL leaked into setup')
                elif step == 'v3':
                    verify_saved(saved)
                    if previous_v3_bin:
                        check(4 not in info['setup_versions'], 'expected a pre-v4 engine')
                        print('System dashboard verified with previous v3 engine')
                elif step == 'v4':
                    verify_saved(weather)
                    check((state / 'api-sources.json').read_bytes() == sources, 'rollback changed sources')
                    webview('weather')
                    check(current.read_bytes() == (state / 'preserved-v4.json').read_bytes(),
                          'weather probe changed saved state')
                    check(not (state / 'api-cooldowns.json').exists(), 'HTTP attempted during simulation')
                control('stop')
                check(engine.wait(timeout=10) == 0, 'engine did not exit cleanly')
            finally:
                if engine.poll() is None:
                    engine.kill()
        check(not (state / 'lighting.lock').exists(), 'unexpected lighting lease')


def smoke(package, home, args):
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'UNDERGLOW_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), XDG_DATA_HOME=str(home / 'data'), XDG_CONFIG_HOME=str(home / 'config'),
               XDG_CACHE_HOME=str(home / 'cache'), XDG_STATE_HOME=str(home / 'state'))

    def verify(folder, examples):
        exercise(folder, examples, home, env, args.previous_bin, args.previous_v3_bin, args.engine_only)
        check_weather_output(folder, home, env, live=False)
        if not args.engine_only:
            check_command_editor(folder, home, env)
            check_scale_editors(folder, home, env)
        check_command_output(folder, home, env, previous=args.previous_v4_bin)
        check_scale_rollback(folder, examples, home, env, args.previous_v5_bin)
        check_condition_rollback(folder, examples, home, env, args.previous_v8_bin)
        check_wash_output(folder, examples, home, env)
        if args.live_wash:
            check_wash_output(folder, examples, home, env, live=True)
        if args.live_weather:
            check_weather_output(folder, home, env, live=True)
        if args.live_disk:
            check_command_output(folder, home, env, live=True)
        return {p.name: p.read_bytes() for p in (home / 'runtime').glob('*.json')}

    if platform.system() == 'Darwin':
        folder, examples = install_mac(package, home)
        verify(folder, examples)
    else:
        checksum(package, package.with_name(package.name + '.sha256'))
        with tarfile.open(package) as archive:
            archive.extractall(home, filter='data')
        unpacked = home / 'underglow'
        prefix = home / 'Test Installation'
        desktop = home / 'data/applications/app.underglow.studio.desktop'
        # Never contact the user's service manager, even to query status.
        stub = home / 'systemctl'
        stub.write_text('#!/bin/sh\ncase "$2" in is-enabled|is-active) exit 1;; esac\ntouch "$HOME/unexpected-service"; exit 1\n')
        stub.chmod(0o700)
        env['PATH'] = str(home) + os.pathsep + env['PATH']

        def manage(action):
            subprocess.run([sys.executable, unpacked / 'install.py', action, '--prefix', prefix, '--apply'],
                           env=env, cwd=home, check=True)

        manage('install')
        subprocess.run(['desktop-file-validate', desktop], check=True)
        check(f'Exec="{prefix}/bin/underglow-studio"' in desktop.read_text(), 'wrong desktop entry')
        state = verify(prefix / 'bin', prefix / 'share/wooting-signals/examples')
        manage('install')
        manage('uninstall')
        check(not prefix.exists() and not desktop.exists(), 'uninstall left a launcher or prefix')
        for name, prior in state.items():
            check((home / 'runtime' / name).read_bytes() == prior, 'uninstall changed ' + name)
    for name in ('Library/LaunchAgents', 'config/systemd', 'unexpected-service'):
        check(not (home / name).exists(), 'unexpected login integration')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path, help='macOS build directory or Linux tar.gz')
    parser.add_argument('--previous-bin', type=Path, help='trusted previous v2 package binary directory')
    parser.add_argument('--previous-v3-bin', type=Path, help='trusted pre-API dashboard binary directory')
    parser.add_argument('--previous-v4-bin', type=Path, help='trusted pre-command weather binary directory')
    parser.add_argument('--previous-v5-bin', type=Path, help='trusted pre-scale 9.6 binary directory')
    parser.add_argument('--previous-v8-bin', type=Path, help='trusted pre-conditions v8 binary directory')
    parser.add_argument('--live-wash', action='store_true',
                        help='send one Berlin test and two scheduled readings one minute apart outside CI')
    parser.add_argument('--engine-only', action='store_true', help='omit WebView probes on headless hosts')
    parser.add_argument('--live-disk', action='store_true',
                        help='run one reviewed default system df test and one scheduled reading outside CI')
    parser.add_argument('--live-weather', action='store_true',
                        help='send one Berlin test and one scheduled refresh to Open-Meteo outside CI')
    args = parser.parse_args()
    if (args.live_weather or args.live_disk or args.live_wash) and 'CI' in os.environ:
        parser.error('live probes disabled in CI')
    for name in ('previous_bin', 'previous_v3_bin', 'previous_v4_bin', 'previous_v5_bin', 'previous_v8_bin'):
        if path := getattr(args, name):
            setattr(args, name, path.resolve())
    with tempfile.TemporaryDirectory(prefix='ugs-', dir='/tmp') as tmp:
        smoke(args.package.resolve(), Path(tmp), args)
    print('Studio package passed installation, persistence, rollback and shutdown checks.',
          'WebView NOT tested.' if args.engine_only else 'WebView passed.')
