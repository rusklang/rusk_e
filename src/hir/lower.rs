use super::{LocalId, Program, Statement, Value};
use crate::syntax::ast;
use std::{collections::HashMap, fmt::Display, path::Path};

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let mut bindings = HashMap::new();
    let mut locals = Vec::new();
    let mut statements = Vec::with_capacity(ast.statements.len());
    for statement in &ast.statements {
        let lowered = match statement {
            ast::Statement::Let { name, value } => {
                if bindings.contains_key(name.text.as_str()) {
                    return Err(error(
                        path,
                        name,
                        format!("duplicate variable '{}'", name.text),
                    ));
                }
                let value = lower_expression(value, &bindings, path)?;
                let destination = LocalId(locals.len());
                locals.push(value.ty(&locals));
                bindings.insert(name.text.as_str(), destination);
                Statement::Assign { destination, value }
            }
            ast::Statement::Assign { name, value } => {
                let destination = resolve(name, &bindings, path)?;
                let value = lower_expression(value, &bindings, path)?;
                let expected = locals[destination.0];
                let actual = value.ty(&locals);
                if expected != actual {
                    return Err(error(
                        path,
                        name,
                        format!(
                            "cannot assign {actual:?} to '{}' of type {expected:?}",
                            name.text
                        ),
                    ));
                }
                Statement::Assign { destination, value }
            }
            ast::Statement::Write(value) => {
                Statement::Write(lower_expression(value, &bindings, path)?)
            }
        };
        statements.push(lowered);
    }
    Ok(Program { locals, statements })
}

fn lower_expression(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    path: &Path,
) -> Result<Value, String> {
    match expression {
        ast::Expression::Int(token) => token
            .text
            .parse::<i64>()
            .map(Value::Int)
            .map_err(|_| error(path, token, "integer literal out of range for Int")),
        ast::Expression::Char(token) => decode_char(&token.text)
            .map(Value::Char)
            .map_err(|message| error(path, token, message)),
        ast::Expression::Name(name) => resolve(name, bindings, path).map(Value::Local),
    }
}

fn resolve(
    name: &ast::Lexeme,
    bindings: &HashMap<&str, LocalId>,
    path: &Path,
) -> Result<LocalId, String> {
    bindings
        .get(name.text.as_str())
        .copied()
        .ok_or_else(|| error(path, name, format!("undefined variable '{}'", name.text)))
}

fn error(path: &Path, token: &ast::Lexeme, message: impl Display) -> String {
    format!(
        "{}:{}:{}: {message}",
        path.display(),
        token.line,
        token.column,
    )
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
