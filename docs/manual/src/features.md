# Features and their tests

Every feature of this repository and the tests that check it.
`python3 scripts/test-all.py` runs them and checks that every row names a
test that exists. A new feature or plugin comes with its tests and a row
here, in the same pull request. How the Tests column is written, and what
goes into `tests/suite.json`, is on the Testing page of OxiGuitar's manual
(docs/manual/src/testing.md in the OxiGuitar repository).

What only a phone has (the file picker, two fingers, turning the phone) is
tried on emulators in CI, by `scripts/try-on-emulator.py`. It presses every
button there too.

| Feature | Tests |
| --- | --- |
| Opens Guitar Pro 3 to 8 files (.gp3, .gp4, .gp5, .gpx, .gp), through the desktop's own plugins | `opens_guitar_pro_3`, `opens_guitar_pro_4`, `opens_guitar_pro_5`, `opens_guitar_pro_6`, `opens_guitar_pro_7_and_8`, `every_corpus_file_opens_is_saved_and_plays` |
| Opens MIDI files (.mid, .midi, .kar, .rmi) | `opens_midi_files` |
| Opens alphaTex files (.atex, .alphatex) | `opens_alphatex` |
| Opens MusicXML files, plain and compressed (.musicxml, .xml, .mxl) | `opens_musicxml`, `opens_compressed_musicxml` |
| Opens a file whatever another app called it, and says why when it can't | `a_file_with_the_wrong_name_still_opens`, `says_why_a_file_does_not_open` |
| Opens a file from the file picker or another app, also before the app has started | `a_file_given_before_the_window_waits_for_it` |
| The page as wide as the screen, drawn in tiles around what is in sight | `a_page_is_engraved_and_its_tiles_drawn`, `only_the_newest_request_counts`, `visible_tiles_centre_first_and_skip_gaps` |
| On a tablet the music is about as large as in print and every button that has room is in one bar, upright or turned | `a_tablet_has_music_and_buttons_for_arms_length` |
| Pinch to zoom: the bars flow again at the new size, at the same place in the song | `a_pinch_zooms_and_is_not_a_tap`, `a_new_layout_keeps_the_place_in_the_song`, `the_top_of_the_song_stays_the_top` |
| One track, or several at once, chosen from a list: tablature where the track has one, else the staff. A song keeps its choice | `several_tracks_are_shown_at_once_and_remembered`, `a_page_shows_its_tracks_on_paper_or_on_one_long_sheet`, `every_layout_and_track_keeps_the_place_in_the_song`, `a_track_without_a_name_goes_by_its_number` |
| Two layouts: one long page as wide as the screen, or sheets of paper | `a_page_shows_its_tracks_on_paper_or_on_one_long_sheet`, `every_layout_and_track_keeps_the_place_in_the_song`, `the_place_counts_the_sheets_above` |
| A dark page | `a_page_is_engraved_and_its_tiles_drawn`, `the_dark_page_and_the_layout_stay_for_the_next_time` |
| The screen stays on while a song is open, playing or not, unless that is switched off; it always does while a song plays | `the_screen_stays_on_with_a_song_unless_it_is_switched_off` |
| A mode for eInk screens, in colour or in black on white, dark or light. Nothing moves by itself: a drag turns the page when the finger lifts, keeping one line, and a pinch zooms once. A new page appears whole, in one change. Android's own signs stay readable on the light page | `an_eink_page_turns_at_once_when_the_finger_lifts`, `an_eink_page_zooms_once_the_fingers_lift`, `a_page_turned_by_hand_keeps_one_line`, `the_eink_mode_goes_off_again_and_is_remembered` |
| In black on white, colours of the file's own are left out and grey is only at the edges of what is drawn | `a_monochrome_page_has_no_colour_but_the_edges_grey` |
| While a song plays or scrolls on an eInk screen, the line of music is marked; the app wakes up once for each line and draws nothing between them | `an_eink_page_follows_the_song_line_by_line_and_sleeps_between`, `says_when_the_next_line_of_music_comes` |
| The layout, the zoom, the dark page, the eInk mode and whether the screen stays on are remembered | `the_look_of_the_page_is_remembered`, `the_dark_page_and_the_layout_stay_for_the_next_time`, `a_damaged_settings_file_is_left_alone` |
| Every button, row of buttons and list can be put away; Back closes a list | `everything_over_the_page_can_be_put_away` |
| The last eight songs in a list, by title, each opening where it was left: as its file now is or, when that is gone, from the app's own copy | `recent_songs_open_from_their_copies_where_they_were_left`, `a_recent_file_is_read_again_or_opens_from_its_copy`, `a_file_is_known_by_its_address_or_by_what_is_in_it`, `only_a_few_songs_are_remembered`, `a_song_without_a_title_goes_by_its_file`, `songs_with_one_title_go_by_their_files` |
| Plays with nothing added: every instrument and the drums, with the MIDI plugin and a sound set the app comes with | `plays_every_track_with_the_sounds_the_app_comes_with`, `a_song_is_made_ready_once_and_the_output_opens_for_it` |
| Play and pause from one button. The cursor follows the audio clock: it shows the beat that is heard | `plays_from_the_beat_that_was_tapped_and_pauses_where_it_is`, `the_line_moves_with_the_time_between_columns`, `the_beat_heard_is_boxed_across_its_system`, `the_song_ends_and_plays_again_from_its_start` |
| A tap on the page moves there, playing or not | `plays_from_the_beat_that_was_tapped_and_pauses_where_it_is`, `the_cursor_waits_for_the_sound_after_a_jump` |
| Scrolls by itself, from one button that is also its pause: as while it plays, with the song's tempos and repeats, the loop, the speed and the count-in, but without a sound. Nothing of the player is loaded and other apps' sound goes on | `scrolls_by_itself_without_a_sound`, `scrolls_through_repeats_and_tempos_and_ends`, `scrolling_pauses_in_the_pass_of_a_repeat_it_was_in`, `scrolling_counts_in_and_takes_the_speed_and_the_loop` |
| Playing and scrolling go on from each other's place, one at a time | `playing_and_scrolling_take_over_from_each_other` |
| The page turns with the music, with the next line in sight, unless the user looks elsewhere | `the_page_turns_with_the_music_unless_the_user_looks_elsewhere`, `the_page_turns_only_near_an_edge` |
| Loop: the cursor's line of music, or the one at the top of the page, with two ends to drag | `a_loop_starts_as_a_line_and_its_ends_can_be_dragged` |
| Speed from 25 to 200 %, in steps of 5; a tap on the number is back to 100 | `plays_slower_and_faster` |
| Count-in and metronome | `counts_in_and_clicks_with_the_music` |
| Sound sets the user adds, a SoundFont file or a folder with SFZ instruments, each picked for acoustic or electric guitars, basses, drums or the rest, and removed again | `sets_are_added_listed_and_removed`, `a_set_is_picked_for_a_kind_of_instrument`, `a_sound_set_is_added_picked_and_removed_while_a_song_plays`, `plays_an_sfz_instrument_where_it_is_picked` |
| Sounds too big for the device's memory are taken back at the next start | `sounds_that_ended_the_app_are_not_loaded_again` |
| The output is open only while something sounds, and stops when the app is left or the screen is turned off | `the_output_closes_once_the_last_notes_have_rung_out`, `leaving_or_opening_another_song_stops_the_sound` |
| A call, another player and unplugged headphones stop the sound; it isn't started again by itself | `sounds_only_while_the_system_lets_it` |
| Headphones that are plugged in take the sound over | `the_sound_goes_on_through_another_output` |
| Coming back, also after the system ended the app, shows the same song, tracks and place | `coming_back_shows_the_same_song_at_the_same_place`, `a_song_that_never_came_back_is_not_tried_at_every_start` |
| Editing, with the pencil: a tap puts the caret on a string and a beat, of whichever voice is there, and playing goes on from it. With the pencil off a tap changes nothing, and the other buttons stay where they are | `only_with_the_pencil_a_tap_puts_a_caret_on_a_string_and_a_beat`, `a_tap_finds_the_beat_and_the_string_in_every_voice`, `the_caret_starts_at_the_beat_that_sounds`, `the_pencil_starts_at_what_is_seen_and_leaves_the_other_buttons_where_they_are` |
| Undo and redo, without a limit, also after the pencil was put down | `a_change_is_undone_and_redone_and_only_its_line_is_drawn_again` |
| Nothing is changed while a song plays or scrolls | `nothing_is_changed_while_the_song_goes_on` |
| A change draws only what it changed; on an eInk screen it is one new picture | `a_changed_note_leaves_the_rest_of_the_page_as_it_was`, `a_changed_page_is_drawn_as_a_new_one_would_be`, `on_an_eink_screen_a_change_is_one_new_picture` |
| One press on a strip of frets writes a note on the caret's string; the caret stays, so a chord is a few presses. On a drum track the strip has the numbers of the kit's elements | `one_press_writes_a_fret_and_plays_it_and_a_few_make_a_chord`, `the_strip_offers_what_the_caret_can_take` |
| A note that is written is heard, with the others of its beat and at the tempo of its place, but not while the system lets the app make no sound | `one_press_writes_a_fret_and_plays_it_and_a_few_make_a_chord`, `notes_written_faster_than_the_sound_gets_ready_are_heard`, `a_beat_alone_has_the_tempo_of_its_place`, `a_note_is_written_in_silence_during_a_call` |
| An edited song keeps its instruments: only its notes are made ready again | `an_edited_song_keeps_its_instruments`, `a_changed_song_keeps_its_instruments_and_the_output` |
| The strip scrolls, by the finger or on an eInk screen by as many as are seen, and can be put away | `the_strip_scrolls_and_can_be_put_away` |
| Rhythm: a longer or shorter note, a dot, a triplet, a rest, a tie, and deleting a note or a rest | `rhythm_is_changed_at_the_caret`, `what_is_deleted_depends_on_where_the_caret_is` |
| Arrows move the caret by beats and by strings, which are too close together for a thumb, and add bars after the last | `arrows_go_on_and_add_bars_at_the_end` |
| A tablet shows every tool at once, upright or turned; a phone opens a row of them, which scrolls | `a_tablet_shows_every_tool_at_once_and_a_phone_opens_a_row` |
| What is being edited stays in sight, however the page changes | `what_is_edited_stays_in_sight` |
| Selecting beats: the caret's bar, or the bars of the loop, with two ends to drag to any beat, also over many bars. Rhythm, a rest and Delete then go for all of them | `beats_are_selected_with_two_ends_to_drag`, `a_tool_goes_for_all_that_is_selected` |
| Cut, copy and paste, of what is selected or of the caret's beat, also into another song | `cut_copy_and_paste_beats`, `what_was_copied_can_be_pasted_into_another_song` |
| The bars of what is selected, or the caret's, go to the system's clipboard as MusicXML or alphaTex, by the desktop's own plugins, for a note or a message; the app says what was copied | `bars_are_copied_as_text_for_another_app`, `copies_bars_as_alphatex`, `copies_bars_as_musicxml` |
| Which of the two is a combobox: its list opens at the button, whole, on every screen, and what is picked is remembered | `the_languages_drop_from_their_button`, `bars_are_copied_as_text_for_another_app` |
| Effects: hammer-on or pull-off, a slide, a bend by a tone or a semitone, and palm mute, on the caret's note or on all that is selected. A bend and a palm mute are heard at once | `effects_go_on_the_note_and_off_again` |
| Work is kept in the app's own folder after every change, and is there again after Android ended the app, after another song and after an update of the app. A pencil in the list marks the songs with changes that are in no file; they stay in the list however many are opened later | `changes_are_kept_as_they_are_made_and_are_there_at_the_next_start`, `a_song_as_its_file_again_is_not_kept`, `a_song_with_changes_stays_whatever_becomes_of_its_file`, `a_kept_song_is_whole_and_the_newest`, `a_song_kept_before_an_update_still_opens` |
| Says so when work can't be kept, as on a full disk | `a_change_that_cannot_be_kept_is_said` |
| Saving to a file with Android's picker, also when Android ends the app meanwhile. The work goes only once the file is written and read back; a save that fails loses nothing | `a_song_its_format_holds_is_saved_without_a_question`, `a_song_saved_after_the_app_was_ended_is_saved`, `a_change_made_while_a_song_is_saved_stays`, `a_saved_song_is_its_new_file` |
| Before saving, says what the format can't hold and what was left out when the file was opened, and offers Guitar Pro 7's format as well, or alone where the app can't write the song's own (Guitar Pro 3, 4 and 6) | `what_a_format_cannot_hold_is_said_first`, `a_song_is_offered_in_the_formats_that_hold_it`, `every_corpus_file_opens_is_saved_and_plays` |
| Back to the song as its file is, which can be undone | `a_song_as_its_file_again_is_not_kept` |
| Every release is an APK signed with the release key, with a number for Android that always rises, so each one installs over the one before. Pull requests only ever have a debug key | `stage:release scripts` |
| An update keeps the songs, also those whose file is gone, and the work that is in no file. The APK for ARM is updated so on Android 11 and 16 in CI and again, signed, before a release | `a_song_kept_before_an_update_still_opens`, `coming_back_shows_the_same_song_at_the_same_place` |
| An APK goes out only when it asks for no permission, has nothing of Google's, is built for 16 KB pages, and is the version, the processor and the app that it says | `stage:release scripts` |
| A release goes out only with the certificate whose fingerprint is in the repository and in the manual | `stage:release scripts` |
| The manual names the buttons by the app's own icons | `stage:manual icons` |
