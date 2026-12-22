#!/usr/bin/env python3
"""Compare release-engine frame intervals with live providers and a non-HID RGB fixture."""
import argparse
import concurrent.futures
import copy
import json
import math
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import time

import studio_commands
import studio_weather

ROOT = Path(__file__).resolve().parents[1]


CONDITIONS = ('battery-pulse', 'battery-context', 'conditions-max')


def document(profile):
    if profile != 'conditions-max':
        return json.loads((ROOT / 'examples' / (profile + '.json')).read_text())
    # Keep every renderer active even on a VM without a battery. Sixteen IDs
    # share two system workers, exercising 512 evaluations per publication.
    doc = document('battery-pulse')
    doc.update(id=profile, name='Maximum conditions', schema_version=9)
    doc['signals'] = [dict(doc['signals'][0], id=f's{i}', name=f'Signal {i}',
                           metric='cpu.usage' if i % 2 else 'memory.usage') for i in range(16)]
    template, = doc['layers']
    doc['layers'] = []
    for i in range(64):
        layer = copy.deepcopy(template)
        layer.update(id=f'layer-{i}', name=f'Pulse {i}', show_when={
            'match': 'all' if i % 2 else 'any',
            'conditions': [dict(signal_id=f's{(i+j) % 16}', op='gte', value_milli=0) for j in range(8)]})
        layer['renderer']['signal_id'] = f's{i % 16}'
        doc['layers'].append(layer)
    return doc


def cpu_seconds(pid):
    # Process CPU, independent of the other parallel benchmark engines.
    if platform.system() == 'Linux':
        fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK')
    clock = subprocess.check_output(['ps', '-o', 'time=', '-p', str(pid)], text=True)
    return sum(float(part) * 60**i for i, part in enumerate(reversed(clock.strip().split(':'))))


