use super::error;
use crate::{
    hir::{Type, Value, types::RecordType},
    source::SourceFiles,
    syntax::ast,
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(super) type TypeBindings<'a> = HashMap<&'a str, TypeBinding>;

#[derive(Clone)]
pub(super) enum TypeBinding {
    Declared(Type),
    RecordTemplate(Rc<RecordType>),
    Parameter(Type),
}

impl TypeBinding {
    pub(super) fn ty(&self) -> Option<&Type> {
        match self {
            Self::Declared(ty) | Self::Parameter(ty) => Some(ty),
            Self::RecordTemplate(_) => None,
        }
    }

    pub(super) fn parameter(&self) -> Option<&Type> {
        match self {
            Self::Parameter(ty) => Some(ty),
            Self::Declared(_) | Self::RecordTemplate(_) => None,
        }
    }
}

pub(super) fn builtin_type(name: &str) -> Option<Type> {
    match name {
        "Int" => Some(Type::Int),
        "Char" => Some(Type::Char),
        "Bool" => Some(Type::Bool),
        "Str" => Some(Type::Str),
        _ => None,
    }
}

pub(super) fn resolve_type(
    ty: &ast::TypeName,
    bindings: &TypeBindings<'_>,
    sources: &SourceFiles,
) -> Result<Type, String> {
    let pattern = Pattern::parse(ty, &[], bindings, sources)?;
    Ok(pattern.substitute(&[]).expect("fully bound type"))
}

fn require_tuple(ty: &ast::TypeName, sources: &SourceFiles) -> Result<(), String> {
    if ty.arguments.len() < 2 {
        return Err(error(
            sources,
            &ty.name,
            "Tuple requires at least two element types",
        ));
    }
    Ok(())
}

fn unary_layer(ty: &ast::TypeName, sources: &SourceFiles) -> Result<Layer, String> {
    let layer = Layer::of(&ty.name, sources)?;
    if ty.arguments.len() != 1 {
        return Err(error(
            sources,
            &ty.name,
            format!("{} expects one type argument", ty.name.text),
        ));
    }
    Ok(layer)
}

#[derive(Clone, Copy)]
pub(in crate::hir) enum Layer {
    Vector,
    ValueArray,
    Option,
}

impl Layer {
    fn of(name: &ast::Lexeme, sources: &SourceFiles) -> Result<Self, String> {
        match name.text.as_str() {
            "Option" => Ok(Self::Option),
            "Vec" => Ok(Self::Vector),
            "ValueArray" => Ok(Self::ValueArray),
            _ => Err(error(
                sources,
                name,
                format!("type '{}' does not take type arguments", name.text),
            )),
        }
    }
    fn wrap(self, inner: Type) -> Type {
        match self {
            Self::Vector => Type::vector_of(inner),
            Self::ValueArray => Type::value_array_of(inner),
            Self::Option => Type::option_of(inner),
        }
    }
    fn inner(self, ty: Type) -> Option<Type> {
        match self {
            Self::Vector if ty.is_vector() => ty.sequence_element(),
            Self::Option => ty.option_element(),
            Self::ValueArray if matches!(ty, Type::ValueArray(_)) => ty.sequence_element(),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(in crate::hir) enum Pattern {
    Concrete(Type),
    Parameter {
        index: usize,
        layers: Vec<Layer>,
    },
    Aggregate {
        record: Option<Rc<RecordType>>,
        fields: Vec<Pattern>,
        layers: Vec<Layer>,
    },
}

impl Pattern {
    pub(super) fn parse(
        mut ty: &ast::TypeName,
        params: &[ast::Lexeme],
        aliases: &TypeBindings<'_>,
        sources: &SourceFiles,
    ) -> Result<Self, String> {
        let mut layers = Vec::new();
        while matches!(ty.name.text.as_str(), "Vec" | "Option" | "ValueArray")
            && let Some(inner) = ty.arguments.first()
        {
            layers.push(unary_layer(ty, sources)?);
            ty = inner;
        }
        if let Some(index) = params.iter().position(|p| p.text == ty.name.text) {
            if !ty.arguments.is_empty() {
                return Err(error(
                    sources,
                    &ty.name,
                    "type parameter does not take type arguments",
                ));
            }
            return Ok(Self::Parameter { index, layers });
        }
        let record = match aliases.get(ty.name.text.as_str()) {
            Some(TypeBinding::RecordTemplate(def)) => Some(def.clone()),
            _ => None,
        };
        if let Some(def) = &record {
            if ty.arguments.len() != def.arity {
                return Err(error(
                    sources,
                    &ty.name,
                    format!("type '{}' expects {} type arguments", def.name, def.arity),
                ));
            }
        } else if ty.name.text == "Tuple" {
            require_tuple(ty, sources)?;
        } else if !ty.arguments.is_empty() {
            return Err(error(
                sources,
                &ty.name,
                format!("type '{}' does not take type arguments", ty.name.text),
            ));
        }
        if record.is_some() || ty.name.text == "Tuple" {
            let fields = ty
                .arguments
                .iter()
                .map(|t| Self::parse(t, params, aliases, sources))
                .collect::<Result<Vec<_>, _>>()?;
            let aggregate = Self::Aggregate {
                record,
                fields,
                layers,
            };
            return Ok(aggregate
                .substitute(&vec![None; params.len()])
                .map_or(aggregate, Self::Concrete));
        }
        let base = aliases
            .get(ty.name.text.as_str())
            .and_then(TypeBinding::ty)
            .cloned()
            .or_else(|| builtin_type(&ty.name.text))
            .ok_or_else(|| {
                error(
                    sources,
                    &ty.name,
                    format!("unknown type '{}'", ty.name.text),
                )
            })?;
        Ok(Self::Concrete(
            layers.iter().rev().fold(base, |t, l| l.wrap(t)),
        ))
    }

    pub(in crate::hir) fn substitute(&self, types: &[Option<Type>]) -> Option<Type> {
        match self {
            Self::Concrete(ty) => Some(ty.clone()),
            Self::Aggregate {
                record,
                fields,
                layers,
            } => {
                let items = fields
                    .iter()
                    .map(|p| p.substitute(types))
                    .collect::<Option<Vec<_>>>()?;
                let base = match record {
                    Some(definition) => Type::Record {
                        definition: definition.clone(),
                        arguments: items.into(),
                    },
                    None => Type::Tuple(items.into()),
                };
                Some(layers.iter().rev().fold(base, |t, l| l.wrap(t)))
            }
            Self::Parameter { index, layers } => Some(
                layers
                    .iter()
                    .rev()
                    .fold(types[*index].clone()?, |t, l| l.wrap(t)),
            ),
        }
    }

    fn infer(&self, mut actual: Type, types: &mut [Option<Type>]) -> bool {
        let layers = match self {
            Self::Concrete(_) => return true,
            Self::Aggregate { layers, .. } | Self::Parameter { layers, .. } => layers,
        };
        for layer in layers {
            let Some(inner) = layer.inner(actual) else {
                return false;
            };
            actual = inner;
        }
        match self {
            Self::Parameter { index, .. } => {
                types[*index].get_or_insert_with(|| actual.clone()) == &actual
            }
            Self::Aggregate { record, fields, .. } => {
                let items = match (record, actual) {
                    (None, Type::Tuple(items)) => items,
                    (
                        Some(expected),
                        Type::Record {
                            definition,
                            arguments,
                        },
                    ) if expected == &definition => arguments,
                    _ => return false,
                };
                fields.len() == items.len()
                    && fields
                        .iter()
                        .zip(items.iter())
                        .all(|(p, t)| p.infer(t.clone(), types))
            }
            Self::Concrete(_) => unreachable!(),
        }
    }
}

pub(super) struct ArgumentType {
    ty: Type,
    inferable_depth: Option<usize>,
}

impl ArgumentType {
    pub(super) fn known(ty: Type) -> Self {
        Self {
            ty,
            inferable_depth: None,
        }
    }

    pub(super) fn from_value(value: &Value, locals: &[Type]) -> Self {
        Self {
            ty: value.ty(locals),
            inferable_depth: value
                .needs_vector_type()
                .then(|| value.minimum_vector_depth()),
        }
    }
}

pub(super) struct Declaration<'ast> {
    pub(super) function: &'ast ast::Function,
    pub(super) index: usize,
    pub(super) parameters: Vec<(Pattern, bool)>,
    pub(super) result: Option<Pattern>,
    pub(super) rank: usize,
}

impl<'ast> Declaration<'ast> {
    pub(super) fn parse(
        function: &'ast ast::Function,
        index: usize,
        aliases: &TypeBindings<'_>,
        sources: &SourceFiles,
    ) -> Result<Self, String> {
        let mut names = HashSet::new();
        for param in &function.type_parameters {
            if !names.insert(&param.text) {
                return Err(error(
                    sources,
                    param,
                    format!("duplicate type parameter '{}'", param.text),
                ));
            }
        }
        names.clear();
        for param in &function.parameters {
            if !names.insert(&param.name.text) {
                return Err(error(
                    sources,
                    &param.name,
                    format!("duplicate variable '{}'", param.name.text),
                ));
            }
        }
        let parse =
            |ty: &ast::TypeName| Pattern::parse(ty, &function.type_parameters, aliases, sources);
        let parameters = function
            .parameters
            .iter()
            .map(|p| Ok((parse(&p.ty)?, p.by_ref)))
            .collect::<Result<Vec<_>, String>>()?;
        let result = function.result.as_ref().map(parse).transpose()?;
        let rank = parameters
            .iter()
            .filter(|(p, _)| !matches!(p, Pattern::Concrete(_)))
            .count();
        Ok(Self {
            function,
            index,
            rank,
            parameters,
            result,
        })
    }

    pub(super) fn returns_option(&self) -> bool {
        match &self.result {
            Some(Pattern::Concrete(ty)) => ty.option_element().is_some(),
            Some(Pattern::Parameter { layers, .. } | Pattern::Aggregate { layers, .. }) => {
                matches!(layers.first(), Some(Layer::Option))
            }
            None => false,
        }
    }

    pub(super) fn concrete(&self) -> bool {
        self.function.type_parameters.is_empty()
    }

    fn initial_types(&self, explicit: &[Type]) -> Option<Vec<Option<Type>>> {
        let count = self.function.type_parameters.len();
        if explicit.is_empty() {
            Some(vec![None; count])
        } else if explicit.len() == count {
            Some(explicit.iter().cloned().map(Some).collect())
        } else {
            None
        }
    }

    pub(super) fn argument_hints(
        &self,
        known: &[Option<Type>],
        explicit: &[Type],
        expected: Option<Type>,
    ) -> Option<Vec<Option<Type>>> {
        if self.parameters.len() != known.len() {
            return None;
        }
        let mut types = self.initial_types(explicit)?;
        let result_directed = matches!(
            self.function.name.text.as_str(),
            "__read__" | "__unwrap__" | "__coalesce_value__" | "__coalesce_test__"
        );
        if let Some(expected) = expected {
            if let Some(result) = &self.result {
                if !result.infer(expected.clone(), &mut types) {
                    return None;
                }
                if result_directed && result.substitute(&types).is_some_and(|ty| ty != expected) {
                    return None;
                }
            } else if result_directed {
                return None;
            }
        }
        for ((pattern, _), actual) in self.parameters.iter().zip(known) {
            if let Some(ty) = actual.clone()
                && (!pattern.infer(ty.clone(), &mut types)
                    || pattern.substitute(&types) != Some(ty))
            {
                return None;
            }
        }
        Some(
            self.parameters
                .iter()
                .map(|(p, _)| p.substitute(&types))
                .collect(),
        )
    }

    pub(super) fn infer(
        &self,
        values: &[ArgumentType],
        explicit: &[Type],
        expected: Option<Type>,
    ) -> Option<Vec<Type>> {
        if values.len() != self.parameters.len() {
            return None;
        }
        let mut types = self.initial_types(explicit)?;
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            if value.inferable_depth.is_none() && !pattern.infer(value.ty.clone(), &mut types) {
                return None;
            }
        }
        if let (Some(pattern), Some(expected)) = (self.result.as_ref(), expected)
            && !pattern.infer(expected, &mut types)
        {
            return None;
        }
        // Empty literals contribute only their minimum number of Vec layers.
        // Merge all of those bounds before applying the default element type.
        let mut depths: Vec<Option<usize>> = vec![None; types.len()];
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            if let Pattern::Parameter { index, layers } = pattern
                && types[*index].is_none()
            {
                let required = value.ty.vector_depth().saturating_sub(layers.len());
                depths[*index] = Some(required.max(depths[*index].unwrap_or(0)));
            }
        }
        for (ty, depth) in types.iter_mut().zip(depths) {
            if let Some(depth) = depth {
                *ty = Some((0..depth).fold(Type::Int, |t, _| Type::vector_of(t)));
            }
        }
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            let ty = pattern.substitute(&types)?;
            if ty != value.ty
                && !value
                    .inferable_depth
                    .is_some_and(|min| ty.vector_depth() >= min)
            {
                return None;
            }
        }
        types.into_iter().collect()
    }
}
