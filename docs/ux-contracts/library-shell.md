# The Library's frame

| | |
|---|---|
| **Design of record** | The GUI's own: the columns, the banner's row and the looks have no record elsewhere in the family. `src/gui/mod.rs` (`draw_frame`'s Library arm, `draw_nav`, `draw_capture_banner`) and `src/gui/queue.rs` at `1746568d` (2026-11-28); the nav has since moved whole to `src/gui/nav.rs`. Its egui face (clauses 6–11) is the "Library Screen in egui" canvas (2026-11-30): Main.dc.html's AIR ROW, NAV, QUEUE PANEL and TOOLTIP patterns, the Nav, Queue, Floor and Wide boards, and the owner's rulings of 2026-12-01 and 2026-12-03; `src/gui/middle.rs` and the faces it hosts, hung on the chrome's pass by `src/gui/chrome.rs`. Files' egui face (clauses 12–17) is the same canvas's Main.dc.html ROOM HEAD, CONTROLS and ROWS patterns and its RoomHead, Rows, Density, Floor and Wide boards, with the owner's answers of 2026-12-08: `src/gui/files.rs` and `src/gui/files/egui_view.rs`, the room's slot in `src/gui/middle.rs`. On a connected server it adds the RoomHead board's read-only crumb and the Rows board's marks of copies, with the owner's answers of 2026-12-21: `src/gui/keep_doors.rs` says what the spot and the marks show. Its other rooms add the same there, and a card of theirs its copy's state, by the note on the Albums board. The list rooms' egui face (clauses 29–35) is the same canvas's Lists and Artists boards and its RoomHead board's line one, the Albums and Moods boards for the strips' lines, and Main.dc.html's CONTROLS and ROWS patterns, with the owner's answers of 2026-12-15: `src/gui/library.rs` and `src/gui/library/egui_view.rs`, which draw what Files' face draws too with `src/gui/browse/egui_view.rs`. The walls' and the album's page's egui face (clauses 36–43) is the same canvas's Albums, Artists and AlbumTracks boards, its Moods, Wide and Floor boards for the grid, and Main.dc.html's CONTROLS and ROWS patterns, with the owner's answers of 2026-12-15: `src/gui/albums.rs` and `src/gui/albums/egui_view.rs`, on the same shared face, and `src/gui/window/covers.rs` for the covers' sharper copies. Search's egui face, the same canvas's Search board on the same shared face, is search-room.md's to tell (its clauses 31–37). The scrim under a modal (clauses 18–19) is the owner's rulings 2, 3, 4 and 9 of 2026-12-01 and his answers of 2026-12-09, as the canvas's Moods, Playlists, AutoDJ, Discover and PeerRecs boards draw it under the cells' modals: `Gui::dims_the_window` in `src/gui/mod.rs`, the scrim in `src/gui/chrome.rs`. The modal layer's egui face (clauses 20–28) is the same canvas's TrackSheet, SheetLayers and PeerRecs boards and its Queue board's Recently played list, with the owner's rulings 2, 3, 4, 5 and 9 of 2026-12-01 and his answers of 2026-12-09: `src/gui/actions/egui_view.rs` (Open elsewhere's list in `links.rs` beside it) and `src/gui/dj/egui_view.rs`, their slots `actions::sheet_slot` and `dj::recent_slot`, hung on the chrome's pass with the frame. |
| **Server API** | None of its own. The rooms, the queue and the picks ask what their own contracts say. |
| **Already in this repo** | All of it: this contract is extracted from the code, its egui face with it. It owns where the frame stands and how it looks. What stands in it has its own contracts. The nav's rooms, rows and rise: library-rooms.md clause 37, discovery-page.md clause 2, peer-recommendations.md §1.1. The queue: track-actions.md clauses 17–22, multi-server.md clauses 32–34. The DJ's badges and the armed empty queue: auto-dj.md clauses 16, 60 and 62. An armed pick: sonic-path.md clauses 4 and 10–13, auto-dj.md clauses 4 and 65, discovery-page.md clause 14, peer-recommendations.md §1.1.9. Files' bar: browser-top-bar.md. Its rows' verbs: track-actions.md entry point 1 and clauses 5–6. Its door: add-from-youtube.md clause 30. Keep a copy's word, states, keys and marks on a connected server: discovery-page.md clauses 113, 153–155, 157, 158, 161 and 162. Its offline words: multi-server.md clause 13 and its log of 2026-09-20. The list rooms' lists, strips, genre source and mood filters: library-rooms.md clauses 1–6, 10–15 and 21–38; their bar, their rows' verbs and their offline words: Files' contracts. The walls, their cards, their keys and the album's page: library-rooms.md clauses 2, 3, 6–12, 30, 31, 35 and 38, their bar browser-top-bar.md, the album's head and the order it gives way in discovery-page.md clauses 155 and 156. Search, whole, its egui face with it: search-room.md. The modals the window dims under (clause 19) do what their own contracts say: the track sheet track-actions.md's, the mood filters library-rooms.md clause 32's, the others their rooms' (playlists.md, sonic-path.md, auto-dj.md, discovery-page.md, peer-recommendations.md, add-from-youtube.md, add-torrent.md, multi-server.md). What the modal layer draws does what its own contracts say too: the sheet and its layers track-actions.md clauses 1–16 and 23–31, peer-recommendations.md §1.9 and discovery-page.md clauses 102 and 140; the Recently played list auto-dj.md clauses 8, 16 and 68. |
| **Status** | Extracted and its egui face built 2026-12-03. In the window egui draws the frame round every room, and inside it Files (2026-12-08), the six list rooms, Artists, Genres, Recent, Rated, Last played and Most played, at their lists and inside a genre (2026-12-15), the Albums room's wall, an artist's wall and an album's page opened from either (the same day), and Search with all its drill opens (2026-12-17, search-room.md); and since 2026-12-22 all of them on a connected server too. The other rooms are still cells: each gets its egui face in a change of its own. In the window the whole window dims under a modal, on every screen (2026-12-09), and the track sheet, its layers and the empty queue's Recently played list are egui's (the same day); the other modals are still cells. |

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
  It stays as the same server comes back, and goes with the server or the
  account, as what is chosen for a sonic path does (sonic-path.md, States &
  flows) *(2026-12-22)*.
- **Key hints on**: the tips line takes the window's last row. The bar,
  Settings' line and the foot of the queue stand a row higher.
- **A short window**: the nav's rooms rise, so that Settings stays alone on
  its row (clause 3), and the queue shows fewer rows (clause 4).
- **Another server**: the room that is up opens afresh on it. A room left
  under Stats, Now Playing, Admin or the MP3 Player does so as the Library
  comes back, by whatever door, and once; the Library never comes over
  another screen for it. Where the same server came back, a room left so is
  opened only if its list was still on its way; any other is not opened
  again. A room the new session has not gives way to Files *(2026-12-22)*.
  What was asked of the server left fills nothing on this one, a folder no
  more than a list *(2026-12-22)*.
- **Something failed**: only the wait that it answers ends, and all else on
  its way stays so (clause 44) *(2026-12-22)*.
- **A peer's session**: the nav leaves out the rooms a peer has not
  (library-rooms.md clause 37). What the others say there besides, their
  read-only, Keep a copy's word and the copies' marks and states, is in
  clauses 13, 15, 30, 37, 38 and 40.
- **A modal, a sheet or a hung list up**: the frame stays drawn under it
  (clauses 5 and 10). In the window the whole window dims under a modal
  or a sheet, but not under a list that hangs (clause 18), and the track
  sheet, its layers and the empty queue's Recently played list are drawn
  by egui over it (clauses 20–27).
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
   pick go (sonic-path.md clause 12, auto-dj.md clause 65), and with it
   whatever is being typed in the room, a filter or Search's box, which
   goes first *(2026-12-17, every pick; search-room.md clause 7)*. Its
   tooltip is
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
   use is absent. Its key is as dead as its row, on every screen: on Stats
   or Admin it leaves the tab as it stands *(2026-12-22)*.

### The queue panel

4. **The panel**, while the queue is open:
   - **The head**, on row 2: `QUEUE`, dim, from column W−32. While there
     are rows, `clear` two blank columns after it (track-actions.md clause
     20), and at the right, ending on column W−3, the count and the total
     time, dim: `12 tracks · 47:13`, or the count alone where no row has a
     length. Both are measured in cells, so a title of wide letters moves
     `clear` by the cells it takes. The count keeps at least a blank column
     from `clear`: where it would come nearer, the length goes, and where
     the count alone still would, it is left out whole (multi-server.md
     clause 34). Under them a dim `─` rule on row 3, columns W−32 to W−2.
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
     hover under every modal that dims the window (clause 19 names them),
     and no tooltip of it ripens there. It loses its hover under the
     Library's lists that hang and quick config too, and no tooltip of it
     ripens under them either (2026-12-10). Under the server menu it still
     lights where the pointer is.
   - **Under the quit's gate** (mp3-player-screen.md clause 57), which lays
     no catcher over the window, the frame lights and a left press works
     it, but not on the gate's own box, where the press is the gate's
     *(2026-12-22)*.
   - **The keys** never ask where the pointer is: they are those of the
     field being typed in, a room's filter or Search's box (search-room.md
     clause 2), else the queue's while it holds them (track-actions.md
     clause 19), else the room's.

### Drawn by egui in the window

6. **In the desktop window, egui draws the frame** (the nav, a pick's
   banner and the queue panel) in the Studio look of the canvas, round
   every room. The room between them is the cells' until it has an egui
   face of its own: Files has one (clauses 12–17), and so have the six list
   rooms at their lists and inside a genre (clauses 29–35), the walls of
   covers and an album's page, in the Albums room and inside a list room
   (clauses 36–43), and Search (search-room.md clauses 31–37), whoever's
   server is browsed *(2026-12-22: on a connected one they were the
   cells')*.
   - **Where it stands.** In the cells' own columns (clause 1), at any
     window size and scale. The figures below are points at the window's
     opening size, 100×30 cells of 8 by 16 points.
   - **Its layer.** The frame is a part of the GUI's chrome, beside the
     strip and the bar. egui draws the chrome in one pass at the end of
     each draw, once the cells have registered all that stands over it.
   - **Never blanked.** A cells modal, a cells sheet or hung list, or a
     cells tooltip keeps its own cells: the frame's paint is cut round it.
     The egui sheet, its layers, Open elsewhere's list and the Recently
     played list keep no cells: they lie over the frame (clauses 20–27). A
     modal dims the whole window round it, a list that hangs does not
     (clause 18).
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
     of `clear` they give way: first the time, then all of it. The words
     stand where 13-point words stand by their capitals on the 20 points
     from the head's top, the band of line one in every room egui draws
     that has one (clauses 12, 29 and 36; Search has its field there, and a
     line one only with no session), so beside that line while no pick's banner
     stands (under a banner the room's line one is a row lower): `clear`
     and the count on that baseline, QUEUE centred with `clear`. A
     hairline under the head (y 52).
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
      registries, and none while the server menu or quick config is up, or
      while a window of the egui modal layer stands (clause 28).
    - **A left press** acts as the button goes down, and once, a quick tap's
      too. It belongs to the control it came down on, wherever the pointer
      went before the pass ended; the strip also asks where the pointer
      stood by then. In the queue it acts on the song that was on screen as
      it came down, as in cells, though the view has moved since; but a grip
      takes hold of no song that the view has moved from under it. After the
      draw a press goes the way of one in cells: a drag that still stands is
      dropped, the keys are handed back from the queue (clause 5), and its
      act runs. A press on the frame's bare ground does the first two alone.
    - **What comes up under a still pointer**, or moves there, lights at
      once, with no move of the hand: an item's verbs, the nav as a popup
      goes from over it, a room's rows or a wall's cards as a strip's line
      comes or goes over them (clauses 29 and 36).
    - **A right press** on those cells is the chrome's. Anywhere on an item
      it opens the item's sheet, unless a modal is up. Elsewhere it does
      nothing. It hands no keys back.
    - **A middle press, the wheel and the keys** are the GUI's, as in cells.
      How far the queue is scrolled is kept by the model alone
      (`ListView`): the wheel, the keys and the thumb all move that one
      view.
    - **Dead and unlit** under any modal, sheet or hung list of the
      Library's, the server menu and quick config, and dimmed under a
      modal, with the whole window, the strip and the bar too (clause 18).
      Nothing of the frame lights, shows the hand, hangs a tooltip or takes
      a press there. That holds under the server menu, where the cells'
      frame still lights, too (clause 5). A room egui draws, whether
      Files, a list room, a wall, an album's page or Search, is a part of
      the frame here.
    - **Under the quit's gate** (clause 5) the frame lights and a left press
      works it beside the gate's box, as in cells; under the box nothing of
      it lights. A right press opens no sheet there.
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
      included. The banner's names a key, and so does the close of a window
      of the modal layer (clauses 20 and 23), each only while key hints are
      on; a star's says Rate (clause 21).
    - **Faces.** Words are in the system's UI face and figures in the
      monospace, each measured in the face in use. In every language the
      chrome also has the cells' two symbol faces, and a face for kana, one
      for hanzi and one for hangul, where the system has them, the
      language's own script first: a title is in whatever script it was
      tagged in, and has the symbols it was tagged with (☯, ★). Their
      letters stand centred on the capitals beside them. The semibold is
      the UI face's own, a file beside it or, on a Mac, whose one file has
      every weight, that file at the semibold's weight (2026-12-22). A
      Linux's UI face is Noto Sans, or else DejaVu Sans, wherever Debian,
      Ubuntu, Fedora, Arch and Alpine keep it, and the semibold is of the
      same family: its bold where the packages leave the semibold out
      (2027-01-01). Where a system has no semibold at all, the regular
      stands for it, its words as plain as the rest. The semibold sets
      kana, hanzi and hangul in each of those faces' bolds, where the
      system keeps one and its semibold is a heavier file than its UI
      face's, each just ahead of its own regular (2026-12-10). A bold
      stands on the semibold's capitals as its regular does on the UI
      face's: where those two are of one family, no name moves as its row
      lights (2026-12-22). A Mac's bolds are not asked: a name in kana,
      hanzi or hangul keeps its regular letters there beside the semibold's
      Latin (2027-01-01). The pages under the chrome (Stats, the MP3 Player,
      Admin) and the setup wizard have the same faces (2026-12-22).
    - **Words too long for their place** are cut with an ellipsis, in any
      language: a name in the nav, a title, an opener.
    - **A tag's line breaks** and other control characters are not drawn, as
      in cells, on the bar's card too. The selector after a symbol that asks
      for its picture is dropped with them.

### Files drawn by egui

12. **Files** is drawn by egui in the window, inside the frame and a part
    of it, whoever's server is browsed *(2026-12-22: a connected server's
    was the cells')*.
    - **Where.** In the room's columns (clause 1), from the row over its
      first to the bar. With T the top of the room's first row (y 32, or
      48 under a pick's banner), line one is T−4 to T+16, line two T+20 to
      T+44, and the rows run from T+48 in whole rows of 20 points: 16 at
      800×480, 11 at 800×384, 10 there with key hints on, and 32 at
      1280×800. What is left above the bar is ground. Nothing the room
      paints leaves its part, at any size or scale (a wall's has the
      nav's air at its left too, clause 37).
    - **Right edges.** The count, the verbs and the open filter end 8
      points in from the room's right (x 504 at 100 columns with the queue
      open). The rows end 10 points in, the thumb's room, whether the
      thumb stands or not, so nothing at a row's end moves as the list
      comes to fit.
13. **Line one.** Back, a chevron in a 20-point slot at the room's left,
    dim, in the text colour under the pointer, where there is somewhere
    to go (browser-top-bar.md clause 1). The crumb 4 points after it, or
    at the room's left without it: "Files", a small solid chevron, the
    path, in 13 points, dim, the last folder in the soft ink; at `/`, the
    top of a server of several libraries, "Files" alone, soft. The count
    at the right: `n items`, or `n of m` under a filter, its figures in
    the monospace, dim. While a folder lists there is none, and the line
    stands as though it had gone (browser-top-bar.md clause 3). Add from
    YouTube's door word stands 24 points after the crumb, in its tone
    (add-from-youtube.md clause 30); under a modal, a popup or the quit's
    gate it keeps its place, drawn at rest, and takes no press. Short of
    room, measured in points: with the door the count goes first, where
    less than 8 points would stand between it and the word; then the crumb
    is cut from the left, to 96 points at the least, the word ending 8
    points in at the latest; then the word goes and the line is the plain
    one. Without the door the count stays and the crumb is cut 16 points
    before it. The word has the room of the wider of its two faces, the
    semibold it lights in and the regular it rests in, so the pointer on
    it moves nothing and cuts nothing *(2026-12-22: it was the semibold's
    alone)*. A cut drops "Files ▸" whole first, an ellipsis in its place,
    then the path's first letters, each whole. Disconnected, "Files"
    alone, dim.
    - **On a connected server** *(2026-12-22)* the crumb ends in
      " · read-only", dim, right after its last word, in every folder and
      at `/`. In a folder below a library's top Keep a copy's spot stands
      where the door would, 24 points after that: its word, or how the
      folder's own copy stands (discovery-page.md clauses 153–155). The
      word and `copying…` are in the accent; `kept` is in the ok green and
      `yours` dim, each behind the kit's check; `waiting` and `stopping…`
      are dim; `failed`, `stopped` and `refused` are in the gold behind
      "! ". In all else it is the door's spot: its room, the text colour,
      the semibold and the hand under the pointer, no tooltip, and at rest
      with no press under a modal, a popup or the quit's gate. The line is
      planned with the widest of all that may stand there, the word and each
      state, so nothing else on it moves as a copy starts, runs and is kept,
      with no press between. A hidden word (discovery-page.md clause 153)
      leaves its room blank, so nothing on the line moves as a row is picked
      up.
    - **Short of room there** read-only goes first, where less than 8
      points would stand between the spot and the count; then the count,
      the crumb and the spot, as with the door. On a line with no spot
      read-only goes where less than 16 points would stand between it and
      the count, which stays, and then the crumb is cut as without the
      door.
    - **While a folder lists there**, with no count to give way to,
      read-only stands only where it would beside a count of two figures,
      measured by the words for 10. So as the folder lands its count comes
      in at the right, where there is room for it, and neither read-only
      nor the spot moves; on a line with no spot a long crumb is cut for it
      then, as on your own server's. A count of fewer figures or more, or
      one whose word takes another form, can still let read-only in or put
      it out, where the room is that near.
14. **Line two**, while a session is up.
    - **The filter at rest**: a box 120 points wide and 24 tall at the
      room's left, however wide the room, a magnifier and "filter", dim;
      its edge brighter under the pointer, with the hand. A press opens
      the filter, as `f` does.
    - **Open**: the box runs the line to 8 points in, its edge in the
      accent, the text typed in the text colour, the input method's words
      underlined before the caret, a steady caret in the accent, and the
      clear, a cross, inside its right end; before a letter, the
      magnifier and the caret alone, with no placeholder. No verbs. A
      press on the text does nothing, and the arrow stays over it. A
      drill or a climb by the pointer closes it, as navigation does
      (browser-top-bar.md clause 24).
    - **Kept** (Enter): a box as wide as its words, the magnifier and the
      words in the accent's semibold, both in the text colour under the
      pointer, where a press on either opens the filter on them again;
      the clear inside; words past 192 points cut with an ellipsis.
    - **The verbs**, while the list holds tracks and the filter is not
      open: play, in the accent, queue all and shuffle, dim, each led by
      its mark, 4 points apart, ending at the count's right; under the
      pointer in the text colour and the semibold, with the hand, each as
      wide as it stands in that semibold, so none moves. Where they would
      come within 16 points of the filter, shuffle goes, then queue all;
      play stays.
15. **The rows.** 20 points tall from the room's left. A lead slot of 20
    points: the playing track's triangle in the ok green, where it plays
    from the server browsed *(2026-12-22)*: another server's song of the
    same path is another recording, and marks no row here; else, on a
    connected server, the mark of the row's copy where it has one
    *(2026-12-22)*; else a folder's outline, dim; else nothing. The name
    24 points in, 13 points: `..` dim at rest, the others in the text
    colour, the playing one in the ok green and the semibold. A track's
    length at the right, 8 points in, in the monospace, dim, on the name's
    baseline. At rest every name, a folder's and `..` too, ends 8 points
    before the room of the wider of its length and "99:59", so that names
    stand cut alike down the list and nothing moves as the pointer comes
    and goes.
    - **A copy's mark** (discovery-page.md clauses 113 and 162) is the
      kit's, 12 points on the slot's middle, its shape and its ink by how
      the copy stands (docs/ui-kit.md, Glyphs). It keeps its ink however
      the row stands, under the pointer and the ring too. It is no
      control: the row under it lights and takes the press, left or right.
      The slot has a tooltip, the state's words alone.
    - **Under the pointer** the row takes the raised fill and its name the
      semibold. A track that is not the cursor's, with no pick armed,
      shows its four verbs in the length's place, 20 points each, 4 apart,
      the last 2 points in — play now, add next, add to the end, the
      sheet's three dots — dim, the text colour under the pointer, the
      name cut 8 points before them. The row stays lit while one of its
      verbs takes the press.
    - **The keyboard's cursor**, only while it holds it: the raised fill
      and the accent's ring over the row, the name in the semibold, a
      playing row still green; no verbs on it. Under the pointer and on
      the cursor `..` turns to the text colour, as every name.
    - **The thumb** at the room's right while there are more rows than
      fit, as the queue's (clause 9): 6 points wide beside the rows, as
      long as the view's share, with no ends. It moves the list by whole
      rows.
16. **While the room has no list.**
    - **Listing**: the kit's searching shape, ten unlit segments, and
      "listing…" in the accent on the first row.
    - **Empty**: "(nothing here)", dim, there. A filter that leaves only
      `..` below a library's root puts the same words on the row under
      it, where the room holds two rows (browser-top-bar.md clause 30).
    - **With no session** line one is "Files" alone, dim, and there is no
      line two. 24 points under T, "reaching the server…" in the accent
      while a connect is out; or the server's offline words in the gold
      behind "! ", the hint dim 48 points under T, each cut with an
      ellipsis 8 points in from the right, and Try again, the tall
      primary, 76 points under T; or, with no server saved, the words
      saying so, dim, and Add a server, the tall primary, which opens the
      servers' add form (multi-server.md clause 13 and its log of
      2026-09-20). A button is as wide as its words want, never wider than
      the room less 8 points, and lights in the hot accent with the hand.
      No key works the rows that were there, in either face, until the same
      server is back *(2026-12-17)*.
17. **The pointer and the keys in Files.** Clause 10 holds for the room:
    under the servers' add form and Add torrent's windows too it is dead
    and unlit, and under the quit's gate a left press beside the gate's
    box works it.
    - **A press on a row** plays, opens or climbs as Enter does; on a
      verb it does that verb. It acts on the row that was on screen as
      it came down, and on nothing where no row stood there or that row's
      entry has gone from its place since (a folder opened, the filter
      narrowed, the folder listed again).
    - **A right press** anywhere on a track's row, its verbs too, opens
      its sheet, but not while a modal or the quit's gate is up. On a
      folder, `..`, the head or the ground it does nothing.
    - **The wheel** over the room moves the list a row a notch. The list's
      only scroll is the model's: the wheel, the keys and the thumb move
      that one view.
    - **The keys** are the cells' (browser-top-bar.md; the list-cursor
      law, docs/ui-kit.md), `C` and, on a connected server, `c` among them
      (discovery-page.md clauses 157 and 158), and the ring follows the
      keyboard's cursor.
    - **The open filter's caret** is where the input method floats its
      words. While a modal is up the caret is the modal's: there is none
      under a song's sheet, save in its picker's New playlist field, where
      the input method floats its words (clause 24), and under Add from
      YouTube's window it is the window's link field. There is none under
      quick config or the empty queue's Recently played list either, which
      have every key *(2026-12-17, in both faces; auto-dj.md clause 58)*.
    - **Tooltips** are words alone (clause 11), on back, the filter at
      rest, the clear, the three verbs and a row's four, each naming its
      key while key hints are on; the sheet's dots name none, and nor does
      a copy's mark (clause 15). The crumb, the count, the door's word,
      Keep a copy's and the state in its place, a kept filter's words, the
      rows, the thumb and the tall buttons have none: their words or their
      places say it.

    `MSTREAM_WINDOW_CELLS=1`, a terminal and the frames before the window
    exists keep the Library's frame, Files, the list rooms, the walls, the
    album's page, Search and the modals in cells, as clauses 1–5 and the
    rooms' and the modals' own contracts tell it.

### The list rooms drawn by egui

29. **Artists, Genres, Recent, Rated, Last played and Most played** are
    drawn by egui in the window at their lists, and so are a genre's songs,
    inside the frame and a part of it as Files is (clause 12), whoever's
    server is browsed *(2026-12-22: a connected server's were the cells')*.
    A connected server has the first three of them (library-rooms.md
    clauses 23 and 37). An artist's wall and an album's page inside these
    rooms have faces of their own (clauses 36–43). The room goes from one
    face to the other as the drill moves: a press aimed at an artist's row,
    heard as the wall came up in the list's place, does nothing.
    - **Where.** Files' columns and bands: line one T−4 to T+16, line two
      T+20 to T+44. Then the lines kept for the strips (clause 32), 20
      points each from T+48, and under them the rows, whole rows of 20
      points down to the bar. What ends at the right ends where Files'
      does.
    - **The strips' lines.** One line is kept wherever a strip could stand:
      in a room that offers the mood filters (library-rooms.md clause 30),
      and over Artists or Genres with 25 names or more, counted before any
      filter. A line whose strip does not stand is blank ground and takes
      no press. So no row moves as a mood is chosen or let go, nor as a
      filter leaves fewer than 25 names and the letters go. Two lines are
      kept only while the moods' strip stands over 25 names or more, the
      one place where choosing a mood moves the list, a line down
      (library-rooms.md clause 35); it moves at once, over the old rows,
      and back where the answer has fewer. Elsewhere none is kept: over
      Last played and Most played, a genre's songs, and with no session.
    - **The rows on view**, with no line kept, one and two: 16, 15 and 14
      at 800×480; 11, 10 and 9 at 800×384, and 10, 9 and 8 there with key
      hints on; 32, 31 and 30 at 1280×800. A pick's banner takes one more,
      as from Files.
30. **Line one.** At the room's list its name, 13 points in the semibold
    and the text colour, at the room's left, and the count at the right as
    Files' (clause 13): there but while the list is on its way with nothing
    on screen (browser-top-bar.md clause 3). Where the room offers the mood
    filters, `mood` 16 points after the name, dim, in the text colour and
    the semibold under the pointer, with the hand and no fill; a press
    opens the Filters (library-rooms.md clauses 31 and 32), which the cells
    still draw. Nothing on this line gives way: in every language the
    longest name, `mood` and a count of five figures stand whole, 16 points
    and more between the last two, at 100 columns with the queue open.
    - **On a connected server** *(2026-12-22)* the name of Artists, Genres
      and Recent ends in " · read-only", dim, in the regular, as Files'
      crumb does (clause 13), while the list is on its way too. No `mood`
      stands there: the filters are for your own server's lists alone
      (library-rooms.md clause 30). Short of room, 16 points kept before
      the count, read-only goes, then the count, and then the name is cut.
      Inside a genre line one says neither read-only nor anything of
      copies.
    - **Inside a genre**: the way back, one button, Files' back chevron in
      its slot of 20 points and "Genres" 4 points after it, both dim, both
      in the text colour under the pointer and the word in the semibold; a
      press goes back, as `h` does. Then a small solid pointer, 8 points
      after the word, and the genre's name 6 points after that, both in the
      text colour, the name in the semibold. The name alone gives way: cut
      with an ellipsis 16 points before the count, or 8 points in from the
      room's right while there is none. "Genres", as the word of every way
      back, has the room of the wider of its two faces, the regular it rests
      in and the semibold it lights in, so the pointer on it moves nothing
      and it is whole at rest *(2026-12-17: it was the semibold's alone, and
      a figure can be the wider in the regular, as "1" is in Segoe UI)*.
31. **Line two** is Files' (clause 14): the filter at rest, open or kept,
    and the verbs over a list that holds tracks, so never over artists or
    genres. A drill, or the way back, by the pointer closes the filter, as
    navigation does (browser-top-bar.md clause 24).
    - **The genres' switch** (library-rooms.md clause 27) stands in the
      verbs' place, ending at the count's right, over a list of genres on a
      server with both kinds, and not while the filter is open: 24 points
      tall, the strong edge round the panel's fill, Tags, Generated and
      Both in 12.5 points with a hairline between them. The kind on screen
      is raised, with a 2-point amber rule at its foot and its word in the
      accent; the others are dim, raised with their word in the text colour
      under the pointer. No word changes its weight, so nothing moves. The
      hand and the tooltip on all three, and a press on any asks for that
      kind. Its words have 10 points either side, or 6 in a language where
      10 would bring it within 16 points of the filter at rest; it is one
      width beside a kept one, whose words are cut so that its box ends 16
      points before the switch, 40 points of them standing at the least in
      every language.
32. **The strips**, on the lines kept for them (clause 29): the moods' on
    the first, the letters' on the next, or on the first while no mood
    stands.
    - **The moods'** (library-rooms.md clause 35), in 13 points, from the
      room's left: the moods and tags in the ok green, the level's word in
      the text colour, the dots between them dim. The words are one press,
      which opens the Filters, and light together in the text colour and
      the semibold. The clear, a cross in a 20-point slot 8 points after
      them, is dim, in the text colour under the pointer, with no fill; a
      press lets every mood go. The words are measured in the semibold, or
      in the regular where a script makes that the wider, so the clear
      stands still. Where they are too long for the room they are cut with
      an ellipsis, the clear ending 8 points in from the room's right, and
      only then have they a tooltip, all of them.
    - **The letters'** (library-rooms.md clauses 10–13): `#` and A to Z in
      12.5 points, side by side from the room's left to 8 points in from
      its right, each a 27th of that, no less than 12 points wide nor more
      than 20, and the line's height. A letter some row starts with is in
      the text colour, the others dim. Under the pointer any of them is
      raised, in the text colour and the semibold, with the hand, and after
      the dwell its tooltip names the letter a press lands on.
33. **The rows** are Files' (clause 15), under the kept lines, with the same
    thumb and the same ring. A song's row is Files' whole: the playing
    triangle, or on a connected server the mark of its copy *(2026-12-22)*,
    "artist - title", the length, and its four verbs under the pointer, on
    this list's entry.
    - **An artist's row** is its name alone, 24 points in.
    - **A genre's row** is its name and, 5 points after it, its songs'
      number, "(9)", dim in the monospace at 12 points. The gap is measured
      from the name in the semibold however the row stands, so the number
      never moves, nor brightens as the row lights. Only what the server
      counted is set so: brackets that are a name's own stay in it. A name
      too long is cut before its number, which ends 8 points in from the
      row's end.
    - Neither has a lead, a length, a verb or a right press, and a name
      with no number runs to 8 points short of the row's end.
    - **`..`** leads a genre's songs, dim at rest, the way back; at a
      room's list it is hidden, as in cells.
34. **While the room has no list** it says so as Files does (clause 16), on
    the first row under the lines kept, line one and line two and a
    standing mood's strip over it.
    - **On its way**: the searching shape and "listing…". How long the list
      will be is not known yet, so where a line is kept for the letters
      alone it comes with the list, whose rows start a line under where the
      wait stood. A mood's new list leaves the old rows and their count up
      until it lands (library-rooms.md clause 34).
    - **Empty**: "Nothing here yet", dim; or "(nothing here)" where a
      filter or a mood leaves nothing (library-rooms.md clause 38). A
      filter that leaves only `..` in a genre puts "(nothing here)" on the
      row under it, as in Files.
    - **With no session** line one is the room's name alone, dim, over what
      Files says then (clause 16), whatever was left, a list, an artist's
      wall or an album: no line two, no strip and no line kept for one.
35. **The pointer and the keys** in the list rooms are Files' (clauses 10
    and 17), over the list on screen; over a wall or an album's page there,
    clause 43's.
    - **A press on a row** acts on what was on screen as it came down, and
      on nothing where the list has changed since: a genre opened, a
      letter typed into the filter, the other kind's genres, another room.
      The answer to a mood is the same list with other rows, so a press
      then goes to the song or the artist it came down on where that still
      stands in its place, and else to nothing.
    - **Under the Filters** (library-rooms.md clause 32), opened from line
      one or from the strip, the room is dimmed, dead and unlit, as under
      every modal.
    - **Tooltips**: a letter's and the switch's name no key, for they have
      none. `mood`, "Genres", the moods that stand whole, their clear, an
      artist's row and a genre's have none.

