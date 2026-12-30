// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

//! The entry point, the files that come in the APK, and the calls between
//! here and `MainActivity.java`.

use std::ffi::CString;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use android_activity::AndroidApp;
use jni::objects::{JByteArray, JClass, JObject, JString};
use jni::sys::jint;
use jni::{Env, EnvUnowned, JValue, JavaVM, jni_sig, jni_str};
use oxiguitar_mobile::{
    File, SAVING, System, adding, back, opened, run, saved, silence, sounds_added,
};

/// Where Android starts the program, on a thread of its own.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let ran = crate::backend::init(app.clone())
        .map_err(|e| e.to_string())
        .and_then(|()| system(app))
        .and_then(|system| run(system).map_err(|e| e.to_string()));
    if let Err(why) = ran {
        eprintln!("ended: {why}");
    }
}

fn system(app: AndroidApp) -> Result<System, String> {
    let data = app
        .internal_data_path()
        .ok_or("Android gave no data folder")?;
    copy_assets(&app, &data).map_err(|e| format!("the APK's files can't be copied: {e}"))?;
    let (picker, back, sounds) = (app.clone(), app.clone(), app.clone());
    let (reader, forgetter) = (app.clone(), app.clone());
    let (waker, bars, saver) = (app.clone(), app.clone(), app.clone());
    let copier = app.clone();
    Ok(System {
        cache: data.with_file_name("cache"),
        data,
        pick: Box::new(move || pick(&picker)),
        covered: Box::new(move |over| over_page(&back, over)),
        read: Arc::new(move |address| read(&reader, address)),
        forget: Box::new(move |address| forget(&forgetter, address)),
        save: Box::new(move |name, near| save(&saver, name, near)),
        copy: Box::new(move |text| copy(&copier, text)),
        output: Arc::new(crate::audio::open),
        sounding: Box::new(move |on| sounding(&app, on)),
        awake: Box::new(move |on| awake(&waker, on)),
        light: Box::new(move |on| light(&bars, on)),
        pick_sounds: Box::new(move |folder, into| pick_sounds(&sounds, folder, &into)),
    })
}

/// Copies the APK's plugins and its sound set into the app's folder, where the
/// host and the MIDI plugin look for them, when they aren't the ones already
/// there: the build puts a digest of them all beside them. The digest is
/// written last, so a copy that was cut short is made again.
fn copy_assets(app: &AndroidApp, data: &Path) -> std::io::Result<()> {
    let assets = app.asset_manager();
    let mut digest = String::new();
    assets
        .open(c"digest")
        .ok_or(std::io::ErrorKind::NotFound)?
        .read_to_string(&mut digest)?;
    let kept = data.join("digest");
    if std::fs::read_to_string(&kept).is_ok_and(|k| k == digest) {
        return Ok(());
    }
    // A plugin that an update leaves out must go. The user's sound sets are
    // beside the APK's, and stay.
    match std::fs::remove_dir_all(data.join("plugins")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for folder in [c"plugins", c"soundfonts"] {
        let to = data.join(&*folder.to_string_lossy());
        std::fs::create_dir_all(&to)?;
        for name in assets.open_dir(folder).into_iter().flatten() {
            let path = CString::new([folder.to_bytes(), b"/", name.to_bytes()].concat())?;
            if let Some(mut from) = assets.open(&path) {
                let mut file = std::fs::File::create(to.join(&*name.to_string_lossy()))?;
                std::io::copy(&mut from, &mut file)?;
            }
        }
    }
    std::fs::write(kept, digest)
}

/// Calls Java with the activity, on whichever of the app's threads this is.
fn with_activity<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    // SAFETY: android-activity gives the process's Java VM, which lives as
    // long as the process.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: a global reference to the activity that android-activity
        // holds while the app runs, only borrowed for the call.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        f(env, &activity)
    })
}

/// Shows Android's document picker; the file comes back through `opened`.
fn pick(app: &AndroidApp) {
    let shown = with_activity(app, |env, activity| {
        env.call_method(activity, jni_str!("pick"), jni_sig!("()V"), &[])
            .map(drop)
    });
    if let Err(e) = shown {
        opened(Err(format!("Android's file picker didn't open: {e}")));
    }
}

/// Shows Android's picker for a new file, which begins where the song's own is.
fn save(app: &AndroidApp, name: &str, near: Option<&str>) {
    // Java has the file's name itself, for when it finishes this in another
    // run of the app.
    debug_assert_eq!(SAVING, "saving");
    let shown = with_activity(app, |env, activity| {
        let (name, near) = (env.new_string(name)?, env.new_string(near.unwrap_or(""))?);
        env.call_method(
            activity,
            jni_str!("save"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&name), JValue::Object(&near)],
        )
        .map(drop)
    });
    if let Err(e) = shown {
        saved(Err(format!("Android's file picker didn't open: {e}")));
    }
}

/// Puts a text on Android's clipboard.
fn copy(app: &AndroidApp, text: &str) {
    let copied = with_activity(app, |env, activity| {
        let text = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("copy"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&text)],
        )
        .map(drop)
    });
    if let Err(e) = copied {
        eprintln!("not copied: {e}");
    }
}

