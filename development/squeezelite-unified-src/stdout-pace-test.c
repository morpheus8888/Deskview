// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#include <assert.h>
#include "squeezelite-2.0.0-1517+git20241227.262994a/hc_stdout_pace.h"
int main(void) {
 uint64_t d=1000000,r=0;
 assert(hc_stdout_wait(&d,&r,1000000,480,48000)==10000);
 assert(hc_stdout_wait(&d,&r,1010000,480,48000)==10000);
 d=1000000;r=0;
 assert(hc_stdout_wait(&d,&r,1010000,480,48000)==0); /* already paced by write */
 d=0;r=0;
 for(unsigned i=0;i<44100;i++) hc_stdout_wait(&d,&r,0,1,44100);
 assert(d==1000000 && r==0); /* no fractional clock drift */
 d=1000000;r=0;
 assert(hc_stdout_wait(&d,&r,2000000,480,48000)==10000); /* bounded catch-up */
 return 0;
}
