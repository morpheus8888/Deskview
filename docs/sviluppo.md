# Source layout and release builds

| Location | Role |
|---|---|
| <code>install.py</code>, <code>thinksmart/</code> | English/Italian wizard, Android identification, backup, image preparation, verification and restore. |
| <code>scripts/configure-root.py</code>, <code>scripts/customize.sh</code> | Generate a new unit’s configuration from its own session. |
| <code>development/alfred-vertical-src/</code> | Home Companion fork, Rust application, Slint interface, character assets, optional HA integration, podcast/radio workers and native helpers. |
| <code>development/thinksmart-view-debian/</code>, <code>development/thinksmart-camera-port/</code> | Debian image builder, board support and camera driver sources. |
| <code>development/bt-proxy-lux-src/</code>, <code>development/squeezelite-unified-src/</code>, <code>development/patches/</code> | ESPHome-compatible gateway, audio receiver and hardware patches. |
| <code>development/thinksmart-debug/</code> | Optional bounded kernel recorder and diagnostic tools. |

From the repository root:

```sh
./avvia.sh --demo --lang en
python3 -m unittest discover -s tests -v
python3 scripts/package.py
```

The app lives in the Rust workspace under <code>development/alfred-vertical-src</code>. Fetch the pinned microcontroller inference sources using <code>crates/wakeword/tools/fetch-tflm.sh</code> and build for ARM64 with the framebuffer and GPU features. The Linux package includes compiled executables. [Application build](../development/alfred-vertical-src/FORK.md#build) · [Video runtime](../development/alfred-vertical-src/web/home-companion-podcast-video/README.md)

## From a desktop launcher to a device image

The Debian package registers a terminal launcher in Applications. The initial Android compatibility check uses ADB. For conversion, the installer reads the URLs and SHA-256 checksums in <code>thinksmart/board-inputs.json</code>. It retrieves the bootstrap, postmarketOS kernel package, lk2nd and the board programmer from their pinned sources. It extracts the board firmware and audio profile with debugfs and combines the bootstrap ramdisk userspace with the matching 7.1.3 kernel modules. The session supplies the new host identity, Wi-Fi configuration and maintenance key. Calibration and Android backup belong to the attached unit.

The public path rebuilds its ramdisk on the installer’s PC. The lab-only offline package uses an earlier ramdisk from the converted device. [What has been tested](verifica.md)

## Packaging and maintenance

The source archive includes only entries listed in <code>release-files.txt</code>. In a full maintenance checkout, <code>python3 scripts/package.py --offline</code> verifies and packages the local payload. <code>python3 scripts/package-linux.py</code> creates the public Debian package. Firmware inputs, the board programmer and models with unresolved redistribution terms are excluded from that package. Public component source and license notices accompany the release.

<code>scripts/prepare-local.py --help</code> describes the inputs for a matched ARM64 build. The historical verified-runtime mode checks its November 28 manifest. Private sessions, SSH keys and personalized images stay on the owner’s PC.

After verified first boot, <code>python3 scripts/device-access.py --session "/path/to/session" status</code> uses that session’s generated hostname, key and verified host record.
