pub(crate) struct Program {
    pub(crate) output: Literal,
}

#[derive(Clone, Copy)]
pub(crate) enum Literal {
    Int(i64),
    Char(u8),
}
