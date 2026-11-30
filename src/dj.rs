//! DJ queue planning and live equal-power deck mixing. No second audio device.
use crate::dj_score::Track;
use std::sync::Arc;
pub const BPM: f64 = 128.;
pub const TRACKS: [(&str, &str, &str); 8] = [
    (
        "Bachata seda de medianoche",
        "seda",
        include_str!("../demos/Bachata seda de medianoche.strudel"),
    ),
    (
        "Bachata cafe y lluvia",
        "cafe",
        include_str!("../demos/Bachata cafe y lluvia.strudel"),
    ),
    (
        "Bachata cartas de azahar",
        "azahar",
        include_str!("../demos/Bachata cartas de azahar.strudel"),
    ),
    (
        "Bachata marea de amatista",
        "amatista",
        include_str!("../demos/Bachata marea de amatista.strudel"),
    ),
    (
        "Salsa patio de mango",
        "mango",
        include_str!("../demos/Salsa patio de mango.strudel"),
    ),
    (
        "Salsa farol de laton",
        "laton",
        include_str!("../demos/Salsa farol de laton.strudel"),
    ),
    (
        "Salsa puerto de coral",
        "coral",
        include_str!("../demos/Salsa puerto de coral.strudel"),
    ),
    (
        "Salsa reloj de papel",
        "papel",
        include_str!("../demos/Salsa reloj de papel.strudel"),
    ),
];
pub fn default_tracks() -> Arc<Vec<Track>> {
    let mut tracks = TRACKS
        .iter()
        .map(|t| Track::parse(t.0, t.2).expect("bundled DJ score"))
        .collect::<Vec<_>>();
    for (title, source) in crate::dj_demos::DEMOS {
        if !tracks.iter().any(|t| t.title == *title) {
            if let Ok(track) = Track::parse(title, source) {
                tracks.push(track);
            }
        }
    }
    Arc::new(tracks)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub track: usize,
    pub bars: u32,
}
#[derive(Clone, Debug)]
pub struct Plan {
    pub queue: Vec<Entry>,
    pub tracks: Arc<Vec<Track>>,
    pub fade: u32,
    pub starts: Vec<f64>,
    pub total: f64,
}
impl Plan {
    pub fn new(queue: Vec<Entry>, fade: u32) -> Result<Self, String> {
        Self::with_tracks(queue, fade, default_tracks())
    }
    pub fn with_tracks(
        queue: Vec<Entry>,
        fade: u32,
        tracks: Arc<Vec<Track>>,
    ) -> Result<Self, String> {
        if queue.is_empty() || queue.len() > 32 || !(1..=32).contains(&fade) {
            return Err("Queue needs 1–32 songs; overlap needs 1–32 bars".into());
        }
        if queue
            .iter()
            .any(|e| e.track >= tracks.len() || e.bars < fade * 2 || e.bars > 4096)
        {
            return Err("Each song needs at least twice the overlap and at most 4096 bars".into());
        }
        let mut starts = Vec::new();
        let mut at = 0.;
        for (i, e) in queue.iter().enumerate() {
            starts.push(at);
            let duration = e.bars as f64 * (BPM / 240.) / tracks[e.track].dj_cps();
            if duration < fade as f64 * 2. { return Err("Each song must last at least twice the overlap".into()); }
            at += duration;
            if i + 1 < queue.len() {
                at -= fade as f64;
            }
        }
        if at > 16384. {
            return Err("DJ set exceeds 16,384 bars".into());
        }
        Ok(Self {
            tracks,
            queue,
            fade,
            starts,
            total: at,
        })
    }
    /// The committed prefix includes played/on-air songs and a preparation horizon.
    pub fn protected_len(&self, cycle: f64) -> usize {
        let current = self.current(cycle);
        self.starts
            .iter()
            .take_while(|&&start| start <= cycle + 8.)
            .count()
            .max(current + 1)
    }
    pub fn revised(&self, queue: Vec<Entry>, fade: u32, cycle: f64) -> Result<Self, String> {
        self.revised_with_tracks(queue, fade, cycle, self.tracks.clone())
    }
    pub fn revised_with_tracks(
        &self,
        queue: Vec<Entry>,
        fade: u32,
        cycle: f64,
        tracks: Arc<Vec<Track>>,
    ) -> Result<Self, String> {
        if fade != self.fade {
            return Err("Overlap cannot change during playback".into());
        }
        let protected = self.protected_len(cycle);
        if queue.len() < protected || queue[..protected] != self.queue[..protected] {
            return Err(
                "Played, on-air and imminent songs are protected; edit only upcoming songs".into(),
            );
        }
        let next = Self::with_tracks(queue, fade, tracks)?;
        if (0..protected.min(self.queue.len())).any(|i| (self.duration(i)-next.duration(i)).abs()>1e-8) {
            return Err("Tempo of an on-air or imminent song cannot change during playback".into());
        }
        if next
            .starts
            .iter()
            .enumerate()
            .any(|(i, &start)| i >= protected && start <= cycle + 8.)
        {
            return Err("The next transition is already committed; append earlier or wait for the next song".into());
        }
        Ok(next)
    }
    pub fn deck_plan(&self) -> serde_json::Value {
        serde_json::json!({"total":self.total,"songs":self.queue.iter().enumerate().map(|(i,e)|serde_json::json!({"track":e.track,"title":self.tracks[e.track].title,"source":self.tracks[e.track].source,"start":self.starts[i],"bars":e.bars,"cps":self.tracks[e.track].dj_cps()})).collect::<Vec<_>>()})
    }
    pub fn duration(&self, index: usize) -> f64 {
        let entry = &self.queue[index];
        entry.bars as f64 * (BPM / 240.) / self.tracks[entry.track].dj_cps()
    }
    /// The outgoing track remains current until its authored end.
    pub fn current(&self, cycle: f64) -> usize {
        (0..self.queue.len())
            .find(|&i| cycle < self.starts[i] + self.duration(i))
            .unwrap_or(self.queue.len() - 1)
    }
    /// Prefer the louder on-air scene during overlap, then keep following it.
    pub fn visible_index(&self, cycle:f64, crossfader:f32)->usize {
        let current=self.current(cycle);
        if current+1<self.queue.len() && cycle>=self.starts[current+1] {
            let gains=self.gains(cycle,crossfader);
            if gains[(current+1)%2]>gains[current%2]{return current+1;}
        }
        current
    }
    pub fn position(&self, cycle: f64) -> f32 {
        let i = self.current(cycle);
        let end = self.starts[i] + self.duration(i);
        let p = if i + 1 < self.queue.len() {
            ((cycle - (end - self.fade as f64)) / self.fade as f64).clamp(0., 1.)
        } else {
            0.
        };
        if i % 2 == 0 { p as f32 } else { 1. - p as f32 }
    }
    pub fn gains(&self, cycle: f64, x: f32) -> [f32; 2] {
        let theta = x.clamp(0., 1.) * std::f32::consts::FRAC_PI_2;
        let mut g = [theta.cos().max(0.), theta.sin().max(0.)];
        let last = self.queue.len() - 1;
        if cycle >= self.total - self.fade as f64 {
            let p =
                ((cycle - (self.total - self.fade as f64)) / self.fade as f64).clamp(0., 1.) as f32;
            g[last % 2] *= (p * std::f32::consts::FRAC_PI_2).cos().max(0.);
        }
        if cycle >= self.total {
            g = [0., 0.];
        }
        g
    }
    pub fn seconds(&self, bars: f64) -> f64 {
        bars * 240. / BPM
    }
}
pub fn clock(seconds: f64) -> String {
    let n = seconds.max(0.).ceil() as u64;
    format!("{}:{:02}", n / 60, n % 60)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stage_follows_the_louder_on_air_scene_through_each_handoff() {
        let p=plan();
        assert_eq!(p.visible_index(87.,1.),0,"a cued scene is not on air yet");
        assert_eq!(p.visible_index(90.,0.),0);
        assert_eq!(p.visible_index(90.,1.),1,"manual crossfade to B");
        assert_eq!(p.visible_index(96.,1.),1,"B remains selected after A is reused");
        assert_eq!(p.visible_index(178.,0.),2,"next crossfade returns to the new A scene");
    }
    fn plan() -> Plan {
        Plan::new((0..8).map(|track| Entry { track, bars: 96 }).collect(), 8).unwrap()
    }
    #[test]
    fn every_repository_demo_has_a_generic_deck_adapter() {
        for (title, source) in crate::dj_demos::DEMOS {
            crate::dj_score::Track::parse(title, source).unwrap_or_else(|e| panic!("{title}: {e}"));
        }
        assert_eq!(default_tracks().len(), crate::dj_demos::DEMOS.len());
    }
    #[test]
    fn live_queue_edits_keep_the_committed_prefix_and_clock() {
        let p = plan();
        let mut q = p.queue.clone();
        q.swap(1, 2);
        let revised = p.revised(q, 8, 10.).unwrap();
        assert_eq!(revised.starts[0], p.starts[0]);
        assert_eq!(revised.queue[0], p.queue[0]);
        let mut q = p.queue.clone();
        q.remove(0);
        assert!(p.revised(q, 8, 10.).is_err());
        let mut q = p.queue.clone();
        q.swap(1, 2);
        assert!(p.revised(q, 8, 84.).is_err());
        let mut q = p.queue.clone();
        q.swap(2, 3);
        assert!(p.revised(q, 8, 90.).is_ok());
        assert!(p.revised(p.queue.clone(), 4, 10.).is_err());
    }
    #[test]
    fn late_append_cannot_rewrite_an_already_started_final_outro() {
        let p = Plan::new(vec![Entry { track: 0, bars: 96 }], 8).unwrap();
        let q = vec![Entry { track: 0, bars: 96 }, Entry { track: 1, bars: 96 }];
        assert!(p.revised(q.clone(), 8, 70.).is_ok());
        assert!(p.revised(q, 8, 89.).is_err());
    }
    #[test]
    fn queue_overlaps_preserve_song_lengths_and_alternate_decks() {
        let p = plan();
        assert_eq!(p.total, 712.);
        assert_eq!(p.starts[7], 616.);
        for i in 0..7 {
            let cycle = p.starts[i] + 92.;
            let g = p.gains(cycle, p.position(cycle));
            assert!((g[0] - 0.70710677).abs() < 0.0001);
            assert!((g[1] - 0.70710677).abs() < 0.0001);
        }
        assert_eq!(p.current(96.), 1);
        assert_eq!(p.gains(712., 1.), [0., 0.]);
    }
    #[test]
    fn manual_crossfader_changes_live_gains() {
        let p = plan();
        assert_eq!(p.gains(90., 0.), [1., 0.]);
        assert!(p.gains(90., 1.)[0] < 0.00001);
        assert_eq!(p.gains(90., 1.)[1], 1.);
    }
    #[test]
    fn source_tempos_preserve_seconds_and_crossfade_boundaries() {
        let slow=Track::parse("Slow", "// @dj bpm=160 bars=24\nsetcpm(160/4)\n$: note('c4').s('sine')").unwrap();
        let fast=Track::parse("Fast", "// @dj bpm=240 bars=24\nsetcpm(240/4)\n$: note('c4').s('sine')").unwrap();
        let p=Plan::with_tracks(vec![Entry{track:0,bars:24},Entry{track:1,bars:24}],2,Arc::new(vec![slow,fast])).unwrap();
        assert!((p.seconds(p.duration(0))-36.).abs()<1e-8);
        assert!((p.seconds(p.duration(1))-24.).abs()<1e-8);
        assert!((p.seconds(p.total)-(36.+24.-3.75)).abs()<1e-8);
        let midpoint=p.starts[1]+1.;
        let gains=p.gains(midpoint,p.position(midpoint));
        assert!((gains[0]-gains[1]).abs()<1e-6);
        assert_eq!(p.current(p.duration(0)),1);
        assert!((p.deck_plan()["songs"][1]["cps"].as_f64().unwrap()-1.).abs()<1e-8);
    }
    #[test]
    fn invalid_queue_and_overlapping_same_deck_are_refused() {
        assert!(Plan::new(vec![], 8).is_err());
        assert!(Plan::new(vec![Entry { track: 0, bars: 8 }], 8).is_err());
        assert!(
            Plan::new(
                vec![Entry {
                    track: usize::MAX,
                    bars: 96
                }],
                8
            )
            .is_err()
        );
    }
    #[test]
    fn deck_plan_keeps_original_scores_separate() {
        let p = plan();
        let value = p.deck_plan();
        let songs = value["songs"].as_array().unwrap();
        assert_eq!(songs.len(), 8);
        for (i, song) in songs.iter().enumerate() {
            assert_eq!(
                song["source"].as_str().unwrap(),
                &*p.tracks[p.queue[i].track].source
            );
            assert_eq!(song["start"], p.starts[i]);
        }
    }
}
