use crate::lir::{LocalId, Operand, Operation, Program, Terminator, Type};
use std::fmt::Write;

fn llvm_type(ty: Type) -> &'static str {
    match ty {
        Type::Int => "i64",
        Type::Char => "i8",
    }
}

pub(crate) fn generate(program: &Program) -> String {
    let mut ir = String::from(concat!(
        "; Rusk-provided code: MIT-0\n",
        "@.int_format = private unnamed_addr constant [6 x i8] c\"%lld\\0A\\00\"\n",
        "declare i32 @printf(ptr, ...)\n",
        "declare i32 @putchar(i32)\n\n",
        "define i32 @main() {\n",
        "entry:\n",
    ));
    for (index, &ty) in program.locals.iter().enumerate() {
        writeln!(ir, "  %slot{index} = alloca {}", llvm_type(ty)).unwrap();
    }

    for (index, operation) in program.entry.operations.iter().enumerate() {
        let operand = match *operation {
            Operation::Assign { value, .. } | Operation::Write(value) => value,
        };
        let ty = operand.ty(&program.locals);
        let value = match operand {
            Operand::Int(value) => value.to_string(),
            Operand::Char(value) => value.to_string(),
            Operand::Local(LocalId(local)) => {
                let name = format!("%v{index}");
                writeln!(ir, "  {name} = load {}, ptr %slot{local}", llvm_type(ty)).unwrap();
                name
            }
        };

        match *operation {
            Operation::Assign {
                destination: LocalId(local),
                ..
            } => {
                assert_eq!(ty, program.locals[local], "assignment type mismatch");
                writeln!(ir, "  store {} {value}, ptr %slot{local}", llvm_type(ty)).unwrap();
            }
            Operation::Write(_) => match ty {
                Type::Int => {
                    writeln!(
                        ir,
                        "  call i32 (ptr, ...) @printf(ptr @.int_format, i64 {value})"
                    )
                    .unwrap();
                }
                Type::Char => {
                    writeln!(ir, "  %char{index} = zext i8 {value} to i32").unwrap();
                    writeln!(ir, "  call i32 @putchar(i32 %char{index})").unwrap();
                    ir.push_str("  call i32 @putchar(i32 10)\n");
                }
            },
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
    fn writes_the_reassigned_local() {
        let local = LocalId(0);
        let program = Program {
            locals: vec![Type::Int],
            entry: BasicBlock {
                operations: vec![
                    Operation::Assign {
                        destination: local,
                        value: Operand::Int(12),
                    },
                    Operation::Write(Operand::Local(local)),
                    Operation::Assign {
                        destination: local,
                        value: Operand::Int(34),
                    },
                    Operation::Write(Operand::Local(local)),
                ],
                terminator: Terminator::Return,
            },
        };

        let ir = generate(&program);
        assert!(ir.contains(concat!(
            "  %slot0 = alloca i64\n",
            "  store i64 12, ptr %slot0\n",
            "  %v1 = load i64, ptr %slot0\n",
            "  call i32 (ptr, ...) @printf(ptr @.int_format, i64 %v1)\n",
            "  store i64 34, ptr %slot0\n",
            "  %v3 = load i64, ptr %slot0\n",
            "  call i32 (ptr, ...) @printf(ptr @.int_format, i64 %v3)\n",
            "  ret i32 0\n",
        )));
    }
}
