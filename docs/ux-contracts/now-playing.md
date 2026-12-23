# Now Playing

| | |
|---|---|
| **Design of record** | This repo's own TUI full-screen view — `src/tui/ui.rs`: `render_now_playing` and what it calls (`now_regions`, `now_playing_card`, `render_facts_cover`, `render_now_panel` with the tab renderers, `waveform_top_line`, `progress_line`, `mode_readout`), `src/tui/keymap.rs` (the `now-playing` bindings: digits, Tab, ↑↓, ←→, `v`, `.`, Esc), `src/tui/app.rs` (`fullscreen`, `NowTab`, `now_tabs`, `SelectNowTab`, `NowTabNext/Prev`, `NowLeft/Right`, `CycleViz`, `ToggleScatter`, `JumpToPlaying`, `drawing_audio`) — at commit `69a7f53` (2026-09-26). PLAN.md had the mobile app's player panel, lyrics screen and visualizer down as the record; the direction on 2026-09-26 was to reuse this view instead, whole, and add only a transport under the album art. |
| **Server API** | The track's waveform (`Client::waveform_async`, `ApiCmd::Waveform`, cached per server and path in `App.waveforms`, prefetched for the next row); the tags the pane already holds; Discover's neighbours (`App.now_discover`, the sonic-path contract's). Nothing new. |
| **Already in this repo** | All of the above, live in the TUI. The GUI had a first-cut screen (2026-09-22: the cover as large as the stage allowed with the card's four lines beneath) in `src/gui/now.rs`, drawn beside the GUI's queue panel and over its bar. |
| **Status** | Implemented 2026-09-26, this document and the code in one commit. |

## Intent

The playing track, whole, on one screen the two shells share: what it is,
what the tags know about it, its shape as the scrubber, and the panel of
things about it — the queue, the neighbours, the DJ, the picture of the
sound. A song reads the same in both shells. The GUI adds only what a
pointer needs to drive the view: the transport under the cover.

## Entry points

1. **`0`** from any room; **`0`** or **Esc** back to the Library. The top
   bar has no tab for this screen (hidden 2026-09-27); its **Library** tab
   is the way back, and no tab wears the slab while the screen is up.
2. The screen draws no nav column: the rooms are one `0` away, and `D`
   goes straight to the Auto DJ room. **The digits mean the view's tabs
   while it is up** (clause 8).

## States & flows

- **Nothing playing**: the card says "nothing playing", the band is a flat
  line through its own middle, the panel shows its tabs (the queue tab
  reads "nothing queued").
- **Playing without a shape** (no ffmpeg on the server, an unscanned or
  federated track, a request still out): the scrubber is a plain bar.
  **With a shape**: the band is the mirrored waveform, the played part in
  the accent. A shape is its server's: a song that another server has
  under the same path never wears it (since 2026-12-22).
- **Tabs**: Queue, Auto-DJ and Visualizer always; Lyrics while the track
  has them; Similar (titled Discover before 2026-10-05, the log) while the
  server has discovery. The tab kept comes
  back; a tab that left with its track falls back to the Queue.
- **Similar** (clause 12): looking; the neighbours; the server's word on
  why there are none; that the look did not come back; or that the song
  is from another server.
- **The App's `fullscreen` flag is up while the screen is** and down when
  it leaves, so the App's full-screen semantics apply to every key here
  exactly as in the TUI's view. The App's input modes the screen serves —
  the Auto-DJ tab's keyword field and its sources and genre pickers — go
  down with it however it is left, as their Esc takes them: a word typed
  and not yet added goes, a switch already flipped stays. A press on a
  tab closes them the same way (clause 5).

## Behavior contract

### The view

1. **It is the TUI's view**, drawn under the GUI's top bar in the row the
   TUI spends on its own title: the facts column at the left (26–46
   cells — the title in the accent, the artist, the labelled facts as a
   ladder; the cover beneath, near-square, pinned under the facts, pixels
   where the terminal draws them and the ▀-mosaic elsewhere), the panel at
   the right (the tab strip over a rule, then the tab in front), the rule
   with its junction under the column's divider, the band (the mirrored
   half over the scrubber, `position / total` at its right), and the last
   row's modes readout at the right (`vol · repeat · shuffle · dj on`).
2. **The GUI's queue panel and bar stand down** on this screen: the view has
   its own queue tab and its own seek control. The Library screen keeps
   both. The top bar stays.
3. **Prev · play/pause · next stand under the cover**, in the bar's own
   frames — the rounded prev and next in the text colour, the thick gold
   play, `◂◂ ▸ ▸▸` (`▮▮` while playing) — centred in the facts column, one
   row of air under the picture; under the card's blank row when there is
   no cover. The cover yields them four rows. **They stand in every window
   this screen is drawn in**, however many of the eleven facts a song has
   *(2026-12-22; before, not at all when the card left them no three
   rows)*. Where the column is short the cover goes, and then the card
   gives them what they lack, the rows missed least first: the blank row
   under the artist, the blank row over the state, the state itself, then
   the facts from the last one up. The state goes only while it says
   playing, paused or stopped, which the play button shows; "starting" and
   "audio device unavailable" keep their row, and a fact goes for it. At
   100×24 all eleven facts stand, and ten of them under the key hints and
   a pick's banner together. While the state keeps its row it is ten under
   one of the two and nine under both. At the opening size all stand.
4. **The band seeks on click and lights under the pointer**, as the TUI's
   does: the TUI's own `seek_target` maps the column to the track, and a
   click past the bar, or on a track of unknown length, seeks nowhere.
   Where a box stands over the band (an Auto-DJ picker's, a modal's
   frame) a click goes no further, and the band does not light under it.
5. **The tabs click** — each tab of the strip, or the `‹ ›` arrows when the
   strip does not fit. With a word half typed at the Auto-DJ tab's Skip
   words, or one of its lists up, the press closes that first and then
   turns to the tab *(2026-12-22; before, nothing happened)*.
6. **A right click on the cover** (where no picker's box stands over
   it), or `m`, is the playing track's sheet (the track-actions contract).
   Under it, as under every modal of the GUI's that dims the window, the
   screen draws without the GUI's pointer in either face, and in the
   desktop window the scrim lies over it whole (library-shell.md clauses
   18–19): the transport under the cover lights nothing there, and no
   tooltip of the screen's ripens. The band still lights by the App's
   own pointer (clause 4). In the desktop window the sheet is drawn by
   egui over the scrim (library-shell.md clauses 18–20), as on the
   Library. It is no overlay of the cells', so the cover beneath is not
   drawn as the mosaic (clause 7): the picture stays, dimmed under the
   scrim, and the sheet is painted over it.
7. **A cover an overlay touched last frame draws as the mosaic** for that
   frame — the GUI's rule for every cover, since a picture's cells are
   skipped by the terminal writer.

### Keys

8. **The TUI's own.** Digits **1–n pick the tabs** (a digit past the strip
   does nothing; the App bounds-checks), **Tab / Shift-Tab** cycle them,
   **↑ ↓ PageUp PageDown** walk the tab in front — the queue's rows,
   Discover's neighbours, the Auto-DJ rows, the lyrics — **Enter** plays
   the queue row or neighbour in hand, **← →** adjust an Auto-DJ row, **`a`**
   queues the neighbour in hand, and nothing on another tab or while
   Similar still looks *(2026-12-22; before, the song the Library's cursor
   was left on, out of sight)*, **`d`** removes the queue row, **`i`** goes
   to the playing row (the Queue tab), **`v`** and **`.`** are the visualizer's
   mode and dots. **Space, `p`, `n`, `s`, `r`, `A`, `-`, `+`** are the
   transport as everywhere in the GUI; **`m`** the sheet; **`D`** the
   Auto DJ room; **`0`, Esc** back to the Library. With a pick armed Esc
   lets the pick go instead, home to the room that asked for it, once the
   Auto-DJ tab's word field or picker is closed *(2026-12-22; sonic-path
   clause 12)*. While one of the Auto-DJ tab's lists is up, or a word is
   typed at its Skip words, that has the keys: **Space ticks the row in
   hand**, or is a space in the word. Only the keys are its own. **The
   buttons under the cover work while it is up**, where the box of a long
   list does not stand over them, and so do play, next and previous from the
   server-audio remote; they tick nothing, and what is up stays
   *(2026-12-22; before, play ticked, and next and previous did nothing)*.
