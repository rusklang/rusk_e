use super::calls::{reference_argument, resolve_overload};
use super::generics::ArgumentType;
use super::{Lowering, error, lower_expression};
use crate::{
    hir::{ComparisonOp, ComparisonResult, LocalId, Relation, Type, Value},
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

pub(super) fn lower(
    left: &ast::Expression,
    first: &ast::Comparison,
    rest: &[ast::Comparison],
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let parts = std::iter::once(first).chain(rest);
    let expressions: Vec<_> = std::iter::once(left)
        .chain(parts.clone().map(|part| &part.right))
        .collect();
    let mut values = expressions
        .iter()
        .map(|expression| lower_expression(expression, bindings, locals, context))
        .collect::<Result<Vec<_>, _>>()?;
    let hint = values
        .iter()
        .find(|value| !value.needs_vector_type())
        .or_else(|| {
            values
                .iter()
                .max_by_key(|value| value.ty(locals).vector_depth())
        })
        .unwrap()
        .ty(locals);
    for value in &mut values {
        value.infer_vector_type(hint.clone());
    }
    let methods = parts
        .enumerate()
        .map(|(i, part)| {
            resolve(
                part,
                [expressions[i], expressions[i + 1]],
                [&values[i], &values[i + 1]],
                locals,
                context,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut values = values.into_iter();
    let left = values.next().unwrap();
    let mut pairs = methods.into_iter().zip(values);
    let (op, right) = pairs.next().unwrap();
    Ok(Value::Compare {
        op,
        left: Box::new(left),
        right: Box::new(right),
        rest: pairs.collect(),
    })
}

fn resolve(
    part: &ast::Comparison,
    expressions: [&ast::Expression; 2],
    values: [&Value; 2],
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Relation, String> {
    use ComparisonOp::*;
    let direct = match part.op {
        Equal => "__eq__",
        NotEqual => "__ne__",
        Less => "__lt__",
        LessEqual => "__le__",
        Greater => "__gt__",
        GreaterEqual => "__ge__",
    };
    let name = |text: &str| ast::Lexeme {
        text: text.into(),
        position: part.operator.position,
    };
    let left = values[0].ty(locals);
    let right = values[1].ty(locals);
    // One chain shares the element type inferred from its operands.
    let argument_types = [
        ArgumentType::known(left.clone()),
        ArgumentType::known(right.clone()),
    ];
    let equality = matches!(part.op, Equal | NotEqual);
    let (signature, hook, result) = if let Some(signature) = resolve_overload(
        &name(direct),
        &argument_types,
        &[],
        Some(Type::Bool),
        context,
    )? {
        (signature, direct, ComparisonResult::Predicate)
    } else if matches!(part.op, NotEqual)
        && matches!(left, Type::Unit | Type::Record { .. })
        && left == right
        && let Some(signature) = resolve_overload(
            &name("__eq__"),
            &argument_types,
            &[],
            Some(Type::Bool),
            context,
        )?
    {
        (signature, "__eq__", ComparisonResult::NegatedPredicate)
    } else if left == right
        && ((equality && left != Type::Unit) || left.supports_order(context.ordering))
    {
        return Ok(Relation::Native(part.op));
    } else if !equality
        && let Some(signature) = resolve_overload(
            &name("__cmp__"),
            &argument_types,
            &[],
            Some(context.ordering.clone()),
            context,
        )?
    {
        (signature, "__cmp__", ComparisonResult::Ordering(part.op))
    } else {
        let message = if left != right {
            format!(
                "'{}' requires operands of the same type",
                part.operator.text
            )
        } else if equality {
            format!("{left:?} values do not support equality")
        } else {
            format!("{left:?} values do not support ordering")
        };
        return Err(error(context.sources, &part.operator, message));
    };
    let expected = if matches!(result, ComparisonResult::Ordering(_)) {
        context.ordering
    } else {
        &Type::Bool
    };
    if signature.result.as_ref() != Some(expected) {
        return Err(error(
            context.sources,
            &part.operator,
            format!(
                "'{}' expects {expected:?} from '{hook}'",
                part.operator.text
            ),
        ));
    }
    let mut references = [None; 2];
    let mut seen = HashSet::new();
    for (i, (_, by_ref)) in signature.parameters.iter().enumerate() {
        if *by_ref {
            references[i] = Some(reference_argument(
                expressions[i],
                values[i],
                hook,
                i,
                &mut seen,
                context.sources,
            )?);
        }
    }
    Ok(Relation::Hook {
        position: part.operator.position,
        function: signature.id,
        references,
        result,
    })
}
