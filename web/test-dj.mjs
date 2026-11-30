import assert from 'node:assert/strict';
import {WebDj,scoreBars,schedule} from './dj.js';
globalThis.window={addEventListener(){},removeEventListener(){}};
globalThis.location={href:'https://example.test/gpui-rustel/'};
globalThis.AnalyserNode=class{constructor(){}connect(){}disconnect(){}getFloatTimeDomainData(samples){samples.fill(.125);}};
globalThis.GainNode=class{constructor(context,{gain}){this.context=context;this.gain={value:gain,setTargetAtTime(value){this.value=value;}};}connect(){}disconnect(){}};
class Host{
 constructor(viewer,options){this.viewer=viewer;this.context=options.context;this.options=options;this.generation=0;this.calls=[];this.sampleRate=48000;}
 async load(score,demo){this.score=score;this.generation++;this.viewer.local_message('music/snapshot',JSON.stringify({version:1,session:this.session,generation:this.generation,source:score.source,demo,cycle:0,cps:128/240,lanes:[],events:[],transport:{paused:true}}));}
 async enable(){this.gain=new GainNode(this.context,{gain:1});}
 async playback(playing,time){this.playing=playing;this.calls.push({playing,time});}
 close(){this.closed=true;}
}
const packets=[],snapshots=[];
const base={context:{currentTime:0,destination:{},resume:async()=>{}},volume:.25,viewer:{local_message(){}},enable:async()=>{},playback:async function(playing){this.playing=playing;},publish(){},log(){}};
const dj=new WebDj(base,Host,{local_message(topic,json){if(topic==='music/snapshot')snapshots.push(JSON.parse(json));},dj_stage(json){packets.push(JSON.parse(json));}});
dj.tracks=Array.from({length:4},(_,i)=>({name:`Song ${i}`,score:{format:'javascript',source:`const song${i}=note('c4');$:song${i}`,overrides:{}}}));
dj.queue=[0,1,2].map(track=>({track,bars:16}));dj.fade=4;
assert.equal(scoreBars('// @dj bars=32\n$:note("c4")'),32);
assert.equal(scoreBars('// A song; 48 bars / 1:30'),48);
assert.equal(scoreBars('const x=arrange([8,a],[16,b]);'),24);
assert.deepEqual(schedule(dj.queue,4),{starts:[0,12,24],total:40});
await dj.start();assert.equal(dj.decks.length,2);assert(dj.decks.every(d=>d.host.context===base.context));
assert.equal(dj.decks[1].host.calls.at(-1).time,dj.anchor+12/dj.cps);
base.context.currentTime=dj.anchor+12.5/dj.cps;dj.tick();
assert.equal(packets.at(-1).layers.length,2);assert(dj.decks.every(d=>d.gain>0));
const origin=dj.anchor;await dj.apply('Song 0',"$:note('d4')");assert.equal(dj.anchor,origin);assert(Math.abs(dj.decks[0].host.score.overrides.start_cycle-12.5)<1e-8);
await dj.apply('Song 3',"$:note('e4')");assert.deepEqual(dj.queue.slice(0,3).map(e=>e.track),[0,1,3]);assert.equal(dj.queue[0].bars,16);
assert.throws(()=>dj.updateQueue(dj.queue.slice(1)),/Keep playing/);
base.context.currentTime=dj.anchor+(dj.plan.total+1)/dj.cps;dj.tick();await new Promise(r=>setImmediate(r));assert(!dj.active);assert.equal(dj.now(),dj.plan.total);assert(packets.at(-1).paused);
const frozen=dj.now();base.context.currentTime+=100;assert.equal(dj.now(),frozen);
await dj.direct();assert(!dj.hasSet);assert(packets.at(-1).reset);
console.log('PASS: two browser sessions share one output, scheduled overlap, independent on-air edit, queued launch, protected queue and frozen completion');

await dj.direct();await dj.open();assert.equal(dj.viewState().open,true);assert.equal(dj.viewState().decks.length,2);
const queued=dj.queue.length;await dj.viewCommand({action:'add',track:3});assert.equal(dj.queue.length,queued+1);
await dj.viewCommand({action:'length',index:dj.queue.length-1,delta:16});
await dj.viewCommand({action:'move',index:dj.queue.length-1,delta:-1});
await dj.viewCommand({action:'mix',value:.3});assert.equal(dj.x,.3);assert.equal(dj.auto,false);
await dj.viewCommand({action:'auto'});assert.equal(dj.auto,true);
await dj.viewCommand({action:'remove',index:dj.queue.length-1});assert.equal(dj.queue.length,queued);
dj.closeView();assert.equal(dj.viewState().open,false);
console.log('PASS: shared GPUI view commands edit queue, mix and navigation through the browser audio adapter');

