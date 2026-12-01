use crate::lir::{Operation, Program, Terminator, ValueId};
use std::fmt::Write;

pub(crate) fn generate(program: &Program) -> String {
    let mut cpp = String::from(
        "// Rusk-provided code: MIT-0\n#include <cstdint>\n#include <iostream>\n\nint main() {\n",
    );
    for operation in &program.entry.operations {
        match *operation {
            Operation::Int {
                result: ValueId(id),
                value,
            } => {
                writeln!(cpp, "    const std::int64_t v{id} = {value}LL;").unwrap();
            }
            Operation::Char {
                result: ValueId(id),
                value,
            } => {
                let literal: String = value.escape_ascii().map(char::from).collect();
                writeln!(cpp, "    const char v{id} = '{literal}';").unwrap();
            }
            Operation::Write(ValueId(id)) => {
                writeln!(cpp, "    std::cout << v{id} << '\\n';").unwrap();
            }
        }
    }
    match program.entry.terminator {
        Terminator::Return => cpp.push_str("    return 0;\n"),
    }
    cpp.push_str("}\n");
    cpp
}
