# Track actions & the queue

| | |
|---|---|
| **Design of record** | `mstream_music` @ `a27da385` (2026-09-21) — `lib/widgets/track_actions_sheet.dart` (the one sheet for a song wherever it is met: header with cover, title, byline and spec line; the badge row with the interactive rating, key, tempo, lyrics; the actions Add next, Play now, Add to end, Add to playlist, Download, Find similar; a peer's track loses rating, lyrics and playlists), `lib/util/queue_actions.dart` (the verbs' exact semantics: `addNext`, `playNow`, `addToQueueEnd`, `playFromHere`, `addRowsToQueue`, `handleTrackTap`), `lib/widgets/queue_list.dart` (the queue: a grip per row, tap = skip and play, swipe or the desktop ⋮ for Song info / Download / Remove, the header's count, Auto DJ, Download all and Clear queue, "Queue is empty"), `lib/widgets/playlist_picker_sheet.dart` (the server's playlists plus "New playlist" through the shared name dialog; the add route creates a missing playlist), `lib/widgets/star_rating.dart` (0–10 on the wire drawn as five stars in halves; a tap sets a whole star, a tap on the current star clears; half stars are an opt-in long-press; optimistic with a revert on failure, the latest tap winning), `lib/screens/metadata_screen.dart` (Song Info: art, title, artist, album · year, "Track N of M", chips for length, BPM, key and genre, the file location with a copy). |
| **Server API** | `POST /api/v1/db/rate-song {filepath, rating}` — `rating` 0–10 or `null` to clear; 404 for a path the library does not hold · `POST /api/v1/playlist/add-song {playlist, song}` — appends the vpath-relative path, **creating the playlist when it does not exist** · `GET /api/v1/playlist/getall` → `[{name}]` sorted, case-insensitive · `POST /api/v1/db/metadata {filepath}` → the full block for one track · `GET /api/v1/db/rated` → the user's rated tracks (a browse list, not ported here) · `GET /api/v1/lyrics?path=` (not ported here). **Off the federation allowlist**: rate-song, every playlist route, lyrics — a peer's track has no rating, no playlist and no words to open. |
| **Already in this repo** | The queue's verbs and their meanings are the multi-server contract's clauses 30–34 (Play now, Add next, Add to end, Play from here, Add all, Remove, Reorder, Clear, shuffle and repeat, what starts an empty queue, the panel's head); `Queue::{insert_next, move_row, remove, clear, replace}` and the App's `queue_selected_next`, `remove_queue_row`, `move_queue_row`, `jump_to_playing`, `play_index`; the TUI's keys `N` `P` `d` `C` `<` `>` `i`; the GUI's hover verbs `[▸] [»] [+]` on every track row (`draw_pane_rows`) and the queue panel (`src/gui/queue.rs`: rows three tall with covers, a click plays, a hover `[x]` removes, the DJ badge, the count with the total length); `TrackMetadata` carrying `rating`, `bpm`, `musical_key`, `has_lyrics`, `format`, `bitrate`, `sample_rate`, `bit_depth`, `channels`, `file_size`, `genres`, `track_total`, `disc_total`; the client's `metadata`, `playlists`, `playlist_new`; the playlists room's name dialog. **Missing**: any per-track sheet, a `rate-song` and an `add-song` client call, reorder in the GUI (a grip, or keys), a Clear verb in the panel, keyboard reach into the panel, Song info, a way to open the sheet from the playing track. |
| **Target surface** | the GUI player — every track row (Files, the albums' tracks, the library rooms, Search, Playlists), the queue panel's rows, and the bar's playing card; the App gains the rating and add-to-playlist plumbing the TUI shares |
| **Status** | contract extracted 2026-09-21 and **implemented the same day** — the shared half in `src/tui/app/track.rs` (rating, add to playlist, the block, playlist names), the GUI's in `src/gui/actions.rs` (the sheet, the picker, Song Info, the queue's grip, clear and keys); **checked on the rig the same day** (`smoke/gui/scenario_actions.py`: the sheet from a row's verb, a four-star rating the server kept, Song Info, a playlist created by the add and listed in its room, the header's clear); **the lead form** for the Peer recs room's network leads 2026-11-20 (entry point 5, clauses 23–31); **in the desktop window drawn by egui** 2026-12-09 (`src/gui/actions/egui_view.rs`: the sheet, its lead form, the picker, Song Info and Open elsewhere's list, over the whole window's scrim; library-shell.md clauses 18–28) |

## Intent

The same handful of things you can do to a song, wherever you meet it: put
it next, play it now, add it to the end, put it in a playlist, rate it,
see what it is. And a queue you can shape — reorder, remove, clear — with
the keys and the pointer alike, so the list that is about to play is never
something you can only watch.

## Entry points

1. **A track row's `[⋯]`** — the fourth hover verb after play now, add
   next, add to the end — on every browse pane and on the queue's rows;
   **`m`** on the highlighted row; a **right click** on a row (this
   surface's own: a terminal has one, and the record's long-press has no
   pointer equivalent).
2. **The bar's playing card**: `[⋯]` on hover, or `m` while nothing else
   claims it — the sheet for what is playing.
3. **The queue panel's header**: `clear` beside QUEUE while rows exist.
4. The verbs the sheet gathers stay where they are: the row's own hover
   verbs and keys (`P` `N` `a`), the bar's Play / Queue all / Shuffle
   (browser-top-bar contract), the panel's `[x]`.
5. **A network lead** in the Peer recs room (2026-11-20): Enter or `m` on
   a held lead, a click or a right click on its row, and the room's band's
   `[ get it ]` open the sheet in its **lead form** (clauses 23–31;
   docs/ux-contracts/peer-recommendations.md §1.9).

## States & flows

Sheet closed → **the sheet** over the room, for one track → an action
runs and the sheet closes, or Esc closes it. From the sheet: **Add to
playlist** opens the picker (choose one, or New playlist, typed into the
picker's own name field) → adds → says so; **Song info** opens the info
modal → Esc; the
**rating** changes in place, at once, and reverts if the server refuses.
The queue: a click on a row plays it (as today); a click also hands the
panel the keys until a click lands elsewhere; a press on a row's grip
drags it; `clear` empties the queue and ends playback.

## Behavior contract

### The sheet

1. **One sheet for every song** — browse rows, queue rows, the playing
   track — with the same actions in the same order, so "the same actions
   wherever you meet a song" stays true (the record's own reason for one
   builder).
2. **The header names the track by sight**: the cover when the track has
   one (the empty slot frame otherwise, only when text can balance it),
   the title (the file name when untagged), the byline `artist · album`
   with either half missing, and the spec line `FLAC · 320 kbps ·
   44.1 kHz · 4:12` with each part independent and the line absent when
   empty (bitrate rounds to kbps; the sample rate drops a whole kHz's
   decimal).
3. **The badge row** under the header: the **rating** (clause 10), the
   **key**, the **tempo** when above zero (zero is "not measured"), and
   **Lyrics** when the server holds words — a fact here, not a door (the
   lyrics view is the Now Playing contract's). A peer's track shows no
   rating and no lyrics badge.
4. **The actions, in order**: **Play now** · **Add next** · **Add to end**
   · **Add to playlist** · **Song info** · and, on a queue row, **Remove
   from queue**. Each closes the sheet first. *Absent on this surface*:
   Download (the player streams), Find similar (until the Discover room
   lands — it re-enters then, gated on discovery as the record gates it).
5. **What the verbs do** is the multi-server contract's clause 32; the
   sheet adds no fourth meaning. Play now says nothing (the sound is the
   answer); Add next and Add to end say "1 song added to queue"; a queue
   row's Remove says nothing and the row leaves.
6. **Add to end is the row's `[+]`** — one verb, one meaning: it appends,
   and an empty, idle queue starts on it (the multi-server contract's
   clause 33, a plain add-to-queue activation). The record hides Add to
   end when its tap behaviour already appends and never starts on it;
   this surface has no tap behaviour, so the sheet's verb is the row's
   verb. Logged below.

   *This surface, in the desktop window:* the rows of Files, of the list
   rooms, of an album's page and of Search, whoever's server is browsed
   *(2026-12-22)* — Recent, Rated, Last played, Most played, a genre's
   songs, an album's opened from a wall (library-shell.md clauses 15, 33
   and 41), and a search's titles, files and lyrics hits and the songs of
   an album opened from one (search-room.md clauses 24 and 35) — show a
   track's four verbs of entry point 1 as 20-point icons in the length's
   place, under the pointer, each with its tooltip in words, and a right
   press anywhere on a track's row, its verbs included, opens the sheet. A
   verb's press acts on the track that was on screen as it came down, or
   on nothing where the listing has changed since. An artist's row, a
   genre's, an album's card, and a class's and an album's row in Search
   have no verb and no sheet. The other rooms'
   rows stay the cells'.
7. **Add to playlist is offered for a track on the user's own server
   only** — a peer's path would store what the parent cannot resolve, and
   the routes are off the allowlist. The picker (clause 12) belongs to the
   track's server, which in a mixed queue is not necessarily the
   session's.
8. **The sheet reads the row's own metadata** and asks the track's server
   for the full block on open (`/db/metadata`), so a row a listing
   described thinly — a file explorer row, a search hit — fills in while
   the sheet is up; the header and badges update in place.
9. **Esc closes**; a click outside closes; the sheet owns the keyboard
   while it is up (the kit's modal law). Since 2026-11-20 the room
   beneath it is also inert in every room — drawn without the pointer,
   its hover and tooltips asleep — as that law says. Since 2026-12-09 so
   is whichever screen it stands over, and the tooltips registered
   beneath are dropped (library-shell.md clause 19). Opening it closes
   the server menu, whichever way it opens (2026-12-09).

   *This surface, in the desktop window:* egui draws the sheet over the
   whole window's scrim (library-shell.md clauses 18–23), on whichever
   screen it opens: 528 points wide, its head 56 points with the cover
   and the title, byline and spec beside it, its badge row 20 points and
   its rows 28, centred on the window. A press anywhere off it closes it,
   on the strip and the bar too, with the hand; its own frame takes a
   press and does nothing; the close on the title's row is the kit's
   cross. The keyboard's cursor is the raised fill and the accent's ring,
   the pointer's row the raised fill, both in the semibold; Remove from
   queue is in the text colour at rest and red only while the pointer is
   on it (the owner's ruling 5 of 2026-12-01). The head's rows stand
   whether or not their words do, and the words' place follows the cover
   the track names, so nothing moves as the full block lands or the
   picture decodes. The sheet asks the track's own server for that
   cover, its small copy, where nothing has asked for it yet and the
   server can be reached (2026-12-10); the cells' sheet asks for none.

### Rating

10. **Five stars in halves** on the badge row — `★★★½☆` reads the wire's
    0–10 as the record draws it. A click on a star sets that whole star;
    a click on the star that is the current rating **clears** it; `←`/`→`
    step a whole star down or up from the current, `0` clears. Half stars
    are displayed, never set (the record's half-star input is an opt-in
    long-press; its setting is out of scope).
11. **Optimistic, with a revert**: the row, the queue's copy of the track,
    the search's hits of it *(2026-12-17: a class opened again showed the
    old rating)* and the sheet change at once; the write goes to the track's own
    server (multi-server clause 31); a refusal, or no session yet to write
    it through *(2026-12-22)*, puts the previous value
    back and says "Could not save rating" — unless a newer change has
    since gone out, in which case the newer one stands (the record's
    latest-tap-wins).

    *This surface, in the desktop window:* the stars are the kit's, 11
    points apart, lit whole or by half in the gold, the rest a dim
    outline, the rating's words 8 points after them ("Rate", dim, while
    there is none). The star under the pointer keeps its share of fill
    and turns to the text colour, with the hand and the tooltip "Rate",
    the word alone (library-shell.md clause 21).

### Add to playlist

12. **The picker** is a kit modal listing the track's server's playlists
    (`getall`), **New playlist** leading it; empty reads "No playlists yet
    — New playlist creates one". They are those of the song it is open on:
    a list that was asked for on another song, and comes late, is not shown
    *(2026-12-22)*. Choosing one adds the track, says
    "Added to {name}" and closes the sheet. **New playlist** turns the
    picker into a name field with Create beside it, and a hint under them
    of what Enter adds; Enter or Create adds the track to the name typed —
    the add route creates the playlist, so there is no separate create —
    and a blank name does nothing. Esc goes back to the list. On the list
    Esc leaves without adding, back to the sheet, and so does a press off
    the picker. Where the names outgrow the picker the wheel and a scroll
    bar move them, and ↑ ↓ keep the cursor in sight (2026-12-09). The
    wheel moves nothing while they are listing or could not be listed,
    so they open at their top when they land (2026-12-10). Where the
    song's server cannot be asked at all, its tunnel being down, the
    picker says "Could not load playlists" at once, and the line at the
    bottom why (2026-12-22).
13. **A failure is one sentence**: "Couldn't add to the playlist." — the
    playlists contract's habit is followed where the server said
    something: `Couldn't add to the playlist — <the server's words>`.
14. **The playlists room learns of a new playlist** without a restart:
    the room's list refreshes after an add that named a playlist it did
    not know.

    *This surface, in the desktop window:* the picker is egui's, over
    the sheet, which rests beneath it, unlit, its ring on Add to playlist
    (library-shell.md clauses 23–24): 416 points wide, "Add to playlist",
    New playlist in the accent behind its plus, then the names on 28-point
    rows, each cut with an ellipsis, a thumb at their right while they
    outgrow it, New playlist and its ring stopping short of it as the
    names do (2026-12-10). Listing, a failure or none yet stand dim under
    New playlist, on a second row where they wrap. New playlist's form
    keeps its keys in sight: the song's title in the hint is cut with an
    ellipsis to the room the rest leaves, where the cells' hint runs out
    of the frame. Its field's caret is where the input method floats its
    words.

### Song info

15. **A kit modal**: the cover, the title, the artist, `album · year`,
    `Track N of M · Disc N of M` where the server reports them, then the
    facts as label–value rows: length, BPM, key, genre(s), format,
    bitrate, sample rate, bit depth, channels, file size, play count,
    rating, and the file path last — every row present only when the
    fact is. Asked of the server on open like the sheet (clause 8).
16. **The path is shown, not copied**: the record's copy button has no
    terminal equivalent this surface promises (OSC 52 is a later kit
    question); the path is plain text the terminal can select.

    **Where the facts outgrow the frame they scroll**, in either face
    (2026-12-09): ↑ ↓ a fact, PgUp and PgDn a frame's worth, Home and End
    to their ends, the wheel, and a scroll bar at their right; Esc and
    Enter still close. Before, the facts that did not fit were left out,
    the path first. With key hints on, the tips line then names those
    keys, "↑ ↓ PgUp PgDn Home End scroll · Esc close", and reads "Esc
    close" where the facts fit (2026-12-10). It asks the frame of the face
    that draws Song Info, so where egui's window and the cells' frame
    hold different counts of facts the two faces' tips can differ.

    *This surface, in the desktop window:* Song Info is egui's, over the
    sheet, which rests beneath it, unlit, its ring on Song info
    (library-shell.md clauses 23 and 25): 560 points wide, a fact a row of
    18 points, the labels in the small capitals in a column as wide as the
    widest label of all the song's facts, so no value moves as they
    scroll; the rating the kit's stars, which only show it; the path in
    the monospace, cut from its start so its file name shows, where the
    cells cut its end.

### The queue panel

17. **A row's verbs on hover**: `[x]` removes (as today); `[⋯]` opens the
    sheet; a **grip** `≡` at the row's edge takes a drag. A click anywhere
    else on the row plays it (the record's skip-and-play).
18. **Reorder by drag**: press on the grip, move, release — the row
    follows the pointer between its neighbours as it goes, and the playing
    row keeps its identity wherever it lands (`move_row`). The DJ's badge
    travels with the row. A press of any button while a drag still stands
    ends the drag first: its release was lost.
19. **Reorder by key**: a click on a row gives the panel the keyboard (the
    App's focus goes to the queue, the TUI's rule) but highlights nothing
    — the highlight is the keyboard's cursor alone (the kit's list-cursor
    law). `↑ ↓` pick the cursor up on the row the click played, then walk
    the rows; `i` picks it up on the playing row. With the cursor up, `<`
    and `>` move the highlighted row, `Enter` plays it, `d` removes it and
    `m` opens its sheet; stowed, those keys do nothing (`m` opens the
    playing track's sheet). `C` clears either way. A click in a browse
    room, or Esc, hands the keys back and stows the cursor. The footer
    names how to pick the cursor up while the panel has the keys and the
    cursor is stowed, and these keys once it is up; with a window up, the
    window's *(2026-12-22)*. While a room's filter
    or Search's box is being typed in, every key is that field's first: `C`
    is a letter, and Esc ends the typing. Enter on words in Search's box
    hands the keys to its list *(2026-12-17; search-room.md clauses 2 and
    3)*. Over a room they are the panel's before the room's, in Manage
    servers and in the Auto DJ room too *(2026-12-22)*.
20. **Clear**: the header's `clear` empties the queue and ends playback —
    the DJ, armed, stays armed and opens the next queue (auto-dj clause
    12) — no confirmation (the record has none; the verb is a small dim
    word, and the key is `C`, deliberate enough).
21. **Removing the playing row stops playback** (this player's standing
    rule: nothing plays that is no longer queued); removing any other row
    leaves playback alone.
22. **Persistence**: the queue's order and badges are saved as today;
    a reorder or a removal is a save.

    *This surface, in the desktop window:* egui draws the panel
    (library-shell.md clause 9), and its rows do what these clauses say.
    On the item under the pointer the `≡` and the `[⋯]` are icons, and the
    `[x]` a cross that goes red only while the pointer is on it; a right
    press anywhere on the item opens its sheet. A grip's drag draws the
    moved item and nothing else, the keyboard's cursor rings the title's
    line alone, and the list's thumb drags by whole items.

### The lead form (2026-11-20)

The Peer recs room's leads are songs on the p2p network that the user
does not own: metadata with no file, no stream and no cover. Each opens
this sheet, so a song has one window wherever it is met (clause 1); the
room's contract is docs/ux-contracts/peer-recommendations.md, whose §1.9
these clauses serve.

23. **A lead is a subject without a file.** The sheet holds the lead's
    index in the room's list and the lead's key, and re-finds the key on
    every draw, key and action: at another index the sheet follows the
    lead; gone from the list, the sheet closes. Opening it never plays.
24. **The frame is clause 1's**: `66.min(w − 2).max(44)` wide, 12 tall
    with four rows, centred on the whole frame (x 17–82, y 9–20 at
    100×30; y 6–17 at 100×24), the rounded border in the accent, `[X]`
    dim at x 79–81 on the first inner row.
25. **The head names the lead by its words**: no cover (a lead has no
    art); the title BOLD; the byline `artist · album`, either half
    missing; the length alone, with no format; then the badge row, `from
    {peer label}` dim and, only while the room's latest peers poll says
    that peer is online, `•` ok and `online` dim — where a connected
    server's row (discovery-page clause 102) always says online.
26. **A lead is never the user's own song**: no stars are drawn, and `←
    →` and `0`–`5` send no rating (clause 10 does not apply); no match
    line, no lyrics badge.
27. **The rows, in order**, each hidden when its gate fails, never
    greyed: **Preview** (with an audio device and a preview plug-in; its
    glyph follows the room's one clip for this lead — `▸` idle, `▮▮`
    playing, `▸` BOLD paused, `◌` busy — and with no preview for the
    visit it reads `No preview`, dim and inert); **Get it**, one row per
    acquire plug-in other than federation-copy, with the plug-in's title
    after it only when there are several (gated on `jobs.allowed` and a
    destination); **Open elsewhere…** (the links plug-in, its list hung
    from the row as for a connected server's row); **Copy title**,
    always. Absent: Play now, Add next, Add to end, Add to playlist,
    Song info and Keep a copy… — they want a file.
28. **The cursor starts on Get it**, else Open elsewhere…, else Copy
    title, so Enter never plays; `↑ ↓` skip a muted Preview. The slab
    spans the inner width, BOLD.
29. **Get it's job** stands at the row's right in its mark's word and
    token, ending at x 80 — `downloading…` (accent) while it runs, then
    the marks' `◷ waiting`, `✓ kept`, `! failed` and the rest — from one
    lookup when the sheet opens and a poll every 1.5 s while it is open
    and the job is live; it is not drawn while Open elsewhere's list
    hangs, in the desktop window too. A live job takes no second press;
    after kept the row is inert; after failed, stopped, cancelled or
    refused, Enter starts again. Closing the sheet leaves the job
    running.
30. **Copy title** copies `Artist - Title` (the title alone when there
    is no artist), closes the sheet and leaves the note `Copied`, or
    `Couldn't copy` when nothing took it — both dim.
31. **Every track path skips a lead**: the details fetch on open (clause
    8), the cover, Keep a copy's owner ask, the rating, the playlist
    picker and Song info. The room's own keys do nothing while the sheet
    is up; its Preview row is the clip's control. The tips are the
    Discover room's sheet tips.

    *This surface, in the desktop window:* the lead form is egui's, in
    the sheet's look with no cover and no stars (library-shell.md clause
    22). Its badge row cuts a long peer label with an ellipsis so that
    "online" still stands. Preview's glyph is the kit's mark in a
    10-point box: the pause mark or the play mark in the accent, the play
    mark dim with no preview, a gold ring while it resolves. Get it's job
    word stands at the row's end in its mark's tone, and the plug-in's
    title after Get it is dim and regular on the cursor too, where the
    cells set it in the cursor's style. The form stands 4 points under
    the room's band row, whether the band or the verbs line is on it, and
    16 clear of the window's foot; where its rows do not all fit there,
    they show round the keyboard's cursor (peer-recommendations.md
    §1.9.2).