### The walls and the album's page drawn by egui

36. **The Albums room's wall, an artist's wall inside a list room, and an
    album's page opened from either** are drawn by egui in the window,
    inside the frame and a part of it as Files is (clause 12), whoever's
    server is browsed *(2026-12-22: a connected server's were the cells')*.
    An album opened from a search stays in Search, whose own face draws it,
    with the rows of this one and its line one's words (search-room.md
    clauses 22, 34 and 35) *(2026-12-17: it was the cells')*; one opened
    from Discover opens in the Albums room (discovery-page.md clause 61),
    so its page is this one. Between a list, a wall and an album's page the
    room goes from one face to the next as the drill moves, and a press
    aimed at what stood there before does nothing.
    - **Where.** Files' columns and bands: line one T−4 to T+16, line two
      T+20 to T+44. On a wall the lines kept for the strips, 20 points each
      from T+48, then the cards to the bar. An album's page keeps no line:
      its rows run from T+48 and are as many as Files' (clause 12).
    - **The strips' lines** are kept by the list rooms' rule (clause 29): on
      the Albums room's wall one wherever a strip could stand, where the
      room offers the mood filters or the library holds 25 albums or more,
      counted before any filter; two only while the moods' strip stands
      over 25 or more; none on an artist's wall. So no card moves as a
      filter is typed. While the list is first on its way nobody knows how
      long it is, so only the moods' line is kept, and the cards can start
      a line under where the wait stood.
    - **A page of cards** is as many whole columns and rows of cards as
      stand there, a card 96 points wide and 132 tall, with 16 at the least
      between two columns and 8 between two rows: across, 3 at 800 points
      with the queue open and 5 with it folded, 7 and 10 at 1280; down, 2
      at 800×480, 1 at 800×384, 4 at 1280×800 and 6 in a window maximized
      at 1920×1080. Key hints, a pick's banner and the strips' lines each
      take their own from the height, and at 800×480 two lines kept under
      either of the first two, or one or two under both, leave one row: 3
      cards with the queue open, 5 with it folded. A row that a window's
      rounding leaves less than a pixel short is a row.
    - **The columns** start at the room's left and share what is left over,
      so that the last ends 8 points in, under the pager's end. The rows
      are 16 apart, and where that would leave out a row that fits with 8
      between them they close up as far as it needs, the last ending on
      the bar's top. Each card starts on a whole pixel.
37. **A card**: the album's cover in 96 points square, its corners rounded
    by 3, a hairline square in the strong edge until there is a picture or
    where the album has none; its name on the 16 points that start 4 under
    the cover, 13 points, in the text colour; and the line under it on the
    next 16, 12.5 points, dim. What the two say is the cells'
    (library-rooms.md clauses 7 and 8): on the Albums room's wall the year
    and the artist, on an artist's the year alone, and the artist only
    where the album is another's. Each is one line, cut with an ellipsis at
    the cover's width.
    - **On a connected server** *(2026-12-22)* a card whose album has a
      copy says how that stands on the second line, in place of the year
      and the artist (discovery-page.md clause 162). The words and the ink
      are line one's (clause 13), at the line's 12.5 points: "! " before
      the three troubles, and the kit's check, 10 points, before `kept` and
      `yours`, the word 6 after it. A cancelled copy says so too, dim,
      where on line one it leaves the word. The state keeps its ink however
      the card stands, under the pointer and the ring too, and stands while
      the cover is on its way. It has no tooltip and is no control: a press
      on it opens the album, as anywhere on the card.
    - **Under the pointer** the card stands on a raised tile with corners
      of 3, its name in the semibold, with the hand.
    - **The keyboard's card**, only while it holds it: the same tile with
      the accent's ring, the name in the semibold, pointer or no pointer.
    - **The tile** reaches 6 points past the card at its sides and its
      foot, and 4 over it, where line two ends; its foot stands on the
      bar's top where that is the nearer, and where the rows have closed up
      it stops at the tile under it. So its ring always closes inside the
      room. Under the first column it lies over the air at the nav's
      right, which is a wall's paint to that end; the nav's hairline stands
      clear of it. Nothing else of a wall is drawn there. The tile is
      paint: a press is the card's own box's.
    - **The cover's sharpness.** The player keeps a picture of 128 pixels of
      every cover. Where a card wants more, as at 150 %, the window makes a
      copy at the card's own size from the picture the server sent, off the
      thread that draws, and the smaller one stands until it is made. Only
      the covers on view are asked for. Of the copies that left the view a
      page's worth is kept, and no more than 16 MB, so a page turned back
      is sharp at once.
38. **A wall's line one.**
    - **The Albums room's**: "Albums", 13 points in the semibold and the
      text colour, at the room's left, and the count 16 points after it,
      dim, its figures in the monospace. The pager ends 8 points in from
      the right: back's chevron and its mirror in slots of 20 points, and
      `page/pages` in the monospace, dim, 4 points from each. Its words
      have the room of the widest page, so the arrows move only as the
      number of pages does. An arrow with a page that way is in the accent,
      and under the pointer in the text colour with the hand; the other is
      dim and takes nothing. The pager stands while there is a card to
      page.
    - **`mood`**, where the room offers the filters, looks and works as the
      list rooms' (clause 30). It ends 116 points in from the room's right,
      clear of a pager of two digits a side, and a wider one pulls it to 24
      points before its back arrow. Whatever the wall holds it stands.
    - **The count gives way** to them, 16 points kept: it is cut between
      its runs or inside its words, never inside a figure, the ellipsis
      after what stays ("1234 из…"), and its first figure always stands.
    - **An artist's**: the way back, "Artists", the small pointer and the
      artist's name, as a genre's head has them (clause 30), the count 16
      points after the name, and the pager. Short of room before the pager,
      16 points kept, the count goes, then the way back shrinks to its
      chevron, its word and the pointer going together, then the name is
      cut. No `mood`.
    - **On a connected server** *(2026-12-22)* an artist's wall has Keep a
      copy's word, or how the copy of all they made stands (discovery-page.md
      clauses 153 and 154), 24 points after the count, or after the name
      where the count has gone, looking and working as on Files' line
      (clause 13). It goes last of all: the name is cut to 96 points first.
      The pager keeps its 16. With a card held the word is hidden and its
      room stands blank. There is no word before the albums have landed,
      for only they say whether one of them is the artist's own; how a copy
      stands is said as soon as it is known. So the line is laid out once more as
      they land. The Albums room's wall has neither, and no wall says
      read-only.
