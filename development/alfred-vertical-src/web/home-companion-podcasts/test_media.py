# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Synthetic media fixtures: no episode audio or private URLs are stored here."""
import copy
import datetime
import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest
import urllib.error
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('media_query', Path(__file__).with_name('query.py'))
query = importlib.util.module_from_spec(spec)
spec.loader.exec_module(query)


def frame():
    # MPEG1 Layer3, 128 kbit/s, 44.1 kHz, stereo, no CRC.
    return b'\xff\xfb\x90\x00' + bytes(413)


class DurationTests(unittest.TestCase):
    def test_cbr_estimate_requires_multiple_frames_and_file_size(self):
        self.assertEqual(query.mp3_duration(frame() * 7, 160000), {})
        self.assertEqual(query.mp3_duration(frame() * 9), {})
        value = query.mp3_duration(frame() * 9, 160000)
        self.assertEqual(value['duration'], 10)
        self.assertTrue(value['duration_estimated'])
        self.assertEqual(query.mp3_duration(bytes(500)), {})
        self.assertEqual(query.mp3_duration(b'ID3'), {})

    def test_xing_frame_count_is_exact(self):
        head = bytearray(frame() * 2)
        head[36:48] = b'Xing' + struct.pack('>II', 1, 10000)
        value = query.mp3_duration(head)
        self.assertEqual(value['duration'], 261)
        self.assertFalse(value['duration_estimated'])

    def test_vbri_frame_count_is_exact(self):
        head = bytearray(frame() * 2)
        head[36:40] = b'VBRI'
        head[50:54] = struct.pack('>I', 10000)
        self.assertEqual(query.mp3_duration(head)['duration_source'], 'mp3-frames')

    def test_id3_tlen_is_exact_and_strips_padding(self):
        payload = b'\x00120000\x00'
        tag = b'TLEN' + len(payload).to_bytes(4, 'big') + b'\x00\x00' + payload
        head = b'ID3\x03\x00\x00' + bytes([0, 0, 0, len(tag)]) + tag + frame()
        value = query.mp3_duration(head)
        self.assertEqual(value['duration'], 120)
        self.assertFalse(value['duration_estimated'])

    def test_range_probe_is_capped_and_cached_including_negative_results(self):
        class Response:
            status = 206
            headers = {'Content-Range': 'bytes 0-131071/160000', 'Content-Length': '131072'}
            def __enter__(self): return self
            def __exit__(self, *args): pass
            def read(self, count):
                self.count = count
                return frame() * 9
        response = Response()
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), patch.object(query, 'public_url', side_effect=lambda uri: uri), patch.object(query.urllib.request, 'build_opener') as opener:
            opener.return_value.open.return_value = response
            uri = 'https://audio.example/episode.mp3'
            self.assertEqual(query.probe_duration(uri)['duration'], 10)
            self.assertEqual(response.count, 128 << 10)
            self.assertEqual(query.probe_duration(uri)['duration'], 10)
            self.assertEqual(opener.return_value.open.call_count, 1)
            response.read = lambda count: b'not an mp3'
            self.assertEqual(query.probe_duration(uri + '?other'), {})
            self.assertEqual(query.probe_duration(uri + '?other'), {})
            self.assertEqual(opener.return_value.open.call_count, 2)

    def test_large_id3_tag_retries_at_the_first_audio_byte(self):
        size = 150000
        tag = b'ID3\x04\x00\x00' + bytes((size >> shift) & 127 for shift in (21, 14, 7, 0))
        prefix = tag.ljust(query.PROBE_BYTES, b'\x00')
        total = 2300010
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), patch.object(query, 'media_prefix', side_effect=[(prefix, total), (frame() * 9, total)]) as read:
            self.assertEqual(query.probe_duration('https://radio.example/large-id3.mp3')['duration'], 134)
            self.assertEqual(read.call_args.args[1], size + 10)

    def test_latest_and_show_share_persistent_duration_and_recover_old_negative_cache(self):
        url = 'https://river.example/undated-duration.mp3'
        episode = dict(kind='track', uri=url, name='A release', detail='', metadata={'published': '2024-06-03'})
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)):
            query.save_episodes(query.snapshot_path(0, '', '71208'), [episode])
            query.save(query.CATALOG / ('duration-' + query.hashlib.sha256(url.encode()).hexdigest() + '.json'),
                       dict(expires=query.time.time() + 1000, metadata={}))
            latest = []
            with patch.object(query, 'media_prefix', return_value=(frame() * 9, 8000000)) as network:
                query.stream({'recent': True, 'ids': ['71208']}, lambda r: latest.append(copy.deepcopy(r)))
                self.assertEqual(network.call_count, 1)
            self.assertTrue(latest[0]['rows'][0]['metadata']['duration_pending'])
            self.assertEqual(latest[-1]['rows'][0]['metadata']['duration'], 500)
            self.assertTrue(latest[-1]['rows'][0]['metadata']['duration_estimated'])
            self.assertNotIn('duration_pending', latest[-1]['rows'][0]['metadata'])
            show = []
            with patch.object(query, 'ensure_metadata'), patch.object(query, 'media_prefix', side_effect=AssertionError('must use persistent cache')):
                query.stream({'feed': '71208'}, show.append)
            self.assertEqual(show[-1]['rows'][0]['metadata']['duration'], 500)

    def test_feed_duration_wins_over_background_probe(self):
        result = {'rows': [{'kind': 'track', 'uri': 'https://audio.example/a', 'metadata': {'duration': 123}}]}
        with patch.object(query, 'probe_duration', side_effect=AssertionError('unnecessary probe')):
            query.fill_durations(result, lambda result: None)
        self.assertEqual(result['rows'][0]['metadata']['duration'], 123)


