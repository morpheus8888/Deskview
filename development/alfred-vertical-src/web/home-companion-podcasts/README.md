# Native Italian podcasts

Music and Podcast are compiled Slint components. Podcast has **All**, **Favorites
(count)**, **Latest episodes**, **Topics** and **RSS video**. Favorites shows the saved programmes.
Latest episodes merges dated RSS and YouTube Music Free episodes from favorites and lists up
to 10, 24 (default) or 40 in descending publication time, six per page. Each row shows the episode,
programme, cover, release date and duration when available. Tap the episode to
play it, or **Video** for a compatible video enclosure. While a podcast is
playing, touch or drag the position bar. Use either **−15 s** or **+15 s** for
short jumps. Double-tap the left or right half of the playing episode title
for audio, or the left or right half of the picture for video. The elapsed time
and duration sit above the track. During a seek, the bar holds the requested
position and shows progress until the player confirms it. Search filters the episodes already loaded. Selecting a topic returns to All.

**RSS video** brings automatic discovery and manually saved video feeds into one
shelf. Opening it starts a search in Alfred's configured language. The worker
consults the enabled search catalogues. Apple Podcasts, Podcast Index and
gPodder are queried with localized terms, enabled OPML collections contribute
their feeds, and Sepia Search searches PeerTube channels and recently published
videos. It starts with videos tagged as podcasts in the configured language.
Media validation runs independently of slower catalogue lookups, with priority
for language-tagged PeerTube results. PeerTube results resolve to the publisher's documented podcast RSS
endpoint. The built-in catalogues work without an extra account or API key. Language can come from RSS `<language>`, `xml:lang`,
or Podcasting 2.0 video alternatives. The canonical namespace and the legacy
namespace emitted by PeerTube are supported. If the RSS has no language
declaration, explicitly language-tagged episodes returned by PeerTube can
qualify the source. The storefront alone never determines the language.

The automatic shelf ranks feeds by the newest verified video published in the
past 365 days. Title search can also return archives, including cached matches.
Manually selected feeds appear after verification whatever their age or language.
The bundled UI offers Italian and English. The worker accepts other language
tags as the application adds locales.

A result needs a direct MP4, M4V or QuickTime enclosure, including supported
Podcasting 2.0 alternatives or full-length Media RSS entries. The worker checks
up to four recent videos per feed with 4 KiB range requests and emits results
as they are verified. Feeds are deduplicated by URL and RSS podcast GUID when
available. Each scan is bounded, with a saved queue for unfinished work and retries after
temporary publisher or directory failures. The first shelf page resumes checks
while it is visible, with provider lookups normally refreshed after 15 minutes.
Completed checks are reused during that interval. Video enclosures already
identified while browsing the general catalogue can also enter the media check.
The general video shelf has a cache separate from title searches and episode
pages. It is scoped to enabled sources and language. Upgrading recovers earlier
verified results when both Apple and PeerTube remain enabled. Verified rows
remain available in the recent catalogue through partial responses and outages.
Saved feeds stay separate from public discovery.
A fresh offline installation shows discovery as unavailable. Coverage depends
on the public indexes, with a finite candidate budget. An independently
published, unindexed RSS feed remains available through **Add feed**.

Use **Add feed** on the shelf to open the same **Settings → Podcast** form in video
mode. The worker checks the RSS and a playable container before saving. An audio-only
feed gets an explicit rejection before it is added. Saved audio feeds remain usable
in Favorites and are managed in Settings.

## Shelf and show pages

Shelf tiles show a small cached cover, title, latest known RSS episode date and a heart.
RSS video tiles show the latest verified video date.
They do not repeat a microphone/category label or publisher description. A missing image
uses the title initial; missing dates are explicit rather than fabricated. The latest
date is the maximum valid publication date in the RSS, independent of feed ordering.

Opening a show displays its cover/title, **By…**, and a description excerpt. Information
opens the bounded full description with fixed Up/Down/Close touch controls. The heart
works on both the shelf and the selected show. Episode rows show title and a second line
with localized date and human-readable hours/minutes. Raw RFC dates, numeric seconds,
IDs and time-zone suffixes are never displayed. A missing duration is stated explicitly.

