use super::generics::{TypeBinding, resolve_argument};
use super::{Lowering, error, lower_expected, require_type};
use crate::hir::{LocalId, Type, Value, types::GenericArgument};
use crate::syntax::ast;
use std::collections::HashMap;

pub(super) fn construct(
    owner: &ast::TypeName,
    variant: &ast::Lexeme,
    payload: &[ast::Expression],
    expected: Option<Type>,
    locals: &mut Vec<Type>,
    bindings: &HashMap<&str, LocalId>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let sources = context.sources;
    let binding = context.types.get(owner.name.text.as_str());
    let unknown = || {
        error(
            sources,
            variant,
            format!(
                "unknown enum variant '{}::{}'",
                owner.name.text, variant.text
            ),
        )
    };
    let bad_arity = || error(sources, variant, "wrong number of enum variant arguments");
    if owner.name.text == "Option"
        || binding
            .and_then(TypeBinding::ty)
            .is_some_and(|ty| matches!(ty, Type::Option(_)))
    {
        let hint = if owner.name.text == "Option" && owner.arguments.is_empty() {
            expected.and_then(|t| t.option_element())
        } else {
            super::generics::resolve_type(owner, context.types, sources)?.option_element()
        };
        let value = match (variant.text.as_str(), payload) {
            ("None", []) => None,
            ("Some", [field]) => Some(lower_expected(
                field,
                bindings,
                locals,
                context,
                hint.clone(),
            )?),
            ("None" | "Some", _) => return Err(bad_arity()),
            _ => return Err(unknown()),
        };
        let element = hint
            .or_else(|| value.as_ref().map(|v| v.ty(locals)))
            .ok_or_else(|| error(sources, variant, "cannot infer the element type of Option"))?;
        let value = value
            .map(|v| {
                require_type(
                    v,
                    element.clone(),
                    locals,
                    variant.position,
                    sources,
                    "invalid Option payload type",
                )
                .map(Box::new)
            })
            .transpose()?;
        return Ok(Value::Optional {
            element,
            value,
            position: variant.position,
        });
    }
    let (definition, existing) = match binding.and_then(TypeBinding::ty) {
        Some(Type::Enum(kind)) => {
            let index = kind
                .variants
                .iter()
                .position(|v| v == &variant.text)
                .ok_or_else(unknown)?;
            if !payload.is_empty() || !owner.arguments.is_empty() {
                return Err(bad_arity());
            }
            return Ok(Value::Variant {
                kind: kind.clone(),
                index,
            });
        }
        Some(Type::Record {
            definition,
            arguments,
        }) if !definition.variants.is_empty() => (definition, Some(arguments.as_ref())),
        _ => match binding {
            Some(TypeBinding::RecordTemplate(definition)) if !definition.variants.is_empty() => {
                (definition, None)
            }
            _ => {
                return Err(error(
                    sources,
                    &owner.name,
                    format!("expected enum type '{}'", owner.name.text),
                ));
            }
        },
    };
    let mut args = if !owner.arguments.is_empty() {
        if existing.is_some() || owner.arguments.len() != definition.parameter_kinds.len() {
            return Err(error(
                sources,
                &owner.name,
                "wrong number of enum type arguments",
            ));
        }
        let explicit = owner
            .arguments
            .iter()
            .map(|a| resolve_argument(a, context.types, sources))
            .collect::<Result<Vec<_>, _>>()?;
        if explicit
            .iter()
            .zip(&definition.parameter_kinds)
            .any(|(a, k)| a.constant_kind() != *k)
        {
            return Err(error(
                sources,
                &owner.name,
                "enum generic argument kind mismatch",
            ));
        }
        explicit.into_iter().map(Some).collect()
    } else if let Some(args) = existing {
        args.iter().cloned().map(Some).collect()
    } else if let Some(Type::Record {
        definition: target,
        arguments,
    }) = &expected
        && target == definition
    {
        arguments.iter().cloned().map(Some).collect()
    } else {
        vec![None; definition.parameter_kinds.len()]
    };
    let index = definition
        .variants
        .iter()
        .position(|(v, _)| v == &variant.text)
        .ok_or_else(unknown)?;
    if payload.len() != definition.variants[index].1 {
        return Err(bad_arity());
    }
    let layout = context.records.borrow()[definition.id].clone();
    let pattern = &layout[index].1;
    let hint = pattern.substitute(&args).and_then(|ty| ty.option_element());
    let mut value = match payload {
        [] => Value::Unit,
        [expr] => lower_expected(expr, bindings, locals, context, hint)?,
        many => {
            // A previous field may determine the element type of a later None or [].
            let super::generics::Pattern::Aggregate {
                fields: components, ..
            } = pattern
            else {
                unreachable!("multi-field enum layout")
            };
            let mut fields = Vec::new();
            let mut types = Vec::new();
            for (i, (expr, component)) in many.iter().zip(components).enumerate() {
                let super::generics::ArgumentPattern::Type(component) = component else {
                    unreachable!("enum payload is a type")
                };
                let hint = component.substitute(&args);
                let value = lower_expected(expr, bindings, locals, context, hint)?;
                let ty = value.ty(locals);
                if !component.infer(ty.clone(), &mut args) {
                    return Err(expr
                        .position()
                        .diagnostic(sources, "conflicting enum payload types"));
                }
                types.push(ty);
                fields.push((i, value));
            }
            Value::Record {
                ty: Type::Tuple(types.into()),
                fields,
            }
        }
    };
    if args.iter().any(Option::is_none)
        && !pattern.infer(Type::option_of(value.ty(locals)), &mut args)
    {
        return Err(error(sources, variant, "conflicting enum payload types"));
    }
    let arguments: Vec<GenericArgument> = args
        .iter()
        .cloned()
        .collect::<Option<_>>()
        .ok_or_else(|| error(sources, variant, "cannot infer enum type arguments"))?;
    let concrete = |idx: usize| {
        layout[idx]
            .1
            .substitute(&args)
            .and_then(|ty| ty.option_element())
            .expect("enum payload layout")
    };
    let element = concrete(index);
    value.infer_vector_type(element.clone());
    let value = require_type(
        value,
        element,
        locals,
        variant.position,
        sources,
        "invalid enum payload type",
    )?;
    let mut active = Some(Box::new(value));
    let fields = (0..layout.len())
        .map(|i| {
            (
                i,
                Value::Optional {
                    element: concrete(i),
                    value: if i == index { active.take() } else { None },
                    position: variant.position,
                },
            )
        })
        .collect();
    Ok(Value::Record {
        ty: Type::Record {
            definition: definition.clone(),
            arguments: arguments.into(),
        },
        fields,
    })
}

