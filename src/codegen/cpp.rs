use crate::types::BitCount;
use crate::{lir::*, source::SourceFiles};
use std::fmt::Write;

pub(crate) fn generate(program: &Program, sources: &SourceFiles, compact: bool) -> String {
    let mut output = include_str!("cpp/runtime.hpp").to_owned();
    if !program.records.is_empty() {
        output.push_str(include_str!("cpp/records.hpp"));
        for id in program.records.keys() {
            writeln!(output, "struct Record{id};").unwrap();
        }
        for (id, layout) in &program.records {
            if layout.immutable {
                writeln!(output, "template<> struct record_box<Record{id}> : immutable_record_box<Record{id}> {{ using immutable_record_box<Record{id}>::immutable_record_box; }};").unwrap();
            }
        }
        for (id, layout) in &program.records {
            let fields = &layout.fields;
            writeln!(output, "struct Record{id} {{").unwrap();
            for (index, &ty) in fields.iter().enumerate() {
                writeln!(output, "    {} f{index}{{}};", type_name(ty)).unwrap();
            }
            writeln!(
                output,
                "    bool operator==(const Record{id}&) const = default;\n}};"
            )
            .unwrap();
        }
    }
    for (index, function) in program.functions.iter().enumerate() {
        signature(&mut output, &format!("fn{index}"), function);
        output.push_str(";\n");
    }
    for (index, function) in program.functions.iter().enumerate() {
        emit_function(
            &mut output,
            &format!("fn{index}"),
            function,
            sources,
            &program.functions,
        );
    }
    emit_function(
        &mut output,
        "run",
        &program.entry,
        sources,
        &program.functions,
    );
    output.push_str(
        "\n} // namespace rusk_detail\n\nint main() {\n    try {\n        rusk_detail::run();\n    } catch (const rusk_detail::runtime_failure&) {\n        return 1;\n    } catch (const std::bad_alloc&) {\n        return 1;\n    } catch (const std::length_error&) {\n        return 1;\n    }\n    return 0;\n}\n",
    );
    let mut submission = crate::metadata::cpp_header(sources, compact);
    if compact {
        for line in output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            writeln!(submission, "{line}").unwrap();
        }
    } else {
        submission.push_str(&output);
    }
    submission
}

fn type_name(ty: Type) -> String {
    match ty {
        Type::Record(id) => format!("record_box<Record{id}>"),
        Type::Int => "i64".into(),
        Type::Int128 => "i128".into(),
        Type::Float => "double".into(),
        Type::Char => "byte".into(),
        Type::Bool => "bool".into(),
        Type::Str => "str".into(),
        Type::Vector { .. } => {
            let element = ty.sequence_element().unwrap();
            let name = if element == Type::Bool {
                "byte".into()
            } else {
                type_name(element)
            };
            format!("std::vector<{name}>")
        }
    }
}

fn signature(output: &mut String, name: &str, function: &Function) {
    let result = function
        .return_type
        .map_or_else(|| "void".to_owned(), type_name);
    write!(output, "{result} {name}(").unwrap();
    for (index, ty) in function.parameter_types().iter().enumerate() {
        if index > 0 {
            output.push_str(", ");
        }
        let reference = if function.is_ref_parameter(index) {
            "&"
        } else {
            ""
        };
        write!(output, "{}{reference} v{index}", type_name(*ty)).unwrap();
    }
    if function.track_caller {
        if !function.parameter_types().is_empty() {
            output.push_str(", ");
        }
        output.push_str("[[maybe_unused]] const char* caller");
    }
    output.push(')');
}

fn emit_function(
    output: &mut String,
    name: &str,
    function: &Function,
    sources: &SourceFiles,
    functions: &[Function],
) {
    output.push('\n');
    signature(output, name, function);
    output.push_str(" {\n");
    for (index, ty) in function
        .locals
        .iter()
        .enumerate()
        .skip(function.parameter_types().len())
    {
        writeln!(
            output,
            "    [[maybe_unused]] {} v{index}{{}};",
            type_name(*ty)
        )
        .unwrap();
    }
    output.push_str("    goto bb0;\n");
    for (index, block) in function.blocks.iter().enumerate() {
        writeln!(output, "bb{index}:").unwrap();
        for operation in &block.operations {
            emit_operation(output, operation, function, functions, sources);
        }
        match &block.terminator {
            Terminator::Unreachable => writeln!(output, "    std::abort();"),
            Terminator::Return(Some(value)) => writeln!(output, "    return {};", operand(*value)),
            Terminator::Return(None) => writeln!(output, "    return;"),
            Terminator::Fail(error) => {
                let (position, message) = error.parts();
                let location = location(function, position, sources);
                let message = string_literal(&message);
                writeln!(output, "    fail({location}, {message});")
            }
            Terminator::Jump(BlockId(target)) => writeln!(output, "    goto bb{target};"),
            Terminator::Branch {
                condition,
                if_true: BlockId(yes),
                if_false: BlockId(no),
            } => {
                writeln!(
                    output,
                    "    if ({}) goto bb{yes}; else goto bb{no};",
                    operand(*condition)
                )
            }
        }
        .unwrap();
    }
    output.push_str("}\n");
}

