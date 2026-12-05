"""Verify migrated solutions using the pinned judge sample sources."""

import argparse
import csv
from functools import cache
from html import unescape
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parent.parent
INVENTORY = ROOT / "compatibility/0.1.1/verification.tsv"
EVIDENCE = INVENTORY.with_name("evidence.json")
REFERENCE = "053343c923d511be2cb94cc07d18a0c5c71cb151"


@cache
def load_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def html_text(text):
    text = re.sub(r"<br\s*/?>", "\n", text, flags=re.I)
    return unescape(re.sub(r"<[^>]+>", "", text))


def aoj_samples(path):
    page = load_json(path)["html"]
    inputs, outputs = [], []
    section = None
    for part in re.finditer(r"<h[1-6]\b[^>]*>(.*?)</h[1-6]>|<pre\b[^>]*>(.*?)</pre>", page, re.I | re.S):
        heading, pre = part.groups()
        if heading is not None:
            title = " ".join(html_text(heading).lower().split())
            if title == "examples":
                section = "table"
            elif re.search(r"sample output|output for the sample input|出力例|入力例.*に対する出力", title):
                section = "output"
            elif re.search(r"sample input|入力例", title):
                section = "input"
            else:
                section = None
            continue
        if section is None:
            continue

        value = html_text(pre).strip("\r\n")
        is_input = section == "input" or (section == "table" and len(inputs) == len(outputs))
        if is_input:
            inputs.append("" if value.strip().lower() == "no input" else value + "\n")
        else:
            outputs.append(value + "\n")
        if section != "table":
            section = None
    if not inputs or len(inputs) != len(outputs):
        raise ValueError(f"{path}: invalid sample pairing ({len(inputs)} inputs, {len(outputs)} outputs)")
    return list(zip(inputs, outputs))


def atcoder_samples(reference, entry):
    source = Path(entry["source"])
    task = load_json(reference / source.with_name("samples.json"))[source.stem]
    if task["url"] != entry["problem"] or len(task["samples"]) != int(entry["samples"]):
        raise ValueError(f"{source}: sample catalog disagrees with the 0.1.1 inventory")
    return [(sample["input"], sample["output"]) for sample in task["samples"]]


def build(rusk, source, program, backend, cpp_limit):
    if backend == "llvm":
        subprocess.run([rusk, "compile", source, "-o", program], check=True, timeout=120)
    else:
        cpp = program.with_suffix(".cpp")
        subprocess.run([rusk, "transpile", source, "--target", "cpp", "-o", cpp], check=True, timeout=120)
        if cpp_limit is not None and (size := cpp.stat().st_size) > cpp_limit:
            raise ValueError(f"{source}: generated C++ is {size} bytes (limit {cpp_limit})")
        cxx = os.environ.get("CXX") or "c++"
        subprocess.run([cxx, "-std=c++20", "-pedantic-errors", "-O2", cpp, "-o", program], check=True, timeout=120)


def output_lines(text):
    return [line.split() for line in text.rstrip("\n").splitlines()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("judge", choices=("aoj", "atcoder"))
    parser.add_argument("--rusk", type=Path, default=ROOT / "target/release/rusk")
    parser.add_argument("--aoj-cache", type=Path, default=Path.home() / "procon-statements/aoj/problems")
    parser.add_argument("--reference", type=Path, help="rusk_c 0.1.1 checkout with AtCoder sample catalogs")
    parser.add_argument("--backend", choices=("llvm", "cpp"), default="llvm")
    parser.add_argument("--allow-missing", action="store_true", help="verify the currently migrated solutions")
    args = parser.parse_args()

    try:
        with INVENTORY.open(newline="", encoding="utf-8") as file:
            entries = [entry for entry in csv.DictReader(file, delimiter="\t") if entry["group"] == args.judge]
        if not entries:
            raise ValueError(f"{INVENTORY}: no {args.judge} entries")

        if args.judge == "atcoder":
            if args.reference is None:
                parser.error("--reference is required for AtCoder")
            revision = subprocess.check_output(
                ["git", "-C", args.reference, "rev-parse", "HEAD"], text=True, timeout=10,
            ).strip()
            if revision != REFERENCE:
                raise ValueError(f"expected reference revision {REFERENCE}, found {revision}")

        available = [entry for entry in entries if (ROOT / entry["source"]).is_file()]
        if not available:
            raise ValueError(f"no migrated {args.judge} solutions")
        verified = load_json(EVIDENCE)["verification"]
        missing = [
            entry["source"] for entry in entries
            if entry not in available and (not args.allow_missing or entry["source"] in verified)
        ]
        if missing:
            raise ValueError(f"{len(missing)} missing solutions: {', '.join(missing)}")

        checked = 0
        with TemporaryDirectory(prefix="rusk-judge-samples-") as directory:
            program = Path(directory) / "solution"
            for entry in available:
                source = ROOT / entry["source"]
                if args.judge == "aoj":
                    directive = source.read_text(encoding="utf-8").partition("\n")[0]
                    if directive != f'// verification-helper: PROBLEM {entry["problem"]}':
                        raise ValueError(f"{source}: problem directive disagrees with inventory")
                    problem = entry["problem"].rsplit("/", 1)[-1]
                    samples = aoj_samples(args.aoj_cache / f"{problem}.json")
                else:
                    samples = atcoder_samples(args.reference, entry)
                # The 0.1.1 submission check uses the 512 KiB source limit.
                limit = 512 * 1024 if args.judge == "atcoder" else None
                build(args.rusk.resolve(), source, program, args.backend, limit)
                for number, (stdin, expected) in enumerate(samples, 1):
                    run = subprocess.run([program], input=stdin, text=True, capture_output=True, timeout=30)
                    matches = (output_lines(run.stdout) == output_lines(expected)
                               if args.judge == "aoj" else run.stdout.split() == expected.split())
                    if run.returncode or run.stderr or not matches:
                        raise ValueError(
                            f"{entry['source']} sample {number}: exit={run.returncode}, "
                            f"stdout={run.stdout!r}, stderr={run.stderr!r}, expected={expected!r}"
                        )
                checked += len(samples)
                print(f"{entry['source']}: {len(samples)} samples passed", flush=True)
        print(f"{args.judge} ({args.backend}): {len(available)}/{len(entries)} solutions, {checked} samples passed")
    except (OSError, KeyError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
