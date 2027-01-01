//! What of the window egui draws rather than the cells: the egui spike's
//! seam. Covers (covers.rs) put pictures over cells the drawing path left
//! blank; a panel puts egui's paint there, in two layers, each with a
//! context of its own:
//!
//! - the PAGE layer: a page hosted in a region of the grid (the Stats
//!   page, the MP3 Player's, the Admin rooms and the log, the setup wizard
//!   over the whole grid), its pass run mid-draw where the face draws the
//!   page ([`Panel::show`]). egui is told the region IS its screen, so
//!   everything it draws, popups included, stays inside the cells the page
//!   owns. It stays painted under any overlay of the cells' that touches the
//!   region (a modal, the cells' server menu, a tooltip), cut round it by
//!   the post-processor ([`Paint::holes`]), and hears none of the pointer
//!   while one is up.
//! - the CHROME layer: the GUI's own top strip, transport bar and Library
//!   frame, with the room in it where egui draws that too, and their popups
//!   (src/gui/chrome.rs),
//!   whose screen is the whole window, so a popup goes anywhere. Its one
//!   pass runs at the very end of the face's draw ([`Panel::show_chrome`]),
//!   once the cells have registered all that stands over it; it stays
//!   painted under the cells' overlays, each part cut around those the cells
//!   stacked over it ([`Part`]).
//!
//! Three hands meet here, all on the window's thread:
//!
//! - the host's (mod.rs): winit's events, fed to egui while a layer is on
//!   screen. The router ([`Panel::route`]) gives the page the pointer inside
//!   its region — a press there, its drag and its release, the wheel — and
//!   the chrome the primary presses on the cells it claims and the secondary
//!   ones on those it claims for one ([`Claims`]), each with its drag and its
//!   release; a middle press and the wheel are never the chrome's. Everything
//!   else still goes to the grid as before, the keys above all, so a page
//!   keeps its keymap and the GUI's own keys still switch rooms.
//! - the face's: while it draws, each layer's pass runs and tessellates;
//!   the face leaves those cells blank, as it does under a cover.
//! - the post-processor's: after the text blit and the covers, the page's
//!   paint then the chrome's, in one pass of one renderer ([`Painter`],
//!   from `CoverPost::process`).
//!
//! A layer's place is the cell rect's share of the grid, which is its share
//! of the surface (covers.rs says why), in egui's points. An input method
//! never reaches egui, so a panel has no text fields of egui's own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::epaint::{ClippedPrimitive, ImageDelta, Primitive, TextureId};
use egui::{FontData, FontDefinitions, FontFamily, pos2};
use ratatui::layout::{Position, Rect};
use winit::event::WindowEvent;
use winit::window::Window;

use super::covers::Board;
use super::input::{Button, Raw, Wheel};
use crate::gui::cover::egui_view::{Sharpener, Want};
use crate::kit::Patch;
use crate::viz_window::overlay::{WEIGHT, at_regular, cjk_faces};

/// The font family a panel's figures and headings are set in: the
/// system's semibold UI face where there is one, in a file of its own or in
/// the UI face's ([`at_semibold`]), else the regular, with each CJK face's
/// bold, where the system keeps one, just ahead of the regular face behind
/// it ([`definitions`]).
pub(crate) const STRONG: &str = "strong";

/// Whether a page with an egui face draws it in the panel: unless
/// `MSTREAM_WINDOW_CELLS` is set to anything but 0, which keeps every page
/// in cells, the spike's way to put the two side by side. Every face that
/// takes the panel asks the same.
pub(crate) fn wanted() -> bool {
    std::env::var_os("MSTREAM_WINDOW_CELLS").is_none_or(|v| v.is_empty() || v == "0")
}

/// The cell of `cells` under `at`, a point of an egui pass whose screen,
/// `points`, is those cells: the region's size in cells and in points is
/// the scale between the two.
pub(crate) fn cell_under(at: egui::Pos2, points: egui::Rect, cells: Rect) -> Position {
    let along = |v: f32, from: f32, span: f32, n: u16| -> u16 {
        if n == 0 || span <= 0.0 {
            return 0;
        }
        (((v - from) / span * f32::from(n)).floor().max(0.0) as u16).min(n - 1)
    };
    Position {
        x: cells.x + along(at.x, points.min.x, points.width(), cells.width),
        y: cells.y + along(at.y, points.min.y, points.height(), cells.height),
    }
}

/// What arithmetic may be off by, in pixels, where an edge between two cells
/// falls in the very middle of a pixel. Such a pixel is the later cell's,
/// whose texel its centre samples (input.rs, `Grid::cell`, in integers).
const NOISE: f32 = 0.001;

/// The cell of `grid`, the cells of the whole window of `px` physical pixels,
/// that the pixel under `at` shows: the one its centre is on, as the
/// translator reads it (input.rs, `Grid::cell`). An edge between two cells
/// may fall inside a pixel, and that pixel is the cell's that most of it
/// shows, where [`edge_px`] puts the edge. By the pixel's corner it was the
/// other's here, and a press on it was the chrome's to take and nothing of
/// the chrome's to act on.
fn cell_at(at: egui::Pos2, px: egui::Rect, grid: Rect) -> Position {
    let centre = |v: f32| v.floor() + 0.5 + NOISE;
    cell_under(pos2(centre(at.x), centre(at.y)), px, grid)
}

/// The whole pixel where an edge between two cells stands, `px` pixels from
/// the window's corner: the first one that shows the later cell
/// ([`cell_at`]).
fn edge_px(px: f32) -> f32 {
    (px - 0.5 - NOISE).ceil()
}

/// The cell a caret stands in, by its foot as a page's egui pass reports
/// it (`crate::admin::EguiShown`, the setup wizard's view): the foot is the
/// caret's bottom edge rather than a point of it, so the cell is the one
/// under its last half-point. A foot on a cell's top edge is the cell
/// above, and the candidates float right under the caret, not a row lower.
/// The host notes it on its surface, where the window reads the field with
/// the keyboard (`Face::caret_at`).
pub(crate) fn caret_cell(foot: egui::Pos2, points: egui::Rect, cells: Rect) -> Position {
    cell_under(foot - egui::vec2(0.0, 0.5), points, cells)
}

/// What `rect` takes of `cells`, which are the screen of its pass, `points`: to
/// the point, for its edges may fall inside a cell. In whole cells a list had the
/// foot of the field over it, at every height of the window but a few.
pub(crate) fn cells_over(rect: egui::Rect, points: egui::Rect, cells: Rect) -> Patch {
    let all = Patch::from(cells);
    let x = |v: f32| egui::remap_clamp(v, points.x_range(), all.left..=all.right);
    let y = |v: f32| egui::remap_clamp(v, points.y_range(), all.top..=all.bottom);
    Patch { left: x(rect.min.x), top: y(rect.min.y), right: x(rect.max.x), bottom: y(rect.max.y) }
}

/// What one pass drew, for the face's frame: whether the pointer is over
/// something egui would act on (the GUI shows the hand for it).
pub(crate) struct Shown {
    pub hand: bool,
}

/// The grid in egui's points as the chrome's pass holds it, its screen
/// the whole window: where any cell stands. A cell is the window's share
/// of the grid, 8 by 16 points at the window's opening size but not
/// always; `ppp` is the pixels in a point, which the edges round to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cells {
    pub points: egui::Rect,
    pub grid: Rect,
    pub ppp: f32,
}

impl Cells {
    /// The cells of `grid` at the window's opening scale, 8 by 16 points,
    /// one pixel a point: what a slot lays out by where no panel stands (the
    /// headless tests, whose chrome keeps that size at every scale).
    pub(crate) fn opening(grid: Rect) -> Cells {
        let size = egui::vec2(f32::from(grid.width) * 8.0, f32::from(grid.height) * 16.0);
        Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, size), grid, ppp: 1.0 }
    }

    /// A cell's size in points.
    pub(crate) fn cell(&self) -> egui::Vec2 {
        egui::vec2(
            self.points.width() / f32::from(self.grid.width.max(1)),
            self.points.height() / f32::from(self.grid.height.max(1)),
        )
    }

    /// `cells` in points, each edge on the whole pixel where the cells' own
    /// stands ([`edge_px`]), as [`Panel::show`] sets a region's, so the
    /// strip's foot is row 1's top and a part meets the page beside it with
    /// no seam.
    pub(crate) fn rect(&self, cells: Rect) -> egui::Rect {
        self.edges(cells, edge_px, edge_px)
    }

    /// `cells` in points with its edges rounded out to whole pixels: a hole
    /// cut for the cells' own drawing never leaves a sliver of it covered.
    /// An edge on a whole pixel stays there, though the arithmetic may put it
    /// a hair beside: a pixel out, the hole showed a line of bare ground.
    pub(crate) fn hole(&self, cells: Rect) -> egui::Rect {
        self.edges(cells, |px| (px + NOISE).floor(), |px| (px - NOISE).ceil())
    }

    fn edges(&self, cells: Rect, low: fn(f32) -> f32, high: fn(f32) -> f32) -> egui::Rect {
        let ppp = self.ppp.max(f32::MIN_POSITIVE);
        let along = |c: u16, from: u16, n: u16, origin: f32, span: f32, round: fn(f32) -> f32| {
            let share = f32::from(c.saturating_sub(from)) / f32::from(n.max(1));
            origin + round(share * span * ppp) / ppp
        };
        let (g, p) = (self.grid, self.points);
        egui::Rect::from_min_max(
            pos2(along(cells.x, g.x, g.width, p.min.x, p.width(), low), along(cells.y, g.y, g.height, p.min.y, p.height(), low)),
            pos2(
                along(cells.right(), g.x, g.width, p.min.x, p.width(), high),
                along(cells.bottom(), g.y, g.height, p.min.y, p.height(), high),
            ),
        )
    }

    /// The cell that the pixel under `at` shows ([`cell_at`]). A point read
    /// off a pixel may stand a rounding short of it.
    pub(crate) fn under(&self, at: egui::Pos2) -> Position {
        let ppp = self.ppp.max(f32::MIN_POSITIVE);
        let px = |v: f32| v * ppp + NOISE;
        cell_at(pos2(px(at.x), px(at.y)), self.points * ppp, self.grid)
    }
}

/// Where the cells of `grid` stand in the chrome's points for a window
/// `size` pixels big at `ppp` pixels a point: the whole window is the grid.
/// None with no size or no grid, where no pass runs. [`Panel::show_chrome`]
/// hands its pass these, and [`Panel::cells`] the same before it runs.
fn window_cells(size: winit::dpi::PhysicalSize<u32>, ppp: f32, grid: Rect) -> Option<Cells> {
    if size.width == 0 || size.height == 0 || grid.width == 0 || grid.height == 0 {
        return None;
    }
    let px = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.width as f32, size.height as f32));
    Some(Cells { points: egui::Rect::from_min_max(px.min / ppp, px.max / ppp), grid, ppp })
}

/// Where the chrome takes the pointer, from its pass until the next, in
/// cells of the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Claims {
    /// The cells where a primary press is the chrome's: the strip's live
    /// runs of row 0 and the Library frame's live cells, and while a popup
    /// is up the whole grid less the cells of what the cells stacked over
    /// it.
    pub live: Vec<Rect>,
    /// The cells where a secondary press is the chrome's: the Library
    /// frame's live cells while no popup is up, where one opens a queue
    /// item's sheet. Empty for every other part, so the strip, the menu and
    /// quick config hear what they heard.
    pub context: Vec<Rect>,
    /// A popup holds the pointer: the page layer hears none of it, and the
    /// hand is the chrome's alone.
    pub popup: bool,
}

impl Claims {
    /// Whether a primary press on `cell` is the chrome's.
    pub(crate) fn holds(&self, cell: Position) -> bool {
        self.live.iter().any(|rect| rect.contains(cell))
    }

    /// Whether a secondary press on `cell` is the chrome's.
    pub(crate) fn holds_context(&self, cell: Position) -> bool {
        self.context.iter().any(|rect| rect.contains(cell))
    }
}

/// A part of the chrome's paint — the strip, the bar, the nav, a pick's
/// banner, the queue panel, a popup, a tooltip — by where it stands, in
/// points, and the rects in points cut out of it (what the cells stacked over
/// that part this frame, [`Cells::hole`]). A primitive belongs to the part
/// whose rect holds its clip rect.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub rect: egui::Rect,
    pub holes: Vec<egui::Rect>,
}

/// What the chrome's pass drew, for the face's frame: whether the pointer
/// is over something it would act on, on a cell the chrome claims, or
/// anywhere while the chrome holds a press that shows the hand.
pub(crate) struct ChromeShown {
    pub hand: bool,
}

/// The panel as the host and the face share it.
pub(crate) struct Panel {
    board: Arc<Board>,
    live: Mutex<Live>,
}

/// One egui layer: its context and winit state, the button a press held
/// for it, and when it asked to run again.
struct Layer {
    /// Made with the panel, styled and given its faces on the first pass.
    ctx: egui::Context,
    fonts_set: bool,
    state: Option<egui_winit::State>,
    /// A press this layer took, of this button: its drag and release are
    /// the layer's too, and egui holds the button down until it hears the
    /// release.
    captured: Option<egui::PointerButton>,
    /// Events egui has been given since its last pass.
    pending: bool,
    /// When egui asked to run again (an animation, a tooltip's delay).
    repaint_at: Option<Instant>,
}

impl Layer {
    fn new() -> Layer {
        Layer { ctx: egui::Context::default(), fonts_set: false, state: None, captured: None, pending: false, repaint_at: None }
    }

    /// Events for egui's next pass, and a pass owed.
    fn hear(&mut self, events: Vec<egui::Event>) {
        if events.is_empty() {
            return;
        }
        if let Some(state) = self.state.as_mut() {
            state.egui_input_mut().events.extend(events);
            self.pending = true;
        }
    }

    /// Whether this layer's next pass is owed now.
    fn owed(&self) -> bool {
        self.pending || self.repaint_at.is_some_and(|at| at <= Instant::now())
    }
}

struct Live {
    page: Layer,
    chrome: Layer,
    window: Option<Arc<Window>>,
    /// The page's region in physical pixels, as its last pass placed it.
    region: Option<egui::Rect>,
    /// The chrome's screen as its last pass placed it: the grid, and the
    /// window in physical pixels.
    screen: Option<(Rect, egui::Rect)>,
    /// What the chrome's last pass claims of the pointer.
    claims: Claims,
    /// The page's egui follows the pointer: at the chrome's last pass
    /// nothing stood between the two, and the chrome took no press since
    /// ([`crossed`]).
    follows: bool,
    /// A press the grid took, of this button: the chrome takes nothing
    /// until its release.
    grid_held: Option<egui::PointerButton>,
    /// The pointer, in physical pixels, as winit last placed it, and whether
    /// it left the window since.
    cursor: Option<(f32, f32)>,
    left: bool,
    /// The areas the chrome's last pass showed: one new in a pass was laid
    /// out unseen in it, and the next pass is owed at once.
    areas: HashSet<egui::LayerId>,
}

/// The top bit of a texture id the chrome's paint is moved to: its
/// context numbers its textures from `Managed(0)` as the page's does, and
/// one renderer draws both ([`remapped`]). No id the renderer hands out
/// for a native texture of its own reaches it.
const CHROME_TEXTURES: u64 = 1 << 62;

impl Panel {
    pub(super) fn new(board: Arc<Board>) -> Panel {
        let live = Live {
            page: Layer::new(),
            chrome: Layer::new(),
            window: None,
            region: None,
            screen: None,
            claims: Claims::default(),
            follows: false,
            grid_held: None,
            cursor: None,
            left: false,
            areas: HashSet::new(),
        };
        Panel { board, live: Mutex::new(live) }
    }

    /// A panel with no window that heard the pointer leave it, as the
    /// chrome's tests host one: it runs no pass.
    #[cfg(test)]
    pub(crate) fn after_a_leave() -> Panel {
        let panel = Panel::new(Arc::new(Board::default()));
        panel.route(&Raw::Leave);
        panel
    }

