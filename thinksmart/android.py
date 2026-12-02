# SPDX-License-Identifier: GPL-3.0-or-later
"""Read the actual Android runtime, not a list of drivers compiled into its image."""
import re
import subprocess
from .gpt import require

PROBE = '''getprop ro.product.manufacturer; getprop ro.product.model; getprop ro.product.device; cat /proc/cmdline; cat /proc/bus/input/devices; for p in /sys/class/graphics/fb0/msm_fb_panel_info /sys/class/graphics/fb0/panel_info; do cat "$p" 2>/dev/null; done'''


def check_android(output):
    text = output.lower()
    identity = '\n'.join(text.splitlines()[:3])
    require('lenovo' in identity and re.search(r'(?<![a-z0-9])cd-18781y(?![a-z0-9])', identity),
            'Android non identifica un Lenovo ThinkSmart View CD-18781Y')
    require(not any(x in text for x in ('ft8201', 'focaltech')),
            'Variante display FocalTech non supportata dal pacchetto corrente')
    require('hx83100' in text or re.search(r'name="[^"]*himax[^"]*"', text),
            'Modello riconosciuto, ma variante display non verificabile: nessuna conversione')
    return 'CD-18781Y / Himax'


def device_state(output):
    devices = []
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 2 and fields[1] in ('device', 'unauthorized', 'offline', 'recovery', 'sideload'):
            devices.append((fields[0], fields[1]))
    if not devices:
        return 'missing'
    if len(devices) != 1:
        return 'multiple'
    return 'ready' if devices[0][1] == 'device' else devices[0][1]


def connection_state():
    result = subprocess.run(['adb', 'devices'], stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, text=True, timeout=15, check=True)
    return device_state(result.stdout)


def probe():
    result = subprocess.run(['adb', 'devices'], stdout=subprocess.PIPE,
                            stderr=subprocess.DEVNULL, text=True, timeout=15, check=True)
    devices = [line.split()[0] for line in result.stdout.splitlines()
               if len(line.split()) >= 2 and line.split()[1] == 'device']
    require(device_state(result.stdout) == 'ready' and len(devices) == 1,
            'ADB: collega e autorizza un solo Lenovo Android con Debug USB abilitato')
    serial = devices[0]
    out = subprocess.run(['adb', '-s', serial, 'shell', PROBE],
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         text=True, timeout=20, check=True).stdout
    return serial, check_android(out)
