# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
from dataclasses import replace
import contextlib
import importlib.util
import io
import json
import os
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch
import uuid

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from thinksmart.gpt import (Table, Partition, HEADER, DISK_BYTES, TOTAL, SECTOR, TAIL,
                           encode, parse, transformed, validate_stock)
from thinksmart.common import frigate_url, ha_url, sha256, write_private
from thinksmart.android import check_android
from thinksmart.edl import Edl, HWID, PK_HASH, check_identity, serial_from
from thinksmart.image import check_image


def module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


cli = module('installer_cli', ROOT / 'install.py')
config = module('configure_root', ROOT / 'scripts/configure-root.py')
discovery = module('discovery', ROOT / 'scripts/ha-discovery.py')


def stock():
    entries = []
    for line in (ROOT / 'thinksmart/stock-gpt.layout').read_text().splitlines():
        if not line or line.startswith('#'):
            continue
        n, name, start, size, typ, attrs = line.split()
        size = TOTAL - 34 - int(start) + 1 if size == 'REST' else int(size)
        entries.append(Partition(int(n), name, int(start), size, uuid.UUID(typ).bytes_le,
                                 uuid.uuid5(uuid.NAMESPACE_URL, 'test:' + name).bytes_le, int(attrs, 16)))
    fields = (b'EFI PART', 0x10000, HEADER.size, 0, 0, 1, TOTAL - 1, 34,
              TOTAL - 34, uuid.uuid4().bytes_le, 2, 52, 128, 0)
    pmbr = bytearray(512)
    pmbr[450] = 0xee
    pmbr[510:] = b'\x55\xaa'
    return parse(*encode(Table(fields, tuple(entries), bytes(pmbr))))


def devinfo(serial='TEST0001'):
    data = bytearray(2048 * SECTOR)
    data[:13] = b'ANDROID-BOOT!'
    data[228:228 + len(serial)] = serial.encode()
    return bytes(data)


def fake_image(path, sectors):
    with path.open('wb') as f:
        f.truncate(sectors * SECTOR)
        mbr = bytearray(512)
        mbr[510:] = b'\x55\xaa'
        for offset, start, size in ((446, 2048, 497664), (462, 499712, sectors - 499712)):
            mbr[offset:offset + 16] = struct.pack('<B3sB3sII', 0, bytes(3), 0x83, bytes(3), start, size)
        f.write(mbr)
        for start in (2048, 499712):
            f.seek(start * SECTOR + 1024 + 56)
            f.write(b'\x53\xef')


class GPTTests(unittest.TestCase):
    def test_stock_and_per_device_layout(self):
        old = stock()
        validate_stock(old, ROOT / 'thinksmart/stock-gpt.layout')
        new = transformed(old)
        reread = parse(*encode(new))
        self.assertEqual(reread.entries, new.entries)
        self.assertEqual(new.by_name('system').size, 14264320)
        self.assertEqual(new.fields[9], old.fields[9])
        self.assertEqual(new.entries[:23], old.entries[:23])
        for name in TAIL:
            a, b = old.by_name(name), new.by_name(name)
            self.assertEqual((a.guid, a.type, a.attrs, a.size), (b.guid, b.type, b.attrs, b.size))
            self.assertEqual(b.start % 2048, 0)
        with self.assertRaises(ValueError):
            validate_stock(reread, ROOT / 'thinksmart/stock-gpt.layout')

    def test_header_and_entry_corruption_refused(self):
        primary, backup = encode(stock())
        for index in (512, 524, 1100):
            data = bytearray(primary)
            data[index] ^= 1
            with self.assertRaises(ValueError):
                parse(bytes(data), backup)
        with self.assertRaises(ValueError):
            parse(primary[:-1], backup)

    def test_half_written_gpt_refused(self):
        old = stock()
        primary, _ = encode(old)
        _, new_backup = encode(transformed(old))
        with self.assertRaisesRegex(ValueError, 'non coincidono'):
            parse(primary, new_backup)

    def test_foreign_layout_refused(self):
        old = stock()
        bad = replace(old, entries=(replace(old.entries[0], size=1), *old.entries[1:]))
        with self.assertRaises(ValueError):
            validate_stock(bad, ROOT / 'thinksmart/stock-gpt.layout')

    def test_overlapping_entries_refused(self):
        old = stock()
        changed = replace(old.entries[1], start=old.entries[0].start)
        with self.assertRaisesRegex(ValueError, 'sovrapposte'):
            parse(*encode(replace(old, entries=(old.entries[0], changed, *old.entries[2:]))))


