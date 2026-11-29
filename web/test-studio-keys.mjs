import assert from 'node:assert/strict';
import {mountStudioKeys} from './studio-keys.js';
const element=()=>({style:{},children:[],attrs:{},append(child){this.children.push(child);},setAttribute(k,v){this.attrs[k]=v;}});
globalThis.document={createElement:element};
const root=element(),toggle=element(),keys=[];let shown=0,hidden=0;
const overlay=mountStudioKeys(root,toggle,{press:(...key)=>keys.push(key),showKeyboard:()=>shown++,hideKeyboard:()=>hidden++});
assert(overlay.panel.hidden);toggle.onclick();assert.equal(overlay.panel.hidden,false);assert.equal(toggle.attrs['aria-expanded'],'true');assert.equal(shown,1);
for(const button of overlay.buttons)button.onclick({stopPropagation(){}});
assert.deepEqual(keys,[['Escape',0],['Tab',0],['ArrowUp',0],['ArrowLeft',0],['ArrowDown',0],['ArrowRight',0],['Enter',2]]);
// A fake clock verifies hold timing without making the test sleep.
const realSetTimeout=globalThis.setTimeout,realClearTimeout=globalThis.clearTimeout;
let now=0,next=0;const timers=new Map();
globalThis.setTimeout=(fn,delay)=>{const id=++next;timers.set(id,{fn,at:now+delay});return id;};
globalThis.clearTimeout=id=>timers.delete(id);
const advance=ms=>{const end=now+ms;for(;;){const entry=[...timers].sort((a,b)=>a[1].at-b[1].at)[0];if(!entry||entry[1].at>end)break;now=entry[1].at;timers.delete(entry[0]);entry[1].fn();}now=end;};
const pointer={pointerId:1,button:0,preventDefault(){},stopPropagation(){}};
const up=overlay.buttons.find(b=>b.textContent==='↑');
keys.length=0;up.onpointerdown(pointer);assert.equal(keys.length,1);
advance(349);assert.equal(keys.length,1);advance(1);assert.equal(keys.length,2);
advance(150);assert.equal(keys.length,4);up.onpointerup();
up.onclick({...pointer,detail:1});advance(500);assert.equal(keys.length,4);
for(const cancel of ['onpointercancel','onlostpointercapture']){up.onpointerdown(pointer);up[cancel]();const count=keys.length;advance(500);assert.equal(keys.length,count);}
for(const label of ['Esc','Tab','Ctrl+Enter']){const button=overlay.buttons.find(b=>b.textContent===label);const count=keys.length;button.onpointerdown(pointer);advance(500);assert.equal(keys.length,count);button.onclick({...pointer,detail:1});assert.equal(keys.length,count+1);}
up.onpointerdown(pointer);
toggle.onclick();assert(overlay.panel.hidden);
const count=keys.length;advance(1000);assert.equal(keys.length,count);
globalThis.setTimeout=realSetTimeout;globalThis.clearTimeout=realClearTimeout;assert.equal(hidden,1);assert.equal(toggle.attrs['aria-expanded'],'false');
console.log('PASS: Keyboard toggles arrow/Esc/Ctrl+Enter overlay; held arrows repeat and stop on release, cancellation, and hide');
