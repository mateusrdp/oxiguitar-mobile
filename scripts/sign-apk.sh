#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Signs an APK that build-apk.sh made with the release key, in place of its
# debug key. A step of its own, so that the key is never on a machine while
# cargo runs the build scripts of the crates we depend on.
#
# Usage: sign-apk.sh IN.apk OUT.apk
# Environment:
#   ANDROID_HOME               the SDK, with build tools 35 or later
#   ANDROID_KEYSTORE           the key: a PKCS #12 file, in base64
#   ANDROID_KEYSTORE_PASSWORD  its password
set -euo pipefail
in="$1" out="$2"
: "${ANDROID_KEYSTORE:?sign-apk.sh: there is no release key here}"
: "${ANDROID_KEYSTORE_PASSWORD:?sign-apk.sh: the password of the release key is missing}"
tools="$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -n 1)"

umask 077
key="$(mktemp)"
trap 'rm -f "$key"' EXIT
base64 -d <<< "$ANDROID_KEYSTORE" > "$key"
mkdir -p "$(dirname "$out")"
# apksigner reads the password from the environment, so no other program on the
# machine sees it on a command line. No .idsig: it is for `adb install` only.
"$tools/apksigner" sign --ks "$key" --ks-type PKCS12 --ks-pass env:ANDROID_KEYSTORE_PASSWORD \
    --v4-signing-enabled false --out "$out" "$in"
chmod 644 "$out"
