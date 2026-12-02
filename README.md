# Deskview

Deskview turns a Lenovo ThinkSmart View into a portrait touchscreen for Home Assistant. Look at the next appointment, start a radio station with the dial, ask a question across the room or bring up a camera. The same unit also serves as a network speaker and a Bluetooth gateway for nearby devices.

| Home with a reminder and player | RetroDeck radio | Home Assistant connection checks |
|:---:|:---:|:---:|
| <img src="docs/images/en/cards.png" width="216" alt="Portrait Home showing a reminder above the compact music player"> | <img src="docs/images/en/music.png" width="216" alt="Native music library with radio tuning dial and station presets"> | <img src="docs/images/en/ha-done.png" width="216" alt="Home Assistant setup checks for listening, voice, AI and calendars"> |

The screenshots use the native English interface with sample data. The Home and connection checks were rendered on the Lenovo. The radio shows the 0.2.1 interface. The radio needs a linked player. The Home camera preview uses the device’s GPU.

**[Download the guided Linux installer](https://github.com/morpheus8888/Deskview/releases/download/v0.2.1/thinksmart-installer_0.2.1_amd64.deb)** · [Installation and recovery](#install-and-restore) · [Hardware test record](docs/verifica.md) · [Upstream projects and credits](CREDITS.md)

## Major integrations

| Integration | What it connects and how you use it |
|---|---|
| **Home Assistant dashboard and account** | Find the server on the LAN with mDNS or enter its local HTTP address. Scan the QR code to link your account. The touchscreen opens your dashboard in WPE WebKit, and the native interface reads permitted resources over Home Assistant’s APIs. [Server discovery](development/alfred-vertical-src/crates/home-companion/src/ha/discover.rs) · [Dashboard](development/alfred-vertical-src/web/home-companion-web/) |
| **Home Assistant Assist and Wyoming** | Use the Lenovo microphone and speaker as a voice satellite. After an administrator links the device, setup can register Wyoming, connect the agent and assign the speech pipeline. The normal listening mode uses the server’s speech recognition, conversation agent and speech synthesis. The agent can come from Home Assistant itself or a compatible configured provider such as Gemini or Ollama. [Setup and repair checks](development/alfred-vertical-src/crates/home-companion/src/ha/setup.rs) |
| **On-device speech** | microWakeWord listens for the selected wake phrase. Vosk recognizes the installed English or Italian command grammar for actions such as setting a timer or changing volume. These commands work locally. The physical microphone switch controls whether Deskview can listen. [Wake models](development/alfred-vertical-src/crates/wakeword/) · [Local commands](development/alfred-vertical-src/docs/voice-commands.md) |
| **Gemini Direct Audio** | An optional Home Assistant component sends the original utterance to the configured Gemini agent. If recognition fails, it tries the selected Google speech-to-text engine, then server-hosted Whisper. Replies use the pipeline’s existing voice. [Component setup, fallback order and data handling](development/alfred-vertical-src/integrations/alfred_audio/) |
| **MCP tools and Home Assistant AI Task** | Deskview gives the conversation agent tools for memory, reminders, timers, alarms, lists and permitted home controls. Memory jobs can use the server’s AI task. An optional scheduled morning briefing combines reminders with configured weather and calendars. [Tool definitions](development/alfred-vertical-src/crates/brain/src/agent.rs) · [Briefing and memory settings](development/alfred-vertical-src/packaging/brain.toml.in) |
| **Calendars, weather, to-do lists and quiet hours** | Select accessible calendars for the Home agenda. An administrator can connect a weather entity for conditions and forecasts, a to-do entity for a shopping list shared with the phone, and a binary sensor for automatic Do Not Disturb. Voice can add, read, complete and remove list items. [Resource setup](docs/funzioni.md#voice-calendars-and-household-tools) · [Shopping-list actions](development/alfred-vertical-src/crates/brain/src/lists.rs) |
| **Music Assistant** | Deskview matches the receiver’s full identity to a player in the linked account. One match enables the native music library, search, queue and playback controls. A manual selection is preserved. [Player matching](development/alfred-vertical-src/crates/home-companion/src/ha/music_pairing.rs) · [Library and playback](development/alfred-vertical-src/crates/home-companion/src/ha/music.rs) |
| **Squeezelite and SlimProto** | The Lenovo is a network speaker for a server with the player provider enabled. Its audio enters the same local mixer as announcements and voice. The hardware buttons, touchscreen and Music Assistant share the master volume. [Receiver](development/alfred-vertical-src/crates/home-companion/src/squeezelite.rs) |
| **Music providers and optional repair** | Spotify playback requires the owner’s Music Assistant provider. YouTube Music Free adds catalog search and podcast episodes when its provider is available. The optional HAOS repair uses a separately authorized SSH key for the Advanced SSH & Web Terminal app. [Provider inventory](development/alfred-vertical-src/crates/home-companion/src/ha/music_sources.rs) · [Setup and repair](development/alfred-vertical-src/docs/settings-and-diagnostics.md) |
| **Radio Browser and RetroDeck** | Find live stations by country, genre or name, store presets and tune from the native dial. Radio Browser supplies stations, Music Assistant plays them, and RetroDeck supplies the 35 selectable faceplates. [Station queries](development/alfred-vertical-src/web/home-companion-radio/) · [Faceplates](development/alfred-vertical-src/tools/retrodeck/) |
| **AirPlay and UxPlay** | Send audio or mirror a compatible sender over the LAN. Deskview can show metadata and cover art. With a sender that exposes DACP, the touchscreen can send playback commands back. [Receiver and remote controls](development/alfred-vertical-src/crates/home-companion/src/airplay.rs) |
| **Podcast directories, RSS and OPML** | Search Apple Podcasts, Podcast Index and gPodder, use a compatible custom gPodder directory, import an OPML collection or enter an RSS feed. Selected shows feed Favorites and Latest releases. [Catalog adapters and native library](development/alfred-vertical-src/web/home-companion-podcasts/) |
| **PeerTube, video podcasts and YouTube** | Sepia Search finds PeerTube videos and channels. The RSS shelf checks publisher feeds for playable enclosures. The native player supports compatible H.264 video, seeking and background audio. YouTube video extraction through yt-dlp is experimental. [Feed discovery](development/alfred-vertical-src/web/home-companion-podcasts/query.py) · [Player and format limits](development/alfred-vertical-src/web/home-companion-podcast-video/) |
| **ESPHome Bluetooth proxy and Bermuda** | The Lenovo forwards nearby BLE advertisements, including iBeacon packets, and supports active GATT connections. Bermuda is an optional Home Assistant consumer of these observations for room-level presence. Its area estimates depend on receiver placement. [How to connect the scanner](docs/funzioni.md#bluetooth-gateway-and-device-entities) · [Bluetooth implementation](development/bt-proxy-lux-src/bt_proxy/ble_manager.py) |
| **ESPHome sensors, camera and device controls** | Home Assistant receives lux, motion, onboard camera images, privacy-switch states and diagnostics. Automations can operate brightness, screen power, audio receivers, volume and quiet mode. [Exposed controls](development/bt-proxy-lux-src/bt_proxy/entities.py) · [Gateway and device entities](#use-the-lenovo-as-an-esphome-bluetooth-gateway) |
| **Frigate and go2rtc** | View a remote camera or Birdseye from an RTSP restream on the Lenovo. Set the destination on the touchscreen or by phone. The viewer reports connection and decoding errors separately. [Setup and supported streams](development/alfred-vertical-src/FORK.md#native-frigate-setup-and-diagnostics) |
| **Onboard camera, local presence and display** | Use camera motion or OpenCV with MobileNet-SSD to wake the display when a person appears. The lux sensor can adjust brightness, and the camera cover limits image capture. [Motion and people detection](development/alfred-vertical-src/web/home-companion-motion/) |
| **Wi-Fi and local discovery** | NetworkManager scans for networks, stores the chosen profile and attempts to reconnect to the previous one after a failed switch. Avahi discovers Home Assistant on the LAN. The ESPHome bridge advertises itself for Home Assistant to discover. [Wi-Fi setup](development/alfred-vertical-src/web/home-companion-wifi/) · [Gateway advertisement](development/bt-proxy-lux-src/bt_proxy/__main__.py) |
| **Android backup, Debian installation and recovery** | The Linux wizard uses ADB to identify the unit and panel, then Qualcomm EDL to read and verify the Android backup. It prepares the Himax Debian image, asks for device-specific confirmation before writing and can restore the matching backup. [Installation procedure and hardware test status](#install-and-restore) |

## What Deskview can do

### Portrait Home and touch controls

Deskview keeps the clock, agenda, Talk button and Home controls visible above the embedded Home Assistant dashboard. The dashboard occupies its own touch area. A swipe from the top opens Control Center over either view, with volume, brightness, connectivity, microphone and alert controls. Conversation replies, reminders and ringing timers can take priority while the dashboard is open. The layout also handles native dialogs, long replies, portrait and landscape AirPlay senders, and touch wake.

### Connect Home Assistant, Music Assistant and Squeezelite

| Feature | How it works |
|---|---|
| Home Assistant account and dashboard | Open Home Assistant on the display and scan the QR code with your phone. The native integration uses the linked account. The HA button opens its dashboard. Connection checks cover permissions, voice services and setup after a network interruption. |
| Automatic Music Assistant player matching | Each installation creates a Squeezelite receiver with its own stable MAC. After the QR login, Deskview reads the Home Assistant entity registry and current states. It binds a Music Assistant player when exactly one entry contains the receiver’s full identity. It leaves ambiguous results unassigned and preserves a manually configured player. |
| Network speaker and shared volume | Squeezelite connects the Lenovo speaker over SlimProto. Hardware volume keys, touchscreen volume and Music Assistant share the same master level. The connection page checks the local receiver, server, catalog and player separately. |
| Native music library | Browse or search stations, playlists, albums, artists and tracks. Start a selection, pause, skip or add supported items to the queue. Playback feedback waits for the player to report a change. The Home player lets you resume without reopening the library. |
| RetroDeck radio | Tune with a dial or side buttons, browse Radio Browser, search by name or genre and save stations. Pick from 35 faceplates and adjust their illumination. Music Assistant handles playback. |
| AirPlay | Send music or mirror a compatible sender on the same network. Deskview fits the incoming picture to its portrait screen and coordinates the video decoder with the camera and podcast player. |

Music Assistant must already be running with a compatible player provider. Spotify and YouTube Music each require their own provider. The optional guided recovery for YouTube Music (Free) on Home Assistant OS requires separate administrator-authorized SSH access. [Music, radio and provider setup](docs/funzioni.md#music-and-radio)

### Use the Lenovo as an ESPHome Bluetooth gateway

| Feature | What Home Assistant sees |
|---|---|
| Bluetooth proxy | Add the discovered ESPHome device to Home Assistant. The Lenovo forwards nearby BLE advertisements over the LAN and supports active connections and GATT operations for compatible peripherals. Bluetooth devices still use their respective Home Assistant integrations. |
| Built-in sensors and camera | Read ambient light in lux and motion. The camera entity provides snapshots and an MJPEG view. The camera cover, availability and physical microphone-block state are reported separately. |
| Remote controls | Adjust master volume, brightness, automatic brightness, screen power, idle dimming, motion wake and timeout. Toggle the microphone, AirPlay, Squeezelite, Do Not Disturb and its Home Assistant follow mode. Two buttons return the display to Home or stop voice and alerts. |
| State for dashboards and automations | Read playback activity, source and title, the assistant phase, current page, link and service health, effective brightness, uptime, available memory, CPU temperature and Wi-Fi signal. Home Assistant assigns entity IDs within your installation. |

[Gateway setup, exposed controls and privacy](docs/funzioni.md#bluetooth-gateway-and-device-entities)

### Voice, agenda and daily controls

| Feature | What you can do |
|---|---|
| Talk and listen | Tap **Talk** or use the installed wake phrase. Local grammar covers timers, alarms, time, volume and navigation. Free-form requests go to your Home Assistant Assist pipeline over Wyoming. **More → Voice commands** lists phrases for the active language. |
| Listening modes and wake phrase | Choose the installed wake model in Settings. Use the normal transcription pipeline or configure the optional Direct Audio integration, which sends the original utterance to a compatible agent. The physical microphone switch takes precedence. |
| Conversation, memory and lists | Reopen conversations, choose whether to retain them, use reminders and give the linked agent access to the companion’s memory and permitted household tools. A shopping list, weather data and AI tasks depend on resources you configure. |
| Calendars and Home agenda | Select personal or shared calendars visible to your account. The Home screen shows the current or next appointment. Saving an empty selection turns sync off. Calendar choices are scoped to the server and account and survive restarts. |
| Timers and alarms | Create them by touch or voice, pause or remove timers, set repeating alarms and stop a ringing alert. The Home view combines time, due items and media controls. |
| Do Not Disturb | Override automatic alerts for 15 minutes, an hour or until cancelled. An optional Home Assistant rule supplies quiet hours. A second tap ends the override and restores the current rule. |

| Timers and repeating alarms | Control Center | Motion and wake |
|:---:|:---:|:---:|
| <img src="docs/images/en/timers.png" width="192" alt="Two timers with pause controls and two scheduled alarms"> | <img src="docs/images/en/control.png" width="192" alt="Control Center with microphone, AirPlay, quiet mode and brightness controls"> | <img src="docs/images/en/motion.png" width="192" alt="Motion settings with people-only wake and sensitivity"> |

| Linked calendars | Voice guide |
|:---:|:---:|
| <img src="docs/images/en/calendars.png" width="192" alt="Work and family calendars with individual selection and permission status"> | <img src="docs/images/en/voice-guide.png" width="192" alt="Recognized English voice phrases for music, radio, podcasts and timers"> |

### Podcasts and video

| Personal RSS feeds | A show and its episodes |
|:---:|:---:|
| <img src="docs/images/en/podcast-sources.png" width="192" alt="Podcast Settings with two user-selected feeds"> | <img src="docs/images/en/episodes.png" width="192" alt="An episode with its runtime and video playback action"> |

- **Discovery and personal sources.** Choose catalogs in Settings, including Apple Podcasts, Podcast Index, gPodder and PeerTube search. Add your own RSS feed or OPML collection. Browse genres, search by title, open show artwork and descriptions, and save favorites.
- **Latest releases.** See dated episodes from saved shows, with a configurable count and 24 by default. Persistent catalog data keeps previously verified results available through temporary outages.
- **Native playback.** Play an episode directly from the list. Supported media exposes duration, a seek bar and 15-second jumps. Return to Home while listening and reopen the player at the current position.
- **RSS and provider video.** A separate shelf collects playable video enclosures. Supported H.264 MP4 can move between full-screen video and background audio. YouTube resolution is experimental. The provider, codec, seek support and network determine availability. [Catalogs, playback and limitations](docs/funzioni.md#podcasts-and-video)

### Cameras, display, networking and diagnostics

- **Frigate viewer.** Display a remote camera or Birdseye restream. Set a compatible RTSP URL on the device or use phone-assisted setup. Connection diagnostics distinguish an invalid address, an unreachable stream and a decoding failure. This is separate from sharing the Lenovo’s own camera.
- **Motion and people-only wake.** Use camera motion or local person detection to wake the display. Adjust sensitivity and idle time. Control brightness manually or from the ambient-light sensor, dim the display, wake it by touch or suspend it. Full-screen players manage idle behaviour during playback.
- **Wi-Fi.** Scan, select a network and enter its password from the touchscreen. NetworkManager stores the profile. A failed switch triggers an attempt to restore the previous connection.
- **Device drivers and audio.** The Himax board port includes the camera driver and device tree, hardware-assisted video, amplifier/audio profiles and board-specific Wi-Fi and video stability patches. Audio buffering lets announcements and music share the onboard speaker. The mechanical camera cover and physical mic switch take priority over touchscreen and remote commands.
- **Diagnostics and recovery.** Initial connection progress is neutral. The More screen distinguishes failed checks from incomplete setup, offers a retry and points to the relevant Settings page when needed. Maintainers can use the separate bounded kernel recorder to distinguish a system reboot from an application restart. [Feature and diagnostic guide](docs/funzioni.md#screen-network-and-diagnostics)

## Install and restore

1. On a **Debian or Ubuntu AMD64 PC**, open the downloaded package, choose **Install**, then open **Deskview Installer** from Applications. Select English or Italian.
2. Connect a **Lenovo ThinkSmart View CD-18781Y running stock Android** to its own power supply and the PC with a USB data cable. Enable and authorize USB debugging. Start with **Check Android compatibility**. The installer requires a positively identified **Himax panel**.
3. For conversion, have Internet access, administrator privileges and **at least 31 GiB free** on the working volume. Enter your own network, time zone and local HTTP Home Assistant address. Frigate is optional. Follow the on-screen instructions to enter EDL mode.
4. The installer verifies a full Android backup, prepares Debian and asks you to type the unit’s serial-specific confirmation **before replacing Android and its data**. Link your Home Assistant account after the first boot.
5. Keep a private copy of the complete session in <code>/var/lib/thinksmart-installer/sessions/</code>, including its maintenance keys. The Android backup is 7,818,182,656 bytes. **Restore Android** requires the matching unit, its verified backup and a separate confirmation.

**Release status.** Version 0.2.1 is a testing release. The application was checked on a converted Lenovo in English and Italian. Full conversion, cold boot using the public ramdisk and physical Android restore on a second stock unit remain unverified. Only the Linux host and Himax hardware path are supported here. [Release files and checksums](https://github.com/morpheus8888/Deskview/releases/tag/v0.2.1) · [Test record](docs/verifica.md)

## Build and attribution

Deskview builds on Andrea Mattera’s Home Companion and ThinkSmart View Debian. Alfred is the bundled voice character. The project includes the portrait interface, integration work, hardware adaptations and installer described above. To explore the eight installation stages without connecting hardware, run <code>./avvia.sh --demo --lang en</code> from the checkout. [Source layout and build instructions](docs/sviluppo.md) · [Credits and licenses](CREDITS.md)

To work on the installer, application or hardware integrations, start with the [contributing guide](CONTRIBUTING.md).
