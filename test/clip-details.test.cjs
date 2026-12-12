const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs/promises'),os=require('node:os'),path=require('node:path');
const details=require('../src/clip-details.cjs'),{Clips}=require('../src/clips.cjs'),{SessionFile}=require('../src/clip-session.cjs');
async function fixture(t){const folder=await fs.mkdtemp(path.join(os.tmpdir(),'orbit-details-')),file=path.join(folder,'Orbit saved.mp4'),meta={gameId:'game',gameTitle:'Saved game',seconds:5,kind:'session',bookmarks:[{seconds:2}],createdAt:1234};t.after(()=>fs.rm(folder,{recursive:true,force:true}));await fs.writeFile(file,Buffer.alloc(100,7));await fs.writeFile(file+'.json',JSON.stringify(meta));return {folder,file,meta};}
test('legacy details move intact while recording bytes, title and bookmarks remain unchanged',async t=>{const f=await fixture(t),media=await fs.readFile(f.file),original=await fs.readFile(f.file+'.json');assert(await details.migrate(f.file));assert.deepEqual(await fs.readFile(details.location(f.file)),original);assert.deepEqual(await fs.readFile(f.file),media);await assert.rejects(fs.access(f.file+'.json'));assert.deepEqual(await details.read(f.file),f.meta);assert.equal(await details.migrate(f.file),false);});
test('new replays write their details outside the main clip folder',async t=>{const f=await fixture(t);await fs.unlink(f.file+'.json');const clips=new Clips({folder:f.folder});await clips.recordSaved({path:f.file,name:path.basename(f.file),seconds:5,createdAt:1234},{gameTitle:'Replay game'},{});assert.deepEqual(await fs.readdir(f.folder),['.orbit',path.basename(f.file)]);assert.equal((await clips.list())[0].gameTitle,'Replay game');assert.equal((await details.read(f.file)).kind,'replay');});
test('full sessions checkpoint, finalize and recover bookmarks using private details',async t=>{const f=await fixture(t),session=new SessionFile({folder:f.folder});const partial=await session.start();await session.write(Buffer.alloc(100),0);await session.bookmark(4);assert.equal((await details.read(path.join(f.folder,partial.name))).recording,true);await assert.rejects(fs.access(path.join(f.folder,partial.name)+'.json'));const item=await session.finish(5);assert.equal((await details.read(item.path)).bookmarks[0].seconds,4);await assert.rejects(fs.access(details.location(path.join(f.folder,partial.name))));assert.equal((await details.read(item.path)).recording,false);});
test('active legacy sessions keep their manifest in place until their writer exits',async t=>{const f=await fixture(t),partial=f.file+'.partial';await fs.rename(f.file,partial);await fs.rename(f.file+'.json',partial+'.json');await fs.writeFile(partial+'.json',JSON.stringify({...f.meta,recording:true,writerPid:process.pid}));assert.equal(await details.migrate(partial),false);await fs.access(partial+'.json');await assert.rejects(fs.access(details.location(partial)));assert.equal((await new Clips({folder:f.folder}).list()).length,0);});
test('conflicting private details never overwrite either existing copy',async t=>{const f=await fixture(t);await details.write(f.file,{...f.meta,gameTitle:'Private title'});assert.equal(await details.migrate(f.file),false);assert.equal(JSON.parse(await fs.readFile(f.file+'.json')).gameTitle,'Saved game');assert.equal((await details.read(f.file)).gameTitle,'Private title');});
test('a retry can remove an identical duplicate left by an interrupted migration',async t=>{const f=await fixture(t);await details.write(f.file,f.meta);assert(await details.migrate(f.file));await assert.rejects(fs.access(f.file+'.json'));assert.deepEqual(await details.read(f.file),f.meta);});
test('a failed relocation keeps the old details readable and gallery intact',async t=>{const f=await fixture(t);await fs.writeFile(path.join(f.folder,'.orbit'),'unrelated file');await assert.rejects(details.migrate(f.file),/folder/);await fs.access(f.file+'.json');const c=new Clips({folder:f.folder}),rows=await c.list();assert.equal(rows[0].name,path.basename(f.file));assert.equal(rows[0].gameTitle,f.meta.gameTitle);assert.deepEqual(rows[0].bookmarks,f.meta.bookmarks);assert.equal(await fs.readFile(path.join(f.folder,'.orbit'),'utf8'),'unrelated file');});
test('unrelated or invalid JSON is left alone and never converted into clip details',async t=>{const f=await fixture(t);await fs.writeFile(f.file+'.json','{invalid');await assert.rejects(details.migrate(f.file));await fs.writeFile(f.file+'.json',JSON.stringify({unrelated:true}));assert.equal(await details.migrate(f.file),false);await fs.access(f.file+'.json');await assert.rejects(fs.access(details.location(f.file)));});
test('migration is serialized and cleans older clips beyond the first gallery page',async t=>{const f=await fixture(t);const results=await Promise.all([details.migrate(f.file),details.migrate(f.file)]);assert(results.every(Boolean));for(let i=0;i<102;i++){const file=path.join(f.folder,'Orbit older '+i+'.mp4');await fs.writeFile(file,'media');await fs.writeFile(file+'.json',JSON.stringify({...f.meta,createdAt:100-i}));}const c=new Clips({folder:f.folder});assert.equal((await c.list()).length,100);assert.equal((await fs.readdir(f.folder)).filter(name=>name.endsWith('.json')).length,0);assert.equal((await fs.readdir(path.dirname(details.location(f.file)))).length,103);});
test('a linked internal folder cannot redirect migration, writes or deletion',async t=>{const f=await fixture(t),outside=await fs.mkdtemp(path.join(os.tmpdir(),'orbit-details-outside-'));t.after(()=>fs.rm(outside,{recursive:true,force:true}));await fs.symlink(outside,path.join(f.folder,'.orbit'),'junction');await assert.rejects(details.migrate(f.file),/folder/);await assert.rejects(details.write(f.file,f.meta),/folder/);await assert.rejects(details.files(f.file),/folder/);assert.deepEqual(await fs.readdir(outside),[]);await fs.access(f.file+'.json');});

