use crate::types::BitCount;
mod records;
mod runtime_error;
mod vector;

use crate::lir::{
    BinaryOp, BlockId, CallArgument, CharOperand, CheckedOp, Function, FunctionId, LocalId,
    Operand, Operation, PathStep, Program, SequencePath, Terminator, Type,
};
use crate::source::SourceFiles;
use runtime_error::RuntimeErrors;
use std::fmt::{Display, Write};

fn llvm_type(ty: Type) -> &'static str {
    match ty {
        Type::Int => "i64",
        Type::Int128 => "i128",
        Type::Float => "double",
        Type::Char => "i8",
        Type::Bool => "i1",
        Type::Vector { .. } | Type::Str | Type::Record(_) => "ptr",
    }
}

fn sequence_width(ty: Type) -> usize {
    match ty.sequence_element() {
        Some(Type::Float | Type::Int) => 8,
        Some(Type::Int128) => 16,
        Some(Type::Char | Type::Bool) => 1,
        Some(_) => size_of::<usize>(),
        None => unreachable!("expected a sequence type"),
    }
}

fn sequence_layout(mut ty: Type) -> (usize, usize) {
    let mut levels = 0;
    while let Some(child) = ty.sequence_element() {
        if child.sequence_element().is_none() {
            break;
        }
        levels += 1;
        ty = child;
    }
    (levels, sequence_width(ty))
}

pub(crate) fn generate(program: &Program, sources: &SourceFiles) -> String {
    let mut ir = String::from(concat!(
        "; Rusk-provided code: MIT-0\n",
        "declare i32 @putchar(i32)\n",
        "declare i32 @fflush(ptr)\n",
        "declare void @exit(i32) noreturn\n",
        "declare double @llvm.pow.f64(double, double)\n",
        "declare i64 @llvm.ctpop.i64(i64)\n",
        "declare i64 @llvm.cttz.i64(i64, i1 immarg)\n",
        "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64, i64)\n",
        "declare { i128, i1 } @llvm.sadd.with.overflow.i128(i128, i128)\n",
        "declare { i128, i1 } @llvm.ssub.with.overflow.i128(i128, i128)\n",
        "declare { i128, i1 } @llvm.smul.with.overflow.i128(i128, i128)\n\n",
    ));
    runtime_error::emit_location_type(&mut ir);
    records::emit(&mut ir, program);
    let mut errors = RuntimeErrors::new(sources);
    let fallible = runtime_error::fallible_functions(&program.functions);
    emit_function(
        &mut ir,
        &program.entry,
        &program.functions,
        None,
        &fallible,
        &mut errors,
    );
    for (index, function) in program.functions.iter().enumerate() {
        ir.push('\n');
        emit_function(
            &mut ir,
            function,
            &program.functions,
            Some(index),
            &fallible,
            &mut errors,
        );
    }
    errors.emit_runtime(&mut ir);
    if !program.records.is_empty()
        || std::iter::once(&program.entry)
            .chain(&program.functions)
            .any(|function| function.locals.iter().any(|ty| ty.owned()))
    {
        vector::emit(&mut ir);
        if !program.records.is_empty()
            || std::iter::once(&program.entry)
                .chain(&program.functions)
                .flat_map(|f| &f.locals)
                .any(|ty| {
                    ty.sequence_element()
                        .and_then(Type::sequence_element)
                        .is_some()
                })
        {
            ir.push_str(
                &include_str!("llvm/nested_vectors.ll")
                    .replace("PTR_WIDTH", &size_of::<usize>().to_string()),
            );
        }
    }
    let mut reads_char = false;
    let mut reads_integer = false;
    let mut reads_string = false;
    for operation in std::iter::once(&program.entry)
        .chain(&program.functions)
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.operations)
    {
        reads_char |= matches!(
            operation,
            Operation::ReadNonspaceByte { .. } | Operation::HasToken { .. }
        );
        reads_integer |= matches!(operation, Operation::ReadInt { .. });
        reads_string |= matches!(operation, Operation::ReadStr { .. });
    }
    if reads_char || reads_integer || reads_string {
        ir.push('\n');
        ir.push_str(include_str!("llvm/input.ll"));
    }
    if reads_integer {
        ir.push_str(include_str!("llvm/integer_input.ll"));
    }
    if reads_string {
        ir.push_str(include_str!("llvm/string_input.ll"));
    }
    ir
}

