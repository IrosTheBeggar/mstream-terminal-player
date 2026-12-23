//! The GUI's own chrome drawn by egui in its window: the top strip (row 0,
//! its tooltips and the server menu), the transport bar, quick config, the
//! Library's frame (the nav, an armed pick's banner and the queue panel
//! round the room, and the room too where it is Files, whoever's server is
//! browsed, or, on the session's own server, a list room, a wall of covers,
//! an album's page or Search; src/gui/middle.rs), the scrim under a modal
//! that dims the window, and the modal layer (the track sheet and its layers
//! on every screen, src/gui/actions/egui_view.rs, and the empty queue's
//! Recently played list, src/gui/dj/egui_view.rs), on the panel's chrome
//! layer (window/panel.rs), whose screen is the whole window and whose one pass runs at the very end
//! of the frame's draw, once the cells have registered everything that
//! stands over it.
//!
//! The Gui's state stays the model, and the keys never reach egui. Each
//! part draws from the view its cells face draws from (`strip::view`,
//! `servers::menu_view`, `bar::layout`, `quick::view`, `middle::view`), and
//! what a press on it does is what a press on its cells does, through the
//! same path:
//!
//! - the strip, the Library's frame, the popups and the modal layer take
//!   the pointer in egui, but only on the cells the cells' registry leaves
//!   them ([`claims`]): a part's slot in the cells' draw order is marked as
//!   the frame draws (`kit::Mark`), and whatever the cells registered after
//!   that mark — a modal's guard, a whole-screen catcher, a dialog's
//!   backdrop, a room's control that reaches over the nav — keeps its
//!   cells. A press the chrome takes runs the cells' press preamble, then
//!   its act through `Gui::act`, after the frame's draw ([`after_draw`]).
//!   The Library's frame also takes the right presses on its cells, except
//!   under a popup; one runs as a right press in cells does, its preamble
//!   first, then its act only while no modal is up. What a held press does
//!   as the pointer moves (a grip's drag, a thumb's) runs last.
//! - the bar takes no pointer at all: the cells draw and register it as
//!   always, then blank its rows, and egui paints the very layout they
//!   registered, lit from what the registry says the pointer is over while
//!   the pointer is in the window ([`bar_hot`]).
//!
//! Each part's paint is cut around the overlays the cells registered after
//! its slot ([`holes`]), so a modal stays over the bar and the menu stays
//! over a layer the cells draw under it. While a modal that dims the window
//! is up (`Gui::dims_the_window`), the pass lays the scrim over the whole
//! window, strip, bar and frame included, under the popups: paint alone,
//! which claims nothing, cut round what the cells registered from the modal
//! layers' mark on, so each cells modal, what stacks on it and the rows the
//! scrim spares stand bright.
//!
//! The modal layer has its slots in the cells' draw order where the cells
//! would draw it: the track sheet's among the modals
//! (`actions::sheet_slot`), Recently played's among the DJ's layers
//! (`dj::recent_slot`). Each keeps its cells draw's duties and registers
//! nothing, and the chrome marks it. While a window of the layer stands it
//! holds the whole grid less what the cells stacked over its slot (the
//! quit's gate's buttons), as a popup holds it: the strip, the popups and
//! the frame claim nothing and light nothing under it, and the page hears
//! none of the pointer. Its presses are its own by the point each came down
//! on, as the frame's are, a press off a window closing it and one on its
//! frame doing nothing; its windows are cut round what stands over them and
//! round the rows the scrim spares. The keys and the wheel stay the GUI's.
//!
//! Where there is no window yet, it has no size, or `MSTREAM_WINDOW_CELLS=1`
//! set the panel aside, the cells draw every part as they always have
//! ([`faces`]), the sheet and Recently played among them, and nothing dims.

use std::time::Instant;

use egui::{Align, Layout, UiBuilder};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};

use super::actions::egui_view::{SheetCx, SheetViewOf};
use super::bar::{self, BarLayout, BarView, Now};
use super::cover::egui_view::{Sharpener, Want};
use super::dj::RecentView;
use super::dj::quick::{self, QuickView};
use super::middle::egui_view::{FrameCtx, FrameView};
use super::servers::{self, MenuView};
use super::strip::{self, StripView};
use super::window::panel::{Cells, Claims, Part};
use super::window::studio::{self, Pal};
use super::{Act, Faces, Gui, Screen, actions, albums, device, dj, keep, middle};
use crate::kit::Mark;

