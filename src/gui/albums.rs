//! The Albums wall: every album's cover, name and year, paged with
//! arrows — the webapp's album grid, worn terminal. Clicking an album
//! drills into its tracks through the App's own Library drill, so
//! playing, queueing and Back are the shared state machine's.
//!
//! Covers draw through `cover::Slot`, one per grid cell, paced by the
//! frame's encode budget — the feasibility story and the pacing live
//! there, measured by the tests at the bottom of this file.
//!
//! The GUI's window draws the wall, an artist's and an album's page with
//! egui, whoever's server is browsed (`egui_view`, hosted by
//! src/gui/middle.rs); the terminal's are drawn here, in cells. What both
//! faces go by is told once, in functions of its own: how many cards a page
//! holds ([`grid`]), a card's words and a song's, and what a frame does
//! besides its paint.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use std::hash::Hash;

use crate::kit::{ListView, STRIP_BUCKETS, STRIP_MIN_ROWS, dim, scroll_list};
use crate::kit::theme::{legacy_conhost, th};
use crate::tui::app::keep::MarksPage;
use crate::tui::app::{Action, App, Entry, entries};
use crate::api::types::{Album, JobMark, Track, name_key};
use crate::tui::worker::LibraryNode;

use super::cover::{Pace, Slot};
use super::keep_doors::{self, Head, Own, SPOT_GAP};
#[cfg(feature = "window")]
use super::library::Strips;
use super::{Act, Gui, List, accent, bright_bold, keep, put, sel};

/// The walls and the album's page drawn by egui in the GUI's own window.
#[cfg(feature = "window")]
pub(crate) mod egui_view;

/// The cover's cells: 12x6 is square at the common 10x20 font.
const COVER_W: u16 = 12;
const COVER_H: u16 = 6;
/// Cover, name, year.
const CELL_H: u16 = COVER_H + 2;
/// Two columns of breathing room, one row.
const STRIDE_X: u16 = COVER_W + 2;
const STRIDE_Y: u16 = CELL_H + 1;

// ── State ───────────────────────────────────────────────────────────────────

/// A wall's own state. The Albums room keeps one and the library room
/// keeps another for its artist wall (library-rooms contract, clause 7), so
/// leaving one for the other finds each standing where it was.
#[derive(Debug, Default)]
pub(crate) struct WallState {
    pub page: usize,
    /// The cell cursor within the page — the keyboard's hand on the grid.
    pub cursor: usize,
    /// Whether the keyboard holds that hand: the cell is lit only then
    /// (the kit's list-cursor law); a card's click stows it.
    pub held: bool,
    /// The artist this wall is, when it is an artist's: another artist's
    /// wall starts on its own first page, not the last one's.
    pub of: Option<String>,
    /// The track view's viewport (the kit's table contract, same as Files).
    pub tracks: ListView,
    /// Which albums the wall shows, kept between frames — see [`WallView`].
    pub view: WallView,
}

impl WallState {
    /// The pointer acted, or a room opened: the keyboard's hand is down on
    /// the cells and the track list alike.
    pub(crate) fn stow(&mut self) {
        self.held = false;
        self.tracks.stow();
    }
}

/// The wall's view of its album list: which albums it shows, in order, and
/// the strip's index over their names.
///
/// A pure function of the list and the filter's needle, and it was being
/// rebuilt every frame and again for every key — while a filter stood, one
/// label formatted and lowercased per album: 5 ms a frame and three scans a
/// page turn at 20,000 albums (performance audit #103). Rebuilt only when
/// the key moves: a new list (the App's revision, and its length) or a new
/// needle. Every reader goes through [`visible_albums`], which checks the
/// key first — events land between a frame and the next key, and a view
/// trusted from the last draw could open the wrong album.
#[derive(Debug, Default)]
pub(crate) struct WallView {
    key: Option<(u64, usize, String)>,
    /// The shown albums' indices into the list; `None` while no filter
    /// stands — every album, in order, with nothing allocated to say so.
    shown: Option<Vec<usize>>,
    len: usize,
    /// The strip's (present, first_of) over the shown albums' names
    /// (library-rooms contract, clause 10).
    strip: ([bool; STRIP_BUCKETS], [usize; STRIP_BUCKETS]),
}

impl WallView {
    fn build(albums: &[Album], key: (u64, usize, String), root: bool) -> WallView {
        let needle = key.2.as_str();
        // The same match the pane's rows use (the bar contract's clause 13:
        // what you see is what the wall shows): by the album's artist too on
        // the Albums room's (`Pane::by_credit`).
        let matches = |album: &Album| {
            let label = entries::album_label(album);
            if root { entries::album_matches(&label, &album.credit(), needle) } else { label.to_lowercase().contains(needle) }
        };
        let shown: Option<Vec<usize>> = (!needle.is_empty()).then(|| {
            albums
                .iter()
                .enumerate()
                .filter(|(_, album)| matches(album))
                .map(|(i, _)| i)
                .collect()
        });
        let len = shown.as_ref().map_or(albums.len(), Vec::len);
        let name = |at: usize| albums.get(at).and_then(|a| a.name.as_deref()).unwrap_or("");
        let strip = match &shown {
            Some(shown) => crate::kit::letter_index(shown.iter().map(|&at| name(at))),
            None => crate::kit::letter_index((0..albums.len()).map(name)),
        };
        WallView { key: Some(key), shown, len, strip }
    }

    fn len(&self) -> usize {
        self.len
    }

    /// The album shown at position `at`, as its index into the list.
    fn get(&self, at: usize) -> Option<usize> {
        match &self.shown {
            Some(shown) => shown.get(at).copied(),
            None => (at < self.len).then_some(at),
        }
    }

    /// The albums shown at positions `start..start + count` — one page.
    fn page(&self, start: usize, count: usize) -> Vec<usize> {
        (start..start + count).map_while(|at| self.get(at)).collect()
    }
}

pub(crate) struct AlbumsUi {
    slots: Vec<Slot>,
    pub wall: WallState,
}

impl AlbumsUi {
    pub(crate) fn new() -> AlbumsUi {
        AlbumsUi { slots: Vec::new(), wall: WallState::default() }
    }

    /// A resize changes the cell-to-pixel mapping every slot encoded
    /// against, and kitty forgets its transmitted images with the old
    /// terminal — the card cover's rule, per slot.
    pub(crate) fn on_resize(&mut self) {
        for slot in &mut self.slots {
            slot.on_resize();
        }
    }
}

/// The page's shape in `content`: columns, rows, and where cell `i` sits.
struct GridShape {
    cols: usize,
    rows: usize,
    origin: (u16, u16),
}

impl GridShape {
    fn for_content(content: Rect) -> GridShape {
        let cols = ((content.width + 2) / STRIDE_X).max(1) as usize;
        // Rows keep the pre-bar sum: the last row spends its trailing
        // blank on the controls line, and the per-cell bottom guard
        // clips anything that genuinely would not fit.
        let rows = (content.height.saturating_sub(2) / STRIDE_Y).max(1) as usize;
        GridShape { cols, rows, origin: (content.x, content.y + 3) }
    }

    fn capacity(&self) -> usize {
        self.cols * self.rows
    }

    fn cell(&self, i: usize) -> Rect {
        let (col, row) = (i % self.cols, i / self.cols);
        Rect {
            x: self.origin.0 + col as u16 * STRIDE_X,
            y: self.origin.1 + row as u16 * STRIDE_Y,
            width: COVER_W,
            height: CELL_H,
        }
    }
}

// ── What a card and a song say ──────────────────────────────────────────────

/// The name and the line under it on a card, in either face: on the wall of
/// the artist `of`, or on the Albums room's. The server's name-less bucket
/// is the artist's loose tracks (library-rooms contract, clause 8).
///
/// The Albums room's cards say their year and artist (the owner's 2026-12-15
/// answer): the credit the listing names, as the page a card opens says it,
/// the artists its rows credit where they disagree, else the album's artist,
/// which no mStream sends. An artist's wall says the artist once, in its head
/// (the owner's answer too): a card says its year alone, and an artist only
/// where the album is another's, by the credit its listing names, else by the
/// album's artist. A bucket's loose tracks have nothing to say there. A year
/// of 0 is none, as on the page.
pub(super) fn card_lines(album: &Album, of: Option<&str>) -> (String, String) {
    let name = album.name.clone().unwrap_or_else(|| t!("gui.lib.singles").to_string());
    let year = album.year.filter(|year| *year > 0);
    let (year, artist) = match of {
        None => (year, album.credit().words().or_else(|| album.artist.clone().filter(|artist| !artist.trim().is_empty()))),
        Some(_) if album.name.is_none() => (None, None),
        Some(of) => {
            let listed = album.album_artist.as_ref().and_then(|credit| credit.as_deref());
            let artist = listed.or(album.artist.as_deref()).filter(|artist| another(artist, &name_key(Some(of))));
            (year, artist.map(str::to_string))
        }
    };
    let below = match (year, artist) {
        (Some(year), Some(artist)) => format!("{year} · {artist}"),
        (Some(year), None) => year.to_string(),
        (None, Some(artist)) => artist,
        (None, None) => String::new(),
    };
    (name, below)
}

/// Whether `artist` names somebody, and not the one whose name's key
/// ([`name_key`]) is `key`.
pub(super) fn another(artist: &str, key: &str) -> bool {
    let named = name_key(Some(artist));
    !named.is_empty() && named != key
}

/// What a song's row says on an album's page, in either face (the owner's
/// 2026-12-15 answer): its number, its title or the file's name, and its
/// artist only where the album's is another. The pane's own label stays
/// "artist - title": it is what a filter reads, so a song is still found by
/// an artist its row does not say.
pub(super) struct SongRow<'a> {
    pub number: Option<String>,
    pub title: &'a str,
    pub artist: Option<&'a str>,
}

/// How the album on screen says its songs, on its own page and opened from
/// Search: read once a frame, off every song of the album whatever a filter
/// hides, so that typing one moves no title and renames no row.
pub(crate) struct SongWords {
    /// The album's artist, by its name's key: the credit line one says, else
    /// the opener's artist. Songs are measured against that name alone.
    /// "Various Artists", and a credit that joins artists who disagree, are
    /// no song's artist, so there every song says its own, with no look at
    /// a comma or at the compilation flag.
    credit: String,
    /// The songs name two disks or more, so a number says which.
    disks: bool,
    /// The widest number on the page, which the numbers' column is as wide
    /// as; None where no song has one, and on the name-less bucket's page,
    /// whose numbers are many files' and not one album's order. There is no
    /// column then.
    pub widest: Option<String>,
}

/// [`SongWords`] of the album whose page is on screen.
pub(super) fn song_words(gui: &Gui) -> SongWords {
    SongWords::of(gui.app.library_stack.here(), opened_from(gui), gui.app.library.all())
}

impl SongWords {
    /// The words of the album `node`, opened from the artist `from`'s albums
    /// where it was, over its whole listing.
    pub(super) fn of(node: &LibraryNode, from: Option<&str>, listing: &[Entry]) -> SongWords {
        let (name, artist, credit) = match node {
            LibraryNode::Album { name, artist, album_artist, .. } => (name.as_str(), artist.as_deref(), album_artist.words()),
            _ => ("", None, None),
        };
        let songs = || {
            listing.iter().filter_map(|entry| match entry {
                Entry::Track { track, .. } => Some(track.as_ref()),
                _ => None,
            })
        };
        let mut named = songs().filter_map(|song| song.metadata.disk.filter(|disk| *disk > 0));
        let disks = named.next().is_some_and(|first| named.any(|disk| disk != first));
        let widest = (!name.is_empty()).then(|| songs().filter_map(|song| Place::of(song, disks)).max_by_key(Place::cells)).flatten();
        SongWords {
            // Where the card that opened the page names no artist, the one
            // whose albums it stood among.
            credit: name_key(credit.as_deref().or(artist).or(from)),
            disks,
            widest: widest.map(|place| place.to_string()),
        }
    }

    /// `song`'s row.
    pub(super) fn row<'a>(&self, song: &'a Track) -> SongRow<'a> {
        SongRow {
            number: self.widest.as_ref().and_then(|_| Place::of(song, self.disks)).map(|place| place.to_string()),
            title: song.title_or_file(),
            artist: song.metadata.artist.as_deref().filter(|artist| another(artist, &self.credit)),
        }
    }

    /// `song`'s words from (`x`, `y`) in `room` cells: its number at the
    /// right of the column, the title two cells after it in the row's
    /// `style`, and the artist after that, the title and the artist cut as
    /// one. The number and the artist stand back, dim; on the keyboard's row
    /// (`held`) they take the selection's colours, as the length does. With
    /// the row's `verbs` up an artist they leave no letter of goes
    /// (`search::tells`).
    pub(super) fn put(&self, frame: &mut Frame, (x, y): (u16, u16), (room, verbs): (usize, bool), song: &Track, style: Style, held: bool) {
        let row = self.row(song);
        let aside = if held { sel() } else { dim() };
        let column = self.widest.as_deref().map_or(0, crate::kit::width);
        if let Some(number) = &row.number {
            put(frame, x + (column - crate::kit::width(number)) as u16, y, number, aside);
        }
        let from = if column > 0 { column + 2 } else { 0 };
        let room = room.saturating_sub(from);
        let left = room.saturating_sub(crate::kit::width(row.title) + 3);
        let artist = row.artist.filter(|artist| !verbs || super::search::tells(artist, 1, |words| crate::kit::width(words) <= left));
        super::put_named(frame, (x + from as u16, y), room, (row.title, style), (artist, aside));
    }
}

/// What line one says on an album's page, in either face, before anything
/// on it gives way. Search's place line reads as it does, over an album and
/// over a class or an artist, which have no credit and no year
/// (`search::place_line`).
pub(crate) struct AlbumHead {
    /// Where the way back goes: the artist whose wall opened the album
    /// (library-rooms contract, clause 9), else the Albums room.
    pub back: String,
    /// The album's name; the name-less bucket is the artist's loose tracks.
    pub title: String,
    /// The album's credit (the user's 2026-10-27 call): its own, or the
    /// artists its rows credit where they disagree — never one song's
    /// artist, nothing while it is asked; else the artist its opener named.
    pub credit: Option<String>,
    /// The way back says that credit already, so it is said once.
    pub named: bool,
    /// The year its opener knew (the owner's 2026-12-15 call): the card's. A
    /// door that knows none leaves it out, as the name-less bucket has none.
    pub year: Option<i32>,
    /// None while the songs are on their way, as a genre's.
    pub count: Option<String>,
}

/// [`AlbumHead`] of the page on screen.
pub(super) fn album_head(gui: &Gui) -> AlbumHead {
    let (name, artist, year) = drilled_album(gui).unwrap_or_default();
    let credit = if gui.app.album_credit_resolving() {
        None
    } else {
        gui.app.album_credit_words().or_else(|| artist.map(str::to_string))
    };
    let from = opened_from(gui);
    AlbumHead {
        back: from.map_or_else(|| t!("gui.nav.albums").to_string(), str::to_string),
        title: if name.is_empty() { t!("gui.lib.singles").to_string() } else { name.to_string() },
        named: from.is_some() && credit.is_some() && name_key(from) == name_key(credit.as_deref()),
        credit,
        year,
        count: super::library::count(gui),
    }
}

/// A wall's count on line one (browser-top-bar clause 3): the `all` albums
/// on its list, under a mood filter that list's own, or `n of m` while the
/// text filter narrows them.
pub(super) fn wall_count(gui: &Gui, all: usize) -> String {
    super::bar_count(gui, super::discover::plural("gui.alb.count", all as u64))
}

/// What a wall says with no card to show, `all` albums on its list. Nothing
/// under a mood filter (`mooded`) is the filter's doing, not an empty
/// library (library-rooms clause 38); a text filter that matched nothing has
/// its way back one key away (browser-top-bar clause 30).
pub(super) fn no_cards(all: usize, mooded: bool) -> std::borrow::Cow<'static, str> {
    if all == 0 && !mooded { t!("gui.alb.empty") } else { t!("gui.files.empty") }
}

/// Where a song stands on its album: its number, after its disk and a hyphen
/// where that is said. 0 is neither.
struct Place {
    disk: Option<u32>,
    number: u32,
}

impl Place {
    fn of(song: &Track, disks: bool) -> Option<Place> {
        let number = song.metadata.track.filter(|number| *number > 0)?;
        Some(Place { disk: song.metadata.disk.filter(|disk| disks && *disk > 0), number })
    }

    /// The cells it takes: its figures and the hyphen.
    fn cells(&self) -> u32 {
        let figures = |n: u32| n.ilog10() + 1;
        figures(self.number) + self.disk.map_or(0, |disk| figures(disk) + 1)
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.disk {
            Some(disk) => write!(f, "{disk}-{}", self.number),
            None => write!(f, "{}", self.number),
        }
    }
}

// ── Acting ──────────────────────────────────────────────────────────────────

/// Whether the wall on screen is the Albums room's own (the library room's
/// artist wall otherwise).
fn on_root_wall(gui: &Gui) -> bool {
    gui.active == super::ALBUMS_NAV
}

pub(super) fn wall(gui: &mut Gui) -> &mut WallState {
    if gui.active == super::ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall }
}

pub(super) fn wall_ref(gui: &Gui) -> &WallState {
    if gui.active == super::ALBUMS_NAV { &gui.albums.wall } else { &gui.library.wall }
}

/// The albums the wall on screen shows: the Albums room's list, or the
/// drilled artist's, which the App keeps beside it.
pub(crate) fn wall_albums(gui: &Gui) -> Option<&Vec<Album>> {
    albums_of(&gui.app, on_root_wall(gui))
}

/// [`wall_albums`] from the App alone, so the wall's own state stays
/// writable beside it.
fn albums_of(app: &App, root: bool) -> Option<&Vec<Album>> {
    if root {
        return app.albums.as_ref();
    }
    match app.library_stack.here() {
        LibraryNode::Artist(artist) => {
            app.artist_albums.as_ref().filter(|(name, _)| name == artist).map(|(_, albums)| albums)
        }
        _ => None,
    }
}

/// The artist whose wall is on screen, where it is one's and not the Albums
/// room's (`root`).
fn artist_of(app: &App, root: bool) -> Option<&str> {
    match app.library_stack.here() {
        LibraryNode::Artist(artist) if !root => Some(artist),
        _ => None,
    }
}

