const fs=require('node:fs/promises'),path=require('node:path'),{constants}=require('node:fs'),{randomUUID}=require('node:crypto'),{execFile}=require('node:child_process');
const {validate:validateCuts}=require('./ui/clip-cut-model.js');
const LIMIT=128*1024,migrations=new Map();
function location(file){if(!path.isAbsolute(file)||!/^Orbit .+\.mp4(?:\.partial)?$/i.test(path.basename(file)))throw Error('Choose a saved recording.');return path.join(path.dirname(file),'.orbit',path.basename(file)+'.json');}
async function directory(file,create=false){const dir=path.dirname(location(file));let stat;try{stat=await fs.lstat(dir);}catch(error){if(error.code!=='ENOENT')throw error;if(!create)return null;try{await fs.mkdir(dir);}catch(e){if(e.code!=='EEXIST')throw e;}stat=await fs.lstat(dir);if(process.platform==='win32')await new Promise(resolve=>execFile(path.join(process.env.SystemRoot||'C:\\Windows','System32/attrib.exe'),['+H',dir],{windowsHide:true},()=>resolve()));}if(!stat.isDirectory()||stat.isSymbolicLink())throw Error('The clip details folder changed. Choose another clips folder.');return dir;}
async function raw(file){try{const stat=await fs.lstat(file);if(!stat.isFile()||stat.isSymbolicLink())throw Error('The clip details changed. Refresh Clips before deleting.');if(stat.size>LIMIT)throw Error('Clip details exceeded their size limit.');return {bytes:await fs.readFile(file),stat};}catch(error){if(error.code==='ENOENT')return null;throw error;}}
function parse(row){const value=JSON.parse(row.bytes.toString('utf8'));if(!value||typeof value!=='object'||Array.isArray(value))throw Error('Invalid clip details.');return value;}
function writing(meta){if(!meta.recording||!Number.isSafeInteger(meta.writerPid)||meta.writerPid<=0)return false;try{process.kill(meta.writerPid,0);return true;}catch(error){return error.code!=='ESRCH';}}
async function read(file){location(file);try{if(await directory(file)){const row=await raw(location(file));if(row)return parse(row);}}catch{}const row=await raw(file+'.json');return row?parse(row):{};}
async function writePrivate(dest,value,flush=false){const text=JSON.stringify(value);if(Buffer.byteLength(text)>LIMIT)throw Error('Clip details exceeded their size limit.');await raw(dest);const temp=dest+'.'+randomUUID()+'.tmp';try{await fs.writeFile(temp,text,{encoding:'utf8',flag:'wx',flush});await fs.rename(temp,dest);}finally{await fs.unlink(temp).catch(()=>{});}return dest;}
async function write(file,value){await directory(file,true);return writePrivate(location(file),value);}

const draftIdentity=stat=>stat.size+':'+stat.mtimeMs;
function draftLocation(file){
 if(!/\.mp4$/i.test(file))throw Error('Choose a completed recording.');
 return location(file).slice(0,-5)+'.draft.json';
}
function normalizeDraft(edit){
 if(!edit||typeof edit!=='object'||typeof edit.mute!=='boolean'
   ||!['original','landscape','vertical','square'].includes(edit.ratio)
   ||!['contain','cover'].includes(edit.fit))throw Error('Invalid clip draft.');
 const {duration,ratio,mute}=edit;
 const ranges=validateCuts(edit.ranges,duration).map(({start,end})=>({start,end}));
 return {duration,ranges,ratio,fit:ratio==='original'?'contain':edit.fit,mute};
}
async function verifyDraftSource(file,source){
 const stat=await fs.lstat(file);
 if(!stat.isFile()||stat.isSymbolicLink()||source!==draftIdentity(stat))throw Error('The recording changed. Reopen the editor.');
}
async function draftRow(dest){
 const row=await raw(dest);
 if(!row)return null;
 const value=parse(row);
 if(value.version!==1||typeof value.source!=='string')throw Error('This clip draft uses an unsupported format.');
 return value;
}
async function readDraft(file,source){
 const dest=draftLocation(file);
 await verifyDraftSource(file,source);
 if(!await directory(file))return null;
 const value=await draftRow(dest);
 return value?.source===source?normalizeDraft(value.edit):null;
}
async function draftInventory(file){
 const dir=file&&await directory(file);
 const extension='.draft.json';
 return new Set(dir?(await fs.readdir(dir)).filter(name=>name.endsWith(extension)).map(name=>name.slice(0,-extension.length)):[]);
}
async function listedDraft(file,stat){
 if(!/\.mp4$/i.test(file))return false;
 const dest=draftLocation(file);
 try{
  const value=await draftRow(dest);
  return value?.source===draftIdentity(stat)&&!!normalizeDraft(value.edit);
 }catch{return false;}
}
async function writeDraft(file,source,edit){
 const dest=draftLocation(file);
 const next=edit===null?null:normalizeDraft(edit);
 await verifyDraftSource(file,source);
 if(!await directory(file,next!==null))return;
 const previous=await draftRow(dest);
 if(next===null){
  if(previous?.source===source)await fs.unlink(dest);
  return;
 }
 await writePrivate(dest,{version:1,source,edit:next},true);
}
async function files(file){
 const paths=[];
 if(await directory(file)){
  const candidates=[location(file)];
  if(/\.mp4$/i.test(file))candidates.push(draftLocation(file));
  for(const target of candidates)if(await raw(target))paths.push(target);
 }
 if(await raw(file+'.json'))paths.push(file+'.json');
 return paths;
}
async function migrateOne(file){const legacy=file+'.json',row=await raw(legacy);if(!row)return false;const meta=parse(row);if(!['session','replay'].includes(meta.kind)&&typeof meta.gameTitle!=='string'&&typeof meta.source!=='string'&&typeof meta.gameId!=='string')return false;if(writing(meta))return false;const media=await fs.lstat(file);if(!media.isFile()||media.isSymbolicLink())return false;await directory(file,true);const target=location(file);let existing=await raw(target);if(existing&&!existing.bytes.equals(row.bytes))return false;if(!existing){try{await fs.copyFile(legacy,target,constants.COPYFILE_EXCL);}catch(error){if(error.code!=='EEXIST')throw error;}existing=await raw(target);}if(!existing?.bytes.equals(row.bytes))return false;const current=await raw(legacy);if(!current||current.stat.ino!==row.stat.ino||current.stat.mtimeMs!==row.stat.mtimeMs||!current.bytes.equals(row.bytes))return false;await fs.unlink(legacy);return true;}
function migrate(file){location(file);if(migrations.has(file))return migrations.get(file);const job=migrateOne(file).finally(()=>migrations.delete(file));migrations.set(file,job);return job;}
module.exports={location,read,write,files,migrate,writing,draftIdentity,readDraft,writeDraft,draftInventory,listedDraft};
