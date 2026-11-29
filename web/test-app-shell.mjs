import assert from 'node:assert/strict';import fs from 'node:fs';
import {BrowserApplication} from './app-shell.js';
const created=[];
const element=()=>({hidden:false,style:{},children:[],append(node){this.children.push(node);},querySelector(){return null;}});
globalThis.document={body:element(),createElement(tag){created.push(tag);return element();},querySelector(){return {hidden:true};},title:''};
globalThis.window=new EventTarget();globalThis.location={href:'https://example.test/gpui-rustel/?studio'};globalThis.history={replaceState(_a,_b,url){location.href=String(url);}};
const app=new BrowserApplication({viewerVersion:'v',studioVersion:'s',audioVersion:'a'});
const audio={session:'same-audio-session'},dj={};let starts=0,shows=0,hides=0;
const draft={source:'unsaved draft',caret:27};const studio={show(){shows++;},hide(){hides++;},draft};
app.studioLoading=Promise.resolve(studio);app.startStage=async()=>{starts++;app.adopt(audio,dj);};
for(let n=0;n<50;n++){await app.showStage();await app.showStudio();assert.equal(app.audio,audio);assert.equal(studio.draft,draft);}
assert.equal(starts,1);assert.equal(shows,50);assert.equal(hides,49);assert.deepEqual(created,['section']);
assert.equal(app.stageRoot.hidden,true);assert.equal(app.switcher.current.name,'studio');
for(const file of ['index.html','app-shell.js','studio.js','dj.js','foxy-views.js'])assert(!/createElement\(['"]iframe['"]\)|contentWindow|window\.parent|parent\.postMessage/.test(fs.readFileSync(new URL(file,import.meta.url),'utf8')),file);
console.log('PASS: 50 Stage/Studio switches retain one audio owner, one Stage, independent draft state, and no embedded browsing context');

const concurrent=new BrowserApplication({});let creations=0;
concurrent.createStudio=async()=>{creations++;await new Promise(resolve=>setImmediate(resolve));return studio;};
await Promise.all([concurrent.showStudio(),concurrent.showStudio()]);assert.equal(creations,1);
console.log('PASS: concurrent Studio opens share one initialization');

const routed=new BrowserApplication({});let djOpens=0,djCloses=0;
const sharedDj={open:async()=>{djOpens++;},closeView(){djCloses++;}};
routed.startStage=async()=>routed.adopt(audio,sharedDj);
await routed.showDj();assert.equal(djOpens,1);assert(new URL(location.href).searchParams.has('dj'));assert.equal(routed.audio,audio);
await routed.showStage();assert(!new URL(location.href).searchParams.has('dj'));assert(djCloses>0);
console.log('PASS: DJ route retains the same GPUI surface and audio owner');
