// SPDX-License-Identifier: MIT
#define _GNU_SOURCE
#include "motion_debug.h"
#include <assert.h>
#include <stdio.h>
#include <unistd.h>
#include <dirent.h>
#include <sys/stat.h>
#include <fcntl.h>
static int calls, fail_snapshot, expire_snapshot;
int tsvcam_snapshot(tsvcam *cam,struct tsvcam_frame *fr,int q,const uint8_t **jpeg,size_t *len){
 (void)cam;(void)fr;(void)q;static const uint8_t data[]={255,216,255,217};calls++;
 if(expire_snapshot) sleep(2);
 if(fail_snapshot)return -1;
 *jpeg=data;*len=sizeof(data);return 0;
}
const char *tsvcam_strerror(int e){(void)e;return "test failure";}
int main(void){
 char folder[]="/tmp/thinksmart-debug-test-XXXXXX";assert(mkdtemp(folder));
 char date[16],until[32];time_t now=time(NULL);struct tm tm;localtime_r(&now,&tm);strftime(date,sizeof date,"%Y-%m-%d",&tm);
 snprintf(until,sizeof until,"%lld",(long long)now+3600);
 setenv("THINKSMART_DEBUG_DIR",folder,1);setenv("THINKSMART_DEBUG_DAY",date,1);setenv("THINKSMART_DEBUG_UNTIL",until,1);
 struct motion_debug d;motion_debug_init(&d);
 assert(motion_debug_enabled(&d,now));assert(!motion_debug_enabled(&d,d.until));assert(!motion_debug_enabled(&d,d.until+1));
 struct motion_policy p={.changed_cells=9,.cluster=6,.threshold=1.5};struct tsvcam_frame f={.sequence=42};
 motion_debug_sample(&d,NULL,&f,&p,1,0);assert(calls==0);
 motion_debug_sample(&d,NULL,&f,&p,1,1);assert(calls==1&&d.saved==1&&d.count==2);
 DIR *dir=opendir(folder);struct dirent *e;int files=0;
 while((e=readdir(dir))){if(e->d_name[0]=='.')continue;struct stat s;assert(fstatat(dirfd(dir),e->d_name,&s,0)==0);assert((s.st_mode&0777)==0600);files++;}closedir(dir);assert(files==2);
 struct motion_debug restarted;motion_debug_init(&restarted);assert(restarted.bytes==d.bytes);
 fail_snapshot=1;motion_debug_sample(&d,NULL,&f,&p,1,1);assert(d.failures==1&&d.saved==1);fail_snapshot=0;
 d.bytes=512UL*1024*1024;motion_debug_sample(&d,NULL,&f,&p,1,1);assert(d.failures==2&&calls==2);
 d.bytes=0;d.until=time(NULL)+1;expire_snapshot=1;motion_debug_sample(&d,NULL,&f,&p,1,1);assert(d.saved==1);
 motion_debug_sample(&d,NULL,&f,&p,1,1);assert(d.saved==1&&d.count==0);
 setenv("THINKSMART_DEBUG_DAY","2000-01-01",1);motion_debug_init(&restarted);assert(!motion_debug_enabled(&restarted,now));
 setenv("THINKSMART_DEBUG_DAY",date,1);setenv("THINKSMART_DEBUG_UNTIL","bad",1);motion_debug_init(&restarted);assert(!motion_debug_enabled(&restarted,now));
 dir=opendir(folder);while((e=readdir(dir))){if(e->d_name[0]!='.')assert(unlinkat(dirfd(dir),e->d_name,0)==0);}closedir(dir);rmdir(folder);
 puts("PASS: event-only photos, metadata, private permissions, restart budget, failed capture, full archive, deadline including encoding, wrong day and malformed expiry");
 return 0;
}
