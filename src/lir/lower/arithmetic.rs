use super::EntryLowering;
use crate::{
    lir::{BinaryOp, CheckedOp, Operand, Operation, RuntimeError, Terminator, Type},
    source::Position,
};

#[derive(Clone, Copy)]
pub(super) enum DivisionResult {
    Quotient,
    Remainder,
}

impl EntryLowering {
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

    fn fail_if(&mut self, condition: Operand, error: RuntimeError) {
        let failure = self.new_block();
        let success = self.new_block();
        self.branch(condition, failure, success);
        self.start_block(failure);
        self.end_block(Terminator::Fail(error));
        self.start_block(success);
    }
}
