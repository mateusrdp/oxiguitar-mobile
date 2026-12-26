# Installing

You need Android 8 or later and a 64-bit ARM processor, which nearly every tablet and phone of the last years has.

The app isn't in the Play Store, and its developer isn't registered with Google. So Android asks you to confirm that you want it. How depends on your device:

| Your device | What to do |
| --- | --- |
| It installs the app after "Allow from this source" | Nothing more |
| It says that the developer isn't verified | [Allow such apps once](#when-android-says-that-the-developer-isnt-verified), or [install from a computer](#from-a-computer-with-adb) |
| It has no Google services, such as LineageOS | Nothing more |

## By hand

1. On the device, open the [newest release](https://github.com/mateusrdp/oxiguitar-mobile/releases/latest) and download the file that ends in `arm64-v8a.apk`.
2. Open it from the browser's downloads.
3. The first time, Android says that the browser may not install apps. Tap **Settings**, turn on **Allow from this source** and go back.
4. Tap **Install**.

For an update, do the same again. The new version goes over the old one, and your songs and unsaved changes stay. Don't remove the old one first: that deletes them.

## With Obtainium

[Obtainium](https://obtainium.imranr.dev/) is a free app that installs apps from where they are published and tells you about new versions.

1. Install Obtainium from its [releases page](https://github.com/ImranR98/Obtainium/releases/latest).
2. On the device, tap **[Add OxiGuitar to Obtainium](https://apps.obtainium.imranr.dev/redirect?r=obtainium://add/https://github.com/mateusrdp/oxiguitar-mobile)**, then **Add**.
3. Tap **Install**. The first time, Android asks you to allow Obtainium to install apps.

If the link does nothing, open Obtainium, tap **Add app** and give it this address:

```text
https://github.com/mateusrdp/oxiguitar-mobile
```

## When Android says that the developer isn't verified

Google wants every developer to register with it, by name. From 2027 on, devices with its services refuse apps from those who don't, all over the world. You can allow them, once. It takes a day:

1. Turn on the developer options: in **Settings**, **About phone** or **About tablet**, tap **Build number** seven times. Some makers put it elsewhere.
2. Open **Settings**, **System**, **Developer options** and turn on **Allow apps from unverified developers**.
3. Android asks whether somebody is talking you into this. Scammers do that. If a stranger on the phone sent you here, stop.
4. Restart the device, as it asks.
5. Wait 24 hours, open the same setting again and confirm with your finger, your face or your PIN.
6. Choose **indefinitely**. With seven days, updates stop working after them.
7. Install the app as above, and tap **Install anyway** when Android warns you.

Leave the setting on. Without it, updates fail too.

These are [Google's own steps](https://support.google.com/android/answer/17588095). The words can differ on your device.

## From a computer, with adb

`adb` is Android's tool for developers. What it installs needs no registration and no waiting, and works on every device.

1. Install `adb`. On Debian and Ubuntu: `sudo apt install adb`. For Windows and macOS it is in Google's [platform tools](https://developer.android.com/tools/releases/platform-tools).
2. On the device, turn on the developer options, as in the first step above, and in them **USB debugging**.
3. Connect the device with a cable, and allow the computer on its screen.
4. Download the APK on the computer and install it:

```sh
adb install -r oxiguitar-*-arm64-v8a.apk
```

The same command installs an update. Turn USB debugging off again when you are done.

## Is it the real one?

Every release is signed with the same key, and Android takes an update only when it is. For the first install you can check it yourself. This is the SHA-256 fingerprint of the certificate:

```text
{{#include ../../../android/certificate.sha256}}
```

[AppVerifier](https://github.com/soupslurpr/AppVerifier), a free app, shows the fingerprint of any app on the device. On a computer, `apksigner`, from Android's build tools (`sudo apt install apksigner`), prints the same digits without the colons:

```sh
apksigner verify --print-certs oxiguitar-*-arm64-v8a.apk
```

If it is another one, don't install it.

## Removing it

As any other app. Its copies of your songs, and changes you haven't saved, go with it. Files you opened or saved elsewhere stay.
