# The Library's frame

| | |
|---|---|
| **Design of record** | The GUI's own: the columns, the banner's row and the looks have no record elsewhere in the family. `src/gui/mod.rs` (`draw_frame`'s Library arm, `draw_nav`, `draw_capture_banner`) and `src/gui/queue.rs` at `1746568d` (2026-11-28); the nav has since moved whole to `src/gui/nav.rs`. Its egui face (clauses 6–11) is the "Library Screen in egui" canvas (2026-11-30): Main.dc.html's AIR ROW, NAV, QUEUE PANEL and TOOLTIP patterns, the Nav, Queue, Floor and Wide boards, and the owner's rulings of 2026-12-01 and 2026-12-03; `src/gui/middle.rs` and the faces it hosts, hung on the chrome's pass by `src/gui/chrome.rs`. |
| **Server API** | None of its own. The rooms, the queue and the picks ask what their own contracts say. |
| **Already in this repo** | All of it: this contract is extracted from the code, its egui face with it. It owns where the frame stands and how it looks. What stands in it has its own contracts. The nav's rooms, rows and rise: library-rooms.md clause 37, discovery-page.md clause 2, peer-recommendations.md §1.1. The queue: track-actions.md clauses 17–22, multi-server.md clauses 32–34. The DJ's badges and the armed empty queue: auto-dj.md clauses 16, 60 and 62. An armed pick: sonic-path.md clauses 4 and 10–13, auto-dj.md clauses 4 and 65, discovery-page.md clause 14, peer-recommendations.md §1.1.9. |
| **Status** | Extracted and its egui face built 2026-12-03. In the window egui draws the frame round every room. The rooms inside it are still cells: each gets its egui face in a change of its own, Files first. |

## Intent

The same frame round every Library room: the nav at the left, the queue at
the right, a row for an armed pick over the room, and the room between
them. Choosing another room changes the room and nothing else, so the way
to every room and the list about to play stay where they are.

## Entry points

1. **The Library screen** draws it, in every room. Now Playing, Stats,
   Admin and the MP3 Player draw no nav and no queue; where an armed pick
   stands on one of them, its banner is on row 1. Under 100×24 the mini
   player has the whole window (mini-player.md).
2. **The queue** is open when the player starts. Tab, or a press on the
   bar's card (transport-bar.md clause 8), folds it and brings it back.
3. **The banner** stands while a pick is armed: an end of a sonic path
   (sonic-path.md clause 4), Auto DJ's opening song or a seed (auto-dj.md
   clauses 4 and 65), a seed of Discover's or of Peer recs'
   (discovery-page.md clause 14, peer-recommendations.md §1.1.9).

## States & flows

- **The queue folded**: the room takes its columns. If the queue held the
  keys, they go back to the room.
- **A pick armed**: the banner stands over the room, whichever room is
  chosen, and the room is a row shorter. The nav and the queue do not move.
- **Key hints on**: the tips line takes the window's last row. The bar,
  Settings' line and the foot of the queue stand a row higher.
- **A short window**: the nav's rooms rise, so that Settings stays alone on
  its row (clause 3), and the queue shows fewer rows (clause 4).
- **A peer's session**: the nav leaves out the rooms a peer has not
  (library-rooms.md clause 37).
- **A modal, a sheet or a hung list up**: the frame stays drawn under it
  (clauses 5 and 10).
- **A window under 100×24**: the mini player. Past that size again, the
  frame is as it was.

## Behavior contract

### The columns

1. **Three columns between the top strip and the bar.** Columns and rows
   count from 0, and W is the window's width in columns.
   - **The nav** has columns 0–14, and its rule `│`, dim, on column 15.
   - **The room** has columns 17 to W−37, or to W−4 with the queue folded:
     17–63 and 17–96 at 100 columns.
   - **The queue** has its rule `│`, dim, on column W−34, and its words and
     rows from column W−32.

   The room and both rules run from row 2 to the row above the bar. Row 1,
   under the strip, is blank, but for the nav's Files at one size (clause
   3).
2. **An armed pick's banner** stands on row 2, over the room's columns, in
   every room. The room then starts on row 3. The words are bold, in the
   accent, from the room's first column, cut with the kit's mark so that
   one blank column is left before `[X]`. `[X]` has the room's last three
   columns, dim, bright and bold under the pointer. A press on it lets the
   pick go (sonic-path.md clause 12, auto-dj.md clause 65). Its tooltip is
   "cancel the pick", with " — Esc" after it while key hints are on. The
   words' last part, " · Esc cancels" in the banners that have it, shows
   only while key hints are on.

