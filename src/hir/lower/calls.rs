use super::functions::Signature;
use super::{Lowering, error, lower_expression, require_type, resolve, truth};
use crate::{
    hir::{Argument, Call, ComparisonOp, LocalId, Type, Value},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

pub(super) enum ResolvedCall {
    BuiltinValue(Value),
    Assert(Value),
    Push { vector: LocalId, value: Value },
    Function { call: Call, result: Option<Type> },
}

pub(super) fn lower_call(
    expression: &ast::Call,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<ResolvedCall, String> {
    let ast::Call { name, arguments } = expression;
    let sources = context.sources;
    let values = arguments
        .iter()
        .map(|arg| lower_expression(arg, bindings, locals, context))
        .collect::<Result<Vec<_>, _>>()?;
    let mut matching = context.signatures.named(&name.text).filter(|candidate| {
        candidate.parameters.len() == values.len()
            && candidate
                .parameters
                .iter()
                .zip(&values)
                .all(|(&(expected, _), value)| {
                    value.ty(locals) == expected || value.accepts_vector_hint(expected)
                })
    });
    if let Some(signature) = matching.next() {
        if matching.next().is_some() {
            return Err(error(
                sources,
                name,
                format!("ambiguous call to '{}'", name.text),
            ));
        }
        return bind_call(expression, signature, values, locals, sources);
    }

    // A user declaration may extend a built-in with different argument types.
    // Consume each lowered expression only after selecting its implementation.
    let mut lowered = values.into_iter();
    if matches!(name.text.as_str(), "len" | "is_empty") {
        let [argument] = arguments.as_slice() else {
            return Err(error(
                sources,
                name,
                format!("'{}' expects one argument", name.text),
            ));
        };
        let value = lowered.next().expect("arity checked");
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
    match (name.text.as_str(), arguments.as_slice()) {
        ("contains", [sequence, needle]) => {
            let mut collection = lowered.next().expect("arity checked");
            let mut sought = lowered.next().expect("arity checked");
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
            let value = lowered.next().expect("arity checked");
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
        ("Int" | "Char" | "Bool" | "Str", [_]) => {
            let mut value = lowered.next().expect("arity checked");
            if name.text == "Str" {
                value.infer_vector_type(Type::vector_of(Type::Char));
            }
            let source = value.ty(locals);
            let result = match name.text.as_str() {
                "Bool" => return Ok(ResolvedCall::BuiltinValue(truth(value, locals))),
                "Int" if !source.is_vector() => Type::Int,
                "Str" if !source.is_vector() || source == Type::vector_of(Type::Char) => Type::Str,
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
            let mut lowered = lowered.nth(1).expect("arity checked");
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
    let mut declarations = context.signatures.named(&name.text);
    let first = declarations
        .next()
        .ok_or_else(|| error(sources, name, format!("undefined function '{}'", name.text)))?;
    if declarations.next().is_none() {
        // Preserve precise arity and argument diagnostics for a single declaration.
        return bind_call(expression, first, lowered.collect(), locals, sources);
    }
    let types = lowered
        .map(|value| format!("{:?}", value.ty(locals)))
        .collect::<Vec<_>>()
        .join(", ");
    Err(error(
        sources,
        name,
        format!("no matching overload of '{}' for ({types})", name.text),
    ))
}

fn bind_call(
    expression: &ast::Call,
    signature: &Signature,
    lowered: Vec<Value>,
    locals: &[Type],
    sources: &SourceFiles,
) -> Result<ResolvedCall, String> {
    let ast::Call { name, arguments } = expression;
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
    for (index, ((argument, mut value), &(expected, by_ref))) in arguments
        .iter()
        .zip(lowered)
        .zip(&signature.parameters)
        .enumerate()
    {
        value.infer_vector_type(expected);
        let actual = value.ty(locals);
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
        if by_ref {
            let (ast::Expression::Name(variable), Value::Local(local)) = (argument, value) else {
                return Err(argument.position().diagnostic(
                    sources,
                    format!(
                        "argument {} of '{}' must be a variable for a 'ref' parameter",
                        index + 1,
                        name.text
                    ),
                ));
            };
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
            values.push(Argument::Ref(local));
        } else {
            values.push(Argument::Value(value));
        }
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
