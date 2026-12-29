// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors

package io.github.mateusrdp.oxiguitar;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.database.Cursor;
import android.graphics.Insets;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.MimeTypeMap;
import android.widget.Toast;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Locale;

/**
 * The activity, with what Android only tells an activity's own methods: the
 * document that was picked or that another app opens with this one, how much
 * of the window the system's bars cover, and when the sound has to stop. Everything else is native.
 */
public class MainActivity extends NativeActivity {
    private static final int OPEN = 1;
    private static final int SOUND_FOLDER = 2;
    private static final int SOUND_FILE = 3;
    private static final int SAVE = 4;
    /** Far more than any score: whatever is bigger was picked by mistake. */
    private static final int BIGGEST = 64 << 20;

    static {
        // NativeActivity loads the library too, but native methods are only
        // looked up in libraries that Java loaded.
        System.loadLibrary("oxiguitar");
    }

    /** The address is empty when the file can't be read again. */
    private static native void opened(String name, byte[] contents, String address);

    private static native void failed(String why);

    /** The song is in a file with this name; or, without one, why it isn't. */
    private static native void saved(String name, String address, String why);

    /** How much the system's bars and the cut-outs cover, in pixels. */
    private static native void covered(int left, int top, int right, int bottom);

    /** Back was used while something was open over the page. */
    private static native void back();

    /** A sound set is being copied. */
    private static native void adding(String name);

    /** One is copied, under this name; or, without a name, why it isn't. */
    private static native void soundsAdded(String name, String why);

    /** Where the next sound set goes. */
    private String sounds;

    /** Another app needs to be heard, or the headphones are gone. */
    private static native void silence();

