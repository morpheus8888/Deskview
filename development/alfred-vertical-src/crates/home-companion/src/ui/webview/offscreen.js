// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//
// Pauses the endless animations of Home Assistant's frontend that are off the screen (the energy
// card's flowing dots below the fold kept WebKit drawing 60 frames a second, ~20% of a core, for a
// picture that did not change) and plays them again when they come into view. Shadow trees
// included. Found again every 2 s for the first half minute (cards keep arriving after the page
// is ready), then every 10 s (views change, cards come and go); checked every second.
(function () {
  if (window.__hcOffscreen) return;
  window.__hcOffscreen = true;
  let endless = [];
  const find = () => {
    const found = [], seen = new Set();
    const remember = (a, e) => {
      if (!seen.has(a) && a.effect && a.effect.getComputedTiming().iterations === Infinity) {
        seen.add(a);
        found.push([a, e]);
      }
    };
    const walk = (root) => {
      // Query animations once per document/shadow root. Calling getAnimations() on every
      // element forces repeated style work on large dashboards (especially the forecast).
      const native = typeof root.getAnimations === 'function';
      if (native) {
        for (const a of root.getAnimations()) {
          const e = a.effect && a.effect.target;
          if (e && typeof e.getBoundingClientRect === 'function') remember(a, e);
        }
      }
      for (const e of root.querySelectorAll('*')) {
        if (!native && e.getAnimations) {
          for (const a of e.getAnimations()) remember(a, e);
        }
        if (e.shadowRoot) walk(e.shadowRoot);
      }
    };
    walk(document);
    endless = found;
  };
  const check = () => {
    const w = window.innerWidth, h = window.innerHeight;
    for (const [a, e] of endless) {
      const r = e.getBoundingClientRect();
      const seen = r.width > 0 && r.height > 0 && r.bottom > 0 && r.right > 0 && r.top < h && r.left < w;
      if (seen && a.playState === 'paused' && a.__hcPaused) {
        a.__hcPaused = false;
        a.play();
      } else if (!seen && a.playState === 'running') {
        a.__hcPaused = true;
        a.pause();
      }
    }
  };
  let n = 0;
  find();
  check();
  setInterval(() => {
    if (++n % (n < 30 ? 2 : 10) === 0) find();
    check();
  }, 1000);
})();
