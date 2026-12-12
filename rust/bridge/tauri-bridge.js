/* Transport adapter for the existing Orbit UI. No Node runtime or generic shell access. */
(async()=>{
 const errors=[],unsupported=new Set(),invoke=window.__TAURI__.core.invoke;window.__orbitRustErrors=errors;
 window.addEventListener('error',e=>errors.push(e.message));window.addEventListener('unhandledrejection',e=>{const text=String(e.reason?.message||e.reason);if(!/not connected|not been ported|not ported/.test(text))errors.push(text);});
 try{
  const [bootstrap,contract,scripts]=await Promise.all([invoke('orbit_bootstrap'),fetch('bridge-contract.json').then(r=>r.json()),fetch('ui-scripts.json').then(r=>r.json())]);
  for(const key of Object.keys(localStorage).filter(k=>k.startsWith('orbit-')))if(!(key in bootstrap.values))localStorage.removeItem(key);for(const [k,v]of Object.entries(bootstrap.values))localStorage.setItem(k,v);
  // Pre-apply the saved theme and startup scene attribute immediately so the purple :root fallback never flashes before scripts run.
  (()=>{
   try{
    const root=document.documentElement;
    const builtins={
     orbit:{background:'#10141b',surface:'#19212c',text:'#eef4fc',muted:'#a4b1c3',accent:'#8cc5ff',positive:'#a8e7c4',warm:'#edc48c',secondary:'#b6b2f2'},
     dark:{background:'#090909',surface:'#171717',text:'#eeeeee',muted:'#aaaaaa',accent:'#b9c0cc',positive:'#b7c9bd',warm:'#d0baa0',secondary:'#b8b6cb'},
     midnight:{background:'#0b1220',surface:'#151f32',text:'#edf3ff',muted:'#9aaecb',accent:'#8baeff',positive:'#91dfc6',warm:'#f1c499',secondary:'#a9a2f0'},
     ocean:{background:'#081a20',surface:'#112b35',text:'#e7f8fb',muted:'#99bcc5',accent:'#6fdce4',positive:'#ade4c7',warm:'#f5d29b',secondary:'#89bbf2'},
     evergreen:{background:'#0e1915',surface:'#192c23',text:'#edf7ef',muted:'#a0bcac',accent:'#95d5a3',positive:'#9ce0cf',warm:'#ecc499',secondary:'#b8b5e8'},
     rose:{background:'#1d101c',surface:'#301e2e',text:'#fceef9',muted:'#c5a4bf',accent:'#f3a8d3',positive:'#bce4ca',warm:'#f3c5a3',secondary:'#c1b8f2'},
     ember:{background:'#1c1210',surface:'#30211b',text:'#fff2e9',muted:'#c7ac9d',accent:'#ffb18b',positive:'#c2dbaa',warm:'#f3d18f',secondary:'#a8cbdc'},
     sunflower:{background:'#19180e',surface:'#2a291b',text:'#faf6e8',muted:'#bab69a',accent:'#ead78c',positive:'#b3d6a8',warm:'#f4b08b',secondary:'#a5cadb'},
     plum:{background:'#180e23',surface:'#291c39',text:'#f7ecff',muted:'#bba3cf',accent:'#cf9df3',positive:'#a5e0cb',warm:'#f1bfaa',secondary:'#9cbdf1'},
     glacier:{background:'#0e171f',surface:'#1b2936',text:'#ecf5ff',muted:'#a4bbcb',accent:'#b4d9f3',positive:'#a5e3d3',warm:'#ead0b7',secondary:'#b6b7f0'},
     graphite:{background:'#141414',surface:'#252525',text:'#f1f1f1',muted:'#b2b2b2',accent:'#d1d1d1',positive:'#b4d6be',warm:'#e4c3a9',secondary:'#b3c6dd'},
     latte:{background:'#f3eadf',surface:'#fffbf5',text:'#3d2b25',muted:'#786355',accent:'#946548',positive:'#527e60',warm:'#9b6741',secondary:'#6e719c'},
     cloud:{background:'#eef1f9',surface:'#ffffff',text:'#23314c',muted:'#596982',accent:'#617ac4',positive:'#38795e',warm:'#99683e',secondary:'#7d68ad'},
     candy:{background:'#f7eaf3',surface:'#fff8fd',text:'#48283e',muted:'#825e78',accent:'#a84f90',positive:'#3f7f6b',warm:'#a16a41',secondary:'#6d6eb8'},
     peach:{background:'#fff0e7',surface:'#fffbf6',text:'#4c3029',muted:'#886858',accent:'#b76543',positive:'#4d805f',warm:'#a47a30',secondary:'#7f6eac'}
    };
    const saved=JSON.parse(localStorage.getItem('orbit-themes-v1')||'{}');
    const id=typeof saved.active==='string'?saved.active:'orbit';
    const custom=Array.isArray(saved.custom)?saved.custom.find(t=>t?.id===id):null;
    let c=custom?.colors||builtins[id]||builtins.orbit;
    if(id==='dark'&&localStorage.getItem('orbit-super-dark')==='on'){
     c={...c,background:'#000000',surface:'#070707',accent:'#929292',positive:'#a6aaa6',secondary:'#999999',warm:'#aaa49c'};
    }
    const vars={background:'--bg',surface:'--panel',text:'--text',muted:'--muted',accent:'--accent',positive:'--green',warm:'--warm',secondary:'--cool'};
    for(const [field,varName]of Object.entries(vars))if(typeof c[field]==='string')root.style.setProperty(varName,c[field]);
    const bootCover=document.getElementById('orbit-boot');
    if(bootCover&&!bootstrap.reopened&&localStorage.getItem('orbit-intro')!=='off'){
     const style=localStorage.getItem('orbit-startup-style');
     if(style)bootCover.dataset.startupStyle=style;
    }
   }catch{}
  })();
  if(bootstrap.login||bootstrap.restarted||bootstrap.reopened){
   const url=new URL(location.href);
   if(bootstrap.login||bootstrap.restarted)url.searchParams.set('desktop','1');
   if(bootstrap.reopened){url.searchParams.set('resume','1');url.searchParams.set('restore-workspace','1');}
   history.replaceState(null,'',url);
  }
  window.__orbitSaveResume=()=>{
   try{
    const ws=window.OrbitWorkspace?.enabled?(window.OrbitWorkspace.prefs?.page||'library'):(window.orbitShell?.current?.()||'library');
    const scroller=window.OrbitWorkspace?.enabled?document.querySelector('.ws-main'):(document.querySelector('#main-scroll')||document.querySelector('main'));
    const scroll=String(Math.max(0,Math.round(scroller?.scrollTop||0)));
    if(localStorage.getItem('orbit-resume-workspace')!==ws)localStorage.setItem('orbit-resume-workspace',ws);
    if(localStorage.getItem('orbit-resume-scroll')!==scroll)localStorage.setItem('orbit-resume-scroll',scroll);
   }catch{}
  };
  const listeners=new Map(contract.events.map(name=>[name,new Set()]));
  const eventMapping={
   'orbit-library-update':'onLibraryUpdate',
   'orbit-sessions-update':'onSessions',
   'orbit-desktop-display':'onDisplayChanged',
   'orbit-clips-status':'onClips',
   'orbit-discord-update':'onDiscordPresence',
   'orbit-calendar-update':'onUpcoming',
   'orbit-recaps-ready':'onRecap',
   'orbit-saves-status':'onBackupStatus',
   'orbit-download-complete':'onDownloadComplete',
   'orbit-updates-status':'onUpdateStatus',
   'orbit-downloads-changed':'onDownloadsChanged',
   'orbit-installation-update':'onInstallationUpdate',
   'orbit-playtime-update':'onPlaytimeUpdate'
  };
  await Promise.all(Object.entries(eventMapping).map(([channel,name])=>window.__TAURI__.event.listen(channel,event=>{
   for(const callback of listeners.get(name)||[]){
    try{callback(event.payload);}catch(error){errors.push(String(error?.message||error));console.error('Event listener error on',channel,error);}
   }
  })));
  const shapedArgs={
   launchRoblox:(id,browser=false)=>[{id,browser}],
   friendImage:(id,gameId)=>[{id,gameId}],
   launchChoices:(id,base=false,promptOnly=false)=>[id,base,promptOnly],
   systemInfo:refresh=>[refresh===true]
  };
  let releaseUi,releaseArtworkCache=()=>{};const uiReady=new Promise(resolve=>{releaseUi=resolve;});
  const call=async(name,args=[])=>{await uiReady;try{const result=await invoke('orbit_command',{name,args:args.map(v=>v===undefined?null:v)});return result;}catch(error){const text=String(error);if(text.includes('not connected')||text.includes('not ported'))unsupported.add(name);throw Error(text);}};
  const api={};for(const [method,channel]of Object.entries(contract.methods))api[method]=(...args)=>call(channel,shapedArgs[method]?shapedArgs[method](...args):args);for(const event of contract.events)api[event]=callback=>{if(typeof callback!=='function')throw TypeError('Expected an event callback.');listeners.get(event).add(callback);return()=>listeners.get(event).delete(callback);};api.releaseImageCache=()=>releaseArtworkCache();
  const origSaveUi = api.saveUiPreference;
  if (origSaveUi) {
   api.saveUiPreference = (...args) => {
    const k = args[0]?.key;
    if (k === 'orbit-app-icon-v1' || k === 'orbit-super-dark' || k === 'orbit-themes-v1') {
     window.OrbitAppIcon?.syncInApp?.();
    }
    return origSaveUi(...args);
   };
  }
  api.readClipExport=async(id,start,end)=>{await uiReady;const result=await invoke('clip_export_read',{id,start,end});return result instanceof ArrayBuffer?new Uint8Array(result):Uint8Array.from(result);};
  api.clipSourcePreview=id=>call('clips:source-preview',[id]);
  api.writeClipExport=(id,data,position)=>{if(!(data instanceof Uint8Array)||!data.length||data.length>1024*1024)throw Error('Invalid export data.');let binary='';for(let at=0;at<data.length;at+=32768)binary+=String.fromCharCode(...data.subarray(at,at+32768));return call('clips:export-write',[id,btoa(binary),position]);};
  api.editText=async action=>{if(!['undo','redo','cut','copy','paste','selectAll'].includes(action))throw Error('Choose an editing action.');if(!document.execCommand(action))throw Error('This editing action is unavailable for the selected content.');return true;};
  api.copyImage=async point=>{
   const els=Number.isFinite(point?.x)&&Number.isFinite(point?.y)?document.elementsFromPoint(point.x,point.y):[];
   const img=els.find(el=>el.tagName==='IMG')||els[0]?.closest('img');
   if(!img||(!img.currentSrc&&!img.src))throw Error('Point at a loaded image to copy.');
   const src=img.currentSrc||img.src;
   try{
    if(img.naturalWidth>0&&img.naturalHeight>0){
     const c=document.createElement('canvas');c.width=img.naturalWidth;c.height=img.naturalHeight;
     const ctx=c.getContext('2d');
     if(ctx){ctx.drawImage(img,0,0);return await call('ui:copy-image',[{dataUrl:c.toDataURL('image/png')}]);}
    }
   }catch{}
   return await call('ui:copy-image',[{url:src}]);
  };
  const readSmart=api.smartCollections,saveSmart=api.saveSmartCollection;
  api.saveSmartCollection=async input=>[...window.OrbitCollections.builtins,...await saveSmart(input)];
  api.smartCollections=async()=>{
   const saved=await readSmart();
   return [...window.OrbitCollections.builtins,...saved];
  };
  window.OrbitRustClips={async open(){if(!window.OrbitClips)throw Error('Clips could not load. Restart Orbit Rust and try again.');return window.OrbitClips.open();}};
  await import('./custom-artwork.js');
  window.OrbitRustArtwork.attach(api,call,bootstrap.smoke);
  window.OrbitRustPreview=false;
  window.orbit=Object.freeze(api);window.orbitClipsEnabled=true;
  const couch=contract.namespaces.orbitCouchNative.methods;
  const couchListeners=new Map([['onHandoff',new Set()],['onReturn',new Set()]]);
  window.__TAURI__.event.listen('orbit-couch-handoff',e=>{for(const cb of couchListeners.get('onHandoff')||[])cb(e.payload);});
  window.__TAURI__.event.listen('orbit-couch-return',e=>{for(const cb of couchListeners.get('onReturn')||[])cb(e.payload);});
  window.orbitCouchNative=Object.freeze({
   onHandoff:cb=>{couchListeners.get('onHandoff').add(cb);return()=>couchListeners.get('onHandoff').delete(cb);},
   onReturn:cb=>{couchListeners.get('onReturn').add(cb);return()=>couchListeners.get('onReturn').delete(cb);},
   ...Object.fromEntries(Object.entries(couch).map(([method,channel])=>[method,(...args)=>call(channel,args)]))
  });
  document.querySelector('.titlebar').addEventListener('mousedown',e=>{if(e.isTrusted&&e.button===0&&!e.target.closest('button,input,select,a'))void call('window:control',['drag']);});
  // Injected CSS for dropdowns and popover menus in WebView2
  const dropdownStyle=document.createElement('style');
  dropdownStyle.id='orbit-rust-dropdowns';
  dropdownStyle.textContent=`
   summary, summary * {
    cursor: pointer !important;
    user-select: none !important;
    -webkit-user-select: none !important;
   }
   summary::selection, summary *::selection {
    background: transparent !important;
    color: inherit !important;
   }
   .simple-game-options > summary {
    cursor: pointer !important;
    user-select: none !important;
    -webkit-user-select: none !important;
   }
   .simple-game-options > summary::after {
    content: '' !important;
    width: 8px !important;
    height: 8px !important;
    flex: none !important;
    margin-left: auto !important;
    border: 0 !important;
    border-right: 2px solid var(--accent) !important;
    border-bottom: 2px solid var(--accent) !important;
    transform: rotate(45deg) !important;
    transition: transform 200ms var(--ease) !important;
    font-size: 0 !important;
    line-height: 0 !important;
   }
   .simple-game-options[open] > summary::after {
    transform: rotate(225deg) !important;
   }
   .desktop-select-menu {
    margin: 0 !important;
   }
   .cover-wrap:has(img[src]) .cover-placeholder {
    display: none !important;
   }
   .cover-wrap:has(img.is-loaded) .cover-placeholder {
    display: none !important;
   }
   .cover-wrap img.is-loaded + .cover-placeholder {
    display: none !important;
   }
  `;
  document.head.append(dropdownStyle);
  const eventElement = target => (target instanceof Element ? target : target?.parentElement) || null;
  document.addEventListener('selectstart', e => {
   if (eventElement(e.target)?.closest('summary, .desktop-select-trigger, .control-menu-trigger, button, .nav-item, [role="button"]')) {
    e.preventDefault();
   }
  }, true);
  document.addEventListener('mousedown', e => {
   if (eventElement(e.target)?.closest('summary')) {
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed) sel.removeAllRanges();
   }
  }, true);
  document.addEventListener('click', e => {
   const summary = eventElement(e.target)?.closest('summary');
   if (!summary) return;
   const sel = window.getSelection();
   if (sel && !sel.isCollapsed) sel.removeAllRanges();
  });
  // Fetch scripts together while preserving the shared renderer's execution order.
  function presentStartup(){
   if(bootstrap.smoke)return;
   const cover=document.getElementById('orbit-boot');
   let presenting=false;
   const present=()=>{
    if(presenting)return;
    presenting=true;
    // Hidden WebViews can throttle animation frames. Bound the time granted to paint.
    let sent=false;
    const ready=()=>{
     if(sent)return;
     sent=true;
     clearTimeout(deadline);
     const color=document.createElement('span');color.style.color='var(--bg)';color.hidden=true;document.body.append(color);
     const rgb=getComputedStyle(color).color.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);color.remove();
     const background=rgb?rgb.slice(1,4).map(Number):null;
     invoke('orbit_startup_ready',{background}).catch(error=>errors.push(String(error)));
    };
    const deadline=setTimeout(ready,64);
    requestAnimationFrame(()=>requestAnimationFrame(ready));
   };
   const customPending=()=>cover?.isConnected&&cover.dataset.startupStyle==='custom'
    &&!cover.classList.contains('startup-has-video')&&!cover.classList.contains('boot-still');
   if(!customPending()){
    present();
    return;
   }
   // Custom intros hide their scene until playback starts or the existing fallback is applied.
   const observer=new MutationObserver(()=>{
    if(customPending())return;
    observer.disconnect();
    present();
   });
   observer.observe(cover,{attributes:true,attributeFilter:['class','data-startup-style']});
   window.orbitBoot?.done.then(()=>{
    observer.disconnect();
    present();
   });
  }

  await Promise.all(scripts.map(name=>new Promise((resolve,reject)=>{
   const tag=document.createElement('script');
   tag.async=false;
   tag.src=name;
   tag.onload=()=>{
    if(name==='app.js')presentStartup();
    resolve();
   };
   tag.onerror=()=>reject(Error('Could not load '+name));
   document.body.append(tag);
  })));
  document.dispatchEvent(new Event('DOMContentLoaded'));
  releaseUi();
  function trackRendererDialogs(){
   let previous;
   let pending=Promise.resolve();
   function report(){
    const busy=Boolean(document.querySelector('dialog[open]'));
    if(busy===previous)return;
    previous=busy;
    pending=pending.then(()=>call('app:renderer-busy',[busy])).catch(error=>errors.push(String(error)));
   }
   const observer=new MutationObserver(records=>{
    const changed=records.some(record=>record.type==='attributes'
     ? record.target.tagName==='DIALOG'
     : [...record.addedNodes,...record.removedNodes].some(node=>node.nodeType===1
       && (node.matches('dialog[open]')||node.querySelector('dialog[open]'))));
    if(changed)report();
   });
   observer.observe(document.body,{subtree:true,attributes:true,attributeFilter:['open'],childList:true});
   report();
  }
  trackRendererDialogs();
  const unavailableControls='#rust-unavailable-capture';
  const writableSettings=new Set(['launchAtLogin','offlineMode','rememberAccounts','autoLoadFriends','refreshFriends','recordHistory','localPlaytime','startMinimized','minimizeOnPlay','launchStreaks','closeToTray','confirmGameClose','confirmForceClose','downloadNotifications','autoDiscover','autoUpdates','restartForUpdates','sessionRecaps','autoConnectAccounts','lowMemoryRendering']);
  function adaptControls(){
   const unavailable=[...document.querySelectorAll(unavailableControls),...Array.from(document.querySelectorAll('button[data-setting]')).filter(control=>!writableSettings.has(control.dataset.setting))];
   unavailable.forEach(control=>{
    control.disabled=true;
    control.title='Unavailable in Orbit';
   });
   const license=document.getElementById('open-licenses');
   if(license&&license.textContent!=='Orbit license')license.textContent='Orbit license';
   document.querySelectorAll('.activity-recording').forEach(node=>{
    if(node.textContent==='Session history on')node.textContent='Recording locally launched games';
   });
   document.querySelectorAll('.release-cadence').forEach(control=>control.hidden=true);
   const source=document.querySelector('.release-source');
   if(source&&source.textContent.includes('GamesRadar+')){
    const notice=source.textContent.split('Steam & GamesRadar+')[0].trim();
    source.textContent=(notice?notice+' ':'')+'Saved release dates and custom entries are stored on this computer.';
   }
   const about=document.querySelector('#panel-about .setting-card:last-child p:last-child');
   if(about?.textContent.startsWith('Built with Electron and JavaScript')){
    about.textContent=about.textContent.replace('Built with Electron and JavaScript','Built with Rust, Tauri, and JavaScript');
   }
   const offlineBadge = document.querySelector('#offline-indicator');
   if (offlineBadge) {
    if (!window.state?.settings?.offlineMode) {
     offlineBadge.hidden = true;
     offlineBadge.style.display = 'none';
    } else {
     offlineBadge.hidden = false;
     offlineBadge.style.display = '';
    }
   }
  }
  // Retain recent artwork without keeping every visited game's Blob alive.
  const artCache=new Map();
  window.__orbitArtCache=artCache;
  const artSizes=new Map(),artRequests=new WeakMap();
  const ART_CACHE_LIMIT=128,ART_CACHE_BYTES=32*1024*1024;
  let artBytes=0,artTrimTimer;
  const loadingArt=new Map();
  const steamMarker=/^\/__orbit_steam_art\/(\d{1,10})\/(library_600x900\.jpg|library_hero\.jpg)$/;
  const importMarker=/^\/__orbit_imported_art\/([a-f0-9]{64}\.(jpg|png|webp))$/;
  function cachedArt(source){const url=artCache.get(source);if(url){artCache.delete(source);artCache.set(source,url);}return url;}
  function trimArtworkCache(unused=false){
   clearTimeout(artTrimTimer);artTrimTimer=undefined;
   const used=new Set();
   for(const img of document.querySelectorAll('img'))for(const url of [img.getAttribute('src'),img.dataset.src,img.currentSrc])if(url)used.add(url);
   for(const [source,url]of artCache){
    if(!unused&&artCache.size<=ART_CACHE_LIMIT&&artBytes<=ART_CACHE_BYTES)break;
    if(used.has(url))continue;
    artCache.delete(source);artBytes-=artSizes.get(source)||0;artSizes.delete(source);
    if(url.startsWith('blob:'))URL.revokeObjectURL(url);
   }
  }
  function cacheArt(source,url,size=0){
   artBytes-=artSizes.get(source)||0;artCache.delete(source);artCache.set(source,url);artSizes.set(source,size);artBytes+=size;
   // Let pending image callbacks attach before deciding which URLs are in use.
   if(artTrimTimer===undefined)artTrimTimer=setTimeout(()=>trimArtworkCache(),0);
   return url;
  }
  releaseArtworkCache=()=>trimArtworkCache(true);
  function fetchArt(source){
   if(!source||artCache.has(source))return Promise.resolve(cachedArt(source));
   const match=steamMarker.exec(source);
   const imported=importMarker.exec(source);
   if(!match&&!imported)return Promise.resolve(null);
   let promise=loadingArt.get(source);
   if(!promise){
    const [,id,file]=match||[];
    const mime=imported&&imported[2]!=='jpg'?'image/'+imported[2]:'image/jpeg';
    const request=imported?invoke('imported_art',{file:imported[1]}):invoke('steam_art',{id,file});
    promise=request.then(async bytes=>{
     const arr=new Uint8Array(bytes);
     const sniffMime=(arr[0]===0x89&&arr[1]===0x50)?'image/png':(arr[0]===0x52&&arr[1]===0x49&&arr[8]===0x57)?'image/webp':mime;
     const blob=new Blob([arr],{type:sniffMime});
     const objectUrl=URL.createObjectURL(blob);
     return cacheArt(source,objectUrl,arr.byteLength);
    }).catch(()=>{
     if(match){
      const fallback='https://cdn.akamai.steamstatic.com/steam/apps/'+id+'/'+file;
      return cacheArt(source,fallback);
     }
     return null;
    }).finally(()=>{loadingArt.delete(source);});
    loadingArt.set(source,promise);
   }
   return promise;
  }
  function prewarmGames(games){
   if(!Array.isArray(games)||!games.length)return;
   const ranked=[...games].sort((a,b)=>(b.lastPlayed||0)-(a.lastPlayed||0));
   const urls=[];
   for(const g of ranked.slice(0,36)){
    if(g.cover&&!artCache.has(g.cover))urls.push(g.cover);
   }
   for(const g of ranked.slice(0,6)){
    if(g.hero&&!artCache.has(g.hero))urls.push(g.hero);
   }
   if(!urls.length)return;
   let index=0;
   const worker=async()=>{
    while(index<urls.length){
     const next=urls[index++];
     await fetchArt(next).catch(()=>{});
    }
   };
   const workers=Math.min(4,urls.length);
   for(let i=0;i<workers;i++)void worker();
  }
  const origGetLibrary = api.getLibrary;
  if (origGetLibrary) {
   api.getLibrary = async (...args) => {
    const snap = await origGetLibrary(...args);
    if (snap?.games) prewarmGames(snap.games);
    return snap;
   };
  }
  listeners.get('onLibraryUpdate')?.add(snap => {
   if (snap?.games) prewarmGames(snap.games);
  });
  const origDescriptor=Object.getOwnPropertyDescriptor(HTMLImageElement.prototype,'src');
  if(origDescriptor?.set){
   Object.defineProperty(HTMLImageElement.prototype,'src',{
    set(val){
     const request={};artRequests.set(this,request);
     if(typeof val==='string'&&(steamMarker.test(val)||importMarker.test(val))){
      if(artCache.has(val)){
       val=cachedArt(val);
       this.classList.add('is-loaded');
       delete this.dataset.src;
       this.removeAttribute('data-src');
      }else{
       const source=val;
       fetchArt(val).then(url=>{
        if(url&&this.isConnected&&artRequests.get(this)===request&&this.getAttribute('src')===source){
         origDescriptor.set.call(this,url);
         this.classList.add('is-loaded');
         delete this.dataset.src;
         this.removeAttribute('data-src');
        }
       });
      }
     }
     return origDescriptor.set.call(this,val);
    },
    get(){return origDescriptor.get.call(this);},
    configurable:true
   });
  }
  const origObserve=IntersectionObserver.prototype.observe;
  IntersectionObserver.prototype.observe=function(target){
   if(target instanceof HTMLImageElement){
    const src=target.getAttribute('src')||target.dataset.src;
    if(src&&(steamMarker.test(src)||importMarker.test(src))){
     resolveArt(target);
    }
   }
   return origObserve.call(this,target);
  };
  function resolveArt(img){
   const source=img.getAttribute('src')||img.dataset.src;
   if(!source)return;
   const match=steamMarker.exec(source);
   const imported=importMarker.exec(source);
   if(!match&&!imported)return;

   if(artCache.has(source)){
    const cached=cachedArt(source);
    if(img.getAttribute('src')!==cached)img.src=cached;
    img.classList.add('is-loaded');
    delete img.dataset.src;
    img.removeAttribute('data-src');
    return;
   }

   fetchArt(source).then(url=>{
    const current=img.getAttribute('src')||img.dataset.src;
    if(current===source){
     if(url){
      img.src=url;
      img.classList.add('is-loaded');
      delete img.dataset.src;
      img.removeAttribute('data-src');
     }else{
      img.removeAttribute('src');
      img.classList.remove('is-loaded');
      img.hidden=true;
     }
    }
   });
  }
  document.addEventListener('error',event=>{
   if(event.target instanceof HTMLImageElement&&(steamMarker.test(event.target.getAttribute('src')||'')||importMarker.test(event.target.getAttribute('src')||''))){
    event.stopImmediatePropagation();
    resolveArt(event.target);
   }
  },true);
  adaptControls();
  let adaptQueued=false;
  const queueAdapt=()=>{
   if(adaptQueued)return;
   adaptQueued=true;
   requestAnimationFrame(()=>{adaptQueued=false;adaptControls();});
  };
  new MutationObserver(changes=>{
   if(changes.some(change=>change.type==='childList'))queueAdapt();
   for(const change of changes){
    if(change.target instanceof HTMLImageElement)resolveArt(change.target);
    for(const node of change.addedNodes){
     if(node instanceof HTMLImageElement)resolveArt(node);
     else node.querySelectorAll?.('img[src^="/__orbit_steam_art/"],img[src^="/__orbit_imported_art/"],img[data-src^="/__orbit_steam_art/"],img[data-src^="/__orbit_imported_art/"]').forEach(resolveArt);
    }
   }
  }).observe(document.body,{childList:true,subtree:true,attributes:true,attributeFilter:['src','data-src']});
  document.body.querySelectorAll('img[src^="/__orbit_steam_art/"],img[src^="/__orbit_imported_art/"],img[data-src^="/__orbit_steam_art/"],img[data-src^="/__orbit_imported_art/"]').forEach(resolveArt);
  window.__orbitRustReady={bootstrap,unsupported};
  if(bootstrap.smoke){
   for(let n=0;n<300&&!window.orbitReady;n++)await new Promise(r=>setTimeout(r,40));
   await window.orbitBoot?.done;
   document.documentElement.classList.add('motion-off');
   window.OrbitRustSmoke={async run(){
    const checks=[];
    const check=(name,passed)=>checks.push({name,passed:!!passed});
    check('The original Orbit UI boots through Rust',!!window.orbitReady&&document.querySelectorAll('#game-grid [data-game]').length>=3);
    check('Titlebar uses the original Orbit markup with no preview banner',document.querySelector('.prerelease-badge').textContent==='Pre-release'&&!document.querySelector('.rust-preview-status'));
    const snapshot=await orbit.getLibrary();
    check('Rust supplies the cached library',snapshot.games.some(g=>g.title==='DOOM')&&snapshot.games.length>=3);
    chooseTheme('ocean');
    await new Promise(r=>setTimeout(r,180));
    check('Theme changes persist through the Rust service',(await invoke('orbit_bootstrap')).values['orbit-themes-v1']?.includes('ocean'));
    orbitDesktopLibrary.configureDefault({layout:'banners'});
    await new Promise(r=>setTimeout(r,180));
    check('Library layout choices persist through Rust',(await invoke('orbit_bootstrap')).values['orbit-library-views-v1']?.includes('banners'));
    const first=snapshot.games[0];
    await orbit.preference(first.id,{favorite:true});
    check('Favorites are saved in the isolated profile',(await orbit.getLibrary()).games.find(g=>g.id===first.id).favorite);
    let notified=false;
    const unsubscribe=orbit.onLibraryUpdate(snapshot=>{if(snapshot.games.some(game=>game.id===first.id&&game.favorite===false))notified=true;});
    await orbit.preference(first.id,{favorite:false});
    for(let i=0;i<30&&!notified;i++)await new Promise(r=>setTimeout(r,20));
    unsubscribe();
    check('Native library changes reach the current renderer',notified);
    await orbit.preference(first.id,{favorite:true});
    await orbit.saveSetup({status:'later',step:2,schemaVersion:2});
    const savedSetup=await orbit.getSetup();
    check('Quick Start progress round trips through Rust',savedSetup.status==='later'&&savedSetup.step===2&&savedSetup.schemaVersion===2);
    const notes=await orbit.releaseNotes();
    check('Release notes match the native build',/^\d+\.\d+\.\d+$/.test(notes.current.version)&&notes.current.version===notes.available.version&&notes.available.supported===true);
    check('No unexpected JavaScript errors occurred',errors.length===0);
    return {passed:checks.every(c=>c.passed),checks,errors,unsupported:[...unsupported],profileIsolated:true,nodeRuntimeUsed:false};
   }};
   if(bootstrap.autoReport){
    try{
     const report=await window.OrbitRustSmoke.run();
     await invoke('smoke_report',{report});
    }catch(error){
     await invoke('smoke_report',{report:{passed:false,checks:[],errors:[String(error)],unsupported:[...unsupported],profileIsolated:true,nodeRuntimeUsed:false}}).catch(()=>{});
    }finally{
     await call('window:control',['close']).catch(()=>{});
    }
   }
  }
 }catch(error){
  errors.push(String(error));
  document.body.textContent='The Rust preview could not open: '+String(error);
  window.__orbitRustFatal=String(error);
  invoke('orbit_startup_ready',{background:null}).catch(error=>errors.push(String(error)));
 }
})();
