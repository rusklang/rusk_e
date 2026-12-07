#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
shopt -s nullglob

if [[ -n ${RUSK:-} ]]; then
    rusk=("$RUSK")
else
    rusk=(cargo run --locked --quiet --)
fi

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
        if grep -qF '@ROOT@/' "$error"; then
            error="$work_dir/expected.err"
            python3 - "$stem.err" "$error" <<'PYERR'
import os, sys
from pathlib import Path
Path(sys.argv[2]).write_bytes(Path(sys.argv[1]).read_bytes().replace(b"@ROOT@/", os.getcwdb() + b"/"))
PYERR
        fi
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

check_interactive() (
    local executable=$1 expected actual reader writer
    coproc RUSK_IO { exec "$executable"; }
    local pid=$RUSK_IO_PID
    trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
    local read_end=${RUSK_IO[0]} write_end=${RUSK_IO[1]}
    exec {reader}<&"$read_end" {writer}>&"$write_end"
    exec {read_end}<&- {write_end}>&-


    for expected in 'number?' 'text?' '7 eagle'; do
        if ! IFS= read -r -t 5 -u "$reader" actual || [[ $actual != "$expected" ]]; then
            printf '%s: expected interactive output %q, got %q\n' "$executable" "$expected" "$actual" >&2
            return 1
        fi
        case "$expected" in
            'number?') printf '7\n' >&"$writer" ;;
            'text?')
                printf 'eagle\n' >&"$writer"
                exec {writer}>&-
                ;;
        esac
    done
    wait "$pid"
    trap - EXIT
)

for group in "${groups[@]}"; do
    source="${group}main.rusk"
    printf 'Testing %s\n' "$source"
    "${rusk[@]}" compile "$source" -o "$work_dir/program"
    "${rusk[@]}" compile -O0 "$source" -o "$work_dir/unoptimized"
    "${rusk[@]}" transpile "$source" --target llvm-ir -o "$work_dir/program.ll"
    "${rusk[@]}" transpile "$source" >"$work_dir/stdout.ll"
    diff -u -- "$work_dir/program.ll" "$work_dir/stdout.ll"
    [[ -s "$work_dir/program.ll" ]]
    "${CLANG:-clang}" -Wno-override-module "$work_dir/program.ll" -lm -o "$work_dir/transpiled"
    "${rusk[@]}" transpile "$source" --target cpp -o "$work_dir/program.cpp"
    "${CXX:-c++}" -std=c++20 -pedantic-errors -O2 "$work_dir/program.cpp" -o "$work_dir/generated-cpp"

    for expected in "$group"*.out; do
        printf '  Case %s\n' "$expected"
        check_output "$work_dir/program" "$expected"
        check_output "$work_dir/unoptimized" "$expected"
        check_output "$work_dir/transpiled" "$expected"
        check_output "$work_dir/generated-cpp" "$expected"
    done
    if [[ $group == tests/cases/interactive_io/ || $group == tests/cases/explicit_flush/ ]]; then
        check_interactive "$work_dir/program"
        check_interactive "$work_dir/unoptimized"
        check_interactive "$work_dir/transpiled"
        check_interactive "$work_dir/generated-cpp"
    fi
done

CLANG=/nonexistent/rusk-clang "${rusk[@]}" transpile --target cpp "$source" >"$work_dir/stdout.cpp"
diff -u -- "$work_dir/program.cpp" "$work_dir/stdout.cpp"

source="tests/cases/arithmetic/main.rusk"
"${rusk[@]}" compile "$source" -O2 -o "$work_dir/optimized"
check_output "$work_dir/optimized" tests/cases/arithmetic/default.out

for command in compile transpile; do
    bad_flag=-O1
    if [[ $command == transpile ]]; then
        bad_flag=-O2
    fi
    if "${rusk[@]}" "$command" "$source" "$bad_flag" -o "$work_dir/rejected" 2>"$work_dir/error"; then
        printf 'Expected %s %s to fail\n' "$command" "$bad_flag" >&2
        exit 1
    fi
    [[ ! -e "$work_dir/rejected" ]]
done


"${rusk[@]}" --version | grep -Eq '^rusk-epsilon [0-9]+\.[0-9]+\.[0-9]+$'

