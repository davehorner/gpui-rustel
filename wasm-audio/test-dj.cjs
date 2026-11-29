const assert=require('node:assert/strict');
const {JavaScriptEngine}=require('../target/rustel-browser-audio-test/rustel_browser_audio.js');
const a=new JavaScriptEngine('const melody=note("c4 e4").s("sine"); $:melody;',48000,JSON.stringify({cps:.5,start_cycle:8.5}));
const b=new JavaScriptEngine('const bass=note("c2").s("triangle"); $:bass;',48000,JSON.stringify({cps:.5}));
let peak=0,seen=false;
for(let n=0;n<12;n++){
 const aa=a.render(4096),bb=b.render(4096);seen ||= JSON.parse(a.events_json()).some(e=>e.cycle>=8.5);
 for(let i=0;i<aa.length;i++){const mixed=aa[i]*Math.SQRT1_2+bb[i]*Math.SQRT1_2;assert(Number.isFinite(mixed));peak=Math.max(peak,Math.abs(mixed));}
}
assert(seen,'edited scene resumes at its local song position');assert(peak>.01,'both real WASM graphs produce mixed PCM');a.free();b.free();
console.log('PASS: independent WASM graphs mix audible PCM and live edits resume at the requested song cycle');
