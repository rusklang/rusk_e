use super::rusk_grammar_trait::{Literal as CstLiteral, Rusk};

pub(crate) struct Program {
    pub(crate) output: Literal,
}

pub(crate) enum LiteralKind {
    Int,
    Char,
}

pub(crate) struct Literal {
    pub(crate) kind: LiteralKind,
    pub(crate) text: String,
    pub(crate) line: u32,
    pub(crate) column: u32,
}

pub(crate) fn lower(cst: &Rusk<'_>) -> Program {
    let (kind, token) = match cst.output.literal.as_ref() {
        CstLiteral::IntLiteral(literal) => (LiteralKind::Int, &literal.int_literal.int_literal),
        CstLiteral::CharLiteral(literal) => (LiteralKind::Char, &literal.char_literal.char_literal),
    };
    Program {
        output: Literal {
            kind,
            text: token.text().to_owned(),
            line: token.location.start_line,
            column: token.location.start_column,
        },
    }
}
