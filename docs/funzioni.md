# Deskview feature guide

The Home screen, Settings and More serve different purposes. Home holds what is happening now. Settings is where you choose accounts, resources and preferences. More opens the tools and shows which integration needs attention.

## Music and radio

1. Set up Music Assistant on your server, configure the providers you want and enable Squeezelite/SlimProto player support. Connect the display and server so the receiver can reach it. Authorize your own Home Assistant account on the display.
2. The local Squeezelite receiver uses an identity derived from this Lenovo. On a fresh image the server address entered in the installer seeds the touchscreen preference, which can later be changed. The discovery service compares that complete identity with the Music Assistant entries visible to the linked account. One match supplies the player and configuration entry. With zero or multiple matches, check discovery, receiver connectivity and account permissions. Similar names are insufficient.
3. Open **More → Music** and choose radio, playlists, albums, songs or artists. Use the keyboard to search. Playback controls use the bound player. An album or playlist can start a complete selection. Shared master volume follows both local changes and the player. A playback request waits for the server to report the result.
4. Open the radio faceplate to tune, browse popular or trending stations, search, explore genres or save a favorite. Appearance settings offer 35 designs and illumination controls. The country shortcut uses the country selected during installation, independently of the interface language. A device without a region uses an unfiltered station query. [Faceplate artwork and upstream attribution](../development/alfred-vertical-src/tools/retrodeck/README.md)
5. The Music Assistant checks cover the link, server services, a bounded catalog read, the player, receiver and volume. Provider checks depend on the linked account. YouTube Music (Free) recovery on Home Assistant OS needs a dedicated SSH key separately authorized by an administrator. The QR login grants no SSH permissions. [Provider setup and checks](../development/alfred-vertical-src/docs/settings-and-diagnostics.md)

AirPlay accepts music and screen mirroring from compatible senders on the LAN. Select the receiver on the sender. During mirroring the portrait display fits the video to its available area. The decoder is shared with the camera and local video player.

## Bluetooth gateway and device entities

In Home Assistant, open **Settings → Devices & services** and add the ESPHome device discovered for this Lenovo. Deskview exposes the ESPHome native API on the LAN. Use the Bluetooth integration and the integration for each peripheral to make use of forwarded advertisements or supported active BLE connections. This path is independent of the QR login used for voice and the dashboard.

| Group | Exposed functions |
|---|---|
| Sensors and imaging | Ambient-light readings in lux, motion events, onboard camera snapshots and MJPEG viewing. Covering the camera makes the camera unavailable. |
| Audio and alerts | Master volume, software microphone switch, physical microphone-block status, AirPlay and Squeezelite switches, Do Not Disturb, follow-rule switch and rule availability. |
| Screen | Manual and automatic brightness, measured brightness, screen on/off, idle dimming, motion wake and its timeout. |
| Media and application | Playback activity, media source and title, assistant phase, current page, Home Assistant link state and application availability. |
| Diagnostics and actions | Uptime, available memory, CPU temperature, Wi-Fi signal, return to Home, and stop voice/alerts. |

Names and entity IDs in Home Assistant depend on the installation and any user renames. Use the device’s entity list when creating automations. The physical microphone switch and camera shutter remain authoritative. [Entity definitions](../development/bt-proxy-lux-src/bt_proxy/entities.py) · [Local camera, motion and privacy](../development/alfred-vertical-src/web/home-companion-motion/README.md)

### Room presence with Bermuda

First add the Lenovo’s discovered ESPHome device in Home Assistant and check that its Bluetooth scanner receives advertisements. Assign the receiver to its physical area. If you also use Bermuda, select the phones or beacons to track in Bermuda’s configuration. With receivers in different rooms, Bermuda uses their observations to estimate a device’s area and distance. A moving person detected by the onboard camera is a separate signal and does not require a beacon.

