//! Background threads, so neither the network nor the audio device can stall
//! the render loop.
//!
//! Two workers:
//!   * **audio** — owns the engine (created on its own thread, since audio
//!     handles are not portable across threads), ticks it, and reports status.
//!   * **api** — owns the mStream client; every request that could block on
//!     the network happens here.
//!
//! The UI thread owns only state and rendering, and communicates by message.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
#[cfg(not(target_arch = "wasm32"))]
use std::thread;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use crate::api::types::{
    Album, AlbumCredit, ArtistAlbumRow, CancelAnswer, CollectionDestination, CollectionDestinationView, DirListing,
    DiscoveryPluginsResponse, Genre, GenreList, GenreSource, JobLanding, JobLookup, JobScope, JobStartAnswer, JobStarted,
    JourneyStop, MoodFilter, MoodSong, Ping, PluginJobList, PluginLink, PlaylistSummary, SearchResults,
    TasteRequest, TasteResponse, Track, various_artists,
};
use crate::api::{ApiError, Client, PluginFailure};
use crate::discovery::DiscoveredServer;
use crate::dj;
#[cfg(not(target_arch = "wasm32"))]
use crate::engine::Engine;
#[cfg(not(target_arch = "wasm32"))]
use crate::engine::tap::AudioTap;
#[cfg(not(target_arch = "wasm32"))]
use crate::player::PlayerCtl;
use crate::player::PlayerStatus;
use crate::tui::app::Tab;
use crate::tui::art;

/// How often the audio thread ticks the engine and publishes status while
/// anything is moving: the end of a track, a blend's steps, the position
/// the progress bar follows. A command never waits for it — the channel
/// wakes the thread the moment one arrives.
#[cfg(not(target_arch = "wasm32"))]
const TICK: Duration = Duration::from_millis(120);

/// The wait between ticks while the player is settled — stopped, or a
/// landed pause, with nothing draining or opening. Nothing can change then
/// without a command, and the tick's one standing job, the device watch,
/// only polls once a second anyway. It was 120 ms regardless: ~8 wakeups a
/// second for hours of a paused player, each publishing the same status
/// (performance audit #81). A status still goes out every wake, so the UI
/// keeps a once-a-second heartbeat, and every command batch still gets its
/// own status straight after.
#[cfg(not(target_arch = "wasm32"))]
const SETTLED_TICK: Duration = crate::engine::DEVICE_POLL;

/// The wait between ticks while a preview clip opens: the engine installs
/// an opened clip on its tick, so it sounds within this of being ready
/// rather than up to a whole [`TICK`] later (peer-recs contract §1.8).
#[cfg(not(target_arch = "wasm32"))]
const ASIDE_POLL: Duration = Duration::from_millis(20);

/// The audio thread's wait before its next tick, given whether the player
/// is settled and the clip status it last sent: a settled player's long
/// wait, an opening clip's brisk one, else the ordinary tick. The engine
/// is never settled while a clip opens (`State::at_rest`), so the brisk
/// wait is the one an opening clip gets.
#[cfg(not(target_arch = "wasm32"))]
fn tick_wait(settled: bool, clip: Option<&crate::player::AsideStatus>) -> Duration {
    if settled {
        SETTLED_TICK
    } else if clip.is_some_and(|c| c.phase == crate::player::AsidePhase::Loading) {
        ASIDE_POLL
    } else {
        TICK
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioCmd {
    Play { url: String, duration_hint: Option<f64> },
    Pause,
    Resume,
    Stop,
    Seek(f64),
    SetVolume(f32),
    /// Announce what should play after the current track, so a crossfade
    /// can open it ahead of the fade window. Replaces any earlier
    /// announcement; the engine treats a repeat of the same URL as a no-op,
    /// so re-announcing is always safe.
    PrepareNext { url: String, duration_hint: Option<f64> },
    /// Withdraw the announcement: nothing follows the current track.
    ClearNext,
    /// Seconds of blend between tracks; 0 is off.
    SetCrossfade(f32),
    /// Sample-tight transitions when no blend is configured.
    SetGapless(bool),
    /// Manual skips blend for a second instead of breathing.
    SetBlendSkips(bool),
    /// Pause and resume ride a short ramp instead of landing mid-wave.
    SetPauseFade(bool),
    /// Play a preview clip aside of main, named `ticket` (peer-recs
    /// contract §1.8): main pauses once the clip has opened, and `then`
    /// says whether its run-out hands main back or holds it for the next
    /// clip. Every ticket is answered by exactly one [`Event::AsideEnded`].
    AsidePlay { ticket: u64, url: String, then: crate::player::AsideThen },
    /// Pause the sounding clip named `ticket`; main stays paused.
    AsidePause { ticket: u64 },
    /// Resume the paused clip named `ticket`.
    AsideResume { ticket: u64 },
    /// End the clip session (`None`: whatever runs). Main comes back when
    /// `restore` and the session paused it.
    AsideStop { ticket: Option<u64>, restore: bool },
    /// End the clip in hand and hold main paused for `span`, while the
    /// next clip resolves.
    AsideHold { span: std::time::Duration },
    Shutdown,
}

/// How a batch of plays fared, as the App settles its outbox (play-reporting
/// contract, clause 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportOutcome {
    /// The ids the server named — accepted, duplicate or rejected — leave
    /// the outbox.
    Settled(Vec<String>),
    /// The whole batch leaves: the server called it malformed, has no
    /// route for it, or will never take it from this caller.
    Dropped(String),
    /// The batch stays for the next try: no network, a server error, an
    /// expired token.
    Kept(String),
}

/// A password or a pairing code on its way to the worker. It is printed as
/// `***`: a command is whole in a test that fails, and wherever else one is
/// ever printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

impl From<String> for Secret {
    fn from(said: String) -> Self {
        Secret(said)
    }
}

impl From<&str> for Secret {
    fn from(said: &str) -> Self {
        Secret(said.into())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiCmd {
    /// A batch of finished plays for the server `reach` names — a row's
    /// own, or a peer's parent (play-reporting contract, clause 8).
    ReportPlays { reach: crate::tui::app::Reach, body: serde_json::Value, ids: Vec<String> },
    /// The legacy scrobble, thirty seconds in, for a server without the
    /// Stats API (clause 10).
    Scrobble { reach: crate::tui::app::Reach, filepath: String },
    /// Use an existing token (or none, for public-mode servers).
    /// `self_signed` trusts the server's own TLS certificate — carried per
    /// command because the client is built here, from the one entry that
    /// opted in.
    /// `peer` aims the session at that federated peer of the server: every
    /// read rides the parent's proxies with the parent's token (contract
    /// clause 27).
    /// `identity` is what the session is filed under — the server's URL, or
    /// a tunnel's `mstream+iroh://` id when `server` is that tunnel's
    /// loopback address — and comes back on [`Event::Connected`]: as it is,
    /// or, where it is the parent's and `peer` is set, as that peer's.
    /// `local_token` rides every request to a loopback bridge as `__lt=…`,
    /// the shared tunnel client's gate against other local processes.
    Connect {
        server: String,
        identity: String,
        token: Option<String>,
        self_signed: bool,
        peer: Option<i64>,
        local_token: Option<String>,
    },
    Login {
        server: String,
        identity: String,
        username: String,
        password: Secret,
        self_signed: bool,
        local_token: Option<String>,
        /// A peer's session signing back in: the sign-in itself goes to the
        /// parent (`server` is the parent's), and the session that follows
        /// rides the parent's proxies for this peer, as it did before the
        /// token went stale (multi-server contract, clause 26).
        peer: Option<i64>,
    },
    /// Dial `credential` — a Quick Connect pairing code or a federation
    /// guest ticket — and keep the tunnel under `id` until it is closed,
    /// whichever session is current (contract clause 38). A no-op while
    /// `id` is up or dialling, but where the server refused the code it is up
    /// with: that dials again with this one. Answers [`Event::TunnelUp`] or
    /// [`Event::TunnelFailed`].
    TunnelOpen { id: String, credential: Secret },
    /// Drop the tunnel under `id`; answers [`Event::TunnelClosed`]. Sent by
    /// the queue's release policy (contract clause 38's grace).
    TunnelClose { id: String },
    /// Swap what the tunnel under `id` dials with, in place — same port,
    /// same URLs: a refreshed guest ticket, or a new pairing code for the
    /// same server. Silent when it takes; [`Event::TunnelFailed`] when not.
    /// Sent by the guest-ticket refresh (contract clause 27).
    TunnelCredential { id: String, credential: Secret },
    /// Ask `parent` — reached as `reach` says — for direct access to its
    /// peer `id` (contract clause 27): a guest ticket, or its refusal.
    /// `refresh` asks for a re-mint of a token the peer refused.
    DirectAccess { parent: String, id: i64, reach: crate::tui::app::Reach, refresh: bool },
    /// Swap the session's client for the same identity — a browsed peer
    /// going direct once its own tunnel is up, or back to the parent's
    /// proxy when that tunnel goes — after `server` answers. Nothing about
    /// the session but its transport changes; a connect would re-open the
    /// browser. `session` is the name that session's Connected came under:
    /// with another connected since, the move is refused, or that one's
    /// pages would be read from the server left.
    Retarget {
        identity: String,
        session: String,
        server: String,
        token: Option<String>,
        self_signed: bool,
        peer: Option<i64>,
        local_token: Option<String>,
    },
    /// A pasted code's Connect or sign-in, `ask`: the session is not touched
    /// by it, and waits for nothing of it. The answer comes back under the
    /// dial's number ([`Event::Dialled`]), which tells it from the session's
    /// own at the same server, and from a dial's that was called off.
    Dial { dial: u64, ask: Box<ApiCmd> },
    /// The App has taken the [`Event::Connected`] that said this. What it asks
    /// from here on is asked there, whatever was connected before it was told
    /// or since. This asks no server, and has no answer.
    Seat { server: String, identity: String, token: Option<String> },
    /// The peers a saved server lists for browsing (contract clause 20),
    /// asked once its ping says `federationBrowse`.
    FederationPeers { parent: String },
    /// Is `server` — reached at `base` — answering at all? The failure
    /// walk's question (contract clause 37): a track that would not open
    /// is skipped when its server answers and held when it does not.
    /// Its own one-shot client: the row's server may not be the session's.
    Probe { server: String, base: String, self_signed: bool, local_token: Option<String> },
    /// A folder of the session's. `generation` is the session generation the
    /// ask was made under, echoed on its [`Event::Listing`] as a library
    /// view's is: two servers' folders go by the same names.
    Browse { path: String, generation: u64 },
    /// Fetch a library view for `dest` — the Library tab, or the Search tab
    /// drilling into an artist or album it found. The destination travels
    /// with the command and comes back on the event, so a second view of
    /// the same data costs a field, not a duplicated command (audit #64).
    /// `generation` is the session generation the ask was made under (the App's
    /// `session_gen`), echoed on the reply: an answer from the server the
    /// session has since left is dropped on arrival, however slow it was.
    Library { node: LibraryNode, dest: Tab, generation: u64 },
    /// Ask for the next Auto-DJ track, seeded on what's playing now.
    AutoDj(Box<DjRequest>),
    /// Ask for several picks at once without queueing any of them, so the
    /// panel can show what the current settings actually produce.
    AutoDjSample { request: Box<DjRequest>, count: usize },
    /// What the DJ's server offers, asked off-session: its version, its
    /// discovery flags and its libraries (auto-dj contract, clause 19).
    /// `reach` as for [`ApiCmd::AlbumArt`]; `None` asks the session's server.
    DjProbe { identity: String, reach: Option<crate::tui::app::Reach> },
    /// Every genre in the library the DJ's rule is for — the DJ's server
    /// while armed, reached its own way — for the genre picker. `seq` comes
    /// back so the App can tell the list from one asked for since.
    Genres { reach: Option<crate::tui::app::Reach>, seq: u64 },
    /// The same library's genres of one kind (the files' tags, the model's,
    /// or both), with how many of each it has — the Genres sheet's list.
    /// `seq` as for [`ApiCmd::Genres`].
    DjGenres { reach: Option<crate::tui::app::Reach>, source: GenreSource, seq: u64 },
    /// The songs the account last played on a server, newest first — what
    /// the opening question and the empty queue offer under Recently
    /// played. `identity` names the server on the answer.
    DjRecent { identity: String, reach: Option<crate::tui::app::Reach> },
    /// Walk from one track to another through the embedding space.
    Journey { start: String, end: String, length: u32 },
    /// One random library track for a Sonic Path end. The side travels with
    /// the command and comes back on the event, the `Library { dest }`
    /// pattern, and so does the session's `generation`.
    SonicRandom { side: crate::tui::app::SonicSide, generation: u64 },
    /// Re-read the ping after a discovery route answered 403: the flag says
    /// whether the feature is switched off or merely not yet scanned — the
    /// route itself deliberately answers both the same way.
    DiscoveryProbe,
    /// The songs that sound like `seed`, for the Now Playing view's panel.
    /// Stamped like `Library`.
    Discover { seed: Box<Track>, generation: u64 },
    /// Ask the GUI's Discover room for one part of its answer
    /// (discovery-page contract, clause 30) — a destination on the command,
    /// not a second command (the D7 habit). `seq` and `generation` come
    /// back on [`Event::Taste`]: last ask wins, and a reply from a server
    /// the session has left fills nothing (clause 31). The session's own
    /// server always: the room is hidden in a peer session (clause 1).
    Taste { seq: u64, generation: u64, part: TastePart, body: Box<TasteRequest> },
    /// An album row's `[+]` (clause 61): the album's songs by its name — the
    /// Albums room's ask — for the App to append to the queue. A connected
    /// server's album on the strip (the 2026-10-11 strip log) names its
    /// `peer`, its track `artist`, and the `reach` through the parent's
    /// federation proxy; `play` replaces the queue and plays instead of
    /// appending.
    TasteAlbum {
        name: String,
        artist: Option<String>,
        /// A compilation's album artist (the rows' `albumArtist`): its songs
        /// are asked by it rather than by a track artist (the 2026-10-19
        /// log).
        album_artist: Option<String>,
        generation: u64,
        peer: Option<i64>,
        reach: Option<crate::tui::app::Reach>,
        play: bool,
    },
    // The plug-ins — Keep a copy, the Copies modal, Open elsewhere
    // (discovery-page clauses 100–149; keep-a-copy spec §6.1). Every one
    // asks the user's OWN server — a copy lands there, and a connected
    // server's plug-ins are not the user's — through `reach`: `None` rides
    // the session while the session IS that server; its own reach (the
    // parent's, `App::reach`) while one of its connected servers is
    // browsed, so a switch while one is out never misroutes it. Each is
    // stamped with its own server's Keep generation (`KeepState::epoch`):
    // a reply lands in that server's state, whichever is browsed now.
    /// The gate's two reads: the plug-in listing, then — only when the copy
    /// plug-in is listed and jobs are allowed — the collection destination
    /// (clause 101).
    KeepGate { generation: u64, reach: Option<crate::tui::app::Reach> },
    /// The jobs a set of connected-server rows already have, for their
    /// marks: each row's recommendation, unchanged, chunked at 100 by the
    /// client (clause 111). `seq` comes back: the last lookup wins.
    JobsLookup { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach>, recs: Vec<serde_json::Value> },
    /// The caller's jobs — the poll and the Copies modal (clause 112).
    Jobs { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach> },
    /// Start a copy of `rec`, sent unchanged, with `scope` (clause 103),
    /// a folder copy's `landing`, and the place LANDS IN showed (clause
    /// 145: `None` sends none, `Some(None)` null). `ticket` comes back on
    /// the reply, so the Keep modal knows its own.
    JobStart {
        ticket: u64,
        generation: u64,
        reach: Option<crate::tui::app::Reach>,
        plugin: String,
        rec: Box<serde_json::Value>,
        scope: JobScope,
        destination: Option<Option<CollectionDestination>>,
        landing: Option<JobLanding>,
    },
    /// The destination read again — each Keep a copy modal that opens
    /// asks (clause 105); `seq` comes back: the last read wins.
    DestinationRead { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach> },
    /// Save where this account's copies land — the picker's Save (clause
    /// 144): `None` goes back to the library default.
    DestinationSave { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach>, destination: Option<CollectionDestination> },
    /// The folders in `path` (`/{library}/{folder}`), for the picker's
    /// completion (clause 143): the user's own server's listing.
    DestinationFolders { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach>, path: String },
    /// Cancel job `id` (a 409 means it had already finished, clause 133).
    JobCancel { generation: u64, reach: Option<crate::tui::app::Reach>, id: i64 },
    /// Drop the caller's finished jobs — the Copies modal's Clear finished.
    JobsClear { generation: u64, reach: Option<crate::tui::app::Reach> },
    /// Open elsewhere: the `links` plug-in `plugin`'s links for `rec`,
    /// asked only when the list opens (clause 140).
    PluginLinks { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach>, plugin: String, rec: Box<serde_json::Value> },
    /// The Keep modal's sizes (clause 106): the album's songs, the
    /// artist's albums and a folder's files on the connected server —
    /// through `reach`, its peer reach — and the artist's albums in the
    /// user's own library, through `own` (`None`: the session, while it is
    /// that library's server). Every read optional: a missing answer
    /// leaves its size unknown.
    KeepFacts {
        seq: u64,
        generation: u64,
        reach: Option<crate::tui::app::Reach>,
        own: Option<crate::tui::app::Reach>,
        ask: Box<KeepFactsAsk>,
    },
    /// "By your layout"'s tags for a folder's songs — at most 100, read
    /// once (keep-a-copy spec §6.5.3): the connected server's metadata
    /// batch through `reach`, its peer reach.
    KeepFolderTags { seq: u64, generation: u64, reach: Option<crate::tui::app::Reach>, filepaths: Vec<String> },
    /// The album page's credit, step 3 (keep-a-copy spec §4.1.3): the
    /// browsed server's albums by `artist` — the session's own read, so it
    /// rides the session; `generation` the session's.
    AlbumCredit { seq: u64, generation: u64, artist: String },
    /// A user's own server's ping while one of its connected servers is
    /// browsed (keep-a-copy spec §3.2, gap 9): the flags Keep a copy is
    /// gated on there, from the server under `server`, through `reach`.
    OwnPing { server: String, reach: crate::tui::app::Reach },
    /// Write a whole track list to a playlist, creating it or replacing what
    /// was there. Sonic Path's "save as playlist" is the only caller.
    SavePlaylist { name: String, files: Vec<String> },
    /// Create an EMPTY playlist — the Playlists room's New. (The bulk
    /// create-or-overwrite above is a different act with a different name.)
    CreatePlaylist { name: String },
    /// Rename a playlist. The route arrived in mStream 5.16.0; an older
    /// server 404s, and the arm words that as the server's age.
    RenamePlaylist { from: String, to: String },
    DeletePlaylist { name: String },
    /// A search, stamped like `Library`. `seq` numbers the asks: the same
    /// words may be out twice, and a failure is of one of them.
    Search { query: String, seq: u64, generation: u64 },
    /// Fetch and decode one cover, named by the art file a track's metadata
    /// carries. The app caches the answer under that name. `reach` names
    /// the row's own server when it is not the session's (contract clause
    /// 30); `None` asks the session. `small`: a cover for a small surface —
    /// a wall cell, a queue row — rather than the playing track's. Those
    /// come a page at a time, so they wait their turn in their server's
    /// art lane (performance audit #88); the playing cover never does. And
    /// they ask for the server's 256 px copy, where the playing cover's
    /// big box may want the original's pixels (performance audit #92).
    AlbumArt { file: String, reach: Option<crate::tui::app::Reach>, small: bool },
    /// The App let go of its claim on this cover before an answer came: a
    /// lane still holding the ask drops it unasked (performance audit #88).
    /// One already on the wire lands as any late answer does.
    ArtWithdraw { file: String },
    /// Fetch a track's shape for the progress bar. Keyed by filepath rather
    /// than by an art file: a waveform belongs to one recording, not to an
    /// album. `origin` is the server the song is on, for the App to file the
    /// answer by: the same path is another recording on another server.
    /// `reach` as for [`ApiCmd::AlbumArt`].
    Waveform { filepath: String, origin: crate::tui::app::Origin, reach: Option<crate::tui::app::Reach> },
    /// Rate a track on its own server (track-actions contract, clause 11);
    /// `seq` comes back so the App can tell a stale refusal from the latest
    /// write. `reach` as for [`ApiCmd::AlbumArt`].
    RateSong { filepath: String, rating: Option<u32>, seq: u64, reach: Option<crate::tui::app::Reach> },
    /// Add a track to a playlist on its own server (clause 12).
    AddToPlaylist { playlist: String, song: String, reach: Option<crate::tui::app::Reach> },
    /// A track's full block, for the sheet and Song info (clause 8).
    TrackInfo { filepath: String, reach: Option<crate::tui::app::Reach> },
    /// A server's playlist names, for the picker (clause 12). `seq` comes back
    /// so the App can tell them from those of a picker opened since.
    PlaylistNames { reach: Option<crate::tui::app::Reach>, seq: u64 },
    /// The Peer recs room's own asks (peer-recs contract §1.4), all of the
    /// session's own server: the room is hidden in a peer session.
    /// `generation` is the session's, and the answer carries it back on
    /// [`Event::PeerRecs`].
    PeerRecs { generation: u64, cmd: crate::api::peer_recs_door::PeerRecsCmd },
}

impl ApiCmd {
    /// The reach a command carries for a row's own server; `None` rides the
    /// session's client. Exhaustive on purpose: a new command must say
    /// whether it aims away from the session, or it does not compile — the
    /// silent alternative, a peer's read answered by the session, is what
    /// the covers did until the 2026-09-20 rig run caught it.
    pub(crate) fn reach(&self) -> Option<&crate::tui::app::Reach> {
        match self {
            ApiCmd::AlbumArt { reach, .. }
            | ApiCmd::Waveform { reach, .. }
            | ApiCmd::DjProbe { reach, .. }
            | ApiCmd::RateSong { reach, .. }
            | ApiCmd::AddToPlaylist { reach, .. }
            | ApiCmd::TrackInfo { reach, .. }
            | ApiCmd::Genres { reach, .. }
            | ApiCmd::DjGenres { reach, .. }
            | ApiCmd::DjRecent { reach, .. }
            | ApiCmd::PlaylistNames { reach, .. }
            // A connected server's album asks THAT server, through the proxy.
            | ApiCmd::TasteAlbum { reach, .. } => reach.as_ref(),
            // The plug-in routes are the user's own server's (clause 100):
            // its reach while one of its connected servers is browsed.
            ApiCmd::KeepGate { reach, .. }
            | ApiCmd::JobsLookup { reach, .. }
            | ApiCmd::Jobs { reach, .. }
            | ApiCmd::JobStart { reach, .. }
            | ApiCmd::DestinationRead { reach, .. }
            | ApiCmd::DestinationSave { reach, .. }
            | ApiCmd::DestinationFolders { reach, .. }
            | ApiCmd::JobCancel { reach, .. }
            | ApiCmd::JobsClear { reach, .. }
            | ApiCmd::PluginLinks { reach, .. }
            // A folder's tags are the connected server's.
            | ApiCmd::KeepFolderTags { reach, .. } => reach.as_ref(),
            ApiCmd::OwnPing { reach, .. } => Some(reach),
            // The DJ's turns go to ITS server (auto-dj contract, clause 19).
            ApiCmd::AutoDj(request) | ApiCmd::AutoDjSample { request, .. } => request.reach.as_ref(),
            // A play goes to its row's server, a peer's to the parent.
            ApiCmd::ReportPlays { reach, .. } | ApiCmd::Scrobble { reach, .. } => Some(reach),
            // Its reach is the parent's and its arm builds the client itself.
            // The Keep modal's facts read the connected server AND the
            // session: its arm builds the peer's client from its reach.
            ApiCmd::DirectAccess { .. }
            | ApiCmd::KeepFacts { .. }
            | ApiCmd::Connect { .. }
            | ApiCmd::Login { .. }
            | ApiCmd::TunnelOpen { .. }
            | ApiCmd::TunnelClose { .. }
            | ApiCmd::TunnelCredential { .. }
            | ApiCmd::Retarget { .. }
            | ApiCmd::Dial { .. }
            | ApiCmd::Seat { .. }
            | ApiCmd::FederationPeers { .. }
            | ApiCmd::Probe { .. }
            | ApiCmd::Browse { .. }
            | ApiCmd::Library { .. }
            | ApiCmd::Journey { .. }
            | ApiCmd::SonicRandom { .. }
            | ApiCmd::DiscoveryProbe
            | ApiCmd::Discover { .. }
            | ApiCmd::Taste { .. }
            // The album page's credit asks the browsed server: the session.
            | ApiCmd::AlbumCredit { .. }
            | ApiCmd::SavePlaylist { .. }
            | ApiCmd::CreatePlaylist { .. }
            | ApiCmd::RenamePlaylist { .. }
            | ApiCmd::DeletePlaylist { .. }
            | ApiCmd::Search { .. }
            // The Peer recs room asks only the session's own server.
            | ApiCmd::PeerRecs { .. }
            | ApiCmd::ArtWithdraw { .. } => None,
        }
    }
}

/// One Auto DJ turn, as the App composed it (auto-dj contract, clause 19):
/// the DJ's server, how to reach it when it is not the session's, the lane
/// the ask belongs to, and everything the body is built from.
#[derive(Debug, Clone, PartialEq)]
pub struct DjRequest {
    /// The DJ server's identity — the learner's key, and the log's name.
    pub identity: String,
    /// The reach the App resolved for it; `None` rides the session's client.
    pub reach: Option<crate::tui::app::Reach>,
    /// The lane this ask belongs to: a reply under another is dropped
    /// (clause 11), and the pool a lane let go of stays down for it alone.
    pub epoch: u64,
    pub ask: dj::Ask,
}

/// Why a turn came back empty-handed (clauses 30–34) — the App's to say
/// once per lane, and to park the queue on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DjFailure {
    /// A 401, or a 403 that was not a schema rejection.
    Auth,
    /// The server could not be reached; the pick is owed.
    Network(String),
    /// Nothing survived the server's waterfall.
    NoMatch,
    Server(String),
}

/// What a pick or a preview has to say besides its songs — a kind, for the
/// App to put in the user's words (both shells show it; clauses 30, 53).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DjNote {
    /// The pool was let go of this lane: nothing within the range.
    SonicRange,
    /// The pool was let go of this lane: the scan has not reached these tracks.
    SonicUnscanned,
    /// Preview came back empty-handed, and why.
    PreviewFailed(DjFailure),
}

/// What the DJ's server offers, from its `/api/` — or its flat ping, which
/// carries no version and no readiness (clause 19).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DjServerInfo {
    pub version: Option<String>,
    pub discovery: bool,
    /// `None` when the server does not say, which holds nothing back.
    pub discovery_ready: Option<bool>,
    pub libraries: Vec<String>,
    /// The server has mood scores to filter by (`moodFilters`): Smart
    /// filters can be kept to there.
    pub mood_filters: bool,
    /// `features.autoDj` as a probe reported it (1: random-songs takes
    /// `lessLike`, auto-dj clause 23); `None` while no probe has answered —
    /// the session's provisional answer knows nothing of it.
    pub auto_dj: Option<u32>,
}

impl DjServerInfo {
    /// Whether a sonic pool may be asked of this server at all (clauses 23
    /// and 36): discovery on, and the scan not reported unfinished.
    pub fn sonic_usable(&self) -> bool {
        self.discovery && self.discovery_ready != Some(false)
    }
}

/// Which part of the Discover room's answer an ask fills (discovery-page
/// contract, clauses 30 and 65). The App keeps a seq per slot, so a part
/// says which slots its reply may fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TastePart {
    /// Ask A: `library` — the seeds, the header facts and the library's
    /// lists. Never `network`: the play-now room shows only what plays.
    Main,
    /// Ask B: the connected (federated) servers, only while
    /// `federationDiscovery` is advertised.
    Peers,
}

/// Why a taste ask has no answer. A 401 is not here: it is the session's
/// problem and goes out as [`Event::Unauthorized`] like any read's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TasteFailure {
    /// 403: switched off, or the index is not there yet — the route says
    /// both the same way, so the App re-pings before naming one (clause
    /// 82).
    Forbidden,
    /// Transport or server failure, in the server's words (clause 83).
    Failed(String),
}

/// What the Keep modal's sizes are asked about (clause 106): the row's or
/// the tile's album, its track artist, its album artist and its year — the
/// album copy's own selectors, so the count matches what it takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeepFactsAsk {
    pub album: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<i32>,
    /// With no album artist: the album's songs by its name and year alone,
    /// never narrowed by the track artist — a browse song's window finds
    /// its album's credit among them (keep-a-copy spec §4.1.3 step 2).
    pub whole: bool,
    /// The artist's albums on the connected server are already in hand
    /// (an artist's wall's own listing, keep-a-copy spec §6.1): not asked
    /// again.
    pub listed: bool,
    /// A folder on the connected server (its path there, its library
    /// first): its recursive listing, asked once (keep-a-copy spec §6.5.4).
    pub folder: Option<String>,
    /// The user's own server is out of reach: what its library holds stays
    /// unknown, and is not asked of the session, which is another's.
    pub own_away: bool,
}

/// The Keep modal's sizes; `None` where a read was not asked or did not
/// answer (DIM "…" until then; clause 106).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeepFacts {
    /// The album's songs on the connected server — how many, and the tags
    /// each files under (clause 105).
    pub album_songs: Option<Vec<KeepSong>>,
    /// The artist's albums on the connected server.
    pub peer_albums: Option<Vec<ArtistAlbumRow>>,
    /// The artist's albums in the user's own library.
    pub local_albums: Option<Vec<ArtistAlbumRow>>,
    /// A folder's recursive listing on the connected server, as it named
    /// its files.
    pub folder_files: Option<Vec<String>>,
}

impl KeepFacts {
    /// `newer` folded over what is known: each read it answered replaces
    /// its own, one it did not ask (or that failed) keeps what was known —
    /// an artist's wall's listing, handed in at open.
    pub fn merge(&mut self, newer: KeepFacts) {
        if newer.album_songs.is_some() {
            self.album_songs = newer.album_songs;
        }
        if newer.peer_albums.is_some() {
            self.peer_albums = newer.peer_albums;
        }
        if newer.local_albums.is_some() {
            self.local_albums = newer.local_albums;
        }
        if newer.folder_files.is_some() {
            self.folder_files = newer.folder_files;
        }
    }
}

/// One song of the album's listing, with the tags a copy files it under
/// that may differ from song to song (destination.js `tagsForLayout`):
/// its artist, its year and its genre — what LANDS IN needs to know
/// whether an album copy keeps to one folder (clause 105).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeepSong {
    /// Its path on the connected server: the row's own song is found by it.
    pub filepath: String,
    /// The ARTIST tag as written ("A feat. B" — the copy files by it, not
    /// by the primary artist the listing's `artist` names), else that name.
    pub artist: Option<String>,
    pub year: Option<i32>,
    /// Its genre where the listing names exactly one: the library splits a
    /// genre tag on `,` `;` `/` (the peer's scanner), the copy files by the
    /// tag as the file has it — a "Hip-Hop/Rap" lists as two and lands in
    /// "Hip-Hop-Rap" — so a song that lists two or more is unknown (the
    /// webapp's `songGenre`).
    pub genre: Option<String>,
    /// Its album, and the album's own credit (`album-artist`) — what an
    /// album's credit is found from (the album page's step 2) and what a
    /// folder copy by the layout files each song under.
    pub album: Option<String>,
    pub album_artist: Option<String>,
}

impl KeepSong {
    pub fn of(track: &Track) -> KeepSong {
        let named = |v: &Option<String>| v.clone().filter(|s| !s.trim().is_empty());
        let md = &track.metadata;
        let genres: Vec<&String> = md.genres.iter().filter(|g| !g.trim().is_empty()).collect();
        KeepSong {
            filepath: track.filepath.clone(),
            artist: named(&md.artist_display).or_else(|| named(&md.artist)),
            year: md.year.filter(|y| *y > 0),
            genre: match genres[..] {
                [one] => Some(one.clone()),
                _ => None,
            },
            album: named(&md.album),
            album_artist: named(&md.album_artist),
        }
    }
}

/// A position in the tag-based library hierarchy. Doubles as the request (what
/// to fetch) and the identity of a view (what a response belongs to), so a
/// slow reply for a screen the user already left can be discarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryNode {
    /// The mode menu — static, needs no request.
    Root,
    /// Every artist, or those a mood filter keeps (mStream #1092) — the
    /// filter is part of the view's identity, as the genre kind is, so a
    /// list asked for before the filter moved is dropped when it lands.
    /// [`MoodFilter::NONE`] everywhere but the GUI's Filters.
    Artists(MoodFilter),
    Artist(String),
    /// Every album, or those a mood filter keeps — as [`Self::Artists`].
    Albums(MoodFilter),
    /// An album page: its name, the track artist a door asks it by (its
    /// songs' `artist` — none from the walls), and what its opener knew of
    /// it (keep-a-copy spec §4.1.3): its credit — the album page's resolver
    /// stores its answer here, so Back and Keep a copy reuse it — its year
    /// and whether it is a compilation. Its songs are asked by the credit
    /// and the year where known, so two albums of one name never merge.
    Album { name: String, artist: Option<String>, album_artist: AlbumCredit, year: Option<i32>, compilation: bool },
    /// The Genres list of one kind (mStream #716) — part of the view's
    /// identity, so a list asked for before the switch moved is dropped
    /// when it lands.
    Genres(GenreSource),
    /// A genre's songs, asked for with its list's kind
    /// ([`GenreList::songs_source`]).
    Genre(String, GenreSource),
    /// The newest songs, or the newest a mood filter keeps (mStream #1095)
    /// — as [`Self::Artists`], the filter part of the view's identity.
    /// [`MoodFilter::NONE`] everywhere but the GUI's Filters.
    Recent(MoodFilter),
    /// The songs the user rated, highest first, or those a mood filter
    /// keeps — as [`Self::Recent`]. The GUI's room alone: the TUI's menu
    /// has no row for it, and a peer's session no such list.
    Rated(MoodFilter),
    /// The play lists (library-rooms contract, clauses 21–24): the user's
    /// last hundred plays newest first, and the hundred played most.
    RecentlyPlayed,
    MostPlayed,
    /// Your own lists, which are a way of browsing the library like any
    /// other — they were a tab of their own until they turned out to need
    /// every machine the Library tab already had.
    Playlists,
    Playlist(String),
}

impl LibraryNode {
    /// An album page asked by its name (and a track artist) alone — a door
    /// that knows nothing else of it: its credit found on the page.
    pub fn album(name: impl Into<String>, artist: Option<String>) -> LibraryNode {
        LibraryNode::Album { name: name.into(), artist, album_artist: AlbumCredit::Unknown, year: None, compilation: false }
    }

    /// A wall's card's page (`/db/albums`, `/db/artists-albums`): its name
    /// and every fact the listing gave — its credit, null where its rows
    /// disagree, its year, its compilation flag. `None` for the singles
    /// bucket, which has no album page of its own.
    pub fn album_of(card: &Album) -> Option<LibraryNode> {
        let name = card.name.clone().filter(|n| !n.trim().is_empty())?;
        let album_artist = card.credit();
        let compilation = card.compilation || various_artists(album_artist.known());
        Some(LibraryNode::Album { name, artist: card.artist.clone(), album_artist, year: card.year.filter(|y| *y > 0), compilation })
    }
}

#[derive(Debug)]
pub enum LibraryData {
    Artists(Vec<String>),
    Albums(Vec<Album>),
    Genres(GenreList),
    Playlists(Vec<PlaylistSummary>),
    Tracks(Vec<Track>),
    /// A song list asked under a mood filter: each song with its match, in
    /// the list's own order.
    Songs(Vec<MoodSong>),
}

/// How Auto-DJ chooses what comes next.
/// How many tracks "Recently Added" asks for.
const RECENT_LIMIT: u32 = 100;

