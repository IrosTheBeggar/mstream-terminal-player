//! Keep a copy's ways in from the browse rooms, the GUI's half (the
//! design-term-fed spec §4–§5, §6.9, §12.3; the user's 2026-10-27 calls):
//! the shell's hosting of the Keep a copy window, the Copies list and the
//! picker over every room — drawn, keyed, the room inert beneath, the poll
//! watched from wherever they stand; the rooms' one `c` (§4.9) and `C`; the
//! header line's word "keep a copy" in the accent and the copy state in its place,
//! with the line's give-way (§4.1.4); the rows', cards' and folder rows'
//! marks, asked of the App's per-page holder (§5.0); the tips line's keep
//! segment. The window's insides are `keep`'s; every fact is the App's
//! (`tui::app::keep`).

use std::hash::{Hash, Hasher};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use rust_i18n::t;

use crate::api::types::{Album, JobMark, Track};
use crate::kit::theme::legacy_conhost;
use crate::kit::width;
use crate::tui::app::keep::{KeepTarget, KeepWatch, MarkAsk, MarksPage};
use crate::tui::app::{App, Entry};
use crate::tui::worker::LibraryNode;

#[cfg(feature = "window")]
use super::ytdl_here::{SpotTone, SpotWords};
use super::{Act, DISCOVER_NAV, FILES_NAV, Gui, SEARCH_NAV, Screen, accent, albums, bright_bold, keep, put};

// ── State ───────────────────────────────────────────────────────────────────

/// What the shell keeps of the rooms' marks: the rows the last ask carried,
/// as a hash — a page's rows are copied out of the App and handed to its
/// holder only when they change (a new page, a block scrolled into view, a
/// page turn), never every frame — and whether this frame's room asked.
#[derive(Debug, Default)]
pub(crate) struct DoorsUi {
    seen: Option<u64>,
    asked: bool,
    /// The page whose word stood this visit ([`page_id`]): it stays for the
    /// visit, live, whatever the gate says meanwhile (spec §3.2) — until a
    /// frame draws no page's spot (another room, another screen) or another
    /// page's.
    latched: Option<u64>,
    spotted: bool,
}

// ── The window, hosted by the shell (spec §12.3) ────────────────────────────

/// Keep a copy or the Copies list is up — over whichever room.
pub(super) fn window_open(gui: &Gui) -> bool {
    gui.app.keep.flow.is_some() || gui.discover.copies.is_some()
}

/// Keep a copy (or Where copies land, or the Into a folder chooser in its
/// place) and the Copies list, drawn over the room on screen: centred in the
/// room's content and clearing its width on their rows (the band), the
/// whole frame inert beneath.
pub(super) fn draw_window(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    if gui.screen != Screen::Library {
        return;
    }
    let room = super::content_rect(area.width, area.height, gui.queue_open, gui.footer());
    if gui.app.keep.flow.is_some() {
        keep::draw(frame, gui, area, room);
    }
    if gui.discover.copies.is_some() {
        keep::draw_copies(frame, gui, area, room);
    }
}

/// The window's keys while it is up, in any room: it has them all.
pub(super) fn window_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if gui.screen != Screen::Library {
        return None;
    }
    if gui.app.keep.flow.is_some() {
        keep::handle_key(gui, key);
        return Some(false);
    }
    if gui.discover.copies.is_some() {
        keep::copies_key(gui, key);
        return Some(false);
    }
    None
}

/// The wheel over the window: Where copies land's folders, the Copies
/// list's rows; Keep a copy holds its own still.
pub(super) fn wheel(gui: &mut Gui, delta: i32) {
    if gui.app.keep.flow.is_some() {
        keep::dest_wheel(gui, delta);
    } else {
        keep::copies_wheel(gui, delta);
    }
}

/// The tips line while the window is up.
pub(super) fn tips(gui: &Gui) -> String {
    if gui.app.keep.flow.is_some() { keep::tips(gui) } else { keep::copies_tips(gui) }
}

/// The poll's beat from what shows, whichever room (clause 112; the user's
/// 2026-10-27 call on Copies): the quick beat while the Copies list is up
/// or a window's own copy moves; the room's while a window stands, the
/// Discover room shows, or a connected server's page shows a mark or a
/// state still moving (spec §5.0); none otherwise. Set after
/// `keep::frame_tick`, which knows the Discover room alone. A frame whose
/// room asked no page's marks before it drops the page's holder: its
/// marks, and the poll they kept, go with the page.
pub(super) fn watch(gui: &mut Gui) {
    if !std::mem::take(&mut gui.doors.asked) {
        gui.app.keep_marks_drop();
        gui.doors.seen = None;
    }
    if !std::mem::take(&mut gui.doors.spotted) {
        gui.doors.latched = None;
    }
    let library = gui.screen == Screen::Library;
    let modal = library && (gui.discover.copies.is_some() || gui.app.keep_flow_live());
    let marked = gui.app.session.peer.is_some() && (gui.browse_room() || gui.active == SEARCH_NAV) && gui.app.keep_marks_live();
    let room = library && (gui.active == DISCOVER_NAV || gui.app.keep.flow.is_some() || marked);
    let watch = match (modal, room) {
        (true, _) => KeepWatch::Modal,
        (false, true) => KeepWatch::Room,
        (false, false) => KeepWatch::Away,
    };
    gui.app.keep_watch(watch);
}

// ── `c` and `C` in the browse rooms (spec §4.9) ─────────────────────────────

/// The rooms this door serves: every browse room and Search — never the
/// Discover room, whose own `c` and `C` stand.
fn served(gui: &Gui) -> bool {
    gui.screen == Screen::Library
        && gui.app.connected
        && gui.active != DISCOVER_NAV
        && (gui.browse_room() || gui.active == SEARCH_NAV)
}

/// A Library room whose drill this door reads: the Albums room's, an
/// artist's, a genre's, Recent's.
fn library_room(gui: &Gui) -> bool {
    gui.active == super::ALBUMS_NAV || super::library::root_of(gui.active).is_some()
}

/// What the keyboard holds in the room on screen: a wall's card, or a row
/// of its list — by its pane and index. `None` while the cursor is stowed,
/// or holds `..` (the page's own subject then, §4.5). The hovered row or
/// card never counts (rule 10).
enum Held {
    Card,
    Row(crate::tui::app::Tab, usize),
}

fn held(gui: &Gui) -> Option<Held> {
    if !served(gui) {
        return None;
    }
    if albums::wall_up(gui) {
        return albums::wall_ref(gui).held.then_some(Held::Card);
    }
    let list = gui.room_list()?;
    if !gui.list_view(list).held {
        return None;
    }
    let tab = list.tab()?;
    let pane = gui.app.pane_for(tab);
    let index = pane.state.selected()?;
    match pane.entries.get(index)? {
        Entry::Parent => None,
        _ => Some(Held::Row(tab, index)),
    }
}

/// The held thing's target — `None` where it has no way in (an artist row,
/// a library row at `/`, a card whose credit is not known, your own song).
fn held_target(gui: &mut Gui, held: Held) -> Option<KeepTarget> {
    match held {
        Held::Card => {
            let card = albums::held_card(gui)?;
            gui.app.keep_album_card(&card)
        }
        Held::Row(tab, index) => {
            let origin = gui.app.origin();
            match gui.app.pane_for(tab).entries.get(index)? {
                Entry::Track { track, .. } => gui.app.keep_track(&origin, track, Some(tab)),
                // Folder scope comes from the Files room alone (rule 2).
                Entry::Dir { path, .. } if gui.active == FILES_NAV => gui.app.keep_folder(path),
                _ => None,
            }
        }
    }
}

/// The page's own subject, which the header word keeps (W1, W4, W6): the
/// album page, the artist's wall, a Files folder below a library's top.
fn page_target(gui: &Gui) -> Option<KeepTarget> {
    if !served(gui) {
        return None;
    }
    if gui.active == FILES_NAV {
        return gui.app.keep_folder(&gui.app.path);
    }
    if !library_room(gui) {
        return None;
    }
    match gui.app.library_stack.here() {
        LibraryNode::Album { .. } => gui.app.keep_album_page(),
        LibraryNode::Artist(_) => gui.app.keep_artist_wall(),
        _ => None,
    }
}

/// A target that opens a window: its own server's gate open and a choice
/// to offer.
fn opens(gui: &Gui, target: Option<KeepTarget>) -> Option<KeepTarget> {
    target.filter(|t| !gui.app.keep_choices(t.clone()).is_empty())
}

/// The browse rooms' `c` and `C`: Keep a copy on what §4.9 names — the
/// held row or card, else the page's subject; the Copies list while the
/// gate of the own server in front is open (the user's 2026-10-27
/// decision). Where `c` keeps nothing it is inert — no note, no sound.
/// `None` passes the key on.
pub(super) fn room_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if !served(gui) || key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
        return None;
    }
    match key.code {
        KeyCode::Char('c') => {
            match held(gui) {
                Some(held) => {
                    let target = held_target(gui, held);
                    if let Some(target) = opens(gui, target) {
                        keep::open(gui, target);
                    }
                }
                None => open_page(gui),
            }
            Some(false)
        }
        KeyCode::Char('C') if gui.app.keep_copies_ready() => {
            keep::open_copies(gui);
            Some(false)
        }
        _ => None,
    }
}

/// The header word, or the state in its place, clicked: what `c` does with
/// the cursor stowed — the page's window, on its copy where it has one; a
/// word that stood this visit, its gate closed since, opens the window on
/// its one plain line and Close (spec §3.2).
pub(super) fn open_page(gui: &mut Gui) {
    let target = page_target(gui);
    if let Some(target) = opens(gui, target.clone()) {
        keep::open(gui, target);
    } else if let Some(target) = target.filter(|_| latched(gui)) {
        keep::open_off(gui, target);
    }
}

/// The page on screen, as its spot remembers the visit, and as its control is
/// named in the window: the room, the session, its node or its Files path.
/// `None` off the pages a word serves.
pub(super) fn page_id(gui: &Gui) -> Option<u64> {
    let files = gui.active == FILES_NAV;
    if !served(gui) || !(files || library_room(gui)) {
        return None;
    }
    Some(sig(|h| {
        (gui.active, gui.app.session_gen()).hash(h);
        if files {
            gui.app.path.hash(h);
        } else {
            hash_node(gui.app.library_stack.here(), h);
        }
    }))
}

/// The page's word stood this visit (spec §3.2).
fn latched(gui: &Gui) -> bool {
    page_id(gui).is_some_and(|id| gui.doors.latched == Some(id))
}

/// The keys are somewhere `c` does not reach the page: the queue panel
/// holds them, or the bar's filter takes text (spec §4.9).
fn keys_elsewhere(gui: &Gui) -> bool {
    (gui.queue_open && gui.app.focus == crate::tui::app::Focus::Queue) || gui.app.filtering
}

/// `c` keeps the held thing here — what the tips line names (§6.9).
fn held_keeps(gui: &mut Gui) -> bool {
    match held(gui) {
        Some(held) => {
            let target = held_target(gui, held);
            opens(gui, target).is_some()
        }
        None => false,
    }
}

// ── The header word and the state in its place (spec §4.1, §5.1) ───────────

/// What stands after a header line's left run: the word, or the page's copy
/// state in its place — a button (`live`) while the gate lets its press open
/// the window and nothing stands over the line, plain text otherwise. What
/// it says, not how: each face puts it in its own words' ink and marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    /// The state the page's own copy is in; `None` is the word.
    pub mark: Option<JobMark>,
    pub live: bool,
}

impl Spot {
    /// The cells' text: the word, or the state in the tile words.
    fn text(&self) -> String {
        self.mark.map_or_else(keep_word, keep::mark_word)
    }

    /// The cells' ink at rest: the word's ACCENT, or the state's token.
    fn style(&self) -> Style {
        self.mark.map_or_else(accent, keep::mark_style)
    }
}

/// A page's spot this frame: the one its header line plans for — the word
/// or the state whenever the page has a spot at all this visit, drawn or
/// not — and whether it is drawn. While it is not, the line stands as
/// planned, its room blank: nothing shifts as a row is picked up (spec
/// §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct PageSpot {
    /// The planned spot's width in cells, 0 where the page has none.
    pub cells: u16,
    pub planned: Option<Spot>,
    pub shown: bool,
}

impl PageSpot {
    /// The spot as the cells draw it: none while it only keeps its room.
    pub(super) fn drawn(&self) -> Option<&Spot> {
        self.planned.as_ref().filter(|_| self.shown)
    }
}

/// The spot of the page on screen: the state whenever the page's own copy
/// has one, gate open or closed, cursor stowed or held; else the word,
/// while `c` with the cursor stowed keeps the page — or kept it earlier
/// this visit (spec §3.2: once drawn, it stays for the visit). A cancelled
/// copy, or one with nothing to copy, leaves the word. The word is not
/// drawn while a row is held, the queue panel holds the keys or the filter
/// takes text — where its key does not work (rule 9). Under a dialog or a
/// popup ([`Gui::line_dead`]) it stands where it stood, as a state does,
/// and takes no press (the owner's 2026-12-21 answer).
pub(super) fn page_spot(gui: &mut Gui) -> PageSpot {
    if gui.screen != Screen::Library {
        return PageSpot::default();
    }
    let id = page_id(gui);
    gui.doors.spotted = true;
    if gui.doors.latched != id {
        gui.doors.latched = None;
    }
    let opens = opens(gui, page_target(gui)).is_some();
    if opens {
        gui.doors.latched = id;
    }
    // Whether the word stands, and a state is its button, is the page's to
    // say; what lies over the line only takes the press.
    let stands = opens || (latched(gui) && page_target(gui).is_some());
    let live = stands && !gui.line_dead();
    let mark = gui.app.keep_page_state().filter(|mark| *mark != JobMark::Cancelled);
    let planned = (mark.is_some() || stands).then_some(Spot { mark, live });
    let hidden = mark.is_none() && (held(gui).is_some() || keys_elsewhere(gui));
    PageSpot {
        cells: planned.map_or(0, |spot| cells(&spot.text())),
        planned,
        shown: planned.is_some() && !hidden,
    }
}

/// The spot at (x, y): the word in the ACCENT (a state in its token),
/// BRIGHT BOLD under the pointer while live; its cells a click that is `c`
/// with the cursor stowed. No tooltip: the word says itself.
pub(super) fn draw_spot(frame: &mut Frame, gui: &mut Gui, x: u16, y: u16, spot: &Spot) {
    let text = spot.text();
    let rect = Rect { x, y, width: cells(&text), height: 1 };
    let hover = spot.live && gui.ui.hovers(rect);
    put(frame, x, y, &text, if hover { bright_bold() } else { spot.style() });
    if spot.live {
        gui.ui.click(rect, Act::KeepWord);
    }
}

/// How a copy that stands at `mark` is said in the words egui draws, on a
/// page's line one and on a wall's card, with no press. The check of a kept
/// copy and of one already yours is egui's to draw, as the YouTube door's is;
/// a failure leads with its "! ", as every gold line does (the owner's ruling
/// 6 of 2026-12-01); the other states are their words alone.
#[cfg(feature = "window")]
pub(crate) fn mark_words(mark: JobMark) -> SpotWords {
    let said = keep::mark_said(mark);
    let (words, tone) = match mark {
        JobMark::Copying => (said, SpotTone::Accent),
        JobMark::Kept => (said, SpotTone::Ok),
        JobMark::Failed | JobMark::Stopped | JobMark::Refused => (crate::kit::warned(&said), SpotTone::Gold),
        JobMark::Waiting | JobMark::Stopping | JobMark::Yours | JobMark::Cancelled => (said, SpotTone::Dim),
    };
    SpotWords { words, tone, ticked: matches!(mark, JobMark::Kept | JobMark::Yours), act: None }
}

/// A page's spot in the words egui draws, the word or its copy's state
/// ([`mark_words`]), and whether it is drawn or only keeps its room. The press
/// goes with `live`. `None` where the page has no spot.
#[cfg(feature = "window")]
pub(crate) fn spot_words(spot: &PageSpot) -> Option<(SpotWords, bool)> {
    let Spot { mark, live } = spot.planned?;
    let words = mark.map_or_else(word_spot, mark_words);
    Some((SpotWords { act: live.then_some(Act::KeepWord), ..words }, spot.shown))
}

/// The word as a spot says it.
#[cfg(feature = "window")]
fn word_spot() -> SpotWords {
    SpotWords { words: keep_word(), tone: SpotTone::Accent, ticked: false, act: None }
}

/// All that a page's spot may say on a peer: the word, and every state its
/// copy may stand in there. One that was cancelled leaves the word.
#[cfg(feature = "window")]
pub(crate) fn spot_says() -> Vec<SpotWords> {
    use JobMark::{Copying, Failed, Kept, Refused, Stopped, Stopping, Waiting, Yours};
    let states = [Waiting, Copying, Stopping, Kept, Yours, Failed, Stopped, Refused];
    std::iter::once(word_spot()).chain(states.map(mark_words)).collect()
}

// ── The header line's give-way (spec §4.1.4) ────────────────────────────────

/// What a header line's subject is, as step 4 clips it.
#[derive(Debug, Clone, Copy)]
pub(super) enum Subject<'a> {
    /// A title, an artist, a room's name: clipped from its tail.
    Title(&'a str),
    /// A Files path: whole leading segments go first ("…/Borrowed Tapes"),
    /// the open folder's own name whole while it fits.
    Path(&'a str),
}

impl Subject<'_> {
    fn text(&self) -> &str {
        match self {
            Subject::Title(text) | Subject::Path(text) => text,
        }
    }
}

/// A header line's pieces, in cells.
#[derive(Debug, Clone, Copy)]
pub(super) struct Head<'a> {
    /// The content's width.
    pub width: u16,
    /// The cells before the subject: the way back whole, and shrunk to its
    /// glyph (step 3) — "◂ Albums  " / "◂  ", "◂ Files ▸ " / "◂ ".
    pub lead: (u16, u16),
    pub subject: Subject<'a>,
    /// An album's credit, drawn " — {credit}" after its name (the user's
    /// 2026-10-27 call): it gives way before the name does.
    pub credit: Option<&'a str>,
    /// " · 2019", an album's year after its credit (the owner's 2026-12-15
    /// call): it goes right after the count. None in any other head, 0.
    pub year: u16,
    /// " · read-only" (step 1).
    pub tail: u16,
    /// The count (step 2): right-aligned, or riding the left run two cells
    /// after the subject (`inline`, the artist's wall's "4 albums").
    pub count: u16,
    pub inline: bool,
    /// Cells at the line's right that never give way: the pager.
    pub pager: u16,
    /// The word's or the state's (step 5).
    pub spot: u16,
}

/// Keep a copy's word, as both faces say it on a page of a peer's.
pub(super) fn keep_word() -> String {
    t!("gui.discover.keep.keep_word").to_string()
}

/// What a line one's subject ends in on a peer, which takes nothing
/// (contract clause 26): " · read-only".
pub(super) fn read_only_tail() -> String {
    format!(" · {}", t!("gui.srv.read_only"))
}

/// How a header line stands once it fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeadPlan {
    pub tail: bool,
    pub count: bool,
    pub year: bool,
    /// The way back as its glyph alone.
    pub short: bool,
    pub subject: String,
    /// " — {credit}" as drawn, clipped, while it stands.
    pub credit: Option<String>,
    pub spot: bool,
}

