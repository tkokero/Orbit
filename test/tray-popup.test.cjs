const test=require('node:test'),assert=require('node:assert/strict'),{EventEmitter}=require('node:events'),{TrayPopup,popupBounds}=require('../src/tray-popup.cjs');
test('tray popup stays in the selected display work area, including negative coordinates',()=>{for(const area of [{x:0,y:0,width:1920,height:1040},{x:-1920,y:-20,width:1920,height:1040},{x:0,y:0,width:200,height:100}])for(const point of [{x:area.x,y:area.y},{x:area.x+area.width,y:area.y+area.height}]){const r=popupBounds(point,area,4);assert(r.x>=area.x&&r.y>=area.y&&r.x+r.width<=area.x+area.width&&r.y+r.height<=area.y+area.height);}});
function fixture(){const handlers=new Map(),windows=[],actions=[],order=[];class Window extends EventEmitter{constructor(options){super();this.options=options;this.webContents=new EventEmitter();Object.assign(this.webContents,{mainFrame:{},setWindowOpenHandler:()=>{},session:{setPermissionRequestHandler:()=>{}},executeJavaScript:async()=>order.push('ready'),send:()=>order.push('theme')});windows.push(this);}setMenu(){}setBounds(bounds){this.bounds=bounds;}async loadFile(){order.push('load');}isDestroyed(){return !!this.dead;}destroy(){this.dead=true;this.emit('closed');}show(){order.push('show');}focus(){order.push('focus');}}
const electron={BrowserWindow:Window,ipcMain:{handle:(id,fn)=>handlers.set(id,fn),removeHandler:id=>handlers.delete(id)},screen:{getDisplayNearestPoint:()=>({workArea:{x:0,y:0,width:1200,height:800}})}};const popup=new TrayPopup({electron,state:()=>({colors:{},items:[{id:'open'},{id:'save',enabled:false},{id:'quit'}]}),action:id=>actions.push(id)});return {popup,handlers,windows,actions,order};}
test('tray menu is lazy, paints before showing, validates IPC, and releases its renderer on dismissal',async()=>{const f=fixture();assert.equal(f.windows.length,0);await f.popup.open({x:1180,y:780});assert.deepEqual(f.order,['load','ready','show','focus']);const w=f.windows[0];assert(w.options.skipTaskbar&&w.options.webPreferences.sandbox&&!w.options.webPreferences.nodeIntegration);const event={sender:w.webContents,senderFrame:w.webContents.mainFrame},choose=f.handlers.get('orbit-tray:action');assert.throws(()=>choose({...event,sender:{}},'quit'),/Invalid/);assert.throws(()=>choose({...event,senderFrame:{}},'quit'),/Invalid/);assert.throws(()=>choose(event,'unknown'),/Invalid/);assert.throws(()=>choose(event,'save'),/Invalid/);assert.equal(w.dead,undefined);choose(event,'open');assert.equal(w.dead,true);assert.deepEqual(f.actions,['open']);assert.equal(f.popup.window,null);f.popup.dispose();assert.equal(f.handlers.size,0);});
test('tray menu refreshes its theme without rebuilding and blur releases it',async()=>{const f=fixture();await f.popup.open({x:50,y:50});f.popup.update();assert.equal(f.windows.length,1);assert.equal(f.order.at(-1),'theme');f.windows[0].emit('blur');assert.equal(f.popup.window,null);f.popup.dispose();});
test('rapid tray clicks keep the first popup and can reopen after dismissal', async () => {
  const f = fixture();
  const point = {x: 900, y: 750};
  await Promise.all(Array.from({length: 24}, () => f.popup.open(point)));
  assert.equal(f.windows.length, 1);
  assert.deepEqual(f.order, ['load', 'ready', 'show', 'focus']);
  f.popup.close();
  await f.popup.open(point);
  assert.equal(f.windows.length, 2);
  f.popup.dispose();
});
