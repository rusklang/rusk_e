use super::FunctionLowering;
use crate::{
    hir,
    lir::{Operand, Operation, Terminator, Type},
};

impl FunctionLowering {
    // The result indicates whether there is a block that can accept the next statement.
    pub(super) fn while_statement(
        &mut self,
        condition: &hir::Value,
        body: &[hir::Statement],
    ) -> bool {
        if matches!(condition, hir::Value::Bool(false)) {
            return true;
        }
        let test = self.new_block();
        let body_target = self.new_block();
        self.end_block(Terminator::Jump(test));

        self.start_block(test);
        let condition = self.value(condition);
        let done = if matches!(condition, Operand::Bool(true)) {
            self.end_block(Terminator::Jump(body_target));
            None
        } else {
            let done = self.new_block();
            self.branch(condition, body_target, done);
            Some(done)
        };

        self.start_block(body_target);
        if self.statements(body) {
            self.end_block(Terminator::Jump(test));
        }

        if let Some(done) = done {
            self.start_block(done);
            true
        } else {
            false
        }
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
