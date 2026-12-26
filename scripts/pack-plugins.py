#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Build OxiGuitar's released plugins for one system and pack each as a plugin
file: an uncompressed tar with the manifest first, the library second, then the
plugin's ui and assets folders (OxiGuitar's ADR 0014).

    python3 scripts/pack-plugins.py --out DIR [--target aarch64-linux-android]

Without --target it builds for this computer, for the tests and the desktop
window. The plugins' sources are the releases Cargo.toml names, untouched.
"""

import argparse
import json
import subprocess
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXTRA = ("ui", "assets")


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def library(package, options):
    """Build one package and return where cargo put its library."""
    # One at a time: built together, each plugin would get the code of all.
    built = cargo("build", "--locked", "--message-format=json-render-diagnostics", "-p", package, *options)
    for line in built.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message["target"]["name"] == package.replace("-", "_"):
            return Path(message["filenames"][0])
    raise SystemExit(f"cargo built no library for {package}")


def pack(source, built, out):
    # Same bytes for the same plugin, whoever packs it: the app copies the
    # plugins again only when their digest changes.
    def plain(info):
        info.uid = info.gid = info.mtime = 0
        info.uname = info.gname = ""
        return info

    with tarfile.open(out, "w", format=tarfile.USTAR_FORMAT) as tar:
        tar.add(source / "manifest.json", "manifest.json", filter=plain)
        tar.add(built, f"plugin{built.suffix}", filter=plain)
        for folder in EXTRA:
            if (source / folder).is_dir():
                tar.add(source / folder, folder, filter=plain)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--target")
    parser.add_argument("--debug", action="store_true", help="build faster and bigger, for tests")
    args = parser.parse_args()
    options = [] if args.debug else ["--release"]
    if args.target:
        options += ["--target", args.target]
    args.out.mkdir(parents=True, exist_ok=True)
    packages = json.loads(cargo("metadata", "--format-version", "1", "--locked"))["packages"]
    sources = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    for name in sorted(p.name for p in (ROOT / "plugins").iterdir() if p.is_dir()):
        out = args.out / f"{name}.oxp"
        pack(sources[f"oxiguitar-{name}-plugin"], library(f"mobile-plugin-{name}", options), out)
        print(f"{out}: {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
