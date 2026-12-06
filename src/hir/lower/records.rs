use super::{Lowering, error, lower_expected};
use crate::{
    hir::{LocalId, Type, Value},
    syntax::ast,
};
use std::{cell::RefCell, collections::HashMap};

pub(super) type Records = RefCell<Vec<Vec<(String, Type)>>>;

pub(super) fn field(
    owner: &Type,
    name: &ast::Lexeme,
    context: &Lowering<'_, '_>,
) -> Result<(usize, Type), String> {
    let Type::Record { id, .. } = owner else {
        return Err(error(
            context.sources,
            name,
            format!("{owner:?} has no field '{}'", name.text),
        ));
    };
    context.records.borrow()[*id]
        .iter()
        .enumerate()
        .find(|(_, (field, _))| *field == name.text)
        .map(|(i, (_, ty))| (i, ty.clone()))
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
    fields: &[(ast::Lexeme, ast::Expression)],
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let Some(ty @ Type::Record { id, .. }) = context
        .types
        .get(name.text.as_str())
        .map(super::generics::TypeBinding::ty)
    else {
        return Err(error(
            context.sources,
            name,
            format!("expected struct type '{}'", name.text),
        ));
    };
    let mut seen = vec![false; context.records.borrow()[*id].len()];
    let mut values = Vec::new();
    for (label, expr) in fields {
        let (i, expected) = field(ty, label, context)?;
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
            format!("missing field '{}'", context.records.borrow()[*id][i].0),
        ));
    }
    Ok(Value::Record {
        ty: ty.clone(),
        fields: values,
    })
}
