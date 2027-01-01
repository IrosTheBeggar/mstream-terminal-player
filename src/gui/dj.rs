//! Auto DJ in the GUI shell (docs/ux-contracts/auto-dj.md): the room, a
//! Library nav room under TOOLS — one row per setting, each opening one
//! sheet (clauses 40–59, re-laid 2026-11-10 from the record's rebuilt
//! screen, and 2026-11-17 into how the session runs, FILTERS and MATCH,
//! with Sonic similarity's two sub-rows indented under it) — the opening
//! question as a kit modal (clause 2), the opening-song banner (clause 4),
//! the empty queue's openers (clause 16), quick config over the bar, and
//! the Seeds sheet with its library pick (clauses 64–66). The bar's
//! `auto-dj` toggle and `A` ride the shared App's toggle (entry point 1);
//! every edit here goes through the App's [`DjEdit`], so both shells change
//! one model.
//!
//! The room never scrolls. Start / Stop is the status; a row is a name, its
//! value at one right edge — DIM for Any, Off and how the session runs, OK
//! while it shapes the picks, GOLD with `!` when a running session had to
//! drop it — and `▸` (a sheet) or `▾` (a list, where a pick applies at
//! once). A setting the server can't do keeps its place, DIM, with its
//! reason where the value would be; a sub-row whose parent is off rests in
//! place, DIM, with no reason. The sheets are [`sheets`] and [`seeds`]; the
//! bar's split button opens [`quick`].

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use rust_i18n::t;

use crate::api::types::{MoodFilter, Track};
use crate::config;
use crate::dj::{self, EmptyQueueStart, GenreMode};
use crate::kit::theme::{legacy_conhost, th};
use crate::kit::{ListView, cursor_ring, dim, warned, width, wrap_whole};
use crate::tui::app::{Action, Capture, DjEdit, DjGate, SeedList};
use crate::tui::worker::DjNote;

use super::{Act, DJ_NAV, Gui, Screen, accent, bright_bold, put, sel, text_button};

// Quick config's view is the window's chrome's too (src/gui/chrome.rs).
#[cfg(feature = "window")]
pub(crate) mod egui_view;
pub(crate) mod quick;
mod seeds;
mod sheets;

pub(crate) use quick::QuickAct;
pub(crate) use seeds::{SeedsAct, returned as seeds_returned};
pub(crate) use sheets::{Sheet, SheetAct, border_title_value};

/// The rows' cells across: a name, its value ending two cells before the
/// last, the chevron on the last — the room's width at a hundred columns
/// with the queue open, as the canvas drew it. In a wider room the rows
/// take up to a fifth more, and past that the block stands centred in the
/// room rather than at its left (the owner's call, 2026-11-10).
const ROW_W: u16 = 47;
const ROW_W_MAX: u16 = ROW_W + ROW_W / 5;
/// The opening question's cells across (the sheets' width).
const CHOOSER_W: u16 = 66;

// ── State ───────────────────────────────────────────────────────────────────

/// The room's own state: what the App does not hold because only this shell
/// needs it.
#[derive(Debug, Default)]
pub(crate) struct DjUi {
    /// The keyboard's hand: `None` is stowed (the kit's resting state).
    pub cursor: Option<Item>,
    /// First song's list, when it is down: the row its cursor is on, and
    /// the row of the room it hangs from (set by the room's draw).
    pub first: Option<usize>,
    first_anchor: Option<Rect>,
    /// The open sheet: its draft, and the keyboard's hand in it.
    pub sheet: Option<sheets::Open>,
    /// Quick config, when it is up over the bar.
    pub quick: Option<quick::Quick>,
    /// The empty queue's Recently played list, when it is down: its cursor
    /// row, and where it hangs (set at the panel's place in the draw).
    pub recent: Option<usize>,
    recent_anchor: Option<Rect>,
    /// Whether this emptiness of the armed queue has asked for the songs
    /// played last — once each time the queue runs out.
    recent_asked: bool,
    /// The open sheet's list window: Genres' genres, Play from's servers
    /// and folders, the Seeds sheet's lists.
    pub list: ListView,
    /// The Seeds sheet, when it is up (clause 64).
    pub seeds: Option<seeds::SeedsUi>,
    /// Add song's pick is armed: whether the sheet's hand was shown when
    /// it was pressed, for the sheet that comes back (clause 65).
    pub seeds_back: Option<bool>,
}

impl DjUi {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

/// A row of the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    PlayFrom,
    FirstSong,
    Batch,
    Sonic,
    /// Learn from skips: a switch indented under Sonic similarity, its
    /// line under it (clause 59).
    Learn,
    /// The way to the Seeds sheet, indented under Sonic similarity.
    Seeds,
    Smart,
    Genres,
    Rating,
    Length,
    Beat,
    Harmonic,
    SkipWords,
    Cooldown,
}

/// How the session runs; what every pick is filtered by; what it is
/// matched to (E-AutoDJ, the record's FILTERS and MATCH).
const SESSION: [Row; 4] = [Row::PlayFrom, Row::FirstSong, Row::Batch, Row::Cooldown];
const FILTERS: [Row; 5] = [Row::Smart, Row::Genres, Row::Rating, Row::Length, Row::SkipWords];
const MATCH: [Row; 5] = [Row::Sonic, Row::Learn, Row::Seeds, Row::Beat, Row::Harmonic];

/// Whether a row stands indented under its parent: Sonic similarity's two.
fn sub_row(row: Row) -> bool {
    matches!(row, Row::Learn | Row::Seeds)
}

/// A control the keyboard's hand can rest on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    /// `Preview picks ▸`, on the title row.
    Preview,
    /// Start / Stop.
    Toggle,
    Row(Row),
}

/// How a value reads: for Any, Off or a session setting; while it shapes
/// the picks; when a running session had to drop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Neutral,
    Active,
    Warning,
}

impl Tone {
    pub(crate) fn style(self) -> Style {
        match self {
            Tone::Neutral => dim(),
            Tone::Active => Style::default().fg(th().ok),
            Tone::Warning => Style::default().fg(th().gold),
        }
    }
}

/// What a press on a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `▸`: its sheet.
    Sheet,
    /// `▾`: its list, where a pick applies at once.
    List,
    /// A switch: Harmonic mixing, Learn from skips.
    Switch(bool),
    /// Nothing: the server can't do it, and the value is the reason.
    Gated,
}

/// A row as it stands right now.
struct RowView {
    label: String,
    value: String,
    tone: Tone,
    kind: Kind,
    /// The reason in a sentence, where the kit's tooltip has one to give.
    tip: Option<String>,
    /// At rest in its place, DIM whole: no click, no stop, no reason — a
    /// sub-row while sonic similarity is off or blocked (E-SonicOff), and
    /// Learn from skips where the server takes no negatives.
    inert: bool,
}

// ── Servers ─────────────────────────────────────────────────────────────────

/// A saved server Play from offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickServer {
    pub id: String,
    pub label: String,
    pub peer: bool,
    /// The one the rows are about: the DJ's while it runs, else Start's.
    pub current: bool,
}

/// A server's name without the scheme: "music.home.arpa",
/// "laptop.local:3000". A peer's is already a name.
pub(crate) fn short_name(name: &str) -> String {
    name.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string()
}

/// Every selectable saved server, grouped — a peer right under the parent
/// it is reached through — with the rows' own marked.
pub(crate) fn pickable_servers(gui: &Gui) -> Vec<PickServer> {
    let target = gui.app.dj_library_target();
    let servers = &gui.config.servers;
    config::grouped_order(servers)
        .into_iter()
        .filter_map(|i| {
            let entry = &servers[i];
            if !config::selectable(entry) {
                return None;
            }
            let label = match &entry.peer {
                Some(peer) => peer.name.clone(),
                None => short_name(&config::display_name(entry)),
            };
            Some(PickServer {
                id: entry.url.clone(),
                label,
                peer: entry.peer.is_some(),
                current: target.as_deref().is_some_and(|t| config::same_server(t, &entry.url)),
            })
        })
        .collect()
}

/// The libraries of the server the rows are about, once it has said.
pub(crate) fn libraries(gui: &Gui) -> Vec<String> {
    gui.app.dj_info.as_ref().map(|info| info.libraries.clone()).unwrap_or_default()
}

