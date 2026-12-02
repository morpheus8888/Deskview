// SPDX-License-Identifier: MIT
#define _GNU_SOURCE
#include "vision_guard.h"
#include <arpa/inet.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/time.h>
#include <unistd.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <math.h>
static int transfer(int fd,void *buffer,size_t length,int send_data){
 unsigned char *p=buffer;
 while(length){ssize_t n=send_data?send(fd,p,length,MSG_NOSIGNAL):recv(fd,p,length,0);
  if(n<0&&errno==EINTR)continue;
  if(n<=0)return -1;
  p+=n;length-=n;
 }return 0;
}
int vision_guard_check(struct vision_guard *g,tsvcam *cam,struct tsvcam_frame *f,double now){
 if(!g->socket)goto error; // no fallback to generic motion
 if(g->checked_at>0&&now-g->checked_at<1.5)return g->result=='P'||g->result=='C';
 g->checked_at=now;g->result='E';g->confidence=0;
 const uint8_t *jpeg;size_t length;
 if(tsvcam_snapshot(cam,f,80,&jpeg,&length)||length>2*1024*1024)goto error;
 int fd=socket(AF_UNIX,SOCK_STREAM|SOCK_CLOEXEC,0);if(fd<0)goto error;
 struct timeval timeout={.tv_sec=3,.tv_usec=0};setsockopt(fd,SOL_SOCKET,SO_RCVTIMEO,&timeout,sizeof timeout);setsockopt(fd,SOL_SOCKET,SO_SNDTIMEO,&timeout,sizeof timeout);
 struct sockaddr_un addr={.sun_family=AF_UNIX};
 if(strlen(g->socket)>=sizeof addr.sun_path){close(fd);goto error;}
 strcpy(addr.sun_path,g->socket);
 if(connect(fd,(struct sockaddr *)&addr,sizeof addr)){close(fd);goto error;}
 uint32_t size=htonl(length);char answer[32]={0};
 if(transfer(fd,&size,sizeof size,1)||transfer(fd,(void *)jpeg,length,1)){close(fd);goto error;}
 size_t used=0;
 while(used<sizeof(answer)-1){if(transfer(fd,answer+used,1,0)){close(fd);goto error;}if(answer[used++]=='\n')break;}
 close(fd);
 if(!used||answer[used-1]!='\n'||sscanf(answer,"%c %f",&g->result,&g->confidence)!=2||
   (g->result!='P'&&g->result!='C'&&g->result!='N')||!isfinite(g->confidence)||g->confidence<0||g->confidence>1||
   ((g->result=='P'||g->result=='C')&&g->confidence<.25f))goto error;
 if(g->result=='N'){g->rejected++;return 0;}
 return 1;
error:
 g->result='E';g->errors++;fprintf(stderr,"person/cat guard unavailable; motion not confirmed\n");return 0;
}
