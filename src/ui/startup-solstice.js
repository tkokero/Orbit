/* Expressive finite Solstice astrolabe & harmonic prism canvas choreography. Zero external assets. */
(()=>{
 function play(root,{reduced=false,duration=7200}={}){
  const stage=document.createElement('div');stage.className='startup-solstice';stage.setAttribute('aria-hidden','true');
  const canvas=document.createElement('canvas');
  const brand=document.createElement('div');brand.className='solstice-brand';
  brand.innerHTML='<span class="solstice-mark">'+OrbitStartup.logoSvg('solstice-logo')+'</span><div class="solstice-wordmark">Orbit</div>';
  stage.append(canvas,brand);root.prepend(stage);
  const ctx=canvas.getContext('2d',{alpha:true});
  if(!ctx)return{stop(){stage.remove();},release(){stage.remove();}};

  let width=1,height=1,frame=0,stopped=false;const started=performance.now();
  const clamp=n=>Math.max(0,Math.min(1,n));
  const smooth=n=>{n=clamp(n);return n*n*(3-2*n);};
  const easeOut=n=>1-(1-clamp(n))**3;
  let seed=42421;const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/4294967296;};
  const stars=Array.from({length:160},()=>({x:rand(),y:rand(),r:.55+rand()*1.5,twinkle:rand()*6.28,tint:rand()}));
  const motes=Array.from({length:36},(_,i)=>({angle:i*(Math.PI*2/36)+rand()*.2,orbit:.16+rand()*.34,speed:.35+rand()*.65,size:1.2+rand()*2.4,phase:rand()*6.28,tone:i%3}));
  const cs=getComputedStyle(root),tok=(k,fb)=>cs.getPropertyValue(k).trim()||fb;
  const accent=tok('--accent','#b9a0ef'),cool=tok('--cool','#7ef5d5'),warm=tok('--warm','#ffd49c'),green=tok('--green','#7fd8be');
  const light=cs.colorScheme==='light';

  function resize(){
   width=Math.max(1,root.clientWidth);height=Math.max(1,root.clientHeight);
   const s=Math.min(devicePixelRatio||1,1.35,Math.sqrt(920000/(width*height)));
   canvas.width=Math.ceil(width*s);canvas.height=Math.ceil(height*s);
   ctx.setTransform(s,0,0,s,0,0);ctx.lineCap='round';ctx.lineJoin='round';
  }

  function diamond(x,y,r,color,alpha){
   if(alpha<=.01||r<=.2)return;
   ctx.save();ctx.globalAlpha=alpha;ctx.fillStyle=color;ctx.beginPath();
   ctx.moveTo(x,y-r);ctx.lineTo(x+r*.62,y);ctx.lineTo(x,y+r);ctx.lineTo(x-r*.62,y);ctx.closePath();ctx.fill();ctx.restore();
  }

  function drawAstrolabeRing(cx,cy,radius,ticks,rot,sweep,color,alpha,lw){
   if(alpha<=.01||sweep<=.01)return;
   ctx.save();ctx.translate(cx,cy);ctx.rotate(rot);ctx.strokeStyle=color;ctx.globalAlpha=alpha;ctx.lineWidth=lw;
   ctx.beginPath();ctx.arc(0,0,radius,-Math.PI*.5,-Math.PI*.5+Math.PI*2*sweep);ctx.stroke();
   if(ticks>0&&sweep>.18){
    ctx.lineWidth=Math.max(1,lw*.7);
    const activeTicks=Math.floor(ticks*sweep);
    for(let i=0;i<activeTicks;i++){
     const a=-Math.PI*.5+(i/ticks)*Math.PI*2,major=i%6===0;
     const r0=radius-(major?7:3.5),r1=radius+(major?4:1.5);
     ctx.globalAlpha=alpha*(major?.85:.38);
     ctx.beginPath();ctx.moveTo(Math.cos(a)*r0,Math.sin(a)*r0);ctx.lineTo(Math.cos(a)*r1,Math.sin(a)*r1);ctx.stroke();
    }
   }
   ctx.restore();
  }

  function draw(p){
   ctx.clearRect(0,0,width,height);
   const cx=width*.5,cy=height*.47,unit=Math.min(width,height);
   const skyIn=smooth(p/.2),outDim=1-smooth((p-.86)/.14)*.24;

   // Atmospheric nebula backdrop glow
   ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';
   const auraR=unit*(.42+.18*smooth(p/.65));
   const bgGlow=ctx.createRadialGradient(cx,cy,unit*.02,cx,cy,Math.max(12,auraR));
   bgGlow.addColorStop(0,warm);bgGlow.addColorStop(.32,accent);bgGlow.addColorStop(.68,cool);bgGlow.addColorStop(1,'transparent');
   ctx.globalAlpha=(.10+.16*Math.sin(clamp(p)*Math.PI))*skyIn;ctx.fillStyle=bgGlow;
   ctx.beginPath();ctx.arc(cx,cy,auraR,0,Math.PI*2);ctx.fill();ctx.restore();

   // Deep starfield with gentle parallax scintillation
   for(const s of stars){
    const pulse=.32+.68*(.5+.5*Math.sin(p*9+s.twinkle));
    ctx.globalAlpha=skyIn*outDim*(light?.35:.75)*pulse;
    ctx.fillStyle=s.tint>.78?warm:s.tint>.45?cool:'#eef6ff';
    ctx.beginPath();ctx.arc(s.x*width,s.y*height,s.r,0,Math.PI*2);ctx.fill();
   }

   ctx.save();ctx.globalCompositeOperation=light?'source-over':'screen';

   // Act I & II: Nested astrolabe mechanism & tilted armillary gimbals
   const ringIntro=smooth(p/.32),ringSettle=smooth((p-.55)/.25);
   const baseR=unit*.31*(1-.12*ringSettle);
   drawAstrolabeRing(cx,cy,baseR*1.12,48,p*.45,easeOut(p/.30),accent,.48*outDim,1.4);
   drawAstrolabeRing(cx,cy,baseR*.88,24,-p*.62,easeOut((p-.05)/.30),cool,.55*outDim,1.6);
   drawAstrolabeRing(cx,cy,baseR*.64,0,p*.9,easeOut((p-.1)/.28),warm,.42*outDim,1.2);

   // 3D inclined gimbals snapping toward Orbit's -28deg syzygy tilt
   const gimbalReveal=smooth((p-.12)/.24);
   if(gimbalReveal>0){
    const targetTilt=-0.488;
    for(let g=0;g<3;g++){
     const tilt=(g===0?-.9:g===1?.7:.2)*(1-ringSettle)+targetTilt*ringSettle+Math.sin(p*3+g)*(1-ringSettle)*.18;
     const squash=.28+.48*Math.abs(Math.cos(p*(2.1+g*.4)*(1-ringSettle)+g));
     const rx=baseR*(.96-g*.12)*gimbalReveal,ry=rx*(ringSettle>.5?squash*(1-ringSettle*.55)+.31*ringSettle*.55:squash);
     ctx.save();ctx.translate(cx,cy);ctx.rotate(tilt);
     ctx.strokeStyle=g===0?cool:g===1?accent:warm;ctx.lineWidth=2.1-g*.35;
     ctx.globalAlpha=gimbalReveal*(.65-g*.12)*outDim;
     ctx.beginPath();ctx.ellipse(0,0,rx,Math.max(4,ry),0,0,Math.PI*2);ctx.stroke();ctx.restore();
    }
   }

   // Act II: Harmonic planetary nodes & luminous catenary resonance web
   const nodes=[],webAlpha=smooth((p-.18)/.22)*(1-smooth((p-.72)/.2));
   if(webAlpha>0||ringIntro>0){
    const count=10,harmonyR=baseR*(.84-.18*ringSettle);
    for(let i=0;i<count;i++){
     const a=i*(Math.PI*2/count)+p*(2.4+i*.08)*(1-ringSettle*.65);
     const rx=harmonyR*(.88+.16*Math.sin(p*6+i)),ry=harmonyR*(.52+.24*Math.cos(p*5-i*.7));
     const tilt=-.488*ringSettle+(i%2?.35:-.35)*(1-ringSettle);
     const lx=Math.cos(a)*rx,ly=Math.sin(a)*ry;
     nodes.push([cx+lx*Math.cos(tilt)-ly*Math.sin(tilt),cy+lx*Math.sin(tilt)+ly*Math.cos(tilt),i]);
    }
    if(webAlpha>.01){
     for(let i=0;i<nodes.length;i++){
      const [ax,ay]=nodes[i];
      for(let step of [3,4]){
       const [bx,by]=nodes[(i+step)%nodes.length];
       const grad=ctx.createLinearGradient(ax,ay,bx,by);
       grad.addColorStop(0,i%2?cool:warm);grad.addColorStop(.5,accent);grad.addColorStop(1,i%2?warm:green);
       ctx.strokeStyle=grad;ctx.lineWidth=1.15;ctx.globalAlpha=webAlpha*.36;
       ctx.beginPath();ctx.moveTo(ax,ay);ctx.quadraticCurveTo(cx+(ax-cx)*.25,cy+(by-cy)*.25,bx,by);ctx.stroke();
      }
     }
    }
    for(const [nx,ny,idx] of nodes){
     const nodeAlpha=smooth((p-.14)/.2)*(1-smooth((p-.82)/.16)*.75);
     const col=idx%3===0?warm:idx%3===1?cool:accent;
     ctx.globalAlpha=nodeAlpha*.88;ctx.fillStyle=col;
     ctx.beginPath();ctx.arc(nx,ny,2.5+(idx%2),0,Math.PI*2);ctx.fill();
     if(idx%3===0)diamond(nx,ny,7*nodeAlpha,col,nodeAlpha*.55);
    }
   }

   // Floating golden embers spiraling cleanly
   for(const m of motes){
    const ma=m.angle+p*m.speed*3.2,mr=unit*m.orbit*(1-smooth((p-.55)/.35)*.35);
    const mx=cx+Math.cos(ma)*mr*1.25,my=cy+Math.sin(ma)*mr*.78-p*24;
    const maAlpha=skyIn*outDim*(.28+.55*Math.sin(clamp(p)*Math.PI))*(.45+.55*Math.sin(p*10+m.phase));
    ctx.globalAlpha=maAlpha;ctx.fillStyle=m.tone===0?warm:m.tone===1?cool:accent;
    ctx.beginPath();ctx.arc(mx,my,m.size,0,Math.PI*2);ctx.fill();
   }

   // Act III: Prismatic rays & golden syzygy shockwave bloom
   const burst=smooth((p-.54)/.12)*(1-smooth((p-.76)/.22));
   if(burst>0){
    const rayCount=12;
    for(let i=0;i<rayCount;i++){
     const ra=-Math.PI*.5+i*(Math.PI*2/rayCount)+p*.35,len=unit*(.24+.28*burst)*(i%2?.72:1);
     const gx=cx+Math.cos(ra)*len,gy=cy+Math.sin(ra)*len;
     const rg=ctx.createLinearGradient(cx,cy,gx,gy);
     rg.addColorStop(0,warm);rg.addColorStop(.55,accent);rg.addColorStop(1,'transparent');
     ctx.strokeStyle=rg;ctx.lineWidth=i%2?1.6:2.6;ctx.globalAlpha=burst*.48;
     ctx.beginPath();ctx.moveTo(cx,cy);ctx.lineTo(gx,gy);ctx.stroke();
    }
    for(let w=0;w<2;w++){
     const wr=unit*(.09+easeOut((p-.54-w*.05)/.32)*(.42-w*.08));
     ctx.strokeStyle=w?cool:warm;ctx.lineWidth=2.2-w*.6;ctx.globalAlpha=burst*(.52-w*.16);
     ctx.beginPath();ctx.arc(cx,cy,wr,0,Math.PI*2);ctx.stroke();
    }
   }

   ctx.restore();
  }

  resize();
  const observer=new ResizeObserver(resize);observer.observe(root);
  if(reduced){draw(.88);}
  else{
   const tick=()=>{if(stopped)return;const p=Math.min(1,(performance.now()-started)/duration);draw(p);if(p<1)frame=requestAnimationFrame(tick);};
   frame=requestAnimationFrame(tick);
  }
  function stop(){stopped=true;cancelAnimationFrame(frame);observer.disconnect();}
  function release(){stop();stage.remove();}
  return{stop,release};
 }
 window.OrbitStartupSolstice={play};
})();
