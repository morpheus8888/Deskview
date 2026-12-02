// SPDX-License-Identifier: MIT
#ifndef THINKSMART_VISION_GUARD_H
#define THINKSMART_VISION_GUARD_H
#include "tsvcam.h"
struct vision_guard { const char *socket; double checked_at; char result; float confidence; unsigned rejected, errors; };
int vision_guard_check(struct vision_guard *guard, tsvcam *cam, struct tsvcam_frame *frame, double now);
#endif
