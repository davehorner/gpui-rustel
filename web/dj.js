// Browser DJ transport: two independent Rustel WASM sessions, one AudioContext.
export function scoreBars(source){
  const explicit=source.match(/@dj\s+bars\s*[=:]\s*(\d+)/i)||source.match(/\b(\d+)\s+bars\b/i);
  if(explicit)return Math.max(8,Math.min(4096,Number(explicit[1])));
  const arrangement=source.match(/\barrange\s*\(([^;]*?)\)\s*[;}]/s);
  if(arrangement){const counts=[...arrangement[1].matchAll(/\[\s*(\d+)\s*,/g)];if(counts.length)return counts.reduce((n,m)=>n+Number(m[1]),0);}
  return 96;
}
export function schedule(queue,fade){
  if(!queue.length||queue.length>32||!Number.isFinite(fade)||fade<=0)throw Error('Choose 1â€“32 songs and a positive overlap');
  const starts=[];let end=0;
  for(const [i,entry] of queue.entries()){if(!Number.isFinite(entry.bars)||entry.bars<fade*2)throw Error('Each song must be at least twice the overlap');starts.push(i?end-fade:0);end=starts[i]+entry.bars;}
  return {starts,total:end};
}
export class WebDj {
  constructor(base,Host,viewer){
    this.base=base;this.Host=Host;this.viewer=viewer;this.tracks=[];this.queue=[];this.fade=8;this.cps=128/240;this.active=false;this.hasSet=false;this.listeners=new Set();this.views=new Set();this.decks=[];this.epoch=0;this.selected=0;this.x=0;this.auto=true;this.status='Choose songs, then Start DJ set';
    const target=base.viewer;
    base.viewer={local_message:(topic,json)=>{if(!this.hasSet){target.local_message(topic,json);this.emit(topic,json);} }};
    this.onOpen=()=>this.open();window.addEventListener('rustel-dj-open',this.onOpen);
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
  get primary(){return this.decks[this.primaryIndex||0];}
  async start(){
    if(this.active||this.preparing)return;this.preparing=true;this.status='Preparing DJ playback…';this.render();const epoch=++this.epoch;
    try{
      this.base.context ||= new AudioContext({latencyHint:'interactive'});await this.base.context.resume();
      await this.catalogue();this.plan=schedule(this.queue,this.fade);await this.base.enable();await this.base.playback(false);
      for(const deck of this.decks)deck.host.close();this.decks=[];
      this.master?.disconnect();this.master=new GainNode(this.base.context,{gain:this.base.volume});this.master.connect(this.base.context.destination);
      for(let d=0;d<Math.min(2,this.queue.length);d++){
        const deck={entry:-1,snapshot:null};
        deck.host=new this.Host({local_message:(topic,json)=>{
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
      this.anchor=this.base.context.currentTime+.35;this.active=true;this.hasSet=true;this.auto=true;this.frozen=0;this.status='Playing Â· Auto crossfade';
      for(const deck of this.decks){deck.host.gain.gain.value=0;await deck.host.playback(true,this.anchor+this.plan.starts[deck.entry]/this.cps);}
      this.tick();this.render();
    }catch(error){await this.stop();this.status=String(error);this.render();throw error;}
    finally{this.preparing=false;this.render();}
  }
  async prepare(d,index){
    const deck=this.decks[d],entry=this.queue[index],track=this.tracks[entry.track];
    deck.entry=-1;deck.snapshot=null;await deck.host.playback(false);
    const score=structuredClone(track.score);score.overrides={...score.overrides,cps:this.cps,start_cycle:0};
    await deck.host.load(score,track.name);await deck.host.enable();deck.entry=index;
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
      const active=this.decks.filter(d=>d.entry>=0&&cycle>=this.plan.starts[d.entry]&&cycle<this.plan.starts[d.entry]+this.queue[d.entry].bars);
      if(active.length===2){const next=Math.max(...active.map(d=>d.entry));const progress=Math.min(1,Math.max(0,(cycle-this.plan.starts[next])/this.fade));this.x=this.auto?progress:this.x;}
      else if(active.length===1)this.x=active[0].entry%2;
      for(const deck of this.decks){
        const i=deck.entry;if(i<0)continue;
        const sounding=active.includes(deck);let gain=0;
        if(sounding){gain=active.length===2?(i===Math.min(...active.map(d=>d.entry))?Math.cos(this.x*Math.PI/2):Math.sin(this.x*Math.PI/2)):1;const remaining=this.plan.total-cycle;if(remaining<this.fade)gain*=Math.sin(remaining/this.fade*Math.PI/2);}
        deck.gain=gain;deck.host.gain?.gain.setTargetAtTime(gain,this.base.context.currentTime,.015);
        if(cycle>=this.plan.starts[i]+this.queue[i].bars&&!deck.loading){
          const next=i+2;if(next<this.queue.length){deck.loading=true;this.prepare(i%2,next).then(async()=>{if(this.active)await deck.host.playback(true,this.anchor+this.plan.starts[next]/this.cps);}).catch(e=>this.fail(e)).finally(()=>{deck.loading=false;});}
          else deck.host.playback(false).catch(e=>this.fail(e));
        }
      }
      this.primaryIndex=this.decks.indexOf(active.reduce((a,b)=>(a?.gain||0)>=(b.gain||0)?a:b,null)||this.primary||this.decks[0]);
      this.publish(false);this.renderClock();
    }finally{this.ticking=false;}
  }
  publish(paused){
    const deck=this.primary;if(!this.hasSet||!deck?.snapshot)return;
    const snapshot=structuredClone(deck.snapshot),cycle=this.now(),i=deck.entry;
    snapshot.transport={paused,view_cycle:Math.min(this.queue[i].bars,Math.max(0,cycle-this.plan.starts[i]))};snapshot.session_file=`dj-track:${this.queue[i].track}`;snapshot.cycle=snapshot.transport.view_cycle;
    const json=JSON.stringify(snapshot);this.viewer.local_message('music/snapshot',json);this.emit('music/snapshot',json);
    this.viewer.local_message('music/status',`DJ set · ${paused?'Stopped':'Playing'} · ${snapshot.demo}`);this.emit('music/status',`DJ set · ${paused?'Stopped':'Playing'} · ${snapshot.demo}`);
    const layers=this.decks.filter(d=>d.entry>=0&&d.snapshot).map(d=>({index:d.entry,title:this.tracks[this.queue[d.entry].track].name,start:this.plan.starts[d.entry],end:this.plan.starts[d.entry]+this.queue[d.entry].bars,gain:d.gain||0,snapshot:d.snapshot}));
    const packet=JSON.stringify({cycle,cps:this.cps,paused,primary:snapshot.session,layers});this.viewer.dj_stage?.(packet);this.emit("music/dj-stage",packet);
  }
  fail(error){this.status=String(error);this.base.log(this.status,'error');this.stop().finally(()=>{this.status=String(error);this.render();});}
  async apply(name,source){
    let track=this.tracks.findIndex(t=>t.name===name.replace(/\.strudel$/,''));
    if(track<0){if(this.tracks.length>=32)throw Error('A DJ set supports 32 scenes');track=this.tracks.length;this.tracks.push({name:name.replace(/\.strudel$/,''),score:{format:'javascript',studio:true,source,url:location.href,overrides:{}}});}
    const existing=this.decks.find(d=>d.entry>=0&&this.queue[d.entry].track===track&&this.now()>=this.plan.starts[d.entry]&&this.now()<this.plan.starts[d.entry]+this.queue[d.entry].bars);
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
    if(this.active)for(const [d,deck] of this.decks.entries()){const i=deck.entry;if(i>=0&&cycle<next.starts[i]&&old[i]?.track!==queue[i]?.track&&!deck.loading){deck.loading=true;this.prepare(d,i).then(()=>deck.host.playback(true,this.anchor+next.starts[i]/this.cps)).catch(e=>this.fail(e)).finally(()=>{deck.loading=false;});}}
    this.render();
  }
  attachStudio(studio,onSelect){this.studio=studio;this.onSelect=onSelect;if(this.pendingSelection!=null){const track=this.pendingSelection;this.pendingSelection=null;queueMicrotask(()=>this.select(track).catch(e=>this.fail(e)));}return ()=>{if(this.studio===studio){this.studio=null;this.onSelect=null;}};}
  async select(track){this.selected=track;if(this.onSelect){await this.onSelect(this.tracks[track]);}else{this.pendingSelection=track;this.openStudio?.();}if(this.panel)this.panel.hidden=true;this.render();}
  mount(root=document.body){
    const button=document.createElement('button');button.textContent='DJ';button.style.cssText='position:fixed;right:16px;top:12px;z-index:2000;padding:8px 16px;color:white;background:#184c8e;border:1px solid #5891cf;border-radius:6px';button.onclick=()=>this.open();root.append(button);return button;
  }
  async open(){await this.catalogue();if(!this.panel){this.panel=document.createElement('section');this.panel.className='rustel-dj-panel';this.panel.setAttribute('aria-label','DJ set');const style=document.createElement('style');style.textContent='.rustel-dj-panel button,.rustel-dj-panel select,.rustel-dj-panel input{font:inherit;color:#e2edff;background:#25384f;border:1px solid #56718f;border-radius:5px;padding:7px;min-height:34px;box-sizing:border-box}.rustel-dj-panel button:disabled{opacity:.5}.rustel-dj-panel select{max-width:100%}.rustel-dj-panel input[type=range]{padding:0}';document.head.append(style);this.panel.style.cssText='position:fixed;inset:6% 5%;z-index:4000;background:#101b2c;color:#e2edff;border:1px solid #6383a8;border-radius:8px;padding:16px;overflow:auto;font:14px system-ui';document.body.append(this.panel);}this.panel.hidden=false;this.render();}
  render(){
    if(!this.panel||this.panel.hidden)return;
    this.panel.replaceChildren();const row=document.createElement('div');row.style.cssText='display:flex;gap:8px;flex-wrap:wrap;align-items:center';this.panel.append(row);
    const button=(label,fn)=>{const b=document.createElement('button');b.textContent=label;b.onclick=()=>Promise.resolve().then(fn).catch(e=>{this.status=String(e);this.render();});row.append(b);return b;};
    button('Close',()=>{this.panel.hidden=true;});button(this.preparing?'Loadingâ€¦':'Start DJ set',()=>this.start()).disabled=this.active||this.preparing;button('Stop',()=>this.stop());
    button('Studio',()=>this.openStudio?.());
    const status=document.createElement('p');status.textContent=this.status;this.panel.append(status);this.clock=document.createElement('p');this.panel.append(this.clock);
    const slider=document.createElement('input');slider.type='range';slider.min=0;slider.max=1;slider.step=.001;slider.value=this.x;slider.setAttribute('aria-label','DJ crossfader');slider.oninput=()=>{this.auto=false;this.x=Number(slider.value);};this.panel.append('Crossfader ',slider);button('Auto crossfade',()=>{this.auto=true;});
    const add=document.createElement('select');add.setAttribute('aria-label','Add song');for(const [i,t] of this.tracks.entries()){const o=new Option(t.name,String(i));add.add(o);}this.panel.append(document.createElement('hr'),add);
    button('Add upcoming song',()=>this.updateQueue([...this.queue,{track:Number(add.value),bars:scoreBars(this.tracks[Number(add.value)].score.source)}]));
    const fade=document.createElement('input');fade.type='number';fade.min=1;fade.max=32;fade.value=this.fade;fade.disabled=this.active;fade.setAttribute('aria-label','Overlap bars');fade.onchange=()=>{this.fade=Number(fade.value);schedule(this.queue,this.fade);};this.panel.append(' Overlap bars ',fade);
    for(const [i,e] of this.queue.entries()){
      const line=document.createElement('div');line.style.cssText='display:flex;gap:8px;align-items:center;margin:8px 0;flex-wrap:wrap';
      const edit=document.createElement('button');edit.textContent=`${i+1}. ${this.tracks[e.track].name}`;edit.onclick=()=>this.select(e.track).catch(err=>this.fail(err));line.append(edit);
      const length=document.createElement('input');length.type='number';length.min=this.fade*2;length.max=4096;length.value=e.bars;length.style.width='70px';length.setAttribute('aria-label',`${this.tracks[e.track].name} bars`);length.onchange=()=>{try{const q=this.queue.map(x=>({...x}));q[i].bars=Number(length.value);this.updateQueue(q);}catch(err){this.status=String(err);this.render();}};line.append(length,'bars');
      for(const [label,move] of [['â†‘',-1],['â†“',1],['Remove',0]]){const b=document.createElement('button');b.textContent=label;b.onclick=()=>{try{const q=this.queue.map(x=>({...x}));if(move){const j=i+move;if(j<0||j>=q.length)return;[q[i],q[j]]=[q[j],q[i]];}else q.splice(i,1);this.updateQueue(q);}catch(err){this.status=String(err);this.render();}};line.append(b);}this.panel.append(line);
    }this.renderClock();
  }
  renderClock(){if(!this.clock)return;const cycle=this.now(),i=this.plan?.starts.findLastIndex(start=>start<=cycle)??0;const entry=this.queue[Math.max(0,i)];this.clock.textContent=`${this.active?'Playing':'Stopped'} Â· ${this.tracks[entry?.track]?.name||''} Â· ${(cycle/this.cps).toFixed(1)}s Â· next transition ${Math.max(0,((this.plan?.starts[i+1]??this.plan?.total??0)-cycle)/this.cps).toFixed(1)}s`;}
  close(){this.stop().catch(()=>{});for(const d of this.decks)d.host.close();this.master?.disconnect();window.removeEventListener('rustel-dj-open',this.onOpen);window.removeEventListener('rustel-command',this.onCommand);this.panel?.remove();}
}
export function studioOverlay(dj){
  dj.openStudio=()=>{if(dj.overlay){dj.overlay.hidden=false;return;}const frame=document.createElement('iframe');const url=new URL(location.href);url.searchParams.delete('fromstudio');url.searchParams.set('studio','');url.searchParams.set('embedded','1');frame.src=url;frame.title='Rustel Studio';frame.style.cssText='position:fixed;inset:0;width:100%;height:100%;border:0;z-index:3000;background:#101216';document.body.append(frame);dj.overlay=frame;};
  window.addEventListener('rustel-studio-open',dj.openStudio);
  window.addEventListener('message',event=>{if(event.source===dj.overlay?.contentWindow&&event.origin===location.origin&&event.data?.type==='rustel-studio-close')dj.overlay.hidden=true;});
}
