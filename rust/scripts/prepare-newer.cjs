const fs = require('node:fs');
const path = require('node:path');
const rust = path.resolve(__dirname, '..');
const output = path.join(rust, 'newer-web');
fs.mkdirSync(path.join(output, 'assets/games'), {recursive:true});
fs.cpSync(path.join(rust, 'newer-ui'), output, {recursive:true});
fs.copyFileSync(path.join(rust, '../src/ui/themes.js'), path.join(output, 'theme-colors.js'));
for (const name of ['orbit.svg', 'fonts/Nunito-Variable.ttf', 'fonts/OFL-Nunito.txt']) {
  const dest = path.join(output, 'assets', name); fs.mkdirSync(path.dirname(dest), {recursive:true});
  fs.copyFileSync(path.join(rust, '../src/assets', name), dest);
}
const art = path.join(rust, 'newer-art');
const manifest = JSON.parse(fs.readFileSync(path.join(art, 'manifest.json')));
const descriptions = {
  DOOM:'Fast combat across the UAC facility on Mars.',
  'Call of Duty':'Campaigns, multiplayer and Warzone.',
  'Portal 2':'Solve test chambers with portals, physics and a cooperative partner.',
  'Halo: The Master Chief Collection':'Six Halo games in one collection.',
  'Stardew Valley':'Build a farm, meet your neighbours and explore the valley.',
  'The Elder Scrolls V: Skyrim Special Edition':'Explore Skyrim and follow your own path.',
  Hades:'Fight your way out of the Underworld.',
  'ELDEN RING':'Explore the Lands Between.'
};
const records = manifest.map((game, i) => {
  for (const image of Object.values(game.images)) fs.copyFileSync(path.join(art, image.file), path.join(output, 'assets/games', image.file));
  return {id:`steam:${game.appId}`, appId:String(game.appId), title:game.title, source:'Steam', origin:'manual', installed:i!==6,
    cover:`assets/games/${game.images.cover.file}`, hero:`assets/games/${game.images.hero.file}`,
    description:descriptions[game.title] || '', playtimeKnown:true, playtime:[42.5,116.2,27.8,63.4,88,140,21,93][i],
    lastPlayed:Date.UTC(2026,10,11-i,18), location:'', launch:`steam://rungameid/${game.appId}`};
});
// Sample history is illustrative; it is never mixed with imported user history.
fs.writeFileSync(path.join(rust,'newer-sample.json'), JSON.stringify({records,preferences:{},history:{version:1,sessions:[]}},null,2));
console.log('Prepared Newer interface and eight real-game artwork pairs.');
