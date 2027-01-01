# Browser top bar

| | |
|---|---|
| **Design of record** | `mstream_music` @ `137dd27` — `lib/widgets/browser_toolbar.dart` (the context-aware AppBar-bottom bar) and `lib/widgets/local_search_bar.dart` (the live list filter); action gating and demotion rules from the toolbar's own comments |
| **Server API** | none — every verb here acts on the list already fetched |
| **Already in this repo** | the whole filter machinery: `Action::StartFilter`, `App.filtering`, `Pane::apply_filter`/`clear_filter` with live narrowing, Submit-keeps / Cancel-clears / backspace-past-empty-leaves, and `Pane::counts()` = (shown, total); `Pane::tracks_with_offset` for the playable rows; `play_index`; the queue |
| **Target surface** | the GUI player's browse rooms: **Files**, **Albums** (wall and drilled album), **Playlists** (list and drilled playlist) |
| **Status** | implemented in the GUI, 2026-08-31; extended to all four browse pages the same day |

## Intent

One bar above the browse list that adapts to what the list holds: a live
**filter** for finding a row in a long listing without leaving it, and the
whole-list verbs — **play**, **queue all**, **shuffle** — exactly when the
list has something playable, never as dead chrome.

## Scope

The record's bar serves five contexts; four of them port here as the
browse rooms' shared header — the normal list (Files), album detail (the
drilled album), the open playlist, and the open filter — with the albums
WALL added as this surface's own context (the record has no grid). The
home "search the whole server" field (with its category picker) stays the
Search room's (search-room.md), which has no bar of this kind: no filter
and no whole-list verbs. One law travels with the bar everywhere: *verbs
appear only when they would do something*.

## Behavior contract

### The bar (resting) — two lines

1. **Line one is the room's own header, unchanged**: back (`◂`,
   clickable) when there is somewhere to go — above the root it
   disappears, not dims — the crumb or title, leading-clipped so the leaf
   survives, and the count at the right edge. Where a room offers the mood
   filters, line one also carries its `mood` opener at a fixed column
   (library-rooms clause 31) that the count never moves. Every right-hand
   item of line one ends one cell in from the content's last — x62 at the
   queue's 47 cells, x95 at 80 — measured in cells, not chars, so a CJK
   count does not run a cell long *(2026-10-31: the lists' counts ended at
   x63)*. In Files a server of one library opens at that library, its
   root, so its top has no back, nor a peer's; back stands there only
   while the pane's trail still holds a folder to go back to *(2026-12-08:
   it stood there and did nothing)*. Inside a genre back is `◂ Genres`, one
   press, and the genre's name is the title after it. On an artist's wall
   it is `◂ Artists`, and on an album's page `◂ Albums`, or the artist whose
   wall opened the album; the title after it is the album's name, its
   credit and its year (discovery-page clause 156). Short of room the line
   gives way in the order of clause 155 there.
2. **Line two carries the controls.** The **filter** affordance leads it
   on the left — always there; finding a folder or an album by name is as
   real as finding a track. The verbs sit right: **Play, Queue all and
   Shuffle appear only while the list holds playable rows** (the record's
   rule: lists of containers — the albums wall, the playlists — keep a
   clean line, and there is never a play button with nothing to play).

   *In the desktop window* Files' bar is drawn by egui (library-shell.md
   clauses 13 and 14): back, the crumb and the count measured in points,
   the filter's affordance a box 120 points wide, the open filter the
   whole line with its close inside, a kept filter a chip with its close
   inside, and the verbs led by marks, not glyphs, giving way from the
   tail. Its tooltips are the words alone. The bars of Artists, Genres,
   Recent, Rated, Last played and Most played are drawn by egui too, at
   their lists and inside a genre (library-shell.md clauses 30 and 31):
   line two is Files', and line one the room's name with `mood` after it,
   or the way back to the genres and the genre's name. So are the Albums
   room's, an artist's wall's and an album's page's *(2026-12-15)*
   (library-shell.md clauses 38–40): line two is Files' again, a wall's
   with no verbs, and line one has the wall's pager, its arrows chevrons,
   or the album with its credit and its year. A connected server's Files
   has egui's bar too *(2026-12-22)*: line two is your own server's, and
   line one ends the crumb in read-only and has Keep a copy's word where
   the door would stand (library-shell.md clause 13). So have its other
   rooms' *(the same day)*: Artists, Genres and Recent say read-only after
   their name, and an artist's wall and an album's page have Keep a copy's
   word (library-shell.md clauses 30, 38 and 40). Playlists keep the cells'
   bar until their own face is drawn.
