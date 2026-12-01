mod ir;
mod lower;

pub(crate) use ir::{ArithmeticOp, ComparisonOp, LocalId, Program, Statement, Type, Value};
pub(crate) use lower::lower;
