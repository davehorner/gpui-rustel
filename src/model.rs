use crate::bridge::{Received, Shared};
use music_link::{AudioFrame, Snapshot};
use std::sync::{Arc, Mutex};

pub const MODES: [&str; 9] = [
    "Stage (3D)",
    "Piano roll",
    "Wordfall",
    "Spiral",
    "Pitch wheel",
    "Scope (master)",
    "Spectrum (master)",
    "Vectorscope (master)",
    "Control curves",
];
pub const COLORS: [u32; 8] = [
    0x1ff2d1, 0xff596b, 0xa36bff, 0xffba33, 0x33a6ff, 0xff59cc, 0x9eff47, 0xff8a38,
];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timeline {
    #[default]
    Session,
    Live,
    Recent8,
    Recent32,
}
impl Timeline {
    pub const ALL: [Self; 4] = [Self::Session, Self::Live, Self::Recent8, Self::Recent32];
    pub fn label(self) -> &'static str {
        match self {
            Self::Session => "Whole session",
            Self::Live => "Live follow",
            Self::Recent8 => "Last 8 cycles",
            Self::Recent32 => "Last 32 cycles",
        }
    }
    pub fn range(self, end: f64) -> Option<(f64, f64)> {
        let end = end.ceil().max(1.);
        match self {
            Self::Live => None,
            Self::Session => Some((0., end)),
            Self::Recent8 => Some(((end - 8.).max(0.), end)),
            Self::Recent32 => Some(((end - 32.).max(0.), end)),
        }
    }
}
#[derive(Clone)]
pub struct Visual {
    pub session: String,
    pub lane: String,
    pub expanded: Vec<String>,
    pub mode: usize,
    pub foxy_slot: Option<u8>,
    pub foxy_active: bool,
    pub embedded: bool,
    pub embedded_visible: bool,
    pub rests: bool,
    pub orbit: bool,
    pub timeline: Timeline,
    pub camera_reframe: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pub agent_port: Option<u16>,
    #[cfg(not(target_arch = "wasm32"))]
    pub music_mcp: Option<nightshade_viewer_core::McpExtension>,
    pub fox_opacity: f32,
    pub label_pixel_ratio: f32,
    pub gain: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    parts_score: Option<(String, u64)>,
    seen_parts: std::collections::BTreeSet<String>,
}
impl Default for Visual {
    fn default() -> Self {
        Self {
            session: String::new(),
            lane: String::new(),
            expanded: vec![],
            mode: 0,
            foxy_slot: None,
            foxy_active: false,
            embedded: false,
            embedded_visible: true,
            rests: false,
            orbit: false,
            timeline: Timeline::Session,
            camera_reframe: 0,
            #[cfg(not(target_arch = "wasm32"))]
            agent_port: None,
            #[cfg(not(target_arch = "wasm32"))]
            music_mcp: None,
            fox_opacity: 0.65,
            label_pixel_ratio: 1.,
            gain: 4.,
            zoom: 1.,
            pan: [0.; 2],
            parts_score: None,
            seen_parts: Default::default(),
        }
    }
}
impl Visual {
    pub fn sync_score(&mut self, s: &Snapshot) -> bool {
        let key = (s.session.clone(), s.generation);
        let changed = self.parts_score.as_ref() != Some(&key);
        if changed {
            self.parts_score = Some(key);
            self.seen_parts.clear();
            self.expanded.clear();
            self.lane.clear();
        }
        for lane in &s.lanes {
            if lane.parts.iter().filter(|p| !p.helper).count() > 1
                && self.seen_parts.insert(lane.id.clone())
            {
                self.expanded.push(lane.id.clone());
            }
        }
        changed
    }
}
pub type Settings = Arc<Mutex<Visual>>;
pub struct Frame {
    pub dj_stage:Option<Arc<Mutex<crate::dj_stage::Stage>>>,
    pub history: Option<Arc<Mutex<crate::session_history::History>>>,
    pub capabilities: Option<rustel_ui_adapter::Capabilities>,
    pub snapshot: Option<Received<Snapshot>>,
    pub audio: Option<Received<AudioFrame>>,
    pub visual: Visual,
}
impl Frame {
    pub fn read(shared: &Shared, settings: &Settings) -> Self {
        Self::read_session(shared, settings, None)
    }
    /// Studio can inspect another scene without changing the stage's selection.
    pub fn read_session(shared: &Shared, settings: &Settings, session: Option<&str>) -> Self {
        let mut visual = settings.lock().unwrap().clone();
        if let Some(session)=session {visual.session=session.into();}
        let state = shared.lock().unwrap();
        let mut snapshot = state
            .sessions
            .get(&visual.session)
            .filter(|s| s.at.elapsed().as_secs_f64() < 3.)
            .cloned();
        let audio = state
            .audio
            .get(&visual.session)
            .filter(|a| {
                a.at.elapsed().as_secs_f64() < 1.
                    && snapshot
                        .as_ref()
                        .is_some_and(|s| s.value.generation == a.value.generation)
            })
            .cloned();
        let dj_stage=if session.is_none() && !visual.foxy_active && visual.session.starts_with("dj-deck-"){state.dj_stage.clone()}else{None};
        if let (Some(stage),Some(received))=(&dj_stage,&mut snapshot) {
            if let Some(transport)=stage.lock().unwrap().transport_for(&received.value.session) {
                std::sync::Arc::make_mut(&mut received.value).transport=Some(transport);
            }
        }        let history=dj_stage.as_ref().map(|stage|stage.lock().unwrap().history.clone()).or_else(||state.history.get(&visual.session).cloned());
        Self {
            dj_stage,
            history,
            capabilities: state.capabilities.get(&visual.session).cloned(),
            snapshot,
            audio,
            visual,
        }
    }
    pub fn projected(&self) -> Option<(Snapshot, f64)> {
        self.project(false)
    }
    pub fn recorded(&self) -> Option<(Snapshot, f64)> {
        self.project(true)
    }
    fn project(&self, recorded: bool) -> Option<(Snapshot, f64)> {
        if let Some(stage)=&self.dj_stage {return stage.lock().unwrap().project(recorded,&self.visual);}
        let s = self.snapshot.as_ref()?;
        let cycle = s.value.display_cycle(s.at.elapsed().as_secs_f64());
        let mut snapshot = std::borrow::Cow::Borrowed(s.value.as_ref());
        if recorded && let Some(history) = &self.history {
            let history = history.lock().unwrap();
            snapshot.to_mut().events = history.visible(1800, self.visual.foxy_slot);
            snapshot.to_mut().lanes = history.lanes.values().cloned().collect();
        }
        if let Some(slot) = self.visual.foxy_slot {
            let snapshot = snapshot.to_mut();
            snapshot
                .events
                .retain(|e| e.ui_visuals & (1_u64 << slot) != 0);
            let lanes: std::collections::HashSet<_> =
                snapshot.events.iter().map(|e| e.lane.clone()).collect();
            snapshot.lanes.retain(|l| lanes.contains(&l.id));
            // A tagged pattern can be one named part of a mixed emitting lane.
            // Do not add idle sibling-part foxes back during lane expansion.
            let parts: std::collections::HashSet<_> = snapshot
                .events
                .iter()
                .map(|e| (e.lane.clone(), e.part.clone()))
                .collect();
            for lane in &mut snapshot.lanes {
                lane.parts
                    .retain(|part| parts.contains(&(lane.id.clone(), part.name.clone())));
            }
        }
        let expanded = if self.visual.foxy_active {
            snapshot
                .lanes
                .iter()
                .filter(|l| l.parts.iter().filter(|p| !p.helper).count() > 1)
                .map(|l| l.id.clone())
                .collect()
        } else {
            self.visual.expanded.clone()
        };
        Some((
            snapshot.with_rests(self.visual.rests).visual_lanes(
                &expanded,
                if self.visual.foxy_active {
                    ""
                } else {
                    &self.visual.lane
                },
            ),
            cycle,
        ))
    }
}
#[cfg(test)]
mod session_selection_tests {
    use super::*;
    #[test]
    fn inspecting_an_unloaded_studio_scene_never_redirects_stage_to_clock() {
        let shared=Arc::new(Mutex::new(crate::state::State::default()));
        for (id,source) in [("dj-deck-1-A","const a=note('c4'); $:a"),("dj-deck-1-B","const b=note('g4'); $:b"),("dj-clock-1","// DJ transport: independent A/B Rustel sessions")] {
            shared.lock().unwrap().receive_snapshot(Snapshot{version:1,session:id.into(),source:source.into(),cps:0.5,..Default::default()});
        }
        let settings=Arc::new(Mutex::new(Visual{session:"dj-deck-1-A".into(),..Default::default()}));
        let preview=Frame::read_session(&shared,&settings,Some("dj-clock-1"));
        assert_eq!(preview.snapshot.unwrap().value.session,"dj-clock-1");
        assert_eq!(Frame::read(&shared,&settings).snapshot.unwrap().value.source,"const a=note('c4'); $:a");
        settings.lock().unwrap().session="dj-deck-1-B".into();
        let _=Frame::read_session(&shared,&settings,Some("dj-clock-1"));
        assert_eq!(Frame::read(&shared,&settings).snapshot.unwrap().value.source,"const b=note('g4'); $:b");
    }
}
/// One source target per emitting const, sharing the stage's part identities.
pub fn const_lanes(snapshot: &Snapshot) -> Vec<music_link::Lane> {
    let expanded=snapshot.lanes.iter().filter(|l|l.parts.iter().any(|p|!p.helper)).map(|l|l.id.clone()).collect::<Vec<_>>();
    snapshot.visual_lanes(&expanded, "").lanes
}
/// Compact navigation labels include arrangement/helper consts as well as voices.
/// Their exact declaration spans keep repeated local names unambiguous.
pub fn source_labels(snapshot: &Snapshot) -> Vec<music_link::Lane> {
    let mut seen=std::collections::BTreeSet::new();
    let labels=snapshot.bindings.iter().filter(|b|b.definition_from<b.definition_to && b.definition_to<=snapshot.source.len() && snapshot.source.is_char_boundary(b.definition_from) && snapshot.source.is_char_boundary(b.definition_to))
        .filter(|b|seen.insert((b.definition_from,b.definition_to)))
        .map(|b|music_link::Lane {
            id:format!("@const:{}:{}",b.definition_from,b.definition_to),
            label:b.name.clone(),source:b.name.clone(),
            line:snapshot.source[..b.definition_from].bytes().filter(|c|*c==b'\n').count()+1,
            parts:vec![music_link::NamedPart{name:b.name.clone(),color:b.color,helper:false}],
            ..Default::default()
        }).collect::<Vec<_>>();
    if labels.is_empty(){const_lanes(snapshot)}else{labels}
}
/// A projected instrument row owns one color across its label and geometry.
pub fn lane_event_color(event: &music_link::Event, lane: &music_link::Lane, index: usize) -> u32 {
    if lane.parts.len()==1 {
        rgb_color(lane.parts[0].color)
    } else {
        event_color(event,index)
    }
}
pub fn event_color(event: &music_link::Event, lane: usize) -> u32 {
    if !event.part.is_empty() {
        let [r, g, b] = event.part_color;
        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    } else {
        COLORS[lane % COLORS.len()]
    }
}
pub fn spiral(age: f64, pitch: f64) -> (f32, f32) {
    let radius = 0.12 + (age + 1.5) * 0.39 + (pitch - 36.) / 48. * 0.08;
    let angle = age * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
    ((angle.cos() * radius) as f32, (angle.sin() * radius) as f32)
}
pub fn wheel(pitch: f64) -> (f32, f32) {
    let angle = pitch.rem_euclid(12.) / 12. * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
    let radius = 0.3 + 0.65 * (pitch - 36.) / 48.;
    ((angle.cos() * radius) as f32, (angle.sin() * radius) as f32)
}

