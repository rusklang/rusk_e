// A value parameter can use a borrowed slot when the body only reads it.
// Functions with explicit references may mutate a second alias to the argument.
use super::{Argument, ForSource, Function, LocalId, Projection, Statement, Type, Value};

impl Function {
    pub(crate) fn borrowed_parameters(&self) -> Vec<bool> {
        let has_references = self.ref_parameters.contains(&true);
        (0..self.ref_parameters.len())
            .map(|i| {
                !has_references
                    && !matches!(
                        self.locals[i],
                        Type::Function(_)
                            | Type::Unit
                            | Type::Int
                            | Type::Int128
                            | Type::Float
                            | Type::Char
                            | Type::Bool
                            | Type::Enum(_)
                    )
                    && !writes(&self.statements, LocalId(i))
            })
            .collect()
    }
}

impl Argument {
    pub(crate) fn may_write(&self, local: LocalId) -> bool {
        match self {
            Self::Value(value) => value.may_write(local),
            Self::Ref(id) | Self::FieldRef { root: id, .. } => *id == local,
        }
    }
}

pub(super) fn writes(block: &[Statement], local: LocalId) -> bool {
    use Statement::*;
    let path_writes = |path: &[Projection]| {
        path.iter()
            .any(|p| matches!(p, Projection::Index(_, v) if v.may_write(local)))
    };
    block.iter().any(|statement| match statement {
        Assign { destination, value }
        | Update {
            destination, value, ..
        } => *destination == local || value.may_write(local),
        SetIndex {
            vector,
            indices,
            value,
            ..
        } => *vector == local || path_writes(indices) || value.may_write(local),
        SetElement {
            vector,
            index,
            value,
            ..
        } => {
            vector.root == local
                || path_writes(&vector.path)
                || index.may_write(local)
                || value.may_write(local)
        }
        Push { vector, value, .. } => {
            vector.root == local || path_writes(&vector.path) || value.may_write(local)
        }
        Write(values, _) => values.iter().any(|o| {
            o.value.may_write(local)
                || (matches!(o.writer, Some((_, true, _)))
                    && matches!(o.value, Value::Local(id) if id == local))
        }),
        Return(value) => value.as_ref().is_some_and(|v| v.may_write(local)),
        Call(call) => call.may_write(local),
        Discard(v) | Assert(v, _, _) => v.may_write(local),
        ReadScalar { destination, .. } => *destination == local,
        ReadVector {
            destination,
            lengths,
            ..
        } => *destination == local || lengths.iter().any(|v| v.may_write(local)),
        While {
            condition,
            body,
            else_block,
            ..
        }
        | If {
            condition,
            then_block: body,
            else_block,
        } => condition.may_write(local) || writes(body, local) || writes(else_block, local),
        For {
            source,
            destination,
            body,
            else_block,
        } => {
            let bounds_write = match source {
                ForSource::Sequence(v) => v.may_write(local),
                ForSource::Range {
                    start, end, step, ..
                } => {
                    start.may_write(local)
                        || end.may_write(local)
                        || step.as_ref().is_some_and(|(v, _)| v.may_write(local))
                }
            };
            *destination == local
                || bounds_write
                || writes(body, local)
                || writes(else_block, local)
        }
        Match(branches) => {
            branches.subject.may_write(local)
                || branches.arms.iter().any(|arm| {
                    arm.pattern.binds(local)
                        || arm.guard.as_ref().is_some_and(|g| g.may_write(local))
                        || writes(&arm.body, local)
                })
        }
        Break(_) | Continue(_) => false,
    })
}
