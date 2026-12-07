use super::{InstanceKey, Lowering, Pending, ReturnContext};
use crate::{
    hir::{Function, FunctionId, LocalId, Statement, Type},
    syntax::ast,
};
use std::collections::HashMap;

// A return inside a default expression finishes that expression. Earlier
// parameters refer to the same slots that the rest of the function will use.
pub(super) fn evaluator(
    key: &InstanceKey,
    index: usize,
    function: &ast::Function,
    default: &ast::Expression,
    ty: &Type,
    context: &Lowering<'_, '_>,
) -> Result<FunctionId, String> {
    let key = (key.clone(), index);
    if let Some(id) = context.signatures.instances.borrow().defaults.get(&key) {
        return Ok(*id);
    }
    let parameters = &function.parameters[..index];
    let bindings = parameters
        .iter()
        .enumerate()
        .map(|(i, param)| (param.name.text.as_str(), LocalId(i)))
        .collect::<HashMap<_, _>>();
    let mut locals = parameters
        .iter()
        .map(|p| super::super::generics::resolve_type(&p.ty, context.types, context.sources))
        .collect::<Result<Vec<_>, _>>()?;
    let context = Lowering {
        result: ReturnContext::Function(Some(ty.clone())),
        ..context.clone()
    };
    let mut value =
        super::super::lower_expected(default, &bindings, &mut locals, &context, Some(ty.clone()))?;
    value.infer_vector_type(ty.clone());
    let value = super::super::require_type(
        value,
        ty.clone(),
        &locals,
        default.position(),
        context.sources,
        "invalid default argument type",
    )?;
    let body = Function {
        track_caller: context.standard_library,
        locals,
        ref_parameters: vec![true; index],
        result: Some(ty.clone()),
        statements: vec![Statement::Return(Some(value))],
    };
    let mut instances = context.signatures.instances.borrow_mut();
    let id = FunctionId(instances.queue.len());
    instances.defaults.insert(key, id);
    instances.queue.push(Some(Pending::Ready(body)));
    Ok(id)
}
