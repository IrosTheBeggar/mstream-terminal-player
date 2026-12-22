//! TUI state and the rules that change it.
//!
//! Deliberately I/O-free: actions and worker events go in, state changes and
//! [`Effect`]s come out, and the run loop is the only thing that touches
//! channels. That keeps the interesting behaviour — navigation, queue
//! advancement, repeat/shuffle — testable without a terminal or a server.

use rust_i18n::t;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

// Key handling lives in `super::keymap` now; the app only meets key events
// in its tests, which drive `map_key` below.
#[cfg(test)]
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::ListState;

use crate::api::types::{Album, DirListing, Genre, GenreSource, MoodFilter, Track};
use crate::api::urls;
use crate::dj;
use crate::player::PlayerStatus;
use crate::tui::art::Art;

use super::worker::{
    ApiCmd, AudioCmd, DiscoverData, DiscoverDest, DiscoverNode, DjFailure, DjRequest,
    DjServerInfo, Event,
    LibraryData,
    LibraryNode,
};

/// How much of the log the viewer holds — enough to scroll a real session,
/// small enough to re-read on a one-second clock without noticing.
const LOG_VIEW_LINES: usize = 500;
const SEEK_STEP: f64 = 5.0;
/// The shifted seek keys. Five seconds is the wrong unit for a long mix or a
/// set recording, where the interesting distance is minutes.
const SEEK_STEP_FAR: f64 = 60.0;
const VOLUME_STEP: f32 = 0.05;
/// Rows a page key moves. Ctrl+u/d move half of this, as they do in vim.
pub(crate) const PAGE_STEP: isize = 10;
/// Covers and shapes kept decoded; past it the oldest go, whatever is on
/// screen aside. The point is that a player left running for a week cannot
/// grow without bound. Sized for the largest wall page plus the queue
/// panel's rows: a page of ninety covers over a cap of sixty-four cleared
/// the cache while claiming it and re-asked for the evicted ones every
/// frame. Only what is drawn is spared — a screen showing more than this
/// holds more, and nothing else can (performance audit #91).
const ART_CACHE_CAP: usize = 256;

/// A side effect for the run loop to dispatch to a worker.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Audio(AudioCmd),
    Api(ApiCmd),
    /// Persist the session after a successful login.
    SaveSession,
    /// Look for servers advertising themselves on the local network.
    Discover,
    /// Trust this server's own TLS certificate for the streams about to be
    /// opened against it — a queued track's server, which may not be the
    /// session's (contract clause 30). Idempotent; the shell registers the
    /// host with the stream client.
    Trust(String),
    /// Fold `parent`'s peer list into the saved servers (contract clauses
    /// 20–23): the shell reconciles the config and saves it when anything
    /// changed. An empty list marks every peer of that parent missing.
    SavePeers { parent: String, listed: Vec<(i64, String)> },
    /// Write a server entry's Auto DJ library rules — its sources switched
    /// off, its own rating floor and genre filter (auto-dj contract, clause
    /// 51): the shell puts them on the entry and saves.
    SaveDjLibrary { server: String, overrides: crate::config::DjLibraryOverrides },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Files,
    Library,
    Search,
    Discover,
    SonicPath,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Files,
        Tab::Library,
        Tab::Search,
        Tab::Discover,
        Tab::SonicPath,
        Tab::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Files => "Files",
            Tab::Library => "Library",
            Tab::Search => "Search",
            Tab::Discover => "Discover",
            Tab::SonicPath => "Sonic Path",
            Tab::Settings => "Settings",
        }
    }

    /// Whether this server can serve the tab at all. A tab that can only ever
    /// say "not available here" is worse than no tab.
    pub fn available(self, capabilities: crate::api::types::Capabilities) -> bool {
        match self {
            Tab::Discover => capabilities.discovery,
            // Its own flag, not `discovery`: the server reports the two
            // separately and an index without paths is a real configuration.
            Tab::SonicPath => capabilities.discovery_path,
            _ => true,
        }
    }
}

/// The plural form a count takes in the running locale, the suffix of a
/// `_one` / `_few` / `_many` / `_other` family's key. Every family carries
/// all four in every locale, so the form a language picks is always there.
pub(crate) fn plural_form(count: u64) -> &'static str {
    plural_form_in(count, &rust_i18n::locale())
}

/// [`plural_form`] in `lang`, passed rather than switched, so a test can
/// read a count in every language while others read English. The CLDR
/// rule by hand for the two languages here with more than one plural;
/// Japanese and Chinese have none. Here rather than in the GUI, whose
/// families read it too, because the App's own notes are built in the
/// browser build as well.
pub(crate) fn plural_form_in(count: u64, lang: &str) -> &'static str {
    let few_many = |n: u64| (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
    match &lang[..lang.len().min(2)] {
        "pl" if count == 1 => "one",
        "pl" if few_many(count) => "few",
        "pl" => "many",
        "ru" if count % 10 == 1 && count % 100 != 11 => "one",
        "ru" if few_many(count) => "few",
        "ru" => "many",
        "ja" | "zh" => "other",
        _ if count == 1 => "one",
        _ => "other",
    }
}

/// Seconds of blend as a person reads them: whole when whole, one decimal
/// when the config was hand-written fractional.
fn fmt_blend(seconds: f32) -> String {
    if seconds.fract() == 0.0 {
        format!("{seconds:.0}s")
    } else {
        format!("{seconds:.1}s")
    }
}

/// A place in the Settings tab's little hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsNode {
    /// The menu of settings groups.
    Root,
    /// The crossfade group: how tracks hand over.
    Crossfade,
    /// The logs group: how loud the debug log is, and reading it.
    Logs,
}

/// What a Settings row is, and so what Enter and ←→ do to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    /// The root row that opens the crossfade group.
    CrossfadeMenu,
    /// Seconds of blend; ← and → walk it, Enter steps it up.
    BlendLength,
    /// Sample-tight boundaries when no blend is set; anything toggles it.
    Gapless,
    /// Manual skips blend for a second instead of breathing.
    BlendSkips,
    /// Pause and resume ride a short ramp instead of landing mid-wave.
    PauseFade,
    /// The queue and the place in it come back on launch; anything
    /// toggles it (contract clause 39).
    ResumeQueue,
    /// The root row that opens the logs group.
    LogsMenu,
    /// Whether the debug log is written at all; anything toggles it.
    LogWrite,
    /// How loud the debug log is; ← and → walk it, Enter steps it up.
    LogLevel,
    /// Opens the in-app viewer on the current log file.
    ViewLog,
}

/// The in-app log viewer: a tail of what has been captured, refreshed
/// while open. Its source is the in-memory ring, so it reads the same
/// whether or not a file is being written — the label just says which of
/// those is true.
///
/// Times come from [`crate::clock`], never `std::time::Instant`: std's
/// `now()` panics on wasm32-unknown-unknown, and this is drawing code the
/// browser build compiles and runs (PR #5 review).
pub struct LogView {
    pub source: String,
    pub lines: Vec<String>,
    pub scroll: usize,
    /// Stick to the end as new lines arrive, until the user scrolls away;
    /// `G` re-attaches.
    pub follow: bool,
    refreshed: crate::clock::Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Browser,
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        }
    }

    /// Anything unrecognised falls back to off rather than refusing to start.
    pub fn from_label(label: &str) -> Self {
        match label {
            "all" => Repeat::All,
            "one" => Repeat::One,
            _ => Repeat::Off,
        }
    }
}

/// The one place the config file's repeat meets the shared advance rules.
impl From<Repeat> for crate::advance::Loop {
    fn from(repeat: Repeat) -> Self {
        match repeat {
            Repeat::Off => crate::advance::Loop::Off,
            Repeat::All => crate::advance::Loop::All,
            Repeat::One => crate::advance::Loop::One,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Editing,
    /// A modal overlay is up and owns the keyboard. Its own bindings apply,
    /// so a letter that means "previous track" outside it can mean something
    /// else inside without the two fighting.
    Panel,
    /// The full-screen now-playing view. Unlike [`InputMode::Panel`] this is a
    /// *view*, not a modal: it claims the arrows for its own tabs and falls
    /// through to the normal bindings for everything else, so play/pause,
    /// skip, seek and volume keep working — and keep obeying `[keys]`.
    Now,
}

/// A tab in the full-screen now-playing view.
///
/// Deliberately not [`Tab`]: those are places to browse, these are things to
/// watch while something plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NowTab {
    Queue,
    Lyrics,
    Discover,
    AutoDj,
    Visualizer,
}

pub const NOW_TABS: [NowTab; 5] =
    [NowTab::Queue, NowTab::Lyrics, NowTab::Discover, NowTab::AutoDj, NowTab::Visualizer];

impl NowTab {
    pub fn title(self) -> &'static str {
        match self {
            NowTab::Queue => "Queue",
            NowTab::Lyrics => "Lyrics",
            // "Similar" since 2026-10-05: "Discover" names the GUI's
            // history-seeded room now, and this tab is the per-song lens
            // (mStream's discovery-page plan §2.12; now-playing log).
            NowTab::Discover => "Similar",
            NowTab::AutoDj => "Auto-DJ",
            NowTab::Visualizer => "Visualizer",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit,
    ToggleHelp,
    CycleFocus,
    SelectTab(usize),
    Up,
    Down,
    PageUp,
    PageDown,
    HalfPageUp,
    HalfPageDown,
    First,
    Last,
    Activate,
    Back,
    AddToQueue,
    /// The highlighted track goes in right after the playing one — at the
    /// end when nothing plays — and nothing starts (contract clause 32).
    AddNext,
    /// The highlighted track goes in next and starts at once.
    PlayNow,
    /// The highlighted queue row trades places with its neighbour.
    MoveQueueUp,
    MoveQueueDown,
    PlayPause,
    NextTrack,
    PrevTrack,
    SeekForward,
    SeekBackward,
    /// Coarse seek — the same idea shifted, for tracks where five seconds is
    /// not a useful unit.
    SeekForwardFar,
    SeekBackwardFar,
    /// Put the cursor back on the track that's playing.
    JumpToPlaying,
    ToggleNowPlaying,
    NowTabNext,
    NowTabPrev,
    /// One of the full-screen view's tabs, by position among the visible
    /// ones — the same rule the browser's numbers follow, so they stay 1..n
    /// with no gaps whichever tabs this track and this server allow.
    SelectNowTab(usize),
    /// ←/→ in the full-screen view, offered to whichever tab is in front.
    /// Auto-DJ takes them to adjust the row under the cursor; the rest have
    /// no use for them.
    ///
    /// They used to switch tabs, with Auto-DJ as the exception — which meant
    /// the one screen you could get *stuck* on was the one whose escape key
    /// was different. Navigation is the numbers now.
    NowLeft,
    NowRight,
    VolumeUp,
    VolumeDown,
    RemoveFromQueue,
    ClearQueue,
    ToggleRepeat,
    ToggleShuffle,
    ToggleAutoDj,
    /// The empty-queue openers (auto-dj contract, clauses 3, 4 and 16):
    /// the filtered random song, or the library under a banner — the GUI's
    /// empty-state buttons and chooser send these.
    DjSurprise,
    DjPick,
    /// `J` — open the Sonic Path tab aimed at the highlighted track.
    StartJourney,
    StartSearch,
    StartFilter,
    CycleViz,
    ToggleScatter,
    Input(char),
    Backspace,
    Submit,
    Cancel,
}

/// One row in a browser pane. Unifying directories, playlists and tracks means
/// Enter and "add to queue" behave the same way on every tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Parent,
    Dir { label: String, path: String },
    /// A step deeper into the tag-based library (an artist, album, genre…).
    Node { label: String, node: LibraryNode },
    /// A row in the search-class menu: what it matched on, and how many.
    Search { label: String, detail: String, node: SearchNode },
    /// A step deeper into Discover. `detail` is the dim right-hand column —
    /// how close, how much the guess rests on, what it sounds like.
    Discover { label: String, detail: String, node: DiscoverNode },
    /// A row in the Settings tab: a drill into a settings group, or a live
    /// value. `detail` carries the current value and its meaning.
    Setting { label: String, detail: String, row: SettingRow },
    /// A row in the Sonic Path tab — a chosen end, a length, or a thing to
    /// do with the path. Same shape as [`Entry::Setting`] and for the same
    /// reason: a label on the left, what it is set to on the right.
    Sonic { label: String, detail: String, row: SonicRow },
    Track { label: String, track: Box<Track> },
}

impl Entry {
    /// What this row is called. Also what a filter matches on: the thing you
    /// can read on screen is the thing you would think to type. (An album on
    /// the Albums list answers to its artist too: [`Pane::by_credit`].)
    pub fn label(&self) -> &str {
        match self {
            Entry::Parent => "..",
            Entry::Dir { label, .. } => label,
            Entry::Node { label, .. } => label,
            Entry::Search { label, .. } => label,
            Entry::Discover { label, .. } => label,
            Entry::Setting { label, .. } => label,
            Entry::Sonic { label, .. } => label,
            Entry::Track { label, .. } => label,
        }
    }

    /// `needle` is already lowercase. `..` always survives: it is the way out
    /// of the directory, not a result in it, and filtering yourself into a
    /// listing with no way back is a trap. An album's row answers to the
    /// credit its listing names only `by_credit` ([`Pane::by_credit`]).
    fn matches(&self, needle: &str, by_credit: bool) -> bool {
        match self {
            Entry::Parent => true,
            Entry::Node { label, node: LibraryNode::Album { album_artist, .. } } if by_credit => {
                entries::album_matches(label, album_artist, needle)
            }
            _ => self.label().to_lowercase().contains(needle),
        }
    }
}

/// Which of the five things a search matched on. The server answers all of
/// them at once and they mean different things -- a title hit and a lyrics hit
/// are not the same discovery -- so they get to stay separate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchClass {
    Artists,
    Albums,
    Titles,
    Files,
    Lyrics,
}

pub const SEARCH_CLASSES: [SearchClass; 5] = [
    SearchClass::Artists,
    SearchClass::Albums,
    SearchClass::Titles,
    SearchClass::Files,
    SearchClass::Lyrics,
];

impl SearchClass {
    pub fn title(self) -> &'static str {
        match self {
            SearchClass::Artists => "Artists",
            SearchClass::Albums => "Albums",
            SearchClass::Titles => "Titles",
            SearchClass::Files => "Filenames",
            SearchClass::Lyrics => "Lyrics",
        }
    }
}

/// A position in the search results, the same shape the Library tab uses.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchNode {
    /// The list of classes, with how many each matched.
    Root,
    Class(SearchClass),
    /// An artist or album hit, opened. Carries a [`LibraryNode`] because that
    /// is exactly what it is -- the same place, reached from somewhere else.
    Library(LibraryNode),
}

/// The longest query a server takes, in UTF-16 units: its route's own limit
/// (mStream since 2026-07), and a longer one it refuses whole.
const QUERY_UNITS: usize = 512;

/// `typed` as it is searched: with no space at either end, and no longer than
/// a server takes, cut between two characters.
fn search_words(typed: &str) -> String {
    let typed = typed.trim();
    let mut units = 0;
    let over = typed.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > QUERY_UNITS
    });
    typed[..over.map_or(typed.len(), |(at, _)| at)].trim_end().to_string()
}

/// Where the search last submitted stands. Four different things are an empty
/// list, and a list that says the wrong one of them is a lie about the
/// library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchPhase {
    /// Nothing has been searched on this session.
    Never,
    /// The search is out, its rows still to come.
    Out,
    /// It brought nothing back, and nothing is out: the server could not be
    /// asked, or did not answer.
    Failed,
    /// Its hits are in hand, if only to say that there are none.
    Landed,
}

/// A column to the left of the one you are in: a listing you came through,
/// kept so the browser can show where you are as columns rather than as a
/// path in a title bar.
///
/// Display-only, and captured from what was already on screen — walking back
/// up costs no request, and neither does drawing the context.
#[derive(Debug)]
pub struct Trail {
    pub entries: Vec<Entry>,
    /// Which row of this listing was taken to get to the next column.
    pub chosen: usize,
}

/// A folder asked for that did not come, and the one Files is in again since
/// (see [`App::undo_browse`]).
#[derive(Debug)]
struct Undone {
    asked: String,
    at: String,
    /// It has not come from there twice in a row.
    twice: bool,
    /// The rows that were put back have been used.
    used: bool,
}

#[derive(Debug, Default)]
pub struct Pane {
    pub entries: Vec<Entry>,
    pub state: ListState,
    /// A request for this pane's contents is out. An empty list means
    /// "nothing here" or "not here yet" and the two look identical on
    /// screen, so the difference has to be recorded rather than guessed.
    pub loading: bool,
    /// The columns to the left of this one, innermost last.
    pub trail: Vec<Trail>,
    /// Text narrowing what is shown. Empty when everything is.
    pub filter: String,
    /// The list is the library's albums, every artist's, so a filter finds an
    /// album by its artist too (the owner's 2026-12-15 answer). On an
    /// artist's own list his name is every album's, and would narrow nothing.
    /// Told as each key is typed ([`App::handle_filter_action`]).
    pub(crate) by_credit: bool,
    /// The list before the filter, kept so clearing it is instant and nothing
    /// has to be asked for again. `None` when nothing is hidden, so a pane
    /// with no filter — nearly always — holds one copy of its rows.
    unfiltered: Option<Vec<Entry>>,
}

impl Pane {
    pub fn set(&mut self, entries: Vec<Entry>) {
        // `..` leads a listing or is not in it: `counts` and the GUI's
        // list rooms count on it rather than walking every row.
        debug_assert!(
            !entries.iter().skip(1).any(|entry| matches!(entry, Entry::Parent)),
            "`..` below the first row"
        );
        // A filter describes the list it was typed against. This is a
        // different list, so it goes.
        self.filter.clear();
        self.unfiltered = None;
        self.entries = entries;
        self.rest_cursor();
        // Every reply lands here, so this is the one place that has to
        // remember to stop the spinner.
        self.loading = false;
    }

    /// Whether it has a row at all, shown or not by the filter.
    fn has_rows(&self) -> bool {
        !self.all().is_empty()
    }

    /// The listing, taken off the pane as a column keeps it: whole, not the
    /// narrowed view of it. A filter is a way of finding one row, and once it
    /// has been found the rest of the folder is the context worth having —
    /// which also means coming back out is a list with nothing hidden and no
    /// filter left over to explain. `None` where there is no row at all.
    fn lift(&mut self) -> Option<Trail> {
        let chosen = self.state.selected().unwrap_or(0);
        let shown = std::mem::take(&mut self.entries);
        let (entries, chosen) = match self.unfiltered.take() {
            Some(all) => {
                let row = shown.get(chosen).and_then(|picked| all.iter().position(|entry| entry == picked));
                (all, row.unwrap_or(0))
            }
            None => (shown, chosen),
        };
        self.filter.clear();
        (!entries.is_empty()).then_some(Trail { entries, chosen })
    }

    /// Put the cursor on the first row worth being on: not "..", so entering
    /// a folder and pressing Enter doesn't just walk back out of it.
    fn rest_cursor(&mut self) {
        let selected = match self.entries.first() {
            None => None,
            Some(Entry::Parent) if self.entries.len() > 1 => Some(1),
            Some(_) => Some(0),
        };
        self.state.select(selected);
    }

    /// Narrow to the rows whose name contains `filter`, or whose album's
    /// artist does where the list goes [`by_credit`](Pane::by_credit),
    /// ignoring case. An empty filter puts everything back.
    pub fn apply_filter(&mut self, filter: String) {
        let needle = filter.trim().to_lowercase();
        let shown = self.filter.trim().to_lowercase();
        let by_credit = self.by_credit;
        // A key that only adds to the needle can only take rows away: a name
        // holding the new needle holds the old one inside it, so the rows on
        // screen are the only candidates, and they narrow where they stand.
        // Rescanning the whole list cloned every match again on every key —
        // ~2 ms a key at 5,000 tracks, ~10 at 30,000 (performance audit
        // #111). A widening edit still starts from the whole list.
        if self.unfiltered.is_some() && !shown.is_empty() && needle.contains(shown.as_str()) {
            self.entries.retain(|entry| entry.matches(&needle, by_credit));
            self.filter = filter;
            self.rest_cursor();
            return;
        }
        let all = self
            .unfiltered
            .take()
            .unwrap_or_else(|| std::mem::take(&mut self.entries));
        self.filter = filter;
        if needle.is_empty() {
            self.entries = all;
        } else {
            self.entries = all.iter().filter(|entry| entry.matches(&needle, by_credit)).cloned().collect();
            self.unfiltered = Some(all);
        }
        self.rest_cursor();
    }

    pub fn clear_filter(&mut self) {
        if !self.filter.is_empty() {
            self.apply_filter(String::new());
        }
    }

    /// Re-order the track rows by `key`, a stable sort below a leading
    /// `..`, in the rows shown and in those a filter is hiding alike — so
    /// clearing the filter, or widening it, finds the same order. True when
    /// a row moved; the cursor then rests on the first row again.
    pub(crate) fn order_tracks_by<K: Ord>(&mut self, key: impl Fn(&Track) -> K) -> bool {
        let keyed = |entry: &Entry| match entry {
            Entry::Track { track, .. } => Some(key(track)),
            _ => None,
        };
        let mut moved = false;
        for list in std::iter::once(&mut self.entries).chain(self.unfiltered.iter_mut()) {
            let lead = usize::from(matches!(list.first(), Some(Entry::Parent)));
            let rows = &mut list[lead..];
            if !rows.is_sorted_by_key(keyed) {
                rows.sort_by_key(keyed);
                moved = true;
            }
        }
        if moved {
            self.rest_cursor();
        }
        moved
    }

    /// Visit every track row this pane holds — the shown ones and the ones
    /// a filter is hiding — so a patch reaches them all.
    pub(crate) fn for_each_track_mut(&mut self, mut f: impl FnMut(&mut Track)) {
        for entry in self.entries.iter_mut().chain(self.unfiltered.iter_mut().flatten()) {
            if let Entry::Track { track, .. } = entry {
                f(track);
            }
        }
    }

    /// The list whole, `..` and all, whatever the filter hides: what is said
    /// of a listing rather than of the rows shown, so that a filter typed
    /// over it changes nothing (the GUI's album page numbers its songs by it).
    pub fn all(&self) -> &[Entry] {
        self.unfiltered.as_deref().unwrap_or(&self.entries)
    }

    /// How many rows are on screen, and how many there would be with no
    /// filter. `..` counts as neither: it is the way out, not a result.
    ///
    /// Asked every frame by the browse bar and the list rooms, so it does
    /// not walk the rows: `..` only ever leads a listing (see [`Pane::set`];
    /// a filter keeps the order), so it is the first row or it is absent
    /// (performance audit #109).
    pub fn counts(&self) -> (usize, usize) {
        let real = |list: &[Entry]| list.len() - usize::from(matches!(list.first(), Some(Entry::Parent)));
        let shown = real(&self.entries);
        (shown, self.unfiltered.as_ref().map_or(shown, |all| real(all)))
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.state.selected().and_then(|i| self.entries.get(i))
    }

    pub fn move_by(&mut self, delta: isize) {
        if self.entries.is_empty() {
            self.state.select(None);
            return;
        }
        let last = self.entries.len() as isize - 1;
        let current = self.state.selected().unwrap_or(0) as isize;
        self.state.select(Some((current + delta).clamp(0, last) as usize));
    }

    pub fn select_first(&mut self) {
        if !self.entries.is_empty() {
            self.state.select(Some(0));
        }
    }

    pub fn select_last(&mut self) {
        if !self.entries.is_empty() {
            self.state.select(Some(self.entries.len() - 1));
        }
    }

    /// Every playable row, plus where `selected` sits among them — used to
    /// enqueue a whole directory starting at the highlighted track.
    pub fn tracks_with_offset(&self) -> (Vec<Track>, usize) {
        let mut tracks = Vec::new();
        let mut offset = 0;
        for (i, entry) in self.entries.iter().enumerate() {
            if let Entry::Track { track, .. } = entry {
                if Some(i) == self.state.selected() {
                    offset = tracks.len();
                }
                tracks.push((**track).clone());
            }
        }
        (tracks, offset)
    }

    /// Whether the listing holds a playable row at all — the browse bar's
    /// gate, asked every frame, so no track is copied to answer it.
    pub fn has_tracks(&self) -> bool {
        self.entries.iter().any(|entry| matches!(entry, Entry::Track { .. }))
    }
}

/// Where a queued track lives: the saved server's identity — the string the
/// config keys entries by (a URL, or a tunnel id) — and, for a federated
/// peer, the peer's row id on that parent. Stamped when the track is
/// queued, read when it plays: a queue can mix servers (contract clause
/// 30), and a switch changes the browsed server, never the queue (11).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Origin {
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<i64>,
}

/// Drop the oldest entry of a full cache that nothing pinned needs — or
/// nothing, when every entry is pinned. A name the map no longer holds (an
/// unanswered ask gave its slot back) is forgotten on the way. Hands back
/// what went, so a caller shedding several knows when to stop.
fn evict_oldest<T>(
    map: &mut HashMap<String, T>,
    order: &mut VecDeque<String>,
    pinned: &HashSet<&str>,
) -> Option<(String, T)> {
    // Every key is in the order, once, so the two lengths agree exactly
    // when the order holds no forgotten names — the usual case, now that
    // a given-back slot takes its name with it — and then a claim need not
    // sweep the whole order first (performance audit #101).
    if order.len() != map.len() {
        order.retain(|name| map.contains_key(name));
    }
    let at = order.iter().position(|name| !pinned.contains(name.as_str()))?;
    let name = order.remove(at)?;
    let value = map.remove(&name)?;
    Some((name, value))
}

/// File a settled answer. A claim still standing is filled in place. One
/// the cache let go of while its question was out — the wall turned past
/// its page before the covers landed — goes back in as the newest entry,
/// and the cache sheds its oldest to stay at the cap. The answer is paid
/// for and never stale, but filed outside the order nothing could evict it
/// again: a fast flip through a slow server's wall left hundreds of covers
/// past the cap for the rest of the session (performance audit #90).
/// Dropping it instead would re-ask, every frame, for a cover still on
/// screen.
fn file_answer<'p, T>(
    map: &mut HashMap<String, T>,
    order: &mut VecDeque<String>,
    name: String,
    value: T,
    pinned: impl FnOnce() -> HashSet<&'p str>,
) -> Vec<(String, T)> {
    let mut evicted = Vec::new();
    if let Some(slot) = map.get_mut(&name) {
        *slot = value;
        return evicted;
    }
    map.insert(name.clone(), value);
    order.push_back(name);
    if map.len() > ART_CACHE_CAP {
        let pinned = pinned();
        while map.len() > ART_CACHE_CAP
            && let Some(gone) = evict_oldest(map, order, &pinned)
        {
            evicted.push(gone);
        }
    }
    evicted
}

/// A batch's main transport commands, in order: what cancels a preview
/// press still finding its clip (peer-recs build plan D19).
fn main_commands(effects: &[Effect]) -> Vec<AudioCmd> {
    let main = |effect: &Effect| match effect {
        Effect::Audio(
            cmd @ (AudioCmd::Play { .. }
            | AudioCmd::Pause
            | AudioCmd::Resume
            | AudioCmd::Stop
            | AudioCmd::Seek(_)),
        ) => Some(cmd.clone()),
        _ => None,
    };
    effects.iter().filter_map(main).collect()
}

/// Whether `name`'s last ask went unanswered too recently for a caller
/// that asks every frame to ask again: the tunnels' rungs, five seconds
/// doubling to a minute. Without it a failing cover was re-asked every
/// other frame — a 300x90 wall of them was ~500 requests a second at a
/// server answering 500 (performance audit #89).
fn backing_off(retry: &HashMap<String, TunnelRetry>, name: &str) -> bool {
    retry
        .get(name)
        .is_some_and(|r| r.failed_at.elapsed() < tunnel_retry_delay(r.failures.min(TUNNEL_RETRY_LONG_AFTER)))
}

/// Give back the slot an unanswered ask held, and put the failure on the
/// ladder. Its place in the order goes with it: the next claim pushes the
/// name again, and a cover failing every other frame used to leave a name
/// behind each time — ~90 MB an hour for one wall page, never returned
/// (performance audit #89).
fn give_back<T>(
    map: &mut HashMap<String, T>,
    order: &mut VecDeque<String>,
    retry: &mut HashMap<String, TunnelRetry>,
    name: String,
) {
    if map.remove(&name).is_some()
        && let Some(at) = order.iter().rposition(|held| *held == name)
    {
        order.remove(at);
    }
    climb(retry, name);
}

/// How many names a ladder holds before its stale rungs go. A rung is kept
/// past its wait so the next failure climbs from it, but only a settled
/// answer or a way coming up cleared one, so a long outage browsed across
/// a big wall left a rung behind for every cover it showed (the review of
/// performance audit #89).
const RETRY_KEPT: usize = 4 * ART_CACHE_CAP;
/// A rung this old is past its wait by a minute and more. A surface still
/// showing its name has asked again long since; one no longer showing it
/// will start from the bottom rung if it ever fails again.
const RETRY_STALE: std::time::Duration = std::time::Duration::from_secs(120);

/// One more failure on `name`'s ladder.
fn climb(retry: &mut HashMap<String, TunnelRetry>, name: String) {
    let now = crate::clock::Instant::now();
    // Swept each time the ladder has grown by another bound's worth, so
    // an outage's run of fresh failures pays one sweep per thousand names
    // rather than one per name.
    if retry.len() >= RETRY_KEPT && retry.len() % RETRY_KEPT == 0 && !retry.contains_key(&name) {
        retry.retain(|_, rung| rung.failed_at.elapsed() < RETRY_STALE);
    }
    let rung = retry.entry(name).or_insert(TunnelRetry { failed_at: now, failures: 0 });
    rung.failures += 1;
    rung.failed_at = now;
}

/// What the GUI last drew covers for, beside the playing track's: the
/// wall's page, by art file, the queue panel's rows and the action sheet's
/// one cover. Each surface replaces its own part as it draws, so a surface
/// drawn later in a frame keeps last frame's covers while an earlier one
/// claims; one no longer drawn leaves at most a screenful behind. The TUI
/// draws only the playing cover and records nothing.
#[derive(Debug, Default)]
struct ArtOnView {
    wall: Vec<String>,
    queue: std::ops::Range<usize>,
    /// The sheet reads its track's cover from the cache, claiming it only
    /// where egui draws the sheet and nothing has yet; kept here, a claim
    /// elsewhere cannot take it out from under the open sheet (the review
    /// of performance audit #91).
    sheet: Option<String>,
}

/// The covers eviction must leave alone: the playing track's and whatever
/// the GUI last drew. Not every queue row: the queue keeps its played rows
/// and Auto DJ only appends, so pinning them all let a long session grow
/// the cache one album at a time past its cap, source bytes and all
/// (performance audit #91). Free of the App, and borrowed, so it is built
/// while the cache is being written — once per batch of claims rather than
/// a clone of every queue row's name per claim (performance audit #101).
fn pinned_art<'v>(queue: &'v Queue, now_playing: Option<&'v Track>, view: &'v ArtOnView) -> HashSet<&'v str> {
    let rows = view.queue.start.min(queue.items.len())..view.queue.end.min(queue.items.len());
    queue.items[rows]
        .iter()
        .filter_map(|item| item.metadata.album_art.as_deref())
        .chain(now_playing.and_then(|t| t.metadata.album_art.as_deref()))
        .chain(view.wall.iter().map(String::as_str))
        .chain(view.sheet.as_deref())
        .collect()
}

/// The shapes eviction must leave alone: the playing track's, drawn under
/// the playhead, and the one fetched ahead for what plays next. Not every
/// queue row's, which let a long session grow the cache one track at a
/// time past its cap (performance audit #91).
fn pinned_shapes<'v>(now_playing: Option<&'v Track>, next: Option<&'v Queued>) -> HashSet<&'v str> {
    now_playing.map(|t| t.filepath.as_str()).into_iter().chain(next.map(|item| item.filepath.as_str())).collect()
}

/// One batch of cover claims: the pinned set is built by the first claim
/// that finds the cache full, and reused by the rest. The wall claims a
/// whole page in one frame, and rebuilding the set per claim cost a page
/// turn tens of milliseconds against a long queue (performance audit #101).
struct Claims<'v> {
    queue: &'v Queue,
    now_playing: Option<&'v Track>,
    view: &'v ArtOnView,
    pinned: Option<HashSet<&'v str>>,
    /// Claims the cache let go of before an answer came, told to the
    /// worker so a lane still holding the ask drops it (performance audit
    /// #88).
    withdrawn: Vec<Effect>,
    asks: Vec<Effect>,
}

impl<'v> Claims<'v> {
    fn new(queue: &'v Queue, now_playing: Option<&'v Track>, view: &'v ArtOnView) -> Self {
        Claims { queue, now_playing, view, pinned: None, withdrawn: Vec::new(), asks: Vec::new() }
    }

    /// The batch as effects: the withdrawals first, then the asks — last
    /// claimed first, because a lane serves its newest ask first and the
    /// page reads from its top-left cell (performance audit #88).
    fn into_effects(self) -> Vec<Effect> {
        let mut effects = self.withdrawn;
        effects.extend(self.asks.into_iter().rev());
        effects
    }

    /// Claim `file` unless the cache holds it or a claim is out: the
    /// oldest cover nothing on screen needs goes to make room — never the
    /// playing track's, a row the queue panel shows or a cell of the
    /// wall's page. Clearing the lot re-asked for ninety covers a frame
    /// (the review's finding).
    fn claim(
        &mut self,
        art: &mut HashMap<String, Option<Art>>,
        order: &mut VecDeque<String>,
        smalls: &mut HashSet<String>,
        file: &str,
        reach: Option<Reach>,
        small: bool,
    ) {
        if art.contains_key(file) {
            // The playing track's big box wants the original's pixels: a
            // cover the wall or the queue fetched small is asked for again
            // at full size, and shows its small copy until that lands
            // (performance audit #92).
            if !small && smalls.remove(file) {
                self.asks.push(Effect::Api(ApiCmd::AlbumArt { file: file.to_string(), reach, small }));
            }
            return;
        }
        if art.len() >= ART_CACHE_CAP {
            let pinned = self.pinned.get_or_insert_with(|| pinned_art(self.queue, self.now_playing, self.view));
            while art.len() >= ART_CACHE_CAP
                && let Some((name, value)) = evict_oldest(art, order, pinned)
            {
                smalls.remove(&name);
                self.withdrawn.extend(withdrawal(name, value));
            }
        }
        art.insert(file.to_string(), None);
        order.push_back(file.to_string());
        if small {
            smalls.insert(file.to_string());
        } else {
            smalls.remove(file);
        }
        self.asks.push(Effect::Api(ApiCmd::AlbumArt { file: file.to_string(), reach, small }));
    }
}

/// What an evicted cover owes the worker: nothing for a decoded one, a
/// withdrawal for an empty slot — a claim still waiting its turn, most
/// likely, whose ask a lane can drop unasked (performance audit #88).
fn withdrawal(name: String, value: Option<Art>) -> Option<Effect> {
    value.is_none().then_some(Effect::Api(ApiCmd::ArtWithdraw { file: name }))
}

/// Why Auto DJ picked a row, for the queue's badge (auto-dj contract,
/// clause 60): a sonic pick and a classic random one wear it differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DjMark {
    pub sonic: bool,
}

