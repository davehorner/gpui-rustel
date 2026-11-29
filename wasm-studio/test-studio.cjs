const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');
const out=path.resolve(__dirname,'../target/rustel-browser-studio-test');
const version=fs.readFileSync(path.join(out,'version.txt'),'utf8').trim();
const {Studio,memory_bytes}=require(path.join(out,version,'rustel_browser_studio.js'));
const source='$: note("c3 e3 g3").s("sine")._pianoroll()\n';
const jumpSource='// café\n'.repeat(60)+'$: note("c4").s("sine")';
const jumpStudio=new Studio(jumpSource);jumpStudio.frame(80,20);jumpStudio.commands();
jumpStudio.goto_source_range(Buffer.byteLength(jumpSource.slice(0,jumpSource.indexOf('$:'))),Buffer.byteLength(jumpSource));
assert.match(JSON.parse(jumpStudio.frame(80,20)).cells.map(c=>c[0]).join(''),/sine/);
assert.equal(jumpStudio.source(),jumpSource);assert(!jumpStudio.commands().includes('evaluate'));jumpStudio.free();
const studio=new Studio(source);
const screen=()=>JSON.parse(studio.frame(100,35));
const text=()=>screen().cells.map(c=>c[0]).join('');
assert.match(text(),/File.*Edit.*Scene.*Transport/);
studio.key('a',2);studio.paste('$: note("d4").s("sine")\n');
assert.equal(studio.source(),'$: note("d4").s("sine")\n');
studio.key('z',2);assert.equal(studio.source(),source);
studio.play();const commands=JSON.parse(studio.commands());const evaluation=commands.find(c=>c.type==='evaluate');
assert.ok(evaluation,'real App emitted an evaluation');assert.equal(evaluation.source,source);
studio.evaluated(evaluation.request,evaluation.revision,source,1);
studio.transport(true,1,1,.5);assert.match(text(),/PLAYING/);
studio.events(JSON.stringify([{id:1,cycle:1,duration:1,pitch:60,gain:.2,sound:'sine',lane:'#0',ui_visuals:'1',context:[]}]),1,2,.5);
assert.ok(screen().cells.length===3500);
const state=studio.state();const restored=new Studio('',state);assert.equal(restored.source(),source);restored.free();
studio.stop();assert.ok(JSON.parse(studio.commands()).some(c=>c.type==='stop'));
studio.transport(false,1,1,.5);assert.match(text(),/STOPPED/);
studio.mouse('down',2,0,0);studio.mouse('up',2,0,0);assert.match(text(),/set/i);
studio.key('Escape',0);for(let i=0;i<20;i++)screen();const memory=memory_bytes();for(let i=0;i<300;i++)screen();assert(memory_bytes()-memory<=1024*1024,'Idle frames keep growing WASM memory');
const clipboard=new Studio(source);clipboard.key('a',2);clipboard.key('v',2);
assert.equal(clipboard.source(),source,'deferred clipboard read must not delete the selection or paste cached text');
assert(JSON.parse(clipboard.commands()).some(c=>c.type==='clipboard-read'));
const pasted='first line\n🎵 second line\n';clipboard.paste(pasted);assert.equal(clipboard.source(),pasted);
clipboard.key('a',2);clipboard.key('c',2);const copied=JSON.parse(clipboard.commands()).find(c=>c.type==='clipboard-write');
assert.equal(copied.text,pasted);assert.equal(clipboard.clipboard(),pasted);assert(!JSON.parse(clipboard.commands()).some(c=>c.type==='clipboard-read'));clipboard.free();
const bachataSource=fs.readFileSync(path.resolve(__dirname,'../demos/Bachata.strudel'),'utf8');
const bachata=new Studio(bachataSource);bachata.play();assert(JSON.parse(bachata.commands()).some(c=>c.type==='evaluate'),'Unmodified Bachata must pass Studio preflight');bachata.free();
for(const newline of ['\n','\r\n','\u2028','\u2029']){
 const continued=new Studio('note("c4 '+String.fromCharCode(92)+newline+' e4").s("sine")');continued.play();assert(JSON.parse(continued.commands()).some(c=>c.type==='evaluate'),'JS line continuation was rejected');continued.free();
 const joined=new Studio('note("c'+String.fromCharCode(92)+newline+'4").s("sine")');joined.play();assert(JSON.parse(joined.commands()).some(c=>c.type==='evaluate'),'Continued token must stay joined');joined.free();
}
const invalid=new Studio('note("c4 '+String.fromCharCode(92)+'\r\n z9").s("sine")');invalid.play();assert(!JSON.parse(invalid.commands()).some(c=>c.type==='evaluate'));
const diagnostic=JSON.parse(invalid.frame(150,15)).cells.slice(-300,-150).map(c=>c[0]).join('');assert.match(diagnostic,/2:2.*not a note: "z9"/);invalid.free();
studio.toggle_zen();assert.equal(screen().zen,true);studio.toggle_zen();assert.equal(screen().zen,false);assert.match(text(),/File.*Edit/);
studio.free();console.log('PASS: real Studio editor, undo, menus, evaluate/stop, visuals and workspace restore');