/// The name of the server the rows are about.
pub(crate) fn target_name(gui: &Gui) -> String {
    match gui.app.dj_library_target() {
        Some(id) => short_name(&gui.app.server_name_of(&id)),
        None => String::new(),
    }
}

/// Whether Play from has anything to choose: another server, or a second
/// library of this one (the record's rule — the row is not drawn for a
/// choice of one).
fn shows_play_from(gui: &Gui) -> bool {
    pickable_servers(gui).len() > 1 || libraries(gui).len() > 1
}

// ── Words ───────────────────────────────────────────────────────────────────

/// "{n} songs" in the locale's plural form: the record's ICU plural, by
/// hand, for the two languages here with more than one plural.
pub(crate) fn songs_words(count: u32) -> String {
    let locale = rust_i18n::locale();
    let lang: &str = &locale;
    let few_many = |n: u32| (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
    let form = match &lang[..lang.len().min(2)] {
        "pl" if count == 1 => "one",
        "pl" if few_many(count) => "few",
        "pl" => "many",
        "ru" if count % 10 == 1 && count % 100 != 11 => "one",
        "ru" if few_many(count) => "few",
        "ru" => "many",
        "ja" | "zh" => "other",
        _ if count == 1 => "one",
        _ => "other",
    };
    match form {
        "one" => t!("gui.dj.songs_one", count = count),
        "few" => t!("gui.dj.songs_few", count = count),
        "many" => t!("gui.dj.songs_many", count = count),
        _ => t!("gui.dj.songs_other", count = count),
    }
    .to_string()
}

/// Why the server can't do a row, in the record's few words.
pub(crate) fn gate_words(gate: DjGate) -> String {
    match gate {
        DjGate::NeedsServer(floor) => t!("gui.dj.needs_server", version = dj::floor_label(floor)),
        DjGate::DiscoveryOff => t!("gui.dj.discovery_off"),
        DjGate::StillScanning => t!("gui.dj.still_scanning"),
        DjGate::NoMoodData => t!("gui.dj.no_mood_data"),
        DjGate::NotOnPeers => t!("gui.dj.not_on_peers"),
    }
    .to_string()
}

fn any_words() -> String {
    t!("gui.dj.any_value").to_string()
}

fn off_words() -> String {
    t!("gui.dj.value_off").to_string()
}

pub(crate) fn first_words(choice: EmptyQueueStart) -> String {
    match choice {
        EmptyQueueStart::Ask => t!("gui.dj.ask"),
        EmptyQueueStart::Random => t!("gui.dj.first_random"),
        EmptyQueueStart::Pick => t!("gui.dj.first_choose"),
        EmptyQueueStart::Recent => t!("gui.dj.first_recent"),
    }
    .to_string()
}

pub(crate) fn sonic_value(on: bool, pct: u32) -> (String, Tone) {
    if on { (t!("gui.dj.percent", pct = pct).to_string(), Tone::Active) } else { (off_words(), Tone::Neutral) }
}

/// Why a running session is picking without the pool, in a few words.
pub(crate) fn drop_words(note: &DjNote) -> Option<String> {
    match note {
        DjNote::SonicRange => Some(t!("gui.dj.too_strict").to_string()),
        DjNote::SonicUnscanned => Some(t!("gui.dj.still_scanning").to_string()),
        DjNote::PreviewFailed(_) => None,
    }
}

/// The dropped pool of the running session, while there is one to name.
pub(crate) fn sonic_drop(gui: &Gui) -> Option<String> {
    let app = &gui.app;
    app.lane.sonic_drop.as_ref().filter(|_| app.dj_armed() && app.dj.sonic).and_then(drop_words)
}

pub(crate) fn moods_value(filter: MoodFilter) -> (String, Tone) {
    if filter.is_empty() {
        return (any_words(), Tone::Neutral);
    }
    let words: String =
        super::moods::strip_run(filter, &rust_i18n::locale()).into_iter().map(|(text, _)| text).collect();
    (words, Tone::Active)
}

/// A genre rule in words — sorted, so the same genres read the same
/// whatever order they were ticked in.
pub(crate) fn genres_value(mode: GenreMode, genres: &[String]) -> (String, Tone) {
    if genres.is_empty() {
        return (any_words(), Tone::Neutral);
    }
    let mut sorted: Vec<&str> = genres.iter().map(String::as_str).collect();
    sorted.sort_by_key(|g| g.to_lowercase());
    let list = sorted.join(" · ");
    let words = match mode {
        GenreMode::Whitelist => list,
        GenreMode::Blacklist => t!("gui.dj.genres_skip_value", genres = list).to_string(),
    };
    (words, Tone::Active)
}

/// A rating on the server's half-star 1–10 scale, in stars: 7 is "3.5★+".
pub(crate) fn rating_value(rating: u32) -> (String, Tone) {
    if rating == 0 {
        return (any_words(), Tone::Neutral);
    }
    let stars = if rating % 2 == 0 { format!("{}", rating / 2) } else { format!("{:.1}", f64::from(rating) / 2.0) };
    let words = t!("gui.dj.rating_value", stars = stars).to_string();
    (if legacy_conhost() { words.replace('★', "*") } else { words }, Tone::Active)
}

pub(crate) fn length_value(min: Option<u32>, max: Option<u32>) -> (String, Tone) {
    let words = match (min, max) {
        (None, None) => return (any_words(), Tone::Neutral),
        (Some(min), None) => t!("gui.dj.length_from", min = dj::fmt_length(min)),
        (None, Some(max)) => t!("gui.dj.length_upto", max = dj::fmt_length(max)),
        (Some(min), Some(max)) => t!("gui.dj.length_window", min = dj::fmt_length(min), max = dj::fmt_length(max)),
    };
    (words.to_string(), Tone::Active)
}

pub(crate) fn tempo_value(on: bool, tolerance: u32) -> (String, Tone) {
    if on { (t!("gui.dj.tolerance_value", bpm = tolerance).to_string(), Tone::Active) } else { (off_words(), Tone::Neutral) }
}

pub(crate) fn words_value(words: &[String]) -> (String, Tone) {
    if words.is_empty() { (off_words(), Tone::Neutral) } else { (words.join(" · "), Tone::Active) }
}

pub(crate) fn cooldown_value(artists: u32) -> (String, Tone) {
    if artists == 0 {
        (off_words(), Tone::Neutral)
    } else {
        (t!("gui.dj.cooldown_value", count = artists).to_string(), Tone::Active)
    }
}

fn row_label(row: Row) -> String {
    match row {
        Row::PlayFrom => t!("gui.dj.play_from"),
        Row::FirstSong => t!("gui.dj.first_song"),
        Row::Batch => t!("gui.dj.batch"),
        Row::Sonic => t!("gui.dj.sonic"),
        Row::Learn => t!("gui.dj.learn_skips"),
        Row::Seeds => t!("gui.dj.seeds"),
        Row::Smart => t!("gui.dj.smart"),
        Row::Genres => t!("gui.dj.genres"),
        Row::Rating => t!("gui.dj.rating_row"),
        Row::Length => t!("gui.dj.length_row"),
        Row::Beat => t!("gui.dj.beat"),
        Row::Harmonic => t!("gui.dj.harmonic"),
        Row::SkipWords => t!("gui.dj.skip_words"),
        Row::Cooldown => t!("gui.dj.cooldown"),
    }
    .to_string()
}

/// Whether Sonic similarity's sub-rows answer: it is on, and the server can
/// do it (clause 59).
fn sub_live(gui: &Gui) -> bool {
    gui.app.dj.sonic && gui.app.dj_sonic_gate().is_none()
}

/// Learn from skips' line (clause 59): "Needs a newer server", one line,
/// once the server has said it takes no negatives; else its subtext,
/// wrapped under the name — at most three lines. While nobody knows yet,
/// the switch rests under its usual line.
fn learn_lines(gui: &Gui, w: u16) -> Vec<String> {
    let room = w.saturating_sub(4) as usize;
    if sub_live(gui) && gui.app.dj_lacks_negatives() {
        return vec![super::bar::clip(&t!("gui.dj.needs_newer_server"), room).into_owned()];
    }
    wrap_whole(&t!("gui.dj.learn_skips_sub"), room).into_iter().take(3).collect()
}

/// A row as it stands: its value in its tone, or the reason the server
/// can't do it (the version gates, the peer's missing stars, the sonic
/// row's three reasons — clauses 36, 43, 46, 50) — or, a sub-row, at rest
/// while its parent is (clause 59).
fn row_view(gui: &Gui, row: Row) -> RowView {
    let app = &gui.app;
    let s = &app.dj;
    let label = row_label(row);
    let sheet = |(value, tone): (String, Tone)| RowView {
        label: label.clone(),
        value,
        tone,
        kind: Kind::Sheet,
        tip: None,
        inert: false,
    };
    let gated = |gate: DjGate, tip: Option<String>| RowView {
        label: label.clone(),
        value: gate_words(gate),
        tone: Tone::Neutral,
        kind: Kind::Gated,
        tip,
        inert: false,
    };
    match row {
        Row::PlayFrom => sheet((target_name(gui), Tone::Neutral)),
        Row::FirstSong => RowView { kind: Kind::List, ..sheet((first_words(s.empty_queue), Tone::Neutral)) },
        Row::Batch => match app.dj_floor_gate(dj::FLOOR_BATCH) {
            Some(gate) => gated(gate, None),
            None => sheet((songs_words(s.songs_per_fetch), Tone::Neutral)),
        },
        Row::Sonic => {
            if let Some(gate) = app.dj_sonic_gate() {
                return gated(gate, app.dj_sonic_reason());
            }
            match sonic_drop(gui) {
                Some(why) => sheet((why, Tone::Warning)),
                None => sheet(sonic_value(s.sonic, (s.sonic_min_similarity * 100.0).round() as u32)),
            }
        }
        // The switch answers only where the server takes negatives
        // (clause 23); the way to the seeds wherever sonic does.
        Row::Learn => RowView {
            kind: Kind::Switch(s.learn_from_skips),
            inert: !(sub_live(gui) && app.dj_takes_negatives()),
            ..sheet((String::new(), Tone::Neutral))
        },
        Row::Seeds => RowView { inert: !sub_live(gui), ..sheet((String::new(), Tone::Neutral)) },
        Row::Smart => match app.dj_mood_gate() {
            Some(gate) => gated(gate, None),
            None => sheet(moods_value(s.moods)),
        },
        Row::Genres => match app.dj_floor_gate(dj::FLOOR_FILTERS) {
            Some(gate) => gated(gate, None),
            None => {
                let library = app.dj_library();
                let none = Vec::new();
                sheet(genres_value(library.genre_mode, if library.genre_filter { &library.genres } else { &none }))
            }
        },
        Row::Rating => {
            if app.dj_target_is_peer() {
                return gated(DjGate::NotOnPeers, None);
            }
            sheet(rating_value(app.dj_library().min_rating))
        }
        Row::Length => match app.dj_floor_gate(dj::FLOOR_LENGTH) {
            Some(gate) => gated(gate, None),
            None => {
                let (min, max) = s.length_bounds().unwrap_or((None, None));
                sheet(length_value(min, max))
            }
        },
        Row::Beat => match app.dj_floor_gate(dj::FLOOR_FILTERS) {
            Some(gate) => gated(gate, None),
            None => sheet(tempo_value(s.bpm, s.bpm_tolerance)),
        },
        Row::Harmonic => match app.dj_floor_gate(dj::FLOOR_FILTERS) {
            Some(gate) => gated(gate, None),
            None => RowView { kind: Kind::Switch(s.harmonic), ..sheet((String::new(), Tone::Neutral)) },
        },
        Row::SkipWords => {
            let none = Vec::new();
            sheet(words_value(if s.keyword_filter { &s.keywords } else { &none }))
        }
        Row::Cooldown => sheet(cooldown_value(s.artist_cooldown)),
    }
}

// ── Layout ──────────────────────────────────────────────────────────────────

/// What the room's height affords beyond its rows (the canvas's "The
/// floor", clause 54): the spare rows come back by priority, each whole or
/// not at all, skipping what does not fit — Learn from skips' line; Start /
/// Stop as the 3-row frame; the blank row before FILTERS, then before
/// MATCH; a blank under the frame, then over it. Without the frame, Start
/// is the kit's one-row slab on the title row. Where even the rows cannot
/// all stand, the two headers fold first, and their gaps with them.
/// Nothing ever scrolls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Layout {
    tall: bool,
    blank_title: bool,
    blank_button: bool,
    gap_filters: bool,
    gap_match: bool,
    headers: bool,
    /// The rows Learn from skips' line takes under it: all of them, or none.
    learn_lines: u16,
}