fn operand(value: Operand) -> String {
    match value {
        Operand::Float(n) => format!("std::bit_cast<double>(std::uint64_t{{{}ULL}})", n.to_bits()),
        Operand::Int128(value) => {
            let bits = value as u128;
            format!(
                "from_bits((u128{{{}ULL}} << 64) | u128{{{}ULL}})",
                bits >> 64,
                bits as u64
            )
        }
        Operand::Int(i64::MIN) => "min_int".into(),
        Operand::Int(value) => format!("i64{{{value}LL}}"),
        Operand::Char(value) => format!("byte{{{value}}}"),
        Operand::Bool(value) => value.to_string(),
        Operand::Local(LocalId(index)) => format!("v{index}"),
    }
}

fn string_literal(value: &str) -> String {
    let mut literal = String::from("\"");
    for byte in value.bytes() {
        match byte {
            b' '..=b'~' if byte != b'\\' && byte != b'"' => literal.push(char::from(byte)),
            _ => write!(literal, "\\{byte:03o}").unwrap(),
        }
    }
    literal.push('"');
    literal
}

fn sequence_path(path: &SequencePath) -> String {
    let mut result = operand(path.root);
    for &index in &path.indices {
        match index {
            PathStep::Index(index) => {
                write!(result, "[static_cast<std::size_t>({})]", operand(index))
            }
            PathStep::Field { index, .. } => write!(result, ".value->f{index}"),
        }
        .unwrap();
    }
    result
}

fn binary(op: BinaryOp, left: Operand, right: Operand) -> String {
    let left = operand(left);
    let right = operand(right);
    let operator = match op {
        BinaryOp::FloatAdd => "+",
        BinaryOp::FloatSub => "-",
        BinaryOp::FloatMul => "*",
        BinaryOp::FloatDiv => "/",
        BinaryOp::FloatPower => return format!("std::pow({left}, {right})"),
        BinaryOp::Add => return format!("add({left}, {right})"),
        BinaryOp::Sub => return format!("sub({left}, {right})"),
        BinaryOp::UnsignedDiv => return format!("from_bits(bits({left}) / bits({right}))"),
        BinaryOp::UnsignedRem => return format!("from_bits(bits({left}) % bits({right}))"),
        BinaryOp::UnsignedGreaterEqual => return format!("bits({left}) >= bits({right})"),
        BinaryOp::ShiftLeft => return format!("shift_left({left}, {right})"),
        BinaryOp::SignedDiv => return format!("signed_div({left}, {right})"),
        BinaryOp::SignedRem => return format!("signed_rem({left}, {right})"),
        BinaryOp::LessThan => "<",
        BinaryOp::LessEqual => "<=",
        BinaryOp::GreaterThan => ">",
        BinaryOp::GreaterEqual => ">=",
        BinaryOp::Equal => "==",
        BinaryOp::NotEqual => "!=",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::ArithmeticShiftRight => return format!("shift_right({left}, {right})"),
        BinaryOp::BoolAnd => "&&",
        BinaryOp::BoolOr => "||",
    };
    format!("{left} {operator} {right}")
}

fn location(
    function: &Function,
    position: crate::source::Position,
    sources: &SourceFiles,
) -> String {
    if function.track_caller {
        "caller".into()
    } else {
        string_literal(&position.diagnostic(sources, ""))
    }
}