pub fn active_ranges(s: &Snapshot, cycle: f64, lane: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges: Vec<_> = s
        .events
        .iter()
        .filter(|e| {
            (lane.is_empty() || e.lane == lane) && e.cycle <= cycle && e.cycle + e.duration > cycle
        })
        .flat_map(|e| e.context.iter())
        .filter(|(a, b)| {
            a < b
                && *b <= s.source.len()
                && s.source.is_char_boundary(*a)
                && s.source.is_char_boundary(*b)
        })
        .map(|(a, b)| *a..*b)
        .collect();
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<std::ops::Range<usize>> = vec![];
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lane_click_selects_the_named_const_and_keeps_live_colors() {
        let source = "const raices = note(\"c2\").s(\"sine\");\n$: raices._foxy();\n";
        let mut s = Snapshot { source: source.into(), lanes: vec![music_link::Lane {
            id: "#0".into(), line: 2, parts: vec![music_link::NamedPart { name: "raices".into(), color: [64,176,244], helper: false }], ..Default::default()
        }], ..Default::default() };
        crate::provenance::enrich(&mut s);
        let (from,to) = lane_target(&s, &s.lanes[0]).unwrap();
        assert!(s.source[from..to].starts_with("const raices ="));
        assert!(!s.source[from..to].contains("_foxy"));
        let highlights = selected_source_highlights(&s, 0., "", Some((from,to)));
        assert!(highlights.iter().any(|(r,style)| r.start >= from && r.end <= to && style.background_color.is_some()));
        assert!(highlights.iter().any(|(_,style)| style.color.is_some()));
        let binding = s.bindings.iter().find(|b| b.name == "raices").unwrap();
        let expected: gpui_kit::Hsla = gpui_kit::rgb(source_selection_tint(binding.color, false)).into();
        assert!(highlights.iter().filter(|(r,_)| r.start >= from && r.end <= to)
            .all(|(_,style)| style.background_color == Some(expected)));

    }
    #[test]
    fn timeline_presets_keep_the_session_and_bound_recent_windows() {
        assert_eq!(Timeline::Session.range(100.2), Some((0., 101.)));
        assert_eq!(Timeline::Recent8.range(100.2), Some((93., 101.)));
        assert_eq!(Timeline::Recent32.range(100.2), Some((69., 101.)));
        assert_eq!(Timeline::Recent32.range(2.), Some((0., 2.)));
        assert_eq!(Timeline::Session.range(0.), Some((0., 1.)));
        assert_eq!(Timeline::Live.range(100.), None);
    }
    #[test]
    fn inline_foxy_filters_tags_without_changing_the_running_score() {
        let mut tagged = test_event();
        tagged.lane = "#0".into();
        tagged.ui_visuals = 1_u64 << 63;
        tagged.part = "bass".into();
        let mut sibling = test_event();
        sibling.lane = "#1".into();
        let source = Arc::new(Snapshot {
            lanes: vec![
                music_link::Lane {
                    id: "#0".into(),
                    parts: vec![
                        music_link::NamedPart {
                            name: "bass".into(),
                            ..Default::default()
                        },
                        music_link::NamedPart {
                            name: "keys".into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                music_link::Lane {
                    id: "#1".into(),
                    ..Default::default()
                },
            ],
            events: vec![tagged.clone(), sibling],
            ..Default::default()
        });
        let mut frame = Frame {
            dj_stage:None,
            history: None,
            capabilities: None,
            audio: None,
            snapshot: Some(Received {
                value: source.clone(),
                at: web_time::Instant::now(),
            }),
            visual: Visual {
                foxy_slot: Some(63),
                foxy_active: true,
                lane: "#1".into(),
                ..Default::default()
            },
        };
        let (filtered, _) = frame.projected().unwrap();
        assert_eq!(filtered.events.len(), 1);
        assert_eq!(filtered.lanes[0].id, "#0");
        assert_eq!(filtered.lanes.len(), 1);
        assert_eq!(filtered.lanes[0].parts.len(), 1);
        assert_eq!(filtered.lanes[0].parts[0].name, "bass");
        assert_eq!(source.lanes[0].parts.len(), 2);
        assert_eq!(source.events.len(), 2);
        frame.visual.foxy_slot = None;
        assert_eq!(frame.projected().unwrap().0.events.len(), 2);
        let mut browser = serde_json::to_value(&tagged).unwrap();
        browser["ui_visuals"] = serde_json::json!((1_u64 << 63).to_string());
        assert_eq!(
            serde_json::from_value::<music_link::Event>(browser)
                .unwrap()
                .ui_visuals,
            1_u64 << 63
        );
    }
    #[test]
    fn new_scores_expand_named_parts_but_keep_manual_collapses() {
        let mut s = Snapshot {
            session: "test".into(),
            generation: 1,
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                parts: vec![
                    music_link::NamedPart {
                        name: "bass".into(),
                        helper: false,
                        ..Default::default()
                    },
                    music_link::NamedPart {
                        name: "lead".into(),
                        helper: false,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut v = Visual::default();
        assert!(v.sync_score(&s));
        assert_eq!(v.expanded, vec!["#0"]);
        v.expanded.clear();
        assert!(!v.sync_score(&s));
        assert!(v.expanded.is_empty());
        s.generation += 1;
        assert!(v.sync_score(&s));
        assert_eq!(v.expanded, vec!["#0"]);
    }
    #[test]
    fn single_instrument_lanes_do_not_spawn_redundant_character_lanes() {
        let mut visual = Visual::default();
        let snapshot = Snapshot {
            session: "band".into(),
            generation: 1,
            lanes: (0..8)
                .map(|index| music_link::Lane {
                    id: format!("#{index}"),
                    parts: vec![music_link::NamedPart {
                        name: format!("part{index}"),
                        helper: false,
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        visual.sync_score(&snapshot);
        assert!(visual.expanded.is_empty());
        assert_eq!(snapshot.visual_lanes(&visual.expanded, "").lanes.len(), 8);
    }
    #[test]
    fn source_highlights_preserve_utf8_and_merge_overlapping_active_contexts() {
        let mut s = Snapshot {
            source: "écho melody".into(),
            ..Default::default()
        };
        let event = music_link::Event {
            id: 1,
            lane: "#0".into(),
            cycle: 1.,
            duration: 1.,
            context: vec![(0, 2), (1, 3), (0, 5), (200, 300)],
            pitch: Some(60.),
            original_pitch: Some(60.),
            sound: "sine".into(),
            gain: 1.,
            part: String::new(),
            part_color: [0; 3],
            block_label: String::new(),
            rest: false,
            ui_visuals: 0,
            controls: Default::default(),
        };
        s.events.push(event);
        assert_eq!(active_ranges(&s, 1.5, "#0"), vec![0..5]);
        assert!(active_ranges(&s, 3., "#0").is_empty());
        assert!(active_ranges(&s, 1.5, "#1").is_empty());
    }
    #[test]
    fn radial_views_keep_the_original_music_geometry() {
        let a = wheel(60.);
        let b = wheel(72.);
        assert!(a.0.abs() < 0.0001 && b.0.abs() < 0.0001);
        assert!(b.1 < a.1);
        let a = spiral(0., 36.);
        let b = spiral(0.25, 36.);
        assert!(a.0.abs() < 0.0001 && a.1 < 0.);
        assert!(b.0 > 0. && b.1.abs() < 0.0001);
    }
}

pub fn rgb_color([r, g, b]: [u8; 3]) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}
pub fn rgb_channels(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 255) as f32 / 255.,
        ((color >> 8) & 255) as f32 / 255.,
        (color & 255) as f32 / 255.,
    ]
}
pub fn lane_target(s: &Snapshot, lane: &music_link::Lane) -> Option<(usize, usize)> {
    if let Some(target)=lane.id.strip_prefix("@const:") {
        let (from,to)=target.split_once(':')?;
        let (mut from,to)=(from.parse::<usize>().ok()?,to.parse::<usize>().ok()?);
        s.bindings.iter().find(|b|b.definition_from==from && b.definition_to==to)?;
        if from>=to || to>s.source.len() || !s.source.is_char_boundary(from) || !s.source.is_char_boundary(to){return None;}
        let line=s.source[..from].rfind('\n').map_or(0,|i|i+1);
        if matches!(s.source[line..from].trim(),"const"|"let"|"var"){from=line;}
        return Some((from,to));
    }
    let parts: Vec<_> = lane.parts.iter().filter(|p| !p.helper).collect();
    if parts.len() == 1 {
        let parent = music_link::virtual_parent(&lane.id).map_or(lane.id.as_str(), |(parent,_)| parent);
        if let Some(binding) = s.bindings.iter().filter(|b| b.name == parts[0].name
            && b.definition_from < b.definition_to && b.definition_to <= s.source.len())
            .min_by_key(|b| {
                let emitted_here=s.events.iter().filter(|e|e.lane==parent && e.part==parts[0].name)
                    .flat_map(|e|&e.context).any(|(from,to)|*from>=b.definition_from && *to<=b.definition_to && from<to);
                (!emitted_here,b.definition_to-b.definition_from)
            }) {
            let mut from = binding.definition_from;
            let line = s.source[..from].rfind('\n').map_or(0, |i| i + 1);
            if matches!(s.source[line..from].trim(), "const" | "let" | "var") { from = line; }
            return Some((from, binding.definition_to));
        }
    }
    lane.source_range(&s.source)
}
// Blend the const hue into the source pane's dark background, retaining contrast.
fn source_selection_tint(color: [u8; 3], playing: bool) -> u32 {
    let amount = if playing { 36 } else { 25 };
    let base = [8u8, 17, 28];
    rgb_color(std::array::from_fn(|i|
        ((u32::from(color[i]) * amount + u32::from(base[i]) * (100 - amount)) / 100) as u8))
}

pub fn source_highlights(
    s: &Snapshot,
    cycle: f64,
    lane: &str,
) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
    selected_source_highlights(s, cycle, lane, None)
}
pub fn selected_source_highlights(
    s: &Snapshot, cycle: f64, lane: &str, selected: Option<(usize, usize)>,
) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
    let active = active_ranges(s, cycle, lane);
    let selected_color = selected.and_then(|(from, to)| s.bindings.iter()
        .filter(|b| from <= b.definition_from && b.definition_to <= to)
        .min_by_key(|b| to - b.definition_to + b.definition_from - from)
        .map(|b| b.color));
    let mut edges = vec![0, s.source.len()];
    if let Some((from,to)) = selected { edges.extend([from,to]); }
    for b in &s.bindings {
        if b.from < b.to
            && b.to <= s.source.len()
            && s.source.is_char_boundary(b.from)
            && s.source.is_char_boundary(b.to)
        {
            edges.extend([b.from, b.to]);
            if b.definition_from < b.definition_to && b.definition_to <= s.source.len()
                && s.source.is_char_boundary(b.definition_from) && s.source.is_char_boundary(b.definition_to) {
                edges.extend([b.definition_from, b.definition_to]);
            }
        }
    }
    for r in &active {
        edges.extend([r.start, r.end]);
    }
    edges.sort_unstable();
    edges.dedup();
    edges
        .windows(2)
        .filter_map(|w| {
            let color = s
                .bindings
                .iter()
                .find(|b| b.from <= w[0] && b.to >= w[1])
                .map(|b| gpui_kit::rgb(rgb_color(b.color)).into());
            let playing = active.iter().any(|r| r.start <= w[0] && r.end >= w[1]);
            let chosen = selected.is_some_and(|(from,to)| from <= w[0] && to >= w[1]);
            let owner_color = s.bindings.iter()
                .filter(|b| b.definition_from <= w[0] && b.definition_to >= w[1])
                .min_by_key(|b| b.definition_to - b.definition_from)
                .map(|b| b.color);
            let background_color = (playing || chosen).then(|| {
                let tint = if chosen { selected_color.or(owner_color) } else { owner_color }
                    .unwrap_or([96, 148, 200]);
                gpui_kit::rgb(source_selection_tint(tint, playing)).into()
            });
            (color.is_some() || background_color.is_some()).then_some((
                w[0]..w[1],
                gpui_kit::HighlightStyle {
                    color,
                    background_color,
                    ..Default::default()
                },
            ))
        })
        .collect()
}

#[cfg(test)]
pub fn test_event() -> music_link::Event {
    music_link::Event {
        id: 0,
        lane: String::new(),
        cycle: 0.,
        duration: 0.,
        original_pitch: None,
        pitch: None,
        sound: String::new(),
        gain: 1.,
        block_label: String::new(),
        rest: false,
        ui_visuals: 0,
        part: String::new(),
        part_color: [0; 3],
        context: vec![],
        controls: Default::default(),
    }
}
