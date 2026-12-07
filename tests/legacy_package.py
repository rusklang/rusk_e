"""Run pinned 0.1.1 regression harnesses against the packaged compatibility command."""
import argparse
from collections import defaultdict
import csv
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tarfile
import tempfile

from regression_inventory import python_cases, rust_harnesses, rust_names

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from candidate import LEGACY, checkout, digest


def check_rust_log(log, expected):
    passed = re.findall(r"^test (\S+) \.\.\. ok$", log, re.M)
    summary = re.search(r"^test result: ok\. (\d+) passed; 0 failed; 0 ignored;", log, re.M)
    return (set(passed) == expected and len(passed) == len(expected) and
            summary is not None and int(summary[1]) == len(expected))


def failure_details(log):
    details = {}
    sections = re.split(r"^---- (\S+) stdout ----$", log, flags=re.M)
    for name, output in zip(sections[1::2], sections[2::2]):
        panic = re.search(rf"^thread '{re.escape(name)}'(?: \(\d+\))? panicked at ([^\n]+):\n(.*?)(?=^note: run with |^failures:|\Z)",
                          output, re.M | re.S)
        if panic:
            # The upstream fixture runner allocates a fresh directory for each execution.
            message = re.sub(r"/tmp/rusk-test-\d+-\d+-\d+/", "<fixture>/", panic[2].strip())
            details[name] = {"location": panic[1], "message": message}
    return details


def record_cases(report, suite, mode, names, output):
    label = f"{Path(suite).stem}-{mode}"
    log = (output / (label + ".log")).read_text()
    actual = dict(re.findall(r"^test (\S+) \.\.\. (ok|FAILED)$", log, re.M))
    baseline = output / (label + "-baseline.log")
    original_log = baseline.read_text() if baseline.exists() else ""
    original = dict(re.findall(r"^test (\S+) \.\.\. (ok|FAILED)$", original_log, re.M))
    errors, reference_errors = failure_details(log), failure_details(original_log)
    for name in names:
        status = actual.get(name, "missing")
        entry = {"status": status}
        if status == "FAILED" and name in original:
            entry["direct_0.1.1"] = original[name]
            if name in errors:
                entry["failure"] = errors[name]
                entry["same_failure"] = errors[name] == reference_errors.get(name)
        report.setdefault(f"{suite}::{name}", {})[mode] = entry


def summarize(report):
    results, repeated, unexpected = {}, {}, {}
    for case, modes in sorted(report["cases"].items()):
        for mode, entry in modes.items():
            counts = results.setdefault(mode, {"total": 0, "passed": 0, "failed_with_same_pinned_diagnostic": 0})
            counts["total"] += 1
            if entry["status"] == "ok":
                counts["passed"] += 1
            elif entry.get("same_failure"):
                counts["failed_with_same_pinned_diagnostic"] += 1
                repeated.setdefault(case, {})[mode] = entry["failure"]
            else:
                unexpected.setdefault(case, {})[mode] = entry
    return {"candidate_sha256": report["candidate_sha256"], "compilers": report["compilers"],
            "results": results, "baseline_failures": repeated, "unexpected_failures": unexpected}


def check_pinned_baseline(summary, failed_suites):
    baseline = json.loads((ROOT / "compatibility/0.1.1/package-regressions.json").read_text())
    if baseline["compilers"]["rusk-0.1"]["revision"] != summary["compilers"]["rusk-0.1"]["revision"]:
        raise ValueError("regression baseline uses a different 0.1 compiler revision")
    failures = baseline["baseline_failures"]
    expected_suites = {f"{case.split('::', 1)[0]} ({mode})" for case, modes in failures.items() for mode in modes}
    if (summary["unexpected_failures"] or summary["baseline_failures"] != failures
            or summary["results"] != baseline["results"] or set(failed_suites) != expected_suites):
        raise ValueError("packaged compatibility results differ from the pinned regression baseline")


def run_rust(binary, suite, names, mode, threads, output, source, env, resume):
    label = f"{Path(suite).stem}-{mode}"
    log = output / (label + ".log")
    if resume and log.is_file() and check_rust_log(log.read_text(), names):
        print(f"{label}: {len(names)} previously passed", flush=True)
        return True
    print(f"{label}: running {len(names)} cases", flush=True)
    with log.open("w") as stream:
        result = subprocess.run([binary, "--include-ignored", "--format", "pretty",
                                 f"--test-threads={threads}"], cwd=source, env=env,
                                stdout=stream, stderr=subprocess.STDOUT)
    if not result.returncode and check_rust_log(log.read_text(), names):
        return True
    failures = set(re.findall(r"^test (\S+) \.\.\. FAILED$", log.read_text(), re.M))
    if failures:
        baseline = output / (label + "-baseline.log")
        with baseline.open("w") as stream:
            subprocess.run([binary, "--include-ignored", "--exact", *sorted(failures),
                            f"--test-threads={threads}"], cwd=source,
                           env=env | {"RUSK_COMPARE_BASELINE": "1"},
                           stdout=stream, stderr=subprocess.STDOUT)
        print(f"{label}: compare {log} and {baseline}", flush=True)
    return False


def checked_digest(archive):
    checksum = digest(archive)
    expected_sum = archive.with_name(archive.name + ".sha256").read_text().split()
    if expected_sum != [checksum, archive.name]:
        raise ValueError("candidate checksum does not match its sidecar")
    return checksum


