#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Package an allowlisted source release or a private local offline release."""
from pathlib import Path
import argparse
import os
import sys
import tempfile
import tarfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from thinksmart import __version__
from thinksmart.common import sha256, verify_payload


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--offline', action='store_true', help='include local firmware inputs; do not publish blindly')
    parser.add_argument('--compression', choices=('xz', 'gzip'), default='xz',
                        help='xz produces the smaller default release; gzip is available for compatibility')
    args = parser.parse_args()
    if args.offline:
        verify_payload()
    name = (f'thinksmart-installer-{__version__}-locale-completo' if args.offline
            else f'deskview-{__version__}-source')
    out = ROOT / 'dist'
    out.mkdir(exist_ok=True)
    target = out / (name + ('.tar.xz' if args.compression == 'xz' else '.tar.gz'))
    # Positive file list shared by the public checkout and the local release.
    allowed = (ROOT / 'release-files.txt').read_text().splitlines()
    if args.offline:
        allowed = [name for name in allowed if not name.startswith('development/')]
        allowed.append('payload')
    def clean(info):
        if any(x in ('__pycache__', '.git', 'private', 'dist') for x in Path(info.name).parts) or info.name.endswith('.pyc'):
            return None
        info.uid = info.gid = 0
        info.uname = info.gname = ''
        return info
    # Finish the archive before replacing a previously verified release.
    fd, pending = tempfile.mkstemp(prefix='.' + target.name + '-', dir=out)
    os.close(fd)
    try:
        mode = 'w:xz' if args.compression == 'xz' else 'w:gz'
        options = {'preset': 3} if args.compression == 'xz' else {'compresslevel': 6}
        with tarfile.open(pending, mode, **options) as archive:
            for name_in in allowed:
                path = ROOT / name_in
                if not path.resolve().is_relative_to(ROOT) or path.is_symlink():
                    raise ValueError(f'Unexpected path in release inventory: {name_in}')
                archive.add(path, arcname=name + '/' + name_in, filter=clean,
                            recursive=(name_in == 'payload'))
        os.chmod(pending, 0o644)
        os.replace(pending, target)
    finally:
        Path(pending).unlink(missing_ok=True)
    target.with_suffix(target.suffix + '.sha256').write_text(sha256(target) + '  ' + target.name + '\n')
    print(f'{target.name}: {target.stat().st_size / 1048576:.1f} MiB')


if __name__ == '__main__':
    main()
