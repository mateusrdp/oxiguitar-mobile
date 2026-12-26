#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Downloads the APK of the last published release and prints its path, or
# prints nothing when there is no release yet. For CI, which tries the update.
#
# Usage: last-release.sh DIR
# Environment: GH_TOKEN and GH_REPO, as gh reads them.
set -euo pipefail
tag="$(gh release list --exclude-drafts --exclude-pre-releases --limit 1 --json tagName --jq '.[].tagName')"
[[ -n "$tag" ]] || exit 0
file="oxiguitar-${tag#v}-arm64-v8a.apk"
gh release download "$tag" --pattern "$file" --dir "$1" --clobber
echo "$1/$file"