/// One queue row: the track, where it came from, and whether the DJ chose
/// it. Derefs to the track so every reader that only wants its tags keeps
/// reading them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Queued {
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dj: Option<DjMark>,
    pub track: Track,
}

impl std::ops::Deref for Queued {
    type Target = Track;
    fn deref(&self) -> &Track {
        &self.track
    }
}

/// A saved server as the queue needs to know it: enough to reach a track
/// that lives somewhere other than the session (contract clause 30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownServer {
    /// The identity the config keys the entry by: its URL, a tunnel id, or
    /// a peer's synthetic identity.
    pub id: String,
    /// What to call it: a peer's name, a tunnel's short identity, an
    /// address.
    pub name: String,
    pub token: Option<String>,
    /// Who the token signs in as — what an owed play is stamped with and
    /// posted under (play-reporting clause 8). `None` for a public server.
    pub username: Option<String>,
    pub self_signed: bool,
    /// A federated peer: the parent it is reached through, and its row id
    /// there. Everything else about it is the parent's.
    pub peer: Option<(String, i64)>,
    /// A tunnel server's pairing code — what a queued row on it is dialled
    /// with when the session is elsewhere (contract clause 38).
    pub pairing: Option<String>,
    /// Auto DJ's rules for this library (auto-dj contract, clause 51).
    pub dj: crate::config::DjLibraryOverrides,
}

/// How to reach a queued track's server right now: the base its stream URL
/// is built on, the token that authenticates it, and whether its
/// certificate is trusted by the user's choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub base: String,
    pub token: Option<String>,
    pub self_signed: bool,
    /// Through the parent's proxies, for this peer of it.
    pub peer: Option<i64>,
    /// Over a tunnel bridge: the loopback token every request there must
    /// carry as `__lt=…` (the shared tunnel client's gate).
    pub local_token: Option<String>,
    /// A federated peer's, however it is reached — through the parent
    /// (`peer`) or over its own tunnel (`peer` is `None` then): its covers
    /// ask the peer's compressed rendition, so they do not change size
    /// when the peer's tunnel comes up (`Client::with_compressed_art`).
    pub compressed_art: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Reach {
    /// The client this reach aims: the worker's `client_for` builds every
    /// row's client through here.
    pub fn client(&self) -> Result<crate::api::Client, crate::api::ApiError> {
        Ok(crate::api::Client::new_with(&self.base, self.self_signed)?
            .with_token(self.token.clone())
            .with_peer(self.peer)
            .with_local_token(self.local_token.clone())
            .with_compressed_art(self.compressed_art))
    }
}

/// A tunnel as the api worker last reported it — the registry the queue's
/// rows and the session resolve against (contract clause 38).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelState {
    /// Being dialled; nothing can be asked of it yet.
    Dialling,
    /// Serving at `local_url`; every request carries `local_token`.
    Up {
        local_url: String,
        local_token: String,
        status: crate::quickconnect::TunnelStatus,
        path: Option<crate::quickconnect::TunnelPath>,
    },
    /// The last dial failed. `rejected`: the server refused the credential.
    Down { rejected: bool, why: String },
}

/// The queue without `server`'s rows, and where playback lands afterwards
/// (contract clause 35): the current row's new position when it survives,
/// else the first survivor after it, else the last survivor. `None` when
/// no row belonged to `server`. Pure.
pub(crate) struct Sweep {
    pub keep: Vec<Queued>,
    pub index: Option<usize>,
    pub current_survives: bool,
}

pub(crate) fn queue_without(items: &[Queued], server: &str, current: Option<usize>) -> Option<Sweep> {
    // A parent's rows and its peers' rows alike: a peer's origin names the
    // parent (contract clause 28).
    queue_without_by(items, |origin| crate::config::same_server(&origin.server, server), current)
}

/// [`queue_without`], for whichever rows `gone` says are leaving.
pub(crate) fn queue_without_by(
    items: &[Queued],
    gone: impl Fn(&Origin) -> bool,
    current: Option<usize>,
) -> Option<Sweep> {
    let mut keep = Vec::with_capacity(items.len());
    let mut index = None;
    let mut current_survives = false;
    for (i, item) in items.iter().enumerate() {
        if gone(&item.origin) {
            continue;
        }
        if Some(i) == current {
            current_survives = true;
            index = Some(keep.len());
        } else if current.is_some_and(|cur| i > cur) && !current_survives && index.is_none() {
            index = Some(keep.len());
        }
        keep.push(item.clone());
    }
    if keep.len() == items.len() {
        return None;
    }
    let index = if keep.is_empty() { None } else { Some(index.unwrap_or(keep.len() - 1)) };
    Some(Sweep { keep, index, current_survives })
}

/// The failure walk's hold (contract clause 37): a row whose server did
/// not answer. Nothing skips past it; the server is asked again on a
/// cadence, and the row starts when it answers.
#[derive(Debug, Clone)]
pub struct Stall {
    pub index: usize,
    pub server: String,
    pub asked: crate::clock::Instant,
}

/// How often a held row's server is asked again.
const STALL_PROBE_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
/// Transient failures retried on the same row before it is skipped.
const MAX_RETRIES: u32 = 2;

/// How long a tunnel nobody references stays up before it is released
/// (contract clause 38): a restore, a clear-then-refill and the launch's
/// empty queue all pass through "nothing queued" for a moment, and the
/// record tore a launch tunnel down mid-dial before it had this.
pub(crate) const TUNNEL_RELEASE_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
/// The cold-dial ladder for a tunnel that would not come up — the record's
/// `retryDelaySeconds` — then five minutes past the tenth failure.
const TUNNEL_RETRY_LADDER_SECS: [u64; 5] = [5, 10, 20, 40, 60];
const TUNNEL_RETRY_LONG_AFTER: u32 = 10;
const TUNNEL_RETRY_LONG: std::time::Duration = std::time::Duration::from_secs(300);

/// How long after its `failures`th failed dial a tunnel is dialled again.
pub(crate) fn tunnel_retry_delay(failures: u32) -> std::time::Duration {
    if failures > TUNNEL_RETRY_LONG_AFTER {
        return TUNNEL_RETRY_LONG;
    }
    let step = (failures.max(1) - 1) as usize;
    std::time::Duration::from_secs(TUNNEL_RETRY_LADDER_SECS[step.min(TUNNEL_RETRY_LADDER_SECS.len() - 1)])
}

/// A guest ticket is asked for again once this much of its life is gone —
/// the parent re-mints past the same point — so the token in hand never
/// runs out mid-session (contract clause 27).
const DIRECT_REFRESH_AT: f64 = 0.75;
/// After a refresh that came back empty-handed, how long before a stale
/// ticket is asked for again; a refused or expired token has the shorter
/// gap, since every request is failing meanwhile.
const DIRECT_REFRESH_MIN_GAP: std::time::Duration = std::time::Duration::from_secs(300);
const DIRECT_REFUSED_RETRY_GAP: std::time::Duration = std::time::Duration::from_secs(60);

/// A peer's direct access as its parent last answered (contract clause 27):
/// the ticket in hand, when it was fetched, whether the parent declined for
/// the session, and the bookkeeping that spaces the asks.
#[derive(Debug, Clone, Default)]
pub struct DirectState {
    pub ticket: Option<crate::api::types::DirectTicket>,
    /// When a NEW ticket was fetched — the same one handed out again does
    /// not restart the clock.
    pub fetched_at: Option<crate::clock::Instant>,
    /// The parent answered `direct: false`: the proxy for the session.
    pub denied: bool,
    /// An access request is out.
    pub asking: bool,
    pub last_ask: Option<crate::clock::Instant>,
    pub last_failure: Option<crate::clock::Instant>,
    /// The ticket the peer refused at the handshake, or that its wall
    /// answered 401 to: not dialled again; the next ask is a re-mint.
    pub refused: Option<String>,
}

/// The rooms whose answers are the browsed server's: what one waits for when
/// a guest ticket lapses is asked again (contract clause 27).
const ASKING_ROOMS: [Tab; 3] = [Tab::Files, Tab::Library, Tab::Search];

/// How often in a row the rooms are asked again after a renewal, with nothing
/// answered between: a peer that takes each new ticket for the session's move
/// and refuses it for the read would have its parent mint for ever.
const RENEWALS_IN_A_ROW: u8 = 2;

/// What is known of the rooms' asks when a 401 comes, which names the token
/// refused and no ask. By [`ASKING_ROOMS`]' order.
#[derive(Debug, Clone, Default)]
struct RoomAsks {
    /// The token the session had as each room last asked: with another since,
    /// a 401 to one it has left may be that ask's.
    tokens: [Option<String>; 3],
    /// The rooms that wait through a renewal, to be asked again once the
    /// session has moved. One counts only while its room still waits.
    lapsed: [bool; 3],
    /// Renewals the rooms were asked again after, with no answer since.
    renewals: u8,
}

/// Whether a ticket is past the point of asking for the next one: expired,
/// or more than [`DIRECT_REFRESH_AT`] of its life gone. A ticket with no
/// readable times is never stale on its own — a refusal renews it.
pub(crate) fn ticket_stale(ticket: &crate::api::types::DirectTicket, now: std::time::SystemTime) -> bool {
    match (ticket.issued_at, ticket.expires_at) {
        (_, Some(expires)) if now >= expires => true,
        (Some(issued), Some(expires)) => match expires.duration_since(issued) {
            Ok(life) if !life.is_zero() => {
                let refresh_at = issued + life.mul_f64(DIRECT_REFRESH_AT);
                now >= refresh_at
            }
            _ => true,
        },
        _ => false,
    }
}

/// A tunnel's failed dials, for the ladder — and a cover's or a shape's
/// failed fetches, spaced by the same rungs.
#[derive(Debug, Clone)]
pub struct TunnelRetry {
    pub failed_at: crate::clock::Instant,
    pub failures: u32,
}

/// The failure walk's tunnel step (contract clause 37): a row parked on a
/// tunnel that is not up yet. Nothing skips past it; it starts when the
/// tunnel does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelWait {
    pub index: usize,
    pub id: String,
}

/// Whether an open failure reads as the network's rather than the file's:
/// the server never answered, or the connection died on the way. A 4xx,
/// a format the decoder does not speak, an address that cannot be built
/// are the source's fault and skip at once (contract clause 37).
pub(crate) fn transient_failure(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    if e.contains("invalid url") || e.contains("stream init failed") {
        return false;
    }
    if ["401", "403", "404", "410", "unsupported", "decode", "format", "not found"]
        .iter()
        .any(|word| e.contains(word))
    {
        return false;
    }
    e.contains("no answer")
        || e.contains("request failed")
        || e.contains("connect")
        || e.contains("reset")
        || e.contains("timed out")
        || e.contains("dns")
        || e.contains("unreachable")
        || e.contains("network")
}

/// The saved queue (contract clause 39): the rows with their origins, the
/// playing row and the seconds into it, shuffle and repeat. Versioned so a
/// file from another shape is ignored, never migrated (clause 40).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueueSnapshot {
    pub version: u32,
    /// Which write of the rows this is: the ten-second checkpoint's
    /// [`QueuePlace`] names it, and is only read against it. Absent from a
    /// file an older player wrote, which then has no place beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<u64>,
    pub index: Option<usize>,
    pub position: f64,
    pub shuffle: bool,
    pub repeat: String,
    pub items: Vec<Queued>,
    /// [`Queue::retired`]: the Auto DJ rows a restore let go of, by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired: Vec<String>,
}

impl QueueSnapshot {
    /// Take the checkpoint's place when it belongs to these rows — the same
    /// shape, the same write of them — and keep the rows' own otherwise: a
    /// place from another write indexes other rows.
    pub fn adopt(&mut self, place: &QueuePlace) -> bool {
        if place.version != self.version || self.stamp != Some(place.stamp) {
            return false;
        }
        self.index = place.index;
        self.position = place.position;
        true
    }
}

/// [`QueueSnapshot`] as it is written, borrowing the rows rather than
/// cloning every one of them for a write that only reads them (performance
/// audit #106). The same fields in the same order, so the text is byte for
/// byte what the owned shape writes and reads back.
#[derive(Debug, serde::Serialize)]
pub struct QueueSnapshotRef<'a> {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<u64>,
    pub index: Option<usize>,
    pub position: f64,
    pub shuffle: bool,
    pub repeat: &'a str,
    pub items: &'a [Queued],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub retired: &'a [String],
}

/// Where the saved queue stands — the playing row and the seconds into it —
/// for the ten-second checkpoint (contract clause 39). The rows have not
/// changed since they were written, so only this is, beside them, rather
/// than every row again for the one number that moved (performance audit
/// #106). `stamp` names the write of the rows it belongs to.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueuePlace {
    pub version: u32,
    pub stamp: u64,
    pub index: Option<usize>,
    pub position: f64,
}

pub const QUEUE_SNAPSHOT_VERSION: u32 = 1;

/// How many played Auto DJ rows a restore brings back ahead of the playing
/// one (contract clause 40). The DJ only ever appends and a resumed queue
/// brought every pick back, so a lean-back queue grew ~15 rows an hour,
/// launch after launch, and every per-row cost with it (performance audit
/// #106).
pub const DJ_PLAYED_KEPT: usize = 100;
/// How many let-go DJ rows [`Queue::retired`] remembers, newest last — the
/// server's own cap on the ignore list's wire.
pub const DJ_RETIRED_CAP: usize = 500;

/// A position at or within a second of the track's end restarts the track:
/// resuming there would seek past the end and stop on play (contract
/// clause 40). Unchanged when the length is unknown.
pub(crate) fn clamp_resume_position(position: f64, duration: Option<f64>) -> f64 {
    if !position.is_finite() || position <= 0.0 {
        return 0.0;
    }
    match duration {
        Some(d) if d > 0.0 && position >= d - 1.0 => 0.0,
        _ => position,
    }
}

#[derive(Debug, Default)]
pub struct Queue {
    pub items: Vec<Queued>,
    pub current: Option<usize>,
    pub state: ListState,
    pub repeat: Repeat,
    pub shuffle: bool,
    /// Tracks started since playback last began from nothing. Linear play
    /// can see the end of the queue coming positionally; shuffle has no
    /// position, so its end is this count reaching the queue's length.
    played: usize,
    /// Moved on by every change to the rows — their number, their order, a
    /// tag learned in place — so the saver can tell rows it has written
    /// from rows it has not without reading them all again (performance
    /// audit #106, #108).
    rev: u64,
    /// The paths of Auto DJ rows a restore let go of (contract clause 40),
    /// newest last, at most [`DJ_RETIRED_CAP`]: to the DJ's rule that a
    /// pick already queued is not queued again they are still here.
    /// Gone with the rows they stood beside when the queue is replaced.
    pub retired: Vec<String>,
}

impl Default for Repeat {
    fn default() -> Self {
        Repeat::Off
    }
}

impl Queue {
    /// Note a change to the rows made from outside these methods — a sweep
    /// that assigned them, a rename or a tag written in place.
    pub(crate) fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    /// Which edit of the rows this is (see the field).
    pub(crate) fn rev(&self) -> u64 {
        self.rev
    }

    pub fn replace(&mut self, tracks: Vec<Queued>) {
        self.touch();
        self.items = tracks;
        self.retired.clear();
        self.current = None;
        self.state.select(if self.items.is_empty() { None } else { Some(0) });
    }

    pub fn push(&mut self, track: Queued) {
        self.touch();
        self.items.push(track);
        if self.state.selected().is_none() {
            self.state.select(Some(0));
        }
    }

    /// Insert right after the playing row — at the end when nothing plays
    /// — and say where it landed (contract clause 32).
    pub fn insert_next(&mut self, track: Queued) -> usize {
        let at = match self.current {
            Some(current) if current < self.items.len() => current + 1,
            _ => self.items.len(),
        };
        self.touch();
        self.items.insert(at, track);
        if self.state.selected().is_none() {
            self.state.select(Some(0));
        }
        at
    }

    /// Move row `from` to sit at `to`, keeping `current` on the same track.
    pub fn move_row(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        self.touch();
        // Rotate the rows between the two ends by one: a remove and an insert
        // each shifted the whole tail behind them, ~2.4 MB of rows per drag
        // step near the top of a 3,000-row queue (performance audit #114).
        if from < to {
            self.items[from..=to].rotate_left(1);
        } else {
            self.items[to..=from].rotate_right(1);
        }
        self.current = self.current.map(|cur| {
            if cur == from {
                to
            } else if from < cur && cur <= to {
                cur - 1
            } else if to <= cur && cur < from {
                cur + 1
            } else {
                cur
            }
        });
    }

    pub fn clear(&mut self) {
        self.touch();
        self.items.clear();
        self.retired.clear();
        self.current = None;
        self.state.select(None);
    }

    /// Remove `index`, keeping `current` pointing at the same track.
    /// Returns true when the removed entry was the one playing.
    ///
    /// The index arithmetic is [`crate::advance::shift_current`]'s, shared
    /// with the engine's queue; dropping `current` on `RemovedCurrent` —
    /// stop, rather than restart in place — is this side's policy.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        self.touch();
        self.items.remove(index);

        let was_current = match self.current {
            Some(cur) => {
                use crate::advance::RemoveOutcome;
                let (shifted, outcome) =
                    crate::advance::shift_current(self.items.len(), cur, index);
                match outcome {
                    // Emptying the queue removed the playing row too — a
                    // one-track queue has nowhere else to point.
                    RemoveOutcome::EmptiedQueue | RemoveOutcome::RemovedCurrent => {
                        self.current = None;
                        true
                    }
                    _ => {
                        self.current = Some(shifted);
                        false
                    }
                }
            }
            None => false,
        };

        if self.items.is_empty() {
            self.state.select(None);
        } else {
            let sel = self.state.selected().unwrap_or(0).min(self.items.len() - 1);
            self.state.select(Some(sel));
        }
        was_current
    }

    /// Note that the track at `index` is starting, and move the cursor to
    /// it. Also the pass clock: starting from nothing deals a fresh pass,
    /// and every start — chosen, skipped to, or advanced to — spends one
    /// of its plays.
    pub fn start(&mut self, index: usize) {
        if self.current.is_none() {
            self.played = 0;
        }
        self.played += 1;
        self.current = Some(index);
        self.state.select(Some(index));
    }

    /// Next track to play. The rules live in [`crate::advance`], shared with
    /// the engine's queue — this used to be its own copy, synced by hand
    /// (audit #62). This is the queue that counts its shuffle pass, so
    /// repeat-off ends even shuffled (audit #35).
    pub fn next_index(&self, manual: bool) -> Option<usize> {
        crate::advance::pick_next(
            self.items.len(),
            self.current,
            self.shuffle,
            self.repeat.into(),
            manual,
            Some(self.played),
        )
    }

    pub fn prev_index(&self) -> Option<usize> {
        if self.items.is_empty() {
            return None;
        }
        match self.current {
            Some(0) if self.repeat == Repeat::All => Some(self.items.len() - 1),
            Some(0) | None => Some(0),
            Some(cur) => Some(cur - 1),
        }
    }

    // The cursor, not playback: these move what Enter and `d` act on.

    pub fn select_first(&mut self) {
        if !self.items.is_empty() {
            self.state.select(Some(0));
        }
    }

    pub fn select_last(&mut self) {
        if !self.items.is_empty() {
            self.state.select(Some(self.items.len() - 1));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Error,
    /// Something is under way — "copying Borrowed Tapes…" (the kit's busy
    /// line, LightBlue: the GUI's Discover copies, discovery-page clause
    /// 118).
    Busy,
    /// Something landed — "copied Late Train Verse" (Green).
    Success,
    /// A plain fact in the text colour — "opened Deezer" (the GUI's Open
    /// elsewhere, discovery-page clause 141).
    Plain,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub text: String,
    pub kind: MessageKind,
}

// Auto-DJ lives in `autodj` (audit #57) — named for what it does, since `dj`
// is already the crate's Camelot/BPM helpers. The Sonic Path tab, which used
// to share that file as an overlay, is `sonic`. The way in — the connect
// screen, and the [`Session`] it produces — lives in `session` (audit #56),
// re-exported so every caller keeps saying `app::ConnectForm`.
mod autodj;
pub(crate) mod stats;
mod track;
pub use track::{PlaylistNames, RatingWrite};
#[allow(unused_imports)] // the browser shell has no room yet
pub use autodj::{DjEdit, DjGate};
// Auto DJ's seed lists (auto-dj contract, clauses 23, 64–66): a pure model,
// held on the App because they outlive the lane.
pub(crate) mod seeds;
#[allow(unused_imports)] // the browser shell has no Seeds sheet
pub use seeds::{Seed, SeedFrom, SeedKey, SeedList, SeedRefusal, Seeds};
pub(crate) mod entries;
mod nav;
mod session;
mod sonic;
pub(crate) mod taste;
pub(crate) mod keep;
// The GUI's Peer recs room lives under Discover's state (peer-recs build
// plan D9), and is named from here.
pub(crate) use taste::peer_recs;

// The row builders moved out whole (audit #61); the app and its tests
// go on naming them exactly as they did.
use entries::*;
pub use nav::Drill;
pub use session::{CONNECT_METHODS, ConnectForm, ConnectStage, Session};
// The GUI's Discover room names these; the browser shell has no room yet.
#[cfg_attr(target_arch = "wasm32", allow(unused_imports))]
pub use taste::{
    TASTE_MAX_PINS, TasteLatch, TastePinRefusal, TasteRow, TasteSlot, TasteTab, TasteVerb,
};

/// How many recent tracks to keep for anchoring and cooldown. The sonic
/// centroid takes at most 8 (the server's cap), the artist cooldown at most
/// 20; keeping the longer list serves both.
const RECENT_MEMORY: usize = 20;

/// How many picks the panel's sample takes. Each is its own round trip, so
/// enough to show the character of the settings and no more.
const DJ_SAMPLE_COUNT: usize = 3;

/// One adjustable line in the Auto-DJ tab (docs/ux-contracts/auto-dj.md,
/// clauses 40–53), in the room's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DjRow {
    /// On or off — and where it is picking from.
    Armed,
    SongsPerFetch,
    Sonic,
    Strictness,
    /// The seeds' mode, Drift or Stay close — the GUI's Seeds sheet sets the
    /// same one (auto-dj clause 64).
    Anchor,
    EmptyQueue,
    Bpm,
    Tolerance,
    Harmonic,
    Cooldown,
    Rating,
    Length,
    Shortest,
    Longest,
    UnknownLength,
    Genres,
    Keywords,
    Sources,
    /// Preview: three picks, none of them queued.
    Sample,
}

impl DjRow {
    pub fn label(self) -> &'static str {
        match self {
            DjRow::Armed => "Auto DJ",
            DjRow::SongsPerFetch => "Songs per fetch",
            DjRow::Sonic => "Sonic similarity",
            DjRow::Strictness => "Match strictness",
            DjRow::Anchor => "Anchor",
            DjRow::EmptyQueue => "On an empty queue",
            DjRow::Bpm => "BPM continuity",
            DjRow::Tolerance => "Tolerance",
            DjRow::Harmonic => "Harmonic mixing",
            DjRow::Cooldown => "Artist cooldown",
            DjRow::Rating => "Minimum rating",
            DjRow::Length => "Track length",
            DjRow::Shortest => "Shortest",
            DjRow::Longest => "Longest",
            DjRow::UnknownLength => "Unknown length",
            DjRow::Genres => "Genre filter",
            DjRow::Keywords => "Keyword filter",
            DjRow::Sources => "Sources",
            DjRow::Sample => "Preview",
        }
    }
}

/// The Auto-DJ tab's own state. The rows shown depend on the settings and
/// on what the DJ's server offers, so they are rebuilt when either changes.
#[derive(Debug)]
pub struct DjPanel {
    pub rows: Vec<DjRow>,
    pub row: usize,
    /// The genre chooser, when open over the tab: a list you toggle
    /// through needs the keyboard to itself.
    pub genres: Option<GenrePicker>,
    /// The sources chooser (clause 42), when open — the same shape.
    pub sources: Option<GenrePicker>,
    /// Preview's picks, and what the pool looked like.
    pub sample: Vec<Track>,
    pub sample_pending: bool,
    pub pool: Option<crate::api::types::SonicReport>,
}

impl Default for DjPanel {
    fn default() -> Self {
        DjPanel {
            rows: DjPanel::rows_for(&dj::Settings::default(), None, false),
            row: 0,
            genres: None,
            sources: None,
            sample: Vec::new(),
            sample_pending: false,
            pool: None,
        }
    }
}

impl DjPanel {
    /// The rows these settings and this server give (clauses 43–50): a
    /// switch's details show while it is on; a server KNOWN to predate a
    /// floor hides what it cannot take; a peer has no rating row (a key
    /// has no stars); the sources row wants more than one library.
    fn rows_for(settings: &dj::Settings, info: Option<&DjServerInfo>, is_peer: bool) -> Vec<DjRow> {
        let version = info.and_then(|i| i.version.as_deref());
        let filters = !dj::known_older(version, dj::FLOOR_FILTERS);
        let mut rows = vec![DjRow::Armed];
        if !dj::known_older(version, dj::FLOOR_BATCH) {
            rows.push(DjRow::SongsPerFetch);
        }
        rows.push(DjRow::Sonic);
        if settings.sonic {
            rows.extend([DjRow::Strictness, DjRow::Anchor]);
        }
        rows.push(DjRow::EmptyQueue);
        if filters {
            rows.push(DjRow::Bpm);
            if settings.bpm {
                rows.push(DjRow::Tolerance);
            }
            rows.push(DjRow::Harmonic);
        }
        rows.push(DjRow::Cooldown);
        if !is_peer {
            rows.push(DjRow::Rating);
        }
        if !dj::known_older(version, dj::FLOOR_LENGTH) {
            rows.push(DjRow::Length);
            if settings.length {
                rows.extend([DjRow::Shortest, DjRow::Longest]);
                if settings.min_seconds > 0 || settings.max_seconds < dj::LENGTH_RAIL_SECONDS {
                    rows.push(DjRow::UnknownLength);
                }
            }
        }
        if filters {
            rows.push(DjRow::Genres);
        }
        rows.push(DjRow::Keywords);
        if info.is_some_and(|i| i.libraries.len() > 1) {
            rows.push(DjRow::Sources);
        }
        rows.push(DjRow::Sample);
        rows
    }

    /// Fit the rows to the settings and the server, keeping the cursor on
    /// the row it was on where that row survives.
    pub(super) fn rebuild(&mut self, settings: &dj::Settings, info: Option<&DjServerInfo>, is_peer: bool) {
        let selected = self.selected();
        self.rows = DjPanel::rows_for(settings, info, is_peer);
        self.row = self
            .rows
            .iter()
            .position(|r| *r == selected)
            .unwrap_or_else(|| self.row.min(self.rows.len().saturating_sub(1)));
    }

    pub fn selected(&self) -> DjRow {
        self.rows.get(self.row).copied().unwrap_or(DjRow::Armed)
    }
}

// ── Sonic Path ──────────────────────────────────────────────────────────────

/// Who is waiting for the next song you pick.
///
/// Two panels arm the browser this way now, and they want the same gesture
/// answered differently — so the arming carries who asked rather than each
/// keeping its own flag and its own copy of the interception.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// One end of a Sonic Path.
    Sonic(SonicSide),
    /// The full-screen Discover panel's seed: what to look around from,
    /// which is how you ask about a track without playing it.
    Discover,
    /// Auto DJ's opening song, chosen from the library (auto-dj contract,
    /// clause 4): the DJ switches on when the row lands, not before.
    DjSeed,
    /// A song for the GUI's Discover room to start from (discovery-page
    /// contract, clauses 14 and 21) — its own, never `Discover`, which is
    /// the TUI's.
    TasteSeed,
    /// A song for one of Auto DJ's seed lists, from the Seeds sheet's Add
    /// song (auto-dj contract, clause 65).
    Seeds(SeedList),
}

impl Capture {
    /// What the banner along the foot calls it.
    pub fn shout(self) -> &'static str {
        match self {
            Capture::Sonic(side) => side.shout(),
            Capture::Discover => "SEED",
            Capture::DjSeed => "OPENER",
            Capture::TasteSeed => "SEED",
            Capture::Seeds(_) => "SEED",
        }
    }
}

/// Which end of the path a row or an armed picker is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonicSide {
    Start,
    End,
}

impl SonicSide {
    pub fn label(self) -> &'static str {
        match self {
            SonicSide::Start => "Start song",
            SonicSide::End => "End song",
        }
    }

    /// How the arming banner names it — shouted, because the banner is the
    /// only thing on screen saying why Enter is not doing its usual job.
    pub fn shout(self) -> &'static str {
        match self {
            SonicSide::Start => "START",
            SonicSide::End => "END",
        }
    }
}

/// Where the Sonic Path tab is in its own little hierarchy. Mirrors
/// [`SettingsNode`]: a root list of rows, and one drill-in per end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonicNode {
    /// Picking the two ends and a length, or looking at the path that came
    /// back — which of those is [`SonicPath::view`], not a different node,
    /// because Back out of either means "leave the tab", not "un-build".
    Root,
    /// One end's little menu: use what's playing, pick from the library,
    /// clear it.
    Side(SonicSide),
}

/// Which of the tab's two faces is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonicView {
    /// Choose the ends and the length.
    Setup,
    /// The path itself, with what can be done to it.
    Results,
}

/// One actionable row in the Sonic Path tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonicRow {
    /// Setup: drill into an end's menu.
    End(SonicSide),
    /// Setup and results both: how many stops to ask for.
    Length,
    Build,
    /// Inside an end's menu.
    UsePlaying,
    PickFromLibrary,
    Clear,
    /// Results.
    Play,
    QueueAll,
    SavePlaylist,
    Regenerate,
    StartOver,
    /// Not a control — how the plot went, on a row of its own. Enter does
    /// nothing on it, which is the point: an unanalysed end or a library
    /// that ran out of waypoints is an answer, and it wants saying where
    /// the answer would have been.
    Status,
}

/// The Sonic Path tab's state: two ends, a length, and whatever the server
/// last drew between them.
///
/// The webapp's panel, in the shapes this player already has — the ends are
/// [`Track`]s rather than cards, the slider is a row with ←→ on it, and the
/// stops become ordinary track rows so `Enter`, `a` and the queue keys all
/// go on meaning what they mean everywhere else.
#[derive(Debug)]
pub struct SonicPath {
    pub view: SonicView,
    pub start: Option<Track>,
    pub end: Option<Track>,
    /// Total stops asked for, both ends included.
    pub length: u32,
    pub stops: Vec<crate::api::types::JourneyStop>,
    pub pending: bool,
    /// Whether a build has ever come back, so an empty list can tell "no
    /// path between these two" from "you haven't asked yet".
    pub fetched: bool,
    /// What the server's answer needs explaining as — an unanalysed end, two
    /// copies of one recording, a library that ran out of waypoints. Kept on
    /// the panel rather than flashed in the footer: it is the state of what
    /// is on screen, not news.
    pub note: Option<String>,
    /// Whether either end has ever been set or cleared here.
    ///
    /// Not `start.is_none() && end.is_none()`: that is also the state you
    /// get by clearing the only end you had chosen, so seeding on it filled
    /// the panel straight back in — the one thing the seeding promises not
    /// to do. Cleared by "Start over", which is a pristine panel again.
    pub touched: bool,
    /// A build answered 403 and the ping is being re-read to find out why —
    /// the route deliberately says "switched off" and "nothing scanned yet"
    /// the same way, so no reason is named until the probe comes back. The
    /// user is never shown an explanation that then has to be retracted.
    pub probe: bool,
    /// Why the stops list is empty, when it is — what separates "worth a
    /// retry" from "the feature is gone" and "pick another song". The note
    /// carries the sentence; this carries the branch.
    pub empty: SonicEmpty,
}

/// The typed half of an empty journey answer (the note is the worded half).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SonicEmpty {
    /// Nothing structural: the server looked and found no arc. Retryable.
    #[default]
    Plain,
    /// The feature is on but nothing is scanned yet — a retry resolves
    /// once the discovery scan has run.
    ScanPending,
    /// The feature was switched off under us. Nothing to retry; the next
    /// real ping takes the entry point with it.
    TurnedOff,
    /// An end has no embedding yet; the note names which. The fix is
    /// editing or waiting, so no retry is offered.
    NotAnalyzed,
}

impl Default for SonicPath {
    fn default() -> Self {
        SonicPath {
            view: SonicView::Setup,
            start: None,
            end: None,
            length: crate::api::types::JOURNEY_DEFAULT_LENGTH,
            stops: Vec::new(),
            pending: false,
            fetched: false,
            note: None,
            touched: false,
            probe: false,
            empty: SonicEmpty::Plain,
        }
    }
}

impl SonicPath {
    pub fn side(&self, side: SonicSide) -> Option<&Track> {
        match side {
            SonicSide::Start => self.start.as_ref(),
            SonicSide::End => self.end.as_ref(),
        }
    }

    pub(crate) fn set_side(&mut self, side: SonicSide, track: Option<Track>) {
        self.touched = true;
        match side {
            SonicSide::Start => self.start = track,
            SonicSide::End => self.end = track,
        }
    }

    /// Both ends chosen — the only state [`SonicRow::Build`] can act from.
    pub fn ready(&self) -> bool {
        self.start.is_some() && self.end.is_some()
    }

    /// The stops as a queue.
    pub fn tracks(&self) -> Vec<Track> {
        self.stops.iter().map(|stop| stop.to_track()).collect()
    }
}

/// What the full-screen view's Discover tab is showing.
///
/// One question, asked about whatever is on the speakers, and re-asked when
/// that changes. Choosing what to look around from belongs on the Discover
/// *tab*, which is a place you go to look something up; this is a panel you
/// glance at while a track plays, and it should need no steering.
///
/// Deliberately not the browser tab's state, for that reason: that one is a
/// drill anchored on a seed you chose, and it stays put while you walk
/// around inside it. Sharing them would mean drilling into an artist in the
/// browser silently changing what "what this sounds like" says about the
/// track you are listening to.
#[derive(Debug)]
pub struct NowDiscover {
    /// The filepath it was asked about. A reply naming anything else is
    /// about a track that has since finished, and the panel is already
    /// showing the next one's wait.
    pub seed: String,
    pub tracks: Vec<crate::api::types::SimilarTrack>,
    pub pending: bool,
    /// Why the list is short or empty, in the server's own words — an
    /// unanalysed track, a library with nothing close, discovery switched
    /// off. Kept here rather than flashed in the footer: it describes what
    /// is on screen.
    pub note: Option<String>,
}

/// Choosing which genres the filter applies to.
#[derive(Clone, Debug, Default)]
pub struct GenrePicker {
    /// Every genre the server knows, alphabetical as it sent them.
    pub all: Vec<String>,
    pub row: usize,
    pub loading: bool,
    /// Why the list could not be fetched, when it could not.
    pub failed: Option<String>,
    /// How many genres of each kind the server has — `None` until it says,
    /// and from one that predates the choice (the Genres sheet then offers
    /// no kinds).
    pub sources: Option<crate::api::types::GenreSources>,
    /// The kind the list in hand was asked under.
    pub shown: Option<GenreSource>,
}

