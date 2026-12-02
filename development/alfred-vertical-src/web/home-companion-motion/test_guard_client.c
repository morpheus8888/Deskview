// SPDX-License-Identifier: MIT
#include "vision_guard.h"
#include <stdio.h>
#include <stdlib.h>
#include <assert.h>
#include <string.h>
int tsvcam_snapshot(tsvcam *c,struct tsvcam_frame *f,int q,const uint8_t **data,size_t *n){
 (void)c;(void)f;(void)q;static uint8_t image[2]={255,216};*data=image;*n=2;return 0;
}
int main(int argc,char **argv){
 assert(argc==3);struct vision_guard guard={.socket=strcmp(argv[1],"unset")?argv[1]:NULL};struct tsvcam_frame f={0};
 int result=vision_guard_check(&guard,NULL,&f,10);assert(result==atoi(argv[2]));
 assert(vision_guard_check(&guard,NULL,&f,10.5)==result);
 printf("%c %.4f %u %u\n",guard.result,guard.confidence,guard.rejected,guard.errors);return 0;
}
