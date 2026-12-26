#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Puts what build-apk.sh needs of Android's SDK and NDK in a folder, on x86_64
# Linux: one platform, the build tools and the NDK, about 870 MB to download,
# from Google, each checked. Only for building: none of it goes in the app.
# Using them means accepting Google's licence for the SDK
# (https://developer.android.com/studio/terms).
#
# Usage: eval "$(scripts/get-android-tools.sh DIR)"
# It prints the two variables build-apk.sh reads, and downloads nothing that is
# already there.
set -euo pipefail
mkdir -p "$1"
dir="$(realpath "$1")"

# get FILE SHA1 PLACE: unpacks FILE's only folder as PLACE. The checksums are
# the ones in Google's own list, repository2-3.xml.
get() {
    [[ -d "$dir/$3" ]] && return
    local tmp
    tmp="$(mktemp -d -p "$dir")"
    echo "get-android-tools.sh: $1" >&2
    curl -fsSL --retry 3 -o "$tmp/$1" "https://dl.google.com/android/repository/$1"
    echo "$2  $tmp/$1" | sha1sum -c --quiet >&2
    unzip -q "$tmp/$1" -d "$tmp/out"
    mkdir -p "$(dirname "$dir/$3")"
    # Moved when complete, so that a folder in its place is a whole one.
    mv "$tmp/out"/* "$dir/$3"
    rm -rf "$tmp"
}

get platform-36_r02.zip 2c1a80dd4d9f7d0e6dd336ec603d9b5c55a6f576 platforms/android-36
get build-tools_r36.1_linux.zip 936a0d6bd5ae3e2118a7567dddbc95ff67ed46e9 build-tools/36.1.0
get android-ndk-r29-linux.zip 87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b ndk/29.0.14206865
echo "export ANDROID_HOME='$dir' ANDROID_NDK_HOME='$dir/ndk/29.0.14206865'"
