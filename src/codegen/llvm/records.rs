use super::{llvm_type, sequence_layout};
use crate::lir::{Program, Type};
use crate::types::Scalar;
use std::collections::BTreeMap;
use std::fmt::Write;

pub(super) fn clone_layout(ty: Type) -> (usize, usize, String) {
    if let Some((id, depth)) = ty.record_leaf() {
        return (depth, size_of::<usize>(), format!("@record.{id}.clone"));
    }
    let (levels, width) = sequence_layout(ty);
    (levels, width, "null".into())
}

pub(super) fn clone_value(ty: Type, v: &str) -> String {
    if let Type::Record(id) = ty {
        return format!("call ptr @record.{id}.clone(ptr {v})");
    }
    let (levels, width, callback) = clone_layout(ty);
    if levels == 0 {
        format!("call ptr @rusk.vec.clone(ptr {v}, i64 {width})")
    } else {
        format!("call ptr @rusk.vec.deep.clone(ptr {v}, i64 {levels}, i64 {width}, ptr {callback})")
    }
}

pub(super) fn drop_value(ty: Type, v: &str) -> String {
    if let Some((id, depth)) = ty.record_leaf() {
        if depth == 0 {
            return format!("call void @record.{id}.drop(ptr {v})");
        }
        return format!("call void @rusk.vec.drop(ptr {v}, i64 {depth}, ptr @record.{id}.drop)");
    }
    let (levels, _) = sequence_layout(ty);
    if levels == 0 {
        format!("call void @free(ptr {v})")
    } else {
        format!("call void @rusk.vec.drop(ptr {v}, i64 {levels}, ptr null)")
    }
}

fn symbol(ty: Type) -> String {
    match ty {
        Type::Vector { depth, base } => format!(
            "vec.{depth}.{}",
            match base {
                Scalar::Record(id) => format!("record.{id}"),
                _ => format!("{base:?}"),
            }
        ),
        Type::Record(id) => format!("record.{id}"),
        _ => format!("{ty:?}"),
    }
}

pub(super) fn equal(ty: Type, a: &str, b: &str) -> String {
    if ty.owned() {
        format!("call i1 @eq.{}(ptr {a}, ptr {b})", symbol(ty))
    } else if ty == Type::Float {
        format!("fcmp oeq double {a}, {b}")
    } else {
        format!("icmp eq {} {a}, {b}", llvm_type(ty))
    }
}

