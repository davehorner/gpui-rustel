// Real Chrome/WebGPU first-frame measurements; no third-party Node dependencies.
import {createServer} from 'node:http';
import {readFile, mkdir, writeFile} from 'node:fs/promises';
import {resolve, extname, sep} from 'node:path';
import {spawn} from 'node:child_process';
import {setTimeout as sleep} from 'node:timers/promises';

const [before, after = before, count = '4', output = 'target/wasm-startup-results', mode] = process.argv.slice(2);
if (!before) throw Error('Usage: node scripts/benchmark-web-startup.mjs BEFORE_DIR AFTER_DIR [PAIRS] [OUTPUT_DIR]');
const roots = {before: resolve(before), after: resolve(after)};
const queries={before:['full-before','full-both'].includes(mode)?'?materials=full':process.env.BEFORE_QUERY||'',after:mode==='full-both'?'?materials=full':mode==='compact-after'?'?materials=compact':process.env.AFTER_QUERY||''};
if(mode==='gpu-error-regression')queries.before=queries.after='gpu-error-test.html';
if(mode==='pipeline-eager-before'){queries.before='?materials=full&pipelines=eager&materialLoads=copy';queries.after='?materials=full&pipelines=deferred&materialLoads=copy';}
const out = resolve(output); await mkdir(out, {recursive:true});
const server = createServer(async (request, response) => {
  try {
    const [label, ...parts] = new URL(request.url, 'http://localhost').pathname.split('/').filter(Boolean);
    const root = roots[label]; if (!root) throw Error('unknown build');
    const file = resolve(root, parts.length ? decodeURIComponent(parts.join('/')) : 'index.html');
    if (!file.startsWith(root + sep)) throw Error('outside build');
    response.setHeader('Content-Type', {'.wasm':'application/wasm','.js':'text/javascript','.html':'text/html','.png':'image/png'}[extname(file)] || 'application/octet-stream');
    response.end(await readFile(file));
  } catch { response.writeHead(404); response.end(); }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const profile = resolve('target/wasm-startup-chrome-' + Date.now());
await mkdir(profile, {recursive:true});
const chrome = spawn(process.env.CHROME_BINARY || 'C:/Program Files/Google/Chrome/Application/chrome.exe',
  ['--headless=new','--enable-unsafe-webgpu','--no-first-run','--no-default-browser-check',
   '--remote-debugging-port=0','--window-size=1280,800','--user-data-dir=' + profile,'about:blank'],
  {windowsHide:true, stdio:['ignore','ignore','pipe']});
let chromeLog = ''; chrome.stderr.on('data', data => chromeLog += data);
let socket;
try {
  let port;
  for (let i=0; i<100; i++) {
    try { port = Number((await readFile(resolve(profile,'DevToolsActivePort'),'utf8')).split('\n')[0]); break; } catch { await sleep(100); }
  }
  if (!port) throw Error('Chrome did not start: ' + chromeLog);
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  socket = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve,reject) => {socket.onopen=resolve; socket.onerror=reject;});
  let id=0; const pending=new Map();
  socket.onmessage=event=>{const message=JSON.parse(event.data);if(message.id){const waiter=pending.get(message.id);if(waiter){pending.delete(message.id);message.error?waiter.reject(Error(JSON.stringify(message.error))):waiter.resolve(message.result);}}};
  const send=(method,params={},sessionId)=>new Promise((resolve,reject)=>{const next=++id;pending.set(next,{resolve,reject});socket.send(JSON.stringify({id:next,method,params,...(sessionId?{sessionId}:{})}));});
  const gpu = await send("SystemInfo.getInfo");
  const rows=[];
  for(let index=0;index<=Number(count);index++) {
    for(const label of index%2 ? ['after','before'] : ['before','after']) {
      const {targetId}=await send('Target.createTarget',{url:'about:blank'});
      const {sessionId}=await send('Target.attachToTarget',{targetId,flatten:true});
      await send('Page.enable',{},sessionId);
      await send('Page.addScriptToEvaluateOnNewDocument',{source:`
        globalThis.__startupBenchmark={stages:[],errors:[]};
        localStorage.removeItem('Nightshade-startup');
        addEventListener('nightshade-stage',e=>{
          const s=globalThis.__startupBenchmark;
          s.stages.push({ms:performance.now(),...e.detail});
          if(e.detail.stage==='ready')s.readyMs=performance.now();
          if(e.detail.stage==='error')s.errors.push(e.detail.message);
        });
        addEventListener('error',e=>globalThis.__startupBenchmark.errors.push(String(e.message)));
        addEventListener('unhandledrejection',e=>globalThis.__startupBenchmark.errors.push(String(e.reason)));
      `},sessionId);
      await send('Page.navigate',{url:`http://127.0.0.1:${server.address().port}/${label}/${queries[label]}`},sessionId);
      let result;
      const deadline=Date.now()+120000;
      while(Date.now()<deadline) {
        await sleep(100);
        const value=await send('Runtime.evaluate',{expression:'globalThis.__startupBenchmark',returnByValue:true},sessionId);
        result=value.result?.value;
        if(result?.errors?.length)throw Error(JSON.stringify({label,index,...result}));
        if(result?.readyMs)break;
      }
      if(!result?.readyMs)throw Error('First frame timed out: '+JSON.stringify(result));
      const details=await send('Runtime.evaluate',{expression:`({bootHidden:document.querySelector('#boot').hidden,canvas:!!document.querySelector('canvas'),resources:performance.getEntriesByType('resource').filter(r=>r.name.endsWith('.wasm')).map(r=>({duration:r.duration,bytes:r.encodedBodySize}))})`,returnByValue:true},sessionId);
      const row={label,index,warmup:index===0,...result,...details.result.value}; rows.push(row);
      await writeFile(resolve(out,'results.json'),JSON.stringify({browser:version,gpu,rows},null,2));
      console.log(JSON.stringify({label,index,readyMs:row.readyMs,bootHidden:row.bootHidden,canvas:row.canvas}));
      if(index===Number(count)) {
        const shot=await send('Page.captureScreenshot',{format:'png'},sessionId);
        await writeFile(resolve(out,label+'.png'),Buffer.from(shot.data,'base64'));
      }
      await send('Target.closeTarget',{targetId});
    }
  }
  const summary={};
  for(const label of ['before','after']) {
    const times=rows.filter(r=>r.label===label&&!r.warmup).map(r=>r.readyMs).sort((a,b)=>a-b);
    if(!times.length) continue;
    summary[label]={medianMs:(times[Math.floor((times.length-1)/2)]+times[Math.floor(times.length/2)])/2,minMs:times[0],maxMs:times.at(-1)};
  }
  await writeFile(resolve(out,'summary.json'),JSON.stringify(summary,null,2)); console.log(summary);
  await send('Browser.close');
} finally {
  socket?.close(); chrome.kill(); server.close();
  await writeFile(resolve(out,'chrome.log'),chromeLog);
}
