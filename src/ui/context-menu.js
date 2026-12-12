/* Renderer menus use the same theme and controls as Orbit, without activating native windows. */
(()=>{
 let active=null;
 const geometry=window.OrbitOverlayGeometry;
 const viewport=()=>({width:innerWidth,height:innerHeight});
 function focusItem(menu,item){
  if(!item){menu.focus({preventScroll:true});return;}
  item.focus({preventScroll:true});
  const bounds=menu.getBoundingClientRect(),row=item.getBoundingClientRect(),inset=7;
  if(row.top<bounds.top+inset)menu.scrollTop+=row.top-bounds.top-inset;
  else if(row.bottom>bounds.bottom-inset)menu.scrollTop+=row.bottom-bounds.bottom+inset;
 }
 const symbol=item=>{const value=(item.id||item.label||'').toLowerCase();return /^session-/.test(value)?({'session-edit':'tune','session-merge':'merge','session-remove':'remove','session-select':'check','session-game':'library'}[value]||'activity'):/profile|friend|connect/.test(value)?'connection':/copy/.test(value)?'file':/pause/.test(value)?'pause':/^clip-play|preview/.test(value)?'play':/mute|sound/.test(value)?'sound':/undo|back/.test(value)?'back':/news|article|headline/.test(value)?'news':/folder|file$|files|collection/.test(value)?'folder':/artwork/.test(value)?'appearance':/repair|detection|health/.test(value)?'repair':/shortcut/.test(value)?'desktop':/playtime|timer/.test(value)?'activity':/hide|hidden/.test(value)?'hide':/return/.test(value)?'play':/close|uninstall|cleanup|delete|remove/.test(value)?'remove':/export/.test(value)?'file':'tune';};
 function open(items,point={},label='Library actions'){
  active?.();const previous=point.anchor?.closest('button,a,input,select,textarea,[tabindex]')||document.activeElement,menus=[];let typed="",typedAt=0;let resolve,finished=false;
  const owner=point.anchor?.closest('dialog[open]')||previous?.closest('dialog[open]')||[...document.querySelectorAll('dialog:modal')].at(-1)||document.body;
  const result=new Promise(r=>resolve=r);let hoverTimer=null;
  const cancelHover=()=>{clearTimeout(hoverTimer);hoverTimer=null;};
  function removeFrom(index){for(const row of menus.splice(index)){row.parent?.setAttribute('aria-expanded','false');row.menu.remove();}}
  function close(command=null,restore=true){
   if(finished)return;
   finished=true;cancelHover();removeFrom(0);
   document.removeEventListener('pointerdown',outside,true);
   document.removeEventListener('keydown',keyboard,true);
   document.removeEventListener('scroll',onScroll,true);
   window.removeEventListener('resize',cancel);
   window.removeEventListener('blur',cancel);
   window.removeEventListener('orbit:couch',cancel);
   owner.removeEventListener('close',ownerClosed);
   ownerObserver?.disconnect();
   if(active===cancel)active=null;
   if(restore&&previous?.isConnected)previous.focus({preventScroll:true});
   resolve(command);
  }
  const ownerClosed=()=>close(null,false),cancel=()=>close(),outside=e=>{if(!menus.some(row=>row.menu.contains(e.target)))close(null,false);};active=cancel;const ownerObserver=owner.matches('dialog')?new MutationObserver(()=>{if(!owner.open||previous&&!previous.isConnected)ownerClosed();}):null;
  function onScroll(event){
   const index=menus.findIndex(row=>row.menu===event.target);
   if(index<0)close(null,false);
   else removeFrom(index+1);
  }
  function draw(choices,x,y,depth=0,parent=null){
   removeFrom(depth);const menu=document.createElement('div');menu.className='orbit-context-menu';menu.setAttribute('popover','manual');menu.setAttribute('role','menu');menu.tabIndex=-1;menu.setAttribute('aria-label',depth?parent.querySelector('.orbit-context-label').textContent:label);
   if(!depth){const heading=document.createElement('div');heading.className='orbit-context-heading';heading.setAttribute('aria-hidden','true');heading.textContent=label;menu.append(heading);}
   choices.forEach(item=>{
    if(item.type==='separator'){const line=document.createElement('hr');line.setAttribute('role','separator');menu.append(line);return;}
    const b=document.createElement('button');b.type='button';b.tabIndex=-1;b.className='orbit-context-item'+(item.danger?' is-danger':'');b.disabled=item.enabled===false;
    b.setAttribute('role',item.type==='checkbox'?'menuitemcheckbox':item.type==='radio'?'menuitemradio':'menuitem');if(['checkbox','radio'].includes(item.type))b.setAttribute('aria-checked',String(Boolean(item.checked)));
    const glyph=document.createElement('span');glyph.className='orbit-context-symbol';glyph.setAttribute('aria-hidden','true');glyph.innerHTML=window.OrbitControllerArt?.icon(item.checked?'check':symbol(item))||'';
    const text=document.createElement('span');text.className='orbit-context-label';text.textContent=item.label;b.append(glyph,text);
    if(item.submenu){b.setAttribute('aria-haspopup','menu');b.setAttribute('aria-expanded','false');const arrow=document.createElement('span');arrow.className='orbit-context-arrow';arrow.textContent='›';arrow.setAttribute('aria-hidden','true');b.append(arrow);}
    function submenu(focus){cancelHover();if(finished||!b.isConnected||b.disabled)return;let sub=menus[depth+1]?.parent===b?menus[depth+1].menu:null;if(!sub){sub=draw(item.submenu,0,0,depth+1,b);b.setAttribute('aria-expanded','true');}if(focus)focusItem(sub,sub.querySelector('button:not(:disabled)'));}
    b.onclick=()=>{cancelHover();if(point.anchor?.isConnected===false){ownerClosed();return;}if(!item.submenu){close(item.command||{action:item.id});return;}submenu(true);};
    b.onpointerenter=e=>{if(e.pointerType==='touch'||b.disabled)return;cancelHover();if(item.submenu)hoverTimer=setTimeout(()=>submenu(false),150);else removeFrom(depth+1);};
    b.onpointerleave=cancelHover;
    b.onfocus=()=>{cancelHover();if(menus[depth+1]?.parent!==b)removeFrom(depth+1);};
    menu.append(b);
   });
   owner.append(menu);menus.push({menu,parent});menu.showPopover();
   const size={width:menu.offsetWidth,height:menu.offsetHeight};
   const {left,top}=parent?geometry.beside(viewport(),size,parent.getBoundingClientRect()):geometry.point(viewport(),size,x,y);
   menu.style.left=left+'px';menu.style.top=top+'px';return menu;
  }
  function keyboard(e){
   if(e.defaultPrevented||e.isComposing)return;
   const focused=document.activeElement;
   const row=e.key==='Escape'?menus.at(-1):menus.find(r=>r.menu.contains(focused))||menus.at(-1);
   if(!row)return;
   const buttons=[...row.menu.querySelectorAll('button:not(:disabled)')],index=buttons.indexOf(focused);
   function consume(){e.preventDefault();e.stopPropagation();}
   if(['ArrowDown','ArrowUp','Home','End'].includes(e.key)){
    consume();typed='';
    if(!buttons.length)return;
    const next=e.key==='Home'?0:e.key==='End'?buttons.length-1
      :(index+(e.key==='ArrowDown'?1:index<0?0:-1)+buttons.length)%buttons.length;
    focusItem(row.menu,buttons[next]);
   }else if(e.key==='ArrowRight'&&focused?.hasAttribute('aria-haspopup')){
    consume();typed='';focused.click();
   }else if(row.parent&&(e.key==='ArrowLeft'||e.key==='Escape')){
    consume();typed='';cancelHover();
    const depth=menus.indexOf(row);
    removeFrom(depth);focusItem(menus[depth-1].menu,row.parent);
   }else if(e.key==='Tab'){
    e.stopPropagation();close();
   }else if(e.key==='Escape'){
    consume();close();
   }else if(!e.ctrlKey&&!e.altKey&&!e.metaKey&&e.key.length===1&&e.key.trim()){
    const now=Date.now(),letter=e.key.toLocaleLowerCase();
    typed=now-typedAt>700?letter:typed+letter;typedAt=now;
    const query=[...typed].every(c=>c===letter)?letter:typed;
    const next=[...buttons.slice(index+1),...buttons.slice(0,index+1)].find(b=>b.querySelector('.orbit-context-label').textContent.trim().toLocaleLowerCase().startsWith(query));
    if(next){consume();focusItem(row.menu,next);}
   }
  }
  const menu=draw(items,Number.isFinite(point.x)?point.x:12,Number.isFinite(point.y)?point.y:12);
  focusItem(menu,menu.querySelector('button:not(:disabled)'));
  owner.addEventListener('close',ownerClosed,{once:true});
  if(ownerObserver)ownerObserver.observe(owner,{childList:true,subtree:true,attributes:true,attributeFilter:['open']});
  document.addEventListener('pointerdown',outside,true);
  document.addEventListener('keydown',keyboard,true);
  document.addEventListener('scroll',onScroll,true);
  window.addEventListener('resize',cancel);
  window.addEventListener('blur',cancel);
  window.addEventListener('orbit:couch',cancel);
  return result;
 }
 window.OrbitContextMenu={open,close:()=>active?.()};
})();