/// The next track, as announced to the engine for a crossfade — plus
/// everything the pick was made against, so its staleness can be seen from
/// here. The pick is rolled once and then *held*: recomputed each refresh,
/// a shuffled next would come up different every time, and the engine would
/// open a track that stops being the answer before it plays.
struct AnnouncedNext {
    /// The playing row this pick is "next" relative to.
    for_current: usize,
    index: usize,
    /// The track that was at `index` — how a queue edit shows up.
    filepath: String,
    url: String,
    hint: Option<f64>,
    /// The rules of the roll; either changing re-rolls it.
    shuffle: bool,
    repeat: Repeat,
    /// Whether this announced the track to itself — the gapless repeat-one
    /// seam. Snapshotted because the seam is only lawful under the mode
    /// that made it: left standing when crossfade comes on, it fed the
    /// engine a self to blend into, the exact invisible transition the
    /// duplicate refusal exists to prevent.
    self_seam: bool,
}

pub struct App {
    /// Which server this is, whose token, as one value — not five parallel
    /// fields that every connect path had to remember together (audit #56).
    pub session: Session,
    /// Every saved server as the queue needs it — enough to reach a track
    /// that lives somewhere other than the session (contract clause 30).
    /// Seeded by the shell from the config and the credentials; the
    /// session's own server is answered from `session` first.
    pub servers: Vec<KnownServer>,
    /// Every tunnel the api worker holds open, by identity — the session's
    /// own and the ones the queue needs — as the worker last reported it
    /// (contract clause 38).
    pub tunnels: std::collections::BTreeMap<String, TunnelState>,
    /// The tunnel identity the session is waiting on: `begin` opened it and
    /// connects through it the moment it comes up.
    pub pending_tunnel: Option<String>,
    /// Failed dials per tunnel, for the ladder; cleared when one comes up.
    pub tunnel_retry: std::collections::BTreeMap<String, TunnelRetry>,
    /// When each tunnel stopped being referenced, for the release grace.
    pub tunnel_release: std::collections::BTreeMap<String, crate::clock::Instant>,
    /// The row parked on a tunnel that is not up yet (contract clause 37).
    pub tunnel_wait: Option<TunnelWait>,
    /// Direct access per peer, by the peer's identity (contract clause 27).
    pub direct: std::collections::BTreeMap<String, DirectState>,
    /// The parents whose capability payload said `federationDirect`.
    pub direct_offered: std::collections::BTreeSet<String>,
    /// The address each peer's own tunnel last came up at, by the peer's
    /// identity. It outlasts `tunnels`: a session at a tunnel let go
    /// meanwhile is no less at the peer's ([`App::session_on_peer_bridge`]).
    peer_bridges: std::collections::BTreeMap<String, String>,
    /// The guest token of the session's own Connect, the last one out, where
    /// it goes over a peer's own tunnel.
    connecting_direct: Option<String>,
    /// The rooms' asks, for a guest ticket that lapses under them.
    room_asks: RoomAsks,
    /// Moves of a session's transport still out: the worker answers each with
    /// a `Retargeted` or a `RetargetFailed`.
    moves_out: u32,
    /// The name the session's Connected came under. The worker knows the
    /// session by it, whatever its server was renamed to since.
    seated_as: String,
    /// The server whose pairing code was found gone ([`App::begin`]). The
    /// session names none from then on, and what it still holds is that one's.
    unpaired: String,
    /// The servers taken off the saved list in this run. The session stays on
    /// one that it was on, or was on its way to; nothing it saves lists that
    /// again. A code pasted for it does.
    pub(crate) unlisted: std::collections::BTreeSet<String>,
    /// The folder the next session seated opens at, where the shell knows
    /// one: it reads the saved places, and says so just before the App hears
    /// of a server it did not pick.
    pub(crate) opens_at: Option<String>,
    /// Booted with `--bundled-server`: the installer's own server, which the
    /// servers room never offers to remove (contract clauses 50–58).
    pub bundled_server: Option<String>,
    /// Save the queue and the place in it, and bring both back on launch
    /// (contract clause 39). The shell's saver reads it; Settings toggles it.
    pub resume_queue: bool,
    /// A restored queue's place — row and seconds in — opened paused and
    /// never auto-played (contract clause 40). Spent by the first play,
    /// which starts that row there; kept as the saved position until then,
    /// so a checkpoint written before anything plays keeps the spot.
    pub resume_spot: Option<(usize, f64)>,
    /// The track that spot belongs to: queue edits before the first play
    /// re-index the rows, so the seek applies only where THIS track stands.
    pub resume_track: Option<String>,
    /// A tunnel dialled from a pasted code, held up until its Connected
    /// seats the session or the dial is walked away from: a sign-in form
    /// can stand on it for longer than the idle release grace.
    pub tunnel_hold: Option<String>,
    pub connected: bool,
    pub connecting: bool,
    /// Whether this shell draws the App's own connect screen while no
    /// session is up. The TUI does, and the keys typed into its fields
    /// must not fire playback — so [`App::act`] routes everything there.
    /// The GUI has forms of its own and shows the room's words instead, so
    /// its transport stays live for the queue's rows from other servers
    /// (multi-server contract, clauses 11 and 13); it switches this off.
    pub connect_screen: bool,
    pub connect: ConnectForm,

    pub tab: Tab,
    pub focus: Focus,

    pub path: String,
    /// Whether the next listing is the one that gets to say where we are.
    ///
    /// Every other listing has to agree with `path`, which works because
    /// `path` moves when the request goes out rather than when the reply
    /// lands. The browse that opens the browser is the exception both ways:
    /// it asks for [`crate::api::BEST_START`], which only the server can
    /// resolve, or for a remembered path the server may spell back
    /// differently — and there is nothing on screen yet for a wrong answer
    /// to overwrite.
    opening: bool,
    pub files: Pane,
    pub library: Pane,
    /// Breadcrumb through the tag hierarchy; the last element is the view on
    /// screen. Always non-empty once the Library tab has been opened.
    pub library_stack: Drill<LibraryNode>,
    /// The albums reply, kept whole beside the pane's rows: the GUI's grid
    /// wants each album's art file and year, which the row labels flatten
    /// away. Same bargain as `search_hits`. Cleared with the session — the
    /// list belongs to one server.
    pub albums: Option<Vec<crate::api::types::Album>>,
    /// The mood filter `albums` was asked under (the GUI's Filters): a
    /// return to the wall seats the cache only while it still matches.
    pub albums_moods: MoodFilter,
    /// The order a filtered Recent or Rated list stands in: by match (the
    /// surest first) or its own. The GUI's Sort sets it; the TUI never does.
    pub(crate) songs_by_match: bool,
    /// The song list in the Library pane, by filepath: each song's place in
    /// the server's order and its place by match ([`match_order`]) — what
    /// [`Self::sort_songs`] orders by, by key rather than from the order on
    /// screen, so either way and back is exact. Only a filtered answer has
    /// matches; any other list leaves this `None`. Cleared with the
    /// session, as `albums` is.
    ///
    /// [`match_order`]: crate::api::types::match_order
    pub(crate) song_ranks: Option<HashMap<String, (u32, u32)>>,
    /// A mood re-ask still out ([`Self::switch_moods`]): the node the rows
    /// on screen were answered under, and the node asked for. Cleared by
    /// the answer that lands and by a fresh room; consumed by an error, or
    /// by a drill from the rows still standing, which put the node back
    /// ([`Self::put_back_moods`]) — so Done with the same choice asks again,
    /// and Back finds those rows under their own filter.
    mood_undo: Option<(LibraryNode, LibraryNode)>,
    /// A mood re-ask was put back: the GUI's room takes back the choice the
    /// rows carry. The GUI takes it; the TUI never asks one.
    pub(crate) moods_put_back: bool,
    /// The drilled artist's albums, kept whole for the GUI's artist wall the
    /// way `albums` is kept for the root wall (library-rooms contract,
    /// clause 7): the pane holds them as text rows, the wall wants the
    /// covers and years.
    pub artist_albums: Option<(String, Vec<crate::api::types::Album>)>,
    /// Moves every time `albums` or `artist_albums` is replaced, so what is
    /// derived from them — the GUI wall's filtered view — can tell a new
    /// list from the one it was built on without walking either (performance
    /// audit #103). A counter rather than the Vec's address: a freed list's
    /// address comes back for the next one of the same length.
    pub albums_rev: u64,
    /// The Artists and Genres root lists, kept whole the way `albums` is:
    /// they change only with a rescan, and a return to the GUI's room
    /// seats its list from here instead of asking for all of it again
    /// (library-rooms contract, entry point 1; performance audit #99).
    /// Cleared with the session.
    pub artists: Option<Vec<String>>,
    /// The Genres list with the kind it was asked for: a return seats it
    /// only while the kind still matches, and the GUI's switch reads what
    /// the server said it has from it.
    pub genre_list: Option<(crate::api::types::GenreSource, crate::api::types::GenreList)>,
    /// The full block the sheet or Song info asked for last (track-actions
    /// contract, clause 8), by the track's path.
    pub track_info: Option<Track>,
    /// A server's playlist names for the add-to-playlist picker
    /// (track-actions contract, clause 12).
    pub playlist_names: PlaylistNames,
    /// The rating writes out, for the latest-wins revert (clause 11).
    pub(crate) rating_writes: Vec<RatingWrite>,
    rating_seq: u64,
    /// The latest rating write per track (its `rating_seq`), and the
    /// `rating_seq` a details fetch went out under: a block that answers
    /// after a newer write cannot put the older rating back (clause 10) —
    /// with the server it asked, whose song's seed rows its tags then fill
    /// (auto-dj decision 44).
    rated_at: HashMap<String, u64>,
    info_asked: HashMap<String, (u64, Origin)>,
    /// The whole search reply, kept rather than flattened. Every class comes
    /// back in one response, so moving between them costs nothing.
    pub search_hits: Option<Box<crate::api::types::SearchResults>>,
    pub search_stack: Drill<SearchNode>,
    /// Whether the queue is showing as the last column. It is the end of the
    /// same chain -- artist, album, track, queued -- so it reads better as one
    /// more column than as a separate pane that is always there.
    pub queue_column: bool,
    pub discover: Pane,
    pub settings: Pane,
    /// Breadcrumb through the Discover tab, mirroring `library_stack`.
    pub discover_stack: Drill<DiscoverNode>,
 settings_stack: Drill<SettingsNode>,
    /// The track every Discover view hangs off. Captured when a view is
    /// opened so the list doesn't quietly re-anchor when the song changes.
    pub discover_seed: Option<Track>,
    /// The last artist list, kept so drilling into one of them costs nothing.
    pub discover_artists: Vec<crate::api::types::SimilarArtist>,
    /// The full-screen view's own Discover panel, once it has asked.
    pub now_discover: Option<NowDiscover>,
    pub search: Pane,
    pub query: String,
    pub editing_query: bool,
    /// The filter prompt is open and taking keys. Distinct from the filter
    /// itself, which stays applied after you stop typing — the whole point is
    /// to narrow a list and then move around what's left.
    pub filtering: bool,
    pub search_summary: Option<String>,
    /// The query whose results are still wanted — the last one submitted.
    /// Replies answer on their own threads and can pass each other, so a
    /// result set has to name the search it belongs to.
    search_submitted: Option<String>,
    /// That query is out, neither answered nor failed. Not the pane's
    /// `loading`: a drill into an artist lights that too, and a failure of
    /// any pane's puts it out ([`App::search_phase`]).
    search_out: bool,
    /// The session generation: bumped whenever the browse state is shed
    /// for another server, stamped on the library and search asks and
    /// checked on their replies — a slow answer from the server the
    /// session left never fills the new one's same-named list.
    session_gen: u64,

    pub queue: Queue,
    /// What the connected server offers. Default (nothing) until a ping says
    /// otherwise, so an optional feature is never assumed present.
    pub capabilities: crate::api::types::Capabilities,
    /// The server's libraries, as the ping named them. Empty until it answers,
    /// which is the same as "no reason to stop anywhere in particular".
    pub(crate) libraries: Vec<String>,
    /// The server Auto DJ is armed FOR, apart from the session's (auto-dj
    /// contract, clause 19); `None` is off.
    pub dj_server: Option<String>,
    /// What that server offers, once its probe has answered.
    pub dj_info: Option<DjServerInfo>,
    /// The session lane (clause 10).
    pub(crate) lane: autodj::DjLane,
    /// Auto DJ's seed lists (clauses 23, 64–66): they outlive the lane, and
    /// what they keep outlives the run — the pins, and every row while Stay
    /// close holds them in a shell that shows them (decision 41).
    pub seeds: Seeds,
    /// The last Add song pick the lists refused, for the GUI to word once
    /// (clause 65).
    pub seeds_refused: Option<SeedRefusal>,
    /// The empty-queue chooser, when open (clause 2).
    pub dj_chooser: Option<autodj::DjChooser>,
    /// The Auto-DJ tab's keyword entry (clause 49): the word being typed,
    /// while Enter on the Keywords row has it open.
    pub dj_keyword: Option<String>,
    /// The server an opening question is about, until it is answered.
    dj_target: Option<String>,
    /// Play from's home: where Start arms the DJ, whichever server is
    /// browsed — the one chosen in the room, and whichever the DJ last ran
    /// on. `None` until then: the session's stands in.
    pub dj_home: Option<String>,
    /// Whether this shell shows Play from (the GUI's room and its quick
    /// config). Only then does Start go to the home: a shell with no such
    /// row — the TUI's tab — arms the server it stands on, as it always
    /// has, and that one becomes the home.
    pub dj_shows_play_from: bool,
    /// Whether this shell shows the Seeds sheet (the GUI's room and quick
    /// config). Only there do the owner's answers for the sheet's lists hold
    /// (auto-dj decision 41): Stay close keeps every row it shows through new
    /// queues, Stop and Start and restarts, the file with it, and a first song
    /// chosen in Stay close joins More like pinned. A shell with no sheet —
    /// the TUI's tab, the web build — keeps the old rules: a pin nobody can
    /// see or remove is never made, Stay close starts over with each new
    /// queue, and the file keeps the pins alone. The pins carry over between
    /// the two. Read by the prefs' load, so a shell sets it first
    /// ([`App::with_seeds_sheet`]).
    pub dj_shows_seeds: bool,
    /// The songs last played on a server, for Recently played: whose they
    /// are, and the list once it has answered (`None` while it is out).
    pub dj_recent: Option<(String, Option<Vec<Track>>)>,
    /// The old `autodj` mode was on: arm on the session's server at start.
    dj_migrate: bool,
    /// How Auto DJ chooses (clause 51).
    pub dj: dj::Settings,
    /// The Auto-DJ tab of the full-screen view: which row the cursor is on,
    /// what a sample produced, the genre chooser when it is open. Always
    /// present now that the tab *is* the panel — there is no separate modal
    /// to be open or shut.
    pub dj_panel: DjPanel,
    /// The Sonic Path tab: two ends, a length, and the path between them.
    pub sonic: SonicPath,
    pub sonic_pane: Pane,
    pub sonic_stack: Drill<SonicNode>,
    /// An armed song picker: the next track chosen anywhere in the browser
    /// goes to whoever asked instead of playing. The webapp's `songCapture`,
    /// and the reason it lives on the App rather than on the panel that
    /// armed it — it is answered from whichever tab the user wanders into.
    pub capture: Option<Capture>,
    /// The playlist name being typed, when the save prompt is up.
    pub sonic_playlist_name: Option<String>,
    /// The songs the save prompt writes when a room other than the sonic
    /// path opened it — the GUI Discover room's library songs (discovery-
    /// page clause 64); `None` saves the sonic path's stops.
    pub playlist_save_files: Option<Vec<String>>,
    /// The GUI's Discover room: its own row model (docs/ux-contracts/
    /// discovery-page.md), apart from the TUI's Discover tab above.
    pub taste: taste::TasteState,
    /// The GUI's Peer recs room (docs/ux-contracts/peer-recommendations.md):
    /// its visit, its asks and its preview clip, apart from Discover's.
    pub peer_recs: peer_recs::PeerRecsState,
    /// Keep a copy's state for the user's own server in front — its gate,
    /// its jobs, the marks, the open window (discovery-page clauses
    /// 100–149; the keep-a-copy-from-browsing spec §3.2) — kept across
    /// moves onto that server's connected servers.
    pub keep: keep::KeepState,
    /// The other own servers' states, parked, and what Keep a copy keeps
    /// beside them: each own server's flags, the connected servers each
    /// lists, the album page's credit ask.
    pub(crate) keep_shelf: keep::KeepShelf,
    /// Tracks played recently, newest first. Feeds both the sonic anchor and
    /// the artist cooldown, so the session anchors on where it has been
    /// rather than only on the song currently sounding.
    autodj_recent: Vec<Track>,
    pub status: PlayerStatus,
    /// The source asked for but not yet heard back about.
    ///
    /// Playback state arrives a tick behind the decision to play, and opening
    /// a remote track takes as long as it takes. In that gap the last status
    /// still describes the track that just finished, so the transport read
    /// "<the next track> · stopped" at 2:54 of a track nobody was on. Holding
    /// the source we are waiting for lets a status about anything else be
    /// recognised as describing where we no longer are.
    starting: Option<String>,
    /// The URL of the last play this side asked for (or the engine moved
    /// to): a status naming any other source is a track we are past — the
    /// tail of one that failed to open's predecessor, say — and resets
    /// nothing about this row.
    current_url: Option<String>,
    /// Tracks that failed to start since the last one that played. Bounds the
    /// skipping so a queue of nothing but broken files stops rather than
    /// looping.
    failures: usize,
    /// Retries of the row being played after a transient failure whose
    /// server answered the probe (contract clause 37); reset by a play
    /// that took.
    retries: u32,
    /// A transient failure waiting on its probe: the row it happened on.
    probing: Option<usize>,
    /// The hold (contract clause 37): a row whose server did not answer.
    /// Playback stays on it, the server is asked again every few seconds,
    /// and the row starts the moment it answers.
    pub stall: Option<Stall>,
    /// The debug log's two switches, mirrored from crate::logging for the
    /// Settings rows: whether anything is written, and how loud once it is.
    /// `log_touched` is what lets quitting persist only choices actually
    /// made here, not ones the environment forced.
    pub log_write: bool,
    pub log_level: crate::logging::Level,
    /// Which of the two the user actually chose in this session's Settings,
    /// tracked separately. One flag for both meant that nudging the level
    /// in a session started with MSTREAM_LOG=1 also persisted `write =
    /// true`, quietly turning on permanent disk logging nobody asked for
    /// (PR #5 review).
    log_write_touched: bool,
    log_level_touched: bool,
    /// The log viewer, while it is open — it owns the movement keys.
    pub log_view: Option<LogView>,
    /// How the Quick Connect tunnel is reaching the server, when this
    /// session rides one. Fed by the worker's sampler; the header shows it
    /// beside the session name. None outside tunnel sessions.
    pub tunnel_path: Option<crate::quickconnect::TunnelPath>,
    /// How to walk the file browser back if the Browse in flight fails: the
    /// path it replaced, and that folder's rows where they are not the last
    /// of the trail's columns, as the way in leaves them. A tunnel that
    /// flakes mid-browse otherwise left the navigation standing — path one
    /// level deep, a phantom column beside a listing that never changed —
    /// and every retry of the click stacked another copy. Cleared by the
    /// listing that answers; consumed by the error that doesn't. Back arms it
    /// where no column is behind it, and keeps the rows it leaves here.
    browse_undo: Option<(String, Option<Trail>)>,
    /// The folder last walked back from. An error names no ask, so it may
    /// have been another's: the folder comes then, and is taken unless an
    /// action used the rows that were put back. Where it was Back that asked,
    /// the next one starts from it ([`App::folder_above`]).
    browse_undone: Option<Undone>,
    /// Where the last seek was told to land, so the next press builds on it,
    /// and whether the audio thread has said it is done with that seek. The
    /// position heard is stale while a seek is in flight: status refreshes a
    /// few times a second, so a quick `}}}` all read the same base and moved
    /// one minute, not three, and a seek waiting on the network holds the
    /// audio thread, statuses and all, for as long as its bytes take —
    /// seconds, for a FLAC with no seek table on a slow link. So the goal
    /// stands until the thread names it done ([`Event::Seeked`]) and the
    /// status after that says where playback landed, which may lawfully be
    /// short of the ask (the engine's end-of-track runway clamp). A source
    /// change under it drops it too.
    seek_goal: Option<(f64, bool)>,
    pub volume: f32,
    /// Seconds of blend between tracks, from `crossfade_seconds` in
    /// config.toml; 0 is off. Also adjustable in the Auto-DJ panel (C4).
    pub crossfade: f32,
    /// Sample-tight boundaries when no blend is set, from `gapless` in
    /// config.toml. The announcement machinery serves both.
    pub gapless: bool,
    /// Manual skips blend for a second instead of breathing (C6).
    pub blend_skips: bool,
    /// Pause and resume ride a short ramp (C6).
    pub pause_fade: bool,
    /// The next track as told to the engine, so a blend can open it early.
    /// Held to keep the answer stable: recomputing on every refresh would
    /// re-roll a shuffled pick each time, and to know whether the engine's
    /// announcement is stale without asking it.
    announced: Option<AnnouncedNext>,
    /// Play reporting (docs/ux-contracts/play-reporting.md): the open
    /// session, the outbox, the batch in flight.
    pub stats: stats::Stats,
    pub now_playing: Option<Track>,
    /// Covers fetched this session, keyed by the server's art filename.
    /// `None` records both "asked, nothing there" and "asked, still
    /// waiting" — the two draw the same, and the entry is what stops a
    /// second request either way.
    pub art: HashMap<String, Option<Art>>,
    /// The cache's insertion order, oldest first: what goes when it fills.
    art_order: VecDeque<String>,
    /// What the GUI last drew covers for — what eviction leaves alone,
    /// with the playing track's (performance audit #91).
    art_on_view: ArtOnView,
    /// The covers whose entry — decoded or still asked for — is the
    /// server's 256 px copy rather than the original (performance audit
    /// #92): what the playing track asks for again at full size.
    art_small: HashSet<String>,
    /// Track shapes fetched this session, keyed by filepath. `None` records
    /// both "asked, nothing there" and "asked, still waiting" — the bar draws
    /// the same either way, and the entry is what stops a second request.
    ///
    /// Keyed by filepath rather than by an art file, because a waveform
    /// belongs to one recording where a cover belongs to a whole album — so
    /// this turns over faster than [`App::art`] does.
    pub waveforms: HashMap<String, Option<Vec<u8>>>,
    waveform_order: VecDeque<String>,
    /// Covers and shapes whose last ask went unanswered, and how often:
    /// what the tunnels' ladder spaces the next ask by (performance audit
    /// #89). Beside the caches rather than in them, so the slot a failure
    /// gave back still reads as a gap to everything that draws.
    pub(crate) art_retry: HashMap<String, TunnelRetry>,
    waveform_retry: HashMap<String, TunnelRetry>,
    /// What the terminal can draw as pixels rather than characters, and the
    /// cover encoded for it. Starts off and is only ever turned on by the
    /// real binary against a real terminal — a test, a replay run and the
    /// browser build all keep the character rendering, which is the point
    /// (see `tui::graphics`).
    pub graphics: crate::tui::graphics::Graphics,
    pub audio_available: bool,
    /// The main commands the App's own advance just sent (a track's end, a
    /// handover's fallback, a failed row's skip or retry, an Auto DJ top-up;
    /// never an opener, see `apply_event`): not the listener's, so they
    /// leave a preview press alone (peer-recs build plan D19). Kept until
    /// the next event or action, since a shell notes a batch once more on
    /// its way out (`Gui::pend`).
    own_advance: Vec<AudioCmd>,
    /// A copy of the audio coming out of the engine, for the visualiser to
    /// draw. Read-only from here and `None` off the real audio thread, so a
    /// test or a replay run without one draws the same as silence.
    pub tap: Option<Arc<crate::engine::tap::AudioTap>>,
    /// The last place the pointer was seen, when the terminal reports it.
    pub pointer: Option<ratatui::layout::Position>,
    /// Which visualiser is showing, and everything it remembers between
    /// frames — bars fall from where they were, and a spectrogram is nothing
    /// but where it has been.
    pub viz: crate::tui::viz::Visualizer,
    /// The facts column's copy of the cover mosaic, resampled to its box
    /// and kept between frames. Separate from the visualiser's own grid on
    /// purpose: the two draw at different sizes in the same frame.
    pub cover_pane: crate::tui::viz::CoverPane,
    /// The tap's latest audio, refilled in place each frame. The visualiser
    /// asks thirty times a second and the answer is the same size every
    /// time, so the buffer is kept rather than allocated per frame — and
    /// held across the reads that miss (the tap only ever *tries* its
    /// lock), so one busy tick freezes the picture instead of blinking it
    /// into placeholder text.
    pub heard: crate::engine::tap::TapFrame,
    /// The full-screen now-playing view. A view rather than an overlay: every
    /// normal key still means what it meant, so `space`, `n` and the seek keys
    /// keep working while you are looking at it.
    pub fullscreen: bool,
    /// Which frame the spinner is on. Advanced by the event loop against a
    /// wall clock rather than counted per draw, so it turns at one speed
    /// whether the app is idle or flooded — and stays still under test.
    pub spinner: usize,
    /// Whether the last frame drew the spinner: a turn of it is a frame to
    /// draw, and with none on screen it is not (performance audit #102).
    /// Set by the drawing, which holds the App only to read it.
    pub spinner_shown: std::cell::Cell<bool>,
    pub now_tab: NowTab,
    /// Cursor for whichever now-playing tab is not the queue. The Queue tab
    /// keeps using the queue's own selection, so `d` there removes the row you
    /// are looking at rather than one the other screen had highlighted.
    pub now_scroll: usize,
    /// Where the window onto that list starts. Kept beside the cursor rather
    /// than worked out fresh each frame: a scroll offset computed into a
    /// local is thrown away with the frame, so the next one starts from the
    /// top again and pins the cursor to the bottom edge for good — the trap
    /// [`crate::tui::ui`] documents on the queue panel.
    pub now_offset: usize,

    pub message: Option<Message>,
    pub show_help: bool,
    pub should_quit: bool,
    /// The bindings in force. Held here rather than looked up globally so the
    /// help screen and the key handler can never disagree about them.
    pub keymap: Keymap,
}

impl App {
    /// Build the app from a saved session, returning the effects needed to get
    /// started (connect immediately, or show the connect form).
    pub fn new(server: Option<String>, token: Option<String>, username: Option<String>) -> Self {
        let mut app = App {
            session: Session {
                server: server.clone().unwrap_or_default(),
                server_id: server.clone().unwrap_or_default(),
                tunnel_code: None,
                token,
                username,
                self_signed: false,
                peer: None,
            },
            servers: Vec::new(),
            tunnels: Default::default(),
            pending_tunnel: None,
            tunnel_retry: Default::default(),
            tunnel_release: Default::default(),
            tunnel_wait: None,
            direct: Default::default(),
            direct_offered: Default::default(),
            peer_bridges: Default::default(),
            connecting_direct: None,
            room_asks: RoomAsks::default(),
            moves_out: 0,
            seated_as: String::new(),
            unpaired: String::new(),
            unlisted: Default::default(),
            opens_at: None,
            bundled_server: None,
            resume_queue: true,
            resume_spot: None,
            resume_track: None,
            tunnel_hold: None,
            connected: false,
            connecting: false,
            connect_screen: true,
            connect: ConnectForm::default(),
            tab: Tab::Files,
            focus: Focus::Browser,
            path: String::new(),
            opening: true,
            files: Pane::default(),
            library: Pane::default(),
            library_stack: Drill::new(LibraryNode::Root),
            albums: None,
            albums_moods: MoodFilter::NONE,
            songs_by_match: false,
            song_ranks: None,
            mood_undo: None,
            moods_put_back: false,
            artist_albums: None,
            albums_rev: 0,
            artists: None,
            genre_list: None,
            track_info: None,
            playlist_names: PlaylistNames::Unasked,
            rating_writes: Vec::new(),
            rating_seq: 0,
            rated_at: HashMap::new(),
            info_asked: HashMap::new(),
            search_hits: None,
            search_stack: Drill::new(SearchNode::Root),
            queue_column: false,
            discover: Pane::default(),
            discover_stack: Drill::new(DiscoverNode::Root),
            settings: Pane::default(),
            settings_stack: Drill::new(SettingsNode::Root),
            discover_seed: None,
            discover_artists: Vec::new(),
            now_discover: None,
            search: Pane::default(),
            query: String::new(),
            editing_query: false,
            filtering: false,
            search_summary: None,
            search_submitted: None,
            search_out: false,
            session_gen: 0,
            queue: Queue::default(),
            capabilities: Default::default(),
            libraries: Vec::new(),
            dj_server: None,
            dj_info: None,
            lane: Default::default(),
            seeds: Seeds::default(),
            seeds_refused: None,
            dj_chooser: None,
            dj_keyword: None,
            dj_target: None,
            dj_home: None,
            dj_shows_play_from: false,
            dj_shows_seeds: false,
            dj_recent: None,
            dj_migrate: false,
            dj: dj::Settings::default(),
            dj_panel: DjPanel::default(),
            sonic: SonicPath::default(),
            sonic_pane: Pane::default(),
            sonic_stack: Drill::new(SonicNode::Root),
            capture: None,
            taste: taste::TasteState::default(),
            peer_recs: peer_recs::PeerRecsState::default(),
            keep: keep::KeepState::default(),
            keep_shelf: keep::KeepShelf::default(),
            sonic_playlist_name: None,
            playlist_save_files: None,
            autodj_recent: Vec::new(),
            status: PlayerStatus::default(),
            starting: None,
            current_url: None,
            failures: 0,
            retries: 0,
            probing: None,
            stall: None,
            browse_undo: None,
            browse_undone: None,
            log_write: crate::logging::writing(),
            log_level: crate::logging::level(),
            log_write_touched: false,
            log_level_touched: false,
            log_view: None,
            tunnel_path: None,
            seek_goal: None,
            volume: 1.0,
            crossfade: 0.0,
            gapless: false,
            blend_skips: false,
            pause_fade: false,
            announced: None,
            stats: stats::Stats::default(),
            now_playing: None,
            art: HashMap::new(),
            art_order: VecDeque::new(),
            waveforms: HashMap::new(),
            waveform_order: VecDeque::new(),
            art_retry: HashMap::new(),
            art_small: HashSet::new(),
            art_on_view: ArtOnView::default(),
            waveform_retry: HashMap::new(),
            graphics: crate::tui::graphics::Graphics::disabled(),
            audio_available: true,
            own_advance: Vec::new(),
            tap: None,
            pointer: None,
            viz: Default::default(),
            cover_pane: Default::default(),
            heard: Default::default(),
            fullscreen: false,
            spinner: 0,
            spinner_shown: std::cell::Cell::new(false),
            now_tab: NowTab::Queue,
            now_scroll: 0,
            now_offset: 0,
            message: None,
            show_help: false,
            should_quit: false,
            keymap: Keymap::default(),
        };
        // A tunnel identity is not an address: it can't be typed, edited or
        // connected to directly, so it stays out of both the endpoint and the
        // form until dialling turns it into a loopback URL.
        if crate::quickconnect::is_tunnel_id(&app.session.server_id) {
            app.session.server.clear();
        } else {
            // Prefill only a server we actually know — a saved session, or one
            // passed on the command line. Guessing localhost just means the
            // first thing a new user does is delete it.
            app.connect.server = server.unwrap_or_default();
        }
        app
    }

    /// Apply the `[keys]` section. Anything wrong with it is reported on the
    /// first screen rather than thrown, because a mistyped binding should
    /// cost you that binding and nothing else.
    pub fn with_keys(
        mut self,
        overrides: &std::collections::BTreeMap<String, Vec<String>>,
    ) -> Self {
        if overrides.is_empty() {
            return self;
        }
        let (keymap, warnings) = Keymap::default().with_overrides(overrides);
        self.keymap = keymap;
        if let Some(first) = warnings.first() {
            self.error(match warnings.len() {
                1 => first.clone(),
                n => format!("{first} (and {} more)", n - 1),
            });
        }
        self
    }

    /// Supply the pairing code for a remembered tunnel server, which is what
    /// makes reconnecting to one possible at all.
    pub fn with_tunnel(mut self, code: Option<String>) -> Self {
        self.session.tunnel_code = code;
        self
    }

    /// Whether this shell shows the Seeds sheet ([`App::dj_shows_seeds`]) —
    /// before [`App::with_prefs`], whose load keeps by that shell's rules.
    pub fn with_seeds_sheet(mut self, shown: bool) -> Self {
        self.dj_shows_seeds = shown;
        self
    }

    /// Start from remembered preferences.
    pub fn with_prefs(mut self, prefs: &crate::config::PlayerPrefs) -> Self {
        self.volume = prefs.volume.clamp(0.0, 1.0);
        self.queue.repeat = Repeat::from_label(&prefs.repeat);
        self.queue.shuffle = prefs.shuffle;
        self.dj_server = prefs.autodj_server.clone().filter(|s| !s.trim().is_empty());
        self.dj_home = prefs.autodj_home.clone().filter(|s| !s.trim().is_empty());
        self.dj_migrate = self.dj_server.is_none() && !prefs.autodj.is_empty() && prefs.autodj != "off";
        // The same clamp as the engine's, so the file and the behavior
        // agree; anything unreadable costs the blend and nothing else.
        self.crossfade = if prefs.crossfade_seconds.is_finite() {
            prefs.crossfade_seconds.clamp(0.0, 30.0)
        } else {
            0.0
        };
        self.gapless = prefs.gapless;
        self.blend_skips = prefs.blend_skips;
        self.pause_fade = prefs.pause_fade;
        self.resume_queue = prefs.resume_queue;
        self.dj = dj::Settings::from_prefs(&prefs.dj, &prefs.autodj);
        // What the file kept (auto-dj clause 66): the pins — and, where this
        // shell shows the Seeds sheet, every row, frozen as it stood, when
        // the file says Stay close (decision 41): the lists and the mode
        // agree from the first frame.
        self.seeds = Seeds::from_prefs(
            &prefs.dj.more_like_pins,
            &prefs.dj.less_like_pins,
            self.dj.sonic_anchor == dj::SonicAnchor::Locked,
            self.dj_shows_seeds,
            crate::clock::Instant::now(),
        );
        self
    }

    /// The preferences worth remembering for next time.
    pub fn prefs(&self) -> crate::config::PlayerPrefs {
        // The room's settings, and what the seed lists keep (clause 66): the
        // pins, and in Stay close every row where this shell shows them
        // (decision 41).
        let mut dj = self.dj.to_prefs();
        (dj.more_like_pins, dj.less_like_pins) = self.seeds.to_prefs(self.dj_shows_seeds);
        crate::config::PlayerPrefs {
            // Rounded because this lands in a file people are meant to read;
            // 0.74999994 is noise from repeated nudges.
            volume: (self.volume * 100.0).round() / 100.0,
            repeat: self.queue.repeat.label().to_string(),
            shuffle: self.queue.shuffle,
            autodj_server: self.dj_server.clone(),
            autodj_home: self.dj_home.clone(),
            crossfade_seconds: self.crossfade,
            gapless: self.gapless,
            blend_skips: self.blend_skips,
            pause_fade: self.pause_fade,
            resume_queue: self.resume_queue,
            dj,
            // Settings from a newer player belong to the file, not to this
            // app's state; `PlayerPrefs::adopt` is what carries them across.
            ..Default::default()
        }
    }

