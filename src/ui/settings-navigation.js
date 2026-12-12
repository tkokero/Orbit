(()=>{
 let dispose=()=>{};
 const disposeSettings=()=>{const cleanup=dispose;dispose=()=>{};cleanup();};
 function focus(card,words=[],hint=null){
  if(!card?.isConnected)return;window.OrbitSettingsLayout?.reveal(card);const folded=card.querySelector(':scope > details.settings-fold');if(folded){folded.classList.add('settings-revealed');folded.open=true;}for(let p=card;p&&p.id!=='modal-body';p=p.parentElement)if(p.tagName==='DETAILS'){p.classList.add('settings-revealed');p.open=true;}
  const visible=el=>el&&!el.disabled&&!el.hidden&&el.getBoundingClientRect().width>2&&el.getBoundingClientRect().height>2&&!el.closest('[hidden]');
  const grouped=[...card.querySelectorAll('[data-action-menu-item]')].find(el=>words.length&&words.every(word=>(el.getAttribute('aria-label')||el.textContent).toLocaleLowerCase().includes(word)));if(grouped)window.OrbitActionDensity?.reveal(grouped);
  const controls=[...card.querySelectorAll('button:not(.info-button):not(.popup-move-handle),input:not([type=hidden]),select,textarea,summary')].filter(visible),specific=controls.find(el=>words.length&&words.every(word=>(el.getAttribute('aria-label')||el.closest('label')?.textContent||el.textContent).toLocaleLowerCase().includes(word)));
  const target=specific||(visible(hint)&&controls.includes(hint)?hint:null)||controls.find(el=>el.matches('[aria-pressed=true],[aria-selected=true],[role=switch]'))||controls[0]||card.querySelector('h3,h2,summary')||card;
  if(!target.matches('button,input,select,textarea,summary'))target.tabIndex=-1;target.focus({preventScroll:true});const mark=target.closest('.setting-row,.popup-sharing,.app-icon-match,label')||target;mark.scrollIntoView({block:'center',behavior:'instant'});card.closest('#modal-body')?.querySelectorAll('.settings-found').forEach(el=>el.classList.remove('settings-found'));mark.classList.add('settings-found');mark.addEventListener('animationend',()=>mark.classList.remove('settings-found'),{once:true});return target;
 }
 function mount(){
  disposeSettings();
  const root=document.querySelector('#modal-body'),general=root.querySelector('#panel-general');if(!general)return;root.classList.remove('settings-searching');
  const startupNote=general.querySelector('#startup-status'),startupCard=general.querySelector('[data-setting="launchAtLogin"]')?.closest('.setting-card');if(startupNote&&startupCard)startupCard.querySelector('div')?.append(startupNote);
  const groups=[['Startup & window',['launchAtLogin','startMinimized','closeToTray','intro-toggle','remember-toggle','reopen-setup']],['Playing games',['autoDiscover','minimizeOnPlay','confirmGameClose','confirmForceClose','downloadNotifications']],['Updates',['autoUpdates','restartForUpdates','check-updates']],['Connections & friends',['offlineMode','autoLoadFriends','refreshFriends']],['Controls & hardware',['lowMemoryRendering','scan-computer']]];
  const recovery=general.querySelector('#recovery-open-data')?.closest('.setting-card');
  const cards=[...general.children].filter(card=>card!==recovery);
  for(const [title,keys]of groups){const selected=cards.filter(card=>keys.some(key=>card.querySelector('[data-setting="'+key+'"],#'+key)));if(!selected.length)continue;const section=document.createElement('section');section.className='settings-group';const heading=document.createElement('h2');heading.textContent=title;section.append(heading);const grid=document.createElement('div');grid.className='settings-group-grid';section.append(grid);selected.forEach(card=>grid.append(card));general.append(section);}
  const remaining=cards.filter(card=>card.parentElement===general);if(remaining.length){const section=document.createElement('section');section.className='settings-group';const heading=document.createElement('h2');heading.textContent='Miscellaneous';section.append(heading,...remaining);general.append(section);}
  if(recovery)general.prepend(recovery);
  const bar=document.createElement('div');bar.className='settings-search';const input=document.createElement('input');input.type='search';input.placeholder='Search all settings…';input.setAttribute('aria-label','Search all settings');input.setAttribute('aria-controls','settings-search-results');bar.append(input);root.prepend(bar);
  const results=document.createElement('div');results.id='settings-search-results';results.className='settings-search-results';results.hidden=true;root.append(results);
  const count=document.createElement('p');count.className='small-note';count.setAttribute('role','status');
  const back=document.createElement('button');back.type='button';back.className='subtle-button settings-search-back';back.textContent='Back to results';back.hidden=true;bar.append(back);let rows=null,returnTo=null;
  const invalidate=()=>{rows=null;},observer=new MutationObserver(invalidate);for(const panel of root.querySelectorAll(':scope > [role=tabpanel]'))observer.observe(panel,{childList:true,subtree:true,characterData:true});
  function index(){if(rows)return rows;rows=[];for(const panel of root.querySelectorAll(':scope > [role=tabpanel]')){const category=document.getElementById(panel.getAttribute('aria-labelledby'))?.textContent.trim()||'Settings';for(const card of panel.querySelectorAll('.setting-card,.theme-editor')){if(card.querySelector('.setting-card'))continue;const heading=card.querySelector('h3,h2,summary');if(!heading)continue;const title=(heading.childNodes[0]?.textContent||heading.textContent).trim(),section=card.closest('[data-appearance-section]');rows.push({panel,card,title,context:category+(section?' · '+section.dataset.appearanceLabel:''),text:(card.textContent+' '+[...card.querySelectorAll('[aria-label]')].map(el=>el.getAttribute('aria-label')).join(' ')).toLocaleLowerCase()});}}return rows;}
  function search(){const query=input.value.trim().toLocaleLowerCase();root.classList.toggle('settings-searching',Boolean(query));results.hidden=!query;results.replaceChildren(count);if(!query)return;const words=query.split(/\s+/);let found=0;
   for(const row of index()){if(!words.every(word=>row.text.includes(word)))continue;const resultIndex=found++;const button=document.createElement('button');button.type='button';button.className='settings-search-result';const name=document.createElement('strong');name.textContent=row.title;const context=document.createElement('span');context.textContent=row.context;button.append(name,context);button.onclick=()=>{const origin={query:input.value,scroll:results.scrollTop,index:resultIndex};input.value='';search();document.getElementById(row.panel.getAttribute('aria-labelledby'))?.click();focus(row.card,words);returnTo=origin;back.hidden=false;};results.append(button);}
   count.textContent=found?found+' matching '+(found===1?'setting':'settings'):'No settings found. Try another search.';
  }
  back.onclick=()=>{if(!returnTo)return;const origin=returnTo;returnTo=null;back.hidden=true;input.value=origin.query;search();results.scrollTop=origin.scroll;const buttons=results.querySelectorAll('button');(buttons[Math.min(origin.index,buttons.length-1)]||input).focus({preventScroll:true});};
  input.oninput=()=>{returnTo=null;back.hidden=true;search();};input.onkeydown=event=>{if(event.key==='Escape'&&input.value){event.preventDefault();event.stopPropagation();input.value='';search();}else if(event.key==='ArrowDown'){event.preventDefault();results.querySelector('button')?.focus();}};
  results.onkeydown=event=>{const buttons=[...results.querySelectorAll('button')],i=buttons.indexOf(document.activeElement);if(event.key==='ArrowDown'||event.key==='ArrowUp'){event.preventDefault();const next=i+(event.key==='ArrowDown'?1:-1);if(next<0)input.focus();else buttons[Math.min(buttons.length-1,next)]?.focus();}else if(event.key==='Escape'){event.preventDefault();event.stopPropagation();input.value='';search();input.focus();}};
  let currentPanel=root.querySelector('.settings-tabs [aria-selected=true]')?.dataset.settingsTab;
  root.querySelector('.settings-tabs').addEventListener('click',event=>{if(input.value){input.value='';search();}returnTo=null;back.hidden=true;const key=event.target.closest('[data-settings-tab]')?.dataset.settingsTab;if(key&&key!==currentPanel){currentPanel=key;if(allowMotion())window.OrbitFX?.content?.(root.querySelector('#panel-'+key));}});
  const tabs=root.querySelector('.settings-tabs');
  const orient=()=>{
   const layout=getComputedStyle(tabs);
   const horizontal=layout.display==='grid'||layout.flexDirection==='row';
   const orientation=horizontal?'horizontal':'vertical';
   if(tabs.getAttribute('aria-orientation')!==orientation)tabs.setAttribute('aria-orientation',orientation);
  };
  const layoutObserver=new ResizeObserver(orient);
  tabs.setAttribute('aria-orientation','vertical');
  layoutObserver.observe(tabs);
  tabs.addEventListener('focusin',event=>{
   if(tabs.scrollWidth<=tabs.clientWidth)return;
   const bounds=tabs.getBoundingClientRect(),target=event.target.getBoundingClientRect();
   const before=target.left-bounds.left-2,after=target.right-bounds.left-tabs.clientWidth+2;
   if(before<0||after>0)tabs.scrollLeft+=before<0?before:after;
  });
  const dialog=root.closest('dialog'),closed=()=>{if(!dialog.open)disposeSettings();};
  dialog.addEventListener('close',closed);
  dispose=()=>{observer.disconnect();layoutObserver.disconnect();dialog.removeEventListener('close',closed);rows=null;returnTo=null;};
 }
 window.OrbitSettingsNav={mount,focus,dispose:disposeSettings};
})();