/// The chrome's state on the Gui: where the cells would have drawn each
/// part this frame, what its pass claims of the pointer, and what the pass
/// took that the frame's duties still have to apply.
#[derive(Default)]
pub(crate) struct ChromeUi {
    /// The registry where the strip would have drawn, and whether the
    /// pointer stood then (the Library's modals stash it for the screen).
    strip: Option<(Mark, bool)>,
    /// The bar's registrations this frame, and the layout they registered.
    bar: Option<BarMark>,
    /// The registry at the server menu's slot, and at quick config's, while
    /// each is up.
    menu: Option<Mark>,
    quick: Option<Mark>,
    /// The registry where the modal layers begin, after the bar and before
    /// the first modal: what the cells register from there on stands over
    /// the scrim.
    layers: Option<Mark>,
    /// The registry at the track sheet's slot and at the empty queue's
    /// Recently played list's, while egui draws each.
    sheet: Option<Mark>,
    recent: Option<Mark>,
    /// The presses the chrome's passes took since the frame's duties last
    /// ran, each at its cell with the act a face reported for it.
    pub(super) presses: Vec<(Position, Option<Act>)>,
    /// The right presses they took on the Library's frame since then, each at
    /// its cell with the act a face reported for it (a queue item's sheet).
    pub(super) contexts: Vec<(Position, Option<Act>)>,
    /// What a press held on the Library's frame did since then as the pointer
    /// moved, and the release that ended it: the items a grip was dragged
    /// over and its drop, a thumb's scroll.
    pub(super) acts: Vec<Act>,
    /// The pointer is over something of the chrome's that a press works.
    pub(super) hand: bool,
    /// What the last pass claimed of the pointer.
    pub(super) claims: Claims,
    /// The bar's control the pointer is over, as the last frame lit it.
    pub(super) hot: Option<(Rect, Act)>,
    /// The chrome's items in cells, in the order they stack, for the
    /// script's dumps (`GuiFace::hit_debug`).
    pub(super) spots: Vec<(Rect, Act)>,
    /// When the last key came: no tooltip of the chrome's shows in the
    /// dwell after one.
    pub(super) key_at: Option<Instant>,
    /// Whether this frame reached the chrome's host, whether the frame before
    /// did not (the mini player, which returns before it), and whether there
    /// was a frame before.
    hosted: bool,
    back: bool,
    drew: bool,
    /// The parts egui draws, whatever the window, for the tests.
    #[cfg(test)]
    pub(super) forced: Option<Faces>,
}

/// The bar as the cells registered it this frame.
pub(super) struct BarMark {
    pub before: Mark,
    pub after: Mark,
    /// The pointer stood as the bar drew (no modal had stashed it).
    pub pointer: bool,
    pub layout: BarLayout,
}

impl ChromeUi {
    /// A frame begins to draw: the last one's marks, items, claims, lit
    /// control and hand are gone, so a frame that draws no chrome (the mini
    /// player, which returns before the host) claims nothing of the pointer
    /// and leaves the hand and the script's dumps to the cells. The presses,
    /// the right presses and a held press's acts wait for the frame's duties.
    pub(super) fn begin_frame(&mut self) {
        self.strip = None;
        self.bar = None;
        self.menu = None;
        self.quick = None;
        self.layers = None;
        self.sheet = None;
        self.recent = None;
        self.spots.clear();
        self.hand = false;
        self.claims = Claims::default();
        self.hot = None;
        let hosted = std::mem::take(&mut self.hosted);
        self.back = std::mem::replace(&mut self.drew, true) && !hosted;
    }
}

/// Which of the chrome's parts egui draws this frame: every one, once the
/// window's panel would run a pass (a window attached, of some size); none
/// without a panel, which `MSTREAM_WINDOW_CELLS=1` sets aside. The strip
/// covers its tooltips and the server menu, the Library's frame a room that
/// has a face of its own (Files, whoever's server is browsed; the six list
/// rooms, the walls and the album's page, and Search, on the session's own
/// server); the scrim lies
/// under a modal that dims the window; the modal layer is the track sheet and
/// its layers and the empty queue's Recently played list. A test may force any
/// of them.
pub(super) fn faces(gui: &Gui) -> Faces {
    #[cfg(test)]
    if let Some(forced) = gui.chrome.forced {
        return forced;
    }
    let ready = gui.panel.as_ref().is_some_and(|panel| panel.ready());
    Faces { strip: ready, bar: ready, quick: ready, middle: ready, room: ready, scrim: ready, layers: ready }
}

/// The strip's slot in the cells' draw order, where egui draws it instead.
pub(super) fn strip_mark(gui: &mut Gui) {
    gui.chrome.strip = Some((gui.ui.mark(), gui.ui.pointer.is_some()));
}

/// The bar's registrations, from `before` to now, and the layout the cells
/// drew and registered; `pointer` whether the pointer stood as it drew.
pub(super) fn bar_mark(gui: &mut Gui, before: Mark, pointer: bool, layout: BarLayout) {
    gui.chrome.bar = Some(BarMark { before, after: gui.ui.mark(), pointer, layout });
}

/// The server menu's slot, where the cells would draw the dropdown.
pub(super) fn menu_mark(gui: &mut Gui) {
    gui.chrome.menu = gui.servers.drop_open.then(|| gui.ui.mark());
}

/// Quick config's slot among the DJ's layers. While it is up it has the keys,
/// so the caret of a field beneath is nobody's, as under the cells' popover.
pub(super) fn quick_mark(gui: &mut Gui) {
    gui.chrome.quick = gui.dj.quick.is_some().then(|| gui.ui.mark());
    if gui.chrome.quick.is_some() {
        gui.ui.modal_over();
    }
}

/// Where the modal layers begin in the cells' draw order: after the screen,
/// the tips row and the bar, before the first modal. Every modal registers
/// its window after it, and nothing of the screen beneath does.
pub(super) fn layers_mark(gui: &mut Gui) {
    gui.chrome.layers = Some(gui.ui.mark());
}

/// The track sheet's slot among the modals, where egui draws it and its
/// layers instead.
pub(super) fn sheet_mark(gui: &mut Gui) {
    gui.chrome.sheet = Some(gui.ui.mark());
}

