use super::FunctionLowering;
use crate::{
    hir,
    lir::{BinaryOp, LocalId, Operand, Operation, Terminator, Type},
};

impl FunctionLowering {
    pub(super) fn match_pattern(&mut self, subject: Operand, pattern: &hir::Pattern) -> Operand {
        match pattern {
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
            hir::Pattern::Some(inner) => {
                let length = self.vector_length(subject);
                let present = self.binary(BinaryOp::NotEqual, length, Operand::Int(0), Type::Bool);
                if matches!(inner.as_ref(), hir::Pattern::Wildcard) {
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
    }
}
