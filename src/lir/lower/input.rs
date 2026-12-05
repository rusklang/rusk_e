use super::FunctionLowering;
use crate::{
    lir::{BinaryOp, LocalId, Operand, Operation, RuntimeError, Type},
    source::Position,
};

impl FunctionLowering {
    pub(super) fn read_integer(&mut self, destination: LocalId, position: Position) {
        self.flush_before_input();
        let status = self.local(Type::Int);
        self.operations.push(Operation::ReadInt {
            destination,
            status,
        });
        self.check_input_status(
            status,
            [
                RuntimeError::UnexpectedEof(position),
                RuntimeError::InvalidIntegerInput(position),
                RuntimeError::IntegerInputOutOfRange(position),
            ],
        );
    }

    pub(super) fn read_char(&mut self, position: Position) -> Operand {
        self.flush_before_input();
        let byte = self.local(Type::Int);
        self.operations
            .push(Operation::ReadNonspaceByte { destination: byte });
        let value = Operand::Local(byte);
        let eof = self.binary(BinaryOp::LessThan, value, Operand::Int(0), Type::Bool);
        self.fail_if(eof, RuntimeError::UnexpectedEof(position));
        let invalid = self.binary(
            BinaryOp::UnsignedGreaterEqual,
            value,
            Operand::Int(128),
            Type::Bool,
        );
        self.fail_if(invalid, RuntimeError::NonAsciiInput(position));
        let destination = self.local(Type::Char);
        self.operations
            .push(Operation::TruncateToChar { destination, value });
        Operand::Local(destination)
    }

    pub(super) fn read_string(&mut self, destination: LocalId, position: Position, line: bool) {
        self.flush_before_input();
        let status = self.local(Type::Int);
        self.operations.push(Operation::ReadStr {
            line,
            destination,
            status,
        });
        self.check_input_status(
            status,
            [
                RuntimeError::UnexpectedEof(position),
                if line {
                    RuntimeError::NonAsciiInput(position)
                } else {
                    RuntimeError::InvalidStringInput(position)
                },
                RuntimeError::StringAllocation(position),
            ],
        );
    }

    fn flush_before_input(&mut self) {
        if self.interactive {
            self.operations.push(Operation::FlushOutput);
        }
    }

    fn check_input_status(&mut self, status: LocalId, errors: [RuntimeError; 3]) {
        // Status zero indicates success; each positive status selects the corresponding error.
        for (index, error) in errors.into_iter().enumerate() {
            let code = index as i64 + 1;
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
