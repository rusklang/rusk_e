
; Return an owned string and a status (0 success, 1 EOF, 2 non-ASCII, 3 allocation failure).
define internal { ptr, i64 } @rusk.read.str(i1 %line) {
entry:
  %slot = alloca ptr
  br i1 %line, label %line_start, label %token_start
line_start:
  %raw = call i32 @rusk.input.take()
  br label %check_eof
token_start:
  %nonspace = call i32 @rusk.input.first()
  br label %check_eof
check_eof:
  %first = phi i32 [ %raw, %line_start ], [ %nonspace, %token_start ]
  %at_eof = icmp slt i32 %first, 0
  br i1 %at_eof, label %eof, label %allocate

allocate:
  %initial = call ptr @rusk.vec.allocate(i64 0, i64 1)
  store ptr %initial, ptr %slot
  %failed = icmp eq ptr %initial, null
  br i1 %failed, label %allocation_error, label %check_byte

check_byte:
  %byte = phi i32 [ %first, %allocate ], [ %next, %read_next ]
  %eof_after = icmp slt i32 %byte, 0
  %space = call i1 @rusk.input.space(i32 %byte)
  %lf = icmp eq i32 %byte, 10
  %delimiter = select i1 %line, i1 %lf, i1 %space
  %done = or i1 %eof_after, %delimiter
  br i1 %done, label %end_text, label %check_ascii
check_ascii:
  %ascii = icmp ult i32 %byte, 128
  br i1 %ascii, label %append, label %invalid

append:
  %character = trunc i32 %byte to i8
  %push_failed = call i1 @rusk.vec.push.i8(ptr %slot, i8 %character)
  br i1 %push_failed, label %allocation_error, label %read_next

read_next:
  %next = call i32 @getchar()
  br label %check_byte

end_text:
  br i1 %line, label %line_end, label %token_end
token_end:
  store i32 %byte, ptr @rusk.input.pending
  br label %finish
line_end:
  %text = load ptr, ptr %slot
  %length = load i64, ptr %text
  %empty = icmp eq i64 %length, 0
  br i1 %empty, label %finish, label %check_cr
check_cr:
  %last = sub i64 %length, 1
  %data = getelementptr i64, ptr %text, i64 2
  %address = getelementptr i8, ptr %data, i64 %last
  %tail = load i8, ptr %address
  %cr = icmp eq i8 %tail, 13
  %trimmed = select i1 %cr, i64 %last, i64 %length
  store i64 %trimmed, ptr %text
  br label %finish
finish:
  %value = load ptr, ptr %slot
  %result = insertvalue { ptr, i64 } zeroinitializer, ptr %value, 0
  ret { ptr, i64 } %result

eof:
  ret { ptr, i64 } { ptr null, i64 1 }

invalid:
  %invalid_data = load ptr, ptr %slot
  call void @free(ptr %invalid_data)
  ret { ptr, i64 } { ptr null, i64 2 }

allocation_error:
  %partial = load ptr, ptr %slot
  call void @free(ptr %partial)
  ret { ptr, i64 } { ptr null, i64 3 }
}