    /**
     * What keeps the sound to when it is wanted. Another app that takes the
     * sound over, or a call, stops it; it isn't started again by itself. One
     * that only makes a short noise over it, such as a notification, has
     * Android lower it meanwhile.
     */
    private final AudioFocusRequest focus =
            new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(new AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build())
                    .setOnAudioFocusChangeListener(change -> {
                        if (change == AudioManager.AUDIOFOCUS_LOSS
                                || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
                            silence();
                        }
                    })
                    .build();
    /** Android says it before the sound moves from the headphones to the speaker. */
    private final BroadcastReceiver unplugged = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            silence();
        }
    };

    /** Whether something is open over the page, for Back. */
    private boolean over;
    /** The {@link Back} registered, if any: Android 13's, so no field can have its type. */
    private Object back;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        // The volume keys are for the player, also while it is silent.
        setVolumeControlStream(AudioManager.STREAM_MUSIC);
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            tell(insets);
            return view.onApplyWindowInsets(insets);
        });
        // Not when Android makes the activity again: the intent is an old one.
        if (saved == null) {
            open(getIntent());
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        open(intent);
    }

    @SuppressWarnings("deprecation") // The only ones before Android 11.
    private static void tell(WindowInsets insets) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Insets i = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            covered(i.left, i.top, i.right, i.bottom);
        } else {
            covered(insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
        }
    }

    /** Something is open over the page, or no longer is. Called from the native thread. */
    public void overPage(boolean now) {
        runOnUiThread(() -> {
            if (over == now) {
                return;
            }
            over = now;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                // Android asks before Back is used, to show where it leads:
                // only what is registered then is called.
                OnBackInvokedDispatcher backs = getOnBackInvokedDispatcher();
                if (now) {
                    Back mine = new Back();
                    back = mine;
                    backs.registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_DEFAULT, mine);
                } else {
                    backs.unregisterOnBackInvokedCallback((OnBackInvokedCallback) back);
                }
            }
        });
    }

    private static final class Back implements OnBackInvokedCallback {
        @Override
        public void onBackInvoked() {
            back();
        }
    }

    @Override
    @SuppressWarnings("deprecation") // The only one before Android 13.
    public void onBackPressed() {
        if (over) {
            back();
        } else {
            super.onBackPressed();
        }
    }

    /**
     * The app is about to sound, or has stopped. Whether it may: not during a
     * call. Called from the native thread.
     */
    public boolean sounding(boolean on) {
        AudioManager audio = getSystemService(AudioManager.class);
        if (on) {
            if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                return false;
            }
            registerReceiver(unplugged, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
        } else {
            unregisterReceiver(unplugged);
            audio.abandonAudioFocusRequest(focus);
        }
        return true;
    }

    /**
     * The screen stays on, or turns off by itself again. Android heeds it only
     * while this window is in front, and asks for no permission. Called from
     * the native thread.
     */
    public void awake(boolean on) {
        runOnUiThread(() -> {
            if (on) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }

    /**
     * The window is light behind the system's bars, whose signs have to be dark
     * then, or it is dark. Called from the native thread.
     */
    @SuppressWarnings("deprecation") // The only ones before Android 11.
    public void light(boolean on) {
        runOnUiThread(() -> {
            View view = getWindow().getDecorView();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                int bars = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                view.getWindowInsetsController().setSystemBarsAppearance(on ? bars : 0, bars);
            } else {
                int bars = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                        | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                int others = view.getSystemUiVisibility() & ~bars;
                view.setSystemUiVisibility(on ? others | bars : others);
            }
        });
    }

    /** Shows Android's document picker. Called from the native thread. */
    public void pick() {
        // Android has no type for Guitar Pro files, so every file is offered.
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*");
        show(intent, OPEN);
    }

    /**
     * Shows the picker for a sound set: a folder, as an SFZ instrument is many
     * files, or one file. It is copied into the folder {@code into}, since the
     * plugin that plays it reads plain files. Called from the native thread.
     */
    public void pickSounds(boolean folder, String into) {
        sounds = into;
        if (folder) {
            show(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), SOUND_FOLDER);
        } else {
            show(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*"), SOUND_FILE);
        }
    }

    /**
     * Shows the picker for a new file with this name, which begins at the file
     * {@code near}, if any. What goes into it is in the file {@code saving} of
     * the app's own folder: Android may end the app while the picker is there,
     * and then tells the next one what was picked. Called from the native
     * thread.
     */
    public void save(String name, String near) {
        // Of the type that Android has for the extension: with any other it takes
        // "song.mid" for a name without one, and a second is "song.mid (1)".
        String extension = name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
        String type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(type != null ? type : "application/octet-stream")
                .putExtra(Intent.EXTRA_TITLE, name);
        if (!near.isEmpty()) {
            intent.putExtra(DocumentsContract.EXTRA_INITIAL_URI, Uri.parse(near));
        }
        show(intent, SAVE);
    }

    private void put(Uri uri) {
        String name = "the file";
        try {
            name = name(uri, name);
            byte[] song = Files.readAllBytes(new File(getFilesDir(), "saving").toPath());
            try (OutputStream out = truncated(uri)) {
                out.write(song);
            }
            check(uri, song);
            saved(name, keep(uri) ? uri.toString() : "", "");
        } catch (IOException | RuntimeException e) {
            // A full disk, or whatever the app that has the place answers.
            saved(null, "", name + " can't be saved: " + e.getMessage());
        }
    }

    /** Opens a file to write it anew: what was in it goes, however long it was. */
    private OutputStream truncated(Uri uri) throws IOException {
        OutputStream out;
        try {
            out = getContentResolver().openOutputStream(uri, "wt");
        } catch (FileNotFoundException | IllegalArgumentException | UnsupportedOperationException e) {
            // Not every app that keeps files knows this one.
            out = getContentResolver().openOutputStream(uri, "rwt");
        }
        if (out == null) {
            throw new IOException("the app that has the place is gone");
        }
        return out;
    }

    /** Fails if a file that can be read isn't what was written: some apps say nothing. */
    private void check(Uri uri, byte[] song) throws IOException {
        byte[] there;
        try {
            there = contents(uri);
        } catch (IOException | RuntimeException e) {
            // One that is only written to can't be checked.
            return;
        }
        if (!Arrays.equals(there, song)) {
            throw new IOException("only a part of it was written");
        }
    }

    private void show(Intent intent, int request) {
        runOnUiThread(() -> {
            try {
                startActivityForResult(intent, request);
            } catch (ActivityNotFoundException e) {
                failed("This device has no file picker.");
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (result != RESULT_OK || data == null || data.getData() == null) {
            return;
        }
        if (request == OPEN) {
            open(data);
        } else if (request == SAVE) {
            Uri uri = data.getData();
            new Thread(() -> put(uri), "save").start();
        } else if (sounds != null) {
            // Without it, Android ended the app while the picker was there:
            // the set has to be picked again.
            File into = new File(sounds);
            Uri uri = data.getData();
            new Thread(() -> add(uri, request == SOUND_FOLDER, into), "sounds").start();
        }
    }

    private void add(Uri uri, boolean folder, File into) {
        String name = "the set";
        try {
            Uri document = folder
                    ? DocumentsContract.buildDocumentUriUsingTree(
                            uri, DocumentsContract.getTreeDocumentId(uri))
                    : uri;
            name = name(document, name);
            adding(name);
            File to = inside(into, name);
            if (folder) {
                copyFolder(uri, DocumentsContract.getTreeDocumentId(uri), to);
            } else if (into.isDirectory() || into.mkdirs()) {
                copyFile(document, to);
            }
            soundsAdded(name, "");
        } catch (IOException | RuntimeException e) {
            // A full disk, or whatever the app that has it answers.
            soundsAdded(null, name + " can't be added: " + e.getMessage());
        }
    }

    /** A file in a folder; its name comes from another app, and must stay there. */
    private static File inside(File folder, String name) throws IOException {
        File file = new File(folder, name);
        if (name.isEmpty() || name.equals("..") || !file.getName().equals(name)) {
            throw new IOException("a file in it has no usable name");
        }
        return file;
    }

    private void copyFolder(Uri tree, String id, File to) throws IOException {
        if (!to.isDirectory() && !to.mkdirs()) {
            throw new IOException("its folder can't be made");
        }
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id);
        String[] columns = {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        };
        try (Cursor c = getContentResolver().query(children, columns, null, null, null)) {
            while (c != null && c.moveToNext()) {
                File file = inside(to, c.getString(1));
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(c.getString(2))) {
                    copyFolder(tree, c.getString(0), file);
                } else {
                    copyFile(DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)), file);
                }
            }
        }
    }

    private void copyFile(Uri from, File to) throws IOException {
        try (InputStream in = getContentResolver().openInputStream(from);
                OutputStream out = new FileOutputStream(to)) {
            if (in == null) {
                throw new IOException("a file isn't there any more");
            }
            byte[] block = new byte[1 << 16];
            for (int n = in.read(block); n >= 0; n = in.read(block)) {
                out.write(block, 0, n);
            }
        }
    }

    private void open(Intent intent) {
        Uri uri = intent == null ? null : intent.getData();
        // Only what another app hands over: a file: address could name one of
        // this app's own files.
        if (uri != null && ContentResolver.SCHEME_CONTENT.equals(uri.getScheme())) {
            new Thread(() -> give(uri), "open").start();
        }
    }

    private void give(Uri uri) {
        String name = "the file";
        try {
            name = name(uri, name);
            byte[] all = contents(uri);
            if (all == null) {
                failed(name + " is too big to be a score.");
            } else {
                opened(name, all, keep(uri) ? uri.toString() : "");
            }
        } catch (SecurityException e) {
            failed("The app that has " + name + " doesn't let OxiGuitar read it.");
        } catch (IOException | RuntimeException e) {
            // Any provider's own exception may come here, from another app.
            failed(name + " can't be read: " + e.getMessage());
        }
    }

    /** What is in a file, or null when it is bigger than any score. */
    private byte[] contents(Uri uri) throws IOException {
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        try (InputStream in = getContentResolver().openInputStream(uri)) {
            if (in == null) {
                throw new IOException("it isn't there any more");
            }
            byte[] block = new byte[1 << 16];
            for (int n = in.read(block); n >= 0; n = in.read(block)) {
                all.write(block, 0, n);
                if (all.size() > BIGGEST) {
                    return null;
                }
            }
        }
        return all.toByteArray();
    }

    /** Asks to read a file later too, which the picker's allow and few apps' do. */
    private boolean keep(Uri uri) {
        try {
            getContentResolver().takePersistableUriPermission(
                    uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            return true;
        } catch (SecurityException e) {
            return false;
        }
    }

    /** Puts a text on the clipboard. Called from the native thread. */
    public void copy(String text) {
        runOnUiThread(() -> {
            ((ClipboardManager) getSystemService(CLIPBOARD_SERVICE))
                    .setPrimaryClip(ClipData.newPlainText("alphaTex", text));
            // Android shows what was copied by itself since 13.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show();
            }
        });
    }

    /** Reads a kept file again, or null when it can't. Called from a native thread. */
    public byte[] read(String address) {
        try {
            return contents(Uri.parse(address));
        } catch (IOException | RuntimeException e) {
            // Whatever the app that has it answers, the song opens from its copy.
            return null;
        }
    }

    /** Gives a kept file back. Called from the native thread. */
    public void forget(String address) {
        try {
            getContentResolver().releasePersistableUriPermission(
                    Uri.parse(address), Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } catch (SecurityException e) {
            // Already taken back, as when the app that had it was removed.
        }
    }

    private String name(Uri uri, String otherwise) {
        try (Cursor c = getContentResolver().query(
                uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            boolean named = c != null && c.moveToFirst() && c.getString(0) != null;
            return named ? c.getString(0) : otherwise;
        }
    }
}
