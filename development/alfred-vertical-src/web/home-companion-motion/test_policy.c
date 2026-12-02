// SPDX-License-Identifier: MIT
#include "motion_policy.h"
#include "motion_controls.h"
#include <assert.h>
#include <stdio.h>
static void still_noise(void) {
 struct motion_policy p = {0};uint8_t g[192];unsigned seed=123;
 for(int n=0;n<2400;n++){
  for(int i=0;i<192;i++){seed=seed*1664525u+1013904223u;g[i]=(seed>>24)%3;}
  assert(!motion_sample(&p,g,n*.5));
 }
}
static void lighting(void) {
 struct motion_policy p={0};uint8_t g[192];
 for(int n=0;n<120;n++){
  for(int i=0;i<192;i++)g[i]=(10+i%20)*(1+n%3)+n%7;
  // ratios outside the supported exposure range may need one settling frame,
  // but must not hold motion on repeated alternating global changes.
  assert(!motion_sample(&p,g,n*.5));
 }
}
static void movement(void) {
 struct motion_policy p={0};uint8_t g[192];memset(g,6,sizeof g);
 assert(!motion_sample(&p,g,0));
 for(int n=1;n<=2;n++){
  for(int y=3;y<6;y++)for(int x=3;x<6;x++)g[y*16+x]=n%2?9:6;
  assert(motion_sample(&p,g,n*.5)==(n==2));
 }
 // Unchanged image must clear confirmation even if a person remains in view.
 motion_sample(&p,g,1.5);assert(!motion_sample(&p,g,2));
 // An isolated cell, even saturated, must not trigger.
 for(int n=5;n<30;n++){g[0]=n%2?255:0;assert(!motion_sample(&p,g,n*.5));}
}
static void temporal(void) {
 struct motion_policy p={0};uint8_t g[192];memset(g,10,sizeof g);
 motion_sample(&p,g,0);
 for(int y=3;y<6;y++)for(int x=3;x<6;x++)g[y*16+x]=15;
 assert(!motion_sample(&p,g,.5));
 assert(!motion_sample(&p,g,1));
 memset(g,10,sizeof g);assert(motion_sample(&p,g,1.5)); // two out of three
 for(int y=3;y<6;y++)for(int x=3;x<6;x++)g[y*16+x]=15;
 assert(!motion_sample(&p,g,4)); // gap resets pending confirmation
}
static void controls(void){
 int level=50;
 assert(motion_controls_parse("{\"sensitivity\":75}",&level)&&level==75);
 for(int i=0;i<5;i++){
  const char *bad[]={"{\"sensitivity\":101}","{\"sensitivity\":20", "{\"sensitivity\":true}","{\"sensitivity\":999999999999999999999999}","{\"sensitivity\":20}garbage"};
  assert(!motion_controls_parse(bad[i],&level)&&level==75);
 }
 assert(motion_controls_parse(" { \"sensitivity\":0 } ",&level)&&level==0);
 assert(motion_controls_parse("{\"sensitivity\":100}",&level)&&level==100);
 uint8_t g[192];memset(g,6,sizeof g);
 struct motion_policy low={.sensitivity_scale=2},high={.sensitivity_scale=.5};
 motion_sample(&low,g,0);motion_sample(&high,g,0);
 for(int y=3;y<6;y++)for(int x=3;x<6;x++)g[y*16+x]=8;
 assert(!motion_sample(&low,g,.5));assert(!motion_sample(&high,g,.5));
 memset(g,6,sizeof g);assert(!motion_sample(&low,g,1));assert(motion_sample(&high,g,1));
}
int main(int argc,char **argv) {
 (void)argv;
 if(argc>1){
  struct motion_policy p={0};float now;unsigned v;uint8_t g[192];
  while(scanf("%f",&now)==1){for(int i=0;i<192;i++){if(scanf("%u",&v)!=1)return 2;g[i]=v;}
   int on=motion_sample(&p,g,now);printf("%.3f %d %d %d %.3f\n",now,on,p.changed_cells,p.cluster,p.threshold);
  }return 0;
 }
 controls();still_noise();lighting();movement();temporal();puts("PASS: dark noise, global exposure, low-light movement, static subject, hot cell, two-of-three confirmation and camera gaps");return 0;
}
