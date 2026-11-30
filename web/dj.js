// Browser DJ transport: two independent Rustel WASM sessions, one AudioContext.

export function scoreBars(source){

  const explicit=source.match(/@dj\s+bars\s*[=:]\s*(\d+)/i)||source.match(/\b(\d+)\s+bars\b/i);

  if(explicit)return Math.max(8,Math.min(4096,Number(explicit[1])));

  const arrangement=source.match(/\barrange\s*\(([^;]*?)\)\s*[;}]/s);

  if(arrangement){const counts=[...arrangement[1].matchAll(/\[\s*(\d+)\s*,/g)];if(counts.length)return counts.reduce((n,m)=>n+Number(m[1]),0);}

  return 96;

}

export function schedule(queue,fade){

  if(!queue.length||queue.length>32||!Number.isFinite(fade)||fade<=0)throw Error('Choose 1–32 songs and a positive overlap');

  const starts=[];let end=0;

  for(const [i,entry] of queue.entries()){if(!Number.isFinite(entry.bars)||entry.bars<fade*2)throw Error('Each song must be at least twice the overlap');starts.push(i?end-fade:0);end=starts[i]+entry.bars;}

  return {starts,total:end};

}

export class WebDj {

  constructor(base,Host,viewer){

    this.base=base;this.Host=Host;this.viewer=viewer;this.tracks=[];this.queue=[];this.fade=8;this.cps=128/240;this.active=false;this.hasSet=false;this.listeners=new Set();this.views=new Set();this.decks=[];this.epoch=0;this.selected=0;this.x=0;this.auto=true;this.status='Choose songs, then Start DJ set';

    const target=base.viewer;

    base.viewer={local_message:(topic,json)=>{if(!this.hasSet){target.local_message(topic,json);this.emit(topic,json);if(topic==='music/snapshot'&&this.viewOpen)this.render();} }};

    this.onOpen=()=>this.openView?this.openView():this.open();window.addEventListener('rustel-dj-open',this.onOpen);
    this.onViewCommand=event=>{Promise.resolve(this.viewCommand(JSON.parse(event.detail))).catch(error=>{this.status=String(error);this.render();});};window.addEventListener('rustel-dj-command',this.onViewCommand);

    this.onCommand=event=>{const command=JSON.parse(event.detail);const deck=this.decks.find(d=>d.host.session===command.session);if(!this.hasSet||!deck)return;

      const operation=async()=>{if(command.transport){const action=command.transport.action;if(action==='play'){if(!this.active)await this.start();}else await this.stop();}else if(command.demo){await this.direct();await this.base.command({...command,session:this.base.session,generation:this.base.generation});return;}else{await deck.host.command(command);return;}this.viewer.local_message('music/response',JSON.stringify({request:command.request,accepted:true,message:''}));};

      operation().catch(error=>this.viewer.local_message('music/response',JSON.stringify({request:command.request,accepted:false,message:String(error)})));

    };window.addEventListener('rustel-command',this.onCommand);

  }

  subscribe(listener){this.listeners.add(listener);return ()=>this.listeners.delete(listener);}

  emit(topic,json){for(const listener of this.listeners)listener(topic,json);}

  async catalogue(){

    if(this.tracks.length)return this.tracks;

    const {demoCatalog,demoSource}=await import('./demo-catalog.js');

    const entries=await demoCatalog();

    this.tracks=await Promise.all(entries.map(async entry=>({name:entry.name.replace(/\.strudel$/,''),score:{format:'javascript',studio:true,source:await demoSource(entry),url:new URL(entry.url||location.href,location.href).href,overrides:{}}})));

    const names=['Bachata seda de medianoche','Bachata cafe y lluvia','Bachata cartas de azahar','Bachata marea de amatista','Salsa patio de mango','Salsa farol de laton','Salsa puerto de coral','Salsa reloj de papel'];

    this.queue=names.map(name=>this.tracks.findIndex(t=>t.name===name)).filter(i=>i>=0).map(track=>({track,bars:scoreBars(this.tracks[track].score.source)}));

    if(!this.queue.length)this.queue=this.tracks.slice(0,8).map((t,track)=>({track,bars:scoreBars(t.score.source)}));

    return this.tracks;

  }

