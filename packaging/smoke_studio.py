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


def exercise(folder, examples, home, env):
    for name in ('underglow', 'underglow-gui', 'underglow-service', 'underglow-studio'):
        check(os.access(folder / name, os.X_OK), 'missing executable: ' + name)
    state = home / 'runtime'
    env = dict(env, WOOTING_STATE_DIR=str(state),
               WOOTING_ANALOG_SDK_PATH=str(home / 'missing-analog'),
               WOOTING_RGB_SDK_PATH=str(home / 'missing-rgb'))
    cli = folder / 'underglow'

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
        check(result.returncode == 0, result.stderr + result.stdout)
        reply = json.loads(result.stdout)
        check(reply['ok'] and reply['status']['state'] == 'paused', 'unexpected engine state')
        return reply

    # First save must take the normal migration path. Both overrides are
    # authoritative nonexistent files, and every start is explicitly paused.
    for step in ('save', 'reopen', 'rollback'):
        if step == 'reopen':
            env['WOOTING_DEV_SIMULATION'] = '1'
        if step == 'rollback':
            (state / 'state.json').rename(state / 'preserved-v3.json')
            shutil.copy2(state / 'state.before-signals.json', state / 'state.json')
        with subprocess.Popen([cli, 'engine', '--paused'], env=env, cwd=home) as engine:
            try:
                deadline = time.monotonic() + 12
                while not (state / 'control.sock').exists():
                    check(engine.poll() is None and time.monotonic() < deadline, 'engine did not start')
                    time.sleep(.05)
                info = control('studio-info')['studio']
                active = info['active_setup']
                check('studio-save' in info['features'] and
                      ('studio-resume' in info['features']) == (step == 'save'),
                      'wrong engine capabilities')
                if step == 'save':
                    original = control('setup', 'show')['setup']['document']
                    before = (state / 'state.json').read_bytes()
                    saved = control('studio-save', '--generation', info['generation'], '--id', active['id'],
                                    '--revision', str(active['revision']), '--library-revision',
                                    str(info['library_revision']), '--mode', 'create',
                                    data=(examples / 'cpu-memory.json').read_text())['setup']['document']
                    check((state / 'state.before-signals.json').read_bytes() == before, 'bad v1 backup')
                elif step == 'reopen':
                    check(control('setup', 'show')['setup']['document'] == saved, 'setup lost after restart')
                    check(control('library', 'get', saved['id'])['library']['document'] == saved,
                          'library differs from active setup')
                    app = subprocess.run([folder / 'underglow-studio', '--smoke-test'], cwd=home, env=env,
                                         capture_output=True, text=True, timeout=40)
                    check(app.returncode == 0 and 'Studio smoke: CPU and RAM active' in app.stdout,
                          'WebView did not deliver a live CPU and RAM frame: ' + app.stderr)
                    control('studio-info')
                else:
                    check(control('setup', 'show')['setup']['document'] == original, 'rollback lost original setup')
                control('stop')
                check(engine.wait(timeout=10) == 0, 'engine did not exit cleanly')
            finally:
                if engine.poll() is None:
                    engine.kill()
    check(not (state / 'lighting.lock').exists(), 'unexpected lighting lease')
    return (state / 'state.json').read_bytes()


def smoke(package, home):
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), XDG_DATA_HOME=str(home / 'data'), XDG_CONFIG_HOME=str(home / 'config'),
               XDG_CACHE_HOME=str(home / 'cache'), XDG_STATE_HOME=str(home / 'state'))
    if platform.system() == 'Darwin':
        folder, examples = install_mac(package, home)
        exercise(folder, examples, home, env)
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
        state = exercise(prefix / 'bin', prefix / 'share/wooting-signals/examples', home, env)
        manage('install')
        manage('uninstall')
        check(not prefix.exists() and not desktop.exists(), 'uninstall left a launcher or prefix')
        check((home / 'runtime/state.json').read_bytes() == state, 'uninstall changed saved setup')
    for name in ('Library/LaunchAgents', 'config/systemd', 'unexpected-service'):
        check(not (home / name).exists(), 'unexpected login integration')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path, help='macOS build directory or Linux tar.gz')
    with tempfile.TemporaryDirectory(prefix='ugs-', dir='/tmp') as tmp:
        smoke(parser.parse_args().package.resolve(), Path(tmp))
    print('Studio package passed installation, persistence, WebView, rollback and shutdown checks.')