    /// Effects to run at startup.
    pub fn start(&mut self) -> Vec<Effect> {
        let mut effects = self.begin();
        // The three-mode panel's "on" never named a server: it arms on the
        // remembered session's (the contract's migration table).
        if std::mem::take(&mut self.dj_migrate) {
            let id = if self.session.server_id.is_empty() {
                self.session.server.clone()
            } else {
                self.session.server_id.clone()
            };
            if !id.is_empty() {
                self.dj_server = Some(id);
            }
        }
        // Remembered as on comes back ARMED, never playing (clause 61); its
        // server is probed as soon as it can be reached.
        if self.dj_armed() && self.connected {
            effects.extend(self.probe_dj());
        }
        self.note_pending(&effects);
        effects
    }

    pub fn input_mode(&self) -> InputMode {
        if !self.connected
            || self.editing_query
            || self.filtering
            || self.sonic_playlist_name.is_some()
            || self.dj_keyword.is_some()
        {
            InputMode::Editing
        } else if self.dj_panel.genres.is_some()
            || self.dj_panel.sources.is_some()
            || self.dj_chooser.is_some()
        {
            // The DJ's choosers are modals drawn over either screen, so they
            // own the keyboard there.
            InputMode::Panel
        } else if self.fullscreen {
            InputMode::Now
        } else {
            InputMode::Normal
        }
    }

    /// The now-playing tabs this session can actually fill. Lyrics turns on
    /// the track rather than the server, so the strip changes shape as the
    /// queue moves — which is why nothing may assume its own tab still exists.
    pub fn now_tabs(&self) -> Vec<NowTab> {
        NOW_TABS.iter().copied().filter(|tab| self.now_tab_available(*tab)).collect()
    }

    fn now_tab_available(&self, tab: NowTab) -> bool {
        match tab {
            NowTab::Queue | NowTab::AutoDj | NowTab::Visualizer => true,
            NowTab::Lyrics => {
                self.now_playing.as_ref().is_some_and(|track| track.metadata.has_lyrics)
            }
            NowTab::Discover => self.capabilities.discovery,
        }
    }

    /// The tab on screen. Falls back rather than trusting the stored one: the
    /// track that was carrying the Lyrics tab can end while you are reading it.
    pub fn now_tab(&self) -> NowTab {
        if self.now_tab_available(self.now_tab) { self.now_tab } else { NowTab::Queue }
    }

    fn move_now_tab(&mut self, delta: isize) -> Vec<Effect> {
        let tabs = self.now_tabs();
        let current = self.now_tab();
        let at = tabs.iter().position(|t| *t == current).unwrap_or(0) as isize;
        // Wrap: five tabs and two keys, so walking off one end and coming back
        // round beats making the user turn around.
        let next = (at + delta).rem_euclid(tabs.len() as isize) as usize;
        self.now_tab = tabs[next];
        self.now_scroll = 0;
        self.now_offset = 0;
        Vec::new()
    }

    // The Tab → pane mapping lives in this adjacent pair and nowhere else
    // (audit #59). It used to be five tables — two of them uncheckable, so
    // a missed arm was a spinner that never lit or never stopped — and
    // every other reader now routes through these exhaustive matches.

    pub fn pane(&self) -> &Pane {
        self.pane_for(self.tab)
    }

    pub(crate) fn pane_mut(&mut self) -> &mut Pane {
        let tab = self.tab;
        self.pane_for_mut(tab)
    }

    pub(crate) fn pane_for(&self, tab: Tab) -> &Pane {
        match tab {
            Tab::Files => &self.files,
            Tab::Library => &self.library,
            Tab::Search => &self.search,
            Tab::Discover => &self.discover,
            Tab::SonicPath => &self.sonic_pane,
            Tab::Settings => &self.settings,
        }
    }

    pub(crate) fn pane_for_mut(&mut self, tab: Tab) -> &mut Pane {
        match tab {
            Tab::Files => &mut self.files,
            Tab::Library => &mut self.library,
            Tab::Search => &mut self.search,
            Tab::Discover => &mut self.discover,
            Tab::SonicPath => &mut self.sonic_pane,
            Tab::Settings => &mut self.settings,
        }
    }

    /// Note which panes have a request in flight, reading it off the effects
    /// that were just produced rather than asking every call site to remember.
    /// Tagging by the command means a reply for a tab you have since left
    /// still clears the right spinner.
    pub(crate) fn note_pending(&mut self, effects: &[Effect]) {
        // A main transport command cancels a preview press that only
        // resolves or waits (peer-recs build plan D19): every effect
        // passes here, whoever made it. The App's own advance (a track's
        // end, a failed row walked past, a DJ top-up: `apply_event`) is not
        // the listener's command, and passes by.
        let main = main_commands(effects);
        if !main.is_empty() && main != self.own_advance {
            self.own_advance.clear();
            self.peer_recs_main_command();
        }
        for effect in effects {
            // Playback is answered by the audio thread rather than a pane, so
            // it gets recorded here rather than lighting a spinner.
            if let Effect::Audio(cmd) = effect {
                match cmd {
                    AudioCmd::Play { url, duration_hint } => {
                        self.starting = Some(url.clone());
                        // Describe what was asked for, so the bar shows the
                        // new track's length from nothing rather than the old
                        // track's position against no length at all.
                        self.status = PlayerStatus {
                            source: url.clone(),
                            duration: duration_hint.unwrap_or(0.0),
                            volume: self.status.volume,
                            ..PlayerStatus::default()
                        };
                    }
                    AudioCmd::Stop => {
                        self.starting = None;
                        // Playback stops: the open session closes the way
                        // the end-of-track path said, else as stopped; the
                        // next tick posts it (play-reporting clause 5).
                        let requested = self.stats.ending.take().unwrap_or(stats::Outcome::Stopped);
                        self.stats_end(requested);
                    }
                    _ => {}
                }
                continue;
            }
            let tab = match effect {
                Effect::Api(ApiCmd::Browse(_)) => Tab::Files,
                Effect::Api(ApiCmd::Library { dest, .. }) => *dest,
                Effect::Api(ApiCmd::Search { .. }) => Tab::Search,
                Effect::Api(ApiCmd::Discover { .. }) => Tab::Discover,
                _ => continue,
            };
            self.pane_for_mut(tab).loading = true;
            // What the room waited for before is behind it.
            if let Some(room) = ASKING_ROOMS.iter().position(|asking| *asking == tab) {
                self.room_asks.lapsed[room] = false;
                self.room_asks.tokens[room] = self.session.token.clone();
            }
        }
    }

    /// Whether we have asked for a track and not yet heard it start.
    pub fn is_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// Whether something the audio thread said is about the track we are on.
    ///
    /// The thread answers about the source it was holding when it spoke, and
    /// on a slow open that can be a track the user has long since moved past.
    /// `status.source` is the name to check against because it is set from
    /// the play we asked for rather than from the answer — so it says what we
    /// are on from the moment we ask, which is exactly the window that a late
    /// reply arrives in.
    fn is_current_source(&self, source: &str) -> bool {
        self.status.source == source
    }

    /// Whether what is on screen is drawn from the audio, and so wants
    /// redrawing far more often than a progress bar does.
    ///
    /// Not while it is standing still. Paused, the picture falls to nothing
    /// within a couple of seconds and every frame after that is identical —
    /// but the loop went on waking thirty times a second to copy the ring
    /// and run a 2048-point transform over silence, for as long as the tab
    /// was left open (finding #51). The visualiser reports when it has
    /// settled, and the wait goes back to the ordinary one until something
    /// sounds again.
    pub fn drawing_audio(&self) -> bool {
        self.fullscreen && self.now_tab() == NowTab::Visualizer && !self.viz.still()
    }

    /// The path the file browser treats as the top.
    ///
    /// A server with one library has nothing above it worth showing: the list
    /// of libraries is that one row, so going up is a step everyone has to
    /// take back. The web UI stops at the library for exactly that reason and
    /// this follows it. Two or more libraries make the list a real choice, so
    /// the top stays where it was.
    fn browser_root(&self) -> &str {
        match self.libraries.as_slice() {
            [only] => only,
            _ => "",
        }
    }

    fn at_browser_root(&self) -> bool {
        self.path.trim_matches('/') == self.browser_root()
    }

    /// Whether anything is further out than the folder Files is in. With none
    /// named, Files is at the list of the libraries, or the server's first
    /// folder is still to come; where neither came, the top is further out.
    fn files_further_out(&self) -> bool {
        let named = !self.path.trim_matches('/').is_empty();
        let none_came = || self.connected && !self.files.loading && !self.files.has_rows();
        !self.at_browser_root() && (named || none_came())
    }

    /// The folder that Back asks for: the one above the folder Files is in.
    /// Where Back asked from there in vain it is that one once more, for the
    /// line may have failed and not the folder; and the one above it after
    /// that, for it can be gone for good: asked for at every press, it let
    /// nobody out. Pressed twice before anything answered, it asked for the
    /// second one last, and that one is asked for again.
    fn folder_above(&self) -> String {
        let last = self.browse_undone.as_ref().filter(|last| last.at == self.path && !last.asked.starts_with(&last.at));
        let from = match last {
            Some(last) if !last.twice => return last.asked.clone(),
            Some(last) => &last.asked,
            None => &self.path,
        };
        let above = from.trim_matches('/').rsplit_once('/').map(|(above, _)| above);
        // The column behind a library is the list of them, whose name is none
        // of theirs: a row of it can be opened after a sign-in that sees one
        // library alone, which is the top from then on.
        let top = if self.files.trail.is_empty() { self.browser_root() } else { "" };
        above.unwrap_or(top).to_string()
    }

    /// Whether Files' back has somewhere to go: a folder below the browse
    /// root — a one-library server's top is its library, where back did
    /// nothing — or a trail column, which back drains even at the root
    /// ([`App::go_back`]). The browse bar draws back only then.
    pub(crate) fn files_has_back(&self) -> bool {
        self.files_further_out() || !self.files.trail.is_empty()
    }

    /// A request that failed answers nothing, so nothing calls `Pane::set` and
    /// nothing would otherwise stop the spinner. A stuck spinner is a worse
    /// lie than an empty list.
    fn clear_pending(&mut self) {
        self.clear_session_waits();
        self.clear_keep_waits();
    }

    /// The same for a 401 that does not end the session: the rooms wait on.
    /// So does Keep a copy, which asks the parent with the token saved for
    /// it, unless that is the one refused.
    fn clear_pending_but_rooms(&mut self, refused: &Option<String>) {
        self.keep_refused(refused);
        let waits = ASKING_ROOMS.map(|tab| self.room_waits(tab));
        self.clear_session_waits();
        for (tab, waits) in ASKING_ROOMS.into_iter().zip(waits) {
            self.pane_for_mut(tab).loading = waits;
        }
    }

    /// Every wait on the browsed server put out.
    fn clear_session_waits(&mut self) {
        for tab in Tab::ALL {
            self.pane_for_mut(tab).loading = false;
        }
        // Not a search's: its failure comes under its own words, so the one
        // still out is still waited for.
        self.search.loading = self.search_phase() == SearchPhase::Out;
        // The Sonic Path tab keeps its own wait, since what it is waiting for
        // is a path rather than a listing — and a wait nothing will answer
        // leaves the tab saying "plotting…" for the rest of the session.
        if self.sonic.pending {
            self.sonic.pending = false;
            self.sonic.fetched = true;
            self.refresh_sonic_rows();
        }
        // And its probe of why the path is off: a ping that failed leaves
        // an "asking the server why…" nothing will answer.
        if self.sonic.probe {
            self.sonic.probe = false;
            self.refresh_sonic_rows();
        }
        // The Discover room's probe and its parts, for the same reason —
        // and its plug-ins' asks.
        self.clear_taste_waits();
        // The Peer recs room's asking flags only: a door ask with no
        // session answers here, never on its own event.
        self.clear_peer_recs_waits();
        // So does the full-screen Discover panel. Its wait is only ever
        // cleared by a matching reply, and `refresh_now_discover` will not
        // re-ask while an entry for this seed exists — so an error left it
        // spinning "looking…" until the track ended.
        if let Some(shown) = self.now_discover.as_mut() {
            if shown.pending {
                shown.pending = false;
                // Not the empty-list wording: "nothing close in your
                // library" is the server's answer, and this is the absence
                // of one. What actually went wrong is in the footer.
                shown.note = Some("that look didn't come back".into());
            }
        }
        // And the Auto-DJ sample. It used to be a modal, and closing the
        // modal dropped the panel and this flag with it; as a tab the panel
        // outlives every request, so one failed sample disabled the row for
        // the rest of the session.
        self.dj_panel.sample_pending = false;
    }

    /// Where the Search tab is: the class menu, one class, or something
    /// opened out of it.
    pub fn search_node(&self) -> &SearchNode {
        self.search_stack.here()
    }

    /// The library view currently on screen.
    pub fn library_node(&self) -> &LibraryNode {
        self.library_stack.here()
    }

    pub fn settings_node(&self) -> &SettingsNode {
        self.settings_stack.here()
    }

    pub fn discover_node(&self) -> &DiscoverNode {
        self.discover_stack.here()
    }

    pub fn sonic_node(&self) -> &SonicNode {
        self.sonic_stack.here()
    }

    /// The tabs this server can actually serve, in order. The numbers on the
    /// header are positions in *this* list, so they stay 1..n with no gaps.
    pub fn tabs(&self) -> Vec<Tab> {
        Tab::ALL.into_iter().filter(|t| t.available(self.capabilities)).collect()
    }

    /// Where the current tab sits among the visible ones.
    pub fn tab_index(&self) -> usize {
        self.tabs().iter().position(|t| *t == self.tab).unwrap_or(0)
    }

    /// The current server as it should be shown. A tunnel session's endpoint
    /// is a loopback port that means nothing to anyone, so it is named by its
    /// identity instead.
    pub fn server_display(&self) -> String {
        // A peer is named, and named through its parent.
        if let Some((parent, _)) = &self.session.peer {
            let name = self
                .servers
                .iter()
                .find(|s| crate::config::same_server(&s.id, &self.session.server_id))
                .map(|s| s.name.clone())
                .unwrap_or_else(|| self.session.server_id.clone());
            return format!("{name} via {}", crate::quickconnect::display_server(parent));
        }
        if crate::quickconnect::is_tunnel_id(&self.session.server_id) {
            return crate::quickconnect::display_server(&self.session.server_id);
        }
        self.session.server.clone()
    }

