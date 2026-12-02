# Hardware and release verification

## Version 0.2.1 · 2 December 2026

On the converted Lenovo, separate English and Italian image configurations selected independent servers, regions (Canada and Switzerland), and camera setups. The rebuilt application loaded each language and used a replacement server address after its saved preference changed. The service user's Vosk recognizer opened both models and grammars (13,795 English phrases and 18,823 Italian phrases). This verifies loading, not physical pronunciation accuracy.

The final isolated run passed three image/discovery tests, two gateway entity-language tests, 20 Direct Audio routing tests, three radio tests and 57 podcast tests. The native Home rendered at 800 × 1280. Free space was 3,852,320,768 bytes before and after the final run. The installed service remained active with zero automatic restarts. These tests used synthetic accounts and media responses. They do not establish end-to-end availability of a live Gemini, Music Assistant or Home Assistant service in another household.

On the PC the Rust suites passed 365 tests, with one EGL test skipped. The earlier evidence below remains applicable to the board inputs. [Portability review and installation inputs](portability.md)

## Version 0.2.0 · 2 December 2026

The ARM64 application read two configurations generated in separate directories on a converted CD-18781Y. They used unrelated device identities, DNS names, ports and receiver MACs. One selected English and disabled Frigate. The other selected Italian and supplied a camera stream with a custom RTSP path. Both passed the application’s configuration check. The initial dashboard path was the server root. Music Assistant discovery accepted a complete receiver identity and rejected partial matches.

| Isolated check on the Lenovo | Free bytes before | Free bytes after | Active service |
|---|---:|---:|---|
| Independent installations and video helper | 3,852,775,424 | 3,852,775,424 | Running, zero automatic restarts |
| Kernel and early userspace from public inputs | 3,852,713,984 | 3,852,713,984 | Running, zero automatic restarts |
| Final package, both locales and 800 × 1280 Home | 3,852,632,064 | 3,852,632,064 | Running, zero automatic restarts |

The kernel extracted from the pinned public APK matched the running kernel by SHA-256. The rebuilt ramdisk was unpacked on ARM64. Its four init scripts, partition utilities and module resolution were checked in isolation. The final package tests checked the three native executables and the podcast video helper by SHA-256, loaded both locales with independent state directories and exercised GStreamer’s audio/video factory checks. The final Home render used simulated audio. Every run removed its temporary staging. The installed system and its partitions stayed in place.

On the build PC, 365 Rust tests passed and one EGL test was skipped. The 42 Python installer tests covered the two interface languages, panel identification, GPT layout, partition preservation and interrupted or incorrectly confirmed simulated writes. The public Debian package was extracted, prepared twice and compared with the hardware-tested binaries. The published download matched the local SHA-256.

## Remaining hardware checks

- Full conversion of a second stock Android Himax unit, cold boot using the public ramdisk and physical restore of that unit’s verified Android backup.
- PeerTube HLS on additional servers and YouTube video across independent networks. An intermittent Venus decoder error has been observed with the camera.
- Administrator-authorized SSH setup for the optional YouTube Music (Free) provider on a newly installed Home Assistant OS server.
