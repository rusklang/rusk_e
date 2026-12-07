mod arithmetic;
mod comparison;
mod control;
mod decimal;
mod input;
mod option;
mod patterns;
mod storage;
mod vector;

use self::control::LoopTargets;
use self::storage::Storage;

use self::arithmetic::{DivisionResult, ShiftDirection};
use super::{
    BasicBlock, BinaryOp, BlockId, CallArgument, CharOperand, CheckedOp, Function, FunctionId,
    LocalId, Operand, Operation, Program, RuntimeError, Terminator, Type, integer_output,
};
use crate::hir;

pub(crate) fn lower(
    hir: &hir::Program,
    sources: &crate::source::SourceFiles,
) -> Result<Program, String> {
    let storage = Storage::new(hir);
    let integer_output = FunctionId(hir.functions.len());
    let (entry, mut needs_integer_output) = lower_body(
        &storage,
        &hir.locals,
        &hir.statements,
        &[],
        None,
        integer_output,
        hir.interactive,
    );
    let mut functions = Vec::with_capacity(hir.functions.len());
    for (function, borrowed) in hir.functions.iter().zip(&storage.borrowed) {
        let abi: Vec<_> = function
            .ref_parameters
            .iter()
            .zip(borrowed)
            .map(|(r, b)| *r || *b)
            .collect();
        let (mut lowered, writes_integer) = lower_body(
            &storage,
            &function.locals,
            &function.statements,
            &abi,
            function.result.as_ref().map(|t| storage.ty(t)),
            integer_output,
            hir.interactive,
        );
        needs_integer_output |= writes_integer;
        lowered.track_caller = function.track_caller;
        functions.push(lowered);
    }
    if needs_integer_output {
        functions.extend(integer_output::functions(FunctionId(integer_output.0 + 1)));
    }
    let records = storage.finish(hir, sources)?;
    Ok(Program {
        entry,
        functions,
        records,
    })
}

fn lower_body(
    storage: &Storage,
    locals: &[hir::Type],
    statements: &[hir::Statement],
    ref_parameters: &[bool],
    return_type: Option<Type>,
    integer_output: FunctionId,
    interactive: bool,
) -> (Function, bool) {
    let mut body = FunctionLowering {
        storage,
        interactive,
        named_locals: locals.len(),
        locals: locals.iter().map(|t| storage.ty(t)).collect(),
        blocks: vec![None],
        active_block: BlockId(0),
        loops: Vec::new(),
        operations: Vec::new(),
        integer_output,
        needs_integer_output: false,
    };
    if body.statements(statements) {
        assert!(
            return_type.is_none(),
            "a value-returning function must not fall through"
        );
        body.end_block(Terminator::Return(None));
    }
    (
        Function {
            track_caller: false,
            locals: body.locals,
            ref_parameters: ref_parameters.to_vec(),
            return_type,
            blocks: body
                .blocks
                .into_iter()
                .map(|block| block.expect("LIR block must be terminated"))
                .collect(),
        },
        body.needs_integer_output,
    )
}

struct FunctionLowering<'a> {
    storage: &'a Storage,
    interactive: bool,
    named_locals: usize,
    locals: Vec<Type>,
    blocks: Vec<Option<BasicBlock>>,
    active_block: BlockId,
    loops: Vec<LoopTargets>,
    operations: Vec<Operation>,
    integer_output: FunctionId,
    needs_integer_output: bool,
}