fn emit_function(
    ir: &mut String,
    function: &Function,
    functions: &[Function],
    id: Option<usize>,
    fallible: &[bool],
    errors: &mut RuntimeErrors<'_>,
) {
    if let Some(id) = id {
        let result = function.return_type.map_or("void", llvm_type);
        write!(ir, "define internal {result} @rusk.fn.{id}(").unwrap();
    } else {
        assert!(function.parameter_types().is_empty() && function.return_type.is_none());
        ir.push_str("define i32 @main(");
    }
    for (index, &ty) in function.parameter_types().iter().enumerate() {
        if index != 0 {
            ir.push_str(", ");
        }
        if function.is_ref_parameter(index) {
            write!(ir, "ptr %slot{index}").unwrap();
        } else {
            write!(ir, "{} %arg{index}", llvm_type(ty)).unwrap();
        }
    }
    if function.track_caller {
        if !function.parameter_types().is_empty() {
            ir.push_str(", ");
        }
        ir.push_str("%rusk.loc %caller");
    }
    ir.push_str(") {\nentry:\n");
    for (index, &ty) in function.locals.iter().enumerate() {
        if function.is_ref_parameter(index) {
            continue;
        }
        writeln!(ir, "  %slot{index} = alloca {}", llvm_type(ty)).unwrap();
        if ty.owned() {
            writeln!(ir, "  store ptr null, ptr %slot{index}").unwrap();
        }
    }
    for (index, &ty) in function.parameter_types().iter().enumerate() {
        if !function.is_ref_parameter(index) {
            writeln!(
                ir,
                "  store {} %arg{index}, ptr %slot{index}",
                llvm_type(ty)
            )
            .unwrap();
        }
    }
    ir.push_str("  br label %bb0\n");

    let mut emitter = FunctionEmitter {
        ir,
        locals: &function.locals,
        function,
        functions,
        next_temp: 0,
        fallible,
        needs_cleanup: false,
        errors,
    };
    for (index, block) in function.blocks.iter().enumerate() {
        writeln!(emitter.ir, "bb{index}:").unwrap();
        for operation in &block.operations {
            emitter.operation(operation);
        }
        emitter.terminator(&block.terminator, id.is_none());
    }
    if emitter.needs_cleanup {
        emitter.ir.push_str("failure.cleanup:\n");
        emitter.release_sequences();
        match (id, function.return_type) {
            (None, _) => emitter.ir.push_str("  ret i32 1\n"),
            (_, None) => emitter.ir.push_str("  ret void\n"),
            (_, Some(ty)) => {
                writeln!(emitter.ir, "  ret {} zeroinitializer", llvm_type(ty)).unwrap()
            }
        }
    }
    emitter.ir.push_str("}\n");
}

struct FunctionEmitter<'a, 'source> {
    ir: &'a mut String,
    locals: &'a [Type],
    function: &'a Function,
    functions: &'a [Function],
    next_temp: usize,
    fallible: &'a [bool],
    needs_cleanup: bool,
    errors: &'a mut RuntimeErrors<'source>,
}

impl FunctionEmitter<'_, '_> {
    fn temporary(&mut self, instruction: impl Display) -> String {
        let name = format!("%v{}", self.next_temp);
        self.next_temp += 1;
        writeln!(self.ir, "  {name} = {instruction}").unwrap();
        name
    }

