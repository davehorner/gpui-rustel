import assert from 'node:assert/strict';
import {WebDj,scoreBars,schedule} from './dj.js';
globalThis.window={addEventListener(){},removeEventListener(){}};
globalThis.location={href:'https://example.test/gpui-rustel/'};
globalThis.GainNode=class{constructor(context,{gain}){this.context=context;this.gain={value:gain,setTargetAtTime(value){this.value=value;}};}connect(){}disconnect(){}};
class Host{
 constructor(viewer,options){this.viewer=viewer;this.context=options.context;this.options=options;this.generation=0;this.calls=[];this.sampleRate=48000;}
 async load(score,demo){this.score=score;this.generation++;this.viewer.local_message('music/snapshot',JSON.stringify({version:1,session:this.session,generation:this.generation,source:score.source,demo,cycle:0,cps:128/240,lanes:[],events:[],transport:{paused:true}}));}
 async enable(){this.gain=new GainNode(this.context,{gain:1});}
 async playback(playing,time){this.playing=playing;this.calls.push({playing,time});}
 close(){this.closed=true;}
}
const packets=[],snapshots=[];
const base={context:{currentTime:0,destination:{},resume:async()=>{}},volume:.25,viewer:{local_message(){}},enable:async()=>{},playback:async()=>{},publish(){},log(){}};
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
