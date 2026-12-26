#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Prints what a release's page says: how to install, and the version's part of
# CHANGELOG.md. Fails when the changelog doesn't know the version.
#
# Usage: release-notes.sh VERSION
set -euo pipefail
cd "$(dirname "$0")/.."
grep -qF "## [$1] - " CHANGELOG.md || { echo "release-notes.sh: CHANGELOG.md has no $1" >&2; exit 1; }
cat <<'TEXT'
For phones and tablets with Android 8 or later and a 64-bit ARM processor, which is nearly all of them. [Installing](https://mateusrdp.github.io/oxiguitar-mobile/install.html) says how, by hand or with Obtainium, which also brings the next versions.

TEXT
awk -v start="## [$1] - " 'index($0, "## [") == 1 { on = index($0, start) == 1; next } on' CHANGELOG.md