#[derive(Debug)]
pub enum Event {
    Status(PlayerStatus),
    /// A track finished on its own (not a user stop), named by the source
    /// that ran out. The name is what lets the UI tell this from the end of a
    /// track it has already moved past.
    TrackEnded { source: String },
    /// The engine crossfaded into the announced next track by itself: the
    /// source changed with no Play asked for and nothing ran out. The UI
    /// moves its cursor without starting anything — the audio has already
    /// moved.
    HandedOver { from: String, to: String },
    /// The engine is done with a seek — landed, clamped short of the end,
    /// or refused — named by the target it was asked for; the status after
    /// it says where playback stands. A seek holds this thread for as long
    /// as its bytes take to arrive, seconds on a slow link, and the name is
    /// what lets the UI tell its newest seek from an older one the thread
    /// was still busy with.
    Seeked { target: f64 },
    /// The audio device could not be opened; playback is unavailable.
    AudioFailed(String),
    /// News about the output device itself: playback moved to a new
    /// device on its own, lost the device, or got one back. Its own
    /// event so the app can pick a tone — losing the only device is an
    /// error, a successful move is one line of info. Either way the
    /// engine has already acted; this is narration, not a request.
    AudioDevice(crate::player::DeviceNotice),
    /// How the tunnel under `id` is reaching its server right now — direct,
    /// through a relay, or between connections. Sent on change by the
    /// sampler that watches every open tunnel.
    TunnelPath { id: String, path: crate::quickconnect::TunnelPath },
    /// The tunnel under `id` changed state: its supervisor is re-dialling,
    /// gave up on a refused credential, or is down. Sent on change.
    TunnelStatus { id: String, status: crate::quickconnect::TunnelStatus },
    /// The tunnel under `id` is up: its server answers at `local_url`, and
    /// every request there must carry `local_token` as `__lt=…`.
    TunnelUp { id: String, local_url: String, local_token: String },
    /// The dial for `id` (or a credential swap on it) failed. `rejected`
    /// means the server refused the credential — a rotated pairing code,
    /// an expired guest token — as opposed to not answering at all.
    TunnelFailed { id: String, rejected: bool, why: String },
    /// The tunnel under `id` was closed on request.
    TunnelClosed { id: String },
    /// The parent's answer about direct access to its peer `id`.
    DirectAccess { parent: String, id: i64, answer: crate::api::types::DirectAnswer },
    /// The session's client now speaks to `server` under the same identity.
    Retargeted { identity: String, server: String, token: Option<String> },
    /// `server` did not answer, or answered with a 401 to `refused`, the
    /// token the move carried; the session keeps the transport it had.
    RetargetFailed { identity: String, why: String, refused: Option<String> },
    /// One source would not play — wrong format, gone from the server, or
    /// something this decoder doesn't speak. The rest of the queue is fine.
    /// Named for the same reason [`Event::TrackEnded`] is, and more urgently:
    /// an open can take as long as the network does to give up.
    PlaybackFailed { source: String, error: String },
    Connected {
        /// Where this session's requests go. For a tunnel this is the loopback
        /// bridge, which is exactly why it cannot also be the identity.
        server: String,
        /// What to remember the server as: the same URL for a direct
        /// connection, a `mstream+iroh://` identity for a tunnel.
        id: String,
        username: Option<String>,
        token: Option<String>,
        ping: Box<Ping>,
    },
    /// Servers that answered an mDNS browse.
    ServersDiscovered(Vec<DiscoveredServer>),
    /// We reached this server but it wants credentials: the Connect for `id`,
    /// which carried `token`, is answered so. Distinct from
    /// [`Event::Unauthorized`], which means an established session went bad.
    NeedsLogin { server: String, id: String, token: Option<String> },
    /// The Connect or the sign-in for `id` came to nothing: its server did
    /// not answer, or took no such password. It names the server as its
    /// [`Event::Connected`] would have, and ends the wait for it and all that
    /// was to follow, where an [`Event::Failed`] ends one ask's.
    ConnectFailed { id: String, why: String },
    /// What came of a pasted code's Connect or sign-in, asked under this
    /// number ([`ApiCmd::Dial`]): one of the three above, or a Connected.
    Dialled { dial: u64, answer: Box<Event> },
    /// A folder's rows, for the session of `generation` ([`ApiCmd::Browse`]).
    /// `asked` is the path they were asked for by: the server can have another
    /// for the same folder, and chooses the folder itself for a
    /// [`crate::api::BEST_START`].
    Listing { asked: String, listing: Box<DirListing>, generation: u64 },
    /// Contents of a library view, tagged with the node they belong to and
    /// the tab they were fetched for — the same data serves the Library tab
    /// and a drill out of the search results, and carrying the destination
    /// is what replaced a wholesale second command and event (audit #64).
    Library { node: LibraryNode, dest: Tab, data: LibraryData, generation: u64 },
    /// One Auto DJ turn's answer: the songs that passed, in the server's
    /// order, the cursor to round-trip, whether the pool shaped them, the
    /// degrade to say once per lane, and the failure when there is one.
    AutoDjPick {
        epoch: u64,
        songs: Vec<Track>,
        ignore_list: Vec<u32>,
        sonic: bool,
        note: Option<DjNote>,
        failure: Option<DjFailure>,
    },
    /// What the DJ's server offers; `None` when it could not be asked.
    DjProbed { identity: String, info: Option<DjServerInfo> },
    /// The server's word on a batch of plays (play-reporting contract,
    /// clause 8): which ids it settled, or why the batch is dropped or kept.
    PlaysReported { ids: Vec<String>, outcome: ReportOutcome },
    /// The legacy thirty-second scrobble went out (clause 10); only logged.
    Scrobbled,
    /// What the current Auto-DJ settings produce, for the panel. Carries the
    /// sonic report when there was one — the pool size is the number that
    /// makes the tightness slider tunable.
    AutoDjSample {
        tracks: Vec<Track>,
        pool: Option<crate::api::types::SonicReport>,
        note: Option<DjNote>,
    },
    /// Every genre in the library.
    Genres { seq: u64, genres: Vec<Genre> },
    /// The Genres sheet's list: the genres of the kind asked for, and how
    /// many of each kind the server has (`None` from one that predates the
    /// filter, which answered every genre whatever was asked).
    DjGenres { seq: u64, source: GenreSource, genres: Vec<Genre>, sources: Option<crate::api::types::GenreSources> },
    /// The songs last played on `identity`, newest first, each once.
    DjRecent { identity: String, tracks: Vec<Track> },
    /// The genres could not be fetched — the picker's empty state.
    GenresFailed { seq: u64, why: String },
    /// A journey's stops, in order. `note` explains a short or empty arc —
    /// both are answers the server gives deliberately rather than failures.
    /// `start`, `end` and `length` name the request this answers, since
    /// asking for another path while one is still in flight is a race the UI
    /// can lose.
    Journey { start: String, end: String, length: u32, stops: Vec<JourneyStop>, note: Option<String>, issue: JourneyIssue },
    /// The random pick for one Sonic Path end — `None` when the library
    /// answered empty.
    SonicRandom { side: crate::tui::app::SonicSide, generation: u64, track: Option<Box<Track>> },
    /// The ping's discovery flags, fetched to explain a 403: `available`
    /// is the sonic path's (`discoveryPath`), `taste` the Discover room's
    /// gate (`discovery && discoveryTaste >= 1`, discovery-page clause 82).
    DiscoveryProbe { available: bool, taste: bool },
    /// The Now Playing panel's neighbours, with how close each one is:
    /// these arrive in order, so a position says nothing a rank could not,
    /// where the cosine says how much of a neighbour each one actually is.
    /// `seed` is the filepath they were asked about. The panel follows the
    /// speakers, so the seed is what tells a stale reply — and `generation`,
    /// the ask's own, one of a server since left, which may have a song
    /// under the same path.
    Discover {
        tracks: Vec<crate::api::types::SimilarTrack>,
        note: Option<String>,
        seed: String,
        generation: u64,
    },
    /// The look for `seed`'s neighbours came to nothing, and why: by its own
    /// name, as [`Event::SearchFailed`] is, so another ask's failure does not
    /// end it. A 401 stays [`Event::Unauthorized`].
    DiscoverFailed { seed: String, generation: u64, why: String },
    /// One part of the Discover room's answer, or why there is none —
    /// never an [`Event::Failed`], whose reason goes to the bar: the
    /// failed half says so in its own panes and the other stands (clause
    /// 83).
    Taste { seq: u64, generation: u64, part: TastePart, answer: Result<Box<TasteResponse>, TasteFailure> },
    /// An album row's songs to queue: `None` when the ask failed.
    /// `name`, `artist`, `peer` and `play` as the ask carried them.
    TasteAlbum {
        generation: u64,
        tracks: Option<Vec<Track>>,
        name: String,
        artist: Option<String>,
        album_artist: Option<String>,
        peer: Option<i64>,
        play: bool,
    },
    // The Discover room's plug-ins (clauses 100–149): every reply carries
    // its session generation and, where several may be out, its seq, and
    // never turns into an [`Event::Failed`] — the room says each failure in
    // its own place, with the server's words.
    /// The gate's listing and — asked only behind the copy plug-in —
    /// its destination.
    KeepGate {
        generation: u64,
        plugins: Result<Box<DiscoveryPluginsResponse>, PluginFailure>,
        destination: Option<Result<Box<CollectionDestinationView>, PluginFailure>>,
    },
    /// One lookup per row asked, in the order asked.
    JobsLookup { seq: u64, generation: u64, answer: Result<Vec<JobLookup>, PluginFailure> },
    Jobs { seq: u64, generation: u64, answer: Result<Box<PluginJobList>, PluginFailure> },
    JobStarted { ticket: u64, generation: u64, answer: Result<Box<JobStarted>, PluginFailure> },
    /// The destination as read again, or as a save left it — the view,
    /// or why there is none (a failed read keeps what is drawn).
    DestinationRead { seq: u64, generation: u64, answer: Result<Box<CollectionDestinationView>, PluginFailure> },
    DestinationSaved { seq: u64, generation: u64, answer: Result<Box<CollectionDestinationView>, PluginFailure> },
    /// The folder names in `path`, as asked.
    DestinationFolders { seq: u64, generation: u64, path: String, answer: Result<Vec<String>, PluginFailure> },
    JobCancelled { generation: u64, id: i64, answer: Result<CancelAnswer, PluginFailure> },
    /// How many finished jobs went.
    JobsCleared { generation: u64, answer: Result<u64, PluginFailure> },
    PluginLinks { seq: u64, generation: u64, answer: Result<Vec<PluginLink>, PluginFailure> },
    KeepFacts { seq: u64, generation: u64, facts: Box<KeepFacts> },
    /// A folder's songs' tags for "By your layout" ([`ApiCmd::KeepFolderTags`]):
    /// `None` when the connected server did not answer.
    KeepFolderTags { seq: u64, generation: u64, tracks: Option<Vec<Track>> },
    /// The album page's credit, step 3 ([`ApiCmd::AlbumCredit`]): the
    /// connected server's albums by the first song's artist, `None` when it
    /// did not answer. `generation` is the session's: the page is. `refused`
    /// is the token it was asked with, where the answer was a 401: an
    /// `Unauthorized` would name no ask.
    AlbumCredit { seq: u64, generation: u64, rows: Option<Vec<ArtistAlbumRow>>, refused: Option<String> },
    /// A user's own server's ping, asked while one of its connected servers
    /// is browsed ([`ApiCmd::OwnPing`]): its flags are what Keep a copy is
    /// gated on there. `None` when it did not answer.
    OwnPing { server: String, ping: Option<Box<crate::api::types::Ping>> },
    /// A playlist was written. Carries the name so the confirmation can say
    /// which one, and how many tracks went into it.
    PlaylistSaved { name: String, count: usize },
    /// The management verbs landed. They carry nothing: no message rides
    /// them — the row appearing, renaming or vanishing is the confirmation
    /// — so the one thing to do is re-ask for an open Playlists view.
    PlaylistCreated,
    PlaylistRenamed,
    PlaylistDeleted,
    /// A rating landed — or, with `error`, did not (track-actions contract,
    /// clause 11); `seq` names the write.
    Rated { filepath: String, rating: Option<u32>, seq: u64, error: Option<String> },
    /// A track went into a playlist, or the server's words for why not.
    AddedToPlaylist { playlist: String, error: Option<String> },
    /// A track's full block; `None` when the server would not say.
    TrackInfo { filepath: String, track: Option<Box<Track>> },
    /// A server's playlist names for the picker; `None` when the ask failed.
    PlaylistNames { seq: u64, names: Option<Vec<String>> },
    /// `query` is the search these results answer — replies can pass each
    /// other now, and the box's contents name the one still wanted.
    SearchResults { query: String, results: Box<SearchResults>, generation: u64 },
    /// The search for `query` came to nothing, and why: its own
    /// [`Event::Failed`], for the same words may be out twice, and the App
    /// waits for the newest ask of them alone. `seq` as the ask carried it. A
    /// 401 stays [`Event::Unauthorized`].
    SearchFailed { query: String, seq: u64, generation: u64, why: String },
    /// A cover, decoded and shrunk to terminal scale — or `None` with
    /// `settled` saying which kind of `None` it is: the server's word that
    /// there is no art (remembered), or a failure to ask (forgotten, so
    /// the next track off that album asks again). Art is a nicety: nothing
    /// about it is ever worth a message the user has to read. `small`
    /// echoes the ask's: which copy of the cover this is.
    AlbumArt { file: String, art: Option<art::Art>, settled: bool, small: bool },
    /// A track's shape, or `None` for every flavour of "there isn't one".
    /// Like art, never worth a message: the bar it decorates draws perfectly
    /// well without it.
    /// The shape of a track, or the news that it has none.
    ///
    /// `settled` is the difference between the server answering "no
    /// waveform" — which it will answer the same way forever, so the answer
    /// is worth keeping — and nobody answering at all. Collapsing the two
    /// meant one dropped connection cached a permanent "this track has no
    /// shape", on the endpoint whose whole design assumes the first call is
    /// the slow one. `origin` echoes the ask's: whose song it is.
    Waveform { filepath: String, origin: crate::tui::app::Origin, bars: Option<Vec<u8>>, settled: bool },
    /// Credentials are missing or expired — the UI asks for a sign-in,
    /// where they are the session's own. `token` is the one
    /// that was refused: a read may ride another server's, or one the
    /// session has left since.
    Unauthorized { token: Option<String> },
    /// The peers `parent` lists for browsing, or `None` when the ask
    /// failed — a failed fetch changes nothing (contract clause 20).
    FederationPeers { parent: String, peers: Option<Vec<crate::api::types::PeerListing>> },
    /// The probe's answer: whether `server` answered its public `/api`.
    Reachable { server: String, reachable: bool },
    /// A Peer recs ask's answer, never an [`Event::Error`]: the room words
    /// its own failures (a 401 still goes out as [`Event::Unauthorized`]).
    PeerRecs { generation: u64, event: Box<crate::api::peer_recs_door::PeerRecsEvent> },
    /// The preview clip as the engine stands, every tick while a clip
    /// session lives, and one `None` when it ends (peer-recs contract
    /// §1.8). Never part of [`Event::Status`], which stays main's.
    Aside(Option<crate::player::AsideStatus>),
    /// One clip's end: every ticket sent gets exactly one.
    AsideEnded(crate::player::AsideEnded),
    /// `ask` came to nothing, and why: every read and write whose own answer
    /// cannot say so ([`named`]). The App ends the wait that was for it, and
    /// no other.
    Failed { ask: Box<ApiCmd>, why: String },
    /// Something went wrong that answers no ask, a seek refused: a note, and
    /// the end of no wait.
    Error(String),
}

impl Event {
    /// The answer itself, where it came under a dial's number.
    pub(crate) fn undialled(self) -> Event {
        match self {
            Event::Dialled { answer, .. } => *answer,
            event => event,
        }
    }
}

/// What kept a journey from being an ordinary list of stops. Typed rather
/// than read back out of the note's wording: the UIs branch on it — a
/// retry makes sense for an empty arc but not for a feature that is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JourneyIssue {
    /// Nothing structural — the stops (or their absence) are the answer.
    #[default]
    None,
    /// The route answered 403. Deliberately ambiguous server-side; the
    /// app follows up with [`ApiCmd::DiscoveryProbe`] to name the reason.
    Disabled,
    /// An end has no embedding yet; the note names which. The fix is
    /// editing or waiting for the scan, so no retry is offered.
    NotAnalyzed,
}

// ── Audio thread ────────────────────────────────────────────────────────────

/// The audio thread's name — also how the panic hook recognises it.
pub(crate) const AUDIO_THREAD: &str = "mstream-audio";

/// Whether a panicking thread cleans up after itself. The audio loop runs
/// under an unwind guard and reports its own death as
/// [`Event::AudioFailed`], so the process-wide hook must stand back for it:
/// "recovering" the terminal there would tear the screen down under a UI
/// that is still running (audit #32). The crossfade prepare thread is the
/// same story with a smaller blast radius — its panics are caught at the
/// spawn and read as a failed open, so a malformed file costs a blend, not
/// the terminal.
pub fn panics_are_caught(thread: Option<&str>) -> bool {
    thread == Some(AUDIO_THREAD)
        || thread == Some(crate::engine::PREPARE_THREAD)
        || decode_thread(thread)
        || device_thread(thread)
        || card_thread(thread)
}

/// A track's decode thread: a panic under the decoder is caught there, the
/// track ends, and the next one plays — a malformed file costs a track,
/// not the screen. (In the device callback, where decoding used to
/// happen, it cost the stream's thread, and on macOS the process.)
#[cfg(not(target_arch = "wasm32"))]
fn decode_thread(thread: Option<&str>) -> bool {
    thread == Some(crate::engine::feed::DECODE_THREAD)
}

#[cfg(target_arch = "wasm32")]
fn decode_thread(_thread: Option<&str>) -> bool {
    false
}

/// The engine's device thread: every call it makes into the system's audio
/// service is caught there and read as a failed open — cpal's WASAPI host
/// panics its way out of an endpoint that vanished between two calls — so
/// a device unplugged at the wrong moment costs a retry, not the screen.
#[cfg(not(target_arch = "wasm32"))]
fn device_thread(thread: Option<&str>) -> bool {
    thread == Some(crate::engine::output::DEVICE_THREAD)
}

#[cfg(target_arch = "wasm32")]
fn device_thread(_thread: Option<&str>) -> bool {
    false
}

/// A card transfer's job, fit, eject or sync thread: each catches its own
/// panic, and its card says why the job ended.
#[cfg(not(target_arch = "wasm32"))]
fn card_thread(thread: Option<&str>) -> bool {
    thread.is_some_and(|t| crate::device::worker::CAUGHT_THREADS.contains(&t))
}

#[cfg(target_arch = "wasm32")]
fn card_thread(_thread: Option<&str>) -> bool {
    false
}

/// Returns the tap alongside the command channel: the engine is built on the
/// audio thread, so the UI cannot reach in for it afterwards, but the tap
/// itself is just a buffer and can be made here and handed to both.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_audio(events: Sender<Event>) -> (Sender<AudioCmd>, Arc<AudioTap>) {
    let (tx, rx) = mpsc::channel();
    let tap = AudioTap::new();
    let theirs = tap.clone();
    thread::Builder::new()
        .name(AUDIO_THREAD.into())
        .spawn(move || audio_loop(&rx, &events, theirs))
        .expect("failed to spawn audio thread");
    (tx, tap)
}

/// Keep answering the door so the UI's sends never error; the player stays
/// usable for browsing with no audio at all. A clip asked for is refused on
/// its ticket, so every ticket still gets its one end (`AsideEnd`).
#[cfg(not(target_arch = "wasm32"))]
fn drain_until_shutdown(rx: &Receiver<AudioCmd>, events: &Sender<Event>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            AudioCmd::Shutdown => break,
            AudioCmd::AsidePlay { ticket, .. } => {
                let why = "the audio engine is not running".to_string();
                let end = crate::player::AsideEnd::Refused(why);
                let _ = events.send(Event::AsideEnded(crate::player::AsideEnded { ticket, end }));
            }
            _ => {}
        }
    }
}

/// The words inside a panic payload, if it carried any.
#[cfg(not(target_arch = "wasm32"))]
fn panic_note(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

/// Boil a burst of queued commands down to what it all amounted to.
///
/// A Play holds this thread through a whole open and format probe, so a run
/// of them — someone leaning on `n` through remote tracks — used to be paid
/// for one doomed fetch at a time, with every later command waiting in line
/// behind opens for tracks nobody wanted any more (audit #50). A newer Play
/// or a Stop now also cuts short the open it arrives during (audit #79,
/// see [`listen`]); whatever came with it is boiled down here.
///
/// What survives: the last Play or Stop decides the transport, and anything
/// transport-shaped before it was about a source that is gone by the end of
/// the batch. After the decider, pauses and resumes are kept in order, only
/// the last Seek matters, and only the last announcement (PrepareNext or
/// ClearNext) — an announcement before the decider was about a track the
/// batch has already moved past. Volume and the crossfade length are
/// sticky, so the last of each is kept wherever it was said. A Shutdown
/// makes everything else moot.
///
/// A preview clip's commands are order-sensitive against main's (peer-recs
/// contract §1.8: main always wins), so they have a rule of their own.
/// Before the decider they are dropped, since the decider ends any clip
/// anyway. A tail after the decider that holds one is kept as it came, in
/// order, with no folding; only an `AsidePlay` followed by another with no
/// main command between goes, superseded. Every clip play dropped here is
/// answered on its ticket, in the second list: each ticket sent gets
/// exactly one end.
#[cfg(not(target_arch = "wasm32"))]
fn collapse(batch: Vec<AudioCmd>) -> (Vec<AudioCmd>, Vec<crate::player::AsideEnded>) {
    use crate::player::{AsideEnd, AsideEnded};
    let mut ends = Vec::new();
    let answer = |cmds: &[AudioCmd], end: AsideEnd, ends: &mut Vec<AsideEnded>| {
        for cmd in cmds {
            if let AudioCmd::AsidePlay { ticket, .. } = cmd {
                ends.push(AsideEnded { ticket: *ticket, end: end.clone() });
            }
        }
    };
    if batch.contains(&AudioCmd::Shutdown) {
        // The clip goes with the engine: a play boiled away is stopped.
        answer(&batch, AsideEnd::Stopped, &mut ends);
        return (vec![AudioCmd::Shutdown], ends);
    }
    let decider =
        batch.iter().rposition(|cmd| matches!(cmd, AudioCmd::Play { .. } | AudioCmd::Stop));
    if let Some(at) = decider {
        answer(&batch[..at], AsideEnd::Taken, &mut ends);
    }
    let volume = batch.iter().rev().find(|cmd| matches!(cmd, AudioCmd::SetVolume(_)));
    let crossfade = batch.iter().rev().find(|cmd| matches!(cmd, AudioCmd::SetCrossfade(_)));
    let gapless = batch.iter().rev().find(|cmd| matches!(cmd, AudioCmd::SetGapless(_)));
    let blend_skips = batch.iter().rev().find(|cmd| matches!(cmd, AudioCmd::SetBlendSkips(_)));
    let pause_fade = batch.iter().rev().find(|cmd| matches!(cmd, AudioCmd::SetPauseFade(_)));

    let mut kept: Vec<AudioCmd> = Vec::new();
    kept.extend(volume.cloned());
    kept.extend(crossfade.cloned());
    kept.extend(gapless.cloned());
    kept.extend(blend_skips.cloned());
    kept.extend(pause_fade.cloned());
    if let Some(at) = decider {
        kept.push(batch[at].clone());
    }
    let tail = &batch[decider.map_or(0, |at| at + 1)..];
    if tail.iter().any(is_clip) {
        // As it came, the sticky settings apart (said above). A clip play
        // still waiting for its successor sits at `open`.
        let mut verbatim: Vec<Option<&AudioCmd>> = Vec::new();
        let mut open: Option<usize> = None;
        for cmd in tail {
            match cmd {
                AudioCmd::SetVolume(_)
                | AudioCmd::SetCrossfade(_)
                | AudioCmd::SetGapless(_)
                | AudioCmd::SetBlendSkips(_)
                | AudioCmd::SetPauseFade(_) => continue,
                AudioCmd::AsidePlay { .. } => {
                    if let Some(AudioCmd::AsidePlay { ticket, .. }) = open.and_then(|at| verbatim[at].take()) {
                        ends.push(AsideEnded { ticket: *ticket, end: AsideEnd::Superseded });
                    }
                    open = Some(verbatim.len());
                }
                cmd if is_clip(cmd) => {}
                _ => open = None,
            }
            verbatim.push(Some(cmd));
        }
        kept.extend(verbatim.into_iter().flatten().cloned());
        return (kept, ends);
    }
    let mut seek: Option<&AudioCmd> = None;
    let mut announced: Option<&AudioCmd> = None;
    for cmd in tail {
        match cmd {
            AudioCmd::Pause | AudioCmd::Resume => kept.push(cmd.clone()),
            AudioCmd::Seek(_) => seek = Some(cmd),
            AudioCmd::PrepareNext { .. } | AudioCmd::ClearNext => announced = Some(cmd),
            _ => {}
        }
    }
    kept.extend(seek.cloned());
    kept.extend(announced.cloned());
    (kept, ends)
}

/// Whether a command is about the preview clip rather than main.
#[cfg(not(target_arch = "wasm32"))]
fn is_clip(cmd: &AudioCmd) -> bool {
    matches!(
        cmd,
        AudioCmd::AsidePlay { .. }
            | AudioCmd::AsidePause { .. }
            | AudioCmd::AsideResume { .. }
            | AudioCmd::AsideStop { .. }
            | AudioCmd::AsideHold { .. }
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn audio_loop(rx: &Receiver<AudioCmd>, events: &Sender<Event>, tap: Arc<AudioTap>) {
    let engine = match Engine::new() {
        Ok(e) => e,
        Err(e) => {
            let _ = events.send(Event::AudioFailed(e.to_string()));
            drain_until_shutdown(rx, events);
            return;
        }
    };
    engine.attach_tap(tap);
    listen_guarded(&engine, rx, events);
}

/// Run the command loop under an unwind guard: symphonia has known panics
/// on malformed files, and uncaught, one killed this thread — the global
/// hook then restored the terminal under the still-running UI, and every
/// later command vanished into a dead channel with nothing said (audit
/// #32). Caught, it is just a worse kind of [`Event::AudioFailed`]: the
/// same event, and the same degraded-but-browsable player the no-device
/// path has always produced.
#[cfg(not(target_arch = "wasm32"))]
fn listen_guarded(player: &dyn PlayerCtl, rx: &Receiver<AudioCmd>, events: &Sender<Event>) {
    // The player is never touched again after a caught panic — whatever it
    // was mid-way through stays where it fell — which is what makes the
    // unwind-safety assertion honest.
    let listened =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listen(player, rx, events)));
    if let Err(panic) = listened {
        let _ = events.send(Event::AudioFailed(format!(
            "the audio engine crashed: {}",
            panic_note(panic.as_ref())
        )));
        drain_until_shutdown(rx, events);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn listen(player: &dyn PlayerCtl, rx: &Receiver<AudioCmd>, events: &Sender<Event>) {
    let mut watch = EndWatch::default();
    // What arrived while a Play was opening. It is the next batch, taken
    // without waiting — straight away when it overtook the Play.
    let mut backlog: Vec<AudioCmd> = Vec::new();
    // The last clip status sent, so a session's end goes out once as
    // `Aside(None)`, and an opening clip is ticked briskly.
    let mut clip: Option<crate::player::AsideStatus> = None;

    'listening: loop {
        let (batch, dropped) = if backlog.is_empty() {
            match rx.recv_timeout(tick_wait(player.settled(), clip.as_ref())) {
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => (Vec::new(), Vec::new()),
                Ok(first) => {
                    // Whatever else has queued up is taken now and boiled
                    // down, rather than paid for one blocking open at a time.
                    let mut batch = vec![first];
                    while let Ok(more) = rx.try_recv() {
                        batch.push(more);
                    }
                    collapse(batch)
                }
            }
        } else {
            let mut batch = std::mem::take(&mut backlog);
            while let Ok(more) = rx.try_recv() {
                batch.push(more);
            }
            collapse(batch)
        };
        // The clips the batch boiled away are answered before anything in
        // it runs.
        for ended in dropped {
            let _ = events.send(Event::AsideEnded(ended));
        }
        let mut batch = batch.into_iter();
        while let Some(cmd) = batch.next() {
            if cmd == AudioCmd::Shutdown {
                break 'listening;
            }
            watch.note(&cmd);
            // A source that won't play is a different kind of problem
            // from a command that failed: the queue can carry on past it,
            // and should, so it gets its own event. It goes out under the
            // name of the source that would not play, because a play is
            // the one command that can sit here long enough for the
            // answer to be about a track nobody is waiting for any more.
            let starting = match &cmd {
                AudioCmd::Play { url, .. } => Some(url.clone()),
                _ => None,
            };
            // A clip's refusal is the clip's news, answered on its ticket
            // (peer-recs contract §1.8): never an error or a failed play.
            let clip_ticket = match &cmd {
                AudioCmd::AsidePlay { ticket, .. } => Some(*ticket),
                _ => None,
            };
            let seeking = match &cmd {
                AudioCmd::Seek(target) => Some(*target),
                _ => None,
            };
            // Asked while a Play's open waits: take in whatever has arrived
            // since, and say whether a newer Play or a Stop is among it.
            // One is, and the open is given up — it used to run to its end
            // (seconds over a tunnel, twenty against a stall) and then sound
            // the unwanted track until the next command could land
            // (performance audit #79).
            let mut overtaken = || {
                while let Ok(more) = rx.try_recv() {
                    backlog.push(more);
                }
                backlog.iter().any(decides)
            };
            if let Some(err) = apply_audio_cmd(player, cmd, &mut overtaken) {
                let event = match (starting, clip_ticket) {
                    (Some(source), _) => {
                        watch.play_failed(&source);
                        Event::PlaybackFailed { source, error: err }
                    }
                    (None, Some(ticket)) => {
                        Event::AsideEnded(crate::player::AsideEnded { ticket, end: crate::player::AsideEnd::Refused(err) })
                    }
                    (None, None) => Event::Error(err),
                };
                let _ = events.send(event);
            }
            // Refused or not, the thread is done with the seek, and the
            // status this batch ends on reports where it left playback.
            if let Some(target) = seeking {
                let _ = events.send(Event::Seeked { target });
            }
            // Overtaken: what is left of this batch was aimed at a track
            // the newcomers have already moved past, so it goes in ahead
            // of them and the lot is boiled down again, at once.
            if backlog.iter().any(decides) {
                backlog.splice(0..0, batch);
                continue 'listening;
            }
        }

        player.tick();
        // Device news before the status shaped by it, same ordering rule
        // as the end-of-track events below.
        for notice in player.take_device_notices() {
            let _ = events.send(Event::AudioDevice(notice));
        }
        // The clip's news, before main's status (peer-recs contract
        // §1.8): its ends, then its status while a session lives, and one
        // `None` when the session is over.
        for ended in player.take_aside_ends() {
            let _ = events.send(Event::AsideEnded(ended));
        }
        let now_clip = player.aside_status();
        if now_clip.is_some() || clip.is_some() {
            let _ = events.send(Event::Aside(now_clip.clone()));
        }
        clip = now_clip;
        let status = player.status();
        // Sent before the status that reports the transition, and down the
        // same channel, so the UI always learns which track ended — or which
        // one the engine blended into — before the status says so.
        if let Some(passing) = watch.observe(&status.source) {
            let event = match passing {
                Passing::Ended(source) => Event::TrackEnded { source },
                Passing::HandedOver { from, to } => Event::HandedOver { from, to },
            };
            let _ = events.send(event);
        }

        if events.send(Event::Status(status)).is_err() {
            break; // UI is gone
        }
    }

    player.stop();
}

/// Whether a command settles what the transport does next — and so makes
/// an open still in flight moot.
#[cfg(not(target_arch = "wasm32"))]
fn decides(cmd: &AudioCmd) -> bool {
    matches!(cmd, AudioCmd::Play { .. } | AudioCmd::Stop | AudioCmd::Shutdown)
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_audio_cmd(
    player: &dyn PlayerCtl,
    cmd: AudioCmd,
    superseded: &mut dyn FnMut() -> bool,
) -> Option<String> {
    match cmd {
        AudioCmd::Play { url, duration_hint } => {
            return player.play_unless(&url, duration_hint, superseded).err();
        }
        AudioCmd::Pause => player.pause(),
        AudioCmd::Resume => player.resume(),
        AudioCmd::Stop => player.stop(),
        AudioCmd::Seek(pos) => return player.seek(pos).err(),
        AudioCmd::SetVolume(v) => player.set_volume(v),
        AudioCmd::SetCrossfade(seconds) => player.set_crossfade(seconds),
        AudioCmd::SetGapless(on) => player.set_gapless(on),
        AudioCmd::SetBlendSkips(on) => player.set_blend_skips(on),
        AudioCmd::SetPauseFade(on) => player.set_pause_fade(on),
        AudioCmd::PrepareNext { url, duration_hint } => player.prepare_next(&url, duration_hint),
        AudioCmd::ClearNext => player.clear_next(),
        // The clip's refusal comes back as the error; `listen` answers it
        // on the clip's own event, never as an `Error`.
        AudioCmd::AsidePlay { ticket, url, then } => return player.aside_play(ticket, &url, then).err(),
        AudioCmd::AsidePause { ticket } => player.aside_pause(ticket),
        AudioCmd::AsideResume { ticket } => player.aside_resume(ticket),
        AudioCmd::AsideStop { ticket, restore } => player.aside_stop(ticket, restore),
        AudioCmd::AsideHold { span } => player.aside_hold(span),
        AudioCmd::Shutdown => {}
    }
    None
}

/// What a status transition meant, when it meant something.
#[derive(Debug, PartialEq)]
enum Passing {
    /// A source ran out on its own.
    Ended(String),
    /// The engine crossfaded from one source into another by itself.
    HandedOver { from: String, to: String },
}

/// Which source went away on its own, if one did — and since crossfade,
/// which one the engine moved to on its own.
///
/// Track-end detection lives on this thread rather than in the UI: it sees
/// every status transition, so it can tell "the track finished" from "the
/// user pressed stop" without the UI having to infer it from polling.
///
/// `asked_to_stop` is a standing answer, not a one-shot flag, and that is the
/// whole point. It used to be armed by anything that *might* empty the source
/// and disarmed by the next transition — but a play never empties anything
/// (the engine decodes the new source, then swaps sinks, with a file loaded
/// throughout). So the flag went up at the start of every track and was still
/// up when that track ended, where it ate the one transition it was never
/// meant to cover. Playback stopped after a single song, every time.
///
/// `expecting` is what separates the two ways a source can change under a
/// running player: a Play this thread performed (the UI already moved), and
/// a blend handover the engine performed alone (the UI must be told). It is
/// cleared when the expected source arrives — or when its play fails, so a
/// doomed open cannot masquerade as a later handover's excuse.
#[derive(Default)]
#[cfg(not(target_arch = "wasm32"))]
struct EndWatch {
    /// The source last seen loaded. Kept rather than a bare "there was one"
    /// because it is the only place the name still exists when the end is
    /// noticed: the status that spotted it is the one reporting nothing.
    source: String,
    asked_to_stop: bool,
    /// The source a Play command promised, until it shows up.
    expecting: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl EndWatch {
    /// Note what a command asks of playback. Only a stop can account for a
    /// source disappearing, and only a play for one source becoming another;
    /// everything else acts on the source already loaded.
    fn note(&mut self, cmd: &AudioCmd) {
        match cmd {
            AudioCmd::Stop => {
                self.asked_to_stop = true;
                self.expecting = None;
            }
            AudioCmd::Play { url, .. } => {
                self.asked_to_stop = false;
                self.expecting = Some(url.clone());
            }
            _ => {}
        }
    }

    /// The play that was promised is not coming; stop watching for it.
    fn play_failed(&mut self, source: &str) {
        if self.expecting.as_deref() == Some(source) {
            self.expecting = None;
        }
    }

    /// What this status transition amounted to, if anything.
    fn observe(&mut self, now: &str) -> Option<Passing> {
        let was = std::mem::replace(&mut self.source, now.to_string());
        if now.is_empty() {
            return (!was.is_empty() && !self.asked_to_stop).then(|| Passing::Ended(was));
        }
        if self.expecting.as_deref() == Some(now) {
            // The start we asked for arrived; nothing to report.
            self.expecting = None;
            return None;
        }
        if !was.is_empty() && was != now {
            return Some(Passing::HandedOver { from: was, to: now.to_string() });
        }
        None
    }
}

/// Browse for servers on its own thread — mDNS listens for a fixed window, and
/// that shouldn't hold up a pairing attempt queued behind it.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_discovery(events: Sender<Event>) {
    thread::Builder::new()
        .name("mstream-mdns".into())
        .spawn(move || {
            let found = crate::discovery::browse(DISCOVERY_WINDOW).unwrap_or_default();
            let _ = events.send(Event::ServersDiscovered(found));
        })
        .ok();
}

/// How long to listen for adverts. Long enough for a quiet network to answer,
/// short enough not to feel stuck.
#[cfg(not(target_arch = "wasm32"))]
const DISCOVERY_WINDOW: Duration = Duration::from_secs(3);

// ── API thread ──────────────────────────────────────────────────────────────

#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_api(events: Sender<Event>) -> Sender<ApiCmd> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("mstream-api".into())
        .spawn(move || api_loop(&rx, &events))
        .expect("failed to spawn api thread");
    tx
}

/// Every open tunnel, by identity — the session's own and the ones the queue
/// needs — for as long as the api thread lives. One dial in flight per
/// identity at most; a tunnel stays until it is closed on request, whichever
/// session is current (contract clause 38).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Tunnels {
    slots: std::collections::HashMap<String, TunnelSlot>,
    /// How many dials have gone out, which is how they are told apart.
    dials: u64,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct TunnelSlot {
    tunnel: Option<iroh_tunnel::Tunnel>,
    /// The number of the dial that is out for it.
    dialling: Option<u64>,
    /// The dial its tunnel came of, and how many credentials that was given
    /// since: a status sampled after another of either is news ([`news`]).
    given: (u64, u64),
}

#[cfg(not(target_arch = "wasm32"))]
type TunnelTable = std::sync::Mutex<Tunnels>;

#[cfg(not(target_arch = "wasm32"))]
fn lock(table: &TunnelTable) -> std::sync::MutexGuard<'_, Tunnels> {
    table.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(target_arch = "wasm32"))]
fn api_loop(rx: &Receiver<ApiCmd>, events: &Sender<Event>) {
    let session: Session = Arc::default();
    // The dial threads and the sampler hold the table too; the sampler only
    // weakly, so it ends with this thread.
    let tunnels: Arc<TunnelTable> = Arc::new(std::sync::Mutex::new(Tunnels::default()));
    spawn_tunnel_sampler(Arc::downgrade(&tunnels), events.clone());
    let lanes: Lanes = Arc::default();
    while let Ok(cmd) = rx.recv() {
        // Connection commands change who the session's client *is*, so they
        // stay serialized — reaching a different server mid-dial is a
        // contradiction, not a feature — and a read that rides the session
        // runs on the client the change before it left. But they run on a
        // thread of their own, and only the reads that depend on them wait
        // behind them: a row's cover from another server, a play report
        // or a tunnel dial no longer sits out a ping that hangs for twenty
        // seconds (performance audit #84). Every read answers on its own
        // thread (audit #63) — except the small covers, which a page
        // claims by the hundred and so wait their turn in their server's
        // art lane (performance audit #88). A tunnel dial takes up to a
        // minute cold, so it runs on its own thread as well and reports
        // back through the events.
        let result = match cmd {
            ApiCmd::TunnelOpen { id, credential } => {
                tracing::info!("tunnel {}: dialling", tunnel_log_name(&id));
                open_tunnel(&tunnels, id, credential, events.clone());
                None
            }
            ApiCmd::TunnelClose { id } => {
                tracing::info!("tunnel {}: closing — nothing references it", tunnel_log_name(&id));
                Some(close_tunnel(&tunnels, id))
            }
            ApiCmd::TunnelCredential { id, credential } => swap_credential(&tunnels, id, credential.reveal()),
            ApiCmd::Dial { dial, ask } => {
                spawn_dial(&session, events, dial, *ask);
                None
            }
            ApiCmd::ArtWithdraw { file } => {
                // The session first, then the lanes: the order the change
                // thread holds them in as it hands a held cover on, so the
                // ask is found held or queued, never between the two.
                let mut slot = lock_session(&session);
                slot.held.retain(|cmd| !matches!(cmd, ApiCmd::AlbumArt { file: asked, .. } if *asked == file));
                lock_lanes(&lanes).withdraw(&file);
                None
            }

            cmd => {
                let mut slot = lock_session(&session);
                if rides_session(&cmd) && slot.changing {
                    slot.held.push_back(cmd);
                } else if is_connection_change(&cmd) {
                    slot.changing = true;
                    slot.held.push_back(cmd);
                    drop(slot);
                    spawn_changes(&session, &lanes, events);
                } else {
                    let client = slot.client.clone();
                    drop(slot);
                    dispatch_read(client, &lanes, events, cmd);
                }
                None
            }
        };

        if let Some(event) = result
            && events.send(event).is_err()
        {
            break;
        }
    }

    // Every tunnel goes down gracefully on the way out; a plain drop would
    // slam the connections shut under whatever was still streaming.
    let table = std::mem::take(&mut *lock(&tunnels));
    if let Ok(rt) = crate::runtime::handle() {
        for slot in table.slots.into_values() {
            if let Some(tunnel) = slot.tunnel {
                tunnel.begin_shutdown(rt);
            }
        }
    }
}

