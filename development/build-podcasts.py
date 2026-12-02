#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Use the isolated, extracted native/ARM64 tools without modifying host packages."""
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
SOURCE = Path(os.environ.get('ALFRED_BUILD_SOURCE', str(HERE / 'alfred-vertical-src'))).resolve()
TOOLS = HERE / 'podcast-build-tools'
LINK = Path('/tmp') / ('alfred-podcast-build-' + str(os.getuid()))
if LINK.is_symlink() and LINK.resolve() != TOOLS:
    if LINK.lstat().st_uid != os.getuid() or LINK.resolve().exists():
        raise SystemExit('Build alias is already used by another checkout')
    LINK.unlink()
if not LINK.exists():
    LINK.symlink_to(TOOLS, target_is_directory=True)
env = os.environ.copy()
env.update(CARGO_HOME=str(TOOLS / 'cargo'), RUSTUP_HOME=str(TOOLS / 'rustup'), CARGO_BUILD_JOBS='2', CARGO_TARGET_DIR=os.environ.get('ALFRED_CARGO_TARGET_DIR', str(HERE / 'alfred-vertical-src/target')), HOME_COMPANION_FIXTURE_ROOT=str(SOURCE))
env['PATH'] = str(TOOLS / 'cargo/bin') + os.pathsep + env.get('PATH', '')
cargo = str(TOOLS / 'cargo/bin/cargo')
mode = sys.argv[1] if len(sys.argv) > 1 else 'test'
if mode in ('arm64', 'calendar-arm64'):
    env.update(CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=str(LINK/'cross/cc'),
               CC_aarch64_unknown_linux_gnu=str(LINK/'cross/cc'),
               CXX_aarch64_unknown_linux_gnu=str(LINK/'cross/cxx'),
               AR_aarch64_unknown_linux_gnu=str(LINK/'cross/ar'),
               PKG_CONFIG_ALLOW_CROSS='1', PKG_CONFIG_SYSROOT_DIR=str(LINK/'cross/root'),
               PKG_CONFIG_LIBDIR=str(LINK/'cross/root/usr/lib/aarch64-linux-gnu/pkgconfig') + ':' + str(LINK/'cross/root/usr/share/pkgconfig'))
    command = [cargo,'build','--locked','--release','--target','aarch64-unknown-linux-gnu','-p','home-companion','-p','reflex','--no-default-features','--features','home-companion/fbdev,home-companion/gpu,reflex/vosk']
    if mode == 'calendar-arm64':
        command = [cargo,'build','--locked','--offline','--release','--target','aarch64-unknown-linux-gnu','-p','brain','-p','home-companion','-p','reflex','--no-default-features','--features','home-companion/fbdev,home-companion/gpu,reflex/vosk']
else:
    env.update(PKG_CONFIG_PATH=str(LINK/'native/root/usr/lib/x86_64-linux-gnu/pkgconfig'), PKG_CONFIG_SYSROOT_DIR='/')
    commands = {
        'calendar-unit-test':[cargo,'test','--locked','--offline','-p','brain','-p','reflex','--no-default-features','--lib','--tests','--','--test-threads=1'],
        'calendar-test':[cargo,'test','--locked','--offline','-p','brain','-p','home-companion','--no-default-features','--features','home-companion/fbdev','--lib','--tests','--','--test-threads=1'],
        'test':[cargo,'test','--locked','-p','home-companion','-p','reflex','--no-default-features','--features','home-companion/fbdev','--lib','--tests','--','--test-threads=1'],
        'preview':[cargo,'build','--locked','-p','home-companion','--no-default-features','--features','fbdev','--example','podcast_preview'],
        'fmt':[cargo,'fmt','-p','home-companion','-p','reflex'],
        'fmt-check':[cargo,'fmt','-p','home-companion','-p','reflex','--','--check'],
    }
    if mode not in commands:
        raise SystemExit('Use test, preview, arm64, fmt or fmt-check')
    command = commands[mode]
raise SystemExit(subprocess.call(command, cwd=SOURCE, env=env))
