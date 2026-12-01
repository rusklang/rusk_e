use crate::lir::{CharOperand, LocalId, Operand, Operation, Program, Terminator, Type};
use std::fmt::Write;

fn llvm_type(ty: Type) -> &'static str {
    match ty {
        Type::Int => "i64",
        Type::Char => "i8",
    }
}

fn emit_operand(ir: &mut String, operand: Operand, ty: Type, index: usize) -> String {
    match operand {
        Operand::Int(value) => value.to_string(),
        Operand::Char(value) => value.to_string(),
        Operand::Local(LocalId(local)) => {
            let name = format!("%v{index}");
            writeln!(ir, "  {name} = load {}, ptr %slot{local}", llvm_type(ty)).unwrap();
            name
        }
    }
}

pub(crate) fn generate(program: &Program) -> String {
    let mut ir = String::from(concat!(
        "; Rusk-provided code: MIT-0\n",
        "declare i32 @putchar(i32)\n\n",
        "define i32 @main() {\n",
        "entry:\n",
    ));
    for (index, &ty) in program.locals.iter().enumerate() {
        writeln!(ir, "  %slot{index} = alloca {}", llvm_type(ty)).unwrap();
    }

    for (index, operation) in program.entry.operations.iter().enumerate() {
        match *operation {
            Operation::Assign {
                destination: LocalId(local),
                value,
            } => {
                let ty = value.ty(&program.locals);
                assert_eq!(ty, program.locals[local], "assignment type mismatch");
                let value = emit_operand(&mut ir, value, ty, index);
                writeln!(ir, "  store {} {value}, ptr %slot{local}", llvm_type(ty)).unwrap();
            }
            Operation::Write(character) => {
                let value = match character {
                    CharOperand::Constant(value) => value.to_string(),
                    CharOperand::Local(local) => {
                        let operand = Operand::Local(local);
                        let ty = operand.ty(&program.locals);
                        assert_eq!(ty, Type::Char, "Write requires a Char local");
                        let value = emit_operand(&mut ir, operand, ty, index);
                        let result = format!("%char{index}");
                        writeln!(ir, "  {result} = zext i8 {value} to i32").unwrap();
                        result
                    }
                };
                writeln!(ir, "  call i32 @putchar(i32 {value})").unwrap();
            }
        }
    }
    match program.entry.terminator {
        Terminator::Return => ir.push_str("  ret i32 0\n"),
    }
    ir.push_str("}\n");
    ir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lir::BasicBlock;

    #[test]
    fn copies_the_reassigned_integer_local() {
        let local = LocalId(0);
        let program = Program {
            locals: vec![Type::Int, Type::Int],
            entry: BasicBlock {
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
                terminator: Terminator::Return,
            },
        };

        let ir = generate(&program);
        assert!(ir.contains(concat!(
            "  %slot0 = alloca i64\n",
            "  %slot1 = alloca i64\n",
            "  store i64 12, ptr %slot0\n",
            "  store i64 34, ptr %slot0\n",
            "  %v2 = load i64, ptr %slot0\n",
            "  store i64 %v2, ptr %slot1\n",
            "  ret i32 0\n",
        )));
    }
}