fn layout(rows: u16, play_from: bool, learn_lines: u16) -> Layout {
    // The title, the session's rows, two headers, five filters and five
    // matches; folded, the headers' two are given back.
    let base = 16 + u16::from(play_from);
    let headers = rows >= base;
    let mut spare = rows.saturating_sub(if headers { base } else { base - 2 });
    let mut take = |n: u16| {
        let fits = n > 0 && n <= spare;
        if fits {
            spare -= n;
        }
        fits
    };
    let mut l = Layout { headers, ..Layout::default() };
    if take(learn_lines) {
        l.learn_lines = learn_lines;
    }
    l.tall = take(3);
    l.gap_filters = headers && take(1);
    l.gap_match = headers && take(1);
    l.blank_button = l.tall && take(1);
    l.blank_title = l.tall && take(1);
    l
}

/// Every control of the room in its reading order, drawn or not.
fn order() -> Vec<Item> {
    let rows = SESSION.into_iter().chain(FILTERS).chain(MATCH).map(Item::Row);
    [Item::Preview, Item::Toggle].into_iter().chain(rows).collect()
}

/// The controls the keyboard walks: the title row's, Start / Stop, and the
/// rows drawn that answer — not one the server can't do, not one at rest.
fn items(gui: &Gui) -> Vec<Item> {
    let play_from = shows_play_from(gui);
    order()
        .into_iter()
        .filter(|item| match *item {
            Item::Row(Row::PlayFrom) if !play_from => false,
            Item::Row(row) => {
                let view = row_view(gui, row);
                view.kind != Kind::Gated && !view.inert
            }
            Item::Preview | Item::Toggle => true,
        })
        .collect()
}

/// The first control of `ahead` that answers.
fn first_live<'a>(mut ahead: impl Iterator<Item = &'a Item>, items: &[Item]) -> Option<Item> {
    ahead.find(|item| items.contains(item)).copied()
}

/// Where the keyboard's hand stands: on its control while that answers;
/// else on the nearest one above that does — a sub-row gone to rest under
/// it (sonic switched off, a stop that let the server's answer go) hands
/// it to Sonic similarity, as quick config's does — else below.
fn settled(gui: &Gui) -> Option<Item> {
    let at = gui.dj.cursor?;
    let items = items(gui);
    if items.contains(&at) {
        return Some(at);
    }
    let order = order();
    let i = order.iter().position(|item| *item == at).unwrap_or(0);
    first_live(order[..i].iter().rev(), &items).or_else(|| first_live(order[i + 1..].iter(), &items))
}

// ── The room ────────────────────────────────────────────────────────────────

/// The nav's Auto DJ row (entry point 2): the room opens with its cursor
/// stowed and, with the DJ off, asks Play from's server what it offers so
/// the rows fit it (clause 50). The hub calls this from `Act::Nav`.
pub(crate) fn open_room(gui: &mut Gui) {
    gui.dj.cursor = None;
    gui.dj.first = None;
    let effects = gui.app.dj_room_opened();
    gui.pend(effects);
}

/// A session (re)connected (the frame's Connected arm): with the DJ off,
/// the App let go of what the rows knew — the old server's — so the room,
/// or a layer of the DJ's up over any room, asks Play from's server now, as
/// the room does on opening (clause 50); else Learn from skips and Less
/// like rest until the room is entered again. A DJ that runs probes its
/// own server.
pub(crate) fn reopen(gui: &mut Gui) {
    if gui.active == DJ_NAV || modal_open(gui) {
        let effects = gui.app.dj_room_opened();
        gui.pend(effects);
    }
}

