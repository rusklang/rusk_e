use super::{Lowering, check_new_binding, error, lower_block};
use crate::{
    hir::{Function, FunctionId, LocalId, Statement, Type, Value},
    syntax::ast,
};
use std::{collections::HashMap, path::Path};

pub(super) type Signatures<'ast> = HashMap<&'ast str, Signature>;

pub(super) struct Signature {
    pub(super) id: FunctionId,
    pub(super) parameters: Vec<Type>,
    pub(super) result: Type,
}

pub(super) fn collect_signatures<'ast>(
    functions: &'ast [ast::Function],
    path: &Path,
) -> Result<Signatures<'ast>, String> {
    let mut signatures = HashMap::with_capacity(functions.len());
    for (index, function) in functions.iter().enumerate() {
        let name = &function.name;
        if signatures.contains_key(name.text.as_str()) {
            return Err(error(
                path,
                name,
                format!("duplicate function '{}'", name.text),
            ));
        }
        let parameters = function
            .parameters
            .iter()
            .map(|parameter| resolve_type(&parameter.ty, path))
            .collect::<Result<Vec<_>, _>>()?;
        let result = resolve_type(&function.result, path)?;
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
    path: &Path,
) -> Result<Vec<Function>, String> {
    let mut lowered = Vec::with_capacity(functions.len());
    for function in functions {
        let signature = &signatures[function.name.text.as_str()];
        let mut locals = signature.parameters.clone();
        let mut bindings = HashMap::with_capacity(locals.len());
        for (index, parameter) in function.parameters.iter().enumerate() {
            let name = &parameter.name;
            check_new_binding(name, &bindings, path)?;
            bindings.insert(name.text.as_str(), LocalId(index));
        }
        let context = Lowering {
            path,
            signatures,
            result: Some(signature.result),
        };
        let statements = lower_block(&function.body, &mut bindings, &mut locals, &context)?;
        if falls_through(&statements) {
            return Err(error(
                path,
                &function.name,
                format!(
                    "function '{}' may finish without returning a value",
                    function.name.text
                ),
            ));
        }
        lowered.push(Function {
            locals,
            parameter_count: signature.parameters.len(),
            result: signature.result,
            statements,
        });
    }
    Ok(lowered)
}

fn resolve_type(name: &ast::Lexeme, path: &Path) -> Result<Type, String> {
    match name.text.as_str() {
        "Int" => Ok(Type::Int),
        "Char" => Ok(Type::Char),
        "Bool" => Ok(Type::Bool),
        _ => Err(error(path, name, format!("unknown type '{}'", name.text))),
    }
}

fn falls_through(statements: &[Statement]) -> bool {
    statements.iter().all(|statement| match statement {
        Statement::Return(_)
        | Statement::While {
            condition: Value::Bool(true),
            ..
        } => false,
        Statement::If {
            condition: Value::Bool(true),
            then_block,
            ..
        } => falls_through(then_block),
        Statement::If {
            condition: Value::Bool(false),
            else_block,
            ..
        } => falls_through(else_block),
        Statement::If {
            then_block,
            else_block,
            ..
        } => falls_through(then_block) || falls_through(else_block),
        _ => true,
    })
}
