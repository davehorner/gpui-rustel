//! Source identities shared by the native stage and browser Studio.
#[path = "../vendor/music-link/src/colors.rs"]
mod colors;
use colors::named_color;
#[derive(Clone, Debug)]
pub struct Binding {
    pub name: String,
    pub color: [u8; 3],
    pub from: usize,
    pub to: usize,
    pub definition_from: usize,
    pub definition_to: usize,
}
use oxc_allocator::Allocator;
use oxc_ast::ast::{BindingPattern, VariableDeclarator};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::{Scoping, SemanticBuilder};
use oxc_span::SourceType;

pub fn bindings(source: &str) -> Vec<Binding> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if parsed.panicked || !parsed.diagnostics.is_empty() {
        return vec![];
    }
    let semantic = SemanticBuilder::new().build(&parsed.program).semantic;
    // Walk lexical declarations, including score parts inside IIFEs. Function
    // parameters are deliberately excluded; references are resolved by symbol,
    // so a shadowing parameter cannot borrow an unrelated constant's identity.
    struct Declarations {
        bindings: Vec<Binding>,
    }
    impl<'a> Visit<'a> for Declarations {
        fn visit_variable_declarator(&mut self, item: &VariableDeclarator<'a>) {
            if let BindingPattern::BindingIdentifier(name) = &item.id {
                self.bindings.push(Binding {
                    name: name.name.to_string(),
                    color: named_color(name.name.as_str()),
                    from: name.span.start as usize,
                    to: name.span.end as usize,
                    definition_from: item.span.start as usize,
                    definition_to: item.span.end as usize,
                });
            }
            walk::walk_variable_declarator(self, item);
        }
    }
    let mut declarations = Declarations { bindings: vec![] };
    declarations.visit_program(&parsed.program);
    let mut result = declarations.bindings;
    // Reference spans let the editor color uses as well as declarations. The semantic
    // identity of emitted events comes from their runtime source contexts below.
    struct References<'r> {
        declarations: &'r [Binding],
        scoping: &'r Scoping,
        uses: Vec<Binding>,
    }
    impl<'a> Visit<'a> for References<'_> {
        fn visit_identifier_reference(&mut self, id: &oxc_ast::ast::IdentifierReference<'a>) {
            if let Some(symbol) = id
                .reference_id
                .get()
                .and_then(|id| self.scoping.get_reference(id).symbol_id())
                && let span = self.scoping.symbol_span(symbol)
                && let Some(binding) = self
                    .declarations
                    .iter()
                    .find(|b| b.from == span.start as usize && b.to == span.end as usize)
            {
                self.uses.push(Binding {
                    from: id.span.start as usize,
                    to: id.span.end as usize,
                    ..binding.clone()
                });
            }
            walk::walk_identifier_reference(self, id);
        }
    }
    let mut references = References {
        declarations: &result,
        scoping: semantic.scoping(),
        uses: vec![],
    };
    references.visit_program(&parsed.program);
    let uses = references.uses;
    result.extend(uses);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_uses_resolve_to_their_own_declaration_not_a_shadowed_name() {
        let source = "const bass=note('c2'); const piece=(()=>{const bass=note('c4'); const voice=bass.s('sine'); return stack(voice)})(); const f=bass=>bass; $:stack(piece,bass);";
        let identities = bindings(source);
        let inner = source.find("bass=note('c4')").unwrap();
        let inner_use = source.find("bass.s").unwrap();
        assert_eq!(
            identities
                .iter()
                .find(|b| b.from == inner_use)
                .unwrap()
                .definition_from,
            inner
        );
        let outer_use = source.rfind("bass").unwrap();
        assert_eq!(
            identities
                .iter()
                .find(|b| b.from == outer_use)
                .unwrap()
                .definition_from,
            source.find("bass").unwrap()
        );
        let parameter = source.find("bass=>bass").unwrap();
        assert!(
            !identities
                .iter()
                .any(|b| b.from >= parameter && b.from < parameter + 10)
        );
    }
}