    fn lock(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The window, once it exists: egui's input is read against it. The
    /// faces the passes set their words in are read meanwhile, off the
    /// window's thread, so the first frame finds them read.
    pub(super) fn attach(&self, window: Arc<Window>) {
        let mut live = self.lock();
        let Live { page, chrome, .. } = &mut *live;
        for layer in [page, chrome] {
            let state = egui_winit::State::new(
                layer.ctx.clone(),
                egui::ViewportId::ROOT,
                &*window,
                Some(window.scale_factor() as f32),
                window.theme(),
                None,
            );
            layer.state = Some(state);
        }
        live.window = Some(window);
        let lang = rust_i18n::locale().to_string();
        let _ = std::thread::Builder::new().name("window-faces".into()).spawn(move || {
            // Both layers' are the same.
            let _ = definitions(&lang);
        });
    }

    /// Where the chrome's covers find their sharper copies. The board's own,
    /// not behind the lock a pass holds, so its slots may ask.
    pub(crate) fn sharpener(&self) -> &dyn Sharpener {
        &*self.board
    }

    /// What the chrome's last pass wants sharper, its whole list, empty where
    /// it drew no such cover (`Board::publish`).
    pub(crate) fn publish(&self, wants: Vec<Want>) {
        self.board.publish(wants);
    }

    /// A window attached, of some size: a pass would run.
    pub(crate) fn ready(&self) -> bool {
        let live = self.lock();
        let size = live.window.as_ref().map(|window| window.inner_size());
        live.page.state.is_some() && size.is_some_and(|size| size.width > 0 && size.height > 0)
    }

    /// The chrome's [`Cells`] for a pass over `grid` now, before it runs:
    /// for a face that lays out in points at its place in the cells' order
    /// (Files' rows, windowed by whole rows of points), so the cells and the
    /// pass agree. It takes the lock once, so never inside a pass, which
    /// holds it. None before a window, or with no size, where no pass runs
    /// either.
    pub(crate) fn cells(&self, grid: Rect) -> Option<Cells> {
        let live = self.lock();
        let window = live.window.as_ref()?;
        let ppp = window.scale_factor() as f32 * live.chrome.ctx.zoom_factor();
        window_cells(window.inner_size(), ppp, grid)
    }

    /// One of winit's events that is not the pointer's — the modifiers,
    /// focus, the size and the scale — for egui's own bookkeeping. The
    /// grid sees it too: nothing here is egui's alone.
    pub(super) fn observe(&self, event: &WindowEvent) {
        if !matches!(
            event,
            WindowEvent::ModifiersChanged(_)
                | WindowEvent::Focused(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
        ) {
            return;
        }
        let page_on = self.board.panel_hears();
        let chrome_on = self.board.chrome_on_screen();
        let mut live = self.lock();
        let Live { page, chrome, window, claims, cursor, grid_held, .. } = &mut *live;
        let page_on = page_on && !(chrome_on && claims.popup);
        let Some(window) = window.as_deref() else {
            page.captured = None;
            chrome.captured = None;
            *grid_held = None;
            return;
        };
        // The window lost the keyboard mid-press: the release may never
        // come, so each layer is told the button let go where the pointer
        // stands, or its drag would hold until the next press.
        if matches!(event, WindowEvent::Focused(false)) {
            *grid_held = None;
            for (layer, on) in [(&mut *page, page_on), (&mut *chrome, chrome_on)] {
                let ppp = window.scale_factor() as f32 * layer.ctx.zoom_factor();
                let at = cursor.map(|(x, y)| pos2(x, y) / ppp);
                let release = let_go(&mut layer.captured, at, !on);
                layer.hear(release);
            }
        }
        for layer in [page, chrome] {
            if let Some(state) = layer.state.as_mut() {
                let _ = state.on_window_event(window, event);
            }
        }
    }

    /// The pointer, as the window hands it to the grid (input.rs's [`Raw`],
    /// a person's or the script's), egui's to see while a layer is on
    /// screen ([`route_both`]). True when it is egui's alone and the grid
    /// must not see it: a press a layer took, the release of a press one
    /// took, the wheel over the page, a move while the chrome holds a press.
    /// Any other move goes to the grid too, so the GUI's hovers let go.
    pub(super) fn route(&self, raw: &Raw) -> bool {
        let page_on = self.board.panel_hears();
        let chrome_on = self.board.chrome_on_screen();
        let mut live = self.lock();
        // The pointer's place is kept while the layers stand down too (an
        // overlay over the page, or no layer up): a press that comes after
        // with no move between, on a layer back on screen, lands where it is
        // and not where the pointer stood before the stand-down.
        match raw {
            Raw::Move { x, y } => (live.cursor, live.left) = (Some((*x as f32, *y as f32)), false),
            Raw::Leave => live.left = true,
            _ => {}
        }
        let Live { page, chrome, window, region, screen, claims, follows, grid_held, cursor, .. } = &mut *live;
        let Some(window) = window.as_deref() else { return false };
        if page.state.is_none() {
            return false;
        }
        let ppp = window.scale_factor() as f32 * page.ctx.zoom_factor();
        let pointer = cursor.map(|(x, y)| pos2(x, y));
        let in_page = match (*region, pointer) {
            (Some(region), Some(at)) => region.contains(at),
            _ => false,
        };
        let cell = match (*screen, pointer) {
            (Some((grid, px)), Some(at)) if px.contains(at) => Some(cell_at(at, px, grid)),
            _ => None,
        };
        let claimed = cell.is_some_and(|cell| claims.holds(cell));
        let context = cell.is_some_and(|cell| claims.holds_context(cell));
        let seat = Seat { page_on, chrome_on, in_page, claimed, context, popup: chrome_on && claims.popup, at: pointer.map(|at| at / ppp), ppp };
        let mut holds = Holds { page: page.captured, chrome: chrome.captured, grid: *grid_held };
        let routed = route_both(raw, seat, &mut holds);
        (page.captured, chrome.captured, *grid_held) = (holds.page, holds.chrome, holds.grid);
        // The page heard the pointer go at the chrome's press, and hears
        // where it is once that hold is over ([`crossed`]).
        *follows &= chrome.captured.is_none();
        page.hear(routed.page);
        chrome.hear(routed.chrome);
        routed.ours
    }

    /// The face's frame must run its passes though the player has nothing
    /// new: a layer on screen was given input, or asked to run again by
    /// now. A page under a dialog is on screen, and asks as ever.
    pub(super) fn wants_pass(&self) -> bool {
        let page_on = self.board.panel_on_screen();
        let chrome_on = self.board.chrome_on_screen();
        let live = self.lock();
        (page_on && live.page.owed()) || (chrome_on && live.chrome.owed())
    }

    /// Whether the chrome holds a press.
    pub(super) fn chrome_holds(&self) -> bool {
        self.lock().chrome.captured.is_some()
    }

    /// The pointer left the window, or the window lost the keyboard, since
    /// winit last placed the pointer in it ([`Raw::Leave`]): egui heard it
    /// go, and the cells' pointer, which never hears a leave, stands where
    /// it was. Never asked inside a pass, which holds the lock.
    pub(crate) fn pointer_left(&self) -> bool {
        self.lock().left
    }

    /// When egui wants its next pass, of a layer on screen.
    pub(super) fn wake_at(&self) -> Option<Instant> {
        let page_on = self.board.panel_on_screen();
        let chrome_on = self.board.chrome_on_screen();
        let live = self.lock();
        let page = live.page.repaint_at.filter(|_| page_on);
        let chrome = live.chrome.repaint_at.filter(|_| chrome_on);
        page.into_iter().chain(chrome).min()
    }

    /// One egui pass of the page layer over `area`, a cell rect of `grid`
    /// the face leaves blank this frame, with `run` drawing into it; its
    /// paint waits on the board for the post-processor. None before there
    /// is a window, when the face draws the cells itself.
    pub(crate) fn show(&self, area: Rect, grid: Rect, run: &mut dyn FnMut(&mut egui::Ui)) -> Option<Shown> {
        let on_screen = self.board.panel_on_screen();
        let mut live = self.lock();
        let Live { page, window, region, follows, .. } = &mut *live;
        if !page.fonts_set {
            fonts(&page.ctx);
            page.fonts_set = true;
        }
        let Layer { ctx, state, pending, repaint_at, .. } = page;
        let (Some(state), Some(window)) = (state.as_mut(), window.clone()) else { return None };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 || area.width == 0 || area.height == 0 {
            return None;
        }
        let (cols, rows) = (f32::from(grid.width.max(1)), f32::from(grid.height.max(1)));
        let (w, h) = (size.width as f32, size.height as f32);
        let px = egui::Rect::from_min_max(
            pos2(edge_px(f32::from(area.x) / cols * w), edge_px(f32::from(area.y) / rows * h)),
            pos2(edge_px(f32::from(area.right()) / cols * w), edge_px(f32::from(area.bottom()) / rows * h)),
        );
        *region = Some(px);
        let ppp = window.scale_factor() as f32 * ctx.zoom_factor();
        let cells = window_cells(size, ppp, grid)?;
        let mut input = state.take_egui_input(&window);
        input.screen_rect = Some(egui::Rect::from_min_max(px.min / ppp, px.max / ppp));
        // Off the screen (another screen, the mini player) egui heard none
        // of the pointer's moves, and would light what stands where it was
        // last: it is gone, until the chrome's pass finds nothing over the
        // page and says where it is.
        if !on_screen {
            input.events.push(egui::Event::PointerGone);
            *follows = false;
        }
        let mut output = ctx.run_ui(input, |ui| run(ui));
        *pending = false;
        *repaint_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .filter(|delay| *delay < Duration::from_secs(60))
            .map(|delay| Instant::now() + delay);
        let hand = output.platform_output.cursor_icon == egui::CursorIcon::PointingHand;
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        self.board.panel_drawn(area, cells, Paint::pass(jobs, output.pixels_per_point, output.textures_delta));
        Some(Shown { hand })
    }

    /// The chrome layer's pass for this frame, over the whole window, the
    /// `grid` its screen: `run` draws it once (egui may run it again) on a
    /// `Ui` the whole window, handed where the cells stand ([`Cells`]),
    /// and says where each part of its paint stands with what to cut out of
    /// it ([`Part`]), and how long until a tooltip's dwell ends, if one is
    /// waiting ([`chrome_repaint`]); a primitive in none of the parts is cut
    /// out of `every`, the safe side. From this pass to the next, a primary
    /// press on the cells `claims` holds is the chrome's, and so is a
    /// secondary one on those it holds for one ([`Panel::route`]). The paint
    /// waits on the board for the post-processor, after the page's. None
    /// before there is a window, when the face draws the chrome in cells.
    pub(crate) fn show_chrome(
        &self,
        grid: Rect,
        claims: Claims,
        every: &[Rect],
        run: &mut dyn FnMut(&mut egui::Ui, Cells) -> (Vec<Part>, Option<Duration>),
    ) -> Option<ChromeShown> {
        let page_on = self.board.panel_hears();
        let chrome_on = self.board.chrome_on_screen();
        let mut live = self.lock();
        let Live { page, chrome, window, screen, claims: kept, follows, grid_held, cursor, left, areas, .. } = &mut *live;
        if !chrome.fonts_set {
            fonts(&chrome.ctx);
            chrome.fonts_set = true;
        }
        let (Some(state), Some(window)) = (chrome.state.as_mut(), window.clone()) else { return None };
        let size = window.inner_size();
        let ppp = window.scale_factor() as f32 * chrome.ctx.zoom_factor();
        let cells = window_cells(size, ppp, grid)?;
        let px = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.width as f32, size.height as f32));
        let mut input = state.take_egui_input(&window);
        input.screen_rect = Some(cells.points);
        if !chrome_on {
            let free = page.captured.is_none() && grid_held.is_none();
            back_on_screen(&mut input.events, cursor.filter(|_| free && !*left), ppp);
        }
        let (mut parts, mut wake) = (Vec::new(), None);
        let mut output = chrome.ctx.run_ui(input, |ui| (parts, wake) = run(ui, cells));
        chrome.pending = false;
        let shown = chrome.ctx.memory(|memory| memory.areas().visible_layer_ids());
        let appeared = shown.iter().any(|layer| !areas.contains(layer));
        *areas = shown.into_iter().collect();
        let delay = output.viewport_output.get(&egui::ViewportId::ROOT).map(|viewport| viewport.repaint_delay);
        chrome.repaint_at = chrome_repaint(delay, appeared, wake).map(|delay| Instant::now() + delay);
        // egui shows the hand over its own rows wherever they are; the cells
        // under a hole cut for an overlay of theirs have no control of the
        // chrome's, so the hand stops at what the chrome claims. But a press
        // the chrome holds is its own wherever the hand takes it: a grip's
        // drag keeps the hand over the room.
        let at = cursor.map(|(x, y)| pos2(x, y)).filter(|at| px.contains(*at));
        let claimed = at.is_some_and(|at| claims.holds(cell_at(at, px, grid)));
        let hand = (claimed || chrome.captured.is_some()) && output.platform_output.cursor_icon == egui::CursorIcon::PointingHand;
        let jobs = chrome.ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let every: Vec<egui::Rect> = every.iter().map(|rect| cells.hole(*rect)).collect();
        let jobs = holed(jobs, &parts, &every);
        // A popup, or a dialog of the cells', that comes up takes the pointer
        // off the page, whose last hover lets go; and the page hears where
        // the pointer is as it goes. A popup takes it from under a button the
        // page holds too, so what it was pressed on is not clicked as the
        // hand lets go. The page drew before this was known, so its next
        // pass is owed at once.
        let hears = page_on && !claims.popup && chrome.captured.is_none();
        let held = page.captured.is_some() && !claims.popup;
        let at = cursor.filter(|_| !*left).map(|(x, y)| pos2(x, y) / ppp);
        if let Some(event) = crossed(follows, hears, held, at) {
            page.hear(vec![event]);
            page.repaint_at = Some(Instant::now());
        }
        *kept = claims;
        *screen = Some((grid, px));
        let paint = remapped(Paint::pass(jobs, output.pixels_per_point, output.textures_delta));
        self.board.chrome_drawn(grid, paint);
        Some(ChromeShown { hand })
    }
}

/// What egui hears last in the chrome's first pass after one that was not on
/// screen (the mini player, the cells), behind the `events` that waited for
/// it, in `ppp` pixels a point: where the pointer stands now, at the pixel
/// `rest`, or that it is gone, where it left the window or something else
/// holds its press. egui was told of none of its moves meanwhile but the one
/// a release came with, and would light what stands where the pointer was.
fn back_on_screen(events: &mut Vec<egui::Event>, rest: Option<(f32, f32)>, ppp: f32) {
    events.push(rest.map_or(egui::Event::PointerGone, |(x, y)| egui::Event::PointerMoved(pos2(x, y) / ppp)));
}

/// What the page's egui is told as something comes between it and the
/// pointer (a dialog, a menu or a tooltip of the cells', a popup of the
/// chrome's, a press the chrome holds) or as the last of that goes: that the
/// pointer is gone, or where it is, `at` (None out of the window, where egui
/// has heard it go). It `follows` the pointer from here on where it `hears`
/// it. Nothing is said of what comes over a button the page holds (`held`):
/// the hand still has the drag, which goes on if this goes first, and ends
/// with the release ([`let_go`]), after which the pointer is gone. Told
/// nothing, egui took the pointer to rest where the page last heard of it:
/// a control there stayed lit under the dialog, and stayed so once the
/// dialog had gone, until the pointer moved.
fn crossed(follows: &mut bool, hears: bool, held: bool, at: Option<egui::Pos2>) -> Option<egui::Event> {
    match (std::mem::replace(follows, hears), hears) {
        (true, false) if !held => Some(egui::Event::PointerGone),
        (false, true) => at.map(egui::Event::PointerMoved),
        _ => None,
    }
}

/// When the chrome's next pass is owed, after one whose egui asked for one
/// after `delay` and whose faces said a tooltip's dwell ends after `wake`:
/// the sooner of the two. A delay egui gave is kept, and the immediate pass
/// it asks after every pass that had input is not, since a move draws a
/// frame of the GUI's anyway and egui hit-tests it against this pass's
/// paint; but egui keeps only the least delay a pass asks for, so the
/// dwell a pointer that came to rest in this pass started is lost in that
/// immediate ask (and in the one egui makes once more after it), and only
/// `wake` says it. Where an area `appeared` in this pass, which egui laid
/// out unseen, the next pass is owed at once, to show it.
fn chrome_repaint(delay: Option<Duration>, appeared: bool, wake: Option<Duration>) -> Option<Duration> {
    if appeared {
        return Some(Duration::ZERO);
    }
    let asked = delay.filter(|delay| !delay.is_zero() && *delay < Duration::from_secs(60));
    asked.into_iter().chain(wake).min()
}

/// `jobs`, each primitive cut out of the holes of the part it belongs to:
/// where its clip rect meets a hole, the primitive is drawn once for each
/// piece of its clip rect left round the holes, and not at all where none
/// is left. It belongs to the smallest of `parts` whose rect holds its clip
/// rect, and to none, the safe side, takes `every` hole.
pub(crate) fn holed(jobs: Vec<ClippedPrimitive>, parts: &[Part], every: &[egui::Rect]) -> Vec<ClippedPrimitive> {
    let mut out = Vec::with_capacity(jobs.len());
    for job in jobs {
        let clip = job.clip_rect;
        let holds = |rect: &egui::Rect| rect.expand(0.01).contains_rect(clip);
        let part = parts.iter().filter(|part| holds(&part.rect)).min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
        let holes = part.map_or(every, |part| &part.holes[..]);
        let meets: Vec<egui::Rect> = holes.iter().copied().filter(|hole| hole.intersects(clip) && hole.intersect(clip).is_positive()).collect();
        if meets.is_empty() {
            out.push(job);
            continue;
        }
        for piece in without(clip, &meets) {
            out.push(ClippedPrimitive { clip_rect: piece, primitive: job.primitive.clone() });
        }
    }
    out
}

/// `rect` less `holes`: the pieces of it no hole covers, none overlapping.
fn without(rect: egui::Rect, holes: &[egui::Rect]) -> Vec<egui::Rect> {
    let mut pieces = vec![rect];
    for hole in holes {
        let mut next = Vec::with_capacity(pieces.len() + 3);
        for piece in pieces {
            let cut = piece.intersect(*hole);
            if !cut.is_positive() {
                next.push(piece);
                continue;
            }
            let band = |min: egui::Pos2, max: egui::Pos2| egui::Rect::from_min_max(min, max);
            if cut.min.y > piece.min.y {
                next.push(band(piece.min, pos2(piece.max.x, cut.min.y)));
            }
            if cut.max.y < piece.max.y {
                next.push(band(pos2(piece.min.x, cut.max.y), piece.max));
            }
            if cut.min.x > piece.min.x {
                next.push(band(pos2(piece.min.x, cut.min.y), pos2(cut.min.x, cut.max.y)));
            }
            if cut.max.x < piece.max.x {
                next.push(band(pos2(cut.max.x, cut.min.y), pos2(piece.max.x, cut.max.y)));
            }
        }
        pieces = next;
    }
    pieces
}

/// The chrome's paint with its textures moved to ids of their own
/// ([`CHROME_TEXTURES`]): its deltas, its frees and its meshes alike, so
/// one renderer holds both layers' textures and the page's are never
/// touched.
fn remapped(mut paint: Paint) -> Paint {
    let remap = |id: TextureId| match id {
        TextureId::Managed(n) => TextureId::User(CHROME_TEXTURES | n),
        user => user,
    };
    for (id, _) in &mut paint.set {
        *id = remap(*id);
    }
    for id in &mut paint.free {
        *id = remap(*id);
    }
    for job in paint.jobs.iter_mut().flatten() {
        if let Primitive::Mesh(mesh) = &mut job.primitive {
            mesh.texture_id = remap(mesh.texture_id);
        }
    }
    paint
}

/// Where the pointer is, as the router reads it for one event.
#[derive(Clone, Copy, Debug)]
struct Seat {
    /// The page layer is on screen and nothing of the cells' stands over
    /// it (`Board::panel_hears`).
    page_on: bool,
    /// The chrome layer is on screen (`Board::chrome_on_screen`).
    chrome_on: bool,
    /// The pointer is inside the page's region.
    in_page: bool,
    /// The pointer's cell is one the chrome claims a primary press on.
    claimed: bool,
    /// The pointer's cell is one the chrome claims a secondary press on.
    context: bool,
    /// A chrome popup holds the pointer.
    popup: bool,
    /// The pointer, in egui's points.
    at: Option<egui::Pos2>,
    ppp: f32,
}

/// The button a press held for each of the two layers, or for the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Holds {
    page: Option<egui::PointerButton>,
    chrome: Option<egui::PointerButton>,
    grid: Option<egui::PointerButton>,
}

/// What each layer is given of one of the pointer's events, and whether
/// it was egui's alone.
#[derive(Debug, Default)]
struct Routed {
    page: Vec<egui::Event>,
    chrome: Vec<egui::Event>,
    ours: bool,
}

/// One of the pointer's events, routed between the page layer, the chrome
/// layer and the grid. In order:
///
/// 1. A held button stays with whoever took its press, until its release:
///    the chrome, the page (the page's own rules, [`routed`]), or the grid,
///    which the chrome then leaves alone: a page's press dragged onto row 0
///    stays the page's, and a grid press whose release lands after a chrome
///    popup came up is still the grid's, so its grip or bar hears the Up.
/// 2. A primary press is the chrome's where the chrome is on screen,
///    nothing holds a button and the press's cell is one it claims, and so
///    is a secondary press where its cell is one it claims for one.
/// 3. Otherwise it is the page's by the page's rules, which hears nothing
///    while a chrome popup holds the pointer; else the grid's.
/// 4. A middle press and the wheel are never the chrome's; a secondary
///    press only on a cell it claims for one ([`Claims::context`]).
/// 5. A move reaches the chrome unless the page or the grid holds a button
///    (the chrome heard the pointer go at that press, and hears where it
///    rests at the release that lets go of the hold), and the page as its
///    rules say unless a popup holds the pointer or the chrome holds a
///    button. The grid hears it unless the chrome, on screen, holds a button:
///    the queue's thumb, or a grip, dragged over the room lights none of its
///    rows (in cells a thumb lights none either, a grip those it passes). It
///    hears the last of those moves once the hold is over ([`told`]).
/// 6. The pointer leaving the window lets go of every hold.
fn route_both(raw: &Raw, seat: Seat, holds: &mut Holds) -> Routed {
    let page_on = seat.page_on && !seat.popup;
    let page = |raw: &Raw, holds: &mut Holds| routed(raw, page_on, seat.in_page, seat.at, seat.ppp, &mut holds.page);
    let gone = || if seat.chrome_on { vec![egui::Event::PointerGone] } else { Vec::new() };
    let mut out = Routed::default();
    match raw {
        Raw::Leave => {
            (out.page, _) = page(raw, holds);
            out.chrome = let_go(&mut holds.chrome, seat.at, !seat.chrome_on);
            out.chrome.extend(gone());
            holds.grid = None;
        }
        Raw::Button { button, down } => {
            let pressed = pointer_button(button);
            if holds.chrome.is_some() {
                if !*down && holds.chrome == Some(pressed) {
                    out.chrome = let_go(&mut holds.chrome, seat.at, !seat.chrome_on);
                }
                out.ours = true;
                return out;
            }
            let free = holds.page.is_none() && holds.grid.is_none();
            let takes = match pressed {
                egui::PointerButton::Primary => seat.claimed,
                egui::PointerButton::Secondary => seat.context,
                _ => false,
            };
            if *down && takes && free && seat.chrome_on {
                if let Some(pos) = seat.at {
                    holds.chrome = Some(pressed);
                    out.chrome = vec![egui::Event::PointerButton { pos, button: pressed, pressed: true, modifiers: egui::Modifiers::default() }];
                    if page_on {
                        out.page = vec![egui::Event::PointerGone];
                    }
                    out.ours = true;
                    return out;
                }
            }
            let held = holds.page.is_some() || holds.grid.is_some();
            (out.page, out.ours) = page(raw, holds);
            if *down {
                if !out.ours {
                    holds.grid.get_or_insert(pressed);
                }
                // Another layer's press: nothing of the chrome lights while
                // it lasts.
                if !held {
                    out.chrome = gone();
                }
            } else {
                if !out.ours && holds.grid == Some(pressed) {
                    holds.grid = None;
                }
                // The press that held it is let go: the chrome hears where
                // the pointer rests, which may be on what that press opened
                // (quick config over the split's chevron), and lights it
                // and shows the hand without waiting for a move.
                if held && holds.page.is_none() && holds.grid.is_none() && seat.chrome_on {
                    out.chrome = seat.at.map(egui::Event::PointerMoved).into_iter().collect();
                }
            }
        }
        Raw::Move { .. } => {
            if holds.chrome.is_none() {
                (out.page, _) = page(raw, holds);
            }
            if seat.chrome_on && holds.page.is_none() && holds.grid.is_none() {
                out.chrome = seat.at.map(egui::Event::PointerMoved).into_iter().collect();
            }
            out.ours = seat.chrome_on && holds.chrome.is_some();
        }
        _ => (out.page, out.ours) = page(raw, holds),
    }
    out
}

/// What [`Panel::route`] makes of one of the pointer's events: what egui is
/// given of it, and whether it is egui's alone. `at` is the pointer's place
/// in egui's points, `ppp` the pixels in a point, `captured` the button a
/// press in the region holds down for egui.
///
/// A held button is egui's until the hand lets it go, whatever comes over
/// the panel meanwhile. An overlay that comes up mid-drag (a GUI tooltip
/// that ripens, a menu) stands the panel down, and the release still goes
/// to egui, where the pointer is when it comes, so egui's press ends with
/// the hand's: dropped, egui's button would stay down and the log's hold or
/// a room's drag stick until the next press. It is not let go at the
/// stand-down itself: the hand still holds it, and a stand-down that ends
/// first finds the drag going on. Only where the release may never be
/// reported — the pointer gone from the window — is it let go at once.
/// Egui was shown none of the moves under the overlay, so it hears where
/// the pointer went before the release, and after it that the pointer is
/// gone ([`let_go`]).
fn routed(
    raw: &Raw,
    on_screen: bool,
    inside: bool,
    at: Option<egui::Pos2>,
    ppp: f32,
    captured: &mut Option<egui::PointerButton>,
) -> (Vec<egui::Event>, bool) {
    // No page here acts on a modified click or wheel yet.
    let modifiers = egui::Modifiers::default();
    match raw {
        Raw::Leave => {
            let mut events = let_go(captured, at, !on_screen);
            events.push(egui::Event::PointerGone);
            (events, false)
        }
        Raw::Button { button, down: false } if *captured == Some(pointer_button(button)) => {
            (let_go(captured, at, !on_screen), true)
        }
        // Another button while one is held is the panel's too, and egui
        // acts on one at a time.
        Raw::Button { .. } if captured.is_some() => (Vec::new(), true),
        _ if !on_screen => (Vec::new(), false),
        Raw::Move { .. } => (at.map(egui::Event::PointerMoved).into_iter().collect(), false),
        Raw::Button { button, down: true } if inside => {
            let Some(pos) = at else { return (Vec::new(), false) };
            let button = pointer_button(button);
            *captured = Some(button);
            (vec![egui::Event::PointerButton { pos, button, pressed: true, modifiers }], true)
        }
        Raw::Wheel(wheel) if inside => {
            let (unit, delta) = match wheel {
                Wheel::Lines(lines) => (egui::MouseWheelUnit::Line, egui::vec2(0.0, *lines)),
                Wheel::Pixels(px) => (egui::MouseWheelUnit::Point, egui::vec2(0.0, *px as f32 / ppp)),
            };
            (vec![egui::Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, modifiers }], true)
        }
        _ => (Vec::new(), false),
    }
}

