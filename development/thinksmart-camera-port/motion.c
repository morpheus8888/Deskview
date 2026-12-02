// SPDX-License-Identifier: MIT
// Camera motion monitor using tsvcam's sampled RAW10 statistics, without RGB or JPEG output.
#define _GNU_SOURCE
#include "tsvcam.h"
#include "tsvsel.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/stat.h>
#include <math.h>
static volatile sig_atomic_t stopping;
static void stop(int sig) { (void)sig; stopping = 1; }
static double seconds(void) { struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts); return ts.tv_sec + ts.tv_nsec / 1e9; }
static int save(const char *path, int available, int covered, double last_motion, double score) {
 char temp[512];
 if (snprintf(temp, sizeof temp, "%s.new", path) >= (int)sizeof temp) return -1;
 FILE *f = fopen(temp, "w");
 if (!f) return -1;
 double now = seconds();
 fprintf(f, "{\"updated\":%.6f,\"available\":%s,\"covered\":%s,\"motion\":%s,\"last_motion\":%.6f,\"score\":%.4f}\n",
   now, available ? "true" : "false", covered ? "true" : "false",
   available && last_motion > 0 && now - last_motion < 3 ? "true" : "false", last_motion, score);
 int ok = fclose(f);
 if (ok || rename(temp, path)) return -1;
 return 0;
}
int main(int argc, char **argv) {
 if (argc < 2 || argc > 3) { fprintf(stderr, "usage: thinksmart-motion STATE_FILE [RUN_SECONDS]\n"); return 2; }
 signal(SIGTERM, stop); signal(SIGINT, stop);
 setvbuf(stderr, NULL, _IOLBF, 0);
 double start = seconds(), end = argc == 3 ? start + atof(argv[2]) : 0;
 double last_motion = 0, noise = 0.025;
 unsigned long frames = 0, detections = 0;
 while (!stopping && (!end || seconds() < end)) {
  int covered = tsvcam_cover_closed();
  if (covered) { save(argv[1], 0, covered > 0, last_motion, 0); usleep(500000); continue; }
  struct tsvcam_config cfg;
  tsvcam_config_default(&cfg, TSVCAM_MODE_BINNED, TSVCAM_OUT_HALF);
  cfg.min_fps = 2;
  int err;
  tsvcam *cam = tsvcam_open(&cfg, &err);
  if (!cam) { fprintf(stderr, "camera unavailable: %s\n", tsvcam_strerror(err)); save(argv[1], 0, err == TSVCAM_ECOVER, last_motion, 0); sleep(2); continue; }
  fprintf(stderr, "motion camera started: sampled 16x12 luma grid at 2 Hz; no images stored\n");
  tsvcam_settle(cam, 2000);
  struct tsvsel_cfg sc;
  tsvsel_defaults(&sc); sc.threshold = 0; sc.min_gap_s = 0; sc.idle_gap_s = 0; sc.max_s = 0; sc.max_frames = 0;
  struct tsvsel previous;
  tsvsel_init(&previous, &sc);
  double warm = seconds() + 3, next = seconds();
  int consecutive = 0, active_before = 0;
  while (!stopping && (!end || seconds() < end)) {
   double delay = next - seconds();
   if (delay > 0) usleep((useconds_t)(delay * 1e6));
   next = seconds() + .5;
   struct tsvcam_frame fr;
   err = tsvcam_next_grid(cam, &fr, 2000);
   if (err) { save(argv[1], 0, err == TSVCAM_ECOVER, last_motion, 0); break; }
   frames++;
   double now = seconds();
   float score = previous.have_ref ? tsvsel_score(&previous, fr.luma_grid) : 0;
   float threshold = fmaxf(.12f, noise * 3.5f);
   int change = now >= warm && score >= threshold && fr.mean > .002f;
   consecutive = change ? consecutive + 1 : 0;
   if (consecutive >= 2) { last_motion = now; detections++; }
   if (!change && score < .12f) noise += .03 * (score - noise);
   tsvsel_consider(&previous, fr.luma_grid, fr.timestamp_ns);
   int active = last_motion > 0 && now - last_motion < 3;
   if (active != active_before) fprintf(stderr, "motion %s score=%.3f threshold=%.3f noise=%.3f\n", active ? "detected" : "clear", score, threshold, noise);
   active_before = active;
   if (save(argv[1], 1, 0, last_motion, score)) { perror("motion state"); stopping = 1; }
  }
  tsvcam_close(cam);
 }
 save(argv[1], 0, 0, last_motion, 0);
 fprintf(stderr, "motion stopped: %lu samples, %lu movement samples, %.1f seconds\n", frames, detections, seconds() - start);
 return 0;
}
