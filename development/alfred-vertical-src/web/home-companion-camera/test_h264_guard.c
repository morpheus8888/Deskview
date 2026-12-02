// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#include "h264_guard.h"
#include <assert.h>
#include <stdio.h>
int main(void) {
    const uint8_t delta[] = {0,0,1,0x41,0x12,0x34};
    const uint8_t header[] = {0,0,0,1,0x67,0x42,0,0,1,0x68,0x11};
    const uint8_t idr[] = {0,0,0,1,0x67,0x42,0,0,1,0x65,0x12,0x34};
    H264Guard state = {false};
    assert(!h264_guard_accept(&state, delta, sizeof(delta), false, false));
    assert(h264_guard_accept(&state, header, sizeof(header), false, false));
    assert(!state.ready);
    assert(!h264_guard_accept(&state, delta, sizeof(delta), false, false));
    assert(h264_guard_accept(&state, idr, sizeof(idr), false, false));
    assert(state.ready);
    assert(h264_guard_accept(&state, delta, sizeof(delta), false, false));
    assert(!h264_guard_accept(&state, delta, sizeof(delta), true, false));
    assert(!state.ready);
    assert(!h264_guard_accept(&state, delta, sizeof(delta), false, false));
    assert(h264_guard_accept(&state, idr, sizeof(idr), false, true));
    assert(!h264_guard_accept(&state, delta, sizeof(delta), false, true));
    assert(!h264_guard_accept(&state, idr, 3, false, false));
    assert(!h264_guard_accept(&state, NULL, 0, false, false));
    puts("H264 guard: startup, headers, IDR, damage and reconnect checks passed");
}
