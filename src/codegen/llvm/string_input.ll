
; Return an owned string and a status (0 success, 1 EOF, 2 non-ASCII, 3 allocation failure).
define internal { ptr, i64 } @rusk.read.str() {
entry:
  %slot = alloca ptr
  br label %skip_space

skip_space:
  %first = call i32 @getchar()
  %space = call i1 @rusk.input.space(i32 %first)
  br i1 %space, label %skip_space, label %check_eof

check_eof:
  %at_eof = icmp slt i32 %first, 0
  br i1 %at_eof, label %eof, label %allocate

allocate:
  %initial = call ptr @rusk.vec.allocate(i64 0, i64 1)
  store ptr %initial, ptr %slot
  %failed = icmp eq ptr %initial, null
  br i1 %failed, label %allocation_error, label %check_byte

check_byte:
  %byte = phi i32 [ %first, %allocate ], [ %next, %read_next ]
  %ascii = icmp ult i32 %byte, 128
  br i1 %ascii, label %append, label %invalid

append:
  %wide = zext i32 %byte to i64
  %push_failed = call i1 @rusk.vec.push(ptr %slot, i64 %wide, i64 1)
  br i1 %push_failed, label %allocation_error, label %read_next

read_next:
  %next = call i32 @getchar()
  %next_space = call i1 @rusk.input.space(i32 %next)
  %next_eof = icmp slt i32 %next, 0
  %done = or i1 %next_space, %next_eof
  br i1 %done, label %finish, label %check_byte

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
