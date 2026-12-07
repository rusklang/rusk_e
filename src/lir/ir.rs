use crate::source::Position;
use crate::types::BitCount;

pub(crate) use crate::types::Type;

#[derive(Clone, Copy)]
pub(crate) struct LocalId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) struct BlockId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) struct FunctionId(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) enum Operand {
    Int(i64),
    Int128(i128),
    Float(f64),
    Char(u8),
    Bool(bool),
    Local(LocalId),
}

impl Operand {
    pub(crate) fn integer(ty: Type, n: i64) -> Self {
        match ty {
            Type::Int => Self::Int(n),
            Type::Int128 => Self::Int128(i128::from(n)),
            _ => unreachable!("expected signed integer type"),
        }
    }

    pub(crate) fn ty(self, locals: &[Type]) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Int128(_) => Type::Int128,
            Self::Float(_) => Type::Float,
            Self::Char(_) => Type::Char,
            Self::Bool(_) => Type::Bool,
            Self::Local(LocalId(index)) => locals[index],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CharOperand {
    Constant(u8),
    Local(LocalId),
}

// Add and subtract wrap. Division, remainder and shifts assume valid operands.
#[derive(Clone, Copy)]
pub(crate) enum BinaryOp {
    FloatAdd,
    FloatSub,
    FloatMul,
    FloatDiv,
    FloatPower,
    Add,
    Sub,
    UnsignedDiv,
    UnsignedRem,
    SignedDiv,
    SignedRem,
    LessThan,
    LessEqual,
    GreaterThan,
    GreaterEqual,
    UnsignedGreaterEqual,
    Equal,
    NotEqual,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ArithmeticShiftRight,
    BoolAnd,
    BoolOr,
}

#[derive(Clone, Copy)]
pub(crate) enum CheckedOp {
    Add,
    Subtract,
    Multiply,
}

#[derive(Clone, Copy)]
pub(crate) enum CallArgument {
    // A vector value transfers an owned temporary to the callee.
    Value(Operand),
    Ref(LocalId),
    FieldRef {
        root: LocalId,
        index: usize,
        ty: Type,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum PathStep {
    Index(Operand),
    Field { index: usize, ty: Type },
}

#[derive(Clone)]
pub(crate) struct SequencePath {
    pub(crate) root: Operand,
    pub(crate) indices: Vec<PathStep>,
}

impl From<Operand> for SequencePath {
    fn from(root: Operand) -> Self {
        Self {
            root,
            indices: Vec::new(),
        }
    }
}

impl SequencePath {
    pub(crate) fn ty(&self, locals: &[Type]) -> Type {
        self.indices
            .iter()
            .fold(self.root.ty(locals), |ty, step| match step {
                PathStep::Index(_) => ty.sequence_element().expect("indexed sequence"),
                PathStep::Field { ty, .. } => *ty,
            })
    }
}

pub(crate) enum Operation {
    Record {
        destination: LocalId,
        fields: Vec<Operand>,
    },
    FieldLoad {
        destination: LocalId,
        record: SequencePath,
        index: usize,
    },
    FieldStore {
        record: SequencePath,
        index: usize,
        value: Operand,
    },
    Assign {
        destination: LocalId,
        value: Operand,
    },
    Binary {
        destination: LocalId,
        op: BinaryOp,
        left: Operand,
        right: Operand,
    },
    CheckedBinary {
        destination: LocalId,
        overflow: LocalId,
        op: CheckedOp,
        left: Operand,
        right: Operand,
    },
    CountBits {
        destination: LocalId,
        op: BitCount,
        value: Operand,
    },
    ZeroExtendToInt {
        destination: LocalId,
        value: Operand,
    },
    BitCast {
        destination: LocalId,
        value: Operand,
    },
    NumericCast {
        destination: LocalId,
        value: Operand,
    },
    TruncateToChar {
        destination: LocalId,
        value: Operand,
    },
    Call {
        position: Option<Position>,
        destination: Option<LocalId>,
        function: FunctionId,
        arguments: Vec<CallArgument>,
    },
    Select {
        destination: LocalId,
        condition: Operand,
        if_true: Operand,
        if_false: Operand,
    },
    VectorAllocate {
        destination: LocalId,
        length: Operand,
        failed: LocalId,
    },
    VectorPush {
        vector: SequencePath,
        value: Operand,
        failed: LocalId,
    },
    VectorSetLength {
        vector: SequencePath,
        length: Operand,
    },
    VectorLength {
        destination: LocalId,
        vector: SequencePath,
    },
    VectorLoad {
        destination: LocalId,
        vector: SequencePath,
        index: Operand,
    },
    VectorStore {
        vector: SequencePath,
        index: Operand,
        value: Operand,
    },
    Write(CharOperand),
    FlushOutput,
    HasToken {
        destination: LocalId,
    },
    ReadNonspaceByte {
        destination: LocalId,
    },
    ReadStr {
        line: bool,
        destination: LocalId,
        status: LocalId,
    },
    ReadInt {
        destination: LocalId,
        status: LocalId,
    },
}

pub(crate) enum RuntimeError {
    AssertionFailed(Position, String),
    AbsentOption(Position),
    InvalidRangeStep(Position),
    IntegerOverflow(Position),
    Int128Overflow(Position),
    FloatConversion(Position, Type),
    InvalidInt128(Position),
    Int128OutOfRange(Position),
    CharacterOutOfRange(Position),
    InvalidStringToChar(Position),
    DivisionByZero(Position),
    NegativeExponent(Position),
    UnexpectedEof(Position),
    InvalidIntegerInput(Position),
    InvalidIntegerConversion(Position),
    InvalidOrOutOfRangeConversion(Position),
    InvalidStringInput(Position),
    InvalidBooleanInput(Position),
    NonAsciiInput(Position),
    StringAllocation(Position),
    StringIndexOutOfRange(Position),
    IntegerInputOutOfRange(Position),
    NegativeVectorLength(Position),
    VectorAllocation(Position),
    IndexOutOfRange(Position),
    EmptyVectorPop(Position),
}

pub(crate) enum Terminator {
    Unreachable,
    Return(Option<Operand>),
    Fail(RuntimeError),
    Jump(BlockId),
    Branch {
        condition: Operand,
        if_true: BlockId,
        if_false: BlockId,
    },
}

pub(crate) struct BasicBlock {
    pub(crate) operations: Vec<Operation>,
    pub(crate) terminator: Terminator,
}

pub(crate) struct Function {
    pub(crate) track_caller: bool,
    // The first ref_parameters.len() slots are initialized by the caller.
    // Every other slot must be assigned before it is read.
    pub(crate) locals: Vec<Type>,
    pub(crate) ref_parameters: Vec<bool>,
    pub(crate) return_type: Option<Type>,
    pub(crate) blocks: Vec<BasicBlock>,
}

impl Function {
    pub(crate) fn is_ref_parameter(&self, index: usize) -> bool {
        self.ref_parameters.get(index) == Some(&true)
    }

    pub(crate) fn parameter_types(&self) -> &[Type] {
        &self.locals[..self.ref_parameters.len()]
    }
}

pub(crate) struct RecordLayout {
    pub(crate) fields: Vec<Type>,
    pub(crate) immutable: bool,
}

pub(crate) struct Program {
    pub(crate) records: std::collections::BTreeMap<usize, RecordLayout>,
    pub(crate) entry: Function,
    pub(crate) functions: Vec<Function>,
}