### The nav

3. **One line a row**: Files and Search; the LIBRARY heading and its rooms;
   the TOOLS heading and the tools the session can use; Settings on the
   row above the bar. Which rooms show, the row each stands on and how far
   they rise in a short window: library-rooms.md clause 37,
   discovery-page.md clause 2, peer-recommendations.md §1.1. At one size,
   24 rows with key hints on and all six tools, Files stands on row 1.
   - **A heading** is dim, from column 1.
   - **The room that is up** stands from column 1 behind `▸ `, bold, in the
     accent.
   - **The others** stand from column 3, dim, bright and bold under the
     pointer.
   - **While the DJ is armed**, ` •` in the ok green after Auto DJ's name.
   - **A press** on a line's words, with its `▸` and its `•`, opens its
     room. The rest of the row takes nothing.

   No tooltip, no key named, and nothing greyed: a room the session cannot
   use is absent.

### The queue panel

4. **The panel**, while the queue is open:
   - **The head**, on row 2: `QUEUE`, dim, from column W−32. While there
     are rows, `clear` two blank columns after it (track-actions.md clause
     20), and at the right, ending on column W−3, the count and the total
     time, dim: `12 tracks · 47:13`, or the count alone where no row has a
     length. Both places are counted in letters, so wide letters move them:
     in Chinese `clear` touches the title, in Japanese it overlaps it by a
     column, and in both the count ends on column W−2. Under them a dim `─`
     rule on row 3, columns W−32 to W−2.
   - **The rows**, from row 4, three rows of the window each, as many as
     stand whole over the bar: the window's height less 9, or less 10 with
     key hints on, over three (seven at 30 rows). What one shows and does:
     track-actions.md clauses 17–22, multi-server.md clauses 32 and 34 and
     its log of 2026-09-20, auto-dj.md clause 60.
   - **The view** shows the playing row when the playing track changes, and
     the keyboard's cursor when it moves. Between the two the wheel moves
     it freely.
   - **The scroll bar**, the kit's, in the window's last column, while there
     are more rows than fit: its ends step, its track jumps, its thumb
     drags.
   - **Empty**: no `clear` and no count, and `(nothing queued yet)`, dim, on
     row 4. With the DJ armed, the hint and the openers under it
     (auto-dj.md clauses 16 and 62).

### The pointer and the keys

5. **What the pointer works**, and what it leaves to the keys:
   - **A press acts as the button goes down**, as on every cell of the
     GUI's. A left press left of the queue's rule hands the keys back from
     the queue to the room (track-actions.md clause 19), but not while the
     track sheet is up.
   - **A right press** on a queue row opens its sheet (track-actions.md
     entry point 1), but not while a modal is up. Elsewhere on the frame it
     does nothing. It hands no keys back.
   - **The wheel** goes by the column: from the queue's rule on it scrolls
     the queue, over the nav it does nothing, and else it is the room's.
   - **A press of any button** while a grip's drag still stands drops the
     drag first: its release was lost (track-actions.md clause 18).
   - **Under a modal** a press is the modal's. The frame also loses its
     hover under the track sheet and its layers, the DJ's layers, the mood
     filters, Keep a copy and the Copies list, Add from YouTube's windows,
     and the Discover and Peer recs rooms' own modals. Under the others
     (the server menu, the servers' modals, the Playlists and Sonic path
     dialogs, Add torrent's windows) it still lights where the pointer is.
   - **Under the quit's gate** (mp3-player-screen.md clause 57), which lays
     no catcher over the window, the frame lights and a left press works
     it.
   - **The keys** never ask where the pointer is: they are the queue's
     while it holds them (track-actions.md clause 19), else the room's.

### Drawn by egui in the window

6. **In the desktop window, egui draws the frame** (the nav, a pick's
   banner and the queue panel) in the Studio look of the canvas, round
   every room. The room between them is the cells' until it has an egui
   face of its own.
   - **Where it stands.** In the cells' own columns (clause 1), at any
     window size and scale. The figures below are points at the window's
     opening size, 100×30 cells of 8 by 16 points.
   - **Its layer.** The frame is a part of the GUI's chrome, beside the
     strip and the bar. egui draws the chrome in one pass at the end of
     each draw, once the cells have registered all that stands over it.
   - **Never blanked.** A modal, a sheet, a hung list or a cells tooltip
     keeps its own cells: the frame's paint is cut round it. The window
     does not dim round a modal yet (the log, Q-B).
   - **A room's control that reaches into the nav or the banner's row**
     keeps its cells too. It shows whole and takes its press. Sonic path's
     *Save as playlist…* is one, at 100 columns with the queue open.
   - **A room's words that run on past its columns** are whole as far as
     the queue's rule (Manage servers' `remove`, at 100 columns). From its
     rule on the queue lies over them, and the press is the queue's.
   - **The mini player** takes the frame off, and it comes back as it was.
     What the hand did meanwhile moves nothing in it.
