use self::{rusk_grammar::RuskGrammar, rusk_grammar_trait::Rusk};
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/parol_modules.rs"));

mod rusk_grammar {
    use super::rusk_grammar_trait::{Rusk, RuskGrammarTrait};

    #[derive(Default)]
    pub(crate) struct RuskGrammar<'source> {
        pub(crate) root: Option<Rusk<'source>>,
    }

    impl<'source> RuskGrammarTrait<'source> for RuskGrammar<'source> {
        fn rusk(&mut self, root: &Rusk<'source>) -> parol_runtime::Result<()> {
            self.root = Some(root.clone());
            Ok(())
        }
    }
}

pub(crate) fn parse_cst<'source>(
    source: &'source str,
    path: &Path,
) -> Result<Rusk<'source>, String> {
    let mut grammar = RuskGrammar::default();
    rusk_parser::parse(source, path, &mut grammar)
        .map_err(|error| format!("{}: syntax error: {error}", path.display()))?;
    Ok(grammar.root.expect("a successful parse produces a root"))
}
