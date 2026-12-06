mod flow;
mod ir;
mod lower;
mod types;

pub(crate) use flow::flow;
pub(crate) use ir::{
    Argument, Call, ComparisonOp, ForSource, Function, FunctionId, IntegerOp, LocalId, Match,
    MatchArm, OutputMode, OutputValue, Pattern, Program, Relation, Statement, Type, Value,
};
pub(crate) use lower::lower;