impl FunctionLowering<'_> {
    fn local(&mut self, ty: Type) -> LocalId {
        let local = LocalId(self.locals.len());
        self.locals.push(ty);
        local
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(None);
        id
    }

    fn start_block(&mut self, block: BlockId) {
        assert!(self.blocks[self.active_block.0].is_some());
        assert!(self.blocks[block.0].is_none());
        self.active_block = block;
    }

    fn end_block(&mut self, terminator: Terminator) {
        let block = &mut self.blocks[self.active_block.0];
        assert!(block.is_none());
        *block = Some(BasicBlock {
            operations: std::mem::take(&mut self.operations),
            terminator,
        });
    }

    fn branch(&mut self, condition: Operand, if_true: BlockId, if_false: BlockId) {
        self.end_block(Terminator::Branch {
            condition,
            if_true,
            if_false,
        });
    }

    fn fail_if(&mut self, condition: Operand, error: RuntimeError) {
        let failure = self.new_block();
        let success = self.new_block();
        self.branch(condition, failure, success);
        self.start_block(failure);
        self.end_block(Terminator::Fail(error));
        self.start_block(success);
    }

    fn statements(&mut self, statements: &[hir::Statement]) -> bool {
        for statement in statements {
            match statement {
                hir::Statement::Match(branches) => {
                    if !self.match_arms(branches, |this, body| this.statements(body)) {
                        return false;
                    }
                }
                hir::Statement::Assign { destination, value } => {
                    let value = self.value(value);
                    self.operations.push(Operation::Assign {
                        destination: LocalId(destination.0),
                        value,
                    });
                }
                hir::Statement::ReadScalar {
                    reader,
                    destination,
                    position,
                } => {
                    self.read_value(LocalId(destination.0), reader, *position);
                }
                hir::Statement::Update {
                    destination,
                    op,
                    position,
                    value,
                } => {
                    let left = self.value_before(&hir::Value::Local(*destination), value);
                    let right = self.value(value);
                    let destination = LocalId(destination.0);
                    if matches!(op, hir::IntegerOp::Add)
                        && self.locals[destination.0].sequence_element().is_some()
                        && matches!(left, Operand::Local(id) if id.0 == destination.0)
                    {
                        // Bound the loop by the original length even for a += a.
                        let length = self.vector_length(right);
                        self.vector_each(length, |this, i| {
                            let element = this.vector_load(right, i);
                            this.vector_push(destination, element, *position);
                        });
                        continue;
                    }
                    self.update_integer(*op, left, right, *position, |this, value| {
                        this.operations
                            .push(Operation::Assign { destination, value });
                    });
                }
                hir::Statement::SetIndex {
                    result,
                    vector,
                    indices,
                    compound,
                    value,
                } => {
                    self.set_index(
                        *vector,
                        indices,
                        *compound,
                        value,
                        result.map(|r| LocalId(r.0)),
                    );
                }
                hir::Statement::ReadVector {
                    reader,
                    destination,
                    lengths,
                    position,
                } => {
                    let lengths = lengths
                        .iter()
                        .map(|n| {
                            let n = self.value(n);
                            self.snapshot(n)
                        })
                        .collect::<Vec<_>>();
                    self.read_vector(LocalId(destination.0), &lengths, reader, *position);
                }
                hir::Statement::SetElement {
                    vector,
                    index,
                    value,
                    position,
                } => {
                    let path = self.place_path(vector.root, &vector.path);
                    let raw = self.value_before(index, value);
                    let item = self.value(value);
                    if index.may_write(vector.root) || value.may_write(vector.root) {
                        self.recheck_path(&path, &vector.path);
                    }
                    let index = self.checked_index(&path, raw, *position);
                    self.operations.push(Operation::VectorStore {
                        vector: path,
                        index,
                        value: item,
                    });
                }
                hir::Statement::Write(values, mode) => {
                    for (index, output) in values.iter().enumerate() {
                        let value = self.value(&output.value);
                        if index != 0 {
                            self.write_text(" ");
                        }
                        if let Some((function, by_ref, position)) = output.writer {
                            let argument = if by_ref {
                                let Operand::Local(local) = value else {
                                    unreachable!("checked ref writer");
                                };
                                CallArgument::Ref(local)
                            } else {
                                self.value_argument(function, 0, value)
                            };
                            self.operations.push(Operation::Call {
                                destination: None,
                                function: FunctionId(function.0),
                                position: Some(position),
                                arguments: vec![argument],
                            });
                        } else {
                            self.write(value);
                        }
                    }
                    if !matches!(mode, hir::OutputMode::Raw) {
                        self.write_text("\n");
                    }
                    if matches!(mode, hir::OutputMode::FlushLine) {
                        self.operations.push(Operation::FlushOutput);
                    }
                }
                hir::Statement::Return(value) => {
                    let value = value.as_ref().map(|value| self.value(value));
                    self.end_block(Terminator::Return(value));
                    return false;
                }
                hir::Statement::Call(call) => self.call(call, None),
                hir::Statement::Assert(value, position, message) => {
                    let condition = self.value(value);
                    let failed =
                        self.binary(BinaryOp::Equal, condition, Operand::Bool(false), Type::Bool);
                    self.fail_if(
                        failed,
                        RuntimeError::AssertionFailed(*position, message.clone()),
                    );
                }
                hir::Statement::Discard(value) => {
                    self.value(value);
                }
                hir::Statement::Push {
                    vector,
                    value,
                    position,
                } => {
                    let path = self.place_path(vector.root, &vector.path);
                    let mut item = self.value(value);
                    if value.may_write(vector.root) {
                        self.recheck_path(&path, &vector.path);
                    }
                    // A recursive record can be appended to its own child vector.
                    if matches!(item,Operand::Local(LocalId(id)) if id==vector.root.0) {
                        item = self.snapshot(item);
                    }
                    self.push_path(path, item, *position);
                }
                hir::Statement::While {
                    test_after_body,
                    condition,
                    body,
                    else_block,
                } => {
                    if !self.while_statement(*test_after_body, condition, body, else_block) {
                        return false;
                    }
                }
                hir::Statement::For {
                    destination,
                    source,
                    body,
                    else_block,
                } => {
                    if !self.for_statement(LocalId(destination.0), source, body, else_block) {
                        return false;
                    }
                }
                hir::Statement::Break(depth) => {
                    let target = self
                        .loops
                        .iter()
                        .rev()
                        .nth(*depth)
                        .expect("HIR break is inside a loop")
                        .break_target;
                    self.end_block(target.map_or(Terminator::Unreachable, Terminator::Jump));
                    return false;
                }
                hir::Statement::Continue(depth) => {
                    let target = self
                        .loops
                        .iter()
                        .rev()
                        .nth(*depth)
                        .expect("HIR continue must be inside a loop")
                        .continue_target;
                    self.end_block(Terminator::Jump(target));
                    return false;
                }
                hir::Statement::If {
                    condition,
                    then_block,
                    else_block,
                } => {
                    if !self.if_statement(condition, then_block, else_block) {
                        return false;
                    }
                }
            }
            if !hir::statement_flow(statement).next {
                self.end_block(Terminator::Unreachable);
                return false;
            }
        }
        true
    }

    fn snapshot(&mut self, value: Operand) -> Operand {
        let Operand::Local(LocalId(index)) = value else {
            return value;
        };
        if index >= self.named_locals {
            return value;
        }
        self.copy_operand(value)
    }

    fn copy_operand(&mut self, value: Operand) -> Operand {
        let destination = self.local(value.ty(&self.locals));
        self.operations
            .push(Operation::Assign { destination, value });
        Operand::Local(destination)
    }

    fn value_before(&mut self, value: &hir::Value, later: &hir::Value) -> Operand {
        let value = self.value(value);
        self.preserve_before(value, later)
    }

    fn preserve_before(&mut self, value: Operand, later: &hir::Value) -> Operand {
        if let Operand::Local(LocalId(index)) = value
            && index < self.named_locals
            && later.may_write(hir::LocalId(index))
        {
            return self.snapshot(value);
        }
        value
    }

    fn value_argument(
        &mut self,
        function: hir::FunctionId,
        index: usize,
        value: Operand,
    ) -> CallArgument {
        if self.storage.borrowed[function.0][index] {
            let Operand::Local(id) = value else {
                unreachable!("aggregate argument has a slot")
            };
            CallArgument::Ref(id)
        } else {
            CallArgument::Value(self.snapshot(value))
        }
    }

    fn call(&mut self, call: &hir::Call, destination: Option<LocalId>) {
        if let Some(receiver) = &call.receiver {
            self.value(receiver);
        }
        let arguments = call
            .arguments
            .iter()
            .enumerate()
            .map(|(i, argument)| match argument {
                hir::Argument::Value(arg) => {
                    if self.storage.borrowed[call.function.0][i]
                        && let hir::Value::Field {
                            receiver,
                            index,
                            ty,
                        } = arg
                        && let hir::Value::Local(root) = **receiver
                        && !call.arguments[i + 1..]
                            .iter()
                            .any(|later| later.may_write(root))
                    {
                        return CallArgument::FieldRef {
                            root: LocalId(root.0),
                            index: *index,
                            ty: self.storage.ty(ty),
                        };
                    }
                    let mut value = self.value(arg);
                    if self.storage.borrowed[call.function.0][i]
                        && let Operand::Local(LocalId(id)) = value
                        && call.arguments[i + 1..]
                            .iter()
                            .any(|later| later.may_write(hir::LocalId(id)))
                    {
                        value = self.snapshot(value);
                    }
                    self.value_argument(call.function, i, value)
                }
                hir::Argument::FieldRef { root, index, ty } => CallArgument::FieldRef {
                    root: LocalId(root.0),
                    index: *index,
                    ty: self.storage.ty(ty),
                },
                hir::Argument::Ref(local) => CallArgument::Ref(LocalId(local.0)),
            })
            .collect();
        self.operations.push(Operation::Call {
            destination,
            function: FunctionId(call.function.0),
            position: Some(call.position),
            arguments,
        });
    }

    fn value(&mut self, value: &hir::Value) -> Operand {
        match value {
            hir::Value::Unit => Operand::Bool(false),
            hir::Value::Unreachable(ty) => Operand::Local(self.local(self.storage.ty(ty))),
            hir::Value::Block { statements, tail } => {
                if !self.statements(statements) {
                    // Remaining operations in the enclosing expression are unreachable.
                    let dead = self.new_block();
                    self.start_block(dead);
                }
                self.value(tail)
            }
            hir::Value::Match { branches, result } => {
                let destination = self.local(self.storage.ty(result));
                self.match_arms(branches, |this, body| {
                    let value = this.value(body);
                    this.operations
                        .push(Operation::Assign { destination, value });
                    true
                });
                Operand::Local(destination)
            }
            hir::Value::Int128(n) => Operand::Int128(*n),
            hir::Value::Float(n) => Operand::Float(*n),
            hir::Value::FloatBits { value, result } => {
                let value = self.value(value);
                let ty = self.storage.ty(result);
                let destination = self.local(ty);
                self.operations
                    .push(Operation::BitCast { destination, value });
                Operand::Local(destination)
            }
            hir::Value::Int(value) => Operand::Int(*value),
            hir::Value::CountBits(op, value) => {
                let value = self.value(value);
                let destination = self.local(Type::Int);
                self.operations.push(Operation::CountBits {
                    destination,
                    op: *op,
                    value,
                });
                Operand::Local(destination)
            }
            hir::Value::Optional {
                element,
                value,
                position,
            } => {
                let payload = value.as_ref().map(|v| self.value(v));
                let dest = self.local(Type::vector_of(self.storage.ty(element)));
                self.store_option(dest, payload, *position);
                Operand::Local(dest)
            }
            hir::Value::Unwrap {
                option, position, ..
            } => {
                let option = self.value(option);
                let length = self.vector_length(option);
                let empty = self.binary(BinaryOp::Equal, length, Operand::Int(0), Type::Bool);
                self.fail_if(empty, RuntimeError::AbsentOption(*position));
                self.vector_load(option, Operand::Int(0))
            }
            hir::Value::WithLocal { local, value, body } => {
                let value = self.value(value);
                self.operations.push(Operation::Assign {
                    destination: LocalId(local.0),
                    value,
                });
                self.value(body)
            }
            hir::Value::Matches { subject, pattern } => {
                let subject = self.value(subject);
                self.match_pattern(subject, pattern)
            }
            hir::Value::TryRead {
                element,
                position,
                reader,
            } => self.try_read(self.storage.ty(element), reader, *position),
            hir::Value::Read {
                ty,
                reader,
                position,
            } => {
                let dest = self.local(self.storage.ty(ty));
                self.read_value(dest, reader, *position);
                Operand::Local(dest)
            }
            hir::Value::ReadLine(position) => {
                let destination = self.local(Type::Str);
                self.read_string(destination, *position, true);
                Operand::Local(destination)
            }
            hir::Value::Function(_) => Operand::Bool(false),
            hir::Value::Variant { index, .. } => Operand::Int(*index as i64),
            hir::Value::Char(value) => Operand::Char(*value),
            hir::Value::Str { bytes, position } => self.string_literal(bytes, *position),
            hir::Value::Bool(value) => Operand::Bool(*value),
            hir::Value::Local(hir::LocalId(local)) => Operand::Local(LocalId(*local)),
            hir::Value::If {
                condition,
                then_value,
                else_value,
                result,
            } => self.if_expression(condition, then_value, else_value, self.storage.ty(result)),
            hir::Value::Vector {
                ty,
                position,
                elements,
                ..
            } => self.vector_literal(self.storage.ty(ty), elements, *position),
            hir::Value::RepeatVector {
                ty,
                position,
                value,
                length,
            } => self.repeat_vector(self.storage.ty(ty), value, length, *position),
            hir::Value::Record { ty, fields } => {
                let mut placed = vec![Operand::Int(0); fields.len()];
                for (index, field) in fields {
                    let operand = self.value(field);
                    placed[*index] = self.snapshot(operand);
                }
                let destination = self.local(self.storage.ty(ty));
                self.operations.push(Operation::Record {
                    destination,
                    fields: placed,
                });
                Operand::Local(destination)
            }
            hir::Value::Field {
                receiver,
                index,
                ty,
            } => {
                let record = self.index_path(receiver);
                self.field_load(record, *index, self.storage.ty(ty))
            }
            hir::Value::Index { .. } => self.indexed_value(value),
            hir::Value::Contains { sequence, needle } => {
                let sequence = self.value_before(sequence, needle);
                let needle = self.value(needle);
                self.contains(sequence, needle)
            }
            hir::Value::Length(vector) => {
                let path = self.index_path(vector);
                self.path_length(&path)
            }
            hir::Value::Pop { vector, position } => {
                let path = self.place_path(vector.root, &vector.path);
                self.vector_pop(path, *position)
            }
            hir::Value::Call { call, result } => {
                let destination = self.local(self.storage.ty(result));
                self.call(call, Some(destination));
                Operand::Local(destination)
            }
            hir::Value::Compare {
                op,
                left,
                right,
                rest,
            } => self.comparison_chain(left, *op, right, rest),
            hir::Value::Convert {
                value,
                result,
                position,
            } => {
                let value = self.value(value);
                match (value.ty(&self.locals), self.storage.ty(result)) {
                    (from, to) if from == to => self.snapshot(value),
                    (Type::Str, Type::Char) => {
                        let length = self.vector_length(value);
                        let invalid =
                            self.binary(BinaryOp::NotEqual, length, Operand::Int(1), Type::Bool);
                        self.fail_if(invalid, RuntimeError::InvalidStringToChar(*position));
                        self.vector_load(value, Operand::Int(0))
                    }
                    (t, Type::Str) if t == Type::vector_of(Type::Char) => {
                        let length = self.vector_length(value);
                        let destination = self.local(Type::Str);
                        self.vector_allocate(destination, length, *position);
                        let text = Operand::Local(destination);
                        self.vector_each(length, |this, index| {
                            let byte = this.vector_load(value, index);
                            this.operations.push(Operation::VectorStore {
                                vector: text.into(),
                                index,
                                value: byte,
                            });
                        });
                        text
                    }
                    (Type::Float, to @ (Type::Int | Type::Int128)) => {
                        let limit = if to == Type::Int {
                            2_f64.powi(63)
                        } else {
                            2_f64.powi(127)
                        };
                        let lower = self.binary(
                            BinaryOp::GreaterEqual,
                            value,
                            Operand::Float(-limit),
                            Type::Bool,
                        );
                        let upper = self.binary(
                            BinaryOp::LessThan,
                            value,
                            Operand::Float(limit),
                            Type::Bool,
                        );
                        let ok = self.binary(BinaryOp::BoolAnd, lower, upper, Type::Bool);
                        let bad =
                            self.binary(BinaryOp::Equal, ok, Operand::Bool(false), Type::Bool);
                        self.fail_if(bad, RuntimeError::FloatConversion(*position, to));
                        self.numeric_cast(value, to)
                    }
                    (Type::Int | Type::Int128, Type::Float) => {
                        self.numeric_cast(value, Type::Float)
                    }
                    (Type::Int128, Type::Int) => {
                        let narrow = self.numeric_cast(value, Type::Int);
                        let restored = self.numeric_cast(narrow, Type::Int128);
                        let invalid = self.binary(BinaryOp::NotEqual, value, restored, Type::Bool);
                        self.fail_if(invalid, RuntimeError::IntegerOverflow(*position));
                        narrow
                    }
                    (Type::Int | Type::Bool, Type::Int128) => {
                        let number = self.extend_to_int(value);
                        self.numeric_cast(number, Type::Int128)
                    }
                    (Type::Str, width @ (Type::Int | Type::Int128)) => {
                        self.parse_decimal(value, width, *position)
                    }
                    (Type::Int, Type::Str) => self.format_decimal(value, *position),
                    (Type::Char, Type::Str) => self.single_character_string(value, *position),
                    (_, Type::Char) => {
                        let code = self.extend_to_int(value);
                        self.checked_char(code, *position)
                    }
                    (_, Type::Int) => self.extend_to_int(value),
                    _ => unreachable!("invalid conversion"),
                }
            }
            hir::Value::Binary {
                op,
                position,
                left,
                right,
                ..
            } => {
                let left = self.value_before(left, right);
                let right = self.value(right);
                self.integer_operation(*op, left, right, *position)
            }
        }
    }

    fn update_integer(
        &mut self,
        op: hir::IntegerOp,
        left: Operand,
        right: Operand,
        position: crate::source::Position,
        store: impl FnOnce(&mut Self, Operand),
    ) {
        let comparison = match op {
            hir::IntegerOp::Minimum => hir::ComparisonOp::Less,
            hir::IntegerOp::Maximum => hir::ComparisonOp::Greater,
            _ => {
                let value = self.integer_operation(op, left, right, position);
                store(self, value);
                return;
            }
        };
        let improves = self.compare(comparison, right, left);
        let update = self.new_block();
        let done = self.new_block();
        self.branch(improves, update, done);
        self.start_block(update);
        store(self, right);
        self.end_block(Terminator::Jump(done));
        self.start_block(done);
    }

    fn integer_operation(
        &mut self,
        op: hir::IntegerOp,
        left: Operand,
        right: Operand,
        position: crate::source::Position,
    ) -> Operand {
        match op {
            hir::IntegerOp::Add
            | hir::IntegerOp::Subtract
            | hir::IntegerOp::Multiply
            | hir::IntegerOp::Divide
            | hir::IntegerOp::Power
                if left.ty(&self.locals) == Type::Float =>
            {
                let op = match op {
                    hir::IntegerOp::Add => BinaryOp::FloatAdd,
                    hir::IntegerOp::Subtract => BinaryOp::FloatSub,
                    hir::IntegerOp::Multiply => BinaryOp::FloatMul,
                    hir::IntegerOp::Power => BinaryOp::FloatPower,
                    _ => BinaryOp::FloatDiv,
                };
                self.binary(op, left, right, Type::Float)
            }
            hir::IntegerOp::Add if left.ty(&self.locals).sequence_element().is_some() => {
                self.concatenate(left, right, position)
            }
            hir::IntegerOp::Add | hir::IntegerOp::Subtract
                if left.ty(&self.locals) == Type::Char =>
            {
                let code = self.extend_to_int(left);
                if right.ty(&self.locals) == Type::Char {
                    let other = self.extend_to_int(right);
                    return self.binary(BinaryOp::Sub, code, other, Type::Int);
                }
                let op = if matches!(op, hir::IntegerOp::Add) {
                    BinaryOp::Add
                } else {
                    BinaryOp::Sub
                };
                // An overflowing i64 offset from ASCII wraps outside 0..128.
                let shifted = self.binary(op, code, right, Type::Int);
                self.checked_char(shifted, position)
            }
            hir::IntegerOp::Add => self.checked(CheckedOp::Add, left, right, position),
            hir::IntegerOp::Subtract => self.checked(CheckedOp::Subtract, left, right, position),
            hir::IntegerOp::Multiply => self.checked(CheckedOp::Multiply, left, right, position),
            hir::IntegerOp::Divide => self.divide(DivisionResult::Quotient, left, right, position),
            hir::IntegerOp::Remainder => {
                self.divide(DivisionResult::Remainder, left, right, position)
            }
            hir::IntegerOp::BitAnd => {
                self.binary(BinaryOp::BitAnd, left, right, left.ty(&self.locals))
            }
            hir::IntegerOp::BitOr => {
                self.binary(BinaryOp::BitOr, left, right, left.ty(&self.locals))
            }
            hir::IntegerOp::BitXor => {
                self.binary(BinaryOp::BitXor, left, right, left.ty(&self.locals))
            }
            hir::IntegerOp::ShiftLeft => self.shift(ShiftDirection::Left, left, right),
            hir::IntegerOp::ShiftRight => self.shift(ShiftDirection::Right, left, right),
            hir::IntegerOp::Power => self.power(left, right, position),
            hir::IntegerOp::Minimum | hir::IntegerOp::Maximum => {
                let comparison = if matches!(op, hir::IntegerOp::Minimum) {
                    hir::ComparisonOp::Less
                } else {
                    hir::ComparisonOp::Greater
                };
                let improves = self.compare(comparison, right, left);
                self.select_value(improves, right, left)
            }
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: Operand,
        right: Operand,
        result_type: Type,
    ) -> Operand {
        let destination = self.local(result_type);
        self.operations.push(Operation::Binary {
            destination,
            op,
            left,
            right,
        });
        Operand::Local(destination)
    }

    fn write(&mut self, value: Operand) {
        match value {
            Operand::Float(_) => unreachable!("custom writer resolved in HIR"),
            Operand::Int128(value) => self.write_text(&value.to_string()),
            Operand::Int(value) => self.write_text(&value.to_string()),
            Operand::Char(value) => self
                .operations
                .push(Operation::Write(CharOperand::Constant(value))),
            Operand::Bool(value) => self.write_text(if value { "Yes" } else { "No" }),
            Operand::Local(local) => match self.locals[local.0] {
                Type::Int => self.write_integer(value),
                Type::Char => self
                    .operations
                    .push(Operation::Write(CharOperand::Local(local))),
                Type::Bool => self.write_bool(value),
                Type::Float | Type::Int128 | Type::Record(_) => {
                    unreachable!("custom writer resolved in HIR")
                }
                Type::Vector { .. } => self.write_vector(value),
                Type::Str => self.write_string(value),
            },
        }
    }

    fn write_integer(&mut self, value: Operand) {
        self.needs_integer_output = true;
        self.operations.push(Operation::Call {
            destination: None,
            function: self.integer_output,
            position: None,
            arguments: vec![CallArgument::Value(value)],
        });
    }

    fn write_text(&mut self, text: &str) {
        self.operations.extend(
            text.bytes()
                .map(|byte| Operation::Write(CharOperand::Constant(byte))),
        );
    }

    fn write_bool(&mut self, value: Operand) {
        let yes = self.new_block();
        let no = self.new_block();
        let done = self.new_block();
        self.branch(value, yes, no);
        for (target, text) in [(yes, "Yes"), (no, "No")] {
            self.start_block(target);
            self.write_text(text);
            self.end_block(Terminator::Jump(done));
        }
        self.start_block(done);
    }
}
