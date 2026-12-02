# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
import datetime as dt
import importlib.util
import json
from pathlib import Path
import threading
import unittest
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from zoneinfo import ZoneInfo

spec = importlib.util.spec_from_file_location('calendar_fetch', Path(__file__).parents[1] / 'src/calendar_fetch.py')
reader = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reader)


class CalendarReaderTests(unittest.TestCase):
    def test_different_time_zones_and_dst_do_not_use_device_zone(self):
        event = {'summary': 'All day', 'start': '2026-11-20', 'uid': 'one'}
        utc = reader.normalize(event, ZoneInfo('UTC'))
        la = reader.normalize(event, ZoneInfo('America/Los_Angeles'))
        self.assertEqual(utc['start'], '2026-11-20T09:00:00+00:00')
        self.assertEqual(la['start'], '2026-11-20T17:00:00+00:00')
        summer = reader.normalize({'start': '2026-07-20'}, ZoneInfo('America/Los_Angeles'))
        self.assertEqual(summer['start'], '2026-07-20T16:00:00+00:00')
        timed = reader.normalize({'start': '2026-11-20T10:00:00+09:00'}, ZoneInfo('Europe/Rome'))
        self.assertEqual(timed['start'], '2026-11-20T01:00:00+00:00')
        self.assertEqual(utc['_identity_start'], event['start'])

    def test_read_only_standard_endpoint_and_large_descriptions(self):
        calls = []
        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                calls.append((self.path, self.headers.get('Authorization')))
                data = json.dumps([{'summary': 'Shared appointment', 'start': '2026-11-20', 'uid': 'x', 'description': 'x' * 100000}]).encode()
                self.send_response(200); self.send_header('Content-Length', str(len(data))); self.end_headers(); self.wfile.write(data)
            def log_message(self, *args):
                pass
        server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True); thread.start()
        try:
            request = {'url': f'http://127.0.0.1:{server.server_port}', 'token': 'fixture-only', 'ids': ['calendar.random_83'], 'start': '2026-11-19T00:00:00Z', 'end': '2026-11-23T00:00:00Z', 'timezone': 'UTC'}
            result = reader.fetch(request)
            self.assertEqual(result['response']['calendar.random_83']['events'][0]['uid'], 'x')
            self.assertNotIn('description', result['response']['calendar.random_83']['events'][0])
            self.assertTrue(calls[0][0].startswith('/api/calendars/calendar.random_83?'))
            self.assertEqual(calls[0][1], 'Bearer fixture-only')
        finally:
            server.shutdown(); server.server_close(); thread.join()

    def test_bounds_survive_notification_time_and_dst(self):
        v = reader.normalize({'summary': 'Multi-day', 'start': {'date': '2026-03-28'}, 'end': {'date': '2026-03-30'}}, ZoneInfo('Europe/Rome'))
        self.assertEqual(v['starts_at'], '2026-03-27T23:00:00+00:00')
        self.assertEqual(v['start'], '2026-03-28T08:00:00+00:00')
        self.assertEqual(v['end'], '2026-03-29T22:00:00+00:00')
        self.assertTrue(v['all_day'])
        self.assertEqual(v['start_day'], '2026-03-28')
        self.assertEqual(v['last_day'], '2026-03-29')
        with self.assertRaises(ValueError):
            reader.normalize({'start': '2026-03-30', 'end': '2026-03-28'}, ZoneInfo('UTC'))

    def test_invalid_ids_and_cross_origin_redirects_fail_closed(self):
        with self.assertRaises(ValueError):
            reader.fetch({'url': 'http://ha.example', 'timezone': 'UTC', 'ids': ['calendar../other']})
        req = urllib.request.Request('http://ha.example/api/calendars/calendar.test')
        with self.assertRaises(ValueError):
            reader.SameOriginRedirect().redirect_request(req, None, 302, 'redirect', {}, 'http://other.example/path')


if __name__ == '__main__':
    unittest.main()
