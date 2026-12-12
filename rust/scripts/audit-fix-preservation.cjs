// This inventory records source evidence. Behavior is verified by the separately logged suites.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { rendererSource, filesIn } = require('./prepare-ui.cjs');

const root = path.resolve(__dirname, '..');
const renderer = rendererSource();
const destinations = {
  ui: path.join(renderer, 'src/ui'),
  desktop: path.join(root, 'crates/orbit-desktop/src'),
  core: path.join(root, 'crates/orbit-core/src'),
  bridge: path.join(root, 'bridge'),
  scripts: path.join(root, 'scripts')
};
const definitions = [
  ['Crash reporters cannot become tracked game executables', 'desktop', 'game_tracking.rs', 'fn is_crash_reporter'],
  ['Roblox tracking retains player identities only', 'desktop', 'game_tracking.rs', 'out.retain(|path| is_roblox_player(path))'],
  ['Legacy and native direct-launch field names are supported', 'core', 'launch.rs', 'let legacy = optional_text(&launch["executable"]'],
  ['Shortcut arguments use the Windows command-line parser', 'desktop', 'windows_discovery.rs', 'CommandLineToArgvW'],
  ['Riot discovery resolves current clients before stale shortcut rejection', 'desktop', 'windows_discovery.rs', 'fn riot_client_for_shortcut'],
  ['Broken detected launch routes refresh before one dispatch', 'desktop', 'main.rs', 'fn launch_requires_discovery_refresh'],
  ['Tools follows Library in shared Desktop navigation', 'ui', 'workspaces.js', "[['library','Library'],['tools','Tools']"],
  ['Installed Steam copies survive incomplete duplicate transfers', 'desktop', 'main.rs', 'discovered.entry(id).or_default().push(index)'],
  ['Named Steam launches use the selected profile arguments', 'desktop', 'main.rs', 'let user_args: Vec<String> = profile["args"]'],
  ['Editing workspace clips pauses their player', 'ui', 'clip-editor.js', '[data-clip-player] video, .ws-player video'],
  ['Late Radar saves retain replacement popup ownership', 'ui', 'release-calendar.js', 'const ownsModal='],
  ['Download menu actions return focus to visible controls', 'ui', 'download-hero.js', 'returnTrigger?.focus'],
  ['Wishlist responses stay with their selected region', 'ui', 'library-plus.js', 'view.request===request&&view.region===country'],
  ['Late native artwork respects image ownership', 'bridge', 'tauri-bridge.js', 'artRequests.get(this)===request'],
  ['Native artwork cache is bounded and releases unused URLs', 'bridge', 'tauri-bridge.js', 'URL.revokeObjectURL(url)'],
  ['Regular downloads accept current native job phases', 'ui', 'library-care.js', "job.phase==='Download'||job.phase==='Downloading'"],
  ['Removed entries stay absent after discovery', 'core', 'library.rs', 'removedRecords'],
  ['Explicit import restores removed records', 'core', 'profile.rs', 'records.retain'],
  ['Steam downloaded depots excluded from installed copies', 'core', 'library.rs', 'steam_content_depot'],
  ['Paused Steam state retained', 'core', 'discovery.rs', 'flags & 512'],
  ['Additional Steam libraries scanned', 'core', 'discovery.rs', 'scan_installed_manifests_with_libraries'],
  ['Fixed-drive Steam library discovery', 'desktop', 'windows_discovery.rs', 'discover_steam_libraries'],
  ['Roblox executable handles both separator styles', 'desktop', 'game_tracking.rs', "path.rsplit(['\\\\', '/'])"],
  ['Headless Roblox players excluded before time credit', 'desktop', 'game_tracking.rs', 'headless_roblox'],
  ['Automatic process focus and session state', 'desktop', 'game_tracking.rs', 'window_activity'],
  ['Session checkpoint history preserved', 'core', 'profile.rs', 'checkpoint_history'],
  ['Failed Steam Friends resume retains retry path', 'desktop', 'steam_friends.rs', 'reauth_notice'],
  ['Discord remembered connection recovery', 'desktop', 'discord_friends.rs', 'resume_blocked'],
  ['Accounts automatically resume with privacy settings', 'desktop', 'runtime_services.rs', 'autoConnectAccounts'],
  ['Launch-mode metadata short cache', 'desktop', 'steam_modes.rs', 'LAST_MODES'],
  ['Launch-mode lookup skips remembered selections', 'desktop', 'main.rs', 'prompt_only && selected'],
  ['Steam launch choices resolve their own version', 'desktop', 'main.rs', 'steam_route'],
  ['Duplicate launch routes deduplicated', 'desktop', 'main.rs', 'routes.insert'],
  ['Picker displays details for ambiguous choices', 'ui', 'features.js', 'launch-mode-detail'],
  ['Play shows feedback before prompt lookup', 'ui', 'app.js', 'launchChoices(id,false,true)'],
  ['Tauri forwards prompt-only argument', 'bridge', 'tauri-bridge.js', 'promptOnly=false'],
  ['Download actions use the current snapshot', 'ui', 'workspace-pages.js', 'downloadData?.items?.find'],
  ['Background refresh keeps the Refresh button stable', 'ui', 'steam-controls.js', 'if(connect)refreshButton.disabled=true'],
  ['Disconnected Steam panel retries automatically', 'ui', 'steam-controls.js', 'interval:5000'],
  ['Download menus use one document listener', 'ui', 'download-hero.js', '__orbitDownloadHeroOverflowBound'],
  ['Download menus support keyboard dismissal', 'ui', 'download-hero.js', "e.key==='Escape'"],
  ['Download action focus restored during refresh', 'ui', 'download-hero.js', 'previousAction'],
  ['Paused transfers poll at reduced cadence', 'desktop', 'runtime_services.rs', 'has_unpaused_transfer'],
  ['Uninstall refresh watches secondary Steam libraries', 'desktop', 'runtime_services.rs', 'struct ManifestWatch'],
  ['Roblox launch fallback excludes closed game windows', 'desktop', 'sessions.rs', 'session.requires_game_window'],
  ['Moved installations discard generated stale paths', 'desktop', 'main.rs', 'let moved = record["location"] != found["location"]'],
  ['Download covers retained', 'ui', 'download-hero.js', 'library_600x900.jpg'],
  ['Themed download menu sizing retained', 'ui', 'desktop.css', 'min-height:44px;text-align:left;padding:8px 12px'],
  ['Filters clear through existing filter model', 'ui', 'library-care.js', 'reset-library-filters'],
  ['Workspace advanced filter reset', 'ui', 'workspace-ui.js', 'setFilters({})'],
  ['Workspace bulk actions retained', 'ui', 'workspace-ui.js', 'bulk'],
  ['Conditional Clips sidebar navigation', 'ui', 'mixed-sidebar.js', 'OrbitClips'],
  ['Game details primary action sizing', 'ui', 'desktop.css', 'min-width:176px'],
  ['Continue Playing primary action sizing', 'ui', 'desktop.css', 'min-width:170px'],
  ['Installation details full-width composition', 'ui', 'desktop.css', '.version{display:grid;grid-template-columns:minmax(0,1fr)'],
  ['Desktop popup corner resizing', 'ui', 'popup-sizing.js', 'pointerdown'],
  ['Popup position persistence', 'ui', 'popup-positions.js', 'localStorage'],
  ['Settings keyboard navigation', 'ui', 'settings-navigation.js', 'keydown'],
  ['Rounded typography retained', 'ui', 'styles.css', 'Orbit Rounded'],
  ['VR typography retained', 'ui', 'vr-panel.css', 'Orbit Rounded'],
  ['Clips timeline split and draft recovery', 'ui', 'clip-editor.js', 'readClipDraft'],
  ['Clips waveform and fade controls', 'ui', 'clip-editor.js', 'clip-waveform'],
  ['Timeline contextual editing route', 'ui', 'clip-editor.js', 'editorMenu'],
  ['Native source-preserving clip export', 'desktop', 'clip_editor.rs', 'saved_clip_draft_and_export_preserve_the_source'],
  ['Replay save fast path retained', 'desktop', 'clip_recorder.rs', 'replay_mp4'],
  ['Capture preferences and sources retained', 'desktop', 'clip_capture.rs', 'settings'],
  ['Capture hotkeys retained', 'desktop', 'capture_hotkeys.rs', 'RegisterHotKey'],
  ['Screen preview suppresses optional capture border', 'desktop', 'capture_preview.rs', 'WithoutBorder'],
  ['Recording suppresses optional capture border', 'desktop', 'clip_recorder.rs', 'WithoutBorder'],
  ['Achievement detail cache retained', 'desktop', 'steam_catalog.rs', 'cached_achievements'],
  ['Achievement images retained', 'desktop', 'main.rs', 'game:achievement-image'],
  ['Native Steam uninstall control retained', 'desktop', 'steam_controls.rs', 'app_uninstall'],
  ['Original profile migration retained', 'core', 'electron_migration.rs', 'migrate_custom_font'],
  ['Backup restore journal retained', 'core', 'profile_backup.rs', 'journal'],
  ['Game-save restore recovery retained', 'core', 'game_saves.rs', 'restore'],
  ['Windows login migration retained', 'desktop', 'windows_startup.rs', 'StartupApproved'],
  ['Saved startup presentation and readiness retained', 'desktop', 'startup_presentation.rs', 'is_released'],
  ['Pre-applied startup theme retained', 'bridge', 'tauri-bridge.js', 'Pre-apply the saved theme'],
  ['Custom startup media retained', 'desktop', 'startup_media.rs', 'video'],
  ['Secret startup unlocks retained', 'ui', 'startup-secrets.js', 'overdrive'],
  ['Rapid tray popup coordination retained', 'desktop', 'tray_popup.rs', 'AtomicBool'],
  ['Taskbar and tray icon theme selection retained', 'desktop', 'theme_icon.rs', 'icon'],
  ['Tray Restart protects active capture', 'desktop', 'main.rs', 'restart_from_tray'],
  ['Tray unload retries after busy work', 'desktop', 'main.rs', 'schedule_tray_unload'],
  ['Tray unload protects in-flight native UI', 'desktop', 'main.rs', 'active_window_commands'],
  ['Tray unload protects open renderer dialogs', 'desktop', 'main.rs', 'renderer_busy.load'],
  ['Recording save protection retained', 'desktop', 'capture_runtime.rs', 'protects_active_work'],
  ['Update hash validation and rollback retained', 'desktop', 'rust_updates.rs', 'sha256_staging_rejects_corruption'],
  ['Setup stops when Orbit stays locked', 'scripts', 'orbit-rust-040-installer.nsi', 'app_locked:'],
  ['UI regressions checked by desktop build', 'scripts', 'build.ps1', 'check-ui-regressions.cjs']
];

