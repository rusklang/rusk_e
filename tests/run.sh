#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
shopt -s nullglob

sources=(tests/cases/*.rusk)
if (( ${#sources[@]} == 0 )); then
    printf 'No Rusk test cases found in tests/cases\n' >&2
    exit 1
fi

for expected in tests/cases/*.out; do
    if [[ ! -f "${expected%.out}.rusk" ]]; then
        printf 'Missing Rusk source for %s\n' "$expected" >&2
        exit 1
    fi
done

work_dir=$(mktemp -d)
trap 'rm -rf -- "$work_dir"' EXIT

for source in "${sources[@]}"; do
    expected=${source%.rusk}.out
    if [[ ! -f "$expected" ]]; then
        printf 'Missing expected output for %s\n' "$source" >&2
        exit 1
    fi
    printf 'Testing %s\n' "$source"
    cargo run --locked --quiet -- compile "$source" -o "$work_dir/program"
    "$work_dir/program" </dev/null >"$work_dir/actual.out"
    diff -u -- "$expected" "$work_dir/actual.out"

    cargo run --locked --quiet -- transpile "$source" --target llvm-ir -o "$work_dir/program.ll"
    cargo run --locked --quiet -- transpile "$source" >"$work_dir/stdout.ll"
    diff -u -- "$work_dir/program.ll" "$work_dir/stdout.ll"
    [[ -s "$work_dir/program.ll" ]]
    "${CLANG:-clang}" -Wno-override-module "$work_dir/program.ll" -o "$work_dir/transpiled"
    "$work_dir/transpiled" </dev/null >"$work_dir/actual.out"
    diff -u -- "$expected" "$work_dir/actual.out"
done

if cargo run --locked --quiet -- transpile --target cpp "${sources[0]}" -o "$work_dir/program.cpp" 2>"$work_dir/error"; then
    printf 'Expected the cpp target to fail\n' >&2
    exit 1
fi
grep -Fxq "transpile target 'cpp' is not implemented" "$work_dir/error"
[[ ! -e "$work_dir/program.cpp" ]]