3. The count reads `n items` (the wall keeps its `n albums`), in the
   locale's plural form — `1 item`, `1 album`, and ru's and pl's few and
   many; under an active filter it reads **`n of m`** — the narrowed view
   never impersonates the whole. Under a mood filter the count is the
   filtered list's own total: `n of m` belongs to the text filter alone.
   The count is never dropped for another control, but for Add from
   YouTube's door (the 2026-11-09 entry) and, on a connected server, for
   Keep a copy's word or how the copy stands (discovery-page clause 155).
   On an album's page and an artist's wall it goes before any part of the
   title does, an album's year among them (the same clause), and in cells
   it goes before any part of a connected server's path does, whether that
   word is on the line or not. In Files it is not there while a folder
   lists, nor `n of m`: the list is empty until the server answers, and
   `0 items` would call the folder empty *(2026-12-08)*. Nor is it in
   Artists, Genres, a genre's songs, Recent, Rated and the play lists
   while their list loads with nothing on screen; asked again under a mood
   they keep the old rows, and their count, until the answer lands
   *(2026-12-15)*. Nor is it on an album's page while its songs load *(the
   same day)*. Playlists still say `0 items` then.
4. On the **albums wall**, and an artist's, the filter narrows the grid
   itself: pages, cells, the keyboard cursor and the cover prefetch all
   follow the narrowed view, and a click on a filtered cell opens the album
   it shows, never what lived at that index unfiltered. In the desktop
   window a click heard after a letter changed the view under it opens the
   album it was aimed at, where that still stands in its place, and else
   nothing (library-shell.md clause 43).
5. **The row under the controls is shared** (2026-10-31): the letter
   strip's row (r4) takes the mood strip first where a mood filter
   stands (library-rooms clause 35), the letter strip under it, and the
   list or the grid one row lower — only when both stand; with one of
   them, nothing below moves. Where egui draws a list room or the Albums
   wall each strip has a line of 20 points under line two, kept wherever a
   strip could stand, so nothing below moves there either, but in that
   same case (library-shell.md clauses 29 and 36; 2026-12-15).

### The verbs

10. **Play** replaces the queue with the list's playable rows, in order,
    and plays from the first — the same road a click on the first track
    takes.
11. **Queue all** appends the list's playable rows to the queue and says
    how many (`queued n`); when the queue was empty and nothing was
    playing, playback starts — the house rule every queue-add follows
    here.
12. **Shuffle** is Play with the order shuffled **once** — the record
    shuffles the rows before enqueueing and leaves the shuffle *mode*
    untouched, and so does this bar.
13. Under an active filter the verbs act on the **narrowed view** — what
    you see is what plays. *(Deviation: the record's actions read the
    unfiltered list; see the log.)*

### The filter

20. Opening the filter (the bar affordance, or its key) turns the bar into
    the field: a close affordance, the query with the caret, and the
    live `n of m`.
