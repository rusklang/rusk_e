use super::FunctionLowering;
use crate::{
    hir,
    lir::{LocalId, Operand, Operation, Terminator, Type},
    source::Position,
};

impl FunctionLowering<'_> {
    pub(super) fn store_option(
        &mut self,
        dest: LocalId,
        payload: Option<Operand>,
        position: Position,
    ) {
        self.vector_allocate(dest, Operand::Int(i64::from(payload.is_some())), position);
        if let Some(value) = payload {
            self.operations.push(Operation::VectorStore {
                vector: Operand::Local(dest).into(),
                index: Operand::Int(0),
                value,
            });
        }
    }

    pub(super) fn try_read(
        &mut self,
        element: Type,
        reader: &hir::Reader,
        position: Position,
    ) -> Operand {
        self.flush_before_input();
        let present = self.local(Type::Bool);
        self.operations.push(Operation::HasToken {
            destination: present,
        });
        let dest = self.local(Type::vector_of(element));
        let read = self.new_block();
        let empty = self.new_block();
        let done = self.new_block();
        self.branch(Operand::Local(present), read, empty);
        self.start_block(read);
        let item = self.local(element);
        self.read_value(item, reader, position);
        self.store_option(dest, Some(Operand::Local(item)), position);
        self.end_block(Terminator::Jump(done));
        self.start_block(empty);
        self.store_option(dest, None, position);
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(dest)
    }
}
