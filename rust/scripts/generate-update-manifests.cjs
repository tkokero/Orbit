const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const REPOSITORY = 'https://github.com/tkokero/Orbit';
const ELECTRON_FEED_TAG = 'v0.2.0-pre.1';

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i += 2) {
    const k = argv[i];
    const v = argv[i + 1];
    if (k && k.startsWith('--') && v !== undefined) {
      out[k.slice(2)] = v;
    }
  }
  return out;
}

function sha256Hex(filePath) {
  const hash = crypto.createHash('sha256');
  hash.update(fs.readFileSync(filePath));
  return hash.digest('hex');
}

function sha512Base64(filePath) {
  const hash = crypto.createHash('sha512');
  hash.update(fs.readFileSync(filePath));
  return hash.digest('base64');
}

function buildManifests({
  installerPath,
  version,
  tag,
  releaseNotesPath,
  outDir,
  copyElectronName = true,
}) {
  if (!fs.existsSync(installerPath)) {
    throw new Error(`Installer not found: ${installerPath}`);
  }
  if (!/^\d+\.\d+\.\d+$/.test(version)) {
    throw new Error(`Invalid semantic version: ${version}`);
  }
  const stat = fs.statSync(installerPath);
  const sha256 = sha256Hex(installerPath);
  const sha512 = sha512Base64(installerPath);
  const electronAssetName = 'Orbit-Setup.exe';
  const notesData = fs.existsSync(releaseNotesPath)
    ? JSON.parse(fs.readFileSync(releaseNotesPath, 'utf8'))
    : { notes: [] };
  const releaseNotes = Array.isArray(notesData.notes)
    ? notesData.notes.join('\n')
    : '';
  const releaseDate = new Date().toISOString();

  fs.mkdirSync(outDir, { recursive: true });
  if (copyElectronName) {
    const electronSetupOut = path.join(outDir, electronAssetName);
    if (path.resolve(installerPath) !== path.resolve(electronSetupOut)) {
      fs.copyFileSync(installerPath, electronSetupOut);
    }
  }

  // Matches Orbit rust_updates::release & download verification schema.
  const rustManifest = {
    version,
    tag,
    asset: electronAssetName,
    url: `${REPOSITORY}/releases/download/${tag}/${electronAssetName}`,
    sha256,
    sha512,
    size: stat.size,
    releaseDate,
    releaseNotes,
    minimumAutomaticUpgrade: '0.2.7',
    manualUpgradeVersions: ['0.2.6'],
  };
  fs.writeFileSync(
    path.join(outDir, 'orbit-manifest.json'),
    JSON.stringify(rustManifest, null, 2) + '\n'
  );
  fs.writeFileSync(
    path.join(outDir, 'orbit-rust-manifest.json'),
    JSON.stringify(rustManifest, null, 2) + '\n'
  );
  fs.writeFileSync(
    path.join(outDir, 'SHA256SUMS.txt'),
    `${sha256}  ${electronAssetName}\n`
  );

  // Matches Electron electron-updater & release030-source/src/updater.cjs installerDestination check.
  const latestYml = [
    `version: ${version}`,
    `files:`,
    `  - url: ${REPOSITORY}/releases/download/${tag}/${electronAssetName}`,
    `    sha512: ${sha512}`,
    `    size: ${stat.size}`,
    `path: ${REPOSITORY}/releases/download/${tag}/${electronAssetName}`,
    `sha512: ${sha512}`,
    `releaseName: Orbit ${version}`,
    `releaseDate: '${releaseDate}'`,
  ].join('\n') + '\n';
  fs.writeFileSync(path.join(outDir, 'latest.yml'), latestYml);

  // Validate against Electron updater.cjs destination URL contract:
  const feedBase = `${REPOSITORY}/releases/download/${ELECTRON_FEED_TAG}/`;
  const resolved = new URL(electronAssetName, feedBase);
  if (
    resolved.origin !== 'https://github.com' ||
    !/^\/tkokero\/Orbit\/releases\/download\/[^/]+\/Orbit-Setup\.exe$/.test(resolved.pathname)
  ) {
    throw new Error(`Invalid Electron transition URL generated: ${resolved.href}`);
  }

  return {
    rustManifestPath: path.join(outDir, 'orbit-rust-manifest.json'),
    latestYmlPath: path.join(outDir, 'latest.yml'),
    sha256SumsPath: path.join(outDir, 'SHA256SUMS.txt'),
    sha256,
    sha512,
    size: stat.size,
  };
}

if (require.main === module) {
  const args = parseArgs(process.argv.slice(2));
  const root = path.resolve(__dirname, '..', '..');
  const version = args.version || require(path.join(root, 'package.json')).version;
  const installerPath = path.resolve(
    args.installer || path.join(root, 'rust', 'dist', `Orbit-${version}-Setup.exe`)
  );
  const tag = args.tag || `v${version}`;
  const outDir = path.resolve(args.out || path.dirname(installerPath));
  const releaseNotesPath = path.resolve(
    args.notes || path.join(root, 'src', 'release-notes.json')
  );
  const summary = buildManifests({
    installerPath,
    version,
    tag,
    releaseNotesPath,
    outDir,
  });
  console.log(JSON.stringify(summary, null, 2));
}

module.exports = { buildManifests, sha256Hex, sha512Base64 };
