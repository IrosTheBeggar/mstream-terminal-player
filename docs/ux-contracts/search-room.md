# The Search room

| | |
|---|---|
| **Design of record** | The GUI's own: a search whose hits stand behind a menu of classes, with a chip to each class, has no record elsewhere in the family. The room since `888754e5` (2026-08-28), extracted here as it stands at `697a00e1` (2026-12-17): `src/gui/search.rs`, and the search itself in the shared App (`src/tui/app.rs`). The phone's whole-server search (`mstream_music` @ `0aafecf8`, `lib/widgets/browser_toolbar.dart`, `lib/screens/browser.dart`, `lib/singletons/api.dart`) and the webapp's search panel (`mStream` @ `17fc5fe7`, `webapp/alpha/m.js`) are named where this room parts from them. Its egui face (clauses 31–37) is the "Library Screen in egui" canvas (2026-11-30): its Search board, the class menu's count on its Rows board and Main.dc.html's ROWS pattern, with the owner's answers of 2026-12-16; `src/gui/search/egui_view.rs`, hosted by `src/gui/middle.rs`. |
| **Server API** | `POST /api/v1/db/search {search}` → `{artists, albums, title, files, lyrics}`, read at mStream `17fc5fe7`. `search` is 512 UTF-16 units at the most. Each class holds **30 rows at the most**, and nothing in the answer says that there were more. An artist has his `name`; an album its `name`, `album_artist` (null where its rows disagree or name none) and `year`; a song its `name`, `filepath` and `metadata`, and a lyrics hit a `snippet` besides, the line that matched, or null. The route takes `noArtists`, `noAlbums`, `noTitles`, `noFiles` and `noLyrics`, which this player does not send. It is on the federation allowlist, so a peer is searched too. An artist and an album are opened by `db/artists-albums` and `db/album-songs` (library-rooms.md). |
| **Already in this repo** | All of it: this contract is extracted from the code, its egui face with it. The rows, their verbs and their sheet are every list's (track-actions.md); the album's page is library-rooms.md clauses 2 and 8; the order a line gives way in is discovery-page.md clause 155's; the frame round the room is library-shell.md's. |
| **Status** | Extracted 2026-12-17, once the room's faults were mended in both faces and its egui face was built. In the desktop window egui draws it wherever its drill stands, on the session's own server, and since 2026-12-22 on a connected one too. |

## Intent

One box that searches the whole server, and an answer you can find your
way in: how much there was of each kind, the hits of one kind at a time
with why each is there, and the artists and albums among them opened in
place. Whatever the room shows is of the words in its box, and whatever
it has nothing to show for, it says which kind of nothing that is.

## Entry points

1. **The nav's Search row**, the second, and `7`.
2. **`/`**, from every room of the Library where no field is taking the
   keys. It opens the box too, while a session is up.
3. A session that comes up with the room on screen (clause 1).

## States & flows

A search is in one of four states (`App::search_phase`): **never asked**
on this session, **out**, **failed** or **landed**. A landed one has a
drill: the **menu** of the classes that matched; a **class** and its hits;
an **artist** among them and his albums; an **album** and its songs. Each
step down is a press or Enter, each step up the way back, `h`, Backspace
or the row `..`, and the place above comes back with its cursor where it
was, asking the server nothing.

- **What lasts**: the search, its drill, its rows and which chips are on
  stand while another room or screen is up, and while the session is lost
  and the same server comes back, by Try again, by the sign-in or chosen
  again (clause 12). The chips stand over a switch of server too.
- **What goes**: the next search takes the last one's rows, count and drill
  at once (clause 8). A switch of server takes the search whole, its words
  with it, and shuts the box. The chips are all on when the player starts,
  and are not saved.

## Behavior contract

### The box

1. **The box opens** by a press on it, by `/`, and by itself where a search
   is the next thing to do: as the room comes up, as its nav row is pressed
   again, as a session comes up under it, and as another screen (Stats, Now
   Playing) gives way to it, while nothing has been searched on that session
   or the last search failed. Over a search that is out or has landed it
   stays as it was, and a search that fails with the room on screen opens
   nothing. It opens only with a session up, with the words it had, the
   caret after them. Opening it puts both of the room's
   hands down (clause 14), for it takes their keys.
2. **While it is open every key but Ctrl+C, which quits, is the box's**,
   ahead of the queue panel's and of an armed pick's: `q`, the digits, `C`,
   Space are letters in it. A letter goes after the last one, and Backspace
   takes the last away. The arrows, Tab, Home, End and the rest do nothing.
   - **A paste in the desktop window** is typed after the last letter: its
     first line alone, a tab as a space, 4096 characters at the most. It
     brings no Enter, so it asks nothing.
