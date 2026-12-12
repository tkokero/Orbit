const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const test = require('node:test');
const { rendererSource } = require('./prepare-ui.cjs');

const root = path.resolve(__dirname, '..');
const ui = path.join(rendererSource(), 'src/ui');
const read = name => fs.readFileSync(path.join(ui, name), 'utf8');

test('shared workspace navigation places Tools immediately after Library', () => {
  const source = read('workspaces.js').split('\n').find(line => line.includes('id="workspace-tabs"'));
  let markup;
  vm.runInNewContext(source, { document: { querySelector: () => ({ insertAdjacentHTML(position, html) { markup = html; } }) } });
  const order = [...markup.matchAll(/data-workspace="([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual(order, ['library', 'tools', 'store', 'downloads', 'friends']);
});

test('workspace file details repaint after an installed copy moves without changing game identity', () => {
  const source = read('workspace-ui.js');
  const start = source.indexOf('function detail(){');
  const end = source.indexOf('const active=host.contains', start);
  assert.ok(start >= 0 && end > start);
  const host = { childElementCount:0, hidden:true, dataset:{} };
  const game = {id:'fixture',title:'Fixture',installed:true,selected:'steam:123',versions:[{id:'steam:123',installed:true,location:'D:/Old'}]};
  const scope = { state:{games:[game]}, selected:game.id, details:new Map([[game.id,{versions:[{location:'D:/Cached'}]}]]),
    histories:new Map(), $w:()=>host, tab:'files', detailKey:'', unobserve(){} };
  vm.createContext(scope);
  vm.runInContext(source.slice(start,end) + '}\nglobalThis.inspect=detail;', scope);
  scope.inspect();
  const old = scope.detailKey;
  game.versions[0].location = 'F:/Moved';
  scope.inspect();
  assert.notEqual(scope.detailKey, old);
  assert.ok(scope.detailKey.includes('F:/Moved'));
  assert.ok(!scope.detailKey.includes('D:/Cached'));
  const moved = scope.detailKey;
  scope.inspect();
  assert.equal(scope.detailKey, moved);
});

function heroFixture() {
  const documentListeners = new Map();
  const document = {
    activeElement: null,
    addEventListener(type, listener) {
      const listeners = documentListeners.get(type) || [];
      listeners.push(listener);
      documentListeners.set(type, listeners);
    },
    querySelectorAll() { return []; }
  };
  const window = {};
  vm.runInNewContext(read('download-hero.js'), { window, document, state: { games: [] } });
  const buttons = ['steam-priority', 'details'].map(action => ({
    dataset: { dlAction: action },
    focus() { document.activeElement = this; }
  }));
  const trigger = {
    expanded: 'false',
    setAttribute(name, value) { this.expanded = value; },
    focus() { document.activeElement = this; }
  };
  const menu = {
    hidden: true,
    contains: node => buttons.includes(node),
    querySelectorAll() { return buttons; },
    querySelector() { return buttons[0]; }
  };
  const wrap = { querySelector: selector => selector === '[data-dl-overflow]' ? trigger : menu };
  for (const node of [trigger, ...buttons]) node.closest = selector => selector === '.download-overflow-wrap' ? wrap : selector === '[data-dl-action]' && buttons.includes(node) ? node : null;
  const listeners = {};
  const host = {
    dataset: {},
    contains: node => node === wrap,
    addEventListener(type, listener) { listeners[type] = listener; },
    querySelectorAll(selector) { return selector.includes('overflow-menu') ? [menu] : [trigger]; }
  };
  window.OrbitDownloadHero.bindActions(host, () => {});
  function key(value) {
    let prevented = false;
    listeners.keydown({
      target: document.activeElement,
      key: value,
      preventDefault() { prevented = true; },
      stopPropagation() {}
    });
    return prevented;
  }
  return { window, document, documentListeners, host, listeners, buttons, trigger, menu, key };
}

test('download menus support arrow keys, Home, End and Escape with focus restoration', () => {
  const h = heroFixture();
  h.trigger.focus();
  assert.equal(h.key('ArrowDown'), true);
  assert.equal(h.menu.hidden, false);
  assert.equal(h.document.activeElement, h.buttons[0]);
  h.key('End');
  assert.equal(h.document.activeElement, h.buttons[1]);
  h.key('Home');
  assert.equal(h.document.activeElement, h.buttons[0]);
  h.key('ArrowUp');
  assert.equal(h.document.activeElement, h.buttons[1]);
  h.key('Escape');
  assert.equal(h.menu.hidden, true);
  assert.equal(h.trigger.expanded, 'false');
  assert.equal(h.document.activeElement, h.trigger);
});

test('reopening download panels installs one document click listener', () => {
  const h = heroFixture();
  for (let i = 0; i < 25; i++) {
    h.window.OrbitDownloadHero.bindActions({ dataset: {}, addEventListener() {} }, () => {});
  }
  assert.equal(h.documentListeners.get('click').length, 1);
});

test('activating a download menu action returns focus to the visible trigger', async () => {
  const h = heroFixture();
  let commands = 0;
  h.window.orbit = { steamControl: async () => { commands++; } };
  h.buttons[0].dataset.dlApp = '123';
  h.trigger.focus();
  h.key('Home');
  h.buttons[0].focus();
  await h.listeners.click({ target: h.buttons[0] });
  assert.equal(commands, 1);
  assert.equal(h.menu.hidden, true);
  assert.equal(h.document.activeElement, h.trigger);
});

test('Tab starts from the menu trigger before normal browser focus navigation', () => {
  const h = heroFixture();
  h.trigger.focus();
  h.key('ArrowDown');
  assert.equal(h.key('Tab'), false);
  assert.equal(h.menu.hidden, true);
  assert.equal(h.document.activeElement, h.trigger);
});

test('progress refresh preserves action nodes and restores focus when Pause becomes Resume', () => {
  const document = { activeElement: null };
  const window = {};
  vm.runInNewContext(read('download-hero.js'), { window, document, state: { games: [] } });
  let buttons = [], replacements = 0;
  const actions = {
    contains: node => buttons.includes(node),
    set innerHTML(markup) {
      replacements++;
      buttons = [...markup.matchAll(/data-dl-action="([^"]+)"/g)].map(match => ({
        dataset: { dlAction: match[1] },
        focus() { document.activeElement = this; }
      }));
    },
    querySelectorAll() { return buttons; }
  };
  const nodes = new Map([['[data-banner-actions]', actions]]);
  const host = {
    dataset: {},
    classList: { toggle() {} },
    querySelector(selector) {
      if (selector === '.download-banner-art img' || selector === '.download-activity-canvas') return null;
      if (!nodes.has(selector)) {
        nodes.set(selector, { dataset: {}, setAttribute() {}, removeAttribute() {} });
      }
      return nodes.get(selector);
    }
  };
  const item = { key: 'game', title: 'Example', active: true };
  const pause = '<button data-dl-action="steam-pause">Pause</button>';
  window.OrbitDownloadHero.render(host, item, pause);
  const original = buttons[0];
  original.focus();
  window.OrbitDownloadHero.render(host, { ...item, done: 10 }, pause);
  assert.equal(replacements, 1);
  assert.equal(document.activeElement, original);
  window.OrbitDownloadHero.render(host, { ...item, paused: true }, '<button data-dl-action="steam-resume">Resume</button>');
  assert.equal(replacements, 2);
  assert.equal(document.activeElement, buttons[0]);
  assert.equal(document.activeElement.dataset.dlAction, 'steam-resume');
});

