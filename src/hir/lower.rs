mod functions;

use self::functions::{Signatures, collect_signatures, lower_functions, resolve_type};
use super::{Argument, Call, ComparisonOp, IntegerOp, LocalId, Program, Statement, Type, Value};
use crate::syntax::ast;
use std::{
    collections::{HashMap, HashSet},
    fmt::Display,
    path::Path,
};

pub(crate) fn lower(ast: &ast::Program, path: &Path) -> Result<Program, String> {
    let signatures = collect_signatures(&ast.functions, path)?;
    let functions = lower_functions(&ast.functions, &signatures, path)?;
    let context = Lowering {
        path,
        signatures: &signatures,
        result: ReturnContext::TopLevel,
        loop_depth: 0,
    };
    let mut locals = Vec::new();
    let statements = lower_block(&ast.statements, &mut HashMap::new(), &mut locals, &context)?;
    Ok(Program {
        interactive: ast.interactive,
        locals,
        statements,
        functions,
    })
}

#[derive(Clone, Copy)]
struct Lowering<'context, 'ast> {
    path: &'context Path,
    signatures: &'context Signatures<'ast>,
    result: ReturnContext,
    loop_depth: usize,
}

#[derive(Clone, Copy)]
enum ReturnContext {
    TopLevel,
    Function(Option<Type>),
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
            ast::Statement::Assign {
                name,
                compound,
                value,
            } => {
                let destination = resolve(name, bindings, path)?;
                let value = lower_expression(value, bindings, locals, context)?;
                let expected = locals[destination.0];
                let actual = value.ty(locals);
                if let Some((op, position)) = compound {
                    if expected != Type::Int || actual != Type::Int {
                        return Err(
                            position.diagnostic(path, "compound assignment requires Int operands")
                        );
                    }
                    Statement::Update {
                        destination,
                        op: lower_integer_op(*op),
                        position: *position,
                        value,
                    }
                } else {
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
            }
            ast::Statement::SetIndex {
                name,
                position,
                index,
                compound,
                value,
            } => {
                let vector = resolve(name, bindings, path)?;
                require_type(
                    Value::Local(vector),
                    Type::IntVector,
                    locals,
                    name.position,
                    path,
                    "indexed assignment requires Vec<Int>",
                )?;
                let index = lower_int(index, bindings, locals, context)?;
                let value = lower_int(value, bindings, locals, context)?;
                Statement::SetIndex {
                    vector,
                    position: *position,
                    index,
                    compound: compound.map(|(op, position)| (lower_integer_op(op), position)),
                    value,
                }
            }
            ast::Statement::Read(inputs) => {
                for input in inputs {
                    check_new_binding(&input.name, bindings, path)?;
                    let ty = resolve_type(&input.ty, path)?;
                    let position = input.name.position;
                    let length = match (ty, &input.length) {
                        (Type::Int | Type::Str, None) => None,
                        (Type::IntVector, Some(length)) => {
                            Some(lower_int(length, bindings, locals, context)?)
                        }
                        (Type::IntVector, None) => {
                            return Err(error(path, &input.name, "array input requires a length"));
                        }
                        (Type::Int | Type::Str, Some(length)) => {
                            return Err(length
                                .position()
                                .diagnostic(path, "scalar input cannot specify a length"));
                        }
                        _ => {
                            return Err(error(
                                path,
                                &input.ty.name,
                                "'in' currently requires Int, Vec<Int>, or Str",
                            ));
                        }
                    };
                    let destination = declare(&input.name, ty, bindings, locals, &mut declared);
                    statements.push(match (ty, length) {
                        (Type::Str, None) => Statement::ReadStr {
                            destination,
                            position,
                        },
                        (Type::Int, None) => Statement::ReadInt {
                            destination,
                            position,
                        },
                        (Type::IntVector, Some(length)) => Statement::ReadVector {
                            destination,
                            length,
                            position,
                        },
                        _ => unreachable!("the input shape was already checked"),
                    });
                }
                continue;
            }
            ast::Statement::Return {
                keyword,
                value: expression,
            } => {
                let ReturnContext::Function(result) = context.result else {
                    return Err(error(
                        path,
                        keyword,
                        "'return' is only allowed inside a function",
                    ));
                };
                let value = match (result, expression) {
                    (None, None) => None,
                    (None, Some(_)) => {
                        return Err(error(
                            path,
                            keyword,
                            "this function does not return a value",
                        ));
                    }
                    (Some(_), None) => {
                        return Err(error(path, keyword, "'return' requires a value"));
                    }
                    (Some(expected), Some(expression)) => {
                        let value = lower_expression(expression, bindings, locals, context)?;
                        let actual = value.ty(locals);
                        if actual != expected {
                            return Err(expression.position().diagnostic(
                                path,
                                format!("return expects {expected:?}, got {actual:?}"),
                            ));
                        }
                        Some(value)
                    }
                };
                Statement::Return(value)
            }
            ast::Statement::Call(call) => match lower_call(call, bindings, locals, context)? {
                ResolvedCall::BuiltinValue(value) => Statement::Discard(value),
                ResolvedCall::Push { vector, value } => Statement::Push {
                    vector,
                    value,
                    position: call.name.position,
                },
                ResolvedCall::Function { call, .. } => Statement::Call(call),
            },
            ast::Statement::Write(expressions) => Statement::Write(
                expressions
                    .iter()
                    .map(|expression| lower_expression(expression, bindings, locals, context))
                    .collect::<Result<_, _>>()?,
            ),
            ast::Statement::While {
                condition,
                body,
                else_block,
            } => {
                let loop_context = Lowering {
                    loop_depth: context.loop_depth + 1,
                    ..*context
                };
                Statement::While {
                    condition: lower_condition(condition, bindings, locals, context)?,
                    body: lower_block(body, bindings, locals, &loop_context)?,
                    else_block: lower_block(else_block, bindings, locals, context)?,
                }
            }
            ast::Statement::For {
                name,
                start,
                end,
                body,
                else_block,
            } => {
                let first = lower_expression(start, bindings, locals, context)?;
                let limit = lower_expression(end, bindings, locals, context)?;
                if first.ty(locals) != Type::Int {
                    return Err(start.position().diagnostic(path, "range start must be Int"));
                }
                if limit.ty(locals) != Type::Int {
                    return Err(end.position().diagnostic(path, "range end must be Int"));
                }
                check_new_binding(name, bindings, path)?;
                let destination = LocalId(locals.len());
                locals.push(Type::Int);
                bindings.insert(name.text.as_str(), destination);
                let loop_context = Lowering {
                    loop_depth: context.loop_depth + 1,
                    ..*context
                };
                let body = lower_block(body, bindings, locals, &loop_context)?;
                bindings.remove(name.text.as_str());
                Statement::For {
                    destination,
                    start: first,
                    end: limit,
                    body,
                    else_block: lower_block(else_block, bindings, locals, context)?,
                }
            }
            ast::Statement::Break(position) => {
                if context.loop_depth == 0 {
                    return Err(position.diagnostic(path, "'break' is only allowed inside a loop"));
                }
                Statement::Break
            }
            ast::Statement::Continue(position) => {
                if context.loop_depth == 0 {
                    return Err(
                        position.diagnostic(path, "'continue' is only allowed inside a loop")
                    );
                }
                Statement::Continue
            }
            ast::Statement::If {
                condition,
                then_block,
                else_block,
            } => Statement::If {
                condition: lower_condition(condition, bindings, locals, context)?,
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
    condition: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    Ok(truth(
        lower_expression(condition, bindings, locals, context)?,
        locals,
    ))
}

fn truth(value: Value, locals: &[Type]) -> Value {
    let zero = match value {
        Value::Int(value) => return Value::Bool(value != 0),
        Value::Char(value) => return Value::Bool(value != 0),
        _ => match value.ty(locals) {
            Type::Bool => return value,
            Type::Int => Value::Int(0),
            Type::Char => Value::Char(0),
            Type::IntVector | Type::Str => {
                return Value::Compare {
                    op: ComparisonOp::NotEqual,
                    left: Box::new(Value::Length(Box::new(value))),
                    right: Box::new(Value::Int(0)),
                };
            }
        },
    };
    Value::Compare {
        op: ComparisonOp::NotEqual,
        left: Box::new(value),
        right: Box::new(zero),
    }
}

enum ResolvedCall {
    BuiltinValue(Value),
    Push { vector: LocalId, value: Value },
    Function { call: Call, result: Option<Type> },
}

fn lower_call(
    expression: &ast::Call,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<ResolvedCall, String> {
    let ast::Call { name, arguments } = expression;
    let path = context.path;
    if name.text == "len" && !context.signatures.contains_key("len") {
        let [argument] = arguments.as_slice() else {
            return Err(error(path, name, "'len' expects one argument"));
        };
        let value = lower_expression(argument, bindings, locals, context)?;
        if !matches!(value.ty(locals), Type::IntVector | Type::Str) {
            return Err(argument
                .position()
                .diagnostic(path, "'len' expects Vec<Int> or Str"));
        }
        return Ok(ResolvedCall::BuiltinValue(Value::Length(Box::new(value))));
    }
    if !context.signatures.contains_key(name.text.as_str()) {
        match (name.text.as_str(), arguments.as_slice()) {
            ("push", [target, value]) => {
                let vector = vector_target(target, bindings, locals, context)?;
                let value = lower_int(value, bindings, locals, context)?;
                return Ok(ResolvedCall::Push { vector, value });
            }
            ("pop", [target]) => {
                let vector = vector_target(target, bindings, locals, context)?;
                return Ok(ResolvedCall::BuiltinValue(Value::Pop {
                    vector,
                    position: name.position,
                }));
            }
            ("push", _) => return Err(error(path, name, "'push' expects two arguments")),
            ("pop", _) => return Err(error(path, name, "'pop' expects one argument")),
            _ => {}
        }
    }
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
    let mut references = HashSet::new();
    for (index, (argument, &(expected, by_ref))) in
        arguments.iter().zip(&signature.parameters).enumerate()
    {
        let (value, actual) = if by_ref {
            let ast::Expression::Name(variable) = argument else {
                return Err(argument.position().diagnostic(
                    path,
                    format!(
                        "argument {} of '{}' must be a variable for a 'ref' parameter",
                        index + 1,
                        name.text
                    ),
                ));
            };
            let local = resolve(variable, bindings, path)?;
            if !references.insert(local) {
                return Err(error(
                    path,
                    variable,
                    format!(
                        "variable '{}' is passed by ref more than once in this call",
                        variable.text
                    ),
                ));
            }
            (Argument::Ref(local), locals[local.0])
        } else {
            let value = lower_expression(argument, bindings, locals, context)?;
            let ty = value.ty(locals);
            (Argument::Value(value), ty)
        };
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
    Ok(ResolvedCall::Function {
        call: Call {
            function: signature.id,
            arguments: values,
        },
        result: signature.result,
    })
}

fn vector_target(
    target: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<LocalId, String> {
    let ast::Expression::Name(name) = target else {
        return Err(target
            .position()
            .diagnostic(context.path, "expected a Vec<Int> variable"));
    };
    let local = resolve(name, bindings, context.path)?;
    require_type(
        Value::Local(local),
        Type::IntVector,
        locals,
        name.position,
        context.path,
        "expected a Vec<Int> variable",
    )?;
    Ok(local)
}

fn lower_integer_op(op: ast::IntegerOp) -> IntegerOp {
    match op {
        ast::IntegerOp::Add => IntegerOp::Add,
        ast::IntegerOp::Subtract => IntegerOp::Subtract,
        ast::IntegerOp::Multiply => IntegerOp::Multiply,
        ast::IntegerOp::Divide => IntegerOp::Divide,
        ast::IntegerOp::Remainder => IntegerOp::Remainder,
        ast::IntegerOp::BitAnd => IntegerOp::BitAnd,
        ast::IntegerOp::BitOr => IntegerOp::BitOr,
        ast::IntegerOp::BitXor => IntegerOp::BitXor,
        ast::IntegerOp::ShiftLeft => IntegerOp::ShiftLeft,
        ast::IntegerOp::ShiftRight => IntegerOp::ShiftRight,
        ast::IntegerOp::Power => IntegerOp::Power,
        ast::IntegerOp::Minimum => IntegerOp::Minimum,
        ast::IntegerOp::Maximum => IntegerOp::Maximum,
    }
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
        ast::Expression::Str(token) => {
            let bytes = decode_str(&token.text).map_err(|message| error(path, token, message))?;
            Ok(Value::Str {
                bytes,
                position: token.position,
            })
        }
        ast::Expression::Bool { value, .. } => Ok(Value::Bool(*value)),
        ast::Expression::Name(name) => resolve(name, bindings, path).map(Value::Local),
        ast::Expression::Vector { position, elements } => {
            let elements = elements
                .iter()
                .map(|element| lower_int(element, bindings, locals, context))
                .collect::<Result<_, _>>()?;
            Ok(Value::Vector {
                position: *position,
                elements,
            })
        }
        ast::Expression::RepeatVector {
            position,
            value,
            length,
        } => Ok(Value::RepeatVector {
            position: *position,
            value: Box::new(lower_int(value, bindings, locals, context)?),
            length: Box::new(lower_int(length, bindings, locals, context)?),
        }),
        ast::Expression::Index {
            position,
            vector,
            index,
        } => {
            let operand = lower_expression(vector, bindings, locals, context)?;
            let element = match operand.ty(locals) {
                Type::IntVector => Type::Int,
                Type::Str => Type::Char,
                _ => {
                    return Err(vector
                        .position()
                        .diagnostic(path, "indexing requires Vec<Int> or Str"));
                }
            };
            let index = lower_int(index, bindings, locals, context)?;
            Ok(Value::Index {
                position: *position,
                vector: Box::new(operand),
                index: Box::new(index),
                element,
            })
        }
        ast::Expression::If {
            origin,
            condition,
            then_value,
            else_value,
        } => {
            let test = lower_condition(condition, bindings, locals, context)?;
            let mut consequent = lower_expression(then_value, bindings, locals, context)?;
            let mut alternative = lower_expression(else_value, bindings, locals, context)?;
            if matches!(origin, ast::IfOrigin::Logical(_)) {
                consequent = truth(consequent, locals);
                alternative = truth(alternative, locals);
            }
            let result = consequent.ty(locals);
            let other_type = alternative.ty(locals);
            if result != other_type {
                return Err(else_value.position().diagnostic(
                    path,
                    format!(
                        "if branches must have the same type, got {result:?} and {other_type:?}"
                    ),
                ));
            }
            Ok(Value::If {
                condition: Box::new(test),
                then_value: Box::new(consequent),
                else_value: Box::new(alternative),
                result,
            })
        }
        ast::Expression::Call(expression) => {
            match lower_call(expression, bindings, locals, context)? {
                ResolvedCall::BuiltinValue(value) => Ok(value),
                ResolvedCall::Push { .. } => Err(error(
                    path,
                    &expression.name,
                    "'push' does not return a value",
                )),
                ResolvedCall::Function {
                    call,
                    result: Some(result),
                } => Ok(Value::Call { call, result }),
                ResolvedCall::Function { result: None, .. } => Err(error(
                    path,
                    &expression.name,
                    format!(
                        "function '{}' does not return a value",
                        expression.name.text
                    ),
                )),
            }
        }
        ast::Expression::Positive { operator, operand }
        | ast::Expression::BitNot { operator, operand } => {
            let value = lower_expression(operand, bindings, locals, context)?;
            if value.ty(locals) != Type::Int {
                return Err(error(
                    path,
                    operator,
                    format!("unary '{}' requires an Int operand", operator.text),
                ));
            }
            if matches!(expression, ast::Expression::Positive { .. }) {
                return Ok(value);
            }
            Ok(Value::Binary {
                op: IntegerOp::BitXor,
                position: operator.position,
                left: Box::new(value),
                right: Box::new(Value::Int(-1)),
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
                op: IntegerOp::Subtract,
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
            let equality = matches!(op, ast::ComparisonOp::Equal | ast::ComparisonOp::NotEqual);
            let left_type = left.ty(locals);
            let right_type = right.ty(locals);
            let operands = if equality {
                "two Int or two Char operands"
            } else {
                "Int operands"
            };
            if left_type != right_type
                || !(left_type == Type::Int || equality && left_type == Type::Char)
            {
                return Err(error(
                    path,
                    operator,
                    format!("'{}' requires {operands}", operator.text),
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
            Ok(Value::Binary {
                op: lower_integer_op(*op),
                position: operator.position,
                left: Box::new(left),
                right: Box::new(right),
            })
        }
    }
}

fn lower_int(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let value = lower_expression(expression, bindings, locals, context)?;
    require_type(
        value,
        Type::Int,
        locals,
        expression.position(),
        context.path,
        "expected Int",
    )
}

fn require_type(
    value: Value,
    expected: Type,
    locals: &[Type],
    position: crate::source::Position,
    path: &Path,
    message: &str,
) -> Result<Value, String> {
    if value.ty(locals) != expected {
        return Err(position.diagnostic(path, message));
    }
    Ok(value)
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
        [b'\\', escape] => decode_escape(*escape).ok_or("unsupported character escape"),
        [c] if c.is_ascii() => Ok(*c),
        _ => Err("Char requires one ASCII character"),
    }
}

fn decode_str(text: &str) -> Result<Vec<u8>, &'static str> {
    if !text.is_ascii() {
        return Err("Str requires ASCII characters");
    }
    let mut source = text.as_bytes()[1..text.len() - 1].iter().copied();
    let mut bytes = Vec::new();
    while let Some(byte) = source.next() {
        if byte == b'\\' {
            bytes.push(
                source
                    .next()
                    .and_then(decode_escape)
                    .ok_or("unsupported string escape")?,
            );
        } else {
            bytes.push(byte);
        }
    }
    Ok(bytes)
}

fn decode_escape(byte: u8) -> Option<u8> {
    match byte {
        b'n' => Some(b'\n'),
        b'r' => Some(b'\r'),
        b't' => Some(b'\t'),
        b'0' => Some(b'\0'),
        b'\\' | b'\'' | b'"' => Some(byte),
        _ => None,
    }
}
