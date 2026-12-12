(()=>{
 const controlMarkup=new WeakMap(),graphStates=new WeakMap(),confirmStates=new WeakMap();
 const escHtml=s=>typeof esc==='function'?esc(s):String(s??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
 const fmtBytes=n=>typeof bytes==='function'?bytes(n):'0 B';
 const art=item=>item.cover||(/^\d+$/.test(String(item.appId))?'https://cdn.akamai.steamstatic.com/steam/apps/'+item.appId+'/library_600x900.jpg':item.hero||null);
 const hasPortrait=item=>Boolean(item.cover||/^\d+$/.test(String(item.appId)));

 function formatPercent(value,done=0,total=0){
  if(!Number.isFinite(value))return '';
  const clamped=Math.max(0,Math.min(100,value));
  if(clamped===0&&done>0&&total>0)return '<0.01%';
  if(clamped>0&&clamped<1)return Number(clamped.toFixed(2))+'%';
  if(clamped>=100)return '100%';
  const one=Math.round(clamped*10+1e-9)/10;
  return (one%1===0?String(Math.round(one)):String(one))+'%';
 }

 function formatDurationShort(sec){
  if(!Number.isFinite(sec)||sec<0)return '';
  const s=Math.round(sec);
  if(s<60)return s+'s';
  const m=Math.floor(s/60),remS=s%60;
  if(m<60)return remS?`${m}m ${remS}s`:`${m}m`;
  const h=Math.floor(m/60),remM=m%60;
  return remM?`${h}h ${remM}m`:`${h}h`;
 }

 function stageSummary(item){
  if(item.stageLabel)return item.stageLabel;
  if(item.status)return item.status;
  if(item.stalled)return 'Download stalled';
  if(item.paused)return 'Download paused';
  if(item.queued)return 'Waiting in queue';
  if(item.failed)return 'Download failed';
  if(item.completed||item.ready)return item.ready?'Ready to install':'Download complete';
  if(item.active)return 'Downloading game files';
  return 'Download queued';
 }

 function providerSourceLabel(item){
  const src=item.source||'Download';
  if(item.confirmed===true){
   if(item.telemetrySource==='steam_cef')return `${src} · Live telemetry`;
   if(item.telemetrySource==='orbit_https')return `${src} · Verified by Orbit`;
   if(item.telemetrySource==='epic_manifest')return `${src} · From launcher manifest`;
   if(item.telemetrySource==='steam_manifest')return `${src} · From manifest`;
   return `${src} · Confirmed`;
  }
  if(item.telemetrySource==='manifest_inferred'||item.confirmed===false)return `${src} · Inferred estimate`;
  return src;
 }

 function shortPath(value){
  if(!value)return '';
  const text=String(value);
  if(text.length<=44)return text;
  const parts=text.split(/[\\/]+/).filter(Boolean);
  if(parts.length<=2)return text;
  const head=/^[a-z]:$/i.test(parts[0])?parts[0]+'\\':parts[0]+'/';
  return head+'…/'+parts.slice(-2).join('/');
 }

 function drawGraph(canvas,item,emptyLabel){
  if(!canvas)return;
  const samples=Array.isArray(item.samples)?item.samples:[];
  const rect=canvas.getBoundingClientRect();
  const w=Math.max(180,Math.round(rect.width||canvas.clientWidth||360));
  const h=Math.max(68,Math.round(rect.height||canvas.clientHeight||88));
  const styles=getComputedStyle(document.documentElement);
  const accent=styles.getPropertyValue('--accent').trim()||'#9ecbff';
  const diskColor=styles.getPropertyValue('--good').trim()||'#57d69a';
  const muted=styles.getPropertyValue('--muted').trim()||'#9aa6bc';
  const line=styles.getPropertyValue('--line').trim()||'#ffffff24';
  const sig=JSON.stringify([w,h,accent,diskColor,item.paused,item.stalled,samples.slice(-60)]);
  const prev=graphStates.get(canvas);
  if(prev===sig)return;
  graphStates.set(canvas,sig);

  const dpr=Math.min(2,window.devicePixelRatio||1);
  if(canvas.width!==Math.round(w*dpr)||canvas.height!==Math.round(h*dpr)){
   canvas.width=Math.round(w*dpr);canvas.height=Math.round(h*dpr);
  }
  const ctx=canvas.getContext('2d');
  if(!ctx)return;
  ctx.save();ctx.scale(dpr,dpr);ctx.clearRect(0,0,w,h);

  const valid=samples.filter(s=>s&&typeof s==='object');
  const maxVal=valid.reduce((m,s)=>Math.max(m,Number(s.netBps)||0,Number(s.diskBps)||0),0);
  const padT=10,padB=10,padL=4,padR=4,pw=w-padL-padR,ph=h-padT-padB;

  ctx.strokeStyle=line;ctx.lineWidth=1;ctx.setLineDash([3,3]);
  for(const frac of [0.25,0.5,0.75]){
   const y=Math.round(padT+ph*frac)+0.5;
   ctx.beginPath();ctx.moveTo(padL,y);ctx.lineTo(w-padR,y);ctx.stroke();
  }
  ctx.setLineDash([]);

  if(!valid.length||maxVal<=0){
   ctx.fillStyle=muted;ctx.font='500 11px '+styles.fontFamily;
   ctx.textAlign='center';ctx.textBaseline='middle';
   ctx.fillText(emptyLabel||(item.paused?'Transfer paused · No active throughput':item.queued?'Waiting in queue':'No recent throughput samples'),w/2,h/2);
   ctx.restore();
   return;
  }

  const ceiling=Math.max(1024,maxVal*1.12);
  const count=valid.length;
  const xAt=i=>count<=1?padL+pw:padL+(i/(count-1))*pw;
  const yAt=v=>padT+ph-(Math.max(0,v)/ceiling)*ph;

  const hasNet=valid.some(s=>typeof s.netBps==='number');
  const hasDisk=valid.some(s=>typeof s.diskBps==='number'&&s.diskBps>0);

  if(hasNet){
   ctx.beginPath();
   valid.forEach((s,i)=>{const x=xAt(i),y=yAt(Number(s.netBps)||0);if(i===0)ctx.moveTo(x,y);else ctx.lineTo(x,y);});
   ctx.strokeStyle=accent;ctx.lineWidth=2;ctx.lineJoin='round';ctx.lineCap='round';ctx.stroke();
   ctx.lineTo(xAt(count-1),padT+ph);ctx.lineTo(xAt(0),padT+ph);ctx.closePath();
   ctx.fillStyle=accent;ctx.globalAlpha=0.18;ctx.fill();ctx.globalAlpha=1;
  }

  if(hasDisk){
   ctx.beginPath();
   valid.forEach((s,i)=>{const x=xAt(i),y=yAt(Number(s.diskBps)||0);if(i===0)ctx.moveTo(x,y);else ctx.lineTo(x,y);});
   ctx.strokeStyle=diskColor;ctx.lineWidth=1.75;ctx.setLineDash([5,3]);ctx.lineJoin='round';ctx.stroke();ctx.setLineDash([]);
  }
  ctx.restore();
 }

 function buildDefaultControls(item){
  const parts=[],menu=[];
  const game=state.games?.find(g=>g.id===item.id||(item.appId&&g.versions?.some(v=>Number(v.appId)===Number(item.appId))));
  if(item.native){
   if(item.ready)parts.push(`<button type="button" class="primary-button" data-dl-action="native-install" data-dl-id="${escHtml(item.nativeId||item.id)}">Install now</button>`);
   else if(item.failed||item.paused)parts.push(`<button type="button" class="primary-button" data-dl-action="native-retry" data-dl-id="${escHtml(item.nativeId||item.id)}">Retry download</button>`);
   if(item.active)parts.push(`<button type="button" class="subtle-button" data-dl-action="native-cancel" data-dl-confirm="Stop downloading ${escHtml(item.title)}?" data-dl-id="${escHtml(item.nativeId||item.id)}">Cancel</button>`);
   if(item.destination)parts.push(`<button type="button" class="subtle-button" data-dl-action="reveal-native" data-dl-id="${escHtml(item.nativeId||item.id)}">Open folder</button>`);
  }else if(item.source==='Steam'&&item.appId){
   if(item.active&&!item.paused)parts.push(`<button type="button" class="primary-button" data-dl-action="steam-pause" data-dl-app="${escHtml(item.appId)}">Pause</button>`);
   else if(!item.completed)parts.push(`<button type="button" class="primary-button" data-dl-action="steam-resume" data-dl-app="${escHtml(item.appId)}">${item.paused?'Resume':'Download now'}</button>`);
   if((item.completed||game?.installed)&&item.id)parts.push(`<button type="button" class="${item.completed?'primary-button':'subtle-button'}" data-dl-action="launch" data-dl-game="${escHtml(item.id)}">Play</button>`);
   if((item.destination||game?.installed)&&item.id)parts.push(`<button type="button" class="subtle-button" data-dl-action="folder" data-dl-game="${escHtml(item.id)}">Open folder</button>`);
   parts.push(`<button type="button" class="subtle-button" data-dl-action="transfer" data-dl-version="${escHtml(item.versionId||item.id)}">Manage download</button>`);
   if(!item.active&&!item.completed)menu.push(`<button type="button" role="menuitem" data-orbit-icon="downloads" data-dl-action="steam-priority" data-dl-app="${escHtml(item.appId)}">Download next</button>`);
   if(!item.completed)menu.push(`<button type="button" role="menuitem" data-orbit-icon="trash" data-dl-action="steam-unschedule" data-dl-confirm="Remove ${escHtml(item.title)} from the Steam queue?" data-dl-app="${escHtml(item.appId)}">Remove from queue</button>`);
   if(item.id&&game)menu.push(`<button type="button" role="menuitem" data-orbit-icon="info" data-dl-action="details" data-dl-game="${escHtml(item.id)}">Game details</button>`);
   menu.push(`<button type="button" role="menuitem" data-orbit-icon="external" data-dl-action="open-client" data-dl-source="Steam">Open Steam downloads</button>`);
  }else{
   if(item.source)parts.push(`<button type="button" class="primary-button" data-dl-action="open-client" data-dl-source="${escHtml(item.source)}">Open ${escHtml(item.source)}</button>`);
   if((item.destination||game?.installed)&&item.id)parts.push(`<button type="button" class="subtle-button" data-dl-action="folder" data-dl-game="${escHtml(item.id)}">Open folder</button>`);
   parts.push(`<button type="button" class="subtle-button" data-dl-action="transfer" data-dl-version="${escHtml(item.versionId||item.id)}">Manage</button>`);
   if(item.id&&game)menu.push(`<button type="button" role="menuitem" data-orbit-icon="info" data-dl-action="details" data-dl-game="${escHtml(item.id)}">Game details</button>`);
  }
  if(menu.length){
   parts.push(`<div class="download-overflow-wrap"><button type="button" class="subtle-button download-overflow-trigger" data-dl-overflow aria-haspopup="menu" aria-expanded="false" aria-label="More download actions">More ▾</button><div class="download-overflow-menu" role="menu" hidden>${menu.join('')}</div></div>`);
  }
  return parts.join('');
 }

 function render(root,item,controls){
  if(!item){root.hidden=true;root.replaceChildren();delete root.dataset.key;confirmStates.delete(root);return;}
  root.hidden=false;
  const key=item.key||String(item.appId||item.id);
  const portrait=hasPortrait(item);
  const image=art(item);
  const telemetryTiles=[];
  telemetryTiles.push(['Provider',item.source||'Unavailable']);
  telemetryTiles.push(['Speed',item.active&&item.rate>0?fmtBytes(item.rate)+'/s':item.paused?'Paused':'Unavailable']);
  if(item.peakRate>0)telemetryTiles.push(['Peak speed',fmtBytes(item.peakRate)+'/s']);
  if(item.averageRate>0)telemetryTiles.push(['Average speed',fmtBytes(item.averageRate)+'/s']);
  if(item.diskRate>0||item.diskRate===0&&(item.active||item.paused))telemetryTiles.push(['Disk write',item.diskRate>0?fmtBytes(item.diskRate)+'/s':'Idle']);
  if(item.elapsedSeconds>0)telemetryTiles.push(['Elapsed',formatDurationShort(item.elapsedSeconds)]);
  if(item.active&&Number.isFinite(item.etaSeconds)&&item.etaSeconds>0)telemetryTiles.push(['Remaining',formatDurationShort(item.etaSeconds)]);
  if(item.installTotalBytes>0&&item.installedBytes!=null&&item.installTotalBytes!==item.total){
   const instPct=formatPercent(item.installPercent,item.installedBytes,item.installTotalBytes);
   telemetryTiles.push(['Installed',`${fmtBytes(item.installedBytes)} / ${fmtBytes(item.installTotalBytes)}${instPct?' ('+instPct+')':''}`]);
  }
  if(Number.isFinite(item.verificationPercent)){
   telemetryTiles.push(['Verifying',formatPercent(item.verificationPercent,1,100)]);
  }
  if(item.destination){
   telemetryTiles.push(['Destination',shortPath(item.destination),item.destination,'is-wide']);
  }

  if(root.dataset.key!==key){
   root.dataset.key=key;
   confirmStates.delete(root);
   root.classList.toggle('is-portrait-art',portrait);
   root.classList.toggle('is-landscape-art',!portrait&&Boolean(image));
   root.innerHTML=`
    <div class="download-banner-hero-grid">
     <div class="download-banner-art ${portrait?'is-portrait':'is-landscape'}" aria-hidden="true">${image?`<img src="${escHtml(image)}" alt="" decoding="async">`:'<div class="download-art-fallback">↓</div>'}</div>
     <div class="download-banner-content">
      <div class="download-banner-top">
       <span class="eyebrow" data-banner-stage></span>
       <span class="download-provider-tag" data-banner-provider></span>
      </div>
      <h2 data-banner-title></h2>
      <p class="download-banner-substatus" data-banner-substatus hidden></p>
      <div class="download-banner-progress">
       <div class="transfer-heading">
        <span data-banner-bytes></span>
        <strong data-banner-percent></strong>
       </div>
       <progress max="100" data-banner-progress></progress>
       <div class="download-banner-stats">
        <span data-banner-rate></span>
        <span data-banner-eta></span>
       </div>
      </div>
      <div class="download-telemetry-grid" data-banner-telemetry></div>
      <div class="download-graph-panel" data-banner-graph-panel>
       <div class="download-graph-header">
        <span>Recent activity</span>
        <span class="download-graph-legend">
         <span class="legend-net"><i></i>Network</span>
         <span class="legend-disk"><i></i>Disk</span>
        </span>
        <strong data-banner-graph-scale></strong>
       </div>
       <canvas class="download-activity-canvas" height="88" aria-label="Download network and disk activity graph"></canvas>
      </div>
      <div class="download-confirm-inline" data-banner-confirm hidden role="alert">
       <span data-confirm-text></span>
       <div class="settings-actions">
        <button type="button" class="subtle-button" data-confirm-keep>Keep</button>
        <button type="button" class="primary-button game-close-danger" data-confirm-proceed>Confirm</button>
       </div>
      </div>
      <div class="settings-actions" data-banner-actions></div>
     </div>
    </div>`;
   const game=state.games?.find(g=>g.id===item.id||g.versions?.some(v=>Number(v.appId)>0&&Number(v.appId)===Number(item.appId)));
   if(game&&window.OrbitConsole&&!image){
    root.querySelector('.download-banner-art').innerHTML=OrbitConsole.artwork(game,'download-banner-picture','cover');
    OrbitConsole.observeArtwork(root);
   }
   const img=root.querySelector('.download-banner-art img');
   if(img)img.onerror=()=>{img.replaceWith(Object.assign(document.createElement('div'),{className:'download-art-fallback',textContent:'↓'}));};
  }

  root.dataset.state=item.stalled?'stalled':item.paused?'paused':item.failed?'failed':item.queued?'queued':item.completed?'completed':item.active?'active':'idle';
  root.querySelector('[data-banner-title]').textContent=item.title;
  root.querySelector('[data-banner-stage]').textContent=stageSummary(item);
  root.querySelector('[data-banner-provider]').textContent=providerSourceLabel(item);
  const sub=root.querySelector('[data-banner-substatus]');
  if(item.error){sub.textContent=item.error;sub.hidden=false;}
  else if(item.phase&&item.phase!==stageSummary(item)&&!/^Download$/i.test(item.phase)){sub.textContent=item.phase;sub.hidden=false;}
  else{sub.textContent='';sub.hidden=true;}

  const dlDone=item.downloadedBytes??item.done??0,dlTotal=item.downloadTotalBytes??item.total??0;
  root.querySelector('[data-banner-bytes]').textContent=dlTotal>0?`${fmtBytes(dlDone)} of ${fmtBytes(dlTotal)} downloaded`:(item.done>0?fmtBytes(item.done)+' downloaded':'Waiting for size from provider');
  const pctStr=formatPercent(item.percent,dlDone,dlTotal);
  root.querySelector('[data-banner-percent]').textContent=pctStr||(item.active?'In progress':'');
  const p=root.querySelector('progress');
  p.setAttribute('aria-label','Download progress for '+item.title);
  if(item.percent==null||!Number.isFinite(item.percent))p.removeAttribute('value');
  else p.value=Math.max(0,Math.min(100,item.percent));

  root.querySelector('[data-banner-rate]').textContent=item.active&&item.rate>0?fmtBytes(item.rate)+'/s':'';
  root.querySelector('[data-banner-eta]').textContent=item.active&&Number.isFinite(item.etaSeconds)&&item.etaSeconds>0?formatDurationShort(item.etaSeconds)+' remaining':'';

  const grid=root.querySelector('[data-banner-telemetry]');
  const gridSig=JSON.stringify(telemetryTiles);
  if(grid.dataset.sig!==gridSig){
   grid.dataset.sig=gridSig;
   grid.innerHTML=telemetryTiles.map(([label,val,full,cls])=>`<div class="download-telemetry-cell${cls?' '+cls:''}"${full?` title="${escHtml(full)}"`:''}><span>${escHtml(label)}</span><strong>${escHtml(val)}</strong></div>`).join('');
  }

  const samples=Array.isArray(item.samples)?item.samples:[];
  const graphPanel=root.querySelector('[data-banner-graph-panel]');
  const peakInSamples=samples.reduce((m,s)=>Math.max(m,Number(s?.netBps)||0,Number(s?.diskBps)||0),0);
  const scaleEl=root.querySelector('[data-banner-graph-scale]');
  const hasAnyTelemetry=samples.length>0||item.rate>0||item.diskRate>0;
  graphPanel.hidden=false;
  scaleEl.textContent=peakInSamples>0?'Peak '+fmtBytes(peakInSamples)+'/s':(item.telemetrySource==='epic_manifest'?'Unavailable':'Idle');
  drawGraph(root.querySelector('.download-activity-canvas'),item,item.telemetrySource==='epic_manifest'?'Live speed telemetry unavailable from Epic Games manifest':'');

  const actionsMarkup=controls!==undefined&&controls!==null&&controls!==''?controls:buildDefaultControls(item);
  const actions=root.querySelector('[data-banner-actions]');
  if(controlMarkup.get(actions)!==actionsMarkup){
   const focused=actions.contains(document.activeElement);
   const previousAction=focused?document.activeElement.dataset.dlAction:null;
   actions.innerHTML=actionsMarkup;
   controlMarkup.set(actions,actionsMarkup);
   window.OrbitDesktop?.enhance(actions);
   if(focused){
    const buttons=[...actions.querySelectorAll('button:not(:disabled)')];
    (buttons.find(b=>b.dataset.dlAction===previousAction)||buttons[0])?.focus({preventScroll:true});
   }
  }
  if(!hasAnyTelemetry&&!samples.length&&item.completed)graphPanel.hidden=true;
 }

 function bindActions(root,onRefresh){
  if(!root||root.dataset.dlActionsBound==='true')return;
  root.dataset.dlActionsBound='true';
  root.addEventListener('keydown',e=>{
   const wrap=e.target.closest('.download-overflow-wrap');
   if(!wrap)return;
   const trigger=wrap.querySelector('[data-dl-overflow]'),menu=wrap.querySelector('.download-overflow-menu');
   const buttons=[...menu.querySelectorAll('button:not(:disabled)')];
   if(e.key==='Escape'&&!menu.hidden){
    e.preventDefault();e.stopPropagation();menu.hidden=true;trigger.setAttribute('aria-expanded','false');trigger.focus();return;
   }
   if(e.key==='Tab'){if(!menu.hidden&&menu.contains(document.activeElement))trigger.focus({preventScroll:true});menu.hidden=true;trigger.setAttribute('aria-expanded','false');return;}
   if(!['ArrowDown','ArrowUp','Home','End'].includes(e.key))return;
   e.preventDefault();menu.hidden=false;trigger.setAttribute('aria-expanded','true');
   const index=buttons.indexOf(document.activeElement);
   const next=e.key==='Home'?0:e.key==='End'?buttons.length-1:e.key==='ArrowDown'?(index+1)%buttons.length:(index<=0?buttons.length-1:index-1);
   buttons[next]?.focus();
  });
  root.addEventListener('click',async e=>{
   const keep=e.target.closest('[data-confirm-keep]');
   if(keep){const box=root.querySelector('[data-banner-confirm]');if(box)box.hidden=true;confirmStates.delete(root);return;}
   const proceed=e.target.closest('[data-confirm-proceed]');
   if(proceed){
    const pending=confirmStates.get(root);
    const box=root.querySelector('[data-banner-confirm]');
    if(box)box.hidden=true;
    confirmStates.delete(root);
    if(pending)await pending();
    return;
   }
   const overflowBtn=e.target.closest('[data-dl-overflow]');
   if(overflowBtn){
    const menu=overflowBtn.parentElement?.querySelector('.download-overflow-menu');
    if(menu){const next=menu.hidden;root.querySelectorAll('.download-overflow-menu').forEach(m=>{if(m!==menu)m.hidden=true;});menu.hidden=!next;overflowBtn.setAttribute('aria-expanded',String(next));if(next)menu.querySelector('button:not(:disabled)')?.focus();}
    return;
   }
   const btn=e.target.closest('[data-dl-action]');
   if(!btn)return;
   const focusedMenu=document.activeElement?.closest?.('.download-overflow-wrap');
   const returnTrigger=focusedMenu&&root.contains(focusedMenu)?focusedMenu.querySelector('[data-dl-overflow]'):null;
   root.querySelectorAll('.download-overflow-menu').forEach(m=>m.hidden=true);
   root.querySelectorAll('[data-dl-overflow]').forEach(b=>b.setAttribute('aria-expanded','false'));
   returnTrigger?.focus({preventScroll:true});

   const act=btn.dataset.dlAction;
   const runAction=async()=>{
    btn.disabled=true;
    try{
     if(act==='steam-pause'||act==='steam-resume'||act==='steam-priority'||act==='steam-unschedule'){
      const cmd=act.replace('steam-','');
      const appId=Number(btn.dataset.dlApp);
      const res=await window.orbit.steamControl({action:cmd,appId,index:0});
      if(res?.message&&typeof toast==='function')toast(res.message);
     }else if(act==='native-cancel'){
      await window.orbit.cancelInstallerDownload(btn.dataset.dlId);
     }else if(act==='native-retry'){
      await window.orbit.retryInstallerDownload?.(btn.dataset.dlId);
     }else if(act==='native-install'){
      await OrbitInstall.confirmFile(await window.orbit.downloadedInstaller(btn.dataset.dlId));
     }else if(act==='reveal-native'){
      await window.orbit.revealDownload?.(btn.dataset.dlId);
     }else if(act==='folder'){
      await window.orbit.folder(btn.dataset.dlGame);
     }else if(act==='launch'){
      if(typeof play==='function')play(btn.dataset.dlGame);
     }else if(act==='details'){
      if(typeof showDetails==='function')showDetails(btn.dataset.dlGame);
     }else if(act==='open-client'){
      const src=btn.dataset.dlSource;
      if(['Steam','Epic Games'].includes(src))await window.orbit.openDownloads(src);
      else await window.orbit.openInstallStore(src);
     }else if(act==='transfer'){
      if(typeof onRefresh==='function')onRefresh('transfer',btn.dataset.dlVersion);
     }
     if(act!=='transfer'&&typeof onRefresh==='function')await onRefresh('refresh');
    }catch(err){
     if(typeof toast==='function')toast(err.message,true);
    }finally{
     if(btn.isConnected)btn.disabled=false;
    }
   };

   if(btn.dataset.dlConfirm){
    const box=root.querySelector('[data-banner-confirm]'),txt=root.querySelector('[data-confirm-text]');
    if(box&&txt){
     txt.textContent=btn.dataset.dlConfirm;
     confirmStates.set(root,runAction);
     box.hidden=false;
     box.querySelector('[data-confirm-keep]')?.focus();
     return;
    }
   }
   await runAction();
  });

  if(!window.__orbitDownloadHeroOverflowBound){
   window.__orbitDownloadHeroOverflowBound=true;
   document.addEventListener('click',e=>{
    if(!e.target.closest?.('.download-overflow-wrap')){
     document.querySelectorAll('.download-overflow-menu:not([hidden])').forEach(m=>m.hidden=true);
     document.querySelectorAll('[data-dl-overflow][aria-expanded="true"]').forEach(b=>b.setAttribute('aria-expanded','false'));
    }
   });
  }
 }

 function watch(root,refresh,{interval=1000}={}){
  const dialog=root.closest('dialog');let timer,busy=false,stopped=false,observer;
  const alive=()=>root.isConnected&&(!dialog||dialog.open&&!dialog.classList.contains('dialog-closing'));
  const visible=()=>!document.hidden&&root.checkVisibility();
  function stop(){if(stopped)return;stopped=true;clearTimeout(timer);document.removeEventListener('visibilitychange',visibility);dialog?.removeEventListener('close',stop);observer?.disconnect();}
  function schedule(){clearTimeout(timer);if(stopped)return;if(!alive()){stop();return;}if(visible())timer=setTimeout(tick,interval);}
  async function tick(){clearTimeout(timer);if(stopped||busy)return;if(!alive()){stop();return;}if(!visible())return;busy=true;try{await refresh();}catch{}finally{busy=false;schedule();}}
  function visibility(){clearTimeout(timer);if(!alive()){stop();return;}if(visible())void tick();}
  document.addEventListener('visibilitychange',visibility);dialog?.addEventListener('close',stop);
  if(dialog){observer=new MutationObserver(()=>{if(!alive())stop();});observer.observe(dialog,{attributes:true,attributeFilter:['open','class'],childList:true});}
  schedule();return stop;
 }

 window.OrbitDownloadHero={render,watch,bindActions,formatPercent,formatDurationShort};
})();