test('background download refresh never toggles the manual Refresh button', async () => {
  const source = read('steam-controls.js');
  const functionSource = source.split('\n').find(line => line.includes('async function refresh(connect=true)'));
  assert.ok(functionSource, 'The per-game refresh entry point must exist');
  let disabled = false;
  const writes = [];
  const button = {
    get disabled() { return disabled; },
    set disabled(value) { disabled = value; writes.push(value); }
  };
  const sandbox = {
    current: () => true,
    busy: false,
    connected: true,
    preview: null,
    appId: 123,
    d: { querySelector: () => button },
    status: {},
    paint() {},
    window: { orbit: {
      steamQueue: async () => ({ items: [{ appid: 123 }] }),
      steamBridge: async () => ({ connected: true, downloads: { items: [{ appid: 123 }] } })
    } }
  };
  vm.runInNewContext(functionSource + '\nglobalThis.refreshGame = refresh;', sandbox);
  await sandbox.refreshGame(false);
  assert.deepEqual(writes, []);
  await sandbox.refreshGame(true);
  assert.deepEqual(writes, [true, false]);
});

test('manual Steam refresh consumes its preview once and then requests fresh progress', async () => {
  const source = read('steam-controls.js');
  const refresh = source.split('\n').find(line => line.includes('async function refresh(connect=true)'));
  const painted = [];
  let requests = 0;
  const sandbox = {
    current: () => true, busy: false, connected: true, appId: 123,
    preview: { connected: true, downloads: { items: [{ appid: 123, downloaded_bytes: 1 }] } },
    d: { querySelector: () => ({ disabled: false }) }, status: {},
    paint: row => painted.push(row.downloaded_bytes),
    window: { orbit: { steamBridge: async () => {
      requests++;
      return { connected: true, downloads: { items: [{ appid: 123, downloaded_bytes: 99 }] } };
    } } }
  };
  vm.runInNewContext(refresh + '\nglobalThis.refreshGame = refresh;', sandbox);
  await sandbox.refreshGame();
  await sandbox.refreshGame();
  assert.equal(requests, 1);
  assert.deepEqual(painted, [1, 99]);
});

