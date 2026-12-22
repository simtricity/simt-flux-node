#!/usr/bin/env python3
"""Writes LICENCES-RUST.txt: the notices of the open-source Rust code built into the two programs.
Run it again when Cargo.lock changes; `cargo test` fails until you do. Needs only Python and cargo."""
import json
import pathlib
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=root, check=True, capture_output=True, text=True).stdout


# Leaves out what is only used while building.
tree = cargo("tree", "--locked", "--workspace", "-e", "normal,no-proc-macro", "--prefix", "none", "--target", "all", "-f", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line and "(/" not in line}

parts = []
for p in sorted(json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"], key=lambda p: p["name"]):
    if (p["name"], "v" + p["version"]) not in used:
        continue
    text = (pathlib.Path(p["manifest_path"]).parent / "LICENSE-MIT").read_text().strip()
    by = ", ".join(a.split(" <")[0] for a in p["authors"])
    parts.append(f"{p['name']} {p['version']}\n{p['repository']}\n" + (f"By {by}\n" if by else "") + f"\n{text}\n")

musl = """musl, in the Linux programs only
https://musl.libc.org

Copyright (c) 2005-2020 Rich Felker, et al.

""" + parts[0][parts[0].index("Permission is hereby granted"):]

head = """Open-source Rust code built into fluxnode and vflux. Each part is used under the MIT licence.
Written by scripts/licences.py. The other third-party files, which only vflux contains, are in THIRD-PARTY.md.

The programs also contain Rust's standard library, https://www.rust-lang.org. Its notices are in licences/RUST-STANDARD-LIBRARY.html
of a download, and come with Rust as COPYRIGHT-library.html if you build your own.
"""
rule = "\n" + "=" * 80 + "\n\n"
(root / "LICENCES-RUST.txt").write_text(rule.join([head, *parts, musl]))
print(f"{len(parts)} packages, and musl")