7. **The nav.**
   - **Its lines** are the cells' (clause 3): one count of the rooms, their
     rows and the rise serves both faces. Each is a cell row tall, 16
     points, from the window's left edge to the column's rule. The rule is
     a hairline down the middle of column 15 (x 124), from row 2 to the
     bar.
   - **A heading** is in small capitals, dim, 8 points in.
   - **A room's name** is 12.5 points, dim, 20 points in. A name too long
     for the column is cut with an ellipsis 8 points short of the rule, or
     short of its LED.
   - **Each line's capitals** stand on its middle, here and in the banner
     and the queue's items, so that the feet of its letters stand inside it;
     where a face's feet hang lower than that leaves room for (the Mac's, at
     some scales), the line stands just high enough to keep them in. Centred
     by its whole height, a line this tall stands about a point low in
     Segoe UI.
   - **The room that is up** has the raised fill over its line, under every
     name, a 2-point amber rule down its left edge, and its name in the
     semibold and the text colour, at the same place. No name moves as the
     room changes.
   - **Under the pointer** another room's name goes to the text colour,
     with no fill. The hand shows on every line, the one that is up too.
   - **While the DJ is armed**, a 6-point LED in the ok green, 6 points
     after Auto DJ's name.
   - **The whole line takes the press** and opens its room. No tooltip, no
     key named, nothing greyed, as in cells.
8. **A pick's banner** stands on row 1, the row of air under the strip, over
   the room's columns, in every room. Here the two faces part: the cells'
   is on row 2. The room under it starts on row 3 in both, so in the window
   row 2 is blank there. The words are clause 2's, in the 13-point
   semibold, amber, from the room's left edge, cut with an ellipsis 8
   points before the close. The close is the kit's cross in a slot 20
   points wide, its right edge 8 points in from the room's, dim, in the
   text colour under the pointer. A press on it lets the pick go. On the
   other screens the banner stays the cells'.
