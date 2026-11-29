// One document owns the audio runtime, Studio surface and GPUI Stage surface.
export class ViewSwitch {
  constructor(){this.current=null;}
  show(name,surface){if(this.current?.surface===surface)return;this.current?.surface.hide();surface.show();this.current={name,surface};}
}
export class BrowserApplication {
  constructor(config){
    this.config=config;this.switcher=new ViewSwitch();this.navigation=0;this.latest=new Map();this.audio=null;this.dj=null;
    this.stageRoot=document.createElement('section');this.stageRoot.id='rustel-stage';this.stageRoot.hidden=true;this.stageRoot.style.cssText='position:fixed;inset:0;background:#08111c';document.body.append(this.stageRoot);
    this.viewer={local_message:(topic,json)=>{this.latest.set(topic,json);this.wasm?.local_message(topic,json);},dj_stage:json=>{this.latest.set('music/dj-stage',json);this.wasm?.dj_stage(json);}};
    this.stageSurface={show:()=>{this.stageRoot.hidden=false;this.wasm?.foxy_visible(true);this.stageRoot.querySelector('canvas')?.focus();},hide:()=>{this.wasm?.foxy_visible(false);this.stageRoot.hidden=true;}};
    window.addEventListener('rustel-studio-open',()=>this.showStudio().catch(error=>this.fail(error)));
    window.addEventListener('pagehide',()=>{this.dj?.close();this.audio?.close();this.sharedRenderer?.free();},{once:true});
  }
  fail(error){const boot=document.querySelector('#boot');boot.hidden=false;boot.textContent=String(error?.stack||error);}
  adopt(audio,dj){this.audio=audio;this.dj=dj;window.rustelDJ=dj;dj.openStudio=()=>this.showStudio();dj.openStage=()=>this.showStage();dj.openView=()=>this.showDj();}
  async loadViewer(){
    if(!this.viewerLoading)this.viewerLoading=(async()=>{const wasm=await import(`./pkg/${this.config.viewerVersion}/gpui_rustel.js`);await wasm.default();this.wasm=wasm;return wasm;})();
    return this.viewerLoading;
  }
  async renderer(){if(!this.rendererLoading)this.rendererLoading=(async()=>{const wasm=await this.loadViewer();return this.sharedRenderer=await wasm.create_foxy_renderer();})();return this.rendererLoading;}
  async showStage(){
    this.dj?.closeView?.();
    const navigation=++this.navigation;this.switcher.show('stage',this.stageSurface);document.title='GPUI Rustel';
    if(!this.stageLoading)this.stageLoading=this.startStage();
    await this.stageLoading;if(navigation!==this.navigation)return;this.stageSurface.show();
    const url=new URL(location.href);url.searchParams.delete('studio');url.searchParams.delete('sudio');url.searchParams.delete('dj');history.replaceState(null,'',url);
  }
  async startStage(){
    const {startup}=await import(`./startup.js?v=${this.config.viewerVersion}`),boot=document.querySelector('#boot');boot.hidden=false;
    const diag=startup(boot,'GPUI Rustel',this.config.viewerVersion);
    try{
      await diag.check();diag.phase('Downloading and compiling the GPUI/Rustel WASM module');
      const wasm=await this.loadViewer(),params=new URLSearchParams(location.search),local=!params.has('hub')&&params.get('audio')!=='native';
      const firstFrame=new Promise((resolve,reject)=>{const onStage=event=>{if(event.detail?.stage==='ready'||event.detail?.stage==='error'){window.removeEventListener('nightshade-stage',onStage);if(event.detail.stage==='ready')resolve();else reject(Error(event.detail.message));}};window.addEventListener('nightshade-stage',onStage);});
      // GPUI creates its canvas and IME textarea on body. Move those same nodes
      // into the Stage surface; their contexts and event handlers remain intact.
      const observer=new MutationObserver(records=>{for(const record of records)for(const node of record.addedNodes){if(node.parentNode===document.body&&['CANVAS','TEXTAREA'].includes(node.tagName))this.stageRoot.append(node);}});
      observer.observe(document.body,{childList:true});
      diag.phase('Starting the GPUI interface');wasm.run(local?'browser':(params.get('hub')||'ws://127.0.0.1:19613'));
      await firstFrame;observer.disconnect();
      if(local&&!this.audio){
        diag.phase('Preparing audio and instruments');const {LocalAudioHost}=await import(`./audio-host.js?v=${this.config.audioVersion}`),{WebDj}=await import(`./dj.js?v=${this.config.audioVersion}`);
        const audio=new LocalAudioHost(this.viewer),dj=new WebDj(audio,LocalAudioHost,this.viewer);this.adopt(audio,dj);
        const {mountConsole}=await import(`./console.js?v=${this.config.viewerVersion}`);mountConsole(audio);
        if(params.has('dj'))audio.tryAutoplay=()=>{};
        try{await audio.start();}catch(error){audio.failure(String(error));diag.phase(`Audio unavailable: ${error}`);}
      }
      for(const [topic,json] of this.latest){if(topic==='music/dj-stage')wasm.dj_stage(json);else wasm.local_message(topic,json);}
      if(this.dj?.hasSet)this.dj.publish(!this.dj.active);else this.audio?.publish();
      diag.appReady();
    }catch(error){diag.fail(error);throw error;}
  }
  async showDj(){
    await this.showStage();const navigation=this.navigation;await this.dj.open();if(navigation!==this.navigation)return;
    document.title='Rustel DJ';const url=new URL(location.href);url.searchParams.delete('studio');url.searchParams.delete('sudio');url.searchParams.set('dj','');history.replaceState(null,'',url);
  }
  async createStudio(){const {startStudio}=await import(`./studio.js?v=${this.config.studioVersion}`);return startStudio(this.config.audioVersion,this.config.studioVersion,{shell:this});}
  async showStudio(){
    this.dj?.closeView?.();
    const navigation=++this.navigation;if(!this.studioLoading)this.studioLoading=this.createStudio();
    const studio=await this.studioLoading;if(navigation!==this.navigation)return;if(!studio)throw Error('Studio failed to start');
    this.switcher.show('studio',studio);document.title='Rustel Studio';document.querySelector('#boot').hidden=true;
    const url=new URL(location.href);url.searchParams.delete('dj');url.searchParams.set('studio','');history.replaceState(null,'',url);
  }
}
export async function startApplication(config){
  const app=new BrowserApplication(config);window.rustelApp=app;
  if(new URLSearchParams(location.search).has('dj'))await app.showDj();else if(new URLSearchParams(location.search).has('studio')||new URLSearchParams(location.search).has('sudio'))await app.showStudio();else await app.showStage();
  return app;
}