/// The album the Library drill is standing inside — the track view: its
/// name, the artist its opener named and the year it knew. Anything else
/// shows the wall.
fn drilled_album(gui: &Gui) -> Option<(&str, Option<&str>, Option<i32>)> {
    match gui.app.library_stack.here() {
        LibraryNode::Album { name, artist, year, .. } => Some((name, artist.as_deref(), *year)),
        _ => None,
    }
}

/// The artist whose wall opened the album on screen, where one did.
fn opened_from(gui: &Gui) -> Option<&str> {
    match gui.app.library_stack.parent() {
        Some(LibraryNode::Artist(artist)) => Some(artist),
        _ => None,
    }
}

/// An album's page is up, in the Albums room or a list room.
#[cfg(feature = "window")]
pub(super) fn page_up(gui: &Gui) -> bool {
    (on_root_wall(gui) || super::library::root_of(gui.active).is_some()) && drilled_album(gui).is_some()
}

/// A wall is on screen: the Albums room's own, or an artist's in the
/// Library rooms — not a drilled album's tracks.
pub(super) fn wall_up(gui: &Gui) -> bool {
    match gui.active {
        super::ALBUMS_NAV => drilled_album(gui).is_none(),
        active => {
            super::library::root_of(active).is_some() && matches!(gui.app.library_stack.here(), LibraryNode::Artist(_))
        }
    }
}

/// The card the keyboard's hand holds on the wall on screen — what `c`
/// keeps there (keep-a-copy spec §4.9).
pub(super) fn held_card(gui: &mut Gui) -> Option<Album> {
    if !wall_up(gui) || !wall_ref(gui).held {
        return None;
    }
    let at = wall_ref(gui).page * grid(gui).capacity() + wall_ref(gui).cursor;
    let index = visible_albums(gui)?.get(at)?;
    wall_albums(gui)?.get(index).cloned()
}

fn page_count(albums: usize, capacity: usize) -> usize {
    albums.div_ceil(capacity).max(1)
}

/// The wall's view of the album list: every index — or, while the pane's
/// filter stands, the indices of those that answer to it, the same match the
/// pane's own rows use (the bar contract's clause 13: what you see is
/// what the wall shows). Cached on the wall and rebuilt only when the list
/// or the needle moved (see [`WallView`]); `None` while there is no list.
fn visible_albums(gui: &mut Gui) -> Option<&WallView> {
    let needle = gui.app.library.filter.trim().to_lowercase();
    let root = on_root_wall(gui);
    let Gui { app, albums: albums_ui, library, .. } = gui;
    let albums = albums_of(app, root)?;
    let wall = if root { &mut albums_ui.wall } else { &mut library.wall };
    let key = (app.albums_rev, albums.len(), needle);
    if wall.view.key.as_ref() != Some(&key) {
        wall.view = WallView::build(albums, key, root);
    }
    Some(&wall.view)
}

/// How many cards a page of the wall on screen holds, across and down: the
/// one answer its keys, its presses, the wheel, the letters' jump, the hand's
/// card and its draw all go by. Worked out from what the frame is laid out
/// by, so it is right between frames too; two answers would open the album a
/// page's worth away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    pub(crate) fn capacity(self) -> usize {
        self.cols * self.rows
    }
}

/// The wall's [`Grid`]: the points' where egui draws it, whose rows of cards
/// are not the cells' in every window, else the cells'.
pub(super) fn grid(gui: &mut Gui) -> Grid {
    #[cfg(feature = "window")]
    if let Some(grid) = super::middle::wall_grid(gui) {
        return grid;
    }
    let GridShape { cols, rows, .. } = shape(gui);
    Grid { cols, rows }
}

/// A wall's strips as egui's face stands them, and the lines it keeps for
/// them by a list room's rule (`library::Strips`): the letters stand while 25
/// albums or more are shown, and their line is kept while as many are on the
/// list, shown or not. An artist's wall has no strip, and keeps no line.
#[cfg(feature = "window")]
pub(super) fn strips(gui: &mut Gui) -> Strips {
    if !gui.app.connected || !on_root_wall(gui) {
        return Strips::default();
    }
    let mood = super::moods::strip_stands(gui);
    let all = wall_albums(gui).map_or(0, Vec::len);
    let shown = visible_albums(gui).map_or(0, WallView::len);
    let lines = super::library::strip_lines(mood, super::moods::offered_here(gui), all);
    Strips { mood, letters: shown >= STRIP_MIN_ROWS, lines }
}

/// The grid geometry the last frame drew with in cells — recomputed from
/// the same inputs, so key handling agrees with the pointer about where
/// cells are.
fn shape(gui: &mut Gui) -> GridShape {
    // The same rect the frame drew the grid in — a row lower under a pick's
    // banner, and a row lower again under both strips — else a click opened
    // the album a page's worth away.
    let both = both_strips(gui);
    GridShape::for_content(below_strips(gui.room_rect(), both))
}

/// Whether the root wall wears both strips: the mood strip on the row
/// under the controls and the letter strip — alphabetical, 25 albums or
/// more — under it (library-rooms clause 35). An artist's wall has no
/// Filters.
fn both_strips(gui: &mut Gui) -> bool {
    on_root_wall(gui)
        && super::moods::strip_stands(gui)
        && visible_albums(gui).is_some_and(|view| view.len() >= STRIP_MIN_ROWS)
}

/// The wall's rect: the letter strip and the grid a row lower while `both`
/// strips stand; otherwise the mood strip takes the letter strip's free
/// row, and nothing moves.
fn below_strips(content: Rect, both: bool) -> Rect {
    let shift = u16::from(both);
    Rect { y: content.y + shift, height: content.height.saturating_sub(shift), ..content }
}

fn turn_page(gui: &mut Gui, delta: i32) {
    let Some(total) = visible_albums(gui).map(WallView::len) else { return };
    let pages = page_count(total, grid(gui).capacity());
    let w = wall(gui);
    let page = w.page as i32 + delta;
    w.page = page.clamp(0, pages as i32 - 1) as usize;
    w.cursor = 0;
}

/// The strip's jump (library-rooms contract, clause 10): the page that
/// holds the visible album at `at`, with the cursor on it.
fn jump_wall(gui: &mut Gui, at: usize) {
    let capacity = grid(gui).capacity();
    let total = visible_albums(gui).map_or(0, WallView::len);
    if at >= total {
        return;
    }
    let w = wall(gui);
    w.page = at / capacity;
    w.cursor = at % capacity;
}

fn open_album(gui: &mut Gui, index_on_page: usize) {
    let capacity = grid(gui).capacity();
    let at = wall_ref(gui).page * capacity + index_on_page;
    let index = visible_albums(gui).and_then(|view| view.get(at));
    let Some(album) = index.and_then(|i| wall_albums(gui).and_then(|a| a.get(i))).cloned() else {
        return;
    };
    {
        let w = wall(gui);
        w.cursor = index_on_page;
        w.tracks.scroll = 0;
        // The track list inherits the hand: Enter keeps the keyboard's
        // cursor up, a card's click (stowed already) opens it unlit.
        w.tracks.held = w.held;
        w.tracks.reveal = w.held;
    }
    // The card's credit, year and flag ride along (keep-a-copy spec
    // §4.1.3): the same node the pane's own row names.
    let node = LibraryNode::album_of(&album).unwrap_or_else(|| LibraryNode::album("", album.artist.clone()));
    // The App's door drills through the pane's own row when the pane lists
    // this album, so Back restores the wall's list from the trail without
    // asking again (library-rooms contract, clause 6).
    let effects = gui.app.open_library_node(node, false);
    gui.pend(effects);
}

/// The albums side of [`Gui::act`]. Returns true when the act was ours.
pub(crate) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act {
        // The pointer's acts stow the cell cursor (the kit's list-cursor
        // law): a card opens, a page turns, the strip jumps — nothing lit.
        Act::AlbPage(delta) => {
            wall(gui).held = false;
            turn_page(gui, *delta);
        }
        Act::AlbCell(i) => {
            wall(gui).held = false;
            let before = gui.library_place();
            open_album(gui, *i);
            // The filter's prompt shuts, typed against the wall left
            // (browser-top-bar clause 24). By keys Enter is the prompt's own
            // first.
            if gui.library_place() != before {
                gui.app.filtering = false;
            }
        }
        Act::AlbJump(at) => {
            wall(gui).held = false;
            jump_wall(gui, *at);
        }
        _ => return false,
    }
    true
}

/// The albums side of the key handler: Some(quit) when consumed, None to
/// fall through to the global keys. Only called when the Albums room is
/// the active section.
pub(crate) fn handle_key(gui: &mut Gui, key: ratatui::crossterm::event::KeyEvent) -> Option<bool> {
    use ratatui::crossterm::event::KeyCode;

    if drilled_album(gui).is_some() {
        // The kit's list-cursor law, as the Files room: a walking key picks
        // the cursor up then walks, Enter and `a` want it up, Esc stows it
        // before it climbs.
        match key.code {
            KeyCode::Down => gui.walk(List::AlbumTracks, Action::Down),
            KeyCode::Up => gui.walk(List::AlbumTracks, Action::Up),
            KeyCode::PageDown => gui.walk(List::AlbumTracks, Action::PageDown),
            KeyCode::PageUp => gui.walk(List::AlbumTracks, Action::PageUp),
            KeyCode::Enter => gui.row_verb(List::AlbumTracks, Action::Activate),
            KeyCode::Esc if wall_ref(gui).tracks.held => wall(gui).tracks.stow(),
            KeyCode::Char('h') | KeyCode::Backspace | KeyCode::Esc => {
                gui.forward(Action::Back);
            }
            KeyCode::Char('a') => gui.row_verb(List::AlbumTracks, Action::AddToQueue),
            KeyCode::Char('N') => gui.row_verb(List::AlbumTracks, Action::AddNext),
            KeyCode::Char('P') => gui.row_verb(List::AlbumTracks, Action::PlayNow),
            _ => return None,
        }
        return Some(false);
    }

    let capacity = grid(gui).capacity();
    let on_page = page_len(gui, capacity);
    // A walking key picks the cell cursor up — the first press shows it
    // where it rests, the next moves it — Enter wants it up, and Esc stows
    // it before it climbs (the kit's list-cursor law). ↓ and ↑ go from cover
    // to cover, over the rows' ends and held at the page's (the owner's
    // 2026-12-15 answer): a row at a time left the covers inside one out of
    // reach, ← and → turning the page. A page turn is its own feedback, so
    // it turns at once.
    match key.code {
        KeyCode::Left | KeyCode::PageUp => {
            turn_page(gui, -1);
            wall(gui).held = true;
        }
        KeyCode::Right | KeyCode::PageDown => {
            turn_page(gui, 1);
            wall(gui).held = true;
        }
        KeyCode::Down => {
            let w = wall(gui);
            if w.held && on_page > 0 {
                w.cursor = (w.cursor + 1).min(on_page - 1);
            }
            w.held = true;
        }
        KeyCode::Up => {
            let w = wall(gui);
            if w.held {
                w.cursor = w.cursor.saturating_sub(1);
            }
            w.held = true;
        }
        KeyCode::Esc if wall_ref(gui).held => wall(gui).held = false,
        KeyCode::Enter => {
            let w = wall_ref(gui);
            if w.held {
                let cursor = w.cursor;
                open_album(gui, cursor);
            }
        }
        // The artist wall climbs back to the artists; the root wall has
        // nowhere to go.
        KeyCode::Char('h') | KeyCode::Backspace | KeyCode::Esc if !on_root_wall(gui) => {
            gui.forward(Action::Back);
        }
        _ => return None,
    }
    Some(false)
}

/// The wheel turns the wall a page at a time, and scrolls the track list.
pub(crate) fn wheel(gui: &mut Gui, delta: i32) {
    if drilled_album(gui).is_some() {
        gui.act(Act::ScrollBy(List::AlbumTracks, delta));
    } else {
        turn_page(gui, delta);
    }
}

/// The drilled album's footer: the row keys once the cursor is up, else
/// how to pick it up (the kit's list-cursor law).
pub(crate) fn tracks_tips(gui: &Gui) -> std::borrow::Cow<'static, str> {
    if wall_ref(gui).tracks.held { t!("gui.tips.album_tracks") } else { t!("gui.tips.tracks_stowed") }
}

/// How many albums the current page actually shows.
fn page_len(gui: &mut Gui, capacity: usize) -> usize {
    let total = visible_albums(gui).map_or(0, WallView::len);
    total.saturating_sub(wall_ref(gui).page * capacity).min(capacity)
}

// ── What a frame does besides its paint ─────────────────────────────────────

/// The wall's page this frame, as either face draws it.
#[derive(Clone, Debug)]
pub(crate) struct WallPage {
    pub grid: Grid,
    /// The albums on the wall's list, and those a text filter leaves: with
    /// none left there is no card, no pager and no letter.
    pub all: usize,
    pub total: usize,
    /// The page up, from 0, of how many.
    pub page: usize,
    pub pages: usize,
    /// The page's albums, by their places on the list.
    pub visible: Vec<usize>,
    /// The letter strip's, while it stands (library-rooms clause 10): the
    /// initials the albums shown have, and the first album of each by its
    /// place among them. The root wall is alphabetical; an artist's albums
    /// are in the server's order.
    pub letters: Option<([bool; STRIP_BUCKETS], [usize; STRIP_BUCKETS])>,
}

/// What a frame does for the wall on screen besides painting it, once, in
/// the cells' draw order and whichever face draws it: another artist's wall
/// starts afresh, the view follows its list and its filter, the page and the
/// hand are held inside what there is, and the page goes on record and its
/// covers are asked for. None with no session up, and while the list has not
/// landed, when only the first of those is done; with no card to show, the
/// page alone is held.
pub(super) fn wall_slot(gui: &mut Gui) -> Option<WallPage> {
    if !gui.app.connected {
        return None;
    }
    let root = on_root_wall(gui);
    // Another artist's wall starts on its own first page with the cursor
    // stowed: the page and the cell were the last artist's.
    if let Some(artist) = artist_of(&gui.app, root)
        && gui.library.wall.of.as_deref() != Some(artist)
    {
        gui.library.wall = WallState { of: Some(artist.to_string()), ..WallState::default() };
    }
    let total = visible_albums(gui)?.len();
    let all = wall_albums(gui).map_or(0, Vec::len);
    let grid = grid(gui);
    let pages = page_count(total, grid.capacity());
    let w = wall(gui);
    w.page = w.page.min(pages - 1);
    let page = w.page;
    let start = page * grid.capacity();
    let shown = total.saturating_sub(start).min(grid.capacity());
    // Copied off the view the top of this frame brought up to date: the
    // frame writes the Gui below while it reads them.
    let visible = w.view.page(start, shown);
    let letters = (root && total >= STRIP_MIN_ROWS).then_some(w.view.strip);
    if shown > 0 {
        w.cursor = w.cursor.min(shown - 1);
        claim_page(gui, &visible);
    }
    Some(WallPage { grid, all, total, page, pages, visible, letters })
}

/// The covers the page still owes the cache: claimed through the App's own
/// fetch, the whole page in one batch (performance audit #101). The page
/// goes on record first, and only when it moved — a page standing still
/// costs a comparison, not a vector of names — because what is on screen is
/// what the cache must not evict (performance audit #91).
fn claim_page(gui: &mut Gui, visible: &[usize]) {
    let Some(albums) = wall_albums(gui) else { return };
    let page = || visible.iter().filter_map(|&at| albums.get(at)).filter_map(|album| album.album_art_file.as_deref());
    let moved: Option<Vec<String>> =
        (!gui.app.wall_on_view_is(page())).then(|| page().map(str::to_string).collect());
    if let Some(page) = moved {
        gui.app.set_wall_on_view(page);
    }
    let fetches = gui.app.claim_wall_art();
    gui.pend(fetches);
}

/// The cells' cover slots, let go while egui draws the wall, as the queue's
/// are (`queue::let_go_slots`): egui draws its covers in none of them.
#[cfg(feature = "window")]
pub(super) fn let_go_slots(gui: &mut Gui) {
    gui.albums.slots.clear();
}

/// This frame's window on the album's rows, `fit` of them at the most: the
/// first on view and how many, `..` among them. Once a frame, as a list
/// room's (`library::window`): a keyboard move's reveal is spent here, on
/// the rows the face that asks shows. None with no session up, and while the
/// album holds no song, on its way or empty: no row is drawn then, `..`
/// neither. One whose songs a filter hides keeps that row.
pub(super) fn album_slot(gui: &mut Gui, fit: usize) -> Option<(usize, usize)> {
    let pane = &gui.app.library;
    if !gui.app.connected || pane.counts().1 == 0 {
        return None;
    }
    let (len, cursor) = (pane.entries.len(), pane.state.selected());
    Some(wall(gui).tracks.window(len, cursor, fit))
}