const sampleEdit = () => ({
  duration: 8,
  ranges: [{start: 0, end: 2}, {start: 4.5, end: 8}],
  ratio: 'vertical',
  fit: 'cover',
  mute: true
});

test('an edit draft survives a new Clips instance without changing recording or clip details', async t => {
  const {folder, file, meta} = await fixture(t);
  const name = path.basename(file);
  const before = await fs.readFile(file);
  const source = details.draftIdentity(await fs.stat(file));
  const clips = new Clips({folder});
  await clips.list();
  assert.equal(await clips.readDraft(name, source), null);
  await clips.writeDraft(name, source, sampleEdit());
  const reopened = new Clips({folder});
  assert.equal((await reopened.list())[0].hasDraft, true);
  assert.deepEqual(await reopened.readDraft(name, source), sampleEdit());
  assert.deepEqual(await fs.readdir(folder), ['.orbit', name]);
  assert.deepEqual(await details.read(file), meta);
  assert.deepEqual(await fs.readFile(file), before);
  await reopened.writeDraft(name, source, null);
  assert.equal(await reopened.readDraft(name, source), null);
  assert.equal((await reopened.list())[0].hasDraft, false);
  assert.deepEqual(await details.files(file), [details.location(file)]);
});

test('bad writes and newer draft formats leave existing data intact', async t => {
  const {file} = await fixture(t);
  const source = details.draftIdentity(await fs.stat(file));
  await details.writeDraft(file, source, sampleEdit());
  const [draft] = (await details.files(file)).filter(entry => entry.endsWith('.draft.json'));
  const invalid = {...sampleEdit(), ranges: [{start: 3, end: 9}]};
  await assert.rejects(details.writeDraft(file, source, invalid), /Sections/);
  await assert.rejects(details.writeDraft(file, source, {...sampleEdit(), ratio: 'unknown'}), /Invalid clip draft/);
  assert.deepEqual(await details.readDraft(file, source), sampleEdit());
  const newer = JSON.stringify({version: 2, source, edit: {futureShape: true}});
  await fs.writeFile(draft, newer);
  await assert.rejects(details.readDraft(file, source), /unsupported format/);
  await assert.rejects(details.writeDraft(file, source, sampleEdit()), /unsupported format/);
  await assert.rejects(details.writeDraft(file, source, null), /unsupported format/);
  assert.equal(await fs.readFile(draft, 'utf8'), newer);
});

test('a recording with the same name and different bytes rejects the old editor and draft', async t => {
  const {file} = await fixture(t);
  const original = details.draftIdentity(await fs.stat(file));
  await details.writeDraft(file, original, sampleEdit());
  await fs.writeFile(file, 'replacement media');
  const replacement = details.draftIdentity(await fs.stat(file));
  await assert.rejects(details.readDraft(file, original), /recording changed/);
  await assert.rejects(details.writeDraft(file, original, sampleEdit()), /recording changed/);
  assert.equal(await details.readDraft(file, replacement), null);
  await details.writeDraft(file, replacement, {...sampleEdit(), mute: false});
  assert.equal((await details.readDraft(file, replacement)).mute, false);
});

test('a queued draft write finishes before clip deletion recycles its files', async t => {
  const {folder, file} = await fixture(t);
  const name = path.basename(file);
  const source = details.draftIdentity(await fs.stat(file));
  const clips = new Clips({folder});
  await clips.list();
  const bin = path.join(folder, 'test-bin');
  await fs.mkdir(bin);
  const save = clips.writeDraft(name, source, sampleEdit());
  const remove = clips.remove({name, confirmed: true}, entry => fs.rename(entry, path.join(bin, path.basename(entry))));
  await assert.rejects(clips.writeDraft(name, source, sampleEdit()), /being deleted/);
  await save;
  await remove;
  assert.deepEqual((await fs.readdir(bin)).sort(), [name, name + '.draft.json', name + '.json']);
  assert.deepEqual(await fs.readdir(path.join(folder, '.orbit')), []);
  assert.equal(clips.draftWrites.size, 0);
});

test('a saved draft remains reachable after its recording falls out of the newest 100', async t => {
  const {folder, file} = await fixture(t);
  const name = path.basename(file);
  await fs.utimes(file, new Date(2000, 0, 1), new Date(2000, 0, 1));
  const source = details.draftIdentity(await fs.stat(file));
  await details.writeDraft(file, source, sampleEdit());
  for (let index = 0; index < 101; index++) {
    await fs.writeFile(path.join(folder, 'Orbit recent ' + index + '.mp4'), 'sample');
  }
  const clips = new Clips({folder});
  const gallery = await clips.list();
  assert.equal(gallery.length, 101);
  assert.equal(gallery.find(item => item.name === name)?.hasDraft, true);
  assert.deepEqual(await clips.readDraft(name, source), sampleEdit());
  await fs.writeFile(file, 'different media');
  await fs.utimes(file, new Date(2000, 0, 1), new Date(2000, 0, 1));
  const replaced = await clips.list();
  assert.equal(replaced.length, 100);
  assert.equal(replaced.some(item => item.name === name), false);
});