9. **The key hints are the GUI footer's** (`gui.tips.now`, off by default
   under `[gui] key_hints`); the view's own hint row is not drawn. Its
   left half carries the screen's note instead, its right the modes. With
   a pick armed the line stays the screen's *(2026-12-22)*: Enter plays
   here, and answers a pick on the Library alone. It names the digits of
   the tabs that stand, "1-3", "1-4" or "1-5 tabs" *(2026-12-22)*.
10. **The visualizer asks for thirty frames a second** while it moves
    (`App::drawing_audio`); every other tab idles at the poll. So does
    this one while the window is too small for the screens and the mini
    player stands in for it (mini-player.md clause 1, 2026-12-22).

### The cursor

11. **The panel's lists keep the TUI's always-visible cursor** (ratatui
    lists with their state): the view is reused whole. A deliberate
    exception to the kit's list-cursor law for the GUI's own lists
    (docs/ui-kit.md, "List cursor"), logged below.

### The Similar tab

12. **It is about the playing song, and asks the server that is browsed**
    (since 2026-12-22). One question for each song, asked while the tab is
    in front. A song that came from another server is not asked about: the
    browsed server has another recording under that path, or none. The tab
    says "this song is from another server". A switch of servers takes the
    last one's neighbours away, and an answer of theirs that comes late is
    dropped. **A look that failed** says "that look didn't come back", with
    the reason on the last row, and is asked again when the tab is opened
    again or another song starts, not before: asked again at once, it would
    be asked without end while the server is down. "Nothing close" is the
    server's answer, and stands. Only the look's own failure is taken for
    one, not another request's. A refused sign-in names no request, so one
    with the token the look was asked with ends it too. While the server is
    on its way the tab says "looking…", and asks once it is there.

