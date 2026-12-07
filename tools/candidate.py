"""Build and verify a local Linux binary candidate, including the pinned 0.1 compiler."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tomllib
from tempfile import TemporaryDirectory

from candidate_licenses import collect_notices

ROOT = Path(__file__).resolve().parents[1]
LEGACY = "053343c923d511be2cb94cc07d18a0c5c71cb151"
TARGET = "x86_64-unknown-linux-gnu"


def checkout(repository, revision, destination):
    subprocess.run(["git", "clone", "--quiet", "--local", "--no-hardlinks", "--no-checkout", repository, destination], check=True)
    subprocess.run(["git", "checkout", "--quiet", "--detach", revision], cwd=destination, check=True)
    if subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=destination, text=True).strip() != revision:
        raise ValueError(f"wrong revision in {destination}")


def digest(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build_legacy_cli_tests(reference, work):
    # libtest invokes this path for every CLI command in the original integration test.
    launcher = work / "compat-cli"
    launcher.write_text('#!/bin/sh\nexec "$RUSK_CANDIDATE" --compat=0.1 "$@"\n')
    launcher.chmod(0o755)
    package = tomllib.loads((reference / "Cargo.toml").read_text())["package"]
    env = os.environ | {"CARGO_BIN_EXE_rusk": str(launcher), "CARGO_PKG_VERSION": package["version"]}
    harness = work / "legacy-cli-tests"
    subprocess.run(["rustc", "--edition", package["edition"], "--test", reference / "tests/cli.rs",
                    "-o", harness], check=True, env=env)
    return harness


def smoke(archive, work, stage, manifest, legacy_tests):
    installed = work / "installed"
    with tarfile.open(archive) as tar:
        tar.extractall(installed, filter="data")
    staged_files = {p.relative_to(stage) for p in stage.rglob("*") if p.is_file()}
    extracted_files = {p.relative_to(installed) for p in installed.rglob("*") if p.is_file()}
    if staged_files != extracted_files or any(digest(stage / p) != digest(installed / p) for p in staged_files):
        raise ValueError("extracted package differs from staging")
    for name, info in manifest["compilers"].items():
        if digest(installed / name) != info["sha256"]:
            raise ValueError(f"binary checksum mismatch: {name}")
    if json.loads((installed / "candidate.json").read_text()) != manifest:
        raise ValueError("candidate manifest mismatch")

    project = work / "example"
    project.mkdir()
    env = os.environ.copy()
    env.pop("RUSK_LEGACY", None)

    def output(*command, data=b""):
        return subprocess.check_output(command, input=data, cwd=project, env=env, timeout=120)

    rusk = installed / "rusk"
    for flags, name in [([], "rusk"), (["--compat=0.1"], "rusk-0.1")]:
        if output(rusk, *flags, "--version").decode().strip() != manifest["compilers"][name]["version"]:
            raise ValueError(f"unexpected version for {name}")

    for no_opt in (False, True):
        test_env = env | {"RUSK_CANDIDATE": str(rusk)}
        test_env.pop("RUSK_TEST_NO_OPT", None)
        if no_opt:
            test_env["RUSK_TEST_NO_OPT"] = "1"
        subprocess.run([legacy_tests], cwd=project, env=test_env, check=True, timeout=300)

    source = project / "main.rusk"
    source.write_text("in a, b: Int; wt [a, b].sum();\n")
    output(rusk, "compile", source, "-o", "native")
    output(rusk, "transpile", source, "--target", "cpp", "-o", "submission.cpp")
    output(rusk, "--compat=0.1", "compile", source, "-o", "legacy.cpp")
    output(installed / "rusk-0.1", "compile", source, "-o", "direct.cpp")
    legacy = (project / "legacy.cpp").read_bytes()
    if legacy != (project / "direct.cpp").read_bytes() or f"Revision: {LEGACY}; modified: false".encode() not in legacy:
        raise ValueError("compatibility output differs from a clean 0.1.1 build")
    for name in ("submission", "legacy"):
        output(env.get("CXX") or "c++", "-std=c++20", "-O2", name + ".cpp", "-o", name)
    for name in ("native", "submission", "legacy"):
        if output(project / name, data=b"17 25\n") != b"42\n":
            raise ValueError(f"wrong output for {name}")

    source.write_bytes(b'include "extra.rusk";\ninclude "extra.rusk";\nwt compiler_version(), compiler_source_url();\n'
                       b'wt compiler_revision()?!, compiler_modified()?!, extra;\n')
    extra = project / "extra.rusk"
    extra.write_bytes("let extra = 42;\r\n// 日本語 */ ".encode() + bytes([92, 32, 9]))
    native_info = manifest["compilers"]["rusk"]
    revision = native_info["revision"]
    version = native_info["version"].split()[-1]
    expected = f'{version} {native_info["source_url"]}\n{revision} No 42\n'.encode()
    output(rusk, "compile", source, "-o", "native")
    if output(project / "native") != expected:
        raise ValueError("native build information differs from the candidate manifest")
    sizes = []
    for flags in ([], ["--compact"]):
        cpp = output(rusk, "transpile", *flags, source, "--target", "cpp")
        header, body = cpp.split(b"\n// Generated C++\n", 1)
        prefix = b"// Rusk source JSON: "
        inputs = [json.loads(line[len(prefix):]) for line in header.splitlines() if line.startswith(prefix)]
        if inputs != [{"name": str(p), "text": p.read_bytes().decode()} for p in (source, extra)]:
            raise ValueError("submission does not preserve both exact source files once")
        if (f"// Revision: {revision}; modified: false".encode() not in header.splitlines()
                or (b"\n//| " in header) != (not flags) or prefix in body):
            raise ValueError("submission provenance does not match build or compact mode")
        (project / "metadata.cpp").write_bytes(cpp)
        output(env.get("CXX") or "c++", "-std=c++20", "-O2", "metadata.cpp", "-o", "metadata")
        if output(project / "metadata") != expected:
            raise ValueError("C++ build information differs from the candidate manifest")
        sizes.append(len(cpp))
    if sizes[1] >= sizes[0]:
        raise ValueError("compact output was not shorter")



def build_candidate(reference, output, offline):
    rust = subprocess.check_output(["rustc", "-vV"], text=True)
    if f"host: {TARGET}" not in rust.splitlines():
        raise ValueError(f"candidate requires a native {TARGET} toolchain")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    output.mkdir(parents=True, exist_ok=True)
    cargo_flags = ["--locked"] + (["--offline"] if offline else [])
    with TemporaryDirectory(prefix="rusk-build-") as temp, TemporaryDirectory(dir=output) as out:
        work, artifacts = Path(temp), Path(out)
        stage = work / "package"
        stage.mkdir()
        manifest = {"target": TARGET, "rustc": rust.strip(), "compilers": {}}
        roots = []
        for repo, revision, name in [(ROOT, head, "rusk"), (reference, LEGACY, "rusk-0.1")]:
            src = work / (name + "-source")
            checkout(repo, revision, src)
            roots.append(src)
            build = work / (name + "-target")
            subprocess.run(["cargo", "build", *cargo_flags, "--release", "--bin", "rusk",
                            "--target", TARGET, "--target-dir", build], cwd=src, check=True)
            binary = stage / name
            shutil.copy2(build / TARGET / "release/rusk", binary)
            version = subprocess.check_output([binary, "--version"], text=True).strip()
            package = tomllib.loads((src / "Cargo.toml").read_text())["package"]
            if version != f'{package["name"]} {package["version"]}':
                raise ValueError(f"unexpected version for {name}: {version}")
            manifest["compilers"][name] = {"revision": revision, "version": version, "source_url": package["repository"], "sha256": digest(binary)}
        for name in ("LICENSE", "LICENSE-MIT-0"):
            if (roots[0] / name).read_bytes() != (roots[1] / name).read_bytes():
                raise ValueError(f"{name} differs between compilers; include both notices")
            shutil.copy2(roots[0] / name, stage / name)
        collect_notices(roots, TARGET, cargo_flags, stage / "THIRD-PARTY-LICENSES")
        (stage / "candidate.json").write_text(json.dumps(manifest, indent=2) + "\n")
        archive = artifacts / "candidate.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            for path in sorted(stage.iterdir()):
                tar.add(path, arcname=path.name)
        legacy_tests = build_legacy_cli_tests(roots[1], work)
        for src in roots:
            shutil.rmtree(src)
        smoke(archive, work, stage, manifest, legacy_tests)
        checksum = digest(archive)
        name = f"rusk-epsilon-{head[:12]}-{TARGET}-{checksum[:12]}.tar.gz"
        sha = artifacts / "archive.sha256"
        sha.write_text(f"{checksum}  {name}\n")
        sha.replace(output / (name + ".sha256"))
        archive.replace(output / name)
        print(output / name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="local Git repository containing the 0.1.1 commit")
    parser.add_argument("--output", type=Path, default=ROOT / "target/candidates")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    build_candidate(args.reference.resolve(), args.output.resolve(), args.offline)


if __name__ == "__main__":
    main()