/// Whether one of the DJ's layers owns the pointer and keyboard: the
/// opening question, a sheet, the Seeds sheet, First song's list, quick
/// config, or the empty queue's list.
pub(crate) fn modal_open(gui: &Gui) -> bool {
    gui.app.dj_chooser.is_some()
        || gui.dj.sheet.is_some()
        || gui.dj.seeds.is_some()
        || gui.dj.first.is_some()
        || gui.dj.quick.is_some()
        || gui.dj.recent.is_some()
        || super::moods::dj_open(gui)
}

/// Whether one of the DJ's layers that dims the window is up: the opening
/// question, a sheet, the Seeds sheet or Smart filters, each drawn over any
/// screen. First song's list, the empty queue's list and quick config hang
/// from their controls and lay no scrim (Q-S3-3 b).
pub(crate) fn dims(gui: &Gui) -> bool {
    gui.app.dj_chooser.is_some() || gui.dj.sheet.is_some() || gui.dj.seeds.is_some() || super::moods::dj_open(gui)
}

/// Whether the room is the Library's active one — a nav room, so the
/// Now Playing screen over it counts as away.
fn in_room(gui: &Gui) -> bool {
    gui.screen == Screen::Library && gui.active == DJ_NAV
}

fn down_glyph() -> &'static str {
    if legacy_conhost() { "v" } else { "▾" }
}

/// The room (clauses 40–59, E-AutoDJ): the name, `Preview picks ▸` at the
/// right; Start / Stop; then how the session runs, FILTERS — what every
/// pick is filtered by — and MATCH, what it is matched to, Sonic
/// similarity's two sub-rows under it. A nav room has no way back — the nav
/// column is right there.
pub(crate) fn draw_room(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    // The hand off a row gone to rest under it, so its slab — and the tips
    // line, drawn after the room — stand on a control that answers.
    gui.dj.cursor = settled(gui);
    // The block: the room's width up to the rows' most, centred in what
    // is left over.
    let w = content.width.min(ROW_W_MAX);
    let x = content.x + (content.width - w) / 2;
    let (right, bottom) = (x + w, content.bottom());
    let play_from = shows_play_from(gui);
    let learn = learn_lines(gui, w);
    let lay = layout(content.height, play_from, learn.len() as u16);
    let mut y = content.y;
    gui.dj.first_anchor = None;

    put(frame, x, y, &t!("gui.dj.title"), Style::default().add_modifier(Modifier::BOLD));
    let preview_end = if lay.tall { right } else { draw_slab(frame, gui, right, y).saturating_sub(2) };
    draw_preview(frame, gui, preview_end, y);
    y += 1;
    if lay.tall {
        y += u16::from(lay.blank_title);
        draw_button(frame, gui, Rect { x, y, width: w, height: 3 });
        y += 3 + u16::from(lay.blank_button);
    }
    let header = |key: &str| lay.headers.then(|| t!(key).to_uppercase());
    let groups: [(Option<String>, bool, &[Row]); 3] = [
        (None, false, &SESSION),
        (header("gui.dj.group_filters"), lay.gap_filters, &FILTERS),
        (header("gui.dj.group_match"), lay.gap_match, &MATCH),
    ];
    for (header, gap, rows) in groups {
        y += u16::from(gap);
        if let Some(header) = header {
            if y >= bottom {
                return;
            }
            put(frame, x, y, &super::bar::clip(&header, w as usize), dim());
            y += 1;
        }
        for &row in rows {
            if row == Row::PlayFrom && !play_from {
                continue;
            }
            if y >= bottom {
                return;
            }
            let rect = Rect { x, y, width: w, height: 1 };
            draw_row(frame, gui, rect, row);
            if row == Row::FirstSong {
                gui.dj.first_anchor = Some(rect);
            }
            y += 1;
            // Learn from skips' line, under its name, DIM whatever it says.
            if row == Row::Learn && lay.learn_lines > 0 {
                for line in &learn {
                    if y >= bottom {
                        return;
                    }
                    put(frame, x + 4, y, line, dim());
                    y += 1;
                }
            }
        }
    }
}

/// `Preview picks ▸`, ending at `end` on the title row (clause 53): a text
/// button; the word that says it is asking while the picks are out.
fn draw_preview(frame: &mut Frame, gui: &mut Gui, end: u16, y: u16) {
    if gui.app.dj_panel.sample_pending && gui.dj.sheet.is_none() {
        let words = t!("gui.dj.picking");
        put(frame, end.saturating_sub(width(&words) as u16), y, &words, accent());
        return;
    }
    let label = format!("{} {}", t!("gui.dj.preview"), super::forward_glyph());
    let lw = width(&label) as u16;
    let x = end.saturating_sub(lw);
    if gui.dj.cursor == Some(Item::Preview) {
        let rect = Rect { x, y, width: lw, height: 1 };
        put(frame, x, y, &label, accent().add_modifier(Modifier::BOLD));
        gui.ui.click(rect, Act::DjPreview);
    } else {
        text_button(frame, gui, x, y, &label, false, Act::DjPreview);
    }
}

fn start_label(armed: bool) -> String {
    if armed {
        t!("gui.dj.stop_short").to_string()
    } else {
        format!("{} {}", t!("gui.dj.start_short"), super::forward_glyph())
    }
}

/// Start, or the lit Stop (clause 40): the button is the status. A 3-row
/// frame the rows' width — the accent while off, the OK colour while the
/// DJ runs, never the destructive one — through the same toggle every
/// entry point uses.
fn draw_button(frame: &mut Frame, gui: &mut Gui, rect: Rect) {
    let armed = gui.app.dj_armed();
    let hover = gui.ui.hovers(rect);
    let color = match (hover, armed) {
        (true, _) => th().bright,
        (false, true) => th().ok,
        (false, false) => th().accent,
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(color));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let label = Span::styled(start_label(armed), Style::default().fg(color).add_modifier(Modifier::BOLD));
    frame.render_widget(Paragraph::new(label).alignment(Alignment::Center), inner);
    gui.ui.click(rect, Act::DjStartStop);
    if gui.dj.cursor == Some(Item::Toggle) && !hover {
        cursor_ring(frame, rect, Style::default().fg(th().bright).add_modifier(Modifier::BOLD));
    }
}

/// The same button where the room is short: the kit's one-row slab ending
/// at `right` on the title row. Returns its first cell.
fn draw_slab(frame: &mut Frame, gui: &mut Gui, right: u16, y: u16) -> u16 {
    let armed = gui.app.dj_armed();
    let label = format!(" {} ", start_label(armed));
    let lw = width(&label) as u16;
    let rect = Rect { x: right.saturating_sub(lw), y, width: lw, height: 1 };
    let lit = gui.ui.hovers(rect) || gui.dj.cursor == Some(Item::Toggle);
    let ground = match (lit, armed) {
        (true, _) => th().bright,
        (false, true) => th().ok,
        (false, false) => th().accent,
    };
    put(frame, rect.x, y, &label, Style::default().bg(ground).fg(th().on_accent).add_modifier(Modifier::BOLD));
    gui.ui.click(rect, Act::DjStartStop);
    rect.x
}

