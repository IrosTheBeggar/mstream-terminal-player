//! The track sheet and its layers drawn by egui in the GUI's own window, on
//! the chrome's layer (src/gui/chrome.rs): the sheet, or a Peer recs lead's
//! form, the add-to-playlist picker and Song Info over it, and Open
//! elsewhere's list hanging from its row (the TrackSheet, SheetLayers and
//! PeerRecs boards). One area over the whole window holds them all, drawn
//! bottom to top, each window laid by the kit (`studio::lay`): its catcher
//! over the window first, which reports a press off it for the modal to say
//! what it does, then its frame, which takes a press off its controls and
//! does nothing, then its controls.
//!
//! The Gui's state stays the model, and the keys and the wheel stay the
//! GUI's. The sheet's slot in the cells' draw order runs its duties, windows
//! its lists by the geometry here ([`geom`]) and registers nothing
//! (`actions::sheet_slot`); the face lays the same geometry out on the
//! pass's own cells and draws the view it is handed. A press is taken on the
//! press, only on the cells the layer holds of the pointer (`Live.layer`),
//! and acts after the draw through the frame's duties.
//!
//! The sheet's head, badge row and rows, and its layers, are still to draw:
//! for now the face lays the sheet's window alone, a press off it closing
//! whatever stands on top, and the window keeps the cells' sheet
//! (`chrome::LAYERS_ON`).

use std::time::Duration;

use egui::{Id, Order, PointerButton, Pos2, Rect, Ui, pos2, vec2};

use super::{Layer, RowTone, SheetSlot, SheetView};
use crate::gui::discover::DiscAct;
use crate::gui::keep::LinksView;
use crate::gui::window::panel::{Cells, Part};
use crate::gui::window::studio::{self, Gate, Pal, Window};
use crate::gui::{Act, middle};
use crate::tui::art::Art;

/// The track sheet's width, its head (the cover's height), its badge row,
/// one of its rows, and the gap under the head and under the badge row
/// (TrackSheet.dc.html:192-221).
const SHEET_W: f32 = 528.0;
const HEAD_H: f32 = 56.0;
const BADGES_H: f32 = 20.0;
const ROW_H: f32 = 28.0;
const GAP: f32 = 12.0;
/// A window's padding round its room, the kit's (`Window::inner`).
const PAD: f32 = 24.0;
/// The sheet less its rows: its padding, its head, its badge row and the gaps
/// under each.
const SHEET_BASE: f32 = 2.0 * PAD + HEAD_H + GAP + BADGES_H + GAP;
/// The picker's width and Song Info's (SheetLayers.dc.html:244, 268).
const PICKER_W: f32 = 416.0;
const INFO_W: f32 = 560.0;
/// A layer's title row, and the room under it: a layer less its rows is its
/// padding and these two.
const TITLE_H: f32 = 20.0;
const LAYER_BASE: f32 = 2.0 * PAD + 2.0 * TITLE_H;
/// One of Song Info's facts.
const FACT_H: f32 = 18.0;
/// The New playlist form's height, and its field's.
const NAMING_H: f32 = 148.0;
const FIELD_H: f32 = 34.0;
/// Open elsewhere's list: how far under its row's foot its own foot stands,
/// and how far under the close its top may rise.
const LINKS_DROP: f32 = 2.0;
const LINKS_CLEAR: f32 = 4.0;

/// What the sheet's face is handed besides the view.
#[allow(dead_code)] // used from commit 19
pub(crate) struct SheetCx<'a> {
    /// Where the grid's cells stand in points this pass: the face lays its
    /// windows out on them ([`geom`]).
    pub cells: Cells,
    /// Where the layer holds the pointer, in points (`Live.layer`): the grid
    /// less what the cells stacked over the sheet's slot (the quit's gate's
    /// buttons). Nothing lights, shows the hand or takes a press outside it.
    pub live: &'a [Rect],
    /// What is cut out of every window's paint, in points (`Holes.layer`):
    /// the quit's gate, and while the scrim stands the rows it spares.
    pub holes: &'a [Rect],
    /// The time since the last key, which hides a tooltip for the dwell.
    pub since_key: Option<Duration>,
    pub pal: &'a Pal,
}

/// What the face draws from: the sheet's view, what its slot laid out, Open
/// elsewhere's lines while its list hangs, and what only the Gui knows, read
/// as the pass's views are (the chrome's pass sees nothing else): the
/// decoded cover the head names, the input method's composition and whether
/// key hints are on.
#[allow(dead_code)] // used from commit 25
pub(crate) struct SheetViewOf<'a> {
    pub view: SheetView,
    pub slot: &'a SheetSlot,
    pub links: Option<LinksView>,
    /// The cover, once it landed and decoded.
    pub art: Option<&'a Art>,
    /// What the input method composes, before the name field's caret.
    pub composition: &'a str,
    pub key_hints: bool,
}

