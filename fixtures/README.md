# Test files

- `oxiguitar-test-song.*`: OxiGuitar's own test song in each Guitar Pro format,
  from its repository (`fixtures/gp`), and the MIDI file plugin's test file.
  The `.atex` is the `.gp`, saved by the alphaTex plugin, and the `.musicxml`
  and the `.mxl` are it saved by the MusicXML plugin.
- `long-song.gp`: OxiGuitar's `fixtures/reference/page-breaks.gp`, several
  screens tall, to scroll.
- `band.mid`: a guitar, a bass and drums, written by `make-band.py`.
- `kept.work`: a song with changes as the first version with the editor kept it.
  It stays as it is: `app/src/work.rs` tests that updates still open it.

All of them were written for OxiGuitar's tests. No transcription of anyone
else's music goes in here.
