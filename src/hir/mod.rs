mod flow;
mod ir;
mod lower;

pub(crate) use flow::flow;
pub(crate) use ir::{
    Argument, Call, ComparisonOp, ForSource, Function, FunctionId, IntegerOp, LocalId, OutputMode,
    Program, Statement, Type, Value,
};
pub(crate) use lower::lower;