/// The empty queue's Recently played list's slot among the DJ's layers,
/// where egui draws it instead. It stands, and has the keys, so the caret of a
/// field beneath is nobody's.
pub(super) fn recent_mark(gui: &mut Gui) {
    gui.chrome.recent = Some(gui.ui.mark());
    gui.ui.modal_over();
}

/// What of the grid a primary press is the chrome's, by part.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Live {
    /// Row 0 less what the cells laid over it after the strip's slot.
    pub strip: Vec<Rect>,
    /// While a popup is up, the grid less what the cells stacked over it.
    pub popup: Vec<Rect>,
    /// The parts of the Library's frame, an egui room among them, each less
    /// what the cells laid over it after its slot (a room's control that
    /// reaches into the nav or the banner counts); none while a popup is up.
    /// A right press there is the chrome's too.
    pub middle: Vec<Rect>,
    /// While the modal layer egui draws stands (the track sheet and its
    /// layers, Recently played), the grid less what the cells stacked over
    /// its slot (the quit's gate's buttons). Nothing else of the chrome's
    /// is live then: the strip, the popups and the frame lie under it.
    pub layer: Vec<Rect>,
}

/// Where the chrome takes the pointer this frame, read off the registry at
/// the frame's end ([`Live`]): during an MP3 write nothing (the MP3 tab
/// holds every press, and the cells' strip registers nothing); where a
/// layer dropped the registries since a part's slot, nothing of that part
/// (the cells' part would be gone with them); else the part's cells less
/// those of every click registered after its slot.
pub(super) fn live(gui: &Gui, grid: Rect) -> Live {
    live_with(gui, grid, device::writing(gui))
}

fn live_with(gui: &Gui, grid: Rect, writing: bool) -> Live {
    let mut live = Live::default();
    if writing {
        return live;
    }
    let after = |mark: Mark| gui.ui.clicks_since(mark).iter().map(|(rect, _)| *rect).collect::<Vec<Rect>>();
    let faces = gui.faces;
    if let Some((mark, _)) = gui.chrome.strip.filter(|(mark, _)| faces.strip && gui.ui.kept(*mark)) {
        let row = Rect { x: grid.x, y: grid.y, width: grid.width, height: 1.min(grid.height) };
        live.strip = cut(row, &after(mark));
    }
    let popups = [
        (faces.strip && gui.servers.drop_open, gui.chrome.menu),
        (faces.quick && gui.dj.quick.is_some(), gui.chrome.quick),
    ];
    for (up, mark) in popups {
        if let Some(mark) = mark.filter(|mark| up && gui.ui.kept(*mark)) {
            live.popup.extend(cut(grid, &after(mark)));
        }
    }
    // The modal layer registers nothing in cells, so the strip's row 0 and an
    // open popup's grid would stay theirs under it: the layer takes them.
    let layers = [
        (faces.layers && actions::modal_open(gui), gui.chrome.sheet),
        (faces.layers && faces.middle && gui.dj.recent.is_some(), gui.chrome.recent),
    ];
    for (up, mark) in layers {
        if let Some(mark) = mark.filter(|mark| up && gui.ui.kept(*mark)) {
            live.layer.extend(cut(grid, &after(mark)));
        }
    }
    if !live.layer.is_empty() {
        live.strip.clear();
        live.popup.clear();
    }
    if faces.middle
        && live.popup.is_empty()
        && live.layer.is_empty()
        && let Some(frame) = gui.middle.mark.as_ref().filter(|frame| gui.ui.kept(frame.mark))
    {
        let over = after(frame.mark);
        live.middle = frame.parts.before_the_queue().flat_map(|part| cut(part, &over)).collect();
        if let (Some(part), Some(from)) = (frame.parts.queue, frame.queue_from) {
            live.middle.extend(cut(part, &after(from)));
        }
    }
    live
}

/// [`live`] as the panel's router holds it. Right presses are the chrome's on
/// the Library's frame alone. The modal layer holds the pointer as a popup
/// does: the page layer hears none of it, and the hand is the chrome's.
pub(super) fn claims(live: &Live) -> Claims {
    Claims {
        live: live.strip.iter().chain(&live.popup).chain(&live.middle).chain(&live.layer).copied().collect(),
        context: live.middle.clone(),
        popup: !live.popup.is_empty() || !live.layer.is_empty(),
    }
}

/// `rect` less every one of `over`: the pieces of it nothing covers.
fn cut(rect: Rect, over: &[Rect]) -> Vec<Rect> {
    let mut pieces = vec![rect];
    for hole in over {
        let mut next = Vec::with_capacity(pieces.len() + 3);
        for piece in pieces {
            let cut = piece.intersection(*hole);
            if cut.is_empty() {
                next.push(piece);
                continue;
            }
            let band = |x: u16, y: u16, right: u16, bottom: u16| Rect { x, y, width: right - x, height: bottom - y };
            if cut.y > piece.y {
                next.push(band(piece.x, piece.y, piece.right(), cut.y));
            }
            if cut.bottom() < piece.bottom() {
                next.push(band(piece.x, cut.bottom(), piece.right(), piece.bottom()));
            }
            if cut.x > piece.x {
                next.push(band(piece.x, cut.y, cut.x, cut.bottom()));
            }
            if cut.right() < piece.right() {
                next.push(band(cut.right(), cut.y, piece.right(), cut.bottom()));
            }
        }
        pieces = next;
    }
    pieces
}

