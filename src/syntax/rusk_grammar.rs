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