Artwork uses directory metadata and publisher RSS. The general shelf checks up
to 200 candidates from each search API and up to 500 candidates across sources.
RSS language determines eligibility for Italian or English. With **All**, feeds
with any language or an unspecified language are eligible. The initial shelves
show a selection. Apple's topic filters use Apple's catalogue. The existing native radio,
Now playing and voice reflexes, plus More → Voice commands, are preserved. Podcast
navigation opens no Music Assistant web page, HA Ingress iframe or additional browser.

In **Podcast → All**, a title search also includes results from
**YouTube Music (Free)** on the connected Music Assistant server. The existing
Home Assistant login and selected Music Assistant integration scope the search.
The returned provider name labels each matching programme. The general RSS
shelf, the video catalogue and RSS language filters continue to use their
own sources. Topic and Favorites searches remain scoped to those views.

Selecting a YouTube Music result on Home Assistant OS opens the programme's
episode list through the selected Music Assistant app's authenticated API,
where permitted. Alfred shows cover artwork, publisher, description, episode
length and any release date that the provider supplies. Covers use the bounded
local image cache. If the API is unavailable, Alfred offers to ask the existing
Music Assistant integration for the latest episode.

Music Assistant streams the audio to the configured player. The programme
shows **Audio only** and uses Alfred's playback selector and native timeline,
including seeking where supported. The anonymous provider supplies audio. The **Experimental YouTube video**
switch in Music Assistant settings enables a separate **Video** action on
identifiable YouTube episodes. Alfred resolves the exact episode only when
Video is tapped and accepts a range-readable progressive H.264/AAC MP4.
It uses the native player and timeline. If a stream is unavailable, the
episode continues to offer audio via Music Assistant. Public RSS video
enclosures continue to work through the same native video player.

The player shows when the extractor is looking for a compatible video,
when Alfred checks the MP4 byte range and when the native player is waiting
for the first frame. A search still running after 12 seconds shows a slower
response notice. The extractor has up to 30 seconds and the resolver has
up to 35 seconds including the MP4 check. The native player has a separate
12-second wait for the first frame after opening. You can go back at any point to
cancel the attempt or retry from the player after a failure. The journal
distinguishes extraction timeouts, unavailable formats, HTTP errors and
connection failures without logging stream URLs.

The ARM64 ThinkSmart View check opened a public episode from Favorites,
showed the slow-search notice and each subsequent phase, then rendered
video and sent PCM to the mixer. Back during a second search stopped the
resolver and its child processes. Synthetic profiles with unrelated episode
IDs cover both languages, the attempt deadline and retry. The native
headless preview also checks Back during loading and Retry after a failure.

The optional ARM64 install bundle can include the pinned yt-dlp 2026.11.23
zipapp and QuickJS-NG 0.18.0 together with the native podcast video helper.
These add about 5.4 MiB. Use the installer packager's `--youtube-video-tools`
with those files named `yt-dlp` and `qjs`. The same bundle can include the
official Node.js 22.23.1 Linux ARM64 binary and license as `node` and
`node.LICENSE`. Node is preferred when included and adds 117 MiB. QuickJS
alone can exceed the video deadline on this device. The experiment defaults
to off. Format availability can vary by episode and network. Wider playback
verification across episodes and independent installations is pending. The
late-start recovery still needs a real-device test with a delayed Music
Assistant response.

The heart in the search card and programme page adds or removes the show in
**Favorites**. YouTube Music favorites and their metadata survive a reboot for
the same Home Assistant account and Music Assistant server. RSS favorites keep
their device profile scope. **Latest releases** reads episodes from the
saved YouTube Music Free shows on that account and Music Assistant server.
It uses valid provider release dates, or the matching video's public YouTube
watch-page publication metadata when the provider has no date. It never uses
a view count, an upload date or the time Alfred found the episode. It orders
verified timestamps together with RSS releases and matches the saved 10, 24
or 40 episode limit. An exact date without a time sorts from midnight UTC.
Undated and future episodes remain available inside their show.
The YouTube Music Free provider omits reliable publication dates, so its
episodes are excluded from this chronological list. Open a saved YouTube Music
show to see its episode list. YouTube Music titles enter Alfred via search.
Country-specific charts are supplied by the RSS catalogues. Automatic imports
by country from YouTube Music and playback from Spotify links are unavailable.
See [Music Assistant settings](../../docs/settings-and-diagnostics.md) for
provider availability and optional Lenovo-side SSH recovery.