/// The bar's control the pointer is over, which lights: the topmost click
/// under the pointer, when the bar registered it and nothing the cells drew
/// after covers it there; none while a popup holds the pointer, where the
/// pointer did not stand as the bar drew (a modal stashed it), where a
/// layer dropped the registries since, or once the pointer has left the
/// window. The cells' pointer never hears it go (the terminal's rule); the
/// panel does, as egui does for the strip and the frame beside the bar. The
/// bar's presses need nothing of this: they are the cells registry's.
pub(super) fn bar_hot(gui: &Gui, claims: &Claims) -> Option<(Rect, Act)> {
    if claims.popup || gui.panel.as_ref().is_some_and(|panel| panel.pointer_left()) {
        return None;
    }
    let mark = gui.chrome.bar.as_ref().filter(|mark| mark.pointer)?;
    gui.ui.hit_between(gui.ui.pointer?, mark.before, mark.after)
}

/// The cells each part's paint is cut out of: what the cells registered
/// over it after its slot (a hole each), and for paint in no part every
/// overlay of the frame. Tooltips take none: the cells draw theirs last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Holes {
    pub strip: Vec<Rect>,
    pub bar: Vec<Rect>,
    pub menu: Vec<Rect>,
    pub quick: Vec<Rect>,
    /// The Library's nav and banner, and a room egui draws: round a cells
    /// room's controls that reach into the nav or the banner too.
    pub middle: Vec<Rect>,
    /// The Library's queue panel, whose slot comes after the room.
    pub queue: Vec<Rect>,
    pub every: Vec<Rect>,
    /// The scrim's, while it stands: the windows the cells registered since
    /// the modal layers' mark (a band given as its window, so the band's
    /// blank ground dims), and the rows it spares, Peer recs' band row while
    /// the band stands there and the window's last row while it carries the
    /// tips or the quit's countdown.
    pub scrim: Vec<Rect>,
    /// Every window's of the modal layer egui draws, while it stands: what
    /// the cells registered over its slot (the quit's gate, a tooltip), and
    /// while the scrim stands the rows it spares, so no window's frame or
    /// shadow lands on them.
    pub layer: Vec<Rect>,
}

/// This frame's [`Holes`]: the overlays registered after each part's slot.
/// A room's control that reaches into the Library's nav or banner is no
/// overlay, so those are also cut round the copies their slot kept of them.
/// While a quit waits for a sync's save the cells write the countdown on the
/// grid's last row (the bar's bottom row with key hints off), so the bar is
/// cut round it too. The scrim has holes only where it stands
/// ([`scrim_holes`]), the modal layer only where egui draws it
/// ([`layer_holes`]).
pub(super) fn holes(gui: &Gui, grid: Rect) -> Holes {
    let since = |mark: Option<Mark>| mark.map(|mark| gui.ui.overlays_since(mark).to_vec()).unwrap_or_default();
    let frame = gui.middle.mark.as_ref();
    let mut holes = Holes {
        strip: since(gui.chrome.strip.map(|(mark, _)| mark)),
        bar: since(gui.chrome.bar.as_ref().map(|mark| mark.after)),
        menu: since(gui.chrome.menu),
        quick: since(gui.chrome.quick),
        middle: since(frame.map(|frame| frame.mark)),
        queue: since(frame.and_then(|frame| frame.queue_from)),
        every: since(Some(Mark::default())),
        scrim: scrim_holes(gui, grid),
        layer: layer_holes(gui, grid),
    };
    if let Some(frame) = frame {
        holes.middle.extend(&frame.spill);
    }
    if device::quit_words(gui).is_some() && grid.height > 0 {
        let row = Rect { x: grid.x + 1, y: grid.bottom() - 1, width: grid.width.saturating_sub(2), height: 1 };
        holes.bar.push(row);
        holes.every.push(row);
    }
    holes
}

/// What stands bright under the scrim, where it stands this frame (the face
/// on, a modal that dims up): each window the cells registered from the
/// modal layers' mark on, a modal's, a layer's or a list's over it, the
/// quit's gate, a modal's own tooltip; Peer recs' band row while the band
/// stands there and no modal laid over it, so a clip is never out of sight
/// of its attribution; and the window's last row while it carries the open
/// modal's keys (the tips row) or the quit's countdown, which read as dead
/// dimmed. Nothing where the scrim does not stand.
fn scrim_holes(gui: &Gui, grid: Rect) -> Vec<Rect> {
    let Some(mark) = scrim_mark(gui) else { return Vec::new() };
    let mut holes = gui.ui.windows_since(mark);
    holes.extend(spared(gui, grid, mark));
    holes
}

/// The modal layers' mark, where the scrim stands this frame: its face on,
/// a modal that dims the window up.
fn scrim_mark(gui: &Gui) -> Option<Mark> {
    let stands = gui.faces.scrim && gui.dims_the_window();
    gui.chrome.layers.filter(|_| stands)
}

/// The rows the scrim spares, the modal layers beginning at `mark`: Peer
/// recs' band row while the band stands there, less what a modal laid over
/// it, and the window's last row while it carries the tips or the
/// countdown.
fn spared(gui: &Gui, grid: Rect, mark: Mark) -> Vec<Rect> {
    let mut rows = Vec::new();
    if let Some((row, true)) = gui.peer_recs.band_row {
        rows.extend(cut(row, gui.ui.overlays_since(mark)));
    }
    let last = device::quit_words(gui).is_some() || gui.footer() || gui.screen == Screen::Device;
    if last && grid.height > 0 {
        rows.push(Rect { x: grid.x, y: grid.bottom() - 1, width: grid.width, height: 1 });
    }
    rows
}