/// What a run of the face gave. egui hands a pass's events to its first run
/// only, so the host adds the presses and the plain acts up over a pass's
/// runs; the rest is the last run's.
#[derive(Default)]
pub(crate) struct SheetShown {
    /// The primary presses of the pass on the layer's live points, in order,
    /// each with the act taken where it came down: none on a window's frame
    /// off its controls. The host pairs them by point, as the frame's.
    pub presses: Vec<(Pos2, Option<Act>)>,
    /// What a press works where, in the order they stack (each catcher
    /// first, then its window's frame), for the script's dumps.
    pub spots: Vec<(Rect, Act)>,
    /// Each window's part of the paint, and a tooltip's.
    pub parts: Vec<Part>,
    /// How soon the next pass is owed: at once where something came up under
    /// the pointer, which egui lights only from the pass after.
    pub wake: Option<Duration>,
    /// What a held thumb did as the hand moved, applied after the presses as
    /// the frame's are.
    pub plain: Vec<Act>,
}

/// Where the sheet's windows stand, in points, laid out from the model's
/// counts alone ([`geom`]): the slot windows its lists by it before the
/// pass, and the face lays it out again on the pass's cells, so the two
/// agree.
#[allow(dead_code)] // used from commit 23
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SheetGeom {
    /// The whole window, which every catcher covers.
    pub screen: Rect,
    /// The sheet: 528 points wide, its head, badge row and rows tall, centred
    /// on the window with 16 points kept on every side.
    pub sheet: Window,
    /// The head, the first 56 points of its room; the badge row 12 under it,
    /// 20 tall; the rows 12 under that, `rows_fit` of 28, from `rows_first`
    /// on, windowed round the cursor where the window holds fewer than all.
    pub head: Rect,
    pub badges: Rect,
    pub rows: Rect,
    pub rows_first: usize,
    pub rows_fit: usize,
    /// The picker's window or Song Info's, while one stands over the sheet.
    pub layer: Option<Window>,
    /// Where Open elsewhere's list may hang, while it does.
    pub links: Option<LinksGeom>,
    /// The New playlist form's row of its field and Create.
    pub field: Option<Rect>,
    /// The picker's names or Song Info's facts on view.
    pub fit: usize,
}

/// Where Open elsewhere's list may hang beside its row: its foot 2 under
/// the row's, its top no higher than 4 under the sheet's close, its right
/// the rows' right, and how many of its lines the height between holds.
#[allow(dead_code)] // used from commit 25
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LinksGeom {
    pub bottom: f32,
    pub top_limit: f32,
    pub right: f32,
    pub fit: usize,
}

/// What stands over the sheet, for its geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LayerKind {
    None,
    Picker,
    /// The picker's New playlist form.
    Naming,
    Info,
    Links,
}

/// The counts the geometry needs: the sheet's rows and the keyboard's
/// cursor among them, the top every window is held to in Peer recs (the
/// band row's foot and 4 under it, in points), what stands over the sheet
/// and its count (the picker's names, Song Info's facts, Open elsewhere's
/// lines), and the row Open elsewhere's list hangs from.
#[allow(dead_code)] // used from commit 21
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Counts {
    pub rows: usize,
    pub cursor: usize,
    pub held: Option<f32>,
    pub layer: LayerKind,
    pub n: usize,
    pub links_row: Option<usize>,
}

impl Counts {
    /// The counts of `view`, its cursor on row `cursor` (the sheet's own,
    /// which the view leaves out where the row takes no cursor), with Open
    /// elsewhere's `links` while its list hangs, held at `held`.
    pub(crate) fn of(view: &SheetView, cursor: usize, links: Option<&LinksView>, held: Option<f32>) -> Counts {
        let (layer, n) = match &view.layer {
            Layer::Picker(picker) if picker.naming.is_some() => (LayerKind::Naming, 0),
            Layer::Picker(picker) => (LayerKind::Picker, match &picker.names {
                super::Names::Listed(names) => names.len(),
                super::Names::Listing | super::Names::Failed => 0,
            }),
            Layer::Info(info) => (LayerKind::Info, info.facts.len()),
            Layer::Links => (LayerKind::Links, links.map_or(0, |links| links.lines.len())),
            Layer::None => (LayerKind::None, 0),
        };
        // The row the list hangs from wears its own tone while it does.
        let links_row = view.rows.iter().position(|row| row.tone == RowTone::Lit).filter(|_| layer == LayerKind::Links);
        Counts { rows: view.rows.len(), cursor, held, layer, n, links_row }
    }
}

