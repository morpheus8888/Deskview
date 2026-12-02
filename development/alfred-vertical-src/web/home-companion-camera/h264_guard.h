// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#ifndef HOME_COMPANION_H264_GUARD_H
#define HOME_COMPANION_H264_GUARD_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct { bool ready; } H264Guard;

/* Parser output is Annex B, one access unit per buffer. Parameter sets may pass
 * before the first IDR, but dependent pictures must not reach an empty decoder. */
static inline bool h264_guard_accept(H264Guard *guard, const uint8_t *data,
                                     size_t size, bool corrupt, bool discontinuity) {
    if (corrupt || discontinuity) guard->ready = false;
    if (corrupt) return false;
    bool start = false, picture = false, idr = false;
    for (size_t i = 0; i + 3 < size; ++i) {
        if (data[i] || data[i + 1]) continue;
        size_t nal;
        if (data[i + 2] == 1) nal = i + 3;
        else if (i + 4 < size && data[i + 2] == 0 && data[i + 3] == 1) nal = i + 4;
        else continue;
        unsigned type = data[nal] & 31;
        start = true;
        picture |= type >= 1 && type <= 5;
        idr |= type == 5;
    }
    if (idr) guard->ready = true;
    return start && (guard->ready || !picture);
}
#endif