9. **The queue panel.**
   - **Where**: a hairline on the left edge of column W−34 (x 528), from row
     2 to the bar. The panel runs from column W−32 to the left edge of the
     window's last column (544–792).
   - **The head** is the 20 points down to row 3 (28–48). QUEUE in small
     capitals, dim. With a queue, `clear` 12 points after it, in quiet words
     of 12.5 points on a target 20 points tall, dim, in the text colour
     under the pointer. At the right the count and the total time, dim,
     their figures in the monospace. Where they would come within 16 points
     of `clear` they give way: first the time, then all of it. A hairline
     under the head (y 52).
   - **The items** start 8 points into row 3 (y 56), 48 points each, three
     cell rows, as many as the cells show (clause 4). The cover is 40
     points square, 4 points in, its corners rounded by 3; until there is a
     picture, a hairline square in the strong edge. The words start 52
     points in, on three lines of 16: the title at 13 points, the artist
     and the album at 12.5, dim. A missing artist or album lets the other
     rise. The length is at the right of the last line, in the monospace,
     dim. A pick of the DJ's has its badge, dim, before the title
     (auto-dj.md clause 60).
   - **The playing item** has its title in the semibold and the ok green,
     and the line under it in the ok green.
   - **Under the pointer** an item takes the raised fill and its title the
     semibold, cut short of its verbs. On the first line stand the grip, six
     dots, and the sheet's three dots; on the last, in the length's place,
     the cross that removes the item. They are dim, and in the text colour
     under the pointer; the cross goes red instead, and only while the
     pointer is on the cross itself. The words on the last line are always
     cut for the wider of the length and the cross, so none of them moves.
     A press anywhere else on the item plays it.
   - **The keyboard's cursor** (track-actions.md clause 19) rings the
     title's line alone: the raised fill and the accent's ring, 18 points
     tall, a point over and under the line, so that the letters' feet stand
     inside it, the title in the semibold. The artist keeps its own tone.
   - **Boxes under words.** The raised fills and the ring lie under the
     words of every item, whose feet reach the next item's edge.
   - **A grip's drag** (track-actions.md clause 18) raises the moved item,
     its title in the semibold, and shows its grip alone, in the text
     colour, its length where it was. Nothing else tells of the drag: no
     ghost, no line where the item would land, and no other item lights.
     The item follows the pointer by whole items, and lands only on an item
     that is drawn. The hand shows while the drag lasts, wherever the
     pointer goes.
   - **The thumb** stands at the panel's right edge, 6 points wide, beside
     the items, while there are more than fit. The items then end 16 points
     short of that edge; with no thumb they reach it. But while the pointer,
     where it was last seen, is on the panel they keep that room once the
     thumb has gone: a remove pressed again in one spot would else come down
     on the item, and play it. The thumb is as long as the view's share of the queue, and never
     under 20 points; faint at rest, dim under the pointer and in the accent
     while it is held. A press on its track brings its middle there, and a
     press on the thumb takes it where it came down. Held, it follows the
     hand by whole items until the release. It has no ends to press. A hold
     also ends when the pointer leaves the window, and once a pass does not
     draw the thumb, as when the queue folds under the hand.
   - **Empty**: the title alone in the head, and `(nothing queued yet)`,
     dim, on the first item's first line. With the DJ armed, the hint and
     the openers under it (auto-dj.md clause 68).
10. **The pointer and the keys.**
    - **Which cells.** The frame takes a press only on its own cells, less
      those where the cells registered a click after the part's place in
      their draw: a modal's catcher, or a room's control that reaches into
      the nav or the banner's row. It takes none where a layer dropped the
      registries, and none while the server menu or quick config is up.
    - **A left press** acts as the button goes down, and once, a quick tap's
      too. It belongs to the control it came down on, wherever the pointer
      went before the pass ended; the strip also asks where the pointer
      stood by then. In the queue it acts on the song that was on screen as
      it came down, as in cells, though the view has moved since; but a grip
      takes hold of no song that the view has moved from under it. After the
      draw a press goes the way of one in cells: a drag that still stands is
      dropped, the keys are handed back from the queue (clause 5), and its
      act runs. A press on the frame's bare ground does the first two alone.
    - **What comes up under a still pointer** lights at once, with no move
      of the hand: an item's verbs, the nav as a popup goes from over it.
    - **A right press** on those cells is the chrome's. Anywhere on an item
      it opens the item's sheet, unless a modal is up. Elsewhere it does
      nothing. It hands no keys back.
    - **A middle press, the wheel and the keys** are the GUI's, as in cells.
      How far the queue is scrolled is kept by the model alone
      (`ListView`): the wheel, the keys and the thumb all move that one
      view.
    - **Dead and unlit** under any modal, sheet or hung list of the
      Library's, the server menu and quick config. Nothing of the frame
      lights, shows the hand, hangs a tooltip or takes a press there. That
      holds under the modals where the cells' frame still lights, too
      (clause 5).
    - **Under the quit's gate** (clause 5) the frame lights and a left press
      works it, as in cells. A right press opens no sheet there.
    - **A drag** ends at any release of the left button the chrome hears,
      wherever the pointer is, when the pointer leaves the window and when
      the window loses the keyboard. One whose release nobody heard is
      dropped by the next press (clause 5). One pressed, moved and let go
      within a single pass lands where the hand let go.
    - **While the frame holds a press** (a grip or the thumb) the hand
      stays, the room under the pointer does not light, and the wheel
      scrolls the queue. Another button pressed meanwhile does nothing.
