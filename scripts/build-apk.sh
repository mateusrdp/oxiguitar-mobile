#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
#
# Builds the APK for one processor, without Gradle: cargo for the library and
# the plugins, javac and d8 for the one Java class, aapt2 for the manifest and
# the icon, zipalign for 16 KB pages and apksigner with a debug key made here.
#
# Usage: build-apk.sh arm64-v8a|x86_64 OUT.apk
# Environment:
#   ANDROID_HOME      the SDK, with a platform and build tools 35 or later
#   ANDROID_NDK_HOME  the NDK, r27 or later
set -euo pipefail
cd "$(dirname "$0")/.."
abi="$1" out="$(realpath -m "$2")"
case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) echo "build-apk.sh: no such processor: $abi" >&2; exit 2 ;;
esac
tools="$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -n 1)"
# The newest released one: runners also have betas and extension levels.
platform="$(find "$ANDROID_HOME/platforms" -mindepth 1 -maxdepth 1 -name 'android-*' | grep -v -e beta -e ext | sort -V | tail -n 1)"
clang="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
var="${target//-/_}"
export "CARGO_TARGET_${var^^}_LINKER=$clang/${target}26-clang"
export "CC_$var=$clang/${target}26-clang" "AR_$var=$clang/llvm-ar"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/assets" "$stage/lib/$abi" "$stage/classes" "$(dirname "$out")"
python3 scripts/pack-plugins.py --target "$target" --out "$stage/assets/plugins"
# The sound set, a file of its own beside its licence.
cp -r assets/soundfonts "$stage/assets/"
(cd "$stage/assets" && sha256sum plugins/* soundfonts/* | sha256sum) > "$stage/digest"
mv "$stage/digest" "$stage/assets/"

cargo build --release --locked --target "$target" -p oxiguitar-android
cp "target/$target/release/liboxiguitar.so" "$stage/lib/$abi/"

javac --release 11 -encoding UTF-8 -Xlint:all,-options -Werror -cp "$platform/android.jar" \
    -d "$stage/classes" android/java/io/github/mateusrdp/oxiguitar/MainActivity.java
find "$stage/classes" -name '*.class' -exec \
    "$tools/d8" --release --min-api 26 --lib "$platform/android.jar" --output "$stage" {} +

# Android's own number only has to rise with every release: 1.2.3 is 1002003.
version="$(cargo pkgid -p oxiguitar-android)"
version="${version##*[#@]}"
IFS=. read -r major minor patch <<< "${version%%-*}"
code=$((major * 1000000 + minor * 1000 + patch))
"$tools/aapt2" compile --dir android/res -o "$stage/res.zip"
"$tools/aapt2" link -o "$stage/app.apk" -I "$platform/android.jar" --manifest android/AndroidManifest.xml \
    --version-name "$version" --version-code "$((code > 0 ? code : 1))" -A "$stage/assets" "$stage/res.zip"
(cd "$stage" && zip -q app.apk classes.dex && zip -q -0 -r app.apk lib)
"$tools/zipalign" -f -P 16 4 "$stage/app.apk" "$out"
key="$PWD/target/debug.keystore"
[[ -f "$key" ]] || keytool -genkeypair -keystore "$key" -storepass android -alias debug -keyalg RSA \
    -keysize 2048 -validity 365 -dname "CN=OxiGuitar debug" 2> /dev/null
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android "$out"

# What must be true of every APK: aligned for 16 KB pages, and no permission.
"$tools/zipalign" -c -P 16 4 "$out"
if "$tools/aapt2" dump permissions "$out" | grep 'uses-permission'; then
    echo "build-apk.sh: the app asks for a permission" >&2
    exit 1
fi
echo "$out: $(stat -c %s "$out") bytes"
unzip -v "$out"