/// One row: its name, its value in its tone ending two cells before the
/// chevron, and `▸` or `▾`; the keyboard's hand as the accent slab; the
/// pointer brightening the name and the chevron. A row the server can't do
/// is DIM whole, takes no click, and says why where the value would be; a
/// row at rest is DIM whole too, takes no click, and says nothing. A
/// sub-row's name stands two cells in; its value and chevron do not move.
fn draw_row(frame: &mut Frame, gui: &mut Gui, rect: Rect, row: Row) {
    let view = row_view(gui, row);
    let gated = view.kind == Kind::Gated;
    let rests = gated || view.inert;
    let held = !rests && (gui.dj.cursor == Some(Item::Row(row)) || (row == Row::FirstSong && gui.dj.first.is_some()));
    let hover = !rests && !held && gui.ui.hovers(rect);
    if held {
        frame.render_widget(Block::default().style(sel()), rect);
    }
    let value_end = rect.right().saturating_sub(2);
    let indent: u16 = if sub_row(row) { 2 } else { 0 };
    // A reason never loses its words: where the two do not fit, the name
    // gives way — its row has not moved, so it is still found.
    let reason_w = if gated { width(&view.value) } else { 0 };
    let label_room =
        (rect.width as usize).saturating_sub(if gated { reason_w + 4 } else { 4 } + usize::from(indent));
    let label_w = width(&view.label).min(label_room) + usize::from(indent);
    match view.kind {
        Kind::Switch(on) => {
            let (check_on, check_off) = super::check_glyphs();
            let style = match (held, rests, on) {
                (true, _, _) => sel(),
                (false, false, true) => Style::default().fg(th().ok),
                (false, _, _) => dim(),
            };
            put(frame, value_end.saturating_sub(3), rect.y, if on { check_on } else { check_off }, style);
        }
        _ => {
            let room = (rect.width as usize).saturating_sub(label_w + 2 + 2);
            let words = if view.tone == Tone::Warning { warned(&view.value) } else { view.value.clone() };
            let shown = super::bar::clip(&words, room);
            let style = if held { sel() } else if view.inert { dim() } else { view.tone.style() };
            put(frame, value_end.saturating_sub(width(&shown) as u16), rect.y, &shown, style);
            // A value that did not fit says itself whole on a dwell, its words
            // alone: a tooltip has no mark (the 2026-12-01 ruling).
            if width(&words) > room && !rests {
                gui.ui.tip(rect, view.value.clone());
            }
        }
    }
    let label_style = match (rests, held, hover) {
        (true, _, _) => dim(),
        (false, true, _) => sel().add_modifier(Modifier::BOLD),
        (false, false, true) => bright_bold(),
        (false, false, false) => Style::default(),
    };
    put(frame, rect.x + indent, rect.y, &super::bar::clip(&view.label, label_room), label_style);
    let chevron = match view.kind {
        Kind::Sheet => Some(super::forward_glyph()),
        Kind::List => Some(down_glyph()),
        Kind::Switch(_) | Kind::Gated => None,
    };
    if let Some(chevron) = chevron {
        let style = match (held, hover) {
            (true, _) => sel(),
            (false, true) => bright_bold(),
            (false, false) => dim(),
        };
        put(frame, rect.right().saturating_sub(1), rect.y, chevron, style);
    }
    if !rests {
        gui.ui.click(rect, Act::DjRow(row));
    }
    if let Some(tip) = view.tip.filter(|_| !view.inert) {
        gui.ui.tip(rect, tip);
    }
}

// ── Layers ──────────────────────────────────────────────────────────────────

/// The DJ's layers, in the order they stack: First song's list, the empty
/// queue's list, quick config, a sheet, the Seeds sheet, the opening
/// question.
pub(crate) fn draw_modals(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    quick::settle_screen(gui);
    draw_first_list(frame, gui, area);
    // Where egui draws the empty queue's panel and the modal layer, the
    // list's slot here (src/gui/dj/egui_view.rs).
    if gui.faces.layers && gui.faces.middle {
        #[cfg(feature = "window")]
        recent_slot(gui);
    } else {
        draw_recent_list(frame, gui, area);
    }
    // Where egui draws quick config (src/gui/chrome.rs), its slot here.
    if gui.faces.quick {
        #[cfg(feature = "window")]
        super::chrome::quick_mark(gui);
    } else {
        quick::draw(frame, gui, area);
    }
    sheets::draw(frame, gui, area);
    seeds::draw(frame, gui, area);
    draw_chooser(frame, gui, area);
}

const FIRST: [EmptyQueueStart; 4] =
    [EmptyQueueStart::Ask, EmptyQueueStart::Random, EmptyQueueStart::Pick, EmptyQueueStart::Recent];

/// First song's list (the kit's Dropdown): hanging under its row, its last
/// cell under the chevron's; the current answer wears `•`, the keyboard's
/// cursor the accent slab; a pick applies and closes, and a click anywhere
/// else closes and keeps.
fn draw_first_list(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    let Some(cursor) = gui.dj.first else { return };
    let Some(anchor) = gui.dj.first_anchor.filter(|_| in_room(gui)) else {
        gui.dj.first = None;
        return;
    };
    gui.ui.click(area, Act::DjFirstClose);
    let words: Vec<String> = FIRST.iter().map(|choice| first_words(*choice)).collect();
    let inner_w = words.iter().map(|w| width(w)).max().unwrap_or(0) as u16 + 4;
    let w = (inner_w + 2).min(area.width);
    let h = FIRST.len() as u16 + 2;
    let rect = Rect {
        x: (anchor.right() + 1).saturating_sub(w).min(area.width.saturating_sub(w)),
        y: (anchor.y + 1).min(area.height.saturating_sub(h)),
        width: w,
        height: h,
    };
    gui.ui.overlay(rect);
    let inner = crate::kit::frame_at(frame, rect, th().accent);
    gui.ui.click(rect, Act::Guard);
    let now = gui.app.dj.empty_queue;
    for (i, (choice, word)) in FIRST.iter().zip(&words).enumerate() {
        let row = Rect { x: inner.x, y: inner.y + i as u16, width: inner.width, height: 1 };
        let held = i == cursor;
        let hover = gui.ui.hovers(row);
        if held {
            frame.render_widget(Block::default().style(sel()), row);
        }
        if *choice == now {
            put(frame, row.x + 1, row.y, super::bullet_glyph(), if held { sel() } else { accent() });
        }
        let style = match (held, hover) {
            (true, _) => sel().add_modifier(Modifier::BOLD),
            (false, true) => bright_bold(),
            (false, false) => Style::default(),
        };
        put(frame, row.x + 3, row.y, word, style);
        gui.ui.click(row, Act::DjFirst(*choice));
    }
}

/// A song as Recently played and the Seeds sheet name it: the title, then
/// the artist DIM.
pub(super) fn song_words(track: &crate::api::types::Track) -> (String, Option<String>) {
    let title = track.title_or_file().to_string();
    let artist = track.metadata.artist.clone().filter(|a| !a.trim().is_empty());
    (title, artist)
}

/// One row of a Recently played list, in `rect`: the keyboard's cursor the
/// accent slab, the pointer BRIGHT.
fn draw_song_row(
    frame: &mut Frame,
    gui: &mut Gui,
    rect: Rect,
    track: &crate::api::types::Track,
    held: bool,
    act: Act,
) {
    let hover = gui.ui.hovers(rect);
    if held {
        frame.render_widget(Block::default().style(sel()), rect);
    }
    let (title, artist) = song_words(track);
    let room = rect.width.saturating_sub(2) as usize;
    let shown = super::bar::clip(&title, room);
    let style = match (held, hover) {
        (true, _) => sel().add_modifier(Modifier::BOLD),
        (false, true) => bright_bold(),
        (false, false) => Style::default(),
    };
    put(frame, rect.x + 1, rect.y, &shown, style);
    let used = width(&shown);
    if let Some(artist) = artist
        && used + 4 < room
    {
        let tail = format!(" · {artist}");
        let tail = super::bar::clip(&tail, room - used);
        put(frame, rect.x + 1 + used as u16, rect.y, &tail, if held { sel() } else { dim() });
    }
    gui.ui.click(rect, act);
}

/// A Recently played list of `songs` in `rect` (a frame around its rows):
/// `cursor` kept in the window, a song a row.
fn draw_songs(frame: &mut Frame, gui: &mut Gui, rect: Rect, songs: &[Track], cursor: usize) {
    gui.ui.overlay(rect);
    let inner = crate::kit::frame_at(frame, rect, th().accent);
    gui.ui.click(rect, Act::Guard);
    let visible = inner.height as usize;
    let first = cursor.saturating_sub(visible.saturating_sub(1)).min(songs.len().saturating_sub(visible));
    for (i, track) in songs.iter().enumerate().skip(first).take(visible) {
        let row = Rect { x: inner.x, y: inner.y + (i - first) as u16, width: inner.width, height: 1 };
        draw_song_row(frame, gui, row, track, i == cursor, Act::DjRecentPick(i));
    }
}

/// The empty queue's Recently played list as either face draws it: the
/// songs played last, and the keyboard's cursor on one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RecentView<'a> {
    pub songs: &'a [Track],
    pub cursor: usize,
}

