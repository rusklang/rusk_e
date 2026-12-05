mod runtime_error;
mod vector;

use crate::lir::{
    BinaryOp, BlockId, CallArgument, CharOperand, CheckedOp, Function, FunctionId, LocalId,
    Operand, Operation, Program, Terminator, Type,
};
use crate::source::SourceFiles;
use runtime_error::RuntimeErrors;
use std::fmt::{Display, Write};

fn llvm_type(ty: Type) -> &'static str {
    match ty {
        Type::Int => "i64",
        Type::Char => "i8",
        Type::Bool => "i1",
        Type::IntVector | Type::BoolVector | Type::CharVector | Type::Str => "ptr",
    }
}

fn sequence_width(ty: Type) -> usize {
    match ty.sequence_element() {
        Some(Type::Int) => 8,
        Some(Type::Char | Type::Bool) => 1,
        _ => unreachable!("expected a sequence type"),
    }
}

pub(crate) fn generate(program: &Program, sources: &SourceFiles) -> String {
    let mut ir = String::from(concat!(
        "; Rusk-provided code: MIT-0\n",
        "declare i32 @putchar(i32)\n",
        "declare i32 @fflush(ptr)\n",
        "declare void @exit(i32) noreturn\n",
        "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64, i64)\n\n",
    ));
    let mut errors = RuntimeErrors::new(sources);
    emit_function(
        &mut ir,
        &program.entry,
        &program.functions,
        None,
        &mut errors,
    );
    for (index, function) in program.functions.iter().enumerate() {
        ir.push('\n');
        emit_function(
            &mut ir,
            function,
            &program.functions,
            Some(index),
            &mut errors,
        );
    }
    errors.emit_runtime(&mut ir);
    if std::iter::once(&program.entry)
        .chain(&program.functions)
        .any(|function| {
            function
                .locals
                .iter()
                .any(|ty| ty.sequence_element().is_some())
        })
    {
        vector::emit(&mut ir);
    }
    let mut reads_char = false;
    let mut reads_integer = false;
    let mut reads_string = false;
    for operation in std::iter::once(&program.entry)
        .chain(&program.functions)
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.operations)
    {
        reads_char |= matches!(operation, Operation::ReadNonspaceByte { .. });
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
    ir.push_str(") {\nentry:\n");
    for (index, &ty) in function.locals.iter().enumerate() {
        if function.is_ref_parameter(index) {
            continue;
        }
        writeln!(ir, "  %slot{index} = alloca {}", llvm_type(ty)).unwrap();
        if ty.sequence_element().is_some() {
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
        errors,
    };
    for (index, block) in function.blocks.iter().enumerate() {
        writeln!(emitter.ir, "bb{index}:").unwrap();
        for operation in &block.operations {
            emitter.operation(operation);
        }
        emitter.terminator(&block.terminator, id.is_none());
    }
    emitter.ir.push_str("}\n");
}

struct FunctionEmitter<'a, 'source> {
    ir: &'a mut String,
    locals: &'a [Type],
    function: &'a Function,
    functions: &'a [Function],
    next_temp: usize,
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
        if ty.sequence_element().is_some() {
            self.release_sequence(destination);
        }
        writeln!(
            self.ir,
            "  store {} {value}, ptr %slot{destination}",
            llvm_type(ty)
        )
        .unwrap();
    }

    fn release_sequence(&mut self, slot: usize) {
        let previous = self.temporary(format_args!("load ptr, ptr %slot{slot}"));
        writeln!(self.ir, "  call void @free(ptr {previous})").unwrap();
    }

    fn release_sequences(&mut self) {
        for (index, &ty) in self.locals.iter().enumerate() {
            if ty.sequence_element().is_some() && !self.function.is_ref_parameter(index) {
                self.release_sequence(index);
            }
        }
    }

    fn sequence_element(&mut self, vector: Operand, index: Operand) -> (String, Type) {
        let ty = vector.ty(self.locals);
        let element = ty.sequence_element().expect("expected a sequence");
        let vector = self.operand(vector, ty);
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
            Operation::Assign { destination, value } => {
                let ty = value.ty(self.locals);
                let mut value = self.operand(value, ty);
                if ty.sequence_element().is_some() {
                    let width = sequence_width(ty);
                    value = self.temporary(format_args!(
                        "call ptr @rusk.vec.clone(ptr {value}, i64 {width})"
                    ));
                }
                self.store(destination, ty, &value);
            }
            Operation::Binary {
                destination,
                op,
                left,
                right,
            } => {
                let ty = left.ty(self.locals);
                let (instruction, input_type, output_type) = match op {
                    BinaryOp::Add => ("add", Type::Int, Type::Int),
                    BinaryOp::Sub => ("sub", Type::Int, Type::Int),
                    BinaryOp::UnsignedDiv => ("udiv", Type::Int, Type::Int),
                    BinaryOp::UnsignedRem => ("urem", Type::Int, Type::Int),
                    BinaryOp::SignedDiv => ("sdiv", Type::Int, Type::Int),
                    BinaryOp::SignedRem => ("srem", Type::Int, Type::Int),
                    BinaryOp::LessThan if ty == Type::Int => ("icmp slt", ty, Type::Bool),
                    BinaryOp::LessThan => ("icmp ult", ty, Type::Bool),
                    BinaryOp::LessEqual if ty == Type::Int => ("icmp sle", ty, Type::Bool),
                    BinaryOp::LessEqual => ("icmp ule", ty, Type::Bool),
                    BinaryOp::GreaterThan if ty == Type::Int => ("icmp sgt", ty, Type::Bool),
                    BinaryOp::GreaterThan => ("icmp ugt", ty, Type::Bool),
                    BinaryOp::GreaterEqual if ty == Type::Int => ("icmp sge", ty, Type::Bool),
                    BinaryOp::GreaterEqual => ("icmp uge", ty, Type::Bool),
                    BinaryOp::UnsignedGreaterEqual => ("icmp uge", Type::Int, Type::Bool),
                    BinaryOp::Equal => ("icmp eq", ty, Type::Bool),
                    BinaryOp::NotEqual => ("icmp ne", ty, Type::Bool),
                    BinaryOp::BitAnd => ("and", Type::Int, Type::Int),
                    BinaryOp::BitOr => ("or", Type::Int, Type::Int),
                    BinaryOp::ShiftLeft => ("shl", Type::Int, Type::Int),
                    BinaryOp::ArithmeticShiftRight => ("ashr", Type::Int, Type::Int),
                    BinaryOp::BitXor => ("xor", Type::Int, Type::Int),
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
            Operation::CheckedBinary {
                destination,
                overflow,
                op,
                left,
                right,
            } => {
                let intrinsic = match op {
                    CheckedOp::Add => "llvm.sadd.with.overflow.i64",
                    CheckedOp::Subtract => "llvm.ssub.with.overflow.i64",
                    CheckedOp::Multiply => "llvm.smul.with.overflow.i64",
                };
                let left = self.operand(left, Type::Int);
                let right = self.operand(right, Type::Int);
                let pair = self.temporary(format_args!(
                    "call {{ i64, i1 }} @{intrinsic}(i64 {left}, i64 {right})"
                ));
                let value = self.temporary(format_args!("extractvalue {{ i64, i1 }} {pair}, 0"));
                self.store(destination, Type::Int, &value);
                let flag = self.temporary(format_args!("extractvalue {{ i64, i1 }} {pair}, 1"));
                self.store(overflow, Type::Bool, &flag);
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
                destination,
                function: FunctionId(function),
                ref arguments,
            } => {
                let callee = &self.functions[function];
                let parameters = callee.parameter_types();
                let return_type = callee.return_type;
                assert_eq!(arguments.len(), parameters.len(), "argument count mismatch");
                let arguments = arguments
                    .iter()
                    .zip(parameters)
                    .zip(&callee.ref_parameters)
                    .map(|((&argument, &ty), &by_ref)| match (argument, by_ref) {
                        (CallArgument::Ref(LocalId(slot)), true) => {
                            assert_eq!(self.locals[slot], ty);
                            format!("ptr %slot{slot}")
                        }
                        (CallArgument::Value(argument), false) => {
                            let value = self.operand(argument, ty);
                            if ty.sequence_element().is_some() {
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
                let arguments = arguments.join(", ");
                let ty = return_type.map_or("void", llvm_type);
                let call = format_args!("call {ty} @rusk.fn.{function}({arguments})");
                if let Some(destination) = destination {
                    let ty = return_type.expect("a call destination requires a return type");
                    let value = self.temporary(call);
                    self.store(destination, ty, &value);
                } else if return_type.is_some_and(|ty| ty.sequence_element().is_some()) {
                    let value = self.temporary(call);
                    writeln!(self.ir, "  call void @free(ptr {value})").unwrap();
                } else {
                    writeln!(self.ir, "  {call}").unwrap();
                }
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
                self.store(LocalId(local), ty, &value);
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
                vector: LocalId(slot),
                value,
                failed,
            } => {
                let width = sequence_width(self.locals[slot]);
                let element = value.ty(self.locals);
                let value = self.operand(value, element);
                let value = if element != Type::Int {
                    self.temporary(format_args!("zext {} {value} to i64", llvm_type(element)))
                } else {
                    value
                };
                let status = self.temporary(format_args!(
                    "call i1 @rusk.vec.push(ptr %slot{slot}, i64 {value}, i64 {width})"
                ));
                self.store(failed, Type::Bool, &status);
            }
            Operation::VectorSetLength { vector, length } => {
                let vector = self.operand(vector, vector.ty(self.locals));
                let length = self.operand(length, Type::Int);
                writeln!(self.ir, "  store i64 {length}, ptr {vector}").unwrap();
            }
            Operation::VectorLength {
                destination,
                vector,
            } => {
                let vector = self.operand(vector, vector.ty(self.locals));
                let value = self.temporary(format_args!("load i64, ptr {vector}"));
                self.store(destination, Type::Int, &value);
            }
            Operation::VectorLoad {
                destination,
                vector,
                index,
            } => {
                let (ptr, element) = self.sequence_element(vector, index);
                let value = self.temporary(format_args!("load {}, ptr {ptr}", llvm_type(element)));
                self.store(destination, element, &value);
            }
            Operation::VectorStore {
                vector,
                index,
                value,
            } => {
                let (ptr, element) = self.sequence_element(vector, index);
                let value = self.operand(value, element);
                writeln!(self.ir, "  store {} {value}, ptr {ptr}", llvm_type(element)).unwrap();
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
                if ty.sequence_element().is_some() {
                    let Operand::Local(LocalId(slot)) = value else {
                        unreachable!("a sequence result requires a local");
                    };
                    if self.function.is_ref_parameter(slot) {
                        let width = sequence_width(ty);
                        result = self.temporary(format_args!(
                            "call ptr @rusk.vec.clone(ptr {result}, i64 {width})"
                        ));
                    } else {
                        writeln!(self.ir, "  store ptr null, ptr %slot{slot}").unwrap();
                    }
                }
                self.release_sequences();
                writeln!(self.ir, "  ret {} {result}", llvm_type(ty)).unwrap();
            }
            Terminator::Fail(ref error) => self.errors.emit_failure(self.ir, error),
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