test('active native installer controls cancel instead of retrying', async () => {
  const source = read('workspace-pages.js');
  const start = source.indexOf("'transfer-controls':");
  const end = source.indexOf(",'friends-more':", start);
  const callback = source.slice(start + "'transfer-controls':".length, end);
  let cancelled = 0, retried = 0;
  const handler = vm.runInNewContext('(' + callback + ')', {
    state: { games: [] }, downloadData: { native: [{ id: 'fixture', phase: 'Download' }] },
    orbit: {
      cancelInstallerDownload: async () => { cancelled++; },
      retryInstallerDownload: async () => { retried++; }
    }, downloads() {}, message() {}
  });
  await handler({ dataset: { wsTransferId: 'native:fixture' } });
  assert.equal(cancelled, 1);
  assert.equal(retried, 0);
  const labelStart = source.indexOf('control.textContent=row.native?');
  const labelEnd = source.indexOf(';control.dataset', labelStart);
  const label = vm.runInNewContext('const control={},row={native:true},p={phase:"Download"};'
    + source.slice(labelStart, labelEnd) + ';control.textContent;');
  assert.equal(label, 'Cancel download');
});

test('a disconnected Steam panel reconnects when Steam becomes available', async () => {
  const source = read('steam-controls.js');
  const start = source.indexOf('  if(!s.connected){');
  const end = source.indexOf('  paintQueue(d,s);', start);
  assert.ok(start >= 0 && end > start);
  let poll, available = false, reconnects = 0;
  const origin = { isConnected: true };
  const tabs = {};
  const sandbox = {
    s: { connected: false },
    supported: undefined,
    d: {
      open: true,
      classList: { contains: () => false },
      querySelector(selector) {
        if (selector === '.steam-tabs') return tabs;
        if (selector === '.installation-body') return origin;
        return null;
      }
    },
    OrbitDownloadHero: {
      watch(host, callback, options) {
        assert.equal(host, tabs);
        assert.equal(options.interval, 5000);
        poll = callback;
      }
    },
    window: { orbit: { steamBridge: async () => ({ connected: available }) } },
    async panel() { reconnects++; }
  };
  vm.runInNewContext('function connectPanel(){\n' + source.slice(start, end) + '\n}\nconnectPanel();', sandbox);
  await poll();
  assert.equal(reconnects, 0);
  available = true;
  await poll();
  assert.equal(reconnects, 1);
  origin.isConnected = false;
  await poll();
  assert.equal(reconnects, 1);
});

