//! A bounded visual recording, independent of the scheduler's short live window.
use music_link::{Event, Snapshot};
use std::collections::BTreeMap;
const LIMIT: usize = 16_384;
#[derive(Default)]
pub struct History {
    pub generation: u64,
    pub end: f64,
    pub offset: f64,
    last_cycle: f64,
    pub lanes: BTreeMap<String, music_link::Lane>,
    quantum: f64,
    notes: BTreeMap<(String, String, i32, u64), Event>,
}
impl History {
    pub fn record(&mut self, s: &Snapshot) {
        if self.quantum == 0. {
            *self = Self {
                generation: s.generation,
                quantum: 1. / 256.,
                ..Default::default()
            };
        }
        let cycle = s.display_cycle(0.);
        if self.generation != s.generation || cycle < self.last_cycle - 0.25 {
            self.offset = self.end;
            self.generation = s.generation;
        }
        self.last_cycle = cycle;
        self.end = self.end.max(self.offset + cycle);
        for lane in &s.lanes {
            self.lanes
                .entry(lane.id.clone())
                .and_modify(|old| {
                    for part in &lane.parts {
                        if !old.parts.iter().any(|p| p.name == part.name) {
                            old.parts.push(part.clone());
                        }
                    }
                })
                .or_insert_with(|| lane.clone());
        }
        for e in s.events.iter().filter(|e| !e.rest && e.cycle <= cycle) {
            let mut note = e.clone();
            note.context.clear();
            note.controls.clear();
            note.sound.clear();
            // An active note is recorded only as far as it has actually played.
            note.duration = note.duration.min((cycle - note.cycle).max(0.));
            note.cycle += self.offset;
            self.insert(note);
        }
        // Old detail becomes envelopes, not a sliding window: the beginning of
        // the performance remains represented even during a long session.
        while self.notes.len() > LIMIT {
            let before = self.notes.len();
            self.quantum *= 2.;
            let old = std::mem::take(&mut self.notes);
            for note in old.into_values() {
                self.insert(note);
            }
            if self.notes.len() == before && self.quantum > self.end.max(1.) * 4. {
                break;
            }
        }
    }
    fn insert(&mut self, note: Event) {
        let part = if self.quantum > self.end.max(1.) * 2. {
            String::new()
        } else {
            note.part.clone()
        };
        let key = (
            note.lane.clone(),
            part,
            note.pitch.unwrap_or(-1.).round().clamp(-1., 127.) as i32,
            (note.cycle.max(0.) / self.quantum).floor() as u64,
        );
        self.notes
            .entry(key)
            .and_modify(|old| {
                let end = (old.cycle + old.duration).max(note.cycle + note.duration);
                old.cycle = old.cycle.min(note.cycle);
                old.duration = end - old.cycle;
                old.ui_visuals |= note.ui_visuals;
            })
            .or_insert(note);
    }
    pub fn visible(&self, budget: usize, slot: Option<u8>) -> Vec<Event> {
        let notes: Vec<_> = self
            .notes
            .values()
            .filter(|e| slot.is_none_or(|s| e.ui_visuals & (1 << s) != 0))
            .collect();
        if notes.len() <= budget {
            return notes.into_iter().cloned().collect();
        }
        // Merge distant detail into envelopes instead of dropping notes when
        // the draw budget fills. All played time remains represented.
        let mut width = (self.end / 256.).max(self.quantum);
        let mut pitch_width = 1;
        loop {
            let mut bins: BTreeMap<(String, String, i32, u64), Event> = BTreeMap::new();
            for note in &notes {
                let key = (
                    note.lane.clone(),
                    if pitch_width == 1 {
                        note.part.clone()
                    } else {
                        String::new()
                    },
                    note.pitch.unwrap_or(0.).round().clamp(0., 127.) as i32 / pitch_width,
                    (note.cycle.max(0.) / width) as u64,
                );
                bins.entry(key)
                    .and_modify(|old| {
                        let end = (old.cycle + old.duration).max(note.cycle + note.duration);
                        old.cycle = old.cycle.min(note.cycle);
                        old.duration = end - old.cycle;
                    })
                    .or_insert_with(|| (*note).clone());
            }
            if bins.len() <= budget || pitch_width >= 256 {
                return bins.into_values().collect();
            }
            width *= 2.;
            if width > self.end.max(1.) * 2. {
                pitch_width *= 2;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_old_music_without_recording_future_onsets_or_duplicating_batches() {
        let mut h = History::default();
        let mut s = Snapshot {
            generation: 1,
            cycle: 1.,
            ..Default::default()
        };
        let mut e = crate::model::test_event();
        e.cycle = 0.;
        e.duration = 0.5;
        let mut future = e.clone();
        future.cycle = 2.;
        s.events = vec![e, future];
        h.record(&s);
        h.record(&s);
        assert_eq!(h.visible(2000, None).len(), 1);
        s.cycle = 10.;
        s.events.clear();
        h.record(&s);
        assert_eq!(h.visible(2000, None)[0].cycle, 0.);
        assert_eq!(h.end, 10.);
        s.generation = 2;
        s.cycle = 0.;
        h.record(&s);
        assert_eq!(h.visible(2000, None).len(), 1);
        assert_eq!(h.offset, 10.);
    }
    #[test]
    fn dense_session_stays_bounded_and_overview_keeps_both_ends() {
        let mut h = History::default();
        let mut s = Snapshot {
            generation: 1,
            cycle: 200.,
            ..Default::default()
        };
        for i in 0..20_000 {
            let mut e = crate::model::test_event();
            e.id = i;
            e.cycle = i as f64 / 100.;
            e.duration = 0.005;
            s.events.push(e);
        }
        h.record(&s);
        assert!(h.notes.len() <= LIMIT);
        let visible = h.visible(64, None);
        assert!(visible.len() <= 64);
        assert_eq!(visible.iter().map(|e| e.cycle).reduce(f64::min), Some(0.));
        assert!(
            visible
                .iter()
                .map(|e| e.cycle + e.duration)
                .reduce(f64::max)
                .unwrap()
                > 199.9
        );
    }
}
