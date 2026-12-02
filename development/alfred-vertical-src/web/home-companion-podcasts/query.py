# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Bounded Italian podcast discovery and RSS episodes; Python's existing TLS stack.

Apple's Italian charts are a starting selection, not a complete census. Search
queries reach the wider directory (200 candidates per query). Feed language,
not storefront country, determines whether a show belongs in this catalog.
"""
import base64
import datetime
import email.utils
import html
import concurrent.futures
import hashlib
import heapq
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import ipaddress
import itertools
import json
import os
from pathlib import Path
import re
import secrets
import socket
import sys
import struct
import subprocess
import tempfile
import threading
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

PAGE_SIZE = 8
RECENT_LIMIT = 24
RECENT_CHOICES = (10, RECENT_LIMIT, 40)
MAX_FAVORITES = 1000
MAX_DIRECT_FEEDS = 32
EPISODE_SCHEMA = 3
MAX_BODY = 4 << 20
GENRES = ('', '1487', '1489', '1533', '1488', '1303', '1324', '1318', '1321')
AGENT = 'Alfred-home-companion/0.1 (podcast RSS client)'
CACHE = Path(os.environ.get('XDG_CACHE_HOME') or Path.home() / '.cache') / ('alfred-podcasts-' + str(os.getuid()))


def clean(value, limit=256):
    return ' '.join(str(value or '').split())[:limit]


def public_url(url):
    p = urllib.parse.urlsplit(url)
    if p.scheme not in ('http', 'https') or not p.hostname or p.username or p.password or len(url) > 2048:
        raise ValueError('invalid URL')
    if p.port not in (None, 80, 443):
        raise ValueError('invalid port')
    addresses = socket.getaddrinfo(p.hostname, p.port or (443 if p.scheme == 'https' else 80), type=socket.SOCK_STREAM)
    if not addresses or any(not ipaddress.ip_address(a[4][0]).is_global for a in addresses):
        raise ValueError('non-public URL')
    return url


class Redirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return super().redirect_request(req, fp, code, msg, headers, public_url(newurl))


def read(url, language_only=False):
    request = urllib.request.Request(public_url(url), headers={'User-Agent': AGENT, 'Accept': 'application/json, application/rss+xml, application/xml, text/xml'})
    with urllib.request.build_opener(Redirects).open(request, timeout=3) as response:
        if language_only:
            parser = ET.XMLPullParser(events=('start', 'end'))
            seen_root = False
            seen_channel = False
            xml_lang = '{http://www.w3.org/XML/1998/namespace}lang'
            fallback = ''
            for _ in range(32):
                block = response.read1(4096)
                if not block:
                    break
                if b'<!ENTITY' in block.upper() or b'<!DOCTYPE' in block.upper():
                    raise ValueError('unsupported XML')
                parser.feed(block)
                for event, element in parser.read_events():
                    if event == 'start' and not seen_root:
                        if element.tag != 'rss':
                            raise ValueError('not an RSS feed')
                        seen_root = True
                        fallback = element.get(xml_lang, '')
                    if event == 'start' and element.tag == 'channel':
                        seen_channel = True
                        fallback = element.get(xml_lang, fallback)
                    if event == 'end' and seen_channel and element.tag == 'language':
                        return language_tag(element.text)
                    if event == 'end' and element.tag == 'channel':
                        return language_tag(fallback)
            if not seen_channel:
                raise ValueError('RSS channel missing')
            return language_tag(fallback)
        body = response.read(MAX_BODY + 1)
        if len(body) > MAX_BODY:
            raise ValueError('response too large')
        return body


def cache_file(key):
    return CACHE / (hashlib.sha256(key.encode()).hexdigest() + '.json')


def cached(key, ttl, loader):
    path = cache_file(key)
    try:
        if time.time() - path.stat().st_mtime < ttl:
            return json.loads(path.read_text())
    except (OSError, ValueError):
        pass
    value = loader()
    try:
        CACHE.mkdir(mode=0o700, parents=True, exist_ok=True)
        fd, temporary = tempfile.mkstemp(dir=CACHE)
        with os.fdopen(fd, 'w') as f:
            json.dump(value, f)
        os.replace(temporary, path)
        files = sorted(CACHE.glob('*.json'), key=lambda p: p.stat().st_mtime, reverse=True)
        total = 0
        for i, item in enumerate(files):
            total += item.stat().st_size
            if i >= 256 or total > 16 << 20:
                item.unlink(missing_ok=True)
    except OSError:
        pass
    return value


def api(path):
    url = 'https://itunes.apple.com/' + path
    return cached(url, 3600, lambda: json.loads(read(url)))


def candidates(text, genre, country='IT'):
    if text:
        query = dict(term=text, country=country, media='podcast', entity='podcast', limit=200)
        if genre:
            query['genreId'] = genre
        rows = api('search?' + urllib.parse.urlencode(query)).get('results', [])
        return [r for r in rows if not genre or genre in r.get('genreIds', [])]
    url = country.lower() + '/rss/toppodcasts/limit=200' + ('/genre=' + genre if genre else '') + '/json'
    entries = api(url).get('feed', {}).get('entry', [])
    if isinstance(entries, dict):
        entries = [entries]
    ids = [e.get('id', {}).get('attributes', {}).get('im:id', '') for e in entries]
    ids = [v for v in ids if re.fullmatch(r'\d{1,16}', v)]
    if not ids:
        return []
    result = []
    lookups = ['lookup?' + urllib.parse.urlencode(dict(id=','.join(ids[first:first + 50]), country=country)) for first in range(0, len(ids), 50)]
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        for response in pool.map(api, lookups):
            result.extend(response.get('results', []))
    order = {v: i for i, v in enumerate(ids)}
    return sorted(result, key=lambda v: order.get(str(v.get('collectionId')), len(ids)))


def italian(row):
    url = row.get('feedUrl', '')
    if not url:
        return False
    try:
        language = cached('language:' + url, 86400, lambda: read(url, True))
        return language == 'it' or language.startswith('it-')
    except (OSError, ValueError, ET.ParseError):
        return False


def show(row):
    uid = str(row.get('collectionId', ''))
    name = clean(row.get('collectionName') or row.get('trackName'))
    if not re.fullmatch(r'\d{1,16}', uid) or not name:
        return None
    meta = stored(CATALOG / ('metadata-' + uid + '.json'), {})
    return dict(uri='podcast://itunes/' + uid, name=name, detail='', kind='podcast',
                metadata=dict(publisher=meta.get('publisher') or clean(row.get('artistName')),
                              description=meta.get('description', ''), published=meta.get('published', ''),
                              cover=meta.get('cover', ''), latest=meta.get('published', ''), duration=0))


def plain(value, limit=2400):
    return clean(re.sub(r'<[^>]*>', ' ', html.unescape(str(value or ''))), limit)


def publication_date(value):
    value = str(value or '').strip()
    try:
        return email.utils.parsedate_to_datetime(value)
    except (ValueError, TypeError, OverflowError):
        try:
            return datetime.datetime.fromisoformat(value.replace('Z', '+00:00'))
        except (ValueError, TypeError, OverflowError):
            return None


def date_iso(value):
    date = publication_date(value)
    return date.date().isoformat() if date else ''


def release_time(date):
    if date is None:
        return 0
    if date.tzinfo is None:
        date = date.replace(tzinfo=datetime.timezone.utc)
    try:
        return int(date.timestamp())
    except (OSError, OverflowError, ValueError):
        return 0


def duration_seconds(value):
    text = str(value or '').strip()
    if not re.fullmatch(r'\d{1,6}(?::\d{1,2}){0,2}', text):
        return 0
    parts = [int(v) for v in text.split(':')]
    if len(parts) > 1 and any(v >= 60 for v in parts[1:]):
        return 0
    total = 0
    for v in parts:
        total = total * 60 + v
    return total if total <= 604800 else 0



PROBE_BYTES = 128 << 10


def _synchsafe(value):
    if len(value) != 4 or any(v & 128 for v in value):
        return None
    return sum(v << (7 * (3 - i)) for i, v in enumerate(value))


def _id3_length(head):
    if not head.startswith(b'ID3'):
        return 0, 0
    size = _synchsafe(head[6:10])
    if size is None or head[3] not in (3, 4):
        return len(head), 0
    end = 10 + size + (10 if head[3] == 4 and head[5] & 16 else 0)
    cursor, duration = 10, 0
    while cursor + 10 <= min(end, len(head)):
        tag = head[cursor:cursor + 4]
        count = _synchsafe(head[cursor + 4:cursor + 8]) if head[3] == 4 else int.from_bytes(head[cursor + 4:cursor + 8], 'big')
        if count is None or count <= 0 or cursor + 10 + count > min(end, len(head)):
            break
        if tag == b'TLEN':
            value = head[cursor + 10:cursor + 10 + count]
            try:
                text = value[1:].decode(('latin1', 'utf-16', 'utf-16-be', 'utf-8')[value[0]]).strip('\x00 ')
                milliseconds = int(text)
                if 0 < milliseconds <= 604800000:
                    duration = round(milliseconds / 1000)
            except (ValueError, IndexError, UnicodeError):
                pass
        cursor += 10 + count
    return end, duration


def _mp3_frame(head, offset):
    if offset + 4 > len(head):
        return None
    word = int.from_bytes(head[offset:offset + 4], 'big')
    version, layer, rate_index, bitrate_index = (word >> 19) & 3, (word >> 17) & 3, (word >> 10) & 3, (word >> 12) & 15
    if word >> 21 != 2047 or version == 1 or layer != 1 or rate_index == 3 or bitrate_index in (0, 15):
        return None
    rate = (44100, 48000, 32000)[rate_index] // (1 if version == 3 else 2 if version == 2 else 4)
    bitrate = ((0,32,40,48,56,64,80,96,112,128,160,192,224,256,320) if version == 3 else (0,8,16,24,32,40,48,56,64,80,96,112,128,144,160))[bitrate_index] * 1000
    samples = 1152 if version == 3 else 576
    size = samples * bitrate // (8 * rate) + ((word >> 9) & 1)
    side = (17 if ((word >> 6) & 3) == 3 else 32) if version == 3 else (9 if ((word >> 6) & 3) == 3 else 17)
    crc = 0 if word & (1 << 16) else 2
    return dict(rate=rate, bitrate=bitrate, samples=samples, size=size, xing=offset + 4 + crc + side)


def mp3_duration(head, total=None, offset=0):
    """Read an MP3 header or estimate from a verified run of constant-rate frames."""
    start, tlen = _id3_length(head)
    if tlen:
        return dict(duration=tlen, duration_estimated=False, duration_source='mp3-tlen')
    for pos in range(start, min(start + 4096, len(head) - 4)):
        frame = _mp3_frame(head, pos)
        if frame is None:
            continue
        following = _mp3_frame(head, pos + frame['size'])
        if following is None or following['rate'] != frame['rate']:
            continue
        xing = frame['xing']
        count = 0
        if head[xing:xing + 4] in (b'Xing', b'Info') and xing + 12 <= len(head):
            flags, frames = struct.unpack_from('>II', head, xing + 4)
            count = frames if flags & 1 else 0
        vbri = pos + 36
        if head[vbri:vbri + 4] == b'VBRI' and vbri + 18 <= len(head):
            count = int.from_bytes(head[vbri + 14:vbri + 18], 'big')
        if count:
            seconds = round(count * frame['samples'] / frame['rate'])
            if 0 < seconds <= 604800:
                return dict(duration=seconds, duration_estimated=False, duration_source='mp3-frames')
        frames, cursor = [], pos + frame['size']
        while len(frames) < 64:
            current = _mp3_frame(head, cursor)
            if not current or current['rate'] != frame['rate']:
                break
            frames.append(current['bitrate'])
            cursor += current['size']
        if total and offset + pos < total <= 8 << 30 and len(frames) >= 7 and len(set(frames)) == 1:
            seconds = round((total - offset - pos) * 8 / frames[0])
            if 0 < seconds <= 604800:
                return dict(duration=seconds, duration_estimated=True, duration_source='mp3-estimate')
        break
    return {}


def duration_path(url):
    # A new cache version lets existing episodes recover from earlier failed probes.
    key = hashlib.sha256(('mp3-v2:' + url).encode()).hexdigest()
    return CATALOG / ('duration-' + key + '.json')


def media_prefix(url, start=0, limit=PROBE_BYTES):
    end = start + limit - 1
    request = urllib.request.Request(public_url(url), headers={
        'User-Agent': AGENT, 'Range': f'bytes={start}-{end}', 'Accept-Encoding': 'identity',
    })
    with urllib.request.build_opener(Redirects).open(request, timeout=3) as response:
        if response.headers.get('Content-Encoding') not in (None, 'identity'):
            return b'', None
        if response.status == 206:
            match = re.fullmatch(r'bytes (\d+)-(\d+)/(\d+|\*)', response.headers.get('Content-Range', ''))
            if not match or int(match[1]) != start or not start <= int(match[2]) <= end:
                return b'', None
            length = match[3]
        elif response.status == 200 and start == 0:
            length = response.headers.get('Content-Length', '')
        else:
            return b'', None
        return response.read(limit), int(length) if length.isdigit() and len(length) <= 12 else None


def probe_duration(url):
    path = duration_path(url)
    old = stored(path, {})
    if time.time() < old.get('expires', 0):
        return old.get('metadata', {})
    result = {}
    try:
        head, total = media_prefix(url)
        result = mp3_duration(head, total)
        start, _ = _id3_length(head)
        if not result and head.startswith(b'ID3') and len(head) < start <= 8 << 20 and (not total or start < total):
            sample, size = media_prefix(url, start)
            if total is None or total == size:
                result = mp3_duration(sample, size, start)
    except (OSError, ValueError):
        pass
    # Keep a successful result visible if a later HTTP request fails.
    metadata = result or old.get('metadata', {})
    save(path, dict(expires=time.time() + (7 * 86400 if result else 300), metadata=metadata))
    return metadata


def annotate_durations(result):
    rows = []
    for row in result['rows']:
        meta = dict(row.get('metadata', {}))
        if row['kind'] == 'track' and not meta.get('duration'):
            current = stored(duration_path(row['uri']), {})
            meta.update(current.get('metadata', {}))
            if not meta.get('duration') and time.time() >= current.get('expires', 0):
                meta['duration_pending'] = True
        rows.append({**row, 'metadata': meta})
    return {**result, 'rows': rows}


def fill_durations(result, emit):
    result = annotate_durations(result)
    missing = {row['uri']: row for row in result['rows'] if row['metadata'].get('duration_pending')}
    if not missing:
        return result
    emit(dict(result, pending=True))
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=4)
    pending = {pool.submit(probe_duration, url): row for url, row in missing.items()}
    try:
        for future in concurrent.futures.as_completed(pending, timeout=7):
            meta = pending[future]['metadata']
            meta.pop('duration_pending', None)
            try:
                estimate = future.result()
            except (OSError, ValueError):
                continue
            if estimate:
                meta.update(estimate)
                emit(dict(result, pending=True))
    except concurrent.futures.TimeoutError:
        pass
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    for row in result['rows']:
        row['metadata'].pop('duration_pending', None)
    paths = []
    for path in CATALOG.glob('duration-*.json'):
        try:
            paths.append((path.stat().st_mtime, path))
        except FileNotFoundError:
            continue
    for _, path in sorted(paths, reverse=True)[256:]:
        path.unlink(missing_ok=True)
    return result


VIDEO_TYPES = {'video/mp4', 'video/x-m4v', 'video/quicktime'}
PODCAST_NS = ('{https://podcastindex.org/namespace/1.0}', '{https://podcastindex.org/namespace/1.0/}',
              '{https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/1.0.md}')
MEDIA_NS = '{http://search.yahoo.com/mrss/}'


def media_type(value):
    return value.split(';', 1)[0].strip().lower()


def media_url(value):
    if not value or len(value) > 2048 or any(c.isspace() or ord(c) < 32 for c in value):
        return ''
    try:
        p = urllib.parse.urlsplit(value)
        if p.scheme in ('http', 'https') and p.hostname and not p.username and not p.password:
            if p.port not in (None, 80, 443):
                return ''
            try:
                address = ipaddress.ip_address(p.hostname)
            except ValueError:
                return value
            if address.is_global:
                return value
    except ValueError:
        pass
    return ''


def episode_media(item):
    audio, video, duration = '', '', 0
    for node in item.findall('enclosure'):
        kind = media_type(node.get('type', ''))
        url = media_url(node.get('url', ''))
        if url and kind.startswith('audio/') and not audio:
            audio = url
        if url and kind in VIDEO_TYPES and not video:
            video = url
    if not video:
        for namespace in PODCAST_NS:
            for alternate in item.findall(namespace + 'alternateEnclosure'):
                if media_type(alternate.get('type', '')) not in VIDEO_TYPES or alternate.get('rel', 'default') not in ('', 'default'):
                    continue
                for source in alternate.findall(namespace + 'source'):
                    url = media_url(source.get('uri', ''))
                    if url and media_type(source.get('contentType', '') or alternate.get('type', '')) in VIDEO_TYPES:
                        video = url
                        break
                if video:
                    break
            if video:
                break
    for node in (*item.findall(MEDIA_NS + 'content'),
                 *item.findall(MEDIA_NS + 'group/' + MEDIA_NS + 'content')):
        url = media_url(node.get('url', ''))
        kind = media_type(node.get('type', ''))
        if url and not video and kind in VIDEO_TYPES and node.get('expression', 'full') == 'full':
            video = url
        if url and url == (audio or video):
            duration = duration or duration_seconds(node.get('duration'))
    return audio, video, duration


def parse_feed(body, offset, query='', limit=PAGE_SIZE, *, italian_only=True, include_channel=False):
    if b'<!DOCTYPE' in body.upper() or b'<!ENTITY' in body.upper():
        raise ValueError('unsupported XML')
    root = ET.fromstring(body)
    channel = root.find('channel')
    if channel is None:
        raise ValueError('not an RSS podcast')
    language = (channel.findtext('language') or '').strip().lower().replace('_', '-')
    if italian_only and language != 'it' and not language.startswith('it-'):
        raise ValueError('not an Italian podcast')
    rows = []
    for item in channel.findall('item'):
        title = clean(item.findtext('title'))
        if not title or (query and query.casefold() not in title.casefold()):
            continue
        audio, video, listed_duration = episode_media(item)
        url = audio or video
        if not url:
            continue
        duration = duration_seconds(next((e.text for e in item if e.tag.rsplit('}', 1)[-1] == 'duration'), '')) or listed_duration
        date = publication_date(item.findtext('pubDate'))
        rows.append(dict(uri=url, name=title, detail='',
                         kind='track' if audio else 'video',
                         metadata=dict(published=date.date().isoformat() if date else '',
                                       released_at=release_time(date), duration=duration,
                                       video_uri=video)))
        if len(rows) >= offset + limit + 1:
            break
    result = dict(rows=rows[offset:offset + limit], more=len(rows) > offset + limit)
    if include_channel:
        result['channel'] = channel
        result['xml_lang'] = root.get('{http://www.w3.org/XML/1998/namespace}lang', '')
    return result


def fetch(request):
    offset = int(request.get('offset', 0))
    genre = int(request.get('genre', 0))
    text = clean(request.get('text', ''), 96)
    feed = str(request.get('feed', ''))
    if not 0 <= offset <= 10000 or not 0 <= genre < len(GENRES):
        raise ValueError('invalid query')
    if feed:
        if not re.fullmatch(r'\d{1,16}', feed):
            raise ValueError('invalid show')
        rows = api('lookup?' + urllib.parse.urlencode(dict(id=feed, country='IT'))).get('results', [])
        row = next((r for r in rows if str(r.get('collectionId')) == feed and r.get('feedUrl')), None)
        if row is None:
            raise ValueError('missing feed')
        url = row['feedUrl']
        # Store only the normalized, bounded episode list, never the audio.
        def load():
            body = read(url)
            # Parsing stays bounded by MAX_BODY; each page filters directly from the feed.
            return base64.b64encode(body).decode('ascii')
        body = base64.b64decode(cached('episodes-b64:' + url, 900, load))
        return parse_feed(body, offset, text)
    raw = candidates(text, GENRES[genre])[:200]
    seen, accepted = set(), []
    started = time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        for first in range(0, len(raw), 12):
            batch = raw[first:first + 12]
            for row, valid in zip(batch, pool.map(italian, batch)):
                item = show(row) if valid else None
                if item and item['uri'] not in seen:
                    seen.add(item['uri'])
                    accepted.append(item)
            if len(accepted) > offset + PAGE_SIZE:
                break
            if time.monotonic() - started > 12 and first + 12 < len(raw):
                raise TimeoutError('directory timeout')
    return dict(rows=accepted[offset:offset + PAGE_SIZE], more=len(accepted) > offset + PAGE_SIZE)


# The native screen reads verified local metadata first. Network work may add rows,
# but never blocks showing a cached page or waits for every RSS host to finish.
CATALOG = CACHE / 'catalog-v2'
MAX_SHOWS = 2000


def stored(path, default):
    try:
        if path.stat().st_size <= 8 << 20:
            return json.loads(path.read_text())
    except (OSError, ValueError):
        pass
    return default


def save(path, value):
    try:
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        fd, temporary = tempfile.mkstemp(dir=path.parent)
        with os.fdopen(fd, 'w') as f:
            json.dump(value, f, ensure_ascii=False)
        os.replace(temporary, path)
    except OSError:
        pass


def normalized(text):
    return ''.join(c for c in unicodedata.normalize('NFKD', text.casefold()) if not unicodedata.combining(c))


def validate(request):
    offset, genre = int(request.get('offset', 0)), int(request.get('genre', 0))
    text, feed = clean(request.get('text', ''), 96), str(request.get('feed', ''))
    if not 0 <= offset <= 10000 or not 0 <= genre < len(GENRES) or (feed and not valid_id(feed)):
        raise ValueError('invalid query')
    return offset, genre, text, feed


def direct_url(url):
    if len(url.encode()) > 2048 or any(c.isspace() or ord(c) < 32 or c in ('"', '\\') for c in url):
        raise ValueError('invalid feed URL')
    parts = urllib.parse.urlsplit(url)
    if parts.scheme not in ('https', 'http') or not parts.hostname or parts.username or parts.password or '@' in parts.netloc:
        raise ValueError('invalid feed URL')
    if parts.port not in (None, 80, 443):
        raise ValueError('invalid feed port')
    result = urllib.parse.urlunsplit((parts.scheme, parts.netloc.lower(), parts.path or '/', parts.query, ''))
    if len(result.encode()) > 2048:
        raise ValueError('invalid feed URL')
    return result


def valid_id(uid):
    if re.fullmatch(r'\d{1,16}', uid):
        return True
    if uid.startswith('rss:'):
        try:
            return direct_url(uid[4:]) == uid[4:]
        except ValueError:
            return False
    return False


def metadata_path(uid):
    key = hashlib.sha256(uid.encode()).hexdigest() if uid.startswith('rss:') else uid
    return CATALOG / ('metadata-' + key + '.json')


def direct_show(uid, meta):
    return dict(uri='podcast://' + uid, name=meta['name'], detail='', kind='podcast', metadata=meta)


def import_feed(url, video_only=False):
    try:
        url = direct_url(url.strip())
        uid = 'rss:' + url
        meta = ensure_metadata(uid, force=True)
        if video_only:
            episodes = stored(snapshot_path(0, '', uid), {}).get('rows', [])
            if not movie_links(episodes):
                return dict(rows=[], more=False, error='no-video')
            try:
                video_at = verified_movie(episodes)
            except OSError:
                video_at = None
            if video_at is None:
                return dict(rows=[], more=False, error='media-unavailable')
            meta['video_verified'] = time.time()
            meta['video_checked'] = meta['video_verified']
            meta['video_at'] = video_at
            save(metadata_path(uid), meta)
    except (ValueError, ET.ParseError):
        return dict(rows=[], more=False, error='invalid')
    except urllib.error.HTTPError as error:
        return dict(rows=[], more=False, error='denied' if error.code in (401, 403) else 'connection')
    except OSError:
        return dict(rows=[], more=False, error='connection')
    return dict(rows=[direct_show(uid, meta)], more=False)


def snapshot_path(genre, text, feed):
    key = json.dumps([genre, normalized(text), feed])
    return CATALOG / ('query-' + hashlib.sha256(key.encode()).hexdigest() + '.json')


def local_rows(genre, text, feed):
    exact = stored(snapshot_path(genre, text, feed), {})
    if feed:
        # Episode snapshots are shared across title filters, without fetching RSS again.
        rows = stored(snapshot_path(0, '', feed), {}).get('rows', [])
    else:
        index = stored(CATALOG / 'shows.json', {})
        rows = []
        # Prefer directory order for the current query; merge the verified local index.
        seen = set()
        for row in exact.get('rows', []) + list(index.values()):
            uid = str(row.get('collectionId', ''))
            if not uid or uid in seen or (GENRES[genre] and GENRES[genre] not in row.get('genreIds', [])):
                continue
            seen.add(uid)
            if show(row):
                rows.append(row)
        rows = [show(row) for row in rows]
    terms = normalized(text).split()
    return [r for r in rows if all(t in normalized(r.get('name', '') + ' ' + r.get('metadata', {}).get('publisher', '')) for t in terms)]


def page(rows, offset, pending=False, failed=False):
    return dict(rows=rows[offset:offset + PAGE_SIZE], more=len(rows) > offset + PAGE_SIZE,
                pending=pending, failed=failed)


def current_episodes(snapshot, now):
    return snapshot.get('schema') == EPISODE_SCHEMA and now - snapshot.get('updated', 0) < 900


def save_episodes(path, rows):
    save(path, dict(schema=EPISODE_SCHEMA, updated=time.time(), rows=rows))


def directory_entry(uid):
    if uid.startswith('rss:'):
        return dict(feedUrl=uid[4:])
    for name in ('shows.json', 'video-shows.json'):
        entry = stored(CATALOG / name, {}).get(uid)
        if entry and entry.get('feedUrl'):
            return entry
    response = api('lookup?' + urllib.parse.urlencode(dict(id=uid, country='IT')))
    return next((row for row in response.get('results', [])
                 if str(row.get('collectionId')) == uid and row.get('feedUrl')), {})


PODCAST_INDEX = 'https://api.podcastindex.org'
GPODDER = 'https://gpodder.net'
DIRECTORY_LIMIT = 200
OPML_LIMIT = 500
CATALOGUE_RETRY_SECONDS = 30
LANGUAGE_TTL = 86400


def directory_json(url, results_key=None):
    def load():
        data = json.loads(read(url))
        if results_key and isinstance(data, dict):
            data = data.get(results_key)
        if not isinstance(data, list) or (data and not any(isinstance(row, dict) for row in data)):
            raise ValueError('invalid catalogue response')
        return data
    return cached('directory-v1:' + url, 900, load)


def directory_row(url, name, publisher='', cover=''):
    try:
        if not isinstance(url, str) or not clean(name):
            return None
        url = direct_url(url)
    except ValueError:
        return None
    return dict(feedUrl=url, collectionName=clean(name), artistName=clean(publisher),
                artworkUrl100=media_url(cover) if isinstance(cover, str) else '')


def podcast_index_candidates(text):
    url = PODCAST_INDEX + '/search?' + urllib.parse.urlencode({'term': text})
    return [item for row in directory_json(url, 'results')[:DIRECTORY_LIMIT] if isinstance(row, dict)
            and (item := directory_row(row.get('feedUrl'), row.get('collectionName') or row.get('trackName'),
                                       row.get('artistName'), row.get('artworkUrl100')))]


def gpodder_search_url(base, text):
    return base.rstrip('/') + '/search.json?' + urllib.parse.urlencode({'q': text})


def gpodder_candidates(text, base=GPODDER):
    url = gpodder_search_url(base, text) if text else base.rstrip('/') + '/toplist/100.json'
    return [item for row in directory_json(url)[:DIRECTORY_LIMIT] if isinstance(row, dict)
            and (item := directory_row(row.get('url'), row.get('title'), row.get('author'), row.get('logo_url')))]


def parse_opml(body):
    # Feed and catalogue documents share the same external-entity restrictions.
    if b'<!DOCTYPE' in body.upper() or b'<!ENTITY' in body.upper() or b'\x00' in body:
        raise ValueError('unsupported OPML')
    root = ET.fromstring(body)
    if root.tag != 'opml' or root.find('body') is None:
        raise ValueError('invalid OPML')
    rows = {}
    for outline in root.find('body').iter('outline'):
        url = outline.get('xmlUrl')
        if url:
            item = directory_row(url, outline.get('title') or outline.get('text') or url)
            if item:
                rows.setdefault(item['feedUrl'], item)
            if len(rows) >= OPML_LIMIT:
                break
    return clean(root.findtext('head/title'), 128), list(rows.values())


def matches_title(row, text):
    words = normalized(text).split()
    label = normalized(clean(row.get('collectionName')) + ' ' + clean(row.get('artistName')))
    return all(word in label for word in words)


def opml_candidates(text, url):
    _, rows = cached('opml:' + url, 900, lambda: parse_opml(read(url)))
    return [row for row in rows if matches_title(row, text)]


def check_catalog(address, kind):
    try:
        url = direct_url(address.strip())
        if kind == 'opml':
            name, _ = parse_opml(read(url))
        elif kind == 'gpodder':
            parsed = urllib.parse.urlsplit(url)
            if parsed.query or parsed.hostname == urllib.parse.urlsplit(GPODDER).hostname:
                raise ValueError('invalid gPodder catalogue address')
            # A valid empty directory is allowed. Check both entry points.
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                search = pool.submit(gpodder_candidates, 'podcast', url)
                popular = pool.submit(gpodder_candidates, '', url)
                search.result()
                popular.result()
            name = ''
        else:
            raise ValueError('invalid catalogue format')
        return dict(rows=[], more=False, catalog=dict(
            url=url, name=name or clean(urllib.parse.urlsplit(url).hostname, 128), format=kind, enabled=True))
    except urllib.error.HTTPError as error:
        status = 'denied' if error.code in (401, 403) else 'invalid' if error.code == 404 else 'connection'
    except (ValueError, ET.ParseError):
        status = 'invalid'
    except OSError:
        status = 'connection'
    return dict(rows=[], more=False, error=status)


def custom_catalogues(preferences):
    return [catalog for catalog in preferences.get('custom', [])[:8]
            if catalog.get('enabled') and catalog.get('format') in ('opml', 'gpodder')]


def catalogue_jobs(preferences, text):
    jobs = []
    if preferences.get('podcast_index') and text:
        jobs.append((podcast_index_candidates, (text,)))
    if preferences.get('gpodder'):
        jobs.append((gpodder_candidates, (text,)))
    for catalog in custom_catalogues(preferences):
        provider = opml_candidates if catalog['format'] == 'opml' else gpodder_candidates
        jobs.append((provider, (text, catalog['url'])))
    return jobs


def catalogue_scope(preferences, video=False):
    keys = ['apple', 'podcast_index', 'gpodder', 'peertube'] if video else ['apple', 'podcast_index', 'gpodder', 'language']
    choices = [preferences.get(key) for key in keys]
    choices.extend((catalog['format'], catalog['url']) for catalog in custom_catalogues(preferences))
    return hashlib.sha256(json.dumps(choices).encode()).hexdigest()


def legacy_feed_language(url, *, fresh_only=True):
    # The pre-catalogue cache contains publisher language observations, independent
    # of which directory discovered a feed. An empty v2 value was inconclusive.
    for prefix in ('rss-language-v2:', 'language:'):
        path = cache_file(prefix + url)
        tag = stored(path, '')
        if isinstance(tag, str) and (tag := language_tag(tag)):
            try:
                if not fresh_only or time.time() - path.stat().st_mtime < LANGUAGE_TTL:
                    return tag
            except OSError:
                continue
    return ''


def known_apple_shows(index, language, genre, text):
    legacy = stored(snapshot_path(genre, text, ''), {}).get('rows', []) if language in ('it', 'all') else []
    seen = set()
    for row, from_legacy_chart in itertools.chain(((row, True) for row in legacy),
                                                  ((row, False) for row in index.values())):
        uid = str(row.get('collectionId', ''))
        if uid in seen or not row.get('feedUrl') or (GENRES[genre] and GENRES[genre] not in row.get('genreIds', [])):
            continue
        if not matches_title(row, text):
            continue
        if not from_legacy_chart and language != 'all':
            tag = row.get('verifiedLanguage') or legacy_feed_language(row['feedUrl'], fresh_only=False)
            if language_tag(tag).split('-')[0] != language:
                continue
        if item := show(row):
            seen.add(uid)
            yield item


def catalogue_show(row):
    if row.get('collectionId'):
        return show(row)
    uid = 'rss:' + row['feedUrl']
    meta = stored(metadata_path(uid), {})
    meta.setdefault('name', row['collectionName'])
    meta.setdefault('publisher', row.get('artistName', ''))
    return direct_show(uid, meta)


def check_catalogue_language(url):
    try:
        return legacy_feed_language(url) or read(url, True)
    except (OSError, ValueError, ET.ParseError):
        return None


def general_catalogue_path(scope):
    # Browsing or filtering elsewhere cannot evict the primary shelf.
    return CATALOG / f'general-{scope}.json'


def prune_catalogue_shelves(pattern):
    paths = []
    for path in CATALOG.glob(pattern):
        try:
            paths.append((path.stat().st_mtime, path))
        except FileNotFoundError:
            continue
    for _, path in sorted(paths, reverse=True)[16:]:
        path.unlink(missing_ok=True)


def stream_configured_catalogue(request, emit, offset, genre, text):
    preferences = request['preferences']
    language = preferences.get('language', 'it')
    country = 'US' if language == 'en' else 'IT'
    scope = f'catalogues-{catalogue_scope(preferences)}-{genre}'
    general = not genre and not text
    old_path = snapshot_path(scope, text, '')
    path = general_catalogue_path(scope) if general else old_path
    previous = stored(path, None)
    if previous is None:
        previous = stored(old_path, {})
    now = time.time()
    fresh = now < previous.get('next_lookup', 0)
    if fresh and previous.get('stable_archive'):
        cached_rows = previous.get('rows', [])
        emit(dict(page(cached_rows, offset, failed=previous.get('unavailable', False) and not cached_rows),
                  partial=previous.get('partial', False)))
        return
    index = stored(CATALOG / 'shows.json', {}) if preferences.get('apple') else {}
    rows = {}
    feeds = set()

    def append(item):
        uid = item['uri']
        address = uid.removeprefix('podcast://rss:') if uid.startswith('podcast://rss:') else (
            index.get(uid.removeprefix('podcast://itunes/'), {}).get('feedUrl', ''))
        if uid not in rows and (not address or address not in feeds) and len(rows) < OPML_LIMIT:
            rows[uid] = item
            if address:
                feeds.add(address)

    for item in previous.get('rows', []):
        append(item)
    if text and not previous.get('stable_archive'):
        default_path = snapshot_path(scope, '', '') if genre else general_catalogue_path(scope)
        known = stored(default_path, {}).get('rows', [])
        for item in filter_video_titles(known, text):
            append(item)
    if preferences.get('apple') and not previous.get('stable_archive'):
        for item in known_apple_shows(index, language, genre, text):
            append(item)
    if not previous.get('stable_archive'):
        save(path, {**previous, 'stable_archive': True, 'rows': list(rows.values())})

    def result(pending=False, partial=False, failed=False):
        return dict(page(list(rows.values()), offset, pending=pending, failed=failed and not rows), partial=partial)

    emit(result(pending=not fresh, partial=fresh and previous.get('partial', False),
                failed=fresh and previous.get('unavailable', False)))
    if fresh:
        return
    jobs = []
    if preferences.get('apple'):
        jobs.append((candidates, (text, GENRES[genre], country)))
    # Third-party search APIs do not share Apple's taxonomy.
    if not genre:
        jobs.extend(catalogue_jobs(preferences, text))
    if not jobs:
        emit(result())
        return

    observations = {url: (when, tag) for url, (when, tag) in previous.get('observations', {}).items()
                    if now - when < (90 if tag is None else LANGUAGE_TTL)}
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=12)
    try:
        futures = [pool.submit(provider, *args) for provider, args in jobs]
        _, waiting = concurrent.futures.wait(futures, timeout=7)
        groups = []
        for future in futures:
            if future not in waiting:
                try:
                    groups.append(future.result())
                except (OSError, ValueError, KeyError, ET.ParseError):
                    pass
        partial = len(groups) < len(jobs)

        # Interleave providers while retaining Apple's identifiers for duplicate feeds.
        indexed = {}
        queued = {}
        for group in groups:
            for row in group:
                try:
                    row['feedUrl'] = direct_url(row['feedUrl'])
                except (KeyError, ValueError, TypeError):
                    row['feedUrl'] = ''
                if row['feedUrl'] and row.get('collectionId') and show(row):
                    indexed.setdefault(row['feedUrl'], row)
        for group in itertools.zip_longest(*groups):
            for row in group:
                if row and (url := row.get('feedUrl')) and len(queued) < OPML_LIMIT:
                    queued.setdefault(url, indexed.get(url, row))

        index_dirty = False

        def add(row, tag):
            nonlocal index_dirty
            if tag is None or (language != 'all' and tag.split('-')[0] != language):
                return
            if not (item := catalogue_show(row)):
                return
            if row.get('collectionId'):
                uid = str(row['collectionId'])
                record = {key: row[key] for key in ('collectionId', 'collectionName', 'trackName',
                          'artistName', 'genreIds', 'feedUrl', 'artworkUrl100') if key in row}
                record['verifiedLanguage'] = tag
                if record != index.get(uid):
                    index[uid] = record
                    index_dirty = True
            append(item)

        def checkpoint(next_lookup=0, incomplete=False, unavailable=False):
            nonlocal index_dirty
            saved = dict(rows=list(rows.values()), stable_archive=True, partial=incomplete, unavailable=unavailable,
                         next_lookup=next_lookup, observations=dict(list(observations.items())[-OPML_LIMIT:]))
            save(path, saved)
            if index_dirty:
                save(CATALOG / 'shows.json', dict(list(index.items())[-MAX_SHOWS:]))
                index_dirty = False

        last = time.monotonic()
        count = len(rows)
        probes = {}
        for url, row in queued.items():
            if url in observations:
                add(row, observations[url][1])
            elif url not in feeds:
                probes[pool.submit(check_catalogue_language, url)] = row
        if len(rows) > count:
            checkpoint()
            emit(result(pending=True))
            count = len(rows)
        checked_since_save = 0
        try:
            for future in concurrent.futures.as_completed(probes, timeout=12):
                row = probes[future]
                tag = future.result()
                observations[row['feedUrl']] = (time.time(), tag)
                add(row, tag)
                checked_since_save += 1
                added_rows = len(rows) > count
                if (added_rows and (count == 0 or time.monotonic() - last >= .5)) or checked_since_save >= 32:
                    checkpoint()
                    if added_rows:
                        emit(result(pending=True))
                        count = len(rows)
                    checked_since_save = 0
                    last = time.monotonic()
        except concurrent.futures.TimeoutError:
            partial = True
        unavailable = not groups
        checkpoint(time.time() + (CATALOGUE_RETRY_SECONDS if partial else 900), partial, unavailable)
        if general:
            prune_catalogue_shelves('general-catalogues-*.json')
        prune_snapshots()
        emit(result(partial=partial, failed=unavailable))
    finally:
        pool.shutdown(wait=False, cancel_futures=True)


def stream_catalog(request, emit):
    offset, genre, text, feed = validate(request)
    if not feed and 'preferences' in request:
        stream_configured_catalogue(request, emit, offset, genre, text)
        return
    rows = local_rows(genre, text, feed)
    path = snapshot_path(0 if feed else genre, '' if feed else text, feed)
    previous = stored(path, {})
    now = time.time()
    fresh = current_episodes(previous, now) if feed else now - previous.get('updated', 0) < 3600
    emit(page(rows, offset, pending=not fresh))
    if fresh:
        return
    try:
        if feed:
            if feed.startswith('rss:'):
                ensure_metadata(feed, force=True)
                emit(page(local_rows(genre, text, feed), offset))
                return
            row = directory_entry(feed)
            if not row:
                raise ValueError('missing feed')
            body = read(row['feedUrl'])
            # Keep a bounded normalized episode list; playback still streams from its publisher.
            all_rows = parse_feed(body, 0, limit=1000, italian_only=False)['rows']
            save_episodes(path, all_rows)
            emit(page(local_rows(genre, text, feed), offset))
            return
        raw = candidates(text, GENRES[genre])[:200]
        index = stored(CATALOG / 'shows.json', {})
        accepted = []
        seen = set()
        pool = concurrent.futures.ThreadPoolExecutor(max_workers=6)
        # Cache hits are still delivered before these checks. Per-host delays cannot
        # hold faster publishers back; each verified batch is published immediately.
        futures = {pool.submit(italian, row): (rank, row) for rank, row in enumerate(raw)}
        last = time.monotonic()
        try:
            for future in concurrent.futures.as_completed(futures, timeout=12):
                rank, row = futures[future]
                if future.result() and show(row):
                    uid = str(row['collectionId'])
                    if uid not in seen:
                        seen.add(uid)
                        accepted.append((rank, row))
                        index[uid] = {k: row[k] for k in ('collectionId','collectionName','trackName','artistName','primaryGenreName','genreIds','feedUrl','artworkUrl100') if k in row}
                if time.monotonic() - last >= .25 or len(accepted) == 1:
                    save(CATALOG / 'shows.json', dict(list(index.items())[-MAX_SHOWS:]))
                    ordered = [row for _, row in sorted(accepted, key=lambda v: v[0])]
                    save(path, dict(updated=0, rows=ordered))
                    emit(page(local_rows(genre, text, feed), offset, pending=True))
                    last = time.monotonic()
        except concurrent.futures.TimeoutError:
            pass
        finally:
            for future in futures:
                future.cancel()
            pool.shutdown(wait=False, cancel_futures=True)
        save(CATALOG / 'shows.json', dict(list(index.items())[-MAX_SHOWS:]))
        save(path, dict(updated=time.time(), rows=[row for _, row in sorted(accepted, key=lambda v: v[0])]))
        prune_snapshots()
        emit(page(local_rows(genre, text, feed), offset))
    except (KeyError, ValueError, OSError, ET.ParseError):
        # Keep usable cache on failure; report unavailability only with no usable rows.
        emit(page(rows, offset, failed=not bool(rows)))


ARTWORK = CACHE / 'artwork'


def cached_cover(url):
    if not url:
        return ''
    key = hashlib.sha256(url.encode()).hexdigest()
    for suffix in ('.jpg', '.png'):
        path = ARTWORK / (key + suffix)
        if path.is_file():
            return str(path)
    body = read(url)
    if len(body) > 256 << 10:
        return ''
    suffix = '.png' if body.startswith(b'\x89PNG\r\n\x1a\n') else '.jpg' if body.startswith(b'\xff\xd8\xff') else ''
    if not suffix:
        return ''
    ARTWORK.mkdir(mode=0o700, parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(dir=ARTWORK)
    with os.fdopen(fd, 'wb') as f:
        f.write(body)
    path = ARTWORK / (key + suffix)
    os.replace(temporary, path)
    total = 0
    for i, image in enumerate(sorted(ARTWORK.glob('*.*'), key=lambda p: p.stat().st_mtime, reverse=True)):
        total += image.stat().st_size
        if i >= 256 or total > 16 << 20:
            image.unlink(missing_ok=True)
    return str(path)


def youtube_covers(urls):
    rows = []
    hosts = {'i.ytimg.com', 'yt3.ggpht.com', 'yt3.googleusercontent.com', 'lh3.googleusercontent.com'}
    for url in dict.fromkeys(urls[:8]):
        try:
            parts = urllib.parse.urlsplit(url)
            if parts.scheme != 'https' or parts.netloc not in hosts:
                continue
            cover = cached_cover(url)
            if cover:
                rows.append(dict(uri=url, name='', detail='', kind='', metadata=dict(cover=cover)))
        except (OSError, ValueError):
            continue
    return dict(rows=rows, more=False)


def ensure_metadata(uid, force=False):
    path = metadata_path(uid)
    old = stored(path, {})
    if not force and time.time() - old.get('updated', 0) < 3600:
        return old
    row = directory_entry(uid)
    if not row:
        return old
    meta = dict(old)
    meta['name'] = plain(row.get('collectionName') or row.get('trackName'),256)
    meta['publisher'] = plain(row.get('artistName') or old.get('publisher'), 256)
    cover_url = row.get('artworkUrl100', '')
    try:
        body = read(row['feedUrl'])
        episodes = parse_feed(body, 0, limit=1000, italian_only=False)['rows']
        root = ET.fromstring(body)
        channel = root.find('channel')
        if uid.startswith('rss:'):
            meta['name'] = plain(channel.findtext('title'), 256)
            if not meta['name']:
                raise ValueError('missing podcast title')
            cover = channel.find('{http://www.itunes.com/dtds/podcast-1.0.dtd}image')
            cover_url = (cover.get('href') if cover is not None else '') or channel.findtext('image/url') or ''
        meta['publisher'] = plain(channel.findtext('{http://www.itunes.com/dtds/podcast-1.0.dtd}author') or meta['publisher'], 256)
        meta['description'] = plain(channel.findtext('description') or channel.findtext('{http://www.itunes.com/dtds/podcast-1.0.dtd}summary'))
        dates = [date_iso(item.findtext('pubDate')) for item in channel.findall('item')]
        meta['published'] = max((v for v in dates if v), default='')
        save_episodes(snapshot_path(0, '', uid), episodes)
    except (OSError, ValueError, ET.ParseError):
        if uid.startswith('rss:'):
            raise
    try:
        cover = cached_cover(cover_url)
        if cover:
            meta['cover'] = cover
    except (OSError, ValueError):
        pass
    meta['updated'] = time.time()
    save(path, meta)
    return meta


def decorate(row, feed=''):
    result = dict(row)
    uri = row.get('uri', '')
    uid = feed or uri.removeprefix('podcast://').removeprefix('itunes/')
    stored_meta = stored(metadata_path(uid), {}) if valid_id(uid) else {}
    meta = dict(row.get('metadata', {}))
    # Migrate the previous RFC-date/raw-seconds episode cache without showing those
    # technical values or requiring a network trip.
    if row.get('kind') == 'track' and not meta.get('published'):
        parts = row.get('detail', '').split(' · ')
        meta['published'] = date_iso(parts[0]) if parts else ''
        if not meta.get('duration') and len(parts) > 1:
            meta['duration'] = duration_seconds(parts[1])
    for key in ('publisher', 'description', 'cover'):
        meta[key] = stored_meta.get(key) or meta.get(key, '')
    if row.get('kind') == 'podcast':
        meta['published'] = stored_meta.get('published') or meta.get('published', '')
    meta['latest'] = stored_meta.get('published', '')
    result['metadata'] = meta
    result['detail'] = ''
    return result


def favorite_show(uid,index):
    if uid.startswith('rss:'):
        meta = stored(metadata_path(uid), {})
        return direct_show(uid, meta) if meta.get('name') else None
    row=index.get(uid) or stored(CATALOG / 'video-shows.json', {}).get(uid)
    if not row:
        meta=stored(CATALOG / ('metadata-' + uid + '.json'), {})
        row=dict(collectionId=uid,collectionName=meta.get('name',''))
    return show(row)


# Both directories provide candidates. Only a publisher RSS enclosure plus
# a successful media check qualifies a show for the video catalogue.
SEPIA = 'https://search.joinpeertube.org/api/v1/search/'
VIDEO_SEARCH_TERMS = {'it': ('videopodcast', 'podcast video'), 'de': ('Videopodcast', 'Video Podcast'),
                      'fr': ('podcast vidéo', 'vidéopodcast'), 'es': ('videopodcast', 'podcast en vídeo'),
                      'pt': ('videocast', 'podcast em vídeo')}
VIDEO_STOREFRONTS = {'en': 'US', 'it': 'IT', 'de': 'DE', 'fr': 'FR', 'es': 'ES', 'pt': 'PT',
                     'ja': 'JP', 'ko': 'KR', 'zh': 'TW'}
VIDEO_RECENT_DAYS = 365
VIDEO_SCAN_SECONDS = 29
VIDEO_RETRY_SECONDS = 60
VIDEO_REFRESH_SECONDS = 900
VIDEO_PAGE_CANDIDATES = 50
VIDEO_CATALOGUE_LIMIT = 160
VIDEO_CHECK_CACHE_LIMIT = 1024
# Public publisher examples also pass the same language and media checks. The
# search providers still run independently for every language, including these.
VIDEO_STARTERS = {
    'it': ('https://video.linux.it/feeds/podcast/videos.xml?videoChannelId=161',
           'https://peertube.uno/feeds/podcast/videos.xml?videoChannelId=19169'),
    'en': ('https://nutritionfacts.org/videos/feed/podcast/',
           'https://beersmith.com/tv/category/podcast/feed/'),
    'de': ('https://www.ndr.de/podcast/videopodcast102.xml',),
}


def language_tag(value):
    tag = clean(value, 35).lower().replace('_', '-')
    return tag if re.fullmatch(r'[a-z]{2,3}(?:-[a-z0-9]{2,8})*', tag) else ''


def publisher_languages(channel, xml_lang):
    xml_language = '{http://www.w3.org/XML/1998/namespace}lang'
    tags = {channel.findtext('language'), channel.get(xml_language), xml_lang}
    for namespace in PODCAST_NS:
        tags.update(node.get('lang') or node.get(xml_language)
                    for node in channel.iter(namespace + 'alternateEnclosure')
                    if media_type(node.get('type', '')) in VIDEO_TYPES)
    tags.update(item.get(xml_language) for item in channel.findall('item')
                if item.get(xml_language) and episode_media(item)[1])
    return {language_tag(value).split('-')[0] for value in tags} - {'', 'und', 'zxx', 'mul'}


def movie_links(episodes):
    return list(dict.fromkeys(row['metadata']['video_uri'] for row in episodes if row['metadata'].get('video_uri')))


def verified_movie(episodes, cutoff=0):
    """Probe recent video episodes first and distinguish transport failures."""
    attempts = set()
    failures = 0
    now = time.time()
    for episode in sorted(episodes, key=lambda ep: -ep['metadata'].get('released_at', 0)):
        meta = episode['metadata']
        url = meta.get('video_uri')
        released = meta.get('released_at', 0)
        if not url or url in attempts or released < cutoff or released > now:
            continue
        attempts.add(url)
        try:
            prefix, _ = media_prefix(url, limit=4096)
        except OSError:
            failures += 1
        except ValueError:
            pass
        else:
            if prefix[4:8] in (b'ftyp', b'moov', b'mdat', b'wide', b'free') and prefix[8:12] != b'M4A ':
                return released
        if len(attempts) == 4:
            break
    if failures:
        raise OSError('video probe unavailable')
    return None


def peertube_candidates(text, language, start=0, cutoff=0, channels=False, tags=()):
    params = dict(start=start, count=50)
    if text:
        params['search'] = text
    if not channels:
        params.update({'languageOneOf[]': language, 'nsfw': 'false'})
        if tags:
            params['tagsOneOf[]'] = tags
        if cutoff:
            since = datetime.datetime.fromtimestamp(cutoff, datetime.timezone.utc)
            params.update(startDate=since.date().isoformat() + 'T00:00:00Z', sort='-publishedAt')
    url = SEPIA + ('video-channels' if channels else 'videos') + '?' + urllib.parse.urlencode(params, doseq=True)
    result = cached(url, VIDEO_REFRESH_SECONDS, lambda: json.loads(read(url)))
    if not isinstance(result, dict) or not isinstance(result.get('data'), list):
        raise ValueError('invalid search results')
    groups = {}
    for row in result['data']:
        if not isinstance(row, dict):
            continue
        if not channels:
            track_language = row.get('language')
            if not isinstance(track_language, dict) or track_language.get('id') != language or row.get('nsfw') or row.get('isLive'):
                continue
        channel = row if channels else row.get('channel') or {}
        if not isinstance(channel, dict) or not isinstance(channel.get('url'), str):
            continue
        try:
            origin = urllib.parse.urlsplit(channel['url'])
        except ValueError:
            continue
        name = channel.get('name') or ''
        if (origin.scheme != 'https' or not origin.hostname or origin.username
                or not isinstance(name, str) or not re.fullmatch(r'[A-Za-z0-9_.-]{1,100}', name)):
            continue
        endpoint = urllib.parse.urlunsplit(('https', origin.netloc, '/api/v1/video-channels/' + name, '', ''))
        groups.setdefault(endpoint, dict(channel=endpoint, languageHint='' if channels else language))
    return list(groups.values())


def video_shelf_item(row):
    uid = str(row.get('collectionId') or 'rss:' + row['feedUrl'])
    meta = stored(metadata_path(uid), {})
    if row.get('collectionId'):
        item = show(row)
    else:
        meta.setdefault('name', row.get('collectionName') or '')
        meta.setdefault('publisher', row.get('artistName') or '')
        item = direct_show(uid, meta) if meta['name'] else None
    if item and 'videoAt' in row:
        when = row['videoAt']
        date = datetime.datetime.fromtimestamp(when, datetime.timezone.utc).date().isoformat() if when else ''
        item['metadata'].update(published=date, latest=date)
    return item


def check_video_candidate(row, language, cutoff=0, *, manual=False):
    row = dict(row)
    if row.get('channel'):
        endpoint = row.pop('channel')
        channel = json.loads(read(endpoint))
        if not isinstance(channel, dict):
            raise ValueError('invalid video channel')
        channel_id = channel.get('id')
        if type(channel_id) is not int or channel_id < 1:
            raise ValueError('invalid video channel')
        row['feedUrl'] = urllib.parse.urljoin(endpoint, '/feeds/podcast/videos.xml?videoChannelId=' + str(channel_id))
        row['artistName'] = clean((channel.get('ownerAccount') or {}).get('displayName'))
        row['collectionName'] = clean(channel.get('displayName'))
    url = direct_url(row['feedUrl'])
    uid = str(row.get('collectionId') or 'rss:' + url)
    if not valid_id(uid):
        return None
    episodes = parse_feed(read(url), 0, limit=1000, italian_only=False, include_channel=True)
    channel = episodes['channel']
    declared = publisher_languages(channel, episodes['xml_lang'])
    if not manual and language not in (declared or {row.get('languageHint')}):
        return None
    video_at = verified_movie(episodes['rows'], cutoff)
    meta = stored(metadata_path(uid), {})
    if video_at is None:
        if manual:
            meta.pop('video_verified', None)
            meta['video_checked'] = time.time()
            save(metadata_path(uid), meta)
        return None
    name = plain(channel.findtext('title'), 256)
    row['feedUrl'] = url
    row['collectionName'] = clean(row.get('collectionName')) or name
    if not row['collectionName']:
        return None
    row['videoAt'] = video_at
    identity = next((clean(channel.findtext(ns + 'guid'), 50) for ns in PODCAST_NS
                     if channel.findtext(ns + 'guid')), '')
    if re.fullmatch(r'[0-9a-fA-F-]{36}', identity):
        row['guid'] = identity.lower()
    save_episodes(snapshot_path(0, '', uid), episodes['rows'])
    itunes = '{http://www.itunes.com/dtds/podcast-1.0.dtd}'
    image = channel.find(itunes + 'image')
    cover_url = (image.get('href') if image is not None else '') or channel.findtext('image/url') or row.get('artworkUrl100', '')
    meta.update(name=row['collectionName'], publisher=plain(channel.findtext(itunes + 'author')
                or row.get('artistName') or meta.get('publisher'), 256),
                description=plain(channel.findtext('description') or channel.findtext(itunes + 'summary')),
                published=max((ep['metadata'].get('published', '') for ep in episodes['rows']), default=''),
                cover_url=media_url(cover_url), video_at=video_at)
    if row.get('guid'):
        meta['video_guid'] = row['guid']
    if not row.get('collectionId'):
        meta['video_verified'] = time.time()
        meta['video_checked'] = meta['video_verified']
    save(metadata_path(uid), meta)
    return row


def video_shelf_path(shelf, text, configured):
    if configured and not text:
        return CATALOG / f'video-{shelf}.json'
    return snapshot_path(shelf, text, '')


def recent_cached_video_feeds(preferences, text, cutoff):
    # General discovery and episode browsing already parse publisher RSS.
    # Reuse their video enclosures as candidates for the normal media check.
    scope = f'catalogues-{catalogue_scope(preferences)}-0'
    shows = stored(general_catalogue_path(scope), {}).get('rows', [])
    index = stored(CATALOG / 'shows.json', {}) if preferences.get('apple') else {}
    for item in filter_video_titles(shows, text)[:32]:
        uid = item['uri'].removeprefix('podcast://').removeprefix('itunes/')
        if not valid_id(uid):
            continue
        if uid.startswith('rss:'):
            row = dict(feedUrl=uid[4:], collectionName=item['name'])
        else:
            row = index.get(uid)
        if not row:
            continue
        episodes = stored(snapshot_path(0, '', uid), {}).get('rows', [])
        if any(ep['metadata'].get('video_uri') and ep['metadata'].get('released_at', 0) >= cutoff
               for ep in episodes):
            yield row


def discover_video(request, emit):
    offset, _, text, _ = validate(request)
    tag = language_tag(request.get('language', 'en')) or 'en'
    language = tag.split('-')[0]
    key = normalized(text)
    preferences = request.get('preferences')
    unscoped = 'rss-video-v2-' + tag
    shelf = unscoped
    if preferences is not None:
        shelf += '-' + catalogue_scope(preferences, video=True)
    snapshot = video_shelf_path(shelf, key, preferences is not None)
    previous = stored(snapshot, None)
    if previous is None:
        previous = stored(snapshot_path(shelf, key, ''), {})
    index_path = CATALOG / 'video-shows.json'
    now = time.time()
    cutoff = 0 if key else int(now - VIDEO_RECENT_DAYS * 86400)
    cached_rows = previous.get('rows', [])
    # Older versions used Apple and Sepia together with no source scope.
    # Reuse their verified rows only when both remain enabled.
    migrate = preferences is None and not previous or (
        preferences is not None and not previous.get('sources_scoped')
        and preferences.get('apple') and preferences.get('peertube'))
    if migrate:
        for legacy_shelf in ('rss-video-' + tag, unscoped):
            if legacy_shelf != shelf:
                cached_rows = stored(snapshot_path(legacy_shelf, key, ''), {}).get('rows', []) + cached_rows
    if key:
        general = video_shelf_path(shelf, '', preferences is not None)
        known = stored(general, None)
        if known is None:
            known = stored(snapshot_path(shelf, '', ''), {})
        cached_rows = [row for row in known.get('rows', [])
                       if filter_video_titles([video_shelf_item(row)], key)] + cached_rows
    automatic = {row['feedUrl']: row for row in cached_rows if row.get('feedUrl')}
    if preferences is not None and not previous.get('sources_scoped') and automatic:
        save(snapshot, {**previous, 'sources_scoped': True, 'rows': list(automatic.values())[:VIDEO_CATALOGUE_LIMIT]})
    manual = {}
    pending_manual = []
    saved_ids = list(dict.fromkeys(request.get('ids', [])))
    for uid in saved_ids:
        meta = stored(metadata_path(uid), {})
        row = dict(feedUrl=uid[4:], collectionName=meta.get('name'), artistName=meta.get('publisher'))
        if 'video_at' in meta:
            row['videoAt'] = meta['video_at']
        if meta.get('video_guid'):
            row['guid'] = meta['video_guid']
        if meta.get('video_verified'):
            manual[uid] = row
        if now >= max(meta.get('video_checked', 0) + VIDEO_REFRESH_SECONDS, meta.get('video_retry', 0)):
            pending_manual.append((uid, row))

    def active_rows():
        return sorted((row for row in automatic.values() if row.get('videoAt', now) >= cutoff),
                      key=lambda row: (-row.get('videoAt', 0), normalized(row.get('collectionName') or ''), row['feedUrl']))

    last_page = None

    def current(pending=False, failed=False):
        nonlocal last_page
        rows = []
        seen = set()
        for row in list(manual.values()) + active_rows():
            identities = {row['feedUrl'], row.get('guid')} - {None}
            if seen & identities:
                continue
            if (item := video_shelf_item(row)):
                seen.update(identities)
                rows.append((row.get('videoAt', 0), item))
        rows.sort(key=lambda entry: -entry[0])
        items = filter_video_titles((item for _, item in rows), key)
        result = dict(page(items, offset, pending=pending, failed=failed and not pending and not items),
                      partial=failed and not pending and bool(items))
        if result != last_page:
            emit(result)
            last_page = result

    automatic_enabled = preferences is None or any(preferences.get(provider) for provider in
                                                    ('apple', 'podcast_index', 'gpodder', 'peertube')) or bool(custom_catalogues(preferences))
    lookup = automatic_enabled and now >= previous.get('next_lookup', 0)
    queue = previous.get('queue', [])
    resume = bool(queue) and now >= previous.get('resume_after', 0)
    current(pending=lookup or resume or bool(pending_manual), failed=previous.get('unavailable', False))
    if not (lookup or resume or pending_manual):
        return

    cutoff = max(0, cutoff)
    work = list(enumerate(queue)) if lookup or resume else []
    deferred = [] if lookup or resume else queue
    seen_candidates = set()
    completed = {identity: when for identity, when in previous.get('completed', {}).items()
                 if now - when < VIDEO_REFRESH_SECONDS}
    source_failures = 0
    probe_failures = 0
    pending = {}
    index = stored(index_path, {})
    last_checkpoint = time.monotonic()
    dirty = False
    directory_pool = concurrent.futures.ThreadPoolExecutor(max_workers=4)
    probe_pool = concurrent.futures.ThreadPoolExecutor(max_workers=8)
    deadline = time.monotonic() + VIDEO_SCAN_SECONDS
    def candidate_key(row):
        return json.dumps([row.get('feedUrl') or row.get('channel'), row.get('languageHint') or ''])

    def save_scan(next_lookup, resume_after, unavailable):
        remaining = [value for kind, value in pending.values() if kind == 'auto']
        remaining.extend(row for _, row in reversed(work))
        remaining.extend(deferred)
        save(snapshot, dict(rows=active_rows()[:VIDEO_CATALOGUE_LIMIT], sources_scoped=preferences is not None,
                           completed=dict(list(completed.items())[-VIDEO_CHECK_CACHE_LIMIT:]),
                           queue=remaining[:VIDEO_CATALOGUE_LIMIT * 2], resume_after=resume_after,
                           next_lookup=next_lookup, unavailable=unavailable))

    try:
        if lookup:
            region = next((part.upper() for part in tag.split('-')[1:] if len(part) == 2 and part.isalpha()), '')
            country = region or VIDEO_STOREFRONTS.get(language, 'US')
            terms = VIDEO_SEARCH_TERMS.get(language, ('video podcast', 'videopodcast'))
            if preferences is None or preferences.get('peertube'):
                if not text and preferences is not None:
                    tagged = directory_pool.submit(peertube_candidates, '', language, 0, cutoff,
                                                   tags=('podcast', 'videopodcast', 'video podcast'))
                    pending[tagged] = ('directory', None)
                for term in (text,) if text else tuple(dict.fromkeys(('podcast',) + terms)):
                    pending[directory_pool.submit(peertube_candidates, term, language, 0, cutoff)] = ('directory', None)
            if preferences is None or preferences.get('apple'):
                for term in (text,) if text else terms:
                    pending[directory_pool.submit(candidates, term, '', country)] = ('directory', None)
            if preferences is None or preferences.get('peertube'):
                for start in (0, 50):
                    pending[directory_pool.submit(peertube_candidates, text or 'podcast', language, start, 0, True)] = ('directory', None)
                if not text:
                    pending[directory_pool.submit(peertube_candidates, terms[0], language, 0, 0, True)] = ('directory', None)
                pending[directory_pool.submit(peertube_candidates, text or 'podcast', language, 50, cutoff)] = ('directory', None)
            if preferences is not None:
                for provider, args in catalogue_jobs(preferences, text or terms[0]):
                    # OPML is a collection of feeds. Video capability is checked downstream.
                    if not text and provider is opml_candidates:
                        args = ('', args[1])
                    pending[directory_pool.submit(provider, *args)] = ('directory', None)
            work.extend((i, row) for i, row in enumerate(active_rows()))
            if preferences is not None:
                work.extend((-2, row) for row in recent_cached_video_feeds(preferences, key, cutoff))
            if not text and preferences is None:
                work.extend((-1, {'feedUrl': url}) for url in VIDEO_STARTERS.get(language, ()))
        while pending or pending_manual or work:
            if time.monotonic() >= deadline:
                break
            probes = sum(kind != 'directory' for kind, _ in pending.values())
            while pending_manual and probes < 8:
                uid, row = pending_manual.pop()
                pending[probe_pool.submit(check_video_candidate, row, language, manual=True)] = ('manual', uid)
                probes += 1
            work.sort(key=lambda entry: entry[0], reverse=True)
            while work and probes < 8:
                _, row = work.pop()
                address = row.get('feedUrl') or row.get('channel')
                identity = candidate_key(row)
                if address and identity not in seen_candidates and identity not in completed:
                    seen_candidates.add(identity)
                    pending[probe_pool.submit(check_video_candidate, row, language, cutoff)] = ('auto', row)
                    probes += 1
            if not pending:
                break
            done, _ = concurrent.futures.wait(pending, timeout=max(0, deadline - time.monotonic()),
                                              return_when=concurrent.futures.FIRST_COMPLETED)
            if not done:
                break
            for future in done:
                kind, value = pending.pop(future)
                try:
                    result = future.result()
                except (OSError, ValueError, KeyError, ET.ParseError) as error:
                    if kind == 'directory':
                        source_failures += 1
                    elif kind == 'auto' and isinstance(error, OSError):
                        probe_failures += 1
                        if not value.get('retried'):
                            deferred.append(dict(value, retried=True))
                    elif kind == 'auto':
                        completed[candidate_key(value)] = time.time()
                    elif kind == 'manual':
                        probe_failures += 1
                        meta = stored(metadata_path(value), {})
                        meta['video_retry'] = now + VIDEO_RETRY_SECONDS
                        save(metadata_path(value), meta)
                    continue
                if kind == 'directory':
                    candidates_from_source = (row for row in result if isinstance(row, dict)
                                              and (row.get('channel') or row.get('feedUrl')))
                    for position, row in enumerate(candidates_from_source):
                        if position == VIDEO_PAGE_CANDIDATES:
                            break
                        # Explicitly language-tagged PeerTube videos have a stronger signal
                        # than a textual directory match or an unclassified channel.
                        priority = position - (VIDEO_PAGE_CANDIDATES if row.get('languageHint') else 0)
                        work.append((priority, {key: row[key] for key in ('channel', 'languageHint', 'feedUrl',
                                    'collectionId', 'collectionName', 'artistName', 'artworkUrl100') if key in row}))
                elif kind == 'manual':
                    if result:
                        manual[value] = result
                    else:
                        manual.pop(value, None)
                else:
                    completed[candidate_key(value)] = time.time()
                    if not result:
                        continue
                    uid = str(result.get('collectionId') or '')
                    if uid and index.get(uid) != result:
                        index[uid] = result
                        save(index_path, dict(list(index.items())[-VIDEO_CATALOGUE_LIMIT * 3:]))
                    match = automatic.get(result['feedUrl'], {})
                    if not match.get('collectionId') or uid:
                        automatic[result['feedUrl']] = result
                    elif 'videoAt' in match:
                        match['videoAt'] = max(match['videoAt'], result['videoAt'])
                    dirty = True
            if dirty and (not cached_rows or time.monotonic() - last_checkpoint >= .5):
                save_scan(previous.get('next_lookup', 0), now, True)
                cached_rows = list(automatic.values())
                last_checkpoint = time.monotonic()
                dirty = False
            current(pending=True)
    finally:
        directory_pool.shutdown(wait=False, cancel_futures=True)
        probe_pool.shutdown(wait=False, cancel_futures=True)
    undelivered_sources = any(kind == 'directory' for kind, _ in pending.values())
    unavailable = bool(source_failures or probe_failures or pending)
    retry_lookup = source_failures or undelivered_sources
    next_lookup = now + (VIDEO_RETRY_SECONDS if retry_lookup else VIDEO_REFRESH_SECONDS)
    save_scan(next_lookup if lookup else previous.get('next_lookup', 0),
              now + VIDEO_RETRY_SECONDS, unavailable)
    current(failed=unavailable)
    if preferences is not None and not key:
        prune_catalogue_shelves('video-rss-video-v2-*.json')
    prune_snapshots()


def filter_video_titles(items, key):
    words = re.findall(r'\w+', key)
    return [item for item in items if item and all(word in normalized(
        item['name'] + ' ' + item['metadata'].get('publisher', '')) for word in words)]


def video_page_covers(result):
    """Give the visible page a short artwork budget without reading RSS again."""
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=4)
    try:
        pending = {}
        for row in result['rows']:
            uid = row['uri'].removeprefix('podcast://').removeprefix('itunes/')
            path = metadata_path(uid)
            meta = stored(path, {})
            if meta.get('cover_url') and not Path(meta.get('cover', '') or '/').is_file():
                pending[pool.submit(cached_cover, meta['cover_url'])] = (row, path)
        done, _ = concurrent.futures.wait(pending, timeout=2)
        for future in done:
            row, path = pending[future]
            try:
                cover = future.result()
            except (OSError, ValueError):
                continue
            if cover:
                meta = stored(path, {})
                meta['cover'] = cover
                save(path, meta)
                row['metadata']['cover'] = cover
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    return result


def prune_snapshots():
    # Episode and discovery snapshots share an OS-profile cache.
    files = []
    for path in CATALOG.glob('query-*.json'):
        try:
            files.append((path.stat(), path))
        except FileNotFoundError:
            continue
    size = 0
    for position, (info, path) in enumerate(sorted(files, key=lambda row: row[0].st_mtime, reverse=True)):
        size += info.st_size
        if position >= 64 or size > 16 << 20:
            path.unlink(missing_ok=True)


def newest_episodes(rows, now, limit=RECENT_LIMIT):
    """Bound the amount of episode metadata held per source."""
    ordered = {}
    for row in rows:
        meta = row.get('metadata', {})
        when = meta.get('released_at') or release_time(publication_date(meta.get('published')))
        if type(when) is not int or not 0 < when <= now or not row.get('uri'):
            continue
        current = ordered.get(row['uri'])
        if current is None or when > current[0]:
            ordered[row['uri']] = (when, row)
    return [row for _, row in heapq.nlargest(limit, ordered.values(),
                                            key=lambda pair: (pair[0], pair[1]['uri']))]


def refresh_recent_feed(uid, indexed):
    url = uid[4:] if uid.startswith('rss:') else indexed.get('feedUrl')
    if not url:
        response = api('lookup?' + urllib.parse.urlencode(dict(id=uid, country='IT')))
        url = next((row['feedUrl'] for row in response.get('results', [])
                    if str(row.get('collectionId')) == uid and row.get('feedUrl')), '')
    if not url:
        raise ValueError('missing feed')
    return parse_feed(read(url), 0, limit=1000, italian_only=False)['rows']


def stream_recent(ids, emit, force=False, limit=RECENT_LIMIT):
    now = time.time()
    scope_key = json.dumps(sorted(ids)) if any(uid.startswith('rss:') for uid in ids) else ','.join(sorted(ids))
    scope = hashlib.sha256(scope_key.encode()).hexdigest()
    recent_path = CATALOG / 'recent-episodes.json'
    cached = stored(recent_path, {})
    valid_scopes = {scope, *(f'{scope}-{old}' for old in RECENT_CHOICES)}
    previous = cached.get('rows', []) if cached.get('scope') in valid_scopes else []
    per_feed = {}
    refresh = []
    for uid in ids:
        snapshot = stored(snapshot_path(0, '', uid), {})
        if 'rows' in snapshot:
            per_feed[uid] = newest_episodes(snapshot['rows'], now, max(RECENT_CHOICES))
        if force or not current_episodes(snapshot, now):
            refresh.append(uid)
    for row in previous:
        uid = row.get('metadata', {}).get('show_id')
        if uid in ids and uid not in per_feed:
            # A feed snapshot may have been evicted since the last combined view.
            per_feed[uid] = [saved for saved in previous if saved.get('metadata', {}).get('show_id') == uid]

    def combined():
        return newest_episodes((
            {**row, 'metadata': {**row.get('metadata', {}), 'show_id': uid, 'description': ''}}
            for uid, rows in per_feed.items() for row in rows
        ), now, max(RECENT_CHOICES))

    first = dict(rows=combined()[:limit], more=False)
    if not refresh:
        emit(dict(fill_durations(first, emit), pending=False))
        return
    emit(dict(annotate_durations(first), pending=True))

    index = stored(CATALOG / 'video-shows.json', {}) | stored(CATALOG / 'shows.json', {})
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=6)
    pending = {pool.submit(refresh_recent_feed, uid, index.get(uid, {})): uid for uid in refresh}
    failed = False
    try:
        for position, future in enumerate(concurrent.futures.as_completed(pending, timeout=15), 1):
            uid = pending.pop(future)
            try:
                episodes = future.result()
                per_feed[uid] = newest_episodes(episodes, now, max(RECENT_CHOICES))
                save_episodes(snapshot_path(0, '', uid), episodes)
                if position % 8 == 0:
                    prune_snapshots()
            except (OSError, ValueError, ET.ParseError):
                failed = True
    except concurrent.futures.TimeoutError:
        failed = True
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    rows = combined()
    save(recent_path, dict(scope=scope, rows=rows))
    prune_snapshots()
    emit(dict(fill_durations(dict(rows=rows[:limit], more=False), emit), pending=failed))
    if failed:
        emit(dict(rows=[], more=False, failed=True))


def stream(request, emit):
    offset, genre, text, feed = validate(request)
    ids = request.get('ids', [])
    recent = request.get('recent', False)
    video_shelf = request.get('video') is True and not feed
    limit = MAX_FAVORITES if recent else MAX_DIRECT_FEEDS if video_shelf else PAGE_SIZE
    if (not isinstance(ids, list) or len(ids) > limit or
            any(not isinstance(v, str) or not valid_id(v) or (video_shelf and not v.startswith('rss:')) for v in ids)):
        raise ValueError('invalid favorites')
    if recent:
        if offset or genre or feed or text:
            raise ValueError('invalid recent episode request')
        recent_limit = request.get('preferences', {}).get('recent_limit', RECENT_LIMIT)
        if recent_limit == 20:
            recent_limit = RECENT_LIMIT
        if recent_limit not in RECENT_CHOICES:
            raise ValueError('invalid recent episode limit')
        stream_recent(list(dict.fromkeys(ids)), emit, force=request.get('force') is True, limit=recent_limit)
        return
    if video_shelf:
        discover_video(request, lambda result: emit(result if result['pending'] else video_page_covers(result)))
        return
    latest = {}
    def forward(result):
        nonlocal latest
        latest = dict(result)
        latest['rows'] = [decorate(r, feed) for r in result['rows']]
        # The first local page never waits for covers or publisher metadata.
        emit(dict(annotate_durations(latest) if feed else latest, pending=not latest.get('failed')))
    if ids:
        index = stored(CATALOG / 'shows.json', {})
        forward(page([item for uid in ids if (item := favorite_show(uid,index))], 0))
    else:
        stream_catalog(request, forward)
    targets = [feed] if feed else (
        [row['uri'].removeprefix('podcast://').removeprefix('itunes/')
         for row in latest.get('rows', []) if row['kind'] == 'podcast'] if not ids else ids
    )
    if targets:
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            futures = {pool.submit(ensure_metadata, uid): uid for uid in targets}
            for future in concurrent.futures.as_completed(futures):
                try:
                    future.result()
                except (OSError, ValueError, ET.ParseError):
                    pass
                if ids:
                    # Favorites order/paging are owned by the native persistent shelf.
                    index = stored(CATALOG / 'shows.json', {})
                    rows = [item for uid in ids if (item := favorite_show(uid,index))]
                elif feed:
                    rows = local_rows(genre, text, feed)
                    latest.update(page(rows, offset))
                    rows = latest['rows']
                else:
                    rows = latest.get('rows', [])
                latest['rows'] = [decorate(r, feed) for r in rows]
                emit(dict(annotate_durations(latest) if feed else latest, pending=True))
    if feed:
        latest = fill_durations(latest, emit)
    emit(dict(latest, pending=False))


PEERTUBE_DOWNLOAD = re.compile(
    r'/download/videos/generate/([0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12})\.mp4'
)


def peertube_files(details):
    """Read the public progressive and HLS variants for the same episode."""
    if not isinstance(details, dict):
        return [], []
    playlists = details.get('streamingPlaylists')
    groups = [details, *(playlists[:4] if isinstance(playlists, list) else [])]
    video, audio = [], []
    for group in groups:
        entries = group.get('files') if isinstance(group, dict) else None
        if not isinstance(entries, list):
            continue
        for entry in entries[:24]:
            if not isinstance(entry, dict):
                continue
            url, playlist = entry.get('fileUrl'), entry.get('playlistUrl')
            resolution = entry.get('resolution')
            height = resolution.get('id') if isinstance(resolution, dict) else None
            if (not isinstance(url, str) or not media_url(url) or
                    type(height) is not int or not 0 <= height <= 2160):
                continue
            if playlist and (not isinstance(playlist, str) or not media_url(playlist)):
                continue
            if not urllib.parse.urlsplit(url).path.lower().endswith(('.mp4', '.m4v', '.m4a')):
                continue
            has_audio, has_video = entry.get('hasAudio'), entry.get('hasVideo')
            if height == 0 or has_video is False:
                if playlist and has_audio is not False:
                    audio.append((url, playlist))
            elif has_audio is not False or playlist:
                video.append((height, url, playlist, has_audio is False))
    video.sort(key=lambda item: (item[0] > 720, bool(item[2]), abs(item[0] - 720)))
    return video, audio


def resolve_file(url, require_range=False):
    limit = 4096 if require_range else 1
    request = urllib.request.Request(public_url(url), headers={
        'User-Agent': AGENT, 'Range': f'bytes=0-{limit - 1}', 'Accept-Encoding': 'identity',
    })
    with urllib.request.build_opener(Redirects).open(request, timeout=3) as response:
        if require_range:
            content_range = response.headers.get('Content-Range', '')
            if (response.status != 206 or not re.fullmatch(r'bytes 0-[0-9]+/[0-9]+', content_range)
                    or response.headers.get('Content-Encoding') not in (None, 'identity')
                    or response.read(limit)[4:8] not in (b'ftyp', b'moov', b'mdat', b'wide', b'free')):
                raise ValueError('direct file does not support MP4 byte ranges')
        return public_url(response.geturl())


def peer_track(body, playlist, file_url, track):
    """Translate a static single-file PeerTube playlist into local segment URLs."""
    lines = [line.strip() for line in body.decode('utf-8').splitlines() if line.strip()]
    if not lines or lines[0] != '#EXTM3U' or lines[-1] != '#EXT-X-ENDLIST':
        raise ValueError('expected a finite HLS playlist')
    output = ['#EXTM3U', '#EXT-X-VERSION:7', '#EXT-X-PLAYLIST-TYPE:VOD']
    ranges = {}

    def segment(value):
        size, start = map(int, value.split('@'))
        if not 0 < size <= 32 << 20 or not 0 <= start < 1 << 42:
            raise ValueError('invalid segment bounds')
        key = f'{track}-{len(ranges)}.mp4'
        ranges[key] = (file_url, start, start + size - 1)
        return key

    i = 1
    while i < len(lines) - 1:
        line = lines[i]
        if re.fullmatch(r'#EXT-X-(?:TARGETDURATION|MEDIA-SEQUENCE):[0-9]{1,8}', line):
            output.append(line)
        elif line.startswith('#EXT-X-MAP:'):
            match = re.fullmatch(r'#EXT-X-MAP:URI="([^"]+)",BYTERANGE="([0-9]{1,8}@[0-9]{1,13})"', line)
            if not match or urllib.parse.urljoin(playlist, match[1]) != file_url:
                raise ValueError('unexpected initialization file')
            output.append(f'#EXT-X-MAP:URI="{segment(match[2])}"')
        elif re.fullmatch(r'#EXTINF:[0-9]{1,4}(?:\.[0-9]{1,9})?,', line):
            if i + 2 >= len(lines) - 1:
                raise ValueError('incomplete segment')
            match = re.fullmatch(r'#EXT-X-BYTERANGE:([0-9]{1,8}@[0-9]{1,13})', lines[i + 1])
            if not match or urllib.parse.urljoin(playlist, lines[i + 2]) != file_url:
                raise ValueError('unexpected media segment')
            output.extend((line, segment(match[1])))
            i += 2
        elif not re.fullmatch(r'#EXT-X-(?:VERSION:[0-9]+|PLAYLIST-TYPE:VOD|INDEPENDENT-SEGMENTS)', line):
            raise ValueError('unsupported playlist directive')
        i += 1
    if not any(line.startswith('#EXT-X-MAP:') for line in output) or len(ranges) < 2 or len(ranges) > 16000:
        raise ValueError('missing or excessive segment index')
    output.append('#EXT-X-ENDLIST')
    return ('\n'.join(output) + '\n').encode(), ranges


def peer_relay(video, audio=None):
    def load(file_url, playlist, name):
        resolved = resolve_file(file_url, require_range=True)
        manifest, ranges = peer_track(read(playlist), playlist, file_url, name)
        return manifest, {key: (resolved, start, end) for key, (_, start, end) in ranges.items()}

    video_playlist, segments = load(*video, 'video')
    playlists = {'video.m3u8': video_playlist}
    master = '#EXTM3U\n#EXT-X-VERSION:7\n'
    variant = '#EXT-X-STREAM-INF:BANDWIDTH=4000000'
    if audio:
        audio_playlist, audio_segments = load(*audio, 'audio')
        playlists['audio.m3u8'] = audio_playlist
        segments.update(audio_segments)
        master += '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="podcast",NAME="Audio",DEFAULT=YES,AUTOSELECT=YES,URI="audio.m3u8"\n'
        variant += ',AUDIO="podcast"'
    playlists['index.m3u8'] = (master + variant + '\nvideo.m3u8\n').encode()
    prefix = '/' + secrets.token_hex(12) + '/'

    class SegmentHandler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            name = self.path.removeprefix(prefix) if self.path.startswith(prefix) else ''
            if name in playlists:
                content = playlists[name]
                self.write_header(len(content), 'application/vnd.apple.mpegurl')
                self.wfile.write(content)
                return
            if name not in segments:
                self.send_error(404)
                return
            url, start, end = segments[name]
            response = None
            try:
                request = urllib.request.Request(public_url(url), headers={
                    'User-Agent': AGENT, 'Range': f'bytes={start}-{end}', 'Accept-Encoding': 'identity',
                })
                response = urllib.request.build_opener(Redirects).open(request, timeout=5)
                content_range = response.headers.get('Content-Range', '')
                if (response.status != 206 or
                        not re.fullmatch(fr'bytes {start}-{end}/[0-9]+', content_range) or
                        response.headers.get('Content-Encoding') not in (None, 'identity')):
                    raise ValueError('upstream did not serve the segment')
            except (OSError, ValueError):
                if response:
                    response.close()
                self.send_error(502)
                return
            with response:
                remaining = end + 1 - start
                self.write_header(remaining, 'video/mp4')
                while remaining:
                    data = response.read(min(65536, remaining))
                    if not data:
                        break
                    self.wfile.write(data)
                    remaining -= len(data)

        def write_header(self, size, kind):
            self.send_response(200)
            self.send_header('Content-Length', str(size))
            self.send_header('Content-Type', kind)
            self.end_headers()

    class Relay(ThreadingHTTPServer):
        slots = threading.BoundedSemaphore(4)

        def get_request(self):
            conn, address = super().get_request()
            conn.settimeout(5)
            return conn, address

        def process_request(self, request, address):
            if not self.slots.acquire(blocking=False):
                self.shutdown_request(request)
                return
            super().process_request(request, address)

        def process_request_thread(self, request, address):
            try:
                super().process_request_thread(request, address)
            finally:
                self.slots.release()

        def handle_error(self, *_):
            pass  # A seek or a closed player cancels in-flight segment requests.

    server = Relay(('127.0.0.1', 0), SegmentHandler)
    return server, f'http://127.0.0.1:{server.server_port}{prefix}index.m3u8'


YOUTUBE_ID = re.compile(r'[A-Za-z0-9_-]{11}')
YOUTUBE_PUBLICATION = re.compile(r'\d{4}-\d{2}-\d{2}(?:T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2}))?')


def youtube_publication(page, video_id):
    start = re.search(r'\bytInitialPlayerResponse\s*=\s*(?={)', page)
    if not start:
        return ''
    try:
        player, _ = json.JSONDecoder().raw_decode(page, start.end())
        if player['videoDetails']['videoId'] != video_id:
            return ''
        published = player['microformat']['playerMicroformatRenderer']['publishDate']
        if not isinstance(published, str) or not YOUTUBE_PUBLICATION.fullmatch(published):
            return ''
        date = datetime.datetime.fromisoformat(published.replace('Z', '+00:00'))
        if date.tzinfo is None:
            date = date.replace(tzinfo=datetime.timezone.utc)
        if not 0 < date.timestamp() <= time.time():
            return ''
        return published
    except (KeyError, ValueError, TypeError, OverflowError):
        return ''


class YoutubeWatchRedirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urllib.parse.urlsplit(newurl)
        if target.scheme != 'https' or target.netloc != 'www.youtube.com' or target.path != '/watch':
            raise ValueError('YouTube watch page unavailable')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def fetch_youtube_publication(video_id):
    url = 'https://www.youtube.com/watch?v=' + video_id
    request = urllib.request.Request(url, headers={'User-Agent': AGENT, 'Accept': 'text/html'})
    with urllib.request.build_opener(YoutubeWatchRedirects).open(request, timeout=3) as response:
        page = response.read(MAX_BODY).decode('utf-8', errors='replace')
    return youtube_publication(page, video_id)


def youtube_dates(ids):
    path = CATALOG / 'youtube-publication.json'
    previous = stored(path, {})
    if not isinstance(previous, dict):
        previous = {}
    ids = list(dict.fromkeys(video_id for video_id in ids
                             if isinstance(video_id, str) and YOUTUBE_ID.fullmatch(video_id)))[:80]
    now = int(time.time())
    found = {}
    missing = []
    for video_id in ids:
        entry = previous.get(video_id)
        if (isinstance(entry, list) and len(entry) == 2 and type(entry[0]) is int
                and isinstance(entry[1], str) and now - entry[0] < (30 * 86400 if entry[1] else 1800)):
            found[video_id] = entry[1]
        else:
            missing.append(video_id)
    # Failed requests use any previously verified date and retry on the next refresh.
    failed = False
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=6)
    tasks = {pool.submit(fetch_youtube_publication, video_id): video_id for video_id in missing}
    try:
        for job in concurrent.futures.as_completed(tasks, timeout=10):
            video_id = tasks[job]
            try:
                date = job.result()
            except (OSError, ValueError):
                failed = True
                continue
            old = previous.pop(video_id, None)
            if not date and isinstance(old, list) and len(old) == 2 and isinstance(old[1], str):
                date = old[1]
            found[video_id] = date
            previous[video_id] = [now, date]
    except concurrent.futures.TimeoutError:
        failed = True
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    if missing:
        save(path, dict(list(previous.items())[-1024:]))
    for video_id in missing:
        old = previous.get(video_id)
        if video_id not in found and isinstance(old, list) and len(old) == 2 and isinstance(old[1], str):
            found[video_id] = old[1]
    rows = [dict(uri=video_id, name='', detail='', kind='date', metadata=dict(published=date))
            for video_id, date in found.items() if date]
    return dict(rows=rows, more=False, partial=failed)


def resolve_youtube_video(video_id, extractor, quickjs, progress):
    if not re.fullmatch(r'[A-Za-z0-9_-]{11}', video_id):
        return dict(error='youtube_video')
    try:
        with subprocess.Popen([
            sys.executable, extractor, '--ignore-config', '--no-plugin-dirs', '--no-playlist',
            '--no-warnings', '--socket-timeout', '4', '--retries', '0',
            '--js-runtimes', f'quickjs:{quickjs}',
            '--extractor-args', 'youtube:skip=hls,dash',
            '-f', 'b[ext=mp4][vcodec^=avc1][height<=480][protocol=https]',
            '-g', 'https://www.youtube.com/watch?v=' + video_id,
        ], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                encoding='utf-8', errors='replace') as process:
            try:
                progress('extracting')
                stdout, stderr = process.communicate(timeout=30)
            except (OSError, subprocess.TimeoutExpired):
                process.kill()
                raise
            if process.returncode != 0:
                # Translate diagnostics into stable codes. Extractor output can contain signed URLs.
                error = next((line for line in reversed(stderr.splitlines())
                              if line.startswith('ERROR:')), '')
                if 'Requested format is not available' in error or 'No video formats found' in error:
                    return dict(error='youtube_format')
                if re.search(r'\bHTTP Error [45][0-9]{2}\b', error):
                    return dict(error='youtube_http')
                if 'timed out' in error.lower():
                    return dict(error='youtube_timeout')
                return dict(error='youtube_video')
        urls = stdout.splitlines()
        if len(urls) != 1:
            return dict(error='youtube_format')
        url = urls[0]
        parts = urllib.parse.urlsplit(url)
        if (parts.scheme != 'https' or not parts.hostname or not parts.hostname.endswith('.googlevideo.com')
                or parts.path != '/videoplayback'):
            return dict(error='youtube_format')
        progress('checking')
        return dict(uri=resolve_file(url, require_range=True))
    except (subprocess.TimeoutExpired, TimeoutError):
        return dict(error='youtube_timeout')
    except urllib.error.HTTPError:
        return dict(error='youtube_http')
    except urllib.error.URLError as error:
        return dict(error='youtube_timeout' if isinstance(error.reason, TimeoutError) else 'youtube_network')
    except ValueError:
        return dict(error='youtube_format')
    except OSError:
        return dict(error='youtube_video')


def resolve_media(url):
    url = public_url(url)
    parsed = urllib.parse.urlsplit(url)
    generated = PEERTUBE_DOWNLOAD.fullmatch(parsed.path)
    if not generated:
        return dict(uri=resolve_file(url)), None
    api_url = urllib.parse.urlunsplit((parsed.scheme, parsed.netloc,
                                      '/api/v1/videos/' + generated[1], '', ''))
    video, audio = peertube_files(json.loads(read(api_url)))
    unavailable = False
    for _, video_url, playlist, needs_audio in video[:3]:
        if needs_audio and not audio:
            continue
        try:
            if playlist:
                server, uri = peer_relay((video_url, playlist), audio[0] if needs_audio else None)
                return dict(uri=uri, hls=True), server
            return dict(uri=resolve_file(video_url, require_range=True)), None
        except OSError:
            unavailable = True
        except ValueError:
            continue
    return dict(error='url' if unavailable else 'media_format'), None


if __name__ == '__main__':
    try:
        socket.setdefaulttimeout(3)
        request = json.loads(sys.argv[1])
        if '--resolve-youtube-video' in sys.argv[2:]:
            def report_progress(phase):
                print(json.dumps(dict(progress=phase)), flush=True)

            print(json.dumps(resolve_youtube_video(request.get('video_id', ''),
                                                  request['extractor'], request['quickjs'],
                                                  report_progress)), flush=True)
        elif '--resolve-media' in sys.argv[2:]:
            media, relay = resolve_media(request.get('uri', ''))
            print(json.dumps(media), flush=True)
            if relay:
                with relay:
                    relay.serve_forever()
        elif '--youtube-dates' in sys.argv[2:]:
            print(json.dumps(youtube_dates(request.get('ids', []))), flush=True)
        elif '--youtube-covers' in sys.argv[2:]:
            print(json.dumps(youtube_covers(request.get('urls', [])), ensure_ascii=False))
        elif '--check-catalog' in sys.argv[2:]:
            print(json.dumps(check_catalog(request.get('url', ''), request.get('format')), ensure_ascii=False))
        elif '--import-feed' in sys.argv[2:]:
            print(json.dumps(import_feed(request.get('uri', ''), request.get('video_only') is True), ensure_ascii=False))
        elif '--stream' in sys.argv[2:]:
            stream(request, lambda result: print(json.dumps(result, ensure_ascii=False), flush=True))
        else:
            print(json.dumps(fetch(request), ensure_ascii=False))
    except (KeyError, ValueError, OSError, ET.ParseError):
        print('Podcast directory unavailable', file=sys.stderr)
        sys.exit(1)
