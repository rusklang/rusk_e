pub(crate) struct Program {
    pub(crate) locals: Vec<Type>,
    pub(crate) statements: Vec<Statement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
}

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

pub(crate) enum Statement {
    Assign { destination: LocalId, value: Value },
    Write(Value),
}

#[derive(Clone, Copy)]
pub(crate) enum Value {
    Int(i64),
    Char(u8),
    Local(LocalId),
}

impl Value {
    pub(super) fn ty(self, locals: &[Type]) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Char(_) => Type::Char,
            Self::Local(LocalId(index)) => locals[index],
        }
    }
}
