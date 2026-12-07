use super::{
    Lowering, calls, error, indexed_update, lower_expected, lower_int, lower_integer_op, records,
    resolve, tuple_index,
};
use crate::{
    hir::{Argument, LocalId, Statement, Type, Value},
    syntax::ast,
};
use std::collections::HashMap;

pub(super) fn lower(
    assignment: &ast::Assignment,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    statements: &mut Vec<Statement>,
    capture: bool,
) -> Result<Value, String> {
    let sources = context.sources;
    let ast::Assignment {
        name,
        indices,
        compound,
        value,
    } = assignment;
    if indices.is_empty() {
        let destination = resolve(name, bindings, sources)?;
        let expected = locals[destination.0].clone();
        let rhs_expression = value;
        let mut value = lower_expected(
            value,
            bindings,
            locals,
            context,
            rhs_hint(&expected, *compound),
        )?;
        value.infer_vector_type(expected.clone());
        let actual = value.ty(locals);
        let store = if let Some((op, position)) = compound {
            let op = lower_integer_op(*op);
            if op.result(expected.clone(), actual, context.ordering) == Some(expected) {
                Statement::Update {
                    destination,
                    op,
                    position: *position,
                    value,
                }
            } else {
                let rhs = calls::compound_hook(
                    (op, *position),
                    (&ast::Expression::Name(name.clone()), rhs_expression),
                    (destination, value),
                    locals,
                    context,
                )?;
                Statement::Assign {
                    destination,
                    value: rhs,
                }
            }
        } else {
            if expected != actual {
                return Err(error(
                    sources,
                    name,
                    format!(
                        "cannot assign {actual:?} to '{}' of type {expected:?}",
                        name.text
                    ),
                ));
            }
            let hook = ast::Lexeme {
                text: "__assign__".into(),
                position: name.position,
            };
            if let Some(hook) =
                calls::MutationHook::resolve(hook, &expected, &value, locals, context)?
            {
                value = hook.apply(
                    (&ast::Expression::Name(name.clone()), rhs_expression),
                    destination,
                    value,
                    locals,
                    context,
                )?;
            }
            Statement::Assign { destination, value }
        };
        statements.push(store);
        Ok(Value::Local(destination))
    } else {
        let vector = resolve(name, bindings, sources)?;
        let mut element = locals[vector.0].clone();
        if let [ast::Projection::Index(position, key)] = indices.as_slice()
            && matches!(element, Type::Record { .. })
        {
            let receiver = ast::Expression::Name(ast::Lexeme {
                text: name.text.clone(),
                position: name.position,
            });
            let site = ast::Lexeme {
                text: "__setitem__".into(),
                position: *position,
            };
            let arguments = [&receiver, key, value];
            let mut call = if let Some((op, position)) = compound {
                indexed_update::IndexedUpdate {
                    site,
                    args: arguments,
                    receiver: vector,
                    op: lower_integer_op(*op),
                    position: *position,
                }
                .lower(bindings, locals, context, statements)?
            } else {
                calls::index_hook(
                    site,
                    arguments,
                    Value::Local(vector),
                    bindings,
                    locals,
                    context,
                    None,
                )?
                .0
            };
            let result = if capture {
                // The assigned value is the final argument. Save it at its normal
                // evaluation point so a key expression can still change the RHS.
                match call.arguments.last_mut().unwrap() {
                    Argument::Value(value) => {
                        let slot = LocalId(locals.len());
                        locals.push(value.ty(locals));
                        let rhs = std::mem::replace(value, Value::Unit);
                        *value = Value::WithLocal {
                            local: slot,
                            value: Box::new(rhs),
                            body: Box::new(Value::Local(slot)),
                        };
                        Value::Local(slot)
                    }
                    Argument::Ref(slot) => Value::Local(*slot),
                    Argument::FieldRef { .. } => {
                        unreachable!("only the receiver can be a field reference")
                    }
                }
            } else {
                Value::Unit
            };
            statements.push(Statement::Call(call));
            return Ok(result);
        }
        let mut path = Vec::new();
        for projection in indices {
            let ast::Projection::Index(position, index) = projection else {
                let ast::Projection::Field(field) = projection else {
                    unreachable!()
                };
                let (index, ty) = records::field(&element, field, context)?;
                records::mutable_fields(&element, field.position, sources)?;
                element = ty.clone();
                path.push(crate::hir::Projection::Field { index, ty });
                continue;
            };
            if let Type::Tuple(items) = &element {
                let (index, ty) = tuple_index(items, index, sources)?;
                element = ty.clone();
                path.push(crate::hir::Projection::Field { index, ty });
                continue;
            }
            if matches!(element, Type::ValueArray(_)) {
                return Err(position.diagnostic(
                    sources,
                    "ValueArray indexing returns a readonly copy; use set",
                ));
            }
            element = element.sequence_element().ok_or_else(|| {
                error(sources, name, "indexed assignment requires a vector or Str")
            })?;
            path.push(crate::hir::Projection::Index(
                *position,
                lower_int(index, bindings, locals, context)?,
            ));
        }
        let position_of_value = value.position();
        let rhs_expression = value;
        let mut value = lower_expected(
            value,
            bindings,
            locals,
            context,
            rhs_hint(&element, *compound),
        )?;
        value.infer_vector_type(element.clone());
        let actual = value.ty(locals);
        let update = if let Some((op, position)) = compound {
            let op = lower_integer_op(*op);
            if op.result(element.clone(), actual, context.ordering) == Some(element.clone()) {
                Some(crate::hir::IndexUpdate::Builtin(op, *position))
            } else {
                let previous = LocalId(locals.len());
                locals.push(element.clone());
                value = calls::compound_hook(
                    (op, *position),
                    (&ast::Expression::Name(name.clone()), rhs_expression),
                    (previous, value),
                    locals,
                    context,
                )?;
                Some(crate::hir::IndexUpdate::Capture(previous))
            }
        } else {
            if actual != element {
                return Err(position_of_value.diagnostic(sources, format!("expected {element:?}")));
            }
            let hook = ast::Lexeme {
                text: "__assign__".into(),
                position: position_of_value,
            };
            if let Some(hook) =
                calls::MutationHook::resolve(hook, &element, &value, locals, context)?
            {
                let previous = LocalId(locals.len());
                locals.push(element.clone());
                value = hook.apply(
                    (&ast::Expression::Name(name.clone()), rhs_expression),
                    previous,
                    value,
                    locals,
                    context,
                )?;
                Some(crate::hir::IndexUpdate::Capture(previous))
            } else {
                None
            }
        };
        let result = capture.then(|| {
            let slot = LocalId(locals.len());
            locals.push(element);
            slot
        });
        statements.push(Statement::SetIndex {
            result,
            vector,
            indices: path,
            compound: update,
            value,
        });
        Ok(result.map_or(Value::Unit, Value::Local))
    }
}

fn rhs_hint(
    target: &Type,
    compound: Option<(ast::IntegerOp, crate::source::Position)>,
) -> Option<Type> {
    use ast::IntegerOp::{Power, ShiftLeft, ShiftRight};
    (compound.is_none()
        || (*target == Type::Int128
            && !matches!(compound, Some((Power | ShiftLeft | ShiftRight, _)))))
    .then(|| target.clone())
}
