# SPDX-License-Identifier: GPL-3.0-or-later
"""Build the Himax board inputs on the owner's PC from pinned public distributions."""
import gzip
import hashlib
import io
import json
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import urllib.request

from .common import sha256

KVER = '7.1.3-msm8953'
MODULES = 'usr/lib/modules/' + KVER + '/'
BOOT = ('vmlinuz', 'System.map', 'config', 'dtbs/qcom/apq8053-lenovo-cd-18781y.dtb')


def fetch(item, cache, progress=None):
    target = cache / item['sha256']
    if target.is_file() and sha256(target) == target.name:
        return target
    with tempfile.NamedTemporaryFile(dir=cache, delete=False) as out:
        pending = Path(out.name)
    try:
        with urllib.request.urlopen(item['url'], timeout=90) as response, pending.open('wb') as out:
            if not response.url.startswith('https://'):
                raise ValueError('HTTPS required')
            total = int(response.headers.get('Content-Length') or 0)
            done, last = 0, 0
            while chunk := response.read(1024 * 1024):
                out.write(chunk)
                done += len(chunk)
                if progress and done - last >= 64 * 1024 * 1024:
                    progress(f'  {done // 1048576} MiB' + (f' / {total // 1048576} MiB' if total else ''))
                    last = done
        if sha256(pending) != target.name:
            raise ValueError('SHA-256 mismatch: ' + item['url'])
        pending.replace(target)
    finally:
        pending.unlink(missing_ok=True)
    return target


def partition(image, number, dest):
    with image.open('rb') as src, dest.open('wb') as out:
        mbr = src.read(512)
        start, sectors = struct.unpack_from('<II', mbr, 446 + number * 16 + 8)
        if mbr[510:] != b'\x55\xaa' or not sectors or (start + sectors) * 512 > image.stat().st_size:
            raise ValueError('Invalid bootstrap partition table')
        src.seek(start * 512)
        remaining = sectors * 512
        while remaining:
            block = src.read(min(remaining, 1024 * 1024))
            if not block:
                raise ValueError('Truncated bootstrap')
            out.write(block)
            remaining -= len(block)


def read_cpio(blob):
    raw = gzip.decompress(blob)
    offset = 0
    while raw[offset:offset + 6] == b'070701':
        fields = [int(raw[offset+i:offset+i+8], 16) for i in range(6, 110, 8)]
        start = offset + 110
        name = raw[start:start + fields[11] - 1].decode()
        start = (start + fields[11] + 3) & ~3
        end = start + fields[6]
        if end > len(raw):
            raise ValueError('Truncated initial ramdisk')
        if name == 'TRAILER!!!':
            return
        yield name, fields, raw[start:end]
        offset = (end + 3) & ~3
    raise ValueError('Invalid initial ramdisk')


def ramdisk(original, modules):
    # The bootstrap already knows how to mount the nested pmOS partitions by UUID.
    # Preserve its user space and replace the old kernel tree as one unit.
    out = io.BytesIO()
    def entry(name, fields, data):
        values = list(fields)
        values[6], values[11] = len(data), len(name.encode()) + 1
        for part in (b'070701' + ''.join(f'{v:08x}' for v in values).encode() + name.encode() + b'\0', data):
            out.write(part)
            out.write(bytes((-out.tell()) % 4))
    for name, fields, data in read_cpio(original):
        if not name.startswith('lib/modules/'):
            entry(name, fields, data)
    dirs = set()
    for ino, (relative, data) in enumerate(sorted(modules.items()), 1):
        path = Path('lib/modules') / KVER / relative
        for parent in reversed(path.parents):
            if str(parent).startswith('lib/modules/') and parent not in dirs:
                entry(str(parent), [0, stat.S_IFDIR | 0o755, 0,0,2,0,0,0,0,0,0,0,0], b'')
                dirs.add(parent)
        entry(str(path), [ino,stat.S_IFREG | 0o644,0,0,1,0,0,0,0,0,0,0,0], data)
    entry('TRAILER!!!', [0]*13, b'')
    return gzip.compress(out.getvalue(), compresslevel=6, mtime=0)


