const fs = require('fs');
const path = require('path');

const webDir = path.resolve(__dirname, '..', 'web');
for (const file of fs.readdirSync(webDir)) {
  if (file.endsWith('.css')) {
    const content = fs.readFileSync(path.join(webDir, file), 'utf8');
    if (content.includes("'+'") || content.includes('"+"') || content.includes("'+ '") || content.includes("'\\002B'")) {
      console.log('Found in:', file);
      const lines = content.split('\n');
      lines.forEach((l, i) => {
        if (l.includes("'+'") || l.includes('"+"') || l.includes("'+ '") || l.includes("'\\002B'")) {
          console.log(`  Line ${i+1}: ${l}`);
        }
      });
    }
  }
}