39. **Line two and the strips.** Line two is Files' (clause 14), with no
    verbs on a wall, whose albums are no songs, and with Files' own over an
    album's songs. The strips are the list rooms' (clause 32), on the
    Albums room's wall alone; a press on a letter turns to the page that
    holds its first album.
40. **An album's line one**: the way back, one button, back's chevron and
    the word for the wall it goes to, "Albums" or the artist whose wall
    opened the album; 16 points after it the album's name and its credit,
    "Cassini — Vela", in the semibold and the text colour; its year after a
    dot, " · 2019", dim, its figures in the monospace; and the count at the
    right, as Files'. Short of room it gives way as the cells' line does
    (discovery-page.md clause 155), 16 points kept before the count: the
    count goes, then the year, then the way back shrinks to its chevron,
    the name then 24 points in; then the credit is cut, to 96 points at the
    least, and goes; then the name is cut. A credit that went whole gives
    the way back, the year and the count back as far as they fit without
    it. A credit the way back already names is said only once its word has
    gone.
    - **On a connected server** *(2026-12-22)* Keep a copy's word, or how
      the album's copy stands (discovery-page.md clauses 153 and 154), is
      24 points after what stands before it, the year or what is left of
      the line, looking and working as on Files' (clause 13). It goes last
      of all: the name is cut to 96 points first. The count keeps 8 points
      clear of it in place of 16, the word drawn or hidden, so the count
      does not come and go as a song is held. The word waits for the
      credit, and the line is laid out once more as the two come. The page
      does not say read-only.
41. **An album's rows** are Files' (clause 15), `..` leading them, with the
    same length, verbs, ring and thumb, and on a connected server the same
    marks of copies *(2026-12-22)*. A song is its number and its title. The
    number is in the monospace at 12 points, dim, at the right of a column
    that starts 24 points in and is as wide as the album's widest; the
    title 8 points after it. A filter moves no title, and an album whose
    songs have no number has no column. `..` starts where names start. A
    song of another artist's says him after its title, " · Orbit", dim, and
    the two are cut as one; the gap is measured from the title in the
    semibold, so the artist does not move as the row lights. The number and
    the artist keep their ink however the row stands. An artist the verbs
    would leave no letter of goes while they are up, in either face
    *(2026-12-17; search-room.md clause 23)*. Which number, and whose name:
    library-rooms.md clause 2.
42. **While there is nothing to show.**
    - **A wall's list first on its way**: line one is the name, an artist's
      behind the way back, with no count, no `mood` and no pager, but on a
      connected server how the copy stands, where that is known; no line
      two and no strip; and the searching shape and "loading albums…" on
      the cards' first 20 points. Where the list did not come, "Nothing
      here yet" is there instead, dim *(2026-12-22)*. A mood's new list
      leaves the old cards and their count up until it lands
      (library-rooms.md clause 34).
    - **A wall with no card**: "(no albums in the library)", dim, there, or
      "(nothing here)" where a filter or a mood left none, under line one,
      line two and the strips that stand, so the way back is on screen. The
      pager goes.
    - **An album's page**: the searching shape and "listing…" while its
      songs are on their way, with no count; "Nothing here yet" alone, with
      no `..`, where it holds none; and where a filter leaves only `..`,
      "(nothing here)" on the row under it, as in Files.
    - **With no session** the Albums room is its name alone, dim, over what
      Files says then (clause 16), whether its wall or an album was left.
      An artist's wall and an album in a list room are that room's
      (clause 34).
43. **The pointer and the keys** on a wall and an album's page are Files'
    (clauses 10 and 17).
    - **A press on a card** opens its album, and closes the filter. It opens
      the album that was on screen in that place as it came down, and
      nothing where another stands there since: a page turned by the wheel,
      a letter typed into the filter, a list that landed, or the other
      wall's fourth card in the place of this one's. A right press on a card
      does nothing, and a card has no verbs.
    - **A press on an album's row** acts on what was on screen as it came
      down, or on nothing, as in a genre (clause 35).
    - **The wheel** turns a wall a page a notch, and scrolls an album's
      rows.
    - **The keys** are the cells' (library-rooms.md clause 7), and go by the
      page this face shows.
    - **Tooltips** are the filter's, the verbs', the letters' and a cut
      strip's, as in the other rooms. A card has none, so a name cut under
      its cover is read whole on the album's page; nor has the way back,
      `mood`, the pager or, on a connected server, a card's state and Keep
      a copy's word. A mark on an album's page has its words, as in Files.

### The modal layer drawn by egui

18. **The scrim.** In the desktop window, while a modal that dims the
    window is up (clause 19 names them), the whole window lies under the
    scrim, rgba(9, 10, 15, .62), on whichever screen the modal stands: on
    the Library the strip, the nav, the room, the queue and the bar, their
    covers too. A modal dims only where it is drawn: one left standing off
    its room dims nothing.
    - **Bright over it**: the modal at full strength, and what stacks on
      it (a layer over the sheet, a list hung from a modal's row, the
      quit's gate, the modal's own tooltip). A modal that clears its room's
      width on its rows (docs/ui-kit.md, Modal) stands in its window, the
      cleared ground dimmed beside it.
    - **One scrim**: a page that egui draws (Stats, the MP3 Player, Admin)
      stays in sight under it, cut round a modal of the cells', and a modal
      of the page's own lays none while this one is up *(2026-12-22)*.
    - **Spared**: the window's last row while it carries the quit's
      countdown, or the tips, which then name the modal's keys (with key
      hints on, and always on the MP3 Player tab); and Peer recs' clip
      band while a clip is live, where no modal lies over its row
      (peer-recommendations.md §1.8.11), so a clip never plays out of
      sight of its attribution. No window of the modal layer lays its
      frame or its shadow on a row the scrim spares (clause 22).
    - **Laid by none** of the server menu, quick config and the quit's
      gate, nor by the lists that hang from a control: the empty queue's
      Recently played list, First song's list, Discover's tile lists and
      the taste menus, YouTube's song menu. The window beneath them is
      undimmed, lit or dead as clauses 5 and 10 tell it. Over the Library
      the lists and quick config leave it dead, and the tooltips the screen
      registered beneath are dropped, as under a modal (clause 19), so a
      control's own tooltip never ripens over the list it hung
      (2026-12-10).
    - **Paint alone**: it takes no press and claims none of the pointer
      (clause 19). A terminal, `MSTREAM_WINDOW_CELLS=1` and the frames
      before the window exists lay none: there a modal stands on the
      kit's `Clear` (docs/ui-kit.md, Modal).
19. **A press on the scrim** is the modal's, as in cells, modal by modal:
    each modal's own catcher takes every press off it, on the strip and
    the bar too.
    - **It closes** the track sheet and its lead form; the picker and Song
      Info, back to the sheet; the Playlists dialogs; Sonic path's menu
      and save prompt; the DJ's question, the DJ left off; the QR; and
      YouTube's and Add torrent's sheets (Saves here, the tags, the
      format, Saves to; Metadata, Destination, the matches, the chooser,
      the picker). The hand shows over it there.
    - **It does nothing** under the mood filters and Smart filters, the
      DJ's sheets and Seeds sheet, Based on, Keep a copy, the Copies list
      and Add from YouTube's window over Files, Where copies land, Into a
      folder, Choose a folder, and the servers' chooser, Quick Connect,
      form and remove confirm. No hand shows over it there.
    - **A list hung from a modal's row** closes alone on a press off it,
      its modal staying: the Seeds sheet's row menu, and Open elsewhere's
      list, which folds, the sheet staying, on the sheet's own rows and
      close too (clause 26), in either face.
    - **Under the egui modal layer** the catcher is the window's own
      (clauses 20–27), laid over the whole window as the cells lay theirs,
      and does as theirs does; the window's frame takes a press and does
      nothing, as their guard does.
    - **Beneath these modals** nothing lights or ripens a tooltip, in the
      terminal too: whichever screen is up draws without the pointer, and
      the tooltips it registered are dropped before the modals draw, so
      only a modal's own ripen. The Now Playing band, which lights by the
      App's own pointer, still does (now-playing.md clause 4).
20. **The track sheet** is drawn by egui in the desktop window, on the
    chrome's layer over the scrim, on whichever screen it opens: Now
    Playing's and Admin's too. Its window is 528 points wide and 148
    tall, and 28 more for each row it shows, centred on the whole window
    with 16 points kept on every side, its edges on whole pixels; in Peer
    recs it is held under the band's row (clause 22). The window's
    ground is the kit's: the lifted shadow, the panel's fill and a
    hairline in the strong edge. Inside its 24-point padding:
    - **The head**, 56 points: the cover, 56 points square with its
      corners rounded by 3, where the track names one, a hairline square
      until the picture lands, whose small copy the sheet asks of the
      song's own server where nothing has asked for it yet and that
      server can be reached (2026-12-10); 12 points after it the title in
      the 16-point semibold, the byline in the body, dim, and the file's
      spec in the monospace, dim, on rows of 20, 18 and 18 points. The
      rows stand whether or not their words do, so nothing moves as the
      server's full block lands or the picture decodes. Where the track
      names no cover the words start at the cover's place. The title is
      cut 40 points before the room's right, the close's room.
    - **The close**, on the title's row: the kit's cross in a 28-point
      square whose middle stands 8 points in from the room's right, dim;
      under the pointer raised, the cross in the text colour, and after
      the dwell its tooltip, "Close", with " — Esc" while key hints are
      on.
    - **The badge row**, 12 points under the head and 20 tall, all its
      words on one baseline: on your own songs the stars (clause 21) and,
      8 points after them, the rating in the monospace, gold ("3.5"), or
      "Rate", dim, while it has none; then the key, the tempo and Lyrics,
      16 points apart, dim, the figures in the monospace. A connected
      server's song then names its server, "from Stage Peer B", dim, and
      while it answers an ok LED 24 points after that and "online", dim,
      6 after the LED. Each stands only where it ends inside the row,
      whole, in that order, the next tried where one does not, as the
      cells drop them.
    - **The rows**, 12 points under the badge row, 28 points each, their
      words at 14 points, 12 in, cut with an ellipsis 12 short of the
      row's end. The keyboard's cursor, which stands from the open on
      Play now (on a lead's form where track-actions.md clause 28 puts
      it), is the raised fill and the accent's ring; the row under the
      pointer the raised fill and the
      hand; both set their words in the semibold. Keep a copy… and Get
      it are in the accent; Open elsewhere… is in the accent's semibold
      while its list hangs, and the list then holds the ring; Remove from
      queue is in the text colour at rest and red only under the pointer
      (the owner's ruling 5 of 2026-12-01); a muted Preview is dim, and
      nothing of it answers the pointer.
    - **A press** on a row runs it, on the close closes the sheet, on the
      window's frame off them does nothing, and anywhere off the window
      closes the sheet, the hand showing there (clause 19). A press acts
      on the row that stood in its place as it came down; where another
      row has come to stand there since, it takes nothing.
21. **The stars** are the kit's, 11 points from one's middle to the next,
    as the bar's card has them: lit whole or by half in the gold, with a
    gold outline, the rest a dim outline, each taking the press in its own
    11 points of the row. The one under the pointer keeps its share of
    fill and turns to the text colour, fill and outline, so a star is
    never drawn set before its press; the hand shows, and after the dwell
    its tooltip, "Rate", the word alone. A press sets that whole star, or
    clears the rating on the star that is it (track-actions.md clause
    10). Song Info's stars only show the rating: no hover, no hand, no
    tooltip and no press.
22. **The lead form** (track-actions.md clauses 23–31) wears the sheet's
    look, with no cover, its words at the cover's place, and no stars.
    Its badge row names the peer, "from {peer}", and while the peer
    answers its LED and "online"; a long label is cut with an ellipsis so
    that "online" still stands. Preview leads its word, 8 points before
    it, with its clip's mark in a 10-point box: the pause mark in the
    accent while the clip sounds, the play mark in the accent while it is
    idle or paused and dim while the lead has none, a gold ring while it
    resolves. Get it's job word stands at the row's end in its mark's
    tone, and where there are several plug-ins a Get it's own stands 16
    points after its word, dim and regular on the cursor too, cut 8
    points before the job word; both are a little smaller than the row's
    words and stand on their baseline.
    - **In Peer recs every window of the layer** stands 4 points under
      the band's row (peer-recommendations.md §1.8.11), whether the band
      or the verbs line is on it, so nothing moves as a clip starts or
      ends: the lead form, a track's sheet from the bar's card, the picker
      and Song Info. Its foot stands no lower than 16 points above the
      window's. Where that leaves too little room the sheet's rows show
      round the keyboard's cursor, the window as tall as the rows it
      shows, the picker's names show round its cursor, and Song Info
      scrolls (clause 25). The 4 points between the row and the window,
      where the window spans the row, are the ground as the scrim leaves
      it, the window's shadow falling on them, so the room's row beneath,
      which the window cuts, shows no cut letters there. Beside the row,
      where the window reaches over the open queue or the nav, no band
      stands above and nothing is laid there: what stands there shows
      under the scrim down to the window's top (2026-12-10).
    - **The band's row**, and the window's last row while the scrim spares
      it (clause 18), are cut out of every window's paint, its shadow's
      too. A press on the band's row is a press off the window (clause
      19).
