use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RecordAccess {
    Public,
    Private,
    Immutable,
}

#[derive(Clone, Copy)]
pub(crate) enum BitCount {
    Ones,
    TrailingZeros,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Scalar {
    Int,
    Int128,
    Float,
    Char,
    Bool,
    Str,
    Record(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Type {
    Int,
    Int128,
    Float,
    Char,
    Bool,
    Str,
    Record(usize),
    Vector { base: Scalar, depth: usize },
}

impl Type {
    pub(crate) fn vector_of(element: Self) -> Self {
        let base = match element {
            Self::Record(id) => Scalar::Record(id),
            Self::Int => Scalar::Int,
            Self::Int128 => Scalar::Int128,
            Self::Float => Scalar::Float,
            Self::Char => Scalar::Char,
            Self::Bool => Scalar::Bool,
            Self::Str => Scalar::Str,
            Self::Vector { base, depth } => {
                return Self::Vector {
                    base,
                    depth: depth + 1,
                };
            }
        };
        Self::Vector { base, depth: 1 }
    }

    pub(crate) fn owned(self) -> bool {
        matches!(self, Self::Record(_) | Self::Str | Self::Vector { .. })
    }
    pub(crate) fn record_leaf(self) -> Option<(usize, usize)> {
        match self {
            Self::Record(id) => Some((id, 0)),
            Self::Vector {
                base: Scalar::Record(id),
                depth,
            } => Some((id, depth)),
            _ => None,
        }
    }

    pub(crate) fn sequence_element(self) -> Option<Self> {
        match self {
            Self::Vector { base, depth: 1 } => Some(match base {
                Scalar::Record(id) => Self::Record(id),
                Scalar::Int => Self::Int,
                Scalar::Int128 => Self::Int128,
                Scalar::Float => Self::Float,
                Scalar::Char => Self::Char,
                Scalar::Bool => Self::Bool,
                Scalar::Str => Self::Str,
            }),
            Self::Vector { base, depth } => Some(Self::Vector {
                base,
                depth: depth - 1,
            }),
            Self::Str => Some(Self::Char),
            _ => None,
        }
    }
}

impl fmt::Debug for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vector { base, depth } => {
                for _ in 0..*depth {
                    f.write_str("Vec<")?;
                }
                write!(f, "{base:?}")?;
                for _ in 0..*depth {
                    f.write_str(">")?;
                }
                Ok(())
            }
            Self::Record(id) => write!(f, "record{id}"),
            Self::Int => f.write_str("Int"),
            Self::Int128 => f.write_str("Int128"),
            Self::Float => f.write_str("Float"),
            Self::Bool => f.write_str("Bool"),
            Self::Char => f.write_str("Char"),
            Self::Str => f.write_str("Str"),
        }
    }
}
