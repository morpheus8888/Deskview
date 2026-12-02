# ThinkSmart onboard motion and ESPHome camera bridge

The single acquisition owner samples RAW10 luminance at 2 Hz. The `semantic-v4`
policy compensates global exposure, checks adjacent changed cells and requires
temporal confirmation. The existing local vision worker confirms a person or a
cat; a missing worker never falls back to unconfirmed generic motion. Existing
model hashes and the date-limited private diagnostic archive remain unchanged.
The worker requires the separately installed pinned OpenCV/NumPy environment and
model files; the ESPHome extension adds no production dependency.

`camera_api.c` serves on-demand JPEG images from this same acquisition handle at
`/run/thinksmart-motion/camera.sock` (0600). It never opens another camera, stores
an image or converts a frame while idle. The proxy limits all clients together to
one requested image per second. The physical cover is checked before and after
conversion; cover errors, capture failures and unavailable acquisition return an
empty length-prefixed response. A slow local consumer has a bounded send timeout.
The ESPHome proxy then supplies a generic unavailable slate rather than an old
scene. The camera entity supports still images and the Home Assistant MJPEG view;
it does not publish an RTSP endpoint.

Build ARM64 with `make CC=aarch64-linux-gnu-gcc` in the existing Debian build root.
TurboJPEG is linked statically, matching the currently installed motion service.
`make test` covers policy, private/date-limited diagnostics, person/cat guard
transport and camera demand, cover closure during capture, errors and recovery.
The vendor acquisition implementation is based on jethac/lenovo-thinksmart-view,
commit fe9c0a58a1a2b7c4893f2ff76ff5c0b90206d458, with its original notices retained.
There are no driver, device-tree, kernel or partition changes.

The existing service drop-in and vision worker must be retained on deployment.
Source files for the worker, model manifest and drop-in are included here; model
weights and private images are intentionally absent. The current tested release
and rollback record are described in the workspace's
`docs/LENOVO-ESPHOME-CONTROLLI.md`.

The deployed portrait mount is corrected by an additional 180 degrees at source:
`main.c` selects 270 degrees clockwise rather than the DT-derived 90 degrees.
This uses the existing RAW conversion and adds no image copy or extra network
processing. JPEG output, local vision and diagnostic photographs share the same
upright pixels; the unrotated RAW motion grid is unchanged.
