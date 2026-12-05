"""Run epsilon solutions against generated Library Checker cases and checkers."""
import argparse
import csv
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parent.parent
SOLUTIONS = ROOT / "verification/library_checker"
INVENTORY = ROOT / "compatibility/0.1.1/verification.tsv"
URI_PREFIX = "// verification-helper: PROBLEM https://judge.yosupo.jp/problem/"


def official_cases(root, problem):
    matches = sorted(root.glob(f"*/{problem}/hash.json"))
    if len(matches) != 1:
        raise RuntimeError(f"{problem}: expected one manifest under {root}, found {len(matches)}")
    manifest = matches[0]
    directory = manifest.parent
    hashes = json.loads(manifest.read_text())
    files = {
        path.name: path
        for subdirectory, suffix in (("in", "in"), ("out", "out"))
        for path in (directory / subdirectory).glob(f"*.{suffix}")
    }
    if not files or files.keys() != hashes.keys():
        missing = sorted(hashes.keys() - files.keys())
        extra = sorted(files.keys() - hashes.keys())
        raise RuntimeError(f"{problem}: incomplete generated cases, missing={missing}, extra={extra}")
    inputs = sorted(path for path in files.values() if path.suffix == ".in")
    if not inputs or {path.with_suffix(".out").name for path in inputs} != {
        path.name for path in files.values() if path.suffix == ".out"
    }:
        raise RuntimeError(f"{problem}: input and answer names do not match")
    for name, path in files.items():
        with path.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != hashes[name]:
                raise RuntimeError(f"{problem}: {name} does not match the official hash")
    checker = directory / "checker"
    if not checker.is_file():
        raise RuntimeError(f"{problem}: missing generated checker at {checker}")
    return checker, [(path, files[path.with_suffix(".out").name]) for path in inputs]


def problem_for(source):
    first_line = source.read_text().partition("\n")[0]
    problem = first_line.removeprefix(URI_PREFIX)
    if first_line == problem or not re.fullmatch(r"[a-z0-9_]+", problem):
        raise RuntimeError(f"{source}: invalid Library Checker problem directive")
    return problem


def check_reference_coverage(solutions):
    available = {source.relative_to(ROOT).as_posix(): problem_for(source) for source in solutions}
    with INVENTORY.open(newline="", encoding="utf-8") as inventory:
        required = {
            entry["source"]: entry["problem"].rsplit("/", 1)[-1]
            for entry in csv.DictReader(inventory, delimiter="\t")
            if entry["group"] == "library_checker"
        }
    if not required:
        raise RuntimeError(f"{INVENTORY}: missing Library Checker entries")
    missing = sorted(required.keys() - available.keys())
    mismatched = sorted(
        path for path in required.keys() & available.keys() if required[path] != available[path]
    )
    if missing or mismatched:
        raise RuntimeError(f"Library Checker coverage: missing={missing}, mismatched problem IDs={mismatched}")


def build(rusk, source, program, backend):
    if backend == "llvm":
        subprocess.run([rusk, "compile", source, "-o", program], check=True)
    else:
        cpp = program.with_suffix(".cpp")
        subprocess.run([rusk, "transpile", source, "--target", "cpp", "-o", cpp], check=True)
        cxx = os.environ.get("CXX") or "c++"
        subprocess.run([cxx, "-std=c++20", "-pedantic-errors", "-O2", cpp, "-o", program], check=True)


def verify(rusk, problem_root, solutions, timeout, backend):
    verified = 0
    with TemporaryDirectory(prefix="rusk-library-checker-") as temp:
        work = Path(temp)
        for source in solutions:
            problem = problem_for(source)
            checker, cases = official_cases(problem_root, problem)
            program, output = work / "solution", work / "answer.out"
            build(rusk, source, program, backend)
            for stdin, expected in cases:
                try:
                    with stdin.open("rb") as input_file, output.open("wb") as output_file:
                        subprocess.run(
                            [program], stdin=input_file, stdout=output_file,
                            check=True, timeout=timeout,
                        )
                    subprocess.run(
                        [checker, stdin, output, expected], check=True, capture_output=True,
                        timeout=timeout,
                    )
                except subprocess.CalledProcessError as error:
                    detail = (error.stderr or b"").decode(errors="replace").strip()
                    raise RuntimeError(f"{source.name}/{stdin.name}: {error}; {detail}") from error
                except subprocess.TimeoutExpired as error:
                    raise RuntimeError(f"{source.name}/{stdin.name}: timed out") from error
            verified += len(cases)
            print(f"{source.name}: {len(cases)} official cases passed", flush=True)
    print(f"Library Checker ({backend}): {len(solutions)} solutions, {verified} cases passed", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--problems", type=Path, help="checkout with generated cases")
    parser.add_argument("--list-problems", action="store_true", help="list the problem IDs to generate")
    parser.add_argument("--rusk", type=Path, default=ROOT / "target/release/rusk")
    parser.add_argument("--backend", choices=("llvm", "cpp"), default="llvm")
    parser.add_argument("--timeout", type=float, default=60)
    parser.add_argument("solutions", type=Path, nargs="*")
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    solutions = [path.resolve() for path in args.solutions] or sorted(SOLUTIONS.glob("*.test.rusk"))
    if not solutions:
        parser.error("no Library Checker solutions found")
    if not args.list_problems and args.problems is None:
        parser.error("--problems is required when running solutions")
    try:
        if not args.solutions:
            check_reference_coverage(solutions)
        if args.list_problems:
            print("\n".join(sorted({problem_for(source) for source in solutions})))
        else:
            verify(args.rusk.resolve(), args.problems.resolve(), solutions, args.timeout, args.backend)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
