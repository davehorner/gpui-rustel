//! Transport edits change the score itself, so evaluating it keeps the chosen tempo.
use music_link::TempoSettings;
use oxc_allocator::Allocator;
use oxc_ast::ast::CallExpression;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};

pub fn read(source: &str, cps: f64) -> TempoSettings {
    for line in source.lines().filter_map(|l| l.trim().strip_prefix("// @tempo ")) {
        let mut t = TempoSettings { bpm: cps * 240., top: 4, bottom: 4 };
        for field in line.split_whitespace() {
            if let Some(v)=field.strip_prefix("bpm=") { t.bpm=v.parse().unwrap_or(t.bpm); }
            if let Some(v)=field.strip_prefix("top=") { t.top=v.parse().unwrap_or(4); }
            if let Some(v)=field.strip_prefix("bottom=") { t.bottom=v.parse().unwrap_or(4); }
        }
        if t.validate().is_ok() { return t; }
    }
    TempoSettings { bpm: (cps * 240.).clamp(1.,1000.), top: 4, bottom: 4 }
}

pub fn rewrite(source: &str, tempo: &TempoSettings) -> Result<String,String> {
    tempo.validate().map_err(str::to_owned)?;
    let arena=Allocator::default();
    let parsed=Parser::new(&arena,source,SourceType::mjs()).parse();
    if parsed.panicked || !parsed.diagnostics.is_empty() { return Err("Fix score syntax before changing tempo".into()); }
    struct Calls { spans: Vec<(usize,usize,bool)> }
    impl<'a> Visit<'a> for Calls {
        fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
            if let Some(id)=call.callee.get_identifier_reference()
                && matches!(id.name.as_str(),"setcpm"|"setcps") {
                let span=call.span();self.spans.push((span.start as usize,span.end as usize,id.name=="setcps"));
            }
            walk::walk_call_expression(self,call);
        }
    }
    let mut calls=Calls{spans:vec![]};calls.visit_program(&parsed.program);
    let bpm=number(tempo.bpm);
    let expr=if tempo.bottom==4 { format!("{bpm}/{}",tempo.top) }
        else { format!("{bpm}*{}/(4*{})",tempo.bottom,tempo.top) };
    let mut text=source.to_owned();
    for &(from,to,cps) in calls.spans.iter().rev() {
        text.replace_range(from..to,&if cps {format!("setcps(({expr})/60)")} else {format!("setcpm({expr})")});
    }
    if calls.spans.is_empty() {text=format!("setcpm({expr})\n{text}");}
    let bars=source.lines().find_map(|l| l.split_once("@dj bars=").and_then(|(_,v)|v.split_whitespace().next()?.parse::<f64>().ok()));
    let duration=bars.map(|bars| {let seconds=(bars/tempo.cps()).round() as u64;format!("{}:{:02}",seconds/60,seconds%60)});
    let previous=read(source,0.5);
    let mut lines=Vec::new();
    for line in text.lines() {
        if line.trim().starts_with("// @tempo ") {continue;}
        let mut line=line.to_owned();
        if line.trim_start().starts_with("//") {
            if line.to_ascii_lowercase().contains("bpm") || line.to_ascii_lowercase().contains("meter") || line.to_ascii_lowercase().contains("time signature") {
                line=line.replace(&format!("{}/{}",previous.top,previous.bottom),&format!("{}/{}",tempo.top,tempo.bottom));
            }
            if let Some(bpm_at)=line.to_ascii_uppercase().find(" BPM") {
                let start=line[..bpm_at].rfind(|c:char| !(c.is_ascii_digit()||c=='.')).map_or(0,|p|p+1);
                if start<bpm_at {line.replace_range(start..bpm_at,&bpm);}
            }
            if let Some(duration)=&duration && let Some(at)=line.find("approximately ") {
                let start=at+"approximately ".len();let end=line[start..].find(|c:char|!(c.is_ascii_digit()||c==':')).map_or(line.len(),|n|start+n);
                line.replace_range(start..end,duration);
            }
        }
        lines.push(line);
    }
    let newline=if source.contains("\r\n") {"\r\n"}else{"\n"};
    Ok(format!("// @tempo bpm={bpm} top={} bottom={}{}{}{}",tempo.top,tempo.bottom,newline,lines.join(newline),newline))
}
fn number(n:f64)->String {format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn tempo_changes_are_persistent_and_idempotent() {
        let source="// 122 BPM | 4/4 | 80 bars / approximately 2:37\n// @dj bars=80\nsetcpm(122/4)\nconst s = 'setcpm(9)';\n$: note('c4')\n";
        let t=TempoSettings{bpm:100.,top:6,bottom:8};let updated=rewrite(source,&t).unwrap();
        assert!(updated.contains("100 BPM | 6/8"));assert!(updated.contains("approximately 2:24"));
        assert!(updated.contains("setcpm(100*8/(4*6))"));assert!(updated.contains("'setcpm(9)'"));
        assert_eq!(rewrite(&updated,&t).unwrap(),updated);let got=read(&updated,0.5);assert_eq!((got.bpm,got.top,got.bottom),(100.,6,8));
    }
    #[test] fn missing_tempo_and_cps_scores_are_supported() {
        let t=TempoSettings{bpm:90.,top:3,bottom:4};
        assert!(rewrite("$: s('bd')",&t).unwrap().contains("setcpm(90/3)"));
        assert!(rewrite("setcps(0.5); $: s('bd')",&t).unwrap().contains("setcps((90/3)/60)"));
        assert!(rewrite("note(",&t).is_err());
    }
}

/// Source edits are private host controls and are intentionally skipped on the
/// normal hub wire. The same-page browser event must carry them explicitly.
pub fn encode_browser_command(command: &music_link::Command) -> Result<String,serde_json::Error> {
    let mut value=serde_json::to_value(command)?;
    if let Some(source)=&command.source_update {value["source_update"]=serde_json::Value::String(source.clone());}
    serde_json::to_string(&value)
}
#[cfg(test)] mod browser_command_tests {
    #[test]
    fn browser_event_carries_rewrite_while_hub_wire_keeps_it_private() {
        let mut command=crate::bridge::command();
        command.source_update=Some("// 100 BPM\nsetcpm(100/3)\n$: note('c4')".into());
        command.tempo=Some(music_link::TempoSettings{bpm:100.,top:3,bottom:4});
        let hub=serde_json::to_value(&command).unwrap();assert!(hub.get("source_update").is_none());
        let local:serde_json::Value=serde_json::from_str(&super::encode_browser_command(&command).unwrap()).unwrap();
        assert_eq!(local["source_update"],command.source_update.unwrap());
        assert_eq!(local["tempo"]["bpm"],100.);
    }
}