/// What the wall on screen draws from where egui draws it, read off the Gui
/// after the cells drew, with what its slot laid out (`wall_slot`): what the
/// cells' wall reads. The slot's reading of the strips stands for the frame,
/// so the lines the face keeps are those its grid was worked out under; the
/// page's cards and their columns are the slot's too. With no session up, the
/// Albums room's name and what a room says then. While the wall's list is
/// first on its way line one is the name, an artist's after the way back to
/// him, and nothing else stands over the words that say so, no line two and
/// no strip (library-rooms clause 38); their lines are kept as they would be.
/// So it is where the list did not come, over a list room's empty words. With
/// no card to show, the words for that. On a peer an artist's line one
/// has the spot the slot settled, which is none for the Albums room, and with
/// the list on its way only says how a copy stands; and either wall's cards
/// have their copies' marks, read from the App's holder, which the slot asked.
#[cfg(feature = "window")]
pub(super) fn wall_view<'a>(gui: &'a Gui, slot: &'a super::middle::RoomSlot) -> egui_view::WallFace<'a> {
    use super::browse::egui_view::{HeadSpot, Letters};
    use egui_view::{Cards, WallBody};
    let Strips { mood, lines, .. } = slot.strips;
    let page = slot.wall.as_ref();
    let artist = artist_of(&gui.app, on_root_wall(gui));
    let head = gui.app.connected.then(|| egui_view::WallHead {
        artist,
        count: page.map(|page| wall_count(gui, page.all)),
        spot: slot.spot.as_ref().and_then(keep_doors::spot_words).map(|spot| HeadSpot::keep(keep_doors::page_id(gui), spot)),
        opener: page.is_some() && super::moods::offered_here(gui),
        pager: page.filter(|page| page.total > 0).map(|page| (page.page + 1, page.pages)),
    });
    let run = || super::moods::strip_run(super::moods::room(gui, gui.active).filter, &rust_i18n::locale());
    let state = wall_ref(gui);
    let body = match page.zip(wall_albums(gui)) {
        _ if !gui.app.connected => WallBody::Disconnected(super::servers::disconnected_view(gui)),
        None if gui.app.library.loading => WallBody::Loading,
        None => WallBody::Empty(t!("gui.lib.empty")),
        Some((page, _)) if page.total == 0 => WallBody::Empty(no_cards(page.all, mood)),
        Some((page, albums)) => WallBody::Cards(Cards {
            albums,
            visible: &page.visible,
            grid: page.grid,
            of: artist,
            art: &gui.app.art,
            held: state.held.then_some(state.cursor),
            marks: if gui.app.session.peer.is_some() {
                page.visible.iter().map(|&at| albums.get(at).and_then(|album| gui.app.keep_card_mark(album))).collect()
            } else {
                Vec::new()
            },
            list: (keep_doors::sig(|hasher| keep_doors::hash_node(gui.app.library_stack.here(), hasher)), gui.app.albums_rev),
        }),
    };
    egui_view::WallFace {
        head,
        // Albums, which hold songs and are none: no verb plays them.
        controls: page.map(|_| super::browse::controls(gui, false, None)),
        lines,
        mood: page.filter(|_| mood).map(|_| run()),
        letters: page.and_then(|page| page.letters).map(|(present, first_of)| Letters { present, first_of }),
        body,
    }
}

/// What the album's page draws from where egui draws it, read off the Gui
/// after the cells drew, with the window its slot laid out (`album_slot`):
/// what the cells' page reads. The frame gives the page its face only while a
/// session is up (`middle::mark`). While the album holds no song it is on its
/// way or empty, and says which; else the pane's whole listing, `..` first
/// and never hidden, its songs in the page's own words. On a peer line one has
/// the spot the slot settled, and the songs on view wear their copies' marks,
/// read from the App's holder, which the slot asked.
#[cfg(feature = "window")]
pub(super) fn album_view<'a>(gui: &'a Gui, slot: &super::middle::RoomSlot) -> egui_view::AlbumFace<'a> {
    use super::browse::egui_view::{Body, HeadSpot, Places, Rows};
    use super::search::RowWords;
    let pane = &gui.app.library;
    let body = match slot.window {
        Some((first, visible)) => Body::Rows(Rows {
            list: List::AlbumTracks,
            entries: &pane.entries,
            places: Places::After(0),
            first,
            visible,
            cursor: wall_ref(gui).tracks.shown(pane.state.selected()),
            playing: gui.app.playing_here(),
            verbs: gui.app.capture.is_none(),
            words: Some(RowWords::Songs(song_words(gui))),
            marks: if gui.app.session.peer.is_some() {
                let shown: Vec<_> = pane.entries.iter().enumerate().skip(first).take(visible).collect();
                keep_doors::row_marks(&gui.app, &shown, false)
            } else {
                Vec::new()
            },
            nothing_matched: super::library::nothing_matched(gui),
        }),
        None if pane.loading => Body::Listing,
        None => Body::Empty(t!("gui.lib.empty")),
    };
    egui_view::AlbumFace {
        head: album_head(gui),
        spot: slot.spot.as_ref().and_then(keep_doors::spot_words).map(|spot| HeadSpot::keep(keep_doors::page_id(gui), spot)),
        controls: super::browse::controls(gui, pane.has_tracks(), None),
        place: keep_doors::sig(|hasher| keep_doors::hash_node(gui.app.library_stack.here(), hasher)),
        body,
    }
}

// ── Drawing ─────────────────────────────────────────────────────────────────

pub(crate) fn draw(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    if !gui.app.connected {
        super::servers::draw_disconnected(frame, gui, content, 0);
        return;
    }
    if drilled_album(gui).is_some() {
        draw_tracks(frame, gui, content);
    } else {
        draw_wall(frame, gui, content);
    }
}

/// The wall's heading: the room's name on the Albums wall, its `count` two
/// cells after — clipped to the cells before the mood `opener` where one
/// stands (library-rooms clause 31); on an artist's wall the way back to
/// the artists, then the artist and its count (library-rooms contract,
/// clause 7) — and, on a connected server, the key word or the artist's
/// copy state 3 cells after them (keep-a-copy spec §4.3, §5.1), the line
/// giving way before `pager` cells at its right as §4.1.4 says.
fn draw_wall_heading(
    frame: &mut Frame,
    gui: &mut Gui,
    content: Rect,
    count: Option<&str>,
    pager: u16,
    opener: Option<u16>,
) {
    let artist = artist_of(&gui.app, on_root_wall(gui)).map(str::to_string);
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let Some(artist) = artist else {
        let heading = t!("gui.nav.albums").to_string();
        put(frame, content.x, content.y, &heading, bold);
        if let Some(count) = count {
            let count_x = content.x + crate::kit::width(&heading) as u16 + 2;
            let cells = opener.map_or(usize::MAX, |x| super::moods::count_cells(count_x, x));
            put(frame, count_x, content.y, &super::bar::clip(count, cells), dim());
        }
        return;
    };
    let cells = |text: &str| crate::kit::width(text) as u16;
    let (back_glyph, forward) = if legacy_conhost() { ("<", ">") } else { ("◂", "▸") };
    let back_full = format!("{back_glyph} {}", t!("gui.nav.artists"));
    let way = format!("{forward} ");
    let spot = keep_doors::page_spot(gui);
    let head = Head::artist_wall(content.width, &back_full, &way, &artist, count, pager, spot.cells);
    let plan = keep_doors::fit(&head);
    // The way back shrinks to its glyph, "▸" going with "Artists" (§4.1.4).
    let back_label = if plan.short { back_glyph.to_string() } else { back_full };
    let back = Rect { x: content.x, y: content.y, width: cells(&back_label), height: 1 };
    let hover = gui.ui.hovers(back);
    put(frame, content.x, content.y, &back_label, if hover { bright_bold() } else { dim() });
    gui.ui.click(back, Act::LibBack);
    if !plan.short {
        put(frame, back.right() + 1, content.y, &way, bold);
    }
    let mut x = content.x + if plan.short { head.lead.1 } else { head.lead.0 };
    put(frame, x, content.y, &plan.subject, bold);
    x += cells(&plan.subject);
    if let Some(count) = count.filter(|_| plan.count) {
        put(frame, x + 2, content.y, count, dim());
        x += 2 + cells(count);
    }
    if let Some(shown) = spot.drawn().filter(|_| plan.spot) {
        keep_doors::draw_spot(frame, gui, x + SPOT_GAP, content.y, shown);
    }
}

/// The wall's marks, asked of the App's holder on a connected server
/// (keep-a-copy spec §5.0): on an artist's wall the artist's own copy first
/// — its header's state — then the page's cards, `visible` by their place
/// in the wall's list.
fn wall_marks(gui: &mut Gui, visible: &[usize]) {
    if gui.app.session.peer.is_none() {
        return;
    }
    let root = on_root_wall(gui);
    let node = if root { LibraryNode::Albums(crate::api::types::MoodFilter::NONE) } else { gui.app.library_stack.here().clone() };
    let own = if root { Own::None } else { Own::ArtistWall };
    let rows_sig = keep_doors::sig(|h| {
        keep_doors::hash_node(&node, h);
        let albums = albums_of(&gui.app, root);
        for album in visible.iter().filter_map(|&at| albums.and_then(|a| a.get(at))) {
            (&album.name, &album.album_artist, album.year).hash(h);
        }
    });
    keep_doors::ask(gui, MarksPage::Library(node), own, rows_sig, |app| {
        let albums = albums_of(app, root);
        visible.iter().filter_map(|&at| albums.and_then(|a| a.get(at))).map(|album| keep_doors::Row::Card(Box::new(album.clone()))).collect()
    });
}

/// What the cells do on a peer besides paint, where egui draws the wall: its
/// marks asked, `visible` the cards of its page by their places on the list,
/// none while the list has not landed or a filter leaves none; and then an
/// artist's wall's spot, which reads them. The Albums room's has none.
#[cfg(feature = "window")]
pub(super) fn wall_duties(gui: &mut Gui, visible: &[usize]) -> Option<keep_doors::PageSpot> {
    wall_marks(gui, visible);
    (!on_root_wall(gui)).then(|| keep_doors::page_spot(gui))
}

pub(crate) fn draw_wall(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    let Some(WallPage { grid, all, total, page, pages, visible, letters }) = wall_slot(gui) else {
        wall_marks(gui, &[]);
        draw_wall_heading(frame, gui, content, None, 0, None);
        // Nothing is on its way once the ask has failed.
        let (words, ink) =
            if gui.app.library.loading { (t!("gui.alb.loading"), accent()) } else { (t!("gui.lib.empty"), dim()) };
        put(frame, content.x, content.y + 3, &words, ink);
        return;
    };
    super::draw_bar_controls(frame, gui, content, content.y + 1);
    // The mood strip on the row under the controls, the letter strip's
    // (library-rooms clause 35): where both stand the letter strip and the
    // grid stand a row lower.
    let mooded = super::moods::strip_stands(gui);
    super::moods::draw_strip(frame, gui, content, content.y + 2);
    let body = below_strips(content, mooded && letters.is_some());

    let shape = GridShape::for_content(body);
    let capacity = grid.capacity();
    // The pager's place: two arrows around "page/pages" at the line's
    // right, drawn once there are albums to page through.
    let label = format!("{}/{}", page + 1, pages);
    let fwd_x = content.right().saturating_sub(2);
    let label_x = fwd_x.saturating_sub(crate::kit::width(&label) as u16 + 1);
    let back_x = label_x.saturating_sub(2);
    let paged = all > 0 && total > 0;
    // The opener at its fixed column, left of the pager (clause 31) — drawn
    // before any empty wording, so the way back is always on screen.
    let opener = super::moods::offered_here(gui).then(|| {
        let w = crate::kit::width(&super::moods::opener_word(&rust_i18n::locale())) as u16;
        let at = super::moods::OpenerAt::BeforePager(if paged { back_x } else { u16::MAX });
        super::moods::opener_x(content, at, w)
    });
    // The count after the name, whatever the wall holds — the honest count
    // is never dropped (browser-top-bar clause 3) — ending two cells before
    // the opener, its words clipped where a wide pager pulls the opener onto
    // them.
    let count = wall_count(gui, all);
    if !paged {
        wall_marks(gui, &[]);
        draw_wall_heading(frame, gui, content, Some(&count), 0, opener);
        if let Some(x) = opener {
            super::moods::draw_opener(frame, gui, x, content.y);
        }
        put(frame, content.x, body.y + 3, &no_cards(all, mooded), dim());
        return;
    }

    // The page's cards' marks, asked before the heading draws: an artist's
    // own copy state rides it (keep-a-copy spec §5.0).
    wall_marks(gui, &visible);
    // The pager's cells, from its ◂ to the content's edge.
    let pager = crate::kit::width(&label) as u16 + 5;
    draw_wall_heading(frame, gui, content, Some(&count), pager, opener);
    if let Some(x) = opener {
        super::moods::draw_opener(frame, gui, x, content.y);
    }

    if let Some((present, first_of)) = letters {
        let strip = Rect { x: content.x, y: body.y + 2, width: content.width, height: 1 };
        crate::kit::letter_strip(frame, &mut gui.ui, strip, &present, move |bucket| Act::AlbJump(first_of[bucket]));
    }

    // The pager: each end dim when there is nothing further that way.
    let (back_glyph, fwd_glyph) = if legacy_conhost() { ("<", ">") } else { ("◂", "▸") };
    for (x, glyph, delta, live) in [
        (back_x, back_glyph, -1i32, page > 0),
        (fwd_x, fwd_glyph, 1, page + 1 < pages),
    ] {
        let rect = Rect { x, y: content.y, width: 1, height: 1 };
        let hover = live && gui.ui.hovers(rect);
        let style = match (live, hover) {
            (false, _) => dim(),
            (true, true) => bright_bold(),
            (true, false) => Style::default().fg(th().accent),
        };
        put(frame, x, content.y, glyph, style);
        if live {
            gui.ui.click(rect, Act::AlbPage(delta));
        }
    }
    put(frame, label_x, content.y, &label, dim());

    // The slots, one per cell, forked from the probed answer so each has
    // its own caches.
    while gui.albums.slots.len() < capacity {
        let fork = gui.app.graphics.fork();
        gui.albums.slots.push(Slot::new(fork));
    }
    // And no more than this window's widest page — the queue panel closed —
    // could use: a terminal that shrank lets the rest go (a kitty slot's
    // picture deleted after this frame), where they used to hold the
    // largest page ever drawn for the session; a panel toggle keeps its
    // warm slots, the queue's own slack (performance audit #95).
    let window = frame.area();
    let widest = GridShape::for_content(super::content_rect(
        window.width,
        window.height,
        false,
        gui.footer(),
    ));
    gui.albums.slots.truncate(capacity.max(widest.capacity()));
    // A cover per cell whichever wall is up: the slots are the room's, keyed
    // by what they last drew.

    // The cards' copies, in their year lines (keep-a-copy spec §5.2): a
    // connected server's only.
    let marks: Vec<Option<JobMark>> = match (gui.app.session.peer.is_some(), wall_albums(gui)) {
        (true, Some(albums)) => {
            visible.iter().filter_map(|&at| albums.get(at)).map(|album| gui.app.keep_card_mark(album)).collect()
        }
        _ => Vec::new(),
    };

    // Split borrows: the page's rows are READ from the App while each
    // slot's caches are written — disjoint fields of the one Gui. This is
    // what lets a frame draw the wall without cloning a page of albums,
    // or worse, their decoded covers (fifty kilobytes of pixels apiece,
    // ten times a second, for nothing).
    let pace = Pace::frame();
    {
        let root = on_root_wall(gui);
        let Gui { app, albums: albums_ui, library, ui, .. } = &mut *gui;
        let AlbumsUi { slots, wall: root_wall } = albums_ui;
        let wall: &WallState = if root { root_wall } else { &library.wall };
        let Some(albums) = albums_of(app, root) else { return };
        let of = artist_of(app, root);
        for (i, album) in visible.iter().filter_map(|&at| albums.get(at)).enumerate() {
            let cell = shape.cell(i);
            if cell.bottom() > content.bottom() {
                break;
            }
            let cover = Rect { x: cell.x, y: cell.y, width: COVER_W, height: COVER_H };
            let art = album
                .album_art_file
                .as_deref()
                .and_then(|file| app.art.get(file))
                .and_then(|art| art.as_ref());
            match art {
                // Text where an overlay stood last frame (the header
                // dropdown reaches the wall's first row), pixels elsewhere.
                Some(art) if ui.covered_last_frame(cover) => {
                    slots[i].draw_mosaic(frame, cover, art)
                }
                Some(art) => slots[i].draw_paced(frame, cover, art, &pace),
                // No cover (yet): the empty slot frame, the card's own idiom.
                None => super::bar::cover_slot(frame, cover.x, cover.y, cover.width, cover.height),
            }

            let (name, below) = card_lines(album, of);
            let name_y = cell.y + COVER_H;
            let selected = wall.held && wall.cursor == i;
            let cell_hover = ui.hovers(cell);
            let name_rect = Rect { x: cell.x, y: name_y, width: COVER_W, height: 1 };
            if selected {
                frame.render_widget(ratatui::widgets::Block::default().style(sel()), name_rect);
            }
            let name_style = match (selected, cell_hover) {
                (true, _) => sel().add_modifier(Modifier::BOLD),
                (false, true) => bright_bold(),
                (false, false) => Style::default(),
            };
            put(frame, cell.x, name_y, &super::bar::clip(&name, COVER_W as usize), name_style);

            // A copy's state takes the year line in its token, Discover's
            // tile words — the selection's colours under the hand; with
            // none the year returns.
            if let Some(mark) = marks.get(i).copied().flatten() {
                let style = if selected { sel() } else { keep::mark_style(mark) };
                put(frame, cell.x, name_y + 1, &super::bar::clip(&keep::mark_word(mark), COVER_W as usize), style);
            } else if !below.is_empty() {
                let bstyle = if selected { sel() } else { dim() };
                put(
                    frame,
                    cell.x,
                    name_y + 1,
                    &super::bar::clip(&below, COVER_W as usize),
                    bstyle,
                );
            }
            ui.note_narrowed(cell);
            ui.click(cell, Act::AlbCell(i));
        }
    }
    // Slots the budget turned away want the very next frame, not the next
    // poll tick — the event loop shortens its wait while this stands.
    if pace.starved() {
        gui.hot = true;
    }
}

/// The album page's marks, asked of the App's holder on a connected server
/// (keep-a-copy spec §5.0): the album's own copy first — its header's
/// state, once its credit is known — then the songs on screen, by the
/// block that holds them.
fn tracks_marks(gui: &mut Gui, (first, visible): (usize, usize)) {
    if gui.app.session.peer.is_none() {
        return;
    }
    let node = gui.app.library_stack.here().clone();
    let near = keep_doors::near(first, visible, gui.app.library.entries.len());
    let rows_sig = keep_doors::sig(|h| {
        keep_doors::hash_node(&node, h);
        let rows: Vec<(usize, &crate::tui::app::Entry)> =
            gui.app.library.entries.iter().enumerate().skip(near.start).take(near.len()).collect();
        keep_doors::hash_rows(&rows, h);
    });
    keep_doors::ask(gui, MarksPage::Library(node), Own::AlbumPage, rows_sig, |app| {
        let rows: Vec<(usize, &crate::tui::app::Entry)> = app.library.entries.iter().enumerate().skip(near.start).take(near.len()).collect();
        keep_doors::list_rows(&rows, false)
    });
}