/// What every window of the modal layer egui draws is cut round (D-S3-7),
/// where egui draws it this frame: the overlays the cells registered from
/// its slot on, the quit's gate and a tooltip of theirs, which stand over
/// it; and while the scrim stands the rows it spares, so no window's frame
/// or shadow lands on Peer recs' band or on the tips row.
fn layer_holes(gui: &Gui, grid: Rect) -> Vec<Rect> {
    let Some(slot) = gui.chrome.sheet.or(gui.chrome.recent).filter(|_| gui.faces.layers) else { return Vec::new() };
    let mut holes = gui.ui.overlays_since(slot).to_vec();
    if let Some(mark) = scrim_mark(gui) {
        holes.extend(spared(gui, grid, mark));
    }
    holes
}

/// What the chrome's pass draws from: each part's view while egui draws
/// it, where a press is the chrome's, and what is cut out of each part.
pub(super) struct Views<'a> {
    pub strip: Option<StripView>,
    pub menu: Option<MenuView>,
    pub bar: Option<(BarView<'a>, &'a BarLayout)>,
    pub hot: Option<(Rect, Act)>,
    pub quick: Option<QuickView>,
    /// The Library's frame, while it is egui's and the Library is up.
    pub middle: Option<FrameView<'a>>,
    pub live: Live,
    /// The strip lights under the pointer: the pointer stood as the cells
    /// would have drawn it, and no popup holds it.
    pub hover: bool,
    /// The Library's frame lights under the pointer (`middle::lit`).
    pub lit: bool,
    /// The scrim stands this pass: its face on and a modal up that dims the
    /// window.
    pub dims: bool,
    /// The track sheet and what stands over it, while egui draws them and
    /// their slot laid them out this frame.
    pub sheet: Option<SheetViewOf<'a>>,
    /// The empty queue's Recently played list, while egui draws it and its
    /// slot was marked this frame.
    pub recent: Option<RecentView<'a>>,
    /// A queue item is dragged by its grip, which any release ends.
    pub dragging: bool,
    /// The frame before drew no chrome (the mini player had the window): a
    /// press held since then did nothing on the Library's frame.
    pub back: bool,
    /// The time since the last key.
    pub since_key: Option<std::time::Duration>,
    pub holes: Holes,
    /// Where a cover larger than its thumbnail finds its sharper copy.
    pub sharper: Option<&'a dyn Sharpener>,
}

/// What a pass of the chrome gave. egui may run a pass twice; both runs are
/// drawn into this one report. Only the first run hears the pass's events, so
/// each run adds what it heard: the presses, each with the act a face
/// reported for it, and on the Library's frame the right presses and what a
/// held press did. The rest describes the screen and is the last run's: the
/// items, the menu's scroll, the parts of the paint, how long until a tooltip
/// is due, the empty queue's Recently played chip, the foot of the caret of
/// the room's open filter and of the picker's New playlist field, where
/// Open elsewhere's list stood, and the covers the room wants sharper.
#[derive(Default)]
pub(super) struct Out {
    pub presses: Vec<(egui::Pos2, Option<Act>)>,
    pub contexts: Vec<(egui::Pos2, Option<Act>)>,
    pub plain: Vec<Act>,
    pub spots: Vec<(egui::Rect, Act)>,
    pub scroll: Option<usize>,
    pub parts: Vec<Part>,
    pub wake: Option<std::time::Duration>,
    pub recent_chip: Option<egui::Rect>,
    pub caret: Option<egui::Pos2>,
    pub name_caret: Option<egui::Pos2>,
    pub links_at: Option<egui::Rect>,
    pub wants: Vec<Want>,
}

