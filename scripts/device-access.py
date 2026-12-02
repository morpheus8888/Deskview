#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Use the private, relocatable device access record; never embed LAN credentials."""
import argparse
import json
from pathlib import Path
import shlex
import subprocess

WORKSPACE = Path(__file__).resolve().parents[2]
ACCESS = Path(__file__).resolve().parents[1] / 'private/device-access.json'


def connection(program='ssh', session=None):
    if session is None:
        if not ACCESS.is_file():
            raise SystemExit('Pass --session with the directory from your verified first boot.')
        state = json.loads(ACCESS.read_text())['ssh']
        key = WORKSPACE / state['key']
        hosts = WORKSPACE / state['known_hosts']
    else:
        session = Path(session).resolve()
        name = json.loads((session / 'settings.json').read_text())['hostname']
        state = {'user': 'root', 'host': name + '.local'}
        key, hosts = session / 'installer-key', session / 'known_hosts'
    if not key.is_file() or not hosts.is_file():
        raise SystemExit('Private key or verified host record missing; check the selected installation session')
    # OpenSSH parses the value of -o again: spaces need quotes even in an argv list.
    hosts_option = 'UserKnownHostsFile="' + str(hosts).replace('\\', '\\\\').replace('"', '\\"') + '"'
    args = [program, '-i', str(key), '-o', 'IdentitiesOnly=yes', '-o', 'BatchMode=yes',
            '-o', 'ConnectTimeout=10', '-o', 'StrictHostKeyChecking=yes', '-o', hosts_option]
    if state.get('host_key_alias'):
        args += ['-o', 'HostKeyAlias=' + state['host_key_alias']]
    return args, state['user'] + '@' + state['host']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--session', type=Path, help='verified installer session directory')
    commands = parser.add_subparsers(dest='action', required=True)
    commands.add_parser('status')
    execute = commands.add_parser('exec')
    execute.add_argument('command', nargs=argparse.REMAINDER)
    copy = commands.add_parser('copy')
    copy.add_argument('source', type=Path)
    copy.add_argument('destination', help='absolute device path')
    args = parser.parse_args()
    if args.action == 'copy':
        if not args.destination.startswith('/'):
            parser.error('destination must be an absolute device path')
        cmd, target = connection('scp', args.session)
        return subprocess.call(cmd + ['-O', str(args.source), target + ':' + shlex.quote(args.destination)])
    cmd, target = connection(session=args.session)
    words = args.command if args.action == 'exec' else ['systemctl', 'show', 'home-companion', '-p', 'ActiveState', '-p', 'NRestarts']
    if words and words[0] == '--':
        words = words[1:]
    if not words:
        parser.error('a remote command is required')
    return subprocess.call(cmd + [target, shlex.join(words)])


if __name__ == '__main__':
    raise SystemExit(main())
