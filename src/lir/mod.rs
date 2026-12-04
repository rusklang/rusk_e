mod integer_output;
mod ir;
mod lower;

pub(crate) use ir::{
    BasicBlock, BinaryOp, BlockId, CallArgument, CharOperand, CheckedOp, Function, FunctionId,
    LocalId, Operand, Operation, Program, RuntimeError, Terminator, Type,
};
pub(crate) use lower::lower;
