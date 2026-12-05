use super::{Lowering, ReturnContext, check_new_binding, error, lower_block};
use crate::{
    hir::{Function, FunctionId, LocalId, Type, flow},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Signatures<'ast> {
    by_name: HashMap<&'ast str, Vec<FunctionId>>,
    declarations: Vec<Signature>,
}

impl Signatures<'_> {
    pub(super) fn named(&self, name: &str) -> impl Iterator<Item = &Signature> {
        self.by_name
            .get(name)
            .into_iter()
            .flatten()
            .map(|id| &self.declarations[id.0])
    }
}

pub(super) struct Signature {
    pub(super) id: FunctionId,
    pub(super) parameters: Vec<(Type, bool)>,
    pub(super) result: Option<Type>,
}

pub(super) fn collect_signatures<'ast>(
    functions: &'ast [ast::Function],
    sources: &SourceFiles,
) -> Result<Signatures<'ast>, String> {
    let mut signatures = Signatures::default();
    for (index, function) in functions.iter().enumerate() {
        let name = &function.name;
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
        let id = FunctionId(index);
        signatures.by_name.entry(&name.text).or_default().push(id);
        signatures.declarations.push(Signature {
            id,
            parameters,
            result,
        });
    }
    Ok(signatures)
}

pub(super) fn lower_functions(
    functions: &[ast::Function],
    signatures: &Signatures<'_>,
    sources: &SourceFiles,
) -> Result<Vec<Function>, String> {
    let mut lowered = Vec::with_capacity(functions.len());
    for (function, signature) in functions.iter().zip(&signatures.declarations) {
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
    if let Some(element) = &ty.argument {
        return Ok(Type::vector_of(resolve_type(element, sources)?));
    }
    match name.text.as_str() {
        "Int" => Ok(Type::Int),
        "Char" => Ok(Type::Char),
        "Bool" => Ok(Type::Bool),
        "Str" => Ok(Type::Str),
        _ => Err(error(
            sources,
            name,
            format!("unknown type '{}'", name.text),
        )),
    }
}
