use crate::{lir::RuntimeError, source::SourceFiles};
use std::fmt::Write;

const WRITE: &str = if cfg!(windows) { "_write" } else { "write" };
const WRITE_BITS: u32 = if cfg!(windows) { 32 } else { usize::BITS };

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
        let message = match *error {
            RuntimeError::IntegerOverflow(position) => {
                position.diagnostic(self.sources, "integer overflow")
            }
            RuntimeError::DivisionByZero(position) => {
                position.diagnostic(self.sources, "division by zero")
            }
            RuntimeError::NegativeExponent(position) => {
                position.diagnostic(self.sources, "negative integer exponent")
            }
            RuntimeError::UnexpectedEof(position) => {
                position.diagnostic(self.sources, "unexpected EOF")
            }
            RuntimeError::InvalidStringInput(position) => {
                position.diagnostic(self.sources, "string input requires ASCII characters")
            }
            RuntimeError::StringAllocation(position) => {
                position.diagnostic(self.sources, "string allocation failed")
            }
            RuntimeError::StringIndexOutOfRange(position) => {
                position.diagnostic(self.sources, "string index out of range")
            }
            RuntimeError::InvalidIntegerInput(position) => {
                position.diagnostic(self.sources, "invalid integer input")
            }
            RuntimeError::IntegerInputOutOfRange(position) => {
                position.diagnostic(self.sources, "integer input out of range")
            }
            RuntimeError::NegativeVectorLength(position) => {
                position.diagnostic(self.sources, "negative array length")
            }
            RuntimeError::VectorAllocation(position) => {
                position.diagnostic(self.sources, "array allocation failed")
            }
            RuntimeError::EmptyVectorPop(position) => {
                position.diagnostic(self.sources, "cannot pop from an empty array")
            }
            RuntimeError::IndexOutOfRange(position) => {
                position.diagnostic(self.sources, "array index out of range")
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