/// Recently played's view while its list stands: down, with songs to
/// offer, the DJ armed and the queue empty; None otherwise, and the list
/// closes where it is drawn.
pub(crate) fn recent_view(gui: &Gui) -> Option<RecentView<'_>> {
    let cursor = gui.dj.recent?;
    let songs = gui.app.dj_recent_songs();
    let standing = !songs.is_empty() && gui.app.dj_armed() && gui.app.queue.items.is_empty();
    standing.then(|| RecentView { songs, cursor: cursor.min(songs.len() - 1) })
}

/// The empty queue's Recently played list's slot, where egui draws it: its
/// duty as the cells' draw has it, the list closing where the last pass drew
/// no chip for it to hang from or it no longer stands (the DJ off, no songs,
/// an item queued); else the chrome marks where it would draw, and what the
/// cells register after stands over it. It registers nothing.
#[cfg(feature = "window")]
fn recent_slot(gui: &mut Gui) {
    if gui.dj.recent.is_none() {
        return;
    }
    let anchor = gui.dj.recent_anchor.take();
    if anchor.is_none() || recent_view(gui).is_none() {
        gui.dj.recent = None;
        return;
    }
    super::chrome::recent_mark(gui);
}

/// The empty queue's Recently played list (clause 16): under its opener,
/// the panel's width. Every key is its own, so a field beneath has its caret
/// no more.
fn draw_recent_list(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    if gui.dj.recent.is_none() {
        return;
    }
    let anchor = gui.dj.recent_anchor.take();
    // The songs are copied out of the view: the rows' draws take the Gui.
    let view = recent_view(gui).map(|view| (view.songs.to_vec(), view.cursor));
    let (Some(anchor), Some((songs, cursor))) = (anchor, view) else {
        gui.dj.recent = None;
        return;
    };
    gui.ui.click(area, Act::DjRecentClose);
    let bottom = super::bar::top(area, gui.footer());
    let h = (songs.len() as u16 + 2).min(bottom.saturating_sub(anchor.y + 1)).max(3);
    let rect = Rect {
        x: anchor.x,
        y: anchor.y + 1,
        width: anchor.width.min(area.width.saturating_sub(anchor.x)),
        height: h,
    };
    gui.ui.modal_over();
    draw_songs(frame, gui, rect, &songs, cursor);
}

/// Whether the opening question offers Recently played: the songs are in
/// hand and there is one to offer (it is left out otherwise).
fn chooser_offers_recent(gui: &Gui) -> bool {
    !gui.app.dj_recent_songs().is_empty()
}

/// The opening question (clause 2), under the row's own name: Random,
/// Choose, Recently played with its list, and Remember — the kit's modal
/// with its title on the top border; Esc leaves the DJ off. The App holds
/// the row and the box; the shell draws and relays.
fn draw_chooser(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    let recent = chooser_offers_recent(gui);
    let Some(chooser) = gui.app.dj_chooser.as_mut() else { return };
    // The rows: the two answers, Recently played where it has songs, a
    // blank, and the box.
    let remember_row = 2 + usize::from(recent);
    // Remembered as the way to start, the list comes down on its own once
    // its songs are in hand — the hand on its row.
    if chooser.recent_open && recent && !chooser.recent_seated {
        chooser.row = 2;
        chooser.recent_seated = true;
    }
    chooser.row = chooser.row.min(remember_row);
    let chooser = chooser.clone();
    let open = chooser.recent_open && recent;

    // The screen beneath is inert; a click anywhere else dismisses — the
    // DJ stays off.
    gui.ui.clear_registries();
    gui.ui.click(area, Act::DjCancel);
    let h = (remember_row as u16 + 2) + 2;
    let rect = crate::kit::modal_rect(area, CHOOSER_W, h, h);
    gui.ui.overlay(rect);
    gui.ui.modal_over();
    super::keep::modal_box(frame, rect);
    gui.ui.click(rect, Act::Guard);
    super::keep::border_title(frame, rect, &t!("gui.dj.first_song"));
    let (x0, top) = (rect.x + 2, rect.y + 1);
    let row_w = rect.width.saturating_sub(4);
    let (check_on, check_off) = super::check_glyphs();
    let mut labels: Vec<(String, Act)> = vec![
        (t!("gui.dj.first_random").to_string(), Act::DjChoose(0)),
        (t!("gui.dj.first_choose").to_string(), Act::DjChoose(1)),
    ];
    if recent {
        labels.push((format!("{} {}", t!("gui.dj.first_recent"), down_glyph()), Act::DjRecentToggle));
    }
    for (i, (label, act)) in labels.into_iter().enumerate() {
        let row = Rect { x: x0, y: top + i as u16, width: row_w, height: 1 };
        let held = chooser.row == i && !open;
        let lit = i == 2 && open;
        let hover = gui.ui.hovers(row);
        if held {
            frame.render_widget(Block::default().style(sel()), row);
        }
        let style = match (held, lit, hover) {
            (true, _, _) => sel().add_modifier(Modifier::BOLD),
            (false, true, _) => accent().add_modifier(Modifier::BOLD),
            (false, false, true) => bright_bold(),
            (false, false, false) => Style::default(),
        };
        put(frame, x0, row.y, &label, style);
        gui.ui.click(row, act);
    }
    let y = top + remember_row as u16 + 1;
    let row = Rect { x: x0, y, width: row_w, height: 1 };
    let held = chooser.row == remember_row && !open;
    let hover = gui.ui.hovers(row);
    if held {
        frame.render_widget(Block::default().style(sel()), row);
    }
    let glyph_style = match (held, chooser.remember) {
        (true, _) => sel(),
        (false, true) => Style::default().fg(th().ok),
        (false, false) => dim(),
    };
    put(frame, x0, y, if chooser.remember { check_on } else { check_off }, glyph_style);
    let style = match (held, hover) {
        (true, _) => sel().add_modifier(Modifier::BOLD),
        (false, true) => bright_bold(),
        (false, false) => Style::default(),
    };
    put(frame, x0 + 4, y, &t!("gui.dj.remember_short"), style);
    gui.ui.click(row, Act::DjRemember);

    if open {
        // The list hangs from its row, twenty cells in, to the modal's
        // last column of text — over the box's row and past the frame.
        let songs = gui.app.dj_recent_songs().to_vec();
        let ly = top + 3;
        let lx = rect.x + 20;
        let lh = (songs.len() as u16 + 2).min(area.height.saturating_sub(ly + 1)).max(3);
        let list = Rect { x: lx, y: ly, width: rect.right().saturating_sub(lx + 2), height: lh };
        draw_songs(frame, gui, list, &songs, chooser.recent_row.min(songs.len().saturating_sub(1)));
    }
}

// ── Keys ────────────────────────────────────────────────────────────────────

/// The DJ's keys: its layers outrank everything, the top one first; then
/// the room's own. `None` when none of them is up.
pub(crate) fn handle_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if gui.app.dj_chooser.is_some() {
        chooser_key(gui, key);
        return Some(false);
    }
    // Smart filters is the mood modal, whatever room it was opened over.
    if super::moods::dj_open(gui) {
        return super::moods::handle_key(gui, key);
    }
    if let Some(quit) = seeds::handle_key(gui, key) {
        return Some(quit);
    }
    if let Some(quit) = sheets::handle_key(gui, key) {
        return Some(quit);
    }
    if let Some(quit) = quick::handle_key(gui, key) {
        return Some(quit);
    }
    if let Some(row) = gui.dj.first {
        match key.code {
            KeyCode::Esc => gui.dj.first = None,
            KeyCode::Up => gui.dj.first = Some(row.saturating_sub(1)),
            KeyCode::Down => gui.dj.first = Some((row + 1).min(FIRST.len() - 1)),
            KeyCode::Enter | KeyCode::Char(' ') => {
                return Some(gui.act(Act::DjFirst(FIRST[row.min(FIRST.len() - 1)])));
            }
            _ => {}
        }
        return Some(false);
    }
    if let Some(row) = gui.dj.recent {
        let last = gui.app.dj_recent_songs().len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => gui.dj.recent = None,
            KeyCode::Up => gui.dj.recent = Some(row.saturating_sub(1)),
            KeyCode::Down => gui.dj.recent = Some((row + 1).min(last)),
            KeyCode::Enter => return Some(gui.act(Act::DjRecentPick(row.min(last)))),
            _ => {}
        }
        return Some(false);
    }
    // Nor the room's under a servers' dialog, which has the keys next.
    if !in_room(gui) || gui.servers.modal_open() {
        return None;
    }
    // The server menu over it closes at any key: Esc is its own, and another
    // goes on (multi-server clause 12).
    if gui.servers.drop_open {
        if key.code == KeyCode::Esc {
            return None;
        }
        gui.servers.drop_open = false;
    }
    // The queue panel holds the keys: the room yields them.
    if gui.queue_open && gui.app.focus == crate::tui::app::Focus::Queue {
        return None;
    }
    // Under an armed pick Esc is the shell's, which lets the pick go: a row
    // the hand rests on keeps none (sonic-path clause 12).
    if key.code == KeyCode::Esc && gui.app.capture.is_some() {
        return None;
    }
    room_key(gui, key)
}

