use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Scalar {
    Int,
    Char,
    Bool,
    Str,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
    Str,
    Vector { base: Scalar, depth: usize },
}

impl Type {
    pub(crate) fn vector_of(element: Self) -> Self {
        let base = match element {
            Self::Int => Scalar::Int,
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

    pub(crate) fn vector_depth(self) -> usize {
        match self {
            Self::Vector { depth, .. } => depth,
            _ => 0,
        }
    }

    pub(crate) fn is_vector(self) -> bool {
        matches!(self, Self::Vector { .. })
    }

    pub(crate) fn sequence_element(self) -> Option<Self> {
        match self {
            Self::Vector { base, depth: 1 } => Some(match base {
                Scalar::Int => Self::Int,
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
            Self::Int => f.write_str("Int"),
            Self::Bool => f.write_str("Bool"),
            Self::Char => f.write_str("Char"),
            Self::Str => f.write_str("Str"),
        }
    }
}
