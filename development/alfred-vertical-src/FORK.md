# Alfred Vertical

A local fork of home-companion v0.1.0 (`804383abb3e85d54bbb78584ac6f56e29bb312d1`), including the local stability and dashboard readiness fixes already present in the source checkout. The original checkout is independent of this fork.

## Behavior

The default home is the native Frigate Birdseye client. Closing HA, using its Home gesture/button or reaching its existing idle timeout returns to this client beneath the clock and actions.


- 800×1280 portrait interface with the existing theme, clock, date/weather, HA, Talk and More actions.
- The character artwork is absent, including the small faces in overlays. Pose images and animation sheets are not decoded. Character metadata, wake/stop words, phrases, speech, local commands and sounds remain available.
- HA opens in an 800×600 panel starting at y=680, below the permanent home controls. Opening it no longer scales, dims or hides the home header.
- Touches in the header stay with the native interface. Dashboard touches use panel-local coordinates, including drags across the header boundary, edge gestures and the movable home button.
- More opens the original native pages and closes the dashboard. Talking shows the existing conversation bar over the dashboard. Timers, reminders and long answers keep their original priority and return behavior.
- The top curtain opens from the physical top edge both on home and above HA. The curtain ends below its controls and leaves the camera stream running underneath. Volume, brightness, Auto, connectivity and audio controls remain native; swipe-up, Close and outside taps dismiss the curtain.
- Native settings, history, music, timers, alarms, reminders, shopping, setup, AirPlay and mirroring remain in the fork. Their content column is centred and their action band stays inside the portrait display.
- Auto rotation targets portrait. Explicit rotation settings remain supported. No running device configuration is changed by creating this fork.

## Build

No new Rust dependencies or runtime packages on the existing Lenovo installation. The small camera helper links the GStreamer/video/GLib libraries already used by AirPlay. It selects `v4l2h264dec` explicitly, exports dma-bufs through `unixfdsink`, advertises `GstVideoMeta` to avoid CPU copies, and reuses the body's existing GPU video importer. It never starts a software decoder or a video browser.

The video process stops while HA, another native page, a conversation, night mode or mirroring owns the screen. The partial top curtain keeps the same video process and stream running. Reconnection backs off to 32 seconds; the UI imports at most 15 frames per second by default and always drops obsolete frames. HA preloading is disabled and its helper is frozen after three hidden seconds.

Build the body, camera helper and web helper together: an existing landscape helper must be restarted at the new dimensions.

```sh
cargo test -p home-companion --no-default-features --features fbdev --lib
cargo test -p home-companion --no-default-features --features fbdev --tests
cargo build --release --target aarch64-unknown-linux-gnu -p home-companion --no-default-features --features fbdev,gpu
make -C web/home-companion-web
make -C web/home-companion-camera
node --test web/home-companion-web/ready-script.test.cjs
```

The helper defaults to 800×600. The packaged service also passes `--width 800 --height 600` explicitly. Keep the existing configuration, credentials and dashboard path when installing. Keep `ui.rotation="auto"` for the normal portrait panel; an external `SLINT_KMS_ROTATION` override takes precedence.

Set `ALFRED_VERTICAL_SCREENSHOTS` to a writable directory when running library tests to export headless screenshots of home, HA loading/offline/listening, More, settings and the top curtain both on home and over HA. These previews use the real native layout; they do not connect to a live Home Assistant installation.

This fork does not create a remote GitHub repository or install itself on a running device.

## Camera configuration

Keep the real RTSP URL outside the repository, in a file readable by the body, such as `/etc/home-companion/camera-url` (mode 0600, owned by the service user). It contains one line, for example `rtsp://frigate.example:8554/birdseye`.

```toml
[camera]
enabled = true
url_file = "/etc/home-companion/camera-url"
latency_ms = 120
max_fps = 15
```

Place `home-companion-camera` next to the body binary, or set `camera.helper` explicitly. The URL is passed on stdin rather than in process arguments. Runtime errors never print it. Keep the existing HA dashboard path and credentials. The camera stream is video only so voice and existing music keep ownership of audio.

## Validation

