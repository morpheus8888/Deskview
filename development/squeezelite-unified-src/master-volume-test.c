#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <assert.h>
typedef uint32_t u32_t;
#define FIXED_ONE 65536
/* Alfred owns the master gain, as with its UxPlay receiver. Keep mute immediate. */
static u32_t hc_master_gain(u32_t gain) {
    const char *managed = getenv("HOME_COMPANION_MASTER_VOLUME");
    return managed && !strcmp(managed, "1") && gain ? FIXED_ONE : gain;
}

int main(void){
 unsetenv("HOME_COMPANION_MASTER_VOLUME");assert(hc_master_gain(1234)==1234);
 setenv("HOME_COMPANION_MASTER_VOLUME","1",1);assert(hc_master_gain(1234)==65536);assert(hc_master_gain(65536)==65536);assert(hc_master_gain(0)==0);
 setenv("HOME_COMPANION_MASTER_VOLUME","0",1);assert(hc_master_gain(1234)==1234);return 0;}
