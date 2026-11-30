//! Original DJ score documents and editable duration estimates.
use oxc_ast::ast::{CallExpression, Expression};
use oxc_ast_visit::{Visit, walk};
use std::sync::Arc;
pub const MAX_SCENES: usize = if cfg!(target_os = "android") { 64 } else { 32 };
#[derive(Clone, Debug)]
pub struct Track {
    pub title: String,
    pub source: Arc<str>,
    pub bars: u32,
    pub length_source: String,
}
impl Track {
    /// Explicit opt-in to source tempo; existing beatmatched sets keep 128 BPM.
    pub fn dj_cps(&self) -> f64 {
        self.source.lines().filter_map(|line| line.trim().strip_prefix("// @dj "))
            .flat_map(str::split_whitespace).filter_map(|field| field.strip_prefix("bpm="))
            .filter_map(|value| value.parse::<f64>().ok())
            .find(|bpm| bpm.is_finite() && (40.0..=300.0).contains(bpm))
            .unwrap_or(crate::dj::BPM) / 240.0
    }
}
fn comment_length(source: &str) -> Option<(u32, String)> {
    let lines = source
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("//"))
        .collect::<Vec<_>>();
    for line in &lines {
        if let Some(tag) = line.split_once("@dj ").map(|(_, s)| s) {
            if let Some(text) = tag
                .split_once("bars=")
                .map(|(_, s)| s.split_whitespace().next().unwrap_or(""))
            {
                if let Ok(bars) = text.parse::<u32>() {
                    return Some((bars, "explicit @dj bars comment".into()));
                }
            }
            if let Some(text) = tag
                .split_once("duration=")
                .map(|(_, s)| s.split_whitespace().next().unwrap_or(""))
            {
                let parts = text
                    .split(':')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if parts.len() == 2 && parts[1] < 60 {
                    let secs = parts[0] as f64 * 60. + parts[1] as f64;
                    return Some((
                        (secs * crate::dj::BPM / 240.).ceil() as u32,
                        "explicit @dj duration comment, rounded to whole bars".into(),
                    ));
                }
            }
        }
    }
    let mut declared = Vec::new();
    for line in lines {
        let words = line.split_whitespace().collect::<Vec<_>>();
        for pair in words.windows(2) {
            if matches!(
                pair[1].trim_matches(|c: char| !c.is_alphabetic()),
                "bar" | "bars"
            ) {
                if let Ok(n) = pair[0]
                    .trim_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u32>()
                {
                    // Ignore explanations such as "1 cycle = 1 bar". A short
                    // intentional song can use the explicit @dj directive.
                    if n >= 16 {
                        declared.push(n);
                    }
                }
            }
        }
    }
    declared
        .into_iter()
        .max()
        .map(|n| (n, "bar-count comment — editable".into()))
}
#[derive(Default)]
struct Forms {
    lengths: Vec<f64>,
}
impl<'a> Visit<'a> for Forms {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if matches!(&call.callee,Expression::Identifier(id) if id.name=="arrange") {
            let total = call
                .arguments
                .iter()
                .map(|arg| {
                    let Expression::ArrayExpression(section) = arg.as_expression()? else {
                        return None;
                    };
                    let Expression::NumericLiteral(n) =
                        section.elements.first()?.as_expression()?
                    else {
                        return None;
                    };
                    (n.value.is_finite() && n.value > 0.).then_some(n.value)
                })
                .collect::<Option<Vec<_>>>();
            if let Some(parts) = total {
                if !parts.is_empty() {
                    self.lengths.push(parts.iter().sum());
                }
            }
        }
        walk::walk_call_expression(self, call);
    }
}
impl Track {
    pub fn parse(title: &str, source: &str) -> Result<Self, String> {
        if title.trim().is_empty() || title.len() > 256 || source.len() > 256 * 1024 {
            return Err("Score needs a title and at most 256 KiB of source".into());
        }
        let arena = oxc_allocator::Allocator::default();
        let parsed = oxc_parser::Parser::new(&arena, source, oxc_span::SourceType::mjs()).parse();
        if parsed.panicked || !parsed.diagnostics.is_empty() {
            return Err(format!("Score syntax: {:?}", parsed.diagnostics));
        }
        let mut forms = Forms::default();
        forms.visit_program(&parsed.program);
        let (bars, length_source) = comment_length(source).unwrap_or_else(|| {
            let form = forms.lengths.into_iter().reduce(f64::max);
            match form {
                Some(n) if n >= 16. && n <= 4096. => (
                    n.ceil() as u32,
                    "literal arrange() form estimate — editable".into(),
                ),
                _ => (
                    96,
                    "default length — looping pattern has no declared ending".into(),
                ),
            }
        });
        if !(1..=4096).contains(&bars) {
            return Err("Declared song length must be 1–4096 bars".into());
        }
        Ok(Self {
            title: title.trim().into(),
            source: Arc::from(source),
            bars,
            length_source,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explanatory_and_per_song_comments_do_not_hide_the_whole_form() {
        assert_eq!(
            Track::parse("a", "// 1 cycle = 1 bar\n// 96 bars = 3:06\n$: s('bd')")
                .unwrap()
                .bars,
            96
        );
        assert_eq!(
            Track::parse("a", "// 96 bars per song\n// 712 bars per set\n$: s('bd')")
                .unwrap()
                .bars,
            712
        );
    }
    #[test]
    fn original_documents_are_kept_without_wrappers() {
        for source in [
            "setcpm(120/4)\nconst p=note('c4');\na: p.s('sine')\n$: s('hh*4')",
            "s('bd*4')",
            "await samples('github:tidalcycles/dirt-samples');\n$: s('bd')",
        ] {
            assert_eq!(&*Track::parse("test", source).unwrap().source, source);
        }
    }
    #[test]
    fn authored_lengths_override_estimates_and_loops_remain_explicit() {
        assert_eq!(
            Track::parse("a", "// @dj bars=48\n$: arrange([16,s('bd')],[16,s('hh')])")
                .unwrap()
                .bars,
            48
        );
        assert_eq!(
            Track::parse("a", "// @dj duration=3:00\n$: s('bd')")
                .unwrap()
                .bars,
            96
        );
        assert_eq!(
            Track::parse("a", "$: arrange([8,s('bd')],[24,s('hh')])")
                .unwrap()
                .bars,
            32
        );
        assert!(
            Track::parse("a", "s('bd*4')")
                .unwrap()
                .length_source
                .starts_with("default")
        );
    }
}