21. **Narrowing happens on every keystroke** — there is nothing to submit,
    only somewhere to stop typing (the App's own words). Matching is the
    pane's, case-insensitive.
22. **Enter keeps the narrowed list** and returns the keys to it — the
    narrowed list is the point. The bar keeps showing the query and the
    count, with the clear affordance, until the filter is cleared.
23. **Esc (or the close affordance) clears and closes**; backspacing past
    an empty query also leaves — the way out when nothing was meant.
24. Navigation clears the filter: a filter describes the list it was typed
    against. The App enforces this on drill and back; the GUI's nav does
    it on a room change too — the prompt closes and the value goes
    *(added 2026-08-31: switching rooms had left the field standing)*. In
    Files a press on a folder, on `..` or on back closes the prompt where
    Files' place moves, and a press on a track leaves it open *(added
    2026-12-08: a drill or a climb by the pointer left the prompt open
    and empty on the new listing, and the next `p`, `a` or `h` typed into
    it)*. So it is in the six list rooms, in both faces: a press on an
    artist, a genre or a genre's `..` closes it, and one on the way back
    out of a genre, an artist's wall or an album's page there *(added
    2026-12-15)*. And so it is on every wall and album's page, the Albums
    room's among them: a card, an album's `..` and the way back close it,
    and a song leaves it open *(the same day)*. Playlists keep the old way
    until their own bar; so does the mood strip's clear, pressed while the
    field is open, whose new list empties the prompt and leaves it up.

### Empty results

30. A filter that matches nothing shows the empty words under the bar and
    `0 of m` in it — the way back (clause 23) is one key. Below a
    library's root `..` survives every filter, being the way out, so in
    Files the words stand on the row under it, where the room holds two
    rows *(2026-12-08: `..` stood alone with no words, and read as a
    list)*, and inside a genre and an album likewise *(2026-12-15; an
    album's page drew no row then, and called the album empty)*. A wall
    with no album left says them under its controls, with no pager.

## Wording

The record's bar is icons + tooltips; this surface writes the verbs out.
English reference:

| String | Source |
|---|---|
| play · queue all · shuffle · filter | the record's Play / Add all / Shuffle / "Search this list" tooltips, worn as kit text buttons |
| queued %{count} | browserSongsAdded, house-shortened |
| %{shown} of %{total} | this surface (the record filters silently) |
| %{count} items | `gui.files.items_*`, a plural family (`_one` `_few` `_many` `_other`; the one-form `gui.files.items` retired 2026-10-31) — the wall's `gui.alb.count_*` likewise |

## Out of scope here

- **Download all**: this player has no downloads subsystem.
- **The home whole-server search + category picker**: the Search room's
  contract, search-room.md *(written 2026-12-17)*. The picker is its class
  chips.

## Translation notes (terminal GUI)

| Record | Here |
|---|---|
| AppBar bottom slot, 50 px | The Files room's crumb row, one cell row |
| Icon buttons + tooltips | Kit 1-row text buttons, dim → bright on hover |
| Filled accent Play button | The `▸`-led verb, accent; the bar's one emphasis |
| The filter TextField | The kit line input drawn in the bar (`input_display`), the App's `filtering` state |
| Overflow ⋮ menu | Nothing demoted — 80 columns hold every verb inline, so the demotion rules collapse |
| Snackbar counts | The note line (`queued n`) |

Already shared: everything stateful. The filter is `Action::StartFilter` +
the App's `filtering` prompt (live narrowing, Submit/Cancel/backspace-out
all in place, used by the TUI everywhere); counts are `Pane::counts()`;
the playable rows are `Pane::tracks_with_offset()`. New here: only the
drawing, the keys, and the three verbs composed from public App pieces
(`queue.replace`/`push` + `play_index` + a one-shot `fastrand` shuffle).

## Deviations log

- **2026-08-31 — Verbs act on the narrowed view** (clause 13): the record's
  add-all/download read the unfiltered list even while the body filters.
  On this surface the pane *is* the filtered list — what you see is what
  plays — and that is both the App's existing shape and the honest one.
- **2026-08-31 — Nothing is demoted to an overflow**: the record demotes
  verbs to a ⋮ menu to fit a phone bar; at a minimum of 100 columns every
  verb fits inline, so the record's demotion choreography (search trades
  places with Add all, Shuffle moves to the menu) collapses to "all
  visible, gated by playability".
- **2026-08-31 — No design canvas**: one bar row of existing kit
  vocabulary — text buttons, the line input, dim counts. The translation
  table is the design.
- **2026-08-31 — Two lines, filter left** (review): one line was messy —
  the crumb, four verbs and the count elbowing each other. The header row
  stays what each room always drew; the controls line beneath leads with
  the filter and right-aligns the verbs.
