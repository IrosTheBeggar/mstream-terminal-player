# UX contracts

A UX contract is the portable spec for one feature, extracted from the
surface that got it right — the **design of record** — so another surface
can implement the same feature without copying its layout. The contract
carries what the feature *promises*: entry points, states, verbs, wording,
edge cases, and the invisible polish (guards, orderings, failure
taxonomies). It deliberately does not carry layout, widget choices, or
styling — each surface renders the contract in its own idiom (this repo's
is `src/kit/` + docs/ui-kit.md).

The product family builds this way already: the mobile app's screens are
"webapp parity" ports, and this player's TUI tabs are "the webapp's panel,
port for port" with named deviations. A contract is that practice written
down first, so the translation decisions are deliberate and reviewable
instead of rediscovered mid-implementation.

## Format

One file per feature, `<feature>.md`. Sections, in order:

1. **Header** — design of record (repo, files, commit), server API
   endpoints, status of this surface's implementation.
2. **Intent** — one paragraph: the promise to the user.
3. **Entry points** — every way in, including capability gating.
4. **States & flows** — the stages, what persists across them, what
   invalidates what.
5. **Behavior contract** — the numbered rules, grouped by stage. These are
   the testable clauses; an implementation disagreeing with one is a bug
   or a logged deviation.
6. **Wording** — the reference strings (English) with their locale keys.
   All surfaces in the family ship the same ten locales, so translations
   can be carried over, not re-made.
7. **Out of scope here** — parts of the record deliberately not ported to
   this surface, with the consequences named.
8. **Translation notes** — this surface only: idiom mapping, what already
   exists in shared code, open questions to settle during implementation.
9. **Deviations log** — dated, deliberate differences from the record,
   with reasons. Starts at extraction, grows during implementation and
   review.

Rules of the road:

- **One design of record per feature.** When surfaces disagree, the named
  record wins; a better idea from elsewhere goes through the deviations
  log, not silent blending.
- **Pin the record's commit.** The record keeps moving; the contract says
  what was ported. Re-extraction is a new commit touching the header.
- **Contract before code.** The extraction is the review artifact; the
  implementation cites its clauses.

## The contracts

| Contract | Feature |
|---|---|
| [add-from-youtube.md](add-from-youtube.md) | Add from YouTube |
| [add-torrent.md](add-torrent.md) | Add torrent |
| [admin-screen.md](admin-screen.md) | The Admin screen |
| [auto-dj.md](auto-dj.md) | Auto DJ |
| [browser-top-bar.md](browser-top-bar.md) | The browser's top bar |
| [discovery-page.md](discovery-page.md) | Discover, the history-seeded page |
| [library-rooms.md](library-rooms.md) | The library rooms: Artists, Genres, Recent, Rated, Last played, Most played |
| [library-shell.md](library-shell.md) | The Library's frame: the nav column, an armed pick's banner and the queue panel, and the rooms egui draws inside it: Files, the six list rooms, and the walls of covers with the album's page |
| [mini-player.md](mini-player.md) | The mini player |
| [mp3-player-screen.md](mp3-player-screen.md) | The MP3 Player screen |
| [multi-server.md](multi-server.md) | Multi-server sessions and the queue |
| [now-playing.md](now-playing.md) | Now Playing |
| [peer-recommendations.md](peer-recommendations.md) | Peer Recommendations, the p2p network's leads (the Peer recs room) |
| [play-reporting.md](play-reporting.md) | Play reporting |
| [playlists.md](playlists.md) | Playlists |
| [search-room.md](search-room.md) | The Search room: the box, the class chips, the place line and the hits, its egui face with it |
| [sonic-path.md](sonic-path.md) | The sonic path |
| [stats-screen.md](stats-screen.md) | The Stats screen |
| [track-actions.md](track-actions.md) | Track actions and the queue |
| [transport-bar.md](transport-bar.md) | The transport bar: the seek line, the transport, the volume, the note and the card |
| [visualizer-window.md](visualizer-window.md) | The visualizer window |

Most contracts number their clauses straight through (discovery-page
clause 47). peer-recommendations.md numbers its sections after its
design spec's (§0.6, §0.7, §1.1–§1.14) and its clauses within them
(§1.5.3), so code cites it as "peer-recs contract §1.5".
