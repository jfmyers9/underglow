#!/usr/bin/env python3
"""Check a trusted local package with an isolated home, a fake RGB SDK and real WebView."""
import argparse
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


def exercise(folder, examples, home, env, previous_bin, previous_v3_bin):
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
          all((notices / n).is_file() for n in ['api-sources.md', 'setup-format.md']), 'missing API notices')
    crates = report['rust']
    providers = ['sysinfo', 'rustls', 'ring', 'webpki-roots', 'httparse', 'httpdate', 'time']
    if platform.system() == 'Darwin':
        providers.extend(['objc2-core-foundation', 'objc2-io-kit'])
    for provider in providers:
        check(any(c.startswith(provider + '-') for c in crates), 'missing notice for ' + provider)

    if report['fixture']:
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
    return {n: (state / n).read_bytes() for n in ('state.json', 'api-sources.json', 'state.before-api-signals.json')}


def smoke(package, home, previous_bin, previous_v3_bin, live):
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'UNDERGLOW_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), XDG_DATA_HOME=str(home / 'data'), XDG_CONFIG_HOME=str(home / 'config'),
               XDG_CACHE_HOME=str(home / 'cache'), XDG_STATE_HOME=str(home / 'state'))

    def verify(folder, examples):
        saved = exercise(folder, examples, home, env, previous_bin, previous_v3_bin)
        check_weather_output(folder, home, env, live=False)
        if live:
            check_weather_output(folder, home, env, live=True)
        return saved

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
    parser.add_argument('--live-weather', action='store_true',
                        help='send one Berlin test and one scheduled refresh to Open-Meteo outside CI')
    args = parser.parse_args()
    if args.live_weather and 'CI' in os.environ:
        parser.error('live weather disabled in CI')
    with tempfile.TemporaryDirectory(prefix='ugs-', dir='/tmp') as tmp:
        smoke(args.package.resolve(), Path(tmp), args.previous_bin.resolve() if args.previous_bin else None,
              args.previous_v3_bin.resolve() if args.previous_v3_bin else None, args.live_weather)
    print('Studio package passed installation, persistence, WebView, rollback and shutdown checks.')