// ── Shapers both workers share ───────────────────────────────────────────────
//
// The words a reply becomes live here once: the native worker and the browser
// build's each drive their own client, and an event a feature lands with on
// one build must land on the other with the same words.

/// The track verbs answer with their outcome rather than an error event:
/// the App reverts a rating, words a failed add, or shows a sheet without
/// its block (track-actions contract).
pub(crate) fn rated_event(filepath: String, rating: Option<u32>, seq: u64, result: Result<(), ApiError>) -> Event {
    Event::Rated { filepath, rating, seq, error: result.err().map(|e| e.to_string()) }
}

pub(crate) fn added_to_playlist_event(playlist: String, result: Result<(), ApiError>) -> Event {
    Event::AddedToPlaylist { playlist, error: result.err().map(|e| e.to_string()) }
}

pub(crate) fn track_info_event(filepath: String, result: Result<Track, ApiError>) -> Event {
    Event::TrackInfo { filepath, track: result.ok().map(Box::new) }
}

/// What `ask` came to, as the App hears it: an error says what failed. Put
/// over the whole ask, so no way of failing is missed: a server that refused
/// it or could not be reached, and no session to ask through. A search and
/// the Now Playing panel's look have a failure of their own.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn named(answered: Event, ask: ApiCmd) -> Event {
    let why = match answered {
        Event::Error(why) => why,
        answered => return answered,
    };
    match ask {
        ApiCmd::Search { query, seq, generation } => Event::SearchFailed { query, seq, generation, why },
        ApiCmd::Discover { seed, generation } => Event::DiscoverFailed { seed: seed.filepath, generation, why },
        ask => Event::Failed { ask: Box::new(ask), why },
    }
}

pub(crate) fn playlist_names_event(
    seq: u64,
    result: Result<Vec<crate::api::types::PlaylistSummary>, ApiError>,
) -> Event {
    Event::PlaylistNames { seq, names: result.ok().map(|list| list.into_iter().map(|p| p.name).collect()) }
}

/// A dead session is the session's business; anything else is the
/// picker's to say (auto-dj contract, clause 48).
pub(crate) fn genres_event(
    seq: u64,
    result: Result<Vec<crate::api::types::Genre>, ApiError>,
) -> Result<Event, ApiError> {
    match result {
        Ok(genres) => Ok(Event::Genres { seq, genres }),
        Err(ApiError::Unauthorized) => Err(ApiError::Unauthorized),
        Err(e) => Ok(Event::GenresFailed { seq, why: e.to_string() }),
    }
}

/// The Genres sheet's answer, shaped like [`genres_event`].
pub(crate) fn dj_genres_event(
    seq: u64,
    source: GenreSource,
    result: Result<crate::api::types::GenresResponse, ApiError>,
) -> Result<Event, ApiError> {
    match result {
        Ok(answer) => Ok(Event::DjGenres { seq, source, genres: answer.genres, sources: answer.sources }),
        Err(ApiError::Unauthorized) => Err(ApiError::Unauthorized),
        Err(e) => Ok(Event::GenresFailed { seq, why: e.to_string() }),
    }
}

/// How many plays Recently played asks for, and how many songs it offers:
/// the history repeats songs, and the list names each once.
pub(crate) const DJ_RECENT_ASK: u32 = 60;
pub const DJ_RECENT_LIMIT: usize = 20;

/// Recently played's answer: the songs newest first, each once, twenty at
/// most. A failure is an empty list — the row is then left out, which is
/// all there is to say about it.
pub(crate) fn dj_recent_event(identity: String, result: Result<Vec<Track>, ApiError>) -> Event {
    let mut seen = std::collections::HashSet::new();
    let tracks = result
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !t.filepath.is_empty() && seen.insert(t.filepath.trim_start_matches('/').to_string()))
        .take(DJ_RECENT_LIMIT)
        .collect();
    Event::DjRecent { identity, tracks }
}

/// A playlist management verb, with the name its failure is worded around.
pub(crate) enum PlaylistVerb<'a> {
    Create(&'a str),
    Rename(&'a str),
    Delete(&'a str),
}

/// The management verbs word their own failures — `<what failed>: <the
/// server's words>` — so the generic fallthrough never has to guess what
/// the user was doing (playlists contract, clause 50).
pub(crate) fn playlist_verb_event(verb: PlaylistVerb<'_>, result: Result<(), ApiError>) -> Result<Event, ApiError> {
    match (verb, result) {
        (PlaylistVerb::Create(_), Ok(())) => Ok(Event::PlaylistCreated),
        (PlaylistVerb::Rename(_), Ok(())) => Ok(Event::PlaylistRenamed),
        (PlaylistVerb::Delete(_), Ok(())) => Ok(Event::PlaylistDeleted),
        (_, Err(ApiError::Unauthorized)) => Err(ApiError::Unauthorized),
        // The route is 5.16.0+: a 404 is the server's age, not a missing
        // playlist — worded so it reads as old, not broken.
        (PlaylistVerb::Rename(_), Err(ApiError::NotFound(_))) => {
            Ok(Event::Error("this server can't rename playlists — it needs mStream 5.16".into()))
        }
        (PlaylistVerb::Create(name), Err(e)) => Ok(Event::Error(format!("couldn't create {name}: {e}"))),
        (PlaylistVerb::Rename(from), Err(e)) => Ok(Event::Error(format!("couldn't rename {from}: {e}"))),
        (PlaylistVerb::Delete(name), Err(e)) => Ok(Event::Error(format!("couldn't delete {name}: {e}"))),
    }
}

/// The session's client, and what waits on a change to it. A connection
/// change runs on its own thread with `changing` up; the session-bound
/// commands that arrive meanwhile — reads and further changes alike — are
/// `held`, in order, and the change thread works through them: each read
/// on the client the change before it left, each change in its turn.
/// Everything that does not ride the session goes straight on (performance
/// audit #84).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct SessionSlot {
    client: Option<Arc<Client>>,
    /// Whose session `client` is: the name its Connected went out under.
    whose: Option<String>,
    /// What the Connects and the sign-ins have opened, in the order the App is
    /// told of it, until it takes one of them or a later one ([`ApiCmd::Seat`]).
    opened: Vec<Opened>,
    changing: bool,
    held: std::collections::VecDeque<ApiCmd>,
}

/// A client that a Connect or a sign-in has opened, by what its Connected said.
#[cfg(not(target_arch = "wasm32"))]
struct Opened {
    server: String,
    identity: String,
    token: Option<String>,
    client: Arc<Client>,
}

#[cfg(not(target_arch = "wasm32"))]
impl SessionSlot {
    /// Tell the App what came of a change, with what it opened kept until the
    /// App has made up its mind. Both in one hold of the slot, so that it is
    /// told in the order they are kept in. True where nobody is left to hear.
    fn tell(&mut self, event: Event, client: Option<&Arc<Client>>, dial: Option<u64>, events: &Sender<Event>) -> bool {
        if let (Event::Connected { server, id, token, .. }, Some(client)) = (&event, client) {
            let (server, identity, token) = (server.clone(), id.clone(), token.clone());
            self.opened.push(Opened { server, identity, token, client: client.clone() });
        }
        let event = match dial {
            Some(dial) => Event::Dialled { dial, answer: Box::new(event) },
            None => event,
        };
        events.send(event).is_err()
    }

    /// The App has taken what was opened as this: the session's client is that
    /// one. What it was told of before, it wants no more. With none that was
    /// opened as this its reads fail, for another's would be another server's.
    fn seat(&mut self, server: &str, identity: String, token: Option<&str>, lanes: &Lanes, events: &Sender<Event>) {
        let named = |one: &Opened| one.server == server && one.identity == identity && one.token.as_deref() == token;
        let at = self.opened.iter().position(named);
        let client = at.and_then(|at| self.opened.drain(..=at).next_back()).map(|taken| taken.client);
        if client.is_none() || replaced(self.client.as_ref(), client.as_ref()) {
            lock_lanes(lanes).session_moved(client.clone(), false, events);
        }
        (self.client, self.whose) = (client, Some(identity));
    }
}

#[cfg(not(target_arch = "wasm32"))]
type Session = Arc<std::sync::Mutex<SessionSlot>>;

#[cfg(not(target_arch = "wasm32"))]
type Lanes = Arc<std::sync::Mutex<ArtLanes>>;

#[cfg(not(target_arch = "wasm32"))]
fn lock_session(session: &Session) -> std::sync::MutexGuard<'_, SessionSlot> {
    session.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(target_arch = "wasm32"))]
fn lock_lanes(lanes: &Lanes) -> std::sync::MutexGuard<'_, ArtLanes> {
    lanes.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The commands that change who the session's client is.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_connection_change(cmd: &ApiCmd) -> bool {
    matches!(cmd, ApiCmd::Connect { .. } | ApiCmd::Login { .. } | ApiCmd::Retarget { .. } | ApiCmd::Seat { .. })
}

/// Whether a command waits on a connection change in flight: the changes
/// themselves, and every read the session's client answers. A read aimed
/// at a row's own server, the parent's direct-access ask, the failure
/// walk's probe and a pasted code's dial build their own clients, and the
/// tunnel commands touch none (those four and the dial are handled before
/// this is asked).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rides_session(cmd: &ApiCmd) -> bool {
    is_connection_change(cmd) || (cmd.reach().is_none() && !matches!(cmd, ApiCmd::DirectAccess { .. } | ApiCmd::Probe { .. } | ApiCmd::Dial { .. }))
}

/// A read on its way: a small cover to its server's lane, anything else to
/// a thread of its own.
#[cfg(not(target_arch = "wasm32"))]
fn dispatch_read(client: Option<Arc<Client>>, lanes: &Lanes, events: &Sender<Event>, cmd: ApiCmd) {
    if matches!(cmd, ApiCmd::AlbumArt { small: true, .. }) {
        lock_lanes(lanes).ask(client, events, cmd);
    } else {
        spawn_read(client, events.clone(), cmd);
    }
}

/// Work through what is held — the connection change at its front, then
/// whatever came in behind it — on a thread of its own. Each change's event
/// goes out before any read issued after it is even asked, so its answers
/// land on the session the change made: the order the serial loop gave
/// for free. The covers a retarget moves onto its new client are asked
/// after it too.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_changes(session: &Session, lanes: &Lanes, events: &Sender<Event>) {
    let (runner, runner_lanes, runner_events) = (session.clone(), lanes.clone(), events.clone());
    let spawned = thread::Builder::new()
        .name("mstream-api-connect".into())
        .spawn(move || work_through(&runner, &runner_lanes, &runner_events));
    // No thread to be had: the loop does the work itself, as it always
    // used to.
    if spawned.is_err() {
        work_through(session, lanes, events);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn work_through(session: &Session, lanes: &Lanes, events: &Sender<Event>) {
    loop {
        let mut slot = lock_session(session);
        let Some(cmd) = slot.held.pop_front() else {
            slot.changing = false;
            return;
        };
        let mut client = slot.client.clone();
        let mut whose = slot.whose.clone();
        if !is_connection_change(&cmd) {
            // Handed on before the session is let go, so a withdrawal
            // meanwhile finds the cover in one place or the other.
            dispatch_read(client, lanes, events, cmd);
            continue;
        }
        if let ApiCmd::Seat { server, identity, token } = cmd {
            slot.seat(&server, identity, token.as_deref(), lanes, events);
            continue;
        }
        drop(slot);
        let retarget = matches!(cmd, ApiCmd::Retarget { .. });
        let before = client.clone();
        let event = match &cmd {
            // Asked before the App heard of the server connected since.
            ApiCmd::Retarget { identity, session, .. } if whose.as_ref() != Some(session) => {
                let why = "another server was connected first".to_string();
                Some(Event::RetargetFailed { identity: identity.clone(), why, refused: None })
            }
            _ => run_change(&mut client, cmd),
        };
        if let Some(Event::Connected { id, .. }) = &event {
            whose = Some(id.clone());
        }
        // The change's own event first, before anything is asked of the
        // client it made. A retarget's waiting covers move onto that client
        // just below and are asked there at once, on the lane's threads;
        // sent after them, the Retargeted could reach the App behind an
        // answer of theirs. The App reads the two in order: a path coming
        // up forgives every cover that failed before it
        // (`App::path_came_up`), so one that had just failed on the new
        // path itself was forgiven with the rest and asked again at once.
        let mut slot = lock_session(session);
        let gone = event.is_some_and(|event| slot.tell(event, client.as_ref(), None, events));
        if replaced(before.as_ref(), client.as_ref()) {
            lock_lanes(lanes).session_moved(client.clone(), retarget, events);
        }
        slot.client = client;
        slot.whose = whose;
        drop(slot);
        if gone {
            return;
        }
    }
}

/// A pasted code's Connect or sign-in, on a thread of its own beside all that
/// the session does: a server that hangs holds none of that back.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_dial(session: &Session, events: &Sender<Event>, dial: u64, ask: ApiCmd) {
    let (slot, tell, asked) = (session.clone(), events.clone(), ask.clone());
    let spawned = thread::Builder::new()
        .name("mstream-api-dial".into())
        .spawn(move || dial_through(&slot, &tell, dial, asked));
    // No thread to be had: the loop does the work itself.
    if spawned.is_err() {
        dial_through(session, events, dial, ask);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn dial_through(session: &Session, events: &Sender<Event>, dial: u64, ask: ApiCmd) {
    let mut client = None;
    let Some(event) = run_change(&mut client, ask) else { return };
    lock_session(session).tell(event, client.as_ref(), Some(dial), events);
}

/// Whether a change left the session on another client than the one it
/// had: a failed change keeps the very one.
#[cfg(not(target_arch = "wasm32"))]
fn replaced(before: Option<&Arc<Client>>, after: Option<&Arc<Client>>) -> bool {
    match (before, after) {
        (Some(was), Some(now)) => !Arc::ptr_eq(was, now),
        (was, now) => was.is_none() && now.is_some(),
    }
}

/// One connection change, against the client in hand: replaced only when
/// the new server answered, as ever.
#[cfg(not(target_arch = "wasm32"))]
fn run_change(client: &mut Option<Arc<Client>>, cmd: ApiCmd) -> Option<Event> {
    match cmd {
        ApiCmd::Connect { server, identity, token, self_signed, peer, local_token } => {
            connect(client, &server, &identity, token, self_signed, peer, local_token)
        }
        ApiCmd::Login { server, identity, username, password, self_signed, local_token, peer } => {
            login(client, &server, &identity, &username, password.reveal(), self_signed, local_token, peer)
        }
        ApiCmd::Retarget { identity, server, token, self_signed, peer, local_token, .. } => {
            Some(retarget(client, &server, &identity, token, self_signed, peer, local_token))
        }
        _ => None,
    }
}

/// The client for a read aimed at a row's own server. `None` when the base
/// will not parse — the read then falls back to the session, whose answer
/// the App's stale-reply guards judge as they would any other.
///
/// Kept, one per reach: a client is a connection pool, and building one
/// per read meant a fresh handshake for every cover, waveform and DJ turn
/// aimed away from the session. A handful of servers is all a queue ever
/// mixes; the oldest goes when the shelf is full.
#[cfg(not(target_arch = "wasm32"))]
fn client_for(reach: &crate::tui::app::Reach) -> Option<Arc<Client>> {
    static KEPT: std::sync::Mutex<Vec<(crate::tui::app::Reach, Arc<Client>)>> = std::sync::Mutex::new(Vec::new());
    const SHELF: usize = 16;
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, client)) = kept.iter().find(|(known, _)| known == reach) {
        return Some(client.clone());
    }
    let client = reach.client().ok().map(Arc::new)?;
    if kept.len() >= SHELF {
        kept.remove(0);
    }
    kept.push((reach.clone(), client.clone()));
    Some(client)
}

/// Answer one read on its own thread, so a slow server holds up this reply
/// and nothing else. In-flight replies against a client that has since been
/// replaced still arrive; the app's stale-reply guards are what drop them,
/// the same as any other answer about somewhere the user no longer is.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_read(client: Option<Arc<Client>>, events: Sender<Event>, cmd: ApiCmd) {
    thread::Builder::new().name("mstream-api-read".into()).spawn(read_job(client, events, cmd)).ok();
}

/// What a read's thread does. The job of a search or a look let go before it
/// has answered, the thread refused or unwound, answers as failed ([`Owed`]).
#[cfg(not(target_arch = "wasm32"))]
fn read_job(client: Option<Arc<Client>>, events: Sender<Event>, cmd: ApiCmd) -> impl FnOnce() + Send + 'static {
    let lost = match &cmd {
        ApiCmd::Search { query, seq, generation } => Some(Event::SearchFailed {
            query: query.clone(),
            seq: *seq,
            generation: *generation,
            why: "the search was lost before it was answered".into(),
        }),
        ApiCmd::Discover { seed, generation } => Some(Event::DiscoverFailed {
            seed: seed.filepath.clone(),
            generation: *generation,
            why: "the look was lost before it was answered".into(),
        }),
        _ => None,
    };
    let owed = lost.map(|lost| Owed { events: events.clone(), lost: Some(lost) });
    move || {
        let event = answer(client.as_deref(), cmd);
        if let Some(owed) = owed {
            owed.answered();
        }
        let _ = events.send(event);
    }
}

