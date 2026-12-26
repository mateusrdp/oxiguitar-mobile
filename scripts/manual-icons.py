#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Draw the icons that the manual shows as the app draws them.

    python3 scripts/manual-icons.py [--check]

The app's buttons have no words, so the manual names them by their icons. They
are read from app/ui/icons.slint: run this again after changing one there.
--check writes nothing, and fails when a picture isn't what it would write or
when the manual shows an icon that the app doesn't have.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGES = ROOT / "docs/manual/src"
# The app's lines. The grey can be read on the manual's light and dark pages.
SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="28" height="28" fill="{fill}" stroke="#7d8590" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>\n'
# Drawn full in the app.
FILLED = {"play"}


def main():
    icons = dict(re.findall(r'<string> ([\w-]+): "([^"]+)";', (ROOT / "app/ui/icons.slint").read_text()))
    shown = {name for page in PAGES.glob("*.md") for name in re.findall(r"images/icons/([\w-]+)\.svg", page.read_text())}
    wrong = [f"the manual shows {name}, which the app doesn't have" for name in sorted(shown - icons.keys())]
    wanted = {f"{name}.svg": SVG.format(path=icons[name], fill="#7d8590" if name in FILLED else "none") for name in shown & icons.keys()}
    folder = PAGES / "images/icons"
    there = {path.name: path.read_text() for path in folder.glob("*.svg")}
    if "--check" in sys.argv[1:]:
        wrong += [f"{name} isn't the app's icon: run scripts/manual-icons.py" for name in sorted(wanted.keys() | there.keys()) if wanted.get(name) != there.get(name)]
    elif not wrong:
        folder.mkdir(parents=True, exist_ok=True)
        for name in there.keys() - wanted.keys():
            (folder / name).unlink()
        for name, picture in wanted.items():
            (folder / name).write_text(picture)
    for sentence in wrong:
        print(f"manual-icons.py: {sentence}", file=sys.stderr)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
