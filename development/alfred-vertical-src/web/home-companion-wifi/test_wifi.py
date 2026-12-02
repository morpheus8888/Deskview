# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('wifi', Path(__file__).with_name('wifi.py'))
wifi = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wifi)


def output(text='', code=0):
    return subprocess.CompletedProcess([], code, stdout=text, stderr='')


class WifiTests(unittest.TestCase):
    def test_scan_unescapes_ssids_merges_aps_and_keeps_active_first(self):
        listing = '*:Example\\: AP:40:WPA2\n:Example\\: AP:90:WPA2\n:Other:99:--\n::20:--\n'
        with patch.object(wifi, 'nm', return_value=output(listing)):
            rows = wifi.scan()['networks']
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]['ssid'], 'Example: AP')
        self.assertEqual(rows[0]['signal'], 40)
        self.assertTrue(rows[0]['active'])

    def test_secret_uses_only_stdin_and_failure_restores_previous_uuid(self):
        with patch.object(wifi, 'nm', side_effect=[output('old-uuid\n'), output(code=4), output()]) as nm:
            result = wifi.connect({'ssid': 'Example', 'password': 'Example1!'})
        self.assertFalse(result['ok'])
        self.assertTrue(result['restored'])
        args, kwargs = nm.call_args_list[1]
        self.assertNotIn('Example1!', args[0])
        self.assertEqual(args[1], 'Example1!\n')
        self.assertEqual(nm.call_args_list[2].args[0], ['connection', 'up', 'uuid', 'old-uuid', 'ifname', 'wlan0'])

    def test_timeout_still_restores_old_profile(self):
        with patch.object(wifi, 'nm', side_effect=[output('old-uuid'), subprocess.TimeoutExpired('nmcli', 40), output()]):
            self.assertTrue(wifi.connect({'ssid': 'Example'})['restored'])

    def test_rejects_multiline_credentials_before_nmcli(self):
        with patch.object(wifi, 'nm') as nm:
            self.assertFalse(wifi.connect({'ssid': 'Example', 'password': 'bad\ninput'})['ok'])
            nm.assert_not_called()


if __name__ == '__main__':
    unittest.main()
