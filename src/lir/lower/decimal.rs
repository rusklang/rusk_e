use super::FunctionLowering;
use crate::{
    lir::{BinaryOp, CheckedOp, Operand, Operation, RuntimeError, Terminator, Type},
    source::Position,
};

impl FunctionLowering<'_> {
    pub(super) fn parse_decimal(&mut self, text: Operand, position: Position) -> Operand {
        let invalid = || RuntimeError::InvalidOrOutOfRangeConversion(position);
        let length = self.vector_length(text);
        let empty = self.binary(BinaryOp::Equal, length, Operand::Int(0), Type::Bool);
        self.fail_if(empty, invalid());
        let first = self.vector_load(text, Operand::Int(0));
        let plus = self.binary(BinaryOp::Equal, first, Operand::Char(b'+'), Type::Bool);
        let negative = self.binary(BinaryOp::Equal, first, Operand::Char(b'-'), Type::Bool);
        let minus_len = self.extend_to_int(negative);
        let start = self.select_value(plus, Operand::Int(1), minus_len);
        let digits = self.binary(BinaryOp::Sub, length, start, Type::Int);
        let no_digits = self.binary(BinaryOp::Equal, digits, Operand::Int(0), Type::Bool);
        let lone_plus = self.binary(BinaryOp::BoolAnd, plus, no_digits, Type::Bool);
        self.fail_if(lone_plus, RuntimeError::InvalidIntegerConversion(position));
        self.fail_if(no_digits, invalid());

        // Accumulating a negative number also represents the magnitude of Int::MIN.
        let accumulator = self.local(Type::Int);
        self.operations.push(Operation::Assign {
            destination: accumulator,
            value: Operand::Int(0),
        });
        let number = Operand::Local(accumulator);
        self.vector_each(digits, |this, i| {
            let index = this.binary(BinaryOp::Add, start, i, Type::Int);
            let ch = this.vector_load(text, index);
            let code = this.extend_to_int(ch);
            let digit = this.binary(BinaryOp::Sub, code, Operand::Int(48), Type::Int);
            let bad = this.binary(
                BinaryOp::UnsignedGreaterEqual,
                digit,
                Operand::Int(10),
                Type::Bool,
            );
            // The 0.1 parser reports a distinct error for a bad first byte after '+'.
            let first = this.binary(BinaryOp::Equal, i, Operand::Int(0), Type::Bool);
            let after_plus = this.binary(BinaryOp::BoolAnd, plus, first, Type::Bool);
            let bad_prefix = this.binary(BinaryOp::BoolAnd, after_plus, bad, Type::Bool);
            this.fail_if(bad_prefix, RuntimeError::InvalidIntegerConversion(position));
            this.fail_if(bad, invalid());
            let shifted =
                this.checked_with_error(CheckedOp::Multiply, number, Operand::Int(10), invalid());
            let next = this.checked_with_error(CheckedOp::Subtract, shifted, digit, invalid());
            this.operations.push(Operation::Assign {
                destination: accumulator,
                value: next,
            });
        });
        let min = self.binary(BinaryOp::Equal, number, Operand::Int(i64::MIN), Type::Bool);
        let positive = self.binary(BinaryOp::Equal, negative, Operand::Bool(false), Type::Bool);
        let too_large = self.binary(BinaryOp::BoolAnd, positive, min, Type::Bool);
        self.fail_if(too_large, invalid());
        let magnitude = self.binary(BinaryOp::Sub, Operand::Int(0), number, Type::Int);
        self.select_value(negative, number, magnitude)
    }

    pub(super) fn format_decimal(&mut self, value: Operand, position: Position) -> Operand {
        let negative = self.binary(BinaryOp::LessThan, value, Operand::Int(0), Type::Bool);
        let negated = self.binary(BinaryOp::Sub, Operand::Int(0), value, Type::Int);
        let magnitude = self.select_value(negative, negated, value);
        let remaining = self.local(Type::Int);
        let count = self.local(Type::Int);
        let digits = Operand::Local(count);
        let rest = Operand::Local(remaining);
        self.operations.push(Operation::Assign {
            destination: remaining,
            value: magnitude,
        });
        self.operations.push(Operation::Assign {
            destination: count,
            value: Operand::Int(0),
        });
        let measure = self.new_block();
        let allocate = self.new_block();
        self.end_block(Terminator::Jump(measure));
        self.start_block(measure);
        self.operations.push(Operation::Binary {
            destination: count,
            op: BinaryOp::Add,
            left: digits,
            right: Operand::Int(1),
        });
        self.operations.push(Operation::Binary {
            destination: remaining,
            op: BinaryOp::UnsignedDiv,
            left: rest,
            right: Operand::Int(10),
        });
        let more = self.binary(BinaryOp::NotEqual, rest, Operand::Int(0), Type::Bool);
        self.branch(more, measure, allocate);
        self.start_block(allocate);

        let sign_len = self.extend_to_int(negative);
        let length = self.binary(BinaryOp::Add, digits, sign_len, Type::Int);
        let dest = self.local(Type::Str);
        self.vector_allocate(dest, length, position);
        let text = Operand::Local(dest);
        // A positive number overwrites this byte with its most significant digit.
        self.operations.push(Operation::VectorStore {
            vector: text.into(),
            index: Operand::Int(0),
            value: Operand::Char(b'-'),
        });
        let last = self.binary(BinaryOp::Sub, length, Operand::Int(1), Type::Int);
        self.operations.push(Operation::Assign {
            destination: remaining,
            value: magnitude,
        });
        self.vector_each(digits, |this, i| {
            let digit = this.binary(BinaryOp::UnsignedRem, rest, Operand::Int(10), Type::Int);
            let code = this.binary(BinaryOp::Add, digit, Operand::Int(48), Type::Int);
            let byte = this.local(Type::Char);
            this.operations.push(Operation::TruncateToChar {
                destination: byte,
                value: code,
            });
            let index = this.binary(BinaryOp::Sub, last, i, Type::Int);
            this.operations.push(Operation::VectorStore {
                vector: text.into(),
                index,
                value: Operand::Local(byte),
            });
            this.operations.push(Operation::Binary {
                destination: remaining,
                op: BinaryOp::UnsignedDiv,
                left: rest,
                right: Operand::Int(10),
            });
        });
        text
    }
}