pub(super) fn check_qualifier(
    owner: &ast::TypeName,
    ty: &Type,
    context: &Lowering<'_, '_>,
) -> Result<(), String> {
    if owner.name.text == "Option" && owner.arguments.is_empty() && matches!(ty, Type::Option(_)) {
        return Ok(());
    }
    if owner.arguments.is_empty()
        && let Some(TypeBinding::RecordTemplate(template)) =
            context.types.get(owner.name.text.as_str())
        && matches!(ty, Type::Record { definition, .. } if definition == template)
    {
        return Ok(());
    }
    let declared = super::generics::resolve_type(owner, context.types, context.sources)?;
    if &declared == ty {
        return Ok(());
    }
    Err(error(
        context.sources,
        &owner.name,
        format!("pattern expects {ty:?}"),
    ))
}

pub(super) fn variant_pattern<'a>(
    ty: &Type,
    name: &ast::Lexeme,
    payload: &'a [ast::Pattern],
    context: &Lowering<'_, '_>,
    mut lower: impl FnMut(&'a ast::Pattern, Type) -> Result<crate::hir::Pattern, String>,
) -> Result<Option<crate::hir::Pattern>, String> {
    use crate::hir::Pattern;
    if let Some(element) = ty.option_element() {
        return match (name.text.as_str(), payload) {
            ("Some", [p]) => Ok(Some(Pattern::Some(Box::new(lower(p, element)?)))),
            ("None", []) => Ok(Some(Pattern::None)),
            ("Some" | "None", _) => Err(error(
                context.sources,
                name,
                "invalid Option pattern payload",
            )),
            _ => Ok(None),
        };
    }
    if let Type::Enum(kind) = ty
        && let Some(index) = kind.variants.iter().position(|v| v == &name.text)
    {
        if !payload.is_empty() {
            return Err(error(context.sources, name, "variant has no payload"));
        }
        return Ok(Some(Pattern::Literal(Box::new(Value::Variant {
            kind: kind.clone(),
            index,
        }))));
    }
    let Type::Record {
        definition,
        arguments,
    } = ty
    else {
        return Ok(None);
    };
    let Some(index) = definition
        .variants
        .iter()
        .position(|(v, _)| v == &name.text)
    else {
        return Ok(None);
    };
    if definition.variants[index].1 != payload.len() {
        return Err(error(
            context.sources,
            name,
            "wrong number of enum pattern fields",
        ));
    }
    let bindings: Vec<_> = arguments.iter().cloned().map(Some).collect();
    let element = context.records.borrow()[definition.id][index]
        .1
        .substitute(&bindings)
        .and_then(|ty| ty.option_element())
        .expect("enum payload type");
    let pattern = match payload {
        [] => Pattern::Wildcard,
        [p] => lower(p, element.clone())?,
        fields => {
            let Type::Tuple(types) = &element else {
                unreachable!()
            };
            Pattern::Tuple(
                fields
                    .iter()
                    .zip(types.iter())
                    .map(|(p, t)| Ok((t.clone(), lower(p, t.clone())?)))
                    .collect::<Result<_, String>>()?,
            )
        }
    };
    Ok(Some(Pattern::Variant {
        index,
        element,
        inner: Box::new(pattern),
    }))
}