/// What the cells do on a peer besides paint, where egui draws the album's
/// page: its marks asked, over the slot's `window` on its rows or with none on
/// view, and then the page's spot, which reads them.
#[cfg(feature = "window")]
pub(super) fn page_duties(gui: &mut Gui, window: Option<(usize, usize)>) -> keep_doors::PageSpot {
    tracks_marks(gui, window.unwrap_or_default());
    keep_doors::page_spot(gui)
}

pub(crate) fn draw_tracks(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    let list = Rect {
        x: content.x,
        y: content.y + 3,
        width: content.width.saturating_sub(2),
        height: content.height.saturating_sub(3),
    };
    // The rows on screen, and their marks asked before the header draws:
    // the album's own copy state stands on it (keep-a-copy spec §5.0).
    let window = album_slot(gui, list.height as usize);
    tracks_marks(gui, window.unwrap_or_default());

    // The way back leads the header, then the album's own name, its credit
    // and its year beside it, the count at the right; on a connected server
    // the key word or the album's copy state 3 cells after those (keep-a-
    // copy spec §4.2, §5.1), the line giving way as §4.1.4 says.
    let cells = |text: &str| crate::kit::width(text) as u16;
    let AlbumHead { back, title, credit, named, year, count } = album_head(gui);
    let back_glyph = super::back_glyph();
    let back_full = format!("{back_glyph} {back}");
    let year = year.map(|year| format!(" · {year}")).unwrap_or_default();
    let count = count.unwrap_or_default();
    let spot = keep_doors::page_spot(gui);
    // Planned to the count's place one cell in from the edge (browser-top-bar
    // clause 1).
    let head = Head::album_page(content.width.saturating_sub(1), &back_full, &title, credit.as_deref(), &year, &count, spot.cells);
    let plan = keep_doors::fit_album(&head, named);
    let back_label = if plan.short { back_glyph.to_string() } else { back_full };
    let back = Rect { x: content.x, y: content.y, width: cells(&back_label), height: 1 };
    let hover = gui.ui.hovers(back);
    put(frame, content.x, content.y, &back_label, if hover { bright_bold() } else { dim() });
    // Back itself, not the Parent row's activation: the row is not there
    // while the tracks are still being asked for.
    gui.ui.click(back, Act::LibBack);
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let mut x = content.x + if plan.short { head.lead.1 } else { head.lead.0 };
    put(frame, x, content.y, &plan.subject, bold);
    x += cells(&plan.subject);
    if let Some(credit) = &plan.credit {
        put(frame, x, content.y, credit, bold);
        x += cells(credit);
    }
    if plan.year {
        put(frame, x, content.y, &year, dim());
        x += head.year;
    }
    if plan.count {
        put(frame, super::right_at(content, &count), content.y, &count, dim());
    }
    if let Some(shown) = spot.drawn().filter(|_| plan.spot) {
        keep_doors::draw_spot(frame, gui, x + SPOT_GAP, content.y, shown);
    }
    super::draw_bar_controls(frame, gui, content, content.y + 1);

    let Some((first, visible)) = window else {
        // The wait while the tracks are asked for; after a failed or empty
        // answer, the empty words — "listing…" forever said nothing true.
        if gui.app.library.loading {
            put(frame, content.x, content.y + 3, &t!("busy.listing"), accent());
        } else {
            put(frame, content.x, content.y + 3, &t!("gui.lib.empty"), dim());
        }
        return;
    };

    let selected = gui.app.library.state.selected();
    // Lit only while the keyboard holds it (the kit's list-cursor law).
    let shown = wall_ref(gui).tracks.shown(selected);
    let entries = &gui.app.library.entries;

    let rows: Vec<(usize, &crate::tui::app::Entry)> =
        entries.iter().enumerate().skip(first).take(visible).collect();
    let len = entries.len();
    let playing = gui.app.playing_here();
    // The songs' copies in their lead (keep-a-copy spec §5.3).
    let marks = keep_doors::row_marks(&gui.app, &rows, false);
    let words = song_words(gui);
    super::draw_worded_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        &marks,
        list,
        shown,
        List::AlbumTracks,
        gui.app.capture.is_none(),
        super::Words::Album(&words),
    );
    scroll_list(
        frame,
        &mut gui.ui,
        Rect { x: content.right() - 1, y: list.y, width: 1, height: list.height },
        len,
        visible,
        first,
        Act::ScrollBy(List::AlbumTracks, -1),
        Act::ScrollBy(List::AlbumTracks, 1),
        |first| Act::ScrollTo(List::AlbumTracks, first),
    );
    // A filter that left only the way out says so under it, as in a genre.
    if super::library::nothing_matched(gui) && list.height > 1 {
        put(frame, list.x, list.y + 1, &t!("gui.files.empty"), dim());
    }
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::super::RowVerb;
    use super::*;
    use crate::tui::app::{Tab};
    use crate::api::types::Album;
    use crate::config::Config;
    use crate::tui::app::{App, Effect};
    use crate::tui::worker::{ApiCmd, Event, LibraryData};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// English words under assertion: the locale lock, and English pinned —
    /// the locale is process-wide, and the tests that switch it hold the
    /// lock while they draw in another language.
    fn english() -> std::sync::RwLockReadGuard<'static, ()> {
        let guard = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale("en");
        guard
    }

    pub(super) fn album(name: &str, artist: &str, year: i32, art: Option<&str>) -> Album {
        Album {
            name: Some(name.to_string()),
            artist: Some(artist.to_string()),
            year: Some(year),
            album_art_file: art.map(str::to_string),
            ..Default::default()
        }
    }

    /// A connected Gui on the Albums section with `n` albums standing —
    /// arrived at the way a user arrives: the nav click opens the drill,
    /// and the wall is the server's reply to it.
    pub(super) fn wall_gui(n: usize) -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.app.connected = true;
        gui.queue_open = false;
        gui.act(Act::Nav(super::super::ALBUMS_NAV));
        let albums = (0..n)
            .map(|i| {
                album(
                    &format!("Album {i:02}"),
                    &format!("Artist {i:02}"),
                    2000 + i as i32,
                    Some(&format!("aa{i:02}.jpeg")),
                )
            })
            .collect();
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Albums(crate::api::types::MoodFilter::NONE),
            dest: Tab::Library,
            data: LibraryData::Albums(albums),
        });
        gui.pend(effects);
        gui.pending.clear(); // the nav's own fetch is not under test
        gui
    }

    fn draw(gui: &mut Gui) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        let area = *buffer.area();
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    /// Every kitty transmission a frame's cells carry: the image id's low
    /// 24 bits — what a placeholder's colour names — and the first pixel.
    fn transmissions(buffer: &ratatui::buffer::Buffer) -> Vec<(u32, [u8; 3])> {
        use base64::Engine;
        let mut sent = Vec::new();
        for cell in &buffer.content {
            let symbol = cell.symbol();
            for (at, _) in symbol.match_indices("a=T,") {
                let head = &symbol[..at];
                let id = &head[head.rfind("i=").unwrap() + 2..];
                let id: u32 = id.split(',').next().unwrap().parse().unwrap();
                let data = at + symbol[at..].find(';').unwrap() + 1;
                let pixel = &symbol[data..data + 4];
                let pixel = base64::engine::general_purpose::STANDARD.decode(pixel).unwrap();
                sent.push((id & 0xFF_FFFF, [pixel[0], pixel[1], pixel[2]]));
            }
        }
        sent
    }

    /// Every picture row on screen: its first cell, and the image id its
    /// placeholders name in their foreground colour. Since ratatui-image
    /// 11.1 a placeholder is one a cell and the colour is the cell's own;
    /// a row's first cell is the one whose placeholder carries the row's
    /// diacritics, the rest of the row being bare placeholders.
    fn placeholders(buffer: &ratatui::buffer::Buffer) -> Vec<(u16, u16, u32)> {
        let area = *buffer.area();
        let mut rows = Vec::new();
        for y in 0..area.height {
            for x in 0..area.width {
                let cell = &buffer[(x, y)];
                let symbol = cell.symbol();
                let starts_row = symbol.contains('\u{10EEEE}') && !symbol.ends_with('\u{10EEEE}');
                if starts_row && let ratatui::style::Color::Rgb(r, g, b) = cell.fg {
                    rows.push((x, y, (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)));
                }
            }
        }
        rows
    }

    #[test]
    fn an_overlay_opening_as_the_page_turns_leaves_no_cover_of_the_last_page() {
        // The header dropdown opens on the frame the next page's pixels go
        // out, over the first cells they ride in. A slot keeps one kitty id
        // for life (#94), so its placeholders showed what the id held — the
        // last page's cover — until the slot drew another album. The
        // frame's check sends what it lost with the next frame that draws
        // the picture (the integration check of performance audit #95).
        use ratatui_image::picker::ProtocolType;
        use std::collections::HashMap;

        type Store = HashMap<u32, [u8; 3]>;
        fn frame(gui: &mut Gui, terminal: &mut Terminal<TestBackend>, store: &mut Store) {
            terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
            store.extend(transmissions(terminal.backend().buffer()));
        }
        fn settle(gui: &mut Gui, terminal: &mut Terminal<TestBackend>, store: &mut Store) {
            for _ in 0..20 {
                frame(gui, terminal, store);
                if !gui.hot && !gui.ui.stale() {
                    break;
                }
            }
        }

        let mut gui = wall_gui(60);
        // Saved servers enough for the dropdown to reach the wall's first row.
        for i in 0..8 {
            gui.config.servers.push(crate::config::ServerEntry {
                url: format!("http://server{i}.local:3000"),
                ..Default::default()
            });
        }
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        let colour =
            |i: usize| [(i * 37 % 251) as u8 + 1, (i * 91 % 241) as u8 + 1, (i * 13 % 239) as u8 + 1];
        for i in 0..60 {
            let rgb = (0..128 * 128).flat_map(|_| colour(i)).collect();
            let art = crate::tui::art::Art::from_rgb(128, 128, rgb).unwrap();
            gui.app.art.insert(format!("aa{i:02}.jpeg"), Some(art));
        }
        // What the terminal's image store holds, as the frames fill it.
        let mut store = HashMap::new();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        settle(&mut gui, &mut terminal, &mut store);

        gui.act(Act::AlbPage(1));
        gui.act(Act::SrvMenu);
        frame(&mut gui, &mut terminal, &mut store);
        gui.act(Act::SrvCloseDrop);
        settle(&mut gui, &mut terminal, &mut store);

        let shape = GridShape::for_content(gui.room_rect());
        let page = wall_ref(&gui).page;
        assert_eq!(page, 1);
        let shown = placeholders(terminal.backend().buffer());
        assert!(shown.len() >= shape.capacity(), "a page of pictures: {}", shown.len());
        for (x, y, id) in shown {
            let Some(i) = (0..shape.capacity()).find(|&i| {
                let cell = shape.cell(i);
                x == cell.x && (cell.y..cell.y + COVER_H).contains(&y)
            }) else {
                continue;
            };
            let album = page * shape.capacity() + i;
            assert_eq!(store.get(&id), Some(&colour(album)), "cell {i}, row {y}: album {album}'s");
        }
    }

    #[test]
    fn the_slots_follow_the_window_not_the_largest_page_ever_drawn() {
        // Each slot holds an encoded picture; a window that shrank used to
        // keep the big page's worth for the session (performance audit #95).
        fn slots_at(gui: &mut Gui, width: u16, height: u16) -> usize {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
            gui.albums.slots.len()
        }
        let widest = |width, height| {
            GridShape::for_content(super::super::content_rect(width, height, false, false)).capacity()
        };
        let mut gui = wall_gui(300);
        assert_eq!(slots_at(&mut gui, 200, 60), widest(200, 60));
        // The queue panel takes a few columns of cells; their slots stay
        // warm for the panel closing again.
        gui.queue_open = true;
        assert_eq!(slots_at(&mut gui, 200, 60), widest(200, 60));
        // A smaller window lets the rest go.
        assert_eq!(slots_at(&mut gui, 120, 40), widest(120, 40));
        assert!(widest(120, 40) < widest(200, 60));
    }

    #[test]
    fn the_bar_filters_the_wall_and_gates_its_verbs() {
        let _en = english();
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut gui = wall_gui(25);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("/ filter"), "the bar reaches the wall:\n{text}");
        assert!(!text.contains("▸ play"), "albums are containers — no play verb:\n{text}");

        // f opens the App's own prompt; typing narrows the wall live.
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        assert!(gui.app.filtering, "f reaches the bar in this room too");
        for c in "album 07".chars() {
            super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Album 07"), "the match stands:\n{text}");
        assert!(!text.contains("Album 01"), "the rest of the wall folded:\n{text}");
        assert!(text.contains("1 of 25"), "the honest count:\n{text}");

        // Enter keeps it; the one visible cell opens the matching album,
        // not whatever lived at that grid index unfiltered.
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        gui.pending.clear();
        gui.act(Act::AlbCell(0));
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Library { node: LibraryNode::Album { name, .. }, .. })
                    if name == "Album 07"
            )),
            "the filtered cell maps home: {:?}",
            gui.pending
        );
    }

    #[test]
    fn a_standing_filter_is_matched_once_not_every_frame() {
        let _en = english();
        // Performance audit #103: the view stands between frames and keys,
        // and a new needle is what rebuilds it.
        let mut gui = wall_gui(25);
        gui.app.library.apply_filter("album 1".into());
        draw(&mut gui);
        let built = gui.albums.wall.view.shown.as_ref().map(|shown| shown.as_ptr());
        assert!(built.is_some(), "a filter stands, so the view names its albums");
        draw(&mut gui);
        turn_page(&mut gui, 1);
        assert_eq!(
            gui.albums.wall.view.shown.as_ref().map(|shown| shown.as_ptr()),
            built,
            "the next frame and the key read the same view"
        );

        gui.app.library.apply_filter("album 12".into());
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Album 12"), "the new needle narrows the wall:\n{text}");
        assert!(!text.contains("Album 13"), "and the old view is gone:\n{text}");
        assert!(text.contains("1 of 25"), "the count agrees:\n{text}");

        gui.app.library.apply_filter(String::new());
        assert!(visible_albums(&mut gui).is_some_and(|view| view.shown.is_none() && view.len() == 25));
    }

    #[test]
    fn a_click_after_the_filter_moved_opens_from_the_new_view() {
        // Events land between a frame and the next key: the view the last
        // frame drew is stale by then, and the cell must map through the
        // current one.
        let mut gui = wall_gui(25);
        gui.app.library.apply_filter("album 07".into());
        draw(&mut gui);
        gui.app.library.apply_filter("album 1".into());
        gui.pending.clear();
        gui.act(Act::AlbCell(0));
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Library { node: LibraryNode::Album { name, .. }, .. })
                    if name == "Album 10"
            )),
            "the first cell of the new view: {:?}",
            gui.pending
        );
    }

    #[test]
    fn a_new_list_of_the_same_length_re_letters_the_strip() {
        // The unfiltered view is only a length — but the strip reads the
        // names, and the server can answer again with as many albums (a
        // re-ask, a switch to a library of the same size). The App's
        // revision is what tells the lists apart.
        let mut gui = wall_gui(30);
        draw(&mut gui);
        let (a, z) = (crate::kit::letter_bucket("A"), crate::kit::letter_bucket("Z"));
        assert!(gui.albums.wall.view.strip.0[a] && !gui.albums.wall.view.strip.0[z]);

        let zebras = (0..30).map(|i| album(&format!("Zebra {i:02}"), "Herd", 2000, None)).collect();
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Albums(crate::api::types::MoodFilter::NONE),
            dest: Tab::Library,
            data: LibraryData::Albums(zebras),
        });
        gui.pend(effects);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Zebra 00"), "the new list is on the wall:\n{text}");
        let present = gui.albums.wall.view.strip.0;
        assert!(present[z] && !present[a], "and the strip reads its names: {present:?}");
    }

    #[test]
    fn typing_a_filter_never_queues_a_row() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The letter-steal guard: the filter gate outranks the room's own
        // keys, so an 'a' typed into the prompt must not queue-add.
        let mut gui = wall_gui(3);
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert_eq!(gui.app.library.filter, "a", "the letter reached the prompt");
        assert!(gui.app.queue.items.is_empty(), "and queued nothing");
    }

    #[test]
    fn the_wall_pages_with_arrows_and_clamps_at_the_ends() {
        let _en = english();
        let mut gui = wall_gui(25);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("Album 00"), "page one leads with the first album");
        assert!(all.contains("2000 · Arti"), "the year and artist ride under the name");
        assert!(all.contains("1/3"), "25 albums at 10 a page is three pages");
        assert!(all.contains(&super::super::discover::plural("gui.alb.count", 25)));

        turn_page(&mut gui, 1);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("2/3"));
        assert!(all.contains("Album 10"), "page two picks up where one left off");
        assert!(!all.contains("Album 00"));

        turn_page(&mut gui, 1);
        turn_page(&mut gui, 1);
        assert_eq!(gui.albums.wall.page, 2, "the last page is the floor of forward");
        turn_page(&mut gui, -1);
        turn_page(&mut gui, -1);
        turn_page(&mut gui, -1);
        assert_eq!(gui.albums.wall.page, 0, "and the first of back");
    }

    #[test]
    fn the_wall_lights_a_cell_only_for_the_keyboard() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The kit's list-cursor law on the grid: no cell lit on arrival,
        // Enter opens nothing yet, ↓ picks the cursor up where it rests,
        // the next ↓ moves it a cover, Esc stows it, a card's click stows it.
        let mut gui = wall_gui(25);
        draw(&mut gui);
        gui.pending.clear(); // the nav's own fetch and the covers are not under test
        assert!(!gui.albums.wall.held, "no cell lit on arrival");
        let key = |gui: &mut Gui, code| {
            super::super::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        };
        let opened = |gui: &Gui| {
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Library { node: LibraryNode::Album { .. }, .. })
            ))
        };
        key(&mut gui, KeyCode::Enter);
        assert!(!opened(&gui), "Enter on a stowed cursor opens nothing");
        key(&mut gui, KeyCode::Down);
        assert!(gui.albums.wall.held && gui.albums.wall.cursor == 0, "↓ lights the resting cell, unmoved");
        key(&mut gui, KeyCode::Down);
        assert_eq!(gui.albums.wall.cursor, 1, "the next ↓ moves to the next cover");
        key(&mut gui, KeyCode::Esc);
        assert!(!gui.albums.wall.held, "Esc stows it");
        key(&mut gui, KeyCode::Down);
        gui.act(Act::AlbCell(1));
        assert!(!gui.albums.wall.held, "a card's click stows the cursor");
        assert!(!gui.albums.wall.tracks.held, "and the tracks open unlit");
        assert!(opened(&gui), "but the album opens: {:?}", gui.pending);
    }

    /// ↓ goes from cover to cover in reading order, onto the next row where
    /// one ends, and ↑ back the same way; each is held at the page's ends,
    /// on a last page that is not full too. The first of either only shows
    /// the hand where it rests, and ← → turn the page (the owner's
    /// 2026-12-15 answer). Guards ↑ ↓ jumping a whole row, which left every
    /// cover between a row's first and its last out of the keyboard's reach.
    #[test]
    fn up_and_down_visit_every_cover_of_a_page_in_order_and_stop_at_its_ends() {
        let mut gui = wall_gui(25);
        draw(&mut gui);
        let at = |gui: &Gui| (gui.albums.wall.page, gui.albums.wall.cursor, gui.albums.wall.held);
        // Two rows of five at this size, and five covers on the third page.
        let opens = |gui: &mut Gui, album: usize| {
            let held = held_card(gui).and_then(|card| card.name);
            assert_eq!(held, Some(format!("Album {album:02}")), "the hand's album");
        };
        press(&mut gui, KeyCode::Up);
        assert_eq!(at(&gui), (0, 0, true), "the first ↑ only shows the hand");
        press(&mut gui, KeyCode::Esc);
        press(&mut gui, KeyCode::Down);
        assert_eq!(at(&gui), (0, 0, true), "and so does the first ↓");
        opens(&mut gui, 0);
        for cover in 1..10 {
            press(&mut gui, KeyCode::Down);
            assert_eq!(at(&gui), (0, cover, true), "↓ to the next cover");
            opens(&mut gui, cover);
        }
        press(&mut gui, KeyCode::Down);
        assert_eq!(at(&gui), (0, 9, true), "↓ stops at the page's last");
        for cover in (0..9).rev() {
            press(&mut gui, KeyCode::Up);
            assert_eq!(at(&gui), (0, cover, true), "↑ to the one before");
        }
        press(&mut gui, KeyCode::Up);
        assert_eq!(at(&gui), (0, 0, true), "↑ stops at its first");

        press(&mut gui, KeyCode::Down);
        press(&mut gui, KeyCode::Right);
        assert_eq!(at(&gui), (1, 0, true), "→ turns the page, the hand on its first");
        press(&mut gui, KeyCode::PageDown);
        opens(&mut gui, 20);
        for _ in 0..9 {
            press(&mut gui, KeyCode::Down);
        }
        assert_eq!(at(&gui), (2, 4, true), "the last page ends where its covers do");
        opens(&mut gui, 24);
        press(&mut gui, KeyCode::Left);
        assert_eq!(at(&gui), (1, 0, true), "← turns it back");
    }

    #[test]
    fn a_return_to_the_wall_stands_over_its_own_drill() {
        use crate::tui::worker::LibraryNode;
        // The wall drew the cached albums over whatever list the shared pane
        // held from another room: its verbs, count and Back ran on that.
        let mut gui = wall_gui(5);
        let effects = gui.app.open_library_node(LibraryNode::Recent(crate::api::types::MoodFilter::NONE), true);
        gui.pend(effects);
        gui.pending.clear();
        gui.act(Act::Nav(super::super::ALBUMS_NAV));
        assert!(matches!(gui.app.library_node(), LibraryNode::Albums(_)), "the drill is the wall's again");
        assert_eq!(gui.app.library.entries.len(), 6, "seated from the cache: the parent and five albums");
        assert!(
            !gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Library { .. }))),
            "without a request: {:?}",
            gui.pending
        );
    }

    #[test]
    fn a_cell_opens_its_album_through_the_library_drill() {
        let mut gui = wall_gui(25);
        draw(&mut gui);
        turn_page(&mut gui, 1);
        open_album(&mut gui, 1); // second cell of page two: Album 11
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Library {
                    node: LibraryNode::Album { name, .. },
                    dest: Tab::Library,
                    ..
                }) if name == "Album 11"
            )),
            "the drill rode out as the App's own fetch: {:?}",
            gui.pending
        );
        assert!(drilled_album(&gui).is_some(), "the view is the track list now");

        // The reply lands: rows on screen, and the Parent row is the way
        // back — its Activate pops the drill and the wall's list comes back
        // from the trail, without a request (library-rooms contract,
        // clause 6).
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Album {
                name: "Album 11".into(),
                artist: Some("Artist 11".into()),
                album_artist: crate::api::types::AlbumCredit::Unknown,
                year: Some(2011),
                compilation: false,
            },
            dest: Tab::Library,
            data: LibraryData::Tracks(vec![crate::api::types::Track {
                filepath: "music/a.mp3".into(),
                metadata: crate::api::types::TrackMetadata {
                    title: Some("Opening Night".into()),
                    duration: Some(200.0),
                    ..Default::default()
                },
            }]),
        });
        gui.pend(effects);
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("Album 11 — Artist 11"), "the header names the album");
        assert!(all.contains("Opening Night"), "its tracks are rows");

        gui.pending.clear();
        gui.act(Act::PaneRow(List::AlbumTracks, 0, RowVerb::Open));
        assert!(drilled_album(&gui).is_none(), "the Parent row walks back to the wall");
        assert!(
            !gui.pending
                .iter()
                .any(|e| matches!(e, Effect::Api(ApiCmd::Library { node: LibraryNode::Albums(_), .. }))),
            "the wall's list is back from the trail, not re-asked: {:?}",
            gui.pending
        );
        assert!(gui.app.library.entries.len() > 1, "the pane holds the album rows again");
    }

    // ── An album's songs, and a wall's cards ─────────────────────────────

    use crate::api::types::{AlbumCredit, Track, TrackMetadata};

    /// A song of an album, its title `title` and its artist `artist`, at
    /// `at`: its disk and its number there.
    pub(super) fn song(title: &str, artist: &str, at: (Option<u32>, Option<u32>)) -> Track {
        Track {
            filepath: format!("music/{title}.mp3"),
            metadata: TrackMetadata {
                title: Some(title.to_string()),
                artist: Some(artist.to_string()),
                disk: at.0,
                track: at.1,
                duration: Some(8.0),
                ..Default::default()
            },
        }
    }

    /// A page named Cassini with the credit `credit`.
    fn credited(credit: AlbumCredit) -> LibraryNode {
        LibraryNode::Album { name: "Cassini".into(), artist: None, album_artist: credit, year: None, compilation: false }
    }

    fn by(credit: &str) -> LibraryNode {
        credited(AlbumCredit::Known(credit.into()))
    }

    /// The Albums room inside `node`, its `songs` landed.
    pub(super) fn page_gui(node: LibraryNode, songs: Vec<Track>) -> Gui {
        let mut gui = wall_gui(1);
        let effects = gui.app.open_library_node(node.clone(), false);
        gui.pend(effects);
        let generation = gui.app.session_gen();
        let data = LibraryData::Tracks(songs);
        let effects = gui.app.apply_event(Event::Library { generation, node, dest: Tab::Library, data });
        gui.pend(effects);
        gui.pending.clear();
        gui
    }

    /// The page's first `n` rows under `..`, from their lead to the cells
    /// before the length.
    fn song_rows(gui: &mut Gui, n: usize) -> Vec<String> {
        let rows = draw(gui);
        assert_eq!(cells(&rows[5], 17, 85).trim_end(), "  ..", "`..` where it always stood: {}", rows.join("\n"));
        rows[6..6 + n].iter().map(|row| cells(row, 17, 85).trim_end().to_string()).collect()
    }

    /// An album's page says its artist once, in its head, and its songs by
    /// their number and title (the owner's 2026-12-15 answer): the numbers
    /// right-aligned in a column as wide as the widest, and a song's artist
    /// after its title only where it is not the album's, compared as the
    /// server compares names. Guards the artist on every row of its own
    /// album, and a guest's song that does not say whose it is.
    #[test]
    fn an_albums_songs_say_their_number_and_title_and_only_another_artist() {
        let _en = english();
        let mut untagged = song("", "", (None, Some(11)));
        untagged.filepath = "music/11 hidden.flac".into();
        untagged.metadata.title = None;
        untagged.metadata.artist = None;
        let songs = vec![
            song("Cassini I", "Vela", (Some(1), Some(1))),
            song("Cassini II", "  vela ", (Some(1), Some(2))),
            song("Cassini III", "Vela feat. Orbit", (Some(1), Some(3))),
            song("Cassini X", "Vela", (Some(1), Some(10))),
            untagged,
            song("Coda", "Vela", (Some(1), None)),
        ];
        let mut gui = page_gui(by("Vela"), songs);
        assert_eq!(
            song_rows(&mut gui, 6),
            [
                "   1  Cassini I",
                "   2  Cassini II",
                "   3  Cassini III · Vela feat. Orbit",
                "  10  Cassini X",
                "  11  11 hidden.flac",
                "      Coda",
            ]
        );
        let all = draw(&mut gui).join("\n");
        assert!(!all.contains("Vela - "), "no row says the artist first: {all}");
        assert!(all.contains("0:08"), "the lengths stand at the right: {all}");
    }

    /// The comparison alone decides whether a song names its artist: none
    /// equals "Various Artists", nor a credit that joins artists who
    /// disagree, so there each song says its own; a credit with a comma in
    /// it is one name, and an album of one artist flagged a compilation says
    /// nothing. With no credit known it is the artist the card that opened
    /// the page named, or the one whose wall it stood on. Guards a rule read
    /// off a comma, or off the flag, instead of the names.
    #[test]
    fn a_song_names_its_artist_where_the_albums_is_another_whatever_the_credit_looks_like() {
        let _en = english();
        let said = |node: LibraryNode, artist: &str| {
            let mut gui = page_gui(node, vec![song("One", artist, (None, Some(1)))]);
            song_rows(&mut gui, 1).remove(0)
        };
        assert_eq!(said(by("Various Artists"), "Vela"), "  1  One · Vela");
        let disagree = AlbumCredit::Disagree(vec!["ALM".into(), "Boukmanflow".into()]);
        assert_eq!(said(credited(disagree), "ALM"), "  1  One · ALM");
        assert_eq!(said(by("Earth, Wind & Fire"), "Earth, Wind & Fire"), "  1  One");
        let flagged = LibraryNode::Album {
            name: "Greatest Hits".into(),
            artist: None,
            album_artist: AlbumCredit::Known("Vela".into()),
            year: None,
            compilation: true,
        };
        assert_eq!(said(flagged, "Vela"), "  1  One");
        assert_eq!(said(LibraryNode::album("Cassini", Some("Vela".into())), "Vela"), "  1  One", "the opener's artist");
        assert_eq!(said(LibraryNode::album("Cassini", None), "Vela"), "  1  One · Vela", "nobody known to have said it");

        // From an artist's wall whose cards name no artist.
        let mut gui = artist_gui("Vela", vec![Album { name: Some("Cassini".into()), ..Default::default() }]);
        gui.act(Act::AlbCell(0));
        let node = gui.app.library_stack.here().clone();
        let songs = vec![song("One", "Vela", (None, Some(1))), song("Two", "Orbit", (None, Some(2)))];
        let data = LibraryData::Tracks(songs);
        let _ = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data });
        assert_eq!(song_rows(&mut gui, 2), ["  1  One", "  2  Two · Orbit"]);
    }

    /// The Artists room on `artist`'s wall, its `albums` landed.
    pub(super) fn artist_gui(artist: &str, albums: Vec<Album>) -> Gui {
        let mut gui = wall_gui(1);
        gui.act(Act::Nav(super::super::ARTISTS_NAV));
        let node = LibraryNode::Artist(artist.into());
        let effects = gui.app.open_library_node(node.clone(), false);
        gui.pend(effects);
        let data = LibraryData::Albums(albums);
        let effects = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data });
        gui.pend(effects);
        gui.pending.clear();
        gui
    }

    /// The disk stands before the number only where the album's songs name
    /// two disks: the one disk of a single is no news, 0 is no disk and no
    /// number, and a song that names no disk among two shows its number
    /// alone. With no number at all there is no column, and the titles stand
    /// where `..` does. Guards "1-1" down every ordinary album, and an empty
    /// column under an album whose files carry no numbers.
    #[test]
    fn a_songs_number_says_its_disk_only_where_an_album_has_two() {
        let _en = english();
        let rows = |places: &[(Option<u32>, Option<u32>)]| {
            let songs = places.iter().map(|&at| song("One", "Vela", at)).collect();
            song_rows(&mut page_gui(by("Vela"), songs), places.len())
        };
        assert_eq!(rows(&[(Some(1), Some(1)), (Some(1), Some(2))]), ["  1  One", "  2  One"]);
        assert_eq!(rows(&[(Some(0), Some(1)), (Some(1), Some(2))]), ["  1  One", "  2  One"], "0 is no disk");
        assert_eq!(
            rows(&[(Some(1), Some(9)), (Some(2), Some(10)), (None, Some(7)), (Some(0), Some(8)), (Some(2), Some(0))]),
            ["   1-9  One", "  2-10  One", "     7  One", "     8  One", "        One"]
        );
        assert_eq!(rows(&[(None, None), (Some(1), Some(0)), (Some(2), None)]), ["  One", "  One", "  One"]);
    }

    /// An artist's loose songs are many files' numbers, not one album's
    /// order: no column there, the title alone and another's artist after it
    /// (DESIGN-S5 6.18). Guards a column of numbers that count nothing.
    #[test]
    fn the_singles_page_has_no_numbers_and_still_names_another_artist() {
        let _en = english();
        let songs = vec![song("Loose", "Vela", (Some(1), Some(4))), song("Guest", "Orbit", (Some(2), Some(12)))];
        let mut gui = page_gui(LibraryNode::album("", Some("Vela".into())), songs);
        assert_eq!(song_rows(&mut gui, 2), ["  Loose", "  Guest · Orbit"]);
    }

    /// The column, the disks and the labels are the whole album's, whatever
    /// a filter hides: the rows it leaves stand where they stood, and a song
    /// is still found by an artist its row no longer says. Guards a column
    /// that closes up as the filter is typed, and a filter that lost the
    /// artist with the words.
    #[test]
    fn a_filter_moves_no_number_and_still_finds_an_albums_songs_by_artist() {
        let _en = english();
        let songs = vec![
            song("Dawn", "Vela", (Some(1), Some(1))),
            song("Noon", "Orbit", (Some(1), Some(2))),
            song("Dusk", "Vela", (Some(2), Some(10))),
        ];
        let mut gui = page_gui(by("Vela"), songs);
        assert_eq!(song_rows(&mut gui, 3), ["   1-1  Dawn", "   1-2  Noon · Orbit", "  2-10  Dusk"]);
        gui.app.library.apply_filter("dawn".into());
        assert_eq!(song_rows(&mut gui, 1), ["   1-1  Dawn"], "its number where it stood, its disk said");
        gui.app.library.apply_filter("vela".into());
        assert_eq!(song_rows(&mut gui, 3), ["   1-1  Dawn", "  2-10  Dusk", ""], "both of hers, by an artist no row says");
    }

    /// The number and the artist stand back, dim, beside a title that wears
    /// the row's look: plain at rest, bright under the pointer, in the
    /// playing colour on the song that plays. On the keyboard's row all
    /// three take the selection's colours, as the length does: dim on the
    /// slab cannot be read.
    #[test]
    fn a_songs_number_and_artist_are_dim_and_wear_the_selection_on_the_keyboards_row() {
        let _en = english();
        let songs = vec![song("Dawn", "Orbit", (None, Some(1))), song("Noon", "Orbit", (None, Some(2)))];
        let mut gui = page_gui(by("Vela"), songs);
        // `  1  Dawn · Orbit`: the number at x19, the title at x22, the
        // artist at x29.
        let inks = |gui: &mut Gui, y: u16| {
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!((buffer[(19, y)].symbol(), buffer[(22, y)].symbol(), buffer[(29, y)].symbol()), ("1", "D", "O"));
            [19, 22, 29].map(|x| {
                let cell = &buffer[(x, y)];
                (cell.fg, cell.bg, cell.modifier)
            })
        };
        let of = |style: Style| {
            let mut cell = ratatui::buffer::Cell::default();
            cell.set_style(style);
            (cell.fg, cell.bg, cell.modifier)
        };
        let bold = |style: Style| style.add_modifier(Modifier::BOLD);
        assert_eq!(inks(&mut gui, 6), [of(dim()), of(Style::default()), of(dim())], "at rest");
        gui.ui.pointer = Some(Position { x: 40, y: 6 });
        draw(&mut gui);
        assert_eq!(inks(&mut gui, 6), [of(dim()), of(bright_bold()), of(dim())], "under the pointer");
        gui.ui.pointer = None;
        gui.app.now_playing = Some(song("Dawn", "Orbit", (None, Some(1))));
        assert_eq!(inks(&mut gui, 6), [of(dim()), of(bold(Style::default().fg(th().ok))), of(dim())], "as it plays");
        press(&mut gui, KeyCode::Down);
        assert_eq!(inks(&mut gui, 6), [of(sel()), of(bold(sel())), of(sel())], "under the keyboard's hand");
    }

    /// The number, the title and the artist are cut together at the room a
    /// name has, before the length, and shorter still where the verbs come
    /// up under the pointer. Guards an artist running under the length, and
    /// a title giving way to the artist after it.
    #[test]
    fn a_long_song_is_cut_once_after_its_title_before_the_length_and_the_verbs() {
        let _en = english();
        let title = "The Long Way Round The Harbour At Night";
        let mut gui = page_gui(by("Vela"), vec![song(title, "The Orbit Collective And Friends", (None, Some(1)))]);
        let rows = draw(&mut gui);
        // A name's 68 cells from x19: the number's three, the title's 39 and
        // what is left of the artist.
        assert_eq!(cells(&rows[6], 17, 94), format!("{:<73}0:08", format!("  1  {title} · The Orbit Collective A…")));
        gui.ui.pointer = Some(Position { x: 40, y: 6 });
        draw(&mut gui);
        let rows = draw(&mut gui);
        assert_eq!(cells(&rows[6], 17, 83), format!("{:<63}[▸]", format!("  1  {title} · The Orbit …")));
        // Cut inside the title, the artist is gone whole.
        gui.ui.pointer = None;
        gui.queue_open = true;
        let rows = draw(&mut gui);
        assert_eq!(cells(&rows[6], 17, 61), format!("{:<40}0:08", "  1  The Long Way Round The Harbour …"));
    }

    /// While an album's songs are on their way its page counts nothing,
    /// where it said the album held "0 items", with the filter open over it
    /// as without. Landed with none it counts them, and says so on the first
    /// row's line alone: no `..` over the words, the way back being on line
    /// one, and a filter typed over no song blames no filter. Guards a count
    /// that calls the album empty before its answer.
    #[test]
    fn an_albums_page_counts_nothing_until_its_songs_land() {
        let _en = english();
        let mut gui = wall_gui(1);
        let node = by("Vela");
        let effects = gui.app.open_library_node(node.clone(), false);
        gui.pend(effects);
        assert!(gui.app.library.loading);
        let room = |gui: &mut Gui| draw(gui).iter().map(|row| cells(row, 17, 97).trim_end().to_string()).collect::<Vec<_>>();
        let rows = room(&mut gui);
        assert_eq!(rows[2], "◂ Albums  Cassini — Vela", "no count");
        assert_eq!(rows[5], t!("busy.listing"));
        press(&mut gui, KeyCode::Char('f'));
        press(&mut gui, KeyCode::Char('x'));
        assert_eq!(room(&mut gui)[2], "◂ Albums  Cassini — Vela", "nor with the filter open: 0 of 0 is no more true");
        press(&mut gui, KeyCode::Esc);

        let land = |gui: &mut Gui, songs: Vec<Track>| {
            let (generation, data) = (gui.app.session_gen(), LibraryData::Tracks(songs));
            let effects = gui.app.apply_event(Event::Library { generation, node: node.clone(), dest: Tab::Library, data });
            gui.pend(effects);
        };
        land(&mut gui, Vec::new());
        let empty = t!("gui.lib.empty");
        for filter in ["", "x"] {
            gui.app.library.apply_filter(filter.into());
            let rows = room(&mut gui);
            assert!(rows[2].ends_with(if filter.is_empty() { "0 items" } else { "0 of 0" }), "{}", rows[2]);
            assert_eq!((rows[5].as_str(), rows[6].as_str()), (&*empty, ""), "the words alone, filter {filter:?}");
        }
        land(&mut gui, vec![song("One", "Vela", (None, Some(1)))]);
        let rows = room(&mut gui);
        assert!(rows[2].ends_with("1 item"), "landed: {}", rows[2]);
        assert_eq!((rows[5].as_str(), rows[6].starts_with("  1  One")), ("  ..", true));
    }

    /// A filter that leaves none of an album's songs leaves its `..`, which
    /// is drawn and works, with "(nothing here)" on the row under it, as in
    /// a genre. Guards the page that drew no row at all then, and called a
    /// full album empty: "Nothing here yet".
    #[test]
    fn a_filter_that_matches_no_song_leaves_the_way_out_and_says_nothing_is_here() {
        let _en = english();
        let songs = vec![song("Dawn", "Vela", (None, Some(1))), song("Noon", "Vela", (None, Some(2)))];
        let mut gui = page_gui(by("Vela"), songs);
        gui.app.library.apply_filter("dusk".into());
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(rows[2].contains("0 of 2"), "{all}");
        assert_eq!(cells(&rows[5], 17, 97).trim_end(), "  ..", "{all}");
        assert_eq!(cells(&rows[6], 17, 97).trim_end(), t!("gui.files.empty"), "{all}");
        assert!(!all.contains(&*t!("gui.lib.empty")), "the album is not empty: {all}");
        assert_eq!(gui.ui.hit(Position::new(19, 5)), Some(Act::PaneRow(List::AlbumTracks, 0, RowVerb::Open)));
        assert_eq!(gui.ui.hit(Position::new(19, 6)), None, "the words take no press");
        gui.app.library.apply_filter("noon".into());
        let rows = draw(&mut gui);
        assert!(cells(&rows[6], 17, 97).starts_with("  2  Noon"), "{}", rows.join("\n"));
        gui.act(Act::PaneRow(List::AlbumTracks, 0, RowVerb::Open));
        assert!(drilled_album(&gui).is_none(), "`..` is the way back");
    }

    /// A press on a card shuts the filter's prompt, typed against the wall
    /// it leaves, on the Albums room's wall and on an artist's alike
    /// (browser-top-bar clause 24); so does a press on the way back out of
    /// the album, and on its `..`. A song's press plays it and leaves the
    /// prompt as it was, and so does a page turned or a letter pressed,
    /// which stay on the wall. Guards an album opened with its filter's
    /// field already taking the keys, where the next `p` is typed and not
    /// played.
    #[test]
    fn a_press_on_a_card_or_back_out_of_its_album_closes_the_filter_on_every_wall() {
        let _en = english();
        let cassini = || Album { name: Some("Cassini".into()), artist: Some("Vela".into()), ..Default::default() };
        let filter = |gui: &mut Gui, text: &str| {
            press(gui, KeyCode::Char('f'));
            for c in text.chars() {
                press(gui, KeyCode::Char(c));
            }
            assert!(gui.app.filtering && gui.app.library.filter == text, "the prompt is open");
        };
        let shut = |gui: &mut Gui, how: &str| {
            assert!(!gui.app.filtering, "{how}: the prompt shut");
            assert!(gui.app.library.filter.is_empty(), "{how}: its value gone");
        };
        for (what, mut gui) in [("the Albums room", wall_gui(30)), ("an artist", artist_gui("Vela", vec![cassini(); 30]))] {
            // On the wall, a page and a letter leave it.
            filter(&mut gui, "");
            draw(&mut gui);
            let cards = gui.ui.clicks.iter().filter(|(_, act)| matches!(act, Act::AlbCell(_))).map(|(rect, _)| *rect);
            let cards = cards.reduce(|all, card| all.union(card));
            assert!(cards.is_some());
            let noted = cards.map(crate::kit::Patch::from);
            assert_eq!(gui.ui.narrowed(), noted, "{what}: noted, for letters still being composed there");
            gui.act(Act::AlbPage(1));
            gui.act(Act::AlbJump(3));
            assert!(gui.app.filtering, "{what}: still on the wall, the prompt with it");
            gui.act(Act::AlbCell(0));
            let node = gui.app.library_stack.here().clone();
            assert!(matches!(node, LibraryNode::Album { .. }), "{what}: inside the album");
            shut(&mut gui, &format!("{what}'s card"));
            let songs = vec![song("One", "Vela", (None, Some(1))), song("Two", "Vela", (None, Some(2)))];
            let land = |gui: &mut Gui| {
                let generation = gui.app.session_gen();
                let data = LibraryData::Tracks(songs.clone());
                let effects = gui.app.apply_event(Event::Library { generation, node: node.clone(), dest: Tab::Library, data });
                gui.pend(effects);
            };
            land(&mut gui);
            filter(&mut gui, "two");
            gui.act(Act::PaneRow(List::AlbumTracks, 1, RowVerb::Open));
            assert_eq!(gui.app.queue.items.len(), 1, "{what}: the song plays");
            assert!(gui.app.filtering && gui.app.library.filter == "two", "{what}: and the prompt stays as it was");
            gui.act(Act::LibBack);
            assert!(wall_up(&gui), "{what}: back on the wall");
            shut(&mut gui, &format!("{what}'s way back"));
            gui.act(Act::AlbCell(0));
            assert_eq!(gui.app.library_stack.here(), &node);
            land(&mut gui);
            filter(&mut gui, "none of them");
            gui.act(Act::PaneRow(List::AlbumTracks, 0, RowVerb::Open));
            assert!(wall_up(&gui), "{what}: `..` climbs");
            shut(&mut gui, &format!("{what}'s `..`"));
        }
    }

    /// With Auto DJ's first song being picked, the way back from an album is
    /// still the page's: `h`, and Esc after the one that lets the pick go.
    /// Both went to Files, which climbed a folder out of sight while the page
    /// stood.
    #[test]
    fn the_way_back_from_an_album_is_the_pages_under_the_djs_pick() {
        use crate::tui::app::Capture;
        for (keys, pick) in [(&[KeyCode::Char('h')][..], Some(Capture::DjSeed)), (&[KeyCode::Esc, KeyCode::Esc][..], None)] {
            let mut gui = wall_gui(3);
            draw(&mut gui);
            gui.app.files.set(vec![Entry::Dir { label: "Air".into(), path: "music/Air".into() }]);
            gui.act(Act::PaneRow(List::Files, 0, RowVerb::Open));
            let folder = gui.files_place();
            assert_eq!(folder, ("music/Air".to_string(), 1), "Files is a folder deep");
            gui.act(Act::AlbCell(0));
            assert!(!wall_up(&gui), "an album's page is up");
            gui.act(Act::DjPick);
            for key in keys {
                press(&mut gui, *key);
            }
            assert!(wall_up(&gui), "{keys:?}: back on the wall");
            assert_eq!((gui.files_place(), gui.app.capture), (folder, pick), "{keys:?}: and Files where it was");
        }
    }

    /// A card on an artist's wall says the year alone, and an artist only
    /// where the album is another's: by the credit the listing names, which
    /// the page it opens will show, else by the album's artist; and nothing
    /// under his loose songs. Guards the wall's own artist under every cover,
    /// and a compilation that passes for his.
    #[test]
    fn an_artists_wall_says_the_year_alone_and_another_albums_artist() {
        let _en = english();
        let credited = |credit: Option<&str>, artist: Option<&str>, year| Album {
            name: Some("Cassini".into()),
            artist: artist.map(str::to_string),
            album_artist: credit.map(|credit| Some(credit.to_string())),
            year,
            ..Default::default()
        };
        let under = |album: &Album, of: Option<&str>| card_lines(album, of).1;
        let vela = Some("Vela");
        assert_eq!(under(&credited(None, Some("vela"), Some(2019)), vela), "2019", "his own, as names are compared");
        assert_eq!(under(&credited(None, None, Some(2019)), vela), "2019", "no artist named");
        assert_eq!(under(&credited(None, Some(" "), Some(2019)), vela), "2019", "nor a blank one");
        assert_eq!(under(&credited(Some("Various Artists"), None, Some(2024)), vela), "2024 · Various Artists");
        assert_eq!(under(&credited(Some("Vela"), Some("Orbit"), Some(2024)), vela), "2024", "the listing's credit first");
        assert_eq!(under(&credited(None, Some("Orbit"), None), vela), "Orbit");
        assert_eq!(under(&credited(None, Some("Vela"), None), vela), "");
        let disagree = Album { album_artist: Some(None), ..credited(None, Some("Orbit"), Some(2022)) };
        assert_eq!(under(&disagree, vela), "2022 · Orbit", "rows that disagree: the album's artist");
        // The artist's loose songs: nothing under their name on his wall.
        let loose = Album { name: None, ..credited(None, Some("Vela"), Some(2019)) };
        assert_eq!(card_lines(&loose, vela), ("Singles".to_string(), String::new()));

        // Drawn, on his wall.
        let albums = vec![
            credited(None, Some("Vela"), Some(2019)),
            credited(Some("Various Artists"), None, Some(2024)),
            loose,
        ];
        let rows = draw(&mut artist_gui("Vela", albums));
        assert_eq!(cells(&rows[11], 17, 57), format!("{:<40}", "Cassini       Cassini       Singles"));
        assert_eq!(cells(&rows[12], 17, 57), format!("{:<40}", "2019          2024 · Vari…"));
    }

    /// On the Albums room's wall a card says its year and the artist the
    /// listing credits, the artists its rows credit where they disagree, and
    /// the year alone from a server that names nobody. The filter finds an
    /// album by that artist in the wall and in the pane's rows alike, so the
    /// count, the card opened and the way back are one list's; and a row of
    /// the terminal's Library tab keeps its words. Guards the listing read by
    /// `artist`, a field no mStream sends, which left every card its year
    /// alone.
    #[test]
    fn the_albums_wall_says_the_artist_its_listing_credits_and_is_filtered_by_him() {
        let _en = english();
        let listing = serde_json::json!([
            { "name": "Cassini", "year": 2019, "album_artist": "Vela", "artists": ["Vela"] },
            { "name": "Split", "year": 2011, "album_artist": null, "artists": ["Orbit", "Vela"] },
            { "name": "Mix", "year": 2003, "album_artist": "Orbit", "artists": ["Orbit"], "compilation": true },
            { "name": "Old", "year": 1999, "album_art_file": null },
            { "name": "Undated", "year": 0, "album_artist": "Nadir", "artists": ["Nadir"] },
        ]);
        let albums: Vec<Album> = serde_json::from_value(listing).expect("the wall's listing");
        let below: Vec<String> = albums.iter().map(|album| card_lines(album, None).1).collect();
        assert_eq!(below, ["2019 · Vela", "2011 · Orbit, Vela", "2003 · Orbit", "1999", "Nadir"]);

        let mut gui = wall_gui(1);
        let node = gui.app.library_stack.here().clone();
        let effects = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data: LibraryData::Albums(albums) });
        gui.pend(effects);
        let rows = draw(&mut gui).join("\n");
        assert!(rows.contains("2019 · Vela") && rows.contains("2011 · Orbi…"), "{rows}");
        let labels: Vec<&str> = gui.app.library.entries.iter().map(Entry::label).collect();
        assert_eq!(labels, ["..", "Cassini (2019)", "Split (2011)", "Mix (2003)", "Old (1999)", "Undated (0)"]);

        let typed = |gui: &mut Gui, text: &str| {
            press(gui, KeyCode::Char('f'));
            for c in text.chars() {
                press(gui, KeyCode::Char(c));
            }
        };
        typed(&mut gui, "VELA");
        let rows = draw(&mut gui).join("\n");
        assert!(rows.contains("2 of 5") && rows.contains("Cassini") && rows.contains("Split") && !rows.contains("Mix"), "{rows}");
        press(&mut gui, KeyCode::Esc);
        typed(&mut gui, "orbit");
        let rows = draw(&mut gui).join("\n");
        assert!(rows.contains("2 of 5") && !rows.contains("Cassini") && rows.contains("Mix"), "{rows}");
        // The second card on that page is the third on the list, and Back
        // finds the list without asking for it again.
        gui.act(Act::AlbCell(1));
        assert!(matches!(gui.app.library_stack.here(), LibraryNode::Album { name, .. } if name == "Mix"), "{:?}", gui.app.library_stack.here());
        gui.pending.clear();
        gui.act(Act::LibBack);
        assert!(gui.pending.is_empty() && wall_albums(&gui).is_some_and(|albums| albums.len() == 5), "{:?}", gui.pending);

        // On his own wall his name finds the album called by it, and no other
        // for being his: every card there would answer.
        let his: Vec<Album> = serde_json::from_value(serde_json::json!([
            { "name": "Vela", "year": 2015, "album_artist": "Vela", "artists": ["Vela"] },
            { "name": "Cassini", "year": 2019, "album_artist": "Vela", "artists": ["Vela"] },
            { "name": "Split", "year": 2011, "album_artist": null, "artists": ["Orbit", "Vela"] },
        ]))
        .expect("an artist's listing");
        let mut gui = artist_gui("Vela", his);
        draw(&mut gui);
        typed(&mut gui, "vela");
        let rows = draw(&mut gui).join("\n");
        assert!(rows.contains("1 of 3") && rows.contains("2015") && !rows.contains("Cassini") && !rows.contains("Split"), "{rows}");
    }

    #[test]
    fn covers_are_claimed_once_however_often_the_wall_draws() {
        let mut gui = wall_gui(4);
        draw(&mut gui);
        let asked = gui
            .pending
            .iter()
            .filter(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. })))
            .count();
        assert_eq!(asked, 4, "every cover on the page is asked for");

        // A second frame finds every slot claimed and asks for nothing.
        draw(&mut gui);
        let asked = gui
            .pending
            .iter()
            .filter(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. })))
            .count();
        assert_eq!(asked, 4, "the claim keeps the wall from asking twice");
    }

    #[test]
    fn the_covers_a_frame_claims_go_out_without_a_wait() {
        // The loop sends them at the top of its next pass; the wait before
        // it is none, where it was a poll after a page turn's frame
        // (performance audit #82 follow-up). Sent, and claimed once, they
        // leave the frame after waiting as before.
        use std::time::Duration;
        let mut gui = wall_gui(4);
        draw(&mut gui);
        assert!(gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. }))));
        assert_eq!(super::super::next_wait(&gui), Duration::ZERO, "the claims go out now");
        gui.pending.clear(); // the next pass's dispatch
        draw(&mut gui);
        assert!(gui.pending.is_empty(), "claimed once");
        assert!(super::super::next_wait(&gui) > Duration::ZERO, "nothing to send: the loop waits");
    }

    #[test]
    fn a_decoded_cover_replaces_the_empty_slot_frame() {
        let mut gui = wall_gui(1);
        let rows = draw(&mut gui);
        let cell = GridShape::for_content(super::super::content_rect(100, 30, false, false)).cell(0);
        let top: String = rows[cell.y as usize]
            .chars()
            .skip(cell.x as usize)
            .take(COVER_W as usize)
            .collect();
        assert!(top.contains('╭'), "no art yet: the slot frame holds the cells: {top:?}");

        let png = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let art = crate::tui::art::decode(&bytes.into_inner()).unwrap();
        gui.app.art.insert("aa00.jpeg".into(), Some(art));

        let rows = draw(&mut gui);
        let mid: String = rows[cell.y as usize + 2]
            .chars()
            .skip(cell.x as usize)
            .take(COVER_W as usize)
            .collect();
        assert!(
            mid.chars().all(|c| "█▀▄".contains(c)),
            "the mosaic holds the cells: {mid:?}"
        );
    }

    #[test]
    fn the_nav_fetches_the_wall_once_and_reuses_it_after() {
        let _en = english();
        let mut gui = wall_gui(3);
        gui.app.albums = None;
        gui.act(Act::Nav(super::super::ALBUMS_NAV));
        assert!(
            gui.pending
                .iter()
                .any(|e| matches!(e, Effect::Api(ApiCmd::Library { node: LibraryNode::Albums(_), .. }))),
            "the first visit asks for the list"
        );
        let all = draw(&mut gui).join("\n");
        assert!(all.contains(&t!("gui.alb.loading").to_string()));

        gui.pending.clear();
        gui.app.albums = Some(vec![album("Kept", "Standing", 2020, None)]);
        gui.act(Act::Nav(super::super::FILES_NAV));
        gui.act(Act::Nav(super::super::ALBUMS_NAV));
        assert!(gui.pending.is_empty(), "a return finds the wall standing");
        assert_eq!(gui.app.tab, Tab::Library, "but the tab still points at the pane");
    }

    /// The Albums wall and an artist's went on saying "loading albums…" after
    /// their list had been refused, until their room was opened again: nothing
    /// was on its way, and the bar had the reason.
    #[test]
    fn a_wall_whose_list_was_refused_loads_no_longer() {
        let _en = english();
        let (loading, nothing) = (t!("gui.alb.loading"), t!("gui.lib.empty"));
        let room: fn(&mut Gui) = |gui| {
            gui.app.albums = None;
            gui.act(Act::Nav(super::super::ALBUMS_NAV));
        };
        let artists: fn(&mut Gui) = |gui| {
            gui.act(Act::Nav(super::super::ARTISTS_NAV));
            let effects = gui.app.open_library_node(LibraryNode::Artist("Vela".into()), false);
            gui.pend(effects);
        };
        for open in [room, artists] {
            let mut gui = wall_gui(1);
            open(&mut gui);
            let all = draw(&mut gui).join("\n");
            assert!(all.contains(&*loading) && !all.contains(&*nothing), "on its way: {all}");
            let ask = gui.pending.iter().rev().find_map(|effect| match effect {
                Effect::Api(cmd @ ApiCmd::Library { .. }) => Some(Box::new(cmd.clone())),
                _ => None,
            });
            let failure = Event::Failed { ask: ask.expect("the list is asked for"), why: "no answer".into() };
            let effects = gui.app.apply_event(failure);
            gui.pend(effects);
            let all = draw(&mut gui).join("\n");
            assert!(all.contains(&*nothing) && !all.contains(&*loading), "refused: {all}");
            assert!(gui.note().is_some_and(|(words, _)| words.ends_with("no answer")), "{all}");
        }
    }

    // ── The mood Filters (library-rooms contract, clauses 30–36) ─────────

    use crate::api::types::{MoodFilter, MoodLevel, MoodScale};
    use super::super::moods::{MoodAct, MoodStop, is_open};
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::Position;

    /// The wall with the queue open — the content's 47 cells, x17–x63, the
    /// boards' — on a server with scores to filter by.
    fn mood_wall(n: usize) -> Gui {
        let mut gui = wall_gui(n);
        gui.queue_open = true;
        gui.app.capabilities.mood_filters = true;
        gui
    }

    fn press(gui: &mut Gui, code: KeyCode) -> bool {
        super::super::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE))
    }

    /// The row's cells `from..to`, one char a cell (the rows tested are
    /// narrow glyphs).
    fn cells(row: &str, from: usize, to: usize) -> String {
        row.chars().skip(from).take(to - from).collect()
    }

    /// The x a needle starts at on a drawn row, in cells.
    fn x_of(row: &str, needle: &str) -> u16 {
        let at = row.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {row:?}"));
        crate::kit::width(&row[..at]) as u16
    }

    fn library_asks(gui: &Gui) -> Vec<LibraryNode> {
        gui.pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::Library { node, .. }) => Some(node.clone()),
                _ => None,
            })
            .collect()
    }

    fn land_albums(gui: &mut Gui, moods: MoodFilter, names: &[&str]) {
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Albums(moods),
            dest: Tab::Library,
            data: LibraryData::Albums(names.iter().map(|n| album(n, "Artist", 2001, None)).collect()),
        });
        gui.pend(effects);
    }

    #[test]
    fn the_walls_opener_ends_at_x51_and_o_opens_the_modal_with_the_hand_on_happy() {
        let _en = english();
        let mut gui = wall_gui(2);
        gui.queue_open = true;
        let all = draw(&mut gui).join("\n");
        assert!(!all.contains("mood"), "no scores to filter by, no opener: {all}");
        assert!(!press(&mut gui, KeyCode::Char('o')) && !is_open(&gui), "and `o` is dead");

        gui.app.capabilities.mood_filters = true;
        let rows = draw(&mut gui);
        // Line one: the name, the count after it, the opener at its fixed
        // column, the pager at the right — every item a cell in from x63.
        let line = &rows[2];
        assert_eq!((x_of(line, "Albums"), x_of(line, "2 albums"), x_of(line, "mood")), (17, 25, 48), "{line}");
        assert_eq!(x_of(line, "◂ 1/1 ▸"), 56, "{line}");
        assert_eq!(gui.ui.hit(Position::new(48, 2)), Some(Act::Mood(MoodAct::Open { key: false })));
        assert_eq!(gui.ui.hit(Position::new(51, 2)), Some(Act::Mood(MoodAct::Open { key: false })));

        assert!(!press(&mut gui, KeyCode::Char('o')));
        assert!(is_open(&gui));
        let draft = gui.moods.draft.unwrap();
        assert_eq!((draft.hand, draft.shown), (MoodStop::Pick(MoodScale::Valence, "happy"), true));
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        // The box at x17–x82, r10–r19, the title on its top border.
        assert!(rows[10][..].contains("╭─ Filters ─"), "{all}");
        assert_eq!(x_of(&rows[10], "╭"), 17);
        assert_eq!(x_of(&rows[10], "╮"), 82);
        assert_eq!(x_of(&rows[19], "╰"), 17);
        let at = |r: usize, needle: &str| x_of(&rows[r], needle);
        assert_eq!((at(11, "( ) Happy"), at(11, "( ) Neutral"), at(11, "( ) Sad")), (19, 45, 67), "{all}");
        assert_eq!((at(12, "( ) Relaxed"), at(12, "( ) Aggressive")), (19, 67), "{all}");
        assert_eq!((at(13, "( ) Instrumental"), at(13, "( ) Vocals")), (19, 45), "{all}");
        assert_eq!((at(14, "[ ] Acoustic"), at(14, "[ ] Party"), at(14, "[ ] Danceable")), (19, 45, 67), "{all}");
        assert!(cells(&rows[15], 18, 82).trim().is_empty(), "{all}");
        assert_eq!((at(16, "( ) Strict"), at(16, "(•) Standard"), at(16, "( ) Loose")), (19, 45, 67), "{all}");
        assert!(cells(&rows[17], 18, 82).trim().is_empty(), "{all}");
        assert_eq!(at(18, "[ Done ]"), 73, "{all}");
        assert!(!all.contains("clear") && !all.contains("SORT"), "nothing to clear, no Sort on the wall: {all}");
        assert_eq!(gui.ui.hit(Position::new(20, 11)), Some(Act::Mood(MoodAct::Press(MoodStop::Pick(MoodScale::Valence, "happy")))));
        assert_eq!(gui.ui.hit(Position::new(75, 18)), Some(Act::Mood(MoodAct::Press(MoodStop::Done))));
        // `o` again closes it, as Done: nothing changed, nothing asked.
        gui.pending.clear();
        press(&mut gui, KeyCode::Char('o'));
        assert!(!is_open(&gui) && library_asks(&gui).is_empty(), "{:?}", gui.pending);
    }

    #[test]
    fn done_asks_once_under_the_draft_and_the_strip_takes_the_free_row() {
        let _en = english();
        let mut gui = mood_wall(3);
        draw(&mut gui);
        gui.act(Act::Mood(MoodAct::Open { key: false }));
        assert!(!gui.moods.draft.unwrap().shown, "a click opens with the hand stowed");
        gui.pending.clear();
        for stop in [
            MoodStop::Pick(MoodScale::Energy, "relaxed"),
            MoodStop::Pick(MoodScale::Voice, "instrumental"),
            MoodStop::Level(MoodLevel::Strict),
        ] {
            gui.act(Act::Mood(MoodAct::Press(stop)));
        }
        assert!(library_asks(&gui).is_empty(), "nothing asked while the modal is up");
        assert!(gui.moods.albums.filter.is_empty(), "the room's choice waits for Done");
        let rows = draw(&mut gui);
        assert!(cells(&rows[4], 17, 64).trim().is_empty(), "no strip while the draft is open: {}", rows.join("\n"));
        assert!(rows[18].contains("clear   [ Done ]"), "{}", rows.join("\n"));

        press(&mut gui, KeyCode::Enter);
        assert!(!is_open(&gui));
        let wire = MoodFilter::NONE
            .press(MoodScale::Energy, "relaxed")
            .press(MoodScale::Voice, "instrumental")
            .with_level(MoodLevel::Strict);
        assert_eq!(library_asks(&gui), vec![LibraryNode::Albums(wire)], "one ask");
        assert_eq!(
            serde_json::to_value(wire).unwrap(),
            serde_json::json!({ "energy": "relaxed", "voice": "instrumental", "threshold": 0.7 })
        );
        // The old wall stands until the answer lands; one asked under the old
        // filter is dropped.
        let all = draw(&mut gui).join("\n");
        assert!(all.contains("Album 02"), "{all}");
        land_albums(&mut gui, MoodFilter::NONE, &["Old 1", "Old 2"]);
        land_albums(&mut gui, wire, &["Stim Pack"]);
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(all.contains("Stim Pack") && !all.contains("Old 1") && !all.contains("Album 02"), "{all}");
        // The strip in the free row under the controls; the grid unmoved.
        assert_eq!(x_of(&rows[4], "Relaxed · Instrumental · Strict [X]"), 17, "{all}");
        assert_eq!(x_of(&rows[11], "Stim Pack"), 17, "the names stand on r11, the grid from r5: {all}");
        assert_eq!(gui.ui.hit(Position::new(30, 4)), Some(Act::Mood(MoodAct::Open { key: false })));
        assert_eq!(gui.ui.hit(Position::new(50, 4)), Some(Act::Mood(MoodAct::Drop)));
        // The same choice again asks nothing.
        gui.pending.clear();
        press(&mut gui, KeyCode::Char('o'));
        press(&mut gui, KeyCode::Esc);
        assert!(library_asks(&gui).is_empty(), "{:?}", gui.pending);
    }

    #[test]
    fn the_strips_x_lets_everything_go_and_asks_once_the_sort_kept() {
        let _en = english();
        let mut gui = mood_wall(3);
        let party = MoodFilter::NONE.toggle_tag("party").with_level(MoodLevel::Loose);
        let set = super::super::moods::RoomMoods { filter: party, sort: crate::api::types::MoodSort::Match };
        let _ = super::super::moods::apply(&mut gui, super::super::ALBUMS_NAV, set);
        land_albums(&mut gui, party, &["Party Album"]);
        let rows = draw(&mut gui);
        assert_eq!(x_of(&rows[4], "Party · Loose [X]"), 17, "{}", rows.join("\n"));
        gui.pending.clear();
        gui.act(Act::Mood(MoodAct::Drop));
        assert_eq!(library_asks(&gui), vec![LibraryNode::Albums(MoodFilter::NONE)]);
        assert_eq!(gui.moods.albums.filter, MoodFilter::NONE, "the level back to Standard");
        assert_eq!(gui.moods.albums.sort, crate::api::types::MoodSort::Match, "the Sort kept");
        let rows = draw(&mut gui);
        assert!(!rows[4].contains("[X]"), "{}", rows.join("\n"));
    }

    #[test]
    fn the_room_is_inert_under_the_modal() {
        let mut gui = mood_wall(3);
        gui.demo = Some(super::super::demo_now());
        draw(&mut gui);
        press(&mut gui, KeyCode::Char('o'));
        draw(&mut gui);
        let before = (gui.queue_open, gui.active, gui.demo_paused);
        for code in [KeyCode::Char(' '), KeyCode::Char('1'), KeyCode::Char('G'), KeyCode::Char('f'), KeyCode::Char('e')] {
            assert!(!press(&mut gui, code), "{code:?}");
        }
        // Tab walks the stops, it does not fold the queue; q types nothing
        // and quits nothing.
        press(&mut gui, KeyCode::Tab);
        assert!(!press(&mut gui, KeyCode::Char('q')));
        assert_eq!((gui.queue_open, gui.active, gui.demo_paused), before);
        assert!(is_open(&gui) && !gui.app.filtering);
        // The wall beneath and the nav take no click; the wheel turns nothing.
        draw(&mut gui);
        assert_eq!(gui.ui.hit(Position::new(20, 6)), Some(Act::Guard), "the wall");
        assert_eq!(gui.ui.hit(Position::new(5, 2)), Some(Act::Guard), "the nav");
        assert_eq!(gui.ui.hit(Position::new(90, 12)), Some(Act::Guard), "the queue");
        let page = gui.albums.wall.page;
        gui.wheel(Position::new(30, 6), 1);
        assert_eq!(gui.albums.wall.page, page);
        // Ctrl-C still quits.
        assert!(super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn a_level_with_no_mood_asks_nothing_and_rides_with_the_first_mood() {
        let _en = english();
        let mut gui = mood_wall(3);
        draw(&mut gui);
        gui.pending.clear();
        gui.act(Act::Mood(MoodAct::Open { key: false }));
        gui.act(Act::Mood(MoodAct::Press(MoodStop::Level(MoodLevel::Loose))));
        gui.act(Act::Mood(MoodAct::Press(MoodStop::Done)));
        assert!(library_asks(&gui).is_empty(), "a lone level filters nothing: {:?}", gui.pending);
        assert_eq!(gui.moods.albums.filter.level(), MoodLevel::Loose, "but it is kept");
        let rows = draw(&mut gui);
        assert!(!rows[4].contains("Loose"), "and the strip waits for a mood: {}", rows.join("\n"));
        // The modal opens on it; the first mood carries it.
        gui.act(Act::Mood(MoodAct::Open { key: false }));
        let rows = draw(&mut gui);
        assert!(rows[16].contains("(•) Loose") && rows[18].contains("clear"), "{}", rows.join("\n"));
        gui.act(Act::Mood(MoodAct::Press(MoodStop::Tag("party"))));
        gui.act(Act::Mood(MoodAct::Press(MoodStop::Done)));
        let wire = MoodFilter::NONE.toggle_tag("party").with_level(MoodLevel::Loose);
        assert_eq!(library_asks(&gui), vec![LibraryNode::Albums(wire)]);
        assert_eq!(serde_json::to_value(wire).unwrap(), serde_json::json!({ "tags": ["party"], "threshold": 0.3 }));
    }

    #[test]
    fn a_filtered_alphabetical_wall_puts_the_letter_strip_under_the_mood_strip() {
        let _en = english();
        let mut gui = mood_wall(30);
        let rows = draw(&mut gui);
        assert_eq!(x_of(&rows[4], "#ABC"), 17, "the letter strip on r4: {}", rows.join("\n"));
        assert_eq!(super::shape(&mut gui).cell(0).y, 5);

        let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
        let next = super::super::moods::RoomMoods { filter: relaxed, ..Default::default() };
        let _ = super::super::moods::apply(&mut gui, super::super::ALBUMS_NAV, next);
        let names: Vec<String> = (0..30).map(|i| format!("Album {i:02}")).collect();
        land_albums(&mut gui, relaxed, &names.iter().map(String::as_str).collect::<Vec<_>>());
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert_eq!(x_of(&rows[4], "Relaxed [X]"), 17, "the mood strip first: {all}");
        assert_eq!(x_of(&rows[5], "#ABC"), 17, "the letter strip a row lower: {all}");
        assert_eq!(x_of(&rows[12], "Album 00"), 17, "the grid a row lower: {all}");
        // The keys' grid is the drawn one.
        assert_eq!(super::shape(&mut gui).cell(0).y, 6);
    }

    #[test]
    fn an_empty_answer_under_a_mood_reads_nothing_here_and_keeps_the_opener_and_strip() {
        let _en = english();
        let mut gui = mood_wall(3);
        let sad = MoodFilter::NONE.press(MoodScale::Valence, "sad");
        gui.moods.albums.filter = sad;
        gui.act(Act::Nav(super::super::FILES_NAV));
        gui.act(Act::Nav(super::super::ALBUMS_NAV));
        assert!(library_asks(&gui).contains(&LibraryNode::Albums(sad)), "{:?}", gui.pending);
        land_albums(&mut gui, sad, &[]);
        let rows = draw(&mut gui);
        let all = rows.join("\n");
        assert!(all.contains(&t!("gui.files.empty").to_string()), "{all}");
        assert!(!all.contains(&t!("gui.alb.empty").to_string()), "not an empty library: {all}");
        assert_eq!(x_of(&rows[2], "mood"), 48, "{all}");
        assert!(rows[2].contains("0 albums"), "the count stands: {all}");
        assert_eq!(x_of(&rows[4], "Sad [X]"), 17, "{all}");
    }

    #[test]
    fn at_80_cells_the_opener_ends_at_x84_the_line_at_x95_and_the_modal_is_banded() {
        let _en = english();
        // The queue folded: the room's 80 cells, x17–x96.
        let mut gui = wall_gui(1);
        gui.app.capabilities.mood_filters = true;
        let rows = draw(&mut gui);
        let line = &rows[2];
        // One album reads its own form; the opener ends 13 in, the pager
        // a cell in from the content's last.
        assert_eq!((x_of(line, "1 album "), x_of(line, "mood")), (25, 81), "{line}");
        assert_eq!(x_of(line, "◂ 1/1 ▸") + 7, 96, "the pager ends at x95: {line}");

        // Everything set: the strip ends by x95, its [X] standing.
        let all = MoodFilter::NONE
            .press(MoodScale::Valence, "happy")
            .press(MoodScale::Energy, "aggressive")
            .press(MoodScale::Voice, "instrumental")
            .toggle_tag("acoustic")
            .toggle_tag("party")
            .toggle_tag("danceable")
            .with_level(MoodLevel::Strict);
        let next = super::super::moods::RoomMoods { filter: all, ..Default::default() };
        let _ = super::super::moods::apply(&mut gui, super::super::ALBUMS_NAV, next);
        land_albums(&mut gui, all, &["Everything"]);
        let rows = draw(&mut gui);
        let all_rows = rows.join("\n");
        assert_eq!(x_of(&rows[4], "Happy · Aggressive"), 17, "{all_rows}");
        assert!(x_of(&rows[4], "[X]") + 2 <= 95, "{all_rows}");
        assert_eq!(x_of(&rows[2], "mood"), 81, "the opener never moves: {all_rows}");

        // The modal: centred in the room at x24–x89, r10–r19, and the room's
        // cells x17–x96 on its rows blank beside it; the rows above and
        // below stay the room's.
        press(&mut gui, KeyCode::Char('o'));
        let rows = draw(&mut gui);
        let all_rows = rows.join("\n");
        assert_eq!((x_of(&rows[10], "╭─ Filters"), x_of(&rows[10], "╮")), (24, 89), "{all_rows}");
        assert_eq!((x_of(&rows[19], "╰"), x_of(&rows[19], "╯")), (24, 89), "{all_rows}");
        for (r, row) in rows.iter().enumerate().take(20).skip(10) {
            assert!(cells(row, 17, 24).trim().is_empty() && cells(row, 90, 97).trim().is_empty(), "r{r}: {all_rows}");
        }
        assert_eq!(x_of(&rows[4], "Happy · Aggressive"), 17, "the strip stands over the band: {all_rows}");
        assert_eq!(gui.ui.hit(Position::new(20, 12)), Some(Act::Guard), "the band is inert");
        assert_eq!(x_of(&rows[11], "(•) Happy"), 26, "the draft opens on the choice: {all_rows}");
    }

    // ── One grid, and what a frame does besides its paint ────────────────

    /// A wall of sixty albums, and what else stands round it: what its page
    /// is laid out by.
    #[derive(Clone, Copy, Debug)]
    pub(super) struct Stand {
        pub(super) size: (u16, u16),
        pub(super) queue: bool,
        pub(super) hints: bool,
        /// A pick's banner over the room.
        pub(super) pick: bool,
        /// How many strips: none on an artist's wall, the letters on the
        /// root wall, the moods over them.
        pub(super) strips: usize,
    }

    /// Every [`Stand`] the tests of the grid walk: the opening size, the
    /// floor, a wide one, and one whose two rows of cards just fit, so that
    /// the tips line, a banner or a second strip each cost it the second.
    pub(super) fn stands() -> Vec<Stand> {
        let mut all = Vec::new();
        for size in [(100, 30), (100, 24), (160, 50), (101, 27)] {
            for bits in 0..8 {
                let on = |bit: u8| bits & (1 << bit) != 0;
                all.extend((0..3).map(|strips| Stand { size, queue: on(0), hints: on(1), pick: on(2), strips }));
            }
        }
        all
    }

    /// The Gui of `stand`, its albums `A 00` to `Z 59`, alphabetical.
    pub(super) fn stand_gui(stand: Stand) -> Gui {
        let name = |i: usize| format!("{} {i:02}", (b'A' + (i * 26 / 60) as u8) as char);
        let names: Vec<String> = (0..60).map(name).collect();
        let mut gui = if stand.strips == 0 {
            artist_gui("Vela", names.iter().map(|name| album(name, "Vela", 2019, None)).collect())
        } else {
            let mut gui = wall_gui(1);
            let mut moods = MoodFilter::NONE;
            if stand.strips == 2 {
                gui.app.capabilities.mood_filters = true;
                moods = moods.press(MoodScale::Energy, "relaxed");
                let next = super::super::moods::RoomMoods { filter: moods, ..Default::default() };
                let _ = super::super::moods::apply(&mut gui, super::super::ALBUMS_NAV, next);
            }
            land_albums(&mut gui, moods, &names.iter().map(String::as_str).collect::<Vec<_>>());
            gui
        };
        gui.queue_open = stand.queue;
        gui.config.gui.key_hints = stand.hints;
        if stand.pick {
            gui.app.capture = Some(crate::tui::app::Capture::Sonic(crate::tui::app::SonicSide::Start));
        }
        gui
    }

    /// The cards a frame of `stand` drew, in their order on the page: where
    /// each takes its press, and the name under its cover.
    fn cards(gui: &mut Gui, stand: Stand) -> Vec<(Position, String)> {
        let (width, height) = stand.size;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut cards = std::collections::BTreeMap::new();
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
            if let Some(Act::AlbCell(i)) = gui.ui.hit(Position { x, y }) {
                cards.entry(i).or_insert(Position { x, y });
            }
        }
        assert!(cards.keys().copied().eq(0..cards.len()), "{stand:?}: the page's places, none missed");
        let name = |at: &Position| (0..COVER_W).map(|x| buffer[(at.x + x, at.y + COVER_H)].symbol()).collect::<String>();
        cards.values().map(|at| (*at, name(at).trim_end().to_string())).collect()
    }

    /// The grid every reader asks for is the one on screen, where the cells
    /// draw the wall: as many cards as a full page shows, in as many columns
    /// and rows, at every size, with the queue open and folded, under the
    /// tips line, a pick's banner, and none, one or both strips. Guards a
    /// grid worked out from something the frame is not laid out by.
    #[test]
    fn the_walls_grid_is_the_page_on_screen() {
        let _en = english();
        crate::kit::theme::pin_modern_terminal();
        for stand in stands() {
            let mut gui = stand_gui(stand);
            let cards = cards(&mut gui, stand);
            let of = |axis: fn(&Position) -> u16| cards.iter().map(|(at, _)| axis(at)).collect::<std::collections::BTreeSet<_>>().len();
            let grid = grid(&mut gui);
            assert_eq!(grid, Grid { cols: of(|at| at.x), rows: of(|at| at.y) }, "{stand:?}");
            assert_eq!(grid.capacity(), cards.len(), "{stand:?}: a full page");
            let strips = usize::from(super::super::moods::strip_stands(&gui)) + usize::from(wall_ref(&gui).of.is_none());
            assert_eq!(strips, stand.strips, "{stand:?}: the strips stand as it says");
        }
    }

    /// On the second page, what a press opens, what the keyboard's hand holds
    /// for `c` and opens by Enter, and where a letter's jump lands it are
    /// each the album drawn in that place, in every state a page is laid out
    /// in. Guards the album a page's worth away, which a press opened once
    /// where a reader kept a grid of its own.
    #[test]
    fn a_press_the_hand_and_a_letter_reach_the_album_drawn_in_that_place() {
        let _en = english();
        crate::kit::theme::pin_modern_terminal();
        for stand in stands() {
            every_way_in_reaches_its_card(stand_gui(stand), stand, &|gui| {
                let cards = cards(gui, stand);
                cards.into_iter().map(|(at, name)| (gui.ui.hit(at).expect("a card"), name)).collect()
            });
        }
    }

    /// The claim for one `stand` and one face, whose frame `page` draws and
    /// reads: each card's press and its album's name, in their order on the
    /// page.
    pub(super) fn every_way_in_reaches_its_card(mut gui: Gui, stand: Stand, page: &dyn Fn(&mut Gui) -> Vec<(Act, String)>) {
        let opened = |gui: &Gui| drilled_album(gui).map(|(name, ..)| name.to_string());
        page(&mut gui);
        gui.act(Act::AlbPage(1));
        let shown = page(&mut gui);
        assert_ne!(shown[0].1, "A 00", "{stand:?}: the second page");
        for i in [0, shown.len() / 2, shown.len() - 1] {
            gui.act(shown[i].0.clone());
            assert_eq!(opened(&gui).as_ref(), Some(&shown[i].1), "{stand:?}: a press on card {i}");
            gui.act(Act::LibBack);
            assert_eq!(page(&mut gui), shown, "{stand:?}: back on its page");
        }

        // The hand, walked to the page's last card: ↓ shows it where it
        // rests, on the last card pressed.
        let last = shown.last().map(|(_, name)| name);
        press(&mut gui, KeyCode::Down);
        assert_eq!(held_card(&mut gui).and_then(|card| card.name).as_ref(), last, "{stand:?}: the hand's");
        press(&mut gui, KeyCode::Enter);
        assert_eq!(opened(&gui).as_ref(), last, "{stand:?}: and Enter's");
        gui.act(Act::LibBack);

        // A letter, where they stand: the first S comes on view under the
        // hand.
        page(&mut gui);
        if stand.strips > 0 {
            let first = wall_ref(&gui).view.strip.1[crate::kit::letter_bucket("S")];
            gui.act(Act::AlbJump(first));
            press(&mut gui, KeyCode::Down);
            let at = wall_ref(&gui).cursor;
            let shown = page(&mut gui);
            assert!(shown[at].1.starts_with('S') && (at == 0 || !shown[at - 1].1.starts_with('S')), "{stand:?}: the first S on view");
            assert_eq!(held_card(&mut gui).and_then(|card| card.name).as_ref(), Some(&shown[at].1), "{stand:?}");
        }
        assert_eq!(gui.app.capture.is_some(), stand.pick, "{stand:?}: laid out alike throughout");
    }

    /// What a frame does for a wall besides its paint, whichever face paints
    /// it. With no session, nothing. While the list is on its way another
    /// artist's wall starts afresh, and that alone. Landed, the page and the
    /// hand are held inside what there is, and the page goes on record and
    /// asks for its covers once. With no card to show the page alone is held:
    /// the hand, and the covers on record, stay for the filter to widen
    /// again. Guards a face that draws a wall and leaves a duty of the
    /// cells' behind.
    #[test]
    fn a_walls_frame_holds_its_page_and_asks_for_its_covers_once() {
        let art = |gui: &Gui| gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. }))).count();
        let mut gui = wall_gui(25);
        (gui.last_width, gui.last_height) = (100, 30);
        (gui.albums.wall.page, gui.albums.wall.cursor) = (9, 9);
        gui.app.connected = false;
        assert!(wall_slot(&mut gui).is_none());
        assert_eq!((gui.albums.wall.page, gui.albums.wall.cursor, art(&gui)), (9, 9, 0), "no session: nothing");
        gui.app.connected = true;
        let page = wall_slot(&mut gui).expect("the wall's page");
        assert_eq!((page.all, page.total, page.page, page.pages), (25, 25, 2, 3));
        assert_eq!(page.visible, [20, 21, 22, 23, 24]);
        assert!(page.letters.is_some(), "25 albums: the letters stand");
        assert_eq!((gui.albums.wall.page, gui.albums.wall.cursor), (2, 4), "held inside the last page");
        let files: Vec<String> = (20..25).map(|i| format!("aa{i}.jpeg")).collect();
        assert!(gui.app.wall_on_view_is(files.iter().map(String::as_str)), "the page is on record");
        assert_eq!(art(&gui), 5);
        wall_slot(&mut gui);
        assert_eq!(art(&gui), 5, "asked for once");
        gui.app.library.apply_filter("no such album".into());
        let page = wall_slot(&mut gui).expect("a wall with no card");
        assert_eq!((page.all, page.total, page.page, page.pages, page.visible.len()), (25, 0, 0, 1, 0));
        assert_eq!((gui.albums.wall.page, gui.albums.wall.cursor), (0, 4), "the page alone");
        assert!(gui.app.wall_on_view_is(files.iter().map(String::as_str)), "the record stays");

        // Another artist's wall, its albums on their way, then landed.
        let mut gui = artist_gui("Vela", vec![album("One", "Vela", 2019, None); 25]);
        (gui.last_width, gui.last_height) = (100, 30);
        wall_slot(&mut gui);
        (gui.library.wall.page, gui.library.wall.cursor, gui.library.wall.held) = (2, 3, true);
        assert!(wall_slot(&mut gui).is_some_and(|page| page.page == 2 && page.letters.is_none()), "his own page stands");
        let other = LibraryNode::Artist("Orbit".into());
        gui.act(Act::LibBack);
        let effects = gui.app.open_library_node(other.clone(), false);
        gui.pend(effects);
        assert!(wall_slot(&mut gui).is_none(), "the albums are on their way");
        let wall = &gui.library.wall;
        assert_eq!((wall.of.as_deref(), wall.page, wall.cursor, wall.held), (Some("Orbit"), 0, 0, false));
    }
}