/// The answer a search is owed, or a look for similar songs. The App waits
/// for it however long it takes, and while it does, asking for the same words
/// again asks nothing: a search whose answer was lost would be waited for
/// until other words were typed, a look until another song plays.
#[cfg(not(target_arch = "wasm32"))]
struct Owed {
    events: Sender<Event>,
    /// What it answers with if it never answers.
    lost: Option<Event>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Owed {
    fn answered(mut self) {
        self.lost = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Owed {
    fn drop(&mut self) {
        if let Some(lost) = self.lost.take() {
            let _ = self.events.send(lost);
        }
    }
}

/// How many small covers one server is asked for at once. The wall claims
/// every cover of a page in one frame — 150-odd at 300x90 — and a thread
/// per read put the whole page in flight together: a thread and a
/// connection per cover, all sharing the link, so each landed only near
/// the end of the batch and a slow Quick Connect relay ran the lot into
/// the 20-second deadline, with the playing track's stream starved beside
/// them (performance audit #88). Six is a browser's figure per host.
#[cfg(not(target_arch = "wasm32"))]
const ART_LANE_WIDTH: usize = 6;
/// Servers a lane is kept for; an idle one goes when the shelf is full.
#[cfg(not(target_arch = "wasm32"))]
const ART_LANE_SHELF: usize = 16;

/// One server's small covers: the asks waiting their turn, and how many of
/// the lane's threads are out. Per server, not one for all: a dead peer
/// holding every slot would starve the session's covers behind it — #63's
/// head-of-line block, back inside the lane.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct ArtLane {
    /// Oldest first, served from the back: the page on screen was claimed
    /// last, so it is drawn first, and a page flipped past waits behind it
    /// rather than in front.
    waiting: Vec<(Option<Arc<Client>>, ApiCmd)>,
    running: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl ArtLane {
    /// Queue an ask; true when a runner should start for it.
    fn push(&mut self, client: Option<Arc<Client>>, cmd: ApiCmd) -> bool {
        self.waiting.push((client, cmd));
        let start = self.running < ART_LANE_WIDTH;
        if start {
            self.running += 1;
        }
        start
    }

    /// The newest waiting ask — or, with none left, the runner asking is
    /// done and goes.
    fn next(&mut self) -> Option<(Option<Arc<Client>>, ApiCmd)> {
        let job = self.waiting.pop();
        if job.is_none() {
            self.running -= 1;
        }
        job
    }

    /// Drop the waiting asks for `file`.
    fn withdraw(&mut self, file: &str) {
        self.waiting.retain(|(_, cmd)| !matches!(cmd, ApiCmd::AlbumArt { file: asked, .. } if asked == file));
    }
}

#[cfg(not(target_arch = "wasm32"))]
type Lane = Arc<std::sync::Mutex<ArtLane>>;

#[cfg(not(target_arch = "wasm32"))]
fn lock_lane(lane: &Lane) -> std::sync::MutexGuard<'_, ArtLane> {
    lane.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The lanes, one per reach the covers are asked of (`None`: the session,
/// a fresh lane each time its client is replaced).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct ArtLanes {
    shelf: Vec<(Option<crate::tui::app::Reach>, Lane)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ArtLanes {
    /// Queue a small cover in its server's lane, and start a runner when
    /// the lane has one to spare.
    fn ask(&mut self, client: Option<Arc<Client>>, events: &Sender<Event>, cmd: ApiCmd) {
        let reach = cmd.reach().cloned();
        let lane = match self.shelf.iter().find(|(known, _)| *known == reach) {
            Some((_, lane)) => lane.clone(),
            None => {
                if self.shelf.len() >= ART_LANE_SHELF
                    && let Some(at) = self.shelf.iter().position(|(_, lane)| {
                        let lane = lock_lane(lane);
                        lane.waiting.is_empty() && lane.running == 0
                    })
                {
                    self.shelf.remove(at);
                }
                let lane = Lane::default();
                self.shelf.push((reach, lane.clone()));
                lane
            }
        };
        let start = lock_lane(&lane).push(client, cmd);
        if start {
            spawn_art_runner(lane, events.clone());
        }
    }

    /// The session's client was replaced. Its covers start a lane of their
    /// own: kept, the lane made the new session's covers wait on the old
    /// one's asks still on the wire — six runners held twenty seconds an
    /// ask by a server that hangs, a page taking minutes — and each waiting
    /// ask kept the client it was queued with, so the server the user had
    /// left went on being asked. The old lane's runners finish what they
    /// carry and go. What it had waiting: a retarget is the same server by
    /// another path, whose claims the App keeps, so those asks move across
    /// onto the new client; a connect or a sign-in may be another server,
    /// and the App lets every claim go when its Connected lands, so they
    /// are dropped (the review of performance audit #88).
    fn session_moved(&mut self, client: Option<Arc<Client>>, same_server: bool, events: &Sender<Event>) {
        let Some(at) = self.shelf.iter().position(|(reach, _)| reach.is_none()) else { return };
        let (_, old) = self.shelf.remove(at);
        let waiting = std::mem::take(&mut lock_lane(&old).waiting);
        if same_server {
            for (_, cmd) in waiting {
                self.ask(client.clone(), events, cmd);
            }
        }
    }

    /// The App no longer wants this cover: an ask still waiting in any
    /// lane goes unasked. Nothing answers for it — the claim it would have
    /// filled is already gone.
    fn withdraw(&self, file: &str) {
        for (_, lane) in &self.shelf {
            lock_lane(lane).withdraw(file);
        }
    }
}

/// One of a lane's threads: answers the newest waiting ask until none is
/// left, then goes.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_art_runner(lane: Lane, events: Sender<Event>) {
    let runner = lane.clone();
    let spawned = thread::Builder::new().name("mstream-api-art".into()).spawn(move || {
        loop {
            let Some((client, cmd)) = lock_lane(&runner).next() else { return };
            if events.send(answer(client.as_deref(), cmd)).is_err() {
                lock_lane(&runner).running -= 1;
                return;
            }
        }
    });
    // No thread to be had: the ask waits for the next one the lane starts.
    if spawned.is_err() {
        lock_lane(&lane).running -= 1;
    }
}

/// One read, answered, and under its own name whichever way it failed
/// ([`named`]).
#[cfg(not(target_arch = "wasm32"))]
fn answer(client: Option<&Client>, cmd: ApiCmd) -> Event {
    let ask = cmd.clone();
    named(answer_read(client, cmd), ask)
}

/// What an ask comes to with no session to put it to, and no server of its
/// own to reach. One whose answer can say that it failed says so in that, as
/// where its server fails it. Any other is an error, and [`named`] says of
/// which ask.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn unasked(cmd: ApiCmd) -> Event {
    let why = "not connected to a server".to_string();
    match cmd {
        // Nobody's word that there is none: it is asked for again.
        ApiCmd::AlbumArt { file, small, .. } => Event::AlbumArt { file, art: None, settled: false, small },
        ApiCmd::Waveform { filepath, origin, .. } => Event::Waveform { filepath, origin, bars: None, settled: false },
        ApiCmd::RateSong { filepath, rating, seq, .. } => rated_event(filepath, rating, seq, Err(ApiError::Config(why))),
        ApiCmd::AddToPlaylist { playlist, .. } => added_to_playlist_event(playlist, Err(ApiError::Config(why))),
        ApiCmd::TrackInfo { filepath, .. } => track_info_event(filepath, Err(ApiError::Config(why))),
        ApiCmd::PlaylistNames { seq, .. } => playlist_names_event(seq, Err(ApiError::Config(why))),
        ApiCmd::DjRecent { identity, .. } => dj_recent_event(identity, Err(ApiError::Config(why))),
        ApiCmd::Genres { seq, .. } | ApiCmd::DjGenres { seq, .. } => Event::GenresFailed { seq, why },
        ApiCmd::DjProbe { identity, .. } => Event::DjProbed { identity, info: None },
        // The cursor goes back as it came: no pick has moved it.
        ApiCmd::AutoDj(request) => {
            pick_event(Picked::failed(request.ask.ignore_list.clone(), DjFailure::Network(why)), &request)
        }
        ApiCmd::AutoDjSample { .. } => {
            Event::AutoDjSample { tracks: Vec::new(), pool: None, note: Some(DjNote::PreviewFailed(DjFailure::Network(why))) }
        }
        _ => Event::Error(why),
    }
}

/// The read itself. Failures map onto events here: only 401 means the
/// session is no good; 403 is a permission or feature-flag answer that
/// shouldn't bounce the user to a login form.
#[cfg(not(target_arch = "wasm32"))]
fn answer_read(client: Option<&Client>, cmd: ApiCmd) -> Event {
    // Direct access is asked of the parent as the App reached it — never
    // through a peer client's rewrite, and not necessarily the session.
    if let ApiCmd::DirectAccess { parent, id, reach, refresh } = cmd {
        let answer = match client_for(&reach) {
            Some(c) => direct_answer(c.federation_access(id, refresh)),
            None => crate::api::types::DirectAnswer::Failed("the parent's address will not parse".into()),
        };
        return Event::DirectAccess { parent, id, answer };
    }
    // The probe needs no session: it asks the row's own server, which may
    // be one the session never reached.
    if let ApiCmd::Probe { server, base, self_signed, local_token } = cmd {
        let reachable = Client::new_with(&base, self_signed)
            .map(|c| c.with_local_token(local_token))
            .and_then(|c| c.server_info())
            .is_ok();
        return Event::Reachable { server, reachable };
    }
    // The Keep modal's facts ask the connected server through its reach
    // and the user's own library through the session (clause 106).
    // The user's own library through `own` — the session while it is that
    // server (keep-a-copy spec §6.1, gap 11).
    if let ApiCmd::KeepFacts { seq, generation, reach, own, ask } = cmd {
        let peer = reach.as_ref().and_then(client_for);
        let own = own.as_ref().and_then(client_for);
        let facts = match own.as_deref().or(client) {
            Some(local) => crate::api::wait(async { Ok(keep_facts(peer.as_deref(), local, &ask).await) })
                .unwrap_or_default(),
            None => KeepFacts::default(),
        };
        return Event::KeepFacts { seq, generation, facts: Box::new(facts) };
    }
    // A row's own server when it is not the session's (contract clause 30):
    // its cover and its shape come from a client built for the reach the
    // App resolved — a tunnel's loopback with its token, a saved server
    // with its own token and trust, a peer through its parent.
    let own = cmd.reach().and_then(client_for);
    let c = match (own.as_deref(), client) {
        (Some(own), _) => own,
        (None, Some(session)) => session,
        (None, None) => return unasked(cmd),
    };
    let answered = match cmd {
        ApiCmd::Browse { path, generation } => {
            c.file_explorer(&path).map(|l| Event::Listing { asked: path, listing: Box::new(l), generation })
        }
        ApiCmd::Library { node, dest, generation } => crate::api::wait(load_library(c, &node))
            .map(|data| Event::Library { node, dest, data, generation }),
        // Neither turn nor probe fails as an error: the App reads the answer.
        ApiCmd::AutoDj(request) => {
            crate::api::wait(async { Ok::<_, ApiError>(autodj_pick(c, &request).await) })
                .map(|picked| pick_event(picked, &request))
        }
        ApiCmd::AutoDjSample { request, count } => {
            crate::api::wait(autodj_sample(c, &request, count))
        }
        ApiCmd::DjProbe { identity, .. } => {
            crate::api::wait(async { Ok::<_, ApiError>(dj_probe(c).await) })
                .map(|info| Event::DjProbed { identity, info })
        }
        // Neither report fails as an error: the App settles its outbox on
        // the answer, and a failed scrobble is only logged.
        ApiCmd::ReportPlays { body, ids, .. } => {
            Ok(plays_reported_event(ids, crate::api::wait(c.report_plays_async(body))))
        }
        ApiCmd::Scrobble { filepath, .. } => {
            Ok(scrobbled_event(&filepath, crate::api::wait(c.scrobble_async(&filepath))))
        }
        // The track verbs and the genres answer through the shapers both
        // workers share; their words live there.
        ApiCmd::RateSong { filepath, rating, seq, .. } => {
            let result = crate::api::wait(c.rate_song_async(&filepath, rating));
            Ok(rated_event(filepath, rating, seq, result))
        }
        ApiCmd::AddToPlaylist { playlist, song, .. } => {
            let result = crate::api::wait(c.playlist_add_song_async(&playlist, &song));
            Ok(added_to_playlist_event(playlist, result))
        }
        ApiCmd::TrackInfo { filepath, .. } => {
            let result = c.metadata(&filepath);
            Ok(track_info_event(filepath, result))
        }
        ApiCmd::PlaylistNames { seq, .. } => Ok(playlist_names_event(seq, c.playlists())),
        ApiCmd::Genres { seq, .. } => genres_event(seq, c.genres()),
        ApiCmd::DjGenres { source, seq, .. } => {
            dj_genres_event(seq, source, crate::api::wait(c.genre_list_async(source)))
        }
        ApiCmd::DjRecent { identity, .. } => {
            Ok(dj_recent_event(identity, crate::api::wait(c.recently_played_async(DJ_RECENT_ASK))))
        }
        ApiCmd::Journey { start, end, length } => {
            crate::api::wait(journey(c, &start, &end, length))
        }
        ApiCmd::SonicRandom { side, generation } => c
            .random_song(&crate::api::types::RandomSongRequest::default())
            .map(|r| Event::SonicRandom { side, generation, track: r.songs.into_iter().next().map(Box::new) }),
        ApiCmd::DiscoveryProbe => c.ping().map(|ping| probe_event(&ping)),
        ApiCmd::Taste { seq, generation, part, body } => {
            crate::api::wait(taste(c, seq, generation, part, &body))
        }
        ApiCmd::TasteAlbum { name, artist, album_artist, generation, peer, play, .. } => {
            crate::api::wait(taste_album(c, TasteAlbumAsk { name, artist, album_artist, peer, play }, generation))
        }
        // The plug-ins answer through the shapers both workers share.
        ApiCmd::KeepGate { generation, .. } => crate::api::wait(keep_gate(c, generation)),
        ApiCmd::JobsLookup { seq, generation, recs, .. } => crate::api::wait(jobs_lookup(c, seq, generation, &recs)),
        ApiCmd::Jobs { seq, generation, .. } => crate::api::wait(jobs(c, seq, generation)),
        ApiCmd::JobStart { ticket, generation, plugin, rec, scope, destination, landing, .. } => {
            let ask = JobStartAsk {
                plugin: &plugin,
                rec: &rec,
                scope,
                destination: destination.as_ref().map(Option::as_ref),
                landing: landing.as_ref(),
            };
            crate::api::wait(job_start(c, ticket, generation, ask))
        }
        ApiCmd::DestinationRead { seq, generation, .. } => crate::api::wait(destination_read(c, seq, generation)),
        ApiCmd::DestinationSave { seq, generation, destination, .. } => {
            crate::api::wait(destination_save(c, seq, generation, destination.as_ref()))
        }
        ApiCmd::DestinationFolders { seq, generation, path, .. } => {
            crate::api::wait(destination_folders(c, seq, generation, path))
        }
        ApiCmd::JobCancel { generation, id, .. } => crate::api::wait(job_cancel(c, generation, id)),
        ApiCmd::JobsClear { generation, .. } => crate::api::wait(jobs_clear(c, generation)),
        ApiCmd::PluginLinks { seq, generation, plugin, rec, .. } => {
            crate::api::wait(plugin_links(c, seq, generation, &plugin, &rec))
        }
        // The Peer recs room's door: its shaper keeps every failure but a
        // 401 inside the event (peer-recs contract §1.4).
        ApiCmd::PeerRecs { generation, cmd } => crate::api::wait(crate::api::peer_recs_door::peer_recs(c, cmd))
            .map(|event| Event::PeerRecs { generation, event: Box::new(event) }),
        // None of these fail as an error: a read that did not answer is
        // `None`, and the App reads that.
        ApiCmd::KeepFolderTags { seq, generation, filepaths, .. } => {
            Ok(Event::KeepFolderTags { seq, generation, tracks: crate::api::wait(c.metadata_batch_tracks_async(&filepaths)).ok() })
        }
        ApiCmd::AlbumCredit { seq, generation, artist } => {
            let rows = crate::api::wait(c.artist_album_rows_async(&artist));
            let refused = if matches!(rows, Err(ApiError::Unauthorized)) { c.token().map(str::to_string) } else { None };
            Ok(Event::AlbumCredit { seq, generation, rows: rows.ok(), refused })
        }
        ApiCmd::OwnPing { server, .. } => Ok(Event::OwnPing { server, ping: c.ping().ok().map(Box::new) }),
        // A failed ask is `None`: nothing about the saved peers changes.
        ApiCmd::FederationPeers { parent } => {
            Ok(Event::FederationPeers { parent, peers: c.federation_peers().ok() })
        }
        ApiCmd::Discover { seed, generation } => crate::api::wait(discover(c, &seed, generation)),
        ApiCmd::SavePlaylist { name, files } => {
            let count = files.len();
            c.playlist_save(&name, &files).map(|()| Event::PlaylistSaved { name, count })
        }
        ApiCmd::CreatePlaylist { name } => {
            playlist_verb_event(PlaylistVerb::Create(&name), c.playlist_new(&name))
        }
        ApiCmd::RenamePlaylist { from, to } => {
            playlist_verb_event(PlaylistVerb::Rename(&from), c.playlist_rename(&from, &to))
        }
        ApiCmd::DeletePlaylist { name } => {
            playlist_verb_event(PlaylistVerb::Delete(&name), c.playlist_delete(&name))
        }
        ApiCmd::Search { query, generation, .. } => {
            c.search(&query).map(|r| Event::SearchResults { query, results: Box::new(r), generation })
        }
        ApiCmd::AlbumArt { file, small, .. } => {
            // The waveform's rule, because this cache burned without it: a
            // 404 and bytes that won't decode are the server's own word
            // that there is no art — settled, remembered, never asked
            // again. A transport failure is not an answer, and remembering
            // it as one meant a fetch that died with the wifi left that
            // album coverless for the rest of the session. Decoded here so
            // the render loop only ever meets covers already at terminal
            // scale.
            let answer = c.album_art(&file, small);
            let settled = matches!(&answer, Ok(_) | Err(ApiError::NotFound(_)));
            let art = answer.ok().and_then(|bytes| art::decode(&bytes));
            Ok(Event::AlbumArt { file, art, settled, small })
        }
        ApiCmd::Waveform { filepath, origin, .. } => {
            // Same rule as art: a shape nobody could draw is not news. The
            // client already folds the server's four ways of saying "no
            // waveform" into `Ok(None)`; anything left is a real transport
            // failure, which is worth less than a message here — but it is
            // not an answer, so it must not be remembered as one.
            let answer = c.waveform(&filepath);
            let settled = answer.is_ok();
            Ok(Event::Waveform { filepath, origin, bars: answer.ok().flatten(), settled })
        }
        // The connection commands never reach here; api_loop keeps them.
        // The probe answered above, before the session client was needed.
        ApiCmd::Connect { .. }
        | ApiCmd::Login { .. }
        | ApiCmd::TunnelOpen { .. }
        | ApiCmd::TunnelClose { .. }
        | ApiCmd::TunnelCredential { .. }
        | ApiCmd::DirectAccess { .. }
        | ApiCmd::KeepFacts { .. }
        | ApiCmd::Retarget { .. }
        | ApiCmd::Dial { .. }
        | ApiCmd::Seat { .. }
        | ApiCmd::Probe { .. }
        | ApiCmd::ArtWithdraw { .. } => {
            return Event::Error("connection change routed as a read".into());
        }
    };
    match answered {
        Ok(event) => event,
        Err(ApiError::Unauthorized) => Event::Unauthorized { token: c.token().map(str::to_string) },
        Err(e) => Event::Error(e.to_string()),
    }
}

/// Dial `credential` for `id` on its own thread and install the tunnel. A
/// dial already in flight makes this a no-op; a tunnel already up is simply
/// reported again, and dials anew where the server refused its code. The
/// thread answers `TunnelUp` or `TunnelFailed`. A close that lands while the
/// dial is out wins: the tunnel is shut down as soon as it arrives.
#[cfg(not(target_arch = "wasm32"))]
fn open_tunnel(tunnels: &Arc<TunnelTable>, id: String, credential: Secret, events: Sender<Event>) {
    let dial = {
        let mut table = lock(tunnels);
        let table = &mut *table;
        let slot = table.slots.entry(id.clone()).or_default();
        if let Some(tunnel) = &slot.tunnel {
            // Refused, it dials no more: the server's code has changed, and
            // the one that came now is tried, on the port the tunnel has. One
            // that runs, or is on its way back, keeps the code it was let in
            // with.
            if tunnel.status() == iroh_tunnel::STATUS_REJECTED {
                let tried = crate::runtime::handle().and_then(|rt| tunnel.set_credential(credential.reveal(), rt).map_err(|e| e.to_string()));
                if let Err(why) = tried {
                    let _ = events.send(Event::TunnelFailed { id, rejected: false, why });
                    return;
                }
                slot.given.1 += 1;
            }
            // Already up: say so again, so an App whose picture of this
            // tunnel lagged never waits on a dial that will not happen.
            let _ = events.send(Event::TunnelUp {
                id,
                local_url: tunnel.local_url(),
                local_token: tunnel.local_token(),
            });
            return;
        }
        if slot.dialling.is_some() {
            return; // the dial in flight will report
        }
        table.dials += 1;
        slot.dialling = Some(table.dials);
        table.dials
    };
    let tunnels = Arc::clone(tunnels);
    let _ = thread::Builder::new().name("mstream-tunnel-dial".into()).spawn(move || {
        let dialled = match crate::runtime::block_on(iroh_tunnel::connect_tunnel(credential.reveal(), 0)) {
            Ok(dialled) => dialled,
            Err(why) => Err(iroh_tunnel::DialError::Local(why)),
        };
        if let Some(event) = dial_over(&tunnels, id, dial, dialled) {
            let _ = events.send(event);
        }
    });
}

/// What came of a dial, where its tunnel is still waited for. One let go
/// meanwhile was said to be closed then, and may have been asked for again
/// since: this dial says nothing of the next one's, and leaves it alone.
#[cfg(not(target_arch = "wasm32"))]
fn dial_over(
    tunnels: &TunnelTable,
    id: String,
    dial: u64,
    dialled: Result<iroh_tunnel::Tunnel, iroh_tunnel::DialError>,
) -> Option<Event> {
    let mut table = lock(tunnels);
    let waited_for = table.slots.get(&id).is_some_and(|slot| slot.dialling == Some(dial));
    match dialled {
        Ok(tunnel) if waited_for => {
            let (local_url, local_token) = (tunnel.local_url(), tunnel.local_token());
            table.slots.insert(id.clone(), TunnelSlot { tunnel: Some(tunnel), dialling: None, given: (dial, 0) });
            Some(Event::TunnelUp { id, local_url, local_token })
        }
        Ok(tunnel) => {
            drop(table);
            if let Ok(rt) = crate::runtime::handle() {
                tunnel.begin_shutdown(rt);
            }
            None
        }
        Err(e) => waited_for.then(|| {
            table.slots.remove(&id);
            // A refused credential is the one failure a re-dial with the same
            // code cannot fix; everything else is a server that did not
            // answer.
            Event::TunnelFailed { id, rejected: e.is_rejected(), why: e.to_string() }
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn close_tunnel(tunnels: &Arc<TunnelTable>, id: String) -> Event {
    let closed = lock(tunnels).slots.remove(&id).and_then(|slot| slot.tunnel);
    if let Some(tunnel) = closed
        && let Ok(rt) = crate::runtime::handle()
    {
        tunnel.begin_shutdown(rt);
    }
    Event::TunnelClosed { id }
}

#[cfg(not(target_arch = "wasm32"))]
fn swap_credential(tunnels: &Arc<TunnelTable>, id: String, credential: &str) -> Option<Event> {
    let failed = |why: String| Some(Event::TunnelFailed { id: id.clone(), rejected: false, why });
    let mut table = lock(tunnels);
    let Some(TunnelSlot { tunnel: Some(tunnel), given, .. }) = table.slots.get_mut(&id) else {
        return failed("no open tunnel to update".into());
    };
    let rt = match crate::runtime::handle() {
        Ok(rt) => rt,
        Err(e) => return failed(e),
    };
    match tunnel.set_credential(credential, rt) {
        Ok(()) => {
            given.1 += 1;
            None
        }
        Err(e) => failed(e.to_string()),
    }
}

/// A tunnel identity as the log should show it. A peer's identity carries
/// `id@parent`, which the log's scrubber would read as a URL's userinfo and
/// redact; spelled out, it is just a row number.
#[cfg(not(target_arch = "wasm32"))]
fn tunnel_log_name(id: &str) -> String {
    match id.strip_prefix(crate::config::PEER_ID_PREFIX).and_then(|rest| rest.split_once('@')) {
        Some((row, parent)) => format!("peer {row} of {}", crate::quickconnect::display_server(parent)),
        None => crate::quickconnect::display_server(id),
    }
}

/// What the sampler saw of a tunnel: which it was and the credential it had
/// ([`TunnelSlot::given`]), its status and its path.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq)]
struct Sample {
    given: (u64, u64),
    status: u8,
    path: u8,
}

/// Which of a tunnel's status and path the UI has not heard: what changed, all
/// that is seen first of a tunnel, and the status after another credential,
/// whatever it is. Refused again before the next sample, that looked like the
/// one before it, and a ticket that nobody took passed for good.
#[cfg(not(target_arch = "wasm32"))]
fn news(before: Option<Sample>, now: Sample) -> (bool, bool) {
    let same = before.filter(|before| before.given.0 == now.given.0);
    let status = same.is_none_or(|before| before.given != now.given || before.status != now.status);
    (status, same.is_none_or(|before| before.path != now.path))
}

/// Watch every open tunnel and tell the UI when one changes state or path
/// ([`news`]). Holds only a Weak: when the api thread drops the table, the next
/// sample fails to upgrade and this thread ends. The first sample of a tunnel
/// is sent unconditionally, so a fresh one shows its state within a beat. The
/// shared client's own event ring is drained into the log on the way.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_tunnel_sampler(tunnels: std::sync::Weak<TunnelTable>, events: Sender<Event>) {
    let _ = thread::Builder::new().name("mstream-tunnel-watch".into()).spawn(move || {
        let mut last: std::collections::HashMap<String, Sample> = Default::default();
        loop {
            let Some(tunnels) = tunnels.upgrade() else { return };
            let mut seen = Vec::new();
            {
                let table = lock(&tunnels);
                for (id, slot) in &table.slots {
                    let Some(tunnel) = &slot.tunnel else { continue };
                    if let Some(lines) = tunnel.drain_events() {
                        let shown = tunnel_log_name(id);
                        for line in lines.lines() {
                            tracing::info!("tunnel {shown}: {line}");
                        }
                    }
                    seen.push((id.clone(), Sample { given: slot.given, status: tunnel.status(), path: tunnel.path_kind() }));
                }
            }
            drop(tunnels);
            last.retain(|id, _| seen.iter().any(|(seen_id, _)| seen_id == id));
            for (id, sample) in seen {
                let (status, path) = news(last.insert(id.clone(), sample), sample);
                if status {
                    let status = crate::quickconnect::TunnelStatus::from_code(sample.status);
                    if events.send(Event::TunnelStatus { id: id.clone(), status }).is_err() {
                        return;
                    }
                }
                if path {
                    let path = crate::quickconnect::TunnelPath::from_kind(sample.path);
                    if events.send(Event::TunnelPath { id, path }).is_err() {
                        return;
                    }
                }
            }
            thread::sleep(Duration::from_secs(2));
        }
    });
}

/// The tail both ways in share: ping the server, and only once it answers
/// make its client the one every later read goes through.
///
/// Installing the client before the ping would leave a session pointing at a
/// server that never replied, so the order here is the point.
#[cfg(not(target_arch = "wasm32"))]
fn establish(
    client: &mut Option<Arc<Client>>,
    c: Client,
    id: &str,
    username: Option<String>,
    token: Option<String>,
) -> Result<Event, ApiError> {
    // A peer refuses its guest the ping, through the proxy and over its own
    // tunnel alike; its layered `/api` answers.
    let ping = if browses_peer(id, c.peer()) { c.ping_via_info()? } else { c.ping()? };
    let id = browsed_as(id, c.peer());
    let server = c.server();
    *client = Some(Arc::new(c));
    Ok(Event::Connected { server, id, username, token, ping: Box::new(ping) })
}

/// Whom a Connect or a sign-in is for. One is made at the parent, under the
/// parent's own identity, and what it opens may be its peer's.
#[cfg(not(target_arch = "wasm32"))]
fn browsed_as(identity: &str, peer: Option<i64>) -> String {
    match peer {
        Some(row) if crate::config::peer_identity_parts(identity).is_none() => crate::config::peer_identity(identity, row),
        _ => identity.to_string(),
    }
}

/// Whether a session browses a peer: through the parent's proxies, which
/// `peer` says — a sign-in's `identity` is then the parent's — or over the
/// peer's own tunnel, whose Connect carries no `peer` and which its
/// `identity` alone tells.
#[cfg(not(target_arch = "wasm32"))]
fn browses_peer(identity: &str, peer: Option<i64>) -> bool {
    peer.is_some() || crate::config::peer_identity_parts(identity).is_some()
}

/// The session's client aimed at what `identity` names: through the
/// parent's proxies for `peer`, and, for any peer session, asking the
/// peer's compressed covers, as [`client_for`] does for a peer's row.
#[cfg(not(target_arch = "wasm32"))]
fn aim_session(c: Client, identity: &str, peer: Option<i64>) -> Client {
    c.with_peer(peer).with_compressed_art(browses_peer(identity, peer))
}

#[cfg(not(target_arch = "wasm32"))]
fn connect(
    client: &mut Option<Arc<Client>>,
    server: &str,
    id: &str,
    token: Option<String>,
    self_signed: bool,
    peer: Option<i64>,
    local_token: Option<String>,
) -> Option<Event> {
    let failed = |why: ApiError| Event::ConnectFailed { id: browsed_as(id, peer), why: why.to_string() };
    let c = match Client::new_with(server, self_signed) {
        Ok(c) => aim_session(c.with_token(token.clone()), id, peer).with_local_token(local_token),
        Err(e) => return Some(failed(e)),
    };
    // Taken before the client moves; it is the address that was reached,
    // which is not always the string that was asked for.
    let reached = c.server();
    match establish(client, c, id, None, token.clone()) {
        Ok(event) => Some(event),
        // Reaching the server and being asked to sign in is a normal outcome
        // of picking one, not an authorization failure.
        Err(ApiError::Unauthorized) => Some(Event::NeedsLogin { server: reached, id: browsed_as(id, peer), token }),
        Err(e) => Some(failed(e)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn login(
    client: &mut Option<Arc<Client>>,
    server: &str,
    id: &str,
    username: &str,
    password: &str,
    self_signed: bool,
    local_token: Option<String>,
    peer: Option<i64>,
) -> Option<Event> {
    let failed = |why: String| Event::ConnectFailed { id: browsed_as(id, peer), why };
    let mut c = match Client::new_with(server, self_signed) {
        Ok(c) => c.with_local_token(local_token),
        Err(e) => return Some(failed(e.to_string())),
    };
    let token = match c.login(username, password) {
        Ok(resp) => resp.token,
        Err(ApiError::Unauthorized) => {
            return Some(failed(rust_i18n::t!("gui.srv.bad_login").to_string()));
        }
        Err(e) => return Some(failed(e.to_string())),
    };
    // The sign-in was the parent's own route; the session it opens browses
    // the peer through the parent's proxies, exactly as before the token
    // expired — a plain client here listed the parent's library under the
    // peer's name (the review's finding).
    let c = aim_session(c, id, peer);
    match establish(client, c, id, Some(username.to_string()), Some(token)) {
        Ok(event) => Some(event),
        Err(e) => Some(failed(e.to_string())),
    }
}

/// Swap the session's client for the same identity once `server` answers.
/// A peer's layered `GET /api` is the ping either way — the loopback of a
/// direct peer serves it plainly, the parent's proxy serves it rewritten.
#[cfg(not(target_arch = "wasm32"))]
fn retarget(
    client: &mut Option<Arc<Client>>,
    server: &str,
    identity: &str,
    token: Option<String>,
    self_signed: bool,
    peer: Option<i64>,
    local_token: Option<String>,
) -> Event {
    let failed = |e: ApiError| {
        let refused = if matches!(e, ApiError::Unauthorized) { token.clone() } else { None };
        Event::RetargetFailed { identity: identity.to_string(), why: e.to_string(), refused }
    };
    let c = match Client::new_with(server, self_signed) {
        Ok(c) => aim_session(c.with_token(token.clone()), identity, peer).with_local_token(local_token),
        Err(e) => return failed(e),
    };
    if let Err(e) = c.ping_via_info() {
        return failed(e);
    }
    let server = c.server();
    *client = Some(Arc::new(c));
    Event::Retargeted { identity: identity.to_string(), server, token }
}

/// Sort the parent's access answer (contract clause 27): a grant with every
/// field is a ticket, `direct: false` is a refusal that holds for the
/// session, a 401 is the parent's to its own sign-in, and anything else —
/// the peer unreachable for the mint (a 502), a 200 missing fields — is
/// transient.
#[cfg(not(target_arch = "wasm32"))]
fn direct_answer(
    result: Result<crate::api::types::DirectAccessResponse, ApiError>,
) -> crate::api::types::DirectAnswer {
    use crate::api::types::{DirectAnswer, DirectTicket};
    let response = match result {
        Ok(response) => response,
        Err(ApiError::Unauthorized) => return DirectAnswer::SignedOut,
        Err(e) => return DirectAnswer::Failed(e.to_string()),
    };
    if !response.direct {
        return DirectAnswer::Denied(
            response.reason.unwrap_or_else(|| "the parent declined direct access".to_string()),
        );
    }
    let (Some(ticket), Some(guest_token)) = (response.direct_ticket, response.guest_token) else {
        return DirectAnswer::Failed("the access answer is missing its ticket".into());
    };
    if !ticket.starts_with("mstrfedg") || guest_token.is_empty() {
        return DirectAnswer::Failed("the access answer is not a guest ticket".into());
    }
    let (issued_at, expires_at) = jwt_times(&guest_token);
    DirectAnswer::Granted(DirectTicket {
        ticket,
        guest_token,
        endpoint_id: response.endpoint_id.filter(|id| !id.is_empty()),
        issued_at,
        expires_at,
    })
}

/// The `iat` and `exp` claims of a JWT, read without verifying it — the
/// peer verifies; this side only needs to know when to ask for a new one.
#[cfg(not(target_arch = "wasm32"))]
fn jwt_times(token: &str) -> (Option<std::time::SystemTime>, Option<std::time::SystemTime>) {
    use base64::Engine as _;
    let Some(payload) = token.split('.').nth(1) else { return (None, None) };
    let normalised: String = payload.chars().filter(|c| *c != '=').collect();
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(normalised) else {
        return (None, None);
    };
    let Ok(claims) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return (None, None) };
    let at = |key: &str| {
        claims
            .get(key)
            .and_then(|v| v.as_u64())
            .map(|secs| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
    };
    (at("iat"), at("exp"))
}

/// Shared by the native api thread (via `api::wait`) and the web worker
/// (awaited on the browser's event loop) — as is everything below it that
/// takes a `&Client`. One brain, two drivers.
pub(crate) async fn load_library(
    client: &Client,
    node: &LibraryNode,
) -> Result<LibraryData, ApiError> {
    Ok(match node {
        // The mode menu is static; the UI fills it in without asking.
        LibraryNode::Root => LibraryData::Artists(Vec::new()),
        LibraryNode::Artists(moods) => LibraryData::Artists(client.artists_async(*moods).await?),
        LibraryNode::Artist(artist) => {
            let mut albums = client.artist_albums_async(artist).await?;
            // The name-less bucket is this artist's loose songs, and no
            // mStream names him in its `artist`, one from before 6.28
            // nowhere: opened by its empty name alone it is every artist's
            // (library-rooms contract, clause 8).
            for loose in albums.iter_mut().filter(|a| a.name.as_deref().is_none_or(|n| n.trim().is_empty())) {
                loose.artist.get_or_insert_with(|| artist.clone());
            }
            LibraryData::Albums(albums)
        }
        LibraryNode::Albums(moods) => LibraryData::Albums(client.albums_async(*moods).await?),
        // By every selector its opener knew: the same body as the name
        // alone where it knew nothing else.
        LibraryNode::Album { name, artist, album_artist, year, .. } => {
            LibraryData::Tracks(client.album_songs_by_async(name, artist.as_deref(), album_artist.known(), *year).await?)
        }
        LibraryNode::Genres(source) => LibraryData::Genres(load_genres(client, *source).await?),
        LibraryNode::Genre(genre, source) => {
            LibraryData::Tracks(client.genre_songs_async(genre, *source).await?)
        }
        LibraryNode::Recent(moods) => songs(*moods, client.recently_added_async(RECENT_LIMIT, *moods).await?),
        LibraryNode::Rated(moods) => songs(*moods, client.rated_async(*moods).await?),
        LibraryNode::RecentlyPlayed => {
            LibraryData::Tracks(client.recently_played_async(RECENT_LIMIT).await?)
        }
        LibraryNode::MostPlayed => LibraryData::Tracks(client.most_played_async(RECENT_LIMIT).await?),
        LibraryNode::Playlists => LibraryData::Playlists(client.playlists_async().await?),
        LibraryNode::Playlist(name) => {
            LibraryData::Tracks(client.playlist_load_async(name).await?)
        }
    })
}

/// A song list's answer: the tracks alone where nothing filtered — every
/// list's shape — and each song with its match where `moods` did.
fn songs(moods: MoodFilter, songs: Vec<MoodSong>) -> LibraryData {
    if moods.is_empty() {
        LibraryData::Tracks(songs.into_iter().map(|song| song.track).collect())
    } else {
        LibraryData::Songs(songs)
    }
}

/// A Genres list of `source`'s kind — or of the other kind, asked for at
/// once, when the server says this one has none and the other has some: an
/// untagged library still lists its generated genres, and one the model
/// never ran on its tags. A server that predates the filter answered every
/// genre whatever was asked, and the list says so.
async fn load_genres(client: &Client, source: GenreSource) -> Result<GenreList, ApiError> {
    let answer = client.genre_list_async(source).await?;
    let Some(sources) = answer.sources else {
        return Ok(GenreList { genres: answer.genres, sources: None, shown: GenreSource::Both });
    };
    if let Some(other) = sources.fallback(source) {
        let answer = client.genre_list_async(other).await?;
        return Ok(GenreList { genres: answer.genres, sources: answer.sources.or(Some(sources)), shown: other });
    }
    Ok(GenreList { genres: answer.genres, sources: Some(sources), shown: source })
}

// ── Auto DJ ─────────────────────────────────────────────────────────────────

/// One turn's answer, whatever happened: the songs that passed, the cursor
/// to round-trip, and the failure or degrade the App may say out loud once
/// per lane (auto-dj contract, clauses 26 and 30–34).
#[derive(Debug, Clone)]
pub(crate) struct Picked {
    pub(crate) songs: Vec<Track>,
    pub(crate) ignore_list: Vec<u32>,
    /// Whether the pool shaped these picks — the badge's second glyph.
    pub(crate) sonic: bool,
    pub(crate) note: Option<DjNote>,
    pub(crate) pool: Option<crate::api::types::SonicReport>,
    pub(crate) failure: Option<DjFailure>,
}

impl Picked {
    fn failed(ignore_list: Vec<u32>, failure: DjFailure) -> Picked {
        Picked { songs: Vec::new(), ignore_list, sonic: false, note: None, pool: None, failure: Some(failure) }
    }
}

/// The DJ's second voice (clause 63): the shell's log on the native build,
/// where a filter that quietly does nothing would otherwise be
/// indistinguishable from one that works; the browser build has none. The
/// App's DJ and track modules log through here too.
/// The server's word on a batch of plays, as the App settles it
/// (play-reporting contract, clause 8): a batch the server calls malformed,
/// has no route for, or will never take from this caller is dropped; a
/// network failure, a server error or an expired token keeps it for the
/// next try. Every outcome is a `[stats]` line (clause 12).
pub(crate) fn plays_reported_event(
    ids: Vec<String>,
    result: Result<crate::api::types::PlaysAnswer, ApiError>,
) -> Event {
    let outcome = match result {
        Ok(answer) => {
            let mut settled: Vec<String> = answer.accepted.clone();
            settled.extend(answer.duplicates.iter().cloned());
            settled.extend(answer.rejected.iter().map(|r| r.id.clone()));
            stats_log(format!(
                "[stats] {} play(s) posted: {} accepted, {} already known, {} rejected",
                ids.len(),
                answer.accepted.len(),
                answer.duplicates.len(),
                answer.rejected.len()
            ));
            ReportOutcome::Settled(settled)
        }
        Err(ApiError::Server { status: 400, message }) => {
            stats_log(format!("[stats] the server refused a batch of {} play(s) as malformed; dropped: {message}", ids.len()));
            ReportOutcome::Dropped(message)
        }
        Err(ApiError::NotFound(why)) => {
            stats_log(format!("[stats] the server has no Stats API; {} play(s) dropped: {why}", ids.len()));
            ReportOutcome::Dropped(why)
        }
        Err(ApiError::Forbidden(why)) => {
            stats_log(format!("[stats] the server takes no plays from this caller; {} dropped: {why}", ids.len()));
            ReportOutcome::Dropped(why)
        }
        Err(e) => {
            let why = e.to_string();
            stats_log(format!("[stats] {} play(s) kept for the next try: {why}", ids.len()));
            ReportOutcome::Kept(why)
        }
    };
    Event::PlaysReported { ids, outcome }
}

/// The legacy scrobble's answer: logged, never shown (clause 10).
pub(crate) fn scrobbled_event(filepath: &str, result: Result<(), ApiError>) -> Event {
    if let Err(e) = &result {
        stats_log(format!("[stats] the thirty-second scrobble for {filepath} failed: {e}"));
    }
    Event::Scrobbled
}

/// The play reporter's own log line (play-reporting contract, clause 12).
pub(crate) fn stats_log(line: String) {
    #[cfg(not(target_arch = "wasm32"))]
    tracing::info!("{line}");
    #[cfg(target_arch = "wasm32")]
    let _ = line;
}

pub(crate) fn dj_log(line: String) {
    #[cfg(not(target_arch = "wasm32"))]
    tracing::info!("{line}");
    #[cfg(target_arch = "wasm32")]
    let _ = line;
}

/// The DJ server's name in the log: the tunnel's short form on the native
/// build, the identity itself in the browser, which has no tunnels.
fn dj_log_name(identity: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        tunnel_log_name(identity)
    }
    #[cfg(target_arch = "wasm32")]
    {
        identity.to_string()
    }
}

/// The two keys a pool is asked with, let go of together (clause 30).
const SONIC_KEYS: [&str; 2] = ["similarTo", "minSimilarity"];

/// Whether the body that went out carried the pool — the queue's badge
/// follows this, not the ask (clause 60): the learner may have dropped the
/// keys between the two.
fn sent_with_pool(body: &serde_json::Value) -> bool {
    SONIC_KEYS.iter().all(|key| body.get(*key).is_some())
}

/// A preview's lane, apart from the lane it previews (clause 53): what its
/// degrade lets go of is its own, never the running lane's pool.
const PREVIEW_LANE: u64 = 1 << 63;

fn preview_lane(epoch: u64) -> u64 {
    epoch | PREVIEW_LANE
}


/// Which keys a server will not take — learned from a `"<key>" is not
/// allowed` rejection for the rest of the process (clause 25) — and which a
/// lane has let go of after its pool failed (clause 30), by epoch, so a new
/// lane asks again. In memory only, by design: persisting "this server
/// rejected X" would outlive the upgrade that fixes it, where a process
/// lifetime is long enough to stop repeated failures and short enough to
/// notice an upgrade.
#[derive(Default)]
struct DjLearner {
    rejected: std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// By server, then by lane: a preview's lane and the running lane's
    /// never read or write each other's.
    suppressed: std::collections::HashMap<String, std::collections::HashMap<u64, std::collections::HashSet<String>>>,
    /// Seed paths a lane found gone or not analysed (clause 31, decision 29),
    /// by server, then by lane as `suppressed` is: left out of `similarTo`
    /// while the rest of the pool still goes. A pinned seed whose file went
    /// would otherwise cost every lane its sonic, silently.
    dead: std::collections::HashMap<String, std::collections::HashMap<u64, std::collections::HashSet<String>>>,
}

fn learner() -> std::sync::MutexGuard<'static, DjLearner> {
    static LEARNER: std::sync::OnceLock<std::sync::Mutex<DjLearner>> = std::sync::OnceLock::new();
    LEARNER.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

impl DjLearner {
    /// Strip what this server is known not to take, saying what went.
    fn filter(&self, identity: &str, epoch: u64, body: &mut serde_json::Value) -> Vec<String> {
        let mut dropped = Vec::new();
        let Some(map) = body.as_object_mut() else { return dropped };
        let rejected = self.rejected.get(identity);
        let suppressed = self.suppressed.get(identity).and_then(|lanes| lanes.get(&epoch));
        // The lane's dead seeds leave the pool; the pool goes whole or not
        // at all, so with none left both of its keys go.
        if let Some(dead) = self.dead.get(identity).and_then(|lanes| lanes.get(&epoch))
            && let Some(serde_json::Value::Array(seeds)) = map.get_mut("similarTo")
        {
            seeds.retain(|seed| !seed.as_str().is_some_and(|path| dead.contains(path)));
            if seeds.is_empty() {
                for key in SONIC_KEYS {
                    if map.remove(key).is_some() {
                        dropped.push(key.to_string());
                    }
                }
            }
        }
        map.retain(|key, _| {
            let gone = rejected.is_some_and(|r| r.contains(key))
                || suppressed.is_some_and(|s| s.contains(key));
            if gone {
                dropped.push(key.clone());
            }
            !gone
        });
        dropped
    }

    /// A key the server named in a rejection: never sent to it again this
    /// process. True when it is news.
    fn learn(&mut self, identity: &str, key: &str) -> bool {
        self.rejected.entry(identity.to_string()).or_default().insert(key.to_string())
    }

    /// Keys a lane lets go of — valid, but the server cannot act on them
    /// now (a pool with nothing in range, a library not yet scanned).
    fn suppress(&mut self, identity: &str, epoch: u64, keys: &[&str]) {
        let lanes = self.suppressed.entry(identity.to_string()).or_default();
        // A new lane of the running kind supersedes the old one; a
        // preview's lane sits beside whatever is running.
        lanes.retain(|lane, _| *lane & PREVIEW_LANE != 0 || *lane == epoch || epoch & PREVIEW_LANE != 0);
        let set = lanes.entry(epoch).or_default();
        for key in keys {
            set.insert((*key).to_string());
        }
    }

    /// Seeds a lane found gone or not analysed: never sent again in that
    /// lane, the rest of its pool still asked for. Lanes kept as
    /// `suppress` keeps them.
    fn mark_dead(&mut self, identity: &str, epoch: u64, paths: &[String]) {
        let lanes = self.dead.entry(identity.to_string()).or_default();
        lanes.retain(|lane, _| *lane & PREVIEW_LANE != 0 || *lane == epoch || epoch & PREVIEW_LANE != 0);
        lanes.entry(epoch).or_default().extend(paths.iter().cloned());
    }

    /// A lane takes back what it let go of: its sonic settings changed, so
    /// the pool gets another go with them. A dead seed stays dead: it
    /// would only fail again.
    fn unsuppress(&mut self, identity: &str, epoch: u64) {
        if let Some(lanes) = self.suppressed.get_mut(identity) {
            lanes.remove(&epoch);
        }
    }

    fn all_suppressed(&self, identity: &str, epoch: u64, keys: &[&str]) -> bool {
        self.suppressed
            .get(identity)
            .and_then(|lanes| lanes.get(&epoch))
            .is_some_and(|set| keys.iter().all(|k| set.contains(*k)))
    }
}

/// The sonic settings changed while a lane was picking without the pool
/// (the Sonic similarity sheet): the lane asks for it again — the record's
/// `retrySonic`.
pub(crate) fn dj_retry_sonic(identity: &str, epoch: u64) {
    learner().unsuppress(identity, epoch);
}

/// The seeds a running lane found gone or not analysed (clause 31): what
/// the App reads as rows Stay close cannot stay close to (decision 42) —
/// that lane's alone, never a Preview's (`preview_lane`). Empty for a
/// lane that found none.
pub(crate) fn dj_dead_seeds(identity: &str, epoch: u64) -> std::collections::HashSet<String> {
    learner().dead.get(identity).and_then(|lanes| lanes.get(&epoch)).cloned().unwrap_or_default()
}

/// The App's tests' stand-in for a degrade (clause 30): the lane's pool
/// let go of, as `autodj_pick` lets it go.
#[cfg(test)]
pub(crate) fn dj_suppress_pool(identity: &str, epoch: u64) {
    learner().suppress(identity, epoch, &SONIC_KEYS);
}

/// Whether a lane's pool is let go of, for the App's tests.
#[cfg(test)]
pub(crate) fn dj_pool_suppressed(identity: &str, epoch: u64) -> bool {
    learner().all_suppressed(identity, epoch, &SONIC_KEYS)
}

/// The App's tests' stand-in for a refusal found (clause 31): the seeds a
/// lane's server refused, as `autodj_pick` marks them.
#[cfg(test)]
pub(crate) fn dj_mark_dead(identity: &str, epoch: u64, paths: &[&str]) {
    let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    learner().mark_dead(identity, epoch, &paths);
}

/// The key a Joi rejection names — `"<key>" is not allowed`, its quotes
/// escaped or not, since callers may pass the raw JSON body or the message
/// already read out of it. `None` for any other message: the request then
/// failed for some other reason, and resending a smaller body would only
/// fail again with less information.
pub(crate) fn not_allowed_key(message: &str) -> Option<String> {
    let at = message.find(" is not allowed")?;
    let head = message[..at].trim_end().trim_end_matches(['"', '\\']);
    let key: String = head
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();
    let quoted = head[..head.len() - key.len()].ends_with(['"', '\\']);
    (!key.is_empty() && quoted).then_some(key)
}

/// What a refused turn means, read off the status and the body (clauses
/// 25 and 30–32).
#[derive(Debug, Clone, PartialEq)]
enum Refusal {
    /// A schema rejection naming a key: learn it and go again.
    Learn(String),
    /// The pool cannot be honoured: let it go for the lane, and say so —
    /// or not, when the user switched discovery off themselves.
    Degrade(Option<DjNote>),
    Auth,
    Network(String),
    NoMatch,
    Other(String),
}

fn classify(err: &ApiError, sonic_asked: bool) -> Refusal {
    match err {
        ApiError::Unauthorized => Refusal::Auth,
        ApiError::Network(message) => Refusal::Network(message.clone()),
        ApiError::Decode { .. } | ApiError::Config(_) => Refusal::Other(err.to_string()),
        ApiError::Forbidden(message) | ApiError::NotFound(message) | ApiError::Server { message, .. } => {
            // The body is the signal, not the status: mStream answered a
            // schema rejection with 403 up to 6.11.0 and 400 since.
            if let Some(key) = not_allowed_key(message) {
                return Refusal::Learn(key);
            }
            if sonic_asked {
                let lower = message.to_lowercase();
                if lower.contains("similarity range") {
                    return Refusal::Degrade(Some(DjNote::SonicRange));
                }
                if lower.contains("analyzed") {
                    return Refusal::Degrade(Some(DjNote::SonicUnscanned));
                }
                // Switched off server-side since the probe — the user's own
                // change, so being told is noise; a 404 is a dead seed path.
                if lower.contains("discovery is disabled") || matches!(err, ApiError::NotFound(_)) {
                    return Refusal::Degrade(None);
                }
            }
            match err {
                ApiError::Forbidden(_) => Refusal::Auth,
                ApiError::Server { status: 400, .. } => Refusal::NoMatch,
                _ => Refusal::Other(err.to_string()),
            }
        }
    }
}

/// Whether a refusal says a seed has no vector yet.
fn names_unscanned(err: &ApiError) -> bool {
    match err {
        ApiError::Forbidden(message) | ApiError::NotFound(message) | ApiError::Server { message, .. } => {
            message.to_lowercase().contains("analyzed")
        }
        _ => false,
    }
}

/// The seeds a refused pool is to be blamed on (clause 31, decision 29): the
/// one seed a 404 or an "analyzed" body came back for — the path form
/// refuses seed by seed, so a lone one is the culprit; of several, each
/// one the server refuses on its own — gone (a 404) or not analysed —
/// asked once apiece. Empty when none is found to blame, and the pool is
/// then let go of as before.
async fn dead_seeds(client: &Client, sent: &serde_json::Value, err: &ApiError) -> Vec<String> {
    let seeds: Vec<String> = sent
        .get("similarTo")
        .and_then(serde_json::Value::as_array)
        .map(|seeds| seeds.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let gone = matches!(err, ApiError::NotFound(_));
    match seeds.len() {
        0 => Vec::new(),
        1 => if gone || names_unscanned(err) { seeds } else { Vec::new() },
        _ if gone || names_unscanned(err) => {
            let mut dead = Vec::new();
            for seed in seeds {
                let alone = serde_json::json!({"similarTo": [seed], "minSimilarity": dj::SONIC_MIN_SIMILARITY});
                match client.random_songs_raw_async(alone).await {
                    Err(ApiError::NotFound(_)) => dead.push(seed),
                    Err(err) if names_unscanned(&err) => dead.push(seed),
                    _ => {}
                }
            }
            dead
        }
        _ => Vec::new(),
    }
}

/// One Auto DJ turn against the DJ's server: the ask, less whatever the
/// server is known not to take; a schema rejection learned and retried; a
/// seed that is gone or not analysed found and left out of the lane's pool
/// (clause 31); a failing pool let go of for the lane and the same pick
/// taken without it;
/// the keyword filter and the lane's pass-over over the answer, re-asked
/// with the fresh cursor when they kept everything out, five times, then
/// the last answer whole but for a song the lane passes over, while
/// anything else is left (clauses 25, 26, 30; decision 39). Never an
/// error: the App reads the failure and speaks.
pub(crate) async fn autodj_pick(client: &Client, request: &DjRequest) -> Picked {
    let identity = request.identity.as_str();
    let epoch = request.epoch;
    let name = dj_log_name(identity);
    let mut ask = request.ask.clone();
    if ask.sonic_asked() && learner().all_suppressed(identity, epoch, &SONIC_KEYS) {
        ask = ask.without_sonic();
    }
    let mut note: Option<DjNote> = None;
    // The last answer blocked in full, and whether its body carried the pool.
    let mut last: Option<(crate::api::types::RandomSongsResponse, bool)> = None;
    // A refused pool's seeds are looked into once a pick (clause 31).
    let mut probed = false;
    let mut attempts = 0;
    while attempts < 5 {
        attempts += 1;
        let mut body = match serde_json::to_value(ask.request()) {
            Ok(body) => body,
            Err(e) => return Picked::failed(ask.ignore_list, DjFailure::Server(e.to_string())),
        };
        let dropped = learner().filter(identity, epoch, &mut body);
        if !dropped.is_empty() {
            dj_log(format!("[dj] {name}: dropped for this server: {}", dropped.join(", ")));
        }
        let mut sent = body.clone();
        let mut answer = client.random_songs_raw_async(body).await;
        // The learner's loop: every pass removes one key the body carried,
        // so it ends by construction — a key the body never carried is a
        // refusal this loop cannot mend, and retrying it would run
        // unbounded (the review's nine thousand requests in two seconds).
        while let Err(err) = &answer {
            let Refusal::Learn(key) = classify(err, ask.sonic_asked()) else { break };
            if sent.get(&key).is_none() {
                break;
            }
            if learner().learn(identity, &key) {
                dj_log(format!("[dj] {name}: rejected \"{key}\" — dropping it for the rest of this session"));
            }
            let mut body = serde_json::to_value(ask.request()).unwrap_or_default();
            learner().filter(identity, epoch, &mut body);
            sent = body.clone();
            answer = client.random_songs_raw_async(body).await;
        }
        match answer {
            Ok(response) => {
                let sonic = sent_with_pool(&sent);
                // What the negatives did, one line an answer (clause 63).
                if let Some(echo) = &response.less_like {
                    let like = echo.avoided.iter().filter(|like| **like).count();
                    let threshold = echo.threshold.map_or_else(|| "—".to_string(), |t| format!("{t:.2}"));
                    dj_log(format!(
                        "[dj] {name}: lessLike used {}, ignored {}, threshold {threshold}, avoided {like} of {} (like a skip)",
                        echo.used,
                        echo.ignored,
                        echo.avoided.len()
                    ));
                }
                if response.songs.is_empty() {
                    return Picked { failure: Some(DjFailure::NoMatch), ..Picked { songs: Vec::new(), ignore_list: response.ignore_list, sonic, note, pool: response.sonic, failure: None } };
                }
                let accepted: Vec<Track> = response
                    .songs
                    .iter()
                    .filter(|t| !ask.keyword_blocked(t) && !ask.passes_over(t))
                    .cloned()
                    .collect();
                if !accepted.is_empty() {
                    return Picked { songs: accepted, ignore_list: response.ignore_list, sonic, note, pool: response.sonic, failure: None };
                }
                // Kept out in full: the fresh cursor means the next answer
                // is different candidates.
                dj_log(format!(
                    "[dj] {name}: every song of the answer was kept out — a keyword hit, or a song this lane passes over — asking again"
                ));
                ask.ignore_list = response.ignore_list.clone();
                last = Some((response, sonic));
            }
            Err(err) => match classify(&err, ask.sonic_asked()) {
                Refusal::Degrade(say) => {
                    // One seed that is gone or not analysed fails the whole
                    // pool: find it and leave it out — every one of them,
                    // when all are — rather than let the lane's sonic go
                    // with it (decision 29). The next body is built without.
                    if !probed {
                        probed = true;
                        let dead = dead_seeds(client, &sent, &err).await;
                        if !dead.is_empty() {
                            for path in &dead {
                                dj_log(format!("[dj] {name}: {path} is gone or not analysed — left out of this lane's pool"));
                            }
                            learner().mark_dead(identity, epoch, &dead);
                            continue;
                        }
                    }
                    dj_log(format!("[dj] {name}: the pool cannot be honoured ({err}) — playing without it this lane"));
                    learner().suppress(identity, epoch, &SONIC_KEYS);
                    if let Some(say) = say {
                        note = Some(say);
                    }
                    ask = ask.without_sonic();
                }
                Refusal::Auth => {
                    dj_log(format!("[dj] {name}: {err} — the session behind the DJ is no good"));
                    return Picked::failed(ask.ignore_list, DjFailure::Auth);
                }
                Refusal::Network(message) => {
                    return Picked::failed(ask.ignore_list, DjFailure::Network(message));
                }
                Refusal::NoMatch => return Picked::failed(ask.ignore_list, DjFailure::NoMatch),
                Refusal::Learn(_) | Refusal::Other(_) => {
                    dj_log(format!("[dj] {name}: random-songs failed: {err}"));
                    return Picked::failed(ask.ignore_list, DjFailure::Server(err.to_string()));
                }
            },
        }
    }
    // Every try was blocked in full: the last answer whole, rather than a
    // queue stalled forever by an over-eager filter (clause 26) — whole but
    // for a song the lane passes over, while anything else is left
    // (decision 39).
    match last {
        Some((response, sonic)) => {
            let rest: Vec<Track> = response.songs.iter().filter(|t| !ask.passes_over(t)).cloned().collect();
            Picked {
                songs: if rest.is_empty() { response.songs } else { rest },
                ignore_list: response.ignore_list,
                sonic,
                note,
                pool: response.sonic,
                failure: None,
            }
        }
        None => Picked::failed(ask.ignore_list, DjFailure::NoMatch),
    }
}

/// The turn's answer as the event the App consumes.
pub(crate) fn pick_event(picked: Picked, request: &DjRequest) -> Event {
    Event::AutoDjPick {
        epoch: request.epoch,
        songs: picked.songs,
        ignore_list: picked.ignore_list,
        sonic: picked.sonic,
        note: picked.note,
        failure: picked.failure,
    }
}

/// Take several picks in a row without committing to any of them, feeding
/// each back into the next call's cooldown and cursor so the sample shows
/// variety rather than the same track three times (clause 53).
pub(crate) async fn autodj_sample(
    client: &Client,
    request: &DjRequest,
    count: usize,
) -> Result<Event, ApiError> {
    let mut scratch = request.clone();
    scratch.ask.opener = false;
    // Its own lane: a pool this preview cannot honour is let go of here
    // and nowhere else — the running lane keeps asking for its pool.
    scratch.epoch = preview_lane(request.epoch);
    let mut tracks: Vec<Track> = Vec::new();
    let mut pool = None;
    let mut note = None;
    for _ in 0..count {
        let picked = autodj_pick(client, &scratch).await;
        pool = picked.pool.clone().or(pool);
        note = note.or(picked.note.clone());
        if let Some(failure) = picked.failure {
            // A sample that finds nothing is an answer, not an error: it is
            // exactly what a too-tight setting looks like.
            note = note.or(Some(DjNote::PreviewFailed(failure)));
            break;
        }
        let Some(track) = picked.songs.into_iter().next() else { break };
        scratch.ask.ignore_list = picked.ignore_list;
        if let Some(artist) = track.metadata.artist.clone() {
            scratch.ask.recent_artists.insert(0, artist);
        }
        if tracks.iter().any(|t: &Track| t.filepath == track.filepath) {
            break; // the pool is exhausted; more calls would repeat
        }
        tracks.push(track);
    }
    Ok(Event::AutoDjSample { tracks, pool, note })
}

/// What the DJ's server offers (clause 19): its layered `/api/` — version,
/// discovery and readiness, libraries — or, on a server that answers only
/// the flat ping, the flags and libraries alone.
pub(crate) async fn dj_probe(client: &Client) -> Option<DjServerInfo> {
    match client.layered_info_async().await {
        Ok(info) => Some(DjServerInfo {
            version: info.server,
            discovery: info.features.discovery,
            discovery_ready: info.features.discovery_ready,
            libraries: info.user.vpaths,
            mood_filters: info.features.mood_filters,
            auto_dj: Some(info.features.auto_dj),
        }),
        // A server that answers only the flat ping predates `lessLike`
        // (mStream #1108 came long after the layered `/api/`).
        Err(_) => client.ping_async().await.ok().map(|ping| DjServerInfo {
            version: None,
            discovery: ping.discovery,
            discovery_ready: None,
            libraries: ping.vpaths,
            mood_filters: ping.mood_filters,
            auto_dj: Some(0),
        }),
    }
}

// ── The Discover room (discovery-page contract) ─────────────────────────────

/// The probe's reading of a ping: the sonic path's flag and the Discover
/// room's gate, both from one GET.
pub(crate) fn probe_event(ping: &Ping) -> Event {
    let caps = crate::api::types::Capabilities::from(ping);
    Event::DiscoveryProbe { available: ping.discovery_path, taste: caps.taste() }
}

/// One part of the room's answer. Only a 401 fails as an error (the
/// session is no good); a 403 and every other failure are the answer's.
pub(crate) async fn taste(
    client: &Client,
    seq: u64,
    generation: u64,
    part: TastePart,
    body: &TasteRequest,
) -> Result<Event, ApiError> {
    let answer = match client.taste_async(body).await {
        Ok(response) => Ok(Box::new(response)),
        Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
        Err(ApiError::Forbidden(_)) => Err(TasteFailure::Forbidden),
        Err(e) => Err(TasteFailure::Failed(e.to_string())),
    };
    Ok(Event::Taste { seq, generation, part, answer })
}

/// What a [`ApiCmd::TasteAlbum`] asks, carried back on its event.
pub(crate) struct TasteAlbumAsk {
    pub name: String,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub peer: Option<i64>,
    pub play: bool,
}

/// An album row's `[+]` (clause 61): its songs, asked by name alone as the
/// Albums room asks (the 2026-10-05 log). A connected server's album asks
/// by name and its track artist through a client aimed at that server, and
/// any failure there — a 401 among them, which is the peer's word and not
/// the session's — is `None`: the App queues the rows that matched.
pub(crate) async fn taste_album(client: &Client, ask: TasteAlbumAsk, generation: u64) -> Result<Event, ApiError> {
    let TasteAlbumAsk { name, artist, album_artist, peer, play } = ask;
    let answer = match (&peer, &album_artist) {
        // A connected server's compilation: by its album artist alone, so
        // every song of it comes back whoever sings it (the 2026-10-19 log).
        (Some(_), Some(credit)) => client.album_songs_by_async(&name, None, Some(credit), None).await,
        _ => {
            let asked = if peer.is_some() { artist.clone() } else { None };
            let node = LibraryNode::album(name.clone(), asked);
            match load_library(client, &node).await {
                Ok(LibraryData::Tracks(tracks)) => Ok(tracks),
                Ok(_) => Err(ApiError::Config("not an album listing".into())),
                Err(e) => Err(e),
            }
        }
    };
    let tracks = match answer {
        Ok(tracks) => Some(tracks),
        Err(ApiError::Unauthorized) if peer.is_none() => return Err(ApiError::Unauthorized),
        Err(_) => None,
    };
    Ok(Event::TasteAlbum { generation, tracks, name, artist, album_artist, peer, play })
}

// ── The Discover room's plug-ins (discovery-page clauses 100–149) ──────────
//
// The shapers both workers share: a 401 is the session's (it goes out as
// `Event::Unauthorized` like any read's); every other failure is the
// room's, in the server's words (`PluginFailure`).

fn plugin_result<T>(result: Result<T, ApiError>) -> Result<Result<T, PluginFailure>, ApiError> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(ApiError::Unauthorized) => Err(ApiError::Unauthorized),
        Err(e) => Ok(Err(PluginFailure::of(&e))),
    }
}

/// The gate's two reads (clause 101): the listing, then the destination —
/// asked only when the copy plug-in is listed and jobs are allowed, since
/// nothing else reads it.
pub(crate) async fn keep_gate(client: &Client, generation: u64) -> Result<Event, ApiError> {
    let plugins = plugin_result(client.discovery_plugins_async().await)?;
    let destination = match &plugins {
        Ok(listing) if listing.copies(JobScope::Song) => {
            Some(plugin_result(client.collection_destination_async().await)?.map(Box::new))
        }
        _ => None,
    };
    Ok(Event::KeepGate { generation, plugins: plugins.map(Box::new), destination })
}

pub(crate) async fn jobs_lookup(
    client: &Client,
    seq: u64,
    generation: u64,
    recs: &[serde_json::Value],
) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_jobs_lookup_batch_async(recs).await)?;
    Ok(Event::JobsLookup { seq, generation, answer })
}

pub(crate) async fn jobs(client: &Client, seq: u64, generation: u64) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_jobs_async(None, None).await)?;
    Ok(Event::Jobs { seq, generation, answer: answer.map(Box::new) })
}

/// What one start sends: the plug-in, the row unchanged, the scope and
/// the place shown ([`ApiCmd::JobStart`]).
pub(crate) struct JobStartAsk<'a> {
    pub plugin: &'a str,
    pub rec: &'a serde_json::Value,
    pub scope: JobScope,
    pub destination: Option<Option<&'a CollectionDestination>>,
    /// A folder copy's landing (none: the mirror).
    pub landing: Option<&'a JobLanding>,
}

/// A start; the server's 409 `destination_changed` is the room's failure
/// to word (clause 146), the place in force now with it.
pub(crate) async fn job_start(client: &Client, ticket: u64, generation: u64, ask: JobStartAsk<'_>) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_job_start_async(ask.plugin, ask.rec, Some(ask.scope), ask.destination, ask.landing).await)?;
    let answer = answer.and_then(|started| match started {
        JobStartAnswer::Started(started) => Ok(started),
        JobStartAnswer::DestinationChanged(now) => Err(PluginFailure::DestinationChanged(now)),
    });
    Ok(Event::JobStarted { ticket, generation, answer })
}

pub(crate) async fn destination_read(client: &Client, seq: u64, generation: u64) -> Result<Event, ApiError> {
    let answer = plugin_result(client.collection_destination_async().await)?;
    Ok(Event::DestinationRead { seq, generation, answer: answer.map(Box::new) })
}

pub(crate) async fn destination_save(
    client: &Client,
    seq: u64,
    generation: u64,
    destination: Option<&CollectionDestination>,
) -> Result<Event, ApiError> {
    let answer = plugin_result(client.collection_destination_save_async(destination).await)?;
    Ok(Event::DestinationSaved { seq, generation, answer: answer.map(Box::new) })
}

/// A folder's own folders, by name in the server's order — a file is no
/// place to land in.
pub(crate) async fn destination_folders(client: &Client, seq: u64, generation: u64, path: String) -> Result<Event, ApiError> {
    let answer = plugin_result(client.file_explorer_async(&path).await)?;
    let answer = answer.map(|listing| listing.directories.into_iter().map(|d| d.name).filter(|n| !n.is_empty()).collect());
    Ok(Event::DestinationFolders { seq, generation, path, answer })
}

pub(crate) async fn job_cancel(client: &Client, generation: u64, id: i64) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_job_cancel_async(id).await)?;
    Ok(Event::JobCancelled { generation, id, answer })
}