/// The release of the button egui holds, at `at`, if it holds one: the
/// panel lets go of it. `unseen` while the panel stood down, when egui was
/// shown none of the pointer's moves: it hears where the pointer went
/// first, so a press dragged off its control under an overlay is no click
/// on it, as it would not be with the moves seen; and that the pointer is
/// gone after, or it would take it to rest where that move put it and light
/// what is there, under what stands over it.
fn let_go(captured: &mut Option<egui::PointerButton>, at: Option<egui::Pos2>, unseen: bool) -> Vec<egui::Event> {
    let (Some(button), Some(pos)) = (captured.take(), at) else { return Vec::new() };
    let moved = unseen.then_some(egui::Event::PointerMoved(pos));
    let release = egui::Event::PointerButton { pos, button, pressed: false, modifiers: egui::Modifiers::default() };
    let gone = unseen.then_some(egui::Event::PointerGone);
    moved.into_iter().chain([release]).chain(gone).collect()
}

/// The move that the grid is told beside `raw`, which is egui's alone (`ours`)
/// or the grid's too, and after which the chrome holds a press or not
/// (`held`). A move that is egui's alone waits in `unheard`, the last of them;
/// the grid is told it once the hold is over, at the release that ends it or
/// as the pointer leaves the window. One the grid hears itself replaces it.
pub(super) fn told(unheard: &mut Option<Raw>, raw: &Raw, ours: bool, held: bool) -> Option<Raw> {
    match raw {
        Raw::Move { .. } => {
            *unheard = ours.then(|| raw.clone());
            None
        }
        Raw::Button { down: false, .. } if !held => unheard.take(),
        Raw::Leave => unheard.take(),
        _ => None,
    }
}

fn pointer_button(button: &Button) -> egui::PointerButton {
    match button {
        Button::Left => egui::PointerButton::Primary,
        Button::Right => egui::PointerButton::Secondary,
        Button::Middle => egui::PointerButton::Middle,
    }
}

/// What the face's pass leaves the post-processor, on the board. Texture
/// changes pile up until a process takes them, shown or not: the font
/// atlas grows by deltas, and one dropped is a glyph lost for good.
#[derive(Default)]
pub(crate) struct Paint {
    /// The panel's cells this frame; None while no panel is on screen.
    pub area: Option<Rect>,
    /// Where the grid's cells stand in the page's points, which are the
    /// whole window's, as its last pass had them. The page's alone: the
    /// chrome cuts its own holes as it draws.
    pub cells: Option<Cells>,
    /// A new pass since the post-processor last took one: the shapes to
    /// paint from now on (empty to paint none).
    pub jobs: Option<Vec<ClippedPrimitive>>,
    /// What the post-processor paints for the layer, as the last pass that
    /// was news left it, or the frame that took the layer off the screen:
    /// what the next pass is held to ([`Paint::land`]). None before the
    /// first pass.
    pub painted: Option<Vec<ClippedPrimitive>>,
    /// This frame's pass was news: it changed what the layer paints, its
    /// scale or its textures.
    pub fresh: bool,
    pub pixels_per_point: f32,
    pub set: Vec<(TextureId, ImageDelta)>,
    pub free: Vec<TextureId>,
    /// Something drawn over the base layer this frame touches the region:
    /// the page hears no pointer while it is up, and is painted round it
    /// ([`Paint::holes`]).
    pub under: bool,
    /// The face's draw showed the panel this frame.
    pub shown: bool,
    /// The overlays drawn so far this frame: what a panel shown after them
    /// stands under, and what is cut out of its paint.
    pub overlays: Vec<Rect>,
    /// `under` and `overlays` as the last drawn frame left them, put back
    /// when the face skips its draw.
    pub was_under: bool,
    pub were_overlays: Vec<Rect>,
}

impl Paint {
    fn pass(jobs: Vec<ClippedPrimitive>, pixels_per_point: f32, mut delta: egui::TexturesDelta) -> Paint {
        Paint {
            jobs: Some(jobs),
            pixels_per_point,
            // One art's deltas in the order they came, which is the order
            // they must be applied in.
            set: delta.set.drain().flat_map(|(id, deltas)| deltas.into_iter().map(move |d| (id, d))).collect(),
            free: delta.free.drain().collect(),
            ..Paint::default()
        }
    }

    /// This frame's pass of the layer. Texture changes pile up behind any
    /// the post-processor has not taken yet. A pass that paints the shapes
    /// the layer already paints, at the same scale and with no texture
    /// change, is no news: the jobs stay as they were, so the
    /// post-processor paints what it painted and presents nothing for it
    /// ([`Paint::is_news`]). egui runs a pass on every frame the face
    /// draws, and most of them paint what the last one painted: a frame
    /// drawn for a cell that changed elsewhere, or the loop's redraw once a
    /// second, or every frame of a screen that draws every pass.
    pub(super) fn land(&mut self, pass: Paint) {
        let same = pass.set.is_empty()
            && pass.free.is_empty()
            && pass.pixels_per_point == self.pixels_per_point
            && matches!((&pass.jobs, &self.painted), (Some(new), Some(old)) if same_shapes(new, old));
        self.fresh = !same;
        self.set.extend(pass.set);
        self.free.extend(pass.free);
        if !same {
            self.painted.clone_from(&pass.jobs);
            self.jobs = pass.jobs;
            self.pixels_per_point = pass.pixels_per_point;
        }
    }

    /// The layer leaves the screen: it paints nothing from now on.
    pub(super) fn off(&mut self) {
        self.area = None;
        self.jobs = Some(Vec::new());
        self.painted = Some(Vec::new());
    }

    /// What to cut out of the page's paint: each overlay of this frame's that
    /// touches its region, in egui's points, out to whole pixels
    /// ([`Cells::hole`]). The cells under it are the overlay's own, and the
    /// page is painted after them.
    pub(super) fn holes(&self) -> Vec<egui::Rect> {
        let (Some(area), Some(cells)) = (self.area, self.cells) else { return Vec::new() };
        self.overlays.iter().filter(|overlay| overlay.intersects(area)).map(|overlay| cells.hole(*overlay)).collect()
    }

    /// The post-processor must present though no cell changed.
    pub fn is_news(&self) -> bool {
        self.jobs.is_some() || !self.set.is_empty()
    }
}

/// Two passes' shapes paint the same: the same meshes in the same order,
/// each in the same clip rect. A callback is never the same as anything.
pub(crate) fn same_shapes(a: &[ClippedPrimitive], b: &[ClippedPrimitive]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.clip_rect == b.clip_rect
                && matches!((&a.primitive, &b.primitive), (Primitive::Mesh(a), Primitive::Mesh(b)) if a == b)
        })
}

/// egui's paint on the backend's device, owned by the post-processor: the
/// page layer's, then the chrome's over it, through one renderer (the
/// chrome's textures moved to ids of their own, [`remapped`]). The renderer
/// is made on the first pass there is something to paint, so a window that
/// never shows egui never compiles its pipeline.
#[derive(Default)]
pub(crate) struct Painter {
    renderer: Option<egui_wgpu::Renderer>,
    /// Each layer's last pass's shapes: painted again on every process,
    /// since the text blit before them paints the whole surface.
    page: Vec<ClippedPrimitive>,
    chrome: Vec<ClippedPrimitive>,
    pixels_per_point: f32,
    /// What one pass paints: the page's shapes, cut round what the cells drew
    /// over it (`holes`), then the chrome's; made again when any of the three
    /// changes.
    jobs: Vec<ClippedPrimitive>,
    holes: Vec<egui::Rect>,
    stale: bool,
}

impl Painter {
    /// What the board holds for both layers is taken, and `jobs` made again
    /// where it changed. Gives back the textures to set and to free.
    fn take(&mut self, board: &Board) -> (Vec<(TextureId, ImageDelta)>, Vec<TextureId>) {
        let (mut set, mut free, holes) = {
            let mut paint = board.panel();
            if let Some(jobs) = paint.jobs.take() {
                self.page = jobs;
                self.pixels_per_point = paint.pixels_per_point;
                self.stale = true;
            }
            if paint.area.is_none() && !self.page.is_empty() {
                self.page.clear();
                self.stale = true;
            }
            (std::mem::take(&mut paint.set), std::mem::take(&mut paint.free), paint.holes())
        };
        {
            let mut paint = board.chrome();
            if let Some(jobs) = paint.jobs.take() {
                self.chrome = jobs;
                self.pixels_per_point = paint.pixels_per_point;
                self.stale = true;
            }
            if paint.area.is_none() && !self.chrome.is_empty() {
                self.chrome.clear();
                self.stale = true;
            }
            set.append(&mut paint.set);
            free.append(&mut paint.free);
        }
        if holes != self.holes {
            self.holes = holes;
            self.stale = true;
        }
        if std::mem::take(&mut self.stale) {
            self.jobs = holed(self.page.clone(), &[], &self.holes);
            self.jobs.extend_from_slice(&self.chrome);
        }
        (set, free)
    }

    pub(super) fn process(
        &mut self,
        board: &Board,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        surface_config: &wgpu::SurfaceConfiguration,
        surface_view: &wgpu::TextureView,
    ) {
        let (set, free) = self.take(board);
        if set.is_empty() && free.is_empty() && self.jobs.is_empty() {
            return;
        }
        let renderer = self.renderer.get_or_insert_with(|| {
            egui_wgpu::Renderer::new(device, surface_config.format, egui_wgpu::RendererOptions::default())
        });
        for (id, delta) in &set {
            renderer.update_texture(device, queue, *id, delta);
        }
        if !self.jobs.is_empty() {
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [surface_config.width, surface_config.height],
                pixels_per_point: self.pixels_per_point,
            };
            // egui's own callbacks would want buffers submitted first; the
            // panels paint none.
            let _ = renderer.update_buffers(device, queue, encoder, &self.jobs, &screen);
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Panel Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: surface_view,
                    resolve_target: None,
                    // Over the text and the covers, never instead of them.
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            renderer.render(&mut pass.forget_lifetime(), &self.jobs, &screen);
        }
        // What the pass let go of was not in its shapes: freed now, before
        // the submission, is no texture a draw above still samples.
        for id in &free {
            renderer.free_texture(id);
        }
    }
}

/// The faces of both layers, the page's and the chrome's: the system's UI
/// face where it has one — Segoe UI on Windows, San Francisco on a Mac,
/// DejaVu or Noto elsewhere — so they read as the platform's, with egui's
/// own Ubuntu Light and Hack behind it, and the system's CJK face for
/// Japanese and Chinese (as the visualizer's controls borrow it). Behind
/// those, in every language, symbols, kana, hanzi and hangul: the cells'
/// two symbol faces, then one face for each other script in the cells'
/// order (`script_fallbacks`), found by family in the cells' own lists and
/// mapped, not read. A title, an artist's name or a file's is in whatever
/// script it was written in, not the one the player speaks, and has the
/// symbols it was written with (☯, ★). They stand behind the monospace too,
/// where the server's log sets file names in any script. [`STRONG`] is the
/// semibold face, or the regular where there is none, and each CJK face's
/// bold where the system keeps one ([`heavier`]). Each borrowed face is
/// checked the way egui will read it, since egui panics on one it cannot
/// parse. The tests of both layers lay them out with the same.
pub(crate) fn fonts(ctx: &egui::Context) {
    install_fonts(ctx, &rust_i18n::locale());
}

/// [`fonts`], by the name the chrome's tests know them by: the titles were
/// the chrome's alone once, and so were the other scripts' faces.
#[cfg(test)]
pub(crate) fn fonts_for_titles(ctx: &egui::Context) {
    fonts(ctx);
}

/// [`fonts`] with a CJK face for the language's own whatever the language:
/// for a page that names languages in their own scripts and may switch to
/// one of them while it is up (the setup wizard's chip and list name 日本語
/// and 中文 in every language, as the window's cells do with their own
/// fallbacks). The Chinese face in Chinese, else the Japanese one, whose
/// Han draws Chinese's name too. The other scripts' stand behind it as
/// everywhere, since a folder is named in any.
pub(crate) fn fonts_every_script(ctx: &egui::Context) {
    let lang = if &*rust_i18n::locale() == "zh" { "zh" } else { "ja" };
    install_fonts(ctx, lang);
}

/// The faces [`fonts`] describes, with the CJK one for `lang` as the
/// language's own where it has one. Faces that stand already are not set
/// again: egui tells whether a set is new by reading both to their last
/// byte, which brought every mapped face in from the disk, a hundred
/// megabytes of them on Windows, at the setup wizard's first frame in
/// Japanese or Chinese and at a switch between two other languages.
fn install_fonts(ctx: &egui::Context, lang: &str) {
    let id = egui::Id::new("faces-of-the-panel");
    // Every other language has the same faces.
    let own = if matches!(lang, "ja" | "zh") { lang } else { "" };
    if ctx.data(|d| d.get_temp::<String>(id)).as_deref() == Some(own) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, own.to_string()));
    ctx.set_fonts(definitions(lang));
}

/// [`install_fonts`]'s faces as egui is given them: the system's borrowed
/// from the shared copy read once for the process ([`readable`]), the
/// other scripts' from the one map of each ([`mapped`]), the symbols' from
/// the binary and from the map the cells hold (`symbol_face`), so the
/// page's context and the chrome's, and a page's faces set again, hold one
/// copy of each between them. The semibold asks
/// the faces the UI face does, each CJK face's bold (mapped, [`heavier`])
/// just ahead of it where the system keeps one and its semibold is a file
/// heavier than its UI face's (not on a Mac, whose one file is set at 600
/// for it, [`at_semibold`]): a semibold run's kana, hanzi and hangul come
/// from the bold, where egui drew them in the regular beside semibold Latin,
/// and what a bold lacks from its own script's regular before any other
/// script's face, so Han keeps the script's forms whichever of the bolds
/// the system has. A bold stands on the semibold's capitals as its regular
/// does on the UI face's, so where those two are of one family no name moves
/// as its row lights.
fn definitions(lang: &str) -> FontDefinitions {
    definitions_with(lang, system_ui_faces())
}

/// [`definitions`] with the UI face and its semibold looked for at these
/// paths, best first, as [`system_ui_faces`] names the platform's.
fn definitions_with(lang: &str, (regular, strong): (Vec<PathBuf>, Vec<PathBuf>)) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("Ubuntu-Light".into(), Arc::new(FontData::from_static(epaint_default_fonts::UBUNTU_LIGHT)));
    fonts.font_data.insert("Hack".into(), Arc::new(FontData::from_static(epaint_default_fonts::HACK_REGULAR)));
    let mut proportional: Vec<String> = Vec::new();
    let mut bold: Vec<String> = Vec::new();
    if let Some(face) = regular.into_iter().find_map(|path| readable(&path, 0)) {
        fonts.font_data.insert("system-ui".into(), Arc::new(at_regular(face)));
        proportional.push("system-ui".into());
    }
    if let Some(face) = strong.into_iter().find_map(|path| readable(&path, 0)) {
        let face = at_semibold(face, fonts.font_data.get("system-ui").map(|face| &**face));
        fonts.font_data.insert("system-ui-strong".into(), Arc::new(face));
        bold.push("system-ui-strong".into());
    }
    bold.extend(proportional.iter().cloned());
    for list in [&mut proportional, &mut bold] {
        list.push("Ubuntu-Light".into());
        list.push("Hack".into());
    }
    let mut monospace = vec!["Hack".to_string(), "Ubuntu-Light".to_string()];
    let set_down = |words: Option<&Arc<FontData>>, face: &FontData, sample: &str| {
        words.and_then(|words| script_drop(words, face, sample)).unwrap_or(0.0)
    };
    // The bolds only beside a semibold that is a heavier file than the UI
    // face. Where a system has one face of one weight for both, a bold's
    // kana and hanzi would stand heavier than the Latin. Nor beside one set
    // further along the UI face's own file, a Mac's San Francisco: of a
    // Mac's bolds, Hiragino Sans GB's is about a pixel taller than its
    // regular at a pixel a point. A title that played ended a pixel under
    // its row, even raised until its feet were as high as the regular's, and
    // a lit word raised so stood a pixel and a half higher than at rest.
    let bolder = {
        let heft = |name: &String| fonts.font_data.get(name).and_then(|face| weight_of(face));
        let set_further = fonts.font_data.get("system-ui-strong").is_some_and(|face| face.tweak != egui::FontTweak::default());
        heft(&bold[0]) > heft(&proportional[0]) && !set_further
    };
    for Behind { name, mut face, sample, heavier } in faces_behind(lang) {
        // The bold in the semibold alone, set down behind the semibold's own
        // capitals as the regular is behind the UI face's: by the regular's
        // letters, not its own, so that a name lit stands where it stood at
        // rest.
        if let Some(mut heavier) = heavier.filter(|_| bolder) {
            heavier.tweak.y_offset_factor = set_down(fonts.font_data.get(&bold[0]), &face, sample);
            let strong = format!("{name}-strong");
            fonts.font_data.insert(strong.clone(), Arc::new(heavier));
            bold.push(strong);
        }
        face.tweak.y_offset_factor = set_down(fonts.font_data.get(&proportional[0]), &face, sample);
        fonts.font_data.insert(name.clone(), Arc::new(face));
        for list in [&mut proportional, &mut bold, &mut monospace] {
            list.push(name.clone());
        }
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Monospace, monospace);
    fonts.families.insert(FontFamily::Name(STRONG.into()), bold);
    fonts
}

/// The faces behind the UI face and egui's own, in the order egui asks
/// them, each by its name and the letters its ink is measured on
/// ([`script_drop`]): the language's own CJK face where it has one, read
/// ([`readable`]), then what the cells ask behind Hack, in the cells'
/// order: the bundled symbol face, the system's (`symbol_face`), and one
/// for each of their other scripts (`script_faces`, [`mapped_faces`]). The
/// language's own is looked up by family among these only where its face is
/// missing: a family finds another face of the same file, on Windows Yu
/// Gothic UI's Semilight and YaHei UI, where the panel sets Japanese in Yu
/// Gothic and Chinese in YaHei. Each CJK face with its bold where the
/// system keeps one ([`heavier`]).
fn faces_behind(lang: &str) -> Vec<Behind> {
    let mut behind = Vec::new();
    let mut opened = Vec::new();
    let own = cjk_faces(lang).into_iter().find_map(|(path, index)| Some((at_regular(readable(&path, index)?), path)));
    if let Some((face, path)) = own {
        let heavier = heavier(&path, &face);
        opened.push((path, face.index));
        behind.push(Behind { name: "system-cjk".to_string(), face, sample: IDEOGRAPHS, heavier });
    }
    let own = !behind.is_empty();
    behind.push(Behind::symbols("symbols", FontData::from_static(super::SYMBOLS)));
    if let Some((path, bytes)) = super::symbol_face() {
        opened.push((path, 0));
        behind.push(Behind::symbols("system-symbols", FontData::from_static(bytes)));
    }
    let mut scripts = Vec::from(super::script_faces());
    scripts.sort_by_key(|(script, _)| *script != lang);
    scripts.retain(|(script, _)| !own || *script != lang);
    behind.extend(mapped_faces(scripts, opened));
    behind
}

/// A face behind the UI face and egui's own ([`faces_behind`]): its name,
/// the face, the letters its ink is measured on ([`script_drop`]), and its
/// family's bold where the system keeps one ([`heavier`]), which the
/// semibold asks just ahead of it.
struct Behind {
    name: String,
    face: FontData,
    sample: &'static str,
    heavier: Option<FontData>,
}

impl Behind {
    /// A symbol face: measured on its star, and with no bold to ask.
    fn symbols(name: &str, face: FontData) -> Self {
        Behind { name: name.to_string(), face, sample: STAR, heavier: None }
    }
}

/// One face for each of `scripts` in turn: the first of its list the system
/// has, found by family at the index its file keeps it, as the cells find it
/// (`script_fallbacks`), and mapped ([`mapped`]); none where the system has
/// none of them. A face that stands for two scripts (Arial Unicode,
/// WenQuanYi), or is `opened` already as the language's own or the symbols',
/// is asked once. Each with its bold where the system keeps one
/// ([`heavier`]).
fn mapped_faces(
    scripts: Vec<(&'static str, Vec<(PathBuf, &'static str)>)>,
    mut opened: Vec<(PathBuf, u32)>,
) -> Vec<Behind> {
    let mut faces = Vec::new();
    for (script, list) in scripts {
        let found = list.into_iter().find_map(|(path, family)| {
            let bytes = mapped(&path)?;
            let index = super::face_of(bytes, family)?;
            skrifa::FontRef::from_index(bytes, index).ok()?;
            Some((path, index, bytes))
        });
        let Some((path, index, bytes)) = found else { continue };
        if opened.contains(&(path.clone(), index)) {
            continue;
        }
        let mut face = FontData::from_static(bytes);
        face.index = index;
        let face = at_regular(face);
        let heavier = heavier(&path, &face);
        opened.push((path, index));
        let sample = if script == "ko" { HANGUL } else { IDEOGRAPHS };
        faces.push(Behind { name: format!("script-{script}"), face, sample, heavier });
    }
    faces
}

