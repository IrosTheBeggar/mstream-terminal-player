# Multi-server and the queue

| | |
|---|---|
| **Design of record** | `mstream_music` @ `origin/master` (`72501f4`, 2026-09-15) — `lib/objects/server.dart` (the record: identity, kinds, federation and transport), `lib/singletons/server_list.dart` (`ServerManager`: the list, the current and default server, switching, removal, the peer reconcile, tunnels-follow-the-queue), `lib/util/server_tree.dart` (display grouping), `lib/screens/manage_server.dart` (Manage Servers, the row menu, the remove dialog), `lib/screens/add_server.dart` (add / edit / Test Connection, Quick Connect, the repair sheet), `lib/main.dart` (the app-bar picker), `lib/singletons/browser_list.dart` (the home rows: the read-only note, the NETWORK group, the no-server row), `lib/util/queue_actions.dart` (the queue verbs), `lib/widgets/queue_list.dart` (the panel), `lib/media/audio_stuff.dart` (the handler: the removal sweep, the failure walk, restore), `lib/singletons/queue_store.dart` (`queue.json`), `lib/util/stream_url.dart` (the per-item URL), `lib/screens/share_playlist_dialog.dart` (the single-server rule). Where the record disagrees with itself, this contract says so. |
| **Server API** | `GET /api/` (capabilities — `federationBrowse`, `federationDirect`, transcode, discovery) with `GET /api/v1/ping` as the older fallback; `POST /api/v1/auth/login`; `GET /api/v1/federation/peers` (a parent's peer list, caller-scoped); the parent's proxies for a peer — `/api/v1/federation/peers/:id/api/*` (browse), `/api/v1/federation/peers/:id/stream/*path` (bytes, Range forwarded, no transcode), `/api/v1/federation/peers/:id/art/*path`; `GET /api/v1/federation/peers/:id/access` (a direct guest ticket, mStream #943); `GET /api/v1/iroh/code` (LAN Quick Connect). Checked against mStream 6.28.0 (`c791799a`). |
| **Already in this repo** | Config: `ServerEntry` (url, username, last_path, per-entry `self_signed`), `default_server` outranking most-recently-used, `Credentials` (tokens + Quick Connect pairing codes), `preferred_server` / `set_default_server` / `remove_server` (the ONE flow that drops a pairing code) / `touch_server`. Session: `Session { server, server_id, tunnel_code, token, self_signed }`, `App::adopt_server` (a switch keeps what is streaming and keeps the queue, whose rows carry their servers — see clause 11). The GUI's servers room (`src/gui/servers.rs`): the header dropdown, the add chooser (Standard connect · Quick Connect with mDNS rows), Manage Servers with switch · edit · make default · pair phone · remove, a one-shot validation client, sign-in-needed answers opening the form. Engine: per-host TLS trust. The queue: `Queue` of `Track { filepath, metadata }` — **no origin** — with `Queue` / `QueueAll` / `RemoveFromQueue` / `ClearQueue` / `ToggleRepeat` / `ToggleShuffle`, `play_listing` / `queue_listing`. **Missing**: federated peers as browsable entries, queue items that carry their server, cross-server playback and per-server tunnels, the failure walk, queue persistence across launches, and the bundled-server mode. |
| **Target surface** | the GUI player — the servers room and the queue panel — with the origin-carrying queue landing in the shared App so the TUI follows |
| **Status** | contract extracted 2026-09-17; **one addition beyond the record** (§ The bundled server, clauses 50–58) requested for the installers. **Implemented 2026-09-18** in the shared App and the GUI (six commits on the PR branch), open questions 1–5 settled on their leans; **clause 38 and clause 27's direct sentence implemented 2026-09-19** on the shared `mstream-iroh-tunnel` crate (tunnels kept by identity, the grace, the ladder, the hold; guest tickets, a peer over a tunnel of its own), **verified live 2026-09-20** on a two-server rig — see the deviations log. **2026-12-22**: a peer's session over its own tunnel waits through a ticket that ran out, and asks for no sign-in there; a move of it that failed is made again; and a peer its parent lists no longer hands it back (clauses 23, 24 and 27) |

## Intent

Keep more than one mStream server, and treat the servers a friend shares
through federation as servers of your own — browsable from the same
picker, read-only where their owner keeps the writes. The queue is the
one place all of them meet: every queued track remembers which server it
came from, so a queue can mix servers, keeps playing across a switch, and
comes back on the next launch exactly where it was. Removing a server
takes its tracks with it; everything else about the queue is left alone.
A player shipped inside the server's own installer never lets the user
remove the server it shipped with.

## Entry points

1. **The header's server label** — a dropdown once more than one server
   is selectable (record: the app-bar picker, shown only then). Peers sit
   under their parent; the last row adds a server.
2. **Settings › Manage servers** — every saved server with its actions
   (record: Manage Servers from the drawer, with a ⋮ menu per row).
3. **Add a server** — from the dropdown's last row, from Manage Servers,
   and from the no-server screen (record: the browser's only row reads
   "Welcome To mStream · Click here to add server").
4. **Federated peers arrive by themselves** — once a saved server's
   capability payload says `federationBrowse`, its peers are fetched and
   filed under it (clause 20). Nobody adds a peer by hand.
5. **The queue panel** and the browse rows' verbs — play now, add next,
   add to the end, play from here, add all (clause 32).
6. **Launch** — opens on the default server (clause 10) and restores the
   saved queue, paused, where it was (clause 40).
7. **Bundled mode** — the installer's launcher starts the player with the
   packaged server named on the command line (clause 50).

## States & flows

**The server list** is stored in order; index 0 is the default. Federated
peers are appended as the reconcile finds them and *displayed* grouped
under their parent (an action keys on the entry's identity: clause 4). Each entry
is one of three kinds — a **standard** server (a URL, optional
credentials), a **Quick Connect** server (a pairing code is its identity;
its URL is a placeholder for the live loopback tunnel), or a **federated
peer** (another server's peer, reached through that parent; it has no URL,
credentials, transport or version of its own — every one of those is the
parent's). A peer is additionally **listed**, **missing** (the parent
stopped listing it) or **hidden** (the user parked it); only a listed,
unhidden peer is *selectable*.

**The browsed server** is runtime state, never persisted. At launch it is
the first selectable entry — the default. Switching changes what the
browser shows and nothing else.

**The queue** is independent of the browsed server: each item carries its
origin (the server's identity and the track's path) and resolves its own
URL, token and transport at play time. It persists — items, index,
position, shuffle, repeat — and comes back on launch.

What invalidates what: a **switch** resets only the browse stack;
**removing** a server sweeps its queued tracks and its peers; a peer going
**missing** or **hidden** keeps its queued tracks; a **rename** on the
parent changes a peer's label only.

## Behavior contract

### The server list and identity

1. **Identity is minted at add and never re-derived.** A standard server
   gets a stable local name from its host at save time; editing the URL,
   the credentials or the flags keeps it. Everything durable keys on that
   name — queue origins, peer-to-parent links, the persisted queue.
2. **A Quick Connect server's identity is its pairing code.** Its URL is a
   placeholder and reads as read-only in the edit form; there is no Test
   Connection for it. **Re-pairing** (a rotated code) swaps the code in
   place and persists only once the new code has actually connected; on
   failure the old code is restored and re-dialled. Identity survives a
   re-pair.
3. **A federated peer's identity is its parent plus the peer's row id on
   that parent.** Its display name is the peer's name as the parent
   reports it; a rename there is a new label, nothing more.
4. **Order.** Stored order is display order, except that each peer sits
   directly under its parent. Index 0 is the default and wears the star;
   the Make default action is absent on that row.
   *This surface:* a server that signs in moves to the front of the list,
   and that can be while a row of the picker or of Manage servers is under
   the pointer, or a question about one stands. What is pressed goes to the
   server whose row or words were pressed, and Yes to the one that was asked
   about, wherever they stand by then. The light in Manage servers goes with
   its server too, and the keys with the light. One that was added has it, and
   where a server is taken off the list, what stands in its place then
   *(2026-12-22)*.
5. **Adding — the fields.** Server URL (needed; must parse to an origin;
   stored as scheme + host + port), a **Public access** switch (stands the
   username and password down and persists them empty), an **Accept a
   self-signed certificate** switch (per entry; trusted already while the
   test runs), Username, Password, **Test Connection**, Save. Two tabs:
   Server URL and Quick Connect (a pairing code, pasted or scanned, or an
   mDNS row that carries its address).
   *This surface:* a password that would cross the internet over plain http
   is held back once for each address, with that said, a sign-in's as an
   Add's; the same press again sends it, once the words have stood for 1.2 s,
   counted anew from each press that comes sooner: not a double click, nor
   Enter held still, which is one press in the window. A terminal cannot tell
   a repeat from a press, so there a held Enter does send it where the system
   waits longer than that before it repeats a key. Back is no yes to the words.
   Home is not the internet: `.local`, `.lan`, `.home.arpa` and `.internal`,
   a name without a dot, and the private addresses, a tailnet's among them.
   A password goes with the page it was typed on: Back, or a server picked
   from those found, empties it *(2026-12-22)*.
   *This surface:* one of the servers' dialogs is up at a time: a form, the
   question before a server is removed, or a pairing code's window. Opening
   one closes the server menu, and puts away what was up as its own way out
   does, a password typed there and a code being dialled with it. A pasted
   code whose server asks for a sign-in goes on in the sign-in's form, and
   is kept. Once a form was sent only Cancel does anything until the answer
   comes: the button beside its own says so then, in the place of Back, and
   the close mark and Esc do the same, at a sign-in too. No field of it is
   held then, and nothing else lights under the pointer *(2026-12-22)*. A
   pasted code that is called off opens nothing, however far it had got: the
   server that was browsed is browsed still, and nothing is saved
   *(2026-12-22)*.
   On the Quick Connect page the letters are the code's, and take the cursor
   to it, on whichever row it stands; so is a paste. In no field of these
   forms does Ctrl with a letter type it; AltGr does *(2026-12-22)*.
   The page shows four of the servers found, and the rest by the arrows and
   the wheel. Enter on one that the wheel has left off the page shows it;
   the next Enter takes it *(2026-12-22)*.
6. **Adding — the connect check, in order.** Ping the origin (5 s). A 200
   saves the entry with no token. Otherwise, public access on → "Could not
   reach server. If it requires login, turn off "Public access" and add
   credentials." and stop. Otherwise log in (6 s); success saves the entry
   with the token; failure says "Failed to Login". **Test Connection**
   walks the same ladder with its own words — "Connection Successful!"
   (with " — mStream v{version}" when `GET /api/` answers), "Connected —
   signed in successfully.", "Server reached, but sign-in failed — check
   your username and password.", "Connection timed out.", "Could not
   connect: {error}" — and editing the URL clears the result.
7. **Editing.** URL, credentials and both switches can change. The form
   opens pre-filled (a server with no credentials opens in public mode);
   a login that yields a token replaces the stored one, a public save
   leaves it alone. A peer has no edit form: its row opens Info instead.
   *This surface:* where the server picked is that one, or a peer of it,
   and no session is up, an edit that changes its address, its sign-in or
   its trust has it asked again as it is saved, with those. A session that
   is up goes on with the new sign-in and the trust where it is, and as
   another account it is connected anew; so it does as the server it is on
   is added again. And a form put
   away before its server has answered, an Add's or an Edit's, saves
   nothing and opens nothing *(2026-12-22)*. What it is to save and cannot
   write, it says, and stays with what was typed, but for the password; a
   default, a hide or a removal that is not written is said at the bottom,
   and so is a sign-in that is not kept with its server, once that is up
   *(2026-12-22)*. The MP3 Player page opens an edit to sign in again, on
   the account, not in public mode. A server behind a pairing code has no
   edit here, and nothing opens for it yet; picked in the header it asks for
   its sign-in.
8. **Sessions.** Credentials belong to the entry. The record never
   re-logs-in on a 401: an expired session surfaces as a failed request,
   and the fix is editing the server. *This surface re-prompts — see the
   deviations log — but never at a peer's own tunnel (clause 27), and the
   form opens by itself only where the user's hands are free. While a
   window, the list of the servers or the question before a quit is up,
   the MP3 Player tab writes, the mini player is drawn or a word stands in
   the field that has the keys, the line at the bottom says "this server
   needs a sign-in". The form opens as that is done with and no key or
   button was pressed for a second, but after a pick or Try again at once.
   A field without a word holds nothing back, save on Admin and the MP3
   Player tab, where any field with the keys does. The Stats page and the MP3
   Player tab have no such line: that of their keys says it there. It is let
   go of where the server is asked
   again, is left or is removed. Once the form was put away it stays away,
   whatever is refused after that, until Try again or a pick asks
   (2026-12-22).* The trust in a self-signed
   certificate belongs to the entry as well: *on this surface a server that
   comes up in the place of another, by its answer alone, has the trust its
   own entry has, a connected one its parent's, and one reached through a
   tunnel none. One that is not saved keeps what its sign-in was sent with
   (2026-12-22).* *The sign-in this surface asks for names the server whose
   account it wants, as the list does: a connected one's parent, never a
   port on this computer. What is typed goes where that server stands as it
   is sent. While its tunnel is down nothing is sent: the form says that it
   is offline, and the password is typed again (2026-12-22).*
9. **Each entry shows its server's version** when known ("Server
   v{version}", else "Server version unknown"), and a Quick Connect entry
   that is current shows its path — Direct or Relay — while connected.

### Default, current, switching

10. **The browsed server at launch is the default** — index 0, or the first
    selectable entry when index 0 is a missing or hidden peer. Last-used
    is not remembered by the record. *This surface keeps its
    most-recently-used fallback for a config with no default — see the
    deviations log.*
11. **A switch changes the browsed server and nothing else.** The browse
    stack resets to the new server's home (and its caches go); a Quick
    Connect server's tunnel is brought up *before* the browser queries it,
    a standard server needs no wait. **Playback and the queue are
    untouched**: nothing is stopped, cleared, filtered or re-pointed —
    each queued track keeps playing from its own server. A tunnel the
    queue still needs stays up after the switch (clause 38).
12. **The picker** exists only while more than one server is selectable.
    It lists servers grouped (peers under their parent, a branch glyph and
    "via {parent}" beneath the peer's name), marks the current one, skips
    hidden and missing peers, and ends with Add server.

    *This surface, in the desktop window:* egui draws the header's label
    and its dropdown, the GUI's chrome (the "Top Bar and Transport in
    egui" canvas, its ServerMenu board). The label is bare dim words
    right-aligned before [+], the kit's chevron after them on the strip's
    middle with a picker, in the text colour and the semibold with the hand
    under the pointer; with one server, words alone, with no hover, no hand
    and no picker (mp3-player-screen.md clause 16 has its room). The
    dropdown is the kit's list that hangs, from the strip's foot with its
    right edge a cell in from the window's, as the cells' border ends: the
    panel's fill in the accent's hairline with the canvas's shadow, 28-point
    rows as wide as the longest (24 cells at least, 60 at most), and no more
    rows than the window's rows less eight, as the cells cap theirs. A row
    is a server in the order the cells list them: the current one in amber
    and the semibold behind the kit's pointer mark, the default with the
    kit's gold star at the row's right, a peer as "└ name" with
    " · [direct · ]via {parent}" dim after it on the same row, and
    "+ Add a server" last and dim; the row under the pointer raised, its
    words in the text colour and the semibold. Past its room the kit's
    thumb shows where the rows stand and takes nothing; the gutter it
    stands in is its row's. A press acts as the cells' does, on the press,
    once: a row switches to its server, the add row opens the add form, and
    anywhere else the catcher over the whole window puts the picker away,
    the hand shown over it. The keys and the wheel stay the cells': Esc
    closes it, any other key closes it and goes on, and the wheel moves its
    first row, which the dropdown holds to its room and hands back. It
    floats over an egui page, which stays drawn under it and hears none of
    the pointer while it is up; a layer the cells stack over it (a sheet a
    right press opened, the quit's gate) keeps its own cells.
    `MSTREAM_WINDOW_CELLS=1`, a terminal and the frames before the window
    exists keep the cells' picker.
13. **A switch that cannot reach the server** says "Failed To Connect To
    Server" and leaves the selection standing — the choice was made, the
    server is the thing that failed. *This surface:* a server left for
    another before it answered opens no session, and asks for no sign-in,
    when it answers at last *(2026-12-22)*. The one picked is waited for until it has answered
    itself, and so is a sign-in that is on its way: what another server
    says meanwhile, or a request that fails in a room, ends neither, and
    puts nobody in its place *(2026-12-22)*. A pasted code's server tells
    the form it was pasted in, and the server that is browsed hears nothing
    of it.

    *This surface:* the server the session is on, chosen again while it is
    down, is tried again and not switched to *(2026-12-22)*: in the picker,
    in Manage servers, by Make default, or added once more. It is asked with
    the sign-in, the trust and the pairing code it is saved with, and the
    folder and the search stay. One that is on its way already is waited
    for, and not asked twice. The same server with another account, or at
    another address, is a switch, chosen or edited: what was open may be
    another person's. As a server is saved with another account, the folder
    it was left in is let go of, and so are those of the servers connected
    to it. An edit of the address alone opens in the folder it was in.

    *This surface, in the desktop window:* the App's own error on the note
    line (Wording, `gui.srv.offline`) is set by the bar's egui face in its
    note slot, in the error's gold behind "! ", on the screens with a bar
    (transport-bar.md clause 18); the room's offline words stay the
    room's. The header's egui label goes on naming the chosen server, with
    no sign that it does not answer. In Files, the six list rooms, the
    Albums room and Search, whoever's server is browsed *(2026-12-22)*,
    the room's offline words are drawn by egui
    (library-shell.md clauses 16, 34 and 42, search-room.md clause 36):
    the gold line led by `! `, as every gold line is (the owner's ruling 6
    of 2026-12-01), the hint dim under it, and Try again, the tall
    primary, under the room's name. The `! ` leads the line in cells too,
    in every room that says it (the log, 2026-12-08).
14. **Adding a server.** The record switches to a newly added Quick
    Connect server and leaves a standard add browsing where it was, unless
    it was the first server. *Settled here as "a new server becomes the
    browsed server" — see the deviations log.*
15. **Make default** moves the entry to index 0, switches to it at once,
    and persists the order.

### Federated peers

20. **Discovery.** After a saved server's capability payload reports
    `federationBrowse`, its peer list (`GET /api/v1/federation/peers`,
    with that server's token) is fetched and reconciled into the list as
    peers of it. A server whose payload lacks the flag reconciles to an
    empty list — every peer it had goes missing. A peer never reconciles
    peers of its own.
21. **When.** At launch for every server, on every switch, after an add or
    an edit, when a tunnel the ping was waiting on comes up, and on the
    Federation screen's refresh. The reconcile writes nothing when nothing
    changed.
22. **Matching.** By peer id first; then by name, so a peer the admin
    removed and re-added under a fresh id adopts the old record (its
    queued tracks keep resolving). New peers are appended; a rename
    updates the label only. Every peer's capabilities are pinned off
    (clause 26) at mint and on every refresh, whatever the peer reports.
    *This surface* *(2026-12-22)*: all that is kept of it by its id goes by
    the fresh one with the record: its queued tracks, the default server,
    Auto DJ's server and its seed songs, the plays not reported yet, the
    light in Manage servers. A session on it goes on with it there, in the
    folder it is in, at the moment clause 23 gives; until then the peer is
    called by its name, and nothing says that it is no longer shared.
23. **Missing.** A peer the parent stops listing is **flagged, not
    deleted** — queued tracks point at it. It leaves the picker, its
    Manage row reads "No longer shared by {parent}", and **Forget** (the
    only removal a peer ever gets) drops the record. A missing peer that
    was being browsed hands the browser to its parent. Listed again → the
    flag clears.

    *This surface, for the one being browsed* *(2026-12-22)*: the list comes
    by itself, so the session does not go under the user's hands. The note
    says "{peer}: no longer shared by {parent}", dim, and the session goes
    to the parent once no window, no server menu, no dialog of Stats', of an
    Admin room's or of Auto DJ's and no field being typed in is up, and no
    pasted code is being dialled (the MP3 Player tab's hold nothing up: a
    switch leaves that tab alone); whether the peer was open, on its way or
    had failed. "Reaching {parent}…" covers the note meanwhile, and it
    stands again once the parent has answered. What the peer itself still
    answers does not cover it, that it is connected after all or that it
    refused what a room had asked for: the note says why. Any other error
    does, a song that does not play or a playlist not saved. Where the
    session has gone elsewhere by then, or the peer is listed again, nothing
    moves. A parent that cannot be gone to, its pairing code gone, says so,
    and one that is not saved any more leaves the note: the session stays.
    The parent's list is asked as a session starts on the parent, so a peer
    dropped during a long visit is noticed when the parent is next opened.
    **Forget** of the browsed peer goes to the parent first, as Hide does
    (clause 24).
24. **Hidden.** A user choice that survives every reconcile (a "remove"
    would only last until the parent's list was mirrored again). A hidden
    peer leaves the picker but stays addressable — "Hidden peers keep
    playing what you queued from them." Hiding the browsed peer moves the
    browser to its parent first, whether the peer is open, on its way or
    down, and the sentence above stands once the parent has answered; with
    no parent in the list the browser stays (2026-12-22). **Show** reverses
    it. Hidden reads as parked, not gone (a dimmed row).
25. **A peer's Manage row**: branch glyph, name, "via {parent}"; actions
    Info · Make default (if selectable) · Hide / Show (while listed) ·
    Forget (once missing). **No Edit, no Remove while listed** — a peer is
    the parent admin's data. Row activation is Info. Forget asks in its own
    words, "FORGET SERVER" and "Forget", where a server of the reader's own
    is removed *(2026-12-22)*.
26. **A peer is read-only.** Its home leads with an inert note — "Read-only
    server" / "Playlists and ratings stay on your own server" (the
    terminal GUI says it with one word, "read-only", on the Files crumb
    and the Artists, Genres and Recent headings — the explanation cut on
    2026-10-27, the first thing to give way on a short line; the log; in
    the desktop window egui says it on the same four, dim, and nowhere
    else: library-shell.md clauses 13 and 30; 2026-12-22). Absent on a
    peer: Playlists (tile and add-to-playlist), Rated, ratings and lyrics
    badges, sharing ("Tracks on a shared server can't be shared from here —
    they live in someone else's library."), transcoding, similar-tracks
    and the sonic path, and any federation or network of its own. Present:
    Files, Albums, Artists, Recent, play and queue, Auto DJ (random-songs
    is on the allowlist).
27. **Transport.** A peer's requests ride its parent — the browse proxy,
    the byte proxy (Range forwarded, so seeking works; no transcode, so a
    peer's opus file cannot play — degrade with a clear message), the art
    proxy — authenticated with the **parent's** token. When the parent
    grants a direct guest ticket, the peer gets a tunnel of its own and
    serves `/media` itself with the guest token; the proxy stays the
    fallback (an older peer, a refused mint, a failed dial), and a 401 on
    the direct path refreshes the ticket once through the parent. A
    peer's covers are asked as its `l` (256 px) rendition on either path
    — `?compress=l` on the art proxy and on the peer's own `/album-art`
    (discovery-page contract, 2026-10-17 entry).

    *This surface, for a peer browsed over its own tunnel*
    *(2026-12-22)*:
    - **Going there.** A switch to it asks the peer for its capabilities,
      `GET /api/`, as a move of the session onto the tunnel does: a guest
      may not ask the ping of clause 6. A ticket the peer has refused, or
      one that has run out, is not tried: the parent's proxies carry the
      session while the parent is asked for the next. Nor is a tunnel that
      has lost its way and dials again: they carry it until that is
      connected. The same follows where the peer turns the guest away as the
      switch asks, and the note says "Renewing access to {peer}…". Where the
      switch fails otherwise, Try again (clause 13) goes by the tunnel while
      it is connected, and by the parent else. Where the tunnel comes up, or
      the ticket for one that is, while the switch is still asking through
      the parent, the session moves onto it as soon as it is open; the first
      folder is asked before the move and waits for none. A move asked for a
      session whose place another has taken meanwhile is not made, and one
      asked before its own server was connected once more counts for nothing:
      where the session goes the later answer says. A parent that is a Quick
      Connect server keeps its own tunnel for as long as its peer is browsed:
      a move may fail, a sign-in be typed there first, and Keep a copy, Stats
      and Admin ask the parent whichever way the session goes. It keeps it for
      a queued song of its peer's as well, for as long as Keep a copy is
      offered there (discovery-page.md clause 159).
    - **A move that is due is made until it lands.** The session is due one
      onto the tunnel while that is open and the parent carries it, and one
      away from the port of a tunnel that has gone: onto the tunnel dialled
      since, or the parent's proxies. One that failed is made again after 5,
      10, 20 and 40 seconds, then every minute, and past the tenth failure
      every five; the first failure is said, and no other until one has
      landed. One that has nowhere to go yet, for the parent's own tunnel is
      down too, is made as soon as that is up. A tunnel that has lost its way
      and dials again on its port is not moved onto before it is connected:
      what is pressed waits behind a move, and the parent's proxies answer
      at once.
    - **No sign-in form opens there**: a password would go to another
      operator's server. A sign-in for a peer is made at its parent, the
      account and the token are saved under the parent as at any sign-in,
      and what else is asked of the parent goes with the new token at
      once.
    - **A 401 to the guest token** ends no session. The note says
      "Renewing access to {peer}…", and Files, a library list, an album or
      a search goes on waiting for what it asked. The parent is asked for a
      new ticket. The session moves onto it, or onto the parent's proxies
      where the parent answers `direct: false` or the tunnel has gone, and
      each room that still waits is asked once more for what it waits for.
      At most twice in a row, with no answer between: a peer that took each
      new ticket for the move and refused it for the read would have its
      parent mint them for ever. An album's credit (discovery-page.md
      clause 156) is no room's and waits beside them: it is asked once more,
      and not counted.
    - **Where no renewal will come** the wait ends as a failed ask does,
      Files back in the folder it was opened from, and the note says why:
      "Couldn't renew access to {peer}." where the parent refuses its own
      sign-in or has no new ticket to give, or the peer refuses each one;
      "{peer}: {why}" where the ask or the move failed otherwise; and
      "{parent}: {why}" where the parent's own tunnel is down. The next
      press asks afresh, and is renewed like the first, but where the log
      of 2026-12-22 says that no press helps. With no room waiting the line
      that said "Renewing" goes, unless a queue row is held for it (clause
      37).
    - **A 401 counts against the token that was sent, and no other**, on
      whichever server the session is. The session ends, and a sign-in is
      asked for, only where that token is its own, or the request went
      without one, and never at a peer's own tunnel. A late one, to a token
      the session has left, refuses no newer ticket and signs nobody out of
      the parent; a room that waits on that ask is asked again with the
      token in hand. One from the parent ends what was asked of the parent
      (discovery-page.md clauses 143 and 161), and not the session.
28. **Removing a parent removes its peers** in the same sweep, queued
    tracks included (clause 35). Editing a parent's URL needs no
    propagation — a peer resolves its parent live.

### The queue

30. **Every queued track carries its origin**: the server's identity and
    the track's path. Its stream URL, art URL, token and transport are
    built from **its own** server at play time — never from the browsed
    server. Three URL shapes: a peer through the parent's byte proxy; a
    plain `/media` for a direct peer, a Quick Connect or a standard server
    without transcoding; `/transcode` with codec and bitrate when the user
    asked for it and the server is not known to lack it (unknown reads as
    capable; a peer is pinned incapable). A queue mixing capable and
    incapable servers lands each track on the right endpoint.
31. **Mixed queues are ordinary.** No verb checks homogeneity — batch
    metadata is fetched one request per server, one tunnel is kept per
    referenced server, a rating lands on the track's source server — *also
    while that is the session's and has not answered: it is asked by its
    own address, or nobody is, and then the line at the bottom says that it
    is offline (2026-12-22)*. The single-server rule exists in exactly one
    place: sharing (Out of scope).
32. **The verbs.** Play now (insert after the current track, jump, play).
    Add next (after the current track; at the end when nothing is
    playing). Add to end (never plays). Play from here (replace the queue
    with the view's playable rows in order, jump to the row, play; the
    shuffle variant shuffles that order once and starts at the top — the
    mode is untouched). Add all (append; "{n} songs added to queue").
    Remove (a row leaves; a duplicate track removes the row acted on, not
    the first equal one). Reorder (a grip per row). Clear (no
    confirmation; ends playback; a DJ session ends with it). Shuffle and
    repeat (off · one · all) are absolute states, not toggles from the
    outside. All items are built before the queue is touched, so a failed
    build never leaves it half replaced; a failed row is dropped and the
    jump lands on the nearest earlier survivor.
33. **An empty queue starts playing** on Add all and on a plain
    add-to-queue activation; never on Add next or Add to end. A batch add
    onto an empty, idle queue opens on track 1, not on the last row
    appended.
34. **The panel** is headed QUEUE with "{n} tracks"; empty reads "Queue is
    empty"; the playing row is marked.

    *This surface, in the desktop window:* egui draws the panel
    (library-shell.md clause 9). Its head is QUEUE in small capitals,
    `clear`, and the count with the total time, which give way to `clear`
    where they would meet. A row is an item 48 points tall, with the three
    lines of the log's 2026-09-20 entry; the playing one is told by colour
    and weight, and the empty queue reads "(nothing queued yet)".
35. **Removing a server removes its queued tracks, silently.** Playback
    lands on the current track's new position when it survives, else the
    first survivor after it, else the last survivor; playing state,
    position (when the current track survived), shuffle and repeat are
    preserved. A queue that belonged entirely to the removed server ends
    as a Clear would. A DJ pointed at that server is disarmed. *This
    surface:* one removed while it is browsed is browsed on until another is
    picked. Neither that nor its answer lists it again, nor its peers, and
    nor does a sign-in there *(2026-12-22)*: only adding it does. It is asked
    first, and the safe answer is the one that is lit: Keep stands first and
    Enter gives it, as Esc does; `y` or a press on the other removes the
    server. The second half of the double click that asked does not
    *(2026-12-22)*. Its token and its pairing code go with it. Where
    their file cannot be read or written it is left as it is, for the other
    servers' are in it: the server is removed all the same, and the line at
    the bottom says that its sign-in is not *(2026-12-22)*.
36. **A missing or hidden peer keeps its tracks in the queue**; a missing
    peer's tracks simply fail at play time and walk clause 37.
37. **The failure walk** (a track that will not load): a local copy is
    tried first (n/a here); a tunnel that is not up is brought up and the
    spot re-seeded **without skipping** *(also the picked server's, where
    that came up only at a later dial: its songs play from then on, while
    its rooms stay offline until the user tries again; 2026-12-22)*; a
    transient network error probes connectivity — offline → pause and
    hold, resuming when the network returns; online → retry the same track
    a bounded number of times, then skip. Each skip says "Skipping a track
    that won’t play."
    (debounced). Once every track has failed: offline → "Lost the
    connection — paused. Resumes when you’re back online." and pause;
    online → "Can't play these tracks — check the files or server." and
    stop. Reaching the end of the queue while walking stops or pauses
    silently. A skip never resumes audio over a deliberate pause.
38. **Tunnels follow the queue.** A Quick Connect server's or a direct
    peer's tunnel is kept up for as long as the queue references it,
    whichever server is browsed, and released only after a grace period
    once its last track leaves. The session keeps its own the same way, and
    a peer's session its parent's beside it (clause 27); where one is let go
    under a peer's session, for its ticket was refused, the session leaves
    the port in that same moment, and where the port is handed to another
    tunnel first it leaves it all the same (2026-12-22).
39. **Persistence.** The queue is saved — items (title, album, artist,
    genre, duration, origin, path, art), index, position, shuffle, repeat —
    debounced on every edit and track change, checkpointed every 10 s
    while playing (the checkpoint writes the place alone — the row and the
    second, naming the rows it belongs to — beside rows unchanged since
    their write, and the rows whole when they are no longer on the drive
    as written), and flushed when the app backgrounds. An emptied queue
    deletes the snapshot, but only after a queue existed this session (a
    restore that whiffed must not destroy what it failed to read). The
    setting **Resume queue on launch** ("Save the play queue and your
    place, and restore them when you reopen the app.") defaults on;
    turning it off blocks restore and deletes the snapshot, and turning
    it back on saves the queue again, playing or not.
40. **Restore** runs after the server list has loaded. Items whose server
    is no longer configured are dropped; every surviving item gets a
    freshly built URL (the saved token and cache-buster are stale); the
    index is clamped; a position within a second of the track's end
    restarts it. The queue opens **paused at the spot — never auto-plays**.
    A restore whose load failed parks the intended spot so a later save
    cannot overwrite it with track 1 / 0:00. A snapshot from another
    schema version is ignored, not migrated. With Auto DJ armed and the
    queue played straight through (no shuffle, repeat not All), only the
    last 100 of the DJ's rows before the spot come back; the rows the user
    queued always do, and the paths of the ones let go (the newest 500)
    still count as queued to the DJ, so it does not pick them again.

### The bundled server *(addition — no record)*

The Windows and macOS installers ship this player beside the server (PLAN
Phase 8; mStream PR #911). A player launched from that install must not be
able to delete the server it was installed with.

50. **The mode is a launch property.** The installer's launcher — which
    already owns the command line (the Ghostty config's `command =`, the
    Windows shortcut) — starts the player with the packaged server named:
    `mstream-player gui --bundled-server <url>`. Nothing is persisted: the
    same binary launched without the flag behaves as before, and a
    config the mode touched is an ordinary config.
51. **Seeding.** On boot, an entry matching the flag's URL (as a normalized
    origin) is the bundled entry; when none exists one is created without
    credentials and made the default. A default the user chose later
    stands on later boots. Sign-in works as for any server: a public server
    needs nothing; one that asks opens the sign-in form.
52. **It cannot be removed.** Its Manage row has no Remove verb; the tips
    line drops the key; the row wears a mark ("Came with the installer")
    and Info says "This server was installed with the player, so it can't
    be removed from here. Other servers can be added and removed as
    usual." Nothing else about it is special: switch, edit credentials and
    the certificate switch, make default, pair a phone all work.
53. **Its URL is read-only** in the edit form (the launcher owns the
    address, the way the record's Quick Connect URL is read-only). If the
    launcher ever names a different URL, the old entry becomes an ordinary
    one — removable — and the new one is seeded.
54. **Its peers are ordinary peers**: hide, show and Forget apply to them.
55. **Other servers are unaffected**: any number can be added, switched to
    and removed; the bundled server need not stay the default.
56. **Unreachable at boot** is the normal failure path (the note, the
    retry); protection does not depend on reachability.
57. **`--same-machine` rides along.** The launcher passes both: the player
    is on the server's machine, so the admin rooms' OS dialogs apply.
58. **The classic TUI** accepts the flag on `tui` for the same seeding (it
    has no remove verb to guard); the App-level seeding is shared.

## Wording

English reference; the record ships all ten of this repo's locales
(de en es fr it ja pl pt ru zh), so translations carry over. Record keys in
the second column; this surface's existing key in the third where one
already exists (`gui.srv.*`).

| String | record key | here |
|---|---|---|
| Manage Servers | manageServersTitle | gui.srv.manage |
| Server Info | manageServerInfo | — |
| Make Default / Edit / Delete / Info | makeDefault / edit / delete / info | gui.srv.act_default / act_edit / act_remove / — |
| Confirm Remove Server / Go Back / Delete | confirmRemoveServerTitle / goBack / delete | gui.srv.remove_title / remove_keep / remove_yes |
| Add Server / Edit Server | addServerTitle / editServerTitle | gui.srv.form_add / form_edit |
| Server URL / Username / Password | fieldServerUrl / fieldUsername / fieldPassword | gui.srv.form_server / form_username / form_password |
| Public access — Server is publicly accessible — no username or password needed. | fieldPublicAccess / publicAccessSubtitle | gui.srv.public |
| Allow self-signed certificate — Skip TLS validation for this server. Only enable on a network you trust. | selfSignedTitle / selfSignedSubtitle | gui.srv.self_signed |
| Server URL is needed / Cannot parse URL | validatorUrlNeeded / validatorUrlParse | — |
| Test Connection / Testing… / Connecting… | testConnectionButton / testing / connecting | gui.srv.reaching |
| Connection Successful! | connectionSuccessful | — |
| Connected — signed in successfully. | testConnectedSignedIn | — |
| Server reached, but sign-in failed — check your username and password. | testSignInFailed | gui.srv.bad_login |
| Connection timed out. / Could not connect: {error} | testTimedOut / testConnectFailed | — |
| Could not reach server. If it requires login, turn off "Public access" and add credentials. | couldNotReachServer | gui.srv.public_auth (partial) |
| Failed to Login | failedToLogin | gui.srv.bad_login |
| Failed To Connect To Server | mainFailedToConnect | `gui.srv.offline` "{server} is offline — couldn't connect" (drawn behind "! " in the room since 2026-12-08), `gui.srv.offline_hint` "Try again, or pick another server.", `gui.srv.retry` "Try again" (in the room, with the App's own error on the note line) |
| Server URL / Quick Connect (the add tabs) | addServerTabUrl / addServerTabQuickConnect | gui.srv.method_direct / method_qc |
| Show pairing code | irohShowPairingCode | gui.srv.act_qr |
| Direct / Relay | irohPathDirect / irohPathRelay | — |
| Server pairing changed — re-pair to reconnect. / Re-pair | irohBannerRepair / irohRepairAction | gui.srv.no_code, on the note line, which has room for what to do alone: "add it again: Quick Connect" |
| Server v{version} / Server version unknown | serverVersionLabel / serverVersionUnknown | (Manage shows a live version) |
| via {parent} | serverPickerVia | — |
| No longer shared by {parent} | federatedNoLongerListed | gui.srv.no_longer_shared (the peer's row; behind "{peer}: " on the note line, clause 23) |
| Forget / Hide from the picker / Show in the picker | federatedForget / federatedHide / federatedShow | gui.srv.act_forget / act_hide / act_show; the question before Forget: forget_title / forget_yes |
| Show in server picker — Hidden peers keep playing what you queued from them. | federationShowInPicker / federationShowInPickerNote | — |
| Unnamed server | federationUnnamedServer | — |
| Read-only server / Playlists and ratings stay on your own server | browserFederatedReadOnly / browserFederatedReadOnlyNote | gui.srv.read_only "read-only" (the note's first half alone, since 2026-10-27) |
| Tracks on a shared server can't be shared from here — they live in someone else's library. | federatedShareUnavailable | — |
| Network / Federation (home group headers) | browserSectionNetwork / browserFederation | — |
| Welcome To mStream / Click here to add server | browserWelcomeTitle / browserWelcomeSubtitle | (the no-session screen) |
| Queue / {n} tracks / Queue is empty / Clear queue / Remove | tabQueue / mainQueueCount / mainQueueEmpty / mainClearQueue / mainRemove | gui.queue.title / — / gui.queue.empty / — / — |
| Play now / Add next / Add to end of queue / Add All / Shuffle | queuePlayNow / queueAddNext / queueAddToEnd / addAll / shuffle | — |
| {n} songs added to queue | browserSongsAdded | — |
| Resume queue on launch — Save the play queue and your place, and restore them when you reopen the app. | settingsResumeQueue / settingsResumeQueueSubtitle | — |
| Skipping a track that won’t play. | *(no key — an English literal in the record)* | — |
| Connecting to {server}… *(the row parked on a tunnel that is not up yet, clause 37)* | *(no key — the record parks silently and shows the strip)* | conn.parked |
| Renewing access to {peer}… *(a direct peer refused its guest token; the parent re-mints, clause 27)* | *(no key — the record logs it)* | conn.renewing |
| direct · via {parent} *(a peer reached over a tunnel of its own; the mark leads so a clipped row keeps it)* | *(no key — the record's strip follows the tunnel)* | gui.srv.direct |
| Lost the connection — paused. Resumes when you’re back online. | *(no key)* | conn.lost |
| Can't play these tracks — check the files or server. | *(no key)* | — |
| The queue mixes songs from {count} servers ({names}). Sharing only works when every song comes from a single server. | shareMultiServerBody | (kept for a share feature) |
| The server "{name}" is no longer in your server list. Re-add it to share its queue. | shareServerGoneBody | (kept for a share feature) |

New, written here (ten locales at implementation):

| String | key |
|---|---|
| Came with the installer | gui.srv.bundled |
| This server was installed with the player, so it can't be removed from here. Other servers can be added and removed as usual. | gui.srv.bundled_note |
| its sign-in is still saved *(clause 35, 2026-12-22)* | gui.srv.removed_not_signin |
| connected to {server} ({n} library / libraries) *(the ping's status line; the e2e legs gate on its "connected to")* | conn.connected_one / few / many / other |
| connecting to {server}… *(a server found on this network, chosen)* | conn.connecting |
| the pairing code for the last server is gone — paste it again to reconnect | conn.code_gone |
| enter a password, or clear the username for a public server | conn.need_password |
| session expired — sign in again | conn.expired |
| Couldn't renew access to {peer}. *(no new ticket from the parent, or none the peer takes; clause 27, 2026-12-22)* | conn.not_renewed |
| {peer}: {why} — staying on the current path / {peer}: access refused — staying on the current path *(a move that got no answer, or a 401; clause 27, 2026-12-30. Where the old path is gone, {peer}: {why}, or conn.not_renewed)* | conn.move_failed / move_refused |
| back online — resuming | conn.back_online |

## Out of scope here

- **Downloads and the offline queue** — this player has no download
  feature. The record's "Remove synced files from device?" checkbox on the
  remove dialog (which the record never reads — a bug there, not a
  clause), "Download queue", per-server storage modes, and the download
  folder in Server Info do not port. Clause 37's local-copy step is vacuous.
- **Sharing the queue as a link** — no share feature yet. The
  single-server rule and its strings are recorded above so a share feature
  inherits them rather than rediscovering them.
- **Federation administration** — tickets, requests, keys, peers: main's
  admin Federation room (`mstream-player admin federation`). This contract
  is the listener's side only.
- **Chromecast, Android Auto, the car UI, the playback-resumption chip.**
- **iOS transcode overrides** and the record's Play-flavor gating of the
  self-signed switch (this surface always offers it).
- **The record's tap-behaviour setting** (play from here / add and play /
  add to queue) — the App's activation semantics stand; see the
  deviations log.
- **Listening-history purge on removal** — applies once this player keeps
  a history.

## Translation notes (terminal GUI)

Idiom mapping, per the kit's conventions (docs/ui-kit.md):

| Record | Here |
|---|---|
| App-bar picker | The header dropdown — exists; gains grouped peers, "via {parent}", the branch glyph, and the Add server row |
| Manage Servers screen + ⋮ row menu | The Manage Servers room — exists; verbs are keys (Enter switch · e edit · d default · p pair · x remove) and hover verbs; peers add h hide/show and, once missing, x Forget |
| Remove dialog | The kit warning modal — exists ("REMOVE SERVER · Forget %{server}?" with the pairing-code note; "FORGET SERVER" for a peer): gold, no [X], Keep first and lit; `y` removes, Enter or Esc keeps; no checkbox |
| Peer row (`└` branch glyph) | The same glyph — the record's `kPeerBranch` is a box-drawing character; hidden peers dim |
| Read-only note row | The word "read-only" after the Files crumb and on the Artists, Genres and Recent headings (` · read-only`), giving way first where the line is short (discovery-page clause 155) |
| Snackbars / toasts | The note line above the bar |
| Swipe verbs on queue rows | Hover verbs + keys (x remove · i info) |
| Drag-to-reorder grip | Keys (design in the canvas: a modifier + ↑↓) and a drag on the row's grip cell |
| Add next / Play now on browse rows | New hover verbs beside the existing [+] — the tips line has no room, so they ride dwell tooltips like the browse bar's verbs |
| Version chip / Direct–Relay chip | Text in the row's detail column |

Already shared under the GUI (the App the TUI drives): the server list and
its config, `default_server` outranking MRU, Quick Connect pairing and its
repair note, per-entry self-signed trust down to the engine's stream
client, `adopt_server`, the sign-in-needed form, the queue's verbs and its
repeat/shuffle, `play_listing` / `queue_listing`.

Gaps in the shared App that this contract adds (verify at
implementation):

- **Origin on the queue item** (clause 30) — `Track` gains the server's
  identity; `play_index` builds the URL from the item's server, not
  `session.server`; the api and audio workers need a client per referenced
  server (token, self-signed trust, tunnel). **Per-server tunnels** (clause
  38) are new: today one loopback bridge lives with the session.
- **Peers as entries** (clauses 20–28): a peer kind on `ServerEntry`
  (parent, peer id, name, missing, hidden); the reconcile after a server's
  `GET /api/` (the payload's `federationBrowse` key is not yet read into a
  capability field); browse, stream and art through the parent's proxy
  prefix; capabilities pinned off; the direct-access ticket later.
- **A switch stops shedding the queue** (clause 11) once items carry
  origin — `adopt_server`'s "queue cleared" note retires.
- **Removal sweeps the queue** (clause 35) and the removed server's peers.
- **The failure walk** (clause 37) — the engine today counts a run of
  backend stream errors as the device dying; skipping an unplayable track
  with the offline probe is new, and the three toasts get keys.
- **Queue persistence** (clauses 39–40): a `queue.json` beside the config,
  a `[player] resume_queue` pref, the restore after the server list loads.
- **Bundled mode** (clauses 50–58): the flag on `gui` and `tui`, the seed,
  the guard in the servers room, the read-only URL, two strings.

No design canvas planned: the servers room and the queue panel exist; the
peer row, the bundled mark and the two new hover verbs are row-shaped
additions to drawn idioms. Revisit if discussion disagrees.

## Open questions (to settle before implementation)

1. **The flag's shape** (clause 50): `--bundled-server <url>` on the
   command line, an environment variable, or a key the installer writes
   into the player's config. Lean: the flag — the launcher already
   composes the command line, `--same-machine` is the precedent, and a
   launch property cannot outlive the install the way a config key would.
2. **Credentials for the bundled server** (clause 51): seed without any
   and let the server ask, or have the installer provision a token. Lean:
   seed without — the sign-in form already rides the funnel, and a token
   on the command line is a secret in a process list.
3. **Direct access to peers** (clause 27): port the guest-ticket path with
   the proxy path, or proxy-only first. Lean: proxy first; direct when a
   federated peer is available to test against (PLAN B3b notes none is).
4. **Where the origin lives** (clause 30): a server id on `Track`, or a
   separate queue-item type wrapping `Track`. Lean: a queue-item type —
   `Track` is the API's shape and the listing rows should not carry a
   server they already know.
5. **Persistence and the TUI**: the classic TUI restores its session on
   launch; does the saved queue join that restore for both surfaces? Lean:
   yes, shared — one `queue.json`, one rule.

## Deviations log

- **2026-09-17 — Entries are keyed by URL / tunnel identity** (clause 1):
  the record appends on add with no duplicate check (two adds of the same
  address yield two entries; the same pairing code twice yields two
  records with one identity). This surface's config already upserts by
  URL and by tunnel id; re-adding edits.
- **2026-09-17 — The default and most-recently-used** (clause 10): the
  record's default is index 0 and last-used is not remembered; this
  surface keeps `default_server` outranking MRU and falls back to MRU when
  no default is set (a hand-edited config may name none).
- **2026-09-17 — Sign-in prompts** (clause 8): the record never re-logs-in
  on a 401; this surface already opens the sign-in form when a server
  asks, and keeps that.
- **2026-09-17 — A new server becomes the browsed server** (clause 14):
  the record switches only for Quick Connect adds; here every add switches
  — the user just typed its address.
- **2026-09-17 — The remove dialog keeps this surface's body** ("Forget
  %{server}?" plus the pairing-code note): the record's dialog has a title
  and a dead checkbox and no body; the pairing-code consequence is worth a
  sentence.
- **2026-09-17 — Playback-failure toasts are localized here**: the
  record's three are English literals; they get keys and ten locales.
- **2026-09-17 — The tap-behaviour setting is not ported**: the App's
  activation semantics stand (Enter plays, [+] and `a` queue); the
  record's three-way setting is a mobile ergonomics answer.
- **2026-09-17 — The bundled server is an addition** (clauses 50–58): no
  record; wording written fresh in all ten locales; the mechanism is open
  question 1.
- **2026-09-18 — Implemented on the leans** of the open questions: the
  flag is `--bundled-server <url>` on `gui` and `tui` (1); the bundled
  entry is seeded without credentials (2); peers ride the parent's proxies
  only — direct access (the guest ticket) is not ported (3); the origin is
  a queue-row type wrapping the API's track (4); one `queue.json` serves
  both surfaces (5). **(3) closed 2026-09-19**: a parent whose capability
  payload says `federationDirect` is asked for a guest ticket for every
  referenced peer (`GET /api/v1/federation/peers/:id/access`, on the
  parent's plain client); the ticket dials the peer's own tunnel through
  the shared crate (ALPN `mstream/federation/1`, the JWT on the first
  bi-stream), and from then on the peer's rows play plain `/media` from its
  loopback with the guest token, its cover comes from `/album-art` there,
  and a browsed peer's session moves onto the tunnel — and back onto the
  proxies when it goes — without re-opening the browser (`Retarget`, a
  transport swap that is not a connect). The ticket is asked for again at
  three quarters of its life (read off the JWT's own `iat`/`exp`), swapped
  in place; a refusal at the handshake or a 401 on the direct path re-mints
  at once (`?refresh=1`) with the proxy serving meanwhile — a 401 on a
  playing row holds the row ("Renewing access to {peer}…") and plays it
  again with the new token, or through the proxy when the parent declines;
  `direct: false` holds for the session. A Quick Connect parent's tunnel is
  kept while the peer is not direct and whenever the ticket is due, and let
  go once the peer is *(since 2026-12-22 not while that is browsed, nor
  while Keep a copy is offered on its songs)*. Not ported: the record's
  `federationMissing` gate on wanting direct (a missing peer's access call
  fails at the parent and waits for the gap, which comes to the same), and
  the endpoint-id dedupe of one peer under two parents (the id is kept on
  the ticket for it).
- **2026-09-18 — Tunnels do not yet follow the queue** (clause 38): the
  api worker holds one Quick Connect bridge, so a queued row on another
  tunnel is skipped with a word until that server is dialled again. A
  standard server's rows and a peer's rows through its parent play from
  any session. Per-server bridges are the next piece of the queue work.
  **Closed 2026-09-19**: the worker keeps a registry of tunnels by identity
  on the shared `mstream-iroh-tunnel` crate (the mobile app's client);
  every queued row's tunnel server and the session's transport are its
  targets, a tunnel nothing references is released 10 s after its last row
  leaves, a dial that did not answer is retried on the record's ladder
  (5, 10, 20, 40, 60 s; five minutes past the tenth failure) and a refused
  code never on its own, and a row whose tunnel is not up yet is **held**
  with "Connecting to {server}…" until it is (clause 37's tunnel step) —
  skipped only when the server refused the code or no code is saved. Two
  readings of the record are settled here: the session's own tunnel, once
  it fails to come up, is re-dialled on the ladder but the browser is not
  reconnected on its own (the user sees the error and chooses); and a
  row's cover and shape are fetched from the row's own server, which
  clause 30 asked for and the first implementation did not do.
- **2026-09-20 — Queue rows three cells tall, an experiment** (clause 34):
  the GUI's panel now gives each row three lines — the cover on the left
  (6×3 cells, the now-playing card's own size; pixels where the terminal
  draws them, the ▀-mosaic elsewhere; the empty slot frame until it
  arrives), the title over the artist over the album (a missing one lets
  the other rise), the length on the last line where the hover [x] lands
  (clause 32's rule kept: the [x] takes the length's place, so no word
  moves under the pointer), and the kit's live scrollbar down the screen's
  last column once the rows overflow. The playing row is "marked" by
  colour and weight rather than a glyph: the ▸ cost two of the column's
  thirty cells, and the title runs twenty-three cells where it ran
  twenty-two. Covers are claimed through the App's own fetch — once, and
  from the row's own server (clause 30), a row on a tunnel that is not up
  waiting unclaimed rather than asking the wrong server — and stand down
  to the mosaic under the dropdown or a modal, because a picture's cells
  are skipped by the terminal writer. A third as many rows fit (five on a
  30-line window; the bar and the wheel carry the rest). Began the same
  day at two lines and a 4×2 cover; grown for a bigger picture. If the
  experiment stays, clause 34's "marked" reads as colour.
- **2026-09-20 — A switch to a server that will not answer** (clause 13,
  reported live: picking a stopped localhost server hid the header's
  picker and dead-ended the shell): the selection stands and the header
  keeps the label and the picker whenever the session names a server,
  answering or not; every room says "{server} is offline — couldn't
  connect" with "Try again" where it said "No server" before; the
  switch's "reaching…" note clears on the failure so the App's own error
  takes the line; and the transport stays live — the App routes actions
  into its connect screen only for the shell that draws one (the TUI),
  so the GUI's queue rows keep playing from their own servers (clause 11)
  while the session is down. "No server" and the way in remain for a
  player with no server at all.
- **2026-09-20 — Verified on the rig, with two corrections**: two scratch
  servers paired over federation, the player connected to one and reached
  the other through the parent's proxy, then over the peer's own tunnel
  with a guest ticket, played from it, paired the parent a second time over
  Quick Connect, mixed a queue from both, switched across all three
  entries with the tunnel server's row still playing, and saw each tunnel
  released ten seconds after its last row left. Fixed on the way: the
  App's book of servers now follows every config save (a reconciled peer
  had no name in the header), and a peer's row asks for no waveform over
  either transport (the allowlist refuses it on the direct path too —
  clause 26's list of what a peer lacks includes the shape).
- **2026-09-18 — The skip toast names the track and keeps the reason**
  ("Skipping a track that won’t play — {track}: {reason}"): the record's
  literal, with the two facts a terminal user can act on.
- **2026-09-18 — Reorder is keys only** (`<` and `>` on the queue column,
  clause 32): the GUI's queue panel has no drag grip yet; its rows answer a
  click and a hover [x].
- **2026-09-18 — A restored spot shows on the GUI's bar** (clause 40): the
  card names the row and its position, paused, and the first play starts
  there. The TUI shows the row's marker and starts there on Space; its
  transport reads the engine, which is idle until then.
- **2026-09-18 — No Info verb in the servers room** (clause 25): a peer's
  parent is on its row ("via {parent}"), which is what Info would have
  said. The remove confirmation reads "Forget {name}?" for a missing peer.
- **2026-09-26 — The review's fixes** (the security lane). A Connected for
  an identity the session was not seated on — a pasted code's dial
  answering while another server is up — is a fresh session: the old
  server's token, name and place never carry over (the token rode every
  request to the new server before), the GUI observer acts only on its
  own dial's identity (a launch dial finishing meanwhile took the code
  and overwrote the other server's pairing code), and the dialled tunnel
  is held up while its sign-in is typed (clause 38's grace released it
  under the form). A direct peer's 401 opens no sign-in aimed at the
  peer's bridge (clause 27 renews the ticket). An unreadable credentials
  file is left alone rather than written over with defaults. A peer entry
  as the launch server resolves through its parent (clause 27) instead of
  being dialled as a URL. `--same-machine` is accepted as clause 57 says.
  Remembering a session does not put back a removed tunnel identity. Left
  for a later slice: editing a parent's URL does not yet rewrite its
  peers' `parent` or its queued rows' origins (clauses 1 and 28 as
  written promise it); a re-login on a proxied peer reconnects to the
  parent's library rather than the peer's; the Manage-servers list does
  not scroll past the rows that fit.
- **2026-09-26 — The follow-ups.** Editing a server's URL carries its
  peers (their parent link and the identity minted from it), the queued
  rows' origins, the plays owed under them, the session's identity and
  the DJ's server along (clauses 1 and 28 as written). A re-login on a
  proxied peer signs in at the parent — the peer has no accounts — and
  the session that follows goes on browsing the peer through the parent's
  proxies (clause 26); the account and the token are filed under the
  parent *(only since 2026-12-22: that day's entry)*. The Manage-servers
  list and the header dropdown scroll: a window of rows follows the cursor
  under the keys and the wheel otherwise.
- **2026-09-28 — The queue file's cost** (performance audit #106, clauses
  39 and 40). The ten-second checkpoint rewrote every row, flushed to the
  drive, to move one number: it now writes `queue-place.json` (the row and
  the second, without the flush) beside a `queue.json` it leaves alone,
  and a restore takes that place only when it names the write of the rows
  beside it; rows that are gone from the drive or replaced there (the
  setting turned off and on, another copy of the player) are written whole
  instead, as the old checkpoint always did. And the record's DJ appends
  every pick forever, which a resumed queue brought back launch after
  launch; here a restore with the DJ armed keeps its last 100 played rows
  and remembers the rest by path, so the no-repeat rule holds without the
  rows.
- **2026-10-27 — "read-only" alone** (clause 26; the user's rule that
  every word on screen names a choice, a place, a state or an action
  needed right there): the terminal's note was "read-only — playlists and
  ratings stay on your own server" after the Files crumb and on three
  headings, the explanation pushing the folder's name and the count off
  the line; it is the word alone in every locale (the header label "{peer}
  via {parent}" and the missing Playlists room already say whose server
  this is), and it gives way first (docs/ux-contracts/discovery-page.md,
  clause 155). On a connected server the same lines now carry Keep a
  copy's ways in (discovery-page clauses 150–172): the copies land on the
  parent — your own server — never on the peer.
- **2026-11-28 — The header's label and picker drawn by egui in the window
  (clauses 12, 13).** The GUI's chrome came to egui with the "Top Bar and
  Transport in egui" canvas. Deliberate, each the board plan's decision as
  built:
  - **The kit's list that hangs** (D8): 28-point rows with the kit's
    pointer mark, star and raised row, and the kit's thumb past its room,
    where the cells' dropdown shows no scroll mark at all — the wheel
    still the only way to the rows past it.
  - **Bare words for the label** (D7), the kit's chevron for the cells'
    `▾`, measured in points in the face in use.
  - **Presses on the press, once** (D23), a tap's included; the keys and
    the wheel the cells' unchanged.

  Left for the owner, drawn as the code behaves (the plan's rulings):
  "via {parent}" stands after the peer's name on its row, not beneath it
  as clause 12 says (R8); the picker has no keys of its own (R5); the
  label has no sign of a server that does not answer (R6); the open
  dropdown's edge stands a cell in from the window's while [+] ends two
  cells in (R11); "{peer} via {parent}" and "quick connect · {id}" are
  English in every locale (R7); the picker floats over an egui page,
  which stays drawn beneath it, where the cells' dropdown stands an egui
  page down while it is up (R10, built as the plan's D25 recommends,
  pending the ruling); and whether the chrome goes wholly inert under
  every modal and the open menu (R4): the label lights, shows the hand
  and takes its press only where the cells' registry leaves row 0 to the
  strip, and under the open menu a press on it is the catcher's
  (mp3-player-screen.md's deviation of 2026-11-28 has the strip's whole
  answer). *(2026-12-09: answered for the GUI's modals that dim the
  window: in the window the strip lies under their scrim, the label with
  it, and in either face it lights nothing there, library-shell.md
  clauses 18–19. The open menu's half stands.)*
- **2026-12-03 — The panel drawn by egui in the window (clause 34).** The
  rows of the 2026-09-20 entry are items of 48 points, as many as the
  cells show, and their covers egui's textures. The count gives way to
  `clear`, where the cells write it over `clear` in a long language. The
  looks are library-shell.md's (clause 9), under the owner's rulings 5
  and 7 of 2026-12-01.

  Left for the owner, drawn as the code behaves (the Library plan's R4):
  the empty queue reads "(nothing queued yet)", where clause 34 and the
  wording table say "Queue is empty"; and the translation notes still
  give the queue's keys as "x remove · i info" and "a modifier + ↑↓",
  where they are `d` to remove, `<` and `>` to move, and `i` to go to the
  playing row (track-actions.md clause 19).
- **2026-12-08 — The offline words lead with "! ", and Files draws them
  in egui** (clause 13; library-shell.md clause 16). The owner's answer to
  Q-S2-8, (c): the gold line a room shows for a server that does not
  answer leads with "! ", as every gold line does under his ruling 6 of
  2026-12-01, in the one view both faces draw from
  (`servers::disconnected_view`). So the cells say it now in every room
  that says the words: Files, Albums, the library rooms, Search, Discover,
  Peer recs, Playlists and Sonic path. In the window Files on the
  session's own server draws the same words in egui, a row higher than
  the cells set them, each line cut with an ellipsis 8 points in from the
  room's right; Try again, and Add a server where none is saved, are the
  kit's tall primary.
- **2026-12-09 — The head's count gives way to `clear`** (clause 34;
  track-actions.md clause 20). The count and its total length end where
  the rows' lengths do, a cell at least from `clear`, measured in cells:
  where they would come nearer, the length goes, and where the count
  alone still would, it is left out whole. In English `12 tracks · 47:13`
  stands a cell from `clear`, and a dozen tracks past a hundred minutes
  read `12 tracks`; German's long title leaves eight cells, room for
  `12 Titel` and none for a hundred tracks. Before, the count stood at
  the panel's edge alone, counted in letters: it ran into `clear`
  (`clear12 tracks · 138:49`), was written over it in German, Polish and
  Russian, and ended a cell long with a wide letter in it. One cell,
  where the title keeps two from `clear`: two would take the length off
  an album's head in English, Spanish and Portuguese. The order is the
  one the egui face's head gives way in (the Library port's D9, PR #100).
- **2026-12-10 — The connection notes are in the locale** (Wording;
  clauses 27 and 37). The ping's "connected to {server} ({n} libraries)"
  read in English in every language, beside the locale's own words, in
  both faces: the App built it with `format!` and made the English plural
  by hand. It, the notes the connect flow says, and a held row's
  Connecting, Renewing, Lost and back online are keys now, `conn.*`, with
  the count a plural family read by the locale's rule (Polish and Russian
  part 2, 5, 12, 21 and 22). The notes the servers room says in the same
  words read its `gui.srv` keys. English is unchanged to the byte, so the
  e2e legs' "connected to" still gates. Left in English: the reason a
  row's server can't be reached (its tunnel still dialling, its tunnel
  closed, no longer a saved server), said inside the skip line's `why`.
- **2026-12-15 — The list rooms say the offline words in egui** (clause
  13; library-shell.md clause 34). Artists, Genres, Recent, Rated, Last
  played and Most played say in the window what Files does there while no
  session is up, from the one view (`servers::disconnected_view`), under
  the room's name, which the cells do not draw then. Whatever list or
  drill was left, an artist's wall among them, the room says this and
  nothing else.
- **2026-12-15 — So does the Albums room** (clause 13; library-shell.md
  clause 42), whether its wall or an album was left there, under "Albums"
  alone.
- **2026-12-17 — And Search** (clause 13; search-room.md clauses 12 and
  36), under its name alone, with no box and no chips, whatever search was
  left. In both faces a switch now takes the whole of the last server's
  search (clause 11): its count had stayed on the new server's page, and a
  box left open took the keys of whatever came up. A session that comes up
  with Search on screen and nothing searched opens the box.
- **2026-12-22 — A peer's session holds** (clauses 7, 8, 11, 13 and 27), in
  the App both shells share. Most of it shows in the GUI alone: the terminal
  player has no switch and no edit form. In the desktop window a peer's
  Files is egui's since that day (library-shell.md), its offline words too.
  These faults, all of them older and most of them a peer's session's, are
  mended:
  - **Going back to a peer whose tunnel was up said it was offline**, and
    Try again said so again: the switch asked the ping, which mStream
    refuses a guest. A move onto the tunnel had always asked `GET /api/`,
    and a switch does now. Once the tunnel had gone Try again asked at its
    dead address; it goes by the parent then.
  - **A sign-in form opened at the peer's tunnel**, another operator's
    server, where the peer refused the ticket at a switch. Any ticket in
    hand was tried, one refused before or run out too, so a switch away
    and back was enough.
  - **A ticket that ran out lost what was being waited for.** A folder, a
    list, an album or a search that met the 401 showed nothing, or said
    that it could not finish, and nothing asked again.
  - **A 401 did not say whose it was.** A late one refused the ticket that
    was good, or signed the user out of the parent the session had moved
    to; the parent's own was taken for the peer's; and one from another
    server, asked for Auto DJ's genres, signed the user out of the one
    browsed.
  - **A server left before it answered** opened its sign-in form, or was
    seated, while the next was on its way.
  - **A peer's session stayed on the longer way, or lost both.** The peer's
    tunnel came up, or the ticket for it, before the session was open
    through the parent, and nothing moved it until the next ticket, most of
    a day on. A Quick Connect parent's tunnel was let go ten seconds after
    the peer's came up, the session on it or not: there, and where the move
    had failed or a sign-in was being typed at the parent, every press
    failed until the peer was left and picked again. With the session on
    the peer's tunnel, Keep a copy, Stats and Admin had nobody to ask. And a
    peer the player opened on never left the longer way at all: its parent,
    not browsed first, was not known to hand out direct access. The session
    moves once it is open, the parent's tunnel is kept for as long as the
    peer is browsed, and for a queued song that Keep a copy is offered on
    (clause 27), and the ping the parent is sent for Keep a copy says what
    it hands out.
  - **What stood behind a server left went on to the next** (clause 11).
    With a folder open, the next server stood at its top with the way back
    lit, and Back put the last one's folders under its name. A folder being
    opened as the server was left put its path back where the next one
    failed, and Try again opened the next one there. A server opened by a
    pasted code was asked for the folder the last one was in, which it does
    not have. In the GUI it opens where it was left, and the folder of the
    server it takes the place of is kept, as a switch keeps it; the terminal
    player opens it at its top. The one the session is on, its code pasted
    anew, stays where it is in either. How far down Files was scrolled, the
    page of the Albums wall and a filter being typed went on to the next
    server as well. In the terminal player the last one's sign-in did too: a
    server opened there by a pasted code was sent its token, and saved with
    its account. So was one opened, in either, after the last one's pairing
    code was found gone.
  - **Back from the folder a server is opened in** has no column to show.
    Pressed while that folder was being opened it was undone as that
    answered. Pressed later, its rows were kept under the name of the folder
    above: until that came, with Play taking them unseen, and for good where
    it did not. They are let go of as Back goes now, and where the one above
    does not come Back is undone, as any folder that will not open is. The
    next press asks for that one again, for the line may have failed and not
    the folder; where it has not come twice, for it can be gone for good, the
    press after goes on past it. After two presses at once it is the second
    one's folder that is asked for again. Where the folder left had never
    come either there is nothing to go back to: Back stands, and the next
    press goes on from there. At the top it asks for the top again.
  - **The list of the libraries stood under the name of one.** A server with
    one library has no way back to that list: it opened there at a saved
    `/`, and Back out of the library, on its way still or listed, put the
    list under the library's name. So did Back, from any folder, where the
    account that signed in next saw one library alone. The list has no name
    but its own. And where a sign-in sees other libraries than the last one
    did, none of the folders walked through before is kept as the way back:
    each is asked for anew.
  - **A folder that came late was thrown away.** An error did not say what
    had failed (it does since later this day: library-shell.md clause 44).
    Any other request's put the way into a folder back, and that folder's
    rows, there a moment after, were let go by: they are shown now, a Back's
    too, unless a key or a row was pressed since. And a row of the folder one
    was in, opened just after a new sign-in there, was left again as that
    folder's own rows came anew.
  - **A pairing code was lost** (clause 2), the one way to its server and an
    admin's to hand out. A Quick Connect server that opened by its answer
    alone (left for another before it had answered, or its code taken back)
    was saved with the code of the one before it, or with none. The next
    launch then said that its code was gone, or opened the other server
    under its name, which was sent its sign-in. A code is saved for the
    server that it names, none is taken away but by Remove, and one already
    filed under another's name is not used: the server says that its code is
    gone. And a parent's code, pasted with its peer as the session, was not
    saved where the parent asked for a sign-in. Nor was any, in the GUI,
    where the first password typed for it was wrong, or another request
    failed while the form was up: with the right password the server opened
    for that run, or, its tunnel let go as well, not at all. The code is the
    form's now until that is closed, by Back too.
  - **The sign-in form** did not open in the GUI for the server that it
    starts on (clause 51), nor after the failure of some other server's
    tunnel: the server was called offline, and Try again opened it. On the
    way to a peer it had neither the account nor the trust its parent is
    saved with. For a pasted code's server it turned off the trust of the
    one browsed. And any server's answer closed it, as it did Add a server,
    with all that had been typed. The other way about it took the place of
    Add a server, half filled in, and it opened over the question before a
    server is removed, which went on taking the keys: a "y" in the name was
    its Yes. It waits for both now (clause 8), and does not open for a server
    just removed or a peer of its, or once it was put away: more than one
    ask can be out then, and each is refused. Such a refusal also came in
    the place of the form whose password was on its way, and nothing was
    said of that. Nor was a password refused after another request had
    failed: the status line went on saying "this server needs a sign-in",
    as it did over all that came next once the form was put away. Nor was an
    attempt without an account, refused after such a failure. And the
    form's address, drawn as fixed, took what was typed; it takes nothing.
  - **An Add or an Edit that was called off went on** (clause 7). Its answer
    was the next form's: the error stood there, and where it went well what
    had been typed was gone, and the server was added and opened. It is let
    go by now, with a form up or none.
  - **A new code was not tried** where the server's tunnel was still there,
    refused with the old one: the form failed after ten seconds at every
    press, until the server and its peers had been left for ten seconds. In
    the GUI a tunnel that was refused is dialled anew with the code pasted;
    the terminal player goes on with it as it is.
  - **A tunnel dialled for a server left** came up all the same, and the
    server picked since was connected through it, its own token handed to
    the one left; a dial that failed ended the wait for the server picked,
    in words about the last. The session waits for neither now. And the
    local port that a tunnel lets go may be the next one's: a peer's access
    ticket, still on its way there, went on to another server. It is not
    passed on now.
  - **A sign-in made for a peer was the session's alone.** The 2026-09-26
    entry says it is filed under the parent, and nothing saved it: what
    else was asked of the parent went on with the dead token, and the next
    launch asked for a password again. It is saved now, and puts the parent
    first in the list, as any sign-in does its server.
  - **A renewal the parent refuses says so in the locale.** It said what the
    command line says of a 401, in English. The line "Renewing access to
    {peer}…" stood on once the renewal was over, whether it had come or
    not.
  - **An address edited while its switch was out** left the session under
    the old address, which no server in the list had any longer. The switch
    is made again, at the new one. So is the session of a peer browsed over
    its own tunnel as its parent's address is edited: that tunnel goes by
    the old one, and was let go under it. And the queue's rows of a server
    whose address or password was edited were asked for without its token,
    or with the old one, and skipped, until a server was next connected.
  - **An edit made because the server would not open was not used** (clause
    7). With the server offline, its address put right was saved, and Try
    again asked at the old one. A password typed for one that had signed the
    user out was asked for again by Try again; and a certificate trusted
    there was not used by it either. It is asked again as the edit is saved.
  - **A server removed while it was browsed came back** into the list, first
    and with no sign-in, as another was picked or the player closed (clause
    35). One removed before it had answered, or signed in to once more after,
    came back with its sign-in, its pairing code and its peers. And the
    question before a server is removed kept the number of a row, which a
    switch that landed meanwhile gave to another: Yes removed that one, its
    token and its pairing code with it.

  **Left as they are.** One leaves a peer's session where no press helps,
  until it is left and picked again (a second, a move that failed and was
  not made again, is mended by this day's entry on a peer's session):
  - a parent that no longer takes its sign-in renews no ticket, and while
    its peer is browsed over the tunnel nobody is offered the parent's
    sign-in. Leaving the peer and picking it again offers it.

  And this, of a peer's session:
  - a peer that refuses every ticket has its parent asked for another each
    time its tunnel is dialled, and else once a minute, for as long as it is
    browsed or queued; and a parent whose clock runs behind may be asked
    again as soon as it has answered.

  And of any switch:
  - a code pasted while its server's tunnel runs is not tried, and is saved
    all the same: an old one is what the next launch dials;
  - a code pasted for a server of the list asks for its password again;
  - in the GUI a server whose code is taken back while it is being
    connected opens for that run, and is not listed (mended by this day's
    entry on a code that is called off);
  - the peers of a server opened with `--server`, one without accounts that
    is on no list, are listed before it is: picked, they say that the server
    they are reached through is gone, until another one is picked or the
    player is closed;
  - a server that opens at its top (left there, or one of several libraries
    never opened before) shows an empty Files with no Back where that first
    listing fails, until it is left and picked again; so does Show in folder
    for a song at the top of one with a single library;
  - a folder on its way as its server asks for a new sign-in, and put back
    by another request's error after that, takes the place of the rows put
    back though they were used (since this day's change to what a failure
    ends, library-shell.md clause 44, only where the folder's own first ask
    is what failed);
  - where a new sign-in sees one library alone and Files is at the top of
    it, the `..` row does nothing until that library has been listed again;
  - a read of the last server that fails while the switch is out ends the
    wait for it: the room says that the server picked is offline until it
    answers, and a server left may open meanwhile (mended by this day's
    entry on what answers whom);
  - a server picked, left for another and picked again before it has
    answered opens twice, with the other in between (it opens twice still,
    and the other no longer, by this day's entry on the rooms that read the
    server taken);
  - a listing asked of the last server can land in the next one's room
    (mended the same day: library-shell.md, States & flows, "Another
    server");
  - a Quick Connect server picked again just as its tunnel is let go is
    called offline, and Try again opens it;
  - an edit of a server whose session is up is saved and not used until it
    is next connected, its new address among it, and as it is left the
    account's name goes back to the one the session had (mended by this
    day's entry on an edit of the server one is on, but for the address);
    and a song held for a server that is away (clause 37) does not go on by
    itself once that server's address has been put right.
- **2026-12-22 — Passwords and codes stay where they belong** (clauses 5
  and 8). A sign-in sent its password over plain http past the local network
  without a word, where an Add asked first. That warning ran off the form's
  edge before it said how to go on; what stands in a form's way is led by
  "! " now and has three rows, and of a long address its start is said. The
  warning's yes was the key that raised it, so that one held a moment too
  long sent the password with the words unread, as a double click did; and
  it came at home as well, for a `.lan` name or a tailnet's address, which
  are asked over plain http now where they are typed without a scheme, as a
  `.local` name is. In the window a held Enter is one press now, wherever it
  is pressed: the clock alone lets a repeat through where the system waits long
  before it. A password typed for one address stood in the field under
  the next. A server tried as a public one that was not took the name typed
  for it out of the form, and the trust in its certificate. And what an input
  method composed was printed as it was typed, a password's letters among it;
  it is printed by its length, and a command to the worker by `***` where it
  carries a password or a code. Letters still being composed for a password
  stood in clear in the field pressed next, the name's, and were typed into
  it: a press ends a composition. A line of the credentials file that cannot be
  read was printed whole, a token or a pairing code in it: it is told by its
  number. And the copy that file is written through could be read, on a Mac or
  Linux, by every user the folder lets in until it was whole, and stayed so
  where the writing failed: it is its owner's alone from the start, and goes
  where that fails.
  **Left as it is:** `mstream-player login` says that the password goes over
  plain http, and sends it all the same. Admin's own commands still print
  theirs, where a test of them fails. And the page where Admin and Stats ask
  for a sign-in, Admin's Users and Torrents rooms, and the
  setup wizard, send a password over plain http without a word.
- **2026-12-22 — A peer's session gets away, and is handed back** (clauses
  22–24, 27 and 38). What the first entry of this day left of a peer's
  session, and what clause 23 said and nothing did:
  - **A move that failed was not made again**, and one with nowhere to go
    was never sent: with a Quick Connect parent whose tunnel was down as its
    peer's went, the session stood at a closed port, every press an error,
    until the peer was left and picked again. The move is asked of where the
    session stands now, at every tick, and spaced as a tunnel's dials are.
    A port may have been handed to another tunnel by then, the parent's
    among them: the session leaves that too.
  - **A peer its parent stopped sharing kept the session**, whose own
    Connect had often failed before the list came. It is handed to the
    parent once the user's hands are free, or goes on with the peer where
    that came back under another id. The record moves at once; here what
    comes by itself waits.
  - **A peer that came back under another id lost what was kept of it.** A
    song queued from it was skipped, Auto DJ stopped and forgot its seed
    songs, the parent let go of the plays not reported yet, and the player
    opened on another server than the default. It all goes by the new id as
    the list comes (clause 22).
  - **The player opened on a peer that may not be picked**, hidden or no
    longer shared, where that was the default or the last one browsed: it
    opens as clause 10 says now. The default is kept, for when it may be
    picked again. And a command without `--server` took a peer browsed last
    for an address, and failed on it: it says what to do instead.
  - **A second ticket refused at once passed for a good one.** The tunnel's
    state is looked at every two seconds, and refused before and refused
    after looked the same: the session stood on a tunnel that dialled no
    more, and nobody asked for the next ticket.
  - **Forget left the session on the peer forgotten**, and Hide on one that
    was down. Both go to the parent first; what they say was gone as the
    parent answered, and stands now.
  - **An album's credit met by a 401 was not known for that visit**
    (discovery-page.md clause 156). It is asked again once access is
    renewed.
  - **An album opened again while its credit was asked went on loading.**
    The answer was put on the page that waited for its tracks, and those
    were let go by as another page's.

  **Left as they are:**
  - the parent's list is asked only as a session starts there (clause 23);
  - a queue row held for a peer's access while its parent's address is
    edited waits for the old one, and is not played by itself;
  - the facts in an open Keep a copy window that met a 401 stay unknown
    until the window is opened again.
- **2026-12-22 — The server chosen again is tried again** (clause 13;
  search-room.md clause 12). With its session down, or never up, the server
  one was on was switched to like any other where it was chosen in the
  picker or in Manage servers: the folder one was in went, and what had been
  searched, though Try again beside it keeps both. Chosen twice before it had
  answered, it was asked twice. And one whose edit signs in as somebody else
  kept both, which were the last account's: that is a switch now. The folder
  that was saved of it, and those of the servers connected to it, are not
  opened in either: they go as it is saved with another name, by an edit or
  added again. With its address edited alone it opens in the folder it was
  in. Left as it is: a sign-in as somebody else in the session's own form
  keeps what was open, but for the lists of artists and genres and what was
  chosen for a sonic path.
- **2026-12-22 — The trust in a certificate and the account's name go with
  the server** (clause 8). A server that came up in the place of another (a
  pasted code's, or one left before it had answered) was given a session of
  its own but for these. It went on with the last one's trust: a certificate
  nobody vouches for was taken from it unasked, or its own, which the user
  had said yes to, was refused. And it had nobody's name, so what was played
  there was reported under none.
- **2026-12-22 — What is pressed is its own server's** (clause 4). The
  verbs of Manage servers, the rows of the picker and Discover's "Open on"
  carried the number of a row in the list. A session that was saved between
  the draw and the press puts its server first, and the numbers were other
  servers' then: "edit" opened another's form, "remove" asked about another,
  and a row of the picker opened another. Make default starred the right one
  and switched to another, where the list had been written by a second
  player since. They carry the server itself now, as the question before a
  removal did already. The light in Manage servers had the number of its row
  as well, and the keys went by that: after Enter on a server the light was on
  another as soon as that one had opened, and "d" made the other the default
  and switched to it. It goes with its server now.
- **2026-12-22 — One of the servers' dialogs at a time, and one way out**
  (clause 5). The form, the question before a removal and a pairing code's
  window stood over one another, and the one that had the keys was not
  always the one that was drawn: a "y" typed in a form could be the Yes to
  a question under it. A form that waited for its answer took presses still:
  its boxes and fields changed what it said it had sent, and Back let go of
  a dial in passing. They lit under the pointer, too, and the field with the
  cursor stayed held, an input method with it. And at a sign-in whose server
  did not answer Esc did nothing, though the close mark put the form away. In
  the Auto DJ room the
  arrows and Enter worked the room under a form, so that Enter could start
  the DJ or stop it: they are the form's there as everywhere else. And the
  server menu stood on there under those keys: each closes it first now, and
  Esc does no more (clause 12).
- **2026-12-22 — What answers whom** (clauses 5, 8 and 13). An error did not
  say what had failed, and an answer was not always asked whose it was. With
  one server down and another picked, the first one's failure came in first:
  the room called the second offline while it was on its way, and where that
  asked for a sign-in next no form opened. A cover that would not load did
  the same, and set free a form that was waiting, with its own words under
  the password as if they were what became of it. While a sign-in was on its
  way nothing was waited for at all, and a server left earlier could open in
  its place. A server that does not answer is named now, and each wait (the
  switch, the pasted code, the sign-in) ends by what its own server says.
  After the failure of a server left the one picked is still the session, and
  offline if it fails too: it was the one left that opened then. What a
  pasted code's server says goes to its form alone; the browsed one's line
  said it as well.
- **2026-12-22 — A sign-in goes where its server stands** (clause 8). The
  form kept the address that had asked, and for a Quick Connect server that
  is a port on this computer. A tunnel that dropped and came back while the
  password was typed had another by then, and the first could be another
  server's tunnel: that server was sent the password. With the tunnel still
  down it went to a port that anything may have taken. The form holds the
  server now, and its address is looked up as it is sent. It also showed
  that port as the server's name.
- **2026-12-22 — A code that is called off opens nothing** (clauses 5 and
  13). With Cancel pressed once the tunnel was up, or with a password on its
  way, the server opened all the same, over the one that was browsed: its
  folder and its search went, and what was opened was not in the list at the
  next launch, or was there without its code. And until it had answered, all
  that the rooms asked waited for it and was then asked of it. What a pasted
  code asks goes out beside the session now, with the code's own number on
  it. The rooms go on with the server that is browsed until the code's has
  answered and is opened, and what is said to a number that nobody waits for
  is let go by. A password that is on its way cannot be called back: it went
  to the server it was typed for, and what it brought is not kept. And a code
  pasted while a connected server is browsed is saved under the server it
  leads to also where that asks for no account. **Left as it is:** at a server
  that was picked, Cancel puts the form of its sign-in away and no more. A
  password already on its way is judged there all the same, and where it was
  right the server opens: it is the one that was picked.
- **2026-12-22 — The rooms read the server that was taken** (clause 13). One
  picked, another after it and then the first again, before any of them had
  answered: the first answer opened the first server, while the other two were
  still to come. The second opened over it then, and stayed where the last ask
  failed. Now that an answer opens nothing where another server has been
  picked since (the entry on what answers whom), the first one stays; but the
  second took the connection as it answered, and the rooms would have read its
  library under the first one's name. An answer brings its connection with it,
  and that is read from as the answer is taken, and not before.
- **2026-12-22 — A sign-in that waits is said, and opens by itself** (clauses
  8 and 51). A server that asked for one while a form, a question or a
  pairing code's window was up was called offline, and nothing said why; its
  form opened by Try again alone. Over the list of the servers, a dialog of
  the Admin room's or a word that was being typed it opened at once, and
  took the next letters into the account's name; and during a write on the
  MP3 Player tab, or in the mini player, it opened where no key worked it or
  nobody saw it. It waits for all of these, one at a time, and then for a
  second without a press, for the next letters can be on their way as a field
  goes. The line at the bottom says that it waits, and on the Stats page and
  the MP3 Player tab the line of the keys does. **Left as it is:** the room
  itself says "is offline" of such a server still, with Try again, which
  brings the form up (clause 13). The filter of a room and Search's box go
  with the session itself, so what is being typed there holds the form back
  for that second only. The Stats page with
  its key hints off has no line at all, nor has the mini player: nothing is
  said there of a sign-in that waits. Nor is it on the MP3 Player tab during a
  write, whose line warns of that.
- **2026-12-22 — The picked server's songs play once its tunnel is up**
  (clauses 37 and 38). A server behind a pairing code was picked, the first
  dial of its tunnel was not answered, and a later one was. The session had
  no address until the user tried again: the song that waited for the tunnel
  was skipped as that came up, and so was every other of the server's behind
  it. A rating, a playlist add, a cover and a turn that Auto DJ owed were
  refused as if the server were offline. The session has its tunnel's
  address now as soon as that is up. Its rooms are as they were: they say
  that the server is offline until the user tries again (the entry of
  2026-09-19).
- **2026-12-22 — A rating goes to its song's own server** (clauses 30 and
  31). With another server picked that was offline, asked for a sign-in or
  had no tunnel up yet, a song of its rated in the queue was rated at the
  server left, whatever that had under the same path; a playlist add, the
  songs' covers and what the track sheet asks went there too, and to a pasted
  code's server that came up while the session was elsewhere. And what was
  asked for a song of a saved server whose address is no address went to the
  browsed one. So did what Auto DJ asks: armed on a server the session was on
  its way to, it queued songs of the one left as that one's. And its list of
  genres was the session's while its own server's tunnel was down, and that
  of the one left while Auto DJ had no server yet and the one picked was not
  connected; the list says now that it cannot be loaded, and why.
- **2026-12-22 — An edit of the server one is on is used at once** (clauses 7
  and 8). A password typed for it in Manage servers was tried and saved, and
  the session went on with the old token until it was next connected; where
  that was refused, the password just typed was asked for again. The session
  takes up the new one now, and the trust in the certificate, once the
  server has answered to them: nothing on the screen moves. So does a peer's
  that is read through that server; one read over its own tunnel has its
  guest's ticket. Signed in as somebody else it is connected anew, in the
  folder it is in, and the name typed is no longer written over as the server
  is left. The server one is on, added again with a new password or as
  somebody else, was saved as well and gone on with as before, without a word:
  that is as good as the edit now. **Left as it is:** with its address edited
  too, or alone, the
  session stays at the old one until it is next connected, and neither the
  new token nor the trust goes there. And the Stats page and an Admin room
  that are open go on with the old token until they are opened again.
- **2026-12-22 — A sign-in that a removal leaves behind is said** (clause
  35). A server removed while the file with the sign-ins could not be read
  left its token and its pairing code there, and the line said only that the
  settings were not saved. Its songs stayed in the queue then, and its peers
  in the list, and it was the default still. It goes with all of that now;
  what stays in the file is said, and the file is never written over. **Left
  as it is:** the file is not cleaned later on, once it can be read, and a
  server's address edited meanwhile leaves its token under the old one.
- **2026-12-22 — The servers' windows, their keys and their words** (clauses
  5, 7, 25, 35). In the desktop window a paste with the cursor on a server
  that was found went nowhere, for no field had said that it had the keys,
  and Ctrl+V typed a "v" there instead. So did Ctrl with any letter, at the
  end of a password unseen. A code pasted there goes to the code's field
  now, and Ctrl with a letter types nothing.
  The question before a server goes (clauses 25, 35) lit Remove and put it
  first, in a red frame with a cross, and Enter did nothing there. It is a
  gate like the others now, with Keep first and lit. Of a peer it asks "Forget",
  the word that its row has. In a window of some 120 columns, with some ten
  servers in the list, the other answer came up where the row's `remove` was,
  and a double click there asked and removed in one go. With Keep first it
  comes up there at the size the window opens in. It takes no press for the
  half second after the question was asked for, and `y` answers at once.
  Of the servers found on the network a fifth was never drawn, though the
  cursor went to it and Enter took it. The list follows the cursor and the
  wheel.
  An edit (clause 7) opened out of public mode at a server without an
  account, and saved nothing without one. And where the player could not
  read its config as it started, which it then does not write over, an Add,
  an Edit, Make default, Hide, Remove and the Settings switches did nothing
  or forgot it, without a word. Each says now that it could not be saved,
  and why. A sign-in that could not be kept as its server was added or
  edited was said and written over in the same moment, by "saved" or
  "reaching". It is said after that, and in words of its own: those it had
  were cut off, in nine of the ten languages, before what was not saved. And
  a server just added was gone to without it, and asked for the password
  again before anybody had said why: it is signed in to with the one just
  typed.
  The footer named the form's keys under every one of these windows; the
  chooser, the Quick Connect page, the question and the pairing code's window
  have their own, and a form on its way names Esc alone. A server whose
  pairing code is gone was said to be mended
  in the classic player, and cut off before that: the line says to add it
  again by Quick Connect. The code's window no longer says to copy the code
  below, where a small window has cut it. And a sign-in that was refused is
  told in the reader's language.
- **2026-12-22 — A page stays in sight under the servers' dialogs** (entry
  point 3, clause 12). The add form blanked an egui page while it was up:
  `[+]` pressed on Stats, on the MP3 Player or on Admin left a bare ground
  round it. (A server's QR code and the questions of Manage servers stand
  over the Library alone.) The page is drawn round the form now, under the
  one scrim, and hears none of the pointer. A field open on it rests while
  the form is up, so one caret shows, where the letters go; under the
  picker, which egui draws over the page, it stays as it is. Whether
  egui's picker may float over a page is still the owner's to say.
- **2026-12-30 — What went wrong is said in the bar, in the reader's
  language** (clause 27). A peer's session whose move to a better way there
  failed said so in English in every language, and of a ticket that was
  refused it gave the command line's advice, `mstream-player login`. Both
  have words of their own now, and neither speaks of staying on a path that
  is gone.
  And a sign-in, a parent's list of peers or a server's Auto DJ choices that
  could not be saved were printed where the player's picture stood, or beside
  the window into a console that is mostly not there. So was the place in a
  server that is left. The bar says it, of a server that is left once the
  next one has answered, and of a hide or a removal, which can send the
  session to the parent, once more then, unless a choice about the servers
  has been saved since. A server with an account or a pairing code has its
  session saved in that moment: where that fails as well, the bar says so of
  the session instead. A room that goes with the last session takes none of
  it along. The shorter words for the sign-in to a server just added stay
  where they stand.
