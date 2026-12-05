use super::FunctionLowering;
use crate::{
    hir,
    lir::{BinaryOp, BlockId, LocalId, Operand, Operation, Terminator, Type},
};

pub(super) struct LoopTargets {
    pub(super) continue_target: BlockId,
    pub(super) break_target: Option<BlockId>,
}

impl FunctionLowering {
    // The result indicates whether there is a block that can accept the next statement.
    pub(super) fn while_statement(
        &mut self,
        test_after_body: bool,
        condition: &hir::Value,
        body: &[hir::Statement],
        else_block: &[hir::Statement],
    ) -> bool {
        if !test_after_body && matches!(condition, hir::Value::Bool(false)) {
            return self.statements(else_block);
        }

        let test = self.new_block();
        let body_target = self.new_block();
        let can_test = !test_after_body || hir::flow(body).reaches_test();
        let natural_exit =
            (can_test && !matches!(condition, hir::Value::Bool(true))).then(|| self.new_block());
        let done = self.loop_join(body, else_block, natural_exit);
        self.end_block(Terminator::Jump(if test_after_body {
            body_target
        } else {
            test
        }));

        self.start_block(test);
        if let Some(exit) = natural_exit {
            let condition = self.value(condition);
            self.branch(condition, body_target, exit);
        } else {
            self.end_block(Terminator::Jump(body_target));
        }

        self.start_block(body_target);
        self.loop_body(body, test, done);
        self.finish_loop(natural_exit, else_block, done)
    }

    pub(super) fn for_statement(
        &mut self,
        variable: LocalId,
        source: &hir::ForSource,
        body: &[hir::Statement],
        else_block: &[hir::Statement],
    ) -> bool {
        let cursor = self.local(Type::Int);
        let (sequence, limit) = match source {
            hir::ForSource::Range { start, end } => {
                let first = self.value(start);
                self.operations.push(Operation::Assign {
                    destination: cursor,
                    value: first,
                });
                let end = self.value(end);
                (None, self.snapshot(end))
            }
            hir::ForSource::Sequence(source) => {
                let value = self.value(source);
                let sequence = self.snapshot(value);
                self.operations.push(Operation::Assign {
                    destination: cursor,
                    value: Operand::Int(0),
                });
                (Some(sequence), self.vector_length(sequence))
            }
        };

        let test = self.new_block();
        let body_target = self.new_block();
        let step = self.new_block();
        let natural_exit = self.new_block();
        let done = self.loop_join(body, else_block, Some(natural_exit));
        self.end_block(Terminator::Jump(test));

        self.start_block(test);
        let more = self.binary(
            BinaryOp::LessThan,
            Operand::Local(cursor),
            limit,
            Type::Bool,
        );
        self.branch(more, body_target, natural_exit);

        self.start_block(body_target);
        let index = Operand::Local(cursor);
        let value = sequence.map_or(index, |seq| self.vector_load(seq, index));
        self.operations.push(Operation::Assign {
            destination: variable,
            value,
        });
        self.loop_body(body, step, done);

        self.start_block(step);
        // The successful test guarantees cursor + 1 fits in Int.
        self.operations.push(Operation::Binary {
            destination: cursor,
            op: BinaryOp::Add,
            left: Operand::Local(cursor),
            right: Operand::Int(1),
        });
        self.end_block(Terminator::Jump(test));
        self.finish_loop(Some(natural_exit), else_block, done)
    }

    fn loop_join(
        &mut self,
        body: &[hir::Statement],
        else_block: &[hir::Statement],
        natural_exit: Option<BlockId>,
    ) -> Option<BlockId> {
        (hir::flow(body).breaks || (natural_exit.is_some() && hir::flow(else_block).next))
            .then(|| self.new_block())
    }

    fn loop_body(
        &mut self,
        body: &[hir::Statement],
        continue_target: BlockId,
        done: Option<BlockId>,
    ) {
        self.loops.push(LoopTargets {
            continue_target,
            break_target: done,
        });
        if self.statements(body) {
            self.end_block(Terminator::Jump(continue_target));
        }
        self.loops.pop();
    }

    fn finish_loop(
        &mut self,
        natural_exit: Option<BlockId>,
        else_block: &[hir::Statement],
        done: Option<BlockId>,
    ) -> bool {
        if let Some(exit) = natural_exit {
            self.start_block(exit);
            if self.statements(else_block) {
                self.end_block(Terminator::Jump(
                    done.expect("a falling-through loop requires an exit"),
                ));
            }
        }
        if let Some(done) = done {
            self.start_block(done);
        }
        done.is_some()
    }

    pub(super) fn if_expression(
        &mut self,
        condition: &hir::Value,
        then_value: &hir::Value,
        else_value: &hir::Value,
        result: Type,
    ) -> Operand {
        let condition = self.value(condition);
        if let Operand::Bool(value) = condition {
            return self.value(if value { then_value } else { else_value });
        }

        let destination = self.local(result);
        let then_target = self.new_block();
        let else_target = self.new_block();
        let done = self.new_block();
        self.branch(condition, then_target, else_target);

        for (target, value) in [(then_target, then_value), (else_target, else_value)] {
            self.start_block(target);
            let value = self.value(value);
            self.operations
                .push(Operation::Assign { destination, value });
            self.end_block(Terminator::Jump(done));
        }
        self.start_block(done);
        Operand::Local(destination)
    }

    pub(super) fn if_statement(
        &mut self,
        condition: &hir::Value,
        then_block: &[hir::Statement],
        else_block: &[hir::Statement],
    ) -> bool {
        let condition = self.value(condition);
        if let Operand::Bool(value) = condition {
            return self.statements(if value { then_block } else { else_block });
        }

        let then_target = self.new_block();
        let else_target = self.new_block();
        self.branch(condition, then_target, else_target);

        self.start_block(then_target);
        let mut join = None;
        if self.statements(then_block) {
            let done = self.new_block();
            self.end_block(Terminator::Jump(done));
            join = Some(done);
        }

        self.start_block(else_target);
        if self.statements(else_block) {
            let done = *join.get_or_insert_with(|| self.new_block());
            self.end_block(Terminator::Jump(done));
        }

        if let Some(done) = join {
            self.start_block(done);
            true
        } else {
            false
        }
    }
}
