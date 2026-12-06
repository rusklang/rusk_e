use super::FunctionLowering;
use crate::{
    lir::{BinaryOp, CheckedOp, Operand, Operation, RuntimeError, Terminator, Type},
    source::Position,
};

#[derive(Clone, Copy)]
pub(super) enum DivisionResult {
    Quotient,
    Remainder,
}

pub(super) enum ShiftDirection {
    Left,
    Right,
}

impl FunctionLowering<'_> {
    pub(super) fn extend_to_int(&mut self, value: Operand) -> Operand {
        if value.ty(&self.locals) == Type::Int {
            return value;
        }
        let destination = self.local(Type::Int);
        self.operations
            .push(Operation::ZeroExtendToInt { destination, value });
        Operand::Local(destination)
    }

    pub(super) fn checked_char(&mut self, value: Operand, position: Position) -> Operand {
        let invalid = self.binary(
            BinaryOp::UnsignedGreaterEqual,
            value,
            Operand::Int(128),
            Type::Bool,
        );
        self.fail_if(invalid, RuntimeError::CharacterOutOfRange(position));
        let destination = self.local(Type::Char);
        self.operations
            .push(Operation::TruncateToChar { destination, value });
        Operand::Local(destination)
    }

    pub(super) fn shift(
        &mut self,
        direction: ShiftDirection,
        value: Operand,
        count: Operand,
    ) -> Operand {
        let reverse = self.binary(BinaryOp::LessThan, count, Operand::Int(0), Type::Bool);
        let reversed_count = self.binary(BinaryOp::Sub, Operand::Int(0), count, Type::Int);
        // The unsigned magnitude includes the wrapping negation of i64::MIN.
        let magnitude = self.select_value(reverse, reversed_count, count);
        let oversized = self.binary(
            BinaryOp::UnsignedGreaterEqual,
            magnitude,
            Operand::Int(64),
            Type::Bool,
        );
        // LLVM shifts are defined only for counts below the bit width.
        let in_range = self.binary(BinaryOp::BitAnd, magnitude, Operand::Int(63), Type::Int);
        let left = self.binary(BinaryOp::ShiftLeft, value, in_range, Type::Int);
        let left = self.select_value(oversized, Operand::Int(0), left);
        let right_count = self.select_value(oversized, Operand::Int(63), in_range);
        let right = self.binary(
            BinaryOp::ArithmeticShiftRight,
            value,
            right_count,
            Type::Int,
        );
        match direction {
            ShiftDirection::Left => self.select_value(reverse, right, left),
            ShiftDirection::Right => self.select_value(reverse, left, right),
        }
    }

    pub(super) fn select_value(
        &mut self,
        condition: Operand,
        if_true: Operand,
        if_false: Operand,
    ) -> Operand {
        let destination = self.local(if_true.ty(&self.locals));
        self.operations.push(Operation::Select {
            destination,
            condition,
            if_true,
            if_false,
        });
        Operand::Local(destination)
    }

    pub(super) fn checked(
        &mut self,
        op: CheckedOp,
        left: Operand,
        right: Operand,
        position: Position,
    ) -> Operand {
        self.checked_with_error(op, left, right, RuntimeError::IntegerOverflow(position))
    }

    pub(super) fn checked_with_error(
        &mut self,
        op: CheckedOp,
        left: Operand,
        right: Operand,
        error: RuntimeError,
    ) -> Operand {
        let destination = self.local(Type::Int);
        let overflow = self.local(Type::Bool);
        self.operations.push(Operation::CheckedBinary {
            destination,
            overflow,
            op,
            left,
            right,
        });
        self.fail_if(Operand::Local(overflow), error);
        Operand::Local(destination)
    }

    pub(super) fn power(
        &mut self,
        base: Operand,
        exponent: Operand,
        position: Position,
    ) -> Operand {
        let negative = self.binary(BinaryOp::LessThan, exponent, Operand::Int(0), Type::Bool);
        self.fail_if(negative, RuntimeError::NegativeExponent(position));

        let factor = self.local(Type::Int);
        let remaining = self.local(Type::Int);
        let result = self.local(Type::Int);
        for (destination, value) in [
            (factor, base),
            (remaining, exponent),
            (result, Operand::Int(1)),
        ] {
            self.operations
                .push(Operation::Assign { destination, value });
        }

        let parity = self.new_block();
        let multiply = self.new_block();
        let halve = self.new_block();
        let square = self.new_block();
        let done = self.new_block();
        let initially_zero = self.binary(BinaryOp::Equal, exponent, Operand::Int(0), Type::Bool);
        self.branch(initially_zero, done, parity);

        self.start_block(parity);
        let exponent = Operand::Local(remaining);
        let factor_value = Operand::Local(factor);
        let result_value = Operand::Local(result);
        let low_bit = self.binary(BinaryOp::BitAnd, exponent, Operand::Int(1), Type::Int);
        let odd = self.binary(BinaryOp::NotEqual, low_bit, Operand::Int(0), Type::Bool);
        self.branch(odd, multiply, halve);

        self.start_block(multiply);
        let product = self.checked(CheckedOp::Multiply, result_value, factor_value, position);
        self.operations.push(Operation::Assign {
            destination: result,
            value: product,
        });
        self.end_block(Terminator::Jump(halve));

        self.start_block(halve);
        let next = self.binary(
            BinaryOp::ArithmeticShiftRight,
            exponent,
            Operand::Int(1),
            Type::Int,
        );
        self.operations.push(Operation::Assign {
            destination: remaining,
            value: next,
        });
        let finished = self.binary(BinaryOp::Equal, next, Operand::Int(0), Type::Bool);
        self.branch(finished, done, square);

        self.start_block(square);
        // An unused square must not cause overflow when the exponent is already exhausted.
        let next_factor = self.checked(CheckedOp::Multiply, factor_value, factor_value, position);
        self.operations.push(Operation::Assign {
            destination: factor,
            value: next_factor,
        });
        self.end_block(Terminator::Jump(parity));

        self.start_block(done);
        result_value
    }

    pub(super) fn divide(
        &mut self,
        result: DivisionResult,
        dividend: Operand,
        divisor: Operand,
        position: Position,
    ) -> Operand {
        let zero = self.binary(BinaryOp::Equal, divisor, Operand::Int(0), Type::Bool);
        self.fail_if(zero, RuntimeError::DivisionByZero(position));

        let negate = self.new_block();
        let divide = self.new_block();
        let adjust = self.new_block();
        let done = self.new_block();
        let destination = self.local(Type::Int);
        let minus_one = self.binary(BinaryOp::Equal, divisor, Operand::Int(-1), Type::Bool);
        self.branch(minus_one, negate, divide);

        self.start_block(negate);
        // LLVM signed division and remainder both require guarding INT_MIN / -1.
        let value = match result {
            DivisionResult::Quotient => {
                self.checked(CheckedOp::Subtract, Operand::Int(0), dividend, position)
            }
            DivisionResult::Remainder => Operand::Int(0),
        };
        self.operations
            .push(Operation::Assign { destination, value });
        self.end_block(Terminator::Jump(done));

        self.start_block(divide);
        let remainder = self.binary(BinaryOp::SignedRem, dividend, divisor, Type::Int);
        let unrounded = match result {
            DivisionResult::Quotient => {
                self.binary(BinaryOp::SignedDiv, dividend, divisor, Type::Int)
            }
            DivisionResult::Remainder => remainder,
        };
        self.operations.push(Operation::Assign {
            destination,
            value: unrounded,
        });
        // A nonzero remainder with a different sign from the divisor needs floor correction.
        let inexact = self.binary(BinaryOp::NotEqual, remainder, Operand::Int(0), Type::Bool);
        let signs = self.binary(BinaryOp::BitXor, remainder, divisor, Type::Int);
        let opposite_signs = self.binary(BinaryOp::LessThan, signs, Operand::Int(0), Type::Bool);
        let needs_adjustment = self.binary(BinaryOp::BoolAnd, inexact, opposite_signs, Type::Bool);
        self.branch(needs_adjustment, adjust, done);

        self.start_block(adjust);
        let (op, adjustment) = match result {
            DivisionResult::Quotient => (BinaryOp::Sub, Operand::Int(1)),
            DivisionResult::Remainder => (BinaryOp::Add, divisor),
        };
        self.operations.push(Operation::Binary {
            destination,
            op,
            left: Operand::Local(destination),
            right: adjustment,
        });
        self.end_block(Terminator::Jump(done));

        self.start_block(done);
        Operand::Local(destination)
    }
}
