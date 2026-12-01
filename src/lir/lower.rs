use super::{BasicBlock, CharOperand, LocalId, Operand, Operation, Program, Terminator, Type};
use crate::hir;

pub(crate) fn lower(hir: &hir::Program) -> Program {
    let locals: Vec<_> = hir
        .locals
        .iter()
        .map(|ty| match ty {
            hir::Type::Int => Type::Int,
            hir::Type::Char => Type::Char,
        })
        .collect();
    let mut operations = Vec::new();
    // Expressions can only be literals or reads of already initialized locals.
    // Keep the current integer values for decimal formatting.
    let mut integers = vec![None; locals.len()];
    for statement in &hir.statements {
        match *statement {
            hir::Statement::Assign { destination, value } => {
                let (operand, integer) = match value {
                    hir::Value::Int(value) => (Operand::Int(value), Some(value)),
                    hir::Value::Char(value) => (Operand::Char(value), None),
                    hir::Value::Local(hir::LocalId(local)) => {
                        (Operand::Local(LocalId(local)), integers[local])
                    }
                };
                integers[destination.0] = integer;
                operations.push(Operation::Assign {
                    destination: LocalId(destination.0),
                    value: operand,
                });
            }
            hir::Statement::Write(value) => {
                match value {
                    hir::Value::Int(value) => write_integer(&mut operations, value),
                    hir::Value::Char(value) => {
                        operations.push(Operation::Write(CharOperand::Constant(value)))
                    }
                    hir::Value::Local(hir::LocalId(local)) => match integers[local] {
                        Some(value) => write_integer(&mut operations, value),
                        None => {
                            operations.push(Operation::Write(CharOperand::Local(LocalId(local))))
                        }
                    },
                }
                operations.push(Operation::Write(CharOperand::Constant(b'\n')));
            }
        }
    }
    Program {
        locals,
        entry: BasicBlock {
            operations,
            terminator: Terminator::Return,
        },
    }
}

fn write_integer(operations: &mut Vec<Operation>, value: i64) {
    operations.extend(
        value
            .to_string()
            .bytes()
            .map(|byte| Operation::Write(CharOperand::Constant(byte))),
    );
}