## Wording

| String | Key |
|---|---|
| Play now · Add next · Add to end of queue | `gui.files.now_tip` / `next_tip` / `queue_tip` (exist, with their keys); the sheet's rows `gui.act.play_now` · `gui.act.add_next` · `gui.act.add_end` — the record's `queuePlayNow` · `queueAddNext` · `queueAddToEnd` |
| Add to playlist | `gui.act.add_playlist` — `trackAddToPlaylist` |
| Song info | `gui.act.info` — `songInfoTitle` |
| Remove from queue | `gui.act.remove` — the record's desktop literal; `gui.queue.remove_tip` exists for the `[x]` |
| More actions (the `[⋯]` tip) | `gui.act.more_tip` — `browserMoreActions` |
| 1 song added to queue · {n} songs added to queue | the App's own notes — "queued {title}", "{title} — next" (the deviations log) — `browserSongsAdded` |
| Rate · Could not save rating | `gui.act.rate` · `act.rating_failed` — `ratingTitle` · `ratingFailed` |
| New playlist · No playlists yet — New playlist creates one ⚑ · Added to {name} · Couldn't add to the playlist. | `gui.pl.new` (exists) · `gui.act.no_playlists` · `act.added_to` · `act.add_failed_why` — `playlistsNew` · `addToPlaylistEmpty` · `addedToPlaylist` · `trackAddToPlaylistFailed` |
| Lyrics (the badge) | `gui.act.lyrics` — `lyricsTitle` |
| Track N of M · Disc N of M · Length · BPM · Key · Genre · Format · Bitrate · Sample rate · Bit depth · Channels · File size · Play count · Path | `gui.info.*` — the record's chips are self-labelling; the labels here are this surface's |
| Esc close · ↑ ↓ PgUp PgDn Home End scroll · Esc close (Song Info's tips line; the second while its facts outgrow the frame, clause 16) | `gui.tips.info` · `gui.tips.info_scroll` (2026-12-10) — this surface's own |
| clear (the header verb) · Clear queue (its tip) | `gui.queue.clear` · `gui.queue.clear_tip` — `mainClearQueue` |
| Drag to reorder (the grip's tip) | `gui.queue.grip_tip` |
| The lead form: Preview · No preview · Get it · downloading… · Copy title · Copied · Couldn't copy | `gui.peer_recs.preview` · `no_preview` · `get_it` · `downloading` · `copy` · `copied` · `copy_failed` (2026-11-20) |
| The lead form's badge and links row: from %{server} · online · Open elsewhere… | `gui.act.from_server` · `gui.act.online` · `gui.act.open_elsewhere` (reused) |

## Out of scope here

- **Download** and **Download all** (offline copies): the player streams;
  a persistent track cache is the plan's Phase 7.
- **Find similar**: the Discover room's contract; the row returns to the
  sheet with it.
- **Lyrics**: the Now Playing contract's (the TUI's tab is a placeholder
  today); the badge is a fact only.
- **Share**: the record's share subsystem, absent here.
- **The tap-behaviour setting** (Add to queue · Play from here · Add and
  play) and the **half-star** setting: this surface offers every verb on
  every row and sets whole stars.
- **The Rated list** (`/db/rated`): a browse room, the library rooms'
  contract once ratings exist here.
- **Local files**: no device library on this surface.

## Translation notes (terminal GUI)

| Record | Here |
|---|---|
| Long-press → bottom sheet | `[⋯]` as the fourth hover verb, `m`, and a right click; a kit modal (the torrent chooser's shape) with the header block, the badge row, and one row per action; Esc or a click outside closes |
| The rating badge + dialog | The badge row's `★★★½☆` with clicks on the stars, `←`/`→`/`0`; the App's `rate_track(origin, filepath, rating)` writes through `client_for(reach)` and patches every copy of the track (the queue's rows, the panes' rows, Search's hits, the playing track, the sheet's block); `Event::Rated { origin, filepath, rating, ok }` reverts on `!ok` when no newer rating is pending |
| The playlist picker sheet + name dialog | A kit modal list from `ApiCmd::Playlists { reach }`; New playlist turns it into its own name field and Create (the picker's `naming`), not the playlists room's dialog; `ApiCmd::AddToPlaylist { reach, playlist, song }` → `Event::AddedToPlaylist { playlist, ok, why }`; the playlists room refreshes on a created name |
| The desktop window | The sheet and its layers drawn by egui from the views the cells draw from (`actions::view`, `keep::links_view`): `actions::egui_view` (the sheet, the lead form, the picker, Song Info) and `actions::egui_view::links` (Open elsewhere's list), from `actions::sheet_slot` in the cells' draw order (library-shell.md's translation notes) |
| Song Info screen | A kit modal of label–value rows from the track's block, refreshed by `ApiCmd::TrackInfo { reach, filepath }` |
| The queue row's grip and swipe | A hover `≡` on the row's first line and `[⋯]` beside it; the grip's press arms a row drag the event loop feeds (press, drag, release) — `move_row` on every crossing; the swipe's Info/Remove are the sheet's |
| The queue header's Clear / Download all | `clear` as a dim text button beside QUEUE; Download all absent |
| Focus | The App's `Focus::Queue` set by a click on a row; the panel draws the highlighted row only while the keyboard holds the cursor (`queue_view.held`); the GUI routes `< > d C i m Enter ↑ ↓` to the App while the queue has focus, the row verbs only with the cursor up; Esc or a browse click returns to `Focus::Browser` and stows the cursor |
| The playing card | The bar's card gets a hover `[⋯]` and `m` opens the sheet for `now_playing` |
| Notes | The note line, the record's snackbar words |
| The web's recommendation window and the phone's lead sheet for a network lead | The lead form (clauses 23–31): `Sheet` holds the lead's index and key beside its track subject; `actions::open_lead` opens it, `actions_for` builds its rows (`SheetAction::Preview`, `GetIt(n)`, `CopyTitle`, and Open elsewhere…), and the room's App methods answer them |

### What the tests pin

The `[⋯]` on a Files row, an album's row, a queue row and the playing
card opens the sheet naming that track; the actions send the App's
verbs; Add to playlist is absent for a peer's track and present for the
own server's; the picker lists the playlists, New playlist adds through
its field, a created name reaches the room; a star sets, the current
star clears, a refusal reverts, a newer rating survives an older
refusal; Song info lists only the facts present; the grip drag moves a
row and keeps the playing row; the keys move, remove, clear and play
while the queue has focus and stop when a browse click takes it back;
`clear` empties and stops.

## Deviations log

- **2026-09-21 — Implemented**, with these differences from the wording
  above: the notes name the song — "queued {title}" and "{title} — next",
  the App's standing words — rather than counting ("1 song added to
  queue"), because a note that says which song did what is worth more
  than one that counts to one; the record's "Song Info" keeps its
  capital; a queue row's grip and `[⋯]` share the row's first line and
  the `[x]` keeps the last; a pane row's own verbs and a click in a browse
  room both hand the keys back from the queue.
- **2026-09-21 — Extracted.** Add to end is the row's `[+]` (an empty
  idle queue starts on it; the record's Add to end never starts and is
  hidden under two of its three tap behaviours). Whole stars only. Right
  click and `m` open the sheet. Download, Find similar, Lyrics and Share
  stay out; the Rated list waits on ratings landing. The queue gains
  keyboard reach through the App's own focus, which the TUI already has.
- **2026-09-22 — The card's hover `[⋯]` removed** (entry point 2, and the
  translation table's playing-card row). The bar's design pass (the
  "Player bar options" canvas, I) took the verb off the card so the title
  keeps its whole width; the card's ways to the sheet are the right click
  and `m`, which the contract already names.
- **2026-09-26 — The highlight is the keyboard's alone** (clause 19
  reworded, the Focus row): a click on a queue row played it and lit it
  as the panel's cursor, and every list lit its first row on arrival. Now
  nothing is highlighted until a walking key is pressed — the first press
  shows the cursor on the row the click played, the next moves it — a
  click stows it, and `< > d Enter m` wait for it to be up so no key acts
  on a row nobody can see. The law for every list is docs/ui-kit.md,
  "List cursor".
- **2026-09-26 — The review's fixes.** Clause 20 reworded: Clear keeps the
  DJ armed (auto-dj clause 12 already said so; this clause said the
  opposite). The queue panel's keys: a folded panel hands them back (they
  drove a list nobody could see), a dialog taking text outranks them (a
  `C` in a playlist's name cleared the queue), the row verbs wait for the
  cursor (the list-cursor law), the panel reveals the playing row when the
  TRACK changes rather than its index, and a grip drag lands only on drawn
  rows. Play/pause starts a waiting queue and wears ▸ while idle. A modal's
  own frame is inert: only the backdrop closes it (clause 9 as written).
  The wording table names the keys that exist.
- **2026-09-26 — The follow-ups.** A details block that answers after a
  newer rating write is patched with the App's rating before it is kept
  (clause 10): the sheet and the bar's card never show the older number
  while the queue's row shows the new one. The sheet holds no copy of its
  own; the stars read the App's nearest copy (clause 11) and fall back on
  the sheet's block only for a track the App no longer holds. The
  new-playlist name box has a Create button beside the field (clause 12).
  The bar's time slots widen with the total, so a track past a hundred
  minutes keeps its times off the seek cells.
- **2026-11-20 — The lead form** (entry point 5, clauses 23–31;
  docs/ux-contracts/peer-recommendations.md §1.9). Every client opens its
  existing song window for a p2p lead — the webapp the now-playing
  recommendation window, the phone its lead sheet — so here the sheet
  takes a subject without a file. The approved Peer recs board's own
  46-wide keep-window modal (title on the border, "Find elsewhere…",
  "Get it…", "Copy") is superseded. A lead is never "own": no stars and
  no rating keys, which the sheet's own-song test would otherwise have
  switched on. Its words: "Get it" (it acts at once, so no ellipsis),
  "Copy title", `downloading…` for a running job, "Open elsewhere…" (the
  sheet's existing word). Clause 9 widens with it: the sheet now makes
  the room beneath it inert in every room, as the kit's modal law
  already said; before, it did not.
- **2026-12-03 — The queue panel drawn by egui in the window** (clauses
  17–22; library-shell.md clause 9, the "Library Screen in egui" canvas's
  Queue board). It carries out two of the owner's rulings of 2026-12-01:
  the cross that removes is red only under the pointer (5), and tooltips
  are words alone (7). *Where the two faces part*: the cursor rings the
  title's line and the artist keeps its own tone, where the cells lay the
  selection's colour under the artist's words too; the thumb has no ends
  to press; and another button pressed while a grip is held does nothing,
  where in cells it ends the drag and the right one opens the sheet.
  *Fixed on the way, in both faces* (clause 18): a drag
  whose release was lost stood on, and moved its row again at the next
  press-drag over the queue's columns. Now the next press ends it.
- **2026-12-08 — Files' rows drawn by egui in the window** (entry point
  1, clauses 5–6; library-shell.md clause 15, the "Library Screen in
  egui" canvas's Main and Rows boards). A track's `[▸] [»] [+] [⋯]` are
  icons in the length's place, under the pointer only, never on the
  keyboard's cursor or under an armed pick, and their tooltips are words
  alone (the owner's ruling 7 of 2026-12-01). A right press anywhere on a
  track's row opens the sheet; on a folder or `..` it does nothing, and
  under the quit's gate it opens none (library-shell.md clause 10). A
  press is lost, never misapplied, where the folder's listing changed
  under it. Clause 19 holds as written: a press on a row hands the keys
  back from the queue.
- **2026-12-09 — `clear` measured in cells** (clause 20). It stands two
  cells after the title's last cell, measured as drawn: counted in
  letters, it began a cell inside `キュー`, which hid its first letter
  (`キュー リア`), and touched `队列`. The count at the head's right
  keeps a cell from it and gives way, its length first (multi-server.md,
  clause 34 and its log of the same day); it had been written over
  `clear` in German, Polish and Russian.
- **2026-12-09, later — The sheet, its layers and the lead form drawn by
  egui in the window** (clauses 1–16 and 23–31; library-shell.md clauses
  18–28, the "Library Screen in egui" canvas's TrackSheet, SheetLayers
  and PeerRecs boards). In the desktop window the sheet, the picker, Song
  Info, Open elsewhere's list and the lead form are egui's, over a scrim
  that dims the whole window, on whichever screen the sheet opens, Now
  Playing's and Admin's too (the owner's answer of 2026-12-09 to the
  Library's modal layer plan, its Q-S3-4). It carries out the owner's
  rulings of 2026-12-01 on the sheet: the whole window dims under it (2);
  a press off the picker or Song Info closes it alone, back to the sheet
  (3, 4); Remove from queue is red only under the pointer (5); the
  close's and the stars' tooltips are words alone (7).
  - **Clause 12 corrected, in both faces.** It said New playlist opens
    the playlists contract's name dialog, but the picker turns into a name
    field of its own, with a Create button beside it since 2026-09-26:
    the clause now says so, and that Esc goes back to the list.
  - **Fixed on the way, in both faces.** Opening the sheet closes the
    server menu (clause 9): it stood open under the sheet, a popup of the
    strip's while the strip lay dead. Song Info and the picker scroll
    where they outgrow their frame (clauses 12 and 16; the owner's answer
    to the plan's Q-S3-7): Song Info left the facts out that did not fit,
    the path first, and the picker's names past its frame were reached by
    the keys alone. A press off Open elsewhere's list folds it, the sheet
    staying (discovery-page.md clause 140): before, the press worked the
    sheet's row beside it.
  - **Where the two faces part**: rows of 28 points; the head's words
    kept at their place while the cover decodes, where the cells move them
    as it lands; the stars as shapes, the one under the pointer in the
    text colour; Remove from queue red at rest in cells; Get it's plug-in
    dim and regular on the cursor in the window, in the cursor's style in
    cells; the lead form held under the band's row in the window and
    centred in cells; Song Info's path cut from its start in the window,
    at its end in cells; the picker's hint cut to keep its keys in the
    window, run out of the frame in cells; how many rows, names and facts
    stand on view.
  - **Left for the owner, drawn as the code behaves**: clause 2's empty
    cover slot and clause 15's head (the cover, `album · year`, Track N
    of M), which neither the code nor the boards draw; Song Info's
    rating, read from the track's block where the badge row reads the
    player's own copy, so the two differ after a star's press until the
    full block lands; the picker's hint naming the row's title where the
    head names the full block's; the key, a figure on the badge row and a
    word in Song Info; → on Open elsewhere… with its list hanging asking
    for the links again; Create with a blank name doing nothing, and
    saying nothing; a press on a row leaving the keyboard's cursor where
    it was.
- **2026-12-10 — What the review and the live tour found in the sheet
  and its layers, before they were merged** (clauses 9, 12, 14 and 16;
  library-shell.md, that day's entry).
  - **The review**: the wheel over the picker while its names were
    listing, or after they could not be listed, banked its notches, so
    the names opened scrolled past their first as they landed. It moves
    nothing now until they are listed, in either face (clause 12).
  - **The live tour**, in the window: a sheet opened on a song whose
    cover nothing on screen had asked for, from Recent with the queue
    empty, kept the head's hairline square empty for as long as it
    stood, though the server had the picture; the egui sheet asks for it
    now, and the cells' asks for nothing new (clause 9). While the
    picker's names outgrew it, New playlist and its ring ran on into the
    thumb's gutter, and as the picker opened the thumb hung from the
    ring's corner; they stop short of it now, as the names do (clause
    14). With key hints on, Song Info's tips read "Esc close" alone where
    its facts scroll; they name the keys that scroll them now, in either
    face, by the frame of the face that draws it (clause 16, the new
    `gui.tips.info_scroll` in the ten locales). Open elsewhere's failure
    hid Try again past the list's foot; the held line comes into view
    now as the list opens and as each answer lands (discovery-page.md
    clause 140).
  - **Where the two faces part**, besides: Song Info's tips, where egui's
    window and the cells' frame hold different counts of facts, as in
    Peer recs, where egui's is held under the band's row; and the cover,
    which only the egui sheet asks for.
- **2026-12-15 — The list rooms' rows drawn by egui in the window** (entry
  point 1, clauses 5–6; library-shell.md clauses 33 and 35). A song's row
  in Recent, Rated, the play lists and a genre is Files' own there: the
  four verbs under the pointer, the sheet on a right press, and the same
  tooltips, each on the room's own entry. A press is lost, never
  misapplied, where the list changed under it: a genre opened, a letter
  typed into the filter, another room.
- **2026-12-15 — An album's rows drawn by egui in the window** (entry
  point 1, clauses 5–6; library-shell.md clauses 41 and 43), opened from
  the Albums wall or an artist's: Files' verbs, sheet and tooltips again,
  on rows that read by their number and title in either face. The title and
  another artist's name after it are cut as one, before the verbs as before
  the length. A card on a wall has none of it: no verb and no right press,
  as in cells.
- **2026-12-17 — Search's rows drawn by egui in the window** (entry point
  1, clauses 5–6 and 11; search-room.md clauses 24–26, 35 and 37), on the
  session's own server: a song hit has Files' verbs, sheet and tooltips. In
  both faces a right press on one, or a press on a verb of it, ends what is
  being typed in the box; and a rating set anywhere stands on the song in
  every class of the search it was found in.
- **2026-12-22 — The picker waits for no answer where nobody was asked**
  (clause 12). Opened on a song whose server could not be asked, its tunnel
  being down, it said "listing…" until it was closed, over the line at the
  bottom that said why. It says at once now that the playlists could not be
  loaded.
- **2026-12-22 — The queue's keys are the queue's over every room** (clause
  19). In Manage servers and in the Auto DJ room the room had them first: `d`
  on a song in hand made a server the default and switched to it, and Enter
  started or stopped the DJ. And the footer named the panel's keys, or the
  Auto DJ room's, under almost any window that was up over them: it names
  the window's now.
- **2026-12-22 — The rows of a connected server's Files drawn by egui in
  the window** (entry point 1, clauses 5–6; library-shell.md clause 15):
  the verbs and their tooltips are those of your own server's Files. A
  right press opens the sheet of a connected server's song: no rating, no
  lyrics badge and no playlist, and Keep a copy… where it is offered
  (clauses 3 and 7; discovery-page.md clause 159). The mark of a song's
  copy in its row's lead is no verb: a press on it, left or right, is the
  row's.
- **2026-12-22, later — The song rows of a connected server's other rooms
  drawn by egui in the window** (entry point 1, clauses 5–6;
  library-shell.md clauses 33 and 41, search-room.md clause 35): Recent's,
  a genre's, an album's and Search's, with the verbs, the sheet and the
  mark the entry above gives Files'.
- **2026-12-22 — The picker lists the names it asked for** (clause 12). The
  answer named no song. Opened on one, and on another server's before the
  names had come, the picker showed the first one's over its own, and a song
  could be added to a playlist of a name that its server has not. Where they
  did not come, it said that its own could not be listed.
- **2026-12-22 — A write with no session to go through fails as itself**
  (clauses 11–13). Before a session was up, stars given to a song of its
  server stood on the row though nothing had taken them, and the bar said
  "not connected to a server". They go back now, and "Could not save rating"
  is said. An add to a playlist says that it could not be made, the picker
  that the names could not be listed, and Song info shows what the row
  knew and no line in the bar. Where the tunnel of its server is down nothing
  is asked: the stars stay as they were, and the line at the bottom says that
  the server is offline, as it does when the song's sheet opens
  (multi-server.md clause 31).
