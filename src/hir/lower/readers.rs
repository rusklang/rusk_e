use super::{Lowering, calls::resolve_overload};
use crate::{
    hir::{LocalId, Reader, Type, Value},
    source::Position,
    syntax::ast::{self, Lexeme},
};

pub(super) fn resolve(
    ty: &Type,
    position: Position,
    context: &Lowering<'_, '_>,
) -> Result<Reader, String> {
    let name = Lexeme {
        text: "__read__".into(),
        position,
    };
    if let Some(signature) = resolve_overload(&name, &[], &[], Some(ty.clone()), context)? {
        return Ok(Reader::Function(signature.id));
    }
    if *ty == Type::Float {
        let parser = Lexeme {
            text: "Float".into(),
            position,
        };
        let arguments = [super::generics::ArgumentType::known(Type::Str)];
        let signature = resolve_overload(&parser, &arguments, &[], Some(Type::Float), context)?
            .expect("built-in floating point parser");
        return Ok(Reader::Float(signature.id));
    }
    match ty {
        Type::Int | Type::Int128 | Type::Bool | Type::Str | Type::Char => Ok(Reader::Token),
        Type::Tuple(items) => Ok(Reader::Tuple(
            items
                .iter()
                .map(|field| Ok((field.clone(), resolve(field, position, context)?)))
                .collect::<Result<_, String>>()?,
        )),
        _ => Err(position.diagnostic(context.sources, format!("no input reader for {ty:?}"))),
    }
}

pub(super) enum Input {
    Call(Value),
    Tokens { reader: Reader, lengths: Vec<Value> },
}

pub(super) fn lower_input(
    input: &ast::InputBinding,
    ty: &Type,
    bindings: &std::collections::HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Input, String> {
    let sources = context.sources;
    let position = input.name.position;
    let name = Lexeme {
        text: "__read__".into(),
        position,
    };
    let (_, hints) = super::calls::argument_hints(
        (&name, &input.keywords),
        &input.lengths,
        bindings,
        locals,
        &[],
        Some(ty.clone()),
        context,
    );
    let values = input
        .lengths
        .iter()
        .zip(hints)
        .map(|(arg, hint)| super::lower_expected(arg, bindings, locals, context, hint))
        .collect::<Result<Vec<_>, _>>()?;
    let types = values
        .iter()
        .map(|v| super::generics::ArgumentType::from_value(v, locals))
        .collect::<Vec<_>>();
    if let Some(signature) = super::calls::resolve_at(
        &name,
        Some(&name),
        &input.keywords,
        &types,
        &[],
        Some(ty.clone()),
        context,
    )? {
        let call = super::calls::bind_arguments(
            &name,
            input.lengths.iter(),
            &signature,
            values,
            locals,
            context,
        )?;
        return Ok(Input::Call(Value::Call {
            call,
            result: ty.clone(),
        }));
    }
    if let Some(key) = input.keywords.first() {
        return Err(super::error(
            sources,
            key,
            format!("no input reader matches named argument '{}'", key.text),
        ));
    }
    let item = ty
        .input_element()
        .ok_or_else(|| position.diagnostic(sources, format!("no input reader for {ty:?}")))?;
    let reader = resolve(item, position, context)?;
    let depth = ty.input_depth();
    if input.lengths.len() != depth {
        if input.lengths.is_empty() {
            return Err(super::error(
                sources,
                &input.name,
                "array input requires a length",
            ));
        }
        if depth == 0 {
            return Err(input.lengths[0]
                .position()
                .diagnostic(sources, "scalar input cannot specify a length"));
        }
        return Err(super::error(
            sources,
            &input.name,
            format!("array input requires {depth} lengths"),
        ));
    }
    let lengths = values
        .into_iter()
        .zip(&input.lengths)
        .map(|(value, arg)| {
            super::require_type(
                value,
                Type::Int,
                locals,
                arg.position(),
                sources,
                "expected Int",
            )
        })
        .collect::<Result<_, _>>()?;
    Ok(Input::Tokens { reader, lengths })
}
