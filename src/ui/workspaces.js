/* Distinct workspaces; installation progress has one home in Downloads. */
(()=>{
 let view='library',generation=0;
 const main=document.querySelector('main'),page=document.createElement('section');page.id='workspace-page';page.className='content workspace-page';page.hidden=true;main.append(page);
 const store=document.createElement('section');store.id='store-workspace';store.hidden=true;store.innerHTML='<div class="radar-layout"><section class="radar-following"><div class="radar-section-heading"><h2>Your wishlist</h2></div><div id="radar-saved"></div></section><section id="radar-deals" aria-label="Steam deals"></section></div>';page.append(store);const calendar=document.createElement('section');calendar.id='release-calendar';calendar.className='release-calendar';calendar.setAttribute('aria-label','Upcoming games calendar');store.prepend(calendar);store.querySelector('#radar-deals').append($('#steam-deals'));$('#steam-deals').hidden=false;$('.library-utilities').hidden=true;
 document.querySelector('.window-buttons').insertAdjacentHTML('beforebegin','<nav id="workspace-tabs" aria-label="Workspaces">'+[['library','Library'],['tools','Tools'],['store','Radar'],['downloads','Downloads'],['friends','Friends']].map(([id,label])=>`<button data-workspace="${id}" id="workspace-${id}" aria-pressed="${id==='library'}">${label}</button>`).join('')+'</nav>');
 const nav=$('#workspace-tabs');
 const workspaceButtons=()=>[...nav.querySelectorAll('[data-workspace]')];
 const available=()=>workspaceButtons().filter(button=>!button.hidden&&!button.disabled&&button.checkVisibility());
 function setTabStop(preferred){
  const buttons=available();
  const target=preferred||buttons.find(button=>button.getAttribute('aria-pressed')==='true')||buttons[0];
  for(const button of workspaceButtons())button.tabIndex=button===target?0:-1;
 }
 function releaseDownloads(){const root=page.querySelector('#downloads-workspace');if(root){window.orbitCare?.leaveDownloads();OrbitIcons.release(root);root.hidden=true;}}
 function mark(){
  const current=view==='library'?(state.section==='tools'?'tools':state.section==='friends'?'friends':'library'):view;
  for(const button of workspaceButtons()){
   const pressed=String(button.dataset.workspace===current);
   if(button.getAttribute('aria-pressed')!==pressed)button.setAttribute('aria-pressed',pressed);
  }
  setTabStop();
 }
 function renderExternal(){if(view!=='store'){window.orbitCalendar?.hide();OrbitIcons.release(store);}mark();if(view==='library'){page.hidden=true;$('#refresh').hidden=false;$('#section-count').hidden=false;return false;}friendsUI.leave();releaseLibraryImages();$('#library-panel').hidden=true;$('#friends-panel').hidden=true;page.hidden=false;$('#add-game').hidden=true;$('#refresh').hidden=true;$('#section-count').hidden=true;$('#source-navigation').hidden=true;$('.sidebar-heading').hidden=true;$('#navigation').querySelectorAll('[data-view]').forEach(b=>b.hidden=true);$('#page-title').textContent=view==='store'?'Radar':'Downloads';window.OrbitFX?.content?.($('#page-title'));return true;}
 async function activate(next){window.orbitSimple?.closeMenus();if(next!=='store'){window.orbitCalendar?.hide();OrbitIcons.release(store);}else OrbitIcons.observe(store);const revision=++generation;closeModal();if(next==='friends'||next==='tools'||next==='library'){view='library';state.section=next==='library'?'games':next;state.view='all';state.source='';releaseDownloads();store.hidden=true;render();}else{view=next;state.section='games';mark();renderExternal();if(next==='store'){window.orbitCalendar?.show(calendar);releaseDownloads();store.hidden=false;$('#steam-deals').hidden=false;$('#steam-deals').open=true;window.orbitPlus.wishes($('#radar-saved')).catch(()=>{});}else{store.hidden=true;let downloads=$('#downloads-workspace');if(!downloads){downloads=document.createElement('div');downloads.id='downloads-workspace';page.append(downloads);}downloads.hidden=false;await window.orbitCare.downloads(downloads);if(revision!==generation)return;}}}
 nav.onclick=e=>{const b=e.target.closest('[data-workspace]');if(!b)return;if(b.getAttribute('aria-pressed')==='true'){window.orbitSimple?.closeMenus();return;}attempt(()=>activate(b.dataset.workspace));};
 nav.addEventListener('keydown',event=>{
  if(event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey||!event.target.matches('[data-workspace]'))return;
  if(!['ArrowLeft','ArrowRight','Home','End'].includes(event.key))return;
  const buttons=available(),index=buttons.indexOf(event.target);
  if(index<0)return;
  const last=buttons.length-1;
  const next=event.key==='Home'?0:event.key==='End'?last:(index+(event.key==='ArrowRight'?1:last))%buttons.length;
  event.preventDefault();event.stopPropagation();setTabStop(buttons[next]);
  buttons[next].focus({preventScroll:true});
  const track=nav.getBoundingClientRect(),item=buttons[next].getBoundingClientRect();
  if(item.left<track.left+5)nav.scrollLeft+=item.left-track.left-5;
  else if(item.right>track.right-5)nav.scrollLeft+=item.right-track.right+5;
 });
 nav.addEventListener('focusout',event=>{if(!event.relatedTarget?.matches('[data-workspace]'))setTabStop();});
 document.querySelector('.sidebar').addEventListener('click',e=>{if(e.target.closest('#navigation [data-section],#navigation [data-view],#source-navigation [data-source]')){generation++;view='library';window.orbitCalendar?.hide();releaseDownloads();OrbitIcons.release(store);page.hidden=true;}},true);
 for(const id of ['downloads-open','wishlist-open'])document.getElementById(id)?.remove();
 const activateBefore=activate;
 activate=async next=>{if(next===window.orbitShell?.current())return;if(!['library','tools'].includes(next))window.orbitDesktopLibrary?.deactivate();return activateBefore(next);};
 window.orbitShell={activate,renderExternal,get revision(){return generation;},current:()=>view==='library'?(state.section==='games'?'library':state.section):view};mark();
})();
