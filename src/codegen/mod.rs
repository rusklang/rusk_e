pub(crate) mod cpp;
pub(crate) mod llvm;

use crate::{lir::RuntimeError, source::Position};

impl RuntimeError {
    fn parts(&self) -> (Position, std::borrow::Cow<'_, str>) {
        match *self {
            RuntimeError::AbsentOption(position) => (position, "absent Option value".into()),
            RuntimeError::AssertionFailed(position, ref message) => {
                (position, message.as_str().into())
            }
            RuntimeError::InvalidStringToChar(position) => (
                position,
                "Char conversion requires one ASCII character".into(),
            ),
            RuntimeError::CharacterOutOfRange(position) => {
                (position, "character out of ASCII range".into())
            }
            RuntimeError::FloatConversion(position, ty) => (
                position,
                format!("Float cannot be converted to {ty:?}").into(),
            ),
            RuntimeError::Int128Overflow(position) => (position, "Int128 overflow".into()),
            RuntimeError::InvalidInt128(position) => (position, "invalid Int128".into()),
            RuntimeError::Int128OutOfRange(position) => (position, "Int128 out of range".into()),
            RuntimeError::IntegerOverflow(position) => (position, "integer overflow".into()),
            RuntimeError::InvalidRangeStep(position) => {
                (position, "step_by requires a positive step".into())
            }
            RuntimeError::DivisionByZero(position) => (position, "division by zero".into()),
            RuntimeError::NegativeExponent(position) => {
                (position, "negative integer exponent".into())
            }
            RuntimeError::UnexpectedEof(position) => (position, "unexpected EOF".into()),
            RuntimeError::NonAsciiInput(position) => (position, "non-ASCII input".into()),
            RuntimeError::InvalidBooleanInput(position) => {
                (position, "invalid boolean input".into())
            }
            RuntimeError::InvalidStringInput(position) => {
                (position, "string input requires ASCII characters".into())
            }
            RuntimeError::StringAllocation(position) => {
                (position, "string allocation failed".into())
            }
            RuntimeError::StringIndexOutOfRange(position) => {
                (position, "string index out of range".into())
            }
            RuntimeError::InvalidIntegerConversion(position) => {
                (position, "invalid integer conversion".into())
            }
            RuntimeError::InvalidOrOutOfRangeConversion(position) => (
                position,
                "invalid or out of range integer conversion".into(),
            ),
            RuntimeError::InvalidIntegerInput(position) => {
                (position, "invalid integer input".into())
            }
            RuntimeError::IntegerInputOutOfRange(position) => {
                (position, "integer input out of range".into())
            }
            RuntimeError::NegativeVectorLength(position) => {
                (position, "negative array length".into())
            }
            RuntimeError::VectorAllocation(position) => {
                (position, "array allocation failed".into())
            }
            RuntimeError::EmptyVectorPop(position) => {
                (position, "cannot pop from an empty array".into())
            }
            RuntimeError::IndexOutOfRange(position) => {
                (position, "array index out of range".into())
            }
        }
    }
}
