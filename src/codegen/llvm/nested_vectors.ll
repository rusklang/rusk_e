; levels counts the layers of owned child pointers above the flat payload.
define internal ptr @rusk.vec.deep.clone(ptr %src, i64 %levels, i64 %leaf_width, ptr %clone_leaf) {
entry:
  %flat = icmp eq i64 %levels, 0
  br i1 %flat, label %leaf, label %outer
leaf:
  %has_clone = icmp ne ptr %clone_leaf, null
  br i1 %has_clone, label %record, label %sequence
record:
  %record_copy = call ptr %clone_leaf(ptr %src)
  ret ptr %record_copy
sequence:
  %flat_copy = call ptr @rusk.vec.clone(ptr %src, i64 %leaf_width)
  ret ptr %flat_copy
outer:
  %size = load i64, ptr %src
  %copy = call ptr @rusk.vec.allocate(i64 %size, i64 PTR_WIDTH)
  %failed = icmp eq ptr %copy, null
  br i1 %failed, label %failure, label %start
failure:
  call void @exit(i32 1)
  unreachable
start:
  %children = getelementptr i64, ptr %src, i64 2
  %copies = getelementptr i64, ptr %copy, i64 2
  %next_level = sub i64 %levels, 1
  br label %test
test:
  %i = phi i64 [ 0, %start ], [ %next, %body ]
  %done = icmp eq i64 %i, %size
  br i1 %done, label %finish, label %body
body:
  %from = getelementptr ptr, ptr %children, i64 %i
  %to = getelementptr ptr, ptr %copies, i64 %i
  %child = load ptr, ptr %from
  %new = call ptr @rusk.vec.deep.clone(ptr %child, i64 %next_level, i64 %leaf_width, ptr %clone_leaf)
  store ptr %new, ptr %to
  %next = add i64 %i, 1
  br label %test
finish:
  ret ptr %copy
}

define internal void @rusk.vec.drop(ptr %src, i64 %levels, ptr %drop_leaf) {
entry:
  %null = icmp eq ptr %src, null
  br i1 %null, label %done, label %present
present:
  %flat = icmp eq i64 %levels, 0
  br i1 %flat, label %leaf, label %outer
leaf:
  %has_drop = icmp ne ptr %drop_leaf, null
  br i1 %has_drop, label %record, label %release
record:
  call void %drop_leaf(ptr %src)
  ret void
outer:
  %size = load i64, ptr %src
  %children = getelementptr i64, ptr %src, i64 2
  %next_level = sub i64 %levels, 1
  br label %test
test:
  %i = phi i64 [ 0, %outer ], [ %next, %body ]
  %finished = icmp eq i64 %i, %size
  br i1 %finished, label %release, label %body
body:
  %address = getelementptr ptr, ptr %children, i64 %i
  %child = load ptr, ptr %address
  call void @rusk.vec.drop(ptr %child, i64 %next_level, ptr %drop_leaf)
  %next = add i64 %i, 1
  br label %test
release:
  call void @free(ptr %src)
  br label %done
done:
  ret void
}

define internal i1 @rusk.vec.push.child(ptr %slot, ptr %child, i64 %levels, i64 %leaf_width, ptr %clone_leaf) {
entry:
  %address = call ptr @rusk.vec.append.slot(ptr %slot, i64 PTR_WIDTH)
  %failed = icmp eq ptr %address, null
  br i1 %failed, label %done, label %append
append:
  %copy = call ptr @rusk.vec.deep.clone(ptr %child, i64 %levels, i64 %leaf_width, ptr %clone_leaf)
  store ptr %copy, ptr %address
  br label %done
done:
  ret i1 %failed
}
