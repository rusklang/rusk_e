use crate::frontend::ast;
use std::path::Path;

pub(crate) struct Program {
    pub(crate) output: Literal,
}

#[derive(Clone, Copy)]
pub(crate) enum Literal {
    Int(i64),
    Char(u8),
}

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let literal = &ast.output;
    let output = match literal.kind {
        ast::LiteralKind::Int => literal
            .text
            .parse::<i64>()
            .map(Literal::Int)
            .map_err(|_| "integer literal out of range for Int"),
        ast::LiteralKind::Char => decode_char(&literal.text).map(Literal::Char),
    }
    .map_err(|error| {
        format!(
            "{}:{}:{}: {error}",
            path.display(),
            literal.line,
            literal.column,
        )
    })?;
    Ok(Program { output })
}

fn decode_char(text: &str) -> Result<u8, &'static str> {
    let bytes = text.as_bytes();
    match &bytes[1..bytes.len() - 1] {
        [b'\\', b'n'] => Ok(b'\n'),
        [b'\\', b'r'] => Ok(b'\r'),
        [b'\\', b't'] => Ok(b'\t'),
        [b'\\', b'0'] => Ok(b'\0'),
        [b'\\', c @ (b'\\' | b'\'' | b'"')] => Ok(*c),
        [b'\\', ..] => Err("unsupported character escape"),
        [c] if c.is_ascii() => Ok(*c),
        _ => Err("Char requires one ASCII character"),
    }
}