23. **A layer over the sheet** (the picker, Song Info, Open elsewhere's
    list) lays no scrim of its own (the owner's ruling 4 of 2026-12-01).
    The sheet stands at rest beneath it: nothing of it lights, shows the
    hand, hangs a tooltip or takes a press, its close among it. Under the
    picker and Song Info the keyboard's ring stays where it stood, on the
    row that opened the layer where the keys opened it; Open elsewhere's
    list holds the ring itself, its row lit with none (clause 20). A
    press off the layer closes it alone, back to the sheet, on the
    sheet's own rows and close too, the hand showing there; on the
    layer's frame it does nothing. The picker and Song Info are windows
    of the sheet's kind, centred on the whole window as the sheet is (in
    Peer recs held, clause 22): their title on the first row, in the
    16-point semibold, with the close at its right, as the sheet's, and
    their body 20 points under the title.
24. **The picker** is 416 points wide: "Add to playlist", then, on
    28-point rows, New playlist in the accent behind the kit's 12-point
    plus, and the names in the text colour, each cut with an ellipsis;
    the keyboard's cursor ringed and the pointer's row raised, both in
    the semibold, the hand on each. It is as tall as the names it shows,
    as many as the window holds, from where the list's view stands; the
    keys keep the cursor in sight. While the names outgrow it a thumb
    stands at their right, the names stopping short of it, and New
    playlist with its ring as they do (2026-12-10): a press on the
    thumb's track brings the view there, and held the thumb moves the
    view with the hand. The wheel scrolls them too, wherever the pointer
    is, once they are listed: while they are listing or could not be
    listed it scrolls nothing, so they open at their top (2026-12-10).
    While the names are listing, could not be listed or are none yet, the
    words that say so stand dim on the row under New playlist, wrapped on
    the names' width onto a second row where one is too short, the second
    cut with an ellipsis where they still run on.
    - **New playlist** turns the window to "New playlist", the sheet still
      at rest beneath it: on one row the kit's field, 34 points tall and
      focused, its words at 14 by their capitals, level with Create's, what
      the input method composes underlined before its steady caret; and
      Create, the primary form button, 8 points after it, ending at the
      room's right. The hint stands 8 points under them, dim, the song's
      title in it cut with an ellipsis to the room the rest of the hint
      leaves, so its keys always stand whole. The keys work the field; it
      takes no press. Its caret is where the input method floats its
      words. A press on Create adds the song to the name typed, as Enter
      does.
25. **Song Info** is 560 points wide: "Song Info", then one fact a row of
    18 points, as many as the window holds, from where its view stands.
    The label stands in the small capitals, dim, in a column as wide as
    the widest label of all the song's facts, on view or not, 104 points
    at least and 160 at most, a longer one cut with an ellipsis, so no
    value moves as the facts scroll. The value stands 8 points after it,
    on the label's baseline: words in the body and figures in the
    monospace, in the text colour; the rating the stars (clause 21) and
    their words 8 points after them, in the gold; the path in the
    monospace's softer ink, cut from its start so its file name shows.
    Where the facts outgrow the window, ↑ ↓ step them a fact, PgUp and
    PgDn a window's worth, Home and End go to their ends, and the wheel
    scrolls them wherever the pointer is; a thumb stands in the padding
    at their right, which a press on its track or a hold moves as the
    picker's does; and with key hints on the tips row names those keys
    (track-actions.md clause 16; 2026-12-10). Esc and Enter close it.
26. **Open elsewhere's list** (discovery-page.md clause 140) hangs beside
    its row in the kit's hung look: the panel's fill, the accent's
    hairline and the lifted shadow. Its foot stands 2 points under the
    row's, and it rises over the rows above to no higher than 4 points
    under the close; its right is the rows' right. It is as wide as its
    widest line, 256 points at least, but never over its row's label: it
    keeps 16 points from where the label's words end, and where that
    leaves less it is narrower, 96 points at the least, its lines cut.
    28-point lines, as many as stand whole there: the heads in the small
    capitals, dim, 10 points in; the links in the text colour and Try
    again in the accent, 16 points further in, under their heads, each
    raised under the pointer with the hand, and the one the keys hold in
    the accent's fill; "asking…" in the accent, "no links for this song"
    dim, and a failure in the gold behind "! ". Its lines are the cells',
    wrapped by their count, each cut with an ellipsis where it runs long.
    While they outgrow it a thumb stands in its gutter, as the picker's,
    and the wheel over it scrolls it. As the list opens, and as each
    answer lands, the line the keys hold comes into view, in either face:
    Try again, which a failure always holds, under a reason that runs
    past the list, and the first link where the keys opened it; opened by
    the pointer, with nothing held, the list stands at its top
    (2026-12-10). A press on a link opens it, on Try again asks again,
    and on a head, the words or the list's frame does nothing; a press
    anywhere off it, on the sheet's rows and close as anywhere else,
    folds it and the sheet stays, the hand showing there, in either face.
    A press acts on the line that stood in its place as it came down;
    where an answer has moved another there since, it takes nothing.
27. **The empty queue's Recently played list** (auto-dj.md clauses 8, 16
    and 68) is drawn by egui wherever the frame is: the kit's hung list,
    hung from the chip the same pass drew (clause 9), from the chip's
    left to 8 points short of the window's right. It hangs from the
    chip's foot, or, where that leaves room over the bar for fewer than
    five of its songs (all of them, where it has fewer), as at the floor,
    it rises over the openers as far as they need, its foot 4 points
    clear of the bar, as the cells' list does. Its songs are 28
    points each, as many as stand whole: the title in the text colour and
    " · artist" dim, cut with an ellipsis; the keyboard's song in the
    accent's fill, its words in the ink on it; the pointer's raised, with
    the hand. While it holds fewer songs than it has, the kit's thumb
    shows where they stand and takes nothing: the keys and the wheel walk
    the cursor, which the list keeps in sight. A press on a song picks
    it, on its frame does nothing, and anywhere off it, the chip among
    it, closes it, the hand showing there. It lays no scrim (clause 18):
    the window beneath stands at rest, undimmed and dead, and no tooltip
    of it ripens.
28. **The pointer and the keys under the modal layer.** While a window of
    it stands it holds the whole window, all but the quit's gate's
    box, which stands over it, as a popup holds it: the strip, the
    server menu, quick config and the frame claim nothing and light
    nothing, the bar is unlit, and a page beneath, Admin's, stays drawn
    and hears none of the pointer (admin-screen.md clause 36).
    - **A left press** acts as the button goes down, once, after the
      draw, on what the last pass drew where it came down: a control's
      act, nothing on a window's frame, and off the window the catcher's
      (clause 19). A right press does nothing.
    - **What comes up under a still pointer**, as a window opens or a
      list moves, lights with no move of the hand, Open elsewhere's links
      too (2026-12-10): each row, name, link and song is known by its
      place on view.
    - **While a thumb is held** nothing else lights, and its moves step
      its view.
    - **The keys and the wheel** stay the GUI's, as in cells
      (track-actions.md, auto-dj.md clause 16, discovery-page.md clause
      140), and the faces draw what they moved.
    - **Tooltips** are words alone (clause 11): a close's and a star's.
      The rows, the names, the links, the songs, Create, the field, a
      window's frame and the scrim have none.

    `MSTREAM_WINDOW_CELLS=1`, a terminal and the frames before the window
    exists draw the sheet, its layers and the Recently played list in
    cells, as their own contracts tell it, on the kit's `Clear`.

### When something fails

