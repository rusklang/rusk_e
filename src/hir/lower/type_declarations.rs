use super::error;
use super::generics::{Pattern, TypeBinding, TypeBindings, builtin_type, resolve_type};
use crate::hir::{
    Type,
    types::{EnumType, RecordType},
};
use crate::{source::SourceFiles, syntax::ast};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(super) fn scope<'ast>(
    parent: &TypeBindings<'ast>,
    declarations: impl Iterator<Item = &'ast ast::TypeDeclaration>,
    records: &super::records::Records,
    sources: &SourceFiles,
) -> Result<TypeBindings<'ast>, String> {
    let mut types = parent.clone();
    let mut names = HashSet::new();
    let mut structs = Vec::new();
    let mut aliases = HashMap::new();
    let mut ordered = Vec::new();
    for declaration in declarations {
        let name = declaration.name.text.as_str();
        if matches!(name, "Tuple" | "Vec" | "ValueArray" | "Option")
            || builtin_type(name).is_some()
            || !names.insert(name)
        {
            return Err(error(
                sources,
                &declaration.name,
                format!("duplicate type '{name}'"),
            ));
        }
        match &declaration.definition {
            ast::TypeDefinition::Record { parameters, .. }
            | ast::TypeDefinition::Enum { parameters, .. } => {
                let mut variant_info = Vec::new();
                if let ast::TypeDefinition::Enum { variants, .. } = &declaration.definition {
                    if variants.is_empty() {
                        return Err(error(
                            sources,
                            &declaration.name,
                            "enum requires at least one variant",
                        ));
                    }
                    let mut seen = HashSet::new();
                    for (name, fields) in variants {
                        if !seen.insert(&name.text) {
                            return Err(error(
                                sources,
                                name,
                                format!("duplicate enum variant '{}'", name.text),
                            ));
                        }
                        variant_info.push((name.text.clone(), fields.len()));
                    }
                    if parameters.is_empty() && variants.iter().all(|(_, fields)| fields.is_empty())
                    {
                        types.insert(
                            name,
                            TypeBinding::Declared(Type::Enum(Rc::new(EnumType {
                                declaration: declaration.name.position,
                                name: name.to_owned(),
                                variants: variant_info.into_iter().map(|(name, _)| name).collect(),
                            }))),
                        );
                        continue;
                    }
                }
                let mut seen = HashSet::new();
                let mut parameter_kinds = Vec::new();
                for parameter in parameters {
                    parameter_kinds.push(super::generics::parameter_kind(parameter, sources)?);
                    if !seen.insert(&parameter.name.text) {
                        return Err(error(
                            sources,
                            &parameter.name,
                            format!("duplicate type parameter '{}'", parameter.name.text),
                        ));
                    }
                }
                let id = records.borrow().len();
                records.borrow_mut().push(Vec::new());
                let definition = Rc::new(RecordType {
                    access: declaration.access,
                    id,
                    name: name.into(),
                    parameter_kinds,
                    variants: variant_info,
                    position: declaration.name.position,
                });
                let binding = if parameters.is_empty() {
                    TypeBinding::Declared(Type::Record {
                        definition,
                        arguments: Rc::from([]),
                    })
                } else {
                    TypeBinding::RecordTemplate(definition)
                };
                types.insert(name, binding);
                structs.push((id, parameters, &declaration.definition));
            }
            ast::TypeDefinition::Alias(target) => {
                let alias = (&declaration.name, target);
                types.remove(name);
                aliases.insert(name, alias);
                ordered.push(alias);
            }
        }
    }
    // Resolve forward references in every component before constructing an alias.
    let mut visiting = HashSet::new();
    for alias in ordered {
        let mut pending = vec![(alias, false)];
        while let Some(((name, target), finish)) = pending.pop() {
            if types.contains_key(name.text.as_str()) {
                continue;
            }
            if finish {
                let ty = resolve_type(target, &types, sources)?;
                types.insert(name.text.as_str(), TypeBinding::Declared(ty));
                visiting.remove(name.text.as_str());
                continue;
            }
            if !visiting.insert(name.text.as_str()) {
                return Err(error(sources, name, "cyclic type alias"));
            }
            pending.push(((name, target), true));
            let mut components = vec![target];
            while let Some(component) = components.pop() {
                if let Some(alias) = aliases.get(component.name.text.as_str()) {
                    pending.push((*alias, false));
                }
                components.extend(&component.arguments);
            }
        }
    }
    for (id, parameters, definition) in structs {
        let fields = match definition {
            ast::TypeDefinition::Record { fields, .. } => fields,
            ast::TypeDefinition::Enum { variants, .. } => {
                let mut layout = Vec::new();
                for (name, fields) in variants {
                    let mut payload = fields
                        .iter()
                        .map(|ty| Pattern::parse(ty, parameters, &types, sources))
                        .collect::<Result<Vec<_>, _>>()?;
                    let inner = match payload.len() {
                        0 => Pattern::Concrete(Type::Unit),
                        1 => payload.pop().unwrap(),
                        _ => Pattern::tuple(payload),
                    };
                    layout.push((format!("${}", name.text), inner.optional()));
                }
                records.borrow_mut()[id] = layout;
                continue;
            }
            ast::TypeDefinition::Alias(_) => unreachable!(),
        };
        let mut layout = Vec::new();
        let mut seen = HashSet::new();
        for (field, annotation) in fields {
            if !seen.insert(&field.text) {
                return Err(error(
                    sources,
                    field,
                    format!("duplicate field '{}'", field.text),
                ));
            }
            layout.push((
                field.text.clone(),
                Pattern::parse(annotation, parameters, &types, sources)?,
            ));
        }
        records.borrow_mut()[id] = layout;
    }
    Ok(types)
}

pub(super) fn check_qualifier(
    owner: &ast::TypeName,
    ty: &Type,
    context: &super::Lowering<'_, '_>,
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