class ConfigurationTests(unittest.TestCase):
    def test_frigate_and_ipv6(self):
        self.assertEqual(frigate_url('http://frigate.example:8971'), 'rtsp://frigate.example:8554/birdseye')
        self.assertEqual(frigate_url('https://[2001:db8::1]:8971/'), 'rtsp://[2001:db8::1]:8554/birdseye')
        self.assertEqual(frigate_url('rtsp://u:p@frigate.example:8554/birdseye'),
                         'rtsp://u:p@frigate.example:8554/birdseye')
        for bad in ('file:///etc/passwd', 'http://host/path', 'rtsp://host', 'rtsp://host:0/a', 'http://host\n'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                frigate_url(bad)

    def test_ha_rejects_unsupported_tls_and_credentials(self):
        self.assertEqual(ha_url('http://ha.example:8123/'), 'http://ha.example:8123')
        for bad in ('https://ha.example', 'http://u:p@ha.example', 'http://ha.example/lovelace', 'http://ha.example?token=x'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                ha_url(bad)

    def test_private_file_mode_and_config_escaping(self):
        import tomllib
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'secret.json'
            write_private(path, 'private')
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        settings = {'serial': 'TEST0001', 'name': 'Device "quoted"', 'language': 'it',
                    'ha_url': 'http://ha.example:8123'}
        text, mac = config.render(settings)
        parsed = tomllib.loads(text)
        self.assertEqual(parsed['satellite']['name'], settings['name'])
        self.assertEqual(parsed['weather']['entity'], '')
        self.assertEqual(parsed['music']['entity_id'], '')
        self.assertEqual(parsed['squeezelite']['mac'], mac)
        self.assertTrue(mac.startswith('02:'))
        self.assertNotIn('TEST0001', text)
        self.assertNotEqual(mac, config.render({**settings, 'serial': 'TEST0002'})[1])

    def test_compatible_android_requires_live_variant_evidence(self):
        self.assertEqual(check_android('Lenovo\nCD-18781Y\nName="himax-touchscreen"'), 'CD-18781Y / Himax')
        for output in ('Lenovo\nCD-18781Y', 'Lenovo\nCD-18781Y\nft8201',
                       'Lenovo\nCD-18781X\nName="himax-touchscreen"',
                       'Other phone\nName="himax-touchscreen"'):
            with self.assertRaises(ValueError):
                check_android(output)

    def test_hardware_identity_requires_exact_match(self):
        check_identity(f'HWID: 0x{HWID}\nPK_HASH: 0x{PK_HASH}')
        for text in ('mode firehose', f'HWID: 0x0000\nPK_HASH: 0x{PK_HASH}',
                     f'HWID: 0x{HWID}\nPK_HASH: 0x0000'):
            with self.assertRaises(ValueError):
                check_identity(text)
        self.assertEqual(serial_from(devinfo()), 'TEST0001')
        with self.assertRaises(ValueError):
            serial_from(b'wrong device')

    def test_discovery_never_selects_another_or_ambiguous_player(self):
        reg = [{'entity_id': 'media_player.test', 'platform': 'music_assistant',
                'config_entry_id': 'entry', 'unique_id': 'aa:bb:cc:dd:ee:ff'}]
        states = [{'entity_id': 'media_player.test', 'attributes': {}}]
        self.assertEqual(discovery.choose_music(reg, states, 'aa:bb:cc:dd:ee:ff'), ('media_player.test', 'entry'))
        self.assertIsNone(discovery.choose_music(reg, states, '02:00:00:00:00:01'))
        self.assertIsNone(discovery.choose_music(reg, states * 2, 'aa:bb:cc:dd:ee:ff'))

    def test_discovery_preserves_existing_user_choice(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'config.toml'
            path.write_text('[music]\nentity_id = ""\nconfig_entry_id = ""\n')
            path.chmod(0o640)
            self.assertTrue(discovery.update_music(path, 'media_player.this', 'entry'))
            self.assertFalse(discovery.update_music(path, 'media_player.other', 'another'))
            self.assertIn('media_player.this', path.read_text())
            self.assertEqual(path.stat().st_mode & 0o777, 0o640)

    def test_corrupt_or_wrong_sized_image_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'image'
            sectors = transformed(stock()).by_name('system').size
            fake_image(path, sectors)
            check_image(path, sectors)
            with self.assertRaises(ValueError):
                check_image(path, sectors + 1)
            with path.open('r+b') as f:
                f.seek(510)
                f.write(b'xx')
            with self.assertRaises(ValueError):
                check_image(path, sectors)


class WriteGatewayTests(unittest.TestCase):
    def test_no_write_without_authorization_and_verified_backup(self):
        with tempfile.TemporaryDirectory() as tmp:
            edl = Edl(['never-executed'], tmp)
            path = Path(tmp) / 'payload.bin'
            path.write_bytes(bytes(512))
            with patch.object(edl, 'call') as call:
                with self.assertRaises(ValueError):
                    edl.write_verified(1, path, 'test')
                edl.authorized = True
                with self.assertRaisesRegex(ValueError, 'Backup completo'):
                    edl.write_verified(1, path, 'test')
                call.assert_not_called()

    def test_windows_identity_and_readback(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            data = work / 'data'
            data.write_bytes(b'X' * 512)
            backup = work / 'backup'
            backup.write_bytes(b'private verified fixture')
            edl = Edl(['never-executed'], work)
            edl.serial = 'TEST0001'
            edl.authorized = True
            edl.backup_fingerprint = (backup, backup.stat().st_size, backup.stat().st_mtime_ns)
            edl.windows = [(100, 101)]
            def read(start, count, path):
                Path(path).write_bytes(devinfo() if start == 921600 else b'X' * 512)
                return Path(path)
            with patch('thinksmart.edl.usb_count', return_value=1), patch.object(edl, 'read', side_effect=read), patch.object(edl, 'call') as call:
                with self.assertRaisesRegex(ValueError, 'regioni'):
                    edl.write_verified(99, data, 'outside')
                call.assert_not_called()
                edl.write_verified(100, data, 'allowed')
                call.assert_called_once_with(['ws', 100, data])
            with patch('thinksmart.edl.usb_count', return_value=1), patch.object(edl, 'read', return_value=work / 'identity-check.bin'), patch.object(edl, 'call') as call:
                (work / 'identity-check.bin').write_bytes(devinfo('OTHER001'))
                with self.assertRaisesRegex(ValueError, 'cambiato'):
                    edl.write_verified(100, data, 'wrong device')
                call.assert_not_called()

    def test_short_read_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            edl = Edl(['never-executed'], tmp)
            path = Path(tmp) / 'read.bin'
            def call(args):
                path.write_bytes(b'short')
            with patch.object(edl, 'call', side_effect=call), self.assertRaisesRegex(ValueError, 'incompleta'):
                edl.read(0, 34, path)

    def test_readback_mismatch_stops(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            path = work / 'data'
            path.write_bytes(b'X' * 512)
            edl = Edl(['never-executed'], work)
            edl.authorized, edl.serial, edl.windows = True, 'TEST0001', [(100, 101)]
            edl.backup_fingerprint = (path, path.stat().st_size, path.stat().st_mtime_ns)
            def read(start, count, out):
                Path(out).write_bytes(devinfo() if start == 921600 else b'WRONG' * 102)
                return Path(out)
            with patch('thinksmart.edl.usb_count', return_value=1), patch.object(edl, 'read', side_effect=read), patch.object(edl, 'call'), self.assertRaisesRegex(ValueError, 'Rilettura diversa'):
                edl.write_verified(100, path, 'test')


class FlashFlowTests(unittest.TestCase):
    def exercise(self, fail_at=None, confirm=True):
        old = stock()
        new = transformed(old)
        with tempfile.TemporaryDirectory() as tmp:
            session = Path(tmp)
            backup = session / 'backup'
            with backup.open('wb') as f:
                f.truncate(DISK_BYTES)
                for index, name in enumerate(TAIL):
                    f.seek(old.by_name(name).start * SECTOR)
                    f.write(bytes([index + 1]) * 512)
            image = session / 'image'
            fake_image(image, new.by_name('system').size)
            (session / 'settings.json').write_text('{}')
            (session / 'image.json').write_text(json.dumps({'sha256': 'imagehash', 'settings_sha256': sha256(session / 'settings.json')}))
            boot = session / 'lk2nd.img'
            boot.write_bytes(b'ANDROID!' + bytes(4000) + b'SEANDROIDENFORCE')
            calls = []
            class FakeEdl:
                serial = 'TEST0001'
                authorized = False
                def validate_backup(self):
                    return backup
                def table(self):
                    return old if not calls else parse(*encode(new))
                def write_verified(self, start, path, label):
                    if not self.authorized:
                        raise AssertionError('unauthorized')
                    calls.append(label)
                    if fail_at == label:
                        raise ValueError('simulated cable disconnect')
                    if label.endswith('personale'):
                        expected = TAIL.index(label.split()[0]) + 1
                        if Path(path).read_bytes()[:512] != bytes([expected]) * 512:
                            raise AssertionError('foreign calibration data')
                def call(self, args, **kwargs):
                    calls.append(args[0])
            fake_root = session / 'release'
            (fake_root / 'payload/hardware').mkdir(parents=True)
            import shutil
            shutil.copy2(boot, fake_root / 'payload/hardware/lk2nd.img')
            actual_sha = sha256
            def digest(path):
                return 'imagehash' if Path(path) == image else actual_sha(path)
            answer = cli.ui.confirmation_word('convert') + ' TEST0001' if confirm else 'no'
            with patch.object(cli, 'ROOT', fake_root), patch.object(cli, 'sha256', side_effect=digest), patch('builtins.input', return_value=answer), contextlib.redirect_stdout(io.StringIO()):
                try:
                    cli.flash(FakeEdl(), old, image, session)
                except ValueError:
                    if not fail_at and confirm:
                        raise
            return calls

    def test_full_order_and_private_calibration(self):
        calls = self.exercise()
        self.assertEqual(calls[:5], [name + ' personale' for name in TAIL])
        self.assertEqual(calls[5:], ['GPT secondaria', 'GPT primaria', 'Sistema completo', 'Avvio lk2nd', 'reset'])

    def test_interrupted_system_never_switches_boot_or_resets(self):
        calls = self.exercise('Sistema completo')
        self.assertNotIn('Avvio lk2nd', calls)
        self.assertNotIn('reset', calls)

    def test_declined_plan_never_writes(self):
        self.assertEqual(self.exercise(confirm=False), [])

class BackupAndRestoreTests(unittest.TestCase):
    def test_truncated_and_foreign_backup_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            edl = Edl(['never-executed'], work)
            edl.serial = 'TEST0001'
            backup = work / 'stock-full-emmc.bin'
            backup.write_bytes(b'incomplete')
            record = {'serial': 'TEST0001', 'size': DISK_BYTES, 'sha256': sha256(backup)}
            (work / 'backup.json').write_text(json.dumps(record))
            with self.assertRaisesRegex(ValueError, 'Backup assente'):
                edl.validate_backup()
            record['serial'] = 'OTHER001'
            (work / 'backup.json').write_text(json.dumps(record))
            with self.assertRaises(ValueError):
                edl.validate_backup()
            self.assertIsNone(edl.backup_fingerprint)

    def test_changed_backup_blocks_previously_authorized_write(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            path = work / 'data'
            path.write_bytes(bytes(512))
            backup = work / 'verified-backup'
            backup.write_bytes(b'original')
            edl = Edl(['never-executed'], work)
            edl.authorized = True
            edl.windows = [(0, 1)]
            edl.backup_fingerprint = (backup, backup.stat().st_size, backup.stat().st_mtime_ns)
            backup.write_bytes(b'changed size')
            with patch.object(edl, 'call') as call, self.assertRaisesRegex(ValueError, 'modificato'):
                edl.write_verified(0, path, 'blocked')
            call.assert_not_called()

    def restore_flow(self, approve=True, fail=False):
        with tempfile.TemporaryDirectory() as tmp:
            private = Path(tmp)
            session = private / 'session-test'
            session.mkdir()
            (session / 'backup.json').write_text('{}')
            calls = []
            class Fake:
                serial = 'TEST0001'
                authorized = False
                def __init__(self, command, work):
                    pass
                def identify(self):
                    return self.serial
                def validate_backup(self):
                    calls.append('validate backup')
                    return session / 'stock-full-emmc.bin'
                def write_verified(self, start, path, label):
                    if not self.authorized or self.windows != [(0, TOTAL)]:
                        raise AssertionError('restore not authorized')
                    calls.append(('write', start, Path(path).name))
                    if fail:
                        raise ValueError('simulated readback failure')
                def call(self, args):
                    calls.append(args[0])
            answers = ['1', 'RIPRISTINA TEST0001' if approve else 'no']
            with patch('thinksmart.edl.Edl', Fake), patch.object(cli, 'enter_edl'), patch.object(cli, 'edl_command', return_value=['mock']), patch('builtins.input', side_effect=answers), contextlib.redirect_stdout(io.StringIO()):
                try:
                    cli.restore(private)
                except ValueError:
                    if approve and not fail:
                        raise
            return calls

    def test_restore_revalidates_and_requires_exact_confirmation(self):
        self.assertEqual(self.restore_flow(False), ['validate backup'])
        self.assertEqual(self.restore_flow(True), ['validate backup', ('write', 0, 'stock-full-emmc.bin'), 'reset'])

    def test_failed_restore_never_resets(self):
        self.assertNotIn('reset', self.restore_flow(True, fail=True))


if __name__ == '__main__':
    unittest.main()