- Headless UI checks exercise the real top-edge gesture on home and over HA, outside dismissal, the More button and camera visibility. A process lifecycle regression checks that opening the curtain preserves the helper PID, opening HA stops it and returning home starts it again. The HA idle timeout is advanced in a test and returns to camera home.
- Existing voice, Wyoming, reflex, timer and stop-word integration tests are retained.
- A separate ten-second decoder probe on the Lenovo received 55 hardware-decoded frames at 720×1280. Every buffer was NV12 with dma-buf memory and video metadata. First frame: 0.57 s; helper RSS: 36.05 MiB; CPU: 5.51% of one core. These figures measure the video helper, excluding the body's GPU compositing, and are not a prolonged stability test.
- Frigate's existing Birdseye composition, cameras and motion policy were not changed.

See `web/home-companion-camera/probe.py` for the bounded decoder measurement. The probe owns a private temporary socket and never connects to the active Alfred/web-helper socket or restarts a service.

The home header and standard curtain both occupy y=0..679. The camera/HA viewport is exactly 800×600 pixels at (0,680). The three actions are centred on the curtain columns (168,400,632); their band begins at y=524. Clock y=64, date/weather y=280.

## Squeezelite

The control curtain replaces the unsupported Bluetooth tile with Squeezelite. A yellow Ready tile means the receiver process is enabled; tapping stops or starts it and saves that choice across restarts. The existing Squeezelite executable feeds 48 kHz S16LE stereo PCM through stdout into the body mixer. It does not open ALSA, so voice and AirPlay keep a single speaker owner. Music is muted while a conversation or alarm owns the speaker; this does not pause the Music Assistant queue.

Optional `[squeezelite]` settings are `enabled`, `helper`, `server`, `name` and `mac`. Leave server and MAC empty for discovery and automatic identity, or keep installation-specific values in the private device configuration. Stop a standalone Squeezelite service when enabling the integrated receiver to avoid duplicate players and competing audio owners.

Device validation: Music Assistant discovered the integrated player; the user confirmed hearing an eight-second synthetic signal at 80% player volume. The curtain showed yellow Ready and off/on taps stopped and reconnected the receiver. The 190 body and integration tests passed, as did the web readiness script tests. These checks do not certify prolonged uptime.

Decoder shutdown runs outside the UI thread with a graceful TERM and a bounded kill fallback. GPU conversion finishes before returning decoder buffers, and textures, framebuffer and program are released when the stream stops. Visible 800×600 content is cropped from the decoder's padded 800×608 allocation.

## Motion and display settings

The onboard camera publishes only a 16×12 luminance grid comparison at 2 Hz through the local `thinksmart-motion` service. No image is stored or sent by movement monitoring. Its fresh state is consumed independently by the body and the existing ESPHome-compatible proxy, which exposes a standard motion binary sensor. Covered, stopped or stale capture is reported as unknown, rather than a false clear reading.

The curtain's Automatic power-off tile replaces HA connectivity. It enables display wake on movement and backlight-off after five minutes without movement or interaction. Touch and keys still wake the display; voice and alarms keep it awake while active. Settings → Screen stores the timeout (1–60 minutes), Automatic power-off and Dimming choices. Disabling Automatic power-off changes only screen automation; the motion sensor remains available to Home Assistant. The separate Dimming chip sits to the right of Auto: off keeps the selected active brightness instead of the original idle brightness. Auto and the explicit night limits remain independent. When the display is off, the hidden Birdseye decoder is stopped; a partial curtain over a lit display still keeps it running.

The first onboard-camera still and hardware-module checks were performed separately from the UI. The driver matches the installed kernel and honours the physical lens cover. The original boot DTB is retained in the installation's recovery directory.

A closed physical camera cover suspends automatic display power-off and makes its tile appear off with Camera covered status. An attempt to enable it reads the physical switch directly and shows a top-left arrow explaining how to uncover the camera. It cannot enable the camera in software. Movement detection remains independent of this display choice and honours the hardware cover. The More page remains full-screen and retains its Home Assistant connectivity tile and HA action. The HA action first returns to home, then opens the panel below the permanent header. Only the curtain connectivity tile is replaced by Automatic power-off.

Final validation includes the five-minute inactivity boundary, touch wake, idle dimming off/on, persisted timeout settings, the covered-camera enable interlock, and restored HA controls on More. Headless screenshots include the curtain, camera-cover guidance, screen settings and More. On-device ESPHome tests passed 17 checks and Home Assistant reported both detected and clear movement. A live quiet-scene five-minute timeout requires an uninterrupted quiet scene; repeated movement during observation correctly keeps renewing the deadline.

## Freeze diagnostics

The installed diagnostic build logs a UI event-loop heartbeat every five seconds, including page, phase, thread and backlight. The physical input reader logs press/release receipt without coordinates. The first video frame reports plane offsets, strides, memory spans and FD count. Persistent system health snapshots separately record thread waits and CPU counters. These are diagnostic signals, not an automatic restart policy.