    fn operand(&mut self, value: Operand, expected: Type) -> String {
        assert_eq!(value.ty(self.locals), expected, "operand type mismatch");
        match value {
            Operand::Int128(value) => value.to_string(),
            Operand::Float(value) => format!("0x{:016X}", value.to_bits()),
            Operand::Int(value) => value.to_string(),
            Operand::Char(value) => value.to_string(),
            Operand::Bool(value) => value.to_string(),
            Operand::Local(LocalId(local)) => self.temporary(format_args!(
                "load {}, ptr %slot{local}",
                llvm_type(expected)
            )),
        }
    }

    fn store(&mut self, LocalId(destination): LocalId, ty: Type, value: &str) {
        assert_eq!(self.locals[destination], ty, "assignment type mismatch");
        if ty.owned() {
            self.release_sequence(destination);
        }
        writeln!(
            self.ir,
            "  store {} {value}, ptr %slot{destination}",
            llvm_type(ty)
        )
        .unwrap();
    }

    fn store_copy(&mut self, destination: LocalId, ty: Type, mut value: String) {
        if ty.owned() {
            value = self.clone_sequence(&value, ty);
        }
        self.store(destination, ty, &value);
    }

    fn release_sequence(&mut self, slot: usize) {
        let previous = self.temporary(format_args!("load ptr, ptr %slot{slot}"));
        self.drop_sequence(&previous, self.locals[slot]);
    }

    fn drop_sequence(&mut self, value: &str, ty: Type) {
        writeln!(self.ir, "  {}", records::drop_value(ty, value)).unwrap();
    }

    fn clone_sequence(&mut self, value: &str, ty: Type) -> String {
        self.temporary(records::clone_value(ty, value))
    }

    fn field_address(&mut self, base: &str, ty: Type, index: usize) -> String {
        let Type::Record(id) = ty else { unreachable!() };
        self.temporary(format_args!(
            "getelementptr %record.{id}, ptr {base}, i32 0, i32 {index}"
        ))
    }

    fn write_element(&mut self, ptr: &str, ty: Type, value: Operand) {
        let mut value = self.operand(value, ty);
        if ty.owned() {
            value = self.clone_sequence(&value, ty);
            let previous = self.temporary(format_args!("load ptr, ptr {ptr}"));
            self.drop_sequence(&previous, ty);
        }
        writeln!(self.ir, "  store {} {value}, ptr {ptr}", llvm_type(ty)).unwrap();
    }

    fn release_sequences(&mut self) {
        for (index, &ty) in self.locals.iter().enumerate() {
            if ty.owned() && !self.function.is_ref_parameter(index) {
                self.release_sequence(index);
            }
        }
    }

    fn path_slot(&mut self, path: &SequencePath) -> (String, Type) {
        let Operand::Local(LocalId(root)) = path.root else {
            unreachable!("an aggregate needs addressable storage")
        };
        let mut slot = format!("%slot{root}");
        let mut ty = self.locals[root];
        for &step in &path.indices {
            let base = self.temporary(format_args!("load ptr, ptr {slot}"));
            (slot, ty) = match step {
                PathStep::Index(index) => self.element_address(&base, ty, index),
                PathStep::Field { index, ty: child } => {
                    (self.field_address(&base, ty, index), child)
                }
            };
        }
        (slot, ty)
    }

    fn sequence_path(&mut self, path: &SequencePath) -> (String, Type) {
        let (slot, ty) = self.path_slot(path);
        (self.temporary(format_args!("load ptr, ptr {slot}")), ty)
    }

    fn sequence_element(&mut self, path: &SequencePath, index: Operand) -> (String, Type) {
        let (vector, ty) = self.sequence_path(path);
        self.element_address(&vector, ty, index)
    }

    fn element_address(&mut self, vector: &str, ty: Type, index: Operand) -> (String, Type) {
        let element = ty.sequence_element().expect("expected sequence");
        let index = self.operand(index, Type::Int);
        let data = self.temporary(format_args!("getelementptr i64, ptr {vector}, i64 2"));
        let address = self.temporary(format_args!(
            "getelementptr {}, ptr {data}, i64 {index}",
            llvm_type(element)
        ));
        (address, element)
    }

