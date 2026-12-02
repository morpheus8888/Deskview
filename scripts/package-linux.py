#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a menu launcher and the redistributable installer runtime for Debian/Ubuntu."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from thinksmart import __version__
from thinksmart.common import sha256, verify_payload


def distributable(name):
    if name.endswith('.before-empty-gpt-fix') or name.startswith((
        'edl/edlclient/Tools/', 'edl/edlclient/Windows/', 'edl/edlclient/Library/TestFiles/',
    )):
        return False
    if name.startswith(('app-source.', 'hardware-source.', 'edl/Loaders/', 'parts/boot.tar',
                        'parts/firmware.tar', 'parts/ucm.tar', 'parts/modules-', 'hardware/lk2nd',
                        'app/opt/characters/alfred/stopword/basta', 'app/opt/characters/alfred/stopword/stop_alfred',
                        'app/opt/characters/alfred/stopword/curves/', 'PROVENANCE.md')):
        return False
    return True


def main():
    manifest = verify_payload()
    if manifest['version'] != __version__:
        raise ValueError('Build a matching local release first')
    out = ROOT/'dist'
    out.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as temp:
        pkg = Path(temp)/'pkg'
        base = pkg/'usr/lib/thinksmart-installer'
        base.mkdir(parents=True)
        for name in ('install.py','avvia.sh','LICENSE','README.md','README.en.md','CREDITS.md'):
            shutil.copy2(ROOT/name, base/name)
        for folder in ('thinksmart','scripts','docs'):
            shutil.copytree(ROOT/folder,base/folder,ignore=shutil.ignore_patterns('__pycache__','*.pyc'))
        seed = base/'seed'
        seed.mkdir()
        files = {k:v for k,v in manifest['files'].items() if distributable(k)}
        for name in files:
            dest = seed/name
            dest.parent.mkdir(parents=True,exist_ok=True)
            shutil.copy2(ROOT/'payload'/name,dest)
            dest.chmod(0o755 if dest.stat().st_mode & 0o111 else 0o644)
        (base/'seed.json').write_text(json.dumps(files,sort_keys=True))
        (base/'payload').symlink_to('/var/lib/thinksmart-installer/'+__version__+'/payload')
        menu = pkg/'usr/share/applications/thinksmart-installer.desktop'
        menu.parent.mkdir(parents=True)
        menu.write_text('[Desktop Entry]\nType=Application\nName=ThinkSmart Installer\n'
                        'Comment=Install Alfred on Lenovo ThinkSmart View\nIcon=computer\nTerminal=true\n'
                        'Exec=/usr/lib/thinksmart-installer/scripts/desktop.sh\nCategories=System;Utility;\n')
        notices = pkg/'usr/share/doc/thinksmart-installer'
        notices.mkdir(parents=True)
        shutil.copy2(ROOT/'LICENSE', notices/'COPYING')
        shutil.copy2(ROOT/'CREDITS.md', notices/'copyright')
        control=pkg/'DEBIAN/control'
        control.parent.mkdir()
        control.write_text(f'Package: thinksmart-installer\nVersion: {__version__}\nArchitecture: amd64\n'
                           'Maintainer: morpheus8888 <morpheus8888@users.noreply.github.com>\n'
                           'Depends: python3 (>= 3.11), sudo, e2fsprogs, x-terminal-emulator\n'
                           'Description: Guided Lenovo ThinkSmart View installer for Linux\n')
        path=out/f'thinksmart-installer_{__version__}_amd64.deb'
        tmp=Path(temp)/path.name
        subprocess.run(['dpkg-deb','--root-owner-group','-Zxz','-z3','--build',pkg,tmp],check=True)
        tmp.replace(path)
        path.with_name(path.name+'.sha256').write_text(sha256(path)+'  '+path.name+'\n')


if __name__ == '__main__':
    main()