  now(){return this.active?Math.max(0,(this.base.context.currentTime-this.anchor)*this.cps):this.frozen||0;}

  validEntry(deck){return deck?.entry>=0&&!!this.queue[deck.entry]&&Number.isFinite(this.plan?.starts[deck.entry]);}

  get primary(){const deck=this.decks[this.primaryIndex||0];return this.validEntry(deck)?deck:this.decks.find(d=>this.validEntry(d)&&d.snapshot);}

  async start(){

    if(this.active||this.preparing)return;this.preparing=true;this.status='Preparing DJ playback…';this.render();const epoch=++this.epoch;

    try{

      this.base.context ||= new AudioContext({latencyHint:'interactive'});await this.base.context.resume();

      await this.catalogue();this.plan=schedule(this.queue,this.fade);await this.base.enable();await this.base.playback(false);

      for(const deck of this.decks)deck.host.close();this.decks=[];

      this.master?.disconnect();this.master=new GainNode(this.base.context,{gain:this.base.volume*this.masterGain()});this.monitor?.disconnect();this.monitor=new AnalyserNode(this.base.context,{fftSize:1024,smoothingTimeConstant:0});this.master.connect(this.monitor);this.monitor.connect(this.base.context.destination);

      for(let d=0;d<Math.min(2,this.queue.length);d++){

        const deck={entry:-1,snapshot:null};

        deck.host=new this.Host({local_message:(topic,json)=>{

          if(!this.decks.includes(deck))return;

          if(topic==='music/snapshot'){deck.snapshot=typeof json==='string'?JSON.parse(json):json;this.tick();}

          else if(topic==='music/response'){this.viewer.local_message(topic,json);}

          else if(topic==='music/audio'&&this.primary===deck){this.viewer.local_message(topic,json);this.emit(topic,json);}

          else if(topic==='music/status'&&String(json).includes('error')){this.status=String(json);this.render();}

        }},{context:this.base.context,destination:this.master,listenCommands:false,publishClock:true});

        deck.host.session=`dj-deck-web-${d?'B':'A'}`;deck.host.volume=1;this.decks.push(deck);

      }

      this.status='Loading the first two songs…';this.render();

      await Promise.all(this.decks.map((_,i)=>this.prepare(i,i)));

      if(epoch!==this.epoch)throw Error('DJ start cancelled');

      this.anchor=this.base.context.currentTime+.35;this.active=true;this.hasSet=true;this.auto=true;this.frozen=0;this.status='Playing · Auto crossfade';

      for(const deck of this.decks){deck.host.gain.gain.value=0;await deck.host.playback(true,this.anchor+this.plan.starts[deck.entry]/this.cps);}

      this.tick();this.render();

    }catch(error){await this.stop();this.status=String(error);this.render();throw error;}

    finally{this.preparing=false;this.render();}

  }

  async prepare(d,index){

    const deck=this.decks[d],entry=this.queue[index],track=this.tracks[entry.track],epoch=this.epoch;

    deck.entry=-1;deck.snapshot=null;await deck.host.playback(false);

    const score=structuredClone(track.score);score.overrides={...score.overrides,cps:this.cps,start_cycle:0};

    await deck.host.load(score,track.name);await deck.host.enable();

    if(epoch!==this.epoch||this.decks[d]!==deck)return false;

    deck.entry=index;return true;

  }

