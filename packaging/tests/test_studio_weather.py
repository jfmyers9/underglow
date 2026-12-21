"""Offline checks for the fixed Berlin package probe and independent RGB reference."""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts'))
import studio_weather as weather


class WashTests(unittest.TestCase):
    def test_reference_colors_and_matrix_padding(self):
        for value, rgb in [(-40000, '3264f5'), (-5000, '2a9cf2'), (0, '22d3ee'),
                           (4800, '2fd7cb'), (5400, '30d7c6'), (7500, '36d9b7'),
                           (20000, 'a0be46'), (30000, 'f56f35'), (32500, 'f45749'), (50000, 'f43f5e')]:
            with self.subTest(value=value):
                color, frame = weather.wash_frame(value, 255)
                self.assertEqual(bytes(color).hex(), rgb)
                self.assertEqual(frame, (bytes.fromhex(rgb) * 17 + bytes(12)) * 6)
        self.assertEqual(weather.wash_frame(4800)[1], (bytes([33, 151, 143]) * 17 + bytes(12)) * 6)

    def test_link_only_the_reviewed_temperature_field(self):
        field = dict(id='outside', path=[{'key': 'current'}, {'key': 'temperature_2m'}], unit='°C')
        other = dict(field, id='unrelated', path=[{'key': 'daily'}, {'key': 'temperature_2m'}])
        doc = weather.wash_document('berlin', [other, field], cpu=True)
        self.assertEqual([layer['renderer']['kind'] for layer in doc['layers']], ['color-scale', 'gradient-meter'])
        self.assertEqual(doc['signals'][0]['field_id'], 'outside')
        self.assertEqual(doc['signals'][1]['metric'], 'cpu.usage')
        for fields in [[other], [field, field], [dict(field, unit='°F')]]:
            with self.assertRaises((RuntimeError, ValueError)):
                weather.wash_document('berlin', fields)

    @patch.object(weather, 'request')
    def test_mismatched_transport_or_active_engine_cannot_send_test(self, request):
        for live, fixture, state in [(True, True, 'paused'), (False, False, 'paused'), (True, False, 'active')]:
            request.reset_mock()
            request.return_value = dict(status=dict(state=state), studio=dict(
                features=['api-source-fixtures-v1'] if fixture else []))
            with self.assertRaisesRegex(RuntimeError, 'unexpected transport'):
                weather.prepare(None, live=live, wash=True)
            request.assert_called_once_with(None, 'studio-info')

    @patch.object(weather, 'request')
    def test_live_wash_uses_one_fixed_test_and_rejects_changed_approval(self, request):
        temp = dict(selectable=True, unit='°C', path=[{'key': 'current'}, {'key': 'temperature_2m'}])
        other = dict(temp, path=[{'key': 'other'}, {'key': 'temperature_2m'}])
        source = dict(host=weather.HOST, interval_seconds=60, field_count=1, weather=True, enabled=False)
        for change in [dict(host='other.example'), dict(interval_seconds=900), dict(field_count=2),
                       dict(weather=False), dict(enabled=True)]:
            request.reset_mock()
            request.side_effect = [
                dict(status=dict(state='paused'), studio=dict(features=[], generation='engine')),
                dict(api=dict(sources=[], store_revision='0')),
                dict(api=dict(ticket='test')),
                dict(api=dict(kind='ready', nodes=[other, temp])),
                dict(api=dict(sources=[dict(source, **change)])),
                dict(api={}),
            ]
            with self.assertRaisesRegex(RuntimeError, 'unexpected weather configuration'):
                weather.prepare(None, live=True, wash=True)
            commands = [c.kwargs['command'] for c in request.call_args_list[1:]]
            self.assertEqual([c['kind'] for c in commands],
                             ['list', 'test-start', 'test-result', 'save', 'test-cancel'])
            form = commands[1]['form']
            self.assertEqual(form['endpoint'], 'https://api.open-meteo.com/v1/forecast')
            self.assertEqual(form['interval_seconds'], 60)
            self.assertEqual(form['query'][:2], [['latitude', '52.52'], ['longitude', '13.41']])
            self.assertEqual(commands[3]['selected'], [1])