test('ambiguous launch choices display their executable details', () => {
  const source = read('features.js');
  const cardSource = source.split('\n').find(line => line.includes('const card=(m,fallback=false)'));
  assert.ok(cardSource);
  const card = vm.runInNewContext(cardSource + '\ncard;', {
    selected: 'steam:123:0', esc: String, launchModeIcon: () => ''
  });
  assert.match(card({ id: 'steam:123:0', label: 'Launch · Option 1', detail: 'Game.exe --safe' }), /Game.exe --safe/);
});

test('featured download actions resolve the latest snapshot after a different game becomes active', () => {
  const source = read('workspace-pages.js');
  const callback = source.split('\n').find(line => line.includes('OrbitDownloadHero.bindActions(heroEl,'));
  const latest = { id: 'second', versionId: 'steam:second' };
  let handler, selected;
  vm.runInNewContext(callback, {
    heroEl: {},
    data: { items: [{ id: 'first', versionId: 'steam:first' }] },
    downloadData: { items: [latest] },
    OrbitDownloadHero: { bindActions(host, fn) { handler = fn; } },
    OrbitInstall: { transfer(item) { selected = item; } },
    downloads() {}
  });
  handler('transfer', latest.versionId);
  assert.equal(selected, latest);
});

test('Play shows feedback before a delayed Steam mode request and sends promptOnly', async () => {
  const source = read('app.js');
  const functionSource = source.slice(source.indexOf('async function play(id,mode){'), source.indexOf('\nfunction resetPage'));
  let release, started = false, dismissed = false, calls = 0;
  const modeRequest = new Promise(resolve => { release = resolve; });
  const sandbox = {
    launchRequests: new Set(),
    state: { games: [{ id: 'game', versions: [{ source: 'Steam' }] }] },
    action: () => 'Play',
    window: {
      orbitLaunch: {
        pending: () => false,
        start() { started = true; },
        dismiss() { dismissed = true; }
      },
      orbit: {
        launchChoices(id, base, promptOnly) {
          calls++;
          assert.equal(started, true);
          assert.equal(promptOnly, true);
          return modeRequest;
        }
      },
      orbitFeatures: { chooseLaunch() {} }
    }
  };
  vm.runInNewContext(functionSource, sandbox);
  const pending = sandbox.play('game');
  assert.equal(started, true);
  assert.equal(calls, 1);
  release({ ask: true });
  await pending;
  assert.equal(dismissed, true);
  assert.equal(sandbox.launchRequests.size, 0);
});

test('the owning Tauri bridge forwards the promptOnly launch argument', () => {
  const source = fs.readFileSync(path.join(root, 'bridge/tauri-bridge.js'), 'utf8');
  const start = source.indexOf('const shapedArgs=');
  const end = source.indexOf('\n  let releaseUi', start);
  assert.ok(start >= 0 && end > start);
  const shaped = vm.runInNewContext(source.slice(start, end) + '\nshapedArgs;');
  assert.deepEqual(Array.from(shaped.launchChoices('game', false, true)), ['game', false, true]);
});

