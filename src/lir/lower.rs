mod arithmetic;
mod input;

use self::arithmetic::DivisionResult;
use super::{
    BasicBlock, BinaryOp, BlockId, CharOperand, CheckedOp, Function, LocalId, Operand, Operation,
    Program, RuntimeError, Terminator, Type, integer_output,
};
use crate::hir;

pub(crate) fn lower(hir: &hir::Program) -> Program {
    let locals = hir
        .locals
        .iter()
        .map(|ty| match ty {
            hir::Type::Int => Type::Int,
            hir::Type::Char => Type::Char,
            hir::Type::Bool => Type::Bool,
        })
        .collect();
    let mut entry = EntryLowering {
        locals,
        blocks: vec![None],
        active_block: BlockId(0),
        operations: Vec::new(),
        needs_integer_output: false,
    };
    entry.statements(&hir.statements);
    entry.end_block(Terminator::Return);
    Program {
        entry: Function {
            locals: entry.locals,
            parameter_count: 0,
            blocks: entry
                .blocks
                .into_iter()
                .map(|block| block.expect("LIR block must be terminated"))
                .collect(),
        },
        functions: if entry.needs_integer_output {
            integer_output::functions()
        } else {
            Vec::new()
        },
    }
}

struct EntryLowering {
    locals: Vec<Type>,
    blocks: Vec<Option<BasicBlock>>,
    active_block: BlockId,
    operations: Vec<Operation>,
    needs_integer_output: bool,
}

impl EntryLowering {
    fn local(&mut self, ty: Type) -> LocalId {
        let local = LocalId(self.locals.len());
        self.locals.push(ty);
        local
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(None);
        id
    }

    fn start_block(&mut self, block: BlockId) {
        assert!(self.blocks[self.active_block.0].is_some());
        assert!(self.blocks[block.0].is_none());
        self.active_block = block;
    }

    fn end_block(&mut self, terminator: Terminator) {
        let block = &mut self.blocks[self.active_block.0];
        assert!(block.is_none());
        *block = Some(BasicBlock {
            operations: std::mem::take(&mut self.operations),
            terminator,
        });
    }

    fn branch(&mut self, condition: Operand, if_true: BlockId, if_false: BlockId) {
        self.end_block(Terminator::Branch {
            condition,
            if_true,
            if_false,
        });
    }

    fn fail_if(&mut self, condition: Operand, error: RuntimeError) {
        let failure = self.new_block();
        let success = self.new_block();
        self.branch(condition, failure, success);
        self.start_block(failure);
        self.end_block(Terminator::Fail(error));
        self.start_block(success);
    }

    fn statements(&mut self, statements: &[hir::Statement]) {
        for statement in statements {
            match statement {
                hir::Statement::Assign { destination, value } => {
                    let value = self.value(value);
                    self.operations.push(Operation::Assign {
                        destination: LocalId(destination.0),
                        value,
                    });
                }
                hir::Statement::ReadInt {
                    destination,
                    position,
                } => {
                    self.read_integer(LocalId(destination.0), *position);
                }
                hir::Statement::Write(value) => {
                    let value = self.value(value);
                    self.write(value);
                }
                hir::Statement::While { condition, body } => {
                    let test = self.new_block();
                    let body_target = self.new_block();
                    let done = self.new_block();
                    self.end_block(Terminator::Jump(test));

                    self.start_block(test);
                    let condition = self.value(condition);
                    self.branch(condition, body_target, done);

                    self.start_block(body_target);
                    self.statements(body);
                    self.end_block(Terminator::Jump(test));

                    self.start_block(done);
                }
                hir::Statement::If {
                    condition,
                    then_block,
                    else_block,
                } => {
                    let condition = self.value(condition);
                    let then_target = self.new_block();
                    let else_target = self.new_block();
                    let done = self.new_block();
                    self.branch(condition, then_target, else_target);

                    self.start_block(then_target);
                    self.statements(then_block);
                    self.end_block(Terminator::Jump(done));

                    self.start_block(else_target);
                    self.statements(else_block);
                    self.end_block(Terminator::Jump(done));

                    self.start_block(done);
                }
            }
        }
    }

    fn value(&mut self, value: &hir::Value) -> Operand {
        match value {
            hir::Value::Int(value) => Operand::Int(*value),
            hir::Value::Char(value) => Operand::Char(*value),
            hir::Value::Bool(value) => Operand::Bool(*value),
            hir::Value::Local(hir::LocalId(local)) => Operand::Local(LocalId(*local)),
            hir::Value::Compare { op, left, right } => {
                let left = self.value(left);
                let right = self.value(right);
                let operator = match op {
                    hir::ComparisonOp::Equal => BinaryOp::Equal,
                    hir::ComparisonOp::NotEqual => BinaryOp::NotEqual,
                    hir::ComparisonOp::Less => BinaryOp::SignedLessThan,
                    hir::ComparisonOp::LessEqual => BinaryOp::SignedLessEqual,
                    hir::ComparisonOp::Greater => BinaryOp::SignedGreaterThan,
                    hir::ComparisonOp::GreaterEqual => BinaryOp::SignedGreaterEqual,
                };
                self.binary(operator, left, right, Type::Bool)
            }
            hir::Value::Binary {
                op,
                position,
                left,
                right,
            } => {
                let left = self.value(left);
                let right = self.value(right);
                match op {
                    hir::ArithmeticOp::Add => self.checked(CheckedOp::Add, left, right, *position),
                    hir::ArithmeticOp::Subtract => {
                        self.checked(CheckedOp::Subtract, left, right, *position)
                    }
                    hir::ArithmeticOp::Multiply => {
                        self.checked(CheckedOp::Multiply, left, right, *position)
                    }
                    hir::ArithmeticOp::Divide => {
                        self.divide(DivisionResult::Quotient, left, right, *position)
                    }
                    hir::ArithmeticOp::Remainder => {
                        self.divide(DivisionResult::Remainder, left, right, *position)
                    }
                }
            }
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: Operand,
        right: Operand,
        result_type: Type,
    ) -> Operand {
        let destination = self.local(result_type);
        self.operations.push(Operation::Binary {
            destination,
            op,
            left,
            right,
        });
        Operand::Local(destination)
    }

    fn write(&mut self, value: Operand) {
        match value {
            Operand::Int(value) => self.write_text(&value.to_string()),
            Operand::Char(value) => self
                .operations
                .push(Operation::Write(CharOperand::Constant(value))),
            Operand::Bool(value) => self.write_text(if value { "Yes" } else { "No" }),
            Operand::Local(local) => match self.locals[local.0] {
                Type::Int => {
                    self.needs_integer_output = true;
                    self.operations.push(Operation::Call {
                        function: integer_output::WRITE_INTEGER,
                        arguments: vec![value],
                    });
                }
                Type::Char => self
                    .operations
                    .push(Operation::Write(CharOperand::Local(local))),
                Type::Bool => self.write_bool(value),
            },
        }
        self.operations
            .push(Operation::Write(CharOperand::Constant(b'\n')));
    }

    fn write_text(&mut self, text: &str) {
        self.operations.extend(
            text.bytes()
                .map(|byte| Operation::Write(CharOperand::Constant(byte))),
        );
    }

    fn write_bool(&mut self, value: Operand) {
        let yes = self.new_block();
        let no = self.new_block();
        let done = self.new_block();
        self.branch(value, yes, no);
        for (target, text) in [(yes, "Yes"), (no, "No")] {
            self.start_block(target);
            self.write_text(text);
            self.end_block(Terminator::Jump(done));
        }
        self.start_block(done);
    }
}
