mod calls;
mod coalescing;
mod comparison;
mod type_declarations;
use calls::{ResolvedCall, lower_call};
mod functions;
mod generics;
mod indexed_update;
mod iteration;
mod lambdas;
mod matches;
mod patterns;
mod readers;
mod records;
pub(super) use records::RecordFields;
mod value_arrays;
use patterns::{lower_pattern, lower_test};

use self::functions::{Signatures, collect_signatures, lower_functions};
use self::generics::{TypeBindings, resolve_type};
use super::{ComparisonOp, IntegerOp, LocalId, Program, Statement, Type, Value};
use crate::{
    source::SourceFiles,
    syntax::{
        ast,
        literal::{decode_char, decode_str},
    },
};
use std::{collections::HashMap, fmt::Display};

pub(crate) fn lower(ast: &ast::Program, sources: &SourceFiles) -> Result<Program, String> {
    let records = records::Records::default();
    let library =
        type_declarations::scope(&HashMap::new(), ast.library_types.iter(), &records, sources)?;
    let types =
        type_declarations::scope(&library, ast.type_declarations.iter(), &records, sources)?;
    let signatures = collect_signatures(&ast.functions, &types, &library, sources)?;
    let context = Lowering {
        captures: None,
        sources,
        records: &records,
        signatures: &signatures,
        types: &types,
        ordering: library["Ordering"].ty().expect("standard Ordering type"),
        standard_library: false,
        result: ReturnContext::TopLevel,
        loop_labels: &[],
    };
    let mut locals = Vec::new();
    let statements = lower_block(&ast.statements, &mut HashMap::new(), &mut locals, &context)?;
    let functions = lower_functions(&signatures, &types, &library, &records, sources)?;
    Ok(Program {
        records: records.into_inner(),
        interactive: ast.interactive,
        locals,
        statements,
        functions,
    })
}

#[derive(Clone)]
struct Lowering<'context, 'ast> {
    captures: Option<&'context lambdas::Captures>,
    records: &'context records::Records,
    sources: &'context SourceFiles,
    signatures: &'context Signatures<'ast>,
    types: &'context TypeBindings<'ast>,
    ordering: &'context Type,
    standard_library: bool,
    result: ReturnContext,
    loop_labels: &'context [Option<&'context str>],
}

#[derive(Clone)]
enum ReturnContext {
    TopLevel,
    Function(Option<Type>),
    Lambda(std::rc::Rc<std::cell::RefCell<Option<Type>>>),
}

fn lower_loop_body<'ast>(
    label: Option<&ast::Lexeme>,
    body: &'ast [ast::Statement],
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Vec<Statement>, String> {
    let labels = loop_labels(label, context)?;
    lower_block(
        body,
        bindings,
        locals,
        &Lowering {
            loop_labels: &labels,
            ..context.clone()
        },
    )
}

fn loop_labels<'a>(
    label: Option<&'a ast::Lexeme>,
    context: &'a Lowering<'_, '_>,
) -> Result<Vec<Option<&'a str>>, String> {
    let mut labels = context.loop_labels.to_vec();
    if let Some(label) = label
        && labels.contains(&Some(label.text.as_str()))
    {
        return Err(label
            .position
            .diagnostic(context.sources, "duplicate active loop label"));
    }
    labels.push(label.map(|name| name.text.as_str()));
    Ok(labels)
}

fn jump_depth(
    context: &Lowering<'_, '_>,
    position: crate::source::Position,
    label: Option<&ast::Lexeme>,
    keyword: &str,
) -> Result<usize, String> {
    if let Some(label) = label {
        return context
            .loop_labels
            .iter()
            .rev()
            .position(|name| *name == Some(label.text.as_str()))
            .ok_or_else(|| {
                label.position.diagnostic(
                    context.sources,
                    format!("unknown loop label '{}'", label.text),
                )
            });
    }
    if context.loop_labels.is_empty() {
        return Err(position.diagnostic(
            context.sources,
            format!("'{keyword}' is only allowed inside a loop"),
        ));
    }
    Ok(0)
}

fn lower_block<'ast>(
    block: &'ast [ast::Statement],
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Vec<Statement>, String> {
    lower_block_items(block, None, bindings, locals, context).map(|(items, _)| items)
}