11. **Tooltips and faces.**
    - **Tooltips** are words alone, with no glyph: on `clear`, the grip, the
      three dots, the cross and the banner's close. The nav has none. They
      are the kit's: 4 points under the target, after the cells' 500 ms on
      it, never in the 500 ms after a key, and over everything, the bar
      included. Only the banner's names a key, and only while key hints are
      on.
    - **Faces.** Words are in the system's UI face and figures in the
      monospace, each measured in the face in use. In every language the
      chrome also has the cells' two symbol faces, and a face for kana, one
      for hanzi and one for hangul, where the system has them, the
      language's own script first: a title is in whatever script it was
      tagged in, and has the symbols it was tagged with (☯, ★). Their
      letters stand centred on the capitals beside them.
    - **Words too long for their place** are cut with an ellipsis, in any
      language: a name in the nav, a title, an opener.
    - **A tag's line breaks** and other control characters are not drawn, as
      in cells, on the bar's card too. The selector after a symbol that asks
      for its picture is dropped with them.

    `MSTREAM_WINDOW_CELLS=1`, a terminal and the frames before the window
    exists keep the Library's frame in cells, as clauses 1–5 tell it.

## Wording

| Key | English |
|---|---|
| `gui.nav.library` / `gui.nav.tools` | LIBRARY / TOOLS |
| `gui.nav.files` · `search` · `albums` · `artists` · `genres` · `recent` · `rated` · `playlists` · `last_played` · `most_played` | Files · Search · Albums · Artists · Genres · Recent · Rated · Playlists · Last played · Most played |
| `gui.nav.dj` · `sonic` · `discover` · `peer_recs` · `add_torrent` · `add_youtube` · `settings` | Auto DJ · Sonic path · Discover · Peer recs · Add torrent · Add YouTube · Settings |
| `gui.queue.title` · `gui.queue.clear` · `gui.queue.clear_tip` | QUEUE · clear · Clear queue |
| `gui.queue.one` / `gui.queue.many` | 1 track / %{n} tracks |
| `gui.queue.empty` | (nothing queued yet) |
| `gui.queue.grip_tip` · `gui.act.more_tip` · `gui.queue.remove_tip` | Drag to reorder · More actions · Remove from the queue |
| `gui.queue.empty_dj_hint` · `empty_dj_random` · `empty_dj_choose` · `gui.dj.first_recent` | Auto DJ is on and needs an opening song. · Pick a random song · Choose a song · Recently played |
| `gui.bar.pick_cancel_tip` | cancel the pick — Esc |

