use super::FunctionLowering;
use crate::{
    hir,
    lir::{BinaryOp, LocalId, Operand, Operation, RuntimeError, Terminator, Type},
    source::Position,
};

impl FunctionLowering {
    pub(super) fn vector_allocate(
        &mut self,
        destination: LocalId,
        length: Operand,
        position: Position,
    ) {
        let negative = self.binary(BinaryOp::LessThan, length, Operand::Int(0), Type::Bool);
        self.fail_if(negative, RuntimeError::NegativeVectorLength(position));
        let failed = self.local(Type::Bool);
        self.operations.push(Operation::VectorAllocate {
            destination,
            length,
            failed,
        });
        let error = if self.locals[destination.0] == Type::Str {
            RuntimeError::StringAllocation(position)
        } else {
            RuntimeError::VectorAllocation(position)
        };
        self.fail_if(Operand::Local(failed), error);
    }

    pub(super) fn read_vector(
        &mut self,
        destination: LocalId,
        length: Operand,
        position: Position,
    ) {
        self.vector_allocate(destination, length, position);
        let vector = Operand::Local(destination);
        let element = self.locals[destination.0]
            .sequence_element()
            .expect("expected array input");
        let slot = self.local(element);
        self.vector_each(length, |this, index| {
            this.read_scalar(slot, position);
            this.operations.push(Operation::VectorStore {
                vector,
                index,
                value: Operand::Local(slot),
            });
        });
    }

    pub(super) fn vector_literal(
        &mut self,
        ty: Type,
        elements: &[hir::Value],
        position: Position,
    ) -> Operand {
        let destination = self.local(ty);
        self.vector_allocate(destination, Operand::Int(elements.len() as i64), position);
        let vector = Operand::Local(destination);
        for (index, element) in elements.iter().enumerate() {
            let value = self.value(element);
            self.operations.push(Operation::VectorStore {
                vector,
                index: Operand::Int(index as i64),
                value,
            });
        }
        vector
    }

    pub(super) fn string_literal(&mut self, bytes: &[u8], position: Position) -> Operand {
        let destination = self.local(Type::Str);
        self.vector_allocate(destination, Operand::Int(bytes.len() as i64), position);
        let vector = Operand::Local(destination);
        for (index, byte) in bytes.iter().copied().enumerate() {
            self.operations.push(Operation::VectorStore {
                vector,
                index: Operand::Int(index as i64),
                value: Operand::Char(byte),
            });
        }
        vector
    }

    pub(super) fn single_character_string(
        &mut self,
        value: Operand,
        position: Position,
    ) -> Operand {
        let dest = self.local(Type::Str);
        self.vector_allocate(dest, Operand::Int(1), position);
        let string = Operand::Local(dest);
        self.operations.push(Operation::VectorStore {
            vector: string,
            index: Operand::Int(0),
            value,
        });
        string
    }

    pub(super) fn concatenate(
        &mut self,
        left: Operand,
        right: Operand,
        position: Position,
    ) -> Operand {
        let left_len = self.vector_length(left);
        let right_len = self.vector_length(right);
        let length = self.checked(crate::lir::CheckedOp::Add, left_len, right_len, position);
        let dest = self.local(left.ty(&self.locals));
        self.vector_allocate(dest, length, position);
        let result = Operand::Local(dest);
        self.vector_each(left_len, |this, index| {
            let value = this.vector_load(left, index);
            this.operations.push(Operation::VectorStore {
                vector: result,
                index,
                value,
            });
        });
        self.vector_each(right_len, |this, index| {
            let value = this.vector_load(right, index);
            let index = this.binary(BinaryOp::Add, left_len, index, Type::Int);
            this.operations.push(Operation::VectorStore {
                vector: result,
                index,
                value,
            });
        });
        result
    }

    pub(super) fn repeat_vector(
        &mut self,
        ty: Type,
        value: &hir::Value,
        length: &hir::Value,
        position: Position,
    ) -> Operand {
        let value = self.value_before(value, length);
        let length = self.value(length);
        let destination = self.local(ty);
        self.vector_allocate(destination, length, position);
        let vector = Operand::Local(destination);
        self.vector_each(length, |this, index| {
            this.operations.push(Operation::VectorStore {
                vector,
                index,
                value,
            });
        });
        vector
    }

