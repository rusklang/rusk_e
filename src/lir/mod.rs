mod ir;
mod lower;

pub(crate) use ir::{BasicBlock, LocalId, Operand, Operation, Program, Terminator, Type};
pub(crate) use lower::lower;