test('open dialogs protect the renderer and closing the final dialog releases it in order', async () => {
  const source = fs.readFileSync(path.join(root, 'bridge/tauri-bridge.js'), 'utf8');
  const start = source.indexOf('  function trackRendererDialogs(){');
  const end = source.indexOf('  const unavailableControls', start);
  assert.ok(start >= 0 && end > start);
  let observer, busy = false, finish;
  const calls = [], errors = [];
  const document = { body: {}, querySelector: () => busy ? {} : null };
  const sandbox = {
    document, errors,
    MutationObserver: class {
      constructor(callback) { observer = callback; }
      observe() {}
    },
    call(name, args) {
      assert.equal(name, 'app:renderer-busy');
      calls.push(args[0]);
      if (calls.length === 1) return new Promise(resolve => { finish = resolve; });
      return Promise.resolve();
    }
  };
  vm.runInNewContext(source.slice(start, end), sandbox);
  await new Promise(resolve => setImmediate(resolve));
  busy = true;
  observer([{ type: 'attributes', target: { tagName: 'DIALOG' } }]);
  busy = false;
  observer([{ type: 'attributes', target: { tagName: 'DIALOG' } }]);
  assert.deepEqual(calls, [false], 'New states must wait for the previous native notification');
  finish();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, [false, true, false]);
  assert.deepEqual(errors, []);
});

test('wishlist results and errors cannot replace a newer region request', async () => {
  const source = read('library-plus.js');
  const start = source.indexOf(' async function loadWishlist(');
  const end = source.indexOf(' async function wishes(', start);
  assert.ok(start >= 0 && end > start);
  const painted = [];
  const sandbox = { paint: (root, view, data) => painted.push(data) };
  vm.runInNewContext(source.slice(start, end), sandbox);
  const root = { isConnected: true }, view = { region: 'JP', request: 0 };
  let japanese, british, rejectOld;
  const older = sandbox.loadWishlist(root, view, country => {
    assert.equal(country, 'JP');
    return new Promise(resolve => { japanese = resolve; });
  });
  view.region = 'GB';
  const newer = sandbox.loadWishlist(root, view, country => {
    assert.equal(country, 'GB');
    return new Promise(resolve => { british = resolve; });
  });
  british('British prices'); await newer;
  japanese('Japanese prices'); await older;
  assert.deepEqual(painted, ['British prices']);
  const staleError = sandbox.loadWishlist(root, view, () => new Promise((resolve, reject) => { rejectOld = reject; }));
  await sandbox.loadWishlist(root, view, async () => 'Fresh prices');
  rejectOld(Error('Old connection error')); await staleError;
  assert.deepEqual(painted, ['British prices', 'Fresh prices']);
  root.isConnected = false;
  await sandbox.loadWishlist(root, view, async () => 'Closed panel prices');
  assert.equal(painted.length, 2);
});

test('late Radar saves update data without closing a replacement popup', async () => {
  const lines = read('release-calendar.js').split('\n');
  const owns = lines.find(line => line.includes('const ownsModal='));
  const submit = lines.find(line => line.includes('form.onsubmit=async'));
  assert.ok(owns && submit);
  let complete, closed = 0, paints = 0;
  const button = { disabled: false, isConnected: true };
  const dialog = { open: true, classList: { contains: () => false } };
  const form = {
    isConnected: true,
    elements: Object.fromEntries(['title','date','platforms','url'].map(key => [key, { value: key }])),
    closest: () => dialog,
    querySelector: () => button
  };
  const sandbox = {
    form, game: {}, preview: '', data: null, selected: '', error: {},
    window: { orbit: { saveUpcoming: () => new Promise(resolve => { complete = resolve; }) } },
    closeModal() { closed++; }, paint() { paints++; }
  };
  vm.runInNewContext(owns + '\n' + submit, sandbox);
  const pending = form.onsubmit({ preventDefault() {} });
  form.isConnected = false;
  complete('Saved calendar'); await pending;
  assert.equal(closed, 0);
  assert.equal(sandbox.data, 'Saved calendar');
  assert.equal(paints, 1);
});

