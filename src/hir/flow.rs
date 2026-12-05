use super::{Statement, Value};

#[derive(Default)]
pub(crate) struct Flow {
    pub(crate) next: bool,
    pub(crate) breaks: bool,
    pub(crate) continues: bool,
}

impl Flow {
    pub(crate) fn reaches_test(&self) -> bool {
        self.next || self.continues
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
        result.breaks |= effect.breaks;
        result.continues |= effect.continues;
    }
    result
}

fn statement_flow(statement: &Statement) -> Flow {
    match statement {
        Statement::Return(_) => Flow::default(),
        Statement::Continue => Flow {
            continues: true,
            ..Flow::default()
        },
        Statement::Break => Flow {
            breaks: true,
            ..Flow::default()
        },
        Statement::If {
            condition,
            then_block,
            else_block,
        } => match condition {
            Value::Bool(true) => flow(then_block),
            Value::Bool(false) => flow(else_block),
            _ => {
                let then_flow = flow(then_block);
                let else_flow = flow(else_block);
                Flow {
                    next: then_flow.next || else_flow.next,
                    breaks: then_flow.breaks || else_flow.breaks,
                    continues: then_flow.continues || else_flow.continues,
                }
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
            if matches!(condition, Value::Bool(true))
                || (*test_after_body && !body_flow.reaches_test())
            {
                return Flow {
                    next: body_flow.breaks,
                    ..Flow::default()
                };
            }
            loop_exit(body_flow, else_block)
        }
        Statement::For {
            body, else_block, ..
        } => loop_exit(flow(body), else_block),
        _ => Flow {
            next: true,
            ..Flow::default()
        },
    }
}

fn loop_exit(body: Flow, else_block: &[Statement]) -> Flow {
    let mut natural_exit = flow(else_block);
    natural_exit.next |= body.breaks;
    natural_exit
}
