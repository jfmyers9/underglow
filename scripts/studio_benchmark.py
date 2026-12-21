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

import studio_weather

ROOT = Path(__file__).resolve().parents[1]


def measure(home, sdk, profile, fps, seconds):
    home.mkdir()
    log = home / 'frames'
    state = home / 'runtime'
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), WOOTING_STATE_DIR=str(state), UNDERGLOW_TEST_RGB_LOG=str(log),
               WOOTING_RGB_SDK_PATH=str(sdk), WOOTING_ANALOG_SDK_PATH=str(home / 'absent'))
    api = profile in ('healthy', 'stalled')
    env.update(CI='1', UNDERGLOW_FIXTURE_BENCH=profile)
    cli = ROOT / 'target/release/underglow'

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
        if result.returncode:
            raise RuntimeError(result.stderr + result.stdout)
        return json.loads(result.stdout)

    def memory():
        return int(subprocess.check_output(['ps', '-o', 'rss=', '-p', str(engine.pid)]))

    def snapshot():
        preview = control('preview')
        samples = preview['samples']
        if api:
            meters = preview['preview']['meters']
            counts = [meters[k]['lit_count'] for k, _, _ in studio_weather.FIELDS]
            if counts != ([4, 9, 0] if profile == 'healthy' else [0, 0, 0]):
                raise RuntimeError('wrong weather output')
            if any(meters[k]['health'] != 'ready' for k in ('cpu-row', 'ram-row')):
                raise RuntimeError('API workload interrupted system monitoring')
        return {k: int(v['sequence']) for k, v in samples.items()}, memory()

    events = home / 'events'
    command = [cli, 'engine', '--paused', '--config', ROOT / 'examples/layers-profile.toml']
    with events.open('w') as stderr, subprocess.Popen(
            command, env=env, cwd=home, stdout=subprocess.DEVNULL, stderr=stderr) as engine:
        try:
            deadline = time.monotonic() + 10
            while not (state / 'control.sock').exists():
                if engine.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError('isolated engine did not start')
                time.sleep(.05)
            if api:
                expected, _ = studio_weather.prepare(state, mixed=True)
            else:
                info = control('studio-info')['studio']
                active = info['active_setup']
                control('studio-save', '--generation', info['generation'], '--id', active['id'],
                        '--revision', str(active['revision']), '--library-revision',
                        str(info['library_revision']), '--mode', 'create',
                        data=(ROOT / 'examples' / (profile + '.json')).read_text())
            control('settings', '--fps', str(fps))
            if api:
                studio_weather.request(state, 'studio-resume', expected=expected)
            else:
                control('resume')
            time.sleep(2)
            before, rss = snapshot()
            offset = log.stat().st_size
            history = [rss]
            finish = time.monotonic() + seconds
            while finish - time.monotonic() > 30:
                time.sleep(30)
                history.append(memory())
            time.sleep(max(0, finish - time.monotonic()))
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
    inflight = peak = requests = timeouts = 0
    parse_us = []
    for line in events.read_text().splitlines():
        if line == 'fixture-start':
            requests += 1
            inflight += 1
            peak = max(peak, inflight)
        elif line.startswith('fixture-parse-ns '):
            parse_us.append(int(line.split()[1]) / 1000)
            inflight -= 1
        elif line == 'fixture-timeout':
            timeouts += 1
            inflight -= 1
    if peak != int(api) or (profile == 'healthy' and (not parse_us or timeouts or inflight)):
        raise RuntimeError('unexpected fixture scheduling')
    if profile == 'healthy' and requests > 1 + (seconds + 3) // 60:
        raise RuntimeError('shared fields exceeded one poll per interval')
    if profile == 'stalled' and (parse_us or (seconds >= 12 and not timeouts)):
        raise RuntimeError('expected stalled transport')
    if seconds >= 3 and any(after[k] <= before[k] for k in ('cpu.usage', 'memory.usage') if k in before):
        raise RuntimeError('system readings stopped')
    return dict(profile=profile, fps=fps, frames=len(ticks), seconds=seconds,
                requests=requests, timeouts=timeouts, peak_inflight=peak,
                parse_mean_us=round(sum(parse_us) / len(parse_us), 2) if parse_us else None,
                mean_ms=round(sum(gaps) / len(gaps), 3),
                p95_ms=round(gaps[math.ceil(.95 * len(gaps)) - 1], 3),
                max_ms=round(max(gaps), 3),
                missed=sum(max(0, round(g * fps / 1000) - 1) for g in gaps),
                publications={k: after[k] - v for k, v in before.items()},
                rss_samples_kib=history + [final], rss_start_kib=rss, rss_delta_kib=final - rss)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--seconds', type=int, default=600)
    parser.add_argument('--parallel', action='store_true', help='run all isolated engines together')
    parser.add_argument('--profiles', nargs='+', choices=['cpu-meter', 'system-dashboard', 'healthy', 'stalled'],
                        default=['system-dashboard', 'healthy', 'stalled'])
    args = parser.parse_args()
    if args.seconds < 1:
        parser.error('duration must be positive')
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='ugperf-') as temp:
        root = Path(temp)
        sdk = root / 'fixture.so'
        flags = ['-dynamiclib'] if platform.system() == 'Darwin' else ['-shared', '-fPIC']
        subprocess.run(['cc', *flags, '-DFRAME_TIMING', ROOT / 'tests/fixtures/fake_rgb_sdk.c',
                        '-o', sdk], check=True)
        with concurrent.futures.ThreadPoolExecutor(6 if args.parallel else 1) as pool:
            jobs = [pool.submit(measure, root / f'{name}-{fps}', sdk, name, fps, args.seconds)
                    for name in dict.fromkeys(args.profiles) for fps in (30, 60)]
            print(json.dumps([job.result() for job in jobs], indent=2))
