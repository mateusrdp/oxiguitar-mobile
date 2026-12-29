# oxiguitar-mobile

OxiGuitar for Android, and later for iOS: a viewer and a player for
Guitar Pro, MusicXML, MIDI and alphaTex files, made for reading on stage, above
all on a tablet: the page scrolls by itself, the screen stays on, several tracks can be
seen at once, and there is a mode for eInk tablets. A pencil opens an editor for
small changes before a show, made for a thumb, which also copies bars as
MusicXML or alphaTex for a note or a message.

![A turned 10.1 inch tablet that scrolls by itself, with every button in one bar](docs/images/tablet.png)

![A song that plays in a loop, two tracks at once, and the mode for eInk screens](docs/images/app.png)

![The editor on the same tablet: the caret on a chord, and the tools, the frets and the buttons under it](docs/images/editor.png)

Part of [OxiGuitar](https://github.com/mateusrdp/oxiguitar), a free, open-source
guitar tablature and score viewer, editor and player for Windows, macOS and
Linux. The app is built on the same core and reads files through the same
plugins.

It asks for no permission, not even the internet, and has no Google library or
service in it. It needs Android 8 or later.

## Installing

The [manual](https://mateusrdp.github.io/oxiguitar-mobile/install.html) says how,
by hand or with Obtainium, and what to do when Android says that the developer
isn't verified. The APKs are on the
[releases page](https://github.com/mateusrdp/oxiguitar-mobile/releases).

## Building

The APK needs Rust, Python 3, a JDK, and Android's SDK and NDK, but no Gradle
and no Android Studio:

```sh
rustup target add aarch64-linux-android
eval "$(scripts/get-android-tools.sh ~/android)"
scripts/build-apk.sh arm64-v8a oxiguitar.apk
```

`get-android-tools.sh` downloads the parts of the SDK and the NDK that are
needed, for x86_64 Linux. With your own, set `ANDROID_HOME` and
`ANDROID_NDK_HOME` instead.

The same window opens on a Linux desktop (X11), to try changes without a phone:

```sh
python3 scripts/pack-plugins.py --out target/desktop/plugins
cp -r assets/soundfonts target/desktop/
cargo run --release -p oxiguitar-mobile --features desktop --example desktop -- target/desktop SONG
```

| Folder | What is in it |
| --- | --- |
| `app` | The program, the same on every system |
| `android` | What Android needs around it |
| `plugins` | OxiGuitar's released plugins, built as libraries for the APK |
| `assets` | The sound set the app comes with, and its licence |

## Testing

Every test, with one command (`--corpus DIR` adds your own files):

```sh
python3 scripts/test-all.py
```

## Licence

GPL-3.0-or-later. See LICENSE. The sound set the app comes with, TimGM6mb, is a
file of its own under the GPL, version 2 only: see
[assets/soundfonts](assets/soundfonts/README.md).

Contributions are welcome under the same terms; see
[CONTRIBUTING.md](CONTRIBUTING.md).
