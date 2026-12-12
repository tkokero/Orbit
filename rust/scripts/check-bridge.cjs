/* Static checks for staging and bridge names. The native runtime is checked separately. */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { attribute, filesIn, rendererSource, sha256 } = require('./prepare-ui.cjs');

const root = path.resolve(__dirname, '..');
const source = rendererSource();
const web = path.join(root, 'web');
const read = file => fs.readFileSync(path.join(web, file), 'utf8');
const json = file => JSON.parse(fs.readFileSync(path.join(root, file), 'utf8'));
const original = fs.readFileSync(path.join(source, 'src/ui/index.html'), 'utf8');
const html = read('index.html');
const scripts = json('web/ui-scripts.json');
const contract = json('bridge-contract.json');
const manifest = json('renderer-assets.json');
const checks = [];
const tags = (text, name) => [...text.matchAll(new RegExp('<' + name + '\\b(?:[^<>"\']|"[^"]*"|\'[^\']*\')*>', 'gi'))].map(match => match[0]);

function check(name, run) {
  run();
  checks.push({ name, passed: true });
}

const origin = 'https://tauri.localhost';
function localAsset(from, ref) {
  if (!ref || ref.startsWith('#')) return;
  const url = new URL(ref, origin + '/' + from);
  if (url.origin !== origin) return;
  const file = decodeURIComponent(url.pathname).replace(/^\//, '');
  assert.ok(fs.existsSync(path.join(web, file)), from + ' references missing ' + ref + ' (' + file + ')');
}

check('Every original UI script loads once, with deferred scripts last', () => {
  const declared = tags(original, 'script').map(script => ({
    name: attribute(script, 'src'), deferred: /\sdefer(?:[\s=>]|$)/i.test(script)
  }));
  assert.ok(declared.every(script => script.name));
  assert.deepEqual(scripts, [...declared.filter(script => !script.deferred), ...declared.filter(script => script.deferred)].map(script => script.name));
  assert.equal(new Set(scripts).size, scripts.length);
  for (const file of scripts) {
    localAsset('index.html', file);
    new vm.Script(read(file), { filename: file });
  }
});

check('The desktop markup stays identical apart from its bridge, CSP, and font preload', () => {
  assert.deepEqual(tags(html, 'script').map(tag => attribute(tag, 'src')), ['tauri-bridge.js']);
  assert.equal(tags(html, 'link').length, tags(original, 'link').length);
  const selectedFont = tags(html, 'link').find(tag => attribute(tag, 'as') === 'font');
  assert.ok(selectedFont);
  assert.equal(attribute(selectedFont, 'crossorigin'), 'anonymous');
  localAsset('index.html', attribute(selectedFont, 'href'));
  const preservedMarkup = text => text
    .replace(/<script\b[^<>]*>[\s\S]*?<\/script\s*>/gi, '')
    .replace(/<meta\b[^<>]*>/gi, tag => attribute(tag, 'http-equiv')?.toLowerCase() === 'content-security-policy' ? '' : tag)
    .replace(/(<link\b[^<>]*)\scrossorigin="anonymous">/gi, '$1>');
  assert.equal(preservedMarkup(html), preservedMarkup(original));
  assert.ok(!fs.existsSync(path.join(web, 'tauri-preview.css')));
  new vm.Script(read('tauri-bridge.js'));
});

check('All original renderer pages, styles, bundled artwork, fonts, and capture scripts are staged', () => {
  assert.equal(manifest.sourceVersion, require(path.join(source, 'package.json')).version);
  assert.equal(manifest.sourceVersion, contract.sourceVersion);
  const originals = [
    ...filesIn(path.join(source, 'src/ui')).map(file => 'src/ui/' + file),
    ...filesIn(path.join(source, 'src/assets')).map(file => 'src/assets/' + file),
    ...filesIn(path.join(source, 'src/capture')).filter(file => file !== 'preload.cjs').map(file => 'src/capture/' + file)
  ].sort();
  const staged = manifest.assets.filter(asset => asset.source.startsWith('src/'));
  assert.deepEqual(staged.map(asset => asset.source).sort(), originals);
  assert.deepEqual(manifest.pages.map(page => page.source).sort(), originals.filter(file => file.endsWith('.html')));
  const allAssets = [...manifest.assets, ...manifest.fixtureAssets].map(asset => asset.file).sort();
  assert.deepEqual(allAssets, filesIn(web).filter(file => !['bridge-contract.json', 'ui-scripts.json'].includes(file)));
  assert.equal(new Set(manifest.assets.map(asset => asset.file)).size, manifest.assets.length);
  const orphans = manifest.assets.filter(asset => asset.file.endsWith('.cjs'));
  assert.deepEqual(orphans, [], 'Native preloads are inventoried without exposing them in the web bundle.');
});

check('Staged bytes match their source apart from the documented Tauri adapters', () => {
  for (const asset of manifest.assets) {
    const bytes = fs.readFileSync(path.join(web, asset.file));
    assert.equal(sha256(bytes), asset.sha256, asset.file);
    if (asset.source.startsWith('src/')) {
      const canonical = fs.readFileSync(path.join(source, asset.source));
      assert.equal(sha256(canonical), asset.sourceSha256, asset.source);
    }
    if (!asset.change) assert.equal(asset.sha256, asset.sourceSha256, asset.file);
    else assert.notEqual(asset.sha256, asset.sourceSha256, asset.file);
  }
  for (const asset of manifest.fixtureAssets) {
    assert.match(asset.file, /^sample\/(?:cover|hero)-[0-9]+\.jpg$/);
    assert.equal(sha256(fs.readFileSync(path.join(web, asset.file))), asset.sha256, asset.file);
  }
  assert.deepEqual(manifest.assets.filter(asset => asset.change).map(asset => asset.file).sort(),
    ['capture/engine.mjs', 'clip-editor.js', 'index.html', 'tray-menu.html']);
  for (const file of ['assets/steam.svg', 'assets/epicgames.svg', 'assets/roblox.svg', 'assets/discord.svg', 'vendor/mediabunny.LICENSE']) {
    assert.ok(manifest.assets.some(asset => asset.file === file), file);
  }
});

check('Page tags remain well formed and local scripts, styles, and media resolve', () => {
  const tagAttributes = {
    script: ['src'], link: ['href'], meta: [], img: ['src'], video: ['src', 'poster'], audio: ['src'],
    source: ['src'], track: ['src']
  };
  for (const { file } of manifest.pages) {
    const text = read(file);
    for (const [name, attributes] of Object.entries(tagAttributes)) {
      const parsed = tags(text, name);
      assert.equal(parsed.length, [...text.matchAll(new RegExp('<' + name + '\\b', 'gi'))].length, file + ' has malformed ' + name + ' tags');
      for (const tag of parsed) {
        for (const key of attributes) localAsset(file, attribute(tag, key));
        if (name === 'script') assert.ok(attribute(tag, 'src'), file + ' contains an unexpected inline script.');
      }
    }
  }
  for (const { file } of manifest.assets) {
    if (file.endsWith('.css')) {
      for (const match of read(file).matchAll(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^'")\s]+))\s*\)/gi)) {
        localAsset(file, match[1] ?? match[2] ?? match[3]);
      }
    }
    if (file.startsWith('capture/') && file.endsWith('.mjs')) {
      for (const match of read(file).matchAll(/^\s*(?:import|export)\s+(?:[^\n]*?\s+from\s+)?["']([^"']+)["']/gm)) {
        localAsset(file, match[1]);
      }
    }
  }
  const editorImport = read('clip-editor.js').match(/import\(['"]([^'"]*mediabunny[^'"]*)['"]\)/);
  assert.ok(editorImport, 'Clip editor needs the MediaBunny bundle.');
  localAsset('clip-editor.js', editorImport[1]);
});

check('The desktop and development namespaces preserve their original bridge names', () => {
  for (const [method, channel] of Object.entries({
    getLibrary: 'library:get', saveUiPreference: 'ui:save', preference: 'game:preference',
    details: 'game:details', getSettings: 'settings:get', deleteClip: 'clips:delete'
  })) assert.equal(contract.methods[method], channel);
  assert.equal(contract.namespaces.orbitCouchNative.methods.fullscreen, 'couch:fullscreen');
  assert.equal(contract.namespaces.orbitCouchNative.events.onReturn, 'couch:return');
  assert.equal(contract.namespaces.orbit.events.onLibraryUpdate, 'library:update');
  assert.ok(contract.synchronousChannels.includes('ui:bootstrap'));
  assert.ok(contract.synchronousChannels.includes('clips:capability'));
  assert.equal(contract.development.namespaces.orbitDebug.methods.snapshot, 'debug:snapshot');
  assert.ok(contract.development.synchronousChannels.includes('debug:capability'));
});

check('Auxiliary preloads account for commands, events, and client notifications', () => {
  const required = [
    ['capture', 'captureIO', 'methods', 'sessionWrite', 'capture:session-write'],
    ['capture', 'captureIO', 'events', 'onPCM', 'capture:pcm'],
    ['capture', 'captureIO', 'notifications', 'sessionProgress', 'capture:session-progress'],
    ['tray', 'orbitTray', 'events', 'onUpdate', 'orbit-tray:update'],
    ['vr-dashboard', 'orbitVR', 'methods', 'workspace', 'vr-panel:workspace'],
    ['vr-watch', 'orbitWatch', 'events', 'onPointer', 'vr-watch:pointer'],
    ['vr-capture', 'vrCapture', 'notifications', 'status', 'vr-capture:status']
  ];
  const byName = new Map(contract.rendererEntries.map(entry => [entry.name, entry]));
  for (const [renderer, api, kind, method, channel] of required) {
    const entry = byName.get(renderer);
    assert.equal(entry.bridge, 'pending');
    assert.equal(entry.namespaces[api][kind][method], channel);
  }
  assert.deepEqual(byName.get('capture').namespaces.captureIO.eventResponses.onPCM, ['capture:audio-ack']);
  for (const { preload, preloadSha256 } of contract.rendererEntries) {
    assert.equal(sha256(fs.readFileSync(path.join(source, preload))), preloadSha256, preload);
  }
  assert.deepEqual(contract.generatedRenderers.map(renderer => renderer.name), ['licenses', 'steam-sign-in']);
});

check('The shell starts hidden with scoped event permissions', () => {
  const config = json('crates/orbit-desktop/tauri.conf.json');
  const capability = json('crates/orbit-desktop/capabilities/main.json');
  assert.equal(config.app.windows[0].visible, false);
  assert.deepEqual(capability.permissions, ['core:event:allow-listen', 'core:event:allow-unlisten']);
  assert.equal(config.bundle.active, false);
});
console.log(JSON.stringify({
  passed: true, kind: 'static checks; native UI unperformed', checks,
  uiScripts: scripts.length, commands: Object.keys(contract.methods).length,
  rendererPages: manifest.pages.length, rendererAssets: manifest.assets.length
}));
