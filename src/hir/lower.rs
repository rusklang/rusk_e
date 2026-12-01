mod functions;

use self::functions::{Signatures, collect_signatures, lower_functions};
use super::{ArithmeticOp, ComparisonOp, LocalId, Program, Statement, Type, Value};
use crate::syntax::ast;
use std::{collections::HashMap, fmt::Display, path::Path};

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let signatures = collect_signatures(&ast.functions, path)?;
    let functions = lower_functions(&ast.functions, &signatures, path)?;
    let context = Lowering {
        path,
        signatures: &signatures,
        result: None,
    };
    let mut locals = Vec::new();
    let statements = lower_block(&ast.statements, &mut HashMap::new(), &mut locals, &context)?;
    Ok(Program {
        locals,
        statements,
        functions,
    })
}

struct Lowering<'context, 'ast> {
    path: &'context Path,
    signatures: &'context Signatures<'ast>,
    result: Option<Type>,
}

fn lower_block<'ast>(
    block: &'ast [ast::Statement],
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Vec<Statement>, String> {
    let path = context.path;
    let mut declared = Vec::new();
    let mut statements = Vec::with_capacity(block.len());
    for statement in block {
        let lowered = match statement {
            ast::Statement::Let { name, value } => {
                check_new_binding(name, bindings, path)?;
                let value = lower_expression(value, bindings, locals, context)?;
                let destination = declare(name, value.ty(locals), bindings, locals, &mut declared);
                Statement::Assign { destination, value }
            }
            ast::Statement::Assign { name, value } => {
                let destination = resolve(name, bindings, path)?;
                let value = lower_expression(value, bindings, locals, context)?;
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
            ast::Statement::Read(inputs) => {
                for input in inputs {
                    check_new_binding(&input.name, bindings, path)?;
                    if input.ty.text != "Int" {
                        return Err(error(
                            path,
                            &input.ty,
                            "'in' currently requires the Int type",
                        ));
                    }
                    let destination =
                        declare(&input.name, Type::Int, bindings, locals, &mut declared);
                    statements.push(Statement::ReadInt {
                        destination,
                        position: input.name.position,
                    });
                }
                continue;
            }
            ast::Statement::Return {
                keyword,
                value: expression,
            } => {
                let expected = context.result.ok_or_else(|| {
                    error(path, keyword, "'return' is only allowed inside a function")
                })?;
                let value = lower_expression(expression, bindings, locals, context)?;
                let actual = value.ty(locals);
                if actual != expected {
                    return Err(expression
                        .position()
                        .diagnostic(path, format!("return expects {expected:?}, got {actual:?}")));
                }
                Statement::Return(value)
            }
            ast::Statement::Write(expression) => {
                Statement::Write(lower_expression(expression, bindings, locals, context)?)
            }
            ast::Statement::While { condition, body } => Statement::While {
                condition: lower_condition("while", condition, bindings, locals, context)?,
                body: lower_block(body, bindings, locals, context)?,
            },
            ast::Statement::If {
                condition,
                then_block,
                else_block,
            } => Statement::If {
                condition: lower_condition("if", condition, bindings, locals, context)?,
                then_block: lower_block(then_block, bindings, locals, context)?,
                else_block: lower_block(else_block, bindings, locals, context)?,
            },
        };
        statements.push(lowered);
    }
    for name in declared {
        bindings.remove(name);
    }
    Ok(statements)
}

fn check_new_binding(
    name: &ast::Lexeme,
    bindings: &HashMap<&str, LocalId>,
    path: &Path,
) -> Result<(), String> {
    if bindings.contains_key(name.text.as_str()) {
        return Err(error(
            path,
            name,
            format!("duplicate variable '{}'", name.text),
        ));
    }
    Ok(())
}

fn declare<'ast>(
    name: &'ast ast::Lexeme,
    ty: Type,
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    declared: &mut Vec<&'ast str>,
) -> LocalId {
    let destination = LocalId(locals.len());
    locals.push(ty);
    bindings.insert(name.text.as_str(), destination);
    declared.push(name.text.as_str());
    destination
}

fn lower_condition(
    keyword: &str,
    condition: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let value = lower_expression(condition, bindings, locals, context)?;
    if value.ty(locals) != Type::Bool {
        return Err(condition.position().diagnostic(
            context.path,
            format!("'{keyword}' requires a Bool condition"),
        ));
    }
    Ok(value)
}

fn lower_expression(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let path = context.path;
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
        ast::Expression::If {
            condition,
            then_value,
            else_value,
            ..
        } => {
            let condition = lower_condition("if", condition, bindings, locals, context)?;
            let then_value = lower_expression(then_value, bindings, locals, context)?;
            let other_value = lower_expression(else_value, bindings, locals, context)?;
            let result = then_value.ty(locals);
            let other_type = other_value.ty(locals);
            if result != other_type {
                return Err(else_value.position().diagnostic(
                    path,
                    format!(
                        "if branches must have the same type, got {result:?} and {other_type:?}"
                    ),
                ));
            }
            Ok(Value::If {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(other_value),
                result,
            })
        }
        ast::Expression::And {
            operator,
            left,
            right,
        } => {
            let left = lower_expression(left, bindings, locals, context)?;
            let right = lower_expression(right, bindings, locals, context)?;
            if left.ty(locals) != Type::Bool || right.ty(locals) != Type::Bool {
                return Err(error(path, operator, "'&&' requires Bool operands"));
            }
            Ok(Value::If {
                condition: Box::new(left),
                then_value: Box::new(right),
                else_value: Box::new(Value::Bool(false)),
                result: Type::Bool,
            })
        }
        ast::Expression::Call { name, arguments } => {
            let signature = context
                .signatures
                .get(name.text.as_str())
                .ok_or_else(|| error(path, name, format!("undefined function '{}'", name.text)))?;
            if arguments.len() != signature.parameters.len() {
                return Err(error(
                    path,
                    name,
                    format!(
                        "'{}' expects {} arguments, got {}",
                        name.text,
                        signature.parameters.len(),
                        arguments.len()
                    ),
                ));
            }
            let mut values = Vec::with_capacity(arguments.len());
            for (index, (argument, &expected)) in
                arguments.iter().zip(&signature.parameters).enumerate()
            {
                let value = lower_expression(argument, bindings, locals, context)?;
                let actual = value.ty(locals);
                if actual != expected {
                    return Err(argument.position().diagnostic(
                        path,
                        format!(
                            "argument {} of '{}' expects {expected:?}, got {actual:?}",
                            index + 1,
                            name.text
                        ),
                    ));
                }
                values.push(value);
            }
            Ok(Value::Call {
                function: signature.id,
                result: signature.result,
                arguments: values,
            })
        }
        ast::Expression::Negate { operator, operand } => {
            if let ast::Expression::Int(token) = operand.as_ref() {
                // Parse the sign together with the digits so Int::MIN is representable.
                return format!("-{}", token.text)
                    .parse::<i64>()
                    .map(Value::Int)
                    .map_err(|_| error(path, operator, "integer literal out of range for Int"));
            }
            let value = lower_expression(operand, bindings, locals, context)?;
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
            let left = lower_expression(left, bindings, locals, context)?;
            let right = lower_expression(right, bindings, locals, context)?;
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
            let left = lower_expression(left, bindings, locals, context)?;
            let right = lower_expression(right, bindings, locals, context)?;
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
