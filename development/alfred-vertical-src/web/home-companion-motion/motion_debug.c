// SPDX-License-Identifier: MIT
#define _GNU_SOURCE
#include "motion_debug.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dirent.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <fcntl.h>
#include <unistd.h>
#include <errno.h>
#define DEBUG_BUDGET (512UL * 1024 * 1024)
int motion_debug_enabled(const struct motion_debug *d, time_t now) {
 char date[16];struct tm tm;
 if (!d->directory || !d->day || !d->until || now >= d->until || !localtime_r(&now,&tm)) return 0;
 strftime(date,sizeof date,"%Y-%m-%d",&tm);
 return !strcmp(date,d->day);
}
void motion_debug_init(struct motion_debug *d) {
 memset(d,0,sizeof(*d));
 d->directory=getenv("THINKSMART_DEBUG_DIR");d->day=getenv("THINKSMART_DEBUG_DAY");
 const char *until=getenv("THINKSMART_DEBUG_UNTIL");char *end=NULL;
 if(until){d->until=(time_t)strtoll(until,&end,10);if(!end||*end)d->until=0;}
 if(!motion_debug_enabled(d,time(NULL)))return;
 DIR *dir=opendir(d->directory);
 if(!dir){fprintf(stderr,"motion debug directory unavailable: %s\n",strerror(errno));d->until=0;return;}
 struct dirent *e;
 while((e=readdir(dir))){struct stat st;if(fstatat(dirfd(dir),e->d_name,&st,AT_SYMLINK_NOFOLLOW)==0&&S_ISREG(st.st_mode))d->bytes+=st.st_size;}
 closedir(dir);
 fprintf(stderr,"motion photo debug enabled for %s until %lld; private archive, 512 MiB cap\n",d->day,(long long)d->until);
}
static FILE *new_file(const char *path) {
 int fd=open(path,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW,0600);
 if(fd<0)return NULL;
 FILE *out=fdopen(fd,"wb");if(!out)close(fd);return out;
}
void motion_debug_sample(struct motion_debug *d, tsvcam *cam,
 struct tsvcam_frame *f, const struct motion_policy *p, int detected, int onset) {
 if(!motion_debug_enabled(d,time(NULL))){d->count=d->index=0;return;}
 d->history[d->index]=(struct debug_sample){.frame=*f,.score=p->score,.threshold=p->threshold,
  .changed=p->changed_cells,.cluster=p->cluster,.detected=detected};
 d->index=(d->index+1)%12;if(d->count<12)d->count++;
 if(!onset)return;
 struct statvfs disk;
 if(d->bytes>=DEBUG_BUDGET||statvfs(d->directory,&disk)||
    (unsigned long long)disk.f_bavail*disk.f_frsize<256ULL*1024*1024){
  d->failures++;fprintf(stderr,"motion photo skipped: storage limit/free space\n");return;
 }
 const uint8_t *jpeg;size_t len;int err=tsvcam_snapshot(cam,f,80,&jpeg,&len);
 if(err){d->failures++;fprintf(stderr,"motion photo failed: %s\n",tsvcam_strerror(err));return;}
 struct timespec wall;clock_gettime(CLOCK_REALTIME,&wall);
 if(!motion_debug_enabled(d,wall.tv_sec))return;
 if(d->bytes+len+32768>DEBUG_BUDGET){d->failures++;fprintf(stderr,"motion photo skipped: archive full\n");return;}
 char stamp[40],photo[1024],meta[1024],part[1030];struct tm tm;localtime_r(&wall.tv_sec,&tm);
 strftime(stamp,sizeof stamp,"%Y%m%d-%H%M%S",&tm);
 int n=snprintf(photo,sizeof photo,"%s/%s-%09ld-seq%u.jpg",d->directory,stamp,wall.tv_nsec,f->sequence);
 if(n<0||n>=(int)sizeof photo){d->failures++;return;}
 snprintf(meta,sizeof meta,"%.*s.json",(int)strlen(photo)-4,photo);
 snprintf(part,sizeof part,"%s.part",photo);
 FILE *out=new_file(part);if(!out){d->failures++;return;}
 int ok=fwrite(jpeg,1,len,out)==len;ok=(fclose(out)==0)&&ok;
 if(!ok||rename(part,photo)){unlink(part);d->failures++;return;}
 d->bytes+=len;snprintf(part,sizeof part,"%s.part",meta);out=new_file(part);
 if(!out){d->failures++;fprintf(stderr,"motion photo saved, metadata failed\n");return;}
 fprintf(out,"{\"revision\":\"tunable-v5-debug\",\"unix_time\":%lld.%09ld,\"until\":%lld,\"event\":\"motion_onset\",\"sequence\":%u,\"object\":\"%c\",\"confidence\":%.4f,\"sensitivity\":%d,\"samples\":[",
  (long long)wall.tv_sec,wall.tv_nsec,(long long)d->until,f->sequence,d->object ? d->object : '-',d->confidence,d->sensitivity);
 for(unsigned i=0;i<d->count;i++){
  struct debug_sample *s=&d->history[(d->index+12-d->count+i)%12];
  fprintf(out,"%s{\"sequence\":%u,\"camera_time\":%.6f,\"mean\":%.6f,\"exposure_us\":%d,\"gain\":%.3f,\"score\":%.4f,\"threshold\":%.3f,\"changed_cells\":%d,\"cluster\":%d,\"detected\":%s,\"grid\":[",
   i?",":"",s->frame.sequence,s->frame.timestamp_ns/1e9,s->frame.mean,s->frame.exposure_us,s->frame.gain,s->score,s->threshold,s->changed,s->cluster,s->detected?"true":"false");
  for(int j=0;j<192;j++)fprintf(out,"%s%u",j?",":"",s->frame.luma_grid[j]);
  fputs("]}",out);
 }
 fputs("]}\n",out);long size=ftell(out);ok=!ferror(out);ok=(fclose(out)==0)&&ok;
 if(!ok||rename(part,meta)){unlink(part);d->failures++;fprintf(stderr,"motion photo saved, metadata failed\n");return;}
 if(size>0)d->bytes+=size;
 d->saved++;
 fprintf(stderr,"motion debug photo saved: %s (%zu bytes), metadata samples=%u\n",photo,len,d->count);
}
