/* Compatibility oracle: synthetic data only; never opens a live Orbit profile. */
const fs=require('node:fs'),path=require('node:path');
const root=path.resolve(__dirname,'..'),src=path.resolve(root,'../src');
const {ActivityHistory}=require(path.join(src,'activity-history.cjs'));
const {records}=require(path.join(src,'activity-records.cjs'));
const {RecordedPlays}=require(path.join(src,'recorded-plays.cjs'));
const DAY=86400000,now=Date.parse('2026-11-10T18:00:00Z');
let serial=0;const row=(game='doom',start=now-3600000,length=600000,extra={})=>({id:'row-'+String(++serial).padStart(4,'0'),gameId:game,title:game==='doom'?'DOOM':'Portal 2',startedAt:start,endedAt:start+length,...extra});
const cases=[];
function add(name,rows,options={}){
 const data={version:1,sessions:rows,...options.data},clock=options.now??now;
 try{
  if(data.version!==1||!Array.isArray(data.sessions))throw Error('Invalid session history.');
  const h=new ActivityHistory('unused-fixture',{clock:()=>clock});h.rows=records(data.sessions,clock);h.plays=data.playCounts===undefined?RecordedPlays.seed(h.rows):RecordedPlays.read(data.playCounts);h.prune();
  const day=t=>{const d=new Date(t);return Date.UTC(d.getFullYear(),d.getMonth(),d.getDate())/DAY;};
  const times=[clock,...h.rows.map(r=>r.launchAt??r.startedAt)],days=Object.fromEntries(times.map(t=>[String(t),day(t)]));
  cases.push({name,data,now:clock,scope:options.scope??null,days,expected:h.snapshot(options.scope)});
 }catch{cases.push({name,data,now:clock,error:true});}
}
add('empty',[]);
add('one recorded game',[row()]);
add('same game same day',[row(),row('doom',now-600000)]);
add('consecutive local dates',[0,1,2,3].map(n=>row('doom',now-n*DAY-3600000)));
add('yesterday keeps streak',[1,2,3].map(n=>row('doom',now-n*DAY-3600000)));
add('missed day resets streak',[2,3,4].map(n=>row('doom',now-n*DAY-3600000)));
add('game scope excludes other launches',[row('doom'),row('portal',now-DAY),row('doom',now-2*DAY)],{scope:'doom'});
add('unknown game is empty',[row()],{scope:'unknown'});
add('spring daylight saving local days',[row('doom',Date.parse('2026-03-07T18:00:00Z')),row('doom',Date.parse('2026-03-08T17:00:00Z')),row('doom',Date.parse('2026-03-09T17:00:00Z'))],{now:Date.parse('2026-03-09T22:00:00Z')});
add('autumn daylight saving local days',[row('doom',Date.parse('2026-10-31T17:00:00Z')),row('doom',Date.parse('2026-11-01T18:00:00Z')),row('doom',Date.parse('2026-11-02T18:00:00Z'))],{now:Date.parse('2026-11-02T22:00:00Z')});
add('launch time rather than overnight observation',[row('doom',now-300000,100000,{launchAt:now-DAY})]);
add('restarted observation same launch counts once',[row('doom',now-3600000,300000,{launchAt:now-7200000}),row('doom',now-600000,300000,{launchAt:now-7200000})]);
add('merged play keys deduplicate',[row('doom',now-3600000,60000,{playKeys:['launch:123','session:test']}),row('doom',now-600000,60000,{playKeys:['launch:123']})]);
add('nearby sessions combine but gaps are excluded',[row('doom',now-3600000,600000),row('doom',now-2940000,600000)]);
add('overlapping observations union time',[row('doom',now-3600000,600000),row('doom',now-3300000,600000)]);
add('correction intervals exclude sleep',[row('doom',now-3600000,1800000,{intervals:[[now-3600000,now-3300000],[now-2100000,now-1800000]],corrected:true})]);
add('empty valid intervals have zero time',[row('doom',now-3600000,600000,{intervals:[]})]);
add('invalid intervals fall back to boundaries',[row('doom',now-3600000,600000,{intervals:[[now,now+1]]})]);
add('invalid launch time falls back to observation',[row('doom',now-3600000,600000,{launchAt:now+100000})]);
add('rolling week clips time correctly',[row('doom',now-7*DAY-300000,600000)]);
add('future invalid rows are filtered',[row('doom',now+120000)]);
add('invalid row title is filtered',[row('doom',now-600000,60000,{title:'🌙'.repeat(151)})]);
add('old sessions expire but seeded totals remain',[row('doom',now-181*DAY),row('doom')]);
add('stored lifetime total outlives retained sessions',[row()],{data:{playCounts:[{gameId:'doom',count:180,recent:['launch:1']}]}});
add('totals saturate safely',[row()],{data:{playCounts:[{gameId:'doom',count:Number.MAX_SAFE_INTEGER,recent:[]},{gameId:'portal',count:40,recent:[]}]}});
add('snapshot limits to 100 sessions',Array.from({length:130},(_,i)=>row('doom',now-(i+1)*3600000,60000)));
add('retention caps source rows at 1000',Array.from({length:1100},(_,i)=>row(i%2?'doom':'portal',now-(1100-i)*600000,60000)));
add('malformed saved totals fail',[row()],{data:{playCounts:[{gameId:'doom',count:-1,recent:[]}]}});
add('duplicate saved totals fail',[row()],{data:{playCounts:[{gameId:'doom',count:1,recent:[]},{gameId:'doom',count:1,recent:[]}]}});
add('unknown schema fails',[],{data:{version:2}});
fs.writeFileSync(path.join(root,'fixtures/history-golden.json'),JSON.stringify(cases));
console.log(JSON.stringify({syntheticOnly:true,cases:cases.length,timeZone:Intl.DateTimeFormat().resolvedOptions().timeZone}));