/// The pass's body on `ui`, the whole window: the strip in row 0, the bar
/// in its rows and the Library's frame in its parts, each in a child clipped
/// to its cells on the ground, the scrim over all three while a modal dims
/// the window, then the modal layer egui draws, the empty queue's Recently
/// played list under the open popup and the track sheet over it. The
/// presses are read off the pass's events first (`studio::pass_presses`),
/// as a tap's press and release may come in one pass. Each is paired with
/// the act a face reported for it, or with none where it pressed nothing: a
/// gap of row 0, a popup's frame, the ground of the Library's frame, a
/// window's frame, the scrim. The Library's frame and the modal layer say
/// which presses are their own, by the point each came down on; the other
/// parts' acts go to the other presses in turn. Testable without a window:
/// a test runs it in `Context::run_ui`.
pub(super) fn draw(ui: &mut egui::Ui, cells: Cells, views: &Views, out: &mut Out) {
    out.spots.clear();
    out.parts.clear();
    out.scroll = None;
    out.wake = None;
    out.recent_chip = None;
    out.caret = None;
    out.name_caret = None;
    out.links_at = None;
    out.wants.clear();
    let presses = studio::pass_presses(ui);
    let pal = Pal::now();
    studio::style_once(ui.ctx(), &pal);
    studio::dwell(ui.ctx());
    let points = |rects: &[Rect]| rects.iter().map(|rect| cells.rect(*rect)).collect::<Vec<egui::Rect>>();
    let holes = |rects: &[Rect]| rects.iter().map(|rect| cells.hole(*rect)).collect::<Vec<egui::Rect>>();
    let mut acts: Vec<Act> = Vec::new();
    let mut framed: Vec<(egui::Pos2, Option<Act>)> = Vec::new();
    if let Some(view) = &views.strip {
        let rect = cells.rect(Rect { x: cells.grid.x, y: cells.grid.y, width: cells.grid.width, height: 1 });
        let mut part = part_ui(ui, rect, "chrome-strip");
        let live = points(&views.live.strip);
        let cx = strip::egui_view::StripCtx { cells, live: &live, hover: views.hover, since_key: views.since_key, pal: &pal };
        let shown = strip::egui_view::show(&mut part, view, &cx);
        out.parts.push(Part { rect, holes: holes(&views.holes.strip) });
        if let Some(tip) = shown.tip {
            out.parts.push(Part { rect: tip, holes: Vec::new() });
        }
        out.wake = shown.wake;
        out.spots.extend(shown.items);
        acts.extend(shown.act);
    }
    if let Some((view, layout)) = &views.bar {
        let rect = cells.rect(layout.rect);
        let mut part = part_ui(ui, rect, "chrome-bar");
        let cx = bar::egui_view::BarCtx { cells, hot: views.hot.clone(), pal: &pal };
        bar::egui_view::show(&mut part, view, layout, &cx);
        out.parts.push(Part { rect, holes: holes(&views.holes.bar) });
    }
    if let Some(view) = &views.middle {
        let live = points(&views.live.middle);
        let (cuts, queue_cuts) = (holes(&views.holes.middle), holes(&views.holes.queue));
        let cx = FrameCtx {
            cells,
            live: &live,
            holes: &cuts,
            queue_holes: &queue_cuts,
            lit: views.lit,
            since_key: views.since_key,
            sharper: views.sharper,
            pal: &pal,
        };
        let shown = middle::egui_view::show(ui, view, &cx);
        out.parts.extend(shown.parts);
        out.wake = out.wake.into_iter().chain(shown.wake).min();
        out.spots.extend(shown.spots);
        out.contexts.extend(shown.contexts);
        // Back from the mini player the pass hears what the hand did there,
        // and its release: the release alone counts, below.
        if !views.back {
            out.plain.extend(shown.plain);
        }
        out.recent_chip = shown.recent_chip;
        out.caret = shown.caret;
        out.wants = shown.wants;
        framed = shown.presses;
    }
    // A wall's covers keep their textures no longer than its page is up: here
    // they are let go in a pass of any screen.
    albums::egui_view::keep_covers(ui.ctx(), views.middle.as_ref().map_or(0, FrameView::cards));
    // The scrim, a part of its own over the whole window, painted through a
    // clip of exactly the window: the root's clip is the screen rounded to a
    // 32nd of a point, which can stand past the window by more than a part
    // allows (`panel::holed`), and the scrim's paint would then be cut round
    // every overlay, its band left bright and its spared rows dimmed. It
    // takes no press: each cells modal's own catcher has them all.
    if views.dims {
        ui.painter().with_clip_rect(cells.points).rect_filled(cells.points, 0.0, studio::SCRIM);
        out.parts.push(Part { rect: cells.points, holes: holes(&views.holes.scrim) });
    }
    // The modal layer's presses are the frame's way: each where it came down,
    // with the act taken there or none (a window's frame), paired by point.
    let layer = points(&views.live.layer);
    let layer_holes = holes(&views.holes.layer);
    // The empty queue's Recently played list hangs from the chip this very
    // pass drew.
    if let (Some(view), Some(chip), Some(frame)) = (&views.recent, out.recent_chip, &views.middle) {
        let bar_top = cells.rect(Rect { x: cells.grid.x, y: frame.bar_top, width: 1, height: 1 }).min.y;
        let cx = dj::egui_view::RecentCx { cells, live: &layer, holes: &layer_holes, chip, bar_top, pal: &pal };
        let shown = dj::egui_view::show(ui, view, &cx);
        out.parts.extend(shown.part);
        out.wake = out.wake.into_iter().chain(shown.wake).min();
        out.spots.extend(shown.spots);
        framed.extend(shown.presses);
    }
    let live = points(&views.live.popup);
    if let Some(view) = &views.menu {
        let cx = strip::egui_view::MenuCtx { cells, live: &live, pal: &pal };
        let shown = strip::egui_view::menu(ui, view, &cx);
        if let Some(frame) = shown.frame {
            out.parts.push(Part { rect: frame, holes: holes(&views.holes.menu) });
        }
        out.scroll = shown.scroll;
        out.spots.extend(shown.items);
        acts.extend(shown.act);
    }
    if let Some(view) = &views.quick {
        let cx = quick::egui_view::QuickCtx { cells, live: &live, pal: &pal };
        let shown = quick::egui_view::show(ui, view, &cx);
        if let Some(frame) = shown.frame {
            out.parts.push(Part { rect: frame, holes: holes(&views.holes.quick) });
        }
        out.spots.extend(shown.items);
        acts.extend(shown.act);
    }
    // The track sheet and its layers, over everything but the tooltips.
    if let Some(view) = &views.sheet {
        let cx = SheetCx { cells, live: &layer, holes: &layer_holes, since_key: views.since_key, pal: &pal };
        let shown = actions::egui_view::show(ui, view, &cx);
        out.parts.extend(shown.parts);
        out.wake = out.wake.into_iter().chain(shown.wake).min();
        out.spots.extend(shown.spots);
        // A thumb held into the mini player and back moves nothing, as the
        // frame's.
        if !views.back {
            out.plain.extend(shown.plain);
        }
        out.name_caret = shown.name_caret;
        out.links_at = shown.links_at;
        framed.extend(shown.presses);
    }
    // A release ends a grip's drag: one that was on, or one that a press of
    // this same pass begins. If the button is down again as the pass ends, a
    // press came after the release: that press ends the old drag, and may
    // begin a new one, which must stand.
    let up = !ui.input(|i| i.pointer.primary_down());
    if (views.dragging || !presses.is_empty()) && up && studio::pass_released(ui, egui::PointerButton::Primary) {
        out.plain.push(Act::QueueDrop);
    }
    let mut acts = acts.into_iter();
    out.presses.extend(presses.into_iter().map(|at| {
        let own = framed.iter().position(|(pos, _)| *pos == at).map(|k| framed.remove(k).1);
        (at, own.unwrap_or_else(|| acts.next()))
    }));
}