A banner's words are its pick's: `gui.sonic.pick_banner_start` and
`pick_banner_end`, `gui.dj.pick_banner`, `gui.dj.seeds_pick_more` and
`seeds_pick_less`, `gui.discover.pick_banner` (Peer recs' too). The total
time and the lengths are figures, and the song's words are the track's.

## Out of scope here

- **The rooms**: what stands between the nav and the queue is each room's
  contract, and its egui face a change of its own.
- **The Library's modals, sheets and hung lists**: cells, the Recently
  played list of the empty queue among them, until they have an egui layer
  of their own.
- **The page layer** (Stats, the MP3 Player, Admin, the setup wizard):
  nothing of it changes.

## Translation notes

- **Cells**: `nav::lines` counts the column's lines, and `nav::draw` draws
  them. `draw_capture_banner` draws the banner, and `Gui::room_rect` is the
  room's place under it. `queue::frame` is the panel's step for either
  face, once a draw (the window of rows, the two reveals, the covers asked
  for), and `queue::fit` is how many rows fit. A legacy console swaps `▸`
  for `>`, `≡` for `=`, `[⋯]` for `[.]` and the DJ's badges for `*`.
- **egui**: `src/gui/middle.rs` is the host (the frame's slot in the cells'
  draw order, its parts, the room's controls that reach into it, the place
  the Recently played list hangs from) and `src/gui/middle/egui_view.rs` the
  pass over its parts, the banner's face with it. The other faces are
  `src/gui/nav/egui_view.rs`, `src/gui/queue/egui_view.rs` and
  `src/gui/queue/empty.rs`; `src/gui/cover/egui_view.rs` draws a cover in
  any slot, the bar card's recipe. `src/gui/chrome.rs` hangs them all on the
  chrome's pass, and its duties after the draw apply presses, then right
  presses, then what a held press did (a drag's steps and its drop, the
  thumb's scroll).
- **The kit** (`window/studio.rs`): `Gate` (a face that holds only some of
  the window's cells), `icon_look` with the grip and the three dots,
  `marked_row`, `raised_box`, `vrule`, `quiet_look`, `form_button_look`,
  `select_chip_look`, `live_thumb`, `caps_mid` and `one_line`.
- **The script's dumps** (`MSTREAM_WINDOW_SCRIPT`) name the frame's
  controls, all but the thumb. A press egui took ends "taken by egui".

## Open questions

These are the owner's to rule on. Until he does, the frame is built as the
code behaves. R1–R5 are the Library plan's numbers; the R4, R10 and R12 of
the other contracts are the chrome plan's.

1. **Emoji** (R1) have no colour in the queue's titles, as on the bar's
   card: egui draws outlines, and the systems' emoji are colour pictures.
   One that a face here has is drawn plain (on Windows the symbol face has
   all but the newer ones); any other is a box.
2. **The pages' faces** (R2): Stats, the MP3 Player and Admin have a face
   for Japanese or Chinese only while the player speaks it. The chrome has
   one for every script in every language (clause 11).
3. **Words that multi-server.md and the code do not share** (R4): the empty
   queue's label, and a queue row's keys (its log, 2026-12-03).
4. **Long labels** (R5) are cut with an ellipsis, as the kit cuts them
   everywhere. The cells let a nav name run on past the rule.
   - The nav cuts Polish "Ścieżka dźwiękowa" on every system.
   - Where the system's face is wide (DejaVu Sans on Linux), it also cuts
     Sonic path's name in Italian and Portuguese, and Spanish's TOOLS
     heading, HERRAMIENTAS; and while the room is up Sonic path's name in
     Spanish, French and Russian, and Peer recs' in Russian.
   - There the opener "Pick a random song" is cut in Portuguese and French.
     Whether the openers drop their capitals is the owner's to rule on.
5. **The frame under the quit's gate** lights and takes presses, as the
   cells' does, and the strip with them (the chrome plan's R4). So a press
   on `clear` empties the queue there, and asks nothing.
6. **Popups over egui** (the chrome plan's R10) are still to be ruled on.
   The server menu and quick config float over the frame, which stays drawn
   beneath them.

## Deviations log

- **2026-12-03 — Extracted, and the Library's frame drawn by egui in the
  window (clauses 6–11).** D1–D19 are the Library plan's decisions, Q-A to
  Q-C its questions to the owner.
  - **The owner's three answers of 2026-12-03.**
    - The frame is on the chrome's layer, beside the strip and the bar, and
      a room inside it is cells until its own face is drawn (Q-A; D1). On
      the page layer the whole middle would have gone blank, or back to
      cells, under every cells modal. It cost the window's router one rule:
      a right press on a cell the frame claims is the chrome's.
    - The window dims round a modal once the modals have an egui layer of
      their own, the plan's third slice (Q-B). Until then a cells modal
      cuts the frame undimmed, as it cuts the strip and the bar, and
      transport-bar.md's D22 ("No greying under a modal") stands.
    - This slice is the frame alone. Files is the next (Q-C).
  - **The owner's ten rulings of 2026-12-01.** Two are carried out here: 5,
    danger is red only under the pointer, and 7, tooltips are words alone.
    Ruling 1 (20-point rows) is for the rooms' lists; the nav keeps the
    cells' 16-point lines, and a queue item its three cell rows. Rulings 2,
    3, 4 and 9 are the modals'. Ruling 6 ("! " before every gold line) is a
    change of its own, and 8 the Albums wall's. Ruling 10 (Sonic path's
    verbs on two rows) ends what clause 6 says of *Save as playlist…*, when
    that room has its egui face.
  - **The looks the canvas chose that the cells do not have**, each the
    plan's decision as built:
    - the nav's whole line is the target, not the name's width (D2);
    - the room that is up is marked by the raised fill and an amber rule,
      where the cells put `▸ ` before its name and set it in the accent;
      under the pointer a name is not bold (D3);
    - the DJ's dot is an LED (D4);
    - the banner is on the air row in every room, its close a cross (D5; no
      board draws it, and the boards' notes give its words' colour and
      weight alone);
    - the queue's items start 8 points into row 3 (D8);
    - the head's count gives way to `clear` (D9);
    - the cursor's ring is on the title's line alone, where the cells lay
      the selection's colour under the artist's words too (D10);
    - a drag draws only the moved item (D11);
    - the covers are egui's textures, from the thumbnail, one for each slot
      on view (D12);
    - the armed empty queue's openers are two form buttons and a select
      chip, the canvas's choice (D13);
    - a control is known by its place on view, not by its item: after a
      notch of the wheel the item now under the pointer is the one lit
      (D14).
  - **How it is hosted**, the plan's decisions too:
    - a press acts as the button goes down, after the draw (D6);
    - the wheel and the keys stay the GUI's (D7);
    - a room's control that reaches into the nav or the banner's row keeps
      its cells (D15; the queue, which the cells draw after the room, lies
      over the room's words);
    - every script has a face on the chrome, the language's own as it was
      (D16).
  - **One look for each thing, the kit's.** The frame's faces draw with the
    kit's pieces (Translation notes). The strip and quick config keep their
    own guards in place of `Gate`. A lit select chip keeps its box, and its
    semibold words are cut to it.
  - **The plan, not the boards, where they part.** The boards draw an item's
    cover at its left edge and its lines a point lower. Here the cover is 4
    points in, as the Main board's words say, and the lines stand on
    16-point lines from the item's top. A dragged item shows its grip alone
    and keeps its length, where the board has all three verbs. The openers
    of the armed empty queue follow their hint's own lines: the board has
    them under a hint of two, and English takes one in Segoe UI.
  - **Fixed on the way, in egui only.** The queue's `clear` and its count
    are measured. In cells the Japanese title and `clear` overlap by a
    column, and in German, Polish and Russian the count of a dozen tracks
    is written over `clear`. The frame is unlit under the Playlists and Sonic
    path dialogs, the servers' modals and Add torrent's windows, where the
    cells' frame still lights (D17).
  - **Fixed on the way, in both faces.** A drag whose release was lost ends
    at the next press (D18; track-actions.md clause 18).
  - **Where the two faces part**:
    - the banner's row, and the nav's target;
    - the queue's items, which stand half a row higher here;
    - the queue's count, which gives way to `clear`;
    - the queue's thumb, which has no ends to press and is as long as the
      view's share, 20 points at least (the cells size theirs by the bar's
      rows, three to an item);
    - the modals under which the frame still lights in cells (clause 5);
    - a right press on an item while the server menu is up: it opens the
      item's sheet in cells, and does nothing here;
    - a room's word that runs on past the queue's rule: in cells it shows,
      and takes its press, wherever the queue has no song; here the panel
      covers it;
    - while a grip is held: in cells the room's rows light under the
      pointer, the wheel goes by where it is, and another button ends the
      drag (the right one opens the sheet too); here none of that happens,
      and the wheel scrolls the queue. A held thumb differs in the wheel
      alone;
    - a grip pressed as the view moves from under it: in cells it holds the
      song that was on screen, here none.
  - **What the live tour and the reviews mended**, before the change was
    merged:
    - lines centred by their whole height stood about a point low in Segoe
      UI, and the feet of their letters were cut off: the banner's under its
      row, Settings' at the bar, an album's under the next item's fill
      (clauses 7 and 9);
    - the second of two presses on a remove, in one spot, played the song as
      the queue came to fit (clause 9);
    - a word of Manage servers that ran under the queue cut into its items
      and took their presses, and one that ended in the air before its rule
      lost its last letter (clause 6);
    - a press as the track changed acted on the song the view had gone to,
      not on the one that was on screen (clause 10);
    - a drag within one pass was lost, and one let go in the mini player
      moved a song (clauses 6 and 10);
    - under the quit's gate a press worked a frame that did not light
      (clause 10);
    - a line that came up under a still pointer stayed dim, and after the
      mini player the frame lit where the pointer had been (clause 10);
    - while a grip or the thumb was held, the arrow showed over the room,
      whose rows lit (clause 10);
    - a pixel's row over the bar, in some sizes of window, was nobody's;
    - of two clicks made while the window was still blank, the second went
      to the room the first had left;
    - symbols in titles were boxes, and a line break in a tag cut it there
      (clause 11).
  - **Looks left as they are**:
    - nothing dims under a modal yet (R3, which Q-B above answers);
    - the Recently played list is the cells', hung under the egui chip. Near
      the bar it hangs higher, over the openers' foot, so that it shows all
      its songs, or five of them (D19).
  - **Left for the owner, drawn as the code behaves**: the open questions
    above.
