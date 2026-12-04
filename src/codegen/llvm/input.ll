declare i32 @getchar()

define internal i1 @rusk.input.space(i32 %byte) {
entry:
  %offset = sub i32 %byte, 9
  %control_space = icmp ule i32 %offset, 4
  %ordinary_space = icmp eq i32 %byte, 32
  %space = or i1 %control_space, %ordinary_space
  ret i1 %space
}
