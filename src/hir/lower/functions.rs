use super::{Lowering, ReturnContext, check_new_binding, error, lower_block};
use crate::{
    hir::{Function, FunctionId, LocalId, Type, flow},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::HashMap;

pub(super) type Signatures<'ast> = HashMap<&'ast str, Signature>;

pub(super) struct Signature {
    pub(super) id: FunctionId,
    pub(super) parameters: Vec<(Type, bool)>,
    pub(super) result: Option<Type>,
}

pub(super) fn collect_signatures<'ast>(
    functions: &'ast [ast::Function],
    sources: &SourceFiles,
) -> Result<Signatures<'ast>, String> {
    let mut signatures = HashMap::with_capacity(functions.len());
    for (index, function) in functions.iter().enumerate() {
        let name = &function.name;
        if signatures.contains_key(name.text.as_str()) {
            return Err(error(
                sources,
                name,
                format!("duplicate function '{}'", name.text),
            ));
        }
        let parameters = function
            .parameters
            .iter()
            .map(|parameter| Ok((resolve_type(&parameter.ty, sources)?, parameter.by_ref)))
            .collect::<Result<Vec<_>, String>>()?;
        let result = function
            .result
            .as_ref()
            .map(|result| resolve_type(result, sources))
            .transpose()?;
        signatures.insert(
            name.text.as_str(),
            Signature {
                id: FunctionId(index),
                parameters,
                result,
            },
        );
    }
    Ok(signatures)
}

pub(super) fn lower_functions(
    functions: &[ast::Function],
    signatures: &Signatures<'_>,
    sources: &SourceFiles,
) -> Result<Vec<Function>, String> {
    let mut lowered = Vec::with_capacity(functions.len());
    for function in functions {
        let signature = &signatures[function.name.text.as_str()];
        let mut locals: Vec<_> = signature.parameters.iter().map(|&(ty, _)| ty).collect();
        let mut bindings = HashMap::with_capacity(locals.len());
        for (index, parameter) in function.parameters.iter().enumerate() {
            let name = &parameter.name;
            check_new_binding(name, &bindings, sources)?;
            bindings.insert(name.text.as_str(), LocalId(index));
        }
        let context = Lowering {
            sources,
            signatures,
            result: ReturnContext::Function(signature.result),
            loop_depth: 0,
        };
        let statements = lower_block(&function.body, &mut bindings, &mut locals, &context)?;
        if signature.result.is_some() && flow(&statements).next {
            return Err(error(
                sources,
                &function.name,
                format!(
                    "function '{}' may finish without returning a value",
                    function.name.text
                ),
            ));
        }
        lowered.push(Function {
            locals,
            ref_parameters: signature
                .parameters
                .iter()
                .map(|&(_, by_ref)| by_ref)
                .collect(),
            result: signature.result,
            statements,
        });
    }
    Ok(lowered)
}

pub(super) fn resolve_type(ty: &ast::TypeName, sources: &SourceFiles) -> Result<Type, String> {
    let name = &ty.name;
    match (
        name.text.as_str(),
        ty.argument.as_ref().map(|argument| argument.text.as_str()),
    ) {
        ("Int", None) => Ok(Type::Int),
        ("Char", None) => Ok(Type::Char),
        ("Bool", None) => Ok(Type::Bool),
        ("Str", None) => Ok(Type::Str),
        ("Vec", Some("Int")) => Ok(Type::IntVector),
        ("Vec", Some("Bool")) => Ok(Type::BoolVector),
        ("Vec", Some("Char")) => Ok(Type::CharVector),
        _ => Err(error(
            sources,
            name,
            format!("unknown type '{}'", name.text),
        )),
    }
}
