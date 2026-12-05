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
            ast::Statement::Let { name, ty, value } => {
                check_new_binding(name, bindings, sources)?;
                let mut value = lower_expression(value, bindings, locals, context)?;
                if let Some(annotation) = ty {
                    let expected = resolve_type(annotation, sources)?;
                    value.infer_vector_type(expected);
                    if value.ty(locals) != expected {
                        return Err(error(
                            sources,
                            name,
                            format!("expected {expected:?}, got {:?}", value.ty(locals)),
                        ));
                    }
                }
                let destination = declare(name, value.ty(locals), bindings, locals, &mut declared);
                Statement::Assign { destination, value }
            }
            ast::Statement::Assign {
                name,
                compound,
                value,
            } => {
                let destination = resolve(name, bindings, sources)?;
                let mut value = lower_expression(value, bindings, locals, context)?;
                let expected = locals[destination.0];
                value.infer_vector_type(expected);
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
                indices,
                compound,
                value,
            } => {
                let vector = resolve(name, bindings, sources)?;
                let mut element = locals[vector.0];
                let mut path = Vec::new();
                for (position, index) in indices {
                    element = element.sequence_element().ok_or_else(|| {
                        error(sources, name, "indexed assignment requires a vector or Str")
                    })?;
                    path.push((*position, lower_int(index, bindings, locals, context)?));
                }
                let position_of_value = value.position();
                let mut value = lower_expression(value, bindings, locals, context)?;
                value.infer_vector_type(element);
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
                    indices: path,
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
                    let depth = ty.vector_depth();
                    if input.lengths.len() != depth {
                        if input.lengths.is_empty() {
                            return Err(error(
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
                        return Err(error(
                            sources,
                            &input.name,
                            format!("array input requires {depth} lengths"),
                        ));
                    }
                    let lengths = input
                        .lengths
                        .iter()
                        .map(|n| lower_int(n, bindings, locals, context))
                        .collect::<Result<Vec<_>, _>>()?;
                    let destination = existing.unwrap_or_else(|| {
                        declare(&input.name, ty, bindings, locals, &mut declared)
                    });
                    statements.push(if lengths.is_empty() {
                        Statement::ReadScalar {
                            destination,
                            position,
                        }
                    } else {
                        Statement::ReadVector {
                            destination,
                            lengths,
                            position,
                        }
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
                        let mut value = lower_expression(expression, bindings, locals, context)?;
                        value.infer_vector_type(expected);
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
                    let element = value.ty(locals).sequence_element().ok_or_else(|| {
                        first
                            .position()
                            .diagnostic(sources, "for expects a range, vector or Str")
                    })?;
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
            Type::Vector { .. } | Type::Str => {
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
    if matches!(name.text.as_str(), "len" | "is_empty")
        && !context.signatures.contains_key(name.text.as_str())
    {
        let [argument] = arguments.as_slice() else {
            return Err(error(
                sources,
                name,
                format!("'{}' expects one argument", name.text),
            ));
        };
        let value = lower_expression(argument, bindings, locals, context)?;
        if value.ty(locals).sequence_element().is_none() {
            return Err(argument
                .position()
                .diagnostic(sources, format!("'{}' expects a vector or Str", name.text)));
        }
        let length = Value::Length(Box::new(value));
        let result = if name.text == "is_empty" {
            Value::Compare {
                op: ComparisonOp::Equal,
                left: Box::new(length),
                right: Box::new(Value::Int(0)),
                rest: Vec::new(),
            }
        } else {
            length
        };
        return Ok(ResolvedCall::BuiltinValue(result));
    }
    if !context.signatures.contains_key(name.text.as_str()) {
        match (name.text.as_str(), arguments.as_slice()) {
            ("contains", [sequence, needle]) => {
                let mut collection = lower_expression(sequence, bindings, locals, context)?;
                let mut sought = lower_expression(needle, bindings, locals, context)?;
                collection.infer_vector_type(Type::vector_of(sought.ty(locals)));
                let ty = collection.ty(locals);
                let element = ty.sequence_element().ok_or_else(|| {
                    sequence
                        .position()
                        .diagnostic(sources, "'contains' expects a vector or Str")
                })?;
                sought.infer_vector_type(element);
                let needle_type = sought.ty(locals);
                if ty == Type::Str {
                    if !matches!(needle_type, Type::Char | Type::Str) {
                        return Err(needle
                            .position()
                            .diagnostic(sources, "string search expects Char or Str"));
                    }
                } else if needle_type != element {
                    return Err(needle.position().diagnostic(
                        sources,
                        format!("expected {element:?}, got {needle_type:?}"),
                    ));
                }
                return Ok(ResolvedCall::BuiltinValue(Value::Contains {
                    sequence: Box::new(collection),
                    needle: Box::new(sought),
                }));
            }
            ("contains", _) => {
                return Err(error(sources, name, "'contains' expects two arguments"));
            }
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
            ("Int", []) => return Ok(ResolvedCall::BuiltinValue(Value::Int(0))),
            ("Bool", []) => return Ok(ResolvedCall::BuiltinValue(Value::Bool(false))),
            ("Char", []) => return Ok(ResolvedCall::BuiltinValue(Value::Char(0))),
            ("Str", []) => {
                return Ok(ResolvedCall::BuiltinValue(Value::Str {
                    bytes: Vec::new(),
                    position: name.position,
                }));
            }
            ("Int" | "Char" | "Bool" | "Str", [argument]) => {
                let mut value = lower_expression(argument, bindings, locals, context)?;
                if name.text == "Str" {
                    value.infer_vector_type(Type::vector_of(Type::Char));
                }
                let source = value.ty(locals);
                let result = match name.text.as_str() {
                    "Bool" => return Ok(ResolvedCall::BuiltinValue(truth(value, locals))),
                    "Int" if !source.is_vector() => Type::Int,
                    "Str" if !source.is_vector() || source == Type::vector_of(Type::Char) => {
                        Type::Str
                    }
                    "Char" if !source.is_vector() => Type::Char,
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
                    format!("'{}' expects zero or one argument", name.text),
                ));
            }
            ("push" | "push_back", [target, value]) => {
                let vector = sequence_target(target, bindings, locals, context, true)?;
                let ty = locals[vector.0]
                    .sequence_element()
                    .expect("validated sequence target");
                let mut lowered = lower_expression(value, bindings, locals, context)?;
                lowered.infer_vector_type(ty);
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
            ("pop" | "pop_back", [target]) => {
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
            ("pop" | "pop_back", _) => {
                return Err(error(
                    sources,
                    name,
                    format!("'{}' expects one argument", name.text),
                ));
            }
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
            let mut value = lower_expression(argument, bindings, locals, context)?;
            value.infer_vector_type(expected);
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
        "expected a vector or Str variable"
    } else {
        "expected a vector variable"
    };
    let ast::Expression::Name(name) = target else {
        return Err(target.position().diagnostic(context.sources, message));
    };
    let local = resolve(name, bindings, context.sources)?;
    if locals[local.0].is_vector() || (allow_string && locals[local.0] == Type::Str) {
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
            let mut values = Vec::with_capacity(elements.len());
            for element in elements {
                values.push(lower_expression(element, bindings, locals, context)?);
            }
            let element_type = values
                .iter()
                .find(|v| !v.needs_vector_type())
                .or_else(|| values.iter().max_by_key(|v| v.ty(locals).vector_depth()))
                .map_or(Type::Int, |v| v.ty(locals));
            for (value, element) in values.iter_mut().zip(elements) {
                value.infer_vector_type(element_type);
                if value.ty(locals) != element_type {
                    return Err(element
                        .position()
                        .diagnostic(sources, format!("expected {element_type:?}")));
                }
            }
            let ty = Type::vector_of(element_type);
            Ok(Value::Vector {
                position: *position,
                elements: values,
                ty,
            })
        }
        ast::Expression::RepeatVector {
            position,
            value,
            length,
        } => {
            let value = lower_expression(value, bindings, locals, context)?;
            let ty = Type::vector_of(value.ty(locals));
            Ok(Value::RepeatVector {
                ty,
                position: *position,
                value: Box::new(value),
                length: Box::new(lower_int(length, bindings, locals, context)?),
            })
        }
        ast::Expression::Index {
            position,
            vector,
            index,
        } => {
            let operand = lower_expression(vector, bindings, locals, context)?;
            let element = operand.ty(locals).sequence_element().ok_or_else(|| {
                vector
                    .position()
                    .diagnostic(sources, "indexing requires a vector or Str")
            })?;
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
            } else {
                consequent.infer_vector_type(alternative.ty(locals));
                alternative.infer_vector_type(consequent.ty(locals));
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
            let mut left = lower_expression(left, bindings, locals, context)?;
            let mut comparisons = std::iter::once(first.as_ref())
                .chain(rest)
                .map(|part| {
                    Ok((
                        part,
                        lower_expression(&part.right, bindings, locals, context)?,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let operands = std::iter::once(&left).chain(comparisons.iter().map(|(_, value)| value));
            let ty = operands
                .clone()
                .find(|v| !v.needs_vector_type())
                .or_else(|| operands.max_by_key(|v| v.ty(locals).vector_depth()))
                .unwrap()
                .ty(locals);
            left.infer_vector_type(ty);
            for (part, value) in &mut comparisons {
                value.infer_vector_type(ty);
                if value.ty(locals) != left.ty(locals) {
                    return Err(error(
                        sources,
                        &part.operator,
                        format!(
                            "'{}' requires operands of the same type",
                            part.operator.text
                        ),
                    ));
                }
            }
            let mut pairs = comparisons
                .into_iter()
                .map(|(part, value)| (part.op, value));
            let (op, right) = pairs.next().expect("comparison has a first operator");
            Ok(Value::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
                rest: pairs.collect(),
            })
        }
        ast::Expression::Binary {
            op,
            operator,
            left,
            right,
        } => {
            let mut left = lower_expression(left, bindings, locals, context)?;
            let mut right = lower_expression(right, bindings, locals, context)?;
            let op = lower_integer_op(*op);
            if matches!(op, IntegerOp::Add) {
                left.infer_vector_type(right.ty(locals));
                right.infer_vector_type(left.ty(locals));
            }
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
