use super::{Statement, Value};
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
    let mut result = Flow {
        next: true,
        ..Flow::default()
    };
    for statement in statements {
        if !result.next {
            break;
        }
        let effect = statement_flow(statement);
        result.next = effect.next;
        result.jumps.extend(effect.jumps);
    }
    result
}

fn statement_flow(statement: &Statement) -> Flow {
    match statement {
        Statement::Return(_) => Flow::default(),
        Statement::Continue(depth) => Flow {
            next: false,
            jumps: BTreeSet::from([Jump::Continue(*depth)]),
        },
        Statement::Break(depth) => Flow {
            next: false,
            jumps: BTreeSet::from([Jump::Break(*depth)]),
        },
        Statement::Match(branches) => {
            let mut result = Flow::default();
            for arm in &branches.arms {
                result.merge(flow(&arm.body));
            }
            result
        }
        Statement::If {
            condition,
            then_block,
            else_block,
        } => match condition {
            Value::Bool(true) => flow(then_block),
            Value::Bool(false) => flow(else_block),
            _ => {
                let mut branches = flow(then_block);
                branches.merge(flow(else_block));
                branches
            }
        },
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
            let can_exit_naturally = !matches!(condition, Value::Bool(true))
                && (!test_after_body || body_flow.reaches_test());
            let mut exits = body_flow.leave_loop();
            if can_exit_naturally {
                exits.merge(flow(else_block));
            }
            exits
        }
        Statement::For {
            body, else_block, ..
        } => {
            let mut exits = flow(body).leave_loop();
            exits.merge(flow(else_block));
            exits
        }
        _ => Flow {
            next: true,
            ..Flow::default()
        },
    }
}
