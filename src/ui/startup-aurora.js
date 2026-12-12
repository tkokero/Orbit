/* Bounded Arctic aurora canvas choreography. Stops and releases all resources cleanly. */
(()=>{
 function play(root,{reduced=false,duration=5400}={}){
  const stage=document.createElement('div');stage.className='startup-aurora';stage.setAttribute('aria-hidden','true');
  const canvas=document.createElement('canvas');
  const brand=document.createElement('div');brand.className='aurora-brand';
  brand.innerHTML='<span class="aurora-mark">'+OrbitStartup.logoSvg()+'</span><div class="aurora-wordmark">Orbit</div>';
  stage.append(canvas,brand);root.prepend(stage);
  const ctx=canvas.getContext('2d',{alpha:true});
  if(!ctx)return{stop(){stage.remove();},release(){stage.remove();}};

  let width=1,height=1,frame=0,stopped=false;const started=performance.now();
  const clamp=n=>Math.max(0,Math.min(1,n)),smooth=n=>{n=clamp(n);return n*n*(3-2*n);};
  let seed=7093;const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/4294967296;};
  const stars=Array.from({length:120},()=>({x:rand(),y:rand()*.78,r:.6+rand()*1.4,phase:rand()*Math.PI*2}));
  const pillars=Array.from({length:16},(_,i)=>({x:.08+(i/15)*.84+(rand()-.5)*.04,h:.22+rand()*.32,w:1.4+rand()*2.4,phase:rand()*6.28,tone:i%3}));
  const cs=getComputedStyle(root),tok=(k,fb)=>cs.getPropertyValue(k).trim()||fb;
  const accent=tok('--accent','#b9a0ef'),cool=tok('--cool','#7ef5d5'),warm=tok('--warm','#f5d29b');
  const light=cs.colorScheme==='light';

  function resize(){
   width=Math.max(1,root.clientWidth);height=Math.max(1,root.clientHeight);
   const s=Math.min(devicePixelRatio||1,1.25,Math.sqrt(760000/(width*height)));
   canvas.width=Math.ceil(width*s);canvas.height=Math.ceil(height*s);
   ctx.setTransform(s,0,0,s,0,0);
  }
  function ribbon(p,index,baseY,amp,hueA,hueB){
   const reveal=smooth((p-index*.05)/.24)*(1-smooth((p-.82)/.18)*.38);if(reveal<=0)return;
   const drift=p*(2.1+index*.32)+index*1.25,steps=42;
   ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
   ctx.beginPath();
   for(let i=0;i<=steps;i++){
    const u=i/steps,x=u*width;
    const wave=Math.sin(u*5.8+drift)*amp+Math.cos(u*10.4-drift*.85)*(amp*.52);
    const y=baseY+wave;
    if(i===0)ctx.moveTo(x,y);else ctx.lineTo(x,y);
   }
   const curtainH=height*(.28+index*.055);
   for(let i=steps;i>=0;i--){
    const u=i/steps,x=u*width;
    const wave=Math.sin(u*5.8+drift)*amp+Math.cos(u*10.4-drift*.85)*(amp*.52);
    ctx.lineTo(x,baseY+wave-curtainH*(.52+.48*Math.sin(u*3.6+p*2.8)));
   }
   ctx.closePath();
   const grad=ctx.createLinearGradient(0,baseY-curtainH,0,baseY+amp);
   grad.addColorStop(0,'transparent');grad.addColorStop(.5,hueA);grad.addColorStop(.92,hueB);grad.addColorStop(1,'transparent');
   ctx.globalAlpha=reveal*(light?.28:.38);ctx.fillStyle=grad;ctx.fill();ctx.restore();
  }
  function draw(p){
   ctx.clearRect(0,0,width,height);
   const skyAlpha=smooth(p/.2)*(1-smooth((p-.88)/.12)*.26);
   ctx.fillStyle=light?'rgba(60,90,130,0.45)':'rgba(230,248,255,0.85)';
   for(const s of stars){ctx.globalAlpha=skyAlpha*(.28+.68*(.5+.5*Math.sin(p*11+s.phase)));ctx.beginPath();ctx.arc(s.x*width,s.y*height,s.r,0,Math.PI*2);ctx.fill();}
   ribbon(p,0,height*.49,height*.06,cool,'#64f5c8');
   ribbon(p,1,height*.41,height*.078,accent,cool);
   ribbon(p,2,height*.55,height*.05,'#64f5c8',accent);
   ribbon(p,3,height*.34,height*.055,warm,accent);
   ribbon(p,4,height*.46,height*.042,cool,warm);
   // Shimmering vertical auroral pillars dancing upward along the arc
   const pillarVis=smooth((p-.14)/.22)*(1-smooth((p-.84)/.16)*.5);
   if(pillarVis>0){
    ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
    for(const pl of pillars){
     const sway=Math.sin(p*7+pl.phase)*18,x=pl.x*width+sway,y1=height*.58-p*height*.1,y0=y1-pl.h*height;
     const col=pl.tone===0?cool:pl.tone===1?accent:warm;
     const pg=ctx.createLinearGradient(x,y0,x,y1);
     pg.addColorStop(0,'transparent');pg.addColorStop(.6,col);pg.addColorStop(1,'transparent');
     ctx.strokeStyle=pg;ctx.lineWidth=pl.w;ctx.globalAlpha=pillarVis*(.18+.22*Math.sin(p*9+pl.phase));
     ctx.beginPath();ctx.moveTo(x,y0);ctx.lineTo(x,y1);ctx.stroke();
    }
    ctx.restore();
   }
   const halo=smooth((p-.44)/.22);
   if(halo>0){
    ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
    const r=Math.min(width,height)*.28*halo;
    const rg=ctx.createRadialGradient(width*.5,height*.48,4,width*.5,height*.48,Math.max(10,r));
    rg.addColorStop(0,cool);rg.addColorStop(.45,accent);rg.addColorStop(1,'transparent');
    ctx.globalAlpha=halo*.3;ctx.fillStyle=rg;ctx.beginPath();ctx.arc(width*.5,height*.48,r,0,Math.PI*2);ctx.fill();
    ctx.strokeStyle=cool;ctx.lineWidth=1.8;ctx.globalAlpha=halo*.45*(1-smooth((p-.82)/.18)*.5);
    ctx.beginPath();ctx.ellipse(width*.5,height*.48,r*.92,r*.32,-.48,0,Math.PI*2);ctx.stroke();
    ctx.restore();
   }
  }
  resize();
  const observer=new ResizeObserver(resize);observer.observe(root);
  if(reduced){draw(.78);}
  else{
   const tick=()=>{if(stopped)return;const p=Math.min(1,(performance.now()-started)/duration);draw(p);if(p<1)frame=requestAnimationFrame(tick);};
   frame=requestAnimationFrame(tick);
  }
  function stop(){stopped=true;cancelAnimationFrame(frame);observer.disconnect();}
  function release(){stop();stage.remove();}
  return{stop,release};
 }
 window.OrbitStartupAurora={play};
})();