## Wording

The view's words are the TUI's, in English, whatever the locale — the tab
titles, the facts' labels, "nothing playing", the placeholders — because
the TUI is not localized. One of them is, being newer than that rule:
`play.similar_elsewhere`, "this song is from another server" (clause 12,
ten locales). The GUI's own strings around it are: `gui.top.now`
names the tab, `gui.tips.now` the keys on the footer (ten locales).

## Out of scope here

- The mobile record's player panel (the swipe queue under a big cover),
  its lyrics screen and its More sheet: the direction was to reuse the
  TUI view. The Lyrics tab stays the TUI's placeholder.
- A volume control on the screen: the keys have it, the Library screen's
  bar has it, the modes readout shows the level.
- Clickable rows in the panel's lists: the keyboard drives them, as in the
  TUI.
- Localizing the view.

## Translation notes (terminal GUI)

| Record | Here |
|---|---|
| `render_now_playing`: `Clear`, the title row, then the parts | `render_now_view` over `now_regions(view)` — the title row is the top bar's, and nothing is cleared (the GUI paints its ground) |
| The cover under the facts | The same path, four rows shorter for the transport (`NowExtras.reserve`; what the card gives up for it, clause 3, is `now_column`), as the mosaic when an overlay stood over it last frame (`NowExtras.mosaic`) |
| The keys row: hints left, modes right | The modes right (`NowExtras.no_hints`); the note at the left; the GUI footer names the keys |
| Mouse: a click on the band seeks (`on_mouse`) | `Act::NowSeek(column)` per band column → `seek_target` + `App::seek_to`; `Act::NowTab(i)` / `Act::NowTabStep(±1)` on the strip; `Act::NowMore` on the cover's right click; `App::note_pointer` on every mouse event off a guard (a picker's box, a modal's frame) so the band lights |
| No transport (keys only) | `bar::tall_compact` × 3 under the cover: `Act::Prev`, `Act::PlayPause`, `Act::Next` |
| `fullscreen` toggled by `0`/Esc | Set by the screen: up on `Act::Screen(NowPlaying)`, down on `Act::Screen(Library)` and every `Act::Nav` |

## Deviations log