3. **Enter searches** the words in it, with no space kept at either end,
   cut to the 512 UTF-16 units a server takes and never inside a character;
   the box then says the words as they were asked. The keys go to the list,
   from the queue panel too, and the rows' cursor is up for the hits to
   land under. Nothing is asked before Enter.
   - **Words already on their way** are not asked twice: Enter shuts the
     box and waits on.
   - **A search that landed or failed** is asked again by its own words.
   - **With nothing but spaces** Enter is Esc, over a search still out too:
     it lights no row, there or to come, and leaves the keys where they
     were.
4. **Esc shuts it and puts back the words last searched**, so that the box
   at rest names the rows under it. Where nothing was searched, what was
   typed stays. The hands stay down.
5. **A press that acts on the list ends the typing** as Esc does, and then
   does what it says: one on a row, on a row's verb, or on the way back, and
   the press of either button that opens a song's sheet. Leaving for another
   room, by any way there is, ends it too. A chip, the wheel, the list's
   thumb and the queue panel leave the box open, and so does another screen
   (Stats, Now Playing), which comes back to it.
6. **Under what stands over the room** an open box loses its keys and the
   input method's caret: under a modal, a sheet, the quit's gate, quick
   config and the empty queue's Recently played list. The input method is
   off there, and the window types no paste into it. Its look stays, the
   accent's edge and the caret painted after its words, as every open
   field's does under them. Put away, the box has both back. Under the
   server menu it keeps them: any key but Esc closes that menu and goes on
   into the box (multi-server.md clause 12).
7. **An armed pick under an open prompt**, the box's or a room's filter:
   Esc ends the prompt and the next Esc lets the pick go. Over a filter kept
   by Enter the first Esc clears the filter. The banner's `[X]`, and the MP3
   Player tab as it opens, let the pick go at once, an open prompt with it.
   No pick goes home while it still stands.

### One search

8. **The words in the box at rest, the rows, the counts and the place line
   are all of one search.** So the rows, the counts and the drill of the
   last one go as the next goes out, not as it lands: what stands while it
   is out is the wait (clause 11). A way back never leads into the hits of
   other words.
9. **Only the search waited for is heard**, and once. An answer to other
   words, to words of the server before, or a second answer to the same
   words fills nothing, and leaves the class that was opened meanwhile
   open. Words asked twice, with others between, take the first answer
   that comes, whichever ask it is of. One that comes after its words were
   called failed still lands.
10. **A failure is the search's own.** The room says it failed (clause 11),
    the note line says why, and no other room's wait ends with it; nor does
    another room's failure end this one's. Where the same words were asked
    more than once, only the newest ask's failure is the search's
    *(2026-12-22)*: an older one's says nothing, for the newest is still on
    its way. A search whose thread is lost fails by itself. An expired
    sign-in ends it too. On a peer browsed over its own tunnel a guest
    ticket that runs out does not *(2026-12-22)*: the search stays out, as
    an artist or an album on its way does, and is asked again once access is
    renewed, which is a newer ask, or fails with the reason where it cannot
    be (multi-server.md clause 27).

### With no row to show

11. **The room says which empty list it is**, where its first row would
    stand, the box and the chips over it:

    | State | Words | Ink |
    |---|---|---|
    | Never asked | none | |
    | Out | searching… | the accent |
    | Failed | ! Could not finish the search | gold |
    | Nothing found | No matches found. | dim |
    | Every class that matched switched off | (nothing here) | dim |
    | An artist or an album on its way | listing… | the accent |
    | One that did not come | (nothing here) | dim |

    One did not come where its own ask failed; another room's failure leaves
    it on its way *(2026-12-22; library-shell.md clause 44)*.
    An artist or an album that came and holds nothing keeps its `..`, with
    "(nothing here)", dim, on the row under it where the room holds two.
    As a search goes out the note line says "searching for “moon”…", until
    the next note.
12. **With no session** there is no box, no chip and no row, whatever was
    left: the room says what every room says then (multi-server.md clause
    13). The keys of what is not there rest, the cursor's and the chips'
    hand's, as in every room; those that leave the room, the transport's
    and `q` work, and `m` opens the playing track's sheet. The same server
    back, by Try again, by the sign-in, or chosen again in the server menu
    or the Servers room *(2026-12-22)*, the rows are as they were left.
    Another server comes up with nothing searched and the box open, and so
    does the same one with another account or another address: that is a
    switch (multi-server.md clause 13).

### The chips and the two hands

