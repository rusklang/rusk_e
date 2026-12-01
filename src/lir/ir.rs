use crate::source::Position;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
}

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) struct BlockId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) struct FunctionId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) enum Operand {
    Int(i64),
    Char(u8),
    Bool(bool),
    Local(LocalId),
}

impl Operand {
    pub(crate) fn ty(self, locals: &[Type]) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Char(_) => Type::Char,
            Self::Bool(_) => Type::Bool,
            Self::Local(LocalId(index)) => locals[index],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CharOperand {
    Constant(u8),
    Local(LocalId),
}

// Add and subtract wrap. Division and remainder assume valid operands.
#[derive(Clone, Copy)]
pub(crate) enum BinaryOp {
    Add,
    Sub,
    UnsignedDiv,
    UnsignedRem,
    SignedDiv,
    SignedRem,
    SignedLessThan,
    SignedLessEqual,
    SignedGreaterThan,
    SignedGreaterEqual,
    Equal,
    NotEqual,
    BitXor,
    BoolAnd,
}

#[derive(Clone, Copy)]
pub(crate) enum CheckedOp {
    Add,
    Subtract,
    Multiply,
}

pub(crate) enum Operation {
    Assign {
        destination: LocalId,
        value: Operand,
    },
    Binary {
        destination: LocalId,
        op: BinaryOp,
        left: Operand,
        right: Operand,
    },
    CheckedBinary {
        destination: LocalId,
        overflow: LocalId,
        op: CheckedOp,
        left: Operand,
        right: Operand,
    },
    TruncateToChar {
        destination: LocalId,
        value: Operand,
    },
    Call {
        destination: Option<LocalId>,
        function: FunctionId,
        arguments: Vec<Operand>,
    },
    Write(CharOperand),
    ReadInt {
        destination: LocalId,
        status: LocalId,
    },
}

pub(crate) enum RuntimeError {
    IntegerOverflow(Position),
    DivisionByZero(Position),
    UnexpectedEof(Position),
    InvalidIntegerInput(Position),
    IntegerInputOutOfRange(Position),
}

pub(crate) enum Terminator {
    Return(Option<Operand>),
    Fail(RuntimeError),
    Jump(BlockId),
    Branch {
        condition: Operand,
        if_true: BlockId,
        if_false: BlockId,
    },
}

pub(crate) struct BasicBlock {
    pub(crate) operations: Vec<Operation>,
    pub(crate) terminator: Terminator,
}

pub(crate) struct Function {
    // The first parameter_count slots are initialized by the caller.
    // Every other slot must be assigned before it is read.
    pub(crate) locals: Vec<Type>,
    pub(crate) parameter_count: usize,
    pub(crate) return_type: Option<Type>,
    pub(crate) blocks: Vec<BasicBlock>,
}

impl Function {
    pub(crate) fn parameter_types(&self) -> &[Type] {
        &self.locals[..self.parameter_count]
    }
}

pub(crate) struct Program {
    pub(crate) entry: Function,
    pub(crate) functions: Vec<Function>,
}