    fn operation(&mut self, operation: &Operation) {
        match *operation {
            Operation::Record {
                destination,
                ref fields,
            } => {
                let ty = self.locals[destination.0];
                let Type::Record(id) = ty else { unreachable!() };
                let record = self.temporary(format_args!("call ptr @record.{id}.new()"));
                for (index, &field) in fields.iter().enumerate() {
                    let addr = self.field_address(&record, ty, index);
                    self.write_element(&addr, field.ty(self.locals), field);
                }
                self.store(destination, ty, &record);
            }
            Operation::FieldLoad {
                destination,
                ref record,
                index,
            } => {
                let (base, ty) = self.sequence_path(record);
                let ptr = self.field_address(&base, ty, index);
                let child = self.locals[destination.0];
                let value = self.temporary(format_args!("load {}, ptr {ptr}", llvm_type(child)));
                self.store_copy(destination, child, value);
            }
            Operation::FieldStore {
                ref record,
                index,
                value,
            } => {
                let (base, ty) = self.sequence_path(record);
                let ptr = self.field_address(&base, ty, index);
                self.write_element(&ptr, value.ty(self.locals), value);
            }
            Operation::Assign { destination, value } => {
                let ty = value.ty(self.locals);
                let value = self.operand(value, ty);
                self.store_copy(destination, ty, value);
            }
            Operation::Binary {
                destination,
                op,
                left,
                right,
            } => {
                let ty = left.ty(self.locals);
                if ty.record_leaf().is_some() && matches!(op, BinaryOp::Equal | BinaryOp::NotEqual)
                {
                    let a = self.operand(left, ty);
                    let b = self.operand(right, ty);
                    let mut eq = self.temporary(records::equal(ty, &a, &b));
                    if matches!(op, BinaryOp::NotEqual) {
                        eq = self.temporary(format_args!("xor i1 {eq}, true"));
                    }
                    self.store(destination, Type::Bool, &eq);
                    return;
                }
                let (instruction, input_type, output_type) = match op {
                    BinaryOp::FloatPower => {
                        let base = self.operand(left, ty);
                        let exponent = self.operand(right, ty);
                        let result = self.temporary(format_args!(
                            "call double @llvm.pow.f64(double {base}, double {exponent})"
                        ));
                        self.store(destination, ty, &result);
                        return;
                    }
                    BinaryOp::FloatAdd => ("fadd", ty, ty),
                    BinaryOp::FloatSub => ("fsub", ty, ty),
                    BinaryOp::FloatMul => ("fmul", ty, ty),
                    BinaryOp::FloatDiv => ("fdiv", ty, ty),
                    BinaryOp::Equal if ty == Type::Float => ("fcmp oeq", ty, Type::Bool),
                    BinaryOp::NotEqual if ty == Type::Float => ("fcmp une", ty, Type::Bool),
                    BinaryOp::LessThan if ty == Type::Float => ("fcmp olt", ty, Type::Bool),
                    BinaryOp::LessEqual if ty == Type::Float => ("fcmp ole", ty, Type::Bool),
                    BinaryOp::GreaterThan if ty == Type::Float => ("fcmp ogt", ty, Type::Bool),
                    BinaryOp::GreaterEqual if ty == Type::Float => ("fcmp oge", ty, Type::Bool),
                    BinaryOp::Add => ("add", ty, ty),
                    BinaryOp::Sub => ("sub", ty, ty),
                    BinaryOp::UnsignedDiv => ("udiv", ty, ty),
                    BinaryOp::UnsignedRem => ("urem", ty, ty),
                    BinaryOp::SignedDiv => ("sdiv", ty, ty),
                    BinaryOp::SignedRem => ("srem", ty, ty),
                    BinaryOp::LessThan if matches!(ty, Type::Int | Type::Int128) => {
                        ("icmp slt", ty, Type::Bool)
                    }
                    BinaryOp::LessThan => ("icmp ult", ty, Type::Bool),
                    BinaryOp::LessEqual if matches!(ty, Type::Int | Type::Int128) => {
                        ("icmp sle", ty, Type::Bool)
                    }
                    BinaryOp::LessEqual => ("icmp ule", ty, Type::Bool),
                    BinaryOp::GreaterThan if matches!(ty, Type::Int | Type::Int128) => {
                        ("icmp sgt", ty, Type::Bool)
                    }
                    BinaryOp::GreaterThan => ("icmp ugt", ty, Type::Bool),
                    BinaryOp::GreaterEqual if matches!(ty, Type::Int | Type::Int128) => {
                        ("icmp sge", ty, Type::Bool)
                    }
                    BinaryOp::GreaterEqual => ("icmp uge", ty, Type::Bool),
                    BinaryOp::UnsignedGreaterEqual => ("icmp uge", ty, Type::Bool),
                    BinaryOp::Equal => ("icmp eq", ty, Type::Bool),
                    BinaryOp::NotEqual => ("icmp ne", ty, Type::Bool),
                    BinaryOp::BitAnd => ("and", ty, ty),
                    BinaryOp::BitOr => ("or", ty, ty),
                    BinaryOp::ShiftLeft => ("shl", ty, ty),
                    BinaryOp::ArithmeticShiftRight => ("ashr", ty, ty),
                    BinaryOp::BitXor => ("xor", ty, ty),
                    BinaryOp::BoolOr => ("or", Type::Bool, Type::Bool),
                    BinaryOp::BoolAnd => ("and", Type::Bool, Type::Bool),
                };
                let left = self.operand(left, input_type);
                let right = self.operand(right, input_type);
                let input_type = llvm_type(input_type);
                let result =
                    self.temporary(format_args!("{instruction} {input_type} {left}, {right}"));
                self.store(destination, output_type, &result);
            }
            Operation::CountBits {
                destination,
                op,
                value,
            } => {
                let value = self.operand(value, Type::Int);
                let result = match op {
                    BitCount::Ones => {
                        self.temporary(format_args!("call i64 @llvm.ctpop.i64(i64 {value})"))
                    }
                    BitCount::TrailingZeros => self.temporary(format_args!(
                        "call i64 @llvm.cttz.i64(i64 {value}, i1 false)"
                    )),
                };
                self.store(destination, Type::Int, &result);
            }
            Operation::CheckedBinary {
                destination,
                overflow,
                op,
                left,
                right,
            } => {
                let ty = left.ty(self.locals);
                let width = llvm_type(ty);
                let intrinsic = match op {
                    CheckedOp::Add => "llvm.sadd.with.overflow",
                    CheckedOp::Subtract => "llvm.ssub.with.overflow",
                    CheckedOp::Multiply => "llvm.smul.with.overflow",
                };
                let left = self.operand(left, ty);
                let right = self.operand(right, ty);
                let pair = self.temporary(format_args!(
                    "call {{ {width}, i1 }} @{intrinsic}.{width}({width} {left}, {width} {right})"
                ));
                let value =
                    self.temporary(format_args!("extractvalue {{ {width}, i1 }} {pair}, 0"));
                self.store(destination, ty, &value);
                let flag = self.temporary(format_args!("extractvalue {{ {width}, i1 }} {pair}, 1"));
                self.store(overflow, Type::Bool, &flag);
            }
            Operation::BitCast { destination, value }
            | Operation::NumericCast { destination, value } => {
                let from = value.ty(self.locals);
                let to = self.locals[destination.0];
                let instruction = match (from, to) {
                    _ if matches!(operation, Operation::BitCast { .. }) => "bitcast",
                    (Type::Float, Type::Int | Type::Int128) => "fptosi",
                    (Type::Int | Type::Int128, Type::Float) => "sitofp",
                    (Type::Int, Type::Int128) => "sext",
                    (Type::Int128, Type::Int) => "trunc",
                    _ => unreachable!("invalid scalar numeric conversion"),
                };
                let number = self.operand(value, from);
                let result = self.temporary(format_args!(
                    "{instruction} {} {number} to {}",
                    llvm_type(from),
                    llvm_type(to)
                ));
                self.store(destination, to, &result);
            }
            Operation::ZeroExtendToInt { destination, value } => {
                let ty = value.ty(self.locals);
                let value = self.operand(value, ty);
                let result = self.temporary(format_args!("zext {} {value} to i64", llvm_type(ty)));
                self.store(destination, Type::Int, &result);
            }
            Operation::TruncateToChar { destination, value } => {
                let value = self.operand(value, Type::Int);
                let result = self.temporary(format_args!("trunc i64 {value} to i8"));
                self.store(destination, Type::Char, &result);
            }
            Operation::Call {
                position,
                destination,
                function: FunctionId(function),
                ref arguments,
            } => {
                let callee = &self.functions[function];
                let parameters = callee.parameter_types();
                let return_type = callee.return_type;
                assert_eq!(arguments.len(), parameters.len(), "argument count mismatch");
                let mut arguments = arguments
                    .iter()
                    .zip(parameters)
                    .zip(&callee.ref_parameters)
                    .map(|((&argument, &ty), &by_ref)| match (argument, by_ref) {
                        (CallArgument::Ref(LocalId(slot)), true) => {
                            assert_eq!(self.locals[slot], ty);
                            format!("ptr %slot{slot}")
                        }
                        (
                            CallArgument::FieldRef {
                                root,
                                index,
                                ty: child,
                            },
                            true,
                        ) => {
                            assert_eq!(ty, child);
                            let owner = self.locals[root.0];
                            let base = self.operand(Operand::Local(root), owner);
                            let slot = self.field_address(&base, owner, index);
                            format!("ptr {slot}")
                        }
                        (CallArgument::Value(argument), false) => {
                            let value = self.operand(argument, ty);
                            if ty.owned() {
                                let Operand::Local(LocalId(slot)) = argument else {
                                    unreachable!("a sequence argument requires an owned local");
                                };
                                writeln!(self.ir, "  store ptr null, ptr %slot{slot}").unwrap();
                            }
                            format!("{} {value}", llvm_type(ty))
                        }
                        _ => unreachable!("LIR call argument mode does not match the parameter"),
                    })
                    .collect::<Vec<_>>();
                if callee.track_caller {
                    let location = self
                        .errors
                        .location(self.function, position.expect("library call site"));
                    arguments.push(format!("%rusk.loc {location}"));
                }
                let arguments = arguments.join(", ");
                let ty = return_type.map_or("void", llvm_type);
                let call = format_args!("call {ty} @rusk.fn.{function}({arguments})");
                if let Some(destination) = destination {
                    let ty = return_type.expect("a call destination requires a return type");
                    let value = self.temporary(call);
                    self.store(destination, ty, &value);
                } else if return_type.is_some_and(Type::owned) {
                    let value = self.temporary(call);
                    self.drop_sequence(&value, return_type.unwrap());
                } else {
                    writeln!(self.ir, "  {call}").unwrap();
                }
                if self.fallible[function] {
                    self.needs_cleanup = true;
                    let failed = self.temporary("load i1, ptr @rusk.failed");
                    let next = self.next_temp;
                    writeln!(self.ir, "  br i1 {failed}, label %failure.cleanup, label %call.ok.{next}\ncall.ok.{next}:").unwrap();
                }
            }
            Operation::HasToken { destination } => {
                let byte = self.temporary("call i32 @rusk.input.first()");
                writeln!(self.ir, "  store i32 {byte}, ptr @rusk.input.pending").unwrap();
                let present = self.temporary(format_args!("icmp sge i32 {byte}, 0"));
                self.store(destination, Type::Bool, &present);
            }
            Operation::ReadNonspaceByte { destination } => {
                let byte = self.temporary("call i32 @rusk.input.first()");
                let value = self.temporary(format_args!("sext i32 {byte} to i64"));
                self.store(destination, Type::Int, &value);
            }
            Operation::ReadStr {
                line,
                destination,
                status,
            } => {
                let pair = self.temporary(format_args!(
                    "call {{ ptr, i64 }} @rusk.read.str(i1 {line})"
                ));
                let value = self.temporary(format_args!("extractvalue {{ ptr, i64 }} {pair}, 0"));
                self.store(destination, Type::Str, &value);
                let code = self.temporary(format_args!("extractvalue {{ ptr, i64 }} {pair}, 1"));
                self.store(status, Type::Int, &code);
            }
            Operation::ReadInt {
                destination,
                status,
            } => {
                let pair = self.temporary("call { i64, i64 } @rusk.read.int()");
                let value = self.temporary(format_args!("extractvalue {{ i64, i64 }} {pair}, 0"));
                self.store(destination, Type::Int, &value);
                let code = self.temporary(format_args!("extractvalue {{ i64, i64 }} {pair}, 1"));
                self.store(status, Type::Int, &code);
            }
            Operation::Select {
                destination: LocalId(local),
                condition,
                if_true,
                if_false,
            } => {
                let ty = self.locals[local];
                let condition = self.operand(condition, Type::Bool);
                let if_true = self.operand(if_true, ty);
                let if_false = self.operand(if_false, ty);
                let llvm_ty = llvm_type(ty);
                let value = self.temporary(format_args!(
                    "select i1 {condition}, {llvm_ty} {if_true}, {llvm_ty} {if_false}"
                ));
                self.store_copy(LocalId(local), ty, value);
            }
            Operation::VectorAllocate {
                destination,
                length,
                failed,
            } => {
                let length = self.operand(length, Type::Int);
                let ty = self.locals[destination.0];
                let width = sequence_width(ty);
                let value = self.temporary(format_args!(
                    "call ptr @rusk.vec.allocate(i64 {length}, i64 {width})"
                ));
                self.store(destination, ty, &value);
                let failed_value = self.temporary(format_args!("icmp eq ptr {value}, null"));
                self.store(failed, Type::Bool, &failed_value);
            }
            Operation::VectorPush {
                ref vector,
                value,
                failed,
            } => {
                let (slot, _) = self.path_slot(vector);
                let element = value.ty(self.locals);
                let value = self.operand(value, element);
                let status = if element.owned() {
                    let (levels, leaf, callback) = records::clone_layout(element);
                    self.temporary(format_args!("call i1 @rusk.vec.push.child(ptr {slot}, ptr {value}, i64 {levels}, i64 {leaf}, ptr {callback})"))
                } else {
                    let ty = llvm_type(element);
                    self.temporary(format_args!(
                        "call i1 @rusk.vec.push.{ty}(ptr {slot}, {ty} {value})"
                    ))
                };
                self.store(failed, Type::Bool, &status);
            }
            Operation::VectorSetLength { ref vector, length } => {
                // Pop removes the last initialized element.
                if let Some(child) = vector.ty(self.locals).sequence_element()
                    && child.owned()
                {
                    let (address, _) = self.sequence_element(vector, length);
                    let removed = self.temporary(format_args!("load ptr, ptr {address}"));
                    self.drop_sequence(&removed, child);
                }
                let (vector, _) = self.sequence_path(vector);
                let length = self.operand(length, Type::Int);
                writeln!(self.ir, "  store i64 {length}, ptr {vector}").unwrap();
            }
            Operation::VectorLength {
                destination,
                ref vector,
            } => {
                let (vector, _) = self.sequence_path(vector);
                let value = self.temporary(format_args!("load i64, ptr {vector}"));
                self.store(destination, Type::Int, &value);
            }
            Operation::VectorLoad {
                destination,
                ref vector,
                index,
            } => {
                let (ptr, element) = self.sequence_element(vector, index);
                let value = self.temporary(format_args!("load {}, ptr {ptr}", llvm_type(element)));
                let value = if element.owned() {
                    self.clone_sequence(&value, element)
                } else {
                    value
                };
                self.store(destination, element, &value);
            }
            Operation::VectorStore {
                ref vector,
                index,
                value,
            } => {
                let (ptr, element) = self.sequence_element(vector, index);
                self.write_element(&ptr, element, value);
            }
            Operation::FlushOutput => {
                self.ir.push_str("  call i32 @fflush(ptr null)\n");
            }
            Operation::Write(character) => {
                let value = match character {
                    CharOperand::Constant(value) => value.to_string(),
                    CharOperand::Local(local) => {
                        let value = self.operand(Operand::Local(local), Type::Char);
                        self.temporary(format_args!("zext i8 {value} to i32"))
                    }
                };
                writeln!(self.ir, "  call i32 @putchar(i32 {value})").unwrap();
            }
        }
    }