def measure(home, sdk, profile, fps, seconds):
    home.mkdir()
    log = home / 'frames'
    state = home / 'runtime'
    env = {k: v for k, v in os.environ.items() if not k.startswith(('WOOTING_', 'DYLD_', 'LD_'))}
    env.update(HOME=str(home), WOOTING_STATE_DIR=str(state), UNDERGLOW_TEST_RGB_LOG=str(log),
               WOOTING_RGB_SDK_PATH=str(sdk), WOOTING_ANALOG_SDK_PATH=str(home / 'absent'))
    disk = profile in ('command', 'command-stalled')
    wash = profile in ('wash', 'wash-stalled')
    api = disk or wash or profile in ('healthy', 'stalled')
    transport = {'wash': 'healthy', 'wash-stalled': 'stalled'}.get(profile, profile)
    env.update(CI='1', UNDERGLOW_FIXTURE_BENCH=transport)
    cli = ROOT / 'target/release/underglow'

    def control(*args, data=None):
        result = subprocess.run([cli, 'control', *args], env=env, cwd=home, input=data,
                                text=True, capture_output=True, timeout=6)
        if result.returncode:
            raise RuntimeError(result.stderr + result.stdout)
        return json.loads(result.stdout)

    def memory():
        return int(subprocess.check_output(['ps', '-o', 'rss=', '-p', str(engine.pid)]))

    def snapshot(final=False):
        preview = control('preview')
        samples = preview['samples']
        if profile in CONDITIONS:
            layers = preview['preview']['visualizations']
            if profile == 'conditions-max':
                if len(layers) != 64 or not all(v['active'] and len(v['show_when']['rows']) == 8
                                               for v in layers.values()):
                    raise RuntimeError('maximum workload lost a renderer or a condition')
            elif profile == 'battery-context':
                if (len(layers) != 3 or sum(v['active'] for v in layers.values()) > 1
                        or samples['battery.level']['sequence'] != samples['battery.charging']['sequence']):
                    raise RuntimeError('inconsistent battery group')
            elif len(layers) != 1 or 'battery-arrows' not in layers:
                raise RuntimeError('missing baseline pulse')
        elif wash:
            view = preview['preview']
            layer = view['visualizations']['weather-base']
            healthy = transport == 'healthy'
            if (layer['active'] != healthy or view['meters']['meter']['health'] != 'ready'
                    or (healthy and (layer['value_milli'] != 4800 or layer['resolved_rgb'] != [47, 215, 203]))):
                raise RuntimeError('unexpected temperature or interrupted CPU meter')
            background = bytes([47, 215, 203]) if healthy else bytes(3)
            rgb = bytes(view['rgb'])
            if len(rgb) != 378 or any(rgb[i*3:i*3+3] != (background if i % 21 < 17 else bytes(3))
                                      for i in range(126) if not 1 <= i <= 12):
                raise RuntimeError('wrong wash or padding outside CPU overlay')
        elif api:
            meters = preview['preview']['meters']
            counts = [meters[k]['lit_count'] for k, _, _ in studio_weather.FIELDS]
            if counts != ([4, 9, 0] if profile != 'stalled' else [0, 0, 0]):
                raise RuntimeError('wrong weather output')
            if any(meters[k]['health'] != 'ready' for k in ('cpu-row', 'ram-row')):
                raise RuntimeError('mixed workload interrupted system monitoring')
            if disk:
                pair = [meters[k] for k in ('used_percent', 'available_gib')]
                if profile == 'command':
                    if [m['lit_count'] for m in pair] != [3, 1]:
                        raise RuntimeError('wrong disk output')
                elif any(m['lit_count'] or (final and m['health'] != 'unavailable') for m in pair):
                    raise RuntimeError('stalled disk published data')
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
                expected, _ = studio_weather.prepare(state, mixed=True, wash=wash)
                if disk:
                    expected, _, _, _ = studio_commands.prepare(state, weather=expected)
            else:
                info = control('studio-info')['studio']
                active = info['active_setup']
                control('studio-save', '--generation', info['generation'], '--id', active['id'],
                        '--revision', str(active['revision']), '--library-revision',
                        str(info['library_revision']), '--mode', 'create',
                        data=json.dumps(document(profile)))
            control('settings', '--fps', str(fps))
            start = time.monotonic()
            if api:
                studio_weather.request(state, 'studio-resume', expected=expected)
            else:
                control('resume')
            time.sleep(2)
            before, rss = snapshot()
            cpu_start, wall_start = cpu_seconds(engine.pid), time.monotonic()
            offset = 0 if disk else log.stat().st_size
            history = [rss]
            finish = (start if disk else time.monotonic()) + seconds
            while finish - time.monotonic() > 30:
                time.sleep(30)
                history.append(memory())
            time.sleep(max(0, finish - time.monotonic()))
            end = log.stat().st_size
            cpu = 100 * (cpu_seconds(engine.pid) - cpu_start) / (time.monotonic() - wall_start)
            after, final = snapshot(final=True)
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
    jobs = active = peak_jobs = 0
    worker_ms, reader_us = [], []
    for line in events.read_text().splitlines():
        if line == 'command-start':
            active += 1
            jobs += 1
            peak_jobs = max(peak_jobs, active)
        elif line.startswith('command-end '):
            _, duration, reader = line.split()
            active -= 1
            worker_ms.append(round(int(duration) / 1e6, 3))
            if int(reader):
                reader_us.append(round(int(reader) / 1000, 3))
        elif line == 'fixture-start':
            requests += 1
            inflight += 1
            peak = max(peak, inflight)
        elif line.startswith('fixture-parse-ns '):
            parse_us.append(int(line.split()[1]) / 1000)
            inflight -= 1
        elif line == 'fixture-timeout':
            timeouts += 1
            inflight -= 1
    if disk:
        stalled = profile == 'command-stalled'
        if active or peak_jobs != 1 or jobs != (1 if stalled else math.ceil(seconds / 60)):
            raise RuntimeError(f'unexpected command scheduling: {jobs} starts, peak {peak_jobs}')
        if stalled and (reader_us or not 2900 <= worker_ms[0] < 4000):
            raise RuntimeError('expected one bounded timeout')
        if not stalled and len(reader_us) != jobs:
            raise RuntimeError('disk reader failed')
        if requests < math.ceil(seconds / 60):
            raise RuntimeError('weather polling stopped')
    if peak != int(api) or (api and transport != 'stalled' and (not parse_us or timeouts or inflight)):
        raise RuntimeError('unexpected fixture scheduling')
    if api and transport != 'stalled' and not math.ceil(seconds / 60) <= requests <= 1 + (seconds + 3) // 60:
        raise RuntimeError('unexpected shared weather poll count')
    if transport == 'stalled' and (parse_us or (seconds >= 12 and not timeouts)):
        raise RuntimeError('expected stalled transport')
    if seconds >= 3 and any(after[k] <= before[k] for k in ('cpu.usage', 'memory.usage') if k in before):
        raise RuntimeError('system readings stopped')
    if profile in ('battery-pulse', 'battery-context') and seconds >= 6:
        publications = after['battery.level'] - before['battery.level']
        # Allow one tick of scheduler jitter, including on battery-less hosts.
        if not max(1, seconds // 5 - 1) <= publications <= math.ceil(seconds / 5) + 1:
            raise RuntimeError('unexpected battery publication cadence')
    return dict(profile=profile, cpu_percent=round(cpu, 2), fps=fps, frames=len(ticks), seconds=seconds,
                command_starts=jobs, peak_command_workers=peak_jobs,
                command_worker_ms=worker_ms, command_reader_us=reader_us,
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
    parser.add_argument('--profiles', nargs='+', choices=['cpu-meter', 'system-dashboard', 'healthy', 'stalled',
                                                         'command', 'command-stalled', 'wash', 'wash-stalled', *CONDITIONS],
                        default=['system-dashboard', 'healthy', 'stalled'])
    args = parser.parse_args()
    if args.seconds < 1:
        parser.error('duration must be positive')
    if any(p.startswith('command') for p in args.profiles) and args.seconds < 5:
        parser.error('command runs need at least five seconds to check the timeout')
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
