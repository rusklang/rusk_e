use super::{
    BasicBlock, BinaryOp, BlockId, CallArgument, CharOperand, Function, FunctionId, LocalId,
    Operand, Operation, Terminator, Type,
};

pub(super) fn functions(digits_id: FunctionId) -> Vec<Function> {
    vec![write_integer(digits_id), write_digits(digits_id)]
}

fn write_integer(digits_id: FunctionId) -> Function {
    let value = LocalId(0);
    let negative = LocalId(1);
    let value_operand = Operand::Local(value);
    Function {
        track_caller: false,
        locals: vec![Type::Int, Type::Bool],
        ref_parameters: vec![false],
        return_type: None,
        blocks: vec![
            BasicBlock {
                operations: vec![Operation::Binary {
                    destination: negative,
                    op: BinaryOp::LessThan,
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
                    position: None,
                    destination: None,
                    function: digits_id,
                    arguments: vec![CallArgument::Value(value_operand)],
                }],
                terminator: Terminator::Return(None),
            },
        ],
    }
}

fn write_digits(digits_id: FunctionId) -> Function {
    let value = Operand::Local(LocalId(0));
    let quotient = LocalId(1);
    let has_more_digits = LocalId(2);
    let digit = LocalId(3);
    let character = LocalId(4);
    Function {
        track_caller: false,
        locals: vec![Type::Int, Type::Int, Type::Bool, Type::Int, Type::Char],
        ref_parameters: vec![false],
        return_type: None,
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
                    position: None,
                    destination: None,
                    function: digits_id,
                    arguments: vec![CallArgument::Value(Operand::Local(quotient))],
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
                terminator: Terminator::Return(None),
            },
        ],
    }
}
