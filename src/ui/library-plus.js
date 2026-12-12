/* Wishlist and reports are idle until opened. */
(()=>{
 let region='US',lastPage=0,returnHost=null;const regions={US:'United States · USD',GB:'United Kingdom · GBP',CA:'Canada · CAD',AU:'Australia · AUD',DE:'Germany · EUR',JP:'Japan · JPY'};
 const money=(amount,currency)=>new Intl.NumberFormat(undefined,{style:'currency',currency}).format(amount/100);
 async function loadWishlist(root,view,load,onPaint){
  const country=view.region;
  const request=++view.request;
  const isCurrent=()=>root.isConnected&&view.request===request&&view.region===country;
  let data;
  try{data=await load(country);}catch(e){if(isCurrent())throw e;return;}
  if(!isCurrent())return;
  paint(root,view,data);
  onPaint?.(data);
 }
 async function wishes(host){
  let root;
  if(host instanceof HTMLElement){host.innerHTML='<div id="wishlist-panel" role="status">Reading wishlist…</div>';root=host.firstElementChild;}
  else{modal('Wishlist','<div id="wishlist-panel" role="status">Reading wishlist…</div>');root=$('#wishlist-panel');}
  const view={region,page:lastPage,request:0};
  try{await loadWishlist(root,view,country=>window.orbit.wishlist(country));}catch(e){if(root.isConnected)root.textContent=e.message;}
 }
 function paint(root,view,data){const count=data.entries.length;const page=view.page=Math.max(0,Math.min(view.page,Math.ceil(count/10)-1));if(view.region===region)lastPage=page;const rows=data.entries.slice(page*10,page*10+10);root.innerHTML=`<div class="settings-actions"><label>Store region <select id="wishlist-region">${Object.entries(regions).map(([id,label])=>`<option value="${id}" ${view.region===id?'selected':''}>${label}</option>`).join('')}</select></label><button class="primary-button" id="wishlist-check" ${rows.some(r=>r.appId)?'':'disabled'}>Check prices on this page</button><button class="subtle-button" id="wishlist-add">Add game</button></div><button type="button" class="info-button context-help" data-orbit-help="Prices are checked on request and may be cached for 30 minutes. Other stores are link-only. Targets keep their selected currency when you change regions. Confirm the final price on the store page." aria-label="About Library extras" aria-expanded="false"><svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10 9v5M10 5.8v.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button><p role="status" id="wishlist-status"></p><div class="wishlist-entries">${rows.map(r=>`<article class="wish-row"><div><strong>${esc(r.title)}</strong><small>${r.appId?'Steam':esc(new URL(r.url).hostname)}${r.target?' · Target '+esc(money(r.target.amount,r.target.currency)):''}</small></div><div class="wish-price">${r.price?.available?`<strong>${esc(money(r.price.final,r.price.currency))}</strong>${r.price.discount?`<span class="wish-discount">−${r.price.discount}%</span>`:''}${r.targetMet?'<small>Target reached</small>':''}`:`<span>${r.appId?'Price not available':'Link only'}</span>`}${r.price?.checkedAt?`<small>Checked ${esc(date(r.price.checkedAt))}</small>`:''}</div><div class="settings-actions"><button class="subtle-button" data-wish-open="${r.id}">Store page</button><button class="link-button" data-wish-edit="${r.id}">Edit</button><button class="link-button" data-wish-remove="${r.id}">Remove</button></div></article>`).join('')||'<p>No wishlist entries</p>'}</div><div class="pagination"><span>${count?`${page*10+1}–${Math.min(count,page*10+10)} of ${count}`:'0 entries'}</span><div><button class="subtle-button" id="wish-prev" ${page?'':'disabled'}>Previous</button><button class="subtle-button" id="wish-next" ${(page+1)*10<count?'':'disabled'}>Next</button></div></div>`;
  const paintedRegion=view.region;
  const priceStatus=()=>root.querySelector('#wishlist-status');
  root.querySelector('#wishlist-region').onchange=e=>{
   region=view.region=e.target.value;
   lastPage=view.page=0;
   attempt(()=>loadWishlist(root,view,country=>window.orbit.wishlist(country)));
  };
  root.querySelector('#wishlist-add').onclick=()=>editWish({},root.closest('#radar-saved,[data-ws-wishlist]'));
  const turnPage=delta=>{
   if(view.region!==paintedRegion)return;
   view.page+=delta;
   paint(root,view,data);
  };
  root.querySelector('#wish-prev').onclick=()=>turnPage(-1);
  root.querySelector('#wish-next').onclick=()=>turnPage(1);
  root.querySelector('.wishlist-entries').onclick=e=>{
   const b=e.target.closest('[data-wish-open],[data-wish-edit],[data-wish-remove]');
   if(!b)return;
   if(b.dataset.wishOpen)attempt(()=>window.orbit.openWishlist(b.dataset.wishOpen));
   if(b.dataset.wishEdit)editWish(data.entries.find(r=>r.id===b.dataset.wishEdit),root.closest('#radar-saved,[data-ws-wishlist]'));
   if(b.dataset.wishRemove)attempt(async()=>{
    await window.orbit.removeWishlist(b.dataset.wishRemove);
    if(root.isConnected)await loadWishlist(root,view,country=>window.orbit.wishlist(country));
   });
  };
  root.querySelector('#wishlist-check').onclick=()=>attempt(async()=>{
   if(view.region!==paintedRegion)return;
   const button=root.querySelector('#wishlist-check');
   button.disabled=true;
   priceStatus().textContent='Checking up to 10 games…';
   try{
    const ids=rows.filter(r=>r.appId).map(r=>r.id);
    await loadWishlist(root,view,country=>window.orbit.checkWishlist({country,ids}),result=>{
     priceStatus().textContent=result.errors?.length?`Could not refresh ${result.errors.length} entries. Previously checked prices are kept.`:`Prices checked · ${result.entries.filter(r=>r.targetMet).length} targets reached.`;
    });
   }finally{if(button.isConnected)button.disabled=false;}
  });
 }
 function editWish(item={},host=null){returnHost=host;modal(item.id?'Edit wishlist entry':'Add to wishlist',`<form id="wish-form" class="personal-form"><label>Title<input name="title" required maxlength="200" value="${esc(item.title||'')}"></label><label>Public store page<input name="url" type="url" required maxlength="2048" value="${esc(item.url||'')}" ${item.id?'readonly':''} placeholder="https://store.steampowered.com/app/…/"></label><div class="settings-actions"><label>Target price (optional)<input name="amount" type="number" step="0.01" min="0" max="1000000" value="${item.target?item.target.amount/100:''}"></label><label>Currency<select name="currency">${['USD','GBP','CAD','AUD','EUR','JPY'].map(c=>`<option ${c===(item.target?.currency||({US:'USD',GB:'GBP',CA:'CAD',AU:'AUD',DE:'EUR',JP:'JPY'})[region])?'selected':''}>${c}</option>`).join('')}</select></label></div><button type="button" class="info-button context-help" data-orbit-help="Use a public product page without private parameters. Saving does not purchase anything or connect an account." aria-label="About Library extras" aria-expanded="false"><svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10 9v5M10 5.8v.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button><div class="settings-actions"><button class="primary-button">Save entry</button><button type="button" class="subtle-button" id="wish-cancel">Back</button></div></form>`);$('#wish-cancel').onclick=()=>{if(returnHost?.isConnected){closeModal();wishes(returnHost);}else wishes();};$('#wish-form').onsubmit=e=>{e.preventDefault();attempt(async()=>{const f=new FormData(e.target),button=e.target.querySelector('[type=submit]')||e.target.querySelector('.primary-button');button.disabled=true;try{const amount=f.get('amount');await window.orbit.saveWishlist({title:f.get('title'),url:f.get('url'),target:amount===''?null:{amount:Math.round(Number(amount)*100),currency:f.get('currency')}});if(button.isConnected&&!$('#modal').classList.contains('dialog-closing')){if(returnHost?.isConnected){closeModal();await wishes(returnHost);}else await wishes();}}finally{if(button.isConnected)button.disabled=false;}});};}
 async function report(includeTitles=false){modal('Troubleshooting report','<div id="report-preview" role="status">Checking local launch information…</div>');const root=$('#report-preview');try{const preview=await window.orbit.previewReport({includeTitles}),data=preview.report;if(!root.isConnected)return;root.innerHTML=`<button type="button" class="info-button context-help" data-orbit-help="Review this exact report before saving it. Orbit does not send it anywhere. Counts can still reveal library size; optionally include visible game titles." aria-label="About Library extras" aria-expanded="false"><svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10 9v5M10 5.8v.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button><label class="save-option"><input id="report-titles" type="checkbox" ${includeTitles?'checked':''}> Include game titles</label><pre class="report-json">${esc(JSON.stringify(data,null,2))}</pre><button id="report-export" class="primary-button">Save report</button>`;$('#report-titles').onchange=e=>report(e.target.checked);$('#report-export').onclick=()=>attempt(async()=>{if(await window.orbit.exportReport(preview.token))toast('Report saved.');});}catch(e){if(root.isConnected)root.textContent=e.message;}}
 function exportTable(){const count=state.games.filter(g=>!g.hidden).length;modal('Export library table',`<p>Export ${count} library entries to CSV.</p><button type="button" class="info-button context-help" data-orbit-help="Includes titles, platforms, status, known playtime, last played, reported size, achievements, collections, and tags. File paths, launch links, notes, and account details are excluded. This table is not a settings backup." aria-label="About Library extras" aria-expanded="false"><svg viewBox="0 0 20 20" width="16" height="16" aria-hidden="true"><circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M10 9v5M10 5.8v.4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg></button><label class="save-option"><input id="table-hidden" type="checkbox"> Include hidden entries</label><button id="table-save" class="primary-button">Save CSV</button>`);$('#table-save').onclick=()=>attempt(async()=>{if(await window.orbit.exportTable({hidden:$('#table-hidden').checked}))toast('Library table saved.');});}
 const mount=window.orbitCompanion.mountSettings;window.orbitCompanion.mountSettings=()=>{mount();if(!window.orbit.previewReport)return;$('#panel-manage').insertAdjacentHTML('beforeend','<div class="setting-card"><h3>Reports and exports</h3><div class="settings-actions"><button id="diagnostics-open" class="subtle-button">Troubleshooting report</button><button id="table-open" class="subtle-button">Export library table</button></div></div>');$('#diagnostics-open').onclick=()=>report();$('#table-open').onclick=exportTable;};
 const detail=window.orbitCompanion.mountDetails;window.orbitCompanion.mountDetails=g=>{detail(g);if(!window.orbit.saveWishlist||g.kind!=='game')return;const versions=g.versions||[],version=versions.find(v=>v.source==='Steam'||v.equivalentSteamId),appId=version?.source==='Steam'?version.appId:version?.equivalentSteamId;const button=document.createElement('button');button.className='subtle-button';button.textContent='Add to wishlist';button.onclick=()=>editWish({title:g.title,url:appId?'https://store.steampowered.com/app/'+appId+'/':''});$('#detail-utilities')?.append(button);};
 if(window.orbit.wishlist){$('.sidebar-bottom').insertAdjacentHTML('afterbegin','<button id="wishlist-open" class="nav-item">Wishlist</button>');$('#wishlist-open').onclick=wishes;}
 window.orbitPlus={wishes,report,exportTable,editWish};
})();
