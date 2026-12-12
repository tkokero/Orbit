/* Context follows the pointed surface; actions reuse existing page handlers. */
(()=>{
 let sequence=0,job=0;
 const item=(id,label,run,enabled=true)=>({id,label,run,enabled}),divider={type:'separator'};
 const text=node=>(node?.getAttribute?.('aria-label')||node?.textContent||'').trim().replace(/\s+/g,' ').slice(0,300);
 const copy=value=>window.orbit.copyText(String(value||''));
 const click=node=>{if(node?.isConnected&&!node.disabled)node.click();};
 const field=t=>t.closest('textarea,input:not([type]),input:is([type=text],[type=search],[type=password],[type=email],[type=url],[type=number],[type=tel]),[contenteditable=true],[contenteditable=""]');
 function selection(target){const input=field(target),s=window.getSelection();let range=null;try{if(s?.rangeCount)range=s.getRangeAt(0).cloneRange();}catch{}
  return {input,start:input?.selectionStart,end:input?.selectionEnd,range,text:input?input.type==='password'?'':input.isContentEditable?String(s||'').slice(0,100000):typeof input.selectionStart==='number'?input.value.slice(input.selectionStart,input.selectionEnd):'':String(s||'').slice(0,100000)};
 }
 function restore(saved){const input=saved.input;if(input?.isConnected){input.focus({preventScroll:true});try{if(typeof saved.start==='number')input.setSelectionRange(saved.start,saved.end);}catch{}}else if(saved.range){try{const s=window.getSelection();s.removeAllRanges();s.addRange(saved.range);}catch{}}}
 function edits(target,saved){const input=saved.input,readOnly=input.readOnly||input.disabled,secret=input.type==='password',has=Boolean(saved.text);
  const run=action=>()=>{restore(saved);if(!window.OrbitRustPreview)return window.orbit.editText(action);if(!document.execCommand(action))throw Error('This text action is unavailable here.');};
  return {label:secret?'Password':'Text',items:[item('undo','Undo',run('undo'),!readOnly),item('redo','Redo',run('redo'),!readOnly),divider,item('cut','Cut',run('cut'),!readOnly&&!secret&&has),item('copy','Copy',()=>copy(saved.text),!secret&&has),item('paste','Paste',run('paste'),!readOnly),divider,item('select-all','Select all',run('selectAll'))]};
 }
 function gameFor(target){const control=target.closest('[data-game],[data-recent],[data-list-play],[data-return-game],[data-couch-play],[data-context-game],[data-quick-play],[data-quick-details],[data-unified-game]');const id=control&&(control.dataset.game||control.dataset.recent||control.dataset.listPlay||control.dataset.returnGame||control.dataset.couchPlay||control.dataset.contextGame||control.dataset.quickPlay||control.dataset.quickDetails||control.dataset.unifiedGame);
  if(id)return state.games.find(g=>g.id===id);if(target.closest('#hero'))return state.games.find(g=>g.id===state.featured);
  const dialog=target.closest('.game-details-dialog,.launch-mode-dialog');if(dialog){const title=dialog.querySelector('h2')?.textContent||'';return [...state.games].sort((a,b)=>b.title.length-a.title.length).find(g=>title===g.title||title.startsWith(g.title+' · '));}return null;
 }
 async function gameMenu(g){const rows=await window.orbit.contextMenuItems({id:g.id,section:state.section,list:state.list});return {label:g.title,items:rows,dispatch:command=>runContextAction(g.id,command)};}
 async function recentFriend(friend){const d=window.friendsUI?.getData(),people=(d?.friends||[]).filter(p=>p.id===friend.id),name=friend.name;
  modal(name+' · Recent games','<div class="friend-recent-detail"><p role="status">Loading recent games…</p></div>');const root=document.querySelector('.friend-recent-detail');
  const result=await window.orbit.friendActivity(people[0]?.id||friend.id);if(!root?.isConnected)return;root.innerHTML=(result.games||[]).map(g=>'<div class="friend-recent-row"><strong>'+esc(g.title)+'</strong><span>'+(g.minutes==null?'Hours unavailable':esc((g.minutes/60).toLocaleString(undefined,{maximumFractionDigits:1}))+' h total')+'</span></div>').join('')||'<p class="small-note">Recent games are unavailable or private.</p>';
 }
 function friendMenu(target){const card=target.closest('[data-friend-profile],[data-ws-friend]'),raw=window.friendsUI?.getData(),all=window.OrbitFriendLinksUI?.view(raw)||raw?.friends||[],f=card&&all.find(p=>{const id=card.dataset.friendProfile||card.dataset.wsFriend;return p.id===id||p.profiles?.some(profile=>profile.id===id);});if(!f)return null;
  const profiles=f.profiles||[f],steam=profiles.find(p=>p.platform==='Steam'),linked=profiles.length>1;
  return {label:f.name,items:[...profiles.map(p=>item('open-profile-'+p.platform,'Open '+p.platform+' profile',()=>orbit.friendProfile(p.id))),item('copy-name','Copy friend name',()=>copy(f.name)),...profiles.map(p=>item('profile-link-'+p.platform,'Copy '+p.platform+' profile link',()=>copy(p.platform==='Steam'?'https://steamcommunity.com/profiles/'+p.platformId+'/':'https://discord.com/users/'+p.platformId))),...(steam?[item('recent-games','View recent Steam games…',()=>recentFriend(steam))]:[]),divider,item('profile-links',linked?'Manage linked profiles…':'Link another profile…',()=>OrbitFriendLinksUI.openManager(f.id),Boolean(OrbitFriendLinks.account(raw))),...(linked?[item('unlink','Unlink profiles',()=>OrbitFriendLinksUI.unlink(steam.id,profiles.find(p=>p.platform==='Discord').id))]:[])]};
 }
 function popupMenu(dialog){const heading=text(dialog.querySelector('h1,h2'))||dialog.getAttribute('aria-label')||'Menu',scroll=dialog.querySelector('#modal-body,article,.installation-body')||dialog;return {label:heading,items:[...(window.OrbitPopupPositions?[item('center-popup','Center this popup',()=>OrbitPopupPositions.center(dialog))]:[]),item('copy-heading','Copy title',()=>copy(heading)),item('top','Scroll to top',()=>scroll.scrollTo({top:0,behavior:'instant'}),scroll.scrollTop>0),...(dialog.matches('.popup-resizable')?[item('reset-popup',OrbitPopups.snapshot.shared?'Reset shared popup size':'Reset this popup size',()=>{const grip=dialog.querySelector('.popup-resize-handle');grip?.dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));})]:[])]};}
 function settingMenu(target){const group=target.closest('.setting-card,.profile-field,.couch-control-row,.discord-setting-row')||target.closest('label'),label=text(group?.querySelector('h3,label')||group)||text(target),help=group?.querySelector('[data-orbit-help]');return {label:'Setting',items:[item('copy-setting','Copy setting name',()=>copy(label)),...(help?[item('setting-help','Show help',()=>click(help))]:[])]};}
 function pageMenu(){const couch=document.documentElement.classList.contains('couch-home-active')&&window.OrbitCouch?.route;const page=couch?(['home','library','favorites'].includes(couch)?'library':couch):(window.orbitShell?.current()||state.section),main=document.querySelector('#main-scroll'),top=item('page-top','Scroll to top',()=>main.scrollTo({top:0,behavior:'instant'}),main.scrollTop>0);
  if(page==='friends')return {label:'Friends',items:[item('profile-links','Manage profile links…',()=>OrbitFriendLinksUI.openManager(),Boolean(OrbitFriendLinks.account(friendsUI.getData()))),item('copy-friends','Copy visible friend names',()=>copy([...document.querySelectorAll('#friends-grid .friend-name')].map(n=>n.textContent).join('\n')),Boolean(document.querySelector('#friends-grid .friend-card'))),item('friends-refresh','Refresh presence',()=>friendsUI.refresh()),divider,top]};
  if(page==='downloads')return {label:'Downloads',items:[item('steam-downloads','Open Steam downloads',()=>window.orbit.openDownloads('Steam')),item('epic-downloads','Open Epic downloads',()=>window.orbit.openDownloads('Epic Games')),item('download-clear-filters','Clear download filters',()=>{const root=document.querySelector('#download-center');for(const control of root?.querySelectorAll('[name=query],[name=source],[name=status]')||[]){control.value='';control.dispatchEvent(new Event(control.tagName==='SELECT'?'change':'input',{bubbles:true}));}}),divider,top]};
  if(page==='store')return {label:'Radar',items:[item('wish-add','Add a wishlist entry…',()=>window.orbitPlus.editWish({},document.querySelector('#radar-saved'))),item('deals-refresh','Refresh Steam deals',()=>click(document.querySelector('#deals-refresh'))),divider,top]};
  if(!['library','tools'].includes(page))return {label:text(document.querySelector('#couch-home .couch-route-heading h1'))||page,items:[item('copy-page','Copy page title',()=>copy(text(document.querySelector('#couch-home .couch-route-heading h1'))||page)),top]};
  return {label:page==='tools'?'Tools':'Library',library:true};
 }
 async function build(target,point,saved=selection(target)){
  if(saved.input)return edits(target,saved);
  const windowControls=target.closest('.window-buttons');if(windowControls)return {label:'Window',items:[item('window-minimize','Minimize window',()=>click(document.querySelector('[data-window=minimize]'))),item('window-maximize','Maximize or restore window',()=>click(document.querySelector('[data-window=maximize]')))]};
  const reader=target.closest('.orbit-news-reader'),link=target.closest('a[href]'),image=target.closest('img');
  if(link){const href=link.getAttribute('href');if(/^https?:\/\//i.test(href||''))return {label:'Link',items:[item('open-link','Open link',()=>link.matches('[data-article-link]')?click(link):window.orbit.openWebLink(href)),item('copy-link','Copy link address',()=>copy(href)),...(saved.text?[item('copy-selection','Copy selected text',()=>copy(saved.text))]:[])]};}
  if(reader)return {label:'News',items:[...(saved.text?[item('copy-selection','Copy selected text',()=>copy(saved.text)),divider]:[]),...(image?[item('copy-image','Copy image',()=>window.orbit.copyImage(point))]:[]),item('copy-news-title','Copy article title',()=>copy(reader.querySelector('h1')?.textContent||reader.getAttribute('aria-label'))),item('copy-article','Copy article text',()=>copy(reader.querySelector('article')?.innerText)),item('news-browser','Open original article',()=>click(reader.querySelector('[data-news-browser]')))]};
  const clipMenu=window.OrbitClips?.menu(target);if(clipMenu)return clipMenu;
  const workspaceMenu=window.OrbitWorkspace?.enabled&&OrbitWorkspace.menu(target);if(workspaceMenu)return workspaceMenu;
  const activity=window.OrbitActivityCorrections?.menu(target);if(activity)return activity;
  const friend=friendMenu(target);if(friend){if(image?.naturalWidth&&!window.OrbitRustPreview)friend.items.unshift(item('copy-image','Copy image',()=>window.orbit.copyImage(point)));return friend;}
  const provider=target.closest('[data-social-provider]');if(provider){const id=provider.dataset.socialProvider,p=window.friendsUI?.getData()?.providers?.find(p=>p.id===id),label=p?.name||text(provider.querySelector('strong')),connecting=provider.dataset.socialConnecting==='true'||p?.connecting;return {label,items:[item('copy-provider','Copy platform name',()=>copy(label)),item('provider-client','Open platform client',()=>window.orbit.openSocialClient(id)),...(p?.friendsSupported?[item('provider-reconnect',p.connected?'Reconnect friends…':'Connect friends…',()=>friendsUI.connect(id),!connecting)]:[]),...(p?.connected||p?.saved||connecting?[divider,item('provider-disconnect',connecting?'Cancel sign-in':'Disconnect friends',()=>friendsUI.disconnect(id))]:[])]};}
  const row=target.closest('.download-center-row,[data-steam-transfer],.download-banner');if(row){const more=row.querySelector('[data-steam-more]');if(more)return {delegate:()=>click(more)};
   const title=text(row.querySelector('.download-name strong,.steam-transfer-main strong,h2,h3')),g=gameFor(row),controls=row.querySelector('[data-transfer]');return {label:title||'Download',items:[item('copy-download','Copy download name',()=>copy(title)),...(controls?[item('download-controls','Open launcher download controls…',()=>click(controls))]:[]),...(g?[item('download-details','View game details…',()=>showDetails(g.id))]:[]),...(row.querySelector('[data-native-install]')?[item('installer-review','Review installer…',()=>click(row.querySelector('[data-native-install]')))]:[])]};}
  const news=target.closest('[data-news-id],[data-ws-article]');if(news){const postId=news.dataset.newsId||news.dataset.wsArticle,id=news.dataset.newsGameId||news.dataset.newsGame||news.dataset.wsArticleGame;return {label:'Game news',items:[item('news-read','Read article in Orbit',()=>OrbitNewsReader.open({id,postId})),item('copy-news-title','Copy headline',()=>copy(text(news.querySelector('strong')))),item('news-browser','Open original article',()=>window.orbit.openNewsExternal({id,postId})),item('news-game','View game details…',()=>showDetails(id),state.games.some(g=>g.id===id)),...(!document.documentElement.classList.contains('couch-mode')?[divider,item('mute-news','Mute news from this game',()=>{const p=OrbitDesktopMenus.custom;OrbitDesktopMenus.customize(p.newsMode==='followed'?{followedNews:p.followedNews.filter(game=>game!==id)}:{mutedNews:[...p.mutedNews,id]});})]:[])]};}
  const startup=target.closest('[data-startup-choice]');if(startup)return {label:text(startup.querySelector('strong')),items:[item('startup-preview','Preview animation',()=>window.orbitStartupSettings.preview(startup.dataset.startupChoice),!startup.disabled&&startup.dataset.startupChoice!=='custom'),item('copy-startup','Copy animation name',()=>copy(text(startup.querySelector('strong'))))]};
  const theme=target.closest('[data-theme]');if(theme){const value=allThemes().find(t=>t.id===theme.dataset.theme);return {label:value?.name||'Theme',items:[{...item('use-theme','Use theme',()=>click(theme),!theme.disabled),type:'radio',checked:theme.getAttribute('aria-pressed')==='true'},item('copy-theme','Copy theme name',()=>copy(value?.name)),item('export-theme','Export theme…',()=>window.orbit.exportTheme({schemaVersion:1,name:value.name,colors:value.colors,...(value.image?{image:value.image}:{})}),Boolean(value))]};}
  const settings=target.closest('.settings-dialog,.couch-settings-layout');if(settings&&target.closest('.setting-card,label,.profile-field,.couch-control-row'))return settingMenu(target);
  const wish=target.closest('.wishlist-entry,.wishlist-row,.wish-row');if(wish)return {label:'Wishlist',items:[item('wish-copy','Copy title',()=>copy(text(wish.querySelector('strong')))),item('wish-edit','Edit target price…',()=>click(wish.querySelector('[data-wish-edit]')),Boolean(wish.querySelector('[data-wish-edit]'))),item('wish-open','Open store page',()=>click(wish.querySelector('[data-wish-open]')),Boolean(wish.querySelector('[data-wish-open]'))),item('wish-remove','Remove from wishlist',()=>click(wish.querySelector('[data-wish-remove]')),Boolean(wish.querySelector('[data-wish-remove]')))]};
  const collectionShortcut=target.closest('[data-ws-collection],[data-pinned-collection]');if(collectionShortcut){const key=collectionShortcut.dataset.wsCollection||collectionShortcut.dataset.pinnedCollection;return {label:text(collectionShortcut),items:[item('collection-open','Show collection',()=>OrbitWorkspace?.enabled?OrbitWorkspace.selectCollection(key):click(collectionShortcut)),item('collection-pins','Pin collections…',()=>orbitDesktopLibrary.managePins()),item('collection-manage','Manage collections…',()=>OrbitCollectionUI.manage())]};}
  const collection=target.closest('.collection-row');if(collection){const name=text(collection.querySelector('strong')),filter=document.querySelector('#collection-filter');return {label:'Collection',items:[item('collection-copy','Copy collection name',()=>copy(name)),item('collection-show','Show games in collection',()=>{closeModal();filter.value=name;filter.dispatchEvent(new Event('change',{bubbles:true}));},Boolean(filter&&[...filter.options].some(o=>o.value===name)))]};}
  const game=gameFor(target);if(game)return gameMenu(game);const workspace=window.OrbitWorkspace?.enabled&&OrbitWorkspace.menu(target);if(workspace)return workspace;
  if(image)return {label:'Image',items:[item('copy-image','Copy image',()=>window.orbit.copyImage(point),Boolean(image.naturalWidth)&&!window.OrbitRustPreview),...(/^https?:\/\//i.test(image.src)?[item('copy-image-link','Copy image address',()=>copy(image.src))]:[])]};
  const cut=window.OrbitClipExport?.menu(target,point);if(cut)return cut;
  const dialog=target.closest('dialog[open]');if(dialog)return popupMenu(dialog);
  const page=pageMenu();if(page.library){const items=await window.orbit.contextMenuItems({section:state.section,list:state.list});return {label:page.label,items,dispatch:command=>runContextAction(null,command)};}
  if(saved.text)page.items.unshift(item('copy-selection','Copy selected text',()=>copy(saved.text)),divider);return page;
 }
 let pendingMenu;
 const topPopup=()=>[...document.querySelectorAll('dialog:modal')].at(-1);
 async function open(target,point){
  if(!target?.closest||!target.isConnected||target.closest('.orbit-context-menu'))return;
  const token=++job,saved=selection(target),owner=topPopup();
  pendingMenu?.abort();
  window.OrbitContextMenu.close();
  const pending=new AbortController();
  pendingMenu=pending;
  const options={capture:true,signal:pending.signal};
  const cancel=()=>pending.abort();
  document.addEventListener('pointerdown',cancel,options);
  document.addEventListener('scroll',cancel,options);
  document.addEventListener('close',cancel,options);
  document.addEventListener('keydown',event=>{
   if(!['Alt','Control','Meta','Shift'].includes(event.key))cancel();
  },options);
  window.addEventListener('blur',cancel,options);
  window.addEventListener('resize',cancel,options);
  window.addEventListener('orbit:couch',cancel,options);
  let menu;
  try{
   menu=await build(target,point,saved);
   if(pending.signal.aborted||token!==job||!menu||!target.isConnected||topPopup()!==owner)return;
  }catch(error){
   if(!pending.signal.aborted)throw error;
   return;
  }finally{
   pending.abort();
   if(pendingMenu===pending)pendingMenu=null;
  }
  if(menu.delegate){menu.delegate();return;}
  if(!menu.items?.length)return;if(saved.text&&!saved.input&&!menu.items.some(i=>i.id==='copy-selection'))menu.items.unshift(item('copy-selection','Copy selected text',()=>copy(saved.text)),divider);
  const actions=new Map();function index(items){for(const row of items){if(row.run){row.id=row.id||'action-'+(++sequence);actions.set(row.id,row.run);}if(row.submenu)index(row.submenu);}}index(menu.items);
  const command=await OrbitContextMenu.open(menu.items,{...point,anchor:target},menu.label);if(!command||token!==job)return;const run=actions.get(command.action);if(run)await run();else if(menu.dispatch)await menu.dispatch(command);
 }
 document.addEventListener('contextmenu',event=>{if(!(event.target instanceof Element))return;if(event.target.closest('.orbit-context-menu')){event.preventDefault();return;}event.preventDefault();event.stopImmediatePropagation();attempt(()=>open(event.target,{x:event.clientX,y:event.clientY}));},true);
 document.addEventListener('keydown',event=>{if(event.key!=='ContextMenu'&&!(event.key==='F10'&&event.shiftKey)||event.target.closest('.orbit-context-menu'))return;event.preventDefault();event.stopImmediatePropagation();const target=document.activeElement,r=target.getBoundingClientRect();attempt(()=>open(target,{x:Math.min(innerWidth-20,r.left+Math.min(r.width/2,40)),y:Math.min(innerHeight-20,r.top+Math.min(r.height,40)),keyboard:true}));},true);
 window.OrbitAppContext={build,open,friendMenu};
})();
