use super::{
    Argument, ArgumentType, HashMap, LocalId, Lowering, ResolvedCall, Signature, Type, Value,
    argument_hints, ast, bind_arguments, error, lower_expected, resolve_at,
};
use std::rc::Rc;

pub(super) struct Site<'a> {
    pub(super) name: &'a ast::Lexeme,
    pub(super) keywords: &'a [ast::Lexeme],
    pub(super) arguments: &'a [ast::Expression],
    pub(super) explicit: &'a [crate::hir::types::GenericArgument],
    pub(super) expected: Option<Type>,
}

pub(super) enum Callee {
    Family(Rc<crate::hir::types::FunctionFamily>),
    Closure(Rc<Signature>),
}

impl Callee {
    pub(super) fn resolve(ty: &Type, context: &Lowering<'_, '_>) -> Option<Self> {
        match ty {
            Type::Function(family) => Some(Self::Family(family.clone())),
            _ => context.signatures.lambda(ty).map(Self::Closure),
        }
    }

    pub(super) fn invoke(
        self,
        receiver: Value,
        site: Site<'_>,
        bindings: &HashMap<&str, LocalId>,
        locals: &mut Vec<Type>,
        context: &Lowering<'_, '_>,
    ) -> Result<ResolvedCall, String> {
        let Site {
            keywords,
            name,
            arguments,
            explicit,
            expected,
        } = site;
        let explicit = match &self {
            Self::Family(family) if !family.arguments.is_empty() => {
                if !explicit.is_empty() {
                    return Err(error(
                        context.sources,
                        name,
                        "type arguments already supplied to this function value",
                    ));
                }
                &family.arguments
            }
            _ => explicit,
        };
        let hints = match &self {
            Self::Family(family) => {
                argument_hints(
                    (context.signatures.family_name(family.declaration), keywords),
                    arguments,
                    bindings,
                    locals,
                    explicit,
                    expected.clone(),
                    context,
                )
                .1
            }
            Self::Closure(signature) => {
                if let Some(key) = keywords.first() {
                    return Err(error(
                        context.sources,
                        key,
                        "lambda does not take named arguments",
                    ));
                }
                if !explicit.is_empty() {
                    return Err(error(
                        context.sources,
                        name,
                        "lambda does not take type arguments",
                    ));
                }
                if arguments.len() != signature.parameters.len() {
                    return Err(error(
                        context.sources,
                        name,
                        format!(
                            "lambda expects {} arguments, got {}",
                            signature.parameters.len(),
                            arguments.len()
                        ),
                    ));
                }
                signature
                    .parameters
                    .iter()
                    .map(|(ty, _)| Some(ty.clone()))
                    .collect()
            }
        };
        let values = arguments
            .iter()
            .zip(hints)
            .map(|(arg, hint)| lower_expected(arg, bindings, locals, context, hint))
            .collect::<Result<Vec<_>, _>>()?;
        let is_closure = matches!(self, Self::Closure(_));
        let signature = match &self {
            Self::Family(family) => {
                let family = context.signatures.family_name(family.declaration);
                let types: Vec<_> = values
                    .iter()
                    .map(|v| ArgumentType::from_value(v, locals))
                    .collect();
                resolve_at(
                    family,
                    Some(name),
                    keywords,
                    &types,
                    explicit,
                    expected,
                    context,
                )?
                .ok_or_else(|| {
                    error(
                        context.sources,
                        name,
                        format!(
                            "no matching overload of '{}' for callback '{}'",
                            family.text, name.text
                        ),
                    )
                })?
            }
            Self::Closure(signature) => signature.clone(),
        };
        let mut call = bind_arguments(name, arguments.iter(), &signature, values, locals, context)?;
        // The closure environment is its first ABI argument. A named family has
        // no environment, but evaluating its receiver can still have effects.
        if is_closure {
            call.arguments.insert(0, Argument::Value(receiver));
        } else {
            call.receiver = Some(Box::new(receiver));
        }
        Ok(ResolvedCall::Function {
            call,
            result: signature.result.clone(),
        })
    }
}