13. **The five chips**, Artists, Albums, Titles, Files and Lyrics, say which
    classes the menu shows. All are on at the start, any may be off, and all
    may. A chip that is off hides its class's row, and the rows under it
    close up. Nothing is asked of the server, which answers every class at
    once, and no count changes (clause 18). Inside a class or a drill every
    row shows, and the chips stand and work for the menu to come back to.
    A press on a chip flips it.
14. **Two hands, each by the list-cursor law** (docs/ui-kit.md, List
    cursor), and they may be up together, for their keys are different ones.
    - **The rows' cursor**: ↑ ↓ a row, PageUp PageDown ten, held at the
      ends. Down, its first key shows it where it rests and moves nothing.
    - **The chips' hand**: no chip is ringed as the room opens. The first
      ←, → or `t` only brings the hand up where it was left; then ← → move
      it, held at the ends, and `t` flips the chip under it. A press on a
      chip leaves the hand's place there, and the hand down.
    - **Esc** puts both down, but ends a pick first; with neither up it does
      nothing. Opening the box and leaving the room put both down, and a
      press on a row the rows'.
15. **The rows' cursor is always on a row that shows.** A class switched off
    under it hands it to the next that shows, else to the one before; with
    every class off there is none, and the first to come back takes it. ↑ ↓
    and the page keys step over what is hidden. Enter, and a step back by
    key or by press, leave the cursor's row in view. The wheel and the thumb
    move no cursor, so they may take a held row out of view, and Enter, `a`,
    `N`, `P`, `m` and `c` act on it there still, as in Files (the log, Left
    as they are).

### The place line

16. **The line under the chips says where the drill stands** (the owner's
    answer of 2026-12-16). It is blank while nothing was searched, while a
    search is out, after one failed and over one that found nothing.
    - **At the menu**: how much the search found, alone, "20 matches".
    - **Inside**: the way back, named for where it goes; a small pointer;
      what was opened; and at the right how much it holds. Inside a class
      "◂ 20 matches ▸ Titles" and "8 items"; inside an artist opened from
      his class "◂ Artists ▸ Vela"; inside an album "◂ Vela ▸ Cassini · 2019",
      or "◂ Albums ▸ Cassini — Vela · 2019". An album's credit and year are
      as on its page (discovery-page.md clause 156): the credit is not said
      while the way back says it. Where the rows disagree on one, an album
      opened from an artist's list names them all, and one opened from the
      Albums class names nobody, for its hit does not say who they are. An
      artist's loose songs are Singles, with neither.
17. **The way back is one step out, as `h` is**, and it always stands inside
    a drill: while what was opened is on its way, and after it failed. Its
    chevron and its word are one button; the pointer and the rest of the line
    take no press. A press on it hands the keys back from the queue panel,
    and leaves a held cursor held.
18. **The counts** are of every class the search found, whatever the chips
    hide. A class of exactly 30 reads `30+`, for a server gives no more and
    does not say so, and a sum that holds one wears the plus too, "63+
    matches". An older server's larger class is counted as it is, and so are
    an artist's albums and an album's songs, which come whole. The words
    take the language's plural, a count with a plus its form for many.
    What is on its way, or did not come, has no count; what came and holds
    nothing has "0 items".
19. **Short of room the line gives way** in the order of an album's page
    (discovery-page.md clause 155), by one ladder for both faces: the count
    goes; the year; the way back shrinks to its chevron, the pointer going
    with its word; the credit is cut, and goes; then the name is cut. A
    credit that went whole gives back what fits without it. A credit the way
    back named is said once its word has gone.

### The rows

20. **The menu** has a row for each class that matched and whose chip is on,
    in the chips' order: the class by its chip's name, "Files" and not
    "Filenames", and at the right what it found, with clause 18's plus.
