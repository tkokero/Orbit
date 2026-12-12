const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const vm = require('node:vm');

const root = path.resolve(__dirname, '..');
const project = path.dirname(root);
const dest = path.join(root, 'web');
const entries = [
  { name: 'desktop', source: 'src/ui/index.html', file: 'index.html', preload: 'src/preload.cjs', bridge: 'tauri' },
  { name: 'capture', source: 'src/capture/index.html', file: 'capture/index.html', preload: 'src/capture/preload.cjs', bridge: 'pending' },
  { name: 'tray', source: 'src/ui/tray-menu.html', file: 'tray-menu.html', preload: 'src/tray-popup-preload.cjs', bridge: 'pending' },
  { name: 'vr-dashboard', source: 'src/ui/vr-panel.html', file: 'vr-panel.html', preload: 'src/vr-preload.cjs', bridge: 'pending' },
  { name: 'vr-watch', source: 'src/ui/vr-watch.html', file: 'vr-watch.html', preload: 'src/vr-watch-preload.cjs', bridge: 'pending' },
  { name: 'vr-capture', source: 'src/ui/vr-capture.html', file: 'vr-capture.html', preload: 'src/vr-capture-preload.cjs', bridge: 'pending' }
];

function rendererSource() {
  const sibling = path.resolve(project, '../release030-source');
  const selected = process.env.ORBIT_TAURI_RENDERER_SOURCE
    || (fs.existsSync(path.join(sibling, 'src/ui/index.html')) ? sibling : project);
  return fs.realpathSync(selected);
}

function filesIn(directory) {
  return fs.readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter(entry => entry.isFile())
    .map(entry => path.relative(directory, path.join(entry.parentPath, entry.name)).replaceAll('\\', '/'))
    .sort();
}

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function readPreload(file, { debug = false } = {}) {
  const exposed = new Map();
  const syncChannels = new Set();
  let observed = [];
  const electron = {
    contextBridge: { exposeInMainWorld: (name, value) => exposed.set(name, value) },
    ipcRenderer: {
      invoke(channel) { observed.push({ kind: 'command', channel }); return Promise.resolve({ ok: true }); },
      on(channel, callback) { observed.push({ kind: 'event', channel, callback }); },
      send(channel) { observed.push({ kind: 'notification', channel }); },
      removeListener() {},
      sendSync(channel) {
        syncChannels.add(channel);
        return debug && channel === 'debug:capability' ? true : undefined;
      }
    },
    webFrame: {}
  };
  vm.runInNewContext(fs.readFileSync(file, 'utf8'), {
    require(name) {
      if (name !== 'electron') throw Error('Unexpected preload dependency: ' + name);
      return electron;
    },
    process: { argv: debug ? ['--orbit-dev-debug'] : [] },
    localStorage: {},
    document: { addEventListener() {} }
  }, { filename: file, timeout: 1000 });
  const namespaces = {};
  for (const [name, api] of exposed) {
    if (typeof api !== 'object' || api === null) continue;
    const methods = {}, events = {}, notifications = {}, eventResponses = {}, localHooks = [];
    for (const [method, handler] of Object.entries(api)) {
      if (typeof handler !== 'function') continue;
      if (method === 'releaseImageCache') { localHooks.push(method); continue; }
      observed = [];
      handler(() => {});
      if (observed.length !== 1) throw Error('Ambiguous preload method: ' + name + '.' + method);
      const [{ kind, channel, callback }] = observed;
      if (kind === 'command') methods[method] = channel;
      if (kind === 'notification') notifications[method] = channel;
      if (kind === 'event') {
        events[method] = channel;
        observed = [];
        callback(null, {});
        if (observed.some(item => item.kind !== 'notification')) {
          throw Error('Unknown event response: ' + name + '.' + method);
        }
        if (observed.length) eventResponses[method] = observed.map(item => item.channel);
      }
    }
    namespaces[name] = { methods, events, notifications, eventResponses, localHooks };
  }
  return { namespaces, synchronousChannels: [...syncChannels] };
}

function attribute(tag, name) {
  const value = new RegExp('\\s' + name + '\\s*=\\s*(?:"([^"]*)"|\'([^\']*)\'|([^\\s"\'=<>]+))', 'i').exec(tag);
  return value && (value[1] ?? value[2] ?? value[3]);
}