const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const rows = definitions.map(([fix, kind, name, marker]) => {
  const file = path.join(destinations[kind], name);
  const source = fs.readFileSync(file, 'utf8');
  const at = source.indexOf(marker);
  return {
    fix, state: at >= 0 ? 'source-evidence-present' : 'needs-review', file,
    line: at >= 0 ? source.slice(0, at).split('\n').length : null,
    sha256: hash(Buffer.from(source))
  };
});
const snapshots = {};
for (const [kind, directory] of Object.entries(destinations)) {
  snapshots[kind] = filesIn(directory).filter(file => /\.(?:rs|js|cjs|mjs|css|html|ps1|nsi)$/.test(file))
    .map(file => ({ file, sha256: hash(fs.readFileSync(path.join(directory, file))) }));
}
const report = {
  date: '2026-12-08', rendererSource: renderer, rustSource: root,
  scope: 'Recorded repair inventory with source locations and file fingerprints. Source presence is distinct from behavioral and live Windows verification.',
  counts: { total: rows.length, present: rows.filter(row => row.state === 'source-evidence-present').length },
  fixes: rows, snapshots
};
const output = path.resolve(root, '../docs/validation/2026-12-07-fix-audit/fix-inventory.json');
fs.mkdirSync(path.dirname(output), { recursive: true });
fs.writeFileSync(output, JSON.stringify(report, null, 2) + '\n');
console.log(JSON.stringify({ ...report.counts, output, missing: rows.filter(row => row.state === 'needs-review') }));
if (report.counts.total !== report.counts.present) process.exitCode = 1;
