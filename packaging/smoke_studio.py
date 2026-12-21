#!/usr/bin/env python3
"""Check a trusted local package with an isolated home, blocked SDKs and real WebView."""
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
    shutil.copytree(package / app.name, app, symlinks=True)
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
    root = Path(__file__).resolve().parents[1]
    state = home / 'api-smoke'
    state.mkdir(mode=0o700)
    fixture = root / 'tests/fixtures/api-series.json'
    draft = root / 'examples/api-series.json'

    def api(*args):
        result = subprocess.run([folder / 'underglow', 'api-dev', '--state-dir', state,
                                 '--fixture', fixture, *args], cwd=home, check=True,
                                env=dict(env, WOOTING_DEV_SIMULATION='1'),
                                text=True, capture_output=True, timeout=10)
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


def exercise(folder, examples, home, env, previous_bin):
    for name in ('underglow', 'underglow-gui', 'underglow-service', 'underglow-studio'):
        check(os.access(folder / name, os.X_OK), 'missing executable: ' + name)
    state = home / 'runtime'
    env = dict(env, WOOTING_STATE_DIR=str(state),
               WOOTING_ANALOG_SDK_PATH=str(home / 'missing-analog'),
               WOOTING_RGB_SDK_PATH=str(home / 'missing-rgb'))

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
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
        marker = {('api',): 'Studio API builder passed', ('dashboard',): '20 dashboard masks passed',
                  (): 'CPU and RAM active'}[args]
        check(app.returncode == 0 and marker in app.stdout,
              'WebView did not complete: ' + app.stderr + app.stdout)
        print(app.stdout.strip())
        control('studio-info')

    def verify_saved(expected):
        check(control('setup', 'show')['setup']['document'] == expected, 'wrong active setup')
        check(control('library', 'get', expected['id'])['library']['document'] == expected,
              'library differs from active setup')

    notices = examples.parent / 'notices' if platform.system() == 'Darwin' else examples.parent
    crates = json.loads((notices / 'studio-dependencies.json').read_text())['rust']
    providers = ['sysinfo', 'rustls', 'httparse', 'httpdate', 'time']
    if platform.system() == 'Darwin':
        providers.extend(['objc2-core-foundation', 'objc2-io-kit'])
    for provider in providers:
        check(any(c.startswith(provider + '-') for c in crates), 'missing notice for ' + provider)

    check_api_sources(folder, home, env)
    probe_credential_service(env)

    # Both SDK overrides are authoritative missing files. Only the initial
    # saves need normal mode. Every WebView runs against a paused simulation.
    current = state / 'state.json'
    for step in ('save', 'live', 'dashboard', 'v2', 'v1', 'recover'):
        print('Checking', step, flush=True)
        if step != 'save':
            env['WOOTING_DEV_SIMULATION'] = '1'
        cli = (previous_bin if previous_bin and step == 'v2' else folder) / 'underglow'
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
                else:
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
                control('stop')
                check(engine.wait(timeout=10) == 0, 'engine did not exit cleanly')
            finally:
                if engine.poll() is None:
                    engine.kill()
        check(not (state / 'lighting.lock').exists(), 'unexpected lighting lease')
    return current.read_bytes()


def smoke(package, home, previous_bin):
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), XDG_DATA_HOME=str(home / 'data'), XDG_CONFIG_HOME=str(home / 'config'),
               XDG_CACHE_HOME=str(home / 'cache'), XDG_STATE_HOME=str(home / 'state'))
    if platform.system() == 'Darwin':
        folder, examples = install_mac(package, home)
        exercise(folder, examples, home, env, previous_bin)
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
        state = exercise(prefix / 'bin', prefix / 'share/wooting-signals/examples', home, env, previous_bin)
        manage('install')
        manage('uninstall')
        check(not prefix.exists() and not desktop.exists(), 'uninstall left a launcher or prefix')
        check((home / 'runtime/state.json').read_bytes() == state, 'uninstall changed saved setup')
    for name in ('Library/LaunchAgents', 'config/systemd', 'unexpected-service'):
        check(not (home / name).exists(), 'unexpected login integration')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path, help='macOS build directory or Linux tar.gz')
    parser.add_argument('--previous-bin', type=Path, help='trusted previous v2 package binary directory')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='ugs-', dir='/tmp') as tmp:
        smoke(args.package.resolve(), Path(tmp), args.previous_bin.resolve() if args.previous_bin else None)
    print('Studio package passed installation, persistence, WebView, rollback and shutdown checks.')