/// The contents of a file at an address Android let us keep.
fn read(app: &AndroidApp, address: &str) -> Option<Vec<u8>> {
    with_activity(app, |env, activity| {
        let address = env.new_string(address)?;
        let contents = env
            .call_method(
                activity,
                jni_str!("read"),
                jni_sig!("(Ljava/lang/String;)[B"),
                &[JValue::Object(&address)],
            )?
            .l()?;
        if contents.is_null() {
            return Ok(None);
        }
        let contents = JByteArray::cast_local(env, contents)?;
        env.convert_byte_array(&contents).map(Some)
    })
    .unwrap_or_else(|e| {
        eprintln!("not read again: {e}");
        None
    })
}

/// Gives back the right to read an address.
fn forget(app: &AndroidApp, address: &str) {
    let told = with_activity(app, |env, activity| {
        let address = env.new_string(address)?;
        env.call_method(
            activity,
            jni_str!("forget"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&address)],
        )
        .map(drop)
    });
    if let Err(e) = told {
        eprintln!("not forgotten: {e}");
    }
}

/// Tells Android that the app is about to sound, or has stopped. Whether it
/// may.
fn sounding(app: &AndroidApp, on: bool) -> bool {
    with_activity(app, |env, activity| {
        let on = [JValue::Bool(on)];
        env.call_method(activity, jni_str!("sounding"), jni_sig!("(Z)Z"), &on)?
            .z()
    })
    .unwrap_or_else(|e| {
        eprintln!("not sounding: {e}");
        false
    })
}

/// Has Android keep the screen on while the app is in front, or not.
fn awake(app: &AndroidApp, on: bool) {
    let told = with_activity(app, |env, activity| {
        let on = [JValue::Bool(on)];
        env.call_method(activity, jni_str!("awake"), jni_sig!("(Z)V"), &on)
            .map(drop)
    });
    if let Err(e) = told {
        eprintln!("the screen turns off by itself: {e}");
    }
}

/// Has Android draw the signs on its own bars for a light window, or a dark
/// one.
fn light(app: &AndroidApp, on: bool) {
    let told = with_activity(app, |env, activity| {
        let on = [JValue::Bool(on)];
        env.call_method(activity, jni_str!("light"), jni_sig!("(Z)V"), &on)
            .map(drop)
    });
    if let Err(e) = told {
        eprintln!("the system's bars stay as they were: {e}");
    }
}

/// Shows the picker for a sound set, a folder or a file, which Android then
/// copies into the folder `into`.
fn pick_sounds(app: &AndroidApp, folder: bool, into: &Path) {
    let shown = with_activity(app, |env, activity| {
        let into = env.new_string(into.to_string_lossy())?;
        env.call_method(
            activity,
            jni_str!("pickSounds"),
            jni_sig!("(ZLjava/lang/String;)V"),
            &[JValue::Bool(folder), JValue::Object(&into)],
        )
        .map(drop)
    });
    if let Err(e) = shown {
        sounds_added(Err(format!("Android's file picker didn't open: {e}")));
    }
}

/// `MainActivity.adding`: a sound set is being copied.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_adding<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
    name: JString<'local>,
) {
    adding(name.to_string());
}

/// `MainActivity.soundsAdded`: a sound set is copied, under this name, or why
/// it isn't, as a sentence.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_soundsAdded<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
    name: JString<'local>,
    why: JString<'local>,
) {
    sounds_added(if name.is_null() {
        Err(why.to_string())
    } else {
        Ok(name.to_string())
    });
}

/// `MainActivity.silence`: the sound has to stop.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_silence<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
) {
    silence();
}

/// Whether Back is for the app, to close what is over the page.
fn over_page(app: &AndroidApp, over: bool) {
    let told = with_activity(app, |env, activity| {
        let over = [JValue::Bool(over)];
        env.call_method(activity, jni_str!("overPage"), jni_sig!("(Z)V"), &over)
            .map(drop)
    });
    if let Err(e) = told {
        eprintln!("Back leaves the app: {e}");
    }
}

/// `MainActivity.back`: Back was used while something was over the page.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_back<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
) {
    back();
}

/// `MainActivity.covered`: what the system's bars and the cut-outs cover, in
/// pixels.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_covered<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
) {
    crate::backend::covered([left, top, right, bottom]);
}

/// `MainActivity.opened`: a file's name and contents, and its address when
/// Android lets us read it again, else an empty one.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_opened<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    name: JString<'local>,
    contents: JByteArray<'local>,
    address: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        opened(Ok(File {
            name: name.to_string(),
            contents: env.convert_byte_array(&contents)?,
            address: Some(address.to_string()).filter(|a| !a.is_empty()),
        }));
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

/// `MainActivity.saved`: the song is in a file with this name, and its address
/// when Android lets us read it again, else an empty one; or, without a name,
/// why it isn't, as a sentence.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_saved<'local>(
    _: EnvUnowned<'local>,
    _: JClass<'local>,
    name: JString<'local>,
    address: JString<'local>,
    why: JString<'local>,
) {
    saved(if name.is_null() {
        Err(why.to_string())
    } else {
        Ok((
            name.to_string(),
            Some(address.to_string()).filter(|a| !a.is_empty()),
        ))
    });
}

/// `MainActivity.failed`: why there is no file, as a sentence.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_mateusrdp_oxiguitar_MainActivity_failed<'local>(
    mut env: EnvUnowned<'local>,
    _: JClass<'local>,
    why: JString<'local>,
) {
    env.with_env(|_| -> jni::errors::Result<()> {
        opened(Err(why.to_string()));
        Ok(())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}
