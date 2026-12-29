#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Mateus Rocha de Paula and the OxiGuitar contributors
"""Drive the app on a running emulator, and fail if anything is wrong.

    python3 scripts/try-on-emulator.py APK OUT-DIR
    python3 scripts/try-on-emulator.py APK OUT-DIR --update-from OLDER-APK

It installs the APK, opens a file of every format from another app, scrolls,
pinches, presses every button, turns the phone, picks a file, leaves with Back
and comes back. With an older APK it tries only the update from that one: the
songs and the work that is in no file have to be there afterwards.
Screenshots and the log go in OUT-DIR. The emulator needs an image that lets
adb be root (`google_apis`, not `google_apis_playstore`): only root can touch
with two fingers.
"""

import argparse
import math
import re
import struct
import subprocess
import sys
import threading
import time
import wave
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
APP = "io.github.mateusrdp.oxiguitar"
DOWNLOADS = "/sdcard/Download"
SONGS = [*sorted((ROOT / "fixtures").glob("oxiguitar-test-song.*")), ROOT / "fixtures/long-song.gp", ROOT / "fixtures/band.mid"]
# The buttons of the bar, those the pencil puts in it, and the two rows it
# opens, in order, and their colour and height (app/ui).
BUTTONS = ["hide", "files", "tracks", "edit", "screen", "practice", "scroll", "play"]
EDITING = ["hide", "files", "tracks", "edit", "undo", "redo", "tools", "play"]
SCREEN = ["pages", "dark", "awake", "eink"]
PRACTICE = ["loop", "count-in", "metronome", "slower", "speed", "faster", "sounds"]
BAR = (0x2B, 0x2C, 0x30)
DARK = (0x1E, 0x1F, 0x22)
LINE = 52

asked = argparse.ArgumentParser(description=__doc__.splitlines()[0])
asked.add_argument("apk")
asked.add_argument("out", type=Path)
asked.add_argument("--update-from", metavar="OLDER-APK")
asked = asked.parse_args()
apk, out = asked.apk, asked.out
failures = []
# How far down the bar of an upright phone ends, once it was seen: in the eInk
# mode it has no colour to be found by.
bottom = None


