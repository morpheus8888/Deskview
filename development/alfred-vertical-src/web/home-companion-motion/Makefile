# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
CC ?= cc
CFLAGS ?= -O2 -g -std=gnu11 -Wall -Wextra -Wno-unused-parameter
CFLAGS += -ffunction-sections -fdata-sections -Ivendor
LDFLAGS += -Wl,--gc-sections
LDLIBS ?= -Wl,-Bstatic -lturbojpeg -Wl,-Bdynamic -lm
all: thinksmart-motion
thinksmart-motion: motion_controls.h camera_api.c camera_api.h main.c motion_debug.c motion_debug.h vision_guard.c vision_guard.h motion_policy.h vendor/tsvcam.c vendor/tsvsel.c vendor/tsvcam.h vendor/tsvsel.h
	$(CC) $(CFLAGS) $(LDFLAGS) main.c camera_api.c motion_debug.c vision_guard.c vendor/tsvcam.c vendor/tsvsel.c $(LDLIBS) -o $@
clean:
	rm -f thinksmart-motion
test:
	$(CC) -std=gnu11 -Wall -Wextra -Werror -Ivendor test_camera_api.c camera_api.c -o /tmp/thinksmart-camera-api-test
	/tmp/thinksmart-camera-api-test
	$(CC) -std=gnu11 -Wall -Wextra -Werror test_policy.c -lm -o /tmp/thinksmart-motion-policy-test
	/tmp/thinksmart-motion-policy-test
	$(CC) -std=gnu11 -Wall -Wextra -Werror -Ivendor test_debug.c motion_debug.c -lm -o /tmp/thinksmart-motion-debug-test
	/tmp/thinksmart-motion-debug-test
	$(CC) -std=gnu11 -Wall -Wextra -Werror -Ivendor test_guard_client.c vision_guard.c -lm -o /tmp/thinksmart-guard-client-test
	python3 -B test_guard_transport.py
	python3 -B test_vision_guard.py
.PHONY: all clean test