A reported whole-screen/touch freeze remains unexplained. Previous-boot logs did not show OOM or a kernel panic; an RTSP read failure and decoder restart occurred near the end but do not establish causation. Independent software decode, a CPU inspection of the hardware NV12 buffer, and a separate EGL conversion all produced correct images. Corruption observed in a native screenshot remains under investigation in the shared graphics/presentation path. Do not claim prolonged stability from the passing controller tests.


## Native Music Assistant catalog

More always includes Music, even with no active AirPlay session. Music opens a native Slint catalog with radio, playlist, album, track and artist categories, eight items per page, a touch keyboard, playback controls and volume. Tapping an item replaces the selected player's queue with that item; album and playlist selections play the complete selection. The existing AirPlay now-playing screen remains available from its home card.

The catalog uses the existing Home Assistant authentication and official `music_assistant.get_library`, `music_assistant.search`, `music_assistant.play_media` and `media_player` actions. There are no additional Rust dependencies, browser instances, access tokens, library databases or album-art downloads. Library requests fetch nine records (eight plus a lookahead); searches fetch at most 100 records and display eight per page. Refine the search to narrow larger result sets. Playback metadata is polled every two seconds while a session is active or Music is open, and every five seconds otherwise. All network work runs on a dedicated worker with bounded request/event queues, bounded HTTP responses and timeouts. Replies to obsolete category requests are discarded.

Configure the existing Home Assistant player and Music Assistant integration entry in the private device configuration:

```toml
[music]
enabled = true
entity_id = "media_player.example_speaker"
config_entry_id = "YOUR_MUSIC_ASSISTANT_ENTRY_ID"
```

The integration entry is available from Home Assistant's config entries, and the entity must be a Music Assistant player. These are identifiers, not another credential. Authentication remains the body's QR-linked Home Assistant login or existing token file. An empty configuration shows a recoverable setup message. Offline requests never run on the screen/audio thread, and retrying a category reloads it.

## Hardware microphone interlock

The ThinkSmart privacy slider uses GPIO 86 and `SW_MICROPHONE_INSERT` (bit 4):
set means the microphone is physically available; clear means hardware muted.
The reader requires both this capability and `SW_CAMERA_LENS_COVER` (bit 9),
so a headset-jack switch cannot be mistaken for the privacy slider. The camera
cover does not affect microphone status. Unsupported devices retain the existing
software controls; a failed read retains the last observed hardware state.

The core reads the initial state, polls once per second and reads again before
Talk or a microphone tile action. A hardware block overrides wake-word, stop-word
and microphone streaming modes and ends an active listening session. The tile
shows a physical block instead of Listening; touching it or Talk opens a localized
guide pointing to the left edge above Volume +, roughly 3 cm below the top edge
(location confirmed by the user). Reopening closes the guide and restores the
existing software preference. The hardware state is never saved as a software mute.

Regression coverage includes switch polarity and headset exclusion, mode
interlocking, blocked Talk, unchanged saved preference, capture interruption and
the guide lifecycle. Headless screenshots include `mic-switch.png` and
`mic-control-blocked.png`. No camera, Birdseye, screen-timeout or unrelated
queued UI changes are part of this patch.


## Shared music playback, volume and connection checks

The existing AirPlay music view now presents both AirPlay and Music Assistant / Squeezelite sessions, including a compact Home card above the camera panel. The selected source is named explicitly. Transport actions, touch and voice use the active source. A newly playing source pauses the previous source; local mixer focus prevents simultaneous receivers from overlapping. Voice ducking remains independent of source focus.

Unified volume is opt-in with `[music] unified_volume = true` and `[squeezelite] managed_volume = true`. The latter requires the matching Squeezelite helper patch distributed in the local release. It bypasses the receiver's nonzero digital attenuation while retaining immediate digital mute. Alfred owns the sole master gain, including true zero mute; nonzero hardware gain uses the existing curve. Master changes coalesce into absolute Home Assistant volume updates, remote changes follow the same master path, and stale echoes are suppressed while a local change is in flight. The stock system Squeezelite executable is preserved. Enabling these options with an unpatched helper would reintroduce double attenuation; migrate paused at a conservative volume.

Selecting a catalog item shows a native animated loading panel with the selected item's name. Duplicate play requests are blocked during loading. Completion requires an accepted service request and a playing observation for the requested item or a changed session. Errors and a 45-second deadline expose Retry / Close controls instead of an indefinite spinner.

