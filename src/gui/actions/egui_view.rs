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
//! The sheet's window stands whole: its head (the cover, the title, the
//! byline and the spec beside it), its badge row with the stars, its rows,
//! and a lead's form with its clip's mark, Get it's plug-in and its job.
//! Every window stands centred on the window, or in Peer recs held under
//! the band's row so a clip never plays out of its sight. The picker stands
//! over the sheet, the sheet at rest under it, and its New playlist form
//! with its field, whose caret the input method floats by: the slot notes
//! it in the cells' order and the pass refines it (`actions::sheet_slot`,
//! `actions::caret_after_pass`). Song Info stands over the sheet the same
//! way, its facts scrolling by the model's view. Open elsewhere's list
//! hangs beside its row, the sheet at rest under it, and folds on a press
//! off it ([`links`]). Without the panel the cells draw the sheet and its
//! layers, as in a terminal (`actions::draw_modals`).

use std::time::Duration;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Align2, Color32, FontId, Id, Order, PointerButton, Pos2, Rangef, Rect, Response, Ui, Vec2, pos2, vec2};
use rust_i18n::t;

use super::{Badge, Badges, Clip, Fact, Head, InfoView, Layer, Names, PickerView, RowTone, SheetSlot, SheetView};
use crate::api::types::JobMark;
use crate::gui::discover::DiscAct;
use crate::gui::keep::LinksView;
use crate::gui::window::panel::{Cells, Part};
use crate::gui::window::studio::{self, FieldStyle, Gate, Icon, Input, Mark, Pal, Tip, Window, body, mono, strong};
use crate::gui::{Act, List, cover, middle};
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
/// How far under Peer recs' band row every window of the layer stands, so
/// its shadow never shades the band (PeerRecs.dc.html:191-193).
const HELD_UNDER: f32 = 4.0;

/// The head's rows: the title's, a modal title's row, then the byline's and
/// the spec's, the three as tall as the cover beside them; the words 12
/// after the cover (TrackSheet.dc.html:195-204).
const TITLE_ROW: f32 = 20.0;
const LINE_ROW: f32 = 18.0;
const COVER_GAP: f32 = 12.0;
const COVER_RADIUS: u8 = 3;
/// The title's size; every other word's on the head and the badge row, and
/// the figures' (TrackSheet.dc.html:199, 203-204, 212-218).
const TITLE_SIZE: f32 = 16.0;
const WORDS: f32 = 13.0;
const FIGURES: f32 = 12.0;
/// The badge row: the rating's words 8 after the stars, each fact 16 after
/// the last, the ok LED 24 after whose song it is and "online" 6 after the
/// LED, which is 6 points square (TrackSheet.dc.html:212-218;
/// PeerRecs.dc.html:196-198; `studio::led`).
const RATING_GAP: f32 = 8.0;
const FACT_GAP: f32 = 16.0;
const LED_GAP: f32 = 24.0;
const LED_SIDE: f32 = 6.0;
const ONLINE_GAP: f32 = 6.0;
/// A row's words: their size, and how far in from the row's ends they stand
/// (TrackSheet.dc.html:222, `padding: 0 12px`).
const ROW_WORDS: f32 = 14.0;
const ROW_IN: f32 = 12.0;
/// A lead's rows (PeerRecs.dc.html:200-210): Preview's clip mark in a
/// 10-point box, its word 8 after it; Get it's plug-in 16 after its word
/// and its job word at the row's end, both smaller, the plug-in stopping 8
/// short of the job word.
const MARK: f32 = 10.0;
const MARK_GAP: f32 = 8.0;
const SMALL: f32 = 12.5;
const PLUGIN_GAP: f32 = 16.0;
const PLUGIN_SHORT: f32 = 8.0;
/// The picker (SheetLayers.dc.html:250-251): New playlist led by the kit's
/// 12-point plus, its word 8 after it; why there are no names, on two
/// lines at most.
const PLUS: f32 = 12.0;
const PLUS_GAP: f32 = 8.0;
const STATE_LINES: usize = 2;
/// The picker's New playlist form (SheetLayers.dc.html:243; Playlists'
/// Rename, Playlists.dc.html:333-341): Create 8 after the field, the hint 8
/// under them on a row of 18. The field's words at 14, 10 in, standing by
/// their capitals as Create's beside them do.
const CREATE_GAP: f32 = 8.0;
const HINT_GAP: f32 = 8.0;
const HINT_H: f32 = 18.0;
const NAME_FIELD: FieldStyle = FieldStyle { size: ROW_WORDS, pad: NAME_IN, glass: None, end: 0.0, caps: true };
const NAME_IN: f32 = 10.0;
/// The picker's id, its window's and its controls' root, whichever form it
/// stands in.
const PICKER: &str = "library-sheet-picker";
/// Song Info (SheetLayers.dc.html:268-289): its labels' column as wide as
/// the widest of them, 104 points at least and 160 at most, the values 8
/// after it; while the facts outgrow the window their thumb stands 10 out
/// from their right, in the window's padding.
const LABEL_MIN: f32 = 104.0;
const LABEL_MAX: f32 = 160.0;
const LABEL_GAP: f32 = 8.0;
const FACTS_THUMB_OUT: f32 = 10.0;

/// What the sheet's face is handed besides the view.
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
    /// The New playlist field's caret foot, while it is drawn: where the
    /// input method floats its words.
    pub name_caret: Option<Pos2>,
    /// Where Open elsewhere's list stood, while it hangs: where the wheel
    /// scrolls it.
    pub links_at: Option<Rect>,
}

impl SheetShown {
    /// A tooltip of the kit's: while it shows, a part of its own with nothing
    /// cut out of it, as the cells' tooltips stand over everything; while it
    /// waits out the dwell, the pass it owes then.
    fn tip(&mut self, tip: Tip) {
        self.parts.extend(tip.shown.map(|rect| Part { rect, holes: Vec::new() }));
        self.wake = self.wake.into_iter().chain(tip.wake).min();
    }
}

