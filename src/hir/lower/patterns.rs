use super::{Lowering, error, lower_condition, lower_expression, matches::Coverage};
use crate::{
    hir::{LocalId, Pattern, Type, Value},
    syntax::ast,
};
use std::collections::HashMap;

pub(super) struct MatchedCondition<'ast> {
    pub(super) test: Value,
    // Only a binding pattern introduces names in the successful branch.
    pub(super) scope: Option<HashMap<&'ast str, LocalId>>,
}

pub(super) fn lower_test<'ast>(
    condition: &'ast ast::Condition,
    bindings: &HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<MatchedCondition<'ast>, String> {
    match condition {
        ast::Condition::Pattern { pattern, value } => {
            let subject = lower_expression(value, bindings, locals, context)?;
            lower_pattern(pattern, subject, bindings, locals, context)
        }
        ast::Condition::Expression(expr) => Ok(MatchedCondition {
            test: lower_condition(expr, bindings, locals, context)?,
            scope: None,
        }),
    }
}

pub(super) fn lower_pattern<'ast>(
    pattern: &'ast ast::GuardedPattern,
    subject: Value,
    bindings: &HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<MatchedCondition<'ast>, String> {
    let (mut test, introduced) =
        match_subject(&pattern.pattern, subject, bindings, locals, context)?;
    let scope = if introduced.is_empty() {
        None
    } else {
        let mut scope = bindings.clone();
        scope.extend(
            introduced
                .iter()
                .map(|binding| (binding.name.text.as_str(), binding.local)),
        );
        Some(scope)
    };
    if let Some(guard) = &pattern.guard {
        let check = lower_condition(guard, scope.as_ref().unwrap_or(bindings), locals, context)?;
        test = Value::If {
            condition: Box::new(test),
            then_value: Box::new(check),
            else_value: Box::new(Value::Bool(false)),
            result: Type::Bool,
        };
    }
    Ok(MatchedCondition { test, scope })
}

pub(super) struct PatternBinding<'ast> {
    pub(super) name: &'ast ast::Lexeme,
    pub(super) local: LocalId,
}

pub(super) fn match_subject<'ast>(
    pattern: &'ast ast::Pattern,
    subject: Value,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<(Value, Vec<PatternBinding<'ast>>), String> {
    let mut introduced = Vec::new();
    let pattern = resolve_pattern(
        pattern,
        subject.ty(locals),
        bindings,
        &mut introduced,
        locals,
        context,
    )?;
    Ok((
        Value::Matches {
            subject: Box::new(subject),
            pattern,
        },
        introduced,
    ))
}

pub(super) fn resolve_pattern<'ast>(
    pattern: &'ast ast::Pattern,
    ty: Type,
    bindings: &HashMap<&str, LocalId>,
    introduced: &mut Vec<PatternBinding<'ast>>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Pattern, String> {
    resolve_with_slots(
        pattern,
        ty,
        bindings,
        introduced,
        &mut HashMap::new(),
        locals,
        context,
    )
}

