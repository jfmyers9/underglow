#!/usr/bin/env python3
"""Compare release-engine frame intervals with live providers and a non-HID RGB fixture."""
import argparse
import concurrent.futures
import json
import math
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def measure(home, sdk, profile, fps, seconds):
    home.mkdir()
    log = home / 'frames'
    state = home / 'runtime'
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), WOOTING_STATE_DIR=str(state), UNDERGLOW_TEST_RGB_LOG=str(log),
               WOOTING_RGB_SDK_PATH=str(sdk), WOOTING_ANALOG_SDK_PATH=str(home / 'absent'))
    cli = ROOT / 'target/release/underglow'

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
        if result.returncode:
            raise RuntimeError(result.stderr + result.stdout)
        return json.loads(result.stdout)

    def snapshot():
        samples = control('preview')['samples']
        rss = int(subprocess.check_output(['ps', '-o', 'rss=', '-p', str(engine.pid)]))
        return {k: int(v['sequence']) for k, v in samples.items()}, rss

    with subprocess.Popen([cli, 'engine', '--paused', '--config', ROOT / 'examples/layers-profile.toml'],
                          env=env, cwd=home, stdout=subprocess.DEVNULL) as engine:
        try:
            deadline = time.monotonic() + 10
            while not (state / 'control.sock').exists():
                if engine.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError('isolated engine did not start')
                time.sleep(.05)
            info = control('studio-info')['studio']
            active = info['active_setup']
            control('studio-save', '--generation', info['generation'], '--id', active['id'],
                    '--revision', str(active['revision']), '--library-revision',
                    str(info['library_revision']), '--mode', 'create',
                    data=(ROOT / 'examples' / (profile + '.json')).read_text())
            control('settings', '--fps', str(fps))
            control('resume')
            time.sleep(2)
            before, rss = snapshot()
            offset = log.stat().st_size
            time.sleep(seconds)
            end = log.stat().st_size
            after, final = snapshot()
            control('pause')
            control('stop')
            if engine.wait(timeout=10) or log.read_text().splitlines()[-1] != 'close':
                raise RuntimeError('fixture was not released')
        finally:
            if engine.poll() is None:
                engine.kill()

    ticks = [int(s[5:]) for s in log.read_bytes()[offset:end].splitlines() if s.startswith(b'tick ')]
    if len(ticks) < 2:
        raise RuntimeError('no fixture frames')
    gaps = sorted((b - a) / 1e6 for a, b in zip(ticks, ticks[1:]))
    return dict(profile=profile, fps=fps, frames=len(ticks), seconds=seconds,
                mean_ms=round(sum(gaps) / len(gaps), 3),
                p95_ms=round(gaps[math.ceil(.95 * len(gaps)) - 1], 3),
                max_ms=round(max(gaps), 3),
                missed=sum(max(0, round(g * fps / 1000) - 1) for g in gaps),
                publications={k: after[k] - v for k, v in before.items()},
                rss_start_kib=rss, rss_delta_kib=final - rss)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--seconds', type=int, default=600)
    parser.add_argument('--parallel', action='store_true', help='run all four isolated engines together')
    args = parser.parse_args()
    if args.seconds < 1:
        parser.error('duration must be positive')
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='ugperf-') as temp:
        root = Path(temp)
        sdk = root / 'fixture.so'
        flags = ['-dynamiclib'] if platform.system() == 'Darwin' else ['-shared', '-fPIC']
        subprocess.run(['cc', *flags, '-DFRAME_TIMING', ROOT / 'tests/fixtures/fake_rgb_sdk.c',
                        '-o', sdk], check=True)
        with concurrent.futures.ThreadPoolExecutor(4 if args.parallel else 1) as pool:
            jobs = [pool.submit(measure, root / f'{name}-{fps}', sdk, name, fps, args.seconds)
                    for name in ('cpu-meter', 'system-dashboard') for fps in (30, 60)]
            print(json.dumps([job.result() for job in jobs], indent=2))
