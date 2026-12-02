# RetroDeck artwork import

The native radio reuses original rendered artwork from [RetroDeck](https://github.com/maxhayim/RetroDeck), revision `d53c9108a43341c87c5919e2ef6abbf016750034` (MIT, Copyright 2026 maxhayim). It is a portrait adaptation, not an Android application or a complete port of vehicle/branding features.

Keep the upstream checkout outside this repository. On the build machine, use existing Python 3, Pillow and Node.js:

```sh
python3 tools/retrodeck/export-skins.py /path/to/RetroDeck /tmp/retrodeck-metadata
python3 tools/retrodeck/import-assets.py /path/to/RetroDeck /tmp/retrodeck-metadata/skins-upstream.json
```

The exporter evaluates the pinned Android-free layout definitions and verifies all 35 skins. Review it before changing upstream revisions. The importer crops original materials, LCD surrounds, controls, pressed states and illumination into 672×704 portrait panels. It adjusts label contrast to the reused material and copies MIT/OFL notices. No bitmap artwork is generated. Runtime loads only the selected atlas pair; the skin list contains small previews.

The device uses its existing Python TLS stack only for bounded Radio Browser requests, and Music Assistant for playback. No APK, browser, additional resident service, login or runtime package is installed.

The knob boxes in upstream metadata are touch targets, not square image crops.
Use the smaller physical dimension around the original centre, retain a circular
alpha mask and keep the baked collar, shadow and highlights stationary. Only
the native dial pointer rotates. Key crops preserve their source aspect ratio.
The LCD interior is cleared before native text is drawn; label contrast is
checked at the header and lower controls for both illumination modes.

Run crop regressions with `python3 -m unittest discover -s tools/retrodeck`.
After importing, regenerate day/night selector thumbnails from fresh complete
headless renders of all 35 skins. Capture dial angles in separate processes;
incremental software snapshots may omit unchanged scene items.
