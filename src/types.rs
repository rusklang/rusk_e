#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Int,
    Char,
    Bool,
    IntVector,
    BoolVector,
    CharVector,
    Str,
}

impl Type {
    pub(crate) fn vector_of(element: Self) -> Option<Self> {
        match element {
            Self::Int => Some(Self::IntVector),
            Self::Bool => Some(Self::BoolVector),
            Self::Char => Some(Self::CharVector),
            _ => None,
        }
    }

    pub(crate) fn is_vector(self) -> bool {
        matches!(self, Self::IntVector | Self::BoolVector | Self::CharVector)
    }

    pub(crate) fn sequence_element(self) -> Option<Self> {
        match self {
            Self::IntVector => Some(Self::Int),
            Self::CharVector => Some(Self::Char),
            Self::BoolVector => Some(Self::Bool),
            Self::Str => Some(Self::Char),
            _ => None,
        }
    }
}
