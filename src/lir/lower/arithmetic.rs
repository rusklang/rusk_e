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

    pub(super) fn numeric_cast(&mut self, value: Operand, ty: Type) -> Operand {
        let destination = self.local(ty);
        self.operations
            .push(Operation::NumericCast { destination, value });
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
        let ty = value.ty(&self.locals);
        let width = if ty == Type::Int128 { 128 } else { 64 };
        let oversized = self.binary(
            BinaryOp::UnsignedGreaterEqual,
            magnitude,
            Operand::Int(width),
            Type::Bool,
        );
        let mask = Operand::Int(width - 1);
        let in_range = self.binary(BinaryOp::BitAnd, magnitude, mask, Type::Int);
        let right_count = self.select_value(oversized, mask, in_range);
        let count = |this: &mut Self, n| {
            if ty == Type::Int128 {
                this.numeric_cast(n, ty)
            } else {
                n
            }
        };
        let left_count = count(self, in_range);
        let right_count = count(self, right_count);
        let left = self.binary(BinaryOp::ShiftLeft, value, left_count, ty);
        let left = self.select_value(oversized, Operand::integer(ty, 0), left);
        let right = self.binary(BinaryOp::ArithmeticShiftRight, value, right_count, ty);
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
        let error = if left.ty(&self.locals) == Type::Int128 {
            RuntimeError::Int128Overflow(position)
        } else {
            RuntimeError::IntegerOverflow(position)
        };
        self.checked_with_error(op, left, right, error)
    }

    pub(super) fn checked_with_error(
        &mut self,
        op: CheckedOp,
        left: Operand,
        right: Operand,
        error: RuntimeError,
    ) -> Operand {
        let destination = self.local(left.ty(&self.locals));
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

        let ty = base.ty(&self.locals);
        let factor = self.local(ty);
        let remaining = self.local(Type::Int);
        let result = self.local(ty);
        for (destination, value) in [
            (factor, base),
            (remaining, exponent),
            (result, Operand::integer(ty, 1)),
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
        let ty = dividend.ty(&self.locals);
        let number = |n| Operand::integer(ty, n);
        let zero = self.binary(BinaryOp::Equal, divisor, number(0), Type::Bool);
        self.fail_if(zero, RuntimeError::DivisionByZero(position));

        let negate = self.new_block();
        let divide = self.new_block();
        let adjust = self.new_block();
        let done = self.new_block();
        let destination = self.local(ty);
        let minus_one = self.binary(BinaryOp::Equal, divisor, number(-1), Type::Bool);
        self.branch(minus_one, negate, divide);

        self.start_block(negate);
        // LLVM signed division and remainder both require guarding INT_MIN / -1.
        let value = match result {
            DivisionResult::Quotient => {
                self.checked(CheckedOp::Subtract, number(0), dividend, position)
            }
            DivisionResult::Remainder => number(0),
        };
        self.operations
            .push(Operation::Assign { destination, value });
        self.end_block(Terminator::Jump(done));

        self.start_block(divide);
        let remainder = self.binary(BinaryOp::SignedRem, dividend, divisor, ty);
        let unrounded = match result {
            DivisionResult::Quotient => self.binary(BinaryOp::SignedDiv, dividend, divisor, ty),
            DivisionResult::Remainder => remainder,
        };
        self.operations.push(Operation::Assign {
            destination,
            value: unrounded,
        });
        // A nonzero remainder with a different sign from the divisor needs floor correction.
        let inexact = self.binary(BinaryOp::NotEqual, remainder, number(0), Type::Bool);
        let signs = self.binary(BinaryOp::BitXor, remainder, divisor, ty);
        let opposite_signs = self.binary(BinaryOp::LessThan, signs, number(0), Type::Bool);
        let needs_adjustment = self.binary(BinaryOp::BoolAnd, inexact, opposite_signs, Type::Bool);
        self.branch(needs_adjustment, adjust, done);

        self.start_block(adjust);
        let (op, adjustment) = match result {
            DivisionResult::Quotient => (BinaryOp::Sub, number(1)),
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