fn emit_operation(
    output: &mut String,
    operation: &Operation,
    owner: &Function,
    functions: &[Function],
    sources: &SourceFiles,
) {
    let locals = &owner.locals;
    match operation {
        Operation::Record {
            destination: LocalId(dst),
            fields,
        } => {
            let Type::Record(id) = locals[*dst] else {
                unreachable!()
            };
            let args = fields
                .iter()
                .map(|&field| operand(field))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                output,
                "    v{dst} = record_box<Record{id}>(Record{id}{{{args}}});"
            )
        }
        Operation::FieldLoad {
            destination: LocalId(dst),
            record,
            index,
        } => writeln!(
            output,
            "    v{dst} = {}.value->f{index};",
            sequence_path(record)
        ),
        Operation::FieldStore {
            record,
            index,
            value,
        } => writeln!(
            output,
            "    {}.value->f{index} = {};",
            sequence_path(record),
            operand(*value)
        ),
        Operation::Assign {
            destination: LocalId(dst),
            value,
        } => {
            writeln!(output, "    v{dst} = {};", operand(*value))
        }
        Operation::Binary {
            destination: LocalId(dst),
            op,
            left,
            right,
        } => {
            writeln!(output, "    v{dst} = {};", binary(*op, *left, *right))
        }
        Operation::CountBits {
            destination: LocalId(dst),
            op,
            value,
        } => {
            let function = match op {
                BitCount::Ones => "std::popcount",
                BitCount::TrailingZeros => "std::countr_zero",
            };
            writeln!(
                output,
                "    v{dst} = {function}(bits({}));",
                operand(*value)
            )
        }
        Operation::CheckedBinary {
            destination: LocalId(dst),
            overflow: LocalId(flag),
            op,
            left,
            right,
        } => {
            let helper = match op {
                CheckedOp::Add => "checked_add",
                CheckedOp::Subtract => "checked_sub",
                CheckedOp::Multiply => "checked_mul",
            };
            writeln!(
                output,
                "    std::tie(v{dst}, v{flag}) = {helper}({}, {});",
                operand(*left),
                operand(*right)
            )
        }
        Operation::BitCast {
            destination: LocalId(dst),
            value,
        } => writeln!(
            output,
            "    v{dst} = std::bit_cast<{}>({});",
            type_name(locals[*dst]),
            operand(*value)
        ),
        Operation::NumericCast {
            destination: LocalId(dst),
            value,
        } => writeln!(
            output,
            "    v{dst} = static_cast<{}>({});",
            type_name(locals[*dst]),
            operand(*value)
        ),
        Operation::ZeroExtendToInt {
            destination: LocalId(dst),
            value,
        } => writeln!(
            output,
            "    v{dst} = static_cast<i64>({});",
            operand(*value)
        ),
        Operation::TruncateToChar {
            destination: LocalId(dst),
            value,
        } => {
            writeln!(
                output,
                "    v{dst} = static_cast<byte>({});",
                operand(*value)
            )
        }
        Operation::Call {
            position,
            destination,
            function: FunctionId(id),
            arguments,
        } => {
            output.push_str("    ");
            if let Some(LocalId(dst)) = destination {
                write!(output, "v{dst} = ").unwrap();
            }
            write!(output, "fn{id}(").unwrap();
            for (index, argument) in arguments.iter().enumerate() {
                if index > 0 {
                    output.push_str(", ");
                }
                match *argument {
                    CallArgument::Value(value) if value.ty(locals).owned() => {
                        write!(output, "std::move({})", operand(value)).unwrap();
                    }
                    CallArgument::Value(value) => output.push_str(&operand(value)),
                    CallArgument::FieldRef {
                        root: LocalId(root),
                        index,
                        ..
                    } => write!(output, "v{root}.value->f{index}").unwrap(),
                    CallArgument::Ref(LocalId(local)) => write!(output, "v{local}").unwrap(),
                }
            }
            if functions[*id].track_caller {
                if !arguments.is_empty() {
                    output.push_str(", ");
                }
                output.push_str(&location(
                    owner,
                    position.expect("library call site"),
                    sources,
                ));
            }
            writeln!(output, ");")
        }
        Operation::Select {
            destination: LocalId(dst),
            condition,
            if_true,
            if_false,
        } => {
            writeln!(
                output,
                "    v{dst} = {} ? {} : {};",
                operand(*condition),
                operand(*if_true),
                operand(*if_false)
            )
        }
        Operation::VectorAllocate {
            destination: LocalId(dst),
            length,
            failed: LocalId(flag),
        } => {
            writeln!(
                output,
                "    v{flag} = allocate(v{dst}, {});",
                operand(*length)
            )
        }
        Operation::VectorPush {
            vector,
            value,
            failed: LocalId(flag),
        } => {
            writeln!(
                output,
                "    v{flag} = append({}, {});",
                sequence_path(vector),
                operand(*value)
            )
        }
        Operation::VectorSetLength { vector, length } => {
            writeln!(
                output,
                "    {}.resize(static_cast<std::size_t>({}));",
                sequence_path(vector),
                operand(*length)
            )
        }
        Operation::VectorLength {
            destination: LocalId(dst),
            vector,
        } => {
            writeln!(
                output,
                "    v{dst} = static_cast<i64>({}.size());",
                sequence_path(vector)
            )
        }
        Operation::VectorLoad {
            destination: LocalId(dst),
            vector,
            index,
        } => {
            writeln!(
                output,
                "    v{dst} = {}[static_cast<std::size_t>({})];",
                sequence_path(vector),
                operand(*index)
            )
        }
        Operation::VectorStore {
            vector,
            index,
            value,
        } => {
            writeln!(
                output,
                "    {}[static_cast<std::size_t>({})] = {};",
                sequence_path(vector),
                operand(*index),
                operand(*value)
            )
        }
        Operation::Write(value) => {
            let value = match *value {
                CharOperand::Constant(value) => Operand::Char(value),
                CharOperand::Local(local) => Operand::Local(local),
            };
            writeln!(output, "    std::putchar({});", operand(value))
        }
        Operation::FlushOutput => writeln!(output, "    std::fflush(stdout);"),
        Operation::HasToken {
            destination: LocalId(dst),
        } => writeln!(output, "    v{dst} = (pending_byte = first_byte()) != EOF;"),
        Operation::ReadNonspaceByte {
            destination: LocalId(dst),
        } => writeln!(output, "    v{dst} = first_byte();"),
        Operation::ReadStr {
            line,
            destination: LocalId(dst),
            status: LocalId(status),
        } => {
            writeln!(
                output,
                "    std::tie(v{dst}, v{status}) = read_str({line});"
            )
        }
        Operation::ReadInt {
            destination: LocalId(dst),
            status: LocalId(status),
        } => {
            writeln!(output, "    std::tie(v{dst}, v{status}) = read_int();")
        }
    }
    .unwrap();
}
