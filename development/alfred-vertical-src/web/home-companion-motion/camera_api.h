// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#ifndef CAMERA_API_H
#define CAMERA_API_H
#include "tsvcam.h"
int camera_api_open(const char *path);
void camera_api_poll(int listener, tsvcam *cam, struct tsvcam_frame *frame);
void camera_api_close(int listener, const char *path);
#endif
