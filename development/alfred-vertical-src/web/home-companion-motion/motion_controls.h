// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
#ifndef THINKSMART_MOTION_CONTROLS_H
#define THINKSMART_MOTION_CONTROLS_H
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>
#include <errno.h>
static const char *motion_space(const char *p){while(isspace((unsigned char)*p))p++;return p;}
static inline int motion_controls_parse(const char *text,int *sensitivity){
 const char *p=motion_space(text);if(*p++!='{')return 0;p=motion_space(p);
 const char key[]="\"sensitivity\"";if(strncmp(p,key,sizeof key-1))return 0;p=motion_space(p+sizeof key-1);if(*p++!=':')return 0;p=motion_space(p);
 errno=0;char *end;long value=strtol(p,&end,10);if(end==p||errno||value<0||value>100)return 0;
 p=motion_space(end);if(*p++!='}'||*motion_space(p))return 0;
 *sensitivity=value;return 1;
}
static inline int motion_controls_load(const char *path,int current){
 FILE *f=fopen(path,"r");if(!f)return current;
 char data[256];size_t n=fread(data,1,sizeof data-1,f);int extra=fgetc(f);fclose(f);
 if(extra!=EOF)return current;
 data[n]=0;int value=current;motion_controls_parse(data,&value);return value;
}
#endif
