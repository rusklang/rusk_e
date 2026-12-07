use crate::source::Position;
pub(crate) use crate::syntax::ast::{ComparisonOp, OutputMode};
use crate::types::BitCount;

pub(crate) struct Program {
    pub(super) records: Vec<super::lower::RecordFields>,
    pub(crate) interactive: bool,
    pub(crate) locals: Vec<Type>,
    pub(crate) statements: Vec<Statement>,
    pub(crate) functions: Vec<Function>,
}

pub(crate) struct Function {
    pub(crate) track_caller: bool,
    pub(crate) locals: Vec<Type>,
    pub(crate) ref_parameters: Vec<bool>,
    pub(crate) result: Option<Type>,
    pub(crate) statements: Vec<Statement>,
}

#[derive(Clone, Copy)]
pub(crate) struct FunctionId(pub(crate) usize);

pub(crate) use super::types::Type;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LocalId(pub(crate) usize);

pub(crate) struct Match<T> {
    pub(crate) subject: Box<Value>,
    pub(crate) arms: Vec<MatchArm<T>>,
}

pub(crate) struct MatchArm<T> {
    pub(crate) pattern: Pattern,
    pub(crate) guard: Option<Value>,
    pub(crate) body: T,
}

#[derive(Clone, Copy)]
pub(crate) enum ComparisonResult {
    Predicate,
    NegatedPredicate,
    Ordering(ComparisonOp),
}

#[derive(Clone, Copy)]
pub(crate) enum Relation {
    Native(ComparisonOp),
    Hook {
        position: Position,
        function: FunctionId,
        references: [Option<LocalId>; 2],
        result: ComparisonResult,
    },
}

impl Relation {
    pub(crate) fn may_write(self, local: LocalId) -> bool {
        matches!(self, Self::Hook { references, .. } if references.contains(&Some(local)))
    }
}

pub(crate) struct OutputValue {
    pub(crate) value: Value,
    pub(crate) writer: Option<(FunctionId, bool, Position)>,
}

pub(crate) enum Projection {
    Index(Position, Value),
    Field { index: usize, ty: Type },
}

pub(crate) struct SequenceTarget {
    pub(crate) root: LocalId,
    pub(crate) path: Vec<Projection>,
    pub(crate) ty: Type,
}

pub(crate) enum Reader {
    Token,
    Float(FunctionId),
    Function(FunctionId),
    Tuple(Vec<(Type, Reader)>),
}

#[derive(Clone, Copy)]
pub(crate) enum IndexUpdate {
    Builtin(IntegerOp, Position),
    // Save the element before evaluating an overloaded operator and its RHS.
    Capture(LocalId),
}

pub(crate) enum Statement {
    Match(Match<Vec<Statement>>),
    Assign {
        destination: LocalId,
        value: Value,
    },
    Update {
        destination: LocalId,
        op: IntegerOp,
        position: Position,
        value: Value,
    },
    SetElement {
        vector: SequenceTarget,
        index: Value,
        value: Value,
        position: Position,
    },
    SetIndex {
        result: Option<LocalId>,
        vector: LocalId,
        indices: Vec<Projection>,
        compound: Option<IndexUpdate>,
        value: Value,
    },
    Write(Vec<OutputValue>, OutputMode),
    Return(Option<Value>),
    Call(Call),
    Discard(Value),
    Assert(Value, Position, String),
    Push {
        vector: SequenceTarget,
        value: Value,
        position: Position,
    },
    ReadScalar {
        reader: Reader,
        destination: LocalId,
        position: Position,
    },
    ReadVector {
        reader: Reader,
        destination: LocalId,
        lengths: Vec<Value>,
        position: Position,
    },
    While {
        test_after_body: bool,
        condition: Value,
        body: Vec<Statement>,
        else_block: Vec<Statement>,
    },
    For {
        destination: LocalId,
        source: ForSource,
        body: Vec<Statement>,
        else_block: Vec<Statement>,
    },
    // Number of intervening loop bodies between the jump and its destination.
    Break(usize),
    Continue(usize),
    If {
        condition: Value,
        then_block: Vec<Statement>,
        else_block: Vec<Statement>,
    },
}

pub(crate) enum ForSource {
    Range {
        start: Value,
        end: Value,
        step: Option<(Box<Value>, Position)>,
        reverse: bool,
    },
    Sequence(Value),
}

pub(crate) struct Call {
    pub(crate) position: Position,
    pub(crate) receiver: Option<Box<Value>>,
    pub(crate) function: FunctionId,
    pub(crate) arguments: Vec<Argument>,
}

