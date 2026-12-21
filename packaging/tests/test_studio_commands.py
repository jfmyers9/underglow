"""The optional package probe must fail closed before confirming any other invocation."""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts'))
import studio_commands


class DiskReviewTests(unittest.TestCase):
    @patch.object(studio_commands, 'request')
    def test_offline_probe_rejects_native_engine_before_review(self, request):
        request.return_value = dict(status=dict(state='paused'), studio=dict(
            generation='1', features=['studio-command-builder-v1', 'studio-command-activation-v1',
                                      'studio-readings-v2']))
        with self.assertRaisesRegex(RuntimeError, 'unexpected command engine'):
            studio_commands.prepare(None)
        request.assert_called_once_with(None, 'studio-info')

    @patch.object(studio_commands.platform, 'system', return_value='Linux')
    @patch.object(studio_commands, 'request')
    def test_live_probe_rejects_modified_invocations_before_confirmation(self, request, _system):
        info = dict(status=dict(state='paused'), studio=dict(
            generation='1', features=['studio-command-builder-v1', 'studio-command-activation-v1',
                                      'studio-readings-v2']))
        disk = dict(purpose='test', program='/usr/bin/df', args=['-Pk', '/'], working_dir='/',
                    environment='minimal-c-v1', interval_seconds=60, timeout_seconds=3,
                    reader='df-posix-k-v1', format=dict(kind='disk'), fixture=False, mount=None)
        for change in [dict(args=['-Pk', '/home']), dict(program='/tmp/df'), dict(working_dir='/tmp'),
                       dict(interval_seconds=10), dict(format=dict(kind='number')), dict(fixture=True)]:
            with self.subTest(change=change):
                request.side_effect = [info, dict(command=dict(sources=[], fixture=False, revision='0')),
                                       dict(command=dict(token='token')), dict(command=disk | change)]
                with self.assertRaisesRegex(RuntimeError, 'refusing unexpected test invocation'):
                    studio_commands.prepare(None, live=True)
                self.assertEqual(request.call_args.kwargs['command']['request']['kind'], 'prepared')
