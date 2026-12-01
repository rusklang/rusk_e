#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
shopt -s nullglob

sources=(tests/cases/*.rusk)
if (( ${#sources[@]} == 0 )); then
    printf 'No Rusk test cases found in tests/cases\n' >&2
    exit 1
fi

for fixture in tests/cases/*.in tests/cases/*.out; do
    if [[ ! -f "${fixture%.*}.rusk" ]]; then
        printf 'Missing Rusk source for %s\n' "$fixture" >&2
        exit 1
    fi
done

for group in tests/cases/*/; do
    if [[ ! -f "${group%/}.rusk" ]]; then
        printf 'Missing Rusk source for %s\n' "$group" >&2
        exit 1
    fi
    for input in "$group"*.in; do
        if [[ ! -f "${input%.in}.out" ]]; then
            printf 'Missing expected output for %s\n' "$input" >&2
            exit 1
        fi
    done
    for expected in "$group"*.out; do
        if [[ ! -f "${expected%.out}.in" ]]; then
            printf 'Missing input for %s\n' "$expected" >&2
            exit 1
        fi
    done
done

work_dir=$(mktemp -d)
trap 'rm -rf -- "$work_dir"' EXIT

check_output() {
    local input=$1 expected=$2
    "$work_dir/program" <"$input" >"$work_dir/actual.out"
    diff -u -- "$expected" "$work_dir/actual.out"
    "$work_dir/transpiled" <"$input" >"$work_dir/actual.out"
    diff -u -- "$expected" "$work_dir/actual.out"
}

for source in "${sources[@]}"; do
    stem=${source%.rusk}
    inputs=("$stem"/*.in)
    if [[ ! -f "$stem.out" ]] && { [[ -f "$stem.in" ]] || (( ${#inputs[@]} == 0 )); }; then
        printf 'Missing expected output for %s\n' "$source" >&2
        exit 1
    fi

    printf 'Testing %s\n' "$source"
    cargo run --locked --quiet -- compile "$source" -o "$work_dir/program"
    cargo run --locked --quiet -- transpile "$source" --target llvm-ir -o "$work_dir/program.ll"
    cargo run --locked --quiet -- transpile "$source" >"$work_dir/stdout.ll"
    diff -u -- "$work_dir/program.ll" "$work_dir/stdout.ll"
    [[ -s "$work_dir/program.ll" ]]
    "${CLANG:-clang}" -Wno-override-module "$work_dir/program.ll" -o "$work_dir/transpiled"

    if [[ -f "$stem.out" ]]; then
        input="$stem.in"
        if [[ ! -f "$input" ]]; then
            input=/dev/null
        fi
        check_output "$input" "$stem.out"
    fi
    for input in "${inputs[@]}"; do
        printf '  Input %s\n' "$input"
        check_output "$input" "${input%.in}.out"
    done
done

if cargo run --locked --quiet -- transpile --target cpp "${sources[0]}" -o "$work_dir/program.cpp" 2>"$work_dir/error"; then
    printf 'Expected the cpp target to fail\n' >&2
    exit 1
fi
grep -Fxq "transpile target 'cpp' is not implemented" "$work_dir/error"
[[ ! -e "$work_dir/program.cpp" ]]

check_arithmetic_error() {
    local column=$1 message=$2 expression=$3 status=0
    local source="$work_dir/arithmetic % 例.rusk"
    printf 'Testing %s in %s\n' "$message" "$expression"
    printf 'wt 7;\nwt %s;\nwt 9;\n' "$expression" >"$source"
    printf '7\n' >"$work_dir/before-overflow.out"
    printf '%s:2:%s: %s\n' "$source" "$column" "$message" >"$work_dir/expected.err"
    cargo run --locked --quiet -- compile "$source" -o "$work_dir/overflow"
    "$work_dir/overflow" </dev/null >"$work_dir/actual.out" 2>"$work_dir/actual.err" || status=$?
    if [[ $status -ne 1 ]]; then
        printf 'Expected the runtime error to exit with status 1, got %s\n' "$status" >&2
        exit 1
    fi
    diff -u -- "$work_dir/before-overflow.out" "$work_dir/actual.out"
    diff -u -- "$work_dir/expected.err" "$work_dir/actual.err"
}
check_arithmetic_error 24 'integer overflow' '9223372036854775807 + 1 - 1'
check_arithmetic_error 25 'integer overflow' '-9223372036854775808 - 1'
check_arithmetic_error 4 'integer overflow' '-(-9223372036854775808)'
check_arithmetic_error 24 'integer overflow' '9223372036854775807 - (-1)'
check_arithmetic_error 24 'integer overflow' '9223372036854775807 * 2'
check_arithmetic_error 25 'integer overflow' '-9223372036854775808 / -1'
check_arithmetic_error 7 'division by zero' '12 / 0'
check_arithmetic_error 7 'division by zero' '12 % (1 - 1)'

input_source="$work_dir/input.rusk"
printf 'wt 7;\nin x: Int, y: Int;\nwt x + y;\n' >"$input_source"
cargo run --locked --quiet -- compile "$input_source" -o "$work_dir/input"
printf '7\n' >"$work_dir/before-error.out"

check_input_error() {
    local column=$1 message=$2 input=$3 status=0
    printf 'Testing input error: %s\n' "$message"
    printf '%s' "$input" >"$work_dir/input.in"
    "$work_dir/input" <"$work_dir/input.in" >"$work_dir/actual.out" 2>"$work_dir/actual.err" || status=$?
    if [[ $status -ne 1 ]]; then
        printf 'Expected the input error to exit with status 1, got %s\n' "$status" >&2
        exit 1
    fi
    printf '%s:2:%s: %s\n' "$input_source" "$column" "$message" >"$work_dir/expected.err"
    diff -u -- "$work_dir/before-error.out" "$work_dir/actual.out"
    diff -u -- "$work_dir/expected.err" "$work_dir/actual.err"
}
check_input_error 4 'unexpected EOF' $' \t\n'
check_input_error 12 'unexpected EOF' '1'
check_input_error 4 'invalid integer input' '12abc'
check_input_error 12 'invalid integer input' '1 -'
check_input_error 4 'integer input out of range' '9223372036854775808'
check_input_error 12 'integer input out of range' '1 -9223372036854775809'