impl Call {
    pub(crate) fn may_write(&self, local: LocalId) -> bool {
        self.receiver.as_ref().is_some_and(|v| v.may_write(local))
            || self.arguments.iter().any(|a| a.may_write(local))
    }
}

pub(crate) enum Argument {
    Value(Value),
    Ref(LocalId),
    FieldRef {
        root: LocalId,
        index: usize,
        ty: Type,
    },
}

pub(crate) enum Pattern {
    Variant {
        index: usize,
        element: Type,
        inner: Box<Pattern>,
    },
    Fields(Vec<(Type, Pattern)>),
    Or(Vec<Pattern>),
    Bind(LocalId),
    Wildcard,
    Literal(Box<Value>),
    Some(Box<Pattern>),
    None,
}

impl Pattern {
    pub(super) fn binds(&self, local: LocalId) -> bool {
        match self {
            Self::Bind(id) => *id == local,
            Self::Fields(items) => items.iter().any(|(_, item)| item.binds(local)),
            Self::Or(items) => items.iter().any(|item| item.binds(local)),
            Self::Some(inner) | Self::Variant { inner, .. } => inner.binds(local),
            _ => false,
        }
    }
}

pub(crate) enum Value {
    Unit,
    // A block that transfers control can occupy any expression position.
    Unreachable(Type),
    Block {
        statements: Vec<Statement>,
        tail: Box<Value>,
    },
    Function(std::rc::Rc<super::types::FunctionFamily>),
    Match {
        branches: Match<Value>,
        result: Type,
    },
    Optional {
        element: Type,
        value: Option<Box<Value>>,
        position: Position,
    },
    Unwrap {
        element: Type,
        option: Box<Value>,
        position: Position,
    },
    WithLocal {
        local: LocalId,
        value: Box<Value>,
        body: Box<Value>,
    },
    Matches {
        subject: Box<Value>,
        pattern: Pattern,
    },
    TryRead {
        reader: Reader,
        element: Type,
        position: Position,
    },
    Read {
        ty: Type,
        reader: Reader,
        position: Position,
    },
    ReadLine(Position),
    Record {
        ty: Type,
        fields: Vec<(usize, Value)>,
    },
    Field {
        receiver: Box<Value>,
        index: usize,
        ty: Type,
    },
    Variant {
        kind: std::rc::Rc<super::types::EnumType>,
        index: usize,
    },
    Int(i64),
    Int128(i128),
    Float(f64),
    Str {
        bytes: Vec<u8>,
        position: Position,
    },
    Char(u8),
    Bool(bool),
    Local(LocalId),
    Vector {
        inferable: bool,
        ty: Type,
        position: Position,
        elements: Vec<Value>,
    },
    RepeatVector {
        ty: Type,
        position: Position,
        value: Box<Value>,
        length: Box<Value>,
    },
    Index {
        position: Position,
        vector: Box<Value>,
        index: Box<Value>,
        element: Type,
    },
    Length(Box<Value>),
    CountBits(BitCount, Box<Value>),
    FloatBits {
        value: Box<Value>,
        result: Type,
    },
    Contains {
        sequence: Box<Value>,
        needle: Box<Value>,
    },
    Convert {
        value: Box<Value>,
        result: Type,
        position: Position,
    },
    Pop {
        vector: SequenceTarget,
        position: Position,
    },
    If {
        condition: Box<Value>,
        then_value: Box<Value>,
        else_value: Box<Value>,
        result: Type,
    },
    Call {
        call: Call,
        result: Type,
    },
    Binary {
        result: Type,
        op: IntegerOp,
        position: Position,
        left: Box<Value>,
        right: Box<Value>,
    },
    Compare {
        op: Relation,
        left: Box<Value>,
        right: Box<Value>,
        rest: Vec<(Relation, Value)>,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum IntegerOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    Power,
    Minimum,
    Maximum,
}

impl IntegerOp {
    pub(super) fn hook(self) -> &'static str {
        match self {
            Self::Add => "__add__",
            Self::Subtract => "__sub__",
            Self::Multiply => "__mul__",
            Self::Divide => "__div__",
            Self::Remainder => "__mod__",
            Self::Power => "__pow__",
            Self::BitAnd => "__bitand__",
            Self::BitOr => "__bitor__",
            Self::BitXor => "__bitxor__",
            Self::ShiftLeft => "__shl__",
            Self::ShiftRight => "__shr__",
            Self::Minimum => "__min__",
            Self::Maximum => "__max__",
        }
    }

