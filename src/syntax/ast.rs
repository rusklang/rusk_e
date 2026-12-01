use super::rusk_grammar_trait::{
    Additive, Block, Comparison, Expression as CstExpression, InputBinding, Multiplicative,
    Primary, Product, Rusk, Statement as CstStatement, Sum, Unary,
};
use crate::source::Position;
use parol_runtime::Token;
use std::iter;

pub(crate) struct Program {
    pub(crate) statements: Vec<Statement>,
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
    Read(Vec<ReadBinding>),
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

pub(crate) struct ReadBinding {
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
            Self::Negate { operator, .. }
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

impl Lexeme {
    fn from_token(token: &Token<'_>) -> Self {
        Self {
            text: token.text().to_owned(),
            position: Position {
                line: token.location.start_line,
                column: token.location.start_column,
            },
        }
    }
}

pub(crate) fn lower(cst: &Rusk<'_>) -> Program {
    let statements = iter::once(cst.statement.as_ref())
        .chain(cst.rusk_list.iter().map(|item| item.statement.as_ref()))
        .map(lower_statement)
        .collect();
    Program { statements }
}

fn lower_statement(statement: &CstStatement<'_>) -> Statement {
    match statement {
        CstStatement::Declaration(statement) => Statement::Let {
            name: Lexeme::from_token(&statement.declaration.identifier.identifier),
            value: lower_expression(&statement.declaration.expression),
        },
        CstStatement::Assignment(statement) => Statement::Assign {
            name: Lexeme::from_token(&statement.assignment.identifier.identifier),
            value: lower_expression(&statement.assignment.expression),
        },
        CstStatement::Output(statement) => {
            Statement::Write(lower_expression(&statement.output.expression))
        }
        CstStatement::Input(statement) => {
            let input = &statement.input;
            let bindings = iter::once(input.input_binding.as_ref())
                .chain(
                    input
                        .input_list
                        .iter()
                        .map(|item| item.input_binding.as_ref()),
                )
                .map(lower_input_binding)
                .collect();
            Statement::Read(bindings)
        }
        CstStatement::WhileStatement(statement) => {
            let statement = &statement.while_statement;
            Statement::While {
                condition: lower_expression(&statement.expression),
                body: lower_block(&statement.block),
            }
        }
        CstStatement::IfStatement(statement) => {
            let statement = &statement.if_statement;
            Statement::If {
                condition: lower_expression(&statement.expression),
                then_block: lower_block(&statement.block),
                else_block: statement
                    .if_statement_opt
                    .as_ref()
                    .map_or_else(Vec::new, |branch| lower_block(&branch.else_block.block)),
            }
        }
    }
}

fn lower_input_binding(binding: &InputBinding<'_>) -> ReadBinding {
    ReadBinding {
        name: Lexeme::from_token(&binding.identifier.identifier),
        ty: Lexeme::from_token(&binding.identifier0.identifier),
    }
}

fn lower_block(block: &Block<'_>) -> Vec<Statement> {
    block
        .block_list
        .iter()
        .map(|item| lower_statement(&item.statement))
        .collect()
}

fn lower_expression(expression: &CstExpression<'_>) -> Expression {
    let left = lower_sum(&expression.sum);
    let Some(tail) = &expression.expression_opt else {
        return left;
    };
    let (op, operator, right) = match tail.comparison.as_ref() {
        Comparison::Equal(tail) => (ComparisonOp::Equal, &tail.equal.equ_equ, &tail.equal.sum),
        Comparison::NotEqual(tail) => (
            ComparisonOp::NotEqual,
            &tail.not_equal.bang_equ,
            &tail.not_equal.sum,
        ),
        Comparison::Less(tail) => (ComparisonOp::Less, &tail.less.l_t, &tail.less.sum),
        Comparison::LessEqual(tail) => (
            ComparisonOp::LessEqual,
            &tail.less_equal.l_t_equ,
            &tail.less_equal.sum,
        ),
        Comparison::Greater(tail) => (ComparisonOp::Greater, &tail.greater.g_t, &tail.greater.sum),
        Comparison::GreaterEqual(tail) => (
            ComparisonOp::GreaterEqual,
            &tail.greater_equal.g_t_equ,
            &tail.greater_equal.sum,
        ),
    };
    Expression::Compare {
        op,
        operator: Lexeme::from_token(operator),
        left: Box::new(left),
        right: Box::new(lower_sum(right)),
    }
}

fn lower_sum(sum: &Sum<'_>) -> Expression {
    let mut left = lower_product(&sum.product);
    for tail in &sum.sum_list {
        let (op, operator, right) = match tail.additive.as_ref() {
            Additive::Add(tail) => (ArithmeticOp::Add, &tail.add.plus, &tail.add.product),
            Additive::Subtract(tail) => (
                ArithmeticOp::Subtract,
                &tail.subtract.minus,
                &tail.subtract.product,
            ),
        };
        left = binary(op, operator, left, lower_product(right));
    }
    left
}

fn lower_product(product: &Product<'_>) -> Expression {
    let mut left = lower_unary(&product.unary);
    for tail in &product.product_list {
        let (op, operator, right) = match tail.multiplicative.as_ref() {
            Multiplicative::Multiply(tail) => (
                ArithmeticOp::Multiply,
                &tail.multiply.star,
                &tail.multiply.unary,
            ),
            Multiplicative::Divide(tail) => {
                (ArithmeticOp::Divide, &tail.divide.slash, &tail.divide.unary)
            }
            Multiplicative::Remainder(tail) => (
                ArithmeticOp::Remainder,
                &tail.remainder.percent,
                &tail.remainder.unary,
            ),
        };
        left = binary(op, operator, left, lower_unary(right));
    }
    left
}

fn binary(
    op: ArithmeticOp,
    operator: &Token<'_>,
    left: Expression,
    right: Expression,
) -> Expression {
    Expression::Binary {
        op,
        operator: Lexeme::from_token(operator),
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn lower_unary(expression: &Unary<'_>) -> Expression {
    let primary = match expression {
        Unary::Negation(expression) => {
            return Expression::Negate {
                operator: Lexeme::from_token(&expression.negation.minus),
                operand: Box::new(lower_unary(&expression.negation.unary)),
            };
        }
        Unary::Primary(expression) => &expression.primary,
    };
    match primary.as_ref() {
        Primary::IntLiteral(literal) => {
            Expression::Int(Lexeme::from_token(&literal.int_literal.int_literal))
        }
        Primary::CharLiteral(literal) => {
            Expression::Char(Lexeme::from_token(&literal.char_literal.char_literal))
        }
        Primary::TrueLiteral(literal) => Expression::Bool {
            value: true,
            token: Lexeme::from_token(&literal.true_literal.true_literal),
        },
        Primary::FalseLiteral(literal) => Expression::Bool {
            value: false,
            token: Lexeme::from_token(&literal.false_literal.false_literal),
        },
        Primary::Identifier(name) => {
            Expression::Name(Lexeme::from_token(&name.identifier.identifier))
        }
        Primary::Parenthesized(expression) => {
            lower_expression(&expression.parenthesized.expression)
        }
    }
}