// ── Feasibility ─────────────────────────────────────────────────────────────

#[cfg(test)]
mod feasibility {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::gui::cover::ENCODE_BUDGET;
    use crate::tui::art::Art;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// A distinct cover per album, with enough detail to exercise the
    /// samplers (a flat fill would flatter every path).
    fn a_cover(seed: u32) -> Art {
        let mut pixels = image::RgbImage::new(128, 128);
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            let v = ((x * (7 + seed)) ^ (y * (13 + seed))) as u8;
            *pixel = image::Rgb([v, v.wrapping_mul(3).wrapping_add(seed as u8), 255 - v]);
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        crate::tui::art::decode(&bytes.into_inner()).unwrap()
    }

    /// The page geometry the real wall uses with the queue folded away on
    /// a 100x30 window — every cell the page can hold.
    fn grid_rects() -> Vec<Rect> {
        let shape = GridShape::for_content(Rect { x: 2, y: 0, width: 80, height: 20 });
        (0..shape.capacity())
            .map(|i| {
                let cell = shape.cell(i);
                Rect { x: cell.x, y: cell.y, width: COVER_W, height: COVER_H }
            })
            .collect()
    }

    fn mosaic_slots(n: usize) -> Vec<Slot> {
        (0..n).map(|_| Slot::new(crate::tui::graphics::Graphics::disabled())).collect()
    }

