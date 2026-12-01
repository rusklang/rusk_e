use crate::source::Position;

pub(crate) struct Program {
    pub(crate) locals: Vec<Type>,
    pub(crate) statements: Vec<Statement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
}

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

pub(crate) enum Statement {
    Assign {
        destination: LocalId,
        value: Value,
    },
    Write(Value),
    ReadInt {
        destination: LocalId,
        position: Position,
    },
    While {
        condition: Value,
        body: Vec<Statement>,
    },
    If {
        condition: Value,
        then_block: Vec<Statement>,
        else_block: Vec<Statement>,
    },
}

pub(crate) enum Value {
    Int(i64),
    Char(u8),
    Bool(bool),
    Local(LocalId),
    Binary {
        op: ArithmeticOp,
        position: Position,
        left: Box<Value>,
        right: Box<Value>,
    },
    Compare {
        op: ComparisonOp,
        left: Box<Value>,
        right: Box<Value>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum ComparisonOp {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Clone, Copy)]
pub(crate) enum ArithmeticOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

impl Value {
    pub(super) fn ty(&self, locals: &[Type]) -> Type {
        match self {
            Self::Int(_) | Self::Binary { .. } => Type::Int,
            Self::Char(_) => Type::Char,
            Self::Bool(_) | Self::Compare { .. } => Type::Bool,
            Self::Local(LocalId(index)) => locals[*index],
        }
    }
}