44. **A failure ends only the wait it answers** *(2026-12-22)*, in both
    faces and in every room. Rooms wait side by side, and what goes wrong in
    one says nothing of what is on its way to another: a press is lost only
    where its own answer did not come.
    - **What was waited for** waits no longer, and the bar says why. A folder
      that was opened is left again, for the one it was opened from, with its
      rows and the cursor where they were; one shown from another room has
      none before it, and stays with no rows. A list stays with none, but
      for a mood's, whose old rows stand and whose choice is put back
      (library-rooms.md clause 34). A search, similar songs, a sonic path and
      Discover's halves say so in their room, as search-room.md clauses 10
      and 11, now-playing.md clause 12, sonic-path.md clause 41 and
      discovery-page.md clause 83 have it.
    - **What nobody waits for any more** fails in silence: a folder or a list
      since left, or whatever a server since left was asked for its rooms.
    - **What no room waits for** is always said, and changes nothing else: a
      playlist not saved, made, renamed or deleted (playlists.md clauses 50
      and 51), a seek refused.
    - **Every wait at once** ends only with the session: its sign-in is no
      longer taken, or its server, or the tunnel to it, does not answer. A
      connected server's guest ticket that ran out ends none of the rooms'
      (multi-server.md clause 27). A sign-in that another server refuses
      ends none here, but for Auto DJ's list of genres as it loads
      (auto-dj.md clause 48), and one that this session had before ends what
      else was asked with it.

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
| `gui.files.items_one` / `items_other` (and `_few`, `_many`) · `gui.alb.count_one` / `count_other` (likewise) · `gui.bar.of` | %{count} item / %{count} items · %{count} album / %{count} albums · %{shown} of %{total} |
| `gui.bar.back_tip` · `gui.bar.filter` · `gui.bar.clear_tip` | Back — h · filter · Clear — Esc |
| `gui.bar.play` · `gui.bar.queue` · `gui.shuffle_word` | play · queue all · shuffle |
| `gui.files.now_tip` · `next_tip` · `queue_tip` · `gui.act.more_tip` | Play now — P · Add next — N · Add to the queue — a · More actions |
| `gui.files.empty` · `gui.lib.empty` · `busy.listing` · `busy.reaching` | (nothing here) · Nothing here yet · listing… · reaching the server… |
| `gui.alb.loading` · `gui.alb.empty` · `gui.lib.singles` | loading albums… · (no albums in the library) · Singles (the card of an artist's loose songs) |
| `gui.moods.mood` · `gui.lib.jump_tip` | mood · Jump to %{letter} (a letter's tooltip) |
| `gui.lib.genre_tags` · `genre_generated` · `genre_both` · `genre_source_tip` | Tags · Generated · Both · Genre source (the switch's tooltip) |
| `gui.srv.offline` · `offline_hint` · `retry` | {server} is offline — couldn't connect (behind "! ") · Try again, or pick another server. · Try again |
| `gui.no_server` · `gui.srv.add` | no server saved — run `mstream-player setup`, or: `mstream-player gui --server <address>` · Add a server |
| `gui.ytdl.door` · `gui.ytdl.word.adding` / `added` / `failed` | add from YouTube · adding / added / failed |
| `gui.srv.read_only` · `gui.discover.keep.keep_word` · `gui.discover.mark.*` | read-only · keep a copy · a copy's state in a word (discovery-page.md's Wording) |
| `path_modal.tip_close` · `gui.act.rate` | Close — Esc (a window's close; " — Esc" only while key hints are on) · Rate (a star's tooltip) |

A banner's words are its pick's: `gui.sonic.pick_banner_start` and
`pick_banner_end`, `gui.dj.pick_banner`, `gui.dj.seeds_pick_more` and
`seeds_pick_less`, `gui.discover.pick_banner` (Peer recs' too). The total
time and the lengths are figures, and the song's words are the track's.
In Files "Files" is the nav's `gui.nav.files`; the filter's tooltip is
its word and `f`, the verbs' theirs and `p`, `A` and `S`; a failed add's
spot is `failed` behind "! ", and an added one has the kit's check before
it; the state of a copy on a connected server, on a line one or on a card,
has the one, the other or neither (clauses 13 and 37). The " · " before
read-only is a mark. A list room's name, "Albums" on the wall's line one,
and "Genres", "Artists" and "Albums" on the ways back to them, are the
nav's too; the words of the moods' strip are library-rooms.md's. An album's
dash before its credit and its dots before a year and an artist are marks,
not words. The path, the names and the filter are the server's and the
user's. The words of the sheet, its layers and the Recently played list are
their own contracts' (track-actions.md, discovery-page.md clause 140,
auto-dj.md); the window's close and the stars' tooltip are the table's.
Search's words, its classes' and its counts' among them, are
search-room.md's.

## Out of scope here

- **The rooms**: what stands between the nav and the queue is each room's
  contract, and its egui face a change of its own. Files' face is here
  (clauses 12–17), the list rooms' (clauses 29–35) and the walls' with the
  album's page (clauses 36–43), what each does its own contracts'. Search
  has one contract for both, search-room.md, its face in clauses 31–37
  there, the albums it opens with it *(2026-12-17: these were the cells')*.
  A connected server's have the same faces *(2026-12-22: they were the
  cells')*.
- **The Library's other modals, sheets and hung lists**: the track sheet,
  its layers and the empty queue's Recently played list are egui's
  (clauses 20–27); the others stay cells on the scrim until their rooms'
  own changes, the DJ's First song question with its own Recently played
  list among them. Over a room egui draws they cut the room, which the
  scrim dims round them (clause 18): Add from YouTube's window over Files,
  the Filters over the Albums wall, Artists, Recent and Rated, the servers'
  add form that Add a server opens, and over every such room Keep a copy's
  window, with Where copies land and Into a folder, and the Copies list
  (discovery-page.md clauses 157–159).
- **The page layer** (Stats, the MP3 Player, Admin, the setup wizard):
  nothing of it changes.

## Translation notes

- **Cells**: `nav::lines` counts the column's lines, and `nav::draw` draws
  them. `draw_capture_banner` draws the banner, and `Gui::room_rect` is the
  room's place under it. `queue::frame` is the panel's step for either
  face, once a draw (the window of rows, the two reveals, the covers asked
  for), and `queue::fit` is how many rows fit. A legacy console swaps `▸`
  for `>`, `≡` for `=`, `[⋯]` for `[.]` and the DJ's badges for `*`.
  `files::draw` draws Files (`src/gui/files.rs`). What both of Files'
  faces read is one each: `files::has_back` (back), `files::count` (the
  count, none while a folder lists), `ytdl_here::door_spot` (the door's
  word, its press only where the door works) and
  `servers::disconnected_view` (the words with no session); and on a
  connected server `files::marks` (the copies asked about),
  `keep_doors::row_marks` (the marks of the rows on view),
  `keep_doors::page_spot` (Keep a copy's word or the folder's copy, its
  press only where nothing lies over the line) and
  `keep_doors::read_only_tail`. The cells draw line one there in
  `files::draw_peer_crumb`. The other rooms read the same there, their
  copies asked about by `library::list_marks`, `albums::wall_marks` and
  `tracks_marks` and `search::marks`, and a card's told by
  `App::keep_card_mark`. `library::draw` draws the list rooms
  (`src/gui/library.rs`), and both of their faces read one
  `library::count`, `strips` (which strips stand, and the lines egui
  keeps for them), `window` (the rows on view), `empty_words` and
  `nothing_matched`. `albums::draw` draws the walls and the album's page
  (`src/gui/albums.rs`), and both of their faces read one `albums::grid`
  (how many cards a page holds, the points' where egui draws the wall and
  the cells' else: the keys, the presses, the wheel and the letters ask it
  too), `wall_slot` and `album_slot` (what a frame does besides its paint:
  the page held inside what there is, its covers asked for, the rows on
  view), `wall_count`, `no_cards`, `card_lines` (a card's two lines),
  `song_words` (a song's number, title and artist) and `album_head`. Both
  heads give way by one ladder, `keep_doors::LADDER`, and so does Search's
  place line. `search::draw` draws Search (`src/gui/search.rs`); what both of
  its faces read is in search-room.md's notes.
- **egui**: `src/gui/middle.rs` is the host (the frame's slot in the cells'
  draw order, its parts, the room's controls that reach into it, the place
  the Recently played list hangs from) and `src/gui/middle/egui_view.rs` the
  pass over its parts, the banner's face with it. The other faces are
  `src/gui/nav/egui_view.rs`, `src/gui/queue/egui_view.rs` and
  `src/gui/queue/empty.rs`; `src/gui/cover/egui_view.rs` draws a cover in
  any slot, the bar card's recipe. `src/gui/chrome.rs` hangs them all on the
  chrome's pass, and its duties after the draw apply presses, then right
  presses, then what a held press did (a drag's steps and its drop, the
  thumb's scroll). Files' face is `src/gui/files/egui_view.rs`, drawn
  from `files::view`, and the list rooms' `src/gui/library/egui_view.rs`,
  drawn from `library::view`; the walls' and the album's page's are
  `src/gui/albums/egui_view.rs`, drawn from `albums::wall_view` and
  `album_view`; and Search's `src/gui/search/egui_view.rs`, drawn from
  `search::view`. Each has a line one of its own, or in Search its field, its
  chips and its place line, and a wall its cards, over
  what `src/gui/browse/egui_view.rs` draws for all of them with one `Pen`
  (the bands and the kept lines, `geom`; the way back by name, `WayBack`, on
  whichever line it stands; an album's line one, `album_line`, which is
  Search's place line too, and how such a line gives way in points, `fit`;
  the page's spot, `HeadSpot`, a control named after the page, whose
  looks, `spot_look`, a card's state wears too; `mood`, the count, line two
  with the genres' switch, the strips, the rows, what the room says with no
  list). `Rows` takes its rows from the pane by `Places`: all of them after
  the first few, or those at the places given, where a list hides some
  (Search's menu); its `marks` are the copies' of the rows on view, by
  their place there, none on the session's own server, and a wall's `Cards`
  have the cards' the same way. `middle::face_of` says which of the five
  faces the room up has, once a frame, whoever's server is browsed. A
  wall's cards take their covers from `cover::egui_view::sharp_picture`,
  which tells the chrome's host what is wanted sharper; the window's cover
  board (`window/covers.rs`) has its worker make it. `middle::room_slot` is
  the room's place in the cells' draw order: it reads the strips and
  windows the list once a frame by the whole rows the face draws, or reads
  a wall's page, measured on the window's own cells (`Panel::cells`), and
  the face lays the room out by that reading. On a connected server it does
  what the cells' draw does besides its paint (`peer_duties`, each room's
  its own: `library::duties`, `albums::wall_duties` and `page_duties`,
  `search::duties`): it asks how the page's copies stand, then, on a page
  that has a spot, settles it by the answers so far; a frame without them
  would let the marks, their poll and the word's visit go. So Files, a wall
  and an album's page ask while their list is on its way too. The lists and
  Search, which have no copy of their own to ask for, ask nothing then, as
  in cells. And while the filter, or Search's box, takes the keys it notes
  the caret there, which `middle::caret_after_pass` moves to where the pass
  drew it only if the surface's caret count has not moved since. The cell
  is let go as the room goes from one face to another (`MiddleUi.face`), so
  no field starts where the last one's caret stood.
- **The scrim**: `Gui::dims_the_window` says which modals dim, in both
  faces, each family's `dims` keeping the gate its draw has; the inert
  stash in `draw_frame` reads it, and `Surface::drop_tips` drops the
  tooltips registered beneath. `chrome::layers_mark` marks where the
  modal layers begin in the cells' draw order, and `Holes.scrim` is what
  the scrim is cut round: `Surface::windows_since` the mark, a band
  given as its window (`Surface::overlay_banded`), Peer recs' band row
  (`PeerRecsUi.band_row`, noted as the room draws) and the last row.
  `chrome::draw` paints it, a part of the whole window. A page that egui
  draws hears of it from its host (`Gui::above_the_page`), so that its own
  modal lays none, and the window's post-processor cuts the page round
  what the cells stacked on it (`Paint::holes`).
- **The modal layer**: its slots stand where the cells would draw it,
  `actions::sheet_slot` among the modals and `dj::recent_slot` among the
  DJ's layers. Each keeps the cells' draw's duties (the sheet's
  `actions::slot`: the cover on record, a lead found again, the links'
  anchor; the list's closing where its chip or its songs are gone),
  registers nothing, and is marked by the chrome (`chrome::sheet_mark`,
  `recent_mark`). The sheet's also takes the caret as a modal does
  (`Surface::modal_over`), asks for the cover the head names where
  nothing has (`App::claim_art`), and windows the lists over the sheet by
  the face's own geometry (`actions::laid_out`, over
  `actions::egui_view::geom`, which the face lays out again on the pass's
  cells); Open elsewhere's lines go through `keep::links_window` in either
  face, which brings the held line into view as an answer lands, and
  Song Info's tips ask the same geometry whether its facts outgrow the
  window (`actions::info_scrolls`). `Live.layer` is the grid less what
  the cells stacked over a slot, which empties the strip's, the popups'
  and the frame's claims; `Holes.layer` cuts every window round that and
  round the rows the scrim spares. Both faces draw from views either
  face reads (`actions::view`, `keep::links_view`, `dj::recent_view`),
  each in one area of its own: `actions::egui_view::show` the sheet and
  its layers, bottom to top, `dj::egui_view::show` the list. The
  picker's caret is noted at the slot and moved after the pass
  (`actions::caret_after_pass`) as Files' is; where Open elsewhere's list
  stood is written after the pass for the wheel (`links.at`).
- **The kit** (`window/studio.rs`): `Gate` (a face that holds only some of
  the window's cells), `icon_look` with the grip and the three dots,
  `marked_row`, `raised_box`, `vrule`, `quiet_look`, `form_button_look`,
  `select_chip_look`, `live_thumb`, `caps_mid` and `one_line`. For Files:
  `ModelRows` (rows over a model's window, each known by its place on
  view, a press given to what the last pass drew there), the icons for
  back, play, add next, queue all, a folder and the filter's magnifier,
  `small_pointer`, `mark_sized`, `field_look` and `tall_button_look`; and on
  a connected server `copy_mark` with its `CopyShape`s, `Gate::sense_hover`
  (a slot that has a tooltip and is no control) and `RowLook::mark_id`. For
  the list rooms: `letters` (the strip of `#` and A to Z) and `LowSwitch`
  (one of a few, 24 points tall). For the walls: the forward chevron,
  back's mirror; a card's tile is `raised_box`, and `cursor_look` with the
  ring. For Search: `ToggleChips` (some of a few, each on or off by itself).
  For the modal layer: `Window` (a window
  on the chrome, centred or held under a row), `lay` (its catcher, its
  frame's guard and its ground, `window_ground`), `close`, `window_title`,
  `list_row_look` (a row's look apart from its press), `danger_ink`,
  `star_row` and `star_boxes`, `busy_ring`, `hung_entry_look`, and
  `sized_unseen` (an area egui only sized last pass, which owes the next
  at once).
- **The script's dumps** (`MSTREAM_WINDOW_SCRIPT`) name the frame's
  controls, all but the thumb. A press egui took ends "taken by egui".
  Files' are the head's controls, then each row followed by its verbs, so
  a dump names the verb on a verb's cells and the row on the rest of it;
  the door's word, and on a connected server Keep a copy's (`KeepWord`),
  there, on an album's page and on an artist's wall, are named only where
  they take a press, and a copy's mark or a card's state never is. A list
  room's are line one's, line two's, the moods' strip and its clear, the
  letters, each by the row it jumps to, then the rows as Files'; `mood` and
  the strip's words say the same act. A wall's are its cards first, each by
  its place on the page, then line one's, an arrow of the pager's only
  where it works, line two's and the strips'. Search's are its field, its
  chips, the way back inside a drill, and its rows. The modal layer's name
  each window's catcher first, then its frame (`Guard`), then its controls
  as they stack, a layer's after the sheet's; a thumb and the controls of a
  sheet at rest under a layer are not named.

## Open questions

These are the owner's to rule on. Until he does, the frame is built as the
code behaves. R1–R5 are the Library plan's numbers; the R4, R10 and R12 of
the other contracts are the chrome plan's.

1. **Emoji** (R1) have no colour in the queue's titles, Files' names and
   the list rooms' (songs, artists and genres), the names on the cards and
   on an album's page, Search's hits, its box and its place line, the
   sheet's title, Song Info's facts, the picker's
   names and the Recently played list's songs, as on the bar's card: egui
   draws outlines, and the systems' emoji are colour pictures. One that a
   face here has is drawn plain (on Windows the symbol face has all but the
   newer ones): 🎵 is a plain ♪, ❤️ a plain heart. Any other is a box, as
   🥰 is. The window's cells draw them in colour.
2. **The pages' faces** (R2). Settled 2026-12-22: Stats, the MP3 Player and
   Admin have a face for every script in every language, as the chrome has
   (clause 11).
3. **Words that multi-server.md and the code do not share** (R4): the empty
   queue's label, and a queue row's keys (its log, 2026-12-03).
4. **Long labels** (R5) are cut with an ellipsis, as the kit cuts them
   everywhere. The cells let a nav name run on past the rule. So are the
   sheet's title, Song Info's labels and values and the picker's names,
   which the cells cut at their frame.
   - The nav cuts Polish "Ścieżka dźwiękowa" on every system.
   - Where the system's face is wide (DejaVu Sans on Linux), it also cuts
     Sonic path's name in Italian and Portuguese, and Spanish's TOOLS
     heading, HERRAMIENTAS; and while the room is up Sonic path's name in
     Spanish, French and Russian, and Peer recs' in Russian.
   - There the opener "Pick a random song" is cut in Portuguese and French.
     Whether the openers drop their capitals is the owner's to rule on.
   - In the list rooms, with a session up, only the server's and the user's
     own words are cut, and a long run of moods: a room's name, `mood`, the
     count, "Genres" and the switch's words stand whole in every language at
     the opening size (clauses 30 and 31). With none, the line that says no
     server is saved is cut in the app's own words, there, in Files, in the
     Albums room and in Search, and so is the offline line where the
     server's name is long (clause 16).
   - On the Albums room's wall the count is the one of the app's own words
     that is cut, where five figures, a pager of three digits a side or a
     long language leave it no room before `mood` with the queue open at
     100 columns. Its figures are never cut in part, but the second of
     "1234 из 12345" can go whole (clause 38). An artist's wall and an
     album's page drop their count instead.
   - In Search, with a session up, the app's own words stand whole at the
     opening size, the classes' chips set closer and their names smaller
     where a language is long (search-room.md clause 33). In a narrower room the
     chips' names can be cut. The count on its place line goes whole where it
     does not fit.
5. **The frame under the quit's gate** lights and takes presses, as the
   cells' does, and the strip with them (the chrome plan's R4). So a press
   on `clear` empties the queue there, and asks nothing. The gate's own box
   takes its presses *(2026-12-22)*; whether the gate holds the rest of the
   window too, as a dialog, is the owner's to say.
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
    change of its own (*done 2026-12-22, in every room and on the other
    pages, in both faces*: docs/ui-kit.md, Warnings), and 8 the Albums
    wall's. Ruling 10 (Sonic path's verbs on two rows) ends what clause 6 says of *Save as playlist…*, when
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
- **2026-12-08 — Files drawn by egui in the window (clauses 12–17).**
  D-S2-1 to D-S2-32 are the Files plan's decisions, Q-S2-1 to Q-S2-8 its
  questions to the owner.
  - **The owner's eight answers of 2026-12-08.** Each fix holds in both
    faces, through the one view or the one model both draw from.
    - Back only where there is somewhere to go (Q-S2-1). A server of one
      library opens Files at that library, and its top showed a back that
      did nothing, on the own server's line and on a peer's crumb. Back
      now stands below the top Files opens at, and at that top only while
      the pane's trail still holds a folder to go back to
      (browser-top-bar.md clause 1).
    - Back and Enter bring Files' cursor into view (Q-S2-2). Both kept the
      old scroll, so a held cursor could stand off screen for Enter, `a`,
      `N` or `P` to act on. Back, by ◂, h or Backspace, reveals the row it
      came through where Files' place moved, and Enter into a folder the
      new cursor where the keyboard held it; a key that moved nothing
      scrolls nothing (docs/ui-kit.md, List cursor).
    - The empty words under a lone `..` (Q-S2-3). `..` survives every
      filter, so below a library's root a filter that matched nothing
      left it alone with `0 of m`, and it read as a list. The words now
      stand dim on the row under it (browser-top-bar.md clause 30).
    - No count while a folder lists (Q-S2-4, answered (b), against the
      plan's lean). A drill empties the list before the server answers,
      and line one said `0 items`. Every line one of Files', the door's
      and a peer's crumb among them, draws none then, nor `n of m`, and
      gives way as though the count had gone (browser-top-bar.md clause
      3).
    - A drill or a climb by the pointer closes the filter (Q-S2-5). The
      prompt stood open and empty on a listing it was never typed
      against, and the next `p`, `a` or `h` typed into it. A press that
      moves Files' place now shuts it, as navigation by the keys does; a
      press on a track leaves it open (browser-top-bar.md clause 24).
    - The door's line stands still (Q-S2-6). Under a modal, a popup or the
      quit's gate the word went and the count came back, and the line
      switched back as it went. The word now keeps its place and its
      tone, at rest, and takes no press (add-from-youtube.md clause 30).
    - The door word keeps 8 points before the count (Q-S2-7, answered
      (b)), where the cells keep two cells: Main's line stands whole as the
      board draws it, and a wider face drops the count first, by measure.
    - A server's offline words lead with "! " (Q-S2-8, answered (c)), as
      every gold line does under the owner's ruling 6 of 2026-12-01, in
      every room that says them (multi-server.md clause 13).
  - **The looks the canvas chose that the cells do not have**, each the
    plan's decision as built:
    - rows of 20 points, whole rows only, short of the thumb's room
      always, each known by its place on view, and the thumb only where
      the list overflows (D-S2-9);
    - a track's verbs as icons 20 points wide, 4 apart, the last 2 points
      in, its name ending 8 points before them (D-S2-11);
    - the cursor on the playing row keeps its triangle and its name green
      inside the ring (D-S2-14);
    - a folder's outline in its lead slot (D-S2-15);
    - "Files" alone at a library's top in the soft ink, as a leaf
      (D-S2-16) *(2026-12-22: it is at `/`, as clause 13 says now)*;
    - line two's filter a box at rest, the whole line open and a chip once
      kept, and the verbs measured in their semibold (D-S2-19);
    - `added` led by the kit's check (D-S2-23);
    - a kept filter pressed on its magnifier or its words, both lit
      (D-S2-29);
    - `..` dim only at rest (D-S2-31).
  - **How it is hosted**, the plan's decisions too:
    - the room is a part of the frame, on the session's own server alone
      *(since 2026-12-22 on a connected server too: that day's entry)*,
      drawn wherever the frame is (D-S2-1, D-S2-2);
    - its part is the room's columns from the row over its first to the
      bar; the air before the queue's rule is nobody's (D-S2-3);
    - its slot in the cells' draw order windows the list once a frame by
      the rows the face draws, measured on the window's own cells
      (D-S2-4);
    - it takes its presses where the registry leaves the frame, and its
      right presses through the chrome (D-S2-5);
    - it is lit as the frame is: unlit under the servers' add form and Add
      torrent's windows, where the cells' Files lights, and lit under the
      quit's gate (D-S2-6);
    - a press acts on the press, after the draw, through the cells' own
      acts; there is no new one (D-S2-7);
    - a press acts on the entry the last pass drew in its slot, or on
      nothing, a right press too (D-S2-8);
    - a row stays lit while one of its verbs takes the press (D-S2-10);
    - the open filter's caret is noted in the cells' order, and moved to
      where the pass drew it only if nothing has noted since (D-S2-21);
    - the wheel and the keys stay the GUI's (D-S2-26).
  - **One look for each thing, the kit's.** The room draws with the kit's
    `ModelRows`, its icons, `field_look` and `tall_button_look`. The
    pages' fields and tall buttons draw through the same two looks, and
    draw what they drew.
  - **The plan, not the boards, where they part.** The name ends 8 points
    before the verbs, where Main draws 6; the chip is cut in points, not
    at 24 letters; the door's reserve is the owner's (Q-S2-7). A hair
    apart, none ruled:
    - a name at rest is cut for the wider of its own length and "99:59",
      a folder's and `..` too, where the boards fix 290 (D-S2-12);
    - a length stands on its name's baseline, where the boards centre
      each on the row (D-S2-13);
    - a cut crumb drops "Files ▸" whole first, where the board clips the
      whole crumb from the left (D-S2-17);
    - line two's marks stand on the middle of the small letters, where
      the boards centre them on the line;
    - the offline hint is cut at the right edge, which the board's short
      hint never meets;
    - the open field has no placeholder before a letter, which no board
      draws (D-S2-30), and its caret stands at its letter's end, as the
      kit's fields put it, where the plan put it a point after;
    - Try again and Add a server are never wider than the room less 8
      points.
  - **Fixed on the way, in egui only.** Widths are measured in points where
    the cells count characters: the filter's box and the chip, the verbs
    and their give-way, wide letters among them. The room is unlit under
    the servers' add form and Add torrent's windows (clause 17).
  - **Fixed on the way, in both faces.** The owner's Q-S2-1 to Q-S2-6 and
    Q-S2-8, above.
  - **Where the two faces part**:
    - rows of 20 points: 16 at 800×480, where the cells show 20, and 32 at
      1280×800, where they show 40;
    - the thumb, which has no ends;
    - the crumb's cut, and the chip's;
    - the tooltips, which are words alone;
    - the steady caret, and the arrow over the open field;
    - line one's places: a 20-point back, the crumb 4 after it, the door
      word 24 after the crumb and 8 before the count;
    - what the room says with no list, which stands a row higher than the
      cells set it;
    - emoji in a name, which the window's cells draw in colour, and egui
      plain where a face here has them and as a box where none does (open
      question 1).
  - **What the review mended**, before the face was whole: a right press
    on the first pass after a folder listed or stood empty opened the
    sheet of whatever track then stood under it, though no row had been
    on screen there (clause 17).
  - **What the live tour and the stand-in faces mended**, before the change
    was merged:
    - the filter's words, at rest and typed, stood 1.5 points under the
      baseline of line two's verbs and kept chip in Segoe UI: the field's
      look centred their line box. Files' fields now stand their words by
      their capitals, as the line's other words stand, and the pages'
      fields draw what they drew (clause 14);
    - a cut name could end up to a third of a point inside its 8 points
      before the length (an eighth in Arial; a third beside a track of
      over 100 minutes in Noto Sans), because egui cuts at a whole point;
      the name is now cut at the whole point under its room (clause 15);
    - the queue's head centred its words' line boxes on its band, off the
      room's line one across the panel's rule: at 100 %, 1.5 points under
      it in Segoe UI, half a point under it in Verdana, DejaVu Sans and
      Noto Sans, a point over it in Arial. Its words now stand where that
      line's do, on the 20 points from the head's top, so on its baseline
      while no pick's banner stands. On cells about 15 points tall, as at
      101 by 26 cells over 1003 by 487 pixels at 125 %, the head's own
      band is about 19 points, and words stood on it came a pixel off
      (clause 9);
    - the input method's composition did not show in the open filter until
      the next redraw, up to a second later: the window hands it over with
      no input, and a pass with nothing new skips its draw (the cells'
      blinking caret hid it there). A composition that changes is now news,
      and the next pass draws it and floats the input method past it
      (clauses 14 and 17);
    - with egui's own Ubuntu Light for the UI face, at 150 %, the queue's
      count stood a pixel under Files' line one: the kit read a line's
      baseline off its row's height as egui reports it, to a 32nd of a
      point, where egui stands its letters on that height in whole pixels.
      It now reads it as egui stands them (clause 9).
  - **Left as they are**:
    - under a cells sheet or popup the room's part is cut at the cells'
      edge, which can cross a 20-point row's letters and leave their tops
      showing above the sheet (Q-B; slice 3's whole-window scrim replaces
      the cut);
    - a simplified-only Chinese character in a name falls through to
      another face and draws heavier than its neighbours: the chrome's
      face chain, the cells' too.
  - **Left for the owner, drawn as the code behaves**: the keys' quirks,
    the cells' too (the plan's K1–K8):
    - Ctrl and a letter types the letter into the open filter;
    - PgUp, PgDn, Home, End and Tab do nothing while it is open;
    - `p`, `A` and `S` are the transport's while no session is up;
    - a page is ten rows, where sixteen show;
    - Esc with the cursor stowed does nothing;
    - after a session expires, the keys still walk and act on the rows no
      longer shown (mended 2026-12-17, the entry on Search);
    - while the queue holds the keys the open filter still types;
    - where a filter leaves only `..`, the typed letters pick the cursor
      up on it, so type, Enter, Enter climbs out of the folder.

    And in every language but English, French and Chinese (German,
    Spanish, Italian, Japanese, Polish, Portuguese and Russian), at the
    opening size in Segoe UI, line two's verbs give way with the filter at
    rest: the three do not all fit after it, so shuffle goes, and play and
    queue all stand.

    And a double click at the right end of the row the cursor rests on
    plays from it with the first press, which stows the cursor, and the
    second lands on the verb that then comes up under the still pointer.
    Both faces do so: a press acts on what was on screen.
- **2026-12-09 — The cells' queue head measured in cells (clause 4;
  multi-server.md clause 34 and track-actions.md clause 20, their logs of
  the same day).** `clear` and the count are measured in cells in the
  cells too, and the count gives way to `clear` as egui's does, its length
  first and then itself (D9), at a blank column where egui keeps 16
  points. So the 2026-12-03 entry no longer holds in three places: the
  head's count giving way is no look the cells lack; of what was fixed in
  egui only, the cells' Japanese title and `clear` no longer overlap, and
  no count is written over `clear` in German, Polish or Russian; and where
  the two faces part, the queue's count gives way in both now, each by its
  own gap from `clear` and to its own right edge.
- **2026-12-09, later — The window dims under a modal (clauses 18–19).**
  D-S3-1 to D-S3-40 are the modal layer's plan's decisions, Q-S3-1 to
  Q-S3-7 its questions to the owner; this entry is its scrim's, and the
  next its egui layer's.
  - **The owner's answers of 2026-12-09** that the scrim takes, each the
    plan's lean.
    - The tips row stays bright (Q-S3-2, answered (b)). With key hints on
      the window's last row names the open modal's keys, and dimmed it
      would read as dead while it is the one line that tells them. It is
      spared as the quit's countdown is in any case (D-S3-35).
    - The lists that hang from a control lay no scrim (Q-S3-3, answered
      (b)), a carve-out from ruling 2's "every Library modal": the empty
      queue's Recently played list, First song's list, Discover's tile
      lists, the taste menus and YouTube's song menu hang over a window
      at rest, undimmed and dead, as the server menu and quick config do.
      Dialogs and sheets dim.
    - Everywhere (Q-S3-4, answered (a)): a modal dims the window on
      every screen it stands on, so the sheet dims Now Playing and the
      Admin screen too, and the servers' modals, Add torrent's chooser and
      the DJ's question whichever screen is up.
    - Both faces (Q-S3-5, answered (a)): beneath every modal that dims,
      on every screen, the screen draws without the pointer and the
      tooltips it registered are dropped, in the terminal too. So the
      cells' frame and rooms no longer light under the Playlists and Sonic
      path dialogs, the servers' modals and Add torrent's windows, nor the
      bar under the GUI's modals on the Admin screen; and a tooltip
      registered beneath, as the top bar's [+] registers its own wherever
      the pointer is, no longer ripens under any of them.
  - **The owner's rulings of 2026-12-01.** Four are carried out here: 2,
    the whole window dims under a modal, the strip and the bar with it; 3,
    a press on the scrim is the modal's, as in cells, modal by modal; 4,
    what stacks on a modal lays no scrim of its own; and 9, Peer recs'
    clip band stays bright.
  - **How it is hosted**, the plan's decisions:
    - one scrim, the chrome's: its pass paints it over the whole window
      after the strip, the bar and the frame and under its popups, as a
      part of its own whose paint is clipped to exactly the window, and it
      claims nothing (D-S3-1, D-S3-5, D-S3-40);
    - the modal layers begin at a mark in the cells' draw order, after
      the screen, the tips row and the bar: what the cells register from
      there on stands bright (D-S3-2);
    - one predicate says which modals dim, in both faces, each family
      keeping the gate its draw has (D-S3-3);
    - a modal that clears its room's band gives its window as well, and
      the scrim is cut round the window alone, so the band's blank ground
      dims (D-S3-4);
    - Peer recs notes where its band's row stands as it draws it, and the
      scrim spares that row while a clip is live, save where a modal lies
      over it (D-S3-6);
    - the screen beneath draws without the pointer, and its tooltips are
      dropped before the modals draw (D-S3-39).
  - **The plan, not the boards, where they part.** The PeerRecs board
    spares the egui band of a later slice (ruling 9's rect); the scrim
    spares the cells' band row, the room's columns on it: row 6 at
    100×30, row 5 at 100×24 with key hints off and row 4 with them on, a
    row lower under a pick's banner.
  - **Fixed on the way, in both faces.** The sheet's opening closes the
    server menu (D-S3-37), whichever way it opens: a room's right press,
    the bar card's, `m`. The menu stayed open under the sheet, a popup
    of the strip's while the strip lay dead. And the owner's Q-S3-5,
    above.
  - **Where the two faces part**: the scrim, which the terminal and the
    window's cells (`MSTREAM_WINDOW_CELLS=1`) do not lay.
  - **Left as they are**:
    - the quit's gate lays no scrim of its own, and over a modal it stands
      bright in the scrim's hole (open question 5 stays open);
    - under quick config, which dims nothing, a tooltip that registers
      wherever the pointer is can still ripen *(2026-12-10: no longer;
      the tooltips registered beneath are dropped under quick config and
      the lists that hang too, that day's entry)*;
    - under the sheet the Now Playing band lights where the pointer rests
      on it, by the App's own pointer (now-playing.md clause 4);
    - a note that lands on the bar while a modal is up is dimmed with the
      bar.

  So the 2026-12-03 entry no longer holds in four places: its answer to
  Q-B, that until the modals have an egui layer a cells modal cuts the
  frame undimmed and transport-bar.md's D22 stands, since the window dims
  round the cells' modals already; under the looks left as they are,
  "nothing dims under a modal yet"; under what was fixed in egui only,
  the frame unlit under the Playlists and Sonic path dialogs, the
  servers' modals and Add torrent's windows, which holds in both faces
  now; and where the two faces part, the modals under which the cells'
  frame still lights, now the server menu alone, a popup. Nor does the
  2026-12-08 entry in three: the room "unlit under the servers' add form
  and Add torrent's windows, where the cells' Files lights" (D-S2-6), and
  the same under what was fixed in egui only, both faces now; and, of
  what was left as it was, the cut across a 20-point row under a cells
  sheet, which lies dimmed under the scrim now, as under every cells
  modal (under a popup it stands as it was).
- **2026-12-09, later — The modal layer drawn by egui in the window
  (clauses 20–28).** The track sheet, its lead form, the picker, Song
  Info, Open elsewhere's list and the empty queue's Recently played list
  are egui's in the window, over the scrim of the entry before, whose
  plan this is too.
  - **The owner's answers of 2026-12-09** that the layer takes, each the
    plan's lean.
    - One change, the scrim first (Q-S3-1, answered (a)): the window dims
      and its sheet is egui's in the same change, one live tour for both.
    - Everywhere (Q-S3-4, answered (a)): the egui sheet opens over Now
      Playing and Admin as over the Library, one sheet with one look.
      Over Admin the page stays drawn under its scrim and hears nothing
      while the sheet stands, where the cells' sheet stood the page down
      and the room went blank. The bar card's right press opens no sheet
      while one of Admin's own page modals is up, so two scrims never lie
      over the room: the room's modal already takes every press below the
      strip, so this asked for no change.
    - Song Info and the picker scroll, in both faces (Q-S3-7, answered
      (c)). Song Info's nineteen facts outgrow the window at the floor,
      and in Peer recs at the opening size, and the cells left out what
      did not fit, the path first; the picker's names past its view were
      reached by the keys alone. Now Song Info scrolls by ↑ ↓, PgUp, PgDn,
      Home and End, the wheel and a thumb (the kit's bar in cells), and
      the picker's names by the wheel and a thumb over a view its keys
      keep the cursor in, the keys unchanged; each view opens at its top
      (clauses 24 and 25; track-actions.md clauses 12 and 16).
    - The plan's sixth question was never asked: whether a press off
      Open elsewhere's list folds it or works what lies beside it. The
      kit's own law answers it (docs/ui-kit.md, Context list): a list hung
      from a modal's row folds alone on a press off it, the modal
      staying, as the Seeds sheet's row menu already does.
  - **The owner's rulings of 2026-12-01.** Carried out on the layer: 3, a
    press off a layer is its own to answer, so the picker and Song Info
    close alone, the list folds and the sheet stays; 4, no layer lays a
    scrim of its own; 5, Remove from queue red only under the pointer; 6,
    "! " before Open elsewhere's failure, in both faces; 7, tooltips
    words alone, the close's and the stars'; and 9, every window in Peer
    recs held clear of the band's row, its shadow off it.
  - **The looks the canvas chose that the cells do not have**, each the
    plan's decision as built:
    - the head's three rows stand where they stand, and the words' place
      follows the cover the track names, not the picture, which may land
      later (D-S3-16);
    - the rows' cursor the raised fill and the accent's ring, the
      pointer's the raised fill, both semibold (D-S3-17);
    - the stars as the kit's shapes, the one under the pointer in the
      text colour keeping its fill, so none is drawn set before its press
      (D-S3-19);
    - the badge row on one baseline, the server's online mark an LED
      (D-S3-20), and the close the kit's cross with its tooltip (D-S3-21);
    - the picker's title row, its plus, and why it lists no names wrapped
      onto a second row (D-S3-22);
    - Song Info's label column measured, its path cut from its start
      (D-S3-24);
    - Open elsewhere's list and the Recently played list in the kit's
      hung look (D-S3-25, D-S3-27).
  - **How it is hosted**, the plan's decisions too:
    - the layer is a chrome popup of its own kind: while a window of it
      stands it holds the whole grid less what the cells stacked over its
      slot, and the strip, the popups and the frame claim nothing under
      it (D-S3-9);
    - its slots keep the cells' draw's duties and register nothing, the
      sheet's taking the caret as a modal does (D-S3-10);
    - one area holds the sheet and its layers, bottom to top, the sheet
      at rest under every layer, Open elsewhere's list among them; the
      plan named the picker and Song Info alone (D-S3-11);
    - presses are the layer's by the point each came down on, as the
      frame's are, so a press on a window's frame takes no other press's
      act (D-S3-12);
    - each window is laid out from the model's counts on the pass's own
      cells, which the slot windows its lists by too, and is as tall as
      the rows or facts it shows;
    - in Peer recs each window's top is on the pixel at or under 4 points
      below the band's row, never over it, and the 16 points kept are
      rounded in to the pixel (D-S3-7);
    - a control is known by its place and what it does (a row by its
      action, a link by its label, a name by itself, a song by its place
      in the list), so a press on a place whose control changed since the
      hand saw it takes nothing, never what came to stand there;
    - the picker's New playlist caret is noted in the cells' order and
      moved after the pass, as Files' filter's (D-S3-36);
    - the keys and the wheel stay the GUI's (D-S3-32);
    - every window's paint, and the scrim's, is clipped to exactly its
      own part (D-S3-40);
    - the Recently played list is egui's only where the frame is, from
      the chip the same pass drew.
  - **One look for each thing, the kit's**: a window on the chrome
    (`studio::Window`, `lay`, `close`, `window_title`), whose ground the
    pages' modal window draws too; a list row's look apart from its press
    (`list_row_look`), which the kit's list rows draw; the danger ink
    (`danger_ink`), the queue's cross's too; the star row at the bar
    card's pitch (`star_row`), the card's own from the same measure; a
    hung list's entry (`hung_entry_look`), which the kit's hung lists draw.
  - **The plan, not the boards, where they part.** One look for the sheet
    and the lead form, the TrackSheet board's (D-S3-15): the PeerRecs
    board's own lead sheet, its title a dialog's and its rows 8 in, is not
    followed. Song Info's stars stand at the sheet's 11 points, not the
    board's 12, their words 8 after them, not 7, and its label column is
    measured from every fact, where the board fixes 104. The lead form is
    held 4 points under the cells' band row, not at the board's 108, and
    the track's sheet, the picker and Song Info with it, which no board
    draws. The badge row stands on one baseline where the board centres
    each span (S2's D-S2-13 rule). Song Info's thumb stands in its
    padding.
  - **Settled in the build**, where the plan left it open: on a lead's
    form a long peer label is cut with an ellipsis so that "online" still
    stands, as the cells cut it, where a track's sheet keeps whose song it
    is whole or not at all; Open elsewhere's list is never narrower than
    96 points, and Try again counts in its width; the picker's names stop
    short of the thumb only while it stands; the New playlist hint's
    title, where not one letter of it fits, is an ellipsis alone; the
    Recently played list shows the kit's thumb, at rest, while it holds
    fewer songs than it has.
  - **Fixed on the way, in egui only.** The sheet is unlit under its
    layers, where the cells' still lights. The head's words stay put as
    the cover decodes, where the cells' move seven cells. The picker's
    hint keeps its keys, where the cells' runs out of the frame; why it
    lists no names wraps, where the cells cut it. Song Info's path is cut
    from its start, where the cells cut its file name.
  - **Fixed on the way, in both faces.** A press off Open elsewhere's
    list folds it and the sheet stays (above); before, the press worked
    the sheet's row beside it. A press on the sheet's frame or close
    beside the list folds it too, so the close does not close the sheet
    while the list hangs. The list's failure leads with "! " (ruling 6),
    and the failed list widens to keep that head whole, in Italian,
    Polish and Russian, and for a reason with no blank to break at, as
    Japanese's "no answer". Song Info and the picker scroll (above).
  - **Where the two faces part**:
    - rows of 28 points, the cover's place kept by its name while it
      decodes, the stars as shapes, the close a cross;
    - Remove from queue, red at rest in cells and only under the pointer
      here;
    - Get it's plug-in, dim and regular on the cursor here, in the
      cursor's style in cells;
    - in Peer recs every window held under the band's row here, where the
      cells centre theirs;
    - how many rows, names and facts stand on view, by the points here and
      by the cells there, and so where each starts to scroll;
    - Open elsewhere's failure, wrapped by its count here and to the width
      the list takes in cells;
    - under the Recently played list the tooltips registered beneath are
      dropped here, as under a modal, and can ripen in cells *(2026-12-10:
      no longer; they are dropped under the cells' list too, that day's
      entry)*.
  - **What the tests mended**, before the change was merged: a row that
    came up under a still pointer as a window opened stayed dim until the
    hand moved. egui's first pass of a new area only sizes it, and the
    pass after it hovered nothing yet, though nothing in it was new; a
    window now owes the next pass at once after that (clause 28).
  - **Left as they are**:
    - clause 2 of track-actions.md, the empty cover slot, and its clause
      15, Song Info's head (the cover, `album · year`, Track N of M): drawn
      by neither the code nor the boards; the egui sheet keeps an empty
      slot only for a cover the track names;
    - Song Info's rating is the track's block's, where the badge row reads
      the player's own copy, so after a star's press the two differ until
      the server's full block lands; the picker's hint names the row's
      title where the head names the full block's; the key is a figure on
      the badge row and a word in Song Info;
    - the keys' quirks, in both faces: → on Open elsewhere… with its list
      hanging asks for the links again; the name field's Esc goes back to
      the list, where its close and a press off it close the whole
      picker; Create with a blank name does nothing, and says nothing; a
      press on a row leaves the keyboard's cursor where it was; the
      Recently played list opens with its cursor where the pointer lit
      it, and the wheel steps that cursor wherever the pointer is;
    - under the quit's gate a press on its words is the layer's beneath,
      and closes the sheet (open question 5). *(No longer, since
      2026-12-22: the gate's box takes it.)*
    - at 100×24 with key hints off the cells' lead sheet can cover the
      band's row (peer-recommendations.md §1.9.2);
    - a note that lands on the bar while a modal is up is dimmed with the
      bar;
    - under the egui sheet the Now Playing band still lights beside it, by
      the App's own pointer (now-playing.md clause 4).

  So the 2026-12-03 entry no longer holds in one more place: of the
  looks left as they are, the Recently played list is no longer the
  cells' in the window, though it hangs, and rises near the bar, as D19
  says. (The rulings it left to the modals, 2, 3, 4 and 9, are carried
  out by this entry and the one before.) Nor does the 2026-12-08 entry's
  cut across a 20-point row under a cells sheet, which the entry before
  left dimmed under the scrim: the sheet is egui's in the window, and
  lies over the room whole, cutting nothing; the cut stands under the
  other cells modals alone, dimmed.
- **2026-12-10 — What the review, the live tour and the stand-in faces
  found in the modal layer, before it was merged (clauses 5, 18, 20 and
  22–28).** The two entries before are the change's; this one is what
  its review, its live tour in the window and its runs under other UI
  faces found in it, and what was mended.
  - **What the review mended**:
    - a link of Open elsewhere's list was known by its number and its
      label, not by its place on view as the entry before says every
      control is, so where the wheel or the keys moved the list a line
      under a still pointer, the link that came up under it stayed dim
      until the hand moved (clause 28). A link is known by its place, its
      number and its label now, and Try again by its place; a press on a
      place whose line changed since the hand saw it still takes nothing;
    - the wheel over the picker while its names were listing, or after
      they could not be listed, banked its notches, and the names opened
      scrolled past their first as they landed; it scrolls nothing now
      until they are listed (clause 24);
    - the frame took the pointer from the screen beneath a modal that
      dims the window before it asked whether the window is too small for
      the screens, and the mini player never gave it back: with a modal
      left up on the screen it stood in for, nothing of it lit and its
      seek line previewed no time. It has the pointer now, a modal
      counting only where it is drawn (mini-player.md clause 1);
    - under the servers' form opened over one of Admin's room modals,
      which the strip's [+] and the server menu's Add server still do,
      the cells beside the room lay under the room's scrim and the
      chrome's both; they lie under the chrome's alone now
      (admin-screen.md clause 35);
    - under quick config and First song's list a tooltip of the Library
      beneath could still ripen, though auto-dj.md clause 58 says none
      does: the live tour's first point below.
  - **What the live tour mended**:
    - Discover's window control, pressed and left resting, ripened its
      tooltip over its own open list, in both faces, hiding the list's
      first choices: under the lists that hang and quick config the
      Library drew dead, but the tooltips it registered were dropped only
      under a modal that dims. They are dropped there too now, in both
      faces, so under the cells' Recently played list as under egui's
      (clauses 5 and 18; discovery-page.md clause 15);
    - Open elsewhere's failure beside the lead form showed its head and
      the start of its reason, with Try again, the line Enter works,
      below the list's foot: the view brought the held line into view
      only after a walking key. As the list opens, and as each answer
      lands, the held line comes into view now, in either face (clause
      26; discovery-page.md clause 140);
    - a sheet opened on a song whose cover nothing on screen had asked
      for kept its hairline square empty for as long as it stood, the
      server having the picture: the sheet asks for it now (clause 20);
    - while the picker's names outgrew it, New playlist's row and its
      ring ran on into the thumb's gutter, so as the picker opened the
      thumb hung from the ring's corner; they stop short of it now, as
      the names do (clause 24);
    - in Peer recs the 4 points between the band's row and a held window
      showed the tops of the room's column heads, which the window cuts,
      as a dashed rule under the band; the slot is the dimmed ground now
      under the row, as far as the window spans it. Grounded across the
      whole window, it ran on past the row's end over the open queue and
      cut a queue title standing over the row's foot mid-glyph; beside
      the row the queue's items show whole down to the window's top again
      (clause 22; peer-recommendations.md §1.9.2);
    - Song Info's tips, with key hints on, read "Esc close" alone where
      its facts scroll; where they outgrow the window of the face that
      draws Song Info the tips name ↑ ↓ PgUp PgDn Home End now (clause
      25; track-actions.md clause 16);
    - the bar in the window kept the control the pointer last stood on
      lit once the pointer had left the window, where the strip and the
      frame went unlit; now it lights nothing until the pointer comes
      back (transport-bar.md clause 15).
  - **The stand-in faces** (Verdana, Arial, DejaVu Sans and Noto; Segoe
    UI with no face for Chinese, Japanese and Korean, and with
    Japanese's alone; Verdana with Korean's alone; and egui's own faces
    alone): the window's egui tests ran in each, and all passed but one,
    which held the picker's "none yet" in Japanese to two rows in every
    face. With no face for Japanese egui draws its letters as narrow
    boxes and one row holds them; the test now asks the face for those
    letters first, the picker having wrapped by what the face measures
    all along. The review also found that the test of where the layer's
    paint lands, at every size and scale, held only that it lands in
    some part, which the scrim's part, the whole window, always holds;
    it now holds each window's paint to a part of its own (D-S3-40).
  - **Corrected here**: clause 23 said the keyboard's ring stays on the
    row that opened every layer, Open elsewhere's list among them, which
    holds the ring itself (clause 20); the entry before cited
    track-actions.md clause 15 for Song Info's scrolling, which is clause
    16; and of the two entries before, the tooltip left ripening under
    quick config and the one under the cells' Recently played list no
    longer do (their notes).
  - **Where the two faces part**, besides: Song Info's tips name its keys
    by the window of the face that draws it, so where the two hold
    different counts of facts, as in Peer recs, where egui's window is
    held under the band's row, their tips can differ; and once the
    pointer has left the window the egui bar lights nothing, where the
    cells' keeps the control it last stood on lit.
  - **Left as they are**, seen by the tour:
    - a cells tooltip ripe as the pointer leaves the window stays until
      the pointer comes back: the cells' pointer never hears a leave
      (the terminal's rule);
    - a short picker, centred on the window, can stand its top across a
      line of the sheet's head beneath, cutting its words, as a window
      cuts what it lies over (D-S3-13);
    - in Peer recs at the floor a held sheet shows its rows round the
      cursor with no mark that more stand below, and the wheel walks
      none of them (D-S3-7);
    - a cells modal's hole in the scrim is its whole window, so the
      outer half of its border cells, beyond its line, stays undimmed;
    - the egui queue's items are cut through their letters at a cells
      modal's edges, dimmed, as Files' rows are (the entries before);
    - Open elsewhere's list can end on a head whose links lie past its
      foot, as the cells' can;
    - in Japanese the chrome's semibold, the layer's labels with it,
      draws kana and kanji regular where the face that has them has no
      bold *(2026-12-10: the bolds of Yu Gothic, Meiryo, YaHei, Malgun
      Gothic, Noto Sans CJK and NanumGothic are asked now; still regular
      in MS Gothic, SimSun, Gulim and the other faces with no bold, and
      on a Mac, whose semibold is SF at its regular weight, beside which
      a bold would stand heavier than the Latin; the semibold is heavier
      there since 2026-12-22, and these stay regular, 2027-01-01)*.
- **2026-12-15 — The six list rooms drawn by egui in the window (clauses
  29–35).** D-S4-1 to D-S4-22 are the list rooms' plan's decisions, Q-S4-1
  to Q-S4-3 its questions to the owner.
  - **The owner's three answers of 2026-12-15.**
    - Files' four fixes of 2026-12-08 hold in these rooms too, in both
      faces (Q-S4-1): no count while a list loads with nothing on screen
      (browser-top-bar.md clause 3); "(nothing here)" under the lone `..` a
      filter leaves in a genre (its clause 30); a press on a row, or back
      out, closes the filter where the drill moves (its clause 24); and
      Enter with the cursor held brings the cursor into view where it lands
      (docs/ui-kit.md, List cursor).
    - A line is kept for a strip wherever one could stand, blank while
      none does (Q-S4-2; clause 29), as the Albums board keeps it.
    - A genre's number stands right after its name (Q-S4-3), as the code
      and the Lists board have it, and not at the row's right, as
      library-rooms.md clause 2 said; the clause is corrected.
  - **One face for what the browse rooms share** (D-S4-2). Files' line two,
    its rows and what it says with no list moved, as they were, into a
    module both faces draw with, and the list rooms added to them the
    genres' switch, a drill's row and the hidden `..`. Files draws what it
    drew.
  - **The looks the canvas chose that the cells do not have**, each the
    plan's decision as built:
    - the strips on lines of their own, 20 points each (D-S4-3, D-S4-4);
    - the way back inside a genre as one button led by the kit's chevron,
      and a small solid pointer before the genre's name (D-S4-6);
    - the genres' switch as a segmented control, its kind on screen marked
      in the accent, where the cells light the word in the ok green
      (D-S4-9);
    - the letters raised under the pointer, side by side over the room's
      width up to 20 points each (D-S4-11);
    - the clear of the moods' strip as a cross (D-S4-12);
    - a genre's number in the monospace (D-S4-15).
  - **How it is hosted**, the plan's decisions too:
    - the room is a part of the frame while a list of its own, or a genre's
      songs, is on screen, or with no session, and the cells' else. That is
      decided once a frame, at the frame's slot (D-S4-1);
    - the strips are read once a frame too, by the room's slot, and the
      face lays its rows out by that reading, so the rows on view are those
      the list was windowed by (D-S4-20);
    - a press on a row goes by the list's node, the row's own and its place
      (D-S4-19), and there is no new act: the pointer works the cells' own
      (D-S4-13);
    - the Filters are still a cells modal, over the egui room and the scrim
      (D-S4-22).
  - **The plan, not the boards, where they part.**
    - The clear of the moods' strip has no fill under the pointer, as the
      filter's clear and the RoomHead board have it; the Lists board
      raises it.
    - A genre's number stands 5 points after its name's width in the
      semibold, so it does not move as the row lights: a few points more at
      rest than the board's 5.
    - The switch's words go from 10 points either side to 6 where the
      filter at rest would come within 16 points of it. No board draws the
      wider languages.
  - **Fixed on the way, in egui only**: a kept filter gives way to the
    genres' switch, which no key can reach. In cells a filter of more than
    about 17 letters runs under the switch at 47 columns.
  - **Fixed on the way, in both faces**: the owner's Q-S4-1, above.
  - **Where the two faces part**:
    - rows of 20 points, and how many stand on view (clause 29), and the
      thumb, which has no ends;
    - the strips' line, which the cells keep over every list, and egui only
      where a strip could stand;
    - the room's name with no session, which the cells do not draw there
      (D-S4-18), and under it what it says then, a row and a half lower
      than the cells', which start on the row where egui has the name;
    - a bracket that ends a name, which the cells dim on an artist or a
      genre as they dim a number, and egui leaves in the name;
    - the tooltip of a cut mood strip, which hangs here from words cut by
      their width, in cells by their count.
  - **What the stand-in faces mended**, before the change was merged. The
    window's egui tests ran in eight of them (Verdana, Arial, DejaVu Sans
    and Noto Sans; Segoe UI with no face for Chinese, Japanese and Korean,
    and with Japanese's alone; Verdana with Korean's alone; and egui's own
    faces alone), and one found a fault: in Verdana with Korean's alone a
    long run of moods in Japanese is wider in the regular than in the
    semibold it was measured by, and stood cut with room beside it and no
    tooltip. It is measured by the wider of the two now (clause 32).
  - **What the review mended**, before the change was merged: back from a
    genre to genres enough for the letters, the rows stand a line lower
    under a pointer that did not move, and egui, which lights what its last
    pass laid out, left the row there at rest, or lit the one below, until
    something else drew. A control that moves under the pointer is owed the
    next pass now, as one that comes up there is (clause 10).
  - **Left as they are**:
    - the cells' heading inside a genre is measured in letters, so in
      Japanese and Chinese the press on the way back ends short of its
      word;
    - a server switched while another screen is up leaves the room with no
      drill: back on the Library it reads as an empty room, "Nothing here
      yet", and asks the new server nothing until its nav row is pressed,
      in both faces *(no longer: 2026-12-22)*;
    - the album's page and Playlists still count `0 items` while they
      load, until their own changes *(the album's page no longer does: the
      next entry)*.
  - **Left for the owner, drawn as the code behaves**, in both faces:
    - the moods' clear, pressed while the filter's field is open, leaves
      the field open and empty once the new list lands, so the next `p` or
      `a` is typed into it;
    - so does a press on an album's card on an artist's wall, from the
      Artists room: its prompt stands over the album *(closed the same
      day: the next entry)*.
- **2026-12-15 — The walls of covers and the album's page drawn by egui in
  the window (clauses 36–43).** D-S5-1 to D-S5-30 are the walls' plan's
  decisions, Q-S5-1 to Q-S5-4 its questions to the owner.
  - **The owner's four answers of 2026-12-15.** The first three hold in
    both faces.
    - ↑ and ↓ go from cover to cover, over the rows' ends and held at the
      page's (Q-S5-1; library-rooms.md clause 7). ← → and PageUp PageDown
      still turn the page (ruling 8).
    - An artist is said once (Q-S5-2): an album's songs read by their number
      and title, and an artist's cards by their year, another's name said
      where it is another's (library-rooms.md clauses 2 and 7).
    - The year joins an album's line one; where the line is short of room
      the count goes first and the year next (Q-S5-3; discovery-page.md
      clauses 155 and 156). The page shows no cover.
    - A name cut under its cover has no tooltip (Q-S5-4), as the Albums
      board has none.
  - **His two answers on the built walls**, the same day.
    - A card on the Albums wall says its artist by the credit the listing
      names (Q-S5-5; library-rooms.md clause 7), in both faces. The card
      read a field no mStream sends.
    - The rows of cards close up to 8 apart where that fits one more
      (Q-S5-6; clause 36). Built 16 apart as the boards draw them, a page
      held a row fewer than the cells' in many windows, 5 for 6 in one
      maximized at 1920×1080 with 112 points of air over the bar.
    - Told to him before the plan began, his answers on Files and the list
      rooms hold here too: no count while an album's songs load; the words
      under the lone `..` a filter leaves; and a card's press, an album's
      `..` and the way back closing the filter.
  - **One count of a page** (D-S5-12). How many cards a page holds is told
    in one place, by the face that draws the wall, and the keys, the
    presses, the wheel and the letters all go by it: by two counts a press
    would open an album of another page.
  - **The looks the canvas chose that the cells do not have**, each the
    plan's decision as built:
    - covers of 96 points whose columns share the room's width (D-S5-13),
      where the cells' stand two columns apart from the left and leave the
      rest at the right;
    - a raised tile round the whole card (D-S5-21), where the cells light
      the name, and lay the selection's colours under the card's words;
    - the pager's arrows as chevrons, each in a slot of 20 points
      (D-S5-15);
    - an album's numbers in the monospace, in a column of their own
      (D-S5-20).
  - **How it is hosted**, the plan's decisions too:
    - the two faces are parts of the frame where the drill stands on a
      wall or an album, told once a frame with the other rooms' (D-S5-10);
    - the wall's slot does what the cells' draw does besides its paint: it
      holds the page and the hand inside what there is, puts the page on
      record and asks for its covers (D-S5-11);
    - a card is known by its place on the page, and its press by the wall,
      the list and the album that stood there (D-S5-23, D-S5-24);
    - a cover's sharper copy is made by the window's own cover worker, and
      is a reason to draw only until the next pass takes it or drops it
      (D-S5-27 to D-S5-29).
  - **The plan, not the boards, where they part.**
    - A card's tile reaches 4 points over it, not the Albums board's 6: line
      two's box ends there, and would hide the edge of a taller one. Its
      foot stands on the bar's top where 6 points would pass it.
    - The count on the Albums room's line is cut between its figures or
      inside its words. The board cuts its words alone, and in Russian the
      words of "1234 из 12345" end with a figure.
    - The pager's words have the room of the widest page.
    - Another artist's name after a song's title starts where the title
      ends in the semibold, a few points further at rest, so it does not
      move as the row lights.
  - **Where the two faces part**:
    - how many cards a page holds (clause 36). A card and the least room
      under it take 140 points here and 144 in cells; the first strip's line
      takes 20 points here that the cells have free, and the second takes 20
      for a row of theirs. So in some windows egui's page is a row shorter,
      at 800×480 one row for the cells' two under key hints or a banner with
      both strips and under the two with one or both, and at 1280×720 three
      for four under one strip; and in a few it is a row longer;
    - the strips' lines, which the cells keep over every wall, and egui
      only where a strip could stand;
    - the rows of an album's page, 20 points tall, and its thumb, which
      has no ends;
    - the room's name with no session, which the cells do not draw;
    - a press heard as the wall changed under it: in cells it opens the
      album that stands there now, here the one it was aimed at or none.
  - **The stand-in faces**: the window's egui tests ran in ten of them
    before the change was merged (Verdana, Arial, DejaVu Sans and Noto
    Sans; Segoe UI with no face for Chinese, Japanese and Korean, and with
    Japanese's alone; Verdana with Korean's alone; egui's own faces alone;
    Arial with the CJK bolds beside it; and Arial for the semibold too, as
    a Mac has one face for both), and all passed in each.
  - **Left as they are**, in both faces:
    - an album opened from a tile of Discover's names no year, for its page
      is asked for without one (discovery-page.md clause 156);
    - an artist's loose songs, the Singles card, show no numbers on their
      page, being many files' and not one album's;
    - a card has no verbs and no right press, so playing an album whole
      takes its page;
    - the moods' clear, pressed while the filter's field is open, leaves
      the field open, as in the entry before.
- **2026-12-17 — Search drawn by egui in the window** (clauses 2, 6, 9, 10,
  17, 30 and 36). Its contract is search-room.md, behaviour and face in one
  file, whose log has the owner's four answers, the plan's decisions and
  where the two faces part. What it changed here:
  - **An album opened from a search is egui's** on the session's own
    server, in Search's own room, with the rows of clause 41 and the words
    of clause 40 on its place line. Clause 36 and Out of scope left it to
    the cells. A peer's is theirs still *(egui's too since 2026-12-22: that
    day's entry on a connected server's other rooms)*.
  - **The way back's word has the room of the wider of its two faces**, on
    every wall, genre and album's page (clause 30): measured by the semibold
    it lights in, "11 matches" read "11 match…" at rest in Segoe UI, with
    the room empty beside it.
  - **Quick config and the empty queue's Recently played list take the caret
    of the field under them** (clause 17), in both faces, Files' filter as
    Search's box: the input method stayed on under quick config, and the
    spaces of a paste pressed its rows.
  - **The banner's `[X]` lets any pick go over any prompt** (clause 2), in
    both faces. The prompt took the press, and the pick stood.
  - **With no session Files' keys rest** (clause 16), in both faces, as the
    list rooms' did and Search's do: Enter replaced the queue with songs no
    row showed. `m` is the playing track's then in every room, and the tips
    line under Files and Search is the one every room has.
  - **The shared pieces learned a line of their own**: the way back, the
    count and an album's line stand on the line they are given, and the rows
    can stand for some of a pane's. Files', the lists', the walls' and the
    album's page's own output did not change but for the way back's word.
- **2026-12-22 — A connected server's Files drawn by egui in the window**
  (clauses 6, 12, 13, 15 and 17). Q-S7-1 to Q-S7-3 are the plan's
  questions to the owner.
  - **The owner's three answers of 2026-12-21.**
    - Files first, and a connected server's other five rooms next (Q-S7-1).
    - Its path is cut by letters from the left, as the own server's is: one
      law for Files in the window, whoever's server (Q-S7-2). The cells
      keep whole folders (library-rooms.md clause 16).
    - Keep a copy's word, or how the folder's copy stands, stays drawn
      under a dialog or a popup, at rest and with no press, in both faces
      (Q-S7-3; discovery-page.md clauses 153 and 154), as the door's word
      does since Q-S2-6. It was hidden there.
  - **By his earlier answers**, not asked again: a folder's copy in trouble
    leads with "! " (ruling 6 of 2026-12-01); a mark's tooltip is its words
    alone (ruling 7); the spot keeps 8 points before the count (Q-S2-7);
    and no count stands while a folder lists (Q-S2-4).
  - **What it has that the own server's has not**: read-only after the
    crumb; Keep a copy's spot where the door's word stands, which is never
    there on a connected server; and the copies' marks in the rows' leads.
    Line two, the rows, their verbs and what the room says with no list
    are the own server's. The door's word and Keep a copy's are one kind of
    spot under two names, so a press aimed at the one, heard as the session
    moved to the other's server, does nothing.
  - **Fixed on the way, in egui only**: a spot has the room of the wider of
    its two faces, the door's too (clause 13). In a face whose regular is
    the wider an ellipsis cut the word until the pointer came.
  - **What the review mended**, before the change was merged: while a folder
    listed, with no count in its way, read-only stood wherever it fitted by
    itself. At the opening size, on a path of a common length, it came as
    the folder was opened and went as it landed, and the word jumped by its
    width each time, about 65 points in English. It keeps clear of a count
    of two figures now (clause 13).
  - **Where the two faces part**:
    - the path's cut, by letters here and by whole folders in the cells;
    - with no spot on the line the count stays here and the path is cut,
      where the cells drop the count first;
    - while a folder lists the cells leave no room for the count to come, so
      read-only can stand there for as long and go as the folder lands, and
      the word moves with it;
    - the cells keep 2 columns before the count where egui keeps 8 points,
      so in the same window they can have given up a piece that stands
      here;
    - a state on line one, which the cells lead with its row's glyph, all
      but `copying…` and `stopping…`, and egui as clause 13 says;
    - a row's mark, which takes the selection's colours under the cells'
      cursor and keeps its ink here;
    - a mark's tooltip, which in the cells says the glyph too, but for
      `copying…` and `stopping…`.
  - **Left as they are**:
    - read-only gives way first, in both faces, so at the opening size with
      the queue open it has gone in most languages, on all but a short path,
      wherever the word or a state stands;
    - Keep a copy's window, Where copies land, the folder chooser and the
      Copies list are still the cells', on the scrim over the room;
    - a mark's tooltip hangs under its row, as every tooltip does, and lies
      over the marks of the next two rows and the start of their names;
    - the playing triangle is told by the path alone, in both faces and in
      every room but Discover, which asks for the server too: a connected
      server's song with the path of the one that plays from another server
      leads with the triangle, in place of its copy's mark *(until later
      the same day: this log's entry on the playing song)*.
  - **What a guest's lapsed ticket does to a folder that lists**, in both
    faces, is multi-server.md clause 27's, and its log's of the same day.
- **2026-12-22 — A title in any script, on every page and in the cells'
  rooms** (clause 11; open question 2 settled).
  - **The pages.** Stats, the MP3 Player and Admin drew a box for each letter
    of a Japanese, Chinese or Korean name unless the player spoke Japanese or
    Chinese, and Korean was boxes even then. They have the chrome's faces
    now, and so has the setup wizard, where a folder named in hanzi or in
    hangul was boxes. What was drawn before is where it was: the faces added
    are asked last.
  - **The cells' rooms** counted a word's letters for its cells, and a
    Japanese or a Chinese letter takes two. In both languages the bar's
    verbs, the filter's words, the way back out of a genre, a song's rating
    and facts, the playlists' and the servers' verbs and Sonic path's were
    each drawn over by the word after them, and a press on a word's second
    half did nothing. They are measured in cells now, and so are the tables
    of the Stats page, where the server that a song was heard from was drawn
    over the second half of its name.
  - **Not mended here**: Admin's rooms in cells count letters too; an emoji
    is still a box or has no colour (open question 1).
- **2026-12-22, later — A connected server's other rooms drawn by egui in
  the window** (clauses 6, 12, 13, 15, 29, 30, 33, 36–38 and 40–43;
  search-room.md clauses 28, 31 and 35): Artists, Genres, Recent, the
  walls, the albums' pages and Search. D-S7b-1 to D-S7b-20 are the plan's
  decisions.
  - **Nothing was asked of the owner**: earlier answers settle it.
    These rooms come after Files (Q-S7-1); the word and the state stand at
    rest under a dialog or a popup (Q-S7-3); a trouble leads with "! "
    (ruling 6 of 2026-12-01); a mark's tooltip is its words alone (ruling
    7); and no count stands while a list is on its way (Q-S2-4). Which of
    the rooms say read-only is multi-server.md clause 26's, and what goes
    first on a short line discovery-page.md clause 155's.
  - **What they have that your own server's have not**: read-only on three
    names; Keep a copy's spot on an artist's wall and on an album's page; a
    copy's mark in a song's lead; and its state in the year's place on a
    card. All else is one view for both, and your own server's rooms are
    drawn as they were.
  - **Turned on together** (D-S7b-1). The five rooms share the walls and
    the album's page: one at a time would have put a page of cells behind a
    wall of egui's.
  - **A line stands still while a copy runs** (D-S7b-6; clause 13), in
    Files too, where it did not. "waiting" is narrower than "keep a copy",
    and the line was planned by whichever stood on it: read-only and the
    count came back as a copy started, with nobody's hand on anything, and
    went again where it was cancelled. On an album's page it would have
    been the way back's word, and the name beside it would have jumped.
  - **Each page's spot has a name of its own** (D-S7b-5): an album's, an
    artist's wall's, and each folder's. They can stand at one place, and a
    press aimed at an album's word, heard as its artist's wall came up under
    it, would have opened the window for all of theirs; one on a folder's,
    as Backspace brought the folder above, for that. It does nothing.
  - **Where the two faces part**, besides what the entry on Files names of
    the path, the marks and the states' glyphs:
    - the line is planned here by the wider of the word and the state, and
      in cells by what stands on it, so there what gave way for the word
      can come back as a copy starts, and go again as the word does;
    - read-only after a list's name is dim here, and in cells as bold as
      the name;
    - the count keeps 8 points clear of an album's spot here, as in Files,
      and 2 columns in cells;
    - under the cells' cursor a card's state takes the selection's colours,
      and here it keeps its ink, as a row's mark does.
  - **Left as they are**, in both faces:
    - an artist's line one is laid out once more as the albums land, for
      the word comes with them, and an album's as its credit does;
    - the word costs the line what it gives way for: by the plan's sums, in
      Segoe UI at the opening size with the queue open, an album its count,
      and often its year and the way back's word;
    - Keep a copy's own windows and the Copies list are the cells', on the
      scrim over these rooms as over Files.
- **2026-12-22 — The quit's gate's box is its own** (clauses 5, 10, 17 and
  28; open question 5). A press on its words worked the row, the queue's
  song or the sheet's catcher behind them. The box takes its presses now,
  in both faces, and under it nothing of the window's frame lights
  (mp3-player-screen.md clause 57). Beside the box the frame answers as
  before.
- **2026-12-22 — A dead key is dead on every screen** (clause 3). With a
  peer's session up, `6` for Playlists, pressed on Stats, Admin or the MP3
  Player, put that tab away and showed the Library, with nothing opened. It
  asks now whether the nav has the room, as its row does, before anything
  moves.
- **2026-12-22 — A room asks the server it comes back to** (States & flows,
  "Another server"; library-rooms.md, peer-recommendations.md §1.1.8). A
  session that landed while Stats or Now Playing was up opened no room, and
  what brought the Library back opened none either: Artists read "Nothing
  here yet" until its nav row was pressed, and Playlists stayed up on a
  peer, which has none. The room is opened now, before it is drawn. Peer
  recs had a cure of its own, which drew the room empty first, and Search
  one for its box; the first is gone, the second stands. A room the new
  server has not gives way to Files by the nav's own rule, so Sonic path
  does too, which stayed up with no row of its own. As the same server comes
  back a room left so stands as it was, but for one whose list was still on
  its way when the sign-in ran out: it counted as asked, and stood empty.
- **2026-12-22 — The playing song knows its server** (clause 15;
  discovery-page.md clause 55). The triangle, the green and the semibold
  went by the song's path alone, in Files, the lists, the albums' pages and
  Search, in both faces, and in the playlists, which are the cells'. With
  two servers that have a song under one path, a row was marked for a song
  that nobody heard, and on a connected server its copy's mark gave way for
  it. The queue's row that plays says which server the song is from. Where
  the queue has no such row, the path alone still tells. Discover told a
  connected server's songs from your own already, and now another saved
  server's too.
- **2026-12-22 — A folder knows its server** (States & flows, "Another
  server"). The lists and the search did since 2026-09-26, and a folder did
  not: two servers with a "music" each, and the one left answered while the
  first folder of the next was on its way. Its rows stood there, under the
  next one's name. They are let go by now. And no answer of the server left
  says any longer that this one's guest ticket works: its parent could be
  asked for more tickets than the two in a row that it is asked for.
  Nor is a folder asked for before a sign-in that had to be made anew taken
  for the first one after it: where that came late, Files opened at a folder
  that had been left again, and let its own go by.
- **2026-12-22 — A failure ends only the wait it answers** (clause 44;
  library-rooms.md clause 34, search-room.md clause 11, sonic-path.md clause
  41, discovery-page.md clauses 83 and 161). An error said nothing of what had
  failed, so any error ended every wait there was. A playlist that could not
  be renamed, or a seek refused, put back the way into the folder that was on
  its way, and the press on it was lost; a mood's choice went the same way, a
  list said "(nothing here)" until it came, and a path that there was none
  found. Each failure names what was asked now. What is said has not changed
  by this, but for one: what failed for a list, a folder or a path since left,
  or for a server since left, is no longer said over what is up.
  With that, three waits had nothing left to end them, and end by themselves:
  the first folder of a server whose tunnel does not open or whose pairing
  code is gone, and a path whose end was changed as it was plotted. And the
  line "loading …" goes as a list that is in hand is opened over the one it
  was of.
  The Albums wall and an artist's went on saying "loading albums…" after their
  list had been refused, until their room was opened again. They say "Nothing
  here yet" now, as the list rooms do (clause 42).
  A sign-in that is refused says whose it is, and not what was asked with it.
  One of another server's, which Auto DJ plays from or a queued song is on,
  ended the path on its way, Discover's halves and what Peer recs waited for:
  Get it, pressed again there, started a second job. Each of them goes by the
  sign-in that it was asked with now.
  Left as it is: a folder, or a mood, asked for twice before anything came.
  The first of the two to fail ends the wait, though the other may still
  answer; the folder is shown then, where nothing was pressed meanwhile.
- **2026-12-22 — A page stays in sight under a dialog** (clause 18). A
  dialog or a tooltip of the cells' blanked the whole of an egui
  page that it touched, on Stats, the MP3 Player and Admin, and the scrim
  dimmed bare ground. The page is cut round it now, as this frame always
  was, and hears none of the pointer while it is up. Two of the entries
  before said otherwise: the one on the scrim, of the page under every
  modal, and the one on the track sheet, of the modals that are still the
  cells'. Whether the chrome's popups may float over a page is still the
  owner's to say (open question 6).
- **2026-12-22 — A Mac's semibold is semibold** (clause 11). Whatever
  wears it, a heading, the row under the pointer, the song that plays, was
  drawn there as plain as the rest: a Mac keeps every weight of its UI face
  in one file, which opens in the regular, and the semibold was read as the
  file opens. It is set at 600 now, on the pages and in the setup wizard
  too, and its words take the room of that weight's letters.
- **2026-12-22 — A bold in kana, hanzi or hangul stands where its regular
  does** (clause 11). It was centred on the capitals by its own letters, and
  a title in hangul went a pixel down on Windows as its row lit, at 125 %
  and 150 %.
- **2027-01-01 — Kana, hanzi and hangul stay regular on a Mac** (clause 11).
  Their bolds were left out there on 2026-12-10, when their ink came a
  pixel under the row's foot and the semibold beside them was no heavier
  than the rest. They were tried again beside the heavier semibold, each
  raised until the letters it is measured on ended no lower than the
  regular's. In Japanese and Korean every line stayed in its row. In Chinese
  (Hiragino Sans GB) the bold is about a pixel taller than the regular at a
  pixel a point: in the queue a title that played ended a pixel under its
  row, and the lit word of the strip stood a pixel and a half higher than at
  rest. So none of them is asked there, and a title with Latin words in it
  is semibold in those alone as its row lights.
- **2027-01-01 — A Linux's headings are in the face of the rest** (clause 11).
  The window looked for Noto Sans and for DejaVu Sans in two folders each,
  and for the semibold apart from the regular. Debian, Ubuntu and Arch leave
  Noto Sans's semibold out of the package that has its regular: a heading,
  the row under the pointer and the song that plays were in DejaVu's bold
  there, or as plain as the rest. On Fedora neither family was found, and
  every word was in egui's own face, which has no semibold. The window looks
  now where each of them keeps its fonts, and takes the semibold, or else the
  bold, of the family it found.
