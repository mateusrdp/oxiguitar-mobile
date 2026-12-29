# Editing

Made for small changes before a show. For more than that there is OxiGuitar on the desktop.

![The editor on a tablet: the caret on a chord, with the tools and the frets under the page](images/editor.png)

![pencil](images/icons/pencil.svg) turns editing on and off. Without it nothing can change a song. It doesn't work while the song plays or scrolls.

## Notes

Tap a string at a beat to put the caret there. Then tap a number in the strip at the bottom to write that fret, and you hear it. The caret stays, so for a chord you go on with the next string. The strip scrolls to the higher frets. On a drum track its numbers are those of the kit's drums and cymbals.

| | |
| --- | --- |
| ![delete](images/icons/delete.svg) | Deletes the note, or a rest with its time |
| ![undo](images/icons/undo.svg) ![redo](images/icons/redo.svg) | Undo and redo |
| ![left](images/icons/left.svg) ![right](images/icons/right.svg) | The beat before and the next. After the last bar, the right one adds a bar |
| ![up](images/icons/up.svg) ![down](images/icons/down.svg) | The string above and below |

## Rhythm and effects

A tablet shows these at once. On a phone, the button at the end of the strip opens them in a row that scrolls.

| | |
| --- | --- |
| ![longer](images/icons/longer.svg) ![shorter](images/icons/shorter.svg) | A longer and a shorter note |
| ![dot](images/icons/dot.svg) ![triplet](images/icons/triplet.svg) | A dot, and a triplet |
| ![rest](images/icons/rest.svg) ![tie](images/icons/tie.svg) | A rest, and a tie |
| ![hammer](images/icons/hammer.svg) | Hammer-on or pull-off |
| ![slide](images/icons/slide.svg) | Slide |
| ![bend](images/icons/bend.svg) | Bend: a tone, then a semitone, then none |
| ![mute](images/icons/mute.svg) | Palm mute |

## Many beats at once

| | |
| --- | --- |
| ![select](images/icons/select.svg) | Selects the bar, with two ends to drag |
| ![cut](images/icons/cut.svg) ![copy](images/icons/copy.svg) ![paste](images/icons/paste.svg) | Cut, copy and paste, also into another song |

Rhythm, effects and Delete then go for everything that is selected.

## Into a note or a message

| | |
| --- | --- |
| ![copy-musicxml](images/icons/copy-musicxml.svg) | Copies the bars as MusicXML |
| ![copy-alphatex](images/icons/copy-alphatex.svg) | Copies the bars as alphaTex |

This is one button with a list, which opens over it. Pick one of the two, and the bars of what is selected, or the caret's bar, are copied. The button then shows the one you picked last, which has a tick in the list. Pick it again to copy again.

- **MusicXML** is for a note in [Obsidian](https://github.com/mateusrdp/oxiguitar-obsidian). Paste it on an empty line, and with the OxiGuitar plugin there the note shows those bars. There is nothing to type around it.
- **[alphaTex](https://alphatab.net/docs/alphatex/introduction)** is shorter, and people can read it. Paste it anywhere. In an `alphatex` code block in Obsidian it shows as a score too.

The bars are then on Android's clipboard. The app says which ones, and what in them the text can't hold: MusicXML has no palm mutes, for one, and alphaTex no colours for bars.

## Saving

Your changes are kept in the app as you make them, even when the battery dies. A pencil in the list of songs marks those that are in no file yet.

| | |
| --- | --- |
| ![save](images/icons/save.svg) | Saves to a file. On a phone it is under the list of songs |
| ![revert](images/icons/revert.svg) | Back to the song as its file is, under the list of songs. You can undo that |

If the file's format can't hold something, the app says what before you save, and offers Guitar Pro 7's format (`.gp`) when that holds more. Guitar Pro 3, 4 and 6 files can only be saved as `.gp`.

If you use OxiGuitar on the desktop, a song may have a second file beside it that ends in `.oxg`. The app doesn't see that one and leaves it as it is. After you added or removed bars here, what it holds may be at other bars there.
