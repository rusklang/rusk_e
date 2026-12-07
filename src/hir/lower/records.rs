use super::{Lowering, error, lower_expected};
use crate::hir::types::GenericArgument;
use crate::{
    hir::{LocalId, Type, Value},
    syntax::ast,
};
use std::{cell::RefCell, collections::HashMap};

pub(in crate::hir) type RecordFields = Vec<(String, super::generics::Pattern)>;
pub(super) type Records = RefCell<Vec<RecordFields>>;

pub(super) fn record_type(
    name: &ast::Lexeme,
    arguments: &[GenericArgument],
    context: &Lowering<'_, '_>,
) -> Result<Option<Type>, String> {
    use super::generics::TypeBinding;
    let Some(binding) = context.types.get(name.text.as_str()) else {
        return Ok(None);
    };
    match binding {
        TypeBinding::RecordTemplate(definition)
            if definition.parameter_kinds.len() == arguments.len() =>
        {
            if !definition
                .parameter_kinds
                .iter()
                .zip(arguments)
                .all(|(kind, arg)| *kind == arg.constant_kind())
            {
                return Err(error(
                    context.sources,
                    name,
                    "record generic argument kind mismatch",
                ));
            }
            Ok(Some(Type::Record {
                definition: definition.clone(),
                arguments: arguments.into(),
            }))
        }
        TypeBinding::RecordTemplate(definition) => Err(error(
            context.sources,
            name,
            format!(
                "type '{}' expects {} type arguments",
                name.text,
                definition.parameter_kinds.len()
            ),
        )),
        _ if matches!(binding.ty(), Some(Type::Record { .. })) && arguments.is_empty() => {
            Ok(binding.ty().cloned())
        }
        _ => Ok(None),
    }
}

impl crate::hir::Program {
    pub(crate) fn record_layout(&self, ty: &Type) -> Vec<Type> {
        match ty {
            Type::Tuple(items) => items.to_vec(),
            Type::Record {
                definition,
                arguments,
            } => {
                let bindings: Vec<_> = arguments.iter().cloned().map(Some).collect();
                self.records[definition.id]
                    .iter()
                    .map(|(_, p)| p.substitute(&bindings).expect("concrete record layout"))
                    .collect()
            }
            _ => unreachable!("expected aggregate type"),
        }
    }
}

pub(super) fn mutable_fields(
    owner: &Type,
    position: crate::source::Position,
    sources: &crate::source::SourceFiles,
) -> Result<(), String> {
    if let Type::Record { definition, .. } = owner
        && definition.access == crate::types::RecordAccess::Immutable
    {
        return Err(position.diagnostic(
            sources,
            format!("fields of '{}' are immutable", definition.name),
        ));
    }
    Ok(())
}

pub(super) fn field(
    owner: &Type,
    name: &ast::Lexeme,
    context: &Lowering<'_, '_>,
) -> Result<(usize, Type), String> {
    let Type::Record {
        definition,
        arguments,
    } = owner
    else {
        return Err(error(
            context.sources,
            name,
            format!("{owner:?} has no field '{}'", name.text),
        ));
    };
    if definition.access != crate::types::RecordAccess::Public
        && definition.position.file != name.position.file
    {
        return Err(error(
            context.sources,
            name,
            format!("fields of '{}' are private", definition.name),
        ));
    }
    context.records.borrow()[definition.id]
        .iter()
        .enumerate()
        .find(|(_, (field, _))| *field == name.text)
        .map(|(i, (_, pattern))| {
            let bindings: Vec<_> = arguments.iter().cloned().map(Some).collect();
            (
                i,
                pattern.substitute(&bindings).expect("concrete field type"),
            )
        })
        .ok_or_else(|| {
            error(
                context.sources,
                name,
                format!("unknown field '{}' of {owner:?}", name.text),
            )
        })
}

