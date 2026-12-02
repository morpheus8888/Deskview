# Contributing to Deskview

Fork the repository on GitHub and clone your fork. Start a branch for your change and open a pull request against Deskview’s `main` branch. In the description, explain what changed, how you tested it and whether you used a physical ThinkSmart View. Issues are open for bug reports. Include the release, hardware model and steps to reproduce the problem using sample settings.

## Start with the component you want to change

| Component | Source and entry point |
|---|---|
| Guided installer and recovery | [Python installer](thinksmart/) and [offline tests](tests/) |
| Touch interface, voice, music and calendars | [Rust workspace and build instructions](development/alfred-vertical-src/FORK.md#build) and [component conventions](development/alfred-vertical-src/AGENTS.md) |
| Direct Audio on Home Assistant | [Integration and configuration](development/alfred-vertical-src/integrations/alfred_audio/) |
| Bluetooth gateway and network speaker | [ESPHome-compatible proxy](development/bt-proxy-lux-src/) and [Squeezelite](development/squeezelite-unified-src/) |
| Board support | [Debian image builder](development/thinksmart-view-debian/), [camera port](development/thinksmart-camera-port/) and [patches](development/patches/) |

From the clone root, these checks run with Python 3.11 or later and sample data, without a Lenovo or a Home Assistant account.

```sh
python3 -B -m unittest discover -s tests -v
python3 -B -m unittest discover -s development/alfred-vertical-src/integrations/tests -v
python3 scripts/package.py
```

The last command builds the public **source archive**. Building the installable Debian package also requires a prepared ARM64 application and board payload. The cross-toolchain, machine-specific build caches, original Android backups and device credentials live outside Git. The release installer fetches pinned board inputs during setup. [Build inputs and release packaging](docs/sviluppo.md) · [Published release files](https://github.com/morpheus8888/Deskview/releases)

For a change to the voice protocol, run the Wyoming suite from the Rust workspace with a compatible Rust toolchain and the locked Cargo dependencies.

```sh
cd development/alfred-vertical-src
cargo test --locked -p wyoming
```

For changes to discovery, test with account and resource names of your own choosing. For UI changes, include a screenshot with sample data. Keep credentials, household identifiers and recordings out of issues, screenshots and commits. When adding a third-party component, preserve its original notice and record its role in the [credits](CREDITS.md).
