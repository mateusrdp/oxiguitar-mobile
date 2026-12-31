# Changelog

## [Unreleased]

## [1.2.0] - 2026-12-31

### Changed

- Bars copied as MusicXML are the MusicXML alone, as alphaTex is: paste them into a `musicxml` code block that you write yourself.

### Fixed

- **Guitars and basses from MuseScore no longer show one or two octaves up the neck.** The app has the MusicXML plugin's 1.2.0.

## [1.1.0] - 2026-12-30

### Added

- alphaTex files (`.atex`, `.alphatex`) open and are saved, through the desktop's own plugin. alphaTex is the text format of [alphaTab](https://alphatab.net), by Daniel Kuschny and contributors.
- MusicXML files (`.musicxml`, `.xml`), also compressed (`.mxl`), open and are saved, through the desktop's own plugin.
- A combobox beside the buttons for editing copies the selected bars as text to Android's clipboard: as MusicXML, which shows as those bars once it is pasted into an [Obsidian](https://github.com/mateusrdp/oxiguitar-obsidian) note, or as alphaTex, to paste into a note or a message. Its icon tells which of the two was picked last. The app then says which bars it copied and what in them the text can't hold.

### Security

- zbus 5.19.2 and zvariant 5.15.2 (RUSTSEC-2026-0724, RUSTSEC-2026-0740, RUSTSEC-2026-0741) and field-offset 0.3.8, whose earlier version was withdrawn. zbus and zvariant are only in the desktop window that developers try the app in, never in the APK.

## [1.0.0] - 2026-12-26

### Added

- The viewer: opens Guitar Pro 3 to 8 and MIDI files from the file picker or another app, scrolls, and zooms with a pinch.
- Choosing the track to see, sheets of paper or one long page, and a dark page. The buttons are icons in one bar, which can be put away, with a second one for the screen or for practice.
- A list of the last eight songs, which open where they were left even when their file is gone. Coming back to the app shows the same song at the same place, also after Android has ended it.
- The player: play and pause, a tap on the page to move, and a cursor on the beat that is heard. It plays with nothing added: the sound set TimGM6mb, by Tim Brechbill and David Bolton (GPL, version 2), comes with the app.
- For practice, in a second bar that comes and goes: a loop with ends to drag, a count-in, a metronome, and the speed from 25 to 200 %.
- Sound sets of the user's own: SoundFont files and folders with SFZ instruments, picked for acoustic guitars, electric guitars, basses, drums or everything else.
- The sound stops for a call, for another player, when headphones are unplugged, and when the app is left or the screen is turned off.
- Scrolling by itself: the page follows the song as while it plays, but silently, so a backing track in another app goes on. The page now turns before the last line in sight, so the next one can be read ahead.
- Several tracks on the page at once: the mark beside a name in the list of tracks adds it or takes it away, and each song keeps its choice.
- A mode for eInk screens, in colour or in black on white: the page turns by a screenful instead of scrolling, the line of music that plays is marked, and nothing is drawn until something changes.
- Made for tablets on a music stand: music about as large as in print, larger buttons with all that fit in one bar, and lists no wider than they need to be.
- Editing, with a pencil: a tap puts the caret on a string and a beat, with undo and redo, and one press on a strip of frets writes a note there and plays it; note values, dots, triplets, rests and ties, and arrows that also add bars at the end; cut, copy and paste of what lies between two ends to drag; hammer-ons and pull-offs, slides, bends and palm mutes. With the pencil off nothing can change a song.
- Saving, with Android's picker: first the app says what the format can't hold, and offers Guitar Pro 7's when another holds less. Until then changes are kept in the app, also when Android ends it or a save fails.
- The screen stays on while a song is open, playing or not, with a button to switch that off.
- A signed APK for 64-bit ARM on every release, `oxiguitar-VERSION-arm64-v8a.apk`, which installs over the one before.
- A manual: installing by hand and with Obtainium, on devices that refuse apps from developers who aren't registered with Google too, then reading, editing and adding sounds.