## Setup, favorites and account scope

**Settings → Podcast** has three permanent tabs.

- **RSS feeds** adds or removes a public podcast feed.
- **Catalogues** lists Apple Podcasts (charts, topics, title search and video),
  [Podcast Index](https://github.com/Podcastindex-org/docs-api) (title search and
  video), [gPodder](https://github.com/gpodder/mygpo) (top list, title search and
  video), and PeerTube's Sepia Search (video). All four start enabled. If only
  Podcast Index is enabled, enter a title to populate the general shelf.
- **Preferences** sets the general catalogue language (Italian by default,
  English or all), the maximum number in Latest episodes (24 by default,
  also 10 and 40), and the audio output. Automatic video discovery continues
  to follow Alfred's interface language.

To add a whole catalogue, open **Catalogues → Add catalogue** and choose its
format.

- **OPML** accepts the public HTTP(S) URL of an OPML document with RSS addresses
  in `outline@xmlUrl`. Nested groups are supported. The document title, when
  supplied, appears in Settings. Up to 500 entries per document can be searched
  by title. Alfred refreshes the document on subsequent discovery requests after
  the cache interval.
- **gPodder API** accepts a public HTTP(S) base URL, optionally including a path.
  The server must expose both `/search.json?q=…` and `/toplist/100.json` relative
  to that base and return gPodder directory JSON with a title and feed URL.
  Servers that only implement gPodder subscription synchronization do not
  meet these requirements.

Alfred checks the URL and format before saving. Empty valid catalogues can be
saved. Authentication failures, invalid formats and network failures have
separate messages. Custom catalogues support ordinary public web ports and
unauthenticated requests. Arbitrary search APIs, local/loopback hosts and
credentialed directories are outside this interface. A profile can have eight
custom catalogues. Each can be disabled or removed in Settings. Adding a
catalogue makes its programmes discoverable without subscribing to them.

Title queries are sent to enabled search APIs. OPML lists are downloaded and
searched locally. Enabled results are merged by normalized feed URL. General
browsing shows a persistent cache as soon as the shelf opens, then appends new
verified results in the background. Verified titles keep their order and
remain available across restarts, progress timeouts, temporary outages, and
empty directory responses. The first upgrade also reuses verified Apple
results for the selected language when Apple is enabled. Changing the
language or enabled sources opens that selection's own cache.

The general shelf uses a separate cache from title searches and episode pages.
Alfred retains up to 16 catalogue and language configurations, with up to 500
verified results and 500 recent feed checks per configuration. Incomplete scans
resume on the visible first page after 30 seconds. The worker reuses completed
language checks when resuming a scan. Turning off every catalogue yields an
explicit empty state. Favorites, single RSS feeds and their episodes stay
available. Video checks continue for manually saved feeds when automatic
discovery is disabled. Directory choices, URLs, language and episode limits
are saved in the device profile's `settings.toml` under `podcast_discovery`.
An upgrade starts with the defaults unless the profile saved choices already.
Changing or reconnecting a Home Assistant account does not change these public
discovery preferences. Separate device state directories have separate settings.

Open **Settings → Podcast → Sources** and enter a public publisher RSS URL. The same
**Add feed** button accepts audio, video, or mixed RSS. The touch keyboard has
an HTTPS shortcut and a symbols layout for query parameters. A valid feed
is added to Favorites when that list has room. Verified video sources also
appear in **Podcast → RSS video**. The heart controls inclusion in Favorites and Latest episodes.
Use **Settings → Podcast** to remove a saved feed and its favorite in one
operation. At most 32 manually added feeds are stored in the device profile
with the library. An empty profile starts with no selected feeds.