More also contains a separate Music Assistant connection tile. Its page reuses the Home Assistant check-row component. Checks use the existing login to verify Home Assistant access, available Music Assistant library services, a bounded one-item catalog read and the configured player. Local rows report the receiver's actual SlimProto connection and unified-volume availability. Grey means not checked, red means a failed check, and green means verified. Opening rechecks results older than 15 seconds; Check again explicitly refreshes all checks. A disabled installed receiver can be enabled from its row. These checks never start music or install a server.

Validation: 209 tests (195 library, 12 core integration, 2 wake thread), ARM64 release build, headless loading and connection-page captures, and native device validation recorded in the local release. Existing microphone privacy interlock changes are retained.

## Do Not Disturb

Open **Settings → Do not disturb** to choose 15 minutes, 1 hour (the default),
or No expiry. The duration applies to the next override from Control Center.
A tap changes the effective state. A second tap ends the override early. A
finite override uses the system clock and keeps its original deadline across
restarts. A fresh installation can use the quick control without a Home
Assistant account.

**Follow Home Assistant** is on by default when the optional HA source is
configured. The quick control can mute or re-enable automatic alerts during
the override. Home Assistant keeps updating its rule in the background.
At expiry or early cancellation, the current rule takes effect immediately
when following is enabled. With following disabled, expiry restores
automatic alerts. Only an explicit change to Follow Home Assistant changes
that preference. The ESPHome `dnd` command sets the requested effective
state for the selected duration if it differs from the underlying rule.
Requesting the underlying state clears a contrary override. Repeating the
active override does not extend it. The separate `dnd_follow` command sets
the following preference. The reported `dnd` field is the effective state.

### Optional Home Assistant setup

Link your own HA account in Settings or configure the existing long-lived token
file. Use Home Assistant's entity list to find the binary sensor that represents
your automatic announcement rule. With multiple candidates, explicitly choose
the binary sensor that means "silence automatic alerts" when on. In the body's
private configuration, typically `/etc/home-companion/home-companion.toml`, set
the source and a distinct, unused per-device report entity ID and restart the body.

```toml
[do_not_disturb]
source_entity = "binary_sensor.quiet_hours_example"
report_entity = "binary_sensor.desk_policy_example"
```

With no rule, omit the block and use the local quick control. The report is a
state written through HA's existing REST API. The account needs read access to
the source and permission to write the report state. Check both IDs when moving
to a different server. The body uses the configured plain HTTP endpoint and
existing authentication. It polls about every five seconds and posts changes
and freshness updates about every fifteen seconds. Large connection delays
can extend those intervals. In the absence of a manual override, an unknown,
missing or inaccessible source keeps automatic alerts quiet while following
is enabled. Settings shows connection progress and then the observed state.
Publication failures retry and the previous report ages out. An announcement dispatcher
can use the effective state and freshness timestamp. The report also exposes
`source_available`, `policy_available`, `follow_home_assistant` and
`manual_active`. No custom dispatcher is required for local operation.

Follow choices are saved per endpoint, configured source/report pair and
credential. Access-token refresh under the same QR link preserves the choice.
A new login or replacement token starts with the default for its scope. The
duration and local override are device preferences. On upgrade, an old
manual On is retained as an indefinite override, and an old manual Off
clears the override. Configured HA following starts enabled unless an explicit
preference has already been saved for the current scope.

The body silences automatic reminder cues and drains and acknowledges
unsolicited Wyoming announcements. Requested voice conversations, explicit
timers and alarms, music, screen brightness, standby and camera presentation
continue on their existing paths.

Verification covers expiry in both directions, reading the current HA state
after an override, cancellation, restart, legacy preferences, isolation
across two synthetic installations and authenticated HTTP against a fake HA.
The native headless test exercises real taps on the Settings entry, all three
durations, the Follow switch, the quick control and early cancellation.
It checks that both local and remote overrides preserve the following
preference and that DND leaves camera demand, brightness and standby
independent. Set `ALFRED_DND_SCREENSHOTS` to an existing output directory
to capture the settings, local override, HA-controlled, HA-unavailable and
screen settings views with the normal test suite. The offline test run passed
365 Rust tests with one existing surfaceless EGL test ignored.

## Native Frigate setup and diagnostics

