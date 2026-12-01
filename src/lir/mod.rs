use super::hir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
}

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) enum Operand {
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

pub(crate) enum Operation {
    Assign {
        destination: LocalId,
        value: Operand,
    },
    Write(Operand),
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

pub(crate) fn lower(hir: &hir::Program) -> Program {
    let local = LocalId(0);
    let value = match hir.output {
        hir::Literal::Int(value) => Operand::Int(value),
        hir::Literal::Char(value) => Operand::Char(value),
    };
    Program {
        locals: vec![value.ty(&[])],
        entry: BasicBlock {
            operations: vec![
                Operation::Assign {
                    destination: local,
                    value,
                },
                Operation::Write(Operand::Local(local)),
            ],
            terminator: Terminator::Return,
        },
    }
}
