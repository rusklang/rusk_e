mod product;
use super::{
    Lowering, lower_condition, lower_expected, lower_expression, patterns::resolve_pattern,
};
use crate::{
    hir::{LocalId, Match, MatchArm, Pattern, Type, Value},
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Hash, PartialEq, Eq)]
enum Literal {
    Variant(usize),
    Int(i128),
    Float(u64),
    Bool(bool),
    Char(u8),
    Str(Vec<u8>),
}

// Option has one payload. Each Some adds one level of coverage, while None and
// scalar literals cover individual cases at their own level.
#[derive(Default)]
pub(super) struct Coverage {
    all: bool,
    none: bool,
    variants: HashMap<usize, (Type, Coverage)>,
    some: Option<Box<Self>>,
    literals: HashSet<Literal>,
    products: Vec<Vec<product::Cell>>,
    record_fields: Option<Vec<Type>>,
}

impl Coverage {
    fn missing(&self, ty: &Type) -> Option<String> {
        if self.all {
            return None;
        }
        match ty {
            Type::Tuple(items) => product::useful(
                &self.products,
                &vec![product::Cell::Any; items.len()],
                items,
            )
            .then(|| "_".into()),
            Type::Record { definition, .. } if !definition.variants.is_empty() => definition
                .variants
                .iter()
                .enumerate()
                .find_map(|(index, (name, arity))| match self.variants.get(&index) {
                    Some((ty, nested)) => nested.missing(ty).map(|w| format!("{name}({w})")),
                    None if *arity == 0 => Some(name.clone()),
                    None => Some(format!("{name}(...)")),
                }),
            Type::Record { .. } => match &self.record_fields {
                Some(fields) => product::useful(
                    &self.products,
                    &vec![product::Cell::Any; fields.len()],
                    fields,
                )
                .then(|| "_".into()),
                None => Some("_".into()),
            },
            Type::Enum(kind) => kind
                .variants
                .iter()
                .enumerate()
                .find(|(i, _)| !self.literals.contains(&Literal::Variant(*i)))
                .map(|(_, name)| format!("{}::{name}", kind.name)),
            Type::Bool => [false, true]
                .into_iter()
                .find(|b| !self.literals.contains(&Literal::Bool(*b)))
                .map(|b| b.to_string()),
            Type::Char => (0..=127)
                .find(|c| !self.literals.contains(&Literal::Char(*c)))
                .map(|c| format!("Char({c})")),
            Type::Option(_) if !self.none => Some("None".into()),
            Type::Option(element) => match &self.some {
                Some(inner) => inner.missing(element).map(|w| format!("Some({w})")),
                None => Some("Some(_)".into()),
            },
            _ => Some("_".into()),
        }
    }

    pub(super) fn admit(&mut self, pattern: &Pattern, ty: &Type, guarded: bool) -> bool {
        if self.all {
            return false;
        }
        match pattern {
            Pattern::Variant {
                index,
                element,
                inner,
            } => self
                .variants
                .entry(*index)
                .or_insert_with(|| (element.clone(), Self::default()))
                .1
                .admit(inner, element, guarded),
            Pattern::Fields(fields) => {
                let items: &[Type] = match ty {
                    Type::Tuple(items) => items,
                    Type::Record { .. } => self
                        .record_fields
                        .get_or_insert_with(|| fields.iter().map(|(ty, _)| ty.clone()).collect()),
                    _ => unreachable!("product pattern"),
                };
                let row: Vec<_> = fields
                    .iter()
                    .map(|(_, p)| product::Cell::from_pattern(p))
                    .collect();
                if !product::useful(&self.products, &row, items) {
                    return false;
                }
                if !guarded {
                    self.products.push(row);
                }
                true
            }
            Pattern::Or(items) => {
                let mut useful = false;
                for item in items {
                    useful |= self.admit(item, ty, guarded);
                }
                useful
            }
            Pattern::Wildcard | Pattern::Bind(_) => {
                let useful = self.missing(ty).is_some();
                self.all = !guarded;
                useful
            }
            Pattern::None => {
                let useful = !self.none;
                self.none |= !guarded;
                useful
            }
            Pattern::Some(inner) => {
                let Type::Option(element) = ty else {
                    unreachable!("typed Some pattern")
                };
                self.some
                    .get_or_insert_with(Default::default)
                    .admit(inner, element, guarded)
            }
            Pattern::Literal(value) => {
                let literal = match value.as_ref() {
                    Value::Variant { index, .. } => Literal::Variant(*index),
                    Value::Int(n) => Literal::Int((*n).into()),
                    Value::Int128(n) => Literal::Int(*n),
                    Value::Float(n) => Literal::Float(if *n == 0.0 { 0 } else { n.to_bits() }),
                    Value::Bool(b) => Literal::Bool(*b),
                    Value::Char(c) => Literal::Char(*c),
                    Value::Str { bytes, .. } => Literal::Str(bytes.clone()),
                    _ => unreachable!("literal pattern"),
                };
                if guarded {
                    !self.literals.contains(&literal)
                } else {
                    self.literals.insert(literal)
                }
            }
        }
    }
}

