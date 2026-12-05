use super::error;
use crate::{
    hir::{Type, Value},
    source::SourceFiles,
    syntax::ast,
};
use std::collections::{HashMap, HashSet};

pub(super) type TypeBindings<'a> = HashMap<&'a str, Type>;

fn builtin_type(name: &str) -> Option<Type> {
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
        return Ok(Type::vector_of(resolve_type(element, bindings, sources)?));
    }
    bindings
        .get(ty.name.text.as_str())
        .copied()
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
pub(super) enum Pattern {
    Concrete(Type),
    Parameter { index: usize, depth: usize },
}

impl Pattern {
    fn parse(
        mut ty: &ast::TypeName,
        params: &[ast::Lexeme],
        sources: &SourceFiles,
    ) -> Result<Self, String> {
        let mut depth = 0;
        while let Some(inner) = &ty.argument {
            depth += 1;
            ty = inner;
        }
        if let Some(index) = params.iter().position(|p| p.text == ty.name.text) {
            return Ok(Self::Parameter { index, depth });
        }
        let base = builtin_type(&ty.name.text).ok_or_else(|| {
            error(
                sources,
                &ty.name,
                format!("unknown type '{}'", ty.name.text),
            )
        })?;
        Ok(Self::Concrete(
            (0..depth).fold(base, |ty, _| Type::vector_of(ty)),
        ))
    }

    pub(super) fn substitute(&self, types: &[Option<Type>]) -> Option<Type> {
        match *self {
            Self::Concrete(ty) => Some(ty),
            Self::Parameter { index, depth } => {
                Some((0..depth).fold(types[index]?, |ty, _| Type::vector_of(ty)))
            }
        }
    }

    fn infer(self, mut actual: Type, types: &mut [Option<Type>]) -> bool {
        let Self::Parameter { index, depth } = self else {
            return true;
        };
        for _ in 0..depth {
            if !actual.is_vector() {
                return false;
            }
            actual = actual.sequence_element().unwrap();
        }
        *types[index].get_or_insert(actual) == actual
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
        let parse = |ty: &ast::TypeName| Pattern::parse(ty, &function.type_parameters, sources);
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
            Some(explicit.iter().copied().map(Some).collect())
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
        if let (Some(result), Some(expected)) = (self.result, expected)
            && !result.infer(expected, &mut types)
        {
            return None;
        }
        for ((pattern, _), actual) in self.parameters.iter().zip(known) {
            if let Some(ty) = *actual
                && (!pattern.infer(ty, &mut types) || pattern.substitute(&types) != Some(ty))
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
        values: &[Value],
        locals: &[Type],
        explicit: &[Type],
        expected: Option<Type>,
    ) -> Option<Vec<Type>> {
        if values.len() != self.parameters.len() {
            return None;
        }
        let mut types = self.initial_types(explicit)?;
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            if !value.needs_vector_type() && !pattern.infer(value.ty(locals), &mut types) {
                return None;
            }
        }
        if let (Some(pattern @ Pattern::Parameter { .. }), Some(expected)) = (self.result, expected)
            && !pattern.infer(expected, &mut types)
        {
            return None;
        }
        // Empty literals contribute only their minimum number of Vec layers.
        // Merge all of those bounds before applying the default element type.
        let mut depths: Vec<Option<usize>> = vec![None; types.len()];
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            if let Pattern::Parameter { index, depth } = *pattern
                && types[index].is_none()
            {
                let required = value.ty(locals).vector_depth().saturating_sub(depth);
                depths[index] = Some(required.max(depths[index].unwrap_or(0)));
            }
        }
        for (ty, depth) in types.iter_mut().zip(depths) {
            if let Some(depth) = depth {
                *ty = Some((0..depth).fold(Type::Int, |t, _| Type::vector_of(t)));
            }
        }
        for ((pattern, _), value) in self.parameters.iter().zip(values) {
            let ty = pattern.substitute(&types)?;
            if ty != value.ty(locals) && !value.accepts_vector_hint(ty) {
                return None;
            }
        }
        types.into_iter().collect()
    }
}
