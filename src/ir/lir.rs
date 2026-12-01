use super::hir;

#[derive(Clone, Copy)]
pub(crate) struct ValueId(pub(crate) usize);

pub(crate) enum Operation {
    Int { result: ValueId, value: i64 },
    WriteInt(ValueId),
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
    Program {
        entry: BasicBlock {
            operations: vec![
                Operation::Int {
                    result,
                    value: hir.output,
                },
                Operation::WriteInt(result),
            ],
            terminator: Terminator::Return,
        },
    }
}
