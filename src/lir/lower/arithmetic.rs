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

impl FunctionLowering {
    pub(super) fn shift(
        &mut self,
        direction: ShiftDirection,
        value: Operand,
        count: Operand,
    ) -> Operand {
        let reverse = self.binary(BinaryOp::SignedLessThan, count, Operand::Int(0), Type::Bool);
        let reversed_count = self.binary(BinaryOp::Sub, Operand::Int(0), count, Type::Int);
        // The unsigned magnitude includes the wrapping negation of i64::MIN.
        let magnitude = self.select_int(reverse, reversed_count, count);
        let oversized = self.binary(
            BinaryOp::UnsignedGreaterEqual,
            magnitude,
            Operand::Int(64),
            Type::Bool,
        );
        // LLVM shifts are defined only for counts below the bit width.
        let in_range = self.binary(BinaryOp::BitAnd, magnitude, Operand::Int(63), Type::Int);
        let left = self.binary(BinaryOp::ShiftLeft, value, in_range, Type::Int);
        let left = self.select_int(oversized, Operand::Int(0), left);
        let right_count = self.select_int(oversized, Operand::Int(63), in_range);
        let right = self.binary(
            BinaryOp::ArithmeticShiftRight,
            value,
            right_count,
            Type::Int,
        );
        match direction {
            ShiftDirection::Left => self.select_int(reverse, right, left),
            ShiftDirection::Right => self.select_int(reverse, left, right),
        }
    }

    fn select_int(&mut self, condition: Operand, if_true: Operand, if_false: Operand) -> Operand {
        let destination = self.local(Type::Int);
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
        let destination = self.local(Type::Int);
        let overflow = self.local(Type::Bool);
        self.operations.push(Operation::CheckedBinary {
            destination,
            overflow,
            op,
            left,
            right,
        });
        self.fail_if(
            Operand::Local(overflow),
            RuntimeError::IntegerOverflow(position),
        );
        Operand::Local(destination)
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
        let opposite_signs =
            self.binary(BinaryOp::SignedLessThan, signs, Operand::Int(0), Type::Bool);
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
