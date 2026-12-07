use super::{Lowering, calls, generics::ArgumentType, lower_expression};
use crate::{
    hir::{ForSource, LocalId, Statement, Type, Value},
    syntax::ast,
};
use std::collections::HashMap;

pub(super) enum Loop {
    Builtin(ForSource),
    Cursor { condition: Value, next: Value },
}

impl Loop {
    pub(super) fn finish(
        self,
        destination: LocalId,
        mut body: Vec<Statement>,
        else_block: Vec<Statement>,
    ) -> Statement {
        match self {
            Self::Builtin(source) => Statement::For {
                destination,
                source,
                body,
                else_block,
            },
            Self::Cursor { condition, next } => {
                body.insert(
                    0,
                    Statement::Assign {
                        destination,
                        value: next,
                    },
                );
                Statement::While {
                    test_after_body: false,
                    condition,
                    body,
                    else_block,
                }
            }
        }
    }
}

pub(super) fn lower(
    source: &ast::ForSource,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    statements: &mut Vec<Statement>,
) -> Result<(Loop, Type), String> {
    let sources = context.sources;
    Ok(match source {
        ast::ForSource::Range {
            start,
            end,
            step,
            reverse,
        } => {
            let mut bound = |expr: &ast::Expression, message| {
                let value = lower_expression(expr, bindings, locals, context)?;
                if value.ty(locals) != Type::Int {
                    return Err(expr.position().diagnostic(sources, message));
                }
                Ok(value)
            };
            let start = bound(start, "range start must be Int")?;
            let end = bound(end, "range end must be Int")?;
            let step = step
                .as_ref()
                .map(|expr| {
                    bound(expr, "range step must be Int")
                        .map(|value| (Box::new(value), expr.position()))
                })
                .transpose()?;
            (
                Loop::Builtin(ForSource::Range {
                    start,
                    end,
                    step,
                    reverse: *reverse,
                }),
                Type::Int,
            )
        }

        ast::ForSource::Sequence(expr) => {
            let value = lower_expression(expr, bindings, locals, context)?;
            if let Some(element) = value.ty(locals).sequence_element() {
                return Ok((Loop::Builtin(ForSource::Sequence(value)), element));
            }
            let cursor = hook("__iter__", expr, value, locals, context)?;
            let local = LocalId(locals.len());
            locals.push(cursor.ty(locals));
            statements.push(Statement::Assign {
                destination: local,
                value: cursor,
            });

            // The loop owns the cursor. A ref hook advances the same slot on each call.
            let position = expr.position();
            let slot = ast::Expression::Name(ast::Lexeme {
                text: "__cursor".into(),
                position,
            });
            let condition = hook(
                "__iter_has_next__",
                &slot,
                Value::Local(local),
                locals,
                context,
            )?;
            if condition.ty(locals) != Type::Bool {
                return Err(position.diagnostic(sources, "'__iter_has_next__' must return Bool"));
            }
            let next = hook("__iter_next__", &slot, Value::Local(local), locals, context)?;
            let element = next.ty(locals);
            (Loop::Cursor { condition, next }, element)
        }
    })
}

fn hook(
    name: &str,
    expr: &ast::Expression,
    value: Value,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let position = expr.position();
    let name = ast::Lexeme {
        text: name.into(),
        position,
    };
    let ty = value.ty(locals);
    let signature = calls::resolve_overload(
        &name,
        &[ArgumentType::known(ty.clone())],
        &[],
        None,
        context,
    )?
    .ok_or_else(|| {
        position.diagnostic(
            context.sources,
            format!("for requires a matching '{}' for {ty:?}", name.text),
        )
    })?;
    let result = signature.result.clone().ok_or_else(|| {
        position.diagnostic(
            context.sources,
            format!("'{}' must return a value", name.text),
        )
    })?;
    let call = calls::bind_arguments(
        &name,
        std::iter::once(expr),
        &signature,
        vec![value],
        locals,
        context,
    )?;
    Ok(Value::Call { call, result })
}
