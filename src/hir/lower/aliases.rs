use super::error;
use super::generics::{TypeBinding, TypeBindings, builtin_type, resolve_type};
use crate::{source::SourceFiles, syntax::ast};
use std::collections::{HashMap, HashSet};

pub(super) fn scope<'ast>(
    parent: &TypeBindings<'ast>,
    aliases: impl Iterator<Item = &'ast ast::TypeAlias>,
    sources: &SourceFiles,
) -> Result<TypeBindings<'ast>, String> {
    let mut types = parent.clone();
    let mut declarations = HashMap::new();
    let mut ordered = Vec::new();
    for alias in aliases {
        let name = alias.name.text.as_str();
        if matches!(name, "Vec" | "ValueArray" | "Option")
            || builtin_type(name).is_some()
            || declarations.insert(name, alias).is_some()
        {
            return Err(error(
                sources,
                &alias.name,
                format!("duplicate type '{name}'"),
            ));
        }
        types.remove(name);
        ordered.push(alias);
    }
    // Every supported type has at most one element type. Follow its innermost
    // name to resolve forward references without recursion through alias chains.
    for alias in ordered {
        let mut next = alias;
        let mut path = Vec::new();
        let mut visiting = HashSet::new();
        while !types.contains_key(next.name.text.as_str()) {
            if !visiting.insert(next.name.text.as_str()) {
                return Err(error(sources, &next.name, "cyclic type alias"));
            }
            path.push(next);
            let mut leaf = &next.target;
            while let Some(element) = &leaf.argument {
                leaf = element;
            }
            match declarations.get(leaf.name.text.as_str()) {
                Some(alias) => next = alias,
                None => break,
            }
        }
        for declaration in path.into_iter().rev() {
            let target = resolve_type(&declaration.target, &types, sources)?;
            types.insert(declaration.name.text.as_str(), TypeBinding::Alias(target));
        }
    }
    Ok(types)
}
