// Independent logical views, one offscreen Nightshade owner, visible outputs only.
const clamp=(v,a,b)=>Math.max(a,Math.min(b,v));
export function renderSize(width,height,dpr=1){
  const w=Math.max(1,Math.round(width*dpr)),h=Math.max(1,Math.round(height*dpr));
  const scale=Math.min(1,4096/Math.max(w,h),Math.sqrt(4194304/(w*h)));
  return {width:Math.max(1,Math.floor(w*scale)),height:Math.max(1,Math.floor(h*scale))};
}
export const cameraDefault=()=>({yaw:.6,pitch:.35,distance:4,target:[0,0,0]});
export function orbit(camera,dx,dy){camera.yaw+=dx*.008;camera.pitch=clamp(camera.pitch+dy*.008,-.24,1);}
export function pan(camera,dx,dy,width,height,fit=4.8){
  const span=camera.distance*fit*Math.tan(Math.PI/8)*2,x=-dx/Math.max(1,width)*span*(width/Math.max(1,height)),y=dy/Math.max(1,height)*span,p=camera.pitch+.4;
  const right=[Math.cos(camera.yaw),0,-Math.sin(camera.yaw)],up=[-Math.sin(camera.yaw)*Math.sin(p),Math.cos(p),-Math.cos(camera.yaw)*Math.sin(p)];
  camera.target=camera.target.map((v,i)=>v+right[i]*x+up[i]*y);
}
export function zoom(camera,factor,anchor=[.5,.5,16/9],fit=4.8){
  const old=camera.distance;camera.distance=clamp(old*factor,.03,128);
  const span=(old-camera.distance)*fit*Math.tan(Math.PI/8)*2,p=camera.pitch+.4;
  const x=(anchor[0]-.5)*span*anchor[2],y=(.5-anchor[1])*span;
  const right=[Math.cos(camera.yaw),0,-Math.sin(camera.yaw)],up=[-Math.sin(camera.yaw)*Math.sin(p),Math.cos(p),-Math.cos(camera.yaw)*Math.sin(p)];
  camera.target=camera.target.map((v,i)=>v+right[i]*x+up[i]*y);
}
// Fairness is independent of widget count; removed/offscreen views stop work.
export class ViewQueue {
  constructor(){this.ids=[];this.cursor=0;this.busy=null;}
  update(ids){this.ids=[...new Set(ids)];}
  next(){if(this.busy||!this.ids.length)return null;return this.busy=this.ids[this.cursor++%this.ids.length];}
  complete(id){if(this.busy===id)this.busy=null;}
}
export function createFoxyViews(root,editor){
  const visible=new Map(),cameras=new Map(),queue=new ViewQueue();
  let selected=null,interactive=true;
  let worker=null,ready=false,failed=false,lastSnapshot=null,lastDispatch=0,disposed=false,enabled=false;
  const send=data=>worker?.contentWindow.postMessage(data,location.origin);
  const snapshot=json=>{lastSnapshot=json;if(ready)send({type:'foxy-snapshot',json});};
  function boot(){
    if(worker||disposed||!enabled)return;
    worker=document.createElement('iframe');worker.title='Shared Foxy renderer';worker.dataset.foxyRenderer='';worker.setAttribute('aria-hidden','true');
    const url=new URL(location.href);url.search='?inlinefoxy=pool&safe=1&materials=compact';worker.src=url.href;
    worker.style.cssText='position:fixed;left:-10000px;top:0;width:1px;height:1px;border:0;pointer-events:none';root.append(worker);
  }
  function select(id){
    selected=id;
    for(const [key,v] of visible){
      const active=key===id;
      v.canvas.dataset.selected=String(active);
      v.canvas.style.touchAction='none';
      v.element.style.outline=active?'1px solid #61afef':'none';
      v.badge.textContent=active?'3D · camera selected':'3D · click/tap to control camera';
      if(!active){v.pointers.clear();v.gesture=null;v.selectTap=null;}
    }
  }
  const deselect=e=>{if(!e.target.closest?.('[data-foxy-view]'))select(null);};
  root.addEventListener('pointerdown',deselect,true);
  const keyDeselect=e=>{if(!['Shift','Control','Alt','Meta'].includes(e.key))select(null);};root.addEventListener('keydown',keyDeselect,true);
  function changed(view){view.canvas.dataset.camera=JSON.stringify(view.camera);}
  function create(region){
    const element=document.createElement('div');element.dataset.foxyView=region.id;
    element.style.cssText='position:absolute;overflow:hidden;z-index:2;background:transparent;pointer-events:none';
    const canvas=document.createElement('canvas');canvas.width=640;canvas.height=360;canvas.hidden=true;
    canvas.title='Click/tap to select camera · Drag to orbit · Shift/right-drag to pan · wheel/pinch to zoom · double-click to reset';
    canvas.setAttribute('aria-label','Foxy 3D view');canvas.style.cssText='width:100%;height:100%;display:block;background:#08111c;touch-action:none';
    const badge=document.createElement('span');badge.textContent='Loading 3D…';badge.style.cssText='position:absolute;right:5px;top:3px;font:11px system-ui;color:#b3c5dd;background:#08111cbb;padding:2px 4px;pointer-events:none';
    element.append(canvas,badge);root.append(element);
    const view={element,canvas,badge,ctx:canvas.getContext('2d'),camera:cameras.get(region.id)||cameraDefault(),fit:4.8,frames:0,region,pointers:new Map(),gesture:null};
    cameras.set(region.id,view.camera);changed(view);
    const imageBounds=()=>canvas.getBoundingClientRect();
    const measure=()=>{
      const points=[...view.pointers.values()],n=points.length;if(!n)return null;
      const x=points.reduce((s,p)=>s+p.x,0)/n,y=points.reduce((s,p)=>s+p.y,0)/n;
      return {n,x,y,distance:n>1?Math.hypot(points[1].x-points[0].x,points[1].y-points[0].y):0,angle:n>1?Math.atan2(points[1].y-points[0].y,points[1].x-points[0].x):0};
    };
    canvas.onpointerdown=e=>{if(!interactive)return;if(selected!==region.id){e.preventDefault();e.stopPropagation();canvas.setPointerCapture(e.pointerId);view.selectTap={id:e.pointerId,x:e.clientX,y:e.clientY,lastY:e.clientY,moved:false};return;}e.preventDefault();e.stopPropagation();canvas.setPointerCapture(e.pointerId);view.pointers.set(e.pointerId,{x:e.clientX,y:e.clientY});view.gesture=measure();};
    canvas.onpointermove=e=>{
      if(view.selectTap?.id===e.pointerId){
        const tap=view.selectTap,dy=tap.lastY-e.clientY;tap.lastY=e.clientY;
        if(Math.hypot(e.clientX-tap.x,e.clientY-tap.y)>8)tap.moved=true;
        if(tap.moved&&e.pointerType==='touch'&&dy){e.preventDefault();editor.dispatchEvent(new WheelEvent('wheel',{clientX:e.clientX,clientY:e.clientY,deltaY:dy,cancelable:true}));}
        return;
      }
      if(!view.pointers.has(e.pointerId))return;e.preventDefault();e.stopPropagation();view.pointers.set(e.pointerId,{x:e.clientX,y:e.clientY});
      const next=measure(),old=view.gesture;view.gesture=next;if(!old||old.n!==next.n)return;
      const bounds=imageBounds(),dx=next.x-old.x,dy=next.y-old.y;
      if(next.n===2){
        pan(view.camera,dx,dy,bounds.width,bounds.height,view.fit);
        if(old.distance>2&&next.distance>2)zoom(view.camera,old.distance/next.distance,[(next.x-bounds.left)/bounds.width,(next.y-bounds.top)/bounds.height,bounds.width/bounds.height],view.fit);
        view.camera.yaw-=Math.atan2(Math.sin(next.angle-old.angle),Math.cos(next.angle-old.angle));
      }else if(next.n>=3){orbit(view.camera,dx,dy);}
      else if(e.pointerType==='touch'){zoom(view.camera,Math.exp(dy*.01));}
      else if(e.shiftKey||(e.buttons&2)){pan(view.camera,dx,dy,bounds.width,bounds.height,view.fit);}
      else orbit(view.camera,dx,dy);
      changed(view);
    };
    const release=e=>{if(view.selectTap?.id===e.pointerId){const tap=view.selectTap;view.selectTap=null;if(interactive&&!tap.moved&&Math.hypot(e.clientX-tap.x,e.clientY-tap.y)<8){select(region.id);e.stopPropagation();}}view.pointers.delete(e.pointerId);view.gesture=measure();};canvas.onpointerup=release;canvas.onpointercancel=e=>{view.selectTap=null;view.pointers.delete(e.pointerId);view.gesture=measure();};
    canvas.onwheel=e=>{if(!interactive)return;if(selected!==region.id){e.preventDefault();editor.dispatchEvent(new WheelEvent('wheel',{clientX:e.clientX,clientY:e.clientY,deltaY:e.deltaY,deltaX:e.deltaX,ctrlKey:e.ctrlKey,shiftKey:e.shiftKey,altKey:e.altKey,metaKey:e.metaKey,cancelable:true}));return;}e.preventDefault();e.stopPropagation();const b=imageBounds();zoom(view.camera,Math.exp(clamp(e.deltaY,-500,500)*.0015),[clamp((e.clientX-b.left)/b.width,0,1),clamp((e.clientY-b.top)/b.height,0,1),b.width/b.height],view.fit);changed(view);};
    canvas.ondblclick=e=>{if(!interactive||selected!==region.id)return;e.preventDefault();Object.assign(view.camera,cameraDefault());changed(view);};
    canvas.oncontextmenu=e=>e.preventDefault();
    return view;
  }
  function update(regions,cw,ch,canInteract=true){
    interactive=canInteract;if(!interactive)select(null);
    const wanted=new Set(regions.filter(r=>r.width>=10&&r.height>=4).map(r=>r.id));
    for(const [id,view] of visible)if(!wanted.has(id)){view.canvas.width=0;view.canvas.height=0;view.element.remove();visible.delete(id);}
    const bounds=editor.getBoundingClientRect(),container=root.getBoundingClientRect();
    for(const region of regions){
      if(!wanted.has(region.id))continue;
      let view=visible.get(region.id);if(!view){view=create(region);visible.set(region.id,view);}view.region=region;
      Object.assign(view.element.style,{left:`${bounds.left-container.left+region.x*cw}px`,top:`${bounds.top-container.top+region.y*ch}px`,width:`${region.width*cw}px`,height:`${region.height*ch}px`});
      const clips=region.clips??[[0,0,region.width,region.height]];
      view.element.style.visibility=clips.length?'visible':'hidden';
      view.element.style.clipPath=`path('${clips.map(([x,y,w,h])=>`M${x*cw} ${y*ch}h${w*cw}v${h*ch}h${-w*cw}Z`).join(' ')}')`;
      view.element.style.pointerEvents=interactive&&view.frames?'auto':'none';
      if(failed){view.badge.textContent='3D unavailable · 2D preview';view.element.dataset.error='true';}
    }
    if(selected&&!visible.has(selected))select(null);
    queue.update([...visible.keys()]);if(visible.size)boot();
  }
  const onMessage=event=>{
    if(event.source!==worker?.contentWindow||event.origin!==location.origin)return;
    const data=event.data;
    if(data?.type==='foxy-ready'){ready=true;if(lastSnapshot)send({type:'foxy-snapshot',json:lastSnapshot});}
    else if(data?.type==='foxy-frame'){
      queue.complete(data.id);const view=visible.get(data.id);if(!view)return;
      const b=view.element.getBoundingClientRect(),wanted=renderSize(b.width,b.height,devicePixelRatio||1);
      if(data.width!==wanted.width||data.height!==wanted.height)return;
      if(view.canvas.width!==data.width)view.canvas.width=data.width;
      if(view.canvas.height!==data.height)view.canvas.height=data.height;
      view.ctx.putImageData(new ImageData(new Uint8ClampedArray(data.pixels),data.width,data.height),0,0);
      view.fit=data.fit;view.canvas.hidden=false;view.element.style.pointerEvents=interactive?'auto':'none';view.frames++;view.canvas.dataset.frames=String(view.frames);view.badge.textContent=selected===data.id?'3D · camera selected':'3D · click/tap to control camera';
    }else if(data?.type==='foxy-error'){
      failed=true;queue.busy=null;for(const view of visible.values()){view.badge.textContent='3D unavailable · 2D preview';view.element.dataset.error='true';view.canvas.hidden=true;view.element.style.pointerEvents='none';}
      console.error(data.message);
    }
  };
  window.addEventListener('message',onMessage);
  const timer=setInterval(()=>{
    if(!ready||failed||disposed)return;
    if(queue.busy){send({type:'foxy-poll'});return;}
    if(Date.now()-lastDispatch<33)return;
    const id=queue.next();if(!id)return;
    const view=visible.get(id),bounds=view.element.getBoundingClientRect(),size=renderSize(bounds.width,bounds.height,devicePixelRatio||1);lastDispatch=Date.now();send({type:'foxy-render',view:{id,...size,pixel_ratio:size.height/Math.max(1,bounds.height),slot:view.region.slot,all:view.region.all,camera:view.camera}});
  },16);
  const dispose=()=>{disposed=true;clearInterval(timer);window.removeEventListener('message',onMessage);root.removeEventListener('pointerdown',deselect,true);root.removeEventListener('keydown',keyDeselect,true);worker?.remove();for(const view of visible.values())view.element.remove();visible.clear();};
  window.addEventListener('pagehide',dispose,{once:true});
  return {snapshot,update,dispose,enable(){enabled=true;if(visible.size)boot();}};
}
