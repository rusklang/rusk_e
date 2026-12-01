mod ir;
mod lower;

pub(crate) use ir::{LocalId, Program, Statement, Type, Value};
pub(crate) use lower::lower;
