use super::{ArithmeticOp, ComparisonOp, LocalId, Program, Statement, Type, Value};
use crate::syntax::ast;
use std::{collections::HashMap, fmt::Display, path::Path};

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let mut locals = Vec::new();
    let statements = lower_block(&ast.statements, &mut HashMap::new(), &mut locals, path)?;
    Ok(Program { locals, statements })
}

fn lower_block<'ast>(
    block: &'ast [ast::Statement],
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    path: &Path,
) -> Result<Vec<Statement>, String> {
    let mut declared = Vec::new();
    let mut statements = Vec::with_capacity(block.len());
    for statement in block {
        let lowered = match statement {
            ast::Statement::Let { name, value } => {
                if bindings.contains_key(name.text.as_str()) {
                    return Err(error(
                        path,
                        name,
                        format!("duplicate variable '{}'", name.text),
                    ));
                }
                let value = lower_expression(value, bindings, locals, path)?;
                let destination = LocalId(locals.len());
                locals.push(value.ty(locals));
                bindings.insert(name.text.as_str(), destination);
                declared.push(name.text.as_str());
                Statement::Assign { destination, value }
            }
            ast::Statement::Assign { name, value } => {
                let destination = resolve(name, bindings, path)?;
                let value = lower_expression(value, bindings, locals, path)?;
                let expected = locals[destination.0];
                let actual = value.ty(locals);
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
            ast::Statement::Write(expression) => {
                let value = lower_expression(expression, bindings, locals, path)?;
                if value.ty(locals) == Type::Bool {
                    return Err(expression
                        .position()
                        .diagnostic(path, "'wt' requires an Int or Char"));
                }
                Statement::Write(value)
            }
            ast::Statement::If {
                condition,
                then_block,
                else_block,
            } => {
                let value = lower_expression(condition, bindings, locals, path)?;
                if value.ty(locals) != Type::Bool {
                    return Err(condition
                        .position()
                        .diagnostic(path, "'if' requires a Bool condition"));
                }
                Statement::If {
                    condition: value,
                    then_block: lower_block(then_block, bindings, locals, path)?,
                    else_block: lower_block(else_block, bindings, locals, path)?,
                }
            }
        };
        statements.push(lowered);
    }
    for name in declared {
        bindings.remove(name);
    }
    Ok(statements)
}

fn lower_expression(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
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
        ast::Expression::Bool { value, .. } => Ok(Value::Bool(*value)),
        ast::Expression::Name(name) => resolve(name, bindings, path).map(Value::Local),
        ast::Expression::Negate { operator, operand } => {
            if let ast::Expression::Int(token) = operand.as_ref() {
                // Parse the sign together with the digits so Int::MIN is representable.
                return format!("-{}", token.text)
                    .parse::<i64>()
                    .map(Value::Int)
                    .map_err(|_| error(path, operator, "integer literal out of range for Int"));
            }
            let value = lower_expression(operand, bindings, locals, path)?;
            if value.ty(locals) != Type::Int {
                return Err(error(path, operator, "unary '-' requires an Int operand"));
            }
            Ok(Value::Binary {
                op: ArithmeticOp::Subtract,
                position: operator.position,
                left: Box::new(Value::Int(0)),
                right: Box::new(value),
            })
        }
        ast::Expression::Compare {
            op,
            operator,
            left,
            right,
        } => {
            let left = lower_expression(left, bindings, locals, path)?;
            let right = lower_expression(right, bindings, locals, path)?;
            if left.ty(locals) != Type::Int || right.ty(locals) != Type::Int {
                return Err(error(
                    path,
                    operator,
                    format!("'{}' requires Int operands", operator.text),
                ));
            }
            let op = match op {
                ast::ComparisonOp::Equal => ComparisonOp::Equal,
                ast::ComparisonOp::NotEqual => ComparisonOp::NotEqual,
                ast::ComparisonOp::Less => ComparisonOp::Less,
                ast::ComparisonOp::LessEqual => ComparisonOp::LessEqual,
                ast::ComparisonOp::Greater => ComparisonOp::Greater,
                ast::ComparisonOp::GreaterEqual => ComparisonOp::GreaterEqual,
            };
            Ok(Value::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
            })
        }
        ast::Expression::Binary {
            op,
            operator,
            left,
            right,
        } => {
            let left = lower_expression(left, bindings, locals, path)?;
            let right = lower_expression(right, bindings, locals, path)?;
            if left.ty(locals) != Type::Int || right.ty(locals) != Type::Int {
                return Err(error(
                    path,
                    operator,
                    format!("'{}' requires Int operands", operator.text),
                ));
            }
            let op = match op {
                ast::ArithmeticOp::Add => ArithmeticOp::Add,
                ast::ArithmeticOp::Subtract => ArithmeticOp::Subtract,
                ast::ArithmeticOp::Multiply => ArithmeticOp::Multiply,
                ast::ArithmeticOp::Divide => ArithmeticOp::Divide,
                ast::ArithmeticOp::Remainder => ArithmeticOp::Remainder,
            };
            Ok(Value::Binary {
                op,
                position: operator.position,
                left: Box::new(left),
                right: Box::new(right),
            })
        }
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
    token.position.diagnostic(path, message)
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
