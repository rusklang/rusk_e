use super::{Lowering, calls::resolve_overload};
use crate::{
    hir::{Reader, Type},
    source::Position,
    syntax::ast::Lexeme,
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
    match ty {
        Type::Int | Type::Bool | Type::Str | Type::Char => Ok(Reader::Token),
        Type::Tuple(items) => Ok(Reader::Tuple(
            items
                .iter()
                .map(|field| Ok((field.clone(), resolve(field, position, context)?)))
                .collect::<Result<_, String>>()?,
        )),
        _ => Err(position.diagnostic(context.sources, format!("no input reader for {ty:?}"))),
    }
}
