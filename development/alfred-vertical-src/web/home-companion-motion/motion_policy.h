// SPDX-License-Identifier: MIT
#ifndef THINKSMART_MOTION_POLICY_H
#define THINKSMART_MOTION_POLICY_H
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#define MOTION_CELLS 192
struct motion_policy {
 uint8_t previous[MOTION_CELLS];
 int initialized, changed_cells, cluster;
 unsigned history;
 double last_sample;
 float score, threshold, sensitivity_scale;
};
static int motion_float_cmp(const void *a, const void *b) {
 float x = *(const float *)a, y = *(const float *)b;
 return (x > y) - (x < y);
}
static float motion_median(float *v, int n) {
 qsort(v, n, sizeof(*v), motion_float_cmp);
 return n % 2 ? v[n / 2] : (v[n / 2 - 1] + v[n / 2]) * .5f;
}
static inline int motion_sample(struct motion_policy *p, const uint8_t *grid, double now) {
 float ratios[MOTION_CELLS], delta[MOTION_CELLS], scratch[MOTION_CELLS];
 int n = 0;
 p->changed_cells = p->cluster = 0; p->score = 0; p->threshold = 1.5f;
 if (!p->initialized || now <= p->last_sample || now - p->last_sample > 1.5) {
  p->history = 0;
  goto remember;
 }
 // Estimate global exposure change from lit cells; never divide dark cells.
 for (int i = 0; i < MOTION_CELLS; i++)
  if (p->previous[i] >= 4 && grid[i] >= 4) ratios[n++] = grid[i] / (float)p->previous[i];
 float scale = n >= 24 ? motion_median(ratios, n) : 1;
 scale = fmaxf(.5f, fminf(2, scale));
 for (int i = 0; i < MOTION_CELLS; i++) scratch[i] = delta[i] = grid[i] - p->previous[i] * scale;
 float offset = motion_median(scratch, MOTION_CELLS);
 for (int i = 0; i < MOTION_CELLS; i++) scratch[i] = fabsf(delta[i] -= offset);
 // Ignore single-level RAW quantisation; adapt to scene-wide sensor noise.
 p->threshold = fmaxf(1.5f, 4 * motion_median(scratch, MOTION_CELLS)) *
     (p->sensitivity_scale > 0 ? p->sensitivity_scale : 1);
 uint8_t mask[MOTION_CELLS], seen[MOTION_CELLS] = {0};
 for (int i = 0; i < MOTION_CELLS; i++) {
  mask[i] = fabsf(delta[i]) > p->threshold;
  p->changed_cells += mask[i];
  p->score += fabsf(delta[i]) / MOTION_CELLS;
 }
 // A moving edge changes adjacent cells in the same direction. Isolated
 // hot cells and uncorrelated dark noise do not form such a region.
 for (int i = 0; i < MOTION_CELLS; i++) {
  if (!mask[i] || seen[i]) continue;
  int queue[MOTION_CELLS], count = 1; queue[0] = i; seen[i] = 1;
  for (int j = 0; j < count; j++) {
   int cell = queue[j], next[4] = {cell - 16, cell + 16,
       cell % 16 ? cell - 1 : -1, cell % 16 < 15 ? cell + 1 : -1};
   for (int k = 0; k < 4; k++) {
    int v = next[k];
    if (v >= 0 && v < MOTION_CELLS && mask[v] && !seen[v] && delta[v] * delta[cell] > 0) {
     seen[v] = 1; queue[count++] = v;
    }
   }
  }
  if (count > p->cluster) p->cluster = count;
 }
 p->history = ((p->history << 1) | (p->changed_cells >= 6 && p->cluster >= 4)) & 7;
remember:
 memcpy(p->previous, grid, MOTION_CELLS);p->initialized = 1;p->last_sample = now;
 return ((p->history & 1) + ((p->history >> 1) & 1) + ((p->history >> 2) & 1)) >= 2;
}
#endif