/// The opening question's keys: ↑↓ walk its rows, Enter answers — on
/// Recently played it lets the list down, and inside the list picks the
/// song — Space ticks Remember from anywhere, Esc folds the list, then
/// leaves the DJ off.
fn chooser_key(gui: &mut Gui, key: KeyEvent) {
    let songs = gui.app.dj_recent_songs().len();
    let Some(chooser) = gui.app.dj_chooser.as_mut() else { return };
    let recent = songs > 0;
    let remember_row = 2 + usize::from(recent);
    if chooser.recent_open && recent {
        match key.code {
            KeyCode::Up => chooser.recent_row = chooser.recent_row.saturating_sub(1),
            KeyCode::Down => chooser.recent_row = (chooser.recent_row + 1).min(songs - 1),
            KeyCode::Esc | KeyCode::Left => chooser.recent_open = false,
            KeyCode::Char(' ') => chooser.remember = !chooser.remember,
            KeyCode::Enter => {
                let row = chooser.recent_row.min(songs - 1);
                gui.act(Act::DjRecentPick(row));
            }
            _ => {}
        }
        return;
    }
    match key.code {
        KeyCode::Esc => {
            gui.act(Act::DjCancel);
        }
        KeyCode::Up => chooser.row = chooser.row.saturating_sub(1),
        KeyCode::Down => chooser.row = (chooser.row + 1).min(remember_row),
        KeyCode::Char(' ') => chooser.remember = !chooser.remember,
        KeyCode::Enter | KeyCode::Right => {
            let act = match chooser.row {
                0 => Act::DjChoose(0),
                1 => Act::DjChoose(1),
                row if row == remember_row => Act::DjRemember,
                _ => Act::DjRecentToggle,
            };
            // → only lets the list down; Enter answers.
            if key.code == KeyCode::Enter || act == Act::DjRecentToggle {
                gui.act(act);
            }
        }
        _ => {}
    }
}

/// Move the keyboard's hand along the controls that answer right now: from
/// its place in the room — a row's gone to rest under it too, before a
/// draw has settled it — to the next one that answers that way. At an end
/// it stays.
fn move_cursor(gui: &mut Gui, delta: i32) {
    let items = items(gui);
    let next = match gui.dj.cursor {
        // From rest: ↓ takes Start / Stop, ↑ the last row.
        None if delta < 0 => items.last().copied(),
        None => items.get(1).copied(),
        Some(at) => {
            let order = order();
            let i = order.iter().position(|item| *item == at).unwrap_or(0);
            let ahead = if delta < 0 {
                first_live(order[..i].iter().rev(), &items)
            } else {
                first_live(order[i + 1..].iter(), &items)
            };
            ahead.or_else(|| settled(gui))
        }
    };
    gui.dj.cursor = next;
}

fn room_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    match gui.dj.cursor {
        None => match key.code {
            KeyCode::Down => move_cursor(gui, 1),
            KeyCode::Up => move_cursor(gui, -1),
            _ => return None,
        },
        Some(item) => match key.code {
            KeyCode::Up | KeyCode::BackTab => move_cursor(gui, -1),
            KeyCode::Down | KeyCode::Tab => move_cursor(gui, 1),
            KeyCode::Esc => gui.dj.cursor = None,
            KeyCode::Enter | KeyCode::Char(' ') => {
                let act = match item {
                    Item::Preview => Act::DjPreview,
                    Item::Toggle => Act::DjStartStop,
                    Item::Row(row) => Act::DjRowKey(row),
                };
                return Some(gui.act(act));
            }
            _ => return None,
        },
    }
    Some(false)
}

// ── Acts ────────────────────────────────────────────────────────────────────

/// One edit, through the App, then saved: the session-wide settings ride
/// the player prefs, written once the edits rest — a held ← on a bar is a
/// step per key repeat, and each used to be a write of its own (performance
/// audit #86) — and a per-library rule comes back as its own effect,
/// written at once (clause 51): the book of servers is rebuilt from the
/// file on every reload, and a rule still waiting would be undone by one.
pub(crate) fn edit(gui: &mut Gui, edit: DjEdit) {
    let effects = gui.app.dj_edit(edit);
    gui.pend(effects);
    gui.save_soon();
}

/// A row pressed: its sheet, its list, or — Harmonic mixing, Learn from
/// skips — its switch. `key` says the keyboard pressed it, so the layer
/// opens with its hand up. A row that rests takes no press.
fn press_row(gui: &mut Gui, row: Row, key: bool) {
    let view = row_view(gui, row);
    if view.kind == Kind::Gated || view.inert {
        return;
    }
    // A click seats the hand only where the keyboard already had it up.
    if key || gui.dj.cursor.is_some() {
        gui.dj.cursor = Some(Item::Row(row));
    }
    match row {
        Row::FirstSong => {
            let now = gui.app.dj.empty_queue;
            gui.dj.first = Some(FIRST.iter().position(|c| *c == now).unwrap_or(0));
        }
        Row::Harmonic => edit(gui, DjEdit::Step(crate::tui::app::DjRow::Harmonic, 1)),
        Row::Learn => {
            let on = !gui.app.dj.learn_from_skips;
            edit(gui, DjEdit::LearnSkips(on));
        }
        Row::Seeds => seeds::open(gui, key),
        Row::Smart => super::moods::open_for_dj(gui, key),
        Row::PlayFrom => sheets::open(gui, Sheet::PlayFrom, key),
        Row::Batch => sheets::open(gui, Sheet::Batch, key),
        Row::Sonic => sheets::open(gui, Sheet::Sonic, key),
        Row::Genres => sheets::open(gui, Sheet::Genres, key),
        Row::Rating => sheets::open(gui, Sheet::Rating, key),
        Row::Length => sheets::open(gui, Sheet::Length, key),
        Row::Beat => sheets::open(gui, Sheet::Tempo, key),
        Row::SkipWords => sheets::open(gui, Sheet::SkipWords, key),
        Row::Cooldown => sheets::open(gui, Sheet::Cooldown, key),
    }
}

/// Start through the shared toggle (the opening question, the seed rule),
/// Stop wherever the DJ is armed — one button, one meaning.
pub(crate) fn start_stop(gui: &mut Gui) {
    if gui.app.dj_armed() {
        let mut effects = gui.app.disarm_dj();
        // Off, the rows describe Play from's server again.
        effects.extend(gui.app.dj_room_opened());
        gui.pend(effects);
    } else {
        gui.forward(Action::ToggleAutoDj);
    }
    gui.save_now();
}

