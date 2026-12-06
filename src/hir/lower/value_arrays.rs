use super::{calls::ResolvedCall, error, require_type};
use crate::{
    hir::{Statement, Type, Value},
    source::SourceFiles,
    syntax::ast,
};

pub(super) fn from_vector(
    name: &ast::Lexeme,
    mut value: Value,
    hint: Option<Type>,
    locals: &[Type],
    sources: &SourceFiles,
) -> Result<Value, String> {
    if let Some(element) = hint {
        value.infer_vector_type(Type::vector_of(element.clone()));
        if value.ty(locals) != Type::vector_of(element.clone()) {
            return Err(error(sources, name, format!("expected Vec<{element:?}>")));
        }
    }
    let Type::Vector(element) = value.ty(locals) else {
        return Err(error(sources, name, "ValueArray expects a Vec"));
    };
    Ok(Value::Convert {
        value: Box::new(value),
        result: Type::ValueArray(element),
        position: name.position,
    })
}

// The receiver and explicit arguments have already been lowered in source order.
pub(super) fn method(
    expression: &ast::Call,
    values: Vec<Value>,
    element: Type,
    locals: &[Type],
    context: &super::Lowering<'_, '_>,
) -> Result<ResolvedCall, String> {
    let sources = context.sources;
    let name = &expression.name;
    let position = name.position;
    let mut args = values.into_iter();
    let array = args.next().expect("ValueArray receiver");
    match (name.text.as_str(), args.len()) {
        ("to_vec", 0) => {
            return Ok(ResolvedCall::BuiltinValue(Value::Convert {
                value: Box::new(array),
                result: Type::vector_of(element),
                position,
            }));
        }
        ("get", 1) | ("set", 2) => {}
        _ => {
            return Err(error(
                sources,
                name,
                format!("invalid arguments to '{}'", name.text),
            ));
        }
    }
    let index = require_type(
        args.next().unwrap(),
        Type::Int,
        locals,
        expression.arguments[1].position(),
        sources,
        "expected Int index",
    )?;
    if let Some(mut item) = args.next() {
        let vector =
            super::calls::sequence_target(&expression.arguments[0], array, locals, context, false)?;
        item.infer_vector_type(element.clone());
        let value = require_type(
            item,
            element,
            locals,
            expression.arguments[2].position(),
            sources,
            "wrong ValueArray element type",
        )?;
        Ok(ResolvedCall::Statement(Box::new(Statement::SetElement {
            vector,
            index,
            value,
            position,
        })))
    } else {
        Ok(ResolvedCall::BuiltinValue(Value::Index {
            vector: Box::new(array),
            index: Box::new(index),
            element,
            position,
        }))
    }
}
