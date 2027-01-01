# Sonic path

| | |
|---|---|
| **Design of record** | `mstream_music` @ `137dd27` (2026-08-26) — `lib/screens/sonic_path_screen.dart`, `lib/widgets/song_picker_sheet.dart`, `lib/singletons/sonic_path_state.dart`, `lib/singletons/track_capture.dart`, `MatchMeter` in `lib/screens/discover_screen.dart` |
| **Server API** | `POST /api/v1/discovery/local/path` (mStream #762+); pick helpers `POST /api/v1/db/random-songs`; gate rides the ping's `discoveryPathAvailable` flag |
| **Already in this repo** | API client `Client::journey_async` + `JourneyResponse`/`JourneyStop`/`NotAnalyzed` (src/api); App-level state machine + TUI tab (src/tui/app/sonic.rs) |
| **Target surface** | the GUI player (`mstream-player gui`), as a left-nav room |
| **Status** | implemented in the GUI, 2026-08-31 (18 new tests + a live-server smoke); the TUI shares the App-level additions |

## Intent

Pick a start song and an end song; the server plots the ordered journey
between them — waypoints along the arc between the two tracks' embeddings,
each snapped to a real library track — and hands it back as a playable,
queueable, saveable list. Both seeds are included in the result, so the
result *is* the queue.

## Entry points

1. **Main navigation** — shown only when the server's ping advertises
   `discoveryPathAvailable`; the entry disappears again when a later ping
   drops the flag. Where the session goes to a server without it, the
   room, if it is up, gives way to Files *(2026-12-22; library-shell.md)*.
   Opens on the setup stage, keeping any endpoints already picked this
   session (re-entry continuity).
2. **Discover's "Play a path to…"** — start is the Discover seed, the user
   picks only the destination; the screen opens directly on results and
   builds immediately (`autoBuild`).
3. **Return from browse-to-pick** — an armed library pick lands its track
   and re-opens the screen with the card filled (see rules 10–13).

## States & flows

Two stages: **Setup** (two endpoint cards, length, Build) and **Results**
(endpoint chips + length + Regenerate above the arc, pinned actions below).

Setup state **outlives the screen** — browse-to-pick tears the screen down
and re-opens it after the captured tap, and Start over returns to a setup
that still shows the same server binding. State: `server`, `start`, `end`,
`length` (defaults: unset, unset, 14).

- Entering from navigation binds the current server; **switching servers
  invalidates both endpoints** and resets length (other servers can't seed
  this one's index), and lets an armed pick go, as soon as the other one is
  chosen. So does another account. Where the same server comes back, after a
  sign-in that had run out or by Try again, all of it stands, unless that
  server plots no paths any more *(2026-12-22)*. With no session the room
  says what every room says then (multi-server.md clause 13), and its keys
  rest *(2026-12-22)*. The pick methods' menu and the playlist's name, left
  open over it, keep their own keys.
- **Start over** clears both endpoints, resets length to 14, returns to a
  pristine setup on the same server, and orphans any in-flight build.

## Behavior contract

### Picking an endpoint (both cards, identically)

An empty card reads "Not set" and offers the pick methods; a **filled card
hides the pick buttons** (settled decision, webapp parity) and shows the
pick — art thumbnail, title (filename tail as fallback), artist — with a ✕
that clears it and reopens the methods.

1. **Use playing song** — seeds from the current track. Refused with
   "Nothing is playing" when idle, and refused when the playing track
   belongs to a different server ("Pick a track on {server}") — same guard
   the webapp applies to federated tracks.
2. **Random song** — one random library track as the pick; a fetch failure
   says "Couldn't fetch a song from the server." and leaves the card as it
   was. One asked of a server since left fills nothing here, and its
   failure is not said *(2026-12-22)*. (In the record this row lives inside
   the search sheet; see Out of scope for where it lands here.)
3. **Search** — debounced title search (350 ms, min 2 chars). *Skipped on
   this surface — see Out of scope.*
4. **Browse library** — arms app-wide capture and drops the user into the
   normal library browser with a persistent banner ("Pick the start/end
   song — tap a track anywhere in the library"). In the desktop window egui
   draws it over the Library's rooms on the row under the strip
   (library-shell.md clause 8).

### Browse-to-pick capture

10. While armed, activating any track row anywhere in the library is
    **consumed by the capture** — it must never also play or queue.
11. A pick from the wrong server (or a non-seedable row) is consumed but
    **rejected**: a notice shows and the capture stays armed.
12. A landed pick fills the card and returns to this feature's screen;
    cancelling (Esc) disarms and also returns there — the record re-pushes
    its screen on cancel exactly as on capture. *(Corrected at
    implementation: the extraction misread this as "stays put".)* While a
    filter or a search is being typed, or a kept filter stands, Esc ends
    that first, and the next Esc the pick; the banner's `[X]` ends the pick
    at once, and whatever is being typed with it *(2026-12-17;
    search-room.md clause 7)*. So on every screen the pick goes along to
    *(2026-12-22)*: on Now Playing, Stats and Admin too Esc lets it go and
    returns here. What stands on top closes first — a window or the server
    menu, and what the screen itself has open: a dialog, a list or a field
    — and the next Esc is the pick's. The rule is every pick's.
13. Re-entering the feature through navigation **disarms any stale
    capture** — a leftover armed pick must not swallow a later browse tap.

### Length and Build

20. Length spans **4–32, default 14**, and counts total rows *including
    both seeds*. The control always shows the current number.
21. **Build** is enabled only when both endpoints are set; it switches to
    results and fetches.
22. In results, **changing length does not rebuild** — that waits for
    **Regenerate** (disabled while a build is in flight). Changing an
    **endpoint rebuilds immediately** — the old journey is wrong the moment
    its anchor moved.
23. Concurrent fetches: **last request wins**; a stale response is dropped,
    never rendered.

### Results

30. Endpoint chips stay visible and editable in every result state — a
    failed or not-analyzed journey is fixed by editing them, not by leaving.
    On the record, chip tap re-picks via search; here the chip re-opens the
    pick methods (see Out of scope).
31. The list is the journey in order. **Seed rows (first, last) are
    accented** and marked origin/destination; **waypoints wear a match
    meter** — a slim vertical fill plus the similarity as a bare percentage
    number (`similarity` 0..1 from the API).
32. Row subtitle: artist, and genre tag when known, dot-separated.
33. Row activation plays the journey from that row.
34. Pinned beneath the list, always visible while rows exist: **Play**
    (primary — plays the whole journey), **Queue all** (appends; confirms
    with "{n} songs added to queue"), **Save as playlist** (create or
    overwrite by name — picking an existing name replaces its contents, the
    family's save-flow convention; confirms "Added to {name}", failure gets
    its own notice).
35. **Metadata healing**: the cards/chips show whatever the picker knew;
    once a journey builds, seed titles/artists are backfilled from the
    server's own metadata so a filename-titled pick heals.

### Failure taxonomy

The route answers 403 for both "discovery is switched off" and "no index
yet", deliberately. The two answers live in different places — the ping
carries the config flag, the route carries the data — so:

40. On a 403, **re-ping before naming a reason** (probe inside the failure
    path — the user is never shown an explanation that then gets
    retracted). Flag still on → **scan pending**: "This server hasn't
    analyzed any music yet, so there's nothing to build a path through. It
    works once the discovery scan has run." with Retry (a scan that
    finished in the meantime resolves on the next try). Flag gone →
    **turned off**: "! Sonic discovery has been switched off on this
    server.", no retry — and the nav entry goes with the next ping.
41. Transport/server errors are **transient**: "No matches found." with
    Retry. (The record notes: don't blame the library for a build the
    server never attempted — but it accepts the generic message + Retry.)
    Only this path's own failure is one *(2026-12-22)*: another request's,
    or that of a path between other ends, leaves the build or the asking for
    a reason (clause 40) on its way.
42. Per-end **not-analyzed**: name the end that's waiting ("! The
    starting song hasn't been analyzed yet — wait for the discovery scan or
    pick another." / same for destination), no retry button — the fix is
    editing or waiting.
43. An empty result is "No matches found." with Retry. A **short journey is
    an answer, not an error** — the library ran out of visible tracks.
44. While building: a quiet loading state, nothing interactive lost.

## Wording

English reference; the record ships all ten of this repo's locales
(de en es fr it ja pl pt ru zh), so translations carry over. Record keys in
parentheses.

| String | (record key) |
|---|---|
| Sonic path | pathScreenTitle |
| Pick a start and an end song — the journey between them fills itself. | pathSetupHint |
| Start song / End song | pathStartSong / pathEndSong |
| Not set | pathNotSet |
| Use playing song | pathUsePlaying |
| Search | pathSearchSong |
| Browse library | pathBrowseLibrary |
| Random song | autoDjSonicSeedRandom |
| Couldn't fetch a song from the server. | autoDjSonicSeedFailed |
| Length | pathLength |
| Build the journey | pathBuild |
| Regenerate | pathRegenerate |
| Start over | pathStartOver |
| Play / Queue all / Save as playlist | play / discoverQueueAll / pathSaveAsPlaylist |
| Pick the start song — tap a track anywhere in the library | pathPickBannerStart (End variant likewise) |
| Nothing is playing | pathNothingPlaying |
| Pick a track on {server} | pathPickOnServer |
| No matches found. | discoverNothingFound |
| Sonic discovery has been switched off on this server. | discoverTurnedOff |
| This server hasn't analyzed any music yet, … | pathScanPending |
| The starting song hasn't been analyzed yet — wait for the discovery scan or pick another. | pathStartNotAnalyzed (End variant likewise) |
| {n} songs added to queue | browserSongsAdded |
| Added to {name} | addedToPlaylist |
| Retry | lyricsRetry (the record reuses its generic retry) |

"tap a track" in the banner becomes this surface's verb (click).

## Out of scope here

- **Search pick** (decision 2026-08-31): the quick-search method is not
  ported. Consequences the contract must absorb:
  - In the record, **Random lives inside the search sheet**; without the
    sheet, Random becomes a pick-method button on the card alongside Use
    playing / Browse library.
  - The results-stage **endpoint chips re-pick via search** in the record;
    here a chip tap offers the remaining methods instead (rule 30).
  - The Discover "Play a path to…" destination picker is also the search
    sheet; that entry point ports only once this surface has a Discover
    room, and may then revisit this decision.

## Translation notes (terminal GUI)

Idiom mapping, per the kit's conventions (docs/ui-kit.md, the GUI canvas):

| Record | Here |
|---|---|
| Drawer entry | Left-nav room (gated like the record's drawer entry) |
| Bottom sheets | Kit modals (`modal_frame`) |
| Snackbars/toasts | The note line above the bar |
| Capture banner | A banner row above the room, in the accent, BOLD, with `[X]` to let the pick go; the room stands one row lower while the pick is armed, and the row follows the user into any room and the Now Playing screen (2026-09-23 — the bar's note row carried it before, where it was easy to miss while browsing). With keyboard hints off the "· Esc cancels" tail is cut; `[X]` stands for it. |
| Tap | Click *and* a key — every verb keyed, tips line names them |
| Slider | Kit-drawn bar, ←→ to adjust (the TUI's reading) |
| MatchMeter (4×28 px vertical fill + percent) | Cell-sized meter + percent — design in the canvas before building |
| Icon-only Save button | No icon-font equivalents; all three actions get words |

Already shared under the GUI (the App the TUI drives): the whole sonic
state machine — endpoints, length banding, Build/Regenerate, Save as
playlist, play-from-stop, capture arming/answering, the
`capabilities.discovery_path` gate, and `JourneyResponse` handling
including per-end not-analyzed wording. The GUI slice is drawing plus
mouse verbs mapped to existing `Action`s, the Files-room pattern.

Gaps in the shared App that this contract adds (verify at implementation):

- **Random pick** — API exists (`random_song`), no App action yet.
- **403 re-ping probe** (rule 40) — the TUI gates entry on capabilities at
  open; the record's in-flight distinction (scan pending vs turned off) is
  finer. Decide whether the probe lives in the App (both surfaces gain it)
  or GUI-side.
- **Edit-endpoint-in-results with immediate rebuild** (rule 22) — the TUI
  re-picks via its rows; chips-with-rebuild is the record's shape.
- **Match meters** — the TUI shows stops as plain rows; meters are new.
- **Metadata healing of the cards** (rule 35) — record behavior; check
  whether the TUI backfills.

## Deviations log

- **2026-08-31 — Search pick skipped** (decision at extraction; see Out of
  scope). Revisit when a Discover room lands.
- **2026-08-31 — Keyboard verbs added** (surface requirement): every
  contract verb gets a binding; the record can't answer which — design in
  the canvas alongside the room.
- **2026-08-31 — Save button gets a word** (no icon fonts in cells); the
  record's narrow-screen rationale doesn't apply at min 100 columns.
- **2026-08-31 — Keys settled at implementation**: digit 9 reaches the room
  (existing digits never renumber); setup ↑↓/Enter/x/←→/b; results
  Enter/a/e/E/r/s/o/←→; the pick-methods menu is the keyboard form of the
  card buttons and the chips.
- **2026-08-31 — Narrow-width fallback**: with the queue panel open the
  inline method buttons can outgrow the card; the card then reads "click
  or Enter to choose…" and opens the methods menu instead of clipping the
  row mid-word.
- **2026-08-31 — The 403 probe lives in the App** (clause 40), so the TUI's
  tab gains the scan-pending / turned-off distinction too. The probe names
  the reason only; the nav entry still leaves with the next real ping.
- **2026-08-31 — The same-server guard on "Use playing" is vacuous here**
  (clause 1): a native session plays only the connected server's tracks,
  so no guard is drawn. Revisit if cross-server playback ever lands.
- **2026-09-23 — The capture banner moves into the browser** (clause 4's
  "persistent banner"): it stood on the bar's note row, out of the eye's
  way while a track was being chosen up in the room. Now it is a row over
  the room in the accent, with `[X]` beside it, and the room steps down a
  row for as long as the pick is armed. The DJ's opening-song pick wears
  the same row.
- **2026-09-26 — A results row's click no longer seats the cursor**: it
  plays from the row and leaves the highlight to the keyboard (the kit's
  list-cursor law, docs/ui-kit.md); ↓ picks the cursor up at the top as
  before, and `a` / Enter want it up.
- **2026-09-26 — Clause 1's refusal, live**: "Use playing song" and `J`
  accept the playing row only when it is the session's server's — per-row
  origins made the guard the 2026-08-31 entry called vacuous a real one.
  A failed probe of why the path is off no longer leaves "asking the
  server why…" standing. The pick's Esc outranks the rooms' own Esc, and
  re-entering the room disarms a stale pick (clause 13).
- **2026-10-05 — The TOOLS group grows, the room moves up a row**: the
  Discover room joins TOOLS under this one (docs/ux-contracts/
  discovery-page.md, clause 2) — TOOLS label 13, Auto DJ 14, **Sonic path
  15**, Discover 16, Settings on the content's last row. Digit 9 and the
  `discoveryPathAvailable` gate are unchanged. The "Revisit when a Discover
  room lands" of the 2026-08-31 entry and the third Out-of-scope bullet:
  the room that landed is the history-seeded page, not the record's
  per-song Discover screen that carries "Play a path to…", so entry point
  2 stays unported and the search-pick decision stands. That room borrows
  this contract's capture grammar (clauses 10–13) and its 403 probe
  (clause 40) for its own seed pick and failure taxonomy.
- **2026-11-09 — Two rows under Discover** (discovery-page clause 2): Add
  torrent and Add YouTube close the TOOLS group, so on short terminals
  the block rises in up to three steps; Sonic path stays on 16 from
  100×26 with the footer off and stands on 15, 14 or 13 below that. Digit
  9 and the gate are unchanged. The group packs the rooms it shows (the owner's call, the same day):
  absent, the sonic row's line goes to Discover and the Add rooms under
  it.
- **2026-11-20 — A third row under Discover** (discovery-page clause 2):
  Peer recs joins TOOLS under Discover where the server offers it
  (peer-recommendations.md §1.1). With all six tools Sonic path stays on
  16 from 100×27 with the footer off and stands on 15, 14, 13 or 12 below
  that — 12 only at 100×24 with the footer on, where the block takes a
  fourth step and Files and Search rise into rows 1 and 2. Digit 9 and
  the gate are unchanged.
- **2026-12-03 — The banner drawn by egui in the window** (clause 4;
  library-shell.md clause 8). In every room of the Library it stands on the
  row under the strip, where the cells' is a row lower, and the room under
  it starts where it did. A pick goes from room to room, so its banner has
  one row in all of them; on the cells' row it would meet the first line of
  a room drawn by egui, which will reach 4 points into that row. Clause
  34's *Save as playlist…* still reaches over the nav at 100 columns with
  the queue open, and shows whole there. The owner's ruling 10 of
  2026-12-01 (the three verbs on two rows) ends that when this room has its
  egui face.
- **2026-12-22 — Clause 1's refusal in the room itself.** The entry of
  2026-09-26 has it in a row that the terminal player's tab had and that no
  button of the room presses. "Use playing song" on a card took another
  server's song, and Build sent its path to the server browsed. It says
  "Pick a track on {server}" there now and takes nothing.
- **2026-12-22 — The ends are the user's to choose** (States & flows; clause
  12). Until one of them had been set, the song that played was put in as the
  Start as the room came up behind a pick that was let go: a Start nobody had
  chosen, and another server's song where one of those played. The terminal
  player's tab did so each time it was opened. Both ends begin unset, as the
  States have it, and each is set as it is chosen.
- **2026-12-22 — What was chosen outlasts a sign-in that ran out** (States &
  flows). Build met one; the user signed in again, to the same server and as
  themselves, and both ends were gone, the length was back at 14, and an armed
  pick was let go without a word: every session that came up began the room
  anew. Another server or another account does so now, and at once: until the
  next server had answered, the path asked of the last one was waited for, and
  what that refused was taken for the next one's answer.
- **2026-12-22 — With no session the room's keys rest** (States & flows), as
  every other room's do. A sign-in ran out: the room showed the offline page,
  and its keys still worked the path under it, which nobody saw. Enter put
  that path's songs in the queue, `a` one of them, and `r` asked for the path
  again. The tips line is the one every room has then.
- **2026-12-22 — Esc is the pick's on every screen, under what stands on
  top** (clause 12), for all five picks. On Now Playing, Stats and Admin
  the banner said "Esc cancels", and Esc went back to the Library, or to
  Admin's hallway, with the pick still armed. And under a playlist's
  dialog, this room's menu or a tile's list it took the pick and
  left the window up. Keep a copy's window and the others are above the
  pick only where they hear the keys: one left standing under another
  screen does not keep it. The footer's pick line, whose Enter answers on
  the Library alone, shows there alone; Stats and Admin say what Esc does
  in their own lines (stats-screen.md clause 6, admin-screen.md clause 27).
- **2026-12-22 — A random song is of the server it was asked of** (clause
  2). One that came after the server had been left filled an end of the next
  one's path, threw away the path that was up there and let go of a pick
  that was armed; where none came, that was said over the next server. It
  names its session now, and what comes of another's is dropped.
- **2026-12-22 — The last request wins whatever was changed** (clause 23).
  An answer named the length it was asked for and not its ends. Another end
  chosen in the results asks at once (clause 22), and the path to the old
  one, still on its way, was shown under the new names and ended the wait.
  An answer names all three now, and one for another path is dropped.
- **2026-12-22 — "Switched off" leads with "! "** (clause 40), as every
  warning does (docs/ui-kit.md, Warnings), and so does what is said of a
  song that has no analysis (clause 42). The room says both in English words
  of its own until the languages' files have them; they are wrapped whole for
  the day one has no blanks to break at, as Japanese has none.
