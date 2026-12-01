#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
shopt -s nullglob

groups=(tests/cases/*/)
if (( ${#groups[@]} == 0 )); then
    printf 'No Rusk test cases found in tests/cases\n' >&2
    exit 1
fi

for fixture in tests/cases/*.rusk tests/cases/*.in tests/cases/*.out tests/cases/*.err; do
    printf 'Place test files in a test case directory: %s\n' "$fixture" >&2
    exit 1
done

for group in "${groups[@]}"; do
    if [[ ! -f "${group}main.rusk" ]]; then
        printf 'Missing main.rusk in %s\n' "$group" >&2
        exit 1
    fi
    for fixture in "$group"*.in "$group"*.err; do
        if [[ ! -f "${fixture%.*}.out" ]]; then
            printf 'Missing expected output for %s\n' "$fixture" >&2
            exit 1
        fi
    done
    outputs=("$group"*.out)
    if (( ${#outputs[@]} == 0 )); then
        printf 'Missing expected output in %s\n' "$group" >&2
        exit 1
    fi
done

work_dir=$(mktemp -d)
trap 'rm -rf -- "$work_dir"' EXIT

check_output() {
    local executable=$1 expected=$2 status=0 expected_status=0
    local stem=${expected%.out}
    local input=/dev/null error=/dev/null
    if [[ -f "$stem.in" ]]; then
        input="$stem.in"
    fi
    if [[ -f "$stem.err" ]]; then
        error="$stem.err"
        expected_status=1
    fi

    "$executable" <"$input" >"$work_dir/actual.out" 2>"$work_dir/actual.err" || status=$?
    if [[ $status -ne $expected_status ]]; then
        printf '%s: expected exit status %s, got %s\n' "$expected" "$expected_status" "$status" >&2
        cat "$work_dir/actual.err" >&2
        return 1
    fi
    diff -u -- "$expected" "$work_dir/actual.out"
    diff -u -- "$error" "$work_dir/actual.err"
}

for group in "${groups[@]}"; do
    source="${group}main.rusk"
    printf 'Testing %s\n' "$source"
    cargo run --locked --quiet -- compile "$source" -o "$work_dir/program"
    cargo run --locked --quiet -- transpile "$source" --target llvm-ir -o "$work_dir/program.ll"
    cargo run --locked --quiet -- transpile "$source" >"$work_dir/stdout.ll"
    diff -u -- "$work_dir/program.ll" "$work_dir/stdout.ll"
    [[ -s "$work_dir/program.ll" ]]
    "${CLANG:-clang}" -Wno-override-module "$work_dir/program.ll" -o "$work_dir/transpiled"

    for expected in "$group"*.out; do
        printf '  Case %s\n' "$expected"
        check_output "$work_dir/program" "$expected"
        check_output "$work_dir/transpiled" "$expected"
    done
done

if cargo run --locked --quiet -- transpile --target cpp "${groups[0]}main.rusk" -o "$work_dir/program.cpp" 2>"$work_dir/error"; then
    printf 'Expected the cpp target to fail\n' >&2
    exit 1
fi
grep -Fxq "transpile target 'cpp' is not implemented" "$work_dir/error"
[[ ! -e "$work_dir/program.cpp" ]]
