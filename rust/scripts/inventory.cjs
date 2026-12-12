const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const contract = JSON.parse(fs.readFileSync(path.join(root, 'bridge-contract.json'), 'utf8'));
const mainRs = fs.readFileSync(path.join(root, 'crates/orbit-desktop/src/main.rs'), 'utf8');

const dispatch = mainRs.slice(mainRs.indexOf('match name.as_str()'), mainRs.indexOf('async fn orbit_command('));
const supported = new Set([...dispatch.matchAll(/\"([a-z][a-z0-9_-]*:[a-z0-9_-]+)\"/g)].map(m => m[1]));

const allContractCommands = new Set(Object.values(contract.namespaces).flatMap(ns => Object.values(ns.methods)));

const implemented = [];
const missing = [];

for (const cmd of allContractCommands) {
  if (supported.has(cmd)) {
    implemented.push(cmd);
  } else {
    missing.push(cmd);
  }
}

console.log('Contract commands total:', allContractCommands.size);
console.log('Supported in main.rs:', implemented.length);
console.log('Missing from main.rs:', missing.length);
console.log('\nMissing commands:');
console.log(JSON.stringify(missing.sort(), null, 2));
