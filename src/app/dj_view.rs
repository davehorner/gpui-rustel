//! Shared GPUI DJ interface for native and browser audio backends.
use super::*;
use serde::{Serialize,Deserialize};
#[derive(Clone,Default,Serialize,Deserialize)] #[serde(default)]
pub(crate) struct ViewState {
 pub scope:Vec<f32>,pub peak:f32,pub audio_live:bool,pub open:bool,pub playing:bool,pub playing_title:String,pub master_db:f32,pub active:bool,pub busy:bool,pub auto:bool,pub x:f32,pub cps:f64,pub cycle:f64,pub total:f64,pub fade:u32,pub protected:usize,pub current:usize,
 pub catalogue:Vec<Catalogue>,pub queue:Vec<Row>,pub decks:Vec<Deck>,pub status:String,
}
#[derive(Clone,Default,Serialize,Deserialize)] pub(crate) struct Catalogue {pub track:usize,pub title:String,pub bars:u32}
#[derive(Clone,Default,Serialize,Deserialize)] pub(crate) struct Row {pub track:usize,pub title:String,pub bars:u32,pub start:f64}
#[derive(Clone,Default,Serialize,Deserialize)] pub(crate) struct Deck {pub title:String,pub status:String,pub elapsed:f64,pub length:f64,pub gain:f32}
#[derive(Clone,Serialize,Deserialize)] #[serde(tag="action",rename_all="snake_case")]
pub(crate) enum Action {Stage,Studio,Start,Stop,Next,Auto,PlaySong{index:usize,immediate:bool},Master{db:f32},OpenScores,AddDraft,Mix{value:f32},Fade{bars:u32},Add{track:usize},Edit{track:usize},EditDeck{deck:usize},Remove{index:usize},Move{index:usize,delta:i32},Length{index:usize,delta:i32}}
fn clock(seconds:f64)->String {let n=seconds.max(0.).round() as u64;format!("{}:{:02}",n/60,n%60)}
impl MusicApp {
 fn dj_control(&self,id:(&'static str,usize),label:impl Into<SharedString>,action:Action,disabled:bool,cx:&mut Context<Self>)->AnyElement {
  Button::new(id).label(label).disabled(disabled).on_click(cx.listener(move|app,_,window,cx|app.dj_action(action.clone(),window,cx))).into_any_element()
 }
 fn dj_choices(&self,id:&'static str,label:String,choices:Vec<(String,Action)>,disabled:bool,cx:&mut Context<Self>)->AnyElement {
  let app=cx.entity().downgrade();Button::new(id).label(label).disabled(disabled||choices.is_empty()).dropdown_menu(move|mut menu,_,_| {
   menu=menu.scrollable(true);for (label,action) in &choices {let app=app.clone();let action=action.clone();menu=menu.item(PopupMenuItem::new(label.clone()).on_click(move|_,window,cx|{let _=app.update(cx,|app,cx|app.dj_action(action.clone(),window,cx));}));}menu
  }).into_any_element()
 }
 pub(super) fn render_dj(&mut self,window:&mut Window,cx:&mut Context<Self>)->AnyElement {
  let state=self.dj_view_state(cx);self.viewport.update(cx,|v,cx|v.set_visible(false,cx));self.dj_slider.update(cx,|s,cx|s.set_value(state.x*100.,window,cx));self.dj_master_slider.update(cx,|s,cx|s.set_value(state.master_db,window,cx));
  let narrow=f32::from(window.viewport_size().width)<760.;let mut decks=div().flex().gap_3().when(narrow,|d|d.flex_col());
  for (i,d) in state.decks.iter().enumerate() {let color=if i==0 {0x38bdf8}else{0xf59e0b};
   decks=decks.child(div().flex_1().min_w_0().p_3().rounded_lg().bg(rgb(0x162434)).border_1().border_color(rgb(color))
    .child(div().text_lg().child(format!("DECK {} - {}",if i==0 {"A"}else{"B"},d.status))).child(div().my_2().child(d.title.clone()))
    .child(self.dj_control(("dj-edit-deck",i),"Edit score in Studio",Action::EditDeck{deck:i},!state.active||state.busy,cx))
    .child(div().mt_2().child(format!("{} / {} - remaining {}",clock(d.elapsed),clock(d.length),clock(d.length-d.elapsed))))
    .child(div().mt_2().h(px(8.)).w_full().bg(rgb(0x08111c)).child(div().h_full().w(relative(if d.length>0.{(d.elapsed/d.length).clamp(0.,1.) as f32}else{0.})).bg(rgb(color))))
    .child(div().mt_2().child(format!("Output gain {:.0}%",d.gain*100.))));
  }
  let transition=state.queue.get(state.current+1).map(|n|format!("Transition in {} - next: {}",clock((n.start-state.cycle)/state.cps.max(0.001)),n.title)).unwrap_or_else(||format!("Set remaining {}",clock((state.total-state.cycle)/state.cps.max(0.001))));
  let mut catalogue=state.catalogue.clone();catalogue.sort_by(|a,b|a.title.to_lowercase().cmp(&b.title.to_lowercase()));
  let mut queue=div().id("dj-queue").flex_1().min_h(px(180.)).overflow_y_scroll();
  for (i,r) in state.queue.iter().enumerate() {let locked=state.busy||i<state.protected;
   queue=queue.child(div().flex().flex_wrap().items_center().gap_2().p_2().bg(rgb(if state.active&&i==state.current{0x18384b}else{0x101b28}))
    .child(self.dj_control(("dj-edit-song",i),format!("{}. {}",i+1,r.title),Action::Edit{track:r.track},state.busy,cx))
    .child(format!("{} bars - {}",r.bars,clock(r.bars as f64/state.cps.max(0.001))))
    .child(self.dj_control(("dj-play-song",i),"Play",Action::PlaySong{index:i,immediate:false},state.busy,cx))
    .child(self.dj_control(("dj-play-now",i),"Play immediately",Action::PlaySong{index:i,immediate:true},state.busy,cx))
    .child(self.dj_control(("dj-up",i),"Up",Action::Move{index:i,delta:-1},locked||i<=state.protected,cx))
    .child(self.dj_control(("dj-down",i),"Down",Action::Move{index:i,delta:1},locked||i+1==state.queue.len(),cx))
    .child(self.dj_control(("dj-short",i),"-16 bars",Action::Length{index:i,delta:-16},locked||r.bars<=state.fade*2+16,cx))
    .child(self.dj_control(("dj-long",i),"+16 bars",Action::Length{index:i,delta:16},locked||r.bars>=4096,cx))
    .child(self.dj_control(("dj-remove",i),"Remove",Action::Remove{index:i},locked||state.queue.len()<=1,cx)));
  }
  div().id("dj-workspace").size_full().overflow_y_scroll().flex().flex_col().gap_3().p_3().bg(rgb(0x0a1420)).text_color(rgb(0xe2edf8))
   .child(div().flex().flex_wrap().gap_2().items_center().child(self.dj_control(("dj-stage",0),"Stage",Action::Stage,false,cx)).child(self.dj_control(("dj-studio",0),"Studio",Action::Studio,false,cx)).child(div().text_xl().child("DJ - A/B decks")))
   .child(div().text_lg().child(format!("{}: {}",if state.playing{"Now playing"}else{"Stopped"},if state.playing_title.is_empty(){"No song"}else{&state.playing_title})))
   .child(decks)
   .child(div().h(px(150.)).min_h(px(150.)).flex_shrink_0().w_full().rounded_lg().border_1().border_color(rgb(0x334659)).overflow_hidden().child(crate::charts::dj_monitor(state.scope.clone(),state.peak,state.audio_live)))
   .child(div().p_3().rounded_lg().bg(rgb(0x142537)).child(transition)
    .child(div().mt_2().flex().items_center().gap_3().child("A").child(div().flex_1().child(gpui_kit::component::slider::Slider::new(&self.dj_slider).disabled(state.busy))).child("B"))
    .child(div().mt_2().flex().flex_wrap().gap_2().child(self.dj_control(("dj-start",0),"Play",Action::Start,state.active||state.busy,cx)).child(self.dj_control(("dj-stop",0),"Stop",Action::Stop,state.busy,cx)).child(self.dj_control(("dj-next",0),"Go to next",Action::Next,!state.active||state.busy||state.current+1>=state.queue.len(),cx))
     .child(self.dj_control(("dj-auto",0),if state.auto{"Auto crossfade: on"}else{"Auto crossfade"},Action::Auto,state.busy,cx))
     .child(self.dj_choices("dj-fade",format!("Overlap: {} bars",state.fade),[1,2,4,8,16,32].into_iter().map(|bars|(format!("{bars} bars"),Action::Fade{bars})).collect(),state.active||state.busy,cx))))
   .child(div().flex().flex_wrap().gap_2().child(self.dj_choices("dj-add","Add song...".into(),catalogue.iter().map(|t|(format!("{} - {} bars",t.title,t.bars),Action::Add{track:t.track})).collect(),state.busy||state.queue.len()>=32,cx))
    .child(self.dj_control(("dj-open-scores",0),"Open scores...",Action::OpenScores,state.busy,cx)).child(self.dj_control(("dj-add-draft",0),"Add Studio draft",Action::AddDraft,state.busy,cx)))
   .child(div().flex().items_center().gap_3().child(format!("Master {:+.1} dB",state.master_db))
    .child(div().w(px(230.)).child(gpui_kit::component::slider::Slider::new(&self.dj_master_slider)))
    .child(self.dj_control(("dj-master-mute",0),"Mute",Action::Master{db:-60.},false,cx))
    .child(self.dj_control(("dj-master-reset",0),"0 dB",Action::Master{db:0.},false,cx)))
   .child(queue).child(div().text_sm().child(format!("{} - {} total - edit upcoming songs live",state.status,clock(state.total/state.cps.max(0.001))))).into_any_element()
 }
}
