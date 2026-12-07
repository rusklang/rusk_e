use super::{Argument, Call, ForSource, Match, Projection, Statement, Value};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Jump {
    Break(usize),
    Continue(usize),
}

#[derive(Default)]
pub(crate) struct Flow {
    pub(crate) next: bool,
    jumps: BTreeSet<Jump>,
}

impl Flow {
    pub(crate) fn reaches_test(&self) -> bool {
        self.next || self.jumps.contains(&Jump::Continue(0))
    }

    pub(crate) fn breaks_current_loop(&self) -> bool {
        self.jumps.contains(&Jump::Break(0))
    }

    fn next() -> Self {
        Self {
            next: true,
            ..Self::default()
        }
    }

    fn then(mut self, effect: impl FnOnce() -> Self) -> Self {
        if self.next {
            let later = effect();
            self.next = later.next;
            self.jumps.extend(later.jumps);
        }
        self
    }

    fn merge(&mut self, other: Self) {
        self.next |= other.next;
        self.jumps.extend(other.jumps);
    }

    // Consume jumps targeting this loop and carry the others into the enclosing scope.
    fn leave_loop(self) -> Self {
        let next = self.breaks_current_loop();
        let jumps = self
            .jumps
            .into_iter()
            .filter_map(|jump| match jump {
                Jump::Break(depth) => depth.checked_sub(1).map(Jump::Break),
                Jump::Continue(depth) => depth.checked_sub(1).map(Jump::Continue),
            })
            .collect();
        Self { next, jumps }
    }
}

pub(crate) fn flow(statements: &[Statement]) -> Flow {
    statements.iter().fold(Flow::next(), |path, stmt| {
        path.then(|| statement_flow(stmt))
    })
}

fn values<'a>(items: impl IntoIterator<Item = &'a Value>) -> Flow {
    items
        .into_iter()
        .fold(Flow::next(), |path, item| path.then(|| value_flow(item)))
}

fn projections(path: &[Projection]) -> Flow {
    values(path.iter().filter_map(|part| match part {
        Projection::Index(_, index) => Some(index),
        Projection::Field { .. } => None,
    }))
}

fn call_flow(call: &Call) -> Flow {
    values(
        call.receiver
            .iter()
            .map(Box::as_ref)
            .chain(call.arguments.iter().filter_map(|arg| match arg {
                Argument::Value(value) => Some(value),
                _ => None,
            })),
    )
}

fn branches(condition: &Value, yes: impl FnOnce() -> Flow, no: impl FnOnce() -> Flow) -> Flow {
    value_flow(condition).then(|| match condition {
        Value::Bool(true) => yes(),
        Value::Bool(false) => no(),
        _ => {
            let mut either = yes();
            either.merge(no());
            either
        }
    })
}

fn matching<T>(arms: &Match<T>, body: impl Fn(&T) -> Flow) -> Flow {
    value_flow(&arms.subject).then(|| {
        let mut either = Flow::default();
        for arm in &arms.arms {
            let path = values(&arm.guard).then(|| body(&arm.body));
            either.merge(path);
        }
        either
    })
}

pub(crate) fn value_flow(value: &Value) -> Flow {
    use Value::*;
    match value {
        Unreachable(_) => Flow::default(),
        Block { statements, tail } => flow(statements).then(|| value_flow(tail)),
        Match { branches, .. } => matching(branches, value_flow),
        If {
            condition,
            then_value,
            else_value,
            ..
        } => branches(
            condition,
            || value_flow(then_value),
            || value_flow(else_value),
        ),
        WithLocal { value, body, .. } => value_flow(value).then(|| value_flow(body)),
        Call { call, .. } => call_flow(call),
        Record { fields, .. } => values(fields.iter().map(|(_, v)| v)),
        Vector { elements, .. } => values(elements),
        Optional { value, .. } => values(value.iter().map(Box::as_ref)),
        Compare {
            left, right, rest, ..
        } => {
            let first = value_flow(left).then(|| value_flow(right));
            first.then(|| {
                // Every comparison after the first can be skipped on a false prefix.
                let mut path = values(rest.iter().map(|(_, v)| v));
                path.next = true;
                path
            })
        }
        Binary { left, right, .. }
        | Index {
            vector: left,
            index: right,
            ..
        }
        | RepeatVector {
            value: left,
            length: right,
            ..
        }
        | Contains {
            sequence: left,
            needle: right,
        } => value_flow(left).then(|| value_flow(right)),
        Field {
            receiver: value, ..
        }
        | Unwrap { option: value, .. }
        | Matches { subject: value, .. }
        | Length(value)
        | CountBits(_, value)
        | FloatBits { value, .. }
        | Convert { value, .. } => value_flow(value),
        Pop { vector, .. } => projections(&vector.path),
        Unit
        | Local(_)
        | Function(_)
        | Variant { .. }
        | Int(_)
        | Int128(_)
        | Bool(_)
        | Char(_)
        | Float(_)
        | Str { .. }
        | Read { .. }
        | ReadLine(_)
        | TryRead { .. } => Flow::next(),
    }
}

pub(crate) fn statement_flow(statement: &Statement) -> Flow {
    match statement {
        Statement::Return(value) => values(value).then(Flow::default),
        Statement::Continue(depth) => Flow {
            next: false,
            jumps: BTreeSet::from([Jump::Continue(*depth)]),
        },
        Statement::Break(depth) => Flow {
            next: false,
            jumps: BTreeSet::from([Jump::Break(*depth)]),
        },
        Statement::Match(arms) => matching(arms, |body| flow(body)),
        Statement::If {
            condition,
            then_block,
            else_block,
        } => branches(condition, || flow(then_block), || flow(else_block)),
        Statement::While {
            test_after_body,
            condition,
            body,
            else_block,
        } => {
            if !test_after_body && matches!(condition, Value::Bool(false)) {
                return flow(else_block);
            }
            let body_flow = flow(body);
            let test = value_flow(condition);
            let can_test = !test_after_body || body_flow.reaches_test();
            let mut exits = if *test_after_body || test.next {
                body_flow.leave_loop()
            } else {
                Flow::default()
            };
            if can_test {
                let natural = test.next && !matches!(condition, Value::Bool(true));
                exits.merge(test.leave_loop());
                if natural {
                    exits.merge(flow(else_block));
                }
            }
            exits
        }
        Statement::For {
            source,
            body,
            else_block,
            ..
        } => {
            let bounds = match source {
                ForSource::Sequence(source) => value_flow(source),
                ForSource::Range {
                    start, end, step, ..
                } => values(
                    [start, end]
                        .into_iter()
                        .chain(step.iter().map(|(v, _)| v.as_ref())),
                ),
            };
            bounds.then(|| {
                let mut exits = flow(body).leave_loop();
                exits.merge(flow(else_block));
                exits
            })
        }
        Statement::Assign { value, .. }
        | Statement::Update { value, .. }
        | Statement::Discard(value)
        | Statement::Assert(value, ..) => value_flow(value),
        Statement::SetIndex { indices, value, .. } => {
            projections(indices).then(|| value_flow(value))
        }
        Statement::SetElement {
            vector,
            index,
            value,
            ..
        } => projections(&vector.path).then(|| values([index, value])),
        Statement::Push { vector, value, .. } => {
            projections(&vector.path).then(|| value_flow(value))
        }
        Statement::Call(call) => call_flow(call),
        Statement::Write(items, _) => values(items.iter().map(|o| &o.value)),
        Statement::ReadVector { lengths, .. } => values(lengths),
        Statement::ReadScalar { .. } => Flow::next(),
    }
}
