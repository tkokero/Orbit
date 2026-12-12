const fs = require('fs');
const path = require('path');

function backupProfile() {
  const profileDir = path.join(process.env.LOCALAPPDATA, 'Orbit');
  const now = new Date();
  const pad = n => String(n).padStart(2, '0');
  const ts = `${now.getFullYear()}${pad(now.getMonth()+1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  const backupDir = path.join(process.env.LOCALAPPDATA, `Orbit-backup-${ts}`);

  if (fs.existsSync(profileDir)) {
    fs.cpSync(profileDir, backupDir, { recursive: true });
    console.log(`Profile backed up to: ${backupDir}`);
  } else {
    console.log('No existing profile to back up.');
  }

  // Ensure release-artwork cache is preserved in local Orbit profile
  const roamingArtwork = path.join(process.env.APPDATA, 'Orbit', 'release-artwork');
  const localArtwork = path.join(profileDir, 'release-artwork');
  if (fs.existsSync(roamingArtwork) && (!fs.existsSync(localArtwork) || fs.readdirSync(localArtwork).length === 0)) {
    fs.cpSync(roamingArtwork, localArtwork, { recursive: true });
    console.log(`Synchronized release-artwork cache to: ${localArtwork}`);
  }

  const srcExe = path.resolve(__dirname, '..', 'target', 'release', 'orbit-rust-preview.exe');
  const destDir = path.join(process.env.LOCALAPPDATA, 'Programs', 'Orbit');
  const destExe = path.join(destDir, 'Orbit.exe');

  fs.mkdirSync(destDir, { recursive: true });
  fs.copyFileSync(srcExe, destExe);
  console.log(`Installed binary to: ${destExe}`);

  const stat = fs.statSync(destExe);
  console.log(`Installed size: ${stat.size} bytes, modified: ${stat.mtime}`);
}

backupProfile();