for(const name of fs.readdirSync(path.resolve(__dirname,'../demos')).filter(name=>name.endsWith('.strudel'))){
 const demo=new Studio(fs.readFileSync(path.resolve(__dirname,'../demos',name),'utf8'));demo.play();
 assert(JSON.parse(demo.commands()).some(command=>command.type==='evaluate'),`Studio rejected demo: ${name}`);demo.free();
}
console.log('PASS: all bundled demos pass Studio preflight');

// Foxy registers inline layout without adding an emitting lane. Only the
// requesting pattern is tagged; all_foxy displays the complete event stream.
const foxySource='const bass=note("c3").s("sine");\n$: bass._foxy({mode:"3d"})\n_all_foxy()\n';
const foxy=new Studio(foxySource);foxy.play();
const foxyEval=JSON.parse(foxy.commands()).find(c=>c.type==='evaluate');assert(foxyEval);
foxy.evaluated(foxyEval.request,foxyEval.revision,foxySource,7);
foxy.transport(true,7,0,.5);
foxy.events(JSON.stringify([{id:42,cycle:0,duration:1,pitch:48,gain:.5,sound:'sine',lane:'#0',ui_visuals:'1',context:[[11,21]]}]),7,0,.5);
const foxyFrame=JSON.parse(foxy.frame(130,80));
assert.equal(foxyFrame.foxy.length,1,'only the 3D request exposes a host surface');
assert.equal(foxyFrame.foxy[0].slot,0);assert.equal(foxyFrame.foxy[0].all,false);
assert(foxyFrame.foxy[0].x>0&&foxyFrame.foxy[0].y>0,'host region must use editor coordinates, not the scratch layer origin');
assert.match(foxyFrame.cells.map(c=>c[0]).join(''),/bass/,'const identity reaches the colored track');
foxy.key('F9',0);let logFrame=JSON.parse(foxy.frame(130,80));
assert.equal(logFrame.foxy.length,1,'3D remains present behind the log');assert.equal(logFrame.foxyInteractive,true,'uncovered 3D area can be selected');assert(logFrame.foxy[0].clips.every(([x,y,w,h])=>w>0&&h>0),'only uncovered fragments are composited');
foxy.key('v',0);logFrame=JSON.parse(foxy.frame(130,80));assert.match(logFrame.cells.map(c=>c[0]).join(''),/log:/);
assert.equal(foxy.source(),foxySource,'log shortcuts must not edit the score');
foxy.key('F9',0);assert.equal(JSON.parse(foxy.frame(130,80)).foxy.length,1,'Foxy surface must resume after closing the log');
assert(foxyFrame.cells.some(c=>/[\u2801-\u28ff]/u.test(c[0])),'2D fox and note geometry must be drawn');
foxy.toggle_zen();foxy.frame(100,35);foxy.free();
console.log('PASS: Foxy inline layout, tagged 3D region, 2D geometry and const identity');
const allFoxSource='$: note("c3").s("sine")\n_all_foxy({mode:"3d",height:12})\n';
const allFox=new Studio(allFoxSource);allFox.play();
const allEval=JSON.parse(allFox.commands()).find(c=>c.type==='evaluate');assert(allEval);
allFox.evaluated(allEval.request,allEval.revision,allFoxSource,8);allFox.transport(true,8,0,.5);
const allFrame=JSON.parse(allFox.frame(100,60));
assert.equal(allFrame.foxy.length,1,'standalone all_foxy must register an inline widget');
assert.equal(allFrame.foxy[0].all,true);assert.equal(allFrame.foxy[0].height,12);
allFox.free();
// Global views have no audio slot. More than 64 must remain independent widgets,
// and a later per-pattern visual must still receive slot zero.
const manySource=Array.from({length:80},()=>`_all_foxy({mode:"3d",height:4})`).join('\n')+'\n$: note("c3").s("sine")._foxy({mode:"3d",height:4})\n';
const many=new Studio(manySource);many.play();const manyEval=JSON.parse(many.commands()).find(c=>c.type==='evaluate');assert(manyEval,'80 global views must pass preflight');
many.evaluated(manyEval.request,manyEval.revision,manySource,9);many.transport(true,9,0,.5);
const manyFrame=JSON.parse(many.frame(100,120));
assert(manyFrame.foxy.length>1,'multiple visible 3D regions were collapsed into one');
assert.equal(new Set(manyFrame.foxy.map(r=>r.id)).size,manyFrame.foxy.length);
assert(manyFrame.foxy.every(r=>r.all&&r.slot===null),'global views must not reserve audio taps');
many.key('End',2);const lastFrame=JSON.parse(many.frame(100,120));
assert(lastFrame.foxy.some(r=>!r.all&&r.slot===0),'global views shifted later pattern tags');
many.free();console.log('PASS: 80 global views, independent visible identities, no audio slot exhaustion, and scrolling virtualization');