/// What a run of the face gathers as it draws: each press a control took,
/// with its act, for the pairing by point at the run's end, and the run's
/// report.
#[derive(Default)]
struct Run {
    taken: Vec<(Pos2, Act)>,
    shown: SheetShown,
}

impl Run {
    /// A control at `rect` that `gate` sensed as `response`: its spot for
    /// the dumps where it was sensed, and the press it took, with `act`.
    fn control(&mut self, ui: &Ui, gate: &Gate, rect: Rect, response: Option<&Response>, act: Act) {
        if response.is_some() {
            self.shown.spots.push((rect, act.clone()));
        }
        self.taken.extend(gate.took(ui, response).map(|at| (at, act)));
    }
}

/// Where the sheet's windows stand, in points, laid out from the model's
/// counts alone ([`geom`]): the slot windows its lists by it before the
/// pass, and the face lays it out again on the pass's cells, so the two
/// agree.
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
    /// Peer recs' band row, where every window is held under it: its foot
    /// sets their tops, and its span across is where the slot under it is
    /// grounded ([`held_slot`]).
    pub held: Option<Rect>,
}

/// Where Open elsewhere's list may hang beside its row: its foot 2 under
/// the row's, its top no higher than 4 under the sheet's close, its right
/// the rows' right, and how many of its lines the height between holds.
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
/// cursor among them, Peer recs' band row where every window is held under
/// it, what stands over the sheet and its count (the picker's names, Song
/// Info's facts, Open elsewhere's lines), and the row Open elsewhere's list
/// hangs from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Counts {
    pub rows: usize,
    pub cursor: usize,
    /// Peer recs' band row, in the grid's cells, while the room stands
    /// under the layer: every window's top stands 4 points under its foot,
    /// whether the band or the verbs line is on it. In cells, so the face
    /// lays it out on the pass's own as the slot does on its.
    pub held: Option<ratatui::layout::Rect>,
    pub layer: LayerKind,
    pub n: usize,
    pub links_row: Option<usize>,
    /// The lines the picker says why it lists no names on: one, or two
    /// where its words wrap (D-S3-22). Only a face can measure them: a
    /// slot's counts say one, and the slot windows no names while there
    /// are none.
    pub state_lines: usize,
}

impl Counts {
    /// The counts of `view`, its cursor on row `cursor` (the sheet's own,
    /// which the view leaves out where the row takes no cursor), with Open
    /// elsewhere's `links` while its list hangs, held under the band row
    /// `held`.
    pub(crate) fn of(view: &SheetView, cursor: usize, links: Option<&LinksView>, held: Option<ratatui::layout::Rect>) -> Counts {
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
        Counts { rows: view.rows.len(), cursor, held, layer, n, links_row, state_lines: 1 }
    }
}

