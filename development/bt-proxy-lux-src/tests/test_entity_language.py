# SPDX-License-Identifier: MIT
import tempfile
from pathlib import Path
import unittest
from bt_proxy import entities, proto


class EntityLanguage(unittest.TestCase):
    def test_localized_labels_keep_every_entity_identity(self):
        for entity in entities.ENTITIES:
            italian = proto.decode_fields(entities.info(entity, 'it')[1])
            english = proto.decode_fields(entities.info(entity, 'en')[1])
            self.assertEqual(italian[1], english[1])
            self.assertEqual(italian[2], english[2])
            self.assertEqual(proto.get_field_string(english, 3), entities.ENGLISH_NAMES[entity.field])
            self.assertEqual(proto.get_field_string(italian, 3), entity.name)

    def test_initial_language_and_subsequent_touch_selection(self):
        with tempfile.TemporaryDirectory() as tmp:
            config, prefs = Path(tmp)/'config.toml', Path(tmp)/'settings.toml'
            self.assertEqual(entities.display_language(config, prefs), 'en')
            config.write_text('[character]\nlanguage="it"\n')
            self.assertEqual(entities.display_language(config, prefs), 'it')
            prefs.write_text('language="en"\n')
            self.assertEqual(entities.display_language(config, prefs), 'en')
