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
        if matches!(name, "Vec" | "ValueArray" | "Option")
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
    // Every supported type has at most one element type. Follow its innermost
    // name to resolve forward references without recursion through alias chains.
    for alias in ordered {
        let mut next = alias;
        let mut path = Vec::new();
        let mut visiting = HashSet::new();
        while !types.contains_key(next.0.text.as_str()) {
            if !visiting.insert(next.0.text.as_str()) {
                return Err(error(sources, next.0, "cyclic type alias"));
            }
            path.push(next);
            let mut leaf = next.1;
            while let Some(element) = &leaf.argument {
                leaf = element;
            }
            match aliases.get(leaf.name.text.as_str()) {
                Some(alias) => next = *alias,
                None => break,
            }
        }
        for (name, target) in path.into_iter().rev() {
            let target = resolve_type(target, &types, sources)?;
            types.insert(name.text.as_str(), TypeBinding::Declared(target));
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
