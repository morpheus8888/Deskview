#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Write a fresh device's configuration; no copied household entities or credentials."""
from pathlib import Path
import hashlib
import ipaddress
import json
import os
import sys
import tomllib
from urllib.parse import urlsplit


def render(settings):
    q = lambda value: json.dumps(value, ensure_ascii=False)
    host = urlsplit(settings['ha_url']).hostname
    try:
        allowed = [str(ipaddress.ip_address(host))]
    except ValueError:
        allowed = []
    mac_bytes = hashlib.sha256(settings['serial'].encode()).digest()[:6]
    mac = ':'.join(f'{x:02x}' for x in bytes([0x02]) + mac_bytes[1:])
    config = f'''version = 1
[satellite]
name = {q(settings['name'])}
bind = "0.0.0.0:10700"
allowed = {json.dumps(allowed)}
[character]
dir = "/opt/home-companion/characters/alfred"
language = {q(settings['language'])}
[home_assistant]
url = {q(settings['ha_url'])}
[weather]
entity = ""
[lists]
shopping = ""
[web]
enabled = true
path = "/"
[ui]
rotation = "auto"
[camera]
enabled = {str(bool(settings.get('frigate_url'))).lower()}
url_file = "/etc/home-companion/camera-url"
latency_ms = 120
max_fps = 15
[squeezelite]
enabled = true
managed_volume = true
helper = "/opt/home-companion/squeezelite"
name = {q(settings['name'])}
mac = {q(mac)}
server = ""
[music]
enabled = true
unified_volume = true
entity_id = ""
config_entry_id = ""
[do_not_disturb]
source_entity = ""
report_entity = ""
[reflexes]
enabled = true
model_dir = "/opt/home-companion/reflex"
[airplay]
enabled = true
[audio.record]
enabled = false
[paths]
state_dir = "/var/lib/home-companion"
locales_dir = "/opt/home-companion/locales"
[log]
level = "info"
'''
    tomllib.loads(config)
    return config, mac


def configure(root, session, payload):
    root, session, payload = map(Path, (root, session, payload))
    settings = json.loads((session / 'settings.json').read_text())
    config, mac = render(settings)
    etc = root / 'etc/home-companion'
    etc.mkdir(parents=True, exist_ok=True)
    def private(path, text):
        path.write_text(text)
        path.chmod(0o640)
    private(etc / 'home-companion.toml', config)
    private(etc / 'camera-url', settings['frigate_url'] + '\n')
    brain = (payload / 'app/packaging/brain.toml.in').read_text()
    for marker, value in {'@LANG_SET@': '', '@URL_SET@': '',
                           '@LANGUAGE@': settings['language'], '@HA_URL@': settings['ha_url']}.items():
        brain = brain.replace(marker, value)
    tomllib.loads(brain)
    private(etc / 'brain.toml', brain)
    # No diagnostic photographs or cloud credentials are enabled on new devices.
    prefs = root / 'var/lib/home-companion'
    prefs.mkdir(parents=True, exist_ok=True)
    (prefs / 'settings.toml').write_text('motion_mode = 0\nmotion_sensitivity = 50\n')
    cfg = root / 'etc/thinksmart-installer.json'
    private(cfg, json.dumps({'name': settings['name'], 'hostname': settings['hostname'],
                            'ha_url': settings['ha_url'], 'player_mac': mac}, indent=2))
    # Fixed generated hostname, not an arbitrary shell/systemd fragment.
    unit = f'''[Unit]
Description=ThinkSmart sensors, camera and Bluetooth proxy
After=network-online.target bluetooth.service thinksmart-motion.service
Wants=network-online.target bluetooth.service thinksmart-motion.service
[Service]
ExecStart=/opt/bt-proxy/venv/bin/python -m bt_proxy --name {settings['hostname']} --friendly-name {settings['hostname']} --bind wlan0
Restart=on-failure
RestartSec=5
Environment=PYTHONUNBUFFERED=1
[Install]
WantedBy=multi-user.target
'''
    (root / 'etc/systemd/system').mkdir(parents=True, exist_ok=True)
    (root / 'etc/systemd/system/thinksmart-proxy.service').write_text(unit)


if __name__ == '__main__':
    configure(*sys.argv[1:])
