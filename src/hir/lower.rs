mod functions;

use self::functions::{Signatures, collect_signatures, lower_functions, resolve_type};
use super::{
    Argument, Call, ComparisonOp, ForSource, IntegerOp, LocalId, Program, Statement, Type, Value,
};
use crate::{
    source::SourceFiles,
    syntax::{
        ast,
        literal::{decode_char, decode_str},
    },
};
use std::{
    collections::{HashMap, HashSet},
    fmt::Display,
};

pub(crate) fn lower(ast: &ast::Program, sources: &SourceFiles) -> Result<Program, String> {
    let signatures = collect_signatures(&ast.functions, sources)?;
    let functions = lower_functions(&ast.functions, &signatures, sources)?;
    let context = Lowering {
        sources,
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
    sources: &'context SourceFiles,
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
    let sources = context.sources;
    let mut declared = Vec::new();
    let mut statements = Vec::with_capacity(block.len());
    for statement in block {
        let lowered = match statement {
            ast::Statement::Block(body) => {
                statements.extend(lower_block(body, bindings, locals, context)?);
                continue;
            }
            ast::Statement::Let { name, value } => {
                check_new_binding(name, bindings, sources)?;
                let value = lower_expression(value, bindings, locals, context)?;
                let destination = declare(name, value.ty(locals), bindings, locals, &mut declared);
                Statement::Assign { destination, value }
            }
            ast::Statement::Assign {
                name,
                compound,
                value,
            } => {
                let destination = resolve(name, bindings, sources)?;
                let value = lower_expression(value, bindings, locals, context)?;
                let expected = locals[destination.0];
                let actual = value.ty(locals);
                if let Some((op, position)) = compound {
                    if lower_integer_op(*op).result(expected, actual) != Some(expected) {
                        return Err(position
                            .diagnostic(sources, "invalid operand types for compound assignment"));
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
                            sources,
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
                let vector = resolve(name, bindings, sources)?;
                let element = match locals[vector.0] {
                    Type::IntVector => Type::Int,
                    Type::Str => Type::Char,
                    _ => {
                        return Err(error(
                            sources,
                            name,
                            "indexed assignment requires Vec<Int> or Str",
                        ));
                    }
                };
                let index = lower_int(index, bindings, locals, context)?;
                let position_of_value = value.position();
                let value = lower_expression(value, bindings, locals, context)?;
                let actual = value.ty(locals);
                if let Some((op, position)) = compound {
                    if lower_integer_op(*op).result(element, actual) != Some(element) {
                        return Err(position
                            .diagnostic(sources, "invalid operand types for compound assignment"));
                    }
                } else if actual != element {
                    return Err(
                        position_of_value.diagnostic(sources, format!("expected {element:?}"))
                    );
                }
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
                    let (ty, existing) = if let Some(annotation) = &input.ty {
                        check_new_binding(&input.name, bindings, sources)?;
                        (resolve_type(annotation, sources)?, None)
                    } else {
                        let local = resolve(&input.name, bindings, sources)?;
                        (locals[local.0], Some(local))
                    };
                    let position = input.name.position;
                    let length = match (ty, &input.length) {
                        (Type::Int | Type::Str | Type::Char, None) => None,
                        (Type::IntVector, Some(length)) => {
                            Some(lower_int(length, bindings, locals, context)?)
                        }
                        (Type::IntVector, None) => {
                            return Err(error(
                                sources,
                                &input.name,
                                "array input requires a length",
                            ));
                        }
                        (Type::Int | Type::Str | Type::Char, Some(length)) => {
                            return Err(length
                                .position()
                                .diagnostic(sources, "scalar input cannot specify a length"));
                        }
                        _ => {
                            return Err(error(
                                sources,
                                input
                                    .ty
                                    .as_ref()
                                    .map_or(&input.name, |annotation| &annotation.name),
                                "input requires Int, Char, Vec<Int>, or Str",
                            ));
                        }
                    };
                    let destination = existing.unwrap_or_else(|| {
                        declare(&input.name, ty, bindings, locals, &mut declared)
                    });
                    statements.push(match (ty, length) {
                        (Type::Char, None) => Statement::Assign {
                            destination,
                            value: Value::ReadChar(position),
                        },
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
                        sources,
                        keyword,
                        "'return' is only allowed inside a function",
                    ));
                };
                let value = match (result, expression) {
                    (None, None) => None,
                    (None, Some(_)) => {
                        return Err(error(
                            sources,
                            keyword,
                            "this function does not return a value",
                        ));
                    }
                    (Some(_), None) => {
                        return Err(error(sources, keyword, "'return' requires a value"));
                    }
                    (Some(expected), Some(expression)) => {
                        let value = lower_expression(expression, bindings, locals, context)?;
                        let actual = value.ty(locals);
                        if actual != expected {
                            return Err(expression.position().diagnostic(
                                sources,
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
                ResolvedCall::Assert(value) => Statement::Assert(value, call.name.position),
                ResolvedCall::Push { vector, value } => Statement::Push {
                    vector,
                    value,
                    position: call.name.position,
                },
                ResolvedCall::Function { call, .. } => Statement::Call(call),
            },
            ast::Statement::Write(expressions, mode) => Statement::Write(
                expressions
                    .iter()
                    .map(|expression| lower_expression(expression, bindings, locals, context))
                    .collect::<Result<_, _>>()?,
                *mode,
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
                first,
                range_end,
                body,
                else_block,
            } => {
                let value = lower_expression(first, bindings, locals, context)?;
                let (source, element) = if let Some(end) = range_end {
                    let limit = lower_expression(end, bindings, locals, context)?;
                    if value.ty(locals) != Type::Int {
                        return Err(first
                            .position()
                            .diagnostic(sources, "range start must be Int"));
                    }
                    if limit.ty(locals) != Type::Int {
                        return Err(end.position().diagnostic(sources, "range end must be Int"));
                    }
                    (
                        ForSource::Range {
                            start: value,
                            end: limit,
                        },
                        Type::Int,
                    )
                } else {
                    let element = match value.ty(locals) {
                        Type::IntVector => Type::Int,
                        Type::Str => Type::Char,
                        _ => {
                            return Err(first
                                .position()
                                .diagnostic(sources, "for expects a range, Vec<Int> or Str"));
                        }
                    };
                    (ForSource::Sequence(value), element)
                };
                check_new_binding(name, bindings, sources)?;
                let destination = LocalId(locals.len());
                locals.push(element);
                bindings.insert(name.text.as_str(), destination);
                let loop_context = Lowering {
                    loop_depth: context.loop_depth + 1,
                    ..*context
                };
                let body = lower_block(body, bindings, locals, &loop_context)?;
                bindings.remove(name.text.as_str());
                Statement::For {
                    destination,
                    source,
                    body,
                    else_block: lower_block(else_block, bindings, locals, context)?,
                }
            }
            ast::Statement::Break(position) => {
                if context.loop_depth == 0 {
                    return Err(
                        position.diagnostic(sources, "'break' is only allowed inside a loop")
                    );
                }
                Statement::Break
            }
            ast::Statement::Continue(position) => {
                if context.loop_depth == 0 {
                    return Err(
                        position.diagnostic(sources, "'continue' is only allowed inside a loop")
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
    sources: &SourceFiles,
) -> Result<(), String> {
    if bindings.contains_key(name.text.as_str()) {
        return Err(error(
            sources,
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
                    rest: Vec::new(),
                    left: Box::new(Value::Length(Box::new(value))),
                    right: Box::new(Value::Int(0)),
                };
            }
        },
    };
    Value::Compare {
        op: ComparisonOp::NotEqual,
        rest: Vec::new(),
        left: Box::new(value),
        right: Box::new(zero),
    }
}

enum ResolvedCall {
    BuiltinValue(Value),
    Assert(Value),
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
    let sources = context.sources;
    if name.text == "len" && !context.signatures.contains_key("len") {
        let [argument] = arguments.as_slice() else {
            return Err(error(sources, name, "'len' expects one argument"));
        };
        let value = lower_expression(argument, bindings, locals, context)?;
        if !matches!(value.ty(locals), Type::IntVector | Type::Str) {
            return Err(argument
                .position()
                .diagnostic(sources, "'len' expects Vec<Int> or Str"));
        }
        return Ok(ResolvedCall::BuiltinValue(Value::Length(Box::new(value))));
    }
    if !context.signatures.contains_key(name.text.as_str()) {
        match (name.text.as_str(), arguments.as_slice()) {
            ("assert", [argument]) => {
                let value = lower_expression(argument, bindings, locals, context)?;
                let condition = require_type(
                    value,
                    Type::Bool,
                    locals,
                    argument.position(),
                    sources,
                    "'assert' expects Bool",
                )?;
                return Ok(ResolvedCall::Assert(condition));
            }
            ("assert", _) => return Err(error(sources, name, "'assert' expects one argument")),
            ("read_line", []) => {
                return Ok(ResolvedCall::BuiltinValue(Value::ReadLine(name.position)));
            }
            ("read_line", _) => {
                return Err(error(sources, name, "'read_line' expects no arguments"));
            }
            ("Int" | "Char" | "Bool" | "Str", [argument]) => {
                let value = lower_expression(argument, bindings, locals, context)?;
                let source = value.ty(locals);
                let result = match name.text.as_str() {
                    "Bool" => return Ok(ResolvedCall::BuiltinValue(truth(value, locals))),
                    "Int" if source != Type::IntVector => Type::Int,
                    "Str" if source != Type::IntVector => Type::Str,
                    "Char" if matches!(source, Type::Int | Type::Char | Type::Bool) => Type::Char,
                    _ => {
                        return Err(error(
                            sources,
                            name,
                            format!("cannot convert {source:?} to {}", name.text),
                        ));
                    }
                };
                let converted = if source == result {
                    value
                } else if source == Type::Bool && result == Type::Str {
                    let string = |text: &[u8]| {
                        Box::new(Value::Str {
                            bytes: text.to_vec(),
                            position: name.position,
                        })
                    };
                    Value::If {
                        condition: Box::new(value),
                        then_value: string(b"Yes"),
                        else_value: string(b"No"),
                        result,
                    }
                } else {
                    Value::Convert {
                        value: Box::new(value),
                        result,
                        position: name.position,
                    }
                };
                return Ok(ResolvedCall::BuiltinValue(converted));
            }
            ("Int" | "Char" | "Bool" | "Str", _) => {
                return Err(error(
                    sources,
                    name,
                    format!("'{}' expects one argument", name.text),
                ));
            }
            ("push" | "push_back", [target, value]) => {
                let vector = sequence_target(target, bindings, locals, context, true)?;
                let ty = if locals[vector.0] == Type::Str {
                    Type::Char
                } else {
                    Type::Int
                };
                let lowered = lower_expression(value, bindings, locals, context)?;
                let value = require_type(
                    lowered,
                    ty,
                    locals,
                    value.position(),
                    sources,
                    &format!("expected {ty:?}"),
                )?;
                return Ok(ResolvedCall::Push { vector, value });
            }
            ("pop", [target]) => {
                let vector = sequence_target(target, bindings, locals, context, false)?;
                return Ok(ResolvedCall::BuiltinValue(Value::Pop {
                    vector,
                    position: name.position,
                }));
            }
            ("push" | "push_back", _) => {
                return Err(error(
                    sources,
                    name,
                    format!("'{}' expects two arguments", name.text),
                ));
            }
            ("pop", _) => return Err(error(sources, name, "'pop' expects one argument")),
            _ => {}
        }
    }
    let signature = context
        .signatures
        .get(name.text.as_str())
        .ok_or_else(|| error(sources, name, format!("undefined function '{}'", name.text)))?;
    if arguments.len() != signature.parameters.len() {
        return Err(error(
            sources,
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
                    sources,
                    format!(
                        "argument {} of '{}' must be a variable for a 'ref' parameter",
                        index + 1,
                        name.text
                    ),
                ));
            };
            let local = resolve(variable, bindings, sources)?;
            if !references.insert(local) {
                return Err(error(
                    sources,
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
                sources,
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

fn sequence_target(
    target: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
    allow_string: bool,
) -> Result<LocalId, String> {
    let message = if allow_string {
        "expected a Vec<Int> or Str variable"
    } else {
        "expected a Vec<Int> variable"
    };
    let ast::Expression::Name(name) = target else {
        return Err(target.position().diagnostic(context.sources, message));
    };
    let local = resolve(name, bindings, context.sources)?;
    if locals[local.0] == Type::IntVector || (allow_string && locals[local.0] == Type::Str) {
        Ok(local)
    } else {
        Err(error(context.sources, name, message))
    }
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
    let sources = context.sources;
    match expression {
        ast::Expression::Int(token) => token
            .text
            .parse::<i64>()
            .map(Value::Int)
            .map_err(|_| error(sources, token, "integer literal out of range for Int")),
        ast::Expression::Char(token) => decode_char(&token.text)
            .map(Value::Char)
            .map_err(|message| error(sources, token, message)),
        ast::Expression::Str(token) => {
            let bytes =
                decode_str(&token.text).map_err(|message| error(sources, token, message))?;
            Ok(Value::Str {
                bytes,
                position: token.position,
            })
        }
        ast::Expression::Bool { value, .. } => Ok(Value::Bool(*value)),
        ast::Expression::Name(name) => resolve(name, bindings, sources).map(Value::Local),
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
                        .diagnostic(sources, "indexing requires Vec<Int> or Str"));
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
                    sources,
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
                ResolvedCall::Assert(_) | ResolvedCall::Push { .. } => Err(error(
                    sources,
                    &expression.name,
                    format!("'{}' does not return a value", expression.name.text),
                )),
                ResolvedCall::Function {
                    call,
                    result: Some(result),
                } => Ok(Value::Call { call, result }),
                ResolvedCall::Function { result: None, .. } => Err(error(
                    sources,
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
                    sources,
                    operator,
                    format!("unary '{}' requires an Int operand", operator.text),
                ));
            }
            if matches!(expression, ast::Expression::Positive { .. }) {
                return Ok(value);
            }
            Ok(Value::Binary {
                result: Type::Int,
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
                    .map_err(|_| error(sources, operator, "integer literal out of range for Int"));
            }
            let value = lower_expression(operand, bindings, locals, context)?;
            if value.ty(locals) != Type::Int {
                return Err(error(
                    sources,
                    operator,
                    "unary '-' requires an Int operand",
                ));
            }
            Ok(Value::Binary {
                result: Type::Int,
                op: IntegerOp::Subtract,
                position: operator.position,
                left: Box::new(Value::Int(0)),
                right: Box::new(value),
            })
        }
        ast::Expression::Compare { left, first, rest } => {
            let left = lower_expression(left, bindings, locals, context)?;
            let ty = left.ty(locals);
            let lower_right = |part: &ast::Comparison| {
                let value = lower_expression(&part.right, bindings, locals, context)?;
                if value.ty(locals) != ty {
                    return Err(error(
                        sources,
                        &part.operator,
                        format!(
                            "'{}' requires operands of the same type",
                            part.operator.text
                        ),
                    ));
                }
                Ok((part.op, value))
            };
            let (op, right) = lower_right(first)?;
            Ok(Value::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
                rest: rest.iter().map(lower_right).collect::<Result<_, _>>()?,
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
            let op = lower_integer_op(*op);
            let Some(result) = op.result(left.ty(locals), right.ty(locals)) else {
                return Err(error(
                    sources,
                    operator,
                    match op {
                        IntegerOp::Add | IntegerOp::Subtract => format!(
                            "unsupported operand types for '{}': {:?} and {:?}",
                            operator.text,
                            left.ty(locals),
                            right.ty(locals)
                        ),
                        _ => format!("'{}' requires Int operands", operator.text),
                    },
                ));
            };
            Ok(Value::Binary {
                result,
                op,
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
        context.sources,
        "expected Int",
    )
}

fn require_type(
    value: Value,
    expected: Type,
    locals: &[Type],
    position: crate::source::Position,
    sources: &SourceFiles,
    message: &str,
) -> Result<Value, String> {
    if value.ty(locals) != expected {
        return Err(position.diagnostic(sources, message));
    }
    Ok(value)
}

fn resolve(
    name: &ast::Lexeme,
    bindings: &HashMap<&str, LocalId>,
    sources: &SourceFiles,
) -> Result<LocalId, String> {
    bindings
        .get(name.text.as_str())
        .copied()
        .ok_or_else(|| error(sources, name, format!("undefined variable '{}'", name.text)))
}

fn error(sources: &SourceFiles, token: &ast::Lexeme, message: impl Display) -> String {
    token.position.diagnostic(sources, message)
}