fn lower_block_items<'ast>(
    block: &'ast [ast::Statement],
    tail: Option<(&'ast ast::Expression, Option<Type>)>,
    bindings: &mut HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<(Vec<Statement>, Option<Value>), String> {
    let sources = context.sources;
    let mut declarations = block
        .iter()
        .filter_map(|stmt| match stmt {
            ast::Statement::TypeDeclaration(alias) => Some(alias),
            _ => None,
        })
        .peekable();
    let local_types;
    let nested;
    let context = if declarations.peek().is_some() {
        local_types =
            type_declarations::scope(context.types, declarations, context.records, sources)?;
        nested = Lowering {
            types: &local_types,
            ..context.clone()
        };
        &nested
    } else {
        context
    };
    let mut declared = HashMap::new();
    let mut statements = Vec::with_capacity(block.len());
    for statement in block {
        let lowered = match statement {
            ast::Statement::TypeDeclaration(_) => continue,
            ast::Statement::Discard(expr) => {
                Statement::Discard(lower_expression(expr, bindings, locals, context)?)
            }
            ast::Statement::InvalidAssignment(position) => {
                return Err(position.diagnostic(sources, "invalid assignment target"));
            }
            ast::Statement::Match(m) => Statement::Match(matches::lower_match(
                m,
                bindings,
                locals,
                context,
                |body, scope, locals| lower_block(body, scope, locals, context),
            )?),
            ast::Statement::Block(body) => {
                statements.extend(lower_block(body, bindings, locals, context)?);
                continue;
            }
            ast::Statement::Let {
                pattern,
                ty,
                value,
                failure,
            } => {
                let expected = ty
                    .as_ref()
                    .map(|ty| resolve_type(ty, context.types, sources))
                    .transpose()?;
                if failure.is_none()
                    && let ast::Pattern::Named(name, None) = pattern
                {
                    check_new_binding(name, bindings, sources)?;
                }
                let mut value = lower_expected(value, bindings, locals, context, expected.clone())?;
                if let Some(expected) = expected {
                    value.infer_vector_type(expected.clone());
                    if value.ty(locals) != expected {
                        return Err(pattern.position().diagnostic(
                            sources,
                            format!("expected {expected:?}, got {:?}", value.ty(locals)),
                        ));
                    }
                }
                if failure.is_some() || matches!(pattern, ast::Pattern::Tuple(_)) {
                    let (test, names) =
                        patterns::match_subject(pattern, value, bindings, locals, context)?;
                    let failure = if let Some((position, failure)) = failure {
                        let block = lower_block(failure, bindings, locals, context)?;
                        if super::flow(&block).next {
                            return Err(
                                position.diagnostic(sources, "let ... else block must exit")
                            );
                        }
                        block
                    } else {
                        let Value::Matches {
                            pattern: typed,
                            subject,
                        } = &test
                        else {
                            unreachable!()
                        };
                        if !matches::irrefutable(typed, &subject.ty(locals)) {
                            return Err(pattern.position().diagnostic(
                                sources,
                                "refutable declaration pattern requires else",
                            ));
                        }
                        for b in &names {
                            check_new_binding(b.name, bindings, sources)?;
                        }
                        Vec::new()
                    };
                    for binding in names {
                        let name = binding.name.text.as_str();
                        if declared.contains_key(name) {
                            return Err(error(
                                sources,
                                binding.name,
                                format!("duplicate variable '{name}'"),
                            ));
                        }
                        declared.insert(name, bindings.insert(name, binding.local));
                    }
                    Statement::If {
                        condition: test,
                        then_block: Vec::new(),
                        else_block: failure,
                    }
                } else if let ast::Pattern::Named(name, None) = pattern {
                    let destination =
                        declare(name, value.ty(locals), bindings, locals, &mut declared);
                    Statement::Assign { destination, value }
                } else {
                    return Err(pattern
                        .position()
                        .diagnostic(sources, "refutable declaration pattern requires else"));
                }
            }
            ast::Statement::Assign {
                name,
                compound,
                value,
            } => {
                let destination = resolve(name, bindings, sources)?;
                let expected = locals[destination.0].clone();
                let rhs_expression = value;
                let mut value = lower_expected(
                    value,
                    bindings,
                    locals,
                    context,
                    if compound.is_none()
                        || (expected == Type::Int128
                            && !matches!(
                                compound,
                                Some((
                                    ast::IntegerOp::Power
                                        | ast::IntegerOp::ShiftLeft
                                        | ast::IntegerOp::ShiftRight,
                                    _
                                ))
                            ))
                    {
                        Some(expected.clone())
                    } else {
                        None
                    },
                )?;
                value.infer_vector_type(expected.clone());
                let actual = value.ty(locals);
                if let Some((op, position)) = compound {
                    let op = lower_integer_op(*op);
                    if op.result(expected.clone(), actual, context.ordering) == Some(expected) {
                        Statement::Update {
                            destination,
                            op,
                            position: *position,
                            value,
                        }
                    } else {
                        let rhs = calls::compound_hook(
                            (op, *position),
                            (&ast::Expression::Name(name.clone()), rhs_expression),
                            (destination, value),
                            locals,
                            context,
                        )?;
                        Statement::Assign {
                            destination,
                            value: rhs,
                        }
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
                let mut element = locals[vector.0].clone();
                if let [ast::Projection::Index(position, key)] = indices.as_slice()
                    && matches!(element, Type::Record { .. })
                {
                    let receiver = ast::Expression::Name(ast::Lexeme {
                        text: name.text.clone(),
                        position: name.position,
                    });
                    let site = ast::Lexeme {
                        text: "__setitem__".into(),
                        position: *position,
                    };
                    let arguments = [&receiver, key, value];
                    let call = if let Some((op, position)) = compound {
                        indexed_update::IndexedUpdate {
                            site,
                            args: arguments,
                            receiver: vector,
                            op: lower_integer_op(*op),
                            position: *position,
                        }
                        .lower(
                            bindings,
                            locals,
                            context,
                            &mut statements,
                        )?
                    } else {
                        calls::index_hook(
                            site,
                            arguments,
                            Value::Local(vector),
                            bindings,
                            locals,
                            context,
                            None,
                        )?
                        .0
                    };
                    statements.push(Statement::Call(call));
                    continue;
                }
                let mut path = Vec::new();
                for projection in indices {
                    let ast::Projection::Index(position, index) = projection else {
                        let ast::Projection::Field(field) = projection else {
                            unreachable!()
                        };
                        let (index, ty) = records::field(&element, field, context)?;
                        records::mutable_fields(&element, field.position, sources)?;
                        element = ty.clone();
                        path.push(super::Projection::Field { index, ty });
                        continue;
                    };
                    if let Type::Tuple(items) = &element {
                        let (index, ty) = tuple_index(items, index, sources)?;
                        element = ty.clone();
                        path.push(super::Projection::Field { index, ty });
                        continue;
                    }
                    if matches!(element, Type::ValueArray(_)) {
                        return Err(position.diagnostic(
                            sources,
                            "ValueArray indexing returns a readonly copy; use set",
                        ));
                    }
                    element = element.sequence_element().ok_or_else(|| {
                        error(sources, name, "indexed assignment requires a vector or Str")
                    })?;
                    path.push(super::Projection::Index(
                        *position,
                        lower_int(index, bindings, locals, context)?,
                    ));
                }
                let position_of_value = value.position();
                let rhs_expression = value;
                let mut value = lower_expected(
                    value,
                    bindings,
                    locals,
                    context,
                    if compound.is_none()
                        || (element == Type::Int128
                            && !matches!(
                                compound,
                                Some((
                                    ast::IntegerOp::Power
                                        | ast::IntegerOp::ShiftLeft
                                        | ast::IntegerOp::ShiftRight,
                                    _
                                ))
                            ))
                    {
                        Some(element.clone())
                    } else {
                        None
                    },
                )?;
                value.infer_vector_type(element.clone());
                let actual = value.ty(locals);
                let update = if let Some((op, position)) = compound {
                    let op = lower_integer_op(*op);
                    if op.result(element.clone(), actual, context.ordering) == Some(element.clone())
                    {
                        Some(super::IndexUpdate::Builtin(op, *position))
                    } else {
                        let previous = LocalId(locals.len());
                        locals.push(element);
                        value = calls::compound_hook(
                            (op, *position),
                            (&ast::Expression::Name(name.clone()), rhs_expression),
                            (previous, value),
                            locals,
                            context,
                        )?;
                        Some(super::IndexUpdate::Capture(previous))
                    }
                } else {
                    if actual != element {
                        return Err(
                            position_of_value.diagnostic(sources, format!("expected {element:?}"))
                        );
                    }
                    None
                };
                Statement::SetIndex {
                    vector,
                    indices: path,
                    compound: update,
                    value,
                }
            }
            ast::Statement::Read(inputs) => {
                for input in inputs {
                    let (ty, existing) = if let Some(annotation) = &input.ty {
                        check_new_binding(&input.name, bindings, sources)?;
                        (resolve_type(annotation, context.types, sources)?, None)
                    } else {
                        let local = resolve(&input.name, bindings, sources)?;
                        (locals[local.0].clone(), Some(local))
                    };
                    let position = input.name.position;
                    let read = readers::lower_input(input, &ty, bindings, locals, context)?;
                    let destination = existing.unwrap_or_else(|| {
                        declare(&input.name, ty, bindings, locals, &mut declared)
                    });
                    statements.push(match read {
                        readers::Input::Call(value) => Statement::Assign { destination, value },
                        readers::Input::Tokens { reader, lengths } if lengths.is_empty() => {
                            Statement::ReadScalar {
                                reader,
                                destination,
                                position,
                            }
                        }
                        readers::Input::Tokens { reader, lengths } => Statement::ReadVector {
                            reader,
                            destination,
                            lengths,
                            position,
                        },
                    });
                }
                continue;
            }
            ast::Statement::Return {
                keyword,
                value: expression,
            } => {
                if let ReturnContext::Lambda(inferred) = &context.result {
                    let hint = inferred.borrow().clone();
                    let mut value = match expression {
                        Some(expr) => {
                            lower_expected(expr, bindings, locals, context, hint.clone())?
                        }
                        None => Value::Unit,
                    };
                    if let Some(ty) = hint {
                        value.infer_vector_type(ty.clone());
                        value = require_type(
                            value,
                            ty,
                            locals,
                            keyword.position,
                            sources,
                            "lambda return values must have the same type",
                        )?;
                    } else if super::value_flow(&value).next {
                        inferred.replace(Some(value.ty(locals)));
                    }
                    statements.push(Statement::Return(Some(value)));
                    continue;
                }
                let ReturnContext::Function(result) = context.result.clone() else {
                    return Err(error(
                        sources,
                        keyword,
                        "'return' is only allowed inside a function",
                    ));
                };
                let value = match (result, expression) {
                    (None, None) => None,
                    (Some(Type::Unit), None) => Some(Value::Unit),
                    (None, Some(expr)) => {
                        let value =
                            lower_expected(expr, bindings, locals, context, Some(Type::Unit))?;
                        if value.ty(locals) == Type::Unit {
                            statements.push(Statement::Discard(value));
                            statements.push(Statement::Return(None));
                            continue;
                        }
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
                        let mut value = lower_expected(
                            expression,
                            bindings,
                            locals,
                            context,
                            Some(expected.clone()),
                        )?;
                        value.infer_vector_type(expected.clone());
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
            ast::Statement::Call(call) => {
                match lower_call(call, bindings, locals, context, None)? {
                    ResolvedCall::BuiltinValue(value) => Statement::Discard(value),
                    ResolvedCall::Statement(statement) => *statement,
                    ResolvedCall::Function { call, .. } => Statement::Call(call),
                }
            }
            ast::Statement::Write(expressions, mode) => Statement::Write(
                expressions
                    .iter()
                    .map(|expression| {
                        let value = lower_expression(expression, bindings, locals, context)?;
                        calls::output_value(expression, value, locals, context)
                    })
                    .collect::<Result<_, _>>()?,
                *mode,
            ),
            ast::Statement::While {
                label,
                test_after_body,
                condition,
                body,
                else_block,
            } => {
                let labels = loop_labels(label.as_ref(), context)?;
                let inner = Lowering {
                    loop_labels: &labels,
                    ..context.clone()
                };
                let mut matched = lower_test(condition, bindings, locals, &inner)?;
                let body = lower_block(
                    body,
                    matched.scope.as_mut().unwrap_or(bindings),
                    locals,
                    &inner,
                )?;
                Statement::While {
                    test_after_body: *test_after_body,
                    condition: matched.test,
                    body,
                    else_block: lower_block(else_block, bindings, locals, context)?,
                }
            }
            ast::Statement::For {
                label,
                binding,
                source,
                body,
                else_block,
            } => {
                let (iteration, element) =
                    iteration::lower(source, bindings, locals, context, &mut statements)?;
                let destination = LocalId(locals.len());
                locals.push(element);
                let body = match binding {
                    ast::ForBinding::Name(name) => {
                        if let Some(name) = name {
                            check_new_binding(name, bindings, sources)?;
                            bindings.insert(name.text.as_str(), destination);
                        }
                        let body =
                            lower_loop_body(label.as_ref(), body, bindings, locals, context)?;
                        if let Some(name) = name {
                            bindings.remove(name.text.as_str());
                        }
                        body
                    }
                    ast::ForBinding::Pattern(pattern) => {
                        let mut matched = lower_pattern(
                            pattern,
                            Value::Local(destination),
                            bindings,
                            locals,
                            context,
                        )?;
                        let then_block = lower_loop_body(
                            label.as_ref(),
                            body,
                            matched.scope.as_mut().unwrap_or(bindings),
                            locals,
                            context,
                        )?;
                        vec![Statement::If {
                            condition: matched.test,
                            then_block,
                            else_block: Vec::new(),
                        }]
                    }
                };
                iteration.finish(
                    destination,
                    body,
                    lower_block(else_block, bindings, locals, context)?,
                )
            }
            ast::Statement::Break(position, label) => {
                Statement::Break(jump_depth(context, *position, label.as_ref(), "break")?)
            }
            ast::Statement::Continue(position, label) => {
                Statement::Continue(jump_depth(context, *position, label.as_ref(), "continue")?)
            }
            ast::Statement::If {
                condition,
                then_block,
                else_block,
            } => {
                let mut matched = lower_test(condition, bindings, locals, context)?;
                let then_block = lower_block(
                    then_block,
                    matched.scope.as_mut().unwrap_or(bindings),
                    locals,
                    context,
                )?;
                Statement::If {
                    condition: matched.test,
                    then_block,
                    else_block: lower_block(else_block, bindings, locals, context)?,
                }
            }
        };
        statements.push(lowered);
    }
    let value = tail
        .map(|(expr, hint)| lower_expected(expr, bindings, locals, context, hint))
        .transpose()?;
    for (name, previous) in declared {
        if let Some(local) = previous {
            bindings.insert(name, local);
        } else {
            bindings.remove(name);
        }
    }
    Ok((statements, value))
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
    declared: &mut HashMap<&'ast str, Option<LocalId>>,
) -> LocalId {
    let destination = LocalId(locals.len());
    locals.push(ty);
    let name = name.text.as_str();
    declared.insert(name, bindings.insert(name, destination));
    destination
}

fn lower_condition(
    condition: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    truth(
        lower_expression(condition, bindings, locals, context)?,
        locals,
        condition,
        context,
    )
}

fn truth(
    value: Value,
    locals: &[Type],
    expression: &ast::Expression,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let position = expression.position();
    let sources = context.sources;
    let zero = match value {
        Value::Int(value) => return Ok(Value::Bool(value != 0)),
        Value::Char(value) => return Ok(Value::Bool(value != 0)),
        _ => match value.ty(locals) {
            Type::Function(_) => {
                return Err(position.diagnostic(sources, "no truth conversion for function"));
            }
            Type::Tuple(_) => {
                return Err(position.diagnostic(sources, "no truth conversion for tuple"));
            }
            ty @ (Type::Unit | Type::Record { .. } | Type::Enum(_)) => {
                let hook = ast::Lexeme {
                    text: "__bool__".into(),
                    position,
                };
                let types = [generics::ArgumentType::from_value(&value, locals)];
                let signature =
                    calls::resolve_overload(&hook, &types, &[], Some(Type::Bool), context)?
                        .ok_or_else(|| {
                            position.diagnostic(sources, format!("no truth conversion for {ty:?}"))
                        })?;
                if signature.result != Some(Type::Bool) {
                    return Err(position.diagnostic(sources, "'__bool__' must return Bool"));
                }
                let call = calls::bind_arguments(
                    &hook,
                    [expression].into_iter(),
                    &signature,
                    vec![value],
                    locals,
                    context,
                )?;
                return Ok(Value::Call {
                    call,
                    result: Type::Bool,
                });
            }
            Type::Bool => return Ok(value),
            Type::Int => Value::Int(0),
            Type::Int128 => Value::Int128(0),
            Type::Float => {
                return Err(position.diagnostic(sources, "no truth conversion for Float"));
            }
            Type::Char => Value::Char(0),
            Type::Vector(_) | Type::ValueArray(_) | Type::Option(_) | Type::Str => {
                return Ok(Value::Compare {
                    op: super::Relation::Native(ComparisonOp::NotEqual),
                    rest: Vec::new(),
                    left: Box::new(Value::Length(Box::new(value))),
                    right: Box::new(Value::Int(0)),
                });
            }
        },
    };
    Ok(Value::Compare {
        op: super::Relation::Native(ComparisonOp::NotEqual),
        rest: Vec::new(),
        left: Box::new(value),
        right: Box::new(zero),
    })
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

fn numeric_literal(
    token: &ast::Lexeme,
    minus: Option<&ast::Lexeme>,
    expected: Option<&Type>,
    sources: &SourceFiles,
) -> Result<Value, String> {
    let suffix = token.text.strip_suffix("i128");
    let digits = suffix.unwrap_or(&token.text);
    let sign = if minus.is_some() { "-" } else { "" };
    let text = format!("{sign}{digits}");
    if digits.contains(['.', 'e', 'E']) {
        let value = text.parse::<f64>().ok().filter(|n| n.is_finite());
        let nonzero = digits
            .split(['e', 'E'])
            .next()
            .unwrap()
            .bytes()
            .any(|b| matches!(b, b'1'..=b'9'));
        return value
            .filter(|n| *n != 0.0 || !nonzero)
            .map(Value::Float)
            .ok_or_else(|| {
                error(
                    sources,
                    minus.unwrap_or(token),
                    "Float literal out of range",
                )
            });
    }
    if suffix.is_some() || expected == Some(&Type::Int128) {
        text.parse().map(Value::Int128).map_err(|_| {
            error(
                sources,
                minus.unwrap_or(token),
                "Int128 literal out of range",
            )
        })
    } else {
        text.parse().map(Value::Int).map_err(|_| {
            error(
                sources,
                minus.unwrap_or(token),
                "integer literal out of range for Int",
            )
        })
    }
}

fn tuple_index(
    items: &[Type],
    expr: &ast::Expression,
    sources: &SourceFiles,
) -> Result<(usize, Type), String> {
    let ast::Expression::Number(token) = expr else {
        return Err(expr
            .position()
            .diagnostic(sources, "tuple index must be a nonnegative integer literal"));
    };
    token
        .text
        .parse::<usize>()
        .ok()
        .and_then(|i| items.get(i).map(|ty| (i, ty.clone())))
        .ok_or_else(|| error(sources, token, "tuple index out of range"))
}

fn lower_expression(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    lower_expected(expression, bindings, locals, context, None)
}

fn lower_expected(
    expression: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
) -> Result<Value, String> {
    let sources = context.sources;
    match expression {
        ast::Expression::Unit(_) => Ok(Value::Unit),
        ast::Expression::Block {
            statements, tail, ..
        } => {
            let (statements, value) = lower_block_items(
                statements,
                Some((tail, expected.clone())),
                &mut bindings.clone(),
                locals,
                context,
            )?;
            let tail = if super::flow(&statements).next {
                value.expect("a block expression has a tail")
            } else {
                Value::Unreachable(expected.unwrap_or(Type::Int))
            };
            Ok(Value::Block {
                statements,
                tail: Box::new(tail),
            })
        }
        ast::Expression::Match(m) => {
            matches::lower_match_value(m, bindings, locals, context, expected)
        }
        ast::Expression::Lambda {
            position,
            parameters,
            body,
        } => lambdas::lower(*position, parameters, body, bindings, locals, context),
        ast::Expression::Tuple { elements, .. } => {
            let expected_fields = match &expected {
                Some(Type::Tuple(items)) => Some(items),
                _ => None,
            };
            let mut fields = Vec::new();
            let mut types = Vec::new();
            for (i, expr) in elements.iter().enumerate() {
                let hint = expected_fields.and_then(|items| items.get(i)).cloned();
                let mut value = lower_expected(expr, bindings, locals, context, hint.clone())?;
                if let Some(hint) = hint {
                    value.infer_vector_type(hint);
                }
                types.push(value.ty(locals));
                fields.push((i, value));
            }
            Ok(Value::Record {
                ty: Type::Tuple(types.into()),
                fields,
            })
        }
        ast::Expression::Record {
            name,
            type_arguments,
            fields,
        } => records::construct(name, type_arguments, fields, bindings, locals, context),
        ast::Expression::Field { receiver, name } => {
            let receiver = lower_expression(receiver, bindings, locals, context)?;
            let (index, ty) = records::field(&receiver.ty(locals), name, context)?;
            Ok(Value::Field {
                receiver: Box::new(receiver),
                index,
                ty,
            })
        }
        ast::Expression::Variant { owner, variant } => {
            let Some(Type::Enum(kind)) = context
                .types
                .get(owner.text.as_str())
                .and_then(generics::TypeBinding::ty)
            else {
                return Err(error(
                    sources,
                    owner,
                    format!("expected enum type '{}'", owner.text),
                ));
            };
            let index = kind
                .variants
                .iter()
                .position(|v| v == &variant.text)
                .ok_or_else(|| {
                    error(
                        sources,
                        variant,
                        format!("unknown enum variant '{}::{}'", owner.text, variant.text),
                    )
                })?;
            Ok(Value::Variant {
                kind: kind.clone(),
                index,
            })
        }
        ast::Expression::Number(token) => numeric_literal(token, None, expected.as_ref(), sources),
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
        ast::Expression::Name(name) if name.text == "None" && !bindings.contains_key("None") => {
            let element = expected
                .and_then(|ty| ty.option_element())
                .ok_or_else(|| error(sources, name, "cannot infer the element type of None"))?;
            Ok(Value::Optional {
                element,
                value: None,
                position: name.position,
            })
        }
        ast::Expression::Coalesce {
            position,
            option,
            fallback,
        } => coalescing::lower(
            *position, option, fallback, bindings, locals, context, expected,
        ),
        ast::Expression::Name(name) => {
            if !bindings.contains_key(name.text.as_str())
                && let Some(generics::TypeBinding::Integer(n)) =
                    context.types.get(name.text.as_str())
            {
                return Ok(Value::Int(*n));
            }
            if !bindings.contains_key(name.text.as_str())
                && let Some(declaration) = context.signatures.named(name).next()
            {
                return Ok(Value::Function(declaration.index));
            }
            resolve(name, bindings, sources).map(|id| lambdas::local(id, context))
        }
        ast::Expression::Vector { position, elements } => {
            let mut values = Vec::with_capacity(elements.len());
            for element in elements {
                values.push(lower_expected(
                    element,
                    bindings,
                    locals,
                    context,
                    expected
                        .clone()
                        .filter(|t| t.is_vector())
                        .and_then(|ty| ty.sequence_element()),
                )?);
            }
            let element_type = values
                .iter()
                .find(|v| !v.needs_vector_type())
                .or_else(|| values.iter().max_by_key(|v| v.ty(locals).vector_depth()))
                .map_or(Type::Int, |v| v.ty(locals));
            for (value, element) in values.iter_mut().zip(elements) {
                value.infer_vector_type(element_type.clone());
                if value.ty(locals) != element_type {
                    return Err(element
                        .position()
                        .diagnostic(sources, format!("expected {element_type:?}")));
                }
            }
            let ty = Type::vector_of(element_type);
            Ok(Value::Vector {
                inferable: true,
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
            let value = lower_expected(
                value,
                bindings,
                locals,
                context,
                expected
                    .filter(|t| t.is_vector())
                    .and_then(|ty| ty.sequence_element()),
            )?;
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
            if let Type::Tuple(items) = operand.ty(locals) {
                let (index, ty) = tuple_index(&items, index, sources)?;
                return Ok(Value::Field {
                    receiver: Box::new(operand),
                    index,
                    ty,
                });
            }
            let Some(element) = operand.ty(locals).sequence_element() else {
                let (call, result) = calls::index_hook(
                    ast::Lexeme {
                        text: "__getitem__".into(),
                        position: *position,
                    },
                    [vector.as_ref(), index.as_ref()],
                    operand,
                    bindings,
                    locals,
                    context,
                    expected,
                )?;
                let result = result.ok_or_else(|| {
                    position.diagnostic(sources, "'__getitem__' does not return a value")
                })?;
                return Ok(Value::Call { call, result });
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
            let matched = lower_test(condition, bindings, locals, context)?;
            let expected = expected.filter(|_| matches!(origin, ast::IfOrigin::Written(_)));
            let mut consequent = lower_expected(
                then_value,
                matched.scope.as_ref().unwrap_or(bindings),
                locals,
                context,
                expected.clone(),
            )?;
            let mut alternative = lower_expected(else_value, bindings, locals, context, expected)?;
            if matches!(origin, ast::IfOrigin::Logical(_)) {
                consequent = truth(consequent, locals, then_value, context)?;
                alternative = truth(alternative, locals, else_value, context)?;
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
                condition: Box::new(matched.test),
                then_value: Box::new(consequent),
                else_value: Box::new(alternative),
                result,
            })
        }
        ast::Expression::Call(call) | ast::Expression::ThreeWay(call) => {
            let three_way = matches!(expression, ast::Expression::ThreeWay(_));
            let expected = if three_way {
                Some(context.ordering.clone())
            } else {
                expected
            };
            let lowered = lower_call(call, bindings, locals, context, expected)?;
            if three_way
                && !matches!(&lowered, ResolvedCall::Function {result: Some(ty), ..} if ty == context.ordering)
            {
                return Err(error(
                    sources,
                    &call.name,
                    "'<=>' expects Ordering from '__cmp__'",
                ));
            }
            match lowered {
                ResolvedCall::BuiltinValue(value) => Ok(value),
                ResolvedCall::Statement(statement) => Ok(Value::after(*statement)),
                ResolvedCall::Function {
                    call,
                    result: Some(result),
                } => Ok(Value::Call { call, result }),
                ResolvedCall::Function { call, result: None } => {
                    Ok(Value::after(Statement::Call(call)))
                }
            }
        }
        ast::Expression::LogicalNot { operator, operand } => {
            let value = lower_expression(operand, bindings, locals, context)?;
            if matches!(value.ty(locals), Type::Record { .. } | Type::Enum(_)) {
                let name = ast::Lexeme {
                    text: "__not__".into(),
                    position: operator.position,
                };
                let types = [generics::ArgumentType::from_value(&value, locals)];
                if let Some(signature) =
                    calls::resolve_overload(&name, &types, &[], expected, context)?
                {
                    return calls::bind_operator(
                        &name,
                        &signature,
                        [operand.as_ref()],
                        [value],
                        locals,
                        context,
                    );
                }
            }
            let condition = truth(value, locals, operand, context)?;
            Ok(Value::If {
                condition: Box::new(condition),
                then_value: Box::new(Value::Bool(false)),
                else_value: Box::new(Value::Bool(true)),
                result: Type::Bool,
            })
        }
        ast::Expression::Positive { operator, operand }
        | ast::Expression::BitNot { operator, operand } => {
            let value = lower_expected(operand, bindings, locals, context, expected.clone())?;
            let ty = value.ty(locals);
            if !matches!(ty, Type::Int | Type::Int128) {
                let hook = if matches!(expression, ast::Expression::Positive { .. }) {
                    "__pos__"
                } else {
                    "__bitnot__"
                };
                return calls::operator_hook(
                    (hook, operator.position),
                    [operand.as_ref()],
                    [value],
                    locals,
                    context,
                    expected,
                    format!("unary '{}' requires an Int operand", operator.text),
                );
            }
            if matches!(expression, ast::Expression::Positive { .. }) {
                return Ok(value);
            }
            Ok(Value::Binary {
                result: ty.clone(),
                op: IntegerOp::BitXor,
                position: operator.position,
                left: Box::new(value),
                right: Box::new(if ty == Type::Int128 {
                    Value::Int128(-1)
                } else {
                    Value::Int(-1)
                }),
            })
        }
        ast::Expression::Negate { operator, operand } => {
            if let ast::Expression::Number(token) = operand.as_ref() {
                // Parse the sign together with the digits so Int::MIN is representable.
                return numeric_literal(token, Some(operator), expected.as_ref(), sources);
            }
            let value = lower_expression(operand, bindings, locals, context)?;
            let ty = value.ty(locals);
            if !matches!(ty, Type::Int | Type::Int128) {
                return calls::operator_hook(
                    ("__neg__", operator.position),
                    [operand.as_ref()],
                    [value],
                    locals,
                    context,
                    expected,
                    "unary '-' requires an Int operand".into(),
                );
            }
            Ok(Value::Binary {
                result: ty.clone(),
                op: IntegerOp::Subtract,
                position: operator.position,
                left: Box::new(if ty == Type::Int128 {
                    Value::Int128(0)
                } else {
                    Value::Int(0)
                }),
                right: Box::new(value),
            })
        }
        ast::Expression::Compare { left, first, rest } => {
            comparison::lower(left, first, rest, bindings, locals, context)
        }
        ast::Expression::Binary {
            op,
            operator,
            left: left_expr,
            right: right_expr,
        } => {
            let mut left = lower_expression(left_expr, bindings, locals, context)?;
            let mut right = lower_expression(right_expr, bindings, locals, context)?;
            let op = lower_integer_op(*op);
            if matches!(op, IntegerOp::Add | IntegerOp::Minimum | IntegerOp::Maximum) {
                left.infer_vector_type(right.ty(locals));
                right.infer_vector_type(left.ty(locals));
            }
            let Some(result) = op.result(left.ty(locals), right.ty(locals), context.ordering)
            else {
                let message = match op {
                    IntegerOp::Minimum | IntegerOp::Maximum => format!(
                        "'{}' requires ordered operands of the same type",
                        operator.text
                    ),
                    IntegerOp::Add | IntegerOp::Subtract => format!(
                        "unsupported operand types for '{}': {:?} and {:?}",
                        operator.text,
                        left.ty(locals),
                        right.ty(locals)
                    ),
                    _ => format!("'{}' requires Int operands", operator.text),
                };
                return calls::operator_hook(
                    (op.hook(), operator.position),
                    [left_expr.as_ref(), right_expr.as_ref()],
                    [left, right],
                    locals,
                    context,
                    expected,
                    message,
                );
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
    locals: &mut Vec<Type>,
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