pub(super) fn construct(
    name: &ast::Lexeme,
    type_arguments: &[ast::TypeName],
    fields: &[(ast::Lexeme, ast::Expression)],
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let arguments = type_arguments
        .iter()
        .map(|t| super::generics::resolve_argument(t, context.types, context.sources))
        .collect::<Result<Vec<_>, _>>()?;
    let Some(ty) = record_type(name, &arguments, context)? else {
        return Err(error(
            context.sources,
            name,
            format!("expected struct type '{}'", name.text),
        ));
    };
    let Type::Record { definition, .. } = &ty else {
        unreachable!()
    };
    if !definition.variants.is_empty() {
        return Err(error(
            context.sources,
            name,
            "enum construction requires a variant",
        ));
    }
    if definition.access != crate::types::RecordAccess::Public
        && definition.position.file != name.position.file
    {
        return Err(error(
            context.sources,
            name,
            format!(
                "cannot initialize opaque type '{}' with fields",
                definition.name
            ),
        ));
    }
    let mut seen = vec![false; context.records.borrow()[definition.id].len()];
    let mut values = Vec::new();
    for (label, expr) in fields {
        let (i, expected) = field(&ty, label, context)?;
        if std::mem::replace(&mut seen[i], true) {
            return Err(error(
                context.sources,
                label,
                format!("duplicate initializer for '{}'", label.text),
            ));
        }
        let mut value = lower_expected(expr, bindings, locals, context, Some(expected.clone()))?;
        value.infer_vector_type(expected.clone());
        if value.ty(locals) != expected {
            return Err(error(
                context.sources,
                label,
                format!("field '{}' expects {expected:?}", label.text),
            ));
        }
        values.push((i, value));
    }
    if let Some(i) = seen.iter().position(|v| !v) {
        return Err(error(
            context.sources,
            name,
            format!(
                "missing field '{}'",
                context.records.borrow()[definition.id][i].0
            ),
        ));
    }
    Ok(Value::Record { ty, fields: values })
}

pub(super) fn pattern<'ast>(
    owner: &ast::TypeName,
    fields: &'ast [ast::PatternField],
    ty: &Type,
    context: &Lowering<'_, '_>,
    mut lower: impl FnMut(&'ast ast::Pattern, Type) -> Result<crate::hir::Pattern, String>,
) -> Result<crate::hir::Pattern, String> {
    use crate::hir::Pattern;
    super::type_declarations::check_qualifier(owner, ty, context)?;
    let Type::Record {
        definition,
        arguments,
    } = ty
    else {
        return Err(error(
            context.sources,
            &owner.name,
            "record pattern requires a struct",
        ));
    };
    if !definition.variants.is_empty() {
        return Err(error(
            context.sources,
            &owner.name,
            "record pattern requires a struct",
        ));
    }
    let args: Vec<_> = arguments.iter().cloned().map(Some).collect();
    let mut resolved: Vec<_> = context.records.borrow()[definition.id]
        .iter()
        .map(|(_, field)| {
            (
                field.substitute(&args).expect("concrete field type"),
                Pattern::Wildcard,
            )
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut rest = false;
    for field in fields {
        match field {
            ast::PatternField::Rest(pos) => {
                if rest {
                    return Err(pos.diagnostic(context.sources, "duplicate struct pattern rest"));
                }
                rest = true;
            }
            ast::PatternField::Field(name, inner) => {
                if rest {
                    return Err(error(
                        context.sources,
                        name,
                        "struct pattern rest must be last",
                    ));
                }
                let (i, field_type) = self::field(ty, name, context)?;
                if !seen.insert(i) {
                    return Err(error(
                        context.sources,
                        name,
                        "duplicate struct pattern field",
                    ));
                }
                resolved[i].1 = lower(inner, field_type)?;
            }
        }
    }
    if !rest && seen.len() != resolved.len() {
        return Err(error(
            context.sources,
            &owner.name,
            "missing struct pattern fields",
        ));
    }
    Ok(Pattern::Fields(resolved))
}