/// The bold of `face`'s family, where the system keeps one: of the faces
/// in `path`, `face`'s file, and in the file beside it that the platform
/// keeps the family's bold in ([`heavier_files`]), one of its family
/// ([`family_of`]), upright and heavier, the nearest to semibold, the
/// heavier of two as near. Yu Gothic UI takes its Semibold (600, as Segoe UI's semibold
/// is) over its Bold; Yu Gothic, YaHei and Malgun Gothic, whose only
/// heavier weight is Bold, take that. Mapped ([`mapped`]), not read: a
/// bold is a second collection of 13 to 17 megabytes, of which a map
/// makes resident only the glyphs drawn. A variable face is its own bold
/// ([`further`]). None where the system keeps no
/// heavier face of the family, or none egui can read.
fn heavier(path: &Path, face: &FontData) -> Option<FontData> {
    use skrifa::MetadataProvider;
    if let Some(bold) = further(face) {
        return Some(bold);
    }
    let weight = |face: &skrifa::FontRef| face.attributes().weight.value();
    let regular = skrifa::FontRef::from_index(&face.font, face.index).ok()?;
    let (family, light) = (family_of(&regular)?, weight(&regular));
    let semibold = skrifa::attribute::Weight::SEMI_BOLD.value();
    // Its own file is searched in the bytes it borrows: the language's own
    // face's are read, not mapped ([`readable`]).
    let own = match &face.font {
        std::borrow::Cow::Borrowed(bytes) => Some(*bytes),
        std::borrow::Cow::Owned(_) => None,
    };
    let mut best: Option<(f32, &'static [u8], u32)> = None;
    for file in heavier_files(path) {
        let Some(bytes) = (if file == path { own.or_else(|| mapped(&file)) } else { mapped(&file) }) else { continue };
        let Ok(collection) = skrifa::raw::FileRef::new(bytes) else { continue };
        for (index, other) in collection.fonts().enumerate() {
            let Ok(other) = other else { continue };
            let heft = weight(&other);
            let upright = other.attributes().style == skrifa::attribute::Style::Normal;
            if heft <= light || !upright || family_of(&other).as_ref() != Some(&family) {
                continue;
            }
            let off = (heft - semibold).abs();
            let nearer = best.is_none_or(|(had, ..)| off < (had - semibold).abs() || (off == (had - semibold).abs() && heft > had));
            if nearer {
                best = Some((heft, bytes, index as u32));
            }
        }
    }
    let (_, bytes, index) = best?;
    let mut face = FontData::from_static(bytes);
    face.index = index;
    Some(face)
}

/// `strong`, what the system has for a semibold, at a weight over that of
/// `words`, its UI face: as it is where it is heavier, else set at 600 where
/// its file goes so far ([`further`]). A Mac keeps every weight of San
/// Francisco in one file, which opens in the regular, so a heading, a row
/// under the pointer and the playing song were drawn as plain as the rest.
fn at_semibold(strong: FontData, words: Option<&FontData>) -> FontData {
    if weight_of(&strong) > words.and_then(weight_of) {
        return strong;
    }
    further(&strong).unwrap_or(strong)
}

/// `face` at a semibold weight, where it is a variable one that goes so far:
/// the same bytes, further along its weight axis. Fedora's Noto Sans CJK and
/// a Mac's San Francisco have every weight in the one file.
fn further(face: &FontData) -> Option<FontData> {
    use skrifa::MetadataProvider;
    let semibold = skrifa::attribute::Weight::SEMI_BOLD.value();
    let axis = skrifa::FontRef::from_index(&face.font, face.index).ok()?.axes().get_by_tag(WEIGHT)?;
    let std::borrow::Cow::Borrowed(bytes) = &face.font else { return None };
    if axis.max_value() < semibold {
        return None;
    }
    let mut bold = FontData::from_static(bytes);
    bold.index = face.index;
    bold.tweak.coords.push(WEIGHT, semibold);
    Some(bold)
}

/// A face's family as its name table gives it, in English where it has
/// it: the typographic family where it names one, so that Yu Gothic UI's
/// Semilight and its Semibold, each a family of its own to an older
/// program, are both Yu Gothic UI; else the family.
fn family_of(face: &skrifa::FontRef) -> Option<String> {
    use skrifa::MetadataProvider;
    use skrifa::string::StringId;
    [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]
        .into_iter()
        .find_map(|id| face.localized_strings(id).english_or_first())
        .map(|name| name.to_string())
}

/// A face's weight, as egui draws it: what a variable face is set to, else
/// what its OS/2 table gives, a variable face's at its default; None where
/// the face can't be read.
fn weight_of(face: &FontData) -> Option<f32> {
    use skrifa::MetadataProvider;
    let set_to: &[(skrifa::Tag, f32)] = face.tweak.coords.as_ref();
    let set_to = set_to.iter().rev().find(|(axis, _)| *axis == WEIGHT).map(|(_, weight)| *weight);
    set_to.or_else(|| skrifa::FontRef::from_index(&face.font, face.index).ok().map(|face| face.attributes().weight.value()))
}

/// The files a CJK face's bold may be in, by the regular's, `path`: its
/// own (Hiragino Sans GB and Apple SD Gothic Neo keep every weight in
/// one), then the one beside it the platform keeps the family's bold in,
/// for each face the panel and the cells look for that has a bold: on
/// Windows Yu Gothic's, Meiryo's, YaHei's and Malgun Gothic's (MS Gothic,
/// SimSun and Gulim have none), on a Mac Hiragino Sans's W6 and Heiti's
/// Medium, on Linux Noto Sans CJK's and NanumGothic's (WenQuanYi and
/// Droid's fallback have none).
fn heavier_files(path: &Path) -> Vec<PathBuf> {
    let beside: &[(&str, &str)] = if cfg!(target_os = "macos") {
        &[("ヒラギノ角ゴシック W3.ttc", "ヒラギノ角ゴシック W6.ttc"), ("STHeiti Light.ttc", "STHeiti Medium.ttc")]
    } else if cfg!(windows) {
        &[("YuGothR.ttc", "YuGothB.ttc"), ("meiryo.ttc", "meiryob.ttc"), ("msyh.ttc", "msyhbd.ttc"), ("malgun.ttf", "malgunbd.ttf")]
    } else {
        &[("NotoSansCJK-Regular.ttc", "NotoSansCJK-Bold.ttc"), ("NanumGothic.ttf", "NanumGothicBold.ttf")]
    };
    let name = path.file_name().and_then(|name| name.to_str());
    let bold = beside.iter().filter(|(regular, _)| name == Some(*regular)).map(|(_, bold)| path.with_file_name(bold));
    std::iter::once(path.to_path_buf()).chain(bold).collect()
}

/// Ideographs that Japanese and Chinese share, whose ink together spans
/// the square an ideograph is drawn in.
const IDEOGRAPHS: &str = "日本語中文";

/// Syllables whose ink together spans the square hangul is drawn in, what a
/// Korean face is measured on: Malgun Gothic and Apple SD Gothic Neo need
/// not carry the ideographs.
const HANGUL: &str = "한국어";

/// What a symbol face is measured on: a symbol that stands on no baseline,
/// its ink about its middle.
const STAR: &str = "★";

/// How far `face`, a CJK or a symbol one, is set down behind `words`, the
/// face its glyphs share a line with, as a share of the size (its tweak's
/// `y_offset_factor`), so that its letters, `sample`'s ([`IDEOGRAPHS`],
/// [`HANGUL`] for a Korean face, or [`STAR`] for a symbol one), stand
/// centred on the capitals of `words`, as a Latin name and a CJK one stand
/// on one row of a list. egui sets a
/// fallback face's baseline where the two faces' line boxes share a middle,
/// which stands each CJK face as high or as low as its line box is deep: Yu
/// Gothic's ideographs rode 3 points over Segoe UI's capitals at 14 points
/// and YaHei's 2 under them with the one share the panel used to give every
/// face. Read off both faces' own metrics and outlines
/// ([`ink_under_middle`]); none where either cannot say. One face takes one
/// share, so the monospace's lines, Hack's, take the UI face's, which
/// stands their ideographs about a point under Hack's capitals' middle at
/// the 12.5 points the pages set paths in, a twelfth of the size (they
/// stood over 2 points off before); a share of their own would take a
/// second copy of the CJK collection, 14 megabytes for Yu Gothic and 20
/// for YaHei.
fn script_drop(words: &FontData, face: &FontData, sample: &str) -> Option<f32> {
    Some(ink_under_middle(words, "H")? - ink_under_middle(face, sample)?)
}

/// How far under the middle of the line box egui gives `face` the middle
/// of the ink of `sample`'s glyphs stands, as a share of the size
/// ([`ink_about_middle`]).
fn ink_under_middle(face: &FontData, sample: &str) -> Option<f32> {
    ink_about_middle(face, sample).map(|(head, foot)| (head + foot) / 2.0)
}

/// How far under the middle of the line box egui gives `face` the ink of
/// `sample`'s glyphs begins and ends, as shares of the size: the line box
/// from the face's ascent over its baseline to its descent and leading under
/// it, the ink the outlines' control points (an outline's own reach, for the
/// straight strokes of an "H" and an ideograph). A variable face's ink is
/// taken at the weight it is set to, its line box as it opens: egui reads
/// each so.
fn ink_about_middle(face: &FontData, sample: &str) -> Option<(f32, f32)> {
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;
    use skrifa::outline::pen::ControlBoundsPen;
    let font = skrifa::FontRef::from_index(&face.font, face.index).ok()?;
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    let em = f32::from(metrics.units_per_em);
    let (charmap, outlines) = (font.charmap(), font.outline_glyphs());
    let set_to: &[(skrifa::Tag, f32)] = face.tweak.coords.as_ref();
    let at = font.axes().location(set_to);
    let mut pen = ControlBoundsPen::new();
    for c in sample.chars() {
        let glyph = outlines.get(charmap.map(c)?)?;
        glyph.draw(DrawSettings::unhinted(Size::unscaled(), &at), &mut pen).ok()?;
    }
    let ink = pen.bounding_box().filter(|_| em > 0.0)?;
    let middle = (metrics.ascent + metrics.descent - metrics.leading) / 2.0;
    Some(((middle - ink.y_max) / em, (middle - ink.y_min) / em))
}

/// Faces' bytes by path, kept for the process's life.
type ByPath = Vec<(PathBuf, Option<&'static [u8]>)>;

/// The faces read from disk, once each for the process's life, by path:
/// their bytes leaked, so egui borrows them (`FontData::from_static`),
/// where it would copy owned bytes into every set of fonts it builds — one
/// copy of a 14 to 20 megabyte CJK collection for each context, and again
/// for each install. At most a UI face's pair and a CJK collection or two
/// are ever read. None for a path that would not read.
static FACES: Mutex<ByPath> = Mutex::new(Vec::new());

/// A face egui can read, from `path`'s `index`th, borrowed from the shared
/// copy ([`FACES`]), which the first ask reads; an ask while another
/// thread reads one waits for it.
fn readable(path: &Path, index: u32) -> Option<FontData> {
    let mut faces = FACES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let bytes = match faces.iter().find(|(read, _)| read == path) {
        Some((_, bytes)) => *bytes,
        None => {
            let bytes = std::fs::read(path).ok().map(|bytes| &*Box::leak(bytes.into_boxed_slice()));
            faces.push((path.to_path_buf(), bytes));
            bytes
        }
    }?;
    drop(faces);
    if skrifa::FontRef::from_index(bytes, index).is_err() {
        eprintln!("gui --window: {} is not a face egui can read", path.display());
        return None;
    }
    let mut face = FontData::from_static(bytes);
    face.index = index;
    Some(face)
}

/// The faces mapped, once each for the process's life, by path, as
/// [`FACES`] keeps the ones read. None for a path that would not map.
static MAPS: Mutex<ByPath> = Mutex::new(Vec::new());

/// A system face mapped once for the process, by path, borrowed by every
/// context: a map costs address space, not memory (`super::map_font`),
/// where a read of each script's face would hold 13 to 55 megabytes of it.
fn mapped(path: &Path) -> Option<&'static [u8]> {
    let mut maps = MAPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, bytes)) = maps.iter().find(|(mapped, _)| mapped == path) {
        return *bytes;
    }
    let bytes = super::map_font(path);
    maps.push((path.to_path_buf(), bytes));
    bytes
}

/// Where each platform keeps its UI face, regular and semibold, best first;
/// on a Mac one file for both ([`at_semibold`]).
fn system_ui_faces() -> (Vec<PathBuf>, Vec<PathBuf>) {
    if cfg!(windows) {
        let fonts = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
            .join("Fonts");
        (vec![fonts.join("segoeui.ttf")], vec![fonts.join("seguisb.ttf"), fonts.join("segoeuib.ttf")])
    } else if cfg!(target_os = "macos") {
        let sf = PathBuf::from("/System/Library/Fonts/SFNS.ttf");
        let helvetica = PathBuf::from("/System/Library/Fonts/Helvetica.ttc");
        (vec![sf.clone(), helvetica.clone()], vec![sf, helvetica])
    } else {
        linux_ui_faces(|path| path.is_file())
    }
}

