// SPDX-License-Identifier: MIT
#ifndef THINKSMART_MOTION_DEBUG_H
#define THINKSMART_MOTION_DEBUG_H
#include "tsvcam.h"
#include "motion_policy.h"
#include <time.h>
struct debug_sample {
 struct tsvcam_frame frame;
 float score, threshold;
 int changed, cluster, detected;
};
struct motion_debug {
 const char *directory, *day;
 time_t until;
 unsigned long bytes, saved, failures;
 char object; float confidence; int sensitivity;
 struct debug_sample history[12];
 unsigned index, count;
};
int motion_debug_enabled(const struct motion_debug *d, time_t now);
void motion_debug_init(struct motion_debug *d);
void motion_debug_sample(struct motion_debug *d, tsvcam *cam,
 struct tsvcam_frame *f, const struct motion_policy *p, int detected, int onset);
#endif
