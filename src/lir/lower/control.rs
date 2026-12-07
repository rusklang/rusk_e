use super::FunctionLowering;
use crate::{
    hir,
    lir::{BinaryOp, BlockId, LocalId, Operand, Operation, RuntimeError, Terminator, Type},
};

pub(super) struct LoopTargets {
    pub(super) continue_target: BlockId,
    pub(super) break_target: Option<BlockId>,
}

impl FunctionLowering<'_> {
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
        let done = if can_test && hir::value_flow(condition).breaks_current_loop() {
            Some(self.new_block())
        } else {
            self.loop_join(body, else_block, natural_exit)
        };
        self.end_block(Terminator::Jump(if test_after_body {
            body_target
        } else {
            test
        }));

        self.start_block(test);
        if let Some(exit) = natural_exit {
            self.loops.push(LoopTargets {
                continue_target: test,
                break_target: done,
            });
            let condition = self.value(condition);
            self.loops.pop();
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
        let (sequence, first, limit, stride, reverse) = match source {
            hir::ForSource::Range {
                start,
                end,
                step,
                reverse,
            } => {
                let start = self.value(start);
                let first = self.snapshot(start);
                let end = self.value(end);
                let limit = self.snapshot(end);
                let stride = if let Some((step, position)) = step {
                    let step = self.value(step);
                    let stride = self.snapshot(step);
                    let invalid =
                        self.binary(BinaryOp::LessEqual, stride, Operand::Int(0), Type::Bool);
                    self.fail_if(invalid, RuntimeError::InvalidRangeStep(*position));
                    stride
                } else {
                    Operand::Int(1)
                };
                (None, first, limit, stride, *reverse)
            }
            hir::ForSource::Sequence(source) => {
                let value = self.value(source);
                let sequence = self.snapshot(value);
                (
                    Some(sequence),
                    Operand::Int(0),
                    self.vector_length(sequence),
                    Operand::Int(1),
                    false,
                )
            }
        };
        let cursor = self.local(Type::Int);
        let initialize = self.new_block();
        let body_target = self.new_block();
        let test = self.new_block();
        let advance = self.new_block();
        let natural_exit = self.new_block();
        let done = self.loop_join(body, else_block, Some(natural_exit));
        let nonempty = self.binary(BinaryOp::LessThan, first, limit, Type::Bool);
        self.branch(nonempty, initialize, natural_exit);

        self.start_block(initialize);
        let high = self.binary(BinaryOp::Sub, limit, Operand::Int(1), Type::Int);
        let last = if matches!(stride, Operand::Int(1)) {
            high
        } else {
            // The distance between signed endpoints can span the entire unsigned domain.
            let span = self.binary(BinaryOp::Sub, high, first, Type::Int);
            let remainder = self.binary(BinaryOp::UnsignedRem, span, stride, Type::Int);
            self.binary(BinaryOp::Sub, high, remainder, Type::Int)
        };
        let (initial, final_value, update) = if reverse {
            (last, first, BinaryOp::Sub)
        } else {
            (first, last, BinaryOp::Add)
        };
        self.operations.push(Operation::Assign {
            destination: cursor,
            value: initial,
        });
        self.end_block(Terminator::Jump(body_target));

        self.start_block(body_target);
        let index = Operand::Local(cursor);
        let value = sequence.map_or(index, |seq| self.vector_load(seq, index));
        self.operations.push(Operation::Assign {
            destination: variable,
            value,
        });
        self.loop_body(body, test, done);

        self.start_block(test);
        let finished = self.binary(BinaryOp::Equal, index, final_value, Type::Bool);
        self.branch(finished, natural_exit, advance);
        self.start_block(advance);
        self.operations.push(Operation::Binary {
            destination: cursor,
            op: update,
            left: index,
            right: stride,
        });
        self.end_block(Terminator::Jump(body_target));
        self.finish_loop(Some(natural_exit), else_block, done)
    }

    fn loop_join(
        &mut self,
        body: &[hir::Statement],
        else_block: &[hir::Statement],
        natural_exit: Option<BlockId>,
    ) -> Option<BlockId> {
        (hir::flow(body).breaks_current_loop()
            || (natural_exit.is_some() && hir::flow(else_block).next))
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
