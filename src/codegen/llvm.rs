mod runtime_error;

use crate::lir::{
    BinaryOp, BlockId, CharOperand, CheckedOp, Function, FunctionId, LocalId, Operand, Operation,
    Program, Terminator, Type,
};
use runtime_error::RuntimeErrors;
use std::{
    fmt::{Display, Write},
    path::Path,
};

fn llvm_type(ty: Type) -> &'static str {
    match ty {
        Type::Int => "i64",
        Type::Char => "i8",
        Type::Bool => "i1",
    }
}

pub(crate) fn generate(program: &Program, source: &Path) -> String {
    let mut ir = String::from(concat!(
        "; Rusk-provided code: MIT-0\n",
        "declare i32 @putchar(i32)\n",
        "declare i32 @fflush(ptr)\n",
        "declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)\n",
        "declare { i64, i1 } @llvm.smul.with.overflow.i64(i64, i64)\n\n",
    ));
    let mut errors = RuntimeErrors::new(source);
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
    let reads_integer = std::iter::once(&program.entry)
        .chain(&program.functions)
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.operations)
        .any(|operation| matches!(operation, Operation::ReadInt { .. }));
    if reads_integer {
        ir.push('\n');
        ir.push_str(include_str!("llvm/integer_input.ll"));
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
        write!(ir, "{} %arg{index}", llvm_type(ty)).unwrap();
    }
    ir.push_str(") {\nentry:\n");
    for (index, &ty) in function.locals.iter().enumerate() {
        writeln!(ir, "  %slot{index} = alloca {}", llvm_type(ty)).unwrap();
    }
    for (index, &ty) in function.parameter_types().iter().enumerate() {
        writeln!(
            ir,
            "  store {} %arg{index}, ptr %slot{index}",
            llvm_type(ty)
        )
        .unwrap();
    }
    ir.push_str("  br label %bb0\n");

    let mut emitter = FunctionEmitter {
        ir,
        locals: &function.locals,
        return_type: function.return_type,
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
    return_type: Option<Type>,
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
        writeln!(
            self.ir,
            "  store {} {value}, ptr %slot{destination}",
            llvm_type(ty)
        )
        .unwrap();
    }

    fn operation(&mut self, operation: &Operation) {
        match *operation {
            Operation::Assign { destination, value } => {
                let ty = value.ty(self.locals);
                let value = self.operand(value, ty);
                self.store(destination, ty, &value);
            }
            Operation::Binary {
                destination,
                op,
                left,
                right,
            } => {
                let (instruction, input_type, output_type) = match op {
                    BinaryOp::Add => ("add", Type::Int, Type::Int),
                    BinaryOp::Sub => ("sub", Type::Int, Type::Int),
                    BinaryOp::UnsignedDiv => ("udiv", Type::Int, Type::Int),
                    BinaryOp::UnsignedRem => ("urem", Type::Int, Type::Int),
                    BinaryOp::SignedDiv => ("sdiv", Type::Int, Type::Int),
                    BinaryOp::SignedRem => ("srem", Type::Int, Type::Int),
                    BinaryOp::SignedLessThan => ("icmp slt", Type::Int, Type::Bool),
                    BinaryOp::SignedLessEqual => ("icmp sle", Type::Int, Type::Bool),
                    BinaryOp::SignedGreaterThan => ("icmp sgt", Type::Int, Type::Bool),
                    BinaryOp::SignedGreaterEqual => ("icmp sge", Type::Int, Type::Bool),
                    BinaryOp::Equal => ("icmp eq", Type::Int, Type::Bool),
                    BinaryOp::NotEqual => ("icmp ne", Type::Int, Type::Bool),
                    BinaryOp::BitXor => ("xor", Type::Int, Type::Int),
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
                    .map(|(&argument, &ty)| {
                        let value = self.operand(argument, ty);
                        format!("{} {value}", llvm_type(ty))
                    })
                    .collect::<Vec<_>>();
                let arguments = arguments.join(", ");
                match (return_type, destination) {
                    (None, None) => {
                        writeln!(self.ir, "  call void @rusk.fn.{function}({arguments})").unwrap();
                    }
                    (Some(ty), Some(destination)) => {
                        let value = self.temporary(format_args!(
                            "call {} @rusk.fn.{function}({arguments})",
                            llvm_type(ty)
                        ));
                        self.store(destination, ty, &value);
                    }
                    _ => unreachable!("LIR call does not match the function's result"),
                }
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
            Terminator::Return(None) if is_entry => self.ir.push_str("  ret i32 0\n"),
            Terminator::Return(None) => {
                assert!(self.return_type.is_none());
                self.ir.push_str("  ret void\n");
            }
            Terminator::Return(Some(value)) => {
                let ty = self
                    .return_type
                    .expect("LIR return value requires a result type");
                let value = self.operand(value, ty);
                writeln!(self.ir, "  ret {} {value}", llvm_type(ty)).unwrap();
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
                parameter_count: 0,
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

        let ir = generate(&program, Path::new("example.rusk"));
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