def adb(*args, timeout=60, check=False):
    """Run adb; its output as text, or an empty one when it doesn't answer."""
    try:
        return subprocess.run(["adb", *args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout, check=check).stdout.decode(errors="replace").replace("\r", "")
    except subprocess.TimeoutExpired:
        # Old systems' tools sometimes never answer.
        return ""


def shell(command, timeout=60):
    return adb("shell", command, timeout=timeout)


def expect(what, right):
    print(("ok    " if right else "FAIL  ") + what, flush=True)
    if not right:
        failures.append(what)


def logged(pattern, timeout=40):
    """Wait for the app to log a line."""
    # Read as it comes: Android 8's logcat only ends after its `-m` lines when
    # something else is logged.
    log = subprocess.Popen(["adb", "logcat", "-v", "raw", "-s", "RustStdoutStderr:V"], stdout=subprocess.PIPE, text=True, errors="replace")
    late = threading.Timer(timeout, log.kill)
    late.start()
    found = any(re.search(pattern, line) for line in log.stdout)
    late.cancel()
    log.kill()
    log.wait()
    return found


def shot(name):
    path = out / f"{name}.png"
    path.write_bytes(subprocess.run(["adb", "exec-out", "screencap", "-p"], stdout=subprocess.PIPE, timeout=60).stdout)
    return Image.open(path).convert("RGB")


def changed(a, b):
    """How much of the middle of the screen is different, from 0 to 1."""
    if a.size != b.size:
        return 1.0
    w, h = a.size
    middle = (0, h // 5, w, h * 9 // 10)
    difference = ImageChops.difference(a.crop(middle), b.crop(middle)).convert("L")
    return sum(difference.histogram()[32:]) / (difference.width * difference.height)


def part(image, colour):
    """How much of the screen has a colour, give or take the renderer's rounding."""
    off = ImageChops.difference(image, Image.new("RGB", image.size, colour)).split()
    worst = ImageChops.lighter(ImageChops.lighter(off[0], off[1]), off[2])
    return sum(worst.histogram()[:4]) / (image.width * image.height)


def page_part(image):
    """How much of the screen is the page's white."""
    return part(image, (255, 255, 255))


def bar(image):
    """The top and the bottom of the bar of an upright phone, or None."""
    rows = [y for y in range(image.height) if all(abs(a - b) < 4 for a, b in zip(image.getpixel((2, y)), BAR))]
    return (rows[0], rows[-1]) if rows else None


def is_plain(image):
    """Whether everything of the app is black, white or the grey between them."""
    # Without what Android draws at the top and the bottom.
    app = image.crop((0, image.height // 12, image.width, image.height * 11 // 12))
    red, green, blue = app.split()
    colour = ImageChops.lighter(ImageChops.difference(red, green), ImageChops.difference(green, blue))
    return sum(colour.histogram()[8:]) == 0 and page_part(app) > 0.4


def tap(x, y, wait=2):
    shell(f"input tap {x:.0f} {y:.0f}")
    time.sleep(wait)


def push(button):
    """Press a button of the bar of an upright phone, or of the one above it."""
    global bottom
    buttons = next(b for b in (BUTTONS, EDITING, SCREEN, PRACTICE) if button in b)
    screen = shot("now")
    at = bar(screen)
    if at:
        bottom = at[1]
    elif not is_plain(screen):
        expect(f"the bar is there, to press {button}", False)
        return
    half = LINE / 2 * density()
    step = (screen.width - 2 * half) / (len(buttons) - 1)
    # A sheet over the bar has its colour: the buttons are the last line.
    line = 3 if buttons in (SCREEN, PRACTICE) else 1
    tap(half + buttons.index(button) * step, bottom - line * half)


def density():
    return int(re.findall(r"(\d+)", shell("wm density"))[-1]) / 160


def start():
    shell(f"am start -W -n {APP}/.MainActivity")


def running():
    return shell(f"pidof {APP}").strip() != ""


def media_id(name):
    path = f"/storage/emulated/0/Download/{name}"
    # The first is how a file is announced since Android 11, the second before.
    shell(f"content call --uri content://media --method scan_file --arg {path}")
    shell(f"am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file://{path}")
    for _ in range(10):
        found = re.search(r"_id=(\d+)", shell(f"content query --uri content://media/external/file --projection _id --where \"_data='{path}'\""))
        if found:
            return found[1]
        time.sleep(1)
    return None


def hand_over(name):
    """Open a file with the app, as a file manager does; whether it opened."""
    uri = f"content://media/external/file/{media_id(name)}"
    adb("logcat", "-c")
    # As the shell user, who may read the file: Android ignores root's grants.
    shell(f"su shell am start -a android.intent.action.VIEW -t application/octet-stream -d {uri} --grant-read-uri-permission -n {APP}/.MainActivity")
    # Android 8's media store has no name for files that aren't media.
    return logged(f"opened ({re.escape(name)}|the file): ")


def pinch():
    """Two fingers moving apart, written to the touch screen itself."""
    syn, key, axis = 0, 1, 3
    slot, tracking, x, y, pressure, touch = 0x2F, 0x39, 0x35, 0x36, 0x3A, 0x14A
    full = 32767  # The emulator's touch screens go from 0 to this both ways.

    def frame(*items):
        return b"".join(struct.pack("<qqHHi", 0, 0, *i) for i in [*items, (syn, 0, 0)])

    def fingers(apart, first=False):
        items = []
        for finger, at in enumerate((0.4 - apart, 0.4 + apart)):
            items.append((axis, slot, finger))
            if first:
                items.append((axis, tracking, finger + 1))
            items += [(axis, x, full // 2), (axis, y, int(full * at)), (axis, pressure, 0x400)]
        if first:
            items.append((key, touch, 1))
        return frame(*items)

    # There is a touch screen for each display there could be: the first's.
    device = re.search(r"add device \d+: (\S+)\n\s+name:\s+\"[^\"]*multi_touch_1\"", shell("getevent -pl"))
    if not device:
        return False
    steps = [fingers(0.05, True), *(fingers(0.05 + 0.005 * i) for i in range(1, 16))]
    steps.append(frame((axis, slot, 0), (axis, tracking, -1), (axis, slot, 1), (axis, tracking, -1), (key, touch, 0)))
    folder = out / "pinch"
    folder.mkdir(exist_ok=True)
    for i, step in enumerate(steps):
        (folder / f"{i:02}").write_bytes(step)
    shell("rm -rf /data/local/tmp/pinch")
    adb("push", str(folder), "/data/local/tmp/pinch")
    shell(f"for f in /data/local/tmp/pinch/*; do cat $f > {device[1]}; sleep 0.08; done")
    return True


def press(pattern):
    """Tap the first thing on the screen whose description matches."""
    shell("uiautomator dump /sdcard/ui.xml")
    for node in re.findall(r"<node [^>]*>", shell("cat /sdcard/ui.xml")):
        if re.search(pattern, node):
            left, top, right, bottom = map(int, re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', node).groups())
            shell(f"input tap {(left + right) // 2} {(top + bottom) // 2}")
            time.sleep(4)
            return True
    return False


def buttons():
    """Every button of the viewer, on a song with several tracks."""
    expect("opens a song to press the buttons on", hand_over("band.mid"))
    time.sleep(2)
    first = shot("5-first-track")
    push("tracks")
    lines = shot("5-tracks")
    expect("lists the tracks", bar(lines) and bar(first) and bar(lines)[0] < bar(first)[0] - 200)
    shell("input keyevent BACK")
    time.sleep(2)
    expect("Back closes the list, not the app", running() and changed(first, shot("now")) < 0.01)
    push("tracks")
    # The third line of the list.
    tap(first.width / 2, bar(lines)[0] + (8 + 2.5 * LINE) * density())
    third = shot("5-third-track")
    expect("shows the track that was chosen", changed(first, third) > 0.01 and page_part(third) > 0.4)
    push("tracks")
    # The mark of the first line, which keeps the list open.
    mark = (first.width - 40 * density(), bar(lines)[0] + (8 + 0.5 * LINE) * density())
    tap(*mark)
    both = shot("5-two-tracks-marked")
    expect("the list stays open for another", bar(both)[0] < bar(first)[0] - 200)
    push("tracks")
    both = shot("5-two-tracks")
    expect("shows two tracks at once", changed(third, both) > 0.02 and page_part(both) > 0.4)
    push("tracks")
    tap(*mark)
    push("tracks")
    expect("takes one away again", changed(third, shot("now")) < 0.01)
    push("screen")
    push("pages")
    pages = shot("5-pages")
    expect("lays the song out in pages", changed(third, pages) > 0.02 and page_part(pages) > 0.2)
    push("dark")
    dark = shot("5-dark")
    expect("has a dark page", page_part(dark) < 0.02 and part(dark, DARK) > 0.2)
    push("dark")
    push("pages")
    push("screen")
    expect("goes back to the light, long page", changed(third, shot("now")) < 0.01)
    push("hide")
    hidden = shot("5-hidden")
    expect("puts the buttons away", page_part(hidden) > page_part(third))
    tap(LINE / 2 * density(), sum(bar(third)) / 2)
    expect("brings the buttons back", changed(third, shot("now")) < 0.01)


def editing():
    """The pencil, on the song that is open."""
    # The first track, a guitar.
    push("tracks")
    lines = shot("now")
    tap(lines.width / 2, bar(lines)[0] + (8 + 0.5 * LINE) * density())
    read = shot("now")
    push("edit")
    caret = cursor(shot("5-edit"))
    expect("the pencil shows a caret", caret)
    tap(read.width / 2, read.height / 2)
    moved = cursor(shot("5-edit-moved"))
    expect("a tap moves the caret", caret and moved and moved[1] > caret[1])
    before = shot("now")
    # The third of the strip, which is above the bar and starts with Delete.
    fret = ((3.5 * LINE) * density(), bottom - 1.5 * LINE * density())
    tap(*fret, wait=1)
    expect("the note that is written is heard", has_output())
    time.sleep(1)
    written = shot("5-edit-written")

    def page_differs(a, b):
        # What is lit on the strip changes too: only the page counts.
        page = (0, before.height // 8, before.width, int(bottom - 3 * LINE * density()))
        return ImageChops.difference(a.crop(page), b.crop(page)).getbbox() is not None

    expect("a press on the strip writes a note", page_differs(before, written))
    # The notes ring for 2.5 s, and the output closes.
    time.sleep(5)
    idle = busy(3)
    expect(f"and the app then sleeps ({idle})", idle < 10)
    push("undo")
    undone = shot("5-edit-undone")
    expect("undo takes it back", not page_differs(before, undone))
    # The last of the strip opens the other tools.
    more = (read.width - LINE / 2 * density(), bottom - 1.5 * LINE * density())
    tap(*more)
    opened = shot("5-edit-tools")
    expect("a phone opens the other tools", bar(opened)[0] < bar(undone)[0] - LINE)
    # Those that are beyond the edge come with a finger along the row. There
    # Select and its companions are the last five.
    row = bottom - 2.5 * LINE * density()
    # More than it takes: a slow emulator doesn't follow a quick finger whole.
    for _ in range(4):
        shell(f"input swipe {read.width * 9 // 10} {row:.0f} {read.width // 10} {row:.0f} 300")
        time.sleep(1)
    last = [read.width - (n + 0.5) * (LINE - 4) * density() for n in (4, 3, 2, 1, 0)]
    tap(last[0], row)
    selected = shot("5-edit-selected")
    expect("selects a bar, with two ends", middle_of(selected, LOOP))
    tap(last[2], row)
    tap(moved[0], moved[1] - 80 * density())
    tap(last[3], row)
    pasted = shot("5-edit-pasted")
    expect("pastes what was copied", page_differs(selected, pasted))
    # The bar and the strip, without the row of the combobox, whose icon changes,
    # and what is over it, where its list opens.
    buttons = (0, int(bottom - 2 * LINE * density()), read.width, int(bottom))
    # The list's lines from the lowest: alphaTex is the last of the two.
    for language, line in (("alphatex", 0), ("musicxml", 1)):
        closed = shot("now")
        tap(last[4], row)
        opened = shot(f"5-edit-copy-{language}")
        picked = (last[4], row - (LINE / 2 + 8 + (line + 0.5) * LINE) * density())
        above = (int(last[3]), int(row - (2.5 * LINE + 8) * density()), read.width, int(row - LINE * density()))
        expect("the list opens over its button", ImageChops.difference(closed.crop(above), opened.crop(above)).getbbox())
        tap(*picked)
        shot(f"5-edit-copied-{language}")
        said = adb("logcat", "-d", "-v", "raw", "-s", "RustStdoutStderr:V")
        expect(f"copies the bar as {language}", running() and "not copied" not in said)
        # Android shows what was copied, over the bar's buttons, for some seconds.
        for _ in range(20):
            gone = not ImageChops.difference(pasted.crop(buttons), shot("now").crop(buttons)).getbbox()
            if gone:
                break
            time.sleep(1)
        expect("Android's note of it goes away", gone)
    push("undo")
    for _ in range(4):
        shell(f"input swipe {read.width // 10} {row:.0f} {read.width * 9 // 10} {row:.0f} 300")
        time.sleep(1)
    opened = shot("now")
    # A rest is the fifth of them.
    tap(4.5 * (LINE - 4) * density(), bottom - 2.5 * LINE * density())
    expect("a tool changes the beat", changed(opened, shot("5-edit-rest")) > 0)
    push("undo")
    tap(*more)
    push("tools")
    expect("the strip can be put away", bar(shot("now"))[0] > bar(undone)[0] + LINE)
    push("tools")
    push("edit")
    # The page may have moved, for the caret's line to be whole.
    read = shot("now")
    tap(read.width / 2, read.height / 4)
    expect("without the pencil a tap only moves the player", changed(read, shot("now")) < 0.01)


LOCK = r"SCREEN_BRIGHT_WAKE_LOCK\s+'WindowManager"


def is_awake(after):
    """Whether the screen is on after some seconds without a touch."""
    time.sleep(after)
    return "mWakefulness=Awake" in shell("dumpsys power")


def screen():
    """The screen stays on for who reads, or turns off when that is switched off."""
    # A phone that charges may stay on by itself.
    shell("settings put global stay_on_while_plugged_in 0")
    shell("settings put system screen_off_timeout 15000")
    expect("the screen stays on while nothing plays", is_awake(25))
    push("screen")
    push("awake")
    expect("lets go of the screen when it is switched off", not re.search(LOCK, shell("dumpsys power")))
    push("play")
    time.sleep(2)
    expect("keeps the screen on while it plays all the same", re.search(LOCK, shell("dumpsys power")))
    push("play")
    expect("the screen then turns off by itself", not is_awake(25))
    shell("input keyevent WAKEUP")
    shell("wm dismiss-keyguard")
    shell("settings put system screen_off_timeout 1800000")
    time.sleep(3)
    push("awake")
    shot("5-awake")
    push("screen")
    expect("keeps the screen on again", re.search(LOCK, shell("dumpsys power")))


CURSOR = (0x42, 0x85, 0xF4)
LOOP = (0xF2, 0x99, 0x00)


def cursor(image):
    """Where the player's line is on the screen: its x and its middle, or None."""
    off = ImageChops.difference(image, Image.new("RGB", image.size, CURSOR)).split()
    worst = ImageChops.lighter(ImageChops.lighter(off[0], off[1]), off[2])
    box = worst.point(lambda v: 255 if v < 8 else 0).getbbox()
    return ((box[0] + box[2]) / 2, (box[1] + box[3]) / 2) if box else None


def middle_of(image, colour):
    """The middle of the lowest thing of a colour, or None."""
    off = ImageChops.difference(image, Image.new("RGB", image.size, colour)).split()
    worst = ImageChops.lighter(ImageChops.lighter(off[0], off[1]), off[2]).point(lambda v: 255 if v < 8 else 0)
    box = worst.getbbox()
    if not box:
        return None
    line = worst.crop((0, box[3] - 8, image.width, box[3])).getbbox()
    return line and ((line[0] + line[2]) / 2, box[3] - 4)


def has_output():
    """Whether Android's mixer has the app among those it plays."""
    return re.search(rf"\b{shell(f'pidof {APP}').strip()}\b", shell("dumpsys media.audio_flinger")) is not None


def has_focus():
    return APP in shell("dumpsys audio").split("Audio Focus stack")[-1][:2000]


def scrolling():
    """The page that scrolls by itself, before anything has played."""
    expect("opens a song to scroll", hand_over("band.mid"))
    time.sleep(2)
    push("scroll")
    time.sleep(2)
    first = cursor(shot("5-scrolling"))
    time.sleep(3)
    second = cursor(shot("5-scrolling-on"))
    expect("scrolls by itself", first and second and first != second)
    expect("opens no sound output to scroll", not has_output())
    expect("leaves the sound to other apps", not has_focus())
    push("scroll")
    expect("the same button stops it", stands_still())


def busy(seconds):
    """How long the app's threads ran in that time, in hundredths of a second."""
    times = "cut -d' ' -f14,15 /proc/$(pidof %s)/stat" % APP
    first, last = (sum(map(int, t.split())) for t in shell(f"{times}; echo /; sleep {seconds}; {times}").split("/"))
    return last - first


def mark(image):
    """Where the line of music that is marked is on an eInk screen: its top."""
    column = [image.getpixel((4, y)) == (0, 0, 0) for y in range(image.height * 3 // 4)]
    tall = int(30 * density())
    return next((y for y in range(len(column) - tall) if all(column[y:y + tall])), None)


def eink():
    """The eInk mode: it draws only what changes, and then sleeps."""
    expect("opens a song for the eInk mode", hand_over("band.mid"))
    time.sleep(2)
    push("scroll")
    moving = busy(4)
    push("scroll")
    push("screen")
    push("eink")
    colour = shot("5-eink-colour")
    expect("has an eInk mode in colour", bar(colour) is None and page_part(colour) > 0.5)
    # Its button again, for black on white: `push` finds no bar in colour.
    tap(colour.width - LINE / 2 * density(), bottom - 1.5 * LINE * density())
    mono = shot("5-eink-mono")
    expect("has an eInk mode in black on white", is_plain(mono))
    for where, top, end in (("clock", 0, 24), ("way back", mono.height / density() - 20, mono.height / density())):
        strip = mono.crop((0, int(top * density()), mono.width, int(end * density()))).convert("L")
        expect(f"Android's {where} shows on white", strip.getextrema()[0] < 128)
    push("screen")
    idle = busy(4)
    expect(f"draws nothing on an eInk screen that nobody touches ({idle} of {moving})", idle < 5 and moving > 4 * max(idle, 2))

    before = shot("now")
    shell(f"input swipe {before.width // 2} {before.height * 6 // 10} {before.width // 2} {before.height * 5 // 10} 300")
    time.sleep(1)
    after = shot("5-eink-turned")
    expect("a short drag turns the page", changed(before, after) > 0.02 and busy(3) < 5)
    push("practice")
    push("loop")
    push("scroll")
    first = shot("5-eink-scrolling")
    idle = busy(5)
    expect(f"draws nothing while the line of music stays the same ({idle})", mark(first) is not None and idle < 5)
    push("loop")
    # A line of three bars takes six seconds.
    time.sleep(7)
    expect("marks the next line when it comes", mark(shot("5-eink-next-line")) not in (None, mark(first)))
    push("scroll")
    push("practice")
    push("screen")
    push("eink")
    expect("goes back to an ordinary screen", bar(shot("now")))
    push("screen")


def practice():
    """The practice buttons, while it plays."""
    push("practice")
    for button in ("loop", "count-in", "metronome", "slower", "slower"):
        push(button)
    looped = shot("6-practice")
    end = middle_of(looped, LOOP)
    expect("shows the loop's ends", end)
    if end:
        # The last end, a line of music further down.
        down = 110 * density()
        shell(f"input swipe {end[0]:.0f} {end[1] - 10:.0f} {end[0]:.0f} {end[1] + down:.0f} 800")
        time.sleep(1)
        longer = middle_of(shot("6-longer-loop"), LOOP)
        expect("an end of the loop can be dragged", longer and longer[1] > end[1] + 40)
    push("loop")
    expect("puts the loop away", middle_of(shot("now"), LOOP) is None)
    for button in ("count-in", "metronome", "speed"):
        push(button)
    push("practice")


def make_sounds():
    """A SoundFont, and an SFZ instrument of one sine, on the phone."""
    with wave.open(str(out / "sine.wav"), "wb") as w:
        w.setparams((1, 2, 48000, 0, "NONE", ""))
        w.writeframes(b"".join(struct.pack("<h", int(12000 * math.sin(math.tau * 440 * i / 48000))) for i in range(48000)))
    (out / "sine.sfz").write_text("<region> sample=sine.wav lokey=0 hikey=127 pitch_keycenter=69\n")
    shell(f"mkdir -p {DOWNLOADS}/Sine")
    for name in ("sine.wav", "sine.sfz"):
        adb("push", str(out / name), f"{DOWNLOADS}/Sine/{name}")
        (out / name).unlink()
    adb("push", str(ROOT / "assets/soundfonts/TimGM6mb.sf2"), f"{DOWNLOADS}/Another.sf2")
    for path in ("Sine/sine.wav", "Sine/sine.sfz", "Another.sf2"):
        media_id(path)


def sounds():
    """Adds sound sets with Android's pickers, and plays one."""
    make_sounds()
    push("practice")
    push("sounds")
    sheet = shot("6-sounds")
    line = bar(sheet)[1] - (2.5 * LINE + 8) * density()
    # The last line has the two ways to add one, about the middle.
    adb("logcat", "-c")
    tap(sheet.width / 2 + 46 * density(), line, 5)
    expect("adds a SoundFont file", pick("Another.sf2") and logged(r'sounds added: Another.sf2: Ok', 60))
    time.sleep(2)
    adb("logcat", "-c")
    tap(sheet.width / 2 - 46 * density(), line, 5)
    shot("6-sounds-folder")
    picked = pick("Sine") and press(r'(?i)text="(use this folder|select)"')
    press(r'(?i)text="allow"')
    expect("adds a folder with an SFZ instrument", picked and logged("sounds added: Sine: Ok", 60))
    time.sleep(2)
    listed = shot("6-sounds-added")
    top = bar(listed)[0]
    # The second set, "Sine: sine", for acoustic guitars: the first icon.
    tap(34 * density(), top + (8 + 92 + 64) * density())
    expect("picks it", changed(listed, shot("6-sounds-picked")) > 0)
    push("sounds")
    push("practice")
    push("play")
    time.sleep(3)
    expect("plays with it", not stands_still())
    push("play")


def stands_still():
    first = cursor(shot("now"))
    time.sleep(1.5)
    return first is not None and first == cursor(shot("now"))


def went_on(a, b):
    """Whether a cursor is elsewhere in the song on the second picture."""
    # The page turns: two lines on, the cursor can be at the same place of the
    # screen. Android's clock, at the top, doesn't count.
    page = (0, a.height // 15, a.width, a.height * 4 // 5)
    return cursor(b) is not None and ImageChops.difference(a.crop(page), b.crop(page)).getbbox() is not None


def interrupted():
    """What stops the sound, on a phone that plays."""
    expect("has the sound to itself", has_focus())

    # Only the system may say this, and root.
    shell("am broadcast -a android.media.AUDIO_BECOMING_NOISY")
    time.sleep(1)
    expect("unplugging the headphones stops it", stands_still())

    push("play")
    time.sleep(2)
    expect("plays again", not stands_still())
    adb("emu", "gsm", "call", "5550100")
    time.sleep(4)
    shot("6-call")
    adb("emu", "gsm", "cancel", "5550100")
    time.sleep(3)
    expect("a call stops it", stands_still())

    push("play")
    time.sleep(2)
    shell("input keyevent POWER")
    time.sleep(3)
    shell("input keyevent WAKEUP")
    shell("wm dismiss-keyguard")
    time.sleep(3)
    expect("turning the screen off stops it", stands_still())

    push("play")
    time.sleep(2)
    shell("input keyevent HOME")
    time.sleep(2)
    start()
    time.sleep(3)
    shot("6-left")
    expect("leaving the app stops it", stands_still())


def playing():
    """The player, on the phone's own output."""
    expect("opens a song to play", hand_over("band.mid"))
    time.sleep(2)
    expect("shows no cursor to who only reads", cursor(shot("now")) is None)
    push("play")
    time.sleep(2)
    first = shot("6-playing")
    expect("plays, with a cursor", cursor(first) is not None)
    expect("a sound output is open", has_output())
    time.sleep(3)
    second = shot("6-playing-on")
    expect("the cursor moves", went_on(first, second))
    push("play")
    paused = shot("6-paused")
    time.sleep(1)
    expect("pauses where it is", cursor(paused) and cursor(paused) == cursor(shot("now")))
    # The fourth line of music, about.
    tap(second.width / 2, second.height / 2)
    moved = cursor(shot("6-moved"))
    expect("a tap moves the cursor", moved and moved[1] > second.height * 0.4)
    there = shot("now")
    push("play")
    time.sleep(2)
    expect("plays on from there", went_on(there, shot("6-playing-there")))
    practice()
    interrupted()
    sounds()


def tablet_shot(name, width, height):
    """The screen, when `wm size` has made it another. Android 8 shows that
    shrunk in the middle of the emulator's own screen."""
    image = shot(name)
    if image.size == (width, height):
        return image
    scale = min(image.width / width, image.height / height)
    left, top = (image.width - width * scale) / 2, (image.height - height * scale) / 2
    return image.crop((round(left), round(top), round(image.width - left), round(image.height - top))).resize((width, height), Image.NEAREST)


def moved(a, b):
    """Whether anything below Android's clock differs, a cursor on the first
    line of music too, which `changed` leaves out."""
    page = (0, a.height // 15, a.width, a.height)
    difference = ImageChops.difference(a.crop(page), b.crop(page)).convert("L")
    return sum(difference.histogram()[32:]) > 0


def tablets():
    """The sizes of 10.1 and 13 inch tablets, upright and turned."""
    for inches, width, height in (("10", 1600, 2560), ("13", 2048, 2732)):
        # Two pixels for each logical one, as such tablets have.
        shell("wm density 320")
        shell(f"wm size {width}x{height}")
        # A new size and a turn at once, which no tablet has, can leave
        # Android 8 showing only the part of the window that both have.
        time.sleep(4)
        for way, rotation, size in (("upright", 0, (width, height)), ("turned", 1, (height, width))):
            # Turned as in the hand: Android 8 loses touches on a screen that
            # is only given the other shape.
            shell(f"settings put system user_rotation {rotation}")
            time.sleep(4)
            name = f"7-tablet-{inches}-{way}"
            page = tablet_shot(name, *size)
            expect(f"fills a {inches} inch tablet, {way}", running() and page_part(page) > 0.4)
            # Scroll is beside Play, which is in the corner.
            corner = [(x, y) for y in range(page.height - 1, 0, -8) for x in (page.width - 3,) if all(abs(a - b) < 4 for a, b in zip(page.getpixel((x, y)), BAR))]
            expect("the buttons are in the corner", corner)
            if corner:
                # As many as have room there, 60 wide.
                buttons = 17 if (page.width - 120) // 112 >= 16 else 14
                step = min((page.width - 120) / (buttons - 1), 180)
                scroll = (page.width - 60 - step, corner[0][1] - 60)
                tap(*scroll, 3)
                first = tablet_shot(f"{name}-scrolls", *size)
                time.sleep(1)
                expect("scrolls by itself there", moved(first, tablet_shot("now", *size)))
                # A processor draws all of these pixels here, and takes its time.
                tap(*scroll, 4)
                expect("and stops", not moved(tablet_shot("now", *size), tablet_shot("now", *size)))
                # The pencil is the fourth, and Undo the fifth. The strip of
                # frets is the line above: Delete, 0, 1 and on.
                row = corner[0][1]
                # A camera can cover the left end of a turned screen.
                left = next(x for x in range(page.width) if all(abs(a - b) < 4 for a, b in zip(page.getpixel((x, row)), BAR)))
                step = min((page.width - left - 120) / (buttons - 1), 180)
                pencil, undo = ((left + 60 + n * step, row - 60) for n in (3, 4))
                tap(*pencil)
                tap(page.width / 2, page.height / 2)
                # Without Android's clock.
                above = (0, page.height // 15, page.width, page.height * 7 // 10)
                before = tablet_shot("now", *size).crop(above)
                tap(left + 60 + 8 * 120, row - 180)
                written = tablet_shot(f"{name}-edits", *size).crop(above)
                expect("writes a note there", ImageChops.difference(before, written).getbbox())
                tap(*undo)
                undone = tablet_shot("now", *size).crop(above)
                expect("and takes it back", not ImageChops.difference(before, undone).getbbox())
                tap(*pencil)
    shell("settings put system user_rotation 0")
    shell("wm size reset")
    shell("wm density reset")
    time.sleep(4)


def coming_back():
    """Leaving and coming back, also after Android has ended the app."""
    screen = shot("now")
    shell(f"input swipe {screen.width // 2} {screen.height * 6 // 10} {screen.width // 2} {screen.height * 4 // 10} 300")
    time.sleep(2)
    left = shot("9-left")
    shell("input keyevent BACK")
    time.sleep(2)
    start()
    time.sleep(4)
    expect("is where it was after leaving with Back", changed(left, shot("9-back")) < 0.01)
    shell("input keyevent HOME")
    time.sleep(3)
    # As Android does when it needs the memory.
    shell(f"kill -9 $(pidof {APP})")
    time.sleep(1)
    expect("Android can end it in the background", not running())
    start()
    time.sleep(6)
    expect("is where it was after Android ended it", changed(left, shot("9-killed")) < 0.01)

    # The picked file is the first of the list. The one after it was handed
    # over, and is gone since.
    shell(f"rm {DOWNLOADS}/long-song.gp")
    push("files")
    files = shot("9-files")
    adb("logcat", "-c")
    tap(files.width / 2, bar(files)[0] + (8 + 1.5 * LINE) * density())
    expect("a recent file opens although it is gone", logged(r"opened (long-song.gp|the file): 1 tracks, 32 bars"))
    push("files")
    adb("logcat", "-c")
    tap(files.width / 2, bar(files)[0] + (8 + 1.5 * LINE) * density())
    expect("a picked file opens again from its place", logged("opened band.mid"))


def pick(name):
    """Pick a file in Android's picker, wherever the picker opened."""
    wanted = f'text="{name}'
    if press(wanted):
        return True
    press('content-desc="Show roots"')
    press('text="Downloads"')
    # In the picker for folders it is a folder of the phone's storage.
    press('text="Download"')
    seen = None
    while not press(wanted):
        # What `press` has just looked at. It stays the same at the list's end.
        listed = shell("cat /sdcard/ui.xml")
        if listed == seen:
            return False
        seen = listed
        shell("input swipe 500 1600 500 600 300")
        time.sleep(2)
    return True


def write_a_note(fret):
    """With the pencil, on the song that is open."""
    push("edit")
    page = shot("now")
    tap(page.width / 2, page.height / 2)
    # Delete is the first of the strip, and 0 the second.
    tap((fret + 1.5) * LINE * density(), bottom - 1.5 * LINE * density())
    # Without it only what is saved is left to do.
    push("edit")


def save_as(which, shows):
    """Choose one of the two formats that are offered; the picker comes."""
    push("files")
    files = shot("now")
    # The last line of the sheet: a file to open, and saving.
    last = bar(files)[1] - (1.5 * LINE + 8) * density()
    tap(files.width * 3 / 4, last, 4)
    offered = shot(shows)
    expect("says what the format can't hold", bar(offered) and changed(files, offered) > 0.02)
    tap(files.width * (1 + 2 * which) / 4, last, 5)


def put_in_downloads(shows):
    # Android 8's keyboard comes for the name, with a hint that takes the first
    # touch. Back puts them away, and without them it would close the picker.
    if "mInputShown=true" in shell("dumpsys input_method"):
        shell("input keyevent BACK")
        time.sleep(2)
    # Android 8's list of places stays open over the button when the place it
    # already shows is chosen.
    shell("uiautomator dump /sdcard/ui.xml")
    if 'text="Downloads"' not in shell("cat /sdcard/ui.xml"):
        press('content-desc="Show roots"')
        press('text="Downloads"')
    shot(shows)
    adb("logcat", "-c")
    expect("Android's picker has a button to save", press(r'(?i)text="save"'))


def saved(name, start):
    """Whether there is such a file now, with what one begins with."""
    copy = out / "saved"
    copy.unlink(missing_ok=True)
    adb("pull", f"{DOWNLOADS}/{name}", str(copy))
    right = copy.exists() and copy.read_bytes().startswith(start)
    copy.unlink(missing_ok=True)
    return right


def saving():
    """Changes stay when Android ends the app, and are saved with its picker."""
    expect("opens a song to change", hand_over("band.mid"))
    time.sleep(2)
    write_a_note(2)
    # In front, and without a word.
    shell(f"kill -9 $(pidof {APP})")
    time.sleep(2)
    adb("logcat", "-c")
    start()
    expect("a change is there after the app was ended", logged("opened band.mid: .*, with changes"))
    time.sleep(3)
    save_as(0, "10-save")
    put_in_downloads("10-save-picker")
    # There is a band.mid already.
    expect("saves the song", logged(r"saved band \(1\).mid") and saved("band (1).mid", b"MThd"))
    time.sleep(2)
    shot("10-saved")

    write_a_note(3)
    save_as(1, "10-save-again")
    # Android may need the memory while its picker is in front.
    shell(f"kill -9 $(pidof {APP})")
    put_in_downloads("10-save-ended")
    expect("saves it although the app was ended", logged(r"saved band \(1\).gp") and saved("band (1).gp", b"PK"))
    time.sleep(3)
    shot("10-saved-again")


def install(path):
    said = adb("install", "-r", path, timeout=180)
    expect(f"installs {Path(path).name}", "Success" in said)
    if "Success" not in said:
        print(said)


def number():
    """Android's number for the version that is installed."""
    return int(re.search(r"versionCode=(\d+)", shell(f"dumpsys package {APP}"))[1])


def updating():
    """An update over the app as someone left it: with songs, and with work
    that is in no file."""
    older = number()
    expect("opens a song that is then forgotten", hand_over("long-song.gp"))
    expect("opens a song to change", hand_over("band.mid"))
    time.sleep(2)
    write_a_note(2)
    left = shot("11-before-update")
    # The app is in front: the update ends it.
    install(apk)
    # The same when the first release, which has none before it, is tried over
    # itself: check_apk.py is what wants a higher one.
    expect(f"Android's number doesn't fall ({older} to {number()})", number() >= older)
    shell(f"rm {DOWNLOADS}/long-song.gp")
    adb("logcat", "-c")
    start()
    expect("the work that is in no file is still there", logged("opened band.mid: .*, with changes", 90))
    time.sleep(4)
    expect("the page is as it was left", changed(left, shot("11-after-update")) < 0.01)
    push("files")
    files = shot("11-files")
    adb("logcat", "-c")
    tap(files.width / 2, bar(files)[0] + (8 + 1.5 * LINE) * density())
    expect("a song whose file is gone still opens", logged(r"opened (long-song.gp|the file): 1 tracks, 32 bars"))


def everything():
    """All that the app does."""
    for song in SONGS:
        expect(f"opens {song.name} from another app", hand_over(song.name))
    time.sleep(2)
    before = shot("2-opened")
    expect("shows the page", page_part(before) > 0.4)

    width, height = before.size
    for _ in range(2):
        shell(f"input swipe {width // 2} {height * 7 // 10} {width // 2} {height * 3 // 10} 300")
    time.sleep(2)
    scrolled = shot("3-scrolled")
    expect("scrolls", changed(before, scrolled) > 0.02 and page_part(scrolled) > 0.4)

    if pinch():
        time.sleep(3)
        zoomed = shot("4-pinched")
        expect("two fingers are not a tap", cursor(zoomed) is None)
        expect("zooms with a pinch", changed(scrolled, zoomed) > 0.02 and page_part(zoomed) > 0.4)
    else:
        print("skip  zooms with a pinch: this image has no touch screen for two fingers")

    buttons()
    # Before anything has sounded.
    scrolling()
    eink()
    editing()
    screen()
    playing()

    shell("settings put system accelerometer_rotation 0")
    shell("settings put system user_rotation 1")
    time.sleep(4)
    turned = shot("7-turned")
    expect("fills the screen when turned", running() and turned.width > turned.height and page_part(turned) > 0.4)
    shell("settings put system user_rotation 0")
    time.sleep(3)
    tablets()

    adb("logcat", "-c")
    push("files")
    files = shot("8-files")
    # The last line of the sheet opens the picker.
    tap(files.width / 2, bar(files)[1] - (1.5 * LINE + 8) * density(), 6)
    shot("8-picker")
    expect("opens a file from the picker", pick("band.mid") and logged("opened band.mid"))
    time.sleep(2)
    shot("8-picked")

    coming_back()
    expect("opens files after leaving with Back", hand_over("oxiguitar-test-song.gp5"))
    saving()


def main():
    out.mkdir(parents=True, exist_ok=True)
    adb("root")
    adb("wait-for-device")
    print("Android", shell("getprop ro.build.version.release").strip(), "page size", shell("getconf PAGE_SIZE").strip(), "for", shell("getprop ro.product.cpu.abilist").strip())
    install(asked.update_from or apk)
    adb("logcat", "-G", "16M")
    for song in SONGS:
        adb("push", str(song), f"{DOWNLOADS}/{song.name}")

    start()
    time.sleep(5)
    expect("starts", running())
    shot("1-start")
    if asked.update_from:
        updating()
    else:
        everything()

    (out / "now.png").unlink(missing_ok=True)
    # The last song is still being drawn, and a crash takes a moment to be
    # written down.
    time.sleep(3)
    alive = running()
    log = adb("logcat", "-d")
    (out / "logcat.txt").write_text(log)
    wrong = [line for line in log.splitlines() if re.search(r"panicked|FATAL EXCEPTION|Fatal signal|ended:", line)]
    expect("nothing crashed", alive and not wrong)
    print("\n".join(wrong[:20]))
    print(f"{len(failures)} failed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
