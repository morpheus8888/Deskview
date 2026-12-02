// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
// On-demand JPEGs from the motion owner's frame. Never open a second camera or retain an image.
#define _GNU_SOURCE
#include "camera_api.h"
#include <arpa/inet.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <unistd.h>
#include <errno.h>
#include <string.h>
#include <stdint.h>

int camera_api_open(const char *path) {
 int fd=socket(AF_UNIX,SOCK_STREAM|SOCK_CLOEXEC|SOCK_NONBLOCK,0);
 if(fd<0)return -1;
 struct sockaddr_un addr={.sun_family=AF_UNIX};
 if(strlen(path)>=sizeof(addr.sun_path)){close(fd);return -1;}
 strcpy(addr.sun_path,path);
 // Runtime directory is private to this service's user.
 unlink(path);
 if(bind(fd,(struct sockaddr *)&addr,sizeof(addr))||chmod(path,0600)||listen(fd,2)){
  close(fd);unlink(path);return -1;
 }
 return fd;
}
static int send_all(int fd,const void *data,size_t size){
 const unsigned char *p=data;
 while(size){ssize_t n=send(fd,p,size,MSG_NOSIGNAL);
  if(n<0&&errno==EINTR)continue;
  if(n<=0)return -1;
  p+=n;size-=n;
 }return 0;
}
void camera_api_poll(int listener,tsvcam *cam,struct tsvcam_frame *frame){
 if(listener<0)return;
 // At most one request per motion sample. Slow consumers cannot stall acquisition indefinitely.
 int fd=accept4(listener,NULL,NULL,SOCK_CLOEXEC);
 if(fd<0)return;
 struct timeval timeout={.tv_sec=0,.tv_usec=200000};
 setsockopt(fd,SOL_SOCKET,SO_SNDTIMEO,&timeout,sizeof(timeout));
 const uint8_t *jpeg=NULL;size_t size=0;
 if(cam&&frame&&tsvcam_cover_closed()==0){
  if(tsvcam_snapshot(cam,frame,75,&jpeg,&size)||size>2*1024*1024||tsvcam_cover_closed()!=0)size=0;
 }
 uint32_t header=htonl(size);
 if(!send_all(fd,&header,sizeof(header))&&size)send_all(fd,jpeg,size);
 close(fd);
}
void camera_api_close(int listener,const char *path){
 if(listener>=0){close(listener);unlink(path);}
}