    pub(super) fn vector_push(&mut self, vector: LocalId, value: Operand, position: Position) {
        let failed = self.local(Type::Bool);
        self.operations.push(Operation::VectorPush {
            vector,
            value,
            failed,
        });
        let error = if self.locals[vector.0] == Type::Str {
            RuntimeError::StringAllocation(position)
        } else {
            RuntimeError::VectorAllocation(position)
        };
        self.fail_if(Operand::Local(failed), error);
    }

    pub(super) fn vector_pop(&mut self, vector: Operand, position: Position) -> Operand {
        let length = self.vector_length(vector);
        let empty = self.binary(BinaryOp::Equal, length, Operand::Int(0), Type::Bool);
        self.fail_if(empty, RuntimeError::EmptyVectorPop(position));
        let length = self.binary(BinaryOp::Sub, length, Operand::Int(1), Type::Int);
        let value = self.vector_load(vector, length);
        self.operations
            .push(Operation::VectorSetLength { vector, length });
        value
    }

    pub(super) fn vector_length(&mut self, vector: Operand) -> Operand {
        let destination = self.local(Type::Int);
        self.operations.push(Operation::VectorLength {
            destination,
            vector,
        });
        Operand::Local(destination)
    }

    pub(super) fn checked_index(
        &mut self,
        vector: Operand,
        index: Operand,
        position: Position,
    ) -> Operand {
        let length = self.vector_length(vector);
        let negative = self.binary(BinaryOp::LessThan, index, Operand::Int(0), Type::Bool);
        let from_end = self.binary(BinaryOp::Add, length, index, Type::Int);
        let normalized = self.local(Type::Int);
        self.operations.push(Operation::Select {
            destination: normalized,
            condition: negative,
            if_true: from_end,
            if_false: index,
        });
        let index = Operand::Local(normalized);
        self.check_index_bounds(vector, index, length, position);
        index
    }

    pub(super) fn check_index_bounds(
        &mut self,
        vector: Operand,
        index: Operand,
        length: Operand,
        position: Position,
    ) {
        let error = if vector.ty(&self.locals) == Type::Str {
            RuntimeError::StringIndexOutOfRange(position)
        } else {
            RuntimeError::IndexOutOfRange(position)
        };
        let outside = self.binary(BinaryOp::UnsignedGreaterEqual, index, length, Type::Bool);
        self.fail_if(outside, error);
    }

    pub(super) fn vector_load(&mut self, vector: Operand, index: Operand) -> Operand {
        let element = vector
            .ty(&self.locals)
            .sequence_element()
            .expect("expected a sequence");
        let destination = self.local(element);
        self.operations.push(Operation::VectorLoad {
            destination,
            vector,
            index,
        });
        Operand::Local(destination)
    }

    pub(super) fn write_vector(&mut self, vector: Operand) {
        let length = self.vector_length(vector);
        self.vector_each(length, |this, index| {
            let needs_space = this.binary(BinaryOp::NotEqual, index, Operand::Int(0), Type::Bool);
            let space = this.new_block();
            let number = this.new_block();
            this.branch(needs_space, space, number);
            this.start_block(space);
            this.write_text(" ");
            this.end_block(Terminator::Jump(number));
            this.start_block(number);
            let value = this.vector_load(vector, index);
            this.write(value);
        });
    }

    pub(super) fn write_string(&mut self, string: Operand) {
        let length = self.vector_length(string);
        self.vector_each(length, |this, index| {
            let byte = this.vector_load(string, index);
            this.write(byte);
        });
    }

    pub(super) fn vector_each(&mut self, length: Operand, body: impl FnOnce(&mut Self, Operand)) {
        let cursor = self.local(Type::Int);
        let index = Operand::Local(cursor);
        self.operations.push(Operation::Assign {
            destination: cursor,
            value: Operand::Int(0),
        });
        let test = self.new_block();
        let next = self.new_block();
        let done = self.new_block();
        self.end_block(Terminator::Jump(test));
        self.start_block(test);
        let more = self.binary(BinaryOp::LessThan, index, length, Type::Bool);
        self.branch(more, next, done);
        self.start_block(next);
        body(self, index);
        self.operations.push(Operation::Binary {
            destination: cursor,
            op: BinaryOp::Add,
            left: index,
            right: Operand::Int(1),
        });
        self.end_block(Terminator::Jump(test));
        self.start_block(done);
    }
}
