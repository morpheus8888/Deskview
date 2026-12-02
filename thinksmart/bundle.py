# SPDX-License-Identifier: GPL-3.0-or-later
"""Reduce frozen archive storage without changing the Lenovo runtime bytes."""
from pathlib import Path
import gzip
import hashlib
import shutil
import tarfile
import tempfile

BOOT_FILES = frozenset((
    'vmlinuz', 'initramfs', 'config', 'System.map',
    'apq8053-lenovo-cd-18781y.dtb',
    'dtbs/qcom/apq8053-lenovo-cd-18781y.dtb',
))


def stream_hash(stream):
    digest = hashlib.sha256()
    for block in iter(lambda: stream.read(1024 * 1024), b''):
        digest.update(block)
    return digest.hexdigest()


def boot_contents(path):
    with tarfile.open(path) as archive:
        files = {}
        for member in archive:
            name = member.name.removeprefix('./')
            if name in BOOT_FILES:
                if name in files or not member.isfile():
                    raise ValueError('Duplicate or non-regular Lenovo boot input: ' + name)
                files[name] = stream_hash(archive.extractfile(member))
        if files.keys() != BOOT_FILES:
            raise ValueError('Incomplete Lenovo boot archive')
        return files


def compact_boot(source, target):
    """Keep the exact kernel/initramfs/config/map and both board DTBs."""
    source, target = Path(source), Path(target)
    expected = boot_contents(source)
    with target.open('wb') as output:
        with gzip.GzipFile(fileobj=output, filename='', mode='wb', mtime=0, compresslevel=6) as zipped:
            with tarfile.open(source) as original, tarfile.open(fileobj=zipped, mode='w') as compact:
                for member in original:
                    if member.name.removeprefix('./') in BOOT_FILES:
                        compact.addfile(member, original.extractfile(member))
    if boot_contents(target) != expected:
        raise ValueError('Boot archive changed required file contents')


def compress_archive(source, target):
    """Compress a whole tar losslessly, including its headers and padding."""
    source, target = Path(source), Path(target)
    with source.open('rb') as original, target.open('wb') as output:
        with gzip.GzipFile(fileobj=output, filename='', mode='wb', mtime=0, compresslevel=6) as zipped:
            shutil.copyfileobj(original, zipped, 1024 * 1024)
    with source.open('rb') as original, gzip.open(target, 'rb') as restored:
        if stream_hash(original) != stream_hash(restored):
            raise ValueError('Archive compression verification failed')


def optimize_parts(payload):
    """Run in a staging payload before its manifest is generated; idempotent."""
    parts = Path(payload) / 'parts'
    changes = []
    for name in ('boot', 'modules-7.1.3-msm8953', 'firmware', 'ucm'):
        original = parts / (name + '.tar')
        target = parts / (name + '.tar.gz')
        if not original.exists():
            if not target.is_file():
                raise ValueError('Missing frozen archive: ' + name)
            if name == 'boot':
                boot_contents(target)
            continue
        if target.exists():
            raise ValueError('Ambiguous raw and compressed archives: ' + name)
        before = original.stat().st_size
        with tempfile.TemporaryDirectory(prefix='.compact-', dir=parts) as tmp:
            staged = Path(tmp) / target.name
            if name == 'boot':
                compact_boot(original, staged)
            else:
                compress_archive(original, staged)
            staged.replace(target)
        original.unlink()
        changes.append({'archive': name, 'before': before, 'after': target.stat().st_size})
    return changes
