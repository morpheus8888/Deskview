<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# The body's design system

The "quiet desk" layout of the companion screen: `tokens.slint` (colours, type
scale, grid), `components.slint` (buttons, cards, rows, dialogs, the volume HUD), `icons.slint`
and `icons/<size>/<name>.svg` (written by `tools/make-icons.py`).

Licences of the assets:

- `icons/`: Material Design Icons, Apache-2.0 (`icons/LICENSE`).
- `cover-sample.png`: an original drawing, CC0-1.0 (the music page's placeholder cover).
- `qr-setup.png`: a QR code of Home Assistant's default local address (mDNS name, port 8123;
  tools/make-icons.py does not write it), CC0-1.0: the link page's picture until the body draws the real code.
- The fonts (`../../fixtures/fonts/`): Inter, SIL Open Font License 1.1
  (`Inter-LICENSE.txt`); `Inter-*-tnum-subset.ttf` are the same subsets with the digits mapped
  to Inter's tabular figures and the family renamed "Inter Tnum" (the OFL allows modified
  versions under a different name).

## Service marks

`brands.slint` exposes embedded service marks separately from generated MDI icons.
More → Frigate uses the official bird from <https://frigate.video/images/logo.svg>,
with the wordmark omitted and original path/transform retained. The square 48 px SVG uses
the shared `Icon`/`Tile` for matching gold tint, alignment and touch target.

The mark remains a trademark of Frigate, Inc.; see `brands/FRIGATE-TRADEMARK.md`
(integration/service identification). It is outside the Apache-2.0 MDI collection.
Official source SHA256: `ce57d5a8e33281b11ec7151d3908f06b4dbcd719c3f648c4b700afc135318403`.

The asset is embedded in the native app. All installations, including fresh, disabled and
unavailable states, receive the same icon without runtime network, account, server-specific
configuration or extra dependencies. Setup, saved choices, health and navigation are unchanged.

Verification (17 November 2026): official bird path and transform match the downloaded SVG
exactly. Nine native 800×1280 status/navigation cases passed with unrelated synthetic stream
hosts/ports, including fresh, failed, disabled and suspended states. The native More screenshot
and real Lenovo screenshot were visually reviewed. The ARM64 icon-only release was installed
with unchanged settings and volume; all seven deployed hashes match, all overview badges
are healthy, and both services are active without automatic restarts. No playback was started.
The exact icon-only release source is `development/frigate-icon/source`; the maintained
checkout also contains separate ongoing Music Assistant work.
