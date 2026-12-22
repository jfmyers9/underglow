#!/usr/bin/env python3
"""Build a matched native Studio test package. Never install, enable login or publish."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

import collect_rust_notices as crates
import release

ROOT = release.ROOT
WEB = ROOT / 'studio'


def check_exports(path, prefix, names):
    # Check the entry points without loading a vendor library or opening USB.
    flags = ['-gU'] if platform.system() == 'Darwin' else ['-D', '--defined-only']
    symbols = {line.split()[-1].removeprefix('_') for line in
               release.run('nm', *flags, path).splitlines() if line.strip()}
    missing = sorted({prefix + name for name in names} - symbols)
    if missing:
        raise ValueError(f'{path} missing SDK exports: {missing}')


def frontend_notices(web, out):
    lock = json.loads((web / 'package-lock.json').read_text())
    records = {}
    for key, package in lock['packages'].items():
        if not key or package.get('dev'):
            continue
        directory = web / key
        if not directory.resolve().is_relative_to((web / 'node_modules').resolve()):
            raise ValueError('unexpected npm dependency path: ' + key)
        actual = json.loads((directory / 'package.json').read_text())
        if (key.split('node_modules/')[-1] != actual['name']
                or package['version'] != actual['version'] or actual.get('license') != package.get('license')):
            raise ValueError('installed frontend dependency differs from lock: ' + key)
        texts = {}
        for path in sorted(directory.glob('LICENSE*')):
            if path.is_file() and not path.is_symlink() and path.stat().st_size:
                texts[path.name] = path.read_text()
        if not texts or not package.get('license'):
            raise ValueError('missing frontend dependency license: ' + key)
        records[key] = {k: package[k] for k in ('version', 'license', 'integrity')}
        records[key]['texts'] = texts
    (out / 'frontend-licenses.json').write_text(json.dumps(records, indent=2) + '\n')
    return list(records)


def rust_notices(out):
    # Use both resolved, target-specific graphs. Keep unreviewed evidence
    # separate from the strict distribution audit and its pinned policy.
    target = next(line.split()[1] for line in release.run('rustc', '-vV').splitlines()
                  if line.startswith('host:'))
    records = {}
    sources = {}
    for root, features in [(ROOT, ['--features', 'gui']), (WEB / 'src-tauri', [])]:
        lock = tomllib.loads((root / 'Cargo.lock').read_text())
        checksums = {(p['name'], p['version']): p['checksum'] for p in lock['package']
                     if p.get('source') == crates.REGISTRY}
        metadata = json.loads(release.run('cargo', 'metadata', '--locked', '--format-version', '1',
                                          '--filter-platform', target, '--manifest-path', root / 'Cargo.toml', *features))
        for package in crates.selected_packages(metadata):
            if package['source'] is None:
                continue
            name, version = package['name'], package['version']
            key = name + '-' + version
            if package['source'] != crates.REGISTRY:
                raise ValueError('non-registry package needs separate review: ' + key)
            checksum = checksums[name, version]
            if key in records:
                if records[key]['sha256'] != checksum:
                    raise ValueError('crate checksum differs between builds: ' + key)
                continue
            registry = Path(package['manifest_path']).parents[1]
            archive = registry.parents[1] / 'cache' / registry.name / (key + '.crate')
            files = crates.archive_files(archive, checksum, key)
            texts = {path: data.decode('utf-8', errors='replace') for path, data in files.items()
                     if crates.NOTICE.match(Path(path).name) and b'\0' not in data}
            if not texts or 'MPL-2.0' in (package['license'] or ''):
                sources[key] = archive
            records[key] = {'license': package['license'], 'sha256': checksum, 'texts': texts,
                            'source': f'https://crates.io/crates/{name}/{version}'}
    with zipfile.ZipFile(out / 'crate-sources.zip', 'w') as bundle:
        for key, path in sorted(sources.items()):
            raw = path.read_bytes()
            if crates.sha256(raw) != records[key]['sha256']:
                raise ValueError('crate changed during collection: ' + key)
            bundle.writestr(key + '.crate', raw)
    (out / 'rust-licenses.json').write_text(json.dumps(records, indent=2) + '\n')
    return sorted(records), sorted(k for k, v in records.items() if not v['texts'])


def notices(args, fixture):
    directory = args.notices
    directory.mkdir()
    shutil.copy2(ROOT / 'LICENSE', directory / 'APPLICATION-LICENSE.txt')
    shutil.copy2(ROOT / 'packaging/licenses/MPL-2.0.txt', directory / 'MPL-2.0.txt')
    shutil.copy2(ROOT / 'docs/studio-testing.md', directory / 'STUDIO.md')
    for name in ('api-sources.md', 'command-sources.md', 'setup-format.md'):
        text = (ROOT / 'docs' / name).read_text()
        (directory / name).write_text(text.replace('(studio-testing.md#', '(STUDIO.md#'))
    frontend = frontend_notices(WEB, directory)
    rust, pending = rust_notices(directory)
    mapping = {name: 'APPLICATION-LICENSE.txt' for name in
               ('underglow', 'underglow-studio', 'underglow-gui', 'underglow-service')}
    darwin = platform.system() == 'Darwin'
    suffix = 'dylib' if darwin else 'so'
    for sdk in ('libwooting-rgb-sdk.', 'libwooting_analog_sdk_dist.'):
        mapping[sdk + suffix] = 'NOTICES.md'
    if darwin and not fixture:
        for dep, lib, names in [('hidapi', 'libhidapi.0.dylib', ['LICENSE-bsd.txt', 'AUTHORS.txt']),
                                ('libusb', 'libusb-1.0.0.dylib', ['COPYING', 'AUTHORS'])]:
            root = Path(release.run('brew', '--prefix', dep))
            for name in names:
                shutil.copy2(root / name, directory / (dep + '-' + name))
            mapping[lib] = dep + '-' + names[0]
    if not darwin:
        for lib, package in [('libgcc_s.so.1', 'libgcc-s1'), ('libhidapi-hidraw.so.0', 'libhidapi-hidraw0'),
                             ('libudev.so.1', 'libudev1'), ('libcap.so.2', 'libcap2')]:
            copyright_file = Path('/usr/share/doc') / package / 'copyright'
            if copyright_file.is_file():
                mapping[lib] = package + '-copyright.txt'
                shutil.copy2(copyright_file, directory / mapping[lib])
    (directory / 'native-licenses.json').write_text(json.dumps(mapping, indent=2) + '\n')
    rgb = release.run('git', '-C', ROOT, 'rev-parse', 'HEAD:external/wooting-rgb-sdk')
    rgb_repo = release.run('git', '-C', ROOT, 'config', '--blob', 'HEAD:.gitmodules', '--get',
                           'submodule.external/wooting-rgb-sdk.url').removesuffix('.git')
    sdks = ('Synthetic CI SDKs only. This fixture cannot operate a keyboard.' if fixture else
            'Wooting RGB and Analog SDKs, MPL-2.0. See MPL-2.0.txt and the source revisions.\n'
            f'{rgb_repo}/tree/{rgb}\n'
            'https://github.com/WootingKb/wooting-analog-sdk/tree/v0.9.1')
    providers = ('macOS uses libc for Mach memory statistics and objc2-core-foundation and '
                 'objc2-io-kit for IOPowerSources. Apple frameworks are supplied by macOS.'
                 if darwin else 'Linux uses sysinfo for physical memory and reads battery counters '
                 'from /sys/class/power_supply. No additional battery service is bundled.')
    (directory / 'NOTICES.md').write_text(
        '# Underglow Studio — local testing only\n\nDo not distribute. Review pending.\n\n'
        'Application MIT terms are in APPLICATION-LICENSE.txt. This is an independent project.\n'
        'See frontend-licenses.json for installed npm runtime notices and rust-licenses.json for the '
        'combined target Cargo graphs including build dependencies. studio-dependencies.json lists '
        'crates without packaged notice text. See crate-sources.zip for their original archives '
        'and the MPL-2.0 crates. Native source correspondence, SDK internals, Rust runtimes '
        'and license choices still require the distribution audit.\n\n'
        'Public HTTPS APIs only. TLS uses rustls, ring and webpki-roots. See api-sources.md.\n'
        'Disk usage uses the system df utility, which is not bundled. Only approve trusted programs. '
        'They run with your account permissions. See command-sources.md.\n'
        'Weather data by [Open-Meteo](https://open-meteo.com/) under '
        '[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). '
        'The Berlin fixture is trimmed and its time is adjusted during simulation. See STUDIO.md.\n\n'
        'CPU monitoring uses sysinfo. ' + providers + '\n\n' + sdks + '\n')
    report = {'schema_version': 1, 'status': 'local-test-only', 'fixture': fixture,
              'inputs': release.studio_inputs(args), 'frontend': frontend, 'rust': rust,
              'missing_crate_text': pending, 'files': {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
                                                       for p in sorted(directory.iterdir())}}
    (directory / 'studio-dependencies.json').write_text(json.dumps(report, indent=2) + '\n')
    print(f'Notices collected for {len(frontend)} frontend and {len(rust)} Rust packages. '
          f'{len(pending)} crates without packaged texts. Local testing only.', flush=True)


def run(*cmd):
    subprocess.run(cmd, cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--rgb-sdk', type=Path, required=True)
    parser.add_argument('--analog-sdk', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True, help='new directory on macOS, new .tar.gz on Linux')
    parser.add_argument('--minimum-os', default=platform.mac_ver()[0] or '13.0')
    parser.add_argument('--fixture', action='store_true', help='synthetic SDKs for CI only')
    args = parser.parse_args()
    system = platform.system()
    if system not in ('Linux', 'Darwin'):
        parser.error('build on the target OS')
    if not args.rgb_sdk.is_file() or not args.analog_sdk.is_file():
        parser.error('supply RGB and Analog SDK libraries for this host')
    if not args.fixture:
        sdk = ROOT / 'external/wooting-rgb-sdk'
        if (not (sdk / '.git').exists() or release.run('git', '-C', sdk, 'rev-parse', 'HEAD')
                != release.run('git', '-C', ROOT, 'rev-parse', 'HEAD:external/wooting-rgb-sdk')):
            parser.error('initialize the pinned RGB SDK submodule before packaging')
        check_exports(args.rgb_sdk, 'wooting_rgb_', ['kbd_connected', 'close',
                      'array_update_keyboard', 'array_auto_update', 'array_set_full', 'device_info', 'device_layout',
                      'direct_set_lightbar_colors', 'direct_reset_lightbar'])
        check_exports(args.analog_sdk, 'wooting_analog_', ['version_semver', 'initialise', 'uninitialise',
                      'set_keycode_mode', 'get_connected_devices_info', 'read_full_buffer_device'])
    if args.output.exists() or args.output.is_symlink() or (system == 'Linux' and not args.output.name.endswith('.tar.gz')):
        parser.error('choose a new output directory on macOS or a new .tar.gz on Linux')
    args.output = args.output.absolute()
    args.rgb_sdk, args.analog_sdk = args.rgb_sdk.resolve(), args.analog_sdk.resolve()
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
    if (tomllib.loads((WEB / 'src-tauri/Cargo.toml').read_text())['package']['version'] != version
            or json.loads((WEB / 'package.json').read_text())['version'] != version):
        parser.error('Studio, frontend and engine versions differ')
    run('npm', '--prefix', 'studio', 'ci', '--no-fund', '--no-audit')
    run('npm', '--prefix', 'studio', 'run', 'build')
    run('cargo', 'build', '--release', '--locked', '--features', 'gui', '--bins', '--target-dir', 'target')
    run('cargo', 'build', '--release', '--locked', '--manifest-path', 'studio/src-tauri/Cargo.toml',
        '--target-dir', 'studio/src-tauri/target', *(['--features', 'fixture-smoke'] if args.fixture else []))
    args.binary = ROOT / 'target/release/underglow'
    args.gui = args.binary.with_name('underglow-gui')
    args.service = args.binary.with_name('underglow-service')
    args.studio = WEB / 'src-tauri/target/release/underglow-studio'
    with tempfile.TemporaryDirectory(prefix='ug-notices-') as scratch:
        args.notices = Path(scratch) / 'notices'
        notices(args, args.fixture)
        cmd = [sys.executable, 'packaging/macos.py' if system == 'Darwin' else 'packaging/release.py',
               '--binary', args.binary, '--gui', args.gui, '--studio', args.studio, '--output', args.output,
               '--notices', args.notices, '--rgb-sdk', args.rgb_sdk, '--analog-sdk', args.analog_sdk]
        if system == 'Darwin':
            cmd.extend(['--service', args.service, '--identifier', 'app.underglow.studio',
                        '--architecture', platform.machine(), '--minimum-os', args.minimum_os,
                        '--version', version, '--local-test'])
        run(*cmd)


if __name__ == '__main__':
    main()