pub(super) fn emit(ir: &mut String, program: &Program) {
    if program.records.is_empty() {
        return;
    }
    let mut sequences = BTreeMap::new();
    for &ty in program.records.values().flat_map(|r| &r.fields).chain(
        std::iter::once(&program.entry)
            .chain(&program.functions)
            .flat_map(|f| &f.locals),
    ) {
        let mut ty = ty;
        while let Some(child) = ty.sequence_element() {
            sequences.insert(symbol(ty), child);
            ty = child;
        }
    }
    for (name, child) in sequences {
        let elem = llvm_type(child);
        writeln!(
            ir,
            "define internal i1 @eq.{name}(ptr %a, ptr %b) {{
entry:
  %la = load i64, ptr %a
  %lb = load i64, ptr %b
  %same = icmp eq i64 %la, %lb
  %a0 = getelementptr i64, ptr %a, i64 2
  %b0 = getelementptr i64, ptr %b, i64 2
  br i1 %same, label %loop, label %no
loop:
  %i = phi i64 [0, %entry], [%next, %body]
  %done = icmp eq i64 %i, %la
  br i1 %done, label %yes, label %body
body:
  %pa = getelementptr {elem}, ptr %a0, i64 %i
  %pb = getelementptr {elem}, ptr %b0, i64 %i
  %av = load {elem}, ptr %pa
  %bv = load {elem}, ptr %pb
  %ok = {}
  %next = add i64 %i, 1
  br i1 %ok, label %loop, label %no
no:
  ret i1 false
yes:
  ret i1 true
}}",
            equal(child, "%av", "%bv")
        )
        .unwrap();
    }
    for (id, record) in &program.records {
        let fields = &record.fields;
        let bits = usize::BITS;
        let count_index = fields.len();
        let mut members = fields
            .iter()
            .map(|&ty| llvm_type(ty))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if record.immutable {
            members.push(format!("i{bits}"));
        }
        let layout = members.join(", ");
        let initialize = if record.immutable {
            format!(
                "  %count = getelementptr %record.{id}, ptr %mem, i32 0, i32 {count_index}\n  store i{bits} 1, ptr %count\n"
            )
        } else {
            String::new()
        };
        writeln!(ir, "%record.{id} = type {{ {layout} }}").unwrap();
        writeln!(
            ir,
            "define internal ptr @record.{id}.new() {{
  %end = getelementptr %record.{id}, ptr null, i32 1
  %size = ptrtoint ptr %end to i{bits}
  %empty = icmp eq i{bits} %size, 0
  %bytes = select i1 %empty, i{bits} 1, i{bits} %size
  %mem = call ptr @calloc(i{bits} 1, i{bits} %bytes)
  %failed = icmp eq ptr %mem, null
  br i1 %failed, label %oom, label %done
oom:
  call void @exit(i32 1)
  unreachable
done:
{initialize}  ret ptr %mem
}}"
        )
        .unwrap();
        if record.immutable {
            writeln!(
                ir,
                "define internal ptr @record.{id}.clone(ptr %src) {{
  %null = icmp eq ptr %src, null
  br i1 %null, label %done, label %retain
retain:
  %count = getelementptr %record.{id}, ptr %src, i32 0, i32 {count_index}
  %old = load i{bits}, ptr %count
  %next = add i{bits} %old, 1
  store i{bits} %next, ptr %count
  br label %done
done:
  ret ptr %src
}}"
            )
            .unwrap();
        } else {
            writeln!(ir,"define internal ptr @record.{id}.clone(ptr %src) {{\n  %dst = call ptr @record.{id}.new()").unwrap();
            for (i, &ty) in fields.iter().enumerate() {
                let kind = llvm_type(ty);
                writeln!(ir,"  %p{i} = getelementptr %record.{id}, ptr %src, i32 0, i32 {i}\n  %v{i} = load {kind}, ptr %p{i}\n  %q{i} = getelementptr %record.{id}, ptr %dst, i32 0, i32 {i}").unwrap();
                let mut val = format!("%v{i}");
                if ty.owned() {
                    writeln!(ir, "  %c{i} = {}", clone_value(ty, &val)).unwrap();
                    val = format!("%c{i}");
                }
                writeln!(ir, "  store {kind} {val}, ptr %q{i}").unwrap();
            }
            ir.push_str("  ret ptr %dst\n}\n");
        }
        writeln!(ir,"define internal void @record.{id}.drop(ptr %src) {{\n  %null = icmp eq ptr %src, null\n  br i1 %null, label %done, label %release\nrelease:").unwrap();
        if record.immutable {
            writeln!(
                ir,
                "  %count = getelementptr %record.{id}, ptr %src, i32 0, i32 {count_index}
  %old = load i{bits}, ptr %count
  %next = sub i{bits} %old, 1
  store i{bits} %next, ptr %count
  %last = icmp eq i{bits} %next, 0
  br i1 %last, label %destroy, label %done
destroy:"
            )
            .unwrap();
        }
        for (i, &ty) in fields.iter().enumerate().filter(|(_, ty)| ty.owned()) {
            writeln!(ir,"  %p{i} = getelementptr %record.{id}, ptr %src, i32 0, i32 {i}\n  %v{i} = load ptr, ptr %p{i}\n  {}",drop_value(ty,&format!("%v{i}"))).unwrap();
        }
        ir.push_str("  call void @free(ptr %src)\n  br label %done\ndone:\n  ret void\n}\n");
        writeln!(ir, "define internal i1 @eq.record.{id}(ptr %a, ptr %b) {{").unwrap();
        for (i, &ty) in fields.iter().enumerate() {
            let kind = llvm_type(ty);
            writeln!(ir,"  %pa{i} = getelementptr %record.{id}, ptr %a, i32 0, i32 {i}\n  %pb{i} = getelementptr %record.{id}, ptr %b, i32 0, i32 {i}\n  %a{i} = load {kind}, ptr %pa{i}\n  %b{i} = load {kind}, ptr %pb{i}\n  %ok{i} = {}\n  br i1 %ok{i}, label %next{i}, label %no\nnext{i}:",equal(ty,&format!("%a{i}"),&format!("%b{i}"))).unwrap();
        }
        ir.push_str("  ret i1 true\nno:\n  ret i1 false\n}\n");
    }
}
