# Native podcast video

Open **Podcast → RSS video** to discover programmes that publish a direct video
in RSS. Episodes in any shelf can show a **Video** action for a supported RSS
enclosure, Podcasting 2.0 alternate enclosure or Media RSS full-length file.
Tap the episode to play the audio when both versions exist. For a video-only
episode, tapping the row also opens the video player. Native playback requires
a public direct movie URL. A publisher can keep its video in its own web player
while syndicating audio in RSS. In that case the episode stays audio in the
native catalogue.

## Setup and compatibility

The optional helper requires a Linux GPU renderer, an H.264 V4L2 decoder exposing
NV12 DMA-BUF, GStreamer 1.26 or later with `unixfdsink` and its
`wait-for-connection` property, HTTP support, and the codec plugins required by
the file. The supported route is seekable HTTP(S) MP4 with H.264 and a decodable
audio track such as AAC. RSS MP4, M4V and QuickTime links can be offered, with
actual playback dependent on the contained streams and target codecs.
When a PeerTube enclosure is a generated download, the worker looks up the same
episode ID using the [public PeerTube video API](https://docs.joinpeertube.org/api-rest-reference/api/operations/getvideos.html).
It prefers a compatible progressive MP4 and can use the publisher's finite H.264/AAC
HLS representation with byte-range segments, including separate audio. This mode
requires GStreamer's `hlsdemux2`, `aacparse` and `avdec_aac` plugins. The worker
relays only validated ranges of the published MP4 files through a session-local
loopback port. Reopening the episode resolves its file URLs again. Generic HLS,
live streams and encrypted or authenticated playlists remain unsupported.
A missing
helper or software renderer shows an unavailable state. Playback or seek errors
can be retried from the player. The audio catalogue and latest-episode list remain
available on installations without the optional helper.

1. In this directory, run `make` on the target or build with `CC` and pkg-config
   paths for its SDK. The build uses headers for `gstreamer-video-1.0` and
   `gio-unix-2.0`.
2. Run `./home-companion-podcast-video --check` on the target as the service user.
   This checks installed elements and the unixfd property. Verify a compatible
   file with sound on the actual target to exercise the GPU and audio path.
3. Install the helper executable next to the body from the same source revision,
   then restart `home-companion`. The helper and body share a seek protocol.
   For a new ThinkSmart installer payload, pass the target executable as
   `--podcast-video-helper /path/to/home-companion-podcast-video` to
   `scripts/prepare-local.py`. Both the image customizer and the application
   installer copy it from `app/opt` if present.

There is no additional account, API key or Home Assistant setting. The public
episode URL is resolved in a bounded background worker. Back and Stop cancel
loading, release the decoder and close any loopback relay. Startup is bounded.
RSS video gets one fresh attempt after a transient startup failure.
The experimental YouTube path shows its [startup phases and retry](../home-companion-podcasts/README.md)
in the player. The player gives a source, format, decoder or missing-frame status
and offers a retry. The helper outputs PCM to the
existing audio mixer and uses the same master volume as the body.

The full-screen player stays open during loading, playback, pause, at the end
of an episode and when it shows an error. The desk inactivity timer also
leaves the full-screen music player, RetroDeck and mirroring open.

Use **Home** in the podcast player to keep listening. The compact Home player
shows the episode and progress when the source reports a duration. Touch the
card or its up chevron to return to video at the current position. Use **Back**
to close the episode and return to the catalog, or the **×** control to stop
and release the decoder while keeping the player's page available for replay.
End of the episode leaves a replay action. A failed handoff leaves a retry
action from the last reported position for a seekable source.

Conversations, alarm or timer ringing, and full-screen reminders temporarily
pause playback. The current mode and manual pause are preserved. Screen
mirroring temporarily parks the video decoder while it covers the podcast.
The return to the video waits for the native Frigate preview decoder to
finish releasing its resources. When an episode is minimized, its audio
pipeline leaves the video decoder available for the preview.

The video and audio-only modes use the same resolved MP4 or relayed PeerTube
HLS source. An audible track and working seeking are required to resume
from a nonzero position. Transition errors remain visible on the selected
player. Install or roll back the body and native helper together.

## Seeking

Touch or drag the bar to select a position. Use **−15 s** and **+15 s**, or
double-tap the left and right halves of the picture. The position controls
reflect the active transport's seek capability. The slider also requires a
known duration.

The elapsed time and total duration are above the track. While the decoder
restarts, the cursor stays at the requested time and the bar shows that the
seek is in progress. The player resumes timing once the helper confirms the
new position, or displays a failure after the bounded wait.

The embedded V4L2 decoder can stall when a seek flushes a running pipeline.
For each seek the helper releases the old pipeline and seeks at the MP4 demuxer
before the fresh decoder receives its first encoded frame. The GPU frame
connection reopens automatically. The body aborts pre-seek mixer output and
waits for the helper to acknowledge the new pipeline before routing PCM again.
Playback resumes or remains paused according to the previous player state.
For supported PeerTube playlists, decoding starts from a preceding keyframe and
the output is clipped to the selected time.

For target verification, check the player after each forward and backward seek.
The control socket's `podcast_video` state reports the seek sequence,
`rendered_frames` and `pcm_bytes` queued to the mixer. Both counters should
increase continuously while a compatible fixture plays after each seek.
On the ThinkSmart View, three seek tests with a public H.264/AAC MP4 each
rendered at least 50 more frames and supplied at least 390,656 further PCM
bytes after the new position. The test covered forward, backward and paused
seek followed by resume. It also exercised decoder release on exit and EOF,
recovery from a missing URL, and screenshots during playback. The checks
measure the stream delivered to the mixer and the frames accepted by the
native UI.

## Native podcast audio

The same optional helper plays public RSS audio through the device mixer
from the episode list by default. It also accepts a target position during
recovery. Start with `./home-companion-podcast-video --check-audio` on the
target to verify the common GStreamer elements. Each source must use a
decodable audio codec with the installed plugins. The position bar requires
a known duration and a seekable HTTP(S) file. Streams without random access
can play with the seek controls disabled. Audio has no V4L2 or GPU requirement
and shares the existing master volume. Authenticated sources remain outside
the public RSS playback interface.

For audio, a flushing seek discards the previous segment. The sink accepts
progress after the flush, the new segment and its first decoded samples.
A paused seek confirms new preroll, and PCM reaches the mixer again when
playback resumes. A failed or timed-out seek retries once by opening the
same source at the requested position. Video retains its independent decoder
path and the same helper protocol.

The helper takes a private Unix frame socket argument. Its first stdin line is
the resolved HTTP(S) media URL, `HLS <loopback playlist URL>` for a verified
PeerTube relay, or `AUDIO <absolute-seconds> <public audio URL>` for local audio
recovery. Subsequent commands are PLAY, PAUSE,
SEEK <absolute-seconds>, DELAY <milliseconds> and QUIT. Stdout is stereo 48 kHz
S16LE PCM, and stderr lines prefixed with HC_VIDEO report JSON status.
