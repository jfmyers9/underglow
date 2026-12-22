"""Independent release checks for Battery status and the maximum rule workload."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import smoke_studio as smoke
import studio_benchmark as benchmark


class BatteryTests(unittest.TestCase):
    def test_boundaries_and_missing_inputs(self):
        for level in (0, 1499, 1500, 2999, 3000, 10000):
            self.assertEqual(smoke.battery_status(level, 10000), 'Charging pulse')
            self.assertIsNone(smoke.battery_status(level, None))
        for charging in (0, 10000, None):
            self.assertIsNone(smoke.battery_status(None, charging))
        self.assertEqual([smoke.battery_status(n, 0) for n in (0, 1499, 1500, 2999, 3000, 10000)],
                         ['Critical battery'] * 2 + ['Low battery'] * 2 + [None, None])

    def test_capture_includes_padding_and_all_four_arrows(self):
        smoke.check_battery_frame(bytes(378), None)
        for winner, color in [('Low battery', 'ffaa00'), ('Critical battery', 'ff2323'),
                              ('Charging pulse', '002600'), ('Charging pulse', '00ff00')]:
            rgb = bytes.fromhex(color)
            frame = bytes(297) + rgb + bytes(57) + rgb * 3 + bytes(12)
            smoke.check_battery_frame(frame, winner)
            for wrong in (frame[:-1], frame[3:] + bytes(3), frame[:-1] + b'x', bytes(378)):
                with self.assertRaises(RuntimeError):
                    smoke.check_battery_frame(wrong, winner)

    def test_maximum_workload(self):
        doc = benchmark.document('conditions-max')
        self.assertEqual(doc['schema_version'], 9)
        signals = {s['id'] for s in doc['signals']}
        self.assertEqual(len(signals), 16)
        self.assertEqual(len({layer['id'] for layer in doc['layers']}), 64)
        self.assertEqual({layer['show_when']['match'] for layer in doc['layers']}, {'all', 'any'})
        for layer in doc['layers']:
            self.assertIn(layer['renderer']['signal_id'], signals)
            rows = layer['show_when']['conditions']
            self.assertEqual(len(rows), 8)
            self.assertTrue({row['signal_id'] for row in rows} <= signals)
