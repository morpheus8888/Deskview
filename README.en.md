# Alfred on the Lenovo ThinkSmart View

This portrait adaptation of Andrea Mattera’s Home Companion turns the CD-18781Y into a Home Assistant voice satellite, calendar, media player and Frigate display. The camera cover and physical microphone switch remain in control. [Illustrated feature guide (Italian)](docs/funzioni.md) · [Credits and licences](CREDITS.md)

## Start on Linux

[Download the Debian/Ubuntu installer for an AMD64 PC](https://github.com/morpheus8888/thinksmart-installer/releases/download/v0.2.0/thinksmart-installer_0.2.0_amd64.deb). Open it in your package manager and install it. Launch **ThinkSmart Installer** from Applications and select **English**.

Start with the read-only compatibility check. Use a separate power supply and a USB data cable, enable Android USB debugging and accept the authorization prompt on the display. Conversion requires stock Android, a positively identified CD-18781Y with a Himax panel, Internet access, administrator privileges and at least 31 GiB of free space. Enter your own network, time zone and local HTTP Home Assistant address. Skip Frigate to configure it later. The installer prepares the board files on the PC, verifies the full Android backup and asks for a serial-specific confirmation before replacing Android. Link Home Assistant through the QR code on first boot.

Keep the session directory under `/var/lib/thinksmart-installer/sessions/` private. Restore uses the full backup of that particular unit and requests separate confirmation. Windows, WSL and the FocalTech variant are outside the tested path.

**0.2.0 is a testing release.** Hardware checks used a converted device. A complete stock conversion, cold boot using the publicly reconstructed initial ramdisk and physical Android restore on a second unit are still outstanding. [Test record](docs/verifica.md) · [Source layout](docs/sviluppo.md) · [Italian guide](README.md)
