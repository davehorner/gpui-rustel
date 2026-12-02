// Real upstream Ratatui Studio, rendered locally from its WASM cell buffer.
export async function startStudio(audioVersion,studioVersion,options={}){
  const {demoCatalog,demoSource,demoWorkspace,selectDemo,resolveDemo,DEFAULT_DEMO}=await import(`./demo-catalog.js?v=${studioVersion}`);
  document.title='Rustel Studio';
  const boot=document.querySelector('#boot');
  const fail=error=>{boot.hidden=false;boot.textContent=`Rustel Studio: ${error?.stack||error}`;};
  try {
    boot.textContent='Loading Rustel Studio…';
    const wasm=await import(`./studio/${studioVersion}/rustel_browser_studio.js`);await wasm.default();
    const saved=localStorage.getItem('rustel-studio-file:browser/live.strudel')||localStorage.getItem('rustel-studio-draft-v1');
    const catalogue=demoCatalog();
    const defaultSource=async()=>{const entry=resolveDemo(await catalogue,DEFAULT_DEMO);if(!entry)throw Error(`Default demo missing: ${DEFAULT_DEMO}`);return demoSource(entry);};
    const parentDj=options.shell?.dj||null;
    const source=(parentDj?.active?parentDj.primary?.host.score?.source:parentDj?.base.score?.source)||saved||await defaultSource();
    let studio=new wasm.Studio(source,localStorage.getItem('rustel-studio-workspace-v1')||undefined);window.rustelStudio=studio;
    function revealJump(){
    const jumpText=sessionStorage.getItem('rustel-studio-jump-v1');
    if(jumpText){
      const jump=JSON.parse(jumpText);
      if(typeof jump.source==='string' && new TextEncoder().encode(jump.source).length<=512*1024){
        const next=new wasm.Studio(jump.source,demoWorkspace(studio.state(),{name:jump.name||'Stage source.strudel'},jump.source,true));
        next.goto_source_range(jump.from,jump.to);studio.free();studio=next;window.rustelStudio=next;
      }
      sessionStorage.removeItem('rustel-studio-jump-v1');
    }
    }
    const style=document.createElement('style');style.textContent=`#studio[hidden]{display:none}#studio{position:fixed;inset:0;display:flex;flex-direction:column;background:#101216}#studio header{display:flex;gap:8px;align-items:center;padding:7px;background:#18202d;font:13px system-ui;flex-wrap:wrap}#studio select{max-width:220px;color:#e8efff;background:#29384c;border:1px solid #52647d;border-radius:5px;padding:7px}#studio button{color:#e8efff;background:#29384c;border:1px solid #52647d;border-radius:5px;padding:7px 12px}#studio #play{background:#1465db;border-color:#4389ef}#studio canvas{flex:1;min-height:0;width:100%;touch-action:none}#studio-status{margin-left:auto;color:#b3c5dd}#studio-input{position:absolute;left:0;bottom:0;width:1px;height:1px;opacity:.01;border:0;padding:0;font-size:16px}`;document.head.append(style);
    const root=document.createElement('main');root.id='studio';root.innerHTML='<header><strong>Rustel Studio</strong><select id="studio-demo" aria-label="Demo score" disabled><option>Loading demos…</option></select><button id="load-demo" disabled>Load demo</button><button id="play">Play</button><button id="stop">Stop</button><button id="keyboard">Keyboard</button><button id="paste">Paste</button><button id="open">Open</button><button id="save">Download</button><button id="fullscreen">Fullscreen</button><button id="zen" aria-pressed="false">Zen</button><button id="reset">Reset Studio</button><span id="studio-status">Preparing audio…</span></header><canvas aria-label="Rustel Studio editor" tabindex="0"></canvas><textarea id="studio-input" aria-label="Studio text input" autocapitalize="off" autocomplete="off" spellcheck="false"></textarea><input type="file" id="studio-file" accept=".strudel,.js,.txt" hidden>';
    document.body.append(root);const canvas=root.querySelector('canvas'),ctx=canvas.getContext('2d'),input=root.querySelector('textarea'),status=root.querySelector('#studio-status');
    const {LocalAudioHost,tempoContextMap}=await import(`./audio-host.js?v=${audioVersion}`);
    const {createFoxyViews}=await import(`./foxy-views.js?v=${studioVersion}`);
    const foxy=createFoxyViews(root,canvas,{createRenderer:()=>options.shell.renderer()});
    let linkedDemoError=null;
    const inherited=parentDj;
    let audio=inherited?.base||new LocalAudioHost(options.shell?.viewer||{local_message(topic,value){if(topic==='music/status')status.textContent=linkedDemoError||String(value);if(topic==='music/snapshot')foxy.snapshot(typeof value==='string'?value:JSON.stringify(value));}});if(!inherited)audio.tryAutoplay=()=>{};window.rustelStudioAudio=audio;
    const {WebDj}=await import(`./dj.js?v=${audioVersion}`);
    const dj=inherited||new WebDj(audio,LocalAudioHost,options.shell?.viewer||{local_message(topic,json){if(topic==='music/snapshot')foxy.snapshot(json);}});window.rustelDJ=dj;options.shell?.adopt(audio,dj);
    const djButton=dj.mount(root.querySelector('header'));djButton.style.position='static';
    const unsubscribe=dj.subscribe((topic,json)=>{if(topic==='music/snapshot')foxy.snapshot(json);if(topic==='music/status')status.textContent=String(json);});
    const detach=dj.attachStudio(studio,async track=>{studio.scene_import(track.name,track.score.source);studio.scene_select(track.name);dirty=true;lastFrame='';paint();});
    const stageButton=document.createElement('button');stageButton.textContent='Stage';stageButton.onclick=()=>options.shell.showStage().catch(report);root.querySelector('header').prepend(stageButton);
    let startupAudioError=null;if(!inherited){audio.demos={Studio:{format:'javascript',studio:true,source,url:location.href,overrides:{}}};audio.demo='Studio';}
    if(!inherited)audio.demos.Studio.source=studio.source();const running=inherited?Promise.resolve():audio.load(audio.demos.Studio,'Studio').catch(error=>{startupAudioError=error;status.textContent=String(error);});let timer=null,resetting=false,pending=Promise.resolve(),dirty=true,lastRunningIdentity=null,lastSource=source,lastState='',lastFrame='',width=80,height=30,cw=8.4,ch=18;
    const report=error=>{status.textContent=String(error);console.error(error);};
    function resize(){const rect=canvas.getBoundingClientRect(),dpr=devicePixelRatio||1;canvas.width=Math.round(rect.width*dpr);canvas.height=Math.round(rect.height*dpr);ctx.setTransform(dpr,0,0,dpr,0,0);ctx.font='14px ui-monospace,Consolas,monospace';ctx.textBaseline='top';cw=ctx.measureText('M').width;ch=18;width=Math.max(20,Math.min(300,Math.floor(rect.width/cw)));height=Math.max(10,Math.min(120,Math.floor(rect.height/ch)));dirty=true;lastFrame='';}
    new ResizeObserver(resize).observe(canvas);const fit=()=>{root.style.height=`${window.visualViewport?.height||innerHeight}px`;};window.visualViewport?.addEventListener('resize',fit);fit();resize();
    function paint(){
      const json=studio.frame(width,height);if(json===lastFrame)return;
      lastFrame=json;const frame=JSON.parse(json);foxy.update(frame.foxy||[],cw,ch,frame.foxyInteractive!==false);
      const zen=root.querySelector('#zen');zen.textContent=frame.zen?'Exit Zen':'Zen';zen.setAttribute('aria-pressed',String(frame.zen));
      ctx.globalAlpha=1;ctx.clearRect(0,0,canvas.width,canvas.height);
      // Paint all backgrounds first: a wide Unicode glyph spans its next cell.
      for(let i=0;i<frame.cells.length;i++){
        const [,fg,bg,flags]=frame.cells[i];
        ctx.fillStyle=flags&64?(fg||'#abb2bf'):(bg||'#101216');
        ctx.fillRect(i%frame.width*cw,Math.floor(i/frame.width)*ch,Math.ceil(cw),ch);
      }
      for(let i=0;i<frame.cells.length;i++){
        const [text,fg,bg,flags]=frame.cells[i],x=i%frame.width*cw,y=Math.floor(i/frame.width)*ch;
        if(flags&128)continue;
        ctx.fillStyle=flags&64?(bg||'#101216'):(fg||'#abb2bf');
        ctx.globalAlpha=flags&2?.65:1;
        ctx.font=`${flags&4?'italic ':''}${flags&1?'bold ':''}14px ui-monospace,Consolas,monospace`;
        if(text.trim())ctx.fillText(text,x,y+1);
        if(flags&8)ctx.fillRect(x,y+ch-2,cw,1);
        if(flags&256)ctx.fillRect(x,y+ch*.55,cw,1);
      }
      ctx.globalAlpha=1;
      if(frame.cursor){ctx.fillStyle='#e7eef9';ctx.fillRect(frame.cursor[0]*cw,frame.cursor[1]*ch,2,ch);}
    }
    const mods=e=>(e.shiftKey?1:0)|(e.ctrlKey?2:0)|(e.altKey?4:0)|(e.metaKey?8:0);
    const event=fn=>{try{fn();dirty=true;dispatch();}catch(e){report(e);}};
    let systemClipboardEvent=false;
    const pasteText=text=>{if(!text)return;if(new TextEncoder().encode(text).length>256*1024){report('Pasted text exceeds 256 KiB');return;}event(()=>studio.paste(text));};
    async function pasteClipboard(){
      try{if(!navigator.clipboard?.readText)throw Error('Clipboard read unavailable');const text=await navigator.clipboard.readText();studio.clipboard_status(text?'':'Clipboard is empty');pasteText(text);}
      catch(error){input.focus({preventScroll:true});const message='Use Ctrl+V, Command+V, or your keyboard’s Paste action';studio.clipboard_status(message);status.textContent=message;dirty=true;}
    }
    root.querySelector('#paste').onclick=pasteClipboard;
    const {mountStudioContextMenu}=await import(`./studio-context-menu.js?v=${studioVersion}`);
    const contextMenu=mountStudioContextMenu(root,{
      targets:[canvas,input],copy:()=>event(()=>studio.key('c',2)),paste:pasteClipboard,
      evaluate:()=>event(()=>studio.key('Enter',2)),runLine:runCurrentLine,focus:()=>canvas.focus({preventScroll:true})
    });
    let partialDraft=false;
    function runCurrentLine(){
      pending=pending.then(async()=>{
        await running;
        const name=studio.scene_name();
        const deck=dj.active?dj.decks.find(d=>d.entry>=0&&dj.tracks[dj.queue[d.entry].track].name===name):null;
        const target=dj.active?deck?.host:audio;
        if(!target?.playing||target.score?.format!=='javascript')throw Error('Play this scene before using Run line');
        const proposal=JSON.parse(studio.line_update(target.score.source));
        await target.updateSource(proposal.source);
        if(deck)dj.tracks[dj.queue[deck.entry].track].score.source=proposal.source;
        studio.sync_source(proposal.source,BigInt(target.generation),false);
        partialDraft=studio.source()!==proposal.source;
        const primary=dj.active?dj.primary?.host:audio;
        if(primary?.score)lastRunningIdentity=JSON.stringify([primary.session,primary.generation,primary.score.source]);
        status.textContent=`Line ${proposal.line} applied · other parts continue`;dirty=true;lastFrame='';
      }).catch(error=>{studio.clipboard_status(String(error));dirty=true;report(error);});
    }
    function dispatch(){for(const command of JSON.parse(studio.commands())){
      if(command.type==='clipboard-read'){pasteClipboard();continue;}
      if(command.type==='clipboard-write'){if(!systemClipboardEvent)navigator.clipboard?.writeText(command.text).catch(report);continue;}
if(command.type==='evaluate'){audio.context ||= new AudioContext({latencyHint:'interactive'});audio.context.resume().catch(report);}pending=pending.then(async()=>{
      await running;
      if(command.type==='evaluate'){
        try{let generation;if(dj.active){generation=await dj.apply(studio.scene_name(),command.source);}else{await dj.direct();await audio.load({format:'javascript',studio:true,source:command.source,url:location.href,overrides:{}},'Studio');await audio.enable();await audio.playback(true);generation=audio.generation;}studio.evaluated(command.request,command.revision,command.source,generation,undefined);status.textContent=dj.active?'Scene applied in DJ set':'Playing';}
        catch(error){studio.evaluated(command.request,command.revision,command.source,audio.generation,String(error));report(error);}
      }else if(command.type==='stop'){if(dj.active)await dj.stop();else await audio.playback(false);status.textContent='Stopped';}
      else if(command.type==='orbit-gain'||command.type==='slider'){const target=dj.active?dj.primary?.host:audio;if(target)target.worker.postMessage({kind:'studio-control',generation:target.generation,control:command});}
      else if(command.type==='unsupported'){report(command.message);}
      dirty=true;
    }).catch(report);}}
    const demoSelect=root.querySelector('#studio-demo'),loadDemo=root.querySelector('#load-demo');
    let demos=[];
    catalogue.then(async entries=>{
      demos=entries;await dj.catalogue();if(inherited?.active&&dj.primary){const track=dj.tracks[dj.queue[dj.primary.entry].track];studio.scene_import(track.name,track.score.source);studio.scene_select(track.name);}demoSelect.replaceChildren(...entries.map(entry=>{const option=document.createElement('option');option.value=entry.name;option.textContent=entry.name;return option;}));demoSelect.disabled=false;loadDemo.disabled=false;
      const requested=new URLSearchParams(location.search).get('demo');
      if(requested!==null&&!inherited?.base.score){
        const entry=resolveDemo(entries,requested);
        if(!entry){linkedDemoError=`Unknown demo: ${requested}. Choose a score from the demo list.`;report(linkedDemoError);return;}
        demoSelect.value=entry.name;await openDemo(entry,true);
      }else if(inherited?.base.demo&&resolveDemo(entries,inherited.base.demo)){
        demoSelect.value=resolveDemo(entries,inherited.base.demo).name;
      }else if(studio.source()===await defaultSource()){
        demoSelect.value=DEFAULT_DEMO;
      }
    }).catch(error=>{demoSelect.replaceChildren(new Option('Demos unavailable',''));report(error);});
    async function openDemo(entry,reuse=false,play=false){
      loadDemo.disabled=true;
      try{
        if(!entry)throw Error('Select a demo');
        const text=await demoSource(entry);await pending;
        selectDemo(studio,entry,text);
        linkedDemoError=null;
        lastFrame='';lastState='';lastSource=text;dirty=true;
        localStorage.setItem('rustel-studio-workspace-v1',studio.state());
        localStorage.setItem('rustel-studio-file:browser/live.strudel',text);
        const url=new URL(location.href);url.searchParams.delete('sudio');url.searchParams.set('studio','');url.searchParams.set('demo',entry.name);history.replaceState(null,'',url);
        paint();status.textContent=`Loaded ${entry.name}`;
        if(play){event(()=>studio.play());await pending;}
      }catch(error){if(reuse)linkedDemoError=String(error);report(error);}finally{loadDemo.disabled=false;}
    }
    loadDemo.onclick=()=>{
      // Unlock audio in the click gesture, before fetching the selected demo.
      audio.context ||= new AudioContext({latencyHint:'interactive'});
      audio.context.resume().catch(report);
      return openDemo(demos.find(entry=>entry.name===demoSelect.value),false,true);
    };
    root.querySelector('#play').onclick=()=>{audio.context ||= new AudioContext({latencyHint:'interactive'});audio.context.resume().catch(report);event(()=>studio.play());};
    root.querySelector('#reset').onclick=async()=>{
      if(resetting||!window.confirm('Reset Studio? This replaces all scores with the starter score and restores the default layout.'))return;
      const button=root.querySelector('#reset');button.disabled=true;
      try{
        const starter=await defaultSource();
        // Stop saving the old workspace before clearing Studio's own data.
        resetting=true;clearInterval(timer);
        const keys=Array.from({length:localStorage.length},(_,i)=>localStorage.key(i));
        for(const key of keys)if(key?.startsWith('rustel-studio-file:')||key==='rustel-studio-workspace-v1'||key==='rustel-studio-draft-v1')localStorage.removeItem(key);
        localStorage.setItem('rustel-studio-file:browser/live.strudel',starter);
        const url=new URL(location.href);url.searchParams.delete('demo');url.searchParams.delete('sudio');url.searchParams.set('studio','');history.replaceState(null,'',url);
        if(!inherited){dj.close();audio.close();}location.reload();
      }catch(error){resetting=false;button.disabled=false;report(error);}
    };
    root.querySelector('#zen').onclick=()=>event(()=>studio.toggle_zen());
    root.querySelector('#stop').onclick=()=>event(()=>studio.stop());
    const {mountStudioKeys}=await import(`./studio-keys.js?v=${studioVersion}`);
    const navigationKeys=mountStudioKeys(root,root.querySelector('#keyboard'),{
      press:(key,bits)=>event(()=>studio.key(key,bits)),
      showKeyboard:()=>{if(matchMedia('(pointer: coarse)').matches)input.focus({preventScroll:true});else canvas.focus({preventScroll:true});},
      hideKeyboard:()=>{input.blur();canvas.focus({preventScroll:true});}
    });
    root.querySelector('#fullscreen').onclick=()=>document.fullscreenElement?document.exitFullscreen():root.requestFullscreen();
    root.querySelector('#save').onclick=()=>{const url=URL.createObjectURL(new Blob([studio.source()],{type:'text/plain'})),a=document.createElement('a');a.href=url;a.download='studio.strudel';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);};
    root.querySelector('#open').onclick=()=>root.querySelector('#studio-file').click();
    root.querySelector('#studio-file').onchange=async e=>{const file=e.target.files[0];if(!file)return;if(file.size>256*1024){report('Score exceeds 256 KiB');return;}const text=await file.text();event(()=>{studio.key('a',2);studio.paste(text);});};
    function keyboard(e){if(e.isComposing||e.key==='Unidentified'||e.key==='Process')return;if(e.key==='Enter'&&e.altKey&&!e.ctrlKey&&!e.metaKey){e.preventDefault();runCurrentLine();return;}if((e.ctrlKey||e.metaKey)&&['c','x','v'].includes(e.key.toLowerCase()))return;if(e.key.length===1&&!e.ctrlKey&&!e.metaKey&&!e.altKey)return;e.preventDefault();event(()=>studio.key(e.key,mods(e)));}
    input.addEventListener('keydown',keyboard);canvas.addEventListener('keydown',e=>{if(e.key.length===1&&!e.ctrlKey&&!e.metaKey&&!e.altKey){e.preventDefault();event(()=>studio.paste(e.key));}else keyboard(e);});
    input.addEventListener('beforeinput',e=>{if(e.isComposing)return;const key={deleteContentBackward:'Backspace',deleteContentForward:'Delete',insertLineBreak:'Enter',insertParagraph:'Enter'}[e.inputType];if(key){e.preventDefault();event(()=>studio.key(key,0));}else if(e.inputType==='historyUndo'||e.inputType==='historyRedo'){e.preventDefault();event(()=>studio.key(e.inputType==='historyUndo'?'z':'y',2));}});
    input.addEventListener('input',e=>{if(e.isComposing)return;const value=input.value;input.value='';if(value)event(()=>studio.paste(value));});
    input.addEventListener('compositionend',()=>{const value=input.value;input.value='';if(value)event(()=>studio.paste(value));});
    for(const type of ['copy','cut'])root.addEventListener(type,e=>{
      e.preventDefault();e.stopPropagation();systemClipboardEvent=true;
      try{event(()=>studio.key(type==='copy'?'c':'x',2));e.clipboardData?.setData('text/plain',studio.clipboard());}finally{systemClipboardEvent=false;}
    },true);
    root.addEventListener('paste',e=>{e.preventDefault();e.stopPropagation();pasteText(e.clipboardData?.getData('text/plain')||'');},true);
    let dragging=false;const point=e=>{const r=canvas.getBoundingClientRect();return [Math.max(0,Math.min(width-1,Math.floor((e.clientX-r.left)/cw))),Math.max(0,Math.min(height-1,Math.floor((e.clientY-r.top)/ch)))];};
    canvas.onpointerdown=e=>{if(e.button!==0)return;contextMenu.close();e.preventDefault();canvas.focus();if(e.pointerType==='mouse')input.focus({preventScroll:true});canvas.setPointerCapture(e.pointerId);dragging=true;event(()=>studio.mouse('down',...point(e),mods(e)));};
    canvas.onpointermove=e=>{if(dragging)event(()=>studio.mouse('drag',...point(e),mods(e)));};
    canvas.onpointerup=e=>{if(!dragging)return;dragging=false;event(()=>studio.mouse('up',...point(e),mods(e)));};canvas.onpointercancel=canvas.onpointerup;
    canvas.onwheel=e=>{e.preventDefault();event(()=>studio.mouse(e.deltaY<0?'scroll-up':'scroll-down',...point(e),mods(e)));};
    boot.hidden=true;paint();
    await running.catch(report);
    foxy.enable();
    if(!audio.error&&!startupAudioError&&!linkedDemoError)status.textContent='Ready · Play evaluates the score';
    function syncRunningSource(select=false){
      const runtime=dj.active?dj.primary?.host:audio;
      const text=runtime?.score?.source;if(typeof text!=='string')return;
      const identity=JSON.stringify([runtime.session,runtime.generation,text]);
      if(partialDraft&&identity===lastRunningIdentity&&studio.source()!==text)return;
      if(select||identity!==lastRunningIdentity){
        if(!select&&studio.source()===text){
          studio.sync_source(text,BigInt(runtime.generation),false);
          studio.scene_audible(studio.scene_name());
        }else studio.sync_live(text,BigInt(runtime.generation),select);
        partialDraft=false;
        lastRunningIdentity=identity;lastFrame='';dirty=true;
      }
    }
    let contextSource='',contextDraft='',mapEditorContext=range=>range;
    function editorEvents(events,runtime){
      const source=runtime.score?.source||'',draft=studio.source();
      if(source!==contextSource||draft!==contextDraft){contextSource=source;contextDraft=draft;mapEditorContext=tempoContextMap(source,draft);}
      return events.map(event=>({...event,context:(event.context||[]).map(mapEditorContext).filter(Boolean)}));
    }
    let audioSequence=0,eventGeneration=0,lastEvent=0,lastIdlePaint=0;timer=setInterval(()=>{try{const live=dj.active?(dj.decks.find(d=>d.entry>=0&&dj.tracks[dj.queue[d.entry].track].name===studio.scene_name())||dj.primary)?.host||audio:audio;if(!dj.hasSet)audio.publish();if(`${live.session}:${live.generation}`!==eventGeneration){eventGeneration=`${live.session}:${live.generation}`;lastEvent=0;}const events=live.events.filter(e=>e.id>=lastEvent);if(events.length){lastEvent=Math.max(...events.map(e=>e.id))+1;studio.events(JSON.stringify(editorEvents(events,live)),live.generation,live.frame/live.sampleRate,live.cpsAtFrame());}if(live.analyser&&audio.playing){const samples=new Float32Array(4096);live.analyser.fftSize=4096;live.analyser.getFloatTimeDomainData(samples);studio.audio(JSON.stringify({master:Array.from(samples),visuals:live.visuals||[]}),live.generation,++audioSequence,live.frame/live.sampleRate,live.sampleRate);}studio.transport(dj.active||(!dj.hasSet&&audio.playing),live.generation,live.cycleAtFrame(),live.cpsAtFrame());dispatch();const state=studio.state();if(state!==lastState){lastState=state;localStorage.setItem('rustel-studio-workspace-v1',state);}if(dj.active&&dj.master){dj.master.gain.value=audio.volume*studio.gain();if(dj.primary)studio.scene_audible(dj.tracks[dj.queue[dj.primary.entry].track].name);}else if(audio.gain)audio.gain.gain.value=audio.volume*studio.gain();syncRunningSource();const next=studio.source();if(next!==lastSource){lastSource=next;localStorage.setItem('rustel-studio-file:browser/live.strudel',next);dirty=true;}if(!root.hidden&&(dirty||audio.playing||Date.now()-lastIdlePaint>250)){paint();dirty=false;lastIdlePaint=Date.now();}}catch(e){report(e);}},100);
    window.addEventListener('pagehide',()=>{clearInterval(timer);contextMenu.dispose();unsubscribe();detach();studio.free();},{once:true});
    return {root,show(){syncRunningSource();revealJump();root.hidden=false;lastFrame='';dirty=true;resize();paint();canvas.focus({preventScroll:true});},hide(){contextMenu.close();navigationKeys.stop();root.hidden=true;foxy.update([],cw,ch,false);}};
  }catch(error){fail(error);throw error;}
}
