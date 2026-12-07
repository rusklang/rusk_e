"""Discover the individual tests exposed by the pinned reference's test runners."""
import json
from pathlib import Path
import subprocess
import sys
import unittest


def rust_names(binary, *selection):
    output = subprocess.check_output([binary, "--list", "--format", "terse", *selection], text=True)
    names = set()
    for line in output.splitlines():
        name, kind = line.rsplit(": ", 1)
        if kind != "test" or name in names:
            raise ValueError(f"unexpected libtest listing from {binary}: {line}")
        names.add(name)
    return names


def rust_harnesses(reference, *cargo_flags, env=None):
    manifest = reference / "Cargo.toml"
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", *cargo_flags, "--no-deps", "--format-version", "1"],
        cwd=reference, env=env,
    ))
    package = next(p for p in metadata["packages"] if Path(p["manifest_path"]) == manifest)
    targets = {t["src_path"] for t in package["targets"]
               if t["test"] and set(t["kind"]) & {"lib", "bin", "test"}}
    build = subprocess.check_output(
        ["cargo", "test", "--locked", *cargo_flags, "--tests", "--no-run", "--message-format=json-render-diagnostics"],
        cwd=reference, env=env,
    )
    harnesses = {}
    for line in build.splitlines():
        event = json.loads(line)
        if (event["reason"] != "compiler-artifact" or event["package_id"] != package["id"]
                or not event["profile"]["test"] or not event["executable"]):
            continue
        target = event["target"]
        harnesses[target["src_path"]] = (event["executable"], target["kind"])
    if harnesses.keys() != targets:
        raise ValueError(f"reference test targets disagree with Cargo metadata: {targets ^ harnesses.keys()}")
    return harnesses


def rust_cases(reference):
    for path, (binary, kind) in sorted(rust_harnesses(reference).items()):
        source = Path(path).relative_to(reference).as_posix()
        group = "rust-integration" if "test" in kind else "rust-unit"
        names = rust_names(binary)
        ignored = rust_names(binary, "--ignored")
        if not ignored <= names:
            raise ValueError(f"ignored tests missing from {source}")
        for name in sorted(names):
            yield source, group, name, name in ignored


def python_cases(reference):
    loader = unittest.TestLoader()
    suites = loader.discover(str(reference / "tests"), pattern="test_*.py")
    if loader.errors:
        raise ValueError("reference unittest discovery failed: " + "\n".join(loader.errors))
    stack = list(suites)
    while stack:
        test = stack.pop()
        if isinstance(test, unittest.TestSuite):
            stack.extend(test)
            continue
        cls = type(test)
        source = Path(sys.modules[cls.__module__].__file__).resolve().relative_to(reference).as_posix()
        name = test.id().removeprefix(cls.__module__ + ".")
        method = getattr(test, test._testMethodName)
        ignored = getattr(method, "__unittest_skip__", False) or getattr(cls, "__unittest_skip__", False)
        yield source, "python", name, ignored


def regression_rows(reference, solutions):
    samples = {Path(s).stem: s for s in solutions}
    if len(samples) != len(solutions):
        raise ValueError("duplicate AtCoder task ID")
    rows = []
    linked = set()
    for source, group, name, ignored in (*rust_cases(reference), *python_cases(reference)):
        sample = samples.get(name) if source == "tests/atcoder.rs" else None
        if sample:
            linked.add(sample)
        rows.append((f"{source}::{name}", group, source, "ignored" if ignored else "default", sample or "-"))
    if linked != set(solutions):
        raise ValueError(f"AtCoder tasks without a libtest case: {set(solutions) - linked}")
    if len({row[0] for row in rows}) != len(rows):
        raise ValueError("duplicate reference test ID")
    return sorted(rows)
