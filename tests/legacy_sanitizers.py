"""Run the pinned 0.1.1 sanitizer corpus through an installed release candidate."""
import argparse
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
import csv
import json
import os
from pathlib import Path
import runpy
import subprocess
import tempfile

from legacy_package import LEGACY, ROOT, checked_digest, checkout, unpack_candidate


def corpus(source):
    script = source / "tools/check_sanitizers.py"
    cases = list(runpy.run_path(str(script))["CASES"])
    # This is the one fixture outside the pinned sanitizer script. The original
    # expectation comes from tests/conditional_expressions.rs.
    cases.append(((source / "tests/fixtures/language/features.rusk").read_text(),
                  b"", b"2 0\n1 Yes\n9 2\nYes 9 2\nYes\nsmall\n0\n"))
    grouped = defaultdict(list)
    for number, (program, data, out, *err) in enumerate(cases, 1):
        grouped[program].append((number, data, out, err[0] if err else None))
    with (ROOT / "compatibility/0.1.1/verification.tsv").open() as table:
        fixtures = {row["source"] for row in csv.DictReader(table, delimiter="\t")
                    if row["group"] == "fixture"}
    labels = defaultdict(list)
    for name in sorted(fixtures):
        program = (source / name).read_text()
        if program not in grouped:
            raise ValueError(f"missing sanitizer input for {name}")
        labels[program].append(name)
    return [(program, inputs, labels[program]) for program, inputs in grouped.items()]


def check_group(group, installed, work, env):
    program, inputs, fixtures = group
    with tempfile.TemporaryDirectory(dir=work) as directory:
        source = Path(directory) / "main.rusk"
        cpp, binary = source.with_suffix(".cpp"), source.with_suffix("")
        source.write_text(program)
        subprocess.run([installed / "rusk", "--compat=0.1", "compile", source, "-o", cpp],
                       check=True, env=env, timeout=180)
        subprocess.run(["g++", "-std=c++20", "-O1", "-g", "-fsanitize=address,undefined",
                        "-fno-omit-frame-pointer", cpp, "-o", binary], check=True, timeout=600)
        for number, data, expected, error in inputs:
            result = subprocess.run([binary], input=data, capture_output=True, env=env, timeout=60)
            diagnostic = result.stderr
            valid_error = (not diagnostic if error is None else
                           len(diagnostic.splitlines()) == 1 and
                           diagnostic.startswith(os.fsencode(source) + b":") and
                           diagnostic.rstrip().endswith(error))
            if result.returncode != int(error is not None) or result.stdout != expected or not valid_error:
                raise ValueError(f"case {number} {fixtures}: status={result.returncode}, "
                                 f"stdout={result.stdout!r}, stderr={diagnostic!r}")
    return {"cases": [row[0] for row in inputs], "fixtures": fixtures}


def verify(reference, archive, jobs):
    checksum = checked_digest(archive)
    output = ROOT / "target/legacy-regressions" / checksum
    output.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.pop("RUSK_LEGACY", None)
    env["ASAN_OPTIONS"] = env.get("ASAN_OPTIONS", "") + ":detect_leaks=1:halt_on_error=1"
    env["UBSAN_OPTIONS"] = env.get("UBSAN_OPTIONS", "") + ":halt_on_error=1"
    with tempfile.TemporaryDirectory(prefix="sanitizers-", dir=output) as directory:
        work = Path(directory)
        source, installed = work / "source", work / "installed"
        checkout(reference, LEGACY, source)
        manifest = unpack_candidate(archive, installed)
        groups = corpus(source)
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            results = list(pool.map(lambda group: check_group(group, installed, work, env), groups))
        report = {"candidate_sha256": checksum, "compilers": manifest["compilers"],
                  "groups": results}
        pending = work / "sanitizers.json"
        pending.write_text(json.dumps(report, indent=2) + "\n")
        pending.replace(output / pending.name)
        print(f"packaged 0.1 ASan/LSan/UBSan: {sum(len(r['cases']) for r in results)} cases, "
              f"{sum(len(r['fixtures']) for r in results)} pinned fixtures", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    verify(args.reference.resolve(), args.archive.resolve(), args.jobs)
