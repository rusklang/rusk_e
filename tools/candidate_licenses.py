"""Collect the notices for the normal dependencies of both shipped executables."""
import json
from pathlib import Path
from shutil import copy2, copytree
import subprocess


def binary_dependencies(root, target, cargo_flags):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", *cargo_flags, "--format-version", "1", "--filter-platform", target,
    ], cwd=root))
    resolution = metadata["resolve"]
    nodes = {node["id"]: node for node in resolution["nodes"]}
    packages = {package["id"]: package for package in metadata["packages"]}
    pending = [resolution["root"]]
    visited = set()
    while pending:
        key = pending.pop()
        if key in visited:
            continue
        visited.add(key)
        pending.extend(edge["pkg"] for edge in nodes[key]["deps"]
                       if any(k["kind"] is None for k in edge["dep_kinds"]))
    visited.remove(resolution["root"])
    return [packages[key] for key in visited]


def notice_files(package):
    source = Path(package["manifest_path"]).parent
    prefixes = ("LICENSE", "LICENCE", "NOTICE", "COPYRIGHT", "COPYING", "UNLICENSE")
    notices = {p for p in source.iterdir() if p.is_file() and p.name.upper().startswith(prefixes)}
    if package["license_file"]:
        notices.add(source / package["license_file"])
    return notices


def collect_notices(roots, target, cargo_flags, destination):
    packages = {}
    for root in roots:
        for package in binary_dependencies(root, target, cargo_flags):
            name = f'{package["name"]}-{package["version"]}'
            if name in packages and packages[name]["id"] != package["id"]:
                raise ValueError(f"distinct packages share notice directory {name}")
            packages[name] = package

    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    rust = sysroot / "share/doc/rust"
    # Use the upstream notices archived by the pinned reference release for crates
    # that omitted their license text from their crates.io package.
    upstream = roots[1] / "licenses"
    apache = rust / "licenses/Apache-2.0.txt"
    fallbacks = {
        "parol-macros-1.0.0": upstream / "parol-macros-1.0.0-MIT",
        "parol_runtime-4.5.0": upstream / "parol_runtime-4.5.0-MIT",
        "scnr2-0.5.3": upstream / "scnr2-0.5.3-MIT",
        "scnr2_macro-0.5.3": upstream / "scnr2-0.5.3-MIT",
        "scnr2_generate-0.5.3": upstream / "scnr2-0.5.3-MIT",
        "syntree-0.18.0": apache,
        "xml_writer-0.4.0": apache,
    }
    inventory = ["License notices for rusk and rusk-0.1", ""]
    for name, package in sorted(packages.items()):
        notices = notice_files(package)
        if not notices and name == "function_name-proc-macro-0.3.0":
            notices = notice_files(packages["function_name-0.3.0"])
        if not notices and name in fallbacks:
            notices.add(fallbacks[name])
        if not notices:
            raise ValueError(f"missing license notice for {name}")
        directory = destination / name
        directory.mkdir(parents=True)
        for notice in sorted(notices):
            copy2(notice, directory / notice.name)
        inventory.extend([name, package["license"] or package["license_file"],
                          package["repository"] or package["source"], ""])
    std = destination / "rust-standard-library"
    copytree(rust / "licenses", std / "licenses")
    copy2(rust / "COPYRIGHT-library.html", std)
    (destination / "README.txt").write_text("\n".join(inventory))
