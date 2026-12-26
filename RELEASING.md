# Releasing

A release is two clicks, as for every OxiGuitar repository. It needs the
release key, which is made once.

1. In [oxiguitar-packages](https://github.com/mateusrdp/oxiguitar-packages/actions/workflows/release.yml),
   **Actions > Release > Run workflow**, from `develop`: repository
   `oxiguitar-mobile`, and the version. The first release needs it in full;
   after that `patch`, `minor` and `major` work too. The button changes the
   version, waits for CI, merges `develop` into `main` and makes the tag. The
   tag starts this repository's Release workflow, which builds, signs and
   checks the APK and makes a draft release.
2. When that is green, publish the draft on the
   [releases page](https://github.com/mateusrdp/oxiguitar-mobile/releases),
   with "pre-release" unticked. Obtainium finds it from then on.

Android's own number for a version comes from the version itself
(`scripts/version_code.py`): 1.2.3 is 1002003. So a version may never be lower
than one that was published, and no part of it may go past 999.

## The release key

Android installs an update only when it is signed with the key of the version
before. **Whoever loses the key can never update the app again**: everyone has
to remove it, and their songs with it, and install another. Whoever has the key
can make updates that every device takes for ours. So the maintainer makes it on
his own computer and keeps it, and nobody else ever sees it.

GitHub keeps a copy to sign with, in the environment `release`. It gives that
copy only to runs of a `v*` tag, which only the maintainer and the Release
button can make, so no branch and no pull request can read it. In that run it is
only in the job that signs, which builds nothing.

These steps are for Debian. They need `gh`, logged in as the owner.

### 1. Make it

```sh
sudo apt install default-jdk-headless gh
mkdir -m 700 ~/oxiguitar-key
keytool -genkeypair -keystore ~/oxiguitar-key/oxiguitar-android.p12 -storetype PKCS12 \
    -alias oxiguitar -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=OxiGuitar"
```

It asks for a password twice. Let a password manager make one of 30 letters and
digits, and keep it there. The name in the certificate is public.

### 2. Keep it

Two copies of the file in two places that don't fail together, such as two USB
sticks, one of them in another building. The password isn't kept beside them.
For each copy:

```sh
cp ~/oxiguitar-key/oxiguitar-android.p12 /media/$USER/STICK/
keytool -list -keystore /media/$USER/STICK/oxiguitar-android.p12
```

The second command asks for the password and must print the same fingerprint for
every copy. That is the proof that the copy and the password work.

### 3. Give GitHub its copy

The environment first, with the rule about tags, so that the key is never
without it:

```sh
gh api -X PUT repos/mateusrdp/oxiguitar-mobile/environments/release --input - <<'JSON'
{ "deployment_branch_policy": { "protected_branches": false, "custom_branch_policies": true } }
JSON
gh api -X POST repos/mateusrdp/oxiguitar-mobile/environments/release/deployment-branch-policies \
    -f name='v*' -f type=tag
base64 -w0 ~/oxiguitar-key/oxiguitar-android.p12 \
    | gh secret set ANDROID_KEYSTORE --env release --repo mateusrdp/oxiguitar-mobile
gh secret set ANDROID_KEYSTORE_PASSWORD --env release --repo mateusrdp/oxiguitar-mobile
```

The last one asks for the password. To see that both are there, by name only,
and that the rule is `v*` of type `tag`:

```sh
gh secret list --env release --repo mateusrdp/oxiguitar-mobile
gh api repos/mateusrdp/oxiguitar-mobile/environments/release/deployment-branch-policies \
    --jq '.branch_policies[] | .type + " " + .name'
```

### 4. Put its fingerprint in the repository

The fingerprint is public. The manual shows it, so that anyone can check what
they downloaded, and a release that doesn't match it stops.

```sh
git clone https://github.com/mateusrdp/oxiguitar-mobile ~/oxiguitar-mobile
cd ~/oxiguitar-mobile
git switch -c release-certificate
keytool -J-Duser.language=en -list -keystore ~/oxiguitar-key/oxiguitar-android.p12 -alias oxiguitar \
    | sed -n 's/^Certificate fingerprint (SHA-256): //p' > android/certificate.sha256
cat android/certificate.sha256
git commit -am "The fingerprint of the release key"
git push -u origin release-certificate
gh pr create --repo mateusrdp/oxiguitar-mobile --base develop --fill
```

`cat` has to show 32 pairs of letters and digits with colons between them. Then
merge that pull request.

The copy in `~/oxiguitar-key` isn't needed after this:
`rm -r ~/oxiguitar-key`.
