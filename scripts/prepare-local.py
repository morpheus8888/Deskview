#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Assemble the local offline bundle from allowlisted build artifacts.

No device access, live configuration, private logs, photographs or disk images.
The resulting payload is ignored by Git; firmware redistribution is not assumed.
"""
from pathlib import Path
import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from thinksmart import __version__
from thinksmart.common import sha256, write_json
from thinksmart.bundle import optimize_parts


def copy(source, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base-payload', type=Path, default=ROOT / 'payload',
                        help='reuse the verified frozen components after development-cache cleanup')
    parser.add_argument('--output', type=Path, default=ROOT / 'payload')
    parser.add_argument('--podcast-video-helper', type=Path, help='optional ARM64 helper built for the target GStreamer runtime')
    parser.add_argument('--youtube-video-tools', type=Path,
                        help='directory with verified yt-dlp, qjs and optional node video tools')
    parser.add_argument('--build-dir', type=Path, help='ARM64 Cargo release directory for this source')
    parser.add_argument('--native-helper-dir', type=Path, help='directory containing matching native camera and web helpers')
    parser.add_argument('--verified-runtime', type=Path,
                        help='use the hash-checked November 28 ARM64 executables')
    parser.add_argument('--check-inputs', action='store_true')
    args = parser.parse_args()
    tools = ROOT / 'development'
    dest = args.output.resolve()
    frozen = args.base_payload.resolve()
    pins_path = tools / 'metadata/source-pins.json'
    if not pins_path.is_file():
        raise SystemExit('Maintenance sources missing: use the local development checkout, not the runtime archive.')
    pins = json.loads(pins_path.read_text())
    if frozen.name != 'payload':
        raise SystemExit('--base-payload must name a verified payload directory')
    from thinksmart.common import verify_payload
    verify_payload(frozen.parent)
    body = tools / 'alfred-vertical-src/target/aarch64-unknown-linux-gnu/release/home-companion'
    if args.build_dir:
        body = args.build_dir.resolve() / 'home-companion'
        if not body.with_suffix('.d').is_file():
            raise SystemExit('Missing Cargo dependency record in --build-dir')
    built_reflex = body.with_name('home-companion-reflex')
    using_built_body = body.exists()
    if args.verified_runtime:
        release = json.loads((tools / 'metadata/runtime-20261128.json').read_text())
        for directory, records in ((args.verified_runtime, release['binaries']),
                                   (tools / 'alfred-vertical-src', release['source_files'])):
            for name, digest in records.items():
                if not (directory / name).is_file() or sha256(directory / name) != digest:
                    raise SystemExit(f'File differs from the verified release: {name}')
        body = args.verified_runtime / 'home-companion'
        built_reflex = body.with_name('home-companion-reflex')
        using_built_body = True
    else:
        depfile = body.with_suffix('.d')
        if using_built_body and depfile.is_file():
            inputs = depfile.read_text().replace('\\ ', ' ')
            expected_source = str(tools / 'alfred-vertical-src/crates/home-companion/src/main.rs')
            if expected_source not in inputs:
                raise SystemExit('The shared build target belongs to an isolated application source. Keep this frozen payload; rebuild the intended source before packaging.')
        if using_built_body and not built_reflex.is_file():
            raise SystemExit('Rebuild home-companion-reflex together with the body: the new local command grammar needs the matching helper.')
        if not body.exists():
            body = tools / 'alfred-current-release/home-companion'
            fingerprints = json.loads((tools / 'alfred-current-release/source-fingerprints.json').read_text())
            changed = [name for name, expected in fingerprints.items()
                       if not (tools / 'alfred-vertical-src' / name).is_file()
                       or sha256(tools / 'alfred-vertical-src' / name) != expected]
            if changed:
                raise SystemExit('Application source changed: rebuild it before packaging; do not reuse a stale executable.')
    if not body.is_file():
        raise SystemExit('Build the ARM64 application first, or restore the verified current release.')
    video_helper = args.podcast_video_helper
    if video_helper is not None:
        with video_helper.open('rb') as stream:
            header = stream.read(20)
        if header[:6] != b'\x7fELF\x02\x01' or header[18:20] != b'\xb7\x00':
            raise SystemExit('The optional podcast video helper must be a little-endian ARM64 ELF.')
    youtube_video = args.youtube_video_tools
    video_tools = {
        'yt-dlp': 'e8665ed64d6b9172773e812f891fb707a0cb1ee8d9ef4fc1acb00cabee4c5256',
        'qjs': '2c005c7171424a598d31c53c8dc4a0ae2e4958eb6fbb37908c885a307c78187c',
    }
    bundled_node = youtube_video is not None and (youtube_video / 'node').is_file()
    if bundled_node:
        video_tools['node'] = 'd8fa08f79c8198c5a5ccc9faa5a69803052703fc9513f99e7200e0ab42e1d799'
        if not (youtube_video / 'node.LICENSE').is_file():
            raise SystemExit('Include the Node.js LICENSE as node.LICENSE beside the optional node binary.')
    if youtube_video is not None:
        if video_helper is None:
            raise SystemExit('Experimental YouTube video also requires --podcast-video-helper.')
        for name, expected in video_tools.items():
            if not (youtube_video / name).is_file() or sha256(youtube_video / name) != expected:
                raise SystemExit(f'{name} does not match the pinned experimental video tool.')
    if args.check_inputs:
        print('Verified: all maintenance sources and frozen inputs are inside this installer directory.')
        return
    if dest.exists():
        raise SystemExit('payload exists: keep it as a frozen release or remove it explicitly first')
    dest.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix='.payload-', dir=dest.parent))
    try:
        # Frozen runtime provides brain/reflex, Vosk, UxPlay, data and licences.
        shutil.copytree(frozen / 'app', stage / 'app')
        app = stage / 'app'
        src = tools / 'alfred-vertical-src'
        for name in ('locales', 'characters'):
            shutil.rmtree(app / 'opt' / name)
            shutil.copytree(src / name, app / 'opt' / name,
                            ignore=shutil.ignore_patterns('__pycache__', '*.pyc'))
        for p in (src / 'packaging').iterdir():
            if p.is_file():
                copy(p, app / 'packaging' / p.name)
        copy(src / 'packaging/install.sh', app / 'install.sh')
        maintenance = src / 'tools/music-assistant'
        provider_release = maintenance / 'ytmusic-free-v1.2.3.tar.gz'
        if sha256(provider_release) != '229359d760ac7f86b5499a036062ac64339f98f5cbe8db84abaeffe58da37f66':
            raise SystemExit('YouTube Music (Free) provider archive does not match its pinned SHA-256.')
        for component in ('restore-youtube-music-free.sh', provider_release.name):
            copy(maintenance / component, app / 'opt/maintenance' / component)
        launcher = app / 'opt/maintenance/yt-dlp'
        if youtube_video is not None:
            copy(maintenance / 'youtube-video.py', launcher)
            launcher.chmod(0o755)
        else:
            launcher.unlink(missing_ok=True)
        for name in ('yt-dlp', 'qjs', 'node'):
            target = app / 'opt/maintenance' / ('yt-dlp.pyz' if name == 'yt-dlp' else name)
            if youtube_video is not None and name in video_tools:
                copy(youtube_video / name, target)
                target.chmod(0o755)
            else:
                target.unlink(missing_ok=True)
        node_license = app / 'opt/maintenance/node.LICENSE'
        if bundled_node:
            copy(youtube_video / 'node.LICENSE', node_license)
        else:
            node_license.unlink(missing_ok=True)
        for name in ('QuickJS-NG.LICENSE', 'yt-dlp.LICENSE'):
            target = app / 'opt/maintenance' / name
            if youtube_video is not None:
                copy(maintenance / name, target)
            else:
                target.unlink(missing_ok=True)
        optional_video = app / 'opt/home-companion-podcast-video'
        if video_helper is not None:
            copy(video_helper, optional_video)
            optional_video.chmod(0o755)
        else:
            optional_video.unlink(missing_ok=True)
        copy(body, app / 'opt/home-companion')
        if using_built_body:
            copy(built_reflex, app / 'opt/home-companion-reflex')
            built_brain = body.with_name('home-companion-brain')
            if not built_brain.is_file():
                raise SystemExit('Build the matching brain with build-podcasts.py calendar-arm64 before packaging the calendar-enabled body.')
            copy(built_brain, app / 'opt/home-companion-brain')
        # Strip in the existing build root, with no build and no source mutation.
        if (tools / 'alfred-buildroot/usr/bin/aarch64-linux-gnu-strip').exists():
            subprocess.run(['bwrap', '--unshare-user', '--uid', '0', '--gid', '0',
                            '--bind', str(tools / 'alfred-buildroot'), '/',
                            '--bind', str(stage), '/tmp/installer-payload',
                            '--proc', '/proc', '--dev-bind', '/dev', '/dev',
                            '/usr/bin/aarch64-linux-gnu-strip',
                            '/tmp/installer-payload/app/opt/home-companion'], check=True)
        for name, source in {
            'home-companion-web': src / 'web/home-companion-web/home-companion-web',
            'home-companion-camera': src / 'web/home-companion-camera/home-companion-camera',
            'thinksmart-motion': src / 'web/home-companion-motion/thinksmart-motion',
            'squeezelite': next((tools / 'squeezelite-unified-src').glob('squeezelite-*/squeezelite')),
        }.items():
            native = args.native_helper_dir or args.verified_runtime
            if native and name in ('home-companion-web', 'home-companion-camera'):
                source = native / name
            copy(source, app / 'opt' / name)
        if (tools / 'alfred-buildroot/usr/bin/aarch64-linux-gnu-gcc').exists():
            motion = src / 'web/home-companion-motion'
            subprocess.run(['bwrap', '--unshare-user', '--uid', '0', '--gid', '0',
                            '--bind', str(tools / 'alfred-buildroot'), '/',
                            '--ro-bind', str(motion), '/tmp/motion-src',
                            '--bind', str(stage), '/tmp/installer-payload',
                            '--proc', '/proc', '--dev-bind', '/dev', '/dev',
                            '--chdir', '/tmp/motion-src', '/usr/bin/aarch64-linux-gnu-gcc',
                            '-O2', '-g', '-std=gnu11', '-Ivendor', '-ffunction-sections', '-fdata-sections',
                            '-Wl,--gc-sections', 'main.c', 'camera_api.c', 'motion_debug.c', 'vision_guard.c',
                            'vendor/tsvcam.c', 'vendor/tsvsel.c', '-Wl,-Bstatic', '-lturbojpeg',
                            '-Wl,-Bdynamic', '-lm', '-o', '/tmp/installer-payload/app/opt/thinksmart-motion'], check=True)
        else:
            copy(frozen / 'app/opt/thinksmart-motion', app / 'opt/thinksmart-motion')
        for name in ('home-companion', 'home-companion-brain', 'home-companion-reflex',
                     'home-companion-camera', 'home-companion-web', 'thinksmart-motion', 'squeezelite'):
            data = (app / 'opt' / name).read_bytes()[:20]
            if data[:4] != b'\x7fELF' or data[18:20] != b'\xb7\x00':
                raise ValueError(f'{name} is not AArch64 ELF')
        (app / 'SHA256SUMS').unlink(missing_ok=True)
        (app / 'VERSION').write_text(f'version={__version__}-thinksmart-installer\n')
        # Only public helper sources, never installation scripts with per-device hashes.
        for name in ('home-companion-wifi', 'home-companion-motion'):
            source = src / 'web' / name
            for p in source.iterdir():
                if p.suffix in ('.py', '.service', '.socket', '.json', '.txt', '.conf'):
                    copy(p, stage / 'helpers' / p.name)
        copy(src / 'packaging/thinksmart-motion.service', stage / 'helpers/thinksmart-motion.service')
        camera = tools / 'thinksmart-camera-port'
        for source, name in ((camera / 'driver/s5kc505a.ko', 's5kc505a.ko'),
                             (camera / 'camera.dtb', 'camera.dtb')):
            copy(source, stage / 'hardware' / name)
        image_source = tools / 'thinksmart-view-debian'
        for name in ('build.sh', 'verify.sh'):
            copy(image_source / 'image' / name, stage / 'system/image' / name)
        shutil.copytree(image_source / 'image/rootfs', stage / 'system/image/rootfs')
        copy(image_source / 'LICENSE', stage / 'system/LICENSE')
        for p in (image_source / 'image/parts').iterdir():
            if p.name.endswith(('.tar', '.tar.gz', '.ko', '.deb')):
                copy(p, stage / 'parts' / p.name)
        copy(frozen / 'hardware/lk2nd.img', stage / 'hardware/lk2nd.img')
        proxy_archive = next((tools / 'sources').glob('bt-proxy-*.tar.gz'))
        with tarfile.open(proxy_archive) as tf:
            tf.extractall(stage / 'proxy-source', filter='data')
        proxy_base = next((stage / 'proxy-source').iterdir())
        shutil.move(proxy_base, stage / 'proxy')
        (stage / 'proxy-source').rmdir()
        shutil.rmtree(stage / 'proxy/bt_proxy')
        shutil.copytree(tools / 'bt-proxy-lux-src/bt_proxy', stage / 'proxy/bt_proxy',
                        ignore=shutil.ignore_patterns('__pycache__', '*.pyc'))
        copy(tools / 'bt-proxy-lux-src/pyproject.toml', stage / 'proxy/pyproject.toml')
        # EDL sources + its loader database: frozen current source, no environments or caches.
        edl_source = frozen / 'edl'
        for name in ('edl.py', 'requirements.txt', 'LICENSE'):
            copy(edl_source / name, stage / 'edl' / name)
        shutil.copytree(edl_source / 'edlclient', stage / 'edl/edlclient',
                        ignore=shutil.ignore_patterns('__pycache__', '*.pyc', 'Logs'))
        # Carry only this board's signed programmer, not the whole multi-device database.
        loader = list((edl_source / 'Loaders').rglob('000660e160008000_b9eca30dfea46934*'))
        if len(loader) != 1:
            raise ValueError('Expected exactly one signed programmer for this board')
        copy(loader[0], stage / 'edl/Loaders' / loader[0].relative_to(edl_source / 'Loaders'))
        # Store corresponding source with the local artifact (licences remain in each tree).
        with tarfile.open(stage / 'app-source.tar.gz', 'w:gz') as tf:
            allowed = ['Cargo.toml', 'Cargo.lock', 'build.rs', 'LICENSE', 'FORK.md', 'AGENTS.md', 'docs',
                       'crates', 'integrations', 'web', 'tools', 'packaging', 'third_party', '.cargo', 'characters', 'locales']
            def public(info):
                if any(x in ('target', '.git', '__pycache__', 'node_modules', 'third_party_cache')
                       for x in Path(info.name).parts) or info.name.endswith('.pyc'):
                    return None
                return info
            for name in allowed:
                if (src / name).exists():
                    tf.add(src / name, arcname='home-companion/' + name, filter=public)
        with tarfile.open(stage / 'hardware-source.tar.gz', 'w:gz') as tf:
            for name in ('s5kc505a.c', 'Makefile'):
                tf.add(camera / 'driver' / name, arcname='camera/' + name)
            for name in ('camera.dts', 'README.md'):
                tf.add(camera / name, arcname='camera/' + name)
            sq = next((tools / 'squeezelite-unified-src').glob('squeezelite-*'))
            for p in sq.iterdir():
                if p.is_file() and (p.suffix in ('.c', '.h', '.md') or p.name in ('LICENSE.txt', 'Makefile')):
                    tf.add(p, arcname='squeezelite/' + p.name)
        revision = subprocess.check_output(['git', '-C', str(src), 'rev-parse', 'HEAD'], text=True).strip()
        edl_revision = (subprocess.check_output(['git', '-C', str(edl_source), 'rev-parse', 'HEAD'], text=True).strip()
                        if (edl_source / '.git').exists() else pins['edl-src']['commit'])
        (stage / 'PROVENANCE.md').write_text(
            '# Local frozen inputs\n\nHome Companion local portrait fork: ' + revision +
            ' (including local working changes; exact sources in app-source.tar.gz).\n\n'
            'EDL: https://github.com/bkerler/edl at ' + edl_revision + '.\n\n'
            'System: https://github.com/m0s4ik/thinksmart-view-debian (local frozen builder).\n'
            'Hardware research: https://github.com/jethac/lenovo-thinksmart-view .\n\n'
            'Firmware/kernel inputs are local build inputs, not cleared for public redistribution. '
            'Do not upload this payload to GitHub without reviewing its component licences. '
            'No personal configuration or device backup was included.\n\n'
            'Boot archive carries only the exact Lenovo kernel, initramfs, config, System.map and both board DTBs. '
            'Kernel modules, firmware and UCM archives are compressed losslessly; all module contents are retained.\n')
        optimize_parts(stage)
        files = {str(p.relative_to(stage)): {'size': p.stat().st_size, 'sha256': sha256(p)}
                 for p in sorted(stage.rglob('*')) if p.is_file()}
        write_json(stage / 'manifest.json', {'format': 1, 'version': __version__,
                   'body_sha256': sha256(app / 'opt/home-companion'),
                   'source_revision': revision, 'files': files})
        stage.rename(dest)
        print(f'Local payload ready: {len(files)} files; '
              f'{sum(x["size"] for x in files.values()) / 1048576:.1f} MiB')
    finally:
        if stage.exists():
            shutil.rmtree(stage)


if __name__ == '__main__':
    main()
