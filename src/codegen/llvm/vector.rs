use std::fmt::Write;

// The allocation contains two i64 header fields (length and capacity), then elements of the given width.
pub(super) fn emit(ir: &mut String) {
    let bits = usize::BITS;
    let max_element_bytes = isize::MAX - 16;
    writeln!(ir, "\ndeclare ptr @calloc(i{bits}, i{bits})").unwrap();
    writeln!(ir, "declare ptr @realloc(ptr, i{bits})").unwrap();
    ir.push_str(
        "declare void @free(ptr)\ndeclare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1 immarg)\n",
    );
    ir.push_str("\ndefine internal ptr @rusk.vec.allocate(i64 %length, i64 %width) {\nentry:\n");
    writeln!(ir, "  %limit = udiv i64 {max_element_bytes}, %width").unwrap();
    ir.push_str("  %too_large = icmp ugt i64 %length, %limit\n");
    ir.push_str(concat!(
        "  br i1 %too_large, label %failure, label %allocate\n",
        "allocate:\n",
        "  %payload = mul i64 %length, %width\n",
        "  %bytes = add i64 %payload, 16\n",
    ));
    let bytes = native_size(ir, "%bytes");
    writeln!(ir, "  %data = call ptr @calloc(i{bits} 1, i{bits} {bytes})").unwrap();
    ir.push_str(concat!(
        "  %is_null = icmp eq ptr %data, null\n",
        "  br i1 %is_null, label %failure, label %success\n",
        "success:\n",
        "  store i64 %length, ptr %data\n",
        "  %capacity_ptr = getelementptr i64, ptr %data, i64 1\n",
        "  store i64 %length, ptr %capacity_ptr\n",
        "  ret ptr %data\n",
        "failure:\n",
        "  ret ptr null\n",
        "}\n",
        "\n",
        "define internal ptr @rusk.vec.clone(ptr %source, i64 %width) {\n",
        "entry:\n",
        "  %length = load i64, ptr %source\n",
        "  %copy = call ptr @rusk.vec.allocate(i64 %length, i64 %width)\n",
        "  %is_null = icmp eq ptr %copy, null\n",
        "  br i1 %is_null, label %failure, label %success\n",
        "success:\n",
        "  %from = getelementptr i64, ptr %source, i64 2\n",
        "  %to = getelementptr i64, ptr %copy, i64 2\n",
        "  %bytes = mul i64 %length, %width\n",
        "  call void @llvm.memcpy.p0.p0.i64(ptr %to, ptr %from, i64 %bytes, i1 false)\n",
        "  ret ptr %copy\n",
        "failure:\n",
        "  call void @exit(i32 1)\n",
        "  unreachable\n",
        "}\n",
    ));

    ir.push_str(concat!(
        "\ndefine internal ptr @rusk.vec.append.slot(ptr %slot, i64 %width) {\n",
        "entry:\n",
        "  %old = load ptr, ptr %slot\n",
        "  %length = load i64, ptr %old\n",
        "  %capacity_ptr = getelementptr i64, ptr %old, i64 1\n",
        "  %capacity = load i64, ptr %capacity_ptr\n",
        "  %has_room = icmp ult i64 %length, %capacity\n",
        "  br i1 %has_room, label %append, label %full\n",
        "full:\n",
    ));
    writeln!(ir, "  %limit = udiv i64 {max_element_bytes}, %width").unwrap();
    ir.push_str("  %at_limit = icmp eq i64 %capacity, %limit\n");
    ir.push_str(concat!(
        "  br i1 %at_limit, label %failure, label %grow\n",
        "grow:\n",
        "  %double = mul i64 %capacity, 2\n",
        "  %candidate = add i64 %double, 1\n",
    ));
    ir.push_str(concat!(
        "  %too_large = icmp ugt i64 %candidate, %limit\n",
        "  %new_capacity = select i1 %too_large, i64 %limit, i64 %candidate\n",
        "  %payload = mul i64 %new_capacity, %width\n",
        "  %bytes = add i64 %payload, 16\n",
    ));
    let bytes = native_size(ir, "%bytes");
    writeln!(ir, "  %new = call ptr @realloc(ptr %old, i{bits} {bytes})").unwrap();
    ir.push_str(concat!(
        "  %is_null = icmp eq ptr %new, null\n",
        "  br i1 %is_null, label %failure, label %grown\n",
        "grown:\n",
        "  store ptr %new, ptr %slot\n",
        "  %new_capacity_ptr = getelementptr i64, ptr %new, i64 1\n",
        "  store i64 %new_capacity, ptr %new_capacity_ptr\n",
        "  br label %append\n",
        "append:\n",
        "  %data = phi ptr [ %old, %entry ], [ %new, %grown ]\n",
        "  %scaled = mul i64 %length, %width\n",
        "  %offset = add i64 %scaled, 16\n",
        "  %element = getelementptr i8, ptr %data, i64 %offset\n",
        "  %new_length = add i64 %length, 1\n",
        "  store i64 %new_length, ptr %data\n",
        "  ret ptr %element\n",
        "failure:\n",
        "  ret ptr null\n",
        "}\n",
        "define internal i1 @rusk.vec.push(ptr %slot, i64 %value, i64 %width) {\n",
        "  %element = call ptr @rusk.vec.append.slot(ptr %slot, i64 %width)\n",
        "  %failed = icmp eq ptr %element, null\n",
        "  br i1 %failed, label %failure, label %append\n",
        "append:\n",
        "  %is_byte = icmp eq i64 %width, 1\n",
        "  br i1 %is_byte, label %append_byte, label %append_int\n",
        "append_byte:\n",
        "  %byte = trunc i64 %value to i8\n",
        "  store i8 %byte, ptr %element\n",
        "  br label %finish\n",
        "append_int:\n",
        "  store i64 %value, ptr %element\n",
        "  br label %finish\n",
        "finish:\n",
        "  ret i1 false\n",
        "failure:\n",
        "  ret i1 true\n",
        "}\n",
    ));
}

fn native_size<'a>(ir: &mut String, value: &'a str) -> &'a str {
    let bits = usize::BITS;
    if bits == 64 {
        value
    } else {
        writeln!(ir, "  %native_size = trunc i64 {value} to i{bits}").unwrap();
        "%native_size"
    }
}
