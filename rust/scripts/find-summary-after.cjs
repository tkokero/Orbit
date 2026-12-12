const fs = require('fs');
const path = require('path');

const webDir = path.resolve(__dirname, '..', 'web');
for (const file of fs.readdirSync(webDir)) {
  if (file.endsWith('.css')) {
    const content = fs.readFileSync(path.join(webDir, file), 'utf8');
    const regex = /summary[^{]*::after\s*\{[^}]*\}/g;
    let m;
    while ((m = regex.exec(content)) !== null) {
      console.log(file, ':', m[0]);
    }
  }
}