    /// The page drawn once: how long that took.
    fn page_of(terminal: &mut Terminal<TestBackend>, slots: &mut [Slot], arts: &[Art]) -> Duration {
        let start = Instant::now();
        terminal
            .draw(|frame| {
                let pace = Pace::frame();
                for ((slot, art), rect) in slots.iter_mut().zip(arts).zip(grid_rects()) {
                    slot.draw_paced(frame, rect, art, &pace);
                }
            })
            .unwrap();
        start.elapsed()
    }

    /// The first go under `limit`, or the quickest of eight: a thread that
    /// stood still makes one go slow, a page too dear makes every one.
    fn quickest(limit: Duration, mut go: impl FnMut() -> Duration) -> Duration {
        let mut best = Duration::MAX;
        for _ in 0..8 {
            best = best.min(go());
            if best < limit {
                break;
            }
        }
        best
    }

    #[test]
    fn a_page_of_mosaic_covers_renders_in_one_frame() {
        let rects = grid_rects();
        let arts: Vec<Art> = (0..rects.len() as u32).map(a_cover).collect();
        let mut slots = Vec::new();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

        // Each go on slots that have drawn nothing yet.
        let first = quickest(Duration::from_millis(250), || {
            slots = mosaic_slots(rects.len());
            page_of(&mut terminal, &mut slots, &arts)
        });

        // Every slot painted its whole box with mosaic cells.
        let buffer = terminal.backend().buffer();
        for rect in grid_rects() {
            let mut painted = 0;
            for y in rect.y..rect.bottom() {
                for x in rect.x..rect.right() {
                    if buffer[(x, y)].symbol() != " " {
                        painted += 1;
                    }
                }
            }
            assert_eq!(
                painted,
                usize::from(rect.width) * usize::from(rect.height),
                "a slot at {rect:?} left blank cells"
            );
        }

        let second = quickest(Duration::from_millis(100), || page_of(&mut terminal, &mut slots, &arts));
        eprintln!("mosaic grid: {first:?} first frame, {second:?} cached");
        // Generous ceilings — a debug build on shared hardware. What they
        // guard is the shape of the cost: a page must render inside a
        // frame's budget, not a second's.
        assert!(first.as_millis() < 250, "first mosaic frame took {first:?}");
        assert!(second.as_millis() < 100, "cached mosaic frame took {second:?}");
    }

