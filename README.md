# Deskview

Deskview turns a Lenovo ThinkSmart View into a portrait touchscreen for Home Assistant. Look at the next appointment, start a radio station with the dial, ask a question across the room or bring up a camera. The same unit also serves as a network speaker and a Bluetooth gateway for nearby devices.

| Home with a reminder and player | RetroDeck radio | Home Assistant connection checks |
|:---:|:---:|:---:|
| <img src="docs/images/en/cards.png" width="216" alt="Portrait Home showing a reminder above the compact music player"> | <img src="docs/images/en/music.png" width="216" alt="Native music library with radio tuning dial and station presets"> | <img src="docs/images/en/ha-done.png" width="216" alt="Home Assistant setup checks for listening, voice, AI and calendars"> |

The screenshots use the native English interface with sample data. The Home and connection checks were rendered on the Lenovo. The radio shows the 0.2.1 interface. The radio needs a linked player. The Home camera preview uses the device’s GPU.

**[Download the guided Linux installer](https://github.com/morpheus8888/Deskview/releases/download/v0.2.1/thinksmart-installer_0.2.1_amd64.deb)** · [Installation and recovery](#install-and-restore) · [Hardware test record](docs/verifica.md) · [Upstream projects and credits](CREDITS.md)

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
