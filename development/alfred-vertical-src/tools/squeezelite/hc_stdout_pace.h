// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#ifndef HC_STDOUT_PACE_H
#define HC_STDOUT_PACE_H
#include <stdint.h>
/* A pipe can absorb hundreds of milliseconds at once. Account for time already
 * spent in a blocking write; never sleep twice for a consumer that already paces. */
static uint64_t hc_stdout_wait(uint64_t *deadline, uint64_t *fraction,
                              uint64_t now, unsigned frames, unsigned rate) {
    uint64_t scaled;
    if (!rate) return 0;
    if (now > *deadline && now - *deadline > 250000) {
        *deadline = now;
        *fraction = 0;
    }
    scaled = (uint64_t)frames * 1000000 + *fraction;
    *deadline += scaled / rate;
    *fraction = scaled % rate;
    return *deadline > now ? *deadline - now : 0;
}
#endif