Settings → Frigate configures the existing native camera client without editing the device config
or restarting the body. It accepts a complete RTSP/RTSPS stream, a hostname (Birdseye on 8554),
or a Frigate HTTP(S) address (only its host is used for the standard RTSP restream). A single
camera can be selected by entering its full stream URL. Home video, the maximum import rate
(5/10/15/30 fps) and the video buffer (80/120/300/600 ms) persist in the state directory's
`frigate.json`, atomically replaced with mode 0600. The existing helper, config file and URL file
are preserved. Saved preferences override the corresponding camera options on subsequent starts.

“Try connecting through Home Assistant” uses the body's existing login to read the device
registry and propose Frigate Birdseye addresses. Internal Frigate app hostnames are mapped to
the Home Assistant host, with the candidate identified as an app suggestion. This is discovery,
not proof of connectivity: the user explicitly selects a candidate, then checks or previews it.
No Home Assistant integration or Frigate settings are changed. The Frigate integration must
expose its devices; merely installing the app is not sufficient. Custom port mappings, RTSP
URL templates and authentication may require the manual URL. The RTSP port must be reachable
from the Lenovo, and Birdseye restream must already be enabled on the server. See the official
[restream documentation](https://docs.frigate.video/configuration/restream/) and
[Home Assistant integration documentation](https://docs.frigate.video/integrations/home-assistant/).

The QR opens a temporary local form on the existing Home Assistant link port (8124 by default).
It contains a random, five-minute capability rather than camera credentials. It works without
a Home Assistant login, requires the phone to reach the Lenovo on the local network, and closes
when leaving the page, after saving or on expiry. The same port cannot host the HA OAuth link
at the same time. Phone POSTs are bounded, checked for origin, and acknowledged only after a
successful preferences write. Native UI data masks user information and query tokens. The
local form uses HTTP like the existing HA linking transport; it is intended for a trusted LAN.

All network work runs outside the UI thread. “Check” performs a bounded RTSP DESCRIBE:
200 means the server recognizes the stream; 401/403 asks the user to verify authentication;
404 indicates a missing stream. This does not certify decoded video. The native player negotiates
RTSP credentials, and RTSPS is checked through Preview. Preview returns to the existing Home
video and uses the established decoder lifecycle, including its asynchronous shutdown guard.
There are no new Rust dependencies or persistent background listeners.

More → Frigate shows read-only diagnostics using the shared native checklist. Its tile
says Connected when confirmed, with compact setup/warning/failure/disabled states otherwise.
Address, RTSP and decoded video have separate observations. Check again and Preview remain
available; a Settings shortcut appears only while attention is needed. See
`docs/settings-and-diagnostics.md` for the state and navigation contract.

Validation uses synthetic device-registry records and local HTTP/RTSP fixtures, persisted-settings
checks, and the existing single-thread headless UI regression. `ALFRED_VERTICAL_SCREENSHOTS`
exports `frigate-settings.png`, `frigate-address.png`, `frigate-qr.png`, `frigate-discovery.png`
and `frigate-more.png`. These are native-layout previews, not live connectivity or physical-device
certification. Installation on the Lenovo requires the user's separate confirmation.

For complete review images, run `frigate_preview` once per view in a fresh process:

```sh
cargo run -p home-companion --no-default-features --features fbdev --example frigate_preview -- settings /tmp/frigate-settings.png --exercise
```

Other view names are `address`, `qr`, `discovery` and `more`. `--exercise` dispatches
native pointer events and verifies the visible controls' callbacks. These examples
use synthetic data, create no listener and contact no Home Assistant or Frigate server.
A fresh process avoids the software snapshot cache omitting unchanged header items.


## Supported listening modes (2026-11-16)

Settings → Home Assistant now offers direct audio and transcription, with explanations and an explicit Apply action deferred until the current conversation ends. Both supported pipelines pass setup checks; IDs and registry ownership identify the direct route independently of display names. Selecting either route changes only the satellite selection. General repair respects both routes, while missing or unavailable services retain real warnings. The deployed release was built from the verified installed stable source baseline, with native tests and a headless settings preview.


### Listening preferences location (2026-11-16 correction)

The established Home Assistant page is diagnostic only. Its chooser and first-setup introduction disappear after configuration. Listening preferences live under Settings → Listening mode, with the existing deferred Apply action. Initial setup may show the same shared chooser. Visibility and page transitions are covered by the controller test and separate diagnostic, settings-entry and preference screenshots.

## Podcast and voice navigation — combined release installed (16 November 2026)

Podcast discovery, topic/title search, RSS episodes, Home-to-custom-music routing, the retained now-playing view and local navigation phrases are implemented. More includes a voice-command guide generated from the character grammar. The isolated merged candidate passed 278 Rust tests (one pre-existing GPU test ignored), five Python tests, native touch checks and complete native screenshots.

The main source includes these changes alongside other ongoing work. The portable feature-only delta is `development/patches/podcasts-voice-guide.patch`. The separately verified listening+podcast snapshot is `development/podcast-release-next`, with private verification and package records under `private/podcast-update`. It is a reference candidate, not the final combined volume/Frigate/calendar release.

The calendar session accepted integration of this delta on the final volume/Frigate source, followed by its per-user calendar delta and one coordinated deployment. It explicitly confirmed preservation of the new volume synchronization, Frigate navigation, and the More grid indices (Frigate, then Voice commands, then Memories). Do not install an earlier standalone podcast candidate over the final combined release. The matching `home-companion-reflex` binary with the `vosk` feature and both character grammars must ship with the body. No new audio playback tests are part of the handoff. The combined release is installed from `thinksmart-installer/development/calendar-build/source`, body SHA256 `b4d287b0560881f00ed2c6922a86b26243c8eb1bdc6bb9217aca499f260698d9`. Its 338 Rust tests, five Python tests and native screenshot/touch checks passed. Independent read-only verification matched all seven deployed hashes and found the service active with zero automatic restarts. Backup: `/root/thinksmart-recovery/calendar-20261116-165320`; configuration and 60% volume were preserved. Physical pronunciation/latency and actual podcast listening remain untested.


## General calendar discovery and account-scoped setup (2026-11-16)

Calendar discovery uses the authenticated Home Assistant account's standard APIs. Settings → Calendars opens the native multi-select, including shared and read-only calendars. Reminders and the calendar diagnostic row offer shortcuts only while setup or a failure needs action; a healthy or explicitly disabled selection has no routine settings button. Choices are persisted separately for each server/account; fresh users choose explicitly and can disable the feature with an empty selection. No dashboard layout, private entity name or inferred ownership is required. IANA timezone normalization follows Home Assistant even if the device has a different timezone. No new Rust dependency is added; the bounded reader uses the existing Python standard library.

Every change must be designed and tested for other installations. The workspace and application `AGENTS.md` files make this a binding rule, and `docs/personal-calendar.md` describes the setup, limits, standard APIs, recovery and synthetic multi-installation tests. Existing shared WebSocket transport limitations are documented rather than silently bypassed. Historical household-specific dashboard selection is superseded.

## Settings and diagnostic separation

Persistent preferences belong in Settings. Checklists show observations and check/retry actions, with contextual links to the same Settings page only while a problem needs attention. More shows red failure or yellow warning/setup badges for Home Assistant, Music Assistant and Frigate; successful recovery clears them and disabled optional features stay neutral. The general rule and verification contract are documented in `docs/settings-and-diagnostics.md` and `AGENTS.md`. No new dependency is required.

## Calendar visibility and standby correction

Calendar appointments in progress, including all-day periods, remain visible in a durable account-scoped agenda until their exclusive end. The notification scheduler stays separate and does not invent overdue alerts when an ongoing event is discovered. Bounds and calendar dates are preserved by the existing Python reader. Future alert cancellation, snoozes and local reminders remain available without duplicate appointment rows.

Music Assistant distinguishes a reachable standby player from actual disconnection or missing active volume; it never wakes a player merely to validate volume. HA settings rows have explicit disjoint bounds and touch-tested back navigation. No new Rust/runtime dependency is added.

## Integrated Home agenda

The approved 800×1280 Home raises the clock 48 px, uses a compact localized weekday/date row, and displays a bounded calendar summary above the fixed music player. Typed intervals distinguish active all-day events from timed events in progress or due within 24 hours; local/snoozed reminders are included without duplicating imported notifications. The panel opens the existing Reminders page. Status/reminder/timer priorities, acknowledgement and camera-free context cards remain available; the camera allocation and music controls keep their dimensions. This uses existing data and adds no runtime/Rust dependency. See `docs/home-calendar.md`.


## Touch-readable voice guide

The native Voice commands screen now enables pointer drag panning explicitly and provides fixed Up/Down buttons, a position indicator and a bounded text viewport. Every configured alias remains readable; the wake word and navigation stay fixed. Empty/custom grammars and Italian/English are covered by native screenshot/touch checks. No other screen or recognizer behavior is changed. See [voice command guide](docs/voice-commands.md).
