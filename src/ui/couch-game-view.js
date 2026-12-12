/* Controller game pages and context actions reuse the normal launch/preferences APIs. */
(()=>{
 let page,context,token=0,activeId;
 const fact=(label,value)=>`<div><dt>${esc(label)}</dt><dd>${esc(value)}</dd></div>`;
 const duration=seconds=>seconds<=0?'0 min':seconds<60?'<1 min':seconds<3600?Math.round(seconds/60)+' min':(seconds/3600).toFixed(1)+' h';
 function sessionsMarkup(data){return data.sessions?.length?`<ol class="controller-session-list">${data.sessions.slice(0,12).map(s=>`<li><span><strong>${esc(new Date(s.startedAt).toLocaleDateString(undefined,{month:'short',day:'numeric'}))}</strong><small>${esc(new Date(s.startedAt).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'}))}${s.running?' · Playing now':''}</small></span><b>${esc(duration(s.seconds))}</b></li>`).join('')}</ol>`:'<p>No local sessions recorded.</p>';}
 function overview(game,guest){const a=game.achievements,m=game.metadata,copies=game.versions||[];
  return `<div class="controller-info-grid"><article class="controller-info-card controller-about"><h2>${game.description?'About '+esc(game.title):'Game details'}</h2>${game.description?`<p>${esc(game.description)}</p>`:''}${m?.genres?.length?`<div class="controller-game-tags">${m.genres.map(tag=>`<span>${esc(tag)}</span>`).join('')}</div>`:''}${m?.controller||m?.multiplayer?`<div class="controller-game-tags">${m.controller?'<span>Controller support</span>':''}${m.multiplayer?'<span>Multiplayer</span>':''}</div>`:''}<dl class="controller-facts">${fact('Platform',(game.sources||[]).join(' · ')||'Local library')}${fact('Status',status(game))}${fact('Installed size',game.sizeBytes?bytes(game.sizeBytes):'Unavailable')}${fact('Copies',String(copies.length))}${!guest&&game.ownership?.label?fact('Library record',game.ownership.label):''}</dl></article>
  <article class="controller-info-card"><h2>Launch setup</h2><div data-page-launch role="status"><p>Loading launch settings…</p></div>${!guest?'<button class="subtle-button" data-page-launch-settings>Launch settings</button>':''}</article>
  ${!guest?`<article class="controller-info-card"><h2>Achievements</h2>${a?.total?`<div class="controller-achievement-total"><strong>${a.unlocked}<small> / ${a.total}</small></strong><span>${Math.round(a.unlocked/a.total*100)}%</span></div><progress max="${a.total}" value="${a.unlocked}" aria-label="Achievements unlocked"></progress>${a.items?.length?`<details><summary>View ${a.items.length} cached achievements</summary><div class="controller-achievement-list">${a.items.map(x=>`<div><strong>${x.unlocked?'✦':'◇'} ${esc(x.name)}</strong>${x.description?`<p>${esc(x.description)}</p>`:''}<small>${x.unlocked?'Unlocked':'Locked'}${x.rarity!=null?' · '+Number(x.rarity).toFixed(1)+'% of players':''}</small></div>`).join('')}</div></details>`:''}${a.partial?'<p>Some achievement details are not cached.</p>':''}`:'<p>Achievement data is unavailable for this game.</p>'}</article><article class="controller-info-card"><h2>Recent sessions</h2><div data-page-recent role="status"><p>Loading local history…</p></div><button class="subtle-button" data-page-activity>View activity</button></article>`:''}
  <article class="controller-info-card controller-installations"><h2>Installations & copies</h2><div class="controller-copy-list">${copies.map(copy=>`<div><div class="controller-copy-heading"><strong>${esc(copy.source)}</strong><span>${esc(status(copy))}</span></div>${copy.launchRoute?.label?`<p>${esc(copy.launchRoute.label)}</p>`:''}${copy.location&&!guest?`<details><summary>Installation folder</summary><p class="controller-file-path">${esc(copy.location)}</p></details>`:''}${copy.catalogNote&&!guest?`<details><summary>Source information</summary><p>${esc(copy.catalogNote)}</p></details>`:''}</div>`).join('')||'<p>No installation records are available.</p>'}</div>${!guest?'<button class="subtle-button" data-page-manage>Manage game</button>':''}</article>
  ${!guest&&(game.notes||game.tags?.length||game.collections?.length)?`<article class="controller-info-card"><h2>Notes</h2>${game.notes?`<p class="controller-personal-notes">${esc(game.notes)}</p>`:''}<div class="controller-game-tags">${[...game.tags||[],...game.collections||[]].map(tag=>`<span>${esc(tag)}</span>`).join('')}</div></article>`:''}</div>`;
 }
 async function fillSupportingInfo(view,game,guest){
  const jobs=[window.orbit.launchProfile(game.id),window.orbit.launchChoices(game.id)];if(!guest)jobs.push(window.orbit.history(game.id));const results=await Promise.allSettled(jobs);if(!view.isConnected)return;
  const profile=results[0].status==='fulfilled'?results[0].value:null,modes=results[1].status==='fulfilled'?results[1].value:null,output=view.querySelector('[data-page-launch]');
  const selected=modes?.choices?.find(mode=>mode.id===profile?.launchChoice)?.label||(profile?.launchChoice==='steam'?'Default launch':'Ask when multiple modes are available');
  output.innerHTML=`<dl class="controller-facts">${fact('Launch mode',selected)}${!guest&&profile?fact('Orbit view',({inherit:'Keep current view',couch:'Controller view',desktop:'Desktop view'})[profile.controller]||'Keep current view'):''}${!guest&&profile?.args?.length?fact('Launch options',OrbitLaunchArgs.format(profile.args)):''}</dl>${modes?.choices?.length?`<div class="controller-game-tags">${modes.choices.map(mode=>`<span>${esc(mode.label)}</span>`).join('')}</div>`:''}${!profile?'<p>Launch settings are unavailable.</p>':''}`;
  if(!guest){const result=results[2],data=result.status==='fulfilled'?result.value:null,html=data?sessionsMarkup(data):'<p>Local history is unavailable.</p>';view.querySelector('[data-page-recent]').innerHTML=data?.sessions?.length?html:OrbitConsole.empty('No sessions recorded','Play with Orbit open to record sessions.','activity');view.querySelector('[data-game-activity]').innerHTML=`<div class="console-activity-layout"><aside>${OrbitConsole.artwork(game,'console-activity-art')}<h2>${esc(game.title)}</h2><small>LOCAL SESSION HISTORY</small></aside><div><div class="console-stat-orbits">${[['activity','Past 7 days',data?duration(data.weekSeconds||0):'Unavailable'],['relay','Recorded time',data?duration(data.totalSeconds||0):'Unavailable'],['gamepad','Sessions',data?String(data.sessions?.length||0):'—']].map(([icon,label,value])=>`<div><span>${OrbitControllerArt.icon(icon)}</span><strong>${esc(value)}</strong><small>${label}</small></div>`).join('')}</div>${data?.sessions?.length?'<section class="console-timeline"><h2>Recent sessions</h2>'+html+'</section>':OrbitConsole.empty(data?'No sessions recorded':'Session history unavailable',data?'Play with Orbit open to record sessions.':'Try opening this page again.','home',data?'<button class="primary-button" data-activity-launch>Play</button>':'')}</div></div>`;view.querySelector('[data-activity-launch]')?.addEventListener('click',()=>view.querySelector('[data-page-play]').click());OrbitConsole.enhance(view);}
 }
 function close(dialog,done){if(!dialog?.open)return;dialog.close();done?.();}
 function restore(){window.OrbitCouch?.focusGame(activeId);}
 function item(id){return state.games.find(g=>g.id===id&&!g.hidden);}
 function gameTabs(view){
  const tablist=view.querySelector('.controller-game-tabs');
  const tabs=[...tablist.querySelectorAll('[data-game-tab]')];
  const panels=tabs.map(tab=>{
   const name=tab.dataset.gameTab,panel=view.querySelector('[data-game-panel="'+name+'"]');
   tab.id='controller-game-tab-'+name;
   panel.id='controller-game-panel-'+name;
   tab.setAttribute('aria-controls',panel.id);
   panel.setAttribute('role','tabpanel');
   panel.setAttribute('aria-labelledby',tab.id);
   return panel;
  });
  function select(target){
   tabs.forEach((tab,index)=>{
    const active=tab===target;
    tab.setAttribute('aria-selected',String(active));
    tab.tabIndex=active?0:-1;
    panels[index].hidden=!active;
   });
  }
  select(tabs[0]);
  tablist.addEventListener('click',event=>{
   const tab=event.target.closest('[data-game-tab]');
   if(tab)select(tab);
  });
  tablist.addEventListener('keydown',event=>{
   const tab=event.target.closest('[data-game-tab]');
   const offset=event.key==='ArrowLeft'?-1:event.key==='ArrowRight'?1:0;
   if(!tab||(!offset&&event.key!=='Home'&&event.key!=='End'))return;
   event.preventDefault();
   const index=event.key==='Home'?0:event.key==='End'?tabs.length-1:(tabs.indexOf(tab)+offset+tabs.length)%tabs.length;
   select(tabs[index]);
   OrbitControllerFocus.focus(tabs[index]);
  });
 }
 async function show(id,{guest=false}={}){
  const entry=item(id);if(!entry)return;
  activeId=id;
  const revision=++token;
  if(page?.open)page.close();
  const view=page=document.createElement('dialog');
  view.className='controller-game-page';
  view.setAttribute('aria-label',entry.title);
  view.innerHTML='<section class="controller-page-loading"><button class="subtle-button" data-page-back>Back to Library</button><p role="status">Opening game…</p></section>';
  view.querySelector('[data-page-back]').onclick=()=>close(view,restore);
  document.body.append(view);
  view.addEventListener('cancel',event=>{event.preventDefault();close(view,restore);});
  view.addEventListener('close',()=>{if(page===view)token++;view.remove();});
  view.showModal();
  OrbitControllerFocus.focus(view.querySelector('[data-page-back]'));
  requestAnimationFrame(()=>{if(view.open)view.classList.add('controller-page-visible');});
  try{const game=await window.orbit.details(id);if(revision!==token||!view.open)return;view.innerHTML=`<section class="controller-game-hero"><img data-controller-hero alt=""><div><button class="subtle-button" data-page-back>← Library</button><span class="eyebrow">${esc((game.sources||[]).join(' · '))}</span><h1>${esc(game.title)}</h1></div></section><section class="controller-game-bar"><button class="primary-button" data-page-play>${game.installed?'Play':'Install'}</button><button class="subtle-button" data-page-options>Options</button>${!guest?`<div><small>Last played</small><strong>${esc(date(game.lastPlayed))}</strong></div><div><small>Playtime</small><strong>${game.playtimeKnown?esc(hours(game.playtime)):'Unavailable'}</strong></div>`:''}</section><nav class="controller-game-tabs" role="tablist" aria-label="Game information"><button role="tab" aria-selected="true" data-game-tab="about">Game info</button>${!guest?'<button role="tab" aria-selected="false" data-game-tab="activity">Activity</button>':''}<button role="tab" aria-selected="false" data-game-tab="controls">Controls</button></nav><section class="controller-game-content" data-controller-scroll><div data-game-panel="about">${overview(game,guest)}</div>${!guest?'<div data-game-panel="activity" hidden><h2>Activity</h2><div data-game-activity role="status">Loading local session history…</div></div>':''}<div data-game-panel="controls" hidden><div class="console-controls-layout">${OrbitConsole.illustration('gamepad')}<section><h2>Controller navigation</h2><div class="console-binding-grid"><div><kbd>✥</kbd><span>Move selection</span><small>Left stick / D-pad</small></div><div><kbd data-controller-confirm>${esc(window.OrbitController?.labels?.confirmLabel||'A')}</kbd><span>Select</span></div><div><kbd data-controller-back>${esc(window.OrbitController?.labels?.backLabel||'B')}</kbd><span>Go back</span></div><div><kbd>RS</kbd><span>Scroll the page</span></div><div><kbd>Menu</kbd><span>Open the sidebar</span><small>Hold for game actions</small></div><div><kbd>L / R</kbd><span>Switch tabs</span></div></div><p class="console-controls-note">Game controls are set by the game or its platform.</p><button data-page-controller-settings>Controller settings</button></section></div></div></section>`;
   const hero=view.querySelector('[data-controller-hero]');
   function artwork(src){
    if(src)hero.src=src;else hero.removeAttribute('src');
    hero.hidden=!src;
   }
   hero.addEventListener('error',()=>{hero.hidden=true;});
   artwork(game.hero||game.cover);
   if(!game.hero)window.orbit.hero(id).then(src=>{if(revision===token&&view.open&&src)artwork(src);}).catch(()=>{});
   view.querySelector('[data-page-controller-settings]').onclick=()=>close(view,()=>OrbitCouch.act('settings'));OrbitConsole.enhance(view);view.querySelector('[data-page-back]').onclick=()=>close(view,restore);view.querySelector('[data-page-play]').onclick=()=>close(view,()=>attempt(()=>play(id)));view.querySelector('[data-page-options]').onclick=()=>menu(id,{guest});gameTabs(view);
   view.querySelector('[data-page-launch-settings]')?.addEventListener('click',()=>attempt(()=>window.orbitFeatures.editProfile(game)));view.querySelector('[data-page-manage]')?.addEventListener('click',()=>showDetails(id));view.querySelector('[data-page-activity]')?.addEventListener('click',()=>{const tab=view.querySelector('[data-game-tab=activity]');tab.click();OrbitControllerFocus.focus(tab);});fillSupportingInfo(view,game,guest).catch(()=>{});OrbitControllerFocus.focus(view.querySelector('[data-page-play]'));
  }catch(error){if(view?.open){view.innerHTML='<p role="alert"></p><button>Back to library</button>';view.querySelector('p').textContent=error.message;view.querySelector('button').onclick=()=>close(view,restore);OrbitControllerFocus.focus(view.querySelector('button'));}}
 }
 function menu(id,{guest=false}={}){const game=item(id);if(!game)return;activeId=id;if(context?.open)return;context=document.createElement('dialog');const menuView=context;menuView.className='controller-game-context';menuView.innerHTML=`${OrbitConsole.artwork(game,'controller-context-art')}<h2>${esc(game.title)}</h2><nav aria-label="Game actions"><button class="primary-button" data-context="play">${game.installed?'Play':'Install'}</button>${!guest?`<button data-context="favorite">${game.favorite?'Remove from':'Add to'} Favorites</button><button data-context="add">Add to… <span>›</span></button><button data-context="manage">Manage… <span>›</span></button><button data-context="properties">Properties…</button>`:''}<button data-context="cancel">Cancel</button></nav>`;document.body.append(context);menuView.addEventListener('cancel',event=>{event.preventDefault();close(menuView,()=>{if(page?.open)OrbitControllerFocus.focus(page.querySelector('[data-page-options]'));else restore();});});menuView.addEventListener('close',()=>menuView.remove());menuView.showModal();window.OrbitControllerSound?.play('menu');OrbitConsole.enhance(menuView);requestAnimationFrame(()=>menuView.classList.add('controller-page-visible'));OrbitControllerFocus.focus(menuView.querySelector('button'));menuView.onclick=event=>{const button=event.target.closest('[data-context]');if(!button)return;const command=button.dataset.context;close(menuView,()=>{if(command==='cancel'){if(page?.open)OrbitControllerFocus.focus(page.querySelector('[data-page-options]'));else restore();return;}if(command==='favorite')return attempt(async()=>{absorb(await window.orbit.preference(id,{favorite:!game.favorite}));menu(id,{guest});});if(command==='play'){if(page?.open)page.close();return attempt(()=>play(id));}if(command==='add')return window.OrbitCouch?.gameOptions(id);if(command==='properties')return attempt(()=>window.orbitFeatures.editProfile(game));if(command==='manage')return showDetails(id);});};
 }
 window.OrbitCouchGame={show,menu,get activeId(){return page?.open?activeId:null;}};
})();
