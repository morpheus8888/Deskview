# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
PKGS = gstreamer-video-1.0 gio-unix-2.0
CFLAGS ?= -O2 -g
CFLAGS += -std=gnu11 -Wall -Wextra $(shell pkg-config --cflags $(PKGS))
LDLIBS += $(shell pkg-config --libs $(PKGS))
home-companion-podcast-video: main.c
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ $< $(LDLIBS)
check: home-companion-podcast-video
	./home-companion-podcast-video --check
clean:
	rm -f home-companion-podcast-video
.PHONY: clean check
