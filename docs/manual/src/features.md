# Features and their tests

Every feature of this repository and the tests that check it.
`python3 scripts/test-all.py` runs them and checks that every row names a
test that exists. A new feature or plugin comes with its tests and a row
here, in the same pull request. How the Tests column is written, and what
goes into `tests/suite.json`, is on the Testing page of OxiGuitar's manual
(docs/manual/src/testing.md in the OxiGuitar repository).

What only a phone has (the file picker, two fingers, turning the phone) is
tried on emulators in CI, by `scripts/try-on-emulator.py`.

| Feature | Tests |
| --- | --- |
| Opens Guitar Pro 3 to 8 files (.gp3, .gp4, .gp5, .gpx, .gp), through the desktop's own plugins | `opens_guitar_pro_3`, `opens_guitar_pro_4`, `opens_guitar_pro_5`, `opens_guitar_pro_6`, `opens_guitar_pro_7_and_8`, `every_corpus_file_opens` |
| Opens MIDI files (.mid, .midi, .kar, .rmi) | `opens_midi_files` |
| Opens a file whatever another app called it, and says why when it can't | `a_file_with_the_wrong_name_still_opens`, `says_why_a_file_does_not_open` |
| Opens a file from the file picker or another app, also before the app has started | `a_file_given_before_the_window_waits_for_it` |
| Shows the song's title, or the file's name | `a_song_without_a_title_goes_by_its_file` |
| The page as wide as the screen, drawn in tiles around what is in sight | `a_page_is_engraved_and_its_tiles_drawn`, `only_the_newest_request_counts`, `visible_tiles_centre_first_and_skip_gaps` |
| Pinch to zoom: the bars flow again at the new size, at the same place in the song | `a_new_zoom_keeps_the_place_in_the_song` |