class VideoFeedTests(unittest.TestCase):
    def feed(self, enclosures):
        date = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=5)).isoformat()
        return ('<rss><channel><language>it</language><item><title>Unrelated show</title>'
                f'<pubDate>{date}</pubDate>' + enclosures + '</item></channel></rss>').encode()

    def test_direct_video_is_an_episode_and_audio_alternative_is_preserved(self):
        video = '<enclosure url="https://video.example/episode.mp4" type="video/mp4"/>'
        audio = '<enclosure url="https://audio.example/episode.mp3" type="audio/mpeg"/>'
        row = query.parse_feed(self.feed(video), 0)['rows'][0]
        self.assertEqual(row['kind'], 'video')
        self.assertEqual(row['metadata']['video_uri'], row['uri'])
        row = query.parse_feed(self.feed(video + audio), 0)['rows'][0]
        self.assertEqual(row['kind'], 'track')
        self.assertEqual(row['uri'], 'https://audio.example/episode.mp3')
        self.assertEqual(row['metadata']['video_uri'], 'https://video.example/episode.mp4')

    def test_standard_alternate_enclosure_preserves_audio_and_rejects_other_transports(self):
        audio = '<enclosure url="https://audio.example/e.mp3" type="audio/mpeg"/>'
        video = """<podcast:alternateEnclosure xmlns:podcast="https://podcastindex.org/namespace/1.0" type="video/mp4">
          <podcast:source uri="https://video.example/e.torrent" contentType="application/x-bittorrent"/>
          <podcast:source uri="http://127.0.0.1/private.mp4"/>
          <podcast:source uri="https://video.example/e.mp4"/>
        </podcast:alternateEnclosure>"""
        row = query.parse_feed(self.feed(audio + video), 0)['rows'][0]
        self.assertEqual(row['uri'], 'https://audio.example/e.mp3')
        self.assertEqual(row['metadata']['video_uri'], 'https://video.example/e.mp4')
        self.assertEqual(query.parse_feed(self.feed(audio + video.replace('type="video/mp4"', 'type="application/x-mpegURL"')), 0)['rows'][0]['metadata']['video_uri'], '')

    def test_media_rss_reads_video_and_its_listed_duration(self):
        nodes = """<media:group xmlns:media="http://search.yahoo.com/mrss/">
          <media:content type="video/mp4" expression="sample" url="https://video.example/trailer.mp4"/>
          <media:content type="video/mp4" duration="241" url="https://video.example/show.mp4"/>
        </media:group>"""
        row = query.parse_feed(self.feed(nodes), 0)['rows'][0]
        self.assertEqual(row['metadata']['duration'], 241)
        self.assertEqual(row['uri'], 'https://video.example/show.mp4')

    def test_video_discovery_requires_a_public_movie_and_keeps_the_offline_page(self):
        rows = [
            dict(collectionId=83920, collectionName='Paper Kites', feedUrl='https://kites.example/feed'),
            dict(collectionId=62953, collectionName='River Cinema', feedUrl='https://river.example/feed'),
        ]
        def rss(url):
            return self.feed(f'<enclosure type="video/mp4" url="{url}/film.mp4"/>')
        def sample(url, limit):
            self.assertEqual(limit, 4096)
            return (b'\x00\x00\x00\x14ftypisom' if 'river' in url else b'<html>unavailable</html>'), None
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)):
            first = []
            with patch.object(query, 'VIDEO_STARTERS', {}), patch.object(query, 'candidates', return_value=rows), patch.object(query, 'peertube_candidates', return_value=[]), patch.object(query, 'read', side_effect=rss), patch.object(query, 'media_prefix', side_effect=sample):
                query.discover_video({'video': True, 'language': 'it'}, first.append)
            self.assertEqual([row['name'] for row in first[-1]['rows']], ['River Cinema'])
            repeated = []
            with patch.object(query, 'read', side_effect=AssertionError('must use cached directory')):
                query.discover_video({'video': True, 'language': 'it'}, repeated.append)
            self.assertEqual(repeated[-1]['rows'], first[-1]['rows'])
            self.assertEqual(query.directory_entry('62953')['feedUrl'], rows[1]['feedUrl'])

    def test_peertube_uses_publisher_channel_and_supports_unrelated_languages(self):
        it_url = 'https://coast.example/feeds/podcast/videos.xml?videoChannelId=773'
        en_url = 'https://marsh.example/shorts/rss'
        en = dict(collectionId=56982, collectionName='Tern Dispatch', feedUrl=en_url)
        endpoint = 'https://coast.example/api/v1/video-channels/rocks'
        video = '<enclosure type="video/mp4" url="https://coast.example/field.mp4"/>'
        tagged_video = (video + '<podcast:alternateEnclosure type="video/mp4" lang="it"/>')
        replies = {
            endpoint: b'{"id":773}',
            it_url: self.feed(tagged_video).replace(b'<rss>', b'<rss xmlns:podcast="https://github.com/Podcastindex-org/podcast-namespace/blob/main/docs/1.0.md">')
                .replace(b'<language>it</language>', b'<title>Scogliere</title>'),
            en_url: self.feed(video).replace(b'>it<', b'>en-GB<'),
        }
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)):
            with patch.object(query, 'VIDEO_STARTERS', {}), patch.object(query, 'candidates', return_value=[en]) as provider, \
                    patch.object(query, 'peertube_candidates', return_value=[dict(channel=endpoint)]), \
                    patch.object(query, 'read', side_effect=replies.__getitem__), \
                    patch.object(query, 'media_prefix', return_value=(b'1234ftypisom', 200000)):
                for locale, expected in (('it', 'Scogliere'), ('en-GB', 'Tern Dispatch')):
                    pages = []
                    query.discover_video({'video': True, 'language': locale}, pages.append)
                    self.assertEqual([row['name'] for row in pages[-1]['rows']], [expected])
                self.assertEqual({call.args[2] for call in provider.call_args_list}, {'IT', 'GB'})

    def test_video_discovery_keeps_recent_movies_beyond_first_twelve_and_ranks_by_video_date(self):
        now = datetime.datetime.now(datetime.timezone.utc)
        feeds = {}
        rows = []
        for number in range(18):
            url = f'https://dispatch-{number}.example/feed'
            rows.append(dict(collectionId=4200 + number, collectionName=f'Dispatch {number}', feedUrl=url))
            days = 400 if number == 16 else 20 if number == 15 else 12
            date = (now - datetime.timedelta(days=days)).isoformat()
            content = f'<enclosure type="audio/mpeg" url="{url}/audio.mp3"/>'
            if number >= 15:
                content += (f'</item><item><title>Actual footage</title><pubDate>{date}</pubDate>'
                            f'<enclosure type="video/mp4" url="{url}/movie.mp4"/>')
            feeds[url] = self.feed(content)
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), \
                patch.object(query, 'VIDEO_STARTERS', {}), patch.object(query, 'candidates', return_value=rows), \
                patch.object(query, 'peertube_candidates', return_value=[]), patch.object(query, 'read', side_effect=feeds.__getitem__), \
                patch.object(query, 'media_prefix', return_value=(b'1234ftypisom', 200000)):
            pages = []
            query.discover_video({'video': True, 'language': 'it'}, pages.append)
            self.assertEqual([row['name'] for row in pages[-1]['rows']], ['Dispatch 17', 'Dispatch 15'])
            archived = []
            query.discover_video({'video': True, 'language': 'it', 'text': 'Dispatch 16'}, archived.append)
            self.assertEqual([row['name'] for row in archived[-1]['rows']], ['Dispatch 16'])

    def test_video_scan_resumes_saved_queue_and_keeps_rows_through_outages(self):
        rows = [dict(collectionId=8537, collectionName='Copper Film', feedUrl='https://copper.example/shows.rss'),
                dict(collectionId=9353, collectionName='Bramble TV', feedUrl='https://bramble.example/shows.rss')]
        request = {'video': True, 'language': 'it'}
        now = query.time.time()
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), \
                patch.object(query, 'VIDEO_STARTERS', {}), patch.object(query, 'candidates', return_value=rows) as apple, \
                patch.object(query, 'peertube_candidates', side_effect=OSError('directory unavailable')), \
                patch.object(query, 'media_prefix', return_value=(b'1234ftypisom', 200000)):
            def rss(url):
                if 'bramble' in url:
                    raise TimeoutError('publisher is temporarily unavailable')
                return self.feed(f'<enclosure type="video/mp4" url="{url}/video.mp4"/>')
            first = []
            with patch.object(query, 'read', side_effect=rss):
                query.discover_video(request, first.append)
            self.assertEqual([row['name'] for row in first[-1]['rows']], ['Copper Film'])
            saved = query.stored(query.snapshot_path('rss-video-v2-it', '', ''), {})
            self.assertEqual([row['feedUrl'] for row in saved['queue']], [rows[1]['feedUrl']])
            apple.side_effect = OSError('directory unavailable')
            second = []
            both = self.feed('<enclosure type="video/mp4" url="https://bramble.example/film.mp4"/>')
            def recovered(url):
                if 'copper' in url:
                    raise TimeoutError('previously verified publisher is temporarily unavailable')
                return both
            with patch.object(query.time, 'time', return_value=now + query.VIDEO_RETRY_SECONDS + 2), \
                    patch.object(query, 'read', side_effect=recovered):
                query.discover_video(request, second.append)
            self.assertEqual({row['name'] for row in second[-1]['rows']}, {'Copper Film', 'Bramble TV'})

    def test_video_cache_migrates_with_matching_sources_and_language(self):
        now = query.time.time()
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), \
                patch.object(query, 'candidates', side_effect=OSError('offline')), \
                patch.object(query, 'peertube_candidates', side_effect=OSError('offline')):
            for locale, source, number in [('it-IT', 'balcone.example', 149), ('en-GB', 'moor.example', 774)]:
                preferences = dict(apple=True, peertube=True, language=locale[:2])
                tag = query.language_tag(locale)
                unscoped = 'rss-video-v2-' + tag
                shelf = unscoped + '-' + query.catalogue_scope(preferences, video=True)
                legacy = query.snapshot_path(unscoped, '', '')
                old_scope = query.snapshot_path(shelf, '', '')
                first = f'https://{source}/show-{number}.rss'
                second = f'https://extra.{source}/show-{number}.rss'
                query.save(legacy, dict(rows=[dict(feedUrl=first, collectionName=f'Archive {number}', videoAt=int(now - 30))]))
                query.save(old_scope, dict(rows=[dict(feedUrl=second, collectionName=f'Recent {number}', videoAt=int(now - 10))],
                                           next_lookup=now + 500))
                request = dict(video=True, language=locale, preferences=preferences)
                output = []
                query.discover_video(request, output.append)
                self.assertEqual([row['uri'] for row in output[-1]['rows']],
                                 ['podcast://rss:' + second, 'podcast://rss:' + first])
                self.assertFalse(output[-1]['pending'])
                legacy.unlink()
                old_scope.unlink()
                query.discover_video(request, output.append)
                self.assertEqual(len(output[-1]['rows']), 2)
                preferences['peertube'] = False
                query.discover_video(request, output.append)
                self.assertEqual(output[-1]['rows'], [])

    def test_video_candidates_reuse_parsed_audio_shelf_and_completed_video_checks(self):
        now = query.time.time()
        preferences = dict(apple=False, gpodder=True, peertube=False, language='it')
        feed = 'https://field.example/programme-894.rss'
        uid = 'rss:' + feed
        item = query.direct_show(uid, {'name': 'Film journal'})
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)), \
                patch.object(query, 'gpodder_candidates', return_value=[]), \
                patch.object(query, 'check_video_candidate',
                             return_value=dict(feedUrl=feed, collectionName=item['name'], videoAt=int(now))) as check:
            general_scope = f'catalogues-{query.catalogue_scope(preferences)}-0'
            query.save(query.general_catalogue_path(general_scope), dict(rows=[item]))
            query.save_episodes(query.snapshot_path(0, '', uid),
                                [dict(metadata=dict(video_uri='https://field.example/visit.mp4', released_at=int(now)))])
            request = dict(video=True, language='it', preferences=preferences)
            pages = []
            query.discover_video(request, pages.append)
            self.assertEqual(pages[-1]['rows'][0]['uri'], item['uri'])
            path = query.video_shelf_path('rss-video-v2-it-' + query.catalogue_scope(preferences, video=True), '', True)
            query.save(path, {**query.stored(path, {}), 'next_lookup': 0})
            query.discover_video(request, pages.append)
            check.assert_called_once()
            self.assertEqual(len(pages[-1]['rows']), 1)

    def test_movie_probe_tries_more_than_two_and_rejects_audio_container(self):
        episodes = [dict(metadata=dict(video_uri=f'https://media.example/{i}.mp4', released_at=100 + i)) for i in range(4)]
        with patch.object(query, 'media_prefix', side_effect=[TimeoutError(), (b'1234ftypM4A ', None),
                                                               (b'1234ftypisom', None)]) as probe:
            self.assertEqual(query.verified_movie(episodes, 100), 101)
            self.assertEqual(probe.call_count, 3)

    def test_peertube_uses_documented_recent_and_channel_pages(self):
        video = dict(language=dict(id='it'), channel=dict(name='cinema', url='https://cinema.example/video-channels/cinema'))
        video_english = dict(video, language=dict(id='en'))
        import json
        def provider(url, *_):
            if '/video-channels?' in url:
                return json.dumps(dict(data=[video['channel']]))
            return json.dumps(dict(data=[video, video_english, video, dict(video, nsfw=True)]))
        with patch.object(query, 'cached', side_effect=lambda url, _ttl, load: load()), patch.object(query, 'read', side_effect=provider) as seen:
            self.assertEqual(query.peertube_candidates('cinema', 'it', 50, 10000),
                             [dict(channel='https://cinema.example/api/v1/video-channels/cinema', languageHint='it')])
            self.assertEqual(query.peertube_candidates('cinema', 'it', 50, channels=True)[0]['languageHint'], '')
            self.assertIn('start=50', seen.call_args_list[0].args[0])
            self.assertIn('sort=-publishedAt', seen.call_args_list[0].args[0])
            self.assertIn('/video-channels?', seen.call_args_list[1].args[0])
            self.assertEqual(query.peertube_candidates('', 'it', cutoff=10000,
                                                      tags=('podcast', 'videopodcast'))[0]['languageHint'], 'it')
            tagged_url = seen.call_args_list[2].args[0]
            self.assertIn('tagsOneOf%5B%5D=podcast&tagsOneOf%5B%5D=videopodcast', tagged_url)
            self.assertNotIn('search=', tagged_url)

    def test_saved_video_joins_discovery_by_profile_and_audio_is_rejected_by_video_import(self):
        video_url, audio_url = 'https://story.example/videos.xml', 'https://radio.example/feed'
        replies = {
            video_url: self.feed('<enclosure type="video/mp4" url="https://story.example/movie.mp4"/>')
                .replace(b'<channel>', b'<channel><title>Field Reports</title>').replace(b'>it<', b'>en<'),
            audio_url: self.feed('<enclosure type="audio/mpeg" url="https://radio.example/a.mp3"/>')
                .replace(b'<channel>', b'<channel><title>Radio</title>'),
        }
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)):
            with patch.object(query, 'VIDEO_STARTERS', {}), patch.object(query, 'candidates', return_value=[]), \
                    patch.object(query, 'peertube_candidates', return_value=[]), \
                    patch.object(query, 'read', side_effect=replies.__getitem__), \
                    patch.object(query, 'media_prefix', return_value=(b'1234ftypisom', 200000)):
                self.assertEqual(query.import_feed(audio_url, video_only=True)['error'], 'no-video')
                self.assertTrue(query.import_feed(video_url, video_only=True)['rows'])
                pages = []
                query.discover_video({'video': True, 'language': 'it', 'ids': ['rss:' + video_url, 'rss:' + audio_url]}, pages.append)
                self.assertEqual([row['name'] for row in pages[-1]['rows']], ['Field Reports'])
                other = []
                query.discover_video({'video': True, 'language': 'it'}, other.append)
                self.assertEqual(other[-1]['rows'], [])

    def test_non_web_video_and_unsupported_media_are_rejected(self):
        for url, kind in [('file:///tmp/test.mp4', 'video/mp4'), ('https://u:p@video.example/a', 'video/mp4'), ('https://video.example/a', 'application/zip')]:
            self.assertEqual(query.parse_feed(self.feed(f'<enclosure url="{url}" type="{kind}"/>'), 0)['rows'], [])

    def test_direct_audio_and_video_feeds_open_and_refresh_without_directory(self):
        urls = ('https://cedar.example/audio.xml', 'https://tidal.example/shows?series=83')
        cases = {
            urls[0]: self.feed('<enclosure type="audio/mpeg" url="https://cedar.example/show.mp3"/>')
                .replace(b'<channel>', b'<channel><title>Tern Dispatch</title>'),
            urls[1]: self.feed('<enclosure type="video/mp4" url="https://tidal.example/talk.mp4"/>')
                .replace(b'<channel>', b'<channel><title>Fog Atlas</title>'),
        }
        with tempfile.TemporaryDirectory() as temp, patch.object(query, 'CATALOG', Path(temp)), \
                patch.object(query, 'read', side_effect=cases.__getitem__), \
                patch.object(query, 'api', side_effect=AssertionError('direct feeds do not use the directory')), \
                patch.object(query, 'fill_durations', side_effect=lambda data, emit: data):
            for url, kind in zip(urls, ('track', 'video')):
                row, = query.import_feed(url)['rows']
                uid = row['uri'].removeprefix('podcast://')
                outputs = []
                query.stream({'feed': uid}, outputs.append)
                episode, = outputs[-1]['rows']
                self.assertEqual(episode['kind'], kind)
                self.assertEqual(bool(episode['metadata']['video_uri']), kind == 'video')
                self.assertEqual(query.refresh_recent_feed(uid, {})[0]['kind'], kind)
                self.assertEqual(query.favorite_show(uid, {})['uri'], row['uri'])

    def test_direct_import_reports_invalid_denied_and_retryable_failures(self):
        url = 'https://olive.example/public-feed'
        with tempfile.TemporaryDirectory() as temp, patch.object(query, 'CATALOG', Path(temp)):
            with patch.object(query, 'read', return_value=b'<html/>'):
                self.assertEqual(query.import_feed(url)['error'], 'invalid')
            with patch.object(query, 'read', side_effect=urllib.error.HTTPError(url, 403, 'denied', {}, None)):
                self.assertEqual(query.import_feed(url)['error'], 'denied')
            with patch.object(query, 'read', side_effect=TimeoutError):
                self.assertEqual(query.import_feed(url)['error'], 'connection')
            self.assertEqual(query.import_feed('https://name:password@olive.example/feed')['error'], 'invalid')
            self.assertEqual(list(Path(temp).iterdir()), [])


if __name__ == '__main__':
    unittest.main()
