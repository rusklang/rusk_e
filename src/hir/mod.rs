mod flow;
mod ir;
mod lower;

pub(crate) use flow::flow;
pub(crate) use ir::{
    Argument, ArithmeticOp, Call, ComparisonOp, Function, FunctionId, LocalId, Program, Statement,
    Type, Value,
};
pub(crate) use lower::lower;
