use super::{BasicBlock, CharOperand, LocalId, Operand, Operation, Program, Terminator, Type};
use crate::hir;

pub(crate) fn lower(hir: &hir::Program) -> Program {
    let (locals, mut operations) = match hir.output {
        hir::Literal::Int(value) => {
            let writes = value
                .to_string()
                .bytes()
                .map(|byte| Operation::Write(CharOperand::Constant(byte)))
                .collect();
            (Vec::new(), writes)
        }
        hir::Literal::Char(value) => {
            let local = LocalId(0);
            (
                vec![Type::Char],
                vec![
                    Operation::Assign {
                        destination: local,
                        value: Operand::Char(value),
                    },
                    Operation::Write(CharOperand::Local(local)),
                ],
            )
        }
    };
    operations.push(Operation::Write(CharOperand::Constant(b'\n')));
    Program {
        locals,
        entry: BasicBlock {
            operations,
            terminator: Terminator::Return,
        },
    }
}
