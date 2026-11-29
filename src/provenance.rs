//! Source identities are recovered from the exact evaluated document, never lane order.
use music_link::{Binding, Definition, NamedPart, Snapshot};
pub fn bindings(source: &str) -> Vec<Binding> {
    crate::source_identity::bindings(source)
        .into_iter()
        .map(|b| Binding {
            name: b.name,
            color: b.color,
            from: b.from,
            to: b.to,
            definition_from: b.definition_from,
            definition_to: b.definition_to,
        })
        .collect()
}

pub fn enrich(snapshot: &mut Snapshot) {
    if snapshot.lanes.iter().any(|lane| lane.source.is_empty() && lane.line > 0) {
        use oxc_span::GetSpan;
        let arena = oxc_allocator::Allocator::default();
        let parsed = oxc_parser::Parser::new(&arena, &snapshot.source, oxc_span::SourceType::mjs()).parse();
        if !parsed.panicked && parsed.diagnostics.is_empty() {
            for statement in &parsed.program.body {
                let span = statement.span();
                let start = span.start as usize;
                let end = span.end as usize;
                let line = snapshot.source[..start].bytes().filter(|b| *b == b'\n').count() + 1;
                for lane in &mut snapshot.lanes {
                    if lane.source.is_empty() && lane.line == line {
                        lane.source = snapshot.source[start..end].to_owned();
                    }
                }
            }
        }
    }
    if snapshot.bindings.is_empty() {
        snapshot.bindings = bindings(&snapshot.source);
    }
    if snapshot.definitions.is_empty() {
        for binding in &snapshot.bindings {
            if snapshot.definitions.iter().any(|d| d.name == binding.name) {
                continue;
            }
            snapshot.definitions.push(Definition {
                name: binding.name.clone(),
                color: binding.color,
                ..Default::default()
            });
        }
    }
    for event in &mut snapshot.events {
        if event.part.is_empty() {
            let identity = event
                .context
                .iter()
                // Runtime contexts run from the emitting transformations back to
                // their shared inputs. Preserve that order: a short chord helper
                // must not steal notes from the instrument derived from it.
                .find_map(|(from, to)| {
                    snapshot
                        .bindings
                        .iter()
                        .filter(|b| {
                            *from >= b.definition_from && *to <= b.definition_to && from < to
                        })
                        .min_by_key(|b| b.definition_to - b.definition_from)
                });
            if let Some(binding) = identity {
                event.part = binding.name.clone();
                event.part_color = binding.color;
            }
        }
        if !event.part.is_empty()
            && let Some(lane) = snapshot.lanes.iter_mut().find(|l| l.id == event.lane)
            && !lane.parts.iter().any(|p| p.name == event.part)
        {
            lane.parts.push(NamedPart {
                name: event.part.clone(),
                color: event.part_color,
                helper: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iife_arrangement_expands_its_local_instrument_constants() {
        let source = include_str!("../demos/Bachata marea de amatista.strudel");
        let all = bindings(source);
        let names = ["bajo", "compas", "voz", "eco", "guira", "manos", "clave", "golpe"];
        let section = source.find("return arrange(").unwrap() + "return arrange([".len();
        let mut snapshot = Snapshot {
            source: source.into(),
            lanes: vec![music_link::Lane { id: "#0".into(), line: source.lines().position(|l|l.starts_with("$: amatista")).unwrap()+1, ..Default::default() }],
            events: names.iter().enumerate().map(|(i,name)| {
                let binding=all.iter().find(|b|b.name==*name && b.from==b.definition_from).unwrap();
                let gain=binding.definition_from+source[binding.definition_from..binding.definition_to].find("gain(").unwrap()+5;
                music_link::Event { id:i as u64, lane:"#0".into(), context:vec![(gain,gain+1),(section,section+1)], ..crate::model::test_event() }
            }).collect(),
            ..Default::default()
        };
        enrich(&mut snapshot);
        let labels=crate::model::source_labels(&snapshot);
        assert_eq!(labels.len(),16,"every const, including arrangement helpers, has its own label");
        for label in &labels {
            let (from,to)=crate::model::lane_target(&snapshot,label).unwrap();
            assert!(source[from..to].contains(&format!("{}=",label.parts[0].name)));
            assert_eq!(label.parts[0].color,music_link::named_color(&label.parts[0].name));
        }
        for (event,name) in snapshot.events.iter().zip(names) {
            assert_eq!(event.part,name);
            assert_eq!(event.part_color,music_link::named_color(name));
        }
        let expanded=snapshot.visual_lanes(&["#0".into()], "");
        assert_eq!(expanded.lanes.len(),8);
        let distinct=expanded.events.iter().map(|e|&e.lane).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(distinct.len(),8);
        for lane in &expanded.lanes {
            let (from,to)=crate::model::lane_target(&snapshot,lane).unwrap();
            assert!(source[from..to].trim_start().starts_with(&format!("const {}=",lane.parts[0].name)));
        }
    }
    #[test]
    fn missing_lane_source_is_recovered_from_exact_multiline_utf8_statement() {
        let source = "// café\nconst melody = note(\"c4\");\n$: melody\n  .s(\"sine\");\n";
        let mut snapshot = Snapshot { source: source.into(), lanes: vec![music_link::Lane { id: "#0".into(), line: 3, ..Default::default() }], ..Default::default() };
        enrich(&mut snapshot);
        assert_eq!(snapshot.lanes[0].source, "$: melody\n  .s(\"sine\");");
        let (from,to) = snapshot.lanes[0].source_range(source).unwrap();
        assert_eq!(&source[from..to], snapshot.lanes[0].source);
    }
    #[test]
    fn emitting_instruments_keep_shared_chords_in_separate_lanes() {
        let source = "const harmony = chord(\"Am9\"); const keys = harmony.s(\"piano\"); const pad = harmony.s(\"strings\"); $: stack(keys, pad);";
        let chord = source.find("Am9").unwrap();
        let events = ["piano", "strings"].map(|sound| {
            let start = source.find(sound).unwrap();
            music_link::Event {
                lane: "#0".into(),
                sound: sound.into(),
                context: vec![(start, start + sound.len()), (chord, chord + 3)],
                ..crate::model::test_event()
            }
        });
        let mut snapshot = Snapshot {
            source: source.into(),
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                ..Default::default()
            }],
            events: events.into(),
            ..Default::default()
        };
        enrich(&mut snapshot);
        assert_eq!(snapshot.events[0].part, "keys");
        assert_eq!(snapshot.events[1].part, "pad");
        assert_eq!(
            snapshot.events[0].part_color,
            music_link::named_color("keys")
        );
        let projected = snapshot.visual_lanes(&["#0".into()], "");
        assert_ne!(projected.events[0].lane, projected.events[1].lane);
        assert!(
            !projected
                .lanes
                .iter()
                .any(|l| l.parts.iter().any(|p| p.name == "harmony"))
        );
        assert_eq!(projected.events.len(), 2);
    }
    #[test]
    fn shadowed_parameters_are_not_colored_as_score_constants() {
        let source = "const bass = note(\"c3\"); const f = bass => bass; $: bass;";
        assert_eq!(
            bindings(source).iter().filter(|b| b.name == "bass").count(),
            2
        );
    }
    #[test]
    fn expanded_local_part_navigates_to_its_own_shadowed_constant() {
        let source="const bass=note('c2'); const piece=(()=>{const bass=note('c4').s('sine'); return bass;})(); $: piece;";
        let note=source.find("c4").unwrap();
        let mut snapshot=Snapshot {source:source.into(),lanes:vec![music_link::Lane{id:"#0".into(),..Default::default()}],events:vec![music_link::Event{lane:"#0".into(),context:vec![(note,note+2)],..crate::model::test_event()}],..Default::default()};
        enrich(&mut snapshot);
        let expanded=snapshot.visual_lanes(&["#0".into()], "");
        let (from,to)=crate::model::lane_target(&snapshot,&expanded.lanes[0]).unwrap();
        assert_eq!(&source[from..to],"bass=note('c4').s('sine')");
    }
    #[test]
    fn exact_utf8_context_colors_named_parts_and_uses() {
        let source = "// const fake = 0\nconst mélodie = note(\"c3\");\n$: mélodie.slow(2);";
        let start = source.find("c3").unwrap();
        let mut s = Snapshot {
            source: source.into(),
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                ..Default::default()
            }],
            events: vec![music_link::Event {
                lane: "#0".into(),
                context: vec![(start, start + 2)],
                ..crate::model::test_event()
            }],
            ..Default::default()
        };
        enrich(&mut s);
        assert_eq!(s.definitions.len(), 1);
        assert_eq!(s.bindings.len(), 2);
        assert_eq!(s.events[0].part, "mélodie");
        assert_eq!(s.events[0].part_color, music_link::named_color("mélodie"));
        assert_eq!(s.lanes[0].parts[0].name, "mélodie");
        assert!(
            s.bindings
                .iter()
                .all(|b| &source[b.from..b.to] == "mélodie")
        );
    }
}
