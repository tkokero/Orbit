const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..');
const contract = JSON.parse(fs.readFileSync(path.join(root, 'bridge-contract.json'), 'utf8'));
const target = JSON.parse(fs.readFileSync(path.join(root, 'crates/orbit-desktop/tauri.conf.json'), 'utf8'));
const native = fs.readFileSync(path.join(root, 'crates/orbit-desktop/src/main.rs'), 'utf8');
const dispatch = native.slice(native.indexOf('match name.as_str()'), native.indexOf('async fn orbit_command('));
const supported = new Set([...dispatch.matchAll(/^ {8}("(?:[a-z][\w-]*:)+[\w-]+"(?:\s*\|\s*"(?:[a-z][\w-]*:)+[\w-]+")*)\s*=>/gm)]
  .flatMap(match => [...match[1].matchAll(/"([^"]+)"/g)].map(channel => channel[1])));
if (!supported.has('library:get') || !supported.has('setup:save')) throw Error('Native dispatch could not be inventoried.');

const ported = new Set([
  'setup:get', 'setup:save', 'ui:save', 'accessibility:get', 'accessibility:save',
  'collections:get', 'collections:details', 'collections:save', 'collections:edit', 'collections:assign',
  'personal:get', 'personal:save', 'tags:save', 'privacy:summary', 'privacy:clear',
  'recaps:get', 'announcements:get', 'announcements:read', 'announcements:release',
  'library:bulk', 'library:undo',
  'news:shelf', 'news:get', 'news:open', 'news:image', 'news:article-image', 'news:link', 'news:external',
  'fps:source', 'fps:hardware',
  'gpu-settings:installed', 'gpu-settings:game', 'gpu-settings:preview',
  'gpu-settings:apply', 'gpu-settings:open', 'gpu-settings:cancel',
  'downloads:start', 'downloads:cancel', 'downloads:installer',
  'uninstall:choices', 'uninstall:run',
  'profile:choose', 'ui:copy-image', 'vr:status', 'vr:open',
  'vr-dashboard:status', 'vr-dashboard:open', 'vr-dashboard:stop', 'vr-dashboard:mode',
  'store:icon', 'roblox:icon', 'game:icon', 'game:achievement-image',
  'updates:postpone', 'updates:install', 'updates:installer'
]);
const eventsPorted = new Set([
  'library:update', 'sessions:update',
  'desktop:display', 'clips:status', 'discord:update', 'calendar:update',
  'recaps:ready', 'saves:status', 'download:complete', 'updates:status',
  'downloads:changed', 'installation:update', 'playtime:update',
  'couch:handoff', 'couch:return'
]);
const commandStubs = new Set([]);
const rendererOverrides=new Set(['ui:edit','clips:export-read']);
const rows = (entries, kind) => Object.entries(entries).map(([method, channel]) => ({
  method, channel, state: kind === 'command'
    ? (!supported.has(channel)&&!rendererOverrides.has(channel)) || commandStubs.has(channel) ? 'unported' : ported.has(channel) ? 'implemented' : 'partial'
    : eventsPorted.has(channel) ? 'partial' : 'unported'
}));
for (const channel of ported) if (!supported.has(channel)) throw Error('Missing native handler: ' + channel);
const namespaces = Object.fromEntries(Object.entries(contract.namespaces).map(([name, namespace]) => [name, {
  commands: rows(namespace.methods, 'command'),
  events: rows(namespace.events, 'event'),
  localHooks: namespace.localHooks.map(method => ({ method, state: 'partial' }))
}]));
const all = Object.values(namespaces).flatMap(group => [...group.commands, ...group.events, ...group.localHooks]);
const counts = Object.fromEntries(['implemented', 'partial', 'unported'].map(state => [state, all.filter(row => row.state === state).length]));
const report = {
  sourceVersion: contract.sourceVersion,
  targetVersion: target.version,
  counts,
  namespaces,
  synchronousChannels: contract.synchronousChannels,
  rendererBoundaries: contract.rendererBoundaries,
  rendererEntries: contract.rendererEntries,
  generatedRenderers: contract.generatedRenderers,
  development: contract.development,
  scope: 'Native dispatch and bridge inventory. Implemented entries still require release validation. Partial includes cached data and placeholder responses.',
  replacementReady: false
};
fs.writeFileSync(path.join(root, 'parity-report.json'), JSON.stringify(report, null, 2) + '\n');
console.log(JSON.stringify({
  sourceVersion: report.sourceVersion, targetVersion: report.targetVersion, ...counts,
  rendererPages: report.rendererEntries.length, replacementReady: report.replacementReady
}));
if (process.argv.includes('--replacement')) {
  process.exitCode = 1;
  console.error('Replacement requires full command and event parity, migration and rollback, hardware playtests, and an approved release.');
}
