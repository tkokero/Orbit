const fs = require('fs');
const path = require('path');

const parityPath = path.resolve(__dirname, '..', 'parity-report.json');
const parity = JSON.parse(fs.readFileSync(parityPath, 'utf8'));

const unported = [];
for (const [ns, group] of Object.entries(parity.namespaces)) {
  for (const cmd of group.commands || []) {
    if (cmd.state === 'unported') {
      unported.push({ namespace: ns, kind: 'command', method: cmd.method, channel: cmd.channel });
    }
  }
  for (const ev of group.events || []) {
    if (ev.state === 'unported') {
      unported.push({ namespace: ns, kind: 'event', method: ev.method, channel: ev.channel });
    }
  }
}

console.log('Unported count:', unported.length);
console.log(JSON.stringify(unported, null, 2));