    fn info(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), kind: MessageKind::Info });
    }

    fn error(&mut self, text: impl Into<String>) {
        self.message = Some(Message { text: text.into(), kind: MessageKind::Error });
    }

    // ── Actions ─────────────────────────────────────────────────────────────

    pub fn handle_action(&mut self, action: Action) -> Vec<Effect> {
        self.own_advance.clear();
        self.rows_in_use();
        let effects = self.act(action);
        self.settle(effects)
    }

    /// A key or a press came: a folder that comes late does not take the
    /// place of the rows on screen.
    pub(crate) fn rows_in_use(&mut self) {
        if let Some(last) = &mut self.browse_undone {
            last.used = true;
        }
    }

    /// What every action's and every event's batch is followed by: the
    /// engine's next track, the shape fetched ahead of it and the
    /// full-screen Discover panel brought in line with what the batch
    /// left, and its waits noted.
    fn settle(&mut self, mut effects: Vec<Effect>) -> Vec<Effect> {
        effects.extend(self.refresh_prepared());
        // Rides the same funnel as the announcement it reads, so a queue
        // edit that changes what comes next also changes which shape is
        // being fetched ahead of it.
        effects.extend(self.prefetch_waveform());
        effects.extend(self.refresh_now_discover());
        self.note_pending(&effects);
        effects
    }

    /// The queue emptied and playback stopped, whatever input mode is up:
    /// the control face's `/queue/clear`, and its `/play` before the one
    /// track goes in (gui/control.rs). A mode owns the keys a user presses,
    /// not what a remote does to the queue — handed the clear, the DJ's
    /// opening question, its genre and sources pickers and its skip-word
    /// field each dropped it, so a remote clear cleared nothing and a
    /// remote play queued its track behind the old rows and started the
    /// first of them. The mode stays up, as it does under any queue change
    /// it did not make. The `C` key still comes through `handle_action`,
    /// so a mode that has the keyboard still takes it.
    pub(crate) fn clear_queue(&mut self) -> Vec<Effect> {
        let effects = self.empty_the_queue();
        self.settle(effects)
    }

    /// The clear itself, for the `C` key's arm (its funnel settles it) and
    /// [`App::clear_queue`].
    fn empty_the_queue(&mut self) -> Vec<Effect> {
        // The checkbox counts a clear that really emptied a queue
        // (auto-dj contract, clause 66).
        let had_rows = !self.queue.items.is_empty();
        self.queue.clear();
        self.now_playing = None;
        self.stall = None;
        self.tunnel_wait = None;
        // A cleared queue is somewhere new: the DJ's lane starts over
        // (auto-dj contract, clauses 10 and 12), the DJ staying armed
        // — and the seed lists start over as at any new queue (clause
        // 12): with Clear pins when the queue is cleared ticked, the
        // pins go, every row in the GUI's Stay close (clause 66,
        // decision 41). A pool the
        // lane let go is asked for again by the new lane's own epoch
        // (decision 43). The last note was about rows that are gone.
        self.new_lane();
        self.seeds_new_queue(had_rows);
        self.message = None;
        vec![Effect::Audio(AudioCmd::Stop)]
    }

    fn act(&mut self, action: Action) -> Vec<Effect> {
        // The connect screen swallows everything except quit — where a
        // shell shows one. A shell without it keeps the queue's transport
        // working while the session is down (see `connect_screen`).
        if !self.connected && self.connect_screen {
            return self.handle_connect_action(action);
        }
        // Panels are modal: they own the arrow keys and the letters they use,
        // so playback shortcuts can't fire while one is up. Auto-DJ is no
        // longer one of them — it is a tab in the full-screen view now — but
        // the genre chooser it opens still is.
        if self.log_view.is_some() {
            return self.handle_log_view_action(action);
        }
        if self.dj_keyword.is_some() {
            return self.handle_dj_keyword_action(action);
        }
        if self.dj_chooser.is_some() {
            return self.handle_dj_chooser_action(action);
        }
        if self.dj_panel.genres.is_some() || self.dj_panel.sources.is_some() {
            return self.handle_genre_action(action);
        }
        if self.sonic_playlist_name.is_some()
            && let Some(effects) = self.handle_playlist_name_action(&action)
        {
            return effects;
        }
        if self.editing_query
            && let Some(effects) = self.handle_query_action(&action)
        {
            return effects;
        }
        // Only the keys that edit the filter are claimed. Up and Down fall
        // through, so the list can be narrowed and walked in one breath.
        if self.filtering
            && let Some(effects) = self.handle_filter_action(&action)
        {
            return effects;
        }

        match action {
            Action::Quit => {
                self.should_quit = true;
                vec![Effect::Audio(AudioCmd::Shutdown), Effect::Api(ApiCmd::Shutdown)]
            }
            Action::ToggleHelp => {
                self.show_help = !self.show_help;
                Vec::new()
            }
            Action::Cancel => {
                // The overlay is drawn over everything, so it is what the
                // user is looking at and the first thing Esc takes away.
                if self.show_help {
                    self.show_help = false;
                    return Vec::new();
                }
                // An armed picker is the loudest thing on screen, so Esc
                // means "stop picking" before it means anything else — and
                // it goes back to whichever panel did the asking, the way
                // answering it does. Sending both to Sonic Path dropped a
                // cancelled Discover pick on a tab it had never been on.
                if let Some(who) = self.capture.take() {
                    self.message = None;
                    return match who {
                        Capture::Sonic(_) => self.open_sonic_tab(),
                        Capture::Discover => self.open_discover_tab(),
                        // The DJ was never switched on; it stays off.
                        Capture::DjSeed => {
                            self.dj_target = None;
                            self.info("Auto DJ stays off");
                            Vec::new()
                        }
                        // The room is the GUI's; it goes back there itself
                        // (discovery-page clause 14).
                        Capture::TasteSeed => Vec::new(),
                        // So is the Seeds sheet (auto-dj clause 65).
                        Capture::Seeds(_) => Vec::new(),
                    };
                }
                // The guaranteed way out of the settings value rows, where
                // the left arrow has been given to adjustment.
                if self.tab == Tab::Settings && *self.settings_node() != SettingsNode::Root {
                    return self.go_back();
                }
                if self.tab == Tab::SonicPath && !self.sonic_stack.wants(&SonicNode::Root) {
                    return self.go_back();
                }
                // Nothing to call off. Esc has meant "the key list" since
                // before it meant anything else, and a listing with nothing
                // open is exactly where people still reach for it.
                self.show_help = true;
                Vec::new()
            }
            Action::CycleFocus if !self.fullscreen => {
                self.queue_column = !self.queue_column;
                self.focus = if self.queue_column { Focus::Queue } else { Focus::Browser };
                Vec::new()
            }
            Action::CycleFocus => {
                self.focus = match self.focus {
                    Focus::Browser => Focus::Queue,
                    Focus::Queue => Focus::Browser,
                };
                Vec::new()
            }
            Action::SelectTab(i) => self.select_tab(i),

            Action::Up => self.move_selection(-1),
            Action::Down => self.move_selection(1),
            Action::PageUp => self.move_selection(-PAGE_STEP),
            Action::PageDown => self.move_selection(PAGE_STEP),
            Action::HalfPageUp => self.move_selection(-PAGE_STEP / 2),
            Action::HalfPageDown => self.move_selection(PAGE_STEP / 2),
            Action::First => {
                // The same ownership rule as `move_selection`: the
                // full-screen view keeps the jump keys while it is up, and
                // on its scrolling tabs First means the top.
                if self.fullscreen {
                    match self.now_tab() {
                        NowTab::Queue => self.queue.select_first(),
                        NowTab::AutoDj => self.dj_panel.row = 0,
                        _ => {
                            self.now_scroll = 0;
                            self.now_offset = 0;
                        }
                    }
                } else {
                    match self.focus {
                        Focus::Browser => self.pane_mut().select_first(),
                        Focus::Queue => self.queue.select_first(),
                    }
                }
                Vec::new()
            }
            Action::Last => {
                if self.fullscreen {
                    // The scrolling tabs have no bottom to know about, so
                    // in the full-screen view Last only means something on
                    // the two that are lists.
                    match self.now_tab() {
                        NowTab::Queue => self.queue.select_last(),
                        NowTab::AutoDj => {
                            self.dj_panel.row = self.dj_panel.rows.len().saturating_sub(1);
                        }
                        _ => {}
                    }
                } else {
                    match self.focus {
                        Focus::Browser => self.pane_mut().select_last(),
                        Focus::Queue => self.queue.select_last(),
                    }
                }
                Vec::new()
            }

            Action::Activate => self.activate(),
            Action::Back => {
                // On a Settings or Sonic Path VALUE row, ← means "less" —
                // the way out is Esc, h on the `..` row, or the row above it.
                if let Some(effects) = self.settings_step(-1) {
                    effects
                } else if let Some(effects) = self.sonic_step(-1) {
                    effects
                } else {
                    self.go_back()
                }
            }
            Action::AddToQueue => self.add_selected_to_queue(),
            Action::AddNext => self.queue_selected_next(false),
            Action::PlayNow => self.queue_selected_next(true),
            Action::MoveQueueUp => self.move_queue_row(-1),
            Action::MoveQueueDown => self.move_queue_row(1),

            Action::PlayPause => self.play_pause(),
            // Auto DJ reads a quick skip off it first (auto-dj clause 23).
            Action::NextTrack => self.next_track(),
            Action::PrevTrack => self.skip_previous(),
            Action::SeekForward => self.seek_by(SEEK_STEP),
            Action::SeekBackward => self.seek_by(-SEEK_STEP),
            Action::SeekForwardFar => self.seek_by(SEEK_STEP_FAR),
            Action::SeekBackwardFar => self.seek_by(-SEEK_STEP_FAR),
            Action::JumpToPlaying => self.jump_to_playing(),
            Action::ToggleNowPlaying => {
                self.fullscreen = !self.fullscreen;
                Vec::new()
            }
            Action::NowTabNext => self.move_now_tab(1),
            Action::NowTabPrev => self.move_now_tab(-1),
            Action::SelectNowTab(index) => {
                // The strip is filtered — Lyrics comes and goes with the
                // track, Discover with the server — so a digit past its end
                // is a key this session does not have. It does nothing here
                // rather than falling through to the browser tabs, which
                // would move a screen nobody can see.
                if let Some(tab) = self.now_tabs().get(index).copied() {
                    self.now_tab = tab;
                    self.now_scroll = 0;
                    self.now_offset = 0;
                }
                Vec::new()
            }
            // Offered to the tab in front; only Auto-DJ has a use for them.
            Action::NowLeft if self.on_dj_tab() => self.adjust_dj_row(-1),
            Action::NowRight if self.on_dj_tab() => self.adjust_dj_row(1),
            Action::NowLeft | Action::NowRight => Vec::new(),
            Action::VolumeUp => self.change_volume(VOLUME_STEP),
            Action::VolumeDown => self.change_volume(-VOLUME_STEP),

            // On the Auto-DJ tab's Keywords row, x takes the last word back.
            Action::RemoveFromQueue if self.on_dj_tab() && self.dj_panel.selected() == DjRow::Keywords => {
                self.dj_remove_last_keyword()
            }
            Action::RemoveFromQueue => self.remove_from_queue(),
            Action::ClearQueue => self.empty_the_queue(),
            Action::ToggleRepeat => {
                self.queue.repeat = self.queue.repeat.next();
                self.info(format!("repeat: {}", self.queue.repeat.label()));
                Vec::new()
            }
            Action::ToggleShuffle => {
                self.queue.shuffle = !self.queue.shuffle;
                self.info(format!(
                    "shuffle: {}",
                    if self.queue.shuffle { "on" } else { "off" }
                ));
                Vec::new()
            }
            Action::ToggleAutoDj => self.toggle_autodj(),
            Action::DjSurprise => self.dj_surprise(),
            Action::DjPick => self.dj_pick_from_library(),
            Action::StartJourney => self.start_journey(),

            Action::StartSearch => {
                self.tab = Tab::Search;
                self.focus = Focus::Browser;
                self.editing_query = true;
                Vec::new()
            }
            // No message: the panel names the mode under the picture, and one
            // set here would still be sitting in the browser's footer long
            // after you left the visualiser.
            Action::CycleViz => {
                self.viz.mode = self.viz.mode.next();
                // The last mode's history describes the last mode.
                self.viz.forget();
                Vec::new()
            }
            // Kept across a mode change and across leaving the view: it is a
            // preference about how you like to read a trace, not a property
            // of the trace.
            Action::ToggleScatter => {
                self.viz.scatter = !self.viz.scatter;
                Vec::new()
            }
            // Reopens on whatever is already typed, so a filter can be
            // widened or backed out of rather than only started again.
            Action::StartFilter => {
                self.focus = Focus::Browser;
                self.filtering = true;
                Vec::new()
            }

            // Text-entry actions outside an editing context.
            Action::Input(_) | Action::Backspace | Action::Submit => Vec::new(),
        }
    }

    /// The filter prompt. Narrowing happens on every keystroke — there is
    /// nothing to submit, only somewhere to stop typing.
    fn handle_filter_action(&mut self, action: &Action) -> Option<Vec<Effect>> {
        let mut text = self.pane().filter.clone();
        match action {
            Action::Input(c) => text.push(*c),
            Action::Backspace => {
                // Backspacing past the start is how you leave without having
                // meant to type anything at all.
                if text.pop().is_none() {
                    self.filtering = false;
                    return Some(Vec::new());
                }
            }
            Action::Cancel => {
                self.filtering = false;
                self.pane_mut().clear_filter();
                return Some(Vec::new());
            }
            // Stop typing, keep what was typed: the narrowed list is the
            // point, and it is no use if it goes when you reach for it.
            Action::Submit => {
                self.filtering = false;
                return Some(Vec::new());
            }
            _ => return None,
        }
        let by_credit = self.tab == Tab::Library && matches!(self.library_stack.here(), LibraryNode::Albums(_));
        let pane = self.pane_mut();
        pane.by_credit = by_credit;
        pane.apply_filter(text);
        Some(Vec::new())
    }

    /// Text entry for the search box. Returns `None` for keys the search box
    /// doesn't claim, so they fall through to the normal bindings.
    fn handle_query_action(&mut self, action: &Action) -> Option<Vec<Effect>> {
        match action {
            Action::Input(c) => {
                self.query.push(*c);
                Some(Vec::new())
            }
            Action::Backspace => {
                self.query.pop();
                Some(Vec::new())
            }
            Action::Cancel => {
                self.end_query_edit();
                Some(Vec::new())
            }
            Action::Submit => {
                let query = search_words(&self.query);
                self.query = query.clone();
                // Nothing to search is no search: an Esc.
                if query.is_empty() {
                    self.end_query_edit();
                    return Some(Vec::new());
                }
                self.editing_query = false;
                // Enter again on a slow server: these words are on their way.
                if self.search_out && self.searched() == Some(query.as_str()) {
                    return Some(Vec::new());
                }
                self.info(t!("act.searching_for", query = query));
                // The box says these words from now on, so the last search's
                // rows, count and hits go with its words, and with the way
                // back among them: left until the reply, they stood under
                // the wrong words, and for good where it never came.
                self.search_hits = None;
                self.search_summary = None;
                self.search.set(Vec::new());
                self.search_stack.reset();
                self.search.trail.clear();
                self.search_submitted = Some(query.clone());
                self.search_out = true;
                Some(vec![Effect::Api(ApiCmd::Search { query, generation: self.session_gen })])
            }
            _ => None,
        }
    }

    /// Where the search last submitted stands, for a shell to word the list
    /// under its box.
    pub fn search_phase(&self) -> SearchPhase {
        if self.search_out {
            SearchPhase::Out
        } else if self.search_hits.is_some() {
            SearchPhase::Landed
        } else if self.search_submitted.is_some() {
            SearchPhase::Failed
        } else {
            SearchPhase::Never
        }
    }

    /// The words last searched, which the rows and the count answer: the
    /// box's own text may be a search still being typed.
    pub fn searched(&self) -> Option<&str> {
        self.search_submitted.as_deref()
    }

    /// Stop typing a search without asking it. The box says the words last
    /// searched again, so at rest it and the rows under it are of one
    /// search; where nothing was searched, what was typed stays.
    pub fn end_query_edit(&mut self) {
        self.editing_query = false;
        if let Some(words) = self.searched() {
            self.query = words.to_string();
        }
    }

    fn select_tab(&mut self, index: usize) -> Vec<Effect> {
        let Some(tab) = self.tabs().get(index).copied() else {
            return Vec::new();
        };
        let already_here = self.tab == tab;
        self.tab = tab;
        self.focus = Focus::Browser;

        // Load a tab's contents the first time it's opened.
        match tab {
            Tab::Library if self.library_stack.unopened() => {
                self.library_stack.enter(LibraryNode::Root);
                self.library.set(library_root_entries(self.session.peer.is_some()));
                Vec::new()
            }
            Tab::Discover => {
                if self.discover_stack.unopened() {
                    self.discover_stack.enter(DiscoverNode::Root);
                }
                if *self.discover_node() == DiscoverNode::Root {
                    self.discover.set(self.discover_root_entries());
                }
                Vec::new()
            }
            Tab::SonicPath => {
                if self.sonic_stack.unopened() {
                    self.sonic_stack.enter(SonicNode::Root);
                }
                // Landing on a pristine tab with something playing: seed the
                // start, the way "Use playing song" would. Only on a panel
                // nobody has touched — clearing an end and stepping away
                // must not have it quietly filled back in, which is what
                // reading "pristine" off the two ends being empty did.
                if self.sonic.view == SonicView::Setup
                    && !self.sonic.touched
                    && self.sonic.start.is_none()
                    && self.sonic.end.is_none()
                    && let Some(track) = self.now_playing.clone()
                {
                    self.sonic.start = Some(track);
                }
                self.refresh_sonic_rows();
                Vec::new()
            }
            Tab::Settings => {
                if self.settings_stack.unopened() {
                    self.settings_stack.enter(SettingsNode::Root);
                }
                // Values may have moved since the tab was last looked at
                // (the config loaded them, this tab edits them), so the
                // rows are rebuilt on every visit — in place, keeping the
                // cursor where it was left.
                self.refresh_settings_rows();
                Vec::new()
            }
            // Pressing the Search tab while already on it means "another
            // one" — there is nowhere else that keystroke could sensibly go,
            // and looking at results with no way back to the box was the
            // dead end. Arriving from elsewhere keeps the results you had.
            Tab::Search
                if already_here || (self.search.entries.is_empty() && self.query.is_empty()) =>
            {
                self.editing_query = true;
                self.query.clear();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Where the pointer last was, so the drawing can light what is under
    /// it. A terminal will not change the mouse cursor for us, so the
    /// affordance has to be on our side of the glass.
    pub fn note_pointer(&mut self, at: ratatui::layout::Position) {
        self.pointer = Some(at);
    }

    /// A click on the progress bar, in seconds from the start. A seek key
    /// pressed while it is in flight builds on where the click aimed.
    pub fn seek_to(&mut self, position: f64) -> Vec<Effect> {
        if self.status.is_idle() || !position.is_finite() {
            return Vec::new();
        }
        let target = position.max(0.0);
        self.seek_goal = Some((target, false));
        vec![Effect::Audio(AudioCmd::Seek(target))]
    }

    fn move_selection(&mut self, delta: isize) -> Vec<Effect> {
        // The full-screen view owns the arrows while it is up, and what they
        // move depends on which of its tabs is showing.
        if self.fullscreen {
            if self.now_tab() == NowTab::Queue {
                return self.move_queue_selection(delta);
            }
            // The Auto-DJ tab is a list of settings, not a wall of text: the
            // arrows walk its rows, the way they do in every other list.
            if self.now_tab() == NowTab::AutoDj {
                let last = self.dj_panel.rows.len().saturating_sub(1);
                let row = (self.dj_panel.row as isize + delta).clamp(0, last as isize);
                self.dj_panel.row = row as usize;
                return Vec::new();
            }
            self.now_scroll = self.now_scroll.saturating_add_signed(delta);
            // Discover is rows to pick from rather than text to scroll, so
            // its cursor stops at the last one instead of walking off the
            // end into nothing.
            if self.now_tab() == NowTab::Discover
                && let Some(shown) = &self.now_discover
            {
                self.now_scroll = self.now_scroll.min(shown.tracks.len().saturating_sub(1));
            }
            return Vec::new();
        }
        match self.focus {
            Focus::Browser => self.pane_mut().move_by(delta),
            Focus::Queue => return self.move_queue_selection(delta),
        }
        Vec::new()
    }

    fn move_queue_selection(&mut self, delta: isize) -> Vec<Effect> {
        if !self.queue.items.is_empty() {
            let last = self.queue.items.len() as isize - 1;
            let current = self.queue.state.selected().unwrap_or(0) as isize;
            self.queue.state.select(Some((current + delta).clamp(0, last) as usize));
        }
        Vec::new()
    }

    fn activate(&mut self) -> Vec<Effect> {
        // In the full-screen view there is no browser on screen to open into,
        // so Enter means the one thing the tab in front of you can mean.
        if self.fullscreen {
            if self.on_dj_tab() {
                return self.activate_dj_row();
            }
            // Enter on a neighbour queues it and starts it.
            if let Some(track) = self.now_discover_selected() {
                let label = track.display_name();
                self.push_queue(track);
                self.info(format!("playing {label}"));
                return self.play_index(self.queue.items.len() - 1);
            }
            if self.now_tab() != NowTab::Queue {
                return Vec::new();
            }
            return match self.queue.state.selected() {
                Some(index) => self.play_index(index),
                None => Vec::new(),
            };
        }

        // An armed picker takes the next track chosen anywhere, exactly as
        // the webapp's does — the browser is where the songs are, so this is
        // where the arming is answered.
        if let Some(who) = self.capture
            && self.focus == Focus::Browser
            && let Some(Entry::Track { track, .. }) = self.pane().selected().cloned()
        {
            return self.answer_capture(who, *track);
        }

        if self.focus == Focus::Queue {
            let Some(index) = self.queue.state.selected() else {
                return Vec::new();
            };
            return self.play_index(index);
        }

        let Some(entry) = self.pane().selected().cloned() else {
            return Vec::new();
        };
        match entry {
            Entry::Parent => self.go_back(),
            Entry::Dir { path, .. } => {
                self.push_trail();
                let left = std::mem::replace(&mut self.path, path.clone());
                self.browse_undo = Some((left, None));
                // The server's first folder is not taken after this: asked
                // for again by a sign-in, it can be on its way still.
                self.opening = false;
                // Empty it, so what shows while the reply is out is this
                // folder's spinner and not the last folder's contents. The
                // trail column beside it has already moved, so leaving the
                // old rows there read as a folder that opened into itself —
                // and on a fast server it flashed past too quickly to be
                // anything but a glitch. Every other tab's drill-in has
                // always cleared; the file browser was the one that didn't.
                self.pane_mut().set(Vec::new());
                vec![Effect::Api(ApiCmd::Browse(path))]
            }
            Entry::Node { node, label } if self.tab == Tab::Search => {
                self.push_trail();
                self.search_stack.enter(SearchNode::Library(node.clone()));
                self.search.set(Vec::new());
                self.info(format!("loading {label}…"));
                vec![self.ask_library(node, Tab::Search)]
            }
            Entry::Node { node, label } => {
                // Out of rows a mood re-ask left standing: Back comes back
                // to them under their own filter.
                self.put_back_moods();
                self.push_trail();
                self.library_stack.enter(node.clone());
                self.library.set(Vec::new());
                self.info(format!("loading {label}…"));
                vec![self.ask_library(node, Tab::Library)]
            }
            Entry::Search { node, label, .. } => {
                self.push_trail();
                self.search_stack.enter(node.clone());
                match node {
                    // Every class is already in hand -- no request.
                    SearchNode::Class(_) | SearchNode::Root => {
                        self.search.set(self.search_class_entries());
                        Vec::new()
                    }
                    SearchNode::Library(node) => {
                        self.search.set(Vec::new());
                        self.info(format!("loading {label}…"));
                        vec![self.ask_library(node, Tab::Search)]
                    }
                }
            }
            // The trail column is pushed inside, not here: two of these rows
            // do not drill anywhere — "Choose a song…" arms the picker, and
            // "What's playing" with nothing playing only complains — and a
            // column pushed for a step that never happened is a duplicate of
            // the one beside it that repeating the gesture keeps stacking.
            Entry::Discover { node, label, .. } => self.open_discover(node, &label),
            Entry::Setting { row, .. } => match row {
                SettingRow::CrossfadeMenu => {
                    self.push_trail();
                    self.settings_stack.enter(SettingsNode::Crossfade);
                    self.settings.set(self.crossfade_setting_entries());
                    Vec::new()
                }
                SettingRow::LogsMenu => {
                    self.push_trail();
                    self.settings_stack.enter(SettingsNode::Logs);
                    self.settings.set(self.logs_setting_entries());
                    Vec::new()
                }
                SettingRow::ViewLog => self.open_log_view(),
                // Enter walks a value the same way → does; ← walks it back.
                SettingRow::BlendLength
                | SettingRow::Gapless
                | SettingRow::BlendSkips
                | SettingRow::PauseFade
                | SettingRow::ResumeQueue
                | SettingRow::LogWrite
                | SettingRow::LogLevel => self.adjust_setting(1),
            },
            Entry::Sonic { row, .. } => self.activate_sonic_row(row),
            Entry::Track { .. } => {
                // Enqueue everything visible and start at the highlighted row —
                // what every other player does on Enter.
                let (tracks, offset) = self.pane().tracks_with_offset();
                if tracks.is_empty() {
                    return Vec::new();
                }
                let items = self.queued_all(tracks);
                self.play_replacing(items, offset)
            }
        }
    }

    /// Remember the listing on screen as a column, on the way into the next
    /// one. Called before the request goes out, so the context is there while
    /// the reply is still coming.
    ///
    /// Every caller replaces the pane straight after, so the rows move into
    /// the column rather than being copied for a pane about to drop them — a
    /// deep copy of every row on every drill, 2-5 ms at 20,000 (performance
    /// audit #112). The pane stands empty, unfiltered, until that `set`.
    fn push_trail(&mut self) {
        let pane = self.pane_mut();
        let left = pane.lift();
        pane.trail.extend(left);
    }

    fn go_back(&mut self) -> Vec<Effect> {
        // Where we are going is already in hand: the trail holds the listing
        // captured on the way in. Restoring it is instant, puts the cursor
        // back on the row you came through, and costs no request at all.
        //
        // Asking the server again left the deeper listing on screen with one
        // fewer column beside it until the reply landed — which reads as the
        // middle column blinking out and then coming back.
        let Some(effects) = self.step_out() else {
            // Nowhere further out — but a trail column here is an orphan
            // (a failed browse from before the undo existed, or any bug
            // that strands one), Back is the only key anyone would reach
            // for, and refusing to pop left it on screen for the rest of
            // the session. Drain it instead.
            if let Some(step) = self.pane_mut().trail.pop() {
                // A server's one library, opened from the list of them and
                // still on its way: that list does not go by its name.
                if self.tab == Tab::Files
                    && let Some((left, _)) = self.browse_undo.take()
                {
                    self.path = left;
                    self.opening = false;
                }
                let pane = self.pane_mut();
                pane.filter.clear();
                pane.unfiltered = None;
                pane.entries = step.entries;
                pane.state.select(Some(step.chosen));
                pane.loading = false;
            }
            return Vec::new();
        };
        let Some(step) = self.pane_mut().trail.pop() else {
            return effects;
        };
        // A "loading…" note is about the view being left, and now that its
        // reply is one we drop rather than apply, nothing else would ever
        // clear it. An error stays: it is about something that already
        // happened, and is still worth reading here.
        if matches!(self.message, Some(Message { kind: MessageKind::Info, .. })) {
            self.message = None;
        }
        let pane = self.pane_mut();
        pane.filter.clear();
        pane.unfiltered = None;
        pane.entries = step.entries;
        pane.state.select(Some(step.chosen));
        pane.loading = false;
        Vec::new()
    }

    /// Files on `folder` from elsewhere: a jump, not a step in. The columns
    /// walked to before are no way back from there: Back asks for the folder
    /// above instead.
    pub(crate) fn jump_to_folder(&mut self, folder: String) -> Vec<Effect> {
        self.tab = Tab::Files;
        self.path = folder.clone();
        self.files.trail.clear();
        self.files.set(Vec::new());
        self.opening = false;
        self.browse_undo = None;
        self.browse_undone = None;
        vec![Effect::Api(ApiCmd::Browse(folder))]
    }

    /// Move the position one level out, returning what the old way of getting
    /// there would have cost. `None` means there was nowhere to go, which is
    /// what stops [`App::go_back`] restoring a column it never left.
    fn step_out(&mut self) -> Option<Vec<Effect>> {
        Some(match self.tab {
            Tab::Files => {
                if !self.files_further_out() {
                    return None;
                }
                let parent = self.folder_above();
                // The server's first folder may still be on its way: taken
                // after this, it undid the press.
                self.opening = false;
                let left = std::mem::replace(&mut self.path, parent.clone());
                // Going out is answered from the trail; if this refresh
                // fails, path and pane still agree on the parent. Nothing
                // to walk back — and an undo left armed here would fire on
                // some later unrelated error and yank the path deeper. With
                // no column behind, the server is asked, and the rows left
                // are kept by for where it has no such folder. Pressed again
                // before it answers, those are the first one's. A folder that
                // never came has none, and is not gone back to, or Back would
                // lead to it again for as long as the one above is gone with
                // it; but to the top there is no other way than from there.
                let undo = self.browse_undo.take();
                if self.files.trail.is_empty() {
                    let rows = self.files.lift();
                    let back = rows.is_some() || self.at_browser_root();
                    self.browse_undo = undo.or_else(|| back.then_some((left, rows)));
                    self.files.set(Vec::new());
                }
                vec![Effect::Api(ApiCmd::Browse(parent))]
            }
            Tab::Search => {
                let Some(node) = self.search_stack.back() else {
                    return None; // already at the class menu
                };
                match node {
                    SearchNode::Root => {
                        self.search.set(self.search_root_entries());
                        Vec::new()
                    }
                    SearchNode::Class(_) => {
                        self.search.set(self.search_class_entries());
                        Vec::new()
                    }
                    SearchNode::Library(node) => {
                        self.search.set(Vec::new());
                        vec![self.ask_library(node, Tab::Search)]
                    }
                }
            }
            Tab::Library => {
                let Some(node) = self.library_stack.back() else {
                    return None; // already at the mode menu
                };
                match node {
                    LibraryNode::Root => {
                        self.library.set(library_root_entries(self.session.peer.is_some()));
                        Vec::new()
                    }
                    node => {
                        self.library.set(Vec::new());
                        vec![self.ask_library(node, Tab::Library)]
                    }
                }
            }
            Tab::Discover => {
                let Some(node) = self.discover_stack.back() else {
                    return None; // already at the question the tab starts on
                };
                match node {
                    DiscoverNode::Root => {
                        // Back at the question. The seed stays as it was —
                        // the menu is about to ask for it again, and the row
                        // it is answered with is what sets it.
                        self.discover.set(self.discover_root_entries());
                        Vec::new()
                    }
                    // An artist's ways in came with the artist list, so
                    // stepping back to it needs nothing from the server.
                    DiscoverNode::Artists => {
                        self.discover.set(self.discover_artist_entries());
                        Vec::new()
                    }
                    node => self.request_discover(node),
                }
            }
            Tab::SonicPath => {
                let Some(_) = self.sonic_stack.back() else {
                    return None; // already at the path itself
                };
                self.refresh_sonic_rows();
                Vec::new()
            }
            Tab::Settings => {
                let Some(node) = self.settings_stack.back() else {
                    return None; // already at the settings menu
                };
                match node {
                    SettingsNode::Root => self.settings.set(self.settings_root_entries()),
                    SettingsNode::Crossfade => {
                        self.settings.set(self.crossfade_setting_entries())
                    }
                    SettingsNode::Logs => self.settings.set(self.logs_setting_entries()),
                }
                Vec::new()
            }
        })
    }

    // ── Settings ────────────────────────────────────────────────────────────

    fn settings_root_entries(&self) -> Vec<Entry> {
        vec![
            Entry::Setting {
                label: "Crossfade".into(),
                detail: format!("{} · how tracks hand over", self.crossfade_summary()),
                row: SettingRow::CrossfadeMenu,
            },
            Entry::Setting {
                label: "Logs".into(),
                detail: format!(
                    "{} · the player explains itself",
                    if self.log_write { self.log_level.label() } else { "off" }
                ),
                row: SettingRow::LogsMenu,
            },
        ]
    }

    /// The state at a glance, for the root row.
    fn crossfade_summary(&self) -> String {
        if self.crossfade > 0.0 {
            format!("{} blend", fmt_blend(self.crossfade))
        } else if self.gapless {
            "gapless".to_string()
        } else {
            "off".to_string()
        }
    }

    fn crossfade_setting_entries(&self) -> Vec<Entry> {
        let blend = if self.crossfade <= 0.0 {
            "off · tracks cut over · → for a blend".to_string()
        } else {
            format!(
                "{} · equal-power, when a track ends on its own · ←→ adjust",
                fmt_blend(self.crossfade)
            )
        };
        let gapless = if self.crossfade > 0.0 {
            format!(
                "{} · crossfade wins while it is on",
                if self.gapless { "on" } else { "off" }
            )
        } else if self.gapless {
            "on · sample-tight boundaries".to_string()
        } else {
            "off · Enter to turn on".to_string()
        };
        let blend_skips = if self.blend_skips {
            "on · a skip crosses in a second".to_string()
        } else {
            "off · a skip is a clean cut".to_string()
        };
        let pause_fade = if self.pause_fade {
            "on · pause and resume ride a short ramp".to_string()
        } else {
            "off · pause lands at once".to_string()
        };
        let resume = if self.resume_queue {
            "on · the queue and your place come back on launch".to_string()
        } else {
            "off · each launch starts with an empty queue".to_string()
        };
        vec![
            Entry::Parent,
            Entry::Setting {
                label: "Blend length".into(),
                detail: blend,
                row: SettingRow::BlendLength,
            },
            Entry::Setting { label: "Gapless".into(), detail: gapless, row: SettingRow::Gapless },
            Entry::Setting {
                label: "Blend skips".into(),
                detail: blend_skips,
                row: SettingRow::BlendSkips,
            },
            Entry::Setting {
                label: "Pause fade".into(),
                detail: pause_fade,
                row: SettingRow::PauseFade,
            },
            Entry::Setting {
                label: "Resume queue".into(),
                detail: resume,
                row: SettingRow::ResumeQueue,
            },
        ]
    }

    fn logs_setting_entries(&self) -> Vec<Entry> {
        let write = if self.log_write {
            match crate::logging::active() {
                Some(path) => format!("on · writing to {}", path.display()),
                None => "on".to_string(),
            }
        } else {
            "off · kept in memory only, nothing on disk · Enter to write".to_string()
        };
        let level = format!(
            "{} · what gets captured, viewed and written · ←→ adjust",
            self.log_level.label()
        );
        let held = crate::logging::captured();
        let view = if held == 0 {
            "nothing captured yet".to_string()
        } else if crate::logging::active().is_some() {
            format!("Enter · {held} lines held, and going to disk")
        } else {
            format!("Enter · {held} lines held in memory")
        };
        vec![
            Entry::Parent,
            Entry::Setting { label: "Write log".into(), detail: write, row: SettingRow::LogWrite },
            Entry::Setting { label: "Log level".into(), detail: level, row: SettingRow::LogLevel },
            Entry::Setting { label: "View log".into(), detail: view, row: SettingRow::ViewLog },
        ]
    }

    /// Rebuild whichever settings view is showing, in place: the values in
    /// the details are live, and [`Pane::set`] would throw the cursor away.
    fn refresh_settings_rows(&mut self) {
        let entries = match self.settings_node() {
            SettingsNode::Root => self.settings_root_entries(),
            SettingsNode::Crossfade => self.crossfade_setting_entries(),
            SettingsNode::Logs => self.logs_setting_entries(),
        };
        let selected = self.settings.state.selected().unwrap_or(0).min(entries.len() - 1);
        self.settings.entries = entries;
        self.settings.state.select(Some(selected));
    }

    /// The ← route into adjustment: Some only when the cursor stands on a
    /// Settings value row, so Back keeps meaning back everywhere else.
    fn settings_step(&mut self, delta: i32) -> Option<Vec<Effect>> {
        if self.tab != Tab::Settings || *self.settings_node() == SettingsNode::Root {
            return None;
        }
        match self.pane().selected() {
            // Value rows adjust; menu rows and action rows (View log) keep
            // Back meaning back.
            Some(Entry::Setting { row, .. })
                if !matches!(
                    row,
                    SettingRow::CrossfadeMenu | SettingRow::LogsMenu | SettingRow::ViewLog
                ) =>
            {
                Some(self.adjust_setting(delta))
            }
            _ => None,
        }
    }

    /// Move the selected value and tell the engine in the same keystroke.
    /// The announcement machinery is refreshed by the handle_action funnel
    /// this returns through, so a blend toggled on withdraws a standing
    /// seam in the same breath (the pending-seam rule).
    fn adjust_setting(&mut self, delta: i32) -> Vec<Effect> {
        let Some(Entry::Setting { row, .. }) = self.pane().selected() else {
            return Vec::new();
        };
        let effect = match row {
            SettingRow::BlendLength => {
                // Snap toward the pressed direction: a hand-written 4.5
                // steps to 5 and 4, never 5.5 forever.
                let snapped = if delta > 0 {
                    self.crossfade.floor() + 1.0
                } else {
                    self.crossfade.ceil() - 1.0
                };
                self.crossfade = snapped.clamp(0.0, 30.0);
                Effect::Audio(AudioCmd::SetCrossfade(self.crossfade))
            }
            SettingRow::Gapless => {
                self.gapless = !self.gapless;
                Effect::Audio(AudioCmd::SetGapless(self.gapless))
            }
            SettingRow::BlendSkips => {
                self.blend_skips = !self.blend_skips;
                Effect::Audio(AudioCmd::SetBlendSkips(self.blend_skips))
            }
            SettingRow::PauseFade => {
                self.pause_fade = !self.pause_fade;
                Effect::Audio(AudioCmd::SetPauseFade(self.pause_fade))
            }
            SettingRow::ResumeQueue => {
                self.resume_queue = !self.resume_queue;
                self.refresh_settings_rows();
                return Vec::new();
            }
            SettingRow::LogWrite => {
                self.log_write = !self.log_write;
                self.log_write_touched = true;
                match crate::logging::set_write(self.log_write) {
                    Some(path) => self.info(format!("logging to {}", path.display())),
                    None if self.log_write => {
                        // Asked to write but no file could be opened.
                        self.log_write = false;
                        self.error("no log file could be opened");
                    }
                    None => {}
                }
                self.refresh_settings_rows();
                return Vec::new();
            }
            SettingRow::LogLevel => {
                self.log_level = self.log_level.step(delta);
                self.log_level_touched = true;
                crate::logging::set_level(self.log_level);
                self.refresh_settings_rows();
                return Vec::new();
            }
            SettingRow::CrossfadeMenu | SettingRow::LogsMenu | SettingRow::ViewLog => {
                return Vec::new();
            }
        };
        self.refresh_settings_rows();
        vec![effect]
    }

    /// The write switch to remember at quit, if the user set it here.
    pub fn chosen_log_write(&self) -> Option<bool> {
        self.log_write_touched.then_some(self.log_write)
    }

    /// The level to remember at quit, if the user set it here. Independent
    /// of the switch: choosing how loud a log would be is not choosing to
    /// keep one.
    pub fn chosen_log_level(&self) -> Option<crate::logging::Level> {
        self.log_level_touched.then_some(self.log_level)
    }

    /// Open the log viewer on the current file, tail-first — or say why not.
    fn open_log_view(&mut self) -> Vec<Effect> {
        let lines = crate::logging::tail(LOG_VIEW_LINES);
        if lines.is_empty() {
            self.info("nothing captured yet");
            return Vec::new();
        }
        self.log_view = Some(LogView {
            source: self.log_source_label(),
            lines,
            scroll: usize::MAX, // clamped to the end at render
            follow: true,
            refreshed: crate::clock::Instant::now(),
        });
        Vec::new()
    }

    /// What the viewer's title says it is showing: the file when one is
    /// being written, and otherwise the honest truth that this session is
    /// only in memory.
    fn log_source_label(&self) -> String {
        match crate::logging::active() {
            Some(path) => path.display().to_string(),
            None => "in memory · not written to disk".to_string(),
        }
    }

    /// The viewer is modal: movement scrolls it, and the ways out are the
    /// ways out of everything else. All other keys are consumed — a stray
    /// `n` while reading must not skip the music.
    fn handle_log_view_action(&mut self, action: Action) -> Vec<Effect> {
        let Some(view) = &mut self.log_view else { return Vec::new() };
        match action {
            Action::Down => {
                view.scroll = view.scroll.saturating_add(1);
                view.follow = false;
            }
            Action::Up => {
                view.scroll = view.scroll.saturating_sub(1);
                view.follow = false;
            }
            Action::PageDown => {
                view.scroll = view.scroll.saturating_add(20);
                view.follow = false;
            }
            Action::PageUp => {
                view.scroll = view.scroll.saturating_sub(20);
                view.follow = false;
            }
            Action::First => {
                view.scroll = 0;
                view.follow = false;
            }
            Action::Last => {
                view.scroll = usize::MAX;
                view.follow = true;
            }
            Action::Quit | Action::Cancel | Action::Back => {
                self.log_view = None;
            }
            _ => {}
        }
        Vec::new()
    }

    /// Re-read the tail while the viewer follows the end, on the render
    /// clock but no more than once a second.
    pub fn refresh_log_view(&mut self) {
        let Some(view) = &mut self.log_view else { return };
        if !view.follow || view.refreshed.elapsed() < std::time::Duration::from_secs(1) {
            return;
        }
        view.lines = crate::logging::tail(LOG_VIEW_LINES);
        view.refreshed = crate::clock::Instant::now();
    }

    // ── Discover ────────────────────────────────────────────────────────────

    /// What to look around from. Static, so opening the tab costs no
    /// request — and it is the step that lets you ask about a track you are
    /// not listening to, which is the one thing the full-screen panel
    /// cannot do.
    fn discover_root_entries(&self) -> Vec<Entry> {
        vec![
            Entry::Discover {
                label: "What's playing".into(),
                detail: self
                    .now_playing
                    .as_ref()
                    .map_or_else(|| "nothing playing".to_string(), Track::display_name),
                node: DiscoverNode::Mode,
            },
            Entry::Discover {
                label: "Choose a song…".into(),
                detail: "the next track you open lands here".into(),
                // Not a node to drill into: it arms the browser, and the
                // node it lands on is chosen when the track is.
                node: DiscoverNode::Root,
            },
        ]
    }

    /// What to look at, once there is something to look around.
    fn discover_mode_entries(&self) -> Vec<Entry> {
        let artist = self
            .discover_seed
            .as_ref()
            .and_then(|t| t.metadata.artist.clone())
            .unwrap_or_default();
        vec![
            Entry::Parent,
            Entry::Discover {
                label: "Similar tracks".into(),
                detail: "in your library".into(),
                node: DiscoverNode::Tracks,
            },
            Entry::Discover {
                label: "Similar artists".into(),
                detail: if artist.is_empty() {
                    "needs an artist tag".into()
                } else {
                    format!("like {artist}")
                },
                node: DiscoverNode::Artists,
            },
        ]
    }

    /// Rows for the artist list already in hand.
    fn discover_artist_entries(&self) -> Vec<Entry> {
        let mut entries = vec![Entry::Parent];
        entries.extend(self.discover_artists.iter().map(|a| {
            let ways = match a.entry_points.len() {
                0 => "no way in".to_string(),
                1 => "1 way in".to_string(),
                n => format!("{n} ways in"),
            };
            let mut detail = format!("{:.2}  {ways}", a.similarity);
            let tags: Vec<&str> = a.genre_tags.iter().take(2).map(|t| tidy_tag(t)).collect();
            if !tags.is_empty() {
                detail.push_str(" · ");
                detail.push_str(&tags.join(", "));
            }
            Entry::Discover {
                label: a.artist.clone(),
                detail,
                node: DiscoverNode::Artist(a.artist.clone()),
            }
        }));
        entries
    }

    /// The chosen artist's doorways, as playable rows.
    fn discover_entry_point_entries(&self, artist: &str) -> Vec<Entry> {
        let mut entries = vec![Entry::Parent];
        if let Some(found) = self.discover_artists.iter().find(|a| a.artist == artist) {
            entries.extend(found.entry_points.iter().map(|track| Entry::Track {
                label: track.display_name(),
                track: Box::new(track.clone()),
            }));
        }
        entries
    }

    fn open_discover(&mut self, node: DiscoverNode, label: &str) -> Vec<Effect> {
        // The "choose a song" row: it is not somewhere to go, it is a way of
        // saying where to look from. The browser answers it.
        if node == DiscoverNode::Root {
            return self.arm_capture(Capture::Discover);
        }
        // An artist's ways in are already here; going in costs nothing.
        if let DiscoverNode::Artist(artist) = &node {
            let entries = self.discover_entry_point_entries(artist);
            self.push_trail();
            self.discover_stack.enter(node);
            self.discover.set(entries);
            self.message = None;
            return Vec::new();
        }
        // "What's playing" resolves to the track that *was* playing when it
        // was chosen: a seed that moved under you would change what the list
        // below it is about while you were reading it.
        if node == DiscoverNode::Mode {
            let Some(playing) = self.now_playing.clone() else {
                self.error("nothing is playing to look around from");
                return Vec::new();
            };
            self.discover_seed = Some(playing);
            self.push_trail();
            self.discover_stack.enter(node);
            self.discover.set(self.discover_mode_entries());
            self.message = None;
            return Vec::new();
        }
        self.push_trail();
        self.discover_stack.enter(node.clone());
        self.discover.set(Vec::new());
        self.info(format!("looking for {}…", label.to_lowercase()));
        self.request_discover(node)
    }

    /// Put the Discover tab back in front, if this server has one.
    ///
    /// It always does when a Discover capture is in play — the row that arms
    /// it only exists on that tab — but the tab list is built from the
    /// server's capabilities, so this asks rather than assumes.
    pub(super) fn open_discover_tab(&mut self) -> Vec<Effect> {
        match self.tabs().iter().position(|tab| *tab == Tab::Discover) {
            Some(index) => self.select_tab(index),
            None => Vec::new(),
        }
    }

    /// A track pointed at rather than played: it becomes what the tab looks
    /// around from, and the tab opens on the two ways of looking.
    pub(super) fn seed_discover(&mut self, seed: Track) -> Vec<Effect> {
        let label = seed.display_name();
        self.discover_seed = Some(seed);
        self.discover_stack.restart();
        self.discover_stack.enter(DiscoverNode::Mode);
        let entries = self.discover_mode_entries();
        let effects = self.open_discover_tab();
        self.discover.set(entries);
        self.info(format!("looking around {label}"));
        effects
    }

    fn request_discover(&mut self, node: DiscoverNode) -> Vec<Effect> {
        let Some(seed) = self.discover_seed.clone() else {
            self.error("pick something to look around from first");
            return Vec::new();
        };
        vec![Effect::Api(ApiCmd::Discover {
            node,
            seed: Box::new(seed),
            dest: DiscoverDest::Browser,
        })]
    }

    /// Whether the full-screen Discover panel is the thing in front of you,
    /// and so owns the arrows and Enter.
    pub(super) fn on_now_discover(&self) -> bool {
        self.fullscreen && self.now_tab() == NowTab::Discover
    }

    /// Keep the full-screen Discover panel pointed at what is playing.
    ///
    /// Rides the dispatch funnel rather than hanging off "the track changed"
    /// and "the tab opened" separately: those are two events with one
    /// answer, and a panel that asks whenever what it holds does not match
    /// what is sounding cannot be left describing the track before this one.
    /// The entry is the guard against asking twice — it exists from the
    /// moment the request goes out.
    fn refresh_now_discover(&mut self) -> Option<Effect> {
        if !self.on_now_discover() {
            return None;
        }
        let seed = self.now_playing.clone()?;
        if self.now_discover.as_ref().is_some_and(|shown| shown.seed == seed.filepath) {
            return None;
        }
        self.now_discover = Some(NowDiscover {
            seed: seed.filepath.clone(),
            tracks: Vec::new(),
            pending: true,
            note: None,
        });
        self.now_scroll = 0;
        self.now_offset = 0;
        Some(Effect::Api(ApiCmd::Discover {
            node: DiscoverNode::Tracks,
            seed: Box::new(seed),
            dest: DiscoverDest::NowPlaying,
        }))
    }

    /// The neighbour under the cursor, when that panel is what is up.
    fn now_discover_selected(&self) -> Option<Track> {
        if !self.on_now_discover() {
            return None;
        }
        let shown = self.now_discover.as_ref()?;
        shown.tracks.get(self.now_scroll).map(|near| near.clone().into_track())
    }

    /// Put the cursor back on the playing track.
    ///
    /// Every other terminal player has this (cmus `i`, ncmpcpp `o`,
    /// musikcube `x`) and for the same reason: browsing takes you a long way
    /// from the music — several tabs and two drill-downs, here — and there
    /// needs to be one key that means "back to where I was listening".
    fn jump_to_playing(&mut self) -> Vec<Effect> {
        let Some(index) = self.queue.current else {
            self.info("nothing is playing");
            return Vec::new();
        };
        // Put the queue on screen before handing it the cursor. Focus alone
        // is not that: with the column hidden it left every later key
        // driving a list nobody could see — and the full-screen view keeps
        // its queue on a tab, where focus means nothing at all.
        if self.fullscreen {
            self.now_tab = NowTab::Queue;
        } else {
            self.queue_column = true;
            self.focus = Focus::Queue;
        }
        self.queue.state.select(Some(index));
        if let Some(track) = self.queue.items.get(index) {
            self.info(format!("playing {}", track.display_name()));
        }
        Vec::new()
    }

    /// Where the file browser should open.
    ///
    /// Where you left off, if that was remembered. Otherwise let the server
    /// choose: with a single library the old answer was a list containing
    /// exactly one row, which everyone had to step through before reaching
    /// any music.
    fn opening_path(&self) -> String {
        if self.path.is_empty() {
            crate::api::BEST_START.to_string()
        } else {
            self.path.clone()
        }
    }

    /// The track under the cursor, wherever the cursor is. Directories and
    /// playlist rows are not tracks and give nothing.
    fn selected_track(&self) -> Option<Track> {
        match self.focus {
            Focus::Browser => match self.pane().selected() {
                Some(Entry::Track { track, .. }) => Some((**track).clone()),
                _ => None,
            },
            Focus::Queue => {
                self.queue.state.selected().and_then(|i| self.queue.items.get(i)).map(|item| item.track.clone())
            }
        }
    }

    fn add_selected_to_queue(&mut self) -> Vec<Effect> {
        // The full-screen Discover panel has a highlighted row of its own,
        // and `a` means there what it means everywhere else. Without this it
        // would reach past the panel to whatever the hidden browser had
        // under its cursor.
        if let Some(track) = self.now_discover_selected() {
            let label = track.display_name();
            let was_empty = self.queue.items.is_empty();
            let queued = self.queued(track);
            self.queue.push(queued);
            self.info(format!("queued {label}"));
            if was_empty && self.status.is_idle() {
                return self.play_index(0);
            }
            return Vec::new();
        }
        if self.focus != Focus::Browser {
            return Vec::new();
        }
        let Some(Entry::Track { track, .. }) = self.pane().selected().cloned() else {
            return Vec::new();
        };
        let label = track.display_name();
        let was_empty = self.queue.items.is_empty();
        let queued = self.queued(*track);
        self.queue.push(queued);
        self.info(format!("queued {label}"));

        // Nothing playing and nothing queued before: start immediately.
        if was_empty && self.status.is_idle() {
            return self.play_index(0);
        }
        Vec::new()
    }

    /// Whether the queue is what the keys act on: its column, or the Queue
    /// tab of the full-screen view, whatever the hidden browser has focused.
    fn on_the_queue(&self) -> bool {
        if self.fullscreen { self.now_tab() == NowTab::Queue } else { self.focus == Focus::Queue }
    }

    fn remove_from_queue(&mut self) -> Vec<Effect> {
        if !self.on_the_queue() {
            return Vec::new();
        }
        let Some(index) = self.queue.state.selected() else {
            return Vec::new();
        };
        self.remove_queue_row(index)
    }

    /// Take row `index` out of the queue — the TUI's `d`, the GUI's hover
    /// verb. The playing row removed stops playback rather than silently
    /// continuing something no longer queued.
    pub(crate) fn remove_queue_row(&mut self, index: usize) -> Vec<Effect> {
        if self.queue.remove(index) {
            self.now_playing = None;
            self.stall = None;
            self.tunnel_wait = None;
            return vec![Effect::Audio(AudioCmd::Stop)];
        }
        Vec::new()
    }

    /// The highlighted queue row trades places with its neighbour
    /// (contract clause 32). The announcement is re-made by the funnel:
    /// what comes next may just have moved.
    fn move_queue_row(&mut self, delta: isize) -> Vec<Effect> {
        if !self.on_the_queue() {
            return Vec::new();
        }
        let Some(from) = self.queue.state.selected() else {
            return Vec::new();
        };
        let to = from as isize + delta;
        if to < 0 || to as usize >= self.queue.items.len() {
            return Vec::new();
        }
        self.queue.move_row(from, to as usize);
        self.queue.state.select(Some(to as usize));
        self.announced = None;
        Vec::new()
    }

    /// The track the queue verbs act on: the full-screen Discover panel's
    /// row when that is in front, else the browser's highlighted track.
    fn selected_playable(&self) -> Option<Track> {
        if let Some(track) = self.now_discover_selected() {
            return Some(track);
        }
        if self.focus != Focus::Browser {
            return None;
        }
        match self.pane().selected() {
            Some(Entry::Track { track, .. }) => Some((**track).clone()),
            _ => None,
        }
    }

    /// Add next, and Play now (contract clause 32): the highlighted track
    /// goes in right after the playing row — at the end when nothing plays
    /// — and either waits its turn or starts at once. Neither starts an
    /// empty queue by itself (clause 33).
    fn queue_selected_next(&mut self, play: bool) -> Vec<Effect> {
        let Some(track) = self.selected_playable() else {
            return Vec::new();
        };
        let label = track.display_name();
        let item = self.queued(track);
        let index = self.queue.insert_next(item);
        // Whatever was announced as next has just been cut in front of.
        self.announced = None;
        if play {
            return self.play_index(index);
        }
        self.info(format!("{label} — next"));
        Vec::new()
    }

    /// One row's media URL, by the same road [`App::play_index`] builds the
    /// one it plays. None only when the URL cannot be built at all, which
    /// play_index would have refused too.
    fn queue_url(&self, item: &Queued) -> Option<String> {
        self.stream_url(item).ok().map(|(url, _)| url)
    }

    /// The session's identity as a queue origin: what the config keys the
    /// server by — its URL, or a tunnel id — never the loopback address.
    pub(crate) fn origin(&self) -> Origin {
        // A peer session's rows are the parent's rows, through the proxy:
        // the origin names the parent and the peer's id on it.
        if let Some((parent, id)) = &self.session.peer {
            return Origin { server: parent.clone(), peer: Some(*id) };
        }
        let server = if self.session.server_id.is_empty() {
            self.session.server.clone()
        } else {
            self.session.server_id.clone()
        };
        Origin { server, peer: None }
    }

    /// Stamp a track with where it came from — the session — on its way
    /// into the queue (contract clause 30).
    pub(crate) fn queued(&self, track: Track) -> Queued {
        Queued { dj: None, origin: self.origin(), track }
    }

    pub(crate) fn queued_all(&self, tracks: Vec<Track>) -> Vec<Queued> {
        let origin = self.origin();
        tracks.into_iter().map(|track| Queued { dj: None, origin: origin.clone(), track }).collect()
    }

    /// Replace the queue with these tracks, stamped as the session's — the
    /// tests' setup. A play that replaces the queue goes through
    /// `play_replacing`, a new queue for the seeds (auto-dj clause 12).
    #[cfg(test)]
    pub(crate) fn replace_queue(&mut self, tracks: Vec<Track>) {
        let tracks = self.queued_all(tracks);
        self.queue.replace(tracks);
    }

    /// A play that replaces the queue — Play, Shuffle, Play from here, a
    /// sonic path's, Discover's (auto-dj decision 27): the rows, then a new
    /// queue for the seeds (clause 12), then the row at `index` starts. No
    /// new lane: a pick already out still lands — after the new rows, so the
    /// new queue's start is settled on the row that started before that
    /// late pick can become it (clause 15).
    fn play_replacing(&mut self, items: Vec<Queued>, index: usize) -> Vec<Effect> {
        let had_rows = !self.queue.items.is_empty();
        self.queue.replace(items);
        self.seeds_new_queue(had_rows);
        let effects = self.play_index(index);
        self.seeds_settle_lane_start();
        effects
    }

    /// Stamp a track with an origin it already has — a queue row's, the
    /// playing track's — on its way back into the queue.
    pub(crate) fn queued_from(&self, origin: &Origin, track: Track) -> Queued {
        Queued { dj: None, origin: origin.clone(), track }
    }

    /// Add next and Play now for a track named outright — the sheet's
    /// verbs (track-actions contract, clause 5): after the playing row, at
    /// the end when nothing plays; waiting its turn or starting at once.
    pub(crate) fn queue_track_next(&mut self, origin: &Origin, track: Track, play: bool) -> Vec<Effect> {
        let label = track.display_name();
        let item = self.queued_from(origin, track);
        let index = self.queue.insert_next(item);
        self.announced = None;
        if play {
            return self.play_index(index);
        }
        self.info(format!("{label} — next"));
        Vec::new()
    }

    /// Add to end for a track named outright (clause 6): appends, and an
    /// empty, idle queue starts on it.
    pub(crate) fn queue_track_end(&mut self, origin: &Origin, track: Track) -> Vec<Effect> {
        let label = track.display_name();
        let was_empty = self.queue.items.is_empty();
        let item = self.queued_from(origin, track);
        self.queue.push(item);
        self.info(format!("queued {label}"));
        if was_empty && self.status.is_idle() {
            return self.play_index(0);
        }
        Vec::new()
    }

    /// A grip drag crossing a row (clause 18): the row moves, the cursor
    /// follows it, and what was announced as next is re-made.
    pub(crate) fn drag_queue_row(&mut self, from: usize, to: usize) {
        self.queue.move_row(from, to);
        self.queue.state.select(Some(to));
        self.announced = None;
    }

    /// Append one track, stamped as the session's.
    pub(crate) fn push_queue(&mut self, track: Track) {
        let track = self.queued(track);
        self.queue.push(track);
    }

    /// The identity whose tunnel carries this session's bytes: the session's
    /// own server, or a peer's parent.
    pub(crate) fn session_transport(&self) -> &str {
        match &self.session.peer {
            // A peer reached over a tunnel of its own carries its own bytes.
            Some(_) if self.session_is_direct() => &self.session.server_id,
            Some((parent, _)) => parent,
            None => &self.session.server_id,
        }
    }

    /// A peer session whose requests go to the peer's own tunnel rather
    /// than through the parent's proxies (contract clause 27).
    pub(crate) fn session_is_direct(&self) -> bool {
        self.session.peer.is_some()
            && self
                .tunnel_at(&self.session.server)
                .is_some_and(|(id, _)| crate::config::same_server(id, &self.session.server_id))
    }

    /// The ticket in hand for a peer, by its identity.
    pub(crate) fn direct_ticket(&self, peer_id: &str) -> Option<&crate::api::types::DirectTicket> {
        self.direct.get(peer_id).and_then(|state| state.ticket.as_ref())
    }

    /// The peers the session and the queue reference — (identity, parent,
    /// row id on the parent), each once.
    fn peer_targets(&self) -> Vec<(String, String, i64)> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        let mut add = |parent: &str, id: i64| {
            let pid = crate::config::peer_identity(parent, id);
            if seen.insert(pid.clone()) {
                out.push((pid, parent.to_string(), id));
            }
        };
        if let Some((parent, id)) = &self.session.peer {
            add(parent, *id);
        }
        for (server, peer) in self.queue_origins() {
            if let Some(id) = peer {
                add(server, id);
            }
        }
        out
    }

    /// The queue's origins, each once, in the order the rows first name
    /// them. A queue comes in long runs from one server, and everything a
    /// row's origin asks of a pass — its tunnel, its peer's ticket — is
    /// the same for every row of the run: asked per row, that was a string
    /// cloned or formatted per queued track on every loop pass
    /// (performance audit #108).
    fn queue_origins(&self) -> Vec<(&str, Option<i64>)> {
        let mut origins: Vec<(&str, Option<i64>)> = Vec::new();
        let mut last: Option<&Origin> = None;
        for item in &self.queue.items {
            if last == Some(&item.origin) {
                continue;
            }
            last = Some(&item.origin);
            let origin = (item.origin.server.as_str(), item.origin.peer);
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
        origins
    }

    /// Whether a peer's own tunnel is worth dialling: its parent offers
    /// direct access, nobody declined this session, and a ticket the peer
    /// has not refused is in hand.
    fn direct_ready(&self, peer_id: &str, parent: &str) -> bool {
        if !self.direct_offered.contains(parent) {
            return false;
        }
        self.direct.get(peer_id).is_some_and(|state| {
            !state.denied
                && state.ticket.as_ref().is_some_and(|t| state.refused.as_deref() != Some(t.ticket.as_str()))
        })
    }

    /// Whether a peer's ticket needs asking for: none, refused, expired, or
    /// stale (contract clause 27).
    fn ticket_due(&self, peer_id: &str, parent: &str, now_wall: std::time::SystemTime) -> bool {
        if !self.direct_offered.contains(parent) {
            return false;
        }
        match self.direct.get(peer_id) {
            None => true,
            Some(state) if state.denied => false,
            Some(state) => match &state.ticket {
                None => true,
                Some(ticket) => {
                    state.refused.as_deref() == Some(ticket.ticket.as_str()) || ticket_stale(ticket, now_wall)
                }
            },
        }
    }

    /// The tunnel serving at `base`, if one is — how a loopback address is
    /// mapped back to the identity it belongs to, and the token requests
    /// there carry.
    pub(crate) fn tunnel_at(&self, base: &str) -> Option<(&str, &str)> {
        self.tunnels.iter().find_map(|(id, state)| match state {
            TunnelState::Up { local_url, local_token, .. }
                if crate::config::same_server(local_url, base) =>
            {
                Some((id.as_str(), local_token.as_str()))
            }
            _ => None,
        })
    }

    /// Whether the session's own reads go to a peer's own tunnel: a direct
    /// session ([`App::session_is_direct`]), and one whose tunnel was let go
    /// while its move to the parent's proxies is still out. A 401 from there
    /// is a guest token's, which the parent renews: no sign-in belongs at
    /// it, where a password would go to another operator's server (contract
    /// clause 27).
    pub(crate) fn session_on_peer_bridge(&self) -> bool {
        self.peer_bridges.values().any(|url| crate::config::same_server(url, &self.session.server))
    }

    /// The loopback token the session's own requests carry, when its
    /// address is its tunnel's bridge. A port let go may be another tunnel's
    /// before the session has moved off it: with that one's token, a guest's
    /// was sent on to a server it is not for.
    pub(crate) fn session_local_token(&self) -> Option<String> {
        let (id, token) = self.tunnel_at(&self.session.server)?;
        crate::config::same_server(id, self.session_transport()).then(|| token.to_string())
    }

    /// What to call a server identity: the book's name, else the identity
    /// as it should be shown.
    pub(crate) fn server_name_of(&self, id: &str) -> String {
        self.servers
            .iter()
            .find(|s| crate::config::same_server(&s.id, id))
            .map(|s| s.name.clone())
            .unwrap_or_else(|| crate::quickconnect::display_server(id))
    }

    /// Whether a row is the session's own — same server, same peer or none.
    pub(crate) fn is_session_origin(&self, origin: &Origin) -> bool {
        let mine = self.origin();
        !mine.server.is_empty()
            && crate::config::same_server(&origin.server, &mine.server)
            && origin.peer == mine.peer
    }

    /// How to reach a queued track's server right now (contract clause 30):
    /// the session answers for its own server; a saved standard server
    /// answers from the book; a tunnel server through its bridge while the
    /// worker holds one open (contract clause 38) — a row on a tunnel that
    /// is closed or still dialling cannot be asked for yet.
    pub(crate) fn reach(&self, origin: &Origin) -> Result<Reach, String> {
        // The session's own rows: whatever it is, it is reached already. A
        // peer session over the peer's own tunnel serves plain `/media`
        // with the guest token (contract clause 27).
        if self.is_session_origin(origin) {
            let direct = self.session_is_direct();
            return Ok(Reach {
                base: self.session.server.clone(),
                token: self.session.token.clone(),
                self_signed: if direct { false } else { self.session.self_signed },
                peer: if direct { None } else { origin.peer },
                local_token: self.session_local_token(),
                compressed_art: origin.peer.is_some(),
            });
        }
        if let Some(id) = origin.peer {
            // A peer with a tunnel of its own serves its bytes itself, with
            // the guest token in the ordinary slot (contract clause 27)…
            let pid = crate::config::peer_identity(&origin.server, id);
            if let Some(TunnelState::Up { local_url, local_token, .. }) = self.tunnels.get(&pid)
                && let Some(ticket) = self.direct_ticket(&pid)
            {
                return Ok(Reach {
                    base: local_url.clone(),
                    token: Some(ticket.guest_token.clone()),
                    self_signed: false,
                    peer: None,
                    local_token: Some(local_token.clone()),
                    compressed_art: true,
                });
            }
            // …and rides its parent's proxies otherwise, however the parent
            // is reached.
            let parent = self.reach(&Origin { server: origin.server.clone(), peer: None })?;
            return Ok(Reach { peer: Some(id), compressed_art: true, ..parent });
        }
        let shown = crate::quickconnect::display_server(&origin.server);
        let known = self
            .servers
            .iter()
            .find(|s| s.peer.is_none() && crate::config::same_server(&s.id, &origin.server));
        if crate::quickconnect::is_tunnel_id(&origin.server) {
            return match self.tunnels.get(&origin.server) {
                Some(TunnelState::Up { local_url, local_token, .. }) => Ok(Reach {
                    base: local_url.clone(),
                    token: known.and_then(|s| s.token.clone()),
                    // Plain http on loopback: TLS trust never comes up.
                    self_signed: false,
                    peer: None,
                    local_token: Some(local_token.clone()),
                    compressed_art: false,
                }),
                Some(TunnelState::Dialling) => {
                    Err(format!("{shown} is still connecting — its tunnel is being dialled"))
                }
                _ => Err(format!("{shown} is not connected — its tunnel is closed")),
            };
        }
        let Some(known) = known else {
            return Err(format!("{shown} is no longer a saved server"));
        };
        Ok(Reach {
            base: known.id.clone(),
            token: known.token.clone(),
            self_signed: known.self_signed,
            peer: None,
            local_token: None,
            compressed_art: false,
        })
    }

    /// A queued track's stream URL, built from its own server, with how
    /// that server was reached (contract clause 30). A peer's bytes come
    /// through the parent's stream proxy (clause 27).
    pub(crate) fn stream_url(&self, item: &Queued) -> Result<(String, Reach), String> {
        let reach = self.reach(&item.origin)?;
        let url = match reach.peer {
            Some(peer) => urls::peer_media_url(&reach.base, peer, &item.filepath, reach.token.as_deref())?,
            None => urls::media_url(&reach.base, &item.filepath, reach.token.as_deref())?,
        };
        // A bridge answers only requests that carry its loopback token.
        let url = urls::with_local_token(url, reach.local_token.as_deref());
        Ok((url, reach))
    }

    /// A removed server takes its queued tracks with it, silently (contract
    /// clause 35): the playing row keeps playing where it survives; else
    /// playback lands on the next survivor — playing when something was —
    /// and a queue that belonged wholly to the server ends as a Clear would.
    pub(crate) fn drop_server_items(&mut self, server: &str) -> Vec<Effect> {
        // Its DJ goes with it (auto-dj contract, clause 10), and its seed
        // rows and its peers', pinned or not (clause 66).
        let mut effects = self.dj_server_removed(server);
        self.seeds.drop_where(|key| crate::config::same_server(&key.server, server));
        let sweep = queue_without(&self.queue.items, server, self.queue.current);
        effects.extend(self.apply_sweep(sweep));
        effects
    }

    /// A forgotten peer takes its queued rows with it (contract clause
    /// 23), by the same rule as a removed server.
    pub(crate) fn drop_peer_items(&mut self, parent: &str, id: i64) -> Vec<Effect> {
        let mut effects = self.dj_server_removed(&crate::config::peer_identity(parent, id));
        self.seeds.drop_where(|key| crate::config::same_server(&key.server, parent) && key.peer == Some(id));
        let sweep = queue_without_by(
            &self.queue.items,
            |origin| crate::config::same_server(&origin.server, parent) && origin.peer == Some(id),
            self.queue.current,
        );
        effects.extend(self.apply_sweep(sweep));
        effects
    }

    fn apply_sweep(&mut self, sweep: Option<Sweep>) -> Vec<Effect> {
        let Some(sweep) = sweep else {
            return Vec::new();
        };
        let was_playing = self.status.playing && !self.status.paused;
        let was_on = !self.status.is_idle();
        // Rows shifted under the announcement; the refresh at the end
        // re-announces from wherever playback lands.
        self.announced = None;
        self.queue.items = sweep.keep;
        self.queue.touch();
        if self.queue.items.is_empty() {
            self.queue.clear();
            self.now_playing = None;
            self.failures = 0;
            // A removal that empties the queue is a new Auto DJ lane (auto-dj
            // contract, clauses 10–11), whichever server the DJ is on: a
            // pick out or owed is dropped rather than fill the emptied
            // queue, and the DJ's unpinned More like rows go (every row
            // stays in the GUI's Stay close, decision 41). The box is a
            // user's new queue's — a
            // clear or a play that replaces the queue — never a removal's
            // (decision 27). A removal of the DJ's own server has started
            // one already; another only moves the epoch on.
            self.new_lane();
            let mut effects = vec![Effect::Audio(AudioCmd::Stop)];
            effects.extend(self.refresh_prepared());
            return effects;
        }
        let mut effects = match (sweep.current_survives, sweep.index) {
            (true, Some(index)) => {
                self.queue.current = Some(index);
                self.queue.state.select(Some(index));
                Vec::new()
            }
            (false, Some(index)) if was_playing => self.play_index(index),
            (false, Some(index)) => {
                self.now_playing = None;
                self.queue.current = None;
                self.queue.state.select(Some(index));
                if was_on { vec![Effect::Audio(AudioCmd::Stop)] } else { Vec::new() }
            }
            _ => Vec::new(),
        };
        effects.extend(self.refresh_prepared());
        effects
    }

    /// What to write down for next time (contract clause 39): every row,
    /// the playing one and the seconds into it — or the spot a restore is
    /// still holding, so a checkpoint before anything plays cannot write
    /// track 1 / 0:00 over the real place. `None` for an empty queue. Owned,
    /// for the tests; the saver writes [`App::queue_snapshot_ref`].
    #[cfg(test)]
    pub fn queue_snapshot(&self) -> Option<QueueSnapshot> {
        let snapshot = self.queue_snapshot_ref(None)?;
        Some(QueueSnapshot {
            version: snapshot.version,
            stamp: snapshot.stamp,
            index: snapshot.index,
            position: snapshot.position,
            shuffle: snapshot.shuffle,
            repeat: snapshot.repeat.to_string(),
            items: snapshot.items.to_vec(),
            retired: snapshot.retired.to_vec(),
        })
    }

    /// [`App::queue_snapshot`] as the saver writes it: borrowed, and
    /// carrying the write's `stamp` (performance audit #106).
    pub fn queue_snapshot_ref(&self, stamp: Option<u64>) -> Option<QueueSnapshotRef<'_>> {
        if self.queue.items.is_empty() {
            return None;
        }
        let (index, position) = self.queue_spot();
        Some(QueueSnapshotRef {
            version: QUEUE_SNAPSHOT_VERSION,
            stamp,
            index,
            position,
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat.label(),
            items: &self.queue.items,
            retired: &self.queue.retired,
        })
    }

    /// The playing row and the seconds into it, as a snapshot writes them —
    /// or the spot a restore is still holding (clause 40).
    pub fn queue_spot(&self) -> (Option<usize>, f64) {
        match (self.resume_spot, self.queue.current) {
            // The held spot rides the row the queue keeps current — edits
            // before the first play re-index the rows under the spot.
            (Some((_, position)), _) if self.status.is_idle() => (self.queue.current, position),
            (_, Some(current)) => {
                let position = if self.status.is_idle() { 0.0 } else { self.status.position };
                (Some(current), position)
            }
            (_, None) => (None, 0.0),
        }
    }

    /// Bring a saved queue back (contract clause 40): rows whose server is
    /// no longer known are dropped, the playing row keeps its place when it
    /// survives (else the index is clamped), a position at the end restarts
    /// the track, and nothing plays — the spot waits for the first play.
    /// With the DJ armed, only the last [`DJ_PLAYED_KEPT`] of its played
    /// rows come back. Returns whether anything came back.
    pub fn restore_queue(&mut self, snapshot: QueueSnapshot) -> bool {
        if snapshot.version != QUEUE_SNAPSHOT_VERSION {
            return false;
        }
        let live = self.origin();
        let known = |origin: &Origin| {
            origin.server == live.server
                || self.servers.iter().any(|s| crate::config::same_server(&s.id, &origin.server))
        };
        // The DJ appends every pick, so a queue it works grows as it plays
        // (performance audit #106). Played straight through — no shuffle,
        // no wrap — the rows before the saved one are behind it for good:
        // the oldest of the DJ's are let go, their paths kept so it does
        // not pick them again. What the user queued always comes back.
        let straight = !snapshot.shuffle && Repeat::from_label(&snapshot.repeat) != Repeat::All;
        let played = match snapshot.index {
            Some(at) if straight && self.dj_armed() => snapshot.items[..at.min(snapshot.items.len())]
                .iter()
                .filter(|item| item.dj.is_some() && known(&item.origin))
                .count(),
            _ => 0,
        };
        let mut let_go = played.saturating_sub(DJ_PLAYED_KEPT);
        let mut retired = snapshot.retired;
        let mut kept = Vec::with_capacity(snapshot.items.len() - let_go);
        let mut index = None;
        for (i, item) in snapshot.items.into_iter().enumerate() {
            // The saved row's place among the rows kept: its own, or when
            // its server is gone, the row after it — counted past the rows
            // dropped or let go before it, not from the saved index.
            if snapshot.index == Some(i) {
                index = Some(kept.len());
            }
            if !known(&item.origin) {
                continue;
            }
            if let_go > 0 && item.dj.is_some() && snapshot.index.is_some_and(|at| i < at) {
                let_go -= 1;
                retired.push(item.track.filepath);
                continue;
            }
            kept.push(item);
        }
        if kept.is_empty() {
            return false;
        }
        // An index past the rows (clause 40's clamp) lands on the last.
        let index = snapshot.index.map(|_| index.unwrap_or(kept.len()).min(kept.len() - 1));
        retired.drain(..retired.len().saturating_sub(DJ_RETIRED_CAP));
        self.queue.replace(kept);
        self.queue.retired = retired;
        self.queue.shuffle = snapshot.shuffle;
        self.queue.repeat = Repeat::from_label(&snapshot.repeat);
        if let Some(index) = index {
            let duration = self.queue.items[index].metadata.duration;
            self.queue.current = Some(index);
            self.queue.state.select(Some(index));
            self.now_playing = Some(self.queue.items[index].track.clone());
            self.resume_spot = Some((index, clamp_resume_position(snapshot.position, duration)));
            self.resume_track = Some(self.queue.items[index].filepath.clone());
        }
        true
    }

    /// A queued track that cannot even be asked for — its server is gone
    /// from the list, its tunnel is closed. It walks on exactly as a track
    /// the engine refused would (contract clause 37).
    fn unplayable(&mut self, index: usize, why: String) -> Vec<Effect> {
        // A walk, not a recursion: a restored queue can hold hundreds of
        // rows from a server that is gone, and re-entering `play_index`
        // once per row overflowed the stack (the review's 450 rows on a
        // Windows main thread). Each row that cannot be named is counted
        // and passed here; the first that can be is played once.
        let (mut index, mut why) = (index, why);
        loop {
            let next = match self.unplayable_step(index, why) {
                Ok(next) => next,
                Err(effects) => return effects,
            };
            let Some(item) = self.queue.items.get(next).cloned() else { return Vec::new() };
            match self.stream_url(&item) {
                Ok(_) => return self.play_index(next),
                Err(_) if self.tunnel_pending_for(&item.origin) => return self.hold_for_tunnel(next, &item),
                Err(e) => {
                    index = next;
                    why = e;
                }
            }
        }
    }

    /// One row of the failure walk: the row is current and named, the
    /// failure counted and said (contract clause 37), and the answer is
    /// the row to try next — or the Stop that ends the walk once every
    /// row has failed, or the queue has.
    fn unplayable_step(&mut self, index: usize, why: String) -> Result<usize, Vec<Effect>> {
        self.queue.start(index);
        self.now_playing = self.queue.items.get(index).map(|item| item.track.clone());
        self.starting = None;
        self.tunnel_wait = None;
        let what = self
            .now_playing
            .as_ref()
            .map(Track::display_name)
            .unwrap_or_else(|| "that track".to_string());
        self.retries = 0;
        self.failures += 1;
        // A queue where nothing plays must not be walked forever — with
        // repeat on, skipping would go round and round.
        if self.failures >= self.queue.items.len().max(1) {
            self.failures = 0;
            self.now_playing = None;
            self.queue.current = None;
            self.error(t!("play.unplayable_all"));
            return Err(vec![Effect::Audio(AudioCmd::Stop)]);
        }
        self.error(t!("play.skipping_why", what = what, why = why));
        // Manual, so repeat-one doesn't sit on the broken track.
        match self.queue.next_index(true) {
            Some(next) => Ok(next),
            None => {
                self.now_playing = None;
                self.queue.current = None;
                self.failures = 0;
                Err(vec![Effect::Audio(AudioCmd::Stop)])
            }
        }
    }

    /// Park on row `index` until its tunnel is up (contract clause 37's
    /// tunnel step): the row is current and named, nothing plays, and
    /// `TunnelUp` for that tunnel starts it — at the restored spot when the
    /// row is holding one. The reconcile keeps dialling meanwhile.
    fn hold_for_tunnel(&mut self, index: usize, item: &Queued) -> Vec<Effect> {
        self.queue.start(index);
        self.now_playing = Some(item.track.clone());
        self.starting = None;
        self.stall = None;
        self.probing = None;
        self.announced = None;
        let id = item.origin.server.clone();
        self.info(t!("conn.parked", server = crate::quickconnect::display_server(&id)));
        self.tunnel_wait = Some(TunnelWait { index, id });
        // Whatever was on goes quiet until the tunnel answers.
        vec![Effect::Audio(AudioCmd::Stop)]
    }

    /// Play row `index`, seeking to the restored position when the row is
    /// the spot a restore is holding (contract clause 40) — a seek right
    /// behind the play, which the engine answers once the source is open.
    /// The spot is spent by the play itself, so a row parked for its tunnel
    /// keeps it for when the tunnel comes up.
    pub(crate) fn play_row_resuming(&mut self, index: usize) -> Vec<Effect> {
        // The spot belongs to the restored TRACK, wherever queue edits have
        // moved it since: the seek applies only where that track stands.
        let spot = self.resume_spot.filter(|_| {
            let row = self.queue.items.get(index).map(|item| item.filepath.as_str());
            self.resume_track.as_deref().is_none_or(|track| row == Some(track))
        });
        let mut effects = self.play_index(index);
        if let Some((_, position)) = spot
            && position > 0.0
            && effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. })))
        {
            effects.push(Effect::Audio(AudioCmd::Seek(position)));
        }
        effects
    }

    /// One source would not play (contract clause 37). A failure that reads
    /// as the network's asks the row's server whether it answers at all
    /// before deciding; the file's own fault skips at once. Shared by the
    /// engine's refusal and a URL that could not be built.
    fn playback_failed(&mut self, error: String) -> Vec<Effect> {
        // A direct peer's wall stopped honouring the guest token: renew it
        // through the parent and try the row again, the proxy being the
        // fallback (contract clause 27). The row waits on the peer's own
        // tunnel identity, which the renewal's outcome resolves.
        if (error.contains("401") || error.contains("403"))
            && let Some(index) = self.queue.current
            && let Some(item) = self.queue.items.get(index)
            && let Some(id) = item.origin.peer
        {
            let pid = crate::config::peer_identity(&item.origin.server, id);
            if matches!(self.tunnels.get(&pid), Some(TunnelState::Up { .. }))
                && let Some(state) = self.direct.get_mut(&pid)
                && let Some(ticket) = &state.ticket
            {
                state.refused = Some(ticket.ticket.clone());
                state.last_ask = None;
                let what = self.server_name_of(&pid);
                self.tunnel_wait = Some(TunnelWait { index, id: pid });
                self.info(t!("conn.renewing", server = what));
                return vec![Effect::Audio(AudioCmd::Stop)];
            }
        }
        if transient_failure(&error)
            && let Some(index) = self.queue.current
            && let Some(item) = self.queue.items.get(index)
            && let Ok(reach) = self.reach(&item.origin)
        {
            self.probing = Some(index);
            return vec![Effect::Api(ApiCmd::Probe {
                server: item.origin.server.clone(),
                base: reach.base,
                self_signed: reach.self_signed,
                local_token: reach.local_token,
            })];
        }
        self.skip_failed(Some(&error))
    }

    /// Walk past the row that would not play: say so — the record's words,
    /// with the track named and the reason kept — count it, and carry on;
    /// or stop once every row has failed in turn.
    fn skip_failed(&mut self, reason: Option<&str>) -> Vec<Effect> {
        let what = self
            .now_playing
            .as_ref()
            .map(Track::display_name)
            .unwrap_or_else(|| "that track".to_string());
        self.retries = 0;
        self.failures += 1;
        // A queue where nothing plays must not be walked forever —
        // with repeat on, skipping would go round and round.
        if self.failures >= self.queue.items.len().max(1) {
            self.failures = 0;
            self.now_playing = None;
            self.queue.current = None;
            self.error(t!("play.unplayable_all"));
            return vec![Effect::Audio(AudioCmd::Stop)];
        }
        match reason {
            Some(reason) => self.error(t!("play.skipping_why", what = what, why = reason)),
            None => self.error(t!("play.skipping", what = what)),
        }
        // Manual, so repeat-one doesn't sit on the broken track.
        self.skip(true)
    }

    /// The probe answered (contract clause 37). A server that answers means
    /// the row's own open failed: try it again, a bounded number of times,
    /// then skip it. One that does not answer holds the row: playback stays
    /// on it, paused, until the server is back.
    fn probe_answered(&mut self, server: &str, reachable: bool) -> Vec<Effect> {
        if let Some(stall) = self.stall.as_ref().filter(|s| s.server == server) {
            if !reachable {
                return Vec::new();
            }
            let index = stall.index;
            self.stall = None;
            self.retries = 0;
            self.info(t!("conn.back_online"));
            return self.play_index(index);
        }
        let Some(index) = self.probing.take() else {
            return Vec::new();
        };
        if self.queue.current != Some(index) {
            return Vec::new(); // the user moved on while the probe was out
        }
        if reachable {
            if self.retries < MAX_RETRIES {
                self.retries += 1;
                return self.play_index(index);
            }
            return self.skip_failed(None);
        }
        self.stall = Some(Stall {
            index,
            server: server.to_string(),
            asked: crate::clock::Instant::now(),
        });
        self.error(t!("conn.lost"));
        vec![Effect::Audio(AudioCmd::Stop)]
    }

    /// Once per loop iteration: a held row's server is asked again on a
    /// cadence (contract clause 37).
    pub fn tick(&mut self) -> Vec<Effect> {
        self.tick_at(crate::clock::Instant::now())
    }

    pub fn tick_at(&mut self, now: crate::clock::Instant) -> Vec<Effect> {
        let mut effects = self.reconcile_direct(now);
        effects.extend(self.reconcile_tunnels(now));
        // Behind the two that ask for a renewal: what neither did is not
        // coming.
        self.end_waits_for_no_renewal();
        effects.extend(self.probe_stall(now));
        effects.extend(self.stats_flush_due(now));
        // The Discover room's copies, polled while one is live and shown
        // (discovery-page clause 112).
        effects.extend(self.keep_tick(now));
        // The Peer recs room's cadences and its preview's pacing.
        effects.extend(self.peer_recs_tick(now));
        // A Less like row past its life goes between frames, so the Seeds
        // sheet never shows one (auto-dj clause 23).
        self.seeds.prune(now);
        effects
    }

    /// Once a tick: every referenced peer whose parent offers direct access
    /// is asked for a ticket when it holds none, a stale one, or the one
    /// the peer refused — spaced by the record's gaps — and never again
    /// once the parent declined (contract clause 27).
    pub(crate) fn reconcile_direct(&mut self, now: crate::clock::Instant) -> Vec<Effect> {
        // No parent offers it: nothing to ask, whoever is referenced.
        if self.direct_offered.is_empty() {
            return Vec::new();
        }
        let now_wall = std::time::SystemTime::now();
        let mut asks = Vec::new();
        for (pid, parent, id) in self.peer_targets() {
            if !self.direct_offered.contains(&parent) {
                continue;
            }
            let state = self.direct.get(&pid).cloned().unwrap_or_default();
            if state.denied || state.asking {
                continue;
            }
            let refused = state.refused.is_some()
                && state.refused == state.ticket.as_ref().map(|t| t.ticket.clone());
            let expired = state.ticket.as_ref().and_then(|t| t.expires_at).is_some_and(|e| now_wall >= e);
            let stale = state.ticket.as_ref().is_some_and(|t| ticket_stale(t, now_wall));
            if !(state.ticket.is_none() || refused || expired || stale) {
                continue;
            }
            // Attempts are spaced after a refusal or an expiry (every
            // request is failing, so the short gap); only failed attempts
            // are spaced for a merely stale ticket.
            let urgent = refused || expired;
            let held_back = match (urgent, state.last_ask, state.last_failure) {
                (true, Some(asked), _) => now.duration_since(asked) < DIRECT_REFUSED_RETRY_GAP,
                (false, _, Some(failed)) => now.duration_since(failed) < DIRECT_REFRESH_MIN_GAP,
                _ => false,
            };
            if held_back {
                continue;
            }
            // The access call rides the parent, however the parent is
            // reached; a parent whose tunnel is not up yet is a target
            // meanwhile (see `want_for_peer`).
            let Ok(reach) = self.reach(&Origin { server: parent.clone(), peer: None }) else { continue };
            asks.push((pid, parent, id, reach, refused));
        }
        let mut effects = Vec::new();
        for (pid, parent, id, reach, refresh) in asks {
            let state = self.direct.entry(pid).or_default();
            state.asking = true;
            state.last_ask = Some(now);
            effects.push(Effect::Api(ApiCmd::DirectAccess { parent, id, reach, refresh }));
        }
        effects
    }

    /// A held row's server is asked again on a cadence (contract clause 37).
    fn probe_stall(&mut self, now: crate::clock::Instant) -> Vec<Effect> {
        let Some(stall) = self.stall.as_mut() else {
            return Vec::new();
        };
        if now.duration_since(stall.asked) < STALL_PROBE_EVERY {
            return Vec::new();
        }
        stall.asked = now;
        let index = stall.index;
        let Some(item) = self.queue.items.get(index) else {
            self.stall = None;
            return Vec::new();
        };
        let Ok(reach) = self.reach(&item.origin) else {
            self.stall = None;
            return Vec::new();
        };
        vec![Effect::Api(ApiCmd::Probe {
            server: item.origin.server.clone(),
            base: reach.base,
            self_signed: reach.self_signed,
            local_token: reach.local_token,
        })]
    }

    /// The tunnels the session and the queue need right now (contract
    /// clause 38): the session's transport when it is one, and every
    /// queued row's server that is one — a peer's rows name their parent.
    pub(crate) fn tunnel_targets(&self) -> std::collections::BTreeSet<String> {
        let mut wanted = std::collections::BTreeSet::new();
        match &self.session.peer {
            Some((parent, id)) => self.want_for_peer(&mut wanted, parent, *id),
            None => {
                let transport = self.session_transport();
                if crate::quickconnect::is_tunnel_id(transport) {
                    wanted.insert(transport.to_string());
                }
            }
        }
        for (server, peer) in self.queue_origins() {
            match peer {
                Some(id) => self.want_for_peer(&mut wanted, server, id),
                None => {
                    if crate::quickconnect::is_tunnel_id(server) {
                        wanted.insert(server.to_string());
                    }
                }
            }
        }
        // And the DJ's server while it is armed (auto-dj contract, clause 19).
        self.dj_tunnel_target(&mut wanted);
        // And a dial whose sign-in is still being typed.
        if let Some(hold) = &self.tunnel_hold {
            wanted.insert(hold.clone());
        }
        wanted
    }

    /// What a referenced peer needs kept up (contract clause 27): a tunnel
    /// of its own when its parent offers direct access and a ticket is in
    /// hand; and its parent's tunnel, when the parent is one, until the
    /// peer is direct — and whenever the ticket is due, since the access
    /// call rides the parent. The browsed peer's parent is needed for as
    /// long as it is browsed: a move onto the peer's tunnel may fail, and
    /// Keep a copy, Stats and Admin ask the parent whichever way it goes.
    /// A queued peer's is for as long as Keep a copy stands for its songs.
    fn want_for_peer(&self, wanted: &mut std::collections::BTreeSet<String>, parent: &str, id: i64) {
        let pid = crate::config::peer_identity(parent, id);
        if self.direct_ready(&pid, parent) {
            wanted.insert(pid.clone());
        }
        if crate::quickconnect::is_tunnel_id(parent) {
            let peer_up = matches!(self.tunnels.get(&pid), Some(TunnelState::Up { .. }));
            let browsed = self.session.peer.is_some() && crate::config::same_server(&pid, &self.session.server_id);
            if !peer_up || browsed || self.keep_stands_for(parent) || self.ticket_due(&pid, parent, std::time::SystemTime::now()) {
                wanted.insert(parent.to_string());
            }
        }
    }

    /// What tunnel `id` is dialled with: the session's own code when the
    /// session is on it, else the pairing the book saved for it.
    fn credential_for(&self, id: &str) -> Option<String> {
        // A peer's own tunnel dials with the guest ticket its parent handed
        // out — unless the peer refused that one.
        if id.starts_with(crate::config::PEER_ID_PREFIX) {
            return self.direct.get(id).and_then(|state| {
                state
                    .ticket
                    .as_ref()
                    .filter(|t| state.refused.as_deref() != Some(t.ticket.as_str()))
                    .map(|t| t.ticket.clone())
            });
        }
        if id == self.session_transport()
            && let Some(code) = &self.session.tunnel_code
        {
            return Some(code.clone());
        }
        self.servers
            .iter()
            .find(|s| crate::config::same_server(&s.id, id))
            .and_then(|s| s.pairing.clone())
    }

    /// Whether a row's tunnel is on its way rather than gone: dialling,
    /// down but on the ladder, or not yet asked for and dialable. A tunnel
    /// the server refused, or one with no pairing code to dial, is not.
    fn tunnel_pending_for(&self, origin: &Origin) -> bool {
        if !crate::quickconnect::is_tunnel_id(&origin.server) {
            return false;
        }
        match self.tunnels.get(&origin.server) {
            Some(TunnelState::Dialling) => true,
            Some(TunnelState::Down { rejected, .. }) => !rejected && self.credential_for(&origin.server).is_some(),
            Some(TunnelState::Up { .. }) => false,
            None => self.credential_for(&origin.server).is_some(),
        }
    }

    /// Once a tick: the tunnels the session and the queue need are opened —
    /// a failed one on the ladder, a refused one never on its own — and the
    /// ones nothing references any more are released once the grace is up
    /// (contract clause 38). A tunnel wanted again inside the grace simply
    /// keeps running.
    pub(crate) fn reconcile_tunnels(&mut self, now: crate::clock::Instant) -> Vec<Effect> {
        let wanted = self.tunnel_targets();
        let mut effects = Vec::new();
        for id in &wanted {
            self.tunnel_release.remove(id);
            let due = match self.tunnels.get(id) {
                Some(TunnelState::Up { .. }) | Some(TunnelState::Dialling) => false,
                Some(TunnelState::Down { rejected: true, .. }) => false,
                Some(TunnelState::Down { .. }) => match self.tunnel_retry.get(id) {
                    Some(retry) => now.duration_since(retry.failed_at) >= tunnel_retry_delay(retry.failures),
                    None => true,
                },
                None => true,
            };
            if !due {
                continue;
            }
            let Some(credential) = self.credential_for(id) else { continue };
            self.tunnels.insert(id.clone(), TunnelState::Dialling);
            effects.push(Effect::Api(ApiCmd::TunnelOpen { id: id.clone(), credential }));
        }
        let idle: Vec<String> = self.tunnels.keys().filter(|id| !wanted.contains(*id)).cloned().collect();
        for id in idle {
            match self.tunnel_release.get(&id) {
                None => {
                    self.tunnel_release.insert(id, now);
                }
                Some(since) if now.duration_since(*since) >= TUNNEL_RELEASE_GRACE => {
                    self.tunnel_release.remove(&id);
                    self.tunnels.remove(&id);
                    self.tunnel_retry.remove(&id);
                    effects.push(Effect::Api(ApiCmd::TunnelClose { id }));
                }
                Some(_) => {}
            }
        }
        self.tunnel_release.retain(|id, _| self.tunnels.contains_key(id));
        effects
    }

    /// The queue row whose media URL is `url`, if any. A scan, but of an
    /// in-memory queue, on an event that fires once per blend. Rows after
    /// the playing one are asked first: duplicate filepaths are legal, and
    /// adopting an earlier copy would walk the cursor backwards into
    /// tracks already heard (review finding: the fallback rewound).
    fn index_of_url(&self, url: &str) -> Option<usize> {
        let ahead = self.queue.current.map_or(0, |current| current + 1);
        (ahead..self.queue.items.len())
            .find(|&i| self.queue_url(&self.queue.items[i]).as_deref() == Some(url))
            .or_else(|| {
                self.queue.items[..ahead.min(self.queue.items.len())]
                    .iter()
                    .position(|t| self.queue_url(t).as_deref() == Some(url))
            })
    }

    /// The standing announcement, if everything it was made against still
    /// holds: crossfade still on, same playing row, same track at the
    /// announced index, same shuffle and repeat rules — and, for linear
    /// play, still the row the rules would pick. Linear picks are
    /// deterministic, so asking again costs nothing and catches what the
    /// snapshots cannot: a push that changes the answer without touching
    /// anything they see, like the repeat-all wrap when a track lands
    /// behind the last row (review finding: the new track was skipped).
    /// Shuffle is the one that must NOT be re-asked — that rolls the dice
    /// — which is the entire reason the announcement is held at all.
    fn announced_still_valid(&self) -> Option<usize> {
        let a = self.announced.as_ref()?;
        let holds = (self.crossfade > 0.0 || self.gapless)
            && self.queue.current == Some(a.for_current)
            && self.queue.shuffle == a.shuffle
            && self.queue.repeat == a.repeat
            && self.queue.items.get(a.index).is_some_and(|t| t.filepath == a.filepath)
            && (self.queue.shuffle || self.queue.next_index(false) == Some(a.index))
            // A seam announcement is only lawful in the mode that made it:
            // gapless, no blend. The repeat snapshot above cannot catch a
            // crossfade toggle, and a stale seam under a blend is a track
            // told to blend into itself.
            && (!a.self_seam || (self.gapless && self.crossfade <= 0.0));
        holds.then_some(a.index)
    }

    /// Roll the pick an announcement would carry, or None when nothing
    /// should follow: crossfade off, nothing playing, repeat-one (a track
    /// never blends into itself), or no next at all.
    fn pick_announcement(&self) -> Option<AnnouncedNext> {
        // The announcement serves both transitions: a blend needs it early,
        // gapless needs it to have something to append.
        if self.crossfade <= 0.0 && !self.gapless {
            return None;
        }
        let for_current = self.queue.current?;
        self.now_playing.as_ref()?;
        // The one self-transition that is WANTED: gapless repeat-one loops
        // its seam sample-tight, and its cursor never has to move — which
        // is exactly what makes it safe where the duplicate-rows case is
        // not (C4 review: the loop seam, the case gapless exists for,
        // always gapped).
        // Repeat-one, or its disguise: a one-track queue under repeat-all
        // loops exactly the same seam (the engine's candidate logic already
        // treats them alike; the fix-round review caught this side starving
        // the disguised case).
        let looping_alone = self.queue.repeat == Repeat::One
            || (self.queue.repeat == Repeat::All && self.queue.items.len() == 1);
        let self_seam = self.gapless && self.crossfade <= 0.0 && looping_alone;
        if self.queue.repeat == Repeat::One && !self_seam {
            return None;
        }
        let index = self.queue.next_index(false)?;
        if index == for_current && !self_seam {
            // A one-track queue under repeat-all: repeat-one in effect.
            return None;
        }
        let track = self.queue.items.get(index)?;
        // The same file queued twice in a row: a blend into it would change
        // nothing status can show — no HandedOver would ever fire, the
        // cursor would stall, and the missed-blend path would play the copy
        // again (review finding: duplicates played three times). Refuse,
        // and the ordinary TrackEnded road walks the cursor forward. The
        // seam is exempt: its cursor stays where it is.
        if !self_seam
            && self.now_playing.as_ref().is_some_and(|t| t.filepath == track.filepath)
        {
            return None;
        }
        Some(AnnouncedNext {
            for_current,
            index,
            filepath: track.filepath.clone(),
            url: self.queue_url(track)?,
            hint: track.metadata.duration,
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat,
            self_seam,
        })
    }

    /// Keep the engine's idea of what comes next in step with this queue.
    /// Runs after every action and event — dispatch is the one funnel that
    /// everything able to change the answer passes through — and is cheap
    /// on the quiet path: a standing announcement that still holds is left
    /// alone, which is also what keeps a shuffled pick from re-rolling.
    fn refresh_prepared(&mut self) -> Option<Effect> {
        if self.announced_still_valid().is_some() {
            return None;
        }
        match (self.announced.take(), self.pick_announcement()) {
            (None, None) => None,
            (Some(_), None) => Some(Effect::Audio(AudioCmd::ClearNext)),
            // Re-announcing an unchanged URL is a no-op engine-side, so a
            // pick that survived a re-roll costs nothing extra.
            (_, Some(next)) => {
                let effect = Effect::Audio(AudioCmd::PrepareNext {
                    url: next.url.clone(),
                    duration_hint: next.hint,
                });
                self.announced = Some(next);
                Some(effect)
            }
        }
    }

    /// The browser bar's Play and Shuffle (contract: browser-top-bar,
    /// clauses 10 and 12): replace the queue with the pane's playable rows
    /// — the FILTERED view when a filter is on, what you see is what plays
    /// — and start from the top, a new queue for the seeds (auto-dj clause
    /// 12). `shuffle` reorders once, the record's own semantic; the shuffle
    /// MODE is not touched.
    pub(crate) fn play_listing(&mut self, shuffle: bool) -> Vec<Effect> {
        let (mut tracks, _) = self.pane().tracks_with_offset();
        if tracks.is_empty() {
            return Vec::new();
        }
        if shuffle {
            fastrand::shuffle(&mut tracks);
        }
        let tracks = self.queued_all(tracks);
        self.play_replacing(tracks, 0)
    }

    /// The browser bar's Queue all (clause 11): append the pane's playable
    /// rows, say how many, and — the house rule every queue-add follows —
    /// start playing when the queue was empty and nothing was on.
    pub(crate) fn queue_listing(&mut self) -> Vec<Effect> {
        let (tracks, _) = self.pane().tracks_with_offset();
        if tracks.is_empty() {
            return Vec::new();
        }
        let count = tracks.len();
        let was_empty = self.queue.items.is_empty();
        for track in self.queued_all(tracks) {
            self.queue.push(track);
        }
        self.info(format!("queued {count}"));
        if was_empty && self.status.is_idle() {
            return self.play_index(0);
        }
        Vec::new()
    }

    pub fn play_index(&mut self, index: usize) -> Vec<Effect> {
        let Some(item) = self.queue.items.get(index).cloned() else {
            return Vec::new();
        };
        // From the track's own server, whichever is browsed (contract
        // clause 30). A row that cannot be reached walks on like a row
        // the engine refused.
        let (url, reach) = match self.stream_url(&item) {
            Ok(built) => built,
            // A tunnel that is not up yet is waited for, not skipped
            // (contract clause 37); anything else walks on like a row the
            // engine refused.
            Err(_) if self.tunnel_pending_for(&item.origin) => {
                // The track left behind closes as the skip it was
                // (play-reporting clause 5) before the row parks.
                let requested = self.stats.ending.take().unwrap_or(stats::Outcome::Skipped);
                self.stats_end(requested);
                return self.hold_for_tunnel(index, &item);
            }
            Err(why) => return self.unplayable(index, why),
        };
        self.queue.start(index);
        // Any play spends a restored spot: playback is somewhere real now.
        self.resume_spot = None;
        self.resume_track = None;
        self.current_url = Some(url.clone());
        // And ends a hold: the user (or the probe) moved things along.
        self.stall = None;
        self.probing = None;
        self.tunnel_wait = None;
        let hint = item.metadata.duration;
        // Taken before the track moves into `now_playing`; the shape is
        // asked for by path, so nothing else about the track is needed.
        let filepath = item.filepath.clone();
        // The play's session (play-reporting contract, clause 1) — the one
        // before it closes as the end-of-track path said, else as a skip.
        self.stats_begin(&item);
        self.stats_stream(&url);
        self.remember_played(&item.track);
        self.now_playing = Some(item.track);
        // Every Play wipes the engine's pending next (play_source clears
        // it), so whatever announcement stood is now this side's belief
        // alone. Drop it and the trailing refresh re-announces — free when
        // the pick is unchanged, since the engine treats a repeated URL as
        // a no-op. Without this, restarting the playing track left the
        // engine holding nothing while the app believed otherwise, and the
        // next transition silently lost its blend (review finding).
        self.announced = None;
        // And a seek aimed at the old track has nothing to say about this
        // one.
        self.seek_goal = None;

        let mut effects = Vec::new();
        if reach.self_signed {
            effects.push(Effect::Trust(reach.base.clone()));
        }
        effects.push(Effect::Audio(AudioCmd::Play { url, duration_hint: hint }));
        effects.extend(self.fetch_art());
        effects.extend(self.fetch_waveform(&filepath, &item.origin));
        // A DJ pick joins More like as it starts, before the top-up builds
        // the next turn from the lists (auto-dj clause 15).
        self.seeds_note_start(index);
        effects.extend(self.maybe_autodj());
        effects
    }

    /// Ask for the cover of what just started, unless the cache already
    /// holds it — or already holds the placeholder a previous ask left, so
    /// skipping n-n-n through one album costs one request, not five.
    fn fetch_art(&mut self) -> Vec<Effect> {
        let Some(file) = self.now_playing.as_ref().and_then(|t| t.metadata.album_art.clone()) else {
            return Vec::new();
        };
        // A row whose own server cannot be reached shows no cover rather
        // than the session server's file of the same name.
        let Ok(reach) = self.playing_row_reach() else { return Vec::new() };
        // A play is one ask, not a frame's, but a cover that just failed
        // waits out its rung here too: skipping through an album whose
        // server is dropping asked again on every track.
        if backing_off(&self.art_retry, &file) {
            return Vec::new();
        }
        // The original, for the big box a pixel protocol may draw it in —
        // except in the browser, which keeps no source bytes and decodes
        // on its only thread: there every cover is the small copy
        // (performance audit #92).
        self.fetch_art_from(&file, reach, cfg!(target_arch = "wasm32"))
    }

    /// The playing row's own server when it is not the session's (contract
    /// clause 30): its cover and its shape come from where the track lives,
    /// not from the browsed server.
    fn playing_row_reach(&self) -> Result<Option<Reach>, String> {
        let Some(item) = self.queue.current.and_then(|index| self.queue.items.get(index)) else {
            return Ok(None);
        };
        self.row_reach_checked(&item.origin)
    }

    /// A row's reach for a read, or `None` for the session's own rows —
    /// the session client serves those.
    /// A row's own server when it is not the session's (contract clause 30)
    /// — `None` means the session's client. A row whose server cannot be
    /// reached is refused rather than answered `None`: the worker would read
    /// that as the session's client and send the row's rating, playlist add
    /// or shape ask to the wrong server (the review's dialling-tunnel row).
    pub(crate) fn row_reach_checked(&self, origin: &Origin) -> Result<Option<Reach>, String> {
        if self.is_session_origin(origin) {
            return Ok(None);
        }
        self.reach(origin).map(Some)
    }

    /// Ask for one cover by the art file that names it, unless the cache
    /// already holds it, a claim is out or its last ask is waiting out a
    /// rung. The wall claims its page through [`App::claim_wall_art`]; this
    /// is the one-cover form the tests reach for.
    #[cfg(test)]
    pub(crate) fn fetch_art_file(&mut self, file: &str) -> Option<Effect> {
        if backing_off(&self.art_retry, file) {
            return None;
        }
        self.fetch_art_from(file, None, true).pop()
    }

    /// Claim one cover for a surface outside the wall and the queue
    /// panel — the Discover room's tiles, the Keep modal's subject — as the
    /// server's small copy (performance audit #92): nothing when the cache
    /// holds or awaits it or its last failure's rung has not passed
    /// (#89). What the claim let go of is withdrawn with it.
    pub(crate) fn claim_art(&mut self, file: &str, reach: Option<Reach>) -> Vec<Effect> {
        if backing_off(&self.art_retry, file) {
            return Vec::new();
        }
        self.fetch_art_from(file, reach, true)
    }

    /// Whether a surface that asks every frame should claim this cover
    /// now: not cached or claimed, and not waiting out a failure's rung
    /// (performance audit #89).
    fn wants_art(&self, file: &str) -> bool {
        !self.art.contains_key(file) && !backing_off(&self.art_retry, file)
    }

    /// A way to a server just answered — a connect, a tunnel up, a
    /// retarget — so covers and shapes that failed before are worth
    /// asking for at once rather than at their next rung.
    fn path_came_up(&mut self) {
        self.art_retry.clear();
        self.waveform_retry.clear();
    }

    /// Claim what the wall's page on record still owes the cache, in one
    /// batch — the same claim discipline as the playing track's cover.
    /// After the first frame of a page this is hashmap lookups, and a
    /// cover waiting out a failed ask's rung is not owed yet.
    pub(crate) fn claim_wall_art(&mut self) -> Vec<Effect> {
        let App { art, art_order, art_small, art_retry, queue, now_playing, art_on_view, .. } = self;
        let mut claims = Claims::new(queue, now_playing.as_ref(), art_on_view);
        for file in &art_on_view.wall {
            if !art.contains_key(file) && !backing_off(art_retry, file) {
                claims.claim(art, art_order, art_small, file, None, true);
            }
        }
        claims.into_effects()
    }

    /// The queue panel drew these rows: they go on record, and what their
    /// covers still owe the cache is claimed in one batch.
    pub(crate) fn claim_queue_art(&mut self, rows: std::ops::Range<usize>) -> Vec<Effect> {
        self.art_on_view.queue = rows.clone();
        self.claim_rows(rows)
    }

    /// Claim the covers of these queue rows the cache still wants — from
    /// each row's own server when that is not the session's (contract
    /// clause 30), the way the playing row's is fetched. A row on a tunnel
    /// that is not up is NOT claimed: the ask would have nowhere to go, and
    /// the placeholder a claim leaves would stand in the picture's way for
    /// the rest of the session. The panel asks every frame, so a cover
    /// whose last ask failed waits out its rung here (performance audit
    /// #89).
    fn claim_rows(&mut self, rows: std::ops::Range<usize>) -> Vec<Effect> {
        // Each row's reach first, while the App can still be asked. After a
        // page's first frame nothing is wanted, and this allocates nothing.
        let mut asks: Vec<(usize, Option<Reach>)> = Vec::new();
        for index in rows {
            let Some(item) = self.queue.items.get(index) else { break };
            let Some(file) = item.metadata.album_art.as_deref() else { continue };
            if !self.wants_art(file) {
                continue;
            }
            let reach = if self.is_session_origin(&item.origin) {
                None
            } else {
                match self.reach(&item.origin) {
                    Ok(reach) => Some(reach),
                    Err(_) => continue,
                }
            };
            asks.push((index, reach));
        }
        if asks.is_empty() {
            return Vec::new();
        }
        let App { art, art_order, art_small, queue, now_playing, art_on_view, .. } = self;
        let mut claims = Claims::new(queue, now_playing.as_ref(), art_on_view);
        for (index, reach) in asks {
            if let Some(file) = queue.items[index].metadata.album_art.as_deref() {
                claims.claim(art, art_order, art_small, file, reach, true);
            }
        }
        claims.into_effects()
    }

    /// One queue row's cover, the way the panel claims it — for the tests.
    #[cfg(test)]
    pub(crate) fn fetch_queue_art(&mut self, index: usize) -> Option<Effect> {
        self.claim_rows(index..index + 1).pop()
    }

    /// Claim one cover — `small` for a wall cell or a queue row, not for
    /// the playing track's (see [`ApiCmd::AlbumArt`]) — with whatever the
    /// claim let go of withdrawn first.
    fn fetch_art_from(&mut self, file: &str, reach: Option<Reach>, small: bool) -> Vec<Effect> {
        let App { art, art_order, art_small, queue, now_playing, art_on_view, .. } = self;
        let mut claims = Claims::new(queue, now_playing.as_ref(), art_on_view);
        claims.claim(art, art_order, art_small, file, reach, small);
        claims.into_effects()
    }

    /// Whether the wall's page on record is this one — the check each
    /// frame makes before [`App::set_wall_on_view`], so a page that has
    /// not moved costs a comparison, not a vector of names.
    pub(crate) fn wall_on_view_is<'a>(&self, page: impl Iterator<Item = &'a str>) -> bool {
        self.art_on_view.wall.iter().map(String::as_str).eq(page)
    }

    /// The wall drew this page: its covers stay while it does.
    pub(crate) fn set_wall_on_view(&mut self, page: Vec<String>) {
        self.art_on_view.wall = page;
    }

    /// Whether the action sheet's cover on record is this one — checked
    /// each frame before [`App::set_sheet_on_view`], the wall's way.
    pub(crate) fn sheet_on_view_is(&self, cover: Option<&str>) -> bool {
        self.art_on_view.sheet.as_deref() == cover
    }

    /// The action sheet drew this cover, or none is open: its cover stays
    /// while it does.
    pub(crate) fn set_sheet_on_view(&mut self, cover: Option<String>) {
        self.art_on_view.sheet = cover;
    }

    /// The queue panel drew these rows, claiming nothing — for the tests;
    /// the panel itself goes through [`App::claim_queue_art`].
    #[cfg(test)]
    pub(crate) fn queue_on_view(&mut self, rows: std::ops::Range<usize>) {
        self.art_on_view.queue = rows;
    }

    /// The session generation (see the field): what a library or search ask
    /// is stamped with, and what its reply must carry to be taken.
    pub(crate) fn session_gen(&self) -> u64 {
        self.session_gen
    }

    /// A library ask stamped with the session generation.
    pub(crate) fn ask_library(&self, node: LibraryNode, dest: Tab) -> Effect {
        Effect::Api(ApiCmd::Library { node, dest, generation: self.session_gen })
    }

    /// Aim the Library drill at `node` and ask for it — the GUI's direct
    /// door to a library view its nav names outright (the TUI reaches the
    /// same nodes by drilling from the mode menu). `fresh` restarts the
    /// trail from the root: a nav click means "the Albums view", not one
    /// more level on whatever walk came before.
    pub(crate) fn open_library_node(&mut self, node: LibraryNode, fresh: bool) -> Vec<Effect> {
        self.tab = Tab::Library;
        if fresh {
            self.library_stack = Drill::new(LibraryNode::Root);
            // A fresh root has no way back: a trail left by an earlier walk
            // would be an orphan under it.
            self.library.trail.clear();
            self.mood_undo = None;
        } else {
            // A drill from the rows a mood re-ask left standing: their
            // filter, not the one asked, is what Back comes back to.
            self.put_back_moods();
            if let Some(row) =
                self.library.entries.iter().position(|e| matches!(e, Entry::Node { node: n, .. } if *n == node))
            {
                // The pane lists the node: drill through its own row, so the
                // trail keeps the listing and Back restores it without asking
                // again (library-rooms contract, clause 6).
                self.library.state.select(Some(row));
                self.push_trail();
            }
        }
        self.library_stack.enter(node.clone());
        // A root list the session holds is seated from it: a fresh drill,
        // no request (performance audit #99).
        if fresh && let Some(data) = self.root_list(&node) {
            self.library.set(entries::entries_from_library(data));
            return Vec::new();
        }
        self.library.set(Vec::new());
        vec![self.ask_library(node, Tab::Library)]
    }

    /// The session's copy of a room's root list, when it has one — Artists
    /// and Genres; Recent and the play lists mean now and always ask. Only
    /// the whole Artists list is kept: a mood-filtered one always asks.
    fn root_list(&self, node: &LibraryNode) -> Option<LibraryData> {
        match node {
            LibraryNode::Artists(moods) if moods.is_empty() => {
                self.artists.clone().map(LibraryData::Artists)
            }
            LibraryNode::Genres(asked) => self
                .genre_list
                .as_ref()
                .filter(|(kept, _)| kept == asked)
                .map(|(_, list)| LibraryData::Genres(list.clone())),
            _ => None,
        }
    }

    /// Let a room's root list go, so the next opening asks the server: the
    /// GUI's click on the room already up — the way to see a rescan.
    pub(crate) fn forget_root_list(&mut self, node: &LibraryNode) {
        match node {
            LibraryNode::Artists(_) => self.artists = None,
            LibraryNode::Genres(_) => self.genre_list = None,
            _ => {}
        }
    }

    /// The Albums, Artists, Recent or Rated list asked for again under
    /// another mood filter — the GUI's Filters, in its wire form. Swapped
    /// in place, as the genre kind is: Back climbs where it did before. The
    /// rows on screen stand until the answer lands, and one asked under the
    /// old filter is dropped then (the view's identity moved); an ask that
    /// fails puts the old node back (`mood_undo`). Nothing unless that list
    /// is up, or when the filter is the one it has.
    pub(crate) fn switch_moods(&mut self, moods: MoodFilter) -> Vec<Effect> {
        let here = self.library_stack.here().clone();
        let node = match &here {
            LibraryNode::Albums(now) if *now != moods => LibraryNode::Albums(moods),
            LibraryNode::Artists(now) if *now != moods => LibraryNode::Artists(moods),
            LibraryNode::Recent(now) if *now != moods => LibraryNode::Recent(moods),
            LibraryNode::Rated(now) if *now != moods => LibraryNode::Rated(moods),
            _ => return Vec::new(),
        };
        // The node the rows were answered under: an earlier ask still out
        // keeps its own.
        let answered = match self.mood_undo.take() {
            Some((answered, asked)) if asked == here => answered,
            _ => here,
        };
        self.mood_undo = Some((answered, node.clone()));
        self.library_stack.replace(node.clone());
        vec![self.ask_library(node, Tab::Library)]
    }

    /// Whether a mood re-ask is still out (`mood_undo`).
    pub(crate) fn mood_ask_out(&self) -> bool {
        self.mood_undo.is_some()
    }

    /// A mood re-ask that will not land put back: the node the rows on
    /// screen were answered under returns, and the GUI's room follows
    /// (`moods_put_back`). Nothing unless that ask's node is still up.
    fn put_back_moods(&mut self) {
        if let Some((answered, asked)) = self.mood_undo.take()
            && *self.library_stack.here() == asked
        {
            self.library_stack.replace(answered);
            self.moods_put_back = true;
        }
    }

    /// A filtered Recent or Rated list put in its Sort's order, in hand —
    /// by match, the surest first and the unscored last, or back to the
    /// server's own; no request. `by_match` stays the order the next
    /// filtered answer lands in. True when a row moved; nothing moves
    /// unless such a list, with its matches, is in the pane.
    pub(crate) fn sort_songs(&mut self, by_match: bool) -> bool {
        self.songs_by_match = by_match;
        self.reorder_songs()
    }

    fn reorder_songs(&mut self) -> bool {
        if !matches!(self.library_stack.here(), LibraryNode::Recent(_) | LibraryNode::Rated(_)) {
            return false;
        }
        let Some(ranks) = self.song_ranks.as_ref() else { return false };
        let by_match = self.songs_by_match;
        self.library.order_tracks_by(|track| {
            let (own, matched) = ranks.get(&track.filepath).copied().unwrap_or((u32::MAX, u32::MAX));
            if by_match { matched } else { own }
        })
    }

    /// The Genres list asked for another kind — the GUI's Tags · Generated
    /// · Both switch. The list is swapped in place, not entered: Back from
    /// it climbs where it did before. Nothing unless the list is up.
    pub(crate) fn switch_genre_source(&mut self, source: crate::api::types::GenreSource) -> Vec<Effect> {
        if !matches!(self.library_stack.here(), LibraryNode::Genres(_)) {
            return Vec::new();
        }
        let node = LibraryNode::Genres(source);
        self.library_stack.replace(node.clone());
        self.library.set(Vec::new());
        vec![self.ask_library(node, Tab::Library)]
    }

    /// Whether the Library pane's drill stands on the Albums wall, or on an
    /// album opened from it.
    pub(crate) fn on_albums_drill(&self) -> bool {
        matches!(self.library_stack.here(), LibraryNode::Albums(_))
            || (matches!(self.library_stack.here(), LibraryNode::Album { .. })
                && matches!(self.library_stack.parent(), Some(LibraryNode::Albums(_))))
    }

    /// The Albums wall seated over its own drill from the cached list, no
    /// request: a return to the room found the shared pane holding another
    /// room's list, and the wall's verbs, count and Back ran on that.
    pub(crate) fn seat_albums_from_cache(&mut self) {
        let Some(albums) = self.albums.clone() else { return };
        self.tab = Tab::Library;
        self.library_stack = Drill::new(LibraryNode::Root);
        self.library.trail.clear();
        self.mood_undo = None;
        self.library_stack.enter(LibraryNode::Albums(self.albums_moods));
        self.library.set(entries::entries_from_library(LibraryData::Albums(albums)));
    }

    /// Ask for a track's shape, unless the cache already holds it — or the
    /// placeholder a previous ask left, which is what stops the same track
    /// being asked for twice.
    ///
    /// Takes a filepath rather than reading `now_playing`, because the whole
    /// point is that it is also called for the track that has not started
    /// yet (see [`App::prefetch_waveform`]).
    fn fetch_waveform(&mut self, filepath: &str, origin: &Origin) -> Option<Effect> {
        // Waveforms are off the federation allowlist: a peer's row has no
        // shape to ask for, through its parent or over its own tunnel (the
        // rig showed the peer's wall refusing the ask).
        if origin.peer.is_some() {
            return None;
        }
        let reach = self.row_reach_checked(origin).ok()?;
        if self.waveforms.contains_key(filepath) {
            return None;
        }
        if self.waveforms.len() >= ART_CACHE_CAP {
            // The same rule as the covers': what is drawn stays.
            let next = self.prefetch_row();
            let App { waveforms, waveform_order, queue, now_playing, .. } = self;
            let pinned = pinned_shapes(now_playing.as_ref(), next.and_then(|at| queue.items.get(at)));
            while waveforms.len() >= ART_CACHE_CAP && evict_oldest(waveforms, waveform_order, &pinned).is_some() {}
        }
        self.waveforms.insert(filepath.to_string(), None);
        self.waveform_order.push_back(filepath.to_string());
        Some(Effect::Api(ApiCmd::Waveform { filepath: filepath.to_string(), reach }))
    }

    /// Ask for the *next* track's shape while this one is still playing.
    ///
    /// A waveform the server has not built before costs an ffmpeg decode —
    /// up to half a minute — so a shape fetched when the track starts can
    /// arrive well into it, and the bar visibly changes under the playhead.
    ///
    /// Deliberately **not** simply "whatever was announced". The
    /// announcement only exists when a blend or a gapless seam needs one
    /// (see [`App::pick_announcement`]), and someone listening with
    /// crossfade off is exactly the person who would notice a bar arriving
    /// late. So it falls back to the plain next row — except under shuffle,
    /// where the pick is rolled fresh on every call and prefetching would
    /// mean fetching the library one dispatch at a time. That is the whole
    /// reason the announcement is *held* rather than recomputed, and with
    /// no announcement to borrow there is nothing stable to ask for.
    fn prefetch_waveform(&mut self) -> Option<Effect> {
        // Only while something is actually on. With nothing playing there is
        // no "next" to be ahead of — the row after a stopped cursor is just
        // the top of the queue, and asking for it turns every keystroke on a
        // stopped player into a request.
        self.now_playing.as_ref()?;
        let item = self.queue.items.get(self.prefetch_index()?)?;
        // This runs after every event, so a shape whose last ask went
        // unanswered waits out its rung here — it was re-asked on every
        // pass of the loop, ten a second, for as long as a server stayed
        // down (performance audit #89). The track's own start still asks.
        if self.waveforms.contains_key(&item.filepath) || backing_off(&self.waveform_retry, &item.filepath) {
            return None;
        }
        let next = item.filepath.clone();
        let origin = item.origin.clone();
        self.fetch_waveform(&next, &origin)
    }

    /// The row whose shape is worth having before it plays: the held
    /// announcement's, else the plain next row — never a shuffled roll
    /// (see [`App::prefetch_waveform`]).
    fn prefetch_index(&self) -> Option<usize> {
        match &self.announced {
            Some(_) => self.announced_still_valid(),
            None if !self.queue.shuffle => self.queue.next_index(false),
            None => None,
        }
    }

    /// The row whose shape is fetched ahead while something plays.
    fn prefetch_row(&self) -> Option<usize> {
        self.now_playing.as_ref().and(self.prefetch_index())
    }

    fn play_pause(&mut self) -> Vec<Effect> {
        if self.status.is_idle() {
            // A restored queue resumes where it was left (contract clause
            // 40): that row, and the seconds into it — a seek right behind
            // the play, which the engine answers once the source is open.
            if self.resume_spot.is_some() {
                // The restored row is wherever the queue keeps `current`
                // now (edits re-index the rows); a spot whose row is gone
                // is spent, and the queue starts as it would fresh.
                match self.queue.current {
                    Some(current) => return self.play_row_resuming(current),
                    None => {
                        self.resume_spot = None;
                        self.resume_track = None;
                    }
                }
            }
            // Nothing loaded — start the queue if there is one.
            return match self.queue.next_index(true) {
                Some(index) => self.play_index(index),
                None => Vec::new(),
            };
        }
        if self.status.paused {
            vec![Effect::Audio(AudioCmd::Resume)]
        } else {
            vec![Effect::Audio(AudioCmd::Pause)]
        }
    }

    fn skip(&mut self, manual: bool) -> Vec<Effect> {
        // Auto-advance plays what was announced whenever one stands. The
        // announcement is a commitment: even when the blend missed (this
        // path), honoring it keeps one roll of the shuffle dice per
        // transition instead of one per code path. Manual skips are the
        // user overruling all of that.
        if !manual {
            if let Some(index) = self.announced_still_valid() {
                return self.play_index(index);
            }
        }
        let next = self.queue.next_index(manual);
        self.skip_to(next)
    }

    /// Play the row a skip landed on — or, past the queue's end, stop. The
    /// row is the caller's: under shuffle `next_index` rolls the dice, so a
    /// caller that has already looked at the next row plays that one.
    fn skip_to(&mut self, next: Option<usize>) -> Vec<Effect> {
        match next {
            Some(index) => self.play_index(index),
            None => {
                self.now_playing = None;
                self.queue.current = None;
                // The run of failures ends with the queue, not one short
                // of the threshold: an offline walk that died here used to
                // leave the count a hair under the limit, and the first
                // hiccup after the network returned was declared the end
                // of everything ("nor could the rest") on a queue that was
                // otherwise fine.
                self.failures = 0;
                let mut effects = vec![Effect::Audio(AudioCmd::Stop)];
                // The queue's end with the DJ armed (auto-dj clauses 32–33):
                // the turn that was owed, or never asked for, is asked now;
                // its landing plays at once on an idle queue.
                if self.dj_armed() {
                    effects.extend(self.request_turn());
                }
                effects
            }
        }
    }

    fn skip_previous(&mut self) -> Vec<Effect> {
        // Restart the track if we're more than a few seconds in, like every
        // other player — counted from where a seek in flight is taking
        // playback, so a second press during a slow restart goes back a
        // track instead of restarting again.
        if self.aimed_position() > 3.0 {
            self.seek_goal = Some((0.0, false));
            return vec![Effect::Audio(AudioCmd::Seek(0.0))];
        }
        match self.queue.prev_index() {
            Some(index) => self.play_index(index),
            None => Vec::new(),
        }
    }

    fn seek_by(&mut self, delta: f64) -> Vec<Effect> {
        if self.status.is_idle() {
            return Vec::new();
        }
        // Build on the seek still in flight, not the position it is about
        // to replace, for as long as it is in flight: a 2.5 s window used to
        // run out under seeks still waiting on the network, and the next
        // press jumped from wherever the first of them had landed.
        let mut target = (self.aimed_position() + delta).max(0.0);
        // The bar's end is as far as chaining may bank; where exactly a
        // near-end landing stops is the engine's call (its transition
        // runway clamp), not something to duplicate here.
        if self.status.duration > 0.0 {
            target = target.min(self.status.duration);
        }
        self.seek_goal = Some((target, false));
        vec![Effect::Audio(AudioCmd::Seek(target))]
    }

    /// Where playback is headed: the seek still in flight, else the last
    /// position heard.
    fn aimed_position(&self) -> f64 {
        self.seek_goal.map_or(self.status.position, |(goal, _)| goal)
    }

    fn change_volume(&mut self, delta: f32) -> Vec<Effect> {
        self.volume = (self.volume + delta).clamp(0.0, 1.0);
        vec![Effect::Audio(AudioCmd::SetVolume(self.volume))]
    }

    // ── Worker events ───────────────────────────────────────────────────────

    /// A browse that failed will never repaint the pane, so its navigation
    /// must not stand: the path goes back and takes the phantom column with
    /// it (see `browse_undo`).
    ///
    /// The rows come back too, off that same column — the way in emptied
    /// the pane so the wait could show a spinner, and without this a failed
    /// browse would leave the user staring at "(empty directory)" for a
    /// folder that is not empty and is not even the one they are standing
    /// in. A filter typed meanwhile was typed against nothing, and goes. The
    /// spinner is already out: whoever ends a wait does that first.
    fn undo_browse(&mut self) {
        let Some((path, held)) = self.browse_undo.take() else { return };
        let asked = std::mem::replace(&mut self.path, path.clone());
        let twice = self.browse_undone.as_ref().is_some_and(|last| last.asked == asked && last.at == path);
        self.browse_undone = Some(Undone { asked, at: path, twice, used: false });
        if let Some(step) = held.or_else(|| self.files.trail.pop()) {
            self.files.filter.clear();
            self.files.unfiltered = None;
            self.files.entries = step.entries;
            self.files.state.select(Some(step.chosen));
        }
    }

    pub fn apply_event(&mut self, event: Event) -> Vec<Effect> {
        match &event {
            // A 401 names no ask, so a search out may be the one it answers:
            // it is over, or it would be waited for with nothing to come.
            Event::Unauthorized { token } if self.signed_out_by(token) => {
                self.search_out = false;
                self.dj_genres_refused();
                self.clear_pending();
            }
            // A guest's is renewed, and what waits is asked again; any other
            // says nothing of what the rooms wait for.
            Event::Unauthorized { token } => {
                self.dj_genres_refused();
                self.clear_pending_but_rooms(token);
            }
            Event::Error(_) => self.clear_pending(),
            Event::Listing(_) | Event::Library { .. } | Event::SearchResults { .. } => self.room_asks.renewals = 0,
            _ => {}
        }
        // The queue moving on by itself: what it plays or stops is the App's
        // own advance, which leaves a preview press alone (`note_pending`):
        // a track's end or handover, a row that would not open walked past
        // or tried again once its server answers, the DJ's top-up. An
        // opener is the listener's "Surprise me" landing late, their own
        // start as a Listing's play-all is, and still cancels.
        let advance = match &event {
            Event::TrackEnded { .. }
            | Event::HandedOver { .. }
            | Event::PlaybackFailed { .. }
            | Event::Reachable { .. } => true,
            Event::AutoDjPick { .. } => !self.lane.opener,
            _ => false,
        };
        let effects = self.consume(event);
        self.own_advance = if advance { main_commands(&effects) } else { Vec::new() };
        self.settle(effects)
    }

    fn consume(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Status(status) => {
                // While a track is starting, a status about any other source
                // is the tail of the one we left — the empty poll after it ran
                // out, or the last of a track being skipped away from. Taking
                // it would hang that track's position and its "stopped" under
                // the name of the one coming up.
                let mut just_started = false;
                if let Some(wanted) = &self.starting {
                    if status.source != *wanted {
                        return Vec::new();
                    }
                    self.starting = None;
                    just_started = true;
                }
                // Something loaded and is playing, so whatever went wrong
                // before is behind us — the run of failures starts over,
                // and so do the retries of the row (contract clause 37).
                // Only the row's own source says so: after a failed open
                // the engine keeps the previous track sounding, and its
                // tail must not be taken for the row that never played.
                let ours = self.current_url.as_deref().is_none_or(|url| url == status.source);
                if !status.source.is_empty() && ours {
                    self.failures = 0;
                    self.retries = 0;
                }
                // A seek goal has served once the audio thread is done with
                // it and this status, the first after, says where playback
                // landed — or once the source changes under it, where the old
                // track's target would steer presses on the new one. How near
                // a status stands to the goal says nothing: one from before a
                // backward seek is past its goal already.
                if let Some((_, landed)) = self.seek_goal {
                    if landed || status.source != self.status.source {
                        self.seek_goal = None;
                    }
                }
                self.status = status;
                // The session folds every status of the track it is on
                // (play-reporting contract, clauses 2–4).
                let status = self.status.clone();
                let mut effects = self.stats_tick(&status);
                // A play that just began stands on a row the top-up rule
                // could not see while the status was still idle (auto-dj
                // clause 13): the last row started from a stopped player
                // asks for its turn now.
                if just_started {
                    effects.extend(self.maybe_autodj());
                }
                effects
            }
            Event::TrackEnded { source } => {
                // The end of a track we are no longer on. Advancing on it
                // would skip past the one the user chose instead. Nor the
                // end of one whose queue is gone: a clear, or a removal that
                // emptied it, sent its Stop, and until the Stop's status
                // lands the status still names the thrown-away track —
                // taken for the queue's end, it asked the new lane's first
                // pick for the emptied queue, and the pick played there
                // (auto-dj decision 40). Nor while a row waits for its
                // tunnel: the play that parked it sent a Stop and no Play,
                // so the status still names the track left behind, and its
                // end skipped the row the user chose.
                if !self.is_current_source(&source) || self.queue.items.is_empty() || self.tunnel_wait.is_some() {
                    return Vec::new();
                }
                // The engine ran out of it: a completed play, whichever
                // Play or Stop follows (play-reporting contract, clause 5).
                self.stats.ending = Some(stats::Outcome::Completed);
                self.skip(false)
            }
            Event::HandedOver { from, to } => {
                // A handover out of a track we are no longer on is stale —
                // the same rule TrackEnded lives by — and one that raced a
                // play the user just asked for is superseded: `starting`
                // covers the gap where status still names the old track
                // while the user's own pick is opening — and one out of a
                // track whose queue a clear or a removal emptied, or while
                // a row waits for its tunnel, its play sending no Play
                // (decision 40).
                if !self.is_current_source(&from)
                    || self.starting.is_some()
                    || self.queue.items.is_empty()
                    || self.tunnel_wait.is_some()
                {
                    return Vec::new();
                }
                // The engine crossfaded into the announced track by itself.
                // Move the cursor the way play_index would — minus the Play,
                // which the audio has already performed.
                // The announcement already carries the exact URL it sent
                // the engine, so the happy path is one string compare —
                // no rebuilt URL (review note: the rebuild was waste).
                let adopted = self
                    .announced_still_valid()
                    .filter(|_| self.announced.as_ref().is_some_and(|a| a.url == to))
                    .or_else(|| self.index_of_url(&to));
                match adopted {
                    Some(index) => {
                        let track = self.queue.items[index].track.clone();
                        self.queue.start(index);
                        // The blend ran the old track out: its play is
                        // completed, and the adopted row's session opens.
                        self.stats.ending = Some(stats::Outcome::Completed);
                        let adopted = self.queue.items[index].clone();
                        self.stats_begin(&adopted);
                        self.stats_stream(&to);
                        self.current_url = Some(to.clone());
                        self.remember_played(&track);
                        self.now_playing = Some(track);
                        // Spent; the refresh at the end of this dispatch
                        // announces whatever follows the new track.
                        self.announced = None;
                        self.failures = 0;
                        let mut effects: Vec<Effect> = Vec::new();
                        effects.extend(self.fetch_art());
                        self.seeds_note_start(index);
                        effects.extend(self.maybe_autodj());
                        effects
                    }
                    None => {
                        // The queue was edited under a blend already in the
                        // air, and the engine finished a plan this queue no
                        // longer describes. Put the right track on properly —
                        // a hard cut, once, in a race that takes deliberate
                        // timing to hit. The blended-out track ran to its
                        // end all the same (play-reporting clause 5).
                        self.announced = None;
                        self.stats.ending = Some(stats::Outcome::Completed);
                        self.skip(false)
                    }
                }
            }
            Event::Seeked { target } => {
                // Only the newest goal's own seek serves it. An older one
                // the thread was still busy with lands first, and the newer
                // seek is yet to come.
                if let Some((goal, landed)) = &mut self.seek_goal {
                    if *goal == target {
                        *landed = true;
                    }
                }
                Vec::new()
            }
            Event::AudioFailed(e) => {
                self.audio_available = false;
                // The thread answers no clip ticket again: the room's clip
                // session ends here, with nothing sent to it.
                self.peer_recs_audio_lost();
                self.error(format!("audio unavailable: {e}"));
                Vec::new()
            }
            Event::AudioDevice(notice) => {
                // The engine has already moved playback (or is holding it
                // for a device to return); this is news, not a request.
                if notice.lost {
                    self.error(notice.text);
                } else {
                    self.info(notice.text);
                }
                Vec::new()
            }
            Event::PlaybackFailed { source, error } => {
                // Same rule, and this is where it earns its keep: an open can
                // take as long as the network does to give up, so a failure
                // for the track before this one lands while this one is
                // starting. Everything below would then be about the wrong
                // track — the name in the message, the failure count, and the
                // skip that moves past a track nothing has been tried on.
                if !self.is_current_source(&source) {
                    return Vec::new();
                }
                // The source we were waiting on is never going to arrive, and
                // a wait with nothing coming would discard every status after
                // it. Whatever we move to next sets its own.
                self.starting = None;
                // A play that failed mid-way is stopped, not skipped; one
                // that never played is too short to post.
                self.stats.ending = Some(stats::Outcome::Stopped);
                // One bad file used to end the listening session: the message
                // appeared and the queue simply stopped. Say which track, and
                // carry on to the next.
                self.playback_failed(error)
            }
            // Everything about who we are connected to and how goes
            // through one door into session.rs, which owns the connect
            // screen those replies land on (audit #60).
            event @ (Event::Connected { .. }
            | Event::ServersDiscovered(_)
            | Event::NeedsLogin { .. }
            | Event::Unauthorized { .. }) => {
                // A connect is when owed plays can go out again
                // (play-reporting contract, clause 8).
                let connected = matches!(event, Event::Connected { .. });
                let mut effects = self.consume_session(event);
                // Not for one overtaken, which seated nothing.
                if connected && self.connected {
                    self.stats.retry_at = None;
                    self.stats.flush_wanted = true;
                    self.taste_reconnected();
                    // Peer recs' off latch is let go, as Discover's is.
                    self.peer_recs_reconnected();
                    // Keep a copy: an own server's flags kept, the gate asked
                    // of the own server — here, or through a connected one's
                    // parent (keep-a-copy spec §3.2) — once the waits a
                    // reconnect lets go are gone.
                    effects.extend(self.keep_connected());
                }
                effects
            }
            Event::PlaysReported { ids, outcome } => {
                self.stats_reported(ids, outcome);
                Vec::new()
            }
            Event::Scrobbled => Vec::new(),
            Event::Listing(listing) => {
                let path = listing.path.trim_matches('/');
                // One walked back from by an error that was not its own.
                let late = self.browse_undone.take_if(|last| !last.used && last.asked == path && last.at == self.path);
                if let Some(last) = late {
                    // Further in, the folder it was opened from is a column.
                    if path.starts_with(&last.at) {
                        let left = self.files.lift();
                        self.files.trail.extend(left);
                    }
                } else if path != self.path {
                    if !self.opening {
                        // A reply for a folder we have since left. Taking it
                        // would put that folder's rows on screen and drag `path`
                        // back in after them, while the trail beside it still
                        // describes the way to where the user actually is — and
                        // nothing afterwards repairs that, because going back is
                        // answered from the trail rather than by asking again. It
                        // is there all the same, and Back does not go past it.
                        self.browse_undone.take_if(|last| last.asked == path);
                        return Vec::new();
                    }
                    // The first folder after a sign-in, and not the one Files is
                    // in: the columns are the way to that one.
                    self.files.trail.clear();
                }
                self.opening = false;
                self.browse_undo = None;
                self.browse_undone = None;
                self.path = path.to_string();
                // Nothing is further out than the top: the list of a server's
                // one library is no column of it.
                if self.at_browser_root() {
                    self.files.trail.clear();
                }
                let root = self.browser_root().to_string();
                self.files.set(entries_from_listing(&listing, &root));
                Vec::new()
            }
            Event::Library { node, dest, data, generation } => {
                // A reply from the server the session has since left — the
                // generation moved on — fills nothing here, whatever list
                // of the same name the new server has.
                if generation != self.session_gen {
                    return Vec::new();
                }
                // Drop a reply for a view the user has already navigated away
                // from, so a slow request can't overwrite the current screen.
                // Which drill answers depends on who asked — the Search tab
                // files library nodes under its own trail.
                let fresh = match dest {
                    Tab::Search => self.search_stack.wants(&SearchNode::Library(node.clone())),
                    _ => self.library_stack.wants(&node),
                };
                if !fresh {
                    return Vec::new();
                }
                if dest == Tab::Library {
                    self.mood_undo = None;
                }
                // The grid's copy, kept whole — see the field's note.
                if let (LibraryNode::Albums(moods), Tab::Library, LibraryData::Albums(albums)) =
                    (&node, dest, &data)
                {
                    self.albums = Some(albums.clone());
                    self.albums_moods = *moods;
                    self.albums_rev = self.albums_rev.wrapping_add(1);
                }
                if let (LibraryNode::Artist(artist), Tab::Library, LibraryData::Albums(albums)) =
                    (&node, dest, &data)
                {
                    self.artist_albums = Some((artist.clone(), albums.clone()));
                    self.albums_rev = self.albums_rev.wrapping_add(1);
                }
                // The Artists and Genres rooms' copies — see the fields.
                match (&node, dest, &data) {
                    (LibraryNode::Artists(moods), Tab::Library, LibraryData::Artists(names))
                        if moods.is_empty() =>
                    {
                        self.artists = Some(names.clone());
                    }
                    (LibraryNode::Genres(asked), Tab::Library, LibraryData::Genres(list)) => {
                        self.genre_list = Some((*asked, list.clone()));
                    }
                    _ => {}
                }
                // A filtered song list's places and matches, before the rows
                // take its songs — see the field. Any other list has none.
                if dest == Tab::Library {
                    self.song_ranks = match &data {
                        LibraryData::Songs(songs) => {
                            let matches: Vec<Option<f64>> = songs.iter().map(|s| s.mood_match).collect();
                            let by_match = crate::api::types::match_order(&matches);
                            let mut ranks: HashMap<String, (u32, u32)> = songs
                                .iter()
                                .enumerate()
                                .map(|(own, song)| (song.track.filepath.clone(), (own as u32, own as u32)))
                                .collect();
                            for (place, own) in by_match.into_iter().enumerate() {
                                if let Some(rank) = ranks.get_mut(&songs[own].track.filepath) {
                                    rank.1 = place as u32;
                                }
                            }
                            Some(ranks)
                        }
                        _ => None,
                    };
                }
                // An album page's credit, where its opener did not know it
                // (keep-a-copy spec §4.1.3).
                let credit = match (&node, dest, &data) {
                    (LibraryNode::Album { .. }, Tab::Library, LibraryData::Tracks(tracks)) => self.album_credit_landed(&node, tracks),
                    _ => Vec::new(),
                };
                self.pane_for_mut(dest).set(entries_from_library(data));
                if dest == Tab::Library && self.songs_by_match {
                    self.reorder_songs();
                }
                self.message = None;
                credit
            }
            // The full-screen panel's own answer, told apart from the
            // browser tab's by the destination it carried out with it.
            Event::Discover { data, note, seed, dest: DiscoverDest::NowPlaying, .. } => {
                // A reply about a seed the panel has since been re-aimed at
                // something else describes a wait that is already over —
                // and the two lists are asked for separately, so the shape
                // of the answer says which of them it belongs to.
                let Some(shown) = self.now_discover.as_mut().filter(|s| s.seed == seed) else {
                    return Vec::new();
                };
                // It only ever asks for tracks; anything else is a reply to
                // a question this panel did not put.
                let DiscoverData::Tracks(tracks) = data else { return Vec::new() };
                shown.pending = false;
                shown.tracks = tracks;
                shown.note = note;
                self.now_scroll = 0;
        self.now_offset = 0;
                Vec::new()
            }
            Event::Discover { node, data, note, dest: DiscoverDest::Browser, seed } => {
                // Drop a reply for a view the user has already left, the same
                // rule the Library tab follows — and one for a seed the tab
                // has since been re-pointed at, which the node alone cannot
                // tell apart: "similar tracks" is the same node whatever it
                // is similar *to*, so a slow first answer would land under
                // the second seed's title and be read as being about it.
                if !self.discover_stack.wants(&node) {
                    return Vec::new();
                }
                if self.discover_seed.as_ref().is_some_and(|on| on.filepath != seed) {
                    return Vec::new();
                }
                match data {
                    // How close leads the row. These arrive in order, so a
                    // number counting them would say nothing their position
                    // does not — the cosine says how much of a neighbour
                    // each one actually is, which is the question the whole
                    // tab exists to answer.
                    DiscoverData::Tracks(near) => {
                        let mut entries = vec![Entry::Parent];
                        entries.extend(near.into_iter().map(|near| {
                            let percent = (near.similarity * 100.0).clamp(0.0, 100.0);
                            let track = near.into_track();
                            Entry::Track {
                                label: format!("{percent:>3.0}%  {}", track.display_name()),
                                track: Box::new(track),
                            }
                        }));
                        self.discover.set(entries);
                    }
                    DiscoverData::Artists(artists) => {
                        self.discover_artists = artists;
                        self.discover.set(self.discover_artist_entries());
                    }
                }
                match note {
                    Some(note) => self.info(note),
                    None => self.message = None,
                }
                Vec::new()
            }
            // The four DJ replies go through one door, so the in-flight
            // bookkeeping happens in one place (audit #57).
            event @ (Event::AutoDjSample { .. }
            | Event::Journey { .. }
            | Event::Genres(_)
            | Event::GenresFailed(_)
            | Event::DjGenres { .. }
            | Event::DjRecent { .. }
            | Event::AutoDjPick { .. }
            | Event::DjProbed { .. }) => self.consume_dj(event),
            // A random pick lands on the sonic end that asked for it, the
            // same road a browsed or playing track takes.
            Event::SonicRandom { side, track } => match track {
                Some(track) => self.capture_sonic_side(side, *track),
                None => {
                    self.error("couldn't fetch a song from the server");
                    Vec::new()
                }
            },
            Event::DiscoveryProbe { available, taste } => {
                let mut effects = self.consume_discovery_probe(available);
                effects.extend(self.consume_taste_probe(taste));
                effects
            }
            // The GUI's Discover room keeps its own replies (clause 31's
            // guards live there).
            event @ (Event::Taste { .. } | Event::TasteAlbum { .. }) => self.consume_taste(event),
            // The Peer recs room's door and its preview clip (peer-recs
            // contract §1.4, §1.8).
            Event::PeerRecs { generation, mut event } => {
                // A peer's words are bounded once, here, not on every frame.
                use crate::api::peer_recs_door::PeerRecsEvent;
                if let PeerRecsEvent::Taste { answer: Ok(answer), .. } = &mut *event {
                    peer_recs::rules::bound_answer(answer);
                }
                self.consume_peer_recs(generation, *event)
            }
            Event::Aside(status) => self.consume_peer_recs_aside(status),
            Event::AsideEnded(ended) => self.consume_peer_recs_aside_ended(ended),
            // Its plug-ins too (clauses 100–149): never an `Event::Error`.
            event @ (Event::KeepGate { .. }
            | Event::JobsLookup { .. }
            | Event::Jobs { .. }
            | Event::JobStarted { .. }
            | Event::JobCancelled { .. }
            | Event::JobsCleared { .. }
            | Event::PluginLinks { .. }
            | Event::KeepFacts { .. }
            | Event::KeepFolderTags { .. }
            | Event::DestinationRead { .. }
            | Event::DestinationSaved { .. }
            | Event::DestinationFolders { .. }) => self.consume_keep(event),
            // An own server's flags, while one of its connected servers is
            // browsed (keep-a-copy spec §3.2).
            Event::OwnPing { server, ping } => self.keep_own_pinged(server, ping),
            // The album page's credit, step 3 (keep-a-copy spec §4.1.3).
            Event::AlbumCredit { seq, generation, rows } => self.album_credit_answered(seq, generation, rows),
            Event::AlbumArt { file, art, settled, small } => {
                // Keyed by the server's own filename, an answer is never
                // stale: one that lands after the player has moved on just
                // means the next track off that album finds its cover
                // already here — and one whose claim the cache let go of
                // meanwhile is filed where eviction can still reach it
                // (`file_answer`). The one exception is a small copy that
                // lands after the playing track asked for the original:
                // not the answer the entry is waiting for (performance
                // audit #92).
                if small && self.art.contains_key(&file) && !self.art_small.contains(&file) {
                    return Vec::new();
                }
                // An unanswered question gives its slot back instead — the
                // waveform's rule, learned here the hard way: a fetch that
                // died with the wifi used to leave the album coverless for
                // the rest of the session. The failure goes on the ladder,
                // so the surfaces that ask every frame ask again in
                // seconds, not every frame.
                if settled {
                    self.art_retry.remove(&file);
                    if small {
                        self.art_small.insert(file.clone());
                    } else {
                        self.art_small.remove(&file);
                    }
                    // The original where a copy already shows keeps that
                    // copy's thumbnail and id, so what draws from the
                    // thumbnail — the queue row, the card, a wall cell —
                    // keeps the picture it has (`Art::sharpened`).
                    let copy = if small { None } else { self.art.get_mut(&file).and_then(Option::take) };
                    let art = match (art, copy) {
                        (Some(original), Some(copy)) => Some(copy.sharpened(original)),
                        (art, _) => art,
                    };
                    let (queue, now_playing, view) = (&self.queue, self.now_playing.as_ref(), &self.art_on_view);
                    let evicted = file_answer(&mut self.art, &mut self.art_order, file, art, || {
                        pinned_art(queue, now_playing, view)
                    });
                    evicted
                        .into_iter()
                        .filter_map(|(name, value)| {
                            self.art_small.remove(&name);
                            withdrawal(name, value)
                        })
                        .collect()
                } else if !small && self.art.get(&file).is_some_and(|held| held.is_some()) {
                    // The original failed where a small copy stands: keep
                    // showing that, and the next start past its rung asks
                    // again.
                    self.art_small.insert(file.clone());
                    climb(&mut self.art_retry, file);
                    Vec::new()
                } else {
                    self.art_small.remove(&file);
                    give_back(&mut self.art, &mut self.art_order, &mut self.art_retry, file);
                    Vec::new()
                }
            }
            // Same rule, and here it is the whole point: a shape asked for
            // ahead of the track lands while something else is still
            // playing, and is filed for when it starts.
            Event::Waveform { filepath, bars, settled } => {
                // The slot was claimed when the question went out, so that
                // nothing asks twice. An unanswered question has to give it
                // back — otherwise one dropped connection is the last word
                // on that track for the rest of the session.
                if settled {
                    self.waveform_retry.remove(&filepath);
                    let next = self.prefetch_row();
                    let (queue, now_playing) = (&self.queue, self.now_playing.as_ref());
                    file_answer(&mut self.waveforms, &mut self.waveform_order, filepath, bars, || {
                        pinned_shapes(now_playing, next.and_then(|at| queue.items.get(at)))
                    });
                } else {
                    give_back(&mut self.waveforms, &mut self.waveform_order, &mut self.waveform_retry, filepath);
                }
                Vec::new()
            }
            Event::PlaylistSaved { name, count } => self.consume_playlist_saved(name, count),
            Event::PlaylistCreated | Event::PlaylistRenamed | Event::PlaylistDeleted => {
                self.consume_playlist_changed()
            }
            Event::Rated { filepath, rating, seq, error } => self.consume_rated(filepath, rating, seq, error),
            Event::AddedToPlaylist { playlist, error } => self.consume_added_to_playlist(playlist, error),
            Event::TrackInfo { filepath, track } => {
                // An untagged song's Keep a copy window learns its tags too
                // (keep-a-copy spec §6.3).
                let keep = match track.as_deref() {
                    Some(block) if block.filepath == filepath => self.keep_track_info_landed(block),
                    _ => Vec::new(),
                };
                self.consume_track_info(filepath, track.map(|t| *t));
                keep
            }
            Event::PlaylistNames { names } => {
                self.playlist_names = names.map_or(PlaylistNames::Failed, PlaylistNames::Listed);
                Vec::new()
            }
            Event::SearchResults { query, results, generation } => {
                if generation != self.session_gen {
                    return Vec::new();
                }
                // Replies can pass each other now that each answers on its
                // own thread; only the search still standing in the box is
                // the one anybody is waiting for — and only its first
                // answer: the same words asked twice answer twice, and the
                // second would put the user back at the menu out of the
                // class he had opened. Not asked whether the search is out:
                // one an older ask of its words called failed still lands.
                if self.searched() != Some(query.as_str()) || self.search_hits.is_some() {
                    return Vec::new();
                }
                self.search_out = false;
                // Kept whole. Flattening the three track classes into one list
                // and counting the other two into a sentence was throwing the
                // artist and album hits away entirely -- the server found
                // them, we said how many, and no key reached them.
                let total: usize = search_counts(&results).iter().sum();
                self.search_summary = Some(match total {
                    1 => "1 match".to_string(),
                    n => format!("{n} matches"),
                });
                self.search_hits = Some(results);
                self.search_stack.restart();
                self.search.trail.clear();
                self.search.set(self.search_root_entries());
                self.message = None;
                Vec::new()
            }
            // A failure of a search nobody waits for says nothing. The one
            // waited for ends its own wait and says why, and leaves every
            // other ask still out as it was.
            Event::SearchFailed { query, generation, why } => {
                if generation == self.session_gen && self.search_out && self.searched() == Some(query.as_str()) {
                    self.search_out = false;
                    self.search.loading = false;
                    self.error(why);
                }
                Vec::new()
            }
            // Every tunnel the worker holds, coming up, going down, changing
            // state or path: the registry, and the session waiting on one.
            event @ (Event::TunnelUp { .. }
            | Event::TunnelFailed { .. }
            | Event::TunnelClosed { .. }
            | Event::TunnelStatus { .. }
            | Event::TunnelPath { .. }) => self.consume_tunnel(event),
            Event::Reachable { server, reachable } => self.probe_answered(&server, reachable),
            Event::DirectAccess { parent, id, answer } => self.consume_direct(&parent, id, answer),
            Event::Retargeted { identity, server, token } => {
                self.moves_out = self.moves_out.saturating_sub(1);
                self.path_came_up();
                // Not while a Connect is out: the move was asked before the
                // session was left and taken up again, and the Connect says
                // where it goes now.
                if self.connected && crate::config::same_server(&identity, &self.session.server_id) {
                    self.session.server = server;
                    self.session.token = token;
                    return self.access_renewed();
                }
                Vec::new()
            }
            Event::RetargetFailed { identity, why, refused } => {
                self.moves_out = self.moves_out.saturating_sub(1);
                let what = self.server_name_of(&identity);
                // A 401's own words are the command line's.
                let says = match &refused {
                    Some(_) => t!("conn.not_renewed", server = what).to_string(),
                    None => format!("{what}: {why}"),
                };
                if let Some(guest) = refused {
                    self.refuse_ticket(&identity, &guest, false);
                }
                // The session keeps the transport it had; say why the move
                // did not happen. A room that waited for it is told the
                // reason alone: where it stays is what refused it.
                if crate::config::same_server(&identity, &self.session.server_id)
                    && (self.renewal_coming() || !self.end_lapsed_waits(&says))
                {
                    self.info(format!("{what}: {why} — staying on the current path"));
                }
                Vec::new()
            }
            Event::FederationPeers { parent, peers } => match peers {
                Some(peers) => {
                    // Keep a copy's ways in stand only for a connected
                    // server its parent still lists (keep-a-copy spec §3.1).
                    self.keep_peers_listed(&parent, peers.iter().map(|p| p.id).collect());
                    vec![Effect::SavePeers {
                        parent,
                        listed: peers.into_iter().map(|p| (p.id, p.name)).collect(),
                    }]
                }
                None => Vec::new(),
            },
            Event::Error(e) => {
                self.connecting = false;
                self.connect.submitting = false;
                self.undo_browse();
                // A mood re-ask this error answers will never land: the
                // node goes back to the rows' own filter, so the strip names
                // what they carry and Done asks again.
                self.put_back_moods();
                self.error(e);
                Vec::new()
            }
        }
    }
}


