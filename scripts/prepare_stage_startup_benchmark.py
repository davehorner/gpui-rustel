"""Wrap a built Rustel WASM package with an audio-free real-stage benchmark.

Usage: python scripts/prepare_stage_startup_benchmark.py BUILD_DIRECTORY
Run the renderer's scripts/benchmark-web-startup.mjs against two wrapped builds.
This replaces only index.html in the supplied generated build directory.
"""
from pathlib import Path
import re
import sys

root = Path(sys.argv[1]).resolve()
index = root / "index.html"
version = re.search(r"viewerVersion:\s*['\"]([a-f0-9]+)", index.read_text(encoding="utf-8"))[1]
page = r'''<!doctype html><meta charset="utf-8"><title>Rustel Nightshade startup benchmark</title>
<style>body{background:#08111c;color:white;font:16px system-ui}canvas{width:640px;height:360px}</style>
<div id="boot">Preparing Rustel's Nightshade stage</div><canvas></canvas>
<script type="module">
import init,* as runtime from './pkg/__VERSION__/gpui_rustel.js';
const emit=(stage,message,extra={})=>dispatchEvent(new CustomEvent('nightshade-stage',{detail:{stage,message,...extra}}));
const begin=performance.now();
try {
  await init();const wasmMs=performance.now()-begin;
  emit('starting','Creating the real Rustel Foxy renderer');
  const renderer=await runtime.create_foxy_renderer();
  const constructedMs=performance.now()-begin;
  const source='const lead=note("c4 e4 g4"); $: lead;';
  renderer.snapshot(JSON.stringify({version:1,session:'startup-benchmark',generation:1,cycle:0.1,cps:0.5,source,
    transport:{paused:true,view_cycle:0.1},
    lanes:[{id:'#0',label:'Lead',source,line:1,transpose:0}],
    events:[0,1,2].map((n)=>({id:n,lane:'#0',cycle:n*0.5,duration:0.4,original_pitch:60+n*4,pitch:60+n*4,sound:'sine',gain:1,context:[[17,19]]}))}));
  renderer.start(JSON.stringify({id:'startup',all:true,width:640,height:360}));
  let frame;const deadline=performance.now()+60000;
  while(!(frame=renderer.take())) {
    if(performance.now()>deadline)throw Error('Rustel first frame timed out');
    await new Promise(resolve=>setTimeout(resolve,0));
  }
  const canvas=document.querySelector('canvas');canvas.width=frame.width;canvas.height=frame.height;
  canvas.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(frame.pixels),frame.width,frame.height),0,0);
  const completedMs=performance.now()-begin;
  // Compare actual completed frames, not just a successful constructor.
  let hash=2166136261;for(const byte of frame.pixels)hash=Math.imul(hash^byte,16777619)>>>0;
  const colors=new Set();for(let i=0;i<frame.pixels.length;i+=4)colors.add(`${frame.pixels[i]},${frame.pixels[i+1]},${frame.pixels[i+2]}`);
  if(colors.size<8)throw Error('Expected a rendered music stage');
  document.querySelector('#boot').hidden=true;
  emit('ready','Rustel Foxy frame complete',{wasmMs,constructedMs,completedMs,pixelHash:hash.toString(16),colors:colors.size});
  globalThis.__rustelStartupRenderer=renderer;
} catch(error) {emit('error',String(error?.stack||error));}
</script>'''
index.write_text(page.replace("__VERSION__", version), encoding="utf-8", newline="\n")
print(f"Prepared {index}")
