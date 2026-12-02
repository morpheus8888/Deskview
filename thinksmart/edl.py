# SPDX-License-Identifier: GPL-3.0-or-later
"""The only hardware write gateway; not imported by the demonstration."""
from pathlib import Path
from .ui import say as print
import re
import subprocess
import time
from .common import ROOT, sha256, write_json, write_private
from .gpt import DISK_BYTES, TOTAL, SECTOR, parse, require, validate_stock

HWID = '000660e160008000'
PK_HASH = 'b9eca30dfea4693497b6ac7eec81d006967281e259eb9ac239f9ce6dabb70c14'


def usb_count(sysfs=Path('/sys/bus/usb/devices')):
    count = 0
    for path in sysfs.iterdir():
        try:
            if ((path / 'idVendor').read_text().strip(),
                (path / 'idProduct').read_text().strip()) == ('05c6', '9008'):
                count += 1
        except OSError:
            pass
    return count


def check_identity(output):
    output = re.sub(r'\x1b\[[0-9;]*m', '', output)
    hwid = re.search(r'\bHWID:\s*0x([0-9a-fA-F]+)', output)
    pkhash = re.search(r'\bPK_HASH:\s*0x([0-9a-fA-F]+)', output)
    require(hwid and pkhash, 'Identità Sahara non disponibile. Scollega l’alimentazione e rientra in EDL.')
    require(hwid[1].lower() == HWID and pkhash[1].lower() == PK_HASH,
            'Dispositivo non compatibile con il profilo ThinkSmart View CD-18781Y')


def serial_from(data):
    require(data.startswith(b'ANDROID-BOOT!'), 'devinfo Lenovo non riconosciuto')
    serial = data[228:260].split(b'\0', 1)[0].decode('ascii', errors='strict')
    require(re.fullmatch(r'[A-Z0-9]{6,24}', serial), 'Numero di serie non riconosciuto')
    return serial