// The keymap lives in `super::keymap` (audit #55); these imports keep
// the app's tests reading exactly as they did through `use super::*`.
use crate::tui::keymap::Keymap;
#[cfg(test)]
use crate::tui::keymap::{Key, ctrl, key};

/// Map a key press using the *default* bindings.
///
/// Test-only: the player reads `app.keymap`, which may have been rebound.
#[cfg(test)]
pub fn map_key(key: KeyEvent, mode: InputMode) -> Option<Action> {
    static DEFAULTS: std::sync::OnceLock<Keymap> = std::sync::OnceLock::new();
    DEFAULTS.get_or_init(Keymap::default).action(key, mode)
}


/// The App's hooks into the Peer recs room (peer-recs build plan §2.C):
/// each one reaches the room, and the room's answers never take the error
/// path.
#[cfg(test)]
mod peer_recs_wiring {
    use super::*;
    use crate::api::peer_recs_door::{PeerRecsCmd, PeerRecsEvent, RecsFailure};
    use crate::api::types::{Capabilities, DiscoveryPluginsResponse, PreviewResolveResponse, fixtures};
    use crate::clock::Instant;
    use peer_recs::previews::Slot;

    /// A connected session on a generation-3 server, with the room's visit
    /// open: the effects are its first asks.
    fn room() -> (App, Vec<Effect>) {
        let mut app = App::new(Some("http://localhost:3000".into()), None, None);
        app.connected = true;
        app.capabilities = Capabilities {
            discovery: true,
            discovery_p2p: true,
            discovery_taste: 3,
            discovery_p2p_peers: 1,
            discovery_plugins: true,
            ..Capabilities::default()
        };
        let effects = app.peer_recs_open(None);
        (app, effects)
    }

