use super::FunctionLowering;
use crate::lir::PathStep;
use crate::{
    hir,
    lir::{BinaryOp, LocalId, Operand, Operation, RuntimeError, SequencePath, Terminator, Type},
    source::Position,
};

impl FunctionLowering<'_> {
    pub(super) fn vector_allocate(
        &mut self,
        destination: LocalId,
        length: Operand,
        position: Position,
    ) {
        self.check_vector_length(length, position);
        self.allocate_sequence(destination, length, position);
    }

    fn check_vector_length(&mut self, length: Operand, position: Position) {
        let negative = self.binary(BinaryOp::LessThan, length, Operand::Int(0), Type::Bool);
        self.fail_if(negative, RuntimeError::NegativeVectorLength(position));
    }

    fn allocate_sequence(&mut self, destination: LocalId, length: Operand, position: Position) {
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
        lengths: &[Operand],
        reader: &hir::Reader,
        position: Position,
    ) {
        for &length in lengths {
            self.check_vector_length(length, position);
        }
        self.read_vector_rows(destination, lengths, reader, position);
    }

    fn read_vector_rows(
        &mut self,
        destination: LocalId,
        lengths: &[Operand],
        reader: &hir::Reader,
        position: Position,
    ) {
        let (&length, inner) = lengths.split_first().expect("one length per vector layer");
        self.allocate_sequence(destination, length, position);
        let vector = Operand::Local(destination);
        let element = self.locals[destination.0]
            .sequence_element()
            .expect("expected array input");
        let slot = self.local(element);
        self.vector_each(length, |this, index| {
            if inner.is_empty() {
                this.read_value(slot, reader, position);
            } else {
                this.read_vector_rows(slot, inner, reader, position);
            }
            this.operations.push(Operation::VectorStore {
                vector: vector.into(),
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
                vector: vector.into(),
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
                vector: vector.into(),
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
            vector: string.into(),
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
                vector: result.into(),
                index,
                value,
            });
        });
        self.vector_each(right_len, |this, index| {
            let value = this.vector_load(right, index);
            let index = this.binary(BinaryOp::Add, left_len, index, Type::Int);
            this.operations.push(Operation::VectorStore {
                vector: result.into(),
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
                vector: vector.into(),
                index,
                value,
            });
        });
        vector
    }

    pub(super) fn vector_push(&mut self, vector: LocalId, value: Operand, position: Position) {
        self.push_path(Operand::Local(vector).into(), value, position);
    }

    pub(super) fn push_path(&mut self, vector: SequencePath, value: Operand, position: Position) {
        let ty = vector.ty(&self.locals);
        let failed = self.local(Type::Bool);
        self.operations.push(Operation::VectorPush {
            vector,
            value,
            failed,
        });
        let error = if ty == Type::Str {
            RuntimeError::StringAllocation(position)
        } else {
            RuntimeError::VectorAllocation(position)
        };
        self.fail_if(Operand::Local(failed), error);
    }

    pub(super) fn vector_pop(&mut self, vector: SequencePath, position: Position) -> Operand {
        let length = self.path_length(&vector);
        let empty = self.binary(BinaryOp::Equal, length, Operand::Int(0), Type::Bool);
        self.fail_if(empty, RuntimeError::EmptyVectorPop(position));
        let length = self.binary(BinaryOp::Sub, length, Operand::Int(1), Type::Int);
        let value = self.path_load(&vector, length);
        self.operations
            .push(Operation::VectorSetLength { vector, length });
        value
    }

    pub(super) fn vector_length(&mut self, vector: Operand) -> Operand {
        self.path_length(&vector.into())
    }

    pub(super) fn path_length(&mut self, path: &SequencePath) -> Operand {
        let destination = self.local(Type::Int);
        self.operations.push(Operation::VectorLength {
            destination,
            vector: path.clone(),
        });
        Operand::Local(destination)
    }

    pub(super) fn checked_index(
        &mut self,
        path: &SequencePath,
        index: Operand,
        position: Position,
    ) -> Operand {
        let length = self.path_length(path);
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
        self.check_index_bounds(path.ty(&self.locals), index, length, position);
        index
    }

    fn check_index_bounds(
        &mut self,
        ty: Type,
        index: Operand,
        length: Operand,
        position: Position,
    ) {
        let error = if ty == Type::Str {
            RuntimeError::StringIndexOutOfRange(position)
        } else {
            RuntimeError::IndexOutOfRange(position)
        };
        let outside = self.binary(BinaryOp::UnsignedGreaterEqual, index, length, Type::Bool);
        self.fail_if(outside, error);
    }

    pub(super) fn vector_load(&mut self, vector: Operand, index: Operand) -> Operand {
        self.path_load(&vector.into(), index)
    }

    pub(super) fn path_load(&mut self, vector: &SequencePath, index: Operand) -> Operand {
        let element = vector
            .ty(&self.locals)
            .sequence_element()
            .expect("expected a sequence");
        let destination = self.local(element);
        self.operations.push(Operation::VectorLoad {
            destination,
            vector: vector.clone(),
            index,
        });
        Operand::Local(destination)
    }

    pub(super) fn index_path(&mut self, value: &hir::Value) -> SequencePath {
        enum Step<'a> {
            Index(&'a hir::Value, Position),
            Field(usize, Type),
        }
        let mut base = value;
        let mut steps = Vec::new();
        loop {
            match base {
                hir::Value::Index {
                    vector,
                    index,
                    position,
                    ..
                } => {
                    steps.push(Step::Index(index, *position));
                    base = vector;
                }
                hir::Value::Field {
                    receiver,
                    index,
                    ty,
                } => {
                    steps.push(Step::Field(*index, self.storage.ty(ty)));
                    base = receiver;
                }
                _ => break,
            }
        }
        let mut root = self.value(base);
        if let Operand::Local(LocalId(id)) = root
            && id < self.named_locals
            && steps
                .iter()
                .any(|s| matches!(s,Step::Index(expr,_) if expr.may_write(hir::LocalId(id))))
        {
            root = self.snapshot(root);
        }
        let mut path: SequencePath = root.into();
        for step in steps.into_iter().rev() {
            let step = match step {
                Step::Index(expr, pos) => {
                    let raw = self.value(expr);
                    PathStep::Index(self.checked_index(&path, raw, pos))
                }
                Step::Field(index, ty) => PathStep::Field { index, ty },
            };
            path.indices.push(step);
        }
        path
    }

    pub(super) fn indexed_value(&mut self, value: &hir::Value) -> Operand {
        let mut path = self.index_path(value);
        let last = path.indices.pop().expect("indexed expression");
        let PathStep::Index(index) = last else {
            unreachable!()
        };
        self.path_load(&path, index)
    }

    pub(super) fn field_load(&mut self, record: SequencePath, index: usize, ty: Type) -> Operand {
        let destination = self.local(ty);
        self.operations.push(Operation::FieldLoad {
            destination,
            record,
            index,
        });
        Operand::Local(destination)
    }

    pub(super) fn recheck_path(&mut self, path: &SequencePath, projections: &[hir::Projection]) {
        let mut parent: SequencePath = path.root.into();
        for (&step, projection) in path.indices.iter().zip(projections) {
            if let (PathStep::Index(index), hir::Projection::Index(position, _)) =
                (step, projection)
            {
                let length = self.path_length(&parent);
                self.check_index_bounds(parent.ty(&self.locals), index, length, *position);
            }
            parent.indices.push(step);
        }
    }

    pub(super) fn place_path(
        &mut self,
        root: hir::LocalId,
        projections: &[hir::Projection],
    ) -> SequencePath {
        let mut path: SequencePath = Operand::Local(LocalId(root.0)).into();
        for projection in projections {
            let step = match projection {
                hir::Projection::Index(position, expr) => {
                    let raw = self.value(expr);
                    if expr.may_write(root) {
                        self.recheck_path(&path, projections);
                    }
                    PathStep::Index(self.checked_index(&path, raw, *position))
                }
                hir::Projection::Field { index, ty } => PathStep::Field {
                    index: *index,
                    ty: self.storage.ty(ty),
                },
            };
            path.indices.push(step);
        }
        path
    }

    pub(super) fn set_index(
        &mut self,
        root: hir::LocalId,
        projections: &[hir::Projection],
        compound: Option<hir::IndexUpdate>,
        value: &hir::Value,
        result_slot: Option<LocalId>,
    ) {
        let mut path = self.place_path(root, projections);
        let last = path.indices.pop().expect("assignment projection");
        let left = compound.map(|_| match last {
            PathStep::Index(i) => self.path_load(&path, i),
            PathStep::Field { index, ty } => self.field_load(path.clone(), index, ty),
        });
        if let (Some(hir::IndexUpdate::Capture(destination)), Some(previous)) = (compound, left) {
            self.operations.push(Operation::Assign {
                destination: LocalId(destination.0),
                value: previous,
            });
        }
        let right = self.value(value);
        let mut store = |this: &mut Self, result| {
            if value.may_write(root) {
                path.indices.push(last);
                this.recheck_path(&path, projections);
                path.indices.pop();
            }
            this.operations.push(match last {
                PathStep::Index(index) => Operation::VectorStore {
                    vector: path.clone(),
                    index,
                    value: result,
                },
                PathStep::Field { index, .. } => Operation::FieldStore {
                    record: path.clone(),
                    index,
                    value: result,
                },
            });
        };
        if let (Some(hir::IndexUpdate::Builtin(op, position)), Some(left)) = (compound, left) {
            self.update_integer(op, left, right, position, store);
        } else {
            store(self, right);
        }
        if let Some(destination) = result_slot {
            if value.may_write(root) {
                path.indices.push(last);
                self.recheck_path(&path, projections);
                path.indices.pop();
            }
            let value = match last {
                PathStep::Index(i) => self.path_load(&path, i),
                PathStep::Field { index, ty } => self.field_load(path, index, ty),
            };
            self.operations
                .push(Operation::Assign { destination, value });
        }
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
