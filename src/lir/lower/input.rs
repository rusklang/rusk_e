use super::FunctionLowering;
use crate::{
    lir::{BinaryOp, LocalId, Operand, Operation, RuntimeError, Type},
    source::Position,
};

impl FunctionLowering {
    pub(super) fn read_integer(&mut self, destination: LocalId, position: Position) {
        let status = self.local(Type::Int);
        self.operations.push(Operation::ReadInt {
            destination,
            status,
        });
        // Status codes returned by the integer input runtime. Zero indicates success.
        for (code, error) in [
            (1, RuntimeError::UnexpectedEof(position)),
            (2, RuntimeError::InvalidIntegerInput(position)),
            (3, RuntimeError::IntegerInputOutOfRange(position)),
        ] {
            let failed = self.binary(
                BinaryOp::Equal,
                Operand::Local(status),
                Operand::Int(code),
                Type::Bool,
            );
            self.fail_if(failed, error);
        }
    }
}
