/* Desktop controls share Orbit's visual assets, with compact pointer/keyboard interaction. */
(()=>{
 const desktop=()=>!document.documentElement.classList.contains('couch-mode');
 const actionSelector='.subtle-button,.primary-button,.hero-secondary,.nav-item,[data-workspace],.settings-tabs button,.control-menu button,#modal .link-button,[data-install-store]';
 const exclude='.experiment-open,.info-button,.icon-button,.layout-choice,.setting-switch,[role=switch],[data-orbit-help],[data-window],.controller-focus,.console-button,[data-news-prev],[data-news-next]';
 const selects=new Map(),geometry=window.OrbitOverlayGeometry;
 let popup=null,popupAnchor=null,popupSource=null;
 function iconFor(button){const text=(button.getAttribute('aria-label')||button.textContent).toLowerCase(),id=button.id,route=button.dataset.workspace||button.dataset.section||button.dataset.view;
  if(button.dataset.orbitIcon)return button.dataset.orbitIcon;
  if(/^export/.test(text))return 'file';if(/^pause/.test(text))return 'pause';if(/^(close|back|cancel)/.test(text))return 'back';if(/^more(?:\s|$)/.test(text))return 'menu';if(/open.*(?:browser|steam)/.test(text))return 'external';if(/^refresh/.test(text))return 'refresh';if(/^review move/.test(text))return 'folder';
  if(id&&({'tab-general':'tune','tab-libraries':'library','tab-appearance':'appearance','tab-manage':'folder','tab-about':'home','tab-experiments':'experiment','tab-privacy':'guest','quick-launch':'play','add-game':'add'})[id])return ({'tab-general':'tune','tab-libraries':'library','tab-appearance':'appearance','tab-manage':'folder','tab-about':'home','tab-experiments':'experiment','tab-privacy':'guest','quick-launch':'play','add-game':'add'})[id];if(route)return ({library:'library',games:'library',tools:'tune',friends:'connection',store:'home',downloads:'downloads',installed:'play',favorites:'favorites',uninstalled:'downloads'})[route]||'library';
  return /librar/.test(text)?'library':/system requirements|fps|performance/.test(text)?'performance':/shortcut/.test(text)?'desktop':/executable|choose.*file/.test(text)?'file':/notes|alternate|tags/.test(text)?'file':/theme|appearance|color/.test(text)?'appearance':/search|find game/.test(text)?'search':/repair|detection/.test(text)?'repair':/hide|hidden|private/.test(text)?'hide':/news/.test(text)?'news':/help/.test(text)?'help':/measure/.test(text)?'measure':/play|resume|return to game|launch now/.test(text)?'play':/favorite/.test(text)?'favorites':/collection|storage|folder|files|drive/.test(text)?'folder':/activity|history|session/.test(text)?'activity':/setting|preference|option|filter|sort|control|custom/.test(text)?'tune':/add|create|new|connect|import/.test(text)?'add':/download|install|update|refresh|scan/.test(text)?'downloads':/save|apply|confirm|done/.test(text)?'check':/\b(back|cancel|previous|reset)\b/.test(text)?'back':/delete|remove|clear|uninstall/.test(text)?'remove':/sound|volume/.test(text)?'sound':/controller|gamepad/.test(text)?'gamepad':null;
 }
 function button(b){if(b.matches(exclude)||b.closest('#couch-home,.controller-game-page,.controller-game-context,.controller-select,.controller-keyboard,.controller-wheel'))return;if(b.matches('.nav-item'))for(const node of [...b.childNodes])if(node.nodeType===3&&node.textContent.trim()){const label=document.createElement('span');label.className='desktop-nav-label';label.textContent=node.textContent.trim();node.replaceWith(label);}b.classList.add('desktop-action');const brand=OrbitBrands.name(b.dataset.orbitBrand||b.dataset.installStore||b.dataset.source||'');if(brand){const old=b.querySelector('.logo-space,.platform-logo');old?.remove();let icon=b.querySelector('.desktop-action-icon');if(!icon){icon=document.createElement('span');icon.className='desktop-action-icon';icon.setAttribute('aria-hidden','true');b.prepend(icon);}if(icon.dataset.brand!==brand){icon.dataset.brand=brand;icon.innerHTML=OrbitBrands.icon(brand);}return;}if(b.querySelector('.desktop-action-icon,img,.platform-logo')||b.querySelector('svg')&&!b.matches('.control-menu-trigger'))return;const name=b.id==='library-more-button'?'menu':iconFor(b);if(!name)return;const icon=document.createElement('span');icon.className='desktop-action-icon';icon.setAttribute('aria-hidden','true');icon.innerHTML=OrbitControllerArt.icon(name);b.prepend(icon);}

 function paint(select){const trigger=selects.get(select);if(!trigger?.isConnected)return;const text=select.selectedOptions[0]?.textContent||'Choose';if(trigger.firstElementChild.textContent!==text)trigger.firstElementChild.textContent=text;if(trigger.disabled!==select.disabled)trigger.disabled=select.disabled;const label=(select.dataset.desktopLabel||'Choose')+': '+text;if(trigger.getAttribute('aria-label')!==label)trigger.setAttribute('aria-label',label);}
 function pruneSelects(){for(const [source,trigger]of selects)if(!source.isConnected||!trigger.isConnected){selects.delete(source);if(popupAnchor===trigger)closeSelect();}}
 function closeSelect(restore=false){
  const menu=popup,anchor=popupAnchor;
  if(!menu)return;
  popup=popupAnchor=popupSource=null;
  anchor.setAttribute('aria-expanded','false');
  anchor.removeAttribute('aria-controls');
  menu.remove();
  if(restore&&anchor.isConnected)anchor.focus({preventScroll:true});
 }
 function focusOption(menu,option){
  if(!option){menu.focus({preventScroll:true});return;}
  option.focus({preventScroll:true});
  const outer=menu.getBoundingClientRect(),item=option.getBoundingClientRect();
  if(item.top<outer.top+5)menu.scrollTop+=item.top-outer.top-5;
  else if(item.bottom>outer.bottom-5)menu.scrollTop+=item.bottom-outer.bottom+5;
 }
 function openSelect(select){
  closeSelect();
  const trigger=selects.get(select);
  if(!trigger?.isConnected||select.disabled)return;
  popupSource=select;popupAnchor=trigger;
  const menu=document.createElement('div');
  popup=menu;menu.className='desktop-select-menu';menu.tabIndex=-1;
  menu.setAttribute('popover','auto');menu.setAttribute('role','listbox');
  menu.setAttribute('aria-label',select.getAttribute('aria-label')||select.dataset.desktopLabel||'Choose an option');
  menu.id='desktop-select-options';
  trigger.setAttribute('aria-controls',menu.id);trigger.setAttribute('aria-expanded','true');
  [...select.options].forEach((option,index)=>{
   const button=document.createElement('button');
   button.type='button';button.tabIndex=-1;
   button.setAttribute('role','option');button.setAttribute('aria-selected',String(index===select.selectedIndex));
   button.disabled=option.disabled||!!option.closest('optgroup')?.disabled||option.hidden;
   button.hidden=option.hidden;button.textContent=option.textContent;
   if(option.title)button.title=option.title;
   button.onclick=()=>{
    closeSelect(true);
    select.selectedIndex=index;
    select.dispatchEvent(new Event('input',{bubbles:true}));
    select.dispatchEvent(new Event('change',{bubbles:true}));
    paint(select);
   };
   menu.append(button);
  });
  (select.closest('dialog[open]')||document.body).append(menu);
  menu.addEventListener('toggle',event=>{if(event.newState==='closed'&&popup===menu)closeSelect();});
  menu.showPopover();
  const rect=trigger.getBoundingClientRect(),view={width:innerWidth,height:innerHeight};
  const width=Math.min(view.width-2*geometry.margin,Math.max(180,Math.min(window.OrbitPopups?.width(288)||288,rect.width)));
  menu.style.width=width+'px';
  menu.style.maxHeight=Math.min(view.height-2*geometry.margin,window.OrbitPopups?.height(198)||198)+'px';
  const {left,top,height}=geometry.aboveOrBelow(view,{width:menu.offsetWidth,height:menu.offsetHeight},rect);
  Object.assign(menu.style,{left:left+'px',top:top+'px',maxHeight:height+'px'});
  focusOption(menu,menu.querySelector('[aria-selected=true]:not(:disabled)')||menu.querySelector('button:not(:disabled)'));
  let typed='',typedAt=0;
  menu.onkeydown=e=>{if(e.isComposing)return;const options=[...menu.querySelectorAll('button:not(:disabled)')],index=options.indexOf(document.activeElement);if(['ArrowDown','ArrowUp','Home','End'].includes(e.key)){e.preventDefault();e.stopPropagation();typed='';const next=e.key==='Home'?0:e.key==='End'?options.length-1:Math.max(0,Math.min(options.length-1,index+(e.key==='ArrowDown'?1:-1)));focusOption(menu,options[next]);}else if(e.key==='Escape'){e.preventDefault();e.stopPropagation();closeSelect(true);}else if(e.key==='Tab')closeSelect(true);else if(!e.ctrlKey&&!e.altKey&&!e.metaKey&&e.key.length===1&&e.key.trim()){
   const now=Date.now(),letter=e.key.toLocaleLowerCase();typed=now-typedAt>700?letter:typed+letter;typedAt=now;const query=[...typed].every(c=>c===letter)?letter:typed,next=[...options.slice(index+1),...options.slice(0,index+1)].find(n=>n.textContent.trim().toLocaleLowerCase().startsWith(query));if(next){e.preventDefault();e.stopPropagation();focusOption(menu,next);}
  }};
 }
 function select(element){if(element.hidden||element.multiple||element.size>1||element.dataset.consoleSelect||element.dataset.desktopSelect||element.closest('.theme-color-field'))return;const b=document.createElement('button');b.type='button';b.className='desktop-select-trigger';b.innerHTML='<span></span><svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 6 4 4 4-4"/></svg>';b.setAttribute('aria-haspopup','listbox');b.setAttribute('aria-expanded','false');element.dataset.desktopLabel=element.getAttribute('aria-label')||element.labels?.[0]?.childNodes[0]?.textContent.trim()||'Choose';element.dataset.desktopSelect='true';element.hidden=true;element.after(b);selects.set(element,b);paint(element);element.addEventListener('change',()=>paint(element));for(const label of element.labels||[])label.addEventListener('click',e=>{if(e.target===label){e.preventDefault();b.focus({preventScroll:true});}});b.onclick=()=>openSelect(element);b.onkeydown=e=>{if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();openSelect(element);}};}
 function title(){const heading=document.querySelector('.toolbar .heading');if(!heading)return;let glyph=heading.querySelector('.desktop-page-icon');if(!glyph){glyph=document.createElement('span');glyph.className='desktop-page-icon';glyph.setAttribute('aria-hidden','true');heading.prepend(glyph);}const kind=({downloads:'downloads',store:'home',friends:'connection',tools:'tune'})[window.orbitShell?.current()]||'library';if(glyph.dataset.kind!==kind){glyph.dataset.kind=kind;glyph.innerHTML=OrbitControllerArt.icon(kind);}}
 function summary(element){if(element.matches('.social-provider-tools>summary,.friend-matches-summary,.friends-connections>summary,.config-search-help>summary,.optimization-guidance>summary,.clip-settings>summary,.clip-audio-settings>summary,.clip-audio-picker>summary'))return;if(element.querySelector('.desktop-summary-symbol')||element.closest('.storage-location'))return;element.classList.add('desktop-summary');const glyph=document.createElement('span');glyph.className='desktop-summary-symbol';glyph.setAttribute('aria-hidden','true');glyph.innerHTML=OrbitControllerArt.icon(iconFor(element));element.prepend(glyph);}
 function visit(root,selector,fn){
  if(root.matches?.(selector))fn(root);
  root.querySelectorAll(selector).forEach(fn);
 }
 function enhance(root){
  if(!desktop())return;
  visit(root,actionSelector,button);
  visit(root,'details>summary',summary);
  visit(root,'.download-orbit-badge',badge=>{if(!badge.querySelector('svg'))badge.innerHTML=OrbitControllerArt.icon('downloads');});
  visit(root,'select',source=>{if(selects.has(source))paint(source);else select(source);});
  if(root.matches?.('.console-artwork')||root.querySelector('.console-artwork'))window.OrbitConsole?.observeArtwork(root.matches?.('.console-artwork')?root.parentElement:root);
 }
 const enhancedNodes=actionSelector+',select,.console-artwork,details>summary,.download-orbit-badge';
 const observer=new MutationObserver(records=>{
  if(records.some(r=>r.removedNodes.length))pruneSelects();
  if(!desktop())return;
  const roots=new Set(),changedSelects=new Set();
  for(const entry of records){
   const select=entry.target.closest?.('select');
   if(select&&(entry.attributeName!=='hidden'||entry.target!==select))changedSelects.add(select);
   if(entry.target.id==='page-title')title();
   for(const node of entry.addedNodes)if(node.nodeType===1&&(node.matches(enhancedNodes)||node.querySelector(enhancedNodes)))roots.add(node);
  }
  if(changedSelects.has(popupSource))closeSelect(true);
  for(const select of changedSelects)paint(select);
  for(const root of roots)if(root.isConnected&&![...roots].some(parent=>parent!==root&&parent.contains(root)))enhance(root);
 });
 observer.observe(document.body,{childList:true,subtree:true,attributes:true,attributeFilter:['disabled','hidden','selected']});
 document.addEventListener('reset',e=>{const form=e.target;queueMicrotask(()=>{if(form.isConnected)for(const source of form.querySelectorAll('select[data-desktop-select]'))paint(source);});},true);
 document.addEventListener('scroll',e=>{if(popup&&!popup.contains(e.target))closeSelect();},true);document.addEventListener('close',e=>{if(popup&&e.target.contains(popup))closeSelect();},true);window.addEventListener('resize',()=>closeSelect());window.addEventListener('blur',()=>closeSelect());window.addEventListener('orbit:couch',e=>{closeSelect();if(!e.detail){enhance(document.body);title();}});
 const renderBefore=render;render=function(...args){const result=renderBefore.apply(this,args);if(desktop()){title();for(const source of selects.keys())paint(source);}return result;};
 window.OrbitDesktop={enhance,closeSelect,openSelect};enhance(document.body);if(desktop())title();
})();