def archive(path, files):
    with tarfile.open(path, 'w:gz') as out:
        for name, data in sorted(files.items()):
            info = tarfile.TarInfo(name)
            info.size = len(data)
            out.addfile(info, io.BytesIO(data))


def prepare_board(bootstrap, kernel, parts, layout, work):
    bootfs, rootfs = work / 'boot.fs', work / 'root.fs'
    partition(bootstrap, 0, bootfs)
    partition(bootstrap, 1, rootfs)
    # debugfs reads known files without mounting the image or running ARM code.
    def dump(fs, source):
        (work / 'member').unlink(missing_ok=True)
        subprocess.run(['debugfs', '-R', 'dump ' + source + ' member', fs], cwd=work,
                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, check=True)
        return (work / 'member').read_bytes()
    modules, boot = {}, {}
    with tarfile.open(kernel, ignore_zeros=True) as apk:
        for member in apk:
            if not member.isfile():
                continue
            if member.name.startswith(MODULES):
                modules[member.name[len(MODULES):]] = apk.extractfile(member).read()
            if member.name.startswith('boot/') and member.name[5:] in BOOT:
                boot[member.name[5:]] = apk.extractfile(member).read()
    if set(boot) != set(BOOT) or 'modules.dep' not in modules:
        raise ValueError('Incomplete kernel package')
    boot['apq8053-lenovo-cd-18781y.dtb'] = boot[BOOT[-1]]
    boot['initramfs'] = ramdisk(dump(bootfs, '/initramfs'), modules)
    archive(parts/'boot.tar.gz', boot)
    archive(parts/('modules-'+KVER+'.tar.gz'), {KVER+'/'+k:v for k,v in modules.items()})
    for group, prefix in [('firmware','/lib/firmware/'),('ucm','/usr/share/alsa/ucm2/')]:
        files = {}
        for name, digest in layout[group].items():
            data = dump(rootfs, prefix + name)
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError('Incompatible board file: ' + name)
            files[name] = data
        archive(parts/(group+'.tar.gz'), files)


def prepare_public(root, target, progress=print):
    """Populate a complete release once. A failed transfer leaves only validated downloads."""
    import fcntl
    from . import __version__
    from .common import verify_payload
    parent = target.parent
    parent.mkdir(parents=True, exist_ok=True)
    with (parent / 'prepare.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if target.exists():
            return verify_payload(parent)
        if shutil.disk_usage(parent).free < 4 * 1024**3:
            raise ValueError('4 GiB free required to prepare the board files')
        cache = parent/'downloads'
        cache.mkdir(exist_ok=True)
        layout = json.loads((root/'thinksmart/board-inputs.json').read_text())
        seed = json.loads((root/'seed.json').read_text())
        incoming = {}
        for name,item in layout['downloads'].items():
            progress('Download · ' + name)
            incoming[name] = fetch(item, cache, progress)
        with tempfile.TemporaryDirectory(prefix='.prepare-',dir=parent) as tmp:
            work = Path(tmp)
            stage = work/'payload'
            for name,record in seed.items():
                source = root/'seed'/name
                if sha256(source) != record['sha256']:
                    raise ValueError('Package file differs: '+name)
                dest = stage/name
                dest.parent.mkdir(parents=True,exist_ok=True)
                shutil.copy2(source,dest)
            for name,source in incoming.items():
                if '/' in name:
                    dest=stage/name
                    dest.parent.mkdir(parents=True,exist_ok=True)
                    shutil.copyfile(source,dest)
            progress('postmarketOS · kernel, initramfs, firmware, UCM')
            prepare_board(incoming['bootstrap'],incoming['kernel'],stage/'parts',layout,work)
            # The installer runs with umask 077 for private sessions. Runtime
            # directories copied into the image must be traversable by its service users.
            for directory in stage.rglob('*'):
                if directory.is_dir():
                    directory.chmod(0o755)
            files={p.relative_to(stage).as_posix():dict(size=p.stat().st_size,sha256=sha256(p))
                   for p in sorted(stage.rglob('*')) if p.is_file()}
            manifest={'format':1,'version':__version__,'files':files,
                      'body_sha256':files['app/opt/home-companion']['sha256']}
            (stage/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
            verify_payload(work)
            stage.rename(target)
        shutil.rmtree(cache)
        return manifest
