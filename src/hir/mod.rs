mod flow;
mod ir;
mod lower;

pub(crate) use flow::flow;
pub(crate) use ir::{
    Argument, Call, ComparisonOp, Function, FunctionId, IntegerOp, LocalId, Program, Statement,
    Type, Value,
};
pub(crate) use lower::lower;
