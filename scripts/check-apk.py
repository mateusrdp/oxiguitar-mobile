#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Check that an APK is what a release has to be, and fail if it isn't.

    ANDROID_HOME=... python3 scripts/check-apk.py APK [--certificate FILE]

FILE holds the SHA-256 fingerprint of the certificate it must be signed with,
as keytool prints it: android/certificate.sha256 for a release. Android refuses
an update signed with another key, and nothing can repair that afterwards.
"""

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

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


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("apk", type=Path)
    parser.add_argument("--certificate", type=Path)
    asked = parser.parse_args()
    wrong = list(check_signature(asked.apk, asked.certificate))
    for sentence in wrong:
        print(f"check-apk.py: {asked.apk.name}: {sentence}", file=sys.stderr)
    if not wrong:
        print(f"{asked.apk.name} is right")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
