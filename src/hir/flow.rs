use super::{Statement, Value};

#[derive(Default)]
pub(crate) struct Flow {
    pub(crate) next: bool,
    pub(crate) breaks: bool,
}

pub(crate) fn flow(statements: &[Statement]) -> Flow {
    let mut result = Flow {
        next: true,
        breaks: false,
    };
    for statement in statements {
        if !result.next {
            break;
        }
        let effect = statement_flow(statement);
        result.next = effect.next;
        result.breaks |= effect.breaks;
    }
    result
}

fn statement_flow(statement: &Statement) -> Flow {
    match statement {
        Statement::Return(_) | Statement::Continue => Flow::default(),
        Statement::Break => Flow {
            next: false,
            breaks: true,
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
                }
            }
        },
        Statement::While {
            condition,
            body,
            else_block,
        } => match condition {
            Value::Bool(true) => Flow {
                next: flow(body).breaks,
                breaks: false,
            },
            Value::Bool(false) => flow(else_block),
            _ => loop_flow(body, else_block),
        },
        Statement::For {
            body, else_block, ..
        } => loop_flow(body, else_block),
        _ => Flow {
            next: true,
            breaks: false,
        },
    }
}

fn loop_flow(body: &[Statement], else_block: &[Statement]) -> Flow {
    let mut natural_exit = flow(else_block);
    natural_exit.next |= flow(body).breaks;
    natural_exit
}
