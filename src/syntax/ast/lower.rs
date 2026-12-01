use super::{
    ArithmeticOp, ComparisonOp, Expression, Function, Lexeme, Program, Statement, TypedBinding,
};
use crate::{
    source::Position,
    syntax::parser::rusk_grammar_trait::{
        Additive, Bindings, Block, Compared, Comparison, Expression as CstExpression,
        FunctionDeclaration, Item, Multiplicative, NamedValue, Primary, Product, Rusk,
        Statement as CstStatement, Sum, Unary,
    },
};
use parol_runtime::Token;
use std::iter;

pub(crate) fn lower(cst: &Rusk<'_>) -> Program {
    let mut statements = Vec::new();
    let mut functions = Vec::new();
    for item in
        iter::once(cst.item.as_ref()).chain(cst.rusk_list.iter().map(|item| item.item.as_ref()))
    {
        match item {
            Item::FunctionDeclaration(item) => {
                functions.push(lower_function(&item.function_declaration))
            }
            Item::Statement(item) => statements.push(lower_statement(&item.statement)),
        }
    }
    Program {
        statements,
        functions,
    }
}

fn lower_function(function: &FunctionDeclaration<'_>) -> Function {
    let parameters = function
        .function_declaration_opt
        .as_ref()
        .map_or_else(Vec::new, |part| lower_bindings(&part.bindings));
    Function {
        name: lexeme(&function.name.identifier),
        parameters,
        result: lexeme(&function.result.identifier),
        body: lower_block(&function.body),
    }
}

fn lower_statement(statement: &CstStatement<'_>) -> Statement {
    match statement {
        CstStatement::Declaration(statement) => Statement::Let {
            name: lexeme(&statement.declaration.identifier.identifier),
            value: lower_expression(&statement.declaration.expression),
        },
        CstStatement::Assignment(statement) => Statement::Assign {
            name: lexeme(&statement.assignment.identifier.identifier),
            value: lower_expression(&statement.assignment.expression),
        },
        CstStatement::Output(statement) => {
            Statement::Write(lower_expression(&statement.output.expression))
        }
        CstStatement::ReturnStatement(statement) => {
            let statement = &statement.return_statement;
            Statement::Return {
                keyword: lexeme(&statement.return_keyword.return_keyword),
                value: lower_expression(&statement.expression),
            }
        }
        CstStatement::Input(statement) => {
            Statement::Read(lower_bindings(&statement.input.bindings))
        }
        CstStatement::WhileStatement(statement) => {
            let statement = &statement.while_statement;
            Statement::While {
                condition: lower_expression(&statement.condition),
                body: lower_block(&statement.body),
            }
        }
        CstStatement::IfStatement(statement) => {
            let statement = &statement.if_statement;
            Statement::If {
                condition: lower_expression(&statement.condition),
                then_block: lower_block(&statement.then_block),
                else_block: statement
                    .if_statement_opt
                    .as_ref()
                    .map_or_else(Vec::new, |branch| lower_block(&branch.else_block.block)),
            }
        }
    }
}

fn lower_bindings(bindings: &Bindings<'_>) -> Vec<TypedBinding> {
    iter::once(bindings.typed_binding.as_ref())
        .chain(
            bindings
                .bindings_list
                .iter()
                .map(|item| item.typed_binding.as_ref()),
        )
        .map(|binding| TypedBinding {
            name: lexeme(&binding.name.identifier),
            ty: lexeme(&binding.ty.identifier),
        })
        .collect()
}

fn lower_block(block: &Block<'_>) -> Vec<Statement> {
    block
        .block_list
        .iter()
        .map(|item| lower_statement(&item.statement))
        .collect()
}

fn lower_expression(expression: &CstExpression<'_>) -> Expression {
    let mut left = lower_compared(&expression.compared);
    for tail in &expression.expression_list {
        let tail = &tail.conjunction;
        left = Expression::And {
            operator: lexeme(&tail.amp_amp),
            left: Box::new(left),
            right: Box::new(lower_compared(&tail.compared)),
        };
    }
    left
}

fn lower_compared(expression: &Compared<'_>) -> Expression {
    let left = lower_sum(&expression.sum);
    let Some(tail) = &expression.compared_opt else {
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
        operator: lexeme(operator),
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
        operator: lexeme(operator),
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn lower_unary(expression: &Unary<'_>) -> Expression {
    let primary = match expression {
        Unary::Negation(expression) => {
            return Expression::Negate {
                operator: lexeme(&expression.negation.minus),
                operand: Box::new(lower_unary(&expression.negation.unary)),
            };
        }
        Unary::Primary(expression) => &expression.primary,
    };
    match primary.as_ref() {
        Primary::IntLiteral(literal) => Expression::Int(lexeme(&literal.int_literal.int_literal)),
        Primary::CharLiteral(literal) => {
            Expression::Char(lexeme(&literal.char_literal.char_literal))
        }
        Primary::TrueLiteral(literal) => Expression::Bool {
            value: true,
            token: lexeme(&literal.true_literal.true_literal),
        },
        Primary::FalseLiteral(literal) => Expression::Bool {
            value: false,
            token: lexeme(&literal.false_literal.false_literal),
        },
        Primary::NamedValue(value) => lower_named_value(&value.named_value),
        Primary::IfExpression(expression) => {
            let expression = &expression.if_expression;
            Expression::If {
                keyword: lexeme(&expression.keyword.if_keyword),
                condition: Box::new(lower_expression(&expression.condition)),
                then_value: Box::new(lower_expression(&expression.then_value.expression)),
                else_value: Box::new(lower_expression(&expression.else_value.expression)),
            }
        }
        Primary::Parenthesized(expression) => {
            lower_expression(&expression.parenthesized.expression)
        }
    }
}

fn lower_named_value(value: &NamedValue<'_>) -> Expression {
    let name = lexeme(&value.identifier.identifier);
    let Some(call) = &value.named_value_opt else {
        return Expression::Name(name);
    };
    let arguments = call
        .call_arguments
        .call_arguments_opt
        .as_ref()
        .map_or_else(Vec::new, |part| {
            let arguments = &part.arguments;
            iter::once(arguments.expression.as_ref())
                .chain(
                    arguments
                        .arguments_list
                        .iter()
                        .map(|item| item.expression.as_ref()),
                )
                .map(lower_expression)
                .collect()
        });
    Expression::Call { name, arguments }
}

fn lexeme(token: &Token<'_>) -> Lexeme {
    Lexeme {
        text: token.text().to_owned(),
        position: Position {
            line: token.location.start_line,
            column: token.location.start_column,
        },
    }
}