pub(crate) async fn jobs_clear(client: &Client, generation: u64) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_jobs_clear_async().await)?;
    Ok(Event::JobsCleared { generation, answer: answer.map(|cleared| cleared.removed) })
}

pub(crate) async fn plugin_links(
    client: &Client,
    seq: u64,
    generation: u64,
    plugin: &str,
    rec: &serde_json::Value,
) -> Result<Event, ApiError> {
    let answer = plugin_result(client.plugin_links_async(plugin, rec).await)?;
    Ok(Event::PluginLinks { seq, generation, answer })
}

/// The Keep modal's sizes (clause 106), each read optional: the album's
/// songs on the connected server asked with the copy's own selectors (a
/// compilation by its album artist, else by its track artist and year; a
/// browse song whose album's credit is not known by its name and year
/// alone), the artist's albums there, and the artist's albums in the user's own
/// library. `peer` is `None` where the connected server cannot be reached
/// from here (the browser build): its sizes stay unknown.
pub(crate) async fn keep_facts(peer: Option<&Client>, local: &Client, ask: &KeepFactsAsk) -> KeepFacts {
    let artist = ask.artist.as_deref().filter(|a| !a.trim().is_empty());
    let album = ask.album.as_deref().filter(|a| !a.trim().is_empty());
    let mut facts = KeepFacts::default();
    if let (Some(peer), Some(album)) = (peer, album) {
        let songs = match ask.album_artist.as_deref() {
            Some(credit) => peer.album_songs_by_async(album, None, Some(credit), ask.year).await,
            None if ask.whole => peer.album_songs_by_async(album, None, None, ask.year).await,
            None => peer.album_songs_by_async(album, artist, None, ask.year).await,
        };
        facts.album_songs = songs.ok().map(|tracks| tracks.iter().map(KeepSong::of).collect());
    }
    if let Some(artist) = artist {
        if let Some(peer) = peer.filter(|_| !ask.listed) {
            facts.peer_albums = peer.artist_album_rows_async(artist).await.ok();
        }
        if !ask.own_away {
            facts.local_albums = local.artist_album_rows_async(artist).await.ok();
        }
    }
    // A folder's files, once (keep-a-copy spec §6.5.4): never on a page
    // view, only with its window.
    if let (Some(peer), Some(folder)) = (peer, ask.folder.as_deref()) {
        facts.folder_files = peer.file_explorer_recursive_async(folder).await.ok();
    }
    facts
}

/// How many neighbours the panel asks for. Deep enough to browse, short
/// enough that the tail is still relevant rather than noise.
const DISCOVER_LIMIT: u32 = 40;

/// The songs that sound like `seed`.
///
/// The route has three non-answers — the feature is off, the seed hasn't
/// been embedded yet, or nothing is close. None is a failure, so each gets a
/// sentence and an empty list rather than an error.
pub(crate) async fn discover(client: &Client, seed: &Track, generation: u64) -> Result<Event, ApiError> {
    let answer = |tracks, note: Option<&str>| Event::Discover {
        tracks,
        note: note.map(str::to_string),
        seed: seed.filepath.clone(),
        generation,
    };
    let Some(found) = client.similar_tracks_async(&seed.filepath, DISCOVER_LIMIT).await? else {
        return Ok(answer(Vec::new(), Some("discovery is switched off on this server")));
    };
    let note = if found.not_analyzed {
        Some("this track hasn't been analysed yet")
    } else if found.results.is_empty() {
        Some("nothing in your library sounds like this")
    } else {
        None
    };
    Ok(answer(found.results, note))
}

/// Fetch a journey and translate the ways it can legitimately come up short
/// into something worth reading.
pub(crate) async fn journey(
    client: &Client,
    start: &str,
    end: &str,
    length: u32,
) -> Result<Event, ApiError> {
    let answer = |stops, note, issue| Event::Journey { start: start.into(), end: end.into(), length, stops, note, issue };
    let Some(response) = client.journey_async(start, end, length).await? else {
        // Gated on `discoveryPath`, so this only happens if the server was
        // reconfigured since the ping. The 403 deliberately reads the same
        // for "switched off" and "nothing scanned yet"; the app follows up
        // with [`ApiCmd::DiscoveryProbe`] before naming a reason.
        return Ok(answer(Vec::new(), None, JourneyIssue::Disabled));
    };

    let note = journey_note(&response, length);
    // An arc that couldn't be plotted has no stops worth showing; the note
    // carries the whole answer.
    let issue = if response.not_analyzed.any() {
        JourneyIssue::NotAnalyzed
    } else {
        JourneyIssue::None
    };
    let stops = if response.not_analyzed.any() { Vec::new() } else { response.results };
    Ok(answer(stops, note, issue))
}