- **2026-09-26 — Extracted and implemented.** The record changed from the
  mobile app's player panel to the TUI's full-screen view on direction
  ("re-use the existing view as much as possible — the one with the
  waveform progress bar; the only change is the play/prev/next buttons
  under the album art"). With it: the GUI's queue panel and bar stand down
  on the screen; the digits pick the view's tabs while it is up; the
  panel's lists keep the TUI's visible cursor; the view's words stay
  English; there is no volume control on the screen.
- **2026-09-26 — The review's fixes.** The screen serves the App's input
  modes first: the Auto-DJ tab's keyword field takes the letters, Enter
  and Esc, and its sources picker (the TUI's overlay, lent here) takes the
  list keys — Enter on those rows opened a mode nothing could serve or
  leave, and every later action fell into it. The shell follows the App
  when it leaves its full-screen view on its own (arming a pick, the pick
  banner's [X] going home), so the keys never drive a pane off screen.
  The Settings sub-rooms are the Library screen's. The GUI boots the
  system language now, as the wizard does; the view's own words stay the
  TUI's English.
- **2026-09-27 — No tab.** The top bar's Now Playing tab was taken off at
  the user's ask, later the same day: `0` (and Esc back) is the way in and
  out, the Library tab the way back, and no tab wears the slab while the
  screen is up. The screen itself is unchanged; the bar's tabs are Library
  and Stats.
- **2026-09-27 — A third tab.** Stats stands beside Now Playing on the
  top bar and hosts the stats page the same way this screen hosts the
  TUI's view (the stats-screen contract); `T` opens it from anywhere as
  `0` opens this one, and from here too.
- **2026-10-02 — The Admin tab.** Admin stands third on the top bar and
  hosts the admin rooms (the admin-screen contract); `M` opens it from
  here, beside `T`, after the keyword field and the sources picker have
  had their keys, as `T` does.
- **2026-09-26 — The follow-ups.** The note on the keys row stops short
  of the modes readout wherever the view put it (clause 9), instead of
  forty fixed cells. An e2e leg (`test/e2e/legs/gui-now.exp`) drives the
  screen under a pty with the demo seat and no server: `0`, a digit
  picking a tab, Esc, `q`.
- **2026-10-05 — The Discover tab is retitled Similar** (mStream's
  discovery-page plan, decision 12): "Discover" now names the
  history-seeded room (docs/ux-contracts/discovery-page.md), and this tab
  is the per-song lens — the playing track's neighbours, unchanged — as
  the webapp's panel and the mobile screen become "More like this".
  "Similar" fits the tab strip. The title is the App's `NowTab::title`,
  so the TUI's own full-screen view reads "Similar" too — the one change
  the TUI sees, because this view is the two shells' one view (clause 1);
  it stays English with the view's other words. Its digit, its place
  between Lyrics and Auto-DJ, its keys and its gate are unchanged, and so
  are `gui.tips.now` (it names no tab) and the TUI keymap's key-4 line,
  which names the TUI browser's own Discover tab — a different thing that
  keeps its name.
- **2026-11-17 — The view's modes go down with the screen.** The screen
  can go down from under one of the App's modes — a top-bar tab; the
  playing track's sheet's Keep a copy…, which brings the Library back
  for its window (the cover's right click opens the sheet with a mode
  up, wherever no picker's box stands over the cover); or the App
  leaving its view on its own (a sonic path's Random song, sonic-path
  clause 2, landing after the mode was opened) — and the mode stayed up
  unseen, every later action falling into it (the Library's queue Clear
  did nothing). They now close as their Esc closes them (`now::leave`:
  `Act::Screen` off this screen, `sync_screen`, and `Act::Nav` as a
  safeguard — no nav row is drawn here, and a mode takes the keys, `D`
  among them; entry point 2 no longer names one). With it, the Auto-DJ
  tab's Genres row: it opens the TUI's genre list, not the room's Genres
  sheet, and the 2026-09-26 fix served only the keyword field and the
  sources picker — the list was neither drawn nor served, so Space
  ticked genres nobody could see and Esc left the screen with the list
  still up. It is lent as the sources picker is now: drawn over the
  view, the list keys its own. And either picker's box stands over the
  screen as the GUI's own pop-ups do. The desktop window's cover board
  (`covers::Board`) paints its pictures after the cells, and it painted
  the playing track's cover over either picker's rows; the box is an
  overlay now, and the cover stands down under it (clause 7). A click of
  either button on the box goes no further — a right click there opened
  the playing track's sheet over the list — and the band does not light
  under it (clause 4).
- **2026-12-09 — The screen dims under the sheet** (clause 6;
  library-shell.md clauses 18–19). The owner's answer of 2026-12-09 to
  the Library's modal layer plan (its Q-S3-4) takes his ruling 2, the
  whole window dimmed under a modal, to every screen. So in the desktop
  window the playing track's sheet lays the scrim over this screen whole,
  the top strip with it, and so does every other modal of the GUI's that
  stands here (the servers' modals, Add torrent's chooser, the DJ's
  question). Under them the screen draws without the GUI's pointer and
  the tooltips it registered are dropped, in either face (his answer to
  its Q-S3-5): the transport under the cover, which lit beside the sheet,
  lights nothing now. Left as it is: the band still lights where the
  pointer rests on it beside the sheet, by the App's own pointer, which
  only a guard's cells hide (clause 4), under the scrim too.
- **2026-12-09, later — The sheet drawn by egui here** (clause 6;
  library-shell.md clauses 18–22). In the desktop window the playing
  track's sheet, opened by a right press on the cover or `m`, is the egui
  sheet of the Library, the same look on every screen (the owner's answer
  of 2026-12-09 to the Library's modal layer plan, its Q-S3-4). It
  registers no cells, so the cover beneath is no longer drawn as the
  mosaic under it: the picture stays, dimmed, and the sheet is painted
  over it. The band still lights beside it, by the App's own pointer, as
  the entry before says; the egui sheet lays no guard's cells to hide
  it. On the Admin screen the same sheet leaves the room's page drawn
  under it (admin-screen.md clause 36), where here there is no page to
  stand down.
- **2026-12-22 — A pick armed over the screen** (clauses 8 and 9). The
  pick's banner says that Esc cancels, and Esc went back to the Library
  with the pick still armed. The footer named the pick's keys in place of
  the screen's, "Enter picks" among them, which Enter does not do here.
  Esc is the pick's now, after the Auto-DJ tab's modes, and the line is
  the screen's own. A pick asked for here, by Choose at Auto DJ's
  question, does not stay here: it brings Files up (auto-dj.md clause 4).
- **2026-12-22, later — The footer counts the tabs** (clause 9). It said
  "1-5 tabs" whatever stood, but Lyrics is there only for a track that
  has them and Similar only where the server offers it. With three tabs
  up, `4` and `5` do nothing, and the line no longer names them.
- **2026-12-22 — The buttons always stand** (clause 3). The card took its
  rows first and the transport what was left, so in the smallest window
  prev, play and next went missing as soon as a song had much to say of
  itself: at 100×24 from ten facts on, from nine with the key hints on,
  from eight with a pick's banner too. A player's buttons are worth more
  than its blank rows, and more than a file's size, so the card gives way
  now: air first, then the word the play button says anyway, then the last
  facts. Nothing changes where all of it had room, the opening size among
  them. Every fact is in the song's Song Info (`m`).
- **2026-12-22, later — Play means play while a list is up** (clause 8).
  Space ticked by the same action the play button sends, so with the genre
  list or the sources list up, the button and the remote's pause ticked a
  genre or switched a library off, and the music went on. The tick is an
  action of its own now, and play and pause go past the list, which stays
  up. The same holds at Auto DJ's opening question and over the Auto DJ
  room's Genres sheet (auto-dj.md decision 45).
- **2026-12-22, later still — The buttons and the tabs work under a field
  or a list** (clauses 5 and 8). With a word half typed at Skip words, or a
  list up, next, previous and the tabs looked live and did nothing: the
  field or the list took the press and had no use for it. Next and previous
  go past it now, as play does. A tab closes it first, for the field belongs
  to the tab being left, and would have kept every key with nothing of it
  to be seen.
- **2026-12-22, last — `a` queues nothing unseen** (clause 8). Pressed on
  any tab but Similar, or there before its rows had come, it reached past
  the screen to the room beneath and queued the song the cursor had been
  left on there. No key acts on a row that is not on the screen, so it
  does nothing now where there is no neighbour to queue.
- **2026-12-22 — Similar asks again, and belongs to its server** (clause
  12). Opened while the server was down, it said that the look had not
  come back and never asked again for that song, the server back or not.
  It said so too when some other request had failed and the answer was
  still on its way. After a switch of servers the last one's neighbours
  stayed, and a song that both have under one path showed the other's.
- **2026-12-22 — A shape belongs to its server** (the states). Shapes were
  kept by the song's path alone. In a queue of two servers' songs, the
  second song of one path was drawn in the first one's shape, and the
  scrubber's loud and quiet places were another recording's. A song
  started while its server was still on its way could get the last
  server's too, and so could one started while a pasted code's was. A
  server given a new address keeps its shapes, and one that was still on
  its way is asked for anew.
