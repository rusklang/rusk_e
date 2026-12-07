use super::FunctionLowering;
use crate::{
    hir,
    lir::{BinaryOp, LocalId, Operand, Operation, Terminator, Type},
};

impl FunctionLowering<'_> {
    pub(super) fn match_arms<T>(
        &mut self,
        branches: &hir::Match<T>,
        mut emit_body: impl FnMut(&mut Self, &T) -> bool,
    ) -> bool {
        let source = self.value(&branches.subject);
        let subject = self.snapshot(source);
        let mut join = None;
        for (index, arm) in branches.arms.iter().enumerate() {
            let matched = self.match_pattern(subject, &arm.pattern);
            let next = if index + 1 < branches.arms.len() {
                let success = self.new_block();
                let next = self.new_block();
                self.branch(matched, success, next);
                self.start_block(success);
                if let Some(guard) = &arm.guard {
                    let value = self.value(guard);
                    let body = self.new_block();
                    self.branch(value, body, next);
                    self.start_block(body);
                }
                Some(next)
            } else {
                // Exhaustiveness guarantees the last pattern succeeds on the remaining values.
                debug_assert!(arm.guard.is_none());
                None
            };
            if emit_body(self, &arm.body) {
                let done = *join.get_or_insert_with(|| self.new_block());
                self.end_block(Terminator::Jump(done));
            }
            if let Some(next) = next {
                self.start_block(next);
            }
        }
        if let Some(done) = join {
            self.start_block(done);
        }
        join.is_some()
    }

    pub(super) fn match_pattern(&mut self, subject: Operand, pattern: &hir::Pattern) -> Operand {
        match pattern {
            hir::Pattern::Or(items) => {
                let result = self.local(Type::Bool);
                let done = self.new_block();
                for (index, item) in items.iter().enumerate() {
                    let matched = self.match_pattern(subject, item);
                    self.operations.push(Operation::Assign {
                        destination: result,
                        value: matched,
                    });
                    if index + 1 == items.len() {
                        self.end_block(Terminator::Jump(done));
                    } else {
                        let next = self.new_block();
                        self.branch(matched, done, next);
                        self.start_block(next);
                    }
                }
                self.start_block(done);
                Operand::Local(result)
            }
            hir::Pattern::Fields(items) => {
                let mut matched = Operand::Bool(true);
                for (i, (ty, pattern)) in items.iter().enumerate() {
                    if matches!(pattern, hir::Pattern::Wildcard) {
                        continue;
                    }
                    let field = self.field_load(subject.into(), i, self.storage.ty(ty));
                    let test = self.match_pattern(field, pattern);
                    matched = if matches!(matched, Operand::Bool(true)) {
                        test
                    } else if matches!(test, Operand::Bool(true)) {
                        matched
                    } else {
                        self.binary(BinaryOp::BoolAnd, matched, test, Type::Bool)
                    };
                }
                matched
            }
            hir::Pattern::Bind(id) => {
                self.operations.push(Operation::Assign {
                    destination: LocalId(id.0),
                    value: subject,
                });
                Operand::Bool(true)
            }
            hir::Pattern::Wildcard => Operand::Bool(true),
            hir::Pattern::Literal(literal) => {
                let value = self.value(literal);
                self.compare(hir::ComparisonOp::Equal, subject, value)
            }
            hir::Pattern::None => {
                let length = self.vector_length(subject);
                self.binary(BinaryOp::Equal, length, Operand::Int(0), Type::Bool)
            }
            hir::Pattern::Some(inner) => self.match_some(subject, inner),
            hir::Pattern::Variant {
                index,
                element,
                inner,
            } => {
                let ty = self.storage.ty(&hir::Type::option_of(element.clone()));
                let field = self.field_load(subject.into(), *index, ty);
                self.match_some(field, inner)
            }
        }
    }

    fn match_some(&mut self, subject: Operand, inner: &hir::Pattern) -> Operand {
        let length = self.vector_length(subject);
        let present = self.binary(BinaryOp::NotEqual, length, Operand::Int(0), Type::Bool);
        if matches!(inner, hir::Pattern::Wildcard) {
            return present;
        }
        let result = self.local(Type::Bool);
        self.operations.push(Operation::Assign {
            destination: result,
            value: Operand::Bool(false),
        });
        let bind = self.new_block();
        let done = self.new_block();
        self.branch(present, bind, done);
        self.start_block(bind);
        let item = self.vector_load(subject, Operand::Int(0));
        let matched = self.match_pattern(item, inner);
        self.operations.push(Operation::Assign {
            destination: result,
            value: matched,
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(result)
    }
}
