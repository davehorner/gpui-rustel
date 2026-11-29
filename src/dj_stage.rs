//! A continuous visual timeline, independent of the two reusable audio sessions.
use crate::{model::Visual, session_history::History};
use music_link::{Snapshot, TransportState};
use std::{collections::BTreeMap, sync::{Arc,Mutex}};
use web_time::Instant;

pub struct Layer {
    pub index:usize, pub title:String, pub start:f64, pub end:f64, pub gain:f32,
    pub snapshot:Arc<Snapshot>,
}
#[derive(Clone)]
pub struct Group { pub title:String, pub gain:f32, pub active:bool, pub start:f64, pub end:f64, pub scope:String }
pub struct Stage {
    pub live:Snapshot,
    pub history:Arc<Mutex<History>>,
    pub groups:BTreeMap<usize,Group>,
    origins:BTreeMap<String,usize>,
    at:Instant,
}
impl Default for Stage {
    fn default()->Self{Self{live:Snapshot{version:1,session:"dj-stage".into(),generation:1,cps:128./240.,transport:Some(TransportState{paused:false,view_cycle:None}),..Default::default()},history:Arc::new(Mutex::new(History::default())),groups:BTreeMap::new(),origins:BTreeMap::new(),at:Instant::now()}}
}
fn scoped(index:usize,lane:&str)->String{format!("song:{index:02}:{lane}")}
pub fn song_index(lane:&str)->Option<usize>{
    let parent=music_link::virtual_parent(lane).map_or(lane,|(parent,_)|parent);
    parent.strip_prefix("song:")?.split_once(':')?.0.parse().ok()
}
impl Stage {
    pub fn update(&mut self,cycle:f64,cps:f64,layers:Vec<Layer>){
        self.live.cycle=cycle;self.live.cps=cps;self.live.lanes.clear();self.live.events.clear();self.origins.clear();self.at=Instant::now();
        self.live.transport.as_mut().unwrap().paused=false;
        for group in self.groups.values_mut(){group.active=false;group.gain=0.;}
        for layer in layers {
            if cycle<layer.start || cycle>=layer.end{continue;}
            let scope=layer.snapshot.bindings.iter()
                .filter(|b|b.from==b.definition_from)
                .max_by_key(|b|b.definition_to-b.definition_from)
                .map(|b|b.name.clone()).unwrap_or_else(||layer.title.clone());
            self.groups.insert(layer.index,Group{title:layer.title,gain:layer.gain,active:true,start:layer.start,end:layer.end,scope});
            self.origins.insert(layer.snapshot.session.clone(),layer.index);
            for lane in &layer.snapshot.lanes {
                let mut lane=lane.clone();lane.id=scoped(layer.index,&lane.id);lane.source.clear();
                self.live.lanes.push(lane);
            }
            for event in &layer.snapshot.events {
                if event.cycle<0. || layer.start+event.cycle>=layer.end{continue;}
                let mut event=event.clone();event.lane=scoped(layer.index,&event.lane);event.cycle+=layer.start;
                event.duration=event.duration.min((layer.end-event.cycle).max(0.));
                event.id=event.id.wrapping_add((layer.index as u64+1)<<56);event.context.clear();
                self.live.events.push(event);
            }
        }
        self.history.lock().unwrap().record(&self.live);
    }
    pub fn transport_for(&self,session:&str)->Option<TransportState>{
        let group=self.groups.get(self.origins.get(session)?)?;
        let paused=self.live.transport.as_ref().is_some_and(|t|t.paused);
        Some(TransportState{paused,view_cycle:paused.then(||(self.cycle()-group.start).clamp(0.,group.end-group.start))})
    }    pub fn cycle(&self)->f64{self.live.display_cycle(self.at.elapsed().as_secs_f64())}
    pub fn stop(&mut self){
        self.live.cycle=self.live.display_cycle(self.at.elapsed().as_secs_f64());self.at=Instant::now();
        self.live.transport.as_mut().unwrap().paused=true;
        for group in self.groups.values_mut(){group.active=false;group.gain=0.;}
    }
    pub fn project(&self,recorded:bool,visual:&Visual)->Option<(Snapshot,f64)>{
        if self.groups.is_empty(){return None;}
        let cycle=self.live.display_cycle(self.at.elapsed().as_secs_f64());
        let mut snapshot=self.live.clone();
        if recorded {let history=self.history.lock().unwrap();snapshot.lanes=history.lanes.values().cloned().collect();snapshot.events=history.visible(1800,None);}
        let expanded=snapshot.lanes.iter().map(|l|l.id.clone()).collect::<Vec<_>>();
        let selected=if visual.lane.is_empty(){String::new()}else if let Some(index)=self.origins.get(&visual.session){
            if let Some((parent,name))=music_link::virtual_parent(&visual.lane){let parent=scoped(*index,parent);format!("~{}:{parent}{name}",parent.len())}else{scoped(*index,&visual.lane)}
        }else{String::new()};
        let mut projected=snapshot.visual_lanes(&expanded,&selected);
        for lane in &mut projected.lanes{
            if let Some(index)=song_index(&lane.id){
                let name=lane.parts.first().map(|p|p.name.as_str()).unwrap_or("music");
                let scope=self.groups.get(&index).map_or("song",|group|group.scope.as_str());
                lane.source=format!("{scope}.{name}");
            }
        }
        Some((projected,cycle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layer(index:usize,start:f64,end:f64)->Layer {
        let mut snapshot:Snapshot=serde_json::from_value(serde_json::json!({
            "version":1,"session":format!("deck-{}",index%2),"generation":1,"cycle":1.,"cps":0.5,
            "lanes":[{"id":"lead","label":"lead","line":1,"transpose":0,"parts":[{"name":"bajo","color":[12,34,56]}]}],
            "events":[{"id":1,"lane":"lead","cycle":1.,"duration":0.5,"original_pitch":48.,"pitch":48.,"sound":"sine","gain":0.2,"part":"bajo","part_color":[12,34,56]}]
        })).unwrap();
        snapshot.bindings=crate::provenance::bindings(&format!("const song{index}=(()=>{{const bajo=note('c2');return bajo;}})();"));
        Layer{index,title:format!("Song {index}"),start,end,gain:0.7,snapshot:Arc::new(snapshot)}
    }
    #[test]
    fn incoming_tracks_enter_before_handoff_and_keep_global_time(){
        let mut stage=Stage::default();
        stage.update(3.,0.5,vec![layer(0,0.,8.),layer(1,4.,12.)]);
        assert_eq!(stage.live.lanes.len(),1);
        stage.update(5.25,0.5,vec![layer(0,0.,8.),layer(1,4.,12.)]);
        assert_eq!(stage.live.lanes.len(),2);
        assert!(stage.groups[&0].active && stage.groups[&1].active);
        assert_eq!(stage.live.events.iter().map(|e|e.cycle).collect::<Vec<_>>(),vec![1.,5.]);
        let (projected,_)=stage.project(false,&Visual::default()).unwrap();
        assert_eq!(projected.lanes.len(),2);
        assert_ne!(projected.lanes[0].id,projected.lanes[1].id);
        assert_eq!(projected.lanes[0].source,"song0.bajo");
        assert_eq!(projected.lanes[1].source,"song1.bajo");
        let mut stale=projected.events[0].clone();stale.part_color=[255,0,0];
        assert_eq!(crate::model::lane_event_color(&stale,&projected.lanes[0],0),crate::model::rgb_color([12,34,56]));
        assert!(projected.events.iter().all(|e|e.part_color==[12,34,56]));
    }
    #[test]
    fn stopped_stage_overrides_a_still_counting_deck_clock(){
        let mut stage=Stage::default();
        stage.update(15.99,0.5,vec![layer(1,8.,16.)]);
        stage.stop();
        let transport=stage.transport_for("deck-1").unwrap();
        assert!(transport.paused);
        let snapshot=Snapshot{cycle:900.,cps:0.5,transport:Some(transport),..Default::default()};
        assert!(snapshot.display_cycle(0.)<=8.);
        assert_eq!(snapshot.display_cycle(0.),snapshot.display_cycle(60.));
    }    #[test]
    fn reused_audio_session_does_not_replace_played_song_tracks(){
        let mut stage=Stage::default();
        stage.update(5.25,0.5,vec![layer(0,0.,8.),layer(1,4.,12.)]);
        stage.update(9.25,0.5,vec![layer(1,4.,12.),layer(2,8.,16.)]);
        assert!(!stage.groups[&0].active);
        assert_eq!(stage.live.lanes.len(),2);
        let (recorded,_)=stage.project(true,&Visual::default()).unwrap();
        assert_eq!(recorded.lanes.len(),3);
        assert_eq!(stage.history.lock().unwrap().offset,0.);
        assert!(recorded.events.iter().any(|e|song_index(&e.lane)==Some(0)));
    }
}
