use super::error;
use crate::{
    hir::{Type, Value},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

pub(super) type TypeBindings<'a> = HashMap<&'a str, TypeBinding>;

#[derive(Clone)]
pub(super) enum TypeBinding {
    Declared(Type),
    Parameter(Type),
}

impl TypeBinding {
    pub(super) fn ty(&self) -> &Type {
        match self {
            Self::Declared(ty) | Self::Parameter(ty) => ty,
        }
    }

    pub(super) fn parameter(&self) -> Option<&Type> {
        match self {
            Self::Parameter(ty) => Some(ty),
            Self::Declared(_) => None,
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
    if let Some(element) = &ty.argument {
        let item = resolve_type(element, bindings, sources)?;
        return Ok(Layer::of(&ty.name, sources)?.wrap(item));
    }
    bindings
        .get(ty.name.text.as_str())
        .map(TypeBinding::ty)
        .cloned()
        .or_else(|| builtin_type(&ty.name.text))
        .ok_or_else(|| {
            error(
                sources,
                &ty.name,
                format!("unknown type '{}'", ty.name.text),
            )
        })
}

#[derive(Clone, Copy)]
pub(super) enum Layer {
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
pub(super) enum Pattern {
    Concrete(Type),
    Parameter { index: usize, layers: Vec<Layer> },
}

impl Pattern {
    fn parse(
        mut ty: &ast::TypeName,
        params: &[ast::Lexeme],
        aliases: &TypeBindings<'_>,
        sources: &SourceFiles,
    ) -> Result<Self, String> {
        let mut layers = Vec::new();
        while let Some(inner) = &ty.argument {
            layers.push(Layer::of(&ty.name, sources)?);
            ty = inner;
        }
        if let Some(index) = params.iter().position(|p| p.text == ty.name.text) {
            return Ok(Self::Parameter { index, layers });
        }
        let base = aliases
            .get(ty.name.text.as_str())
            .map(TypeBinding::ty)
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

    pub(super) fn substitute(&self, types: &[Option<Type>]) -> Option<Type> {
        match self {
            Self::Concrete(ty) => Some(ty.clone()),
            Self::Parameter { index, layers } => Some(
                layers
                    .iter()
                    .rev()
                    .fold(types[*index].clone()?, |t, l| l.wrap(t)),
            ),
        }
    }

    fn infer(&self, mut actual: Type, types: &mut [Option<Type>]) -> bool {
        let Self::Parameter { index, layers } = self else {
            return true;
        };
        for layer in layers {
            let Some(inner) = layer.inner(actual) else {
                return false;
            };
            actual = inner;
        }
        types[*index].get_or_insert_with(|| actual.clone()) == &actual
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
            .filter(|(p, _)| matches!(p, Pattern::Parameter { .. }))
            .count();
        Ok(Self {
            function,
            index,
            rank,
            parameters,
            result,
        })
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
        if let (Some(result), Some(expected)) = (self.result.as_ref(), expected)
            && !result.infer(expected, &mut types)
        {
            return None;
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
        if let (Some(pattern @ Pattern::Parameter { .. }), Some(expected)) =
            (self.result.as_ref(), expected)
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
