# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import contextlib
import importlib.util
import io
import sys
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from thinksmart import ui
from thinksmart.android import device_state

spec = importlib.util.spec_from_file_location('ui_installer', ROOT / 'install.py')
cli = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cli)


class BilingualUITests(unittest.TestCase):
    def setUp(self):
        self.addCleanup(ui.set_language, 'it')

    def test_full_english_demo_never_accesses_hardware_or_network(self):
        ui.set_language('en')
        out = io.StringIO()
        with patch('subprocess.run') as command, patch('socket.create_connection') as network, contextlib.redirect_stdout(out):
            cli.demo()
        command.assert_not_called()
        network.assert_not_called()
        text = out.getvalue()
        for phase in range(1, 9):
            self.assertIn(f'[{phase}/8]', text)
        for phrase in ('USB debugging', 'power supply', 'Volume +', '5-10 seconds',
                       'Preparing Debian + modified Alfred', 'QR linking', 'firmware exposes Android Settings'):
            self.assertIn(phrase, text)
        for phrase in ('Modalità', 'Collegamento Android', 'Scegli lingua', 'Il programma', 'Preparo Debian'):
            self.assertNotIn(phrase, text)

    def test_italian_demo_and_plain_output(self):
        ui.set_language('it')
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            cli.demo()
        self.assertIn('Preparazione Debian + Alfred modificato', out.getvalue())
        self.assertIn('Numero build sette volte', ' '.join(out.getvalue().split()))
        self.assertNotIn('\x1b[', out.getvalue())

    def test_language_choice_and_english_yes(self):
        with patch('sys.stdin.isatty', return_value=True), patch('builtins.input', side_effect=['wrong', '2']), contextlib.redirect_stdout(io.StringIO()):
            ui.choose_language()
        self.assertEqual(ui.get_language(), 'en')
        with patch('builtins.input', return_value='yes'):
            self.assertTrue(cli.yes('Installarli automaticamente?'))
        with patch('builtins.input', return_value='n'):
            self.assertFalse(cli.yes('Installarli automaticamente?'))

    def test_confirmation_tokens_and_errors(self):
        ui.set_language('en')
        self.assertEqual(ui.confirmation_word('convert'), 'CONVERT')
        self.assertEqual(ui.confirmation_word('restore'), 'RESTORE')
        self.assertEqual(ui.tr('Backup completo non verificato'), 'Complete backup not verified')
        self.assertEqual(ui.tr('Servono circa 26.9 GiB liberi per questa conversione; disponibili 20.0 GiB'),
                         'Approximately 26.9 GiB of free space is needed for this conversion; available 20.0 GiB')
        ui.set_language('it')
        self.assertEqual(ui.confirmation_word('convert'), 'CONVERTI')

    def test_language_does_not_change_private_config(self):
        from test_installer import config
        settings = {'serial': 'TEST0001', 'name': 'Device', 'language': 'it', 'ha_url': 'http://ha.example:8123'}
        ui.set_language('it')
        before = config.render(settings)
        ui.set_language('en')
        self.assertEqual(config.render(settings), before)


class ConnectionGuidanceTests(unittest.TestCase):
    def setUp(self):
        self.addCleanup(ui.set_language, 'it')
        ui.set_language('en')

    def test_distinguishes_missing_unauthorized_offline_and_multiple(self):
        self.assertEqual(device_state('List of devices attached\n'), 'missing')
        self.assertEqual(device_state('List of devices attached\nTEST0001 unauthorized\n'), 'unauthorized')
        self.assertEqual(device_state('TEST0001 offline\n'), 'offline')
        self.assertEqual(device_state('TEST0001 device\nTEST0002 unauthorized\n'), 'multiple')
        self.assertEqual(device_state('* daemon started successfully\nTEST0001 device\n'), 'ready')

    def test_unauthorized_guidance_retries_without_reboot_or_flash(self):
        out = io.StringIO()
        with patch('thinksmart.android.connection_state', side_effect=['unauthorized', 'ready']), patch('thinksmart.android.probe', return_value=('TEST0001', 'CD-18781Y / Himax')), patch('builtins.input', side_effect=['', 'y']), contextlib.redirect_stdout(out):
            self.assertEqual(cli.guided_android(), ('TEST0001', 'CD-18781Y / Himax'))
        self.assertIn('waiting for authorization', out.getvalue())
        self.assertIn('Android connection authorized', out.getvalue())

    def test_missing_android_can_be_cancelled_without_probe(self):
        with patch('thinksmart.android.connection_state', return_value='missing'), patch('thinksmart.android.probe') as probe, patch('builtins.input', side_effect=['', 'n']), contextlib.redirect_stdout(io.StringIO()), self.assertRaises(ValueError):
            cli.guided_android()
        probe.assert_not_called()

    def test_manual_edl_guidance_detects_after_button_sequence(self):
        out = io.StringIO()
        with patch('thinksmart.edl.usb_count', side_effect=[0, 1]), patch('builtins.input', return_value=''), patch.object(cli, 'run') as run, contextlib.redirect_stdout(out):
            cli.enter_edl()
        run.assert_not_called()
        self.assertIn('Hold Volume + and Volume - together', out.getvalue())
        self.assertIn('EDL mode detected', out.getvalue())

    def test_edl_retry_can_be_cancelled_without_write(self):
        with patch('thinksmart.edl.usb_count', return_value=0), patch('builtins.input', side_effect=['', 'n']), patch.object(cli, 'run') as run, contextlib.redirect_stdout(io.StringIO()), self.assertRaises(ValueError):
            cli.enter_edl()
        run.assert_not_called()


if __name__ == '__main__':
    unittest.main()