- **2026-08-31 — Extended to Albums and Playlists**: the drilled views
  reuse the pane machinery wholesale; the wall needed an index map so the
  grid, its paging and its clicks follow the filter. The grid keeps its
  row count by spending the last row's trailing blank on the controls
  line.
- **2026-09-26 — Typing a filter picks the cursor up** (clause 22): with
  the kit's list-cursor law the rooms open with no row lit; narrowing is
  walking the list, so the first typed letter shows the cursor on the
  first match, and Enter, Enter still opens it. Search's query box does
  the same for its results.
- **2026-09-26 — The follow-up: footer hints under a hundred cells.** The
  German, Spanish, French, Italian, Polish, Russian, Japanese and
  Portuguese hint lines ran to 127 cells and clipped at the window's
  edge; every line fits in 99 cells now.
- **2026-10-28 — A room's own control at line two's right**
  (docs/ux-contracts/library-rooms.md, clauses 25–29): the Genres list's
  `Tags · Generated · Both` sits where a track list's verbs go. A list of
  genres has no verbs, so the two never share the line; the filter still
  leads, and an open filter's field takes the whole line.
- **2026-10-31 — The mood opener on line one, the count's edge and its
  plurals** (docs/ux-contracts/library-rooms.md, clauses 31, 35 and 38).
  The mood filters' `mood` opener stands on line one at a fixed column,
  and the strip naming a standing filter shares the letter strip's row
  (clause 5). The lists' counts moved from x63 to x62, a cell in from the
  content's last like the pager and the verbs, measured in cells; the
  counts read their plural forms, where `1 albums` and `1 items` stood.
- **2026-11-09 — The count gives way first for Add from YouTube's door**
  (docs/ux-contracts/add-from-youtube.md, clause 30 and its 2026-11-03
  log): on Files at 47 cells line one drops the count before the door
  word `add from YouTube`, then clips the crumb from the left, then drops
  the word (`y` still opens the window) — clause 3's "never dropped for
  another control" yields to the way in.
- **2026-12-08 — Files' bar drawn by egui** (clauses 1–3, 20–24 and 30;
  docs/ux-contracts/library-shell.md, clauses 13 and 14). The give-way is
  the cells', in points: with the door the count goes first, where less
  than 8 points would stand between it and the word (the cells keep two
  cells), then the crumb is cut from the left, then the word; the plain
  line keeps its count. A cut drops "Files ▸" whole, then the path's first
  letters. A kept filter's chip is cut at 192 points, where the cells cut
  at 24 letters, and is pressed on its magnifier or its words. Every
  width is measured in the face in use, where the cells count characters
  and the second cell of a wide letter took no press; the verbs are
  measured in the semibold they light in, so none moves under the
  pointer. The tooltips are words alone, where the cells' lead with a
  glyph.

  Fixed in both faces, the owner's answers of the same day: back is gone
  from a one-library server's top, a peer's too (Q-S2-1, clause 1); while
  a folder lists line one counts nothing, where it said `0 items` (Q-S2-4,
  answered against the plan's lean, clause 3); a drill or a climb by the
  pointer closes the prompt (Q-S2-5, clause 24); a filter that leaves
  only `..` has the empty words on the row under it (Q-S2-3, clause 30);
  and back and Enter into a folder bring Files' cursor into view (Q-S2-2;
  docs/ui-kit.md, List cursor). Left as the code behaves, the cells' too:
  Ctrl and a letter types the letter into the open filter; PgUp, PgDn,
  Home, End and Tab do nothing there; while the queue holds the keys the
  open filter still types; and where a filter leaves only `..`, the typed
  letters pick the cursor up on it, so type, Enter, Enter climbs out of
  the folder. In German, at the opening size in Segoe UI, the verbs give
  way with the filter at rest.
