use super::FunctionLowering;
use crate::{
    hir::{ComparisonOp, ComparisonResult, Relation, Value},
    lir::{
        BinaryOp, CallArgument, FunctionId, LocalId, Operand, Operation, SequencePath, Terminator,
        Type,
    },
};

impl FunctionLowering<'_> {
    pub(super) fn comparison_chain(
        &mut self,
        left: &Value,
        op: Relation,
        right: &Value,
        rest: &[(Relation, Value)],
    ) -> Operand {
        let left = self.value_before(left, right);
        let (mut middle, mut comparison) = self.step(op, left, right, !rest.is_empty());
        if rest.is_empty() {
            return comparison;
        }

        let result = self.local(Type::Bool);
        let done = self.new_block();
        for (i, (op, next)) in rest.iter().enumerate() {
            self.operations.push(Operation::Assign {
                destination: result,
                value: comparison,
            });
            let more = self.new_block();
            self.branch(comparison, more, done);
            self.start_block(more);
            let left = self.preserve_before(middle, next);
            (middle, comparison) = self.step(*op, left, next, i + 1 < rest.len());
        }
        self.operations.push(Operation::Assign {
            destination: result,
            value: comparison,
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(result)
    }

    fn step(
        &mut self,
        method: Relation,
        left: Operand,
        right: &Value,
        reuse: bool,
    ) -> (Operand, Operand) {
        let right = self.value(right);
        let (function, references, hook_result, position) = match method {
            Relation::Native(op) => return (right, self.compare(op, left, right)),
            Relation::Hook {
                position,
                function,
                references,
                result: hook_result,
            } => (function, references, hook_result, position),
        };
        // Keep a middle operand alive if the hook can mutate its local or consume its
        // temporary sequence. The next comparison must see the value evaluated here.
        let middle = if reuse
            && let Operand::Local(id) = right
            && (method.may_write(crate::hir::LocalId(id.0))
                || (id.0 >= self.named_locals
                    && references[1].is_none()
                    && right.ty(&self.locals).owned()))
        {
            self.copy_operand(right)
        } else {
            right
        };
        let arguments = [left, right]
            .into_iter()
            .zip(references)
            .enumerate()
            .map(|(i, (value, reference))| match reference {
                Some(id) => CallArgument::Ref(LocalId(id.0)),
                None => self.value_argument(function, i, value),
            })
            .collect();
        let destination = self.local(if matches!(hook_result, ComparisonResult::Ordering(_)) {
            Type::Int
        } else {
            Type::Bool
        });
        self.operations.push(Operation::Call {
            position: Some(position),
            function: FunctionId(function.0),
            arguments,
            destination: Some(destination),
        });
        let result = Operand::Local(destination);
        // The three standard Ordering variants have ascending tags; Equal is the middle one.
        let result = match hook_result {
            ComparisonResult::Ordering(op) => self.compare(op, result, Operand::Int(1)),
            ComparisonResult::Predicate => result,
            ComparisonResult::NegatedPredicate => {
                self.binary(BinaryOp::Equal, result, Operand::Bool(false), Type::Bool)
            }
        };
        (middle, result)
    }

    pub(super) fn compare(&mut self, op: ComparisonOp, left: Operand, right: Operand) -> Operand {
        let op = match op {
            ComparisonOp::Equal => BinaryOp::Equal,
            ComparisonOp::NotEqual => BinaryOp::NotEqual,
            ComparisonOp::Less => BinaryOp::LessThan,
            ComparisonOp::LessEqual => BinaryOp::LessEqual,
            ComparisonOp::Greater => BinaryOp::GreaterThan,
            ComparisonOp::GreaterEqual => BinaryOp::GreaterEqual,
        };
        if left.ty(&self.locals).record_leaf().is_some() {
            return self.binary(op, left, right, Type::Bool);
        }
        if left.ty(&self.locals).sequence_element().is_some() {
            let order = self.sequence_order(left.into(), right.into());
            return self.binary(op, order, Operand::Int(0), Type::Bool);
        }
        self.binary(op, left, right, Type::Bool)
    }

    pub(super) fn contains(&mut self, sequence: Operand, needle: Operand) -> Operand {
        let length = self.vector_length(sequence);
        let needle_type = needle.ty(&self.locals);
        if sequence.ty(&self.locals) == Type::Str && needle_type == Type::Str {
            let width = self.vector_length(needle);
            // A negative or zero candidate count skips the loop. The sequence
            // allocation header leaves headroom for the final +1.
            let last = self.binary(BinaryOp::Sub, length, width, Type::Int);
            let candidates = self.binary(BinaryOp::Add, last, Operand::Int(1), Type::Int);
            return self.any_index(candidates, |this, start| {
                let mismatch = this.any_index(width, |this, offset| {
                    let i = this.binary(BinaryOp::Add, start, offset, Type::Int);
                    let a = this.vector_load(sequence, i);
                    let b = this.vector_load(needle, offset);
                    this.binary(BinaryOp::NotEqual, a, b, Type::Bool)
                });
                this.binary(BinaryOp::Equal, mismatch, Operand::Bool(false), Type::Bool)
            });
        }
        self.any_index(length, |this, index| {
            if needle_type.sequence_element().is_some() && needle_type.record_leaf().is_none() {
                let row = SequencePath {
                    root: sequence,
                    indices: vec![crate::lir::PathStep::Index(index)],
                };
                let order = this.sequence_order(row, needle.into());
                this.binary(BinaryOp::Equal, order, Operand::Int(0), Type::Bool)
            } else {
                let value = this.vector_load(sequence, index);
                this.binary(BinaryOp::Equal, value, needle, Type::Bool)
            }
        })
    }

    fn any_index(
        &mut self,
        length: Operand,
        predicate: impl FnOnce(&mut Self, Operand) -> Operand,
    ) -> Operand {
        let found = self.local(Type::Bool);
        self.operations.push(Operation::Assign {
            destination: found,
            value: Operand::Bool(false),
        });
        let done = self.new_block();
        self.vector_each(length, |this, index| {
            let matched = predicate(this, index);
            this.operations.push(Operation::Assign {
                destination: found,
                value: matched,
            });
            let next = this.new_block();
            this.branch(matched, done, next);
            this.start_block(next);
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(found)
    }

    fn scalar_order(&mut self, left: Operand, right: Operand) -> Operand {
        let less = self.binary(BinaryOp::LessThan, left, right, Type::Bool);
        let greater = self.binary(BinaryOp::GreaterThan, left, right, Type::Bool);
        let less = self.extend_to_int(less);
        let greater = self.extend_to_int(greater);
        self.binary(BinaryOp::Sub, greater, less, Type::Int)
    }

    fn sequence_order(&mut self, mut left: SequencePath, mut right: SequencePath) -> Operand {
        let left_len = self.path_length(&left);
        let right_len = self.path_length(&right);
        let shorter = self.binary(BinaryOp::LessThan, left_len, right_len, Type::Bool);
        let limit = self.select_value(shorter, left_len, right_len);
        let cursor = self.local(Type::Int);
        let index = Operand::Local(cursor);
        let result = self.local(Type::Int);
        let test = self.new_block();
        let body = self.new_block();
        let step = self.new_block();
        let mismatch = self.new_block();
        let prefix = self.new_block();
        let done = self.new_block();
        self.operations.push(Operation::Assign {
            destination: cursor,
            value: Operand::Int(0),
        });
        self.end_block(Terminator::Jump(test));

        self.start_block(test);
        let more = self.binary(BinaryOp::LessThan, index, limit, Type::Bool);
        self.branch(more, body, prefix);

        self.start_block(body);
        let element = left
            .ty(&self.locals)
            .sequence_element()
            .expect("expected sequence");
        let order = if element.sequence_element().is_some() {
            left.indices.push(crate::lir::PathStep::Index(index));
            right.indices.push(crate::lir::PathStep::Index(index));
            self.sequence_order(left, right)
        } else {
            let a = self.path_load(&left, index);
            let b = self.path_load(&right, index);
            self.scalar_order(a, b)
        };
        let equal = self.binary(BinaryOp::Equal, order, Operand::Int(0), Type::Bool);
        self.branch(equal, step, mismatch);
        self.start_block(step);
        self.operations.push(Operation::Binary {
            destination: cursor,
            op: BinaryOp::Add,
            left: index,
            right: Operand::Int(1),
        });
        self.end_block(Terminator::Jump(test));

        self.start_block(mismatch);
        self.operations.push(Operation::Assign {
            destination: result,
            value: order,
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(prefix);
        let order = self.scalar_order(left_len, right_len);
        self.operations.push(Operation::Assign {
            destination: result,
            value: order,
        });
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
        Operand::Local(result)
    }
}
