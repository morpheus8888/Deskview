<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Third-party code

## femtovg 0.27.0 (MIT OR Apache-2.0), patched

`femtovg/` is the crates.io release of [femtovg](https://github.com/femtovg/femtovg) 0.27.0, Slint's OpenGL
renderer, with `femtovg-0.27.0-rotation.patch` applied (the patch is kept next to it, so the change is easy to
read and to re-apply on a newer release). The workspace uses it through `[patch.crates-io]` in `Cargo.toml`.

Why: the device's panel is mounted sideways, so the whole UI is drawn rotated by 270 degrees. Upstream femtovg
draws text through its glyph atlas only when the transform is a uniform scale plus a translation; under a
rotation it falls back to filled paths, which on this GPU come out blurred and slow, and glyphs above 92 px
never use the atlas. The patch:

- treats a rotation by a right angle with unit scale like a translation (the atlas is used, glyphs stay crisp);
- raises the atlas' largest glyph size from 92 to 160 px (the clock on the home screen).

Licence: femtovg's own (`femtovg/LICENSE-MIT`, `femtovg/LICENSE-APACHE`); the patch is under the same terms.
Proposing it upstream is planned.

## Slint DRM presentation fix

The vendored `i-slint-backend-linuxkms` and `i-slint-renderer-femtovg` are
Slint 1.18.1. The linuxkms patch waits for any pending DRM page flip
at presentation as well as at swap time. Screen capture can render without
swapping the screen surface. The renderer crate is carried at the matching
upstream version. Both retain their upstream licenses and replace the same
registry versions.

**YouTube Music (Free) provider v1.2.3** — The MIT-licensed upstream source
archive is shipped under `tools/music-assistant/` for the optional Music Assistant
recovery script. Its original license is inside the archive. The archive matches
the [upstream release tag](https://github.com/sproft/ytmusic-free-provider/tree/v1.2.3).
