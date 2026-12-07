use super::FunctionLowering;
use crate::{
    lir::{BinaryOp, LocalId, Operand, Operation, RuntimeError, Type},
    source::Position,
};

impl FunctionLowering<'_> {
    pub(super) fn checked_float_result(
        &mut self,
        pair: Operand,
        ty: Type,
        position: Position,
    ) -> Operand {
        let status = self.field_load(pair.into(), 1, Type::Int);
        let invalid = self.binary(
            crate::lir::BinaryOp::Equal,
            status,
            Operand::Int(1),
            Type::Bool,
        );
        let message = if ty == Type::Float {
            "invalid Float"
        } else {
            "Float precision must be in 0..1000 inclusive"
        };
        self.fail_if(
            invalid,
            RuntimeError::AssertionFailed(position, message.into()),
        );
        if ty == Type::Float {
            let range = self.binary(
                crate::lir::BinaryOp::Equal,
                status,
                Operand::Int(2),
                Type::Bool,
            );
            self.fail_if(
                range,
                RuntimeError::AssertionFailed(position, "Float out of range".into()),
            );
        }
        self.field_load(pair.into(), 0, ty)
    }
    pub(super) fn read_value(
        &mut self,
        destination: LocalId,
        reader: &crate::hir::Reader,
        position: Position,
    ) {
        use crate::hir::Reader;
        match reader {
            Reader::Float(parser) => {
                let token = self.local(Type::Str);
                self.read_text(
                    token,
                    position,
                    false,
                    RuntimeError::AssertionFailed(position, "invalid Float".into()),
                );
                let pair = self.local(self.storage.ty(&crate::hir::Type::Tuple(
                    [crate::hir::Type::Float, crate::hir::Type::Int].into(),
                )));
                let function = crate::lir::FunctionId(parser.0);
                let argument = self.value_argument(*parser, 0, Operand::Local(token));
                self.operations.push(Operation::Call {
                    function,
                    arguments: vec![argument],
                    destination: Some(pair),
                });
                let value = self.checked_float_result(Operand::Local(pair), Type::Float, position);
                self.operations
                    .push(Operation::Assign { destination, value });
            }
            Reader::Token => match self.locals[destination.0] {
                Type::Int => self.read_integer(destination, position),
                Type::Int128 => {
                    let token = self.local(Type::Str);
                    self.read_text(
                        token,
                        position,
                        false,
                        RuntimeError::InvalidInt128(position),
                    );
                    let value = self.parse_decimal(Operand::Local(token), Type::Int128, position);
                    self.operations
                        .push(Operation::Assign { destination, value });
                }

                Type::Char => self.read_char(destination, position),
                Type::Bool => self.read_bool(destination, position),
                Type::Str => self.read_string(destination, position, false),
                _ => unreachable!("typed token reader"),
            },
            Reader::Function(id) => self.operations.push(Operation::Call {
                function: crate::lir::FunctionId(id.0),
                arguments: vec![],
                destination: Some(destination),
            }),
            Reader::Tuple(items) => {
                let fields = items
                    .iter()
                    .map(|(ty, reader)| {
                        let slot = self.local(self.storage.ty(ty));
                        self.read_value(slot, reader, position);
                        Operand::Local(slot)
                    })
                    .collect();
                self.operations.push(Operation::Record {
                    destination,
                    fields,
                });
            }
        }
    }

    fn read_integer(&mut self, destination: LocalId, position: Position) {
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

    fn read_char(&mut self, destination: LocalId, position: Position) {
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
        self.operations
            .push(Operation::TruncateToChar { destination, value });
    }

    pub(super) fn read_string(&mut self, destination: LocalId, position: Position, line: bool) {
        let invalid = if line {
            RuntimeError::NonAsciiInput(position)
        } else {
            RuntimeError::InvalidStringInput(position)
        };
        self.read_text(destination, position, line, invalid);
    }

    fn read_text(
        &mut self,
        destination: LocalId,
        position: Position,
        line: bool,
        invalid: RuntimeError,
    ) {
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
                invalid,
                RuntimeError::StringAllocation(position),
            ],
        );
    }

    fn read_bool(&mut self, destination: LocalId, position: Position) {
        let text = self.local(Type::Str);
        self.read_text(
            text,
            position,
            false,
            RuntimeError::InvalidBooleanInput(position),
        );
        let text = Operand::Local(text);
        let length = self.vector_length(text);
        let too_long = self.binary(BinaryOp::GreaterThan, length, Operand::Int(5), Type::Bool);
        self.fail_if(too_long, RuntimeError::InvalidBooleanInput(position));

        // Pack at most five bytes into an Int. The leading 1 distinguishes leading NULs.
        let key = self.local(Type::Int);
        self.operations.push(Operation::Assign {
            destination: key,
            value: Operand::Int(1),
        });
        self.vector_each(length, |this, index| {
            let byte = this.vector_load(text, index);
            let wide = this.extend_to_int(byte);
            let shifted = this.binary(
                BinaryOp::ShiftLeft,
                Operand::Local(key),
                Operand::Int(8),
                Type::Int,
            );
            this.operations.push(Operation::Binary {
                destination: key,
                op: BinaryOp::BitOr,
                left: shifted,
                right: wide,
            });
        });
        let mut matches = |tokens: &[&[u8]]| {
            let mut result = Operand::Bool(false);
            for token in tokens {
                let packed = token
                    .iter()
                    .fold(1i64, |n, byte| (n << 8) | i64::from(*byte));
                let equal = self.binary(
                    BinaryOp::Equal,
                    Operand::Local(key),
                    Operand::Int(packed),
                    Type::Bool,
                );
                result = self.binary(BinaryOp::BoolOr, result, equal, Type::Bool);
            }
            result
        };
        let yes = matches(&[b"Yes", b"true", b"1"]);
        let no = matches(&[b"No", b"false", b"0"]);
        let valid = self.binary(BinaryOp::BoolOr, yes, no, Type::Bool);
        let invalid = self.binary(BinaryOp::Equal, valid, Operand::Bool(false), Type::Bool);
        self.fail_if(invalid, RuntimeError::InvalidBooleanInput(position));
        self.operations.push(Operation::Assign {
            destination,
            value: yes,
        });
    }

    pub(super) fn flush_before_input(&mut self) {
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
