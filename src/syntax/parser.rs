use self::{rusk_grammar::RuskGrammar, rusk_grammar_trait::Rusk};
use parol_runtime::ToSpan;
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

pub(crate) struct Cst<'source> {
    pub(super) root: Rusk<'source>,
    source: &'source str,
}

impl<'source> Cst<'source> {
    pub(super) fn has_line_break_after(&self, node: &impl ToSpan, next_start: usize) -> bool {
        self.source[node.span().end..next_start].contains('\n')
    }

    pub(super) fn text(&self, node: &impl ToSpan) -> &'source str {
        let span = node.span();
        &self.source[span.start..span.end]
    }
}

pub(crate) fn parse_cst<'source>(
    source: &'source str,
    path: &Path,
) -> Result<Cst<'source>, String> {
    let mut grammar = RuskGrammar::default();
    rusk_parser::parse(source, path, &mut grammar)
        .map_err(|error| format!("{}: syntax error: {error}", path.display()))?;
    let root = grammar.root.expect("a successful parse produces a root");
    Ok(Cst { root, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusk_grammar_trait::{Item, Primary, Statement, Unary};

    #[test]
    fn preserves_punctuation_and_trivia_in_source_ranges() {
        let source = " \t// first\r\nlet x = (1 + // 加算\r\n 2); // end\n  ";
        let cst = parse_cst(source, Path::new("example.rusk")).unwrap();
        let Item::Statement(item) = cst.root.item.as_ref() else {
            panic!("expected a statement");
        };
        let Statement::Declaration(declaration) = item.statement.as_ref() else {
            panic!("expected a declaration");
        };
        let declaration = declaration.declaration.as_ref();
        let rusk_grammar_trait::Expression::NonBlockExpression(expression) =
            declaration.expression.as_ref()
        else {
            panic!("expected a logical expression");
        };
        let rusk_grammar_trait::NonBlockExpression::LogicalExpression(expression) =
            expression.non_block_expression.as_ref()
        else {
            panic!("expected a logical expression");
        };
        let Unary::Power(expression) = expression
            .logical_expression
            .first
            .logical_and
            .bit_or
            .bit_xor
            .bit_and
            .compared
            .three_way
            .extremum
            .shift
            .sum
            .product
            .unary
            .as_ref()
        else {
            panic!("expected a primary expression");
        };
        let Primary::Parenthesized(expression) = expression.power.postfix.primary.as_ref() else {
            panic!("expected a parenthesized expression");
        };
        let expression = expression.parenthesized.as_ref();

        assert_eq!(cst.text(declaration.let_keyword.as_ref()), "let");
        assert_eq!(cst.text(&declaration.equ), "=");
        assert_eq!(cst.text(&expression.l_paren), "(");
        assert_eq!(cst.text(&expression.r_paren), ")");
        assert_eq!(cst.text(&declaration.semicolon), ";");
        assert_eq!(cst.text(expression), "(1 + // 加算\r\n 2)");
        let span = cst.root.span();
        assert_eq!(&cst.source[..span.start], " \t// first\r\n");
        assert_eq!(&cst.source[span.end..], " // end\n  ");
    }
}