    pub(super) fn result(self, left: Type, right: Type, ordering: &Type) -> Option<Type> {
        match (self, left, right) {
            (Self::Minimum | Self::Maximum, a, b) if a == b && a.supports_order(ordering) => {
                Some(a)
            }
            (Self::Add, a, b) if a == b && a.sequence_element().is_some() => Some(a),
            (
                Self::Add
                | Self::Subtract
                | Self::Multiply
                | Self::Divide
                | Self::Remainder
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor,
                Type::Int128,
                Type::Int128,
            ) => Some(Type::Int128),
            (Self::ShiftLeft | Self::ShiftRight | Self::Power, Type::Int128, Type::Int) => {
                Some(Type::Int128)
            }
            (
                Self::Add | Self::Subtract | Self::Multiply | Self::Divide | Self::Power,
                Type::Float,
                Type::Float,
            ) => Some(Type::Float),
            (_, Type::Int, Type::Int) => Some(Type::Int),
            (Self::Add | Self::Subtract, Type::Char, Type::Int) => Some(Type::Char),
            (Self::Subtract, Type::Char, Type::Char) => Some(Type::Int),
            _ => None,
        }
    }
}

impl Value {
    pub(super) fn after(statement: Statement) -> Self {
        Self::Block {
            statements: vec![statement],
            tail: Box::new(Self::Unit),
        }
    }

    // An unconstrained [] defaults to Vec<Int>. Branches and concatenation can
    // carry that default until a surrounding declaration or operand supplies a type.
    pub(super) fn needs_vector_type(&self) -> bool {
        match self {
            Self::Unreachable(_) => true,
            Self::Block { tail, .. } => tail.needs_vector_type(),
            Self::Vector {
                elements,
                inferable,
                ..
            } => *inferable && elements.iter().all(Self::needs_vector_type),
            Self::Match { branches, .. } => {
                branches.arms.iter().all(|arm| arm.body.needs_vector_type())
            }
            Self::RepeatVector { value, .. } => value.needs_vector_type(),
            Self::If {
                then_value,
                else_value,
                ..
            } => then_value.needs_vector_type() && else_value.needs_vector_type(),
            Self::Binary {
                op: IntegerOp::Add | IntegerOp::Minimum | IntegerOp::Maximum,
                left,
                right,
                ..
            } => left.needs_vector_type() && right.needs_vector_type(),
            _ => false,
        }
    }

    pub(super) fn accepts_vector_hint(&self, expected: Type) -> bool {
        self.needs_vector_type() && expected.vector_depth() >= self.minimum_vector_depth()
    }

    pub(super) fn infer_vector_type(&mut self, expected: Type) {
        if self.accepts_vector_hint(expected.clone()) {
            self.apply_vector_type(expected);
        }
    }

    // Empty literals may gain layers from context but each explicit pair of
    // brackets still requires its own Vec layer.
    pub(super) fn minimum_vector_depth(&self) -> usize {
        match self {
            Self::Block { tail, .. } => tail.minimum_vector_depth(),
            Self::Vector { elements, .. } => {
                1 + elements
                    .iter()
                    .map(Self::minimum_vector_depth)
                    .max()
                    .unwrap_or(0)
            }
            Self::Match { branches, .. } => branches
                .arms
                .iter()
                .map(|arm| arm.body.minimum_vector_depth())
                .max()
                .unwrap_or(0),
            Self::RepeatVector { value, .. } => 1 + value.minimum_vector_depth(),
            Self::If {
                then_value,
                else_value,
                ..
            }
            | Self::Binary {
                left: then_value,
                right: else_value,
                ..
            } => then_value
                .minimum_vector_depth()
                .max(else_value.minimum_vector_depth()),
            _ => 0,
        }
    }

    fn apply_vector_type(&mut self, expected: Type) {
        match self {
            Self::Unreachable(ty) => *ty = expected,
            Self::Block { tail, .. } => tail.apply_vector_type(expected),
            Self::Match { branches, result } => {
                *result = expected.clone();
                for arm in &mut branches.arms {
                    arm.body.apply_vector_type(expected.clone());
                }
            }
            Self::Vector { ty, elements, .. } => {
                *ty = expected.clone();
                for value in elements {
                    value.apply_vector_type(expected.sequence_element().unwrap());
                }
            }
            Self::RepeatVector { ty, value, .. } => {
                *ty = expected.clone();
                value.apply_vector_type(expected.sequence_element().unwrap());
            }
            Self::If {
                result,
                then_value,
                else_value,
                ..
            }
            | Self::Binary {
                result,
                left: then_value,
                right: else_value,
                ..
            } => {
                *result = expected.clone();
                then_value.apply_vector_type(expected.clone());
                else_value.apply_vector_type(expected);
            }
            _ => unreachable!("expected inferred vector"),
        }
    }