    #[test]
    fn pixel_covers_upgrade_within_the_budget_not_all_at_once() {
        use ratatui_image::picker::ProtocolType;

        for protocol in [ProtocolType::Kitty, ProtocolType::Sixel, ProtocolType::Iterm2] {
            let rects = grid_rects();
            let arts: Vec<Art> = (0..rects.len() as u32).map(a_cover).collect();
            let mut slots: Vec<Slot> = (0..rects.len())
                .map(|_| Slot::new(crate::tui::graphics::Graphics::forced(protocol)))
                .collect();
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

            // Frames run until every slot has upgraded to pixels. Each one
            // is bounded by the budget plus at most ONE encode that began
            // inside it — that overshoot is the price of not asking the
            // encoder how long it will take before starting it. So what is
            // checked is when each encode began, not how long a frame took:
            // a debug-build sixel encode is ~50 ms on the dev Mac and ~750
            // ms on a shared CI runner with the suite running beside it, so
            // no fixed ceiling on the frame fits both (a 700 ms one failed
            // there, 2026-09-27 twice, while a whole page encoded at once
            // here stays under it).
            let mut frames = 0;
            let mut worst = Duration::ZERO;
            while slots.iter().any(|slot| slot.key.is_none()) {
                frames += 1;
                assert!(frames <= 30, "{protocol:?}: covers never all upgraded");
                let start = Instant::now();
                let mut late = Vec::new();
                terminal
                    .draw(|frame| {
                        let pace = Pace::frame();
                        // No earlier than the pace's own start, so an
                        // encode the pace allowed began before this clock
                        // reached the budget too.
                        let opened = Instant::now();
                        for ((slot, art), rect) in
                            slots.iter_mut().zip(&arts).zip(grid_rects())
                        {
                            let (encodes, at) = (slot.encodes(), opened.elapsed());
                            slot.draw_paced(frame, rect, art, &pace);
                            if slot.encodes() > encodes && at >= ENCODE_BUDGET {
                                late.push(at);
                            }
                        }
                    })
                    .unwrap();
                worst = worst.max(start.elapsed());
                assert!(late.is_empty(), "{protocol:?}: frame {frames} began encodes at {late:?}");
            }

            let encodes = |slots: &[Slot]| slots.iter().map(Slot::encodes).sum::<u32>();
            let before = encodes(&slots);
            let cached = page_of(&mut terminal, &mut slots, &arts);
            eprintln!(
                "{protocol:?} grid: {frames} frames to upgrade, worst {worst:?}, cached {cached:?}"
            );
            assert_eq!(encodes(&slots), before, "{protocol:?}: the per-slot caches saved nothing");
        }
    }
}
