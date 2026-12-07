pub(crate) mod cpp;
pub(crate) mod llvm;

use crate::{lir::RuntimeError, source::SourceFiles};

impl RuntimeError {
    fn diagnostic(&self, sources: &SourceFiles) -> String {
        match *self {
            RuntimeError::AbsentOption(position) => {
                position.diagnostic(sources, "absent Option value")
            }
            RuntimeError::AssertionFailed(position, ref message) => {
                position.diagnostic(sources, message)
            }
            RuntimeError::InvalidStringToChar(position) => {
                position.diagnostic(sources, "Char conversion requires one ASCII character")
            }
            RuntimeError::CharacterOutOfRange(position) => {
                position.diagnostic(sources, "character out of ASCII range")
            }
            RuntimeError::FloatConversion(position, ty) => {
                position.diagnostic(sources, format!("Float cannot be converted to {ty:?}"))
            }
            RuntimeError::Int128Overflow(position) => {
                position.diagnostic(sources, "Int128 overflow")
            }
            RuntimeError::InvalidInt128(position) => position.diagnostic(sources, "invalid Int128"),
            RuntimeError::Int128OutOfRange(position) => {
                position.diagnostic(sources, "Int128 out of range")
            }
            RuntimeError::IntegerOverflow(position) => {
                position.diagnostic(sources, "integer overflow")
            }
            RuntimeError::InvalidRangeStep(position) => {
                position.diagnostic(sources, "step_by requires a positive step")
            }
            RuntimeError::DivisionByZero(position) => {
                position.diagnostic(sources, "division by zero")
            }
            RuntimeError::NegativeExponent(position) => {
                position.diagnostic(sources, "negative integer exponent")
            }
            RuntimeError::UnexpectedEof(position) => position.diagnostic(sources, "unexpected EOF"),
            RuntimeError::NonAsciiInput(position) => {
                position.diagnostic(sources, "non-ASCII input")
            }
            RuntimeError::InvalidBooleanInput(position) => {
                position.diagnostic(sources, "invalid boolean input")
            }
            RuntimeError::InvalidStringInput(position) => {
                position.diagnostic(sources, "string input requires ASCII characters")
            }
            RuntimeError::StringAllocation(position) => {
                position.diagnostic(sources, "string allocation failed")
            }
            RuntimeError::StringIndexOutOfRange(position) => {
                position.diagnostic(sources, "string index out of range")
            }
            RuntimeError::InvalidIntegerConversion(position) => {
                position.diagnostic(sources, "invalid integer conversion")
            }
            RuntimeError::InvalidOrOutOfRangeConversion(position) => {
                position.diagnostic(sources, "invalid or out of range integer conversion")
            }
            RuntimeError::InvalidIntegerInput(position) => {
                position.diagnostic(sources, "invalid integer input")
            }
            RuntimeError::IntegerInputOutOfRange(position) => {
                position.diagnostic(sources, "integer input out of range")
            }
            RuntimeError::NegativeVectorLength(position) => {
                position.diagnostic(sources, "negative array length")
            }
            RuntimeError::VectorAllocation(position) => {
                position.diagnostic(sources, "array allocation failed")
            }
            RuntimeError::EmptyVectorPop(position) => {
                position.diagnostic(sources, "cannot pop from an empty array")
            }
            RuntimeError::IndexOutOfRange(position) => {
                position.diagnostic(sources, "array index out of range")
            }
        }
    }
}
