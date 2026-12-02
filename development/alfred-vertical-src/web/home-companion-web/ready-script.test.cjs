// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

// Exercise the actual C-embedded script, not a separate copy of the readiness logic.
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const vm = require('node:vm');
const test = require('node:test');
const assert = require('node:assert/strict');
const source = readFileSync(join(__dirname, 'main.c'), 'utf8');
const block = source.match(/static const char ready_script\[\] =([\s\S]*?);\n/)[1];
const script = [...block.matchAll(/^\s*("(?:[^"\\]|\\.)*")\s*;?$/gm)]
  .map((m) => JSON.parse(m[1])).join('');

function element(localName, children = [], shadow = null) {
  return {
    localName, children, shadowRoot: shadow, hidden: false,
    querySelector(selector) {
      const tags = selector.split(',').map((s) => s.trim());
      for (const child of this.children) {
        if (tags.includes(child.localName)) return child;
        const found = child.querySelector(selector);
        if (found) return found;
      }
      return null;
    },
  };
}
const shadow = (...children) => element('#shadow-root', children);
function page({ layout = 'hui-masonry-view', count = 12, legacy = false } = {}) {
  const view = element(layout, [], shadow(...Array.from({ length: count }, () => element('div'))));
  const host = element('hui-view', [view]);
  const ui = element('hui-root', [], shadow(legacy ? view : host));
  const panel = element('ha-panel-lovelace', [], shadow(ui));
  const resolver = element('partial-panel-resolver', [panel]);
  const main = element('home-assistant-main', [], shadow(resolver));
  const ha = element('home-assistant', [], shadow(main));
  return { ha, main, resolver, panel, ui, host, view };
}
function run(children = []) {
  let now = 0, next = 0;
  const messages = [], timers = new Map(), listeners = new Map();
  const document = element('#document', children);
  document.addEventListener = (name, fn) => listeners.set(name, fn);
  document.removeEventListener = (name, fn) => {
    if (listeners.get(name) === fn) listeners.delete(name);
  };
  vm.runInNewContext(script, {
    document, performance: { now: () => now },
    window: { webkit: { messageHandlers: { hc: { postMessage: (m) => messages.push(m) } } } },
    setTimeout: (fn, delay) => { const id = ++next; timers.set(id, { fn, at: now + delay }); return id; },
    clearTimeout: (id) => timers.delete(id),
  });
  return {
    document, messages, timers, listeners,
    advance(ms) {
      const end = now + ms;
      for (;;) {
        const due = [...timers.entries()].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        const [id, t] = due; timers.delete(id); now = t.at; t.fn();
      }
      now = end;
    },
    panelReady(path) { listeners.get('hass-panel-ready')?.({ composedPath: () => path }); },
  };
}
function ready(r) { return r.messages.filter((m) => m.startsWith('ready ')); }

test('the actual five-card dashboard has only 12 layout elements and is ready', () => {
  const p = page(); const r = run([p.ha]);
  assert.equal(ready(r).length, 1);
  assert.equal(r.timers.size, 0);
  assert.equal(r.listeners.size, 0);
});
for (const layout of ['hui-sections-view', 'hui-panel-view', 'hui-sidebar-view', 'custom-layout-view']) {
  test(`${layout}: one rendered container is enough, independently of card count`, () => {
    assert.equal(ready(run([page({ layout, count: 1 }).ha])).length, 1);
  });
}
test('legacy layouts directly below hui-root remain supported', () => {
  assert.equal(ready(run([page({ legacy: true, count: 1 }).ha])).length, 1);
});
test('an empty dashboard with a rendered layout container is ready', () => {
  const p = page({ count: 1 }); p.view.shadowRoot.children[0].children = [];
  assert.equal(ready(run([p.ha])).length, 1);
});
test('a layout with only styles or an uninitialized custom element is not ready', () => {
  const p = page({ count: 0 }); p.view.shadowRoot.children.push(element('style'));
  const r = run([p.ha]); r.advance(1000); assert.deepEqual(r.messages, []);
  p.view.shadowRoot = null; r.advance(1000); assert.deepEqual(r.messages, []);
});
test('a custom layout rendering into light DOM is supported', () => {
  const p = page({ layout: 'custom-layout-view' });
  p.view.shadowRoot = null; p.view.children.push(element('canvas'));
  assert.equal(ready(run([p.ha])).length, 1);
});
test('the shell, toolbar, and sidebar never substitute for a loaded view', () => {
  const p = page(); p.ui.shadowRoot.children = [element('ha-app-layout', [element('ha-sidebar')])];
  const r = run([p.ha]); r.advance(90000);
  assert.deepEqual(r.messages, ['timeout']);
});
test('navigation skeletons and login pages do not become ready on HTTP load alone', () => {
  for (const children of [[], [element('ha-authorize')], [element('home-assistant')]]) {
    const r = run(children); r.advance(90000); assert.deepEqual(r.messages, ['timeout']);
  }
});
test('a slow or reconnecting page reports one timeout and later recovers', () => {
  const r = run(); r.advance(120000); assert.deepEqual(r.messages, ['timeout']);
  r.document.children.push(page().ha); r.advance(1000);
  assert.equal(ready(r).length, 1); assert.equal(r.timers.size, 0);
  r.advance(120000); assert.equal(r.messages.length, 2);
});
test('only the active panel can signal native readiness; report it once', () => {
  const p = page({ count: 0 }); const r = run([p.ha]);
  r.panelReady([element('ha-sidebar'), p.main]); assert.deepEqual(r.messages, []);
  r.panelReady([p.panel, p.main]); assert.equal(ready(r).length, 1);
  r.panelReady([p.panel]); r.advance(120000);
  assert.equal(ready(r).length, 1); assert.equal(r.timers.size, 0);
});
test('a small non-Lovelace panel works without counting hundreds of nodes', () => {
  const p = page(); p.panel.localName = 'ha-panel-profile';
  p.panel.shadowRoot.children = [element('div')];
  assert.equal(ready(run([p.ha])).length, 1);
});
test('a non-Lovelace loading spinner is not ready', () => {
  const p = page(); p.panel.localName = 'ha-panel-profile';
  p.panel.shadowRoot.children = [element('style'), element('ha-circular-progress')];
  const r = run([p.ha]); r.advance(90000); assert.deepEqual(r.messages, ['timeout']);
});
test('hidden stale panels do not supply readiness for the active panel', () => {
  const p = page(); p.panel.hidden = true;
  const current = element('ha-panel-config'); p.resolver.children.push(current);
  const r = run([p.ha]); r.advance(1000); assert.deepEqual(r.messages, []);
  r.panelReady([p.panel]); assert.deepEqual(r.messages, []);
  r.panelReady([current]); assert.equal(ready(r).length, 1);
});