const scenes=new Studio('$:note("c4").s("sine")');
scenes.scene_import('First','$:note("d4").s("sine")');scenes.scene_import('Second','$:note("e4").s("sine")');
scenes.scene_select('First');assert.equal(scenes.scene_name(),'First');assert.match(scenes.source(),/d4/);
scenes.key('a',2);scenes.paste('$:note("f4").s("sine")');scenes.scene_select('Second');assert.match(scenes.source(),/e4/);
scenes.scene_select('First');assert.match(scenes.source(),/f4/);scenes.scene_audible('Second');assert(!scenes.commands().includes('evaluate'));scenes.free();
console.log('PASS: browser Studio scene selection preserves independent drafts without launching audio');

const tempoStudio=new Studio('setcpm(120/4)\n$: s("bd")');
const retimed='// @tempo bpm=100 top=3 bottom=4\nsetcpm(100/3)\n$: s("bd")';
tempoStudio.sync_source(retimed,2n,true);assert.equal(tempoStudio.source(),retimed);
tempoStudio.key('a',2);tempoStudio.paste('$: s("hh")');const unsent=tempoStudio.source();
tempoStudio.sync_source('setcpm(90/3)\n$: s("bd")',3n,false);assert.equal(tempoStudio.source(),unsent);tempoStudio.free();
console.log('PASS: external tempo edits follow into clean Studio and preserve unsent drafts');

// A restored Live tab is a runtime mirror; another scene remains an independent draft.
const liveMirror=new Studio('setcpm(120/4)\n$: s("bd")');
liveMirror.scene_import('Other','$: s("hh")');liveMirror.scene_select('Other');
liveMirror.key('a',2);liveMirror.paste('$: s("sd hh")');const otherDraft=liveMirror.source();
const runningCode='// @tempo bpm=95 top=6 bottom=8\nsetcpm(95*8/(4*6))\n$: s("bd")';
liveMirror.sync_live(runningCode,5n,false);assert.equal(liveMirror.scene_name(),'Other');assert.equal(liveMirror.source(),otherDraft);
liveMirror.sync_live(runningCode,5n,true);assert.equal(liveMirror.scene_name(),'live');assert.equal(liveMirror.source(),runningCode);
const restoredLive=new Studio('old startup text',liveMirror.state());restoredLive.sync_live(runningCode.replace('95','105'),5n,true);assert.equal(restoredLive.source(),runningCode.replace('95','105'));restoredLive.free();
liveMirror.scene_select('Other');assert.equal(liveMirror.source(),otherDraft);assert(!liveMirror.commands().includes('evaluate'));liveMirror.free();
console.log('PASS: Live mirrors running source on restore and entry while other scene drafts survive');

const djMaster=new Studio('$: s("bd")');djMaster.set_master_db(-6);assert(Math.abs(djMaster.gain()-10**(-6/20))<.0001);djMaster.set_master_db(-60);assert.equal(djMaster.gain(),0);djMaster.set_master_db(64);assert(Math.abs(djMaster.gain()-10**(64/20))<.1);djMaster.free();
console.log('PASS: DJ master uses the Studio master bus including exact mute and 64 dB boost');

const keyboardScore=new Studio('const bass=note("c2").s("sine");\n$: bass');keyboardScore.frame(80,24);keyboardScore.commands();keyboardScore.key('ArrowDown',0);keyboardScore.key('ArrowRight',0);keyboardScore.key('Enter',2);assert(JSON.parse(keyboardScore.commands()).some(c=>c.type==='evaluate'));keyboardScore.free();
console.log('PASS: overlay arrow names and Ctrl+Enter reach the real Studio evaluator');
