#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Resolve this device's Music Assistant player after the normal QR link.

No API key, household entity name or assumption about another user's pipeline.
Ambiguous resources remain unconfigured. No play/voice/house command is issued.
"""
from pathlib import Path
from contextlib import closing
import hashlib
import json
import os
import re
import tomllib
import subprocess
import time


def choose_music(registry, states, mac):
    def addresses(value):
        return {re.sub('[:-]', '', match.lower()) for match in
                re.findall(r'(?<![a-zA-Z0-9])(?:[0-9a-fA-F]{2}(?::[0-9a-fA-F]{2}){5}|[0-9a-fA-F]{2}(?:-[0-9a-fA-F]{2}){5}|[0-9a-fA-F]{12})(?![a-zA-Z0-9])', str(value))}
    target = re.sub('[:-]', '', mac.lower())
    matches = []
    by_id = {r['entity_id']: r for r in registry}
    for state in states:
        entity = state['entity_id']
        if not entity.startswith('media_player.'):
            continue
        attrs = state.get('attributes', {})
        record = by_id.get(entity, {})
        # Both the integration and the unique identity must match our receiver.
        if record.get('platform') != 'music_assistant':
            continue
        values = (attrs.get('mass_player_id', ''), attrs.get('player_id', ''), record.get('unique_id', ''))
        if any(target in addresses(value) for value in values):
            matches.append((entity, record.get('config_entry_id', '')))
    return matches[0] if len(matches) == 1 and matches[0][1] else None


def ws_query(url, token):
    import websocket
    ws_url = url.replace('http://', 'ws://', 1) + '/api/websocket'
    try:
        with closing(websocket.create_connection(ws_url, timeout=10)) as ws:
            if json.loads(ws.recv()).get('type') != 'auth_required':
                raise ValueError('auth protocol')
            ws.send(json.dumps({'type': 'auth', 'access_token': token}))
            if json.loads(ws.recv()).get('type') != 'auth_ok':
                raise ValueError('auth denied')
            results = []
            for i, command in enumerate(('config/entity_registry/list', 'get_states'), 1):
                ws.send(json.dumps({'id': i, 'type': command}))
                result = json.loads(ws.recv())
                if result.get('id') != i or not result.get('success'):
                    raise ValueError('query denied')
                results.append(result['result'])
            return results
    except websocket.WebSocketException as error:
        raise OSError("Home Assistant WebSocket disconnected") from error


def update_music(path, entity, entry, scope=None):
    """Replace our own binding only. Keep explicit edits intact."""
    path = Path(path)
    text = path.read_text()
    current = tomllib.loads(text)['music']
    old = [current.get('entity_id', ''), current.get('config_entry_id', '')]
    block = re.search(r'(?ms)^\[music\]\n(.*?)(?=^\[|\Z)', text)
    if not block:
        return False
    content = block[0]
    marker = re.search(r'^# thinksmart-binding (.+)\n', content, re.M)
    previous = json.loads(marker[1]) if marker else {}
    if any(old) and previous.get('player') != old:
        return False
    # During an outage keep an existing binding only within its original link.
    if entity is None:
        if not marker or previous.get('scope') == scope:
            return False
        entity, entry = '', ''
    new = [entity, entry]
    if new == old and previous.get('scope') == scope:
        return False
    if marker:
        content = content[:marker.start()] + content[marker.end():]
    for name, value in zip(('entity_id', 'config_entry_id'), new):
        content = re.sub(r'(?m)^' + name + r'\s*=.*$', lambda _: name + ' = ' + json.dumps(value), content)
    if scope and entity:
        content = content.replace('[music]\n', '[music]\n# thinksmart-binding ' +
                                  json.dumps({'scope': scope, 'player': new}) + '\n', 1)
    result = text[:block.start()] + content + text[block.end():]
    if result == text:
        return False
    tomllib.loads(result)
    tmp = path.with_suffix('.discovery.tmp')
    stat = path.stat()
    tmp.write_text(result)
    tmp.chmod(stat.st_mode & 0o777)
    os.chown(tmp, stat.st_uid, stat.st_gid)
    os.replace(tmp, path)
    return True


def reconcile(config, auth, mac):
    configured = tomllib.loads(config.read_text())['home_assistant'].get('url', '')
    # Match the body's precedence: an explicit administrator override wins,
    # otherwise the current address is the one saved on the touch screen.
    if not configured:
        try:
            configured = tomllib.loads((auth.parent / 'settings.toml').read_text()).get('ha_url', '')
        except FileNotFoundError:
            pass
    origin = configured.rstrip('/')
    try:
        tokens = json.loads(auth.read_text())
    except FileNotFoundError:
        tokens = {}
    if tokens.get('hass_url', '').rstrip('/') != origin or not tokens.get('refresh_token'):
        return update_music(config, None, None)
    scope = hashlib.sha256((origin + '\0' + tokens['refresh_token']).encode()).hexdigest()
    if tokens['expires_at'] < time.time() + 60:
        return update_music(config, None, None, scope)
    try:
        registry, states = ws_query(origin, tokens['access_token'])
    except (OSError, ValueError, TimeoutError):
        return update_music(config, None, None, scope)
    if json.loads(auth.read_text()).get('refresh_token') != tokens['refresh_token']:
        return False
    selected = choose_music(registry, states, mac) or ('', '')
    return update_music(config, *selected, scope=scope)


def main():
    info = json.loads(Path('/etc/thinksmart-installer.json').read_text())
    auth = Path('/var/lib/home-companion/ha-auth.json')
    config = Path('/etc/home-companion/home-companion.toml')
    restart_needed = False
    while True:
        try:
            restart_needed = reconcile(config, auth, info['player_mac']) or restart_needed
            if restart_needed:
                subprocess.run(['systemctl', 'restart', 'home-companion.service'], check=True)
                restart_needed = False
        except Exception as error:
            print('Discovery retry: ' + type(error).__name__, flush=True)
        time.sleep(30)


if __name__ == '__main__':
    main()
