/* One on-demand explanation; no observers, polling or background work. */
(function(root,factory){const api=factory();if(typeof module==='object'&&module.exports)module.exports=api;else{root.OrbitHelp=api;api.install(document,window);}})(globalThis,function(){
 const escape=value=>String(value).replace(/[&<>"']/g,char=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'})[char]);
 let dismiss=()=>{};
 function markup(label,text){return '<button type="button" class="info-button" data-orbit-help="'+escape(text)+'" aria-label="About '+escape(label)+'" aria-expanded="false"><svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10 9v5M10 5.8v.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button>';}
 function install(document,window){
  let panel,active,escapeDialog,openTimer,closeTimer,focusFrame,pinned=false,returningFocus=false;
  const cancelTimers=()=>{clearTimeout(openTimer);clearTimeout(closeTimer);window.cancelAnimationFrame(focusFrame);};
  function reset(){if(active){active.setAttribute('aria-expanded','false');active.removeAttribute('aria-describedby');active=null;}}
  function close(){cancelTimers();pinned=false;try{if(panel?.matches(':popover-open'))panel.hidePopover();}catch{}reset();}
  dismiss=close;
  function show(button,pin=false){
   cancelTimers();if(!button.isConnected||button.disabled)return;
   if(active===button&&panel?.matches(':popover-open')){pinned=pinned||pin;return;}close();
   if(!panel?.isConnected){panel=document.createElement('div');panel.id='orbit-help';panel.className='info-popover';panel.setAttribute('popover','auto');panel.setAttribute('role','tooltip');panel.addEventListener('toggle',event=>{if(event.target===panel&&event.newState==='closed'&&!panel.matches(':popover-open')){clearTimeout(closeTimer);pinned=false;reset();}});panel.addEventListener('pointerenter',cancelTimers);panel.addEventListener('pointerleave',scheduleClose);}
   const parent=button.closest('dialog[open]')||document.body;if(panel.parentNode!==parent)parent.append(panel);
   const geometry=window.OrbitOverlayGeometry,view={width:window.innerWidth,height:window.innerHeight};
   panel.textContent=button.dataset.orbitHelp;panel.style.width=Math.min(320,view.width-2*geometry.margin)+'px';
   panel.style.maxHeight=view.height-2*geometry.margin+'px';
   panel.showPopover();active=button;pinned=pin;button.setAttribute('aria-expanded','true');button.setAttribute('aria-describedby',panel.id);
   const target=button.getBoundingClientRect(),size={width:panel.offsetWidth,height:panel.offsetHeight};
   const {left,top,height}=geometry.aboveOrBelow(view,size,{left:target.left+(target.width-size.width)/2,top:target.top,bottom:target.bottom});
   Object.assign(panel.style,{left:left+'px',top:top+'px',maxHeight:height+'px'});
  }
  function scheduleClose(){clearTimeout(openTimer);clearTimeout(closeTimer);if(!pinned)closeTimer=setTimeout(close,180);}
  document.addEventListener('pointerover',event=>{if(event.pointerType==='touch')return;const button=event.target.closest?.('[data-orbit-help]');if(!button||button.contains(event.relatedTarget))return;cancelTimers();openTimer=setTimeout(()=>show(button),140);});
  document.addEventListener('pointerout',event=>{const button=event.target.closest?.('[data-orbit-help]');if(!button||button.contains(event.relatedTarget)||panel?.contains(event.relatedTarget))return;scheduleClose();});
  document.addEventListener('click',event=>{const button=event.target.closest?.('[data-orbit-help]');if(!button)return;event.preventDefault();event.stopPropagation();if(active===button&&pinned)close();else show(button,true);});
  document.addEventListener('focusin',event=>{const button=event.target.closest?.('[data-orbit-help]');if(button){if(!returningFocus){cancelTimers();focusFrame=window.requestAnimationFrame(()=>{if(document.activeElement===button)show(button);});}return;}if(!panel?.contains(event.target))close();});
  document.addEventListener('keydown',event=>{if(event.key!=='Escape')return;escapeDialog=null;if(panel?.matches(':popover-open')){const button=active;escapeDialog=panel.closest('dialog[open]');event.preventDefault();event.stopImmediatePropagation();close();returningFocus=true;button?.focus({preventScroll:true});returningFocus=false;}},true);
  document.addEventListener('cancel',event=>{if(event.target===escapeDialog){event.preventDefault();event.stopImmediatePropagation();escapeDialog=null;}},true);
  document.addEventListener('close',event=>{if(active&&event.target.contains(active))close();},true);document.addEventListener('scroll',event=>{if(active&&!panel?.contains(event.target))close();},true);window.addEventListener('resize',close);window.addEventListener('blur',close);
 }
 return {markup,install,close:()=>dismiss()};
});
