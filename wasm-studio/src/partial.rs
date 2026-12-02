use oxc_allocator::Allocator;
use oxc_ast::ast::{BindingPattern, LabeledStatement, Statement, VariableDeclaration};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::SourceType;

struct Part { key: String, from: usize, to: usize, pattern: bool }
fn parts(source: &str) -> Result<Vec<Part>, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if parsed.panicked { return Err("Cannot identify the line while the surrounding syntax is incomplete".into()); }
    struct Scan { parts: Vec<Part> }
    impl<'a> Visit<'a> for Scan {
        fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
            let names = declaration.declarations.iter().map(|item| match &item.id {
                BindingPattern::BindingIdentifier(id) => Some(id.name.to_string()), _ => None,
            }).collect::<Option<Vec<_>>>();
            if let Some(names) = names {
                self.parts.push(Part { key:format!("definition:{}",names.join(",")),from:declaration.span.start as usize,to:declaration.span.end as usize,pattern:false });
            }
            walk::walk_variable_declaration(self, declaration);
        }
        fn visit_labeled_statement(&mut self, label: &LabeledStatement<'a>) {
            self.parts.push(Part {key:format!("lane:{}",label.label.name),from:label.span.start as usize,to:label.span.end as usize,pattern:true});
            walk::walk_labeled_statement(self,label);
        }
    }
    let mut scan=Scan {parts:Vec::new()};scan.visit_program(&parsed.program);
    let mut result=scan.parts;
    if !result.iter().any(|p|p.pattern) && let Some(Statement::ExpressionStatement(expression))=parsed.program.body.last() {
        result.push(Part {key:"lane:implicit".into(),from:expression.span.start as usize,to:expression.span.end as usize,pattern:true});
    }
    // Name nested definitions by their enclosing named statements, so an edit to
    // `bajo` inside an arrangement does not apply the rest of that draft block.
    let keys=result.iter().map(|part| {
        let mut parents=result.iter().filter(|parent|parent.from<part.from&&parent.to>=part.to).collect::<Vec<_>>();
        parents.sort_by_key(|parent|parent.from);
        let mut key=parents.iter().map(|parent|parent.key.as_str()).collect::<Vec<_>>().join("/");
        if !key.is_empty(){key.push('/');}key.push_str(&part.key);key
    }).collect::<Vec<_>>();
    let mut occurrences=std::collections::BTreeMap::<String,usize>::new();
    for (part,key) in result.iter_mut().zip(keys) {
        let occurrence=occurrences.entry(key.clone()).or_default();part.key=format!("{key}:{}",*occurrence);*occurrence+=1;
    }
    Ok(result)
}

/// Replace only the statement at the caret in the last applied program.
/// Other draft changes are intentionally excluded from the resulting score.
pub fn merge_line(draft: &str, applied: &str, caret: usize) -> Result<(String, usize), String> {
    if draft.len() > 512*1024 || applied.len() > 512*1024 { return Err("Score exceeds 512 KiB".into()); }
    if caret > draft.len() || !draft.is_char_boundary(caret) { return Err("Invalid editor caret".into()); }
    let draft_parts = parts(draft)?;
    let line_start = draft[..caret].rfind('\n').map_or(0, |at| at+1);
    let line_end = draft[caret..].find('\n').map_or(draft.len(), |at| caret+at);
    let part = draft_parts.iter().filter(|part| (part.from <= caret && caret < part.to)
        || (part.from >= line_start && part.from <= line_end)).min_by_key(|part|part.to-part.from)
        .ok_or("Place the caret on a pattern or named definition to run that line")?;
    let fragment = &draft[part.from..part.to];
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, fragment, SourceType::mjs()).parse();
    if parsed.panicked || !parsed.diagnostics.is_empty() { return Err("The current pattern/definition has incomplete JavaScript".into()); }
    let applied_parts = parts(applied)?;
    let draft_lanes = draft_parts.iter().filter(|p|p.pattern).map(|p|&p.key).collect::<Vec<_>>();
    let applied_lanes = applied_parts.iter().filter(|p|p.pattern).map(|p|&p.key).collect::<Vec<_>>();
    if draft_lanes != applied_lanes { return Err("Use Run after adding, removing, or renaming lanes".into()); }
    let base = applied_parts.iter().find(|p|p.key == part.key).ok_or("Run the whole score once before updating this definition")?;
    let mut source = applied.to_owned(); source.replace_range(base.from..base.to, fragment);
    if source.len() > 512*1024 { return Err("Updated score exceeds 512 KiB".into()); }
    Ok((source, draft[..part.from].bytes().filter(|b|*b==b'\n').count()+1))
}