/// What may be a Linux's UI face, best first: the folder its packages keep
/// the family in, under `/usr/share/fonts`, the regular, and the heavier files
/// of the family, the nearest to semibold first. Noto Sans, as Debian and
/// Ubuntu, Arch and Alpine, and Fedora (a file a weight, or one for all) have
/// it, and in `truetype` itself, where openSUSE's packages put their faces;
/// then DejaVu Sans, as Debian and Ubuntu, older systems, Arch, Fedora and
/// openSUSE have it.
const LINUX_UI_FACES: [(&str, &str, &[&str]); 10] = [
    ("truetype/noto", "NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"]),
    ("noto", "NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"]),
    ("google-noto", "NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"]),
    ("google-noto-vf", "NotoSans[wght].ttf", &["NotoSans[wght].ttf"]),
    ("truetype", "NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"]),
    ("truetype/dejavu", "DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
    ("dejavu", "DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
    ("TTF", "DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
    ("dejavu-sans-fonts", "DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
    ("truetype", "DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
];

/// The first of [`LINUX_UI_FACES`] whose regular is `there`, with the heavier
/// files of that family alone: Debian and Arch leave Noto Sans's semibold out
/// of the package that has its regular, and a heading was in DejaVu's bold
/// beside it, or as plain as the rest.
fn linux_ui_faces(there: impl Fn(&Path) -> bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut families = LINUX_UI_FACES.iter().map(|(folder, regular, heavier)| {
        let folder = Path::new("/usr/share/fonts").join(folder);
        (folder.join(regular), heavier.iter().map(|file| folder.join(file)).collect())
    });
    let found = families.find(|(regular, _)| there(regular));
    found.map(|(regular, heavier)| (vec![regular], heavier)).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const PPP: f32 = 2.0;
    /// A scale whose pixels are an eighth of a point: what is laid out at
    /// it lands on a grid too fine to blur what the faces' places are.
    const FINE: f32 = 8.0;

    /// Where the middle of `s`'s ink stands under the top of its line, laid
    /// out alone in `font`.
    fn ink_middle(ui: &egui::Ui, s: &str, font: egui::FontId) -> f32 {
        let galley = ui.painter().layout_no_wrap(s.to_string(), font, egui::Color32::WHITE);
        let row = &galley.rows[0];
        let (mut top, mut foot) = (f32::MAX, f32::MIN);
        for glyph in &row.row.glyphs {
            let head = row.pos.y + glyph.pos.y + glyph.uv_rect.offset.y;
            (top, foot) = (top.min(head), foot.max(head + glyph.uv_rect.size.y));
        }
        (top + foot) / 2.0
    }

    /// The UI face [`script_drop`] measures the others against.
    fn ui_face() -> FontData {
        let words = system_ui_faces().0.into_iter().find_map(|path| readable(&path, 0));
        words.unwrap_or_else(|| FontData::from_static(epaint_default_fonts::UBUNTU_LIGHT))
    }

    /// The face of `fonts` that `family` asks first, which sets the Latin.
    fn first<'f>(fonts: &'f FontDefinitions, family: &FontFamily) -> &'f FontData {
        &fonts.font_data[&fonts.families[family][0]]
    }

    /// A context that draws with `fonts`, at a pixel a point.
    fn drawn_with(fonts: &FontDefinitions) -> egui::Context {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts.clone());
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        ctx
    }

    /// The CJK faces of `fonts` whose bold the semibold asks, each with it,
    /// by their names.
    fn with_their_bolds(fonts: &FontDefinitions) -> Vec<(&str, &str)> {
        let bolds = fonts.families[&FontFamily::Name(STRONG.into())].iter().filter_map(|name| Some((name.strip_suffix("-strong")?, name.as_str())));
        bolds.filter(|(regular, _)| *regular != "system-ui").collect()
    }

    /// The letters the CJK face of this name is measured on.
    fn sample_of(name: &str) -> &'static str {
        if name == "script-ko" { HANGUL } else { IDEOGRAPHS }
    }

    /// How far under the middle of the capitals of `words` the ink of
    /// `sample` ends in `face`, where `face` is set down to, as a share of
    /// the size.
    fn foot_under_capitals(words: &FontData, face: &FontData, sample: &str) -> Option<f32> {
        Some(ink_about_middle(face, sample)?.1 + face.tweak.y_offset_factor - ink_under_middle(words, "H")?)
    }

    /// The rows of pixels egui paints `sample` on, about the baseline of the
    /// capital before it, at a pixel a point: the first, and the end of the
    /// last.
    fn painted(ctx: &egui::Context, font: egui::FontId, sample: &str) -> (f32, f32) {
        let line = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(format!("H{sample}"), font, egui::Color32::WHITE));
        let glyphs = &line.rows[0].row.glyphs;
        let baseline = glyphs[0].pos.y;
        glyphs[1..].iter().fold((f32::MAX, f32::MIN), |(head, foot), glyph| {
            let top = (glyph.pos.y + glyph.uv_rect.offset.y).round() - baseline;
            (head.min(top), foot.max(top + glyph.uv_rect.size.y))
        })
    }

    /// How many pixels under the baseline of the capital before it egui
    /// stands `letter`, which `font` draws in `face`: it lowers the letter by
    /// the face's share of the size, to a 32nd of a point, and paints it from
    /// the nearest pixel, its ink whole pixels off that.
    fn stands_under_the_capital(ctx: &egui::Context, font: egui::FontId, face: &FontData, letter: char) -> f32 {
        use egui::emath::GuiRounding;
        let (share, ppp) = ((font.size * face.tweak.y_offset_factor).round_ui(), ctx.pixels_per_point());
        let line = ctx.fonts_mut(|fonts| fonts.layout_no_wrap(format!("H{letter}"), font, egui::Color32::WHITE));
        let glyphs = &line.rows[0].row.glyphs;
        ((glyphs[1].pos.y + share) * ppp).round() - (glyphs[0].pos.y * ppp).round()
    }

    /// The numbers of `fonts` that say where a CJK bold's ink ends beside
    /// its regular's, for a failure on a system nobody here can try: the
    /// weights of the UI face and its semibold, and of each bold and its
    /// regular the weight, the foot as the outlines have it, and the pixels
    /// painted at the sizes the rows are set in.
    fn bolds_told(fonts: &FontDefinitions) -> String {
        let (plain, strong) = (FontFamily::Proportional, FontFamily::Name(STRONG.into()));
        let (words, semibold) = (first(fonts, &plain), first(fonts, &strong));
        let ctx = drawn_with(fonts);
        let mut said = format!("the UI face at {:?}, the semibold at {:?}", weight_of(words), weight_of(semibold));
        for (regular, bold) in with_their_bolds(fonts) {
            let sample = sample_of(regular);
            for (name, words, family) in [(regular, words, &plain), (bold, semibold, &strong)] {
                let face = &fonts.font_data[name];
                let foot = foot_under_capitals(words, face, sample);
                said += &format!("; {name} at {:?}, its foot {foot:?} of the size under the capitals' middle", weight_of(face));
                // A face behind another that draws the same letters paints none.
                if drawn_in(fonts, family, sample) == Some(name) {
                    let rows = [12.5, 13.0, 14.0, 16.0].map(|size| (size, painted(&ctx, egui::FontId::new(size, family.clone()), sample)));
                    said += &format!(", painted about the baseline at each size {rows:?}");
                }
            }
        }
        said
    }

    /// What [`bolds_told`] says of the faces in the language spoken: for the tests
    /// of the frame and the rooms that hold a line's ink to its row.
    pub(crate) fn where_the_bolds_end() -> String {
        bolds_told(&definitions(&rust_i18n::locale()))
    }

    /// `sample`'s ink, in the faces for `lang`, stands centred on the
    /// capitals of the UI face, regular and semibold, and as far off the
    /// monospace's as the two faces' capitals stand off their lines' middles;
    /// in a bold as far off the centre as its regular's letters set it.
    fn stands_centred(lang: &str, sample: &str) {
        let (words, hack) = (ui_face(), FontData::from_static(epaint_default_fonts::HACK_REGULAR));
        let share = ink_under_middle(&words, "H").expect("the UI face's capitals") - ink_under_middle(&hack, "H").expect("Hack's capitals");
        let (fonts, strong) = (definitions(lang), FontFamily::Name(STRONG.into()));
        let drawn = drawn_in(&fonts, &strong, sample);
        let bold = with_their_bolds(&fonts).into_iter().find(|(_, bold)| drawn == Some(*bold)).map(|(_, bold)| &fonts.font_data[bold]);
        let raised = bold.and_then(|bold| Some(script_drop(first(&fonts, &strong), bold, sample)? - bold.tweak.y_offset_factor)).unwrap_or(0.0);
        let ctx = egui::Context::default();
        install_fonts(&ctx, lang);
        ctx.set_pixels_per_point(FINE);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let off = |font: egui::FontId| ink_middle(ui, sample, font.clone()) - ink_middle(ui, "H", font);
            for size in [12.0, 12.5, 13.0, 14.0, 16.0, 22.0] {
                for (font, want) in [(egui::FontId::proportional(size), 0.0), (egui::FontId::new(size, strong.clone()), -raised * size)] {
                    let off = off(font.clone());
                    assert!((off - want).abs() <= 0.25, "{lang} {font:?}: the middle of {sample} {off} under the capitals', not {want}; {}", bolds_told(&fonts));
                }
                let (off, want) = (off(egui::FontId::monospace(size)), share * size);
                assert!((off - want).abs() <= 0.25, "{lang} the monospace at {size}: the middle of {sample} {off} under the capitals', not the UI face's {want}");
            }
        });
        out.textures_delta.clear();
    }

    /// The face of `fonts` that egui draws every letter of `sample` in, in
    /// `family`: the first asked that has each of them; None where none
    /// has, or two share them.
    fn drawn_in<'f>(fonts: &'f FontDefinitions, family: &FontFamily, sample: &str) -> Option<&'f str> {
        use skrifa::MetadataProvider;
        let first = |c: char| {
            fonts.families[family].iter().find(|name| {
                let face = &fonts.font_data[*name];
                skrifa::FontRef::from_index(&face.font, face.index).is_ok_and(|face| face.charmap().map(c).is_some_and(|glyph| glyph != skrifa::GlyphId::NOTDEF))
            })
        };
        let face = sample.chars().next().and_then(first)?;
        sample.chars().all(|c| first(c) == Some(face)).then_some(face.as_str())
    }

    /// Words in each script the system has a face for, by the script. No
    /// space among them: egui counts a letter of the face its own box comes
    /// from, Hack's, as missing.
    fn words_in_the_scripts_here() -> Vec<(&'static str, &'static str)> {
        let kept = |list: &[(PathBuf, &'static str)]| {
            list.iter().any(|(path, family)| super::super::map_font(path).is_some_and(|bytes| super::super::face_of(bytes, family).is_some()))
        };
        let scripts = super::super::script_faces().into_iter().filter(|(_, list)| kept(list));
        scripts
            .map(|(script, _)| match script {
                "ja" => (script, "かなカナ日本語"),
                "zh" => (script, "中文汉语"),
                _ => (script, HANGUL),
            })
            .collect()
    }

    /// The UI face, its semibold and the monospace.
    fn families() -> [egui::FontId; 3] {
        [egui::FontId::proportional(13.0), egui::FontId::new(13.0, FontFamily::Name(STRONG.into())), egui::FontId::monospace(13.0)]
    }

    /// A CJK name stands centred on the capitals of a Latin one beside it,
    /// whichever CJK face the system lends (Yu Gothic for Japanese, YaHei
    /// for Chinese on Windows), as the language list's rows set 日本語 and
    /// 中文 between Deutsch and English: in the UI face, regular and
    /// semibold, within a quarter of a point on the fine grid (on the
    /// window's, at a scale of 2, within the pixel and a half that each
    /// ink's edges and the baseline landing on it leaves), where they stood
    /// 3 points off with the share every face was given; in the monospace,
    /// which takes the UI face's share, as far off Hack's capitals as the
    /// two faces' capitals stand off their lines' middles, read off their
    /// own outlines and metrics, within the same quarter of a point — about
    /// a twelfth of the size under them in Segoe UI, a seventh over them in
    /// a face as short over its baseline as Calibri. And in English, in the
    /// face the cells find for the script (Yu Gothic UI on Windows). A system
    /// with no CJK face has nothing to check.
    #[test]
    fn a_cjk_name_stands_centred_on_the_capitals_beside_it() {
        for lang in ["ja", "zh"] {
            if !cjk_faces(lang).into_iter().any(|(path, index)| readable(&path, index).is_some()) {
                continue;
            }
            stands_centred(lang, IDEOGRAPHS);
        }
        if drawn_in(&definitions("en"), &FontFamily::Proportional, IDEOGRAPHS) == Some("script-ja") {
            stands_centred("en", IDEOGRAPHS);
        }
    }

    /// A hangul name stands centred on the capitals beside it, whatever the
    /// language, as a CJK name does: in every face within the same quarter
    /// of a point, the Korean face set down by its own syllables. With no
    /// share Malgun Gothic's would ride a third of a point over Segoe UI's
    /// capitals at 14 points and half a point at 22, and stand a point under
    /// Arial's. A system with no Korean face, or with another script's that
    /// draws hangul before it, has nothing to check.
    #[test]
    fn a_hangul_name_stands_centred_on_the_capitals_beside_it() {
        for lang in ["en", "ja", "zh"] {
            if drawn_in(&definitions(lang), &FontFamily::Proportional, HANGUL) == Some("script-ko") {
                stands_centred(lang, HANGUL);
            }
        }
    }

    /// Each script's face behind the UI face is set down by the ink of its
    /// own letters, never by another's share, and the symbol faces by their
    /// star's: the Chinese one too, which draws only what the Japanese one
    /// before it lacks and so stands in no line the centring tests measure.
    #[test]
    fn each_face_behind_is_set_down_by_its_own_letters() {
        let fonts = definitions("en");
        let capitals = ink_under_middle(&ui_face(), "H").expect("the UI face's capitals");
        let faces = [
            ("symbols", STAR, capitals),
            ("system-symbols", STAR, capitals),
            ("script-ja", IDEOGRAPHS, capitals),
            ("script-zh", IDEOGRAPHS, capitals),
            ("script-ko", HANGUL, capitals),
        ];
        for (name, sample, capitals) in faces {
            let Some(face) = fonts.font_data.get(name) else { continue };
            let drop = ink_under_middle(face, sample).map_or(0.0, |ink| capitals - ink);
            assert_eq!(face.tweak.y_offset_factor, drop, "{name}");
        }
        assert!(ink_under_middle(&fonts.font_data["symbols"], STAR).is_some(), "the bundled face has the star");
    }

    /// Both layers draw the symbols a title may carry wherever the cells do:
    /// what the bundled symbol face has, and what the system's has, in the UI
    /// face, its semibold and the monospace alike. A system with no symbol
    /// face has the first alone.
    #[test]
    fn egui_draws_the_symbols_that_the_cells_draw() {
        use skrifa::MetadataProvider;
        // Read off the faces: egui counts a glyph of the face its own box
        // comes from as missing, which may be the UI face.
        let has = |face: &FontData, c: char| {
            skrifa::FontRef::from_index(&face.font, face.index).is_ok_and(|face| face.charmap().map(c).is_some_and(|glyph| glyph != skrifa::GlyphId::NOTDEF))
        };
        let fonts = definitions("en");
        let mut wanted: Vec<char> = super::super::BEYOND_HACK.chars().collect();
        if let Some((path, bytes)) = super::super::symbol_face() {
            // A yin and yang, a moon, a star, two hearts, a skull, a cross.
            let symbols = "\u{262f}\u{263e}\u{2726}\u{2764}\u{2665}\u{2620}\u{271d}";
            let face = FontData::from_static(bytes);
            let its: Vec<char> = symbols.chars().filter(|c| has(&face, *c)).collect();
            assert!(!its.is_empty(), "{}", path.display());
            wanted.extend(its);
        }
        for family in [FontFamily::Proportional, FontFamily::Name(STRONG.into()), FontFamily::Monospace] {
            for c in &wanted {
                assert!(fonts.families[&family].iter().any(|name| has(&fonts.font_data[name], *c)), "{family:?}: {c:?}");
            }
        }
    }

    /// A title, an artist's name or a file's is in whatever script it was
    /// written in, on a page as on the chrome: an English player's page has
    /// a face for each script the cells find one of the system's for, in
    /// the UI face, its semibold and the monospace alike, where Stats, Admin
    /// and the MP3 tab drew a box for each letter. The page holds the
    /// chrome's very faces. A system with no such face has no letters to
    /// check.
    #[test]
    fn a_page_draws_a_title_in_any_script() {
        let _en = crate::setup::tests::in_locale("en");
        let panel = Panel::new(Arc::new(Board::default()));
        let screen = Rect::new(0, 0, 100, 30);
        assert!(panel.show(screen, screen, &mut |_| {}).is_none(), "no window, no pass");
        assert!(panel.show_chrome(screen, Claims::default(), &[], &mut |_, _| (Vec::new(), None)).is_none(), "nor one of the chrome's");
        let live = panel.lock();
        for layer in [&live.page, &live.chrome] {
            // egui takes the faces it is given as a pass begins.
            layer.ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        }
        for (script, words) in words_in_the_scripts_here() {
            for font in &families() {
                assert!(live.page.ctx.fonts_mut(|fonts| fonts.has_glyphs(font, words)), "{script} in {font:?}: {words}");
            }
        }
        let faces = |layer: &Layer| -> Vec<String> { layer.ctx.fonts(|fonts| fonts.definitions().font_data.keys().cloned().collect()) };
        assert_eq!(faces(&live.page), faces(&live.chrome), "the chrome's very faces");
    }

    /// A folder is named in any script, and the setup wizard lists the
    /// folders of the machine it stands on: in English it draws hanzi and
    /// hangul beside the kana that its list of languages brought.
    #[test]
    fn the_wizard_draws_a_folder_named_in_any_script() {
        let _en = crate::setup::tests::in_locale("en");
        let ctx = egui::Context::default();
        fonts_every_script(&ctx);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        for (script, words) in words_in_the_scripts_here() {
            for font in &families() {
                assert!(ctx.fonts_mut(|fonts| fonts.has_glyphs(font, words)), "{script} in {font:?}: {words}");
            }
        }
    }

    /// The player's own words stand as they did before the faces for the
    /// other scripts came behind them, as tall and as wide: a face behind
    /// serves only what the ones before it lack.
    #[test]
    fn the_faces_behind_leave_the_players_own_words_as_they_were() {
        let context = |fonts: FontDefinitions| {
            let ctx = egui::Context::default();
            ctx.set_fonts(fonts);
            ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
            ctx
        };
        let mut before = definitions("en");
        for faces in before.families.values_mut() {
            faces.retain(|name| ["system-ui", "system-ui-strong", "Ubuntu-Light", "Hack"].contains(&name.as_str()));
        }
        let (before, now) = (context(before), context(definitions("en")));
        for font in &families() {
            let set = |ctx: &egui::Context| {
                ctx.fonts_mut(|fonts| (fonts.row_height(font), fonts.layout_no_wrap("Library: Auto DJ 47:13".to_string(), font.clone(), egui::Color32::WHITE).size()))
            };
            assert_eq!(set(&now), set(&before), "{font:?}");
        }
    }

    /// A face that stands for two scripts (Arial Unicode on a Mac, WenQuanYi
    /// on Linux), or is asked already (the language's own, the symbols'), is
    /// asked once; a file the system lacks, or one with no face of the
    /// family, gives way to the next of its list; and a script whose list has
    /// none is left out.
    #[test]
    fn a_face_that_stands_for_two_scripts_is_asked_once() {
        let face = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/mStreamSymbols-Regular.ttf");
        let lacked = (PathBuf::from("no such folder/no such face.ttf"), "mStream Symbols");
        let found = (face.clone(), "mStream Symbols");
        let scripts = vec![
            ("zh", vec![lacked.clone(), (face.clone(), "no such family"), found.clone()]),
            ("ja", vec![found]),
            ("ko", vec![lacked]),
        ];
        let named = |opened: Vec<(PathBuf, u32)>| -> Vec<String> { mapped_faces(scripts.clone(), opened).into_iter().map(|face| face.name).collect() };
        assert_eq!(named(Vec::new()), ["script-zh"], "the first script's, and no second copy of it");
        assert!(named(vec![(face, 0)]).is_empty(), "the language's own, opened already");
    }

    /// The language's own face is looked for in every file the cells look
    /// for its script's in. Fedora keeps Noto's in a folder that only the
    /// cells knew: the visualizer's controls, which ask no other face, spoke
    /// English there to a Japanese or Chinese player whose system had one.
    #[test]
    fn the_languages_own_face_is_looked_for_wherever_the_cells_look() {
        for (script, list) in super::super::script_faces().into_iter().filter(|(script, _)| *script != "ko") {
            let own = cjk_faces(script);
            for (path, family) in list {
                assert!(own.iter().any(|(known, _)| *known == path), "{script}: {family} in {}", path.display());
            }
        }
    }

    /// A variable text face that Windows has, and a copy of it that says it
    /// opens in its lightest weight, as Fedora's Noto Sans CJK opens in Thin;
    /// None where there is none.
    fn a_variable_face() -> Option<[FontData; 2]> {
        let windows = std::env::var_os("WINDIR").map(PathBuf::from)?;
        let bytes = std::fs::read(windows.join("Fonts/bahnschrift.ttf")).ok()?;
        let mut thin = bytes.clone();
        // The axis' record in `fvar`, which comes after the table that names
        // it: its tag, then its least, its opening and its most.
        let axis = bytes.windows(4).rposition(|tag| tag == b"wght")?;
        thin.copy_within(axis + 4..axis + 8, axis + 8);
        Some([bytes, thin].map(|bytes| FontData::from_static(Box::leak(bytes.into_boxed_slice()))))
    }

    /// A variable face that opens in another weight than the regular is set
    /// at the regular one, where its letters would be hairlines beside the
    /// UI face's; one that opens in the regular is left as it is. Either is
    /// its own bold: the same bytes, further along the same axis.
    #[test]
    fn a_variable_face_is_set_at_the_regular_weight_and_is_its_own_bold() {
        let Some([own, thin]) = a_variable_face() else {
            eprintln!("skipped: no variable face on this system");
            return;
        };
        assert_eq!(crate::viz_window::overlay::regular_weight(&own.font, 0), None, "it opens in the regular");
        assert_eq!(crate::viz_window::overlay::regular_weight(&thin.font, 0), Some(400.0));
        // How thick the stem of an "I" is drawn: this face gives its letters
        // one width at every weight, so the width of a word would not tell.
        let stem = |face: &FontData| {
            let ctx = egui::Context::default();
            let mut fonts = FontDefinitions::empty();
            fonts.font_data.insert("face".into(), Arc::new(face.clone()));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.insert(family, vec!["face".into()]);
            }
            ctx.set_fonts(fonts);
            ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
            let letter = ctx.fonts_mut(|fonts| fonts.layout_no_wrap("I".into(), egui::FontId::proportional(400.0), egui::Color32::WHITE));
            letter.rows[0].row.glyphs[0].uv_rect.size.x
        };
        for (as_found, moves) in [(own, false), (thin, true)] {
            let face = at_regular(as_found.clone());
            assert_eq!(weight_of(&face), Some(400.0));
            let (opens, regular) = (stem(&as_found), stem(&face));
            assert_eq!(regular > opens, moves, "drawn heavier than it opens in: {opens} wide there, {regular} here");
            let bold = heavier(Path::new("no such folder/bahnschrift.ttf"), &face).expect("its own bold");
            assert!(one_copy(&bold, &face) && bold.index == face.index);
            assert_eq!(weight_of(&bold), Some(600.0));
            assert!(stem(&bold) > regular, "drawn heavier, as its bold is");
        }
    }

    /// A variable text face that Windows has, named for the UI face and for
    /// its semibold, as [`system_ui_faces`] names a Mac's San Francisco;
    /// None where there is none.
    fn one_file_for_both() -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
        let face = std::env::var_os("WINDIR").map(PathBuf::from)?.join("Fonts/bahnschrift.ttf");
        readable(&face, 0)?;
        Some((vec![face.clone()], vec![face]))
    }

    /// How wide egui draws the stem of an "I" in `family`, at 100 points: a
    /// variable face may give its letters one width at every weight, as
    /// Bahnschrift does, so its words' widths would not tell.
    fn stem(fonts: &FontDefinitions, family: &FontFamily) -> f32 {
        let letter = drawn_with(fonts).fonts_mut(|fonts| fonts.layout_no_wrap("I".to_string(), egui::FontId::new(100.0, family.clone()), egui::Color32::WHITE));
        letter.rows[0].row.glyphs[0].uv_rect.size.x
    }

    /// Where the UI face and its semibold are one variable file, as a Mac's
    /// San Francisco is, the semibold is set at 600 and drawn so: it was read
    /// at the weight the file opens in, the UI face's own, and a heading, a
    /// lit row and the playing song had the letters of every other line. The
    /// CJK faces' bolds are not asked beside it. Tried on the system's own
    /// faces, which a Mac must have in such a file, and with Bahnschrift on
    /// Windows; a system with neither has nothing to check.
    #[test]
    fn a_semibold_in_the_ui_faces_own_file_is_set_at_600_and_drawn_heavier() {
        let (words, strong) = (FontFamily::Proportional, FontFamily::Name(STRONG.into()));
        for (what, paths) in [("this system's faces", Some(system_ui_faces())), ("Bahnschrift for both", one_file_for_both())] {
            let Some(paths) = paths else {
                eprintln!("skipped: {what}, which this system has not");
                continue;
            };
            let named = format!("{what}, of {paths:?}");
            let fonts = definitions_with("en", paths);
            let (ui, semibold) = (first(&fonts, &words), first(&fonts, &strong));
            let goes_so_far = semibold.variation_axes().iter().any(|axis| axis.tag == WEIGHT && axis.range.max >= 600.0);
            if !(one_copy(ui, semibold) && goes_so_far) {
                if cfg!(target_os = "macos") {
                    panic!("{named}: a Mac's two faces are no one file of every weight, {:?} and {:?}", weight_of(ui), weight_of(semibold));
                }
                continue;
            }
            let (light, heavy) = (weight_of(ui), weight_of(semibold));
            let (thin, thick) = (stem(&fonts, &words), stem(&fonts, &strong));
            assert!(heavy == Some(600.0) && heavy > light, "{named}: the UI face at {light:?}, the semibold at {heavy:?}, their stems {thin} and {thick}");
            assert!(thick > thin, "{named}: the UI face's stem {thin} at {light:?}, the semibold's {thick} at {heavy:?}");
            let bolds = with_their_bolds(&fonts);
            assert!(bolds.is_empty(), "{named}: bolds beside a semibold set at {heavy:?}: {bolds:?}");
        }
    }

    /// A CJK name stays on its pixels as its row lights: beside a capital,
    /// egui stands a bold's letter on the pixel where it stands the
    /// regular's, at the sizes the rows are set in and at every usual scale.
    /// Centred by its own letters, as every bold was before, Malgun Gothic's
    /// went down one, at 13 points and 125 or 150 %. One beside another
    /// family's semibold, whose capitals stand elsewhere in the line than the
    /// UI face's, is not held to this; and a system with no bold, or one that
    /// asks none, as a Mac, has nothing to check.
    #[test]
    fn a_cjk_bold_stands_where_its_regular_does() {
        let (plain, strong) = (FontFamily::Proportional, FontFamily::Name(STRONG.into()));
        for lang in ["en", "ja", "zh"] {
            let fonts = definitions(lang);
            let [words, semibold] = [&plain, &strong].map(|family| ink_about_middle(first(&fonts, family), "H"));
            if words != semibold {
                continue;
            }
            // Each face in a family of its own, behind the face of its words
            // alone: in English the first of them draws the others' letters.
            let pairs = with_their_bolds(&fonts);
            let alone = |name: &str| FontFamily::Name(name.into());
            let mut apart = fonts.clone();
            for (name, family) in pairs.iter().flat_map(|&(regular, bold)| [(regular, &plain), (bold, &strong)]) {
                apart.families.insert(alone(name), vec![fonts.families[family][0].clone(), name.to_string()]);
            }
            let ctx = drawn_with(&apart);
            for (ppp, size) in [1.0, 1.25, 1.5, 1.75, 2.0].into_iter().flat_map(|ppp| [(ppp, 12.5), (ppp, 13.0)]) {
                ctx.set_pixels_per_point(ppp);
                ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
                for &(regular, bold) in &pairs {
                    let letter = sample_of(regular).chars().next().expect("a letter");
                    let stands = |name: &str| {
                        let font = egui::FontId::new(size, alone(name));
                        stands_under_the_capital(&ctx, font, &fonts.font_data[name], letter)
                    };
                    let what = format!("{lang}, {bold} at {size} points and {ppp} pixels a point");
                    assert_eq!(stands(bold), stands(regular), "{what}; {}", bolds_told(&fonts));
                }
            }
        }
    }

    /// Beside another family's semibold, as DejaVu's bold is on a Linux with
    /// Noto Sans and not its semibold, a CJK bold stands on that face's
    /// capitals as its regular stands on the UI face's. Its regular's share
    /// of the size as it is would stand it a twentieth of the size too low
    /// there. Tried in the system's faces, and on Windows with Arial's bold
    /// beside Segoe UI; a system with no bold has nothing to check.
    #[test]
    fn a_cjk_bold_stands_on_the_semibolds_own_capitals() {
        let arial = std::env::var_os("WINDIR").map(|windows| PathBuf::from(windows).join("Fonts/arialbd.ttf"));
        let beside = arial.filter(|path| readable(path, 0).is_some()).map(|path| (system_ui_faces().0, vec![path]));
        let (plain, strong) = (FontFamily::Proportional, FontFamily::Name(STRONG.into()));
        for paths in std::iter::once(system_ui_faces()).chain(beside) {
            for lang in ["en", "ja", "zh"] {
                let fonts = definitions_with(lang, paths.clone());
                // How far a face is set down from the capitals it stands behind.
                let from = |family: &FontFamily, name: &str| {
                    let capitals = ink_under_middle(first(&fonts, family), "H")?;
                    Some(fonts.font_data[name].tweak.y_offset_factor - capitals)
                };
                for (regular, bold) in with_their_bolds(&fonts) {
                    let (Some(at_rest), Some(lit)) = (from(&plain, regular), from(&strong, bold)) else { continue };
                    // Far under a font's own unit: arithmetic's.
                    let same = (lit - at_rest).abs() <= 1e-5;
                    assert!(same, "{lang}, beside {:?}: {bold} at {lit} of the size, {regular} at {at_rest}", paths.1);
                }
            }
        }
    }

    /// The weight the file of `face` opens in, whatever weight it is set to.
    fn opens_at(face: &FontData) -> Option<f32> {
        weight_of(&FontData { tweak: egui::FontTweak::default(), ..face.clone() })
    }

    /// Whether two faces borrow one copy of the same bytes.
    fn one_copy(a: &FontData, b: &FontData) -> bool {
        let (std::borrow::Cow::Borrowed(a), std::borrow::Cow::Borrowed(b)) = (&a.font, &b.font) else { return false };
        std::ptr::eq(*a, *b)
    }

    /// The order the faces are asked in, in each language: the UI face,
    /// egui's own and, in Japanese and Chinese alone, the CJK face at the
    /// path and index `cjk_faces` names, set down by its own ink; then the
    /// other scripts' in the cells' order (the two symbol faces, then
    /// Japanese, Chinese, Korean: the first draws the ideographs they
    /// share), the language's own never among those: by family Japanese
    /// would have turned to Yu Gothic UI's Semilight and Chinese to YaHei UI
    /// on Windows, where both layers are set in Yu Gothic and YaHei. The
    /// semibold's CJK bolds aside, which
    /// `the_semibold_asks_each_cjk_faces_bold_just_ahead_of_it` checks.
    #[test]
    fn the_languages_own_script_is_asked_first_and_the_others_behind_it() {
        let (regular, strong) = system_ui_faces();
        let found = |paths: Vec<PathBuf>| paths.iter().any(|path| readable(path, 0).is_some());
        let (regular, strong) = (found(regular), found(strong));
        for lang in ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"] {
            let fonts = definitions(lang);
            let own = cjk_faces(lang).into_iter().find_map(|(path, index)| Some(at_regular(readable(&path, index)?)));
            let asked = |faces: &[(&'static str, bool)]| -> Vec<&'static str> { faces.iter().filter(|(_, found)| *found).map(|(name, _)| *name).collect() };
            let behind = [("Ubuntu-Light", true), ("Hack", true), ("system-cjk", own.is_some())];
            let mut scripts = ["ja", "zh", "ko"];
            scripts.sort_by_key(|script| *script != lang);
            let scripts = scripts.iter().map(|script| format!("script-{script}")).filter(|name| fonts.font_data.contains_key(name));
            let symbols = [("symbols", true), ("system-symbols", super::super::symbol_face().is_some())];
            let behind_them: Vec<String> = asked(&symbols).into_iter().map(String::from).chain(scripts).collect();
            for (family, want) in [
                (FontFamily::Proportional, asked(&[&[("system-ui", regular)][..], &behind].concat())),
                (FontFamily::Name(STRONG.into()), asked(&[&[("system-ui-strong", strong), ("system-ui", regular)][..], &behind].concat())),
                (FontFamily::Monospace, asked(&[("Hack", true), ("Ubuntu-Light", true), ("system-cjk", own.is_some())])),
            ] {
                let cjk_bold = |name: &&String| name.ends_with("-strong") && *name != "system-ui-strong";
                let asked: Vec<String> = fonts.families[&family].iter().filter(|name| !cjk_bold(name)).cloned().collect();
                let (first, others) = asked.split_at(want.len());
                assert_eq!(first, &want[..], "{lang} {family:?}: the UI face, egui's own and the language's");
                assert_eq!(others, &behind_them[..], "{lang} {family:?}: then the others', in the cells' order");
            }
            let Some(own) = own else { continue };
            assert!(matches!(lang, "ja" | "zh"), "{lang} borrows no CJK face");
            let cjk = &fonts.font_data["system-cjk"];
            assert!(one_copy(cjk, &own) && cjk.index == own.index, "{lang}: the face at cjk_faces' path and index");
            let (capitals, ink) = (ink_under_middle(&ui_face(), "H"), ink_under_middle(&own, IDEOGRAPHS));
            let drop = capitals.zip(ink).map_or(0.0, |(capitals, ink)| capitals - ink);
            assert_eq!(cjk.tweak, egui::FontTweak { y_offset_factor: drop, ..own.tweak }, "{lang}: set down by its own ink");
            assert!(!fonts.font_data.contains_key(&format!("script-{lang}")), "{lang}: its own script is not asked by family too");
        }
        let _en = crate::setup::tests::in_locale("en");
        let installed = |install: fn(&egui::Context)| -> Vec<String> {
            let ctx = egui::Context::default();
            install(&ctx);
            ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
            ctx.fonts(|fonts| fonts.definitions().font_data.keys().cloned().collect())
        };
        let named = |fonts: FontDefinitions| -> Vec<String> { fonts.font_data.into_keys().collect() };
        assert_eq!(installed(fonts), named(definitions("en")), "a page's and the chrome's");
        assert_eq!(installed(fonts_every_script), named(definitions("ja")), "the wizard's");
    }

    /// A Linux's headings are in the family of the rest, whichever it has and
    /// wherever its packages put it. What each has here is what their lists of
    /// files said at the end of 2026, but for openSUSE's, whose folder is known
    /// and not its files.
    #[test]
    fn a_linuxs_semibold_is_of_its_ui_faces_family() {
        let debian = ["truetype/noto/NotoSans-Regular.ttf", "truetype/noto/NotoSans-Bold.ttf", "truetype/dejavu/DejaVuSans.ttf", "truetype/dejavu/DejaVuSans-Bold.ttf"];
        let extra = [&["truetype/noto/NotoSans-SemiBold.ttf"][..], &debian].concat();
        let fedora = ["google-noto-vf/NotoSans[wght].ttf", "dejavu-sans-fonts/DejaVuSans.ttf", "dejavu-sans-fonts/DejaVuSans-Bold.ttf"];
        let files = ["google-noto/NotoSans-Regular.ttf", "google-noto/NotoSans-SemiBold.ttf", "google-noto/NotoSans-Bold.ttf"];
        let arch = ["noto/NotoSans-Regular.ttf", "noto/NotoSans-Bold.ttf", "TTF/DejaVuSans.ttf", "TTF/DejaVuSans-Bold.ttf"];
        let suse = ["truetype/NotoSans-Regular.ttf", "truetype/NotoSans-Bold.ttf", "truetype/DejaVuSans.ttf", "truetype/DejaVuSans-Bold.ttf"];
        let at = |file: &str| Path::new("/usr/share/fonts").join(file);
        for (what, has, want) in [
            ("Debian", &debian[..], Some((debian[0], debian[1]))),
            ("Debian with fonts-noto-extra", &extra, Some((debian[0], extra[0]))),
            ("Debian without Noto Sans", &debian[2..], Some((debian[2], debian[3]))),
            ("Fedora", &fedora, Some((fedora[0], fedora[0]))),
            ("Fedora with a file a weight", &files, Some((files[0], files[1]))),
            ("Fedora without Noto Sans", &fedora[1..], Some((fedora[1], fedora[2]))),
            ("Arch", &arch, Some((arch[0], arch[1]))),
            ("Arch without Noto Sans", &arch[2..], Some((arch[2], arch[3]))),
            ("openSUSE", &suse, Some((suse[0], suse[1]))),
            ("openSUSE without Noto Sans", &suse[2..], Some((suse[2], suse[3]))),
            ("another", &["truetype/liberation/LiberationSans-Regular.ttf"], None),
        ] {
            let there = |path: &Path| has.iter().any(|file| at(file) == path);
            let (regular, heavier) = linux_ui_faces(there);
            let first = |paths: Vec<PathBuf>| paths.into_iter().find(|path| there(path));
            assert_eq!(first(regular).zip(first(heavier)), want.map(|(regular, heavier)| (at(regular), at(heavier))), "{what}");
        }
    }

    /// The semibold sets kana, hanzi and hangul in the CJK faces' bolds
    /// where the system keeps one, where it set them in the regular faces
    /// beside semibold Latin and lost the cue: each bold just ahead of its
    /// own regular, so a letter the bold lacks comes from its own script's
    /// face before another script's bold, and the ideographs keep the
    /// script's forms. Otherwise it asks the UI face's faces in the UI
    /// face's order, whichever of the bolds the system has, all, some or
    /// none; and the monospace asks none of them. Each bold is of its
    /// regular's family and heavier, stands where its regular does
    /// (`a_cjk_bold_stands_where_its_regular_does`) and draws what its
    /// regular draws in the UI face. All that the system keeps are asked
    /// where its semibold is a heavier file than its UI face, and none where
    /// it is not, nor where the one file is set heavier for it, as a Mac's.
    /// On Windows, where the bolds are kept beside the regulars, the
    /// language's own face takes Yu Gothic's and YaHei's Bold and the
    /// others' Yu Gothic UI's Semibold, nearer than its Bold to the 600 of
    /// Segoe UI's, YaHei UI's Bold and Malgun Gothic's.
    #[test]
    fn the_semibold_asks_each_cjk_faces_bold_just_ahead_of_it() {
        let strong = FontFamily::Name(STRONG.into());
        let read = |face: &FontData| Some((family_of(&skrifa::FontRef::from_index(&face.font, face.index).ok()?), weight_of(face)?));
        let bold_of = |name: &str| format!("{name}-strong");
        let beside: Vec<_> = std::iter::once(system_ui_faces()).chain(one_file_for_both()).collect();
        for (lang, paths) in ["en", "ja", "zh"].into_iter().flat_map(|lang| beside.iter().map(move |paths| (lang, paths))) {
            let fonts = definitions_with(lang, paths.clone());
            let regular = &fonts.families[&FontFamily::Proportional];
            let mut want: Vec<String> = Vec::new();
            if !regular.iter().any(|name| name == "system-ui") && fonts.font_data.contains_key("system-ui-strong") {
                want.push("system-ui-strong".into());
            }
            for name in regular {
                if fonts.font_data.contains_key(&bold_of(name)) {
                    want.push(bold_of(name));
                }
                want.push(name.clone());
            }
            assert_eq!(fonts.families[&strong], want, "{lang}: each bold just ahead of its own regular");
            assert!(!fonts.families[&FontFamily::Monospace].iter().any(|name| name.ends_with("-strong")), "{lang}: the monospace asks no bold");
            // None beside a semibold whose file opens no heavier than the UI
            // face, as where a system has one file for both; else each.
            let bolder = opens_at(first(&fonts, &strong)) > weight_of(first(&fonts, &FontFamily::Proportional));
            let kept = faces_behind(lang).into_iter().filter(|face| face.heavier.is_some() && bolder);
            let kept: Vec<String> = kept.map(|face| bold_of(&face.name)).collect();
            let asked: Vec<&str> = with_their_bolds(&fonts).into_iter().map(|(_, bold)| bold).collect();
            assert_eq!(asked, kept, "{lang}, beside {paths:?}: {}", bolds_told(&fonts));
            for name in regular.iter().filter(|name| name.starts_with("system-cjk") || name.starts_with("script-")) {
                let Some(heavy) = fonts.font_data.get(&bold_of(name)) else { continue };
                let (family, weight) = read(heavy).expect("a face egui reads");
                let (own, light) = read(&fonts.font_data[name]).expect("a face egui reads");
                assert!(family.is_some() && family == own && weight > light, "{lang} {name}: {family:?} {weight} is not a bold of {own:?} {light}");
            }
            for sample in [IDEOGRAPHS, "かなカナ", HANGUL] {
                let Some(face) = drawn_in(&fonts, &FontFamily::Proportional, sample) else { continue };
                let heavy = bold_of(face);
                let want = if fonts.font_data.contains_key(&heavy) { heavy.as_str() } else { face };
                assert_eq!(drawn_in(&fonts, &strong, sample), Some(want), "{lang}: the semibold's {sample}");
            }
        }
        if !cfg!(windows) {
            return;
        }
        // The stand-in faces' folders keep the regulars alone, and ask none;
        // nor does one whose semibold's file is no heavier than its UI face.
        let folder = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Fonts");
        let kept = |files: [&str; 2]| files.iter().all(|file| folder.join(file).exists());
        let bolder = |fonts: &FontDefinitions| {
            let named = |name: &str| fonts.font_data.get(name).map(|face| &**face);
            named("system-ui-strong").and_then(opens_at) > named("system-ui").and_then(weight_of)
        };
        let (ja, zh, en) = (definitions("ja"), definitions("zh"), definitions("en"));
        for (fonts, name, files, weight) in [
            (&ja, "system-cjk-strong", ["YuGothR.ttc", "YuGothB.ttc"], 700.0),
            (&zh, "system-cjk-strong", ["msyh.ttc", "msyhbd.ttc"], 700.0),
            (&en, "script-ja-strong", ["YuGothR.ttc", "YuGothB.ttc"], 600.0),
            (&en, "script-zh-strong", ["msyh.ttc", "msyhbd.ttc"], 700.0),
            (&en, "script-ko-strong", ["malgun.ttf", "malgunbd.ttf"], 700.0),
        ] {
            let asked = fonts.font_data.get(name).map(|face| read(face).expect("a face egui reads").1);
            assert_eq!(asked, (kept(files) && bolder(fonts)).then_some(weight), "{name}: {} beside {}", files[1], files[0]);
        }
    }

    /// The pointer's events in order, the panel on screen or stood down for
    /// each, the pointer inside the region throughout: what egui was given
    /// of them, and what the grid was kept from.
    fn feed(steps: &[(Raw, bool)], captured: &mut Option<egui::PointerButton>) -> (Vec<egui::Event>, Vec<bool>) {
        let at = Some(pos2(40.0, 30.0));
        let (mut given, mut ours) = (Vec::new(), Vec::new());
        for (raw, on_screen) in steps {
            let (events, alone) = routed(raw, *on_screen, true, at, PPP, captured);
            given.extend(events);
            ours.push(alone);
        }
        (given, ours)
    }

    fn button(down: bool) -> Raw {
        Raw::Button { button: Button::Left, down }
    }

    fn release_at(event: &egui::Event) -> Option<egui::Pos2> {
        match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(*pos),
            _ => None,
        }
    }

    #[test]
    fn a_release_while_the_panel_stands_down_still_lets_go_of_eguis_press() {
        let mut captured = None;
        let moved = Raw::Move { x: 80.0, y: 60.0 };
        // Pressed on the panel, then an overlay comes up mid-drag: the moves
        // under it are not egui's, and the press is not let go by the
        // stand-down itself.
        let (given, ours) = feed(&[(button(true), true), (moved.clone(), false)], &mut captured);
        assert_eq!(ours, [true, false], "the press is egui's, a move under the overlay the grid's too");
        assert_eq!(given.len(), 1, "only the press: {given:?}");
        assert_eq!(captured, Some(egui::PointerButton::Primary), "the hand still holds it");
        // The release comes under the overlay: egui hears it, where the
        // pointer is, and the grid does not.
        let (given, ours) = feed(&[(button(false), false)], &mut captured);
        assert_eq!(ours, [true]);
        assert_eq!(given.iter().find_map(release_at), Some(pos2(40.0, 30.0)), "{given:?}");
        assert!(matches!(given.last(), Some(egui::Event::PointerGone)), "and that the pointer is gone after it: {given:?}");
        assert_eq!(captured, None);
        // Nothing held, a release under an overlay is the grid's.
        let (given, ours) = feed(&[(button(false), false)], &mut captured);
        assert!(given.is_empty() && ours == [false], "{given:?}");
    }

    /// A page under a dialog of the cells' hears no pointer, and still has
    /// the passes egui asked for: the frame owes them, and the loop wakes
    /// for the next one. Asked by the one question that kept the pointer
    /// from it, the page had none, so the spinner of a room that waits, and
    /// the server's log beside it, stood until the dialog went.
    #[test]
    fn a_page_under_a_dialog_keeps_its_own_passes() {
        let board = Arc::new(Board::default());
        let panel = Panel::new(board.clone());
        let page = Rect::new(17, 2, 83, 22);
        let soon = Instant::now();
        panel.lock().page.repaint_at = Some(soon);
        assert!(!panel.wants_pass() && panel.wake_at().is_none(), "no page on screen");
        board.begin_frame();
        board.panel_drawn(page, Cells::opening(Rect::new(0, 0, 100, 30)), Paint::default());
        board.overlay(Rect::new(17, 4, 66, 14));
        board.end_frame(true);
        assert!(!board.panel_hears(), "a dialog over it");
        assert!(panel.wants_pass() && panel.wake_at() == Some(soon), "and its passes go on");
    }

    /// A page under a dialog of the cells' is painted round it: the shape
    /// beside it whole, the page's ground on every side of it, nothing where
    /// it stands, though the page's own paint is no news; the same while the
    /// face skips its draw, and all of it as the dialog goes.
    /// An overlay apart from the page cuts nothing. The whole page was left
    /// out before, so a room was a blank field round the dialog.
    #[test]
    fn a_page_is_painted_round_what_the_cells_drew_over_it() {
        let board = Board::default();
        let mut painter = Painter::default();
        let (grid, page, dialog) = (Rect::new(0, 0, 100, 30), Rect::new(17, 2, 83, 22), Rect::new(40, 8, 30, 8));
        let cells = Cells::opening(grid);
        let (whole, over) = (cells.rect(page), cells.rect(dialog));
        let (beside, beneath) = (cells.rect(Rect::new(20, 4, 10, 2)), cells.rect(Rect::new(45, 10, 10, 2)));
        // One frame with the page and `overlay`, or a skipped one: the clip
        // rects of what the post-processor paints from it.
        let mut frame = |drew: bool, overlay: Option<Rect>| -> Vec<egui::Rect> {
            board.begin_frame();
            if drew {
                let jobs = vec![mesh_job(whole), mesh_job(beside), mesh_job(beneath)];
                board.panel_drawn(page, cells, Paint { jobs: Some(jobs), pixels_per_point: 1.0, ..Paint::default() });
            }
            if let Some(overlay) = overlay {
                board.overlay(overlay);
            }
            board.end_frame(drew);
            let _ = painter.take(&board);
            painter.jobs.iter().map(|job| job.clip_rect).collect()
        };
        let bare = frame(true, None);
        assert_eq!(bare, [whole, beside, beneath], "nothing over it: all of it");
        assert!(board.panel_hears());
        let under = frame(true, Some(dialog));
        assert!(!board.panel_hears(), "the dialog over it: it hears no pointer");
        assert!(under.contains(&beside), "what stands beside it is painted: {under:?}");
        assert!(!under.iter().any(|clip| clip.intersect(over).is_positive()), "nothing over the dialog: {under:?}");
        let ground: f32 = under.iter().filter(|clip| **clip != beside).map(|clip| clip.area()).sum();
        assert_eq!(ground, whole.area() - over.area(), "its ground on every side: {under:?}");
        assert_eq!(frame(false, None), under, "a skipped draw leaves it as it was");
        assert!(!board.panel_hears(), "and the pointer the dialog's");
        assert_eq!(frame(true, None), bare, "the dialog gone: all of it again");
        assert_eq!(frame(true, Some(Rect::new(0, 26, 40, 2))), bare, "an overlay apart from it cuts nothing");
    }

    #[test]
    fn a_stand_down_that_ends_first_finds_the_drag_going_on() {
        let mut captured = None;
        let moved = Raw::Move { x: 80.0, y: 60.0 };
        let steps = [(button(true), true), (moved.clone(), false), (moved, true), (button(false), true)];
        let (given, ours) = feed(&steps, &mut captured);
        assert_eq!(ours, [true, false, false, true]);
        assert!(matches!(given[1], egui::Event::PointerMoved(_)), "the drag goes on once the panel is back: {given:?}");
        assert!(release_at(&given[2]).is_some(), "and ends with the hand's release: {given:?}");
        assert_eq!(captured, None);
    }

    #[test]
    fn the_pointer_gone_from_the_window_lets_go_at_once_and_other_buttons_wait() {
        let mut captured = None;
        let right = Raw::Button { button: Button::Right, down: true };
        let (given, ours) = feed(&[(button(true), true), (right, true)], &mut captured);
        assert_eq!(ours, [true, true], "a second button while one is held is the panel's");
        assert_eq!(given.len(), 1, "and egui acts on one: {given:?}");
        let (given, _) = feed(&[(Raw::Leave, false)], &mut captured);
        assert!(given.iter().any(|e| release_at(e).is_some()), "a release that may never come is made now: {given:?}");
        assert!(matches!(given.last(), Some(egui::Event::PointerGone)), "and the pointer gone after it: {given:?}");
        assert_eq!(captured, None);
    }

    #[test]
    fn a_press_dragged_off_its_control_under_an_overlay_is_no_click() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
        let control = egui::Rect::from_min_size(pos2(30.0, 20.0), egui::vec2(20.0, 20.0));
        let clicks = std::cell::Cell::new(0);
        let run = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                if ui.interact(control, egui::Id::new("probe"), egui::Sense::click()).clicked() {
                    clicks.set(clicks.get() + 1);
                }
            });
            out.textures_delta.clear();
        };
        let (on, off) = (pos2(40.0, 30.0), pos2(150.0, 80.0));
        let mut captured = None;
        let mut step = |raw: Raw, on_screen: bool, at: egui::Pos2| {
            let (events, _) = routed(&raw, on_screen, control.contains(at), Some(at), PPP, &mut captured);
            run(events);
        };
        // On screen, pressed and let go on the control: a click, the probe
        // sees it.
        step(Raw::Move { x: 80.0, y: 60.0 }, true, on);
        step(button(true), true, on);
        step(button(false), true, on);
        assert_eq!(clicks.get(), 1, "the probe's own click");
        // Pressed on it, an overlay up, the pointer far off it under the
        // overlay (egui shown none of it), let go there: no click.
        step(button(true), true, on);
        step(Raw::Move { x: 300.0, y: 160.0 }, false, off);
        step(button(false), false, off);
        assert_eq!(clicks.get(), 1, "a press dragged off its control is no click");
        assert!(!ctx.input(|i| i.pointer.any_down()), "and egui holds no button");
    }

    /// A page of two controls, told what a panel's passes tell it: the
    /// pass that hears `events` and the one egui asks for after it, which
    /// is the one on screen, and which of the two controls it lights.
    fn two_controls(ctx: &egui::Context, events: Vec<egui::Event>) -> [bool; 2] {
        let mut lit = [false; 2];
        for events in [events, Vec::new()] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                lit = [ONE, OTHER].map(|at| {
                    let control = egui::Rect::from_center_size(at, egui::vec2(20.0, 20.0));
                    ui.interact(control, egui::Id::new("control").with(at.x as i32), egui::Sense::click_and_drag()).hovered()
                });
            });
            out.textures_delta.clear();
        }
        lit
    }

    const ONE: egui::Pos2 = pos2(40.0, 30.0);
    const OTHER: egui::Pos2 = pos2(150.0, 80.0);

    /// A control lit under the pointer lets go as a dialog of the cells'
    /// comes up, and as it goes the one the pointer is on lights, with no
    /// move: where the hand went meanwhile the page never heard. Untold of
    /// either, the page's first control stayed lit under the dialog and
    /// after it.
    #[test]
    fn a_control_lets_go_as_a_dialog_comes_and_lights_where_the_pointer_is_as_it_goes() {
        let ctx = egui::Context::default();
        let (mut follows, mut captured) = (false, None);
        let _ = two_controls(&ctx, Vec::new());
        let up = crossed(&mut follows, true, false, Some(ONE)).into_iter().collect();
        assert_eq!(two_controls(&ctx, up), [true, false], "nothing over the page: the control under the pointer");
        assert_eq!(crossed(&mut follows, true, false, Some(ONE)), None, "said once");
        let gone = crossed(&mut follows, false, false, Some(ONE)).into_iter().collect();
        assert_eq!(two_controls(&ctx, gone), [false, false], "a dialog up: nothing lights");
        let (under, _) = routed(&Raw::Move { x: 300.0, y: 160.0 }, false, true, Some(OTHER), PPP, &mut captured);
        assert_eq!(two_controls(&ctx, under), [false, false], "nor where the hand goes under it");
        let back = crossed(&mut follows, true, false, Some(OTHER)).into_iter().collect();
        assert_eq!(two_controls(&ctx, back), [false, true], "gone: the control the pointer is on now");
        // Out of the window as the dialog went: egui heard it leave.
        assert_eq!(crossed(&mut follows, false, false, None), Some(egui::Event::PointerGone));
        assert_eq!(crossed(&mut follows, true, false, None), None, "nowhere to say");
    }

    /// A drag begun on the page before a dialog came is the hand's until it
    /// lets go, so nothing is said as the dialog comes; its release ends it
    /// under the dialog, and leaves no pointer on the page: the control
    /// under the release stays unlit until the dialog goes. The dialog gone
    /// first, the page hears where the drag went.
    #[test]
    fn a_drag_begun_before_a_dialog_ends_with_its_release_and_lights_nothing() {
        let ctx = egui::Context::default();
        let (mut follows, mut captured) = (true, None);
        let _ = two_controls(&ctx, Vec::new());
        let mut feed = |raw: Raw, hears: bool, at: egui::Pos2, held: bool| {
            let (events, ours) = routed(&raw, hears, true, Some(at), PPP, &mut captured);
            assert_eq!((ours, captured.is_some()), (matches!(raw, Raw::Button { .. }), held), "{raw:?}");
            events
        };
        let _ = two_controls(&ctx, feed(button(true), true, ONE, true));
        assert_eq!(crossed(&mut follows, false, true, Some(ONE)), None, "the hand holds it");
        let _ = two_controls(&ctx, feed(Raw::Move { x: 300.0, y: 160.0 }, false, OTHER, true));
        assert!(ctx.input(|i| i.pointer.any_down()), "held on under the dialog");
        let lit = two_controls(&ctx, feed(button(false), false, OTHER, false));
        assert_eq!(lit, [false, false], "let go under the dialog: nothing there lights");
        assert_eq!(ctx.input(|i| (i.pointer.hover_pos(), i.pointer.any_down())), (None, false), "no button, and no pointer");
        let back = crossed(&mut follows, true, false, Some(OTHER)).into_iter().collect();
        assert_eq!(two_controls(&ctx, back), [false, true], "the dialog gone: where the pointer is");
        let _ = two_controls(&ctx, feed(button(true), true, OTHER, true));
        assert_eq!(crossed(&mut follows, false, true, Some(OTHER)), None);
        assert_eq!(crossed(&mut follows, true, true, Some(ONE)), Some(egui::Event::PointerMoved(ONE)), "gone first: the drag goes on from there");
    }

    #[test]
    fn an_egui_caret_lifts_to_the_cell_under_it() {
        // The room's cells under its first row at 100×30, and the same
        // region in points at 8×16 points a cell, starting at 136,32.
        let cells = Rect::new(17, 2, 83, 22);
        let points = egui::Rect::from_min_size(egui::pos2(136.0, 32.0), egui::vec2(83.0 * 8.0, 22.0 * 16.0));
        assert_eq!(cell_under(egui::pos2(136.0, 32.0), points, cells), Position { x: 17, y: 2 });
        assert_eq!(cell_under(egui::pos2(136.0 + 8.0 * 10.0 + 3.0, 32.0 + 16.0 * 5.0 + 15.9), points, cells), Position { x: 27, y: 7 });
        // A point on the region's far edge is in its last cell, never past.
        assert_eq!(cell_under(points.max, points, cells), Position { x: 99, y: 23 });
        assert_eq!(cell_under(egui::pos2(0.0, 0.0), points, cells), Position { x: 17, y: 2 }, "before it, its first");
        // A caret whose foot is the top edge of row 8 stands in row 7.
        let foot = egui::pos2(136.0 + 8.0 * 10.0 + 3.0, 32.0 + 16.0 * 6.0);
        assert_eq!(caret_cell(foot, points, cells), Position { x: 27, y: 7 }, "the caret's own row, not the one under it");
        assert_eq!(caret_cell(foot + egui::vec2(0.0, 1.0), points, cells), Position { x: 27, y: 8 });
    }

    /// What a rect takes of the cells is what stands under it, in a part of the
    /// window as in the whole, and never more than the pass's screen.
    #[test]
    fn a_rect_takes_what_it_stands_on_of_the_cells() {
        let cells = Rect { x: 17, y: 2, width: 100, height: 30 };
        let points = egui::Rect::from_min_size(egui::pos2(136.0, 32.0), egui::vec2(800.0, 480.0));
        let whole = Patch::from(Rect { x: 19, y: 4, width: 8, height: 2 });
        let parts = Patch { left: 18.75, top: 4.25, right: 27.25, bottom: 5.75 };
        for (what, (x0, y0, x1, y1), want) in [
            ("whole cells", (152.0, 64.0, 216.0, 96.0), whole),
            ("parts of them", (150.0, 68.0, 218.0, 92.0), parts),
            ("all, and past them", (0.0, 0.0, 2000.0, 2000.0), cells.into()),
        ] {
            let got = cells_over(egui::Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), points, cells);
            let off = [got.left - want.left, got.top - want.top, got.right - want.right, got.bottom - want.bottom];
            assert!(off.iter().all(|by| by.abs() < 0.001), "{what}: {got:?}");
        }
    }

    /// Each pixel of the window is on a list, or off it, as egui has it, whatever
    /// size the window is dragged to: where its cells are a hair taller than the 16
    /// points they were laid out by, the list begins inside one, under the foot of
    /// its field. A press there let go of what was still being composed, for the
    /// whole of that cell was the list's.
    #[test]
    fn a_pixel_is_on_a_list_where_egui_has_it_so() {
        let list = egui::Rect::from_min_max(pos2(140.0, 100.0), pos2(600.0, 220.0));
        for (width, height, ppp) in [(800, 480, 1.0), (800, 488, 1.0), (1366, 705, 1.0), (1920, 1017, 1.25), (1614, 988, 2.0)] {
            let points = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32) / ppp);
            let window = super::super::input::Grid { width, height, cols: 100, rows: 30 };
            let rows = cells_over(list, points, Rect::new(0, 0, 100, 30));
            let middle = (300.0 * ppp, 150.0 * ppp);
            let along = (0..width).map(|px| (px as f32, middle.1)).chain((0..height).map(|px| (middle.0, px as f32)));
            for (x, y) in along {
                let at = pos2(x.floor() + 0.5, y.floor() + 0.5) / ppp;
                let held = rows.holds(window.spot(f64::from(x), f64::from(y)));
                assert_eq!(held, list.contains(at), "{width}×{height} at {ppp}: {at:?}");
            }
        }
    }

    #[test]
    fn egui_holds_no_button_once_it_hears_the_forwarded_release() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
        let run = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |_| {});
            out.textures_delta.clear();
        };
        let mut captured = None;
        let (pressed, _) = feed(&[(button(true), true)], &mut captured);
        run(pressed);
        assert!(ctx.input(|i| i.pointer.primary_down()), "egui holds the press");
        let (released, _) = feed(&[(button(false), false)], &mut captured);
        run(released);
        assert!(!ctx.input(|i| i.pointer.any_down()), "and lets it go with the hand");
    }

    // ── The two layers ──────────────────────────────────────────────────

    /// The pointer on screen with both layers up, inside the page's region
    /// or not, on a cell the chrome claims a primary press on or not, and
    /// none it claims a secondary one on.
    fn seat(in_page: bool, claimed: bool) -> Seat {
        Seat { page_on: true, chrome_on: true, in_page, claimed, context: false, popup: false, at: Some(pos2(40.0, 30.0)), ppp: PPP }
    }

    fn right(down: bool) -> Raw {
        Raw::Button { button: Button::Right, down }
    }

    fn pressed_by(events: &[egui::Event]) -> bool {
        events.iter().any(|e| matches!(e, egui::Event::PointerButton { pressed: true, .. }))
    }

    /// A primary press on a cell the chrome claims is the chrome's alone,
    /// and so are its drag's moves and its release: were the moves the grid's
    /// too, a queue item dragged over the room would light its rows. The page
    /// hears that the pointer went; a second button meanwhile is the chrome's
    /// to swallow.
    #[test]
    fn a_primary_press_on_a_claimed_cell_is_the_chromes_with_its_release() {
        let mut holds = Holds::default();
        let press = route_both(&button(true), seat(false, true), &mut holds);
        assert!(press.ours && pressed_by(&press.chrome), "{press:?}");
        assert_eq!(holds.chrome, Some(egui::PointerButton::Primary));
        assert!(matches!(press.page[..], [egui::Event::PointerGone]), "the page lets go of its hover: {press:?}");
        let moved = route_both(&Raw::Move { x: 1.0, y: 1.0 }, seat(true, false), &mut holds);
        assert!(moved.ours && moved.page.is_empty() && !moved.chrome.is_empty(), "the drag is the chrome's alone: {moved:?}");
        // The mini player came up under the hand: its cells hear the moves.
        let off = route_both(&Raw::Move { x: 1.0, y: 1.0 }, Seat { chrome_on: false, ..seat(false, false) }, &mut holds);
        assert!(!off.ours && off.chrome.is_empty(), "off screen it hears none: {off:?}");
        let other = route_both(&right(true), seat(true, false), &mut holds);
        assert!(other.ours && other.page.is_empty() && other.chrome.is_empty(), "another button while it is held: {other:?}");
        let release = route_both(&button(false), seat(true, false), &mut holds);
        assert!(release.ours && release.chrome.iter().any(|e| release_at(e).is_some()), "{release:?}");
        assert_eq!(holds, Holds::default());
    }

    /// A press off the chrome's cells goes where it went before: inside the
    /// page's region the page's, outside it the grid's, which the chrome
    /// leaves alone until its release — though the release lands on a cell
    /// the chrome claims, and a press there meanwhile is not the chrome's.
    /// The release gives the chrome back where the pointer rests, no button
    /// with it: quick config, which the split's chevron opens on the grid's
    /// press, showed no hand under a pointer that had not moved since.
    #[test]
    fn a_press_the_grid_took_is_the_grids_until_its_release() {
        let rests = |events: &[egui::Event]| matches!(events, [egui::Event::PointerMoved(at)] if *at == pos2(40.0, 30.0));
        let mut holds = Holds::default();
        let page = route_both(&button(true), seat(true, false), &mut holds);
        assert!(page.ours && pressed_by(&page.page) && holds.page.is_some(), "{page:?}");
        assert!(matches!(page.chrome[..], [egui::Event::PointerGone]), "the chrome lets go of its hover: {page:?}");
        let dragged = route_both(&Raw::Move { x: 1.0, y: 1.0 }, seat(false, true), &mut holds);
        assert!(dragged.chrome.is_empty() && !dragged.page.is_empty(), "a page's drag onto the strip is the page's: {dragged:?}");
        let release = route_both(&button(false), seat(false, true), &mut holds);
        assert!(release.ours && release.page.iter().any(|e| release_at(e).is_some()), "and so is its release: {release:?}");
        assert!(rests(&release.chrome), "the chrome hears where the pointer rests: {release:?}");

        let grid = route_both(&button(true), seat(false, false), &mut holds);
        assert!(!grid.ours && grid.page.is_empty() && holds.grid == Some(egui::PointerButton::Primary), "{grid:?}");
        let moved = route_both(&Raw::Move { x: 1.0, y: 1.0 }, seat(false, true), &mut holds);
        assert!(moved.chrome.is_empty() && !moved.ours, "the chrome hears no move while the grid holds: {moved:?}");
        let other = route_both(&right(true), seat(false, true), &mut holds);
        assert!(other.chrome.is_empty() && !other.ours, "another button meanwhile is the grid's too: {other:?}");
        let other = route_both(&right(false), seat(false, true), &mut holds);
        assert!(other.chrome.is_empty(), "its release leaves the primary's hold: {other:?}");
        let up = route_both(&button(false), seat(false, true), &mut holds);
        assert!(!up.ours && rests(&up.chrome), "the grid's release, on a claimed cell, the pointer back with no button: {up:?}");
        assert_eq!(holds, Holds::default());
        let next = route_both(&button(true), seat(false, true), &mut holds);
        assert!(next.ours && pressed_by(&next.chrome), "free again: {next:?}");
    }

    /// A right press on a cell the chrome claims for one (the Library frame's,
    /// where it opens a queue item's sheet) is the chrome's alone, and so is
    /// its release; the drag's moves are the chrome's and not the page's, the
    /// page hears that the pointer went, and a primary press meanwhile is the
    /// chrome's to swallow. Left to the grid, which registers nothing on the
    /// frame's cells, the press would open nothing; were the release the
    /// grid's, egui would hold its button down until the next press. Off
    /// screen, with another button held, or with the pointer nowhere, the
    /// chrome takes none.
    #[test]
    fn a_right_press_on_a_cell_the_chrome_claims_for_one_is_the_chromes_with_its_release() {
        // The right button's press or release alone, where the pointer is.
        let alone = |events: &[egui::Event], down: bool| {
            let at = pos2(40.0, 30.0);
            matches!(events, [egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, .. }] if *pos == at && *pressed == down)
        };
        for claimed in [true, false] {
            let mut holds = Holds::default();
            let press = route_both(&right(true), Seat { context: true, ..seat(false, claimed) }, &mut holds);
            assert!(press.ours && alone(&press.chrome, true), "{press:?}");
            assert_eq!(holds, Holds { chrome: Some(egui::PointerButton::Secondary), ..Holds::default() });
            assert!(matches!(press.page[..], [egui::Event::PointerGone]), "the page lets go of its hover: {press:?}");
            let moved = route_both(&Raw::Move { x: 1.0, y: 1.0 }, seat(true, false), &mut holds);
            assert!(moved.ours && moved.page.is_empty() && !moved.chrome.is_empty(), "the drag is the chrome's alone: {moved:?}");
            for down in [true, false] {
                let other = route_both(&button(down), seat(true, true), &mut holds);
                assert!(other.ours && other.page.is_empty() && other.chrome.is_empty(), "another button while it is held: {other:?}");
            }
            let release = route_both(&right(false), seat(true, false), &mut holds);
            assert!(release.ours && release.page.is_empty() && alone(&release.chrome, false), "{release:?}");
            assert_eq!(holds, Holds::default());
        }
        // In the page's region the claimed cell is still the chrome's; off
        // screen, under another hold, or with the pointer nowhere, it is not.
        let context = Seat { context: true, ..seat(true, true) };
        let press = route_both(&right(true), context, &mut Holds::default());
        assert!(press.ours && alone(&press.chrome, true), "{press:?}");
        for (seat, held) in [
            (Seat { chrome_on: false, ..context }, Holds::default()),
            (Seat { at: None, ..context }, Holds::default()),
            (context, Holds { grid: Some(egui::PointerButton::Primary), ..Holds::default() }),
            (context, Holds { page: Some(egui::PointerButton::Primary), ..Holds::default() }),
        ] {
            let mut holds = held;
            let press = route_both(&right(true), seat, &mut holds);
            assert!(holds.chrome.is_none() && !pressed_by(&press.chrome), "{held:?} {seat:?}: {press:?}");
        }
    }

    /// A right press on a cell the chrome claims for a primary press alone
    /// is still the grid's with its release, or the page's in its region:
    /// the strip's row, the server menu and quick config claim none, so what
    /// they heard they hear, and the cells under them keep their sheets. The
    /// two lists are read apart: a cell may be in either, or both, or none.
    #[test]
    fn a_right_press_where_the_chrome_claims_only_primary_presses_is_still_the_grids() {
        for popup in [false, true] {
            let at = Seat { popup, ..seat(false, true) };
            let mut holds = Holds::default();
            let press = route_both(&right(true), at, &mut holds);
            assert!(!press.ours && press.page.is_empty(), "{press:?}");
            assert!(matches!(press.chrome[..], [egui::Event::PointerGone]), "the chrome hears only that it went: {press:?}");
            assert_eq!(holds, Holds { grid: Some(egui::PointerButton::Secondary), ..Holds::default() });
            let release = route_both(&right(false), at, &mut holds);
            assert!(!release.ours && matches!(release.chrome[..], [egui::Event::PointerMoved(_)]), "and where it rests: {release:?}");
            assert_eq!(holds, Holds::default());
        }
        let mut holds = Holds::default();
        let page = route_both(&right(true), seat(true, true), &mut holds);
        assert!(page.ours && pressed_by(&page.page) && holds.page == Some(egui::PointerButton::Secondary), "in the region the page's: {page:?}");

        let (strip, menu, queue) = (Rect::new(0, 0, 100, 1), Rect::new(60, 1, 30, 6), Rect::new(64, 1, 36, 23));
        let claims = Claims { live: vec![strip, queue], context: vec![queue], popup: false };
        for (cell, primary, secondary) in [(Position { x: 5, y: 0 }, true, false), (Position { x: 70, y: 9 }, true, true), (Position { x: 30, y: 9 }, false, false)] {
            assert_eq!((claims.holds(cell), claims.holds_context(cell)), (primary, secondary), "{cell:?}");
        }
        let popup = Claims { live: vec![menu], context: Vec::new(), popup: true };
        assert!(popup.holds(Position { x: 70, y: 2 }) && !popup.holds_context(Position { x: 70, y: 2 }));
    }

    /// The wheel over a cell the chrome claims for both buttons is still the
    /// grid's, and so is a middle press with its release: the GUI scrolls the
    /// queue at its columns itself. In the page's region they are the page's
    /// as before; a wheel while the chrome holds a press is no release of it.
    #[test]
    fn the_wheel_over_a_cell_the_chrome_claims_for_both_is_still_the_grids() {
        let both = Seat { context: true, ..seat(false, true) };
        for raw in [Raw::Wheel(Wheel::Lines(1.0)), Raw::Wheel(Wheel::Pixels(12.0))] {
            let mut holds = Holds::default();
            let out = route_both(&raw, both, &mut holds);
            assert!(!out.ours && out.page.is_empty() && out.chrome.is_empty(), "{raw:?} is the grid's: {out:?}");
            assert_eq!(holds, Holds::default());
            let out = route_both(&raw, Seat { in_page: true, ..both }, &mut holds);
            assert!(out.ours && !out.page.is_empty() && out.chrome.is_empty(), "{raw:?} in the region the page's: {out:?}");
            route_both(&right(true), both, &mut holds);
            let out = route_both(&raw, both, &mut holds);
            assert!(!out.ours && out.chrome.is_empty() && holds.chrome == Some(egui::PointerButton::Secondary), "{raw:?} while the chrome holds: {out:?}");
        }
        let mut holds = Holds::default();
        let middle = |down: bool| Raw::Button { button: Button::Middle, down };
        let press = route_both(&middle(true), both, &mut holds);
        assert!(!press.ours && matches!(press.chrome[..], [egui::Event::PointerGone]), "{press:?}");
        assert_eq!(holds, Holds { grid: Some(egui::PointerButton::Middle), ..Holds::default() });
        let release = route_both(&middle(false), both, &mut holds);
        assert!(!release.ours && matches!(release.chrome[..], [egui::Event::PointerMoved(_)]), "{release:?}");
        assert_eq!(holds, Holds::default());
    }

    /// Files' room drawn by egui scrolls under the wheel as the cells' Files
    /// did. A notch over its line one, its line two or its rows lands on
    /// cells the chrome claims for both presses, and is the grid's there,
    /// never egui's; the GUI moves the list a row a notch, and the room's
    /// slot windows the list from there, for the face keeps no scroll of its
    /// own. A notch back brings it back. Under a song's sheet the wheel moves
    /// nothing. Read by egui, the wheel would scroll a copy of the list the
    /// model never saw, and the keys and the face would part.
    #[test]
    fn the_wheel_scrolls_files_a_row_a_notch_and_never_reaches_egui() {
        use crate::api::types::{Track, TrackMetadata};
        use crate::gui::middle::tests::{draw_at, frame_gui};
        use crate::gui::{Act, Gui};
        use crate::tui::app::{Entry, Tab};
        let _en = crate::setup::tests::in_locale("en");
        let song = |i: usize| {
            let (label, metadata) = (format!("Song {i:02}"), TrackMetadata::default());
            Entry::Track { label, track: Box::new(Track { filepath: format!("music/{i:02}.mp3"), metadata }) }
        };
        let mut gui = frame_gui(3);
        gui.app.files.set((0..40).map(song).collect());
        draw_at(&mut gui, 100, 30);
        let first = |gui: &Gui| gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()).and_then(|slot| slot.window).map(|(first, _)| first);
        assert_eq!(first(&gui), Some(0));
        // Line one, line two and a row, at 100×30.
        let cells = [(Position { x: 30, y: 2 }, "line one"), (Position { x: 30, y: 4 }, "line two"), (Position { x: 30, y: 12 }, "a row")];
        for (k, (cell, what)) in cells.into_iter().enumerate() {
            let claims = gui.chrome.claims.clone();
            assert!(claims.holds(cell) && claims.holds_context(cell), "{what}: the chrome's for both presses");
            let seat = Seat { context: true, ..seat(false, true) };
            for raw in [Raw::Wheel(Wheel::Lines(-1.0)), Raw::Wheel(Wheel::Pixels(-12.0))] {
                let out = route_both(&raw, seat, &mut Holds::default());
                assert!(!out.ours && out.chrome.is_empty(), "{what}: {raw:?} is the grid's: {out:?}");
            }
            gui.wheel(cell, 1);
            draw_at(&mut gui, 100, 30);
            assert_eq!(first(&gui), Some(k + 1), "{what}: a row a notch");
        }
        gui.wheel(Position { x: 30, y: 12 }, -1);
        draw_at(&mut gui, 100, 30);
        assert_eq!(first(&gui), Some(2), "a notch back");
        gui.act(Act::More(Tab::Files, 3));
        assert!(gui.actions.sheet.is_some(), "a song's sheet");
        gui.wheel(Position { x: 30, y: 12 }, 1);
        draw_at(&mut gui, 100, 30);
        assert_eq!(first(&gui), Some(2), "nothing moves under the sheet");
    }

    /// On a cell it claims for a primary press alone the chrome takes neither
    /// a secondary or middle press nor the wheel: they go where they went
    /// before. While a popup holds the pointer the page hears none of them,
    /// nor the moves.
    #[test]
    fn the_wheel_and_other_buttons_are_never_the_chromes_and_a_popup_quiets_the_page() {
        let mut holds = Holds::default();
        for raw in [right(true), Raw::Wheel(Wheel::Lines(1.0)), Raw::Button { button: Button::Middle, down: true }] {
            let out = route_both(&raw, seat(false, true), &mut holds);
            assert!(out.chrome.iter().all(|e| matches!(e, egui::Event::PointerGone)), "{raw:?}: {out:?}");
            assert!(!out.ours, "{raw:?} is the grid's");
            holds = Holds::default();
        }
        let wheel = route_both(&Raw::Wheel(Wheel::Lines(1.0)), seat(true, false), &mut holds);
        assert!(wheel.ours && !wheel.page.is_empty(), "the page's wheel as before: {wheel:?}");
        let popup = Seat { popup: true, ..seat(true, false) };
        for raw in [Raw::Wheel(Wheel::Lines(1.0)), Raw::Move { x: 1.0, y: 1.0 }, right(true)] {
            let out = route_both(&raw, popup, &mut holds);
            assert!(out.page.is_empty() && !out.ours, "{raw:?} under a popup: {out:?}");
            holds = Holds::default();
        }
        let claimed = Seat { popup: true, ..seat(true, true) };
        let press = route_both(&button(true), claimed, &mut holds);
        assert!(press.ours && pressed_by(&press.chrome) && press.page.is_empty(), "the popup's press: {press:?}");
    }

    /// The chrome off screen (the mini player) takes nothing and hears
    /// nothing, as the page layer off screen; the pointer leaving the
    /// window lets go of every hold.
    #[test]
    fn a_chrome_off_screen_takes_nothing_and_leaving_lets_go_of_everything() {
        let mut holds = Holds::default();
        let off = Seat { chrome_on: false, ..seat(false, true) };
        let press = route_both(&button(true), off, &mut holds);
        assert!(!press.ours && press.chrome.is_empty(), "{press:?}");
        assert!(route_both(&Raw::Move { x: 1.0, y: 1.0 }, off, &mut holds).chrome.is_empty());
        let mut holds = Holds::default();
        route_both(&button(true), seat(false, true), &mut holds);
        let gone = route_both(&Raw::Leave, seat(false, true), &mut holds);
        assert!(gone.chrome.iter().any(|e| release_at(e).is_some()), "a release that may never come is made now: {gone:?}");
        assert!(matches!(gone.chrome.last(), Some(egui::Event::PointerGone)));
        assert_eq!(holds, Holds::default());
    }

    /// Every pixel of a window is one cell's, whoever reads it: the router's,
    /// the translator's and the one whose edges hold it, in windows that are
    /// no whole number of cells, at every scale. Read by the pixel's corner,
    /// the row of pixels on the bar's top edge was the frame's to claim and
    /// nothing of the frame's to act on: a press on it was nobody's. At
    /// 1730×1010 the edge of a column falls in the middle of a pixel.
    #[test]
    fn every_pixel_is_the_same_cells_for_the_router_the_translator_and_the_edges() {
        use super::super::input::{Grid, Translator};
        let mut sizes = vec![(1920, 1017, 1.0), (1600, 960, 2.0), (1730, 1010, 2.0)];
        for (k, ppp) in [1.0_f32, 1.25, 1.5, 1.75, 2.0].into_iter().cycle().take(60).enumerate() {
            sizes.push((1600 + 23 * k as u32, 960 + 17 * k as u32, ppp));
        }
        for (w, h, ppp) in sizes {
            let (cols, rows) = ((w as f32 / (8.0 * ppp)) as u16, (h as f32 / (16.0 * ppp)) as u16);
            let grid = Rect::new(0, 0, cols, rows);
            let px = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
            let cells = Cells { points: egui::Rect::from_min_max(px.min / ppp, px.max / ppp), grid, ppp };
            let surface = Grid { width: w, height: h, cols, rows };
            let mut translator = Translator::new();
            let mut told = |x: u32, y: u32| {
                translator.translate(Raw::Move { x: f64::from(x), y: f64::from(y) }, surface);
                let (x, y) = translator.pointer(surface);
                Position { x, y }
            };
            let pixels = (0..w).map(|x| (x, 7)).chain((0..h).map(|y| (9, y)));
            for (x, y) in pixels {
                let at = pos2(x as f32, y as f32);
                let cell = cell_at(at, px, grid);
                assert_eq!(cell, told(x, y), "{w}×{h} at {ppp}: the translator's at {at:?}");
                assert_eq!(cell, cells.under(at / ppp), "{w}×{h} at {ppp}: a point's at {at:?}");
                let edges = cells.rect(Rect { x: cell.x, y: cell.y, width: 1, height: 1 });
                let inside = |v: f32, from: f32, to: f32| from * ppp - 0.01 <= v && v < to * ppp - 0.01;
                assert!(inside(at.x, edges.min.x, edges.max.x) && inside(at.y, edges.min.y, edges.max.y), "{w}×{h} at {ppp}: {at:?} in {edges:?}");
            }
        }
    }

    /// Back on screen, egui is told where the pointer is now, the pixel it
    /// rests on or that it is gone, and after all that waited: the release
    /// made in the mini player, and the move it came with. Told before them,
    /// it would go by the older place, and a thumb still held there would
    /// take the pointer's place now for a move of the hand.
    #[test]
    fn the_chrome_back_on_screen_hears_last_where_the_pointer_is() {
        let at = pos2(10.0, 20.0);
        let release = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::default() };
        let waited = [egui::Event::PointerMoved(at), release];
        for (rest, last) in [(Some((300.0, 160.0)), egui::Event::PointerMoved(pos2(150.0, 80.0))), (None, egui::Event::PointerGone)] {
            let mut events = waited.to_vec();
            back_on_screen(&mut events, rest, 2.0);
            assert_eq!(events, [&waited[..], &[last]].concat());
        }
    }

    /// The grid hears of the moves egui kept for a hold once it is over, the
    /// last of them and once: at the release that ends it, or as the pointer
    /// leaves, where a click may come back with no move before it. Not at
    /// another button's release, pressed and let go while the first is held:
    /// the room would light under the drag, and take the wheel. A move the
    /// grid hears itself takes the place of one that waits.
    #[test]
    fn the_grid_hears_the_last_kept_move_once_the_hold_is_over() {
        let (mut holds, mut unheard) = (Holds::default(), None);
        let on = seat(false, true);
        let mut tell = |raw: Raw, seat: Seat, holds: &mut Holds| {
            let routed = route_both(&raw, seat, holds);
            told(&mut unheard, &raw, routed.ours, holds.chrome.is_some())
        };
        let at = |x: f64| Raw::Move { x, y: 1.0 };
        for over in [button(false), Raw::Leave] {
            assert_eq!(tell(button(true), on, &mut holds), None);
            for x in [1.0, 2.0] {
                assert_eq!(tell(at(x), on, &mut holds), None, "{over:?}: kept");
                assert_eq!((tell(right(true), on, &mut holds), tell(right(false), on, &mut holds)), (None, None), "{over:?}: another button");
            }
            assert_eq!(tell(over.clone(), on, &mut holds), Some(at(2.0)), "{over:?}: the last of them");
            assert_eq!(tell(Raw::Leave, on, &mut holds), None, "{over:?}: and once");
        }
        // The mini player came up under the hand: its cells hear the moves.
        assert_eq!(tell(button(true), on, &mut holds), None);
        assert_eq!(tell(at(1.0), on, &mut holds), None);
        assert_eq!(tell(at(2.0), Seat { chrome_on: false, ..on }, &mut holds), None);
        assert_eq!(tell(button(false), Seat { chrome_on: false, ..on }, &mut holds), None, "the grid has heard where it is");
    }

    fn mesh_job(clip: egui::Rect) -> ClippedPrimitive {
        ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(egui::Mesh::default()) }
    }

    /// A primitive crossing a hole of its part is drawn in the pieces round
    /// it; one inside a hole is not drawn; one apart from every hole is
    /// drawn as it was; a part's holes are its own, so a popup's primitive
    /// ignores what only the strip is cut around; and a primitive in no
    /// part takes every hole.
    #[test]
    fn the_chromes_paint_is_cut_round_the_holes_of_its_own_part() {
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        let strip = Part { rect: r(0.0, 0.0, 800.0, 16.0), holes: vec![r(100.0, 0.0, 200.0, 480.0)] };
        let menu = Part { rect: r(500.0, 16.0, 790.0, 200.0), holes: vec![] };
        let every = [r(100.0, 0.0, 200.0, 480.0), r(600.0, 100.0, 700.0, 150.0)];
        let jobs = vec![mesh_job(strip.rect), mesh_job(r(120.0, 2.0, 180.0, 14.0)), mesh_job(r(300.0, 0.0, 400.0, 16.0)), mesh_job(menu.rect), mesh_job(r(0.0, 300.0, 800.0, 480.0))];
        let out = holed(jobs, &[strip.clone(), menu.clone()], &every);
        let clips: Vec<egui::Rect> = out.iter().map(|job| job.clip_rect).collect();
        assert!(clips.contains(&r(0.0, 0.0, 100.0, 16.0)) && clips.contains(&r(200.0, 0.0, 800.0, 16.0)), "the strip round its hole: {clips:?}");
        assert!(!clips.iter().any(|clip| clip.intersects(r(100.5, 0.5, 199.5, 15.5)) && clip.max.y <= 16.0), "nothing of it in the hole: {clips:?}");
        assert!(clips.contains(&r(300.0, 0.0, 400.0, 16.0)), "apart from the hole, whole");
        assert!(clips.contains(&menu.rect), "the menu ignores the overlays under it: {clips:?}");
        let loose: Vec<_> = clips.iter().filter(|clip| clip.min.y >= 300.0).collect();
        assert_eq!(loose.len(), 2, "in no part, cut round every hole that meets it: {loose:?}");
        assert!(!loose.iter().any(|clip| clip.intersects(r(100.5, 300.5, 199.5, 479.5))));
    }

    /// The chrome's textures move to ids of their own, in its deltas, its
    /// frees and its meshes alike, and a page's id never is one of them.
    #[test]
    fn the_chromes_textures_never_land_on_a_pages_ids() {
        let delta = ImageDelta::full(egui::ColorImage::new([1, 1], vec![egui::Color32::WHITE]), egui::TextureOptions::LINEAR);
        let mut mesh = egui::Mesh::with_texture(TextureId::Managed(0));
        mesh.colored_vertex(pos2(0.0, 0.0), egui::Color32::WHITE);
        let job = ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) };
        let paint = Paint { jobs: Some(vec![job]), set: vec![(TextureId::Managed(0), delta)], free: vec![TextureId::Managed(3)], ..Paint::default() };
        let paint = remapped(paint);
        let chrome = |n: u64| TextureId::User(CHROME_TEXTURES | n);
        assert_eq!(paint.set[0].0, chrome(0));
        assert_eq!(paint.free, [chrome(3)]);
        let Some(Primitive::Mesh(mesh)) = paint.jobs.as_ref().and_then(|jobs| jobs.first()).map(|job| &job.primitive) else { panic!("a mesh") };
        assert_eq!(mesh.texture_id, chrome(0));
        for n in [0, 1, 7, 1 << 20] {
            assert_ne!(chrome(n), TextureId::Managed(n), "never a page's");
            assert_ne!(chrome(n), TextureId::User(n), "nor a native texture's");
        }
    }

    /// The chrome asks for no pass for the input it just heard: the GUI
    /// draws a frame for every move anyway. It keeps a delay egui gave and
    /// the wake a tooltip's dwell gives, the sooner of the two, and asks at
    /// once where an area came up unseen.
    #[test]
    fn the_chrome_asks_for_a_pass_only_for_a_dwell_or_an_area_that_came_up() {
        let (half, tenth) = (Duration::from_millis(500), Duration::from_millis(100));
        assert_eq!(chrome_repaint(Some(Duration::ZERO), false, None), None, "the pass after input: none");
        assert_eq!(chrome_repaint(None, false, None), None);
        assert_eq!(chrome_repaint(Some(half), false, None), Some(half), "a delay egui gave, kept");
        assert_eq!(chrome_repaint(Some(Duration::MAX), false, None), None, "never is never");
        assert_eq!(chrome_repaint(Some(Duration::ZERO), true, None), Some(Duration::ZERO), "an area laid out unseen");
        assert_eq!(chrome_repaint(Some(Duration::ZERO), false, Some(half)), Some(half), "the dwell's wake through egui's immediate ask");
        assert_eq!(chrome_repaint(Some(Duration::MAX), false, Some(half)), Some(half));
        assert_eq!(chrome_repaint(Some(tenth), false, Some(half)), Some(tenth), "the sooner");
        assert_eq!(chrome_repaint(Some(half), false, Some(tenth)), Some(tenth), "the sooner");
        // egui's own: a pass that heard a move asks at once, whatever its
        // widgets asked for after a while, and so does the pass after it; one
        // that shows an area for the first time sees it among the visible
        // ones.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
        let run = |events: Vec<egui::Event>, area: bool| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.ctx().request_repaint_after(half);
                if area {
                    egui::Area::new(egui::Id::new("probe-area")).fixed_pos(pos2(10.0, 10.0)).show(ui.ctx(), |ui| ui.label("x"));
                }
            });
            out.textures_delta.clear();
            let visible = ctx.memory(|m| m.areas().visible_layer_ids());
            (out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, visible)
        };
        let _ = run(Vec::new(), false);
        let (delay, before) = run(vec![egui::Event::PointerMoved(pos2(5.0, 5.0))], false);
        assert_eq!(delay, Duration::ZERO, "egui asks at once after a move, the half second lost");
        let (delay, after) = run(Vec::new(), true);
        assert_eq!(delay, Duration::ZERO, "and once more");
        assert!(after.iter().any(|layer| !before.contains(layer)), "the area is visible in its first pass");
    }

    /// The cells' edges in points: on the pixels a page's region rounds to,
    /// so the strip's foot is row 1's top; a hole's rounded out; the cell
    /// under a point.
    #[test]
    fn the_cells_stand_on_whole_pixels_and_holes_round_out() {
        let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0)), grid: Rect::new(0, 0, 100, 30), ppp: 1.0 };
        assert_eq!(cells.cell(), egui::vec2(8.0, 16.0));
        assert_eq!(cells.rect(Rect::new(0, 0, 100, 1)), egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 16.0)));
        assert_eq!(cells.rect(Rect::new(0, 0, 100, 1)).max.y, cells.rect(Rect::new(0, 1, 100, 1)).min.y);
        // 1003×487 pixels at a scale of 1.25 is no whole number of points a cell.
        let odd = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(802.4, 389.6)), grid: Rect::new(0, 0, 101, 26), ppp: 1.25 };
        let row = odd.rect(Rect::new(3, 5, 7, 2));
        for edge in [row.min.x, row.min.y, row.max.x, row.max.y] {
            assert!(((edge * 1.25) - (edge * 1.25).round()).abs() < 1e-3, "{edge} on a whole pixel");
        }
        let hole = odd.hole(Rect::new(3, 5, 7, 2));
        assert!(hole.contains_rect(row), "{hole:?} round {row:?}");
        // Where every cell is whole pixels a hole is the cells' own and no
        // more, whichever they are: worked out in f32, row 28 of 45 ends at
        // 448.00003.
        for (w, h, columns, rows) in [(800.0, 480.0, 100, 30), (1280.0, 720.0, 160, 45)] {
            for ppp in [1.0, 1.25, 1.5, 2.0] {
                let grid = Rect::new(0, 0, columns, rows);
                let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h)), grid, ppp };
                for (x, y) in (0..columns).map(|x| (x, 0)).chain((0..rows).map(|y| (0, y))) {
                    let cell = Rect::new(x, y, 1, 1);
                    assert_eq!(cells.hole(cell), cells.rect(cell), "{columns}×{rows} at {ppp}: {cell:?}");
                }
            }
        }
        assert_eq!(cells.under(pos2(17.0, 33.0)), Position { x: 2, y: 2 });
    }

    /// The chrome's cells asked for before its pass are the pass's own: for
    /// a window 800 by 480 points at 100, 125, 200 and 300 %, and an odd one
    /// of 1003 by 487 pixels at 125 % over 101 by 26 cells (802.4 by 389.6
    /// points, no whole number of points a cell), [`window_cells`] is the
    /// arithmetic the pass held them by; none with no size or no grid; and
    /// where no panel stands a slot lays out on the opening's 8 by 16 points
    /// a cell, a window's at 100 %. A slot that windowed Files' rows on other
    /// cells than the pass drew them on would draw a row short, or one past
    /// the bar.
    #[test]
    fn the_chromes_cells_before_its_pass_are_the_passes_own() {
        use winit::dpi::PhysicalSize;
        // The pass's arithmetic, as show_chrome held it.
        let passes = |w: u32, h: u32, ppp: f32, grid: Rect| {
            let px = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
            Cells { points: egui::Rect::from_min_max(px.min / ppp, px.max / ppp), grid, ppp }
        };
        let grid = Rect::new(0, 0, 100, 30);
        for ppp in [1.0_f32, 1.25, 2.0, 3.0] {
            let (w, h) = ((800.0 * ppp) as u32, (480.0 * ppp) as u32);
            let cells = window_cells(PhysicalSize::new(w, h), ppp, grid).expect("a window");
            assert_eq!(cells, passes(w, h, ppp, grid), "800×480 at {ppp}");
            assert_eq!(cells.cell(), egui::vec2(8.0, 16.0), "at {ppp}: 8 by 16 points a cell");
        }
        let odd = Rect::new(0, 0, 101, 26);
        let cells = window_cells(PhysicalSize::new(1003, 487), 1.25, odd).expect("a window");
        assert_eq!(cells, passes(1003, 487, 1.25, odd));
        assert!((cells.points.width() - 802.4).abs() < 1e-3 && (cells.points.height() - 389.6).abs() < 1e-3, "{cells:?}");
        assert!((cells.cell().y - 14.98).abs() < 0.01, "no whole number of points a cell: {:?}", cells.cell());
        let none = [
            (PhysicalSize::new(0, 480), grid),
            (PhysicalSize::new(800, 0), grid),
            (PhysicalSize::new(800, 480), Rect::new(0, 0, 0, 30)),
            (PhysicalSize::new(800, 480), Rect::new(0, 0, 100, 0)),
        ];
        for (size, grid) in none {
            assert_eq!(window_cells(size, 1.0, grid), None, "{size:?} over {grid:?}");
        }
        assert_eq!(Some(Cells::opening(grid)), window_cells(PhysicalSize::new(800, 480), 1.0, grid), "the opening's: a window's at 100 %");
        assert_eq!(Cells::opening(odd).cell(), egui::vec2(8.0, 16.0), "8 by 16 points a cell, whatever the grid");
    }

    /// Two contexts' faces, the page's and the chrome's, and a page's set
    /// again borrow one copy of each face's bytes, and one map of each of
    /// the other scripts'.
    #[test]
    fn every_context_borrows_one_copy_of_each_face() {
        let (one, two) = (definitions("ja"), definitions("ja"));
        assert_eq!(one.font_data.len(), two.font_data.len());
        for (name, data) in &one.font_data {
            assert!(one_copy(data, &two.font_data[name]), "{name} is borrowed, one copy, never owned");
        }
    }
}