await dj.start();const nextQueue=structuredClone(dj.queue),nextStart=dj.plan.starts[1];
await dj.viewCommand({action:'next'});assert.deepEqual(dj.queue,nextQueue);assert.equal(dj.active,true);assert.equal(dj.auto,true);
assert.equal(dj.decks[0].host.score.overrides.start_cycle,nextStart);assert.equal(dj.decks[1].host.score.overrides.start_cycle,0);
base.context.currentTime=dj.anchor+(nextStart+.2)/dj.cps;dj.tick();assert(dj.decks.every(d=>d.gain>0));await dj.stop();
console.log('PASS: Go to next cues the outgoing outro and incoming intro with an overlapping crossfade');

base.gain=new GainNode(base.context,{gain:.25});dj.setMaster(-6);assert(Math.abs(base.gain.gain.value-.25*10**(-6/20))<1e-9);
dj.setMaster(-60);assert.equal(base.gain.gain.value,0);dj.setMaster(0);assert.equal(base.gain.gain.value,.25);
base.playing=true;base.demo='Standalone bachata';assert.equal(dj.hasSet,true);await dj.direct();assert.equal(dj.viewState().playing_title,'Standalone bachata');assert.equal(dj.viewState().playing,true);
await dj.viewCommand({action:'play_song',index:1,immediate:true});assert.equal(dj.active,true);assert.equal(dj.decks[0].host.score.overrides.start_cycle,0);assert.equal(dj.viewState().current,0);
base.context.currentTime=dj.anchor+.1;dj.tick();assert(dj.viewState().playing_title.includes(dj.tracks[dj.queue[0].track].name));
assert.equal(dj.master.gain.value,.25);await dj.viewCommand({action:'master',db:-60});assert.equal(dj.master.gain.value,0);await dj.stop();
console.log('PASS: actual playing title, immediate launch from zero and master gain/mute reach shared audio output');

dj.hasSet=true;dj.active=true;dj.monitor=new AnalyserNode();
const monitored=dj.viewState();assert.equal(monitored.scope.length,512);assert.equal(monitored.peak,.125);assert.equal(monitored.audio_live,true);
dj.active=false;const silent=dj.viewState();assert.equal(silent.peak,0);assert(silent.scope.every(v=>v===0));assert.equal(silent.audio_live,false);
console.log('PASS: shared GPUI DJ monitor receives mixed audio samples and clears when stopped');

// A host publishes snapshots while load is still preparing its queue entry.
await dj.direct();dj.queue=[0,1,2].map(track=>({track,bars:16}));await dj.start();
const loading=dj.decks[0],other=dj.decks[1];
let releaseLoad;const originalLoad=loading.host.load.bind(loading.host);
loading.host.load=async(...args)=>{await originalLoad(...args);await new Promise(resolve=>{releaseLoad=resolve;});};
base.context.currentTime=dj.anchor+16/dj.cps;dj.tick();
await new Promise(resolve=>setImmediate(resolve));
assert.equal(loading.entry,-1);assert.equal(dj.primary,other);
assert.doesNotThrow(()=>loading.host.viewer.local_message('music/snapshot',JSON.stringify(loading.snapshot)));
assert.equal(snapshots.at(-1).demo,'Song 1');
// Even when no other deck has a snapshot, an unfinished entry cannot publish.
const otherSnapshot=other.snapshot;other.snapshot=null;dj.primaryIndex=0;
assert.doesNotThrow(()=>dj.publish(false));other.snapshot=otherSnapshot;
releaseLoad();await new Promise(resolve=>setImmediate(resolve));
assert.equal(loading.entry,2);
base.context.currentTime=dj.anchor+29/dj.cps;dj.tick();assert.equal(snapshots.at(-1).demo,'Song 2');
const retired=loading.host;await dj.playSong(2,true);const count=snapshots.length;
retired.viewer.local_message('music/snapshot',JSON.stringify({...loading.snapshot,demo:'Retired song'}));
assert.equal(snapshots.length,count);assert.equal(dj.queue.length,1);
await dj.direct();
console.log('PASS: preparing decks cannot publish invalid queue entries; recycled decks resume and retired callbacks are ignored');

dj.queue=[0,1,2].map(track=>({track,bars:16}));await dj.start();
const cancelled=dj.decks[0];const loadBeforeStop=cancelled.host.load.bind(cancelled.host);let finishCancelled;
cancelled.host.load=async(...args)=>{await loadBeforeStop(...args);await new Promise(resolve=>{finishCancelled=resolve;});};
base.context.currentTime=dj.anchor+16/dj.cps;dj.tick();await new Promise(resolve=>setImmediate(resolve));
await dj.stop();const callsAtStop=cancelled.host.calls.length;
finishCancelled();await new Promise(resolve=>setImmediate(resolve));
assert.equal(cancelled.entry,-1);assert.equal(cancelled.host.calls.length,callsAtStop);assert.equal(cancelled.host.playing,false);
await dj.direct();
console.log('PASS: a delayed preparation cannot restart a deck after Stop');
