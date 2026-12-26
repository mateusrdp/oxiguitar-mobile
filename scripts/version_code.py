#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Android's own number for a version: 1.2.3 is 1002003.

    python3 scripts/version_code.py 1.2.3

Android installs an update only when this number is higher (or the same), so it
has to rise with every release, whatever the release is called. Three digits
for each of the last two parts keep the order of the versions; a part that
needs four is refused, as 1.1000.0 would be the same as 2.0.0.
"""

import re
import sys

# The highest number that stores take; Android itself takes a little more.
HIGHEST = 2_100_000_000


def version_code(version):
    parts = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", version)
    if not parts:
        raise ValueError(f"{version!r} is not a version like 1.2.3")
    major, minor, patch = map(int, parts.groups())
    # 0.0.0, a repository that was never released, still needs a number.
    code = max(major * 1_000_000 + minor * 1_000 + patch, 1)
    if minor > 999 or patch > 999 or code > HIGHEST:
        raise ValueError(f"{version} has a part too high for Android's version number")
    return code


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: version_code.py VERSION")
    try:
        print(version_code(sys.argv[1]))
    except ValueError as wrong:
        sys.exit(f"version_code.py: {wrong}")