    /// The room's door asks among `effects`, with their generations.
    fn door(effects: &[Effect]) -> Vec<(u64, PeerRecsCmd)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Api(ApiCmd::PeerRecs { generation, cmd }) => Some((*generation, cmd.clone())),
                _ => None,
            })
            .collect()
    }

    fn land(app: &mut App, generation: u64, event: PeerRecsEvent) -> Vec<Effect> {
        app.apply_event(Event::PeerRecs { generation, event: Box::new(event) })
    }

    /// The batch's answer, landed on the ask R1 sent.
    fn batch(app: &mut App, opened: &[Effect]) -> (u64, PeerRecsEvent) {
        let (generation, seq) = door(opened)
            .into_iter()
            .find_map(|(generation, cmd)| match cmd {
                PeerRecsCmd::Taste { seq, .. } => Some((generation, seq)),
                _ => None,
            })
            .expect("the visit asks R1");
        let answer = PeerRecsEvent::Taste { seq, answer: Ok(Box::new(fixtures::taste("taste_all"))) };
        land(app, generation, answer.clone());
        (generation, answer)
    }

    /// The gate's answer: Deezer resolves previews.
    fn gate(app: &mut App, opened: &[Effect]) {
        let (generation, seq) = door(opened)
            .into_iter()
            .find_map(|(generation, cmd)| match cmd {
                PeerRecsCmd::Gate { seq } => Some((generation, seq)),
                _ => None,
            })
            .expect("the visit reads the gate");
        let listing: DiscoveryPluginsResponse = serde_json::from_value(serde_json::json!({
            "plugins": [{ "name": "deezer", "capabilities": ["preview"] }],
            "jobs": { "allowed": false }
        }))
        .unwrap();
        land(app, generation, PeerRecsEvent::Gate { seq, plugins: Ok(Box::new(listing)), destination: None });
    }

    #[test]
    fn a_server_switch_resets_the_room() {
        let (mut app, opened) = room();
        assert!(door(&opened).iter().all(|(generation, _)| *generation == app.session_gen));
        let (generation, answer) = batch(&mut app, &opened);
        assert_eq!(app.peer_recs_leads().len(), 12, "the batch is drawn");
        let visit = app.peer_recs_visit();
        app.shed_server_state();
        assert!(app.peer_recs_leads().is_empty(), "the old server's leads went with it");
        assert_ne!(app.peer_recs_visit(), visit, "a fresh visit");
        // The old server's answer, late, fills nothing.
        land(&mut app, generation, answer);
        assert!(app.peer_recs_leads().is_empty());
    }

    #[test]
    fn a_main_play_reaches_the_rooms_main_command_hook() {
        let (mut app, opened) = room();
        gate(&mut app, &opened);
        batch(&mut app, &opened);
        let pressed = app.peer_recs_press(0, Instant::now());
        let (generation, ticket) = door(&pressed)
            .into_iter()
            .find_map(|(generation, cmd)| match cmd {
                PeerRecsCmd::Preview { ticket, .. } => Some((generation, ticket)),
                _ => None,
            })
            .expect("the press resolves its lead");
        assert_eq!(app.peer_recs_slot(0), Slot::Busy);
        // Not every effect is a main command: the volume leaves the press.
        app.note_pending(&[Effect::Audio(AudioCmd::SetVolume(0.4))]);
        assert_eq!(app.peer_recs_slot(0), Slot::Busy);
        // Main's play, through the funnel every shell sends its effects by.
        let url = "http://localhost:3000/media/Music/a.mp3".to_string();
        app.note_pending(&[Effect::Audio(AudioCmd::Play { url, duration_hint: None })]);
        assert_eq!(app.peer_recs_slot(0), Slot::Idle, "the press only resolving is cancelled");
        // Its answer still lands, and plays nothing.
        let deezer: PreviewResolveResponse = serde_json::from_value(fixtures::preview("preview_deezer")).unwrap();
        let answer = Ok(deezer.into_preview().map(Box::new));
        let answered = land(&mut app, generation, PeerRecsEvent::Preview { ticket, answer });
        assert!(
            !answered.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::AsidePlay { .. }))),
            "{answered:?}"
        );
    }

    #[test]
    fn a_peer_recs_event_reaches_the_room_not_the_error_path() {
        let (mut app, opened) = room();
        let (generation, poll) = door(&opened)
            .into_iter()
            .find_map(|(generation, cmd)| match cmd {
                PeerRecsCmd::Peers { poll } => Some((generation, poll)),
                _ => None,
            })
            .expect("the visit polls the shelf");
        // Another pane's wait, which an `Event::Error` would end.
        app.files.loading = true;
        land(&mut app, generation, PeerRecsEvent::Peers { poll, answer: Ok(Box::new(fixtures::peers("peers_admin"))) });
        assert!(app.peer_recs_strip().drawn, "the room took its strip");
        assert!(app.files.loading, "no other wait was let go");
        // A failure stays in the room too: its own pane, nothing else.
        let seq = door(&opened)
            .into_iter()
            .find_map(|(_, cmd)| match cmd {
                PeerRecsCmd::Taste { seq, .. } => Some(seq),
                _ => None,
            })
            .expect("R1");
        land(&mut app, generation, PeerRecsEvent::Taste { seq, answer: Err(RecsFailure::Failed) });
        assert_eq!(app.peer_recs_pane(), peer_recs::rules::RecsPane::TryAgain);
        assert!(app.files.loading, "the room's failure is not an error");
        // Whereas an error is everyone's.
        app.apply_event(Event::Error("boom".into()));
        assert!(!app.files.loading);
    }
}

#[cfg(test)]
mod tests;
