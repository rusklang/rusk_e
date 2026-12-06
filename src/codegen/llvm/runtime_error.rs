use crate::{
    lir::{Function, Operation, RuntimeError, Terminator},
    source::SourceFiles,
};
use std::fmt::Write;

const WRITE: &str = if cfg!(windows) { "_write" } else { "write" };
const WRITE_BITS: u32 = if cfg!(windows) { 32 } else { usize::BITS };

// Propagate failures only across calls that can reach a checked error.
// This also handles recursive and mutually recursive functions.
pub(super) fn fallible_functions(functions: &[Function]) -> Vec<bool> {
    let mut callers = vec![Vec::new(); functions.len()];
    let mut pending = Vec::new();
    for (index, function) in functions.iter().enumerate() {
        for block in &function.blocks {
            if matches!(block.terminator, Terminator::Fail(_)) {
                pending.push(index);
            }
            for operation in &block.operations {
                if let Operation::Call {
                    function: target, ..
                } = operation
                {
                    callers[target.0].push(index);
                }
            }
        }
    }
    let mut fallible = vec![false; functions.len()];
    while let Some(index) = pending.pop() {
        if !fallible[index] {
            fallible[index] = true;
            pending.extend(&callers[index]);
        }
    }
    fallible
}

pub(super) struct RuntimeErrors<'a> {
    sources: &'a SourceFiles,
    messages: Vec<String>,
}

impl<'a> RuntimeErrors<'a> {
    pub(super) fn new(sources: &'a SourceFiles) -> Self {
        Self {
            sources,
            messages: Vec::new(),
        }
    }

    pub(super) fn emit_failure(&mut self, ir: &mut String, error: &RuntimeError) {
        let message = error.diagnostic(self.sources);
        let length = message.len() + 1;
        let index = self.messages.len();
        self.messages.push(message);
        writeln!(
            ir,
            "  call void @rusk.fail(ptr @.rusk.error.{index}, i{WRITE_BITS} {length})"
        )
        .unwrap();
        ir.push_str("  br label %failure.cleanup\n");
    }

    pub(super) fn emit_runtime(self, ir: &mut String) {
        if self.messages.is_empty() {
            return;
        }
        ir.push_str("\n@rusk.failed = internal global i1 false\n");
        for (index, message) in self.messages.iter().enumerate() {
            write!(
                ir,
                "@.rusk.error.{index} = private unnamed_addr constant [{} x i8] c\"",
                message.len() + 1
            )
            .unwrap();
            for byte in message.bytes() {
                match byte {
                    b' '..=b'~' if byte != b'\\' && byte != b'"' => {
                        ir.push(char::from(byte));
                    }
                    _ => write!(ir, "\\{byte:02X}").unwrap(),
                }
            }
            ir.push_str("\\0A\"\n");
        }

        writeln!(
            ir,
            "declare i{WRITE_BITS} @{WRITE}(i32, ptr, i{WRITE_BITS})"
        )
        .unwrap();
        writeln!(
            ir,
            "\ndefine internal void @rusk.fail(ptr %message, i{WRITE_BITS} %length) cold {{"
        )
        .unwrap();
        ir.push_str("entry:\n  call i32 @fflush(ptr null)\n");
        writeln!(
            ir,
            "  call i{WRITE_BITS} @{WRITE}(i32 2, ptr %message, i{WRITE_BITS} %length)"
        )
        .unwrap();
        ir.push_str("  store i1 true, ptr @rusk.failed\n  ret void\n}\n");
    }
}
