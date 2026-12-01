mod ir;
mod lower;

pub(crate) use ir::{
    ArithmeticOp, ComparisonOp, Function, FunctionId, LocalId, Program, Statement, Type, Value,
};
pub(crate) use lower::lower;
