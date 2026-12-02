# SPDX-License-Identifier: GPL-3.0-or-later
"""Fresh image configuration with two unrelated installations, also runnable on ARM64."""
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]


def script(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / 'scripts' / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class FreshSetup(unittest.TestCase):
    def test_independent_images(self):
        configure = script('configure-root')
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            payload = folder / 'payload'
            packaging = payload / 'app/packaging'
            packaging.mkdir(parents=True)
            template = ROOT / 'development/alfred-vertical-src/packaging/brain.toml.in'
            if not template.exists():
                template = ROOT / 'payload/app/packaging/brain.toml.in'
            packaging.joinpath('brain.toml.in').write_bytes(template.read_bytes())
            addresses = []
            for serial, ha, camera, language, country in (
                ('B721', 'http://north.example:8123', '', 'en', 'CA'),
                ('C489', 'http://delta.example:9081', 'rtsp://relay.example:9554/feed-87', 'it', 'CH'),
            ):
                session, image = folder / serial, folder / (serial + '-image')
                session.mkdir()
                settings = dict(serial=serial, name=serial, hostname='view-' + serial.lower(),
                                language=language, country=country, ha_url=ha, frigate_url=camera)
                (session / 'settings.json').write_text(json.dumps(settings))
                configure.configure(image, session, payload)
                etc = image / 'etc/home-companion'
                cfg = tomllib.loads((etc / 'home-companion.toml').read_text())
                self.assertEqual(cfg['web']['path'], '/')
                self.assertEqual(cfg['camera']['enabled'], bool(camera))
                self.assertEqual((etc / 'camera-url').read_text().strip(), camera)
                self.assertEqual(cfg['home_assistant']['url'], '')
                self.assertEqual(cfg['satellite']['allowed'], [])
                prefs = tomllib.loads((image / 'var/lib/home-companion/settings.toml').read_text())
                self.assertEqual(prefs['ha_url'], ha)
                dropin = image / 'etc/systemd/system/home-companion.service.d/25-region.conf'
                self.assertIn('DESKVIEW_REGION=' + country, dropin.read_text())
                self.assertEqual(cfg['music']['entity_id'], '')
                self.assertEqual(cfg['character']['language'], language)
                self.assertEqual(tomllib.loads((etc / 'brain.toml').read_text())['home_assistant']['url'], '')
                addresses.append(cfg['squeezelite']['mac'])
                runtime = os.environ.get('THINKSMART_TEST_RUNTIME')
                if runtime:
                    import subprocess
                    test_config = (etc / 'home-companion.toml').read_text().replace(
                        '/var/lib/home-companion', str(image / 'var/lib/home-companion'))
                    assets = os.environ.get('HOME_COMPANION_FIXTURE_ROOT')
                    if assets:
                        test_config = test_config.replace('/opt/home-companion', assets)
                    isolated = etc / 'hardware-test.toml'
                    isolated.write_text(test_config)
                    report = subprocess.check_output(
                        [runtime, 'check-config', '--config', isolated], text=True)
                    self.assertIn('locale: ' + language + ' (', report)
                    page = subprocess.check_output([runtime, 'web-url', '--config', isolated], text=True)
                    self.assertIn(ha, page)
                    switched = image / 'var/lib/home-companion/settings.toml'
                    switched.write_text('ha_url = "http://replacement.example:8194"\n')
                    page = subprocess.check_output([runtime, 'web-url', '--config', isolated], text=True)
                    self.assertIn('http://replacement.example:8194', page)
            self.assertNotEqual(*addresses)

    def test_discovery_relink_restart_and_permission_failure(self):
        module = script('ha-discovery')
        mac = '02:34:67:89:ab:cd'
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            cfg, auth = folder/'body.toml', folder/'auth.json'
            origin = 'http://blue.example:8080'
            (folder / 'settings.toml').write_text(f'ha_url = "{origin}"\n')
            cfg.write_text(f'[home_assistant]\nurl = ""\n[music]\nentity_id = ""\nconfig_entry_id = ""\n')
            def link(server, key):
                auth.write_text(json.dumps(dict(hass_url=server, refresh_token=key, access_token='fixture',
                                                expires_at=4102444800)))
            def inventory(entity):
                return ([dict(entity_id=entity, platform='music_assistant', unique_id=mac,
                              config_entry_id='entry-991')], [dict(entity_id=entity)])
            link(origin, 'first-fixture')
            with patch.object(module, 'ws_query', return_value=inventory('media_player.gamma')):
                self.assertTrue(module.reconcile(cfg, auth, mac))
                self.assertFalse(module.reconcile(cfg, auth, mac))
            with patch.object(module, 'ws_query', side_effect=ValueError('permission')):
                self.assertFalse(module.reconcile(cfg, auth, mac))
                link(origin, 'second-fixture')
                self.assertTrue(module.reconcile(cfg, auth, mac))
            self.assertEqual(tomllib.loads(cfg.read_text())['music']['entity_id'], '')
            with patch.object(module, 'ws_query', return_value=inventory('media_player.zeta')):
                self.assertTrue(module.reconcile(cfg, auth, mac))
            link('http://other.example:8124', 'second-fixture')
            with patch.object(module, 'ws_query') as ws:
                self.assertTrue(module.reconcile(cfg, auth, mac))
                ws.assert_not_called()
            self.assertNotIn('media_player.zeta', cfg.read_text())

    def test_receiver_id_requires_a_complete_mac(self):
        discover = script('ha-discovery')
        mac = '02:67:89:ab:cd:ef'
        entity = 'media_player.opaque_718'
        record = dict(entity_id=entity, platform='music_assistant', config_entry_id='entry-x')
        states = [dict(entity_id=entity, attributes={})]
        for unique in ('extra026789abcdef1', 'prefix-02:67:89:ab:cd:ef0'):
            self.assertIsNone(discover.choose_music([{**record, 'unique_id': unique}], states, mac))
        self.assertEqual(discover.choose_music([{**record, 'unique_id': 'player_026789abcdef'}],
                                               states, mac), (entity, 'entry-x'))


if __name__ == '__main__':
    unittest.main()