- **2026-12-15 — The six list rooms' bars drawn by egui** (clauses 1, 2, 3,
  5, 24 and 30; docs/ux-contracts/library-shell.md, clauses 29–31 and its
  log of the same day). Line two is the very one Files draws. On line one
  nothing gives way but a genre's name: the room's name, `mood` and a
  count of five figures stand whole in every language with the queue open.
  Genres' switch stands in the verbs' place, and a kept filter's words are
  cut for it, which in cells run under it.

  Fixed in both faces, the owner's answer of the same day (Q-S4-1): what
  2026-12-08 fixed in Files holds in these rooms. No count while a list
  loads with nothing on screen (clause 3); a press that drills or climbs
  closes the prompt (clause 24); a filter that leaves only `..` in a genre
  has the empty words under it (clause 30); and Enter brings a held cursor
  into view where it lands (docs/ui-kit.md, List cursor).
- **2026-12-15 — The walls' bars and the album's page's drawn by egui**
  (clauses 1–5, 24 and 30; docs/ux-contracts/library-shell.md, clauses
  38–40 and its log of the same day). Line two is Files'. On the Albums
  room's line one the count gives way to `mood` and to the pager, 16 points
  kept, and is cut between its figures or inside its words: cut inside
  one, "1234 из 12345" would read as another number. The pager's words
  have the room of the widest page, so its arrows stand still as the tens
  go by. An artist's line and an album's give way in the cells' order, by
  one ladder for both faces.

  Fixed in both faces, the owner's answers carried to these rooms: no
  count while an album's songs load (clause 3); a card's press, an album's
  `..` and the way back close the prompt, in the Albums room too (clause
  24); and a filter that leaves only `..` in an album keeps that row and
  says "(nothing here)" under it, where the page drew neither and said
  "Nothing here yet" (clause 30).
- **2026-12-17 — What the Search room's faults had in common with the
  filter's** (clauses 22–24; docs/ux-contracts/search-room.md and its log),
  mended in both faces.
  - **The tips line is the filter's while it takes the keys**, in every room
    with a bar, whatever the queue panel holds and whatever pick is armed:
    "type to narrow · Enter keeps it · Esc clears · ↑ ↓ still move". It named
    the queue's keys, `C` clear among them, over a field that took `C` as a
    letter. Over a wall of albums it leaves its last part out, for there the
    arrows move no card.
  - **`/` leaves a room as the nav does** (clause 24): a filter kept by
    Enter is let go, where it stood on in the room behind. While the filter
    is being typed `/` is a letter of it.
  - **A pick let go over an open filter takes that room's filter with it**,
    as Esc in it does. One armed by "Let me choose" took Files' instead, and
    left the room narrowed with no prompt to say so.
  - **No caret under quick config or the empty queue's Recently played
    list** (auto-dj.md clauses 58 and 68): the open filter kept its caret,
    and the window its input method, under a popover that has every key.
- **2026-12-22 — A connected server's Files bar drawn by egui** (clauses 2
  and 3; docs/ux-contracts/library-shell.md, clauses 13 and 14 and its log
  of the same day). Line two is your own server's. Line one ends its crumb
  in read-only, and has Keep a copy's word, or how the folder's copy
  stands, where the door would be (docs/ux-contracts/discovery-page.md,
  clauses 153–155). What gives way there short of room, what the line does
  while a folder lists, and where the cells' line does otherwise are
  library-shell.md's. Clause 3 left out what a count already gave way to on
  a connected server, and names it now: Keep a copy's word or the copy's
  state, and in cells the path.
- **2026-12-22, later — A connected server's other bars drawn by egui**
  (clause 2; docs/ux-contracts/library-shell.md, clauses 30, 38 and 40 and
  its entry of that day on these rooms): those of Artists, Genres and
  Recent, of the walls and of an album's page. Line two is your own
  server's on each, and line one is too but for read-only, Keep a copy's
  word and how a copy stands.
- **2026-12-22, later — The bar stays its room's while Auto DJ's first song
  is picked** (clauses 1–3, 22 and 23; docs/ux-contracts/auto-dj.md, clause
  4). "Let me choose" leaves the room that is up where it is, and the bar
  went by Files' list all the same. A kept filter was gone from line two and
  "1 of 3" read "3 items", over rows still narrowed; the verbs stood only
  where Files held songs; and Esc ended the pick before the filter. On an
  album's page `h`, and Esc once the pick was gone, climbed a folder of
  Files' out of sight and left the page up. All of it is the room's again, in
  both faces.