  async cueNext(){
    if(!this.active||this.preparing)return;
    const current=this.viewState().current,next=current+1;
    if(next>=this.queue.length)return;
    const target=this.plan.starts[next];this.auto=true;
    if(this.now()>=target){this.tick();return;}
    const epoch=++this.epoch;this.frozen=this.now();this.active=false;this.preparing=true;this.status='Cueing next crossfade';this.render();
    try{
      await Promise.all(this.decks.map(deck=>deck.host.playback(false)));
      await Promise.all([current,next].map(async index=>{
        const deck=this.decks[index%2],track=this.tracks[this.queue[index].track];
        const local=target-this.plan.starts[index];
        await deck.host.load({...structuredClone(track.score),overrides:{...track.score.overrides,cps:this.cps,start_cycle:local}},track.name);
        deck.entry=index;
      }));
      if(epoch!==this.epoch)return;
      this.anchor=this.base.context.currentTime+.1-target/this.cps;this.frozen=target;this.active=true;
      await Promise.all(this.decks.map(deck=>deck.host.playback(true,this.anchor+target/this.cps)));
      this.status='Crossfading to next song';this.tick();
    }catch(error){this.active=false;this.status=String(error);throw error;}
    finally{this.preparing=false;this.render();}
  }
  async stop(){

    this.frozen=Math.min(this.now(),this.plan?.total??Infinity);this.active=false;this.epoch++;

    await Promise.all(this.decks.map(d=>d.host.playback(false)));

    this.status='Stopped';this.publish(true);this.render();

  }

  async direct(){await this.stop();this.hasSet=false;for(const deck of this.decks)deck.host.close();this.decks=[];this.master?.disconnect();const reset=JSON.stringify({reset:true});this.viewer.dj_stage?.(reset);this.emit('music/dj-stage',reset);this.base.publish();}

  tick(){

    if(!this.active||this.ticking)return;this.ticking=true;

    try{

      const cycle=this.now();if(cycle>=this.plan.total){this.frozen=this.plan.total;this.stop().catch(e=>this.fail(e));return;}

      const active=this.decks.filter(d=>this.validEntry(d)&&cycle>=this.plan.starts[d.entry]&&cycle<this.plan.starts[d.entry]+this.queue[d.entry].bars);

      if(active.length===2){const next=Math.max(...active.map(d=>d.entry));const progress=Math.min(1,Math.max(0,(cycle-this.plan.starts[next])/this.fade));this.x=this.auto?(next%2?progress:1-progress):this.x;}

      else if(active.length===1)this.x=active[0].entry%2;

      for(const deck of this.decks){

        const i=deck.entry;if(!this.validEntry(deck))continue;

        const sounding=active.includes(deck);let gain=0;

        if(sounding){gain=active.length===2?(i%2===0?Math.cos(this.x*Math.PI/2):Math.sin(this.x*Math.PI/2)):1;const remaining=this.plan.total-cycle;if(remaining<this.fade)gain*=Math.sin(remaining/this.fade*Math.PI/2);}

        deck.gain=gain;deck.host.gain?.gain.setTargetAtTime(gain,this.base.context.currentTime,.015);

        if(cycle>=this.plan.starts[i]+this.queue[i].bars&&!deck.loading){

          const next=i+2;if(next<this.queue.length){deck.loading=true;this.prepare(i%2,next).then(async prepared=>{if(prepared&&this.active)await deck.host.playback(true,this.anchor+this.plan.starts[next]/this.cps);}).catch(e=>this.fail(e)).finally(()=>{deck.loading=false;});}

          else deck.host.playback(false).catch(e=>this.fail(e));

        }

      }

      this.primaryIndex=this.decks.indexOf(active.reduce((a,b)=>(a?.gain||0)>=(b.gain||0)?a:b,null)||this.primary||this.decks[0]);

      this.publish(false);this.renderClock();

    }finally{this.ticking=false;}

  }

