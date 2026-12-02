# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import hashlib
import json
import ipaddress
import re
import os
import subprocess
import tempfile
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parent.parent


def sha256(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as f:
        for block in iter(lambda: f.read(4 * 1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def write_private(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    fd, tmp = tempfile.mkstemp(prefix='.' + path.name, dir=path.parent)
    try:
        with os.fdopen(fd, 'w') as f:
            f.write(value)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    finally:
        Path(tmp).unlink(missing_ok=True)


def write_json(path, value):
    write_private(path, json.dumps(value, indent=2) + '\n')


def run(args, *, capture=False, **kwargs):
    result = subprocess.run([str(a) for a in args], check=True,
                            stdout=subprocess.PIPE if capture else None,
                            stderr=subprocess.STDOUT if capture else None, **kwargs)
    return result.stdout.decode(errors='replace') if capture else result


def checked_url(value, schemes):
    if not value or len(value) > 4096 or any(ord(c) < 33 for c in value):
        raise ValueError('Indirizzo non valido')
    p = urllib.parse.urlsplit(value)
    if p.scheme not in schemes or not p.hostname or p.fragment or p.query:
        raise ValueError('Schema o indirizzo non supportato')
    try:
        ipaddress.ip_address(p.hostname)
    except ValueError:
        if not re.fullmatch(r'[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?', p.hostname) or '..' in p.hostname:
            raise ValueError('Nome del server non valido') from None
    try:
        port = p.port
    except ValueError as error:
        raise ValueError('Porta non valida') from error
    if port is not None and not 1 <= port <= 65535:
        raise ValueError('Porta non valida')
    return p


def ha_url(value):
    p = checked_url(value, ('http',))
    if p.username or p.password or p.path not in ('', '/'):
        raise ValueError('Usa l’indirizzo HTTP locale di Home Assistant, senza percorso o credenziali')
    return value.rstrip('/')


def frigate_url(value):
    p = checked_url(value, ('http', 'https', 'rtsp', 'rtsps'))
    if p.scheme in ('rtsp', 'rtsps'):
        if not p.path or p.path == '/':
            raise ValueError('Manca il nome dello stream RTSP')
        return value
    if p.username or p.password or p.path not in ('', '/'):
        raise ValueError('Inserisci la base Frigate oppure l’URL RTSP completo')
    host = '[' + p.hostname + ']' if ':' in p.hostname else p.hostname
    return f'rtsp://{host}:8554/birdseye'


def verify_payload(root=ROOT):
    payload = root / 'payload'
    try:
        manifest = json.loads((payload / 'manifest.json').read_text())
    except FileNotFoundError:
        raise ValueError('Pacchetto incompleto: usa l’archivio locale completo con la cartella payload') from None
    if manifest.get('format') != 1 or not manifest.get('files'):
        raise ValueError('Manifest del pacchetto non valido')
    for name, record in manifest['files'].items():
        path = payload / name
        if Path(name).is_absolute() or '..' in Path(name).parts or not path.is_file():
            raise ValueError('File del pacchetto assente o percorso non valido')
        if path.is_symlink() or not path.resolve().is_relative_to(payload.resolve()):
            raise ValueError('Collegamento non ammesso nel pacchetto')
        if path.stat().st_size != record['size'] or sha256(path) != record['sha256']:
            raise ValueError(f'File del pacchetto alterato: {name}')
    return manifest


def download(url, destination, expected):
    checked_url(url, ('https',))
    destination = Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists() and sha256(destination) == expected:
        return
    tmp = destination.with_suffix('.download')
    try:
        with urllib.request.urlopen(url, timeout=60) as response, tmp.open('wb') as output:
            if urllib.parse.urlsplit(response.url).scheme != 'https':
                raise ValueError('Download reindirizzato senza HTTPS')
            while chunk := response.read(1024 * 1024):
                output.write(chunk)
        if sha256(tmp) != expected:
            raise ValueError('Checksum del download errato')
        os.replace(tmp, destination)
    finally:
        tmp.unlink(missing_ok=True)