Passive scanning on the Lenovo and its link to Home Assistant were observed. The regression test also covers Android iBeacon advertisements that omit the Flags field. Room-to-room location accuracy has not been measured for the release. [iBeacon regression](../development/bt-proxy-lux-src/tests/test_passive_ibeacon.py) · [Bermuda setup and area sensors](https://github.com/agittins/bermuda)

## Voice, calendars and household tools

Tap **Talk** or use the bundled character’s wake phrase, **Okay Alfred**. A local grammar handles time, timers, alarms, navigation and volume. **More → Voice commands** shows phrases for the active language. The Wyoming satellite sends open-ended requests to Home Assistant Assist. Lock, alarm and door actions are blocked by the voice tool policy. Cover and valve actions require confirmation. [Voice command guide](../development/alfred-vertical-src/docs/voice-commands.md)

**Settings → Wake phrase** lists installed models and saves the selection across a restart. The advertised device name follows the selected profile. Additional wake models need a compatible microWakeWord v2 manifest and model. The distribution includes the activation model from Tater Totterson and ESPHome’s stop model. [Wake model requirements](../development/alfred-vertical-src/docs/wake-word-settings.md)

The installer includes both English and Italian offline recognition models so local commands remain available after changing the interface language. The normal listening mode uses transcription through Assist. Original-audio mode requires the optional Direct Audio integration, a dedicated pipeline and the administrator’s choice of STT and conversation entities. It can send the utterance to Google for processing. Conversation history, memory and reminders are separate from synchronized calendars. [Direct Audio setup and privacy](../development/alfred-vertical-src/integrations/alfred_audio/README.md)

In **Settings → Calendars**, select personal or shared calendars visible to the linked user and save. Home displays the active or next appointment. Saving an empty selection disables sync. No upcoming events is a healthy result. Selection survives restart and is scoped to the server and account. Voice reminders work independently. [Calendar selection and permissions](../development/alfred-vertical-src/docs/personal-calendar.md) · [Home agenda](../development/alfred-vertical-src/docs/home-calendar.md)

**Do Not Disturb** has a quick control in Control Center. Settings selects 15 minutes, an hour or no expiry. A second tap ends the override. If an optional Home Assistant rule is being followed, Deskview resumes its current state. The local override also works offline. [Quiet-hours behaviour](../development/alfred-vertical-src/FORK.md#do-not-disturb)

In 0.2.1, three optional household resources require private service configuration. Choose IDs from your own Home Assistant entity registry, restart the affected service and review them when changing servers.

| Resource | Configuration |
|---|---|
| Weather | Set <code>[weather].entity</code> to an accessible weather entity in <code>/etc/home-companion/home-companion.toml</code>. With no data, the weather card stays hidden. |
| Shopping list | Set <code>[lists].shopping</code> to your authorized to-do entity in both the body configuration and <code>/etc/home-companion/brain.toml</code>. |
| Quiet hours | Set <code>[do_not_disturb].source_entity</code> to your binary sensor and choose a separate report entity. Leave both empty for manual control. |

### Agent tools and morning briefing

After the QR link, the Home Assistant setup check can register the Wyoming satellite and the MCP connection. With a compatible conversation agent, the display can attach the tools and create a pipeline using the speech recognition and voice selected on the server. Review the individual checks after changing your agent or pipeline. An administrator account is required to create entries. [Setup and repair behaviour](../development/alfred-vertical-src/crates/home-companion/src/ha/setup.rs)

The agent can recall saved facts, schedule and cancel reminders, start timers and alarms, and operate permitted household entities. Its control tools apply the configured access and confirmation rules. List tools become available when the administrator selects a to-do entity. The server’s optional AI Task handles work such as conversation summaries. [Tool registration and permissions](../development/alfred-vertical-src/crates/brain/src/agent.rs)

To enable a morning summary on the display, set `[briefing].at` in `/etc/home-companion/brain.toml` to a local time such as `"07:30"` and restart `home-companion-brain`. Add your own weather entity or calendars to the briefing configuration if wanted. The scheduled job uses due reminders and the configured resources, posts a card and makes the latest summary available to the agent. A blank time leaves scheduling off. [Configuration template](../development/alfred-vertical-src/packaging/brain.toml.in)

## Podcasts and video

Open **Settings → Podcasts**. Enable the search catalogs you want or add a compatible RSS feed or OPML collection by URL. Apple Podcasts, Podcast Index, gPodder and Sepia Search provide different sources. The show page contains artwork, descriptions and episodes. Save a show with the heart. **Latest releases** sorts dated episodes from favorites and defaults to 24. Cache entries from successful requests remain available through temporary outages. [Catalog formats, account scope, favorites and cache](../development/alfred-vertical-src/web/home-companion-podcasts/README.md)

Tap an episode for native audio playback. Seekable files support a timeline and 15-second jumps. **RSS video** lists shows with playable video enclosures. Returning Home can continue the audio, and tapping the compact player returns to the video. The verified path uses H.264 MP4 with compatible audio. Live streams, encrypted media and embedded web players have different requirements. YouTube video resolution is experimental and can vary by episode. [Codecs, PeerTube and playback recovery](../development/alfred-vertical-src/web/home-companion-podcast-video/README.md)

## Screen, network and diagnostics

**Settings → Frigate** accepts a camera address, can suggest endpoints from the linked system and offers phone-assisted setup. Supply the actual RTSP URL for your camera or restream, including any nonstandard port and path. The wizard suggests Birdseye at port 8554 when given an HTTP base and asks you to confirm or replace that suggestion. **More → Frigate** checks address, connection and decoded frames. This viewer consumes a remote stream. The ESPHome camera entity publishes the Lenovo’s onboard camera. [Frigate setup and diagnostics](../development/alfred-vertical-src/FORK.md#native-frigate-setup-and-diagnostics)

**Motion and wake** offers ordinary motion or local people-only detection, adjustable sensitivity and wake-on-touch. Ambient-light control sets brightness automatically. The screen can dim or switch off at idle, and full-screen media manages inactivity while playing. Wi-Fi setup discovers nearby networks, accepts credentials on the touchscreen and attempts to restore the previous connection if switching fails. Enterprise networks require an appropriately prepared system profile. [Wi-Fi support and rollback](../development/alfred-vertical-src/web/home-companion-wifi/README.md)

**More** shows neutral progress during initial connection checks. Red marks failure and takes precedence over yellow, which marks an incomplete setup, warning or pending check. Healthy and explicitly disabled features carry no badge. A repair shortcut leads to the same Settings page used for normal configuration. Maintainers can separately enable the bounded kernel recorder, which records boot IDs, kernel events and resource pressure for post-reboot diagnosis. [Health states and recovery](../development/alfred-vertical-src/docs/settings-and-diagnostics.md) · [Crash recorder](../development/thinksmart-debug/README.md)
