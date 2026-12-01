mod lower;

use crate::source::Position;

pub(crate) use lower::lower;

pub(crate) struct Program {
    pub(crate) statements: Vec<Statement>,
    pub(crate) functions: Vec<Function>,
}

pub(crate) struct Function {
    pub(crate) name: Lexeme,
    pub(crate) parameters: Vec<TypedBinding>,
    pub(crate) result: Lexeme,
    pub(crate) body: Vec<Statement>,
}

pub(crate) enum Statement {
    Let {
        name: Lexeme,
        value: Expression,
    },
    Assign {
        name: Lexeme,
        value: Expression,
    },
    Write(Expression),
    Read(Vec<TypedBinding>),
    Return {
        keyword: Lexeme,
        value: Expression,
    },
    While {
        condition: Expression,
        body: Vec<Statement>,
    },
    If {
        condition: Expression,
        then_block: Vec<Statement>,
        else_block: Vec<Statement>,
    },
}

pub(crate) struct TypedBinding {
    pub(crate) name: Lexeme,
    pub(crate) ty: Lexeme,
}

pub(crate) enum Expression {
    Int(Lexeme),
    Char(Lexeme),
    Bool {
        value: bool,
        token: Lexeme,
    },
    Name(Lexeme),
    Call {
        name: Lexeme,
        arguments: Vec<Expression>,
    },
    If {
        keyword: Lexeme,
        condition: Box<Expression>,
        then_value: Box<Expression>,
        else_value: Box<Expression>,
    },
    And {
        operator: Lexeme,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Negate {
        operator: Lexeme,
        operand: Box<Expression>,
    },
    Binary {
        op: ArithmeticOp,
        operator: Lexeme,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Compare {
        op: ComparisonOp,
        operator: Lexeme,
        left: Box<Expression>,
        right: Box<Expression>,
    },
}

impl Expression {
    pub(crate) fn position(&self) -> Position {
        match self {
            Self::Int(token) | Self::Char(token) | Self::Name(token) | Self::Bool { token, .. } => {
                token.position
            }
            Self::Call { name, .. } => name.position,
            Self::If { keyword, .. } => keyword.position,
            Self::Negate { operator, .. }
            | Self::And { operator, .. }
            | Self::Binary { operator, .. }
            | Self::Compare { operator, .. } => operator.position,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ComparisonOp {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Clone, Copy)]
pub(crate) enum ArithmeticOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

pub(crate) struct Lexeme {
    pub(crate) text: String,
    pub(crate) position: Position,
}
