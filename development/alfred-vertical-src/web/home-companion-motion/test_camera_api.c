// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#define _GNU_SOURCE
#include "camera_api.h"
#include <assert.h>
#include <arpa/inet.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
static int covered,calls,fail,close_during;
int tsvcam_cover_closed(void){return covered;}
int tsvcam_snapshot(tsvcam *cam,struct tsvcam_frame *f,int q,const uint8_t **jpeg,size_t *size){
 (void)cam;(void)f;assert(q<=80);calls++;
 static const uint8_t data[]={255,216,255,217};*jpeg=data;*size=sizeof(data);
 if(close_during)covered=1;
 return fail ? -1 : 0;
}
static void request(int listener,const char *path,int expected,tsvcam *cam){
 int client=socket(AF_UNIX,SOCK_STREAM,0);assert(client>=0);
 struct sockaddr_un addr={.sun_family=AF_UNIX};strcpy(addr.sun_path,path);
 assert(connect(client,(struct sockaddr *)&addr,sizeof(addr))==0);
 struct tsvcam_frame frame={0};camera_api_poll(listener,cam,&frame);
 uint32_t size;assert(recv(client,&size,4,MSG_WAITALL)==4);assert(ntohl(size)==(unsigned)expected);
 if(expected){unsigned char jpeg[4];assert(recv(client,jpeg,4,MSG_WAITALL)==4);assert(jpeg[0]==255&&jpeg[1]==216);}
 close(client);
}
int main(void){
 char folder[]="/tmp/thinksmart-camera-api-XXXXXX";assert(mkdtemp(folder));
 char path[108];snprintf(path,sizeof(path),"%s/camera.sock",folder);
 int listener=camera_api_open(path);assert(listener>=0);
 struct stat st;assert(stat(path,&st)==0&&(st.st_mode&0777)==0600);
 tsvcam *cam=(tsvcam *)1;struct tsvcam_frame frame={0};
 camera_api_poll(listener,cam,&frame);assert(calls==0); // idle never converts or stores an image
 request(listener,path,4,cam);assert(calls==1);
 covered=1;request(listener,path,0,cam);assert(calls==1);
 covered=0;close_during=1;request(listener,path,0,cam);assert(calls==2);
 covered=0;close_during=0;fail=1;request(listener,path,0,cam);assert(calls==3);
 fail=0;request(listener,path,0,NULL);assert(calls==3);
 request(listener,path,4,cam);assert(calls==4);
 camera_api_close(listener,path);assert(access(path,F_OK)!=0);assert(rmdir(folder)==0);
 puts("PASS: demand-only acquisition, private socket, cover before/during capture, capture errors, unavailable and recovery");
 return 0;
}