  publish(paused){

    const deck=this.primary;if(!this.hasSet||!this.validEntry(deck)||!deck.snapshot)return;

    const snapshot=structuredClone(deck.snapshot),cycle=this.now(),i=deck.entry;

    snapshot.transport={paused,view_cycle:Math.min(this.queue[i].bars,Math.max(0,cycle-this.plan.starts[i]))};snapshot.session_file=`dj-track:${this.queue[i].track}`;snapshot.cycle=snapshot.transport.view_cycle;

    const json=JSON.stringify(snapshot);this.viewer.local_message('music/snapshot',json);this.emit('music/snapshot',json);

    this.viewer.local_message('music/status',`DJ set · ${paused?'Stopped':'Playing'} · ${snapshot.demo}`);this.emit('music/status',`DJ set · ${paused?'Stopped':'Playing'} · ${snapshot.demo}`);

    const layers=this.decks.filter(d=>this.validEntry(d)&&d.snapshot).map(d=>({index:d.entry,title:this.tracks[this.queue[d.entry].track].name,start:this.plan.starts[d.entry],end:this.plan.starts[d.entry]+this.queue[d.entry].bars,gain:d.gain||0,snapshot:d.snapshot}));

    const packet=JSON.stringify({cycle,cps:this.cps,paused,primary:snapshot.session,layers});this.viewer.dj_stage?.(packet);this.emit("music/dj-stage",packet);

  }

  fail(error){this.status=String(error);this.base.log(this.status,'error');this.stop().finally(()=>{this.status=String(error);this.render();});}

  async apply(name,source){

    let track=this.tracks.findIndex(t=>t.name===name.replace(/\.strudel$/,''));

    if(track<0){if(this.tracks.length>=32)throw Error('A DJ set supports 32 scenes');track=this.tracks.length;this.tracks.push({name:name.replace(/\.strudel$/,''),score:{format:'javascript',studio:true,source,url:location.href,overrides:{}}});}

    const existing=this.decks.find(d=>this.validEntry(d)&&this.queue[d.entry].track===track&&this.now()>=this.plan.starts[d.entry]&&this.now()<this.plan.starts[d.entry]+this.queue[d.entry].bars);

    if(existing){const cycle=this.now()-this.plan.starts[existing.entry];const score={...this.tracks[track].score,source,overrides:{cps:this.cps,start_cycle:cycle}};await existing.host.load(score,name);await existing.host.playback(true);this.tracks[track].score.source=source;return existing.host.generation;}

    const validator=new this.Host({local_message(){}},{context:this.base.context,listenCommands:false});

    validator.sampleRate=this.base.context.sampleRate||48000;

    try{await validator.load({...this.tracks[track].score,source,overrides:{cps:this.cps}},name);}finally{validator.close();}

    const copy=this.queue.map(e=>({...e})),cycle=this.now();let last=copy.findLastIndex((e,i)=>this.plan.starts[i]<=cycle);last=Math.max(0,last);

    const bars=Math.max(this.fade*2,Math.ceil(cycle-this.plan.starts[last])+this.fade);

    copy[last].bars=bars;copy.splice(last+1,0,{track,bars:Math.max(this.fade*2,scoreBars(source))});

    this.tracks[track].score.source=source;this.updateQueue(copy.slice(0,32),true);this.status=`Scheduled ${name} after the current overlap`;this.render();return this.primary?.host.generation||1;

  }

  updateQueue(queue,launch=false){

    const next=schedule(queue,this.fade),cycle=this.now();

    if(this.active){for(let i=0;i<this.queue.length;i++){if(this.plan.starts[i]>cycle+this.fade)break;if(JSON.stringify(this.queue[i])!==JSON.stringify(queue[i])&&!(launch&&i===this.plan.starts.findLastIndex(start=>start<=cycle)&&queue[i]?.track===this.queue[i].track))throw Error('Keep playing and cued songs unchanged');}}

    const old=this.queue;this.queue=queue.map(e=>({...e}));this.plan=next;

    if(this.active)for(const [d,deck] of this.decks.entries()){const i=deck.entry;if(i>=0&&cycle<next.starts[i]&&old[i]?.track!==queue[i]?.track&&!deck.loading){deck.loading=true;this.prepare(d,i).then(prepared=>{if(prepared&&this.active)return deck.host.playback(true,this.anchor+next.starts[i]/this.cps);}).catch(e=>this.fail(e)).finally(()=>{deck.loading=false;});}}

    this.render();

  }

