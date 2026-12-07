use crate::hir::types::GenericArgument;
mod callable;
mod iterators;
use super::functions::Signature;
use super::generics::ArgumentType;
use super::{Lowering, error, lower_expected, require_type, truth};
use crate::types::BitCount;
use crate::{
    hir::{Argument, Call, ComparisonOp, LocalId, Type, Value},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

pub(super) enum ResolvedCall {
    BuiltinValue(Value),
    Statement(Box<super::Statement>),
    Function { call: Call, result: Option<Type> },
}

// Use types already apparent at the call site to contextualize nested generic
// calls without lowering arguments twice or changing their evaluation order.
pub(super) fn known_argument_type(
    argument: &ast::Expression,
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
) -> Option<Type> {
    use ast::Expression::*;
    match argument {
        Unit(_) => Some(Type::Unit),
        Number(token) => Some(if token.text.contains(['.', 'e', 'E']) {
            Type::Float
        } else if token.text.ends_with("i128") {
            Type::Int128
        } else {
            Type::Int
        }),
        Bool { .. } | Compare { .. } => Some(Type::Bool),
        Str(_) => Some(Type::Str),
        Char(_) => Some(Type::Char),
        Name(name) => bindings
            .get(name.text.as_str())
            .map(|id| locals[id.0].clone()),
        Vector { elements, .. } => elements
            .iter()
            .find_map(|e| known_argument_type(e, bindings, locals))
            .map(Type::vector_of),
        RepeatVector { value, .. } => {
            known_argument_type(value, bindings, locals).map(Type::vector_of)
        }
        _ => None,
    }
}

pub(super) fn argument_hints(
    (name, keywords): (&ast::Lexeme, &[ast::Lexeme]),
    arguments: &[ast::Expression],
    bindings: &HashMap<&str, LocalId>,
    locals: &[Type],
    explicit: &[GenericArgument],
    expected: Option<Type>,
    context: &Lowering<'_, '_>,
) -> (Vec<Option<Type>>, Vec<Option<Type>>) {
    let known: Vec<_> = arguments
        .iter()
        .map(|arg| known_argument_type(arg, bindings, locals))
        .collect();
    let infer = |known: &[Option<Type>]| {
        parameter_hints(
            (name, keywords),
            known,
            explicit,
            expected.clone(),
            context,
            |i, hint| accepts_hint(&arguments[i], hint, bindings),
        )
    };
    let mut hints = infer(&known);
    // An unsuffixed literal defaults to Int, but a unique Int128 parameter
    // provides a context before parsing even a literal outside the Int range.
    if arguments.iter().zip(&hints).any(|(arg, hint)| {
        hint.is_none()
            && matches!(arg, ast::Expression::Number(token) if token.text.bytes().all(|b| b.is_ascii_digit()))
    }) {
        let relaxed: Vec<_> = arguments
            .iter()
            .zip(&known)
            .map(|(arg, ty)| match arg {
                ast::Expression::Number(token) if token.text.bytes().all(|b| b.is_ascii_digit()) => None,
                _ => ty.clone(),
            })
            .collect();
        for (hint, contextual) in hints.iter_mut().zip(infer(&relaxed)) {
            if hint.is_none() {
                *hint = contextual;
            }
        }
    }
    (known, hints)
}

fn accepts_hint(
    expr: &ast::Expression,
    hint: &Option<Type>,
    bindings: &HashMap<&str, LocalId>,
) -> bool {
    // An unbound None is an Option constructor even before its element type is known.
    !matches!(expr, ast::Expression::Name(n) if n.text == "None" && !bindings.contains_key("None"))
        || matches!(hint, None | Some(Type::Option(_)))
}

fn parameter_hints(
    (name, keywords): (&ast::Lexeme, &[ast::Lexeme]),
    known: &[Option<Type>],
    explicit: &[GenericArgument],
    expected: Option<Type>,
    context: &Lowering<'_, '_>,
    accepts: impl Fn(usize, &Option<Type>) -> bool,
) -> Vec<Option<Type>> {
    let mut candidates = context
        .signatures
        .named(name)
        // Option supplies its own contextual payload hint after user candidates.
        .filter(|d| d.function.origin != ast::FunctionOrigin::Intrinsic)
        .filter_map(|d| d.argument_hints(known, keywords, explicit, expected.clone()))
        .filter(|hints| hints.iter().enumerate().all(|(i, h)| accepts(i, h)));
    let mut hints = candidates.next().unwrap_or_else(|| vec![None; known.len()]);
    for other in candidates {
        for (hint, ty) in hints.iter_mut().zip(other) {
            if *hint != ty {
                *hint = None;
            }
        }
    }
    hints
}

pub(super) fn operator_hook<const N: usize>(
    (hook, position): (&str, crate::source::Position),
    operands: [&ast::Expression; N],
    values: [Value; N],
    locals: &[Type],
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
    missing: String,
) -> Result<Value, String> {
    let name = ast::Lexeme {
        text: hook.into(),
        position,
    };
    let types = values
        .each_ref()
        .map(|v| ArgumentType::from_value(v, locals));
    let signature = resolve_overload(&name, &types, &[], expected, context)?
        .ok_or_else(|| position.diagnostic(context.sources, missing))?;
    bind_operator(&name, &signature, operands, values, locals, context)
}

pub(super) struct MutationHook {
    name: ast::Lexeme,
    signature: std::rc::Rc<Signature>,
}

impl MutationHook {
    pub(super) fn resolve(
        name: ast::Lexeme,
        target: &Type,
        source: &Value,
        locals: &[Type],
        context: &Lowering<'_, '_>,
    ) -> Result<Option<Self>, String> {
        if !matches!(name.text.as_str(), "__imin__" | "__imax__")
            && !matches!(target, Type::Record { .. } | Type::Enum(_))
            && !matches!(source.ty(locals), Type::Record { .. } | Type::Enum(_))
        {
            return Ok(None);
        }
        let args = [
            ArgumentType::known(target.clone()),
            ArgumentType::from_value(source, locals),
        ];
        let Some(signature) = resolve_overload(&name, &args, &[], None, context)? else {
            return Ok(None);
        };
        if !signature.parameters[0].1 || !matches!(signature.result, None | Some(Type::Unit)) {
            return Err(error(
                context.sources,
                &name,
                format!(
                    "'{}' requires a ref receiver and must return Unit",
                    name.text
                ),
            ));
        }
        Ok(Some(Self { name, signature }))
    }

    pub(super) fn apply(
        self,
        (lhs, rhs): (&ast::Expression, &ast::Expression),
        left: LocalId,
        right: Value,
        locals: &[Type],
        context: &Lowering<'_, '_>,
    ) -> Result<Value, String> {
        let call = bind_arguments(
            &self.name,
            [lhs, rhs].into_iter(),
            &self.signature,
            vec![Value::Local(left), right],
            locals,
            context,
        )?;
        Ok(Value::Block {
            statements: vec![super::Statement::Call(call)],
            tail: Box::new(Value::Local(left)),
        })
    }
}

pub(super) fn compound_hook(
    (op, position): (crate::hir::IntegerOp, crate::source::Position),
    (lhs, rhs): (&ast::Expression, &ast::Expression),
    (left, right): (LocalId, Value),
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let expected = locals[left.0].clone();
    let message = "invalid operand types for compound assignment";
    if !matches!(
        op,
        crate::hir::IntegerOp::Minimum | crate::hir::IntegerOp::Maximum
    ) && !matches!(expected, Type::Record { .. } | Type::Enum(_))
        && !matches!(right.ty(locals), Type::Record { .. } | Type::Enum(_))
    {
        return Err(position.diagnostic(context.sources, message));
    }
    let name = ast::Lexeme {
        text: format!("__i{}", &op.hook()[2..]),
        position,
    };
    if let Some(hook) = MutationHook::resolve(name, &expected, &right, locals, context)? {
        return hook.apply((lhs, rhs), left, right, locals, context);
    }
    let result = operator_hook(
        (op.hook(), position),
        [lhs, rhs],
        [Value::Local(left), right],
        locals,
        context,
        Some(expected.clone()),
        message.into(),
    )?;
    let result = require_type(
        result,
        expected.clone(),
        locals,
        position,
        context.sources,
        message,
    )?;
    let name = ast::Lexeme {
        text: "__assign__".into(),
        position,
    };
    if let Some(hook) = MutationHook::resolve(name, &expected, &result, locals, context)? {
        hook.apply((lhs, rhs), left, result, locals, context)
    } else {
        Ok(result)
    }
}

pub(super) fn bind_operator<const N: usize>(
    name: &ast::Lexeme,
    signature: &Signature,
    operands: [&ast::Expression; N],
    values: [Value; N],
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Value, String> {
    let result = signature.result.clone().ok_or_else(|| {
        error(
            context.sources,
            name,
            format!("'{}' does not return a value", name.text),
        )
    })?;
    let call = bind_arguments(
        name,
        operands.into_iter(),
        signature,
        Vec::from(values),
        locals,
        context,
    )?;
    Ok(Value::Call { call, result })
}

pub(super) fn index_hook<const N: usize>(
    name: ast::Lexeme,
    expressions: [&ast::Expression; N],
    receiver: Value,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
) -> Result<(Call, Option<Type>), String> {
    let ty = receiver.ty(locals);
    let mut known = expressions.map(|expr| known_argument_type(expr, bindings, locals));
    known[0] = Some(ty);
    let hints = parameter_hints(
        (&name, &[]),
        &known,
        &[],
        expected.clone(),
        context,
        |i, hint| i == 0 || accepts_hint(expressions[i], hint, bindings),
    );
    let mut values = vec![receiver];
    for (expr, hint) in expressions.iter().zip(hints).skip(1) {
        values.push(lower_expected(expr, bindings, locals, context, hint)?);
    }
    bind_index_hook(name, expressions, values, locals, context, expected)
}

pub(super) fn bind_index_hook<const N: usize>(
    name: ast::Lexeme,
    expressions: [&ast::Expression; N],
    values: Vec<Value>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
) -> Result<(Call, Option<Type>), String> {
    let ty = values[0].ty(locals);
    let types: Vec<_> = values
        .iter()
        .map(|v| ArgumentType::from_value(v, locals))
        .collect();
    let signature = resolve_overload(&name, &types, &[], expected, context)?.ok_or_else(|| {
        let operation = if name.text == "__getitem__" {
            "indexing"
        } else {
            "indexed assignment"
        };
        expressions[0].position().diagnostic(
            context.sources,
            format!(
                "{operation} requires a vector or Str, a tuple or a matching '{}' for {ty:?}",
                name.text
            ),
        )
    })?;
    let call = bind_arguments(
        &name,
        expressions.into_iter(),
        &signature,
        values,
        locals,
        context,
    )?;
    Ok((call, signature.result.clone()))
}

pub(super) fn lower_call(
    expression: &ast::Call,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
) -> Result<ResolvedCall, String> {
    let ast::Call {
        name, arguments, ..
    } = expression;
    let sources = context.sources;
    let explicit = expression
        .type_arguments
        .iter()
        .map(|ty| super::generics::resolve_argument(ty, context.types, sources))
        .collect::<Result<Vec<_>, _>>()?;
    if !expression.method
        && let Some(&id) = bindings.get(name.text.as_str())
        && let Some(callee) = callable::Callee::resolve(&locals[id.0], context)
    {
        return callee.invoke(
            super::lambdas::local(id, context),
            callable::Site {
                keywords: &expression.keywords,
                name,
                arguments,
                explicit: &explicit,
                expected,
            },
            bindings,
            locals,
            context,
        );
    }
    let (known, mut hints) = argument_hints(
        (name, &expression.keywords),
        arguments,
        bindings,
        locals,
        &explicit,
        expected.clone(),
        context,
    );
    let packed_hint = explicit
        .first()
        .and_then(GenericArgument::ty)
        .cloned()
        .or_else(|| match &expected {
            Some(Type::ValueArray(t)) => Some(t.as_ref().clone()),
            _ => None,
        });
    if name.text == "ValueArray" && arguments.len() == 1 && hints[0].is_none() {
        hints[0] = packed_hint.clone().map(Type::vector_of);
    }
    if name.text == "set"
        && arguments.len() == 3
        && hints[2].is_none()
        && let Some(Type::ValueArray(element)) = &known[0]
    {
        hints[2] = Some(element.as_ref().clone());
    }
    let option_constructor = matches!(name.text.as_str(), "Some" | "None" | "Option" | "try_read");
    let element_hint = explicit
        .first()
        .and_then(GenericArgument::ty)
        .cloned()
        .or_else(|| expected.as_ref().and_then(Type::option_element));
    if let [argument] = arguments.as_slice() {
        let hint = &mut hints[0];
        match name.text.as_str() {
            "Some" if hint.is_none() => *hint = element_hint.clone(),
            "is_some" | "is_none" | "unwrap" | "__coalesce_test__" | "__coalesce_value__"
            | "__unwrap__" => {
                let element = match name.text.as_str() {
                    "is_some" | "is_none" | "__coalesce_test__" => {
                        explicit.first().and_then(GenericArgument::ty).cloned()
                    }
                    _ => explicit
                        .first()
                        .and_then(GenericArgument::ty)
                        .cloned()
                        .or_else(|| expected.clone()),
                };
                *hint = super::coalescing::operand_hint(
                    argument,
                    hint.take(),
                    element,
                    bindings,
                    locals,
                    context,
                );
            }
            _ => {}
        }
    }
    let mut values = Vec::with_capacity(arguments.len());
    for (i, (argument, hint)) in arguments.iter().zip(hints).enumerate() {
        let value = lower_expected(argument, bindings, locals, context, hint)?;
        if expression.method
            && i == 0
            && let Ok((index, ty)) = super::records::field(&value.ty(locals), name, context)
            && let Some(callee) = callable::Callee::resolve(&ty, context)
        {
            let receiver = Value::Field {
                receiver: Box::new(value),
                index,
                ty,
            };
            return callee.invoke(
                receiver,
                callable::Site {
                    keywords: &expression.keywords,
                    name,
                    arguments: &arguments[1..],
                    explicit: &explicit,
                    expected,
                },
                bindings,
                locals,
                context,
            );
        }
        values.push(value);
    }
    if context.standard_library && name.text == "__require__" {
        let [condition, Value::Str { bytes, .. }] = &values[..] else {
            return Err(error(
                sources,
                name,
                "library check expects a Bool and a literal diagnostic",
            ));
        };
        if condition.ty(locals) != Type::Bool || !explicit.is_empty() {
            return Err(error(sources, name, "invalid library check"));
        }
        let message = String::from_utf8(bytes.clone()).expect("ASCII Rusk literal");
        return Ok(ResolvedCall::Statement(Box::new(super::Statement::Assert(
            values.remove(0),
            name.position,
            message,
        ))));
    }
    let types: Vec<_> = values
        .iter()
        .map(|value| ArgumentType::from_value(value, locals))
        .collect();
    if let Some(signature) = resolve_at(
        name,
        Some(name),
        &expression.keywords,
        &types,
        &explicit,
        expected.clone(),
        context,
    )? {
        return bind_call(expression, &signature, values, locals, context);
    }

    // V() in a generic function uses the concrete record's own constructor.
    if !expression.method
        && explicit.is_empty()
        && let Some(ty @ Type::Record { definition, .. }) = context
            .types
            .get(name.text.as_str())
            .and_then(super::generics::TypeBinding::parameter)
    {
        let constructor = ast::Lexeme {
            text: definition.name.clone(),
            position: name.position,
        };
        if let Some(signature) = resolve_at(
            &constructor,
            Some(name),
            &expression.keywords,
            &types,
            &[],
            Some(ty.clone()),
            context,
        )? && signature.result.as_ref() == Some(ty)
        {
            return bind_call(expression, &signature, values, locals, context);
        }
    }
    if !expression.keywords.is_empty() {
        return Err(error(
            sources,
            name,
            format!(
                "no matching overload of '{}' for named arguments",
                name.text
            ),
        ));
    }
    if name.text == "__read__"
        && values.is_empty()
        && explicit.is_empty()
        && let Some(ty) = expected
    {
        let reader = super::readers::resolve(&ty, name.position, context)?;
        return Ok(ResolvedCall::BuiltinValue(Value::Read {
            ty,
            reader,
            position: name.position,
        }));
    }
    if values.is_empty()
        && let Some(ty) = super::records::record_type(name, &explicit, context)?
        && let Type::Record { definition, .. } = &ty
        && context.records.borrow()[definition.id].is_empty()
    {
        return Ok(ResolvedCall::BuiltinValue(Value::Record {
            ty,
            fields: Vec::new(),
        }));
    }
    if name.text == "__write__"
        && explicit.is_empty()
        && values.len() == 1
        && values[0].ty(locals).has_builtin_writer()
    {
        let output = crate::hir::OutputValue {
            value: values.pop().unwrap(),
            writer: None,
        };
        return Ok(ResolvedCall::Statement(Box::new(super::Statement::Write(
            vec![output],
            ast::OutputMode::Raw,
        ))));
    }

    // Built-in type constructors and sequence methods take only type arguments.
    let explicit = explicit
        .iter()
        .map(|a| {
            a.ty().cloned().ok_or_else(|| {
                error(
                    sources,
                    name,
                    format!(
                        "no matching specialization of '{}'; expected a type argument",
                        name.text
                    ),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    if name.text == "ValueArray" && values.len() == 1 && explicit.len() <= 1 {
        return super::value_arrays::from_vector(
            name,
            values.pop().unwrap(),
            packed_hint,
            locals,
            sources,
        )
        .map(ResolvedCall::BuiltinValue);
    }
    if let Some(Type::ValueArray(element)) = values.first().map(|v| v.ty(locals))
        && matches!(name.text.as_str(), "to_vec" | "get" | "set")
    {
        if !explicit.is_empty() && explicit.as_slice() != std::slice::from_ref(element.as_ref()) {
            return Err(error(sources, name, "incorrect ValueArray element type"));
        }
        return super::value_arrays::method(
            expression,
            values,
            element.as_ref().clone(),
            locals,
            context,
        );
    }
    if option_constructor {
        if explicit.len() > 1 || arguments.len() != usize::from(name.text == "Some") {
            return Err(error(
                sources,
                name,
                format!("invalid arguments to '{}'", name.text),
            ));
        }
        let mut value = values.pop();
        let element = element_hint
            .or_else(|| value.as_ref().map(|v| v.ty(locals)))
            .ok_or_else(|| {
                error(
                    sources,
                    name,
                    format!("cannot infer the element type of {}", name.text),
                )
            })?;
        if let Some(value) = &mut value {
            value.infer_vector_type(element.clone());
            if value.ty(locals) != element {
                return Err(error(sources, name, format!("expected {element:?}")));
            }
        }
        let position = name.position;
        let result = if name.text == "try_read" {
            let reader = super::readers::resolve(&element, position, context)?;
            Value::TryRead {
                element,
                position,
                reader,
            }
        } else {
            Value::Optional {
                element,
                value: value.map(Box::new),
                position,
            }
        };
        return Ok(ResolvedCall::BuiltinValue(result));
    }
    if matches!(
        name.text.as_str(),
        "is_some"
            | "is_none"
            | "unwrap"
            | "__unwrap__"
            | "__coalesce_test__"
            | "__coalesce_value__"
    ) && values.len() == 1
        && let Some(element) = values[0].ty(locals).option_element()
    {
        if !explicit.is_empty() && explicit.as_slice() != std::slice::from_ref(&element) {
            return Err(error(
                sources,
                name,
                format!("expected Option<{:?}>", explicit[0]),
            ));
        }
        let result = super::coalescing::option_operation(name, values.pop().unwrap(), element);
        return Ok(ResolvedCall::BuiltinValue(result));
    }
    if !explicit.is_empty() {
        let is_vec_builtin = matches!(
            name.text.as_str(),
            "contains" | "len" | "is_empty" | "push" | "push_back" | "pop" | "pop_back"
        );
        if let ([element], Some(first), true) =
            (explicit.as_slice(), values.first_mut(), is_vec_builtin)
        {
            let vector = if matches!(first.ty(locals), Type::ValueArray(_)) {
                Type::value_array_of(element.clone())
            } else {
                Type::vector_of(element.clone())
            };
            first.infer_vector_type(vector.clone());
            if first.ty(locals) != vector {
                return Err(error(
                    sources,
                    name,
                    format!("expected {vector:?} for '{}'", name.text),
                ));
            }
        } else {
            return Err(error(
                sources,
                name,
                format!("no matching specialization of '{}'", name.text),
            ));
        }
    }
    let builtin = match context
        .types
        .get(name.text.as_str())
        .and_then(super::generics::TypeBinding::parameter)
    {
        Some(Type::Int) => "Int",
        Some(Type::Int128) => "Int128",
        Some(Type::Float) => "Float",
        Some(Type::Char) => "Char",
        Some(Type::Bool) => "Bool",
        Some(Type::Str) => "Str",
        Some(Type::Option(child)) if arguments.is_empty() => {
            return Ok(ResolvedCall::BuiltinValue(Value::Optional {
                element: child.as_ref().clone(),
                value: None,
                position: name.position,
            }));
        }
        Some(ty @ (Type::Vector(_) | Type::ValueArray(_))) if arguments.is_empty() => {
            return Ok(ResolvedCall::BuiltinValue(Value::Vector {
                ty: ty.clone(),
                position: name.position,
                elements: Vec::new(),
                inferable: false,
            }));
        }
        _ => name.text.as_str(),
    };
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
                op: crate::hir::Relation::Native(ComparisonOp::Equal),
                left: Box::new(length),
                right: Box::new(Value::Int(0)),
                rest: Vec::new(),
            }
        } else {
            length
        };
        return Ok(ResolvedCall::BuiltinValue(result));
    }
    match (builtin, arguments.as_slice()) {
        ("__compiler_version__" | "__compiler_source_url__" | "__compiler_revision__", [])
            if context.standard_library =>
        {
            let text = match builtin {
                "__compiler_version__" => crate::metadata::VERSION,
                "__compiler_source_url__" => crate::metadata::SOURCE_URL,
                _ => crate::metadata::REVISION,
            };
            return Ok(ResolvedCall::BuiltinValue(Value::Str {
                bytes: text.as_bytes().to_vec(),
                position: name.position,
            }));
        }
        ("__compiler_modified__", []) if context.standard_library => {
            return Ok(ResolvedCall::BuiltinValue(Value::Bool(
                crate::metadata::MODIFIED,
            )));
        }
        ("__float_bits__" | "__float_from_bits__", [_]) if context.standard_library => {
            let value = lowered.next().expect("arity checked");
            let (input, result) = if builtin == "__float_bits__" {
                (Type::Float, Type::Int)
            } else {
                (Type::Int, Type::Float)
            };
            if value.ty(locals) != input {
                return Err(error(sources, name, format!("expected {input:?}")));
            }
            return Ok(ResolvedCall::BuiltinValue(Value::FloatBits {
                value: Box::new(value),
                result,
            }));
        }
        ("__popcount__" | "__trailing_zeros__", [argument]) if context.standard_library => {
            let value = require_type(
                lowered.next().unwrap(),
                Type::Int,
                locals,
                argument.position(),
                sources,
                "bit count expects an Int",
            )?;
            let op = if builtin == "__popcount__" {
                BitCount::Ones
            } else {
                BitCount::TrailingZeros
            };
            return Ok(ResolvedCall::BuiltinValue(Value::CountBits(
                op,
                Box::new(value),
            )));
        }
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
            sought.infer_vector_type(element.clone());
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
            return Ok(ResolvedCall::Statement(Box::new(super::Statement::Assert(
                condition,
                name.position,
                "assertion failed".into(),
            ))));
        }
        ("assert", _) => return Err(error(sources, name, "'assert' expects one argument")),
        ("read_line", []) => {
            return Ok(ResolvedCall::BuiltinValue(Value::ReadLine(name.position)));
        }
        ("read_line", _) => {
            return Err(error(sources, name, "'read_line' expects no arguments"));
        }
        ("__float_from_integer__", [_]) if context.standard_library => {
            let value = lowered.next().expect("arity checked");
            if !matches!(value.ty(locals), Type::Int | Type::Int128) {
                return Err(error(sources, name, "expected an integer"));
            }
            return Ok(ResolvedCall::BuiltinValue(Value::Convert {
                value: Box::new(value),
                result: Type::Float,
                position: name.position,
            }));
        }
        ("Float", []) => return Ok(ResolvedCall::BuiltinValue(Value::Float(0.0))),
        ("Int128", []) => return Ok(ResolvedCall::BuiltinValue(Value::Int128(0))),
        ("Int", []) => return Ok(ResolvedCall::BuiltinValue(Value::Int(0))),
        ("Bool", []) => return Ok(ResolvedCall::BuiltinValue(Value::Bool(false))),
        ("Char", []) => return Ok(ResolvedCall::BuiltinValue(Value::Char(0))),
        ("Str", []) => {
            return Ok(ResolvedCall::BuiltinValue(Value::Str {
                bytes: Vec::new(),
                position: name.position,
            }));
        }
        ("Float" | "Int128" | "Int" | "Char" | "Bool" | "Str", [_]) => {
            let mut value = lowered.next().expect("arity checked");
            if builtin == "Str" {
                value.infer_vector_type(Type::vector_of(Type::Char));
            }
            let source = value.ty(locals);
            if builtin == "Bool"
                && matches!(source, Type::Unit | Type::Record { .. } | Type::Enum(_))
            {
                return Ok(ResolvedCall::BuiltinValue(truth(
                    value,
                    locals,
                    &arguments[0],
                    context,
                )?));
            }
            if matches!(
                source,
                Type::Unit
                    | Type::Tuple(_)
                    | Type::Record { .. }
                    | Type::Enum(_)
                    | Type::Option(_)
                    | Type::ValueArray(_)
            ) {
                return Err(error(
                    sources,
                    name,
                    format!("cannot convert {source:?} to {builtin}"),
                ));
            }
            let result = match builtin {
                "Bool" => {
                    return Ok(ResolvedCall::BuiltinValue(truth(
                        value,
                        locals,
                        &arguments[0],
                        context,
                    )?));
                }
                "Float" if matches!(source, Type::Int | Type::Int128 | Type::Float) => Type::Float,
                "Int128"
                    if matches!(
                        source,
                        Type::Int128 | Type::Int | Type::Bool | Type::Str | Type::Float
                    ) =>
                {
                    Type::Int128
                }
                "Int" if !source.is_vector() => Type::Int,
                "Str" if !source.is_vector() || source == Type::vector_of(Type::Char) => Type::Str,
                "Char" if !source.is_vector() && !matches!(source, Type::Int128 | Type::Float) => {
                    Type::Char
                }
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
        ("Float" | "Int128" | "Int" | "Char" | "Bool" | "Str", _) => {
            return Err(error(
                sources,
                name,
                format!("'{}' expects zero or one argument", name.text),
            ));
        }
        ("push" | "push_back", [target, value]) => {
            let vector = sequence_target(target, lowered.next().unwrap(), locals, context, true)?;
            let ty = vector
                .ty
                .sequence_element()
                .expect("validated sequence target");
            let mut lowered = lowered.next().expect("arity checked");
            lowered.infer_vector_type(ty.clone());
            let value = require_type(
                lowered,
                ty.clone(),
                locals,
                value.position(),
                sources,
                &format!("expected {ty:?}"),
            )?;
            return Ok(ResolvedCall::Statement(Box::new(super::Statement::Push {
                vector,
                value,
                position: name.position,
            })));
        }
        ("pop" | "pop_back", [target]) => {
            let vector = sequence_target(target, lowered.next().unwrap(), locals, context, false)?;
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
    let mut declarations = context.signatures.named(name);
    let first = declarations
        .next()
        .ok_or_else(|| error(sources, name, format!("undefined function '{}'", name.text)))?;
    if first.concrete() && declarations.next().is_none() {
        // Keep the positional diagnostic for existing callers. A keyword-only
        // parameter can never be supplied by an extra positional argument.
        let order = match first.argument_order(arguments.len(), &[]) {
            Ok(order) => order,
            Err(_) if first.function.parameters.iter().any(|p| p.named) => {
                return Err(error(
                    sources,
                    name,
                    format!("no matching overload of '{}'", name.text),
                ));
            }
            Err(_) => (0..first.parameters.len()).collect(),
        };
        let signature =
            context
                .signatures
                .instantiate(first, vec![], order, name.position, sources)?;
        return bind_call(expression, &signature, lowered.collect(), locals, context);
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

pub(super) fn output_value(
    expression: &ast::Expression,
    value: Value,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<crate::hir::OutputValue, String> {
    use crate::hir::OutputValue;
    let ty = value.ty(locals);
    if ty.has_builtin_writer() {
        return Ok(OutputValue {
            value,
            writer: None,
        });
    }
    let name = ast::Lexeme {
        text: "__write__".into(),
        position: expression.position(),
    };
    let signature = resolve_overload(
        &name,
        &[ArgumentType::known(ty.clone())],
        &[],
        None,
        context,
    )?
    .ok_or_else(|| {
        error(
            context.sources,
            &name,
            format!("no output writer for {ty:?}"),
        )
    })?;
    if !matches!(signature.result, None | Some(Type::Unit)) {
        return Err(error(
            context.sources,
            &name,
            "'__write__' must return Unit",
        ));
    }
    let by_ref = signature.parameters[0].1;
    if by_ref
        && !matches!(
            (expression, &value),
            (ast::Expression::Name(_), Value::Local(_))
        )
    {
        return Err(error(
            context.sources,
            &name,
            "ref output writer requires a variable",
        ));
    }
    Ok(OutputValue {
        value,
        writer: Some((signature.id, by_ref, expression.position())),
    })
}

pub(super) fn resolve_overload(
    name: &ast::Lexeme,
    values: &[ArgumentType],
    explicit: &[GenericArgument],
    expected: Option<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Option<std::rc::Rc<Signature>>, String> {
    resolve_at(name, None, &[], values, explicit, expected, context)
}

pub(super) fn resolve_at(
    name: &ast::Lexeme,
    call_site: Option<&ast::Lexeme>,
    keywords: &[ast::Lexeme],
    values: &[ArgumentType],
    explicit: &[GenericArgument],
    expected: Option<Type>,
    context: &Lowering<'_, '_>,
) -> Result<Option<std::rc::Rc<Signature>>, String> {
    let use_intrinsic_body =
        call_site.is_some() && matches!(name.text.as_str(), "__bool__" | "__not__");
    let site = call_site.unwrap_or(name);
    let sources = context.sources;
    let mut matches = Vec::new();
    let mut shape_error = None;
    let mut accepted_shape = false;
    let mut shapes = Vec::new();
    for decl in context.signatures.named(name) {
        match decl.argument_order(values.len(), keywords) {
            Ok(order) => {
                accepted_shape = true;
                if let Some(types) = decl.infer(values, &order, explicit, expected.clone()) {
                    matches.push((decl, types, order));
                } else {
                    shapes.push((decl, order));
                }
            }
            Err(super::generics::ArgumentShapeError::Missing(i)) => {
                shape_error.get_or_insert((&decl.function.parameters[i].name, false));
            }
            Err(super::generics::ArgumentShapeError::Unknown(i)) => {
                shape_error.get_or_insert((&keywords[i], true));
            }
            Err(super::generics::ArgumentShapeError::Arity) => {}
        }
    }
    if !accepted_shape && let Some((parameter, unknown)) = shape_error {
        let (kind, pos) = if unknown {
            ("unknown", parameter.position)
        } else {
            ("missing required", site.position)
        };
        return Err(pos.diagnostic(
            sources,
            format!("{kind} named argument '{}'", parameter.text),
        ));
    }
    if matches.is_empty() && explicit.is_empty() {
        for (decl, order) in shapes {
            if let Some(types) =
                iterators::infer(decl, values, &order, expected.clone(), site, context)?
            {
                matches.push((decl, types, order));
            }
        }
    }
    if name.text == "map" {
        matches.retain(|(decl, types, _)| {
            decl.function.origin != ast::FunctionOrigin::Library
                || !matches!(types.last(), Some(GenericArgument::Type(Type::Unit)))
        });
    }
    // Input reader overloads are selected by the requested result.
    if name.text == "__read__"
        && let Some(expected) = &expected
    {
        matches.retain(|(decl, types, _)| {
            let types: Vec<_> = types.iter().cloned().map(Some).collect();
            decl.result
                .as_ref()
                .and_then(|result| result.substitute(&types))
                .as_ref()
                == Some(expected)
        });
        if matches.iter().any(|(decl, _, _)| decl.concrete()) {
            matches.retain(|(decl, _, _)| decl.concrete());
        }
    }
    if matches
        .iter()
        .any(|(d, _, _)| d.function.origin != ast::FunctionOrigin::Derived)
    {
        matches.retain(|(d, _, _)| d.function.origin != ast::FunctionOrigin::Derived);
    }
    if let Some(rank) = matches.iter().map(|(d, _, _)| d.rank).min() {
        matches.retain(|(d, _, _)| d.rank == rank);
        if matches.len() > 1 {
            let kind = if matches.iter().all(|(d, _, _)| !d.concrete()) {
                "ambiguous generic call"
            } else {
                "ambiguous call"
            };
            return Err(error(sources, site, format!("{kind} to '{}'", name.text)));
        }
        let (decl, types, order) = matches.pop().unwrap();
        // Inline standard operations at operator sites. Direct calls and callbacks
        // to a truth hook can use its ordinary Rusk function body.
        if decl.function.origin == ast::FunctionOrigin::Intrinsic && !use_intrinsic_body {
            return Ok(None);
        }
        let signature =
            context
                .signatures
                .instantiate(decl, types, order, site.position, sources)?;
        return Ok(Some(signature));
    }

    Ok(None)
}

fn bind_call(
    expression: &ast::Call,
    signature: &Signature,
    lowered: Vec<Value>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<ResolvedCall, String> {
    Ok(ResolvedCall::Function {
        call: bind_arguments(
            &expression.name,
            expression.arguments.iter(),
            signature,
            lowered,
            locals,
            context,
        )?,
        result: signature.result.clone(),
    })
}

pub(super) fn bind_arguments<'a>(
    name: &ast::Lexeme,
    arguments: impl ExactSizeIterator<Item = &'a ast::Expression>,
    signature: &Signature,
    lowered: Vec<Value>,
    locals: &[Type],
    context: &Lowering<'_, '_>,
) -> Result<Call, String> {
    let sources = context.sources;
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
    for (index, ((argument, mut value), (expected, by_ref))) in arguments
        .zip(lowered)
        .zip(&signature.parameters)
        .enumerate()
    {
        value.infer_vector_type(expected.clone());
        let actual = value.ty(locals);
        if &actual != expected {
            let mut diagnostic = argument.position().diagnostic(
                sources,
                format!(
                    "argument {} of '{}' expects {expected:?}, got {actual:?}",
                    index + 1,
                    name.text
                ),
            );
            if let (
                Type::Record {
                    definition: expected,
                    ..
                },
                Type::Record {
                    definition: actual, ..
                },
            ) = (expected, &actual)
                && expected.name == actual.name
                && expected.id != actual.id
            {
                diagnostic.push_str(&format!(
                    "\n{}\n{}",
                    expected
                        .position
                        .diagnostic(sources, "expected struct declared here"),
                    actual
                        .position
                        .diagnostic(sources, "argument struct declared here")
                ));
            }
            return Err(diagnostic);
        }
        if *by_ref {
            // Bundled adapters may delegate their sole mutable receiver to a
            // direct record field. Its owner cannot also be passed by ref.
            if context.standard_library
                && index == 0
                && signature
                    .parameters
                    .iter()
                    .skip(1)
                    .all(|(_, by_ref)| !by_ref)
                && matches!(argument, ast::Expression::Field { .. })
                && let Value::Field {
                    receiver,
                    index,
                    ty,
                } = &value
                && let Value::Local(root) = **receiver
            {
                super::records::mutable_fields(&locals[root.0], argument.position(), sources)?;
                values.push(Argument::FieldRef {
                    root,
                    index: *index,
                    ty: ty.clone(),
                });
                continue;
            }
            let local = reference_argument(
                argument,
                &value,
                &name.text,
                index,
                &mut references,
                sources,
            )?;
            values.push(Argument::Ref(local));
        } else {
            values.push(Argument::Value(value));
        }
    }
    Ok(Call {
        position: name.position,
        receiver: None,
        function: signature.id,
        arguments: values,
    })
}

pub(super) fn reference_argument(
    argument: &ast::Expression,
    value: &Value,
    name: &str,
    index: usize,
    references: &mut HashSet<LocalId>,
    sources: &SourceFiles,
) -> Result<LocalId, String> {
    let (ast::Expression::Name(variable), Value::Local(local)) = (argument, value) else {
        return Err(argument.position().diagnostic(
            sources,
            format!(
                "argument {} of '{}' must be a variable for a 'ref' parameter",
                index + 1,
                name
            ),
        ));
    };
    if !references.insert(*local) {
        return Err(error(
            sources,
            variable,
            format!(
                "variable '{}' is passed by ref more than once in this call",
                variable.text
            ),
        ));
    }
    Ok(*local)
}

pub(super) fn sequence_target(
    target: &ast::Expression,
    mut value: Value,
    locals: &[Type],
    context: &Lowering<'_, '_>,
    allow_string: bool,
) -> Result<crate::hir::SequenceTarget, String> {
    let message = if allow_string {
        "expected a vector or Str variable"
    } else {
        "expected a vector variable"
    };
    let invalid = || target.position().diagnostic(context.sources, message);
    let ty = value.ty(locals);
    if !(matches!(ty, Type::Vector(_) | Type::ValueArray(_)) || allow_string && ty == Type::Str) {
        return Err(invalid());
    }
    let mut path = Vec::new();
    let mut syntax = target;
    let root = loop {
        match (syntax, value) {
            (ast::Expression::Name(_), Value::Local(id)) => break id,
            (
                ast::Expression::Field {
                    receiver: parent, ..
                }
                | ast::Expression::Index { vector: parent, .. },
                Value::Field {
                    receiver,
                    index,
                    ty,
                },
            ) => {
                super::records::mutable_fields(
                    &receiver.ty(locals),
                    syntax.position(),
                    context.sources,
                )?;
                path.push(crate::hir::Projection::Field { index, ty });
                syntax = parent;
                value = *receiver;
            }
            (
                ast::Expression::Index { vector: parent, .. },
                Value::Index {
                    vector,
                    index,
                    position,
                    ..
                },
            ) => {
                if matches!(vector.ty(locals), Type::ValueArray(_)) {
                    return Err(position.diagnostic(
                        context.sources,
                        "ValueArray indexing returns a readonly copy; use set",
                    ));
                }
                path.push(crate::hir::Projection::Index(position, *index));
                syntax = parent;
                value = *vector;
            }
            _ => return Err(invalid()),
        }
    };
    path.reverse();
    Ok(crate::hir::SequenceTarget { root, path, ty })
}
