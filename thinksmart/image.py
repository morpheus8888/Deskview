# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a new private image for one device, using the frozen existing builder."""
from pathlib import Path
from .ui import say as print
import datetime
import hashlib
import json
import os
import shlex
import shutil
import struct
import subprocess
import zipfile
from .common import ROOT, download, run, sha256, write_json, write_private
from .gpt import require, SECTOR

MODELS = {
    'it': ('vosk-model-small-it-0.22', '9ec65e75861d1c6c2e457cccd932705340dcdf233f5b239f00733b4de0bf3267'),
    'en': ('vosk-model-small-en-us-0.15', '30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498'),
}


def prepare_models(session, language):
    model, digest = MODELS[language]
    archive = session / (model + '.zip')
    download(f'https://alphacephei.com/vosk/models/{model}.zip', archive, digest)
    out = session / 'models' / language
    if not (out / 'am/final.mdl').exists():
        out.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(archive) as zf:
            for info in zf.infolist():
                relative = Path(info.filename).relative_to(model)
                require(not relative.is_absolute() and '..' not in relative.parts,
                        'Percorso non valido nel modello vocale')
                target = out / relative
                if info.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    with zf.open(info) as source, target.open('wb') as dest:
                        shutil.copyfileobj(source, dest)
        run(['python3', ROOT / 'payload/app/tools/slim-vosk-model.py', out])
    vision = session / 'vision-models'
    vision.mkdir(exist_ok=True)
    manifest = json.loads((ROOT / 'payload/helpers/vision-model.json').read_text())
    # Stable hashes are verified even if upstream's master branch changes.
    for name, digest in manifest['files'].items():
        remote = 'mobilenet_iter_73000.caffemodel' if name == 'mobilenet.caffemodel' else name
        download('https://raw.githubusercontent.com/chuanqi305/MobileNet-SSD/master/' + remote,
                 vision / name, digest)


def check_image(path, system_sectors):
    path = Path(path)
    require(path.stat().st_size == system_sectors * SECTOR, 'Dimensione immagine errata')
    with path.open('rb') as f:
        mbr = f.read(512)
        require(mbr[510:512] == b'\x55\xaa', 'L’immagine non contiene il MBR interno')
        parts = []
        for offset in (446, 462):
            p = struct.unpack('<B3sB3sII', mbr[offset:offset + 16])
            parts.append((p[2], p[4], p[5]))
        require(parts[0] == (0x83, 2048, 497664) and
                parts[1] == (0x83, 499712, system_sectors - 499712),
                'Geometria delle partizioni interne inattesa')
        for _, start, size in parts:
            require(start + size <= system_sectors, 'Partizione interna fuori limite')
            f.seek(start * SECTOR + 1024 + 56)
            require(f.read(2) == b'\x53\xef', 'Filesystem dell’immagine non riconosciuto')


def check_boot(path, max_size):
    data = Path(path).read_bytes()
    require(0 < len(data) <= max_size and data.startswith(b'ANDROID!'), 'lk2nd non valido')
    require(b'SEANDROIDENFORCE' in data[-4096:], 'Firma/trailer lk2nd assente')


def build(session, settings, system_sectors):
    session = Path(session)
    settings_file = session / 'settings.json'
    write_json(settings_file, settings)
    print('Scarico e verifico i modelli vocali e di movimento…', flush=True)
    prepare_models(session, settings['language'])
    key = session / 'installer-key'
    if not key.exists():
        run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-C', 'thinksmart-installer', '-f', key])
    build_dir = session / 'build'
    env = {
        'DEVICE_HOSTNAME': settings['hostname'], 'TIMEZONE': settings['timezone'],
        'WIFI_COUNTRY': settings['country'], 'WIFI_SSID': settings['ssid'],
        'WIFI_PSK': settings['psk'], 'SSH_AUTHORIZED_KEYS_FILE': str(key.with_suffix('.pub')),
        'ROOT_PASSWORD': '', 'WORK_DIR': str(build_dir), 'PARTS_DIR': str(ROOT / 'payload/parts'),
        'SYSTEM_SECTORS': str(system_sectors), 'WEB': '1', 'AIRPLAY': '1',
        'CUSTOMIZE': str(ROOT / 'scripts/customize.sh'),
        'INSTALLER_ROOT': str(ROOT), 'INSTALLER_SESSION': str(session),
        'LAN_TCP_PORTS': '22',
    }
    config = session / 'build.env'
    write_private(config, '\n'.join(k + '=' + shlex.quote(v) for k, v in env.items()) + '\n')
    print('Preparo il sistema completo. Il Lenovo non viene ancora modificato.', flush=True)
    with (session / 'build.log').open('w') as output:
        result = subprocess.run(['bash', str(ROOT / 'payload/system/image/build.sh'), str(config)],
                                stdout=output, stderr=subprocess.STDOUT)
    require(result.returncode == 0, 'Preparazione immagine fallita. Nessuna scrittura sul Lenovo; vedi build.log privato.')
    images = sorted((build_dir / 'out').glob('thinksmart-debian-*.img'))
    require(len(images) == 1, 'Immagine finale assente o ambigua')
    check_image(images[0], system_sectors)
    digest = sha256(images[0])
    write_json(session / 'image.json', {'path': str(images[0]), 'sha256': digest,
               'settings_sha256': sha256(settings_file), 'system_sectors': system_sectors})
    return images[0]