Direct addresses work independently of the search directory, a Music Assistant
connection or a Home Assistant account. Feed validation takes place in a
bounded background worker. Invalid URLs and malformed RSS, denied requests,
network errors and duplicate URLs are reported in Settings. A feed can be
saved before its first playable episode. A saved feed stays listed when its
host goes offline. Cached episodes remain viewable when available. Changing
the Home Assistant account leaves the device-profile sources in place.

The default output for public RSS audio is **This device**. The optional native
helper plays the enclosure directly through Alfred's mixer, without a Home
Assistant login. **Settings → Podcast → Preferences → Audio output** can instead select
the installation's Music Assistant player. The output preference is local to
the device profile. The Music Assistant entity and its access remain part of
the existing Home Assistant setup. Without the paired helper, Alfred uses the
configured Music Assistant output for audio and Settings reports that local
audio is unavailable. Playback on either route needs a reachable source.

Video playback requires the native helper and compatible direct media. A
publisher can put audio and video in one item using a supported alternate
enclosure, or offer separate RSS feeds which can be added individually.
Generated PeerTube MP4 downloads can resolve to a public on-demand MP4 or a
verified static PeerTube playlist. See the [native video requirements](../home-companion-podcast-video/README.md).
Generic HLS feeds, live streams, and video pages are outside the import interface. The app supports public HTTP(S) RSS with normal web ports;
private/authenticated feeds and Atom feeds are outside the import interface.

The audio catalogue and the saved views require no extra server, login, API key or runtime package. Configure/link the existing
musical integration/player through the existing Music settings and HA setup flow. Fresh
profiles start with Favorites (0), an empty metadata cache, online discovery and useful
empty/offline states. A disabled/unconfigured musical integration keeps its existing
setup/receiver behavior for the Music Assistant route.

On a new ThinkSmart View, link your Home Assistant in **Settings → Home
Assistant**, enable the receiver in **Settings → Music Assistant**, and make
that receiver available in Music Assistant on your server. The installer
matches the local receiver by its device identity. When no player or more than
one candidate matches, setup stays incomplete until your server has a unique
match. Add your own public feed from **Settings → Podcast**. A changed Home
Assistant server requires linking to that server and configuring its receiver.

Favorites belong to the **device profile**, not an HA-owned library. They contain only
public podcast IDs and bounded metadata in `podcast-favorites.json` under the configured
application state directory. Different device/OS profiles and state directories are
isolated. Changing the linked HA account does not erase the device's public favorites or
copy credentials into them. This is deliberately not cross-device/HA library sync.

Up to 1,000 shows are supported (8 MiB file limit), with all pages reachable. Writes are
atomic and fsynced; a failed write rolls back the heart state and reports failure. An
invalid/unknown saved format is reported and never silently overwritten. Favorites keep
enough metadata to remain browsable without a directory request and survive restart;
refreshes update saved metadata without changing membership. Audio still needs a network.

## Audio playback position

The Podcast shelf shows position controls below the episode list for the active
podcast. When using the device speaker, Alfred sends seeks directly to the
decoder. While waiting for fresh audio the cursor stays at the selected
position. A paused seek confirms fresh preroll and stays paused. A transient
decoder or network failure during a seek gets one new connection at the
selected position. When the source or format cannot seek, the seek controls
are disabled. Local audio continues when returning to Home or browsing a
different show. Selecting another episode replaces it.

For the optional Music Assistant output, the selected entity needs to expose
`MediaPlayerEntityFeature.SEEK` and a position for the current episode. Its
reported duration enables the position bar. While playing, the timeline advances
from Home Assistant's position timestamp and refreshes with each player poll.
The same position can be changed
while paused if the player supports it. When the transport or source lacks
seeking, the controls are disabled and the shelf explains why. An unconfigured
or unavailable player retains the existing setup and retry path.