  attachStudio(studio,onSelect){this.studio=studio;if(this.masterDb!=null)studio.set_master_db?.(this.masterDb);this.onSelect=onSelect;if(this.pendingSelection!=null){const track=this.pendingSelection;this.pendingSelection=null;queueMicrotask(()=>this.select(track).catch(e=>this.fail(e)));}return ()=>{if(this.studio===studio){this.studio=null;this.onSelect=null;}};}

  async select(track){this.selected=track;if(this.onSelect){await this.onSelect(this.tracks[track]);}else{this.pendingSelection=track;this.openStudio?.();}this.closeView();if(this.onSelect)await this.openStudio?.();this.render();}

  mount(root=document.body){

    const button=document.createElement('button');button.textContent='DJ';button.style.cssText='position:fixed;right:16px;top:12px;z-index:2000;padding:8px 16px;color:white;background:#184c8e;border:1px solid #5891cf;border-radius:6px';button.onclick=()=>this.openView?this.openView():this.open();root.append(button);return button;

  }

  masterGain(){const studio=window.rustelStudio;if(studio?.gain)return studio.gain();const db=this.masterDb??0;return db<=-60?0:10**(db/20);}
  setMaster(db){
    if(!Number.isFinite(db))throw Error('Invalid master gain');this.masterDb=Math.max(-60,Math.min(64,db));
    window.rustelStudio?.set_master_db?.(this.masterDb);
    const value=this.base.volume*this.masterGain(),time=this.base.context?.currentTime||0;
    for(const node of [this.master,this.base.gain]){if(node?.gain){node.gain.cancelScheduledValues?.(time);if(node.gain.setValueAtTime)node.gain.setValueAtTime(value,time);else node.gain.value=value;}}
  }
  async playSong(index,immediate){
    const entry=this.queue[index];if(!entry)throw Error('Unknown queue song');
    if(immediate||!this.active){const next=this.queue.slice(index).map(e=>({...e}));await this.stop();await this.base.playback(false);this.queue=next;this.plan=null;this.frozen=0;await this.start();}
    else{const track=this.tracks[entry.track];this.auto=true;await this.apply(track.name,track.score.source);}
  }
  async open(){await this.catalogue();this.viewOpen=true;this.render();}
  closeView(){this.viewOpen=false;this.render();}
  viewState(){
    const cycle=this.now(),plan=this.plan||(!this.queue.length?null:schedule(this.queue,this.fade));
    let current=plan?this.queue.findIndex((e,i)=>cycle<plan.starts[i]+e.bars):0;if(current<0)current=Math.max(0,this.queue.length-1);
    const protectedCount=this.active&&plan?Math.max(current+1,plan.starts.filter(start=>start<=cycle+8).length):0;
    const decks=[0,1].map(deck=>{const i=current%2===deck?current:current+1,e=this.queue[i];if(!e||!plan)return {title:'End of queue',status:'Empty',elapsed:0,length:0,gain:0};const start=plan.starts[i];return {title:this.tracks[e.track].name,status:!this.active?'Ready':cycle<start?'Cued':i===current?'Playing':'Mixing in',elapsed:Math.max(0,Math.min(e.bars,cycle-start))/this.cps,length:e.bars/this.cps,gain:this.decks[deck]?.gain||0};});
    const playing=this.hasSet?this.active:!!this.base.playing;
    const playingTitle=this.hasSet?(this.active?this.decks.filter(d=>d.gain>0.01).map(d=>d.snapshot?.demo||this.tracks[this.queue[d.entry]?.track]?.name||'').filter(Boolean).join(' + '):this.primary?.snapshot?.demo||''):(this.base.demo||'');
    const gain=this.masterGain();
    const analyser=this.hasSet?this.monitor:this.base.analyser;
    const samples=new Float32Array(512);if(playing)analyser?.getFloatTimeDomainData(samples);
    if(!this.hasSet){const level=this.base.gain?.gain.value??1;for(let i=0;i<samples.length;i++)samples[i]*=level;}
    const peak=samples.reduce((peak,v)=>Math.max(peak,Math.abs(v)),0);
    return {scope:Array.from(samples),peak,audio_live:playing&&!!analyser,playing,playing_title:playingTitle,master_db:gain<=0?-60:20*Math.log10(gain),open:!!this.viewOpen,active:this.active,busy:!!this.preparing||this.decks.some(d=>d.loading),auto:this.auto,x:this.x,cps:this.cps,cycle,total:plan?.total||0,fade:this.fade,protected:protectedCount,current,
      catalogue:this.tracks.map((t,track)=>({track,title:t.name,bars:scoreBars(t.score.source)})),queue:this.queue.map((e,i)=>({...e,title:this.tracks[e.track].name,start:plan?.starts[i]||0})),decks,status:this.status};
  }
  render(){this.viewer.local_message('music/dj-view',JSON.stringify(this.viewState()));}
  renderClock(){this.render();}
  async viewCommand(c){
    const index=c.index;
    switch(c.action){
      case 'stage':this.closeView();await this.openStage?.();break;
      case 'studio':this.closeView();await this.openStudio?.();break;
      case 'start':await this.start();break;
      case 'stop':await this.stop();await this.base.playback(false);this.base.publish();break;
      case 'play_song':await this.playSong(c.index,c.immediate);break;
      case 'master':this.setMaster(c.db);break;
      case 'next':await this.cueNext();break;
      case 'auto':this.auto=true;break;
      case 'mix':if(!Number.isFinite(c.value))throw Error('Invalid crossfader');this.auto=false;this.x=Math.max(0,Math.min(1,c.value));break;
      case 'fade':if(this.active)throw Error('Stop before changing overlap');schedule(this.queue,c.bars);this.fade=c.bars;break;
      case 'add':{const t=this.tracks[c.track];if(!t)throw Error('Unknown song');this.updateQueue([...this.queue,{track:c.track,bars:scoreBars(t.score.source)}]);break;}
      case 'edit':if(!this.tracks[c.track])throw Error('Unknown song');await this.select(c.track);break;
      case 'edit_deck':{const i=this.decks[c.deck]?.entry;if(i==null||i<0)throw Error('Deck is not loaded');await this.select(this.queue[i].track);break;}
      case 'remove':case 'move':case 'length':{const q=this.queue.map(e=>({...e}));if(!Number.isInteger(index)||!q[index])throw Error('Unknown queue entry');if(c.action==='remove')q.splice(index,1);if(c.action==='move'){const next=index+c.delta;if(!Number.isInteger(next)||!q[next])throw Error('Invalid queue move');[q[index],q[next]]=[q[next],q[index]];}if(c.action==='length')q[index].bars=Math.min(4096,Math.max(1,q[index].bars+c.delta));this.updateQueue(q);break;}
      case 'open_scores':{const input=document.createElement('input');input.type='file';input.multiple=true;input.accept='.strudel,.js';input.onchange=async()=>{try{for(const file of input.files)await this.importScore(file.name,await file.text());this.render();}catch(error){this.status=String(error);this.render();}};input.click();break;}
      case 'add_draft':{const studio=window.rustelStudio;if(!studio){await this.openStudio?.();break;}await this.importScore(studio.scene_name(),studio.source());break;}
      default:throw Error('Unknown DJ control');
    }this.render();
  }
  async importScore(name,source){
    name=name.replace(/\.strudel$/i,'');if(source.length>512*1024)throw Error('Score exceeds 512 KiB');let track=this.tracks.findIndex(t=>t.name===name&&t.score.source===source);
    if(track<0){if(this.tracks.length>=64)throw Error('DJ catalogue is full');track=this.tracks.length;this.tracks.push({name,score:{format:'javascript',studio:true,source,url:location.href,overrides:{}}});}this.updateQueue([...this.queue,{track,bars:scoreBars(source)}]);
  }
  close(){this.stop().catch(()=>{});for(const d of this.decks)d.host.close();this.master?.disconnect();this.monitor?.disconnect();window.removeEventListener('rustel-dj-open',this.onOpen);window.removeEventListener('rustel-dj-command',this.onViewCommand);window.removeEventListener('rustel-command',this.onCommand);}

}
