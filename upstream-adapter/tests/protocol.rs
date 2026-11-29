use music_link::{Command, TransportCommand};
use rustel_ui_adapter::{Adapter, Config, Hosted, Output};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
fn command(session: &str, generation: u64, request: &str) -> Command {
    Command {
        studio_direct: false,
        session: session.into(),
        generation,
        request: request.into(),
        lane: "#0".into(),
        dj_seek: None,
        dj_mix: None,
        master_gain: None,
        demo: None,
        tempo: None,
        deck_plan: None, source_refresh: None,
        source_update: None,
        transport: None,
        semitones: 0,
        solo: None,
    }
}
fn layout(source: &str, generation: u64) -> String {
    json!({"ui_layout":{"version":2,"generation":generation,"source_revision":format!("{:x}",Sha256::digest(source.as_bytes())),"lanes":[{"id":0,"label":"bass","line":1}]}}).to_string()
}
#[test]
fn source_generation_and_control_semantics() {
    let source = "bass: note(\"c3\").s(\"sine\")";
    let mut a = Adapter::new("test".into(), source.into(), 1);
    a.ingest(&layout(source, 1)).unwrap();
    assert_eq!(a.snapshot.source, source);
    let mut c = command("test", a.snapshot.generation, "pause");
    c.transport = Some(TransportCommand::Pause);
    assert!(a.encode(c).unwrap_err().contains("not pause"));
    let mut c = command("test", a.snapshot.generation, "solo");
    c.solo = Some(true);
    let value = a.encode(c).unwrap();
    assert_eq!(value["ui_control"]["generation"], 1);
    assert_eq!(value["ui_control"]["kind"], "lane_solo");
    a.ingest(
        &json!({"ui_control_ack":{"version":1,"request":"solo","accepted":true,"generation":2}})
            .to_string(),
    )
    .unwrap();
    a.ingest(&layout(source, 2)).unwrap();
    assert_eq!(a.snapshot.solo_lane.as_deref(), Some("#0"));
    let mut clear = command("test", a.snapshot.generation, "clear-solo");
    clear.lane.clear();
    clear.solo = Some(false);
    assert!(a.encode(clear).unwrap()["ui_control"]["lane"].is_null());
    let mut source_edit = command("test", a.snapshot.generation, "edit");
    source_edit.source_update = Some("changed".into());
    assert!(
        a.encode(source_edit)
            .unwrap_err()
            .contains("Source rewriting")
    );
    assert!(a.encode(command("test", 1, "stale")).is_err());
    a.ingest(&layout("different source", 3)).unwrap();
    assert!(a.snapshot.source.is_empty());
    assert!(a.snapshot.file_error.is_some());
}
#[test]
fn real_accepted_voice_fields_are_not_invented_provenance() {
    let mut a = Adapter::new("test".into(), "écho".into(), 1);
    a.ingest(&layout("écho", 1)).unwrap();
    let value = json!({"ui_events":{"version":2,"generation":1,"source_revision":a.revision,"cycle":0.,"cps":0.5,"events":[{"onset_id":0,"whole_begin":"0/1","duration_seconds":0.5,"frequency_hz":440.,"gain":0.2,"lane":0,"sound":"sine","ui_visuals":8,"context":[[0,2],[1,3]]}]}});
    let output = a.ingest(&value.to_string()).unwrap();
    assert!(matches!(output.first(), Some(Output::Snapshot(_))));
    let e = &a.snapshot.events[0];
    assert_eq!(e.pitch, Some(69.));
    assert_eq!(e.ui_visuals, 8);
    assert_eq!(e.original_pitch, None);
    assert!(e.part.is_empty());
    assert_eq!(e.context, vec![(0, 2)]);
    assert_eq!(e.duration, 0.25);
    let mut stale = value;
    stale["ui_events"]["generation"] = json!(9);
    assert!(a.ingest(&stale.to_string()).unwrap().is_empty());
}
#[test]
fn preserves_individual_visual_audio_analysis() {
    let mut adapter = Adapter::new("test".into(), "$: s(\"sine\")".into(), 1);
    adapter.ingest(&layout("$: s(\"sine\")", 1)).unwrap();
    let output = adapter.ingest(&json!({"ui_audio": {
        "version":1,"generation":1,"sequence":3,"stream_id":1,"epoch":1,"end_frame":512,
        "sample_rate":48000,"device_time":0.1,"scope":vec![0.;512],"spectrum":vec![-100.;512],
        "visuals":[{"slot":3,"scope":vec![0.25;512],"spectrum":vec![-24.;512]}]
    }}).to_string()).unwrap();
    let Output::Audio(audio) = &output[0] else {
        panic!("expected audio")
    };
    assert_eq!(audio.visuals[0].slot, 3);
    assert_eq!(audio.visuals[0].scope[0], 0.25);
    assert!(audio.valid());
}
#[test]
fn accepted_controls_publish_the_new_generation_before_acknowledging() {
    let source = "$: s(\"sine\")";
    let mut adapter = Adapter::new("test".into(), source.into(), 1);
    adapter.ingest(&layout(source, 1)).unwrap();
    let mut c = command("test", adapter.snapshot.generation, "transpose");
    c.semitones = 2;
    adapter.encode(c).unwrap();
    let output=adapter.ingest(&json!({"ui_control_ack":{"version":1,"request":"transpose","accepted":true,"generation":2}}).to_string()).unwrap();
    assert!(matches!(&output[0],Output::Snapshot(s) if s.generation==(1<<32)|2));
    assert!(matches!(&output[1],Output::Response(r) if r.accepted));
    assert!(adapter.ingest(&layout(source, 1)).unwrap().is_empty());
    let next = adapter
        .encode(command("test", adapter.snapshot.generation, "next"))
        .unwrap();
    assert_eq!(next["ui_control"]["generation"], 2);
}
#[test]
#[ignore = "requires RUSTEL_UPSTREAM_EXE pointing at a device-audio,midi upstream build"]
fn owned_upstream_process_streams_and_acknowledges() {
    let executable =
        PathBuf::from(std::env::var_os("RUSTEL_UPSTREAM_EXE").expect("RUSTEL_UPSTREAM_EXE"));
    let root = std::env::temp_dir().join(format!("rustel-ui-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let score = root.join("test.strudel");
    std::fs::write(
        &score,
        "bass: note(\"c3 e3 g3 b3\").s(\"sine\").gain(0.1).scope()\n",
    )
    .unwrap();
    let hosted = Hosted::spawn(Config {
        executable,
        score,
        silent: true,
        demo_dir: None,
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut snapshot = None;
    let mut audio = false;
    while Instant::now() < deadline
        && (!audio
            || snapshot
                .as_ref()
                .is_none_or(|s: &music_link::Snapshot| s.events.is_empty()))
    {
        if let Ok(output) = hosted.events.recv_timeout(Duration::from_millis(100)) {
            match output {
                Output::Snapshot(s) => snapshot = Some(*s),
                Output::Audio(a) => {
                    assert!(a.valid());
                    assert!(a.sides.is_empty());
                    audio = true;
                }
                Output::Status(s) => eprintln!("{s}"),
                _ => {}
            }
        }
    }
    let snapshot = snapshot.unwrap();
    assert!(!snapshot.events.is_empty());
    assert!(audio);
    // Exercise the actual CLI protocol, not just JSON encoding. An outdated
    // executable silently ignored this command and left Studio's fader inert.
    for (request,gain) in [("master-mute",0.),("master-quiet",0.25),("master-reset",1.)] {
        let mut c=command(&snapshot.session,snapshot.generation,request);
        c.master_gain=Some(gain);hosted.send(c).unwrap();
        let deadline=Instant::now()+Duration::from_secs(5);
        let mut acknowledged=false;
        while Instant::now()<deadline {
            if let Ok(Output::Response(r))=hosted.events.recv_timeout(Duration::from_millis(100))
                && r.request==request {assert!(r.accepted,"{}",r.message);acknowledged=true;break;}
        }
        assert!(acknowledged,"runtime did not acknowledge {request}");
    }
    let mut c = command(&snapshot.session, snapshot.generation, "transpose");
    c.semitones = 7;
    hosted.send(c).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut accepted = false;
    while Instant::now() < deadline {
        if let Ok(Output::Response(r)) = hosted.events.recv_timeout(Duration::from_millis(100))
            && r.request == "transpose"
        {
            assert!(r.accepted, "{}", r.message);
            accepted = true;
            break;
        }
    }
    assert!(accepted);
    drop(hosted);
}

#[test]
#[ignore = "requires RUSTEL_UPSTREAM_EXE; switches real watched scores"]
fn demo_switch_is_acknowledged_and_does_not_rewrite_scores() {
    let executable = std::env::var_os("RUSTEL_UPSTREAM_EXE")
        .expect("RUSTEL_UPSTREAM_EXE")
        .into();
    let root = std::env::temp_dir().join(format!("rustel-demo-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let first = "bass: note(\"c3 e3\").s(\"sine\").gain(0.1).scope()\n";
    let second = "lead: note(\"c5 g5\").s(\"triangle\").gain(0.1).scope()\n";
    let score = root.join("first.strudel");
    std::fs::write(&score, first).unwrap();
    std::fs::write(root.join("second.strudel"), second).unwrap();
    let hosted = Hosted::spawn(Config {
        executable,
        score: score.clone(),
        silent: true,
        demo_dir: Some(root.clone()),
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let snapshot = loop {
        assert!(Instant::now() < deadline);
        if let Ok(Output::Snapshot(s)) = hosted.events.recv_timeout(Duration::from_millis(100))
            && !s.events.is_empty()
        {
            break s;
        }
    };
    assert!(snapshot.demos.contains(&"second.strudel".to_owned()));
    let mut c = command(&snapshot.session, snapshot.generation, "demo");
    c.demo = Some("second.strudel".into());
    c.lane.clear();
    hosted.send(c).unwrap();
    let mut accepted = false;
    let mut changed = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline && !(accepted && changed) {
        match hosted.events.recv_timeout(Duration::from_millis(100)) {
            Ok(Output::Response(r)) if r.request == "demo" => {
                assert!(r.accepted, "{}", r.message);
                accepted = true;
            }
            Ok(Output::Snapshot(s)) if s.demo == "second.strudel" && !s.events.is_empty() => {
                assert!(s.generation > snapshot.generation);
                assert_eq!(s.source, second);
                changed = true;
            }
            _ => {}
        }
    }
    assert!(accepted && changed);
    assert_eq!(std::fs::read_to_string(&score).unwrap(), first);
    assert_eq!(
        std::fs::read_to_string(root.join("second.strudel")).unwrap(),
        second
    );
    let mut stale = command(&snapshot.session, snapshot.generation, "old-demo");
    stale.demo = Some("first.strudel".into());
    hosted.send(stale).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut rejected = false;
    while Instant::now() < deadline {
        if let Ok(Output::Response(r)) = hosted.events.recv_timeout(Duration::from_millis(100))
            && r.request == "old-demo"
        {
            assert!(!r.accepted);
            rejected = true;
            break;
        }
    }
    assert!(rejected);
    drop(hosted);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn master_gain_is_generation_checked_and_never_transposes_a_lane() {
    let source = r#"$: note("c3").s("sine")"#;
    let mut a = Adapter::new("test".into(), source.into(), 1);
    a.ingest(&layout(source, 1)).unwrap();
    for (id, gain) in [("mute", 0.0), ("boost", 2.0), ("max", 1584.8932)] {
        let mut c = command("test", a.snapshot.generation, id);
        c.master_gain = Some(gain);
        c.lane.clear();
        let value = a.encode(c).unwrap();
        assert_eq!(value["ui_control"]["kind"], "master_gain");
        assert_eq!(value["ui_control"]["gain"], json!(gain));
        a.ingest(&json!({"ui_control_ack":{"version":1,"request":id,"accepted":true,"generation":1}}).to_string()).unwrap();
        assert_eq!(a.snapshot.lanes[0].transpose, 0);
    }
    let mut c = command("test", 0, "stale"); c.master_gain = Some(0.0);
    assert!(a.encode(c).is_err());
    let mut c = command("test", a.snapshot.generation, "invalid"); c.master_gain = Some(f32::INFINITY);
    assert!(a.encode(c).is_err());
}

#[test]
fn dj_mix_and_cue_are_guarded_and_do_not_transpose_lanes() {
    let source=r#"$: note("c3").s("sine")"#;
    let mut a=Adapter::new("test".into(),source.into(),1);a.ingest(&layout(source,1)).unwrap();
    let mut mix=command("test",a.snapshot.generation,"djmix");mix.dj_mix=Some([0.2,0.8]);mix.lane.clear();
    let v=a.encode(mix).unwrap();assert_eq!(v["ui_control"]["kind"],"dj_mix");assert_eq!(v["ui_control"]["gains"],json!([0.2f32,0.8f32]));
    a.ingest(&json!({"ui_control_ack":{"version":1,"request":"djmix","accepted":true,"generation":1}}).to_string()).unwrap();
    assert_eq!(a.snapshot.lanes[0].transpose,0);
    let mut seek=command("test",a.snapshot.generation,"cue");seek.dj_seek=Some(88.);seek.lane.clear();assert_eq!(a.encode(seek).unwrap()["ui_control"]["cycle"],88.);
    let mut bad=command("test",a.snapshot.generation,"bad");bad.dj_mix=Some([f32::NAN,0.]);assert!(a.encode(bad).is_err());
    let mut stale=command("test",0,"stale");stale.dj_mix=Some([1.,0.]);assert!(a.encode(stale).is_err());
}