21. **A hit says what it is, and then, standing back, what tells it from the
    next or why it matched** (the owner's answer of 2026-12-16), the two
    parted by a dot, on one line. The hits are in the server's order, under
    `..`.
    - **An artist**: his name.
    - **An album**: its name, its artist and its year, "Cassini · Vela ·
      2019", or the one of the two that is known, and its name alone where
      neither is; where its rows disagree on an artist, the year alone.
    - **A title**: "artist - title", as in every list: the title alone where
      no artist is known, and the file's name where no title is.
    - **A file**: its name, then its folder from the library down.
    - **A lyrics hit**: "artist - title", then the line that matched, its
      breaks and runs of space made one space each; nothing where the server
      sent none. It is cut so that the word that matched is seen (clause 23),
      which is not marked in it.
22. **What was opened out of a hit** says itself as its own room does, once
    (library-rooms.md clauses 2 and 7). An artist's albums are a list here
    and not a wall: each its name and its year, with the artist before the
    year only where he is another, and his loose songs Singles. An album's
    songs are their numbers and titles, an artist only where he is another.
23. **A row too long is cut with an ellipsis**, the name and what follows it
    as one line, at its end. Two things give way at their head besides, so
    that the part that tells stays.
    - **A folder**, as every path does: its end is what shows.
    - **The line of a lyrics hit**, where a cut at its end alone would take
      the word that matched: it starts, behind an ellipsis, at the word
      before that one, or at that word where the two have no room, and runs
      on from there. That word is one that a word searched begins, compared
      as the server's index does: without case or accents, quotes and
      hyphens being no letters of a word, and a word searched with `-`
      before it left out. Of several words searched the longest the line has
      is the one shown, at its first place, so "keep a lighthouse" shows the
      lighthouse and not the "Keep" the line began with. The line never
      starts inside a word: an apostrophe is part of the word it stands in,
      and so are an accent or a turned quote typed for one, Catalan's dot,
      and the marks of no width between two letters. Where the line has none
      of the words, or the row no room for a letter of it, it is cut at its
      end alone. An ellipsis of the server's at the line's start gives way to
      the row's, and so does a run of signs before the line's first word,
      where that is the word that matched.

    Either is cut at its head once, to the room the row's verbs leave, and so
    does not move as the pointer comes; where the name leaves it next to
    nothing there, it has the row's whole room and the verbs cover its end.

    With the verbs up, what follows a name goes where they would leave no
    letter of it, and a folder cut at its head where they would leave fewer
    than four: the name stands alone then, where it stood. So does the
    artist beside a song of an album's. No row says two ellipses with nothing
    to read between them.
24. **What a row does.** A press, or Enter with the cursor up, opens a
    class, an artist or an album, climbs by `..`, and plays a song. A song
    has the four verbs of every list under the pointer, and its sheet on a
    right press or `m`; `a`, `N` and `P` add, add next and play now
    (track-actions.md). On a class, an artist or an album there is no verb
    and no sheet: a right press, `a`, `N` and `P` do nothing, and `m` opens
    the playing track's sheet, as it does with the cursor down.
25. **Playing a hit queues its whole list from there**, as every other list
    does (the owner's answer of 2026-12-16): the class's songs, or the
    album's, replace the queue, and the one pressed plays.
26. **A rating reaches the hits.** Set on a song anywhere, it is on that song
    in every class it was found in, and stands there as the class is opened
    again; a server that refuses it takes it back there too.
27. **A pick over the room**: its banner stands over it and the rows are one
    fewer. Songs show no verbs, a press or Enter on one answers the pick, and
    the drill goes on as before. A right press still opens a song's sheet,
    and `a`, `N` and `P` still work.
28. **On a connected server** the room searches that server, and has the
    face it has on your own *(2026-12-22: in the desktop window it was the
    cells')*. A song, a hit or an opened album's, wears its copy's mark in
    its lead (discovery-page.md clauses 161 and 162), asked for by the
    words searched, whatever is being typed, with the mark's words as its
    tooltip. The place line says what it says on your own server, inside an
    album too: no read-only, no word of Keep a copy's and no copy's state,
    for a search is about many things. `c` on a held song opens Keep a
    copy, and stowed it does nothing. `C` opens the Copies list while your
    own server's gate is open, with your own server up as with a peer's
    (discovery-page.md clause 158).
29. **The tips line**, with key hints on, is the box's while it takes the
    keys, whatever the queue panel holds and whatever pick is armed: "type ·
    Enter search · Esc cancel". Else a layer's come first, then the queue
    panel's while it has the keys, then an armed pick's. Else it names the
    rows' keys while their cursor is up, and how to bring it up while it is
    not, with Keep a copy's `c` where it would keep the held song, and `C`
    while a copy moves or one failed, where there is room. The box's tooltip
    says what a press on it does, with `/` while key hints are on, and only
    while it is shut. The chips, the way back and a row's words have none.

### In cells

30. **Where the cells draw it**, from the room's first row: the box a rounded
    card three rows tall and the room wide, its border dim, bright under the
    pointer, and the accent with a blinking caret while it is open; the chips
    on the row under it; the place line on the next; and after a blank row the
    list, down to two rows short of the bar: 15 rows at 30, 9 at 24.
    - **The chips** stand two cells apart, or one where the five would
      outgrow the room (Japanese, at 100 columns with the queue open). On is
      the ok green, bold, under the pointer too; off is dim, and bright and
      bold under it. The hand is a slab of the chip's **own** state, the ok
      green or the dim, its word in ON-ACCENT, bold, but not bold on a dim
      slab of 16 colours, where some terminals draw bold black in that very
      grey.
    - **The place line**: the way back dim, bright and bold under the
      pointer, the pointer and the name bold, the year and the count dim, the
      count ending a cell in from the room's right with two cells kept
      before it.
    - **A row's name** has ten cells fewer than the list, and what follows
      it is dim, or in the selection's colours on the keyboard's row. A folder
      or a line wants twelve cells beside the verbs (clause 23).

### Drawn by egui in the window

31. **In the desktop window, egui draws the room**, inside the Library's
    frame and a part of it as Files is (library-shell.md clause 12), in
    every state and wherever its drill stands, the artists and albums
    opened here with it, whoever's server is browsed *(2026-12-22: a
    connected server's was the cells')*.
    - **Where.** In the room's columns (library-shell.md clause 1). With T
      the top of the room's first row (y 32, or 48 under a pick's banner),
      the field is T to T+34, the chips T+42 to T+62, the place line T+64 to
      T+84, and the rows run from T+88 in whole rows of 20 points: 14 at
      800×480, 9 at 800×384, 8 there with key hints on, and 30 at 1280×800;
      one fewer under a banner. There is no line one and no line two.
    - **Right edges.** The field, the chips and the place line end 8 points
      in from the room's right, the rows 10 in, as in Files. In a wide
      window the field is as wide as the room.
    - `MSTREAM_WINDOW_CELLS=1`, a terminal and the frames before the window
      exists keep the room in cells, as clauses 1–30 tell it.
32. **The field** is the kit's: 34 points tall, the magnifier 10 points in,
    the words 30 in, at 14 points. At rest its edge is the strong one, its
    words in the text colour on one line, cut with an ellipsis, or with none
    "(type to search)", dim. Under the pointer the edge is the dim, with the
    hand and the tooltip. Open, the edge is the accent's wherever the pointer
    is, and the words are windowed to a steady caret after them, what the
    input method composes underlined before it; before a letter the caret
    stands alone, with no placeholder. The whole of it is one press. Open, a
    press on it changes nothing, and the arrow stays over it. The input
    method floats its words at the caret, from the first frame the box is
    open.
33. **The chips** are the kit's toggle chips (docs/ui-kit.md, Toggle chips):
    20 points tall on one line from the room's left, a lamp and a word as it
    is written elsewhere, in normal case (the owner's answer of 2026-12-16).
    On, the two are the ok green, under the pointer too; off, the lamp is
    unlit and the word dim, in the text colour under the pointer. The
    keyboard's hand is the raised fill and the accent's ring round the chip,
    which keeps its own state inside. Where the row is short of room the
    chips stand closer, then their words are smaller, and only then cut: in
    every language they stand whole on one line at 800 points with the queue
    open.
34. **The place line** is an album's line one (library-shell.md clause 40)
    with the small pointer after the way back at every step: the way back
    dim, in the text colour and the semibold under the pointer, with the
    hand; the name and an album's credit in the semibold; the year and the
    count dim, their figures in the monospace, 16 points kept before the
    count. The credit is cut to 96 points at the least. At the menu the count
    is dim at the room's left. The way back's box is as wide as its word at
    rest or lit, whichever is the wider, so the word is never cut with room
    beside it, and nothing moves as it lights.
35. **The rows** are Files' (library-shell.md clause 15): 20 points, a lead
    of 20, the name 24 in, the same verbs, ring and thumb, and on a
    connected server the same marks of copies (clause 28). What follows a
    name is dim in the regular however the row stands, and starts where the
    name ends lit or at rest, so it does not move. A class's count is at its
    row's right, dim in the monospace, where a length stands, and the name
    runs to 8 points before it. An artist or an album has nothing there, so
    its words run to 8 points before the row's end. An album's songs have
    their numbers' column (library-shell.md clause 41). A folder or a line
    wants 96 points beside the verbs (clause 23).
36. **With no row** the words of clause 11 stand on the first row's line,
    the waits behind the kit's searching shape. With no session "Search"
    stands alone, dim, where Files has its name, over what Files says then
    (library-shell.md clause 16).
37. **The pointer and the keys** are Files' (library-shell.md clauses 10 and
    17): the room is dead and unlit under every modal, popup and hung list,
    and works beside the quit's gate's box. The keys are clauses 2–4, 14
    and 15 in either face, and go by the rows on screen.
    - **A press on a row**, left or right, acts on the row that was on
      screen as it came down, and on nothing where another list came to
      stand there since: a class opened, an artist's albums landed, a class
      switched back on over it. So does one on the way back, which is a
      button of its own at each step.
    - **The wheel** over the room moves the list a row a notch.

## Wording

| Key | English |
|---|---|
| `gui.nav.search` | Search |
| `gui.search.placeholder` · `gui.search.edit_tip` | (type to search) · Edit the search — / (" — /" only while key hints are on) |
| `gui.class.artists` · `albums` · `titles` · `files` · `lyrics` | Artists · Albums · Titles · Files · Lyrics |
| `gui.search.matches_one` / `matches_other` (and `_few`, `_many`) | %{count} match / %{count} matches |
| `gui.search.searching` · `failed` · `none` | searching… · Could not finish the search (behind "! ") · No matches found. |
| `act.searching_for` | searching for “%{query}”… (the note) |
| `gui.files.items_one` / `items_other` (and `_few`, `_many`) · `gui.files.empty` · `busy.listing` · `gui.lib.singles` | %{count} item / %{count} items · (nothing here) · listing… · Singles |
| `gui.tips.search_edit` | type · Enter search · Esc cancel |
| `gui.tips.search` | ↑ ↓ move · Enter open/play · h back · ← → class · t toggle · / edit · a queue · q quit |
| `gui.tips.search_stowed` | ↓ pick a row · h back · ← → class · t toggle · / edit · q quit |

The plus after a count, the dots, the dash before a credit and "artist -
title" are marks, not words. Why a search failed is the server's sentence
or the client's, and the note while an artist or an album loads is the
App's, in English both. The terminal player's titles and menus for a
search ("Filenames", "20 matches") are English too, and its own.

## Out of scope here

- **A filter and the whole-list verbs** (browser-top-bar.md): the room has
  neither, so `f` and `S` do nothing in it, and `p` and `A` are the bar's
  own. What plays a class whole is its first song.
- **Hits while you type**: nothing is asked before Enter.
- **Covers on hits**, and **the matched words marked** in a lyrics line: the
  server does not say where they stand, and the row only starts where the
  first of them shows (clause 23).
- **The chips kept, and sent**: they are on again at the next start, and
  the request asks for every class. The phone and the webapp keep theirs.
- **The paired servers searched together**, as the webapp can: one search
  asks one server.
- **Moving inside the query**: the caret stays at its end.
- **A time limit in the browser build**, whose player has no such room but
  shares the search: it sets none, so a search that hangs is out until the
  browser gives up. Other words can be asked meanwhile.

## Translation notes

- **The App** holds the search for every shell, so what clauses 3, 4, 8–10
  and 26 say of the words, the rows, the asks and the answers holds in the
  terminal player and in the browser build too; the two hands, the place
  line and the words of clause 11 are this room's. `search_phase` and
  `searched` (the words the rows answer), `end_query_edit`, and
  `Event::SearchFailed`, which names its search, by its words and its ask's
  number (`search_seq`), as `Event::Failed` names every other ask. A search's
  job on a thread answers for itself if it is dropped (`Owed`,
  `src/tui/worker.rs`).
- **Both faces** read one answer to each question, in `src/gui/search.rs`:
  `shown` (the rows on show, by their places in the pane), `settle` and
  `window` (the cursor on one, and the rows on view), `place_line`,
  `row_words`, `no_rows` and `holds_nothing`. A lyrics line's `Line` knows
  the word that matched, and says where the line starts in the room a face
  measures (`at_the_match`); `tells` whether the verbs leave enough of what
  follows a name to read. `box_open` says whether the box has the keys: the
  App's `editing_query` alone can be left set with another room up, and
  `Gui::forward` ends it before the first action there. `arrive` opens the
  box for the nav, for a session and for the way back from another screen,
  `acts_on_the_list` names what ends the typing, and `Gui::let_pick_go` lets
  a pick go over any prompt.
- **Cells**: `search::draw`, its rows by the shell's `draw_worded_rows` and
  its place line by `keep_doors::Head::search_place` and `fit_album`. A
  legacy console swaps the chevron, the pointer and the dash for glyphs it
  has.
- **egui**: `src/gui/search/egui_view.rs`, drawn from `search::view`, with the
  browse rooms' `Pen` (`src/gui/browse/egui_view.rs`): `album_line` for the
  place line, and `Rows` with `Places::At`, for a list that hides some of its
  pane's rows. Its three lines stand over the rows as two lines kept for
  strips do (`LINES`). `middle::room_slot` windows the rows and notes the open
  box's caret in the cells' draw order, and the pass moves the note to where
  it drew it.
- **The script's dumps** (`MSTREAM_WINDOW_SCRIPT`) name the field
  (`EditQuery`, open too), the chips (`Chip`), the way back (`SearchBack`)
  inside a drill, then each row by its entry's place in the pane, a song's
  verbs after it.

### What the tests pin

- **The search** (`src/tui/app/tests.rs`, `src/tui/worker.rs`,
  `src/api/types.rs`): the rows, the count and the drill gone at the ask;
  words trimmed and cut; a stale answer, a second one, a stale failure and
  an older ask's of the same words unheard; each way of failing, a lost thread's among them; a rating in every
  class; a hit with no name, and the matched line read.
- **The room** (`src/gui/search/tests.rs`, in cells, and the rows' words in
  both faces): the box's keys in its room alone, by every way out of it,
  ahead of the queue's; the five picks let go over the box and over a filter;
  what ends the typing and what does not; when the box opens by itself; the
  cursor under all 32 settings of the chips; the page keys; the chips' hand,
  and its word legible on every palette; the chips and the place line in ten
  languages, the line at every width; every empty list's words; the counts;
  what every hit says, and the word that matched in a lyrics line; no key
  working what is not there with no session.
- **The face** (`src/gui/search/egui_view/tests.rs`): its slot and its caret,
  the field, the chips, the place line and its give-way, the rows and their
  presses, the states, no session; and every line of it at every scale, in
  ten languages, at the floor and wide.
- **The two together** (`src/gui/chrome/tests.rs`): what can be pressed,
  state by state, and one script of keys, presses and answers through both
  faces, which must agree after every step on the model, on what was asked,
  on what can be pressed and on what the room says; the room dead under
  each layer; the caret under quick config and Recently played; and a
  connected server's Search egui's too, asking how the same copies stand as
  the cells do, and marking the same songs.

## Deviations log

- **2026-12-16 — The owner's four answers**, before the room was built.
  - **The chips' look** (Q-S6-1; clause 33): the board's lamp and chip, with
    the words in normal case as they are written elsewhere, not its spaced
    capitals, on one line, closer together where a language is long.
  - **What the line under the chips says inside a class** (Q-S6-2; clause
    16): the place, with a way back the pointer always has, not the board's
    "20 matches" everywhere.
  - **What a hit says** (Q-S6-3; clause 21): all three, an album its artist
    and year, a file its name and then its folder, a lyrics hit the line that
    matched, one line a row.
  - **Playing a hit** (Q-S6-4; clause 25): the whole class from there, as
    before. The phone plays a search hit alone.
- **2026-12-17 — Extracted, mended in both faces, and drawn by egui in the
  window.** D-S6-1 to D-S6-41 are the slice's decisions.
  - **Told to the owner, and not asked**:
    - the next search empties the last one's rows at once (clause 8);
    - Esc puts back the words searched, so the tips say "Esc cancel" where
      they said "Esc done" (clause 4);
    - no chip is ringed until ←, → or `t` (clause 14), where one always was;
    - a folder is cut from its head (clause 23);
    - a class of 30 reads `30+` (clause 18).
  - **Mended in both faces**, each a break of clause 8 or of a law of the
    kit's:
    - the last search's rows, count and way back stood under the next one's
      words until it landed, and for good where it failed; a blank Enter and
      an Esc left words in the box that the rows did not answer;
    - a search out, one that failed, one that found nothing, every class off
      and an artist on his way all read "(nothing here)", or nothing;
    - the box kept the keys after the room was left by a way that is no nav
      row, so another room's filter typed into it unseen; with the queue
      panel holding the keys a `C` in a word cleared the queue; and an armed
      pick's `[X]` ended the box and left the pick standing;
    - a press on a row left the box with the keys;
    - ↑ and ↓ stopped on classes switched off, and Enter opened one unseen;
      PageUp and PageDown did nothing; Enter and back could leave the cursor
      out of view;
    - the hand on a chip hid whether it was on; the chips were measured in
      letters, so in Japanese and Chinese they ran into each other;
    - the way out of a drill was the row `..` alone, which is not there while
      one loads or after it failed;
    - the menu said "Filenames" under a chip that says "Files", in English in
      every language, as the count was; two albums of one name were two rows
      alike; a file's row did not say the file; the line that matched was
      thrown away, and one song with no name lost the whole answer;
    - a rating did not reach a class opened again; and another server kept
      the last one's count.
  - **Mended after the live tour and the check of this contract**, in both
    faces:
    - a lyrics hit's line was cut before the word that matched: at 800×480
      three of five hits for "lighthouse" never said it (clause 23);
    - under the pointer a folder cut at its head was cut again at its end,
      and read "03 Cassini III.wav · ……" (clause 23);
    - with no session the room's keys worked the rows kept for the same
      server's return: ↓ and Enter opened a class, or replaced the queue,
      behind "couldn't connect", and `m` opened the sheet of a song nobody
      saw. Files' did so too. Both rest now, as the list rooms' did, and the
      tips line is the one every room has then (clause 12);
    - a blank Enter over a search still out lit the first of its hits, though
      it had asked for none (clause 3);
    - a session changed while another screen was up left the box shut on the
      way back (clause 1).
  - **The looks the canvas chose that the cells do not have**: one field
    with a magnifier for the card (D-S6-34); a lamp to each chip, the ring
    round the hand's (D-S6-36); figures in the monospace (D-S6-37).
  - **The plan, not the board, where they part**: the words in normal case
    and the place line, by his answers above; the chip last pressed wears no
    ring, which the board's own note calls a fault of the cells'.
  - **Settled in the build**:
    - the place line gives way as the album page's line one does, by its
      ladder, where the plan had an order of its own;
    - a folder has the row's whole room where its file's name leaves it less
      than 12 cells, or 96 points, beside the verbs. At 100 columns with the
      queue open that is the usual case in cells;
    - the way back's word is measured in both of its faces on every room's
      line, for a "1" is wider in Segoe UI's regular than in its semibold and
      "11 matches" was cut at rest (library-shell.md clauses 30, 38 and 40);
    - quick config and the empty queue's Recently played list take the keys
      and the input method's caret from any field under them, Files' filter
      too, and leave its look as it is (clause 6; auto-dj.md clauses 58 and
      68).
  - **Where the two faces part**:
    - how many rows stand: 14 here and 15 in cells at 800×480, 30 and 35 at
      1280×800;
    - the room's name with no session, which the cells do not draw;
    - a press heard as the list changed under it: in cells it acts on what
      stands there now, here on nothing;
    - a press on a chip's box, which takes its lamp and its air here and its
      word's cells there;
    - how far a folder's name is cut, and where a lyrics line starts, by the
      room each face's verbs leave.
  - **The stand-in faces**: Search's egui tests ran in Verdana, Arial, DejaVu
    Sans and Noto Sans besides the system's own, and passed in each.
  - **Left as they are**, in both faces:
    - what is out of scope above;
    - Ctrl and a letter types the letter into the box, as into a filter, but
      for Ctrl+C and the window's copy and paste;
    - a held row that the wheel or the thumb took out of view is still the
      one that Enter, `a`, `N`, `P`, `m` and `c` act on, as in every list
      (docs/ui-kit.md, List cursor);
    - the current server chosen afresh while its session is down is a switch,
      and takes the search that Try again would have kept *(2026-12-22: no
      longer; that day's entry on it)*;
    - on a peer reached directly, its guest token running out ends a search
      that is out, as an expired sign-in does, though the session stays and
      the token is renewed: the room says it failed, and nothing asks again
      *(2026-12-22: no longer; that day's entry)*;
    - an artist or an album on its way whose wait another room's failure
      ended says "(nothing here)" until it comes *(2026-12-22: no longer;
      library-shell.md clause 44)*;
    - of "moon", "light" and "moon" again asked in a row, a failure of the
      first is taken for the third's until that one lands *(2026-12-22: no
      longer; that day's entry on failures)*;
    - a session lost while the box was open leaves it open for the same
      server's return, unless the room is left first;
    - an album from a server older than 6.31 comes with no credit, so each
      of its songs names its artist.
- **2026-12-22 — A search waits through a renewal** (clause 10). On a peer
  browsed over its own tunnel, which only the GUI does (multi-server.md,
  that day's entry), a guest ticket that ran out ended the search that met
  it: the room said "! Could not finish the search", or "(nothing here)"
  where an artist or an album was on its way, and nothing asked again once
  access was renewed. Each waits for the renewal now, and is asked again
  with it (multi-server.md clause 27).
- **2026-12-22, later — A connected server's Search drawn by egui in the
  window** (clauses 28, 31 and 35; library-shell.md, that day's entry on
  its other rooms). It was the cells'. It has the face it has on your own
  server, and its songs have the marks of their copies in their lead. The
  place line has nothing more there, in an album opened from a search too,
  as in cells.
- **2026-12-22 — The server chosen again keeps the search** (clause
  12). With its session down, the server one was on took the search and its
  words with it where it was pressed in the server menu, or chosen in the
  Servers room: a press that means what Try again means. It keeps them now,
  as Try again does (multi-server.md clause 13).
- **2026-12-22 — A failure is of one ask** (clauses 9 and 10). It was
  told by its words alone. Of "moon", "light" and "moon" again asked in a
  row, a failure of the first ended the wait for the third: the room said
  "! Could not finish the search" with the answer on its way, until it
  landed. So it did where a search was asked again after a renewal and the
  first ask of it failed later. Each ask has a number now, and only the
  newest one's failure counts.
