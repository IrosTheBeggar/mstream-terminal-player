//! The GUI player — the mouse-first surface the Windows/macOS installers
//! launch (`mstream-player gui`), and what a bare `mstream-player` opens.
//!
//! Built the wizard's way: the kit's fixed palette and OSC 11 ground lease,
//! a `Surface` per frame, every action clickable AND keyed. Underneath it is
//! the `App` state machine and its worker pair (`crate::tui`), written for
//! the terminal player this one replaced: queueing, crossfade announcements,
//! track-end advance and session handling live there, not here. Mouse
//! clicks translate to the App's own actions (select the row, then
//! `Activate`), which keeps `handle_action`'s follow-up work — waveform
//! prefetch, the crossfade announcement — running.
//!
//! The shell: the left nav's rooms (each a module of its own under this
//! one), the live queue panel, both bottom bars against real playback, and
//! the modals the rooms open. `MSTREAM_GUI_DEMO=1` seats a fixed track for
//! looking at the bars with no server at hand.
//!
//! Design: the "mStream Player GUI" canvas + docs/ui-kit.md.

mod albums;
mod bar;
// What the browse rooms drawn by egui in the Library's frame share.
#[cfg(feature = "window")]
mod browse;
// The top strip, the bar and their popups drawn by egui in the window, and
// the host of the Library's frame (middle).
#[cfg(feature = "window")]
mod chrome;
pub(crate) mod control;
mod actions;
mod admin;
mod cover;
mod device;
mod discover;
mod dj;
mod files;
mod keep;
mod keep_doors;
mod library;
mod log_file;
// The Library's frame drawn by egui in the window: the nav, a pick's banner
// and the queue panel.
#[cfg(feature = "window")]
mod middle;
mod moods;
mod mini;
mod nav;
mod now;
mod opener;
pub(crate) mod peer_recs;
mod playlists;
mod queue;
mod search;
mod servers;
mod server_log;
mod sonic;
mod stats;
mod strip;
mod torrent;
mod torrent_meta;
mod vizwin;
#[cfg(test)]
mod wide_words;
mod ytdl;
mod ytdl_here;
mod ytdl_sheets;
mod ytdl_where;
// The GUI's own window: the desktop flavour's (`--features desktop`, or
// `window` alone); the terminal releases are built without it.
#[cfg(feature = "window")]
pub(crate) mod window;

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as TermEvent, KeyCode, KeyEvent,
    KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::config::{self, Config};
use crate::kit::{
    GroundGuard, ListView, POINTER_RESET, Surface, dim, input_display_composing, set_pointer_shape,
};
use crate::kit::pace::{Expecting, REDRAW_ANYWAY};
use crate::kit::theme::{self, legacy_conhost, th};
use crate::tui::app::{Action, App, Effect, Entry, MessageKind, Tab};
// What the shell's tests ask of the Search room.
#[cfg(test)]
use crate::tui::app::{SEARCH_CLASSES, SearchClass, SearchNode};
use crate::tui::worker::{AudioCmd, Event};
use crate::tui::{self, worker};

use bar::{BarView, Now};
#[cfg(test)]
use search::class_label;
// The strip's geometry, which the shell's tests measure.
#[cfg(test)]
use strip::{TOP_KEYS, top_rects, top_strip_end};

/// Below this the layout has nowhere honest to put the bar. The installer's
/// own window is 100×30; anyone smaller gets the mini player — the cover
/// and the transport, and a line asking for more room (`mini`).
const MIN_W: u16 = 100;
const MIN_H: u16 = 24;

const POLL: Duration = Duration::from_millis(100);
/// The next frame's wait while work is owed: covers upgrading to pixels,
/// or overlays that moved under covers drawn by the old footprints.
const HOT: Duration = Duration::from_millis(10);

// ── Actions ─────────────────────────────────────────────────────────────────

/// Everything a click or key can mean, for the whole surface.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Act {
    Nav(usize),
    ToggleQueue,
    PlayPause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    AutoDj,
    VolDown,
    VolUp,
    /// A click on volume cell `i` sets the level to (i+1)/10.
    VolSet(u8),
    /// A click on a seek cell: the fraction of the track it means.
    Seek(f64),
    /// A browse pane's row, by PANE index (a class filter upstream maps
    /// clicks through), with the verb the click meant: the row itself —
    /// select and Activate, the TUI's Enter aimed by the mouse: open the
    /// folder, drill the class or the artist, or play from the track — or
    /// one of its hover verbs. One act for every list of the App's rows.
    PaneRow(List, usize, RowVerb),
    /// A list's scrollbar and wheel (kit `scroll_list`): a step, a jump.
    ScrollBy(List, i32),
    ScrollTo(List, usize),
    /// A class chip: put the chip cursor there and flip the class.
    Chip(usize),
    /// The query card: start (or resume) editing the search text.
    EditQuery,
    /// The way back on Search's place line: one step out of a class, an
    /// artist or an album, as `h` goes. Its own, since the other rooms' ways
    /// back (`LibBack`, `BarBack`) go by their own tabs' drills.
    SearchBack,
    /// A screen: the Library, Stats, Admin or the MP3 Player from their
    /// top-bar tabs, Now Playing from `0` — it has no tab.
    Screen(Screen),
    /// The Admin tab's own pointer ways (see gui::admin): a hallway row,
    /// a column taking the keys, the log's controls.
    Adm(admin::AdmAct),
    /// The top bar's Visualizer item: open the window, or bring it to the
    /// front (docs/ux-contracts/visualizer-window.md).
    VizWindow,
    /// The quit's gate during a sync (mp3-player-screen contract, clause
    /// 57): stop at the next save and quit, or keep syncing.
    QuitSync(bool),
    /// A settings row, activated (click, Enter, Space).
    Row(usize),
    BlendDown,
    BlendUp,
    // ── Albums (see gui::albums) ────────────────────────────────────────
    /// Turn the album wall a page: -1 back, +1 forward.
    AlbPage(i32),
    /// The wall's letter strip: the visible album to bring the page to.
    AlbJump(usize),
    /// A cell on the current page, clicked: open that album.
    AlbCell(usize),
    // ── The browser bar (docs/ux-contracts/browser-top-bar.md) ──────────
    /// The bar's back ◂ — the crumb's way out, h's clickable twin.
    BarBack,
    /// Open the live list filter (the App's own prompt).
    BarFilter,
    /// Clear the filter — the [X], and Esc once typing is done.
    BarClear,
    /// The whole-list verbs, gated on the list holding playable rows.
    BarPlay,
    BarQueueAll,
    BarShuffle,
    // ── Playlists (see gui::playlists) ──────────────────────────────────
    /// The affirmative card: open the New-playlist name dialog.
    PlNew,
    /// A playlist row: select and drill into its tracks.
    PlRow(usize),
    /// The row's hover verbs — the record's ⋮ menu, worn inline.
    PlRename(usize),
    PlDelete(usize),
    /// The name dialog's action and the modals' way out.
    PlOk,
    PlCancel,
    /// The delete gate's destructive yes.
    PlConfirm,
    /// A queue row: click plays it, its hover [x] removes it.
    QueueRow(usize),
    QueueRemove(usize),
    /// Auto DJ's opening question (contract clause 2) — its two answers,
    /// the box, Recently played's list and a song of it — and the empty
    /// queue's openers (clause 16), its own Recently played list among
    /// them.
    DjChoose(usize),
    DjRemember,
    DjCancel,
    DjRecentToggle,
    DjRecentPick(usize),
    DjRecentOpen,
    DjRecentClose,
    /// The [X] on an armed pick's banner: the pick let go (Esc's twin).
    CaptureCancel,
    DjSurprise,
    DjPick,
    /// Track actions (track-actions contract): a pane row's, a queue row's
    /// or the playing card's sheet; its rows, its stars, its picker and
    /// Song info; the queue's grip and clear.
    More(crate::tui::app::Tab, usize),
    QueueMore(usize),
    QueueGrip(usize),
    QueueClear,
    /// The grip's drag over a queue item, and its end, as a face reports
    /// them that finds the item itself (the queue panel drawn by egui in
    /// the window): the cells' drag is the input half's
    /// (`actions::drag_to`, `actions::drop`).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    QueueDragTo(usize),
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    QueueDrop,
    NowMore,
    /// The Now Playing screen's own pointer ways (now-playing contract,
    /// clauses 4–5): a tab of the view's strip, a step when the strip shows
    /// arrows instead, a column of the band to seek to.
    NowTab(usize),
    NowTabStep(i32),
    NowSeek(u16),
    MoreKey,
    SheetVerb(actions::SheetAction),
    Rate(u32),
    SheetClose,
    PickPlaylist(String),
    PickNew,
    /// The name box's Create button: the typed name, as Enter takes it.
    PickCreate,
    PickClose,
    InfoClose,
    /// The Library rooms (library-rooms contract): the strip's jump and
    /// the way back — the rows are [`Act::PaneRow`]s.
    LibJump(usize),
    LibBack,
    /// The Genres list's Tags · Generated · Both (clauses 25–29).
    GenreSource(crate::api::types::GenreSource),
    /// The mood Filters (library-rooms clauses 30–36, discovery-page
    /// clause 33): the opener and the strip's words, the modal's stops and
    /// its `[ Done ]`, the strip's `[X]`.
    Mood(moods::MoodAct),
    /// The Auto DJ room (auto-dj contract, clauses 40–59, 64): its one
    /// primary — Start through the toggle (the opening question included),
    /// Stop wherever the DJ is armed — a row pressed by the pointer or by
    /// the keyboard (its sheet, its list or its switch), Preview, First
    /// song's list, a sheet's controls, quick config over the bar, and the
    /// Seeds sheet's controls and its row menu.
    DjStartStop,
    DjRow(dj::Row),
    DjRowKey(dj::Row),
    DjPreview,
    DjFirst(crate::dj::EmptyQueueStart),
    DjFirstClose,
    DjSheet(dj::SheetAct),
    DjQuick(dj::QuickAct),
    DjSeeds(dj::SeedsAct),
    // ── Sonic path (see gui::sonic) ─────────────────────────────────────
    /// A setup card's body or a results chip: open the pick-methods menu.
    SonMenu(crate::tui::app::SonicSide),
    /// The menu's rows — the three ways an end gets its song.
    SonUse(crate::tui::app::SonicSide),
    SonRandom(crate::tui::app::SonicSide),
    SonBrowse(crate::tui::app::SonicSide),
    /// The filled card's [X].
    SonClear(crate::tui::app::SonicSide),
    SonMenuClose,
    /// A length-bar cell, clicked: the stop count it means.
    SonLen(u32),
    /// Build the journey — also the results' Regenerate and the failure
    /// states' Retry, which are Build by other names.
    SonBuild,
    SonStartOver,
    /// A stop row: play the journey from there. The hover [+] queues it.
    SonRow(usize),
    SonQueueStop(usize),
    SonPlay,
    SonQueueAll,
    SonSave,
    /// The save prompt's button pair; typing forwards to the App's line.
    SonSaveOk,
    SonSaveCancel,
    // ── Servers (see gui::servers) ──────────────────────────────────────
    /// The header's server label: toggle the switcher dropdown.
    SrvMenu,
    /// The room's "Try again" on a server that would not answer.
    SrvRetry,
    /// Open the add-server form (the header [+], the dropdown's last row,
    /// the room's add row, the no-server screen's button).
    SrvAdd,
    SrvCloseDrop,
    /// Room rows: select, and the selected row's action words. Switch is
    /// also what a dropdown row means. The verbs carry the server's identity
    /// and no place in the list, which a session that is saved between the
    /// draw and the press gives to another server (contract clause 4). An
    /// identity may be dumped: it is an address or a public key, no code.
    SrvRow(usize),
    SrvSwitch(String),
    SrvEdit(String),
    SrvDefault(String),
    SrvQr(String),
    /// Opens the remove confirmation — for a saved server, and for a
    /// peer's record once its parent stopped listing it, where the word
    /// is Forget (contract clause 25); the bool answers it.
    SrvRemove(String),
    SrvConfirm(bool),
    /// A federated peer's verbs: park it, offer it again (contract clauses
    /// 23–24).
    SrvHide(String),
    SrvShow(String),
    /// The form's fields, checkboxes and buttons.
    FormFocus(usize),
    FormToggle(usize),
    /// The chooser page's two ways in: 0 standard, 1 Quick Connect.
    FormMethod(usize),
    /// A discovered server's row: carry it to the standard page.
    FormPick(usize),
    /// One page back (closing from the chooser).
    FormBack,
    FormSubmit,
    FormCancel,
    QrClose,
    // ── Add torrent (see gui::torrent) ──────────────────────────────────
    /// The room's controls, its list's and its sheets'.
    Tor(torrent::TorAct),
    // ── Discover (see gui::discover) ────────────────────────────────────
    /// The Discover room's own pointer ways: its tabs, rows and their
    /// verbs, the two dropdowns, a lead's menu, the seeds modal, the card.
    Disc(discover::DiscAct),
    // ── Peer recs (see gui::peer_recs) ──────────────────────────────────
    /// The Peer recs room's own pointer ways: its tabs, cells and slots,
    /// the verbs line, the band, the panes' buttons and the taste bar's
    /// header and modals (peer-recs contract §1.2).
    Peer(peer_recs::PeerAct),
    // ── Add from YouTube (see gui::ytdl) ────────────────────────────────
    /// The room's controls, its list's, its sheets' and its windows'.
    Yt(ytdl::YtAct),
    /// A connected server's header line's word, "keep a copy", or
    /// the page's copy state standing in its place: `c` with the cursor
    /// stowed (keep-a-copy spec §4.1).
    KeepWord,
    /// A modal's whole-screen backdrop: swallow the click.
    Guard,
}

/// The lists the shell scrolls, one per viewport — the App's browse panes
/// as each room shows them, and the shell's own (the queue panel, the
/// sonic results, the DJ's Genres sheet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum List {
    Files,
    Search,
    Library,
    AlbumTracks,
    Playlists,
    PlaylistTracks,
    Queue,
    Sonic,
    /// The open DJ sheet's list: Genres' genres, Play from's servers and
    /// folders.
    DjSheet,
    /// The Discover room's table: its rows live on the App (`App.taste`).
    Discover,
    /// The Peer recs room's grid: its leads live on the App
    /// (`App.peer_recs`), in blocks of two columns.
    PeerRecs,
    /// Song Info's facts over the track sheet: a view with no cursor.
    Info,
    /// The add-to-playlist picker's names, its cursor kept in sight as
    /// the keys walk it.
    Picker,
}

impl List {
    /// The App pane a list's rows live in — `None` for the shell's own
    /// lists, which carry no [`Act::PaneRow`].
    fn tab(self) -> Option<Tab> {
        match self {
            List::Files => Some(Tab::Files),
            List::Search => Some(Tab::Search),
            List::Library | List::AlbumTracks | List::Playlists | List::PlaylistTracks => Some(Tab::Library),
            List::Queue
            | List::Sonic
            | List::DjSheet
            | List::Discover
            | List::PeerRecs
            | List::Info
            | List::Picker => None,
        }
    }
}

/// The screens: the Library — the nav column and its rooms, with the queue
/// panel and the bar under it — and Now Playing, the TUI's view of the
/// playing track, which opens on `0` and has no top-bar tab of its own
/// (hidden 2026-09-27; the Library tab is the way back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Library,
    NowPlaying,
    /// The stats page, hosted (docs/ux-contracts/stats-screen.md).
    Stats,
    /// The admin rooms and the server's log, hosted (docs/ux-contracts/
    /// admin-screen.md).
    Admin,
    /// The MP3 player's firmware page, `device flash` with no flags,
    /// hosted (docs/ux-contracts/mp3-player-screen.md).
    Device,
}

/// The sub-view a Settings room shows in place of its rows. At most one is
/// open, so the flags this replaces can no longer disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsRoom {
    Servers,
}

/// What a click on a pane row meant: the row itself, or one of the hover
/// verbs the track-actions contract names (clause 32 of multi-server for
/// their meanings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowVerb {
    Open,
    Queue,
    Next,
    Now,
}

// ── Navigation ──────────────────────────────────────────────────────────────

/// The sidebar, in draw order — every row is a room of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavId {
    Files,
    Albums,
    Artists,
    Genres,
    Recent,
    Playlists,
    Search,
    Settings,
    /// Capability-gated, drawn under TOOLS but LAST of the digits: they
    /// assign by index, and a room that comes and goes with the server
    /// must never renumber the rooms that don't (contract §1).
    Sonic,
    /// The Auto DJ room (auto-dj contract, entry point 2): the first row of
    /// the TOOLS group, where the record's browse root and desktop rail
    /// keep it. The tenth room has no digit — `0` is the Now Playing
    /// screen — and answers `D`.
    Dj,
    /// The play lists (library-rooms contract, clauses 21–24), drawn at the
    /// LIBRARY group's end but last in the array: rooms past the digits
    /// are the pointer's.
    LastPlayed,
    MostPlayed,
    /// The history-seeded Discover room (discovery-page contract, clause
    /// 2): drawn third in TOOLS, late in the array — no digit, `G`.
    Discover,
    /// The songs you rated (library-rooms contract, clause 37): drawn in
    /// the LIBRARY group after Recent, past the digits in the array — no
    /// digit.
    Rated,
    /// The Add a torrent room (add-torrent contract, entry point 1) and
    /// Add from YouTube's (its contract, entry point 1): drawn last in
    /// TOOLS, after Peer recs, past the digits in the array — no digit, no
    /// letter. Add YouTube rides its room's gates, hidden, never greyed.
    Torrent,
    YouTube,
    /// The Peer recs room (peer-recs contract §1.1): drawn in TOOLS under
    /// Discover, last in the array — no digit, `R`. It rides its own gate
    /// and hides for a peer, never greyed.
    PeerRecs,
}

const NAV: [NavId; 17] = [
    NavId::Files,
    NavId::Albums,
    NavId::Artists,
    NavId::Genres,
    NavId::Recent,
    NavId::Playlists,
    NavId::Search,
    NavId::Settings,
    NavId::Sonic,
    NavId::Dj,
    NavId::LastPlayed,
    NavId::MostPlayed,
    NavId::Discover,
    NavId::Rated,
    NavId::Torrent,
    NavId::YouTube,
    NavId::PeerRecs,
];

impl NavId {
    fn label(self) -> String {
        match self {
            NavId::Files => t!("gui.nav.files").to_string(),
            NavId::Albums => t!("gui.nav.albums").to_string(),
            NavId::Artists => t!("gui.nav.artists").to_string(),
            NavId::Genres => t!("gui.nav.genres").to_string(),
            NavId::Recent => t!("gui.nav.recent").to_string(),
            NavId::Playlists => t!("gui.nav.playlists").to_string(),
            NavId::Search => t!("gui.nav.search").to_string(),
            NavId::Settings => t!("gui.nav.settings").to_string(),
            NavId::Sonic => t!("gui.nav.sonic").to_string(),
            NavId::Dj => t!("gui.nav.dj").to_string(),
            NavId::LastPlayed => t!("gui.nav.last_played").to_string(),
            NavId::MostPlayed => t!("gui.nav.most_played").to_string(),
            NavId::Discover => t!("gui.nav.discover").to_string(),
            NavId::Rated => t!("gui.nav.rated").to_string(),
            NavId::Torrent => t!("gui.nav.add_torrent").to_string(),
            NavId::YouTube => t!("gui.nav.add_youtube").to_string(),
            NavId::PeerRecs => t!("gui.nav.peer_recs").to_string(),
        }
    }
}

const FILES_NAV: usize = 0;
const ALBUMS_NAV: usize = 1;
const ARTISTS_NAV: usize = 2;
const GENRES_NAV: usize = 3;
const RECENT_NAV: usize = 4;
const SEARCH_NAV: usize = 6;
const PLAYLISTS_NAV: usize = 5;
const SETTINGS_NAV: usize = 7;
const SONIC_NAV: usize = 8;
const DJ_NAV: usize = 9;
const LAST_PLAYED_NAV: usize = 10;
const MOST_PLAYED_NAV: usize = 11;
const DISCOVER_NAV: usize = 12;
const RATED_NAV: usize = 13;
const TORRENT_NAV: usize = 14;
const YOUTUBE_NAV: usize = 15;
const PEER_RECS_NAV: usize = 16;

// ── Settings rows ───────────────────────────────────────────────────────────

/// The Settings room's rows, by index: the crossfade group — the same
/// knobs the classic TUI's Settings tab drives, read from and written to
/// the shared App — then the servers doorway.
const ROW_BLEND: usize = 0;
const ROW_GAPLESS: usize = 1;
const ROW_BLEND_SKIPS: usize = 2;
const ROW_PAUSE_FADE: usize = 3;
/// The queue and the place in it come back on launch (contract clause 39).
const ROW_RESUME: usize = 4;
const ROW_MANAGE: usize = 5;
/// The torrents group: the ask-me switch for torrents arriving from
/// outside (the Add-torrent room itself is the nav's).
const ROW_ASK: usize = 6;
const ROW_HINTS: usize = 7;
const SET_ROWS: usize = 8;

/// Seconds of blend as a person reads them (the TUI's own spelling).
fn fmt_blend(seconds: f32) -> String {
    if seconds <= 0.0 {
        t!("gui.set.blend_off").to_string()
    } else if seconds.fract() == 0.0 {
        format!("{seconds:.0}s")
    } else {
        format!("{seconds:.1}s")
    }
}

// ── State ───────────────────────────────────────────────────────────────────

/// Which of the chrome's parts egui draws this frame, in the GUI's own
/// window (src/gui/chrome.rs): the strip (with its tooltips and the server
/// menu), the bar, quick config, the Library's frame (the nav, a pick's
/// banner and the queue panel; src/gui/middle.rs), and inside it the room
/// up where that room has an egui face of its own. None in a terminal, and
/// wherever a part's egui face cannot draw, when the cells draw it as they
/// always have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Faces {
    pub strip: bool,
    pub bar: bool,
    pub quick: bool,
    pub middle: bool,
    /// The room up has an egui face of its own inside the frame where it is
    /// one that has (Files, src/gui/files.rs; the six list rooms,
    /// src/gui/library.rs; the walls and the album's page,
    /// src/gui/albums.rs; and Search, src/gui/search.rs), whoever's server is
    /// browsed: the cells mark its slot and draw nothing there. Never without
    /// `middle`.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub room: bool,
    /// The scrim over the whole window, strip and bar included, while a
    /// modal that dims it is up (`Gui::dims_the_window`): painted by the
    /// chrome's pass under its popups, cut round what the cells stack from
    /// the modal layers' mark on.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub scrim: bool,
    /// The GUI's modal layer, drawn by egui on the chrome: the track sheet
    /// and its layers, and with `middle` the empty queue's Recently played
    /// list. The cells mark their slots and draw nothing there.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub layers: bool,
}

/// The note line's two hands, the shell's and the App's: what each said last.
/// The App writes its own from hundreds of places that know of no other, so
/// a frame looks at which of them has changed.
#[derive(Default)]
struct Heard {
    note: Option<(String, bool)>,
    message: Option<(String, MessageKind)>,
    /// The App's is the newer.
    apps: bool,
}

pub(crate) struct Gui {
    /// The shared player state machine — the same App the TUI drives.
    app: App,
    /// Effects the App handed back, waiting for the next dispatch.
    pending: Vec<Effect>,
    config: Config,
    /// A config that failed to LOAD is never written back — the wizard and
    /// player rule, kept here too.
    config_ok: bool,
    /// Why it failed, for what is asked to be kept and is not.
    config_fault: Option<String>,
    ui: Surface<Act>,
    /// Index into [`NAV`].
    active: usize,
    /// The session (`App::session_gen`) the Library's room was last asked
    /// under; `None` for one opened with no session up. Of whichever room is
    /// up, not of one by name: a pick shows Files over the room that asked
    /// for it, and coming home from it is no arrival ([`Gui::settle_room`]).
    room_gen: Option<u64>,
    /// The Settings keyboard cursor: None is stowed (the kit's resting
    /// state — ↓ picks it up, Esc stows it).
    cursor: Option<usize>,
    queue_open: bool,
    /// The two notes as the last frame had them, and which is the newer.
    heard: Heard,
    /// When a key or a button was last pressed, but for the press that picked a
    /// server: a sign-in that opens by itself waits for the hands to rest
    /// ([`servers::settle`]).
    pressed_at: Option<Instant>,
    /// One line above the bar: (text, is_error). Gui-local; the App's own
    /// message shows when this is empty, or when it is the newer
    /// ([`Gui::hear`]).
    note: Option<(String, bool)>,
    /// `MSTREAM_GUI_DEMO=1`: a fixed track shown while the App is idle.
    demo: Option<Now>,
    demo_paused: bool,
    /// The Files and Search lists' viewports (the kit's table contract: a
    /// keyboard move reveals, the wheel scrolls freely).
    files_view: ListView,
    search_view: ListView,
    /// The chips' hand among the five class chips, where it is and whether it
    /// is up (the kit's list-cursor law, the chips' own: ← → and `t` bring it
    /// up, Esc and a press stow it), and which classes the menu shows — the
    /// search params. The server answers every class in one reply, so the
    /// choice is instant and free to change.
    chip: usize,
    chip_held: bool,
    classes_on: [bool; 5],
    /// The queue panel's viewport, and the playing track last seen — the
    /// panel reveals the playing row only when the TRACK changes (a row
    /// removed above it moves its index, not the music), so the wheel can
    /// roam freely in between (the kit's table contract).
    queue_view: ListView,
    last_playing: Option<String>,
    /// The size of the last drawn frame, for hit zones the event loop
    /// needs outside a draw (the wheel's queue-vs-content split, the
    /// album wall's grid geometry).
    last_width: u16,
    last_height: u16,
    /// Which of the top bar's screens is up.
    screen: Screen,
    /// The Now Playing screen's own state: its cover slot.
    now: now::NowUi,
    /// The Stats screen's page, while the screen is up.
    stats: stats::StatsUi,
    /// The window's egui panel, when the GUI is drawn in a window of its
    /// own: a page that has an egui face draws into it instead of cells
    /// (window/panel.rs). The Stats screen is its first tenant.
    #[cfg(feature = "window")]
    panel: Option<std::sync::Arc<window::panel::Panel>>,
    /// Which of the chrome's parts egui draws this frame.
    faces: Faces,
    /// The chrome's egui face's state between frames (src/gui/chrome.rs).
    #[cfg(feature = "window")]
    chrome: chrome::ChromeUi,
    /// The Library's frame while egui draws it: its slot in this frame's
    /// draw, and where the last pass drew its chip (src/gui/middle.rs).
    #[cfg(feature = "window")]
    middle: middle::MiddleUi,
    /// The Admin screen: its hallway, the room it hosts and the log.
    admin: admin::AdminUi,
    /// The MP3 Player screen's firmware page, while the screen is up.
    device: device::DeviceUi,
    /// The visualizer window's child process, while one is open.
    vizwin: vizwin::VizWindow,
    /// The Settings sub-view standing in for its rows, when one is open.
    settings_room: Option<SettingsRoom>,
    /// The saved-server surfaces: dropdown, form, room, pairing QR.
    servers: servers::ServersUi,
    /// The album wall: its page, cell cursor, and per-slot cover caches.
    albums: albums::AlbumsUi,
    /// The queue panel: its per-row cover caches.
    queue: queue::QueueUi,
    /// The sonic path room: its menu, setup cursor and results wheel.
    sonic: sonic::SonicUi,
    /// The playlists room: its dialogs and the two levels' wheels.
    playlists: playlists::PlaylistsUi,
    /// The Add-torrent room: its form, its sheets, what it sent and its
    /// threads.
    torrent: torrent::TorrentUi,
    /// Add from YouTube: the server's facts, the job tracker, the room's
    /// form and its list, the sheets and windows over them.
    ytdl: ytdl::YtUi,
    /// The Auto DJ room: its cursor, the sheet over it, its lists and the
    /// bar's quick config.
    dj: dj::DjUi,
    /// The Library rooms: the list's scroll and the artist wall's state.
    library: library::LibraryUi,
    /// Track actions: the sheet, its picker and info, a grip drag.
    actions: actions::ActionsUi,
    /// The bar card's cover and the mini player's, a slot each — see
    /// [`draw_card_cover`].
    card: Option<cover::Slot>,
    mini_cover: Option<cover::Slot>,
    /// The Discover room: its cursor, wheel, hanging lists and seeds modal.
    discover: discover::DiscoverUi,
    /// The Peer recs room: its cursor, tabs stop, grid scroll and the taste
    /// bar's modals (the answers are the App's `peer_recs`).
    peer_recs: peer_recs::PeerRecsUi,
    /// The mood Filters' choices, a room each, and the open modal's draft.
    moods: moods::MoodRooms,
    /// Keep a copy's ways in from the browse rooms: what their marks last
    /// asked.
    doors: keep_doors::DoorsUi,
    /// The queue's highlighted row last drawn, so a new one is revealed.
    last_qsel: Option<usize>,
    /// The last frame left paced work unfinished (covers still waiting to
    /// upgrade to pixels): the event loop shortens its idle wait so the
    /// next frame comes promptly instead of a poll tick later.
    hot: bool,
    /// When a setting last changed, while the change is not yet on disk:
    /// the file is written once the changes rest (see [`PREFS_REST`]).
    prefs_unsaved: Option<Instant>,
    /// What `[player.dj]` keeps of the seed lists, as last seen (auto-dj
    /// decision 38): when it moves — whoever moved it, the engine's Stay
    /// close admission, a chosen first song, a new queue's ticked box, or a
    /// song's tags landing on a kept row included (decision 44) — the
    /// settings are saved soon.
    seeds_kept: u64,
}

/// How long settings rest before they are written: a held ← on the blend
/// or an Auto DJ bar steps at the key repeat, each step used to be a load,
/// a serialize and a full flush of the drive, and now the file is written
/// once, after (performance audit #86). Short, so a crash or a closed
/// window costs a third of a second of choices at most.
const PREFS_REST: Duration = Duration::from_millis(300);

impl Gui {
    fn new(config: Config, config_ok: bool, mut app: App) -> Self {
        // The tests assert the modern glyphs whatever console runs them.
        #[cfg(test)]
        crate::kit::theme::pin_modern_terminal();
        // Play from is this shell's (the room's sheet, quick config): Start
        // goes to its home.
        app.dj_shows_play_from = true;
        // So is the Seeds sheet: the owner's answers for its lists hold here
        // (auto-dj decision 41).
        app.dj_shows_seeds = true;
        let mut ui = Surface::new();
        ui.key_hints = config.gui.key_hints;
        // The Discover room's memories of its own (discovery-page clauses
        // 15 and 40): the window and the tab in front, seeded before the
        // first frame.
        if let Some(tab) = config.gui.discover_tab.as_deref().and_then(crate::tui::app::TasteTab::parse) {
            app.taste.tab = tab;
        }
        app.taste.window = config.gui.discover_window.and_then(crate::tui::app::taste::taste_window);
        let seeds_kept = app.seeds.kept_hash(app.dj_shows_seeds);
        Gui {
            app,
            pending: Vec::new(),
            config,
            config_ok,
            config_fault: None,
            ui,
            active: FILES_NAV,
            room_gen: None,
            cursor: None,
            queue_open: true,
            heard: Heard::default(),
            pressed_at: None,
            note: None,
            demo: None,
            demo_paused: false,
            files_view: ListView::default(),
            search_view: ListView::default(),
            chip: 0,
            chip_held: false,
            classes_on: [true; 5],
            queue_view: ListView::default(),
            last_playing: None,
            last_width: MIN_W,
            last_height: MIN_H,
            screen: Screen::Library,
            now: now::NowUi::new(),
            stats: stats::StatsUi::default(),
            #[cfg(feature = "window")]
            panel: None,
            faces: Faces::default(),
            #[cfg(feature = "window")]
            chrome: chrome::ChromeUi::default(),
            #[cfg(feature = "window")]
            middle: middle::MiddleUi::default(),
            admin: admin::AdminUi::new(),
            device: device::DeviceUi::default(),
            vizwin: vizwin::VizWindow::new(),
            settings_room: None,
            servers: servers::ServersUi::new(),
            albums: albums::AlbumsUi::new(),
            queue: queue::QueueUi::new(),
            sonic: sonic::SonicUi::new(),
            playlists: playlists::PlaylistsUi::new(),
            torrent: torrent::TorrentUi::new(),
            ytdl: ytdl::YtUi::new(),
            dj: dj::DjUi::new(),
            library: library::LibraryUi::new(),
            actions: actions::ActionsUi::new(),
            card: None,
            mini_cover: None,
            discover: discover::DiscoverUi::new(),
            peer_recs: peer_recs::PeerRecsUi::default(),
            moods: moods::MoodRooms::default(),
            doors: keep_doors::DoorsUi::default(),
            last_qsel: None,
            hot: false,
            prefs_unsaved: None,
            seeds_kept,
        }
    }

    fn pend(&mut self, effects: Vec<Effect>) {
        // The App's own bookkeeping for what is about to go out — the Play
        // that arms the starting gate, the Stop that closes the play's
        // session — runs for a direct call the way it runs inside
        // `handle_action` (idempotent for effects that already had it).
        self.app.note_pending(&effects);
        self.pending.extend(effects);
        // Every App call's batch comes through here: a mood ask the App
        // just put back takes the room's choice back with it, and an armed
        // DJ whose queue ran out asks what was played last.
        moods::follow_ask(self);
        dj::follow(self);
    }

    /// Hand `action` to the App. Search's box takes keys only while Search is
    /// the room up, and the App asks an open one before anything else. `Nav`
    /// ends the typing as it leaves; the ways to another room that are no nav
    /// row (a pick's way home, the Seeds sheet's Add song, the App leaving
    /// its full-screen view) have it ended here, before the first action the
    /// box would have taken unseen.
    fn forward(&mut self, action: Action) {
        if self.active != SEARCH_NAV {
            search::end_edit(self);
        }
        let effects = self.app.handle_action(action);
        self.pend(effects);
        self.sync_screen();
    }

    /// The App can leave its full-screen view on its own — arming a pick
    /// puts the browser up, the sonic tab opens on the browser screen — and
    /// this shell's screen must follow, else the keys drive a pane nobody
    /// can see (now-playing contract, the states).
    ///
    /// Auto DJ's first song is asked for from no room of its own, so the room
    /// that is up stays up, or under the tab in front. Arming puts the App on
    /// Files, as it does for every pick, and the room's filter, its count and
    /// its way back are read off the App's pane: so the App comes back to the
    /// room's.
    fn sync_screen(&mut self) {
        if self.screen == Screen::NowPlaying && !self.app.fullscreen {
            now::leave(self);
            self.screen = Screen::Library;
            self.active = match self.app.tab {
                Tab::SonicPath => SONIC_NAV,
                Tab::Files => FILES_NAV,
                Tab::Search => SEARCH_NAV,
                _ => self.active,
            };
        } else if self.app.capture == Some(crate::tui::app::Capture::DjSeed) && self.browse_room_active() {
            self.app.tab = self.browse_tab();
        }
    }

    /// Forward an Activate that may answer an armed pick — and when it
    /// does, follow the answer home to the room that asked (sonic-path
    /// clause 12; discovery-page clause 14, the same grammar; the record
    /// re-pushes its screen the same way).
    fn forward_capturing(&mut self, action: Action) {
        let armed = self.app.capture;
        // Which room armed a seed pick is read before the answer lands: the
        // landing lets it go (peer-recs build plan D32).
        let room_pick = peer_recs::picking(&self.app);
        self.forward(action);
        if self.app.capture.is_none()
            && let Some(armed) = armed
        {
            self.pick_home(armed, room_pick);
        }
    }

    /// Where a pick that is gone, answered or let go, leads: home to the room
    /// that asked, whatever screen it was on. Never while it still stands.
    /// `room_pick` tells the Peer recs room's seed pick from Discover's,
    /// read before the pick went.
    fn pick_home(&mut self, pick: crate::tui::app::Capture, room_pick: bool) {
        use crate::tui::app::Capture;
        match pick {
            Capture::Sonic(_) => {
                // Home to the Library by the screens' own door, so the screen
                // the pick was let go on goes with it: the MP3 Player tab's
                // page (mp3-player-screen clause 8), the Stats page, the
                // Admin room and its log — and the App's full-screen flag
                // follows.
                self.act(Act::Screen(Screen::Library));
                self.active = SONIC_NAV;
                self.app.tab = Tab::SonicPath;
            }
            Capture::TasteSeed if room_pick => peer_recs::returned(self),
            Capture::TasteSeed => discover::returned(self),
            // Add song's: the Seeds sheet over the Auto DJ room (auto-dj
            // clause 65).
            Capture::Seeds(list) => dj::seeds_returned(self, list),
            // The DJ's first song was asked from no room of its own.
            Capture::DjSeed => {}
        }
    }

    /// Let an armed pick go outright, whatever is being typed over it: an
    /// open prompt (Search's box, a filter, the full-screen view's word
    /// field) takes a Cancel each, and the pick the last. True once none
    /// stands. Never a Cancel with no pick to let go. The bound is for a
    /// prompt no Cancel closes; the App has none.
    fn let_pick_go(&mut self) -> bool {
        for _ in 0..8 {
            if self.app.capture.is_none() {
                break;
            }
            self.cancel();
        }
        self.app.capture.is_none()
    }

    /// One Cancel with a pick armed. A filter being typed is the room's that
    /// is up, whatever pane the App is on: on another's, the Cancel would
    /// empty that one's filter and leave the room narrowed. By `active`,
    /// which the room keeps under another screen.
    fn cancel(&mut self) {
        if self.app.filtering {
            self.app.tab = self.browse_tab();
        }
        self.forward(Action::Cancel);
    }

    /// Settings changes persist as they happen — a GUI that loses a choice
    /// to a crash feels broken in a way a TUI never quite does.
    ///
    /// Loads fresh before writing: other flows save behind this copy's back
    /// (a connect's SaveSession touches the server list, the servers room
    /// edits it), and writing the boot-time copy wholesale would undo them.
    /// What it writes of the player's comes from the App as it stands, so a
    /// change still waiting to be written (see [`Gui::save_soon`]) goes too.
    fn save_now(&mut self) {
        self.prefs_unsaved = None;
        if !self.config_ok {
            return;
        }
        let mut config = match config::load() {
            Ok(config) => config,
            Err(e) => {
                self.note = Some((servers::could_not_save(&e), true));
                return;
            }
        };
        config.player.adopt(self.app.prefs());
        config.gui.key_hints = self.config.gui.key_hints;
        config.gui.discover_tab = self.config.gui.discover_tab.clone();
        config.gui.discover_window = self.config.gui.discover_window;
        config.gui.genre_source = self.config.gui.genre_source.clone();
        match config::save(&config) {
            Ok(()) => self.config = config,
            Err(e) => self.note = Some((servers::could_not_save(&e), true)),
        }
    }

    /// A player setting changed: written once the changes rest
    /// ([`PREFS_REST`]), so a held key's every step is not a write of its
    /// own. Only the player's settings wait — they live in the App, which
    /// no reload of the config replaces; the GUI's own section is written
    /// at once ([`Gui::set_key_hints`]).
    fn save_soon(&mut self) {
        self.prefs_unsaved = Some(Instant::now());
    }

    /// Once a pass: what the seed lists keep, moved by whoever moved it, is
    /// a change to write (auto-dj decision 38); the settings are written
    /// once they have rested.
    fn save_rested(&mut self) {
        let kept = self.app.seeds.kept_hash(self.app.dj_shows_seeds);
        if kept != self.seeds_kept {
            self.seeds_kept = kept;
            self.save_soon();
        }
        if self.prefs_unsaved.is_some_and(|since| since.elapsed() >= PREFS_REST) {
            self.save_now();
        }
    }

    /// Before the config is read back from disk (a reload, another flow's
    /// load-and-save): settings still waiting are written first, so the
    /// file the reload reads is the file the screen shows.
    fn flush_prefs(&mut self) {
        if self.prefs_unsaved.is_some() {
            self.save_now();
        }
    }

    /// The blend walks whole seconds and snaps toward the pressed direction
    /// (the TUI's rule: a hand-written 4.5 steps to 5 and 4, never 5.5).
    fn adjust_blend(&mut self, delta: i32) {
        let current = self.app.crossfade;
        let snapped = if delta > 0 { current.floor() + 1.0 } else { current.ceil() - 1.0 };
        self.app.crossfade = snapped.clamp(0.0, 30.0);
        let set = AudioCmd::SetCrossfade(self.app.crossfade);
        self.pend(vec![Effect::Audio(set)]);
        self.save_soon();
    }

    fn adjust_row(&mut self, row: usize, delta: i32) {
        match row {
            // ← on a doorway row would "adjust" into the room; only an
            // activation (Enter, click, →) opens it.
            ROW_MANAGE if delta > 0 => servers::open_room(self),
            ROW_ASK => {
                let ask = !self.config.torrent.ask;
                torrent::set_ask(self, ask);
            }
            ROW_BLEND => self.adjust_blend(delta),
            ROW_GAPLESS => {
                self.app.gapless = !self.app.gapless;
                let cmd = AudioCmd::SetGapless(self.app.gapless);
                self.pend(vec![Effect::Audio(cmd)]);
                self.save_soon();
            }
            ROW_BLEND_SKIPS => {
                self.app.blend_skips = !self.app.blend_skips;
                let cmd = AudioCmd::SetBlendSkips(self.app.blend_skips);
                self.pend(vec![Effect::Audio(cmd)]);
                self.save_soon();
            }
            ROW_PAUSE_FADE => {
                self.app.pause_fade = !self.app.pause_fade;
                let cmd = AudioCmd::SetPauseFade(self.app.pause_fade);
                self.pend(vec![Effect::Audio(cmd)]);
                self.save_soon();
            }
            ROW_RESUME => {
                self.app.resume_queue = !self.app.resume_queue;
                self.save_soon();
            }
            ROW_HINTS => self.set_key_hints(!self.config.gui.key_hints),
            _ => {}
        }
        // A setting that goes with the player when it closes says so.
        if matches!(row, ROW_BLEND | ROW_GAPLESS | ROW_BLEND_SKIPS | ROW_PAUSE_FADE | ROW_RESUME | ROW_HINTS)
            && let Some(words) = servers::unsaved(self)
        {
            self.note = Some((words, true));
        }
    }

    /// Show or hide the keyboard's names — the footer line and the tails
    /// on tooltips — and remember it in the shell's own section.
    fn set_key_hints(&mut self, on: bool) {
        self.config.gui.key_hints = on;
        self.ui.key_hints = on;
        self.save_now();
    }

    /// Volume set directly (the ten cells) — the one write that goes past
    /// `handle_action`, because a parameterized action has no place in the
    /// keymap's name tables. No follow-up work depends on volume, so the
    /// funnel loses nothing.
    fn set_volume(&mut self, volume: f32) {
        self.app.volume = volume.clamp(0.0, 1.0);
        let cmd = AudioCmd::SetVolume(self.app.volume);
        self.pend(vec![Effect::Audio(cmd)]);
    }

    /// Everything a click or key resolved to. Returns true to quit.
    pub(super) fn act(&mut self, act: Act) -> bool {
        self.app.rows_in_use();
        // The MP3 Player tab's write cannot be left (mp3-player-screen
        // contract, clause 9): whatever asks — a key, a click, a room's own
        // way to another room — the screen stays while the page writes.
        if device::writing(self) && matches!(act, Act::Screen(_) | Act::Nav(_) | Act::CaptureCancel) {
            return false;
        }
        if search::acts_on_the_list(&act) {
            search::end_edit(self);
        }
        if actions::act(self, &act) {
            return false;
        }
        if dj::act(self, &act) {
            return false;
        }
        if servers::act(self, &act) {
            return false;
        }
        if albums::act(self, &act) {
            return false;
        }
        if library::act(self, &act) {
            return false;
        }
        if moods::act(self, &act) {
            return false;
        }
        if sonic::act(self, &act) {
            return false;
        }
        if discover::act(self, &act) {
            return false;
        }
        if peer_recs::act(self, &act) {
            return false;
        }
        if playlists::act(self, &act) {
            return false;
        }
        if search::act(self, &act) {
            return false;
        }
        if torrent::act(self, &act) {
            return false;
        }
        if ytdl::act(self, &act) {
            return false;
        }
        if admin::act(self, &act) {
            return false;
        }
        match act {
            Act::CaptureCancel => {
                // The banner's [X] lets any pick go in one press, the prompt
                // open over it too, and home to the room that asked
                // (sonic-path contract, clause 12; discovery-page clause 14;
                // peer-recs build plan D32; auto-dj clause 65) only once it
                // is gone. Whose it is is read before it goes.
                let (pick, room_pick) = (self.app.capture, peer_recs::picking(&self.app));
                if self.let_pick_go()
                    && let Some(pick) = pick
                {
                    self.pick_home(pick, room_pick);
                }
            }
            Act::Screen(screen) => {
                let was = self.screen;
                self.screen = screen;
                // The App's full-screen flag follows the screen, so its keys
                // mean here what they mean in the TUI's view (now-playing
                // contract, the states) — and the view's own modes go down
                // with it.
                self.app.fullscreen = screen == Screen::NowPlaying;
                if was == Screen::NowPlaying && screen != Screen::NowPlaying {
                    now::leave(self);
                }
                if screen != Screen::Library {
                    self.cursor = None;
                    self.servers.drop_open = false;
                    // The Peer recs room is not drawn under another screen:
                    // its clip ends, its poll pauses (peer-recs contract
                    // §1.8). Not for the Library itself: a pick's way home
                    // comes back by this door and covers nothing.
                    peer_recs::hidden(self);
                }
                // The Stats screen's page lives as long as the screen: built
                // from the session on entry, dropped on leaving (stats-screen
                // contract, the states).
                if screen == Screen::Stats && was != Screen::Stats {
                    stats::open(self);
                } else if screen != Screen::Stats {
                    stats::close(self);
                }
                // The Admin screen's room and log likewise (admin-screen
                // contract, clause 11).
                if screen == Screen::Admin && was != Screen::Admin {
                    admin::open(self);
                } else if screen != Screen::Admin {
                    admin::close(self);
                }
                // The MP3 Player screen's page likewise: built on entry, its
                // worker with it, and dropped on leaving (mp3-player-screen
                // contract, clauses 5 and 8).
                if screen == Screen::Device && was != Screen::Device {
                    device::open(self);
                } else if screen != Screen::Device {
                    device::close(self);
                }
                // Back on Search it is arrived at as by its nav row: a
                // session changed under another screen, or a search that
                // failed there, opened no box behind it.
                if screen == Screen::Library && was != Screen::Library && self.active == SEARCH_NAV && self.app.connected {
                    self.room_gen = Some(self.app.session_gen());
                    search::arrive(self);
                }
            }
            Act::VizWindow => vizwin::toggle(self),
            Act::QuitSync(yes) => device::quit_answer(self, yes),
            Act::Nav(i) => {
                // A room the session has not: its row is not drawn, and its
                // key is as dead, whatever screen it was pressed on
                // (library-shell clause 3).
                if !nav::shown(self, i) {
                    return false;
                }
                // The room already up, chosen again: the Library rooms ask
                // the server afresh (below).
                let again = i == self.active && self.screen == Screen::Library;
                // The room the row was asked from: the Discover room asks
                // again when its own row (or `G`) is pressed while it is up.
                let was = (self.screen == Screen::Library).then_some(self.active);
                // A nav row is the Library's: it brings that screen back.
                if self.screen == Screen::NowPlaying {
                    now::leave(self);
                }
                self.screen = Screen::Library;
                self.app.fullscreen = false;
                stats::close(self);
                admin::close(self);
                device::close(self);
                // A filter describes the list it was typed against —
                // leaving the room closes the prompt and lets the value
                // go (browser-top-bar clause 24, the nav half). A search
                // being typed ends with its room too.
                if i != self.active {
                    search::end_edit(self);
                    self.app.filtering = false;
                    self.app.files.clear_filter();
                    self.app.library.clear_filter();
                    // A room opens with its cursor stowed (the kit's
                    // list-cursor law); the Library rooms' `open` and the
                    // Auto DJ room's stow their own.
                    self.files_view.stow();
                    search::stow_hands(self);
                    self.playlists.list.stow();
                    self.playlists.tracks.stow();
                    self.albums.wall.stow();
                }
                self.active = i;
                // Every room below asks as it opens, where a session is up to
                // ask; with none, the one that comes asks for it.
                self.room_gen = self.app.connected.then(|| self.app.session_gen());
                // The mood Filters' modal goes with any move to a room, its
                // draft unapplied (library-rooms clause 32).
                self.moods.draft = None;
                // The keys are the room's now: the App's focus comes back
                // to the browser (the queue panel's cursor stows), and the
                // Files room seats its own pane — the other rooms seat
                // theirs below. Without this the room's keys drove whatever
                // pane and focus the App had last.
                self.app.focus = crate::tui::app::Focus::Browser;
                self.queue_view.stow();
                if i == FILES_NAV {
                    self.app.tab = Tab::Files;
                }
                // Leaving the Discover room lets its hanging lists and its
                // modals go: they would hold the keys of a room off screen.
                // A copy keeps running on the server.
                if i != DISCOVER_NAV {
                    discover::close_all(self);
                }
                // The album that waits for the server of an "Open on" is the
                // Albums room's (discovery-page clause 103).
                if i != ALBUMS_NAV {
                    self.discover.open_on = None;
                }
                // Leaving the Peer recs room ends its visit: the bar's modals
                // close, the clip ends, the poll stops (peer-recs contract
                // §1.8). Not while its seed pick stands: the pick's Files
                // room covers the visit, it does not end it (plan D32).
                if i != PEER_RECS_NAV && !peer_recs::picking(&self.app) {
                    peer_recs::leave(self);
                }
                // Leaving for a section stows every servers surface; the
                // room is a Settings sub-view, not a place to come back to.
                self.servers.drop_open = false;
                self.settings_room = None;
                // The shell's own note was about the room being left. Nobody has
                // left one that goes with the last session, and the note may be
                // what the new one's answer has just had the line say.
                let gone = self.app.connected && was.is_some_and(|room| !nav::shown(self, room));
                if !gone {
                    self.note = None;
                }
                // The Library rooms open their root list fresh on every
                // visit (library-rooms contract, entry point 1) — Artists
                // and Genres from the session's copy once they have one, a
                // whole list's round trip saved per return (performance
                // audit #99). Choosing the room already up asks again: the
                // lists change only with a rescan, and that is how to see it.
                if let Some(root) = library::root_of(i)
                    && self.app.connected
                {
                    if again {
                        self.app.forget_root_list(&root);
                    }
                    library::open(self, root);
                }
                if i != SETTINGS_NAV {
                    self.cursor = None;
                }
                // The Auto DJ room opens with its cursor stowed and, with
                // the DJ off, asks the session's server what it offers so
                // the rows fit it (auto-dj contract, clause 50). Re-entering
                // it lets an Add song pick left standing go, and opens the
                // room without the sheet (clause 65, the sonic room's clause
                // 13).
                if i == DJ_NAV {
                    if matches!(self.app.capture, Some(crate::tui::app::Capture::Seeds(_))) {
                        self.let_pick_go();
                    }
                    self.dj.seeds_back = None;
                    dj::open_room(self);
                }
                // The Add rooms likewise: the torrent room stowed, asking
                // its gate; Add from YouTube with the link field holding the
                // keys.
                if i == TORRENT_NAV {
                    torrent::open_room(self);
                }
                if i == YOUTUBE_NAV {
                    ytdl::open_room(self);
                }
                // The album wall: fetch the list on the first visit; a
                // return finds it standing (and a drill left open resumes
                // on its track list). The tab must point at Library either
                // way, so Activate on a track row lands on the right pane.
                if i == ALBUMS_NAV && self.app.connected {
                    // The cache serves only the filter it was asked under
                    // (library-rooms clause 31).
                    let asked = moods::asked(self, ALBUMS_NAV);
                    if self.app.albums.is_none() || self.app.albums_moods != asked {
                        let node = crate::tui::worker::LibraryNode::Albums(asked);
                        let effects = self.app.open_library_node(node, true);
                        self.pend(effects);
                    } else if !self.app.on_albums_drill() {
                        // The shared pane holds another room's list: the wall
                        // stands over the Albums drill again, seated from the
                        // cache without a request — else its verbs, its count
                        // and its Back ran on that other list.
                        self.app.seat_albums_from_cache();
                        self.albums.wall.stow();
                    } else {
                        self.app.tab = Tab::Library;
                    }
                }
                if i == SEARCH_NAV && self.app.connected {
                    search::arrive(self);
                }
                // The sonic room keeps the App's tab honest for the shared
                // machinery (capture answers check the pane in focus) — and
                // re-entering it disarms a pick left standing (sonic-path
                // contract, clause 13): a stale pick must not swallow a
                // later browse click.
                if i == SONIC_NAV {
                    if matches!(self.app.capture, Some(crate::tui::app::Capture::Sonic(_))) {
                        self.forward(Action::Cancel);
                    }
                    self.app.tab = Tab::SonicPath;
                }
                // The Discover room: every visit asks; a fresh one lets the
                // last visit's pins and drops go, while the row or `G` with
                // the room up asks again keeping them (discovery-page clause
                // 3). Re-entering disarms its pick left standing, as the
                // sonic room's (clause 14) — a way back from the pick, not a
                // new visit.
                if i == DISCOVER_NAV {
                    let picking = self.app.capture == Some(crate::tui::app::Capture::TasteSeed);
                    // A pick the Peer recs room armed is let go too, but it
                    // was not Discover's way back: Discover opens afresh, and
                    // the Peer recs visit the pick covered ends.
                    let room_pick = peer_recs::picking(&self.app);
                    if picking {
                        self.forward(Action::Cancel);
                    }
                    if room_pick {
                        peer_recs::leave(self);
                    }
                    discover::enter(self, was == Some(DISCOVER_NAV) || (picking && !room_pick));
                }
                // The Peer recs room: a fresh visit, or with the room up (its
                // row, `R`) new seeds; re-entering disarms its own pick left
                // standing and comes back to the visit it covered (peer-recs
                // contract §1.1, plan D32).
                if i == PEER_RECS_NAV {
                    let picking = peer_recs::picking(&self.app);
                    if picking {
                        self.forward(Action::Cancel);
                    }
                    peer_recs::enter(self, was == Some(PEER_RECS_NAV) || picking);
                }
                // Playlists: a fresh visit fetches the list; a return finds
                // it (or a drilled playlist) standing — the albums pattern.
                // One that did not come is asked for again: an empty one
                // brings its `..` all the same.
                if i == PLAYLISTS_NAV && self.app.connected {
                    let holding = matches!(
                        self.app.library_node(),
                        crate::tui::worker::LibraryNode::Playlists
                            | crate::tui::worker::LibraryNode::Playlist(_)
                    ) && (self.app.library.loading || !self.app.library.entries.is_empty());
                    if holding {
                        self.app.tab = Tab::Library;
                    } else {
                        let effects = self
                            .app
                            .open_library_node(crate::tui::worker::LibraryNode::Playlists, true);
                        self.pend(effects);
                    }
                }
            }
            Act::ToggleQueue => {
                self.queue_open = !self.queue_open;
                // A folded panel cannot hold the keys: they come back to the
                // browser, else ↑↓ and Enter drove a list nobody could see.
                if !self.queue_open && self.app.focus == crate::tui::app::Focus::Queue {
                    self.app.focus = crate::tui::app::Focus::Browser;
                    self.queue_view.stow();
                }
            }
            Act::PlayPause => {
                // A loaded track, or a queue waiting to start (the TUI's
                // Space starts it too); the demo seat only with nothing at all.
                if self.app.now_playing.is_some() || !self.app.queue.items.is_empty() {
                    self.forward(Action::PlayPause);
                } else if self.demo.is_some() {
                    self.demo_paused = !self.demo_paused;
                }
            }
            Act::Prev => self.forward(Action::PrevTrack),
            Act::Next => self.forward(Action::NextTrack),
            Act::Shuffle => self.forward(Action::ToggleShuffle),
            Act::Repeat => self.forward(Action::ToggleRepeat),
            // The bar's word and `A` stop as the room's own Stop does: off,
            // the rows describe Play from's server again, so it is asked
            // (auto-dj clause 50) — what the DJ's server said went with the
            // DJ, and the rows that wait on an answer would rest until the
            // room was entered again.
            Act::AutoDj => {
                let was = self.app.dj_armed();
                self.forward(Action::ToggleAutoDj);
                if was && !self.app.dj_armed() {
                    let effects = self.app.dj_room_opened();
                    self.pend(effects);
                }
            }
            Act::VolDown => self.set_volume(self.app.volume - 0.05),
            Act::VolUp => self.set_volume(self.app.volume + 0.05),
            Act::VolSet(i) => self.set_volume((i as f32 + 1.0) / 10.0),
            Act::Seek(frac) => {
                if self.app.now_playing.is_some() {
                    let duration = self.bar_now().map_or(0.0, |n| n.duration);
                    let effects = self.app.seek_to(frac * duration);
                    self.pend(effects);
                } else if let Some(demo) = &mut self.demo {
                    demo.elapsed = frac * demo.duration;
                }
            }
            Act::BarBack => {
                self.app.tab = self.browse_tab();
                let before = self.files_place();
                self.forward(Action::Back);
                // A climb restores the row it came through: bring it into
                // view, as a held cursor must be (Q-S2-2), and shut the
                // filter's prompt, typed against the folder left (Q-S2-5).
                if self.browse_tab() == Tab::Files && self.files_place() != before {
                    self.files_view.reveal = true;
                    self.app.filtering = false;
                }
            }
            Act::BarFilter => {
                self.app.tab = self.browse_tab();
                self.forward(Action::StartFilter);
            }
            Act::BarClear => {
                self.app.tab = self.browse_tab();
                if self.app.filtering {
                    self.forward(Action::Cancel);
                } else {
                    self.app.pane_mut().clear_filter();
                }
            }
            Act::BarPlay => {
                self.app.tab = self.browse_tab();
                let effects = self.app.play_listing(false);
                self.pend(effects);
            }
            Act::BarShuffle => {
                self.app.tab = self.browse_tab();
                let effects = self.app.play_listing(true);
                self.pend(effects);
            }
            Act::BarQueueAll => {
                self.app.tab = self.browse_tab();
                let effects = self.app.queue_listing();
                self.pend(effects);
            }
            Act::PaneRow(list, i, verb) => {
                let (folder, drill) = (self.files_place(), self.library_place());
                self.aim(list, i);
                match verb {
                    RowVerb::Open => {
                        self.forward_capturing(Action::Activate);
                        // A drill or a climb by the pointer shuts the
                        // filter's prompt, typed against the folder or the
                        // list left (browser-top-bar clause 24; Q-S2-5,
                        // Q-S4-1): by keys Enter is the prompt's own first.
                        // An album's `..` climbs too. A track plays and
                        // leaves it be, and so does every row of a playlist.
                        let moved = match list {
                            List::Files => self.files_place() != folder,
                            List::Library | List::AlbumTracks => self.library_place() != drill,
                            _ => false,
                        };
                        if moved {
                            self.app.filtering = false;
                        }
                    }
                    RowVerb::Queue => self.forward(Action::AddToQueue),
                    RowVerb::Next => self.forward(Action::AddNext),
                    RowVerb::Now => self.forward(Action::PlayNow),
                }
            }
            Act::ScrollBy(list, delta) => self.list_mut(list).step(delta),
            Act::ScrollTo(list, first) => self.list_mut(list).scroll = first,
            Act::QueueRow(i) => {
                // A click plays the row and hands the panel the keys
                // (track-actions contract, clauses 17 and 19) — without
                // lighting the row: the highlight is the keyboard's, and
                // ↓ picks it up here (the kit's list-cursor law).
                self.app.focus = crate::tui::app::Focus::Queue;
                self.app.queue.state.select(Some(i));
                self.queue_view.stow();
                let effects = self.app.play_index(i);
                self.pend(effects);
            }
            Act::QueueRemove(i) => {
                let effects = self.app.remove_queue_row(i);
                self.pend(effects);
            }
            // Activation is the TUI's Enter: toggles flip, the blend steps
            // up, radios choose.
            Act::Row(i) => self.adjust_row(i, 1),
            Act::BlendDown => self.adjust_row(ROW_BLEND, -1),
            Act::BlendUp => self.adjust_row(ROW_BLEND, 1),
            Act::NowTab(index) => {
                now::shut_modes(self);
                self.forward(Action::SelectNowTab(index));
            }
            Act::NowTabStep(delta) => {
                now::shut_modes(self);
                self.forward(if delta < 0 { Action::NowTabPrev } else { Action::NowTabNext })
            }
            Act::NowSeek(column) => {
                // The TUI's own mapping of the band's columns onto the track:
                // a click past the bar, or on a track of unknown length,
                // seeks nowhere (now-playing contract, clause 4).
                let width = self.now.band.width;
                if let Some(position) = crate::tui::ui::seek_target(&self.app, width, column) {
                    let effects = self.app.seek_to(position);
                    self.pend(effects);
                }
            }
            // The header word, or the state in its place (keep-a-copy spec
            // §4.1.1): the page's window.
            Act::KeepWord => keep_doors::open_page(self),
            // The servers acts were consumed by servers::act above.
            _ => {}
        }
        false
    }

    /// The bar's view of what is playing: the App's track, timestamps and
    /// waveform — or the demo seat while the App is idle. Computed when
    /// asked: nothing in it outlives the frame.
    fn bar_now(&self) -> Option<Now> {
        match &self.app.now_playing {
            Some(track) => {
                let duration = if self.app.status.duration > 0.0 {
                    self.app.status.duration
                } else {
                    track.metadata.duration.unwrap_or(0.0)
                };
                // A restored queue shows its place before anything plays
                // (contract clause 40): the spot, paused.
                let elapsed = match self.app.resume_spot {
                    Some((_, position)) if self.app.status.is_idle() => position,
                    _ => self.app.status.position,
                };
                let m = &track.metadata;
                Some(Now {
                    title: track.title_or_file().to_string(),
                    artist: m.artist.clone().unwrap_or_default(),
                    album: m.album.clone().unwrap_or_default(),
                    elapsed,
                    duration,
                    year: m.year.filter(|y| *y > 0),
                    spec: actions::spec_parts(m).join(" · "),
                    // The App's copy first: an optimistic rating lands here
                    // the moment it is given (track-actions clause 11).
                    rating: self.app.rating_known(&track.filepath).unwrap_or(m.rating),
                    key: m.musical_key.clone(),
                    bpm: m.bpm,
                })
            }
            None => self.demo.clone(),
        }
    }

    /// A key or a button was pressed. What opens by itself waits for the hands
    /// ([`servers::settle`]); and a note of the shell's that a newer one of the
    /// App's covers is done with: what this press says is news then, in the
    /// same words too. While a sign-in waits its words take that place, and are
    /// no news: as such they would cover the answer to the press. Why the session
    /// is to leave its server is not done with until it has.
    fn pressed(&mut self) {
        self.pressed_at = Some(Instant::now());
        if self.heard.apps && self.app.message.is_some() && !servers::says_why_it_leaves(self) {
            self.note = servers::waits(self).map(|words| (words, false));
            self.heard.note = self.note.clone();
        }
    }

    /// Once a frame: which of the two notes is the newer. The shell's where
    /// both came since the last one, for what brings both is an answer that
    /// the shell says something of itself. And why the session is to leave its
    /// server stays over what that server answers until it has.
    fn hear(&mut self) {
        let message = self.app.message.as_ref();
        if self.note != self.heard.note {
            self.heard.apps = false;
        } else if message.map(|m| (m.text.as_str(), m.kind)) != self.heard.message.as_ref().map(|(text, kind)| (text.as_str(), *kind)) {
            self.heard.apps = !message.is_some_and(|m| servers::why_stays_over(self, &m.text));
        } else {
            return;
        }
        self.heard.message = message.map(|m| (m.text.clone(), m.kind));
        self.heard.note = self.note.clone();
    }

    /// The note to show and its tone, the newer of the two where both stand:
    /// the shell's own (dim, or the gold for an error), or the App's words in
    /// their kind's — busy in the accent and a landing in the ok green among
    /// them (the kit's Status line; discovery-page clause 118). An error
    /// leads with "! " here, for every face; what is kept stays bare.
    fn note(&self) -> Option<(String, bar::NoteTone)> {
        use bar::NoteTone;
        let covered = self.heard.apps && self.app.message.is_some();
        let (text, tone) = match self.note.clone().filter(|_| !covered) {
            Some((text, is_err)) => (text, if is_err { NoteTone::Error } else { NoteTone::Dim }),
            None => {
                let m = self.app.message.as_ref()?;
                let tone = match m.kind {
                    MessageKind::Error => NoteTone::Error,
                    MessageKind::Info => NoteTone::Dim,
                    MessageKind::Busy => NoteTone::Busy,
                    MessageKind::Success => NoteTone::Success,
                    MessageKind::Plain => NoteTone::Plain,
                };
                (m.text.clone(), tone)
            }
        };
        Some((if tone == NoteTone::Error { crate::kit::warned(&text) } else { text }, tone))
    }

    /// [`Gui::note`] in its colour, as the cells draw it.
    fn note_words(&self) -> Option<(String, Style)> {
        self.note().map(|(text, tone)| (text, tone.style()))
    }

    /// Whether the play slot wears `▸`, not the pause bars: the song on the
    /// card is paused, or waits at the spot a restored queue was left at; or
    /// no song is loaded, and a press starts the queue, if there is one. The
    /// demo seat's song plays until it is pressed.
    fn bar_paused(&self) -> bool {
        if self.app.now_playing.is_some() {
            self.app.status.paused || (self.app.status.is_idle() && self.app.resume_spot.is_some())
        } else {
            self.demo.is_none() || self.demo_paused
        }
    }
}

/// The demo seat (`MSTREAM_GUI_DEMO=1`): a fixed track shown while nothing
/// real is playing, so the bar can be seen and the seek ridden with no
/// server at hand. Same fiction as the design canvas.
fn demo_now() -> Now {
    Now {
        title: "Cassini IV".to_string(),
        artist: "Vela — Cassini".to_string(),
        album: "Cassini".to_string(),
        elapsed: 47.0,
        duration: 302.0,
        year: Some(2019),
        spec: "FLAC · 912 kbps · 44.1 kHz".to_string(),
        rating: Some(8),
        key: Some("8A".to_string()),
        bpm: Some(120),
    }
}

/// Whether the tips' row says what waits: the Stats page and the MP3 Player
/// tab have no line for notes. Not over the warning of a write, nor over the
/// keys of a window of the GUI's that is up.
fn page_says_it(gui: &Gui) -> bool {
    matches!(gui.screen, Screen::Stats | Screen::Device) && !device::writing(gui) && !gui.modal_open()
}

// ── Drawing ─────────────────────────────────────────────────────────────────

/// One run of text at a cell, clipped at the frame's edge — written into
/// the buffer directly: the hub's primitive runs a few hundred times a
/// frame, and a `Paragraph` per call was a handful of allocations each.
fn put(frame: &mut Frame, x: u16, y: u16, text: &str, style: Style) {
    let buf = frame.buffer_mut();
    if !buf.area.contains(Position { x, y }) {
        return;
    }
    // The whole text; the budget is the buffer's edge. (Counting the text's
    // characters here cut every CJK label to half its width: the budget is
    // in cells, and those glyphs take two.)
    buf.set_stringn(x, y, text, usize::MAX, style);
}

/// A text field with the keyboard in it: the value windowed around the
/// cursor with the kit's caret, blinking on the surface's clock — half a
/// second on, half off, solid from the last key — so it blinks in every
/// terminal whatever its profile says (a terminal's own cursor can be
/// told to blink and still refuse). Only the focused field calls this.
#[allow(clippy::too_many_arguments)]
pub(super) fn text_field(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    x: u16,
    y: u16,
    value: &str,
    cursor: usize,
    width: u16,
    style: Style,
) {
    field(frame, ui, (x, y), value, cursor, width, style, None);
}

/// [`text_field`] for a value drawn masked (a password), handed in masked
/// already: an input method's composition is drawn as `mark` too.
#[allow(clippy::too_many_arguments)]
pub(super) fn masked_field(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    x: u16,
    y: u16,
    masked: &str,
    cursor: usize,
    width: u16,
    style: Style,
    mark: char,
) {
    field(frame, ui, (x, y), masked, cursor, width, style, Some(mark));
}

#[allow(clippy::too_many_arguments)]
fn field(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    (x, y): (u16, u16),
    value: &str,
    cursor: usize,
    width: u16,
    style: Style,
    mask: Option<char>,
) {
    let on = ui.caret();
    // A composition is only ever set by the window (window/mod.rs), for the
    // field that has the keyboard, which is this one; the cell the caret
    // lands in is where the window floats the input method's candidates.
    let (line, caret) = input_display_composing(value, cursor, width, on, ui.composition(), mask);
    put(frame, x, y, &line, style);
    ui.note_caret(Position { x: x.saturating_add(caret), y });
}

fn bright_bold() -> Style {
    Style::default().fg(th().bright).add_modifier(Modifier::BOLD)
}

/// The shell's glyph pairs, by terminal: the fancy form, or the CP437
/// stand-in legacy conhost can draw (see `setup::g`).
fn forward_glyph() -> &'static str {
    if legacy_conhost() { ">" } else { "▸" }
}

fn back_glyph() -> &'static str {
    if legacy_conhost() { "<" } else { "◂" }
}

/// The checkbox pair: checked, unchecked.
fn check_glyphs() -> (&'static str, &'static str) {
    if legacy_conhost() { ("[x]", "[ ]") } else { ("[✓]", "[ ]") }
}

// Glyphs live in code, never in the locale strings: a string that carries
// one bypasses these gates and draws as a question mark on bare conhost
// (the review's finding — the rating's star, the DJ's bullet, the torrent
// preview's angle quotes).
fn bullet_glyph() -> &'static str {
    if legacy_conhost() { "*" } else { "•" }
}

fn star_glyph() -> &'static str {
    if legacy_conhost() { "*" } else { "★" }
}

/// The marks around a placeholder in a path preview.
fn angle_glyphs() -> (&'static str, &'static str) {
    if legacy_conhost() { ("<", ">") } else { ("‹", "›") }
}

/// A 1-row text button: dim at rest, bright under the pointer; the
/// accent when it is the row's one way forward. Returns its width in
/// CELLS (ui-kit: widths are cells, not characters): a CJK label is two a
/// character, and a char count would put the next button on top of it.
fn text_button(frame: &mut Frame, gui: &mut Gui, x: u16, y: u16, label: &str, lead: bool, act: Act) -> u16 {
    text_button_in(frame, &mut gui.ui, x, y, label, lead, act)
}

/// [`text_button`] on the frame's surface alone, for a room part that draws with the surface
/// and not the whole shell (the Peer recs room's tabs, grid and band; peer-recs build plan D2).
pub(crate) fn text_button_in(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    x: u16,
    y: u16,
    label: &str,
    lead: bool,
    act: Act,
) -> u16 {
    let rect = Rect { x, y, width: crate::kit::width(label) as u16, height: 1 };
    let hover = ui.hovers(rect);
    let style = match (hover, lead) {
        (true, _) => bright_bold(),
        (false, true) => accent(),
        (false, false) => dim(),
    };
    put(frame, x, y, label, style);
    ui.click(rect, act);
    rect.width
}

fn sel() -> Style {
    Style::default().bg(th().accent).fg(th().on_accent)
}

fn accent() -> Style {
    Style::default().fg(th().accent)
}

/// The content column's rect for a frame this size — between the nav rule
/// and the queue (when open). One computation, shared by the draw and by
/// the key handling that must agree with it about geometry.
/// The content column: from under the header to the row above the bar's
/// seek line, and one row shorter when the screen keeps its tips line.
fn content_rect(width: u16, height: u16, queue_open: bool, footer: bool) -> Rect {
    // Saturating: a key can arrive with the window under the minimum, and
    // the geometry it asks for must not overflow on the way to doing nothing.
    let right = if queue_open { width.saturating_sub(36) } else { width.saturating_sub(3) };
    Rect {
        x: 17,
        y: 2,
        width: right.saturating_sub(17),
        height: height.saturating_sub(2 + bar::BAR_ROWS + u16::from(footer)),
    }
}

/// A path clipped LEADING, so the leaf stays visible (the kit's path law:
/// ten identical prefixes say nothing). Measured in cells and cut between
/// whole graphemes, as [`bar::clip`] cuts a label's end: a CJK folder name
/// is two cells a glyph.
fn clip_lead(text: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if crate::kit::width(text) <= max {
        return text.to_string();
    }
    let room = max.saturating_sub(1);
    let mut kept = 0;
    let mut cut = text.len();
    for (i, grapheme) in text.grapheme_indices(true).rev() {
        let w = crate::kit::grapheme_cells(grapheme);
        if kept + w > room {
            break;
        }
        kept += w;
        cut = i;
    }
    format!("{}{}", cut_mark(), &text[cut..])
}

/// The mark where a line was cut at its head.
fn cut_mark() -> char {
    if legacy_conhost() { '»' } else { '…' }
}

/// One frame. Public to the crate so render tests can drive it.
pub(crate) fn render(frame: &mut Frame, gui: &mut Gui) {
    draw_frame(frame, gui);
    // The overlays drew after the covers: a kitty picture's pixels, riding
    // its first cell, may not have survived the frame.
    crate::tui::graphics::verify_sent(frame.buffer_mut());
}

fn draw_frame(frame: &mut Frame, gui: &mut Gui) {
    gui.ui.begin_frame();
    gui.hear();
    gui.faces = Faces::default();
    #[cfg(feature = "window")]
    {
        gui.chrome.begin_frame();
        gui.middle.begin_frame();
    }
    gui.hot = false; // this frame's draws re-raise it if work remains
    gui.stats.drawn = false; // and the Stats screen's says it drew
    gui.peer_recs.band_row = None; // and the Peer recs room's notes its band's row
    // A modal that dims the window (`Gui::dims_the_window`), on whichever
    // screen it stands, makes the screen beneath inert (the kit's Modal;
    // D-S3-39, in the terminal too): the tabs, the nav, the room and the bar
    // draw without the pointer, so nothing of them lights under it; the
    // modals get it back as they draw, and the tips registered beneath are
    // dropped there.
    // On the Library so do the lists that hang from a control and dim
    // nothing — Discover's tile lists, the taste menus, the DJ's lists and
    // quick config, a YouTube song's — which own the pointer
    // while they are up and which a press anywhere off them only puts away:
    // the room under quick config lit its rows' verbs and ripened their
    // tooltips.
    let pointer = gui.ui.pointer;
    let inert = gui.dims_the_window()
        || (gui.screen == Screen::Library
            && ((gui.active == DISCOVER_NAV && discover::modal_open(gui))
                || (gui.active == PEER_RECS_NAV && peer_recs::modal_open(gui))
                || actions::modal_open(gui)
                || moods::is_open(gui)
                || dj::modal_open(gui)
                || ytdl::window_open(gui)
                || keep_doors::window_open(gui)));
    if inert {
        gui.ui.pointer = None;
    }
    // The copies: the poll's beat from what shows, and the copies that ended
    // since, worded on the status line (discovery-page clauses 112, 118) —
    // the beat from whichever room shows them.
    keep::frame_tick(gui);
    keep_doors::watch(gui);
    // Where the Admin screen's room and log stood is this frame's to say:
    // a frame drawn as the mini player leaves no target behind.
    gui.admin.room_at = Rect::default();
    gui.admin.log_at = None;
    // The MP3 Player screen's page likewise: the pointer reaches it only
    // where this frame drew it. And Add from YouTube's key letters: one
    // acts only where this frame drew its word.
    gui.device.at = None;
    gui.ytdl.drawn.clear();
    let area = frame.area();
    if let Some(ground) = th().ground.filter(|_| theme::ground_owned()) {
        frame.render_widget(
            ratatui::widgets::Block::default().style(Style::default().bg(ground).fg(th().text)),
            area,
        );
    }
    // Too small for the screens: the mini player — the cover, the
    // transport, and a line asking for room (mini-player contract).
    let mini = area.width < MIN_W || area.height < MIN_H;
    device::drawn_as_mini(gui, mini);
    if mini {
        // The mini player draws no modal and lies under none, which count
        // only where they are drawn (D-S3-3): the pointer is its own.
        if inert {
            gui.ui.pointer = pointer;
        }
        // The Peer recs room is not drawn as the mini player: its clip
        // ends, its poll pauses (peer-recs contract §1.8).
        peer_recs::hidden(gui);
        mini::draw(frame, gui, area);
        return;
    }
    // The size the hit zones outside a draw reason from — a drawable one.
    gui.last_width = area.width;
    gui.last_height = area.height;
    // In the GUI's own window egui draws the chrome's parts at the frame's
    // end (src/gui/chrome.rs); where it does, the cells mark the part's
    // slot in their draw order instead of drawing it.
    #[cfg(feature = "window")]
    {
        gui.faces = chrome::faces(gui);
    }

    if gui.faces.strip {
        #[cfg(feature = "window")]
        chrome::strip_mark(gui);
    } else {
        strip::draw(frame, gui, area);
    }

    // An armed pick is a mode, and it shows where the picking happens: a
    // banner row above the room (or the stage), the room one row lower for
    // as long as it lasts, [X] to let it go (sonic-path clause 4, auto-dj
    // clause 4). The bar's note row is news; a mode is not news.
    let banner = capture_banner(gui);
    match gui.screen {
        Screen::Library => {
            // Where egui draws the Library's frame (the nav, a pick's banner
            // and the queue panel), the cells only mark its slot here and
            // the queue's below (src/gui/middle.rs). The room between them
            // is the cells' unless it has an egui face of its own.
            if gui.faces.middle {
                #[cfg(feature = "window")]
                middle::mark(gui, area, banner.is_some());
            } else {
                nav::draw(frame, gui, area);
            }
            // The content column, between the nav rule and the queue (when
            // open). Exhaustive over the nav, like the wheel: a room cannot
            // ship without a body.
            // The room's rect — a row lower under a pick's banner — from the
            // one place the rooms' key and click geometry reads it too.
            let content = gui.room_rect();
            if let Some(text) = &banner
                && !gui.faces.middle
            {
                draw_capture_banner(frame, gui, Rect { y: content.y - 1, height: 1, ..content }, text);
            }
            // A room with an egui face of its own inside the frame has its
            // slot where its cells would draw: it windows the list as their
            // draw does, and draws and registers nothing.
            #[cfg(feature = "window")]
            let egui_room = gui.faces.middle && middle::room_is_egui(gui);
            #[cfg(not(feature = "window"))]
            let egui_room = false;
            if egui_room {
                #[cfg(feature = "window")]
                middle::room_slot(gui);
            } else {
                #[cfg(feature = "window")]
                if gui.faces.middle {
                    middle::room_open(gui);
                }
                match NAV[gui.active] {
                    NavId::Files => files::draw(frame, gui, content),
                    NavId::Albums => albums::draw(frame, gui, content),
                    NavId::Artists
                    | NavId::Genres
                    | NavId::Recent
                    | NavId::Rated
                    | NavId::LastPlayed
                    | NavId::MostPlayed => library::draw(frame, gui, content),
                    NavId::Search => search::draw(frame, gui, content),
                    NavId::Settings => draw_settings(frame, gui, content),
                    NavId::Sonic => sonic::draw(frame, gui, content),
                    NavId::Playlists => playlists::draw(frame, gui, content),
                    NavId::Dj => dj::draw_room(frame, gui, content),
                    NavId::Discover => discover::draw(frame, gui, content),
                    NavId::PeerRecs => peer_recs::draw(frame, gui, content),
                    NavId::Torrent => torrent::draw_room(frame, gui, content),
                    NavId::YouTube => ytdl::draw_room(frame, gui, content),
                }
                #[cfg(feature = "window")]
                if gui.faces.middle {
                    middle::room_close(gui);
                }
            }
        }
        Screen::NowPlaying => {
            // The TUI's view, whole, under the top bar — the queue panel and
            // the bar stand down for it (now-playing contract, clauses 1–2);
            // a pick's banner takes the row under the top bar first.
            let view = now::view_rect(area, banner.is_some(), gui.footer());
            if let Some(text) = &banner {
                draw_capture_banner(frame, gui, Rect { x: 1, y: 1, width: area.width - 2, height: 1 }, text);
            }
            now::draw(frame, gui, view);
        }
        Screen::Stats => {
            // The stats page, whole, under the top bar (stats-screen
            // contract, clauses 1–2); a pick's banner takes the row under
            // the bar first, as on Now Playing.
            let view = now::view_rect(area, banner.is_some(), gui.footer());
            if let Some(text) = &banner {
                draw_capture_banner(frame, gui, Rect { x: 1, y: 1, width: area.width - 2, height: 1 }, text);
            }
            stats::draw(frame, gui, view);
        }
        Screen::Admin => {
            // The hallway, the hosted room and the log (admin-screen
            // contract); a pick's banner then takes the room's first row,
            // which the room leaves blank for it.
            admin::draw(frame, gui, area);
            if let Some(text) = &banner {
                draw_capture_banner(frame, gui, Rect { x: 1, y: 1, width: area.width - 2, height: 1 }, text);
            }
            // Under a room's egui modal, the cells beside the room — the
            // banner's row among them — dimmed as its scrim dims the room.
            #[cfg(feature = "window")]
            admin::dim_under_modal(frame, gui);
        }
        Screen::Device => {
            // The firmware page, whole, under the top bar in the Stats
            // screen's rows (mp3-player-screen contract, clauses 1–2); a
            // pick's banner takes the row under the bar first. The footer
            // row is always the page's, key hints or not: its hint is part
            // of the page — the write's warning not to unplug the board
            // above all (clause 15).
            let view = now::view_rect(area, banner.is_some(), true);
            if let Some(text) = &banner {
                draw_capture_banner(frame, gui, Rect { x: 1, y: 1, width: area.width - 2, height: 1 }, text);
            }
            device::draw(frame, gui, view);
        }
    }

    if gui.queue_open && gui.screen == Screen::Library {
        if gui.faces.middle {
            #[cfg(feature = "window")]
            middle::queue_slot(gui);
        } else {
            queue::draw(frame, gui, area);
        }
    }

    // The note rides the bar's bottom row (the newer of the shell's and the
    // App's, `Gui::note`); the keyboard tips, when shown, take the very last
    // row. The Now Playing screen has no bar and draws its note on its own row.
    if matches!(gui.screen, Screen::Library | Screen::Admin)
        && !gui.faces.bar
        && let Some((text, style)) = gui.note_words()
    {
        let note = bar::note_rect(area, gui.footer());
        put(frame, note.x, note.y, &bar::clip(&text, note.width as usize), style);
    }
    // On the MP3 Player tab the page's hint outranks the queue's and an
    // armed pick's tips, since its keys are the page's there (mp3-player-
    // screen contract, clauses 12 and 15) — only a GUI modal's own tips
    // come first, and not even those during a write, which holds every key
    // (clause 9). The quit's gate during a sync is the GUI's own modal, on
    // any screen (clause 57).
    let tips = if device::quit_gate_open(gui) {
        std::borrow::Cow::from(device::quit_tips())
    } else if let Some(waits) = servers::waits(gui).filter(|_| page_says_it(gui)) {
        std::borrow::Cow::from(waits)
    } else if gui.screen == Screen::Device && (device::writing(gui) || !gui.modal_open()) {
        std::borrow::Cow::from(device::tips(gui))
    } else if let Some(tip) = field_tips(gui) {
        tip
    } else if let Some(tip) = actions::tips(gui) {
        std::borrow::Cow::from(tip)
    } else if let Some(tip) = dj::tips(gui) {
        std::borrow::Cow::from(tip)
    } else if gui.servers.modal_open() {
        servers::tips(gui)
    } else if gui.torrent.modal_open() {
        std::borrow::Cow::from(torrent::tips(gui))
    } else if ytdl::modal_open(gui) {
        std::borrow::Cow::from(ytdl::tips(gui))
    } else if sonic::modal_open(gui) {
        std::borrow::Cow::from(sonic::tips(gui))
    } else if moods::is_open(gui) {
        std::borrow::Cow::from(moods::tips())
    } else if keep_doors::window_open(gui) && gui.screen == Screen::Library {
        std::borrow::Cow::from(keep_doors::tips(gui))
    } else if discover::modal_open(gui) && gui.screen == Screen::Library {
        std::borrow::Cow::from(discover::tips(gui))
    } else if peer_recs::modal_open(gui) && gui.screen == Screen::Library {
        std::borrow::Cow::from(peer_recs::tips(gui))
    } else if playlists::modal_open(gui) {
        std::borrow::Cow::from(playlists::tips(gui))
    } else if let Some(pick) = gui.app.capture.filter(|_| gui.screen == Screen::Library) {
        // Enter answers a pick in the Library alone: elsewhere the screen's
        // own line stands.
        pick_keys(pick)
    } else if gui.screen == Screen::NowPlaying {
        // The digits pick the tabs that stand, and Lyrics and Similar come
        // and go.
        t!("gui.tips.now", n = gui.app.now_tabs().len())
    } else if gui.screen == Screen::Stats {
        under_a_pick(gui, stats::tips(gui), usize::from(area.width.saturating_sub(2)))
    } else if gui.screen == Screen::Admin {
        under_a_pick(gui, admin::tips(gui), usize::from(area.width.saturating_sub(2)))
    } else if gui.in_settings_room(SettingsRoom::Servers) {
        // The bundled server's row has no remove key to name; a peer's row
        // has its own verbs.
        if servers::cursor_on_bundled(gui) {
            t!("gui.tips.servers_bundled")
        } else {
            match servers::cursor_peer_state(gui) {
                Some(true) => t!("gui.tips.servers_peer_missing"),
                Some(false) => t!("gui.tips.servers_peer"),
                None => t!("gui.tips.servers"),
            }
        }
    } else {
        let room = match gui.active {
            SETTINGS_NAV if gui.cursor.is_some() => t!("gui.tips.rows"),
            // Stowed, the line says how to pick the cursor up and names
            // only what works without a row (the kit's list-cursor law). With
            // no session no room shows a row, and its keys rest.
            FILES_NAV | SEARCH_NAV if !gui.app.connected => t!("gui.tips.base"),
            FILES_NAV if gui.files_view.held => t!("gui.tips.files"),
            FILES_NAV => t!("gui.tips.files_stowed"),
            // A room that offers the mood Filters names `o` where the line
            // has the cells (library-rooms clause 31).
            ARTISTS_NAV | GENRES_NAV | RECENT_NAV | RATED_NAV | LAST_PLAYED_NAV | MOST_PLAYED_NAV
                if gui.app.connected =>
            {
                moods::tips_tail(gui, library::tips(gui), usize::from(area.width.saturating_sub(1)))
            }
            ALBUMS_NAV if gui.app.connected => {
                if matches!(
                    gui.app.library_stack.here(),
                    crate::tui::worker::LibraryNode::Album { .. }
                ) {
                    albums::tracks_tips(gui)
                } else {
                    moods::tips_tail(gui, t!("gui.tips.albums"), usize::from(area.width.saturating_sub(1)))
                }
            }
            SEARCH_NAV if gui.search_view.held => t!("gui.tips.search"),
            SEARCH_NAV => t!("gui.tips.search_stowed"),
            SONIC_NAV if gui.app.connected => std::borrow::Cow::from(sonic::tips(gui)),
            DISCOVER_NAV if gui.app.connected => std::borrow::Cow::from(discover::tips(gui)),
            PEER_RECS_NAV if gui.app.connected => std::borrow::Cow::from(peer_recs::tips(gui)),
            PLAYLISTS_NAV if gui.app.connected => {
                std::borrow::Cow::from(playlists::tips(gui))
            }
            TORRENT_NAV if gui.app.connected => std::borrow::Cow::from(torrent::tips(gui)),
            YOUTUBE_NAV => std::borrow::Cow::from(ytdl::tips(gui)),
            _ => t!("gui.tips.base"),
        };
        // Where `c` keeps the held row or card, the line names it
        // (keep-a-copy spec §6.9) — asked only while the line shows.
        if gui.footer() { std::borrow::Cow::from(keep_doors::room_tips(gui, &room)) } else { room }
    };
    // The footer of keys only when asked for: this surface is the
    // pointer's, and the classic TUI is the keyboard's room. The MP3
    // Player tab's is always drawn, since there it is the page's own hint.
    if gui.footer() || gui.screen == Screen::Device {
        put(frame, 1, area.height - 1, &tips, dim());
    }

    // The bar, under the Library and the Admin tab: the Now Playing view
    // carries its own scrubber and transport, and the Stats page takes the
    // whole height.
    if matches!(gui.screen, Screen::Library | Screen::Admin) {
        let now = gui.bar_now();
        let view = bar_view(gui, now.as_ref());
        let has_art = view.has_art;
        // Drawn and registered in cells whichever face shows it: the bar's
        // presses, right press and hand are the cells registry's. Where
        // egui paints it, its cells are blanked and its layout kept for the
        // paint, and the cover is egui's.
        #[cfg(feature = "window")]
        let (before, pointer) = (gui.ui.mark(), gui.ui.pointer.is_some());
        let layout = bar::draw(frame, &mut gui.ui, area, &view);
        if gui.faces.bar {
            crate::kit::blank(frame, layout.rect);
            #[cfg(feature = "window")]
            chrome::bar_mark(gui, before, pointer, layout);
        } else if has_art {
            let cover = bar::cover_rect(area, gui.footer());
            // The mosaic where an overlay stood last frame — the rule every
            // other cover follows, since a picture's cells are skipped.
            let mosaic = gui.ui.covered_last_frame(cover);
            draw_card_cover(frame, cover, &gui.app, &mut gui.card, mosaic);
        }
    }

    // Overlays draw (and register) last, so their rects win the pointer.
    if inert {
        gui.ui.pointer = pointer;
    }
    // Under a modal that dims the window, and under the lists that hang and
    // quick config over the Library (the stash above), only what stands
    // over the screen ripens a tooltip: every tip registered so far is the
    // screen's beneath, which draws dead, and the dwell ripens the first one
    // under the pointer (D-S3-39; auto-dj clause 58). Each of them registers
    // its own from here on. So under the Recently played list egui draws,
    // which stands over all the cells drew: a tip of theirs would ripen
    // through it.
    if inert
        || gui.dims_the_window()
        || (gui.faces.layers && gui.faces.middle && gui.dj.recent.is_some())
    {
        gui.ui.drop_tips();
    }
    // The modal layers begin here: what the cells register from now on
    // stands over the scrim, bright, and nothing of the screen beneath does
    // (src/gui/chrome.rs).
    #[cfg(feature = "window")]
    chrome::layers_mark(gui);
    playlists::draw_modals(frame, gui, area);
    sonic::draw_modals(frame, gui, area);
    discover::draw_modals(frame, gui, area);
    peer_recs::draw_modals(frame, gui, area);
    moods::draw_modal(frame, gui, area);
    // Keep a copy and the Copies list, over whichever room asked for them.
    keep_doors::draw_window(frame, gui, area);
    torrent::draw_modals(frame, gui, area);
    ytdl::draw_modals(frame, gui, area);
    if gui.faces.strip {
        #[cfg(feature = "window")]
        chrome::menu_mark(gui);
    } else {
        servers::draw_dropdown(frame, gui, area);
    }
    servers::draw_modals(frame, gui, area);
    dj::draw_modals(frame, gui, area);
    actions::draw_modals(frame, gui, area);
    // The quit's gate during a sync, over any screen (mp3-player-screen
    // contract, clause 57); and while the quit waits for the save, the
    // footer says so, counting.
    device::draw_quit_gate(frame, gui, area);
    if let Some(words) = device::quit_words(gui) {
        put(frame, 1, area.height - 1, &format!("{words:<width$}", width = usize::from(area.width - 2)), accent());
    }

    // The tooltip draws over everything, once the dwell matures — the
    // wizard's order.
    if let Some((target, text)) = gui.ui.ripe_tooltip() {
        let footprint = crate::kit::draw_tooltip(frame, area, target, text);
        gui.ui.overlay(footprint);
    }

    // The chrome's egui pass, once everything the cells stack over it has
    // registered (src/gui/chrome.rs).
    #[cfg(feature = "window")]
    chrome::host(frame, gui);

    // The Peer recs room says what this frame showed of it: Shown, Covered
    // or Away (peer-recs contract §1.8).
    peer_recs::frame_tick(gui);
}

/// Whether the pointer rests on something a click would press — where the
/// OSC 22 hand shows: a modal's guard over the screen beneath is no
/// control, so only the modal's own controls take the hand (the kit's
/// Modal).
fn over_control(gui: &Gui) -> bool {
    gui.ui.pointer.is_some_and(|at| !matches!(gui.ui.hit(at), None | Some(Act::Guard)))
}

/// Whether the playing track's cover is decoded and waiting in the cache.
fn playing_cover_ready(app: &App) -> bool {
    playing_art(app).is_some()
}

/// The playing track's cover, once it is decoded.
fn playing_art(app: &App) -> Option<&crate::tui::art::Art> {
    app.now_playing
        .as_ref()
        .and_then(|track| track.metadata.album_art.as_deref())
        .and_then(|file| app.art.get(file))
        .and_then(|art| art.as_ref())
}

/// The bar's view of the Gui, with `now` what the bar shows playing
/// ([`Gui::bar_now`]). It holds no borrow of the Gui, so the cells draw it
/// on the Gui's own surface; the cover is left out (`art`), which a face
/// that draws the picture itself puts in ([`playing_art`]).
fn bar_view<'a>(gui: &Gui, now: Option<&'a Now>) -> BarView<'a> {
    BarView {
        now,
        paused: gui.bar_paused(),
        volume: gui.app.volume,
        shuffle: gui.app.queue.shuffle,
        repeat: gui.app.queue.repeat != crate::tui::app::Repeat::Off,
        autodj: gui.app.dj_armed(),
        quick_open: gui.dj.quick.is_some(),
        queue_open: gui.queue_open,
        has_art: playing_cover_ready(&gui.app),
        footer: gui.footer(),
        note: gui.note(),
        art: None,
    }
}

/// The card's album art: real pixels through the graphics probe where the
/// terminal can (kitty · sixel · iTerm2), the ▀-mosaic everywhere else —
/// the same two paths the TUI's facts column walks. The kit's rule holds:
/// pixels are for album art only, never chrome.
///
/// Through a slot of its own — the bar's, or the mini player's — not
/// `app.graphics`, which the Now Playing cover draws through at its own
/// size: sharing its one encoded picture, every switch between the two
/// screens decoded and encoded the cover again (60-180 ms on sixel, a
/// megabyte or two re-sent on kitty) for a picture drawn a moment ago
/// (performance audit #97). Forked on first draw, which is after the
/// probe: a fork taken with the Gui would be of the disabled answer.
fn draw_card_cover(
    frame: &mut Frame,
    rect: Rect,
    app: &App,
    slot: &mut Option<cover::Slot>,
    mosaic: bool,
) {
    let cover = app
        .now_playing
        .as_ref()
        .and_then(|track| track.metadata.album_art.as_deref())
        .and_then(|file| app.art.get(file))
        .and_then(|art| art.as_ref());
    let Some(cover) = cover else {
        return;
    };
    let slot = slot.get_or_insert_with(|| cover::Slot::new(app.graphics.fork()));
    if mosaic {
        slot.draw_mosaic(frame, rect, cover);
    } else {
        // One cover: a frame's whole budget, never starved.
        slot.draw_paced(frame, rect, cover, &cover::Pace::frame());
    }
}

/// The tips of the field that takes the keys: Search's box, or a browse
/// room's filter. They outrank the queue panel's and an armed pick's, as the
/// field's keys do: with either named, the line offered `C` to clear a queue
/// no `C` would reach. `None` where no field has the keys, or a modal does.
///
/// The filter's last part, that the arrows still move, is a list's: while a
/// wall of albums is narrowed they move no card.
fn field_tips(gui: &Gui) -> Option<std::borrow::Cow<'static, str>> {
    if gui.screen != Screen::Library || !gui.app.connected || gui.modal_open() || keep_doors::window_open(gui) {
        return None;
    }
    if search::box_open(gui) {
        return Some(t!("gui.tips.search_edit"));
    }
    if !gui.app.filtering || !gui.browse_room() {
        return None;
    }
    let line = t!("gui.tips.filter");
    match line.rsplit_once(" · ") {
        Some((field, _)) if gui.room_list().is_none() => Some(field.to_string().into()),
        _ => Some(line),
    }
}

/// The keys of an armed pick, as the Library's footer names them.
fn pick_keys(pick: crate::tui::app::Capture) -> std::borrow::Cow<'static, str> {
    use crate::tui::app::Capture;
    match pick {
        Capture::Sonic(_) => t!("gui.tips.sonic_pick"),
        Capture::TasteSeed => t!("gui.tips.discover_pick"),
        Capture::DjSeed => t!("gui.tips.dj_pick"),
        Capture::Seeds(_) => t!("gui.tips.dj_seed_pick"),
    }
}

/// The Stats or the Admin tab's `line` while Esc lets a pick go there: the
/// part that says what Esc does gives way to the pick's own, or goes where
/// the line would pass `cells`. The part is found by its key, for it is not
/// always the last. As it is with no pick, or while something above the pick
/// has Esc.
fn under_a_pick(gui: &Gui, line: String, cells: usize) -> std::borrow::Cow<'static, str> {
    let Some(pick) = gui.app.capture.filter(|_| !gui.esc_is_above()) else {
        return line.into();
    };
    let key = |part: &str| part.split(' ').next().unwrap_or_default().to_string();
    let keys = pick_keys(pick);
    let ours = keys.rsplit(" · ").next().unwrap_or_default();
    // The key's name is the language's, but one room's line in French says
    // Esc all the same.
    let esc = key(ours);
    let told = |mut ours: Option<&str>| {
        let parts = line.split(" · ").filter_map(|part| {
            let named = key(part);
            if named == esc || named == "Esc" { ours.take() } else { Some(part) }
        });
        parts.collect::<Vec<_>>().join(" · ")
    };
    let whole = told(Some(ours));
    if crate::kit::width(&whole) <= cells { whole.into() } else { told(None).into() }
}

/// The words of an armed pick (sonic-path clause 4, auto-dj clause 4) —
/// with the "· Esc cancels" tail cut while the keyboard's names are
/// hidden, and on the MP3 Player tab, whose Esc is the page's
/// (mp3-player-screen contract, clause 12): the banner's [X] stands for it
/// then.
fn capture_banner(gui: &Gui) -> Option<String> {
    let text = match gui.app.capture {
        Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::Start)) => {
            t!("gui.sonic.pick_banner_start").to_string()
        }
        Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::End)) => {
            t!("gui.sonic.pick_banner_end").to_string()
        }
        Some(crate::tui::app::Capture::TasteSeed) if peer_recs::picking(&gui.app) => peer_recs::banner(gui)?,
        Some(crate::tui::app::Capture::TasteSeed) => discover::banner(gui)?,
        _ => dj::banner(gui)?,
    };
    if gui.config.gui.key_hints && gui.screen != Screen::Device {
        return Some(text);
    }
    Some(text.rsplit_once(" · ").map_or(text.clone(), |(head, _)| head.to_string()))
}

/// An armed pick's banner row: the words in the accent, BOLD, across the
/// column, and [X] at its right to let the pick go (Esc does the same).
fn draw_capture_banner(frame: &mut Frame, gui: &mut Gui, at: Rect, text: &str) {
    let close = Rect { x: at.right().saturating_sub(3), y: at.y, width: 3, height: 1 };
    let hover = gui.ui.hovers(close);
    let avail = close.x.saturating_sub(at.x + 1) as usize;
    put(frame, at.x, at.y, &bar::clip(text, avail), Style::default().fg(th().accent).add_modifier(Modifier::BOLD));
    put(frame, close.x, at.y, "[X]", if hover { bright_bold() } else { dim() });
    gui.ui.click(close, Act::CaptureCancel);
    gui.ui.tip_keyed(close, t!("gui.bar.pick_cancel_tip").to_string());
}

/// The honest count for a browse bar's first line: the room's own plain
/// wording, or `n of m` while a filter narrows the view
/// (docs/ux-contracts/browser-top-bar.md, clause 3).
fn bar_count(gui: &Gui, plain: String) -> String {
    let pane = gui.app.pane();
    if (gui.app.filtering && gui.browse_room()) || !pane.filter.is_empty() {
        let (shown, total) = pane.counts();
        t!("gui.bar.of", shown = shown, total = total).to_string()
    } else {
        plain
    }
}

/// Where a right-hand item of a browse bar's line one starts: ending one
/// cell in from the content's last — x62 at the queue's 47 cells, x95 at 80
/// (browser-top-bar clause 1) — measured in cells, so a CJK count does not
/// run a cell long.
fn right_at(content: Rect, text: &str) -> u16 {
    content.right().saturating_sub(1 + crate::kit::width(text) as u16)
}

/// The bar's back ◂ at (x, y). Returns how far the crumb moves over.
fn draw_bar_back(frame: &mut Frame, gui: &mut Gui, x: u16, y: u16) -> u16 {
    let back = Rect { x, y, width: 1, height: 1 };
    let hover = gui.ui.hovers(back);
    let glyph = back_glyph();
    put(frame, x, y, glyph, if hover { bright_bold() } else { dim() });
    gui.ui.click(back, Act::BarBack);
    gui.ui.tip_keyed(back, t!("gui.bar.back_tip").to_string());
    2
}

/// The bar's controls line, shared by every browse room: the filter on the
/// LEFT — the affordance, the standing chip, or (while typing) the whole
/// line as the field — and the whole-list verbs on the right, gated on the
/// pane holding playable rows (clauses 2, 13, 20–23).
fn draw_bar_controls(frame: &mut Frame, gui: &mut Gui, content: Rect, y: u16) {
    let filtering = gui.app.filtering && gui.browse_room();
    let filter = gui.app.pane().filter.clone();

    // The [X] that clears the filter, shared by the field and the chip.
    let close = |frame: &mut Frame, gui: &mut Gui, x: u16| {
        let rect = Rect { x, y, width: 3, height: 1 };
        let hover = gui.ui.hovers(rect);
        put(frame, x, y, "[X]", if hover { bright_bold() } else { dim() });
        gui.ui.click(rect, Act::BarClear);
        gui.ui.tip_keyed(rect, t!("gui.bar.clear_tip").to_string());
    };

    if filtering {
        // The line is the field (clause 20): live narrowing, nothing to
        // submit — Enter keeps the narrowed list, Esc lets go of it.
        put(frame, content.x, y, "/", accent().add_modifier(Modifier::BOLD));
        let close_x = content.right().saturating_sub(4);
        close(frame, gui, close_x);
        let width = close_x.saturating_sub(content.x + 3);
        text_field(frame, &mut gui.ui, content.x + 2, y, &filter, filter.chars().count(), width, Style::default());
        return;
    }

    // Left: the filter — a standing one wears its chip (clickable to keep
    // typing; the prompt reopens on what was typed), an idle one its
    // affordance.
    if !filter.is_empty() {
        let chip = format!("/ {}", bar::clip(&filter, 24));
        let rect = Rect { x: content.x, y, width: crate::kit::width(&chip) as u16, height: 1 };
        let hover = gui.ui.hovers(rect);
        put(
            frame,
            content.x,
            y,
            &chip,
            if hover { bright_bold() } else { accent().add_modifier(Modifier::BOLD) },
        );
        gui.ui.click(rect, Act::BarFilter);
        close(frame, gui, rect.right() + 1);
    } else {
        let label = format!("/ {}", t!("gui.bar.filter"));
        let rect = Rect { x: content.x, y, width: crate::kit::width(&label) as u16, height: 1 };
        let hover = gui.ui.hovers(rect);
        put(frame, content.x, y, &label, if hover { bright_bold() } else { dim() });
        gui.ui.click(rect, Act::BarFilter);
        gui.ui.tip_keyed(rect, format!("{label} — f"));
    }

    // Right: the verbs, dropped from the tail when the room is squeezed
    // (shuffle first, then queue all — play holds out longest).
    if !gui.app.pane().has_tracks() {
        return;
    }
    let forward_glyph = forward_glyph();
    let shuffle_glyph = if legacy_conhost() { "" } else { "⇄ " };
    let mut verbs: Vec<(String, Act)> = vec![
        (format!("{forward_glyph} {}", t!("gui.bar.play")), Act::BarPlay),
        (format!("+ {}", t!("gui.bar.queue")), Act::BarQueueAll),
        (format!("{shuffle_glyph}{}", t!("gui.shuffle_word")), Act::BarShuffle),
    ];
    let sep = " · ";
    // In cells, not letters: a Japanese or a Chinese one takes two, and each
    // verb was drawn over the end of the one before it.
    let cells = |text: &str| crate::kit::width(text) as u16;
    let width_of = |verbs: &[(String, Act)]| -> u16 {
        let labels: u16 = verbs.iter().map(|(l, _)| cells(l)).sum();
        labels + cells(sep) * verbs.len().saturating_sub(1) as u16
    };
    let left_edge = content.x
        + if filter.is_empty() {
            3 + cells(&t!("gui.bar.filter"))
        } else {
            3 + cells(&bar::clip(&filter, 24)) + 5
        };
    while verbs.len() > 1 && content.right().saturating_sub(left_edge + 2) < width_of(&verbs) {
        verbs.pop();
    }
    let mut vx = content.right().saturating_sub(width_of(&verbs) + 1);
    for (i, (label, act)) in verbs.iter().enumerate() {
        if i > 0 {
            put(frame, vx, y, sep, dim());
            vx += cells(sep);
        }
        let rect = Rect { x: vx, y, width: cells(label), height: 1 };
        let hover = gui.ui.hovers(rect);
        let accent_verb = matches!(act, Act::BarPlay);
        let style = match (hover, accent_verb) {
            (true, _) => bright_bold(),
            (false, true) => accent(),
            (false, false) => dim(),
        };
        put(frame, vx, y, label, style);
        gui.ui.click(rect, act.clone());
        // The key rides the tooltip, the close-control's own pattern —
        // the tips line has no room for more entries.
        let key = match act {
            Act::BarPlay => "p",
            Act::BarQueueAll => "A",
            _ => "S",
        };
        gui.ui.tip_keyed(rect, format!("{label} — {key}"));
        vx += rect.width;
    }
}

/// The shared list renderer for the App's browse panes: kit table rows —
/// tracks with the playing marker, durations and the hover [+]; drill rows
/// (folders, classes, artists…) with their dim detail column. `rows` pairs
/// each drawn row with its PANE index, so a class filter upstream costs
/// clicks nothing.
///
/// Takes the surface and the rows apart rather than the whole `Gui`, so
/// callers can hand it BORROWED entries: this runs every frame, and the
/// per-frame clone of every visible row it used to require was measurable
/// drawing time spent on nothing.
#[allow(clippy::too_many_arguments)]
fn draw_pane_rows(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    playing: Option<&str>,
    rows: &[(usize, &Entry)],
    list: Rect,
    selected: Option<usize>,
    pane: List,
    // An armed pick consumes the next activation outright (clause 10) —
    // the hover verbs must not offer to queue what a click would capture.
    queue_plus: bool,
) {
    draw_marked_rows(frame, ui, playing, rows, &[], list, selected, pane, queue_plus);
}

/// [`draw_pane_rows`] with each drawn row's copy mark (`marks`, by the
/// row's place in `rows`; keep-a-copy spec §5.3–§5.4): a song's or a
/// folder's, one glyph in the row's lead — the playing `▸` wins the cell.
#[allow(clippy::too_many_arguments)]
fn draw_marked_rows(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    playing: Option<&str>,
    rows: &[(usize, &Entry)],
    marks: &[Option<crate::api::types::JobMark>],
    list: Rect,
    selected: Option<usize>,
    pane: List,
    queue_plus: bool,
) {
    draw_worded_rows(frame, ui, playing, rows, marks, list, selected, pane, queue_plus, Words::Label);
}

/// What a list's rows say.
#[derive(Clone, Copy)]
enum Words<'a> {
    /// Their labels.
    Label,
    /// The songs of an album, as its page says them; any other row its label.
    Album(&'a albums::SongWords),
    /// What Search says of each, by the row's place among the rows drawn.
    Said(&'a [search::RowSaid<'a>]),
}

/// `name` from (`x`, `y`) in its `style`, and after it " · " and `aside` in
/// the style of what stands `back`, the two cut as one line in `room` cells.
/// Cut inside the name, the line is the name's alone.
fn put_named(frame: &mut Frame, (x, y): (u16, u16), room: usize, (name, style): (&str, Style), (aside, back): (Option<&str>, Style)) {
    let words = match aside {
        Some(aside) => format!("{name} · {aside}"),
        None => name.to_string(),
    };
    let shown = bar::clip(&words, room);
    let name = if shown.starts_with(name) { name } else { &*shown };
    put(frame, x, y, name, style);
    put(frame, x + crate::kit::width(name) as u16, y, &shown[name.len()..], back);
}

/// [`draw_marked_rows`] whose rows say what `words` has for them.
#[allow(clippy::too_many_arguments)]
fn draw_worded_rows(
    frame: &mut Frame,
    ui: &mut Surface<Act>,
    playing: Option<&str>,
    rows: &[(usize, &Entry)],
    marks: &[Option<crate::api::types::JobMark>],
    list: Rect,
    selected: Option<usize>,
    pane: List,
    queue_plus: bool,
    words: Words,
) {
    let tab = pane.tab().unwrap_or(Tab::Files);
    let row_act = |i: usize| Act::PaneRow(pane, i, RowVerb::Open);
    let queue_act = |i: usize| Act::PaneRow(pane, i, RowVerb::Queue);
    let next_act = |i: usize| Act::PaneRow(pane, i, RowVerb::Next);
    let now_act = |i: usize| Act::PaneRow(pane, i, RowVerb::Now);
    let more_act = |i: usize| Act::More(tab, i);
    for (row, (index, entry)) in rows.iter().enumerate() {
        let y = list.y + row as u16;
        let rect = Rect { x: list.x, y, width: list.width, height: 1 };
        let hover = ui.hovers(rect);
        // Search's box asks the server: what it found stands until the answer.
        if pane != List::Search {
            ui.note_narrowed(rect);
        }
        let is_sel = *index == selected.unwrap_or(usize::MAX);
        if is_sel {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), rect);
        }
        let name_width = list.width as usize - 10;
        // What the verbs under the pointer leave of it.
        let beside_verbs = name_width.saturating_sub(12);
        let said = match words {
            Words::Said(said) => said.get(row),
            _ => None,
        };
        match entry {
            Entry::Track { label, track } => {
                let is_playing = playing == Some(track.filepath.as_str());
                let (marker, style) = match (is_sel, is_playing, hover) {
                    (true, playing, _) => (playing, sel().add_modifier(Modifier::BOLD)),
                    (false, true, _) => (true, Style::default().fg(th().ok).add_modifier(Modifier::BOLD)),
                    (false, false, true) => (false, bright_bold()),
                    (false, false, false) => (false, Style::default()),
                };
                if marker {
                    let mark = forward_glyph();
                    put(frame, list.x, y, mark, if is_sel { sel().add_modifier(Modifier::BOLD) } else { Style::default().fg(th().ok).add_modifier(Modifier::BOLD) });
                } else if let Some(mark) = marks.get(row).copied().flatten() {
                    keep_doors::draw_lead_mark(frame, ui, list.x, y, mark, is_sel);
                }
                let put_words = |frame: &mut Frame, verbs: bool| {
                    let room = if verbs { beside_verbs } else { name_width };
                    match (words, said) {
                        (Words::Album(album), _) => album.put(frame, (list.x + 2, y), (room, verbs), track, style, is_sel),
                        (_, Some(said)) => said.put(frame, (list.x + 2, y), verbs, (name_width, beside_verbs), style, is_sel),
                        _ => put(frame, list.x + 2, y, &bar::clip(label, room), style),
                    }
                };
                // A right click opens the row's sheet (track-actions
                // contract, entry point 1).
                ui.context(rect, more_act(*index));
                if hover && !is_sel && queue_plus {
                    // Play now · Add next · Add to the end (contract clause
                    // 32) · the sheet, each with the key its dwell tooltip
                    // names.
                    let verbs = [
                        (if legacy_conhost() { "[>]" } else { "[▸]" }, now_act(*index), t!("gui.files.now_tip")),
                        (if legacy_conhost() { "[^]" } else { "[»]" }, next_act(*index), t!("gui.files.next_tip")),
                        ("[+]", queue_act(*index), t!("gui.files.queue_tip")),
                        (if legacy_conhost() { "[.]" } else { "[⋯]" }, more_act(*index), t!("gui.act.more_tip")),
                    ];
                    put_words(frame, true);
                    ui.click(rect, row_act(*index));
                    let mut x = rect.right() - 3;
                    for (glyph, act, tip) in verbs.into_iter().rev() {
                        let cell = Rect { x, y, width: 3, height: 1 };
                        // Dim at rest, bright under the hand — the text
                        // button's rule, so the verb about to fire says so.
                        put(frame, x, y, glyph, if ui.hovers(cell) { bright_bold() } else { dim() });
                        ui.click(cell, act);
                        ui.tip_keyed(cell, tip.to_string());
                        x = x.saturating_sub(4);
                    }
                } else {
                    put_words(frame, false);
                    let time = track.metadata.duration.map(bar::fmt_time).unwrap_or_default();
                    let tstyle = if is_sel { sel() } else { dim() };
                    put(frame, rect.right() - 1 - time.chars().count() as u16, y, &time, tstyle);
                    ui.click(rect, row_act(*index));
                }
            }
            other => {
                let style = match (is_sel, hover) {
                    (true, _) => sel().add_modifier(Modifier::BOLD),
                    (false, true) => bright_bold(),
                    (false, false) if matches!(other, Entry::Parent) => dim(),
                    (false, false) => Style::default(),
                };
                if let Some(said) = said {
                    said.put(frame, (list.x + 2, y), false, (name_width, beside_verbs), style, is_sel);
                } else {
                    // A drill row's trailing count or year — "Ambient (12)",
                    // "Dummy (1994)" — reads dim (library-rooms contract, clause 2).
                    let label = other.label();
                    let (main, suffix) = match (matches!(other, Entry::Node { .. }), label.rfind(" (")) {
                        (true, Some(at)) if label.ends_with(')') => (&label[..at], &label[at..]),
                        _ => (label, ""),
                    };
                    // In cells, not characters: a Japanese name's glyphs take
                    // two each, and its count stood over the end of it.
                    let shown = bar::clip(main, name_width.saturating_sub(crate::kit::width(suffix)));
                    put(frame, list.x + 2, y, &shown, style);
                    if !suffix.is_empty() {
                        let sstyle = if is_sel { sel() } else { dim() };
                        put(frame, list.x + 2 + crate::kit::width(&shown) as u16, y, suffix, sstyle);
                    }
                }
                if let (Entry::Dir { .. }, Some(mark)) = (other, marks.get(row).copied().flatten()) {
                    keep_doors::draw_lead_mark(frame, ui, list.x, y, mark, is_sel);
                }
                // Drill rows carry a dim right-hand column — a hit count,
                // a closeness — the kit table's detail spot.
                let detail = said.and_then(|said| said.detail.as_deref()).or(match other {
                    Entry::Search { detail, .. } | Entry::Sonic { detail, .. } => Some(detail.as_str()),
                    _ => None,
                });
                if let Some(detail) = detail.filter(|d| !d.is_empty()) {
                    let shown = bar::clip(detail, 14);
                    let dstyle = if is_sel { sel() } else { dim() };
                    put(frame, rect.right() - 1 - crate::kit::width(&shown) as u16, y, &shown, dstyle);
                }
                ui.click(rect, row_act(*index));
            }
        }
    }
}

fn draw_settings(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    match gui.settings_room {
        Some(SettingsRoom::Servers) => return servers::draw_room(frame, gui, content),
        None => {}
    }
    let (check_on, check_off) = check_glyphs();
    put(frame, content.x, content.y, &t!("gui.set.playback"), dim());
    put(frame, content.x, content.y + 7, &t!("gui.set.servers_group"), dim());
    put(frame, content.x, content.y + 10, &t!("gui.set.torrents_group"), dim());
    put(frame, content.x, content.y + 13, &t!("gui.set.display_group"), dim());

    // The blend row's label pads to a column in cells (a translation may be
    // wider than the English), its value to four (off is a word), and its -
    // and + cells are placed off those same widths below, so the drawn
    // glyphs and their hit cells agree.
    let blend_name = t!("gui.set.blend").to_string();
    let blend_w = crate::kit::width(&blend_name).max(14);
    let blend = fmt_blend(gui.app.crossfade);
    let rows: [(String, String); SET_ROWS] = [
        (
            format!(
                "{blend_name}{} -  {}{blend}  +",
                " ".repeat(blend_w - crate::kit::width(&blend_name)),
                " ".repeat(4usize.saturating_sub(crate::kit::width(&blend)))
            ),
            t!("gui.set.blend_desc").to_string(),
        ),
        (
            format!("{} {}", if gui.app.gapless { check_on } else { check_off }, t!("gui.set.gapless")),
            t!("gui.set.gapless_desc").to_string(),
        ),
        (
            format!(
                "{} {}",
                if gui.app.blend_skips { check_on } else { check_off },
                t!("gui.set.blend_skips")
            ),
            t!("gui.set.blend_skips_desc").to_string(),
        ),
        (
            format!(
                "{} {}",
                if gui.app.pause_fade { check_on } else { check_off },
                t!("gui.set.pause_fade")
            ),
            t!("gui.set.pause_fade_desc").to_string(),
        ),
        (
            format!(
                "{} {}",
                if gui.app.resume_queue { check_on } else { check_off },
                t!("gui.set.resume")
            ),
            t!("gui.set.resume_desc").to_string(),
        ),
        (
            format!("{} {}", t!("gui.srv.manage"), forward_glyph()),
            t!("gui.srv.manage_desc").to_string(),
        ),
        (
            format!("{} {}", if gui.config.torrent.ask { check_on } else { check_off }, t!("gui.set.tor_ask")),
            t!("gui.set.tor_ask_desc").to_string(),
        ),
        (
            format!("{} {}", if gui.config.gui.key_hints { check_on } else { check_off }, t!("gui.set.key_hints")),
            t!("gui.set.key_hints_desc").to_string(),
        ),
    ];

    for (i, (label, desc)) in rows.iter().enumerate() {
        let y = row_y(content.y, i);
        // A row the column has no line for (a pick's banner at the minimum
        // height) is not drawn, so it cannot land on the bar's seek line.
        if y >= content.bottom() {
            continue;
        }
        let rect = Rect { x: content.x, y, width: content.width, height: 1 };
        let selected = gui.cursor == Some(i);
        let hover = gui.ui.hovers(rect);
        if selected {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), rect);
        }
        let (label_style, desc_style) = if selected {
            (sel().add_modifier(Modifier::BOLD), sel())
        } else if hover {
            (bright_bold(), Style::default().fg(th().bright))
        } else {
            (Style::default(), dim())
        };
        put(frame, content.x, y, label, label_style);
        // The description takes whatever room the row has left, clipped at
        // the cell edge — with the queue open that is not much, and the
        // full sentence returns the moment the queue folds away. A label
        // wider than the column (a translation, the torrents switch)
        // pushes it over rather than being written through.
        let desc_x = content.x + (crate::kit::width(label) as u16 + 2).max(27);
        let avail = rect.right().saturating_sub(desc_x) as usize;
        if avail >= 10 {
            put(frame, desc_x, y, &bar::clip(desc, avail), desc_style);
        }
        gui.ui.click(rect, Act::Row(i));
        // The blend's - and + are their own targets, drawn after the row so
        // the later rect wins the hit (the kit's overlay rule).
        if i == ROW_BLEND {
            let minus = Rect { x: content.x + blend_w as u16 + 1, y, width: 1, height: 1 };
            let plus = Rect { x: content.x + blend_w as u16 + 10, y, width: 1, height: 1 };
            gui.ui.click(minus, Act::BlendDown);
            gui.ui.click(plus, Act::BlendUp);
        }
    }
}

/// The sheet's door on each pane's rows (track-actions contract, entry
/// point 1): the App's pane, by tab, and the row.
/// Where settings row `i` draws, under its section label.
fn row_y(top: u16, i: usize) -> u16 {
    match i {
        i if i < ROW_MANAGE => top + 1 + i as u16,
        ROW_MANAGE => top + 8,
        ROW_ASK => top + 11,
        _ => top + 14,
    }
}

// ── Input ───────────────────────────────────────────────────────────────────

/// Keys, contextual and few — the letters the tips line names. Returns
/// true to quit.
fn handle_key(gui: &mut Gui, key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return true;
    }
    gui.app.rows_in_use();
    // The quit's gate during a sync holds every key but Ctrl+C (clause 57).
    if device::quit_gate_open(gui) {
        device::quit_gate_key(gui, key);
        return false;
    }
    // A write on the MP3 Player tab holds every key but Ctrl+C, ahead of
    // any modal a worker's answer opened over it (mp3-player-screen
    // contract, clauses 9–10).
    if gui.screen == Screen::Device && device::writing(gui) {
        return device::handle_key(gui, key);
    }
    // The mini player draws no window. One left up, or a dialog of the
    // page's, waits for the room to be drawn in, and no key answers it unseen:
    // the keys that work are the player's (mini-player contract, clause 9).
    if gui.hides_a_window() {
        return match key.code {
            KeyCode::Char('q') => true,
            KeyCode::Char(' ' | 'p' | 'n' | '-' | '+' | '=') => transport_key(gui, key.code).unwrap_or(false),
            _ => false,
        };
    }
    // Auto DJ's chooser owns the keyboard while it is up; then the servers
    // surfaces: an open modal owns the keyboard outright, the room takes its
    // row keys, and everything else falls through untouched.
    if let Some(quit) = actions::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = dj::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = servers::handle_key(gui, key) {
        return quit;
    }
    // The torrent surfaces next: the arrival chooser can be up over any
    // room, and the room itself owns the keys while it is open.
    if let Some(quit) = torrent::handle_key(gui, key) {
        return quit;
    }
    // Keep a copy and the Copies list own the keyboard while up, over
    // whichever room asked for them (keep-a-copy spec §12.3).
    if let Some(quit) = keep_doors::window_key(gui, key) {
        return quit;
    }
    // Add from YouTube's: its sheets and windows over the room or Files,
    // then the room itself — its link field takes the typed keys while it
    // holds them, its controls' letters and its list's keys the rest.
    if let Some(quit) = ytdl::handle_key(gui, key) {
        return quit;
    }
    // The mood Filters' modal owns the keyboard ahead of every room: the
    // room beneath is inert (library-rooms clause 32).
    if gui.screen == Screen::Library
        && let Some(quit) = moods::handle_key(gui, key)
    {
        return quit;
    }
    // A pick armed in the Library goes with the user to the other screens,
    // its banner too, and the first Esc is the pick's there as well: let go
    // as the banner's [X] lets it go, home to the room that asked. What
    // stands on top closes first. The DJ's first song was asked from no
    // room, so its screen stays up and the next Esc is the screen's own.
    if key.code == KeyCode::Esc
        && gui.screen != Screen::Library
        && gui.app.capture.is_some()
        && !gui.esc_is_above()
    {
        return gui.act(Act::CaptureCancel);
    }
    // The Now Playing screen has no rooms and no queue panel: the TUI's
    // view has its own queue tab, and the screen's keys are the view's.
    if gui.screen == Screen::NowPlaying {
        return now::handle_key(gui, key);
    }
    // The Stats screen hosts the stats page: its keys are the page's.
    if gui.screen == Screen::Stats {
        return stats::handle_key(gui, key);
    }
    // The Admin screen routes its keys by focus: the hallway's, a hosted
    // room's, or the log's.
    if gui.screen == Screen::Admin {
        return admin::handle_key(gui, key);
    }
    // The MP3 Player screen hosts the firmware page: its keys are the
    // page's, and the GUI keeps its own few.
    if gui.screen == Screen::Device {
        return device::handle_key(gui, key);
    }
    let free = gui.app.connected
        && !actions::modal_open(gui)
        && !dj::modal_open(gui)
        && !sonic::modal_open(gui)
        && !playlists::modal_open(gui);
    // Search's box while it is taking text: ahead of the queue panel, whose
    // `C` clears the queue, and of an armed pick's Esc. One Esc, one layer.
    if free && let Some(quit) = search::box_key(gui, key) {
        return quit;
    }
    let browse = gui.browse_room() && free;
    // The bar's filter owns the keyboard while it is taking text (the
    // App's prompt claims the editing keys; the arrows fall through so
    // the narrowed list can be walked mid-thought). This gate outranks
    // the room handlers — a typed letter must never queue a row.
    if browse && gui.app.filtering {
        gui.app.tab = gui.browse_tab();
        // Narrowing is walking the list (the kit's list-cursor law): the
        // typed letters pick the cursor up on the first match, so Enter,
        // Enter opens it (browser-top-bar contract, clause 22).
        let list = gui.room_list();
        let typed = |gui: &mut Gui, action: Action| {
            gui.forward(action);
            if let Some(list) = list.filter(|_| gui.app.filtering) {
                gui.list_mut(list).pick_up();
            }
        };
        match key.code {
            KeyCode::Enter => typed(gui, Action::Submit),
            KeyCode::Esc => gui.forward(Action::Cancel),
            KeyCode::Backspace => typed(gui, Action::Backspace),
            KeyCode::Down | KeyCode::Up => {
                let down = key.code == KeyCode::Down;
                let action = if down { Action::Down } else { Action::Up };
                match list {
                    Some(List::Playlists) => playlists::step_names(gui, if down { 1 } else { -1 }),
                    Some(List::Library) => {
                        gui.walk(List::Library, action);
                        library::keep_off_parent(gui);
                    }
                    Some(list) => gui.walk(list, action),
                    None => gui.forward(action),
                }
            }
            KeyCode::Char(c) => typed(gui, Action::Input(c)),
            _ => {}
        }
        return false;
    }
    // The queue panel while it has the keys (track-actions contract,
    // clause 19) — ahead of every room, so a room's Esc or Enter never
    // takes what the panel was handed, whichever room is up.
    if let Some(quit) = actions::queue_key(gui, key) {
        return quit;
    }
    // The bar's own keys, every browse room alike; Esc clears a standing
    // filter before it means anything else in the room.
    if browse {
        match key.code {
            KeyCode::Char('f') => return gui.act(Act::BarFilter),
            KeyCode::Char('p') => return gui.act(Act::BarPlay),
            KeyCode::Char('A') => return gui.act(Act::BarQueueAll),
            KeyCode::Char('S') => return gui.act(Act::BarShuffle),
            // The mood Filters' modal, where the room offers it (library-
            // rooms clause 31): no browse room binds `o`.
            KeyCode::Char('o') if moods::offered_here(gui) => {
                return gui.act(Act::Mood(moods::MoodAct::Open { key: true }));
            }
            KeyCode::Esc if !gui.app.pane().filter.is_empty() => {
                return gui.act(Act::BarClear);
            }
            _ => {}
        }
    }
    // An armed pick is the loudest thing on screen after the fields and the
    // windows (the rooms' own dialogs and lists have their keys below): Esc
    // stops picking before it stows a cursor or climbs a level, and goes
    // home to the room that asked — the App's own Cancel contract,
    // followed on this surface too (sonic-path clause 12, discovery-page
    // clause 14, peer-recs build plan D32, auto-dj clause 65). Once it is
    // gone: a Cancel some other prompt took ended that prompt, and the pick
    // still stands (one Esc, one layer).
    if key.code == KeyCode::Esc
        && !gui.esc_is_above()
        && let Some(pick) = gui.app.capture
    {
        let room_pick = peer_recs::picking(&gui.app);
        gui.cancel();
        if gui.app.capture.is_none() {
            gui.pick_home(pick, room_pick);
        }
        return false;
    }
    if gui.active == ALBUMS_NAV
        && gui.app.connected
        && let Some(quit) = albums::handle_key(gui, key)
    {
        return quit;
    }
    if let Some(quit) = library::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = sonic::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = discover::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = peer_recs::handle_key(gui, key) {
        return quit;
    }
    if let Some(quit) = playlists::handle_key(gui, key) {
        return quit;
    }
    let settings = gui.active == SETTINGS_NAV;
    // With no session Files shows no row for a key to work (the list rooms'
    // rule): the rows kept for the same server's return are out of sight.
    let files = gui.active == FILES_NAV && gui.app.connected;
    // Keep a copy's `c` in the browse rooms — the held row or card, else
    // the page's own subject (keep-a-copy spec §4.9) — and `C`, the Copies
    // list (the user's 2026-10-27 decision).
    if let Some(quit) = keep_doors::room_key(gui, key) {
        return quit;
    }
    if let Some(quit) = search::handle_key(gui, key) {
        return quit;
    }
    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Tab => return gui.act(Act::ToggleQueue),
        KeyCode::Char(c @ '1'..='9') => {
            return gui.act(Act::Nav(c as usize - '1' as usize));
        }
        KeyCode::Char('0') => return gui.act(Act::Screen(Screen::NowPlaying)),
        // The Stats screen, the third tab (stats-screen contract, entry 2).
        KeyCode::Char('T') => return gui.act(Act::Screen(Screen::Stats)),
        // The Admin screen (admin-screen contract, entry 2).
        KeyCode::Char('M') => return gui.act(Act::Screen(Screen::Admin)),
        // The MP3 Player screen (mp3-player-screen contract, entry 2): `K`,
        // whose lowercase is no key of the GUI's — and the page's `d`, `s`,
        // `a`, `c`, `w` and `r` are lowercase — so Shift or Caps Lock on a
        // key that is one (the browse bar's `f`, when the tab's key was
        // `F`) never opens it.
        KeyCode::Char('K') => return gui.act(Act::Screen(Screen::Device)),
        // The visualizer's window (visualizer-window contract, entry 2).
        KeyCode::Char('V') => return gui.act(Act::VizWindow),
        // The tenth room has no digit; `D` is the capital beside `A`'s toggle.
        KeyCode::Char('D') => return gui.act(Act::Nav(DJ_NAV)),
        // Nor the Discover room: `G` opens it, and asks again while it is
        // up (discovery-page clause 3); dead while the row is absent.
        KeyCode::Char('G') => return gui.act(Act::Nav(DISCOVER_NAV)),
        // Nor the Peer recs room: `R` opens it, and asks for new seeds while
        // it is up (peer-recs contract §1.1); dead while the row is absent.
        KeyCode::Char('R') => return gui.act(Act::Nav(PEER_RECS_NAV)),
        // `/` is the search key everywhere, the TUI's own habit: land on
        // Search with the query box open.
        KeyCode::Char('/') => {
            // By the nav's own door, so the room left is left whole. With
            // Search up already the box alone: the door would clear a note
            // about the search.
            if gui.active != SEARCH_NAV {
                gui.act(Act::Nav(SEARCH_NAV));
            }
            return gui.act(Act::EditQuery);
        }
        KeyCode::Down if settings => {
            gui.cursor = Some(gui.cursor.map_or(0, |c| (c + 1).min(SET_ROWS - 1)));
        }
        KeyCode::Up if settings => {
            gui.cursor = Some(gui.cursor.map_or(SET_ROWS - 1, |c| c.saturating_sub(1)));
        }
        // The Files list is the App's own pane: arrows, Enter, back and
        // queue-add forward straight to the shared state machine.
        // A walking key picks the cursor up, then walks it; the row verbs
        // want it up; Esc stows it (the kit's list-cursor law).
        KeyCode::Down if files => gui.walk(List::Files, Action::Down),
        KeyCode::Up if files => gui.walk(List::Files, Action::Up),
        KeyCode::PageDown if files => gui.walk(List::Files, Action::PageDown),
        KeyCode::PageUp if files => gui.walk(List::Files, Action::PageUp),
        // Enter and back bring the cursor into view, so no key acts on a
        // row nobody sees (Q-S2-2): Enter where it was held — stowed, it
        // does nothing — and back where Files' place moved.
        KeyCode::Enter if files => {
            let held = gui.files_view.held;
            gui.row_verb(List::Files, Action::Activate);
            if held {
                gui.files_view.reveal = true;
            }
        }
        KeyCode::Char('h') | KeyCode::Backspace if files => {
            gui.seat(List::Files);
            let before = gui.files_place();
            gui.forward(Action::Back);
            if gui.files_place() != before {
                gui.files_view.reveal = true;
            }
        }
        KeyCode::Char('a') if files => gui.row_verb(List::Files, Action::AddToQueue),
        KeyCode::Char('N') if files => gui.row_verb(List::Files, Action::AddNext),
        KeyCode::Char('P') if files => gui.row_verb(List::Files, Action::PlayNow),
        KeyCode::Esc if files => gui.files_view.stow(),
        // Add from YouTube's door: `y`, under every word its spot shows and
        // where the word gave way — no letter on screen (TermFiles F1).
        KeyCode::Char('y') if files && ytdl_here::door_live(gui) => ytdl_here::open(gui),
        KeyCode::Esc => gui.cursor = None,
        KeyCode::Left => {
            if let Some(row) = gui.cursor.filter(|_| settings) {
                gui.adjust_row(row, -1);
            }
        }
        KeyCode::Right => {
            if let Some(row) = gui.cursor.filter(|_| settings) {
                gui.adjust_row(row, 1);
            }
        }
        KeyCode::Enter => {
            if let Some(row) = gui.cursor.filter(|_| settings) {
                return gui.act(Act::Row(row));
            }
        }
        // Space toggles under the cursor (the kit's checkbox law); stowed,
        // it is the transport key.
        KeyCode::Char(' ') => {
            return match gui.cursor.filter(|_| settings) {
                Some(row) => gui.act(Act::Row(row)),
                None => gui.act(Act::PlayPause),
            };
        }
        KeyCode::Char('p') => return gui.act(Act::Prev),
        KeyCode::Char('n') => return gui.act(Act::Next),
        KeyCode::Char('s') => return gui.act(Act::Shuffle),
        KeyCode::Char('r') => return gui.act(Act::Repeat),
        KeyCode::Char('A') => return gui.act(Act::AutoDj),
        KeyCode::Char('m') => return gui.act(Act::MoreKey),
        KeyCode::Char('-') => return gui.act(Act::VolDown),
        KeyCode::Char('+') | KeyCode::Char('=') => return gui.act(Act::VolUp),
        _ => {}
    }
    false
}

/// The transport's letters as the Library binds them — Space, `p`, `n`,
/// `s`, `r`, `A`, `-`, `+` and `=` — for a screen that takes them outside
/// the Library's own tail (the Admin tab's hallway, the mini player over a
/// window). `None` when `code` is none of them; else whether to quit.
fn transport_key(gui: &mut Gui, code: KeyCode) -> Option<bool> {
    let act = match code {
        KeyCode::Char(' ') => Act::PlayPause,
        KeyCode::Char('p') => Act::Prev,
        KeyCode::Char('n') => Act::Next,
        KeyCode::Char('s') => Act::Shuffle,
        KeyCode::Char('r') => Act::Repeat,
        KeyCode::Char('A') => Act::AutoDj,
        KeyCode::Char('-') => Act::VolDown,
        KeyCode::Char('+') | KeyCode::Char('=') => Act::VolUp,
        _ => return None,
    };
    Some(gui.act(act))
}

// ── The loop and the room it runs in ────────────────────────────────────────

/// The workers' channels, as startup opens them: what the loop dispatches
/// through and drains, and what teardown sends the audio its shutdown on.
struct Channels {
    event_rx: Receiver<Event>,
    audio_tx: Sender<AudioCmd>,
    api_tx: Sender<worker::ApiCmd>,
    event_tx: Sender<Event>,
    /// The control face, when the launcher asked for one: its listener
    /// lives for the session (the handle stops it on the way out), and the
    /// loop answers its requests each frame — in a terminal or a window.
    control: Option<(control::Handle, Receiver<control::Request>)>,
}

/// What the loop's two halves carry from one turn to the next, whoever
/// runs them — the terminal's poll loop or the window's event loop
/// (gui/window/): the channels, the queue saver and whether the pointer
/// is a hand.
struct Ctx {
    channels: Channels,
    saver: tui::QueueSaver,
    hand: bool,
    /// Bracketed paste is on: while Add from YouTube's room or Files
    /// window is up, or Add torrent's room, a paste comes whole, for its
    /// link field ([`Host::paste`]).
    paste: bool,
    /// Two clocks behind the brisk wait (`kit::pace`): the workers'
    /// requests the App sends, and the side threads' calls — a sign-in, a
    /// torrent check, the Stats page's load — which say themselves when
    /// they are out.
    asked: Expecting,
    side: Expecting,
    /// Whether anything happened since the last frame that it does not
    /// show yet — input, an answer, a timer of the App's — and when it was
    /// drawn. With `gate` on, a pass with nothing new skips its draw
    /// (performance audit #102): a paused GUI redrew the same frame ten
    /// times a second, thirty with the visualizer window open, each a full
    /// render and a diff of every cell. Both loops set `gate`, the
    /// terminal's and the window's; what a window's surface needs drawn
    /// though the player is unchanged (cleared, or owed a present) its host
    /// says ([`Host::must_draw`]).
    dirty: bool,
    drawn: Instant,
    gate: bool,
}

impl Ctx {
    /// Made where the loop begins, so the saver's first signature is the
    /// App as the loop finds it.
    fn new(app: &App, channels: Channels) -> Self {
        Ctx {
            channels,
            saver: tui::QueueSaver::new(app),
            hand: false,
            paste: false,
            asked: Expecting::default(),
            side: Expecting::default(),
            dirty: true,
            drawn: Instant::now(),
            gate: false,
        }
    }
}

/// Whatever shows the GUI, for what the loop asks of it beyond drawing:
/// the pointer's shape over something clickable (the terminal writes the
/// OSC 22 shape; a native window sets its own cursor), and whether this
/// pass must draw though nothing in the player changed.
pub(crate) trait Host {
    fn pointer(&mut self, hand: bool);

    /// A paste to arrive whole (bracketed paste) rather than typed, while
    /// Add from YouTube wants one for its link field. A native window reads
    /// its clipboard on the paste chord itself ([`window::face::Face::
    /// takes_paste`]), so only the terminal does anything here.
    fn paste(&mut self, _on: bool) {}

    /// The host needs this pass drawn whatever the player holds: a
    /// window's surface just cleared (a resize, the window shown), a
    /// present it owes, a cover decoded since. A terminal's screen keeps
    /// what was written to it, so it never does.
    fn must_draw(&self) -> bool {
        false
    }
}

/// The terminal as a [`Host`]: the shape escape goes out only while the
/// mouse is captured, as it always has.
struct TermHost {
    mouse_on: bool,
}

impl Host for TermHost {
    fn pointer(&mut self, hand: bool) {
        set_pointer_shape(hand, self.mouse_on);
    }

    /// `CSI ?2004h` / `?2004l`. A terminal that ignores it still types a
    /// paste as keys — the link field keeps the keys after a find for them
    /// ([`ytdl::YtUi`]). Never on Windows: crossterm reads no paste there,
    /// so a console that honoured the mode would hand the brackets over as
    /// keys (an Esc, then `[`, `2` …).
    fn paste(&mut self, on: bool) {
        if cfg!(windows) {
            return;
        }
        use ratatui::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
        let _ = if on {
            execute!(std::io::stdout(), EnableBracketedPaste)
        } else {
            execute!(std::io::stdout(), DisableBracketedPaste)
        };
    }
}

/// What one input left the loop to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Quit,
}

/// Whether any of these effects, once dispatched, writes the config file
/// behind the Gui's copy of it, which is then reloaded.
fn saves_config(pending: &[Effect]) -> bool {
    pending.iter().any(|e| {
        matches!(e, Effect::SaveSession | Effect::SavePeers { .. } | Effect::SaveDjLibrary { .. })
    })
}

/// The loop's frame half: workers' answers in, effects out, one frame
/// drawn (unless nothing moved), the per-frame pumps run — and the wait
/// until the next frame is wanted, which the caller sleeps on while it
/// listens for input.
fn frame<B>(
    terminal: &mut ratatui::Terminal<B>,
    gui: &mut Gui,
    ctx: &mut Ctx,
    host: &mut dyn Host,
) -> std::io::Result<Duration>
where
    B: ratatui::backend::Backend<Error = std::io::Error>,
{
    // Whatever the workers sent is folded in before anything is drawn —
    // the TUI's order. Drawn first, an answer that landed during the wait
    // missed this frame and sat out a whole second poll for the next, and
    // so did the requests it led to (performance audit #82).
    while let Ok(ev) = ctx.channels.event_rx.try_recv() {
        // The servers layer looks first: session answers that would
        // land on the TUI's connect screen open the GUI's form instead.
        // One that it keeps is news to nobody after it.
        if !servers::observe(gui, &ev) {
            ctx.dirty = true;
            continue;
        }
        // A pasted code's, taken, is like any other from here on.
        let ev = ev.undialled();
        torrent::observe(gui, &ev);
        ytdl::observe(gui, &ev);
        // A random pick that lands while results are up owes them a
        // rebuild — clause 22's promise, kept here because the App
        // consumes the pick into the setup view first.
        let sonic_random = matches!(ev, Event::SonicRandom { .. });
        let connected = matches!(ev, Event::Connected { .. });
        let was_results = gui.app.sonic.view == crate::tui::app::SonicView::Results;
        // A room's list still on its way as the session ends comes to nothing.
        let waited = gui.app.connected && gui.app.library.loading;
        // A status that says what the last one said changes nothing on
        // screen: paused or stopped, the audio thread repeats itself every
        // tick. Nor does a Peer recs clip's report that leaves the room
        // showing what it showed: the thread reports a live clip every
        // tick, and its bar moves a cell in a tenth of the clip.
        let repeat = matches!(&ev, Event::Status(status) if *status == gui.app.status);
        let clip = matches!(ev, Event::Aside(_)).then(|| peer_recs::clip_face(gui));
        // A folder that another ask's failure had put back, there after all:
        // it opens at its top, as by a press.
        let place = matches!(ev, Event::Listing { .. }).then(|| gui.files_place());
        let effects = servers::app_hears(gui, ev);
        if place.is_some_and(|was| was != gui.files_place()) {
            gui.files_view.reveal = true;
        }
        let repeat = repeat || clip.is_some_and(|was| was == peer_recs::clip_face(gui));
        ctx.dirty |= !repeat || !effects.is_empty();
        gui.pend(effects);
        if sonic_random {
            sonic::random_landed(gui, was_results);
        }
        // The room has not been asked then: it asks as a session is up again,
        // the same server's too, whose number is the one it was asked under.
        if waited && !gui.app.connected {
            gui.room_gen = None;
        }
        // A room open through a switch or a late connect asked the old
        // server, or none: it asks this one now.
        if connected && gui.app.connected {
            stats::reopen(gui);
            admin::reopen(gui);
            dj::reopen(gui);
            gui.reopen_room();
        }
    }
    // A session that came under another screen, or none before it: the room
    // asks as the Library is up again, whatever brought it back, before its
    // old rows are drawn.
    ctx.dirty |= gui.settle_room();
    // The Peer recs room settles what the fold changed under it, before
    // anything is drawn: a gate gone mid-visit yields to Files in this
    // frame, and a room pick's refusal is worded once (peer-recs build plan
    // D31, D32). What it asks goes out in this pass's dispatch.
    let settled = (gui.active, gui.note.clone());
    peer_recs::settle(gui);
    ctx.dirty |= settled != (gui.active, gui.note.clone());
    ctx.dirty |= servers::poll(gui);
    ctx.dirty |= servers::hand_over(gui);
    ctx.dirty |= torrent::poll(gui);
    // Add from YouTube's lookups and folder checks, and its job tracker's
    // turn: answers in, polls and the POSTs that are due out, its news.
    ctx.dirty |= ytdl::poll(gui);
    ctx.dirty |= stats::absorb(gui);
    // The control face's requests — the server-audio remote driving
    // this player — answered here, on the thread that owns the App. They
    // say nothing of what they changed, so a pass with a face up draws.
    if let Some((_, rx)) = &ctx.channels.control {
        control::pump(gui, rx);
        ctx.dirty = true;
    }
    // Last, whatever came or was let go above: a sign-in that waits opens
    // where nothing stands in its way.
    ctx.dirty |= servers::settle(gui);

    // A SaveSession about to be dispatched writes the config behind
    // this copy's back — a Quick Connect add mints a whole new entry
    // there. Reload after, so the dropdown and the room list it.
    let saving = saves_config(&gui.pending);
    // A parent's list may name the server that is browsed no longer: what it
    // is called and whose it is, from before the list is folded in.
    let lists = gui.pending.iter().any(|e| matches!(e, Effect::SavePeers { .. }));
    let browsed = if lists { servers::browsed_peer(gui) } else { None };
    if gui.pending.iter().any(tui::awaits_answer) {
        ctx.asked.arm();
    }
    let ch = &ctx.channels;
    let unsaved = tui::dispatch(&gui.app, &mut gui.pending, &ch.audio_tx, &ch.api_tx, &ch.event_tx);
    ctx.dirty |= say_unsaved(gui, unsaved);
    ctx.saver.tick(&gui.app);
    // A stowed ← →'s debounce that this tick ends is news though nothing
    // goes out: it may draw the tab's kept answer, or take `↻ asking…`
    // down where no ask can go (R8).
    let debouncing = gui.app.peer_recs_debouncing();
    let ticked = gui.app.tick();
    ctx.dirty |= !ticked.is_empty() || (debouncing && !gui.app.peer_recs_debouncing());
    gui.pend(ticked);
    if saving {
        gui.flush_prefs();
    }
    if saving && let Ok(fresh) = config::load() {
        let renumbered = config::renumbered(&gui.config.servers, &fresh.servers);
        gui.config = fresh;
        refresh_book(gui);
        // One added again under another number is followed there by all that
        // is kept of it (multi-server contract, clause 22).
        for (was, now) in &renumbered {
            servers::light_follows(gui, was, now);
            let effects = gui.app.renumbered(was, now);
            gui.pend(effects);
            gui.save_soon();
        }
        if let Some(was) = browsed {
            servers::no_longer_listed(gui, was);
        }
        ctx.dirty = true;
    }
    if !ctx.gate || ctx.dirty || host.must_draw() || moving(gui) || ctx.drawn.elapsed() >= REDRAW_ANYWAY {
        terminal.draw(|frame| render(frame, gui))?;
        // The kitty pictures this frame stopped drawing — a queue row's
        // slot let go, a wall slot past the page — leave the terminal's
        // store now that the frame covering their cells is out.
        crate::tui::graphics::release_dropped();
        ctx.drawn = Instant::now();
        ctx.dirty = false;
        // A modal, dropdown or tooltip opened, closed or moved: the covers
        // drew this frame by last frame's footprints, so one under a modal
        // that just opened is still a picture over it (and one a modal just
        // left is still text). The next frame, which draws them by these,
        // comes at the hot pace rather than a poll later — one 10 ms frame,
        // not 100.
        if gui.ui.overlays_moved() {
            gui.hot = true;
        }
    }
    // What the window's chrome took of the pointer, which the input half
    // never heard: each press runs the cells' press preamble, then its act,
    // as a press on the cells does (src/gui/chrome.rs).
    #[cfg(feature = "window")]
    if chrome::after_draw(gui) {
        ctx.dirty = true;
    }

    // The Stats screen's page pumps its worker and its controls here too,
    // and the Admin screen its room and its log.
    let page = stats::frame(gui);
    ctx.dirty |= page.stepped;
    let admin_over = admin::frame(gui);
    // The MP3 Player screen's page: its worker's reports, its port watch,
    // and whether it has ended (mp3-player-screen contract, clause 6).
    let device = device::frame(gui);
    ctx.dirty |= device.news;
    // The visualizer window's host: the child's exit, the next texture.
    ctx.dirty |= vizwin::tick(gui);
    // Settings changed a moment ago, now resting: written.
    gui.save_rested();
    let over = over_control(gui) || page.over || admin_over || device.over;
    #[cfg(feature = "window")]
    let over = chrome::hand(gui, over);
    if over != ctx.hand {
        ctx.hand = over;
        host.pointer(ctx.hand);
    }
    // Bracketed paste follows what is up, the hand's way: on while Add
    // from YouTube's link field or Add torrent's room wants a paste, off
    // once neither does — so a room left by any road turns it off with no
    // bookkeeping.
    let paste = ytdl::wants_paste(gui) || torrent::wants_paste(gui);
    if paste != ctx.paste {
        ctx.paste = paste;
        host.paste(paste);
    }
    // A held arrow of the Admin log's bar whose log this frame left
    // undrawn lets go before it steps whatever list now stands where the
    // bar was: the pointer may rest while the keys change the screen.
    admin::let_go_unseen(gui);
    if let Some(act) = gui.ui.hold_action() {
        gui.act(act);
        ctx.dirty = true;
    }
    gui.ui.dwell_tick();

    let wait = next_wait(gui);
    ctx.side.track(gui.servers.busy() || gui.torrent.busy.is_some() || stats::awaiting(gui) || ytdl::busy(gui));
    // Brisk only where a pass that finds nothing skips its draw
    // (`Ctx::gate`): a loop that draws every pass, waking every few
    // milliseconds for an answer, redrew the whole player a hundred times a
    // second, a second at a time, where a poll's pace drew ten.
    if !ctx.gate {
        return Ok(wait);
    }
    Ok(ctx.side.wait(ctx.asked.wait(wait)))
}

/// The loop's input half, for one event. A quit flushes the queue saver
/// before it answers [`Flow::Quit`]; the caller tears down.
fn input(gui: &mut Gui, ctx: &mut Ctx, event: TermEvent) -> Flow {
    match event {
        TermEvent::Key(key) if key.kind == KeyEventKind::Press => {
            gui.pressed();
            gui.ui.dismiss_tooltip();
            // The chrome's tooltips likewise keep away for the dwell.
            #[cfg(feature = "window")]
            {
                gui.chrome.key_at = Some(Instant::now());
            }
            gui.ui.caret_touch();
            if handle_key(gui, key) {
                // A quit by a key during a sync asks first; Ctrl+C stops at
                // the next save without asking (mp3-player-screen contract,
                // clause 57), as the way out's wait says on stderr.
                let ctrl_c = key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
                if !ctrl_c && device::ask_before_quit(gui) {
                    return Flow::Continue;
                }
                ctx.saver.flush(&gui.app);
                return Flow::Quit;
            }
            // The gate's yes: the terminal waits for the save in its loop.
            if device::quit_ready(gui) {
                ctx.saver.flush(&gui.app);
                return Flow::Quit;
            }
        }
        TermEvent::Mouse(mouse) => {
            if matches!(mouse.kind, MouseEventKind::Down(_)) {
                gui.pressed();
            }
            let at = Position { x: mouse.column, y: mouse.row };
            // Apple Terminal's release echo — the second click pair its
            // physical release sends after every click — is dropped whole,
            // its press and its release, before anything below reads it:
            // the Stats, Admin and MP3 Player pages, a grip, the surface.
            // A click that opened a sheet or a list stops there, wherever
            // the echo lands (the kit's `EchoFilter`; off in every other
            // terminal and in the window).
            if gui.ui.swallow_echo(mouse.kind, at) {
                return Flow::Continue;
            }
            // The App keeps the pointer too: the Now Playing band
            // lights under it, the TUI's way. Not through a guard (a
            // modal's frame, a lent picker's box): a click there goes no
            // further, and the band's light promises a seek. Last frame's
            // registry, the one the pointer is over.
            if matches!(gui.ui.hit(at), Some(Act::Guard)) {
                gui.app.pointer = None;
            } else {
                gui.app.note_pointer(at);
            }
            // A grip on the Admin log's lines, or a held arrow or dragged
            // thumb of its bar, lets go before anything reads it once the
            // log is gone, and a press while a grip stands means its
            // release was lost (a terminal that drops the Up when the
            // focus leaves mid-drag): the grip ends at the press's cell,
            // and the press goes on as any press. A held arrow or a
            // dragged thumb lost the same way lets go too, untold, as a
            // release would have.
            admin::let_go_unseen(gui);
            if matches!(mouse.kind, MouseEventKind::Down(_)) && gui.press_lets_go(at) {
                ctx.saver.flush(&gui.app);
                return Flow::Quit;
            }
            // A press-drag on a drag region (the Admin log's lines), and
            // a press on one of the GUI's own scroll bars (the Admin
            // log's), hold the pointer until the release: no page owner
            // takes an event meanwhile, so the hand passing over a page
            // lights nothing there, and the release comes back here to end
            // the grip, the repeat or the thumb's drag wherever it lands.
            let gripping = gui.ui.gripping() || gui.ui.holding_bar();
            // The Stats screen's page owns the pointer below the top
            // bar, on its own surface (stats-screen contract, clause
            // 5); the GUI's surface still follows the motion, so the
            // bar's own tabs light and dim as the pointer passes.
            if !gripping && stats::pointer(gui, mouse) {
                if matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)) {
                    gui.ui.motion(at);
                }
                return Flow::Continue;
            }
            // The Admin screen's hosted room takes the pointer inside
            // its area, and every event while its modal is up
            // (admin-screen contract, clause 18); the hallway, the
            // log and the bar answer on the GUI's surface below.
            if !gripping && admin::pointer(gui, mouse) {
                if matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)) {
                    gui.ui.motion(at);
                }
                return Flow::Continue;
            }
            // The MP3 Player screen's page takes the pointer inside its
            // area, and while it writes every event, the top bar's too
            // (mp3-player-screen contract, clauses 9 and 14); it moves the
            // GUI's own surface itself, since a write lights nothing there.
            if !gripping && device::pointer(gui, mouse) {
                return Flow::Continue;
            }
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if !gui.press_begins(at) {
                        return Flow::Continue;
                    }
                    if let Some(act) = gui.ui.hit(at)
                        && gui.act(act)
                    {
                        ctx.saver.flush(&gui.app);
                        return Flow::Quit;
                    }
                    // A scroll bar arms only where no click drawn over it
                    // took the press: the header's server menu's catcher,
                    // a modal's guard (the kit's rule), so the press that
                    // closes either never starts the list beneath it
                    // scrolling (admin-screen contract, clause 20).
                    gui.ui.arm_bars(at);
                    // A bar it armed on the Admin log lets go with the log.
                    admin::note_bar(gui, at);
                    // A press on a drag region takes it, unless a click
                    // drawn over the region (a menu's catcher) or a
                    // modal took the press.
                    if !gui.modal_open()
                        && let Some(act) = gui.ui.arm_region(at)
                        && gui.act(act)
                    {
                        ctx.saver.flush(&gui.app);
                        return Flow::Quit;
                    }
                }
                // A right click on a row is its sheet (entry point 1) —
                // never through a modal, which owns the pointer whole.
                MouseEventKind::Down(MouseButton::Right) => {
                    if !gui.modal_open()
                        && let Some(act) = gui.ui.hit_context(at)
                        && gui.act(act)
                    {
                        ctx.saver.flush(&gui.app);
                        return Flow::Quit;
                    }
                }
                // Some terminals report the held button's moves as
                // plain moves: a grip follows those too.
                MouseEventKind::Moved => {
                    gui.ui.motion(at);
                    if gui.ui.gripping()
                        && let Some(act) = gui.ui.drag_action(at)
                    {
                        gui.act(act);
                    }
                }
                MouseEventKind::Drag(_) => {
                    gui.ui.motion(at);
                    if gui.actions.drag.is_some() {
                        actions::drag_to(gui, at);
                    } else if let Some(act) = gui.ui.drag_action(at) {
                        gui.act(act);
                    }
                }
                MouseEventKind::Up(_) => {
                    if let Some(act) = gui.ui.release_at(at) {
                        gui.act(act);
                    }
                    // The capture is over: the control under the release
                    // lights now, not on the hand's next move.
                    gui.ui.motion(at);
                    actions::drop(gui);
                }
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    let delta = if mouse.kind == MouseEventKind::ScrollUp { -1 } else { 1 };
                    gui.wheel(at, delta);
                }
                _ => {}
            }
        }
        // A resized window changes the cell-to-pixel mapping the
        // cover encodes against — the card's, every album slot's, every
        // queue row's and the Discover strip's alike.
        TermEvent::Resize(..) => {
            gui.app.graphics.refresh();
            gui.albums.on_resize();
            gui.queue.on_resize();
            gui.actions.on_resize();
            gui.discover.on_resize();
            gui.ytdl.on_resize();
        }
        // A paste, whole: bracketed paste is on only while Add from
        // YouTube's link field or Add torrent's room wants one (the window
        // hands its clipboard over the same way, `Face::takes_paste`). It is
        // on where the mini player hides the field's window too, and what
        // comes is dropped: typed out, it would be the player's keys.
        TermEvent::Paste(text) => {
            gui.ui.dismiss_tooltip();
            gui.ui.caret_touch();
            if gui.hides_a_window() {
                return Flow::Continue;
            }
            if torrent::wants_paste(gui) {
                torrent::paste(gui, &text);
            } else {
                ytdl::paste(gui, &text);
            }
        }
        _ => {}
    }
    Flow::Continue
}

/// The terminal's loop: a frame, then input until the frame's wait runs
/// out — everything queued is drained before the next draw (the wizard's
/// collapse-moves lesson: pointer sweeps are one event per cell).
fn event_loop(
    terminal: &mut crate::kit::frames::PageTerminal,
    gui: &mut Gui,
    ctx: &mut Ctx,
    host: &mut TermHost,
) -> std::io::Result<()> {
    // A terminal pass with nothing new skips its draw (`Ctx::gate`).
    ctx.gate = true;
    loop {
        let wait = frame(terminal, gui, ctx, host)?;
        // The quit gate's yes, once the sync has saved (clause 57).
        if device::quit_ready(gui) {
            ctx.saver.flush(&gui.app);
            return Ok(());
        }
        let wait = if device::quit_waiting(gui) { wait.min(Duration::from_millis(100)) } else { wait };
        if !event::poll(wait)? {
            continue;
        }
        ctx.dirty = true;
        let mut inputs = vec![event::read()?];
        while event::poll(Duration::ZERO)? {
            inputs.push(event::read()?);
        }
        for event in inputs {
            if input(gui, ctx, event) == Flow::Quit {
                return Ok(());
            }
        }
    }
}

/// Whether the Visualizer tab is on screen and its picture moves. Not in the
/// mini player, which draws no screen: only a frame of the tab says that its
/// picture came to rest, so with the window shrunk over it a paused tab was
/// never still, and the loop kept thirty frames a second for a picture
/// nobody saw, as long as the window stayed small.
fn viz_moving(gui: &Gui) -> bool {
    !gui.device.mini && gui.app.drawing_audio()
}

/// How long the pass waits for input before the next one.
fn next_wait(gui: &Gui) -> Duration {
    // Effects this pass made after its dispatch go out at the top of the
    // next: the covers the wall's page and the queue panel's rows claimed
    // as the frame drew, a held control's step. They waited out the whole
    // wait for it, so a page turn's cover asks left up to a poll after its
    // frame (performance audit #82 follow-up). A cover is claimed once and
    // a refused claim sends nothing, so the pass after finds nothing
    // pending and waits as it would have.
    if !gui.pending.is_empty() {
        return Duration::ZERO;
    }
    // While covers are still upgrading to pixels, the next frame is
    // wanted promptly — idling out the full poll would stretch a page
    // turn's ~50 ms of encode work across a second of ticks. A blinking
    // caret wants its next frame ON the flip, not a poll tick after it.
    if gui.hot {
        HOT
    } else if viz_moving(gui) || vizwin::wants_frames(gui) {
        // The visualizer tab, moving: the TUI's thirty frames a second —
        // and the visualizer window's feed, at the same pace, while it
        // has anything to say (silence, once settled, is said once).
        Duration::from_millis(33)
    } else {
        gui.ui.caret_next_flip().map_or(POLL, |flip| flip.min(POLL))
    }
}

/// Whether the screen moves on its own, with nothing happening: covers
/// still upgrading to pixels, the visualizer tab settling, a caret due to
/// blink, a tooltip ripening, the frame after an overlay came or went.
/// Every pass draws while it does, as every pass did before frames could
/// be skipped.
///
/// The Admin and MP3 Player screens and the Discover room do per-frame
/// work inside their render (the server log's tail, the port watch, the
/// copies' poll beat), so while one is up every pass draws, as before. The
/// Peer recs room never: its clip's bar moves with the engine's reports,
/// which are news when they move it, what its frame tick changes owes the
/// next frame, and the pass that ends a tab step's debounce draws
/// ([`frame`]). A quit that waits for a sync's next save draws every pass:
/// its footer counts the seconds (mp3-player-screen contract, clause 57).
fn moving(gui: &mut Gui) -> bool {
    gui.hot
        || viz_moving(gui)
        || gui.ui.stale()
        || stats::stale(gui)
        || matches!(gui.screen, Screen::Admin | Screen::Device)
        || (gui.screen == Screen::Library && (gui.active == DISCOVER_NAV || keep_doors::window_open(gui)))
        || device::quit_waiting(gui)
}

impl Gui {
    /// A press of any button at `at`, before any page owner takes it: a
    /// grip whose release was lost (a terminal that drops the Up when the
    /// focus leaves mid-drag) ends at the press's cell, and a held arrow or
    /// a dragged thumb lost the same way lets go, untold, as a release
    /// would have. So does a queue row dragged by its grip (track-actions
    /// contract, clause 18): kept, the drag took the row along on the next
    /// press-drag over the panel. True when the grip's end quit.
    fn press_lets_go(&mut self, at: Position) -> bool {
        if self.ui.gripping()
            && let Some(act) = self.ui.release_at(at)
            && self.act(act)
        {
            return true;
        }
        if self.ui.holding_bar() {
            self.ui.release();
        }
        actions::drop(self);
        false
    }

    /// A left press at `at`, once no page took it, before its hit: the
    /// caret shows solid, the surface begins the press (false where it
    /// swallows a terminal's phantom re-click, which goes no further), and
    /// a press outside the open queue panel's columns hands the keys back
    /// from the queue (track-actions contract, clause 19).
    fn press_begins(&mut self, at: Position) -> bool {
        self.ui.caret_touch();
        if !self.ui.begin_press(at) {
            return false;
        }
        if self.app.focus == crate::tui::app::Focus::Queue
            && !actions::modal_open(self)
            && !(self.queue_open && at.x >= self.queue_panel_x())
        {
            self.app.focus = crate::tui::app::Focus::Browser;
            self.queue_view.stow();
        }
        true
    }

    /// What a press of `button` in cells does before its arm of [`input`],
    /// for a press the window's chrome took (src/gui/chrome.rs), which the
    /// input half never hears: everything [`input`] does there, in its
    /// order. False where the press goes no further. No act quits at this
    /// commit, so the grip's end cannot either.
    ///
    /// Of the page owners [`input`] asks before the GUI's surface, only the
    /// MP3 Player tab's ever takes a press on the cells the chrome claims:
    /// during a write it holds every press, the top bar's among them, and
    /// lights nothing (`device::pointer`). The chrome claims nothing while a
    /// write runs, but its claims are the last frame's: a press it took on
    /// them after a key began a write comes here, and stops where a press
    /// on the cells stops.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    fn page_preamble(&mut self, at: Position, button: MouseButton) -> bool {
        admin::let_go_unseen(self);
        let _ = self.press_lets_go(at);
        let gripping = self.ui.gripping() || self.ui.holding_bar();
        let press = event::MouseEvent { kind: MouseEventKind::Down(button), column: at.x, row: at.y, modifiers: KeyModifiers::NONE };
        gripping || !device::pointer(self, press)
    }

    /// What a left press in cells does before its hit, for one the chrome
    /// took ([`Gui::page_preamble`]): the press begins.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub(super) fn press_preamble(&mut self, at: Position) -> bool {
        self.page_preamble(at, MouseButton::Left) && self.press_begins(at)
    }

    /// What a right press in cells does before its hit, for one the chrome
    /// took ([`Gui::page_preamble`]). It begins nothing, as [`input`]'s
    /// right arm does not: the keys stay where they are.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub(super) fn context_preamble(&mut self, at: Position) -> bool {
        self.page_preamble(at, MouseButton::Right)
    }

    /// Where the queue panel begins, matched to `queue::draw`'s separator
    /// on the last drawn frame — the wheel's queue-vs-content split.
    pub(crate) fn queue_panel_x(&self) -> u16 {
        self.last_width.saturating_sub(34)
    }

    /// The viewport a list scrolls — the album wall's track list is
    /// whichever wall is on screen, the Albums room's or an artist's.
    fn list_mut(&mut self, list: List) -> &mut ListView {
        match list {
            List::Files => &mut self.files_view,
            List::Search => &mut self.search_view,
            List::Library => &mut self.library.view,
            List::AlbumTracks => &mut albums::wall(self).tracks,
            List::Playlists => &mut self.playlists.list,
            List::PlaylistTracks => &mut self.playlists.tracks,
            List::Queue => &mut self.queue_view,
            List::Sonic => &mut self.sonic.results,
            List::DjSheet => &mut self.dj.list,
            List::Discover => &mut self.discover.view,
            List::PeerRecs => peer_recs::list_mut(self),
            List::Info => &mut self.actions.info_view,
            List::Picker => &mut self.actions.pick_view,
        }
    }

    /// Seat a pane row for a forwarded verb: the App's tab and pane cursor
    /// go there, the keys come back to the browser (track-actions contract,
    /// clause 19), and the list reveals the row without lighting it — the
    /// pointer acted, so the keyboard's hand is down (the kit's list-cursor
    /// law); the reveal still scrolls a drill to its top.
    fn aim(&mut self, list: List, index: usize) {
        let Some(tab) = list.tab() else { return };
        self.app.tab = tab;
        self.app.focus = crate::tui::app::Focus::Browser;
        self.app.pane_for_mut(tab).state.select(Some(index));
        let view = self.list_mut(list);
        view.reveal = true;
        view.stow();
    }

    /// The viewport a list scrolls, to read.
    fn list_view(&self, list: List) -> &ListView {
        match list {
            List::Files => &self.files_view,
            List::Search => &self.search_view,
            List::Library => &self.library.view,
            List::AlbumTracks => &albums::wall_ref(self).tracks,
            List::Playlists => &self.playlists.list,
            List::PlaylistTracks => &self.playlists.tracks,
            List::Queue => &self.queue_view,
            List::Sonic => &self.sonic.results,
            List::DjSheet => &self.dj.list,
            List::Discover => &self.discover.view,
            List::PeerRecs => &self.peer_recs.list,
            List::Info => &self.actions.info_view,
            List::Picker => &self.actions.pick_view,
        }
    }

    /// A walking key on a pane list (the kit's list-cursor law): a stowed
    /// cursor is picked up where the pane rests it and nothing moves; a
    /// held one walks through the App's own action. A pane with no cursor
    /// at all forwards too, so the App seats one.
    fn walk(&mut self, list: List, action: Action) {
        self.seat(list);
        let resting =
            list.tab().is_some_and(|tab| self.app.pane_for(tab).state.selected().is_some());
        let view = self.list_mut(list);
        let stowed = !view.held;
        view.pick_up();
        if !stowed || !resting {
            self.forward(action);
        }
    }

    /// A row verb by key — Enter, `a`, `N`, `P`: it wants the cursor up
    /// (the kit's list-cursor law), so no key acts on a row nobody can see.
    fn row_verb(&mut self, list: List, action: Action) {
        self.seat(list);
        if !self.list_view(list).held {
            return;
        }
        if matches!(action, Action::Activate) {
            self.forward_capturing(action);
        } else {
            self.forward(action);
        }
    }

    /// A key for a pane list: the App's tab and focus go to that pane first
    /// (what `aim` does for a click), so the App's own key handling acts on
    /// the list in front of the user and not on the pane a room left behind.
    fn seat(&mut self, list: List) {
        if let Some(tab) = list.tab() {
            self.app.tab = tab;
        }
        self.app.focus = crate::tui::app::Focus::Browser;
    }

    /// The list on screen in the active room, when the kit's cursor law
    /// gates it through a [`ListView`]; the walls' cells and the rooms
    /// without rows answer None.
    fn room_list(&self) -> Option<List> {
        use crate::tui::worker::LibraryNode;
        match self.active {
            FILES_NAV => Some(List::Files),
            SEARCH_NAV => Some(List::Search),
            ALBUMS_NAV => {
                matches!(self.app.library_node(), LibraryNode::Album { .. }).then_some(List::AlbumTracks)
            }
            ARTISTS_NAV | GENRES_NAV | RECENT_NAV | RATED_NAV | LAST_PLAYED_NAV | MOST_PLAYED_NAV => {
                match self.app.library_node() {
                    LibraryNode::Album { .. } => Some(List::AlbumTracks),
                    LibraryNode::Artist(_) => None,
                    _ => Some(List::Library),
                }
            }
            PLAYLISTS_NAV => Some(if matches!(self.app.library_node(), LibraryNode::Playlist(_)) {
                List::PlaylistTracks
            } else {
                List::Playlists
            }),
            _ => None,
        }
    }

    /// The content column a Library room draws in this frame: the nav's
    /// right, the queue panel's left, the bar's top — and a row lower while
    /// a pick's banner stands over it. The wall's keys and clicks compute
    /// their grid from this same rect, so they agree with the drawing.
    fn room_rect(&self) -> Rect {
        let content = content_rect(self.last_width, self.last_height, self.queue_open, self.footer());
        if capture_banner(self).is_some() {
            Rect { y: content.y + 1, height: content.height.saturating_sub(1), ..content }
        } else {
            content
        }
    }

    /// A session (re)connected: the active room opens on the new server —
    /// its opener ran against the old one, or before any — and one the
    /// session has not yields to Files (library-shell clause 3). Under
    /// another screen it waits for the Library ([`Gui::settle_room`]).
    fn reopen_room(&mut self) {
        if self.screen != Screen::Library || !self.app.connected {
            return;
        }
        // Asked now, by whichever way out below.
        self.room_gen = Some(self.app.session_gen());
        // The mood Filters' draft was the old session's room's.
        self.moods.draft = None;
        // The Discover room asks the new server — or yields to Files when
        // the row went with the ping or the session is a peer's
        // (discovery-page clause 1).
        if self.active == DISCOVER_NAV {
            discover::reopen(self);
            return;
        }
        // The Peer recs room likewise: a fresh visit on the new session, or
        // Files when the row went (peer-recs contract §1.1).
        if self.active == PEER_RECS_NAV {
            peer_recs::reopen(self);
            return;
        }
        // Any other room whose row went with the session yields to Files as
        // well: a peer's four (library-rooms clauses 23 and 37), and the
        // sonic room, whose menu would stand over Files. Add YouTube yields
        // by itself, once what hangs over it is let go (`ytdl::poll`).
        if self.active != YOUTUBE_NAV && !nav::shown(self, self.active) {
            self.sonic.menu = None;
            self.act(Act::Nav(FILES_NAV));
            return;
        }
        if let Some(root) = library::root_of(self.active) {
            library::open(self, root);
        } else if self.active == ALBUMS_NAV {
            self.albums.wall = albums::WallState::default();
            let node = crate::tui::worker::LibraryNode::Albums(moods::asked(self, ALBUMS_NAV));
            let effects = self.app.open_library_node(node, true);
            self.pend(effects);
            // The Discover room's "Open on {server}": the album, once that
            // server's session answers (discovery-page clause 103). As any
            // other's comes up, it is waited for no longer.
            let waits = self.discover.open_on.take();
            if let Some((_, node)) = waits.filter(|(id, _)| config::same_server(id, &self.app.session.server_id)) {
                self.albums.wall.held = false;
                self.albums.wall.tracks.scroll = 0;
                self.albums.wall.tracks.stow();
                let effects = self.app.open_library_node(node, false);
                self.pend(effects);
            }
        } else if self.active == PLAYLISTS_NAV {
            let effects = self.app.open_library_node(crate::tui::worker::LibraryNode::Playlists, true);
            self.pend(effects);
        } else if self.active == SEARCH_NAV {
            search::arrive(self);
        }
    }

    /// The room asks the server it stands on, by whatever door the Library
    /// came back: where the session is not the one the room was asked under,
    /// it is opened anew. `Connected` finds no room under Stats or Now
    /// Playing, and what brings the Library back opens none. A session that
    /// came back to the same server opens none twice, for its number stands,
    /// but for a room whose list was still on its way as the last one ended:
    /// that has no number. True when the room was opened.
    fn settle_room(&mut self) -> bool {
        let stands = self.screen != Screen::Library || !self.app.connected;
        if stands || self.room_gen == Some(self.app.session_gen()) {
            return false;
        }
        self.reopen_room();
        true
    }

    /// Whether the screen keeps its tips line under the bar — the bar and
    /// the content sit one row higher while it does.
    fn footer(&self) -> bool {
        self.config.gui.key_hints
    }

    /// Whether `room` stands where the Settings rows would be.
    pub(crate) fn in_settings_room(&self, room: SettingsRoom) -> bool {
        // A Settings sub-room is the Library screen's: on the Now Playing
        // screen it is off screen and must not take the keys (the DJ
        // room's rule).
        self.screen == Screen::Library && self.active == SETTINGS_NAV && self.settings_room == Some(room)
    }

    /// Whether any modal owns the pointer — the sheet and its layers, the
    /// DJ's choosers, the sonic and playlist dialogs, the servers and
    /// torrent surfaces — or the quit's gate is up.
    fn modal_open(&self) -> bool {
        self.modal_but_the_gate() || device::quit_gate_open(self)
    }

    /// Whether something stands over the room's header line and takes the
    /// press from the words on it: a modal, the quit's gate among them, or
    /// the server menu. Such a word (Keep a copy's, the YouTube door's)
    /// stays drawn, at rest, so the line does not jump as these come and go.
    fn line_dead(&self) -> bool {
        self.modal_open() || self.servers.drop_open
    }

    /// Whether any modal but the quit's gate is up. The gate's guard is its
    /// own box's: what stands beside the box still takes its presses.
    fn modal_but_the_gate(&self) -> bool {
        actions::modal_open(self)
            || dj::modal_open(self)
            || sonic::modal_open(self)
            || discover::modal_open(self)
            || peer_recs::modal_open(self)
            || moods::is_open(self)
            || playlists::modal_open(self)
            || self.servers.modal_open()
            || self.torrent.modal_open()
            || ytdl::modal_open(self)
    }

    /// Whether a window of the GUI's is up on a screen where it hears the
    /// keys: [`Gui::modal_but_the_gate`], but Playlists', Sonic path's,
    /// Discover's own and Keep a copy's are the Library's, and Discover's own
    /// are its room's. One left standing where it is not drawn holds no key,
    /// and counted there it would leave Esc doing nothing.
    fn window_here(&self) -> bool {
        actions::modal_open(self)
            || dj::modal_open(self)
            || peer_recs::modal_open(self)
            || moods::is_open(self)
            || self.servers.modal_open()
            || self.torrent.modal_open()
            || ytdl::modal_open(self)
            || (self.screen == Screen::Library
                && (sonic::modal_open(self)
                    || playlists::modal_open(self)
                    || keep_doors::window_open(self)
                    || (self.active == DISCOVER_NAV && discover::modal_open(self))))
    }

    /// Whether a modal of the page or the room the screen hosts is up: the
    /// Stats page's, the Admin room's, the MP3 Player page's, each on its
    /// own screen.
    fn page_modal_up(&self) -> bool {
        match self.screen {
            Screen::Library | Screen::NowPlaying => false,
            Screen::Stats => stats::modal_up(self),
            Screen::Admin => admin::modal_up(&self.admin),
            Screen::Device => device::modal_up(self),
        }
    }

    /// Whether a window may open that nobody has just asked for (multi-server
    /// contract, clause 8): there is none up that hears the keys, no menu of
    /// the servers, no gate before the quit, no dialog of the page's and no
    /// picker lent to Now Playing; no write on the MP3 Player tab has the
    /// keys; and it would be drawn, as in the mini player it is not.
    fn free_for_a_window(&self) -> bool {
        !(self.window_here()
            || self.servers.drop_open
            || device::quit_gate_open(self)
            || self.page_modal_up()
            || self.lent_picker_up()
            || device::writing(self)
            || self.device.mini)
    }

    /// Whether one of Auto DJ's pickers is up on Now Playing, which borrows
    /// them: no window of the GUI's, and it has the keys.
    fn lent_picker_up(&self) -> bool {
        let panel = &self.app.dj_panel;
        self.screen == Screen::NowPlaying && (panel.sources.is_some() || panel.genres.is_some())
    }

    /// Whether a window is up, or a dialog of the page's, that the mini player
    /// does not draw. It waits for the room to be drawn in, and neither a key
    /// nor a paste goes to it unseen (mini-player contract, clause 9).
    fn hides_a_window(&self) -> bool {
        self.device.mini && (self.window_here() || self.page_modal_up() || self.lent_picker_up())
    }

    /// Whether the field with the keys has words in it: a window that opens
    /// by itself would take the next ones. The last frame's caret tells that a
    /// field has them, and not the mode, which can outlast the session whose
    /// rows were being narrowed. A field of the page's, on Admin and on the MP3
    /// Player tab, gives its place and not its words, and Now Playing's word
    /// field only the words.
    fn typing_words(&self) -> bool {
        if self.screen == Screen::NowPlaying {
            return self.app.dj_keyword.as_ref().is_some_and(|word| !word.is_empty());
        }
        if self.ui.caret_at().is_none() {
            return false;
        }
        match (self.screen, self.active) {
            (Screen::Library, SEARCH_NAV) => search::box_open(self) && !self.app.query.is_empty(),
            (Screen::Library, YOUTUBE_NAV) => !self.ytdl.draft.link.value().is_empty(),
            (Screen::Library, TORRENT_NAV) => !self.torrent.magnet.value().is_empty(),
            (Screen::Library, _) => {
                self.app.filtering && self.browse_room() && !self.app.pane_for(self.browse_tab()).filter.is_empty()
            }
            _ => true,
        }
    }

    /// Whether the screen's own has Esc before an armed pick: Now Playing's
    /// word field and the pickers lent to it, a modal of the page's, a field
    /// of an Admin room's, and the MP3 Player tab always, whose Esc is the
    /// page's (mp3-player-screen contract, clause 12). Not a row merely
    /// selected on Stats or in a room, nor the log's highlight: nothing is
    /// open there, and the pick goes first.
    fn page_has_esc(&self) -> bool {
        match self.screen {
            Screen::Library => false,
            Screen::NowPlaying => now::mode_up(self),
            Screen::Stats => self.page_modal_up(),
            Screen::Admin => self.page_modal_up() || admin::holds_keys(&self.admin),
            Screen::Device => true,
        }
    }

    /// Whether something stands above an armed pick and takes Esc first (one
    /// Esc, one layer): a window, the server menu, or the screen's own. Both
    /// places that let a pick go on Esc ask this, the Library's and the other
    /// screens', and no list of their own.
    fn esc_is_above(&self) -> bool {
        self.window_here() || self.servers.drop_open || self.page_has_esc()
    }

    /// Whether a modal is up that dims the whole window beneath it, strip
    /// and bar included (the Library's ruling 2; D-S3-3): every modal of the
    /// GUI's drawn this frame, on whichever screen it stands, but the quit's
    /// gate, which holds no more than its box, and the lists that hang from a control
    /// (Recently played, First song's, a tile's, the taste menus, a YouTube
    /// song's), which hang over the window at rest as the server menu and
    /// quick config do (Q-S3-3 b). Each family's helper keeps the gate its
    /// draw has, so a modal left standing where it is not drawn dims nothing.
    pub(super) fn dims_the_window(&self) -> bool {
        actions::modal_open(self)
            || dj::dims(self)
            || sonic::modal_open(self)
            || discover::dims(self)
            || peer_recs::dims(self)
            || moods::is_open(self)
            || playlists::modal_open(self)
            || self.servers.modal_open()
            || self.torrent.modal_open()
            || ytdl::dims(self)
    }

    /// What stands over the page that the screen hosts and egui draws, as
    /// each of the three hosts tells it before its pass
    /// (`studio::note_above`). The window dims for the GUI's own modals
    /// alone: counted in, a modal of the page's would lose the scrim that it
    /// lays itself.
    #[cfg(feature = "window")]
    fn above_the_page(&self) -> window::studio::Above {
        window::studio::Above { window_dims: self.dims_the_window(), dialog: self.modal_open() }
    }

    /// Which App tab the active browse room's pane rides — the bar's acts
    /// and keys seat it before forwarding (docs/ux-contracts/browser-top-bar.md).
    fn browse_tab(&self) -> Tab {
        if self.active == FILES_NAV { Tab::Files } else { Tab::Library }
    }

    /// Where Files stands: its path and how deep its trail runs. A drill, a
    /// climb and a trail drained at the top each move it; a press or a key
    /// that did nothing leaves it, so what follows a move asks this before
    /// and after.
    fn files_place(&self) -> (String, usize) {
        (self.app.path.clone(), self.app.files.trail.len())
    }

    /// Where the Library's drill stands, as [`Gui::files_place`] says it of
    /// Files: the node on screen and how deep the trail to it runs.
    fn library_place(&self) -> (crate::tui::worker::LibraryNode, usize) {
        (self.app.library_stack.here().clone(), self.app.library.trail.len())
    }

    /// Whether the active room wears the browse bar at all.
    fn browse_room(&self) -> bool {
        self.screen == Screen::Library && self.browse_room_active()
    }

    /// Whether the active room is one that wears the browse bar, on screen or
    /// under another tab.
    fn browse_room_active(&self) -> bool {
        matches!(
            self.active,
            FILES_NAV
                | ALBUMS_NAV
                | ARTISTS_NAV
                | GENRES_NAV
                | RECENT_NAV
                | RATED_NAV
                | PLAYLISTS_NAV
                | LAST_PLAYED_NAV
                | MOST_PLAYED_NAV
        )
    }

    /// The wheel scrolls the view under the pointer, never the selection
    /// (the kit's table law). The open queue outranks the rooms at its own
    /// columns; inside the content column every room answers for itself —
    /// and the match is exhaustive over [`NavId`], so a room cannot ship
    /// without deciding what its wheel does (the sonic room did exactly
    /// that, and swipes silently went nowhere).
    fn wheel(&mut self, at: Position, delta: i32) {
        self.ui.pointer = Some(at);
        // The quit's gate during a sync holds the wheel as it holds keys
        // and pastes (clause 57): nothing under it moves, an Auto DJ sheet,
        // the header dropdown or a room's list among them.
        if device::quit_gate_open(self) {
            return;
        }
        // The header dropdown is on top of everything while it is open.
        if self.servers.drop_open {
            servers::wheel_dropdown(self, delta);
            return;
        }
        // Open elsewhere's list over the track-actions sheet scrolls its
        // own links under the pointer (discovery-page clause 140).
        if self.actions.sheet.as_ref().is_some_and(|s| s.links) && keep::links_wheel(self, delta) {
            return;
        }
        // The DJ's layers scroll their own rows under the wheel, over
        // whatever screen they stand on: a sheet's list, a Recently played
        // list. (They are modals, and a modal otherwise swallows the wheel
        // below — which is how the old genre picker's never turned.)
        if dj::modal_open(self) {
            dj::wheel(self, delta);
            return;
        }
        // Song Info over the track-actions sheet scrolls its facts, and the
        // add-to-playlist picker its names, under the wheel wherever the
        // pointer is (Q-S3-7). Not while a name is typed, nor while the
        // names are out or refused: no view of them stands to clamp a step,
        // and they would open scrolled past their first.
        if self.actions.sheet.is_some() {
            if self.actions.info {
                self.act(Act::ScrollBy(List::Info, delta));
                return;
            }
            if self.actions.picker.as_ref().is_some_and(|p| p.naming.is_none())
                && self.app.playlist_names.listed().is_some()
            {
                self.act(Act::ScrollBy(List::Picker, delta));
                return;
            }
        }
        // The Quick Connect page's servers found.
        if servers::wheel_found(self, delta) {
            return;
        }
        // Add torrent's typed picker scrolls its suggestions under the
        // wheel, a modal like the DJ's layers.
        if self.torrent.picker.is_some() {
            torrent::wheel(self, delta);
            return;
        }
        // The Admin screen's log scrolls under the wheel; a wheel over the
        // hosted room reached the room through `admin::pointer`.
        if self.screen == Screen::Admin {
            if !self.modal_open() {
                admin::wheel(self, at, delta);
            }
            return;
        }
        // Keep a copy and the Copies list scroll their own under the wheel,
        // over whichever room.
        if self.screen == Screen::Library && keep_doors::window_open(self) {
            keep_doors::wheel(self, delta);
            return;
        }
        // The Discover room's modal and lists scroll their own rows under
        // the wheel (discovery-page clause 58).
        if self.screen == Screen::Library && self.active == DISCOVER_NAV && discover::modal_open(self) {
            discover::wheel(self, delta);
            return;
        }
        // The Peer recs room's taste-bar modals likewise.
        if self.screen == Screen::Library && self.active == PEER_RECS_NAV && peer_recs::modal_open(self) {
            peer_recs::wheel(self, delta);
            return;
        }
        // Add from YouTube's Choose a folder scrolls its own rows under
        // the wheel.
        if ytdl::wheels(self) {
            ytdl::wheel(self, delta);
            return;
        }
        // A modal owns the pointer whole; the Now Playing screen scrolls
        // nothing yet (its queue panel is not on screen), and the hosted
        // pages' wheels reached their pages through their pointers — the
        // Library's room and queue are hidden under every one of them.
        if self.modal_open()
            || matches!(self.screen, Screen::NowPlaying | Screen::Stats | Screen::Device)
        {
            return;
        }
        if self.queue_open && at.x >= self.queue_panel_x() {
            self.act(Act::ScrollBy(List::Queue, delta));
            return;
        }
        // The nav column never scrolls.
        if at.x < 17 {
            return;
        }
        match NAV[self.active] {
            NavId::Files => {
                self.act(Act::ScrollBy(List::Files, delta));
            }
            NavId::Albums => albums::wheel(self, delta),
            NavId::Search => {
                self.act(Act::ScrollBy(List::Search, delta));
            }
            NavId::Sonic => sonic::wheel(self, delta),
            NavId::Playlists => playlists::wheel(self, delta),
            // Settings scrolls nothing itself; its Manage-servers room's
            // list does. The Auto DJ room's sheets and lists scroll (its
            // rows never do); Add torrent's typed picker and Add from
            // YouTube's windows took the wheel above, and each of those
            // two rooms scrolls its list.
            NavId::Settings => {
                if self.in_settings_room(SettingsRoom::Servers) {
                    servers::wheel(self, delta)
                }
            }
            NavId::Dj => {
                dj::wheel(self, delta);
            }
            NavId::Torrent => torrent::wheel(self, delta),
            NavId::YouTube => ytdl::wheel_room(self, delta),
            NavId::Artists
            | NavId::Genres
            | NavId::Recent
            | NavId::Rated
            | NavId::LastPlayed
            | NavId::MostPlayed => library::wheel(self, delta),
            NavId::Discover => discover::wheel(self, delta),
            NavId::PeerRecs => peer_recs::wheel(self, delta),
        }
    }
}

/// `torrent` is the `--torrent` seam: a `.torrent` path or a magnet link
/// the player was opened WITH, the way the OS hands one to the app it
/// registered for them (docs/ux-contracts/add-torrent.md, entry point 2).
/// The App's book of saved servers follows the config: a peer the reconcile
/// just wrote, a token a sign-in just saved, a pairing code — the queue's
/// rows and the header name servers from it (contract clauses 20, 30).
pub(crate) fn refresh_book(gui: &mut Gui) {
    let credentials = config::load_credentials().unwrap_or_default();
    gui.app.servers = tui::known_servers(&gui.config, &credentials);
}

/// `instance` is the launcher's instance lock, when this run claimed one.
/// The terminal leaves it where it is, for main to drop on the way out as
/// it always has; the window takes it, because on macOS a Cmd-Q ends the
/// process inside AppKit once the window's `exiting` handler returns, and
/// nothing after `run` would run to remove the lock's sidecar.
pub fn run(
    server: Option<String>,
    token: Option<String>,
    torrent: Option<String>,
    bundled: Option<String>,
    control: Option<control::Face>,
    window: bool,
    instance: &mut Option<crate::instance::Instance>,
) -> i32 {
    // The language first — the wizard's rule, from the system locale — so
    // the ten locales the strings carry reach the screen.
    crate::setup::boot_language();
    // The window-mode spike leaves here, before anything below touches the
    // terminal (gui/window/): the same player, started the same way, in
    // a native window. The palette is pinned first, because the window is
    // not the terminal that launched it and nothing has resolved it yet.
    // Only a build with the `window` feature has one; without it main
    // passes false, and the terminal path below is the whole of `run`.
    #[cfg(not(feature = "window"))]
    let _ = (window, instance);
    #[cfg(feature = "window")]
    if window {
        // A window that cannot open on this desktop says so and leaves
        // before the player starts (window/mod.rs has the one case), with
        // the no-window code a launcher falls back to the terminal on.
        #[cfg(target_os = "linux")]
        if let Some(line) = window::x11_keyboard_missing() {
            eprintln!("{line}");
            return window::NO_WINDOW;
        }
        theme::pin_truecolor();
        // And the glyphs: the window draws with its own faces, so a plain
        // console behind it must not select the CP437 stand-ins.
        theme::pin_modern_glyphs();
        let (gui, channels) = start(server, token, torrent, bundled, control);
        return window::run(Box::new(GuiFace::new(gui, channels)), instance.take());
    }
    let (mut gui, channels) = start(server, token, torrent, bundled, control);
    // The terminal's mouse dialect: Apple Terminal's release echo is the
    // surface's to swallow. The window above never sets it.
    gui.ui.set_echo_dialect(crate::kit::apple_dialect());

    let _title = crate::tui::WindowTitle::claim("mStream Player");
    // The OSC 11 ground lease runs before ratatui takes the terminal — the
    // wizard's ordering, for the wizard's reasons.
    let claim = theme::acquire_ground();
    let ground_guard = GroundGuard;
    // Before the page is up, not after: the engine runs already, and what it
    // has to say of the sound card would stay on the page.
    crate::console::claim_terminal();
    // ratatui's init, with each frame written whole and shown at once —
    // a resize's clear never painted on its own (`kit::frames`).
    let mut terminal = crate::kit::frames::init();
    // After init, like the player: a terminal that answers the pixel probe
    // strangely makes its mess on the alternate screen, which restore
    // throws away.
    gui.app.graphics = crate::tui::graphics::Graphics::probe();
    let mouse_on = execute!(std::io::stdout(), EnableMouseCapture).is_ok();
    if let Some(seq) = claim {
        let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(seq));
    }
    set_pointer_shape(false, mouse_on);
    tui::install_panic_hook();

    let mut ctx = Ctx::new(&gui.app, channels);
    let outcome = event_loop(&mut terminal, &mut gui, &mut ctx, &mut TermHost { mouse_on });

    // Still on the alternate screen, where kitty keeps the pictures.
    crate::tui::graphics::release_all();
    if ctx.paste {
        let _ = execute!(std::io::stdout(), ratatui::crossterm::event::DisableBracketedPaste);
    }
    if mouse_on {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        let _ = execute!(std::io::stdout(), ratatui::crossterm::style::Print(POINTER_RESET));
    }
    ratatui::restore();
    crate::console::release_terminal();
    drop(ground_guard);
    finish(&mut gui, &ctx);

    match outcome {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mstream-player: {e}");
            1
        }
    }
}

/// The desktop's App, from a resolved Startup: this shell shows the Seeds
/// sheet, so the lists the file kept load by its rules — every row Stay
/// close kept (auto-dj decision 41). `Gui::new` says so again; it cannot
/// repair a load already made.
fn desktop_app(start: tui::Startup) -> App {
    tui::app_for(start, true)
}

/// The player's startup that owes nothing to a terminal, shared by the
/// terminal and the window: the config, the workers, the App and its
/// first effects, and the Gui around them.
fn start(
    server: Option<String>,
    token: Option<String>,
    torrent: Option<String>,
    bundled: Option<String>,
    control: Option<control::Face>,
) -> (Gui, Channels) {
    // The player's own tolerant load first — it may seed the bundled
    // server — then the GUI's read of what is on disk (the [gui] section,
    // and the save guard).
    let start = tui::startup(server, token, bundled);
    let (config, config_fault) = match config::load() {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(e)),
    };
    let (event_tx, event_rx) = std::sync::mpsc::channel();
    let (audio_tx, tap) = worker::spawn_audio(event_tx.clone());
    let api_tx = worker::spawn_api(event_tx.clone());
    // The control face, when the launcher asked for one: its listener
    // lives for the session (the handle stops it on the way out), and the
    // loop answers its requests each tick.
    let control = control.map(control::spawn);

    let mut app = desktop_app(start);
    app.tap = Some(tap);
    let pending = app.start();

    let mut gui = Gui::new(config, config_fault.is_none(), app);
    gui.config_fault = config_fault;
    gui.pending = pending;
    // The SD card transfer's worker is the GUI's, for the whole session
    // (mp3-player-screen contract, clause 55).
    device::start_transfer(&mut gui);
    if std::env::var("MSTREAM_GUI_DEMO").is_ok_and(|v| v == "1") {
        gui.demo = Some(demo_now());
    }
    if let Some(arg) = torrent {
        torrent::arrive(&mut gui, &arg);
    }
    (gui, Channels { event_rx, audio_tx, api_tx, event_tx, control })
}

/// What could not be saved goes to the bar. Of the sign-in to a server just
/// added it says so already, in words that the line has room for.
fn say_unsaved(gui: &mut Gui, unsaved: Option<String>) -> bool {
    let Some(words) = unsaved.filter(|_| !servers::says_unkept(gui)) else { return false };
    gui.note = Some((words, true));
    true
}

/// The player's teardown that owes nothing to a terminal, after whatever
/// showed it has let go.
fn finish(gui: &mut Gui, ctx: &Ctx) {
    // The MP3 Player tab's worker lets every port go — a board being read
    // is restarted — before the exit can end it (mp3-player-screen
    // contract, clause 11).
    device::quit(gui);
    // The visualizer window, if one is open, closes with the player.
    vizwin::close(gui);
    let _ = ctx.channels.audio_tx.send(AudioCmd::Shutdown);
    // The player prefs, the session and the last path persist the TUI's own
    // way; the GUI's bar choice rides its own section afterwards.
    if let Err(fault) = tui::remember(&gui.app) {
        eprintln!("warning: settings not saved, and the file left as it is — {fault}");
    }
    gui.save_now();
}

/// The GUI as the window's face (gui/window/face.rs): the Gui and the
/// loop's Ctx, with each of the host's asks answered by the call the host
/// made into the Gui by name before there was a trait.
#[cfg(feature = "window")]
pub(crate) struct GuiFace {
    gui: Gui,
    ctx: Ctx,
}

#[cfg(feature = "window")]
impl GuiFace {
    /// The Ctx is made before the window's event loop exists rather than
    /// just after it: nothing between the two touches the queue or the
    /// plays, so the saver's first signatures are the App as `start` left
    /// it either way, and its clocks start only the event loop's few
    /// milliseconds sooner.
    fn new(mut gui: Gui, channels: Channels) -> Self {
        let mut ctx = Ctx::new(&gui.app, channels);
        // A window pass with nothing new skips its draw too; the window
        // says when its surface needs one anyway (`Host::must_draw`).
        ctx.gate = true;
        // The window hands a paste over whole on every platform, and
        // reads its clipboard for Add from YouTube's `Paste` too.
        gui.ytdl.whole_pastes = true;
        gui.ytdl.clipboard = Some(window::clipboard_text);
        GuiFace { gui, ctx }
    }
}

#[cfg(feature = "window")]
impl window::face::Face for GuiFace {
    fn title(&self) -> &'static str {
        "mStream Player"
    }

    fn frame(
        &mut self,
        terminal: &mut window::WindowTerminal,
        host: &mut dyn Host,
    ) -> std::io::Result<Duration> {
        frame(terminal, &mut self.gui, &mut self.ctx, host)
    }

    /// Any input is news for the next pass, as in the terminal's loop.
    fn input(&mut self, event: TermEvent) -> Flow {
        self.ctx.dirty = true;
        let flow = input(&mut self.gui, &mut self.ctx, event);
        // The quit gate's yes in a window: it closes now, and its teardown
        // waits for the sync's next save (clause 57). [`input`] writes the
        // queue before every quit of its own and knows nothing of this one,
        // and the window takes any quit from here as written.
        if flow == Flow::Continue && device::quit_waiting(&self.gui) {
            self.ctx.saver.flush(&self.gui.app);
            return Flow::Quit;
        }
        flow
    }

    fn caret_at(&self) -> Option<Position> {
        self.gui.ui.caret_at()
    }

    /// Add from YouTube's room or Files window, or Add torrent's room,
    /// wants the clipboard whole, caret or not.
    fn takes_paste(&self) -> bool {
        ytdl::wants_paste(&self.gui) || torrent::wants_paste(&self.gui)
    }

    /// Under the open server menu too, which closes at the first key: typed, the
    /// letters would take it from under the press. (Auto DJ's genres take a press
    /// by their names, and note no rows.)
    fn lets_go(&self, at: (f32, f32)) -> bool {
        let gui = &self.gui;
        gui.servers.drop_open || gui.ui.narrowed().is_some_and(|rows| rows.holds(at))
    }

    /// A composition that changes is news for the next pass, as an input
    /// is. The window feeds no input for it (`App::feed_now` stops there),
    /// and a field whose caret is steady, egui's, leaves no frame stale: the
    /// gated pass skipped its draw, and the field showed the composition,
    /// and the input method floated past it, only once something else drew,
    /// up to a second later. A cells field's blinking caret drew sooner.
    fn set_composition(&mut self, text: &str) {
        self.ctx.dirty |= self.gui.ui.composition() != text;
        self.gui.ui.set_composition(text);
    }

    fn host_pictures(
        &mut self,
        host: std::sync::Arc<dyn crate::tui::graphics::PictureHost>,
        overlays: Box<dyn Fn(Rect) + 'static>,
    ) {
        self.gui.app.graphics = crate::tui::graphics::Graphics::hosted(host);
        self.gui.ui.watch_overlays(overlays);
    }

    /// The egui panel, for the pages that have an egui face. Set aside with
    /// `MSTREAM_WINDOW_CELLS=1`, which keeps every page in cells: the
    /// spike's way to put the two side by side (`panel::wanted`).
    fn host_panel(&mut self, panel: std::sync::Arc<window::panel::Panel>) {
        if window::panel::wanted() {
            self.gui.panel = Some(panel);
        }
    }

    /// The player's first effects — the connect among them — sent to their
    /// workers now, while the window and its renderer are still being
    /// built, rather than by the first frame as the terminal's loop sends
    /// them. The first frame can come seconds after the window opens (a
    /// slow GPU's pipeline build), and the input held until then is
    /// replayed right after it: sent by frame 1, the connect was still on
    /// the wire for every held key, and a key that needs the server (`/`
    /// opens the search's field only once connected) did nothing, so `/ab`
    /// typed into a blank window left an empty field. Sent here, the answer
    /// is in by frame 1 whenever the server answers faster than the window
    /// comes up; frame 1 applies it before the replay. A Save among them
    /// reloads the Gui's config copy, as `frame` does after its own
    /// dispatch.
    fn send_early(&mut self) {
        let gui = &mut self.gui;
        let saving = saves_config(&gui.pending);
        let ch = &self.ctx.channels;
        let unsaved = tui::dispatch(&gui.app, &mut gui.pending, &ch.audio_tx, &ch.api_tx, &ch.event_tx);
        say_unsaved(gui, unsaved);
        if saving && let Ok(fresh) = config::load() {
            gui.config = fresh;
            refresh_book(gui);
        }
    }

    fn copy(&mut self) -> bool {
        admin::copy_chord(&mut self.gui)
    }

    fn flush(&mut self) {
        self.ctx.saver.flush(&self.gui.app);
    }

    fn finish(&mut self) {
        finish(&mut self.gui, &self.ctx);
    }

    /// What the last frame registered at `at`: the chrome's item there
    /// where egui's chrome claims the cell, else the cells registry's.
    fn hit_debug(&self, at: Position) -> Option<String> {
        if let Some(act) = chrome::hit_debug(&self.gui, at) {
            return act.map(|act| format!("{act:?}"));
        }
        self.gui.ui.hit(at).map(|act| format!("{act:?}"))
    }

    fn drag_began(&self) -> bool {
        self.gui.actions.drag.is_some()
    }

    fn render_test(&mut self, frame: &mut Frame<'_>) {
        render(frame, &mut self.gui);
    }
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{Track, TrackMetadata};
    use crate::tui::worker::ApiCmd;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn test_gui() -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.demo = Some(demo_now());
        gui
    }

    /// "Saved office" stood until a room was picked on the left, over every
    /// playback error and every key's answer that came after it.
    #[test]
    fn the_newest_note_is_the_one_that_shows() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = test_gui();
        let says = |gui: &mut Gui, there: &str, not: &str| {
            let screen = draw(gui).join("\n");
            assert!(screen.contains(there) && !screen.contains(not), "{there:?}, and not {not:?}:\n{screen}");
        };
        let app = |text: &str, kind| Some(crate::tui::app::Message { text: text.into(), kind });
        gui.app.message = app("repeat: one", MessageKind::Info);
        draw(&mut gui);
        gui.note = Some(("Saved office".into(), false));
        says(&mut gui, "Saved office", "repeat: one");
        gui.app.message = app("no such song", MessageKind::Error);
        for _ in 0..2 {
            says(&mut gui, "no such song", "Saved office");
        }
        gui.note = Some(("Queue saved".into(), false));
        says(&mut gui, "Queue saved", "no such song");
        // With one of them gone the other has the line.
        gui.app.message = app("asking the attic", MessageKind::Info);
        says(&mut gui, "asking the attic", "Queue saved");
        gui.app.message = None;
        says(&mut gui, "Queue saved", "asking the attic");
        // Of one answer the shell's own words stand.
        (gui.app.message, gui.note) = (app("no answer", MessageKind::Error), Some(("reaching attic".into(), false)));
        says(&mut gui, "reaching attic", "no answer");
        gui.note = None;
        says(&mut gui, "no answer", "reaching attic");
        // Said twice, the shell's stood behind the App's the second time, for
        // they were the same words. A press is done with what it had covered.
        for time in ["once", "again"] {
            gui.pressed();
            gui.note = Some(("Queue saved".into(), false));
            says(&mut gui, "Queue saved", "no such song");
            gui.pressed();
            says(&mut gui, "Queue saved", "no such song");
            gui.app.message = app("no such song", MessageKind::Error);
            says(&mut gui, "no such song", "Queue saved");
            gui.app.message = app(&format!("said {time}"), MessageKind::Info);
            says(&mut gui, time, "Queue saved");
        }
    }

    /// A failure leads with one "! ", the shell's and the App's alike, in the
    /// bar and on Now Playing. No other news does: a landing would read as a
    /// warning. What is kept has no mark, for a note is told by its words when
    /// it is to go or to stay.
    #[test]
    fn a_failures_note_leads_with_its_mark_and_no_other_news_does() {
        let _en = crate::setup::tests::in_locale("en");
        let words = "no such song";
        for screen in [Screen::Library, Screen::NowPlaying] {
            let mut gui = test_gui();
            gui.act(Act::Screen(screen));
            let says = |gui: &mut Gui, fails: bool, what: &str| {
                let row = draw(gui).into_iter().find(|row| row.contains(words)).unwrap_or_else(|| panic!("{screen:?}, {what}: said"));
                assert_eq!(row.matches("! ").count(), usize::from(fails), "{screen:?}, {what}: {row:?}");
                assert_eq!(row.contains(&format!("! {words}")), fails, "{screen:?}, {what}: {row:?}");
            };
            for fails in [true, false] {
                (gui.app.message, gui.note) = (None, Some((words.into(), fails)));
                says(&mut gui, fails, "the shell's");
                assert_eq!(gui.note, Some((words.to_string(), fails)), "kept bare");
            }
            gui.note = None;
            for kind in [MessageKind::Error, MessageKind::Info, MessageKind::Busy, MessageKind::Success, MessageKind::Plain] {
                gui.app.message = Some(crate::tui::app::Message { text: words.into(), kind });
                says(&mut gui, kind == MessageKind::Error, &format!("{kind:?}"));
                assert_eq!(gui.app.message.as_ref().map(|m| m.text.as_str()), Some(words), "kept bare");
            }
        }
    }

    /// A held key's steps are written once they rest, not once a step; a
    /// reload, another flow's write, and Start/Stop write what is waiting
    /// first (performance audit #86).
    #[test]
    fn settings_are_written_once_they_rest_and_before_anything_rereads_them() {
        let scratch = crate::config::testing::Scratch::new("gui-prefs-rest");
        let mut gui = Gui::new(Config::default(), true, App::new(None, None, None));
        config::save(&gui.config).unwrap();
        let file = scratch.dir.join("config.toml");
        let on_disk = || config::load().unwrap().player.crossfade_seconds;
        let before = std::fs::read_to_string(&file).unwrap();

        for _ in 0..5 {
            gui.adjust_blend(1);
        }
        assert_eq!(gui.app.crossfade, 5.0, "each step lands at once");
        gui.save_rested();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "still moving: nothing written");
        gui.prefs_unsaved = gui.prefs_unsaved.map(|since| since - PREFS_REST);
        gui.save_rested();
        assert_eq!(on_disk(), 5.0, "rested: written, once");
        assert!(gui.prefs_unsaved.is_none());

        // Another flow's load-and-save writes the waiting change first.
        gui.adjust_blend(1);
        servers::update_config(&mut gui, |_| {});
        assert_eq!(on_disk(), 6.0);
        assert_eq!(gui.config.player.crossfade_seconds, 6.0, "the GUI's copy is the file's");

        // The GUI's own section is written at once.
        gui.set_key_hints(false);
        assert!(!config::load().unwrap().gui.key_hints);
        assert!(gui.prefs_unsaved.is_none());
        let _ = &scratch;
    }

    /// The engine moves what `[player.dj]` keeps of the seed lists by itself
    /// — Stay close's one song, a chosen first song, a new queue's ticked box
    /// — and the settings are saved soon whoever moved it (auto-dj decision
    /// 38). A Drift pick, which the file does not keep, writes nothing. Each
    /// look here comes at once after its change, so nothing rests long
    /// enough to be written (and this GUI writes no file at all).
    #[test]
    fn what_the_seed_lists_keep_is_saved_soon_however_it_moved() {
        use crate::tui::app::{SeedFrom, SeedKey, SeedList};
        let mut gui = browsing_gui();
        assert!(gui.app.dj_shows_seeds, "the GUI shows the Seeds sheet (decision 41)");
        let here = gui.app.origin();
        let key = |path: &str| SeedKey::new(&here, path);
        let song = |path: &str| track(path, path, 200.0);
        let now = crate::clock::Instant::now();
        gui.prefs_unsaved = None;
        gui.app.seeds.push_pick(key("a"), song("a"), SeedFrom::Pick, now);
        gui.save_rested();
        assert!(gui.prefs_unsaved.is_none(), "a Drift pick is not kept");
        gui.app.seeds.add_manual(SeedList::MoreLike, key("p"), song("p"), now);
        gui.save_rested();
        assert!(gui.prefs_unsaved.is_some(), "a pin is");
        gui.prefs_unsaved = None;
        gui.save_rested();
        assert!(gui.prefs_unsaved.is_none(), "unmoved, nothing to write");

        // Stay close: the engine's own admission.
        gui.app.set_seed_mode(crate::dj::SonicAnchor::Locked);
        gui.save_rested();
        gui.prefs_unsaved = None;
        assert!(gui.app.seeds.admit_anchor(key("x"), song("x"), now));
        gui.save_rested();
        assert!(gui.prefs_unsaved.is_some(), "Stay close's one song");
        gui.prefs_unsaved = None;

        // The ticked box at a play that replaces the queue: every row goes.
        gui.app.dj.clear_pins_on_queue_clear = true;
        gui.app.replace_queue(vec![song("q")]);
        gui.act(Act::BarPlay);
        assert!(gui.app.seeds.more_like.is_empty() && gui.app.seeds.less_like.is_empty());
        assert!(gui.prefs_unsaved.is_none(), "the play itself asks no save");
        gui.save_rested();
        assert!(gui.prefs_unsaved.is_some(), "the box's new queue");
    }

    /// The desktop's own startup loads the lists by this shell's rules:
    /// every row Stay close kept (auto-dj decision 41) — the flag set
    /// before the file is read, which `Gui::new` could not repair.
    #[test]
    fn the_desktop_start_loads_what_stay_close_kept() {
        let row = |path: &str, pinned: bool| crate::config::SeedPrefs {
            server: "http://host:3000".into(),
            path: path.into(),
            pinned,
            ..Default::default()
        };
        let mut prefs = crate::config::PlayerPrefs::default();
        prefs.dj.sonic_anchor = "locked".into();
        prefs.dj.more_like_pins = vec![row("p", true), row("b", false)];
        let app = desktop_app(tui::test_startup(prefs));
        assert!(app.dj_shows_seeds);
        assert!(app.seeds.frozen());
        let paths: Vec<&str> = app.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
        assert_eq!(paths, ["p", "b"]);
    }

    fn track(filepath: &str, title: &str, duration: f64) -> Track {
        Track {
            filepath: filepath.to_string(),
            metadata: TrackMetadata {
                title: Some(title.to_string()),
                duration: Some(duration),
                ..TrackMetadata::default()
            },
        }
    }

    fn rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        let area = *buffer.area();
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    fn draw(gui: &mut Gui) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        rows(&terminal)
    }

    /// The frame with its styles, for the tests that read colour.
    fn draw_buffer(gui: &mut Gui) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// A connected App with a listed Files pane, no server involved.
    fn browsing_gui() -> Gui {
        let mut gui = test_gui();
        gui.app.connected = true;
        gui.app.files.set(vec![
            Entry::Parent,
            Entry::Dir { label: "Ambient".into(), path: "music/Ambient".into() },
            Entry::Track { label: "Night Drive".into(), track: Box::new(track("music/a.mp3", "Night Drive", 252.0)) },
            Entry::Track { label: "Aurora".into(), track: Box::new(track("music/b.mp3", "Aurora", 228.0)) },
        ]);
        gui
    }

    #[test]
    fn a_path_clipped_at_its_front_counts_cells_and_keeps_whole_graphemes() {
        crate::kit::theme::pin_modern_terminal();
        assert_eq!(clip_lead("/srv/drop/log.zip", 40), "/srv/drop/log.zip");
        assert_eq!(clip_lead("/srv/drop/log.zip", 8), "…log.zip");
        // Two cells a glyph: the budget is cells, and a glyph that would
        // straddle the edge is left out whole.
        let wide = "~/ダウンロード/ログ.zip";
        assert_eq!(clip_lead(wide, 9), "…ログ.zip");
        assert_eq!(clip_lead(wide, 8), "…グ.zip");
        assert_eq!(crate::kit::width(&clip_lead(wide, 8)), 7);
    }

    #[test]
    fn the_files_browser_lists_what_the_app_holds() {
        let mut gui = browsing_gui();
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("Ambient"), "directories are rows");
        assert!(all.contains("Night Drive") && all.contains("4:12"), "tracks carry durations");
        assert!(all.contains(".."), "the way out is a row");
    }

    #[test]
    fn clicking_a_row_selects_it_and_activates_through_the_app() {
        let mut gui = browsing_gui();
        gui.act(Act::PaneRow(List::Files, 1, RowVerb::Open));
        // Activate on a directory asks the server for a listing — the
        // effect is queued for dispatch, and the pane goes loading with
        // its cursor cleared (the App's own open semantics): proof the
        // click went through the shared state machine, not around it.
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Api(_))),
            "the click became an API effect: {:?}",
            gui.pending
        );
        assert!(gui.app.files.loading, "the pane is waiting on the listing");
    }

    #[test]
    fn queueing_from_the_hover_control_uses_add_to_queue() {
        let mut gui = browsing_gui();
        gui.act(Act::PaneRow(List::Files, 2, RowVerb::Queue));
        assert_eq!(gui.app.queue.items.len(), 1, "the one track was queued");
        assert_eq!(gui.app.queue.items[0].filepath, "music/a.mp3");
    }

    #[test]
    fn the_hover_verbs_add_next_play_now_and_the_queue_rows_answer_clicks() {
        // Contract clause 32, GUI-side: the verbs beside [+], a click on a
        // queue row playing it, and its hover [x] removing it.
        let mut gui = browsing_gui();
        // Rows resolve against their server, so the session needs one.
        gui.app.session.server = "http://host:3000".into();
        gui.app.session.server_id = "http://host:3000".into();
        gui.act(Act::PaneRow(List::Files, 2, RowVerb::Queue));
        gui.act(Act::PaneRow(List::Files, 3, RowVerb::Queue));
        gui.act(Act::QueueRow(1));
        assert!(gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { url, .. }) if url.contains("b.mp3"))), "{:?}", gui.pending);
        assert_eq!(gui.app.queue.current, Some(1));
        gui.pending.clear();
        gui.app.status = crate::player::PlayerStatus { playing: true, source: "x".into(), ..Default::default() };

        gui.act(Act::PaneRow(List::Files, 2, RowVerb::Next));
        assert_eq!(gui.app.queue.items.len(), 3);
        assert_eq!(gui.app.queue.items[2].filepath, "music/a.mp3", "in right after the playing row");
        assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "add next never plays");

        gui.act(Act::PaneRow(List::Files, 3, RowVerb::Now));
        assert!(gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { url, .. }) if url.contains("b.mp3"))), "play now plays: {:?}", gui.pending);
        assert_eq!(gui.app.queue.current, Some(2));

        gui.act(Act::QueueRemove(0));
        assert_eq!(gui.app.queue.items.len(), 3);
        assert_eq!(gui.app.queue.current, Some(1), "current followed its track down");

        // The hover verbs are drawn, and named, over a hovered row.
        gui.queue_open = false;
        gui.ui.pointer = Some(Position { x: 30, y: 7 });
        let all = draw(&mut gui).join("\n");
        let hovered = all.lines().nth(7).unwrap_or("");
        assert!(hovered.contains("Night Drive"), "the hovered row is a track: {hovered}");
        assert!(hovered.contains("[+]"), "the queue-add: {hovered}");
        assert!(hovered.contains("[»]") || hovered.contains("[^]"), "add next: {hovered}");
        assert!(hovered.contains("[▸]") || hovered.contains("[>]"), "play now: {hovered}");

        // Under the hand a verb brightens like every text button, and its
        // neighbours stay dim — the one about to fire says so.
        let col = hovered.char_indices().position(|(i, _)| hovered[i..].starts_with("[+]")).unwrap() as u16;
        gui.ui.pointer = Some(Position { x: col + 1, y: 7 });
        let buf = draw_buffer(&mut gui);
        assert_eq!(buf[(col, 7)].fg, th().bright, "the hovered verb brightens");
        assert!(buf[(col, 7)].modifier.contains(Modifier::BOLD), "and takes weight");
        assert_ne!(buf[(col - 4, 7)].fg, th().bright, "the verb beside it stays dim");
    }

    #[test]
    fn the_mood_modal_has_its_own_tips_line_and_a_room_that_offers_it_names_o() {
        let _en = crate::setup::tests::in_locale("en");
        use crate::api::types::MoodFilter;
        use crate::tui::worker::{LibraryData, LibraryNode};
        let mut gui = test_gui();
        gui.app.connected = true;
        gui.set_key_hints(true);
        gui.act(Act::Nav(ARTISTS_NAV));
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Artists(MoodFilter::NONE),
            dest: Tab::Library,
            data: LibraryData::Artists(vec!["ALM".into()]),
        });
        gui.pend(effects);
        let rows = draw(&mut gui);
        let tail = format!("· {}", t!("gui.tips.mood_key"));
        assert!(!rows[29].contains(&tail), "no scores, no `o`: {:?}", rows[29]);
        gui.app.capabilities.mood_filters = true;
        let rows = draw(&mut gui);
        assert!(rows[29].trim_end().ends_with(&tail), "the resting line names `o`: {:?}", rows[29]);
        // While the filter's field takes the letters, `o` is one of them.
        gui.act(Act::BarFilter);
        assert!(!draw(&mut gui)[29].contains(&tail));
        gui.forward(Action::Cancel);
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        let rows = draw(&mut gui);
        assert_eq!(rows[29].trim(), t!("gui.tips.moods"), "the modal's own line while it is up");
    }

    #[test]
    fn keyboard_hints_are_off_by_default_and_the_settings_row_brings_them_back() {
        let _en = crate::setup::tests::in_locale("en");
        // This surface is the pointer's: no footer of keys and no key on a
        // tooltip until asked; the classic TUI is the keyboard's room.
        let mut gui = browsing_gui();
        let rows = draw(&mut gui);
        assert!(!rows[29].contains("q quit"), "no footer of keys — the bar's bottom row instead: {:?}", rows[29]);
        assert!(rows[29].contains('%'), "the volume rides the bar's bottom row: {:?}", rows[29]);
        assert!(gui.ui.tips.iter().all(|(_, t)| !t.contains(" — ")), "no key on a tooltip: {:?}", gui.ui.tips);
        assert!(gui.ui.tips.iter().any(|(_, t)| t == "/ filter"), "the filter's tip is its label alone: {:?}", gui.ui.tips);

        gui.act(Act::Nav(SETTINGS_NAV));
        let rows = draw(&mut gui);
        let y = rows.iter().position(|r| r.contains("Keyboard hints")).unwrap();
        assert!(rows[y].contains("[ ]"), "the switch reads off: {:?}", rows[y]);
        gui.act(Act::Row(ROW_HINTS));
        assert!(gui.config.gui.key_hints, "the row flips the setting");
        let rows = draw(&mut gui);
        assert!(!rows[y].contains("[ ]"), "and reads on: {:?}", rows[y]);
        assert!(rows[29].contains("q quit"), "the footer names the keys: {:?}", rows[29]);

        gui.act(Act::Nav(FILES_NAV));
        draw(&mut gui);
        assert!(gui.ui.tips.iter().any(|(_, t)| t == "/ filter — f"), "the filter's tip names its key: {:?}", gui.ui.tips);
    }

    #[test]
    fn the_queue_panel_shows_the_real_queue_headed_by_its_count() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        gui.act(Act::PaneRow(List::Files, 2, RowVerb::Queue));
        gui.act(Act::PaneRow(List::Files, 3, RowVerb::Queue));
        gui.app.queue.current = Some(1);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("2 tracks · 8:00"), "count and total time head the panel: {all}");
        assert!(all.contains("Aurora"), "queued titles are rows");
    }

    #[test]
    fn the_bar_reads_the_app_when_something_real_plays() {
        let mut gui = browsing_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.app.status.position = 63.0;
        gui.app.status.duration = 252.0;
        gui.app.status.paused = false;
        let now = gui.bar_now().unwrap();
        assert_eq!(now.title, "Night Drive");
        assert_eq!(now.elapsed, 63.0);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("1:03") && all.contains("4:12"), "real timestamps on the bar");
    }

    /// A search driven end to end through the real App: open the box, type,
    /// submit, and answer the wire with a two-class result set.
    fn searched_gui() -> Gui {
        use crate::api::types::{SearchGroup, SearchResults, SearchTrack};
        let mut gui = test_gui();
        gui.app.connected = true;
        gui.act(Act::Nav(SEARCH_NAV));
        assert!(gui.app.editing_query, "a fresh visit opens the query box");
        for c in "moon".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let results = SearchResults {
            artists: vec![SearchGroup { name: "Moon Parade".into(), album_art_file: None, ..Default::default() }],
            albums: Vec::new(),
            title: vec![SearchTrack {
                name: "Moonstruck".into(),
                filepath: "m/a.mp3".into(),
                metadata: TrackMetadata { duration: Some(224.0), ..TrackMetadata::default() },
                ..Default::default()
            }],
            files: Vec::new(),
            lyrics: Vec::new(),
        };
        let effects = gui
            .app
            .apply_event(Event::SearchResults { generation: gui.app.session_gen(), query: "moon".into(), results: Box::new(results) });
        gui.pend(effects);
        gui
    }

    #[test]
    fn search_flows_through_the_shared_app() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = searched_gui();
        assert_eq!(gui.app.query, "moon", "typed characters reached the App's box");
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Api(_))),
            "Submit rode out as the App's own search effect"
        );
        assert!(gui.app.search_hits.is_some(), "the reply landed in the shared cache");
        assert!(
            gui.app.search.entries.iter().any(|e| matches!(e, Entry::Search { .. })),
            "the class menu stands ready"
        );
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("moon"), "the card shows the query");
        for class in SEARCH_CLASSES {
            assert!(all.contains(&class_label(class)), "every chip is on screen");
        }
    }

    #[test]
    fn the_query_box_owns_the_letters_while_it_is_open() {
        let mut gui = test_gui();
        gui.app.connected = true;
        gui.act(Act::Nav(SEARCH_NAV));
        let quit = handle_key(&mut gui, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(!quit, "q is a letter here, not the quit key");
        assert_eq!(gui.app.query, "q");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!gui.app.editing_query, "Esc hands the keyboard back");
    }

    #[test]
    fn the_focused_field_draws_a_caret_that_blinks_on_the_kits_clock() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = test_gui();
        gui.app.connected = true;
        // A fresh visit to Search opens the query box; a key touches the
        // clock, so the caret stands solid right after the text.
        gui.act(Act::Nav(SEARCH_NAV));
        for c in "abc".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        // Drawn again where this thread stood still past the half second that
        // the frame was to show.
        let drawn_within = |gui: &mut Gui, left: u64, set: fn(&mut Gui)| loop {
            let from = Instant::now();
            set(gui);
            let rows = draw(gui);
            if from.elapsed() < Duration::from_millis(left) {
                break rows;
            }
        };
        let on = drawn_within(&mut gui, 500, |gui| gui.ui.caret_touch());
        let y = on.iter().position(|r| r.contains("abc▏"));
        assert!(y.is_some(), "the caret right after the text:\n{}", on.join("\n"));
        let y = y.unwrap();
        assert!(gui.ui.caret_next_flip().is_some(), "the loop times its next frame to the flip");
        // Half a second on: then the cell empties and the line stands still.
        let off = drawn_within(&mut gui, 450, |gui| gui.ui.caret_backdate(Duration::from_millis(550)));
        assert!(!off[y].contains('▏'), "{}", off[y]);
        assert_eq!(off[y], on[y].replace('▏', " "), "only the caret's cell changed");
        // Esc hands the keyboard back: no caret, and nothing to time.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        let gone = draw(&mut gui);
        assert!(!gone.iter().any(|r| r.contains('▏')));
        assert!(gui.ui.caret_next_flip().is_none());
    }

    /// Enter on a blank box asks nothing, so it hands no list to the arrows:
    /// it lit a row of the last search, as if that had just been asked.
    /// Enter on words picks the cursor up for the hits to come.
    #[test]
    fn a_blank_enter_in_search_lights_no_row_and_one_that_asked_does() {
        let press = |gui: &mut Gui, code: KeyCode| handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        let mut gui = searched_gui();
        assert!(gui.search_view.held, "the search asked: its hits came with the cursor up");
        press(&mut gui, KeyCode::Esc);
        assert!(!gui.search_view.held);
        press(&mut gui, KeyCode::Char('/'));
        for _ in "moon".chars() {
            press(&mut gui, KeyCode::Backspace);
        }
        press(&mut gui, KeyCode::Enter);
        assert!(!gui.app.editing_query && !gui.search_view.held, "nothing was asked");
        assert_eq!(gui.app.query, "moon", "and the box names the rows under it");
    }

    #[test]
    fn chips_filter_the_menu_and_clicks_still_land_on_the_pane() {
        let mut gui = searched_gui();
        // Turn Artists off: its menu row hides, and the first visible class
        // row's PANE index still reaches the right entry.
        gui.act(Act::Chip(0));
        assert!(!gui.classes_on[0]);
        let all = draw(&mut gui).join("\n");
        let titles_row = gui
            .app
            .search
            .entries
            .iter()
            .position(|e| matches!(e, Entry::Search { node: SearchNode::Class(SearchClass::Titles), .. }))
            .expect("the Titles class is in the menu");
        let _ = all;
        gui.act(Act::PaneRow(List::Search, titles_row, RowVerb::Open));
        assert!(
            gui.app
                .search
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Track { track, .. } if track.filepath == "m/a.mp3")),
            "drilling the class listed its tracks ({} entries)",
            gui.app.search.entries.len()
        );
    }

    /// The card's words on its `line` (0 is the title) as a screen shows them, from the first
    /// cell past the cover to the chevron's margin: the cell after a wide glyph is the glyph's
    /// second half and is skipped, as the window's text and the dump spell it, and the blanks
    /// after the words are trimmed.
    fn card_words(gui: &mut Gui, line: u16) -> String {
        let area = Rect { x: 0, y: 0, width: 100, height: 30 };
        let buffer = draw_buffer(gui);
        let cover = bar::cover_rect(area, false);
        let (left, y) = (cover.right() + 2, cover.y + line);
        let mut words = String::new();
        let mut covered = 0;
        for x in left..area.width - 4 {
            if covered > 0 {
                covered -= 1;
                continue;
            }
            let symbol = buffer[(x, y)].symbol();
            words.push_str(symbol);
            covered = crate::kit::grapheme_cells(symbol).saturating_sub(1);
        }
        words.trim_end().to_string()
    }

    /// The bar's now-playing lines keep every cell of their words, wide graphemes and all, and a
    /// title too long for the card is cut on a grapheme's edge with the clip mark. The Windows
    /// smoke's window showed `Heart ❤️Song` and `Flag 🇯🇵Track` in the bar where the queue showed
    /// them whole; the buffer the bar draws was never short (the window's backend lost the cell,
    /// VENDORED.md change 23), and this holds it so: thirty cells of words, each title exact.
    #[test]
    fn the_bar_keeps_the_space_after_a_wide_grapheme_and_cuts_between_graphemes() {
        crate::kit::theme::pin_modern_terminal();
        let night = "\u{591C}".repeat(20);
        let night_cut = format!("{}\u{2026}", "\u{591C}".repeat(14));
        let cases = [
            ("Heart \u{2764}\u{FE0F} Song", "Heart \u{2764}\u{FE0F} Song"),
            ("Flag \u{1F1EF}\u{1F1F5} Track", "Flag \u{1F1EF}\u{1F1F5} Track"),
            (
                "Family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} Tune",
                "Family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} Tune",
            ),
            (
                "\u{591C}\u{306E}\u{30C9}\u{30E9}\u{30A4}\u{30D6} Night Drive",
                "\u{591C}\u{306E}\u{30C9}\u{30E9}\u{30A4}\u{30D6} Night Drive",
            ),
            // Too long: the heart that would straddle the mark's cell is left out whole, and the
            // flag that fits before it is kept whole.
            (
                "abcdefghijklmnopqrstuvwxyz12\u{2764}\u{FE0F} and on",
                "abcdefghijklmnopqrstuvwxyz12\u{2026}",
            ),
            (
                "abcdefghijklmnopqrstuvwxyz1\u{1F1EF}\u{1F1F5} and on",
                "abcdefghijklmnopqrstuvwxyz1\u{1F1EF}\u{1F1F5}\u{2026}",
            ),
            (night.as_str(), night_cut.as_str()),
        ];
        for (title, shown) in cases {
            let mut gui = test_gui();
            gui.demo = Some(Now {
                title: title.to_string(),
                artist: "Emoji Artist \u{2764}\u{FE0F}".to_string(),
                year: Some(2026),
                spec: "MP3 \u{B7} 128 kbps \u{B7} 44.1 kHz".to_string(),
                ..demo_now()
            });
            let words = card_words(&mut gui, 0);
            assert_eq!(words, shown, "the bar's title for {title:?}");
            assert!(crate::kit::width(&words) <= 30, "{words:?} runs past the card's thirty cells");
            assert_eq!(card_words(&mut gui, 1), "Emoji Artist \u{2764}\u{FE0F} \u{B7} 2026");
            assert_eq!(card_words(&mut gui, 2), "MP3 \u{B7} 128 kbps \u{B7} 44.1 kHz");
        }
    }

    #[test]
    fn the_card_wears_the_cover_once_it_is_decoded() {
        let mut gui = browsing_gui();
        let mut playing = track("music/a.mp3", "Night Drive", 252.0);
        playing.metadata.album_art = Some("aa.jpeg".into());
        gui.app.now_playing = Some(playing);

        // Nothing fetched yet: the empty slot frame holds the cells.
        let rows = draw(&mut gui);
        // The card at the right edge: its cover is eight by four cells,
        // starting on the row under the seek line.
        let cover = bar::cover_rect(Rect { x: 0, y: 0, width: 100, height: 30 }, false);
        let slot_row: String = rows[cover.y as usize].chars().skip(cover.x as usize).take(cover.width as usize).collect();
        assert!(slot_row.contains('╭'), "the slot frame waits for the art: {slot_row:?}");

        // A real decode, so the art carries what both draw paths want; the
        // TestBackend has no pixel protocol, so the ▀-mosaic is the path.
        let png = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let art = crate::tui::art::decode(&bytes.into_inner()).unwrap();
        gui.app.art.insert("aa.jpeg".into(), Some(art));

        let rows = draw(&mut gui);
        let cover_row: String = rows[cover.y as usize].chars().skip(cover.x as usize).take(cover.width as usize).collect();
        assert!(!cover_row.contains('╭'), "the frame yields to the picture: {cover_row:?}");
        // A solid test image mosaics as full blocks; a busy one mixes ▀.
        assert!(
            cover_row.chars().all(|c| "█▀▄".contains(c)),
            "the mosaic holds the cells: {cover_row:?}"
        );
    }

    /// The loop's own Ctx, on channels nothing answers: what the frame
    /// half dispatches goes nowhere, which a test of its wait wants, and
    /// the input half needs nothing more (the Admin tests drive it).
    pub(super) fn quiet_ctx(gui: &Gui) -> Ctx {
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let (audio_tx, _) = std::sync::mpsc::channel();
        let (api_tx, _) = std::sync::mpsc::channel();
        Ctx::new(&gui.app, Channels { event_rx, audio_tx, api_tx, event_tx, control: None })
    }

    struct NoHost;
    impl Host for NoHost {
        fn pointer(&mut self, _hand: bool) {}
    }

    /// A TestBackend with the loop's error type: the frame half is generic
    /// over backends that fail as io does (the terminal's and the
    /// window's), and a TestBackend never fails at all.
    pub(super) struct IoTest(pub(super) TestBackend);

    impl ratatui::backend::Backend for IoTest {
        type Error = std::io::Error;

        fn draw<'a, I>(&mut self, content: I) -> std::io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
        {
            self.0.draw(content).map_err(|never| match never {})
        }
        fn hide_cursor(&mut self) -> std::io::Result<()> {
            self.0.hide_cursor().map_err(|never| match never {})
        }
        fn show_cursor(&mut self) -> std::io::Result<()> {
            self.0.show_cursor().map_err(|never| match never {})
        }
        fn get_cursor_position(&mut self) -> std::io::Result<Position> {
            self.0.get_cursor_position().map_err(|never| match never {})
        }
        fn set_cursor_position<P: Into<Position>>(&mut self, at: P) -> std::io::Result<()> {
            self.0.set_cursor_position(at).map_err(|never| match never {})
        }
        fn clear(&mut self) -> std::io::Result<()> {
            self.0.clear().map_err(|never| match never {})
        }
        fn clear_region(&mut self, kind: ratatui::backend::ClearType) -> std::io::Result<()> {
            self.0.clear_region(kind).map_err(|never| match never {})
        }
        fn size(&self) -> std::io::Result<ratatui::layout::Size> {
            self.0.size().map_err(|never| match never {})
        }
        fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
            self.0.window_size().map_err(|never| match never {})
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush().map_err(|never| match never {})
        }
    }

    /// One pass of the loop's frame half on a `w`×`h` test terminal: the
    /// draw, then the duties after it, a held arrow's next step among them.
    /// What it dispatches reaches channels nobody answers.
    pub(super) fn loop_frame(gui: &mut Gui, w: u16, h: u16) -> Duration {
        let mut ctx = quiet_ctx(gui);
        let mut terminal = Terminal::new(IoTest(TestBackend::new(w, h))).unwrap();
        frame(&mut terminal, gui, &mut ctx, &mut NoHost).unwrap()
    }

    /// A request out keeps a gated loop brisk for its answer (performance
    /// audit #86), since a pass that finds nothing skips its draw. A loop
    /// without the gate draws every pass, so it waits as it would have:
    /// brisk, a smoke counted 289 window frames in 12 s against 121, with
    /// the same 5 frames changing anything (before the window was gated).
    #[test]
    fn only_a_loop_that_skips_idle_draws_waits_briskly_for_an_answer() {
        for gate in [false, true] {
            let mut gui = test_gui();
            let mut ctx = quiet_ctx(&gui);
            ctx.gate = gate;
            let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
            frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
            gui.pend(vec![gui.app.ask_folder("lib".into())]);
            let wait = frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
            if gate {
                assert!(wait <= crate::kit::pace::BRISK, "the terminal: brisk, not {wait:?}");
            } else {
                assert_eq!(wait, next_wait(&gui), "the window: its own wait");
                assert!(wait > crate::kit::pace::BRISK, "and not a brisk one: {wait:?}");
            }
        }
    }

    /// A gated pass with nothing new skips its draw unless its host says
    /// the surface needs one (a window cleared or owed a present, a cover
    /// decoded): then it draws, though nothing in the player changed.
    #[test]
    fn a_gated_pass_draws_when_its_host_must_have_a_frame() {
        struct MustHost;
        impl Host for MustHost {
            fn pointer(&mut self, _hand: bool) {}
            fn must_draw(&self) -> bool {
                true
            }
        }
        let mut gui = test_gui();
        let mut ctx = quiet_ctx(&gui);
        ctx.gate = true;
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        let first = ctx.drawn;
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert_eq!(ctx.drawn, first, "nothing new: the pass skipped its draw");
        frame(&mut terminal, &mut gui, &mut ctx, &mut MustHost).unwrap();
        assert!(ctx.drawn > first, "the host needed a frame: drawn");
    }

    /// A card sync's report is news to a gated pass on any screen: the top
    /// bar's MP3 Player tab and the mini player wear its percentage
    /// (mp3-player-screen contract, clauses 16 and 55). The transfer
    /// worker's reports are folded after the draw, so the pass after draws.
    /// And a quit that waits for the sync's save draws every pass: its
    /// footer counts the seconds (clause 57).
    #[test]
    fn a_card_syncs_report_is_news_to_a_gated_pass_and_a_waiting_quit_keeps_drawing() {
        let mut gui = test_gui();
        let (host, _inbox, tell) = device::TransferHost::quiet();
        gui.device.transfer = Some(host);
        let mut ctx = quiet_ctx(&gui);
        ctx.gate = true;
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        let first = ctx.drawn;
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert_eq!(ctx.drawn, first, "nothing new: the pass skipped its draw");
        tell.send(crate::device::worker::Event::Idle).unwrap();
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert!(ctx.dirty, "the report was folded after the draw: news for the next pass");
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert!(ctx.drawn > first, "and the next pass drew it");

        let rested = ctx.drawn;
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert_eq!(ctx.drawn, rested, "nothing new again");
        gui.device.quit_since = Some(Instant::now());
        frame(&mut terminal, &mut gui, &mut ctx, &mut NoHost).unwrap();
        assert!(ctx.drawn > rested, "a quit waiting for the save: every pass draws");
    }

    /// The window's face gates its passes as the terminal's loop does, and
    /// any input it is handed is news for the next one.
    #[cfg(feature = "window")]
    #[test]
    fn the_window_face_is_gated_and_an_input_is_news() {
        use crate::gui::window::face::Face;
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let (audio_tx, _) = std::sync::mpsc::channel();
        let (api_tx, _) = std::sync::mpsc::channel();
        let mut face =
            GuiFace::new(test_gui(), Channels { event_rx, audio_tx, api_tx, event_tx, control: None });
        assert!(face.ctx.gate);
        face.ctx.dirty = false;
        face.input(TermEvent::Resize(100, 30));
        assert!(face.ctx.dirty);
    }

    /// The input method's composition is news for the window face's next
    /// pass when it changes, as an input is, and the pass draws it. The
    /// window hands it over with no input, and a field with a steady caret,
    /// egui's, leaves no frame stale: the gated pass skipped its draw, and
    /// the open filter showed what was typed alone, the input method's
    /// candidates where the caret had stood, until something else drew, up
    /// to a second later. The same composition again is no news.
    #[cfg(feature = "window")]
    #[test]
    fn a_composition_that_changes_is_news_for_the_window_faces_next_pass() {
        use crate::gui::window::face::Face;
        let gui = test_gui();
        let ctx = quiet_ctx(&gui);
        let mut face = GuiFace { gui, ctx };
        face.ctx.gate = true;
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        let mut drew = |face: &mut GuiFace| {
            let before = face.ctx.drawn;
            frame(&mut terminal, &mut face.gui, &mut face.ctx, &mut NoHost).unwrap();
            face.ctx.drawn > before
        };
        assert!(drew(&mut face), "the first pass draws");
        assert!(!drew(&mut face), "nothing new: the pass skipped its draw");
        face.set_composition("\u{306b}\u{307b}");
        assert!(drew(&mut face), "a composition: the next pass draws");
        assert!(!drew(&mut face), "and the one after has nothing new");
        face.set_composition("\u{306b}\u{307b}");
        assert!(!drew(&mut face), "the same composition: no news");
        face.set_composition("");
        assert!(drew(&mut face), "the composition gone: the next pass draws");
    }

    /// Letters still being composed were typed before every press, and in a
    /// filter they moved the rows from under it: in Korean, whose last syllable is
    /// composed until the next one is begun, a press on the playlist found opened
    /// the one that came to stand there. A press on a row that they narrow lets
    /// them go, its verbs among it; any other press types them first. So in every
    /// room with a filter, drawn in cells.
    #[cfg(feature = "window")]
    #[test]
    fn a_press_on_a_row_they_narrow_lets_go_of_letters_still_composed() {
        use crate::gui::window::face::Face;
        use crate::kit::middle_of;
        let _en = crate::setup::tests::in_locale("en");
        let playlists = || {
            let mut gui = test_gui();
            gui.app.connected = true;
            gui.act(Act::Nav(PLAYLISTS_NAV));
            let name = |name: &str| Entry::Node { label: name.into(), node: crate::tui::worker::LibraryNode::Playlist(name.into()) };
            gui.app.library.set(vec![Entry::Parent, name("Road trip"), name("Sunday morning")]);
            gui
        };
        for (what, gui, row) in [
            ("Files", browsing_gui(), Act::PaneRow(List::Files, 2, RowVerb::Open)),
            ("the playlists", playlists(), Act::PlRow(2)),
        ] {
            let ctx = quiet_ctx(&gui);
            let mut face = GuiFace { gui, ctx };
            draw(&mut face.gui);
            let of = |gui: &Gui, act: &Act| {
                let rect = gui.ui.clicks.iter().find(|(_, had)| had == act).map(|(rect, _)| *rect);
                rect.unwrap_or_else(|| panic!("{what}: {act:?} is drawn"))
            };
            let (at, nav) = (of(&face.gui, &row), of(&face.gui, &Act::Nav(SEARCH_NAV)));
            assert!(!face.lets_go(middle_of(at.as_position())), "{what}: no field narrows them");
            handle_key(&mut face.gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
            draw(&mut face.gui);
            let at = of(&face.gui, &row);
            let ends = [at.as_position(), Position { x: at.right() - 1, y: at.y }];
            assert!(ends.iter().all(|at| face.lets_go(middle_of(*at))), "{what}: a row, and where its verbs stand");
            let caret = face.caret_at().expect("the filter's caret");
            for (elsewhere, at) in [("the field", caret), ("the nav", nav.as_position()), ("under the rows", Position { x: at.x, y: 24 })] {
                assert!(!face.lets_go(middle_of(at)), "{what}: {elsewhere}");
            }
            // The menu closes at the first letter typed.
            face.gui.servers.drop_open = true;
            assert!(face.lets_go(middle_of(nav.as_position())), "{what}: with the server menu open");
        }
        // Search's box asks the server: what it found stands until the answer.
        let mut gui = searched_gui();
        gui.app.editing_query = true;
        draw(&mut gui);
        assert_eq!((gui.ui.caret_at().is_some(), gui.ui.narrowed()), (true, None));
    }

    /// The GUI as the window's face answers the host's reads from the Gui
    /// itself: the title the window had before there was a face, the caret
    /// the last frame noted, the composition its field draws, and for the
    /// fidelity dump the Gui's own render, cell for cell.
    #[cfg(feature = "window")]
    #[test]
    fn gui_face_mirrors_the_guis_caret_and_title() {
        use crate::gui::window::face::Face;
        let gui = test_gui();
        let ctx = quiet_ctx(&gui);
        let mut face = GuiFace { gui, ctx };
        assert_eq!(face.title(), "mStream Player");
        assert_eq!(face.caret_at(), None);
        face.gui.ui.note_caret(Position { x: 12, y: 3 });
        assert_eq!(face.caret_at(), Some(Position { x: 12, y: 3 }));
        face.set_composition("か");
        assert_eq!(face.gui.ui.composition(), "か");
        assert!(!face.drag_began());

        let mut by_face = Terminal::new(TestBackend::new(100, 30)).unwrap();
        by_face.draw(|frame| face.render_test(frame)).unwrap();
        let mut by_gui = Terminal::new(TestBackend::new(100, 30)).unwrap();
        by_gui.draw(|frame| render(frame, &mut test_gui())).unwrap();
        assert_eq!(rows(&by_face), rows(&by_gui));
    }

    /// A modal opened over a cover: the cover drew that frame by last
    /// frame's footprints — a picture, over the modal, in a window or a
    /// pixel terminal — so the frame half asks for the next one at the hot
    /// pace, which draws it as text under the modal, rather than leaving
    /// the picture on top for a whole idle poll. Then it settles.
    #[test]
    fn a_modal_opened_over_a_cover_brings_the_next_frame_forward() {
        use ratatui_image::picker::ProtocolType;
        let mut gui = browsing_gui();
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        let mut playing = track("music/a.mp3", "Night Drive", 252.0);
        playing.metadata.album_art = Some("aa.jpeg".into());
        gui.app.now_playing = Some(playing);
        let png = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let art = crate::tui::art::decode(&bytes.into_inner()).unwrap();
        gui.app.art.insert("aa.jpeg".into(), Some(art));
        let mut ctx = quiet_ctx(&gui);
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        let mut wait = |gui: &mut Gui| frame(&mut terminal, gui, &mut ctx, &mut NoHost).unwrap();
        // Settled: whatever the first frames owed (a cover's upgrade to
        // pixels runs hot too), the page at rest waits longer than that.
        assert!((0..20).any(|_| wait(&mut gui) > HOT), "the page settles");

        // The track-actions sheet, a modal over the page and the card.
        gui.act(Act::More(Tab::Files, 2));
        assert_eq!(wait(&mut gui), HOT, "the frame the modal opens on asks for the next at once");
        assert!(wait(&mut gui) > HOT, "and the next, the same footprints again, does not");

        // Closing it is a move of the footprints too.
        gui.act(Act::SheetClose);
        assert_eq!(wait(&mut gui), HOT, "the frame the modal closes on");
        assert!(wait(&mut gui) > HOT);
    }

    /// A mouse event through the loop's input half, as the player takes it.
    fn pointer_at(gui: &mut Gui, kind: MouseEventKind, x: u16, y: u16) {
        let event = ratatui::crossterm::event::MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE };
        let mut ctx = quiet_ctx(gui);
        input(gui, &mut ctx, TermEvent::Mouse(event));
    }

    fn press_at(gui: &mut Gui, x: u16, y: u16) {
        pointer_at(gui, MouseEventKind::Down(MouseButton::Left), x, y);
    }

    fn release_at(gui: &mut Gui, x: u16, y: u16) {
        pointer_at(gui, MouseEventKind::Up(MouseButton::Left), x, y);
    }

    /// The rows of the ▲ and the ▼ of the bar standing in column `x`.
    fn bar_ends(buf: &ratatui::buffer::Buffer, x: u16) -> (u16, u16) {
        let rows = buf.area.top()..buf.area.bottom();
        let up = rows.clone().find(|&y| buf[(x, y)].symbol() == "▲").expect("the bar's ▲");
        let down = rows.filter(|&y| y > up).find(|&y| buf[(x, y)].symbol() == "▼").expect("the bar's ▼");
        (up, down)
    }

    /// Past the pause before a held arrow's first repeat.
    fn past_the_hold_delay() {
        std::thread::sleep(crate::kit::ARROW_DELAY + Duration::from_millis(30));
    }

    /// The Files room on a session, sixty tracks long, with the queue
    /// panel closed: its list's bar stands alone, at the content's right.
    fn long_files_gui() -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(Some("http://host:3000".into()), None, None));
        gui.app.connected = true;
        gui.app.session.server = "http://host:3000".into();
        gui.app.session.server_id = "http://host:3000".into();
        gui.queue_open = false;
        gui.act(Act::Nav(FILES_NAV));
        let tracks = (0..60).map(|i| Entry::Track {
            label: format!("Track {i:02}"),
            track: Box::new(track(&format!("music/{i:02}.flac"), &format!("Track {i:02}"), 200.0)),
        });
        gui.app.files.set(tracks.collect());
        gui.pending.clear();
        gui
    }

    /// The track-actions sheet's backdrop is a click registered over the
    /// whole frame after the list's bar: the press there closes the sheet
    /// and nothing else (the kit's rule) — no step, no held arrow, no
    /// jump, no thumb — and with the sheet gone the bar answers again.
    #[test]
    fn a_press_on_a_lists_bar_under_the_track_actions_sheet_only_closes_the_sheet() {
        let mut gui = long_files_gui();
        let buf = draw_buffer(&mut gui);
        let x = (0..buf.area.width)
            .find(|&x| {
                (0..buf.area.height - 1)
                    .any(|y| buf[(x, y)].symbol() == "▲" && matches!(buf[(x, y + 1)].symbol(), "█" | "│"))
            })
            .expect("the list's bar");
        let (up, down) = bar_ends(&buf, x);
        let track = (up + down) / 2;
        gui.files_view.scroll = 10;

        // ▲ under the sheet: the backdrop closes it, and the arrow beneath
        // neither steps nor holds.
        gui.act(Act::More(Tab::Files, 0));
        draw_buffer(&mut gui);
        assert_eq!(gui.ui.hit(Position::new(x, up)), Some(Act::SheetClose), "the bar stands under the backdrop");
        press_at(&mut gui, x, up);
        assert!(!actions::modal_open(&gui), "the press closed the sheet");
        assert!(!gui.ui.holding_bar(), "and held no arrow");
        past_the_hold_delay();
        assert!(gui.ui.hold_action().is_none(), "so nothing repeats");
        release_at(&mut gui, x, up);
        assert_eq!(gui.files_view.scroll, 10, "nothing stepped");

        // The track under the sheet: no jump, and no thumb follows the hand.
        gui.act(Act::More(Tab::Files, 0));
        draw_buffer(&mut gui);
        press_at(&mut gui, x, track);
        assert!(!actions::modal_open(&gui));
        pointer_at(&mut gui, MouseEventKind::Drag(MouseButton::Left), x, down - 1);
        release_at(&mut gui, x, down - 1);
        assert_eq!(gui.files_view.scroll, 10, "the view never moved");

        // The sheet gone, ▲ steps and repeats, and the track jumps and
        // drags the thumb.
        draw_buffer(&mut gui);
        press_at(&mut gui, x, up);
        assert_eq!(gui.files_view.scroll, 9);
        assert!(gui.ui.holding_bar());
        past_the_hold_delay();
        let repeat = gui.ui.hold_action().expect("the repeat");
        gui.act(repeat);
        assert_eq!(gui.files_view.scroll, 8);
        release_at(&mut gui, x, up);
        draw_buffer(&mut gui);
        press_at(&mut gui, x, up + 1);
        assert_eq!(gui.files_view.scroll, 0, "the track's first cell is the top");
        pointer_at(&mut gui, MouseEventKind::Drag(MouseButton::Left), x, down - 1);
        assert!(gui.files_view.scroll > 10, "the thumb rode the hand down");
        release_at(&mut gui, x, down - 1);
    }

    /// The add-server form's guard covers the whole frame, the queue
    /// panel's bar among it: the guard swallows the press (the form stays
    /// up) and the bar beneath arms nothing; with the form gone it does.
    #[test]
    fn a_press_on_the_queues_bar_under_the_add_server_form_arms_nothing_beneath_it() {
        use crate::tui::app::{Origin, Queued};
        let mut gui = long_files_gui();
        gui.app.files.set(Vec::new());
        gui.queue_open = true;
        gui.app.queue.items = (0..20)
            .map(|i| Queued {
                origin: Origin { server: "http://host:3000".into(), peer: None },
                dj: None,
                track: track(&format!("q/{i:02}.flac"), &format!("Queued {i:02}"), 200.0),
            })
            .collect();
        let buf = draw_buffer(&mut gui);
        let x = buf.area.width - 1;
        let (up, down) = bar_ends(&buf, x);
        let track = (up + down) / 2;
        gui.queue_view.scroll = 5;

        // ▲ under the form: its guard has the press, nothing beneath holds.
        servers::open_add(&mut gui);
        draw_buffer(&mut gui);
        assert_eq!(gui.ui.hit(Position::new(x, up)), Some(Act::Guard), "the bar stands under the form's guard");
        press_at(&mut gui, x, up);
        assert!(gui.servers.modal_open(), "the guard swallowed the press");
        assert!(!gui.ui.holding_bar(), "and the arrow beneath held nothing");
        past_the_hold_delay();
        assert!(gui.ui.hold_action().is_none());
        release_at(&mut gui, x, up);

        // The track under the form: no jump, no thumb.
        draw_buffer(&mut gui);
        press_at(&mut gui, x, track);
        pointer_at(&mut gui, MouseEventKind::Drag(MouseButton::Left), x, down - 1);
        release_at(&mut gui, x, down - 1);
        assert_eq!(gui.queue_view.scroll, 5, "the queue never moved");

        // The form gone, ▼ steps and repeats.
        gui.act(Act::FormCancel);
        draw_buffer(&mut gui);
        press_at(&mut gui, x, down);
        assert_eq!(gui.queue_view.scroll, 6);
        assert!(gui.ui.holding_bar());
        past_the_hold_delay();
        let repeat = gui.ui.hold_action().expect("the repeat");
        gui.act(repeat);
        assert_eq!(gui.queue_view.scroll, 7);
        release_at(&mut gui, x, down);
    }

    #[test]
    fn auto_dj_holds_the_edge_and_the_transport_is_one_group_with_a_gold_play() {
        // The "Player bar options" canvas, I: auto-dj framed at the left
        // edge; then one centred group of frames — repeat, prev, play, next,
        // shuffle — play in the thick frame in gold, prev and next bold in
        // the rounded one, the toggles in their state colours. The card
        // wears no verb: a right click is its sheet.
        let mut gui = browsing_gui();
        let buf = draw_buffer(&mut gui);
        let area = *buf.area();
        let y = bar::top(area, false) + 2; // the controls' middle row
        let line = rows_of(&buf, y);
        let at = |needle: &str| line.char_indices().position(|(i, _)| line[i..].starts_with(needle)).map(|p| p as u16);
        let (dj, repeat, prev, play, next, shuffle) =
            (at("│ auto-dj │"), at("│ ↻ │"), at("│ ◂◂ │"), at("┃ ▮▮ ┃"), at("│ ▸▸ │"), at("│ ⇄ │"));
        assert_eq!(dj, Some(bar::DJ_X), "auto-dj a few columns in from the left edge: {line:?}");
        assert!(repeat < prev && prev < play && play < next && next < shuffle, "repeat, prev, play, next, shuffle: {line:?}");
        let play = play.unwrap();
        assert_eq!(buf[(play, y)].fg, th().gold, "play's frame is gold");
        assert!(buf[(play + 2, y)].modifier.contains(Modifier::BOLD), "and its glyph bold");
        assert!(buf[(prev.unwrap() + 2, y)].modifier.contains(Modifier::BOLD), "prev's glyph is bold");
        assert!(!buf[(shuffle.unwrap() + 2, y)].modifier.contains(Modifier::BOLD), "shuffle off is dim");
        gui.ui.pointer = Some(Position { x: area.width - 20, y: y - 1 });
        let card = rows_of(&draw_buffer(&mut gui), y - 1);
        assert!(!card.contains("[⋯]"), "the hovered card shows no verb: {card:?}");
        assert_eq!(gui.ui.hit_context(Position { x: area.width - 20, y: y - 1 }), Some(Act::NowMore), "a right click is its sheet");
    }

    fn rows_of(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buf.area().width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn the_top_bar_has_a_visualizer_item_that_opens_the_window() {
        let _en = crate::setup::tests::in_locale("en");
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The visualizer-window contract, entries 1–2: the item after the
        // tabs opens the window (a flag under test), lit while it is open,
        // and a second ask brings it to the front; `V` from any screen.
        let mut gui = browsing_gui();
        let rows = draw(&mut gui);
        let vx = rows[0].char_indices().position(|(i, _)| rows[0][i..].starts_with(" Visualizer ")).expect("the item") as u16;
        assert_eq!(gui.ui.hit(Position { x: vx + 1, y: 0 }), Some(Act::VizWindow));
        assert!(!vizwin::is_open(&gui));
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('V'), KeyModifiers::NONE));
        assert!(vizwin::is_open(&gui), "V opens the window");
        let buf = draw_buffer(&mut gui);
        assert_eq!(buf[(vx + 1, 0)].fg, th().accent, "the item is lit while the window is open");
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('V'), KeyModifiers::NONE));
        assert_eq!(gui.vizwin.raised, 1, "a second V brings the open window to the front");
        gui.act(Act::Screen(Screen::NowPlaying));
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('V'), KeyModifiers::NONE));
        assert_eq!(gui.vizwin.raised, 2, "and from Now Playing");
        gui.act(Act::Screen(Screen::Stats));
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('V'), KeyModifiers::NONE));
        assert_eq!(gui.vizwin.raised, 3, "and from Stats");
    }

    #[test]
    fn the_top_bar_items_stand_on_their_labels_cells_in_every_script() {
        let _en = crate::setup::tests::in_locale("en");
        // A rect is the label's cells: Japanese and Chinese draw two a
        // character, and rects counted in characters left the Admin tab's
        // right half under the Visualizer item.
        for locale in ["en", "ja", "zh"] {
            let labels = TOP_KEYS.map(|key| t!(key, locale = locale).to_string());
            let rects = top_rects([&labels[0], &labels[1], &labels[2], &labels[3], &labels[4]]);
            assert_eq!(rects[0].x, 1);
            for (label, rect) in labels.iter().zip(rects) {
                assert_eq!(rect.width as usize, crate::kit::width(label) + 2, "{locale}: {label}");
            }
            for pair in rects.windows(2) {
                assert_eq!(pair[1].x, pair[0].right() + 1, "{locale}: one cell between {pair:?}");
            }
        }
        let ja = top_rects(["ライブラリ", "統計", "管理", "MP3プレーヤー", "ビジュアライザー"]);
        assert_eq!(ja[2], Rect { x: 21, y: 0, width: 6, height: 1 }, "管理 is four cells and its two spaces");
        assert_eq!(ja[3], Rect { x: 28, y: 0, width: 15, height: 1 }, "MP3プレーヤー is three cells and five wide glyphs");
        assert_eq!(ja[4].x, 44, "the Visualizer item a cell after it");

        // Drawn, every cell of an item answers for it (here in English).
        let mut gui = browsing_gui();
        draw(&mut gui);
        let acts = [
            Act::Screen(Screen::Library),
            Act::Screen(Screen::Stats),
            Act::Screen(Screen::Admin),
            Act::Screen(Screen::Device),
            Act::VizWindow,
        ];
        let en = ["Library", "Stats", "Admin", "MP3 Player", "Visualizer"];
        for (rect, act) in top_rects(en).into_iter().zip(acts) {
            for x in rect.left()..rect.right() {
                assert_eq!(gui.ui.hit(Position { x, y: 0 }), Some(act.clone()), "cell {x}");
            }
        }
    }

    #[test]
    fn at_a_hundred_columns_the_server_label_keeps_off_the_strip_in_every_locale() {
        // The header's label stands right-aligned before `[+]`; drawn over
        // the strip it would take the tabs' clicks, so where it would reach
        // it, it is cut short to start a blank cell past the strip, its menu
        // mark kept (mp3-player-screen contract, clause 16). The realistic
        // worst labels at the GUI's 100 columns, the window's own width: a
        // quick-connect session and a LAN address, each with the menu mark,
        // and a local server's. Each locale's strip is measured from its
        // labels asked for by name, so the process's locale — and every
        // test reading English — is left alone.
        let plus = MIN_W - 5;
        let quick = crate::quickconnect::display_server(&format!(
            "{}1a2b3c4d5e6f{}",
            crate::quickconnect::TUNNEL_ID_PREFIX,
            "7".repeat(40)
        ));
        assert_eq!(quick, "quick connect · 1a2b3c4d5e6f");
        for (code, _) in crate::setup::LANGS {
            let labels = TOP_KEYS.map(|key| t!(key, locale = code).to_string());
            let end = top_rects([&labels[0], &labels[1], &labels[2], &labels[3], &labels[4]])[4].right();
            for shown in [quick.as_str(), "http://192.168.178.20:3000", "http://localhost:3000"] {
                let (x, label) = servers::header_label(shown, " ▾", end, plus).expect("room for a label");
                let width = crate::kit::width(&label) as u16;
                assert!(x > end, "{code}: {label:?} starts at {x}, the strip ends at {end}: {labels:?}");
                assert_eq!(x + width, plus - 1, "{code}: {label:?} ends a blank cell short of [+]");
                assert!(label == format!("{shown} ▾") || label.ends_with("… ▾"), "{code}: whole, or cut with the mark: {label:?}");
            }
            let (_, local) = servers::header_label("http://localhost:3000", " ▾", end, plus).unwrap();
            assert_eq!(local, "http://localhost:3000 ▾", "{code}: a local server's label stands whole");
        }

        // Drawn (in English), with a name long enough to be cut there too:
        // every cell of the strip answers for its item, a blank cell after
        // it answers nothing, and the cut label is the menu's to its mark.
        let _en = crate::setup::tests::in_locale("en");
        let labels = TOP_KEYS.map(|key| t!(key).to_string());
        let strip = top_rects([&labels[0], &labels[1], &labels[2], &labels[3], &labels[4]]);
        let end = strip[4].right();
        assert_eq!(top_strip_end(), end);
        let mut gui = test_gui();
        let long = "http://a-rather-long-hostname.home.example.internal:3000";
        gui.app.session.server = long.into();
        gui.app.session.server_id = long.into();
        for url in [long, "http://attic.local:3000"] {
            gui.config.servers.push(config::ServerEntry { url: url.into(), ..Default::default() });
        }
        let mut terminal = Terminal::new(TestBackend::new(MIN_W, 30)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let top = rows(&terminal).remove(0);
        let acts = [
            Act::Screen(Screen::Library),
            Act::Screen(Screen::Stats),
            Act::Screen(Screen::Admin),
            Act::Screen(Screen::Device),
            Act::VizWindow,
        ];
        for (rect, act) in strip.iter().zip(acts) {
            for x in rect.left()..rect.right() {
                assert_eq!(gui.ui.hit(Position { x, y: 0 }), Some(act.clone()), "cell {x} is the strip's:\n{top}");
            }
        }
        assert_eq!(gui.ui.hit(Position { x: end, y: 0 }), None, "a blank cell after the strip:\n{top}");
        assert_eq!(gui.ui.hit(Position { x: end + 1, y: 0 }), Some(Act::SrvMenu), "the label from the next:\n{top}");
        assert_eq!(gui.ui.hit(Position { x: plus - 2, y: 0 }), Some(Act::SrvMenu), "to its mark:\n{top}");
        assert!(top.contains("… ▾") && top.contains("http://a-rather"), "cut, the mark kept:\n{top}");
    }

    #[test]
    fn the_stats_tab_hosts_the_stats_page_under_the_top_bar() {
        let _en = crate::setup::tests::in_locale("en");
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The stats-screen contract: the page whole under the bar, the
        // page's keys, Esc and T the way back, q the player's quit.
        let mut gui = browsing_gui();
        gui.config.gui.key_hints = true; // the footer row, where the page's hint goes
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.app.session.username = Some("anna".into());
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::Stats);
        assert!(!gui.app.fullscreen, "the App's full-screen flag is Now Playing's alone");
        let page = gui.stats.page.as_ref().expect("a page on the session's server");
        assert_eq!(page.username.as_deref(), Some("anna"), "the account is the session's");
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(!all.contains("Albums") && !all.contains("auto-dj"), "the nav and the bar stand down:\n{all}");
        assert!(rows[1].trim().is_empty(), "a blank row under the bar, where the page's own header would be");
        assert!(rows[2].contains(" Overview ") && rows[2].contains(" Recent "), "the page's tab strip is the page's first row:\n{all}");
        assert!(rows[29].contains("Esc library"), "the footer carries the way back after the page's hint: {}", rows[29]);
        let buf = draw_buffer(&mut gui);
        let sx = rows[0].char_indices().position(|(i, _)| rows[0][i..].starts_with(" Stats ")).unwrap() as u16;
        assert_eq!(buf[(sx, 0)].bg, th().accent, "the Stats tab wears the slab");

        // The page's keys are the page's: → walks its tabs.
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(gui.stats.page.as_ref().unwrap().tab, crate::admin::stats::Tab::Top);
        // Esc with nothing selected or open is the way back; T toggles.
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::Library);
        assert!(gui.stats.page.is_none(), "leaving drops the page");
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::Stats);
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::Library);
        gui.act(Act::Screen(Screen::Stats));
        assert!(super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)), "q quits the player");
        // A nav digit leaves for its room, as from anywhere.
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE));
        assert_eq!((gui.screen, gui.active), (Screen::Library, FILES_NAV));

        // No session: one sentence, and the way back.
        let mut lone = test_gui();
        lone.act(Act::Screen(Screen::Stats));
        assert!(lone.stats.page.is_none());
        let all = draw(&mut lone).join("\n");
        assert!(all.contains("no session"), "{all}");
        super::handle_key(&mut lone, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(lone.screen, Screen::Library);
    }

    #[test]
    fn a_stats_page_under_the_mini_player_is_not_on_screen() {
        // The mini player stands in for every screen and draws no page: a
        // page chosen under it has no frame to be out of date, so its
        // surface's clocks do not redraw the mini player every pass
        // (performance audit #102 follow-up), and the pointer below the
        // bar is the mini player's transport, not the undrawn page's.
        use crate::admin::Screen as _;
        let mut gui = browsing_gui();
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.act(Act::Screen(Screen::Stats));
        assert!(gui.stats.page.is_some());
        let mut small = Terminal::new(TestBackend::new(70, 20)).unwrap();
        small.draw(|frame| render(frame, &mut gui)).unwrap();
        assert!(gui.stats.page.as_mut().unwrap().ui().stale(), "never drawn: its own surface says so");
        assert!(!moving(&mut gui), "but it is not on screen");
        let click = event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        assert!(!stats::pointer(&mut gui, click), "the mini player's to take");

        // Full size: the page draws, and its clocks and pointer are the
        // frame's again.
        draw(&mut gui);
        assert!(!moving(&mut gui), "drawn, and nothing on a clock");
        gui.stats.page.as_mut().unwrap().ui().overlay(Rect::new(2, 2, 10, 4));
        assert!(moving(&mut gui), "an overlay came: the page owes a frame");
        assert!(stats::pointer(&mut gui, click), "the page's");
        small.draw(|frame| render(frame, &mut gui)).unwrap();
        assert!(!moving(&mut gui), "not under the mini player");

        // An arrow held on the page when the window drops to the mini
        // player: the button's release still ends it, though the page is
        // not drawn to take the event.
        draw(&mut gui);
        gui.stats.page.as_mut().unwrap().ui().hold_arrow();
        small.draw(|frame| render(frame, &mut gui)).unwrap();
        let lift = event::MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), ..click };
        assert!(!stats::pointer(&mut gui, lift), "still the mini player's event");
        assert!(!gui.stats.page.as_mut().unwrap().ui().holding(), "and the hold is over");
    }

    #[test]
    fn the_server_dropdown_takes_its_clicks_over_the_stats_page() {
        let _en = crate::setup::tests::in_locale("en");
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
        // Stats-screen clause 5: the header's server menu owns the pointer
        // while it is open, over the page too — the page used to take the
        // click from under it.
        let mut gui = browsing_gui();
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE));
        assert!(gui.stats.page.is_some());
        gui.servers.drop_open = true;
        let rows = draw(&mut gui);
        let y = rows.iter().position(|r| r.contains("+ Add a server")).expect("the menu's add row") as u16;
        let x = rows[y as usize].char_indices().position(|(i, _)| rows[y as usize][i..].starts_with("+ Add a server")).unwrap() as u16;
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x + 2,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        assert!(!stats::pointer(&mut gui, click), "the page lets go while the menu is open");
        assert_eq!(gui.ui.hit(Position { x: x + 2, y }), Some(Act::SrvAdd), "and the menu's row answers");
        gui.servers.drop_open = false;
        draw(&mut gui);
        assert!(stats::pointer(&mut gui, click), "with the menu closed the page has it again");
    }

    #[test]
    fn a_press_on_the_stats_page_released_on_the_top_bar_is_still_the_pages() {
        use crate::admin::Screen as _;
        use ratatui::crossterm::event::MouseEvent;
        // A thumb dragged to the top overshoots onto the bar's row: the drag
        // and the release there are the page's, so its held arrow or thumb
        // lets go with the button (the Admin tab's clause 18, the same way).
        let mut gui = browsing_gui();
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE));
        assert!(gui.stats.page.is_some());
        draw(&mut gui);
        let at = |kind, x, y| MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE };
        let left = MouseButton::Left;

        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Moved, 30, 0)), "with no button held the bar's row is the GUI's");
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Down(left), 30, 5)));
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Drag(left), 30, 0)), "the drag onto the bar's row is the page's");
        assert_eq!(gui.stats.page.as_mut().unwrap().ui().pointer, Some(Position { x: 30, y: 0 }));
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Up(left), 30, 0)), "and so is the release");

        // Released: the bar's row is the GUI's again.
        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Drag(left), 30, 0)));
        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Up(left), 30, 0)));
        // A press on the bar's row was never the page's, and nor is its release.
        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Down(left), 30, 0)));
        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Up(left), 30, 0)));
    }

    /// The Stats tab on its log, sixty plays long: its bar stands at the
    /// page's right edge. The page was given them, and asks no server for any.
    fn stats_log_gui() -> Gui {
        use crate::admin::stats::{Loaded, Page};
        let mut gui = browsing_gui();
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.act(Act::Screen(Screen::Stats));
        let client = crate::api::Client::new("http://host.invalid:3000").unwrap();
        let mut page = Page::new(client, None, None).hosted();
        page.tab = crate::admin::stats::Tab::Recent;
        let (summary, series, hours, top, history) = Default::default();
        page.data = Some(Loaded { periods: None, summary, previous: None, series, hours, top, history });
        let play = crate::api::types::HistoryItem { started_at: "2026-12-01T10:00:00.000Z".into(), ..Default::default() };
        page.history = vec![play; 60];
        gui.stats.page = Some(page);
        gui
    }

    /// The page was not told that the pointer had gone, to a dialog that came
    /// up over it or straight up to the top bar: the play it had been on
    /// stayed lit, and the hand stood.
    #[test]
    fn a_play_on_the_stats_page_rests_as_the_pointer_goes_to_a_dialog_or_to_the_top_bar() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = stats_log_gui();
        let (up, down) = bar_ends(&draw_buffer(&mut gui), 98);
        let y = (up + down) / 2;
        // The play's time is bright, and the pointer is a hand.
        let lit = |gui: &mut Gui| (draw_buffer(gui)[(2, y)].fg == th().bright, stats::frame(gui).over);
        assert_eq!(lit(&mut gui), (false, false), "at rest");
        pointer_at(&mut gui, MouseEventKind::Moved, 10, y);
        assert_eq!(lit(&mut gui), (true, true), "under the pointer");

        gui.act(Act::SrvAdd);
        pointer_at(&mut gui, MouseEventKind::Moved, 10, y + 1);
        assert_eq!(lit(&mut gui), (false, false), "with the servers' form up");
        gui.act(Act::FormCancel);
        pointer_at(&mut gui, MouseEventKind::Moved, 10, y);
        assert_eq!(lit(&mut gui), (true, true), "the form gone, and the pointer on the play again");

        pointer_at(&mut gui, MouseEventKind::Moved, 10, 0);
        assert_eq!(lit(&mut gui), (false, false), "with the pointer on the top bar");
    }

    /// A dialog can come up by itself while an arrow of the log's bar is held.
    /// The page did not hear the button let go under it, and the log went on
    /// stepping.
    #[test]
    fn an_arrow_of_the_stats_pages_log_let_go_under_a_dialog_steps_no_further() {
        use crate::admin::Screen as _;
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = stats_log_gui();
        let (_, down) = bar_ends(&draw_buffer(&mut gui), 98);
        press_at(&mut gui, 98, down);
        assert!(gui.stats.page.as_mut().unwrap().ui().holding(), "the arrow is held");
        gui.act(Act::SrvAdd);
        draw_buffer(&mut gui);
        release_at(&mut gui, 98, down);
        past_the_hold_delay();
        assert!(!stats::frame(&mut gui).stepped, "let go, it steps no further");
    }

    /// A press the window's chrome takes runs the cells' preamble, as a
    /// press the input half hears does: one on a tab hands the keys back
    /// from the queue, its cursor stowed, and one inside the open queue
    /// panel's columns leaves them there. The input half's own press does
    /// the same through the same code.
    #[test]
    fn a_press_the_chrome_takes_hands_the_keys_back_from_the_queue_as_a_cells_press_does() {
        use crate::tui::app::Focus;
        let mut gui = browsing_gui();
        draw(&mut gui);
        let inside = Position { x: gui.queue_panel_x() + 2, y: 6 };
        let tab = Position { x: 3, y: 0 };
        let hold = |gui: &mut Gui| {
            gui.app.focus = Focus::Queue;
            gui.queue_view.held = true;
        };
        hold(&mut gui);
        assert!(gui.press_preamble(inside));
        assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Queue, true), "inside the queue's columns the keys stay");
        assert!(gui.press_preamble(tab));
        assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Browser, false), "a press on a tab gives them back");
        hold(&mut gui);
        press_at(&mut gui, tab.x, tab.y);
        release_at(&mut gui, tab.x, tab.y);
        assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Browser, false), "as a press in cells does");
    }

    /// A right press the chrome takes begins nothing, as the input half's
    /// begins none: wherever it lands, the keys stay with the queue, its
    /// cursor up.
    #[test]
    fn a_right_press_the_chrome_takes_leaves_the_keys_where_they_are() {
        use crate::tui::app::Focus;
        let mut gui = browsing_gui();
        draw(&mut gui);
        for at in [Position { x: gui.queue_panel_x() + 2, y: 6 }, Position { x: 3, y: 0 }] {
            gui.app.focus = Focus::Queue;
            gui.queue_view.held = true;
            assert!(gui.context_preamble(at));
            assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Queue, true), "{at:?}");
            pointer_at(&mut gui, MouseEventKind::Down(MouseButton::Right), at.x, at.y);
            assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Queue, true), "{at:?}: as in cells");
            gui.act(Act::SheetClose);
        }
    }

    /// A press drops a queue drag that still stands: its release was lost
    /// (a grip the window's chrome held as the mini player came up, whose
    /// release no pass of the chrome's hears; a terminal that drops the Up).
    /// Whatever its button, whichever face took it and on the mini player
    /// too, and the press-drag after it over the queue's columns reorders
    /// nothing: kept, the drag took its item along. The cells' own grip
    /// drag, a press, the drag and the release, is as it was.
    #[test]
    fn a_press_while_a_queue_drag_stands_drops_it_first() {
        let row = |i: usize| queue::tests::queued(&format!("{i}"), &format!("{i}"), None, None, 100.0, "http://host:3000");
        let mut gui = queue::tests::gui_with((0..5).map(row).collect());
        let order = |gui: &Gui| -> String { gui.app.queue.items.iter().map(|item| item.title_or_file()).collect() };
        let (x, left, right) = (80, MouseEventKind::Down(MouseButton::Left), MouseEventKind::Down(MouseButton::Right));
        let on = |item: u16| queue::TOP + 3 * item;

        gui.ui.pointer = Some(Position { x, y: on(2) });
        draw_buffer(&mut gui);
        press_at(&mut gui, 93, on(2));
        assert_eq!(gui.actions.drag, Some(2), "the grip in cells");
        pointer_at(&mut gui, MouseEventKind::Drag(MouseButton::Left), x, on(0));
        assert_eq!((order(&gui).as_str(), gui.actions.drag), ("20134", Some(0)), "its drag");
        release_at(&mut gui, x, on(0));
        assert_eq!(gui.actions.drag, None, "its release");

        // The ground of the room, where a press works nothing.
        let ground = Position { x: 40, y: 20 };
        let drags_nothing = |gui: &mut Gui, what: &str| {
            assert_eq!(gui.actions.drag, None, "{what}: the press dropped it");
            pointer_at(gui, MouseEventKind::Drag(MouseButton::Left), x, on(1));
            assert_eq!(order(gui), "20134", "{what}: the press-drag after it");
            release_at(gui, x, on(1));
        };
        for (press, what) in [(left, "a press"), (right, "a right press")] {
            gui.act(Act::QueueGrip(4));
            pointer_at(&mut gui, press, ground.x, ground.y);
            drags_nothing(&mut gui, what);
        }
        gui.act(Act::QueueGrip(4));
        assert!(gui.press_preamble(ground));
        drags_nothing(&mut gui, "a press the chrome took");
        gui.act(Act::QueueGrip(4));
        assert!(gui.context_preamble(ground));
        drags_nothing(&mut gui, "a right press the chrome took");

        // Carried into the mini player, whose columns reach the queue's of
        // the last full frame.
        gui.act(Act::QueueGrip(4));
        let mut small = Terminal::new(TestBackend::new(90, 20)).unwrap();
        small.draw(|frame| render(frame, &mut gui)).unwrap();
        press_at(&mut gui, 2, 2);
        drags_nothing(&mut gui, "a press on the mini player");
    }

    #[test]
    fn a_picks_banner_over_the_stats_page_keeps_its_row_and_its_x_takes_the_click() {
        let _en = crate::setup::tests::in_locale("en");
        use ratatui::crossterm::event::MouseEvent;
        // Stats-screen clause 5: a pick's banner takes the row under the top
        // bar and the page starts a row lower. The banner's row is the GUI's
        // while it stands — the page took the [X]'s click from under it, and
        // the pick stayed armed — but a press begun on the page keeps its
        // drag and its release there, as on the bar's row.
        let mut gui = browsing_gui();
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.app.capabilities.discovery_path = true;
        gui.active = SONIC_NAV;
        gui.app.tab = Tab::SonicPath;
        gui.act(Act::SonBrowse(crate::tui::app::SonicSide::End));
        gui.act(Act::Screen(Screen::Stats));
        assert!(gui.stats.page.is_some());
        let rows = draw(&mut gui);
        let x = rows[1].rfind("[X]").map(|i| rows[1][..i].chars().count() as u16 + 1).expect("the banner's [X]");
        let at = |kind, x, y| MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE };
        let left = MouseButton::Left;

        assert!(!stats::pointer(&mut gui, at(MouseEventKind::Moved, 30, 1)), "the banner's row is the GUI's");
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Moved, 30, 2)), "the page's rows start under it");
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Down(left), 30, 5)));
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Drag(left), 30, 1)), "a drag from the page onto the banner is the page's");
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Up(left), 30, 1)), "and so is its release");

        // The [X], clicked as the loop routes a click: the pick let go, home
        // to the room that asked, the page gone with the tab.
        press_at(&mut gui, x, 1);
        release_at(&mut gui, x, 1);
        assert!(gui.app.capture.is_none(), "the [X] let the pick go");
        assert_eq!((gui.screen, gui.active), (Screen::Library, SONIC_NAV));
        assert!(gui.stats.page.is_none());

        // With no banner the row under the bar is the page's own again.
        gui.act(Act::Screen(Screen::Stats));
        draw(&mut gui);
        assert!(stats::pointer(&mut gui, at(MouseEventKind::Moved, 30, 1)), "no banner: the page's first row");
    }

    #[test]
    fn the_top_bar_has_the_library_and_stats_tabs_and_0_opens_now_playing() {
        let _en = crate::setup::tests::in_locale("en");
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut gui = browsing_gui();
        let rows = draw(&mut gui);
        assert!(!rows[0].contains("mStream"), "no wordmark: {:?}", rows[0]);
        assert!(!rows[0].contains("Now Playing"), "no Now Playing tab — 0 opens the screen: {:?}", rows[0]);
        let lx = rows[0].char_indices().position(|(i, _)| rows[0][i..].starts_with(" Library ")).unwrap() as u16;
        let sx = rows[0].char_indices().position(|(i, _)| rows[0][i..].starts_with(" Stats ")).unwrap() as u16;
        let buf = draw_buffer(&mut gui);
        assert_eq!(buf[(lx, 0)].bg, th().accent, "the Library tab wears the slab");
        assert_ne!(buf[(sx, 0)].bg, th().accent, "the other tab does not");
        assert!(rows.iter().any(|r| r.contains("Albums")), "the nav column is up");
        assert_eq!(gui.ui.hit(Position { x: sx + 1, y: 0 }), Some(Act::Screen(Screen::Stats)), "the second tab");

        // Now Playing, on 0: the nav, the room, the queue panel and the bar
        // go; the TUI's view stands under the top bar (now-playing contract,
        // clauses 1–2) with the App's full-screen flag up, and no tab wears
        // the slab.
        gui.act(Act::Screen(Screen::NowPlaying));
        assert!(gui.app.fullscreen, "the App's full-screen flag follows the screen");
        let buf = draw_buffer(&mut gui);
        assert!(buf[(lx, 0)].bg != th().accent && buf[(sx, 0)].bg != th().accent, "no tab is lit on Now Playing");
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(!all.contains("Albums"), "the nav column is gone:\n{all}");
        assert!(!all.contains("auto-dj"), "the bar is gone:\n{all}");
        assert!(all.contains("[1:Queue]"), "the view's tab strip:\n{all}");
        assert!(all.contains("nothing playing"), "the view's card, idle:\n{all}");

        // Esc and 0 go back and forth; a digit is the view's tab here, a nav
        // row's click the Library's (contract clause 8).
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!((gui.screen, gui.app.fullscreen), (Screen::Library, false));
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::NowPlaying);
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
        assert_eq!(gui.screen, Screen::NowPlaying, "a digit picks a tab, not a room");
        assert_eq!(gui.app.now_tab(), crate::tui::app::NowTab::AutoDj);
        gui.act(Act::Nav(FILES_NAV));
        assert_eq!((gui.screen, gui.app.fullscreen), (Screen::Library, false));
    }

    #[test]
    fn a_track_past_a_hundred_minutes_keeps_its_times_off_the_cells() {
        let mut gui = browsing_gui();
        gui.demo = Some(bar::Now {
            title: "Long".into(),
            artist: String::new(),
            album: String::new(),
            elapsed: 3700.0,
            duration: 6100.0,
            year: None,
            spec: String::new(),
            rating: None,
            key: None,
            bpm: None,
        });
        let rows = draw(&mut gui);
        let line = rows.iter().find(|r| r.contains("101:40")).expect("the total is drawn whole");
        let at = line.find(" 61:40 ").expect("the elapsed time sits in a slot as wide as the total, with air after it");
        assert!(line[at + 7..].trim_start().starts_with(['━', '█']), "the cells start after the slot: {line}");
    }

    #[test]
    fn the_now_playing_view_wears_the_transport_and_answers_the_pointer() {
        use crate::tui::app::NowTab;
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // A track on, 47 s into 4:12: the TUI's view — the card, the strip,
        // the band with its time — with prev · play · next beneath the card
        // (no cover in hand), the band's cells seeking, the tabs clicking
        // (now-playing contract, clauses 3–5 and 8).
        let mut gui = browsing_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.app.status = crate::player::PlayerStatus {
            playing: true,
            position: 47.0,
            duration: 252.0,
            source: "x".into(),
            ..Default::default()
        };
        gui.act(Act::Screen(Screen::NowPlaying));
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(all.contains("Night Drive"), "the card names the track:\n{all}");
        assert!(all.contains("0:47 / 4:12"), "the band's time:\n{all}");
        let hit = |gui: &Gui, rows: &[String], needle: &str| -> Option<Act> {
            let y = rows.iter().position(|r| r.contains(needle))?;
            let at = rows[y].find(needle)?;
            let x = rows[y][..at].chars().count() as u16;
            gui.ui.hit(Position { x, y: y as u16 })
        };
        assert_eq!(hit(&gui, &rows, "◂◂"), Some(Act::Prev), "prev under the card:\n{all}");
        assert_eq!(hit(&gui, &rows, "▮▮"), Some(Act::PlayPause), "play, wearing ▮▮ while playing");
        assert_eq!(hit(&gui, &rows, "▸▸"), Some(Act::Next));
        let card = rows.iter().position(|r| r.contains("Night Drive")).unwrap();
        let play = rows.iter().position(|r| r.contains("▮▮")).unwrap();
        assert!(play > card, "the transport stands under the card");
        assert_eq!(hit(&gui, &rows, "2:Auto-DJ"), Some(Act::NowTab(1)), "a tab clicks");
        gui.act(Act::NowTab(1));
        assert_eq!(gui.app.now_tab(), NowTab::AutoDj);

        // The band: its first column seeks to the start; the time beside
        // the bar seeks nowhere (the TUI's own mapping).
        let band = gui.now.band;
        assert!(band.width > 20 && band.height >= 1, "{band:?}");
        assert_eq!(gui.ui.hit(Position { x: band.x, y: band.bottom() - 1 }), Some(Act::NowSeek(0)));
        gui.act(Act::NowSeek(0));
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Seek(to)) if *to == 0.0)),
            "the first column is the start: {:?}",
            gui.pending
        );
        gui.pending.clear();
        gui.act(Act::NowSeek(band.width - 1));
        assert!(gui.pending.is_empty(), "the time beside the bar seeks nowhere");

        // The TUI's keys, forwarded: Tab and Shift-Tab cycle the tabs.
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(gui.app.now_tab(), NowTab::Visualizer);
        super::handle_key(&mut gui, KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE));
        assert_eq!(gui.app.now_tab(), NowTab::AutoDj);
    }

    /// Now Playing's tips name as many tabs as stand: three without lyrics
    /// or Similar, four with one of them, five with both. They named five
    /// whatever stood, and the digits past the last tab did nothing.
    #[test]
    fn now_playings_tips_count_the_tabs_that_stand() {
        let _en = crate::setup::tests::in_locale("en");
        for (lyrics, similar, tabs) in [(false, false, 3), (true, false, 4), (false, true, 4), (true, true, 5)] {
            let mut gui = browsing_gui();
            gui.config.gui.key_hints = true;
            let mut playing = track("music/a.mp3", "Night Drive", 252.0);
            playing.metadata.has_lyrics = lyrics;
            gui.app.now_playing = Some(playing);
            gui.app.capabilities.discovery = similar;
            gui.act(Act::Screen(Screen::NowPlaying));
            let footer = draw(&mut gui).pop().expect("the footer's row");
            assert!(footer.trim_start().starts_with(&format!("1-{tabs} tabs")), "lyrics {lyrics}, Similar {similar}: {footer}");
        }
    }

    #[test]
    fn the_demo_seat_yields_to_real_playback() {
        let mut gui = test_gui();
        assert_eq!(gui.bar_now().unwrap().title, "Cassini IV");
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        assert_eq!(gui.bar_now().unwrap().title, "Night Drive");
    }

    #[test]
    fn transport_and_toggles_forward_to_the_app() {
        let mut gui = browsing_gui();
        gui.act(Act::Shuffle);
        assert!(gui.app.queue.shuffle);
        gui.act(Act::Repeat);
        assert_ne!(gui.app.queue.repeat, crate::tui::app::Repeat::Off);
        gui.act(Act::VolSet(6));
        assert_eq!(gui.app.volume, 0.7);
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::SetVolume(v)) if (*v - 0.7).abs() < 0.001)),
            "the volume reached the engine as an effect"
        );
    }

    /// The play button's sign, wherever the button stands (the bar, Now
    /// Playing, the mini player): `▸` while no song is loaded, a queue
    /// waiting or not, where it wore the pause bars with "(nothing playing)"
    /// beside it; the bars from the press that starts a song, and from one
    /// song to the next without a blink; `▸` again paused, and once the
    /// queue is through. Its frame never changes its width, so next stays
    /// where it is.
    #[test]
    fn the_play_button_wears_play_while_no_song_is_loaded_wherever_it_stands() {
        let _en = crate::setup::tests::in_locale("en");
        const PLAY: &str = "┃ ▸  ┃ │ ▸▸ │";
        const PAUSE: &str = "┃ ▮▮ ┃ │ ▸▸ │";
        let wears = |gui: &mut Gui, sign: &str, when: &str| {
            let other = if sign == PLAY { PAUSE } else { PLAY };
            for (screen, w, h) in [(Screen::Library, 100, 30), (Screen::NowPlaying, 100, 30), (Screen::Library, 70, 20)] {
                gui.act(Act::Screen(screen));
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| render(frame, gui)).unwrap();
                let all = rows(&terminal).join("\n");
                assert!(all.contains(sign) && !all.contains(other), "{when}: {sign:?} on {screen:?} at {w}×{h}:\n{all}");
            }
        };
        // What the audio thread says of itself, whose part the test plays.
        let status = |gui: &mut Gui, source: &str, paused: bool| {
            let status = crate::player::PlayerStatus {
                playing: !source.is_empty() && !paused,
                paused,
                duration: 252.0,
                source: source.into(),
                ..Default::default()
            };
            gui.app.apply_event(Event::Status(status));
        };

        let mut gui = browsing_gui();
        gui.demo = None;
        // A song starts only where its server is known; no request goes out.
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        wears(&mut gui, PLAY, "nothing loaded, the queue empty");
        gui.act(Act::PlayPause);
        assert!(gui.app.now_playing.is_none() && gui.pending.is_empty(), "a press has nothing to start");
        wears(&mut gui, PLAY, "pressed with the queue empty");

        let played = |effects: &[Effect]| {
            effects.iter().find_map(|effect| match effect {
                Effect::Audio(AudioCmd::Play { url, .. }) => Some(url.clone()),
                _ => None,
            })
        };
        gui.app.replace_queue(vec![track("music/a.mp3", "Night Drive", 252.0), track("music/b.mp3", "Aurora", 228.0)]);
        wears(&mut gui, PLAY, "a queue waits");
        gui.act(Act::PlayPause);
        let first = played(&gui.pending).expect("the press starts the queue");
        wears(&mut gui, PAUSE, "the song opens");
        status(&mut gui, &first, false);
        wears(&mut gui, PAUSE, "the song plays");
        status(&mut gui, &first, true);
        wears(&mut gui, PLAY, "paused");
        status(&mut gui, &first, false);
        wears(&mut gui, PAUSE, "resumed");
        let effects = gui.app.apply_event(Event::TrackEnded { source: first });
        let second = played(&effects).expect("the next song follows");
        wears(&mut gui, PAUSE, "the next song opens");
        status(&mut gui, "", false);
        wears(&mut gui, PAUSE, "the engine empty between the two");
        status(&mut gui, &second, false);
        gui.app.apply_event(Event::TrackEnded { source: second });
        assert!(gui.app.now_playing.is_none(), "the queue is through");
        wears(&mut gui, PLAY, "the queue is through");
        status(&mut gui, "", false);
        wears(&mut gui, PLAY, "and the engine has stopped");
    }

    #[test]
    fn the_blend_walks_whole_seconds_and_snaps() {
        let mut gui = test_gui();
        gui.app.crossfade = 4.5;
        gui.adjust_blend(1);
        assert_eq!(gui.app.crossfade, 5.0, "a hand-written 4.5 steps to 5");
        gui.adjust_blend(-1);
        assert_eq!(gui.app.crossfade, 4.0, "and to 4, never 5.5 forever");
        gui.app.crossfade = 0.0;
        gui.adjust_blend(-1);
        assert_eq!(gui.app.crossfade, 0.0, "off is the floor");
    }

    #[test]
    fn no_server_is_said_in_words_not_a_blank_screen() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = test_gui();
        gui.demo = None;
        let all = draw(&mut gui).join("\n");
        assert!(all.contains(&t!("gui.nothing_playing").to_string()));
        let hint = t!("gui.no_server").to_string();
        let lead: String = hint.chars().take(20).collect();
        assert!(all.contains(&lead), "the Files room explains itself");
    }

    #[test]
    fn the_settings_cursor_picks_up_stows_and_clamps() {
        let mut gui = test_gui();
        gui.active = SETTINGS_NAV;
        let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        handle_key(&mut gui, down);
        assert_eq!(gui.cursor, Some(0), "↓ picks the cursor up at the top");
        for _ in 0..10 {
            handle_key(&mut gui, down);
        }
        assert_eq!(gui.cursor, Some(SET_ROWS - 1), "the bottom clamps");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(gui.cursor, None, "Esc stows it");
        handle_key(&mut gui, up);
        assert_eq!(gui.cursor, Some(SET_ROWS - 1), "↑ picks it up at the bottom");
    }

    #[test]
    fn files_keys_drive_the_shared_pane() {
        // The pane arrives with the App's own resting cursor seated but
        // not lit (the kit's list-cursor law): the first ↓ picks it up
        // where it rests, the next walks it forward one — GUI keys ARE
        // the TUI's keys once the cursor is up.
        let mut gui = browsing_gui();
        let before = gui.app.files.state.selected().expect("the pane rests on a row");
        assert!(!gui.files_view.held, "no row lit on arrival");
        let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        handle_key(&mut gui, down);
        assert!(gui.files_view.held, "↓ picked the cursor up");
        assert_eq!(gui.app.files.state.selected(), Some(before), "where the pane rests it, unmoved");
        handle_key(&mut gui, down);
        assert_eq!(gui.app.files.state.selected(), Some(before + 1), "the next ↓ moved the shared cursor");
    }

    #[test]
    fn the_files_keys_act_on_the_files_pane_whatever_room_came_before() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The room keys used to drive whatever pane the App had last: after
        // Search (its own pane) the Files room's ↓ and `a` walked and queued
        // the hidden search hits.
        let mut gui = browsing_gui();
        gui.act(Act::Nav(SEARCH_NAV));
        assert_eq!(gui.app.tab, Tab::Search);
        gui.act(Act::Nav(FILES_NAV));
        assert_eq!(gui.app.tab, Tab::Files, "the room seats its own pane");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert_eq!(gui.app.queue.items.len(), 1);
        assert!(gui.app.queue.items[0].filepath.starts_with("music/"), "a Files row: {:?}", gui.app.queue.items[0].filepath);

        // A folded queue panel cannot hold the keys: they come back to the
        // browser, else ↑↓ and Enter drove a list nobody could see.
        gui.app.session.server = "http://host:3000".into();
        gui.app.session.server_id = "http://host:3000".into();
        gui.act(Act::QueueRow(0));
        assert_eq!(gui.app.focus, crate::tui::app::Focus::Queue);
        gui.act(Act::ToggleQueue);
        assert!(!gui.queue_open);
        assert_eq!(gui.app.focus, crate::tui::app::Focus::Browser, "the fold hands the keys back");
    }

    /// With no session Files shows no row, so no key of it works one, the
    /// cursor held or stowed, and the tips name none: the list rooms' rule.
    /// Enter replaced the queue with songs nobody saw. The same server back,
    /// the keys work the rows that were kept.
    #[test]
    fn with_no_session_no_key_works_a_files_row_nobody_sees() {
        let _en = crate::setup::tests::in_locale("en");
        for held in [false, true] {
            let mut gui = long_files_gui();
            let press = |gui: &mut Gui, code: KeyCode| handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
            if held {
                press(&mut gui, KeyCode::Down);
                press(&mut gui, KeyCode::Down);
            }
            gui.app.connected = false;
            gui.config.gui.key_hints = true;
            gui.ui.key_hints = true;
            let stands = |gui: &Gui| {
                let view = &gui.files_view;
                (gui.files_place(), gui.app.files.state.selected(), view.held, view.reveal, gui.app.queue.items.len())
            };
            let before = stands(&gui);
            let chars = ['h', 'a', 'N', 'P', 'm', 'c'].map(KeyCode::Char);
            let walks = [KeyCode::Down, KeyCode::Up, KeyCode::PageDown, KeyCode::PageUp, KeyCode::Enter, KeyCode::Backspace];
            for code in walks.into_iter().chain(chars) {
                assert!(!press(&mut gui, code));
                assert_eq!(stands(&gui), before, "held {held}: {code:?}");
                assert!(gui.pending.is_empty() && !gui.modal_open(), "held {held}: {code:?} asks and opens nothing");
            }
            let tips = draw(&mut gui).last().expect("the tips line").trim().to_string();
            assert_eq!(tips, t!("gui.tips.base"), "held {held}");
            gui.app.connected = true;
            press(&mut gui, KeyCode::Down);
            assert!(gui.files_view.held, "held {held}: the same server back");
        }
    }

    #[test]
    fn a_wide_label_draws_whole() {
        // `put` budgeted characters where ratatui spends cells: a CJK label
        // showed half its glyphs.
        let mut gui = browsing_gui();
        gui.app.files.set(vec![
            Entry::Parent,
            Entry::Dir { label: "坂本龍一".into(), path: "music/坂本龍一".into() },
        ]);
        // The test buffer joins a wide glyph's second cell as a blank; the
        // glyphs themselves must all be there.
        let all = draw(&mut gui).join("\n").replace(' ', "");
        assert!(all.contains("坂本龍一"), "every glyph drawn:\n{all}");
    }

    #[test]
    fn the_now_playing_screen_serves_the_apps_keyword_field() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // Enter on the Auto-DJ tab's keyword row opens a text mode the TUI's
        // keymap serves; the screen's fixed keys left it unserved and every
        // later action swallowed by it.
        let mut gui = browsing_gui();
        gui.act(Act::Screen(Screen::NowPlaying));
        gui.app.dj_keyword = Some(String::new());
        for c in "lo".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(gui.app.dj_keyword.as_deref(), Some("lo"), "the letters reach the field");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(gui.app.dj_keyword.is_none(), "Esc leaves the field");
        assert_eq!(gui.screen, Screen::NowPlaying, "and stays on the screen");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(gui.pending.iter().any(|e| matches!(e, Effect::Audio(_))) || gui.app.now_playing.is_none(), "the transport is the screen's again");
    }

    #[test]
    fn the_highlight_is_the_keyboards_alone() {
        // The kit's list-cursor law in the Files room: nothing lit on
        // arrival, ↓ lights the resting row, Esc stows it, a click acts and
        // stows, and the row verbs wait for the cursor to be up.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        fn lit(gui: &mut Gui, needle: &str) -> bool {
            let rows = draw(gui);
            let y = rows.iter().position(|r| r.contains(needle)).expect(needle);
            let x = rows[y].find(needle).unwrap();
            draw_buffer(gui)[(x as u16, y as u16)].bg == th().accent
        }
        assert!(!lit(&mut gui, "Ambient"), "the resting row is not lit on arrival");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(gui.pending.is_empty() && !gui.app.files.loading, "Enter on a stowed cursor is nothing");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert!(gui.app.queue.items.is_empty(), "so is a");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(lit(&mut gui, "Ambient"), "↓ lights the row the pane rests on");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!lit(&mut gui, "Ambient"), "Esc stows it");
        // A click queues its row and lights nothing — even with the cursor
        // up beforehand; the next ↓ picks it up where the click left it.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        gui.act(Act::PaneRow(List::Files, 2, RowVerb::Queue));
        assert_eq!(gui.app.queue.items.len(), 1, "the click acted");
        assert_eq!(gui.app.files.state.selected(), Some(2), "and seated the pane's cursor");
        assert!(!lit(&mut gui, "Night Drive") && !lit(&mut gui, "Ambient"), "but lit nothing");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(lit(&mut gui, "Night Drive"), "↓ picks the cursor up where the click left it");
        // Typing a filter is walking the list: the first match lights up
        // and Enter, Enter opens it (browser-top-bar contract, clause 22).
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        assert!(lit(&mut gui, "Ambient"), "the typed letter lit the match");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(gui.app.files.loading, "and Enter, Enter opened the one folder");
    }

    #[test]
    fn a_small_window_is_the_mini_player_instead_of_breaking() {
        let _en = crate::setup::tests::in_locale("en");
        // The mini-player contract: below the screens' size, the cover, the
        // transport in the bar's own frames, and a line asking for room.
        let mut gui = test_gui();
        let mut terminal = Terminal::new(TestBackend::new(70, 20)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let lines = rows(&terminal);
        let all = lines.join("\n");
        let area = Rect { x: 0, y: 0, width: 70, height: 20 };
        let plan = mini::plan(&gui, area).mini;
        for (x, y, piece) in plan.lines {
            assert!(lines[y as usize][..].contains(&piece), "the line asks for room, {piece:?} at {x},{y}:\n{all}");
        }
        // The song, the card's way: the demo seat's title, artist and album.
        let block = plan.words.expect("the song's lines");
        for (row, word) in ["Cassini IV", "Vela — Cassini", "Cassini · 2019"].iter().enumerate() {
            assert!(lines[block.y as usize + row].contains(word), "{word:?}:\n{all}");
        }
        // The bar's seek line on top of the frames: the times at its ends, a
        // seek in every cell — and a click on one moves the playhead there.
        let (x, y, width) = plan.progress.expect("a seek line");
        let row = &lines[y as usize];
        assert!(row.contains("0:47") && row.contains("5:02") && row.contains('━'), "{row:?}");
        let middle = Position { x: x + width / 2, y };
        let Some(Act::Seek(fraction)) = gui.ui.hit(middle) else { panic!("no seek under {middle:?}:\n{all}") };
        assert!(fraction > 0.3 && fraction < 0.7, "{fraction}");
        gui.act(Act::Seek(1.0));
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let row = rows(&terminal)[y as usize].clone();
        assert!(row.contains("5:02  ") || row.matches("5:02").count() == 2, "the playhead at the end: {row:?}");
        assert!(!all.contains("auto-dj") && !all.contains("Files"), "no bar, no rooms:\n{all}");
        assert!(all.contains('╭'), "the empty cover slot, nothing decoded yet:\n{all}");

        // The three frames, each a click on its verb.
        let at = |needle: &str| {
            lines.iter().enumerate().find_map(|(y, line)| {
                line.char_indices().position(|(i, _)| line[i..].starts_with(needle)).map(|x| (x as u16, y as u16))
            })
        };
        for (needle, act) in [("│ ◂◂ │", Act::Prev), ("┃ ▮▮ ┃", Act::PlayPause), ("│ ▸▸ │", Act::Next)] {
            let (x, y) = at(needle).unwrap_or_else(|| panic!("no {needle:?}:\n{all}"));
            assert_eq!(gui.ui.hit(Position { x: x + 2, y }), Some(act), "{needle}");
        }
    }

    /// A modal that dims the window makes the screen beneath it inert, but
    /// the mini player draws no modal and lies under none (D-S3-3: a modal
    /// counts only where it is drawn): with the track sheet left up on Now
    /// Playing and the window under the floor, the mini player's play lights
    /// under a resting pointer, and the pointer is still the pointer after
    /// the frame. The stash took the pointer before the mini player's branch,
    /// which returned without putting it back: nothing of the mini player
    /// lit, and the pointer stayed gone until the next move.
    #[test]
    fn the_mini_player_lights_under_the_pointer_with_a_sheet_left_up() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = test_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.act(Act::Screen(Screen::NowPlaying));
        let area = Rect { x: 0, y: 0, width: 70, height: 20 };
        let mut terminal = Terminal::new(TestBackend::new(70, 20)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        // Play's label, on its frame's middle row, past the border and the pad.
        let (x, y) = mini::plan(&gui, area).mini.transport.expect("the frames");
        let frame = (x..area.width).map(|x| Position { x, y: y + 1 }).find(|at| gui.ui.hit(*at) == Some(Act::PlayPause));
        let play = frame.map(|at| Position { x: at.x + 2, ..at }).expect("play's frame");
        let lit = |gui: &mut Gui, terminal: &mut Terminal<TestBackend>| {
            gui.ui.pointer = Some(play);
            terminal.draw(|frame| render(frame, gui)).unwrap();
            terminal.backend().buffer()[(play.x, play.y)].fg == th().bright
        };
        assert!(lit(&mut gui, &mut terminal), "with nothing up play lights under the pointer");
        gui.act(Act::NowMore);
        assert!(gui.dims_the_window(), "the sheet is up");
        assert!(lit(&mut gui, &mut terminal), "with the sheet left up the mini player's play lights all the same");
        assert_eq!(gui.ui.pointer, Some(play), "and the pointer is still the pointer after the frame");
    }

    /// The mini player idles, whatever screen waits behind it: with the
    /// window shrunk over the Visualizer tab the loop takes its ordinary
    /// wait and skips the passes that find nothing, playing or paused. The
    /// tab is still only once a frame of it says so, and none is drawn here:
    /// a pause under the mini player left thirty frames a second for good.
    /// Grown back, the tab moves at its own pace again.
    #[test]
    fn the_mini_player_idles_over_the_visualizer_tab() {
        use crate::tui::app::NowTab;
        let mut gui = test_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.app.status = crate::player::PlayerStatus { playing: true, position: 47.0, duration: 252.0, ..Default::default() };
        gui.act(Act::Screen(Screen::NowPlaying));
        gui.act(Act::NowTab(2));
        assert_eq!(gui.app.now_tab(), NowTab::Visualizer);
        // The pace after a frame at that size, and whether the loop draws
        // with nothing happening.
        let paced = |gui: &mut Gui, w: u16, h: u16| {
            draw_sized(gui, w, h);
            gui.pending.clear();
            (next_wait(gui), moving(gui))
        };
        let (moves, idles) = ((Duration::from_millis(33), true), (POLL, false));
        assert_eq!(paced(&mut gui, 100, 30), moves, "the tab on screen, a song playing");
        assert_eq!(paced(&mut gui, 70, 20), idles, "the mini player over it");
        assert_eq!(paced(&mut gui, 100, 30), moves, "grown back");
        gui.app.status.playing = false;
        gui.app.status.paused = true;
        assert_eq!(paced(&mut gui, 70, 20), idles, "paused under the mini player");
        assert!(gui.app.drawing_audio(), "the picture has not said that it is still");
    }

    #[test]
    fn the_mini_player_wears_the_playing_cover() {
        let mut gui = test_gui();
        let mut playing = track("music/a.mp3", "Night Drive", 252.0);
        playing.metadata.album_art = Some("aa.jpeg".into());
        gui.app.now_playing = Some(playing);
        let png = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        gui.app.art.insert("aa.jpeg".into(), Some(crate::tui::art::decode(&bytes.into_inner()).unwrap()));

        let area = Rect { x: 0, y: 0, width: 70, height: 20 };
        let cover = mini::plan(&gui, area).mini.cover.expect("room for a cover");
        let mut terminal = Terminal::new(TestBackend::new(70, 20)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let lines = rows(&terminal);
        let row: String = lines[cover.y as usize].chars().skip(cover.x as usize).take(cover.width as usize).collect();
        assert!(row.chars().all(|c| "█▀▄".contains(c)), "the mosaic holds the cover's cells: {row:?}");

        // Grown back past the screens' size, the full player returns.
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let all = rows(&terminal).join("\n");
        assert!(all.contains("auto-dj"), "the bar is back:\n{all}");
        let first = mini::plan(&gui, area).mini.lines.remove(0).2;
        assert!(!all.contains(&first), "and the line is gone:\n{all}");
    }

    #[test]
    fn the_card_now_playing_and_the_mini_player_keep_a_cover_each() {
        // One encoded picture shared by the card and Now Playing meant every
        // switch between the two screens decoded and encoded the cover
        // again (performance audit #97); the mini player made three.
        use ratatui_image::picker::ProtocolType;
        let mut gui = test_gui();
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        let mut playing = track("music/a.mp3", "Night Drive", 252.0);
        playing.metadata.album_art = Some("aa.jpeg".into());
        gui.app.now_playing = Some(playing);
        // Larger than the thumbnail, so Now Playing's box decodes the source.
        let cover = image::RgbImage::from_fn(400, 400, |x, y| image::Rgb([x as u8, y as u8, 90]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        cover.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        gui.app.art.insert("aa.jpeg".into(), Some(crate::tui::art::decode(&bytes.into_inner()).unwrap()));

        let mut full = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let mut small = Terminal::new(TestBackend::new(70, 20)).unwrap();
        for _ in 0..3 {
            full.draw(|frame| render(frame, &mut gui)).unwrap();
            gui.act(Act::Screen(Screen::NowPlaying));
            full.draw(|frame| render(frame, &mut gui)).unwrap();
            gui.act(Act::Screen(Screen::Library));
            small.draw(|frame| render(frame, &mut gui)).unwrap();
        }
        let encodes = |slot: &Option<cover::Slot>| slot.as_ref().map(cover::Slot::encodes);
        assert_eq!(gui.app.graphics.encodes(), 1, "Now Playing's cover, once");
        assert_eq!(encodes(&gui.card), Some(1), "the card's, once");
        assert_eq!(encodes(&gui.mini_cover), Some(1), "the mini player's, once");
        let placed = |terminal: &Terminal<TestBackend>| {
            let cells = &terminal.backend().buffer().content;
            cells.iter().any(|cell| cell.symbol().contains('\u{10EEEE}'))
        };
        assert!(placed(&full) && placed(&small), "and each drew as pixels");
    }

    // ── The browser bar ─────────────────────────────────────────────────

    #[test]
    fn the_bar_gates_its_verbs_on_playable_rows() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        gui.queue_open = false;
        let text = draw(&mut gui).join("\n");
        for verb in ["▸ play", "+ queue all", "⇄ shuffle", "/ filter"] {
            assert!(text.contains(verb), "missing {verb:?}:\n{text}");
        }
        assert!(text.contains("3 items"), "the count skips the parent row:\n{text}");
        let lines = draw(&mut gui);
        let controls: String = lines[3].chars().skip(17).collect();
        assert!(
            controls.starts_with("/ filter"),
            "the filter leads the controls line: {:?}",
            lines[3]
        );

        // A listing of containers keeps a clean bar — no play button with
        // nothing to play; the filter stays, folders are findable too.
        gui.app.files.set(vec![
            Entry::Parent,
            Entry::Dir { label: "Ambient".into(), path: "music/Ambient".into() },
            Entry::Dir { label: "Jazz".into(), path: "music/Jazz".into() },
        ]);
        let text = draw(&mut gui).join("\n");
        assert!(!text.contains("▸ play"), "nothing playable, no play:\n{text}");
        assert!(!text.contains("+ queue all"), "got:\n{text}");
        assert!(text.contains("/ filter"), "the filter is always real:\n{text}");
    }

    #[test]
    fn the_filter_narrows_live_and_enter_keeps_it() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        gui.queue_open = false;
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        assert!(gui.app.filtering, "f opens the App's own prompt");
        for c in "au".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("1 of 3"), "the narrowed view never impersonates the whole:\n{text}");
        assert!(text.contains("Aurora"), "got:\n{text}");
        assert!(!text.contains("Night Drive"), "narrowed out:\n{text}");

        // Enter keeps the narrowed list; the bar wears the query as a chip
        // and the verbs act on what you see (clause 13).
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!gui.app.filtering, "typing is done");
        assert_eq!(gui.app.files.filter, "au", "the filter stands");
        gui.act(Act::BarPlay);
        assert_eq!(gui.app.queue.items.len(), 1, "what you see is what plays");
        assert_eq!(gui.app.queue.items[0].filepath, "music/b.mp3");

        // Esc clears the standing filter and the whole list returns.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(gui.app.files.filter.is_empty(), "Esc lets go of it");
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Night Drive"), "the whole list is back:\n{text}");
    }

    #[test]
    fn leaving_the_room_lets_go_of_the_filter() {
        // Changing screens with the prompt open (or a filter standing)
        // closes it and clears the value — a filter describes the list it
        // was typed against, and that list just left the screen.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        for c in "au".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(gui.app.filtering);
        gui.act(Act::Nav(SETTINGS_NAV));
        assert!(!gui.app.filtering, "the prompt closed with the room");
        assert!(gui.app.files.filter.is_empty(), "and the value went with it");

        // A standing (submitted) filter goes the same way.
        gui.act(Act::Nav(FILES_NAV));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(gui.app.files.filter, "a");
        gui.act(Act::Nav(ALBUMS_NAV));
        assert!(gui.app.files.filter.is_empty(), "the standing filter cleared too");
    }

    #[test]
    fn the_bar_back_walks_up_and_the_crumb_leads() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.path = "music".into();
        let lines = draw(&mut gui);
        assert!(lines[2].contains("◂"), "somewhere to go, so the way out shows: {:?}", lines[2]);
        assert!(lines[2].contains("Files ▸ music"), "got: {:?}", lines[2]);
        gui.act(Act::BarBack);
        assert!(
            gui.pending.iter().any(|e| matches!(e, Effect::Api(worker::ApiCmd::Browse { .. }))),
            "back asks for the parent listing: {:?}",
            gui.pending
        );

        gui.app.path = String::new();
        gui.app.files.loading = false;
        gui.pending.clear();
        let lines = draw(&mut gui);
        assert!(!lines[2].contains("◂"), "at the root there is nowhere to go: {:?}", lines[2]);
    }

    /// Back stands only where Files has somewhere to go (Q-S2-1): a
    /// one-library server's top is its library, so at "music" line one
    /// starts with the crumb at the room's left and nothing answers back
    /// there; below it back stands, and at the top too while a stranded
    /// trail column waits for back to drain it. A peer serving one library
    /// shows none at its top either. Guards the dead back on the screen
    /// most one-library servers open on, which `step_out` refused.
    #[test]
    fn a_one_library_servers_top_shows_no_back_in_either_face() {
        let _en = crate::setup::tests::in_locale("en");
        let line_one = |gui: &mut Gui| draw(gui)[2].chars().skip(17).collect::<String>();
        let back = Position { x: 17, y: 2 };
        for peer in [false, true] {
            let mut gui = browsing_gui();
            gui.queue_open = false;
            gui.app.libraries = vec!["music".into()];
            if peer {
                gui.app.session.peer = Some(("Friend".into(), 7));
            }
            let tail = if peer { " · read-only" } else { "" };
            let case = if peer { "a peer's" } else { "the own server's" };

            gui.app.path = "music".into();
            let line = line_one(&mut gui);
            assert!(line.starts_with(&format!("Files ▸ music{tail}")), "{case} top: no back: {line:?}");
            assert_ne!(gui.ui.hit(back), Some(Act::BarBack), "{case} top: nothing answers back");

            gui.app.path = "music/Ambient".into();
            let line = line_one(&mut gui);
            assert!(line.starts_with(&format!("◂ Files ▸ music/Ambient{tail}")), "{case} folder: {line:?}");
            assert_eq!(gui.ui.hit(back), Some(Act::BarBack), "{case} folder: back");
        }

        // A trail column stranded at the top: back stands, and drains it.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.libraries = vec!["music".into()];
        gui.app.path = "music".into();
        let stranded = vec![Entry::Dir { label: "Jazz".into(), path: "music/Jazz".into() }];
        gui.app.files.trail.push(crate::tui::app::Trail { entries: stranded, chosen: 0 });
        assert!(line_one(&mut gui).starts_with("◂ Files ▸ music"), "a trail to drain");
        gui.act(Act::BarBack);
        assert!(gui.app.files.trail.is_empty(), "back drained it");
        assert!(line_one(&mut gui).starts_with("Files ▸ music"), "and goes with it");
    }

    /// Back and Enter bring Files' held cursor into view (Q-S2-2): Enter
    /// into a folder lands on its first row, and ◂, h or Backspace out of
    /// it on the row it came through, each on screen, where the list used
    /// to keep the old scroll and leave the cursor off it. Enter with the
    /// cursor stowed does nothing and h at the browse root goes nowhere,
    /// and neither scrolls. Guards a key acting on a row nobody sees, and
    /// a key that did nothing moving the list. Files' egui face windows the
    /// same view, so this holds for both faces.
    #[test]
    fn back_and_enter_bring_files_cursor_into_view_in_either_face() {
        use crate::api::types::{DirEntry, DirListing};
        let _en = crate::setup::tests::in_locale("en");
        let key = |gui: &mut Gui, code: KeyCode| {
            handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        };
        let folders = |n: usize| -> Vec<Entry> {
            let folder = |i: usize| Entry::Dir { label: format!("Folder {i:02}"), path: format!("music/Folder {i:02}") };
            std::iter::once(Entry::Parent).chain((0..n).map(folder)).collect()
        };
        // The cursor's row is among the rows drawn under the bar.
        let on_view = |gui: &mut Gui| {
            let rows = draw(gui);
            let at = gui.app.files.state.selected().expect("a cursor");
            let label = gui.app.files.entries[at].label().to_string();
            rows[5..].iter().any(|row| row.contains(&label))
        };
        // Enter on "Folder 30" with the cursor held there, and its listing.
        let drill = |gui: &mut Gui| {
            assert!(gui.files_view.held);
            key(gui, KeyCode::Enter);
            assert_eq!(gui.app.path, "music/Folder 30");
            let inner = (0..40).map(|i| DirEntry { name: format!("Inner {i:02}") }).collect();
            let listing = DirListing { path: "/music/Folder 30".into(), directories: inner, files: vec![] };
            let effects = gui.app.apply_event(gui.app.listed(listing));
            gui.pend(effects);
        };

        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.path = "music".into();
        gui.app.files.set(folders(40));
        gui.app.files.state.select(Some(31));
        gui.files_view.pick_up();
        assert!(on_view(&mut gui), "picked up on Folder 30, far down");
        assert!(gui.files_view.scroll > 1, "the list scrolled to it: {}", gui.files_view.scroll);
        drill(&mut gui);
        assert_eq!(gui.app.files.state.selected(), Some(1), "the folder's first row");
        assert!(on_view(&mut gui), "Enter into a folder: its cursor on view");
        for how in ["h", "Backspace", "\u{25c2}"] {
            match how {
                "h" => key(&mut gui, KeyCode::Char('h')),
                "Backspace" => key(&mut gui, KeyCode::Backspace),
                _ => {
                    gui.act(Act::BarBack);
                }
            }
            assert_eq!(gui.app.path, "music", "{how}: out");
            assert_eq!(gui.app.files.state.selected(), Some(31), "{how}: on the row it came through");
            assert!(on_view(&mut gui), "{how}: the held cursor on view");
            drill(&mut gui);
            assert!(on_view(&mut gui), "{how}, then Enter: on view");
        }

        // A one-library server's top, its rows held off view.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.libraries = vec!["music".into()];
        gui.app.path = "music".into();
        gui.app.files.set(folders(40)[1..].to_vec());
        gui.app.files.state.select(Some(2));
        gui.files_view.scroll = 15;
        draw(&mut gui);
        key(&mut gui, KeyCode::Enter);
        assert_eq!(gui.app.path, "music", "stowed: Enter does nothing");
        draw(&mut gui);
        assert_eq!(gui.files_view.scroll, 15, "and nothing scrolls");
        gui.files_view.held = true;
        key(&mut gui, KeyCode::Char('h'));
        assert_eq!(gui.app.path, "music", "h at the browse root goes nowhere");
        draw(&mut gui);
        assert_eq!(gui.files_view.scroll, 15, "and nothing scrolls");
    }

    /// A drill or a climb by the pointer shuts the filter's prompt
    /// (Q-S2-5, browser-top-bar clause 24): with the prompt open, a press
    /// on a folder, on `..` and on ◂ each leave it shut, its value gone and
    /// line two at rest; a press on a track plays and leaves the prompt as
    /// it was. Guards the next `p`, `a` or `h` typed into a prompt left
    /// open, empty, on a listing it was never typed against.
    #[test]
    fn a_drill_or_a_climb_by_the_pointer_closes_the_filters_prompt() {
        use crate::api::types::{DirEntry, DirListing};
        let _en = crate::setup::tests::in_locale("en");
        let typing = |gui: &mut Gui, text: &str| {
            gui.act(Act::BarFilter);
            for c in text.chars() {
                handle_key(gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            }
            assert!(gui.app.filtering && gui.app.files.filter == text, "the prompt open on {text:?}");
        };
        let shut = |gui: &mut Gui, how: &str| {
            assert!(!gui.app.filtering, "{how}: the prompt shut");
            assert!(gui.app.files.filter.is_empty(), "{how}: its value gone");
            let line_two: String = draw(gui)[3].chars().skip(17).collect();
            assert!(line_two.starts_with("/ filter"), "{how}: line two at rest: {line_two:?}");
        };
        // A press on the row that reads `label`.
        let open = |gui: &mut Gui, label: &str| {
            let at = gui.app.files.entries.iter().position(|e| e.label() == label).unwrap();
            gui.act(Act::PaneRow(List::Files, at, RowVerb::Open));
        };
        // A press on Ambient, and its listing.
        let into_ambient = |gui: &mut Gui| {
            open(gui, "Ambient");
            assert_eq!(gui.app.path, "music/Ambient");
            let drift = vec![DirEntry { name: "Drift".into() }];
            let listing = DirListing { path: "/music/Ambient".into(), directories: drift, files: vec![] };
            let effects = gui.app.apply_event(gui.app.listed(listing));
            gui.pend(effects);
        };

        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.path = "music".into();
        typing(&mut gui, "amb");
        into_ambient(&mut gui);
        shut(&mut gui, "a press on a folder");

        typing(&mut gui, "dr");
        open(&mut gui, "..");
        assert_eq!(gui.app.path, "music");
        shut(&mut gui, "a press on `..`");

        into_ambient(&mut gui);
        typing(&mut gui, "dr");
        gui.act(Act::BarBack);
        assert_eq!(gui.app.path, "music");
        shut(&mut gui, "a press on back");

        typing(&mut gui, "au");
        open(&mut gui, "Aurora");
        assert_eq!(gui.app.queue.items.len(), 1, "the track plays");
        assert!(gui.app.filtering && gui.app.files.filter == "au", "and the prompt stays as it was");
    }

    /// A filter that leaves only the way out says nothing matched (Q-S2-3,
    /// browser-top-bar clause 30): below a library's root `..` survives
    /// every filter, so one that matches nothing leaves it alone on the
    /// first row — and the empty words stand dim on the row under it, with
    /// "0 of 3" on line one, while typing and once the filter stands. At a
    /// root with no `..` the empty list says so on its first row, as
    /// before. Guards a lone `..` read as a list.
    #[test]
    fn a_filter_that_leaves_only_the_way_out_says_nothing_matched_in_either_face() {
        let _en = crate::setup::tests::in_locale("en");
        let empty = t!("gui.files.empty").to_string();
        let key = |gui: &mut Gui, code: KeyCode| {
            handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        };
        let filter = |gui: &mut Gui| {
            gui.act(Act::BarFilter);
            for c in "zzz".chars() {
                key(gui, KeyCode::Char(c));
            }
        };
        // The room's rows, drawn: line one is row 2, the list's first row 5.
        let room = |gui: &mut Gui| {
            let b = draw_buffer(gui);
            let c = gui.room_rect();
            let rows: Vec<String> =
                (0..b.area.height).map(|y| (c.x..c.right()).map(|x| b[(x, y)].symbol()).collect()).collect();
            (b, rows)
        };
        let alone = |gui: &mut Gui, how: &str| {
            let (b, rows) = room(gui);
            assert!(rows[2].contains("0 of 3"), "{how}: line one counts none: {:?}", rows[2]);
            assert_eq!(rows[5].trim(), "..", "{how}: the way out on the first row");
            assert!(rows[6].starts_with(&empty), "{how}: the empty words under it: {:?}", rows[6]);
            assert_eq!(b[(17, 6)].fg, th().dim, "{how}: dim");
        };

        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.path = "music".into();
        filter(&mut gui);
        alone(&mut gui, "typing");
        key(&mut gui, KeyCode::Enter);
        assert!(!gui.app.filtering && gui.app.files.filter == "zzz", "the filter stands");
        alone(&mut gui, "standing");

        // A root has no `..`: the empty list says so on its first row.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        let rows = gui.app.files.entries[1..].to_vec();
        gui.app.files.set(rows);
        filter(&mut gui);
        let (_, rows) = room(&mut gui);
        assert!(rows[5].starts_with(&empty), "the empty list: {:?}", rows[5]);
        assert!(rows[6].trim().is_empty(), "and nothing under it: {:?}", rows[6]);
    }

    /// While a folder lists, line one counts nothing (Q-S2-4): a drill
    /// empties the pane before its reply, and "0 items" said the folder was
    /// empty. The own server's line, the door's and a peer's crumb each
    /// draw no count until the listing lands — the own server's crumb
    /// running to where the count would have ended, one cell in, and cut
    /// there — nor "n of m" with the filter opened meanwhile; then the
    /// count is back. Guards a folder read as empty while its rows are on
    /// the way. Files' egui face reads the same count.
    #[test]
    fn while_a_folder_lists_line_one_counts_nothing_in_either_face() {
        use crate::api::types::{DirEntry, DirListing};
        let _en = crate::setup::tests::in_locale("en");
        let one = discover::plural("gui.files.items", 1);
        // Line one, in the room's columns.
        let line_one = |gui: &mut Gui| {
            let rows = draw(gui);
            let c = gui.room_rect();
            rows[2].chars().skip(usize::from(c.x)).take(usize::from(c.width)).collect::<String>()
        };
        // A press on the folder at `row`: Files lists it.
        let drill = |gui: &mut Gui, row: usize| {
            gui.act(Act::PaneRow(List::Files, row, RowVerb::Open));
            assert!(gui.app.files.loading && gui.app.files.entries.is_empty(), "the folder lists");
        };
        // Its listing lands: one folder under `..`.
        let land = |gui: &mut Gui| {
            let path = format!("/{}", gui.app.path);
            let listing = DirListing { path, directories: vec![DirEntry { name: "Drift".into() }], files: vec![] };
            let effects = gui.app.apply_event(gui.app.listed(listing));
            gui.pend(effects);
        };

        // The own server's line at 47 cells, into a folder whose crumb is cut.
        let long = "music/The Long Way Round, Recorded Live at the Harbour";
        let mut gui = browsing_gui();
        gui.queue_open = true;
        gui.app.path = "music".into();
        gui.app.files.set(vec![Entry::Parent, Entry::Dir { label: "The Long Way Round".into(), path: long.into() }]);
        drill(&mut gui, 1);
        let line = line_one(&mut gui);
        let crumb = clip_lead(&format!("Files {} {long}", forward_glyph()), 44);
        assert_eq!(line.trim_end(), format!("{} {crumb}", back_glyph()), "no count, the crumb cut one cell in");
        assert_eq!(crate::kit::width(line.trim_end()), 46);
        gui.act(Act::BarFilter);
        assert!(!line_one(&mut gui).contains(" of "), "nor n of m with the filter open");
        gui.act(Act::BarClear);
        land(&mut gui);
        assert!(line_one(&mut gui).trim_end().ends_with(&one), "the listing landed: the count is back");

        // The door's line.
        let mut gui = ytdl_here::tests::files_gui(1);
        drill(&mut gui, 1);
        let line = line_one(&mut gui);
        assert!(line.contains(&*t!("gui.ytdl.door")) && !line.contains("item"), "the door's line, no count: {line:?}");
        land(&mut gui);
        let line = line_one(&mut gui);
        assert!(line.contains(&*t!("gui.ytdl.door")) && line.trim_end().ends_with(&one), "the count is back: {line:?}");

        // A peer's crumb.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        gui.app.session.peer = Some(("Friend".into(), 7));
        gui.app.path = "music".into();
        drill(&mut gui, 1);
        let line = line_one(&mut gui);
        assert!(line.contains("music/Ambient \u{b7} read-only") && !line.contains("item"), "a peer's, no count: {line:?}");
        land(&mut gui);
        assert!(line_one(&mut gui).trim_end().ends_with(&one), "the count is back");
    }

    #[test]
    fn a_drill_lets_go_of_the_filter() {
        // Clause 24: a filter describes the list it was typed against.
        let mut gui = browsing_gui();
        gui.queue_open = false;
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        for c in "amb".chars() {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(gui.app.files.filter, "amb");
        // The narrowed list holds the one folder; Enter opens it.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let effects = gui.app.apply_event(gui.app.listed(crate::api::types::DirListing {
            path: "/music/Ambient".into(),
            directories: vec![],
            files: vec![],
        }));
        gui.pend(effects);
        assert!(
            gui.app.files.filter.is_empty(),
            "the drill let go of the filter: {:?}",
            gui.app.files.filter
        );
    }

    // ── The sonic path room ─────────────────────────────────────────────

    /// A connected App that can plot paths, standing in the sonic room.
    fn sonic_gui() -> Gui {
        let mut gui = test_gui();
        gui.app.connected = true;
        gui.app.capabilities.discovery_path = true;
        gui.active = SONIC_NAV;
        gui.app.tab = Tab::SonicPath;
        gui
    }

    fn stop(path: &str, artist: &str, title: &str, t: f64, similarity: f64) -> crate::api::types::JourneyStop {
        crate::api::types::JourneyStop {
            filepath: path.to_string(),
            t,
            similarity,
            metadata: TrackMetadata {
                artist: Some(artist.to_string()),
                title: Some(title.to_string()),
                ..TrackMetadata::default()
            },
        }
    }

    #[test]
    fn the_sonic_room_rides_the_pings_flag() {
        let _en = crate::setup::tests::in_locale("en");
        // Without the capability the row is absent and its digit is dead —
        // and the rooms that don't come and go keep their digits.
        let mut gui = test_gui();
        gui.app.connected = true;
        let text = draw(&mut gui).join("\n");
        assert!(!text.contains("Sonic path"), "got:\n{text}");
        gui.act(Act::Nav(SONIC_NAV));
        assert_ne!(gui.active, SONIC_NAV, "a dead digit goes nowhere");

        gui.app.capabilities.discovery_path = true;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Sonic path"), "got:\n{text}");
        gui.act(Act::Nav(SONIC_NAV));
        assert_eq!(gui.active, SONIC_NAV);
    }

    /// A Gui with every room the nav can show: the sonic room, Discover,
    /// and Add YouTube under its gates (Add torrent always shows) —
    /// Settings up.
    fn every_room_gui() -> Gui {
        let mut gui = ytdl::tests::seated(1);
        gui.app.capabilities.discovery_path = true;
        gui.app.capabilities.discovery = true;
        gui.app.capabilities.discovery_taste = 1;
        gui
    }

    /// [`every_room_gui`] with the Peer recs room's four flags as well: all
    /// six tools show (peer-recs contract §1.1).
    fn six_tools_gui() -> Gui {
        let mut gui = every_room_gui();
        gui.app.capabilities.discovery_p2p = true;
        gui.app.capabilities.discovery_taste = 3;
        gui.app.capabilities.discovery_p2p_peers = 1;
        gui
    }

    fn draw_sized(gui: &mut Gui, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        rows(&terminal)
    }

    /// The two Add rooms close the TOOLS group, after Discover and Peer
    /// recs — with all six tools, Add torrent on 19 and Add YouTube on 20.
    /// The tools pack: a hidden room's line goes to the rooms under it, so
    /// the group never shows a hole. Where Settings, on the content's last
    /// row, would meet the last of them, the rooms rise only as far as they
    /// must: into the blank under Search first, then over the TOOLS heading,
    /// then over the LIBRARY heading, and with six tools at the floor into
    /// row 1, Files and Search with them (peer-recs contract §1.1) —
    /// Settings alone below them at every size from the 100 × 24 floor, the
    /// footer on or off, whichever rooms show.
    #[test]
    fn the_add_rooms_close_tools_and_rise_clear_of_settings() {
        let _en = crate::setup::tests::in_locale("en");
        // The tools each case shows: the five before Peer recs; a server
        // with no sonic path and no Discover; Auto DJ with Add torrent
        // alone; Discover without the sonic path, risen into its line; and
        // all six.
        let kinds: [&[&str]; 5] = [
            &["Auto DJ", "Sonic path", "Discover", "Add torrent", "Add YouTube"],
            &["Auto DJ", "Add torrent", "Add YouTube"],
            &["Auto DJ", "Add torrent"],
            &["Auto DJ", "Discover", "Add torrent", "Add YouTube"],
            &["Auto DJ", "Sonic path", "Discover", "Peer recs", "Add torrent", "Add YouTube"],
        ];
        // Height, footer → Settings' row, and the lines the rooms rise for
        // each kind: only where the last tool would reach Settings.
        let sizes: [(u16, bool, u16, [u16; 5]); 10] = [
            (24, true, 17, [3, 1, 0, 2, 4]),
            (24, false, 18, [2, 0, 0, 1, 3]),
            (25, true, 18, [2, 0, 0, 1, 3]),
            (25, false, 19, [1, 0, 0, 0, 2]),
            (26, true, 19, [1, 0, 0, 0, 2]),
            (26, false, 20, [0, 0, 0, 0, 1]),
            (27, true, 20, [0, 0, 0, 0, 1]),
            (27, false, 21, [0, 0, 0, 0, 0]),
            (30, true, 23, [0, 0, 0, 0, 0]),
            (30, false, 24, [0, 0, 0, 0, 0]),
        ];
        // LIBRARY, Albums, Most played, TOOLS and the first tool's line —
        // by the lines risen. The other tools follow on the next lines.
        let lines = |rise: u16| -> [Option<u16>; 5] {
            match rise {
                0 => [Some(5), Some(6), Some(13), Some(14), Some(15)],
                1 => [Some(4), Some(5), Some(12), Some(13), Some(14)],
                2 => [Some(4), Some(5), Some(12), None, Some(13)],
                3 => [None, Some(4), Some(11), None, Some(12)],
                _ => [None, Some(3), Some(10), None, Some(11)],
            }
        };
        let every = ["Auto DJ", "Sonic path", "Discover", "Peer recs", "Add torrent", "Add YouTube"];
        for (k, tools) in kinds.into_iter().enumerate() {
            for (height, footer, settings, rises) in sizes {
                let rise = rises[k];
                let mut gui = every_room_gui();
                if !tools.contains(&"Sonic path") {
                    gui.app.capabilities.discovery_path = false;
                }
                if !tools.contains(&"Discover") {
                    gui.app.capabilities.discovery_taste = 0;
                }
                if !tools.contains(&"Add YouTube") {
                    gui.app.libraries.clear();
                }
                if tools.contains(&"Peer recs") {
                    gui.app.capabilities.discovery_p2p = true;
                    gui.app.capabilities.discovery_taste = 3;
                    gui.app.capabilities.discovery_p2p_peers = 1;
                }
                gui.config.gui.key_hints = footer;
                gui.ui.key_hints = footer;
                let rows = draw_sized(&mut gui, 100, height);
                let all = rows.join("\n");
                let nav = |y: u16| rows[y as usize].chars().take(15).collect::<String>().replace('▸', "").trim().to_string();
                let size = format!("100×{height}, footer {footer}, tools {tools:?}");
                // Files and Search on 2 and 3, or on 1 and 2 at the fourth
                // line risen.
                let top = u16::from(rise == 4);
                assert_eq!((nav(2 - top).as_str(), nav(3 - top).as_str()), ("Files", "Search"), "{size}:\n{all}");
                assert_eq!(nav(1).is_empty(), rise < 4, "{size}: row 1 is the last to give way:\n{all}");
                assert_eq!(nav(4).is_empty(), rise == 0, "{size}: the blank under Search gives way first:\n{all}");
                let [library, albums, most, heading, first] = lines(rise);
                for (label, want) in [("LIBRARY", library), ("Albums", albums), ("Most played", most), ("TOOLS", heading)] {
                    assert_eq!((2..settings).find(|&y| nav(y) == label), want, "{size}: {label}:\n{all}");
                }
                // The tools shown, packed under Auto DJ; the hidden nowhere.
                let first = first.unwrap();
                for (n, label) in tools.iter().enumerate() {
                    assert_eq!(nav(first + n as u16), *label, "{size}: {label} on r{}:\n{all}", first + n as u16);
                }
                for label in every.iter().filter(|label| !tools.contains(label)) {
                    assert!((0..height).all(|y| nav(y) != *label), "{size}: {label} hidden:\n{all}");
                }
                let last = first + tools.len() as u16 - 1;
                assert!(last < settings, "{size}: the last tool above Settings:\n{all}");
                assert!((last + 1..settings).all(|y| nav(y).is_empty()), "{size}: nothing between the tools and Settings:\n{all}");
                assert_eq!(nav(settings), "Settings", "{size}: Settings on the content's last row:\n{all}");
                assert_eq!(settings + 1, bar::top(Rect::new(0, 0, 100, height), footer), "{size}: the bar right under it");
                for y in settings..height {
                    let room = every.iter().find(|label| nav(y).contains(*label));
                    assert!(room.is_none(), "{size}: {room:?} on Settings' row or under it, r{y}:\n{all}");
                }
                // Each Add row is its room's click target where it stands.
                let at = |label: &str| first + tools.iter().position(|l| *l == label).unwrap() as u16;
                let hit = |y: u16| gui.ui.hit(ratatui::layout::Position { x: 3, y });
                assert_eq!(hit(at("Add torrent")), Some(Act::Nav(TORRENT_NAV)), "{size}");
                if tools.contains(&"Add YouTube") {
                    assert_eq!(hit(at("Add YouTube")), Some(Act::Nav(YOUTUBE_NAV)), "{size}");
                }
                if tools.contains(&"Peer recs") {
                    assert_eq!(hit(at("Peer recs")), Some(Act::Nav(PEER_RECS_NAV)), "{size}");
                }
            }
        }
    }

    /// The rooms past the digits are the pointer's and their letters': the
    /// rooms with digits keep them, neither Add room has a digit or a
    /// letter of its own, and the Peer recs room, last in the array,
    /// answers `R` alone (peer-recs contract §1.1). Each key is pressed
    /// from a fresh Settings: Search's query box, open after `7`, would
    /// take the next as text.
    #[test]
    fn the_rooms_past_the_digits_take_no_digit() {
        assert_eq!(
            (NAV[TORRENT_NAV], NAV[YOUTUBE_NAV], NAV[PEER_RECS_NAV]),
            (NavId::Torrent, NavId::YouTube, NavId::PeerRecs)
        );
        assert_eq!(NAV.len(), PEER_RECS_NAV + 1);
        assert!(nav::TOOLS.iter().position(|&i| i == PEER_RECS_NAV) == Some(3), "drawn under Discover");
        assert_eq!(NAV[..9], [
            NavId::Files,
            NavId::Albums,
            NavId::Artists,
            NavId::Genres,
            NavId::Recent,
            NavId::Playlists,
            NavId::Search,
            NavId::Settings,
            NavId::Sonic,
        ], "the digits' rooms");
        for (i, c) in ('1'..='9').enumerate() {
            let mut gui = six_tools_gui();
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            assert_eq!((gui.screen, gui.active), (Screen::Library, i), "{c} opens {:?}", NAV[i]);
        }
        // The shell's letters and signs, each still the room or the act it
        // was: none opens an Add room, and only `R` the Peer recs room.
        for c in "DGRAy/pnsrmhaNPt0 -+=".chars() {
            let mut gui = six_tools_gui();
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            assert!(!matches!(gui.active, TORRENT_NAV | YOUTUBE_NAV), "{c:?} opened {:?}", NAV[gui.active]);
            assert_eq!(gui.active == PEER_RECS_NAV, c == 'R', "{c:?} opened {:?}", NAV[gui.active]);
        }
        let mut gui = six_tools_gui();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('D'), KeyModifiers::NONE));
        assert_eq!(gui.active, DJ_NAV, "D is still Auto DJ's");
        let mut gui = six_tools_gui();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('G'), KeyModifiers::NONE));
        assert_eq!(gui.active, DISCOVER_NAV, "G is still Discover's");
        let mut gui = six_tools_gui();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        assert_eq!(gui.active, PEER_RECS_NAV, "R is the Peer recs room's");
    }

    /// Clicking each Add row opens its room as the active nav room — from
    /// Manage servers too, which lets go — and Settings keeps TORRENTS to
    /// the torrent switch alone: no doorway.
    #[test]
    fn the_add_rows_open_their_rooms_and_settings_keep_the_switch_alone() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = every_room_gui();
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(rows[12].contains("TORRENTS") && rows[13].contains("[✓] Ask what to do with torrents"), "{all}");
        assert!(rows[15].contains("DISPLAY") && rows[16].contains("Keyboard hints"), "{all}");
        assert!(!all.contains("Add a torrent") && !all.contains("Add from YouTube") && !all.contains("ADD MUSIC"), "{all}");
        assert_eq!(gui.ui.hit(ratatui::layout::Position { x: 20, y: 13 }), Some(Act::Row(ROW_ASK)));
        assert_eq!(gui.ui.hit(ratatui::layout::Position { x: 20, y: 16 }), Some(Act::Row(ROW_HINTS)));
        for (y, room) in [(18, TORRENT_NAV), (19, YOUTUBE_NAV)] {
            let mut gui = every_room_gui();
            servers::open_room(&mut gui);
            draw(&mut gui);
            let row = gui.ui.hit(ratatui::layout::Position { x: 4, y }).expect("a click target");
            assert_eq!(row, Act::Nav(room));
            gui.act(row);
            assert_eq!((gui.screen, gui.active, gui.settings_room), (Screen::Library, room, None), "r{y}");
            let rows = draw(&mut gui);
            assert!(rows[y as usize].starts_with(&format!(" {} ", forward_glyph())), "the row lit:\n{}", rows[y as usize]);
        }
    }

    /// Every language's Add rows fit the nav's 12 cells (x3–x14, or `▸ `
    /// and the label from x1 while active), and each still says add — the
    /// word, or the add sign where no word fits — never the bare source,
    /// which would read as a place to browse.
    #[test]
    fn the_add_labels_fit_the_nav_column_in_every_locale() {
        for code in ["en", "de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"] {
            for key in ["gui.nav.add_torrent", "gui.nav.add_youtube"] {
                let label = t!(key, locale = code);
                assert!(!label.is_empty() && crate::kit::width(&label) <= 12, "{code}: {key} is {label:?}");
                let bare = ["torrent", "торрент", "youtube"].contains(&label.to_lowercase().as_str());
                assert!(!bare, "{code}: {key} is the bare source {label:?}");
            }
        }
    }

    // ── The Peer recs room in the shell (peer-recs contract §1.1, §1.8) ─

    /// The sixth tool at every floor, as DS §1.1's table draws it: with all
    /// six at 100 × 24 and key hints on, the rooms rise a fourth line, into
    /// row 1 under the top tabs — Files there, Search on 2, the rule `│`
    /// still from row 2 — and everywhere else as before.
    #[test]
    fn the_nav_column_at_every_floor_with_six_tools() {
        let _en = crate::setup::tests::in_locale("en");
        let tools = ["Auto DJ", "Sonic path", "Discover", "Peer recs", "Add torrent", "Add YouTube"];
        let library =
            ["Albums", "Artists", "Genres", "Recent", "Rated", "Playlists", "Last played", "Most played"];
        // Height, footer → the lines risen and Settings' row.
        let sizes: [(u16, bool, u16, u16); 10] = [
            (24, true, 4, 17),
            (24, false, 3, 18),
            (25, true, 3, 18),
            (25, false, 2, 19),
            (26, true, 2, 19),
            (26, false, 1, 20),
            (27, true, 1, 20),
            (27, false, 0, 21),
            (30, true, 0, 23),
            (30, false, 0, 24),
        ];
        // By the lines risen: Files' row, the LIBRARY heading, Albums' row,
        // the TOOLS heading and Auto DJ's row (DS §1.1's table).
        let rows_at = |rise: u16| -> (u16, Option<u16>, u16, Option<u16>, u16) {
            match rise {
                0 => (2, Some(5), 6, Some(14), 15),
                1 => (2, Some(4), 5, Some(13), 14),
                2 => (2, Some(4), 5, None, 13),
                3 => (2, None, 4, None, 12),
                _ => (1, None, 3, None, 11),
            }
        };
        let rises: Vec<u16> = sizes.iter().map(|size| size.2).collect();
        assert_eq!(rises, [4, 3, 3, 2, 2, 1, 1, 0, 0, 0], "the rise only at the floor with hints on");
        for (height, footer, rise, settings) in sizes {
            let mut gui = six_tools_gui();
            gui.config.gui.key_hints = footer;
            gui.ui.key_hints = footer;
            let rows = draw_sized(&mut gui, 100, height);
            let all = rows.join("\n");
            let nav = |y: u16| rows[y as usize].chars().take(15).collect::<String>().replace('▸', "").trim().to_string();
            let size = format!("100×{height}, footer {footer}");
            let (files, library_y, albums, tools_y, first) = rows_at(rise);
            assert_eq!((nav(files).as_str(), nav(files + 1).as_str()), ("Files", "Search"), "{size}:\n{all}");
            for (n, label) in library.iter().enumerate() {
                assert_eq!(nav(albums + n as u16), *label, "{size}: {label}:\n{all}");
            }
            for (label, want) in [("LIBRARY", library_y), ("TOOLS", tools_y)] {
                assert_eq!((0..height).find(|&y| nav(y) == label), want, "{size}: {label}:\n{all}");
            }
            for (n, label) in tools.iter().enumerate() {
                assert_eq!(nav(first + n as u16), *label, "{size}: {label}:\n{all}");
            }
            let last = first + tools.len() as u16 - 1;
            assert!((last + 1..settings).all(|y| nav(y).is_empty()), "{size}: nothing above Settings:\n{all}");
            assert_eq!(nav(settings), "Settings", "{size}:\n{all}");
            // The rule runs from row 2 at every rise: row 1 has none.
            assert_ne!(rows[1].chars().nth(15), Some('│'), "{size}: no rule on row 1:\n{all}");
            assert_eq!(rows[2].chars().nth(15), Some('│'), "{size}: the rule from row 2:\n{all}");
            // Files is its row's click target where it stands, row 1 at the
            // fourth rise, and so is Peer recs.
            let hit = |y: u16| gui.ui.hit(Position { x: 3, y });
            assert_eq!(hit(files), Some(Act::Nav(FILES_NAV)), "{size}");
            assert_eq!(hit(first + 3), Some(Act::Nav(PEER_RECS_NAV)), "{size}");
            if rise < 4 {
                assert_eq!(hit(1), None, "{size}: row 1 holds nothing below the fourth rise");
            }
        }
    }

    /// Where `nav::lines` counts a line is where the cells draw it and take
    /// its press, at every height from the floor's 24 rows to 30, key hints
    /// on and off: with all six tools and the DJ armed, with the two tools no
    /// gate hides, and as a peer's guest, whose LIBRARY group keeps four
    /// rooms and leaves the other lines blank while its tools pack. The rows
    /// are the rise's own table (DS §1.1's), written out here; every cell of
    /// the column, and every press on it, is the one its line says. The
    /// window's face draws the column from these lines, and one counted a row
    /// off the cells would stand a room where a terminal opens another.
    #[test]
    fn nav_lines_are_the_rows_the_cells_draw_at_every_height_and_footer() {
        let _en = crate::setup::tests::in_locale("en");
        const HOST: &str = "http://host:3000";
        struct Session {
            name: &'static str,
            seat: fn() -> Gui,
            /// The room up, and whether the DJ is armed.
            active: usize,
            armed: bool,
            /// The tools shown, and how many of the LIBRARY group's rooms.
            tools: &'static [usize],
            library: usize,
            /// The lines the rooms rise at 24 to 30 rows: key hints on, off.
            rises: [(u16, u16); 7],
        }
        let sessions = [
            Session {
                name: "all six tools, the DJ armed",
                seat: || {
                    let mut gui = six_tools_gui();
                    gui.app.dj_server = Some(HOST.into());
                    gui
                },
                active: DJ_NAV,
                armed: true,
                tools: &[DJ_NAV, SONIC_NAV, DISCOVER_NAV, PEER_RECS_NAV, TORRENT_NAV, YOUTUBE_NAV],
                library: 8,
                rises: [(4, 3), (3, 2), (2, 1), (1, 0), (0, 0), (0, 0), (0, 0)],
            },
            Session {
                name: "the two tools no gate hides",
                seat: || {
                    let mut gui = every_room_gui();
                    gui.app.capabilities.discovery_path = false;
                    gui.app.capabilities.discovery_taste = 0;
                    gui.app.libraries.clear();
                    gui
                },
                active: FILES_NAV,
                armed: false,
                tools: &[DJ_NAV, TORRENT_NAV],
                library: 8,
                rises: [(0, 0); 7],
            },
            Session {
                name: "a peer's guest",
                seat: || {
                    let mut gui = six_tools_gui();
                    gui.app.session.peer = Some((HOST.into(), 7));
                    gui
                },
                active: SETTINGS_NAV,
                armed: false,
                tools: &[DJ_NAV, SONIC_NAV, TORRENT_NAV],
                library: 4,
                rises: [(1, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
            },
        ];
        // The LIBRARY group's rooms top to bottom: a peer's are the first four.
        let library =
            [ALBUMS_NAV, ARTISTS_NAV, GENRES_NAV, RECENT_NAV, RATED_NAV, PLAYLISTS_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV];
        for session in &sessions {
            for (height, (hinted, plain)) in (24u16..).zip(session.rises) {
                for (footer, rise) in [(true, hinted), (false, plain)] {
                    let size = format!("{}, 100×{height}, footer {footer}", session.name);
                    let mut gui = (session.seat)();
                    gui.active = session.active;
                    gui.config.gui.key_hints = footer;
                    gui.ui.key_hints = footer;
                    // Settings on the content's last row, the bar under it.
                    let settings = height - 6 - u16::from(footer);
                    let (files, library_y, albums, tools_y, first) = match rise {
                        0 => (2, Some(5), 6, Some(14), 15),
                        1 => (2, Some(4), 5, Some(13), 14),
                        2 => (2, Some(4), 5, None, 13),
                        3 => (2, None, 4, None, 12),
                        _ => (1, None, 3, None, 11),
                    };
                    let mut rooms = vec![(FILES_NAV, files), (SEARCH_NAV, files + 1), (SETTINGS_NAV, settings)];
                    rooms.extend(library.into_iter().take(session.library).zip(albums..));
                    rooms.extend(session.tools.iter().copied().zip(first..));
                    // In the cells' order: the headings, then NAV's.
                    rooms.sort();
                    let headings = [(library_y, "LIBRARY"), (tools_y, "TOOLS")];
                    let headings = headings
                        .into_iter()
                        .filter_map(|(row, words)| Some(nav::Line::Heading { row: row?, words: words.into() }));
                    let rooms = rooms.into_iter().map(|(index, row)| nav::Line::Room {
                        row,
                        index,
                        label: NAV[index].label(),
                        current: index == session.active,
                        armed: index == DJ_NAV && session.armed,
                    });
                    let want = nav::Lines { lines: headings.chain(rooms).collect(), rule: 2..settings + 1 };
                    assert_eq!(nav::lines(&gui, Rect::new(0, 0, 100, height)), want, "{size}");

                    // The column's sixteen cells as those lines say them, and
                    // the room a press on each opens.
                    let mut column = vec![[(' ', Style::default()); 16]; usize::from(settings) + 1];
                    let mut presses = vec![[None; 16]; usize::from(settings) + 1];
                    let mut paint = |x: u16, y: u16, words: &str, style: Style| {
                        for (cell, c) in column[usize::from(y)][usize::from(x)..].iter_mut().zip(words.chars()) {
                            *cell = (c, style);
                        }
                    };
                    for line in &want.lines {
                        match line {
                            nav::Line::Heading { row, words } => paint(1, *row, words, dim()),
                            nav::Line::Room { row, index, label, current, armed } => {
                                let (x, words, style) = if *current {
                                    (1, format!("▸ {label}"), accent().add_modifier(Modifier::BOLD))
                                } else {
                                    (3, label.clone(), dim())
                                };
                                let end = x + words.chars().count() as u16;
                                paint(x, *row, &words, style);
                                if *armed {
                                    paint(end, *row, " •", Style::default().fg(th().ok));
                                }
                                let end = end + if *armed { 2 } else { 0 };
                                presses[usize::from(*row)][usize::from(x)..usize::from(end)].fill(Some(*index));
                            }
                        }
                    }
                    for y in want.rule.clone() {
                        paint(15, y, "│", dim());
                    }
                    let mut terminal = Terminal::new(TestBackend::new(100, height)).unwrap();
                    terminal.draw(|frame| render(frame, &mut gui)).unwrap();
                    let buffer = terminal.backend().buffer();
                    for y in 1..=settings {
                        for x in 0..16 {
                            let (c, style) = column[usize::from(y)][usize::from(x)];
                            let cell = &buffer[(x, y)];
                            assert_eq!(cell.symbol(), c.to_string(), "{size}: {x},{y}:\n{}", rows(&terminal).join("\n"));
                            if c != ' ' {
                                assert_eq!((Some(cell.fg), cell.modifier), (style.fg, style.add_modifier), "{size}: {x},{y}");
                            }
                            let opens = presses[usize::from(y)][usize::from(x)].map(Act::Nav);
                            assert_eq!(gui.ui.hit(Position { x, y }), opens, "{size}: a press at {x},{y}");
                        }
                    }
                }
            }
        }
    }

    /// The room's door commands among `effects`.
    fn door(effects: &[Effect]) -> Vec<crate::api::peer_recs_door::PeerRecsCmd> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(worker::ApiCmd::PeerRecs { cmd, .. }) => Some(cmd.clone()),
                _ => None,
            })
            .collect()
    }

    /// The clip stops among `effects`.
    fn aside_stops(effects: &[Effect]) -> Vec<AudioCmd> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Audio(stop @ AudioCmd::AsideStop { .. }) => Some(stop.clone()),
                _ => None,
            })
            .collect()
    }

    /// The room's answer through the App's own event path, as the worker
    /// delivers it.
    fn land(gui: &mut Gui, event: crate::api::peer_recs_door::PeerRecsEvent) {
        let generation = gui.app.session_gen();
        let effects = gui.app.apply_event(Event::PeerRecs { generation, event: Box::new(event) });
        gui.pend(effects);
    }

    /// The opening asks answered from the stage's fixtures: the plug-in gate
    /// with its Deezer preview and All's twelve leads. The poll is left out
    /// (its number comes back), so a test can answer it as it needs.
    fn answer_opening(gui: &mut Gui) -> Option<u64> {
        use crate::api::peer_recs_door::{PeerRecsCmd, PeerRecsEvent};
        let mut poll = None;
        for cmd in door(&std::mem::take(&mut gui.pending)) {
            match cmd {
                PeerRecsCmd::Gate { seq } => {
                    let plugins = Ok(Box::new(peer_recs::kit::plugins()));
                    land(gui, PeerRecsEvent::Gate { seq, plugins, destination: None });
                }
                PeerRecsCmd::Taste { seq, .. } => {
                    let answer = Ok(Box::new(crate::api::types::fixtures::taste("taste_all")));
                    land(gui, PeerRecsEvent::Taste { seq, answer });
                }
                PeerRecsCmd::Peers { poll: n } => poll = Some(n),
                _ => {}
            }
        }
        gui.pending.clear();
        poll
    }

    /// The Peer recs room up on the stage's answers, drawn once; and the
    /// first poll's number, still out.
    fn peer_room() -> (Gui, u64) {
        let mut gui = peer_recs::kit::peer_gui();
        gui.act(Act::Nav(PEER_RECS_NAV));
        assert_eq!(gui.active, PEER_RECS_NAV, "the gate lets the room in");
        let poll = answer_opening(&mut gui).expect("a visit polls the peers");
        assert!(!gui.app.peer_recs_leads().is_empty(), "the leads landed");
        draw(&mut gui);
        (gui, poll)
    }

    /// [`peer_room`] with a clip sounding: the first lead's slot pressed,
    /// its clip found and the engine playing it.
    fn clip_room() -> Gui {
        use crate::api::peer_recs_door::{PeerRecsCmd, PeerRecsEvent};
        let (mut gui, _) = peer_room();
        gui.act(Act::Peer(peer_recs::PeerAct::Slot(0)));
        let ticket = door(&gui.pending)
            .into_iter()
            .find_map(|cmd| match cmd {
                PeerRecsCmd::Preview { ticket, .. } => Some(ticket),
                _ => None,
            })
            .expect("a press resolves the lead");
        gui.pending.clear();
        let found = crate::api::types::PluginPreview {
            provider: "deezer".into(),
            url: "https://cdn.example/clip.mp3".into(),
            seconds: 30,
            title: None,
            artist: None,
            album: None,
            attribution: None,
            link: None,
            match_score: None,
        };
        land(&mut gui, PeerRecsEvent::Preview { ticket, answer: Ok(Some(Box::new(found))) });
        let played = gui.pending.iter().find_map(|e| match e {
            Effect::Audio(AudioCmd::AsidePlay { ticket, .. }) => Some(*ticket),
            _ => None,
        });
        let ticket = played.expect("the clip goes to the engine");
        let status = crate::player::AsideStatus {
            ticket,
            phase: crate::player::AsidePhase::Playing,
            position: 4.0,
            duration: 30.0,
        };
        let effects = gui.app.apply_event(Event::Aside(Some(status)));
        gui.pend(effects);
        draw(&mut gui);
        assert!(gui.app.peer_recs_clip_live(), "a clip sounds");
        assert!(aside_stops(&gui.pending).is_empty(), "nothing ended it yet: {:?}", gui.pending);
        gui.pending.clear();
        gui
    }

    /// One pass of the loop's frame half with `events` in from the workers,
    /// as their answers come: the frame it drew.
    fn frame_with(gui: &mut Gui, events: Vec<Event>) -> Vec<String> {
        pass_with(gui, events).0
    }

    /// [`frame_with`], and what the pass sent the API worker: what the
    /// presses before it left to send, and what it asked itself.
    fn pass_with(gui: &mut Gui, events: Vec<Event>) -> (Vec<String>, Vec<ApiCmd>) {
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let (audio_tx, _audio_rx) = std::sync::mpsc::channel();
        let (api_tx, api_rx) = std::sync::mpsc::channel();
        for event in events {
            event_tx.send(event).unwrap();
        }
        let mut ctx = Ctx::new(&gui.app, Channels { event_rx, audio_tx, api_tx, event_tx, control: None });
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        frame(&mut terminal, gui, &mut ctx, &mut NoHost).unwrap();
        let buffer = terminal.backend().0.buffer();
        let rows = (0..30).map(|y| (0..100).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect();
        (rows, api_rx.try_iter().collect())
    }

    /// A sign-in or a choice of the Auto DJ that could not be saved was printed
    /// where the terminal stood, across the picture, and beside the window into
    /// a console that is mostly not there.
    #[test]
    fn what_could_not_be_saved_is_said_in_the_bar_and_printed_nowhere() {
        let _en = crate::setup::tests::in_locale("en");
        let scratch = config::testing::Scratch::new("gui-unsaved-effects");
        std::fs::write(scratch.dir.join("config.toml"), "servers = what\n").unwrap();
        let fault = config::load().map(|_| ()).expect_err("it does not load");
        let why = fault.lines().next().unwrap();
        assert!(fault.lines().count() > 1, "{fault}");
        let server = "http://attic.local:3000".to_string();
        for (effect, words) in [
            (Effect::SaveSession, rust_i18n::t!("note.session_save_failed", err = why)),
            (Effect::SaveDjLibrary { server, overrides: Default::default() }, rust_i18n::t!("note.settings_save_failed", err = why)),
        ] {
            let mut gui = test_gui();
            gui.pending.push(effect);
            let rows = frame_with(&mut gui, Vec::new());
            assert_eq!(gui.note, Some((words.to_string(), true)));
            // As much of it as the line holds, behind its mark.
            let line = crate::kit::warned(&words);
            let line = bar::clip(&line, bar::note_width(100).into());
            assert!(rows.iter().any(|row| row.contains(&*line)), "{line}: {rows:#?}");
        }
    }

    /// A folder asked for twice: the first ask fails, which puts the rows of
    /// before back, and the folder opened from them is there a moment after.
    /// No press had it scrolled to its top, and its first rows and the cursor
    /// were out of view.
    #[test]
    fn a_folder_that_comes_late_opens_at_its_top() {
        use crate::api::types::{DirEntry, DirListing};
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        let generation = gui.app.session_gen();
        let listing = |path: &str, name: &str| {
            let directories = (0..60).map(|i| DirEntry { name: format!("{name} {i:02}") }).collect();
            let listing = Box::new(DirListing { path: path.into(), directories, files: vec![] });
            Event::Listing { asked: path.into(), listing, generation }
        };
        gui.queue_open = false;
        gui.app.path = "music".into();
        frame_with(&mut gui, vec![listing("music", "Folder")]);
        gui.app.files.state.select(gui.app.files.entries.iter().position(|e| e.label() == "Folder 50"));
        gui.files_view.pick_up();
        frame_with(&mut gui, Vec::new());
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(gui.app.path, "music/Folder 50");
        let ask = Box::new(ApiCmd::Browse { path: "music/Folder 50".into(), generation });
        let rows = frame_with(&mut gui, vec![Event::Failed { ask, why: "no answer".into() }]);
        assert!(gui.app.path == "music" && rows.iter().any(|row| row.contains("Folder 50")), "{rows:#?}");
        let rows = frame_with(&mut gui, vec![listing("music/Folder 50", "Inner")]);
        assert!(rows.iter().any(|row| row.contains("Inner 00")), "{rows:#?}");
    }

    /// The rows put back were in use, their cursor lit by a key or their
    /// songs played, and the folder left took their place all the same.
    #[test]
    fn a_folder_that_comes_late_takes_no_place_of_rows_in_use() {
        use crate::api::types::{DirEntry, DirListing};
        let _en = crate::setup::tests::in_locale("en");
        let generation = browsing_gui().app.session_gen();
        let listing = |path: &str| {
            let directories = (0..5).map(|i| DirEntry { name: format!("Folder {i}") }).collect();
            let listing = Box::new(DirListing { path: path.into(), directories, files: vec![] });
            Event::Listing { asked: path.into(), listing, generation }
        };
        for used in [None, Some(Err(KeyCode::Down)), Some(Ok(Act::BarPlay)), Some(Ok(Act::BarQueueAll))] {
            let mut gui = browsing_gui();
            gui.app.path = "music".into();
            frame_with(&mut gui, vec![listing("music")]);
            let row = gui.app.files.entries.iter().position(|e| e.label() == "Folder 3").unwrap();
            gui.act(Act::PaneRow(List::Files, row, RowVerb::Open));
            assert_eq!(gui.app.path, "music/Folder 3");
            let ask = Box::new(ApiCmd::Browse { path: "music/Folder 3".into(), generation });
            frame_with(&mut gui, vec![Event::Failed { ask, why: "no answer".into() }]);
            assert_eq!(gui.app.path, "music");
            let what = format!("{used:?}");
            let stays = used.is_some();
            match used {
                Some(Err(key)) => {
                    handle_key(&mut gui, KeyEvent::new(key, KeyModifiers::NONE));
                }
                Some(Ok(act)) => {
                    gui.act(act);
                }
                None => {}
            }
            frame_with(&mut gui, vec![listing("music/Folder 3")]);
            assert_eq!(gui.app.path, if stays { "music" } else { "music/Folder 3" }, "{what}");
        }
    }

    fn nav_lists(rows: &[String], label: &str) -> bool {
        rows.iter().any(|r| r.chars().take(15).collect::<String>().replace('▸', "").trim() == label)
    }

    /// Absent is absent, never greyed (peer-recs contract §1.1): without
    /// any one of the four flags, or for a peer's guest, the row is not
    /// drawn and `R` and the row's act are as dead as it.
    #[test]
    fn the_peer_recs_row_and_r_are_absent_without_the_gate_or_for_a_peer() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = six_tools_gui();
        assert!(nav_lists(&draw(&mut gui), "Peer recs"), "the four flags and an own session show it");
        let cases: [(&str, fn(&mut Gui)); 5] = [
            ("discovery off", |gui| gui.app.capabilities.discovery = false),
            ("p2p off", |gui| gui.app.capabilities.discovery_p2p = false),
            ("taste generation 2", |gui| gui.app.capabilities.discovery_taste = 2),
            ("no peers route", |gui| gui.app.capabilities.discovery_p2p_peers = 0),
            ("a peer's guest", |gui| gui.app.session.peer = Some(("http://host:3000".into(), 7))),
        ];
        for (case, off) in cases {
            let mut gui = six_tools_gui();
            off(&mut gui);
            let rows = draw(&mut gui);
            assert!(!nav_lists(&rows, "Peer recs"), "{case}: no row:\n{}", rows.join("\n"));
            gui.pending.clear();
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
            assert_eq!(gui.active, SETTINGS_NAV, "{case}: R goes nowhere");
            gui.act(Act::Nav(PEER_RECS_NAV));
            assert_eq!(gui.active, SETTINGS_NAV, "{case}: nor does the row's act");
            assert!(door(&gui.pending).is_empty(), "{case}: and nothing is asked: {:?}", gui.pending);
        }
        // The room up when a session moves to a server without it: it
        // yields to Files.
        let (mut gui, _) = peer_room();
        gui.app.capabilities.discovery_p2p = false;
        gui.reopen_room();
        assert_eq!(gui.active, FILES_NAV, "the room yields with the row gone");
    }

    /// `R` opens the room — R1, the first poll and the plug-in gate
    /// together — and, with the room up, asks for new seeds in the same
    /// visit (peer-recs contract §1.1, as `G` is Discover's).
    #[test]
    fn r_opens_the_room_and_asks_again_while_up() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        let _en = peer_recs::kit::english();
        let mut gui = peer_recs::kit::peer_gui();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        assert_eq!((gui.screen, gui.active), (Screen::Library, PEER_RECS_NAV));
        let count = |cmds: &[PeerRecsCmd], pick: fn(&PeerRecsCmd) -> bool| cmds.iter().filter(|c| pick(c)).count();
        let taste = |c: &PeerRecsCmd| matches!(c, PeerRecsCmd::Taste { .. });
        let peers = |c: &PeerRecsCmd| matches!(c, PeerRecsCmd::Peers { .. });
        let gate = |c: &PeerRecsCmd| matches!(c, PeerRecsCmd::Gate { .. });
        let asks = door(&gui.pending);
        assert_eq!((count(&asks, taste), count(&asks, peers), count(&asks, gate)), (1, 1, 1), "{asks:?}");
        let visit = gui.app.peer_recs_visit();
        answer_opening(&mut gui);
        draw(&mut gui);
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        assert_eq!(gui.active, PEER_RECS_NAV, "the room stays up");
        let asks = door(&gui.pending);
        assert_eq!((count(&asks, taste), count(&asks, peers), count(&asks, gate)), (1, 0, 0), "new seeds only: {asks:?}");
        assert_eq!(gui.app.peer_recs_visit(), visit, "the same visit");
    }

    /// R7's re-ping says the network is off in the middle of a visit — a
    /// poll's 403, then the ping's "off" — with no `Connected` at all: the
    /// room yields to Files in the frame that folds the answer, and its
    /// row is gone (build plan D31).
    #[test]
    fn the_room_yields_to_files_when_the_gate_goes() {
        use crate::api::peer_recs_door::{PeerRecsEvent, PeersFailure};
        let _en = peer_recs::kit::english();
        let (mut gui, poll) = peer_room();
        let generation = gui.app.session_gen();
        let event = |event: PeerRecsEvent| Event::PeerRecs { generation, event: Box::new(event) };
        let forbidden = event(PeerRecsEvent::Peers { poll, answer: Err(PeersFailure::Forbidden) });
        let rows = frame_with(&mut gui, vec![forbidden]);
        assert_eq!(gui.active, PEER_RECS_NAV, "a 403 asks the ping first:\n{}", rows.join("\n"));
        assert!(nav_lists(&rows, "Peer recs"), "{}", rows.join("\n"));
        let rows = frame_with(&mut gui, vec![event(PeerRecsEvent::Probed { on: false })]);
        let all = rows.join("\n");
        assert_eq!(gui.active, FILES_NAV, "off: the room yields\n{all}");
        assert!(!nav_lists(&rows, "Peer recs"), "and its row is gone, in the same frame:\n{all}");
        assert!(rows[2].starts_with(&format!(" {} Files", forward_glyph())), "Files is drawn:\n{all}");
        assert!(!all.contains(&*t!("gui.peer_recs.name")), "nothing of the room is left:\n{all}");
        assert_eq!(gui.app.peer_recs.watch, crate::tui::app::peer_recs::PeerRecsWatch::Away);
    }

    /// The gate has no `connected` term, as Discover's has none: a short
    /// disconnect keeps the row, and the room draws its name and the
    /// shell's disconnected words; the visit stands for the reconnect
    /// (build plan D31).
    #[test]
    fn a_short_disconnect_keeps_the_row_and_draws_disconnected() {
        let _en = peer_recs::kit::english();
        let (mut gui, _) = peer_room();
        let visit = gui.app.peer_recs_visit();
        gui.app.connected = false;
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(nav_lists(&rows, "Peer recs"), "the row stays:\n{all}");
        assert_eq!(gui.active, PEER_RECS_NAV);
        let room = |y: usize| rows[y].chars().skip(17).collect::<String>();
        assert!(room(2).starts_with("Peer recs"), "the room's name:\n{all}");
        let retry = t!("gui.srv.retry").to_string();
        assert!((2..25).any(|y| room(y).contains(&retry)), "the disconnected words and their way back:\n{all}");
        assert_ne!(gui.app.peer_recs.watch, crate::tui::app::peer_recs::PeerRecsWatch::Away, "the visit stands");
        gui.app.connected = true;
        let rows = draw(&mut gui);
        assert!(rows[2].contains(&*t!("gui.peer_recs.name")), "connected, the header:\n{}", rows.join("\n"));
        assert_eq!(gui.app.peer_recs_visit(), visit, "the same visit");
    }

    /// The track-actions sheet makes the room beneath inert, over every
    /// room (build plan D24): the nav, the room and the bar draw without
    /// the pointer, so nothing under the sheet lights; and no tip of the
    /// screen beneath ripens under it, not even the top bar's [+], which
    /// registers its tip wherever the pointer is (D-S3-39).
    #[test]
    fn a_sheet_makes_every_room_inert() {
        let _en = crate::setup::tests::in_locale("en");
        // The tip that ripens with the pointer resting at `at`: the frame
        // drawn, the dwell ticked and aged past the delay.
        let ripe = |gui: &mut Gui, at: Position| {
            gui.ui.pointer = Some(at);
            draw_buffer(gui);
            gui.ui.dwell_tick();
            gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
            let tip = gui.ui.ripe_tooltip().map(|(_, text)| text.to_string());
            gui.ui.dismiss_tooltip();
            tip
        };
        let plus = Position { x: 96, y: 0 };
        let rooms = [FILES_NAV, ALBUMS_NAV, SETTINGS_NAV, DJ_NAV, DISCOVER_NAV, PEER_RECS_NAV, TORRENT_NAV];
        for room in rooms {
            let mut gui = six_tools_gui();
            gui.app.files.set(vec![
                Entry::Parent,
                Entry::Track { label: "Night Drive".into(), track: Box::new(track("music/a.mp3", "Night Drive", 252.0)) },
            ]);
            gui.active = room;
            // Search's row (x 3–8, row 3 at 100 × 30) under the pointer
            // lights at rest.
            gui.ui.pointer = Some(Position { x: 4, y: 3 });
            let lit = |gui: &mut Gui| {
                let buffer = draw_buffer(gui);
                let cell = &buffer[(3, 3)];
                assert_eq!(cell.symbol(), "S", "{:?}: the probe is on Search", NAV[room]);
                cell.fg == th().bright && cell.modifier.contains(Modifier::BOLD)
            };
            assert!(lit(&mut gui), "{:?}: the row lights under the pointer", NAV[room]);
            let add = t!("gui.srv.add").to_string();
            assert_eq!(ripe(&mut gui, plus), Some(add), "{:?}: [+]'s tip ripens with nothing up", NAV[room]);
            gui.act(Act::More(Tab::Files, 1));
            assert!(actions::modal_open(&gui), "{:?}: the sheet is up", NAV[room]);
            gui.ui.pointer = Some(Position { x: 4, y: 3 });
            assert!(!lit(&mut gui), "{:?}: under the sheet it does not", NAV[room]);
            assert_eq!(gui.ui.pointer, Some(Position { x: 4, y: 3 }), "the sheet gets the pointer back");
            assert_eq!(ripe(&mut gui, plus), None, "{:?}: under the sheet [+]'s tip does not ripen", NAV[room]);
        }
    }

    /// The DJ's layers make the Library beneath inert as the sheet does:
    /// quick config over any room, and the DJ room's sheets and First
    /// song's list, own the pointer while they are up, and a press off them
    /// only puts them away or is swallowed, so nothing under them lights —
    /// the Files room's rows lit their verbs and ripened their tooltips
    /// under quick config. The opening question stands over any screen and
    /// dims the window there too: on Now Playing the top bar stays at rest
    /// under it, in the terminal as in the window (Q-S3-5 a).
    #[test]
    fn the_djs_layers_make_the_library_inert() {
        let _en = crate::setup::tests::in_locale("en");
        let layers = [
            (FILES_NAV, Act::DjQuick(dj::QuickAct::Toggle)),
            (DJ_NAV, Act::DjQuick(dj::QuickAct::Toggle)),
            (DJ_NAV, Act::DjRowKey(dj::Row::Batch)),
            (DJ_NAV, Act::DjRowKey(dj::Row::FirstSong)),
        ];
        for (room, open) in layers {
            let mut gui = six_tools_gui();
            gui.active = room;
            gui.ui.pointer = Some(Position { x: 4, y: 3 });
            let lit = |gui: &mut Gui| {
                let buffer = draw_buffer(gui);
                let cell = &buffer[(3, 3)];
                assert_eq!(cell.symbol(), "S", "{:?}: the probe is on Search", NAV[room]);
                cell.fg == th().bright && cell.modifier.contains(Modifier::BOLD)
            };
            assert!(lit(&mut gui), "{:?}: the row lights under the pointer", NAV[room]);
            let _ = gui.act(open.clone());
            assert!(dj::modal_open(&gui), "{:?}: {open:?} put a layer up", NAV[room]);
            gui.ui.pointer = Some(Position { x: 4, y: 3 });
            assert!(!lit(&mut gui), "{:?}: under {open:?}'s layer the row does not light", NAV[room]);
            assert_eq!(gui.ui.pointer, Some(Position { x: 4, y: 3 }), "the layer gets the pointer back");
        }

        // The top bar's Library tab, bright under the pointer on Now Playing.
        let mut gui = six_tools_gui();
        gui.act(Act::Screen(Screen::NowPlaying));
        assert_eq!(gui.screen, Screen::NowPlaying);
        let tab = Position { x: 3, y: 0 };
        gui.ui.pointer = Some(tab);
        let lit = |gui: &mut Gui| {
            let buffer = draw_buffer(gui);
            let cell = &buffer[(tab.x, tab.y)];
            cell.fg == th().bright && cell.modifier.contains(Modifier::BOLD)
        };
        assert!(lit(&mut gui), "on Now Playing the Library tab lights under the pointer");
        gui.app.dj_chooser = Some(Default::default());
        assert!(!lit(&mut gui), "under the DJ's question it does not");
        assert_eq!(gui.ui.pointer, Some(tab), "the question gets the pointer back");
    }

    /// Under quick config and First song's list, which dim nothing, no tip
    /// of the Library beneath ripens either (auto-dj clause 58): the stash
    /// draws the room dead under them, and its tips go with its light. Skip
    /// words' value, too long for its row, registers its tip wherever the
    /// pointer is; resting on the row off each layer's window past the
    /// dwell, it ripened under both, the bug the stash's own comment names.
    #[test]
    fn under_quick_config_and_first_songs_list_no_tip_beneath_ripens() {
        let _en = crate::setup::tests::in_locale("en");
        // The tip that ripens with the pointer resting at `at`: the frame
        // drawn, the dwell ticked and aged past the delay.
        let ripe = |gui: &mut Gui, at: Position| {
            gui.ui.pointer = Some(at);
            draw_buffer(gui);
            gui.ui.dwell_tick();
            gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
            let tip = gui.ui.ripe_tooltip().map(|(_, text)| text.to_string());
            gui.ui.dismiss_tooltip();
            tip
        };
        let layers = [
            ("quick config", Act::DjQuick(dj::QuickAct::Toggle), Act::DjQuick(dj::QuickAct::Close)),
            ("First song's list", Act::DjRowKey(dj::Row::FirstSong), Act::DjFirstClose),
        ];
        for (what, open, catcher) in layers {
            let mut gui = six_tools_gui();
            gui.active = DJ_NAV;
            gui.app.dj.keyword_filter = true;
            gui.app.dj.keywords = (0..12).map(|i| format!("keyword{i}")).collect();
            draw_buffer(&mut gui);
            let found = gui.ui.tips.iter().find(|(_, text)| text.starts_with("keyword0 \u{b7} ")).cloned();
            let (row, words) = found.expect("Skip words' tip, its value cut");
            let on = Position { x: row.x + 2, y: row.y };
            assert_eq!(ripe(&mut gui, on), Some(words), "{what}: with nothing up the row's tip ripens");
            let _ = gui.act(open);
            assert!(dj::modal_open(&gui) && !gui.dims_the_window(), "{what} is up and dims nothing");
            draw_buffer(&mut gui);
            assert_eq!(gui.ui.hit(on), Some(catcher), "{what}: the probe is off its window");
            assert_eq!(ripe(&mut gui, on), None, "{what}: under it the row's tip never ripens");
        }
    }

    /// Which modals dim the window (ruling 2, D-S3-3): the track sheet, on
    /// the Library, Now Playing and Admin alike (Q-S3-4 a); the Playlists
    /// dialogs; Sonic path's menu and save prompt; the DJ's question, over
    /// any screen, a sheet, the Seeds sheet and Smart filters; the mood
    /// filters; Based on in Discover and in Peer recs; the Copies list over
    /// any room; Add from YouTube's sheets and Add torrent's; the servers'
    /// form, on Admin too, its remove confirm and the QR. Not the chrome's
    /// popups, the server menu and quick config; not the quit's gate, which
    /// holds no more than its box; not the lists that hang from a control (Q-S3-3 b),
    /// though each holds the pointer; and not a modal left standing where it
    /// is not drawn: Based on with Files the room, the Copies list off the
    /// Library. A scrim under a menu, none under a dialog, or one under a
    /// modal nobody sees fails here.
    #[test]
    fn the_modals_that_dim_are_the_dialogs_and_sheets_not_the_popups_menus_or_the_quit_gate() {
        use crate::tui::app::SonicSide;
        use crate::tui::app::keep::KeepPin;
        use discover::taste_bar::Menu;
        let _en = crate::setup::tests::in_locale("en");
        fn seat(gui: &mut Gui, screen: Screen, nav: usize) {
            gui.screen = screen;
            gui.active = nav;
        }
        fn sheet(gui: &mut Gui) {
            gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
            gui.act(Act::NowMore);
        }
        type Up = fn(&mut Gui);
        let cases: &[(&str, Up, bool)] = &[
            ("the track sheet", sheet, true),
            ("the track sheet on Now Playing", |gui| {
                seat(gui, Screen::NowPlaying, FILES_NAV);
                sheet(gui);
            }, true),
            ("the track sheet on Admin", |gui| {
                seat(gui, Screen::Admin, FILES_NAV);
                sheet(gui);
            }, true),
            ("a playlist's name dialog", |gui| {
                gui.act(Act::PlNew);
            }, true),
            ("a playlist's delete gate", |gui| gui.playlists.confirm = Some("Road trip".into()), true),
            ("Sonic path's menu", |gui| gui.sonic.menu = Some(SonicSide::Start), true),
            ("Sonic path's save prompt", |gui| gui.app.sonic_playlist_name = Some("Departure".into()), true),
            ("the DJ's question", |gui| gui.app.dj_chooser = Some(Default::default()), true),
            ("the DJ's question on Now Playing", |gui| {
                seat(gui, Screen::NowPlaying, FILES_NAV);
                gui.app.dj_chooser = Some(Default::default());
            }, true),
            ("a DJ sheet", |gui| {
                seat(gui, Screen::Library, DJ_NAV);
                gui.act(Act::DjRowKey(dj::Row::Batch));
            }, true),
            ("the Seeds sheet", |gui| {
                gui.act(Act::DjQuick(dj::QuickAct::Press(dj::quick::QStop::Seeds)));
            }, true),
            ("Smart filters", |gui| {
                gui.app.dj_info = Some(crate::tui::worker::DjServerInfo {
                    version: Some("6.33.1".into()),
                    discovery: true,
                    discovery_ready: Some(true),
                    libraries: vec!["Music".into()],
                    mood_filters: true,
                    auto_dj: Some(1),
                });
                moods::open_for_dj(gui, false);
            }, true),
            ("the mood filters", |gui| {
                gui.app.capabilities.mood_filters = true;
                seat(gui, Screen::Library, DISCOVER_NAV);
                gui.act(Act::Mood(moods::MoodAct::Open { key: false }));
            }, true),
            ("Based on in Discover", |gui| {
                seat(gui, Screen::Library, DISCOVER_NAV);
                gui.discover.bar.seeds = Some(Default::default());
            }, true),
            ("Based on in Peer recs", |gui| {
                seat(gui, Screen::Library, PEER_RECS_NAV);
                gui.peer_recs.bar.seeds = Some(Default::default());
            }, true),
            ("the Copies list over Files", |gui| {
                seat(gui, Screen::Library, FILES_NAV);
                gui.discover.copies = Some(keep::CopiesUi::default());
            }, true),
            ("YouTube's Edit tags", |gui| {
                seat(gui, Screen::Library, YOUTUBE_NAV);
                gui.ytdl.draft.tags_open = true;
            }, true),
            ("YouTube's Format sheet", |gui| {
                seat(gui, Screen::Library, YOUTUBE_NAV);
                gui.ytdl.formats = Some(ytdl::FormatSheet { cursor: 0, job: None });
            }, true),
            ("Add torrent's Metadata sheet", |gui| {
                gui.torrent.sheet = Some(torrent::Sheet::Metadata(torrent::MetaStop::Artist));
            }, true),
            ("the servers' form", |gui| {
                gui.act(Act::SrvAdd);
            }, true),
            ("the servers' form on Admin", |gui| {
                seat(gui, Screen::Admin, FILES_NAV);
                gui.act(Act::SrvAdd);
            }, true),
            ("a server's remove confirm", |gui| gui.servers.confirm = Some("http://host:3000".into()), true),
            ("a server's QR", |gui| {
                gui.servers.qr = Some(servers::Qr { code: "ABCD-EFGH".into(), lines: Vec::new(), art: None, label: "Home".into() });
            }, true),
            ("the server menu", |gui| gui.servers.drop_open = true, false),
            ("quick config", |gui| {
                gui.act(Act::DjQuick(dj::QuickAct::Toggle));
            }, false),
            ("the quit's gate", |gui| gui.device.quit_gate = true, false),
            ("Recently played", |gui| gui.dj.recent = Some(0), false),
            ("First song's list", |gui| {
                seat(gui, Screen::Library, DJ_NAV);
                gui.act(Act::DjRowKey(dj::Row::FirstSong));
            }, false),
            ("a tile's list", |gui| {
                seat(gui, Screen::Library, DISCOVER_NAV);
                let key = (7, "Borrowed Tapes".into(), "Ada".into());
                let pin = KeepPin::Tile { key, server: "Attic".into() };
                gui.discover.tile_list = Some(discover::TileList { pin, cursor: None });
            }, false),
            ("Discover's taste menu", |gui| {
                seat(gui, Screen::Library, DISCOVER_NAV);
                gui.discover.bar.menu = Some(Menu::Window(1));
            }, false),
            ("Peer recs' taste menu", |gui| {
                seat(gui, Screen::Library, PEER_RECS_NAV);
                gui.peer_recs.bar.menu = Some(Menu::Window(1));
            }, false),
            ("a YouTube song's list", |gui| {
                seat(gui, Screen::Library, YOUTUBE_NAV);
                gui.act(Act::Yt(ytdl::YtAct::More(0)));
            }, false),
            ("Based on with Files the room", |gui| {
                seat(gui, Screen::Library, DISCOVER_NAV);
                gui.discover.bar.seeds = Some(Default::default());
                gui.active = FILES_NAV;
            }, false),
            ("the Copies list on Now Playing", |gui| {
                seat(gui, Screen::NowPlaying, FILES_NAV);
                gui.discover.copies = Some(keep::CopiesUi::default());
            }, false),
            ("the Copies list on Admin", |gui| {
                seat(gui, Screen::Admin, FILES_NAV);
                gui.discover.copies = Some(keep::CopiesUi::default());
            }, false),
            ("nothing up", |_| {}, false),
        ];
        for &(what, up, dims) in cases {
            let mut gui = six_tools_gui();
            up(&mut gui);
            let held = gui.modal_open() || gui.servers.drop_open;
            assert!(held || what == "nothing up", "{what}: it is up and holds the pointer");
            assert_eq!(gui.dims_the_window(), dims, "{what}: dims the window");
        }
    }

    /// Every modal that clears its room's width on its rows says where its
    /// window stands in the band (D-S3-4): the mood filters, a DJ sheet, the
    /// Seeds sheet and the Copies list, whose `keep::open_window` Keep a
    /// copy and Add from YouTube's window over Files open through too. With
    /// the queue folded the band, the room's width on the window's rows, is
    /// the overlay, and `windows_since` gives the narrower window in its
    /// place; beside the queue no band stands and the window is the overlay.
    /// A site that registered its band alone would leave a bright stripe of
    /// blank ground either side of its window under the scrim.
    #[test]
    fn every_modal_that_clears_a_band_says_where_its_window_stands_in_it() {
        use crate::kit::Mark;
        let _en = crate::setup::tests::in_locale("en");
        type Up = fn(&mut Gui);
        let cases: [(&str, Up); 4] = [
            ("the mood filters", |gui| {
                gui.app.capabilities.mood_filters = true;
                gui.active = DISCOVER_NAV;
                gui.act(Act::Mood(moods::MoodAct::Open { key: false }));
            }),
            ("a DJ sheet", |gui| {
                gui.active = DJ_NAV;
                gui.act(Act::DjRowKey(dj::Row::Batch));
            }),
            ("the Seeds sheet", |gui| {
                gui.act(Act::DjQuick(dj::QuickAct::Press(dj::quick::QStop::Seeds)));
            }),
            ("the Copies list", |gui| gui.discover.copies = Some(keep::CopiesUi::default())),
        ];
        for (what, up) in cases {
            for folded in [true, false] {
                let mut gui = six_tools_gui();
                gui.queue_open = !folded;
                up(&mut gui);
                draw(&mut gui);
                assert!(gui.dims_the_window(), "{what}: it is up");
                let overlays = gui.ui.overlays_since(Mark::default()).to_vec();
                let windows = gui.ui.windows_since(Mark::default());
                let room = gui.room_rect();
                let band = overlays.iter().position(|o| o.x == room.x && o.width == room.width);
                if !folded {
                    assert_eq!(band, None, "{what}: no band beside the queue: {overlays:?}");
                    assert_eq!(windows, overlays, "{what}: beside the queue the window is the overlay");
                    continue;
                }
                let at = band.unwrap_or_else(|| panic!("{what}: a band, the room's width: {overlays:?}"));
                let (band, window) = (overlays[at], windows[at]);
                assert!(band.x < window.x && window.right() < band.right(), "{what}: {window:?} inside its band {band:?}");
                assert_eq!((window.y, window.height), (band.y, band.height), "{what}: on the band's rows");
                let others = |rects: &[Rect]| [&rects[..at], &rects[at + 1..]].concat();
                assert_eq!(others(&windows), others(&overlays), "{what}: every other overlay is its own window");
            }
        }
    }

    /// Under a modal that dims the window nothing beneath lights or ripens a
    /// tooltip, on any screen (D-S3-39), in the terminal as in the window
    /// (Q-S3-5 a). The nav stays at rest under the Playlists room's dialogs,
    /// Sonic path's menu, the servers' form over Settings and Add torrent's
    /// sheet, and the top bar's Library tab under the sheet on Now Playing
    /// and on Admin, a press there each time the modal's; in the window the
    /// frame's slot is told there is no pointer. Skip words' value, too long
    /// for its row, registers its tip whether the pointer is on it or not:
    /// under the sheet and under the servers' form it never ripens, the
    /// pointer resting on it past the dwell, while the modal's own close
    /// still ripens its tip. The stash was the Library's and left those
    /// dialogs out, so the rooms lit under them; and the dwell ripens the
    /// first tip registered under the pointer, so the room's ripened under
    /// any modal that left the registries standing.
    #[test]
    fn under_a_modal_that_dims_nothing_beneath_lights_or_ripens_a_tip_on_any_screen() {
        use crate::tui::app::SonicSide;
        let _en = crate::setup::tests::in_locale("en");
        type Up = fn(&mut Gui);
        let lit = |buffer: &ratatui::buffer::Buffer, at: Position| {
            let cell = &buffer[(at.x, at.y)];
            cell.fg == th().bright && cell.modifier.contains(Modifier::BOLD)
        };
        // Search's row in the nav (x 3–8, row 3 at 100 × 30).
        let search = Position { x: 4, y: 3 };
        let dialogs: [(&str, usize, Up); 5] = [
            ("the Playlists room's name dialog", PLAYLISTS_NAV, |gui| {
                gui.act(Act::PlNew);
            }),
            ("its delete gate", PLAYLISTS_NAV, |gui| gui.playlists.confirm = Some("Road trip".into())),
            ("Sonic path's menu", SONIC_NAV, |gui| gui.sonic.menu = Some(SonicSide::Start)),
            ("the servers' form over Settings", SETTINGS_NAV, |gui| {
                gui.act(Act::SrvAdd);
            }),
            ("Add torrent's sheet", TORRENT_NAV, |gui| {
                gui.torrent.sheet = Some(torrent::Sheet::Metadata(torrent::MetaStop::Artist));
            }),
        ];
        for (what, room, up) in dialogs {
            let mut gui = six_tools_gui();
            gui.active = room;
            gui.ui.pointer = Some(search);
            let buffer = draw_buffer(&mut gui);
            assert_eq!(buffer[(3, 3)].symbol(), "S", "{what}: the probe is on Search");
            assert!(lit(&buffer, search), "{what}: the row lights with nothing up");
            up(&mut gui);
            assert!(gui.dims_the_window(), "{what} is up");
            let buffer = draw_buffer(&mut gui);
            assert_eq!(buffer[(3, 3)].symbol(), "S", "{what}: the probe is clear of it");
            assert!(!lit(&buffer, search), "{what}: under it the row does not light");
            assert!(!matches!(gui.ui.hit(search), Some(Act::Nav(_))), "{what}: a press there is the modal's");
            assert_eq!(gui.ui.pointer, Some(search), "{what}: the modal gets the pointer back");
        }

        // The top bar's Library tab, bright under the pointer on any screen
        // but the Library.
        let tab = Position { x: 3, y: 0 };
        for screen in [Screen::NowPlaying, Screen::Admin] {
            let mut gui = six_tools_gui();
            gui.act(Act::Screen(screen));
            assert_eq!(gui.screen, screen);
            gui.ui.pointer = Some(tab);
            assert!(lit(&draw_buffer(&mut gui), tab), "{screen:?}: the Library tab lights with nothing up");
            gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
            gui.act(Act::NowMore);
            assert!(gui.dims_the_window(), "{screen:?}: the sheet is up");
            assert!(!lit(&draw_buffer(&mut gui), tab), "{screen:?}: under the sheet it does not");
            assert_eq!(gui.ui.hit(tab), Some(Act::SheetClose), "{screen:?}: a press there closes the sheet");
            assert_eq!(gui.ui.pointer, Some(tab), "{screen:?}: the sheet gets the pointer back");
        }

        // The tip that ripens with the pointer resting at `at`: the frame
        // drawn, the dwell ticked and aged past the delay.
        let ripe = |gui: &mut Gui, at: Position| {
            gui.ui.pointer = Some(at);
            draw_buffer(gui);
            gui.ui.dwell_tick();
            gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
            let tip = gui.ui.ripe_tooltip().map(|(_, text)| text.to_string());
            gui.ui.dismiss_tooltip();
            tip
        };
        let modals: [(&str, Up); 2] = [
            ("the track sheet", |gui| {
                gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
                gui.act(Act::NowMore);
            }),
            ("the servers' form", |gui| {
                gui.act(Act::SrvAdd);
            }),
        ];
        // The close's tip, its key's tail cut or not with the key hints.
        let close = t!("path_modal.tip_close").split(" \u{2014} ").next().unwrap_or_default().to_string();
        for (what, up) in modals {
            let mut gui = six_tools_gui();
            gui.active = DJ_NAV;
            gui.app.dj.keyword_filter = true;
            gui.app.dj.keywords = (0..12).map(|i| format!("keyword{i}")).collect();
            draw_buffer(&mut gui);
            let found = gui.ui.tips.iter().find(|(_, text)| text.starts_with("keyword0 \u{b7} ")).cloned();
            let (row, words) = found.expect("Skip words' tip, its value cut");
            // The row's right end, clear of both modals' windows.
            let on = Position { x: row.right() - 2, y: row.y };
            assert_eq!(ripe(&mut gui, on), Some(words.clone()), "{what}: with nothing up the row's tip ripens");
            up(&mut gui);
            assert!(gui.dims_the_window(), "{what} is up");
            assert_eq!(ripe(&mut gui, on), None, "{what}: under it the row's tip never ripens");
            let found = gui.ui.tips.iter().find(|(_, text)| text.starts_with(&close)).cloned();
            let (x, tip) = found.expect("the modal's close and its tip");
            let at = Position { x: x.x + 1, y: x.y };
            assert_eq!(ripe(&mut gui, at), Some(tip), "{what}: its own close ripens its tip");
        }

        // In the window the frame's slot reads the pointer for egui's paint
        // of the nav, the room and the queue: none under each of them.
        #[cfg(feature = "window")]
        for (what, _, up) in dialogs {
            let mut gui = middle::tests::frame_gui(3);
            gui.ui.pointer = Some(search);
            draw_buffer(&mut gui);
            let told = |gui: &Gui| gui.middle.mark.as_ref().expect("the frame's slot").pointer;
            assert!(told(&gui), "{what}: with nothing up the frame is told the pointer");
            up(&mut gui);
            draw_buffer(&mut gui);
            assert!(!told(&gui), "{what}: under it the frame is told none");
        }
    }

    /// The sheet's opening closes the server menu (D-S3-37): the strip lies
    /// dead under every Library modal, and the menu is the strip's popup.
    /// With the menu open, a right press on a song's row in Files, one on the
    /// bar's card, a lead's sheet in Peer recs and `m` on Now Playing each
    /// open the sheet with the menu shut, and it stays shut as the sheet
    /// closes. In the window the frame's right press does nothing under the
    /// menu, as before. Left open, the menu stood bright and live beside the
    /// sheet, a press on it working the menu instead of closing the sheet.
    #[test]
    fn the_sheets_opening_closes_the_server_menu() {
        let _en = crate::setup::tests::in_locale("en");
        let right = MouseEventKind::Down(MouseButton::Right);
        let opened = |gui: &Gui, what: &str| {
            assert!(gui.actions.sheet.is_some(), "{what}: the sheet opened");
            assert!(!gui.servers.drop_open, "{what}: and the menu closed as it did");
        };

        // A right press on a song's row in Files.
        let mut gui = browsing_gui();
        gui.servers.drop_open = true;
        let rows = draw(&mut gui);
        let y = rows.iter().position(|row| row.contains("Night Drive")).expect("the song's row");
        let x = rows[y].char_indices().position(|(i, _)| rows[y][i..].starts_with("Night Drive")).unwrap();
        let at = Position { x: x as u16 + 2, y: y as u16 };
        assert!(gui.ui.hit_context(at).is_some(), "the row's right press, the menu open");
        pointer_at(&mut gui, right, at.x, at.y);
        opened(&gui, "a right press on a song's row");
        gui.act(Act::SheetClose);
        draw(&mut gui);
        assert!(!gui.servers.drop_open, "the menu stays shut as the sheet closes");

        // A right press on the bar's card.
        let mut gui = browsing_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.servers.drop_open = true;
        let buffer = draw_buffer(&mut gui);
        let area = *buffer.area();
        let card = Position { x: area.width - 20, y: bar::top(area, false) + 1 };
        assert_eq!(gui.ui.hit_context(card), Some(Act::NowMore), "the card's right press, the menu open");
        pointer_at(&mut gui, right, card.x, card.y);
        opened(&gui, "a right press on the bar's card");

        // A lead's sheet in Peer recs.
        let (mut gui, _) = peer_room();
        gui.servers.drop_open = true;
        actions::open_lead(&mut gui, 0, false);
        opened(&gui, "a lead's sheet");

        // `m` on Now Playing.
        let mut gui = browsing_gui();
        gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
        gui.act(Act::Screen(Screen::NowPlaying));
        draw(&mut gui);
        gui.servers.drop_open = true;
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        opened(&gui, "`m` on Now Playing");

        // In the window the frame claims no right press while the menu is
        // up, and the cells under it register none: nothing opens.
        #[cfg(feature = "window")]
        {
            let mut gui = middle::tests::frame_gui(3);
            gui.servers.drop_open = true;
            draw(&mut gui);
            assert!(gui.chrome.claims.popup && gui.chrome.claims.context.is_empty(), "{:?}", gui.chrome.claims);
            let song = Position { x: 30, y: 5 };
            assert_eq!(gui.ui.hit_context(song), None, "nothing of the cells' under the frame's room");
            pointer_at(&mut gui, right, song.x, song.y);
            assert!(gui.actions.sheet.is_none() && gui.servers.drop_open, "the menu stands, and no sheet");
        }
    }

    /// Under the mini player the room is not drawn, so no press starts a
    /// clip there — `l`, `L` or a slot's act — and Space stays main's
    /// (peer-recs contract §1.8, the mini-player contract).
    #[test]
    fn the_mini_player_starts_no_clip() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        let _en = peer_recs::kit::english();
        let (mut gui, _) = peer_room();
        // A lead held while the room was drawn.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        draw_sized(&mut gui, 80, 20);
        draw_sized(&mut gui, 80, 20);
        gui.pending.clear();
        for c in ['l', 'L'] {
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        gui.act(Act::Peer(peer_recs::PeerAct::Slot(0)));
        gui.act(Act::Peer(peer_recs::PeerAct::PreviewAll));
        let resolve = |c: &PeerRecsCmd| matches!(c, PeerRecsCmd::Preview { .. });
        let resolves = door(&gui.pending).iter().filter(|c| resolve(c)).count();
        assert_eq!(resolves, 0, "nothing resolves: {:?}", gui.pending);
        let plays = gui.pending.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::AsidePlay { .. })));
        assert!(!plays, "nothing plays: {:?}", gui.pending);
        assert!(!gui.app.peer_recs_clip_live(), "no clip session");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(!gui.app.peer_recs_clip_live(), "Space is main's");
        // Drawn again, the same keys play (the slot's act stowed the hand).
        draw(&mut gui);
        gui.pending.clear();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        let resolve = |c: &PeerRecsCmd| matches!(c, PeerRecsCmd::Preview { .. });
        let resolves = door(&gui.pending).iter().filter(|c| resolve(c)).count();
        assert_eq!(resolves, 1, "drawn, `l` resolves its lead: {:?}", gui.pending);
    }

    /// A server switch whose `Connected` lands while another screen is up
    /// closes the visit and reopens nothing there: back on the Library the
    /// room opens a fresh visit on the new server before it is drawn, and its
    /// controls work (peer-recs contract §1.1.8).
    #[test]
    fn a_switch_landed_off_the_library_reopens_the_room_on_return() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        let _en = peer_recs::kit::english();
        let (mut gui, _) = peer_room();
        let visit = gui.app.peer_recs_visit();
        gui.act(Act::Screen(Screen::NowPlaying));
        draw(&mut gui);
        gui.app.shed_server_state();
        gui.reopen_room();
        gui.pending.clear();
        gui.act(Act::Screen(Screen::Library));
        assert!(gui.settle_room(), "the room is the last server's");
        draw(&mut gui);
        let asks = door(&gui.pending);
        assert!(asks.iter().any(|c| matches!(c, PeerRecsCmd::Taste { .. })), "a taste ask: {asks:?}");
        assert!(asks.iter().any(|c| matches!(c, PeerRecsCmd::Peers { .. })), "a poll: {asks:?}");
        assert!(gui.app.peer_recs_visit() > visit, "a fresh visit");
        answer_opening(&mut gui);
        draw(&mut gui);
        assert!(!gui.app.peer_recs_leads().is_empty(), "the new server's leads land");
        gui.pending.clear();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        let asks = door(&gui.pending);
        assert!(asks.iter().any(|c| matches!(c, PeerRecsCmd::Taste { .. })), "R asks: {asks:?}");
        // A kept visit, another screen and back on the same session, is not
        // reopened.
        let visit = gui.app.peer_recs_visit();
        gui.act(Act::Screen(Screen::NowPlaying));
        draw(&mut gui);
        gui.act(Act::Screen(Screen::Library));
        assert!(!gui.settle_room(), "the same session");
        draw(&mut gui);
        assert_eq!(gui.app.peer_recs_visit(), visit, "the visit is kept");
    }

    /// Two servers nobody answers for: what a test asks of one goes nowhere.
    const ATTIC: &str = "http://attic.invalid:3000";
    const OFFICE: &str = "http://office.invalid:3000";

    /// The session goes to the server `host`, or to the peer `peer` of it, as
    /// a switch takes it there, and what it hears as it is up: a server with
    /// every room but Add YouTube's. It lists peers, so that the pass which
    /// hears it asks for them and writes no settings.
    fn switched(gui: &mut Gui, host: &str, peer: Option<i64>) -> Event {
        let id = peer.map_or(host.to_string(), |row| config::peer_identity(host, row));
        let session = crate::tui::app::Session {
            server: host.into(),
            server_id: id.clone(),
            peer: peer.map(|row| (host.to_string(), row)),
            ..Default::default()
        };
        let _ = gui.app.adopt_server(session, None);
        up_on(host, id)
    }

    /// The server `host` answers for the session filed under `id`.
    fn up_on(host: &str, id: String) -> Event {
        let ping = crate::api::types::Ping {
            discovery: true,
            discovery_path: true,
            discovery_p2p: true,
            discovery_taste: 3,
            discovery_p2p_peers: 1,
            federation_browse: true,
            ..Default::default()
        };
        Event::Connected { server: host.into(), id, username: None, token: None, ping: Box::new(ping) }
    }

    /// How many times `room` asks for its own list in what a pass sent.
    fn asks_of(room: usize, sent: &[ApiCmd]) -> usize {
        use crate::api::peer_recs_door::PeerRecsCmd;
        use crate::tui::worker::TastePart;
        let asks = |cmd: &&ApiCmd| match cmd {
            ApiCmd::Taste { part, .. } => room == DISCOVER_NAV && *part == TastePart::Main,
            ApiCmd::PeerRecs { cmd, .. } => room == PEER_RECS_NAV && matches!(cmd, PeerRecsCmd::Taste { .. }),
            ApiCmd::Library { .. } => !matches!(room, DISCOVER_NAV | PEER_RECS_NAV),
            _ => false,
        };
        sent.iter().filter(asks).count()
    }

    /// A room left under Stats or Now Playing asks the server the session
    /// went to meanwhile as the Library comes back, by its tab or by the
    /// room's own key, exactly once, with a pick armed there or none; and
    /// asks nothing where the same server came back.
    /// It stood empty, "Nothing here yet", until its nav row was pressed, for
    /// a session that lands while no room is up opens none.
    #[test]
    fn a_room_asks_the_server_it_comes_back_to_and_asks_it_once() {
        let _en = crate::setup::tests::in_locale("en");
        let rooms = [
            ALBUMS_NAV, ARTISTS_NAV, GENRES_NAV, RECENT_NAV, RATED_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV,
            PLAYLISTS_NAV, DISCOVER_NAV, PEER_RECS_NAV,
        ];
        for (room, away) in rooms.into_iter().zip([Screen::Stats, Screen::NowPlaying].into_iter().cycle()) {
            let what = format!("{:?} from under {away:?}", NAV[room]);
            let mut gui = test_gui();
            let up = switched(&mut gui, ATTIC, None);
            pass_with(&mut gui, vec![up]);
            gui.act(Act::Nav(room));
            let (_, sent) = pass_with(&mut gui, Vec::new());
            assert_eq!(asks_of(room, &sent), 1, "{what}: opened by its row: {sent:?}");

            let library = Act::Screen(Screen::Library);
            for (host, pick, back) in [
                (OFFICE, None, library.clone()),
                (ATTIC, None, Act::Nav(room)),
                (OFFICE, Some(crate::tui::app::Capture::DjSeed), library.clone()),
            ] {
                gui.act(Act::Screen(away));
                let up = switched(&mut gui, host, None);
                let (_, sent) = pass_with(&mut gui, vec![up]);
                assert_eq!(asks_of(room, &sent), 0, "{what}: no room is up: {sent:?}");
                gui.app.capture = pick;
                gui.act(back);
                let (_, sent) = pass_with(&mut gui, Vec::new());
                assert_eq!(asks_of(room, &sent), 1, "{what}, {pick:?}: back on {host}: {sent:?}");
                assert_eq!((gui.active, gui.app.capture), (room, pick), "{what}: the room and the pick stand");
                let (_, sent) = pass_with(&mut gui, Vec::new());
                assert_eq!(asks_of(room, &sent), 0, "{what}, {pick:?}: once: {sent:?}");
            }

            gui.act(Act::Screen(away));
            let (_, sent) = pass_with(&mut gui, vec![up_on(OFFICE, OFFICE.into())]);
            assert_eq!(asks_of(room, &sent), 0, "{what}: no room is up: {sent:?}");
            gui.act(library);
            let (_, sent) = pass_with(&mut gui, Vec::new());
            assert_eq!(asks_of(room, &sent), 0, "{what}: the same server came back: {sent:?}");
        }
    }

    /// A room whose list was still on its way as the sign-in ran out asks for
    /// it anew as the Library comes back, though the same server does. The
    /// number it had been asked under stood, so it counted as asked, and it
    /// said "Nothing here yet" until another room had been opened. One whose
    /// list had landed asks nothing.
    #[test]
    fn a_room_whose_list_the_lost_sign_in_took_asks_for_it_again() {
        use crate::tui::worker::LibraryData;
        let _en = crate::setup::tests::in_locale("en");
        let lists = |room: usize| match room {
            ARTISTS_NAV => LibraryData::Artists(vec!["Vela".into()]),
            ALBUMS_NAV => LibraryData::Albums(Vec::new()),
            _ => LibraryData::Playlists(Vec::new()),
        };
        for room in [ARTISTS_NAV, ALBUMS_NAV, PLAYLISTS_NAV] {
            for landed in [false, true] {
                let what = format!("{:?}, landed: {landed}", NAV[room]);
                let mut gui = test_gui();
                let up = switched(&mut gui, ATTIC, None);
                pass_with(&mut gui, vec![up]);
                gui.act(Act::Nav(room));
                let (_, sent) = pass_with(&mut gui, Vec::new());
                assert_eq!(asks_of(room, &sent), 1, "{what}: opened by its row: {sent:?}");
                let answer = sent.into_iter().find_map(|cmd| match cmd {
                    ApiCmd::Library { node, dest, generation } => {
                        Some(Event::Library { node, dest, data: lists(room), generation })
                    }
                    _ => None,
                });
                gui.act(Act::Screen(Screen::Stats));
                pass_with(&mut gui, answer.into_iter().filter(|_| landed).collect());
                assert_eq!(gui.app.library.loading, !landed, "{what}");

                pass_with(&mut gui, vec![Event::Unauthorized { token: None }]);
                let (_, sent) = pass_with(&mut gui, vec![up_on(ATTIC, ATTIC.into())]);
                assert_eq!(asks_of(room, &sent), 0, "{what}: no room is up: {sent:?}");
                gui.act(Act::Screen(Screen::Library));
                let (_, sent) = pass_with(&mut gui, Vec::new());
                assert_eq!(asks_of(room, &sent), usize::from(!landed), "{what}: the same server came back: {sent:?}");
                let (_, sent) = pass_with(&mut gui, Vec::new());
                assert_eq!(asks_of(room, &sent), 0, "{what}: once: {sent:?}");
            }
        }
    }

    /// Add torrent asks the server the session goes to, as the other rooms do:
    /// with the room up as it lands; as the Library comes back, where it landed
    /// under another screen; and the same server once more where its sign-in
    /// had run out. It asked as the session was heard of, before the App was on
    /// it, which asks nobody, and nothing asked after that: Add stayed off, and
    /// said that torrents are unavailable on this server.
    #[test]
    fn add_torrent_asks_the_server_the_session_goes_to() {
        use torrent::Gate;
        let _en = crate::setup::tests::in_locale("en");
        // The room asks from a thread of its own: this computer's own ports,
        // where nothing listens.
        const HERE: &str = "http://127.0.0.1:9";
        const THERE: &str = "http://127.0.0.1:1";
        let asked = |gui: &Gui| (gui.torrent.gate.clone(), gui.torrent.gate_for.clone());
        let mut gui = test_gui();
        let up = switched(&mut gui, HERE, None);
        pass_with(&mut gui, vec![up]);
        gui.act(Act::Nav(TORRENT_NAV));
        assert_eq!(asked(&gui), (Gate::Pending, HERE.into()), "opened by its row");

        let up = switched(&mut gui, THERE, None);
        pass_with(&mut gui, vec![up]);
        assert_eq!(asked(&gui), (Gate::Pending, THERE.into()), "the next server, the room up");

        gui.act(Act::Screen(Screen::Stats));
        let up = switched(&mut gui, HERE, None);
        pass_with(&mut gui, vec![up]);
        assert_eq!(asked(&gui), (Gate::NotAsked, String::new()), "no room is up");
        gui.act(Act::Screen(Screen::Library));
        pass_with(&mut gui, Vec::new());
        assert_eq!(asked(&gui), (Gate::Pending, HERE.into()), "as the Library comes back");

        pass_with(&mut gui, vec![Event::Unauthorized { token: None }]);
        assert!(!gui.app.connected, "the sign-in had run out");
        pass_with(&mut gui, vec![up_on(HERE, HERE.into())]);
        assert_eq!(asked(&gui), (Gate::Pending, HERE.into()), "the same server, signed in to again");
    }

    /// A room the new session has not yields to Files as the Library comes
    /// back, and with it up as the session lands: a peer has no playlists, no
    /// play lists, no ratings, no sonic path and neither taste room. Files
    /// asks nothing for it: its folder came with the session. The room stood
    /// there with no row of its own; the sonic room did so with the Library
    /// up too, and its menu would have stood over Files.
    #[test]
    fn a_room_the_session_has_not_yields_to_files_whichever_screen_was_up() {
        let _en = crate::setup::tests::in_locale("en");
        let rooms = [
            PLAYLISTS_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV, RATED_NAV, SONIC_NAV, DISCOVER_NAV, PEER_RECS_NAV,
        ];
        for room in rooms {
            for away in [Screen::Library, Screen::NowPlaying] {
                let what = format!("{:?} from under {away:?}", NAV[room]);
                let mut gui = test_gui();
                let up = switched(&mut gui, ATTIC, None);
                pass_with(&mut gui, vec![up]);
                gui.act(Act::Nav(room));
                pass_with(&mut gui, Vec::new());
                assert_eq!(gui.active, room, "{what}: the server has the room");
                if room == SONIC_NAV {
                    gui.act(Act::SonMenu(crate::tui::app::SonicSide::Start));
                }
                if away != Screen::Library {
                    gui.act(Act::Screen(away));
                }
                let up = switched(&mut gui, ATTIC, Some(3));
                pass_with(&mut gui, vec![up]);
                if away != Screen::Library {
                    assert_eq!((gui.screen, gui.active), (away, room), "{what}: the screen up stays up");
                    gui.act(Act::Screen(Screen::Library));
                    let (_, sent) = pass_with(&mut gui, Vec::new());
                    let asked = asks_of(room, &sent) > 0 || sent.iter().any(|cmd| matches!(cmd, ApiCmd::Browse { .. }));
                    assert!(!asked, "{what}: nothing is asked: {sent:?}");
                }
                assert_eq!((gui.screen, gui.active), (Screen::Library, FILES_NAV), "{what}: Files");
                assert!(!gui.modal_open(), "{what}: nothing of the room's stands over Files");
            }
        }
    }

    /// Discover's pick shows Files over the room, and coming home from it is
    /// no arrival: the room asks nothing, though the session it was asked
    /// under is not the one the player started on. Told by the room's name,
    /// the way home would have asked again and let the visit go.
    #[test]
    fn a_pick_from_discover_comes_home_to_the_room_as_it_was() {
        use discover::taste_bar::BarRoom;
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = test_gui();
        let up = switched(&mut gui, ATTIC, None);
        pass_with(&mut gui, vec![up]);
        gui.act(Act::Nav(DISCOVER_NAV));
        pass_with(&mut gui, Vec::new()); // the first server's ask, sent
        let up = switched(&mut gui, OFFICE, None);
        let (_, sent) = pass_with(&mut gui, vec![up]);
        assert_eq!(asks_of(DISCOVER_NAV, &sent), 1, "the room up asks the new server: {sent:?}");

        <discover::Room as BarRoom>::choose_song(&mut gui);
        assert_eq!(gui.active, FILES_NAV);
        let (_, sent) = pass_with(&mut gui, Vec::new());
        assert_eq!(asks_of(DISCOVER_NAV, &sent), 0, "Files stands over it: {sent:?}");
        esc(&mut gui);
        assert_eq!((gui.active, gui.app.capture), (DISCOVER_NAV, None), "home");
        let (_, sent) = pass_with(&mut gui, Vec::new());
        assert_eq!(asks_of(DISCOVER_NAV, &sent), 0, "not asked again: {sent:?}");
    }

    /// Esc with the room's window list or seeds modal up over a standing
    /// Sonic pick closes the modal first; the next Esc lets the pick go,
    /// and no stale modal of the room is left to hold the pointer
    /// elsewhere (one Esc, one layer).
    #[test]
    fn esc_closes_the_rooms_modal_before_a_standing_pick() {
        let _en = peer_recs::kit::english();
        for open in ['e', 'w'] {
            let (mut gui, _) = peer_room();
            gui.app.capture = Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::Start));
            handle_key(&mut gui, KeyEvent::new(KeyCode::Char(open), KeyModifiers::NONE));
            assert!(peer_recs::modal_open(&gui), "{open}: the modal is up");
            handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(!peer_recs::modal_open(&gui), "{open}: Esc closed the modal");
            assert!(gui.peer_recs.bar.seeds.is_none() && gui.peer_recs.bar.menu.is_none(), "{open}");
            let sonic = matches!(gui.app.capture, Some(crate::tui::app::Capture::Sonic(_)));
            assert!(sonic, "{open}: the pick stands");
            assert_eq!(gui.active, PEER_RECS_NAV, "{open}");
            handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert_eq!((gui.app.capture, gui.active), (None, SONIC_NAV), "{open}: the pick goes home");
            assert!(!gui.modal_open(), "{open}: nothing holds the pointer");
        }
        // A modal left standing by a room change that skipped the nav
        // holds nothing off the room.
        let (mut gui, _) = peer_room();
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert!(gui.peer_recs.bar.seeds.is_some());
        gui.active = SONIC_NAV;
        assert!(!peer_recs::modal_open(&gui), "off the room, no modal of the room's");
        assert!(!gui.modal_open());
    }

    /// The room is not drawn — another screen, the mini player, a nav move
    /// away — and its clip ends with main restored, once each (peer-recs
    /// contract §1.8).
    #[test]
    fn the_room_not_drawn_ends_the_clip() {
        let _en = peer_recs::kit::english();
        let restore = vec![AudioCmd::AsideStop { ticket: None, restore: true }];
        // Another screen.
        let mut gui = clip_room();
        gui.act(Act::Screen(Screen::NowPlaying));
        draw(&mut gui);
        draw(&mut gui);
        assert_eq!(aside_stops(&gui.pending), restore, "a screen switch");
        assert!(!gui.app.peer_recs_clip_live());
        // The mini player.
        let mut gui = clip_room();
        draw_sized(&mut gui, 80, 20);
        draw_sized(&mut gui, 80, 20);
        assert_eq!(aside_stops(&gui.pending), restore, "the mini player");
        // A nav move away.
        let mut gui = clip_room();
        gui.act(Act::Nav(FILES_NAV));
        draw(&mut gui);
        draw(&mut gui);
        assert_eq!(aside_stops(&gui.pending), restore, "a nav leave");
    }

    /// A pick's way home acts `Screen(Library)` from the Library (Discover's
    /// `returned` does, and the room's): that is no cover, and the clip it
    /// finds sounding plays on.
    #[test]
    fn a_return_to_the_library_by_returned_is_not_a_cover() {
        let _en = peer_recs::kit::english();
        let mut gui = clip_room();
        gui.act(Act::Screen(Screen::Library));
        peer_recs::returned(&mut gui);
        draw(&mut gui);
        assert!(aside_stops(&gui.pending).is_empty(), "nothing ended: {:?}", gui.pending);
        assert!(gui.app.peer_recs_clip_live(), "the clip plays on");
        assert_eq!(gui.app.peer_recs.watch, crate::tui::app::peer_recs::PeerRecsWatch::Shown);
    }

    /// A seeds-modal pick armed from the room goes home to the room — when
    /// it lands, when Esc lets it go and by the banner's [X] — and
    /// Discover's own pick still goes home to Discover (build plan D32).
    #[test]
    fn a_seed_pick_returns_to_the_room_that_armed_it() {
        use discover::taste_bar::BarRoom;
        let _en = peer_recs::kit::english();
        let (mut gui, _) = peer_room();
        let arm = |gui: &mut Gui| {
            gui.app.files.set(vec![Entry::Track {
                label: "Night Drive".into(),
                track: Box::new(track("music/a.mp3", "Night Drive", 252.0)),
            }]);
            <peer_recs::Room as BarRoom>::choose_song(gui);
            assert!(peer_recs::picking(&gui.app), "the room's pick is out");
            assert_eq!(gui.active, FILES_NAV, "over the Files room");
        };
        arm(&mut gui);
        let banner = peer_recs::banner(&gui).expect("the room's banner");
        let shown = capture_banner(&gui).expect("a banner over the pick");
        assert!(banner.starts_with(&shown), "the shell draws the room's banner: {shown:?}");
        draw(&mut gui);
        assert_eq!(gui.app.peer_recs.watch, crate::tui::app::peer_recs::PeerRecsWatch::Covered, "a cover");
        // It lands.
        gui.act(Act::PaneRow(List::Files, 0, RowVerb::Open));
        assert_eq!(gui.app.capture, None, "the pick landed");
        assert_eq!((gui.screen, gui.active), (Screen::Library, PEER_RECS_NAV), "home to the room");
        // Esc lets it go.
        arm(&mut gui);
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!((gui.app.capture, gui.active), (None, PEER_RECS_NAV), "Esc");
        // The banner's [X].
        arm(&mut gui);
        gui.act(Act::CaptureCancel);
        assert_eq!((gui.app.capture, gui.active), (None, PEER_RECS_NAV), "[X]");
        // Discover's own pick goes home to Discover.
        gui.act(Act::Nav(DISCOVER_NAV));
        <discover::Room as BarRoom>::choose_song(&mut gui);
        assert!(!peer_recs::picking(&gui.app), "not the room's");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!((gui.app.capture, gui.active), (None, DISCOVER_NAV), "Discover's pick, home to Discover");
    }

    /// The room's row (or `R`) while its pick stands lets the pick go and
    /// comes back to the visit the pick covered, asking new seeds; another
    /// room meanwhile covers the visit, it does not end it. Discover's row
    /// lets the pick go too, and that visit ends (build plan D32).
    #[test]
    fn the_nav_back_to_the_room_while_picking_cancels_the_pick() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        use crate::tui::app::peer_recs::PeerRecsWatch;
        use discover::taste_bar::BarRoom;
        let _en = peer_recs::kit::english();
        let (mut gui, _) = peer_room();
        let visit = gui.app.peer_recs_visit();
        <peer_recs::Room as BarRoom>::choose_song(&mut gui);
        gui.act(Act::Nav(ALBUMS_NAV));
        draw(&mut gui);
        assert!(peer_recs::picking(&gui.app), "the pick stands in another room");
        assert_eq!(gui.app.peer_recs.watch, PeerRecsWatch::Covered, "the visit is covered, not ended");
        gui.pending.clear();
        gui.act(Act::Nav(PEER_RECS_NAV));
        assert_eq!(gui.app.capture, None, "the pick let go");
        assert_eq!((gui.screen, gui.active), (Screen::Library, PEER_RECS_NAV));
        assert_eq!(gui.app.peer_recs_visit(), visit, "the visit it covered");
        assert!(door(&gui.pending).iter().any(|c| matches!(c, PeerRecsCmd::Taste { .. })), "new seeds: {:?}", gui.pending);
        draw(&mut gui);
        assert_eq!(gui.app.peer_recs.watch, PeerRecsWatch::Shown);
        // `R` from the pick's Files room does the same.
        <peer_recs::Room as BarRoom>::choose_song(&mut gui);
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        assert_eq!((gui.app.capture, gui.active), (None, PEER_RECS_NAV), "R");
        assert_eq!(gui.app.peer_recs_visit(), visit);
        // Discover's row: the pick goes, and the visit it covered ends.
        <peer_recs::Room as BarRoom>::choose_song(&mut gui);
        gui.act(Act::Nav(DISCOVER_NAV));
        assert_eq!((gui.app.capture, gui.active), (None, DISCOVER_NAV));
        assert_eq!(gui.app.peer_recs.watch, PeerRecsWatch::Away, "the visit ended");
    }

    /// The Peer recs room keeps no frames coming of its own (`moving`): up
    /// and at rest, while a stowed ← →'s debounce runs, with a clip sounding
    /// or paused, under the sheet, the loop rests between news. The clip's
    /// reports are news when they move what the room shows, and the pass
    /// that ends the debounce draws (the gated pass's test below). While
    /// every pass drew for the room, the window presented about twelve
    /// frames a second with nothing on screen changing.
    #[test]
    fn the_room_never_draws_on_its_own() {
        use crate::api::peer_recs_door::PeerRecsCmd;
        let _en = peer_recs::kit::english();
        let mut gui = peer_recs::kit::peer_gui();
        draw(&mut gui);
        assert!(!moving(&mut gui), "Files at rest");
        gui.act(Act::Nav(PEER_RECS_NAV));
        draw(&mut gui);
        let shown = crate::tui::app::peer_recs::PeerRecsWatch::Shown;
        assert_eq!(gui.app.peer_recs.watch, shown, "the visit opened Shown: the first frame moved nothing");
        assert!(!moving(&mut gui), "the room up: nothing on a clock");

        let mut gui = peer_recs::kit::admin_room();
        draw(&mut gui);
        draw(&mut gui);
        assert!(!moving(&mut gui), "All's twelve leads at rest");
        peer_recs::kit::key(&mut gui, KeyCode::Right);
        assert!(gui.app.peer_recs_asking(), "Basement Hi-Fi has no kept answer: its ask is due");
        assert!(gui.app.peer_recs_debouncing());
        draw(&mut gui);
        assert!(!moving(&mut gui), "the debounce runs, and nothing on screen moves while it does");
        let effects = gui.app.tick_at(Instant::now() + Duration::from_secs(1));
        let asked = peer_recs::kit::door(&effects).iter().any(|cmd| matches!(cmd, PeerRecsCmd::Taste { .. }));
        assert!(asked, "its end asks: {effects:?}");
        assert!(!moving(&mut gui), "and the answer is news");

        // A clip sounding, then paused, with its lead's sheet up over it.
        let mut gui = peer_recs::kit::admin_room();
        draw(&mut gui);
        gui.act(Act::Peer(peer_recs::PeerAct::Slot(2)));
        let ticket = peer_recs::kit::resolve(&mut gui).expect("Signal Fires plays");
        peer_recs::kit::sounding(&mut gui, ticket, crate::player::AsidePhase::Playing, 12.0);
        gui.pending.clear();
        draw(&mut gui);
        draw(&mut gui);
        assert!(gui.app.peer_recs_clip_live());
        assert!(!moving(&mut gui), "a clip sounding: its reports are the news");
        gui.act(Act::Peer(peer_recs::PeerAct::Row(2)));
        draw(&mut gui);
        draw(&mut gui);
        assert!(actions::modal_open(&gui), "the lead's sheet");
        assert!(!moving(&mut gui), "under the sheet");
        peer_recs::kit::sounding(&mut gui, ticket, crate::player::AsidePhase::Paused, 12.0);
        draw(&mut gui);
        assert!(!moving(&mut gui), "paused");

        gui.act(Act::Nav(FILES_NAV));
        draw(&mut gui);
        draw(&mut gui);
        assert!(!moving(&mut gui), "left");
    }

    /// A Peer recs clip's report is news to a gated pass only when it moves
    /// what the room shows (`peer_recs::clip_face`): the engine reports a
    /// live clip every tick (120 ms), paused too, and the band's bar moves a
    /// cell in a tenth of the clip (peer-recs contract §1.8). Reports a few
    /// hundred milliseconds on draw nothing; one that moves the bar a cell,
    /// a pause and a resume draw. The legacy console words the bar's share
    /// in whole percent, so there a report that moves it a percent draws.
    #[test]
    fn a_clips_report_is_news_to_a_gated_pass_only_when_it_moves_the_band() {
        use crate::player::{AsidePhase, AsideStatus};
        crate::kit::theme::pin_modern_terminal();
        let _en = peer_recs::kit::english();
        let mut gui = peer_recs::kit::admin_room();
        gui.act(Act::Peer(peer_recs::PeerAct::Slot(2)));
        let ticket = peer_recs::kit::resolve(&mut gui).expect("Signal Fires plays");
        gui.pending.clear();
        let mut ctx = quiet_ctx(&gui);
        ctx.gate = true;
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        let report = |phase, position| Event::Aside(Some(AsideStatus { ticket, phase, position, duration: 30.0 }));
        // One pass with `events` in from the audio thread, its second's
        // redraw kept off: the band's row when it drew.
        let mut pass = |gui: &mut Gui, events: Vec<Event>| {
            for event in events {
                ctx.channels.event_tx.send(event).unwrap();
            }
            ctx.drawn = Instant::now();
            let before = ctx.drawn;
            frame(&mut terminal, gui, &mut ctx, &mut NoHost).unwrap();
            gui.pending.clear();
            let buffer = terminal.backend().0.buffer();
            (ctx.drawn != before).then(|| (0..100).map(|x| buffer[(x, 6)].symbol()).collect::<String>())
        };
        assert!(pass(&mut gui, vec![report(AsidePhase::Playing, 12.0)]).is_some(), "the clip sounds: the band");
        for _ in 0..3 {
            if pass(&mut gui, Vec::new()).is_none() {
                break;
            }
        }
        assert_eq!(pass(&mut gui, Vec::new()), None, "at rest");
        let tick = vec![report(AsidePhase::Playing, 12.12), report(AsidePhase::Playing, 12.24)];
        assert_eq!(pass(&mut gui, tick), None, "two ticks on, the bar on the same cell: no news");
        assert_eq!(gui.app.peer_recs_band().map(|band| band.position), Some(12.24), "though the App took them");
        let row = pass(&mut gui, vec![report(AsidePhase::Playing, 13.6)]).expect("the bar moved a cell");
        assert!(row.contains(&format!("{}{}", "▰".repeat(5), "▱".repeat(5))), "drawn: {row}");
        assert!(pass(&mut gui, vec![report(AsidePhase::Paused, 13.6)]).is_some(), "paused: the toggle");
        assert_eq!(pass(&mut gui, vec![report(AsidePhase::Paused, 13.6)]), None, "paused, said again");
        assert!(pass(&mut gui, vec![report(AsidePhase::Playing, 13.6)]).is_some(), "resumed");
        let _legacy = crate::kit::theme::legacy_glyphs_here();
        let row = pass(&mut gui, vec![report(AsidePhase::Playing, 13.74)]).expect("the legacy console: a percent");
        assert!(row.contains("46%"), "drawn: {row}");
        assert_eq!(pass(&mut gui, vec![report(AsidePhase::Playing, 13.75)]), None, "still 46%");
    }

    /// The gated pass whose tick ends a stowed ← →'s debounce (R8) draws,
    /// though nothing goes out: where no ask can go, as while the index
    /// scan is pending, the end takes `↻ asking…` down with no answer to
    /// come, and a pass drawing only on news left it up until the next
    /// news or the second's redraw. The passes before it, while the
    /// debounce runs, draw nothing.
    #[test]
    fn the_gated_pass_a_tab_steps_debounce_ends_in_draws() {
        use crate::tui::app::taste::TasteLatch;
        crate::kit::theme::pin_modern_terminal();
        let _en = peer_recs::kit::english();
        let mut gui = peer_recs::kit::admin_room();
        let mut ctx = quiet_ctx(&gui);
        ctx.gate = true;
        let mut terminal = Terminal::new(IoTest(TestBackend::new(100, 30))).unwrap();
        // One pass, with `news` from a key the loop would have read, its
        // second's redraw kept off: whether it drew, and the screen's text.
        let mut pass = |gui: &mut Gui, news: bool| {
            ctx.dirty |= news;
            ctx.drawn = Instant::now();
            let before = ctx.drawn;
            frame(&mut terminal, gui, &mut ctx, &mut NoHost).unwrap();
            gui.pending.clear();
            let buffer = terminal.backend().0.buffer();
            let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
            (ctx.drawn != before, text)
        };
        for _ in 0..3 {
            if !pass(&mut gui, false).0 {
                break;
            }
        }
        assert!(!pass(&mut gui, false).0, "at rest");
        gui.app.peer_recs.taste.latch = TasteLatch::ScanPending;
        peer_recs::kit::key(&mut gui, KeyCode::Right);
        assert!(gui.app.peer_recs_debouncing(), "the step's debounce runs");
        gui.pending.clear();
        // Its end held off the clock, however slow the passes, then brought
        // due.
        let far = Instant::now() + Duration::from_secs(3600);
        gui.app.peer_recs_debounce_due_at(far);
        let (drew, asking) = pass(&mut gui, true);
        assert!(drew && asking.contains("asking"), "the step drawn, asking: {asking}");
        assert!(!pass(&mut gui, false).0, "the debounce runs: nothing on screen moves");
        gui.app.peer_recs_debounce_due_at(Instant::now());
        let (drew, after) = pass(&mut gui, false);
        assert!(!gui.app.peer_recs_debouncing() && !gui.app.peer_recs_asking(), "ended, and no ask could go");
        assert!(drew, "the pass that ended it draws");
        assert!(!after.contains("asking"), "the asking taken down: {after}");
    }

    /// What the Peer recs room's frame tick changes after the frame drew it
    /// owes the next frame: a press that found no clip words its note there,
    /// and a gated pass would leave it unseen until news came.
    #[test]
    fn a_note_the_peer_recs_frame_tick_words_owes_the_next_frame() {
        use crate::api::peer_recs_door::{PeerRecsCmd, PeerRecsEvent};
        let _en = peer_recs::kit::english();
        let mut gui = peer_recs::kit::admin_room();
        draw(&mut gui);
        draw(&mut gui);
        assert!(!moving(&mut gui));
        gui.act(Act::Peer(peer_recs::PeerAct::Slot(7)));
        let ticket = peer_recs::kit::door(&gui.pending).into_iter().find_map(|cmd| match cmd {
            PeerRecsCmd::Preview { ticket, .. } => Some(ticket),
            _ => None,
        });
        gui.pending.clear();
        let answer = PeerRecsEvent::Preview { ticket: ticket.expect("a press resolves"), answer: Ok(None) };
        peer_recs::kit::land(&mut gui, answer);
        let words = rust_i18n::t!("gui.peer_recs.no_preview").to_string();
        let rows = draw(&mut gui).join("\n");
        assert!(!rows.contains(&words), "worded after this frame drew:\n{rows}");
        assert!(moving(&mut gui), "so the next frame is owed");
        let rows = draw(&mut gui).join("\n");
        assert!(rows.contains(&words), "and draws it:\n{rows}");
        assert!(!moving(&mut gui), "then nothing more");
    }

    #[test]
    fn the_setup_cards_offer_the_ways_in_and_build_waits_for_both() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        // At full width (queue folded) the methods sit inline on the card.
        gui.queue_open = false;
        let text = draw(&mut gui).join("\n");
        for needed in ["(not set)", "Use playing song", "Random song", "Browse library…"] {
            assert!(text.contains(needed), "missing {needed:?}:\n{text}");
        }
        assert!(text.contains("Build the journey"), "got:\n{text}");
        assert!(!text.contains("Build the journey ▸"), "not ready yet:\n{text}");

        gui.app.sonic.start = Some(track("lib/a.mp3", "Departure", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "Arrival", 210.0));
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Build the journey ▸"), "ready wears the arrow:\n{text}");
        // A filled card hides its methods and wears the clear instead.
        assert!(text.contains("[X]"), "got:\n{text}");
        assert!(!text.contains("Use playing song"), "filled cards hide the methods:\n{text}");

        // Squeezed by the open queue, an empty card offers the menu
        // instead of clipping the method row mid-word.
        gui.queue_open = true;
        gui.app.sonic.start = None;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("click or Enter to choose…"), "got:\n{text}");
        assert!(!text.contains("Use playing song"), "no clipped inline row:\n{text}");
    }

    #[test]
    fn the_results_wear_seed_tags_meters_and_the_verbs() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.sonic.stops = vec![
            stop("lib/a.mp3", "Vela", "Cassini IV", 0.0, 1.0),
            stop("lib/m.mp3", "Nadir", "Aphelion", 0.5, 0.84),
            stop("lib/b.mp3", "Boukman", "6AM", 1.0, 1.0),
        ];
        let text = draw(&mut gui).join("\n");
        for needed in [
            "(start)", "(end)", "▇  84", "Play ▸", "Queue all", "Save as playlist…",
            "Regenerate", "Start over", "TRACK", "MATCH",
        ] {
            assert!(text.contains(needed), "missing {needed:?}:\n{text}");
        }
        assert!(text.contains("Vela - Cassini IV"), "got:\n{text}");
    }

    /// With no session the room shows the offline page, and nobody sees the path
    /// under it, plotted before a sign-in ran out: no key works it, the cursor
    /// held or stowed, and the tips name none. Enter put its songs in the queue.
    /// A window left open over the room keeps its own keys.
    #[test]
    fn with_no_session_no_key_works_a_path_nobody_sees() {
        use crate::tui::app::{SonicSide, SonicView};
        let _en = crate::setup::tests::in_locale("en");
        let press = |gui: &mut Gui, code: KeyCode| handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        for (view, held) in [
            (SonicView::Results, true),
            (SonicView::Results, false),
            (SonicView::Setup, true),
            (SonicView::Setup, false),
        ] {
            let at = format!("{view:?}, held {held}");
            let mut gui = sonic_gui();
            gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
            gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
            gui.app.sonic.view = view;
            gui.app.sonic.fetched = true;
            gui.app.sonic.stops = vec![
                stop("lib/a.mp3", "Vela", "Cassini IV", 0.0, 1.0),
                stop("lib/b.mp3", "Boukman", "6AM", 1.0, 1.0),
            ];
            if held {
                press(&mut gui, KeyCode::Down);
                press(&mut gui, KeyCode::Down);
            }
            gui.app.connected = false;
            gui.config.gui.key_hints = true;
            gui.ui.key_hints = true;
            let stands = |gui: &Gui| {
                let path = &gui.app.sonic;
                let ends = (path.start.is_some(), path.end.is_some());
                let cursors = (gui.sonic.cursor, gui.sonic.rcursor);
                (path.view, ends, path.length, path.stops.len(), cursors, gui.app.queue.items.len())
            };
            let before = stands(&gui);
            let chars = ['a', 'x', 'b', 'e', 'E', 'r', 's', 'o'].map(KeyCode::Char);
            let walks = [KeyCode::Enter, KeyCode::Down, KeyCode::Up, KeyCode::Left, KeyCode::Right, KeyCode::Esc];
            for code in walks.into_iter().chain(chars) {
                assert!(!press(&mut gui, code));
                assert_eq!(stands(&gui), before, "{at}: {code:?}");
                assert!(gui.pending.is_empty() && !gui.modal_open(), "{at}: {code:?} asks and opens nothing");
            }
            let tips = draw(&mut gui).last().expect("the tips line").trim().to_string();
            assert_eq!(tips, t!("gui.tips.base"), "{at}");

            gui.sonic.menu = Some(SonicSide::Start);
            press(&mut gui, KeyCode::Down);
            press(&mut gui, KeyCode::Esc);
            assert_eq!((gui.sonic.menu, gui.sonic.menu_row), (None, 1), "{at}: the menu's own keys");
            gui.app.sonic_playlist_name = Some("Night".into());
            press(&mut gui, KeyCode::Char('s'));
            assert_eq!(gui.app.sonic_playlist_name.as_deref(), Some("Nights"), "{at}: the name's own keys");
        }
    }

    #[test]
    fn the_failure_states_name_themselves_and_retry_where_it_helps() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;

        gui.app.sonic.probe = true;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Asking the server why…"), "got:\n{text}");
        assert!(!text.contains("Retry"), "no promises while probing:\n{text}");

        gui.app.sonic.probe = false;
        gui.app.sonic.fetched = true;
        gui.app.sonic.empty = crate::tui::app::SonicEmpty::ScanPending;
        gui.app.sonic.note =
            Some("the server hasn't analyzed any music yet — a path needs the discovery scan to have run".into());
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("hasn't analyzed any music"), "got:\n{text}");
        assert!(!text.contains("! the server"), "a wait is no warning:\n{text}");
        assert!(text.contains("Retry"), "scan-pending is worth retrying:\n{text}");

        gui.app.sonic.empty = crate::tui::app::SonicEmpty::TurnedOff;
        gui.app.sonic.note = Some("sonic discovery has been switched off on this server".into());
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("! sonic discovery has been switched off"), "got:\n{text}");
        assert!(!text.contains("Retry"), "nothing to retry when the feature is gone:\n{text}");
    }

    /// A warning in the narrow room, the queue open, has its "! " before its
    /// first row alone, and says its last word in a language with no blanks to
    /// break at, though the room's own are in English as yet: wrapped by words
    /// such a sentence would stand on one row, cut.
    #[test]
    fn a_road_that_cannot_be_plotted_warns_to_its_last_word() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        gui.queue_open = true;
        gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.sonic.empty = crate::tui::app::SonicEmpty::NotAnalyzed;
        let note = "開始の曲はまだ解析されていません。解析はサーバーが自分のペースで進めます。";
        gui.app.sonic.note = Some(note.into());
        // The room's 47 cells, a wide character two of them.
        let rows: Vec<String> = draw(&mut gui).iter().map(|row| row.chars().skip(17).take(47).collect()).collect();
        let screen = rows.join("\n");
        let at = rows.iter().position(|row| row.starts_with("! ")).unwrap_or_else(|| panic!("no mark:\n{screen}"));
        assert!(rows[at + 1].starts_with("  ") && !rows[at + 1].starts_with("   "), "in under the words:\n{screen}");
        let said: String = [&rows[at], &rows[at + 1]].iter().flat_map(|row| row.split_whitespace()).collect();
        assert_eq!(said, format!("!{note}"), "\n{screen}");
    }

    #[test]
    fn an_armed_pick_banners_the_browse_and_stows_the_queue_add() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = browsing_gui();
        gui.app.capabilities.discovery_path = true;
        gui.app.capture = Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::Start));
        // Hover the Aurora row: without an armed pick this reveals the [+].
        gui.ui.pointer = Some(Position { x: 30, y: 7 });
        let lines = draw(&mut gui);
        // The banner stands over the room, in the browser where the
        // picking happens, and the room steps down a row under it; the
        // bar's note row is left to news. Keyboard hints are off, so the
        // "· Esc cancels" tail is cut and [X] stands for it.
        assert!(lines[2].contains("Pick the start song") && lines[2].contains("[X]"), "{:?}", lines[2]);
        assert!(!lines[2].contains("Esc cancels"), "{:?}", lines[2]);
        assert!(lines[3].contains("Files"), "the room a row lower: {:?}", lines[3]);
        let note_row = bar::note_rect(Rect { x: 0, y: 0, width: 100, height: 30 }, false).y as usize;
        assert!(!lines[note_row].contains("Pick the start song"), "not on the note row");
        let close_x = lines[2].chars().position(|c| c == '[').unwrap() as u16;
        assert_eq!(gui.ui.hit(Position { x: close_x, y: 2 }), Some(Act::CaptureCancel), "[X] lets the pick go");
        assert!(
            !lines[7].contains("[+]"),
            "an armed pick must not offer to queue: {:?}",
            lines[7]
        );

        gui.app.capture = None;
        let lines = draw(&mut gui);
        assert!(
            lines[7].contains("[+]"),
            "the hover [+] returns with the pick disarmed: {:?}",
            lines[7]
        );
    }

    #[test]
    fn a_browse_pick_lands_on_the_card_and_returns_home() {
        let mut gui = browsing_gui();
        gui.app.capabilities.discovery_path = true;
        gui.active = SONIC_NAV;
        gui.app.tab = Tab::SonicPath;
        gui.act(Act::SonBrowse(crate::tui::app::SonicSide::Start));
        assert_eq!(gui.active, FILES_NAV, "arming drops into the browser");
        assert!(gui.app.capture.is_some());

        // Clicking the Aurora track row answers the pick and goes home.
        gui.act(Act::PaneRow(List::Files, 3, RowVerb::Open));
        assert!(gui.app.capture.is_none(), "the pick was consumed");
        assert_eq!(gui.active, SONIC_NAV, "the answer returns to the room that asked");
        assert_eq!(
            gui.app.sonic.start.as_ref().map(|t| t.filepath.as_str()),
            Some("music/b.mp3")
        );
    }

    #[test]
    fn esc_cancels_a_pick_and_goes_home_too() {
        let mut gui = browsing_gui();
        gui.app.capabilities.discovery_path = true;
        gui.active = SONIC_NAV;
        gui.app.tab = Tab::SonicPath;
        gui.act(Act::SonBrowse(crate::tui::app::SonicSide::End));
        assert_eq!(gui.active, FILES_NAV);
        let quit = handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!quit);
        assert!(gui.app.capture.is_none(), "Esc disarms");
        assert_eq!(gui.active, SONIC_NAV, "and follows the cancel home");
        assert!(gui.app.sonic.end.is_none(), "nothing landed");
    }

    /// The banner's [X] on the Stats or the Admin tab goes home by the
    /// screens' own door, so the tab lets go of what it hosted on the way:
    /// the Stats page, the Admin room and its log's poll (stats-screen
    /// contract, the states; admin-screen clause 11) — then the room that
    /// asked (sonic-path clause 12).
    #[test]
    fn the_banners_x_on_stats_or_admin_lets_the_tab_go_on_the_way_home() {
        let _en = crate::setup::tests::in_locale("en");
        for screen in [Screen::Stats, Screen::Admin] {
            let mut gui = browsing_gui();
            // A server nobody answers for: the page and the room open, and
            // nothing a test does reaches out.
            gui.app.session.server = "http://host.invalid:3000".into();
            gui.app.session.server_id = "http://host.invalid:3000".into();
            gui.app.capabilities.discovery_path = true;
            gui.active = SONIC_NAV;
            gui.app.tab = Tab::SonicPath;
            gui.act(Act::SonBrowse(crate::tui::app::SonicSide::Start));
            gui.act(Act::Screen(screen));
            match screen {
                Screen::Stats => assert!(gui.stats.page.is_some(), "the Stats page is up"),
                _ => assert!(gui.admin.room.is_some() && gui.admin.log.running(), "the Admin room and its log are up"),
            }
            // The [X] on the banner's row, under the top bar, clicked as the
            // loop routes a click: past the tab's own page or room.
            let rows = draw(&mut gui);
            let x = rows[1].rfind("[X]").map(|i| rows[1][..i].chars().count() as u16 + 1);
            let act = x.and_then(|x| gui.ui.hit(Position { x, y: 1 }));
            assert_eq!(act, Some(Act::CaptureCancel), "{screen:?}: the banner's [X]: {:?}", rows[1]);
            press_at(&mut gui, x.unwrap(), 1);
            release_at(&mut gui, x.unwrap(), 1);
            assert!(gui.app.capture.is_none(), "{screen:?}: the pick let go");
            assert_eq!((gui.screen, gui.active, gui.app.tab), (Screen::Library, SONIC_NAV, Tab::SonicPath), "{screen:?}: home");
            assert!(gui.stats.page.is_none(), "{screen:?}: the Stats page went with the tab");
            assert!(gui.admin.room.is_none() && !gui.admin.log.running(), "{screen:?}: the Admin room and its log too");
        }
    }

    /// What a table of picks or windows does to a Gui: arms one, opens one.
    type Opens = fn(&mut Gui);

    fn esc(gui: &mut Gui) {
        handle_key(gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    }

    /// The five picks a room can arm, and the room each goes home to: the
    /// DJ's first song was asked from none.
    fn five_picks() -> [(&'static str, Opens, Option<usize>); 5] {
        use crate::tui::app::{Capture, SeedList, SonicSide};
        use discover::taste_bar::BarRoom;
        [
            ("Sonic path's", |gui| {
                gui.act(Act::SonBrowse(SonicSide::Start));
            }, Some(SONIC_NAV)),
            ("Discover's", |gui| <discover::Room as BarRoom>::choose_song(gui), Some(DISCOVER_NAV)),
            ("Peer recs'", |gui| <peer_recs::Room as BarRoom>::choose_song(gui), Some(PEER_RECS_NAV)),
            ("a seed list's", |gui| gui.app.capture = Some(Capture::Seeds(SeedList::LessLike)), Some(DJ_NAV)),
            ("the DJ's first song", |gui| {
                gui.act(Act::DjChoose(1));
            }, None),
        ]
    }

    /// A pick armed over Files.
    fn picking(arm: Opens) -> (Gui, crate::tui::app::Capture) {
        let mut gui = six_tools_gui();
        arm(&mut gui);
        gui.active = FILES_NAV;
        let pick = gui.app.capture.expect("a pick is armed");
        (gui, pick)
    }

    /// `screen` up by its own door, on a session no server answers for: the
    /// Stats page and the Admin room open, and nothing a test does reaches
    /// out.
    fn go(gui: &mut Gui, screen: Screen) {
        gui.app.session.server = "http://host.invalid:3000".into();
        gui.app.session.server_id = "http://host.invalid:3000".into();
        gui.act(Act::Screen(screen));
    }

    /// A key for a room the session has not does nothing, on whatever screen
    /// it is pressed. With a peer's session up, Playlists' digit on the Stats
    /// tab put the page away and showed the Library with nothing opened; on
    /// the Admin tab the room and its log went the same way. A room that is
    /// there still comes from both.
    #[test]
    fn a_key_for_a_room_that_is_not_there_leaves_the_screen_as_it_is() {
        let _en = crate::setup::tests::in_locale("en");
        let digit = |room: usize| KeyEvent::new(KeyCode::Char(char::from(b'1' + room as u8)), KeyModifiers::NONE);
        for screen in [Screen::Stats, Screen::Admin] {
            let mut gui = browsing_gui();
            go(&mut gui, screen);
            // A peer has no playlists, and this one plots no paths.
            gui.app.session.peer = Some(("http://host.invalid:3000".into(), 3));
            draw(&mut gui);
            for room in [PLAYLISTS_NAV, SONIC_NAV] {
                handle_key(&mut gui, digit(room));
                assert_eq!((gui.screen, gui.active), (screen, FILES_NAV), "{screen:?}, room {room}: nothing moves");
                let stands = match screen {
                    Screen::Stats => gui.stats.page.is_some(),
                    _ => gui.admin.room.is_some() && gui.admin.log.running(),
                };
                assert!(stands, "{screen:?}, room {room}: what the tab shows stands");
            }
            handle_key(&mut gui, digit(ALBUMS_NAV));
            assert_eq!((gui.screen, gui.active), (Screen::Library, ALBUMS_NAV), "{screen:?}: a room that is there");
        }
    }

    /// The windows that hear the keys on whichever screen they stand.
    fn windows_of_every_screen() -> [(&'static str, Opens); 12] {
        [
            ("the track sheet", |gui| {
                gui.app.now_playing = Some(track("music/a.mp3", "Night Drive", 252.0));
                gui.act(Act::NowMore);
            }),
            ("the DJ's question", |gui| gui.app.dj_chooser = Some(Default::default())),
            ("a DJ sheet", |gui| {
                gui.active = DJ_NAV;
                gui.act(Act::DjRowKey(dj::Row::Batch));
            }),
            ("the Seeds sheet", |gui| {
                gui.act(Act::DjQuick(dj::QuickAct::Press(dj::quick::QStop::Seeds)));
            }),
            ("quick config", |gui| {
                gui.act(Act::DjQuick(dj::QuickAct::Toggle));
            }),
            ("Recently played", |gui| {
                gui.app.dj_server = Some("http://host:3000".into());
                gui.act(Act::DjRecentOpen);
            }),
            ("Smart filters", |gui| {
                gui.app.dj_info = Some(crate::tui::worker::DjServerInfo {
                    version: Some("6.33.1".into()),
                    discovery: true,
                    discovery_ready: Some(true),
                    libraries: vec!["Music".into()],
                    mood_filters: true,
                    auto_dj: Some(1),
                });
                moods::open_for_dj(gui, false);
            }),
            ("the servers' form", |gui| {
                gui.act(Act::SrvAdd);
            }),
            ("a server's remove confirm", |gui| gui.servers.confirm = Some("http://host:3000".into())),
            ("a server's QR", |gui| {
                gui.servers.qr = Some(servers::Qr { code: "ABCD-EFGH".into(), lines: Vec::new(), art: None, label: "Home".into() });
            }),
            ("the server menu", |gui| gui.servers.drop_open = true),
            ("Add torrent's question", |gui| {
                let incoming = torrent::Incoming::Magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into());
                gui.torrent.chooser = Some(torrent::Chooser { incoming, row: None, dont_ask: false });
            }),
        ]
    }

    /// The windows that hear the keys on the Library alone, some of them
    /// only over their own room.
    fn windows_of_the_library() -> [(&'static str, Opens); 15] {
        use crate::tui::app::SonicSide;
        use crate::tui::app::keep::{KeepPin, KeepTarget};
        use discover::taste_bar::Menu;
        [
            ("a playlist's name dialog", |gui| {
                gui.act(Act::PlNew);
            }),
            ("a playlist's delete gate", |gui| gui.playlists.confirm = Some("Road trip".into())),
            ("Sonic path's menu", |gui| gui.sonic.menu = Some(SonicSide::Start)),
            ("Sonic path's save prompt", |gui| gui.app.sonic_playlist_name = Some("Departure".into())),
            ("Keep a copy", |gui| {
                let origin = crate::tui::app::Origin { server: "http://host:3000".into(), peer: Some(7) };
                gui.app.keep_open_off(KeepTarget::Folder { origin, path: "music/Air".into(), name: "Air".into() });
            }),
            ("the Copies list", |gui| gui.discover.copies = Some(keep::CopiesUi::default())),
            ("the mood filters", |gui| {
                gui.app.capabilities.mood_filters = true;
                gui.active = DISCOVER_NAV;
                gui.act(Act::Mood(moods::MoodAct::Open { key: false }));
            }),
            ("Based on in Discover", |gui| {
                gui.active = DISCOVER_NAV;
                gui.discover.bar.seeds = Some(Default::default());
            }),
            ("Discover's window list", |gui| {
                gui.active = DISCOVER_NAV;
                gui.discover.bar.menu = Some(Menu::Window(1));
            }),
            ("a tile's list", |gui| {
                gui.active = DISCOVER_NAV;
                let key = (7, "Borrowed Tapes".into(), "Ada".into());
                let pin = KeepPin::Tile { key, server: "Attic".into() };
                gui.discover.tile_list = Some(discover::TileList { pin, cursor: None });
            }),
            ("Based on in Peer recs", |gui| {
                gui.active = PEER_RECS_NAV;
                gui.peer_recs.bar.seeds = Some(Default::default());
            }),
            ("Peer recs' window list", |gui| {
                gui.active = PEER_RECS_NAV;
                gui.peer_recs.bar.menu = Some(Menu::Window(1));
            }),
            ("YouTube's Edit tags", |gui| {
                gui.active = YOUTUBE_NAV;
                gui.ytdl.draft.tags_open = true;
            }),
            ("YouTube's Format sheet", |gui| {
                gui.active = YOUTUBE_NAV;
                gui.ytdl.formats = Some(ytdl::FormatSheet { cursor: 0, job: None });
            }),
            ("a YouTube song's list", |gui| {
                gui.active = YOUTUBE_NAV;
                gui.act(Act::Yt(ytdl::YtAct::More(0)));
            }),
        ]
    }

    /// Esc lets any armed pick go on Now Playing, Stats and Admin as on the
    /// Library, and lands in the room that asked for it. It took the user to
    /// the Library with the pick still armed, or handed the keys about on
    /// Admin, while the banner on every one of them said that Esc cancels.
    /// The DJ's first song was asked from no room: the screen stays up, and
    /// the next Esc leaves it.
    #[test]
    fn esc_lets_a_pick_go_on_every_screen_and_lands_where_it_was_asked() {
        let _en = crate::setup::tests::in_locale("en");
        for screen in [Screen::NowPlaying, Screen::Stats, Screen::Admin] {
            for (what, arm, home) in five_picks() {
                let (mut gui, pick) = picking(arm);
                go(&mut gui, screen);
                draw(&mut gui);
                assert_eq!(gui.app.capture, Some(pick), "{what} pick goes along to {screen:?}");
                esc(&mut gui);
                assert_eq!(gui.app.capture, None, "{what} pick on {screen:?}: Esc lets it go");
                match home {
                    Some(nav) => assert_eq!((gui.screen, gui.active), (Screen::Library, nav), "{what} pick on {screen:?}: home"),
                    None => {
                        assert_eq!(gui.screen, screen, "{what} pick: {screen:?} stays");
                        esc(&mut gui);
                        assert_eq!(gui.screen, Screen::Library, "{what} pick: the next Esc leaves {screen:?}");
                    }
                }
            }
        }
    }

    /// With a pick armed, what a screen itself has open takes Esc first, and
    /// the pick stands until the next: Now Playing's word field and the two
    /// pickers lent to it, and the Stats page's period list. (An Admin
    /// room's are in admin.rs.) The DJ's first song used to go from under
    /// the period list, which stayed up.
    #[test]
    fn what_a_screen_has_open_takes_esc_before_a_pick() {
        let _en = crate::setup::tests::in_locale("en");
        let cases: [(&str, Screen, Opens); 4] = [
            ("the word field", Screen::NowPlaying, |gui| gui.app.dj_keyword = Some(String::new())),
            ("the sources picker", Screen::NowPlaying, |gui| gui.app.dj_panel.sources = Some(Default::default())),
            ("the genres picker", Screen::NowPlaying, |gui| gui.app.dj_panel.genres = Some(Default::default())),
            ("the period list", Screen::Stats, |gui| {
                handle_key(gui, KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
            }),
        ];
        for (open, screen, opens) in cases {
            for (what, arm, _) in five_picks() {
                let (mut gui, pick) = picking(arm);
                go(&mut gui, screen);
                opens(&mut gui);
                assert!(gui.page_has_esc(), "{open} is up");
                esc(&mut gui);
                assert!(!gui.page_has_esc(), "{open}, {what} pick: Esc closes it");
                assert_eq!((gui.app.capture, gui.screen), (Some(pick), screen), "{open}, {what} pick: it stands");
                esc(&mut gui);
                assert_eq!(gui.app.capture, None, "{open}, {what} pick: the next Esc is the pick's");
            }
        }
    }

    /// Every window takes Esc before every pick, on each screen where it
    /// hears the keys, and the next Esc is the pick's (one Esc, one layer).
    /// Under a playlist's dialog, Sonic path's menu or a tile's list the
    /// pick used to go and the window stay; the DJ's first song went from
    /// under the servers' form, its menu and the torrent question too.
    #[test]
    fn every_window_takes_esc_before_every_pick() {
        let _en = crate::setup::tests::in_locale("en");
        let up = |gui: &Gui| gui.window_here() || gui.servers.drop_open;
        let everywhere = [Screen::Library, Screen::NowPlaying, Screen::Stats, Screen::Admin, Screen::Device];
        let shared = windows_of_every_screen().into_iter().map(|(window, opens)| (window, opens, &everywhere[..]));
        let library = windows_of_the_library().into_iter().map(|(window, opens)| (window, opens, &everywhere[..1]));
        for (window, opens, screens) in shared.chain(library) {
            for &screen in screens {
                for (what, arm, _) in five_picks() {
                    let at = format!("{window} on {screen:?}, {what} pick");
                    let (mut gui, pick) = picking(arm);
                    opens(&mut gui);
                    (gui.screen, gui.app.fullscreen) = (screen, screen == Screen::NowPlaying);
                    assert!(up(&gui), "{at}: the window is up");
                    esc(&mut gui);
                    assert!(!up(&gui), "{at}: Esc closes the window");
                    assert_eq!((gui.app.capture, gui.screen), (Some(pick), screen), "{at}: the pick stands");
                    // The MP3 Player tab's Esc is its page's.
                    if screen == Screen::Device {
                        continue;
                    }
                    gui.active = FILES_NAV;
                    esc(&mut gui);
                    assert_eq!(gui.app.capture, None, "{at}: the next Esc is the pick's");
                }
            }
        }
    }

    /// What has the keys as a window has and is none of the GUI's modals: a
    /// page's own, and the pickers that Now Playing borrows of Auto DJ.
    fn windows_that_are_no_modals() -> [(&'static str, Opens); 3] {
        [
            ("the Stats page's period list", |gui| {
                go(gui, Screen::Stats);
                handle_key(gui, KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
            }),
            ("the sources picker", |gui| {
                go(gui, Screen::NowPlaying);
                gui.app.dj_panel.sources = Some(Default::default());
            }),
            ("the genres picker", |gui| {
                go(gui, Screen::NowPlaying);
                gui.app.dj_panel.genres = Some(Default::default());
            }),
        ]
    }

    /// With the window under the screens' size a window left up is drawn
    /// nowhere, and had the keys all the same: a "y" removed a server that
    /// nobody saw asked about, and Enter sent a form. So had a dialog of the
    /// page's. The player's own keys work there, and nothing else does.
    #[test]
    fn no_key_answers_a_window_that_the_mini_player_hides() {
        let _en = crate::setup::tests::in_locale("en");
        let up = |gui: &Gui| gui.window_here() || gui.page_modal_up() || gui.lent_picker_up();
        let press = |gui: &mut Gui, code: KeyCode| handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        // The server menu is no window: any key closes it.
        let shared = windows_of_every_screen().into_iter().filter(|(window, _)| *window != "the server menu");
        for (window, opens) in shared.chain(windows_of_the_library()).chain(windows_that_are_no_modals()) {
            let mut gui = six_tools_gui();
            gui.active = FILES_NAV;
            opens(&mut gui);
            assert!(up(&gui), "{window} is up");
            draw_sized(&mut gui, 70, 20);
            for code in ['y', 'n', 'x', 'p', ' '].map(KeyCode::Char).into_iter().chain([KeyCode::Down, KeyCode::Backspace, KeyCode::Enter, KeyCode::Esc]) {
                assert!(!press(&mut gui, code) && up(&gui), "{window}, {code:?}");
            }
            let volume = gui.app.volume;
            press(&mut gui, KeyCode::Char('-'));
            assert!(gui.app.volume < volume, "{window}: the player's own keys work");
            assert!(press(&mut gui, KeyCode::Char('q')), "{window}: and q quits");
            // Drawn again, it has its keys.
            device::drawn_as_mini(&mut gui, false);
            esc(&mut gui);
            assert!(!up(&gui), "{window}: Esc closes it");
        }
    }

    /// What comes by itself opens over no window that is up, on any screen: the
    /// keys meant for the one went to the other. Nor under the quit's gate, nor
    /// in the mini player, where nobody would see it.
    #[test]
    fn no_window_opens_by_itself_while_one_is_up() {
        let _en = crate::setup::tests::in_locale("en");
        for (window, opens) in windows_of_every_screen().into_iter().chain(windows_of_the_library()).chain(windows_that_are_no_modals()) {
            let mut gui = six_tools_gui();
            gui.active = FILES_NAV;
            assert!(gui.free_for_a_window(), "{window} is to come");
            opens(&mut gui);
            assert!(!gui.free_for_a_window(), "{window} is up");
            esc(&mut gui);
            assert!(gui.free_for_a_window(), "{window} is closed");
        }
        let mut gui = six_tools_gui();
        gui.active = FILES_NAV;
        gui.device.quit_gate = true;
        assert!(!gui.free_for_a_window(), "the quit's gate");
        gui.device.quit_gate = false;
        draw_sized(&mut gui, 70, 20);
        assert!(!gui.free_for_a_window(), "the mini player");
        draw(&mut gui);
        assert!(gui.free_for_a_window(), "grown back");
    }

    /// A session that ran out as a word was being typed brought its sign-in up
    /// over it, and the next letters went into the account's name. The sign-in
    /// waits for the word, and the line at the bottom says so: in a room's
    /// field, and in Now Playing's, which does not say where its caret is. A
    /// field that has the keys and no word holds nothing back. Nor does the
    /// form come between the two where a window that lay over the word closes:
    /// under it, no field is known to have the keys.
    #[test]
    fn a_sign_in_waits_for_the_word_that_is_being_typed() {
        let _en = crate::setup::tests::in_locale("en");
        type Types = fn(&mut Gui, &str);
        let fields: [(&str, Opens, Types); 2] = [
            (
                "YouTube's link",
                |gui| {
                    gui.act(Act::Nav(YOUTUBE_NAV));
                },
                |gui, words| gui.ytdl.draft.link = tui_input::Input::new(words.to_string()),
            ),
            (
                "Now Playing's word",
                |gui| {
                    gui.act(Act::Screen(Screen::NowPlaying));
                },
                |gui, words| gui.app.dj_keyword = Some(words.to_string()),
            ),
        ];
        for (field, opens, types) in fields {
            for words in ["", "moon"] {
                let mut gui = every_room_gui();
                opens(&mut gui);
                types(&mut gui, words);
                draw(&mut gui);
                let token = gui.app.session.token.clone();
                frame_with(&mut gui, vec![Event::Unauthorized { token }]);
                assert_eq!(gui.servers.form.is_some(), words.is_empty(), "{field}: {words:?}");
                if words.is_empty() {
                    continue;
                }
                frame_with(&mut gui, Vec::new());
                assert!(gui.servers.form.is_none(), "{field}: it is there still, with no session");
                assert_eq!(gui.note().map(|(text, _)| text).as_deref(), Some("this server needs a sign-in"), "{field}");
                for up in [true, false, false] {
                    let code = || servers::Qr { code: "ABCD-EFGH".into(), lines: Vec::new(), art: None, label: "Home".into() };
                    gui.servers.qr = up.then(code);
                    frame_with(&mut gui, Vec::new());
                    assert!(gui.servers.form.is_none(), "{field}: under a code's window, and after it");
                }
                types(&mut gui, "");
                frame_with(&mut gui, Vec::new());
                assert!(gui.servers.form.is_some(), "{field}: the word is done with");
            }
        }
    }

    /// While a sign-in waited, every second press on repeat brought its words
    /// back over the answer: the press was done with the note that the App's
    /// had covered, and the same one, set again, was taken for a new one. As it
    /// begins to wait it is news, whatever the App had said before.
    #[test]
    fn a_sign_in_that_waits_covers_no_answer() {
        let _en = crate::setup::tests::in_locale("en");
        let says = |gui: &Gui| gui.note().map(|(text, _)| text).unwrap_or_default();
        let mut gui = every_room_gui();
        gui.act(Act::Nav(YOUTUBE_NAV));
        gui.ytdl.draft.link = tui_input::Input::new("moon".into());
        gui.act(Act::Repeat);
        frame_with(&mut gui, Vec::new());
        assert_eq!(says(&gui), "repeat: all");
        let refused = runs_out(&gui);
        frame_with(&mut gui, vec![refused]);
        assert!(gui.servers.form.is_none() && servers::waits(&gui).is_some(), "a link is being typed");
        assert_eq!(says(&gui), "this server needs a sign-in");
        for answer in ["repeat: one", "repeat: off", "repeat: all"] {
            let on = |at: &Position| gui.ui.hit(*at) == Some(Act::Repeat);
            let at = (0..30).flat_map(|y| (0..100).map(move |x| Position { x, y })).find(on).expect("repeat's button");
            press_at(&mut gui, at.x, at.y);
            release_at(&mut gui, at.x, at.y);
            frame_with(&mut gui, Vec::new());
            assert_eq!(says(&gui), answer);
        }
        // What the shell says twice is news twice, here as ever.
        for _ in 0..2 {
            gui.pressed();
            gui.note = Some(("Queue saved".into(), false));
            frame_with(&mut gui, Vec::new());
            assert_eq!(says(&gui), "Queue saved");
            gui.act(Act::Repeat);
            frame_with(&mut gui, Vec::new());
            assert!(says(&gui).starts_with("repeat"), "{}", says(&gui));
        }
    }

    /// The session ran out: every request of it is refused.
    fn runs_out(gui: &Gui) -> Event {
        Event::Unauthorized { token: gui.app.session.token.clone() }
    }

    /// The word sent, or the window closed, more letters can be on their way
    /// there all the same: they went into the account's name. The sign-in opens
    /// once the hands have rested for a moment, and the pointer may move.
    #[test]
    fn a_sign_in_waits_until_the_hands_rest() {
        let _en = crate::setup::tests::in_locale("en");
        let hands: [(&str, Opens); 2] = [
            ("a key", |gui| {
                let mut ctx = quiet_ctx(gui);
                input(gui, &mut ctx, TermEvent::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)));
            }),
            ("a press", |gui| press_at(gui, 50, 15)),
        ];
        for (what, by) in hands {
            let mut gui = every_room_gui();
            draw(&mut gui);
            by(&mut gui);
            let refused = runs_out(&gui);
            frame_with(&mut gui, vec![refused]);
            assert!(gui.servers.form.is_none(), "{what} a moment ago");
            assert_eq!(gui.note().map(|(text, _)| text).as_deref(), Some("this server needs a sign-in"), "{what}");
            gui.pressed_at = gui.pressed_at.map(|at| at - Duration::from_secs(1));
            pointer_at(&mut gui, MouseEventKind::Moved, 40, 12);
            frame_with(&mut gui, Vec::new());
            assert!(gui.servers.form.is_some(), "{what}, and a second of rest");
        }
        // A server picked by the press before asks for it by that.
        let mut gui = every_room_gui();
        press_at(&mut gui, 50, 15);
        gui.config.servers = vec![config::ServerEntry { url: "http://host.invalid:3000".into(), ..Default::default() }];
        servers::switch_to(&mut gui, 0);
        let (server, token) = (gui.app.session.server_id.clone(), gui.app.session.token.clone());
        frame_with(&mut gui, vec![Event::NeedsLogin { server: server.clone(), id: server, token }]);
        assert!(gui.servers.form.is_some(), "picked");
    }

    /// The Stats page and the MP3 Player tab have no line for what is said, and
    /// nothing said there that a sign-in waits. The line of their keys says it.
    #[test]
    fn a_page_says_in_its_line_of_keys_that_a_sign_in_waits() {
        let _en = crate::setup::tests::in_locale("en");
        for screen in [Screen::Stats, Screen::Device] {
            let mut gui = every_room_gui();
            gui.config.gui.key_hints = true;
            go(&mut gui, screen);
            gui.pressed();
            let refused = runs_out(&gui);
            let last = frame_with(&mut gui, vec![refused]).pop().unwrap();
            assert_eq!(last.trim(), "this server needs a sign-in", "{screen:?}");
            gui.pressed_at = None;
            let last = frame_with(&mut gui, Vec::new()).pop().unwrap();
            assert!(gui.servers.form.is_some() && !last.contains("needs a sign-in"), "{screen:?}: {last}");
        }
    }

    /// Any Connected had the page and the room that are up opened afresh, and
    /// what stood on them went. Not one that nobody waits for: a server's that
    /// was left before it answered, or a code's that was called off.
    #[test]
    fn an_answer_that_nobody_waits_for_leaves_the_page_as_it_is() {
        let _en = crate::setup::tests::in_locale("en");
        let answers = || {
            let barn = || "http://barn.invalid:3000".to_string();
            let left = || Event::Connected { server: barn(), id: barn(), username: None, token: None, ping: Box::default() };
            vec![left(), Event::Dialled { dial: 7, answer: Box::new(left()) }]
        };
        for screen in [Screen::Stats, Screen::Admin] {
            let mut gui = every_room_gui();
            go(&mut gui, screen);
            // Opened afresh, they would be back.
            (gui.stats.page, gui.admin.room) = (None, None);
            let (_, asked) = pass_with(&mut gui, answers());
            assert!(gui.stats.page.is_none() && gui.admin.room.is_none(), "{screen:?}");
            assert!(asked.is_empty() && gui.app.session.server_id.contains("host.invalid"), "{screen:?}: {asked:?}");
        }
    }

    /// A pasted code's answer comes under the number of its dial, by which the
    /// servers' layer knows it. All after that layer are handed the answer
    /// alone: under its number it is none to the App, and the form would go
    /// with no server opened.
    #[test]
    fn a_pasted_codes_server_opens_by_way_of_the_loop() {
        let _en = crate::setup::tests::in_locale("en");
        let _scratch = config::testing::Scratch::new("gui-code-in-the-loop");
        const BRIDGE: &str = "http://127.0.0.1:41999";
        let (code, id) = crate::quickconnect::testing::code_for(9);
        let mut gui = every_room_gui();
        gui.act(Act::SrvAdd);
        gui.act(Act::FormMethod(1));
        // The page looks for servers on this network: no test does.
        gui.pending.clear();
        gui.servers.form.as_mut().unwrap().code = code;
        gui.act(Act::FormSubmit);
        let up = Event::TunnelUp { id: id.clone(), local_url: BRIDGE.into(), local_token: "lt".into() };
        let (_, asked) = pass_with(&mut gui, vec![up]);
        let dial = asked.iter().find_map(|ask| if let ApiCmd::Dial { dial, .. } = ask { Some(*dial) } else { None });
        let dial = dial.unwrap_or_else(|| panic!("nobody was asked: {asked:?}"));
        assert_ne!(gui.app.session.server_id, id);

        let answer = Event::Connected { server: BRIDGE.into(), id: id.clone(), username: None, token: None, ping: Box::default() };
        let (_, asked) = pass_with(&mut gui, vec![Event::Dialled { dial, answer: Box::new(answer) }]);
        assert!(gui.app.connected && gui.servers.form.is_none());
        assert_eq!((gui.app.session.server_id.as_str(), gui.app.session.server.as_str()), (id.as_str(), BRIDGE));
        assert!(matches!(asked.first(), Some(ApiCmd::Seat { identity, .. }) if *identity == id), "{asked:?}");
    }

    /// On the Library a filter kept on the list and the queue panel, while it
    /// has the keys, have Esc before every pick. The DJ's first song went
    /// from under both, and left them as they were.
    #[test]
    fn a_kept_filter_and_the_queue_take_esc_before_every_pick() {
        use crate::tui::app::Focus;
        let _en = crate::setup::tests::in_locale("en");
        for (what, arm, _) in five_picks() {
            let (mut gui, pick) = picking(arm);
            gui.act(Act::Nav(FILES_NAV));
            gui.app.files.set(vec![Entry::Track { label: "Aurora".into(), track: Box::new(track("music/b.mp3", "Aurora", 228.0)) }]);
            for code in [KeyCode::Char('f'), KeyCode::Char('a'), KeyCode::Enter] {
                handle_key(&mut gui, KeyEvent::new(code, KeyModifiers::NONE));
            }
            assert_eq!((gui.app.files.filter.as_str(), gui.app.capture), ("a", Some(pick)), "{what} pick: a filter kept under it");
            gui.queue_open = true;
            gui.app.focus = Focus::Queue;
            esc(&mut gui);
            assert_eq!((gui.app.focus, gui.app.capture), (Focus::Browser, Some(pick)), "{what} pick: the queue gives the keys back");
            esc(&mut gui);
            assert_eq!((gui.app.files.filter.as_str(), gui.app.capture), ("", Some(pick)), "{what} pick: the filter goes");
            esc(&mut gui);
            assert_eq!(gui.app.capture, None, "{what} pick: the next Esc is the pick's");
        }
    }

    /// A row that is merely held has no Esc before a pick, in the rooms whose
    /// own keys come before the shell's either, nor has the room that opens
    /// from Settings: the pick goes, and for the DJ's first song, asked from
    /// no room, all is as it was. (Add from YouTube's list is in ytdl.rs.)
    #[test]
    fn a_row_merely_held_leaves_esc_to_every_pick() {
        let _en = crate::setup::tests::in_locale("en");
        type Held = fn(&Gui) -> bool;
        let rooms: [(&str, Opens, Held); 3] = [
            (
                "the Auto DJ room",
                |gui| {
                    gui.active = DJ_NAV;
                    gui.dj.cursor = Some(dj::Item::Toggle);
                },
                |gui| gui.active == DJ_NAV && gui.dj.cursor.is_some(),
            ),
            (
                "Add torrent",
                |gui| {
                    gui.active = TORRENT_NAV;
                    gui.torrent.cursor = Some(torrent::Row::File);
                },
                |gui| gui.active == TORRENT_NAV && gui.torrent.cursor.is_some(),
            ),
            (
                "Manage servers",
                |gui| {
                    gui.active = SETTINGS_NAV;
                    gui.settings_room = Some(SettingsRoom::Servers);
                },
                |gui| gui.in_settings_room(SettingsRoom::Servers),
            ),
        ];
        for (room, hold, held) in rooms {
            for (what, arm, home) in five_picks() {
                let (mut gui, _) = picking(arm);
                hold(&mut gui);
                assert!(held(&gui), "{room}: up");
                esc(&mut gui);
                assert_eq!(gui.app.capture, None, "{room}, {what} pick: Esc lets it go");
                match home {
                    Some(nav) => assert_eq!(gui.active, nav, "{room}, {what} pick: home"),
                    None => {
                        assert!(held(&gui), "{room}, {what} pick: as it was");
                        esc(&mut gui);
                        assert!(!held(&gui), "{room}: the next Esc is its own");
                    }
                }
            }
        }
        // The link box is typed in: a field, so its Esc comes first.
        let (mut gui, pick) = picking(five_picks()[0].1);
        gui.active = TORRENT_NAV;
        gui.torrent.cursor = Some(torrent::Row::Magnet);
        esc(&mut gui);
        assert_eq!((gui.torrent.cursor, gui.app.capture), (None, Some(pick)), "the keys back from the link");
        esc(&mut gui);
        assert_eq!(gui.app.capture, None, "and then the pick's");
    }

    /// A window of the Library's left standing under another screen hears no
    /// key there, so it does not hold the pick either: one Esc lets it go.
    /// Counted as a window, it would leave the banner up and Esc doing
    /// nothing for it.
    #[test]
    fn a_window_that_hears_no_key_does_not_keep_a_pick() {
        let _en = crate::setup::tests::in_locale("en");
        for (window, opens) in windows_of_the_library() {
            for screen in [Screen::NowPlaying, Screen::Stats, Screen::Admin] {
                for (what, arm, _) in five_picks() {
                    let (mut gui, _) = picking(arm);
                    opens(&mut gui);
                    gui.screen = screen;
                    esc(&mut gui);
                    assert_eq!(gui.app.capture, None, "{window} under {screen:?}, {what} pick");
                }
            }
        }
    }

    /// The footer's words about Esc and Enter with a pick armed, off the
    /// Library: a tab's own line, its part on Esc told as the pick's, in the
    /// place where it stood; as it was under the tab's own dialog. And on
    /// the Library the pick's line, but not under a window, where the DJ's
    /// used to show over the servers' form.
    #[test]
    fn the_tips_under_a_pick_say_what_esc_does_there() {
        use crate::tui::app::{Capture, Focus};
        let _en = crate::setup::tests::in_locale("en");
        let (mut gui, _) = picking(five_picks()[0].1);
        gui.config.gui.key_hints = true;
        let footer = |gui: &mut Gui| draw(gui).pop().expect("the footer's row").trim().to_string();
        go(&mut gui, Screen::Admin);
        assert_eq!(footer(&mut gui), "↑ ↓ rooms · Enter open · Tab focus · L log · Esc cancels the pick · q quit");
        gui.app.capture = Some(Capture::DjSeed);
        assert_eq!(footer(&mut gui), "↑ ↓ rooms · Enter open · Tab focus · L log · Esc leaves the DJ waiting · q quit");
        // The queue panel's keys were left on the Library, with the panel;
        // and under the server menu, which Esc closes, nothing is told of
        // the pick.
        gui.queue_open = true;
        gui.app.focus = Focus::Queue;
        assert_eq!(footer(&mut gui), "↑ ↓ rooms · Enter open · Tab focus · L log · Esc leaves the DJ waiting · q quit");
        gui.app.focus = Focus::Browser;
        gui.servers.drop_open = true;
        let own = admin::tips(&gui);
        assert_eq!(footer(&mut gui), own.trim(), "the tab's own line under the menu");
        gui.servers.drop_open = false;
        go(&mut gui, Screen::Stats);
        let told = footer(&mut gui);
        assert!(told.ends_with("Esc leaves the DJ waiting"), "{told}");
        handle_key(&mut gui, KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
        let list = stats::tips(&gui);
        assert_eq!(footer(&mut gui), list.trim(), "the period list's own keys");
        esc(&mut gui);
        go(&mut gui, Screen::Library);
        assert_eq!(footer(&mut gui), t!("gui.tips.dj_pick"));
        gui.act(Act::SrvAdd);
        assert_eq!(footer(&mut gui), t!("gui.tips.srv_choose"), "the servers' form's");
        esc(&mut gui);
        // No room for the pick's part: Esc is not named, for what it would
        // say is no longer so.
        go(&mut gui, Screen::Admin);
        let narrow = under_a_pick(&gui, admin::tips(&gui), 70);
        assert_eq!(narrow, "↑ ↓ rooms · Enter open · Tab focus · L log · q quit");
    }

    /// A window has the keys, over the queue panel that had them and over the
    /// Auto DJ room. The footer went on naming the panel's, or the room's:
    /// under Add a server, Smart filters and most others.
    #[test]
    fn under_a_window_the_footer_names_no_key_of_the_queues_or_the_auto_dj_rooms() {
        use crate::tui::app::Focus;
        let _en = crate::setup::tests::in_locale("en");
        let told = |gui: &Gui| actions::tips(gui).or_else(|| dj::tips(gui));
        for (active, focus) in [(FILES_NAV, Focus::Queue), (DJ_NAV, Focus::Browser)] {
            let under = || {
                let mut gui = six_tools_gui();
                (gui.queue_open, gui.active, gui.app.focus) = (true, active, focus);
                gui
            };
            // The server menu is no window: any key closes it and goes on.
            let shared = windows_of_every_screen().into_iter().filter(|(window, _)| *window != "the server menu");
            for (window, opens) in shared.chain(windows_of_the_library()) {
                let mut gui = under();
                let beneath = told(&gui).expect("the panel's, or the room's");
                opens(&mut gui);
                assert_ne!(told(&gui), Some(beneath), "{window}");
            }
            let mut gui = under();
            gui.config.gui.key_hints = true;
            gui.act(Act::SrvAdd);
            assert_eq!(draw(&mut gui).pop().unwrap().trim(), t!("gui.tips.srv_choose"));
        }
    }

    /// No language's footer on Now Playing, Stats or Admin says that Enter
    /// picks, or that Esc goes to the Library, while a pick is armed: Enter
    /// answers one on the Library alone, and Esc is the pick's. All ten said
    /// the first on every screen.
    #[test]
    fn no_languages_tips_off_the_library_offer_a_picks_enter() {
        let codes = ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];
        let Some(code) = crate::setup::tests::in_own_process(&codes) else { return };
        // A wide glyph's second cell reads as a space: compare without any.
        let bare = |text: &str| text.replace(' ', "");
        for screen in [Screen::NowPlaying, Screen::Stats, Screen::Admin, Screen::Library] {
            for (what, arm, _) in five_picks() {
                let (mut gui, pick) = picking(arm);
                gui.config.gui.key_hints = true;
                go(&mut gui, screen);
                let line = bare(&draw(&mut gui).pop().expect("the footer's row"));
                let keys = pick_keys(pick);
                let parts: Vec<&str> = keys.split(" · ").collect();
                let [_, enter, ours] = parts[..] else { panic!("{code}: {keys}") };
                if screen == Screen::Library {
                    assert!(line.contains(&bare(enter)), "{code}, {what} pick: Enter picks on the Library: {line}");
                    continue;
                }
                assert!(!line.contains(&bare(enter)), "{code}, {what} pick on {screen:?}: {line}");
                assert!(!line.contains(&bare(&t!("gui.tips.stats_back"))), "{code}, {what} pick on {screen:?}: {line}");
                if screen != Screen::NowPlaying {
                    let key = ours.split(' ').next().unwrap_or_default();
                    assert!(line.contains(&bare(ours)) || !line.contains(key), "{code}, {what} pick on {screen:?}: {line}");
                }
            }
        }
    }

    #[test]
    fn an_in_place_edit_in_results_rebuilds_immediately() {
        // Clause 22: the old journey is wrong the moment its anchor moved.
        let mut gui = sonic_gui();
        gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.now_playing = Some(track("lib/n.mp3", "Now", 190.0));
        gui.act(Act::SonUse(crate::tui::app::SonicSide::Start));
        assert_eq!(gui.app.sonic.view, crate::tui::app::SonicView::Results, "rebuilt in place");
        assert!(gui.app.sonic.pending, "a fresh build is on the wire");
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(crate::tui::worker::ApiCmd::Journey { .. })
            )),
            "the rebuild was asked for"
        );
    }

    /// "Use playing song" took whatever played, another server's song too, and
    /// Build sent its path to the server browsed, which has another song there
    /// or none. That song is no end here (sonic-path clause 1), and the line at
    /// the bottom says where to pick one. The server's own is taken.
    #[test]
    fn use_playing_song_takes_no_song_of_another_server() {
        use crate::tui::app::{Origin, Queued, SonicSide};
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        (gui.app.session.server, gui.app.session.server_id) = (OFFICE.into(), OFFICE.into());
        let song = track("lib/n.mp3", "Now", 190.0);
        gui.app.now_playing = Some(song.clone());
        for (server, peer, taken) in [(ATTIC, None, false), (OFFICE, Some(3), false), (OFFICE, None, true)] {
            let origin = Origin { server: server.into(), peer };
            gui.app.queue.replace(vec![Queued { origin, dj: None, track: song.clone() }]);
            gui.app.queue.current = Some(0);
            gui.act(Act::SonMenu(SonicSide::Start));
            gui.act(Act::SonUse(SonicSide::Start));
            let what = format!("a song of {server}, {peer:?}");
            assert_eq!(gui.app.sonic.start.is_some(), taken, "{what}");
            let refused = (!taken).then(|| (format!("Pick a track on {OFFICE}"), true));
            assert_eq!(gui.note.take(), refused, "{what}");
            assert!(gui.sonic.menu.is_none(), "{what}: the menu closes either way");
        }
    }

    #[test]
    fn the_menu_opens_from_a_chip_and_the_keyboard_walks_it() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        gui.act(Act::SonMenu(crate::tui::app::SonicSide::End));
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("End song"), "the menu names its side:\n{text}");
        assert!(text.contains("Random song"), "got:\n{text}");
        // ↓ ↓ Enter picks Browse library — the third row.
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(gui.sonic.menu.is_none(), "the choice closes the menu");
        assert!(
            matches!(gui.app.capture, Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::End))),
            "browse arms the capture for the side that asked"
        );
    }

    #[test]
    fn the_results_list_scrolls_under_the_wheel() {
        // The wheel scrolls the view, never the selection (the kit's table
        // law) — and the sonic list is one of the wheel's rooms, exactly
        // like Files. Regression: the room shipped without its arm in the
        // wheel router, so trackpad swipes did nothing here.
        let mut gui = sonic_gui();
        gui.app.sonic.start = Some(track("lib/a.mp3", "A", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "B", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.sonic.stops = (0..20)
            .map(|i| stop(&format!("lib/{i}.mp3"), "Artist", &format!("Stop {i:02}"), f64::from(i) / 19.0, 0.8))
            .collect();

        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Stop 00"), "the top of the list first:\n{text}");

        for _ in 0..6 {
            gui.act(Act::ScrollBy(List::Sonic, 1));
        }
        let text = draw(&mut gui).join("\n");
        assert!(!text.contains("Stop 00"), "the wheel moved the window:\n{text}");
        assert!(text.contains("Stop 07"), "later stops rolled into view:\n{text}");
        assert!(gui.sonic.rcursor.is_none(), "the wheel never touches the selection");

        // And back up past the top clamps instead of wrapping.
        for _ in 0..30 {
            gui.act(Act::ScrollBy(List::Sonic, -1));
        }
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Stop 00"), "scrolled home:\n{text}");
    }

    #[test]
    fn the_wheel_router_splits_queue_nav_and_room() {
        // The refactor's dividend: the router is a method, so the split is
        // testable instead of living inline in the event loop.
        let mut gui = sonic_gui();
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.sonic.stops = (0..20)
            .map(|i| stop(&format!("lib/{i}.mp3"), "A", &format!("S{i}"), 0.5, 0.8))
            .collect();
        draw(&mut gui); // seats last_width for the queue split

        // Over the content column, the active room answers.
        gui.wheel(Position { x: 40, y: 10 }, 1);
        assert_eq!(gui.sonic.results.scroll, 1, "the room's wheel");
        // Over the open queue, the queue answers — the room stands still.
        gui.wheel(Position { x: 90, y: 10 }, 1);
        assert_eq!(gui.queue_view.scroll, 1, "the queue's wheel");
        assert_eq!(gui.sonic.results.scroll, 1, "the room did not move");
        // Over the nav column, nothing scrolls.
        gui.wheel(Position { x: 5, y: 10 }, 1);
        assert_eq!((gui.sonic.results.scroll, gui.queue_view.scroll), (1, 1), "the nav scrolls nothing");
        // With the queue folded, its columns belong to the room again.
        gui.queue_open = false;
        gui.wheel(Position { x: 90, y: 10 }, 1);
        assert_eq!(gui.sonic.results.scroll, 2, "the split follows the fold");
        assert_eq!(gui.queue_view.scroll, 1);
    }

    #[test]
    fn the_save_prompt_rides_the_apps_line() {
        let _en = crate::setup::tests::in_locale("en");
        let mut gui = sonic_gui();
        gui.app.sonic.start = Some(track("lib/a.mp3", "Departure", 200.0));
        gui.app.sonic.end = Some(track("lib/b.mp3", "Arrival", 210.0));
        gui.app.sonic.view = crate::tui::app::SonicView::Results;
        gui.app.sonic.fetched = true;
        gui.app.sonic.stops = vec![
            stop("lib/a.mp3", "V", "Departure", 0.0, 1.0),
            stop("lib/b.mp3", "B", "Arrival", 1.0, 1.0),
        ];
        gui.act(Act::SonSave);
        assert!(gui.app.sonic_playlist_name.is_some(), "the prompt opened, pre-filled");
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Save as playlist"), "got:\n{text}");
        assert!(
            text.contains("Departure → Arrival"),
            "the suggested name is the journey's own:\n{text}"
        );
        handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(gui.app.sonic_playlist_name.is_none(), "Esc closes it");
    }
}

/// A developer's eyeball: `cargo test dump_frames -- --ignored --nocapture`
/// prints both bars as full frames, the closest thing to a screenshot a
/// TestBackend gives. Ignored so the battery never spends time on it.
#[cfg(test)]
mod dump_tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// The album wall, same eyeball:
    /// `cargo test dump_album_wall -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_album_wall() {
        use crate::api::types::{Album, Track, TrackMetadata};
        use crate::tui::worker::{LibraryData, LibraryNode};

        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.app.connected = true;
        gui.queue_open = false;
        gui.demo = Some(demo_now());
        gui.act(Act::Nav(ALBUMS_NAV));
        let names = [
            "Random Access Memories",
            "Currents",
            "Discovery",
            "In Rainbows",
            "Lonerism",
            "Homework",
            "Blackstar",
            "Kid A",
            "Kind of Blue",
            "Aja",
            "Rumours",
            "Untrue",
        ];
        let albums: Vec<Album> = names
            .iter()
            .enumerate()
            .map(|(i, name)| Album {
                name: Some(name.to_string()),
                artist: Some(format!("Artist {i:02}")),
                year: Some(1959 + i as i32 * 5),
                album_art_file: Some(format!("aa{i:02}.jpeg")),
                ..Default::default()
            })
            .collect();
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Albums(crate::api::types::MoodFilter::NONE),
            dest: Tab::Library,
            data: LibraryData::Albums(albums),
        });
        gui.pend(effects);
        // Distinct covers, so the mosaic shading differs cell to cell.
        for i in 0..names.len() as u32 {
            let mut pixels = image::RgbImage::new(64, 64);
            for (x, y, pixel) in pixels.enumerate_pixels_mut() {
                let v = ((x * (5 + i)) ^ (y * (11 + i))) as u8;
                *pixel = image::Rgb([v, 255 - v, (i * 23) as u8]);
            }
            let mut bytes = std::io::Cursor::new(Vec::new());
            pixels.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            let art = crate::tui::art::decode(&bytes.into_inner()).unwrap();
            gui.app.art.insert(format!("aa{i:02}.jpeg"), Some(art));
        }

        let dump = |gui: &mut Gui, title: &str| {
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| render(frame, gui)).unwrap();
            let buffer = terminal.backend().buffer();
            println!("==== {title} ====");
            for y in 0..30u16 {
                let row: String = (0..100u16).map(|x| buffer[(x, y)].symbol()).collect();
                println!("|{row}|");
            }
        };
        dump(&mut gui, "album wall, page 1");
        gui.act(Act::AlbPage(1));
        dump(&mut gui, "album wall, page 2");

        gui.act(Act::AlbPage(-1));
        gui.act(Act::AlbCell(2)); // Discovery
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Album {
                name: "Discovery".into(),
                artist: Some("Artist 02".into()),
                album_artist: crate::api::types::AlbumCredit::Unknown,
                year: Some(1969),
                compilation: false,
            },
            dest: Tab::Library,
            data: LibraryData::Tracks(
                ["One More Time", "Aerodynamic", "Digital Love", "Harder Better"]
                    .iter()
                    .enumerate()
                    .map(|(i, title)| Track {
                        filepath: format!("music/d/{i}.mp3"),
                        metadata: TrackMetadata {
                            title: Some(title.to_string()),
                            duration: Some(200.0 + i as f64 * 40.0),
                            ..Default::default()
                        },
                    })
                    .collect(),
            ),
        });
        gui.pend(effects);
        dump(&mut gui, "album tracks");
    }

    /// The servers surfaces, same eyeball:
    /// `cargo test dump_server_frames -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_server_frames() {
        let mut config = Config::default();
        config.servers = vec![
            config::ServerEntry {
                url: "http://attic.local:3000".into(),
                username: Some("paul".into()),
                ..Default::default()
            },
            config::ServerEntry { url: "http://office.local:3000".into(), ..Default::default() },
        ];
        config.default_server = Some("http://attic.local:3000".into());
        let mut gui = Gui::new(
            config,
            false,
            App::new(Some("http://attic.local:3000".into()), None, None),
        );
        gui.app.connected = true;
        gui.demo = Some(demo_now());
        gui.active = SETTINGS_NAV;

        let dump = |gui: &mut Gui, title: &str| {
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| render(frame, gui)).unwrap();
            let buffer = terminal.backend().buffer();
            println!("==== {title} ====");
            for y in 0..30u16 {
                let row: String = (0..100u16).map(|x| buffer[(x, y)].symbol()).collect();
                println!("|{row}|");
            }
        };

        dump(&mut gui, "settings + manage row");
        gui.act(Act::SrvMenu);
        dump(&mut gui, "header dropdown");
        gui.act(Act::SrvCloseDrop);
        gui.act(Act::Row(ROW_MANAGE));
        dump(&mut gui, "manage servers room");
        gui.act(Act::SrvAdd);
        dump(&mut gui, "add chooser");
        gui.act(Act::FormMethod(1));
        servers::observe(
            &mut gui,
            &Event::ServersDiscovered(vec![crate::discovery::DiscoveredServer {
                name: "attic".into(),
                base_url: "http://attic.local:3000".into(),
                version: Some("5.13.2".into()),
                quick_connect: true,
            }]),
        );
        dump(&mut gui, "quick connect page");
        gui.act(Act::FormBack);
        gui.act(Act::FormMethod(0));
        gui.act(Act::FormToggle(4));
        dump(&mut gui, "standard page, public checked");
    }

    #[test]
    #[ignore]
    fn dump_frames() {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.demo = Some(demo_now());
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, &mut gui)).unwrap();
        let buffer = terminal.backend().buffer();
        println!("==== the bar ====");
        for y in 0..30u16 {
            let row: String = (0..100u16).map(|x| buffer[(x, y)].symbol()).collect();
            println!("|{row}|");
        }
    }
}
