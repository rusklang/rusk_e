use super::rusk_grammar_trait::{Expression as CstExpression, Rusk, Statement as CstStatement};
use parol_runtime::Token;
use std::iter;

pub(crate) struct Program {
    pub(crate) statements: Vec<Statement>,
}

pub(crate) enum Statement {
    Let { name: Lexeme, value: Expression },
    Assign { name: Lexeme, value: Expression },
    Write(Expression),
}

pub(crate) enum Expression {
    Int(Lexeme),
    Char(Lexeme),
    Name(Lexeme),
}

pub(crate) struct Lexeme {
    pub(crate) text: String,
    pub(crate) line: u32,
    pub(crate) column: u32,
}

impl Lexeme {
    fn from_token(token: &Token<'_>) -> Self {
        Self {
            text: token.text().to_owned(),
            line: token.location.start_line,
            column: token.location.start_column,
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
    }
}

fn lower_expression(expression: &CstExpression<'_>) -> Expression {
    match expression {
        CstExpression::IntLiteral(literal) => {
            Expression::Int(Lexeme::from_token(&literal.int_literal.int_literal))
        }
        CstExpression::CharLiteral(literal) => {
            Expression::Char(Lexeme::from_token(&literal.char_literal.char_literal))
        }
        CstExpression::Identifier(name) => {
            Expression::Name(Lexeme::from_token(&name.identifier.identifier))
        }
    }
}
