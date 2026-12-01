pub(crate) mod ast;
mod rusk_grammar;

#[allow(warnings)]
mod rusk_grammar_trait {
    include!(concat!(env!("OUT_DIR"), "/rusk_grammar_trait.rs"));
}

#[allow(warnings)]
mod rusk_parser {
    include!(concat!(env!("OUT_DIR"), "/rusk_parser.rs"));
}

use self::{rusk_grammar::RuskGrammar, rusk_grammar_trait::Rusk};
use std::path::Path;

pub(crate) fn parse_cst<'source>(
    source: &'source str,
    path: &Path,
) -> Result<Rusk<'source>, String> {
    let mut grammar = RuskGrammar::default();
    rusk_parser::parse(source, path, &mut grammar)
        .map_err(|error| format!("{}: syntax error: {error}", path.display()))?;
    Ok(grammar.root.expect("a successful parse produces a root"))
}