function prepareDesktop(bytes) {
  const scripts = [], deferred = [];
  let html = bytes.toString('utf8').replace(/<script\b([^<>]*)>([\s\S]*?)<\/script\s*>/gi, (tag, attributes, content) => {
    const js = attribute(tag, 'src');
    if (!js || content.trim() || attribute(tag, 'type') || /\sasync(?:[\s=>]|$)/i.test(attributes)) {
      throw Error('Desktop bootstrap expects ordered external classic scripts: ' + tag);
    }
    (/\sdefer(?:[\s=>]|$)/i.test(attributes) ? deferred : scripts).push(js);
    return '';
  });
  if (/<script\b/i.test(html) || !scripts.length) throw Error('Desktop script tags could not be staged.');
  scripts.push(...deferred);
  html = html.replace(/<link\b[^<>]*>/gi, tag => attribute(tag, 'as') === 'font' && !/\scrossorigin(?:[\s=>]|$)/i.test(tag)
    ? tag.slice(0, -1) + ' crossorigin="anonymous">' : tag);
  html = html.replace(/<meta\b[^<>]*>/gi, tag => attribute(tag, 'http-equiv')?.toLowerCase() === 'content-security-policy' ? '' : tag);
  if (!/<\/head\s*>/i.test(html)) throw Error('The desktop renderer requires a head element.');
  html = html.replace(/<\/head\s*>/i, tag => '<script src="tauri-bridge.js" defer></script>' + tag);
  return { bytes: Buffer.from(html), scripts };
}

function mediaDependency(source) {
  const fallback = [
    path.join(source, 'node_modules'),
    path.join(project, 'node_modules'),
    path.resolve(project, '../../outputs/Orbit-source/node_modules')
  ];
  const parents = process.env.ORBIT_TAURI_NODE_MODULES ? [path.resolve(process.env.ORBIT_TAURI_NODE_MODULES)] : fallback;
  const parent = parents.find(folder => fs.existsSync(path.join(folder, 'mediabunny/package.json')));
  if (!parent) throw Error('Cannot find MediaBunny. Supply ORBIT_TAURI_NODE_MODULES for the lockfile-matched browser bundle.');
  const media = path.join(parent, 'mediabunny');
  const lockedVersion = require(path.join(source, 'package-lock.json')).packages['node_modules/mediabunny'].version;
  if (require(path.join(media, 'package.json')).version !== lockedVersion) {
    throw Error('The MediaBunny browser bundle must match the renderer lockfile.');
  }
  return { media, lockedVersion };
}

function writeJson(file, value) {
  fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n');
}

