use crate::source::Position;
pub(crate) use crate::syntax::ast::{ComparisonOp, OutputMode};

pub(crate) struct Program {
    pub(crate) interactive: bool,
    pub(crate) locals: Vec<Type>,
    pub(crate) statements: Vec<Statement>,
    pub(crate) functions: Vec<Function>,
}

pub(crate) struct Function {
    pub(crate) locals: Vec<Type>,
    pub(crate) ref_parameters: Vec<bool>,
    pub(crate) result: Option<Type>,
    pub(crate) statements: Vec<Statement>,
}

#[derive(Clone, Copy)]
pub(crate) struct FunctionId(pub(crate) usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
    IntVector,
    Str,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LocalId(pub(crate) usize);

pub(crate) enum Statement {
    Assign {
        destination: LocalId,
        value: Value,
    },
    Update {
        destination: LocalId,
        op: IntegerOp,
        position: Position,
        value: Value,
    },
    SetIndex {
        vector: LocalId,
        position: Position,
        index: Value,
        compound: Option<(IntegerOp, Position)>,
        value: Value,
    },
    Write(Vec<Value>, OutputMode),
    Return(Option<Value>),
    Call(Call),
    Discard(Value),
    Assert(Value, Position),
    Push {
        vector: LocalId,
        value: Value,
        position: Position,
    },
    ReadInt {
        destination: LocalId,
        position: Position,
    },
    ReadStr {
        destination: LocalId,
        position: Position,
    },
    ReadVector {
        destination: LocalId,
        length: Value,
        position: Position,
    },
    While {
        condition: Value,
        body: Vec<Statement>,
        else_block: Vec<Statement>,
    },
    For {
        destination: LocalId,
        source: ForSource,
        body: Vec<Statement>,
        else_block: Vec<Statement>,
    },
    Break,
    Continue,
    If {
        condition: Value,
        then_block: Vec<Statement>,
        else_block: Vec<Statement>,
    },
}

pub(crate) enum ForSource {
    Range { start: Value, end: Value },
    Sequence(Value),
}

pub(crate) struct Call {
    pub(crate) function: FunctionId,
    pub(crate) arguments: Vec<Argument>,
}

pub(crate) enum Argument {
    Value(Value),
    Ref(LocalId),
}

pub(crate) enum Value {
    ReadChar(Position),
    ReadLine(Position),
    Int(i64),
    Str {
        bytes: Vec<u8>,
        position: Position,
    },
    Char(u8),
    Bool(bool),
    Local(LocalId),
    Vector {
        position: Position,
        elements: Vec<Value>,
    },
    RepeatVector {
        position: Position,
        value: Box<Value>,
        length: Box<Value>,
    },
    Index {
        position: Position,
        vector: Box<Value>,
        index: Box<Value>,
        element: Type,
    },
    Length(Box<Value>),
    Convert {
        value: Box<Value>,
        result: Type,
        position: Position,
    },
    Pop {
        vector: LocalId,
        position: Position,
    },
    If {
        condition: Box<Value>,
        then_value: Box<Value>,
        else_value: Box<Value>,
        result: Type,
    },
    Call {
        call: Call,
        result: Type,
    },
    Binary {
        result: Type,
        op: IntegerOp,
        position: Position,
        left: Box<Value>,
        right: Box<Value>,
    },
    Compare {
        op: ComparisonOp,
        left: Box<Value>,
        right: Box<Value>,
        rest: Vec<(ComparisonOp, Value)>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum IntegerOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    Power,
    Minimum,
    Maximum,
}

impl IntegerOp {
    pub(super) fn result(self, left: Type, right: Type) -> Option<Type> {
        match (self, left, right) {
            (Self::Add, Type::Str, Type::Str) => Some(Type::Str),
            (Self::Add, Type::IntVector, Type::IntVector) => Some(Type::IntVector),
            (_, Type::Int, Type::Int) => Some(Type::Int),
            (Self::Add | Self::Subtract, Type::Char, Type::Int) => Some(Type::Char),
            (Self::Subtract, Type::Char, Type::Char) => Some(Type::Int),
            _ => None,
        }
    }
}

impl Value {
    pub(crate) fn may_write(&self, local: LocalId) -> bool {
        match self {
            Self::Call { call, .. } => call.arguments.iter().any(|argument| match argument {
                Argument::Value(value) => value.may_write(local),
                Argument::Ref(target) => *target == local,
            }),
            Self::Compare {
                left, right, rest, ..
            } => {
                left.may_write(local)
                    || right.may_write(local)
                    || rest.iter().any(|(_, value)| value.may_write(local))
            }
            Self::Binary { left, right, .. } => left.may_write(local) || right.may_write(local),
            Self::If {
                condition,
                then_value,
                else_value,
                ..
            } => {
                condition.may_write(local)
                    || then_value.may_write(local)
                    || else_value.may_write(local)
            }
            Self::Index { vector, index, .. } => vector.may_write(local) || index.may_write(local),
            Self::RepeatVector { value, length, .. } => {
                value.may_write(local) || length.may_write(local)
            }
            Self::Length(value) | Self::Convert { value, .. } => value.may_write(local),
            Self::Pop { vector, .. } => *vector == local,
            Self::Vector { elements, .. } => elements.iter().any(|value| value.may_write(local)),
            Self::ReadChar(_)
            | Self::ReadLine(_)
            | Self::Local(_)
            | Self::Int(_)
            | Self::Char(_)
            | Self::Bool(_)
            | Self::Str { .. } => false,
        }
    }

    pub(super) fn ty(&self, locals: &[Type]) -> Type {
        match self {
            Self::Binary { result, .. } | Self::Convert { result, .. } => *result,
            Self::Int(_) | Self::Length(_) | Self::Pop { .. } => Type::Int,
            Self::Vector { .. } | Self::RepeatVector { .. } => Type::IntVector,
            Self::ReadChar(_) | Self::Char(_) => Type::Char,
            Self::ReadLine(_) | Self::Str { .. } => Type::Str,
            Self::Index { element, .. } => *element,
            Self::Bool(_) | Self::Compare { .. } => Type::Bool,
            Self::Local(LocalId(index)) => locals[*index],
            Self::Call { result, .. } | Self::If { result, .. } => *result,
        }
    }
}