/// The sheet's geometry on `cells` for `counts` (§6 of the slice's design):
/// every window centred on the window, or in Peer recs held 4 points under
/// the band's row, always, so nothing moves as a clip starts (D-S3-7); 16
/// points kept on every side but a held window's top, its edges on whole
/// pixels. The sheet stands as tall as the rows its room holds, windowed
/// round the cursor where it holds fewer than all of them; the picker, its
/// New playlist form or Song Info over it, as many names or facts as their
/// room holds; Open elsewhere's list's room beside its row.
pub(crate) fn geom(cells: Cells, counts: &Counts) -> SheetGeom {
    let (screen, ppp) = (cells.points, cells.ppp);
    let held = counts.held.map(|row| cells.hole(row));
    let top = held.map(|band| band.max.y + HELD_UNDER);
    let place = |w: f32, h: f32| match top {
        Some(top) => Window::held(screen, top, w, h, ppp),
        None => Window::centred(screen, w, h, ppp),
    };
    // The tallest a window stands where it is placed, on its pixels.
    let tallest = place(0.0, f32::INFINITY).frame.height();
    let fits = |base: f32, each: f32| ((tallest - base) / each + 1e-3).floor().max(0.0) as usize;
    let rows_fit = fits(SHEET_BASE, ROW_H).min(counts.rows);
    let sheet = place(SHEET_W, SHEET_BASE + ROW_H * rows_fit as f32);
    let inner = sheet.inner;
    let head = Rect::from_min_size(inner.min, vec2(inner.width(), HEAD_H));
    let badges = Rect::from_min_size(pos2(inner.min.x, head.max.y + GAP), vec2(inner.width(), BADGES_H));
    let rows_first = studio::hung_first(Some(counts.cursor), rows_fit, counts.rows);
    let rows = Rect::from_min_size(pos2(inner.min.x, badges.max.y + GAP), vec2(inner.width(), ROW_H * rows_fit as f32));
    let (layer, fit, field) = match counts.layer {
        LayerKind::Picker => {
            // New playlist's row, then the names, or the lines that say why
            // there are none.
            let fit = counts.n.min(fits(LAYER_BASE, ROW_H).saturating_sub(1));
            let below = if counts.n == 0 { counts.state_lines.clamp(1, STATE_LINES) } else { fit.max(1) };
            (Some(place(PICKER_W, LAYER_BASE + ROW_H * (1 + below) as f32)), fit, None)
        }
        LayerKind::Naming => {
            let window = place(PICKER_W, NAMING_H);
            let top = window.inner.min.y + 2.0 * TITLE_H;
            (Some(window), 0, Some(Rect::from_min_size(pos2(window.inner.min.x, top), vec2(window.inner.width(), FIELD_H))))
        }
        LayerKind::Info => {
            let fit = counts.n.min(fits(LAYER_BASE, FACT_H));
            (Some(place(INFO_W, LAYER_BASE + FACT_H * fit as f32)), fit, None)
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
    SheetGeom { screen, sheet, head, badges, rows, rows_first, rows_fit, layer, links, field, fit, held }
}

/// Where the New playlist field's caret stands before a letter, on the
/// middle of the field, in the sheet laid out by `at`: the sheet's slot
/// notes the cell under it as the caret's until a pass says where the caret
/// was drawn. None while no name is typed.
pub(crate) fn name_start(at: &SheetGeom) -> Option<Pos2> {
    at.field.map(|row| pos2(row.min.x + NAME_IN, row.center().y))
}

/// The slot between Peer recs' band row `held` and a `window` held 4
/// points under it (D-S3-7), where the window spans the row: painted the
/// ground as the scrim leaves it, before the window's shadow, which falls
/// on it as on the dimmed ground. Bare, it showed the tops of the room's
/// next row, which the window cuts, as a dashed rule under the band; the
/// PeerRecs board draws the slot clean (PeerRecs.dc.html:191-193). Beside
/// the row no band stands above it: where the window reaches over the open
/// queue, its items, off the cells' grid, show whole down to the window's
/// top, and a fill across the window cut a title there mid-glyph. Through a
/// clip of the window's part, of which the band row is a hole, so nothing
/// lands on the band. Nothing where no window is held.
fn held_slot(ui: &Ui, window: Window, held: Option<Rect>, screen: Rect, pal: &Pal) {
    let Some(band) = held else { return };
    let (left, right) = (window.frame.min.x.max(band.min.x), window.frame.max.x.min(band.max.x));
    let slot = Rect::from_min_max(pos2(left, band.max.y), pos2(right, window.frame.min.y));
    if slot.is_positive() {
        ui.painter().with_clip_rect(window.part(screen)).rect_filled(slot, 0.0, studio::under_scrim(pal.ground));
    }
}

/// The sheet and whatever stands over it, in one area over the whole
/// window, its paint in front of the chrome's other parts and its popups,
/// drawn bottom to top. First the sheet's window: its catcher, which closes
/// whatever stands on top (the picker, Song Info, Open elsewhere's list,
/// else the sheet), its frame, which takes a press and does nothing, its
/// ground, its head, its close, its badge row and its rows, all painted
/// through a clip of its part, cut round what the cells stacked over the
/// layer and the rows the scrim spares. While a layer stands over it the
/// sheet rests: nothing of it lights, shows the hand, hangs a tooltip or
/// takes a press. Under the picker and Song Info the keyboard's ring stays
/// where it stood, on the row that opened the layer where the keys opened
/// it (D-S3-11); Open elsewhere's list holds the ring itself, its row lit
/// with none. Then the picker or Song Info, laid the same way over the
/// whole window, its catcher made after the sheet's and so taking every
/// press off it ([`picker_layer`], [`info_layer`]); or Open elsewhere's
/// list beside its row, whose catcher folds it on a press off it, on the
/// sheet's frame and close as anywhere else ([`links::show`]).
pub(crate) fn show(ui: &mut Ui, view: &SheetViewOf, cx: &SheetCx) -> SheetShown {
    let mut shown = SheetShown::default();
    // The picker grows a row where why it lists no names wraps, which only
    // the face can measure.
    let mut counts = view.slot.counts.clone();
    if let Layer::Picker(picker) = &view.view.layer
        && picker.naming.is_none()
        && let Some(words) = said(&picker.names)
        && let Some(window) = geom(cx.cells, &counts).layer
    {
        counts.state_lines = state_lines(ui, &words, window).len();
    }
    let geom = geom(cx.cells, &counts);
    let screen = geom.screen;
    let id = Id::new("library-sheet");
    let ctx = ui.ctx().clone();
    // The pass after the area's first, which only sized it, hovers nothing
    // of it yet: the row under a still pointer lights from the next.
    let unseen = studio::sized_unseen(ui, id);
    let area = egui::Area::new(id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        let whole = ui.clip_rect();
        let gate = Gate::of(ui, cx.live, true);
        let rests = view.view.layer != Layer::None;
        let still = Gate::of(ui, &[], false);
        let own = if rests { &still } else { &gate };
        let close = closes(&view.view.layer);
        held_slot(ui, geom.sheet, geom.held, screen, cx.pal);
        let laid = studio::lay(ui, &gate, id, screen, geom.sheet, true, cx.pal);
        // What the window draws from here on stands inside its part.
        let part = geom.sheet.part(screen);
        ui.set_clip_rect(part);
        let mut run = Run::default();
        run.shown.parts.push(Part { rect: part, holes: cx.holes.to_vec() });
        run.shown.spots.push((screen, close.clone()));
        run.shown.spots.push((geom.sheet.frame, Act::Guard));
        run.taken.extend(laid.scrim.map(|at| (at, close)));
        head(ui, geom.head, &view.view.head, view.art, cx.pal);
        let (pressed, tip, rect) = studio::close(ui, own, id, geom.sheet, view.key_hints, cx.since_key, cx.pal);
        if !rests {
            run.shown.spots.push((rect, Act::SheetClose));
        }
        run.taken.extend(pressed.map(|at| (at, Act::SheetClose)));
        run.shown.tip(tip);
        let starred = view.view.badges.rating.map(|rating| stars(ui, own, geom.badges, rating, cx, &mut run));
        badges(ui, geom.badges, starred, &view.view.badges, view.view.lead, cx.pal);
        let label = rows(ui, own, &geom, &view.view, cx.pal, &mut run);
        // A layer's catcher covers the whole window: laid with the area's
        // clip, not the sheet's part, which would cut it to the part.
        ui.set_clip_rect(whole);
        match &view.view.layer {
            Layer::Picker(picker) => picker_layer(ui, &gate, &geom, picker, view, cx, &mut run),
            Layer::Info(info) => info_layer(ui, &gate, &geom, info, view, cx, &mut run),
            Layer::Links => {
                let at = links::show(ui, &gate, &geom, view, label.unwrap_or(geom.rows.min.x), cx, &mut run);
                run.shown.links_at = at;
            }
            Layer::None => {}
        }
        shown = run.shown;
        shown.presses = middle::egui_view::paired(ui, &gate, PointerButton::Primary, run.taken);
        if gate.fresh() || unseen {
            shown.wake = Some(Duration::ZERO);
        }
    });
    shown
}

/// The add-to-playlist picker over the sheet (D-S3-22, §6.6), its window
/// laid as the sheet's is: its catcher over the whole window, which closes
/// the picker alone, the sheet staying (ruling 4), with the hand; its
/// frame, which takes a press and does nothing; its ground. Then, through a
/// clip of its part, its title ("Add to playlist", or "New playlist" while a
/// name is typed) and its close; under them New playlist, led by the kit's
/// plus, both in the accent, and the names on view by the model's window
/// over them, in the text colour, each cut with an ellipsis 12 short of its
/// row's end; the keyboard's cursor ringed, the pointer's row raised, both
/// in the semibold. With no names listed, why (listing, a failure, none
/// yet), dim, wrapped on the names' room to two lines at most, each on its
/// own row. While the names outgrow the window a thumb stands at their
/// right, New playlist and the names stopping short of its gutter, the ring
/// with them: a press on its track brings the view there, and held it moves
/// the view with the hand. A name's id is its place and its name, so a
/// press on a place whose name changed since the pass the hand saw takes
/// nothing. While a name is typed the window is the New playlist form
/// ([`naming`]).
fn picker_layer(ui: &mut Ui, gate: &Gate, geom: &SheetGeom, picker: &PickerView, view: &SheetViewOf, cx: &SheetCx, run: &mut Run) {
    let Some(window) = geom.layer else { return };
    let (id, screen, pal) = (Id::new(PICKER), geom.screen, cx.pal);
    held_slot(ui, window, geom.held, screen, pal);
    let laid = studio::lay(ui, gate, id, screen, window, true, pal);
    let part = window.part(screen);
    ui.set_clip_rect(part);
    run.shown.parts.push(Part { rect: part, holes: cx.holes.to_vec() });
    run.shown.spots.push((screen, Act::PickClose));
    run.shown.spots.push((window.frame, Act::Guard));
    run.taken.extend(laid.scrim.map(|at| (at, Act::PickClose)));
    let title = if picker.naming.is_some() { t!("gui.pl.new") } else { t!("gui.act.add_playlist") };
    let top = studio::window_title(ui, window, &title, pal);
    let (pressed, tip, rect) = studio::close(ui, gate, id, window, view.key_hints, cx.since_key, pal);
    run.shown.spots.push((rect, Act::PickClose));
    run.taken.extend(pressed.map(|at| (at, Act::PickClose)));
    run.shown.tip(tip);
    if picker.naming.is_some() {
        naming(ui, gate, geom, picker, view, cx, run);
        return;
    }

    let inner = window.inner;
    let names = match &picker.names {
        Names::Listed(names) => names.as_slice(),
        Names::Listing | Names::Failed => &[],
    };
    // The model's window, kept to the rows this pass's window holds. While
    // the names outgrow it New and the names stop short of the thumb's
    // gutter, so the thumb never hangs from New's ring.
    let (first, visible) = view.slot.names.unwrap_or((0, 0));
    let visible = visible.min(geom.fit).min(names.len().saturating_sub(first));
    let overflows = visible < names.len();
    let right = if overflows { inner.max.x - studio::BAR_ROOM } else { inner.max.x };
    let new = Rect::from_min_max(pos2(inner.min.x, top), pos2(right, top + ROW_H));
    let response = gate.sense(ui, new, id.with("new"));
    let (on, hot) = (picker.row == 0, gate.hot(response.as_ref()));
    studio::list_row_look(ui, new, on, hot, pal);
    let font = if on || hot { strong(ROW_WORDS) } else { body(ROW_WORDS) };
    let mid = studio::caps_mid(ui, new.y_range(), &font);
    studio::icon(ui, pos2(new.min.x + ROW_IN + PLUS / 2.0, studio::led_mid(ui, mid, &font, true)), Icon::Add, pal.accent);
    let x = new.min.x + ROW_IN + PLUS + PLUS_GAP;
    studio::text(ui, pos2(x, mid), &t!("gui.pl.new"), font, pal.accent, (new.max.x - ROW_IN - x).floor().max(1.0), Align2::LEFT_CENTER);
    run.control(ui, gate, new, response.as_ref(), Act::PickNew);

    let below = new.max.y;
    let x = inner.min.x + ROW_IN;
    if let Some(words) = said(&picker.names) {
        let font = body(ROW_WORDS);
        for (k, line) in state_lines(ui, &words, window).iter().enumerate() {
            let row = Rangef::new(below + ROW_H * k as f32, below + ROW_H * (k + 1) as f32);
            studio::text(ui, pos2(x, studio::caps_mid(ui, row, &font)), line, font.clone(), pal.dim, state_room(window), Align2::LEFT_CENTER);
        }
        return;
    }
    for (k, (index, name)) in names.iter().enumerate().skip(first).take(visible).enumerate() {
        let rect = Rect::from_min_max(pos2(inner.min.x, below + ROW_H * k as f32), pos2(right, below + ROW_H * (k + 1) as f32));
        let response = gate.sense(ui, rect, id.with(("name", k, name.as_str())));
        let (on, hot) = (picker.row == index + 1, gate.hot(response.as_ref()));
        studio::list_row_look(ui, rect, on, hot, pal);
        let font = if on || hot { strong(ROW_WORDS) } else { body(ROW_WORDS) };
        let at = pos2(x, studio::caps_mid(ui, rect.y_range(), &font));
        studio::text(ui, at, &studio::one_line(name), font, pal.text, (rect.max.x - ROW_IN - x).floor().max(1.0), Align2::LEFT_CENTER);
        run.control(ui, gate, rect, response.as_ref(), Act::PickPlaylist(name.clone()));
    }
    if overflows {
        let track = Rect::from_min_max(pos2(inner.max.x - studio::THUMB_W, below), pos2(inner.max.x, below + ROW_H * visible as f32));
        let thumb = studio::live_thumb(ui, id.with("thumb"), track, names.len(), visible, first, gate, pal);
        run.taken.extend(thumb.jump.map(|(at, first)| (at, Act::ScrollTo(List::Picker, first))));
        run.shown.plain.extend(thumb.drag.map(|first| Act::ScrollTo(List::Picker, first)));
    }
}

/// Why the picker lists no names: still listing them, a failure, or none
/// yet. None while it lists some.
fn said(names: &Names) -> Option<String> {
    match names {
        Names::Listing => Some(t!("busy.listing").to_string()),
        Names::Failed => Some(t!("gui.act.playlists_failed").to_string()),
        Names::Listed(names) if names.is_empty() => Some(t!("gui.act.no_playlists").to_string()),
        Names::Listed(_) => None,
    }
}

/// The picker's `words` in `window` as they wrap on the names' room: two
/// lines at most, the second cut with an ellipsis where they still run on
/// (D-S3-22), so an instruction past one line is not cut where it starts.
fn state_lines(ui: &Ui, words: &str, window: Window) -> Vec<String> {
    let wrap = TextWrapping { max_width: state_room(window), max_rows: STATE_LINES, break_anywhere: false, overflow_character: Some('\u{2026}') };
    laid_lines(ui, words, body(ROW_WORDS), wrap)
}

/// The names' room in a picker's `window`: from their words, 12 in, to its
/// right.
fn state_room(window: Window) -> f32 {
    (window.inner.width() - ROW_IN).floor().max(1.0)
}

/// The picker's New playlist form under its title (D-S3-23, §6.6): on one
/// row the field and Create 8 after it, a primary form button ending at the
/// room's right. The field is the kit's at 14, focused: the accent's edge,
/// what was typed in the text colour and what the input method composes
/// underlined at the caret, windowed to the steady caret, its words by
/// their capitals level with Create's. The keys work it, as they work the
/// cells' field: it takes no press, the frame's guard holding it. Its
/// caret's foot goes to the host, where the input method floats. A press on
/// Create adds the song to the name typed. Under them the hint.
fn naming(ui: &Ui, gate: &Gate, geom: &SheetGeom, picker: &PickerView, view: &SheetViewOf, cx: &SheetCx, run: &mut Run) {
    let (Some(row), Some((name, caret))) = (geom.field, &picker.naming) else { return };
    let (id, pal) = (Id::new(PICKER), cx.pal);
    let label = t!("gui.pl.create");
    let create = Rect::from_min_max(pos2(row.max.x - studio::form_button_width(ui, &label), row.min.y), row.max);
    let field = Rect::from_min_max(row.min, pos2(create.min.x - CREATE_GAP, row.max.y));
    // The name as one line, its caret where it stood among what is kept.
    let at = name.char_indices().nth(*caret).map_or(name.len(), |(at, _)| at);
    let (before, after) = (studio::one_line(&name[..at]), studio::one_line(&name[at..]));
    let value = format!("{before}{after}");
    let input = Input::new(&value, before.chars().count()).focused(true, view.composition);
    run.shown.name_caret = studio::field_look(ui, id.with("name"), field, &input, &NAME_FIELD, false, pal);
    let response = gate.sense(ui, create, id.with("create"));
    studio::form_button_look(ui, create, &label, true, gate.hot(response.as_ref()), pal);
    run.control(ui, gate, create, response.as_ref(), Act::PickCreate);
    let below = Rect::from_min_size(pos2(row.min.x, row.max.y + HINT_GAP), vec2(row.width(), HINT_H));
    hint(ui, below, &picker.title, pal);
}

/// The New playlist form's hint in `row` (D-S3-23): what Enter adds to the
/// name, and that Esc goes back, dim, by its capitals. The song's title is
/// cut with an ellipsis to the room the rest of the hint leaves, so its
/// keys always stand whole however long the title runs; the cells' hint
/// runs out of their frame.
fn hint(ui: &Ui, row: Rect, title: &str, pal: &Pal) {
    let font = body(WORDS);
    let room = row.width().floor();
    let rest = studio::width_of(ui, &t!("gui.act.name_hint", title = ""), font.clone());
    // A point spare, for what a cut title's last letter may add beside
    // the words after it.
    let left = (room - rest - 1.0).floor();
    let title = studio::one_line(title);
    let kept = if studio::width_of(ui, &title, font.clone()) <= left {
        title.into_owned()
    } else {
        cut_line(ui, &title, font.clone(), left).unwrap_or_else(|| "\u{2026}".to_string())
    };
    let words = t!("gui.act.name_hint", title = kept);
    let at = pos2(row.min.x, studio::caps_mid(ui, row.y_range(), &font));
    studio::text(ui, at, &words, font, pal.dim, room, Align2::LEFT_CENTER);
}

/// Song Info over the sheet (D-S3-24, §6.7), its window laid as the
/// picker's: its catcher over the whole window, which closes Song Info
/// alone, the sheet staying (ruling 4), with the hand; its frame, which
/// takes a press and does nothing; its ground. Then, through a clip of its
/// part, its title ("Song Info") and its close, and under them one fact a
/// row of 18 points, those on view by the model's window over them (Q-S3-7):
/// the label dim in the small capitals, in a column as wide as the widest
/// label of all the track's facts, on view or not, so no value moves as
/// they scroll ([`label_column`]); the value 8 after it ([`fact_value`]);
/// label and value on one baseline, the body's by its capitals on the row.
/// While the facts outgrow the window a thumb stands in the padding at
/// their right: a press on its track brings the view there, and held it
/// moves the view with the hand.
fn info_layer(ui: &mut Ui, gate: &Gate, geom: &SheetGeom, info: &InfoView, view: &SheetViewOf, cx: &SheetCx, run: &mut Run) {
    let Some(window) = geom.layer else { return };
    let (id, screen, pal) = (Id::new("library-sheet-info"), geom.screen, cx.pal);
    held_slot(ui, window, geom.held, screen, pal);
    let laid = studio::lay(ui, gate, id, screen, window, true, pal);
    let part = window.part(screen);
    ui.set_clip_rect(part);
    run.shown.parts.push(Part { rect: part, holes: cx.holes.to_vec() });
    run.shown.spots.push((screen, Act::InfoClose));
    run.shown.spots.push((window.frame, Act::Guard));
    run.taken.extend(laid.scrim.map(|at| (at, Act::InfoClose)));
    let top = studio::window_title(ui, window, &t!("gui.act.info"), pal);
    let (pressed, tip, rect) = studio::close(ui, gate, id, window, view.key_hints, cx.since_key, pal);
    run.shown.spots.push((rect, Act::InfoClose));
    run.taken.extend(pressed.map(|at| (at, Act::InfoClose)));
    run.shown.tip(tip);

    let facts = &info.facts;
    // The model's window, kept to the rows this pass's window holds.
    let (first, shown) = view.slot.info.unwrap_or((0, 0));
    let first = first.min(facts.len());
    let shown = shown.min(geom.fit).min(facts.len() - first);
    let inner = window.inner;
    let column = label_column(ui, facts);
    let x = inner.min.x + column + LABEL_GAP;
    for (k, (label, fact)) in facts.iter().skip(first).take(shown).enumerate() {
        let row = Rangef::new(top + FACT_H * k as f32, top + FACT_H * (k + 1) as f32);
        let baseline = studio::caps_mid(ui, row, &body(WORDS)) + studio::centred_baseline(ui, WORDS);
        let at = pos2(inner.min.x, studio::mid_on(ui, baseline, studio::LABEL_SIZE));
        studio::small_caps(ui, at, &studio::one_line(label), pal.dim, column, Align2::LEFT_CENTER);
        fact_value(ui, x, inner.max.x, row, baseline, fact, pal);
    }
    if shown < facts.len() {
        let left = inner.max.x + FACTS_THUMB_OUT;
        let track = Rect::from_min_max(pos2(left, top), pos2(left + studio::THUMB_W, top + FACT_H * shown as f32));
        let thumb = studio::live_thumb(ui, id.with("thumb"), track, facts.len(), shown, first, gate, pal);
        run.taken.extend(thumb.jump.map(|(at, first)| (at, Act::ScrollTo(List::Info, first))));
        run.shown.plain.extend(thumb.drag.map(|first| Act::ScrollTo(List::Info, first)));
    }
}

/// Song Info's labels' column (D-S3-24, B6): as wide as the widest label of
/// all the track's facts, measured in the face in use, so the values stand
/// where they stand however the facts scroll; 104 points at least, 160 at
/// most, a label past that cut with an ellipsis.
fn label_column(ui: &Ui, facts: &[(String, Fact)]) -> f32 {
    let widest = facts.iter().map(|(label, _)| studio::small_caps_width(ui, &studio::one_line(label))).fold(0.0, f32::max);
    widest.ceil().clamp(LABEL_MIN, LABEL_MAX)
}

/// A fact's value on Song Info's `row` from `x` to `end`, on `baseline`,
/// cut with an ellipsis where it runs long: words in the body and figures
/// in the monospace, both in the text colour; the path in the monospace's
/// softer ink, cut from its left so its file name stands; the rating the
/// kit's star row with its words 8 after it in the gold, as the badge row
/// has them, paint only: the cells' Song Info takes no press on it.
fn fact_value(ui: &Ui, x: f32, end: f32, row: Rangef, baseline: f32, fact: &Fact, pal: &Pal) {
    let room = (end - x).floor().max(1.0);
    let put = |x: f32, s: &str, font: FontId, color: Color32| {
        studio::runs_on(ui, x, baseline, &[(studio::one_line(s).into_owned(), font, color)], (end - x).floor().max(1.0), Align::Min);
    };
    match fact {
        Fact::Words(words) => put(x, words, body(WORDS), pal.text),
        Fact::Figures(figures) => put(x, figures, mono(FIGURES), pal.text),
        Fact::Path(path) => {
            let (path, _) = studio::cut_start(ui, &studio::one_line(path), mono(FIGURES), room);
            put(x, &path, mono(FIGURES), pal.soft);
        }
        Fact::Rating(rating) => {
            // From the column's start, as the badge row's stars from its.
            let left = x + studio::STAR_PITCH / 2.0 - studio::STAR_R;
            let boxes = studio::star_row(ui, left, row, *rating, None, pal);
            put(boxes[4].max.x + RATING_GAP, &super::rating_words(Some(*rating)), mono(FIGURES), pal.gold);
        }
    }
}

/// The rating's five stars at the badge row's left (D-S3-19), on your own
/// songs: the kit's star row, each star centred in its box (160-171 to
/// 204-215 at 800×480), lit whole or by half from `rating`; the star under
/// the pointer keeps its share of fill in the text colour, with the hand
/// and, after the dwell, its tooltip "Rate", the words alone. A press on a
/// star sets its whole star, or clears the rating on the star that is it,
/// the rating this pass draws, as the cells' stars do. Returns where the
/// stars' boxes end.
fn stars(ui: &Ui, gate: &Gate, row: Rect, rating: u32, cx: &SheetCx, run: &mut Run) -> f32 {
    // A star is a point narrower than its box: its ink half a point in.
    let left = row.min.x + studio::STAR_PITCH / 2.0 - studio::STAR_R;
    let boxes = studio::star_boxes(left, row.y_range());
    let mut hot = None;
    for (k, rect) in boxes.into_iter().enumerate() {
        let whole = 2 * (k as u32 + 1);
        let response = gate.sense(ui, rect, Id::new("library-sheet-star").with(k));
        if gate.hot(response.as_ref()) {
            hot = Some(k);
            if let Some(response) = &response {
                run.shown.tip(studio::tip_under(response, &t!("gui.act.rate"), cx.since_key, cx.pal));
            }
        }
        run.control(ui, gate, rect, response.as_ref(), Act::Rate(if rating == whole { 0 } else { whole }));
    }
    studio::star_row(ui, left, row.y_range(), rating, hot, cx.pal);
    boxes[4].max.x
}

/// The sheet's rows on view (D-S3-17, D-S3-18), from the geometry's first:
/// each the kit's list row's look, 28 points, the body's width, the
/// keyboard's cursor (which stands from the open) the raised fill and the
/// accent's ring, the pointer's the raised fill, both in the semibold; its
/// words 12 in, at 14 by their capitals, cut with an ellipsis 12 short of
/// the row's end, in the row's tone: the text colour; the accent for Keep a
/// copy… and Get it; the accent's semibold for Open elsewhere… while its
/// list hangs, the list holding the keyboard's ring; Remove from queue in
/// the text colour at rest and the danger red only under the pointer
/// (ruling 5); a muted Preview dim. A press on a row runs its action. A
/// row's id is its place and its action, so a press on a place whose row
/// changed since the pass the hand saw takes nothing, never the row that
/// came to stand there. A muted row senses nothing: the frame's guard holds
/// it.
///
/// A lead's rows (§6.4): Preview leads with its clip's mark in a 10-point
/// box, its word 8 after it; Get it's job word stands at the row's end in
/// its mark's tone, and the plug-in a Get it is for 16 after its word, dim
/// and regular on the cursor too, cut 8 short of the job word, both on the
/// word's baseline. Where the list hangs the view gives no job word.
///
/// Returns where the words of the row Open elsewhere's list hangs from end,
/// while it stands on view: the list never stands over them.
fn rows(ui: &Ui, gate: &Gate, geom: &SheetGeom, view: &SheetView, pal: &Pal, run: &mut Run) -> Option<f32> {
    let mut label = None;
    for (k, index) in (geom.rows_first..view.rows.len()).take(geom.rows_fit).enumerate() {
        let row = &view.rows[index];
        let rect = Rect::from_min_size(geom.rows.min + vec2(0.0, ROW_H * k as f32), vec2(geom.rows.width(), ROW_H));
        let response = if row.live { gate.sense(ui, rect, Id::new("library-sheet-row").with((k, row.action))) } else { None };
        let (on, hot) = (view.cursor == Some(index), gate.hot(response.as_ref()));
        studio::list_row_look(ui, rect, on, hot, pal);
        let ink = match row.tone {
            RowTone::Text => pal.text,
            RowTone::Accent | RowTone::Lit => pal.accent,
            RowTone::Danger => studio::danger_ink(pal.text, hot, pal),
            RowTone::Muted => pal.dim,
        };
        let font = if on || hot || row.tone == RowTone::Lit { strong(ROW_WORDS) } else { body(ROW_WORDS) };
        let (mut x, end) = (rect.min.x + ROW_IN, rect.max.x - ROW_IN);
        let mid = studio::caps_mid(ui, rect.y_range(), &font);
        if let Some(clip) = row.lead {
            clip_mark(ui, pos2(x + MARK / 2.0, studio::led_mid(ui, mid, &font, true)), clip, pal);
            x += MARK + MARK_GAP;
        }
        let baseline = mid + studio::centred_baseline(ui, ROW_WORDS);
        // The job word first, for where the words before it must stop.
        let short = row.job.as_ref().map_or(end, |(word, mark)| {
            let job = [(studio::one_line(word).into_owned(), body(SMALL), job_ink(*mark, pal))];
            studio::runs_on(ui, end, baseline, &job, (end - x).floor().max(1.0), Align::Max).min.x - PLUGIN_SHORT
        });
        let words = studio::text(ui, pos2(x, mid), &studio::one_line(&row.words), font, ink, (short - x).floor().max(1.0), Align2::LEFT_CENTER);
        if row.tone == RowTone::Lit {
            label = Some(words.max.x);
        }
        if let Some(plugin) = &row.plugin {
            let x = words.max.x + PLUGIN_GAP;
            if short - x >= 1.0 {
                let named = [(studio::one_line(plugin).into_owned(), body(SMALL), pal.dim)];
                studio::runs_on(ui, x, baseline, &named, (short - x).floor(), Align::Min);
            }
        }
        run.control(ui, gate, rect, response.as_ref(), Act::SheetVerb(row.action));
    }
    label
}

/// A lead's Preview mark, centred on `at` (§6.4): the pause mark in the
/// accent while its clip sounds; the play mark in the accent while it is
/// idle or paused, dim while the lead has no clip this visit; a gold ring
/// while it resolves, as the cells' busy glyph.
fn clip_mark(ui: &Ui, at: Pos2, clip: Clip, pal: &Pal) {
    match clip {
        Clip::Playing => studio::mark_sized(ui, at, Mark::Pause, MARK, pal.accent),
        Clip::Idle | Clip::Paused => studio::mark_sized(ui, at, Mark::Play, MARK, pal.accent),
        Clip::Muted => studio::mark_sized(ui, at, Mark::Play, MARK, pal.dim),
        Clip::Busy => studio::busy_ring(ui, at, MARK, pal.gold),
    }
}

/// A job word's ink by its mark, the cells' tokens (keep.rs's `mark_style`):
/// a live copy in the accent, kept ok, the troubled gold, the rest dim.
fn job_ink(mark: JobMark, pal: &Pal) -> Color32 {
    match mark {
        JobMark::Copying => pal.accent,
        JobMark::Kept => pal.ok,
        JobMark::Failed | JobMark::Stopped | JobMark::Refused => pal.gold,
        JobMark::Waiting | JobMark::Stopping | JobMark::Yours | JobMark::Cancelled => pal.dim,
    }
}

/// The sheet's head in `rect` (D-S3-16): the cover where the track names
/// one, a picture with the desk's corners, its slot's hairline until the
/// picture lands; beside it, 12 after, the words on their three rows,
/// which stand where they stand whether or not their words do, so nothing
/// moves as the server's full block lands or the picture decodes: the
/// title in the 16-point semibold, cut before the close's room; the byline
/// in the body, dim; the spec in the monospace, dim. Where the track names
/// no cover the words start at the cover's place. Each line by its
/// capitals on its row, cut with an ellipsis where it runs long.
fn head(ui: &Ui, rect: Rect, head: &Head, art: Option<&Art>, pal: &Pal) {
    let mut x = rect.min.x;
    if head.art.is_some() {
        let slot = Rect::from_min_size(rect.min, Vec2::splat(rect.height()));
        cover::egui_view::picture(ui, Id::new("library-sheet-cover"), slot, art, COVER_RADIUS, pal);
        x = slot.max.x + COVER_GAP;
    }
    let title = Rangef::new(rect.min.y, rect.min.y + TITLE_ROW);
    let byline = Rangef::new(title.max, title.max + LINE_ROW);
    let spec = Rangef::new(byline.max, byline.max + LINE_ROW);
    let lines = [
        (title, &head.title, strong(TITLE_SIZE), pal.text, rect.max.x - studio::CLOSE_ROOM),
        (byline, &head.byline, body(WORDS), pal.dim, rect.max.x),
        (spec, &head.spec, mono(FIGURES), pal.dim, rect.max.x),
    ];
    for (row, words, font, color, end) in lines {
        let words = studio::one_line(words);
        if !words.is_empty() {
            // egui cuts a line at the whole point nearest the room it is
            // asked: the whole points under it never cross the line's end.
            let at = pos2(x, studio::caps_mid(ui, row, &font));
            studio::text(ui, at, &words, font, color, (end - x).floor().max(1.0), Align2::LEFT_CENTER);
        }
    }
}

/// The badge row in `row` (D-S3-20), every word on one baseline, the body's
/// by its capitals on the row: on your own songs the rating's words 8 after
/// the stars, which end at `stars` ("3.5" in the monospace, gold; "Rate",
/// dim, while unrated); then the key, the tempo and Lyrics, 16 apart, dim,
/// the figures in the monospace; then whose song it is ("from {server}")
/// and, while it answers, 24 after it the ok LED and 6 after that
/// "online". Each fact stands only where it ends inside the row, in order,
/// the next tried where one does not, as the cells drop them. On a lead's
/// form (`lead`) whose song it is names a peer, whose label is a
/// stranger's, of any length: it is cut with an ellipsis to what the row
/// leaves once "online" is kept, as the cells cut it, so both stand.
fn badges(ui: &Ui, row: Rect, stars: Option<f32>, badges: &Badges, lead: bool, pal: &Pal) {
    let baseline = studio::caps_mid(ui, row.y_range(), &body(WORDS)) + studio::centred_baseline(ui, WORDS);
    let fits = |x: f32, s: &str, font: &FontId| x + studio::width_of(ui, s, font.clone()) <= row.max.x;
    // Where it ends.
    let put = |x: f32, s: &str, font: FontId, color: Color32| {
        let room = (row.max.x - x).max(1.0);
        studio::runs_on(ui, x, baseline, &[(s.to_string(), font, color)], room, Align::Min).max.x
    };
    let mut end = None;
    if let (Some(rating), Some(stars)) = (badges.rating, stars) {
        let words = super::rating_words(Some(rating));
        let x = stars + RATING_GAP;
        end = Some(if words.is_empty() {
            put(x, &t!("gui.act.rate"), body(WORDS), pal.dim)
        } else {
            put(x, &words, mono(FIGURES), pal.gold)
        });
    }
    let next = |end: Option<f32>| end.map_or(row.min.x, |end| end + FACT_GAP);
    for badge in &badges.facts {
        let (words, font) = match badge {
            Badge::Figures(words) => (studio::one_line(words), mono(FIGURES)),
            Badge::Words(words) => (studio::one_line(words), body(WORDS)),
        };
        let x = next(end);
        if fits(x, &words, &font) {
            end = Some(put(x, &words, font, pal.dim));
        }
    }
    let Some((server, online)) = &badges.from else { return };
    let x = next(end);
    let said = t!("gui.act.online");
    let server = if lead {
        let kept = if *online { LED_GAP + LED_SIDE + ONLINE_GAP + studio::width_of(ui, &said, body(WORDS)) } else { 0.0 };
        let frame = studio::width_of(ui, &t!("gui.act.from_server", server = ""), body(WORDS));
        let Some(cut) = cut_line(ui, server, body(WORDS), (row.max.x - x - frame - kept).floor()) else { return };
        cut
    } else {
        server.clone()
    };
    let from = t!("gui.act.from_server", server = server);
    if !lead && !fits(x, &from, &body(WORDS)) {
        return;
    }
    let led = put(x, &from, body(WORDS), pal.dim) + LED_GAP;
    let x = led + LED_SIDE + ONLINE_GAP;
    if *online && fits(x, &said, &body(WORDS)) {
        // On the middle of the small letters beside it.
        let mid = studio::led_mid(ui, studio::mid_on(ui, baseline, WORDS), &body(WORDS), false);
        studio::led(ui, pos2(led + LED_SIDE / 2.0, mid), pal.ok);
        put(x, &said, body(WORDS), pal.dim);
    }
}

/// `s` in `font` cut with an ellipsis to `max_w`, as egui cuts a line it
/// draws: whole where it fits; None where not one letter fits before the
/// ellipsis.
fn cut_line(ui: &Ui, s: &str, font: FontId, max_w: f32) -> Option<String> {
    let cut = laid_lines(ui, s, font, TextWrapping::truncate_at_width(max_w.max(1.0))).into_iter().next()?;
    cut.chars().any(|c| c != '\u{2026}').then_some(cut)
}

/// The lines egui lays `s` out in, set in `font` and wrapped by `wrap`:
/// each line's letters, with the ellipsis where egui cut it.
fn laid_lines(ui: &Ui, s: &str, font: FontId, wrap: TextWrapping) -> Vec<String> {
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat { font_id: font, ..Default::default() });
    job.wrap = wrap;
    let galley = ui.painter().layout_job(job);
    galley.rows.iter().map(|row| row.row.glyphs.iter().map(|g| g.chr).collect::<String>().trim_end().to_string()).collect()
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

mod links;

#[cfg(test)]
mod tests;
