declare i32 @getchar()

define internal i1 @rusk.input.space(i32 %byte) {
entry:
  %offset = sub i32 %byte, 9
  %control_space = icmp ule i32 %offset, 4
  %ordinary_space = icmp eq i32 %byte, 32
  %space = or i1 %control_space, %ordinary_space
  ret i1 %space
}

; Token reads leave their delimiter here so line reads can return it.
@rusk.input.pending = internal global i32 -1

define internal i32 @rusk.input.take() {
entry:
  %pending = load i32, ptr @rusk.input.pending
  %available = icmp sge i32 %pending, 0
  br i1 %available, label %cached, label %stream
cached:
  store i32 -1, ptr @rusk.input.pending
  ret i32 %pending
stream:
  %byte = call i32 @getchar()
  ret i32 %byte
}

define internal i32 @rusk.input.first() {
entry:
  br label %next
next:
  %byte = call i32 @rusk.input.take()
  %space = call i1 @rusk.input.space(i32 %byte)
  br i1 %space, label %next, label %done
done:
  ret i32 %byte
}