Before sending `media_player.media_seek`, the worker rechecks the configured
entity and verifies that it still reports the same media ID. A player that
reports a podcast or episode type can expose the controls after reconnect.
For generic URL playback, selecting the episode in Alfred also identifies the
active media as a podcast for the current session. The controls follow the
current player and hold no additional preferences across profiles or accounts.
See the [Home Assistant seek action](https://www.home-assistant.io/actions/media_player.media_seek/).

If Music Assistant rejects the request or fails to confirm the new position,
the shelf shows a seek error. **Resume on Lenovo** is available for a public
audio RSS episode selected in Alfred while the optional native helper is
installed. Alfred matches the enclosure URL against the receiver's media ID,
including Music Assistant's built-in URL tracks. It checks the account and
the receiver again at handoff. If the selected episode is still playing,
Alfred requests pause and checks that it has taken effect before opening
the local player. A denied or unavailable receiver reports a failed transfer
and lets the user retry. Changing accounts or replacing the episode clears
the offer. The recovery is session-only.
The local player opens at the requested position and uses master volume.
Future episodes still use the configured Music Assistant player. If the
publisher or decoder cannot seek, the local player reports the failure.
A missing helper, an unrecognized media ID, an episode opened outside
Alfred, or a nonpublic stream leaves the normal seek error.
The [native helper requirements](../home-companion-podcast-video/README.md)
describe supported local audio sources.

## Responsiveness and limits

A local metadata page is emitted before networking. Covers and richer metadata load in
the existing discovery worker, independently of drawing and playback. Superseded work is
cancelled; generations protect the current shelf. The body owns at most eight visible rows and
preserves an unchanged row model during player polling, including pointer-down/up.

Artwork cache is bounded to 256 files / 16 MiB; downloads are bounded to 256 KiB JPEG/PNG.
The UI accepts only the cache's local paths, rejects dimensions above 1,024 px, limits
decoder allocation to 8 MiB and thumbnails to 128 px. Up to 24 decoded thumbnails are
retained (about 1.5 MiB RGBA). No UI-thread HTTP, remote scrolling, blur or background
animation is introduced. Evicted/missing/unsupported artwork uses a placeholder.

The index holds at most 2,000 verified shows. Query/episode snapshots retain their 64-file
and 16 MiB limits; raw discovery cache has its own 16 MiB bound. Episodes normalize up to
1,000 entries from a bounded 4 MiB RSS; descriptions are plain text up to 2,400 characters.
Metadata freshness is one hour and episode snapshots fifteen minutes. New publishers and
searches depend on the network; cached pages remain usable offline. Cache is under
`$XDG_CACHE_HOME` or the service user's home `.cache`, isolated by OS user, and contains
no HA credential/session material. Browsing uses short byte-range requests for
media metadata.

## Audio duration

The episode page and Latest episodes share the same per-URL duration cache.
RSS duration is used first. With missing metadata, a background probe reads a
bounded 128 KiB MP3 prefix. Xing or VBRI frame counts and ID3 TLEN supply measured
durations when present. For a run of consistent MPEG frames, the bitrate and HTTP
file size supply an explicitly approximate duration. An ID3 tag extending beyond
the first range permits a second, equally bounded range at the start of audio.
The workers share a seven-second time budget. The UI shows calculation progress
per episode while an active probe is pending. An unreadable format or publisher
still produces an unavailable duration after the check finishes.

The cache holds up to 256 entries shared between the two views and survives a
restart. Failed probes are retried after five minutes. Prior cached failures
from the previous probing implementation are upgraded automatically. A reliable
duration already published in a feed takes precedence over any estimate. The
length attribute from RSS is a file-size hint and may be a placeholder. Estimates
use the HTTP representation's size.

## Verification

Catalogue tests use two unrelated synthetic profiles. They exercise OPML and
gPodder setup, duplicate feed URLs across built-in and custom directories,
filtering, disabled sources, empty catalogues, denied requests, cached results
during provider outages, and persistence and isolation after restart.
The `podcast-catalogues` native preview checks the permanent Settings entry and
catalogue, keyboard and preference actions. Separate online worker runs with
Apple disabled returned publisher RSS results from Podcast Index and gPodder.
Two catalogue-cache regression fixtures reproduce a four-row partial response,
verify that existing pages stay readable and ordered, and check that repeat
refreshes skip RSS language probes already completed. Video regression
fixtures cover the upgrade from unscoped and scoped caches, saved video
preferences, and reuse of completed checks and cached video enclosures.

Run `python3 -m unittest discover -s web/home-companion-podcasts -v`. Synthetic tests cover
RSS language/URLs/XML bounds, max publication date, date/duration normalization, local
cache, offline behavior and the favorite subset avoiding global discovery. Rust tests
cover all 19 favorites across three pages after a previous search/topic, removal,
restart persistence, two unrelated profiles, corrupt/failed storage and stale replies.
Native output tests use two fresh, unrelated device profiles with different
feed and enclosure IDs. They cover the default without a Music Assistant link,
remote output selection and persistence after reopening Settings, missing
helper, incompatible episode types and profile isolation. The native audio
preview verifies the same slider, buttons and double-tap areas as the Music
Assistant output. Settings has a touch preview for the output choice.

The Music Assistant recovery integration test uses two ephemeral Home Assistant servers
with unrelated entities, enclosures and device profiles. It checks failed
seeks, confirmed pause and local resume, a denied pause followed by retry,
an episode replacement, token refresh, an account change on the same server
with the same media ID, refusal to reuse the old server's link, and reopen
without a stale recovery. Public feed favorites survive the account change
and reopen within their own device profile.

The native `podcast_preview` example renders All, Favorites, the populated and empty latest-episode list, show detail and video controls; touches cover
all eight tiles across a player update, the separate heart hit area, the Favorites button,
topics and existing Home/player navigation. Public downloaded artwork can be supplied in
an external preview data file; no device identifiers or credentials enter reusable source.

The `podcast-videos` preview checks the RSS video tab, a catalogue tile and the
Add feed round trip. Discovery tests use unrelated saved feed IDs and separate
locale caches. They cover the legacy namespace, results beyond the first dozen
candidates, publisher outages and recovery from a saved queue, chronological
ranking by actual video, and archives accessible through title search. Public
provider results and availability vary over time.

The latest-episode worker reads the same episode snapshots as the individual
programme pages. It shows cached results first, refreshes snapshots older than
15 minutes, checks up to six publishers at a time and bounds the whole RSS
refresh to 15 seconds plus local processing. The **Refresh** button checks
publishers immediately. The merged cache belongs to the OS profile and is
reused only for the same favorite IDs. Changing the episode limit reuses these
cached results. Existing preferences of 20 episodes open with the new default
of 24. Changing the favorites automatically
changes which feeds are included. Failed feeds retain any cached episodes and
produce a partial-results status. The list excludes episodes with no usable
publication date or a future date. Earlier cached dates have day precision
until refreshed. The shared snapshot and artwork size limits still apply.

Tests use two unrelated profiles and arbitrary IDs. They exercise a fresh empty
profile, the 24-episode limit across all favorites, publication timestamps with
different offsets, duplicate enclosures, cached/offline responses, a partial
refresh, paging, direct playback and profile isolation, Podcasting 2.0 and Media RSS video alternatives, movie
prefix checks, persistent duration reuse and older failed-cache recovery.

See [native video setup and compatibility](../home-companion-podcast-video/README.md)
for the optional video formats, installation and playback behavior.

## Portability requirements for additional source providers

Design video discovery for a fresh device profile with an empty Favorites list. Use
documented feed formats or supported provider APIs so another installation can use
any compatible source through the same flow. If users need to choose a feed, channel
or playlist, expose and save that choice in Podcast Settings with the scope of the
associated library. Any public sources used in examples or tests are optional sample
data. The feature must also work when those sources are absent.

Before release, verify fresh setup and unrelated profiles with different feeds and
episode IDs. Check an unreachable source and an episode with no confirmed video.
Where audio is available, it must remain playable. Document the supported playback
formats, setup steps and limitations for each provider.

The latest-release query displays RSS results while Music Assistant and YouTube
are checked in parallel. Each refresh checks the newest candidates from the
saved YouTube shows in rotation, with a budget of up to 80 candidates and a
bounded network timeout. Public video dates are cached by video ID. Favorites
and assembled YouTube rows are private to the linked account and server.
An unavailable provider or interrupted request keeps the RSS list visible and
uses already verified results from the same open account when possible. The
phone/video playback option is independent of these metadata requests.
