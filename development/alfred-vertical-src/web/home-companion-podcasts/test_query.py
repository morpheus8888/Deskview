# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
import datetime
import importlib.util
import io
import json
from pathlib import Path
import unittest
import tempfile
import time
import urllib.error
from unittest.mock import MagicMock, patch

spec = importlib.util.spec_from_file_location('podcast_query', Path(__file__).with_name('query.py'))
query = importlib.util.module_from_spec(spec)
spec.loader.exec_module(query)


def feed(language='it-IT', count=12):
    return ('<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><language>' + language + '</language>' + ''.join(
        '<item><title>Episodio ' + str(i) + '</title><enclosure url="https://audio.example/e' + str(i) + '.mp3" type="audio/mpeg"/><itunes:duration>20:00</itunes:duration></item>' for i in range(count)) + '</channel></rss>').encode()


class PodcastTests(unittest.TestCase):
    def test_youtube_artwork_uses_the_worker_schema_and_only_known_cdn_hosts(self):
        video = 'https://i.ytimg.com/vi/sample/cover.jpg'
        programme = 'https://yt3.googleusercontent.com/sample=w600-h600-p'
        rejected = ['http://i.ytimg.com/cover.jpg', 'https://i.ytimg.com@other.example/art',
                    'https://i.ytimg.com.other.example/art', 'https://other.example/art']
        with patch.object(query, 'cached_cover', side_effect=['/cache/video.jpg', '/cache/show.png']) as cache:
            response = query.youtube_covers([video, programme, video, *rejected])
        self.assertEqual(cache.call_count, 2)
        self.assertFalse(response['more'])
        self.assertEqual(response['rows'], [
            dict(uri=video, name='', kind='', detail='', metadata=dict(cover='/cache/video.jpg')),
            dict(uri=programme, name='', kind='', detail='', metadata=dict(cover='/cache/show.png')),
        ])

    def test_youtube_publication_checks_video_identity_and_ignores_upload_date(self):
        ids = ('abc_def-365', 'def_ghi-092')
        for vid in ids:
            data = dict(videoDetails=dict(videoId=vid), microformat=dict(
                playerMicroformatRenderer=dict(publishDate='2024-03-01T14:23:00-07:00',
                                               uploadDate='2023-12-30')))
            html = lambda: '<script>var ytInitialPlayerResponse = ' + json.dumps(data) + ';</script>'
            self.assertEqual(query.youtube_publication(html(), vid), '2024-03-01T14:23:00-07:00')
            self.assertEqual(query.youtube_publication(html(), next(other for other in ids if other != vid)), '')
            formats = data['microformat']['playerMicroformatRenderer']
            for suspect in ('2099-12-15', '2024-02-30', '3 weeks ago', '32K views', 123):
                formats['publishDate'] = suspect
                self.assertEqual(query.youtube_publication(html(), vid), '')
            del formats['publishDate']
            self.assertEqual(query.youtube_publication(html(), vid), '')

    def test_youtube_release_date_cache_retries_network_errors_and_reuses_confirmed_dates(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(query, 'CATALOG', Path(directory)):
            first, second = 'abc_def-365', 'def_ghi-092'
            date = '2024-05-27'
            def fetch(video):
                if video == first:
                    return date
                raise OSError('offline')
            with patch.object(query, 'fetch_youtube_publication', side_effect=fetch) as read:
                partial = query.youtube_dates([first, second, first, '../rejected'])
                self.assertTrue(partial['partial'])
                self.assertEqual([row['uri'] for row in partial['rows']], [first])
                self.assertCountEqual([call.args[0] for call in read.call_args_list], [first, second])
            with patch.object(query, 'fetch_youtube_publication', return_value='2024-05-29') as read:
                result = query.youtube_dates([first, second])
                self.assertFalse(result['partial'])
                read.assert_called_once_with(second)
                self.assertEqual({row['uri']: row['metadata']['published'] for row in result['rows']},
                                 {first: date, second: '2024-05-29'})

    def test_experimental_youtube_video_only_resolves_the_selected_public_episode(self):
        video = 'https://rr.example.googlevideo.com/videoplayback?sample=1'
        process = MagicMock()
        process.__enter__.return_value = process
        process.returncode = 0
        phases = []

        def extract(timeout):
            self.assertEqual(timeout, 30)
            self.assertEqual(phases, ['extracting'])
            return video + '\n', ''

        def check(url, require_range):
            self.assertEqual(phases, ['extracting', 'checking'])
            self.assertEqual(url, video)
            self.assertTrue(require_range)
            return video

        with patch.object(query.subprocess, 'Popen', return_value=process) as extractor, \
                patch.object(query, 'resolve_file', side_effect=check) as media:
            process.communicate.side_effect = extract
            self.assertEqual(query.resolve_youtube_video('a_Bc-123456', 'yt-dlp', 'qjs', phases.append), dict(uri=video))
            args = extractor.call_args.args[0]
            self.assertIn('https://www.youtube.com/watch?v=a_Bc-123456', args)
            self.assertIn('youtube:skip=hls,dash', args)
            phases.clear()
            process.communicate.side_effect = None
            process.communicate.return_value = 'https://example.org/videoplayback\n', ''
            self.assertEqual(query.resolve_youtube_video('c_Dx-987654', 'yt-dlp', 'qjs', phases.append),
                             dict(error='youtube_format'))
            self.assertEqual(phases, ['extracting'])
            self.assertEqual(query.resolve_youtube_video('../unsafe/1', 'yt-dlp', 'qjs', phases.append),
                             dict(error='youtube_video'))
            self.assertEqual(extractor.call_count, 2)
            media.assert_called_once_with(video, require_range=True)

    def test_experimental_youtube_video_classifies_failures_without_leaking_details(self):
        process = MagicMock()
        process.__enter__.return_value = process
        video = 'https://rr.example.googlevideo.com/videoplayback?private=sample'
        phases = []

        def resolve():
            phases.clear()
            return query.resolve_youtube_video('c_Dx-987654', 'yt-dlp', 'qjs', phases.append)

        with patch.object(query.subprocess, 'Popen', return_value=process), \
                patch.object(query, 'resolve_file') as media:
            process.communicate.side_effect = query.subprocess.TimeoutExpired('yt-dlp', 30)
            self.assertEqual(resolve(), dict(error='youtube_timeout'))
            self.assertEqual(phases, ['extracting'])
            process.kill.assert_called_once()
            process.communicate.side_effect = None
            process.returncode = 1
            for message, expected in [
                ('Requested format is not available', 'youtube_format'),
                ('Unable to download: HTTP Error 403', 'youtube_http'),
                ('The read operation timed out', 'youtube_timeout'),
                ('Sign in to confirm your age', 'youtube_video'),
            ]:
                process.communicate.return_value = '', f'ERROR: {message}: {video}'
                self.assertEqual(resolve(), dict(error=expected))
                self.assertEqual(phases, ['extracting'])
            media.assert_not_called()
            process.returncode = 0
            process.communicate.return_value = video, ''
            for error, expected in [
                (urllib.error.HTTPError(video, 403, 'Forbidden', {}, None), 'youtube_http'),
                (urllib.error.URLError('DNS unavailable'), 'youtube_network'),
                (urllib.error.URLError(TimeoutError()), 'youtube_timeout'),
                (ValueError('missing MP4 range'), 'youtube_format'),
            ]:
                media.side_effect = error
                self.assertEqual(resolve(), dict(error=expected))
                self.assertEqual(phases, ['extracting', 'checking'])

    def test_video_launcher_uses_node_when_present_and_keeps_quickjs_fallback(self):
        launcher = Path(__file__).resolve().parents[2] / 'tools/music-assistant/youtube-video.py'
        with tempfile.TemporaryDirectory() as root:
            directory = Path(root)
            launch = directory / 'yt-dlp'
            launch.write_bytes(launcher.read_bytes())
            (directory / 'yt-dlp.pyz').write_text('import json,sys; print(json.dumps(sys.argv[1:]))')
            args = ['--js-runtimes', 'quickjs:/opt/qjs', '-g', 'https://www.youtube.com/watch?v=a_Bc-123456']
            def received():
                return json.loads(query.subprocess.check_output([query.sys.executable, str(launch), *args]))
            self.assertEqual(received(), args)
            (directory / 'node').touch()
            self.assertEqual(received(), [args[0], f'node:{directory / "node"}', *args[2:]])

    def test_catalogues_merge_by_feed_and_filter_by_profile(self):
        atlas = 'https://archive.example/podcasts/library.opml'
        coast = 'https://directory.example/coast'
        feed_one = 'https://archive.example/meridian.xml'
        feed_two = 'https://coast.example/selkie.xml'
        feed_three = 'https://foreign.example/dispatch.xml'
        indexed = 'https://index.example/meridian.xml'
        first = dict(apple=True, podcast_index=True, gpodder=True, language='it',
                     custom=[dict(enabled=True, format='opml', url=atlas)])
        second = dict(apple=False, podcast_index=False, gpodder=False, language='en',
                      custom=[dict(enabled=True, format='gpodder', url=coast)])

        def read(url, language_only=False):
            if language_only:
                return {feed_one: 'it-it', feed_two: 'en-uk', feed_three: 'en',
                        indexed: 'it'}[url]
            if url == atlas:
                return f'<opml version="2.0"><head><title>City Archive</title></head><body><outline text="Region"><outline text="Meridian recording" xmlUrl="{feed_one}"/></outline></body></opml>'.encode()
            if url.startswith(query.PODCAST_INDEX):
                return json.dumps({'results': [{'collectionName': 'Meridian from index', 'feedUrl': indexed},
                                               {'collectionName': 'Language filtered', 'feedUrl': feed_three}]}).encode()
            if url.startswith(coast):
                return json.dumps([{'title': 'Selkie from Coast', 'url': feed_two}]).encode()
            if url.startswith(query.GPODDER):
                raise OSError('temporary directory outage')
            raise AssertionError(f'unexpected request: {url}')

        with tempfile.TemporaryDirectory() as root, patch.object(query, 'CATALOG', Path(root) / 'shows'), \
                patch.object(query, 'CACHE', Path(root)), patch.object(query, 'read', side_effect=read), \
                patch.object(query, 'candidates', return_value=[
                    dict(collectionId=4398291, feedUrl=feed_one, collectionName='Meridian')
                ]) as apple:
            run = lambda prefs, text: self.catalogue_page(prefs, text)
            rows = run(first, 'Meridian')
            self.assertTrue(rows['partial'])
            self.assertFalse(rows['failed'])
            self.assertEqual({row['uri'] for row in rows['rows']},
                             {'podcast://itunes/4398291', 'podcast://rss:' + indexed})
            self.assertEqual([row['uri'] for row in run(second, 'Selkie')['rows']], ['podcast://rss:' + feed_two])
            first['custom'][0]['enabled'] = False
            first['apple'] = False
            first['gpodder'] = False
            self.assertEqual([row['uri'] for row in run(first, 'Meridian')['rows']], ['podcast://rss:' + indexed])
            apple.assert_called_once()

    def catalogue_page(self, preferences, text=''):
        emitted = []
        query.stream_configured_catalogue({'preferences': preferences}, emitted.append, 0, 0, text)
        self.assertTrue(emitted[0]['pending'])
        self.assertFalse(emitted[-1]['pending'])
        return emitted[-1]

    def test_general_catalogue_keeps_verified_pages_and_appends_in_background(self):
        for language, identifier in (('it', 165_310), ('en', 928_410)):
            with self.subTest(language=language), tempfile.TemporaryDirectory() as root, \
                    patch.object(query, 'CACHE', Path(root)), patch.object(query, 'CATALOG', Path(root) / 'shows'):
                prefs = dict(apple=True, gpodder=True, language=language)
                scope = f'catalogues-{query.catalogue_scope(prefs)}-0'
                rows = [dict(collectionId=identifier + number, collectionName=f'Archive programme {number}',
                             feedUrl=f'https://archive-{identifier}.example/records/{number}.xml')
                        for number in range(14)]
                foreign = dict(collectionId=identifier + 500, collectionName='Other language',
                               feedUrl=f'https://other-{identifier}.example/foreign.xml')
                query.save(query.CATALOG / 'shows.json',
                           {str(row['collectionId']): row for row in [*rows, foreign]})
                for row in rows:
                    query.save(query.cache_file('language:' + row['feedUrl']), language)
                query.save(query.cache_file('language:' + foreign['feedUrl']), 'fr')
                # A partial release showed only four rows despite the larger verified index.
                query.save(query.snapshot_path(scope, '', ''),
                           dict(rows=[query.show(row) for row in rows[:4]], partial=True, next_lookup=0))
                added = dict(collectionName='New programme', feedUrl=f'https://radio-{identifier}.example/feed')
                output = []
                with patch.object(query, 'candidates', side_effect=OSError('Apple temporarily offline')), \
                        patch.object(query, 'gpodder_candidates', return_value=[added]), \
                        patch.object(query, 'read', return_value=language) as read:
                    query.stream_configured_catalogue({'preferences': prefs}, output.append, 0, 0, '')
                    read.assert_called_once_with(added['feedUrl'], True)
                self.assertTrue(output[0]['pending'])
                self.assertTrue(output[0]['more'])
                self.assertEqual(output[0]['rows'], [query.show(row) for row in rows[:8]])
                self.assertEqual(output[-1]['rows'], output[0]['rows'])
                durable = query.general_catalogue_path(scope)
                snapshot = query.stored(durable, {})
                self.assertEqual([item['uri'] for item in snapshot['rows']],
                                 [query.show(row)['uri'] for row in rows] + ['podcast://rss:' + added['feedUrl']])

                # Warm pagination reads the durable file without touching either provider.
                output.clear()
                with patch.object(query, 'candidates', side_effect=AssertionError('unexpected Apple refresh')), \
                        patch.object(query, 'gpodder_candidates', side_effect=AssertionError('unexpected directory refresh')), \
                        patch.object(query, 'read', side_effect=AssertionError('unexpected RSS probe')):
                    query.stream_configured_catalogue({'preferences': prefs}, output.append, 8, 0, '')
                self.assertEqual(output[0]['rows'], snapshot['rows'][8:])
                self.assertFalse(output[0]['pending'])

                # A successful but empty directory response no longer discards verified rows.
                query.save(durable, {**snapshot, 'next_lookup': 0})
                with patch.object(query, 'candidates', return_value=[]), patch.object(query, 'gpodder_candidates', return_value=[]):
                    query.stream_configured_catalogue({'preferences': prefs}, output.append, 0, 0, '')
                self.assertEqual(query.stored(durable, {})['rows'], snapshot['rows'])
                self.assertFalse(output[-1]['partial'])

    def test_catalogue_retry_reuses_completed_language_checks(self):
        preferences = dict(apple=False, gpodder=True, language='it')
        source = 'https://catalogue.example/library-73.xml'
        foreign = 'https://catalogue.example/library-96.xml'
        candidates = [dict(collectionName='Library 73', feedUrl=source), dict(collectionName='Library 96', feedUrl=foreign)]
        with tempfile.TemporaryDirectory() as root, patch.object(query, 'CATALOG', Path(root)), \
                patch.object(query, 'gpodder_candidates', return_value=candidates), \
                patch.object(query, 'read', side_effect=lambda url, kind: 'it' if url == source else 'fr') as read:
            output = []
            for _ in range(2):
                query.stream_configured_catalogue({'preferences': preferences}, output.append, 0, 0, '')
                scope = f'catalogues-{query.catalogue_scope(preferences)}-0'
                path = query.general_catalogue_path(scope)
                query.save(path, {**query.stored(path, {}), 'next_lookup': 0})
            self.assertEqual(read.call_count, 2)
            self.assertEqual([row['uri'] for row in output[-1]['rows']], ['podcast://rss:' + source])

    def test_video_catalogue_choices_keep_manual_feeds(self):
        saved = 'rss:https://manual.example/sunset.xml'
        public = 'https://archive.example/artists.xml'
        preferences = dict(apple=False, podcast_index=False, gpodder=True, peertube=False)
        now = int(time.time())
        with tempfile.TemporaryDirectory() as root, patch.object(query, 'CATALOG', Path(root)), \
                patch.object(query, 'gpodder_candidates', return_value=[
                    dict(feedUrl=public, collectionName='Arts archive')
                ]) as gpodder, patch.object(query, 'peertube_candidates') as peertube, \
                patch.object(query, 'check_video_candidate',
                             side_effect=lambda row, *_: dict(row, videoAt=now, collectionName='Arts archive')):
            query.save(query.metadata_path(saved), dict(name='Sunset', video_verified=now,
                                                        video_checked=now, video_at=now))
            output = []
            request = dict(video=True, ids=[saved], language='en', preferences=preferences)
            query.discover_video(request, output.append)
            self.assertEqual({row['uri'] for row in output[-1]['rows']}, {'podcast://' + saved, 'podcast://rss:' + public})
            gpodder.assert_called_once()
            peertube.assert_not_called()
            preferences['gpodder'] = False
            output.clear()
            query.discover_video(request, output.append)
            self.assertEqual([row['uri'] for row in output[-1]['rows']], ['podcast://' + saved])
            self.assertFalse(output[-1]['pending'])
            self.assertFalse(output[-1]['failed'])
            gpodder.assert_called_once()

    def test_catalogue_setup_accepts_empty_and_rejects_unsupported_formats(self):
        archive = 'https://archive.example/empty.opml'
        host = 'https://directory.example/catalogues'
        with tempfile.TemporaryDirectory() as root, patch.object(query, 'CACHE', Path(root)):
            with patch.object(query, 'read', return_value=b'<opml><head><title>Night archive</title></head><body/></opml>'):
                self.assertEqual(query.check_catalog(archive, 'opml')['catalog']['name'], 'Night archive')
            with patch.object(query, 'read', return_value=b'[]'):
                self.assertEqual(query.check_catalog(host, 'gpodder')['catalog']['url'], host)
                self.assertEqual(query.check_catalog(host + '?token=example', 'gpodder')['error'], 'invalid')
            with patch.object(query, 'read', return_value=b'<rss><channel/></rss>'):
                self.assertEqual(query.check_catalog(archive, 'opml')['error'], 'invalid')
            with patch.object(query, 'read', side_effect=OSError('offline')):
                self.assertEqual(query.check_catalog(archive, 'opml')['error'], 'connection')
            denied = query.urllib.error.HTTPError(archive, 403, 'forbidden', {}, None)
            with patch.object(query, 'read', side_effect=denied):
                self.assertEqual(query.check_catalog(archive, 'opml')['error'], 'denied')

    def test_recent_episode_choices_keep_the_latest_results(self):
        now = 1_800_000_000
        rows = [dict(uri=f'https://audio.example/{number}.mp3',
                     metadata=dict(released_at=now - number - 1)) for number in range(55)]
        for limit in (10, 24, 40):
            episodes = query.newest_episodes(reversed(rows), now, limit)
            self.assertEqual(episodes, rows[:limit])

    def test_recent_shelf_keeps_legacy_cache_and_filters_by_actual_publication_time(self):
        now = 1_800_000_000
        for ids, suffix, host in [
            (['38931', '57284'], '', 'ridge.example'),
            (['rss:https://radio.example/ports.xml', '78143'], '-40', 'port.example'),
        ]:
            scope_key = json.dumps(sorted(ids)) if ids[0].startswith('rss:') else ','.join(sorted(ids))
            scope = query.hashlib.sha256(scope_key.encode()).hexdigest()
            expected = [
                dict(uri=f'https://{host}/{i}.mp3', kind='track', metadata=dict(
                    released_at=now-i-2, show_id=ids[i % 2], duration=1000))
                for i in range(32)
            ]
            future = dict(uri=f'https://{host}/future.mp3', metadata=dict(released_at=now+1, show_id=ids[0]))
            with tempfile.TemporaryDirectory() as root, patch.object(query, 'CATALOG', Path(root)), \
                    patch.object(query.time, 'time', return_value=now), \
                    patch.object(query, 'refresh_recent_feed', side_effect=OSError('unavailable')):
                cache = Path(root) / 'recent-episodes.json'
                query.save(cache, dict(scope=scope+suffix, rows=[future, *reversed(expected), expected[0]]))
                emissions = []
                request = dict(ids=ids, recent=True, preferences=dict(recent_limit=20))
                query.stream(request, emissions.append)
                self.assertTrue(emissions[0]['pending'])
                self.assertEqual([row['uri'] for row in emissions[0]['rows']], [row['uri'] for row in expected[:24]])
                self.assertTrue(emissions[-1]['failed'])
                request['preferences']['recent_limit'] = 40
                emissions.clear()
                query.stream(request, emissions.append)
                self.assertEqual([row['uri'] for row in emissions[0]['rows']], [row['uri'] for row in expected])

    def test_episode_pagination_and_title_filter(self):
        page = query.parse_feed(feed(), 0)
        self.assertEqual(len(page['rows']), 8)
        self.assertTrue(page['more'])
        self.assertEqual(query.parse_feed(feed(), 8)['rows'][0]['name'], 'Episodio 8')
        self.assertFalse(query.parse_feed(feed(), 8)['more'])
        self.assertEqual(len(query.parse_feed(feed(), 0, 'episodio 10')['rows']), 1)

    def test_language_is_checked_in_the_feed(self):
        with self.assertRaises(ValueError):
            query.parse_feed(feed('en-US'), 0)
        with patch.object(query, 'cached', side_effect=lambda key, ttl, loader: loader()), patch.object(query, 'read', return_value='en-us'):
            self.assertFalse(query.italian({'country': 'ITA', 'feedUrl': 'https://feed.example/podcast'}))

    def test_rss_language_after_first_episode_is_recognized(self):
        rss = b'<rss><channel><item><description>' + b'x' * 9000 + (
            b'</description></item><language>it-IT</language></channel></rss>')
        with patch.object(query, 'public_url', side_effect=lambda url: url), \
                patch.object(query.urllib.request, 'build_opener') as opener:
            opener.return_value.open.return_value = io.BytesIO(rss)
            self.assertEqual(query.read('https://publisher.example/podcast', True), 'it-it')

    def test_untrusted_enclosures_and_xml_entities_are_rejected(self):
        self.assertEqual(query.parse_feed(feed().replace(b'https://audio.example', b'file:///tmp'), 0)['rows'], [])
        with self.assertRaises(ValueError):
            query.parse_feed(b'<!DOCTYPE rss [<!ENTITY x "bad">]>' + feed(), 0)
        private = [(2, 1, 6, '', ('127.0.0.1', 443))]
        with patch.object(query.socket, 'getaddrinfo', return_value=private):
            with self.assertRaises(ValueError):
                query.public_url('https://feed.example/private')

    def test_category_and_title_are_combined_before_language_validation(self):
        captured = []
        with patch.object(query, 'api', side_effect=lambda path: captured.append(path) or {'results': []}):
            query.candidates('scienza', '1533')
        self.assertIn('genreId=1533', captured[0])
        self.assertIn('country=' + query.storefront(), captured[0])
        self.assertIn('term=scienza', captured[0])

    def test_bad_requests_fail_before_network(self):
        for req in ({'offset': -1}, {'genre': 99}, {'feed': 'file:///etc/passwd'}, {'feed': '1;bad'}):
            with self.assertRaises(ValueError), patch.object(query, 'api') as api:
                query.fetch(req)
            api.assert_not_called()


class VideoPlaybackTests(unittest.TestCase):
    def test_peertube_generated_download_uses_progressive_or_split_hls(self):
        for host, identifier, split in (
            ('community.example', 'cd584240-0411-41fc-930f-936ad8767ceb', False),
            ('media.example', 'da8ec676-69a9-4232-8f57-0339158da4d8', True),
        ):
            origin = 'https://' + host
            audio, video = origin + '/audio.mp4', origin + '/video.mp4'
            audio_hls, video_hls = origin + '/audio.m3u8', origin + '/video.m3u8'
            audio_file = {'fileUrl': audio, 'playlistUrl': audio_hls, 'resolution': {'id': 0},
                          'hasVideo': False, 'hasAudio': True}
            video_file = {'fileUrl': video, 'resolution': {'id': 540}, 'hasVideo': True, 'hasAudio': not split}
            if split:
                video_file['playlistUrl'] = video_hls
                details = {'files': [], 'streamingPlaylists': [{'files': [audio_file, video_file]}]}
            else:
                details = {'files': [video_file]}
            with self.subTest(host=host), patch.object(query, 'public_url', side_effect=lambda url: url), \
                    patch.object(query, 'read', return_value=json.dumps(details)) as read, \
                    patch.object(query, 'resolve_file', side_effect=lambda url, **kwargs: url) as resolve, \
                    patch.object(query, 'peer_relay', return_value=('relay', 'local-manifest')) as relay:
                result = query.resolve_media(origin + '/download/videos/generate/' + identifier + '.mp4?videoFileIds=91')
                read.assert_called_once_with(origin + '/api/v1/videos/' + identifier)
                if split:
                    self.assertEqual(result, ({'uri': 'local-manifest', 'hls': True}, 'relay'))
                    relay.assert_called_once_with((video, video_hls), (audio, audio_hls))
                    resolve.assert_not_called()
                else:
                    self.assertEqual(result, ({'uri': video}, None))
                    resolve.assert_called_once_with(video, require_range=True)

    def test_hls_relay_only_exposes_indexed_ranges_of_the_published_mp4(self):
        source = 'https://video.example/shows/distant/'
        playlist = source + '720.m3u8'
        media = source + '720.mp4'
        fixture = (b'#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:4\n'
                   b'#EXT-X-MAP:URI="720.mp4",BYTERANGE="128@0"\n'
                   b'#EXTINF:4.000000,\n#EXT-X-BYTERANGE:200000@128\n720.mp4\n#EXT-X-ENDLIST\n')
        local, ranges = query.peer_track(fixture, playlist, media, 'video')
        self.assertIn(b'#EXT-X-MAP:URI="video-0.mp4"', local)
        self.assertIn(b'#EXTINF:4.000000,\nvideo-1.mp4', local)
        self.assertEqual(ranges, {'video-0.mp4': (media, 0, 127), 'video-1.mp4': (media, 128, 200127)})
        for invalid in (fixture.replace(b'720.mp4', b'http://127.0.0.1/a'),
                        fixture.replace(b'200000@128', b'50000000@128'),
                        fixture.replace(b'#EXT-X-ENDLIST', b'')):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                query.peer_track(invalid, playlist, media, 'video')

    def test_peertube_audio_only_and_direct_publishers(self):
        generated = 'https://video.example/download/videos/generate/c14c0901-e277-4293-9529-60cf9e4ca120.mp4'
        audio_only = {'files': [{'fileUrl': 'https://cdn.example/audio.mp4', 'resolution': {'id': 0}}]}
        with patch.object(query, 'public_url', side_effect=lambda url: url), \
                patch.object(query, 'read', return_value=json.dumps(audio_only)) as read, \
                patch.object(query, 'resolve_file', side_effect=lambda url: url) as resolve:
            self.assertEqual(query.resolve_media(generated), ({'error': 'media_format'}, None))
            resolve.assert_not_called()
            read.reset_mock()
            self.assertEqual(query.resolve_media('https://cdn.example/s07e21.mp4'),
                             ({'uri': 'https://cdn.example/s07e21.mp4'}, None))
            read.assert_not_called()


class LocalCatalogTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.patch = patch.object(query, 'CATALOG', Path(self.temporary.name))
        self.patch.start()
        self.metadata_patch=patch.object(query,"ensure_metadata",return_value={})
        self.metadata_patch.start()

    def tearDown(self):
        self.patch.stop()
        self.metadata_patch.stop()
        self.temporary.cleanup()

    def show(self, uid, title, genres):
        return dict(collectionId=uid, collectionName=title, artistName='Unrelated publisher', genreIds=genres, feedUrl='https://publisher.example/feed')

    def test_local_search_category_and_accents_do_not_use_network(self):
        query.save(query.CATALOG / 'shows.json', {'7101': self.show(7101, 'Città e scienza', ['1533']), '9202': self.show(9202, 'Storia antica', ['1487'])})
        with patch.object(query, 'read', side_effect=AssertionError('unexpected network')):
            self.assertEqual(query.local_rows(3, 'citta', '')[0]['name'], 'Città e scienza')
            self.assertEqual(query.local_rows(1, 'citta', ''), [])
            self.assertEqual(len(query.local_rows(0, '', '')), 2)

    def test_fresh_page_and_restart_use_only_saved_metadata(self):
        row=self.show(3456,'Synthetic science',['1533'])
        query.save(query.CATALOG / 'shows.json', {'3456':row})
        query.save(query.snapshot_path(3,'',''), dict(updated=time.time(),rows=[row]))
        output=[]
        with patch.object(query,'candidates',side_effect=AssertionError('unexpected directory')):
            query.stream(dict(genre=3),output.append)
        self.assertGreaterEqual(len(output),1)
        self.assertFalse(output[-1]['pending'])
        self.assertEqual(output[0]['rows'][0]['uri'],'podcast://itunes/3456')

    def test_stale_cache_is_delivered_before_refresh_and_survives_failure(self):
        query.save(query.CATALOG / 'shows.json', {'11':self.show(11,'Saved history',['1487'])})
        output=[]
        def offline(*args):
            self.assertEqual(output[0]['rows'][0]['name'],'Saved history')
            self.assertTrue(output[0]['pending'])
            raise OSError('offline')
        with patch.object(query,'candidates',side_effect=offline):
            query.stream(dict(genre=1),output.append)
        self.assertEqual(len(output[-1]['rows']),1)
        self.assertFalse(output[-1]['failed'])
        self.assertFalse(output[-1]['pending'])

    def test_empty_offline_installation_has_explicit_failure(self):
        output=[]
        with patch.object(query,'candidates',side_effect=OSError('offline')):
            query.stream({},output.append)
        self.assertTrue(output[0]['pending'])
        self.assertTrue(output[-1]['failed'])

    def test_progressive_discovery_checks_rss_and_persists_verified_rows(self):
        output=[]
        rows=[self.show(101,'Italian science',['1533']),self.show(202,'English science',['1533'])]
        with patch.object(query,'candidates',return_value=rows),patch.object(query,'italian',side_effect=lambda row:row['collectionId']==101):
            query.stream(dict(genre=3),output.append)
        self.assertEqual([r['uri'] for r in output[-1]['rows']],['podcast://itunes/101'])
        self.assertEqual(query.local_rows(0,'Italian','')[0]['name'],'Italian science')

    def test_cached_episodes_support_offline_paging_and_filtering(self):
        episodes=query.parse_feed(feed(),0)['rows']+query.parse_feed(feed(),8)['rows']
        query.save_episodes(query.snapshot_path(0, '', '841'), episodes)
        output=[]
        with patch.object(query,'api',side_effect=AssertionError('unexpected lookup')):
            query.stream(dict(feed='841',offset=8),output.append)
        self.assertEqual(len(output[0]['rows']),4)
        self.assertFalse(output[0]['more'])
        self.assertEqual(query.local_rows(0,'episodio 10','841')[0]['name'],'Episodio 10')

    def test_invalid_stream_request_never_touches_disk_or_network(self):
        for request in ({'genre':99},{'offset':-1},{'feed':'file:///tmp'}):
            with self.assertRaises(ValueError),patch.object(query,'local_rows') as local:
                query.stream(request,lambda value:None)
            local.assert_not_called()


class MetadataTests(unittest.TestCase):
    def test_human_metadata_has_no_raw_rfc_or_duration_fields(self):
        result=query.parse_feed(feed(),0)['rows'][0]
        self.assertEqual(result['detail'],'')
        self.assertEqual(result['metadata']['duration'],1200)
        self.assertEqual(query.date_iso('Mon, 16 Nov 2026 20:45:00 GMT'),'2026-11-16')
        self.assertEqual(query.duration_seconds('01:23:45'),5025)
        self.assertEqual(query.duration_seconds('invalid-99881'),0)
        self.assertEqual(query.duration_seconds('1:99'),0)
        self.assertEqual(query.plain('<p>A cura di <b>Autore</b> &amp; ospiti</p>'),'A cura di Autore & ospiti')

    def test_latest_release_uses_maximum_rss_date_and_author_stays_inside_metadata(self):
        body=feed().replace(b'<language>it-IT</language>',b'<language>it-IT</language><itunes:author>Another publisher</itunes:author><description>A long description</description>').replace(b'<title>Episodio 0</title>',b'<title>Episodio 0</title><pubDate>Mon, 16 Nov 2026 20:45:00 GMT</pubDate>').replace(b'<title>Episodio 2</title>',b'<title>Episodio 2</title><pubDate>Tue, 17 Nov 2026 20:45:00 GMT</pubDate>')
        with tempfile.TemporaryDirectory() as folder,patch.object(query,'CATALOG',Path(folder)),patch.object(query,'read',return_value=body),patch.object(query,'cached_cover',return_value=''),patch.object(query,'api',return_value={'results':[{'collectionId':51,'collectionName':'Synthetic show','feedUrl':'https://publisher.example/feed'}]}):
            meta=query.ensure_metadata('51')
            self.assertEqual(meta['published'],'2026-11-17')
            self.assertEqual(meta['publisher'],'Another publisher')
            row=query.show({'collectionId':51,'collectionName':'Synthetic show','artistName':'Another publisher'})
            self.assertEqual(row['detail'],'')
            self.assertEqual(row['metadata']['description'],'A long description')

    def test_favorite_subset_does_not_run_global_discovery(self):
        with tempfile.TemporaryDirectory() as folder,patch.object(query,'CATALOG',Path(folder)),patch.object(query,'ensure_metadata',return_value={}),patch.object(query,'candidates',side_effect=AssertionError('unexpected global browse')):
            query.save(query.CATALOG/'shows.json',{'701':{'collectionId':701,'collectionName':'Fav A'},'992':{'collectionId':992,'collectionName':'Fav B'}})
            result=[];query.stream({'ids':['992','701']},result.append)
            self.assertEqual([r['name'] for r in result[0]['rows']],['Fav B','Fav A'])
            self.assertFalse(result[-1]['pending'])


class RecentEpisodeTests(unittest.TestCase):
    def test_latest_unique_releases_merge_all_favorites_with_legacy_dates(self):
        now = time.time()
        base = int(datetime.datetime(2024, 1, 8, tzinfo=datetime.timezone.utc).timestamp())

        def release(server, name, seconds):
            return dict(uri=f'https://{server}.example/{name}.mp3', name=name,
                        kind='track', detail='', metadata={'published': '2024-01-08', 'released_at': base + seconds, 'duration': 120})

        with tempfile.TemporaryDirectory() as folder, patch.object(query, 'CATALOG', Path(folder)):
            first = [release('cedar', f'Episode-{i}', i * 7) for i in reversed(range(25))]
            second = [release('violet', 'Late release', 1000), dict(first[0]),
                      release('violet', 'Announced', 10000000000)]
            del second[1]['metadata']['released_at']  # A saved snapshot from the previous body.
            first[0] = release('cedar', 'Episode-24', 24 * 7)
            query.save_episodes(query.snapshot_path(0, '', '41024'), first)
            query.save_episodes(query.snapshot_path(0, '', '99351'), second)
            query.save_episodes(query.snapshot_path(0, '', '72016'), [release('unrelated', 'Not a favorite', 3000)])

            result = []
            with patch.object(query, 'read', side_effect=AssertionError('fresh cache used the network')):
                query.stream({'recent': True, 'ids': ['41024', '99351']}, result.append)
            rows = result[-1]['rows']
            self.assertFalse(result[-1]['pending'])
            self.assertEqual(len(rows), 24)
            self.assertEqual([r['name'] for r in rows[:3]], ['Late release', 'Episode-24', 'Episode-23'])
            self.assertEqual(rows[0]['metadata']['show_id'], '99351')
            self.assertEqual(len({r['uri'] for r in rows}), 24)
            self.assertTrue(all(r['name'] not in ('Announced', 'Not a favorite') for r in rows))

    def test_force_refresh_uses_feed_urls_continues_on_failure_and_is_scoped(self):
        xml = b"""<rss><channel><language>it</language>
        <item><title>Morning issue</title><duration>20:00</duration><pubDate>Wed, 17 Jan 2024 10:00:00 +0200</pubDate>
        <enclosure url="https://cedar.example/morning.mp3" type="audio/mpeg"/></item>
        <item><title>Later issue</title><pubDate>Wed, 17 Jan 2024 09:30:00 +0000</pubDate>
        <enclosure url="https://cedar.example/later.mp4" type="video/mp4"/></item>
        <item><title>Undated issue</title>
        <enclosure url="https://cedar.example/undated.mp3" type="audio/mpeg"/></item></channel></rss>"""
        cached = {'uri': 'https://river.example/old.mp3', 'name': 'Cached issue',
                  'kind': 'track', 'detail': '', 'metadata': {'published': '2024-01-16', 'duration': 1200}}
        feeds = {'84431': 'https://cedar.example/rss', '62581': 'https://river.example/rss'}
        with tempfile.TemporaryDirectory() as folder, patch.object(query, 'CATALOG', Path(folder)):
            query.save(query.CATALOG / 'shows.json', {uid: {'feedUrl': url} for uid, url in feeds.items()})
            old = query.snapshot_path(0, '', '62581')
            query.save(old, dict(updated=time.time(), rows=[cached]))
            def fetch(url):
                if url == feeds['84431']:
                    return xml
                raise OSError('offline')

            result = []
            with patch.object(query, 'read', side_effect=fetch):
                query.stream({'recent': True, 'force': True, 'ids': list(feeds)}, result.append)
            self.assertEqual([r['name'] for r in result[0]['rows']], ['Cached issue'])
            self.assertEqual([r['name'] for r in result[1]['rows']], ['Later issue', 'Morning issue', 'Cached issue'])
            self.assertEqual(result[1]['rows'][0]['kind'], 'video')
            self.assertTrue(result[-1]['failed'])
            old.unlink()
            fresh = []
            with patch.object(query, 'read', side_effect=AssertionError('scoped cache used the network')):
                query.stream({'recent': True, 'ids': ['84431']}, fresh.append)
            self.assertEqual([r['name'] for r in fresh[-1]['rows']], ['Later issue', 'Morning issue'])


if __name__ == '__main__':
    unittest.main()
