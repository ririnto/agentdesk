"""Exercise a test-only release bundle with macOS Accessibility and synthetic profiles."""

import json
from pathlib import Path
import plistlib
import statistics
import subprocess
import sys
import tempfile
import time

IDENTIFIER = 'com.ririnto.agentdesk.wkcheck'


def worktrees(root, env):
    coast, review = root / 'coast', root / 'review'
    for args in [
        ['init', '-q', '-b', 'main', coast],
        ['-C', coast, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
         'commit', '--allow-empty', '-qm', 'Seed'],
        ['-C', coast, 'worktree', 'add', '-qb', 'verify', review],
    ]:
        subprocess.run(['git', *args], check=True, env=env)
    return coast, review


def configure(profile, env, acceleration, repos=()):
    with subprocess.Popen(['target/debug/examples/fixture_host', profile, 'en'],
                          env=env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as host:
        host.stdout.readline()

        def send(kind, **fields):
            print(json.dumps(dict(kind=kind, **fields)), file=host.stdin, flush=True)
            return json.loads(host.stdout.readline())['Ok']

        for repo in repos:
            active = send('open', path=str(repo))['active']
            send('save_draft', root=active, text=f'{repo.name} default')
        if repos:
            send('create_session_draft', root=active, name='Coastal notes')
            send('save_draft', root=active, text='Saved outline')
        send('set_preferences', preferences=dict(appearance='dark', language='english',
                                                 hardware_acceleration=acceleration))
        host.stdin.close()


def launch(executable, root, env, phase, preference=''):
    launcher = root / 'bin/codex'
    start = time.monotonic()
    with subprocess.Popen([executable, '-AppleLanguages', '(en)'], cwd=root, env=env) as app:
        try:
            with subprocess.Popen([root / 'probe', str(app.pid), phase, launcher, preference.title()], text=True,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE) as probe:
                def checkpoint(expected):
                    line = probe.stdout.readline().strip()
                    if line != expected:
                        raise RuntimeError(line or f'Probe stopped before {expected}')

                checkpoint('ready')
                elapsed = round((time.monotonic() - start) * 1000)
                if phase == 'renderer':
                    print('continue', file=probe.stdin, flush=True)
                    checkpoint('loaded')
                rss = int(subprocess.check_output(['ps', '-p', str(app.pid), '-o', 'rss=']))
                print('continue', file=probe.stdin, flush=True)
                if phase == 'blank':
                    checkpoint('found')
                    launcher.unlink()
                    print('continue', file=probe.stdin, flush=True)
                result = probe.stdout.read().strip()
                print(phase, preference, elapsed, 'ms', rss, 'KiB', result)
                if probe.wait() or (root / 'home/unexpected').exists():
                    raise RuntimeError('Accessibility check failed or launcher executed')
                if phase == 'restart':
                    return elapsed, rss, float(result.split()[0])
                if phase == 'renderer':
                    topology, timeline, _ = result.split()
                    return elapsed, rss, float(topology), float(timeline)
        finally:
            app.terminate()
            app.wait(timeout=5)


def compare_renderers(executable, root, env, profile):
    coast, review = worktrees(root, env)
    lanes = [root / f'lane{i}' for i in range(6)]
    for i in range(1, 8):
        subprocess.run(['git', '-C', coast, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
                        'commit', '--allow-empty', '-qm', f'Sample {i}'], check=True, env=env)
    for lane in lanes:
        subprocess.run(['git', '-C', coast, 'worktree', 'add', '-qb', lane.name, lane], check=True, env=env)
    configure(profile, env, 'auto', [coast, *lanes, review])
    trials = {mode: [] for mode in ('auto', 'off', 'on')}
    modes = list(trials)
    for _ in range(5):
        for mode in modes:
            configure(profile, env, mode)
            trials[mode].append(launch(executable, root, env, 'renderer', mode))
        modes = modes[1:] + modes[:1]
    for mode, rows in trials.items():
        for label, values in zip(('startup ms', 'app RSS KiB', 'topology ms', 'timeline ms'), zip(*rows)):
            print(mode, label, 'median', statistics.median(values), 'range', min(values), max(values))


def verify(bundle, root):
    info = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
    if info['CFBundleIdentifier'] != IDENTIFIER:
        raise ValueError('Build the test-only bundle described in README')
    if sys.argv[2:] == ['--renderer'] and not info.get('LSUIElement'):
        raise ValueError('Build the background measurement bundle described in README')
    executable = bundle / 'Contents/MacOS/agentdesk'
    source = Path(__file__).with_suffix('.swift')
    subprocess.run(['/usr/bin/swiftc', source, '-o', root / 'probe'], check=True)
    for name in ('home', 'temp', 'bin'):
        (root / name).mkdir()
    home = root / 'home'
    launcher = root / 'bin/codex'
    launcher.write_text('#!/bin/sh\ntouch "$HOME/unexpected"\n')
    launcher.chmod(0o700)
    env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(root / 'temp'),
               PATH=f'{root}/bin:/usr/bin:/bin:/usr/sbin:/sbin', LANG='en_US.UTF-8', GIT_CONFIG_NOSYSTEM='1')
    profile = home / 'Library/Application Support' / IDENTIFIER
    if sys.argv[2:] == ['--renderer']:
        return compare_renderers(executable, root, env, profile)
    launch(executable, root, env, 'blank')
    configure(profile, env, 'off', worktrees(root, env))
    launch(executable, root, env, 'confirm')
    launch(executable, root, env, 'archive')
    launch(executable, root, env, 'restore')
    for preference in ['off', 'auto', 'on']:
        if preference != 'off':
            configure(profile, env, preference)
        rows = [launch(executable, root, env, 'restart', preference) for _ in range(5)]
        startup, rss, selection = map(statistics.median, zip(*rows))
        print(preference, 'medians:', startup, 'ms to accessible draft,', rss, 'KiB app RSS,',
              round(selection, 1), 'ms topology press to accessible main draft')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='agentdesk-wk-') as directory:
        verify(Path(sys.argv[1]).resolve(), Path(directory).resolve())
