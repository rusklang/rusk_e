use super::{BasicBlock, LocalId, Operand, Operation, Program, Terminator};
use crate::hir;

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