function prepare() {
  const source = rendererSource();
  const files = new Map();
  const mediaImport = '../../node_modules/mediabunny/dist/bundles/mediabunny.min.mjs';
  const { media, lockedVersion } = mediaDependency(source);
  let scripts;
  function stage(name, original, origin = path.join(source, original)) {
    if (files.has(name)) throw Error('Duplicate renderer output: ' + name);
    const canonical = fs.readFileSync(origin);
    let bytes = canonical, change = null;
    if (name === 'index.html') {
      ({ bytes, scripts } = prepareDesktop(canonical));
      change = 'Tauri bridge entry and WebView2 font preload';
    } else if (name === 'tray-menu.html') {
      const html = canonical.toString('utf8').replace(
        "connect-src 'none'",
        "connect-src 'self' ipc: http://ipc.localhost"
      );
      bytes = Buffer.from(html);
      if (html !== canonical.toString('utf8')) {
        change = 'Allow Tauri IPC in tray popup CSP';
      }
    } else if (name === 'clip-editor.js' || name === 'capture/engine.mjs') {
      const content = canonical.toString('utf8');
      if (content.split(mediaImport).length !== 2) throw Error('Unexpected MediaBunny import in ' + original);
      const relative = name.startsWith('capture/') ? '../' : './';
      bytes = Buffer.from(content.replace(mediaImport, relative + 'vendor/mediabunny.min.mjs'));
      change = 'Bundled MediaBunny browser module path';
    }
    const output = path.join(dest, name);
    fs.mkdirSync(path.dirname(output), { recursive: true });
    fs.writeFileSync(output, bytes);
    files.set(name, { file: name, source: original, sourceSha256: sha256(canonical), sha256: sha256(bytes), change });
  }
  for (const file of filesIn(path.join(source, 'src/ui'))) stage(file, 'src/ui/' + file);
  for (const file of filesIn(path.join(source, 'src/assets'))) stage('assets/' + file, 'src/assets/' + file);
  for (const file of filesIn(path.join(source, 'src/capture'))) {
    if (file !== 'preload.cjs') stage('capture/' + file, 'src/capture/' + file);
  }
  stage('vendor/mediabunny.min.mjs', 'mediabunny/dist/bundles/mediabunny.min.mjs', path.join(media, 'dist/bundles/mediabunny.min.mjs'));
  stage('vendor/mediabunny.LICENSE', 'mediabunny/LICENSE', path.join(media, 'LICENSE'));
  stage('custom-artwork.js', 'rust/bridge/custom-artwork.js', path.join(root, 'bridge/custom-artwork.js'));
  stage('tauri-bridge.js', 'rust/bridge/tauri-bridge.js', path.join(root, 'bridge/tauri-bridge.js'));
  // This stylesheet was generated by older preview builds. The renderer no longer uses it.
  if (fs.existsSync(path.join(dest, 'tauri-preview.css')) && !files.has('tauri-preview.css')) {
    fs.unlinkSync(path.join(dest, 'tauri-preview.css'));
  }
  writeJson(path.join(dest, 'ui-scripts.json'), scripts);

  const rendererEntries = entries.map(entry => {
    if (!files.has(entry.file)) throw Error('Missing renderer page: ' + entry.source);
    const preload = path.join(source, entry.preload);
    const captured = readPreload(preload);
    return { ...entry, preloadSha256: sha256(fs.readFileSync(preload)), ...captured };
  });
  const desktop = rendererEntries[0];
  const { methods, events } = desktop.namespaces.orbit;
  const { namespaces: debugNamespaces, synchronousChannels: debugChannels } =
    readPreload(path.join(source, desktop.preload), { debug: true });
  const contract = {
    methods, events: Object.keys(events), namespaces: desktop.namespaces,
    synchronousChannels: desktop.synchronousChannels,
    development: {
      namespaces: Object.fromEntries(Object.entries(debugNamespaces).filter(([name]) => !desktop.namespaces[name])),
      synchronousChannels: debugChannels.filter(channel => !desktop.synchronousChannels.includes(channel))
    }
  };
  writeJson(path.join(dest, 'bridge-contract.json'), contract);
  const sourceVersion = require(path.join(source, 'package.json')).version;
  const rendererBoundaries = rendererEntries.slice(1).map(entry => entry.preload.replace(/^src\//, ''));
  const native = fs.readdirSync(path.join(source, 'src')).filter(name => /\.(cjs|mjs)$/.test(name));
  const electronCoupledModules = native.filter(name => /require\(['"]electron['"]\)/.test(fs.readFileSync(path.join(source, 'src', name), 'utf8')));
  const uiFiles = [...files.values()].filter(file => file.source.startsWith('src/ui/'));
  const generatedRenderers = [
    { name: 'licenses', source: 'src/license-notices.cjs', host: 'src/main.cjs', kind: 'generated-document', bridge: 'pending' },
    { name: 'steam-sign-in', host: 'src/accounts.cjs', kind: 'external-page', bridge: 'pending' }
  ];
  writeJson(path.join(root, 'bridge-contract.json'), {
    sourceVersion, ...contract, rendererBoundaries, rendererEntries, generatedRenderers, electronCoupledModules,
    uiScriptCount: scripts.length,
    uiFileHashes: uiFiles.map(({ file, sourceSha256 }) => ({ file, sha256: sourceSha256 }))
  });
  const assets = [...files.values()].sort((a, b) => a.file.localeCompare(b.file));
  const fixtureFolder = path.join(dest, 'sample');
  const fixtureAssets = (fs.existsSync(fixtureFolder) ? filesIn(fixtureFolder) : [])
    .filter(file => /^(?:cover|hero)-[0-9]+\.jpg$/.test(file))
    .map(file => ({ file: 'sample/' + file, sha256: sha256(fs.readFileSync(path.join(fixtureFolder, file))) }));
  writeJson(path.join(root, 'renderer-assets.json'), {
    sourceVersion, mediaBunnyVersion: lockedVersion,
    pages: entries, generatedRenderers, assets, fixtureAssets
  });
  console.log(JSON.stringify({
    prepared: true, sourceVersion, rendererAssets: assets.length, rendererPages: entries.length,
    uiAssets: uiFiles.length, uiScripts: scripts.length,
    commands: Object.keys(methods).length, events: Object.keys(events).length,
    electronCoupledModules: electronCoupledModules.length
  }));
}

if (require.main === module) prepare();
module.exports = { attribute, filesIn, rendererSource, sha256 };
