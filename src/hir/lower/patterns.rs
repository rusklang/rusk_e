use super::{Lowering, error, lower_condition, lower_expression};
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
    match pattern {
        ast::Pattern::Literal(literal) => {
            let value = lower_expression(literal, bindings, locals, context)?;
            if value.ty(locals) != ty {
                return Err(literal
                    .position()
                    .diagnostic(context.sources, format!("pattern expects {ty:?}")));
            }
            Ok(Pattern::Literal(Box::new(value)))
        }
        ast::Pattern::Named(name, payload) => {
            match (name.text.as_str(), ty.option_element(), payload) {
                ("Some", Some(element), Some(inner)) => Ok(Pattern::Some(Box::new(
                    resolve_pattern(inner, element, bindings, introduced, locals, context)?,
                ))),
                ("None", Some(_), None) => Ok(Pattern::None),
                ("Some" | "None", Some(_), _) => Err(error(
                    context.sources,
                    name,
                    "invalid Option pattern payload",
                )),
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
                    let destination = LocalId(locals.len());
                    locals.push(ty);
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