/// What, if anything, needs saying about a journey the server returned.
///
/// Every case here is one the route produces deliberately — an unanalysed
/// end, two identical seeds, a library that ran out of visible waypoints —
/// so none of them is an error, and each deserves its own sentence.
pub(crate) fn journey_note(
    response: &crate::api::types::JourneyResponse,
    asked: u32,
) -> Option<String> {
    if response.not_analyzed.any() {
        return Some(format!(
            "{} been analysed yet — the discovery worker gets to it in its own time",
            response.not_analyzed.which()
        ));
    }
    let got = response.results.len();
    if got == 2 && asked > 2 {
        // There is no arc between a point and itself: identical seeds (or
        // duplicate copies of one recording) short-circuit to just the ends.
        return Some("those are the same track — nothing to travel through".to_string());
    }
    if (got as u32) < asked {
        return Some(format!("the library ran out at {got} of {asked} stops"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dial can give up half a minute after its tunnel was let go. Where the
    /// server had been picked again by then, it took the next dial's tunnel
    /// down with it: the port answered nothing, and all that was asked of the
    /// server failed.
    #[test]
    fn a_dial_given_up_late_leaves_the_next_ones_tunnel_alone() {
        let tunnels = TunnelTable::default();
        let gives_up = |dial| dial_over(&tunnels, "a".into(), dial, Err(iroh_tunnel::DialError::Local("no answer".into())));
        lock(&tunnels).slots.insert("a".into(), TunnelSlot { tunnel: None, dialling: Some(2), given: (0, 0) });
        assert!(gives_up(1).is_none());
        assert_eq!(lock(&tunnels).slots["a"].dialling, Some(2));
        assert!(matches!(gives_up(2), Some(Event::TunnelFailed { rejected: false, .. })));
        assert!(gives_up(2).is_none() && lock(&tunnels).slots.is_empty());
    }

    /// The numbers are given where a tunnel is asked for: each dial has its
    /// own, and a second ask while one is out sends none.
    #[test]
    fn every_dial_has_a_number_of_its_own() {
        let tunnels: Arc<TunnelTable> = Arc::default();
        let (tx, rx) = std::sync::mpsc::channel();
        for dials in [1, 2] {
            open_tunnel(&tunnels, "a".into(), "no code at all".into(), tx.clone());
            assert!(matches!(rx.recv_timeout(Duration::from_secs(20)), Ok(Event::TunnelFailed { .. })));
            let table = lock(&tunnels);
            assert_eq!((table.dials, table.slots.len()), (dials, 0));
        }
        lock(&tunnels).slots.insert("a".into(), TunnelSlot { tunnel: None, dialling: Some(2), given: (0, 0) });
        open_tunnel(&tunnels, "a".into(), "no code at all".into(), tx);
        assert_eq!(lock(&tunnels).dials, 2);
    }

    /// A connected server that refused one ticket and then the next, both
    /// between two looks at its tunnel, was refused all along to the eye: the
    /// second passed for good, nobody asked for another, and every read went
    /// into a tunnel that dialled no more.
    #[test]
    fn a_status_is_told_again_after_another_ticket_and_of_another_tunnel() {
        let (refused, connected) = (iroh_tunnel::STATUS_REJECTED, iroh_tunnel::STATUS_CONNECTED);
        let seen = |given, status, path| Sample { given, status, path };
        let before = seen((1, 0), refused, 0);
        assert_eq!(news(None, before), (true, true), "the first look");
        assert_eq!(news(Some(before), before), (false, false));
        assert_eq!(news(Some(before), seen((1, 1), refused, 0)), (true, false), "refused again");
        assert_eq!(news(Some(before), seen((1, 1), connected, 1)), (true, true));
        assert_eq!(news(Some(before), seen((1, 0), refused, 1)), (false, true));
        assert_eq!(news(Some(before), seen((2, 0), refused, 0)), (true, true), "another tunnel, whose path was not told");
    }

    /// A command prints whole, and with it went the password typed, or the
    /// code that opens a server.
    #[test]
    fn a_command_prints_no_password_and_no_code() {
        let (server, id) = ("http://attic.local:3000".to_string(), "mstream+iroh://abc".to_string());
        let commands = [
            ApiCmd::Login {
                server: server.clone(),
                identity: server,
                username: "alice".into(),
                password: "hush \"hush\"".into(),
                self_signed: false,
                local_token: None,
                peer: None,
            },
            ApiCmd::TunnelOpen { id: id.clone(), credential: "mstr1:hush".into() },
            ApiCmd::TunnelCredential { id, credential: "mstrfedg1:hush".into() },
        ];
        for command in commands {
            let printed = format!("{command:?}");
            assert!(printed.contains("***") && !printed.contains("hush"), "{printed}");
        }
    }

    // ── The Discover room's plug-ins (discovery-page clauses 100–149) ──────

    mod keep {
        use super::*;
        use crate::api::tests::{canned_server_bodies, json_reply, seen_json};
        use crate::api::types::JobScope;

        fn client(port: u16) -> Client {
            Client::new(&format!("http://127.0.0.1:{port}")).unwrap()
        }

        #[test]
        fn the_gate_asks_the_destination_only_behind_the_copy_plugin() {
            let listing = |allowed: bool| {
                json_reply("200 OK", serde_json::json!({ "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"] }], "jobs": { "allowed": allowed } }))
            };
            let (port, seen) = canned_server_bodies(vec![
                listing(true),
                json_reply("200 OK", serde_json::json!({ "destination": null, "libraries": [] })),
                listing(false),
            ]);
            let c = client(port);
            match crate::api::wait(keep_gate(&c, 4)).unwrap() {
                Event::KeepGate { generation: 4, plugins: Ok(p), destination: Some(Ok(d)) } => {
                    assert!(p.copies(JobScope::Song));
                    assert!(d.destination.is_none(), "the server's word: nowhere to copy to");
                }
                other => panic!("{other:?}"),
            }
            assert!(seen_json(&seen).0.starts_with("GET /api/v1/discovery/plugins "));
            assert!(seen_json(&seen).0.starts_with("GET /api/v1/discovery/collection/destination "));
            match crate::api::wait(keep_gate(&c, 4)).unwrap() {
                Event::KeepGate { plugins: Ok(_), destination: None, .. } => {}
                other => panic!("jobs refused: no destination asked: {other:?}"),
            }
        }

        #[test]
        fn a_changed_destination_is_the_rooms_failure_and_the_folders_keep_their_names() {
            let changed = json_reply("409 Conflict", serde_json::json!({ "error": "destination_changed", "message": "moved",
                "destination": { "vpath": "music", "base": "", "layout": "{{ARTIST}}/{{ALBUM}}", "source": "default" } }));
            let (port, seen) = canned_server_bodies(vec![
                changed,
                json_reply("200 OK", serde_json::json!({ "path": "/copies/", "directories": [{ "name": "from-peers" }, { "name": "" }], "files": [{ "name": "x.mp3" }] })),
                json_reply("200 OK", serde_json::json!({ "destination": null, "libraries": [] })),
            ]);
            let c = client(port);
            let shown = CollectionDestination { vpath: "copies".into(), ..CollectionDestination::default() };
            let ask = JobStartAsk { plugin: "federation-copy", rec: &serde_json::json!({ "title": "x" }), scope: JobScope::Song, destination: Some(Some(&shown)), landing: None };
            match crate::api::wait(job_start(&c, 3, 4, ask)).unwrap() {
                Event::JobStarted { ticket: 3, generation: 4, answer: Err(PluginFailure::DestinationChanged(Some(Some(now)))) } => assert_eq!(now.vpath, "music"),
                other => panic!("{other:?}"),
            }
            assert_eq!(seen_json(&seen).1["destination"], serde_json::json!({ "vpath": "copies", "base": "", "layout": "" }));
            match crate::api::wait(destination_folders(&c, 5, 4, "/copies".into())).unwrap() {
                Event::DestinationFolders { seq: 5, path, answer: Ok(names), .. } => {
                    assert_eq!((path.as_str(), names), ("/copies", vec!["from-peers".to_string()]), "folders only, named");
                }
                other => panic!("{other:?}"),
            }
            assert_eq!(seen_json(&seen).1["directory"], "/copies");
            match crate::api::wait(destination_save(&c, 6, 4, None)).unwrap() {
                Event::DestinationSaved { seq: 6, answer: Ok(view), .. } => assert!(view.destination.is_none()),
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn a_401_is_the_sessions_and_every_other_failure_the_rooms() {
            let (port, _seen) = canned_server_bodies(vec![
                json_reply("401 Unauthorized", serde_json::json!({ "error": "Authentication Error" })),
                json_reply("500 Internal Server Error", serde_json::json!({ "error": "boom" })),
            ]);
            let c = client(port);
            assert!(matches!(crate::api::wait(jobs(&c, 1, 2)), Err(ApiError::Unauthorized)));
            match crate::api::wait(jobs(&c, 1, 2)).unwrap() {
                Event::Jobs { seq: 1, generation: 2, answer: Err(PluginFailure::Refused { status: 500, words }) } => assert_eq!(words, "boom"),
                other => panic!("{other:?}"),
            }
        }

        #[test]
        fn the_sizes_are_asked_with_the_copys_own_selectors() {
            // A compilation: its songs by the album artist; the artist's
            // albums there and here.
            let (peer_port, peer_seen) = canned_server_bodies(vec![
                json_reply("200 OK", serde_json::json!([
                    { "filepath": "a.mp3", "metadata": { "artist": "Peer Kim", "artist-display": "Peer Kim feat. Lou", "year": 2020, "genres": ["Hip-Hop"] } },
                    { "filepath": "b.mp3", "metadata": { "artist": " ", "year": 0, "genres": [] } },
                    { "filepath": "c.mp3", "metadata": { "artist": "Peer Kim", "artist-display": " ", "genres": ["Hip-Hop", "Rap"] } },
                    { "filepath": "d.mp3", "metadata": { "artist-display": "Peer Lou", "genres": ["Rock", " "] } }
                ])),
                json_reply("200 OK", serde_json::json!({ "albums": [{ "name": "Mixtape Vol 1", "album_artist": "Various Artists", "artists": ["Peer Kim"], "compilation": 1 }] })),
            ]);
            let (own_port, own_seen) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!({ "albums": [] }))]);
            let ask = KeepFactsAsk {
                album: Some("Mixtape Vol 1".into()),
                artist: Some("Peer Kim".into()),
                album_artist: Some("Various Artists".into()),
                year: Some(2020),
                ..Default::default()
            };
            let facts = crate::api::wait(async { Ok::<_, ApiError>(keep_facts(Some(&client(peer_port)), &client(own_port), &ask).await) }).unwrap();
            // Each song's own tags, as a copy files it: the ARTIST tag as
            // written ("feat." and all), else the primary artist; a genre only
            // where the listing names one — a tag the library split in two
            // ("Hip-Hop/Rap") lands under neither; a blank artist, a zero year
            // and no genre are none.
            let song = |filepath: &str, artist: Option<&str>, year: Option<i32>, genre: Option<&str>| KeepSong {
                filepath: filepath.into(),
                artist: artist.map(str::to_string),
                year,
                genre: genre.map(str::to_string),
                ..Default::default()
            };
            assert_eq!(
                facts.album_songs,
                Some(vec![
                    song("a.mp3", Some("Peer Kim feat. Lou"), Some(2020), Some("Hip-Hop")),
                    song("b.mp3", None, None, None),
                    song("c.mp3", Some("Peer Kim"), None, None),
                    song("d.mp3", Some("Peer Lou"), None, Some("Rock")),
                ])
            );
            assert!(facts.peer_albums.as_ref().is_some_and(|a| a[0].compilation));
            assert_eq!(facts.local_albums.map(|a| a.len()), Some(0));
            let (line, body) = seen_json(&peer_seen);
            assert!(line.starts_with("POST /api/v1/db/album-songs "), "{line}");
            assert_eq!(body, serde_json::json!({ "album": "Mixtape Vol 1", "album_artist": "Various Artists", "year": 2020 }));
            assert_eq!(seen_json(&peer_seen).1, serde_json::json!({ "artist": "Peer Kim" }));
            assert_eq!(seen_json(&own_seen).1, serde_json::json!({ "artist": "Peer Kim" }));
            // No connected server to ask (the browser build): its sizes stay unknown.
            let (own_port, _) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!({ "albums": [{ "name": "One" }] }))]);
            let facts = crate::api::wait(async { Ok::<_, ApiError>(keep_facts(None, &client(own_port), &ask).await) }).unwrap();
            assert_eq!((facts.album_songs, facts.peer_albums.is_none(), facts.local_albums.map(|a| a.len())), (None, true, Some(1)));
            // The own server out of reach: the session is a connected one,
            // whose albums are not the user's.
            let (peer_port, _) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!({ "albums": [{ "name": "One" }] }))]);
            let away = KeepFactsAsk { artist: Some("Peer Kim".into()), listed: true, own_away: true, ..Default::default() };
            let facts = crate::api::wait(async { Ok::<_, ApiError>(keep_facts(None, &client(peer_port), &away).await) }).unwrap();
            assert_eq!(facts, KeepFacts::default());
            // A browse song whose album's credit is not known: its album's
            // songs by name and year alone, never narrowed by its artist
            // (keep-a-copy spec §4.1.3, rule 1).
            let (peer_port, peer_seen) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!([])), json_reply("200 OK", serde_json::json!({ "albums": [] }))]);
            let (own_port, _) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!({ "albums": [] }))]);
            let whole = KeepFactsAsk { album: Some("Split Series".into()), artist: Some("Boukmanflow".into()), year: Some(2022), whole: true, ..Default::default() };
            crate::api::wait(async { Ok::<_, ApiError>(keep_facts(Some(&client(peer_port)), &client(own_port), &whole).await) }).unwrap();
            assert_eq!(seen_json(&peer_seen).1, serde_json::json!({ "album": "Split Series", "year": 2022 }));
        }

        #[test]
        fn a_compilations_album_is_queued_by_its_album_artist() {
            let (port, seen) = canned_server_bodies(vec![json_reply("200 OK", serde_json::json!([{ "filepath": "a.mp3" }]))]);
            let ask = TasteAlbumAsk { name: "Mixtape Vol 1".into(), artist: None, album_artist: Some("Various Artists".into()), peer: Some(3), play: true };
            match crate::api::wait(taste_album(&client(port), ask, 9)).unwrap() {
                Event::TasteAlbum { tracks: Some(tracks), album_artist: Some(credit), peer: Some(3), play: true, .. } => {
                    assert_eq!((tracks.len(), credit.as_str()), (1, "Various Artists"));
                }
                other => panic!("{other:?}"),
            }
            assert_eq!(seen_json(&seen).1, serde_json::json!({ "album": "Mixtape Vol 1", "album_artist": "Various Artists" }));
        }

        #[test]
        fn every_plugin_command_asks_its_own_server_and_the_facts_build_their_own() {
            let parent = crate::tui::app::Reach {
                base: "http://parent:3000".into(),
                token: Some("tok".into()),
                self_signed: false,
                peer: None,
                local_token: None,
                compressed_art: false,
            };
            let peer = crate::tui::app::Reach { peer: Some(3), compressed_art: true, ..parent.clone() };
            let commands = |reach: Option<crate::tui::app::Reach>| {
                vec![
                    ApiCmd::KeepGate { generation: 1, reach: reach.clone() },
                    ApiCmd::JobsLookup { seq: 1, generation: 1, reach: reach.clone(), recs: vec![] },
                    ApiCmd::Jobs { seq: 1, generation: 1, reach: reach.clone() },
                    ApiCmd::JobStart {
                        ticket: 1,
                        generation: 1,
                        reach: reach.clone(),
                        plugin: "federation-copy".into(),
                        rec: Box::new(serde_json::json!({})),
                        scope: JobScope::Album,
                        destination: None,
                        landing: None,
                    },
                    ApiCmd::DestinationRead { seq: 1, generation: 1, reach: reach.clone() },
                    ApiCmd::DestinationSave { seq: 1, generation: 1, reach: reach.clone(), destination: None },
                    ApiCmd::DestinationFolders { seq: 1, generation: 1, reach: reach.clone(), path: "/copies".into() },
                    ApiCmd::JobCancel { generation: 1, reach: reach.clone(), id: 2 },
                    ApiCmd::JobsClear { generation: 1, reach: reach.clone() },
                    ApiCmd::PluginLinks { seq: 1, generation: 1, reach: reach.clone(), plugin: "links".into(), rec: Box::new(serde_json::json!({})) },
                ]
            };
            // The session while it is the user's own server; that server's
            // reach while one of its connected servers is browsed.
            for cmd in commands(None) {
                assert_eq!(cmd.reach(), None, "{cmd:?}");
            }
            for cmd in commands(Some(parent.clone())) {
                assert_eq!(cmd.reach(), Some(&parent), "{cmd:?}");
            }
            // The facts build both of their clients themselves.
            let facts = ApiCmd::KeepFacts { seq: 1, generation: 1, reach: Some(peer.clone()), own: Some(parent.clone()), ask: Box::new(KeepFactsAsk::default()) };
            assert_eq!(facts.reach(), None);
            // A folder's tags are the connected server's; the album page's
            // credit is the browsed server's own read; the own server's ping
            // asks that server.
            assert_eq!(ApiCmd::KeepFolderTags { seq: 1, generation: 1, reach: Some(peer.clone()), filepaths: vec![] }.reach(), Some(&peer));
            assert_eq!(ApiCmd::AlbumCredit { seq: 1, generation: 1, artist: "Boukmanflow".into() }.reach(), None);
            assert_eq!(ApiCmd::OwnPing { server: "http://parent:3000".into(), reach: parent.clone() }.reach(), Some(&parent));
        }
    }

    #[test]
    fn the_probe_reads_both_rooms_flags_off_one_ping() {
        let ping = Ping { discovery: true, discovery_path: true, discovery_taste: 1, ..Ping::default() };
        assert!(matches!(probe_event(&ping), Event::DiscoveryProbe { available: true, taste: true }));
        let ping = Ping { discovery: true, discovery_path: true, ..Ping::default() };
        assert!(matches!(probe_event(&ping), Event::DiscoveryProbe { available: true, taste: false }));
    }

    /// A peer session's covers are the peer's compressed rendition over
    /// either transport: the direct Connect names the peer only by its
    /// identity, so that is what marks it (the review's direct-tunnel gap).
    #[test]
    fn a_peer_sessions_covers_ask_the_compressed_rendition_over_either_transport() {
        let pid = crate::config::peer_identity("http://parent:3000", 7);
        // Through the parent's proxies.
        let proxied = aim_session(Client::new("http://parent:3000").unwrap(), &pid, Some(7));
        assert_eq!(proxied.art_url("c.jpg", true).unwrap(), "http://parent:3000/api/v1/federation/peers/7/art/c.jpg?compress=l");
        // Over the peer's own tunnel: no `peer`, the bridge's token after.
        let direct = aim_session(Client::new("http://127.0.0.1:5000").unwrap(), &pid, None).with_local_token(Some("lt".into()));
        assert_eq!(direct.art_url("c.jpg", true).unwrap(), "http://127.0.0.1:5000/album-art/c.jpg?compress=l&__lt=lt");
        // A server of the user's own keeps its full-size cover.
        let own = aim_session(Client::new("http://parent:3000").unwrap(), "http://parent:3000", None);
        assert_eq!(own.art_url("c.jpg", false).unwrap(), "http://parent:3000/album-art/c.jpg");
    }

    fn play(url: &str) -> AudioCmd {
        AudioCmd::Play { url: url.to_string(), duration_hint: None }
    }

    fn ended(name: &str) -> Option<Passing> {
        Some(Passing::Ended(name.to_string()))
    }

    #[test]
    fn a_track_running_out_is_an_end_even_though_starting_it_took_a_command() {
        let mut watch = EndWatch::default();
        watch.note(&play("http://x/a.mp3"));
        assert_eq!(watch.observe("http://x/a.mp3"), None, "it is playing, not ending");
        assert_eq!(
            watch.observe(""),
            ended("http://x/a.mp3"),
            "and then it ran out on its own, under its own name"
        );
    }

    #[test]
    fn swapping_tracks_never_looks_like_an_ending_or_a_handover() {
        let mut watch = EndWatch::default();
        watch.note(&play("http://x/a.mp3"));
        watch.observe("http://x/a.mp3");

        // The engine decodes the next source before it drops the old sink, so
        // the polls either side of a skip both see a file loaded — and the
        // swap this thread performed itself must not read as the engine
        // moving on alone.
        watch.note(&play("http://x/b.mp3"));
        assert_eq!(watch.observe("http://x/b.mp3"), None);
        // Pausing and seeking leave the source exactly where it was.
        watch.note(&AudioCmd::Pause);
        assert_eq!(watch.observe("http://x/b.mp3"), None);
        watch.note(&AudioCmd::Seek(30.0));
        assert_eq!(watch.observe("http://x/b.mp3"), None);

        assert_eq!(
            watch.observe(""),
            ended("http://x/b.mp3"),
            "and the track swapped in ends under its own name, not the one before it"
        );
    }

    #[test]
    fn stopping_is_not_an_ending_but_it_only_answers_for_itself() {
        let mut watch = EndWatch::default();
        watch.note(&play("http://x/a.mp3"));
        watch.observe("http://x/a.mp3");

        // Silence that was asked for must not walk the queue on.
        watch.note(&AudioCmd::Stop);
        assert_eq!(watch.observe(""), None);

        // A stop that lands with nothing playing has no transition to explain
        // — and it is exactly what the app sends when the queue runs out. It
        // must not still be answering for a track started long afterwards.
        watch.note(&AudioCmd::Stop);
        assert_eq!(watch.observe(""), None);
        watch.note(&play("http://x/b.mp3"));
        watch.observe("http://x/b.mp3");
        assert_eq!(
            watch.observe(""),
            ended("http://x/b.mp3"),
            "a later track still ends on its own"
        );
    }

    #[test]
    fn a_source_change_nobody_asked_for_is_a_handover() {
        let mut watch = EndWatch::default();
        watch.note(&play("http://x/a.mp3"));
        watch.observe("http://x/a.mp3");

        // No command in between: the engine blended into the announced next
        // on its own, and the UI must be told whose cursor to move.
        assert_eq!(
            watch.observe("http://x/b.mp3"),
            Some(Passing::HandedOver {
                from: "http://x/a.mp3".to_string(),
                to: "http://x/b.mp3".to_string(),
            })
        );
        // The blended-into track then runs out like any other.
        assert_eq!(watch.observe(""), ended("http://x/b.mp3"));
    }

    #[test]
    fn a_play_that_failed_cannot_excuse_a_later_handover() {
        let mut watch = EndWatch::default();
        watch.note(&play("http://x/a.mp3"));
        watch.observe("http://x/a.mp3");

        // The user asked for b, but its open failed — the thread reported
        // PlaybackFailed and playback stayed on a. If the expectation of b
        // survived that, a later blend into b would be eaten as "the start
        // we asked for", and the cursor would stay behind.
        watch.note(&play("http://x/b.mp3"));
        watch.play_failed("http://x/b.mp3");
        assert_eq!(
            watch.observe("http://x/b.mp3"),
            Some(Passing::HandedOver {
                from: "http://x/a.mp3".to_string(),
                to: "http://x/b.mp3".to_string(),
            }),
            "the failed play's promise expired with it"
        );
    }

    /// A player whose open blows up, the way symphonia can on a malformed
    /// file. Everything else is inert.
    struct Grenade;

    impl crate::player::PlayerCtl for Grenade {
        fn play(&self, source: &str, _hint: Option<f64>) -> Result<(), String> {
            panic!("decoder exploded on {source}");
        }
        fn pause(&self) {}
        fn resume(&self) {}
        fn stop(&self) {}
        fn seek(&self, _position: f64) -> Result<(), String> {
            Ok(())
        }
        fn set_volume(&self, _volume: f32) {}
        fn set_crossfade(&self, _seconds: f32) {}
        fn set_gapless(&self, _on: bool) {}
        fn set_blend_skips(&self, _on: bool) {}
        fn set_pause_fade(&self, _on: bool) {}
        fn prepare_next(&self, _source: &str, _duration_hint: Option<f64>) {}
        fn clear_next(&self) {}
        fn status(&self) -> crate::player::PlayerStatus {
            crate::player::PlayerStatus::default()
        }
        fn tick(&self) {}
    }

    #[test]
    fn a_decoder_panic_becomes_audio_failed_not_a_dead_thread() {
        // (The panic message this prints is the test's own grenade going
        // off — cargo captures it unless the test fails.)
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let listener = thread::spawn(move || listen_guarded(&Grenade, &cmd_rx, &event_tx));
        cmd_tx.send(play("http://x/bad.flac")).unwrap();

        // The crash is reported on the channel, not left as a hole where
        // the audio thread used to be.
        let failed = loop {
            match event_rx.recv_timeout(Duration::from_secs(5)).expect("an event") {
                Event::AudioFailed(what) => break what,
                _ => continue, // status ticks may land first
            }
        };
        assert!(failed.contains("decoder exploded"), "the cause is named: {failed}");

        // Later commands still have somewhere to go, and Shutdown lands.
        cmd_tx.send(play("http://x/next.mp3")).expect("the channel is still alive");
        cmd_tx.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    #[test]
    fn a_clip_asked_of_a_crashed_audio_thread_is_refused_on_its_ticket() {
        // Every ticket gets exactly one end (player.rs), the dead thread's too.
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let listener = thread::spawn(move || listen_guarded(&Grenade, &cmd_rx, &event_tx));
        cmd_tx.send(play("http://x/bad.flac")).unwrap();
        loop {
            match event_rx.recv_timeout(Duration::from_secs(5)).expect("an event") {
                Event::AudioFailed(_) => break,
                _ => continue,
            }
        }
        let clip = AudioCmd::AsidePlay {
            ticket: 41,
            url: "http://x/clip.mp3".into(),
            then: crate::player::AsideThen::Restore,
        };
        cmd_tx.send(clip).unwrap();
        cmd_tx.send(AudioCmd::AsidePause { ticket: 41 }).unwrap();
        cmd_tx.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
        let ends: Vec<crate::player::AsideEnded> = event_rx
            .try_iter()
            .filter_map(|event| match event {
                Event::AsideEnded(ended) => Some(ended),
                _ => None,
            })
            .collect();
        assert_eq!(ends.len(), 1, "{ends:?}");
        assert_eq!(ends[0].ticket, 41);
        assert!(matches!(ends[0].end, crate::player::AsideEnd::Refused(_)), "{ends:?}");
    }

    /// A player that only counts: ticks (and when each came), pauses, and
    /// whether it calls itself settled.
    #[derive(Clone, Default)]
    struct Counter {
        ticked_at: Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
        pauses: Arc<std::sync::atomic::AtomicUsize>,
        settled: Arc<std::sync::atomic::AtomicBool>,
    }

    impl crate::player::PlayerCtl for Counter {
        fn play(&self, _source: &str, _hint: Option<f64>) -> Result<(), String> {
            Ok(())
        }
        fn pause(&self) {
            self.pauses.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn resume(&self) {}
        fn stop(&self) {}
        fn seek(&self, _position: f64) -> Result<(), String> {
            Ok(())
        }
        fn set_volume(&self, _volume: f32) {}
        fn set_crossfade(&self, _seconds: f32) {}
        fn set_gapless(&self, _on: bool) {}
        fn set_blend_skips(&self, _on: bool) {}
        fn set_pause_fade(&self, _on: bool) {}
        fn prepare_next(&self, _source: &str, _duration_hint: Option<f64>) {}
        fn clear_next(&self) {}
        fn status(&self) -> crate::player::PlayerStatus {
            crate::player::PlayerStatus::default()
        }
        fn tick(&self) {
            self.ticked_at.lock().unwrap().push(std::time::Instant::now());
        }
        fn settled(&self) -> bool {
            self.settled.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[test]
    fn a_settled_player_ticks_once_a_second_and_still_hears_commands_at_once() {
        use std::sync::atomic::Ordering;
        let player = Counter::default();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let theirs = player.clone();
        let listener = thread::spawn(move || listen_guarded(&theirs, &cmd_rx, &event_tx));

        // The gaps between the ticks since `since`, once `done` says so. A
        // loaded machine starts and wakes the thread late (5 ticks in 1.3 s
        // on a macOS runner, against ~10), but late only ever lengthens a
        // gap: the shortest says which wait the loop is on.
        let gaps_until = |since: std::time::Instant, done: &dyn Fn(&[Duration]) -> bool| {
            loop {
                let ticked = player.ticked_at.lock().unwrap().clone();
                let ticked: Vec<_> = ticked.into_iter().filter(|at| *at >= since).collect();
                let gaps: Vec<Duration> = ticked.windows(2).map(|pair| pair[1] - pair[0]).collect();
                if done(&gaps) {
                    return gaps;
                }
                assert!(since.elapsed() < Duration::from_secs(10), "{gaps:?}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        // Moving: the brisk tick, ~8 a second.
        let brisk = |gap: &Duration| *gap < Duration::from_millis(500);
        gaps_until(std::time::Instant::now(), &|gaps: &[Duration]| gaps.iter().any(brisk));
        // Settled (paused, stopped): the device watch's pace, from the first
        // tick that finds it so.
        player.settled.store(true, Ordering::SeqCst);
        let timely = |gap: &Duration| *gap < Duration::from_millis(2500);
        let paced = |gaps: &[Duration]| gaps.len() >= 2 && gaps.iter().any(timely);
        let settled = gaps_until(std::time::Instant::now(), &paced);
        let lazy = |gap: &Duration| *gap >= Duration::from_millis(900);
        assert!(settled.iter().all(lazy), "a settled player ticks once a second: {settled:?}");

        // A command does not wait out the lazy tick: it lands, and its
        // status goes out, at once. The first only sets the others going
        // right behind a status, where the tick is a whole second away; and
        // one of them is quick, wherever a busy machine holds the thread.
        while event_rx.try_recv().is_ok() {}
        let mut took = Vec::new();
        for nth in 1..=4 {
            let sent = std::time::Instant::now();
            cmd_tx.send(AudioCmd::Pause).unwrap();
            loop {
                let heard = event_rx.recv_timeout(Duration::from_secs(10)).expect("a status after the command");
                let Event::Status(status) = heard else { continue };
                assert_eq!(status, crate::player::PlayerStatus::default());
                // A tick's own may have been on its way; one comes every second,
                // so the wait above never runs out.
                if player.pauses.load(Ordering::SeqCst) == nth {
                    break;
                }
                assert!(sent.elapsed() < Duration::from_secs(10), "each pause is applied, and once");
            }
            took.push(sent.elapsed());
        }
        let quick = |took: &Duration| *took < Duration::from_millis(300);
        assert!(took[1..].iter().any(quick), "took {took:?}");

        cmd_tx.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    /// A player whose seeks each wait for the test's word, the way one over
    /// a slow link waits for its bytes, and which refuses a seek past
    /// 1000 s. Its status stands where the last seek put it.
    #[derive(Clone)]
    struct HeldSeeks {
        at: Arc<std::sync::Mutex<f64>>,
        begun: Arc<std::sync::Mutex<mpsc::Sender<f64>>>,
        go: Arc<std::sync::Mutex<mpsc::Receiver<()>>>,
    }

    impl crate::player::PlayerCtl for HeldSeeks {
        fn play(&self, _source: &str, _hint: Option<f64>) -> Result<(), String> {
            Ok(())
        }
        fn pause(&self) {}
        fn resume(&self) {}
        fn stop(&self) {}
        fn seek(&self, position: f64) -> Result<(), String> {
            let _ = self.begun.lock().unwrap().send(position);
            self.go.lock().unwrap().recv().map_err(|_| "the test went away".to_string())?;
            if position > 1000.0 {
                return Err("past the end".to_string());
            }
            *self.at.lock().unwrap() = position;
            Ok(())
        }
        fn set_volume(&self, _volume: f32) {}
        fn set_crossfade(&self, _seconds: f32) {}
        fn set_gapless(&self, _on: bool) {}
        fn set_blend_skips(&self, _on: bool) {}
        fn set_pause_fade(&self, _on: bool) {}
        fn prepare_next(&self, _source: &str, _duration_hint: Option<f64>) {}
        fn clear_next(&self) {}
        fn status(&self) -> crate::player::PlayerStatus {
            crate::player::PlayerStatus {
                source: "http://x/a.flac".into(),
                playing: true,
                position: *self.at.lock().unwrap(),
                duration: 240.0,
                ..Default::default()
            }
        }
        fn tick(&self) {}
        fn settled(&self) -> bool {
            false
        }
    }

    #[test]
    fn each_seek_the_thread_runs_is_named_before_the_status_that_says_where_it_landed() {
        let (begun_tx, begun) = mpsc::channel();
        let (go, go_rx) = mpsc::channel();
        let player = HeldSeeks {
            at: Arc::new(std::sync::Mutex::new(2.0)),
            begun: Arc::new(std::sync::Mutex::new(begun_tx)),
            go: Arc::new(std::sync::Mutex::new(go_rx)),
        };
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let theirs = player.clone();
        let listener = thread::spawn(move || listen_guarded(&theirs, &cmd_rx, &event_tx));
        let wait = Duration::from_secs(5);
        // The errors said before the next seek's name, the name, and where
        // the first status after it stands. Idle ticks' statuses in between
        // say nothing new.
        let answer = || {
            let mut errors = Vec::new();
            let target = loop {
                match event_rx.recv_timeout(wait).expect("the thread answers the seek") {
                    Event::Seeked { target } => break target,
                    Event::Error(e) => errors.push(e),
                    _ => {}
                }
            };
            let landed = loop {
                if let Event::Status(status) = event_rx.recv_timeout(wait).expect("its status") {
                    break status.position;
                }
            };
            (errors, target, landed)
        };

        cmd_tx.send(AudioCmd::Seek(62.0)).unwrap();
        assert_eq!(begun.recv_timeout(wait), Ok(62.0));
        // Two more presses arrive while it waits on its bytes.
        cmd_tx.send(AudioCmd::Seek(122.0)).unwrap();
        cmd_tx.send(AudioCmd::Seek(182.0)).unwrap();
        go.send(()).unwrap();
        assert_eq!(answer(), (vec![], 62.0, 62.0), "the first seek's name, then where it landed");
        // The two that queued are boiled down to the last, and that is the
        // seek the thread names next: one the UI's newest goal can know.
        assert_eq!(begun.recv_timeout(wait), Ok(182.0));
        go.send(()).unwrap();
        assert_eq!(answer(), (vec![], 182.0, 182.0));
        // A refused seek is named too, after its error: the thread is done
        // with it either way, and the status says playback stayed put.
        cmd_tx.send(AudioCmd::Seek(5000.0)).unwrap();
        assert_eq!(begun.recv_timeout(wait), Ok(5000.0));
        go.send(()).unwrap();
        assert_eq!(answer(), (vec!["past the end".to_string()], 5000.0, 182.0));

        cmd_tx.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    /// A player whose opens each wait for the test's word, unless they are
    /// given up first, and which tells the test everything it does as it
    /// does it, an open's start included.
    struct HeldOpens {
        did: mpsc::Sender<String>,
        go: mpsc::Receiver<()>,
    }

    impl HeldOpens {
        fn note(&self, line: String) {
            let _ = self.did.send(line);
        }
    }

    impl crate::player::PlayerCtl for HeldOpens {
        fn play(&self, source: &str, _hint: Option<f64>) -> Result<(), String> {
            self.play_unless(source, None, &mut || false)
        }
        fn play_unless(
            &self,
            source: &str,
            _hint: Option<f64>,
            superseded: &mut dyn FnMut() -> bool,
        ) -> Result<(), String> {
            self.note(format!("opening {source}"));
            loop {
                if superseded() {
                    self.note(format!("gave up {source}"));
                    return Ok(());
                }
                match self.go.recv_timeout(Duration::from_millis(5)) {
                    Ok(()) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err("the test went away".to_string());
                    }
                }
            }
            self.note(format!("playing {source}"));
            Ok(())
        }
        fn pause(&self) {
            self.note("pause".into());
        }
        fn resume(&self) {}
        fn stop(&self) {
            self.note("stop".into());
        }
        fn seek(&self, position: f64) -> Result<(), String> {
            self.note(format!("seek {position}"));
            Ok(())
        }
        fn set_volume(&self, _volume: f32) {}
        fn set_crossfade(&self, _seconds: f32) {}
        fn set_gapless(&self, _on: bool) {}
        fn set_blend_skips(&self, _on: bool) {}
        fn set_pause_fade(&self, _on: bool) {}
        fn prepare_next(&self, _source: &str, _duration_hint: Option<f64>) {}
        fn clear_next(&self) {}
        fn status(&self) -> crate::player::PlayerStatus {
            crate::player::PlayerStatus::default()
        }
        fn tick(&self) {}
        fn aside_play(&self, ticket: u64, _url: &str, _then: crate::player::AsideThen) -> Result<(), String> {
            self.note(format!("clip {ticket}"));
            Ok(())
        }
        fn aside_stop(&self, _ticket: Option<u64>, _restore: bool) {
            self.note("clip stop".into());
        }
    }

    /// The audio thread around a [`HeldOpens`] player, which a test walks
    /// through a step at a time. No step runs on the clock: each waits to
    /// hear the last one land, so a machine too loaded to keep time can only
    /// make the walk slower.
    struct AudioThread {
        cmds: mpsc::Sender<AudioCmd>,
        did: mpsc::Receiver<String>,
        go: mpsc::Sender<()>,
        events: mpsc::Receiver<Event>,
        listener: thread::JoinHandle<()>,
    }

    impl AudioThread {
        /// `queued` is waiting when the thread starts: its first batch.
        fn start(queued: Vec<AudioCmd>) -> Self {
            let (cmds, cmd_rx) = mpsc::channel();
            let (event_tx, events) = mpsc::channel();
            let (did_tx, did) = mpsc::channel();
            let (go, go_rx) = mpsc::channel();
            for cmd in queued {
                cmds.send(cmd).unwrap();
            }
            let player = HeldOpens { did: did_tx, go: go_rx };
            let listener = thread::spawn(move || listen_guarded(&player, &cmd_rx, &event_tx));
            Self { cmds, did, go, events, listener }
        }

        fn send(&self, cmd: AudioCmd) {
            self.cmds.send(cmd).unwrap();
        }

        /// The player's next moves are these, in this order. Only a thread
        /// that has gone wrong waits the time out.
        fn player_did(&self, moves: &[&str]) {
            for step in moves {
                let next = self.did.recv_timeout(Duration::from_secs(60));
                assert_eq!(next.as_deref(), Ok(*step));
            }
        }

        /// Let the open in flight finish.
        fn go(&self) {
            self.go.send(()).unwrap();
        }

        /// Shut the thread down and hand back every event it sent, once the
        /// player has done nothing more than the stop the thread always
        /// makes on its way out.
        fn finish(self) -> Vec<Event> {
            self.cmds.send(AudioCmd::Shutdown).unwrap();
            self.listener.join().expect("the thread ended on its own terms");
            let rest: Vec<String> = self.did.try_iter().collect();
            assert_eq!(rest, vec!["stop"], "the thread stops the player on its way out");
            self.events.try_iter().collect()
        }
    }

    #[test]
    fn a_newer_play_or_a_stop_gives_up_the_open_in_flight() {
        // The second pick arrives during the first one's open: the first is
        // given up, not played for a moment and then replaced.
        let audio = AudioThread::start(vec![play("a")]);
        audio.player_did(&["opening a"]);
        audio.send(play("b"));
        audio.player_did(&["gave up a", "opening b"]);
        audio.go();
        audio.player_did(&["playing b"]);
        let events = audio.finish();
        // Nothing failed: a play overtaken is not a play that went wrong.
        assert!(!events.iter().any(|e| matches!(e, Event::PlaybackFailed { .. })));

        // A stop the same way: the open is dropped and the stop lands now.
        let audio = AudioThread::start(vec![play("a")]);
        audio.player_did(&["opening a"]);
        audio.send(AudioCmd::Stop);
        audio.player_did(&["gave up a", "stop"]);
        audio.finish();

        // What came with the play and was aimed at it goes with it: the
        // seek behind a (a resume spot) dies; the pause behind b stands.
        let audio = AudioThread::start(vec![play("a"), AudioCmd::Seek(30.0)]);
        audio.player_did(&["opening a"]);
        audio.send(play("b"));
        audio.send(AudioCmd::Pause);
        audio.player_did(&["gave up a", "opening b"]);
        audio.go();
        audio.player_did(&["playing b", "pause"]);
        audio.finish();

        // A seek that arrives during the open dies with it just the same.
        let audio = AudioThread::start(vec![play("a")]);
        audio.player_did(&["opening a"]);
        audio.send(AudioCmd::Seek(30.0));
        audio.send(play("b"));
        audio.player_did(&["gave up a", "opening b"]);
        audio.go();
        audio.player_did(&["playing b"]);
        audio.finish();
    }

    #[test]
    fn a_pause_during_an_open_waits_for_it_and_lands_on_the_new_track() {
        // Not everything overtakes: a pause or a seek sent while the track
        // is opening is about that track, so it applies once it plays —
        // the order the engine answers a Play's trailing Seek in. (The
        // pair is one batch by then, and collapse puts the seek last.)
        let audio = AudioThread::start(vec![play("a")]);
        audio.player_did(&["opening a"]);
        audio.send(AudioCmd::Seek(12.0));
        audio.send(AudioCmd::Pause);
        audio.go();
        audio.player_did(&["playing a", "pause", "seek 12"]);
        audio.finish();
    }

    // ── The preview clip (peer-recs contract §1.8; engine digest §9) ──────

    fn clip_play(ticket: u64) -> AudioCmd {
        AudioCmd::AsidePlay { ticket, url: format!("https://cdn.test/{ticket}.mp3"), then: crate::player::AsideThen::Restore }
    }

    fn clip_end(ticket: u64, end: crate::player::AsideEnd) -> crate::player::AsideEnded {
        crate::player::AsideEnded { ticket, end }
    }

    fn clip_status(ticket: u64, phase: crate::player::AsidePhase) -> crate::player::AsideStatus {
        crate::player::AsideStatus { ticket, phase, position: 0.0, duration: 0.0 }
    }

    #[test]
    fn collapse_drops_clip_commands_before_a_play_and_answers_their_tickets_taken() {
        use crate::player::AsideEnd::{Stopped, Taken};
        // The play decides: every clip command before it was about a clip
        // the play ends anyway, and each clip play it drops is answered.
        let stop = AudioCmd::AsideStop { ticket: None, restore: true };
        assert_eq!(
            collapse(vec![clip_play(1), AudioCmd::AsidePause { ticket: 1 }, stop, play("a"), AudioCmd::Pause]),
            (vec![play("a"), AudioCmd::Pause], vec![clip_end(1, Taken)])
        );
        // A stop decides the same way.
        assert_eq!(
            collapse(vec![clip_play(1), clip_play(2), AudioCmd::Stop]),
            (vec![AudioCmd::Stop], vec![clip_end(1, Taken), clip_end(2, Taken)])
        );
        // A tail without a clip command folds as it always did.
        assert_eq!(
            collapse(vec![clip_play(1), play("a"), AudioCmd::Seek(3.0), AudioCmd::Seek(4.0)]),
            (vec![play("a"), AudioCmd::Seek(4.0)], vec![clip_end(1, Taken)])
        );
        // A shutdown takes the clip with the engine, and still answers it.
        assert_eq!(
            collapse(vec![clip_play(3), AudioCmd::Shutdown]),
            (vec![AudioCmd::Shutdown], vec![clip_end(3, Stopped)])
        );
    }

    #[test]
    fn collapse_keeps_a_tail_with_clip_commands_in_order_and_folds_consecutive_clip_plays() {
        use crate::player::AsideEnd::Superseded;
        let hold = AudioCmd::AsideHold { span: Duration::from_secs(15) };
        // As it came: no seek folding in a tail that holds a clip command.
        let tail = vec![play("a"), AudioCmd::Seek(5.0), clip_play(1), AudioCmd::Seek(6.0), AudioCmd::Pause];
        assert_eq!(collapse(tail.clone()), (tail, vec![]));
        // Clip plays back to back: only the last is opened.
        assert_eq!(
            collapse(vec![clip_play(1), clip_play(2), clip_play(3)]),
            (vec![clip_play(3)], vec![clip_end(1, Superseded), clip_end(2, Superseded)])
        );
        // A clip command between them does not keep the first...
        assert_eq!(
            collapse(vec![clip_play(1), hold.clone(), clip_play(2)]),
            (vec![hold, clip_play(2)], vec![clip_end(1, Superseded)])
        );
        // ...a main command does: main's pause lands between the two.
        let between = vec![clip_play(1), AudioCmd::Pause, clip_play(2)];
        assert_eq!(collapse(between.clone()), (between, vec![]));
        // The sticky settings still go first, the last of each.
        assert_eq!(
            collapse(vec![AudioCmd::SetVolume(0.2), clip_play(1), AudioCmd::SetVolume(0.5)]),
            (vec![AudioCmd::SetVolume(0.5), clip_play(1)], vec![])
        );
    }

    #[test]
    fn end_watch_ignores_clip_commands() {
        let mut watch = EndWatch::default();
        watch.note(&play("a"));
        assert_eq!(watch.observe("a"), None);
        // A clip's commands neither ask main to stop nor promise a source.
        watch.note(&clip_play(1));
        watch.note(&AudioCmd::AsideStop { ticket: None, restore: true });
        watch.note(&AudioCmd::AsideHold { span: Duration::from_secs(5) });
        watch.note(&AudioCmd::AsidePause { ticket: 1 });
        watch.note(&AudioCmd::AsideResume { ticket: 1 });
        assert_eq!(watch.observe(""), ended("a"), "main ran out on its own");
        // And a promised source stays promised through them.
        watch.note(&play("b"));
        watch.note(&clip_play(2));
        assert_eq!(watch.observe("b"), None, "the play it promised arrived");
    }

    #[test]
    fn a_clip_command_never_overtakes_a_main_open() {
        // Main always wins: a clip asked while main opens waits its turn,
        // and the open runs to its end rather than being given up.
        let audio = AudioThread::start(vec![play("a")]);
        audio.player_did(&["opening a"]);
        audio.send(clip_play(1));
        audio.send(AudioCmd::AsideStop { ticket: None, restore: true });
        audio.go();
        audio.player_did(&["playing a", "clip 1", "clip stop"]);
        let events = audio.finish();
        assert!(!events.iter().any(|e| matches!(e, Event::PlaybackFailed { .. } | Event::Error(_))));
    }

    /// A player with a scripted clip: each tick takes the next step of the
    /// script (the clip's status from then on, and the ends it brings), so
    /// a step's end and status are always read by the same tick.
    #[derive(Clone, Default)]
    struct AsideFake {
        did: Arc<std::sync::Mutex<Vec<String>>>,
        /// `aside_play` refuses with these words.
        refuse: Arc<std::sync::Mutex<Option<String>>>,
        script: Arc<std::sync::Mutex<std::collections::VecDeque<ClipStep>>>,
        live: Arc<std::sync::Mutex<ClipStep>>,
        ticked_at: Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
    }

    #[derive(Clone, Default)]
    struct ClipStep {
        status: Option<crate::player::AsideStatus>,
        ends: Vec<crate::player::AsideEnded>,
    }

    impl AsideFake {
        fn step(&self, status: Option<crate::player::AsideStatus>, ends: Vec<crate::player::AsideEnded>) {
            self.script.lock().unwrap().push_back(ClipStep { status, ends });
        }
    }

    impl crate::player::PlayerCtl for AsideFake {
        fn play(&self, source: &str, _hint: Option<f64>) -> Result<(), String> {
            self.did.lock().unwrap().push(format!("play {source}"));
            Ok(())
        }
        fn pause(&self) {}
        fn resume(&self) {}
        fn stop(&self) {}
        fn seek(&self, _position: f64) -> Result<(), String> {
            Ok(())
        }
        fn set_volume(&self, _volume: f32) {}
        fn set_crossfade(&self, _seconds: f32) {}
        fn set_gapless(&self, _on: bool) {}
        fn set_blend_skips(&self, _on: bool) {}
        fn set_pause_fade(&self, _on: bool) {}
        fn prepare_next(&self, _source: &str, _duration_hint: Option<f64>) {}
        fn clear_next(&self) {}
        fn status(&self) -> crate::player::PlayerStatus {
            crate::player::PlayerStatus::default()
        }
        fn tick(&self) {
            self.ticked_at.lock().unwrap().push(std::time::Instant::now());
            if let Some(step) = self.script.lock().unwrap().pop_front() {
                let mut live = self.live.lock().unwrap();
                live.status = step.status;
                live.ends.extend(step.ends);
            }
        }
        fn settled(&self) -> bool {
            false
        }
        fn aside_play(&self, ticket: u64, url: &str, _then: crate::player::AsideThen) -> Result<(), String> {
            self.did.lock().unwrap().push(format!("clip {ticket} {url}"));
            match self.refuse.lock().unwrap().clone() {
                Some(words) => Err(words),
                None => Ok(()),
            }
        }
        fn aside_status(&self) -> Option<crate::player::AsideStatus> {
            self.live.lock().unwrap().status.clone()
        }
        fn take_aside_ends(&self) -> Vec<crate::player::AsideEnded> {
            std::mem::take(&mut self.live.lock().unwrap().ends)
        }
    }

    /// The audio thread around an [`AsideFake`].
    fn aside_thread(player: &AsideFake) -> (mpsc::Sender<AudioCmd>, mpsc::Receiver<Event>, thread::JoinHandle<()>) {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let theirs = player.clone();
        let listener = thread::spawn(move || listen_guarded(&theirs, &cmd_rx, &event_tx));
        (cmd_tx, event_rx, listener)
    }

    /// Events until `done` says the last one was the one waited for.
    fn events_until(events: &mpsc::Receiver<Event>, done: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let event = events.recv_timeout(Duration::from_secs(10)).expect("the awaited event");
            let last = done(&event);
            seen.push(event);
            if last {
                return seen;
            }
        }
    }

    #[test]
    fn a_clip_that_fails_is_aside_ended_never_playback_failed_or_an_error() {
        use crate::player::AsideEnd::{Failed, Refused};
        let player = AsideFake::default();
        let (cmds, events, listener) = aside_thread(&player);
        // Refused at the ask: no output device.
        *player.refuse.lock().unwrap() = Some("no output device".into());
        cmds.send(clip_play(1)).unwrap();
        let mut seen = events_until(&events, |e| matches!(e, Event::AsideEnded(_)));
        assert!(
            matches!(seen.last(), Some(Event::AsideEnded(e)) if *e == clip_end(1, Refused("no output device".into()))),
            "{seen:?}"
        );
        // Failed after the open: the engine's own end, through the tick.
        *player.refuse.lock().unwrap() = None;
        cmds.send(clip_play(2)).unwrap();
        player.step(None, vec![clip_end(2, Failed("the clip stalled".into()))]);
        seen.extend(events_until(&events, |e| matches!(e, Event::AsideEnded(_))));
        assert!(
            matches!(seen.last(), Some(Event::AsideEnded(e)) if *e == clip_end(2, Failed("the clip stalled".into()))),
            "{seen:?}"
        );
        assert!(
            !seen.iter().any(|e| matches!(e, Event::PlaybackFailed { .. } | Event::Error(_) | Event::AudioFailed(_))),
            "{seen:?}"
        );
        cmds.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    #[test]
    fn aside_status_goes_out_each_tick_while_live_and_none_once_at_the_end() {
        use crate::player::AsidePhase::Playing;
        let player = AsideFake::default();
        let (cmds, events, listener) = aside_thread(&player);
        // Nothing live: main's status alone, tick after tick.
        let quiet = events_until(&events, |e| matches!(e, Event::Status(_)));
        assert!(!quiet.iter().any(|e| matches!(e, Event::Aside(_))), "{quiet:?}");
        // Live for three ticks, then over: the end, the one `None`, then
        // main's status, all from the same tick.
        for _ in 0..3 {
            player.step(Some(clip_status(4, Playing)), vec![]);
        }
        player.step(None, vec![clip_end(4, crate::player::AsideEnd::RanOut)]);
        let seen = events_until(&events, |e| matches!(e, Event::Aside(None)));
        let live = seen.iter().filter(|e| matches!(e, Event::Aside(Some(s)) if *s == clip_status(4, Playing))).count();
        assert!(live >= 3, "a status every tick while live: {seen:?}");
        // Order within the closing tick: the end came just before the None.
        assert!(matches!(&seen[seen.len() - 2], Event::AsideEnded(e) if e.ticket == 4), "{seen:?}");
        // Each clip status is followed by main's, nothing in between.
        let after = events.recv_timeout(Duration::from_secs(5)).expect("main's status");
        assert!(matches!(after, Event::Status(_)), "{after:?}");
        for pair in seen.windows(2) {
            if matches!(pair[0], Event::Aside(Some(_))) {
                assert!(matches!(pair[1], Event::Status(_)), "{seen:?}");
            }
        }
        // And nothing more about the clip once its None went out.
        std::thread::sleep(Duration::from_millis(400));
        let later: Vec<Event> = events.try_iter().collect();
        assert!(!later.iter().any(|e| matches!(e, Event::Aside(_) | Event::AsideEnded(_))), "{later:?}");
        cmds.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    /// The wait itself, with no clock to race: an opening clip shortens it,
    /// and nothing else does.
    #[test]
    fn only_an_opening_clip_shortens_the_wait() {
        use crate::player::AsidePhase::{Held, Loading, Paused, Playing};
        assert_eq!(tick_wait(false, Some(&clip_status(1, Loading))), ASIDE_POLL);
        for phase in [Playing, Paused, Held] {
            assert_eq!(tick_wait(false, Some(&clip_status(1, phase))), TICK, "{phase:?}");
        }
        assert_eq!(tick_wait(false, None), TICK);
        assert_eq!(tick_wait(true, None), SETTLED_TICK);
    }

    /// And the loop keeps to it. A loaded runner can stretch every gap in a
    /// stretch of time (macOS CI: none under 119 ms in 600), so each phase
    /// is watched for up to ten seconds instead: one gap shorter than the
    /// ordinary wait allows shows the brisk wait, and no gap is shorter
    /// than the ordinary one once the clip sounds, as a loaded machine
    /// only lengthens a gap. The fake's clip keeps the last status given.
    #[test]
    fn a_loading_clip_ticks_briskly() {
        use crate::player::AsidePhase::{Loading, Playing};
        let player = AsideFake::default();
        let (cmds, events, listener) = aside_thread(&player);
        // The ticks since the phase was published, once `done` says so.
        let ticks_until = |phase: crate::player::AsidePhase, done: &dyn Fn(&[Duration]) -> bool| {
            player.step(Some(clip_status(1, phase)), vec![]);
            events_until(&events, |e| matches!(e, Event::Aside(Some(s)) if s.phase == phase));
            player.ticked_at.lock().unwrap().clear();
            let until = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                std::thread::sleep(Duration::from_millis(50));
                let ticked = player.ticked_at.lock().unwrap().clone();
                let gaps: Vec<Duration> = ticked.windows(2).map(|pair| pair[1] - pair[0]).collect();
                if done(&gaps) {
                    return gaps;
                }
                assert!(std::time::Instant::now() < until, "{phase:?}: {gaps:?}");
            }
        };
        let brisk = |gap: &Duration| *gap < Duration::from_millis(60);
        ticks_until(Loading, &|gaps: &[Duration]| gaps.iter().any(brisk));
        let sounding = ticks_until(Playing, &|gaps: &[Duration]| gaps.len() >= 4);
        let ordinary = |gap: &Duration| *gap >= Duration::from_millis(100);
        assert!(sounding.iter().all(ordinary), "sounding: {sounding:?}");
        cmds.send(AudioCmd::Shutdown).unwrap();
        listener.join().expect("the thread ended on its own terms");
    }

    #[test]
    fn the_peer_recs_door_rides_the_session() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        let rec = || Box::new(serde_json::json!({ "title": "Salt Road" }));
        let body = Box::new(crate::api::types::NetworkTasteRequest::new(30, vec![], vec![], 12, None));
        let asks = vec![
            PeerRecsCmd::Taste { seq: 1, body },
            PeerRecsCmd::Peers { poll: 1 },
            PeerRecsCmd::Add { endpoint_id: "a".repeat(64) },
            PeerRecsCmd::Gate { seq: 1 },
            PeerRecsCmd::Preview { ticket: 1, plugin: "deezer".into(), rec: rec() },
            PeerRecsCmd::Lookup { seq: 1, rec: rec() },
            PeerRecsCmd::Job { seq: 1, id: 7 },
            PeerRecsCmd::Start { seq: 1, plugin: "slskd".into(), rec: rec(), destination: None },
            PeerRecsCmd::Probe,
        ];
        // The session's own server, always: the room is hidden in a peer
        // session, and a connection change in flight holds the ask.
        for cmd in asks {
            let ask = ApiCmd::PeerRecs { generation: 3, cmd };
            assert_eq!(ask.reach(), None, "{ask:?}");
            assert!(rides_session(&ask), "{ask:?}");
        }
    }

    #[test]
    fn the_door_answers_on_its_event_never_an_error() {
        use crate::api::peer_recs_door::{PeerRecsCmd, PeerRecsEvent, PeersFailure, RecsFailure};
        use crate::api::tests::{canned_server_bodies, json_reply};
        let (port, _seen) = canned_server_bodies(vec![
            json_reply("500 Internal Server Error", serde_json::json!({ "error": "boom" })),
            json_reply("403 Forbidden", serde_json::json!({ "error": "off" })),
            json_reply("401 Unauthorized", serde_json::json!({ "error": "Authentication Error" })),
        ]);
        let c = Client::new(&format!("http://127.0.0.1:{port}")).unwrap().with_token(Some("tok".into()));
        let ask = |cmd| answer(Some(&c), ApiCmd::PeerRecs { generation: 5, cmd });
        match ask(PeerRecsCmd::Peers { poll: 2 }) {
            Event::PeerRecs { generation: 5, event } => {
                assert_eq!(*event, PeerRecsEvent::Peers { poll: 2, answer: Err(PeersFailure::Failed) });
            }
            other => panic!("a 500 is the room's: {other:?}"),
        }
        let body = Box::new(crate::api::types::NetworkTasteRequest::new(30, vec![], vec![], 12, None));
        match ask(PeerRecsCmd::Taste { seq: 9, body }) {
            Event::PeerRecs { generation: 5, event } => {
                assert_eq!(*event, PeerRecsEvent::Taste { seq: 9, answer: Err(RecsFailure::Forbidden) });
            }
            other => panic!("a 403 is the room's: {other:?}"),
        }
        assert!(matches!(ask(PeerRecsCmd::Peers { poll: 3 }), Event::Unauthorized { .. }), "a 401 is the session's");
    }

    /// A search that fails names itself by every way out, the ask with no
    /// session to go through among them: that one answers before the search
    /// is looked at, and as an error like any other it left the App waiting
    /// for good. Each is fed to the App that asked.
    #[test]
    fn a_search_that_fails_is_told_by_its_words_whichever_way_it_failed() {
        use crate::api::tests::{canned_server_bodies, json_reply};
        use crate::tui::app::{Action, App, Effect, MessageKind, SearchPhase};
        let (port, _seen) = canned_server_bodies(vec![
            json_reply("500 Internal Server Error", serde_json::json!({ "error": "boom" })),
            json_reply("401 Unauthorized", serde_json::json!({ "error": "Authentication Error" })),
            json_reply("200 OK", serde_json::json!({ "artists": [{ "name": "Moon Hooch", "album_art_file": null, "filepath": false }], "albums": [], "title": [], "files": [], "lyrics": [] })),
        ]);
        let c = Client::new(&format!("http://127.0.0.1:{port}")).unwrap().with_token(Some("tok".into()));
        let asked = || {
            let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
            app.connected = true;
            app.handle_action(Action::StartSearch);
            for c in "moon".chars() {
                app.handle_action(Action::Input(c));
            }
            let Ok([Effect::Api(cmd)]) = <[Effect; 1]>::try_from(app.handle_action(Action::Submit)) else { panic!("one ask") };
            (app, cmd)
        };
        for (client, said) in [(None, "not connected to a server"), (Some(&c), "boom")] {
            let (mut app, cmd) = asked();
            let answered = answer(client, cmd);
            assert!(
                matches!(&answered, Event::SearchFailed { query, seq, generation, why }
                    if query == "moon" && (*seq, *generation) == (app.search_seq, app.session_gen()) && why.contains(said)),
                "{answered:?}"
            );
            app.apply_event(answered);
            assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Failed, false), "{said}");
            assert!(app.message.as_ref().is_some_and(|m| m.kind == MessageKind::Error && m.text.contains(said)), "{:?}", app.message);
        }
        let (mut app, cmd) = asked();
        let answered = answer(Some(&c), cmd);
        assert!(matches!(&answered, Event::Unauthorized { token: Some(token) } if token == "tok"), "a 401 is the session's: {answered:?}");
        app.apply_event(answered);
        assert_eq!(app.search_phase(), SearchPhase::Failed);
        let (mut app, cmd) = asked();
        app.apply_event(answer(Some(&c), cmd));
        assert_eq!(app.search_phase(), SearchPhase::Landed);
        let search = || ApiCmd::Search { query: "moon".into(), seq: 7, generation: 4 };
        let shaped = named(Event::Error("not connected to a server".into()), search());
        assert!(matches!(shaped, Event::SearchFailed { seq: 7, generation: 4, .. }), "{shaped:?}");
        let refused = named(Event::Unauthorized { token: None }, search());
        assert!(matches!(refused, Event::Unauthorized { .. }), "{refused:?}");
    }

    /// A search whose thread never runs, or dies on the way, fails like any
    /// other: the job goes unrun, and that alone answers for it. Nothing did,
    /// so the room said "searching…" for good, and Enter on the same words,
    /// which are out already, asked nothing. One that answers does so once,
    /// and a read that is no search owes nothing.
    #[test]
    fn a_search_whose_thread_is_lost_fails_and_can_be_asked_again() {
        use crate::tui::app::{Action, App, Effect, SearchPhase};
        let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
        app.connected = true;
        let ask = |app: &mut App| {
            app.handle_action(Action::StartSearch);
            if app.query.is_empty() {
                for c in "moon".chars() {
                    app.handle_action(Action::Input(c));
                }
            }
            let Ok([Effect::Api(cmd)]) = <[Effect; 1]>::try_from(app.handle_action(Action::Submit)) else { panic!("one ask") };
            cmd
        };
        let (events, heard) = std::sync::mpsc::channel();
        let cmd = ask(&mut app);
        // What a spawn refused does with its closure, and a panic with the
        // one it unwinds.
        drop(read_job(None, events.clone(), cmd));
        let lost = heard.try_recv().expect("an answer, though no thread ran");
        assert!(matches!(&lost, Event::SearchFailed { query, seq, .. } if query == "moon" && *seq == app.search_seq), "{lost:?}");
        app.apply_event(lost);
        assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Failed, false));
        let again = ask(&mut app);
        read_job(None, events.clone(), again)();
        assert!(matches!(heard.try_recv(), Ok(Event::SearchFailed { why, .. }) if why == "not connected to a server"));
        assert!(heard.try_recv().is_err(), "once");
        drop(read_job(None, events, ApiCmd::Browse { path: "music".into(), generation: 0 }));
        assert!(heard.try_recv().is_err(), "a folder's is not a search's");
    }

    /// What was asked with no session to ask came back as an error that said
    /// nothing of what had failed. The stars given stood though nothing had
    /// taken them, Preview did nothing when pressed again, and for a queue's
    /// covers alone the bar said "not connected to a server" over the reason.
    /// Each answers as it does where its server fails it.
    #[test]
    fn what_is_asked_with_no_session_answers_as_itself() {
        use crate::tui::app::{App, Effect};
        const WHY: &str = "not connected to a server";
        const HOST: &str = "http://host:3000";
        let mut app = App::new(Some(HOST.into()), Some("tok".into()), None);
        app.connected = true;
        let preview = |app: &mut App| {
            let Ok([Effect::Api(cmd)]) = <[Effect; 1]>::try_from(app.sample_dj()) else { panic!("one ask") };
            cmd
        };
        let sample = preview(&mut app);
        let ApiCmd::AutoDjSample { request, .. } = &sample else { panic!("{sample:?}") };
        let mut turn = request.clone();
        (turn.epoch, turn.ask.ignore_list) = (9, vec![4]);
        let song = || "lib/a.mp3".to_string();
        type Says = fn(&Event) -> bool;
        let asks: [(ApiCmd, Says); 11] = [
            (ApiCmd::AlbumArt { file: "a.jpg".into(), reach: None, small: true }, |answer| {
                matches!(answer, Event::AlbumArt { file, art: None, settled: false, small: true } if file == "a.jpg")
            }),
            (ApiCmd::Waveform { filepath: song(), origin: app.origin(), reach: None }, |answer| {
                matches!(answer, Event::Waveform { filepath, origin, bars: None, settled: false }
                    if filepath == "lib/a.mp3" && origin.server == HOST)
            }),
            (ApiCmd::RateSong { filepath: song(), rating: Some(8), seq: 3, reach: None }, |answer| {
                matches!(answer, Event::Rated { filepath, rating: Some(8), seq: 3, error: Some(why) }
                    if filepath == "lib/a.mp3" && why == WHY)
            }),
            (ApiCmd::AddToPlaylist { playlist: "mix".into(), song: song(), reach: None }, |answer| {
                matches!(answer, Event::AddedToPlaylist { playlist, error: Some(why) } if playlist == "mix" && why == WHY)
            }),
            (ApiCmd::TrackInfo { filepath: song(), reach: None }, |answer| {
                matches!(answer, Event::TrackInfo { filepath, track: None } if filepath == "lib/a.mp3")
            }),
            (ApiCmd::PlaylistNames { reach: None, seq: 5 }, |answer| {
                matches!(answer, Event::PlaylistNames { seq: 5, names: None })
            }),
            (ApiCmd::DjRecent { identity: HOST.into(), reach: None }, |answer| {
                matches!(answer, Event::DjRecent { identity, tracks } if identity == HOST && tracks.is_empty())
            }),
            (ApiCmd::Genres { reach: None, seq: 6 }, |answer| {
                matches!(answer, Event::GenresFailed { seq: 6, why } if why == WHY)
            }),
            (ApiCmd::DjGenres { reach: None, source: GenreSource::Tag, seq: 7 }, |answer| {
                matches!(answer, Event::GenresFailed { seq: 7, why } if why == WHY)
            }),
            (ApiCmd::DjProbe { identity: HOST.into(), reach: None }, |answer| {
                matches!(answer, Event::DjProbed { identity, info: None } if identity == HOST)
            }),
            (ApiCmd::AutoDj(turn), |answer| {
                matches!(answer, Event::AutoDjPick { epoch: 9, songs, ignore_list, failure: Some(DjFailure::Network(why)), .. }
                    if songs.is_empty() && ignore_list[..] == [4] && why == WHY)
            }),
        ];
        for (cmd, as_itself) in asks {
            let asked = format!("{cmd:?}");
            let answered = answer(None, cmd);
            assert!(as_itself(&answered), "{asked}: {answered:?}");
        }
        app.apply_event(answer(None, sample));
        preview(&mut app);
    }

    /// The Similar tab's look names itself by every way it can fail, so it is
    /// asked for again. It failed as any ask does, and the App took any ask's
    /// failure for the look's, whose answer was still to come.
    #[test]
    fn a_look_that_fails_is_told_by_its_song_whichever_way_it_failed() {
        use crate::api::tests::{canned_server_bodies, json_reply};
        let (port, _seen) = canned_server_bodies(vec![
            json_reply("500 Internal Server Error", serde_json::json!({ "error": "boom" })),
            json_reply("401 Unauthorized", serde_json::json!({ "error": "Authentication Error" })),
            json_reply("403 Forbidden", serde_json::json!({ "error": "off" })),
        ]);
        let c = Client::new(&format!("http://127.0.0.1:{port}")).unwrap().with_token(Some("tok".into()));
        let look = || {
            let seed = Track { filepath: "music/a.mp3".into(), metadata: Default::default() };
            ApiCmd::Discover { seed: Box::new(seed), generation: 4 }
        };
        let lost = |event: &Event, said: &str| {
            matches!(event, Event::DiscoverFailed { seed, generation: 4, why } if seed == "music/a.mp3" && why.contains(said))
        };
        for (client, said) in [(None, "not connected to a server"), (Some(&c), "boom")] {
            let answered = answer(client, look());
            assert!(lost(&answered, said), "{answered:?}");
        }
        let answered = answer(Some(&c), look());
        assert!(matches!(answered, Event::Unauthorized { .. }), "a 401 is the session's: {answered:?}");
        let answered = answer(Some(&c), look());
        assert!(matches!(answered, Event::Discover { generation: 4, .. }), "switched off is an answer: {answered:?}");
        // A thread that never ran.
        let (events, heard) = std::sync::mpsc::channel();
        drop(read_job(None, events, look()));
        let answered = heard.try_recv().expect("an answer, though no thread ran");
        assert!(lost(&answered, "lost"), "{answered:?}");
    }

    #[test]
    fn the_panic_hook_stands_back_only_for_the_threads_that_catch() {
        assert!(panics_are_caught(Some(AUDIO_THREAD)));
        // The prepare thread catches at its spawn; the hook firing there
        // would tear the terminal down for a panic already handled — a
        // malformed file must cost a blend, not the screen (audit #32).
        assert!(panics_are_caught(Some(crate::engine::PREPARE_THREAD)));
        // The device thread catches around every call into the audio
        // backend: a panic under an open is a failed open.
        assert!(panics_are_caught(Some(crate::engine::output::DEVICE_THREAD)));
        // A decode thread catches around the decoder: a panic there ends
        // the track it was decoding.
        assert!(panics_are_caught(Some(crate::engine::feed::DECODE_THREAD)));
        assert!(!panics_are_caught(Some("mstream-api")), "the api thread is not caught");
        // A card's job, fit, eject and sync threads catch theirs and end
        // with why: the hook leaves the screen alone there too.
        for name in crate::device::worker::CAUGHT_THREADS {
            assert!(panics_are_caught(Some(name)), "{name}");
        }
        assert!(!panics_are_caught(Some("card-transfer")), "the worker's own thread is not caught");
        assert!(!panics_are_caught(None), "an unnamed thread is not caught");
    }

    #[test]
    fn a_burst_of_commands_boils_down_to_what_it_amounted_to() {
        let vol = |v| AudioCmd::SetVolume(v);
        // Leaning on next: only the last of the run is opened at all.
        assert_eq!(
            collapse(vec![play("a"), play("b"), play("c")]).0,
            vec![play("c")],
            "one open for a run of skips"
        );
        // Scrubbing: the positions passed through were never wanted.
        assert_eq!(
            collapse(vec![AudioCmd::Seek(5.0), AudioCmd::Seek(6.0), AudioCmd::Seek(7.0)]).0,
            vec![AudioCmd::Seek(7.0)]
        );
        // The last word on the transport wins, whichever way it fell.
        assert_eq!(
            collapse(vec![play("a"), AudioCmd::Seek(30.0), AudioCmd::Stop]).0,
            vec![AudioCmd::Stop],
            "a stop after skips means silence, not one more fetch"
        );
        assert_eq!(collapse(vec![AudioCmd::Stop, play("b")]).0, vec![play("b")]);
        // A seek aimed at a track that got replaced dies with it; one aimed
        // at the track that plays survives.
        assert_eq!(collapse(vec![AudioCmd::Seek(30.0), play("b")]).0, vec![play("b")]);
        assert_eq!(
            collapse(vec![play("b"), AudioCmd::Seek(30.0)]).0,
            vec![play("b"), AudioCmd::Seek(30.0)]
        );
        // Volume is sticky, so the last one said is kept wherever it was
        // said — and a pause after the deciding play still lands.
        assert_eq!(
            collapse(vec![vol(0.2), play("a"), vol(0.8), play("b"), AudioCmd::Pause]).0,
            vec![vol(0.8), play("b"), AudioCmd::Pause]
        );
        // Shutdown makes the rest moot.
        assert_eq!(
            collapse(vec![play("a"), AudioCmd::Shutdown, play("b")]).0,
            vec![AudioCmd::Shutdown]
        );
    }

    #[test]
    fn announcements_collapse_to_the_last_word_after_the_decider() {
        let prep = |url: &str| AudioCmd::PrepareNext { url: url.to_string(), duration_hint: None };
        // An announcement before the decider was about a track the batch
        // has already moved past — applying it late would hand the engine
        // a next that belongs to nothing.
        assert_eq!(collapse(vec![prep("b"), play("c")]).0, vec![play("c")]);
        // After the decider, only the last announcement counts, whichever
        // shape it takes.
        assert_eq!(
            collapse(vec![play("c"), prep("d"), AudioCmd::ClearNext]).0,
            vec![play("c"), AudioCmd::ClearNext]
        );
        assert_eq!(
            collapse(vec![play("c"), AudioCmd::ClearNext, prep("d")]).0,
            vec![play("c"), prep("d")]
        );
        // The blend length is sticky like volume: kept wherever it was
        // said, last one wins.
        assert_eq!(
            collapse(vec![AudioCmd::SetCrossfade(4.0), play("c")]).0,
            vec![AudioCmd::SetCrossfade(4.0), play("c")]
        );
        assert_eq!(
            collapse(vec![AudioCmd::SetCrossfade(2.0), play("c"), AudioCmd::SetCrossfade(6.0)]).0,
            vec![AudioCmd::SetCrossfade(6.0), play("c")]
        );
        // And gapless the same.
        assert_eq!(
            collapse(vec![AudioCmd::SetGapless(true), play("c"), AudioCmd::SetGapless(false)]).0,
            vec![AudioCmd::SetGapless(false), play("c")]
        );
        // The C6 pair ride the same sticky rule.
        assert_eq!(
            collapse(vec![AudioCmd::SetBlendSkips(true), play("c"), AudioCmd::SetPauseFade(true)]).0,
            vec![AudioCmd::SetBlendSkips(true), AudioCmd::SetPauseFade(true), play("c")]
        );
    }

    #[test]
    fn a_joi_rejection_names_its_key_escaped_or_not() {
        assert_eq!(not_allowed_key(r#"{"error":"\"minSimilarity\" is not allowed"}"#).as_deref(), Some("minSimilarity"));
        assert_eq!(not_allowed_key(r#""limit" is not allowed"#).as_deref(), Some("limit"));
        assert_eq!(not_allowed_key("No songs match criteria").as_deref(), None);
        assert_eq!(not_allowed_key("is not allowed").as_deref(), None, "no key, no lesson");
    }

    #[test]
    fn refusals_are_sorted_into_learn_degrade_auth_and_the_rest() {
        let server = |status: u16, message: &str| ApiError::Server { status, message: message.into() };
        assert_eq!(classify(&server(400, r#""limit" is not allowed"#), true), Refusal::Learn("limit".into()));
        assert_eq!(classify(&ApiError::Forbidden(r#""requireBpm" is not allowed"#.into()), false), Refusal::Learn("requireBpm".into()), "the body is the signal, not the status");
        assert_eq!(classify(&server(400, "No songs within the similarity range match criteria"), true), Refusal::Degrade(Some(DjNote::SonicRange)));
        assert_eq!(classify(&server(400, "Sonic seed track has not been analyzed yet"), true), Refusal::Degrade(Some(DjNote::SonicUnscanned)));
        assert_eq!(classify(&ApiError::Forbidden("discovery is disabled".into()), true), Refusal::Degrade(None));
        assert_eq!(classify(&ApiError::NotFound("Track not found".into()), true), Refusal::Degrade(None), "a dead pin");
        // The same words without a pool asked are not a degrade.
        assert_eq!(classify(&server(400, "No songs match criteria"), false), Refusal::NoMatch);
        assert_eq!(classify(&ApiError::Forbidden("discovery is disabled".into()), false), Refusal::Auth);
        assert_eq!(classify(&ApiError::Unauthorized, true), Refusal::Auth);
        assert!(matches!(classify(&ApiError::Network("refused".into()), true), Refusal::Network(_)));
    }

    #[test]
    fn the_learner_forgets_a_lanes_pool_with_the_lane_but_never_a_rejected_key() {
        let mut learned = DjLearner::default();
        let body = || serde_json::json!({"limit": 4, "similarTo": ["a"], "minSimilarity": 0.55, "ignoreList": []});
        assert!(learned.learn("http://s", "limit"));
        assert!(!learned.learn("http://s", "limit"), "not news twice");
        learned.suppress("http://s", 7, &SONIC_KEYS);
        let mut lane7 = body();
        let mut dropped = learned.filter("http://s", 7, &mut lane7);
        dropped.sort();
        assert_eq!(dropped, ["limit", "minSimilarity", "similarTo"]);
        assert!(lane7.get("ignoreList").is_some());
        let mut lane8 = body();
        assert_eq!(learned.filter("http://s", 8, &mut lane8), ["limit"], "a new lane asks for its pool again");
        let mut other = body();
        assert!(learned.filter("http://other", 7, &mut other).is_empty(), "keyed by server");
        assert!(learned.all_suppressed("http://s", 7, &SONIC_KEYS));
        assert!(!learned.all_suppressed("http://s", 8, &SONIC_KEYS));
        // The running lane moved on: the old lane's pool is forgotten.
        learned.suppress("http://s", 8, &SONIC_KEYS);
        assert!(!learned.all_suppressed("http://s", 7, &SONIC_KEYS));
    }

    #[test]
    fn a_previews_degrade_is_its_own_lanes_not_the_running_ones() {
        // The review's finding: a Preview whose pool failed suppressed the
        // running lane's pool, so the next real turn went out plain.
        let mut learned = DjLearner::default();
        learned.suppress("http://s", preview_lane(7), &SONIC_KEYS);
        assert!(!learned.all_suppressed("http://s", 7, &SONIC_KEYS), "the lane keeps its pool");
        assert!(learned.all_suppressed("http://s", preview_lane(7), &SONIC_KEYS), "the preview remembers its own");
        let mut lane = serde_json::json!({"similarTo": ["a"], "minSimilarity": 0.5});
        assert!(learned.filter("http://s", 7, &mut lane).is_empty());
        // And the lane's degrade leaves the preview's lane standing.
        learned.suppress("http://s", 7, &SONIC_KEYS);
        assert!(learned.all_suppressed("http://s", preview_lane(7), &SONIC_KEYS));
        assert!(learned.all_suppressed("http://s", 7, &SONIC_KEYS));
    }

    #[test]
    fn a_lane_takes_back_the_pool_it_let_go_of() {
        // The record's retrySonic: the sonic settings changed, so the lane
        // asks for the pool again — and only that lane.
        let mut learned = DjLearner::default();
        learned.suppress("http://s", 7, &SONIC_KEYS);
        learned.suppress("http://s", preview_lane(7), &SONIC_KEYS);
        learned.unsuppress("http://s", 7);
        assert!(!learned.all_suppressed("http://s", 7, &SONIC_KEYS), "another go");
        assert!(learned.all_suppressed("http://s", preview_lane(7), &SONIC_KEYS), "the preview's lane is its own");
        learned.unsuppress("http://elsewhere", 7);
        // What a server REFUSED stays refused: that is not the lane's to take back.
        assert!(learned.learn("http://s", "limit"));
        learned.unsuppress("http://s", 7);
        let mut body = serde_json::json!({"limit": 4});
        assert_eq!(learned.filter("http://s", 7, &mut body), vec!["limit"]);
    }

    #[test]
    fn recently_played_names_each_song_once_newest_first_twenty_at_most() {
        let song = |path: &str| Track { filepath: path.into(), metadata: Default::default() };
        let mut plays = vec![song("lib/a.mp3"), song("/lib/a.mp3"), song("lib/b.mp3"), song(""), song("lib/a.mp3")];
        plays.extend((0..40).map(|i| song(&format!("lib/more-{i}.mp3"))));
        let Event::DjRecent { identity, tracks } = dj_recent_event("http://s".into(), Ok(plays)) else {
            panic!("its own event")
        };
        assert_eq!(identity, "http://s");
        assert_eq!(tracks.len(), DJ_RECENT_LIMIT);
        assert_eq!(tracks[0].filepath, "lib/a.mp3");
        assert_eq!(tracks[1].filepath, "lib/b.mp3", "one row whether its path came with the leading slash or not");
        // A failure is an empty list: the row is then left out.
        let failed = dj_recent_event("http://s".into(), Err(ApiError::Network("down".into())));
        assert!(matches!(failed, Event::DjRecent { tracks, .. } if tracks.is_empty()));
    }

    #[test]
    fn the_genres_sheets_answer_carries_what_the_server_has_of_each_kind() {
        let answer = crate::api::types::GenresResponse {
            genres: vec![Genre { name: "Dub".into(), track_count: Some(3) }],
            sources: Some(crate::api::types::GenreSources { tag: 2, model: 5 }),
        };
        let event = dj_genres_event(4, GenreSource::Model, Ok(answer)).expect("an answer");
        let Event::DjGenres { seq, source, genres, sources } = event else { panic!("its own event") };
        assert_eq!((seq, source), (4, GenreSource::Model));
        assert_eq!(genres.len(), 1);
        assert!(sources.is_some_and(|s| s.offers_choice()));
        // A dead session is the session's; anything else is the sheet's to say.
        assert!(dj_genres_event(4, GenreSource::Tag, Err(ApiError::Unauthorized)).is_err());
        let failed = dj_genres_event(4, GenreSource::Tag, Err(ApiError::Network("down".into())));
        assert!(matches!(failed.expect("said in the sheet"), Event::GenresFailed { seq: 4, .. }));
    }

    #[test]
    fn a_dead_seed_leaves_the_pool_and_the_last_one_takes_the_threshold_with_it() {
        let mut learned = DjLearner::default();
        let body = |seeds: &[&str]| serde_json::json!({"limit": 4, "similarTo": seeds, "minSimilarity": 0.55});
        learned.mark_dead("http://s", 7, &["gone".to_string()]);
        let mut pool = body(&["gone", "here"]);
        assert!(learned.filter("http://s", 7, &mut pool).is_empty(), "the pool still goes");
        assert_eq!(pool["similarTo"], serde_json::json!(["here"]));
        assert_eq!(pool["minSimilarity"], 0.55);
        let mut alone = body(&["gone"]);
        let mut dropped = learned.filter("http://s", 7, &mut alone);
        dropped.sort();
        assert_eq!(dropped, ["minSimilarity", "similarTo"], "whole or not at all");
        assert_eq!(alone, serde_json::json!({"limit": 4}));
        // Per lane, and the preview's lane apart.
        let mut next_lane = body(&["gone"]);
        assert!(learned.filter("http://s", 8, &mut next_lane).is_empty());
        let mut preview = body(&["gone"]);
        assert!(learned.filter("http://s", preview_lane(7), &mut preview).is_empty());
        learned.mark_dead("http://s", preview_lane(7), &["other".to_string()]);
        let mut lane = body(&["gone"]);
        learned.filter("http://s", 7, &mut lane);
        assert!(lane.get("similarTo").is_none(), "the preview's mark leaves the lane's standing");

        // Every seed found dead lets nothing go lane-wide: a later pick's
        // new positives still go, threshold and all (decision 29).
        assert!(!learned.all_suppressed("http://s", 7, &SONIC_KEYS));
        let mut later = body(&["fresh"]);
        assert!(learned.filter("http://s", 7, &mut later).is_empty());
        assert_eq!(later["similarTo"], serde_json::json!(["fresh"]));
        assert_eq!(later["minSimilarity"], 0.55);
        // A retry of the pool keeps what is known dead.
        learned.unsuppress("http://s", 7);
        let mut again = body(&["gone", "fresh"]);
        learned.filter("http://s", 7, &mut again);
        assert_eq!(again["similarTo"], serde_json::json!(["fresh"]));
        // A new running lane supersedes the old one's marks.
        learned.mark_dead("http://s", 8, &["x".to_string()]);
        let mut old = body(&["gone"]);
        assert!(learned.filter("http://s", 7, &mut old).is_empty(), "lane 7's marks went with it");
    }

    /// `test_server`, but answered by the request's body: random-songs
    /// with a pool refuses a seed whose path says it is gone or unscanned,
    /// as mStream does (a 404 for the first; a 400 naming "analyzed").
    fn seed_server(bodies: Arc<std::sync::Mutex<Vec<serde_json::Value>>>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let bodies = bodies.clone();
                thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 4096];
                    let head_end = loop {
                        if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&request[..head_end]).to_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|n| n.trim().parse().ok())
                        .unwrap_or(0);
                    while request.len() < head_end + length {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    let body: serde_json::Value =
                        serde_json::from_slice(&request[head_end..head_end + length]).unwrap_or_default();
                    bodies.lock().unwrap().push(body.clone());
                    let seeds: Vec<String> = body["similarTo"]
                        .as_array()
                        .map(|s| s.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    let (status, answer) = if seeds.iter().any(|p| p.contains("gone")) {
                        ("404 Not Found", r#"{"error":"Track not found"}"#.to_string())
                    } else if seeds.iter().any(|p| p.contains("raw")) {
                        ("400 Bad Request", r#"{"error":"Sonic seed track has not been analyzed yet"}"#.to_string())
                    } else {
                        let sonic = if seeds.is_empty() { "" } else { r#","sonic":{"similarity":0.7,"poolSize":9}"# };
                        ("200 OK", format!(r#"{{"songs":[{{"filepath":"demo/new.mp3"}}],"ignoreList":[1]{sonic}}}"#))
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        base
    }

    #[test]
    fn a_pick_finds_its_dead_seeds_and_keeps_the_rest_of_the_pool() {
        let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
        let base = seed_server(bodies.clone());
        let client = Client::new(&base).unwrap();
        let ask = |seeds: &[&str]| dj::Ask {
            settings: dj::Settings::default(),
            library: Default::default(),
            playing_bpm: None,
            playing_key: None,
            camelot_anchor: None,
            sonic_seeds: seeds.iter().map(|s| s.to_string()).collect(),
            less_like: vec!["demo/skip.mp3".into()],
            pass_over: Vec::new(),
            ignore_list: Vec::new(),
            recent_artists: Vec::new(),
            opener: false,
            server_version: None,
            mood_scores: false,
        };
        let request = |seeds: &[&str]| DjRequest { identity: base.clone(), reach: None, epoch: 5, ask: ask(seeds) };
        let pick = |request: &DjRequest| crate::runtime::block_on(autodj_pick(&client, request)).expect("the runtime");

        // Several seeds, one gone and one unscanned: each asked about alone,
        // both left out, the pool kept for the one that is fine.
        let picked = pick(&request(&["demo/ok.mp3", "demo/gone.mp3", "demo/raw.mp3"]));
        assert!(picked.failure.is_none() && picked.note.is_none(), "{picked:?}");
        assert!(picked.sonic, "the pool went, without its dead seeds");
        let sent: Vec<serde_json::Value> = std::mem::take(&mut *bodies.lock().unwrap());
        let probes: Vec<&serde_json::Value> = sent.iter().filter(|b| b.get("limit").is_none()).collect();
        assert_eq!(probes.len(), 3, "one probe a seed: {sent:?}");
        let last = sent.last().unwrap();
        assert_eq!(last["similarTo"], serde_json::json!(["demo/ok.mp3"]));
        assert_eq!(last["minSimilarity"], 0.55);
        assert_eq!(last["lessLike"], serde_json::json!(["demo/skip.mp3"]));
        assert!(!learner().all_suppressed(&base, 5, &SONIC_KEYS), "the lane keeps its sonic");

        // The one seed gone: no probe, and the pick goes without the pool
        // this once — the next one's new seed still rides (decision 29).
        let picked = pick(&request(&["demo/gone-too.mp3"]));
        assert!(picked.failure.is_none() && picked.note.is_none() && !picked.sonic, "{picked:?}");
        let sent: Vec<serde_json::Value> = std::mem::take(&mut *bodies.lock().unwrap());
        assert_eq!(sent.len(), 2, "the refusal, then the pick without the pool: {sent:?}");
        assert!(sent[1].get("similarTo").is_none() && sent[1].get("minSimilarity").is_none());
        assert_eq!(sent[1]["lessLike"], serde_json::json!(["demo/skip.mp3"]), "the negatives still go");
        let picked = pick(&request(&["demo/gone-too.mp3", "demo/next.mp3"]));
        assert!(picked.sonic, "a later pick's live seed keeps the pool");
        let sent: Vec<serde_json::Value> = std::mem::take(&mut *bodies.lock().unwrap());
        assert_eq!(sent.len(), 1, "the dead seed was never sent again: {sent:?}");
        assert_eq!(sent[0]["similarTo"], serde_json::json!(["demo/next.mp3"]));

        // One unscanned seed sent alone is the one to blame — the path form
        // refuses seed by seed — so it goes as a gone one does: no probe,
        // that pick without the pool, and the lane keeps its sonic. A lone
        // pinned More like row with no vector would otherwise cost every
        // lane its pool (clause 31, decision 29).
        let lone = DjRequest { epoch: 6, ..request(&["demo/raw.mp3"]) };
        let picked = pick(&lone);
        assert!(picked.failure.is_none() && picked.note.is_none() && !picked.sonic, "{picked:?}");
        let sent: Vec<serde_json::Value> = std::mem::take(&mut *bodies.lock().unwrap());
        assert_eq!(sent.len(), 2, "the refusal, then the pick without the pool: {sent:?}");
        assert!(sent[1].get("similarTo").is_none() && sent[1].get("minSimilarity").is_none());
        assert_eq!(sent[1]["lessLike"], serde_json::json!(["demo/skip.mp3"]), "the negatives still go");
        assert!(!learner().all_suppressed(&base, 6, &SONIC_KEYS), "the lane keeps its sonic");
        let later = DjRequest { epoch: 6, ..request(&["demo/raw.mp3", "demo/next.mp3"]) };
        let picked = pick(&later);
        assert!(picked.failure.is_none() && picked.sonic, "a fresh analysed seed keeps the pool: {picked:?}");
        let sent: Vec<serde_json::Value> = std::mem::take(&mut *bodies.lock().unwrap());
        assert_eq!(sent.len(), 1, "the unscanned seed was never sent again: {sent:?}");
        assert_eq!(sent[0]["similarTo"], serde_json::json!(["demo/next.mp3"]));
        assert_eq!(sent[0]["minSimilarity"], 0.55);
    }

    /// `seed_server`'s pattern, answered by the count of requests so far
    /// (from 0): each request read whole, then the body `answer` names.
    fn counted_server(answer: fn(usize) -> &'static str) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls = count.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let calls = calls.clone();
                thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 4096];
                    let head_end = loop {
                        if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&request[..head_end]).to_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|n| n.trim().parse().ok())
                        .unwrap_or(0);
                    while request.len() < head_end + length {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    let body = answer(calls.fetch_add(1, Ordering::SeqCst));
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        (base, count)
    }

    #[test]
    fn a_pick_passes_over_the_lanes_skipped_blend_and_its_last_answer_leaves_it_out_while_it_can() {
        use std::sync::atomic::Ordering;
        const AGAIN: &str = r#"{"songs":[{"filepath":"demo/skipped.mp3"}],"ignoreList":[1]}"#;
        const NEW: &str = r#"{"songs":[{"filepath":"demo/new.mp3"}],"ignoreList":[1,2]}"#;
        const BOTH: &str = r#"{"songs":[{"filepath":"demo/skipped.mp3"},{"filepath":"demo/live.mp3"}],"ignoreList":[1]}"#;
        let ask = |pass_over: &[&str], keywords: &[&str]| dj::Ask {
            settings: dj::Settings {
                keyword_filter: !keywords.is_empty(),
                keywords: keywords.iter().map(|k| k.to_string()).collect(),
                ..Default::default()
            },
            library: Default::default(),
            playing_bpm: None,
            playing_key: None,
            camelot_anchor: None,
            sonic_seeds: Vec::new(),
            less_like: Vec::new(),
            pass_over: pass_over.iter().map(|p| p.to_string()).collect(),
            ignore_list: Vec::new(),
            recent_artists: Vec::new(),
            opener: false,
            server_version: None,
            mood_scores: false,
        };
        let pick = |base: &str, ask: dj::Ask| {
            let client = Client::new(base).unwrap();
            let request = DjRequest { identity: base.to_string(), reach: None, epoch: 5, ask };
            crate::runtime::block_on(autodj_pick(&client, &request)).expect("the runtime")
        };
        let paths = |picked: &Picked| picked.songs.iter().map(|t| t.filepath.clone()).collect::<Vec<_>>();

        // The skipped blend offered again: passed over — in either path
        // form — and asked again with the fresh cursor.
        let (base, calls) = counted_server(|n| if n == 0 { AGAIN } else { NEW });
        let picked = pick(&base, ask(&["/demo/skipped.mp3"], &[]));
        assert_eq!(paths(&picked), ["demo/new.mp3"], "passed over, and asked again with the fresh cursor");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(picked.failure.is_none());

        // Every try kept out in full, a keyword hit beside it: the last
        // answer whole but for the passed-over song, while anything else is
        // left.
        let (base, calls) = counted_server(|_| BOTH);
        let picked = pick(&base, ask(&["demo/skipped.mp3"], &["live"]));
        assert_eq!(calls.load(Ordering::SeqCst), 5, "five tries");
        assert_eq!(paths(&picked), ["demo/live.mp3"], "whole but for the passed-over song");
        assert!(picked.failure.is_none());

        // Nothing else is left: the answer whole, rather than a stall.
        let (base, _) = counted_server(|_| AGAIN);
        let picked = pick(&base, ask(&["demo/skipped.mp3"], &[]));
        assert_eq!(paths(&picked), ["demo/skipped.mp3"], "nothing else is left: the answer whole, rather than a stall");
        assert!(picked.failure.is_none());
    }

    #[test]
    fn the_badge_follows_the_body_that_went_out() {
        assert!(sent_with_pool(&serde_json::json!({"similarTo": ["a"], "minSimilarity": 0.5})));
        assert!(!sent_with_pool(&serde_json::json!({"limit": 4})), "the learner dropped the pool: no badge");
    }

    /// The rig leg (plan T4): the real api thread against two live mStream
    /// servers paired over federation. Run with the parent's address in
    /// `MSTREAM_RIG_PARENT` (the server that lists the other as a peer):
    ///
    /// ```sh
    /// MSTREAM_RIG_PARENT=http://127.0.0.1:3041 cargo test -- --ignored rig
    /// ```
    ///
    /// Connect to the parent, read its peer list, ask for direct access to
    /// the first peer, dial the peer's own tunnel with the guest ticket,
    /// fetch a byte range of a track from the peer's loopback with the
    /// guest token and the loopback token, then close the tunnel.
    #[test]
    #[ignore = "needs the two-server rig; see the doc comment"]
    fn rig_a_peer_is_reached_directly_with_a_guest_ticket() {
        use crate::api::types::DirectAnswer;
        use std::time::Duration;
        let Ok(parent) = std::env::var("MSTREAM_RIG_PARENT") else {
            eprintln!("MSTREAM_RIG_PARENT not set — skipping");
            return;
        };
        let (events_tx, events) = mpsc::channel();
        let api = spawn_api(events_tx);
        let wait = |what: &str, pick: &dyn Fn(&Event) -> bool| -> Event {
            let deadline = std::time::Instant::now() + Duration::from_secs(90);
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                let event = events.recv_timeout(left).unwrap_or_else(|_| panic!("timed out waiting for {what}"));
                if pick(&event) {
                    return event;
                }
                eprintln!("  (skipping {event:?})");
            }
        };

        api.send(ApiCmd::Connect {
            server: parent.clone(),
            identity: parent.clone(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        })
        .unwrap();
        let connected = wait("Connected", &|e| matches!(e, Event::Connected { .. } | Event::NeedsLogin { .. } | Event::ConnectFailed { .. }));
        let Event::Connected { ping, .. } = connected else { panic!("the rig's parent must be public: {connected:?}") };
        assert!(ping.federation_direct, "the parent offers direct access");
        assert!(ping.federation_browse);

        api.send(ApiCmd::FederationPeers { parent: parent.clone() }).unwrap();
        let listed = wait("FederationPeers", &|e| matches!(e, Event::FederationPeers { .. }));
        let Event::FederationPeers { peers: Some(peers), .. } = listed else { panic!("{listed:?}") };
        let peer = peers.first().expect("the parent lists a peer").clone();
        eprintln!("peer {} (id {})", peer.name, peer.id);

        let reach = crate::tui::app::Reach {
            base: parent.clone(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
            compressed_art: false,
        };
        api.send(ApiCmd::DirectAccess { parent: parent.clone(), id: peer.id, reach, refresh: false }).unwrap();
        let answer = wait("DirectAccess", &|e| matches!(e, Event::DirectAccess { .. }));
        let Event::DirectAccess { answer: DirectAnswer::Granted(ticket), .. } = answer else {
            panic!("the parent grants a ticket: {answer:?}")
        };
        assert!(ticket.ticket.starts_with("mstrfedg1:"));
        assert!(ticket.expires_at.is_some(), "the guest JWT carries its times");

        let pid = crate::config::peer_identity(&parent, peer.id);
        api.send(ApiCmd::TunnelOpen { id: pid.clone(), credential: ticket.ticket.clone().into() }).unwrap();
        let up = wait("TunnelUp", &|e| matches!(e, Event::TunnelUp { .. } | Event::TunnelFailed { .. }));
        let Event::TunnelUp { local_url, local_token, .. } = up else { panic!("the peer's tunnel comes up: {up:?}") };
        eprintln!("peer tunnel at {local_url}");

        // The peer's own `/api` answers the guest, and its bytes come plain.
        let client = Client::new(&local_url)
            .unwrap()
            .with_token(Some(ticket.guest_token.clone()))
            .with_local_token(Some(local_token.clone()));
        let info = client.ping_via_info().expect("the peer answers its layered /api to a guest");
        assert!(info.vpaths.iter().any(|v| v == "demo"), "the granted library is visible: {:?}", info.vpaths);
        let url = crate::api::urls::with_local_token(
            crate::api::urls::media_url(&local_url, "demo/Boukmanflow/6AM.mp3", Some(&ticket.guest_token)).unwrap(),
            Some(&local_token),
        );
        let bytes = crate::runtime::block_on(async {
            let resp = reqwest::Client::new()
                .get(&url)
                .header("range", "bytes=0-99")
                .send()
                .await
                .expect("the range request reaches the peer");
            assert_eq!(resp.status().as_u16(), 206, "{url}");
            resp.bytes().await.unwrap().len()
        })
        .unwrap();
        assert_eq!(bytes, 100);

        // A second peer tunnel request for the same identity re-reports it.
        api.send(ApiCmd::TunnelOpen { id: pid.clone(), credential: ticket.ticket.clone().into() }).unwrap();
        wait("TunnelUp again", &|e| matches!(e, Event::TunnelUp { .. }));

        api.send(ApiCmd::TunnelClose { id: pid.clone() }).unwrap();
        wait("TunnelClosed", &|e| matches!(e, Event::TunnelClosed { .. }));
        drop(api);
    }

    #[test]
    fn the_access_answer_is_sorted_into_a_ticket_a_refusal_or_a_retry() {
        use crate::api::types::{DirectAccessResponse, DirectAnswer};
        use base64::Engine as _;
        // A guest JWT with readable times: issued at 1700000000, one day long.
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"federationGuest":true,"iat":1700000000,"exp":1700086400}"#);
        let jwt = format!("eyJhbGciOiJIUzI1NiJ9.{claims}.sig");
        let granted = DirectAccessResponse {
            direct: true,
            reason: None,
            endpoint_ticket: Some("endpointabc".into()),
            endpoint_id: Some("abc".into()),
            guest_token: Some(jwt.clone()),
            expires_at: Some("2023-11-15T22:13:20.000Z".into()),
            direct_ticket: Some("mstrfedg1:eyJ0IjoiZW5kcG9pbnRhYmMiLCJnIjoiLi4uIn0".into()),
        };
        match direct_answer(Ok(granted)) {
            DirectAnswer::Granted(ticket) => {
                assert_eq!(ticket.guest_token, jwt);
                assert_eq!(ticket.endpoint_id.as_deref(), Some("abc"));
                let epoch = std::time::UNIX_EPOCH;
                assert_eq!(ticket.issued_at, Some(epoch + std::time::Duration::from_secs(1_700_000_000)));
                assert_eq!(ticket.expires_at, Some(epoch + std::time::Duration::from_secs(1_700_086_400)));
            }
            other => panic!("a full grant is a ticket, got {other:?}"),
        }

        // `direct: false` is the parent's word: the proxy for the session.
        let denied = DirectAccessResponse {
            direct: false,
            reason: Some("peer does not offer guest access".into()),
            ..Default::default()
        };
        assert_eq!(
            direct_answer(Ok(denied)),
            DirectAnswer::Denied("peer does not offer guest access".into())
        );

        // A 200 missing its ticket, and a peer unreachable for the mint
        // (the parent's 502), are transient.
        let half = DirectAccessResponse { direct: true, ..Default::default() };
        assert!(matches!(direct_answer(Ok(half)), DirectAnswer::Failed(_)));
        let down = ApiError::Server { status: 502, message: "Peer unreachable".into() };
        assert!(matches!(direct_answer(Err(down)), DirectAnswer::Failed(why) if why.contains("502") || why.contains("unreachable")));
        // Its own sign-in there is what is wrong, and not said in the words
        // the command line has for it.
        assert_eq!(direct_answer(Err(ApiError::Unauthorized)), DirectAnswer::SignedOut);

        // A token whose payload is not JSON still yields a ticket, with no
        // times to schedule by.
        let opaque = DirectAccessResponse {
            direct: true,
            guest_token: Some("not.a.jwt".into()),
            direct_ticket: Some("mstrfedg1:xyz".into()),
            ..Default::default()
        };
        match direct_answer(Ok(opaque)) {
            DirectAnswer::Granted(ticket) => assert_eq!((ticket.issued_at, ticket.expires_at), (None, None)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_journey_names_the_end_that_is_holding_it_up() {
        use crate::api::types::{JourneyResponse, NotAnalyzed};
        let waiting = |start, end| {
            journey_note(
                &JourneyResponse {
                    not_analyzed: NotAnalyzed { start, end },
                    results: Vec::new(),
                },
                14,
            )
            .unwrap()
        };
        // Per-end, so the message can point at the one still waiting rather
        // than shrugging at both.
        assert!(waiting(true, false).contains("starting track"));
        assert!(waiting(false, true).contains("destination"));
        assert!(waiting(true, true).contains("neither end"));
    }

    #[test]
    fn a_short_arc_is_explained_rather_than_treated_as_a_failure() {
        use crate::api::types::{JourneyResponse, JourneyStop};
        let stops = |n: usize| JourneyResponse {
            results: (0..n).map(|_| JourneyStop::default()).collect(),
            ..Default::default()
        };
        // Waypoints snap to visible tracks, and a small library runs out.
        assert!(journey_note(&stops(9), 14).unwrap().contains("ran out at 9 of 14"));
        // Exactly two rows means both ends are the same recording.
        assert!(journey_note(&stops(2), 14).unwrap().contains("same track"));
        // A full arc needs no explanation.
        assert!(journey_note(&stops(14), 14).is_none());
        // …and a four-stop journey that came back whole is not "the same
        // track" just because two of its rows are the seeds.
        assert!(journey_note(&stops(4), 4).is_none());
    }

    fn small_cover(file: &str) -> ApiCmd {
        ApiCmd::AlbumArt { file: file.to_string(), reach: None, small: true }
    }

    fn asked_file(job: Option<(Option<Arc<Client>>, ApiCmd)>) -> Option<String> {
        match job {
            Some((_, ApiCmd::AlbumArt { file, .. })) => Some(file),
            _ => None,
        }
    }

    #[test]
    fn an_art_lane_runs_six_at_a_time_newest_first_and_drops_what_was_withdrawn() {
        // Performance audit #88: a page of covers was a thread and a
        // connection per cover, all at once. The lane starts a runner for
        // each of its first six asks and queues the rest; runners take the
        // newest first, and a withdrawn ask is never taken.
        let mut lane = ArtLane::default();
        let started: Vec<bool> = (0..10).map(|i| lane.push(None, small_cover(&format!("c{i}.jpeg")))).collect();
        assert_eq!(started, [true, true, true, true, true, true, false, false, false, false]);
        assert_eq!(asked_file(lane.next()).as_deref(), Some("c9.jpeg"), "the page on screen was claimed last");
        lane.withdraw("c8.jpeg");
        assert_eq!(asked_file(lane.next()).as_deref(), Some("c7.jpeg"), "the withdrawn ask is skipped");
        for _ in 0..7 {
            assert!(lane.next().is_some());
        }
        assert_eq!(lane.running, 6);
        assert!(lane.next().is_none(), "nothing left: the runner that asked goes");
        assert_eq!(lane.running, 5);
        assert!(lane.push(None, small_cover("late.jpeg")), "and a new ask may start one again");
    }

    /// An artist's Singles card opens that artist's loose songs. mStream's
    /// listing never says whose the bucket is in `artist`, in today's shape
    /// nor in the one before the credits, and the songs of "no album" with no
    /// artist beside it are the whole library's. The bucket's row keeps its
    /// words, and an album with a name is left as it came.
    #[test]
    fn an_artists_name_less_bucket_is_asked_for_by_that_artist() {
        use crate::api::tests::{canned_server_bodies, json_reply, seen_json};
        use crate::tui::app::entries::album_label;
        let today = serde_json::json!({ "albums": [
            { "name": "Cassini", "year": 2019, "album_art_file": null, "album_artist": "Vela", "artists": ["Vela"], "compilation": false },
            { "name": null, "year": null, "album_art_file": null, "album_artist": "Vela", "artists": ["Vela"], "compilation": false },
        ] });
        let before_the_credits = serde_json::json!({ "albums": [
            { "name": "Cassini", "year": 2019, "album_art_file": null },
            { "name": null, "year": null, "album_art_file": null },
        ] });
        for listing in [today, before_the_credits] {
            let (port, seen) = canned_server_bodies(vec![
                json_reply("200 OK", listing),
                json_reply("200 OK", serde_json::json!([])),
            ]);
            let client = Client::new_with(&format!("http://127.0.0.1:{port}"), false).unwrap();
            let LibraryData::Albums(albums) = crate::api::wait(load_library(&client, &LibraryNode::Artist("Vela".into()))).unwrap() else {
                panic!("an artist's albums");
            };
            seen_json(&seen);
            assert_eq!(albums[0].artist, None, "a named album is the listing's own");
            assert_eq!((album_label(&albums[0]), album_label(&albums[1])), ("Cassini (2019)".into(), "(untitled album)".into()));
            // The node either door of the card builds (gui::albums,
            // entries_from_library).
            let bucket = LibraryNode::album("", albums[1].artist.clone());
            crate::api::wait(load_library(&client, &bucket)).unwrap();
            let (line, body) = seen_json(&seen);
            assert!(line.contains("album-songs"), "{line}");
            assert_eq!(body, serde_json::json!({ "album": "", "artist": "Vela" }));
        }
    }

    #[test]
    fn a_page_of_small_covers_never_has_more_than_six_in_flight_to_one_server() {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let open = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        {
            let (open, peak) = (open.clone(), peak.clone());
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let (open, peak) = (open.clone(), peak.clone());
                    thread::spawn(move || {
                        let now = open.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        let mut buf = [0u8; 2048];
                        let _ = stream.read(&mut buf);
                        thread::sleep(Duration::from_millis(40));
                        open.fetch_sub(1, Ordering::SeqCst);
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    });
                }
            });
        }
        let client = Arc::new(Client::new_with(&format!("http://127.0.0.1:{port}"), false).unwrap());
        let (tx, rx) = mpsc::channel();
        let mut lanes = ArtLanes::default();
        for i in 0..30 {
            lanes.ask(Some(client.clone()), &tx, small_cover(&format!("c{i}.jpeg")));
        }
        let mut answered = 0;
        while answered < 30 {
            match rx.recv_timeout(Duration::from_secs(10)).expect("every ask answers") {
                Event::AlbumArt { settled: true, art: None, .. } => answered += 1,
                other => panic!("a 404 is the server's own no: {other:?}"),
            }
        }
        assert!(peak.load(Ordering::SeqCst) <= ART_LANE_WIDTH, "peak {}", peak.load(Ordering::SeqCst));
        assert!(peak.load(Ordering::SeqCst) > 1, "and it does run them side by side");
    }

    /// A one-route-at-a-time HTTP server for the worker's own tests: each
    /// request gets `answer(path)` — how long to hold it, the status line
    /// and the body — on its own thread. Returns the base URL.
    fn test_server(answer: impl Fn(&str) -> (Duration, &'static str, &'static str) + Send + Sync + 'static) -> String {
        request_server(move |request| answer(request.split_whitespace().nth(1).unwrap_or("/")))
    }

    /// [`test_server`], but answered by all of the request's head.
    fn request_server(answer: impl Fn(&str) -> (Duration, &'static str, &'static str) + Send + Sync + 'static) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let answer = answer.clone();
                thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 4096];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                    }
                    let (hold, status, body) = answer(&String::from_utf8_lossy(&request));
                    thread::sleep(hold);
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        base
    }

    #[test]
    fn a_connect_that_hangs_holds_back_only_the_reads_that_ride_the_session() {
        // Performance audit #84: a connection change ran on the dispatch
        // loop, so a ping that hung held every later command behind it —
        // another server's covers, play reports, tunnel dials. It runs on
        // its own thread now; what does not ride the session goes straight
        // on, and what does still lands on the session the change made.
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        const PING: &str = r#"{"vpaths":["lib"],"transcode":false,"noFileModify":true,"noUpload":true}"#;
        let came = Arc::new(AtomicBool::new(false));
        let cover = came.clone();
        let slow = test_server(move |path| match path {
            // Hangs until the other server's cover has come. Not for ever: a
            // test that fails leaves it to run out by itself.
            "/api/v1/ping" => {
                let until = std::time::Instant::now() + Duration::from_secs(10);
                while !cover.load(SeqCst) && std::time::Instant::now() < until {
                    thread::sleep(Duration::from_millis(2));
                }
                (Duration::ZERO, "200 OK", PING)
            }
            p if p.starts_with("/api/v1/file-explorer") => {
                (Duration::ZERO, "200 OK", r#"{"path":"lib/","directories":[],"files":[]}"#)
            }
            _ => (Duration::ZERO, "404 Not Found", "{}"),
        });
        let other = test_server(|_| (Duration::ZERO, "404 Not Found", "{}"));
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let worker = thread::spawn(move || api_loop(&rx, &events_tx));

        tx.send(ApiCmd::Connect {
            server: slow.clone(),
            identity: slow.clone(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        })
        .unwrap();
        tx.send(ApiCmd::Browse { path: "lib".into(), generation: 0 }).unwrap();
        let reach = crate::tui::app::Reach {
            base: other,
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
            compressed_art: false,
        };
        tx.send(ApiCmd::AlbumArt { file: "far.jpg".into(), reach: Some(reach), small: true }).unwrap();

        let mut order = Vec::new();
        while order.len() < 3 {
            let event = events.recv_timeout(Duration::from_secs(10)).expect("three answers");
            let name = match event {
                Event::AlbumArt { .. } => "cover",
                Event::Connected { .. } => "connected",
                Event::Listing { .. } => "listing",
                Event::TunnelStatus { .. } | Event::TunnelPath { .. } => continue,
                other => panic!("unexpected {other:?}"),
            };
            if name == "cover" {
                came.store(true, SeqCst);
            }
            order.push(name);
        }
        // The worker ends with its last sender.
        drop(tx);
        worker.join().unwrap();

        assert_eq!(order, ["cover", "connected", "listing"], "the other server's cover did not wait");
    }

    /// A connected server over its own tunnel is connected to with the guest
    /// token in the ordinary slot and no `peer` to rewrite paths by. Its wall
    /// refuses a guest `/api/v1/ping` (mStream's federation allowlist), and
    /// asked that, going back to a server whose tunnel was still up was read
    /// as "offline", for as many presses of Try again as it got. What a guest
    /// may ask is the layered `GET /api`. A server of one's own is still
    /// asked for its ping.
    #[test]
    fn a_connected_server_over_its_own_tunnel_is_reached_by_what_a_guest_may_ask() {
        // The bridge's own token rides behind the path.
        let bridge = test_server(|path| match path.split('?').next().unwrap() {
            "/api/" => (
                Duration::ZERO,
                "200 OK",
                r#"{"server":"6.28.0","user":{"vpaths":["peerlib"]},"features":{"transcode":false}}"#,
            ),
            _ => (Duration::ZERO, "403 Forbidden", r#"{"error":"Route not available over federation"}"#),
        });
        let peer = crate::config::peer_identity("http://attic:3000", 3);
        let mut client = None;
        let answer = connect(&mut client, &bridge, &peer, Some("guest".into()), false, None, Some("lt".into()));
        match answer {
            Some(Event::Connected { id, token, ping, .. }) => {
                assert_eq!((id, token.as_deref()), (peer, Some("guest")));
                assert_eq!(ping.vpaths, ["peerlib"]);
            }
            other => panic!("a guest is let in: {other:?}"),
        }
        assert!(client.is_some_and(|c| c.peer().is_none()), "its own paths, not the parent's proxies");

        let own = test_server(|path| match path {
            "/api/v1/ping" => (Duration::ZERO, "200 OK", LANE_PING),
            _ => (Duration::ZERO, "404 Not Found", "{}"),
        });
        let answer = connect(&mut None, &own, &own, None, false, None, None);
        assert!(matches!(answer, Some(Event::Connected { .. })), "one's own server: {answer:?}");
    }

    /// A sign-in that goes on browsing a connected server is the parent's,
    /// and so was the identity it came back under, with the peer's libraries:
    /// the App could not tell it from the parent's own Connect, answered
    /// late. What comes back is the server browsed, by a password or without.
    #[test]
    fn a_sign_in_for_a_connected_server_comes_back_as_that_server() {
        let attic = test_server(|path| match path {
            "/api/v1/auth/login" => (Duration::ZERO, "200 OK", r#"{"token":"new","vpaths":["own"]}"#),
            "/api/v1/ping" => (Duration::ZERO, "200 OK", LANE_PING),
            _ => (Duration::ZERO, "200 OK", r#"{"server":"6.28.0","user":{"vpaths":["peerlib"]}}"#),
        });
        let came_back = |answer: Option<Event>| match answer {
            Some(Event::Connected { id, ping, .. }) => (id, ping.vpaths),
            other => panic!("signed in: {other:?}"),
        };
        let peer = (crate::config::peer_identity(&attic, 3), vec!["peerlib".to_string()]);
        let signed_in = login(&mut None, &attic, &attic, "paul", "pw", false, None, Some(3));
        assert_eq!(came_back(signed_in), peer);
        assert_eq!(came_back(connect(&mut None, &attic, &attic, None, false, Some(3), None)), peer, "with no accounts");
        assert_eq!(came_back(connect(&mut None, &attic, &peer.0, None, false, Some(3), None)), peer, "named already");
        // One's own is itself.
        assert_eq!(came_back(login(&mut None, &attic, &attic, "paul", "pw", false, None, None)).0, attic);
    }

    /// A Connect or a sign-in that failed said why and no more, as any read
    /// that failed does: whose wait was over nobody could tell, and a cover
    /// that would not load ended it. Each way that one fails names its server
    /// as its Connected would have: an address nothing can be asked at,
    /// nobody there, a password that is refused, and a sign-in whose first
    /// ask is. One made at the parent for a connected server names that.
    #[test]
    fn a_connect_or_a_sign_in_that_fails_names_the_server_it_was_for() {
        let nobody = "http://127.0.0.1:1";
        let wrong = test_server(|_| (Duration::ZERO, "401 Unauthorized", r#"{"error":"no"}"#));
        let halfway = test_server(|path| match path {
            "/api/v1/auth/login" => (Duration::ZERO, "200 OK", r#"{"token":"new","vpaths":["own"]}"#),
            _ => (Duration::ZERO, "500 Internal Server Error", r#"{"error":"no"}"#),
        });
        let named = |answer: Option<Event>| match answer {
            Some(Event::ConnectFailed { id, why }) if !why.is_empty() => id,
            other => panic!("it says that it failed: {other:?}"),
        };
        for peer in [None, Some(3)] {
            for server in ["not an address", halfway.as_str()] {
                let was_for = browsed_as(server, peer);
                assert_eq!(named(connect(&mut None, server, server, None, false, peer, None)), was_for);
            }
            for server in ["not an address", wrong.as_str(), halfway.as_str()] {
                let was_for = browsed_as(server, peer);
                assert_eq!(named(login(&mut None, server, server, "paul", "pw", false, None, peer)), was_for);
            }
        }
        // Through the parent the peer is named already.
        let peer = crate::config::peer_identity(nobody, 3);
        assert_eq!(named(connect(&mut None, nobody, &peer, None, false, Some(3), None)), peer);
    }

    /// A sign-in that the server refused was told in English whatever the
    /// player's language is: the form shows what the worker said.
    #[test]
    fn a_refused_sign_in_is_told_in_the_players_language() {
        let Some(_) = crate::setup::tests::in_own_process(&["de"]) else { return };
        let wall = test_server(|_| (Duration::ZERO, "401 Unauthorized", r#"{"error":"Authentication Error"}"#));
        let said = match login(&mut None, &wall, &wall, "sam", "pw", false, None, None) {
            Some(Event::ConnectFailed { why, .. }) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(said, rust_i18n::t!("gui.srv.bad_login", locale = "de"));
        assert_ne!(said, rust_i18n::t!("gui.srv.bad_login", locale = "en"), "German has words of its own for it");
    }

    /// A move the peer answers with a 401 names the token it refused, or a
    /// ticket no peer takes would be carried to it for the rest of its life.
    /// One that got no answer refused nothing.
    #[test]
    fn a_move_refused_names_the_token_it_carried() {
        let wall = |status: &'static str| test_server(move |_| (Duration::ZERO, status, r#"{"error":"no"}"#));
        let peer = crate::config::peer_identity("http://attic:3000", 3);
        for (status, expected) in [("401 Unauthorized", Some("guest")), ("502 Bad Gateway", None)] {
            match retarget(&mut None, &wall(status), &peer, Some("guest".into()), false, None, None) {
                Event::RetargetFailed { identity, refused, .. } => {
                    assert_eq!((&identity, refused.as_deref()), (&peer, expected), "{status}");
                }
                other => panic!("{status}: {other:?}"),
            }
        }
    }

    /// A 401 names the token it was said to: the read's own server's where
    /// it goes to another than the session's, or the App would take a dead
    /// sign-in there for its own. A Connect's names whom it was for, too.
    #[test]
    fn a_401_names_the_token_that_was_refused() {
        let wall = test_server(|_| (Duration::ZERO, "401 Unauthorized", r#"{"error":"Authentication Error"}"#));
        let session = Client::new(&wall).unwrap().with_token(Some("guest".into()));
        let parent = crate::tui::app::Reach {
            base: wall.clone(),
            token: Some("parents".into()),
            self_signed: false,
            peer: None,
            local_token: None,
            compressed_art: false,
        };
        let asks = [
            (ApiCmd::Browse { path: "music".into(), generation: 0 }, "guest"),
            (ApiCmd::KeepGate { generation: 1, reach: Some(parent) }, "parents"),
        ];
        for (cmd, whose) in asks {
            let answered = answer(Some(&session), cmd);
            assert!(matches!(&answered, Event::Unauthorized { token: Some(token) } if token == whose), "{whose}: {answered:?}");
        }
        let peer = crate::config::peer_identity("http://attic:3000", 3);
        match connect(&mut None, &wall, &peer, Some("guest".into()), false, None, None) {
            Some(Event::NeedsLogin { id, token, .. }) => assert_eq!((id, token.as_deref()), (peer, Some("guest"))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn connection_changes_keep_their_order_and_a_read_between_two_rides_the_first() {
        // The property the serial loop gave (worker.rs's api_loop): changes
        // one at a time, in order, and each session read on the client the
        // change before it left (performance audit #84).
        const PING: &str = r#"{"vpaths":["lib"],"transcode":false,"noFileModify":true,"noUpload":true}"#;
        let first = test_server(|path| match path {
            "/api/v1/ping" => (Duration::from_millis(600), "200 OK", PING),
            _ => (Duration::ZERO, "200 OK", r#"{"path":"one/","directories":[],"files":[]}"#),
        });
        let second = test_server(|path| match path {
            "/api/v1/ping" => (Duration::ZERO, "200 OK", PING),
            _ => (Duration::ZERO, "200 OK", r#"{"path":"two/","directories":[],"files":[]}"#),
        });
        let connect = |server: &str| ApiCmd::Connect {
            server: server.to_string(),
            identity: server.to_string(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        };
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let worker = thread::spawn(move || api_loop(&rx, &events_tx));
        for cmd in [connect(&first), ApiCmd::Browse { path: "lib".into(), generation: 0 }, connect(&second), ApiCmd::Browse { path: "lib".into(), generation: 0 }] {
            tx.send(cmd).unwrap();
        }
        let mut seen = Vec::new();
        while seen.len() < 4 {
            match events.recv_timeout(Duration::from_secs(10)).expect("four answers") {
                Event::Connected { server, .. } => seen.push(format!("connected {}", server == first)),
                Event::Listing { listing, .. } => seen.push(format!("listing {}", listing.path)),
                Event::TunnelStatus { .. } | Event::TunnelPath { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        // The worker ends with its last sender.
        drop(tx);
        worker.join().unwrap();
        // Reads answer on their own threads, so the first listing may pass
        // the second connect's answer — as it always could. What holds: the
        // changes land in order, the read between them asked the first
        // server, and the read after the second asked the second, after it.
        let at = |what: &str| seen.iter().position(|s| s == what).unwrap_or_else(|| panic!("{what}: {seen:?}"));
        assert!(at("connected true") < at("connected false"), "{seen:?}");
        assert!(at("connected true") < at("listing one/"), "{seen:?}");
        assert!(at("connected false") < at("listing two/"), "{seen:?}");
    }

    #[test]
    fn a_held_cover_is_never_between_the_session_and_its_lane() {
        // The review's race (performance audit #84): the change thread took
        // a held cover off the session, let the session go, and only then
        // queued it in a lane, so a withdrawal handled in between found it
        // in neither and it was fetched anyway. The session stays held
        // until the lane has it — the order a withdrawal takes them in.
        let session: Session = Arc::default();
        {
            let mut slot = lock_session(&session);
            slot.changing = true;
            slot.held.push_back(small_cover("held.jpeg"));
        }
        let lanes: Lanes = Arc::default();
        let (events, _answers) = mpsc::channel();
        let busy = lock_lanes(&lanes);
        let worker = {
            let (session, lanes) = (session.clone(), lanes.clone());
            thread::spawn(move || work_through(&session, &lanes, &events))
        };
        let until = std::time::Instant::now() + Duration::from_millis(300);
        while std::time::Instant::now() < until {
            if let Ok(slot) = session.try_lock() {
                assert!(!slot.held.is_empty(), "the cover left the session before a lane had it");
            }
            thread::sleep(Duration::from_millis(1));
        }
        drop(busy);
        worker.join().unwrap();
        assert!(lock_session(&session).held.is_empty());
        assert_eq!(lock_lanes(&lanes).shelf.len(), 1, "and the lane has it");
    }

    const LANE_PING: &str = r#"{"vpaths":["lib"],"transcode":false,"noFileModify":true,"noUpload":true}"#;

    fn connect_to(server: &str) -> ApiCmd {
        ApiCmd::Connect {
            server: server.to_string(),
            identity: server.to_string(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        }
    }

    /// A server whose covers each hang until the flag it hands back is
    /// raised, then 404, counting the asks it was sent; its ping answers at
    /// once. Held by the test, not for a length of time: covers that let go
    /// by themselves after a second and a half did so in the middle of
    /// whatever a slow machine had not got to yet.
    fn held_art() -> (String, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicBool>) {
        use std::sync::atomic::Ordering::SeqCst;
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (counter, released) = (asked.clone(), release.clone());
        let base = test_server(move |path| match path {
            "/api/v1/ping" => (Duration::ZERO, "200 OK", LANE_PING),
            p if p.starts_with("/album-art/") => {
                counter.fetch_add(1, SeqCst);
                // Held on the request's own thread — and not for ever: a
                // test that failed before raising the flag leaves these to
                // run out by themselves.
                let until = std::time::Instant::now() + Duration::from_secs(10);
                while !released.load(SeqCst) && std::time::Instant::now() < until {
                    thread::sleep(Duration::from_millis(2));
                }
                (Duration::ZERO, "404 Not Found", "{}")
            }
            _ => (Duration::ZERO, "404 Not Found", "{}"),
        });
        (base, asked, release)
    }

    /// The next event that is not the tunnel sampler's.
    fn next_answer(events: &Receiver<Event>, within: Duration) -> Event {
        loop {
            match events.recv_timeout(within).expect("an answer") {
                Event::TunnelStatus { .. } | Event::TunnelPath { .. } => {}
                event => return event,
            }
        }
    }

    /// Twenty covers on the session's lane, six of them on the wire.
    fn twenty_covers_on(tx: &Sender<ApiCmd>, asked: &std::sync::atomic::AtomicUsize) {
        for i in 0..20 {
            tx.send(small_cover(&format!("old{i}.jpeg"))).unwrap();
        }
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while asked.load(std::sync::atomic::Ordering::SeqCst) < ART_LANE_WIDTH && std::time::Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), ART_LANE_WIDTH);
    }

    #[test]
    fn a_new_session_gets_a_lane_of_its_own_and_asks_the_old_server_nothing_more() {
        // The review of performance audit #88: the session's lane outlived
        // the session. After a switch away from a server whose art hangs,
        // the leftovers kept all six runners for twenty seconds an ask, each
        // still aimed at the server the user had left, and the new server's
        // covers waited behind them.
        let (old, asked_old, release) = held_art();
        let new = test_server(|path| match path {
            "/api/v1/ping" => (Duration::ZERO, "200 OK", LANE_PING),
            _ => (Duration::ZERO, "404 Not Found", "{}"),
        });
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let worker = thread::spawn(move || api_loop(&rx, &events_tx));
        tx.send(connect_to(&old)).unwrap();
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Connected { .. }));
        twenty_covers_on(&tx, &asked_old);

        tx.send(connect_to(&new)).unwrap();
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Connected { .. }));
        // Answered while the old server still holds its six: it did not
        // wait for them, since nothing lets them go until this has landed.
        tx.send(small_cover("new.jpeg")).unwrap();
        match next_answer(&events, Duration::from_secs(5)) {
            Event::AlbumArt { file, .. } => assert_eq!(file, "new.jpeg", "the new server's cover first"),
            other => panic!("unexpected {other:?}"),
        }

        // The six on the wire land; the fourteen that waited are never sent.
        release.store(true, std::sync::atomic::Ordering::SeqCst);
        for _ in 0..ART_LANE_WIDTH {
            assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::AlbumArt { .. }));
        }
        assert!(events.recv_timeout(Duration::from_millis(300)).is_err(), "nothing more is answered");
        assert_eq!(asked_old.load(std::sync::atomic::Ordering::SeqCst), ART_LANE_WIDTH);
        // The worker ends with its last sender.
        drop(tx);
        worker.join().unwrap();
    }

    /// A move of a session can stand behind the Connect of another server,
    /// sent before the App knew that the first was left. It took that one's
    /// client away: under its name stood the library of the server left, and
    /// nothing said so.
    #[test]
    fn a_move_leaves_the_session_of_a_server_connected_since_alone() {
        let named = |name: &'static str| {
            test_server(move |path| match path {
                "/api/v1/ping" => (Duration::ZERO, "200 OK", LANE_PING),
                "/api/" => (Duration::ZERO, "200 OK", "{}"),
                _ => (Duration::ZERO, "200 OK", name),
            })
        };
        let listing = |name: &str| format!(r#"{{"path":"/{name}/","directories":[],"files":[]}}"#);
        let [nas, bridge, office] = ["nas", "bridge", "office"].map(|name| named(listing(name).leak()));
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let worker = thread::spawn(move || api_loop(&rx, &events_tx));
        let onto_the_bridge = || ApiCmd::Retarget {
            identity: nas.clone(),
            session: nas.clone(),
            server: bridge.clone(),
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        };
        let folder = |events: &mpsc::Receiver<Event>| {
            tx.send(ApiCmd::Browse { path: "music".into(), generation: 0 }).unwrap();
            match next_answer(events, Duration::from_secs(5)) {
                Event::Listing { listing, .. } => listing.path.trim_matches('/').to_string(),
                other => panic!("no folder: {other:?}"),
            }
        };
        tx.send(connect_to(&nas)).unwrap();
        tx.send(onto_the_bridge()).unwrap();
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Connected { .. }));
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Retargeted { .. }), "its own");
        assert_eq!(folder(&events), "bridge");

        tx.send(connect_to(&office)).unwrap();
        tx.send(onto_the_bridge()).unwrap();
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Connected { .. }));
        match next_answer(&events, Duration::from_secs(5)) {
            Event::RetargetFailed { identity, refused: None, .. } => assert_eq!(identity, nas),
            other => panic!("another server's session was moved: {other:?}"),
        }
        assert_eq!(folder(&events), "office");
        // The worker ends with its last sender.
        drop(tx);
        worker.join().unwrap();
    }

    /// `server`'s Connect, as a pasted code asks it.
    fn dial_to(dial: u64, server: &str) -> ApiCmd {
        ApiCmd::Dial { dial, ask: Box::new(connect_to(server)) }
    }

    /// The App has taken the Connected of `server`.
    fn seat_at(server: &str) -> ApiCmd {
        ApiCmd::Seat { server: server.to_string(), identity: server.to_string(), token: None }
    }

    /// A server whose every folder is called by its name, and whose ping has
    /// the status that `ping` gives it.
    fn named_server(name: &str, ping: impl Fn() -> &'static str + Send + Sync + 'static) -> String {
        let folder: &'static str = format!(r#"{{"path":"/{name}/","directories":[],"files":[]}}"#).leak();
        test_server(move |path| match path {
            "/api/v1/ping" => (Duration::ZERO, ping(), LANE_PING),
            _ => (Duration::ZERO, "200 OK", folder),
        })
    }

    /// A worker, what it is asked and what it tells.
    struct Running {
        tx: Sender<ApiCmd>,
        events: Receiver<Event>,
        worker: thread::JoinHandle<()>,
    }

    impl Running {
        fn new() -> Running {
            let (tx, rx) = mpsc::channel();
            let (events_tx, events) = mpsc::channel();
            Running { tx, events, worker: thread::spawn(move || api_loop(&rx, &events_tx)) }
        }

        fn ask(&self, cmd: ApiCmd) {
            self.tx.send(cmd).unwrap();
        }

        fn answer(&self) -> Event {
            next_answer(&self.events, Duration::from_secs(5))
        }

        /// The answer to a pasted code's, with its dial's number.
        fn dialled(&self) -> (u64, Event) {
            match self.answer() {
                Event::Dialled { dial, answer } => (dial, *answer),
                other => panic!("no dial's: {other:?}"),
            }
        }

        /// Whose folder the session reads.
        fn folder(&self) -> String {
            self.ask(ApiCmd::Browse { path: "music".into(), generation: 0 });
            match self.answer() {
                Event::Listing { listing, .. } => listing.path.trim_matches('/').to_string(),
                other => panic!("no folder: {other:?}"),
            }
        }

        /// The worker ends with its last sender.
        fn end(self) {
            drop(self.tx);
            self.worker.join().unwrap();
        }
    }

    /// A pasted code's Connect took the session's place as it went well,
    /// whether the App wanted it by then or not: under the server still browsed
    /// stood the other's library. And all that the session asked waited for it.
    /// It goes on beside the session now, which moves there as the App says that
    /// it has taken it. One that another code was pasted after does so as little
    /// as one that is refused.
    #[test]
    fn a_pasted_codes_connect_leaves_the_session_alone_until_the_app_takes_it() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let release = Arc::new(AtomicBool::new(false));
        let released = release.clone();
        let office = named_server("office", || "200 OK");
        let barn = named_server("barn", move || {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !released.load(SeqCst) && std::time::Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
            "200 OK"
        });
        let shed = named_server("shed", || "401 Unauthorized");
        let attic = named_server("attic", || "200 OK");
        let running = Running::new();
        running.ask(connect_to(&office));
        assert!(matches!(running.answer(), Event::Connected { .. }));

        running.ask(dial_to(1, &barn));
        assert_eq!(running.folder(), "office", "barn hangs");
        running.ask(dial_to(2, &shed));
        assert!(matches!(running.dialled(), (2, Event::NeedsLogin { .. })));
        assert_eq!(running.folder(), "office", "shed asks for a sign-in");
        running.ask(dial_to(3, &attic));
        assert!(matches!(running.dialled(), (3, Event::Connected { .. })));
        assert_eq!(running.folder(), "office", "attic is there, and nobody has taken it");
        running.ask(seat_at(&attic));
        assert_eq!(running.folder(), "attic");
        release.store(true, SeqCst);
        assert!(matches!(running.dialled(), (1, Event::Connected { .. })));
        assert_eq!(running.folder(), "attic", "barn was called off long ago");
        running.end();
    }

    /// A server picked, another, and the first again, before any of them had
    /// answered. The App takes the first answer and has no ear for the second,
    /// and what it asks then waits behind the two Connects after that one. The
    /// other's client was in its place by then, and stayed there as the last one
    /// failed: under the first server's name, the library of one that was left.
    #[test]
    fn the_app_reads_the_server_it_took_whatever_was_connected_after_it() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let pings = AtomicUsize::new(0);
        let once = move || if pings.fetch_add(1, SeqCst) == 0 { "200 OK" } else { "503 Service Unavailable" };
        let (office, attic) = (named_server("office", once), named_server("attic", || "200 OK"));
        let running = Running::new();
        for server in [&office, &attic, &office] {
            running.ask(connect_to(server));
        }
        assert!(matches!(running.answer(), Event::Connected { id, .. } if id == office));
        running.ask(seat_at(&office));
        assert!(matches!(running.answer(), Event::Connected { id, .. } if id == attic));
        assert!(matches!(running.answer(), Event::ConnectFailed { .. }));
        assert_eq!(running.folder(), "office");
        running.end();
    }

    /// Two answers can say the very same, a code pasted twice for one: the App
    /// takes them in turn. And where nothing was opened as what it says that it
    /// took, its reads fail, for the client that is there is another server's.
    #[test]
    fn what_the_app_took_is_read_or_nothing_is() {
        let [office, barn] = ["office", "barn"].map(|name| named_server(name, || "200 OK"));
        let running = Running::new();
        for dial in [1, 2] {
            running.ask(dial_to(dial, &barn));
            assert!(matches!(running.dialled(), (_, Event::Connected { .. })));
        }
        running.ask(connect_to(&office));
        assert!(matches!(running.answer(), Event::Connected { .. }));
        for time in ["first", "second"] {
            running.ask(seat_at(&barn));
            assert_eq!(running.folder(), "barn", "the {time} time");
        }
        running.ask(seat_at("http://nobody.local:3000"));
        let folder = ApiCmd::Browse { path: "music".into(), generation: 0 };
        running.ask(folder.clone());
        assert!(matches!(running.answer(), Event::Failed { ask, .. } if *ask == folder));
        running.end();
    }

    /// A code's sign-in called off, the same code pasted again and somebody
    /// else signed in with it: both have been let in by the one server, and
    /// their token is all that tells their connections apart.
    #[test]
    fn of_two_let_in_at_one_server_the_one_that_was_taken_is_read() {
        let barn = request_server(|request| match request.split_whitespace().nth(1) {
            Some("/api/v1/ping") => (Duration::ZERO, "200 OK", LANE_PING),
            _ if request.contains("ann's") => (Duration::ZERO, "200 OK", r#"{"path":"/ann/","directories":[],"files":[]}"#),
            _ => (Duration::ZERO, "200 OK", r#"{"path":"/ben/","directories":[],"files":[]}"#),
        });
        let with = |token: &str| match connect_to(&barn) {
            ApiCmd::Connect { server, identity, .. } => {
                ApiCmd::Connect { server, identity, token: Some(token.into()), self_signed: false, peer: None, local_token: None }
            }
            other => panic!("{other:?}"),
        };
        let running = Running::new();
        for (dial, token) in [(1, "ann's"), (2, "ben's")] {
            running.ask(ApiCmd::Dial { dial, ask: Box::new(with(token)) });
            assert!(matches!(running.dialled(), (_, Event::Connected { token: Some(let_in), .. }) if let_in == token));
        }
        running.ask(ApiCmd::Seat { server: barn.clone(), identity: barn, token: Some("ben's".into()) });
        assert_eq!(running.folder(), "ben");
        running.end();
    }

    /// The covers of the server that was browsed went as a pasted code's was
    /// connected, though the App let go of them only where it took that one:
    /// they were waited for until another server was picked.
    #[test]
    fn the_covers_wait_on_until_the_app_takes_a_pasted_codes_server() {
        use std::sync::atomic::Ordering::SeqCst;
        for taken in [false, true] {
            let (office, asked, release) = held_art();
            let barn = named_server("barn", || "200 OK");
            let running = Running::new();
            running.ask(connect_to(&office));
            assert!(matches!(running.answer(), Event::Connected { .. }));
            twenty_covers_on(&running.tx, &asked);
            running.ask(dial_to(1, &barn));
            assert!(matches!(running.dialled(), (1, Event::Connected { .. })));
            if taken {
                running.ask(seat_at(&barn));
                assert_eq!(running.folder(), "barn");
            }
            release.store(true, SeqCst);
            let all = if taken { ART_LANE_WIDTH } else { 20 };
            for _ in 0..all {
                assert!(matches!(running.answer(), Event::AlbumArt { .. }), "taken: {taken}");
            }
            assert!(running.events.recv_timeout(Duration::from_millis(300)).is_err(), "taken: {taken}, and no more");
            assert_eq!(asked.load(SeqCst), all, "taken: {taken}");
            running.end();
        }
    }

    #[test]
    fn a_retarget_moves_the_waiting_covers_onto_the_new_path() {
        // The same server by another way: its claims stand in the App, so
        // what waited on the old path is asked on the new one, at once,
        // rather than behind the old path's six on the wire.
        let (old, asked_old, release) = held_art();
        let new = test_server(|path| match path {
            "/api/" => (Duration::ZERO, "200 OK", "{}"),
            _ => (Duration::ZERO, "404 Not Found", "{}"),
        });
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let worker = thread::spawn(move || api_loop(&rx, &events_tx));
        tx.send(connect_to(&old)).unwrap();
        assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::Connected { .. }));
        twenty_covers_on(&tx, &asked_old);

        tx.send(ApiCmd::Retarget {
            identity: old.clone(),
            session: old.clone(),
            server: new,
            token: None,
            self_signed: false,
            peer: None,
            local_token: None,
        })
        .unwrap();
        // The move is told before any cover it moved answers. The App
        // forgives what failed before a path came up, and a cover that
        // fails on the new path is not one of those.
        match next_answer(&events, Duration::from_secs(5)) {
            Event::Retargeted { .. } => {}
            other => panic!("the move was not the first thing told: {other:?}"),
        }
        // The fourteen that waited are answered while the old path still
        // holds its six: behind those, none of them would answer at all.
        for _ in 0..20 - ART_LANE_WIDTH {
            match next_answer(&events, Duration::from_secs(5)) {
                Event::AlbumArt { settled: true, .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        release.store(true, std::sync::atomic::Ordering::SeqCst);
        for _ in 0..ART_LANE_WIDTH {
            assert!(matches!(next_answer(&events, Duration::from_secs(5)), Event::AlbumArt { .. }));
        }
        assert_eq!(asked_old.load(std::sync::atomic::Ordering::SeqCst), ART_LANE_WIDTH);
        // The worker ends with its last sender.
        drop(tx);
        worker.join().unwrap();
    }
}