/// A part's child of `ui` over `rect`, clipped to it, on the ground.
pub(super) fn part_ui(ui: &mut egui::Ui, rect: egui::Rect, salt: &str) -> egui::Ui {
    let mut part = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect).layout(Layout::top_down(Align::Min)));
    part.set_clip_rect(rect.intersect(ui.clip_rect()));
    let _ = studio::begin(&part);
    part
}

/// `rect`, in points, as the cells it covers.
fn cells_of(cells: Cells, rect: egui::Rect) -> Rect {
    let first = cells.under(rect.min);
    let last = cells.under(rect.max - egui::vec2(0.01, 0.01));
    Rect { x: first.x, y: first.y, width: last.x.saturating_sub(first.x) + 1, height: last.y.saturating_sub(first.y) + 1 }
}

/// The views of this frame, from the Gui as it stands after the cells drew.
/// The sharper copies are the panel's, which adds them ([`host`]).
fn views<'a>(gui: &'a Gui, grid: Rect, now: Option<&'a Now>, live: Live, hot: Option<(Rect, Act)>, holes: Holes) -> Views<'a> {
    let faces = gui.faces;
    let bar = gui.chrome.bar.as_ref().filter(|_| faces.bar).map(|mark| {
        let mut view = super::bar_view(gui, now);
        view.art = super::playing_art(&gui.app);
        (view, &mark.layout)
    });
    // The modal layer holds the pointer as a popup does: nothing under it
    // lights.
    let popup = !live.popup.is_empty() || !live.layer.is_empty();
    Views {
        strip: faces.strip.then(|| strip::view(gui)),
        menu: if faces.strip { servers::menu_view(gui) } else { None },
        bar,
        hot,
        quick: if faces.quick { quick::view(gui, grid) } else { None },
        middle: middle::view(gui),
        hover: gui.chrome.strip.is_some_and(|(_, pointer)| pointer) && !popup,
        lit: middle::lit(gui, popup),
        dims: faces.scrim && gui.dims_the_window(),
        sheet: sheet_view(gui),
        recent: gui.chrome.recent.filter(|_| faces.layers && faces.middle).and_then(|_| dj::recent_view(gui)),
        dragging: gui.actions.drag.is_some(),
        back: gui.chrome.back,
        live,
        since_key: gui.chrome.key_at.map(|at| at.elapsed()),
        holes,
        sharper: None,
    }
}

/// What the track sheet's face draws from, where egui draws the sheet and its
/// slot laid it out this frame (`actions::sheet_slot`): its view, read after
/// the sheet's duties, and what only the Gui knows.
fn sheet_view(gui: &Gui) -> Option<SheetViewOf<'_>> {
    let slot = gui.actions.laid.as_ref().filter(|_| gui.faces.layers)?;
    let view = actions::view(gui)?;
    let hangs = gui.actions.sheet.as_ref().is_some_and(|sheet| sheet.links);
    let links = hangs.then(|| keep::links_view(&gui.app, &gui.discover.links));
    let art = view.head.art.as_deref().and_then(|file| gui.app.art.get(file)).and_then(Option::as_ref);
    Some(SheetViewOf { view, slot, links, art, composition: gui.ui.composition(), key_hints: gui.ui.key_hints })
}

/// The chrome's pass at the end of the frame's draw: what it claims of
/// the pointer, what lights on the bar and what each part is cut round,
/// read off the registry whether or not there is a window to draw in;
/// then, where egui draws a part and the panel has a window, the pass,
/// whose presses wait for the frame's duties ([`after_draw`]). The covers it
/// wants sharper are published once a pass, its last run's whole list,
/// empty where it drew none, so what was asked for a wall that is gone is
/// forgotten.
pub(super) fn host(frame: &Frame, gui: &mut Gui) {
    gui.chrome.hosted = true;
    let grid = frame.area();
    let live = live(gui, grid);
    let claims = claims(&live);
    let hot = bar_hot(gui, &claims);
    let holes = holes(gui, grid);
    gui.chrome.claims = claims.clone();
    gui.chrome.hot = hot.clone();
    let faces = gui.faces;
    if !(faces.strip || faces.bar || faces.quick || faces.middle || faces.scrim || faces.layers) {
        return;
    }
    let Some(panel) = gui.panel.clone() else { return };
    let now = gui.bar_now();
    let (mut pass, mut stood) = (Out::default(), None);
    let shown = {
        let views = Views { sharper: Some(panel.sharpener()), ..views(gui, grid, now.as_ref(), live, hot, holes) };
        panel.show_chrome(grid, claims, &views.holes.every, &mut |ui, cells| {
            draw(ui, cells, &views, &mut pass);
            stood = Some(cells);
            (std::mem::take(&mut pass.parts), pass.wake)
        })
    };
    if shown.is_some() {
        panel.publish(std::mem::take(&mut pass.wants));
    }
    gui.chrome.hand = shown.is_some_and(|shown| shown.hand);
    if let Some(cells) = stood {
        note_pass(gui, cells, pass);
    }
}

