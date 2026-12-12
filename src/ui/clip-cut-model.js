/* Edits describe retained source ranges. Recordings are never changed. */
(function(root,factory){const api=factory();if(typeof module==='object'&&module.exports)module.exports=api;else root.OrbitClipCuts=api;})(globalThis,()=>{
 const EPS=.000001,copy=rows=>rows.map(r=>({...r}));
 function validate(rows,duration){if(!Number.isFinite(duration)||duration<=0||!Array.isArray(rows)||!rows.length||rows.length>64)throw Error('Keep between 1 and 64 sections.');let previous=0;for(const r of rows){if(!Number.isFinite(r.start)||!Number.isFinite(r.end)||r.start<previous-EPS||r.start<0||r.end>duration+EPS||r.end-r.start<EPS)throw Error('Sections must stay within the recording and cannot overlap.');previous=r.end;}return copy(rows);}
 class Cuts{
  constructor(duration){this.duration=duration;this.ranges=[{start:0,end:duration}];this.undoStack=[];this.redoStack=[];}
  set(rows){rows=validate(rows,this.duration);if(JSON.stringify(rows)===JSON.stringify(this.ranges))return false;this.undoStack.push(copy(this.ranges));if(this.undoStack.length>50)this.undoStack.shift();this.redoStack=[];this.ranges=rows;return true;}
  remove(start,end){validate([{start,end}],this.duration);return this.set(this.ranges.flatMap(r=>r.end<=start||r.start>=end?[r]:[{start:r.start,end:Math.min(start,r.end)},{start:Math.max(end,r.start),end:r.end}].filter(r=>r.end-r.start>EPS)));}
  keep(start,end){validate([{start,end}],this.duration);return this.set([{start,end}]);}
  split(at){const i=this.ranges.findIndex(r=>at>r.start+EPS&&at<r.end-EPS);if(i<0)return false;return this.set(this.ranges.flatMap((r,n)=>n===i?[{start:r.start,end:at},{start:at,end:r.end}]:[r]));}
  undo(){if(!this.undoStack.length)return false;this.redoStack.push(copy(this.ranges));this.ranges=this.undoStack.pop();return true;}
  redo(){if(!this.redoStack.length)return false;this.undoStack.push(copy(this.ranges));this.ranges=this.redoStack.pop();return true;}
  get seconds(){return this.ranges.reduce((n,r)=>n+r.end-r.start,0);}
  next(time){return this.ranges.find(r=>time<r.end-EPS)||null;}
 }
 return {Cuts,validate};
});
