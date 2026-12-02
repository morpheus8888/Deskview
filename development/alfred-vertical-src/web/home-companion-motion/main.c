// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
// RAW10 grid motion monitor; optional date-limited snapshots of event frames.
#define _GNU_SOURCE
#include "tsvcam.h"
#include "motion_policy.h"
#include "motion_debug.h"
#include "vision_guard.h"
#include "motion_controls.h"
#include "camera_api.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/stat.h>
#include <math.h>
static volatile sig_atomic_t stopping;
static struct vision_guard guard;
static int sensitivity = 50;
static double last_raw_motion, last_person_motion, last_cat_motion;
static void stop(int sig) { (void)sig; stopping = 1; }
static double seconds(void) { struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts); return ts.tv_sec + ts.tv_nsec / 1e9; }
static int save(const char *path, int available, int covered, double last_motion, double score, const struct motion_policy *policy) {
 char temp[512];
 if (snprintf(temp, sizeof temp, "%s.new", path) >= (int)sizeof temp) return -1;
 FILE *f = fopen(temp, "w");
 if (!f) return -1;
 double now = seconds();
 int raw_available=available;
 available = available && guard.socket && guard.result != 'E';
 fprintf(f, "{\"updated\":%.6f,\"available\":%s,\"covered\":%s,\"motion\":%s,\"last_motion\":%.6f,\"score\":%.4f,\"revision\":\"tunable-v5\",\"changed_cells\":%d,\"cluster\":%d,\"threshold\":%.3f,\"object\":\"%c\",\"confidence\":%.4f,\"rejected\":%u,\"vision_errors\":%u,\"sensitivity\":%d,\"last_raw_motion\":%.6f,\"last_person_motion\":%.6f,\"last_cat_motion\":%.6f,\"raw_available\":%s,\"raw_motion\":%s,\"human_motion\":%s,\"cat_motion\":%s}\n",
   now, available ? "true" : "false", covered ? "true" : "false",
   available && last_motion > 0 && now - last_motion < 3 ? "true" : "false", last_motion, score, policy ? policy->changed_cells : 0, policy ? policy->cluster : 0, policy ? policy->threshold : 0, guard.result ? guard.result : '-', guard.confidence, guard.rejected, guard.errors, sensitivity, last_raw_motion, last_person_motion, last_cat_motion, raw_available ? "true" : "false",
   last_raw_motion > 0 && now-last_raw_motion < 3 ? "true" : "false",
   last_person_motion > 0 && now-last_person_motion < 3 ? "true" : "false",
   last_cat_motion > 0 && now-last_cat_motion < 3 ? "true" : "false");
 int ok = fclose(f);
 if (ok || rename(temp, path)) return -1;
 return 0;
}
int main(int argc, char **argv) {
 if (argc < 2 || argc > 3) { fprintf(stderr, "usage: thinksmart-motion STATE_FILE [RUN_SECONDS]\n"); return 2; }
 struct motion_debug debug; motion_debug_init(&debug);
 guard.socket=getenv("THINKSMART_VISION_SOCKET");
 if(!guard.socket){guard.result='E';guard.errors=1;fprintf(stderr,"person/cat guard configuration missing\n");}
 signal(SIGTERM, stop); signal(SIGINT, stop);
 setvbuf(stderr, NULL, _IOLBF, 0);
 const char *camera_path="/run/thinksmart-motion/camera.sock";
 int camera_listener=camera_api_open(camera_path);
 if(camera_listener<0)perror("camera API socket");
 double start = seconds(), end = argc == 3 ? start + atof(argv[2]) : 0;
 double last_motion = 0;
 unsigned long frames = 0, detections = 0;
 while (!stopping && (!end || seconds() < end)) {
  int covered = tsvcam_cover_closed();
  if (covered) { camera_api_poll(camera_listener,NULL,NULL); save(argv[1], 0, covered > 0, last_motion, 0, NULL); usleep(500000); continue; }
  struct tsvcam_config cfg;
  tsvcam_config_default(&cfg, TSVCAM_MODE_BINNED, TSVCAM_OUT_HALF);
  cfg.min_fps = 2;
  cfg.rotate = 270; // Preserve the upright native ESPHome camera.
  int err;
  tsvcam *cam = tsvcam_open(&cfg, &err);
  if (!cam) { camera_api_poll(camera_listener,NULL,NULL); fprintf(stderr, "camera unavailable: %s\n", tsvcam_strerror(err)); save(argv[1], 0, err == TSVCAM_ECOVER, last_motion, 0, NULL); sleep(2); continue; }
  fprintf(stderr, "motion camera started: tunable-v5, 16x12 grid at 2 Hz; photo debug only when explicitly enabled\n");
  tsvcam_settle(cam, 2000);
  struct motion_policy policy = {0};
  double warm = seconds() + 3, next = seconds();
  int active_before = 0;
  while (!stopping && (!end || seconds() < end)) {
   double delay = next - seconds();
   if (delay > 0) usleep((useconds_t)(delay * 1e6));
   next = seconds() + .5;
   struct tsvcam_frame fr;
   tsvcam_keep_raw(cam, guard.socket || motion_debug_enabled(&debug, time(NULL)));
   err = tsvcam_next_grid(cam, &fr, 2000);
   if (err) { camera_api_poll(camera_listener,NULL,NULL); save(argv[1], 0, err == TSVCAM_ECOVER, last_motion, 0, NULL); break; }
   frames++;
   double now = seconds();
   const char *controls = getenv("THINKSMART_MOTION_SETTINGS");
   int level = motion_controls_load(controls ? controls : "/var/lib/home-companion/motion-settings.json", sensitivity);
   if(level != sensitivity){sensitivity=level;policy.history=0;guard.checked_at=0;}
   policy.sensitivity_scale=powf(2, (50-sensitivity)/50.0f);
   int detected = motion_sample(&policy, fr.luma_grid, now);
   if (now < warm) policy.history = 0;
   else if(detected){
    last_raw_motion=now;
    if(vision_guard_check(&guard,cam,&fr,now)){
     last_motion=seconds();detections++;
     if(guard.result=='P')last_person_motion=last_motion;
     if(guard.result=='C')last_cat_motion=last_motion;
    }
   }
   float score = policy.score, threshold = policy.threshold;
   int active = last_motion > 0 && seconds() - last_motion < 3;
   if (active != active_before) fprintf(stderr, "motion %s score=%.3f threshold=%.3f cells=%d cluster=%d\n", active ? "detected" : "clear", score, threshold, policy.changed_cells, policy.cluster);
   debug.object = guard.result; debug.confidence = guard.confidence; debug.sensitivity = sensitivity;
   motion_debug_sample(&debug, cam, &fr, &policy, detected && now >= warm, active && !active_before);
   camera_api_poll(camera_listener,cam,&fr);
   active_before = active;
   if (save(argv[1], 1, 0, last_motion, score, &policy)) { perror("motion state"); stopping = 1; }
  }
  tsvcam_close(cam);
 }
 camera_api_close(camera_listener,camera_path);
 save(argv[1], 0, 0, last_motion, 0, NULL);
 fprintf(stderr, "motion stopped: %lu samples, %lu movement samples, %.1f seconds\n", frames, detections, seconds() - start);
 return 0;
}
