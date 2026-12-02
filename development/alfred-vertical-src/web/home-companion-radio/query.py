# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Bounded Radio Browser discovery via the device's existing Python TLS stack.

Invoked only by the music worker. No login, local service or additional package.
"""
import json
import os
import random
import re
import socket
import sys
import urllib.parse
import urllib.request

LIMIT = 9
MAX_BYTES = 1 << 20
AGENT = 'Alfred-home-companion/0.1 (RadioBrowser client)'


def query_parameters(mode, offset, tag=''):
    if mode not in (1, 2, 3, 4, 5, 6) or not 0 <= offset <= 1000000:
        raise ValueError('invalid query')
    if mode == 5 and tag not in ('jazz', 'rock', 'pop', 'classical', 'chillout', 'electronic'):
        raise ValueError('invalid genre')
    q = dict(limit=LIMIT, offset=offset, hidebroken='true',
             order={1: 'random', 2: 'clickcount', 3: 'clicktrend', 4: 'clickcount', 5: 'clickcount', 6: 'name'}[mode],
             reverse='false' if mode == 6 else 'true')
    if mode == 4:
        region = os.environ.get('DESKVIEW_REGION', '').upper()
        if re.fullmatch('[A-Z]{2}', region):
            q['countrycode'] = region
    if mode == 5:
        q['tag'] = tag
    return q


def discover():
    socket.setdefaulttimeout(4)
    hosts = []
    try:
        addresses = list({a[4][0] for a in socket.getaddrinfo('all.api.radio-browser.info', 443, type=socket.SOCK_STREAM)})
        random.shuffle(addresses)
        for addr in addresses[:3]:
            try:
                name = socket.gethostbyaddr(addr)[0]
                if re.fullmatch(r'[a-z0-9-]+\.api\.radio-browser\.info', name):
                    hosts.append(name)
            except OSError:
                pass
    except OSError:
        pass
    if not hosts:
        hosts = ['de1.api.radio-browser.info', 'nl1.api.radio-browser.info', 'de2.api.radio-browser.info']
    random.shuffle(hosts)
    return hosts[:2]


def normalize(data):
    if not isinstance(data, list):
        raise ValueError('invalid response')
    rows = []
    for item in data[:LIMIT]:
        uid = item.get('stationuuid', '')
        name = str(item.get('name', '')).strip()[:256]
        if not re.fullmatch(r'[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}', uid) or not name:
            continue
        detail = ' · '.join(x for x in (str(item.get('countrycode', ''))[:2], str(item.get('tags', ''))[:100]) if x)
        rows.append(dict(uri='radiobrowser://radio/' + uid, name=name, detail=detail, kind='radio'))
    return rows


def fetch(mode, offset, tag=''):
    parameters = urllib.parse.urlencode(query_parameters(mode, offset, tag))
    for host in discover():
        try:
            request = urllib.request.Request('https://' + host + '/json/stations/search?' + parameters,
                                             headers={'User-Agent': AGENT, 'Accept': 'application/json'})
            with urllib.request.urlopen(request, timeout=5) as response:
                body = response.read(MAX_BYTES + 1)
            if len(body) > MAX_BYTES:
                raise ValueError('response too large')
            return normalize(json.loads(body))
        except (OSError, ValueError):
            pass
    raise RuntimeError('directory unavailable')


if __name__ == '__main__':
    try:
        request = json.loads(sys.argv[1])
        print(json.dumps(fetch(int(request['mode']), int(request['offset']), str(request.get('tag', '')))))
    except (KeyError, ValueError, RuntimeError, OSError):
        print('[]', file=sys.stderr)
        sys.exit(1)
