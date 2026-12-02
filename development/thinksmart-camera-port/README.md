# ThinkSmart View camera on Debian 7.1.3-msm8953

The Samsung S5KC505A driver and board wiring come from `jethac/lenovo-thinksmart-view`, commit `fe9c0a58a1a2b7c4893f2ff76ff5c0b90206d458`, patches 0402, 0403 and 0404. Driver GPL-2.0, board DTS BSD-3-Clause, tsvcam and the motion monitor MIT. Original notices are retained. No EDL or partition changes are involved.

`driver/` builds externally against the exact prepared 7.1.3 configuration with clang 22 and KCFI. The installed kernel provides CCI, CAMSS, V4L2 CCI and V4L2 fwnode modules. Because the prepared source has no Module.symvers and MODVERSIONS is off, load v4l2-cci and v4l2-fwnode before the new sensor module; the installed softdep does this.

`camera.dts` extends the exact installed, decompiled `original.dtb`. `verify-dtb.py` checks all original properties: only CAMSS/CCI status and the two L2 voltage bounds change. The new camera rails use the documented stock voltages: VANA 2.85 V, VDIG 1.2 V, VIO 1.8 V. Existing non-camera properties and phandles are preserved.

The installation keeps the original DTB and extlinux file under the device recovery directory. A trial timer restores the original DTB and reboots if the successful boot is not confirmed within three minutes. It was disarmed after the service and real sensor chip ID were verified. The saved DTB remains available for manual restoration.

`capture/` is a local tsvcam copy adapted to Debian's libjpeg-turbo 2 API. JPEG is linked statically into the CLI. The lens cover is checked before opening and before every frame. The first real half-size still was 980x1304, acquired in 3.28 seconds with about 0.29 seconds CPU. The device orientation makes that initial image upside down; motion statistics do not depend on image orientation.

`motion.c` samples the existing 16x12 raw luminance statistics at 2 Hz, without RGB conversion, JPEG, video encoding, network streaming or image storage. It compares normalized grids, uses a noise-dependent threshold and requires two consecutive changes. Movement is held for three seconds; the display's separate inactivity deadline defaults to five minutes. Metadata is atomically replaced at `/run/thinksmart-motion/state.json`. Camera closure/errors produce unavailable metadata and retry without bypassing the cover. The service runs as home-companion with a 96 MiB memory cap and 15% of one CPU maximum.

Runtime metadata consumers: the native display controller and the existing ESPHome-compatible proxy. The proxy announces a motion binary sensor and marks stale/unavailable data unknown, independently of whether motion controls the screen.