def unpack_candidate(archive, installed):
    with tarfile.open(archive) as tar:
        for name in ("rusk", "rusk-0.1", "candidate.json"):
            member = tar.getmember(name)
            if not member.isfile():
                raise ValueError(f"expected a regular file: {name}")
            tar.extract(member, installed, filter="data")
    manifest = json.loads((installed / "candidate.json").read_text())
    if manifest["compilers"]["rusk-0.1"]["revision"] != LEGACY:
        raise ValueError("candidate contains a different compatibility compiler")
    for name in ("rusk", "rusk-0.1"):
        if digest(installed / name) != manifest["compilers"][name]["sha256"]:
            raise ValueError(f"installed checksum mismatch: {name}")
    return manifest


def verify(reference, archive, reports, threads, resume, match_baseline):
    checksum = checked_digest(archive)
    output = reports / checksum
    output.mkdir(parents=True, exist_ok=True)
    expected = defaultdict(set)
    with (ROOT / "compatibility/0.1.1/regression-cases.tsv").open() as stream:
        for row in csv.DictReader(stream, delimiter="\t"):
            expected[row["suite"]].add(row["case"].split("::", 1)[1])
    with tempfile.TemporaryDirectory(prefix="run-", dir=output) as directory:
        work = Path(directory)
        source, installed = work / "source", work / "installed"
        checkout(reference, LEGACY, source)
        manifest = unpack_candidate(archive, installed)
        env = os.environ.copy()
        for key in ("RUSK_LEGACY", "RUSK_TEST_NO_OPT", "RUSK_COMPARE_BASELINE"):
            env.pop(key, None)
        # Cargo embeds this private target's debug/rusk path in each integration harness.
        # Replace only that command after Cargo has finished building all test targets.
        target = work / "target"
        env.update(CARGO_TARGET_DIR=str(target), CARGO_PROFILE_TEST_DEBUG="0",
                   RUSK_CANDIDATE=str(installed / "rusk"), PYTHONDONTWRITEBYTECODE="1")
        harnesses = rust_harnesses(source, "--offline", env=env)
        launcher = target / "debug/rusk"
        if not launcher.is_file():
            raise ValueError(f"missing Cargo test command: {launcher}")
        original = launcher.with_name("pinned-rusk")
        launcher.rename(original)
        env["RUSK_ORIGINAL_TEST_BINARY"] = str(original)
        launcher.write_text('#!/bin/sh\nif [ -n "$RUSK_COMPARE_BASELINE" ]; then\n'
                            '    exec "$RUSK_ORIGINAL_TEST_BINARY" "$@"\nfi\n'
                            'exec "$RUSK_CANDIDATE" --compat=0.1 "$@"\n')
        launcher.chmod(0o755)
        version = subprocess.check_output([launcher, "--version"], env=env, text=True).strip()
        if version != manifest["compilers"]["rusk-0.1"]["version"]:
            raise ValueError("integration tests are not using the packaged compatibility command")
        reference_targets = set(runpy.run_path(str(source / "tools/test.py"))["REFERENCE_TESTS"])
        covered = set()
        failed = []
        cases = {}
        for path, (binary, _) in sorted(harnesses.items()):
            suite = Path(path).relative_to(source).as_posix()
            names = rust_names(binary)
            if names != expected[suite]:
                raise ValueError(f"{suite} differs from the regression inventory")
            modes = [("default", env)]
            if Path(suite).stem in reference_targets:
                modes.append(("no-opt", env | {"RUSK_TEST_NO_OPT": "1"}))
            for mode, test_env in modes:
                if not run_rust(binary, suite, names, mode, threads, output, source, test_env, resume):
                    failed.append(f"{suite} ({mode})")
                record_cases(cases, suite, mode, names, output)
            covered.add(suite)
        py_names = {(suite, name) for suite, _, name, ignored in python_cases(source) if not ignored}
        if py_names != {(s, n) for s in expected if s.endswith(".py") for n in expected[s]}:
            raise ValueError("Python test discovery differs from the regression inventory")
        py_log = output / "python.log"
        with py_log.open("w") as stream:
            result = subprocess.run([sys.executable, "-B", "-m", "unittest", "discover", "-v",
                                     "-s", "tests", "-p", "test_*.py"], cwd=source, env=env,
                                    stdout=stream, stderr=subprocess.STDOUT)
        log = py_log.read_text()
        if result.returncode or f"Ran {len(py_names)} tests in " not in log or not log.rstrip().endswith("OK"):
            raise ValueError(f"Python tests failed or were skipped: {py_log}")
        for suite, name in py_names:
            cases[f"{suite}::{name}"] = {"default": {"status": "ok"}}
        covered.update(s for s, _ in py_names)
        if covered != expected.keys():
            raise ValueError(f"missing regression suites: {expected.keys() - covered}")
        report = {"candidate_sha256": checksum, "compilers": manifest["compilers"], "cases": cases}
        result_file = output / "results.json"
        pending = work / "results.json"
        pending.write_text(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n")
        pending.replace(result_file)
        summary_file = output / "summary.json"
        pending = work / "summary.json"
        summary = summarize(report)
        pending.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n")
        pending.replace(summary_file)
        if match_baseline:
            check_pinned_baseline(summary, failed)
            print(f"pinned regression counts and diagnostics matched for {checksum}; logs in {output}")
            return
        if failed:
            raise ValueError(f"regression failures: {', '.join(failed)}; logs in {output}")
        print(f"{sum(map(len, expected.values()))} pinned tests passed for {checksum}; logs in {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--reports", type=Path, default=ROOT / "target/legacy-regressions")
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument("--resume", action="store_true", help="reuse complete suite logs for this archive")
    parser.add_argument("--match-pinned-baseline", action="store_true",
                        help="require the same per-mode counts, failed cases and diagnostics as the pinned baseline")
    args = parser.parse_args()
    if args.threads < 1:
        parser.error("--threads must be positive")
    verify(args.reference.resolve(), args.archive.resolve(), args.reports.resolve(), args.threads, args.resume, args.match_pinned_baseline)
