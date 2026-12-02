# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Bounded standard-API calendar reads; stdin credentials never enter argv or logs."""
import concurrent.futures
import datetime as dt
import json
import re
import sys
import urllib.parse
import urllib.request
from zoneinfo import ZoneInfo

LIMIT = 2 * 1024 * 1024


def normalize(event, timezone):
    event = {key: event[key] for key in ("summary", "start", "end", "uid", "recurrence_id", "rrule") if key in event}

    def value(raw):
        if isinstance(raw, dict):
            raw = raw.get('dateTime') or raw.get('date')
        if not isinstance(raw, str) or len(raw) > 100:
            raise ValueError('invalid_date')
        date_only = bool(re.fullmatch(r'\d{4}-\d{2}-\d{2}', raw))
        moment = dt.datetime.combine(dt.date.fromisoformat(raw), dt.time(), timezone) if date_only else dt.datetime.fromisoformat(raw)
        if moment.tzinfo is None:
            moment = moment.replace(tzinfo=timezone)
        return raw, moment, date_only

    raw, start, all_day = value(event.get('start'))
    _, end, _ = value(event['end']) if event.get('end') else (raw, start + dt.timedelta(days=1) if all_day else start, all_day)
    if end < start:
        raise ValueError('invalid_interval')
    due = start.replace(hour=9) if all_day else start
    event['_identity_start'] = raw
    event['all_day'] = all_day
    event['start_day'] = start.date().isoformat() if all_day else ''
    event['last_day'] = (end - dt.timedelta(microseconds=1)).date().isoformat() if all_day and end > start else start.date().isoformat() if all_day else ''
    event['starts_at'] = start.astimezone(dt.timezone.utc).isoformat()
    event['end'] = end.astimezone(dt.timezone.utc).isoformat()
    event['start'] = due.astimezone(dt.timezone.utc).isoformat()
    return event


class SameOriginRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, fp, code, message, headers, newurl):
        old, new = urllib.parse.urlsplit(request.full_url), urllib.parse.urlsplit(newurl)
        if (old.scheme, old.netloc) != (new.scheme, new.netloc):
            raise ValueError('cross_origin_redirect')
        return super().redirect_request(request, fp, code, message, headers, newurl)


def fetch(request):
    url = urllib.parse.urlsplit(request['url'])
    scheme = {'ws': 'http', 'wss': 'https'}.get(url.scheme, url.scheme)
    if scheme not in ('http', 'https') or not url.hostname or url.username or url.password:
        raise ValueError('invalid_url')
    base = urllib.parse.urlunsplit((scheme, url.netloc, url.path.rstrip('/').removesuffix('/api/websocket'), '', ''))
    zone = ZoneInfo(request['timezone'])
    ids = request['ids']
    if not isinstance(ids, list) or len(ids) > 32 or any(not isinstance(i, str) or not re.fullmatch(r'calendar\.[a-z0-9_]+', i) for i in ids):
        raise ValueError('invalid_calendars')
    query = urllib.parse.urlencode({'start': request['start'], 'end': request['end']})

    def read(entity):
        opener = urllib.request.build_opener(SameOriginRedirect())
        req = urllib.request.Request(base + '/api/calendars/' + urllib.parse.quote(entity, safe='') + '?' + query,
                                     headers={'Authorization': 'Bearer ' + request['token'], 'Accept': 'application/json'})
        with opener.open(req, timeout=8) as response:
            data = response.read(LIMIT + 1)
        if len(data) > LIMIT:
            raise ValueError('too_large')
        events = json.loads(data)
        if not isinstance(events, list) or len(events) > 1000:
            raise ValueError('invalid_events')
        return entity, {'events': [normalize(e, zone) for e in events if e.get('status') != 'cancelled']}

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        result = dict(pool.map(read, ids))
    if sum(len(v['events']) for v in result.values()) > 1000:
        raise ValueError('too_many_events')
    return {'response': result}


if __name__ == '__main__':
    try:
        request = json.loads(sys.stdin.buffer.read(128 * 1024 + 1))
        print(json.dumps(fetch(request), ensure_ascii=True))
    except Exception:
        # Fixed error only: HTTP errors may contain authenticated URLs or provider data.
        sys.exit(1)
