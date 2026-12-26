#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Tries the scripts a release is made with, on APKs of a few lines.

    ANDROID_HOME=... python3 tests/test_release.py

Every key here is made for the test and thrown away with it.
"""

import base64
import hashlib
import io
import os
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
from version_code import version_code  # noqa: E402

SDK = Path(os.environ["ANDROID_HOME"])


def newest(folder, name):
    """The highest version in a folder of the SDK, without betas and extensions."""
    found = [p for p in (SDK / folder).iterdir() if re.fullmatch(name, p.name)]
    return max(found, key=lambda p: [int(n) for n in re.findall(r"\d+", p.name)])


TOOLS, PLATFORM = newest("build-tools", r"[\d.]+"), newest("platforms", r"android-[\d.]+")
APP = "io.github.mateusrdp.oxiguitar"


def run(*command, env=None):
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True, env={**os.environ, **(env or {})})
    return done.returncode, done.stdout + done.stderr


class Key:
    """A key as RELEASING.md makes the real one."""

    def __init__(self, folder, name):
        self.file, self.password = folder / f"{name}.p12", "only for this test"
        env = {"KEY_PASSWORD": self.password}
        code, said = run("keytool", "-genkeypair", "-keystore", self.file, "-storetype", "PKCS12", "-alias", "oxiguitar", "-keyalg", "RSA", "-keysize", "2048", "-validity", "365", "-dname", f"CN={name}", "-storepass:env", "KEY_PASSWORD", env=env)
        assert code == 0, said
        exported = subprocess.run(["keytool", "-exportcert", "-keystore", str(self.file), "-alias", "oxiguitar", "-storepass:env", "KEY_PASSWORD"], capture_output=True, check=True, env={**os.environ, **env})
        self.fingerprint = hashlib.sha256(exported.stdout).hexdigest()
        self.env = {"ANDROID_KEYSTORE": base64.b64encode(self.file.read_bytes()).decode(), "ANDROID_KEYSTORE_PASSWORD": self.password}


class Release(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.kept = tempfile.TemporaryDirectory()
        cls.folder = Path(cls.kept.name)
        cls.key, cls.other = Key(cls.folder, "ours"), Key(cls.folder, "another")

    @classmethod
    def tearDownClass(cls):
        cls.kept.cleanup()

    def apk(self, name, version="1.2.3", app=APP, asks="", application='android:hasCode="false"', abi="arm64-v8a", page=16384, aligned=True, dex=b""):
        """An APK with a manifest and one library, both of a few lines, without
        a signature."""
        manifest, out = self.folder / "AndroidManifest.xml", self.folder / f"{name}.apk"
        manifest.write_text(f'<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{app}"><uses-sdk android:minSdkVersion="26" android:targetSdkVersion="36" />{asks}<application {application} /></manifest>')
        code, said = run(TOOLS / "aapt2", "link", "-o", out, "-I", PLATFORM / "android.jar", "--manifest", manifest, "--version-name", version, "--version-code", version_code(version))
        self.assertEqual(code, 0, said)
        # The start of a 64-bit library with one part to load, twice: as it is,
        # and in a plugin's file.
        library = struct.pack("<16sHHIQQQIHHHHHH", b"\x7fELF\x02\x01\x01", 3, 183, 1, 0, 64, 0, 0, 64, 56, 1, 0, 0, 0) + struct.pack("<IIQQQQQQ", 1, 5, 0, 0, 0, 120, 120, page)
        plugin = io.BytesIO()
        with tarfile.open(fileobj=plugin, mode="w") as members:
            member = tarfile.TarInfo("plugin.so")
            member.size = len(library)
            members.addfile(member, io.BytesIO(library))
        with zipfile.ZipFile(out, "a") as files:
            files.writestr("assets/plugins/a.oxp", plugin.getvalue())
            files.writestr(f"lib/{abi}/liboxiguitar.so", library)
            if dex:
                files.writestr("classes.dex", dex)
        if aligned:
            loose = out.rename(out.with_suffix(".loose"))
            code, said = run(TOOLS / "zipalign", "-f", "-P", "16", "4", loose, out)
            self.assertEqual(code, 0, said)
        return out

    def signed(self, apk, key):
        out = apk.with_name(f"{apk.stem}-signed.apk")
        code, said = run(ROOT / "scripts/sign-apk.sh", apk, out, env=key.env)
        self.assertEqual(code, 0, said)
        return out

    def certificates(self, apk):
        code, said = run(TOOLS / "apksigner", "verify", "--print-certs", apk)
        self.assertEqual(code, 0, said)
        return re.findall(r"certificate SHA-256 digest: (\w+)", said)

    def test_the_number_rises_with_every_version(self):
        versions = ["0.0.0", "0.0.2", "0.1.0", "0.1.999", "0.2.0", "0.999.999", "1.0.0", "1.0.1", "1.0.10", "1.1.0", "1.10.0", "2.0.0", "10.0.0", "2099.999.999"]
        codes = [version_code(v) for v in versions]
        self.assertEqual(codes, sorted(set(codes)))
        self.assertEqual(version_code("1.2.3"), 1002003)

    def test_a_version_whose_number_would_not_rise_is_refused(self):
        for version in ("1.1000.0", "1.0.1000", "2100.0.1", "1.2", "1.2.3-rc.1", "v1.2.3", ""):
            with self.assertRaises(ValueError, msg=version):
                version_code(version)

    def test_the_release_key_takes_the_place_of_the_debug_key(self):
        debug = self.signed(self.apk("app"), self.other)
        self.assertEqual(self.certificates(debug), [self.other.fingerprint])
        self.assertEqual(self.certificates(self.signed(debug, self.key)), [self.key.fingerprint])

    def check(self, apk, *options, version="1.2.3"):
        return run(sys.executable, ROOT / "scripts/check-apk.py", apk, "--abi", "arm64-v8a", "--version", version, *options)

    def refused(self, why, apk, *options, **asked):
        code, said = self.check(apk, *options, **asked)
        self.assertIn(why, said)
        self.assertNotEqual(code, 0)

    def test_an_apk_that_is_not_what_it_has_to_be_does_not_go_out(self):
        code, said = self.check(self.signed(self.apk("right"), self.key))
        self.assertEqual(code, 0, said)
        for why, asked in (
            ("asks for the permission android.permission.INTERNET", {"asks": '<uses-permission android:name="android.permission.INTERNET" />'}),
            ("its versionName is 1.2.4, not 1.2.3", {"version": "1.2.4"}),
            ("its name is org.example.app", {"app": "org.example.app"}),
            ("its debuggable is True", {"application": 'android:hasCode="false" android:debuggable="true"'}),
            ("its processors is x86_64", {"abi": "x86_64"}),
            ("plugins/a.oxp/plugin.so isn't built for 16 KB pages", {"page": 4096}),
            ("something of Google's", {"dex": b"Lcom/google/android/gms/Any;"}),
        ):
            with self.subTest(why):
                self.refused(why, self.signed(self.apk("wrong", **asked), self.key))
        self.refused("aren't aligned", self.apk("loose", aligned=False))

    def test_a_release_is_an_update_of_the_one_before(self):
        before = self.signed(self.apk("before", version="1.2.2"), self.key)
        code, said = self.check(self.signed(self.apk("after"), self.key), "--before", before)
        self.assertEqual(code, 0, said)
        self.refused("isn't higher than 1002002", self.signed(self.apk("same", version="1.2.2"), self.key), "--before", before, version="1.2.2")
        self.refused("isn't signed by the key of the release before", self.signed(self.apk("stolen"), self.other), "--before", before)

    def test_only_an_apk_signed_with_the_release_key_goes_out(self):
        apk, certificate = self.apk("app"), self.folder / "certificate.sha256"
        # As keytool prints it.
        certificate.write_text(":".join(re.findall("..", self.key.fingerprint.upper())) + "\n")
        code, said = self.check(self.signed(apk, self.key), "--certificate", certificate)
        self.assertEqual(code, 0, said)
        code, said = self.check(self.signed(apk, self.other), "--certificate", certificate)
        self.assertIn("not by the key in", said)
        self.assertNotEqual(code, 0)
        code, said = self.check(apk)
        self.assertIn("0 valid signatures", said)
        self.assertNotEqual(code, 0)
        certificate.write_text("not made yet\n")
        code, said = self.check(self.signed(apk, self.key), "--certificate", certificate)
        self.assertIn("isn't made yet", said)
        self.assertNotEqual(code, 0)

    def test_nothing_is_signed_without_the_key(self):
        apk, out = self.apk("app"), self.folder / "never.apk"
        for missing in self.key.env:
            code, said = run(ROOT / "scripts/sign-apk.sh", apk, out, env={**self.key.env, missing: ""})
            self.assertNotEqual(code, 0)
            self.assertNotIn(self.key.password, said)
        code, _ = run(ROOT / "scripts/sign-apk.sh", apk, out, env={**self.key.env, "ANDROID_KEYSTORE_PASSWORD": "wrong"})
        self.assertNotEqual(code, 0)
        self.assertFalse(out.exists())

    def test_a_release_says_what_is_new_in_it(self):
        newest = re.search(r"^## \[(\d[^\]]*)\] - ", (ROOT / "CHANGELOG.md").read_text(), re.M)
        if newest:
            code, said = run(ROOT / "scripts/release-notes.sh", newest[1])
            self.assertEqual(code, 0, said)
            self.assertNotIn("## [", said)
        code, said = run(ROOT / "scripts/release-notes.sh", "999.0.0")
        self.assertIn("has no 999.0.0", said)
        self.assertNotEqual(code, 0)


if __name__ == "__main__":
    unittest.main(verbosity=2)