    fn terminator(&mut self, terminator: &Terminator, is_entry: bool) {
        match *terminator {
            Terminator::Unreachable => self.ir.push_str("  unreachable\n"),
            Terminator::Return(None) if is_entry => {
                self.release_sequences();
                self.ir.push_str("  ret i32 0\n");
            }
            Terminator::Return(None) => {
                assert!(self.function.return_type.is_none());
                self.release_sequences();
                self.ir.push_str("  ret void\n");
            }
            Terminator::Return(Some(value)) => {
                let ty = self
                    .function
                    .return_type
                    .expect("LIR return value requires a result type");
                let mut result = self.operand(value, ty);
                if ty.owned() {
                    let Operand::Local(LocalId(slot)) = value else {
                        unreachable!("a sequence result requires a local");
                    };
                    if self.function.is_ref_parameter(slot) {
                        result = self.clone_sequence(&result, ty);
                    } else {
                        writeln!(self.ir, "  store ptr null, ptr %slot{slot}").unwrap();
                    }
                }
                self.release_sequences();
                writeln!(self.ir, "  ret {} {result}", llvm_type(ty)).unwrap();
            }
            Terminator::Fail(ref error) => {
                self.needs_cleanup = true;
                self.errors.emit_failure(self.ir, self.function, error);
            }
            Terminator::Jump(BlockId(target)) => {
                writeln!(self.ir, "  br label %bb{target}").unwrap();
            }
            Terminator::Branch {
                condition,
                if_true: BlockId(if_true),
                if_false: BlockId(if_false),
            } => {
                let condition = self.operand(condition, Type::Bool);
                writeln!(
                    self.ir,
                    "  br i1 {condition}, label %bb{if_true}, label %bb{if_false}"
                )
                .unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lir::BasicBlock;

    #[test]
    fn copies_the_reassigned_integer_local() {
        let local = LocalId(0);
        let program = Program {
            entry: Function {
                track_caller: false,
                locals: vec![Type::Int, Type::Int],
                ref_parameters: vec![],
                return_type: None,
                blocks: vec![BasicBlock {
                    operations: vec![
                        Operation::Assign {
                            destination: local,
                            value: Operand::Int(12),
                        },
                        Operation::Assign {
                            destination: local,
                            value: Operand::Int(34),
                        },
                        Operation::Assign {
                            destination: LocalId(1),
                            value: Operand::Local(local),
                        },
                    ],
                    terminator: Terminator::Return(None),
                }],
            },
            functions: vec![],
            records: Default::default(),
        };

        let ir = generate(&program, &SourceFiles::default());
        assert!(ir.contains(concat!(
            "bb0:\n",
            "  store i64 12, ptr %slot0\n",
            "  store i64 34, ptr %slot0\n",
            "  %v0 = load i64, ptr %slot0\n",
            "  store i64 %v0, ptr %slot1\n",
            "  ret i32 0\n",
        )));
    }
}
