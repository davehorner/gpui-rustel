import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {demoCatalog,demoSource,demoWorkspace,selectDemo,resolveDemo} from './demo-catalog.js';
const bytes=new TextEncoder().encode("note('c4').s('sine')"),entry={name:'Demo.strudel',url:'./scores/Demo.strudel',sha256:createHash('sha256').update(bytes).digest('hex')};
globalThis.fetch=async url=>url==='./javascript-demos.json'?{ok:true,json:async()=>[entry]}:{ok:true,arrayBuffer:async()=>bytes.buffer};
assert.deepEqual(await demoCatalog(),[entry]);assert.equal(await demoSource(entry),new TextDecoder().decode(bytes));
assert.equal(resolveDemo([entry],'Demo'),entry);
assert.equal(resolveDemo([entry],'demo.STRUDEL'),entry);
assert.equal(resolveDemo([entry],'https://example.com/score'),undefined);
assert.equal(resolveDemo([{name:'Bachata bruma de canela.strudel'}],new URLSearchParams('demo=Bachata%20bruma%20de%20canela').get('demo')).name,'Bachata bruma de canela.strudel');
await assert.rejects(demoSource({...entry,sha256:'bad'}),/Demo source changed/);
const before={current:0,documents:[{name:'Demo.strudel',source:'unsaved work'}]};
const after=JSON.parse(demoWorkspace(JSON.stringify(before),entry,'new demo'));
assert.deepEqual(after.documents[0],before.documents[0]);assert.equal(after.documents[1].name,'Demo (2).strudel');assert.equal(after.documents[after.current].source,'new demo');
assert.throws(()=>demoWorkspace(JSON.stringify({documents:Array.from({length:32},()=>({name:'scene',source:''}))}),entry,''),/32 scenes/);
const linked=JSON.parse(demoWorkspace(JSON.stringify(after),entry,'new demo',true));
assert.equal(linked.documents.length,after.documents.length);assert.equal(linked.current,1);
assert.equal(linked.documents[0].source,'unsaved work');
console.log('PASS: verified demo source, preserved scenes, duplicate names and scene limit');

// Use the real Studio WASM to check that loading preserves its connected instance,
// selects the new source, and produces an evaluation for that exact source.
const {createRequire}=await import('node:module');
const {readFileSync}=await import('node:fs');
const require=createRequire(import.meta.url);
const version=readFileSync(new URL('../target/rustel-browser-studio-test/version.txt',import.meta.url),'utf8').trim();
const {Studio}=require(`../target/rustel-browser-studio-test/${version}/rustel_browser_studio.js`);
const studio=new Studio('$: s("bd")');
const original=studio;
studio.set_master_db(-6);
studio.scene_import('My draft','$: s("hh")');studio.scene_select('My draft');
const demo='$: note("d3 f3 a3").s("piano")';
selectDemo(studio,entry,demo);
assert.equal(studio,original);assert.equal(studio.source(),demo);
assert.equal(studio.scene_name(),entry.name.replace(/\.strudel$/i,''));
assert(Math.abs(studio.gain()-10**(-6/20))<.0001);
studio.play();
assert(JSON.parse(studio.commands()).some(c=>c.type==='evaluate'&&c.source===demo));
studio.scene_select('My draft');assert.equal(studio.source(),'$: s("hh")');
studio.free();
console.log('PASS: loaded demo selects and evaluates its exact source in the connected Studio, preserving drafts and master gain');

// Existing installations may already contain all demos plus Live (32 tabs).
const full=new Studio('$: s("bd")');
for(let i=0;JSON.parse(full.state()).documents.length<32;i++)full.scene_import(`Demo ${i}`,`$: s("sample${i}")`);
full.scene_select('live');
assert.equal(JSON.parse(full.state()).documents.length,32);
selectDemo(full,{name:'Demo 17.strudel'},'$: s("sample17")');
assert.equal(full.scene_name(),'Demo 17');
assert.equal(JSON.parse(full.state()).documents.length,32);
full.play();
assert(JSON.parse(full.commands()).some(c=>c.type==='evaluate'&&c.source==='$: s("sample17")'));
full.sync_live('$: s("sample17")',9n,false);
assert.equal(full.scene_name(),'Demo 17');
full.free();
console.log('PASS: a full restored workspace selects the existing demo tab, evaluates it, and retains selection through Live sync');