    pub(crate) fn may_write(&self, local: LocalId) -> bool {
        match self {
            Self::Block { statements, tail } => {
                super::borrowing::writes(statements, local) || tail.may_write(local)
            }
            Self::Unit | Self::Unreachable(_) => false,
            Self::Call { call, .. } => call.may_write(local),
            Self::Compare {
                op,
                left,
                right,
                rest,
            } => {
                op.may_write(local)
                    || left.may_write(local)
                    || right.may_write(local)
                    || rest
                        .iter()
                        .any(|(op, value)| op.may_write(local) || value.may_write(local))
            }
            Self::Contains {
                sequence: left,
                needle: right,
            }
            | Self::Binary { left, right, .. } => left.may_write(local) || right.may_write(local),
            Self::If {
                condition,
                then_value,
                else_value,
                ..
            } => {
                condition.may_write(local)
                    || then_value.may_write(local)
                    || else_value.may_write(local)
            }
            Self::Record { fields, .. } => fields.iter().any(|(_, value)| value.may_write(local)),
            Self::Field { receiver, .. } => receiver.may_write(local),
            Self::Index { vector, index, .. } => vector.may_write(local) || index.may_write(local),
            Self::RepeatVector { value, length, .. } => {
                value.may_write(local) || length.may_write(local)
            }
            Self::Length(value)
            | Self::CountBits(_, value)
            | Self::FloatBits { value, .. }
            | Self::Convert { value, .. } => value.may_write(local),
            Self::Pop { vector, .. } => {
                vector.root == local
                    || vector
                        .path
                        .iter()
                        .any(|p| matches!(p,Projection::Index(_,value) if value.may_write(local)))
            }
            Self::Vector { elements, .. } => elements.iter().any(|value| value.may_write(local)),
            Self::Optional { value, .. } => value.as_ref().is_some_and(|v| v.may_write(local)),
            Self::Unwrap { option, .. } => option.may_write(local),
            Self::WithLocal { value, body, .. } => value.may_write(local) || body.may_write(local),
            Self::Match { branches, .. } => {
                branches.subject.may_write(local)
                    || branches.arms.iter().any(|arm| {
                        arm.pattern.binds(local)
                            || arm.guard.as_ref().is_some_and(|g| g.may_write(local))
                            || arm.body.may_write(local)
                    })
            }
            Self::Matches { subject, pattern } => pattern.binds(local) || subject.may_write(local),
            Self::Read { .. }
            | Self::TryRead { .. }
            | Self::ReadLine(_)
            | Self::Function(_)
            | Self::Variant { .. }
            | Self::Local(_)
            | Self::Float(_)
            | Self::Int128(_)
            | Self::Int(_)
            | Self::Char(_)
            | Self::Bool(_)
            | Self::Str { .. } => false,
        }
    }

    pub(super) fn ty(&self, locals: &[Type]) -> Type {
        match self {
            Self::Block { tail, .. } => tail.ty(locals),
            Self::Unit => Type::Unit,
            Self::Unreachable(ty) => ty.clone(),
            Self::Binary { result, .. }
            | Self::FloatBits { result, .. }
            | Self::Convert { result, .. } => result.clone(),
            Self::Optional { element, .. } | Self::TryRead { element, .. } => {
                Type::option_of(element.clone())
            }
            Self::Unwrap { element, .. } => element.clone(),
            Self::WithLocal { body, .. } => body.ty(locals),
            Self::Record { ty, .. } | Self::Field { ty, .. } => ty.clone(),
            Self::Function(family) => Type::Function(family.clone()),
            Self::Variant { kind, .. } => Type::Enum(kind.clone()),
            Self::Int128(_) => Type::Int128,
            Self::Float(_) => Type::Float,
            Self::Int(_) | Self::Length(_) | Self::CountBits(_, _) => Type::Int,
            Self::Pop { vector, .. } => vector
                .ty
                .sequence_element()
                .expect("pop target must be a vector"),
            Self::Vector { ty, .. } | Self::RepeatVector { ty, .. } => ty.clone(),
            Self::Char(_) => Type::Char,
            Self::Read { ty, .. } => ty.clone(),
            Self::ReadLine(_) | Self::Str { .. } => Type::Str,
            Self::Index { element, .. } => element.clone(),
            Self::Matches { .. } | Self::Bool(_) | Self::Compare { .. } | Self::Contains { .. } => {
                Type::Bool
            }
            Self::Local(LocalId(index)) => locals[*index].clone(),
            Self::Call { result, .. } | Self::If { result, .. } | Self::Match { result, .. } => {
                result.clone()
            }
        }
    }
}
