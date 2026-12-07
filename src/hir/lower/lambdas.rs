use super::{Lowering, check_new_binding, generics, lower_expression, resolve_type};
use crate::{
    hir::{Function, LocalId, Statement, Type, Value, types::RecordType},
    source::Position,
    syntax::ast,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) struct Captures {
    first: usize,
    types: Vec<Type>,
    fields: RefCell<HashMap<LocalId, usize>>,
}

pub(super) fn local(id: LocalId, context: &Lowering<'_, '_>) -> Value {
    if let Some(captures) = context.captures
        && let Some(offset) = id.0.checked_sub(captures.first)
        && let Some(ty) = captures.types.get(offset)
    {
        let mut fields = captures.fields.borrow_mut();
        let next = fields.len();
        return Value::Field {
            receiver: Box::new(Value::Local(LocalId(0))),
            index: *fields.entry(id).or_insert(next),
            ty: ty.clone(),
        };
    }
    Value::Local(id)
}

pub(super) fn lower(
    position: Position,
    parameters: &[ast::TypedBinding],
    body: &ast::Expression,
    outer: &HashMap<&str, LocalId>,
    outer_locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    // Slot zero holds the captured environment. Its concrete layout is known
    // after resolving the names in the body, including any nested closures.
    let mut locals = vec![Type::Bool];
    let mut bindings = HashMap::new();
    let mut formals = Vec::new();
    for binding in parameters {
        check_new_binding(&binding.name, &bindings, context.sources)?;
        let ty = resolve_type(&binding.ty, context.types, context.sources)?;
        bindings.insert(binding.name.text.as_str(), LocalId(locals.len()));
        formals.push((ty.clone(), binding.by_ref));
        locals.push(ty);
    }
    let mut candidates: Vec<_> = outer
        .iter()
        .filter(|(name, _)| !bindings.contains_key(**name))
        .map(|(&name, &id)| (name, id))
        .collect();
    candidates.sort_unstable_by_key(|(_, id)| id.0);
    let first = locals.len();
    for &(name, id) in &candidates {
        bindings.insert(name, LocalId(locals.len()));
        locals.push(outer_locals[id.0].clone());
    }
    let captures = Captures {
        first,
        types: locals[first..].to_vec(),
        fields: RefCell::default(),
    };
    let returns = Rc::new(RefCell::new(None));
    let mut value = lower_expression(
        body,
        &bindings,
        &mut locals,
        &Lowering {
            captures: Some(&captures),
            result: super::ReturnContext::Lambda(returns.clone()),
            loop_labels: &[],
            ..context.clone()
        },
    )?;
    let result = match returns.take() {
        Some(ty) => {
            value.infer_vector_type(ty.clone());
            if crate::hir::value_flow(&value).next && ty != value.ty(&locals) {
                return Err(position.diagnostic(
                    context.sources,
                    "lambda return and tail must have the same type",
                ));
            }
            ty
        }
        None => value.ty(&locals),
    };
    for (offset, (name, _)) in candidates.iter().enumerate() {
        if value.may_write(LocalId(first + offset)) {
            return Err(position.diagnostic(
                context.sources,
                format!("captured variable '{name}' is read-only"),
            ));
        }
    }
    let mut used: Vec<_> = captures.fields.into_inner().into_iter().collect();
    used.sort_unstable_by_key(|&(_, field)| field);
    let mut fields = Vec::new();
    let mut layout = Vec::new();
    for (inner, index) in used {
        let (_, outer_id) = candidates[inner.0 - first];
        fields.push((index, local(outer_id, context)));
        layout.push((
            format!("$capture{index}"),
            generics::Pattern::Concrete(locals[inner.0].clone()),
        ));
    }
    // Candidate IDs are used for lexical lookup only. Later temporaries keep
    // their original IDs, while captured aggregates live in the environment.
    locals[first..first + candidates.len()].fill(Type::Bool);
    let id = context.records.borrow().len();
    let ty = Type::Record {
        definition: Rc::new(RecordType {
            id,
            name: format!("lambda@{}:{}", position.line, position.column),
            position,
            parameter_kinds: Vec::new(),
            variants: Vec::new(),
            access: crate::types::RecordAccess::Private,
        }),
        arguments: Rc::new([]),
    };
    context.records.borrow_mut().push(layout);
    locals[0] = ty.clone();
    let refs = std::iter::once(false)
        .chain(formals.iter().map(|(_, r)| *r))
        .collect();
    context.signatures.register_lambda(
        id,
        formals,
        Function {
            track_caller: context.sources.is_library(position.file),
            locals,
            ref_parameters: refs,
            result: Some(result),
            statements: vec![Statement::Return(Some(value))],
        },
    );
    Ok(Value::Record { ty, fields })
}
