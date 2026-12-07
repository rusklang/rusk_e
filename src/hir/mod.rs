mod borrowing;
mod flow;
mod ir;
mod lower;
mod types;

pub(crate) use flow::flow;
pub(crate) use ir::{
    Argument, Call, ComparisonOp, ComparisonResult, ForSource, Function, FunctionId, IndexUpdate,
    IntegerOp, LocalId, Match, MatchArm, OutputMode, OutputValue, Pattern, Program, Projection,
    Reader, Relation, SequenceTarget, Statement, Type, Value,
};
pub(crate) use lower::lower;
