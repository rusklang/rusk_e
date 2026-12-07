use super::{Lowering, calls, lower_expression};
use crate::{
    hir::{Argument, Call, IntegerOp, LocalId, Statement, Type, Value},
    source::Position,
    syntax::ast,
};
use std::collections::HashMap;

pub(super) struct IndexedUpdate<'a> {
    pub(super) site: ast::Lexeme,
    pub(super) args: [&'a ast::Expression; 3],
    pub(super) receiver: LocalId,
    pub(super) op: IntegerOp,
    pub(super) position: Position,
}

impl IndexedUpdate<'_> {
    pub(super) fn lower(
        self,
        bindings: &HashMap<&str, LocalId>,
        locals: &mut Vec<Type>,
        context: &Lowering<'_, '_>,
        statements: &mut Vec<Statement>,
    ) -> Result<Call, String> {
        let Self {
            site,
            args,
            receiver,
            op,
            position,
        } = self;
        let name = ast::Lexeme {
            text: "__getitem__".into(),
            position: site.position,
        };
        let (mut getter, result) = calls::index_hook(
            name,
            [args[0], args[1]],
            Value::Local(receiver),
            bindings,
            locals,
            context,
            None,
        )?;
        let result = result.ok_or_else(|| {
            position.diagnostic(context.sources, "'__getitem__' must return a value")
        })?;

        // Evaluate the key and getter before the RHS, even when the RHS changes
        // the receiver or the variable originally used as the key.
        let (key, original_place) = match &mut getter.arguments[1] {
            Argument::FieldRef { .. } => unreachable!("only a receiver can be a field reference"),
            Argument::Ref(id) => (*id, Some(*id)),
            Argument::Value(value) => {
                let original = match value {
                    Value::Local(id) => Some(*id),
                    _ => None,
                };
                let key = LocalId(locals.len());
                locals.push(value.ty(locals));
                statements.push(Statement::Assign {
                    destination: key,
                    value: std::mem::replace(value, Value::Local(key)),
                });
                (key, original)
            }
        };
        let old = LocalId(locals.len());
        locals.push(result.clone());
        statements.push(Statement::Assign {
            destination: old,
            value: Value::Call {
                call: getter,
                result: result.clone(),
            },
        });
        let mut rhs = lower_expression(args[2], bindings, locals, context)?;
        rhs.infer_vector_type(result.clone());
        let updated = if op.result(result.clone(), rhs.ty(locals), context.ordering)
            == Some(result.clone())
        {
            Value::Binary {
                op,
                position,
                result,
                left: Box::new(Value::Local(old)),
                right: Box::new(rhs),
            }
        } else {
            calls::compound_hook(
                (op, position),
                (args[0], args[2]),
                (old, rhs),
                locals,
                context,
            )?
        };
        let (mut setter, _) = calls::bind_index_hook(
            site,
            args,
            vec![Value::Local(receiver), Value::Local(key), updated],
            locals,
            context,
            None,
        )?;
        // A ref key binds to the source variable, as in a direct setter call.
        if matches!(setter.arguments[1], Argument::Ref(_)) {
            let original = original_place.ok_or_else(|| {
                args[1].position().diagnostic(
                    context.sources,
                    "indexed assignment requires a variable for a 'ref' key",
                )
            })?;
            if matches!(setter.arguments[0], Argument::Ref(id) if id == original) {
                return Err(position.diagnostic(
                    context.sources,
                    "receiver and key alias in indexed assignment",
                ));
            }
            setter.arguments[1] = Argument::Ref(original);
        }
        Ok(setter)
    }
}
