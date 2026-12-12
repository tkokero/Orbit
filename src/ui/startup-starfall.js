/* Bounded meteor-shower & planetary horizon canvas choreography. */
(()=>{
 function play(root,{reduced=false,duration=5800}={}){
  const stage=document.createElement('div');stage.className='startup-starfall';stage.setAttribute('aria-hidden','true');
  const canvas=document.createElement('canvas');
  const brand=document.createElement('div');brand.className='starfall-brand';
  brand.innerHTML='<span class="starfall-mark">'+OrbitStartup.logoSvg()+'</span><div class="starfall-wordmark">Orbit</div>';
  stage.append(canvas,brand);root.prepend(stage);
  const ctx=canvas.getContext('2d',{alpha:true});
  if(!ctx)return{stop(){stage.remove();},release(){stage.remove();}};

  let width=1,height=1,frame=0,stopped=false;const started=performance.now();
  const clamp=n=>Math.max(0,Math.min(1,n)),smooth=n=>{n=clamp(n);return n*n*(3-2*n);};
  let seed=9521;const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/4294967296;};
  const stars=Array.from({length:135},()=>({x:rand(),y:rand()*.85,r:.55+rand()*1.4,phase:rand()*6.28}));
  const meteors=Array.from({length:26},(_,i)=>({delay:i*.026,span:.24+rand()*.11,x0:.08+rand()*.92,y0:-.06+rand()*.38,dx:-.32-rand()*.26,dy:.38+rand()*.22,tone:i%3}));
  const cs=getComputedStyle(root),tok=(k,fb)=>cs.getPropertyValue(k).trim()||fb;
  const accent=tok('--accent','#b9a0ef'),cool=tok('--cool','#9dddeb'),warm=tok('--warm','#ffd49c');
  const light=cs.colorScheme==='light';

  function resize(){
   width=Math.max(1,root.clientWidth);height=Math.max(1,root.clientHeight);
   const s=Math.min(devicePixelRatio||1,1.25,Math.sqrt(760000/(width*height)));
   canvas.width=Math.ceil(width*s);canvas.height=Math.ceil(height*s);
   ctx.setTransform(s,0,0,s,0,0);ctx.lineCap='round';
  }
  function draw(p){
   ctx.clearRect(0,0,width,height);
   ctx.fillStyle=light?'rgba(50,40,30,0.45)':'rgba(255,246,232,0.85)';
   const sky=smooth(p/.2)*(1-smooth((p-.9)/.1)*.3);
   for(const s of stars){ctx.globalAlpha=sky*(.22+.6*(.5+.5*Math.sin(p*7+s.phase)));ctx.beginPath();ctx.arc(s.x*width,s.y*height,s.r,0,Math.PI*2);ctx.fill();}

   ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
   // Soft crescent planetary limb at bottom
   const limbAlpha=smooth(p/.35)*(1-smooth((p-.88)/.12)*.35);
   if(limbAlpha>0){
    const pr=Math.max(width,height)*1.15;
    ctx.strokeStyle=warm;ctx.lineWidth=3.2;ctx.globalAlpha=limbAlpha*.45;
    ctx.beginPath();ctx.arc(width*.5,height*1.04+pr*.92,pr,Math.PI*1.3,Math.PI*1.7);ctx.stroke();
    ctx.strokeStyle=accent;ctx.lineWidth=8;ctx.globalAlpha=limbAlpha*.14;
    ctx.beginPath();ctx.arc(width*.5,height*1.04+pr*.92,pr,Math.PI*1.3,Math.PI*1.7);ctx.stroke();
   }
   for(const m of meteors){
    const t=(p-m.delay)/m.span;if(t<=0||t>=1)continue;
    const u=smooth(t),tail=Math.max(0,u-.28);
    const hx=(m.x0+m.dx*u)*width,hy=(m.y0+m.dy*u)*height;
    const tx=(m.x0+m.dx*tail)*width,ty=(m.y0+m.dy*tail)*height;
    const color=m.tone===0?warm:m.tone===1?cool:accent;
    const g=ctx.createLinearGradient(tx,ty,hx,hy);
    g.addColorStop(0,'transparent');g.addColorStop(1,color);
    ctx.strokeStyle=g;ctx.lineWidth=2.6;ctx.globalAlpha=Math.sin(t*Math.PI)*.9;
    ctx.beginPath();ctx.moveTo(tx,ty);ctx.lineTo(hx,hy);ctx.stroke();
    ctx.fillStyle=color;ctx.beginPath();ctx.arc(hx,hy,2.5,0,Math.PI*2);ctx.fill();
    // Glittering wake spark along the tail
    const sx=tx+(hx-tx)*.55,sy=ty+(hy-ty)*.55;
    ctx.globalAlpha=Math.sin(t*Math.PI)*.55;ctx.fillRect(sx-1,sy-1,2,2);
   }
   const settle=smooth((p-.52)/.28);
   if(settle>0){
    const ringR=Math.min(width,height)*.17*(1.42-.42*settle);
    ctx.strokeStyle=warm;ctx.lineWidth=2.1;ctx.globalAlpha=settle*.52*(1-smooth((p-.86)/.14)*.45);
    ctx.beginPath();ctx.ellipse(width*.5,height*.5,ringR*1.45,ringR*.48,-.28,0,Math.PI*2);ctx.stroke();
    ctx.strokeStyle=cool;ctx.lineWidth=1.2;ctx.globalAlpha=settle*.34*(1-smooth((p-.86)/.14)*.5);
    ctx.beginPath();ctx.ellipse(width*.5,height*.5,ringR*1.72,ringR*.56,.34,0,Math.PI*2);ctx.stroke();
   }
   ctx.restore();
  }
  resize();
  const observer=new ResizeObserver(resize);observer.observe(root);
  if(reduced){draw(.84);}
  else{
   const tick=()=>{if(stopped)return;const p=Math.min(1,(performance.now()-started)/duration);draw(p);if(p<1)frame=requestAnimationFrame(tick);};
   frame=requestAnimationFrame(tick);
  }
  function stop(){stopped=true;cancelAnimationFrame(frame);observer.disconnect();}
  function release(){stop();stage.remove();}
  return{stop,release};
 }
 window.OrbitStartupStarfall={play};
})();
