#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Check that an APK is what a release has to be, and fail if it isn't.

    ANDROID_HOME=... python3 scripts/check_apk.py APK --abi ABI --version VERSION
        [--certificate FILE] [--before APK]

Always: one valid signature, this app for this processor and version, no
permission, nothing of Google's, and everything aligned for 16 KB pages.

FILE holds the SHA-256 fingerprint of the certificate it must be signed with,
as keytool prints it: android/certificate.sha256 for a release. Android refuses
an update signed with another key, and nothing can repair that afterwards.
--before names the release before, which this one has to be an update of.
"""

import argparse
import os
import re
import struct
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

from version_code import version_code

APP = "io.github.mateusrdp.oxiguitar"
# The oldest Android it installs on, and the one it is made for.
SYSTEMS = ("26", "36")
PAGE = 16384

SDK = Path(os.environ["ANDROID_HOME"])


def newest(folder, name):
    """The highest version in a folder of the SDK, without betas and extensions."""
    found = [p for p in (SDK / folder).iterdir() if re.fullmatch(name, p.name)]
    return max(found, key=lambda p: [int(n) for n in re.findall(r"\d+", p.name)])


TOOLS = newest("build-tools", r"[\d.]+")


def tool(name, *arguments):
    """Run one of the build tools: whether it was happy, and what it said."""
    done = subprocess.run([str(TOOLS / name), *map(str, arguments)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return done.returncode == 0, done.stdout


def fingerprint(text):
    """A SHA-256 fingerprint without its colons, or None when it isn't one."""
    plain = text.strip().replace(":", "").lower()
    return plain if re.fullmatch(r"[0-9a-f]{64}", plain) else None


def signers(apk):
    """The fingerprints of who signed an APK; none when it isn't signed right."""
    right, said = tool("apksigner", "verify", "--print-certs", apk)
    return re.findall(r"certificate SHA-256 digest: (\w+)", said) if right else []


def check_signature(apk, certificate):
    """What is wrong with the signature, one sentence each."""
    found = signers(apk)
    if len(found) != 1:
        yield f"it has {len(found)} valid signatures, not one"
    elif certificate:
        wanted = fingerprint(certificate.read_text())
        if not wanted:
            yield f"{certificate} holds no fingerprint: the release key isn't made yet (RELEASING.md)"
        elif found != [wanted]:
            yield f"it is signed by {found[0]}, not by the key in {certificate}"


def badging(apk):
    """What Android reads in an APK's manifest, by name."""
    said = tool("aapt2", "dump", "badging", apk)[1]
    package = re.search(r"^package: .*$", said, re.M)
    found = dict(re.findall(r"(\w+)='([^']*)'", package[0])) if package else {}
    for key, line in (("oldest", r"^(?:minSdkVersion|sdkVersion):'(\d+)'"), ("target", r"^targetSdkVersion:'(\d+)'"), ("processors", r"^native-code: '(.*)'$")):
        value = re.search(line, said, re.M)
        found[key] = value[1] if value else None
    found["debuggable"] = "application-debuggable" in said
    return found


def check_manifest(apk, abi, version):
    """What is wrong with what the app says it is."""
    is_now = badging(apk)
    wanted = {"name": APP, "versionName": version, "versionCode": str(version_code(version)), "oldest": SYSTEMS[0], "target": SYSTEMS[1], "processors": abi, "debuggable": False}
    for key, value in wanted.items():
        if is_now.get(key) != value:
            yield f"its {key} is {is_now.get(key)}, not {value}"
    for permission in re.findall(r"^uses-permission.*?name='([^']*)'", tool("aapt2", "dump", "permissions", apk)[1], re.M):
        yield f"it asks for the permission {permission}"


def alignments(library):
    """How the parts of a 64-bit library that are loaded are aligned."""
    header, = struct.unpack_from("<Q", library, 32)
    size, count = struct.unpack_from("<HH", library, 54)
    parts = (struct.unpack_from("<IIQQQQQQ", library, header + i * size) for i in range(count))
    return [part[7] for part in parts if part[0] == 1]


def libraries(apk):
    """Every library in an APK, the plugins' in their .oxp files too."""
    with zipfile.ZipFile(apk) as files:
        for name in files.namelist():
            if name.endswith(".so"):
                yield name, files.read(name)
            elif name.endswith(".oxp"):
                with files.open(name) as plugin, tarfile.open(fileobj=plugin, mode="r|") as members:
                    for member in members:
                        if member.name.endswith(".so"):
                            yield f"{name}/{member.name}", members.extractfile(member).read()


def check_contents(apk):
    """What is wrong with what is inside."""
    if not tool("zipalign", "-c", "-P", "16", "4", apk)[0]:
        yield "its files aren't aligned for 16 KB pages"
    for name, library in libraries(apk):
        if any(alignment % PAGE for alignment in alignments(library)):
            yield f"{name} isn't built for 16 KB pages"
    with zipfile.ZipFile(apk) as files:
        for name in files.namelist():
            if name.endswith(".dex") and re.search(rb"Lcom/google/|Lcom/android/vending/", files.read(name)):
                yield f"{name} uses something of Google's"


def check_update(apk, before):
    """Why Android wouldn't take it as an update of the release before."""
    old, new = (int(badging(a)["versionCode"]) for a in (before, apk))
    if new <= old:
        yield f"its number, {new}, isn't higher than {old}, the release before"
    if signers(apk) != signers(before):
        yield "it isn't signed by the key of the release before"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("apk", type=Path)
    parser.add_argument("--abi", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--certificate", type=Path)
    parser.add_argument("--before", type=Path)
    asked = parser.parse_args()
    wrong = [
        *check_signature(asked.apk, asked.certificate),
        *check_manifest(asked.apk, asked.abi, asked.version),
        *check_contents(asked.apk),
        *(check_update(asked.apk, asked.before) if asked.before else ()),
    ]
    for sentence in wrong:
        print(f"check_apk.py: {asked.apk.name}: {sentence}", file=sys.stderr)
    if not wrong:
        print(f"{asked.apk.name} is right")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
