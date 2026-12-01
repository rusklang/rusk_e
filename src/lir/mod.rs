use super::hir;

#[derive(Clone, Copy)]
pub(crate) struct ValueId(pub(crate) usize);

pub(crate) enum Operation {
    Int { result: ValueId, value: i64 },
    Char { result: ValueId, value: u8 },
    Write(ValueId),
}

pub(crate) enum Terminator {
    Return,
}

pub(crate) struct BasicBlock {
    pub(crate) operations: Vec<Operation>,
    pub(crate) terminator: Terminator,
}

pub(crate) struct Program {
    pub(crate) entry: BasicBlock,
}

pub(crate) fn lower(hir: &hir::Program) -> Program {
    let result = ValueId(0);
    let literal = match hir.output {
        hir::Literal::Int(value) => Operation::Int { result, value },
        hir::Literal::Char(value) => Operation::Char { result, value },
    };
    Program {
        entry: BasicBlock {
            operations: vec![literal, Operation::Write(result)],
            terminator: Terminator::Return,
        },
    }
}
