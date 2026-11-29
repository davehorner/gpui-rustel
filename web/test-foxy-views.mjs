import assert from 'node:assert/strict';
import {cameraDefault,orbit,pan,zoom,ViewQueue,renderSize,createFoxyViews} from './foxy-views.js';
assert.deepEqual(renderSize(1280,252,2),{width:2560,height:504});
assert.deepEqual(renderSize(1600,240),{width:1600,height:240});
const huge=renderSize(7680,4320,2);assert(huge.width*huge.height<=4194304);assert(huge.width<=4096&&huge.height<=4096);
assert(Math.abs(huge.width/huge.height-16/9)<.002);
const a=cameraDefault(),b=cameraDefault(),before=structuredClone(b);
orbit(a,40,-10);pan(a,15,10,640,360);zoom(a,.5,[.8,.3,640/360]);
assert.notDeepEqual(a,b);assert.deepEqual(b,before,'one view changed another camera');
zoom(a,1e-20);assert.equal(a.distance,.03);zoom(a,1e20);assert.equal(a.distance,128);
const q=new ViewQueue();const ids=Array.from({length:1000},(_,i)=>`view-${i}`);q.update(ids);
const seen=new Set();for(let i=0;i<ids.length;i++){const id=q.next();seen.add(id);assert.equal(q.next(),null,'more than one frame was submitted');q.complete(id);}
assert.equal(seen.size,1000,'visible views were starved');
const busy=q.next();q.update(['replacement']);q.complete(busy);assert.equal(q.next(),'replacement');q.complete('replacement');q.update([]);assert.equal(q.next(),null);
console.log('PASS: independent cameras, focal zoom bounds, fair 1000-view scheduling, one in-flight frame and hidden-view retirement');

// Exercise camera focus and event ownership without a GPU.
const listeners=new Map();
globalThis.window={addEventListener:(type,fn)=>listeners.set(type,fn),removeEventListener:()=>{}};
globalThis.location={origin:'https://example.test'};
const element=()=>({dataset:{},style:{},children:[],setAttribute(){},append(...v){this.children.push(...v);},remove(){},setPointerCapture(){},getContext(){return{};},getBoundingClientRect(){return{left:0,top:0,width:640,height:360};}});
globalThis.document={createElement:element};globalThis.WheelEvent=class{constructor(type,options){Object.assign(this,{type},options);}};
const root=element();root.addEventListener=()=>{};root.removeEventListener=()=>{};
let editorScrolls=0;const editor=element();editor.dispatchEvent=()=>editorScrolls++;
const host=createFoxyViews(root,editor);
host.update([{id:'one',x:0,y:0,width:80,height:20,all:true,clips:[[0,0,80,10]]}],8,18);
const view=root.children[0],canvas=view.children[0];
const e=extra=>({pointerId:1,clientX:80,clientY:80,pointerType:'mouse',preventDefault(){},stopPropagation(){},...extra});
const original=canvas.dataset.camera;
canvas.onwheel(e({deltaY:100}));assert.equal(editorScrolls,1);assert.equal(canvas.dataset.camera,original,'unselected wheel must not zoom');
canvas.onpointerdown(e());canvas.onpointerup(e());assert.equal(canvas.dataset.selected,'true');
canvas.onwheel(e({deltaY:100}));assert.notEqual(canvas.dataset.camera,original,'selected wheel zooms');
const selectedCamera=canvas.dataset.camera;
host.update([{id:'one',x:0,y:0,width:80,height:20,all:true,clips:[[0,0,80,10]]}],8,18,false);
assert.equal(canvas.dataset.selected,'false');assert.equal(view.style.pointerEvents,'none');assert(root.children.includes(view),'menu must not remove the view');
canvas.onwheel(e({deltaY:100}));assert.equal(canvas.dataset.camera,selectedCamera);
assert(view.style.clipPath.includes('v180'),'only uncovered area is composited');
host.dispose();
console.log('PASS: click selects camera, unselected wheel scrolls editor, overlays retain view and release camera');
