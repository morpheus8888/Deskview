# SPDX-License-Identifier: GPL-3.0-or-later
"""The interface language, device language and media region are independent."""
import contextlib
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from thinksmart import ui
from thinksmart.image import prepare_voice_models


class LocaleChoices(unittest.TestCase):
    def test_ui_default_uses_messages_region_and_fallback(self):
        self.addCleanup(ui.set_language, 'it')
        for messages, expected in [('it_CH.UTF-8', 'it'), ('en_CA.UTF-8', 'en'), ('ja_JP.UTF-8', 'en')]:
            with patch.dict(os.environ, {'LANG': 'it_IT.UTF-8', 'LC_MESSAGES': messages, 'LC_ALL': ''}), patch('sys.stdin.isatty', return_value=False):
                ui.choose_language()
            self.assertEqual(ui.get_language(), expected)

    def test_all_voice_models_replace_incomplete_extractions(self):
        import zipfile
        profiles = {code: {'model': 'sample-' + code, 'sha256': 'fixture'} for code in ('en', 'it')}
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            for code, profile in profiles.items():
                with zipfile.ZipFile(folder / (profile['model'] + '.zip'), 'w') as archive:
                    for part in ('am/final.mdl', 'graph/HCLr.fst', 'graph/words.txt'):
                        archive.writestr(profile['model'] + '/' + part, code)
            stale = folder / 'models/en/am/final.mdl'
            stale.parent.mkdir(parents=True)
            stale.write_text('partial')
            with patch('thinksmart.image.LANGUAGE_PROFILES', profiles), patch('thinksmart.image.download'), patch('thinksmart.image.run'):
                for _ in range(2):
                    prepare_voice_models(folder)
            for code in profiles:
                self.assertEqual((folder / 'models' / code / 'graph/words.txt').read_text(), code)
                self.assertEqual((folder / 'models' / code / 'am/final.mdl').read_text(), code)