fn resolve_with_slots<'ast>(
    pattern: &'ast ast::Pattern,
    ty: Type,
    bindings: &HashMap<&str, LocalId>,
    introduced: &mut Vec<PatternBinding<'ast>>,
    slots: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Pattern, String> {
    match pattern {
        ast::Pattern::Tuple(items) => {
            let Type::Tuple(types) = ty else {
                return Err(pattern
                    .position()
                    .diagnostic(context.sources, "tuple pattern requires a tuple"));
            };
            if items.len() != types.len() {
                return Err(pattern.position().diagnostic(
                    context.sources,
                    "tuple pattern has the wrong number of elements",
                ));
            }
            let mut fields = Vec::new();
            for (p, ty) in items.iter().zip(types.iter()) {
                fields.push((
                    ty.clone(),
                    resolve_with_slots(
                        p,
                        ty.clone(),
                        bindings,
                        introduced,
                        slots,
                        locals,
                        context,
                    )?,
                ));
            }
            Ok(Pattern::Fields(fields))
        }
        ast::Pattern::Record { owner, fields } => {
            super::records::pattern(owner, fields, &ty, context, |inner, ty| {
                resolve_with_slots(inner, ty, bindings, introduced, slots, locals, context)
            })
        }
        ast::Pattern::Or(items) => {
            let mut coverage = Coverage::default();
            let mut alternatives = Vec::with_capacity(items.len());
            let mut first_names: Option<Vec<PatternBinding>> = None;
            for item in items {
                let mut names = Vec::new();
                let alternative = resolve_with_slots(
                    item,
                    ty.clone(),
                    bindings,
                    &mut names,
                    slots,
                    locals,
                    context,
                )?;
                if !coverage.admit(&alternative, &ty, false) {
                    return Err(item
                        .position()
                        .diagnostic(context.sources, "unreachable or-pattern alternative"));
                }
                names.sort_unstable_by_key(|b| b.local.0);
                if let Some(first) = &first_names {
                    if !first
                        .iter()
                        .map(|b| b.local)
                        .eq(names.iter().map(|b| b.local))
                    {
                        return Err(item.position().diagnostic(
                            context.sources,
                            "or-pattern alternatives must bind the same names with the same types",
                        ));
                    }
                } else {
                    first_names = Some(names);
                }
                alternatives.push(alternative);
            }
            for binding in first_names.expect("or-pattern has alternatives") {
                if introduced.iter().any(|b| b.local == binding.local) {
                    return Err(error(
                        context.sources,
                        binding.name,
                        format!("duplicate variable '{}'", binding.name.text),
                    ));
                }
                introduced.push(binding);
            }
            Ok(Pattern::Or(alternatives))
        }
        ast::Pattern::Literal(literal) => {
            let value =
                super::lower_expected(literal, bindings, locals, context, Some(ty.clone()))?;
            if value.ty(locals) != ty {
                return Err(literal
                    .position()
                    .diagnostic(context.sources, format!("pattern expects {ty:?}")));
            }
            if matches!(value, Value::Unit) {
                return Ok(Pattern::Wildcard);
            }
            Ok(Pattern::Literal(Box::new(value)))
        }
        ast::Pattern::Variant {
            owner,
            variant,
            payload,
        } => {
            super::type_declarations::check_qualifier(owner, &ty, context)?;
            super::enums::variant_pattern(&ty, variant, payload, context, |p, t| {
                resolve_with_slots(p, t, bindings, introduced, slots, locals, context)
            })?
            .ok_or_else(|| {
                error(
                    context.sources,
                    variant,
                    format!(
                        "unknown enum variant '{}::{}'",
                        owner.name.text, variant.text
                    ),
                )
            })
        }
        ast::Pattern::Named(name, payload) => {
            if let Some(pattern) = super::enums::variant_pattern(
                &ty,
                name,
                payload.as_deref().unwrap_or_default(),
                context,
                |p, t| resolve_with_slots(p, t, bindings, introduced, slots, locals, context),
            )? {
                return Ok(pattern);
            }
            match (name.text.as_str(), ty.option_element(), payload.as_deref()) {
                ("Some", None, Some(_)) => Err(error(
                    context.sources,
                    name,
                    "expected an Option in pattern",
                )),
                (_, _, Some(_)) => Err(error(
                    context.sources,
                    name,
                    "unknown variant or invalid pattern payload",
                )),
                ("_", _, None) => Ok(Pattern::Wildcard),
                (_, _, None) => {
                    let destination = *slots.entry(name.text.as_str()).or_insert_with(|| {
                        let id = LocalId(locals.len());
                        locals.push(ty.clone());
                        id
                    });
                    if locals[destination.0] != ty {
                        return Err(error(
                            context.sources,
                            name,
                            "or-pattern alternatives must bind the same names with the same types",
                        ));
                    }
                    if introduced.iter().any(|b| b.local == destination) {
                        return Err(error(
                            context.sources,
                            name,
                            format!("duplicate variable '{}'", name.text),
                        ));
                    }
                    introduced.push(PatternBinding {
                        name,
                        local: destination,
                    });
                    Ok(Pattern::Bind(destination))
                }
            }
        }
    }
}
