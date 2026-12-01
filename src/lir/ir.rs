#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
}

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) enum Operand {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "integer expressions are not lowered yet")
    )]
    Int(i64),
    Char(u8),
    Local(LocalId),
}

impl Operand {
    pub(crate) fn ty(self, locals: &[Type]) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Char(_) => Type::Char,
            Self::Local(LocalId(index)) => locals[index],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CharOperand {
    Constant(u8),
    Local(LocalId),
}

pub(crate) enum Operation {
    Assign {
        destination: LocalId,
        value: Operand,
    },
    Write(CharOperand),
}

pub(crate) enum Terminator {
    Return,
}

pub(crate) struct BasicBlock {
    pub(crate) operations: Vec<Operation>,
    pub(crate) terminator: Terminator,
}

pub(crate) struct Program {
    // Each slot has a fixed type and must be assigned before it is read.
    pub(crate) locals: Vec<Type>,
    pub(crate) entry: BasicBlock,
}
