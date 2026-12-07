use super::error;
use crate::hir::types::{Constant, ConstantKind, GenericArgument};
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
    Constant(Constant),
}

impl TypeBinding {
    pub(super) fn ty(&self) -> Option<&Type> {
        match self {
            Self::Declared(ty) | Self::Parameter(ty) => Some(ty),
            Self::RecordTemplate(_) | Self::Constant(_) => None,
        }
    }

    pub(super) fn parameter(&self) -> Option<&Type> {
        match self {
            Self::Parameter(ty) => Some(ty),
            Self::Declared(_) | Self::RecordTemplate(_) | Self::Constant(_) => None,
        }
    }
}

pub(super) fn builtin_type(name: &str) -> Option<Type> {
    match name {
        "Unit" => Some(Type::Unit),
        "Int" => Some(Type::Int),
        "Int128" => Some(Type::Int128),
        "Float" => Some(Type::Float),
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

pub(super) fn resolve_argument(
    arg: &ast::TypeName,
    bindings: &TypeBindings<'_>,
    sources: &SourceFiles,
) -> Result<GenericArgument, String> {
    if let Some(n) = constant(arg, bindings, sources)? {
        return Ok(GenericArgument::Constant(n));
    }
    resolve_type(arg, bindings, sources).map(GenericArgument::Type)
}

fn constant(
    arg: &ast::TypeName,
    bindings: &TypeBindings<'_>,
    sources: &SourceFiles,
) -> Result<Option<Constant>, String> {
    if !arg.arguments.is_empty() {
        return Ok(None);
    }
    if let Some(TypeBinding::Constant(n)) = bindings.get(arg.name.text.as_str()) {
        return Ok(Some(*n));
    }
    if let Ok(b) = arg.name.text.parse::<bool>() {
        return Ok(Some(Constant::Bool(b)));
    }
    if arg
        .name
        .text
        .starts_with(|c: char| c.is_ascii_digit() || c == '-')
    {
        return arg
            .name
            .text
            .parse()
            .map(|n| Some(Constant::Int(n)))
            .map_err(|_| error(sources, &arg.name, "integer argument is out of range"));
    }
    Ok(None)
}

pub(super) fn parameter_kind(
    param: &ast::GenericParameter,
    sources: &SourceFiles,
) -> Result<Option<ConstantKind>, String> {
    match &param.kind {
        None => Ok(None),
        Some(kind) => match kind.text.as_str() {
            "Int" => Ok(Some(ConstantKind::Int)),
            "Bool" => Ok(Some(ConstantKind::Bool)),
            _ => Err(error(
                sources,
                kind,
                "constant parameter requires Int or Bool",
            )),
        },
    }
}

#[derive(Clone)]
pub(in crate::hir) enum ArgumentPattern {
    Type(Pattern),
    Constant(Constant),
    Parameter(usize),
}

impl ArgumentPattern {
    fn substitute(&self, bindings: &[Option<GenericArgument>]) -> Option<GenericArgument> {
        match self {
            Self::Type(p) => p.substitute(bindings).map(GenericArgument::Type),
            Self::Constant(value) => Some(GenericArgument::Constant(*value)),
            Self::Parameter(i) => bindings[*i].clone(),
        }
    }
    fn infer(&self, value: &GenericArgument, bindings: &mut [Option<GenericArgument>]) -> bool {
        match (self, value) {
            (Self::Type(p), GenericArgument::Type(t)) => p.infer(t.clone(), bindings),
            (Self::Constant(a), GenericArgument::Constant(b)) => a == b,
            (Self::Parameter(i), GenericArgument::Constant(_)) => {
                bindings[*i].get_or_insert_with(|| value.clone()) == value
            }
            _ => false,
        }
    }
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
        fields: Vec<ArgumentPattern>,
        layers: Vec<Layer>,
    },
}

impl Pattern {
    pub(super) fn tuple(fields: Vec<Self>) -> Self {
        Self::Aggregate {
            record: None,
            fields: fields.into_iter().map(ArgumentPattern::Type).collect(),
            layers: Vec::new(),
        }
    }

    pub(super) fn optional(mut self) -> Self {
        match &mut self {
            Self::Concrete(ty) => return Self::Concrete(Type::option_of(ty.clone())),
            Self::Parameter { layers, .. } | Self::Aggregate { layers, .. } => {
                layers.insert(0, Layer::Option)
            }
        }
        self
    }

    pub(super) fn parse(
        mut ty: &ast::TypeName,
        params: &[ast::GenericParameter],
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
        if let Some(index) = params.iter().position(|p| p.name.text == ty.name.text) {
            if params[index].kind.is_some() {
                return Err(error(
                    sources,
                    &ty.name,
                    "expected a type, found a constant parameter",
                ));
            }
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
            if ty.arguments.len() != def.parameter_kinds.len() {
                return Err(error(
                    sources,
                    &ty.name,
                    format!(
                        "type '{}' expects {} type arguments",
                        def.name,
                        def.parameter_kinds.len()
                    ),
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
                .enumerate()
                .map(|(index, t)| {
                    if let Some(kind) = record.as_ref().and_then(|r| r.parameter_kinds[index]) {
                        if let Some(i) = params.iter().position(|p| p.name.text == t.name.text) {
                            if parameter_kind(&params[i], sources)? == Some(kind)
                                && t.arguments.is_empty()
                            {
                                return Ok(ArgumentPattern::Parameter(i));
                            }
                        } else if let Some(value) = constant(t, aliases, sources)?
                            && value.kind() == kind
                        {
                            return Ok(ArgumentPattern::Constant(value));
                        }
                        return Err(error(
                            sources,
                            &t.name,
                            match kind {
                                ConstantKind::Int => "expected an integer constant argument",
                                ConstantKind::Bool => "expected a boolean constant argument",
                            },
                        ));
                    }
                    Self::parse(t, params, aliases, sources).map(ArgumentPattern::Type)
                })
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

    pub(in crate::hir) fn substitute(&self, types: &[Option<GenericArgument>]) -> Option<Type> {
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
                    None => {
                        Type::Tuple(items.into_iter().map(|a| a.ty().unwrap().clone()).collect())
                    }
                };
                Some(layers.iter().rev().fold(base, |t, l| l.wrap(t)))
            }
            Self::Parameter { index, layers } => Some(
                layers
                    .iter()
                    .rev()
                    .fold(types[*index].as_ref()?.ty()?.clone(), |t, l| l.wrap(t)),
            ),
        }
    }

    pub(super) fn infer(&self, mut actual: Type, types: &mut [Option<GenericArgument>]) -> bool {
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
                let argument = GenericArgument::Type(actual);
                types[*index].get_or_insert_with(|| argument.clone()) == &argument
            }
            Self::Aggregate { record, fields, .. } => {
                let items = match (record, actual) {
                    (None, Type::Tuple(items)) => return fields.len() == items.len() && fields.iter().zip(items.iter()).all(|(p,t)| matches!(p, ArgumentPattern::Type(p) if p.infer(t.clone(), types))),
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
                        .all(|(p, t)| p.infer(t, types))
            }
            Self::Concrete(_) => unreachable!(),
        }
    }
}

pub(super) struct ArgumentType {
    pub(super) ty: Type,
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

pub(super) enum ArgumentShapeError {
    Arity,
    Unknown(usize),
    Missing(usize),
}

pub(super) struct Declaration<'ast> {
    pub(super) function: &'ast ast::Function,
    pub(super) index: usize,
    pub(super) parameters: Vec<(Pattern, bool)>,
    pub(super) result: Option<Pattern>,
    pub(super) rank: usize,
    kinds: Vec<Option<ConstantKind>>,
}

impl<'ast> Declaration<'ast> {
    pub(super) fn parse(
        function: &'ast ast::Function,
        index: usize,
        aliases: &TypeBindings<'_>,
        sources: &SourceFiles,
    ) -> Result<Self, String> {
        let mut names = HashSet::new();
        let mut kinds = Vec::new();
        for param in &function.type_parameters {
            kinds.push(parameter_kind(param, sources)?);
            if !names.insert(&param.name.text) {
                return Err(error(
                    sources,
                    &param.name,
                    format!("duplicate type parameter '{}'", param.name.text),
                ));
            }
        }
        names.clear();
        for param in &function.parameters {
            if function
                .type_parameters
                .iter()
                .any(|p| p.kind.is_some() && p.name.text == param.name.text)
            {
                return Err(error(
                    sources,
                    &param.name,
                    "parameter conflicts with a constant parameter",
                ));
            }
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
            kinds,
            parameters,
            result,
        })
    }

    pub(super) fn argument_order(
        &self,
        count: usize,
        keywords: &[ast::Lexeme],
    ) -> Result<Vec<usize>, ArgumentShapeError> {
        let params = &self.function.parameters;
        let positional = params.iter().take_while(|p| !p.named).count();
        if count.checked_sub(keywords.len()) != Some(positional) {
            return Err(ArgumentShapeError::Arity);
        }
        let mut order: Vec<_> = (0..positional).collect();
        for (i, keyword) in keywords.iter().enumerate() {
            let index = params[positional..]
                .iter()
                .position(|param| param.name.text == keyword.text)
                .ok_or(ArgumentShapeError::Unknown(i))?;
            order.push(positional + index);
        }
        for (i, p) in params.iter().enumerate().skip(positional) {
            if p.default.is_none() && !order[positional..].contains(&i) {
                return Err(ArgumentShapeError::Missing(i));
            }
        }
        Ok(order)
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

    pub(super) fn accepts_explicit(&self, explicit: &[GenericArgument]) -> bool {
        self.kinds.len() == explicit.len()
            && self
                .kinds
                .iter()
                .zip(explicit)
                .all(|(kind, arg)| *kind == arg.constant_kind())
    }
    fn initial_types(&self, explicit: &[GenericArgument]) -> Option<Vec<Option<GenericArgument>>> {
        let count = self.function.type_parameters.len();
        if explicit.is_empty() {
            Some(vec![None; count])
        } else if self.accepts_explicit(explicit) {
            Some(explicit.iter().cloned().map(Some).collect())
        } else {
            None
        }
    }

    pub(super) fn argument_hints(
        &self,
        known: &[Option<Type>],
        keywords: &[ast::Lexeme],
        explicit: &[GenericArgument],
        expected: Option<Type>,
    ) -> Option<Vec<Option<Type>>> {
        let order = self.argument_order(known.len(), keywords).ok()?;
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
        for (&i, actual) in order.iter().zip(known) {
            let pattern = &self.parameters[i].0;
            if let Some(ty) = actual.clone()
                && (!pattern.infer(ty.clone(), &mut types)
                    || pattern.substitute(&types) != Some(ty))
            {
                return None;
            }
        }
        Some(
            order
                .iter()
                .map(|&i| self.parameters[i].0.substitute(&types))
                .collect(),
        )
    }

    pub(super) fn infer(
        &self,
        values: &[ArgumentType],
        order: &[usize],
        explicit: &[GenericArgument],
        expected: Option<Type>,
    ) -> Option<Vec<GenericArgument>> {
        debug_assert_eq!(values.len(), order.len());
        let mut types = self.initial_types(explicit)?;
        for (&i, value) in order.iter().zip(values) {
            let pattern = &self.parameters[i].0;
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
        for (&i, value) in order.iter().zip(values) {
            let pattern = &self.parameters[i].0;
            if let Pattern::Parameter { index, layers } = pattern
                && types[*index].is_none()
            {
                let required = value.ty.vector_depth().saturating_sub(layers.len());
                depths[*index] = Some(required.max(depths[*index].unwrap_or(0)));
            }
        }
        for (ty, depth) in types.iter_mut().zip(depths) {
            if let Some(depth) = depth {
                *ty = Some(GenericArgument::Type(
                    (0..depth).fold(Type::Int, |t, _| Type::vector_of(t)),
                ));
            }
        }
        for (&i, value) in order.iter().zip(values) {
            let pattern = &self.parameters[i].0;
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
