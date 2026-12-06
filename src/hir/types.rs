use std::{fmt, rc::Rc};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
    Str,
    Vector(Rc<Type>),
    ValueArray(Rc<Type>),
    Option(Rc<Type>),
}

impl Type {
    pub(crate) fn vector_of(element: Self) -> Self {
        Self::Vector(Rc::new(element))
    }
    pub(crate) fn value_array_of(element: Self) -> Self {
        Self::ValueArray(Rc::new(element))
    }
    pub(crate) fn option_of(element: Self) -> Self {
        Self::Option(Rc::new(element))
    }

    pub(crate) fn vector_depth(&self) -> usize {
        match self {
            Self::Vector(child) => 1 + child.vector_depth(),
            _ => 0,
        }
    }
    pub(crate) fn is_vector(&self) -> bool {
        matches!(self, Self::Vector(_))
    }
    pub(crate) fn sequence_element(&self) -> Option<Self> {
        match self {
            Self::Str => Some(Self::Char),
            Self::Vector(child) | Self::ValueArray(child) => Some(child.as_ref().clone()),
            _ => None,
        }
    }
    pub(crate) fn contains_option(&self) -> bool {
        match self {
            Self::Option(_) => true,
            Self::Vector(child) | Self::ValueArray(child) => child.contains_option(),
            _ => false,
        }
    }
    pub(crate) fn supports_io(&self) -> bool {
        match self {
            Self::Option(_) => false,
            Self::ValueArray(t) => **t == Self::Int,
            Self::Vector(t) => t.supports_io(),
            _ => true,
        }
    }
    pub(crate) fn input_depth(&self) -> usize {
        match self {
            Self::Vector(t) | Self::ValueArray(t) => 1 + t.input_depth(),
            _ => 0,
        }
    }
    pub(crate) fn option_element(&self) -> Option<Self> {
        match self {
            Self::Option(child) => Some(child.as_ref().clone()),
            _ => None,
        }
    }
}

impl fmt::Debug for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vector(t) => write!(f, "Vec<{t:?}>"),
            Self::Option(t) => write!(f, "Option<{t:?}>"),
            Self::ValueArray(t) => write!(f, "ValueArray<{t:?}>"),
            Self::Int => f.write_str("Int"),
            Self::Char => f.write_str("Char"),
            Self::Bool => f.write_str("Bool"),
            Self::Str => f.write_str("Str"),
        }
    }
}
