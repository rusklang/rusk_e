use super::{
    BasicBlock, BinaryOp, BlockId, CharOperand, Function, FunctionId, LocalId, Operand, Operation,
    Terminator, Type,
};

pub(super) const WRITE_INTEGER: FunctionId = FunctionId(0);
const WRITE_DIGITS: FunctionId = FunctionId(1);

pub(super) fn functions() -> Vec<Function> {
    vec![write_integer(), write_digits()]
}

fn write_integer() -> Function {
    let value = LocalId(0);
    let negative = LocalId(1);
    let value_operand = Operand::Local(value);
    Function {
        locals: vec![Type::Int, Type::Bool],
        parameter_count: 1,
        blocks: vec![
            BasicBlock {
                operations: vec![Operation::Binary {
                    destination: negative,
                    op: BinaryOp::SignedLessThan,
                    left: value_operand,
                    right: Operand::Int(0),
                }],
                terminator: Terminator::Branch {
                    condition: Operand::Local(negative),
                    if_true: BlockId(1),
                    if_false: BlockId(2),
                },
            },
            BasicBlock {
                operations: vec![
                    Operation::Write(CharOperand::Constant(b'-')),
                    // The wrapped result is the unsigned magnitude, including for i64::MIN.
                    Operation::Binary {
                        destination: value,
                        op: BinaryOp::Sub,
                        left: Operand::Int(0),
                        right: value_operand,
                    },
                ],
                terminator: Terminator::Jump(BlockId(2)),
            },
            BasicBlock {
                operations: vec![Operation::Call {
                    function: WRITE_DIGITS,
                    arguments: vec![value_operand],
                }],
                terminator: Terminator::Return,
            },
        ],
    }
}

fn write_digits() -> Function {
    let value = Operand::Local(LocalId(0));
    let quotient = LocalId(1);
    let has_more_digits = LocalId(2);
    let digit = LocalId(3);
    let character = LocalId(4);
    Function {
        locals: vec![Type::Int, Type::Int, Type::Bool, Type::Int, Type::Char],
        parameter_count: 1,
        blocks: vec![
            BasicBlock {
                operations: vec![
                    Operation::Binary {
                        destination: quotient,
                        op: BinaryOp::UnsignedDiv,
                        left: value,
                        right: Operand::Int(10),
                    },
                    Operation::Binary {
                        destination: has_more_digits,
                        op: BinaryOp::NotEqual,
                        left: Operand::Local(quotient),
                        right: Operand::Int(0),
                    },
                ],
                terminator: Terminator::Branch {
                    condition: Operand::Local(has_more_digits),
                    if_true: BlockId(1),
                    if_false: BlockId(2),
                },
            },
            BasicBlock {
                operations: vec![Operation::Call {
                    function: WRITE_DIGITS,
                    arguments: vec![Operand::Local(quotient)],
                }],
                terminator: Terminator::Jump(BlockId(2)),
            },
            BasicBlock {
                operations: vec![
                    Operation::Binary {
                        destination: digit,
                        op: BinaryOp::UnsignedRem,
                        left: value,
                        right: Operand::Int(10),
                    },
                    Operation::Binary {
                        destination: digit,
                        op: BinaryOp::Add,
                        left: Operand::Local(digit),
                        right: Operand::Int(i64::from(b'0')),
                    },
                    Operation::TruncateToChar {
                        destination: character,
                        value: Operand::Local(digit),
                    },
                    Operation::Write(CharOperand::Local(character)),
                ],
                terminator: Terminator::Return,
            },
        ],
    }
}