/// The DJ's side of [`Gui::act`]. True when the act was one of ours.
pub(crate) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act.clone() {
        Act::DjChoose(row) => {
            let remember = gui.app.dj_chooser.as_ref().is_some_and(|c| c.remember);
            let choice = if row == 0 { EmptyQueueStart::Random } else { EmptyQueueStart::Pick };
            let effects = gui.app.answer_dj_start(choice, remember);
            gui.pend(effects);
            // Choose puts the App on the browser: asked on Now Playing, the
            // screen follows it there, as after every action handed on.
            gui.sync_screen();
            gui.save_soon();
        }
        Act::DjRemember => {
            if let Some(chooser) = gui.app.dj_chooser.as_mut() {
                chooser.remember = !chooser.remember;
            }
        }
        Act::DjCancel => gui.forward(Action::Cancel),
        Act::DjRecentToggle => {
            if let Some(chooser) = gui.app.dj_chooser.as_mut() {
                chooser.recent_open = !chooser.recent_open;
                chooser.recent_seated = true;
                chooser.recent_row = 0;
                chooser.row = 2;
            }
        }
        // One of Recently played's songs: the opening question's list, or
        // the armed empty queue's.
        Act::DjRecentPick(index) => {
            let remember = gui.app.dj_chooser.as_ref().is_some_and(|c| c.remember);
            gui.dj.recent = None;
            let effects = gui.app.answer_dj_start_recent(index, remember);
            gui.pend(effects);
            gui.save_now();
        }
        // The empty queue's openers (clause 16).
        Act::DjSurprise => gui.forward(Action::DjSurprise),
        Act::DjPick => gui.forward(Action::DjPick),
        Act::DjRecentOpen => gui.dj.recent = Some(0),
        Act::DjRecentClose => gui.dj.recent = None,
        Act::DjStartStop => {
            if gui.dj.cursor.is_some() {
                gui.dj.cursor = Some(Item::Toggle);
            }
            start_stop(gui);
        }
        Act::DjRow(row) => press_row(gui, row, false),
        Act::DjRowKey(row) => press_row(gui, row, true),
        Act::DjPreview => {
            if gui.dj.cursor.is_some() {
                gui.dj.cursor = Some(Item::Preview);
            }
            sheets::open(gui, Sheet::Preview, false);
            let effects = gui.app.sample_dj();
            gui.pend(effects);
        }
        Act::DjFirst(choice) => {
            gui.dj.first = None;
            edit(gui, DjEdit::EmptyQueue(choice));
        }
        Act::DjFirstClose => gui.dj.first = None,
        Act::DjSheet(sheet_act) => sheets::act(gui, sheet_act),
        Act::DjQuick(quick_act) => quick::act(gui, quick_act),
        Act::DjSeeds(seeds_act) => seeds::act(gui, seeds_act),
        _ => return false,
    }
    true
}

/// The wheel over the DJ's surfaces: a sheet's list, and a Recently played
/// list — which walks under it, its window following the cursor, so every
/// song of the twenty is the pointer's to reach. True when a layer of the
/// DJ's is up or the room is — the room itself has nothing to scroll.
pub(crate) fn wheel(gui: &mut Gui, delta: i32) -> bool {
    if seeds::wheel(gui, delta) || sheets::wheel(gui, delta) {
        return true;
    }
    let last = gui.app.dj_recent_songs().len().saturating_sub(1);
    let step = |row: usize| row.saturating_add_signed(delta as isize).min(last);
    if let Some(chooser) = gui.app.dj_chooser.as_mut() {
        if chooser.recent_open {
            chooser.recent_row = step(chooser.recent_row);
        }
        return true;
    }
    if let Some(row) = gui.dj.recent {
        gui.dj.recent = Some(step(row));
        return true;
    }
    modal_open(gui) || in_room(gui)
}

/// What every batch of the App's is followed by ([`Gui::pend`]): an armed
/// DJ whose queue has run out asks, once, for the songs played last on its
/// server — the empty state's third opener (clause 16).
pub(crate) fn follow(gui: &mut Gui) {
    let empty = gui.app.dj_armed() && gui.app.queue.items.is_empty();
    if !empty {
        gui.dj.recent_asked = false;
        gui.dj.recent = None;
        return;
    }
    if std::mem::replace(&mut gui.dj.recent_asked, true) {
        return;
    }
    if let Some(identity) = gui.app.dj_server.clone() {
        let effects = gui.app.dj_want_recent(&identity);
        gui.app.note_pending(&effects);
        gui.pending.extend(effects);
    }
}

/// The tips line for the DJ's surfaces, when one is up.
pub(crate) fn tips(gui: &Gui) -> Option<String> {
    if gui.app.dj_chooser.is_some() {
        return Some(t!("gui.dj.start_keys").to_string());
    }
    if let Some(tip) = seeds::tips(gui) {
        return Some(tip);
    }
    if let Some(tip) = sheets::tips(gui) {
        return Some(tip);
    }
    if gui.dj.quick.is_some() {
        return Some(t!("gui.tips.dj_quick").to_string());
    }
    if gui.dj.first.is_some() || gui.dj.recent.is_some() {
        return Some(t!("gui.tips.dj_list").to_string());
    }
    // The DJ's picks', where Enter answers them. Under a window of another's
    // the line is that window's.
    if gui.screen == Screen::Library
        && let Some(pick @ (Capture::DjSeed | Capture::Seeds(_))) = gui.app.capture
    {
        return (!gui.window_here()).then(|| super::pick_keys(pick).into_owned());
    }
    // So it is with the room's.
    if !in_room(gui) || gui.window_here() {
        return None;
    }
    let tip = match gui.dj.cursor {
        None => t!("gui.tips.dj_room"),
        Some(Item::Toggle | Item::Preview) => t!("gui.tips.dj_button"),
        Some(Item::Row(Row::Harmonic | Row::Learn)) => t!("gui.tips.dj_switch"),
        Some(Item::Row(_)) => t!("gui.tips.dj_row"),
    };
    Some(tip.to_string())
}

/// The banner an armed pick of the DJ's wears: the "Let me choose" road's
/// (clause 4), and Add song's for its list (clause 65).
pub(crate) fn banner(gui: &Gui) -> Option<String> {
    let words = match gui.app.capture? {
        Capture::DjSeed => t!("gui.dj.pick_banner"),
        Capture::Seeds(SeedList::MoreLike) => t!("gui.dj.seeds_pick_more"),
        Capture::Seeds(SeedList::LessLike) => t!("gui.dj.seeds_pick_less"),
        _ => return None,
    };
    Some(words.to_string())
}

/// What the empty queue panel offers under its label (clause 16), whichever
/// face draws it: the DJ armed, and so the hint and the openers; the songs
/// played last in hand, and so the third opener; that one's list down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EmptyQueue {
    pub armed: bool,
    pub recent: bool,
    pub open: bool,
}

/// What it offers now.
pub(crate) fn empty_queue(gui: &Gui) -> EmptyQueue {
    EmptyQueue { armed: gui.app.dj_armed(), recent: !gui.app.dj_recent_songs().is_empty(), open: gui.dj.recent.is_some() }
}

/// Where the opener of Recently played stands this frame, for its list to
/// hang under ([`draw_recent_list`]); None where it is not drawn, and the
/// list closes.
pub(crate) fn anchor_recent(gui: &mut Gui, at: Option<Rect>) {
    gui.dj.recent_anchor = at;
}

/// The empty queue panel's openers (clause 16): while the DJ is armed, the
/// hint and the ways to give it an opening song, under the label — a random
/// one, one from the library, and, where the server has some, one of the
/// songs played last.
pub(crate) fn draw_empty_queue(frame: &mut Frame, gui: &mut Gui, x: u16, y: u16, width: usize) {
    let EmptyQueue { armed, recent, open } = empty_queue(gui);
    anchor_recent(gui, None);
    if !armed {
        return;
    }
    let forward = super::forward_glyph();
    // The hint wraps in the narrow panel; the buttons follow it.
    let mut y = y + 1;
    for line in wrap_whole(&t!("gui.queue.empty_dj_hint"), width).into_iter().take(3) {
        put(frame, x, y, &line, dim());
        y += 1;
    }
    let random = format!("{} {forward}", t!("gui.queue.empty_dj_random"));
    let choose = format!("{} {forward}", t!("gui.queue.empty_dj_choose"));
    text_button(frame, gui, x, y + 1, &random, true, Act::DjSurprise);
    text_button(frame, gui, x, y + 2, &choose, false, Act::DjPick);
    if recent {
        let words = format!("{} {}", t!("gui.dj.first_recent"), down_glyph());
        if open {
            put(frame, x, y + 3, &words, accent().add_modifier(Modifier::BOLD));
        } else {
            text_button(frame, gui, x, y + 3, &words, false, Act::DjRecentOpen);
        }
        anchor_recent(gui, Some(Rect { x, y: y + 3, width: width as u16, height: 1 }));
    }
}

#[cfg(test)]
mod tests;
