use super::error;
use super::generics::{TypeBinding, TypeBindings, builtin_type, resolve_type};
use crate::hir::{Type, types::EnumType};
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
            ast::TypeDefinition::Record(fields) => {
                let id = records.borrow().len();
                records.borrow_mut().push(Vec::new());
                types.insert(
                    name,
                    TypeBinding::Declared(Type::Record {
                        id,
                        name: name.into(),
                    }),
                );
                structs.push((id, fields));
            }
            ast::TypeDefinition::Enum(variants) => {
                if variants.is_empty() {
                    return Err(error(
                        sources,
                        &declaration.name,
                        "enum requires at least one variant",
                    ));
                }
                let mut seen = HashSet::new();
                for variant in variants {
                    if !seen.insert(&variant.text) {
                        return Err(error(
                            sources,
                            variant,
                            format!("duplicate enum variant '{}'", variant.text),
                        ));
                    }
                }
                types.insert(
                    name,
                    TypeBinding::Declared(Type::Enum(Rc::new(EnumType {
                        declaration: declaration.name.position,
                        name: name.to_owned(),
                        variants: variants.iter().map(|v| v.text.clone()).collect(),
                    }))),
                );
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
    for (id, fields) in structs {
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
                resolve_type(annotation, &types, sources)?,
            ));
        }
        records.borrow_mut()[id] = layout;
    }
    Ok(types)
}
