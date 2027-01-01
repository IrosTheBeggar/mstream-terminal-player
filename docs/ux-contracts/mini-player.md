# Mini player

| | |
|---|---|
| **Design of record** | The GUI's own parts, reused whole: the bar's card — its cover and its words — its gold seek line and its prev · play · next frames (the "Player bar options" canvas, A′ and I; `src/gui/bar.rs`), in the space the screens leave when the window is under their 100×24. Requested 2026-09-27 in place of the one dim line the GUI drew there; the song's words and the seek line asked for the same day. |
| **Server API** | None. The cover is the one the bar already fetched for the playing track. |
| **Already in this repo** | The card cover's two draw paths (pixels, the ▀-mosaic), its empty slot frame, the card's words (`bar_now`, the key and tempo facts, the stars), the seek line (`seek_line`, `Act::Seek`, the pointer's preview), the tall frames and their acts, `play_glyphs`; the keys Space, `p`, `n`, `-` `+`, which already worked in a small window. |
| **Status** | Implemented 2026-09-27, this document and the code in one commit. |

## Intent

A terminal pane squeezed beside other work still plays music you can
see and steer: the cover of what is playing, what it is, where it has
got to, and the three controls you reach for most, until there is room
for the whole player again.

## Entry points

1. The window, or the terminal's pane, shrinks below 100 columns or 24
   rows. There is no key: the size decides.

## States & flows

- **Room for the cover**: the cover, the song's words, the seek line, the
  three frames, and the line.
- **Room for the frames only**: as many of the song's words and the seek
  line as fit, the frames and the line.
- **Too small for the frames**: the line alone, as the GUI drew before.
- **Nothing playing, or its cover not yet decoded**: the empty slot frame
  where the cover will stand; with nothing playing, the card's dim
  "(nothing playing)" where the song's words would be, and no seek line.
- **The window grows past 100×24**: the screen it left returns as it was —
  the same screen, room, list and cursor, any open modal still open.

## Behavior contract

1. **Below the screens' size, the mini player is the whole window**: no top
   bar, nav, queue panel, bar, note line, footer, modal or tooltip. At or
   above it, nothing about the screens changes. A modal left open waits
   with its screen, undrawn, and leaves nothing here inert: the transport
   and the seek line light under the pointer as ever (2026-12-10). No
   screen is drawn behind it, so none asks for frames: with the Visualizer
   tab left up the player idles as it does anywhere else (2026-12-22).
2. **The cover** is the playing track's, drawn the card's way — real pixels
   where the terminal draws them, the ▀-mosaic elsewhere — square in cells
   (twice as wide as tall). Before it is decoded, or with nothing playing,
   the empty slot frame holds its place.
3. **The transport** is the bar's: prev, play/pause, next in the bar's
   frames — play in the thick gold one, `▮▮` while playing and `▸` while
   paused and with nothing playing — each a click on the bar's own act, lit
   under the pointer.
4. **The seek line** is the bar's, sitting on top of the frames as the
   bar's sits on top of its own: the elapsed time, the gold cells, the
   total, as wide as the song's words' span. A click on a cell seeks
   there; under the pointer, the cell brightens and the elapsed slot
   shows the time it would land on. With nothing playing there is none.
   Nothing but the seek line and the frames acts on a click.
5. **The song's words** are the bar card's, a line each, above the
   frames: the title (bold), the artist, the album and the year, the
   file's spec, and the stars with the key and the tempo. A line with
   nothing to say is left out. Each is centred in its span and cut with
   the kit's mark where it is too long — never wrapped.
6. **The line** reads "Enlarge the terminal for the full player", dim,
   centred under the frames, wrapped to the width it has — at spaces, and
   by width where a language writes without them.
7. **The parts share the window by worth**, in this order: the title, the
   seek line, the artist, a cover at all, the album, the cover's size,
   then the spec and the stars — so those two only take room the cover
   could not use. The row of air over the seek line and the frames goes
   before any of them. The cover is stacked above the rest in a tall or
   narrow window and beside it in a short wide one — whichever draws it
   larger — with a cell or a row of air at the window's edges and
   between the parts. A cover smaller than the bar card's 8×4 is not
   drawn. Everything is centred.
8. **Too small for the frames** — under 22 columns, or too few rows for the
   frames and the line — the line stands alone, centred.
9. **The keys are unchanged**: they are the screen's, as they were in a
   small window before — Space, `p`, `n`, `-` `+` and `q` do what the bar
   names; the rest act on the screen that waits. While a window waits with
   it, undrawn, a modal of the GUI's or a dialog of the page's, those six do
   the same and the rest do nothing: no key answers what nobody sees, and no
   paste goes there *(2026-12-22)*.

## Wording

| Key | English |
|---|---|
| `gui.mini.enlarge` | Enlarge the terminal for the full player |
| `gui.nothing_playing` | (nothing playing) — the card's own |

Ten locales, each in the register of its own `resize` line. The song's
words are the track's; the stars, the key's `♪` and `BPM` are the card's.

## Out of scope here

- **Volume by pointer.** The keys still do it.
- **A click on the cover.** The card's right click opens the track's
  sheet, a modal the mini player has no room for.

## Deviations log

- **2026-09-27 — Requested and implemented** without a design canvas: the
  parts are the bar's, drawn as they are drawn there. The minimum cover is
  the card's 8×4, raised from a first cut's 6×3, whose frame left a sliver
  of picture.
- **2026-09-27 — The song's words** (clauses 4 and 6), asked for once the
  first cut stood: the card's lines, with the album on a line of its own
  — the card's byline is the artist and the year, and here there is room
  for the album the card leaves to the sheet.
- **2026-09-27 — The seek line** (clauses 4 and 7), asked for next: the
  bar's own, factored out of the bar so the two draw it alike. It ranks
  after the title and before the artist — where the song is comes second
  only to what it is — and the parts' order became one ranking the layout
  maximises over every count of lines, with the seek line and without.
- **2026-12-10 — Lit under a modal left open** (clause 1). A modal
  makes the screen beneath draw without the pointer, and the frame took
  the pointer before it asked whether the window is too small for the
  screens, giving it back only after the screens drew, which the mini
  player never reaches. So with such a modal left up and the window
  shrunk under the screens' size, nothing here lit, the seek line
  previewed no time, and the pointer stayed gone until the next move.
  The Library's own modals did so on the Library before; since
  2026-12-09 every modal of the GUI's that dims the window does on every
  screen (library-shell.md clause 19), the track's sheet left up on Now
  Playing, a Playlists dialog and the servers' form among them. The
  review of the Library's modal layer found it. A modal counts only
  where it is drawn, so the mini player keeps its pointer now.
- **2026-12-22 — It idles over the Visualizer tab** (clause 1). With Now
  Playing's Visualizer left up and the window shrunk under the screens'
  size, the player went on drawing thirty times a second. A pause did not
  end it: only a drawn frame of the tab says that its picture has come to
  rest, and none is drawn here. The tab's pace holds only while the tab is
  on the screen now (now-playing.md clause 10), and comes back with it.
- **2026-12-22 — No key answers a window that waits** (clause 9). A window
  left up as the terminal shrank had every key, though nobody saw it: a "y"
  removed the server that was asked about, Enter sent a form, and Space and
  `p` were letters in it, not the player's. The page's own dialogs, on
  Stats, Admin and the MP3 Player tab, had them likewise. And a link pasted
  went into the hidden window of Add from YouTube, and was looked up. A field
  of a page or of a room that holds the keys with no window up has them
  still, and any key closes the server menu, as before.
