declare i32 @getchar()

define internal i1 @rusk.input.space(i32 %byte) {
entry:
  %offset = sub i32 %byte, 9
  %control_space = icmp ule i32 %offset, 4
  %ordinary_space = icmp eq i32 %byte, 32
  %space = or i1 %control_space, %ordinary_space
  ret i1 %space
}

; Return the value and a status (0 success, 1 EOF, 2 invalid token, 3 out of range).
define internal { i64, i64 } @rusk.read.int() {
entry:
  call i32 @fflush(ptr null)
  br label %skip_space

skip_space:
  %byte = call i32 @getchar()
  %space = call i1 @rusk.input.space(i32 %byte)
  br i1 %space, label %skip_space, label %check_eof

check_eof:
  %end_before_token = icmp slt i32 %byte, 0
  br i1 %end_before_token, label %eof, label %sign

sign:
  %negative = icmp eq i32 %byte, 45
  %positive_sign = icmp eq i32 %byte, 43
  %has_sign = or i1 %negative, %positive_sign
  br i1 %has_sign, label %after_sign, label %digits

after_sign:
  %signed_first = call i32 @getchar()
  br label %digits

digits:
  %current = phi i32 [ %byte, %sign ], [ %signed_first, %after_sign ], [ %next, %accumulate ]
  %magnitude = phi i64 [ 0, %sign ], [ 0, %after_sign ], [ %new_magnitude, %accumulate ]
  %digit = sub i32 %current, 48
  %decimal = icmp ule i32 %digit, 9
  br i1 %decimal, label %check_range, label %invalid

check_range:
  ; Both signed limits share the first 18 decimal digits.
  %at_limit = icmp eq i64 %magnitude, 922337203685477580
  %beyond_limit = icmp ugt i64 %magnitude, 922337203685477580
  %last_digit = select i1 %negative, i32 8, i32 7
  %digit_too_large = icmp ugt i32 %digit, %last_digit
  %too_large_at_limit = and i1 %at_limit, %digit_too_large
  %overflow = or i1 %beyond_limit, %too_large_at_limit
  br i1 %overflow, label %out_of_range, label %accumulate

accumulate:
  %scaled = mul i64 %magnitude, 10
  %wide_digit = zext i32 %digit to i64
  %new_magnitude = add i64 %scaled, %wide_digit
  %next = call i32 @getchar()
  %trailing_space = call i1 @rusk.input.space(i32 %next)
  %end_after_token = icmp slt i32 %next, 0
  %token_finished = or i1 %trailing_space, %end_after_token
  br i1 %token_finished, label %finish, label %digits

finish:
  %negative_value = sub i64 0, %new_magnitude
  %value = select i1 %negative, i64 %negative_value, i64 %new_magnitude
  %result = insertvalue { i64, i64 } zeroinitializer, i64 %value, 0
  ret { i64, i64 } %result

eof:
  ret { i64, i64 } { i64 0, i64 1 }
invalid:
  ret { i64, i64 } { i64 0, i64 2 }
out_of_range:
  ret { i64, i64 } { i64 0, i64 3 }
}