pub(super) fn irrefutable(pattern: &Pattern, ty: &Type) -> bool {
    let mut coverage = Coverage::default();
    coverage.admit(pattern, ty, false);
    coverage.missing(ty).is_none()
}

pub(super) fn lower_match<'ast, B, T>(
    m: &'ast ast::Match<B>,
    bindings: &HashMap<&'ast str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    mut lower_body: impl FnMut(
        &'ast B,
        &mut HashMap<&'ast str, LocalId>,
        &mut Vec<Type>,
    ) -> Result<T, String>,
) -> Result<Match<T>, String> {
    let subject = lower_expression(&m.subject, bindings, locals, context)?;
    let ty = subject.ty(locals);
    let mut coverage = Coverage::default();
    let mut arms = Vec::new();
    for (arm, body) in &m.arms {
        let mut names = Vec::new();
        let pattern = resolve_pattern(
            &arm.pattern,
            ty.clone(),
            bindings,
            &mut names,
            locals,
            context,
        )?;
        if !coverage.admit(&pattern, &ty, arm.guard.is_some()) {
            return Err(arm
                .pattern
                .position()
                .diagnostic(context.sources, "unreachable match arm"));
        }
        let mut scope = bindings.clone();
        scope.extend(names.into_iter().map(|b| (b.name.text.as_str(), b.local)));
        let guard = arm
            .guard
            .as_ref()
            .map(|g| lower_condition(g, &scope, locals, context))
            .transpose()?;
        let body = lower_body(body, &mut scope, locals)?;
        arms.push(MatchArm {
            pattern,
            guard,
            body,
        });
    }
    if let Some(missing) = coverage.missing(&ty) {
        return Err(m.position.diagnostic(
            context.sources,
            format!("non-exhaustive match; missing: {missing}"),
        ));
    }
    Ok(Match {
        subject: Box::new(subject),
        arms,
    })
}

pub(super) fn lower_match_value(
    m: &ast::Match<ast::Expression>,
    bindings: &HashMap<&str, LocalId>,
    locals: &mut Vec<Type>,
    context: &Lowering<'_, '_>,
    expected: Option<Type>,
) -> Result<Value, String> {
    let mut branches = lower_match(m, bindings, locals, context, |expr, scope, locals| {
        lower_expected(expr, scope, locals, context, expected.clone())
    })?;
    let values = branches.arms.iter().map(|arm| &arm.body);
    let result = values
        .clone()
        .find(|v| !v.needs_vector_type())
        .or_else(|| values.max_by_key(|v| v.ty(locals).vector_depth()))
        .expect("exhaustive match has an arm")
        .ty(locals);
    for (arm, (_, source)) in branches.arms.iter_mut().zip(&m.arms) {
        arm.body.infer_vector_type(result.clone());
        if arm.body.ty(locals) != result {
            return Err(source
                .position()
                .diagnostic(context.sources, "match arms must have the same type"));
        }
    }
    Ok(Value::Match { branches, result })
}