class Edl:
    def __init__(self, command, work):
        self.command = [str(x) for x in command]
        self.work = Path(work)
        self.work.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.log = self.work / 'edl.log'
        self.serial = None
        self.authorized = False
        self.backup_fingerprint = None
        self.windows = []

    def call(self, args, timeout=1800):
        require(args[0] in ('printgpt', 'rs', 'ws', 'reset'), 'Comando EDL non ammesso')
        if args[0] in ('ws', 'reset'):
            require(self.authorized, 'Scrittura non autorizzata')
        with self.log.open('ab') as log:
            log.write(('\nEDL ' + ' '.join(map(str, args)) + '\n').encode())
            log.flush()
            result = subprocess.run(self.command + list(map(str, args)),
                                    stdout=log, stderr=subprocess.STDOUT, timeout=timeout)
        require(result.returncode == 0, 'Operazione EDL fallita; dettagli nel registro privato')

    def read(self, start, count, path):
        require(start >= 0 and count > 0 and start + count <= TOTAL, 'Lettura fuori disco')
        path = Path(path)
        path.unlink(missing_ok=True)
        self.call(['rs', start, count, path])
        require(path.is_file() and path.stat().st_size == count * SECTOR,
                'Lettura incompleta: non procedo')
        return path

    def identify(self):
        require(usb_count() == 1, 'Collega un solo dispositivo Qualcomm EDL (05c6:9008)')
        before = self.log.stat().st_size if self.log.exists() else 0
        self.call(['printgpt'], timeout=120)
        with self.log.open('rb') as f:
            f.seek(before)
            check_identity(f.read().decode(errors='replace'))
        info = self.read(921600, 2048, self.work / 'devinfo.bin')
        self.serial = serial_from(info.read_bytes())
        return self.serial

    def table(self):
        primary = self.read(0, 34, self.work / 'current-primary.bin').read_bytes()
        backup = self.read(TOTAL - 33, 33, self.work / 'current-backup.bin').read_bytes()
        return parse(primary, backup)

    def backup(self, table):
        path = self.work / 'stock-full-emmc.bin'
        require(not path.exists(), 'Backup già presente: usa una nuova sessione o Ripristina Android')
        self.read(0, TOTAL, path)
        with path.open('rb') as backup_file:
            saved = parse(backup_file.read(34 * SECTOR), self._tail(path))
        validate_stock(saved, ROOT / 'thinksmart/stock-gpt.layout')
        require(saved == table, 'La tabella è cambiata durante il backup')
        with path.open('rb') as f:
            f.seek(table.by_name('devinfo').start * SECTOR)
            require(serial_from(f.read(2048 * SECTOR)) == self.serial, 'Backup di un altro dispositivo')
        # A second independent read covers the GPT and immutable device identity.
        require(self.table() == table, 'GPT cambiata dopo il backup')
        for name in ('boot', 'persist', 'devinfo'):
            p = table.by_name(name)
            check = self.read(p.start, p.size, self.work / 'backup-check.bin')
            with path.open('rb') as f:
                f.seek(p.start * SECTOR)
                import hashlib
                expected = hashlib.sha256(f.read(p.size * SECTOR)).hexdigest()
            require(sha256(check) == expected, 'Verifica indipendente del backup fallita')
            check.unlink()
        digest = sha256(path)
        write_json(self.work / 'backup.json', {'format': 1, 'serial': self.serial,
                   'size': DISK_BYTES, 'sha256': digest, 'verified_at': int(time.time())})
        return path

    @staticmethod
    def _tail(path):
        with path.open('rb') as f:
            f.seek((TOTAL - 33) * SECTOR)
            return f.read(33 * SECTOR)

    def validate_backup(self):
        import json
        record = json.loads((self.work / 'backup.json').read_text())
        path = self.work / 'stock-full-emmc.bin'
        require(record['serial'] == self.serial and record['size'] == DISK_BYTES
                and path.stat().st_size == DISK_BYTES and sha256(path) == record['sha256'],
                'Backup assente, alterato o appartenente a un altro dispositivo')
        with path.open('rb') as f:
            f.seek(921600 * SECTOR)
            require(serial_from(f.read(2048 * SECTOR)) == self.serial, 'Identità del backup errata')
        self.backup_fingerprint = (path, path.stat().st_size, path.stat().st_mtime_ns)
        return path

    def write_verified(self, start, path, label):
        path = Path(path)
        size = path.stat().st_size
        require(self.authorized and size > 0 and size % SECTOR == 0, 'Scrittura bloccata')
        require(self.backup_fingerprint is not None, 'Backup completo non verificato')
        backup, backup_size, backup_time = self.backup_fingerprint
        require(backup.stat().st_size == backup_size and backup.stat().st_mtime_ns == backup_time,
                'Il backup verificato è stato modificato')
        count = size // SECTOR
        require(any(lo <= start and start + count <= hi for lo, hi in self.windows),
                'Scrittura fuori dalle regioni autorizzate')
        # Device identity is checked again immediately before every write.
        require(usb_count() == 1, 'Il collegamento USB è cambiato')
        ident = self.read(921600, 2048, self.work / 'identity-check.bin')
        require(serial_from(ident.read_bytes()) == self.serial, 'Il dispositivo è cambiato')
        digest = sha256(path)
        with (self.work / 'writes.jsonl').open('a') as f:
            import json
            f.write(json.dumps({'start': start, 'count': count, 'sha256': digest,
                                'label': label, 'status': 'started'}) + '\n')
            f.flush()
            import os
            os.fsync(f.fileno())
        print(f'  {label}: scrittura e rilettura di {size / 1048576:.1f} MiB', flush=True)
        self.call(['ws', start, path])
        check = self.read(start, count, self.work / 'readback.bin')
        require(sha256(check) == digest, f'Rilettura diversa dopo {label}: fermo la procedura')
        check.unlink()
        write_json(self.work / 'last-write.json', {'start': start, 'count': count,
                   'sha256': digest, 'label': label, 'status': 'verified'})