expect_cli_error() {
    local expected=$1
    shift
    if "$@" >"$work_dir/cli.out" 2>"$work_dir/cli.err"; then
        printf 'Expected command to fail: %s\n' "$*" >&2
        return 1
    fi
    [[ ! -s "$work_dir/cli.out" ]]
    grep -Fq -- "$expected" "$work_dir/cli.err"
}

tmp_source="$work_dir/source.rusk"
cp -- "$source" "$tmp_source"
ln -- "$tmp_source" "$work_dir/source-alias"
expect_cli_error 'output would overwrite source' "${rusk[@]}" compile "$tmp_source" -o "$tmp_source"
expect_cli_error 'output would overwrite source' "${rusk[@]}" transpile "$tmp_source" -o "$work_dir/source-alias"
diff -u -- "$source" "$tmp_source"

expect_cli_error 'could not start' env CLANG="$work_dir/missing-clang" "${rusk[@]}" compile "$source" -o "$work_dir/not-linked"
[[ ! -e "$work_dir/not-linked" ]]
expect_cli_error "$work_dir/no-directory/result.ll:" "${rusk[@]}" transpile "$source" -o "$work_dir/no-directory/result.ll"

legacy="$work_dir/rusk-0.1"
cat >"$legacy" <<'EOF'
#!/usr/bin/env bash
if [[ $1 == --version ]]; then
    printf 'rusk 0.1.1\n'
    exit 0
fi
printf '%s\n' "$@"
cat
exit 7
EOF
chmod +x -- "$legacy"
status=0
printf 'legacy stdin\n' | RUSK_LEGACY="$legacy" "${rusk[@]}" --compat=0.1 probe 'argument with spaces' \
    >"$work_dir/legacy-out" || status=$?
[[ $status -eq 7 ]]
printf 'probe\nargument with spaces\nlegacy stdin\n' >"$work_dir/legacy-expected"
diff -u -- "$work_dir/legacy-expected" "$work_dir/legacy-out"
expect_cli_error 'could not start Rusk 0.1.1' env RUSK_LEGACY="$work_dir/missing-rusk" \
    "${rusk[@]}" --compat=0.1 --version
printf '#!/bin/sh\nprintf "rusk 0.1.0\\n"\n' >"$legacy"-wrong
chmod +x -- "$legacy"-wrong
expect_cli_error 'expected rusk 0.1.1' env RUSK_LEGACY="$legacy"-wrong "${rusk[@]}" \
    --compat=0.1 --version

include_dir="$work_dir/includes"
mkdir "$include_dir"
include_source="$include_dir/entry.rusk"
include_lib="$include_dir/library.rusk"
printf 'include "library.rusk";\ninclude "alias.rusk";\n' > "$include_source"
ln -s library.rusk "$include_dir/alias.rusk"
printf 'wt 42;\n' > "$include_lib"
"${rusk[@]}" dependencies "$include_source" > "$work_dir/dependencies"
printf '%s\n' "$include_source" "$include_lib" > "$work_dir/dependencies.expected"
diff -u -- "$work_dir/dependencies.expected" "$work_dir/dependencies"
expect_cli_error "output would overwrite source: $include_lib" \
    "${rusk[@]}" transpile "$include_source" -o "$include_lib"
grep -Fxq 'wt 42;' "$include_lib"

printf 'include "entry.rusk";\n' > "$include_lib"
expect_cli_error "$include_lib:1:9: include cycle" \
    "${rusk[@]}" transpile "$include_source" -o "$work_dir/invalid.ll"
printf 'include "missing.rusk";\n' > "$include_lib"
expect_cli_error "$include_lib:1:9: could not include" \
    "${rusk[@]}" transpile "$include_source" -o "$work_dir/invalid.ll"
printf 'wt unknown;\n' > "$include_lib"
expect_cli_error "$include_lib:1:4: undefined variable 'unknown'" \
    "${rusk[@]}" transpile "$include_source" -o "$work_dir/invalid.ll"
test ! -e "$work_dir/invalid.ll"

printf 'wt 1 / 0;\n' > "$include_lib"
"${rusk[@]}" compile "$include_source" -o "$work_dir/include-error"
expect_cli_error "$include_lib:1:6: division by zero" "$work_dir/include-error"

printf '#interactive\nwt 42;\n' > "$include_lib"
expect_cli_error "$include_lib:1:1: '#interactive' is only allowed in the entry file" \
    "${rusk[@]}" transpile "$include_source"