impl<'a> Head<'a> {
    /// The album page's line (§4.2): `back` its way back whole ("◂ Albums",
    /// "◂ {artist}"), the name two cells after it, its credit beside it and
    /// its `year` after that (" · 2019", or nothing), the count at the right
    /// (or nothing, while there is none).
    pub(super) fn album_page(width: u16, back: &str, title: &'a str, credit: Option<&'a str>, year: &str, count: &str, spot: u16) -> Head<'a> {
        let glyph = super::back_glyph();
        Head {
            width,
            lead: (cells(back) + 2, cells(glyph) + 2),
            subject: Subject::Title(title),
            credit,
            year: cells(year),
            tail: 0,
            count: cells(count),
            inline: false,
            pager: 0,
            spot,
        }
    }

    /// The artist's wall's line (§4.3): `back` "◂ Artists", `way` "▸ " and
    /// the artist one cell after, the count riding two cells after it, the
    /// pager's `pager` cells at the right.
    pub(super) fn artist_wall(width: u16, back: &str, way: &str, artist: &'a str, count: Option<&str>, pager: u16, spot: u16) -> Head<'a> {
        let glyph = super::back_glyph();
        Head {
            width,
            lead: (cells(back) + 1 + cells(way), cells(glyph) + 2),
            subject: Subject::Title(artist),
            credit: None,
            year: 0,
            tail: 0,
            count: count.map_or(0, cells),
            inline: true,
            pager,
            spot,
        }
    }

    /// Search's place line: `back` its way back whole ("◂ Albums"), `way`
    /// "▸ " and what was opened one cell after, then as the album page's line
    /// an album's credit, its `year` and the count at the right, each nothing
    /// where there is none.
    pub(super) fn search_place(width: u16, back: &str, way: &str, title: &'a str, credit: Option<&'a str>, year: &str, count: &str) -> Head<'a> {
        let glyph = super::back_glyph();
        Head {
            width,
            lead: (cells(back) + 1 + cells(way), cells(glyph) + 2),
            subject: Subject::Title(title),
            credit,
            year: cells(year),
            tail: 0,
            count: cells(count),
            inline: false,
            pager: 0,
            spot: 0,
        }
    }

    /// A connected server's Files crumb (§4.5): back ◂ and a space where
    /// `back` has somewhere to go (not at a one-library server's top), then
    /// `prefix` ("Files ▸ ") and the path — at `/` the room's name alone —
    /// then `tail` (" · read-only"), the count at the right (none while the
    /// folder lists). Short, the prefix goes and back stays.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn crumb(width: u16, back: bool, prefix: &str, path: &'a str, files: &'a str, tail: &str, count: Option<&str>, spot: u16) -> Head<'a> {
        let back = if back { 2 } else { 0 };
        let at_top = path.is_empty();
        Head {
            width,
            lead: if at_top { (back, back) } else { (back + cells(prefix), back) },
            subject: if at_top { Subject::Title(files) } else { Subject::Path(path) },
            credit: None,
            year: 0,
            tail: cells(tail),
            count: count.map_or(0, cells),
            inline: false,
            pager: 0,
            spot,
        }
    }
}

/// The cells between a line's left run and its spot.
pub(super) const SPOT_GAP: u16 = 3;
/// The cells kept free before a right-aligned count or the pager.
const RIGHT_FREE: u16 = 2;
/// A subject (and a credit) clips no shorter while the spot can still go.
const SUBJECT_FLOOR: usize = 12;
/// What joins an album's name and its credit — the album page's own
/// "{album} — {artist}"; the legacy console's " - " (no em dash in its
/// code page).
fn credit_sep() -> &'static str {
    if legacy_conhost() { " - " } else { " — " }
}

fn cells(text: &str) -> u16 {
    width(text) as u16
}

/// The cells a plan takes, its right reserve included.
fn used(head: &Head<'_>, plan: &HeadPlan) -> u16 {
    let lead = if plan.short { head.lead.1 } else { head.lead.0 };
    let mut sum = lead + cells(&plan.subject) + plan.credit.as_deref().map_or(0, cells);
    if plan.year {
        sum += head.year;
    }
    if plan.tail {
        sum += head.tail;
    }
    if plan.count && head.inline {
        sum += 2 + head.count;
    }
    if plan.spot {
        sum += SPOT_GAP + head.spot;
    }
    sum + if head.pager > 0 {
        head.pager + RIGHT_FREE
    } else if plan.count && !head.inline {
        head.count + RIGHT_FREE
    } else {
        0
    }
}

/// A step of a line's give-way: what may still stand on it, the subject whole.
pub(super) struct Step {
    pub tail: bool,
    pub count: bool,
    pub year: bool,
    /// The way back is its glyph alone.
    pub short: bool,
}

/// The order a line's pieces give way in before its subject does, in cells
/// ([`fit`]) and in the points egui draws a head in (browse/egui_view.rs):
/// told once, so the two faces never drop a piece in another order.
pub(super) const LADDER: [Step; 5] = [
    Step { tail: true, count: true, year: true, short: false },
    Step { tail: false, count: true, year: true, short: false },
    Step { tail: false, count: false, year: true, short: false },
    Step { tail: false, count: false, year: false, short: false },
    Step { tail: false, count: false, year: false, short: true },
];

/// The give-way: while the line does not fit — 2 cells kept free before
/// its count or pager — " · read-only" goes, then the count, then an album's
/// year, then the way back shrinks to its glyph ([`LADDER`]), then the
/// subject clips to a floor of 12 cells (the credit first, then the name),
/// then the word (or the state) goes and the subject takes the room it frees
/// — each only as far as needed: a credit that went whole gives the way back,
/// the year and the count back as far as they fit without it.
pub(super) fn fit(head: &Head<'_>) -> HeadPlan {
    let plan = fit_with(head);
    if head.credit.is_some() && plan.credit.is_none() {
        return fit_with(&Head { credit: None, ..*head });
    }
    plan
}

/// [`fit`] with the credit as it stands.
fn fit_with(head: &Head<'_>) -> HeadPlan {
    let credit = head.credit.map(|credit| format!("{}{credit}", credit_sep()));
    let spot = head.spot > 0;
    for Step { tail, count, year, short } in LADDER {
        let plan = HeadPlan {
            tail: tail && head.tail > 0,
            count: count && head.count > 0,
            year: year && head.year > 0,
            short,
            subject: head.subject.text().to_string(),
            credit: credit.clone(),
            spot,
        };
        if used(head, &plan) <= head.width {
            return plan;
        }
    }
    let bare = HeadPlan { tail: false, count: false, year: false, short: true, subject: String::new(), credit: None, spot };
    let room = |spot: bool| head.width.saturating_sub(used(head, &HeadPlan { spot, ..bare.clone() }));
    if spot && let Some((subject, credit)) = clipped(head, room(true), SUBJECT_FLOOR) {
        return HeadPlan { subject, credit, ..bare };
    }
    let (subject, credit) = clipped(head, room(false), 0).unwrap_or_default();
    HeadPlan { subject, credit, spot: false, ..bare }
}

/// [`fit`] for an album page whose way back already names its credit (an
/// artist's wall opened it, "◂ Boukmanflow"): the artist is said once —
/// the credit stands only once the way back has shrunk to its glyph.
pub(super) fn fit_album(head: &Head<'_>, named: bool) -> HeadPlan {
    if named {
        let bare = fit(&Head { credit: None, ..*head });
        if !bare.short {
            return bare;
        }
    }
    fit(head)
}

/// The subject and its credit in `room` cells: the credit clipped to the
/// floor, else gone; the name clipped — a title from its tail, a path by
/// its leading segments — to `floor` at least, else `None`.
fn clipped(head: &Head<'_>, room: u16, floor: usize) -> Option<(String, Option<String>)> {
    let room = usize::from(room);
    let name = head.subject.text();
    let name_w = width(name);
    let sep_w = width(credit_sep());
    if let Some(credit) = head.credit
        && name_w + sep_w + SUBJECT_FLOOR.min(width(credit)) <= room
    {
        let shown = clip_tail(credit, room - name_w - sep_w);
        return Some((name.to_string(), Some(format!("{}{shown}", credit_sep()))));
    }
    if name_w <= room {
        return Some((name.to_string(), None));
    }
    if room < floor.max(1) {
        return None;
    }
    let shown = match head.subject {
        Subject::Title(title) => clip_tail(title, room),
        Subject::Path(path) => clip_path(path, room),
    };
    Some((shown, None))
}

/// `text` in `room` cells, clipped from its tail with the kit's mark — a
/// space the cut left before the mark trimmed.
fn clip_tail(text: &str, room: usize) -> String {
    let clipped = super::bar::clip(text, room).into_owned();
    let mark = if legacy_conhost() { '»' } else { '…' };
    match clipped.strip_suffix(mark) {
        Some(body) if body.ends_with(' ') => format!("{}{mark}", body.trim_end()),
        _ => clipped,
    }
}

/// A path in `room` cells (§4.1.4 step 4): its whole leading segments go —
/// "…/Boukmanflow/Borrowed Tapes", "…/Borrowed Tapes" — the open folder's
/// own name kept whole while it fits, else "…/" and that name clipped from
/// its tail. Measured in cells.
pub(super) fn clip_path(path: &str, room: usize) -> String {
    if width(path) <= room {
        return path.to_string();
    }
    let mark = if legacy_conhost() { "»" } else { "…" };
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    for at in 1..segments.len() {
        let shown = format!("{mark}/{}", segments[at..].join("/"));
        if width(&shown) <= room {
            return shown;
        }
    }
    match segments.last() {
        Some(last) if segments.len() > 1 && room > 2 => format!("{mark}/{}", clip_tail(last, room - 2)),
        _ => clip_tail(path, room),
    }
}

// ── Marks (spec §5) ─────────────────────────────────────────────────────────

/// A row a page asks its mark of, copied out of the App for the ask.
pub(super) enum Row {
    Song(Box<Track>),
    Card(Box<Album>),
    Folder(String),
}

/// The page's own ask, first in its first lookup.
pub(super) enum Own {
    None,
    AlbumPage,
    ArtistWall,
    Folder(String),
}

/// A hash of what a page shows, fed by the caller: its identity and its
/// rows' (cheap — no row is copied to hash it).
pub(super) fn sig(feed: impl FnOnce(&mut std::collections::hash_map::DefaultHasher)) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    feed(&mut hasher);
    hasher.finish()
}

/// A page's identity in a hash: its node, the parts that tell one page
/// from another.
pub(super) fn hash_node(node: &LibraryNode, hasher: &mut impl Hasher) {
    std::mem::discriminant(node).hash(hasher);
    match node {
        LibraryNode::Album { name, artist, album_artist, year, .. } => (name, artist, album_artist, year).hash(hasher),
        LibraryNode::Artist(name) => name.hash(hasher),
        LibraryNode::Genre(name, source) => (name, source).hash(hasher),
        _ => {}
    }
}

/// Ask a connected server's page's marks (spec §5.0; the user's 2026-10-27
/// call): the page's own ask every frame — one comparison when it stands —
/// and its rows on screen or near (whole blocks, [`near`]) whenever
/// `rows_sig` moved since the last ask, copied out then; the App's holder
/// batches them (at most 100 a lookup, one lookup out at a time), keeps
/// them for the page and asks again only a row whose copy was live and
/// ended, or was cleared or left the list. Never on the user's own server.
pub(super) fn ask(gui: &mut Gui, page: MarksPage, own: Own, rows_sig: u64, rows: impl FnOnce(&App) -> Vec<Row>) {
    if gui.app.session.peer.is_none() {
        return;
    }
    gui.doors.asked = true;
    // A move — the state in front stamped anew — the marks' flag landing,
    // an album page's credit asked no longer, or rows gone stale, is news
    // for the same rows.
    gui.app.keep_sync();
    let resolving = gui.app.album_credit_resolving();
    let seen = sig(|h| {
        (rows_sig, gui.app.keep.epoch, &gui.app.keep.owner, gui.app.keep_caps().discovery_plugins, resolving, gui.app.keep_marks_stirred()).hash(h)
    });
    let rows = if gui.doors.seen != Some(seen) { rows(&gui.app) } else { Vec::new() };
    gui.doors.seen = Some(seen);
    let mut asks: Vec<MarkAsk<'_>> = Vec::with_capacity(rows.len() + 1);
    match &own {
        Own::None => {}
        Own::AlbumPage => asks.push(MarkAsk::AlbumPage),
        Own::ArtistWall => asks.push(MarkAsk::ArtistWall),
        Own::Folder(path) => asks.push(MarkAsk::Folder(path)),
    }
    asks.extend(rows.iter().map(|row| match row {
        Row::Song(track) => MarkAsk::Song(track),
        Row::Card(card) => MarkAsk::Card(card),
        Row::Folder(path) => MarkAsk::Folder(path),
    }));
    let effects = gui.app.keep_marks_ask(&page, &asks);
    gui.pend(effects);
}

/// The rows of a list a page asks marks of: the whole blocks that hold the
/// `visible` rows from `first` on (the App's
/// [`marks_block`](crate::tui::app::keep::marks_block)) — so a scroll asks
/// a block at a time, never a row at a time.
pub(super) fn near(first: usize, visible: usize, len: usize) -> std::ops::Range<usize> {
    crate::tui::app::keep::marks_block(first, visible, len)
}

/// The rows a list page asks: its songs, and — in Files — its folders.
pub(super) fn list_rows(rows: &[(usize, &Entry)], folders: bool) -> Vec<Row> {
    rows.iter()
        .filter_map(|(_, entry)| match entry {
            Entry::Track { track, .. } => Some(Row::Song(track.clone())),
            Entry::Dir { path, .. } if folders => Some(Row::Folder(path.clone())),
            _ => None,
        })
        .collect()
}

/// A list's rows in a hash, by what each one is.
pub(super) fn hash_rows(rows: &[(usize, &Entry)], hasher: &mut impl Hasher) {
    for (_, entry) in rows {
        match entry {
            Entry::Track { track, .. } => track.filepath.hash(hasher),
            Entry::Dir { path, .. } => path.hash(hasher),
            other => other.label().hash(hasher),
        }
    }
}

/// The marks the drawn rows wear in their lead (§5.3, §5.4; the user's
/// 2026-10-27 call): a song's — the recording, from any server — and, in
/// Files, a folder row's folder copies alone. Nothing on the user's own
/// server, nothing before the holder answered.
pub(super) fn row_marks(app: &App, rows: &[(usize, &Entry)], folders: bool) -> Vec<Option<JobMark>> {
    if app.session.peer.is_none() {
        return Vec::new();
    }
    rows.iter()
        .map(|(_, entry)| match entry {
            Entry::Track { track, .. } => app.keep_song_mark(track),
            Entry::Dir { path, .. } if folders => app.keep_folder_mark(path),
            _ => None,
        })
        .collect()
}

/// A row's mark in its lead's first cell — one BOLD glyph in its token, the
/// selection's colours under the hand — and its words under the pointer
/// (Discover's row mark, clause 113).
pub(super) fn draw_lead_mark(frame: &mut Frame, ui: &mut crate::kit::Surface<Act>, x: u16, y: u16, mark: JobMark, held: bool) {
    let style = if held { super::sel() } else { keep::mark_style(mark) };
    put(frame, x, y, keep::mark_glyph(mark), style.add_modifier(ratatui::style::Modifier::BOLD));
    ui.tip(Rect { x, y, width: 1, height: 1 }, keep::mark_word(mark));
}

// ── Tips (spec §6.9) ────────────────────────────────────────────────────────

/// The footer's cells at 100 columns (it is drawn from x 1).
const TIPS_CELLS: usize = 99;

/// A room's tips line with the keep segment, where `c` keeps the held row
/// or card and no header word is drawn: "c keep a copy" right after the
/// line's Enter segment; while the line outgrows its cells, segments drop
/// from its tail — the keep segment and every one before it stay.
pub(super) fn with_keep(line: &str) -> String {
    keep_segment(line, &t!("gui.discover.keep.key_keep"))
}

/// [`with_keep`] with the segment's words given.
fn keep_segment(line: &str, words: &str) -> String {
    let mut parts: Vec<String> = line.split(" · ").map(str::to_string).collect();
    let at = parts.iter().position(|part| part.starts_with("Enter")).map_or(parts.len().min(1), |at| at + 1);
    parts.insert(at, words.to_string());
    while parts.len() > at + 1 && width(&parts.join(" · ")) > TIPS_CELLS {
        parts.pop();
    }
    parts.join(" · ")
}

