use super::rusk_grammar_trait::Rusk;

pub(crate) struct Program {
    pub(crate) output: IntegerLiteral,
}

pub(crate) struct IntegerLiteral {
    pub(crate) text: String,
    pub(crate) line: u32,
    pub(crate) column: u32,
}

pub(crate) fn lower(cst: &Rusk<'_>) -> Program {
    let token = &cst.output.int_literal.int_literal;
    Program {
        output: IntegerLiteral {
            text: token.text().to_owned(),
            line: token.location.start_line,
            column: token.location.start_column,
        },
    }
}
