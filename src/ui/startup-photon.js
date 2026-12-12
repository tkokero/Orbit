/* Bounded Hyperdrive gate & warp-beam canvas choreography. */
(()=>{
 function play(root,{reduced=false,duration=4600}={}){
  const stage=document.createElement('div');stage.className='startup-photon';stage.setAttribute('aria-hidden','true');
  const canvas=document.createElement('canvas');
  const brand=document.createElement('div');brand.className='photon-brand';
  brand.innerHTML='<span class="photon-mark">'+OrbitStartup.logoSvg()+'</span><div class="photon-wordmark">Orbit</div>';
  stage.append(canvas,brand);root.prepend(stage);
  const ctx=canvas.getContext('2d',{alpha:true});
  if(!ctx)return{stop(){stage.remove();},release(){stage.remove();}};

  let width=1,height=1,frame=0,stopped=false;const started=performance.now();
  const clamp=n=>Math.max(0,Math.min(1,n)),smooth=n=>{n=clamp(n);return n*n*(3-2*n);};
  let seed=3141;const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/4294967296;};
  const rays=Array.from({length:128},(_,i)=>({angle:(i/128)*Math.PI*2+(rand()-.5)*.05,offset:rand(),len:.1+rand()*.26,width:.9+rand()*2,tone:i%3}));
  const cs=getComputedStyle(root),tok=(k,fb)=>cs.getPropertyValue(k).trim()||fb;
  const accent=tok('--accent','#8cc5ff'),cool=tok('--cool','#7ef5d5'),warm=tok('--warm','#ffd49c');
  const light=cs.colorScheme==='light';

  function resize(){
   width=Math.max(1,root.clientWidth);height=Math.max(1,root.clientHeight);
   const s=Math.min(devicePixelRatio||1,1.25,Math.sqrt(760000/(width*height)));
   canvas.width=Math.ceil(width*s);canvas.height=Math.ceil(height*s);
   ctx.setTransform(s,0,0,s,0,0);ctx.lineCap='round';
  }
  function polygon(cx,cy,radius,sides,rot){
   ctx.beginPath();
   for(let i=0;i<sides;i++){const a=rot+i*Math.PI*2/sides,x=cx+Math.cos(a)*radius,y=cy+Math.sin(a)*radius;if(i===0)ctx.moveTo(x,y);else ctx.lineTo(x,y);}
   ctx.closePath();ctx.stroke();
  }
  function draw(p){
   ctx.clearRect(0,0,width,height);
   const cx=width*.5,cy=height*.5,reach=Math.hypot(cx,cy);
   ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
   const charge=smooth(p/.38)*(1-smooth((p-.65)/.18)),warp=smooth((p-.22)/.48)*(1-smooth((p-.80)/.16));
   for(let ring=0;ring<5;ring++){
    const lock=smooth((p-ring*.06)/.2);
    const r=(42+ring*34)*(1.22-lock*.22)+warp*reach*.62;
    ctx.strokeStyle=ring===2?warm:ring%2?cool:accent;ctx.lineWidth=2.3-ring*.28;ctx.globalAlpha=charge*(.8-ring*.11);
    polygon(cx,cy,r,ring%2?8:6,p*(ring%2?-2.1:2.4)+ring*.35);
   }
   if(warp>0){
    const speed=Math.pow(clamp((p-.22)/.58),1.6);
    for(const ray of rays){
     const dist=((ray.offset+speed*3.1)%1)*reach*1.08,tail=dist*Math.max(.05,ray.len*(.35+warp*2.1));
     const color=ray.tone===0?accent:ray.tone===1?cool:warm;
     const x0=cx+Math.cos(ray.angle)*dist,y0=cy+Math.sin(ray.angle)*dist;
     const x1=cx+Math.cos(ray.angle)*(dist+tail),y1=cy+Math.sin(ray.angle)*(dist+tail);
     const rg=ctx.createLinearGradient(x0,y0,x1,y1);
     rg.addColorStop(0,'transparent');rg.addColorStop(1,color);
     ctx.strokeStyle=rg;ctx.lineWidth=ray.width;ctx.globalAlpha=warp*(.4+.6*smooth(dist/(reach*.35)));
     ctx.beginPath();ctx.moveTo(x0,y0);ctx.lineTo(x1,y1);ctx.stroke();
    }
   }
   const flare=smooth((p-.52)/.1)*(1-smooth((p-.76)/.22));
   if(flare>0){
    const beam=reach*.42*flare;
    const lg=ctx.createLinearGradient(cx-beam,cy,cx+beam,cy);
    lg.addColorStop(0,'transparent');lg.addColorStop(.5,warm);lg.addColorStop(1,'transparent');
    ctx.strokeStyle=lg;ctx.lineWidth=2.4;ctx.globalAlpha=flare*.6;
    ctx.beginPath();ctx.moveTo(cx-beam,cy);ctx.lineTo(cx+beam,cy);ctx.stroke();
   }
   for(let w=0;w<2;w++){
    const pulse=smooth((p-.58-w*.05)/.12)*(1-smooth((p-.76-w*.05)/.22));
    if(pulse>0){
     const r=54+smooth((p-.58-w*.05)/.38)*reach*.78;
     ctx.strokeStyle=w?warm:cool;ctx.lineWidth=2.8-w*.7;ctx.globalAlpha=pulse*.62;
     ctx.beginPath();ctx.arc(cx,cy,r,0,Math.PI*2);ctx.stroke();
    }
   }
   ctx.restore();
  }
  resize();
  const observer=new ResizeObserver(resize);observer.observe(root);
  if(reduced){draw(.82);}
  else{
   const tick=()=>{if(stopped)return;const p=Math.min(1,(performance.now()-started)/duration);draw(p);if(p<1)frame=requestAnimationFrame(tick);};
   frame=requestAnimationFrame(tick);
  }
  function stop(){stopped=true;cancelAnimationFrame(frame);observer.disconnect();}
  function release(){stop();stage.remove();}
  return{stop,release};
 }
 window.OrbitStartupPhoton={play};
})();