/// The room's tips line as the keys stand: with the keep segment where it
/// works on the held thing; and — `C` opening Copies in every browse room
/// (Q1) — "C copies" while a copy moves or one failed, where the line has
/// the cells, as the Discover room names it. Never over a line that is
/// taking text, which Search's box does in its own room alone.
pub(super) fn room_tips(gui: &mut Gui, line: &str) -> String {
    if gui.app.filtering || super::search::box_open(gui) {
        return line.to_string();
    }
    let mut line = if held_keeps(gui) { with_keep(line) } else { line.to_string() };
    if served(gui) && gui.app.keep_indicator().is_some() {
        let with = format!("{line} · {}", t!("gui.tips.discover_copies"));
        if width(&with) <= TIPS_CELLS {
            line = with;
        }
    }
    line
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::{Position, Rect};
    use serde_json::{Value, json};

    use super::super::{ALBUMS_NAV, ARTISTS_NAV, Act, DISCOVER_NAV, FILES_NAV, Gui, RECENT_NAV, SEARCH_NAV, Screen, render};
    use super::{Head, HeadPlan, Subject};
    #[cfg(feature = "window")]
    use super::{SpotTone, SpotWords, Style};
    use crate::api::types::{
        Album, AlbumCredit, JobLookup, JobMark, MoodFilter, Ping, PluginJob, PluginJobList, SearchResults, SearchTrack, Track, TrackMetadata,
    };
    use crate::config::Config;
    #[cfg(feature = "window")]
    use crate::kit::theme::th;
    use crate::tui::app::keep::{KeepChoice, KeepFocus, KeepWatch};
    use crate::tui::app::{App, Effect, Entry, Focus, KnownServer, Origin, Queued, Session, Tab};
    use crate::tui::worker::{ApiCmd, Event, LibraryData, LibraryNode};

    pub(crate) const HOST: &str = "http://host:3000";
    const B: i64 = 1;
    const C: i64 = 4;
    const LOCALES: [&str; 10] = ["en", "de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];

    fn english() -> std::sync::RwLockReadGuard<'static, ()> {
        let guard = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale("en");
        crate::kit::theme::pin_modern_terminal();
        guard
    }

    fn listing() -> Value {
        json!({
            "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["song", "album", "artist", "artist-missing", "folder"] }],
            "jobs": { "allowed": true, "maxFolderSongs": 1000 }
        })
    }

    fn destination() -> Value {
        json!({
            "destination": { "vpath": "copies", "base": "", "layout": "{{ALBUMARTIST}}/{{ALBUM}}", "source": "default" },
            "libraries": [{ "vpath": "copies" }], "defaultLayout": "{{ALBUMARTIST}}/{{ALBUM}}", "variables": ["ARTIST", "ALBUM"]
        })
    }

    fn book() -> Vec<KnownServer> {
        let server = |id: String, name: &str, peer: Option<(String, i64)>| KnownServer {
            id,
            name: name.into(),
            token: if peer.is_none() { Some("tok".into()) } else { None },
            username: None,
            self_signed: false,
            peer,
            pairing: None,
            dj: Default::default(),
        };
        vec![
            server(HOST.into(), HOST, None),
            server(crate::config::peer_identity(HOST, B), "Stage Peer B", Some((HOST.into(), B))),
            server(crate::config::peer_identity(HOST, C), "Stage Peer C", Some((HOST.into(), C))),
        ]
    }

    fn apply(gui: &mut Gui, event: Event) {
        let effects = gui.app.apply_event(event);
        gui.pend(effects);
    }

    /// The gate's asks out, answered open; the jobs list asked with them,
    /// answered with `jobs`.
    fn answer_gate(gui: &mut Gui, jobs: &[PluginJob]) {
        let asks: Vec<u64> = gui
            .pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::KeepGate { generation, .. }) => Some(*generation),
                _ => None,
            })
            .collect();
        gui.pending.retain(|e| !matches!(e, Effect::Api(ApiCmd::KeepGate { .. })));
        for generation in asks {
            apply(
                gui,
                Event::KeepGate {
                    generation,
                    plugins: Ok(Box::new(serde_json::from_value(listing()).unwrap())),
                    destination: Some(Ok(Box::new(serde_json::from_value(destination()).unwrap()))),
                },
            );
        }
        land_jobs(gui, jobs);
    }

    fn land_jobs(gui: &mut Gui, jobs: &[PluginJob]) {
        let asks: Vec<(u64, u64)> = gui
            .pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::Jobs { seq, generation, .. }) => Some((*seq, *generation)),
                _ => None,
            })
            .collect();
        gui.pending.retain(|e| !matches!(e, Effect::Api(ApiCmd::Jobs { .. })));
        for (seq, generation) in asks {
            apply(gui, Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: jobs.to_vec(), runner: None })) });
        }
    }

    /// A rec's keys, as the server builds them (enough for a test).
    fn keys_of(rec: &Value) -> Vec<(String, String)> {
        let text = |k: &str| rec.get(k).and_then(Value::as_str).unwrap_or("").trim().to_lowercase();
        let credit = rec.get("albumArtist").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).unwrap_or_else(|| text("artist"));
        vec![
            ("song".into(), format!("text:{}", text("title"))),
            ("album".into(), format!("album:{credit}|{}", text("album"))),
            ("artist".into(), format!("artist:{}", text("artist"))),
            ("artist-missing".into(), format!("artist-missing:{}", text("artist"))),
            ("folder".into(), format!("folder:{}", text("filepath"))),
        ]
    }

    /// The lookups out, answered with `jobs` by key; the recs they asked.
    pub(crate) fn land_lookups(gui: &mut Gui, jobs: &[PluginJob]) -> Vec<Value> {
        let asks: Vec<(u64, u64, Vec<Value>)> = gui
            .pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::JobsLookup { seq, generation, recs, .. }) => Some((*seq, *generation, recs.clone())),
                _ => None,
            })
            .collect();
        gui.pending.retain(|e| !matches!(e, Effect::Api(ApiCmd::JobsLookup { .. })));
        let mut asked = Vec::new();
        for (seq, generation, recs) in asks {
            let answer: Vec<JobLookup> = recs
                .iter()
                .map(|rec| {
                    let keys = keys_of(rec);
                    JobLookup {
                        key: Some(keys[0].1.clone()),
                        keys: keys.iter().map(|(s, k)| (s.clone(), json!(k))).collect(),
                        jobs: jobs.iter().filter(|j| keys.iter().any(|(_, k)| j.key.as_deref() == Some(k.as_str()))).cloned().collect(),
                    }
                })
                .collect();
            asked.extend(recs);
            apply(gui, Event::JobsLookup { seq, generation, answer: Ok(answer) });
        }
        asked
    }

    pub(crate) fn job(id: i64, key: &str, scope: Option<&str>, state: &str, peer: i64, result: Value) -> PluginJob {
        serde_json::from_value(json!({
            "id": id, "plugin": "federation-copy", "key": key, "state": state,
            "params": scope.map(|s| json!({ "scope": s })),
            "recommendation": { "artist": "Boukmanflow", "title": "Late Train Verse", "album": "Borrowed Tapes",
                "peer": { "id": peer, "name": if peer == B { "Stage Peer B" } else { "Stage Peer C" } } },
            "result": result,
        }))
        .unwrap()
    }

    /// The user's own server, its gate open, Stage Peer B and C in its book;
    /// the queue folded (the room 80 cells, x 17–96).
    pub(crate) fn own_gui() -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(Some(HOST.into()), None, None));
        gui.app.connected = true;
        gui.app.session.server = HOST.into();
        gui.app.session.server_id = HOST.into();
        gui.app.session.token = Some("tok".into());
        gui.app.capabilities.discovery_plugins = true;
        gui.app.capabilities.uploads = true;
        gui.app.servers = book();
        gui.queue_open = false;
        let asked = gui.app.keep_connected();
        gui.pend(asked);
        answer_gate(&mut gui, &[]);
        gui
    }

    /// Stage Peer B browsed: the move, its `Connected`, the gate asked again
    /// of the own server and answered.
    pub(crate) fn peer_gui() -> Gui {
        let mut gui = own_gui();
        let session = Session {
            server: HOST.into(),
            server_id: crate::config::peer_identity(HOST, B),
            token: Some("tok".into()),
            peer: Some((HOST.into(), B)),
            ..Default::default()
        };
        let moved = gui.app.adopt_server(session, None);
        gui.pend(moved);
        let ping = Ping { vpaths: vec!["peerlib".into()], ..Ping::default() };
        let id = crate::config::peer_identity(HOST, B);
        apply(&mut gui, Event::Connected { server: HOST.into(), id, username: None, token: None, ping: Box::new(ping) });
        answer_gate(&mut gui, &[]);
        gui.pending.clear();
        assert!(gui.app.keep_gate(), "the own server's gate, on its connected server");
        gui
    }

    pub(crate) fn song(file: &str, title: &str, credit: Option<&str>) -> Track {
        Track {
            filepath: format!("peerlib/Boukmanflow/Borrowed Tapes/{file}"),
            metadata: TrackMetadata {
                title: Some(title.into()),
                artist: Some("Boukmanflow".into()),
                album: Some("Borrowed Tapes".into()),
                album_artist: credit.map(str::to_string),
                year: Some(2019),
                duration: Some(8.0),
                ..Default::default()
            },
        }
    }

    pub(crate) fn tapes(credit: Option<&str>) -> Vec<Track> {
        vec![
            song("01 - Rooftop Cypher.mp3", "Rooftop Cypher", credit),
            song("02 - Late Train Verse.mp3", "Late Train Verse", credit),
            song("03 - Corner Store Loop.mp3", "Corner Store Loop", credit),
        ]
    }

    pub(crate) fn tapes_node(credit: AlbumCredit) -> LibraryNode {
        LibraryNode::Album { name: "Borrowed Tapes".into(), artist: None, album_artist: credit, year: Some(2019), compilation: false }
    }

    /// The Albums room on an album page, its songs landed.
    pub(crate) fn album_page(gui: &mut Gui, node: LibraryNode, tracks: Vec<Track>) {
        gui.active = ALBUMS_NAV;
        let asked = gui.app.open_library_node(node.clone(), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        apply(gui, Event::Library { generation, dest: Tab::Library, node, data: LibraryData::Tracks(tracks) });
    }

    pub(crate) fn card(name: Option<&str>, credit: Value, year: i32, compilation: bool) -> Album {
        serde_json::from_value(json!({ "name": name, "year": year, "album_artist": credit, "compilation": compilation,
            "artists": ["Boukmanflow"] }))
        .unwrap()
    }

    /// Boukmanflow's wall on Stage Peer B (spec §2): three of his, the
    /// compilation he appears on.
    pub(crate) fn bouk_wall() -> Vec<Album> {
        vec![
            card(Some("Borrowed Tapes"), json!("Boukmanflow"), 2019, false),
            card(Some("Harbour Lights"), json!("Boukmanflow"), 2021, false),
            card(Some("Second Shift"), json!("Boukmanflow"), 2023, false),
            card(Some("Night Market Sampler"), json!("Various Artists"), 2024, true),
        ]
    }

    /// The Artists room on an artist's wall, its listing landed.
    pub(crate) fn artist_wall(gui: &mut Gui, artist: &str, albums: Vec<Album>) {
        gui.active = ARTISTS_NAV;
        let asked = gui.app.open_library_node(LibraryNode::Artist(artist.into()), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        apply(gui, Event::Library { generation, dest: Tab::Library, node: LibraryNode::Artist(artist.into()), data: LibraryData::Albums(albums) });
    }

    /// The Files room at `path` on Stage Peer B, with these rows.
    pub(crate) fn files_at(gui: &mut Gui, path: &str, entries: Vec<Entry>) {
        gui.active = FILES_NAV;
        gui.app.tab = Tab::Files;
        gui.app.path = path.into();
        gui.app.files.set(entries);
    }

    pub(crate) fn dir(path: &str) -> Entry {
        Entry::Dir { label: path.rsplit('/').next().unwrap().into(), path: path.into() }
    }

    pub(crate) fn file_row(track: &Track) -> Entry {
        Entry::Track { label: track.filepath.rsplit('/').next().unwrap().into(), track: Box::new(track.clone()) }
    }

    pub(crate) fn bouk_folder(gui: &mut Gui) {
        let rows = vec![
            Entry::Parent,
            dir("peerlib/Boukmanflow/Borrowed Tapes"),
            dir("peerlib/Boukmanflow/Harbour Lights"),
            dir("peerlib/Boukmanflow/Second Shift"),
        ];
        files_at(gui, "peerlib/Boukmanflow", rows);
    }

    fn buffer(gui: &mut Gui, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn rows(buffer: &Buffer) -> Vec<String> {
        let area = *buffer.area();
        (0..area.height).map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect()
    }

    /// Row `y` as it reads: a wide glyph once, not with the cell it covers.
    fn text_of(buffer: &Buffer, y: u16) -> String {
        let mut out = String::new();
        let mut x = 0;
        while x < buffer.area().width {
            let symbol = buffer[(x, y)].symbol();
            out.push_str(symbol);
            x += crate::kit::width(symbol).max(1) as u16;
        }
        out
    }

    fn draw(gui: &mut Gui) -> Vec<String> {
        rows(&buffer(gui, 100, 30))
    }

    /// The cells x..x+n of row y.
    fn cells(rows: &[String], y: usize, x: usize, n: usize) -> String {
        rows[y].chars().skip(x).take(n).collect()
    }

    fn key(gui: &mut Gui, code: KeyCode) {
        super::super::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn focus(gui: &Gui) -> Option<KeepFocus> {
        gui.app.keep_view().map(|view| view.subject.focus)
    }

    // ── The header word (spec §4.1) ─────────────────────────────────────

    #[test]
    fn the_album_pages_word_stands_three_cells_after_its_name_and_credit_and_opens_album_focus() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        // M1, with the album's credit beside its name (the user's 2026-10-27
        // call) and its year after that (his 2026-12-15 one): "◂ Albums"
        // x 17–24, the name at 27, " — Boukmanflow", " · 2019", the word 3
        // cells after, the count ending one cell in, at x 95
        // (browser-top-bar clause 1).
        assert_eq!(cells(&shown, 2, 17, 8), "◂ Albums");
        assert_eq!(cells(&shown, 2, 27, 35), "Borrowed Tapes — Boukmanflow · 2019");
        assert_eq!(cells(&shown, 2, 62, 14), "   keep a copy");
        assert_eq!(cells(&shown, 2, 89, 7), "3 items");
        assert!(cells(&shown, 2, 76, 13).trim().is_empty(), "{}", shown[2]);
        // A click on its cells is `c` with the cursor stowed; the ACCENT at
        // rest.
        let buf = buffer(&mut gui, 100, 30);
        assert_eq!(buf[(65, 2)].fg, crate::kit::theme::th().accent);
        assert_eq!(gui.ui.hit(Position { x: 65, y: 2 }), Some(Act::KeepWord));
        assert_eq!(gui.ui.hit(Position { x: 75, y: 2 }), Some(Act::KeepWord));
        assert_eq!(gui.ui.hit(Position { x: 76, y: 2 }), None);
        gui.act(Act::KeepWord);
        assert_eq!(focus(&gui), Some(KeepFocus::Album));
        assert_eq!(gui.app.keep_view().unwrap().choice, KeepChoice::Album);
        // The window over the room leaves the line as it stood, the word
        // taking no press (the owner's 2026-12-21 answer).
        let line = shown[2].clone();
        let shown = draw(&mut gui);
        assert_eq!(shown[2], line, "the line as it stood");
        assert_ne!(gui.ui.hit(Position { x: 65, y: 2 }), Some(Act::KeepWord));
        assert!(shown.iter().any(|r| r.contains("╭─ Keep a copy ")), "the window, at the shell's level:\n{}", shown.join("\n"));
        // Its keys are the window's: Esc closes it, and the word answers.
        key(&mut gui, KeyCode::Esc);
        assert!(gui.app.keep.flow.is_none());
        assert!(draw(&mut gui)[2].contains("keep a copy"));
        assert_eq!(gui.ui.hit(Position { x: 65, y: 2 }), Some(Act::KeepWord));
    }

    #[test]
    fn the_album_pages_word_waits_for_a_known_credit_and_its_credit_shows_beside_the_name() {
        let _guard = english();
        // Resolving: the year alone beside the name, no word.
        let mut gui = peer_gui();
        let old = |title: &str| Track { metadata: TrackMetadata { album_artist: None, ..song(&format!("{title}.mp3"), title, None).metadata }, ..song(&format!("{title}.mp3"), title, None) };
        album_page(&mut gui, tapes_node(AlbumCredit::Unknown), vec![old("Rooftop Cypher"), old("Late Train Verse")]);
        assert!(gui.app.album_credit_resolving(), "step 3 asked of the peer");
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 32), "◂ Albums  Borrowed Tapes · 2019 ");
        assert!(!shown[2].contains('—') && !shown[2].contains("keep a copy"), "{}", shown[2]);
        // An opener that named an artist (one track's): nothing either while
        // the album's own credit is asked.
        let mut gui = peer_gui();
        let named = LibraryNode::Album { name: "Borrowed Tapes".into(), artist: Some("Boukmanflow".into()), album_artist: AlbumCredit::Unknown, year: Some(2019), compilation: false };
        album_page(&mut gui, named, vec![old("Rooftop Cypher"), old("Late Train Verse")]);
        assert!(gui.app.album_credit_resolving());
        let shown = draw(&mut gui);
        assert!(!shown[2].contains('—'), "{}", shown[2]);
        // Credits that disagree: the listing's artists joined ", ", no word.
        let mut gui = peer_gui();
        let split = LibraryNode::Album { name: "Split Series".into(), artist: None, album_artist: AlbumCredit::Disagree(vec!["ALM".into(), "Boukmanflow".into()]), year: Some(2022), compilation: false };
        album_page(&mut gui, split, tapes(None));
        let shown = draw(&mut gui);
        assert!(shown[2].contains("Split Series — ALM, Boukmanflow"), "{}", shown[2]);
        assert!(!shown[2].contains("keep a copy"));
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "`c` stowed is inert there");
        // The songs' own credit agrees (step 2): known at once — the word.
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Unknown), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        assert!(shown[2].contains("Borrowed Tapes — Boukmanflow · 2019   keep a copy"), "{}", shown[2]);
        // The singles bucket: no word.
        let mut gui = peer_gui();
        album_page(&mut gui, LibraryNode::album("", None), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        assert!(shown[2].contains("Singles") && !shown[2].contains("keep a copy"), "{}", shown[2]);
        // The user's own server: its credit, never a word.
        let mut gui = own_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        assert!(shown[2].contains("Borrowed Tapes — Boukmanflow") && !shown[2].contains("keep a copy"), "{}", shown[2]);
    }

    /// A held song hides the word, since `c` keeps that song then; the way
    /// out held is as good as stowed. The hand decides it alone: over the
    /// held song the sheet and the server menu show no word, and over the
    /// page with the cursor stowed both leave it standing. Guards a word
    /// that names a key which would keep something else, and one that comes
    /// back under a dialog though its row is still held.
    #[test]
    fn the_word_hides_while_a_row_is_held_but_not_on_the_way_out_nor_for_what_is_over_the_page() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        assert!(draw(&mut gui)[2].contains("keep a copy"));
        // The cursor up on the `..` row: the word stays.
        gui.app.library.state.select(Some(0));
        gui.albums.wall.tracks.held = true;
        assert!(draw(&mut gui)[2].contains("keep a copy"), "`..` held is stowed for `c`");
        key(&mut gui, KeyCode::Down);
        assert_eq!(gui.app.library.state.selected(), Some(1));
        assert!(!draw(&mut gui)[2].contains("keep a copy"), "a song held: `c` keeps it, so no word");
        // `c` on the held song: its song window.
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Song));
        assert_eq!(gui.app.keep_view().unwrap().subject.title.as_deref(), Some("Rooftop Cypher"));
        key(&mut gui, KeyCode::Esc);
        key(&mut gui, KeyCode::Esc);
        assert!(draw(&mut gui)[2].contains("keep a copy"), "stowed again");
        // A held song's sheet, then the server menu over the held song: the
        // word is as gone as the row had it.
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('m'));
        assert!(gui.actions.sheet.is_some());
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
        key(&mut gui, KeyCode::Esc);
        gui.act(Act::SrvMenu);
        assert!(gui.servers.drop_open && gui.albums.wall.tracks.held);
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
        gui.servers.drop_open = false;
        // The cursor stowed, the playing card's sheet and the server menu:
        // the word stands.
        key(&mut gui, KeyCode::Esc);
        assert!(!gui.albums.wall.tracks.held);
        gui.app.now_playing = Some(tapes(Some("Boukmanflow"))[0].clone());
        gui.act(Act::NowMore);
        assert!(gui.actions.sheet.is_some());
        assert!(draw(&mut gui)[2].contains("keep a copy"), "the sheet over a stowed page");
        gui.actions.sheet = None;
        gui.act(Act::SrvMenu);
        assert!(gui.servers.drop_open);
        // The menu hangs over the word's last cell.
        assert!(draw(&mut gui)[2].contains("keep a cop"), "the server menu over a stowed page");
    }

    /// The header line as it is drawn, each cell with its colours and its
    /// weight: the room's columns of row 2.
    fn line_cells(buf: &Buffer, room: Rect) -> Vec<(u16, ratatui::buffer::Cell)> {
        (room.x..room.right()).map(|x| (x, buf[(x, room.y)].clone())).collect()
    }

    /// What a test does to a player before it looks: goes to a page, opens
    /// a dialog.
    pub(crate) type Step = fn(&mut Gui);

    /// The one of [`over_a_page`] that needs the queue panel open: it hangs
    /// from the empty queue's own row.
    pub(crate) const RECENTLY_PLAYED: &str = "Recently played";

    /// Everything that can come up over a connected server's page, opened
    /// with the cursor stowed: a held row hides the word on its own and
    /// would prove nothing of the dialog.
    pub(crate) fn over_a_page() -> Vec<(&'static str, Step)> {
        use super::super::actions::SheetAction;
        use super::super::dj::{QuickAct, quick::QStop};
        fn sheet(gui: &mut Gui) {
            let mut mine = tapes(None)[2].clone();
            mine.filepath = "music/host.mp3".into();
            gui.app.now_playing = Some(mine);
            gui.act(Act::NowMore);
        }
        // The page's window, and whether it is choosing: on a copy that
        // ended through its `c choose again`, which an artist's window, of
        // one choice, has not.
        fn keep(gui: &mut Gui) -> bool {
            gui.act(Act::KeepWord);
            draw(gui);
            if gui.app.keep_view().is_some_and(|view| view.choose_again()) {
                key(gui, KeyCode::Char('c'));
                draw(gui);
            }
            let stage = gui.app.keep_view().expect("the page's window").stage;
            matches!(stage, crate::tui::app::keep::KeepStage::Choose { .. })
        }
        vec![
            ("the track sheet", sheet),
            ("its playlists", |gui| {
                sheet(gui);
                gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
                assert!(gui.actions.picker.is_some());
            }),
            ("Song Info", |gui| {
                sheet(gui);
                gui.act(Act::SheetVerb(SheetAction::Info));
                assert!(gui.actions.info);
            }),
            ("Keep a copy", |gui| {
                gui.act(Act::KeepWord);
                assert!(gui.app.keep.flow.is_some());
            }),
            ("Where copies land", |gui| {
                if !keep(gui) {
                    assert_eq!(gui.active, ARTISTS_NAV);
                    return;
                }
                if gui.active == FILES_NAV {
                    gui.app.keep_pick(KeepChoice::Folder(crate::tui::app::keep::FolderLanding::Tags));
                }
                super::keep::open_dest(gui);
                assert!(gui.discover.keep.dest.is_some());
            }),
            ("the Into a folder chooser", |gui| {
                // A folder's window alone has it: on the other pages this
                // is Keep a copy again.
                if keep(gui) && gui.active == FILES_NAV {
                    gui.app.keep_pick(KeepChoice::Folder(crate::tui::app::keep::FolderLanding::Into));
                    draw(gui);
                    key(gui, KeyCode::Char('d'));
                    assert!(gui.discover.keep.into.is_some());
                }
            }),
            ("Copies", |gui| {
                key(gui, KeyCode::Char('C'));
                assert!(gui.discover.copies.is_some());
            }),
            ("quick config", |gui| {
                gui.act(Act::DjQuick(QuickAct::Toggle));
                assert!(gui.dj.quick.is_some());
            }),
            ("the Seeds sheet", |gui| {
                gui.act(Act::DjQuick(QuickAct::Press(QStop::Seeds)));
                assert!(gui.dj.seeds.is_some());
            }),
            ("Smart filters", |gui| {
                // The DJ plays from the user's own server meanwhile: a
                // connected one takes no filters.
                gui.app.dj_server = Some(HOST.into());
                gui.app.dj_info = Some(crate::tui::worker::DjServerInfo {
                    version: Some("6.33.1".into()),
                    discovery: true,
                    discovery_ready: Some(true),
                    libraries: vec!["Music".into()],
                    mood_filters: true,
                    auto_dj: Some(1),
                });
                super::super::moods::open_for_dj(gui, false);
                assert!(super::super::moods::dj_open(gui));
            }),
            ("Auto DJ's question", |gui| gui.app.dj_chooser = Some(Default::default())),
            (RECENTLY_PLAYED, |gui| {
                gui.app.dj_server = Some(HOST.into());
                gui.app.dj_recent = Some((HOST.into(), Some(tapes(None))));
                gui.act(Act::DjRecentOpen);
            }),
            ("the server menu", |gui| {
                gui.act(Act::SrvMenu);
                assert!(gui.servers.drop_open);
            }),
            ("a server's form", |gui| {
                gui.act(Act::SrvAdd);
            }),
            ("the quit's gate", |gui| gui.device.quit_gate = true),
        ]
    }

    /// Whatever of [`over_a_page`] is up, put away.
    pub(crate) fn put_away(gui: &mut Gui) {
        gui.actions.sheet = None;
        super::super::discover::close_all(gui);
        gui.app.keep.flow = None;
        (gui.dj, gui.moods, gui.app.dj_chooser) = Default::default();
        (gui.servers.drop_open, gui.servers.form) = (false, None);
        gui.device.quit_gate = false;
        assert!(!gui.modal_open(), "put away");
    }

    /// Whatever comes up over a connected server's page leaves its header
    /// line as it stood, cell for cell with its colours, outside the
    /// dialog's own cells: the word, or the page's copy state in its place,
    /// at rest. Nothing of it lights under the pointer and nothing of it
    /// takes a press, and with the dialog gone it does both again (the
    /// owner's 2026-12-21 answer; the YouTube door's rule). Guards the word
    /// that vanished as a dialog opened and the state with it, a line laid
    /// out anew without its spot, and a dead word that still lit or opened
    /// a second window.
    #[test]
    fn the_word_and_the_state_stand_at_rest_under_every_dialog_and_popup() {
        let _guard = english();
        let kept = |key: &str, scope: &str| {
            let counts = json!({ "scope": scope, "counts": { "total": 3, "copied": 3, "skipped": 0, "failed": 0 }, "stopped": null });
            job(60, key, Some(scope), "done", B, counts)
        };
        let pages: [(&str, Step, PluginJob); 3] = [
            ("a Files folder", bouk_folder, kept("folder:peerlib/boukmanflow", "folder")),
            (
                "an album page",
                |gui| album_page(gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow"))),
                kept("album:boukmanflow|borrowed tapes", "album"),
            ),
            ("an artist's wall", |gui| artist_wall(gui, "Boukmanflow", bouk_wall()), kept("artist:boukmanflow", "artist")),
        ];
        let (mut seen, mut faults) = (std::collections::BTreeMap::new(), Vec::new());
        for (page, arrive, copy) in &pages {
            for (queue, copied) in [(false, false), (true, false), (false, true), (true, true)] {
                for (what, up) in over_a_page().into_iter().filter(|(what, _)| queue || *what != RECENTLY_PLAYED) {
                    let at = format!("{what} over {page}, queue {queue}, copied {copied}");
                    let mut gui = peer_gui();
                    gui.queue_open = queue;
                    arrive(&mut gui);
                    draw(&mut gui);
                    land_lookups(&mut gui, if copied { std::slice::from_ref(copy) } else { &[] });
                    let rest = buffer(&mut gui, 100, 30);
                    let room = gui.room_rect();
                    let stood = line_cells(&rest, room);
                    let says = if copied { "✓ kept" } else { "keep a copy" };
                    let line: String = stood.iter().map(|(_, cell)| cell.symbol()).collect();
                    let from = line.chars().collect::<Vec<_>>().windows(says.chars().count()).position(|w| w.iter().collect::<String>() == says);
                    let from = room.x + from.unwrap_or_else(|| panic!("{at}: {says:?} in {line:?}")) as u16;
                    let spot = from..from + super::cells(says);
                    // With nothing up it lights and takes the press.
                    gui.ui.pointer = Some(Position { x: from + 1, y: room.y });
                    let lit = line_cells(&buffer(&mut gui, 100, 30), room);
                    assert_ne!(lit, stood, "{at}: lit with nothing up");
                    assert_eq!(gui.ui.hit(Position { x: from + 1, y: room.y }), Some(Act::KeepWord), "{at}");

                    gui.ui.pointer = None;
                    up(&mut gui);
                    gui.ui.pointer = Some(Position { x: from + 1, y: room.y });
                    draw(&mut gui);
                    let now = buffer(&mut gui, 100, 30);
                    assert!(gui.modal_open() || gui.servers.drop_open, "{at}: it is up");
                    let over = gui.ui.overlays_since(crate::kit::Mark::default()).to_vec();
                    let covered = |x: u16| over.iter().any(|rect| rect.contains(Position { x, y: room.y }));
                    let moved = stood.iter().zip(line_cells(&now, room)).find(|((x, was), (_, is))| !covered(*x) && was != is);
                    if let Some(((x, was), (_, is))) = moved {
                        let style = |cell: &ratatui::buffer::Cell| (cell.symbol().to_string(), cell.fg, cell.bg, cell.modifier);
                        faults.push(format!("{at}: x {x} was {:?}, is {:?}: {}", style(was), style(&is), text_of(&now, room.y)));
                    }
                    if spot.clone().any(|x| !covered(x) && gui.ui.hit(Position { x, y: room.y }) == Some(Act::KeepWord)) {
                        faults.push(format!("{at}: takes a press"));
                    }
                    if spot.clone().all(|x| !covered(x)) {
                        *seen.entry(what).or_insert(0) += 1;
                    }
                }
            }
        }
        assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
        // The walk saw the spot itself, not only what lay over it.
        for (what, _) in over_a_page() {
            assert!(seen.contains_key(what), "{what} covered the spot every time: {seen:?}");
        }
    }

    /// The dialog gone, the spot is what it was before it: a button again.
    /// A gate that closed while Keep a copy stood leaves the word for the
    /// visit, at rest under the window and answering once it is shut; a
    /// state whose gate was closed from the visit's start is plain text
    /// before, under and after. Guards a word that a dialog used up, and
    /// one planned as gone because it was dead for a moment.
    #[test]
    fn a_dialog_takes_the_words_press_for_as_long_as_it_stands_and_no_longer() {
        let _guard = english();
        for (what, up) in over_a_page() {
            let mut gui = peer_gui();
            gui.queue_open = what == RECENTLY_PLAYED;
            bouk_folder(&mut gui);
            let line = draw(&mut gui)[2].clone();
            let word = Position { x: super::cells(line.split("keep a copy").next().unwrap()) + 1, y: 2 };
            assert_eq!(gui.ui.hit(word), Some(Act::KeepWord), "{what}: {line}");
            up(&mut gui);
            gui.app.keep.gate.view.as_mut().unwrap().destination = None;
            draw(&mut gui);
            assert!(gui.modal_open() || gui.servers.drop_open, "{what}: it is up");
            assert_ne!(gui.ui.hit(word), Some(Act::KeepWord), "{what}");
            put_away(&mut gui);
            assert_eq!(cells(&draw(&mut gui), 2, 0, 64), cells(&[line], 0, 0, 64), "{what}: the word stayed for the visit");
            assert_eq!(gui.ui.hit(word), Some(Act::KeepWord), "{what}: a button again");
        }
        // The gate closed before the visit: the state as plain text.
        let word = Position { x: 62, y: 2 };
        let mut gui = peer_gui();
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        bouk_folder(&mut gui);
        draw(&mut gui);
        let running = job(61, "folder:peerlib/boukmanflow", Some("folder"), "running", B, Value::Null);
        land_lookups(&mut gui, &[running]);
        let line = draw(&mut gui)[2].clone();
        assert!(line.contains("read-only   copying…"), "{line}");
        assert_eq!(gui.ui.hit(word), None);
        gui.device.quit_gate = true;
        assert_eq!(draw(&mut gui)[2], line);
        assert_eq!(gui.ui.hit(word), None);

        // The gate opens under the sheet, the page come to before its
        // answer: the word comes up at rest. Closed again under it, it has
        // stood this visit: it stays, and the sheet gone it answers.
        let mut gui = peer_gui();
        let open = |gui: &mut Gui, on: bool| gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = on;
        open(&mut gui, false);
        bouk_folder(&mut gui);
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
        gui.app.now_playing = Some(tapes(None)[0].clone());
        gui.act(Act::NowMore);
        for on in [true, false] {
            open(&mut gui, on);
            assert!(draw(&mut gui)[2].contains("read-only   keep a copy"), "the gate open: {on}");
            assert_ne!(gui.ui.hit(word), Some(Act::KeepWord), "the gate open: {on}");
        }
        gui.actions.sheet = None;
        assert!(draw(&mut gui)[2].contains("keep a copy"));
        assert_eq!(gui.ui.hit(word), Some(Act::KeepWord));

        // A copy's state lands under the page's own window: said at once, and
        // a button once the window is shut.
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        draw(&mut gui);
        gui.act(Act::KeepWord);
        draw(&mut gui);
        land_lookups(&mut gui, &[job(61, "folder:peerlib/boukmanflow", Some("folder"), "running", B, Value::Null)]);
        let line = draw(&mut gui)[2].clone();
        assert!(gui.app.keep.flow.is_some() && line.contains("read-only   copying…"), "{line}");
        assert_ne!(gui.ui.hit(word), Some(Act::KeepWord));
        key(&mut gui, KeyCode::Esc);
        assert!(gui.app.keep.flow.is_none());
        assert_eq!(draw(&mut gui)[2], line);
        assert_eq!(gui.ui.hit(word), Some(Act::KeepWord));
    }

    /// A popup whose left border falls on the second cell of a wide glyph of
    /// the header line, and the terminal draws the glyph and never the
    /// border: the server menu lost a piece of its side to the word, which
    /// used to be gone while the menu was open. The menu's own side is walked
    /// over the line by a server's name one letter longer each time; the
    /// line is walked under what does not move, by the page's.
    #[test]
    fn a_popups_side_is_whole_over_the_wide_words_of_the_header_line() {
        let Some(code) = crate::setup::tests::in_own_process(&["ja", "zh"]) else { return };
        let (mut faults, mut met) = (Vec::new(), std::collections::BTreeSet::new());
        for (what, up) in over_a_page() {
            let menu = what == "the server menu";
            for pad in 0..if menu { 44 } else { 12 } {
                let mut gui = peer_gui();
                gui.queue_open = true;
                let path = format!("peerlib/Boukmanflow{}", "o".repeat(if menu { 0 } else { pad }));
                files_at(&mut gui, &path, vec![Entry::Parent, dir(&format!("{path}/Borrowed Tapes"))]);
                let url = format!("http://{}:3000", "h".repeat(pad + 1));
                gui.config.servers.push(crate::config::ServerEntry { url, ..Default::default() });
                let rest = buffer(&mut gui, 100, 30);
                let y = gui.room_rect().y;
                up(&mut gui);
                draw(&mut gui);
                let now = buffer(&mut gui, 100, 30);
                for rect in gui.ui.windows_since(crate::kit::Mark::default()) {
                    if !(rect.top()..rect.bottom()).contains(&y) || rect.x == 0 {
                        continue;
                    }
                    let wide = |buf: &Buffer| crate::kit::width(buf[(rect.x - 1, y)].symbol()) > 1;
                    if wide(&rest) {
                        met.insert(what);
                    }
                    if wide(&now) {
                        faults.push(format!("{code}: {what}, {pad} letters more: {}", text_of(&now, y)));
                    }
                }
            }
        }
        assert!(met.contains("the server menu"), "{code}: the walk met none of it: {met:?}");
        assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
    }

    #[test]
    fn the_artists_wall_wears_its_word_after_its_count_while_the_artist_has_albums_of_theirs() {
        let _guard = english();
        let mut gui = peer_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        let shown = draw(&mut gui);
        // M3: "◂ Artists ▸ Boukmanflow  4 albums" x 17–49, the word x 53–65,
        // the pager x 89–95.
        assert_eq!(cells(&shown, 2, 17, 33), "◂ Artists ▸ Boukmanflow  4 albums");
        assert_eq!(cells(&shown, 2, 50, 14), "   keep a copy");
        assert_eq!(cells(&shown, 2, 89, 7), "◂ 1/1 ▸");
        assert_eq!(gui.ui.hit(Position { x: 53, y: 2 }), Some(Act::KeepWord));
        // Stowed `c`: artist focus.
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Artist));
        key(&mut gui, KeyCode::Esc);
        // A held card: `c` keeps that album, the word gone.
        key(&mut gui, KeyCode::Down);
        let shown = draw(&mut gui);
        assert!(!shown[2].contains("keep a copy"), "{}", shown[2]);
        key(&mut gui, KeyCode::Char('c'));
        let view = gui.app.keep_view().expect("album focus");
        assert_eq!((view.subject.focus, view.subject.album.as_deref()), (KeepFocus::Album, Some("Borrowed Tapes")));
        key(&mut gui, KeyCode::Esc);
        // Various Artists, and an artist with none of theirs: no word.
        for (artist, wall) in [
            ("Various Artists", vec![card(Some("Night Market Sampler"), json!("Various Artists"), 2024, true)]),
            ("Lantern Choir", vec![card(Some("Night Market Sampler"), json!("Various Artists"), 2024, true)]),
        ] {
            let mut gui = peer_gui();
            artist_wall(&mut gui, artist, wall);
            let shown = draw(&mut gui);
            assert!(shown[2].contains(artist) && !shown[2].contains("keep a copy"), "{artist}: {}", shown[2]);
            key(&mut gui, KeyCode::Char('c'));
            assert!(gui.app.keep.flow.is_none(), "{artist}: `c` inert");
        }
        // An older peer's listing names no credits: no word.
        let mut gui = peer_gui();
        let old: Vec<Album> = vec![serde_json::from_value(json!({ "name": "Borrowed Tapes", "year": 2019 })).unwrap()];
        artist_wall(&mut gui, "Boukmanflow", old);
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
    }

    #[test]
    fn a_files_folder_below_the_library_wears_the_word_after_its_crumb_and_read_only_alone() {
        let _guard = english();
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        let shown = draw(&mut gui);
        // M4: "◂ Files ▸ peerlib/Boukmanflow · read-only" x 17–57, the word
        // x 61–73, the count right; the clause about playlists is gone.
        assert_eq!(cells(&shown, 2, 17, 41), "◂ Files ▸ peerlib/Boukmanflow · read-only");
        assert_eq!(cells(&shown, 2, 58, 14), "   keep a copy");
        assert_eq!(cells(&shown, 2, 89, 7), "3 items");
        assert!(!shown.join("\n").contains("playlists and ratings"));
        // Stowed, or on `..`: the open folder.
        gui.app.files.state.select(Some(0));
        gui.files_view.held = true;
        assert!(draw(&mut gui)[2].contains("keep a copy"));
        key(&mut gui, KeyCode::Char('c'));
        let view = gui.app.keep_view().expect("folder focus");
        assert_eq!((view.subject.focus, view.subject.folder.as_ref().map(|f| f.path.as_str())), (KeepFocus::Folder, Some("peerlib/Boukmanflow")));
        assert_eq!(view.choice, KeepChoice::Folder(crate::tui::app::keep::FolderLanding::Mirror));
        key(&mut gui, KeyCode::Esc);
        // A held folder row: that folder, the word gone.
        key(&mut gui, KeyCode::Down);
        assert_eq!(gui.app.files.state.selected(), Some(1));
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
        key(&mut gui, KeyCode::Char('c'));
        let view = gui.app.keep_view().expect("folder focus");
        assert_eq!(view.subject.folder.as_ref().map(|f| f.name.as_str()), Some("Borrowed Tapes"));
        key(&mut gui, KeyCode::Esc);
        // The library's top: no word, `c` stowed inert; its folder rows keep.
        // The peer serves one library, so its top is the browse root: no
        // back there (Q-S2-1).
        let mut gui = peer_gui();
        files_at(&mut gui, "peerlib", vec![dir("peerlib/Boukmanflow"), dir("peerlib/Color Out")]);
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 27), "Files ▸ peerlib · read-only", "{}", shown[2]);
        assert!(!shown[2].contains("keep a copy"), "{}", shown[2]);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none());
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Folder));
        key(&mut gui, KeyCode::Esc);
        // `/` of a multi-library peer: library rows keep nothing.
        let mut gui = peer_gui();
        files_at(&mut gui, "", vec![dir("peerlib"), dir("other")]);
        let shown = draw(&mut gui);
        assert!(shown[2].contains("Files · read-only") && !shown[2].contains("keep a copy"), "{}", shown[2]);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "a library row at `/`: inert");
    }

    #[test]
    fn the_artists_genres_and_recent_headings_say_read_only_alone_and_keep_off_the_queue() {
        let _guard = english();
        let mut gui = peer_gui();
        gui.queue_open = true;
        gui.active = ARTISTS_NAV;
        let asked = gui.app.open_library_node(LibraryNode::Artists(MoodFilter::NONE), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node: LibraryNode::Artists(MoodFilter::NONE), data: LibraryData::Artists(vec!["ALM".into(), "Boukmanflow".into()]) });
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 19), "Artists · read-only");
        assert!(cells(&shown, 2, 56, 10).starts_with("2 items   "), "the count right-aligned, short of the panel: {}", shown[2]);
    }

    // ── The give-way (spec §4.1.4) ──────────────────────────────────────

    fn head<'a>(width: u16, subject: Subject<'a>, credit: Option<&'a str>, spot: u16) -> Head<'a> {
        Head { width, lead: (10, 3), subject, credit, year: 0, tail: 12, count: 7, inline: false, pager: 0, spot }
    }

    #[test]
    fn the_line_gives_way_read_only_then_the_count_then_the_way_back_then_the_subject_then_the_word() {
        let plan = |h: &Head| super::fit(h);
        let full = HeadPlan { tail: true, count: true, year: false, short: false, subject: "Borrowed Tapes".into(), credit: None, spot: true };
        assert_eq!(plan(&head(80, Subject::Title("Borrowed Tapes"), None, 13)), full);
        // 10 + 14 + 12 + 3 + 13 + (7 + 2) = 61: one cell short drops read-only first.
        assert_eq!(plan(&head(60, Subject::Title("Borrowed Tapes"), None, 13)), HeadPlan { tail: false, ..full.clone() });
        assert_eq!(plan(&head(48, Subject::Title("Borrowed Tapes"), None, 13)), HeadPlan { tail: false, count: false, ..full.clone() });
        assert_eq!(plan(&head(39, Subject::Title("Borrowed Tapes"), None, 13)), HeadPlan { tail: false, count: false, short: true, ..full.clone() });
        // The subject clips to its floor of 12, then the word goes and the
        // subject takes the room it frees.
        let clipped = plan(&head(31, Subject::Title("Borrowed Tapes"), None, 13));
        assert_eq!((clipped.subject.as_str(), clipped.spot), ("Borrowed Ta…", true));
        let gone = plan(&head(27, Subject::Title("Borrowed Tapes"), None, 13));
        assert_eq!((gone.subject.as_str(), gone.spot), ("Borrowed Tapes", false));
        // The credit gives way before the name, clipped to the floor first.
        let both = plan(&head(80, Subject::Title("Borrowed Tapes"), Some("Boukmanflow"), 13));
        assert_eq!(both.credit.as_deref(), Some(" — Boukmanflow"));
        let short = plan(&head(48, Subject::Title("Borrowed Tapes"), Some("The Boukmanflow Collective"), 13));
        assert_eq!((short.subject.as_str(), short.credit.as_deref(), short.spot), ("Borrowed Tapes", Some(" — The Boukman…"), true));
        let dropped = plan(&head(40, Subject::Title("Borrowed Tapes"), Some("Boukmanflow"), 13));
        assert_eq!((dropped.subject.as_str(), dropped.credit, dropped.spot), ("Borrowed Tapes", None, true));
        // A path goes by whole leading segments, the folder's name whole.
        let path = "peerlib/Boukmanflow/Borrowed Tapes";
        assert_eq!(plan(&Head { lead: (10, 2), ..head(47, Subject::Path(path), None, 13) }).subject, "…/Boukmanflow/Borrowed Tapes");
        assert_eq!(plan(&Head { lead: (10, 2), ..head(37, Subject::Path(path), None, 13) }).subject, "…/Borrowed Tapes");
        assert_eq!(plan(&Head { lead: (10, 2), ..head(31, Subject::Path(path), None, 13) }).subject, "…/Borrowed T…");
        assert_eq!(plan(&Head { lead: (10, 2), ..head(30, Subject::Path(path), None, 13) }).subject, "…/Borrowed…", "no space before the mark");
        // The pager never gives way, and keeps its 2 free cells.
        let wall = Head { width: 47, lead: (12, 3), subject: Subject::Title("Boukmanflow"), credit: None, year: 0, tail: 0, count: 8, inline: true, pager: 8, spot: 13 };
        let p = plan(&wall);
        assert_eq!((p.count, p.short, p.spot), (false, true, true));
        assert!(super::used(&wall, &p) <= 47);
    }

    /// The five §4.1.4 lines, English, drawn: the album page from the wall
    /// and from the artist, the artist's wall, Files at a folder and one
    /// deeper — each line's text, its cells, and what must stand whole.
    fn five_lines(queue: bool) -> Vec<(String, String, String, Vec<String>)> {
        let mut out = Vec::new();
        let mut push = |what: &str, gui: &mut Gui, whole: &[&str]| {
            gui.queue_open = queue;
            let buf = buffer(gui, 100, 30);
            let mut must: Vec<String> = whole.iter().map(|w| w.to_string()).collect();
            must.push("keep a copy".into());
            out.push((what.to_string(), text_of(&buf, 2), rows(&buf)[2].clone(), must));
        };
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        push("album page", &mut gui, &["Borrowed Tapes"]);
        let mut gui = peer_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        let opened = gui.app.open_library_node(LibraryNode::album_of(&bouk_wall()[0]).unwrap(), false);
        gui.pend(opened);
        let generation = gui.app.session_gen();
        let node = gui.app.library_stack.here().clone();
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node, data: LibraryData::Tracks(tapes(Some("Boukmanflow"))) });
        push("album page from the artist", &mut gui, &["◂ Boukmanflow", "Borrowed Tapes"]);
        let mut gui = peer_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        push("artist's wall", &mut gui, &["Boukmanflow"]);
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        push("Files", &mut gui, &["peerlib/Boukmanflow"]);
        let mut gui = peer_gui();
        files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tapes(None)[0]), file_row(&tapes(None)[1]), file_row(&tapes(None)[2])]);
        push("Files deeper", &mut gui, &["…/Boukmanflow/Borrowed Tapes"]);
        out
    }

    #[test]
    fn the_five_lines_drawn_keep_their_titles_and_words_and_stay_inside_the_room() {
        let _guard = english();
        for (queue, right) in [(true, 64), (false, 97)] {
            for (what, line, cells, must) in five_lines(queue) {
                for whole in &must {
                    // At 80 cells the deeper path stands whole.
                    let whole = if queue { whole.clone() } else { whole.replace('…', "peerlib") };
                    assert!(line.contains(whole.as_str()), "{what} at {}: {whole:?} whole in {line:?}", right - 17);
                }
                let past: String = cells.chars().skip(right).take(if queue { 2 } else { 3 }).collect();
                assert!(past.trim().is_empty(), "{what}: nothing past the room's right: {line:?}");
            }
        }
    }

    /// The room's cells of the header line (row 2).
    fn room_line(gui: &mut Gui) -> String {
        let width = if gui.queue_open { 47 } else { 80 };
        cells(&draw(gui), 2, 17, width)
    }

    #[test]
    fn the_header_line_stands_as_planned_while_its_word_hides() {
        let _guard = english();
        let blank = |line: &str| line.replace("keep a copy", &" ".repeat(11));
        for queue in [true, false] {
            // The album page: a row held, its track sheet over it — the word
            // goes, nothing else moves (spec §3.2).
            let mut gui = peer_gui();
            gui.queue_open = queue;
            album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
            let stowed = room_line(&mut gui);
            assert!(stowed.contains("keep a copy"), "{stowed}");
            key(&mut gui, KeyCode::Down);
            key(&mut gui, KeyCode::Down);
            assert_eq!(room_line(&mut gui), blank(&stowed), "a row held, queue {queue}");
            key(&mut gui, KeyCode::Char('m'));
            assert!(gui.actions.sheet.is_some());
            assert_eq!(room_line(&mut gui), blank(&stowed), "the held row's sheet over it");
            key(&mut gui, KeyCode::Esc);
            key(&mut gui, KeyCode::Esc);
            assert_eq!(room_line(&mut gui), stowed, "stowed again");
            // The dropdown hangs over the line's right: its left as it stood,
            // the word too (the owner's 2026-12-21 answer).
            gui.act(Act::SrvMenu);
            let left = |line: &str| line.chars().take(40).collect::<String>();
            assert_eq!(left(&room_line(&mut gui)), left(&stowed), "the dropdown over it");
            // The artist's wall: a card held.
            let mut gui = peer_gui();
            gui.queue_open = queue;
            artist_wall(&mut gui, "Boukmanflow", bouk_wall());
            let stowed = room_line(&mut gui);
            key(&mut gui, KeyCode::Down);
            assert_eq!(room_line(&mut gui), blank(&stowed), "a card held, queue {queue}");
            // Files one folder deeper: a file row held keeps the plan —
            // " · read-only" no more back than it stood (the spec's
            // fragment) — and the window over it too.
            let mut gui = peer_gui();
            gui.queue_open = queue;
            files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tapes(None)[0]), file_row(&tapes(None)[1])]);
            let stowed = room_line(&mut gui);
            key(&mut gui, KeyCode::Down);
            key(&mut gui, KeyCode::Down);
            assert_eq!(room_line(&mut gui), blank(&stowed), "a file row held, queue {queue}");
            assert_eq!(room_line(&mut gui).contains("read-only"), stowed.contains("read-only"), "queue {queue}");
            key(&mut gui, KeyCode::Char('c'));
            assert!(gui.app.keep.flow.is_some());
            assert_eq!(room_line(&mut gui), blank(&stowed), "the held row's window over it");
        }
        // The 80-cell line, a row held: the word's cells blank, " · read-only"
        // whole before them.
        let mut gui = peer_gui();
        files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tapes(None)[0]), file_row(&tapes(None)[1]), file_row(&tapes(None)[2])]);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Down);
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 80), "◂ Files ▸ peerlib/Boukmanflow/Borrowed Tapes · read-only                3 items ");
    }

    #[test]
    fn the_word_is_not_drawn_where_c_does_not_reach_the_page() {
        let _guard = english();
        let mut gui = peer_gui();
        gui.queue_open = true;
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let stowed = room_line(&mut gui);
        let word = stowed.find("keep a copy").expect("the word");
        // The queue panel holds the keys: `c` is the queue's (inert), so no
        // word — its cells kept.
        gui.app.queue.push(Queued { origin: Origin { server: HOST.into(), peer: Some(B) }, dj: None, track: tapes(Some("Boukmanflow"))[0].clone() });
        gui.app.focus = Focus::Queue;
        let line = room_line(&mut gui);
        assert_eq!(line, stowed.replace("keep a copy", &" ".repeat(11)));
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none());
        // The keys back in the room: the word in the same cells.
        gui.app.focus = Focus::Browser;
        assert_eq!(room_line(&mut gui).find("keep a copy"), Some(word));
        // The filter taking text: `c` is a letter of it — no word.
        gui.app.filtering = true;
        assert!(!room_line(&mut gui).contains("keep a copy"));
        gui.app.filtering = false;
        // The state of the page's own copy names no key: it stands, a button,
        // wherever the keys are and whatever row is held.
        land_lookups(&mut gui, &[job(62, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, Value::Null)]);
        let copying = room_line(&mut gui);
        let at = copying.split("copying…").next().map(super::cells).unwrap();
        assert!(copying.contains("copying…"), "{copying}");
        let elsewhere: [(&str, Step); 3] = [
            ("the queue's keys", |gui| gui.app.focus = Focus::Queue),
            ("the filter", |gui| gui.app.filtering = true),
            ("a song held", |gui| {
                gui.app.library.state.select(Some(1));
                gui.albums.wall.tracks.held = true;
            }),
        ];
        for (what, go) in elsewhere {
            (gui.app.focus, gui.app.filtering) = (Focus::Browser, false);
            go(&mut gui);
            assert_eq!(room_line(&mut gui), copying, "{what}");
            assert_eq!(gui.ui.hit(Position { x: 17 + at + 1, y: 2 }), Some(Act::KeepWord), "{what}");
        }
    }

    #[test]
    fn the_word_stays_for_the_visit_and_a_press_after_its_gate_closed_says_why() {
        let _guard = english();
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        assert!(draw(&mut gui)[2].contains("keep a copy"));
        // The gate closes mid-visit (Save in Where copies land, a re-ask
        // after a refusal): the word stays, live, until the next visit.
        gui.app.keep.gate.view.as_mut().unwrap().destination = None;
        assert!(!gui.app.keep_gate());
        let shown = draw(&mut gui);
        assert!(shown[2].contains("keep a copy"), "{}", shown[2]);
        assert_eq!(gui.ui.hit(Position { x: 62, y: 2 }), Some(Act::KeepWord));
        gui.act(Act::KeepWord);
        let view = gui.app.keep_view().expect("its window");
        assert_eq!(view.stage, crate::tui::app::keep::KeepStage::Off(crate::tui::app::keep::OffWhy::Uploads));
        let window = draw(&mut gui).join("\n");
        assert!(window.contains("[ Close ]") && !window.contains("As on Stage Peer B"), "its one plain line: {window}");
        key(&mut gui, KeyCode::Esc);
        // Another page is another visit: no word there, `c` inert.
        files_at(&mut gui, "peerlib/Color Out", vec![Entry::Parent, dir("peerlib/Color Out/Peer Sessions")]);
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none());
        // And back on the first: a new visit, the gate's word now.
        bouk_folder(&mut gui);
        assert!(!draw(&mut gui)[2].contains("keep a copy"));
    }

    #[test]
    fn in_every_locale_at_47_and_80_cells_no_title_clips_and_no_word_goes() {
        // Each locale's words asked for by name: the process's locale — and
        // every test reading English — is left alone.
        crate::kit::theme::pin_modern_terminal();
        for code in LOCALES {
            let t = |key: &str| super::t!(key, locale = code).to_string();
            let album = |head: &Head, named: bool| super::fit_album(head, named);
            let spot = super::cells(&t("gui.discover.keep.keep_word"));
            let albums = format!("◂ {}", t("gui.nav.albums"));
            let artists = format!("◂ {}", t("gui.nav.artists"));
            let items = crate::gui::discover::plural_in("gui.files.items", 3, code);
            let count = crate::gui::discover::plural_in("gui.alb.count", 4, code);
            let files = t("gui.nav.files");
            let prefix = format!("{files} ▸ ");
            let tail = format!(" · {}", t("gui.srv.read_only"));
            assert!(!tail.contains('—'), "{code}: read-only alone: {tail}");
            let deep = "peerlib/Boukmanflow/Borrowed Tapes";
            for width in [47, 80] {
                let lines = [
                    ("album page", Head::album_page(width, &albums, "Borrowed Tapes", Some("Boukmanflow"), " · 2019", &items, spot), "Borrowed Tapes"),
                    ("from the artist", Head::album_page(width, "◂ Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"), " · 2019", &items, spot), "Borrowed Tapes"),
                    ("artist's wall", Head::artist_wall(width, &artists, "▸ ", "Boukmanflow", Some(&count), 8, spot), "Boukmanflow"),
                    ("Files", Head::crumb(width, true, &prefix, "peerlib/Boukmanflow", &files, &tail, Some(items.as_str()), spot), "peerlib/Boukmanflow"),
                    ("Files deeper", Head::crumb(width, true, &prefix, deep, &files, &tail, Some(items.as_str()), spot), "/Borrowed Tapes"),
                ];
                for (what, head, whole) in lines {
                    let plan = if what == "from the artist" { album(&head, true) } else { super::fit(&head) };
                    let at = format!("{code} {what} at {width}: {plan:?}");
                    assert!(plan.spot, "no word goes: {at}");
                    // A credit that went whole gives the way back back (each
                    // step only as far as needed).
                    if what == "album page" && plan.credit.is_none() {
                        assert!(!plan.short, "the way back whole without the credit: {at}");
                    }
                    assert!(plan.subject == whole || plan.subject.ends_with(whole), "no title clipped: {at}");
                    assert!(super::used(&head, &plan) <= width, "within the room: {at}");
                    if width == 80 {
                        // At 80 only " · read-only" gives way — on Files —
                        // and Spanish's deepest path drops its count too.
                        assert!(!plan.short && plan.subject.ends_with(whole), "{at}");
                        assert!(plan.count || (what == "Files deeper" && code == "es"), "{at}");
                        assert_eq!(plan.year, head.year > 0, "an album's year stands: {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_credit_that_goes_gives_the_way_back_and_the_count_back() {
        // RecStates ROW 2 · DEUTSCH: at 47 cells the credit does not fit
        // even clipped, so it goes — and "◂ Alben" stands whole, with the
        // year, all 47 cells taken.
        crate::kit::theme::pin_modern_terminal();
        let t = |key: &str| super::t!(key, locale = "de").to_string();
        let back = format!("◂ {}", t("gui.nav.albums"));
        let word = t("gui.discover.keep.keep_word");
        let items = crate::gui::discover::plural_in("gui.files.items", 3, "de");
        let head = Head::album_page(47, &back, "Borrowed Tapes", Some("Boukmanflow"), " · 2019", &items, super::cells(&word));
        let plan = super::fit(&head);
        assert_eq!((plan.short, plan.count, plan.year, plan.credit.as_deref(), plan.spot), (false, false, true, None, true));
        assert_eq!(format!("{back}  {} · 2019   {word}", plan.subject), "◂ Alben  Borrowed Tapes · 2019   Kopie behalten");
        // English keeps its credit at 47, the way back shrunk (step 3
        // comes before the subject clips) and the year gone before it.
        let head = Head::album_page(47, "◂ Albums", "Borrowed Tapes", Some("Boukmanflow"), " · 2019", "3 items", 11);
        let plan = super::fit(&head);
        assert_eq!((plan.year, plan.short, plan.credit.as_deref()), (false, true, Some(" — Boukmanflow")));
        // A compilation from the wall: " — Various Artists" goes, "◂ Albums"
        // and the name stand (46 cells).
        let head = Head::album_page(47, "◂ Albums", "Night Market Sampler", Some("Various Artists"), " · 2024", "3 items", 11);
        let plan = super::fit(&head);
        assert_eq!((plan.year, plan.short, plan.credit, plan.subject.as_str()), (false, false, None, "Night Market Sampler"));
    }

    /// An album's year joins its page's head after the credit (the owner's
    /// 2026-12-15 answer), and goes right after the count: at every width
    /// from 100 cells to 30 what stands went by the one order — the count,
    /// the year, the way back to its glyph, the credit, the name — and no
    /// further than it had to; and a credit that went whole gives the year
    /// and the way back back as far as they fit without it. An artist whose
    /// wall opened the album is said once, by the way back or beside the
    /// name. Guards a year that outlives the way back, or that a line with
    /// room to spare lost with the credit.
    #[test]
    fn an_albums_year_goes_right_after_the_count_and_comes_back_once_the_credit_is_gone() {
        crate::kit::theme::pin_modern_terminal();
        let titles = ["Dummy", "Borrowed Tapes", "The Long Way Round The Harbour At Night"];
        let credits = [None, Some("Vela"), Some("Boukmanflow"), Some("The Boukmanflow Collective And Friends")];
        for (title, credit, spot, width) in titles
            .iter()
            .flat_map(|title| credits.iter().map(move |credit| (*title, *credit)))
            .flat_map(|(title, credit)| [0, 11].map(move |spot| (title, credit, spot)))
            .flat_map(|(title, credit, spot)| (30..=100).map(move |width| (title, credit, spot, width)))
        {
            let head = Head::album_page(width, "◂ Albums", title, credit, " · 2019", "3 items", spot);
            let plan = super::fit(&head);
            let at = format!("{title:?} {credit:?} spot {spot} at {width}: {plan:?}");
            assert!(super::used(&head, &plan) <= width, "inside the line: {at}");
            assert!((plan.year || !plan.count) && (!plan.year || !plan.short), "the year between the count and the way back: {at}");
            let whole = credit.map(|credit| format!(" — {credit}"));
            let cut = plan.credit.is_some() && plan.credit != whole;
            assert!(plan.short || (!cut && plan.subject == title), "the way back goes before a word is cut: {at}");
            // What went could not have stayed: the last step given back
            // passes the line.
            let more = match (plan.count, plan.year, plan.short) {
                (true, _, _) => None,
                (_, true, _) => Some(HeadPlan { count: true, ..plan.clone() }),
                (_, _, false) => Some(HeadPlan { year: true, ..plan.clone() }),
                _ => Some(HeadPlan { short: false, ..plan.clone() }),
            };
            assert!(more.is_none_or(|more| super::used(&head, &more) > width), "no more than it had to: {at}");
        }

        // The credit, clipped as far as it goes at 32 cells, goes whole at
        // 31: the way back and the year stand in its room.
        let line = |width: u16| {
            let credit = Some("The Boukmanflow Collective");
            super::fit(&Head::album_page(width, "◂ Albums", "Borrowed Tapes", credit, " · 2019", "3 items", 0))
        };
        let clipped = line(32);
        assert_eq!((clipped.year, clipped.short, clipped.credit.as_deref()), (false, true, Some(" — The Boukman…")));
        let gone = line(31);
        assert_eq!((gone.year, gone.short, gone.credit), (true, false, None));

        // From his wall, the way back says him, 28 cells of it: the credit
        // stands only once it has shrunk.
        let artist = "The Boukmanflow Collective";
        for (width, stands) in [
            (60, (true, true, false, None)),
            (59, (false, true, false, None)),
            (51, (false, true, false, None)),
            (50, (false, false, false, None)),
            (44, (false, false, false, None)),
            (43, (false, false, true, Some(" — The Boukmanflow Collec…"))),
        ] {
            let back = format!("◂ {artist}");
            let head = Head::album_page(width, &back, "Borrowed Tapes", Some(artist), " · 2019", "3 items", 0);
            let plan = super::fit_album(&head, true);
            assert_eq!((plan.count, plan.year, plan.short, plan.credit.as_deref()), stands, "at {width}: {plan:?}");
        }
    }

    /// The album page's head reads "Cassini — Vela · 2019" in both a peer's
    /// session and the user's own, the year dim beside the bold name and
    /// credit. It stands while the credit is asked; after the name where the
    /// way back says the artist; and there is none on the name-less bucket's
    /// page, nor on one opened by a door that knows no year. Guards a year
    /// made up, or drawn as part of the name.
    #[test]
    fn an_album_page_names_its_year_after_the_credit() {
        let _guard = english();
        let mut gui = own_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let buf = buffer(&mut gui, 100, 30);
        assert!(text_of(&buf, 2).contains("◂ Albums  Borrowed Tapes — Boukmanflow · 2019  "), "{}", text_of(&buf, 2));
        let bold = |x: u16| buf[(x, 2)].modifier.contains(ratatui::style::Modifier::BOLD);
        let dim = crate::kit::theme::th().dim;
        // The name from x27, the credit to x54, the year from x55.
        assert!(bold(27) && bold(54) && buf[(54, 2)].fg != dim, "the credit is the name's");
        assert!((55..62).all(|x| !bold(x) && buf[(x, 2)].fg == dim), "the year stands back");
        // With the queue open, 46 cells: the count goes, the year stays.
        gui.queue_open = true;
        assert_eq!(room_line(&mut gui).trim_end(), "◂ Albums  Borrowed Tapes — Boukmanflow · 2019");

        // An artist's wall opened it: said once, by the way back.
        let mut gui = own_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        let opened = gui.app.open_library_node(LibraryNode::album_of(&bouk_wall()[0]).unwrap(), false);
        gui.pend(opened);
        let (generation, node) = (gui.app.session_gen(), gui.app.library_stack.here().clone());
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node, data: LibraryData::Tracks(tapes(Some("Boukmanflow"))) });
        assert!(room_line(&mut gui).starts_with("◂ Boukmanflow  Borrowed Tapes · 2019  "), "{}", room_line(&mut gui));

        // No year known, and the bucket.
        for (node, line) in [
            (LibraryNode::album("Borrowed Tapes", Some("Boukmanflow".into())), "◂ Albums  Borrowed Tapes — Boukmanflow  "),
            (LibraryNode::album("", Some("Boukmanflow".into())), "◂ Albums  Singles — Boukmanflow  "),
        ] {
            let mut gui = own_gui();
            album_page(&mut gui, node, tapes(Some("Boukmanflow")));
            assert!(room_line(&mut gui).starts_with(line), "{}", room_line(&mut gui));
        }
    }

    // ── `c` and `C` (spec §4.9; the user's 2026-10-27 decision) ─────────

    #[test]
    fn c_keeps_the_held_thing_else_the_page_and_never_the_one_under_the_pointer() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        // The pointer on a song row: `c` still keeps the page's album.
        let y = shown.iter().position(|r| r.contains("Late Train Verse")).unwrap() as u16;
        gui.ui.pointer = Some(Position { x: 40, y });
        draw(&mut gui);
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Album), "the hovered row never counts");
        key(&mut gui, KeyCode::Esc);
        // Recent: a held song, its window; stowed, nothing.
        let mut gui = peer_gui();
        gui.active = RECENT_NAV;
        let asked = gui.app.open_library_node(LibraryNode::Recent(MoodFilter::NONE), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node: LibraryNode::Recent(MoodFilter::NONE), data: LibraryData::Tracks(tapes(Some("Boukmanflow"))) });
        draw(&mut gui);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "Recent stowed: nothing");
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Song));
        key(&mut gui, KeyCode::Esc);
        // The Albums wall: stowed nothing, a held card its album — a card
        // whose credits disagree and the singles bucket nothing.
        let mut gui = peer_gui();
        gui.active = ALBUMS_NAV;
        let asked = gui.app.open_library_node(LibraryNode::Albums(MoodFilter::NONE), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        let wall = vec![card(Some("Split Series"), Value::Null, 2022, false), card(Some("Borrowed Tapes"), json!("Boukmanflow"), 2019, false)];
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node: LibraryNode::Albums(MoodFilter::NONE), data: LibraryData::Albums(wall) });
        draw(&mut gui);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "the wall stowed: nothing");
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "credits that disagree: inert");
        key(&mut gui, KeyCode::Right);
        key(&mut gui, KeyCode::Down);
        gui.albums.wall.cursor = 1;
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(gui.app.keep_view().map(|v| v.subject.album.clone()), Some(Some("Borrowed Tapes".into())));
        key(&mut gui, KeyCode::Esc);
        // Search: a held song hit, its window; the class menu nothing.
        let mut gui = peer_gui();
        gui.active = SEARCH_NAV;
        gui.app.tab = Tab::Search;
        gui.app.search.set(vec![file_row(&tapes(Some("Boukmanflow"))[1])]);
        gui.search_view.pick_up();
        gui.app.search.state.select(Some(0));
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(focus(&gui), Some(KeepFocus::Song));
        key(&mut gui, KeyCode::Esc);
        // Files: a held file row, its song window — no Folder choice.
        let mut gui = peer_gui();
        files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tapes(None)[0])]);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        let view = gui.app.keep_view().expect("a song window");
        assert_eq!(view.subject.focus, KeepFocus::Song);
        assert!(view.choices.iter().all(|(c, _)| !matches!(c, KeepChoice::Folder(_))), "no Folder from a file row");
    }

    #[test]
    fn c_is_inert_on_the_held_queue_row_and_on_the_users_own_server() {
        let _guard = english();
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        gui.queue_open = true;
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        gui.app.queue.push(Queued { origin, dj: None, track: tapes(Some("Boukmanflow"))[1].clone() });
        gui.app.focus = Focus::Queue;
        gui.app.queue.state.select(Some(0));
        gui.queue_view.held = true;
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "not bound on the held queue row, nor the room's beneath");
        assert_eq!(gui.app.queue.items.len(), 1);
        // The user's own server's rooms: `c` keeps nothing anywhere.
        let mut gui = own_gui();
        files_at(&mut gui, "music/Boukmanflow", vec![Entry::Parent, dir("music/Boukmanflow/Borrowed Tapes")]);
        key(&mut gui, KeyCode::Char('c'));
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none());
    }

    #[test]
    fn capital_c_opens_the_copies_list_in_a_browse_room_while_the_gate_is_open() {
        let _guard = english();
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        draw(&mut gui);
        // Borrowed Tapes is copying: its row's mark is live.
        let folder = job(80, "folder:peerlib/boukmanflow/borrowed tapes", Some("folder"), "running", B, Value::Null);
        land_lookups(&mut gui, std::slice::from_ref(&folder));
        gui.pending.clear();
        key(&mut gui, KeyCode::Char('C'));
        assert!(gui.discover.copies.is_some(), "Copies over the Files room");
        assert!(gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Jobs { reach: Some(r), .. }) if r.peer.is_none())), "asked of the own server: {:?}", gui.pending);
        land_jobs(&mut gui, std::slice::from_ref(&folder));
        let shown = draw(&mut gui);
        assert!(shown.iter().any(|r| r.contains("Copies")), "{}", shown.join("\n"));
        assert_eq!(gui.app.keep.watch, KeepWatch::Modal, "its poll runs while it shows");
        // Its keys are its own; Esc closes it — the room's beat again while
        // the page shows a copy moving (spec §5.0).
        key(&mut gui, KeyCode::Esc);
        assert!(gui.discover.copies.is_none());
        draw(&mut gui);
        assert_eq!(gui.app.keep.watch, KeepWatch::Room);
        // A page that shows nothing moving: no beat.
        files_at(&mut gui, "peerlib/Color Out", vec![Entry::Parent, dir("peerlib/Color Out/Peer Sessions")]);
        draw(&mut gui);
        land_lookups(&mut gui, &[]);
        draw(&mut gui);
        assert_eq!(gui.app.keep.watch, KeepWatch::Away);
        // The gate closed: `C` does nothing.
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        key(&mut gui, KeyCode::Char('C'));
        assert!(gui.discover.copies.is_none());
        // Off a connected server too, in a browse room.
        let mut gui = own_gui();
        files_at(&mut gui, "music", vec![dir("music/Boukmanflow")]);
        key(&mut gui, KeyCode::Char('C'));
        assert!(gui.discover.copies.is_some());
        // The Discover room keeps its own `C`.
        assert!(!super::served(&Gui { active: DISCOVER_NAV, ..own_gui() }));
    }

    // ── The track sheet's row (spec §4.7) ───────────────────────────────

    #[test]
    fn the_sheet_offers_keep_a_copy_for_a_connected_servers_song_only_its_badge_row_blank() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        gui.act(Act::More(Tab::Library, 2));
        let shown = draw(&mut gui);
        let y = shown.iter().position(|r| r.contains("Keep a copy…")).expect("the row");
        assert!(!shown.join("\n").contains("from Stage Peer B"), "the badge row stays blank");
        assert!(y > 0);
        // `c` from anywhere in the sheet: the song window, the sheet gone.
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.actions.sheet.is_none());
        assert_eq!(gui.app.keep_view().map(|v| v.subject.title.clone()), Some(Some("Late Train Verse".into())));
        key(&mut gui, KeyCode::Esc);
        // A queue item of Stage Peer B, the user's own server browsed: its row.
        let mut gui = own_gui();
        gui.queue_open = true;
        let peer = Origin { server: HOST.into(), peer: Some(B) };
        let own = Origin { server: HOST.into(), peer: None };
        gui.app.queue.push(Queued { origin: peer, dj: None, track: tapes(Some("Boukmanflow"))[0].clone() });
        let mut mine = tapes(None)[2].clone();
        mine.filepath = "music/host.mp3".into();
        gui.app.queue.push(Queued { origin: own.clone(), dj: None, track: mine.clone() });
        gui.act(Act::QueueMore(0));
        assert!(draw(&mut gui).iter().any(|r| r.contains("Keep a copy…")), "a connected server's queue item");
        gui.act(Act::SheetVerb(super::super::actions::SheetAction::KeepCopy));
        let view = gui.app.keep_view().expect("its window on its own server");
        assert_eq!((view.subject.peer, view.subject.title.as_deref()), (B, Some("Rooftop Cypher")));
        key(&mut gui, KeyCode::Esc);
        gui.act(Act::QueueMore(1));
        assert!(!draw(&mut gui).iter().any(|r| r.contains("Keep a copy…")), "your own song: none");
        key(&mut gui, KeyCode::Esc);
        // The playing card's sheet, when the playing track is a connected
        // server's (Q9).
        gui.app.now_playing = Some(tapes(Some("Boukmanflow"))[0].clone());
        gui.app.queue.current = Some(0);
        gui.act(Act::NowMore);
        assert!(draw(&mut gui).iter().any(|r| r.contains("Keep a copy…")), "the playing card");
        key(&mut gui, KeyCode::Esc);
        // The gate closed: no row.
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        gui.act(Act::QueueMore(0));
        assert!(!draw(&mut gui).iter().any(|r| r.contains("Keep a copy…")));
    }

    #[test]
    fn the_playing_cards_sheet_keeps_a_copy_on_every_screen_and_its_window_brings_the_library_back() {
        let _guard = english();
        let mut gui = own_gui();
        gui.queue_open = true;
        let peer = Origin { server: HOST.into(), peer: Some(B) };
        gui.app.queue.push(Queued { origin: peer, dj: None, track: tapes(Some("Boukmanflow"))[0].clone() });
        gui.app.now_playing = Some(tapes(Some("Boukmanflow"))[0].clone());
        gui.app.queue.current = Some(0);
        // Q9: the card's sheet on the Admin screen offers it too.
        gui.act(Act::Screen(super::super::Screen::Admin));
        gui.act(Act::NowMore);
        assert!(gui.actions.sheet.as_ref().is_some_and(|s| s.item.is_some()), "the row stands off the Library screen");
        assert!(draw(&mut gui).iter().any(|r| r.contains("Keep a copy…")));
        // `c`: the Library screen back, the song window over it.
        key(&mut gui, KeyCode::Char('c'));
        assert_eq!(gui.screen, super::super::Screen::Library);
        assert_eq!(focus(&gui), Some(KeepFocus::Song));
        assert!(draw(&mut gui).iter().any(|r| r.contains("╭─ Keep a copy ")));
    }

    #[test]
    fn the_tips_are_the_windows_over_a_queue_that_held_the_keys_and_a_connected_song_names_no_rating_keys() {
        let _guard = english();
        let mut gui = own_gui();
        gui.config.gui.key_hints = true;
        gui.queue_open = true;
        let peer = Origin { server: HOST.into(), peer: Some(B) };
        gui.app.queue.push(Queued { origin: peer.clone(), dj: None, track: tapes(Some("Boukmanflow"))[0].clone() });
        gui.app.queue.push(Queued { origin: peer, dj: None, track: tapes(Some("Boukmanflow"))[1].clone() });
        gui.app.focus = Focus::Queue;
        gui.app.queue.state.select(Some(0));
        gui.queue_view.held = true;
        gui.act(Act::QueueMore(0));
        assert_eq!(draw(&mut gui)[29].trim(), "↑ ↓ rows · Enter choose · c keep a copy · Esc close");
        // Keep a copy… from it: the window's keys, the window's tips —
        // never the queue's (Enter starts the copy, `d` is Where files land).
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_some() && gui.app.focus == Focus::Queue);
        assert_eq!(draw(&mut gui)[29].trim(), super::super::keep::tips(&gui));
        assert!(!draw(&mut gui)[29].contains("Enter play"));
        key(&mut gui, KeyCode::Esc);
        assert_eq!(draw(&mut gui)[29].trim(), "↑ ↓ rows · Enter play · < > move · d remove · C clear · m actions · i playing · Esc back");
        // Its gate closed: no row, and no rating keys for a song of a
        // connected server.
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        gui.act(Act::QueueMore(0));
        assert!(gui.actions.sheet.as_ref().is_some_and(|s| s.item.is_none()));
        assert_eq!(draw(&mut gui)[29].trim(), "↑ ↓ rows · Enter choose · Esc close");
    }

    #[test]
    fn a_wide_nav_label_never_hides_the_windows_left_border_with_the_queue_open() {
        // Each language in a process of its own: the locale is the whole
        // process's.
        let Some(code) = crate::setup::tests::in_own_process(&["ja", "zh"]) else { return };
        // The queue open (the default): Keep a copy and Copies centre over
        // the frame, their left border at x 12 — inside "アーティスト".
        let mut gui = peer_gui();
        gui.queue_open = true;
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        draw(&mut gui);
        for open in ['c', 'C'] {
            key(&mut gui, KeyCode::Char(open));
            if open == 'C' {
                land_jobs(&mut gui, &[]);
            }
            let buf = buffer(&mut gui, 100, 30);
            let all = rows(&buf).join("\n");
            let top = (0..30).find(|&y| buf[(12, y)].symbol() == "╭").unwrap_or_else(|| panic!("{code} {open}: the window\n{all}"));
            let bottom = (top..30).find(|&y| buf[(12, y)].symbol() == "╰").unwrap_or_else(|| panic!("{code} {open}: its bottom\n{all}"));
            for y in top..=bottom {
                assert!(crate::kit::width(buf[(11, y)].symbol()) <= 1, "{code} {open}: row {y} spills onto the border\n{all}");
            }
            key(&mut gui, KeyCode::Esc);
        }
    }

    #[test]
    fn the_legacy_console_draws_the_lines_and_the_marks_in_its_own_glyphs() {
        let _guard = english();
        let _legacy = crate::kit::theme::legacy_glyphs_here();
        // Spec §11: the way back "<", the crumb arrow ">", no em dash, the
        // clip mark "»"; the states and leads in the legacy tile words.
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 80), "< Albums  Borrowed Tapes - Boukmanflow · 2019   keep a copy             3 items ");
        let tracks = tapes(Some("Boukmanflow"));
        let account = json!({ "scope": "album", "stopped": null, "songs": { "total": 3,
            "copied": [{ "from": tracks[0].filepath, "filepath": "copies/a.mp3" }, { "from": tracks[1].filepath, "filepath": "copies/b.mp3" }],
            "skipped": [{ "from": tracks[2].filepath, "why": "owned", "at": "music/c.mp3" }], "failed": [] } });
        land_lookups(&mut gui, &[job(50, "album:boukmanflow|borrowed tapes", Some("album"), "done", B, account)]);
        let shown = draw(&mut gui);
        assert!(cells(&shown, 2, 17, 80).starts_with("< Albums  Borrowed Tapes - Boukmanflow · 2019   + kept"), "{}", shown[2]);
        let y = shown.iter().position(|r| r.contains("Rooftop Cypher")).unwrap();
        assert_eq!(cells(&shown, y, 17, 2), "+ ");
        // The artist's wall, its card's year line.
        let mut gui = peer_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        let shown = draw(&mut gui);
        assert!(cells(&shown, 2, 17, 80).starts_with("< Artists > Boukmanflow  4 albums   keep a copy"), "{}", shown[2]);
        let kept = job(53, "album:boukmanflow|borrowed tapes", Some("album"), "done", B,
            json!({ "scope": "album", "counts": { "total": 3, "copied": 3, "skipped": 0, "failed": 0 }, "stopped": null }));
        land_lookups(&mut gui, &[kept]);
        let shown = draw(&mut gui);
        let year_y = shown.iter().position(|r| r.contains("2021")).expect("the year line");
        assert_eq!(cells(&shown, year_y, 17, 6), "+ kept");
        // Files: the crumb, its rows' leads; one deeper with the queue open,
        // the path by whole segments behind "»".
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 55), "< Files > peerlib/Boukmanflow · read-only   keep a copy");
        land_lookups(&mut gui, &[job(55, "folder:peerlib/boukmanflow/borrowed tapes", Some("folder"), "running", B, Value::Null)]);
        let shown = draw(&mut gui);
        let row = shown.iter().position(|r| r.contains("Borrowed Tapes")).unwrap();
        assert_eq!(cells(&shown, row, 17, 2), "v ");
        let mut gui = peer_gui();
        gui.queue_open = true;
        files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tapes(None)[0])]);
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 17, 47).trim_end(), "< »/Boukmanflow/Borrowed Tapes   keep a copy");
    }

    // ── Marks (spec §5; the user's 2026-10-27 call) ─────────────────────

    #[test]
    fn the_album_pages_rows_and_header_wear_this_servers_copies_asked_in_one_lookup() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        draw(&mut gui);
        let lookups = gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))).count();
        assert_eq!(lookups, 1, "one lookup for the page: {:?}", gui.pending);
        // The album copied: 2 copied, 1 already yours — kept; rows ✓.
        let tracks = tapes(Some("Boukmanflow"));
        let account = json!({ "scope": "album", "stopped": null, "songs": { "total": 3,
            "copied": [{ "from": tracks[0].filepath, "filepath": "copies/a.mp3" }, { "from": tracks[1].filepath, "filepath": "copies/b.mp3" }],
            "skipped": [{ "from": tracks[2].filepath, "why": "owned", "at": "music/c.mp3" }], "failed": [] } });
        let kept = job(50, "album:boukmanflow|borrowed tapes", Some("album"), "done", B, account);
        let recs = land_lookups(&mut gui, std::slice::from_ref(&kept));
        assert_eq!(recs.len(), 4, "the album first, then its three songs");
        assert_eq!(recs[0]["album"], "Borrowed Tapes");
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 62, 9), "   ✓ kept");
        for (title, glyph) in [("Rooftop Cypher", "✓"), ("Late Train Verse", "✓"), ("Corner Store Loop", "✓")] {
            let y = shown.iter().position(|r| r.contains(title)).unwrap();
            assert_eq!(cells(&shown, y, 17, 1), glyph, "{title}: {}", shown[y]);
        }
        // The state is a button with the gate open: it opens that copy.
        assert_eq!(gui.ui.hit(Position { x: 67, y: 2 }), Some(Act::KeepWord));
        // Nothing more is asked while nothing changes.
        gui.pending.clear();
        draw(&mut gui);
        assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))), "kept for the page");
        // The gate closed meanwhile: the spot stays for the visit (spec
        // §3.2) — a press opens the window on its one plain line and Close.
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 62, 9), "   ✓ kept");
        assert_eq!(gui.ui.hit(Position { x: 67, y: 2 }), Some(Act::KeepWord));
        key(&mut gui, KeyCode::Char('c'));
        let view = gui.app.keep_view().expect("the window, on its plain line");
        assert_eq!(view.stage, crate::tui::app::keep::KeepStage::Off(crate::tui::app::keep::OffWhy::Jobs));
        let window = draw(&mut gui).join("\n");
        assert!(window.contains("Your account can't start copies on this server") && window.contains("[ Close ]"), "{window}");
        key(&mut gui, KeyCode::Enter);
        assert!(gui.app.keep.flow.is_none(), "Enter closes it");
        // The next visit — its marks asked afresh (the holder went with the
        // page): the state plain — no click — the rows' marks kept, every
        // way in gone.
        gui.act(Act::Screen(super::super::Screen::Admin));
        draw(&mut gui);
        gui.act(Act::Screen(super::super::Screen::Library));
        draw(&mut gui);
        land_lookups(&mut gui, std::slice::from_ref(&kept));
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 62, 9), "   ✓ kept");
        assert_ne!(gui.ui.hit(Position { x: 67, y: 2 }), Some(Act::KeepWord));
        let y = shown.iter().position(|r| r.contains("Rooftop Cypher")).unwrap();
        assert_eq!(cells(&shown, y, 17, 1), "✓");
        key(&mut gui, KeyCode::Char('c'));
        assert!(gui.app.keep.flow.is_none(), "every way in gone");
    }

    #[test]
    fn a_live_album_copy_says_copying_in_the_header_and_leaves_the_rows_unmarked() {
        let _guard = english();
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        draw(&mut gui);
        let live = job(51, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, Value::Null);
        land_lookups(&mut gui, &[live]);
        let shown = draw(&mut gui);
        assert_eq!(cells(&shown, 2, 62, 11), "   copying…");
        let y = shown.iter().position(|r| r.contains("Rooftop Cypher")).unwrap();
        assert_eq!(cells(&shown, y, 17, 2), "  ", "rows unmarked while the album copy runs");
        assert_eq!(gui.app.keep.watch, KeepWatch::Room, "the room's beat while a mark is live");
        // A room that asks no page's marks: the page's holder goes, and the
        // beat its live mark kept with it (spec §5.0).
        gui.active = super::super::DJ_NAV;
        draw(&mut gui);
        draw(&mut gui);
        assert_eq!(gui.app.keep.watch, KeepWatch::Away);
        assert!(!gui.app.keep_marks_live());
        gui.active = ALBUMS_NAV;
        // Another server's album copy never marks this server's page.
        let mut gui = peer_gui();
        album_page(&mut gui, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tapes(Some("Boukmanflow")));
        draw(&mut gui);
        let theirs = job(52, "album:boukmanflow|borrowed tapes", Some("album"), "running", C, Value::Null);
        land_lookups(&mut gui, &[theirs]);
        let shown = draw(&mut gui);
        assert!(shown[2].contains("keep a copy"), "the word as it is: {}", shown[2]);
    }

    #[test]
    fn cards_wear_their_copy_in_the_year_line_and_folder_rows_their_folder_copy() {
        let _guard = english();
        let mut gui = peer_gui();
        artist_wall(&mut gui, "Boukmanflow", bouk_wall());
        draw(&mut gui);
        let kept = job(53, "album:boukmanflow|borrowed tapes", Some("album"), "done", B,
            json!({ "scope": "album", "counts": { "total": 3, "copied": 3, "skipped": 0, "failed": 0 }, "stopped": null }));
        let failed = job(54, "album:boukmanflow|second shift", Some("album"), "failed", B, Value::Null);
        land_lookups(&mut gui, &[kept, failed]);
        let shown = draw(&mut gui);
        let year_y = shown.iter().position(|r| r.contains("2021")).expect("the year line");
        assert_eq!(cells(&shown, year_y, 17, 6), "✓ kept");
        assert_eq!(cells(&shown, year_y, 31, 4), "2021", "no mark: the year returns");
        assert_eq!(cells(&shown, year_y, 45, 8), "! failed");
        // Folder rows: their folder copies alone, the glyph in the lead.
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        draw(&mut gui);
        let copying = job(55, "folder:peerlib/boukmanflow/borrowed tapes", Some("folder"), "running", B, Value::Null);
        let as_album = job(56, "album:boukmanflow|second shift", Some("album"), "done", B,
            json!({ "scope": "album", "counts": { "total": 3, "copied": 3, "skipped": 0, "failed": 0 }, "stopped": null }));
        land_lookups(&mut gui, &[copying, as_album]);
        let shown = draw(&mut gui);
        let row = |title: &str| shown.iter().position(|r| r.contains(title)).unwrap();
        assert_eq!(cells(&shown, row("Borrowed Tapes"), 17, 2), "↓ ");
        assert_eq!(cells(&shown, row("Second Shift"), 17, 2), "  ", "kept as an album: its card says so, not its row");
    }

    #[test]
    fn song_rows_wear_their_copy_in_recent_search_and_files_on_a_connected_server_only() {
        let _guard = english();
        let tracks = tapes(Some("Boukmanflow"));
        let kept = job(57, "text:late train verse", None, "done", C, json!({ "copied": { "filepath": "copies/x.mp3" } }));
        // Files' file rows: asked with the folder, the song's own copy — the
        // recording, from any server.
        let mut gui = peer_gui();
        files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", vec![Entry::Parent, file_row(&tracks[0]), file_row(&tracks[1])]);
        draw(&mut gui);
        let recs = land_lookups(&mut gui, std::slice::from_ref(&kept));
        assert_eq!(recs.len(), 3, "the open folder and its two files, one lookup: {recs:?}");
        let shown = draw(&mut gui);
        let y = shown.iter().position(|r| r.contains("02 - Late Train Verse.mp3")).unwrap();
        assert_eq!(cells(&shown, y, 17, 1), "✓");
        // Recent.
        let mut gui = peer_gui();
        gui.active = RECENT_NAV;
        let asked = gui.app.open_library_node(LibraryNode::Recent(MoodFilter::NONE), true);
        gui.pend(asked);
        let generation = gui.app.session_gen();
        apply(&mut gui, Event::Library { generation, dest: Tab::Library, node: LibraryNode::Recent(MoodFilter::NONE), data: LibraryData::Tracks(tracks.clone()) });
        draw(&mut gui);
        land_lookups(&mut gui, std::slice::from_ref(&kept));
        let shown = draw(&mut gui);
        let y = shown.iter().position(|r| r.contains("Late Train Verse")).unwrap();
        assert_eq!(cells(&shown, y, 17, 1), "✓");
        // Search's song hits.
        let mut gui = peer_gui();
        gui.act(Act::Nav(SEARCH_NAV));
        for c in "late".chars() {
            key(&mut gui, KeyCode::Char(c));
        }
        key(&mut gui, KeyCode::Enter);
        let hit = SearchTrack {
            name: "Boukmanflow - Late Train Verse".into(),
            filepath: tracks[1].filepath.clone(),
            metadata: tracks[1].metadata.clone(),
            ..Default::default()
        };
        let results = Box::new(SearchResults { title: vec![hit], ..Default::default() });
        let generation = gui.app.session_gen();
        apply(&mut gui, Event::SearchResults { query: "late".into(), results, generation });
        key(&mut gui, KeyCode::Enter);
        draw(&mut gui);
        land_lookups(&mut gui, std::slice::from_ref(&kept));
        let shown = draw(&mut gui);
        let y = shown.iter().position(|r| r.contains("Late Train Verse")).unwrap();
        assert_eq!(cells(&shown, y, 17, 1), "✓", "{}", shown.join("\n"));
        // The next search typed over them: they are still "late"'s hits, and
        // their marks are not looked up again for a word in the making.
        key(&mut gui, KeyCode::Char('/'));
        key(&mut gui, KeyCode::Char('r'));
        for _ in 0..2 {
            let shown = draw(&mut gui);
            assert!(shown.iter().any(|r| r.contains("later")), "the box says what is typed");
            assert_eq!(cells(&shown, y, 17, 1), "✓", "{}", shown.join("\n"));
        }
        key(&mut gui, KeyCode::Esc);
        draw(&mut gui);
        assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))), "asked once");
        // The user's own server: no lookups, no marks.
        let mut gui = own_gui();
        files_at(&mut gui, "music", vec![file_row(&tracks[1])]);
        draw(&mut gui);
        assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))));
    }

    #[test]
    fn a_long_folder_scrolled_a_row_at_a_time_asks_its_marks_a_block_at_a_time() {
        let _guard = english();
        let mut gui = peer_gui();
        let rows: Vec<Entry> = std::iter::once(Entry::Parent)
            .chain((0..1000).map(|i| {
                let mut track = tapes(None)[0].clone();
                track.filepath = format!("peerlib/Boukmanflow/Big/{i:04}.mp3");
                file_row(&track)
            }))
            .collect();
        files_at(&mut gui, "peerlib/Boukmanflow/Big", rows);
        let mut sent = 0;
        for _ in 0..1001 {
            draw(&mut gui);
            sent += gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))).count();
            land_lookups(&mut gui, &[]);
            key(&mut gui, KeyCode::Down);
        }
        assert_eq!(gui.app.files.state.selected(), Some(1000), "scrolled to the end");
        assert!(sent <= 11, "{sent} lookups for 1,000 rows");
    }

    #[test]
    fn a_page_asks_its_rows_once_and_again_only_when_they_change() {
        let _guard = english();
        let mut gui = peer_gui();
        bouk_folder(&mut gui);
        draw(&mut gui);
        land_lookups(&mut gui, &[]);
        for _ in 0..3 {
            draw(&mut gui);
        }
        assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))), "frames ask nothing new");
        // Another folder: its rows, one lookup.
        files_at(&mut gui, "peerlib/Color Out", vec![Entry::Parent, dir("peerlib/Color Out/Peer Sessions")]);
        draw(&mut gui);
        let recs = land_lookups(&mut gui, &[]);
        assert_eq!(recs.len(), 2);
    }

    // ── Tips (spec §6.9) ─────────────────────────────────────────────────

    #[test]
    fn the_tips_line_names_c_after_enter_where_it_keeps_the_held_row_within_its_cells() {
        let _guard = english();
        let mut gui = peer_gui();
        gui.config.gui.key_hints = true;
        bouk_folder(&mut gui);
        // Stowed with the word drawn: no segment.
        let shown = draw(&mut gui);
        assert!(!shown[29].contains("c keep a copy"), "{}", shown[29]);
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Down);
        let shown = draw(&mut gui);
        assert_eq!(shown[29].trim_end(), " ↑ ↓ move · Enter open/play · c keep a copy · h back · a queue · Tab queue · Space play/pause");
        // A copy moving: `C` (Copies, in every browse room) named where the
        // line has the cells, as the Discover room does — the stowed line's.
        key(&mut gui, KeyCode::Esc);
        let asked = gui.app.copies_open();
        gui.pend(asked);
        land_jobs(&mut gui, &[job(81, "folder:peerlib/boukmanflow/borrowed tapes", Some("folder"), "running", B, Value::Null)]);
        assert!(gui.app.keep_indicator().is_some());
        let shown = draw(&mut gui);
        assert!(shown[29].trim_end().ends_with(" · C copies"), "{}", shown[29]);
        assert!(crate::kit::width(shown[29].trim()) <= 99);
        // Every locale keeps the segment, and the line its 99 cells (the
        // words asked for by name).
        for code in LOCALES {
            let words = super::t!("gui.discover.keep.key_keep", locale = code).to_string();
            for line in ["gui.tips.files", "gui.tips.album_tracks", "gui.tips.albums", "gui.tips.search"] {
                let with = super::keep_segment(&super::t!(line, locale = code), &words);
                assert!(crate::kit::width(&with) <= 99, "{code} {line}: {with}");
                assert!(with.contains(&words), "{code} {line}: {with}");
            }
        }
    }

    /// Search's box holds the line of its own room alone. The Seeds sheet's
    /// Add song and "Let me choose" on Now Playing bring Files up by no nav
    /// row, so the box is open until the next key is sent on. The pick has
    /// the line while it stands, and a sign-in as somebody else lets it go:
    /// Files' line left its keep keys out from there.
    #[test]
    fn a_search_box_left_open_takes_nothing_from_another_rooms_line() {
        let _guard = english();
        type Door = fn(&mut Gui);
        let line = |by: Door, box_open: bool| {
            let mut gui = peer_gui();
            gui.config.gui.key_hints = true;
            gui.act(Act::Nav(SEARCH_NAV));
            assert!(gui.app.editing_query);
            if !box_open {
                key(&mut gui, KeyCode::Esc);
            }
            by(&mut gui);
            assert!(gui.app.capture.is_some());
            let ping = Ping { vpaths: vec!["peerlib".into()], ..Ping::default() };
            let (id, username) = (crate::config::peer_identity(HOST, B), Some("somebody else".to_string()));
            apply(&mut gui, Event::Connected { server: HOST.into(), id, username, token: None, ping: Box::new(ping) });
            gui.reopen_room();
            assert_eq!((gui.active, gui.app.capture), (FILES_NAV, None));
            answer_gate(&mut gui, &[]);
            let asked = gui.app.copies_open();
            gui.pend(asked);
            land_jobs(&mut gui, &[job(81, "folder:peerlib/boukmanflow/borrowed tapes", Some("folder"), "running", B, Value::Null)]);
            draw(&mut gui)[29].clone()
        };
        let doors: [(&str, Door); 2] = [
            ("the Seeds sheet", |gui| {
                gui.act(Act::DjQuick(super::super::dj::QuickAct::Press(super::super::dj::quick::QStop::Seeds)));
                key(gui, KeyCode::Down);
                key(gui, KeyCode::Down);
                key(gui, KeyCode::Char(' '));
            }),
            ("Now Playing", |gui| {
                gui.act(Act::Screen(Screen::NowPlaying));
                gui.act(Act::DjChoose(1));
            }),
        ];
        for (what, by) in doors {
            let shut = line(by, false);
            assert!(shut.contains("C copies"), "{what}: {shut}");
            assert_eq!(line(by, true), shut, "{what}");
        }
    }

    // ── Words in every locale (spec §9, §10) ────────────────────────────

    #[test]
    fn the_header_word_is_each_locales_tips_segment_without_its_key_and_fits_its_spot() {
        // Each locale's words asked for by name: the process's locale is
        // left alone.
        for code in LOCALES {
            let t = |key: &str| super::t!(key, locale = code).to_string();
            let word = t("gui.discover.keep.key_keep");
            assert_ne!(word, "gui.discover.keep.key_keep", "{code}: the tips segment is missing");
            // Its key never translates, and its words are the segment the
            // locale's keep tips already say.
            assert!(word.starts_with("c "), "{code}: {word}");
            for line in ["gui.tips.discover_sheet_keep", "gui.tips.discover_tile_list_keep"] {
                assert!(t(line).contains(&format!(" · {word} · ")), "{code}: {word} is no segment of {}", t(line));
            }
            // The header's word is the segment's words, its key unnamed.
            let header = t("gui.discover.keep.keep_word");
            assert_eq!(Some(header.as_str()), word.strip_prefix("c "), "{code}: the header word");
            // §10: the widest is Spanish's and Portuguese's, 17 cells.
            assert!(super::cells(&header) <= 17, "{code}: {header} is {} cells", super::cells(&header));
            // "read-only" alone: the locale's words before the cut clause.
            let read_only = t("gui.srv.read_only");
            assert!(!read_only.contains('—') && !read_only.contains(" · "), "{code}: {read_only}");
            // The segment lands right after the line's Enter segment, so
            // every room line that takes it names Enter by that word.
            for key in ["gui.tips.files", "gui.tips.album_tracks", "gui.tips.albums", "gui.tips.search"] {
                let line = t(key);
                let enter = line.split(" · ").position(|part| part.starts_with("Enter"));
                let enter = enter.unwrap_or_else(|| panic!("{code}: {key} has no Enter segment: {line}"));
                let with = super::keep_segment(&line, &word);
                assert_eq!(with.split(" · ").nth(enter + 1), Some(word.as_str()), "{code} {key}: {with}");
            }
        }
    }

    /// Every mark there is, and what its words are in English.
    pub(crate) const MARKS: [(JobMark, &str); 9] = [
        (JobMark::Waiting, "waiting"),
        (JobMark::Copying, "copying…"),
        (JobMark::Stopping, "stopping…"),
        (JobMark::Kept, "kept"),
        (JobMark::Yours, "yours"),
        (JobMark::Failed, "failed"),
        (JobMark::Stopped, "stopped"),
        (JobMark::Refused, "refused"),
        (JobMark::Cancelled, "cancelled"),
    ];

    /// A mark's words are the locale's alone, in every language: no tick,
    /// clock, arrow, cross or "!" leads them, and the cells' word is the
    /// glyph and those words. Guards a glyph said beside the mark egui
    /// draws, or in a tooltip, and the two faces naming one state twice.
    #[test]
    fn a_marks_words_carry_no_glyph_and_the_cells_word_is_the_glyph_and_them() {
        let Some(code) = crate::setup::tests::in_own_process(&LOCALES) else { return };
        for (mark, english) in MARKS {
            let said = super::keep::mark_said(mark);
            if code == "en" {
                assert_eq!(said, english, "{mark:?}");
            }
            assert!(said.chars().next().is_some_and(char::is_alphabetic), "{code} {mark:?}: {said:?}");
            assert!(!said.contains("..."), "{code} {mark:?}: {said:?}");
            let word = match mark {
                JobMark::Copying | JobMark::Stopping => said,
                _ => format!("{} {said}", super::keep::mark_glyph(mark)),
            };
            assert_eq!(super::keep::mark_word(mark), word, "{code} {mark:?}");
        }
    }

    /// Every state a copy can be in has its words for egui, the cancelled one
    /// too, which a card says and a page's line one does not: the marks' own,
    /// with "! " before the three troubles alone and a check before the two
    /// that came through, none of them a press. Guards a trouble said without
    /// its "! " on a card, or with two.
    #[cfg(feature = "window")]
    #[test]
    fn a_copys_state_is_said_in_one_way_wherever_egui_says_it() {
        let _guard = english();
        for (mark, english) in MARKS {
            let gold = matches!(mark, JobMark::Failed | JobMark::Stopped | JobMark::Refused);
            let said = super::mark_words(mark);
            assert_eq!(said.words, if gold { format!("! {english}") } else { english.to_string() }, "{mark:?}");
            assert_eq!((said.tone == SpotTone::Gold, said.ticked), (gold, matches!(mark, JobMark::Kept | JobMark::Yours)), "{mark:?}");
            assert_eq!(said.act, None, "{mark:?}");
        }
    }

    /// The Files folder's own copy, in the state `mark` names.
    #[cfg(feature = "window")]
    pub(crate) fn folder_job(mark: JobMark) -> PluginJob {
        let done = |copied: i32, skipped: i32, stopped: Value| {
            let counts = json!({ "total": 3, "copied": copied, "skipped": skipped, "failed": 0 });
            json!({ "scope": "folder", "counts": counts, "stopped": stopped })
        };
        let (state, result) = match mark {
            JobMark::Waiting => ("queued", Value::Null),
            JobMark::Copying | JobMark::Stopping => ("running", Value::Null),
            JobMark::Kept => ("done", done(3, 0, Value::Null)),
            JobMark::Yours => ("done", done(0, 3, Value::Null)),
            JobMark::Failed => ("failed", Value::Null),
            JobMark::Stopped => ("done", done(1, 0, json!("quota"))),
            JobMark::Refused => ("done", done(1, 0, json!("refused"))),
            JobMark::Cancelled => ("cancelled", Value::Null),
        };
        let mut job = job(71, "folder:peerlib/boukmanflow", Some("folder"), state, B, result);
        job.cancel_requested = mark == JobMark::Stopping;
        job
    }

    /// The page's spot is one fact for both faces: for the word and for each
    /// state a copy can be in, egui's words are what the cells put after
    /// the crumb less the glyph, in the ink of the same token, and both take
    /// the same press. A kept copy and one already yours are ticked, a
    /// trouble leads with "! ", a cancelled copy leaves the word. Guards the
    /// header saying one thing in the terminal and another in the window.
    #[cfg(feature = "window")]
    #[test]
    fn the_page_spot_is_one_view_for_both_faces() {
        let _guard = english();
        for mark in std::iter::once(None).chain(MARKS.map(|(mark, _)| Some(mark))) {
            let mut gui = peer_gui();
            bouk_folder(&mut gui);
            draw(&mut gui);
            land_lookups(&mut gui, &mark.map(folder_job).into_iter().collect::<Vec<_>>());
            let buf = buffer(&mut gui, 100, 30);
            let page = super::page_spot(&mut gui);
            let (spot, shown) = super::spot_words(&page).expect("the page has a spot");
            // What stands: a cancelled copy leaves the word.
            let mark = mark.filter(|mark| *mark != JobMark::Cancelled);
            assert_eq!(page.planned.map(|spot| spot.mark), Some(mark));
            assert!(shown, "{mark:?}");
            let (words, tone, ticked, ink) = match mark {
                None => ("keep a copy", SpotTone::Accent, false, super::accent()),
                Some(JobMark::Waiting) => ("waiting", SpotTone::Dim, false, crate::kit::dim()),
                Some(JobMark::Copying) => ("copying…", SpotTone::Accent, false, super::accent()),
                Some(JobMark::Stopping) => ("stopping…", SpotTone::Dim, false, crate::kit::dim()),
                Some(JobMark::Kept) => ("kept", SpotTone::Ok, true, Style::default().fg(th().ok)),
                Some(JobMark::Yours) => ("yours", SpotTone::Dim, true, crate::kit::dim()),
                Some(JobMark::Failed) => ("! failed", SpotTone::Gold, false, Style::default().fg(th().gold)),
                Some(JobMark::Stopped) => ("! stopped", SpotTone::Gold, false, Style::default().fg(th().gold)),
                Some(JobMark::Refused) => ("! refused", SpotTone::Gold, false, Style::default().fg(th().gold)),
                Some(JobMark::Cancelled) => unreachable!(),
            };
            assert_eq!(spot, SpotWords { words: words.into(), tone, ticked, act: Some(Act::KeepWord) }, "{mark:?}");
            // The cells of it, three past the crumb: "◂ Files ▸
            // peerlib/Boukmanflow · read-only" x 17–57, the spot from 61.
            let lead = match mark {
                Some(JobMark::Waiting) => "◷ ",
                Some(JobMark::Kept | JobMark::Yours) => "✓ ",
                _ => "",
            };
            let text = format!("{lead}{words}");
            assert_eq!(page.cells, super::cells(&text), "{mark:?}: the room it is planned");
            let drawn: String = (61..61 + page.cells + 2).map(|x| buf[(x, 2)].symbol()).collect();
            assert_eq!(drawn, format!("{text}  "), "{mark:?}");
            for x in 61..61 + page.cells {
                assert_eq!(Some(buf[(x, 2)].fg), ink.fg, "{mark:?} at {x}");
                assert_eq!(gui.ui.hit(Position { x, y: 2 }), spot.act, "{mark:?} at {x}");
            }
        }
    }

    /// Where the word hides (a row held) its room is still planned, and a
    /// state never hides; under a dialog both are drawn with no press; a
    /// gate closed since before the visit leaves the state as plain words;
    /// and a page that is no peer's folder has no spot at all. Guards egui's
    /// header line jumping as a row is picked up, and a dead button.
    #[cfg(feature = "window")]
    #[test]
    fn a_hidden_spot_keeps_its_room_and_one_with_no_press_says_so() {
        let _guard = english();
        let said = |gui: &mut Gui| {
            draw(gui);
            super::spot_words(&super::page_spot(gui)).map(|(spot, shown)| (spot.words, spot.act, shown))
        };
        let want = |words: &str, press: bool, shown: bool| Some((words.to_string(), press.then_some(Act::KeepWord), shown));
        for (mark, words) in [(None, "keep a copy"), (Some(JobMark::Copying), "copying…")] {
            let mut gui = peer_gui();
            bouk_folder(&mut gui);
            draw(&mut gui);
            land_lookups(&mut gui, &mark.map(folder_job).into_iter().collect::<Vec<_>>());
            assert_eq!(said(&mut gui), want(words, true, true), "at rest");
            gui.device.quit_gate = true;
            assert_eq!(said(&mut gui), want(words, false, true), "under the quit's gate");
            gui.device.quit_gate = false;
            gui.act(Act::SrvMenu);
            assert_eq!(said(&mut gui), want(words, false, true), "under the server menu");
            gui.servers.drop_open = false;
            for _ in 0..3 {
                key(&mut gui, KeyCode::Down);
            }
            assert!(super::held(&gui).is_some());
            assert_eq!(said(&mut gui), want(words, true, mark.is_some()), "a row held");
        }
        let mut gui = peer_gui();
        gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        bouk_folder(&mut gui);
        assert_eq!(said(&mut gui), None, "the gate closed, no copy");
        land_lookups(&mut gui, &[folder_job(JobMark::Copying)]);
        assert_eq!(said(&mut gui), want("copying…", false, true), "the gate closed");
        let mut gui = own_gui();
        bouk_folder(&mut gui);
        assert_eq!(said(&mut gui), None, "your own server's folder");
    }

    /// The pane of the folder at `path` as it is while its listing is asked:
    /// nothing in it yet.
    #[cfg(feature = "window")]
    fn listing_at(gui: &mut Gui, path: &str) {
        files_at(gui, path, Vec::new());
        gui.app.files.loading = true;
    }

    /// The songs of Borrowed Tapes, landed.
    #[cfg(feature = "window")]
    fn tapes_landed(gui: &mut Gui) {
        files_at(gui, "peerlib/Boukmanflow/Borrowed Tapes", std::iter::once(Entry::Parent).chain(tapes(None).iter().map(file_row)).collect());
    }

    /// How the copies stand after a frame: what it looked up, the visit held
    /// (the room asked, its spot settled, the page it is latched to, its rows
    /// asked for), the poll and its marks, and the page's spot.
    #[cfg(feature = "window")]
    #[derive(Debug, PartialEq)]
    struct Stood {
        recs: Vec<Value>,
        doors: (bool, bool, Option<u64>, bool),
        poll: (KeepWatch, bool, usize),
        spot: Option<super::PageSpot>,
    }

    /// A frame of `size` drawn, and how the copies stand after it; what it
    /// looked up is answered from `jobs`.
    #[cfg(feature = "window")]
    fn stood(gui: &mut Gui, size: (u16, u16), jobs: &[PluginJob]) -> Stood {
        buffer(gui, size.0, size.1);
        let doors = (gui.doors.asked, gui.doors.spotted, gui.doors.latched, gui.doors.seen.is_some());
        // The cells drew theirs; asked again it is the same.
        let spot = match gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()) {
            _ if !doors.1 => None,
            Some(slot) => slot.spot.clone(),
            None => Some(super::page_spot(gui)),
        };
        let poll = (gui.app.keep.watch, gui.app.keep_marks_live(), gui.app.keep_marks_worked());
        Stood { recs: land_lookups(gui, jobs), doors, poll, spot }
    }

    /// Two players walk a peer's folders side by side, Files drawn by the
    /// cells in one and by egui in the other, and after every step the copies
    /// stand alike: the same things looked up in the same order, the same
    /// marks kept and the same poll for them, the same visit held, and the
    /// same spot, with its press or without. The walk goes from a folder
    /// that was kept into one that lists and lands, holds a row, takes text
    /// in the filter, has its gate closed while a folder lists, loses its
    /// session and gets it back, and stands on a library's top. What egui
    /// draws from is that spot, under a name of its own, the crumb's
    /// read-only, and a mark for each row on view. Guards a slot that asks for
    /// no marks while a folder lists, or settles the spot before it asks them:
    /// a folder's first frame said how the one before it stood.
    #[cfg(feature = "window")]
    #[test]
    fn a_peers_files_drawn_by_egui_ask_and_keep_what_the_cells_do() {
        use crate::gui::browse::egui_view::{Body, HeadSpot};
        use crate::gui::middle::tests::{FRAME, files_view};
        let _guard = english();
        let mut pair = [None, Some(FRAME)].map(|faces| {
            let mut gui = peer_gui();
            gui.chrome.forced = faces;
            gui
        });
        let jobs = [
            folder_job(JobMark::Kept),
            job(72, "folder:peerlib/boukmanflow/harbour lights", Some("folder"), "running", B, Value::Null),
            job(73, "text:late train verse", None, "done", C, json!({ "copied": { "filepath": "copies/x.mp3" } })),
        ];
        let walk: [(&str, Step); 17] = [
            ("a folder", bouk_folder),
            ("the next frame", |_| {}),
            ("a row held", |gui| key(gui, KeyCode::Down)),
            ("put down", |gui| key(gui, KeyCode::Esc)),
            ("into a folder, which lists", |gui| listing_at(gui, "peerlib/Boukmanflow/Borrowed Tapes")),
            ("which lists still", |_| {}),
            ("it lands", tapes_landed),
            ("the filter takes text", |gui| {
                gui.act(Act::BarFilter);
                key(gui, KeyCode::Char('l'));
            }),
            ("and is cleared", |gui| {
                gui.act(Act::BarClear);
            }),
            ("back, which lists", |gui| listing_at(gui, "peerlib/Boukmanflow")),
            ("the gate closes meanwhile", |gui| gui.app.keep.gate.view.as_mut().unwrap().destination = None),
            ("it lands with the gate closed", bouk_folder),
            ("another folder, its gate closed from the first", |gui| files_at(gui, "peerlib/Color Out", vec![Entry::Parent, dir("peerlib/Color Out/Peer Sessions")])),
            ("no session", |gui| gui.app.connected = false),
            ("the session again", |gui| gui.app.connected = true),
            ("the library's top", |gui| files_at(gui, "peerlib", vec![dir("peerlib/Boukmanflow"), dir("peerlib/Color Out")])),
            ("another room", |gui| {
                gui.act(Act::Nav(super::super::DJ_NAV));
            }),
        ];
        let mut spots = Vec::new();
        for (what, step) in walk {
            for landed in [false, true] {
                let what = format!("{what}, its marks landed {landed}");
                let mut facts = Vec::new();
                for gui in &mut pair {
                    if !landed {
                        step(gui);
                    }
                    facts.push(stood(gui, (100, 30), &jobs));
                }
                let egui = facts.pop().unwrap();
                assert_eq!(Some(&egui), facts.last(), "{what}: egui's, and the cells'");
                let gui = &pair[1];
                let Some(view) = files_view(gui) else {
                    assert_ne!(gui.active, FILES_NAV, "{what}");
                    continue;
                };
                assert_eq!(view.head.is_some(), gui.app.connected, "{what}");
                let Some(head) = view.head else { continue };
                assert!(head.tail, "{what}: read-only");
                let own = egui.spot.as_ref().and_then(super::spot_words).map(|spot| HeadSpot::keep(super::page_id(gui), spot));
                assert_eq!(head.spot, own, "{what}: the slot's own");
                spots.extend(head.spot.map(|spot| spot.words.words));
                if let Body::Rows(rows) = view.body {
                    assert_eq!(rows.marks.len(), rows.visible.min(rows.entries.len()), "{what}: a mark for each row on view");
                }
            }
        }
        spots.dedup();
        assert_eq!(spots, ["keep a copy", "kept", "keep a copy", "kept"], "what the walk met");
    }

    /// The same two players in a peer's other rooms, each drawn by the cells
    /// in one and by egui in the other: Recent, a genre, the Albums room's
    /// wall, a search's songs, an artist's wall and an album's page, each on
    /// its way and landed, with a song and a card held, with the gate closed
    /// and with the session lost and back. After every step the copies stand
    /// alike: the same things looked up in the same order, a page's own copy
    /// first, the same poll and visit, and the same spot, on the album's page
    /// and the artist's wall alone. An album's page says how its own copy
    /// stands from the frame after it is told, and never how the wall before
    /// it stood. Both walls hold fewer albums than either face's page, whose
    /// cards differ in number. Guards a room that asks for no marks, asks for
    /// them while its cells would not, or settles a spot its page does not
    /// have.
    #[cfg(feature = "window")]
    #[test]
    fn a_peers_other_rooms_drawn_by_egui_ask_and_keep_what_the_cells_do() {
        use super::super::GENRES_NAV;
        use crate::api::types::GenreSource;
        use crate::gui::middle::tests::FRAME;
        /// The room at `nav` drilled to `node`, which loads.
        fn asks(gui: &mut Gui, nav: usize, node: LibraryNode) {
            gui.active = nav;
            let asked = gui.app.open_library_node(node, true);
            gui.pend(asked);
        }
        /// What the drill asked for lands.
        fn lands(gui: &mut Gui, data: LibraryData) {
            let (generation, node) = (gui.app.session_gen(), gui.app.library_stack.here().clone());
            apply(gui, Event::Library { generation, dest: Tab::Library, node, data });
        }
        /// "late" searched, its two songs landed and opened.
        fn searched(gui: &mut Gui) {
            gui.act(Act::Nav(SEARCH_NAV));
            for c in "late".chars() {
                key(gui, KeyCode::Char(c));
            }
            key(gui, KeyCode::Enter);
            let hit = |track: &Track| SearchTrack {
                name: track.metadata.title.clone().unwrap_or_default(),
                filepath: track.filepath.clone(),
                metadata: track.metadata.clone(),
                ..Default::default()
            };
            let results = Box::new(SearchResults { title: tapes(None)[1..].iter().map(hit).collect(), ..Default::default() });
            let generation = gui.app.session_gen();
            apply(gui, Event::SearchResults { query: "late".into(), results, generation });
            key(gui, KeyCode::Enter);
        }
        let _guard = english();
        let mut pair = [None, Some(FRAME)].map(|faces| {
            let mut gui = peer_gui();
            gui.chrome.forced = faces;
            gui
        });
        let jobs = [
            job(50, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, Value::Null),
            job(73, "text:late train verse", None, "done", C, json!({ "copied": { "filepath": "copies/x.mp3" } })),
        ];
        // What it is, what brings it, and whether it has rows to look up.
        let walk: [(&str, Step, bool); 17] = [
            ("Recent, on its way", |gui| {
                gui.act(Act::Nav(RECENT_NAV));
            }, false),
            ("Recent", |gui| lands(gui, LibraryData::Tracks(tapes(None))), true),
            ("a song held", |gui| key(gui, KeyCode::Down), false),
            ("a genre, on its way", |gui| asks(gui, GENRES_NAV, LibraryNode::Genre("Boom Bap".into(), GenreSource::default())), false),
            ("a genre", |gui| lands(gui, LibraryData::Tracks(tapes(None))), true),
            ("the Albums wall, on its way", |gui| {
                gui.act(Act::Nav(ALBUMS_NAV));
            }, false),
            ("the Albums wall", |gui| lands(gui, LibraryData::Albums(bouk_wall())), true),
            ("a search's songs", searched, true),
            ("an artist's wall, on its way", |gui| asks(gui, ARTISTS_NAV, LibraryNode::Artist("Boukmanflow".into())), true),
            ("an artist's wall", |gui| lands(gui, LibraryData::Albums(bouk_wall())), true),
            ("a card held", |gui| key(gui, KeyCode::Down), false),
            ("an album, on its way", |gui| asks(gui, ALBUMS_NAV, tapes_node(AlbumCredit::Known("Boukmanflow".into()))), true),
            ("an album", |gui| lands(gui, LibraryData::Tracks(tapes(Some("Boukmanflow")))), true),
            ("its gate closed", |gui| gui.app.keep.gate.view.as_mut().unwrap().destination = None, false),
            ("no session", |gui| gui.app.connected = false, false),
            ("the session again", |gui| gui.app.connected = true, false),
            ("a room with no copies", |gui| {
                gui.act(Act::Nav(super::super::DJ_NAV));
            }, false),
        ];
        let mut spots = Vec::new();
        for (what, step, looks) in walk {
            for landed in [false, true] {
                let what = format!("{what}, its marks landed {landed}");
                let mut facts = Vec::new();
                for gui in &mut pair {
                    if !landed {
                        step(gui);
                    }
                    facts.push(stood(gui, (100, 30), &jobs));
                }
                let egui = facts.pop().unwrap();
                assert_eq!(Some(&egui), facts.last(), "{what}: egui's, and the cells'");
                assert!(!looks || landed || !egui.recs.is_empty(), "{what}: it looks something up");
                let slot = pair[1].middle.mark.as_ref().and_then(|mark| mark.room.as_ref());
                assert_eq!(slot.is_some(), pair[1].active != super::super::DJ_NAV, "{what}: egui draws it");
                let wall = slot.and_then(|slot| slot.wall.as_ref());
                assert!(wall.is_none_or(|page| page.visible.len() == bouk_wall().len()), "{what}: every album on the page");
                let says = egui.spot.as_ref().and_then(super::spot_words).map(|(spot, _)| spot.words);
                let page = what.starts_with("an ") || what.starts_with("a card") || what.starts_with("its gate") || what.starts_with("the session");
                assert!(page || says.is_none(), "{what}: no page, no spot: {says:?}");
                spots.extend(says);
            }
        }
        spots.dedup();
        assert_eq!(spots[..2], ["keep a copy", "copying\u{2026}"], "the artist's wall's word, then the album's copy: {spots:?}");
    }

    /// A peer's folder left and come back to, by the ways that open no other
    /// room: the window made too small for one, Now Playing, a pick's banner
    /// over it, and your own server and back. Drawn by the cells and by egui
    /// the copies stand alike in the folder, away from it and back in it. The
    /// word drawn while the gate was open stays for the visit though the gate
    /// has closed: under the banner it is the same visit, and by the others it
    /// has ended. Guards a visit that egui's slot ends or holds where the
    /// cells' line does not.
    #[cfg(feature = "window")]
    #[test]
    fn a_peers_files_left_and_come_back_to_stand_in_egui_as_in_the_cells() {
        use crate::gui::middle::tests::FRAME;
        use crate::tui::app::Capture;
        fn on(gui: &mut Gui, peer: Option<i64>) {
            let id = peer.map_or(HOST.to_string(), |id| crate::config::peer_identity(HOST, id));
            let (server, token) = (HOST.to_string(), Some("tok".to_string()));
            let session = Session { server: server.clone(), server_id: id.clone(), token, peer: peer.map(|id| (server.clone(), id)), ..Default::default() };
            let moved = gui.app.adopt_server(session, None);
            gui.pend(moved);
            // Your own server takes copies, as `own_gui`'s does.
            let ping = Box::new(Ping { discovery_plugins: peer.is_none(), no_upload: peer.is_none().then_some(false), ..Ping::default() });
            apply(gui, Event::Connected { server, id, username: None, token: None, ping });
            bouk_folder(gui);
        }
        const WHOLE: (u16, u16) = (100, 30);
        /// What it is, the window's size there, the way out and the way
        /// back, and whether it is the same visit after.
        type Away = (&'static str, (u16, u16), Step, Step, bool);
        let ways: [Away; 4] = [
            ("the mini player", (90, 20), |_| {}, |_| {}, false),
            ("Now Playing", WHOLE, |gui| gui.screen = Screen::NowPlaying, |gui| gui.screen = Screen::Library, false),
            ("a pick's banner", WHOLE, |gui| gui.app.capture = Some(Capture::DjSeed), |gui| gui.app.capture = None, true),
            ("your own server", WHOLE, |gui| on(gui, None), |gui| on(gui, Some(B)), false),
        ];
        for (what, size, leave, back, same_visit) in ways {
            for closes in [false, true] {
                let what = format!("{what}, the gate closes: {closes}");
                let [cells, egui] = [None, Some(FRAME)].map(|faces| {
                    let mut gui = peer_gui();
                    gui.chrome.forced = faces;
                    bouk_folder(&mut gui);
                    let mut facts = Vec::new();
                    let mut look = |gui: &mut Gui, size| facts.extend([(); 3].map(|()| stood(gui, size, &[])));
                    look(&mut gui, WHOLE);
                    if closes {
                        gui.app.keep.gate.view.as_mut().unwrap().destination = None;
                    }
                    leave(&mut gui);
                    look(&mut gui, size);
                    back(&mut gui);
                    look(&mut gui, WHOLE);
                    facts
                });
                assert_eq!(cells, egui, "{what}: the cells', and egui's");
                let word = |at: usize| egui[at].spot.as_ref().is_some_and(|page| page.planned.is_some());
                assert!(word(2), "{what}: the word before");
                assert_eq!(word(5), same_visit, "{what}: and away");
                assert_eq!(word(8), same_visit || !closes, "{what}: and back");
            }
        }
    }

    /// The marks the rows of a peer's folder wear are egui's to draw from:
    /// the rows on view alone, the top one's first, however far the folder is
    /// scrolled, and a scroll asks for them a block at a time. Guards marks
    /// told from the folder's top, a row's worn by the one it scrolled to.
    #[cfg(feature = "window")]
    #[test]
    fn egui_wears_the_marks_of_the_rows_on_view_and_a_scroll_asks_them_by_the_block() {
        use crate::gui::browse::egui_view::Body;
        use crate::gui::middle::tests::{FRAME, files_view};
        let _guard = english();
        let mut gui = peer_gui();
        gui.chrome.forced = Some(FRAME);
        let path = |i: usize| format!("peerlib/Boukmanflow/Big/{i:03}");
        files_at(&mut gui, "peerlib/Boukmanflow/Big", std::iter::once(Entry::Parent).chain((0..300).map(|i| dir(&path(i)))).collect());
        let kept = |i: usize| i.is_multiple_of(7);
        let jobs: Vec<PluginJob> = (0..300)
            .filter(|i| kept(*i))
            .map(|i| job(100 + i as i64, &format!("folder:{}", path(i).to_lowercase()), Some("folder"), "running", B, Value::Null))
            .collect();
        let (mut sent, mut tops) = (0, std::collections::BTreeSet::new());
        for _ in 0..301 {
            draw(&mut gui);
            sent += gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))).count();
            land_lookups(&mut gui, &jobs);
            let Some(Body::Rows(rows)) = files_view(&gui).map(|view| view.body) else { panic!("its rows") };
            let want: Vec<Option<JobMark>> = (rows.first..rows.entries.len().min(rows.first + rows.visible))
                .map(|at| (at > 0 && kept(at - 1)).then_some(JobMark::Copying))
                .collect();
            assert_eq!(rows.marks, want, "from row {}", rows.first);
            tops.insert(rows.first);
            key(&mut gui, KeyCode::Down);
        }
        assert!(tops.len() > 250, "scrolled to the end: {}", tops.len());
        assert!(sent <= 5, "{sent} lookups for 300 rows");
    }

    /// On the user's own server egui's Files asks nothing of the copies and
    /// keeps nothing for them: no lookup, no holder, no visit, and no spot but
    /// Add from YouTube's, with its rows up, while a folder lists, with a row
    /// held and with no session; nor does a peer's with no session. Guards
    /// lookups the own server never answered for its own songs.
    #[cfg(feature = "window")]
    #[test]
    fn on_your_own_server_egui_asks_nothing_of_the_copies() {
        use crate::gui::browse::egui_view::Body;
        use crate::gui::middle::tests::{FRAME, files_view};
        let _guard = english();
        let still = |gui: &mut Gui, what: &str| {
            for _ in 0..2 {
                draw(gui);
                let view = files_view(gui).unwrap_or_else(|| panic!("{what}: egui draws it"));
                assert!(view.head.is_none_or(|head| !head.tail && head.spot.is_none_or(|spot| spot.id == egui::Id::new("library-files-door"))), "{what}");
                assert!(!matches!(view.body, Body::Rows(rows) if !rows.marks.is_empty()), "{what}: no marks");
                let slot = gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()).expect("the slot");
                assert_eq!(slot.spot, None, "{what}");
                assert_eq!((gui.doors.asked, gui.doors.spotted, gui.doors.latched, gui.doors.seen), (false, false, None, None), "{what}");
                assert_eq!((gui.app.keep.watch, gui.app.keep_marks_worked()), (KeepWatch::Away, 0), "{what}");
                assert!(!gui.pending.iter().any(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))), "{what}: {:?}", gui.pending);
            }
        };
        let mut gui = own_gui();
        gui.chrome.forced = Some(FRAME);
        bouk_folder(&mut gui);
        still(&mut gui, "its rows up");
        key(&mut gui, KeyCode::Down);
        still(&mut gui, "a row held");
        listing_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes");
        still(&mut gui, "a folder lists");
        tapes_landed(&mut gui);
        still(&mut gui, "its songs");
        gui.app.connected = false;
        still(&mut gui, "no session");
        let mut gui = peer_gui();
        gui.chrome.forced = Some(FRAME);
        bouk_folder(&mut gui);
        gui.app.connected = false;
        still(&mut gui, "a peer's, no session");
    }
}