test('native download contract accepts both active phase spellings and current speed', () => {
  const lines = read('library-care.js').split('\n');
  const helpers = lines.filter(line => /const nativeDownload(?:Active|Rate)=/.test(line));
  assert.equal(helpers.length, 2);
  const api = vm.runInNewContext(helpers.join('\n') + '\n({active:nativeDownloadActive,rate:nativeDownloadRate});');
  assert.equal(api.active({ phase: 'Download' }), true);
  assert.equal(api.active({ phase: 'Downloading' }), true);
  assert.equal(api.active({ phase: 'Failed' }), false);
  assert.equal(api.rate({ bytesPerSecond: 0, rate: 999 }), 0);
  assert.equal(api.rate({ bytesPerSecond: 123 }), 123);
  assert.equal(api.rate({ rate: 456 }), 456);
});

function artworkFixture() {
  const source = fs.readFileSync(path.join(root, 'bridge/tauri-bridge.js'), 'utf8');
  const cache = source.slice(source.indexOf('  const artCache=new Map();'), source.indexOf('  function prewarmGames('));
  const setter = source.slice(source.indexOf('  const origDescriptor='), source.indexOf('  const origObserve='));
  assert.ok(cache.includes('function fetchArt') && setter.includes('Object.defineProperty'));
  const images = [], requests = new Map(), revoked = [];
  let nextUrl = 0;
  class Img {
    constructor() { this.attributes = new Map(); this.dataset = {}; this.classList = { add() {} }; this.isConnected = true; images.push(this); }
    set src(value) { this.attributes.set('src', String(value)); }
    get src() { return this.attributes.get('src') || ''; }
    get currentSrc() { return this.src; }
    getAttribute(key) { return this.attributes.get(key) || null; }
    removeAttribute(key) { this.attributes.delete(key); }
  }
  const sandbox = {
    window: {}, HTMLImageElement: Img, Uint8Array, Blob, setTimeout, clearTimeout,
    document: { querySelectorAll: () => images.filter(img => img.isConnected) },
    URL: { createObjectURL: () => 'blob:fixture-' + (++nextUrl), revokeObjectURL: url => revoked.push(url) },
    invoke(name, args) { return new Promise(resolve => requests.set(args.id, resolve)); }
  };
  vm.runInNewContext('let releaseArtworkCache=()=>{};\n' + cache + '\n' + setter + '\nglobalThis.cacheApi={fetchArt,artCache,trim:()=>releaseArtworkCache(),limit:ART_CACHE_LIMIT};', sandbox);
  return { ...sandbox.cacheApi, Img, requests, revoked, images };
}

test('late artwork cannot overwrite a newer image or repopulate a released image', async () => {
  const h = artworkFixture(), img = new h.Img();
  const a = '/__orbit_steam_art/111/library_hero.jpg', b = '/__orbit_steam_art/222/library_hero.jpg';
  img.src = a; img.src = b;
  h.requests.get('222')([137,80]);
  await new Promise(resolve => setImmediate(resolve));
  const current = img.src;
  h.requests.get('111')([137,80]);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(img.src, current);
  img.src = '/__orbit_steam_art/333/library_hero.jpg';
  img.removeAttribute('src');
  h.requests.get('333')([137,80]);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(img.getAttribute('src'), null);
  h.trim();
});

test('artwork cache is bounded and trimming preserves in-use images while releasing unused URLs', async () => {
  const h = artworkFixture();
  for (let n = 0; n < 160; n++) {
    const pending = h.fetchArt('/__orbit_steam_art/' + n + '/library_600x900.jpg');
    h.requests.get(String(n))([137,80]); await pending;
  }
  await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(h.artCache.size <= h.limit);
  const image = new h.Img(), source = [...h.artCache.keys()].at(-1);
  image.src = source;
  const pinnedUrl = image.src;
  h.trim();
  assert.equal(h.artCache.size, 1);
  assert.equal(h.revoked.includes(pinnedUrl), false);
  image.isConnected = false;
  h.trim();
  assert.equal(h.artCache.size, 0);
  assert.equal(h.revoked.includes(pinnedUrl), true);
  assert.equal(new Set(h.revoked).size, h.revoked.length);
});
