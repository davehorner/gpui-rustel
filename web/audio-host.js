// Keep source highlights attached to the unchanged code after transport-only edits.
export function tempoContextMap(before,after){
  if(before===after)return range=>range;
  const encoder=new TextEncoder(),a=encoder.encode(before),b=encoder.encode(after);
  let prefix=0,suffix=0;while(prefix<Math.min(a.length,b.length)&&a[prefix]===b[prefix])prefix++;
  while(suffix<Math.min(a.length,b.length)-prefix&&a[a.length-1-suffix]===b[b.length-1-suffix])suffix++;
  const lines=text=>{let offset=0;return text.split(/(?<=\n)/).map(text=>{const row={text,from:offset,to:offset+encoder.encode(text).length};offset=row.to;return row;});};
  const oldLines=lines(before),newLines=lines(after),matches=[];let cursor=0;
  for(const row of oldLines){const at=newLines.findIndex((line,i)=>i>=cursor&&line.text===row.text);if(at>=0){matches.push({...row,shift:newLines[at].from-row.from});cursor=at+1;}}
  return ([from,to])=>{
    if(to<=prefix)return [from,to];
    if(from>=a.length-suffix)return [from+b.length-a.length,to+b.length-a.length];
    const row=matches.find(line=>line.from<=from&&line.to>=to);return row?[from+row.shift,to+row.shift]:null;
  };
}
// Browser-owned Rustel: real Rust/WASM scheduling and DSP, never a JS oscillator fallback.
export class LocalAudioHost {
  constructor(viewer,options={}){
    this.sharedOutput=options.context!=null;this.context=options.context;this.destination=options.destination;this.listenCommands=options.listenCommands!==false;this.publishClock=options.publishClock===true;
    this.demos={};
    this.consoleMessages=[];this.consoleListeners=new Set();
    this.viewer=viewer;this.session=`browser-${crypto.randomUUID()}`;this.generation=0;this.loadSequence=0;this.progress=null;this.frame=0;this.playing=false;this.events=[];this.sequence=0;this.error=null;this.starting=false;this.sampleRate=48000;this.loading=null;this.volume=0.25;this.transportRequests=new Map();this.tempoRequests=new Map();this.tempoSegments=[];this.transportEpoch=0;this.audioInit=null;this.initializingAudio=false;
    this.assetVersion=new URL(import.meta.url).searchParams.get('v')||'dev';
    this.sourceRequests=new Map();this.sourceRevision=0;this.sourceUpdating=false;
    const workerUrl=new URL('./audio-worker.js',import.meta.url);workerUrl.searchParams.set('v',this.assetVersion);
    this.worker=new Worker(workerUrl,{type:'module'});
    this.ready=new Promise((resolve,reject)=>{this.workerReady=resolve;this.workerFailure=reject;});
    this.worker.onmessage=({data})=>this.receive(data);
    this.worker.onerror=event=>this.failure(event.message);
    this.onCommand=event=>{const command=JSON.parse(event.detail);if(command.session===this.session)this.command(command).catch(error=>this.response(command.request,false,String(error)));};
    if(this.listenCommands)window.addEventListener('rustel-command',this.onCommand);
  }
  log(message,level='info'){
    message=String(message).slice(0,4096);
    if(this.consoleMessages.at(-1)?.message===message)return;
    const entry={message,level,time:Date.now()};this.consoleMessages.push(entry);
    if(this.consoleMessages.length>200)this.consoleMessages.shift();
    for(const listener of this.consoleListeners)listener(entry);
  }
  async start(){
    const response=await fetch('./audio-demos.json');if(!response.ok)throw Error('Browser demos could not load');
    this.demos=await response.json();
    const manifest=await fetch('./javascript-demos.json').then(r=>r.json());
    for(const entry of manifest){
      const url=new URL(entry.url,location.href).href,response=await fetch(url);if(!response.ok)throw Error(`Could not load ${entry.name}`);
      const bytes=await response.arrayBuffer(),digest=await crypto.subtle.digest('SHA-256',bytes);
      const hash=Array.from(new Uint8Array(digest),v=>v.toString(16).padStart(2,'0')).join('');if(hash!==entry.sha256)throw Error(`Demo source changed: ${entry.name}`);
      this.demos[entry.name]={format:'javascript',source:new TextDecoder().decode(bytes),url,overrides:{},catalogueHash:entry.sha256};
      try{const saved=JSON.parse(localStorage.getItem(`rustel-tempo-score:${url}`)||'null');if(saved?.catalogueHash===entry.sha256&&typeof saved.source==='string')Object.assign(this.demos[entry.name],{source:saved.source,overrides:{tempo:saved.tempo,cps:saved.tempo.bpm*saved.tempo.bottom/(240*saved.tempo.top)}});}catch{}
    }
    this.demo=new URLSearchParams(location.search).has('mini')?Object.keys(this.demos)[0]:'Bachata bruma de canela.strudel';
    this.timer=setInterval(()=>this.publish(),66);
    this.publish();
    await this.load(structuredClone(this.demos[this.demo]),this.demo);
    this.tryAutoplay();
  }
  message(topic,value){if(topic==='music/status')this.log(value);this.viewer.local_message(topic,typeof value==='string'?value:JSON.stringify(value));}
  response(request,accepted,message=''){if(request)this.message('music/response',{request,accepted,message});}
  failure(message){this.error=String(message);this.playing=false;this.node?.port.postMessage({kind:'play',playing:false});this.message('music/status',`Browser audio error: ${message}`);this.cancelLoad(message);this.workerFailure?.(Error(message));}
  async receive(data){
    if(data.kind==='source-result'){
      const pending=this.sourceRequests.get(data.request);if(!pending)return;
      clearTimeout(pending.timer);this.sourceRequests.delete(data.request);
      if(data.error||data.generation!==this.generation)pending.reject(Error(data.error||'Stale line acknowledgement'));
      else pending.resolve(data);return;
    }
    if(data.kind==='tempo-result'){
      const pending=this.tempoRequests.get(data.request);if(!pending)return;
      clearTimeout(pending.timer);this.tempoRequests.delete(data.request);
      if(data.error||data.generation!==this.generation)pending.reject(Error(data.error||'Stale tempo acknowledgement'));
      else pending.resolve(data);return;
    }

    if(data.kind==='log'&&data.generation===this.generation)this.log(data.message);
    if(data.kind==='error'||data.kind==='asset-error')this.log(data.message,'error');
    if(data.kind==='loaded')this.log('Loaded '+(this.loading?.demo||'score'));
    if(data.kind==='ready')this.workerReady();
    if(data.kind==='progress'){this.progress=data.message;this.message('music/status',data.message);}
    if(data.kind==='asset-error')this.error=data.message;
    if(data.kind==='decode'){
      try{
        if(!this.decoder||this.decoder.sampleRate!==data.sampleRate)this.decoder=new OfflineAudioContext(2,1,data.sampleRate);
        const buffer=await this.decoder.decodeAudioData(data.bytes),channels=Math.min(2,buffer.numberOfChannels);
        if(buffer.length*channels*4>32*1024*1024)throw Error('Decoded sample exceeds 32 MiB');
        const pcm=new Float32Array(buffer.length*channels);for(let c=0;c<channels;c++){const values=buffer.getChannelData(c);for(let i=0;i<buffer.length;i++)pcm[i*channels+c]=values[i];}
        this.worker.postMessage({kind:'decoded',request:data.request,pcm,channels,sampleRate:buffer.sampleRate},[pcm.buffer]);
      }catch(error){this.worker.postMessage({kind:'decoded',request:data.request,error:String(error)});}return;
    }
    if(data.kind==='loaded'&&this.loading?.generation===data.generation){
      const load=this.loading;clearTimeout(load.timer);this.loading=null;this.progress=null;this.generation=data.generation;this.score=load.score;this.demo=load.demo;this.frame=0;this.events=[];this.visuals=[];this.stereo=null;this.error=null;this.metadata=data.metadata;this.graphSource=load.score.source||'';this.mapTempoContext=range=>range;this.tempoSegments=[{frame:0,cycle:load.score.overrides?.start_cycle||0,cps:data.metadata?.cps||load.score.bpm*load.score.bottom/(240*load.score.top)}];this.preparedSampleRate=load.sampleRate;this.preloadedForAudio=!this.node;
      this.node?.port.postMessage({kind:'reset',generation:this.generation});this.node?.port.postMessage({kind:'play',playing:this.playing});
      this.publish();load.resolve();
    }
    if(data.kind==='events'&&data.generation===this.generation){this.visuals=data.visuals||[];this.events.push(...data.events.map(event=>({...event,context:(event.context||[]).map(this.mapTempoContext||((range)=>range)).filter(Boolean)})));if(this.events.length>2048)this.events.splice(0,this.events.length-2048);}
    if(data.kind==='error'&&data.generation!==this.generation&&data.generation!==this.loading?.generation)return;
    if(data.kind==='error'){if(this.loading?.generation===data.generation){const load=this.loading;clearTimeout(load.timer);this.loading=null;this.progress=null;load.reject(Error(data.message));}else this.failure(data.message);}
  }
  async load(score,demo){
    await this.ready;if(this.loading||this.sourceUpdating)throw Error('A score update is already loading');
    return new Promise((resolve,reject)=>{
      const generation=++this.loadSequence;
      const timer=setTimeout(()=>this.cancelLoad('Score/sample loading timed out after 60 seconds'),60000);
      this.loading={generation,score,demo,resolve,reject,timer,sampleRate:this.sampleRate};this.progress='Preparing score and samples…';
      this.worker.postMessage({kind:'load',generation,score,sampleRate:this.sampleRate});
    });
  }
  cancelLoad(reason='Score load cancelled'){
    if(!this.loading)return;const load=this.loading;clearTimeout(load.timer);this.loading=null;this.progress=null;
    this.worker.postMessage({kind:'cancel-load'});load.reject(Error(reason));
  }
  tryAutoplay(){
    const epoch=this.transportEpoch;
    this.enable().then(async()=>{
      if(epoch===this.transportEpoch){await this.playback(true);this.publish();}
    }).catch(error=>{
      if(epoch===this.transportEpoch&&error?.name!=='NotAllowedError')this.failure(String(error));
    });
  }
  async enable(){
    if(!this.context)this.context=new AudioContext({latencyHint:'interactive'});
    // Resume immediately in the Play gesture; also unlocks a pending autoplay attempt.
    await this.context.resume();
    if(!this.audioInit){
      this.initializingAudio=true;
      this.audioInit=this.initializeAudio().catch(async error=>{
        await this.playback(false).catch(()=>{});
        this.node?.disconnect();this.node?.port.close();this.analyser?.disconnect();this.gain?.disconnect();
        this.node=null;this.analyser=null;this.gain=null;this.audioInit=null;throw error;
      }).finally(()=>{this.initializingAudio=false;});
    }
    await this.audioInit;
  }
  async initializeAudio(){
    await this.context.audioWorklet.addModule(new URL(`./audio-worklet.js?v=${encodeURIComponent(this.assetVersion)}`,import.meta.url));
    this.sampleRate=this.context.sampleRate;
    const reuse=this.preloadedForAudio&&this.preparedSampleRate===this.sampleRate;
    this.preloadedForAudio=false;
    this.node=new AudioWorkletNode(this.context,'rustel-pcm',{numberOfInputs:0,numberOfOutputs:1,outputChannelCount:[2]});
    this.node.onprocessorerror=()=>this.failure('Audio worklet stopped');
    const pipe=new MessageChannel();
    this.worker.postMessage({kind:'channel',port:pipe.port1},[pipe.port1]);
    this.node.port.postMessage({kind:'channel',port:pipe.port2},[pipe.port2]);
    this.node.port.onmessage=({data})=>{
      if(data.kind==='transport-ack'){const pending=this.transportRequests.get(data.request);if(pending){clearTimeout(pending.timer);this.transportRequests.delete(data.request);if(data.generation===this.generation)this.frame=data.frame;pending.resolve();}}
      if(data.kind==='clock'&&data.generation===this.generation){this.frame=data.frame;this.stereo=data;this.underruns=data.underruns;if(this.publishClock)this.publish();}
    };
    this.analyser=new AnalyserNode(this.context,{fftSize:1024,smoothingTimeConstant:0.6});
    this.gain=new GainNode(this.context,{gain:this.volume});this.node.connect(this.analyser);this.analyser.connect(this.gain);this.gain.connect(this.destination||this.context.destination);
    // Reuse the graph and sample banks prepared at startup when the device rate
    // matches. Building a second complete score here doubles peak sample memory.
    if(reuse)this.node.port.postMessage({kind:'reset',generation:this.generation});
    else await this.load(structuredClone(this.score),this.demo);
  }
  async playback(playing,atTime){
    this.playing=playing;if(!this.node)return;
    const request=crypto.randomUUID();return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{this.transportRequests.delete(request);reject(Error('Audio transport acknowledgement timed out'));},2000);
      this.transportRequests.set(request,{resolve,reject,timer});this.node.port.postMessage({kind:'play',playing,request,atFrame:atTime==null?undefined:Math.round(atTime*this.sampleRate)});
    });
  }
  cpsAtFrame(frame=this.frame){return (this.tempoSegments.findLast(s=>s.frame<=frame)||this.tempoSegments[0])?.cps||this.metadata?.cps||.5;}
  cycleAtFrame(frame=this.frame){
    const segment=this.tempoSegments.findLast(s=>s.frame<=frame)||this.tempoSegments[0];
    return segment?segment.cycle+(frame-segment.frame)/this.sampleRate*segment.cps:frame/this.sampleRate*(this.metadata?.cps||.5);
  }
  async retime(score,cps){
    const request=crypto.randomUUID();
    const result=await new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{this.tempoRequests.delete(request);reject(Error('Tempo acknowledgement timed out'));},5000);
      this.tempoRequests.set(request,{resolve,reject,timer});
      this.worker.postMessage({kind:'tempo',request,generation:this.generation,cps});
    });
    this.tempoSegments.push({frame:result.frame,cycle:result.cycle,cps});
    // Past segments are useful only until playback consumes the buffered frontier.
    while(this.tempoSegments.length>1&&this.tempoSegments[1].frame<=this.frame)this.tempoSegments.shift();
    const previousMap=tempoContextMap(this.score.source||'',score.source||'');
    this.events=this.events.map(event=>({...event,context:(event.context||[]).map(previousMap).filter(Boolean)}));
    this.mapTempoContext=tempoContextMap(this.graphSource||'',score.source||'');
    this.score=score;if(this.metadata)this.metadata.cps=cps;
  }
  async updateSource(source){
    await this.ready;
    if(this.loading||this.starting||this.sourceUpdating||this.score?.format!=='javascript')throw Error('Play a JavaScript score before running one line');
    if(typeof source!=='string'||new TextEncoder().encode(source).length>512*1024)throw Error('Updated score exceeds 512 KiB');
    const baseSource=this.score.source,request=crypto.randomUUID();this.sourceUpdating=true;
    try{
      const result=await new Promise((resolve,reject)=>{
        const timer=setTimeout(()=>{this.worker.postMessage({kind:'cancel-source-update'});this.sourceRequests.delete(request);reject(Error('Line update timed out'));},30000);
        this.sourceRequests.set(request,{resolve,reject,timer});
        this.worker.postMessage({kind:'source-update',request,generation:this.generation,baseSource:this.graphSource||baseSource,source,cycle:this.cycleAtFrame(),sampleRate:this.sampleRate});
      });
      const map=tempoContextMap(baseSource,source);
      this.events=this.events.map(event=>({...event,context:(event.context||[]).map(map).filter(Boolean)}));
      this.score={...this.score,source};this.metadata=result.metadata;this.graphSource=source;this.mapTempoContext=range=>range;this.sourceRevision++;
      this.publish();return this.generation;
    }finally{this.sourceUpdating=false;}
  }
  cancelSourceUpdate(){
    if(!this.sourceUpdating)return;
    this.worker.postMessage({kind:'cancel-source-update'});
    for(const request of this.sourceRequests.values()){clearTimeout(request.timer);request.reject(Error('Line update cancelled'));}
    this.sourceRequests.clear();this.sourceUpdating=false;
  }
  async command(command){
    if(command.session!==this.session||command.generation!==this.generation)throw Error('Stale browser score generation');
    const action=command.transport?.action;
    if(this.loading||this.starting||this.sourceUpdating){if(action==='stop'){this.cancelLoad();this.cancelSourceUpdate();}else if(action!=='pause'&&!(action==='play'&&this.initializingAudio&&!this.starting))throw Error('Browser audio is loading');}
    if(command.transport){
      const action=command.transport.action;
      if(action==='play'){const epoch=++this.transportEpoch;this.starting=true;try{if(!this.score)await this.load(structuredClone(this.demos[this.demo]),this.demo);await this.enable();if(epoch!==this.transportEpoch)throw Error('Play cancelled');await this.playback(true);}finally{this.starting=false;}}
      else if(action==='pause'){this.transportEpoch++;await this.playback(false);}
      else if(action==='stop'){this.transportEpoch++;await this.playback(false);if(this.initializingAudio)await this.audioInit.catch(()=>{});if(this.score)await this.load(structuredClone(this.score),this.demo);}
      else throw Error('Browser audio does not implement seek');
    }else if(command.demo){
      if(!Object.hasOwn(this.demos,command.demo))throw Error('Unknown browser demo');
      await this.load(structuredClone(this.demos[command.demo]),command.demo);
    }else{
      const score=structuredClone(this.score);
      if(command.tempo){if(score.format==='javascript'){score.overrides.tempo=command.tempo;score.overrides.cps=command.tempo.bpm*command.tempo.bottom/(240*command.tempo.top);if(typeof command.source_update==='string')score.source=command.source_update;}else Object.assign(score,{bpm:command.tempo.bpm,top:command.tempo.top,bottom:command.tempo.bottom});}
      else{
        const index=Number(command.lane?.replace(/^#/,''));
        const lanes=score.format==='javascript'?this.metadata.lanes:score.lanes;
        if(!Number.isInteger(index)||!lanes[index])throw Error('Unknown browser lane');
        if(score.format==='javascript'){if(command.solo!=null)score.overrides.solo=command.solo?index:null;else{score.overrides.transpose||={};score.overrides.transpose[index]=command.semitones;}}
        else if(command.solo!=null)score.solo=command.solo?index:null;
        else score.lanes[index].transpose=command.semitones;
      }
      if(command.tempo)await this.retime(score,command.tempo.bpm*command.tempo.bottom/(240*command.tempo.top));
      else await this.load(score,this.demo);
      if(command.tempo&&score.format==='javascript'&&typeof command.source_update==='string'){
        if(this.demos[this.demo])this.demos[this.demo]={...this.demos[this.demo],source:score.source,overrides:score.overrides};
        try{localStorage.setItem(`rustel-tempo-score:${score.url}`,JSON.stringify({catalogueHash:score.catalogueHash,source:score.source,tempo:command.tempo}));}catch(error){this.log(`Could not save browser tempo: ${error}`,'error');}
      }
    }
    this.publish();this.response(command.request,true);
  }
  publish(){
    if(!this.score){
      if(!this.demos)return;
      this.message('music/snapshot',{version:1,session:this.session,generation:this.generation,cycle:0,cps:0.5,demo:this.demo,demos:Object.keys(this.demos),source:this.demos[this.demo]?.source||'',tempo:{bpm:120,top:4,bottom:4},transport:{paused:true,view_cycle:0},solo_lane:null,lanes:[],events:[],capabilities:{backend:'browser-js-wasm',pause:true,seek:false,stereo:true,named_parts:false,control_maps:false,demo:true,restart:false}});
      this.message('music/status',this.error?`Browser audio error: ${this.error} · press Play to retry`:this.progress||'Preparing score and samples…');return;
    }
    const javascript=this.score.format==='javascript',meta=this.metadata;
    const cps=this.cpsAtFrame(),cycle=this.cycleAtFrame();
    this.events=this.events.filter(event=>event.cycle+event.duration>=cycle-2);
    const tempo=javascript?(this.score.overrides.tempo||{bpm:cps*240,top:4,bottom:4}):{bpm:this.score.bpm,top:this.score.top,bottom:this.score.bottom};
    const solo=javascript?this.score.overrides.solo:this.score.solo;
    this.message('music/snapshot',{
      version:1,session:this.session,generation:this.generation,cycle,cps,demo:this.demo,demos:Object.keys(this.demos),
      source:javascript?this.score.source:JSON.stringify(this.score,null,2),tempo,transport:{paused:!this.playing,view_cycle:cycle},solo_lane:solo==null?null:`#${solo}`,
      lanes:javascript?meta.lanes:this.score.lanes.map((lane,index)=>({id:`#${index}`,label:lane.label,line:0,transpose:lane.transpose||0})),events:this.events,
      capabilities:{backend:javascript?'browser-js-wasm':'browser-wasm',pause:true,seek:false,stereo:true,named_parts:false,control_maps:false,demo:true,restart:false}
    });
    this.message('music/status',this.error?`Browser audio error: ${this.error}`:this.progress|| (this.playing?`Browser audio · Rustel WASM · ${this.sampleRate} Hz`:'Browser audio · press Play to enable sound'));
    if(this.analyser&&this.stereo){
      const scope=new Float32Array(512),spectrum=new Float32Array(512);this.analyser.getFloatTimeDomainData(scope);this.analyser.getFloatFrequencyData(spectrum);
      this.message('music/audio',{version:1,session:this.session,generation:this.generation,sequence:++this.sequence,stream_id:1,epoch:this.generation,end_frame:this.frame,sample_rate:this.sampleRate,device_time:this.frame/this.sampleRate,scope:Array.from(scope),spectrum:Array.from(spectrum,v=>Number.isFinite(v)?v:-120),sides:Array.from(this.stereo.left,(left,i)=>[left,this.stereo.right[i]])});
    }
  }
  close(){for(const requests of [this.tempoRequests,this.sourceRequests]){for(const request of requests.values()){clearTimeout(request.timer);request.reject(Error('Audio host closed'));}requests.clear();}this.transportEpoch++;clearInterval(this.timer);window.removeEventListener('rustel-command',this.onCommand);this.worker.terminate();this.node?.disconnect();if(!this.sharedOutput)this.context?.close();}
}
