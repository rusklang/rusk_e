use super::FunctionLowering;
use crate::{
    hir::{ComparisonOp, Value},
    lir::{BinaryOp, Operand, Operation, Terminator, Type},
};

impl FunctionLowering {
    pub(super) fn comparison_chain(
        &mut self,
        left: &Value,
        op: ComparisonOp,
        right: &Value,
        rest: &[(ComparisonOp, Value)],
    ) -> Operand {
        let left = self.value_before(left, right);
        let mut middle = self.value(right);
        let mut comparison = self.compare(op, left, middle);
        if rest.is_empty() {
            return comparison;
        }

        let result = self.local(Type::Bool);
        let done = self.new_block();
        for (op, next) in rest {
            self.operations.push(Operation::Assign {
                destination: result,
                value: comparison,
            });
            let more = self.new_block();
            self.branch(comparison, more, done);
            self.start_block(more);
            let left = self.preserve_before(middle, next);
            middle = self.value(next);
            comparison = self.compare(*op, left, middle);
        }
        self.operations.push(Operation::Assign {
            destination: result,
            value: comparison,
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(result)
    }

    fn compare(&mut self, op: ComparisonOp, left: Operand, right: Operand) -> Operand {
        let op = match op {
            ComparisonOp::Equal => BinaryOp::Equal,
            ComparisonOp::NotEqual => BinaryOp::NotEqual,
            ComparisonOp::Less => BinaryOp::LessThan,
            ComparisonOp::LessEqual => BinaryOp::LessEqual,
            ComparisonOp::Greater => BinaryOp::GreaterThan,
            ComparisonOp::GreaterEqual => BinaryOp::GreaterEqual,
        };
        if matches!(left.ty(&self.locals), Type::IntVector | Type::Str) {
            return self.compare_sequences(op, left, right);
        }
        self.binary(op, left, right, Type::Bool)
    }

    fn compare_sequences(&mut self, op: BinaryOp, left: Operand, right: Operand) -> Operand {
        let left_len = self.vector_length(left);
        let right_len = self.vector_length(right);
        let shorter = self.binary(BinaryOp::LessThan, left_len, right_len, Type::Bool);
        let limit = self.select_int(shorter, left_len, right_len);
        let cursor = self.local(Type::Int);
        let index = Operand::Local(cursor);
        let result = self.local(Type::Bool);
        let test = self.new_block();
        let body = self.new_block();
        let step = self.new_block();
        let mismatch = self.new_block();
        let prefix = self.new_block();
        let done = self.new_block();
        self.operations.push(Operation::Assign {
            destination: cursor,
            value: Operand::Int(0),
        });
        self.end_block(Terminator::Jump(test));

        self.start_block(test);
        let more = self.binary(BinaryOp::LessThan, index, limit, Type::Bool);
        self.branch(more, body, prefix);

        self.start_block(body);
        let a = self.vector_load(left, index);
        let b = self.vector_load(right, index);
        let equal = self.binary(BinaryOp::Equal, a, b, Type::Bool);
        self.branch(equal, step, mismatch);
        self.start_block(step);
        self.operations.push(Operation::Binary {
            destination: cursor,
            op: BinaryOp::Add,
            left: index,
            right: Operand::Int(1),
        });
        self.end_block(Terminator::Jump(test));

        for (block, a, b) in [(mismatch, a, b), (prefix, left_len, right_len)] {
            self.start_block(block);
            self.operations.push(Operation::Binary {
                destination: result,
                op,
                left: a,
                right: b,
            });
            self.end_block(Terminator::Jump(done));
        }
        self.start_block(done);
        Operand::Local(result)
    }
}
