use crate::lir::RuntimeError;
use std::{fmt::Write, path::Path};

const WRITE: &str = if cfg!(windows) { "_write" } else { "write" };
const WRITE_BITS: u32 = if cfg!(windows) { 32 } else { usize::BITS };

pub(super) struct RuntimeErrors<'a> {
    path: &'a Path,
    messages: Vec<String>,
}

impl<'a> RuntimeErrors<'a> {
    pub(super) fn new(path: &'a Path) -> Self {
        Self {
            path,
            messages: Vec::new(),
        }
    }

    pub(super) fn emit_failure(&mut self, ir: &mut String, error: &RuntimeError) {
        let message = match *error {
            RuntimeError::IntegerOverflow(position) => {
                position.diagnostic(self.path, "integer overflow")
            }
            RuntimeError::DivisionByZero(position) => {
                position.diagnostic(self.path, "division by zero")
            }
            RuntimeError::UnexpectedEof(position) => {
                position.diagnostic(self.path, "unexpected EOF")
            }
            RuntimeError::InvalidIntegerInput(position) => {
                position.diagnostic(self.path, "invalid integer input")
            }
            RuntimeError::IntegerInputOutOfRange(position) => {
                position.diagnostic(self.path, "integer input out of range")
            }
        };
        let length = message.len() + 1;
        let index = self.messages.len();
        self.messages.push(message);
        writeln!(
            ir,
            "  call void @rusk.fail(ptr @.rusk.error.{index}, i{WRITE_BITS} {length})"
        )
        .unwrap();
        ir.push_str("  unreachable\n");
    }

    pub(super) fn emit_runtime(self, ir: &mut String) {
        if self.messages.is_empty() {
            return;
        }
        ir.push('\n');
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
        ir.push_str("declare void @exit(i32) noreturn\n");
        writeln!(
            ir,
            "declare i{WRITE_BITS} @{WRITE}(i32, ptr, i{WRITE_BITS})"
        )
        .unwrap();
        writeln!(
            ir,
            "\ndefine internal void @rusk.fail(ptr %message, i{WRITE_BITS} %length) noreturn {{"
        )
        .unwrap();
        ir.push_str("entry:\n  call i32 @fflush(ptr null)\n");
        writeln!(
            ir,
            "  call i{WRITE_BITS} @{WRITE}(i32 2, ptr %message, i{WRITE_BITS} %length)"
        )
        .unwrap();
        ir.push_str("  call void @exit(i32 1)\n  unreachable\n}\n");
    }
}