/// What a pass gave, put on the Gui in cells. What it heard is added to what
/// already waits for the frame's duties, not set: a pass run outside the
/// loop's frame (the script's dump draws the face into a test terminal)
/// leaves its press for the next frame's duties. The rest describes the
/// screen and replaces the last pass's. The cell of the caret in the room's
/// open field, a filter's or Search's box's, goes to the room, and that of the
/// New playlist field's to the sheet, each of which notes it only where
/// nothing drawn after its slot touched the caret (`middle::caret_after_pass`,
/// `actions::caret_after_pass`): at most one of them, the sheet's slot
/// laying itself over the room's note. Where egui draws the modal layer,
/// where Open elsewhere's list stood goes to the wheel, or that it stood
/// nowhere: the cells, which draw no list then, leave no rect of theirs.
fn note_pass(gui: &mut Gui, cells: Cells, pass: Out) {
    let in_cells = |(at, act): (egui::Pos2, Option<Act>)| (cells.under(at), act);
    gui.chrome.presses.extend(pass.presses.into_iter().map(in_cells));
    gui.chrome.contexts.extend(pass.contexts.into_iter().map(in_cells));
    gui.chrome.acts.extend(pass.plain);
    gui.chrome.spots = pass.spots.into_iter().map(|(rect, act)| (cells_of(cells, rect), act)).collect();
    gui.middle.recent_chip = pass.recent_chip.map(|rect| cells_of(cells, rect));
    if let Some(scroll) = pass.scroll {
        gui.servers.drop_scroll = scroll;
    }
    if let Some(foot) = pass.caret {
        middle::caret_after_pass(gui, super::window::panel::caret_cell(foot, cells.points, cells.grid));
    }
    if let Some(foot) = pass.name_caret {
        actions::caret_after_pass(gui, super::window::panel::caret_cell(foot, cells.points, cells.grid));
    }
    if gui.faces.layers {
        gui.discover.links.at = pass.links_at.map(|rect| cells_of(cells, rect));
    }
}

/// The frame's duties for what the chrome's passes took, run after the draw
/// in three steps. First the presses, in order: each runs the cells' press
/// preamble (the keys handed back from the queue, a lost grip's end), then
/// its act through `Gui::act`, the path a press on the cells takes. Then the
/// right presses: each runs a right press's preamble, then its act, but only
/// while no modal is up, as in cells. Last, what a held press did as the
/// pointer moved, with no preamble: a tap on a grip must begin the drag
/// before its release ends it. True when there was anything: the next frame
/// is owed at the brisk pace, which shows what they did (a popup they opened
/// among it). No act quits at this commit; a quit from one would end the face
/// through `Face::ended`.
pub(super) fn after_draw(gui: &mut Gui) -> bool {
    let presses = std::mem::take(&mut gui.chrome.presses);
    let contexts = std::mem::take(&mut gui.chrome.contexts);
    let acts = std::mem::take(&mut gui.chrome.acts);
    if presses.is_empty() && contexts.is_empty() && acts.is_empty() {
        return false;
    }
    for (at, act) in presses {
        if gui.press_preamble(at)
            && let Some(act) = act
        {
            let _ = gui.act(act);
        }
    }
    for (at, act) in contexts {
        if gui.context_preamble(at)
            && !gui.modal_open()
            && let Some(act) = act
        {
            let _ = gui.act(act);
        }
    }
    for act in acts {
        let _ = gui.act(act);
    }
    gui.hot = true;
    true
}

/// The pointer's hand: on a cell the chrome claims, the chrome's alone (what
/// the cells have there, under a popup or under the queue panel, is not what
/// a press there works); elsewhere the cells' or the chrome's.
pub(super) fn hand(gui: &Gui, cells: bool) -> bool {
    let claimed = gui.ui.pointer.is_some_and(|at| gui.chrome.claims.holds(at));
    if claimed { gui.chrome.hand } else { cells || gui.chrome.hand }
}

/// What a press at `at` works, for the script's dumps, where the chrome
/// claims the cell: its item there, the last that stacks there (a popup's
/// catcher under its rows), or nothing. None where the cell is the cells
/// registry's to answer.
pub(super) fn hit_debug(gui: &Gui, at: Position) -> Option<Option<Act>> {
    if !gui.chrome.claims.holds(at) {
        return None;
    }
    Some(gui.chrome.spots.iter().rev().find(|(rect, _)| rect.contains(at)).map(|(_, act)| act.clone()))
}

#[cfg(test)]
mod tests;