/// The sheet's geometry on `cells` for `counts` (§6 of the slice's design):
/// the sheet centred on the window, 16 points kept on every side, its edges
/// on whole pixels; its rows windowed round the cursor where the window
/// holds fewer than all of them; the picker, its New playlist form or Song
/// Info centred over it; Open elsewhere's list's room beside its row.
pub(crate) fn geom(cells: Cells, counts: &Counts) -> SheetGeom {
    let (screen, ppp) = (cells.points, cells.ppp);
    // The tallest a centred window stands, on its pixels.
    let tallest = Window::centred(screen, 0.0, f32::INFINITY, ppp).frame.height();
    let fits = |base: f32, each: f32| ((tallest - base) / each + 1e-3).floor().max(0.0) as usize;
    let sheet = Window::centred(screen, SHEET_W, SHEET_BASE + ROW_H * counts.rows as f32, ppp);
    let inner = sheet.inner;
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_H));
    let badges = Rect::from_min_size(pos2(inner.min.x, head.max.y + GAP), vec2(inner.width(), BADGES_H));
    let rows_fit = (((sheet.frame.height() - SHEET_BASE) / ROW_H + 1e-3).floor().max(0.0) as usize).min(counts.rows);
    let rows_first = studio::hung_first(Some(counts.cursor), rows_fit, counts.rows);
    let rows = Rect::from_min_size(pos2(inner.min.x, badges.max.y + GAP), vec2(inner.width(), ROW_H * rows_fit as f32));
    let (layer, fit, field) = match counts.layer {
        LayerKind::Picker => {
            // New playlist's row, then the names, or the row that says why
            // there are none.
            let fit = counts.n.min(fits(LAYER_BASE, ROW_H).saturating_sub(1));
            let window = Window::centred(screen, PICKER_W, LAYER_BASE + ROW_H * (1 + fit.max(1)) as f32, ppp);
            (Some(window), fit, None)
        }
        LayerKind::Naming => {
            let window = Window::centred(screen, PICKER_W, NAMING_H, ppp);
            let top = window.inner.min.y + 2.0 * TITLE_H;
            (Some(window), 0, Some(Rect::from_min_size(pos2(window.inner.min.x, top), vec2(window.inner.width(), FIELD_H))))
        }
        LayerKind::Info => {
            let fit = counts.n.min(fits(LAYER_BASE, FACT_H));
            (Some(Window::centred(screen, INFO_W, LAYER_BASE + FACT_H * fit as f32, ppp)), fit, None)
        }
        LayerKind::Links | LayerKind::None => (None, 0, None),
    };
    let links = counts.links_row.filter(|_| counts.layer == LayerKind::Links).map(|row| {
        // The row on view the list hangs from: its own, kept in the window.
        let k = row.saturating_sub(rows_first).min(rows_fit.saturating_sub(1));
        let bottom = rows.min.y + ROW_H * (k + 1) as f32 + LINKS_DROP;
        let top_limit = sheet.close_rect().max.y + LINKS_CLEAR;
        LinksGeom { bottom, top_limit, right: inner.max.x, fit: studio::hung_fits(top_limit, bottom) }
    });
    SheetGeom { screen, sheet, head, badges, rows, rows_first, rows_fit, layer, links, field, fit }
}

/// The sheet and whatever stands over it, in one area over the whole
/// window, its paint in front of the chrome's other parts and its popups.
/// For now the sheet's window alone: its catcher, which closes whatever
/// stands on top (the picker, Song Info, Open elsewhere's list, else the
/// sheet), its frame, which takes a press and does nothing, and its ground,
/// painted through a clip of its part, cut round what the cells stacked over
/// the layer and the rows the scrim spares.
pub(crate) fn show(ui: &mut Ui, view: &SheetViewOf, cx: &SheetCx) -> SheetShown {
    let mut shown = SheetShown::default();
    let geom = geom(cx.cells, &view.slot.counts);
    let screen = geom.screen;
    let id = Id::new("library-sheet");
    let ctx = ui.ctx().clone();
    let area = egui::Area::new(id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        let gate = Gate::of(ui, cx.live, true);
        let close = closes(&view.view.layer);
        let laid = studio::lay(ui, &gate, id, screen, geom.sheet, true, cx.pal);
        // What the window draws from here on stands inside its part.
        let part = geom.sheet.part(screen);
        ui.set_clip_rect(part);
        shown.parts.push(Part { rect: part, holes: cx.holes.to_vec() });
        shown.spots.push((screen, close.clone()));
        shown.spots.push((geom.sheet.frame, Act::Guard));
        let taken = laid.scrim.map(|at| (at, close)).into_iter().collect();
        shown.presses = middle::egui_view::paired(ui, &gate, PointerButton::Primary, taken);
        if gate.fresh() {
            shown.wake = Some(Duration::ZERO);
        }
    });
    shown
}

/// What a press off the sheet does: closes what stands on top of it, as the
/// cells' catcher of each layer does (actions.rs's `draw_picker`, `draw_info`,
/// keep.rs's `draw_links`), or the sheet itself.
fn closes(layer: &Layer) -> Act {
    match layer {
        Layer::Picker(_) => Act::PickClose,
        Layer::Info(_) => Act::InfoClose,
        Layer::Links => Act::Disc(DiscAct::LinksFold),
        Layer::None => Act::SheetClose,
    }
}

#[cfg(test)]
mod tests;
