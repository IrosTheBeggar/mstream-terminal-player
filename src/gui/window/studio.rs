//! The Studio kit: the look the egui pages wear in the desktop window's
//! panel (panel.rs), and the pieces they draw it with. The Stats page wore
//! it first (src/admin/stats/egui_view.rs); the admin rooms wear it too,
//! after the Claude Design canvas of the Admin screen (2026-11-20).
//!
//! The look is a mixing desk's — square corners, hairline panels, labels
//! in spaced capitals, figures in the grid's own monospace (Hack, already
//! in the binary), and LED meters for bars, each a row or a column of small
//! lit segments. The ground is the kit's, so a panel meets the cells
//! around it with no seam.
//!
//! Nothing here holds a page's state or edits it: every widget draws what
//! it is handed and says what the pointer did to it, and the page turns
//! that into one of its own acts. Keys never reach egui (panel.rs), so a
//! field is drawn from the page's own value and caret, which the page's
//! key handler edits as it always has.
//!
//! Built only with the window: the terminal build has no panel to draw in.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::epaint::{CornerRadius, Shadow, Shape, StrokeKind};
use egui::text::{CCursor, LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Align2, Color32, CursorIcon, FontFamily, FontId, Galley, Id, Layout, Pos2, Rangef, Rect, Response, ScrollArea,
    Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use ratatui::style::Color;
use unicode_segmentation::UnicodeSegmentation;

use super::panel::STRONG;
use crate::kit::theme::th;
use crate::kit::{STRIP_BUCKETS, WARN, bucket_glyph, snap_bucket, warned};

/// The desk's corners: square, softened by a point or two.
const RADIUS: u8 = 3;
/// An LED segment's height and the dark gap above it, in points.
pub(crate) const LED: f32 = 4.0;
pub(crate) const LED_GAP: f32 = 2.0;
/// Spaced capitals: this much extra room per letter, as a share of the size.
const TRACK: f32 = 0.12;
/// The small labels' wider tracking (field labels, table headings, chips).
const LABEL_TRACK: f32 = 0.14;
/// The small labels' size.
pub(crate) const LABEL_SIZE: f32 = 10.5;
/// The scrim a modal lays over its room: the canvas's rgba(9, 10, 15, .62).
pub(crate) const SCRIM: Color32 = Color32::from_rgba_premultiplied(6, 6, 9, 158);
/// A control's click target, square: the canvas's 28-point buttons.
pub(crate) const HIT: f32 = 28.0;

/// The desk's palette. The ground, the ok green, the gold and the danger
/// red are the kit's (the window pins truecolour, so every role is an RGB;
/// the fallbacks are the canvas hexes); the rest is Studio's own.
pub(crate) struct Pal {
    pub ground: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub edge: Color32,
    pub edge_strong: Color32,
    pub text: Color32,
    /// Secondary figures and paths, a step under the text.
    pub soft: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_hot: Color32,
    pub on_accent: Color32,
    pub unlit: Color32,
    pub down: Color32,
    pub up: Color32,
    pub gold: Color32,
    pub ok: Color32,
    /// Destructive hover (a row's remove), never decoration.
    pub danger: Color32,
}

impl Pal {
    pub(crate) fn now() -> Pal {
        let th = th();
        let rgb = |c: Color, fallback: Color32| match c {
            Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
            _ => fallback,
        };
        let ground = th.ground_rgb.map_or(Color32::from_rgb(0x12, 0x13, 0x1c), |(r, g, b)| Color32::from_rgb(r, g, b));
        Pal {
            ground,
            panel: lift(ground, 6),
            raised: lift(ground, 14),
            edge: lift(ground, 22),
            edge_strong: lift(ground, 36),
            text: Color32::from_rgb(0xe6, 0xe6, 0xe3),
            soft: Color32::from_rgb(0xc4, 0xc5, 0xc1),
            dim: Color32::from_rgb(0x9a, 0x9c, 0x98),
            accent: Color32::from_rgb(0xf2, 0xa9, 0x3b),
            accent_hot: Color32::from_rgb(0xff, 0xcf, 0x7a),
            on_accent: Color32::from_rgb(0x1a, 0x12, 0x06),
            unlit: lift(ground, 18),
            down: Color32::from_rgb(0xff, 0x8a, 0x6b),
            up: rgb(th.ok, Color32::from_rgb(0x8f, 0xd1, 0x8b)),
            gold: rgb(th.gold, Color32::from_rgb(0xe0, 0xb4, 0x5a)),
            ok: rgb(th.ok, Color32::from_rgb(0x8f, 0xd1, 0x8b)),
            danger: rgb(th.danger, Color32::from_rgb(0xe0, 0x6c, 0x75)),
        }
    }
}

/// `c` seen through a modal's scrim, as egui blends it over `c`: what the
/// host's cells beside a room's modal wear, so the whole room reads as
/// under it.
pub(crate) fn under_scrim(c: Color32) -> Color32 {
    let keep = 1.0 - f32::from(SCRIM.a()) / 255.0;
    let mix = |s: u8, d: u8| (f32::from(s) + f32::from(d) * keep).round().min(255.0) as u8;
    Color32::from_rgb(mix(SCRIM.r(), c.r()), mix(SCRIM.g(), c.g()), mix(SCRIM.b(), c.b()))
}

/// `c` lifted toward white by `by` of 255, opaque.
fn lift(c: Color32, by: u8) -> Color32 {
    let up = |v: u8| v.saturating_add(by);
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

/// Names and prose: the system's UI face.
pub(crate) fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Labels, set in spaced capitals ([`caps`]): the UI face's semibold.
pub(crate) fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

/// Figures: the grid's monospace.
pub(crate) fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub(crate) fn square() -> CornerRadius {
    CornerRadius::same(RADIUS)
}

/// A page's pass begins here: egui styled for the desk (once per context),
/// the ground painted over the whole of `ui`, and the palette to draw with.
pub(crate) fn begin(ui: &Ui) -> Pal {
    let pal = Pal::now();
    style_once(ui.ctx(), &pal);
    ui.painter().rect_filled(ui.max_rect(), 0.0, pal.ground);
    pal
}

/// A scroll bar's thumb as the boards draw every one (their thin
/// `scrollbar-color: #363740 transparent`): [`THUMB_W`] points wide, its
/// ends rounded, on no track, in the strong edge at rest — the dim lifted
/// to [`THUMB_REST`] over the ground, so the whole bar brightens to the dim
/// under the pointer — and the accent in the hand. The server's log draws
/// its own thumb so (server_log/egui_view.rs); egui's areas wear it
/// through [`style_once`].
pub(crate) const THUMB_W: f32 = 6.0;
/// How much of the dim a thumb at rest shows over the ground: the strong
/// edge's lift.
pub(crate) const THUMB_REST: f32 = 0.265;
/// The shortest thumb, a fingertip's.
pub(crate) const THUMB_MIN: f32 = 20.0;
/// The room a list's rows leave at their right while they overflow, for
/// the thumb over it: the thumb's [`THUMB_W`] and 4 points before it.
pub(crate) const BAR_ROOM: f32 = THUMB_W + 4.0;

/// egui's look for the desk, set once per context, which every page that
/// draws in the panel shares: dark; a scroll bar the boards' thumb
/// ([`THUMB_W`]) at the area's right edge whenever there is more than the
/// view shows, over the room the area's rows leave for it ([`BAR_ROOM`]);
/// a tooltip the canvas's, raised on a strong-edged hairline with no
/// shadow.
pub(crate) fn style_once(ctx: &egui::Context, pal: &Pal) {
    let id = Id::new("studio-styled");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.set_theme(egui::Theme::Dark);
    let (accent, text, ground, edge, raised, dim) = (pal.accent, pal.text, pal.ground, pal.edge_strong, pal.raised, pal.dim);
    ctx.all_styles_mut(|style| {
        style.visuals.selection.bg_fill = accent;
        style.visuals.extreme_bg_color = ground;
        style.visuals.panel_fill = ground;
        // A tooltip's box: the canvas's (Log.dc.html), padded 6 by 10.
        style.visuals.window_fill = raised;
        style.visuals.window_stroke = Stroke::new(1.0, edge);
        style.visuals.window_corner_radius = square();
        style.visuals.menu_corner_radius = square();
        style.visuals.popup_shadow = Shadow::NONE;
        style.spacing.menu_margin = egui::Margin::symmetric(10, 6);
        style.text_styles.insert(egui::TextStyle::Body, body(13.0));
        let widgets = &mut style.visuals.widgets;
        widgets.noninteractive.fg_stroke.color = text;
        for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
            state.fg_stroke.color = text;
            state.corner_radius = CornerRadius::same((THUMB_W / 2.0) as u8);
        }
        // The thumb: the dim, shown at THUMB_REST while the pointer is off
        // the bar (the strong edge over the ground) and whole on it; the
        // accent in the hand.
        widgets.inactive.bg_fill = dim;
        widgets.hovered.bg_fill = dim;
        widgets.active.bg_fill = accent;
        // Floating, so the thumb neither grows under the pointer nor takes
        // room of its own: the rows leave BAR_ROOM for it (Table, Dialog).
        // Never a track.
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: THUMB_W,
            floating_width: THUMB_W,
            floating_allocated_width: 0.0,
            bar_inner_margin: 0.0,
            bar_outer_margin: 0.0,
            handle_min_length: THUMB_MIN,
            foreground_color: false,
            dormant_handle_opacity: THUMB_REST,
            active_handle_opacity: THUMB_REST,
            interact_handle_opacity: 1.0,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        style.spacing.item_spacing = vec2(8.0, 0.0);
        style.interaction.tooltip_delay = 0.0;
    });
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// What the host has standing over a page this frame, which the page cannot
/// see for itself: egui draws the page on a layer of its own, and the
/// host's dialogs are in the cells or on the chrome's layer. The host notes
/// it in the page's context ahead of each pass ([`note_above`]). A page
/// whose host notes nothing (the setup wizard's) has nothing over it, and
/// neither has the chrome, whose own windows share its context.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Above {
    /// A modal that dims the whole window is up (`Gui::dims_the_window`): the
    /// host's scrim lies over the page, and a modal of the page's own lays
    /// none ([`modal_window`]).
    pub window_dims: bool,
    /// A dialog of the host's is up (`Gui::modal_open`), which has the
    /// keyboard: the page's open field rests ([`field_box`]). The server
    /// menu is none, under which typing goes on.
    pub dialog: bool,
}

/// The host's word on what stands over the page whose context `ctx` is.
pub(crate) fn note_above(ctx: &egui::Context, above: Above) {
    ctx.data_mut(|d| d.insert_temp(Id::new("above-the-page"), above));
}

/// What stands over the page, by the last word of its host.
fn above(ctx: &egui::Context) -> Above {
    ctx.data(|d| d.get_temp(Id::new("above-the-page"))).unwrap_or_default()
}

/// Rows of the list that the field with the keyboard narrows with every letter,
/// as this pass draws them ([`Table::narrowed`]), for the host to note beside its
/// caret (`Surface::note_narrowed`).
fn note_narrowed(ctx: &egui::Context, rows: Rect) {
    let id = Id::new("narrowed-rows");
    ctx.data_mut(|d| {
        let noted: &mut Option<Rect> = d.get_temp_mut_or_default(id);
        *noted = Some(noted.map_or(rows, |noted| noted.union(rows)));
    });
}

/// Those rows, all of them, taken by the host once a pass, or each of its runs,
/// has drawn.
pub(crate) fn take_narrowed(ctx: &egui::Context) -> Option<Rect> {
    ctx.data_mut(|d| d.remove_temp::<Option<Rect>>(Id::new("narrowed-rows"))).flatten()
}

/// The pointing hand over a control a click acts on: the GUI shows it
/// for the panel as it does for its own cells.
pub(crate) fn hand(response: Response) -> Response {
    response.on_hover_cursor(CursorIcon::PointingHand)
}

// ── Text ──────────────────────────────────────────────────────────────────

/// How egui sets a line in a face: its ascent (from the line's top to its
/// baseline, as egui lays out with it), where a lone line's baseline
/// stands under its top (the ascent as egui rounds it), its row's height,
/// and how far over the baseline the ink of its small letters and of its
/// capitals reaches (an "x"'s and an "H"'s).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Metrics {
    pub ascent: f32,
    pub baseline: f32,
    pub row: f32,
    pub small: f32,
    pub capital: f32,
}

/// `font`'s [`Metrics`], read off a laid-out "xH" (egui keeps it). Where
/// the face draws no ink for either letter, the UI face's usual shares of
/// the size stand in.
pub(crate) fn metrics(ui: &Ui, font: &FontId) -> Metrics {
    let galley = ui.painter().layout_no_wrap("xH".to_string(), font.clone(), Color32::WHITE);
    let glyphs = galley.rows.first().map_or(&[][..], |r| &r.row.glyphs[..]);
    let ink = |k: usize, share: f32| glyphs.get(k).map(|g| -g.uv_rect.offset.y).filter(|h| *h > 0.0).unwrap_or(font.size * share);
    let ascent = glyphs.first().map_or(font.size, |g| g.font_ascent);
    Metrics {
        ascent,
        baseline: first_baseline(&galley).unwrap_or(ascent),
        row: galley.size().y,
        small: ink(0, 0.5),
        capital: ink(1, 0.7),
    }
}

/// Where a laid-out line stands on its baseline under the galley's top: in
/// the face of its first run (its family's first), where egui stands a
/// letter of that face first in the line, on the pixel it rounds to,
/// whichever face drew the letter that is. egui stands a letter the face
/// lacks on its fallback's baseline, set where the two faces' line boxes
/// share a middle, so a line led by a CJK letter would report the CJK
/// face's: 4 points over Segoe UI's at 12.5 points for Yu Gothic, and the
/// line stood on it as far under the words beside it. None for an empty
/// one.
fn first_baseline(galley: &egui::Galley) -> Option<f32> {
    let row = galley.rows.first()?;
    let g = row.row.glyphs.first()?;
    let ppp = galley.pixels_per_point.max(f32::EPSILON);
    // As egui stands a letter of the line's own face: on that face's
    // ascent, lowered by its run's share of the room the row's tallest run
    // leaves it. egui measures that room on the row's height in whole
    // pixels, and the galley reports the height rounded to a 32nd of a
    // point: taken as reported, a letter that egui stood on a pixel's half
    // rounded the other way, a pixel off where egui drew it.
    let run = galley.job.sections.iter().find(|section| !section.byte_range.is_empty());
    let valign = run.map_or(1.0, |section| section.format.valign.to_factor());
    let height = (row.row.size.y * ppp).round() / ppp;
    let own = g.font_ascent + valign * (height - g.line_height);
    Some(row.pos.y + (own * ppp).round() / ppp)
}

/// How far under its own middle a line centred on a point has its baseline
/// when it shares the UI face's: where egui stands a line of the UI face
/// at `size` centred there. Every line the kit centres stands on it,
/// whatever its face, so a figure in the monospace sits on the baseline of
/// the words beside it rather than half its smaller descent higher.
pub(crate) fn centred_baseline(ui: &Ui, size: f32) -> f32 {
    let face = metrics(ui, &body(size));
    face.baseline - face.row / 2.0
}

/// `s` in one line no wider than `max_w`, an ellipsis where it is cut,
/// `spacing` points between letters, anchored at `pos` by `align` — a line
/// centred on `pos` standing on the UI face's baseline at its size
/// ([`centred_baseline`]), whatever its own face. Returns where it was
/// drawn.
#[allow(clippy::too_many_arguments)]
fn spaced(ui: &Ui, pos: Pos2, s: &str, font: FontId, color: Color32, spacing: f32, max_w: f32, align: Align2) -> Rect {
    spaced_inked(ui, pos, s, font, color, spacing, max_w, align).0
}

/// [`spaced`], and where its ink fell: the span its glyphs cover, not the
/// room its line leaves over and under them (nothing for no glyph).
#[allow(clippy::too_many_arguments)]
fn spaced_inked(ui: &Ui, pos: Pos2, s: &str, font: FontId, color: Color32, spacing: f32, max_w: f32, align: Align2) -> (Rect, Rect) {
    let restand = font.family != FontFamily::Proportional && align.y() == Align::Center;
    let size = font.size;
    let format = TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() };
    let mut job = LayoutJob::single_section(s.to_string(), format);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    let galley = ui.painter().layout_job(job);
    let mut rect = align.anchor_size(pos, galley.size());
    if restand && let Some(baseline) = first_baseline(&galley) {
        rect = rect.translate(vec2(0.0, centred_baseline(ui, size) - (baseline - galley.size().y / 2.0)));
    }
    let ink = galley.mesh_bounds.translate(rect.min.to_vec2());
    ui.painter().galley(rect.min, galley, color);
    (rect, ink)
}

/// `s` in one line, as [`spaced`] with no extra room between letters.
pub(crate) fn text(ui: &Ui, pos: Pos2, s: &str, font: FontId, color: Color32, max_w: f32, align: Align2) -> Rect {
    spaced(ui, pos, s, font, color, 0.0, max_w, align)
}

/// [`text`], and where its ink fell ([`spaced_inked`]).
fn text_inked(ui: &Ui, pos: Pos2, s: &str, font: FontId, color: Color32, max_w: f32, align: Align2) -> (Rect, Rect) {
    spaced_inked(ui, pos, s, font, color, 0.0, max_w, align)
}

/// A label in the desk's spaced capitals.
pub(crate) fn caps(ui: &Ui, pos: Pos2, s: &str, size: f32, color: Color32, max_w: f32, align: Align2) -> Rect {
    spaced(ui, pos, &s.to_uppercase(), strong(size), color, size * TRACK, max_w, align)
}

/// How wide [`caps`] draws `s` at `size`.
pub(crate) fn caps_width(ui: &Ui, s: &str, size: f32) -> f32 {
    tracked_width(ui, s, size, TRACK)
}

/// The small label over a field, a table's heading, a chip's word: the
/// semibold face at [`LABEL_SIZE`] in capitals tracked wider than [`caps`].
pub(crate) fn small_caps(ui: &Ui, pos: Pos2, s: &str, color: Color32, max_w: f32, align: Align2) -> Rect {
    small_caps_inked(ui, pos, s, color, max_w, align).0
}

/// [`small_caps`], and where its ink fell ([`spaced_inked`]).
fn small_caps_inked(ui: &Ui, pos: Pos2, s: &str, color: Color32, max_w: f32, align: Align2) -> (Rect, Rect) {
    spaced_inked(ui, pos, &s.to_uppercase(), strong(LABEL_SIZE), color, LABEL_SIZE * LABEL_TRACK, max_w, align)
}

/// How wide [`small_caps`] draws `s`.
pub(crate) fn small_caps_width(ui: &Ui, s: &str) -> f32 {
    tracked_width(ui, s, LABEL_SIZE, LABEL_TRACK)
}

fn tracked_width(ui: &Ui, s: &str, size: f32, track: f32) -> f32 {
    let format =
        TextFormat { font_id: strong(size), color: Color32::WHITE, extra_letter_spacing: size * track, ..Default::default() };
    ui.painter().layout_job(LayoutJob::single_section(s.to_uppercase(), format)).size().x
}

/// How wide `s` is in `font`.
pub(crate) fn width_of(ui: &Ui, s: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(s.to_string(), font, Color32::WHITE).size().x
}

/// `s` bare of the marks the cells set at a word's ends — a state's bullet,
/// a tick, the arrows at a button's — which the desk draws as its own
/// shapes (an LED, a tick box, the button itself) or, as the canvas's
/// buttons, not at all.
pub(crate) fn bare(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '•' | '●' | '✓' | '◂' | '▸' | '◄' | '►'))
}

/// A button's words bare of the key the cells lead them with ("y copy",
/// "^T test"): the canvas's buttons carry the word alone and name the key
/// in their tooltip. The words, and the key where there was one.
pub(crate) fn unkeyed(s: &str) -> (&str, Option<&str>) {
    let s = s.trim();
    match s.split_once(' ') {
        Some((key, rest)) if !rest.trim().is_empty() && (key.chars().count() == 1 || (key.starts_with('^') && key.chars().count() == 2)) => {
            (rest.trim_start(), Some(key))
        }
        _ => (s, None),
    }
}

/// `s` cut at its start to fit `max_w` in `font`, an ellipsis standing for
/// what went, so a path keeps its leaf in view (the canvas's paths, and the
/// cells'): the line, and whether it was cut. Whole graphemes go, never a
/// part of one, so no accent or joined emoji is left torn after the "…".
pub(crate) fn cut_start(ui: &Ui, s: &str, font: FontId, max_w: f32) -> (String, bool) {
    if width_of(ui, s, font.clone()) <= max_w {
        return (s.to_string(), false);
    }
    // The fewest graphemes dropped from the head that let the rest fit:
    // the narrower the tail the likelier, so a binary search finds it.
    let starts: Vec<usize> = s.grapheme_indices(true).map(|(at, _)| at).collect();
    let tail = |k: usize| starts.get(k).map_or("", |&at| &s[at..]);
    let (mut lo, mut hi) = (1, starts.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if width_of(ui, &format!("…{}", tail(mid)), font.clone()) <= max_w {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    (format!("…{}", tail(lo)), true)
}

/// One run of a line set in several faces and colours (a state word in its
/// tone, the facts plain, a figure in the monospace): its words, its face
/// and its colour.
pub(crate) type Run = (String, FontId, Color32);

/// The line heights that set runs in `fonts` on one baseline: egui stands
/// each run's baseline its own ascent over its row's foot, so runs of
/// faces with other descents ride above or below one another unless each
/// run's line height is its ascent and one depth all share. The depth is
/// the deepest descent, or what a line `line` tall leaves under the
/// tallest ascent (a paragraph's leading), so the baseline stands that
/// ascent under the line's top. A line of one face lays out as it always
/// did.
fn shared_baseline(ui: &Ui, fonts: &[&FontId], line: Option<f32>) -> Vec<f32> {
    let all: Vec<Metrics> = fonts.iter().map(|f| metrics(ui, f)).collect();
    let top = all.iter().map(|m| m.ascent).fold(0.0, f32::max);
    let depth = line.map_or_else(|| all.iter().map(|m| m.row - m.ascent).fold(0.0, f32::max), |h| h - top);
    all.iter().map(|m| (m.ascent + depth).max(1.0)).collect()
}

/// `parts` as one job, each run in its own face and colour, every run on
/// one baseline ([`shared_baseline`]).
fn run_job(ui: &Ui, parts: &[Run]) -> LayoutJob {
    let parts: Vec<&Run> = parts.iter().filter(|(s, ..)| !s.is_empty()).collect();
    let fonts: Vec<&FontId> = parts.iter().map(|(_, font, _)| font).collect();
    let heights = shared_baseline(ui, &fonts, None);
    let mut job = LayoutJob::default();
    for ((s, font, color), h) in parts.into_iter().zip(heights) {
        job.append(s, 0.0, TextFormat { font_id: font.clone(), color: *color, line_height: Some(h), ..Default::default() });
    }
    job
}

/// How wide `parts` lay out in one line.
pub(crate) fn runs_width(ui: &Ui, parts: &[Run]) -> f32 {
    ui.painter().layout_job(run_job(ui, parts)).size().x
}

/// `parts` in one line no wider than `max_w`, cut with an ellipsis where
/// they run long, anchored at `pos` by `align`, on one baseline — a line
/// centred on `pos` standing on the UI face's at its first run's size, as
/// [`text`] stands one. Returns where it was drawn.
pub(crate) fn runs(ui: &Ui, pos: Pos2, parts: &[Run], max_w: f32, align: Align2) -> Rect {
    let mut job = run_job(ui, parts);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    let galley = ui.painter().layout_job(job);
    let mut rect = align.anchor_size(pos, galley.size());
    if align.y() == Align::Center
        && let Some((_, font, _)) = parts.iter().find(|(s, ..)| !s.is_empty())
        && let Some(baseline) = first_baseline(&galley)
    {
        rect = rect.translate(vec2(0.0, centred_baseline(ui, font.size) - (baseline - galley.size().y / 2.0)));
    }
    ui.painter().galley(rect.min, galley, Color32::WHITE);
    rect
}

/// [`runs`] standing on `baseline` rather than centred on a middle:
/// anchored at `x` by `align`, its first line's baseline on `baseline`
/// ([`mid_on`]), the prose's beside it. Returns where it was drawn.
pub(crate) fn runs_on(ui: &Ui, x: f32, baseline: f32, parts: &[Run], max_w: f32, align: Align) -> Rect {
    let size = parts.iter().find(|(s, ..)| !s.is_empty()).map_or(13.0, |(_, font, _)| font.size);
    runs(ui, pos2(x, mid_on(ui, baseline, size)), parts, max_w, Align2([align, Align::Center]))
}

/// `s` as runs in `font` and `color`, each of `figures` found in it, in
/// order, set in `figure` instead: a path, a count or a time in the grid's
/// monospace inside a room's sentence, as the canvas sets its figures. A
/// figure not found, or empty, is passed over.
pub(crate) fn with_figures(s: &str, figures: &[&str], font: FontId, figure: FontId, color: Color32) -> Vec<Run> {
    let mut parts = Vec::new();
    let mut rest = s;
    for f in figures.iter().filter(|f| !f.is_empty()) {
        if let Some(at) = rest.find(f) {
            parts.push((rest[..at].to_string(), font.clone(), color));
            parts.push((f.to_string(), figure.clone(), color));
            rest = &rest[at + f.len()..];
        }
    }
    parts.push((rest.to_string(), font, color));
    parts.retain(|(s, ..)| !s.is_empty());
    parts
}

/// One line of words, a row of the layout `h` tall and the column wide,
/// cut with an ellipsis where it runs long. Returns where it was drawn.
pub(crate) fn line(ui: &mut Ui, h: f32, s: &str, font: FontId, color: Color32) -> Rect {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    body_row(ui, row.min.y, row.max.y);
    text(ui, row.left_center(), s, font, color, w, Align2::LEFT_CENTER)
}

/// A label's row: the small capitals' 14 points.
const LABEL_H: f32 = 14.0;

/// A field's or a group's label, a [`LABEL_H`] row of the layout the column
/// wide ([`label_at`]). Returns the row.
pub(crate) fn label(ui: &mut Ui, s: &str, pal: &Pal) -> Rect {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, LABEL_H), Sense::hover());
    label_at(ui, row.left_center(), s, w, pal);
    row
}

/// A label from `pos`, its left middle, no wider than `max_w`: its words
/// up to the first "·" in dim small capitals, the rest — the hint, from
/// its "·" — dim in the UI face a space after them (the canvas's
/// "DESTINATION · another drive, …"), only where some of it fits. In a
/// [`Dialog`]'s body it is a row of its own ([`body_row`]) from the top of
/// its ink to its foot — the capitals and the hint's letters, not the room
/// over and under them — so the view ends between it and what is next to
/// it, not over a label whose capitals it never reached. Returns where it
/// was drawn.
pub(crate) fn label_at(ui: &Ui, pos: Pos2, s: &str, max_w: f32, pal: &Pal) -> Rect {
    let (head, hint) = match s.find('·') {
        Some(at) => (s[..at].trim_end(), &s[at..]),
        None => (s, ""),
    };
    let (mut drawn, mut ink) = small_caps_inked(ui, pos, head, pal.dim, max_w, Align2::LEFT_CENTER);
    let (from, end) = (drawn.max.x + 6.0, pos.x + max_w);
    if !hint.is_empty() && end - from >= 16.0 {
        let (words, words_ink) = text_inked(ui, pos2(from, pos.y), hint, body(13.0), pal.dim, end - from, Align2::LEFT_CENTER);
        (drawn, ink) = (drawn.union(words), ink.union(words_ink));
    }
    body_row(ui, ink.min.y, ink.max.y);
    drawn
}

/// The canvas's prose: words wrapped to a width, in one face and colour or
/// as several [`Run`]s, `line` times the first run's size apart (the
/// canvas's 1.3 by default), in at most `rows` lines with the last cut
/// with an ellipsis, a line that would end below `floor` left out whole
/// rather than cut through (as the cells leave out a row past the column's
/// end), a `lead` mark (a list's "+", a warning's "!") standing in a column
/// of its own with the lines wrapped beside it, and words with no spaces (a
/// ticket) broken `anywhere` to fill each line.
pub(crate) struct Para {
    parts: Vec<Run>,
    line: f32,
    rows: usize,
    floor: f32,
    lead: Option<Leading>,
    anywhere: bool,
}

/// What stands before a [`Para`]'s words, and how far in they start.
enum Leading {
    /// This mark, in the first run's face, the words 8 points after it.
    Mark(String),
    /// A warning's "!", in this face, the words where [`WARN`] in it ends.
    Warning(FontId),
    /// A warning's "!" in a list of [`LIST_MARK`]s, in this face: in the
    /// middle of their column, the words where theirs start.
    Listed(FontId),
}

/// The canvas's prose leading: its body's line-height.
const PARA_LINE: f32 = 1.3;

impl Para {
    pub(crate) fn new(s: &str, font: FontId, color: Color32) -> Para {
        Para::runs(&[(s.to_string(), font, color)])
    }

    pub(crate) fn runs(parts: &[Run]) -> Para {
        Para { parts: parts.to_vec(), line: PARA_LINE, rows: usize::MAX, floor: f32::INFINITY, lead: None, anywhere: false }
    }

    /// Lines `k` times the first run's size apart.
    pub(crate) fn line(self, k: f32) -> Para {
        Para { line: k, ..self }
    }

    /// At most `n` lines, the last cut with an ellipsis.
    pub(crate) fn rows(self, n: usize) -> Para {
        Para { rows: n.max(1), ..self }
    }

    /// Lines that would end below `y` left out whole.
    pub(crate) fn floor(self, y: f32) -> Para {
        Para { floor: y, ..self }
    }

    /// `mark` in a column of its own before the words, 8 points from them,
    /// the wrapped lines hanging under the first one's words.
    pub(crate) fn lead(self, mark: &str) -> Para {
        Para { lead: Some(Leading::Mark(mark.to_string())), ..self }
    }

    /// Led by a warning's "!" in `font`, the words' own, the wrapped lines
    /// hanging under the first one's words. They start where the text "! "
    /// puts them, not a list's 8 points after the mark, so a warning of
    /// several lines and one set in a single line as text ([`warned`])
    /// stand on one edge where they meet. The face is named, for a sentence
    /// that opens on a figure ([`figured`]): the mark is the words'.
    pub(crate) fn led_by_warning(self, font: FontId) -> Para {
        Para { lead: Some(Leading::Warning(font)), ..self }
    }

    /// A warning: `s` led by its mark ([`Para::led_by_warning`]), or no
    /// mark where there are no words.
    pub(crate) fn warned(s: &str, font: FontId, color: Color32) -> Para {
        let para = Para::new(s, font.clone(), color);
        if s.is_empty() { para } else { para.led_by_warning(font) }
    }

    /// Lines broken at any letter, each filled to the width: a ticket, whose
    /// colons and dashes would otherwise end its lines short.
    pub(crate) fn anywhere(self) -> Para {
        Para { anywhere: true, ..self }
    }

    /// A row of the layout the column wide, as tall as its lines, each
    /// line a row of a Dialog's body ([`body_row`]). Returns where they
    /// were drawn.
    pub(crate) fn show(self, ui: &mut Ui) -> Rect {
        let w = ui.available_width();
        self.show_in(ui, w)
    }

    /// [`Para::show`] wrapped at `w`, a measure of its own (a room's pitch,
    /// narrower than the column), the row no wider than the column.
    pub(crate) fn show_in(self, ui: &mut Ui, w: f32) -> Rect {
        let at = ui.cursor().min;
        let (drawn, lines) = self.paint_lines(ui, at, w);
        for line in lines {
            body_row(ui, line.min, line.max);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w.min(ui.available_width()), drawn.height()), Sense::hover());
        rect
    }

    /// Drawn from `at`, its top left, wrapped at `w`, every run of a line
    /// on one baseline ([`shared_baseline`]) — a figure in the monospace
    /// on its words' — the lead's too. Returns where.
    pub(crate) fn paint(self, ui: &Ui, at: Pos2, w: f32) -> Rect {
        self.paint_lines(ui, at, w).0
    }

    /// Where its first line stands its baseline under its top, as
    /// [`Para::paint`] lays it out: the deepest ascent among its runs and
    /// its lead's mark, on the pixel egui rounds it to, whichever of them
    /// that line holds. What stands beside the line — words centred on its
    /// row ([`mid_on`]), a scan's share, an LED leading it — stands on
    /// this. A paragraph of no words has none, and stands it at its top.
    pub(crate) fn baseline(&self, ui: &Ui) -> f32 {
        let Some((_, font, _)) = self.parts.first() else { return 0.0 };
        let (job, _) = self.job(ui, font.size * self.line);
        first_baseline(&ui.painter().layout_job(job)).unwrap_or(0.0)
    }

    /// The face its lead's mark is set in: a warning's own, else the first
    /// run's. None for no runs at all.
    fn lead_font(&self) -> Option<&FontId> {
        match &self.lead {
            Some(Leading::Warning(font) | Leading::Listed(font)) => Some(font),
            _ => self.parts.first().map(|(_, font, _)| font),
        }
    }

    /// Its words as one job, lines `line_h` apart, every run of a line on
    /// one baseline ([`shared_baseline`]), and the line height the lead's
    /// mark takes in its face ([`Para::lead_font`]). Its first line is a
    /// whole line tall, as the lead's is, so it stands on the deepest
    /// ascent among the runs even where the run that has it wraps to the
    /// next line.
    fn job(&self, ui: &Ui, line_h: f32) -> (LayoutJob, f32) {
        let parts: Vec<&Run> = self.parts.iter().filter(|(s, ..)| !s.is_empty()).collect();
        let mut fonts: Vec<&FontId> = parts.iter().map(|(_, font, _)| font).collect();
        fonts.extend(self.lead_font());
        let mut heights = shared_baseline(ui, &fonts, Some(line_h));
        let lead_h = heights.pop().unwrap_or(line_h);
        let mut job = LayoutJob::default();
        for ((s, font, color), h) in parts.into_iter().zip(heights) {
            job.append(s, 0.0, TextFormat { font_id: font.clone(), color: *color, line_height: Some(h), ..Default::default() });
        }
        job.first_row_min_height = line_h;
        (job, lead_h)
    }

    /// [`Para::paint`], and where each of its lines stands, top to foot.
    fn paint_lines(self, ui: &Ui, at: Pos2, w: f32) -> (Rect, Vec<Rangef>) {
        let Some((_, font, color)) = self.parts.first().cloned() else { return (Rect::from_min_size(at, Vec2::ZERO), Vec::new()) };
        let line_h = font.size * self.line;
        let (mut job, lead_h) = self.job(ui, line_h);
        let indent = match &self.lead {
            Some(lead) => {
                let (mark, face) = match lead {
                    Leading::Mark(mark) => (mark.as_str(), &font),
                    Leading::Warning(face) | Leading::Listed(face) => (WARN.trim_end(), face),
                };
                let format = TextFormat { font_id: face.clone(), color, line_height: Some(lead_h), ..Default::default() };
                let mut job = LayoutJob::single_section(mark.to_string(), format);
                // A whole line tall, so the mark stands on the words' baseline.
                job.first_row_min_height = line_h;
                let galley = ui.painter().layout_job(job);
                let (x, indent) = match lead {
                    Leading::Mark(_) => (0.0, galley.size().x + 8.0),
                    Leading::Warning(face) => (0.0, width_of(ui, WARN, face.clone())),
                    Leading::Listed(face) => {
                        let column = width_of(ui, LIST_MARK, face.clone());
                        ((column - galley.size().x) / 2.0, column + 8.0)
                    }
                };
                if at.y + galley.size().y <= self.floor {
                    ui.painter().galley(at + vec2(x, 0.0), galley, color);
                }
                indent
            }
            None => 0.0,
        };
        job.wrap = TextWrapping { max_width: (w - indent).max(1.0), max_rows: self.rows, break_anywhere: self.anywhere, overflow_character: Some('…') };
        let galley = ui.painter().layout_job(job);
        let origin = at + vec2(indent, 0.0);
        let rect = Rect::from_min_size(at, vec2(w, galley.size().y));
        let lines = galley.rows.iter().map(|row| Rangef::new(origin.y + row.rect().min.y, origin.y + row.rect().max.y)).collect();
        // The lines that end at or above the floor, whole.
        let fits = galley.rows.iter().map(|row| origin.y + row.rect().max.y).filter(|foot| *foot <= self.floor + 0.01).fold(origin.y, f32::max);
        if fits >= rect.max.y - 0.01 {
            ui.painter().galley(origin, galley, color);
        } else if fits > origin.y {
            ui.painter().with_clip_rect(rect.with_max_y(fits).intersect(ui.clip_rect())).galley(origin, galley, color);
        }
        (rect, lines)
    }
}

/// One gold sentence for a state with nothing else to show.
pub(crate) fn sentence(ui: &mut Ui, head: &str, tail: &str, pal: &Pal) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let head_rect = text(ui, rect.left_center(), head, strong(15.0), pal.gold, w, Align2::LEFT_CENTER);
    text(ui, pos2(head_rect.max.x, rect.center().y), tail, body(15.0), pal.gold, rect.max.x - head_rect.max.x, Align2::LEFT_CENTER);
}

/// A room's foot, one line across `rect`: what it is busy with in the
/// accent wins, else its note — an error in gold behind its mark
/// ([`warned`]), any other note dim — cut with an ellipsis where it runs
/// long, its figures ([`figured`]: a version, a count, a time) in the
/// monospace a point under its words, as the canvases set a figure in a
/// note. A busy line with no words (the folder list asked for as one types)
/// hides no note. Nothing at all draws nothing.
pub(crate) fn note_line(ui: &Ui, rect: Rect, busy: Option<&str>, note: Option<&(String, bool)>, pal: &Pal) {
    note_line_naming(ui, rect, busy, note, &[], pal);
}

/// A [`note_line`] whose figures take in `also` too: the names no rule can
/// tell from a word (the MP3 tab's ports).
pub(crate) fn note_line_naming(ui: &Ui, rect: Rect, busy: Option<&str>, note: Option<&(String, bool)>, also: &[&str], pal: &Pal) {
    let (words, color) = match (busy.filter(|busy| !busy.is_empty()), note) {
        (Some(busy), _) => (Cow::Borrowed(busy), pal.accent),
        (None, Some((note, true))) => (Cow::Owned(warned(note)), pal.gold),
        (None, Some((note, false))) => (Cow::Borrowed(note.as_str()), pal.dim),
        (None, None) => return,
    };
    note_in_naming(ui, rect, &words, also, color);
}

/// A note's one line from `rect`'s left, standing on `baseline`, in
/// `color`: its words at 13 points, its figures in the monospace a point
/// under them, cut with an ellipsis at `rect`'s width, as [`note_line`]
/// sets a page's note: the transport bar's note slot, whose tones are the
/// GUI's own, on the baseline of the volume's readout beside it, as the
/// cells' row stands both (centred on its 16-point row instead, its 13
/// points stood a point under the readout and its tails ran out through
/// the window's foot).
pub(crate) fn note_in(ui: &Ui, rect: Rect, baseline: f32, words: &str, color: Color32) {
    runs_on(ui, rect.min.x, baseline, &figured(words, &[], body(13.0), mono(12.0), color), rect.width(), Align::Min);
}

/// A page's note's one line centred on `rect`'s middle, as [`note_in`] sets
/// its words and figures, with the names in `also` set as figures too.
fn note_in_naming(ui: &Ui, rect: Rect, words: &str, also: &[&str], color: Color32) {
    runs(ui, rect.left_center(), &figured(words, also, body(13.0), mono(12.0), color), rect.width(), Align2::LEFT_CENTER);
}

/// A room's foot as [`note_line`] draws it and, with nothing busy and no
/// note, `story` (what the cursor's row is, in the room's words) in one
/// run, cut with an ellipsis where it runs long.
pub(crate) fn foot_line(ui: &Ui, rect: Rect, busy: Option<&str>, note: Option<&(String, bool)>, story: &[Run], pal: &Pal) {
    if busy.is_some_and(|busy| !busy.is_empty()) || note.is_some() {
        note_line(ui, rect, busy, note, pal);
    } else if !story.is_empty() {
        runs(ui, rect.left_center(), story, rect.width(), Align2::LEFT_CENTER);
    }
}

/// Where a state line's words start: the LED's 6 points and the 10 after.
pub(crate) const STATE_INDENT: f32 = 16.0;

/// A room's state line across `row`: the LED lit `lamp` at its left, then
/// `parts` in one run 16 points in, cut with an ellipsis, and `right` (the
/// reload's [`cadence`]; none for nothing) at the row's end, only where the
/// whole line fits beside it. Every room's state line is this one, so the
/// words stand in one place whichever room is shown. Returns where the
/// words were drawn.
pub(crate) fn state_line(ui: &Ui, row: Rect, lamp: Color32, parts: &[Run], right: &[Run]) -> Rect {
    let mid = row.center().y;
    let lead = parts.first().map_or_else(|| body(14.0), |(_, font, _)| font.clone());
    led(ui, pos2(row.min.x + 3.0, led_mid(ui, mid, &lead, false)), lamp);
    let x = row.min.x + STATE_INDENT;
    let mut end = row.max.x;
    if !right.is_empty() {
        let right_w = runs_width(ui, right);
        if x + runs_width(ui, parts) + 16.0 + right_w <= row.max.x {
            runs(ui, pos2(row.max.x, mid), right, right_w + 1.0, Align2::RIGHT_CENTER);
            end = row.max.x - right_w - 16.0;
        }
    }
    runs(ui, pos2(x, mid), parts, (end - x).max(1.0), Align2::LEFT_CENTER)
}

/// A warning's "!" by itself, typed in `font` and `ink`, centred on `x` and
/// standing on `baseline`: where a mark has a column of its own beside the
/// words, as a [`verdict`]'s has.
pub(crate) fn bang(ui: &Ui, x: f32, baseline: f32, font: &FontId, ink: Color32) {
    let galley = ui.painter().layout_no_wrap(WARN.trim_end().to_string(), font.clone(), ink);
    let at = pos2(x - galley.size().x / 2.0, baseline - first_baseline(&galley).unwrap_or(0.0));
    ui.painter().galley(at, galley, ink);
}

/// The server's word on what a form was given (a path checked, a client
/// probed) or the form's own refusal, from `at`, its top left, `w` wide:
/// behind its `mark` — the cells' "✓" as the canvas's check (`true`), or
/// a warning's "!" ([`bang`], `false`), 6 points in, in `tone` — the words
/// wrapped beside it in up to two lines of 13.5-point `tone`, `figures` in
/// them (a version, a number) in the monospace. With no mark the words
/// start at `at`. Each of its lines is a row of a [`Dialog`]'s body, as a
/// paragraph's is ([`Para::show`]). Returns where it was drawn.
pub(crate) fn verdict(ui: &Ui, at: Pos2, w: f32, words: &str, figures: &[&str], tone: Color32, mark: Option<bool>) -> Rect {
    // The canvas's 12-point mark and the 8 points after it.
    let indent = if mark.is_some() { 20.0 } else { 0.0 };
    let parts = with_figures(words, figures, body(13.5), mono(12.5), tone);
    let para = Para::runs(&parts).rows(2);
    let baseline = at.y + para.baseline(ui);
    let (drawn, lines) = para.paint_lines(ui, at + vec2(indent, 0.0), w - indent);
    for line in lines {
        body_row(ui, line.min, line.max);
    }
    match mark {
        Some(true) => {
            // On the middle of the first line's small letters, over the
            // baseline its words and figures share (the words' ascent, the
            // taller).
            let face = metrics(ui, &body(13.5));
            check(ui, pos2(at.x + 6.0, at.y + face.ascent - face.small / 2.0), tone);
        }
        Some(false) if !words.is_empty() => bang(ui, at.x + 6.0, baseline, &body(13.5), tone),
        _ => {}
    }
    drawn.union(Rect::from_min_size(at, vec2(indent, 1.0)))
}

/// A room's reload cadence ("polls every 2 s"), for the right of its
/// [`state_line`]: dim, its words in the UI face and its figure — its
/// first number, its digits alone — in the monospace, as the canvas's
/// Backups board sets it; the space before the unit stays the words', so
/// it is no wider than theirs.
pub(crate) fn cadence(s: &str, pal: &Pal) -> Vec<Run> {
    with_figures(s, &[figure_in(s)], body(13.0), mono(12.0), pal.dim)
}

/// The first number in `s`: its digits and the points, commas and colons
/// between them, nothing after its last digit. Empty for none.
fn figure_in(s: &str) -> &str {
    let Some(from) = s.find(|c: char| c.is_ascii_digit()) else { return "" };
    let run = s[from..].find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ':'))).map_or(&s[from..], |end| &s[from..from + end]);
    run.trim_end_matches(['.', ',', ':'])
}

// ── The room ──────────────────────────────────────────────────────────────

/// The note line along a room's foot, and the canvas's gap between a
/// room's blocks.
pub(crate) const NOTE_H: f32 = 18.0;
pub(crate) const ROOM_GAP: f32 = 18.0;
/// The canvas's margins round a room in its area: the top, the sides and
/// the foot.
const ROOM_TOP: f32 = 20.0;
const ROOM_SIDE: f32 = 24.0;
const ROOM_FOOT: f32 = 14.0;

/// A room's two parts in `full`, its area, inside the canvas's margins: its
/// body, then the note line along its foot a [`ROOM_GAP`] under it. Every
/// room lays itself out the same way, so a room switched to keeps its
/// blocks where the last one had them.
pub(crate) fn room_rects(full: Rect) -> (Rect, Rect) {
    let column = Rect::from_min_max(full.min + vec2(ROOM_SIDE, ROOM_TOP), (full.max - vec2(ROOM_SIDE, ROOM_FOOT)).max(full.min));
    let note = Rect::from_min_max(pos2(column.min.x, (column.max.y - NOTE_H).max(column.min.y)), column.max);
    let body = Rect::from_min_max(column.min, pos2(column.max.x, (note.min.y - ROOM_GAP).max(column.min.y)));
    (body, note)
}

// ── Shapes ────────────────────────────────────────────────────────────────

/// A panel of the desk: the lifted ground and its hairline.
pub(crate) fn panel(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_filled(rect, square(), pal.panel);
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge), StrokeKind::Inside);
}

/// The keyboard's ring: an inset accent hairline round `rect`, as the
/// canvas marks the cursor's row and a focused control.
pub(crate) fn ring(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
}

/// The desk's LED, centred on `at`: a 6-point square, its corners softened
/// by one, lit in `color`.
pub(crate) fn led(ui: &Ui, at: Pos2, color: Color32) {
    ui.painter().rect_filled(Rect::from_center_size(at, vec2(6.0, 6.0)), CornerRadius::same(1), color);
}

/// Where an [`led`] leading words in `font` set centred on `mid` stands
/// to centre on them: on the middle of their small letters, or of their
/// capitals for words set in capitals, over the baseline [`text`] stands
/// them on — not on the middle of their line, which their ascent's room
/// for accents puts above the ink.
pub(crate) fn led_mid(ui: &Ui, mid: f32, font: &FontId, capitals: bool) -> f32 {
    let own = metrics(ui, font);
    let ink = if capitals { own.capital } else { own.small };
    mid + centred_baseline(ui, font.size) - ink / 2.0
}

/// Where a line in `font` set centred on its middle ([`text`],
/// [`small_caps`]) has that middle to stand in `row`: its capitals centred
/// on the row's middle, or higher where the feet of its letters would run
/// out under the row ([`feet`]), where the next row's fill, or the edge of
/// what is painted, would cut them off. For a line on a row no taller than
/// itself, the cells' 16 points: on the row's own middle it stands about a
/// point low in Segoe UI ([`led_mid`] says why), and in the Mac's face at
/// 125 % a Polish line's feet ran a pixel under the row even with its
/// capitals centred. Its baseline stands on a whole pixel, the one over it
/// where it falls between two, so egui, which rounds a text's place to the
/// nearest, sets it no lower.
pub(crate) fn caps_mid(ui: &Ui, row: Rangef, font: &FontId) -> f32 {
    let ppp = ui.pixels_per_point().max(f32::MIN_POSITIVE);
    // A thousandth of a pixel is arithmetic's.
    let pixel = |y: f32| (y * ppp + 0.001).floor() / ppp;
    let centred = pixel(row.center() + metrics(ui, font).capital / 2.0);
    let lowest = pixel(row.max - feet(ui, font));
    centred.min(lowest) - centred_baseline(ui, font.size)
}

/// How far under its baseline a line in `font` paints, as egui paints it
/// (each letter's whole pixels): the deepest of the letters that hang
/// lowest in the languages the GUI speaks and in common titles, a "g", a
/// "y", a bracket, an ogonek, a cedilla. None under it, nothing.
pub(crate) fn feet(ui: &Ui, font: &FontId) -> f32 {
    let galley = ui.painter().layout_no_wrap("gjpqyQ()[]\u{e7}\u{105}\u{119}".to_string(), font.clone(), Color32::WHITE);
    let Some(glyphs) = galley.rows.first().map(|row| &row.row.glyphs) else { return 0.0 };
    let Some(line) = glyphs.first().map(|g| g.pos.y) else { return 0.0 };
    glyphs.iter().map(|g| g.pos.y + g.uv_rect.offset.y + g.uv_rect.size.y - line).fold(0.0, f32::max)
}

/// `words`, a tag's, as one line: without its line breaks and other control
/// characters, as the cells draw it, and without the selectors after a
/// symbol that ask for its picture (U+FE0F, in "❤️"). egui ends a line at a
/// break and says with an ellipsis that there is more, draws a tab as four
/// spaces, and most of the others as boxes.
pub(crate) fn one_line(words: &str) -> Cow<'_, str> {
    let dropped = |c: char| c.is_control() || matches!(c, '\u{fe00}'..='\u{fe0f}');
    if words.contains(dropped) { words.chars().filter(|c| !dropped(*c)).collect() } else { Cow::Borrowed(words) }
}

/// A chevron, two strokes, centred on `at`, pointing down (or up).
pub(crate) fn chevron(ui: &Ui, at: Pos2, color: Color32, up: bool) {
    let (dx, dy) = (4.0, if up { -2.5 } else { 2.5 });
    let stroke = Stroke::new(1.5, color);
    ui.painter().line_segment([at + vec2(-dx, -dy), at + vec2(0.0, dy)], stroke);
    ui.painter().line_segment([at + vec2(0.0, dy), at + vec2(dx, -dy)], stroke);
}

/// A small solid triangle at `at`, pointing down (a fall) or up (a rise).
pub(crate) fn arrow(ui: &Ui, at: Pos2, color: Color32, down: bool) {
    let (w, h) = (4.0, 3.5);
    let points = if down {
        vec![at + vec2(-w, -h), at + vec2(w, -h), at + vec2(0.0, h)]
    } else {
        vec![at + vec2(-w, h), at + vec2(w, h), at + vec2(0.0, -h)]
    };
    ui.painter().add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// The canvas's check in its 10-point box, centred on `at`.
pub(crate) fn check(ui: &Ui, at: Pos2, color: Color32) {
    // M1.5 5.2 l2.4 2.4 L8.6 2.6.
    let o = at - vec2(5.0, 5.0);
    let points = vec![o + vec2(1.5, 5.2), o + vec2(3.9, 7.6), o + vec2(8.6, 2.6)];
    ui.painter().add(Shape::line(points, Stroke::new(1.7, color)));
}

/// The canvas's cross in its 12-point box, centred on `at`: the cells' "✗"
/// as a mark beside words (a failed write's tab), the same whatever face
/// is in use.
pub(crate) fn cross(ui: &Ui, at: Pos2, color: Color32) {
    draw_icon(ui, at, Icon::Close, color);
}

/// A small solid triangle pointing right, centred on `at`: the cells' "▸"
/// before a folder in a list, and before the keyboard's pick.
pub(crate) fn pointer(ui: &Ui, at: Pos2, color: Color32) {
    let points = vec![at + vec2(-2.5, -4.0), at + vec2(3.5, 0.0), at + vec2(-2.5, 4.0)];
    ui.painter().add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// The step between a crumb's places, its 7 by 8 box centred on `at`: a
/// solid triangle 3.5 by 6 pointing right (`M1.5 1l3.5 3-3.5 3z`, the
/// Library canvas's), smaller than [`pointer`]'s.
pub(crate) fn small_pointer(ui: &Ui, at: Pos2, color: Color32) {
    let o = at - vec2(3.5, 4.0);
    let points = vec![o + vec2(1.5, 1.0), o + vec2(5.0, 4.0), o + vec2(1.5, 7.0)];
    ui.painter().add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// The canvas's small icons, drawn in 12 points with 1.6-point strokes or
/// in filled dots; the Library's own in their boards' boxes, some of 10
/// points, and their strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    /// A window's close: the cross.
    Close,
    /// A row's remove: the cross, red under the pointer.
    Remove,
    /// A copy: two sheets, one over the other.
    Copy,
    /// A download: an arrow down onto a line.
    Download,
    /// An add: the plus, the top bar's [+].
    Add,
    /// A row's further actions, its sheet: three dots in a line, the cells'
    /// "[⋯]".
    More,
    /// A row's grip, to drag it by: six dots, two by three, the cells' "≡".
    Grip,
    /// Back: a chevron pointing left in a 10-point box, stroked 1.5.
    Back,
    /// Forward, a pager's next page: back's mirror.
    Forward,
    /// Play now, and line two's play: a solid triangle in a 10-point box,
    /// not the transport's play mark.
    Play,
    /// Add next: a double chevron pointing right, stroked 1.5.
    AddNext,
    /// Queue all: a plus in a 10-point box, stroked 1.5; `Add` is the
    /// 12-point one.
    AddAll,
    /// A folder's outline, stroked 1.3.
    Folder,
    /// A filter's magnifier: a ring and its handle, stroked 1.4. The admin
    /// rooms' search box draws a 14-point one of its own ([`field_box`]).
    Glass,
}

/// A ring round `at`, half its `stroke` either side of `radius` as the canvas
/// draws one. egui strokes a circle outside the radius it is given.
pub(crate) fn circle_ring(painter: &egui::Painter, at: Pos2, radius: f32, stroke: Stroke) {
    painter.circle_stroke(at, radius - stroke.width / 2.0, stroke);
}

/// `icon` in `color`, centred on `at`.
fn draw_icon(ui: &Ui, at: Pos2, icon: Icon, color: Color32) {
    // The canvas's 12-point boxes, their paths verbatim; the Library's
    // 10-point ones (`q`) about the same middle.
    let o = at - vec2(6.0, 6.0);
    let p = |x: f32, y: f32| o + vec2(x, y);
    let q = |x: f32, y: f32| at + vec2(x - 5.0, y - 5.0);
    let stroke = Stroke::new(1.6, color);
    let painter = ui.painter();
    match icon {
        Icon::Close | Icon::Remove => {
            painter.line_segment([p(2.5, 2.5), p(9.5, 9.5)], stroke);
            painter.line_segment([p(9.5, 2.5), p(2.5, 9.5)], stroke);
        }
        // The canvas draws the tools' two in a finer stroke.
        Icon::Copy => {
            let thin = Stroke::new(1.3, color);
            painter.rect_stroke(Rect::from_min_max(p(3.5, 3.5), p(10.5, 10.5)), 0.0, thin, StrokeKind::Middle);
            painter.add(Shape::line(vec![p(1.5, 8.0), p(1.5, 1.5), p(8.0, 1.5)], thin));
        }
        Icon::Download => {
            let thin = Stroke::new(1.3, color);
            painter.line_segment([p(6.0, 1.5), p(6.0, 8.0)], thin);
            painter.add(Shape::line(vec![p(3.2, 5.4), p(6.0, 8.2), p(8.8, 5.4)], thin));
            painter.line_segment([p(1.5, 10.5), p(10.5, 10.5)], thin);
        }
        // M6 1.5v9M1.5 6h9.
        Icon::Add => {
            painter.line_segment([p(6.0, 1.5), p(6.0, 10.5)], stroke);
            painter.line_segment([p(1.5, 6.0), p(10.5, 6.0)], stroke);
        }
        // Circles of 1.2 at 2.5, 6 and 9.5 across.
        Icon::More => {
            for x in [2.5, 6.0, 9.5] {
                painter.circle_filled(p(x, 6.0), 1.2, color);
            }
        }
        // Circles of 1.1 at 3 and 7 across a box 10 points wide, 2.5, 6 and
        // 9.5 down it.
        Icon::Grip => {
            for y in [2.5, 6.0, 9.5] {
                for x in [3.0, 7.0] {
                    painter.circle_filled(p(x + 1.0, y), 1.1, color);
                }
            }
        }
        // M6.5 1.5L3 5l3.5 3.5, in 10.
        Icon::Back => {
            painter.add(Shape::line(vec![q(6.5, 1.5), q(3.0, 5.0), q(6.5, 8.5)], Stroke::new(1.5, color)));
        }
        // M3.5 1.5L7 5 3.5 8.5, in 10.
        Icon::Forward => {
            painter.add(Shape::line(vec![q(3.5, 1.5), q(7.0, 5.0), q(3.5, 8.5)], Stroke::new(1.5, color)));
        }
        // M2.5 1.5l6 3.5-6 3.5z, in 10.
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![q(2.5, 1.5), q(8.5, 5.0), q(2.5, 8.5)], color, Stroke::NONE));
        }
        // M2.5 2.5L6 6l-3.5 3.5M6.5 2.5L10 6l-3.5 3.5.
        Icon::AddNext => {
            let stroke = Stroke::new(1.5, color);
            painter.add(Shape::line(vec![p(2.5, 2.5), p(6.0, 6.0), p(2.5, 9.5)], stroke));
            painter.add(Shape::line(vec![p(6.5, 2.5), p(10.0, 6.0), p(6.5, 9.5)], stroke));
        }
        // M5 1v8M1 5h8, in 10.
        Icon::AddAll => {
            let stroke = Stroke::new(1.5, color);
            painter.line_segment([q(5.0, 1.0), q(5.0, 9.0)], stroke);
            painter.line_segment([q(1.0, 5.0), q(9.0, 5.0)], stroke);
        }
        // M1.5 3h3.4l1.2 1.4h4.4v5.6h-9z.
        Icon::Folder => {
            let points = vec![p(1.5, 3.0), p(4.9, 3.0), p(6.1, 4.4), p(10.5, 4.4), p(10.5, 10.0), p(1.5, 10.0)];
            painter.add(Shape::closed_line(points, Stroke::new(1.3, color)));
        }
        // A ring of 3.5 at 5,5 and M7.7 7.7l3 3.
        Icon::Glass => {
            let stroke = Stroke::new(1.4, color);
            circle_ring(painter, p(5.0, 5.0), 3.5, stroke);
            painter.line_segment([p(7.7, 7.7), p(10.7, 10.7)], stroke);
        }
    }
}

/// The marks that say how a copy stands, the Rows board's (Rows.dc.html, R4):
/// what the cells say with "✓", "↓", "◷", "!" and "×", drawn, so that no
/// face's want of a symbol shows a box. Which copy wears which, and in what
/// ink, is its face's to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyShape {
    /// It is there.
    Check,
    /// It is coming over: an arrow down.
    Down,
    /// It waits its turn: a clock.
    Clock,
    /// It went wrong: an exclamation mark.
    Bang,
    /// It was called off.
    Cross,
}

/// The copy's mark `shape` in `ink`, in a box of 12 points centred on `at`,
/// its strokes heavier than an [`Icon`]'s: it stands where the cells draw
/// theirs bold.
pub(crate) fn copy_mark(ui: &Ui, at: Pos2, shape: CopyShape, ink: Color32) {
    let o = at - vec2(6.0, 6.0);
    let p = |x: f32, y: f32| o + vec2(x, y);
    let painter = ui.painter();
    match shape {
        // M2.2 6.3l2.6 2.6L9.8 3.6.
        CopyShape::Check => {
            painter.add(Shape::line(vec![p(2.2, 6.3), p(4.8, 8.9), p(9.8, 3.6)], Stroke::new(1.8, ink)));
        }
        // M6 1.5v8M2.5 6.2L6 9.7l3.5-3.5. The shaft is a path too: egui moves
        // a line of its own onto whole pixels, off the middle of its head.
        CopyShape::Down => {
            let stroke = Stroke::new(1.7, ink);
            painter.add(Shape::line(vec![p(6.0, 1.5), p(6.0, 9.5)], stroke));
            painter.add(Shape::line(vec![p(2.5, 6.2), p(6.0, 9.7), p(9.5, 6.2)], stroke));
        }
        // A ring of 4.6 at 6,6 and M6 3.4V6h2.4.
        CopyShape::Clock => {
            let stroke = Stroke::new(1.5, ink);
            circle_ring(painter, p(6.0, 6.0), 4.6, stroke);
            painter.add(Shape::line(vec![p(6.0, 3.4), p(6.0, 6.0), p(8.4, 6.0)], stroke));
        }
        // M6 1.8v5.6, 1.9 wide, and a dot of 1.1. The bar is filled, to stand
        // on whole pixels; at 100 % egui strokes so thin a box all the same,
        // its soft end a pixel on, and the dot at 10, the canvas's 9.8, is
        // what leaves a dark row between the two.
        CopyShape::Bang => {
            painter.rect_filled(Rect::from_min_max(p(5.05, 1.8), p(6.95, 7.4)), CornerRadius::ZERO, ink);
            painter.circle_filled(p(6.0, 10.0), 1.1, ink);
        }
        // M3.4 3.4l5.2 5.2M8.6 3.4l-5.2 5.2.
        CopyShape::Cross => {
            painter.line_segment([p(3.4, 3.4), p(8.6, 8.6)], Stroke::new(1.7, ink));
            painter.line_segment([p(8.6, 3.4), p(3.4, 8.6)], Stroke::new(1.7, ink));
        }
    }
}

// ── Meters ────────────────────────────────────────────────────────────────

/// An LED meter standing on `base`, centred on `cx`: `lit` segments of
/// `color` from the bottom, each [`LED`] tall with a [`LED_GAP`] above it.
pub(crate) fn led_column(ui: &Ui, cx: f32, base: f32, width: f32, lit: usize, color: Color32) {
    for k in 0..lit {
        let bottom = base - k as f32 * (LED + LED_GAP);
        let seg = Rect::from_min_max(pos2(cx - width / 2.0, bottom - LED), pos2(cx + width / 2.0, bottom));
        ui.painter().rect_filled(seg, 0.0, color);
    }
}

/// How many segments a horizontal LED meter `width` points long holds:
/// each [`LED`] less a point wide, [`LED_GAP`] less a point apart.
fn led_count(width: f32) -> usize {
    let step = LED + LED_GAP - 1.0;
    ((width + LED_GAP - 1.0) / step).floor().max(1.0) as usize
}

/// A horizontal LED meter across `track`: `share` of its segments lit.
pub(crate) fn led_row(ui: &Ui, track: Rect, share: f32, lit_color: Color32, unlit: Color32) {
    let step = LED + LED_GAP - 1.0;
    let count = led_count(track.width());
    let lit = if share > 0.0 { ((share * count as f32).round() as usize).clamp(1, count) } else { 0 };
    for k in 0..count {
        let x = track.min.x + k as f32 * step;
        let seg = Rect::from_min_size(pos2(x, track.min.y), vec2(LED - 1.0, track.height()));
        ui.painter().rect_filled(seg, 0.0, if k < lit { lit_color } else { unlit });
    }
}

/// How many of a meter's `n` segments `done` of `total` lights: whole
/// segments only, rounded down — 41 of 100 lights four of ten, 99 of 100
/// nine — so the last one lights only when the work is done. Nothing to do
/// lights none.
pub(crate) fn meter_lit(done: u64, total: u64, n: usize) -> usize {
    if total == 0 {
        return 0;
    }
    (u128::from(done.min(total)) * n as u128 / u128::from(total)) as usize
}

/// A progress meter in a row, its left edge's middle at `at`: `n`
/// segments `seg` points each and `gap` apart, the first `lit` in `color`
/// and the rest unlit, each segment a stack of 2-point lines a point apart
/// from its foot up, as the desk's LEDs are lit (the canvas's Backups run
/// and Torrents progress). [`meter_lit`] says how many. Returns where it
/// was drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn meter(ui: &Ui, at: Pos2, n: usize, lit: usize, seg: Vec2, gap: f32, color: Color32, pal: &Pal) -> Rect {
    let w = n as f32 * seg.x + n.saturating_sub(1) as f32 * gap;
    let rect = Rect::from_min_size(pos2(at.x, at.y - seg.y / 2.0), vec2(w, seg.y));
    for k in 0..n {
        let x = rect.min.x + k as f32 * (seg.x + gap);
        let color = if k < lit { color } else { pal.unlit };
        let mut foot = rect.max.y;
        while foot - 2.0 >= rect.min.y - 0.01 {
            ui.painter().rect_filled(Rect::from_min_max(pos2(x, foot - 2.0), pos2(x + seg.x, foot)), 0.0, color);
            foot -= 3.0;
        }
    }
    rect
}

/// A room on but with no one found yet (searching, connecting), as an
/// 18-point row of the layout: ten [`meter`] segments 5 by 10 points, 2
/// apart, none lit — never a share of anything — and `words` in the accent
/// 10 points after them.
pub(crate) fn searching(ui: &mut Ui, words: &str, pal: &Pal) {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    searching_at(ui, row.left_center(), words, w, pal);
}

/// The searching shape's segments and the room after them.
const SEARCHING_LEAD: f32 = 10.0 * 5.0 + 9.0 * 2.0 + 10.0;

/// [`searching`] on a line of a page's own, its left middle at `at`, no
/// wider than `max_w` (the MP3 tab's scans that wait on an answer: the
/// port watch starting, GitHub asked, a fit asked). Returns where it was
/// drawn.
pub(crate) fn searching_at(ui: &Ui, at: Pos2, words: &str, max_w: f32, pal: &Pal) -> Rect {
    let bar = meter(ui, at, 10, 0, vec2(5.0, 10.0), 2.0, pal.accent, pal);
    let x = bar.max.x + 10.0;
    let room = (at.x + max_w - x).max(1.0);
    bar.union(text(ui, pos2(x, at.y), words, body(13.0), pal.accent, room, Align2::LEFT_CENTER))
}

/// How wide [`searching_at`] draws `words` whole.
pub(crate) fn searching_width(ui: &Ui, words: &str) -> f32 {
    SEARCHING_LEAD + width_of(ui, words, body(13.0))
}

// ── Controls ──────────────────────────────────────────────────────────────

/// How [`segmented`] draws: the chosen segment lit amber, or only marked
/// by an amber rule along its foot.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Seg {
    Lit,
    Marked,
}

pub(crate) const SEG_H: f32 = 30.0;
const SEG_SIZE: f32 = 12.5;

/// How wide [`segmented`] draws `labels`.
pub(crate) fn segmented_width(ui: &Ui, labels: &[String]) -> f32 {
    labels.iter().map(|l| caps_width(ui, l, SEG_SIZE) + 30.0).sum::<f32>() + 2.0
}

/// A row of square buttons joined by hairlines at `left`, centred on
/// `mid_y`: one per label in spaced capitals, `chosen` lit (or marked).
/// Returns the control's rect and the segment clicked, if any.
#[allow(clippy::too_many_arguments)]
pub(crate) fn segmented(
    ui: &Ui,
    id: Id,
    left: f32,
    mid_y: f32,
    labels: &[String],
    chosen: usize,
    kind: Seg,
    pal: &Pal,
) -> (Rect, Option<usize>) {
    let total = segmented_width(ui, labels);
    let outer = Rect::from_min_size(pos2(left, mid_y - SEG_H / 2.0), vec2(total, SEG_H));
    ui.painter().rect_filled(outer, square(), pal.panel);
    let mut x = outer.min.x + 1.0;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let w = caps_width(ui, label, SEG_SIZE) + 30.0;
        let seg = Rect::from_min_size(pos2(x, outer.min.y + 1.0), vec2(w, SEG_H - 2.0));
        let response = ui.interact(seg, id.with(i), Sense::click());
        let on = i == chosen;
        let color = match (on, kind) {
            (true, Seg::Lit) => {
                ui.painter().rect_filled(seg, CornerRadius::same(2), pal.accent);
                pal.on_accent
            }
            (true, Seg::Marked) => {
                ui.painter().rect_filled(seg, CornerRadius::same(2), pal.raised);
                let rule = Rect::from_min_max(pos2(seg.min.x, seg.max.y - 2.0), seg.max);
                ui.painter().rect_filled(rule, 0.0, pal.accent);
                pal.accent
            }
            (false, _) if response.hovered() => {
                ui.painter().rect_filled(seg, CornerRadius::same(2), pal.raised);
                pal.text
            }
            (false, _) => pal.dim,
        };
        if i > 0 {
            ui.painter().line_segment([pos2(x, outer.min.y + 1.0), pos2(x, outer.max.y - 1.0)], Stroke::new(1.0, pal.edge_strong));
        }
        caps(ui, seg.center(), label, SEG_SIZE, color, w, Align2::CENTER_CENTER);
        if response.clicked() && !on {
            clicked = Some(i);
        }
        x += w;
    }
    ui.painter().rect_stroke(outer, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
    (outer, clicked)
}

/// A square button at `rect` in spaced capitals: lit amber when
/// `primary`, an outline in `tone` otherwise.
pub(crate) fn button(ui: &Ui, id: Id, rect: Rect, label: &str, primary: bool, tone: Color32, pal: &Pal) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let hovered = response.hovered();
    let color = if primary {
        ui.painter().rect_filled(rect, square(), if hovered { pal.accent_hot } else { pal.accent });
        pal.on_accent
    } else {
        if hovered {
            ui.painter().rect_filled(rect, square(), tone.gamma_multiply(0.14));
        }
        ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, tone), StrokeKind::Inside);
        tone
    };
    caps(ui, rect.center(), label, 12.5, color, rect.width(), Align2::CENTER_CENTER);
    response
}

/// A form's button height, and its capitals' size.
pub(crate) const FORM_BUTTON_H: f32 = 34.0;
const FORM_BUTTON_SIZE: f32 = 11.5;

/// How wide [`form_button`] wants to be for `label`.
pub(crate) fn form_button_width(ui: &Ui, label: &str) -> f32 {
    caps_width(ui, bare(label), FORM_BUTTON_SIZE) + 36.0
}

/// A form's button at `rect` (the canvas's): the one act lit amber when
/// `primary`, else a hairline in the strong edge with dim capitals that
/// brighten under the pointer. `label` is drawn [`bare`] of the cells'
/// arrows, as no board draws one on a button.
pub(crate) fn form_button(ui: &Ui, id: Id, rect: Rect, label: &str, primary: bool, pal: &Pal) -> Response {
    let response = hand(ui.interact(rect, id, Sense::click()));
    form_button_look(ui, rect, label, primary, response.hovered(), pal);
    response
}

/// A [`form_button`]'s look at `rect`, paint only, the pointer's while
/// `hot`: for a face that takes its presses another way ([`Gate`]).
pub(crate) fn form_button_look(ui: &Ui, rect: Rect, label: &str, primary: bool, hot: bool, pal: &Pal) {
    let color = if primary {
        ui.painter().rect_filled(rect, square(), if hot { pal.accent_hot } else { pal.accent });
        pal.on_accent
    } else {
        if hot {
            ui.painter().rect_filled(rect, square(), pal.raised);
        }
        ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
        if hot { pal.text } else { pal.dim }
    };
    caps(ui, rect.center(), bare(label), FORM_BUTTON_SIZE, color, rect.width(), Align2::CENTER_CENTER);
}

/// A button that is only its icon, centred on `at`: a [`HIT`]-square
/// target, `icon` in `tone`, raised under the pointer with the icon in the
/// text colour — or in the danger red, for a remove.
pub(crate) fn icon_button(ui: &Ui, id: Id, at: Pos2, icon: Icon, tone: Color32, pal: &Pal) -> Response {
    let rect = Rect::from_center_size(at, Vec2::splat(HIT));
    let response = hand(ui.interact(rect, id, Sense::click()));
    let hot = response.hovered();
    if hot {
        ui.painter().rect_filled(rect, square(), pal.raised);
    }
    draw_icon(ui, at, icon, icon_ink(icon, tone, hot, pal));
    response
}

/// The ink an icon that takes the click wears: its `tone` at rest, the text
/// colour under the pointer — or the danger red, for a remove
/// ([`danger_ink`]).
fn icon_ink(icon: Icon, tone: Color32, hot: bool, pal: &Pal) -> Color32 {
    match (hot, icon) {
        (_, Icon::Remove) => danger_ink(tone, hot, pal),
        (false, _) => tone,
        (true, _) => pal.text,
    }
}

/// The ink of a word or a mark that destroys (a row's remove, the sheet's
/// Remove from queue): `rest` at rest, the danger red only under the
/// pointer, so nothing at rest warns of an act nobody is about to take
/// (ruling 5).
pub(crate) fn danger_ink(rest: Color32, hot: bool, pal: &Pal) -> Color32 {
    if hot { pal.danger } else { rest }
}

/// What a [`tool_button`] takes of the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    /// The hover, the hand and the click.
    Live,
    /// Nothing while its act runs: drawn in the accent, the kit's busy
    /// colour, with no hand and no click.
    Busy,
    /// Nothing while something lies over it (a room's modal): drawn at
    /// rest, whatever the pointer does.
    Inert,
}

/// A tool button's height, the canvas's, and its capitals' size.
pub(crate) const TOOL_H: f32 = 28.0;
const TOOL_SIZE: f32 = 11.0;
/// A tool's icon, the gap after it, and the room either side.
const TOOL_ICON: f32 = 12.0;
const TOOL_GAP: f32 = 6.0;
const TOOL_PAD: f32 = 10.0;

/// How wide [`tool_button`] wants to be for `label`.
pub(crate) fn tool_button_width(ui: &Ui, label: &str) -> f32 {
    TOOL_ICON + TOOL_GAP + caps_width(ui, label, TOOL_SIZE) + 2.0 * TOOL_PAD
}

/// A panel's small tool at `rect`, as the canvas puts copy and download
/// over the server's log: `icon` and `label` in spaced capitals in a
/// strong-edged hairline, dim, its ink in the text colour under the
/// pointer (the canvas lifts no fill under it), the hand over it. A busy
/// one is in the accent and takes no click; an inert one stays at rest
/// (see [`Tool`]).
pub(crate) fn tool_button(ui: &Ui, id: Id, rect: Rect, icon: Icon, label: &str, tool: Tool, pal: &Pal) -> Response {
    let live = tool == Tool::Live;
    let response = ui.interact(rect, id, if live { Sense::click() } else { Sense::hover() });
    let response = if live { hand(response) } else { response };
    let hovered = live && response.hovered();
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
    let ink = match tool {
        Tool::Busy => pal.accent,
        _ if hovered => pal.text,
        _ => pal.dim,
    };
    let words = caps_width(ui, label, TOOL_SIZE);
    let left = rect.center().x - (TOOL_ICON + TOOL_GAP + words) / 2.0;
    draw_icon(ui, pos2(left + TOOL_ICON / 2.0, rect.center().y), icon, ink);
    let at = pos2(left + TOOL_ICON + TOOL_GAP, rect.center().y);
    caps(ui, at, label, TOOL_SIZE, ink, words + 1.0, Align2::LEFT_CENTER);
    response
}

/// The tick box's side.
pub(crate) const BOX: f32 = 16.0;

/// A tick box at `rect` on `fill`: a dim edge when off, the ok green's
/// edge and [`check`] when on. Under the pointer its edge brightens as the
/// boards' dim brightens to the text colour — off, the text colour's edge;
/// on, the green lifted near white — so the box shows its own hover
/// wherever it stands, beside a row's or a card's. Alone it takes no
/// click: a page's flag column can show its state while the row takes
/// the click.
pub(crate) fn tick_box(ui: &Ui, rect: Rect, on: bool, hovered: bool, fill: Color32, pal: &Pal) {
    tick_box_in(ui, rect, on, hovered, fill, pal.ok, pal);
}

/// The edge a tick box wears: its `tone` when on, else the dim; under the
/// pointer the tone lifted near white, or the text colour.
fn tick_edge(on: bool, hovered: bool, tone: Color32, pal: &Pal) -> Color32 {
    match (on, hovered) {
        (true, false) => tone,
        (true, true) => lift(tone, 70),
        (false, false) => pal.dim,
        (false, true) => pal.text,
    }
}

/// [`tick_box`] with its tick in `tone`: the ok green for a lever, the
/// dim for a flag that is only information.
fn tick_box_in(ui: &Ui, rect: Rect, on: bool, hovered: bool, fill: Color32, tone: Color32, pal: &Pal) {
    let edge = tick_edge(on, hovered, tone, pal);
    ui.painter().rect_filled(rect, square(), fill);
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, edge), StrokeKind::Inside);
    if on {
        check(ui, rect.center(), edge);
    }
}

/// A tick box alone, centred on `at`, that takes no click of its own — a
/// table's flag the row's click stands for (Users' five, Torrents'
/// access) — on the panel's fill, its tick in `tone`, lit under the
/// pointer over its [`HIT`] square as a [`checkbox`] is, wherever its row
/// is raised. Whether the pointer is on it.
pub(crate) fn tick_mark(ui: &Ui, at: Pos2, on: bool, tone: Color32, pal: &Pal) -> bool {
    let hovered = ui.rect_contains_pointer(Rect::from_center_size(at, Vec2::splat(HIT)));
    tick_box_in(ui, Rect::from_center_size(at, Vec2::splat(BOX)), on, hovered, pal.panel, tone, pal);
    hovered
}

/// The keyboard's look on a control of a form: the raised fill and the
/// accent's ring round `rect`.
pub(crate) fn cursor_look(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_filled(rect, square(), pal.raised);
    ring(ui, rect, pal);
}

/// A tick at `rect` with its words, a form's choice or a list's (a library
/// of a grant or a ticket): a [`list_row_at`] with the box 8 points in on
/// the panel's fill and `label` beside it, cut to the row. The form's focus
/// or the list's cursor wears the keyboard's look — the raised fill, the
/// accent ring, the label semibold — and the pointer raises it; the whole
/// row takes the click (the canvas's FederationMint).
pub(crate) fn tick_row(ui: &Ui, id: Id, rect: Rect, on: bool, label: &str, focused: bool, pal: &Pal) -> Response {
    tick_row_drawn(ui, id, rect, on, label, focused, pal).0
}

/// [`tick_row`], and what of its rect it drew on: its box and its words'
/// ink, or the whole rect where it wears the keyboard's look.
fn tick_row_drawn(ui: &Ui, id: Id, rect: Rect, on: bool, label: &str, focused: bool, pal: &Pal) -> (Response, Rect) {
    let response = list_row_at(ui, id, rect, focused, pal);
    let mark = Rect::from_min_size(pos2(rect.min.x + 8.0, rect.center().y - BOX / 2.0), Vec2::splat(BOX));
    tick_box(ui, mark, on, response.hovered(), pal.panel, pal);
    let x = mark.max.x + 10.0;
    let font = if focused { strong(14.0) } else { body(14.0) };
    let (_, ink) = text_inked(ui, pos2(x, rect.center().y), label, font, pal.text, (rect.max.x - x - 8.0).max(1.0), Align2::LEFT_CENTER);
    (response, if focused { rect } else { mark.union(ink) })
}

/// Each line of a form's ticks a row of a [`Dialog`]'s body ([`body_row`])
/// over what its ticks drew (`drawn`, each tick's on its `line`): their
/// boxes and their words, not the room over and under them, so the view
/// never ends above a line whose ticks it shows whole; a line that has the
/// keyboard's tick, its look, whole.
fn tick_lines(ui: &Ui, drawn: &[(usize, Rect)]) {
    let lines = drawn.iter().map(|(line, _)| line + 1).max().unwrap_or(0);
    for line in 0..lines {
        let span = drawn.iter().filter(|(l, _)| *l == line).fold(Rect::NOTHING, |a, (_, r)| a.union(*r));
        body_row(ui, span.min.y, span.max.y);
    }
}

/// A form's tick's height where no board sets one — a control's [`HIT`],
/// the Users add form's and Discovery's federate form's; the mint board
/// sets its own 32 — then the room between lines of ticks, and between a
/// grid's columns (the mint form's 4 and 8).
pub(crate) const TICK_H: f32 = HIT;
const TICK_GAP: f32 = 4.0;
const TICK_COL_GAP: f32 = 8.0;
/// What a [`tick_row`] takes beside its words: its box 8 points in, the
/// 10 after the box, and 8 after the words.
const TICK_PAD: f32 = 8.0 + BOX + 10.0 + 8.0;

/// What a form's ticks' pass gives back: the one a click landed on, and
/// where each was drawn, in order (the page brings its keyboard's into
/// view).
pub(crate) struct Ticks {
    pub clicked: Option<usize>,
    pub rects: Vec<Rect>,
}

/// How wide a tick wants to be for `label`: whole even in the semibold
/// the keyboard's tick wears.
fn tick_want(ui: &Ui, label: &str) -> f32 {
    TICK_PAD + width_of(ui, label, strong(14.0))
}

/// A form's ticks in a grid (the mint form's), a row of the layout the
/// column wide and as tall as its lines: at most `most` columns 8 points
/// apart ([`grid_columns`]), in reading order, lines `tick_h` tall (the
/// mint board's 32, or [`TICK_H`] where a form has no board) and
/// [`TICK_GAP`] apart, each a [`tick_row`], `focus` in the keyboard's
/// look.
pub(crate) fn tick_grid(ui: &mut Ui, id: Id, items: &[(String, bool)], focus: Option<usize>, most: usize, tick_h: f32, pal: &Pal) -> Ticks {
    let w = ui.available_width();
    let wants: Vec<f32> = items.iter().map(|(label, _)| tick_want(ui, label)).collect();
    let cols = grid_columns(&wants, w, TICK_COL_GAP, most);
    let n = cols.len();
    let lines = items.len().div_ceil(n);
    let h = (lines as f32 * (tick_h + TICK_GAP) - TICK_GAP).max(0.0);
    let (area, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut ticks = Ticks { clicked: None, rects: Vec::new() };
    let mut drawn = Vec::new();
    for (i, (label, on)) in items.iter().enumerate() {
        let (line, col) = (i / n, i % n);
        let x = area.min.x + cols[..col].iter().sum::<f32>() + col as f32 * TICK_COL_GAP;
        let rect = Rect::from_min_size(pos2(x, area.min.y + line as f32 * (tick_h + TICK_GAP)), vec2(cols[col], tick_h));
        let (response, span) = tick_row_drawn(ui, id.with(i), rect, *on, label, focus == Some(i), pal);
        if response.clicked() {
            ticks.clicked = Some(i);
        }
        drawn.push((line, span));
        ticks.rects.push(rect);
    }
    tick_lines(ui, &drawn);
    ticks
}

/// A grid's column widths for ticks that want `wants` each, in at most
/// `most` columns `gap` apart across `room`: even columns, as the boards'
/// grids are, where each column's widest tick fits its share; else each
/// column as wide as its widest tick and the room left shared among them;
/// else a column fewer, and so on — so a tick is cut only where one
/// column cannot hold it.
fn grid_columns(wants: &[f32], room: f32, gap: f32, most: usize) -> Vec<f32> {
    let most = most.min(wants.len()).max(1);
    for n in (1..=most).rev() {
        let gaps = gap * (n - 1) as f32;
        let widest: Vec<f32> = (0..n).map(|c| wants.iter().skip(c).step_by(n).fold(0.0_f32, |a, w| a.max(*w))).collect();
        let even = (room - gaps) / n as f32;
        if widest.iter().all(|w| *w <= even) {
            return vec![even; n];
        }
        let need = widest.iter().sum::<f32>() + gaps;
        if need <= room {
            let spare = (room - need) / n as f32;
            return widest.iter().map(|w| w + spare).collect();
        }
    }
    vec![room.max(0.0)]
}

/// A form's ticks in a flow (the Users add form's), a row of the layout
/// the column wide and as tall as its lines: each tick as wide as its
/// words want, its box at the column's edge and its look reaching 8 points
/// past it either side, 4 points apart, a tick that would pass the
/// column's end starting a line [`TICK_GAP`] under the last ([`flow`]), so
/// none is left off; each a [`tick_row`], `focus` in the keyboard's look.
pub(crate) fn tick_flow(ui: &mut Ui, id: Id, items: &[(String, bool)], focus: Option<usize>, pal: &Pal) -> Ticks {
    let w = ui.available_width();
    let wants: Vec<f32> = items.iter().map(|(label, _)| tick_want(ui, label)).collect();
    let placed = flow(&wants, w + 16.0, 4.0);
    let lines = placed.last().map_or(0, |(line, ..)| line + 1);
    let h = (lines as f32 * (TICK_H + TICK_GAP) - TICK_GAP).max(0.0);
    let (area, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut ticks = Ticks { clicked: None, rects: Vec::new() };
    let mut drawn = Vec::new();
    for (i, ((label, on), (line, x, tw))) in items.iter().zip(placed).enumerate() {
        let rect = Rect::from_min_size(pos2(area.min.x - 8.0 + x, area.min.y + line as f32 * (TICK_H + TICK_GAP)), vec2(tw, TICK_H));
        let (response, span) = tick_row_drawn(ui, id.with(i), rect, *on, label, focus == Some(i), pal);
        if response.clicked() {
            ticks.clicked = Some(i);
        }
        drawn.push((line, span));
        ticks.rects.push(rect);
    }
    tick_lines(ui, &drawn);
    ticks
}

/// Where a flow of ticks wanting `wants` each stands in lines `room`
/// wide, `gap` apart: each tick's line, its left and its width. A tick
/// that would pass the line's end starts the next; one wider than a line
/// takes one, cut to it.
fn flow(wants: &[f32], room: f32, gap: f32) -> Vec<(usize, f32, f32)> {
    let (mut line, mut x) = (0, 0.0);
    wants
        .iter()
        .map(|want| {
            if x > 0.0 && x + want > room {
                (line, x) = (line + 1, 0.0);
            }
            let w = want.min(room);
            let placed = (line, x, w);
            x += w + gap;
            placed
        })
        .collect()
}

/// How tall a line of words a row stands on its middle inks: a 16-point
/// mark or a line of words up to 14 points, and a point over and under.
pub(crate) const WORDS_BAND: f32 = BOX + 2.0;

/// A line of words (or a 16-point mark) standing on `mid`, a row of a
/// [`Dialog`]'s body ([`body_row`]): the [`WORDS_BAND`] it inks, not the
/// room its row leaves over and under it, so the view never ends above a
/// line it shows whole. A room's own rows of words say so with it (a
/// sheet's facts, a list's last word).
pub(crate) fn words_row(ui: &Ui, mid: f32) {
    body_row(ui, mid - WORDS_BAND / 2.0, mid + WORDS_BAND / 2.0);
}

/// A row of a list in a modal, `h` points of the layout the column wide,
/// that takes the click: raised under the pointer, the keyboard's look
/// when `on` (its cursor), the hand over it. The page paints its words in
/// the rect, on its middle; whether the pointer is on it is the
/// response's. In a [`Dialog`]'s body its row is the line its words stand
/// on ([`words_row`]), the cursor's its whole rect, its look whole.
pub(crate) fn list_row(ui: &mut Ui, id: Id, h: f32, on: bool, pal: &Pal) -> (Rect, Response) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if on || h <= WORDS_BAND {
        body_row(ui, rect.min.y, rect.max.y);
    } else {
        words_row(ui, rect.center().y);
    }
    let response = list_row_at(ui, id, rect, on, pal);
    (rect, response)
}

/// [`list_row`] at `rect`.
fn list_row_at(ui: &Ui, id: Id, rect: Rect, on: bool, pal: &Pal) -> Response {
    let response = hand(ui.interact(rect, id, Sense::click()));
    list_row_look(ui, rect, on, response.hovered(), pal);
    response
}

/// A [`list_row`]'s look at `rect`, paint only: the keyboard's
/// ([`cursor_look`]) where `on`, its cursor, under the pointer or not; else
/// the raised fill while `hot`. For a face that takes its presses another
/// way ([`Gate`]).
pub(crate) fn list_row_look(ui: &Ui, rect: Rect, on: bool, hot: bool, pal: &Pal) {
    if on {
        cursor_look(ui, rect, pal);
    } else if hot {
        ui.painter().rect_filled(rect, square(), pal.raised);
    }
}

/// The ring round what the layout drew since `top` — a group of choices
/// that has the keyboard as one — reaching 8 points past the column either
/// side, as a [`radio`] row's hover does. Returns where.
pub(crate) fn ring_since(ui: &Ui, top: f32, pal: &Pal) -> Rect {
    let column = ui.max_rect();
    let rect = Rect::from_min_max(pos2(column.min.x - 8.0, top - 2.0), pos2(column.max.x + 8.0, ui.cursor().min.y + 2.0));
    ring(ui, rect, pal);
    rect
}

/// A tick box alone, centred on `at` — a table's flag column — on the
/// panel's fill, its target [`HIT`] points square. The page flips its
/// flag on the click.
pub(crate) fn checkbox(ui: &Ui, id: Id, at: Pos2, on: bool, pal: &Pal) -> Response {
    let response = hand(ui.interact(Rect::from_center_size(at, Vec2::splat(HIT)), id, Sense::click()));
    tick_box(ui, Rect::from_center_size(at, Vec2::splat(BOX)), on, response.hovered(), pal.panel, pal);
    response
}

/// A form's tick box and its words, a 28-point row of the layout: the box
/// on the ground's fill, `label` in the text colour and `detail` dim right
/// after it (so it carries its own separator, " — …"). The box and its
/// words take the click, not the row's empty end; while `focused` (the
/// form's keyboard on it) they wear the keyboard's look, reaching 6 points
/// past them either side, the label semibold. In a [`Dialog`]'s body it is
/// a row ([`body_row`]) from its box's and its words' top to their foot,
/// not the room over and under them, so the view never ends above a line
/// it shows whole; the keyboard's line, its look, whole.
pub(crate) fn check_line(ui: &mut Ui, id: Id, on: bool, label: &str, detail: &str, focused: bool, pal: &Pal) -> Response {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, HIT), Sense::hover());
    let (response, ink) = check_line_drawn(ui, id, row, on, label, detail, focused, pal);
    let span = if focused { row } else { ink };
    body_row(ui, span.min.y, span.max.y);
    response
}

/// [`check_line`] across `row`, a page's own row of a height its form
/// sets (the MP3 tab's Advanced sheet's erase line, its board gate's): the
/// box at the row's left on its middle, the detail left out where the label
/// leaves it no room.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_line_at(ui: &Ui, id: Id, row: Rect, on: bool, label: &str, detail: &str, focused: bool, pal: &Pal) -> Response {
    check_line_drawn(ui, id, row, on, label, detail, focused, pal).0
}

/// [`check_line_at`], and where its box and its words' ink fell.
#[allow(clippy::too_many_arguments)]
fn check_line_drawn(ui: &Ui, id: Id, row: Rect, on: bool, label: &str, detail: &str, focused: bool, pal: &Pal) -> (Response, Rect) {
    let w = row.width();
    let font = if focused { strong(14.0) } else { body(14.0) };
    let words = width_of(ui, label, font.clone()) + if detail.is_empty() { 0.0 } else { width_of(ui, detail, body(14.0)) };
    let hit = Rect::from_min_size(row.min, vec2((BOX + 10.0 + words).min(w), row.height()));
    if focused {
        cursor_look(ui, hit.expand2(vec2(6.0, 0.0)), pal);
    }
    let response = hand(ui.interact(hit, id, Sense::click()));
    let mark = Rect::from_min_size(pos2(row.min.x, row.center().y - BOX / 2.0), Vec2::splat(BOX));
    tick_box(ui, mark, on, response.hovered(), pal.ground, pal);
    let x = mark.max.x + 10.0;
    let (drawn, mut ink) = text_inked(ui, pos2(x, row.center().y), label, font, pal.text, (row.max.x - x).max(1.0), Align2::LEFT_CENTER);
    if !detail.is_empty() && drawn.max.x + 1.0 < row.max.x {
        let (_, more) = text_inked(ui, pos2(drawn.max.x, row.center().y), detail, body(14.0), pal.dim, row.max.x - drawn.max.x, Align2::LEFT_CENTER);
        ink = ink.union(more);
    }
    (response, mark.union(ink))
}

/// Where a choice's words start in its row: past its 14-point mark and the
/// 10 after it. And how far its row's look reaches past the column either
/// side, as the canvas's does.
pub(crate) const RADIO_IN: f32 = 24.0;
pub(crate) const RADIO_REACH: f32 = 8.0;

/// A choice's round mark, centred on `at`, as every group of choices draws
/// it: 14 points on the ground's fill, the strong edge's ring when not
/// `on`; when on, a ring and a 6-point dot in `lit` — the accent in the
/// group that has the keyboard, the text colour in any other, as the
/// cells' focus colours their chosen mark.
pub(crate) fn radio_mark(ui: &Ui, at: Pos2, on: bool, lit: Color32, pal: &Pal) {
    ui.painter().circle_filled(at, 7.0, pal.ground);
    circle_ring(ui.painter(), at, 6.5, Stroke::new(1.0, if on { lit } else { pal.edge_strong }));
    if on {
        ui.painter().circle_filled(at, 3.0, lit);
    }
}

/// One choice of a group, a 30-point row of the layout: its
/// [`radio_mark`] in the accent, `label` (semibold when on) and `detail`
/// dim after it, cut to the row. The whole row takes the click and is
/// raised under the pointer.
pub(crate) fn radio(ui: &mut Ui, id: Id, on: bool, label: &str, detail: &str, pal: &Pal) -> Response {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    body_row(ui, row.min.y, row.max.y);
    // The canvas's row reaches 8 points past the column either side.
    let hit = row.expand2(vec2(RADIO_REACH, 0.0));
    let response = hand(ui.interact(hit, id, Sense::click()));
    if response.hovered() {
        ui.painter().rect_filled(hit, square(), pal.raised);
    }
    radio_mark(ui, pos2(row.min.x + 7.0, row.center().y), on, pal.accent, pal);
    let x = row.min.x + RADIO_IN;
    let font = if on { strong(13.5) } else { body(13.5) };
    let drawn = text(ui, pos2(x, row.center().y), label, font, pal.text, row.max.x - x, Align2::LEFT_CENTER);
    if !detail.is_empty() {
        let from = drawn.max.x + 10.0;
        text(ui, pos2(from, row.center().y), detail, body(13.0), pal.dim, row.max.x - from, Align2::LEFT_CENTER);
    }
    response
}

/// The 16-point glyph a room's [`card`] leads its words with: each room's
/// own on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// The words alone.
    None,
    /// A folder with a plus in it (Main's "Add a music folder").
    Folder,
    /// A person with a plus beside them (Users').
    User,
    /// An arrow down into a tray (Backups').
    Tray,
    /// A ticket, notched at its sides, its stub perforated (Federation's).
    Ticket,
    /// A sheet, its corner folded, with a plus on it (Torrents' "Add a
    /// .torrent file").
    File,
}

/// `glyph` in `color`, its 16-point box centred on `at`: the canvas's
/// paths, stroked 1.5.
fn draw_glyph(ui: &Ui, at: Pos2, glyph: Glyph, color: Color32) {
    let o = at - vec2(8.0, 8.0);
    let p = |x: f32, y: f32| o + vec2(x, y);
    let stroke = Stroke::new(1.5, color);
    let painter = ui.painter();
    match glyph {
        Glyph::None => {}
        Glyph::Folder => {
            // M2 4.5h4.5l1.5 1.5H14v7H2z, and M8 7.8v3.6M6.2 9.6h3.6.
            painter.add(Shape::closed_line(vec![p(2.0, 4.5), p(6.5, 4.5), p(8.0, 6.0), p(14.0, 6.0), p(14.0, 13.0), p(2.0, 13.0)], stroke));
            painter.line_segment([p(8.0, 7.8), p(8.0, 11.4)], stroke);
            painter.line_segment([p(6.2, 9.6), p(9.8, 9.6)], stroke);
        }
        Glyph::User => {
            // A head (r 2.6 at 6,5), the shoulders' arc from 1.5,14 over to
            // 10.5,14, and M12.6 4.4v4.2M10.5 6.5h4.2. The head is a path:
            // a ring so small has eight corners of egui's, and shows them.
            let head = (0..16).map(|k| {
                let a = std::f32::consts::TAU * k as f32 / 16.0;
                p(6.0 + 2.6 * a.cos(), 5.0 + 2.6 * a.sin())
            });
            painter.add(Shape::closed_line(head.collect(), stroke));
            let arc = (0..=12).map(|k| {
                let a = std::f32::consts::PI * (1.0 + k as f32 / 12.0);
                p(6.0 + 4.5 * a.cos(), 14.0 + 4.6 * a.sin())
            });
            painter.add(Shape::line(arc.collect(), stroke));
            painter.line_segment([p(12.6, 4.4), p(12.6, 8.6)], stroke);
            painter.line_segment([p(10.5, 6.5), p(14.7, 6.5)], stroke);
        }
        Glyph::Tray => {
            // M2 9.5h12v4H2z, and M8 2v5.4M5.6 5.1L8 7.5l2.4-2.4.
            painter.rect_stroke(Rect::from_min_max(p(2.0, 9.5), p(14.0, 13.5)), 0.0, stroke, StrokeKind::Middle);
            painter.line_segment([p(8.0, 2.0), p(8.0, 7.4)], stroke);
            painter.add(Shape::line(vec![p(5.6, 5.1), p(8.0, 7.5), p(10.4, 5.1)], stroke));
        }
        Glyph::Ticket => {
            // A notch of radius 1.6 into the side at x, bulging `inward`.
            let notch = |x: f32, inward: f32| -> Vec<Pos2> {
                (0..=8)
                    .map(|k| {
                        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * k as f32 / 8.0;
                        p(x + inward * 1.6 * a.cos(), 8.0 + 1.6 * a.sin())
                    })
                    .collect()
            };
            let mut outline = vec![p(1.5, 4.0), p(14.5, 4.0)];
            outline.extend(notch(14.5, -1.0));
            outline.extend([p(14.5, 12.0), p(1.5, 12.0)]);
            outline.extend(notch(1.5, 1.0).into_iter().rev());
            painter.add(Shape::closed_line(outline, stroke));
            painter.extend(Shape::dashed_line(&[p(10.5, 5.0), p(10.5, 11.0)], stroke, 1.5, 1.5));
        }
        Glyph::File => {
            // In the family's paths: M3.5 1.5h6l3 3v10h-9z, its fold
            // M9.5 1.5v3h3, and M8 7.2v4.6M5.7 9.5h4.6.
            painter.add(Shape::closed_line(vec![p(3.5, 1.5), p(9.5, 1.5), p(12.5, 4.5), p(12.5, 14.5), p(3.5, 14.5)], stroke));
            painter.add(Shape::line(vec![p(9.5, 1.5), p(9.5, 4.5), p(12.5, 4.5)], stroke));
            painter.line_segment([p(8.0, 7.2), p(8.0, 11.8)], stroke);
            painter.line_segment([p(5.7, 9.5), p(10.3, 9.5)], stroke);
        }
    }
}

/// A [`card`]'s height.
pub(crate) const CARD_H: f32 = 56.0;

/// A room's call to act, the column wide and [`CARD_H`] tall: a hairline in
/// `tone` with `glyph` and `label` (bare of the cells' arrows) in its
/// semibold at the centre, washed in the tone under the pointer. While not
/// `live` it is dim and takes no click: its act on its way.
pub(crate) fn card(ui: &mut Ui, id: Id, label: &str, glyph: Glyph, tone: Color32, live: bool, pal: &Pal) -> Response {
    card_of(ui, id, label, glyph, tone, live, CARD_H, pal)
}

/// A room's add card: a [`card`] in the ok green with its room's glyph
/// (the canvas's "Add a music folder").
pub(crate) fn add_card(ui: &mut Ui, id: Id, label: &str, glyph: Glyph, pal: &Pal) -> Response {
    card(ui, id, label, glyph, pal.ok, true, pal)
}

/// An [`add_card`] a control's [`HIT`] tall, for a page too short for the
/// tall one: the same hairline, glyph and words, as the wizard's Done
/// shortens its link cards where it has no room for theirs.
pub(crate) fn short_add_card(ui: &mut Ui, id: Id, label: &str, glyph: Glyph, pal: &Pal) -> Response {
    card_of(ui, id, label, glyph, pal.ok, true, HIT, pal)
}

/// A [`card`] `h` points tall.
#[allow(clippy::too_many_arguments)]
fn card_of(ui: &mut Ui, id: Id, label: &str, glyph: Glyph, tone: Color32, live: bool, h: f32, pal: &Pal) -> Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let response = if live { hand(ui.interact(rect, id, Sense::click())) } else { ui.interact(rect, id, Sense::hover()) };
    let tone = if live { tone } else { pal.dim };
    if live && response.hovered() {
        ui.painter().rect_filled(rect, square(), tone.gamma_multiply(0.10));
    }
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, tone), StrokeKind::Inside);
    let label = bare(label);
    let font = strong(14.0);
    let lead = if glyph == Glyph::None { 0.0 } else { 26.0 };
    let words = width_of(ui, label, font.clone()).min((w - 60.0 - lead).max(0.0));
    let left = rect.center().x - (lead + words) / 2.0;
    draw_glyph(ui, pos2(left + 8.0, rect.center().y), glyph, tone);
    text(ui, pos2(left + lead, rect.center().y), label, font, tone, words + 1.0, Align2::LEFT_CENTER);
    response
}

/// A card that is one flag's tick, the column wide and 60 points tall, on
/// a [`card_ground`] (the keyboard's look while `focused`, a page's own
/// cursor over its cards): a tick box 24 points in, `label` semibold beside
/// it and `hint` dim under the label — the whole of it the click that flips
/// the flag (the canvas's Federation inbox, the wizard's Extras).
pub(crate) fn tick_card(ui: &mut Ui, id: Id, on: bool, label: &str, hint: &str, focused: bool, pal: &Pal) -> Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
    let response = hand(ui.interact(rect, id, Sense::click()));
    let hovered = response.hovered();
    card_ground(ui, rect, hovered, focused, pal);
    let top = rect.min.y + 20.0;
    let mark = Rect::from_center_size(pos2(rect.min.x + 24.0, top), Vec2::splat(BOX));
    tick_box(ui, mark, on, hovered, pal.ground, pal);
    let x = mark.max.x + 12.0;
    let room = (rect.max.x - x - 16.0).max(1.0);
    text(ui, pos2(x, top), label, strong(14.0), pal.text, room, Align2::LEFT_CENTER);
    text(ui, pos2(x, top + 21.0), hint, body(13.0), pal.dim, room, Align2::LEFT_CENTER);
    response
}

/// The room between a foot's buttons, beside one another and a row apart.
const FOOT_GAP: f32 = 10.0;

/// A form's foot, a row of the layout the column wide and as tall as its
/// rows ([`foot_at`]), each row of its buttons a row of a [`Dialog`]'s
/// body down to their words ([`foot_rows`]). The button clicked, counting
/// `start` first.
pub(crate) fn foot(ui: &mut Ui, id: Id, start: &[(&str, bool)], end: &[(&str, bool)], note: Option<&str>, pal: &Pal) -> Option<usize> {
    let w = ui.available_width();
    let (laid, h) = foot_rects(ui, start, end, w);
    let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    foot_rows(ui, row.min, &laid);
    foot_at(ui, id, row, start, end, note, pal)
}

/// Each row of a form's foot, its buttons `laid` from its top left at
/// `at`, a row of a [`Dialog`]'s body ([`body_row`]) from the buttons' top
/// to the foot of the line of words on their middle (their capitals, and a
/// refusal beside them; [`WORDS_BAND`]): the view ends over a button whose
/// words it would cut, never on a sliver of it, and lets one whose words
/// it shows whole stand, its foot under the view's until the body is
/// scrolled — a button that can be read and clicked is never hidden for
/// its edge.
fn foot_rows(ui: &Ui, at: Pos2, laid: &[Rect]) {
    let words = FORM_BUTTON_H / 2.0 + WORDS_BAND / 2.0;
    let mut tops: Vec<f32> = laid.iter().filter(|r| r.is_positive()).map(|r| r.min.y).collect();
    tops.sort_by(f32::total_cmp);
    tops.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    for top in tops {
        body_row(ui, at.y + top, at.y + top + words);
    }
}

/// A modal's foot in `area`, its rows from its top as [`foot_rects`] lays
/// them: form buttons, each as wide as its [`bare`] words and 10 apart, the lit
/// one where its flag is set — `start` laid from the left, `end` ending at
/// the right, a button that will not fit starting a row of its own — and
/// with nothing at the start, `note` (a refusal) in gold at the first
/// row's left behind its mark ([`warned`]), cut 16 points short of its
/// first button. Button `k`, counting `start` first, is `id.with(k)`. The
/// button clicked.
fn foot_at(ui: &Ui, id: Id, area: Rect, start: &[(&str, bool)], end: &[(&str, bool)], note: Option<&str>, pal: &Pal) -> Option<usize> {
    let (laid, _) = foot_rects(ui, start, end, area.width());
    let mut clicked = None;
    for (k, ((label, primary), at)) in start.iter().chain(end).zip(&laid).enumerate() {
        if form_button(ui, id.with(k), at.translate(area.min.to_vec2()), label, *primary, pal).clicked() {
            clicked = Some(k);
        }
    }
    if let Some(note) = note.filter(|_| start.is_empty()) {
        let first = laid.iter().filter(|at| at.min.y <= 0.0).map(|at| at.min.x).fold(area.width() + FOOT_GAP, f32::min);
        let room = first - 16.0;
        if room > 16.0 {
            text(ui, pos2(area.min.x, area.min.y + FORM_BUTTON_H / 2.0), &warned(note), body(13.0), pal.gold, room, Align2::LEFT_CENTER);
        }
    }
    clicked
}

/// Where a foot `w` points wide lays its form buttons ([`foot_layout`]
/// with each one's [`form_button_width`]): each button's rect from the
/// foot's top left, counting `start` first, and the foot's height.
pub(crate) fn foot_rects(ui: &Ui, start: &[(&str, bool)], end: &[(&str, bool)], w: f32) -> (Vec<Rect>, f32) {
    let widths = |buttons: &[(&str, bool)]| buttons.iter().map(|(label, _)| form_button_width(ui, label)).collect::<Vec<f32>>();
    foot_layout(&widths(start), &widths(end), w)
}

/// Where buttons `start` and `end` wide each stand in a foot `w` wide, from
/// its top left, counting `start` first, and the foot's height: `start`
/// from the left and `end` ending at the right, [`FOOT_GAP`] apart and all
/// on one row where they fit, as they do on every board's page. A start
/// button that would run past the row's end starts a row of its own under
/// the last, from the left; an end button that would run into what stands
/// left of it starts one, ending at the right, so the one that ends a foot
/// (a gate's going through) keeps the first row and the rest come under it.
/// A button wider than the foot takes a row and is cut to it. Never one
/// past the window's edge, where its clip would cut it through a letter.
fn foot_layout(start: &[f32], end: &[f32], w: f32) -> (Vec<Rect>, f32) {
    let at = |x: f32, row: usize, bw: f32| Rect::from_min_size(pos2(x, row as f32 * (FORM_BUTTON_H + FOOT_GAP)), vec2(bw, FORM_BUTTON_H));
    let mut laid = vec![Rect::NOTHING; start.len() + end.len()];
    let (mut row, mut x) = (0, 0.0);
    for (k, want) in start.iter().enumerate() {
        let bw = want.min(w);
        if x > 0.0 && x + bw > w {
            (row, x) = (row + 1, 0.0);
        }
        laid[k] = at(x, row, bw);
        x += bw + FOOT_GAP;
    }
    // The end's buttons from the right of the row the start ended on, clear
    // of its last button.
    let (mut left, mut right) = (x, w);
    for (k, want) in end.iter().enumerate().rev() {
        let bw = want.min(w);
        if right - bw < left - 0.01 && (left > 0.0 || right < w) {
            (row, left, right) = (row + 1, 0.0, w);
        }
        laid[start.len() + k] = at(right - bw, row, bw);
        right -= bw + FOOT_GAP;
    }
    let rows = if laid.is_empty() { 1 } else { row + 1 };
    (laid, rows as f32 * FORM_BUTTON_H + (rows - 1) as f32 * FOOT_GAP)
}

/// A chip anchored at `at` by `align`: `s` in tracked small capitals in a
/// 1-point outline of `color`, 20 points tall (the gold BETA beside a
/// room's state line). Returns where it was drawn.
pub(crate) fn chip(ui: &Ui, at: Pos2, align: Align2, s: &str, color: Color32) -> Rect {
    let w = small_caps_width(ui, s) + 16.0;
    let rect = align.anchor_size(at, vec2(w, 20.0));
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, color), StrokeKind::Inside);
    small_caps(ui, rect.center(), s, color, w, Align2::CENTER_CENTER);
    rect
}

// ── Fields ────────────────────────────────────────────────────────────────

/// A field's box height.
pub(crate) const FIELD_H: f32 = 34.0;
/// The room between a field's edge and its text.
const FIELD_PAD: f32 = 10.0;
/// What a masked field shows for each character.
const MASK: char = egui::epaint::text::PASSWORD_REPLACEMENT_CHAR;

/// What a field draws: the page's own value and caret, never edited here.
/// Keys never reach egui; the page's key handler edits its value as it
/// always has, and the next pass draws the result.
#[derive(Clone, Copy)]
pub(crate) struct Input<'a> {
    pub value: &'a str,
    /// Where the caret stands, in characters.
    pub caret: usize,
    /// The field has the page's keyboard: the accent's edge and the caret.
    pub focused: bool,
    /// Open but away: the field that has the page's keyboard rests, for a
    /// dialog over it has the keys. The resting edge, unlit by the pointer,
    /// no caret and no composition; a long value stays scrolled as it was,
    /// and all of it is back as the dialog goes.
    pub away: bool,
    /// The input method's uncommitted text, drawn underlined before the
    /// caret while the field is focused.
    pub composition: &'a str,
    pub masked: bool,
    /// The figures' monospace rather than the UI face: paths, numbers.
    pub mono: bool,
    /// A disabled field is dim, on the panel's fill, and takes no click.
    pub enabled: bool,
    /// Drawn dim while the value is empty.
    pub placeholder: &'a str,
    /// A filter's box: the canvas's magnifier 10 points in, the line 30.
    pub search: bool,
    /// The value in the accent while focused, as the caret is: a line a
    /// sheet opens in a row's place to edit it (the MP3 tab's Name and path
    /// fields), which the cells set in the accent.
    pub lit: bool,
}

impl<'a> Input<'a> {
    pub(crate) fn new(value: &'a str, caret: usize) -> Self {
        Input { value, caret, focused: false, away: false, composition: "", masked: false, mono: false, enabled: true, placeholder: "", search: false, lit: false }
    }

    /// One of a page's own inputs: its value and its caret.
    pub(crate) fn of(input: &'a tui_input::Input) -> Self {
        Input::new(input.value(), input.cursor())
    }

    /// The field has the keyboard, and the input method is composing
    /// `composition` (empty for nothing). A field without the keyboard
    /// draws no composition, whatever it is handed, so a page may hand
    /// every field the one it has.
    pub(crate) fn focused(self, focused: bool, composition: &'a str) -> Self {
        Input { focused, composition, ..self }
    }

    pub(crate) fn masked(self) -> Self {
        Input { masked: true, ..self }
    }

    pub(crate) fn mono(self) -> Self {
        Input { mono: true, ..self }
    }

    pub(crate) fn enabled(self, enabled: bool) -> Self {
        Input { enabled, ..self }
    }

    pub(crate) fn placeholder(self, placeholder: &'a str) -> Self {
        Input { placeholder, ..self }
    }

    pub(crate) fn search(self) -> Self {
        Input { search: true, ..self }
    }

    pub(crate) fn lit(self) -> Self {
        Input { lit: true, ..self }
    }
}

/// What a field's pass gives back.
pub(crate) struct Typed {
    /// The box's response: a click on it is the page's to focus the field.
    pub response: Response,
    /// The foot of the caret, in egui's points, while the field is focused
    /// and not away: where the host floats the input method's candidates.
    pub caret: Option<Pos2>,
}

/// A field with its label over it: the label's row, 6 points, the box.
pub(crate) const FIELD_ROW_H: f32 = LABEL_H + 6.0 + FIELD_H;

/// A field as the canvas draws it, a [`FIELD_ROW_H`] row of the layout the
/// full width: its [`label`], then its box ([`field_box`]).
pub(crate) fn field(ui: &mut Ui, id: Id, label: &str, input: &Input, pal: &Pal) -> Typed {
    let w = ui.available_width();
    let (slot, _) = ui.allocate_exact_size(vec2(w, FIELD_ROW_H), Sense::hover());
    field_at(ui, id, slot, label, input, pal)
}

/// [`field`] in `slot`, a [`FIELD_ROW_H`] rect: a form's fields side by
/// side. In a [`Dialog`]'s body its label and its box are two rows
/// ([`body_row`]), as [`field_beside`]'s are: a view whose top cuts the
/// label leaves the box standing whole under it, its caret in sight,
/// rather than taking the box away with the label.
pub(crate) fn field_at(ui: &Ui, id: Id, slot: Rect, label: &str, input: &Input, pal: &Pal) -> Typed {
    label_at(ui, pos2(slot.min.x, slot.min.y + LABEL_H / 2.0), label, slot.width(), pal);
    let rect = Rect::from_min_size(pos2(slot.min.x, slot.max.y - FIELD_H), vec2(slot.width(), FIELD_H));
    body_row(ui, rect.min.y, rect.max.y);
    field_box(ui, id, rect, input, pal)
}

/// A field whose value is short (a name, a number), a row of the layout:
/// its [`label`], then a box `box_w` wide (less where the column is
/// narrower) and `note` dim 16 points beside it where it fits whole, else
/// on a line of its own under it (the canvas's name and its charset).
pub(crate) fn field_beside(ui: &mut Ui, id: Id, label: &str, input: &Input, box_w: f32, note: &str, pal: &Pal) -> Typed {
    let w = ui.available_width();
    self::label(ui, label, pal);
    ui.add_space(6.0);
    let box_w = box_w.min(w);
    let (row, _) = ui.allocate_exact_size(vec2(w, FIELD_H), Sense::hover());
    body_row(ui, row.min.y, row.max.y);
    let typed = field_box(ui, id, Rect::from_min_size(row.min, vec2(box_w, FIELD_H)), input, pal);
    if !note.is_empty() {
        let note_w = width_of(ui, note, body(13.0));
        if box_w + 16.0 + note_w <= w {
            let at = pos2(row.min.x + box_w + 16.0, row.center().y);
            text(ui, at, note, body(13.0), pal.dim, note_w + 1.0, Align2::LEFT_CENTER);
        } else {
            ui.add_space(6.0);
            line(ui, 18.0, note, body(13.0), pal.dim);
        }
    }
    typed
}

/// A field's box at `rect`: the ground's fill in a strong-edged hairline,
/// the accent's while focused and a brighter one under the pointer (the
/// pointer wins); the value in the UI face (or the monospace), in the
/// accent while a lit field is focused, bullets for a masked one, a
/// composition underlined before the caret, and a steady 1-point caret
/// while focused. The line is windowed so the caret stays in view, the
/// window kept from pass to pass under `id` as a text field's is. Its look
/// is [`field_look`] at [`FIELD_H`]: words of 14 points, 10 points in, and
/// for a search box the admin rooms' 14-point magnifier, the words 30 in.
/// Under a dialog of the host's ([`Above::dialog`]) it is away: two carets
/// would stand on the screen, and only the dialog's is where letters go.
pub(crate) fn field_box(ui: &Ui, id: Id, rect: Rect, input: &Input, pal: &Pal) -> Typed {
    let input = &Input { away: input.away || above(ui.ctx()).dialog, ..*input };
    let sense = if input.enabled { Sense::click() } else { Sense::hover() };
    let mut response = ui.interact(rect, id, sense);
    if input.enabled {
        response = response.on_hover_cursor(CursorIcon::Text);
    }
    let style = FieldStyle { size: 14.0, pad: FIELD_PAD, glass: input.search.then_some((14.0, 30.0)), end: 0.0, caps: false };
    let caret = field_look(ui, id, rect, input, &style, response.hovered(), pal);
    Typed { response, caret }
}

/// How a field's box is drawn at a size of its own ([`field_look`]).
pub(crate) struct FieldStyle {
    /// The words' size in the UI face; the monospace keeps its 12.5.
    pub size: f32,
    /// The room inside the edge before the words, and after them.
    pub pad: f32,
    /// A magnifier, `pad` in: its box's size, and how far in from the edge
    /// the words start after it.
    pub glass: Option<(f32, f32)>,
    /// What the box keeps at its right inside the edge for a control of its
    /// own (a clear), where that is more than `pad`: the words end there.
    pub end: f32,
    /// Its words stand by [`caps_mid`] on the box's line, as the words of a
    /// row's other lines do: a box on a line beside words of its own (Files'
    /// filter beside its verbs and its kept chip). Else the words' line box
    /// is centred in it, as on the pages, which can stand them a pixel lower.
    pub caps: bool,
}

/// A field's box at `rect` as [`field_box`] draws it, at the size `style`
/// gives, paint only: a face senses it through its own gate and says
/// whether the pointer lights it (`hot`), the strong edge turning dim
/// then. The magnifier, the placeholder dim while the line is empty, the
/// value windowed to the caret and the steady caret stand as `style`
/// puts them; a field that is away ([`Input::away`]) rests. The caret's foot
/// while focused and not away, where the host floats the input method's
/// candidates.
pub(crate) fn field_look(ui: &Ui, id: Id, rect: Rect, input: &Input, style: &FieldStyle, hot: bool, pal: &Pal) -> Option<Pos2> {
    let hovered = input.enabled && hot && !input.away;
    let focused = input.enabled && input.focused;
    let typing = focused && !input.away;
    let (fill, edge, ink) = if input.enabled {
        let edge = if hovered {
            pal.dim
        } else if typing {
            pal.accent
        } else {
            pal.edge_strong
        };
        (pal.ground, edge, if typing && input.lit { pal.accent } else { pal.text })
    } else {
        (pal.panel, pal.edge, pal.dim)
    };
    ui.painter().rect_filled(rect, square(), fill);
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, edge), StrokeKind::Inside);

    let mut view = rect.shrink2(vec2(style.pad, 0.0)).with_max_x(rect.max.x - style.pad.max(style.end));
    if let Some((side, words_in)) = style.glass {
        magnifier(ui, pos2(rect.min.x + style.pad, rect.center().y - side / 2.0), side, pal.dim);
        view.min.x = rect.min.x + words_in;
    }

    let font = if input.mono { mono(12.5) } else { body(style.size) };
    // Where the words' line stands centred: by the row's rule where the
    // style asks it, else its box on the box's middle.
    let mid = if style.caps { caps_mid(ui, rect.y_range(), &font) } else { rect.center().y };
    let (line, caret_at, composing) = field_line(input);
    let clip = ui.painter().with_clip_rect(view.intersect(ui.clip_rect()));
    // A line's first letter may reach left of where it stands (a "V", a
    // "W" or a quote in some faces, Tahoma's among them): where the line
    // starts at the view's edge, the clip leaves it half the box's padding,
    // so its ink is never cut there.
    let reach = ui.painter().with_clip_rect(view.with_min_x(view.min.x - style.pad / 2.0).intersect(ui.clip_rect()));
    if line.is_empty() && !input.placeholder.is_empty() {
        let galley = ui.painter().layout_no_wrap(input.placeholder.to_string(), font.clone(), pal.dim);
        reach.galley(pos2(view.min.x, mid - galley.size().y / 2.0), galley, pal.dim);
    }
    let mut job = field_job(&line, composing, font.clone(), ink);
    if !focused {
        // Unfocused, a long line is cut with an ellipsis, as the cells cut
        // it, never cut through a letter at the box's edge.
        job.wrap = TextWrapping::truncate_at_width(view.width().max(1.0));
    }
    let galley = ui.painter().layout_job(job);
    let caret_x = galley.pos_from_cursor(CCursor::new(caret_at)).min.x;
    let memory = id.with("window");
    let offset = if focused {
        let last = ui.ctx().data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0);
        if typing {
            let offset = scroll_to_caret(last, caret_x, galley.size().x, view.width());
            ui.ctx().data_mut(|d| d.insert_temp(memory, offset));
            offset
        } else {
            last
        }
    } else {
        ui.ctx().data_mut(|d| d.remove::<f32>(memory));
        0.0
    };
    let origin = pos2(view.min.x - offset, mid - galley.size().y / 2.0);
    // A letter scrolled partly off the view's left edge is left out whole,
    // as the cells' field scrolls by whole letters: none shows torn.
    if offset > 0.0 {
        let from = view.min.x + whole_glyph(&galley, offset) - offset;
        clip.with_clip_rect(clip.clip_rect().with_min_x(from.max(clip.clip_rect().min.x))).galley(origin, galley, ink);
    } else {
        reach.galley(origin, galley, ink);
    }

    typing.then(|| {
        let x = (origin.x + caret_x).round();
        let h = font.size + 5.0;
        let bar = Rect::from_min_size(pos2(x, rect.center().y - h / 2.0), vec2(1.0, h));
        ui.painter().rect_filled(bar, 0.0, pal.accent);
        pos2(x, bar.max.y)
    })
}

/// The canvas's magnifier in `color` in its box `side` points square from
/// `o`: the admin rooms' 14-point one, a ring of 4.2 at 6,6 and its handle
/// to 12.5,12.5, stroked 1.4; in a smaller box the Library's 12-point
/// [`Icon::Glass`], centred in it.
fn magnifier(ui: &Ui, o: Pos2, side: f32, color: Color32) {
    if side < 14.0 {
        draw_icon(ui, o + Vec2::splat(side / 2.0), Icon::Glass, color);
        return;
    }
    let stroke = Stroke::new(1.4, color);
    circle_ring(ui.painter(), o + vec2(6.0, 6.0), 4.2, stroke);
    ui.painter().line_segment([o + vec2(9.2, 9.2), o + vec2(12.5, 12.5)], stroke);
}

/// Where the first letter whole in view starts on a field's line scrolled
/// `offset` points left: the next letter's left edge from there.
fn whole_glyph(galley: &egui::Galley, offset: f32) -> f32 {
    if offset <= 0.0 {
        return 0.0;
    }
    let row = galley.rows.first();
    row.and_then(|r| r.row.glyphs.iter().map(|g| r.pos.x + g.pos.x).find(|x| *x >= offset - 0.01)).unwrap_or(offset)
}

/// The line a field lays out, the caret's index in it and where the
/// composition runs in it, both in characters: the value (or its bullets)
/// with the composition (or its bullets) spliced in at the caret while
/// the field is focused and not away.
fn field_line(input: &Input) -> (String, usize, Range<usize>) {
    let bullets = |s: &str| -> String { s.chars().map(|_| MASK).collect() };
    let shown = if input.masked { bullets(input.value) } else { input.value.to_string() };
    let caret = input.caret.min(shown.chars().count());
    if !(input.focused && input.enabled) || input.away || input.composition.is_empty() {
        return (shown, caret, caret..caret);
    }
    let composing = if input.masked { bullets(input.composition) } else { input.composition.to_string() };
    let n = composing.chars().count();
    let byte = shown.char_indices().nth(caret).map_or(shown.len(), |(i, _)| i);
    (format!("{}{composing}{}", &shown[..byte], &shown[byte..]), caret + n, caret..caret + n)
}

/// The field's line as egui lays it out: one run, the composition's
/// characters underlined.
fn field_job(line: &str, composing: Range<usize>, font: FontId, color: Color32) -> LayoutJob {
    let byte = |c: usize| line.char_indices().nth(c).map_or(line.len(), |(i, _)| i);
    let (from, to) = (byte(composing.start), byte(composing.end));
    let plain = TextFormat { font_id: font, color, ..Default::default() };
    let under = TextFormat { underline: Stroke::new(1.0, color), ..plain.clone() };
    let mut job = LayoutJob::default();
    for (part, format) in [(&line[..from], &plain), (&line[from..to], &under), (&line[to..], &plain)] {
        if !part.is_empty() {
            job.append(part, 0.0, format.clone());
        }
    }
    if job.sections.is_empty() {
        // An empty line still has a row: the caret stands in it.
        job.append("", 0.0, plain);
    }
    job
}

/// How far a field's line is scrolled left so its caret, `caret_x` points
/// into a line `line_w` wide, stays in a view `view_w` wide, from where it
/// stood (`offset`): unmoved while the caret is in view, moved just far
/// enough to bring it back when not, and never past the line's end, where
/// a point is kept for the caret.
fn scroll_to_caret(offset: f32, caret_x: f32, line_w: f32, view_w: f32) -> f32 {
    let most = (line_w + 1.0 - view_w).max(0.0);
    let mut at = offset.clamp(0.0, most);
    if caret_x < at {
        at = caret_x;
    } else if caret_x + 1.0 > at + view_w {
        at = caret_x + 1.0 - view_w;
    }
    at.clamp(0.0, most)
}

// ── Tables ────────────────────────────────────────────────────────────────

/// A column of a [`Table`]: its heading, its width (zero for the one that
/// takes what the others leave) and where its cells sit in it.
pub(crate) struct Col {
    pub title: String,
    pub w: f32,
    pub align: Align,
}

impl Col {
    pub(crate) fn left(title: impl Into<String>, w: f32) -> Col {
        Col { title: title.into(), w, align: Align::Min }
    }

    pub(crate) fn right(title: impl Into<String>, w: f32) -> Col {
        Col { title: title.into(), w, align: Align::Max }
    }

    pub(crate) fn center(title: impl Into<String>, w: f32) -> Col {
        Col { title: title.into(), w, align: Align::Center }
    }
}

/// The gap between columns, and a row's padding either side.
pub(crate) const COL_GAP: f32 = 16.0;
pub(crate) const CELL_PAD: f32 = 10.0;
/// How far a room's table's first row stands under its top: the 30-point
/// headings and the 4 points under them.
pub(crate) const TABLE_HEAD: f32 = 34.0;

/// The columns' x ranges across `x0..x1`.
fn spans(x0: f32, x1: f32, cols: &[Col]) -> Vec<(f32, f32)> {
    let fixed: f32 = cols.iter().map(|c| c.w).sum::<f32>() + COL_GAP * cols.len().saturating_sub(1) as f32;
    let flex = (x1 - x0 - fixed).max(60.0);
    let mut x = x0;
    cols.iter()
        .map(|c| {
            let w = if c.w == 0.0 { flex } else { c.w };
            let span = (x, w);
            x += w + COL_GAP;
            span
        })
        .collect()
}

/// A view `room` points tall cut down to whole rows `row_h` tall, so a
/// table never ends on a sliver of one; the room as it is where not one
/// row fits it.
fn whole_rows(room: f32, row_h: f32) -> f32 {
    let n = ((room + 0.01) / row_h.max(1.0)).floor();
    if n >= 1.0 { n * row_h } else { room }
}

/// What one row hands its painter: the row's selection area, its cells,
/// and its state.
pub(crate) struct RowCtx<'a> {
    /// The row less its trail (the columns after the selection area).
    pub rect: Rect,
    /// The trail's rect: a remove button's column, say. Empty for none.
    pub trail: Rect,
    pub cells: &'a [(f32, f32)],
    /// The keyboard's cursor is on the row.
    pub selected: bool,
    /// The row is selected and lit amber (a [`Table::lit`] table), so its
    /// text is the selection's ink ([`ink`]).
    pub lit: bool,
    pub hovered: bool,
}

impl RowCtx<'_> {
    /// Cell `at`'s rect on the row.
    pub(crate) fn cell(&self, at: usize) -> Rect {
        let (x, w) = self.cells[at];
        Rect::from_min_max(pos2(x, self.rect.min.y), pos2(x + w, self.rect.max.y))
    }
}

/// How a table marks its keyboard cursor's row.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    /// The canvas's admin rooms: the raised fill and an inset accent ring.
    Ring,
    /// The Stats page: the row lit amber, its text in the selection's ink.
    Lit,
}

/// A table under its headings, its rows scrolled by egui and drawn one at
/// a time by the page's closure, the keyboard cursor's row kept in view on
/// the pass it moved.
pub(crate) struct Table<'a> {
    id: Id,
    cols: &'a [Col],
    len: usize,
    cursor: Option<usize>,
    unmarked: Option<usize>,
    look: Look,
    row_h: f32,
    trail: f32,
    clickable: bool,
    reveal: Option<usize>,
    empty: Option<&'a str>,
    headless: bool,
    height: Option<f32>,
    content: Option<Id>,
    narrowed: bool,
}

/// What a table's pass saw.
#[derive(Default)]
pub(crate) struct TableShown {
    /// The row a click landed on, if one did.
    pub row: Option<usize>,
    /// The last row on screen, for paging.
    pub last_on_screen: usize,
}

impl<'a> Table<'a> {
    /// The canvas's table: 30-point headings in small capitals over a
    /// hairline, 40-point rows, the cursor's row raised and ringed in the
    /// accent, a row under the pointer raised, a click on a row reported.
    pub(crate) fn new(id: Id, cols: &'a [Col], len: usize) -> Self {
        Table {
            id,
            cols,
            len,
            cursor: None,
            unmarked: None,
            look: Look::Ring,
            row_h: 40.0,
            trail: 0.0,
            clickable: true,
            reveal: None,
            empty: None,
            headless: false,
            height: None,
            content: None,
            narrowed: false,
        }
    }

    /// The keyboard cursor's row.
    pub(crate) fn cursor(self, cursor: Option<usize>) -> Self {
        Table { cursor, ..self }
    }

    /// Row `row` drawn as no cursor's row though the cursor is on it, a
    /// row whose own control is its mark for now (a name being renamed in
    /// its field): the cursor is still the cursor, so the view moves with
    /// it as it moves and stands where it stands when the mark comes back.
    pub(crate) fn unmarked(self, row: Option<usize>) -> Self {
        Table { unmarked: row, ..self }
    }

    /// The Stats page's table: 26-point headings, 30-point rows ruled
    /// apart, the cursor's row lit amber.
    pub(crate) fn lit(self) -> Self {
        Table { look: Look::Lit, row_h: 30.0, ..self }
    }

    pub(crate) fn row_height(self, row_h: f32) -> Self {
        Table { row_h, ..self }
    }

    /// Points at the right of every row outside its selection area, for a
    /// column of row buttons (a remove) the cursor's ring stops short of.
    /// The trail is no part of the row's target, as the cells register a
    /// row's click left of its remove column: a click there beside the
    /// button selects nothing, and shows no hand.
    pub(crate) fn trail(self, trail: f32) -> Self {
        Table { trail, ..self }
    }

    /// Rows that take no click as a whole, only through the controls the
    /// page draws in them (the canvas's Libraries): no hover, no row click.
    pub(crate) fn inert(self) -> Self {
        Table { clickable: false, ..self }
    }

    /// Row `reveal` brought into view on this pass, just far enough, the
    /// cursor left where it is: a fresh add's row, which the cells show
    /// without selecting it.
    pub(crate) fn reveal(self, reveal: Option<usize>) -> Self {
        Table { reveal, ..self }
    }

    /// With no rows, the headings and `words` dim on the first row's line,
    /// as the cells say an empty list is empty, the table no taller than
    /// that; "" for the headings alone, the page saying more under them.
    pub(crate) fn empty(self, words: &'a str) -> Self {
        Table { empty: Some(words), ..self }
    }

    /// No headings and no rule: a list.
    pub(crate) fn headless(self) -> Self {
        Table { headless: true, ..self }
    }

    /// The rows' view `h` points tall, rather than all the layout has left.
    pub(crate) fn height(self, h: f32) -> Self {
        Table { height: Some(h), ..self }
    }

    /// What the rows are (a folder's listing, a destination's runs): a new
    /// `key`, or a table that was not drawn on the last pass, starts at its
    /// top and brings its cursor in from there, as the cells' lists open —
    /// never where the wheel last left it, nor at another listing's place.
    pub(crate) fn content(self, key: Id) -> Self {
        Table { content: Some(key), ..self }
    }

    /// `by_field`: every letter of the field that has the keyboard narrows the
    /// list. Its rows are noted for the host then, the thumb's column with them,
    /// for a list that fits has none and its rows stand there, and as far round
    /// them as egui has a press be a row's ([`take_narrowed`]).
    pub(crate) fn narrowed(self, by_field: bool) -> Self {
        Table { narrowed: by_field, ..self }
    }

    /// Lay the table out in what is left of `ui`, `draw_row` painting each
    /// row on screen: its view as many whole rows tall as fit, so it never
    /// ends on a sliver of one, and while the rows overflow it, they and
    /// their headings [`BAR_ROOM`] short of its right edge, where the
    /// thumb stands clear of the cursor's ring. A wheel's notch moves the
    /// view a row.
    pub(crate) fn show(self, ui: &mut Ui, pal: &Pal, mut draw_row: impl FnMut(&Ui, usize, &RowCtx)) -> TableShown {
        let Table { id, cols, len, cursor, unmarked, look, row_h, trail, clickable, reveal, empty, headless, height, content, narrowed } = self;
        let w = ui.available_width();
        let head_h = match (headless, look) {
            (true, _) => 0.0,
            (false, Look::Lit) => 26.0,
            (false, Look::Ring) => 30.0,
        };
        let below = if headless { 0.0 } else { head_h + 4.0 };
        let room_h = height.unwrap_or_else(|| ui.available_height() - below);
        let room_h = if room_h.is_finite() { room_h.max(0.0) } else { len as f32 * row_h };
        let view_h = whole_rows(room_h, row_h);
        let overflows = len as f32 * row_h > view_h + 0.5;
        let bar = if overflows { BAR_ROOM } else { 0.0 };
        if !headless {
            let (head, _) = ui.allocate_exact_size(vec2(w, head_h), Sense::hover());
            let cells = spans(head.min.x + CELL_PAD, head.max.x - CELL_PAD - trail - bar, cols);
            for (c, (x, cw)) in cols.iter().zip(&cells) {
                let y = head.center().y;
                let (pos, align) = match c.align {
                    Align::Min => (pos2(*x, y), Align2::LEFT_CENTER),
                    Align::Center => (pos2(x + cw / 2.0, y), Align2::CENTER_CENTER),
                    Align::Max => (pos2(x + cw, y), Align2::RIGHT_CENTER),
                };
                match look {
                    Look::Lit => caps(ui, pos, &c.title, 11.0, pal.dim, *cw, align),
                    Look::Ring => small_caps(ui, pos, &c.title, pal.dim, *cw, align),
                };
            }
            let rule = if look == Look::Lit { pal.edge_strong } else { pal.edge };
            ui.painter().line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, rule));
            ui.add_space(4.0);
        }
        if len == 0
            && let Some(words) = empty
        {
            if !words.is_empty() {
                let (row, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                let at = pos2(row.min.x + CELL_PAD, row.center().y);
                text(ui, at, words, body(14.0), pal.dim, (w - 2.0 * CELL_PAD).max(1.0), Align2::LEFT_CENTER);
            }
            return TableShown::default();
        }

        // Where the view should stand: a fresh listing at its top first,
        // then the cursor brought in on the pass it moved and a revealed row
        // on the pass it is asked for, each just far enough.
        let memory = id.with("view");
        let now = ui.ctx().cumulative_pass_nr();
        let (last_pass, last_content, last_cursor, last_offset): (u64, Id, Option<usize>, f32) =
            ui.ctx().data(|d| d.get_temp(memory)).unwrap_or((0, Id::NULL, None, 0.0));
        let fresh = content.is_some_and(|key| key != last_content || last_pass + 1 != now);
        let (mut offset, mut moved) = if fresh { (0.0, true) } else { (last_offset, false) };
        let mut bring = |row: usize| {
            let (top, bottom) = (row as f32 * row_h, (row + 1) as f32 * row_h);
            if top < offset {
                (offset, moved) = (top, true);
            } else if bottom > offset + view_h {
                (offset, moved) = (bottom - view_h, true);
            }
        };
        if let Some(s) = cursor.filter(|_| fresh || cursor != last_cursor) {
            bring(s);
        }
        if let Some(r) = reveal {
            bring(r);
        }
        // A notch a row, as the cells' wheel steps their lists.
        let notch = ui.ctx().options(|o| o.input_options.line_scroll_speed).max(1.0);
        let mut scroll = ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).wheel_scroll_multiplier(vec2(1.0, row_h / notch));
        if height.is_some() || overflows {
            scroll = scroll.max_height(view_h).min_scrolled_height(view_h);
        }
        if moved {
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        let mut shown = TableShown::default();
        let sense = if clickable { Sense::click() } else { Sense::hover() };
        // How far beside a row egui still has a press be the row's: in a
        // [`Dialog`] nowhere, for its own ground under the rows takes that press.
        let in_a_window = ui.ctx().data(|d| d.get_temp::<Laying>(laying_key())).is_some();
        let reach = if in_a_window { 0.0 } else { ui.style().interaction.interact_radius };
        let output = scroll.show_rows(ui, row_h, len, |ui, range| {
            shown.last_on_screen = range.end.saturating_sub(1);
            for i in range {
                let (full, _) = ui.allocate_exact_size(vec2(ui.available_width() - bar, row_h), Sense::hover());
                let rect = Rect::from_min_max(full.min, pos2((full.max.x - trail).max(full.min.x), full.max.y));
                let trail_rect = Rect::from_min_max(pos2(rect.max.x, full.min.y), full.max);
                if narrowed {
                    let on_view = full.with_max_x(full.max.x + bar).intersect(ui.clip_rect());
                    note_narrowed(ui.ctx(), on_view.expand(reach));
                }
                let response = ui.interact(rect, id.with("row").with(i), sense);
                // The Stats page's controls show no hand yet, its rows
                // among them; the rooms' do.
                let response = if clickable && look == Look::Ring { hand(response) } else { response };
                let selected = cursor == Some(i) && unmarked != Some(i);
                // A room's row stays raised while the pointer is on a
                // control the page draws in it (a tick box), which egui
                // hovers in its stead: the row would blink out under it.
                // Nothing covers a Stats row.
                let over = response.hovered() || (look == Look::Ring && response.contains_pointer());
                let hovered = clickable && !selected && over;
                match look {
                    Look::Lit => {
                        if selected {
                            ui.painter().rect_filled(rect, CornerRadius::same(2), pal.accent);
                        } else if hovered {
                            ui.painter().rect_filled(rect, CornerRadius::same(2), pal.raised);
                        }
                        if !selected {
                            let rule = [pos2(rect.min.x, rect.max.y - 0.5), pos2(rect.max.x, rect.max.y - 0.5)];
                            ui.painter().line_segment(rule, Stroke::new(1.0, pal.panel));
                        }
                    }
                    Look::Ring => {
                        if selected || hovered {
                            ui.painter().rect_filled(rect, square(), pal.raised);
                        }
                        if selected {
                            ring(ui, rect, pal);
                        }
                    }
                }
                let cells = spans(rect.min.x + CELL_PAD, rect.max.x - CELL_PAD, cols);
                let lit = selected && look == Look::Lit;
                draw_row(ui, i, &RowCtx { rect, trail: trail_rect, cells: &cells, selected, lit, hovered });
                if response.clicked() {
                    shown.row = Some(i);
                }
            }
        });
        let state = (now, content.unwrap_or(Id::NULL), cursor, output.state.offset.y);
        ui.ctx().data_mut(|d| d.insert_temp(memory, state));
        shown
    }
}

/// A cell's text colour on its row: the selection's ink on a lit row,
/// white for the text colour under the pointer, else its own.
pub(crate) fn ink(row: &RowCtx, own: Color32, pal: &Pal) -> Color32 {
    if row.lit {
        pal.on_accent
    } else if row.hovered && own == pal.text {
        Color32::WHITE
    } else {
        own
    }
}

/// A cell's text: left or right in its column, cut to fit.
pub(crate) fn cell(ui: &Ui, row: &RowCtx, at: usize, s: &str, font: FontId, color: Color32, right: bool) -> Rect {
    let (x, w) = row.cells[at];
    let y = row.rect.center().y;
    if right {
        text(ui, pos2(x + w, y), s, font, color, w, Align2::RIGHT_CENTER)
    } else {
        text(ui, pos2(x, y), s, font, color, w, Align2::LEFT_CENTER)
    }
}

/// A row's name: semibold on the cursor's row alone (the canvas's), in the
/// text colour, white under the pointer ([`ink`]).
pub(crate) fn name_cell(ui: &Ui, row: &RowCtx, at: usize, s: &str, pal: &Pal) -> Rect {
    let font = if row.selected { strong(14.0) } else { body(14.0) };
    cell(ui, row, at, s, font, ink(row, pal.text, pal), false)
}

/// A cell that is words behind an LED (a status, a confidence, a last
/// run's outcome): the LED lit `lamp` 3 points in where the cells draw a
/// glyph, the words 14 points in; with no lamp, the words from the cell's
/// left.
pub(crate) fn led_cell(ui: &Ui, row: &RowCtx, at: usize, lamp: Option<Color32>, words: &str, font: FontId, color: Color32) -> Rect {
    let (x, w) = row.cells[at];
    let mid = row.rect.center().y;
    let from = match lamp {
        Some(lamp) => {
            led(ui, pos2(x + 3.0, led_mid(ui, mid, &font, false)), lamp);
            x + 14.0
        }
        None => x,
    };
    text(ui, pos2(from, mid), words, font, color, (x + w - from).max(1.0), Align2::LEFT_CENTER)
}

/// A cell whose words may not fit: cut with an ellipsis, and `tip` in a
/// tooltip over the cell only when they were cut, as the cells register
/// one over a clipped cell.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cell_tipped(ui: &Ui, row: &RowCtx, at: usize, s: &str, tip: &str, font: FontId, color: Color32, id: Id) -> Rect {
    let drawn = cell(ui, row, at, s, font.clone(), color, false);
    let rect = row.cell(at);
    if width_of(ui, s, font) > rect.width() {
        cell_tip(&ui.interact(rect, id, Sense::hover()), tip);
    }
    drawn
}

/// A path's cell: cut at its start ([`cut_start`]) so its leaf stays, and
/// whole in a tooltip, in the cell's own face, only when it was cut.
pub(crate) fn path_cell(ui: &Ui, row: &RowCtx, at: usize, path: &str, font: FontId, color: Color32, id: Id) -> Rect {
    let rect = row.cell(at);
    let (shown, cut) = cut_start(ui, path, font.clone(), rect.width());
    let drawn = text(ui, rect.left_center(), &shown, font.clone(), color, rect.width(), Align2::LEFT_CENTER);
    if cut {
        cell_tip(&ui.interact(rect, id, Sense::hover()), egui::RichText::new(path).font(font));
    }
    drawn
}

/// A cut cell's tooltip under the pointer, where the canvas sets its
/// tooltips (the log's: 8 points under the control, their right edges
/// one): under the cell, its right edge at the cell's, so it reaches left
/// over the cells before it — words — and covers none of the next row's
/// controls in the columns after it; over the cell where there is no room
/// under it.
fn cell_tip(response: &Response, tip: impl Into<egui::WidgetText>) {
    let mut tooltip = egui::Tooltip::for_enabled(response);
    tooltip.popup = tooltip.popup.align(egui::RectAlign::BOTTOM_END).align_alternatives(&[egui::RectAlign::TOP_END]).gap(8.0);
    let tip = tip.into();
    let _ = tooltip.show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.add(egui::Label::new(tip));
    });
}

/// `cols` for a table `w` wide: their fixed widths narrowed together, to
/// no less than `floor` of themselves, where the flexible column would
/// have less than `least` (the default window is narrower than the
/// canvas's 1440).
pub(crate) fn fitted(w: f32, cols: Vec<Col>, least: f32, floor: f32) -> Vec<Col> {
    let gaps = COL_GAP * cols.len().saturating_sub(1) as f32 + 2.0 * CELL_PAD;
    let fixed: f32 = cols.iter().map(|c| c.w).sum();
    let room = w - gaps - least;
    if fixed <= room || fixed <= 0.0 {
        return cols;
    }
    let k = (room / fixed).clamp(floor, 1.0);
    cols.into_iter().map(|c| Col { w: (c.w * k).floor(), ..c }).collect()
}

// ── Folders ───────────────────────────────────────────────────────────────

/// The server's folder browser's window, every room's that picks a folder.
pub(crate) const BROWSER_W: f32 = 640.0;
/// A row of a modal's list of folders, and the most a browser shows at
/// once where its page asks for no fewer (the cells' eleven).
pub(crate) const FOLDER_ROW_H: f32 = 30.0;
pub(crate) const BROWSE_ROWS: usize = 11;
/// Where a modal's list row stands its mark (a folder's "▸", a choice's
/// LED) and its words: the mark centred 13 points in, the words 26 in and
/// cut 10 short of the row's end.
pub(crate) const ROW_MARK_IN: f32 = 13.0;
pub(crate) const ROW_WORDS_IN: f32 = 26.0;
pub(crate) const ROW_WORDS_AFTER: f32 = 10.0;

/// A folder in a modal's list at `rect`: the cells' "▸" ([`pointer`])
/// [`ROW_MARK_IN`], in the accent on the keyboard's row (`on`), and `name`
/// [`ROW_WORDS_IN`], in `color`, the text colour on the keyboard's row.
pub(crate) fn folder_row(ui: &Ui, rect: Rect, name: &str, on: bool, color: Color32, pal: &Pal) {
    pointer(ui, pos2(rect.min.x + ROW_MARK_IN, rect.center().y), if on { pal.accent } else { pal.dim });
    let color = if on { pal.text } else { color };
    let room = (rect.width() - ROW_WORDS_IN - ROW_WORDS_AFTER).max(1.0);
    text(ui, pos2(rect.min.x + ROW_WORDS_IN, rect.center().y), name, body(14.0), color, room, Align2::LEFT_CENTER);
}

/// What a folder browser's pass gives back.
pub(crate) struct Browsed {
    /// The folder a click landed on.
    pub row: Option<usize>,
    /// The button of its foot clicked, counted from the left.
    pub button: Option<usize>,
}

/// A folder browser's path line, and the room it leaves under that line
/// and over its foot where the window gives it them.
const BROWSE_PATH_H: f32 = 18.0;
const BROWSE_UNDER_PATH: f32 = 12.0;
const BROWSE_OVER_FOOT: f32 = 20.0;

/// The body of the server's folder browser, as every page that picks a
/// folder draws it, rows of the layout: `path`, the folder listed, cut at
/// its start in the dim monospace; 12 points under it its folders as
/// [`folder_row`]s in a headless [`Table`] under `id.with("list")`, at most
/// `most` on screen (the cells' [`BROWSE_ROWS`], or fewer where a page's
/// board asks) and no more than leave its foot room under it, the
/// keyboard's `sel` ringed and kept in view and a new listing starting at
/// its top; with none, `empty` dim on the first row's line; then, 20
/// points on, its foot under `id.with("foot")`, `buttons` from the left
/// ([`foot`]). Where the window is too narrow for them on one row the foot
/// stacks, and where it is short too the list gives way to the rows that
/// adds, down to one row. Where even one row leaves the foot under the
/// body's fold, the 12 and the 20 close up as far as that takes and no
/// further ([`browser_gaps`]), so the whole foot stands in the window's
/// view wherever their 32 points are enough; at every size where one row
/// fits with them, they are as drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn folder_browser(
    ui: &mut Ui,
    id: Id,
    path: &str,
    names: &[String],
    sel: usize,
    empty: &str,
    most: usize,
    buttons: &[(&str, bool)],
    pal: &Pal,
) -> Browsed {
    let w = ui.available_width();
    let (_, foot_h) = foot_rects(ui, buttons, &[], w);
    // The least the list takes: a row, or none for no folders and no words.
    let least = if names.is_empty() && empty.is_empty() { 0.0 } else { FOLDER_ROW_H };
    let (under_path, over_foot) = browser_gaps(ui.available_height(), least + foot_h);
    let (shown, _) = cut_start(ui, path, mono(12.5), w);
    line(ui, BROWSE_PATH_H, &shown, mono(12.5), pal.dim);
    ui.add_space(under_path);
    let rows = names.len().min(most) as f32 * FOLDER_ROW_H;
    let list = Table::new(id.with("list"), &[], names.len())
        .headless()
        .row_height(FOLDER_ROW_H)
        .height(rows.min(ui.available_height() - over_foot - foot_h).max(FOLDER_ROW_H))
        .cursor(Some(sel))
        .content(Id::new(path))
        .empty(empty);
    let picked = list.show(ui, pal, |ui, i, row| folder_row(ui, row.rect, &names[i], row.selected, ink(row, pal.text, pal), pal));
    ui.add_space(over_foot);
    let button = foot(ui, id.with("foot"), buttons, &[], None, pal);
    Browsed { row: picked.row, button }
}

/// The room a folder browser leaves under its path and over its foot in a
/// body `room` points tall, where the least its list takes and its foot
/// are `rest` tall together: the 12 and the 20 wherever the path and the
/// rest stand whole with them, as on every board's page; where they do
/// not, the two closed up together, in whole points and each in its share
/// of the 32, by what the body runs over and no more, so the foot's last
/// row ends less than a point over the body's end. Where the body runs
/// over by more than the two together, none: the body scrolls, the foot as
/// near the view as it can stand.
fn browser_gaps(room: f32, rest: f32) -> (f32, f32) {
    let gaps = BROWSE_UNDER_PATH + BROWSE_OVER_FOOT;
    let over = BROWSE_PATH_H + gaps + rest - room;
    // A hundredth's grace, for the room's sums.
    let cut = (over - 0.01).ceil().clamp(0.0, gaps);
    let over_foot = (BROWSE_OVER_FOOT * (gaps - cut) / gaps).round();
    (gaps - cut - over_foot, over_foot)
}

// ── Modals ────────────────────────────────────────────────────────────────

/// A modal window's padding, the room under its title, and the title row.
const MODAL_PAD: f32 = 24.0;
const MODAL_GAP: f32 = 20.0;
const TITLE_H: f32 = 20.0;
/// The room a modal's close takes at its title's right.
pub(crate) const CLOSE_ROOM: f32 = 40.0;
/// How far a modal's scrolled body reaches into the window's right
/// padding for its thumb: the thumb 10 points past the body, 8 in from the
/// window's edge.
const BODY_BAR: f32 = MODAL_PAD - 8.0;

/// What a modal's pass gives back.
pub(crate) struct ModalShown<R> {
    /// The close button was clicked: the page cancels, as on Esc.
    pub closed: bool,
    /// What the body's closure returned.
    pub inner: R,
    /// Where the window stood, so a page can tell what it leaves clear.
    pub window: Rect,
}

/// Where a modal's body stood on this pass, for [`reveal`]: the top of its
/// content and its view as it ends between rows, in the screen's points,
/// how tall its whole view is, and whether the modal came up on this pass.
#[derive(Clone, Copy)]
struct BodyView {
    origin: f32,
    view: Rect,
    full: f32,
    opened: bool,
}

/// The body a [`Dialog`] is laying out now, for [`body_row`]: the modal's
/// id, the top of its body's content and its view's clip, in the screen's
/// points.
#[derive(Clone, Copy)]
struct Laying {
    id: Id,
    origin: f32,
    clip: Rect,
}

/// Where the body being laid out is kept while its closure runs.
fn laying_key() -> Id {
    Id::new("studio-dialog-laying")
}

/// A row of the body a [`Dialog`] is laying out, from `top` to `bottom` in
/// the screen's points: a place the body's view never ends through at rest
/// (the Dialog ends it over the row's top instead, between rows). The
/// kit's own rows say so themselves (a field's label and its box, a check
/// line, a choice, a line, a label, a paragraph, a row of ticks or of a
/// list, a form's buttons down to their words) — a label, a check line and
/// a row of ticks or of a list by what they draw, not the empty room over
/// and under it, so a view that reaches only that room shows them still;
/// a body that sets its rows at places of its own says so for each
/// ([`words_row`] for a line of words). A gate's answers say none
/// ([`gate`]). A row laid out anywhere else — outside a Dialog's body, or
/// in a scrolled list of the body's own, whose view is its own — is let
/// be.
pub(crate) fn body_row(ui: &Ui, top: f32, bottom: f32) {
    let ctx = ui.ctx();
    let Some(laying) = ctx.data(|d| d.get_temp::<Laying>(laying_key())) else { return };
    if ui.clip_rect() != laying.clip || bottom <= top {
        return;
    }
    let row = Rangef::new(top - laying.origin, bottom - laying.origin);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Rangef>>(laying.id.with("rows-now")).push(row));
}

/// Where a view `h` tall scrolled `offset` down its content ends over the
/// body's `rows` (each from its top to its bottom in the content's points):
/// its own end, or where that falls inside a row the row's top, and so on
/// up; its own end still where the rows would leave it nothing to show.
fn row_end(rows: &[Rangef], offset: f32, h: f32) -> f32 {
    let mut end = offset + h;
    loop {
        let cut = rows.iter().filter(|r| inside(r, end)).map(|r| r.min).fold(f32::INFINITY, f32::min);
        if !cut.is_finite() {
            break;
        }
        end = cut;
    }
    if end <= offset + 0.01 { offset + h } else { end }
}

/// Where a view scrolled `offset` down its content and ending at `end`
/// starts over the body's `rows`: its own top, or where that falls inside a
/// row the row's foot, and so on down — the body scrolled as far as it
/// goes, its last row on the view's foot, can leave a row torn over its
/// top; its own top still where the rows would leave it nothing to show.
fn row_start(rows: &[Rangef], offset: f32, end: f32) -> f32 {
    let mut start = offset;
    loop {
        let cut = rows.iter().filter(|r| inside(r, start)).map(|r| r.max).fold(f32::NEG_INFINITY, f32::max);
        if !cut.is_finite() {
            break;
        }
        start = cut;
    }
    if start >= end - 0.01 { offset } else { start }
}

/// Whether an edge at `y` cuts `row`: more than half a point inside it at
/// either end, so the scrolled view's rounding to the pixel never reads as a
/// cut.
fn inside(row: &Rangef, y: f32) -> bool {
    row.min + 0.5 < y && y < row.max - 0.5
}

/// A modal over `over` only — the room's area, never the window's — as the
/// canvas draws one: the scrim across `over`, and centred in it a window
/// `width` wide (less where `over` is narrower) on the panel's fill in a
/// strong-edged hairline with the canvas's shadow, 24 points in: `title`
/// in 16-point semibold (wrapped where it runs long, never cut short of its
/// question) with a close button at its right (none on a gate), then the
/// body laid out top-down under it, scrolled where it is taller than
/// `over` allows.
///
/// The window takes the height its body asked for on the last pass (egui
/// runs the pass again when that changed, so it never shows misplaced).
/// Its body has the same room on every pass, to the 32nd of a point,
/// wherever that height moves the window, so a body that fits itself to
/// its room ([`folder_browser`]) asks for one height and keeps it. A
/// press anywhere in `over` outside the window is swallowed: what is under
/// the scrim is inert. A modal comes up with its body at its top, as the
/// cells draw a modal afresh each time, wherever it was scrolled to when it
/// was last up.
///
/// A scrolled body's view ends between its rows ([`body_row`]), never
/// through one: where its foot would cut a row, it ends over that row's
/// top, the room under it left blank, and the row comes in whole as the
/// body scrolls to it; where its top would (the body scrolled to its end),
/// it starts under that row's foot. It stands so wherever it stands — at
/// its top, where the keys or [`reveal`] took it, under the wheel — by the
/// rows the last pass laid out, the pass run again where they moved, so
/// the body never shows a row torn and the window never moves for it.
pub(crate) struct Dialog<'a> {
    id: Id,
    over: Rect,
    width: f32,
    title: &'a str,
    tone: Option<Color32>,
    close: bool,
    hold: Option<f32>,
    afresh: Option<&'a str>,
    head: f32,
    foot: f32,
}

/// What a [`Dialog`] measures over its room before it is drawn: its
/// window's width, its body's, its title set, what its padding, its title
/// and the room under the title take together, its window's most height,
/// and the height its body is given.
struct Measured {
    width: f32,
    inner_w: f32,
    title: Title,
    fixed: f32,
    max_h: f32,
    budget: f32,
}

impl<'a> Dialog<'a> {
    pub(crate) fn new(id: Id, over: Rect, width: f32, title: &'a str) -> Self {
        Dialog { id, over, width, title, tone: None, close: true, hold: None, afresh: None, head: 0.0, foot: 0.0 }
    }

    /// A head `h` points tall, the room under it with it, pinned under the
    /// title over the body's view rather than scrolled with the body: a
    /// sheet's tabs and what they say of it stand whole in view at every
    /// size, so the open tab can always be read, and the body scrolls under
    /// them where it runs long. [`Dialog::show_pinned`] draws it.
    pub(crate) fn head(self, h: f32) -> Self {
        Dialog { head: h.max(0.0), ..self }
    }

    /// A foot `h` points tall, the room over it with it, pinned under the
    /// body's view rather than scrolled with the body: a form's buttons
    /// stand whole in view at every size, as the cells keep a sheet's
    /// buttons and cut its rows over them, and the body scrolls above them
    /// where it runs long. [`Dialog::show_footed`] draws it.
    pub(crate) fn foot(self, h: f32) -> Self {
        Dialog { foot: h.max(0.0), ..self }
    }

    /// A warning gate, as the cells draw every one: its title and frame in
    /// the warning's gold, and no close, since a gate is answered — Esc and
    /// the safe button keep — never dismissed. A room draws its gates with
    /// [`gate`] or [`gate_with`], which wear this.
    pub(crate) fn gate(self, pal: &Pal) -> Self {
        Dialog { tone: Some(pal.gold), close: false, ..self }
    }

    /// The window's top held where a window with a body `body_h` tall would
    /// stand centred, its foot following its body: a list under a field
    /// that grows and shrinks moves nothing above it (the cells anchor
    /// their path entry so).
    pub(crate) fn hold(self, body_h: f32) -> Self {
        Dialog { hold: Some(body_h), ..self }
    }

    /// The body brought back to its top on any pass whose `key` is not the
    /// last pass's, as on the pass the modal comes up: another of its kind
    /// drawn in its place under the same id (a gate a chained answer
    /// opened, which the cells draw afresh) never opens where the last one
    /// was scrolled to.
    pub(crate) fn afresh(self, key: &'a str) -> Self {
        Dialog { afresh: Some(key), ..self }
    }

    /// The window and its body measured over `over`, the title set in
    /// `color`.
    fn measure(&self, ui: &Ui, color: Color32) -> Measured {
        let over = self.over;
        let width = self.width.min(over.width() - 32.0).max(over.width().min(160.0));
        let inner_w = (width - 2.0 * MODAL_PAD).max(1.0);
        // The title wrapped where it runs long, its first line standing
        // where a one-line title does.
        let title_w = (inner_w - if self.close { CLOSE_ROOM } else { 0.0 }).max(1.0);
        let title = modal_title(ui, self.title, title_w, color);
        let fixed = 2.0 * MODAL_PAD + title.h + MODAL_GAP;
        let max_h = (over.height() - 32.0).max(fixed);
        // The body's view is a whole number of 32nds of a point tall
        // (egui's grid), so it is as tall on every pass, wherever the
        // height the window last took has moved it. The floor has a
        // 1024th's grace: `over`'s height is a difference of two of its
        // edges, so a room a whole number of 32nds tall can come to at most
        // a few ten-thousandths of a point under it, and the floor would
        // take a whole 32nd from the body for that. A view up to a 1024th
        // taller than the room costs nothing: the window it asks for is
        // held to `max_h`. A pinned head's and foot's room is the body's no
        // more.
        let budget = ((max_h - fixed - self.head - self.foot).max(0.0) + 1.0 / 1024.0).floor_ui();
        Measured { width, inner_w, title, fixed, max_h, budget }
    }

    /// The room the window gives its body over its room, known before it
    /// is drawn: the body's width, and its height to the 32nd of a point
    /// (a pinned head's and foot's room aside), as [`Dialog::show`] hands
    /// them to it —
    /// what a body that chooses its own measures for its room (the MP3
    /// tab's Advanced and Settings sheets) chooses them by.
    pub(crate) fn body_room(&self, ui: &Ui) -> Vec2 {
        let measured = self.measure(ui, Color32::WHITE);
        vec2(measured.inner_w, measured.budget)
    }

    pub(crate) fn show<R>(self, ui: &Ui, pal: &Pal, body: impl FnOnce(&mut Ui) -> R) -> ModalShown<R> {
        self.show_footed(ui, pal, body, |_, _| {})
    }

    /// [`Dialog::show`] with its pinned [`Dialog::foot`]: `foot` lays it
    /// out top-down in its room right under the body's view, the window
    /// wide, handed what the body returned to add to.
    pub(crate) fn show_footed<R>(self, ui: &Ui, pal: &Pal, body: impl FnOnce(&mut Ui) -> R, foot: impl FnOnce(&mut Ui, &mut R)) -> ModalShown<R> {
        self.show_pinned(ui, pal, |_| {}, body, foot)
    }

    /// [`Dialog::show_footed`] with its pinned [`Dialog::head`] too: `head`
    /// lays it out top-down in its room right under the title, the body's
    /// width, and the body's view stands under it.
    pub(crate) fn show_pinned<R>(
        self,
        ui: &Ui,
        pal: &Pal,
        head: impl FnOnce(&mut Ui),
        body: impl FnOnce(&mut Ui) -> R,
        foot: impl FnOnce(&mut Ui, &mut R),
    ) -> ModalShown<R> {
        let title_color = self.tone.unwrap_or(pal.text);
        let Measured { width, title, fixed, max_h, budget, .. } = self.measure(ui, title_color);
        let Dialog { id, over, tone, close, hold, afresh, head: head_h, foot: foot_h, .. } = self;
        let ctx = ui.ctx().clone();
        let size_key = id.with("height");
        let known: Option<f32> = ctx.data(|d| d.get_temp(size_key));
        let h = known.unwrap_or(max_h).min(max_h);
        let window = match hold {
            Some(body_h) => {
                let top = over.center().y - (fixed + body_h).min(max_h) / 2.0;
                Rect::from_min_size(pos2(over.center().x - width / 2.0, top), vec2(width, h))
            }
            None => Rect::from_center_size(over.center(), vec2(width, h)),
        };
        // Up on this pass when it was not drawn on the last, or another of
        // its kind took its place there.
        let now = ctx.cumulative_pass_nr();
        let drawn_key = id.with("drawn");
        let mut opened = ctx.data(|d| d.get_temp::<u64>(drawn_key)).is_none_or(|last| last + 1 != now);
        ctx.data_mut(|d| d.insert_temp(drawn_key, now));
        if let Some(key) = afresh {
            let key_at = id.with("afresh");
            let was: Option<String> = ctx.data(|d| d.get_temp(key_at));
            opened |= was.as_deref() != Some(key);
            ctx.data_mut(|d| d.insert_temp(key_at, key.to_string()));
        }
        // The body's rows as the last pass laid them out, in its content's
        // points, and a control the keys moved to, which comes in with the
        // view's top on a row's.
        let rows: Vec<Rangef> = ctx.data(|d| d.get_temp(id.with("rows"))).unwrap_or_default();
        let reveal_to: Option<(f32, f32, bool)> = ctx.data_mut(|d| d.remove_temp(id.with("reveal-to")));
        let reveal_to = reveal_to.map(|(top, bottom, down)| {
            // The control's own rows whole: from the top of the row its top
            // falls in to the foot of the row its foot does.
            let top = rows.iter().filter(|r| inside(r, top)).map(|r| r.min).fold(top, f32::min);
            let bottom = rows.iter().filter(|r| inside(r, bottom)).map(|r| r.max).fold(bottom, f32::max);
            if down { row_top(&rows, bottom - budget, top) } else { top }
        });

        // Up at once, as the canvas's and the cells' modals are: egui fades an
        // area in by default, over frames the panel would have to run for it.
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(over.min).constrain(false).fade_in(false);
        let shown = area.show(&ctx, |ui| {
            modal_window(ui, over, window, tone.unwrap_or(pal.edge_strong), pal);
            let inner = window.shrink(MODAL_PAD);
            let title_row = Rect::from_min_size(inner.min, vec2(inner.width(), TITLE_H));
            // The canvas pulls the close button 6 points past the padding.
            let closed = close && {
                let at = pos2(inner.max.x - 8.0, title_row.center().y);
                icon_button(ui, id.with("close"), at, Icon::Close, pal.dim, pal).clicked()
            };
            let title_h = title.h;
            title.paint(ui, inner.min);
            // The pinned head right under the title, the body's width.
            let head_top = (inner.min.y + title_h + MODAL_GAP).round_to_pixels(ui.pixels_per_point()).round_ui();
            if head_h > 0.0 {
                let room = Rect::from_min_size(pos2(inner.min.x, head_top), vec2(inner.width(), head_h));
                let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("head")).max_rect(room).layout(Layout::top_down(Align::Min)));
                head(&mut child);
            }
            // The body's view starts where its content does, on the pixel
            // egui puts that on, and is `budget` tall on every pass.
            let top = (head_top + head_h).round_to_pixels(ui.pixels_per_point()).round_ui();
            // The scrolled area reaches into the window's padding, where its
            // thumb stands 8 points in from the window's edge, clear of the
            // body, which keeps the inner width.
            let body_rect = Rect::from_min_size(pos2(inner.min.x, top), vec2(inner.width() + BODY_BAR, budget));
            let mut child =
                ui.new_child(UiBuilder::new().id_salt(id.with("body")).max_rect(body_rect).layout(Layout::top_down(Align::Min)));
            let mut scroll = ScrollArea::vertical().id_salt(id.with("scroll")).max_height(budget).auto_shrink([false, true]);
            if opened {
                scroll = scroll.vertical_scroll_offset(0.0);
            } else if let Some(to) = reveal_to {
                scroll = scroll.vertical_scroll_offset(to.max(0.0));
            }
            let out = scroll.show(&mut child, |ui| {
                ui.set_max_width(inner.width());
                // The view ends between the rows the last pass laid out,
                // over the top of a row its foot would cut, and starts
                // between them, under the foot of one its top would.
                let origin = ui.max_rect().min.y;
                let full = ui.clip_rect();
                let offset = full.min.y - origin;
                let end = row_end(&rows, offset, full.height());
                let start = row_start(&rows, offset, end);
                let view = Rect::from_min_max(pos2(full.min.x, (origin + start).max(full.min.y)), pos2(full.max.x, (origin + end).min(full.max.y)));
                ui.set_clip_rect(view);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(id.with("view"), BodyView { origin, view, full: full.height(), opened });
                    d.insert_temp(laying_key(), Laying { id, origin, clip: view });
                    d.remove_temp::<Vec<Rangef>>(id.with("rows-now"));
                });
                // The body laid out in a room exactly as tall as its view.
                // egui rounds the scrolled rect it hands the body to pixels
                // at its top and its bottom apart, so that rect's height
                // moves by up to a pixel with where the window stands and
                // how far the body is scrolled.
                let room = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), budget));
                let said = ui.scope_builder(UiBuilder::new().max_rect(room), body).inner;
                ui.ctx().data_mut(|d| d.remove::<Laying>(laying_key()));
                (said, offset, full.height(), (start, end))
            });
            // The pinned foot right under the body's view, the body's width.
            let shown_h = out.content_size.y.min(budget);
            let (mut said, offset, full_h, ends) = out.inner;
            if foot_h > 0.0 {
                let room = Rect::from_min_size(pos2(inner.min.x, top + shown_h), vec2(inner.width(), foot_h));
                let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("pinned")).max_rect(room).layout(Layout::top_down(Align::Min)));
                foot(&mut child, &mut said);
            }
            // How low a list that hangs over the body may reach: over a
            // pinned foot, else inside the window's padding.
            let floor = if foot_h > 0.0 { top + shown_h } else { inner.max.y };
            ui.ctx().data_mut(|d| d.insert_temp(id.with("hang-floor"), floor));
            let wanted = fixed + head_h + shown_h + foot_h;
            (closed, said, wanted.min(max_h), (offset, full_h, ends))
        });
        let (closed, inner, wanted, (offset, full_h, (start, end))) = shown.inner;
        // The rows this pass laid out: where the view would start or end
        // elsewhere over them than it did over the last pass's, the pass
        // runs again.
        let laid: Vec<Rangef> = ctx.data_mut(|d| d.remove_temp(id.with("rows-now"))).unwrap_or_default();
        let laid_end = row_end(&laid, offset, full_h);
        let moved = (laid_end - end).abs() > 0.01 || (row_start(&laid, offset, laid_end) - start).abs() > 0.01;
        ctx.data_mut(|d| d.insert_temp(id.with("rows"), laid));
        if moved {
            ctx.request_discard("a modal's view ends between its body's rows");
            if !ctx.will_discard() {
                ctx.request_repaint();
            }
        }
        if known.is_none_or(|h| (h - wanted).abs() > 0.5) {
            ctx.data_mut(|d| d.insert_temp(size_key, wanted));
            ctx.request_discard("a modal took its body's height");
        }
        ModalShown { closed, inner, window }
    }
}

/// Where a body's view scrolled down to show a control from `top` to its
/// foot starts, its view's top at least at `low` (where the control's foot
/// meets the view's): the highest top of the body's `rows` from there that
/// still shows the control whole — so no row is torn over it — else, where
/// the body says of no row there (rows it sets at places of its own, the
/// Users room's grant), `low` itself, the control's foot on the view's, so
/// the view moves just as far as it must and never a page at a step; and
/// the control's own top where it is taller than the view.
fn row_top(rows: &[Rangef], low: f32, top: f32) -> f32 {
    let t = rows.iter().map(|r| r.min).filter(|t| *t >= low - 0.01 && *t <= top + 0.01).fold(f32::INFINITY, f32::min);
    if t.is_finite() { t } else { low.min(top) }
}

/// How low a list that hangs over the modal `modal`'s body may reach, as
/// the modal stood when it was last shown (this pass, for a list drawn
/// after it): over its pinned foot, else inside its window's padding
/// ([`hung_over`] holds its list to it). None before it was ever shown.
pub(crate) fn hung_floor(ui: &Ui, modal: Id) -> Option<f32> {
    ui.ctx().data(|d| d.get_temp(modal.with("hang-floor")))
}

/// How wide a [`Dialog`] wants to be to hold a body `body_w` points wide
/// and `title` on one line beside its close: the narrowest window a list of
/// names and its title stand whole in (the wizard's language list).
pub(crate) fn dialog_width(ui: &Ui, title: &str, body_w: f32) -> f32 {
    body_w.max(width_of(ui, title, strong(16.0)) + CLOSE_ROOM) + 2.0 * MODAL_PAD
}

/// A warning gate's window, every room's: room for the longest of their
/// sentences to break into whole lines. Then the room between its
/// sentences, and over its answers.
pub(crate) const GATE_W: f32 = 600.0;
pub(crate) const GATE_APART: f32 = 6.0;
pub(crate) const GATE_OVER_FOOT: f32 = 20.0;

/// A warning gate over `over`, as the cells draw every one and every room
/// draws it alike: a [`Dialog`] in the warning's gold with no close,
/// [`GATE_W`] wide, asking `title`; its `sentences` (each a [`Para`]: its
/// colour, a list's lead) 6 points apart; and 20 points under them its
/// foot, `answers` the safe choice lit and then the one that goes through,
/// buttons 0 and 1 of `id.with("foot")`, side by side at its right, or,
/// where the two will not fit, the one that goes through on a row of its
/// own above the safe one, as the cells move their confirmation up
/// ([`foot`]). Its answers say no row of the body's, as the MP3 tab's
/// gates' ([`answers`]): a gate is there to be answered, so the view never
/// ends over them and hides them. Esc keeps, as the room's keys have it.
/// How a click answered it, its `inner`: `Some(true)` goes through,
/// `Some(false)` keeps.
pub(crate) fn gate(ui: &Ui, id: Id, over: Rect, title: &str, sentences: Vec<Para>, answers: [&str; 2], pal: &Pal) -> ModalShown<Option<bool>> {
    let shown = Dialog::new(id, over, GATE_W, title).gate(pal).show(ui, pal, |ui| {
        for (k, sentence) in sentences.into_iter().enumerate() {
            if k > 0 {
                ui.add_space(GATE_APART);
            }
            sentence.show(ui);
        }
        ui.add_space(GATE_OVER_FOOT);
        let [keep, go] = answers;
        let buttons = [(keep, true), (go, false)];
        let w = ui.available_width();
        let (_, h) = foot_rects(ui, &[], &buttons, w);
        let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        foot_at(ui, id.with("foot"), row, &[], &buttons, None, pal)
    });
    ModalShown { closed: shown.closed, inner: shown.inner.map(|k| k == 1), window: shown.window }
}

/// The keyboard's control in the body of the modal `modal` at `rect`,
/// brought just into the body's view, at once, on the pass the keyboard
/// moved to it (`at`, the page's own number for it: a field's, a list's
/// cursor) or the modal came up or changed height — never after, so the
/// wheel keeps the body where it puts it. The move lands within the frame:
/// the pass runs again with the body where it goes, or where egui runs no
/// more passes this frame, the next frame is asked for. A control under
/// the view comes in with the view's top on a row's top, its foot ending
/// between rows ([`Dialog`]), so the move tears no row at either end; in a
/// body that says of no row there ([`body_row`]), with its foot on the
/// view's foot.
pub(crate) fn reveal(ui: &Ui, modal: Id, at: usize, rect: Rect) {
    let ctx = ui.ctx();
    let Some(body) = ctx.data(|d| d.get_temp::<BodyView>(modal.with("view"))) else { return };
    let h = body.full;
    let key = modal.with("revealed");
    let last: Option<(usize, f32)> = ctx.data(|d| d.get_temp(key));
    ctx.data_mut(|d| d.insert_temp(key, (at, h)));
    if !body.opened && last.is_some_and(|(was, h_was)| was == at && (h_was - h).abs() < 0.5) {
        return;
    }
    let offset = body.view.min.y - body.origin;
    // In view is over where the view ends between rows, not its full foot.
    let end = body.view.max.y - body.origin;
    let (top, bottom) = (rect.min.y - body.origin, rect.max.y - body.origin);
    let down = if top < offset {
        false
    } else if bottom > end + 0.01 {
        true
    } else {
        return;
    };
    ctx.data_mut(|d| d.insert_temp(modal.with("reveal-to"), (top, bottom, down)));
    ctx.request_discard("a modal brought its keyboard's control into view");
    if !ctx.will_discard() {
        ctx.request_repaint();
    }
}

/// The keyboard's control in the modal `modal` that stands outside its
/// body's view, always in sight (a button of its pinned foot), by
/// [`reveal`]'s number for it, `at`: nothing is brought into view, but the
/// keyboard is noted there as [`reveal`] notes it, so the control in the
/// body the keys go to next is a move and comes into view, wherever the
/// wheel left the body meanwhile.
pub(crate) fn reveal_pinned(ui: &Ui, modal: Id, at: usize) {
    let ctx = ui.ctx();
    let Some(body) = ctx.data(|d| d.get_temp::<BodyView>(modal.with("view"))) else { return };
    ctx.data_mut(|d| d.insert_temp(modal.with("revealed"), (at, body.full)));
}

// ── Pictures, steps and a button at rest ─────────────────────────────────
//
// What the setup wizard's frame needed first (src/setup/egui_view.rs) and
// nothing of which is the wizard's own: a picture made into a texture once
// and drawn whole, a row of LEDs that says which step a page is at, and a
// form's button that cannot be pressed yet.

/// A picture as egui holds it, made once under `id` and kept in egui's
/// memory: `make` is asked for its pixels only when nothing is kept under
/// `id` yet or `key` (what the picture is of) has changed, so a page drawn
/// every frame uploads it once, and a new picture under the same id lets
/// the old texture go. A picture `make` cannot give is kept as none, and
/// not asked for again until `key` changes. `crisp` samples it by nearest
/// neighbour, so a code's modules stay square at any scale; else it is
/// smoothed.
pub(crate) fn texture(
    ctx: &egui::Context,
    id: Id,
    key: u64,
    crisp: bool,
    make: impl FnOnce() -> Option<egui::ColorImage>,
) -> Option<egui::TextureHandle> {
    let kept: Option<KeptTexture> = ctx.data(|d| d.get_temp(id));
    if let Some((was, handle)) = kept
        && was == key
    {
        return handle;
    }
    let handle = make().map(|image| ctx.load_texture(format!("picture {id:?}"), image, sampling(crisp)));
    ctx.data_mut(|d| d.insert_temp(id, (key, handle.clone())));
    handle
}

/// What [`texture`] keeps under an id: the key of what it is of, and the
/// texture, or that there is none to make.
type KeptTexture = (u64, Option<egui::TextureHandle>);

/// How a picture is sampled: by nearest neighbour while `crisp`, else
/// smoothed.
pub(crate) fn sampling(crisp: bool) -> egui::TextureOptions {
    if crisp { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR }
}

/// The texture kept under `id` while it is of `key`, for one that may be
/// made elsewhere ([`keep_texture`]): nothing is made here.
pub(crate) fn kept_texture(ctx: &egui::Context, id: Id, key: u64) -> Option<egui::TextureHandle> {
    let kept: Option<KeptTexture> = ctx.data(|d| d.get_temp(id));
    kept.filter(|(was, _)| *was == key).and_then(|(_, handle)| handle)
}

/// `handle`, made elsewhere, kept under `id` as the picture of `key`, in
/// the place of what was there, as [`texture`] keeps one it made.
pub(crate) fn keep_texture(ctx: &egui::Context, id: Id, key: u64, handle: &egui::TextureHandle) {
    let kept: KeptTexture = (key, Some(handle.clone()));
    ctx.data_mut(|d| d.insert_temp(id, kept));
}

/// What is kept under `id` let go: a slot that is drawn no more would hold
/// its texture for good otherwise.
pub(crate) fn let_texture_go(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<KeptTexture>(id));
}

/// `texture` drawn whole in `rect`: as large as fits with its shape kept,
/// centred in it, never cropped and never stretched, laid over what is
/// under it with its own alpha. Returns where it was drawn.
pub(crate) fn picture(ui: &Ui, rect: Rect, texture: &egui::TextureHandle) -> Rect {
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 || !rect.is_positive() {
        return Rect::from_center_size(rect.center(), Vec2::ZERO);
    }
    let k = (rect.width() / size.x).min(rect.height() / size.y);
    let at = Rect::from_center_size(rect.center(), size * k);
    ui.painter().image(texture.id(), at, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    at
}

/// The room between a step line's LEDs.
const STEP_GAP: f32 = 4.0;

/// Which step a page is at, as a row of `total` [`led`]s [`STEP_GAP`]
/// points apart that ends at `right`, their middles on `mid`: the steps
/// before `at` (counted from 1) lit in the ok green, `at` in the accent,
/// the steps after it unlit. Returns where it was drawn.
pub(crate) fn step_leds(ui: &Ui, right: f32, mid: f32, at: usize, total: usize, pal: &Pal) -> Rect {
    let w = total as f32 * 6.0 + total.saturating_sub(1) as f32 * STEP_GAP;
    let left = right - w;
    for k in 0..total {
        let step = k + 1;
        let color = match step.cmp(&at) {
            std::cmp::Ordering::Less => pal.ok,
            std::cmp::Ordering::Equal => pal.accent,
            std::cmp::Ordering::Greater => pal.unlit,
        };
        led(ui, pos2(left + 3.0 + k as f32 * (6.0 + STEP_GAP), mid), color);
    }
    Rect::from_min_max(pos2(left, mid - 3.0), pos2(right, mid + 3.0))
}

/// A form's button that cannot be pressed now (the canvas's dead primary):
/// `label` [`bare`] in dim capitals on the panel's fill inside an edge
/// hairline, with no hover look, no hand and no click. Its response senses
/// the pointer only for the tooltip that says why, the one tooltip a
/// disabled control keeps.
pub(crate) fn form_button_off(ui: &Ui, id: Id, rect: Rect, label: &str, pal: &Pal) -> Response {
    let response = ui.interact(rect, id, Sense::hover());
    ui.painter().rect_filled(rect, square(), pal.panel);
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge), StrokeKind::Inside);
    caps(ui, rect.center(), bare(label), FORM_BUTTON_SIZE, pal.dim, rect.width(), Align2::CENTER_CENTER);
    response
}

// ── Cards, headings and pictures halved ──────────────────────────────────
//
// What the setup wizard's screens drew first (src/setup/egui_view/) and
// share, or that no page owns: a card's ground and a card that is one
// link, a button that is only its words, a page's heading and its body
// scrolled to the keyboard's control, a chip that opens a list, a sentence
// hung beside its mark, and a picture halved for drawing small.

/// A card's ground at `rect`, as every card that takes a click wears it:
/// the panel's fill in an edge hairline at rest, raised with its edge
/// brightened to the dim under the pointer, and the keyboard's look while
/// `focused` (the raised fill and the accent's ring), which wins over the
/// pointer's, as the kit's list rows have it.
fn card_ground(ui: &Ui, rect: Rect, hovered: bool, focused: bool, pal: &Pal) {
    if focused {
        cursor_look(ui, rect, pal);
        return;
    }
    ui.painter().rect_filled(rect, square(), if hovered { pal.raised } else { pal.panel });
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, if hovered { pal.dim } else { pal.edge }), StrokeKind::Inside);
}

/// A link's room inside its card: its words 18 points in.
const LINK_PAD: f32 = 18.0;

/// A card that is one link at `rect` (the wizard's Done: the stores and
/// the admin panel), on a [`card_ground`], the keyboard's look while
/// `focused`: `label` in the semibold text colour [`LINK_PAD`] in, cut with
/// an ellipsis, never changing colour. The whole card takes the click, with
/// the hand.
pub(crate) fn link_card(ui: &Ui, id: Id, rect: Rect, label: &str, focused: bool, pal: &Pal) -> Response {
    let response = hand(ui.interact(rect, id, Sense::click()));
    card_ground(ui, rect, response.hovered(), focused, pal);
    let room = (rect.width() - 2.0 * LINK_PAD).max(1.0);
    text(ui, pos2(rect.min.x + LINK_PAD, rect.center().y), label, strong(14.0), pal.text, room, Align2::LEFT_CENTER);
    response
}

/// A [`quiet_button`]'s words.
const QUIET_SIZE: f32 = 13.0;

/// A button that is only its words (the canvas's QUIET BUTTON, the cells'
/// one-row text button), their left middle at `at`: `label` in the
/// 13-point dim with no frame and no fill, cut with an ellipsis at `max_w`,
/// on a target as wide as the words (no wider than `max_w`) and [`HIT`]
/// tall; under the pointer the words in the text colour and the hand.
pub(crate) fn quiet_button(ui: &Ui, id: Id, at: Pos2, label: &str, max_w: f32, pal: &Pal) -> Response {
    let rect = quiet_rect(ui, at, label, QUIET_SIZE, HIT, max_w);
    let response = hand(ui.interact(rect, id, Sense::click()));
    quiet_look(ui, at, label, QUIET_SIZE, max_w, response.hovered(), pal);
    response
}

/// The target of quiet words `size` points, their left middle at `at`: as
/// wide as `label`, no wider than `max_w`, and `h` tall.
pub(crate) fn quiet_rect(ui: &Ui, at: Pos2, label: &str, size: f32, h: f32, max_w: f32) -> Rect {
    let w = width_of(ui, label, body(size)).min(max_w).max(8.0);
    Rect::from_min_size(pos2(at.x, at.y - h / 2.0), vec2(w, h))
}

/// The look of quiet words `size` points ([`quiet_button`]'s are 13), paint
/// only: `label` dim from `at`, its left middle, cut with an ellipsis at
/// `max_w`, in the text colour while `hot`.
pub(crate) fn quiet_look(ui: &Ui, at: Pos2, label: &str, size: f32, max_w: f32, hot: bool, pal: &Pal) {
    let ink = if hot { pal.text } else { pal.dim };
    text(ui, at, label, body(size), ink, max_w.max(1.0), Align2::LEFT_CENTER);
}

/// A page's heading, as the wizard's boards set it: the title's 28-point
/// row, 6 points, the subtitle's 18-point row, and the 24 before the first
/// control: [`HEADING_H`] in all.
const HEADING_TITLE: f32 = 28.0;
const HEADING_SUB_GAP: f32 = 6.0;
const HEADING_SUB: f32 = 18.0;
const HEADING_GAP: f32 = 24.0;
pub(crate) const HEADING_H: f32 = HEADING_TITLE + HEADING_SUB_GAP + HEADING_SUB + HEADING_GAP;

/// A page's heading, rows of the layout the column wide: `title` in the
/// 22-point semibold, `subtitle` dim under it, each cut with an ellipsis
/// where it runs long, then the room before the first control
/// ([`HEADING_H`] in all).
pub(crate) fn heading(ui: &mut Ui, title: &str, subtitle: &str, pal: &Pal) {
    line(ui, HEADING_TITLE, title, strong(22.0), pal.text);
    ui.add_space(HEADING_SUB_GAP);
    line(ui, HEADING_SUB, subtitle, body(14.0), pal.dim);
    ui.add_space(HEADING_GAP);
}

/// A page's body `body_h` points tall, laid out by `add` in `ui`, its
/// column: whole where the column has the room, else scrolled by the wheel
/// under egui's thumb, its rows [`BAR_ROOM`] short of the column's right
/// edge, where the thumb stands. The keyboard's control, `keep` (the page's
/// number for it and where it runs down the body), is brought just into
/// view on the pass the keyboard moved to it, the body came up or the
/// column changed height, and never after, so the wheel keeps the body
/// where it puts it ([`reveal`] does the same in a modal's body).
pub(crate) fn scrolled<R>(ui: &mut Ui, id: Id, body_h: f32, keep: Option<(usize, Rangef)>, add: impl FnOnce(&mut Ui) -> R) -> R {
    let view_h = ui.available_height().max(0.0);
    let overflows = body_h > view_h + 0.5;
    let memory = id.with("view");
    let now = ui.ctx().cumulative_pass_nr();
    let (last_pass, last_keep, last_h, last_offset): (u64, Option<usize>, f32, f32) =
        ui.ctx().data(|d| d.get_temp(memory)).unwrap_or((0, None, 0.0, 0.0));
    // Up on this pass when it was not drawn on the last: from its top.
    let fresh = last_pass + 1 != now;
    let bring = keep.filter(|(at, _)| fresh || last_keep != Some(*at) || (last_h - view_h).abs() > 0.5);
    let (offset, moved) = kept_offset(fresh, last_offset, bring.map(|(_, run)| run), view_h);
    let mut scroll = ScrollArea::vertical().id_salt(id).auto_shrink([false, false]);
    if moved {
        scroll = scroll.vertical_scroll_offset(offset.max(0.0));
    }
    let output = scroll.show(ui, |ui| {
        // The rows stand where `keep` says, whatever egui's spacing: a
        // context's first pass lays out in its default (the kit styles it
        // during that pass), which sets rows 3 points apart.
        ui.spacing_mut().item_spacing.y = 0.0;
        if overflows {
            ui.set_max_width((ui.available_width() - BAR_ROOM).max(1.0));
        }
        add(ui)
    });
    let state = (now, keep.map(|(at, _)| at), view_h, output.state.offset.y);
    ui.ctx().data_mut(|d| d.insert_temp(memory, state));
    output.inner
}

/// Where a [`scrolled`] body's view stands, `view_h` tall, and whether it
/// moved: from its top when `fresh`, else where it was (`last`); and with
/// `bring` (where the control to bring in runs down the body) just far
/// enough to show it, its top where it is taller than the view.
fn kept_offset(fresh: bool, last: f32, bring: Option<Rangef>, view_h: f32) -> (f32, bool) {
    let (mut offset, mut moved) = if fresh { (0.0, true) } else { (last, false) };
    if let Some(run) = bring {
        if run.min < offset {
            (offset, moved) = (run.min, true);
        } else if run.max > offset + view_h {
            (offset, moved) = ((run.max - view_h).min(run.min), true);
        }
    }
    (offset, moved)
}

/// A chip that opens a list (the wizard's language), its left middle at
/// `at`: the chevron and `words` in a box [`HIT`] tall on the panel's fill
/// inside an edge hairline, raised under the pointer with its words in the
/// text colour and the hand; as wide as its words ([`select_chip_width`]).
pub(crate) fn select_chip(ui: &Ui, id: Id, at: Pos2, words: &str, pal: &Pal) -> Response {
    let rect = select_chip_rect(ui, at, words);
    let response = hand(ui.interact(rect, id, Sense::click()));
    select_chip_look(ui, rect, words, response.hovered(), false, pal);
    response
}

/// How wide [`select_chip`] draws `words`: 10 points, the chevron's 12, 8,
/// the words, and 10.
pub(crate) fn select_chip_width(ui: &Ui, words: &str) -> f32 {
    10.0 + 12.0 + 8.0 + width_of(ui, words, body(13.0)) + 10.0
}

/// The box of a [`select_chip`] of `words`, its left middle at `at`.
pub(crate) fn select_chip_rect(ui: &Ui, at: Pos2, words: &str) -> Rect {
    Rect::from_min_size(pos2(at.x, at.y - HIT / 2.0), vec2(select_chip_width(ui, words), HIT))
}

/// How near a lit [`select_chip_look`]'s words come to its right edge.
const CHIP_LIT_END: f32 = 2.0;

/// A [`select_chip`]'s look in `rect`, its box ([`select_chip_rect`]), paint
/// only: the pointer's while `hot`; while `lit` (its list hangs) its words
/// in the accent's semibold, under the pointer or not, as a [`select_box`]'s
/// are. The box is as wide as the words at rest, so a chip keeps its place
/// as its list opens: the wider face takes of the room after them, and is
/// cut with an ellipsis short of the box's edge.
pub(crate) fn select_chip_look(ui: &Ui, rect: Rect, words: &str, hot: bool, lit: bool, pal: &Pal) {
    ui.painter().rect_filled(rect, square(), if hot { pal.raised } else { pal.panel });
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge), StrokeKind::Inside);
    let ink = if hot { pal.text } else { pal.soft };
    let mid = rect.center().y;
    chevron(ui, pos2(rect.min.x + 16.0, mid), ink, false);
    let at = pos2(rect.min.x + 30.0, mid);
    if lit {
        let room = (rect.max.x - CHIP_LIT_END - at.x).max(1.0);
        text(ui, at, words, strong(13.0), pal.accent, room, Align2::LEFT_CENTER);
    } else {
        text(ui, at, words, body(13.0), ink, select_chip_width(ui, words), Align2::LEFT_CENTER);
    }
}

/// The mark a sentence of a list is led by in the languages' own words: an
/// upside's. A downside is a warning, and its mark is put on as it is drawn
/// ([`Para::warned_listed`]).
const LIST_MARK: &str = "+";

impl Para {
    /// A sentence of a gate's or a form's in `font` and `color`: one the
    /// cells lead with a "+" and a space hangs its lines beside the mark,
    /// as a list item does ([`Para::lead`]), the mark in the line's colour;
    /// any other is set as it is.
    pub(crate) fn listed(s: &str, font: FontId, color: Color32) -> Para {
        match s.split_once(' ') {
            Some((LIST_MARK, rest)) => Para::new(rest.trim_start(), font, color).lead(LIST_MARK),
            _ => Para::new(s, font, color),
        }
    }

    /// A warning among such sentences: its "!", narrower than their "+",
    /// stands in the middle of their marks' column, and its words start
    /// where theirs do, so the list has one edge ([`Para::warned`] is a
    /// warning's anywhere else).
    pub(crate) fn warned_listed(s: &str, font: FontId, color: Color32) -> Para {
        Para { lead: Some(Leading::Listed(font.clone())), ..Para::new(s, font, color) }
    }
}

/// How many times a picture `size` pixels is halved ([`halved`]) to be
/// drawn whole in `band` at `ppp` pixels a point: as often as leaves it at
/// most twice the pixels it is drawn at, and never once where it is drawn
/// at its own size or larger. The window's textures have no mipmaps, and
/// one sampled at under half its size skips texels (covers.rs fits a cover
/// down for the same reason): a wordmark's thin strokes would go.
pub(crate) fn halvings(size: Vec2, band: Rect, ppp: f32) -> u32 {
    let drawn = size.x * (band.width() / size.x).min(band.height() / size.y) * ppp;
    (size.x / drawn.max(1.0)).log2().floor().clamp(0.0, 8.0) as u32
}

/// `image` at half its size, each texel the mean of the (premultiplied)
/// two by two under it, so the clear pixels round a stroke lend its edges
/// none of their colour (a mipmap's level, made by hand): an odd last row
/// or column is left out, as a mipmap's level leaves it, and a side one
/// texel long is kept.
pub(crate) fn halved(image: &egui::ColorImage) -> egui::ColorImage {
    let [w, h] = image.size;
    let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
    let at = |x: usize, y: usize| image.pixels[y.min(h - 1) * w + x.min(w - 1)].to_array();
    let mut pixels = Vec::with_capacity(hw * hh);
    for y in 0..hh {
        for x in 0..hw {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                for (s, v) in sum.iter_mut().zip(at(2 * x + dx, 2 * y + dy)) {
                    *s += u32::from(v);
                }
            }
            let [r, g, b, a] = sum.map(|s| ((s + 2) / 4) as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    egui::ColorImage::new([hw, hh], pixels)
}

// ── Figures, text buttons, the tall primary and a share's meter ──────────
//
// What the MP3 Player tab's egui frame needed first (src/device/page/
// egui_view.rs) and nothing of which is the tab's own: a sentence's
// figures found and set in the monospace, a button that is only its words
// with the mark a door wears, the page's one tall act, and an LED row lit
// for a share the way the cells fill their bar.

/// Where the figure in `word` runs, if it holds one: from its first letter
/// or digit (or a `/`), the letters and digits and the marks that join a
/// figure's parts (`.,:-+_/`), less the marks it ends on (a sentence's
/// full stop) — when that run starts with a digit (`21.4`, `1,284`,
/// `14:03`, a serial, and a percentage with its sign, `62%`), is a version
/// (`v0.14.0`, `v0.14.0-5-g4e94418`), is a hex string of six or more with
/// a digit in it (an ELF), or is one of `also` (a port's name or a file's,
/// which no rule can tell from a word), matched whole. Any other run that
/// starts with a digit ends before a point a letter follows: a file named
/// for its number keeps its extension in the words' face (`12.flac`'s
/// figure is its `12`), unless `also` names it.
fn figure_span(word: &str, also: &[&str]) -> Option<Range<usize>> {
    let start = word.find(|c: char| c.is_ascii_alphanumeric() || c == '/')?;
    let joins = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | ':' | '-' | '+' | '_' | '/');
    let len = word[start..].find(|c: char| !joins(c)).unwrap_or(word.len() - start);
    let whole = word[start..start + len].trim_end_matches(['.', ',', ':', '-']);
    if !whole.is_empty() && also.contains(&whole) {
        return Some(start..start + whole.len());
    }
    let mut core = whole;
    if core.starts_with(|c: char| c.is_ascii_digit())
        && let Some(at) = core.as_bytes().windows(2).position(|pair| pair[0] == b'.' && pair[1].is_ascii_alphabetic())
    {
        core = &core[..at];
    }
    let mut chars = core.chars();
    let first = chars.next()?;
    let digit = first.is_ascii_digit();
    let version = first == 'v' && chars.next().is_some_and(|c| c.is_ascii_digit());
    let hex = core.len() >= 6 && core.chars().all(|c| c.is_ascii_hexdigit()) && core.chars().any(|c| c.is_ascii_digit());
    let end = start + core.len();
    let end = if digit && word[end..].starts_with('%') { end + 1 } else { end };
    (digit || version || hex).then(|| start..end)
}

/// `s` as runs in `font` and `color`, each figure in it ([`figure_span`]:
/// a size, a version, a count, a time, a serial, a port or a file named in
/// `also`) set in `figure` instead, as the canvas sets a page's figures in
/// the grid's monospace inside its sentences. The words between keep their
/// spaces, so the line says what the cells say.
pub(crate) fn figured(s: &str, also: &[&str], font: FontId, figure: FontId, color: Color32) -> Vec<Run> {
    let mut parts: Vec<Run> = Vec::new();
    let mut plain = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        let lead = rest.len() - rest.trim_start().len();
        plain.push_str(&rest[..lead]);
        rest = &rest[lead..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        match figure_span(word, also) {
            Some(span) => {
                plain.push_str(&word[..span.start]);
                if !plain.is_empty() {
                    parts.push((std::mem::take(&mut plain), font.clone(), color));
                }
                parts.push((word[span.clone()].to_string(), figure.clone(), color));
                plain.push_str(&word[span.end..]);
            }
            None => plain.push_str(word),
        }
        rest = &rest[end..];
    }
    if !plain.is_empty() {
        parts.push((plain, font, color));
    }
    parts
}

/// What leads a [`text_button`]'s words, 8 points before them: the kit's
/// [`pointer`] (the cells' ▸, a door shut) or its [`arrow`] down (their ▾,
/// the door open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lead {
    Shut,
    Open,
}

/// A [`text_button`]'s height, its words' size, and the room its lead
/// takes: the mark's 8 points and the 8 after it.
pub(crate) const TEXT_BUTTON_H: f32 = HIT;
pub(crate) const TEXT_BUTTON_SIZE: f32 = 13.5;
const LEAD_W: f32 = 16.0;

/// How wide [`text_button`] draws `words` led by `lead`, in the semibold it
/// wears under the pointer, the widest it gets.
pub(crate) fn text_button_width(ui: &Ui, words: &str, lead: Option<Lead>, also: &[&str]) -> f32 {
    text_button_width_sized(ui, words, lead, also, TEXT_BUTTON_SIZE)
}

/// How wide [`text_button_sized`] draws `words` at `size`.
pub(crate) fn text_button_width_sized(ui: &Ui, words: &str, lead: Option<Lead>, also: &[&str], size: f32) -> f32 {
    let lead_w = if lead.is_some() { LEAD_W } else { 0.0 };
    lead_w + runs_width(ui, &figured(words, also, strong(size), mono(12.5), Color32::WHITE))
}

/// A button that is only its words, the canvas's TEXT BUTTON (a door, a
/// link that acts), its left middle at `at`: `words` dim with no frame and
/// no fill, their figures in the monospace ([`figured`], `also` among
/// them), led by `lead`; in the text colour and the semibold under the
/// pointer, with the hand. Its target is as wide as it draws, no wider
/// than `max_w`, where its words are cut with an ellipsis, and
/// [`TEXT_BUTTON_H`] tall. Not `live`, it is drawn at rest and senses the
/// pointer for nothing but a hover no look answers: something lies over
/// it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_button(
    ui: &Ui,
    id: Id,
    at: Pos2,
    words: &str,
    lead: Option<Lead>,
    also: &[&str],
    max_w: f32,
    live: bool,
    pal: &Pal,
) -> Response {
    text_button_sized(ui, id, at, words, lead, also, max_w, live, pal, TEXT_BUTTON_SIZE)
}

/// A [`text_button`] whose words are `size` points rather than the card's
/// 13.5 (its figures stay the card's 12.5): one that shares a slot with
/// plain words of that size, as Update all shares the MP3 tab's row's right
/// edge with its counts at 13.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_button_sized(
    ui: &Ui,
    id: Id,
    at: Pos2,
    words: &str,
    lead: Option<Lead>,
    also: &[&str],
    max_w: f32,
    live: bool,
    pal: &Pal,
    size: f32,
) -> Response {
    text_button_in(ui, id, at, words, lead, also, max_w, live, false, pal, size)
}

/// A [`text_button`] that wears the keyboard's look while `focused` (the
/// chooser the keys are on, the MP3 tab's Advanced sheet's, as the cells
/// light it): its words in the accent and the semibold, the pointer's look
/// winning over it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_button_keyed(ui: &Ui, id: Id, at: Pos2, words: &str, also: &[&str], max_w: f32, focused: bool, pal: &Pal) -> Response {
    text_button_in(ui, id, at, words, None, also, max_w, true, focused, pal, TEXT_BUTTON_SIZE)
}

#[allow(clippy::too_many_arguments)]
fn text_button_in(
    ui: &Ui,
    id: Id,
    at: Pos2,
    words: &str,
    lead: Option<Lead>,
    also: &[&str],
    max_w: f32,
    live: bool,
    focused: bool,
    pal: &Pal,
    size: f32,
) -> Response {
    let w = text_button_width_sized(ui, words, lead, also, size).min(max_w).max(8.0);
    let rect = Rect::from_min_size(pos2(at.x, at.y - TEXT_BUTTON_H / 2.0), vec2(w, TEXT_BUTTON_H));
    let response = if live { hand(ui.interact(rect, id, Sense::click())) } else { ui.interact(rect, id, Sense::hover()) };
    let hot = live && response.hovered();
    let ink = match (hot, focused) {
        (true, _) => pal.text,
        (false, true) => pal.accent,
        (false, false) => pal.dim,
    };
    let font = if hot || focused { strong(size) } else { body(size) };
    let mut x = at.x;
    match lead {
        // The pointer's 6 points and the arrow's 8 each stand at the lead's
        // left, its middle on the words' small letters.
        Some(Lead::Shut) => pointer(ui, pos2(x + 2.5, led_mid(ui, at.y, &font, false)), ink),
        Some(Lead::Open) => arrow(ui, pos2(x + 4.0, led_mid(ui, at.y, &font, false)), ink, true),
        None => {}
    }
    if lead.is_some() {
        x += LEAD_W;
    }
    let room = (at.x + max_w - x).max(1.0);
    runs(ui, pos2(x, at.y), &figured(words, also, font, mono(12.5), ink), room, Align2::LEFT_CENTER);
    response
}

/// The tall primary's height, its capitals' size, the room either side of
/// its words, and the pointer's room after them: its 6 points and the 10
/// before it.
pub(crate) const TALL_H: f32 = 44.0;
const TALL_SIZE: f32 = 12.5;
const TALL_PAD: f32 = 22.0;
const TALL_MARK: f32 = 16.0;

/// How wide [`tall_button`] wants to be for `label`, with its pointer
/// while `enabled`.
pub(crate) fn tall_button_width(ui: &Ui, label: &str, enabled: bool) -> f32 {
    caps_width(ui, bare(label), TALL_SIZE) + 2.0 * TALL_PAD + if enabled { TALL_MARK } else { 0.0 }
}

/// A page's one act at `rect`, the canvas's TALL PRIMARY: a 1-point accent
/// frame with no fill, `label` [`bare`] in accent capitals and the kit's
/// [`pointer`] after them, the frame, the words and the pointer heating to
/// the hot accent under the pointer, with the hand. Not `enabled` (its act
/// waits on another): the frame and the words dim, no pointer, no hand and
/// no click — its response senses the pointer only for the tooltip that
/// says why. Not `live`, it is drawn at rest and takes nothing: something
/// lies over it.
pub(crate) fn tall_button(ui: &Ui, id: Id, rect: Rect, label: &str, enabled: bool, live: bool, pal: &Pal) -> Response {
    let acts = enabled && live;
    let response = ui.interact(rect, id, if acts { Sense::click() } else { Sense::hover() });
    let response = if acts { hand(response) } else { response };
    tall_button_look(ui, rect, label, enabled, acts && response.hovered(), pal);
    response
}

/// [`tall_button`]'s look at `rect`, paint only: a face senses it through
/// its own gate and says whether the pointer lights it (`hot`), the frame,
/// the words and the pointer heating to the hot accent then.
pub(crate) fn tall_button_look(ui: &Ui, rect: Rect, label: &str, enabled: bool, hot: bool, pal: &Pal) {
    let ink = match (enabled, hot) {
        (false, _) => pal.dim,
        (true, true) => pal.accent_hot,
        (true, false) => pal.accent,
    };
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, ink), StrokeKind::Inside);
    let label = bare(label);
    let words = caps_width(ui, label, TALL_SIZE);
    let mark = if enabled { TALL_MARK } else { 0.0 };
    let left = (rect.center().x - (words + mark) / 2.0).max(rect.min.x + 1.0);
    let room = (rect.max.x - left - mark).max(1.0);
    let drawn = caps(ui, pos2(left, rect.center().y), label, TALL_SIZE, ink, room, Align2::LEFT_CENTER);
    if enabled {
        pointer(ui, pos2(drawn.max.x + 10.0 + 2.5, led_mid(ui, rect.center().y, &strong(TALL_SIZE), true)), ink);
    }
}

/// How many of a meter's `count` segments `permille` lights, as the cells
/// fill their bar: the nearest whole segments, one at least for a sliver,
/// and never the last before the whole — a card 99.6% full shows one
/// segment unlit.
pub(crate) fn fill_lit(permille: u32, count: usize) -> usize {
    let count = count as u64;
    let mut lit = (count * u64::from(permille.min(1000)) + 500) / 1000;
    if permille > 0 {
        lit = lit.max(1);
    }
    if permille < 1000 {
        lit = lit.min(count.saturating_sub(1));
    }
    lit as usize
}

/// An LED row across `track` ([`led_row`]'s segments) lit for `permille` of
/// it as [`fill_lit`] counts, in `lit` and `unlit`: the cells' bar in the
/// desk's look.
pub(crate) fn led_fill(ui: &Ui, track: Rect, permille: u32, lit: Color32, unlit: Color32) {
    let count = led_count(track.width());
    led_row(ui, track, fill_lit(permille, count) as f32 / count as f32, lit, unlit);
}

// ── Gates' answers, lists that hang, and a card's frame ──────────────────
//
// What the MP3 Player tab's gates, sheets and cards share (src/device/page/
// egui_view/), and nothing of which is the tab's own: a modal's title and
// its window for a gate that lays its own body out, the keep led back with
// its figures in their own case and a gate's two answers with the go that
// waits on a box, the gate whose body is the page's own, the keyboard's
// ring round a foot's button, a closed list's box and the list that hangs
// from it inside a modal, a list's thumb the wheel moves, a card's
// hairline frame and its head, and prose spaced by its line's height.

/// A modal's title as every modal sets it, set once and drawn where its
/// window says ([`modal_title`]).
pub(crate) struct Title {
    galley: Arc<Galley>,
    line: f32,
    color: Color32,
    /// How tall its rows stand: the title's row, and a line more for each
    /// line it wraps to.
    pub h: f32,
}

/// `title` as a modal's ([`Dialog`]'s, and a gate's that lays its own
/// window out, the MP3 tab's board gate): the 16-point semibold in
/// `color`, wrapped at `w` where it runs long, never cut short of its
/// question but past three lines, its first line standing where a one-line
/// title does.
pub(crate) fn modal_title(ui: &Ui, title: &str, w: f32, color: Color32) -> Title {
    let format = TextFormat { font_id: strong(16.0), color, ..Default::default() };
    let mut job = LayoutJob::single_section(title.to_string(), format);
    job.wrap = TextWrapping { max_width: w.max(1.0), max_rows: 3, break_anywhere: false, overflow_character: Some('…') };
    let galley = ui.painter().layout_job(job);
    let lines = galley.rows.len().max(1);
    let line = galley.size().y / lines as f32;
    Title { galley, line, color, h: TITLE_H + (lines - 1) as f32 * line }
}

impl Title {
    /// Drawn from `at`, its row's top left, its first line centred on the
    /// title's row.
    pub(crate) fn paint(self, ui: &Ui, at: Pos2) {
        ui.painter().galley(pos2(at.x, at.y + TITLE_H / 2.0 - self.line / 2.0), self.galley, self.color);
    }
}

/// A modal's window at `window` over `over`, as [`Dialog`] draws every
/// one: the scrim across `over`, taking every press there outside the
/// window (what is under it is inert), and the window on its ground
/// ([`window_ground`]) in an `edge` hairline (the strong edge, a gate's
/// gold). For a gate that lays its own body out in it. Where a modal of the
/// host's dims the whole window ([`Above::window_dims`]) its scrim is the one
/// that is painted, over this window too: two would show the page darker
/// than the window beside it. What takes the presses stays.
pub(crate) fn modal_window(ui: &mut Ui, over: Rect, window: Rect, edge: Color32, pal: &Pal) {
    let _scrim = ui.allocate_rect(over, Sense::click_and_drag());
    page_scrim(ui, over);
    window_ground(ui, window, edge, pal);
}

/// The paint alone of a page's own scrim across `over` ([`modal_window`]'s),
/// for a modal that takes its presses itself: Stats' question over a play,
/// which a press beside it answers.
pub(crate) fn page_scrim(ui: &Ui, over: Rect) {
    if !above(ui.ctx()).window_dims {
        ui.painter().rect_filled(over, 0.0, SCRIM);
    }
}

/// The ground of a modal's window at `frame`: the canvas's shadow under it
/// ([`lifted`]), the panel's fill and a hairline in `edge` inside it. A page's
/// modal lays it on its own scrim ([`modal_window`]); a window on the
/// chrome's layer on the host's ([`lay`]).
pub(crate) fn window_ground(ui: &Ui, frame: Rect, edge: Color32, pal: &Pal) {
    ground_on(ui.painter(), frame, edge, pal);
}

/// [`window_ground`] through `painter`, whose clip it keeps.
fn ground_on(painter: &egui::Painter, frame: Rect, edge: Color32, pal: &Pal) {
    painter.add(lifted().as_shape(frame, square()));
    painter.rect_filled(frame, square(), pal.panel);
    painter.rect_stroke(frame, square(), Stroke::new(1.0, edge), StrokeKind::Inside);
}

/// The kit's [`pointer`] turned back, centred on `at`: the cells' "◂"
/// before a keep, the way back to what stays.
pub(crate) fn back_pointer(ui: &Ui, at: Pos2, color: Color32) {
    let points = vec![at + vec2(-3.5, 0.0), at + vec2(2.5, -4.0), at + vec2(2.5, 4.0)];
    ui.painter().add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// The room either side of a form button's words, and a keep's lead: the
/// back pointer's 6 points and the 8 after it.
const FORM_PAD: f32 = 18.0;
const KEEP_LEAD: f32 = 14.0;

/// A keep's words as runs, each with whether it is a figure: the words in
/// the form buttons' spaced capitals, a figure among them (a version, a
/// port in `also`) in the monospace in its own case.
fn keep_runs(words: &str, also: &[&str]) -> Vec<(String, bool)> {
    let font = strong(FORM_BUTTON_SIZE);
    figured(words, also, font.clone(), mono(FORM_BUTTON_SIZE), Color32::WHITE).into_iter().map(|(s, f, _)| (s, f != font)).collect()
}

/// How wide a keep's words draw ([`keep_runs`]).
fn keep_words_width(ui: &Ui, words: &str, also: &[&str]) -> f32 {
    let run_w = |(s, figure): &(String, bool)| if *figure { width_of(ui, s, mono(FORM_BUTTON_SIZE)) } else { caps_width(ui, s, FORM_BUTTON_SIZE) };
    keep_runs(words, also).iter().map(run_w).sum()
}

/// How wide [`keep_button`] wants to be for `words`, led back or not.
pub(crate) fn keep_button_width(ui: &Ui, words: &str, lead: bool, also: &[&str]) -> f32 {
    2.0 * FORM_PAD + if lead { KEEP_LEAD } else { 0.0 } + keep_words_width(ui, words, also)
}

/// A gate's safe answer at `rect`, the modal's one lit act, as the MP3
/// tab's boards draw it (KEEP v0.13.0): a form button's accent fill, the
/// hot accent under the pointer, with the hand; on it in the ink on the
/// accent, where `lead` (the cells lead it with "◂"), the [`back_pointer`]
/// 8 points before its words, the words in the form buttons' spaced
/// capitals and their figures in the monospace in their own case, cut at
/// the button's padding. `words` come bare of the cells' arrow.
pub(crate) fn keep_button(ui: &Ui, id: Id, rect: Rect, words: &str, lead: bool, also: &[&str], pal: &Pal) -> Response {
    let response = hand(ui.interact(rect, id, Sense::click()));
    ui.painter().rect_filled(rect, square(), if response.hovered() { pal.accent_hot } else { pal.accent });
    let ink = pal.on_accent;
    let lead_w = if lead { KEEP_LEAD } else { 0.0 };
    let want = lead_w + keep_words_width(ui, words, also);
    let mid = rect.center().y;
    let end = rect.max.x - FORM_PAD;
    let mut x = (rect.center().x - want / 2.0).max(rect.min.x + FORM_PAD);
    if lead {
        // Its point at the lead's left, its middle on the capitals'.
        back_pointer(ui, pos2(x + 3.5, led_mid(ui, mid, &strong(FORM_BUTTON_SIZE), true)), ink);
        x += lead_w;
    }
    for (s, figure) in keep_runs(words, also) {
        let room = end - x;
        if room < 1.0 {
            break;
        }
        let drawn = if figure {
            text(ui, pos2(x, mid), &s, mono(FORM_BUTTON_SIZE), ink, room, Align2::LEFT_CENTER)
        } else {
            caps(ui, pos2(x, mid), &s, FORM_BUTTON_SIZE, ink, room, Align2::LEFT_CENTER)
        };
        x = drawn.max.x;
    }
    response
}

/// A gate's two answers as the cells give them: the safe one, `keep`, its
/// words bare of the cells' "◂" and led back where they had it (`lead`),
/// and the one that goes through, `go` — none while it waits (the stronger
/// gate's, on its box) — the figures among them (`also`: the ports) in the
/// monospace.
#[derive(Clone, Copy)]
pub(crate) struct Answers<'a> {
    pub keep: &'a str,
    pub lead: bool,
    pub go: Option<&'a str>,
    pub also: &'a [&'a str],
}

/// Where a foot `w` wide lays a gate's answers, from its top left, as
/// [`foot_layout`] lays a gate's two: side by side at its end, the go last
/// as the kit's gate has it; where the two will not fit, the go keeps the
/// first row and the keep comes under it, as the cells move their
/// confirmation up. Each answer's rect, the keep's first, and the foot's
/// height.
pub(crate) fn answers_rects(ui: &Ui, a: &Answers, w: f32) -> (Vec<Rect>, f32) {
    let mut wants = vec![keep_button_width(ui, a.keep, a.lead, a.also)];
    wants.extend(a.go.map(|go| form_button_width(ui, go)));
    foot_layout(&[], &wants, w)
}

/// A gate's answers in a foot from `at`, its top left, `w` wide, as
/// [`answers_rects`] lays them: the keep lit ([`keep_button`]) as
/// `id.with(0usize)` and the go as the hairline ([`form_button`]) as
/// `id.with(1usize)`. How a click answered: `Some(true)` goes through,
/// `Some(false)` keeps.
pub(crate) fn answers_at(ui: &Ui, id: Id, at: Pos2, a: &Answers, w: f32, pal: &Pal) -> Option<bool> {
    let (laid, _) = answers_rects(ui, a, w);
    let mut answer = None;
    if keep_button(ui, id.with(0usize), laid[0].translate(at.to_vec2()), a.keep, a.lead, a.also, pal).clicked() {
        answer = Some(false);
    }
    if let (Some(go), Some(rect)) = (a.go, laid.get(1))
        && form_button(ui, id.with(1usize), rect.translate(at.to_vec2()), go, false, pal).clicked()
    {
        answer = Some(true);
    }
    answer
}

/// [`answers_at`] as a row of the layout the column wide. Like the kit's
/// [`gate`]'s, its answers say no row of the body's: a gate is there to be
/// answered, so the view never ends over them and hides them.
pub(crate) fn answers(ui: &mut Ui, id: Id, a: &Answers, pal: &Pal) -> Option<bool> {
    let w = ui.available_width();
    let (_, h) = answers_rects(ui, a, w);
    let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    answers_at(ui, id, row.min, a, w, pal)
}

/// A warning gate whose body is the page's own — the stronger gate's,
/// whose box among its sentences ([`check_line`]) the go waits on, as much
/// as any other — over `over`: a [`Dialog`] in the gate's look, [`GATE_W`]
/// wide, asking `title`, its body back at its top whenever another gate
/// takes its place ([`Dialog::afresh`], by its title); `body` laid out
/// top-down, then [`GATE_OVER_FOOT`] under it the gate's answers `a`
/// ([`answers`], under `id.with("foot")`), the body scrolled where it is
/// taller than `over` allows. Its `inner`: how a click answered
/// (`Some(true)` goes through, `Some(false)` keeps), and what `body`
/// returned.
pub(crate) fn gate_with<R>(ui: &Ui, id: Id, over: Rect, title: &str, a: &Answers, pal: &Pal, body: impl FnOnce(&mut Ui) -> R) -> ModalShown<(Option<bool>, R)> {
    Dialog::new(id, over, GATE_W, title).gate(pal).afresh(title).show(ui, pal, |ui| {
        let inner = body(ui);
        ui.add_space(GATE_OVER_FOOT);
        (answers(ui, id.with("foot"), a, pal), inner)
    })
}

/// How far out of a foot's button the keyboard's ring stands.
const RING_OUT: f32 = 3.0;

/// The keyboard on a foot's button at `rect` (a sheet's Apply, its Use
/// defaults): the accent's ring 3 points out of it, as the cells put the
/// keyboard's button on their slab.
pub(crate) fn button_ring(ui: &Ui, rect: Rect, pal: &Pal) {
    ring(ui, rect.expand(RING_OUT), pal);
}

/// A closed list's box: its least width (the Settings board's, so it keeps
/// its width from its first words to a short pick), the room either side
/// of its words and before its chevron, and the chevron's.
pub(crate) const SELECT_LEAST: f32 = 120.0;
const SELECT_PAD: f32 = 10.0;
const SELECT_CHEVRON: f32 = 12.0;

/// How wide [`select_box`] draws `words` at `size`, whole in the semibold
/// the keyboard's look wears: [`SELECT_LEAST`] at least.
pub(crate) fn select_box_width(ui: &Ui, words: &str, also: &[&str], size: f32) -> f32 {
    let words_w = runs_width(ui, &figured(words, also, strong(size), mono(12.5), Color32::WHITE));
    (3.0 * SELECT_PAD + SELECT_CHEVRON + words_w).max(SELECT_LEAST)
}

/// A closed list's box at `rect`, as the canvas's Settings board draws its
/// dropdown and every closed list on the MP3 tab wears it (From's server,
/// Into's codec, the Advanced sheet's release): the ground's fill in a
/// strong-edged hairline, raised while `hovered`; `words` at `size` 10
/// points in, their figures in the monospace — in the accent's semibold
/// while `lit` (the keyboard's), the semibold under the pointer — and the
/// kit's chevron at its end, dim, in the text colour under the pointer.
/// It takes nothing itself: [`select_button`] is one that takes the click.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_box(ui: &Ui, rect: Rect, words: &str, also: &[&str], size: f32, lit: bool, hovered: bool, pal: &Pal) {
    ui.painter().rect_filled(rect, square(), if hovered { pal.raised } else { pal.ground });
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
    let (font, ink) = match (lit, hovered) {
        (true, _) => (strong(size), pal.accent),
        (false, true) => (strong(size), pal.text),
        (false, false) => (body(size), pal.text),
    };
    let mid = rect.center().y;
    let room = (rect.width() - 3.0 * SELECT_PAD - SELECT_CHEVRON).max(1.0);
    runs(ui, pos2(rect.min.x + SELECT_PAD, mid), &figured(words, also, font, mono(12.5), ink), room, Align2::LEFT_CENTER);
    let chevron_ink = if hovered { pal.text } else { pal.dim };
    chevron(ui, pos2(rect.max.x - SELECT_PAD - SELECT_CHEVRON / 2.0, mid), chevron_ink, false);
}

/// A [`select_box`] at `rect` that takes the click itself, with the hand,
/// raised under the pointer: a closed list that is a control of its own in
/// its row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_button(ui: &Ui, id: Id, rect: Rect, words: &str, also: &[&str], size: f32, lit: bool, pal: &Pal) -> Response {
    let response = hand(ui.interact(rect, id, Sense::click()));
    select_box(ui, rect, words, also, size, lit, response.hovered(), pal);
    response
}

/// An entry of a list that hangs, and the room at either side of its
/// words; then the frame's room round its entries, its hairline and a
/// point.
pub(crate) const HUNG_ROW_H: f32 = 28.0;
pub(crate) const HUNG_PAD: f32 = 10.0;
pub(crate) const HUNG_IN: f32 = 2.0;

/// How many whole entries a list hanging from `top` holds over `bottom`.
pub(crate) fn hung_fits(top: f32, bottom: f32) -> usize {
    ((bottom - top - 2.0 * HUNG_IN) / HUNG_ROW_H).floor().max(0.0) as usize
}

/// The frame of a list hanging from `at`, its top left, `w` wide with `n`
/// entries.
pub(crate) fn hung_frame(at: Pos2, w: f32, n: usize) -> Rect {
    Rect::from_min_size(at, vec2(w, n as f32 * HUNG_ROW_H + 2.0 * HUNG_IN))
}

/// The gutter a list that hangs keeps at its right for its thumb while it
/// holds fewer entries than it has: the thumb and 2 points either side.
pub(crate) const HUNG_GUTTER: f32 = THUMB_W + 4.0;

/// The gutter a list that hangs keeps for its thumb, holding `n` of its
/// `len` entries: [`HUNG_GUTTER`] where it holds fewer, none where it
/// holds them all.
fn hung_gutter(n: usize, len: usize) -> f32 {
    if n < len { HUNG_GUTTER } else { 0.0 }
}

/// How wide a list that hangs is for entries whose words are `words_w`
/// wide at most, holding `n` of its `len`: the words, their padding, the
/// thumb's gutter while it holds fewer than its all, and the frame's room.
pub(crate) fn hung_width(words_w: f32, n: usize, len: usize) -> f32 {
    words_w + 2.0 * HUNG_PAD + hung_gutter(n, len) + 2.0 * HUNG_IN
}

/// Where a list that hangs from a closed list's box whose left is
/// `box_left` stands its left, for its entries' words to stand under the
/// box's: the box's padding, less the frame's room and an entry's padding.
pub(crate) fn hung_left(box_left: f32) -> f32 {
    box_left + SELECT_PAD - HUNG_IN - HUNG_PAD
}

/// The first of `len` entries a list that hangs shows when it holds `n` of
/// them: from its top, as far down as keeps the keyboard's `cursor` in
/// sight.
pub(crate) fn hung_first(cursor: Option<usize>, n: usize, len: usize) -> usize {
    (cursor.unwrap_or(0) + 1).saturating_sub(n).min(len.saturating_sub(n))
}

/// The list that hangs open from a closed list's box inside a modal, as
/// the MP3 tab's two sheets hang theirs, in `frame` ([`hung_frame`]): the
/// panel's fill in the accent's hairline with the canvas's shadow, `n`
/// entries [`HUNG_ROW_H`] tall 2 points in, from entry `first` of the
/// list's `len`; the keyboard's `cursor` filled in the accent, another
/// raised under the pointer, with the hand, where `id_of` gives the entry
/// an id — none takes nothing, a line that picks nothing. Holding fewer
/// than its all, it shows the kit's thumb at rest at its right, where it
/// stands among them ([`list_thumb`]), in a gutter of its own the entries
/// and their cursor stop short of ([`HUNG_GUTTER`]).
/// `words(ui, k, room, on)` paints entry `k`'s words in `room`, the entry
/// less its padding, `on` while it is the cursor's, which wears the ink on
/// the accent. The list is the page's keys', as egui's own popup is not (it
/// closes on a click outside it and takes keys of its own); the page says
/// what a click off its entries does. The entry a click landed on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hung_list(
    ui: &Ui,
    frame: Rect,
    first: usize,
    n: usize,
    len: usize,
    cursor: Option<usize>,
    id_of: impl Fn(usize) -> Option<Id>,
    pal: &Pal,
    words: impl FnMut(&Ui, usize, Rect, bool),
) -> Option<usize> {
    hung_list_by(ui, frame, first, n, len, cursor, id_of, Pick::Click, pal, words)
}

/// [`hung_list`] picking its entry on the click or, as the cells' lists
/// pick theirs, on the press ([`Pick`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hung_list_by(
    ui: &Ui,
    frame: Rect,
    first: usize,
    n: usize,
    len: usize,
    cursor: Option<usize>,
    id_of: impl Fn(usize) -> Option<Id>,
    pick: Pick,
    pal: &Pal,
    mut words: impl FnMut(&Ui, usize, Rect, bool),
) -> Option<usize> {
    hung_ground(ui, frame, pal);
    let gutter = hung_gutter(n, len);
    let mut picked = None;
    for k in first..first + n {
        let top = frame.min.y + HUNG_IN + (k - first) as f32 * HUNG_ROW_H;
        let row = Rect::from_min_size(pos2(frame.min.x + HUNG_IN, top), vec2((frame.width() - 2.0 * HUNG_IN - gutter).max(1.0), HUNG_ROW_H));
        let response = id_of(k).map(|id| hand(ui.interact(row, id, Sense::click())));
        let on = cursor == Some(k);
        hung_entry_look(ui, row, on, response.as_ref().is_some_and(Response::hovered), pal);
        words(ui, k, row.shrink2(vec2(HUNG_PAD, 0.0)), on);
        let took = |r: &Response| match pick {
            Pick::Click => r.clicked(),
            Pick::Press => pressed(r),
        };
        if response.is_some_and(|r| took(&r)) {
            picked = Some(k);
        }
    }
    if n < len {
        // The thumb in the middle of its gutter, as far in from the frame's
        // top and foot as from its sides.
        let pane = frame.shrink(HUNG_IN + (gutter - THUMB_W) / 2.0);
        list_thumb(ui, pane, n, len, first, pal);
    }
    picked
}

/// A [`hung_list`]'s entry's look at `row`, paint only, for a face that
/// senses its entries itself (through a [`Gate`]): the keyboard's cursor
/// filled in the accent where `on`, its words then in the ink on the
/// accent; else the raised fill while `hot`.
pub(crate) fn hung_entry_look(ui: &Ui, row: Rect, on: bool, hot: bool, pal: &Pal) {
    if on {
        ui.painter().rect_filled(row, CornerRadius::same(2), pal.accent);
    } else if hot {
        raised_row(ui, row, pal);
    }
}

/// [`hung_list`] on a layer of its own over the modal `parent`'s, so it
/// hangs over the modal's lower rows past its body's view, over the window
/// whichever of the two was last pressed (egui raises an area pressed on to
/// the top of its order): what the list takes is its own, a press beside it
/// the modal's. Its whole frame is its own too: a press on its thumb, on
/// the gutter the thumb stands in or on the frame's edge, off its entries,
/// takes nothing and never reaches the modal's row hidden under it. It
/// shows `n` of its `len` entries from the one that keeps the `cursor` in
/// sight ([`hung_first`]), and never more than stand whole inside the
/// modal's frame, over its pinned foot ([`hung_floor`]): an entry that
/// would reach past them is left out, as a list's frame drawn over the
/// window's edge or its buttons would hide them. Size the list with
/// [`hung_floor`] so its width keeps the thumb's gutter it then needs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hung_over(
    ui: &Ui,
    id: Id,
    parent: Id,
    frame: Rect,
    cursor: Option<usize>,
    n: usize,
    len: usize,
    id_of: impl Fn(usize) -> Option<Id>,
    pal: &Pal,
    words: impl FnMut(&Ui, usize, Rect, bool),
) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let n = hung_floor(ui, parent).map_or(n, |floor| n.min(hung_fits(frame.min.y, floor)));
    if n == 0 {
        return None;
    }
    let frame = hung_frame(frame.min, frame.width(), n);
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(frame.min).constrain(false).fade_in(false);
    let first = hung_first(cursor, n, len);
    let shown = area.show(&ctx, |ui| {
        // Made before its entries, which so take their own presses over it:
        // egui gives a press to the topmost layer with a control under it,
        // and with nothing of the list's there that was the modal's row
        // beneath, whose setting it turned unseen.
        let _ = ui.interact(frame, id.with("frame"), Sense::click());
        hung_list(ui, frame, first, n, len, cursor, id_of, pal, words)
    });
    ctx.set_sublayer(egui::LayerId::new(egui::Order::Foreground, parent), egui::LayerId::new(egui::Order::Foreground, id));
    shown.inner
}

/// A list's thumb at `pane`'s right that the wheel moves and that takes
/// nothing itself (the MP3 tab's logs): the kit's thumb at rest,
/// [`THUMB_W`] wide, as long as the share of its `len` lines its `rows`
/// show and no shorter than [`THUMB_MIN`], standing where the view does,
/// `first` the line at its top.
pub(crate) fn list_thumb(ui: &Ui, pane: Rect, rows: usize, len: usize, first: usize, pal: &Pal) {
    thumb_look(ui, thumb_in(pane, rows, len, first), pal.dim.gamma_multiply(THUMB_REST));
}

/// Where a list's thumb stands at `pane`'s right ([`list_thumb`],
/// [`live_thumb`]).
fn thumb_in(pane: Rect, rows: usize, len: usize, first: usize) -> Rect {
    let h = (pane.height() * rows as f32 / len.max(1) as f32).max(THUMB_MIN).min(pane.height());
    let travel = pane.height() - h;
    let top = pane.min.y + travel * first as f32 / len.saturating_sub(rows).max(1) as f32;
    Rect::from_min_size(pos2(pane.max.x - THUMB_W, top), vec2(THUMB_W, h))
}

/// A list's thumb in `rect`, its ends rounded, in `color`.
fn thumb_look(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_filled(rect, CornerRadius::same((THUMB_W / 2.0) as u8), color);
}

/// A card's frame as the MP3 tab's boards draw every card: a 1-point
/// hairline in the edge colour round `rect`, never filled and never
/// changing.
pub(crate) fn hairline(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge), StrokeKind::Inside);
}

/// A card's head's row: the name's 16 points on 22, and the least room
/// between the name and what stands at its right.
pub(crate) const HEAD_H: f32 = 22.0;
const HEAD_CLEAR: f32 = 16.0;

/// A card's head, a [`HEAD_H`] row from `at`, its top left, `w` wide:
/// `name` in the 16-point semibold at its left and, dim in the monospace at
/// its right on the name's baseline, `right` (a port, a serial, a drive and
/// its size), left out whole where it would come within 16 points of the
/// name. Returns where the next row starts.
pub(crate) fn card_head(ui: &Ui, at: Pos2, w: f32, name: &str, right: &str, pal: &Pal) -> f32 {
    let mid = at.y + HEAD_H / 2.0;
    let right_w = width_of(ui, right, mono(12.5));
    let name_w = width_of(ui, name, strong(16.0));
    let keep = !right.is_empty() && name_w + HEAD_CLEAR + right_w <= w;
    let room = if keep { w - right_w - HEAD_CLEAR } else { w };
    text(ui, pos2(at.x, mid), name, strong(16.0), pal.text, room, Align2::LEFT_CENTER);
    if keep {
        // A line centred on a point stands on the UI face's baseline at its
        // own size there, the smaller the higher: the figure is centred as
        // far under the name's middle as stands it on the name's.
        let at = pos2(at.x + w, mid + centred_baseline(ui, 16.0) - centred_baseline(ui, 12.5));
        text(ui, at, right, mono(12.5), pal.dim, right_w + 1.0, Align2::RIGHT_CENTER);
    }
    at.y + HEAD_H
}

/// A rule across a card or a sheet from `left` to `right` (a card's
/// Details, a sheet's help): a hairline in the edge colour, on the pixel
/// row from `top`.
pub(crate) fn rule(ui: &Ui, left: f32, right: f32, top: f32, pal: &Pal) {
    ui.painter().hline(left..=right, top + 0.5, Stroke::new(1.0, pal.edge));
}

/// A dim line's row: an explanation that never wraps, a choice's facts.
pub(crate) const DIM_LINE_H: f32 = 18.0;

/// One dim line from `at`, its row's top left, `w` wide, as the MP3 tab
/// sets every explanation that never wraps (the board's identity under
/// its head, the Advanced sheet's facts and notes): 13 points on
/// [`DIM_LINE_H`], its figures in the monospace (`also` among them), cut
/// with an ellipsis. Returns where the next row starts.
pub(crate) fn dim_line(ui: &Ui, at: Pos2, w: f32, words: &str, also: &[&str], pal: &Pal) -> f32 {
    let parts = figured(words, also, body(13.0), mono(12.5), pal.dim);
    runs(ui, pos2(at.x, at.y + DIM_LINE_H / 2.0), &parts, w.max(1.0), Align2::LEFT_CENTER);
    at.y + DIM_LINE_H
}

/// The cells' scan widget leading a line, in the desk's look: ten
/// [`meter`] segments 5 by 10 points, 2 apart, `lit` of them in the ok
/// green, from `at`, the line's left middle; and after them its `share` (a
/// percentage) dim in the monospace, standing on `share_on`, its words'
/// baseline ([`Para::baseline`]), and no further than `end`. Where the
/// line's words start: 10 points after the last of them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_lead(ui: &Ui, at: Pos2, lit: usize, share: Option<&str>, share_on: f32, end: f32, pal: &Pal) -> f32 {
    let bar = meter(ui, at, 10, lit, vec2(5.0, 10.0), 2.0, pal.ok, pal);
    let mut x = bar.max.x + 10.0;
    if let Some(share) = share {
        let mid = mid_on(ui, share_on, 12.5);
        x = text(ui, pos2(x, mid), share, mono(12.5), pal.dim, (end - x).max(1.0), Align2::LEFT_CENTER).max.x + 10.0;
    }
    x
}

impl Para {
    /// Lines `h` points apart whatever the first run's size: a sentence that
    /// opens on a figure ("21.4 of 59.6 GB used", a port) keeps its words'
    /// leading rather than the monospace's smaller one.
    pub(crate) fn spaced(self, h: f32) -> Para {
        let first = self.parts.first().map_or(h, |(_, font, _)| font.size);
        Para { line: h / first.max(1.0), ..self }
    }
}

/// Where a line set centred on its middle ([`text`], [`runs`], a
/// [`text_button`]'s words) whose first run is `size` points stands that
/// middle for its baseline to fall on `baseline`: a centred line stands on
/// the UI face's baseline at its size, under its middle, so words at a
/// row's right, a scan's share or a button beside a line stand on the
/// baseline of the prose at its left ([`Para::baseline`]) — the pixel egui
/// rounds the prose's to, whatever the face's ascent and whichever faces
/// the two are set in.
pub(crate) fn mid_on(ui: &Ui, baseline: f32, size: f32) -> f32 {
    baseline - centred_baseline(ui, size)
}

// ── The chrome's pieces: presses, tips, transport marks, a seek track ─────
//
// What the GUI's own top strip and transport bar drawn by egui need that no
// page did (src/gui/chrome.rs and the faces it hosts): a control that acts
// on the press, as the cells' controls do, and a list that picks so; the
// cells' tooltip dwell on any context, and a tooltip that says where it
// stood; the transport's marks, the frame they stand in and the seek line's
// track; a picture with its corners rounded. Nothing here knows the chrome.

/// How a list picks its entry: on the click, egui's way, or on the press,
/// the cells' way (the top bar's menu, whose cells act on the press).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Click,
    Press,
}

/// Whether the primary button went down on `response`'s control in this
/// pass: the press the cells act on, not egui's click, which waits for the
/// release. The control senses clicks and was the topmost under the pointer
/// as the press came; a press and its release landing in the same pass are
/// a press too. A pass egui runs again hears no press, so a press counts
/// once.
pub(crate) fn pressed(response: &Response) -> bool {
    response.ctx.input(|i| i.pointer.primary_pressed()) && (response.is_pointer_button_down_on() || response.clicked())
}

/// The cells' tooltip dwell for egui's own tooltips, set once on `ctx`
/// after [`style_once`] (whose tooltip shows at once): [`crate::kit::TIP_DELAY`]
/// at rest on a target, anew on each target as the cells' dwell restarts on
/// each, and counted from the pointer's last move however it moves after
/// (egui's own wait for a still pointer asks for a pass on every move,
/// which a host that runs passes only for news never gives it). The kit's
/// [`tip_under`] and [`tip_keyed`] keep the cells' dwell themselves.
pub(crate) fn dwell(ctx: &egui::Context) {
    let id = Id::new("studio-dwell");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.all_styles_mut(|style| {
        style.interaction.tooltip_delay = crate::kit::TIP_DELAY.as_secs_f32();
        style.interaction.tooltip_grace_time = 0.0;
        style.interaction.show_tooltips_only_when_still = false;
    });
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// How far under its target a tooltip hangs, and the widest it grows.
pub(crate) const TIP_UNDER: f32 = 4.0;
pub(crate) const TIP_W: f32 = 300.0;
/// A tooltip's room round its words, inside its hairline: the canvas's 6
/// by 10.
pub(crate) const TIP_PAD: Vec2 = vec2(10.0, 6.0);
/// A tooltip's hairline in the strong edge.
const TIP_EDGE: f32 = 1.0;
/// A tooltip's words.
pub(crate) const TIP_SIZE: f32 = 12.5;

/// What a pass made of a tooltip of the kit's ([`tip_under`],
/// [`tip_keyed`]): its box while it shows; while it waits out a dwell, how
/// long until it shows, when its host owes it a pass. egui keeps only the
/// least wait a pass asks for, and after a pass that heard any input asks
/// at once (and once more): a host that drops that ask, as the chrome's
/// does, finds the dwell's own here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Tip {
    pub shown: Option<Rect>,
    pub wake: Option<std::time::Duration>,
}

/// The cells' tooltip for `response`: `words` in Studio's box
/// ([`style_once`]'s: raised, on a strong-edged hairline) [`TIP_UNDER`]
/// points under the target's middle, pulled in at the screen's edge, in the
/// cells' lines (wrapped at their 40 cells, `kit::wrap_tip`) and no wider
/// than [`TIP_W`], once the pointer has rested on the target for the cells'
/// dwell ([`hang_tip`]), and never in the dwell after a key (`since_key`,
/// the time since the last one), which hides it as it hides the cells'; the
/// pass is asked for when both have ended. Painted on the tooltips' layer,
/// clipped to its own box, which it hands back while it shows: a host that
/// cuts its paint around what stands over it finds the tooltip's by it.
pub(crate) fn tip_under(response: &Response, words: &str, since_key: Option<std::time::Duration>, pal: &Pal) -> Tip {
    if words.is_empty() {
        return Tip::default();
    }
    hang_tip(response, since_key, pal, |painter| {
        let lines = crate::kit::wrap_tip(words).join("\n");
        painter.layout(lines, body(TIP_SIZE), pal.text, TIP_W - 2.0 * (TIP_PAD.x + TIP_EDGE))
    })
}

/// The cells' dwell on a tooltip's target (`Surface::dwell_tick`), kept on
/// the context from pass to pass: the target, egui's time when the pointer
/// came onto it, and the last pass that found it there.
#[derive(Clone, Copy)]
struct TipDwell {
    target: Id,
    since: f64,
    pass: u64,
}

/// A tooltip's box for `response` once the dwell says it shows, round the
/// words `lay` sets on the tooltips' painter: what [`tip_under`] and
/// [`tip_keyed`] share. The dwell is the cells': it runs while the pointer
/// stays on the target, however the pointer moves on it, restarts on a new
/// target, and ends with a pass that finds the pointer off every target
/// (a pass that hangs no tooltip); a tooltip shown stays up while the
/// pointer stays on its target. egui's own dwell counts from the pointer's
/// last move, so a move of a point on the target hid a tooltip shown and a
/// slow sweep never ripened one.
fn hang_tip(
    response: &Response,
    since_key: Option<std::time::Duration>,
    pal: &Pal,
    lay: impl FnOnce(&egui::Painter) -> Arc<Galley>,
) -> Tip {
    let ctx = &response.ctx;
    if !response.hovered() {
        return Tip::default();
    }
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let id = Id::new("studio-tip-dwell");
    // The same pass run again counts as the one after.
    let kept = ctx.data(|d| d.get_temp::<TipDwell>(id)).filter(|dwell| dwell.target == response.id && dwell.pass + 1 >= pass);
    let since = kept.map_or(now, |dwell| dwell.since);
    ctx.data_mut(|d| d.insert_temp(id, TipDwell { target: response.id, since, pass }));
    let delay = crate::kit::TIP_DELAY;
    let rested = std::time::Duration::from_secs_f64((now - since).max(0.0));
    let wait = delay.saturating_sub(rested).max(since_key.map_or(std::time::Duration::ZERO, |key| delay.saturating_sub(key)));
    if !wait.is_zero() {
        ctx.request_repaint_after(wait);
        return Tip { shown: None, wake: Some(wait) };
    }
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Tooltip::tooltip_id(response.id, 0));
    let painter = ctx.layer_painter(layer);
    let galley = lay(&painter);
    // The padding inside the hairline, as egui's own tooltip pads a page's
    // in Studio's style (its frame's margin within its stroke) and the
    // canvas its box.
    let inside = TIP_PAD + Vec2::splat(TIP_EDGE);
    let size = galley.size() + 2.0 * inside;
    let screen = ctx.content_rect();
    let target = response.interact_rect;
    let left = (target.center().x - size.x / 2.0).min(screen.max.x - size.x).max(screen.min.x);
    let tip = Rect::from_min_size(pos2(left, target.max.y + TIP_UNDER), size).round_to_pixels(ctx.pixels_per_point());
    let painter = painter.with_clip_rect(tip);
    painter.rect_filled(tip, square(), pal.raised);
    painter.rect_stroke(tip, square(), Stroke::new(TIP_EDGE, pal.edge_strong), StrokeKind::Inside);
    painter.galley(tip.min + inside, galley, pal.text);
    Tip { shown: Some(tip), wake: None }
}

/// `icon` in `color`, centred on `at`, with no button round it: an icon in
/// a slot too short for [`icon_button`]'s (the top bar's [+] in its row).
pub(crate) fn icon(ui: &Ui, at: Pos2, icon: Icon, color: Color32) {
    draw_icon(ui, at, icon, color);
}

/// The transport's marks, drawn in 14 points from the canvas's 16-unit
/// paths (Main.dc.html's TRANSPORT GROUP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Prev,
    Next,
    Play,
    Pause,
    Repeat,
    Shuffle,
}

/// `mark` in `color`, centred on `at`: the solid ones filled, repeat's and
/// shuffle's arrows in 1.6-point strokes.
pub(crate) fn mark(ui: &Ui, at: Pos2, mark: Mark, color: Color32) {
    mark_in(ui, at, mark, 14.0, 1.6, color);
}

/// [`mark`] at `size` points from the same 16-unit paths, its strokes
/// scaled with them, 1.6 for every 16 points: line two's shuffle at 12 is
/// stroked 1.2, as the board strokes it. The transport's marks keep their
/// 1.6 at 14.
pub(crate) fn mark_sized(ui: &Ui, at: Pos2, mark: Mark, size: f32, color: Color32) {
    mark_in(ui, at, mark, size, 1.6 * size / 16.0, color);
}

/// `mark` in `color` in a box `size` points square centred on `at`, its
/// arrows in `weight`-point strokes.
fn mark_in(ui: &Ui, at: Pos2, mark: Mark, size: f32, weight: f32, color: Color32) {
    let k = size / 16.0;
    let o = at - vec2(size / 2.0, size / 2.0);
    let p = |x: f32, y: f32| o + vec2(x, y) * k;
    let painter = ui.painter();
    let solid = |points: Vec<Pos2>| {
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    let bar = |x: f32, w: f32| painter.rect_filled(Rect::from_min_max(p(x, 3.0), p(x + w, 13.0)), CornerRadius::ZERO, color);
    let stroke = Stroke::new(weight, color);
    let path = |points: Vec<Pos2>| {
        painter.add(Shape::line(points, stroke));
    };
    // A quarter turn of radius 2 from `from` about `centre`, a few points.
    let arc = |centre: (f32, f32), from: f32, to: f32| -> Vec<Pos2> {
        (0..=4).map(|i| {
            let a = from + (to - from) * i as f32 / 4.0;
            p(centre.0 + 2.0 * a.cos(), centre.1 + 2.0 * a.sin())
        }).collect()
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    match mark {
        // rect 3,3 2x10 and M13 3L6 8l7 5z.
        Mark::Prev => {
            bar(3.0, 2.0);
            solid(vec![p(13.0, 3.0), p(6.0, 8.0), p(13.0, 13.0)]);
        }
        Mark::Next => {
            bar(11.0, 2.0);
            solid(vec![p(3.0, 3.0), p(10.0, 8.0), p(3.0, 13.0)]);
        }
        // rects 4,3 and 9,3, 3x10.
        Mark::Pause => {
            bar(4.0, 3.0);
            bar(9.0, 3.0);
        }
        // The paused ▸, its ink's middle on the box's.
        Mark::Play => solid(vec![p(5.0, 3.0), p(13.0, 8.0), p(5.0, 13.0)]),
        // M3 7V6a2 2 0 0 1 2-2h7 M10 2l2 2-2 2 M13 9v1a2 2 0 0 1-2 2H4 M6 14l-2-2 2-2.
        Mark::Repeat => {
            let mut top = vec![p(3.0, 7.0)];
            top.extend(arc((5.0, 6.0), PI, PI + FRAC_PI_2));
            top.push(p(12.0, 4.0));
            path(top);
            path(vec![p(10.0, 2.0), p(12.0, 4.0), p(10.0, 6.0)]);
            let mut foot = vec![p(13.0, 9.0)];
            foot.extend(arc((11.0, 10.0), 0.0, FRAC_PI_2));
            foot.push(p(4.0, 12.0));
            path(foot);
            path(vec![p(6.0, 14.0), p(4.0, 12.0), p(6.0, 10.0)]);
        }
        // M2 4h3l6 8h3 M2 12h3l1.6-2.1 M9.4 6.1L11 4h3 M12 2l2 2-2 2 M12 10l2 2-2 2.
        Mark::Shuffle => {
            path(vec![p(2.0, 4.0), p(5.0, 4.0), p(11.0, 12.0), p(14.0, 12.0)]);
            path(vec![p(2.0, 12.0), p(5.0, 12.0), p(6.6, 9.9)]);
            path(vec![p(9.4, 6.1), p(11.0, 4.0), p(14.0, 4.0)]);
            path(vec![p(12.0, 2.0), p(14.0, 4.0), p(12.0, 6.0)]);
            path(vec![p(12.0, 10.0), p(14.0, 12.0), p(12.0, 14.0)]);
        }
    }
}

/// A transport button's look in `rect`, paint only (the cells take its
/// press): a `weight`-point frame in `frame` with the desk's corners and
/// `mark` in `ink` at its middle; while `hot`, the raised fill under it and
/// the frame and the mark a step [`brighter`], as the boards light a
/// control under the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame_button(ui: &Ui, rect: Rect, mark: Mark, frame: Color32, ink: Color32, weight: f32, hot: bool, pal: &Pal) {
    let painter = ui.painter();
    let (frame, ink) = if hot {
        painter.rect_filled(rect, square(), pal.raised);
        (brighter(frame, pal), brighter(ink, pal))
    } else {
        (frame, ink)
    };
    painter.rect_stroke(rect, square(), Stroke::new(weight, frame), StrokeKind::Inside);
    self::mark(ui, rect.center(), mark, ink);
}

/// `c` a step brighter, as the boards light a control under the pointer:
/// the strong edge to the dim, the dim to the text colour, the gold to the
/// hot accent; the text colour, the ok green and any other colour are as
/// bright as they go.
pub(crate) fn brighter(c: Color32, pal: &Pal) -> Color32 {
    match c {
        c if c == pal.edge_strong => pal.dim,
        c if c == pal.dim => pal.text,
        c if c == pal.gold => pal.accent_hot,
        c => c,
    }
}

/// The seek line's track across `track`, paint only: a 2-point line at its
/// middle, gold over the `played` share and the strong edge after it, the
/// gold thumb ([`THUMB_W`] by 12, its corners softened by one) at the
/// playhead, and where the pointer would land a press (`ghost`, a share
/// too) the thumb's outline in the text colour. Shares are held to the
/// track.
pub(crate) fn seek_track(ui: &Ui, track: Rect, played: f32, ghost: Option<f32>, pal: &Pal) {
    let painter = ui.painter();
    let mid = track.center().y;
    let x = |share: f32| track.min.x + share.clamp(0.0, 1.0) * track.width();
    let thumb = |share: f32| {
        let centre = x(share).clamp(track.min.x + THUMB_W / 2.0, (track.max.x - THUMB_W / 2.0).max(track.min.x + THUMB_W / 2.0));
        Rect::from_center_size(pos2(centre, mid), vec2(THUMB_W, 12.0))
    };
    painter.line_segment([pos2(track.min.x, mid), pos2(track.max.x, mid)], Stroke::new(2.0, pal.edge_strong));
    painter.line_segment([pos2(track.min.x, mid), pos2(x(played), mid)], Stroke::new(2.0, pal.gold));
    painter.rect_filled(thumb(played), CornerRadius::same(1), pal.gold);
    if let Some(ghost) = ghost {
        painter.rect_stroke(thumb(ghost), CornerRadius::same(1), Stroke::new(1.0, pal.text), StrokeKind::Inside);
    }
}

/// [`picture`] with its corners rounded by `radius`: drawn whole in `rect`,
/// its shape kept, centred, never cropped or stretched. Returns where it
/// was drawn.
pub(crate) fn picture_in(ui: &Ui, rect: Rect, texture: &egui::TextureHandle, radius: u8) -> Rect {
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 || !rect.is_positive() {
        return Rect::from_center_size(rect.center(), Vec2::ZERO);
    }
    let k = (rect.width() / size.x).min(rect.height() / size.y);
    let at = Rect::from_center_size(rect.center(), size * k);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let shape = egui::epaint::RectShape::filled(at, CornerRadius::same(radius), Color32::WHITE).with_texture(texture.id(), uv);
    ui.painter().add(shape);
    at
}

// ── What the chrome's faces share: a pass's press, a keyed tip, marks ────
//
// What the top strip, the server menu, the transport bar and quick config
// (src/gui/strip/, src/gui/bar/ and src/gui/dj/quick/, their egui_view
// modules) each drew for themselves and is no face's own: where a pass's
// press came down, read off its events, which a tap needs; a tooltip that
// names its key, and the cells' rule for a key's tail; a line's width cut
// to its room; the ground of what hangs over a page and the pointer's look
// on its rows; the cells' star as a shape; the quiet − and + that step a
// level, and a level's segment. Nothing here knows the chrome.

/// Where this pass's presses of `button` came down, in the order they came,
/// read off the pass's own events: a tap's press and its release can come
/// in one pass, and egui lets go of where a press began once its release
/// is in, before any control asks. A pass egui runs again hears none, so a
/// press is heard once.
pub(crate) fn pass_presses_of(ui: &Ui, button: egui::PointerButton) -> Vec<Pos2> {
    ui.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match *event {
                egui::Event::PointerButton { pos, button: of, pressed: true, .. } if of == button => Some(pos),
                _ => None,
            })
            .collect()
    })
}

/// Where this pass's primary presses came down ([`pass_presses_of`]).
pub(crate) fn pass_presses(ui: &Ui) -> Vec<Pos2> {
    pass_presses_of(ui, egui::PointerButton::Primary)
}

/// Whether `button` was let go in this pass, wherever the pointer was, read
/// off the pass's events as its presses are ([`pass_presses_of`]): a pass
/// egui runs again hears no release either.
pub(crate) fn pass_released(ui: &Ui, button: egui::PointerButton) -> bool {
    ui.input(|i| i.events.iter().any(|event| matches!(*event, egui::Event::PointerButton { button: of, pressed: false, .. } if of == button)))
}

/// The last of [`pass_presses`]: where this pass's press came down, the one
/// a control egui says was [`pressed`] took.
pub(crate) fn pass_press(ui: &Ui) -> Option<Pos2> {
    pass_presses(ui).pop()
}

/// A tooltip's words and the key named after them, from `tip` worded whole
/// with its " — key" tail: the key only while key hints are on, as the
/// cells' surface keeps it (`Surface::tip_keyed`).
pub(crate) fn tip_key(tip: &str, key_hints: bool) -> (&str, Option<&str>) {
    match tip.rsplit_once(" — ") {
        Some((words, key)) if key_hints => (words, Some(key)),
        Some((words, _)) => (words, None),
        None => (tip, None),
    }
}

/// `tip` as the cells show it: whole while key hints are on, else cut at
/// its " — key" tail ([`tip_key`]).
pub(crate) fn tip_words(tip: &str, key_hints: bool) -> &str {
    if key_hints { tip } else { tip_key(tip, false).0 }
}

/// The widest a keyed tooltip runs its words before it wraps: the cells'
/// 40 cells (`kit::TIP_WRAP`) at the grid's 8 points a cell, where the
/// chrome's TopTips board wraps it. [`TIP_W`]'s box is narrower, and in a
/// face a little wider than Segoe UI it would put a key's " — V" alone on
/// a second line, as the cells do (topbar.Q7).
pub(crate) const TIP_WORDS: f32 = crate::kit::TIP_WRAP as f32 * 8.0;

/// [`tip_under`] for `tip` worded whole with its " — key" tail, as the top
/// strip's Visualizer words its own: the words in the text colour and,
/// while key hints keep it ([`tip_key`]), ` — key` after them, the key in
/// the monospace in the secondary ink on the words' baseline (the TopTips
/// board's). Wrapped in points only past [`TIP_WORDS`], so a line a cell
/// past the cells' 40 in their count stays one line.
pub(crate) fn tip_keyed(ui: &Ui, response: &Response, tip: &str, key_hints: bool, since_key: Option<std::time::Duration>, pal: &Pal) -> Tip {
    let (words, key) = tip_key(tip, key_hints);
    if words.is_empty() {
        return Tip::default();
    }
    hang_tip(response, since_key, pal, |painter| {
        let mut parts: Vec<Run> = vec![(words.to_string(), body(TIP_SIZE), pal.text)];
        if let Some(key) = key {
            parts[0].0.push_str(" — ");
            parts.push((key.to_string(), mono(TIP_SIZE), pal.soft));
        }
        // One baseline for both faces, as the kit's runs stand theirs: each
        // run's line as tall as its ascent and the deepest descent.
        let all: Vec<Metrics> = parts.iter().map(|(_, font, _)| metrics(ui, font)).collect();
        let depth = all.iter().map(|m| m.row - m.ascent).fold(0.0, f32::max);
        let mut job = LayoutJob::default();
        for ((s, font, color), m) in parts.into_iter().zip(&all) {
            job.append(&s, 0.0, TextFormat { font_id: font, color, line_height: Some((m.ascent + depth).max(1.0)), ..Default::default() });
        }
        job.wrap.max_width = TIP_WORDS;
        painter.layout_job(job)
    })
}

/// How wide [`text`] draws `s` in `font` cut with an ellipsis to `max_w`:
/// whole where it fits, else as far as the cut leaves it.
pub(crate) fn cut_width(ui: &Ui, s: &str, font: FontId, max_w: f32) -> f32 {
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat { font_id: font, ..Default::default() });
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.painter().layout_job(job).size().x
}

/// The canvas's shadow under what floats over a page: a modal's window, a
/// list that hangs, quick config's popover.
pub(crate) fn lifted() -> Shadow {
    Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(115) }
}

/// Where [`lifted`]'s shadow under `frame` reaches: what a host that cuts
/// its paint round what floats over it must leave the float.
pub(crate) fn lifted_reach(frame: Rect) -> Rect {
    frame + lifted().margin()
}

/// The ground of what hangs over a page, as a [`hung_list`] stands on it:
/// [`lifted`]'s shadow under `frame`, the panel's fill and the accent's
/// hairline (the server menu, quick config's popover).
pub(crate) fn hung_ground(ui: &Ui, frame: Rect, pal: &Pal) {
    ui.painter().add(lifted().as_shape(frame, square()));
    ui.painter().rect_filled(frame, square(), pal.panel);
    ui.painter().rect_stroke(frame, square(), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
}

/// The pointer's look on a row of what hangs (a [`hung_list`]'s entry, the
/// gutter beside it, a row of quick config's): the raised fill over `rect`,
/// its corners softened by two.
pub(crate) fn raised_row(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_filled(rect, CornerRadius::same(2), pal.raised);
}

/// A [`star`]'s outer radius, and its inner points' share of it.
pub(crate) const STAR_R: f32 = 5.0;
const STAR_INNER: f32 = 0.45;

/// The cells' star — the rating's ★, its half and its empty ☆, the default
/// server's ★ — as a shape of [`STAR_R`]'s radius, its ink's middle at
/// `at`: filled in `color` for `fill` of it from the left (whole, half or
/// none), its outline over that. Drawn, for a rating needs a star half
/// filled, and each at this size and place, whatever face is in use. The
/// fill is a fan from the middle, the star being all in sight of it; the
/// outline's stroke smooths its edge.
pub(crate) fn star(ui: &Ui, at: Pos2, fill: f32, color: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    // The ink's middle sits over the points' centre: the top point reaches
    // the radius, the feet only its cosine of a tenth of a turn.
    let centre = at + vec2(0.0, STAR_R * (1.0 - (PI / 5.0).cos()) / 2.0);
    let points: Vec<Pos2> = (0..10)
        .map(|k| {
            let a = -FRAC_PI_2 + k as f32 * PI / 5.0;
            let r = if k % 2 == 0 { STAR_R } else { STAR_R * STAR_INNER };
            centre + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    if fill > 0.0 {
        let mut mesh = egui::epaint::Mesh::default();
        mesh.colored_vertex(centre, color);
        for point in &points {
            mesh.colored_vertex(*point, color);
        }
        for k in 0..10u32 {
            mesh.add_triangle(0, 1 + k, 1 + (k + 1) % 10);
        }
        let reach = Rect::from_center_size(centre, Vec2::splat(2.0 * STAR_R + 2.0));
        let shown = reach.with_max_x(reach.min.x + 1.0 + fill.min(1.0) * 2.0 * STAR_R);
        ui.painter().with_clip_rect(shown.intersect(ui.clip_rect())).add(Shape::mesh(mesh));
    }
    ui.painter().add(Shape::closed_line(points, Stroke::new(1.0, color)));
}

/// From one rating star's middle to the next: the bar card's, and every
/// [`star_row`]'s.
pub(crate) const STAR_PITCH: f32 = 11.0;

/// Five [`star`]s for a rating on the wire's 0–10, as the cells' stars read
/// it (★ ½ ☆): the first's middle [`STAR_R`] from `left`, the bar card's way,
/// each next [`STAR_PITCH`] on, their inks' middles on `row`'s. Lit whole or
/// by half in the gold with a gold outline, the rest a dim outline. The one
/// at `hot` keeps its share of fill and wears the text colour for its fill
/// and its outline, so a star the pointer is on is never drawn set before
/// its press: an unlit one is a text outline. Paint only; each star's box
/// for the face to sense ([`star_boxes`]).
pub(crate) fn star_row(ui: &Ui, left: f32, row: Rangef, rating: u32, hot: Option<usize>, pal: &Pal) -> [Rect; 5] {
    let mid = row.center();
    for k in 0..5 {
        let x = left + STAR_R + k as f32 * STAR_PITCH;
        let fill = match rating.min(10).saturating_sub(2 * k as u32) {
            0 => 0.0,
            1 => 0.5,
            _ => 1.0,
        };
        let ink = match (hot == Some(k), fill > 0.0) {
            (true, _) => pal.text,
            (false, true) => pal.gold,
            (false, false) => pal.dim,
        };
        star(ui, pos2(x, mid), fill, ink);
    }
    star_boxes(left, row)
}

/// The boxes of a [`star_row`] from `left` on `row`: [`STAR_PITCH`] wide,
/// each centred on its star, the row's height. A face senses them before
/// it paints the row, which wears the star under the pointer in its ink.
pub(crate) fn star_boxes(left: f32, row: Rangef) -> [Rect; 5] {
    std::array::from_fn(|k| {
        let x = left + STAR_R + k as f32 * STAR_PITCH;
        Rect::from_x_y_ranges(Rangef::new(x - STAR_PITCH / 2.0, x + STAR_PITCH / 2.0), row)
    })
}

/// How far a [`star_row`] reaches from its `left`: four pitches and the
/// last star's width.
pub(crate) fn star_row_width() -> f32 {
    4.0 * STAR_PITCH + 2.0 * STAR_R
}

/// A small ring, a clip on its way (the cells' gold ◌ where a preview
/// resolves): its ink `size` across, stroked 1.3, centred on `at`.
pub(crate) fn busy_ring(ui: &Ui, at: Pos2, size: f32, color: Color32) {
    const WEIGHT: f32 = 1.3;
    circle_ring(ui.painter(), at, (size - WEIGHT) / 2.0, Stroke::new(WEIGHT, color));
}

/// A quiet − or + that steps a level, centred on `at` (the volume's ends,
/// the match bar's): strokes 6 points long and 1.5 thick, in the 8 points
/// the cells give each ([`Icon::Add`] is wider).
pub(crate) fn step_mark(ui: &Ui, at: Pos2, plus: bool, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    ui.painter().line_segment([at - vec2(3.0, 0.0), at + vec2(3.0, 0.0)], stroke);
    if plus {
        ui.painter().line_segment([at - vec2(0.0, 3.0), at + vec2(0.0, 3.0)], stroke);
    }
}

/// A level's segment, the volume's and the match bar's (the cells' ▰ and
/// ▱): [`LEVEL_SEG`] points, its corners softened by one.
pub(crate) const LEVEL_SEG: Vec2 = vec2(6.0, 10.0);

/// A [`LEVEL_SEG`] segment in `color`, its left middle at `at`. Returns
/// where it was drawn.
pub(crate) fn level_segment(ui: &Ui, at: Pos2, color: Color32) -> Rect {
    let rect = Rect::from_min_size(pos2(at.x, at.y - LEVEL_SEG.y / 2.0), LEVEL_SEG);
    ui.painter().rect_filled(rect, CornerRadius::same(1), color);
    rect
}

// ── The Library frame's pieces: a gate, short icons, a live thumb ─────────
//
// What the Library's frame drawn by egui (src/gui/middle.rs and the faces
// it hosts) needed first and is no face's own: the gate a face's controls
// answer the pointer through, only on the cells the cells' registry leaves
// the face; an icon's look in a slot too short for the kit's icon button;
// the raised box of an item under the pointer, the mark of the row a list
// stands at, and the rule down a column's edge; a list's thumb that takes
// the hand. Nothing here knows the Library.

/// The gate between the pointer and the controls of a face that holds only
/// some of the window's cells (the chrome's, less what the cells laid over
/// it): a control senses the pointer only where some of it is live, and
/// lights, shows the hand and takes a press only while the pointer is on a
/// live point of its own. egui alone goes further: it hovers and presses a
/// control from a gap beside it, within its reach for a fingertip, and
/// through a layer of the cells' that lies over it.
pub(crate) struct Gate<'a> {
    /// The face's live cells, in points.
    live: &'a [Rect],
    /// Where the pointer is, on a live point of a face that lights.
    under: Option<Pos2>,
    /// A button is held down, whatever took its press.
    held: bool,
    /// A control came up, or moved, under the pointer in this pass.
    fresh: Cell<bool>,
}

impl<'a> Gate<'a> {
    /// This pass's gate to a face whose live cells are `live`, in points:
    /// none where the cells hold them all. It lights under the pointer only
    /// while `lit` (no modal and no popup up); its presses are taken either
    /// way.
    pub(crate) fn of(ui: &Ui, live: &'a [Rect], lit: bool) -> Gate<'a> {
        let (at, held) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down()));
        let mut gate = Gate { live, under: None, held, fresh: Cell::new(false) };
        gate.under = at.filter(|at| lit && gate.live_at(*at));
        gate
    }

    /// Whether `at` is a live point of the face.
    pub(crate) fn live_at(&self, at: Pos2) -> bool {
        self.live.iter().any(|rect| within(*rect, at))
    }

    /// A control in `rect` that senses the click, where some of it is live;
    /// nothing where none of it is, and its face draws it at rest.
    pub(crate) fn sense(&self, ui: &Ui, rect: Rect, id: Id) -> Option<Response> {
        self.sensed(ui, rect, id, Sense::click())
    }

    /// [`Gate::sense`] for a part of a control that is none itself and only
    /// has a tooltip of its own: it senses the hover alone, so what lies under
    /// it is hovered with it and takes the press.
    pub(crate) fn sense_hover(&self, ui: &Ui, rect: Rect, id: Id) -> Option<Response> {
        self.sensed(ui, rect, id, Sense::hover())
    }

    fn sensed(&self, ui: &Ui, rect: Rect, id: Id, sense: Sense) -> Option<Response> {
        if !self.live.iter().any(|live| live.intersect(rect).is_positive()) {
            return None;
        }
        // By the box the last pass laid it out in, not the part of it inside
        // the clip: one whose box runs on past the clip, under the pointer
        // there, stands still, and would be owed a pass for ever.
        let stood_there = |at: Pos2| ui.ctx().read_response(id).is_some_and(|last| within(last.rect, at));
        if self.under.is_some_and(|at| within(rect, at) && !stood_there(at)) {
            self.fresh.set(true);
        }
        Some(ui.interact(rect, id, sense))
    }

    /// Whether a control came up under the pointer in this pass, or moved
    /// there: a verb of the row the pointer came onto, a control that was not
    /// live before, a row a line lower than it stood. egui lights only what
    /// its last pass laid out, and where it stood then, so the host owes the
    /// next at once: else it would stay dim, its tooltip's dwell not begun,
    /// until something else drew.
    pub(crate) fn fresh(&self) -> bool {
        self.fresh.get()
    }

    /// Whether the pointer lights a control: egui hovers it, and the pointer
    /// is on a live point of its own, where the hand shows.
    pub(crate) fn hot(&self, response: Option<&Response>) -> bool {
        let Some(response) = response.filter(|r| r.hovered() && self.on(r)) else { return false };
        let _ = hand(response.clone());
        true
    }

    /// [`Gate::hot`] for a row with controls of its own drawn in it: it stays
    /// lit under them, which egui hovers in its stead, as a [`Table`]'s row
    /// does (egui's `contains_pointer` stays true under a widget of the same
    /// layer). While a button is held only what its press came down on
    /// lights: a grip or a thumb dragged over the rows lights none of them.
    pub(crate) fn over(&self, response: Option<&Response>) -> bool {
        self.hot(response) || (!self.held && response.is_some_and(|r| r.contains_pointer() && self.on(r)))
    }

    /// This pass's press ([`pass_press`]), where a control took it: it came
    /// down on a live point of the control's own, and no other control stood
    /// over it there ([`pressed_at`]). Wherever the pointer went after it in
    /// the same pass: egui's word ([`pressed`]) is for where the pointer
    /// stood as the pass ended, so a press on a row's verb that slipped off
    /// it was the row's, and one that went further than a click may was no
    /// control's.
    pub(crate) fn took(&self, ui: &Ui, response: Option<&Response>) -> Option<Pos2> {
        let response = response?;
        pass_press(ui).filter(|at| within(response.interact_rect, *at) && self.live_at(*at) && pressed_at(response, *at))
    }

    /// Where a secondary press of this pass came down on a live point of
    /// `rect`, the last that did: a row's right press anywhere on it, its
    /// own controls among them.
    pub(crate) fn context_in(&self, ui: &Ui, rect: Rect) -> Option<Pos2> {
        pass_presses_of(ui, egui::PointerButton::Secondary).into_iter().rfind(|at| within(rect, *at) && self.live_at(*at))
    }

    /// Whether the pointer is on a live point of the control's own, on a face
    /// that lights.
    fn on(&self, response: &Response) -> bool {
        self.under.is_some_and(|at| within(response.interact_rect, at))
    }
}

/// Whether `at` is in `rect` as a point is in a cell: its left and its top
/// edge are its own, its right and its bottom edge the next one's. So where
/// two rows meet, a point on their edge is the lower row's alone, the one
/// egui gives a press there.
pub(crate) fn within(rect: Rect, at: Pos2) -> bool {
    rect.min.x <= at.x && at.x < rect.max.x && rect.min.y <= at.y && at.y < rect.max.y
}

/// Whether the area `id` was laid out unseen in the last pass: egui's first
/// pass of a new area only sizes it, and senses nothing of it, so in the
/// pass after nothing of it is hovered yet, though its controls stood in
/// that first pass and none of them comes up fresh ([`Gate::fresh`]). A
/// face whose area that is owes the next pass at once, or a control that
/// came up under a still pointer would stay dim until the hand moved.
pub(crate) fn sized_unseen(ui: &Ui, id: Id) -> bool {
    egui::AreaState::load(ui.ctx(), id).is_some_and(|state| !state.interactable)
}

/// Whether a press at `at` is `response`'s control's, by where the last pass
/// laid the controls that sense the click: it is the last of its layer's
/// there, and no higher layer (a popup) has one over it.
fn pressed_at(response: &Response, at: Pos2) -> bool {
    let takes = |w: &egui::WidgetRect| w.enabled && w.sense.senses_click() && within(w.interact_rect, at);
    response.ctx.viewport(|viewport| {
        let widgets = &viewport.prev_pass.widgets;
        let covered = widgets.layers().any(|(layer, rects)| layer.order > response.layer_id.order && rects.iter().any(takes));
        let top = widgets.get_layer(response.layer_id).filter(|w| takes(w)).last();
        !covered && top.is_some_and(|w| w.id == response.id)
    })
}

/// An icon button's look in a slot of any size, paint only ([`icon_button`]
/// is a [`HIT`] square that takes the click): `icon` at the middle of `rect`
/// in `tone`, in the text colour while `hot` — or the danger red, for a
/// remove — and never a fill. A verb on a 16-point line.
pub(crate) fn icon_look(ui: &Ui, rect: Rect, icon: Icon, tone: Color32, hot: bool, pal: &Pal) {
    draw_icon(ui, rect.center(), icon, icon_ink(icon, tone, hot, pal));
}

/// The pointer's look on an item of several lines (the queue's): the raised
/// fill over `rect` with the desk's corners. A row of one line is a
/// [`raised_row`].
pub(crate) fn raised_box(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_filled(rect, square(), pal.raised);
}

/// How wide a [`marked_row`]'s rule is.
const MARK_RULE: f32 = 2.0;

/// The look of the row a list stands at, the nav's current room: the raised
/// fill over `rect`, square, and the accent's rule [`MARK_RULE`] points wide
/// down its left edge, as the strip's marked tab has its rule along the
/// foot.
pub(crate) fn marked_row(ui: &Ui, rect: Rect, pal: &Pal) {
    ui.painter().rect_filled(rect, 0.0, pal.raised);
    ui.painter().rect_filled(rect.with_max_x(rect.min.x + MARK_RULE), 0.0, pal.accent);
}

/// A rule down a column's edge from `top` to `bottom` (the nav's, the
/// queue's): a hairline in the edge colour, on the pixel column from `x`, as
/// [`rule`] is one on a pixel row.
pub(crate) fn vrule(ui: &Ui, x: f32, top: f32, bottom: f32, pal: &Pal) {
    ui.painter().vline(x + 0.5, top..=bottom, Stroke::new(1.0, pal.edge));
}

/// What a pass of a [`live_thumb`] gave its face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Thumbed {
    /// The thumb, where the list has more rows than it shows.
    pub rect: Option<Rect>,
    /// A press on the track beside the thumb, and the row it brings to the
    /// view's top: the press's act.
    pub jump: Option<(Pos2, usize)>,
    /// The row the hand's move brings to the view's top while it holds the
    /// thumb, where that is not the row there already.
    pub drag: Option<usize>,
}

/// What a [`live_thumb`] keeps from pass to pass while the hand holds it:
/// how far under its top it was taken, and the last pass that drew it.
#[derive(Clone, Copy)]
struct ThumbHold {
    under: f32,
    pass: u64,
}

/// A list's thumb that takes the hand: the kit's ([`list_thumb`]'s place and
/// size) on `track`, a column at the list's right, over the model's rows,
/// `visible` of its `len` from `first`; none while the list shows them all.
/// The model keeps `first`, and the face hands it what this reports.
///
/// The hand works it as it works the server log's (server_log/egui_view.rs).
/// A press on the track brings the thumb's middle under it. A press on the
/// thumb takes it where it came down and moves nothing. Held, the thumb
/// follows the hand by whole rows, on the track or off it, until the
/// release, whatever comes over the face meanwhile. Only a move of the hand
/// is reported, and only to another row: a host that draws again for every
/// act it is handed comes to rest under a thumb held still. A thumb that no
/// pass drew since (its list folded away under the hand) is let go of.
///
/// Dim at [`THUMB_REST`] at rest, the dim under the pointer on its track,
/// the accent while held, with the hand over it and while it is held. What
/// holds it is kept under `id`, which is its own.
#[allow(clippy::too_many_arguments)]
pub(crate) fn live_thumb(ui: &Ui, id: Id, track: Rect, len: usize, visible: usize, first: usize, gate: &Gate, pal: &Pal) -> Thumbed {
    if len <= visible || !track.is_positive() {
        return Thumbed::default();
    }
    let last = len - visible;
    let first = first.min(last);
    let thumb = thumb_in(track, visible, len, first);
    let travel = track.height() - thumb.height();
    // The row at the view's top with the thumb's top at `top`.
    let row_at = |top: f32| {
        if travel <= 0.0 {
            return first;
        }
        (((top - track.min.y) / travel).clamp(0.0, 1.0) * last as f32).round() as usize
    };
    let response = gate.sense(ui, track, id);
    let (took, hot) = (gate.took(ui, response.as_ref()), gate.hot(response.as_ref()));

    let pass = ui.ctx().cumulative_pass_nr();
    let kept = ui.ctx().data(|d| d.get_temp::<ThumbHold>(id));
    let mut held = kept.filter(|hold| hold.pass + 1 >= pass).map(|hold| hold.under);
    let mut shown = Thumbed { rect: Some(thumb), ..Thumbed::default() };
    // In the order they came: a press, its moves and its release can come in
    // one pass.
    for event in ui.input(|i| i.events.clone()) {
        match event {
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } if took == Some(pos) => {
                let under = pos.y - thumb.min.y;
                if (0.0..=thumb.height()).contains(&under) {
                    held = Some(under);
                } else {
                    // The press's act is applied before what the hand did
                    // after it, so what it did before is over.
                    held = Some(thumb.height() / 2.0);
                    shown.jump = Some((pos, row_at(pos.y - thumb.height() / 2.0)));
                    shown.drag = None;
                }
            }
            egui::Event::PointerMoved(pos) => {
                if let Some(under) = held {
                    shown.drag = Some(row_at(pos.y - under));
                }
            }
            egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, .. } => held = None,
            _ => {}
        }
    }
    let there = shown.jump.map_or(first, |(_, row)| row);
    shown.drag = shown.drag.filter(|row| *row != there);
    // A release no event told of (the window let go): nothing is held.
    if !ui.input(|i| i.pointer.primary_down()) {
        held = None;
    }
    ui.ctx().data_mut(|d| {
        if let Some(under) = held {
            d.insert_temp(id, ThumbHold { under, pass });
        } else {
            d.remove::<ThumbHold>(id);
        }
    });
    let color = match (held, hot) {
        (Some(_), _) => pal.accent,
        (None, true) => pal.dim,
        (None, false) => pal.dim.gamma_multiply(THUMB_REST),
    };
    if held.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    thumb_look(ui, thumb, color);
    shown
}

/// Rows over a model's window (the kit's `ListView`), never a scroll of
/// egui's: `visible` rows of `row_h` from the band's top, each a slot whose
/// id is its place on view, not its entry's, so the row a still pointer
/// stands on lights at once after a notch of the wheel; the band's last
/// [`BAR_ROOM`] kept for the thumb whether it stands or not, so nothing hung
/// from a row's end moves when the list comes to fit; the live thumb there
/// while the list overflows. The model keeps the scroll, and the face hands
/// it what this reports.
pub(crate) struct ModelRows<'a> {
    pub id: Id,
    /// From the rows' top to the bar's, the room's left to its right.
    pub band: Rect,
    pub row_h: f32,
    /// The model's window: the entry at the top of the view, how many are
    /// on view, of how many.
    pub first: usize,
    pub visible: usize,
    pub len: usize,
    /// The keyboard's cursor, only while it holds it.
    pub cursor: Option<usize>,
    /// The most verbs a row hangs, whose ids the rows hand out
    /// ([`RowLook::verb_id`]).
    pub verbs: usize,
    pub gate: &'a Gate<'a>,
}

/// How a row of [`ModelRows`] stands this pass, handed to the face that
/// draws its words and its verbs.
pub(crate) struct RowLook {
    pub rect: Rect,
    /// Its place on view, and the entry it shows.
    pub slot: usize,
    pub index: usize,
    /// The entry a press of this pass on this slot acts on: the one the last
    /// pass drew there, if it still stands at its index; None, and the press
    /// is lost. With no record of the last pass it is this pass's entry,
    /// and a right press there pairs with nothing ([`ModelRows::show`]).
    pub pressed: Option<usize>,
    /// Raised: the pointer on the row or on one of its verbs, or this pass's
    /// press on one.
    pub hot: bool,
    /// The keyboard's cursor is on it, and it wears the ring.
    pub cursor: bool,
    /// Some of the row is live, and it was sensed ([`Gate::sense`]): the face
    /// lists its spot for the dumps, before its verbs'.
    pub sensed: bool,
    /// The rows' id, which its verbs' are made from.
    id: Id,
}

impl RowLook {
    /// The id of the row's verb `j`, by its slot: the rows ask the last pass
    /// whether the pointer or a press was on it.
    pub(crate) fn verb_id(&self, j: usize) -> Id {
        verb_id(self.id, self.slot, j)
    }

    /// The id of the mark in the row's lead, by its slot too.
    pub(crate) fn mark_id(&self) -> Id {
        self.id.with(("mark", self.slot))
    }
}

/// The id of verb `j` of slot `k` of the rows `id` ([`RowLook::verb_id`]).
fn verb_id(id: Id, k: usize, j: usize) -> Id {
    id.with(("verb", k, j))
}

/// What a pass of [`ModelRows`] gave its face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowsShown {
    /// A press on a row's body, where it came down, and the entry it acts on.
    pub pressed: Option<(Pos2, usize)>,
    /// A right press anywhere on a row, its verbs too, and its entry.
    pub context: Option<(Pos2, usize)>,
    pub thumb: Thumbed,
}

/// What a pass of [`ModelRows`] drew, kept for the next: the pass, and in
/// each slot the entry and its key.
type Drawn = (u64, Vec<(usize, u64)>);

impl ModelRows<'_> {
    /// How many whole rows `row_h` tall `band` holds, none where not one
    /// fits; a rounding short of a row is a row. No `Ui`: a slot windows its
    /// list by it before the pass runs.
    pub(crate) fn fit(band: Rect, row_h: f32) -> usize {
        if row_h <= 0.0 || band.height() <= 0.0 {
            return 0;
        }
        ((band.height() + 0.01) / row_h).floor() as usize
    }

    /// Slot `k`'s box: the band's left to its right less [`BAR_ROOM`],
    /// `row_h` tall.
    pub(crate) fn slot(&self, k: usize) -> Rect {
        let top = self.band.min.y + self.row_h * k as f32;
        Rect::from_min_max(pos2(self.band.min.x, top), pos2(self.band.max.x - BAR_ROOM, top + self.row_h))
    }

    /// The thumb's column, [`THUMB_W`] at the band's right, beside the rows
    /// on view.
    pub(crate) fn track(&self) -> Rect {
        let bottom = self.band.min.y + self.row_h * self.visible as f32;
        Rect::from_min_max(pos2(self.band.max.x - THUMB_W, self.band.min.y), pos2(self.band.max.x, bottom))
    }

    /// The rows on view: each sensed through the gate in its slot, ringed
    /// under the cursor or raised where lit, then `row` for its words and its
    /// verbs; then the thumb. `key` names the entry at an index, so a press
    /// goes to the entry the last pass drew in its slot, never to whatever
    /// stands at its index now. Between the pass that drew a row and the one
    /// that hears its press the view may have moved (the wheel, a key), and
    /// the press is still the entry's that was there; or the list may have
    /// been replaced (a drill, a relist, a filter's keystroke), and the press
    /// is lost, never played on a track that came to stand there. Where the
    /// last pass drew no rows (the first pass after a folder listed, or was
    /// empty) a press is this pass's entry's, though egui gives one only to a
    /// widget the last pass laid out; a right press, told by where it came
    /// down, is no row's then, lost as a press on a row nobody saw.
    pub(crate) fn show(self, ui: &Ui, pal: &Pal, key: impl Fn(usize) -> u64, mut row: impl FnMut(&Ui, &RowLook)) -> RowsShown {
        let gate = self.gate;
        let memory = self.id.with("drawn");
        let pass = ui.ctx().cumulative_pass_nr();
        let last = ui.ctx().data(|d| d.get_temp::<Drawn>(memory)).filter(|(drew, _)| drew + 1 == pass).map(|(_, drawn)| drawn);
        let mut drawn = Vec::with_capacity(self.visible);
        let mut shown = RowsShown::default();
        for (k, index) in (self.first..self.len).take(self.visible).enumerate() {
            let rect = self.slot(k);
            let pressed = match &last {
                Some(last) => last.get(k).filter(|(i, was)| *i < self.len && key(*i) == *was).map(|(i, _)| *i),
                None => Some(index),
            };
            let response = gate.sense(ui, rect, self.id.with(k));
            if let (Some(at), Some(entry)) = (gate.took(ui, response.as_ref()), pressed) {
                shown.pressed = Some((at, entry));
            }
            if let (Some(at), Some(entry)) = (gate.context_in(ui, rect), pressed.filter(|_| last.is_some())) {
                shown.context = Some((at, entry));
            }
            // egui hovers a verb alone, not the row under it: lit by the gate
            // alone, a row would drop its verbs in the very pass that presses
            // one, and the press would be nobody's. Where the rows have moved
            // since, the verb's old box lights no row the pointer is not on.
            let here = gate.under.is_some_and(|at| within(rect, at));
            let on_verb = (0..self.verbs).any(|j| {
                let stood = ui.ctx().read_response(verb_id(self.id, k, j));
                (here && gate.hot(stood.as_ref())) || gate.took(ui, stood.as_ref()).is_some()
            });
            let look = RowLook {
                rect,
                slot: k,
                index,
                pressed,
                hot: gate.over(response.as_ref()) || on_verb,
                cursor: self.cursor == Some(index),
                sensed: response.is_some(),
                id: self.id,
            };
            if look.cursor {
                cursor_look(ui, rect, pal);
            } else if look.hot {
                raised_box(ui, rect, pal);
            }
            row(ui, &look);
            drawn.push((index, key(index)));
        }
        ui.ctx().data_mut(|d| d.insert_temp::<Drawn>(memory, (pass, drawn)));
        shown.thumb = live_thumb(ui, self.id.with("thumb"), self.track(), self.len, self.visible, self.first, gate, pal);
        shown
    }
}

// ── The list rooms' pieces: a letter strip and a low switch ───────────────
//
// What the Library's list rooms drawn by egui need that no face before them
// did: the letters that jump an alphabetical list, and a choice of one of a
// few on a 24-point line, where the kit's [`segmented`] is 30 tall in
// capitals. Both answer the pointer through a [`Gate`]. Nothing here knows
// the Library.

/// What a pass of [`letters`] or of a [`LowSwitch`] gave its face.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TargetsShown {
    /// This pass's press, where one of the targets took it, and what it
    /// lands on: a letter's bucket, a segment's place.
    pub pressed: Option<(Pos2, usize)>,
    /// The targets sensed, each with what a press on it lands on, for the
    /// face's dumps.
    pub targets: Vec<(Rect, usize)>,
    /// The tooltip of the one under the pointer.
    pub tip: Tip,
}

/// A strip's letters, and a low switch's words.
const LOW_SIZE: f32 = 12.5;
/// From one letter of a strip to the next, at the least and at the most
/// (Artists.dc.html:161; Albums.dc.html:82).
const LETTER_LEAST: f32 = 12.0;
const LETTER_MOST: f32 = 20.0;

/// The letter strip of an alphabetical list on `strip`, the kit's `#` and A to
/// Z (`kit::letter_strip`): 27 targets side by side from its left, as tall
/// as it, each a 27th of its width and no less than 12 points nor more than
/// 20. A letter some row starts with (`present`, `kit::letter_index`'s)
/// stands in the text colour, any other dim, and a target still: it lands on
/// the nearest one present, the one before it first (`kit::snap_bucket`).
/// Under the pointer a letter is raised, in the text colour's semibold, with
/// the hand, and after the dwell its tooltip names the letter it lands on.
/// With no row at all no letter lands anywhere: each stands dim, sensed by
/// nothing.
pub(crate) fn letters(
    ui: &Ui,
    gate: &Gate,
    id: Id,
    strip: Rect,
    present: &[bool; STRIP_BUCKETS],
    since_key: Option<std::time::Duration>,
    pal: &Pal,
) -> TargetsShown {
    let pitch = (strip.width() / STRIP_BUCKETS as f32).clamp(LETTER_LEAST, LETTER_MOST);
    let left = |bucket: usize| strip.min.x + bucket as f32 * pitch;
    let mid = caps_mid(ui, strip.y_range(), &body(LOW_SIZE));
    let mut shown = TargetsShown::default();
    for (bucket, &there) in present.iter().enumerate() {
        let rect = Rect::from_x_y_ranges(left(bucket)..=left(bucket + 1), strip.y_range());
        let lands = snap_bucket(present, bucket);
        let sensed = lands.and_then(|lands| Some((gate.sense(ui, rect, id.with(bucket))?, lands)));
        let hot = gate.hot(sensed.as_ref().map(|(response, _)| response));
        if hot {
            raised_box(ui, rect, pal);
        }
        let font = if hot { strong(LOW_SIZE) } else { body(LOW_SIZE) };
        let ink = if hot || there { pal.text } else { pal.dim };
        // In a room of two targets: a wide face's W, centred, is never cut.
        text(ui, pos2(rect.center().x, mid), &bucket_glyph(bucket).to_string(), font, ink, 2.0 * pitch, Align2::CENTER_CENTER);
        let Some((response, lands)) = sensed else { continue };
        shown.targets.push((rect, lands));
        if let Some(at) = gate.took(ui, Some(&response)) {
            shown.pressed = Some((at, lands));
        }
        if hot {
            shown.tip = tip_under(&response, &rust_i18n::t!("gui.lib.jump_tip", letter = bucket_glyph(lands)), since_key, pal);
        }
    }
    shown
}

/// How tall a [`LowSwitch`] stands; how far in its segments start, inside
/// its hairline and a point of its ground; and how wide the rule between two
/// of them is (Lists.dc.html:159-165).
const LOW_SWITCH_H: f32 = 24.0;
const LOW_IN: f32 = 2.0;
const LOW_RULE: f32 = 1.0;

/// A choice of one of a few on a 24-point line, for a line of fields and text
/// buttons: the words in the body face as they are written, each in a
/// segment of its own, hairline rules between them and the strong edge
/// round them all. The one chosen is marked as [`Seg::Marked`] marks it:
/// raised, an accent rule at its foot, its word in the accent. The others
/// are dim, raised with the word in the text colour under the pointer. Every
/// word is set in the regular however it stands, so nothing in it ever moves.
pub(crate) struct LowSwitch<'a> {
    pub labels: &'a [String],
    pub chosen: usize,
    /// The room either side of each word, the face's to choose by the room
    /// its line has.
    pub pad: f32,
    /// Every segment's tooltip, worded whole: it names no key.
    pub tip: &'a str,
}

impl LowSwitch<'_> {
    /// How wide it stands: its words and the room either side of each, the
    /// rules between them, its edge and the point inside that.
    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let segments: f32 = self.labels.iter().map(|label| self.segment(ui, label)).sum();
        segments + LOW_RULE * self.labels.len().saturating_sub(1) as f32 + 2.0 * LOW_IN
    }

    /// How wide the segment of `label` stands.
    fn segment(&self, ui: &Ui, label: &str) -> f32 {
        width_of(ui, label, body(LOW_SIZE)) + 2.0 * self.pad
    }

    /// The switch with its right end's middle at `at`. Each segment senses
    /// through `gate`, with the hand and the tooltip, the chosen one too,
    /// which keeps its look under the pointer; a press on any of them is
    /// told, the chosen one's as the others'.
    pub(crate) fn show(&self, ui: &Ui, gate: &Gate, id: Id, at: Pos2, since_key: Option<std::time::Duration>, pal: &Pal) -> TargetsShown {
        let outer = Rect::from_min_max(pos2(at.x - self.width(ui), at.y - LOW_SWITCH_H / 2.0), pos2(at.x, at.y + LOW_SWITCH_H / 2.0));
        let row = Rangef::new(outer.min.y + LOW_IN, outer.max.y - LOW_IN);
        let mid = caps_mid(ui, row, &body(LOW_SIZE));
        ui.painter().rect_filled(outer, square(), pal.panel);
        let mut shown = TargetsShown::default();
        let mut x = outer.min.x + LOW_IN;
        for (place, label) in self.labels.iter().enumerate() {
            if place > 0 {
                ui.painter().rect_filled(Rect::from_x_y_ranges(x..=x + LOW_RULE, row), 0.0, pal.edge_strong);
                x += LOW_RULE;
            }
            let rect = Rect::from_x_y_ranges(x..=x + self.segment(ui, label), row);
            x = rect.max.x;
            let response = gate.sense(ui, rect, id.with(place));
            let hot = gate.hot(response.as_ref());
            let chosen = place == self.chosen;
            if chosen || hot {
                raised_row(ui, rect, pal);
            }
            if chosen {
                ui.painter().rect_filled(rect.with_min_y(rect.max.y - MARK_RULE), 0.0, pal.accent);
            }
            let ink = match (chosen, hot) {
                (true, _) => pal.accent,
                (false, true) => pal.text,
                (false, false) => pal.dim,
            };
            text(ui, pos2(rect.center().x, mid), label, body(LOW_SIZE), ink, rect.width(), Align2::CENTER_CENTER);
            let Some(response) = response else { continue };
            shown.targets.push((rect, place));
            if let Some(at) = gate.took(ui, Some(&response)) {
                shown.pressed = Some((at, place));
            }
            if hot {
                shown.tip = tip_under(&response, self.tip, since_key, pal);
            }
        }
        ui.painter().rect_stroke(outer, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
        shown
    }
}

// ── Toggle chips: some of a few, each on or off by itself ─────────────────
//
// What Search's classes need, where [`LowSwitch`] is a choice of one. It
// answers the pointer through a [`Gate`]. Nothing here knows the Library.

/// How tall a chip stands, and how wide its lamp, the kit's [`led`], is
/// (Search.dc.html:69).
const TOGGLE_H: f32 = 20.0;
const TOGGLE_LAMP: f32 = 6.0;
/// The size of the chips' words; where the row is short of room, the step
/// they shrink by, and the least they shrink to before they are cut.
const TOGGLE_SIZE: f32 = 12.5;
const TOGGLE_STEP: f32 = 0.5;
const TOGGLE_LEAST: f32 = 11.0;

/// The air of a row of chips: inside each at either end, between its lamp and
/// its words, and between two of them.
#[derive(Clone, Copy)]
struct ChipAir {
    pad: f32,
    gap: f32,
    apart: f32,
}

/// The board's air, and the less the chips have where the row is short of
/// room.
const CHIPS_AIRY: ChipAir = ChipAir { pad: 7.0, gap: 6.0, apart: 6.0 };
const CHIPS_CLOSE: ChipAir = ChipAir { pad: 4.0, gap: 4.0, apart: 4.0 };

/// How a row of chips stands in its room ([`ToggleChips::laid`]).
struct ChipsLaid {
    air: ChipAir,
    size: f32,
    /// How wide each chip's words stand, and whether the row cuts them there.
    words: Vec<f32>,
    cut: bool,
}

impl ChipsLaid {
    /// How wide a chip stands round words `words` wide.
    fn chip(&self, words: f32) -> f32 {
        self.air.pad + TOGGLE_LAMP + self.air.gap + words + self.air.pad
    }

    /// How wide the row stands.
    fn width(&self) -> f32 {
        let chips: f32 = self.words.iter().map(|words| self.chip(*words)).sum();
        chips + self.air.apart * self.words.len().saturating_sub(1) as f32
    }
}

/// A row of chips on one 20-point line, each a toggle of its own: a lamp and
/// its words, as they are written, in the body face. On, the lamp and the
/// words are in the ok green, under the pointer too, so that the press that
/// puts it out shows; off, the lamp is unlit and the words dim, in the text
/// colour under the pointer. No frame and no fill but the keyboard's look
/// round the one its hand is on, which keeps its own state through it. The
/// words keep one face and weight however a chip stands, so nothing in the
/// row ever moves.
pub(crate) struct ToggleChips<'a> {
    pub labels: &'a [String],
    /// Which of them are on, one for each label.
    pub on: &'a [bool],
    /// The one the keyboard's hand is on, only while it is up.
    pub held: Option<usize>,
    /// The room the row has, from its left.
    pub room: f32,
}

impl ToggleChips<'_> {
    /// The row in its room: with the board's air; in a room too narrow for
    /// that closer together, then in smaller words too, half a point at a
    /// time down to [`TOGGLE_LEAST`]. Where that is still too wide the lamps
    /// and the air stay, and the words share what those leave in proportion
    /// to their widths, each cut at whole points, where egui cuts.
    fn laid(&self, ui: &Ui) -> ChipsLaid {
        let laid = |air: ChipAir, size: f32| {
            let words = self.labels.iter().map(|label| width_of(ui, label, body(size))).collect();
            ChipsLaid { air, size, words, cut: false }
        };
        let fits = |laid: &ChipsLaid| laid.width() <= self.room;
        let mut row = laid(CHIPS_AIRY, TOGGLE_SIZE);
        if fits(&row) {
            return row;
        }
        row = laid(CHIPS_CLOSE, TOGGLE_SIZE);
        while !fits(&row) && row.size > TOGGLE_LEAST {
            row = laid(CHIPS_CLOSE, row.size - TOGGLE_STEP);
        }
        if !fits(&row) {
            let words: f32 = row.words.iter().sum();
            let share = (self.room - (row.width() - words)).max(0.0) / words.max(1.0);
            row.words.iter_mut().for_each(|words| *words = (*words * share).floor());
            row.cut = true;
        }
        row
    }

    /// The row from `at`, the middle of its left end. Each chip senses
    /// through `gate` over the whole of its box, with the hand; a press on one
    /// is told, and the face flips it. No tooltips: the words say it.
    pub(crate) fn show(&self, ui: &Ui, gate: &Gate, id: Id, at: Pos2, pal: &Pal) -> TargetsShown {
        let laid = self.laid(ui);
        let line = Rangef::new(at.y - TOGGLE_H / 2.0, at.y + TOGGLE_H / 2.0);
        let font = body(laid.size);
        let mid = caps_mid(ui, line, &font);
        let lamp_mid = led_mid(ui, mid, &font, false);
        let mut shown = TargetsShown::default();
        let mut x = at.x;
        for (place, (label, &words)) in self.labels.iter().zip(&laid.words).enumerate() {
            let rect = Rect::from_x_y_ranges(x..=x + laid.chip(words), line);
            x = rect.max.x + laid.air.apart;
            let (on, held) = (self.on.get(place) == Some(&true), self.held == Some(place));
            let response = gate.sense(ui, rect, id.with(place));
            let hot = gate.hot(response.as_ref());
            if held {
                cursor_look(ui, rect, pal);
            }
            let (lamp, ink) = match (on, hot) {
                (true, _) => (pal.ok, pal.ok),
                // On the raised fill the unlit lamp would hardly show.
                (false, _) if held => (pal.edge_strong, if hot { pal.text } else { pal.dim }),
                (false, true) => (pal.unlit, pal.text),
                (false, false) => (pal.unlit, pal.dim),
            };
            let from = rect.min.x + laid.air.pad;
            led(ui, pos2(from + TOGGLE_LAMP / 2.0, lamp_mid), lamp);
            // Whole, the words have a point to spare.
            let room = if laid.cut { words } else { words + 1.0 };
            text(ui, pos2(from + TOGGLE_LAMP + laid.air.gap, mid), label, font.clone(), ink, room, Align2::LEFT_CENTER);
            let Some(response) = response else { continue };
            shown.targets.push((rect, place));
            if let Some(at) = gate.took(ui, Some(&response)) {
                shown.pressed = Some((at, place));
            }
        }
        shown
    }
}

// ── A modal's window on the chrome ────────────────────────────────────────
//
// The window the Library's modals drawn by egui stand in on the chrome's
// layer (the track sheet and the layers over it), for a face that holds the
// window's cells through a [`Gate`]: where it stands, its catcher and its
// frame's guard, its close and its title. A page's modals stay [`Dialog`]s,
// whose room's scrim swallows a press and whose close acts on egui's click.
// Here the host paints the one scrim under every modal, the window none, and
// the face says what a press off the window does.

/// What a window on the chrome keeps clear of the screen's edges on every
/// side, as a [`Dialog`] keeps its room's.
const WINDOW_KEEP: f32 = 16.0;

/// A modal's window on the chrome's layer (the Library's sheet and its
/// layers): its frame, and the room inside its 24-point padding. The host
/// paints the one scrim under it; the window paints none, and a press off it
/// is reported for the modal to say what it does (ruling 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Window {
    /// Its edges, each on a whole pixel.
    pub frame: Rect,
    /// Inside its padding: where its head, its title and its body stand.
    pub inner: Rect,
}

impl Window {
    /// `w` by `h` at most, centred on `screen` with 16 points kept on every
    /// side, on whole pixels at `ppp`.
    pub(crate) fn centred(screen: Rect, w: f32, h: f32, ppp: f32) -> Window {
        let room = kept(screen, ppp);
        let size = vec2(whole_pixels(w.min(room.width()), ppp), whole_pixels(h.min(room.height()), ppp));
        // On its pixel, and back in the room where the rounding took it out.
        let min = (screen.center() - size / 2.0).round_to_pixels(ppp).min(room.max - size).max(room.min);
        Window::framed(Rect::from_min_size(min, size))
    }

    /// The same centred across, its top at `top` (held under a row), on the
    /// pixel at or under it, so a row it is held under is never crossed; its
    /// foot no lower than 16 above the screen's, as [`Window::centred`]
    /// keeps. A caller whose content is taller windows or scrolls it to the
    /// height this leaves.
    pub(crate) fn held(screen: Rect, top: f32, w: f32, h: f32, ppp: f32) -> Window {
        let room = kept(screen, ppp);
        let top = (top * ppp - 1e-3).ceil() / ppp;
        let size = vec2(whole_pixels(w.min(room.width()), ppp), whole_pixels(h.min(room.max.y - top), ppp));
        let left = (screen.center().x - size.x / 2.0).round_to_pixels(ppp).min(room.max.x - size.x).max(room.min.x);
        Window::framed(Rect::from_min_size(pos2(left, top), size))
    }

    /// The window whose frame is `frame`.
    fn framed(frame: Rect) -> Window {
        Window { frame, inner: frame.shrink(MODAL_PAD) }
    }

    /// Its part of the chrome's paint on `screen`: its frame grown by its
    /// shadow ([`lifted_reach`]), kept to the screen. Its paint goes through
    /// a clip of exactly this rect, never the area's, which egui rounds to a
    /// 32nd of a point and which may then stand past every part.
    pub(crate) fn part(&self, screen: Rect) -> Rect {
        lifted_reach(self.frame).intersect(screen)
    }

    /// Where its close stands ([`close`]): a [`HIT`]-point square on the
    /// first row of its head, 8 points in from the padding's right.
    pub(crate) fn close_rect(&self) -> Rect {
        // The canvas pulls the close button 6 points past the padding.
        Rect::from_center_size(pos2(self.inner.max.x - 8.0, self.inner.min.y + TITLE_H / 2.0), Vec2::splat(HIT))
    }
}

/// Where a window may stand on `screen`: [`WINDOW_KEEP`] points in from
/// each edge, rounded in to the pixel at `ppp` (a thousandth of a pixel's
/// grace for the float's error).
fn kept(screen: Rect, ppp: f32) -> Rect {
    let room = screen.shrink(WINDOW_KEEP);
    let (into, back) = (|x: f32| (x * ppp - 1e-3).ceil() / ppp, |x: f32| (x * ppp + 1e-3).floor() / ppp);
    Rect::from_min_max(pos2(into(room.min.x), into(room.min.y)), pos2(back(room.max.x), back(room.max.y)))
}

/// `n` points cut to whole pixels at `ppp`, never under none.
fn whole_pixels(n: f32, ppp: f32) -> f32 {
    ((n * ppp + 1e-3).floor() / ppp).max(0.0)
}

/// What the pointer did to a window on the chrome in a pass ([`lay`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Laid {
    /// This pass's press off the window, on the scrim, where its catcher
    /// took it.
    pub scrim: Option<Pos2>,
    /// One on the window's frame off its controls (the cells' guard). A face
    /// that pairs its presses by point gives it no act unasked, so only the
    /// tests read it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub frame: Option<Pos2>,
}

/// A window laid in its modal's area: the catcher over `screen` first, with
/// the hand over it where `hand` (a modal that closes on a press there); the
/// window's frame over that, which shows no hand, as the cells' guard shows
/// none; then its ground ([`window_ground`], in the strong edge), painted
/// through a clip of its part ([`Window::part`]). Both sense through `gate`,
/// so neither stirs off the face's live cells, and each takes this pass's
/// press on the press. `ui`'s clip must hold `screen`, or the catcher would
/// sense only what the clip leaves it: a face sets its window's part as the
/// clip only once the window is laid. Controls laid after them, over the
/// frame, take their own. It paints no scrim: the host lays the one scrim
/// under every modal's window.
pub(crate) fn lay(ui: &Ui, gate: &Gate, id: Id, screen: Rect, window: Window, hand: bool, pal: &Pal) -> Laid {
    let scrim = gate.sense(ui, screen, id.with("scrim"));
    if hand {
        let _ = gate.hot(scrim.as_ref());
    }
    let frame = gate.sense(ui, window.frame, id.with("frame"));
    let laid = Laid { scrim: gate.took(ui, scrim.as_ref()), frame: gate.took(ui, frame.as_ref()) };
    ground_on(&ui.painter().with_clip_rect(window.part(screen)), window.frame, pal.edge_strong, pal);
    laid
}

/// A window's close on the first row of its head, where a [`Dialog`] has
/// its own: the kit's cross in a [`HIT`]-point square 8 points in from the
/// padding's right, dim; under the pointer raised, the cross in the text
/// colour. Its press, its tooltip (the cells' `path_modal.tip_close`, its
/// key only while `key_hints`, [`tip_keyed`]) and its square. It senses
/// through `gate`: where none of it is live it is drawn at rest and takes
/// nothing.
pub(crate) fn close(
    ui: &Ui,
    gate: &Gate,
    id: Id,
    window: Window,
    key_hints: bool,
    since_key: Option<std::time::Duration>,
    pal: &Pal,
) -> (Option<Pos2>, Tip, Rect) {
    let rect = window.close_rect();
    let at = rect.center();
    let response = gate.sense(ui, rect, id.with("close"));
    let hot = gate.hot(response.as_ref());
    if hot {
        ui.painter().rect_filled(rect, square(), pal.raised);
    }
    draw_icon(ui, at, Icon::Close, icon_ink(Icon::Close, pal.dim, hot, pal));
    let tip = match &response {
        Some(response) if hot => tip_keyed(ui, response, &rust_i18n::t!("path_modal.tip_close"), key_hints, since_key, pal),
        _ => Tip::default(),
    };
    (gate.took(ui, response.as_ref()), tip, rect)
}

/// A window's title on the first row of its head, as a [`Dialog`] sets its
/// own ([`modal_title`]: the 16-point semibold in the text colour, wrapped
/// where it runs long, three lines at most), clear of the close at its
/// right. Returns where the body starts: 20 points under the title, on a
/// pixel.
pub(crate) fn window_title(ui: &Ui, window: Window, title: &str, pal: &Pal) -> f32 {
    let inner = window.inner;
    let title = modal_title(ui, title, (inner.width() - CLOSE_ROOM).max(1.0), pal.text);
    let h = title.h;
    title.paint(ui, inner.min);
    (inner.min.y + h + MODAL_GAP).round_to_pixels(ui.pixels_per_point()).round_ui()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        super::super::panel::fonts(&ctx);
        ctx
    }

    /// One pass over a `size` screen with `events`, `run` drawing it.
    fn pass(ctx: &egui::Context, size: Vec2, events: Vec<egui::Event>, run: &mut dyn FnMut(&mut Ui)) -> egui::FullOutput {
        // Styled as every host styles the context first.
        style_once(ctx, &Pal::now());
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| run(ui));
        // No GPU here to take the font atlas: let go of it on purpose, or
        // epaint's debug check fails the drop.
        out.textures_delta.clear();
        out
    }

    #[test]
    fn a_meter_lights_whole_segments_only_and_all_of_them_only_when_done() {
        assert_eq!(meter_lit(41, 100, 10), 4, "the canvas's 41%");
        assert_eq!(meter_lit(1204, 2930, 10), 4);
        assert_eq!(meter_lit(99, 100, 10), 9, "a tenth short lights nine");
        assert_eq!(meter_lit(100, 100, 10), 10);
        assert_eq!(meter_lit(7, 3, 10), 10, "past the total is done, no more");
        assert_eq!(meter_lit(0, 100, 10), 0);
        assert_eq!(meter_lit(5, 0, 10), 0, "nothing to do lights nothing");
        assert_eq!(meter_lit(u64::MAX, u64::MAX, 10), 10, "no overflow on the way");
    }

    #[test]
    fn the_window_moves_only_to_keep_the_caret_in_view() {
        // A short line never scrolls.
        assert_eq!(scroll_to_caret(0.0, 40.0, 80.0, 200.0), 0.0);
        // The caret at the end of a long line: just in view, a point spare.
        assert_eq!(scroll_to_caret(0.0, 500.0, 500.0, 200.0), 301.0);
        // Back a little: the window stays where it was.
        assert_eq!(scroll_to_caret(301.0, 450.0, 500.0, 200.0), 301.0);
        // Back past its left edge: the window follows the caret, no further.
        assert_eq!(scroll_to_caret(301.0, 120.0, 500.0, 200.0), 120.0);
        // The line shrank under a window scrolled far: never past its end.
        assert_eq!(scroll_to_caret(301.0, 150.0, 150.0, 200.0), 0.0);
    }

    #[test]
    fn a_composition_is_spliced_in_at_the_caret_and_masked_with_the_value() {
        let input = Input::new("abcd", 2).focused(true, "xy");
        assert_eq!(field_line(&input), ("abxycd".to_string(), 4, 2..4));
        let masked = Input::new("pässe", 9).focused(true, "ü").masked();
        assert_eq!(field_line(&masked), ("••••••".to_string(), 6, 5..6), "the caret clamped to the value's end");
        let idle = Input::new("abcd", 2).focused(false, "xy");
        assert_eq!(field_line(&idle), ("abcd".to_string(), 2, 2..2), "an unfocused field composes nothing");
    }

    #[test]
    fn the_caret_point_stays_in_the_box_and_follows_a_composition() {
        let ctx = context();
        let size = vec2(400.0, 200.0);
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(220.0, FIELD_H));
        let long = "/Volumes/NAS/Field Recordings 2024/a very long folder name/track.flac";
        let caret_of = |ctx: &egui::Context, input: Input| -> Pos2 {
            let mut at = None;
            for _ in 0..2 {
                let _ = pass(ctx, size, Vec::new(), &mut |ui| {
                    let pal = Pal::now();
                    at = field_box(ui, Id::new("probe-field"), rect, &input, &pal).caret;
                });
            }
            at.expect("a focused field says where its caret is")
        };
        let at_start = caret_of(&ctx, Input::new(long, 0).focused(true, ""));
        assert!((at_start.x - (rect.min.x + FIELD_PAD)).abs() <= 1.0, "the caret at the start of the box: {at_start:?}");
        assert!(at_start.y > rect.center().y && at_start.y <= rect.max.y, "the caret's foot, inside the box: {at_start:?}");

        let at_end = caret_of(&ctx, Input::new(long, long.chars().count()).focused(true, ""));
        let view = rect.shrink2(vec2(FIELD_PAD, 0.0));
        assert!(at_end.x >= view.min.x && at_end.x < view.max.x, "a long line scrolls the caret into view: {at_end:?}");
        assert!(at_end.x > view.max.x - 4.0, "at the view's right end: {at_end:?}");

        let plain = caret_of(&ctx, Input::new("ab", 1).focused(true, ""));
        let composing = caret_of(&ctx, Input::new("ab", 1).focused(true, "かな"));
        assert!(composing.x > plain.x + 8.0, "the caret stands after the composition: {plain:?} {composing:?}");

        let mut unfocused = Some(Pos2::ZERO);
        let _ = pass(&ctx, size, Vec::new(), &mut |ui| {
            unfocused = field_box(ui, Id::new("idle-field"), rect, &Input::new(long, 3), &Pal::now()).caret;
        });
        assert_eq!(unfocused, None, "no caret without the keyboard");
    }

    #[test]
    fn a_modal_swallows_presses_beside_its_window_and_reports_its_close() {
        let ctx = context();
        let size = vec2(800.0, 500.0);
        let over = Rect::from_min_max(pos2(200.0, 0.0), pos2(800.0, 500.0));
        let beneath_clicked = Cell::new(false);
        let closed = Cell::new(false);
        let id = Id::new("probe-modal");
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            if ui.interact(over, Id::new("beneath"), Sense::click()).clicked() {
                beneath_clicked.set(true);
            }
            let shown = Dialog::new(id, over, 480.0, "Add a user").show(ui, &pal, |ui| {
                ui.add_space(120.0);
            });
            if shown.closed {
                closed.set(true);
            }
        };
        // Where the window stood: centred on `over`, its close at its top
        // right, as tall as it last took.
        let window = |ctx: &egui::Context| {
            let close = ctx.read_response(id.with("close")).expect("the close is drawn").rect.center();
            let h = ctx.data(|d| d.get_temp::<f32>(id.with("height"))).expect("the window took a height");
            let w = 2.0 * (close.x + 8.0 + MODAL_PAD - over.center().x);
            Rect::from_center_size(over.center(), vec2(w, h))
        };
        let click = |at: Pos2| -> Vec<Vec<egui::Event>> {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            vec![vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let at = window(&ctx);

        assert!(over.contains_rect(at), "the window stands in the room: {at:?}");
        assert!((at.center().x - over.center().x).abs() < 1.0, "centred in the room, not the screen");
        assert!((at.height() - (2.0 * MODAL_PAD + TITLE_H + MODAL_GAP + 120.0)).abs() < 1.0, "its body's height: {at:?}");
        for events in click(pos2(over.min.x + 20.0, over.min.y + 20.0)) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(!beneath_clicked.get(), "the scrim swallowed the press");
        assert!(!closed.get());
        let close = pos2(at.max.x - MODAL_PAD - 8.0, at.min.y + MODAL_PAD + TITLE_H / 2.0);
        for events in click(close) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(closed.get(), "the close button reports its click");
    }

    #[test]
    fn a_rooms_row_stays_raised_while_the_pointer_is_on_a_control_in_it() {
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let cols = [Col::left("User", 0.0), Col::center("Admin", 60.0)];
        let hovered = Cell::new(false);
        let tick_at = Cell::new(Pos2::ZERO);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            Table::new(Id::new("probe-table"), &cols, 3).show(ui, &pal, |ui, i, row| {
                let at = row.cell(1).center();
                let _ = checkbox(ui, Id::new("probe-tick").with(i), at, false, &pal);
                if i == 0 {
                    hovered.set(row.hovered);
                    tick_at.set(at);
                }
            });
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let at = tick_at.get();
        let mut out = None;
        for _ in 0..2 {
            out = Some(pass(&ctx, size, vec![egui::Event::PointerMoved(at)], &mut run));
        }
        assert_eq!(out.map(|o| o.platform_output.cursor_icon), Some(CursorIcon::PointingHand), "the tick box has the pointer");
        assert!(hovered.get(), "and its row stays raised under it");
    }

    /// Every text a pass drew, as laid out, with where.
    fn texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
                _ => None,
            })
            .collect()
    }

    fn click_events(at: Pos2) -> Vec<Vec<egui::Event>> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        vec![vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
    }

    #[test]
    fn the_cells_marks_and_keys_come_off_a_label() {
        assert_eq!(bare("• running"), "running");
        assert_eq!(bare("◂ Keep it"), "Keep it");
        assert_eq!(bare("Add folder ▸"), "Add folder");
        assert_eq!(bare("✓ claimed "), "claimed");
        assert_eq!(unkeyed("y copy"), ("copy", Some("y")));
        assert_eq!(unkeyed("^T test"), ("test", Some("^T")));
        assert_eq!(unkeyed("/ filter"), ("filter", Some("/")));
        assert_eq!(unkeyed("Switch client ▸"), ("Switch client ▸", None), "a word of its own is no key");
        assert_eq!(unkeyed("open"), ("open", None));
    }

    #[test]
    fn figures_are_cut_out_of_a_sentence_in_order_and_the_rest_kept() {
        let (font, figure, c) = (body(14.0), mono(12.5), Color32::WHITE);
        let parts = with_figures(" — music → /srv/b · 3m 2s", &["/srv/b", "3m 2s"], font.clone(), figure.clone(), c);
        let words: Vec<(&str, bool)> = parts.iter().map(|(s, f, _)| (s.as_str(), *f == figure)).collect();
        assert_eq!(words, [(" — music → ", false), ("/srv/b", true), (" · ", false), ("3m 2s", true)]);
        let none = with_figures("nothing here", &["", "zz"], font.clone(), figure, c);
        assert_eq!(none.len(), 1, "a figure not found is passed over");
    }

    #[test]
    fn columns_narrow_together_only_where_the_flexible_one_would_starve() {
        let cols = || vec![Col::left("A", 200.0), Col::left("B", 0.0), Col::left("C", 100.0)];
        let wide = fitted(1000.0, cols(), 120.0, 0.4);
        assert_eq!(wide.iter().map(|c| c.w).collect::<Vec<_>>(), [200.0, 0.0, 100.0], "room enough: the canvas's");
        let narrow = fitted(400.0, cols(), 120.0, 0.4);
        let (a, c) = (narrow[0].w, narrow[2].w);
        assert!(a < 200.0 && c < 100.0 && (a / c - 2.0).abs() < 0.05, "narrowed together: {a} {c}");
        let floor = fitted(100.0, cols(), 120.0, 0.4);
        assert_eq!(floor[0].w, 80.0, "never under the floor's share");
    }

    #[test]
    fn a_rooms_parts_stand_inside_the_canvas_margins() {
        let (body, note) = room_rects(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 420.0)));
        assert_eq!(body.min, pos2(24.0, 20.0));
        assert_eq!(note.max, pos2(776.0, 406.0));
        assert_eq!(note.height(), NOTE_H);
        assert_eq!(note.min.y - body.max.y, ROOM_GAP);
    }

    #[test]
    fn text_pieces_cut_label_and_wrap_as_the_canvas_sets_them() {
        let ctx = context();
        let size = vec2(600.0, 400.0);
        let mut got = Vec::new();
        let out = pass(&ctx, size, Vec::new(), &mut |ui| {
            // A path cut at its start keeps its leaf, and no accent torn off
            // its letter after the ellipsis.
            let path = "/srv/e\u{301}te\u{301}/recordings/leaf";
            let (cut, was) = cut_start(ui, path, mono(12.5), 90.0);
            got.push((cut.clone(), was));
            let (whole, was) = cut_start(ui, "/srv", mono(12.5), 90.0);
            got.push((whole, was));
            let pal = Pal::now();
            label_at(ui, pos2(10.0, 20.0), "Destination · another drive", 400.0, &pal);
            // Two lines at most, the second cut; and a floor that leaves out
            // a line that would cross it.
            let long = "word ".repeat(80);
            let two = Para::new(&long, body(13.0), pal.text).rows(2).paint(ui, pos2(10.0, 60.0), 200.0);
            got.push((format!("{}", (two.height() / (13.0 * 1.3)).round()), false));
            let floored = Para::new(&long, body(13.0), pal.text).floor(60.0 + 3.0 * 13.0 * 1.3 + 0.5).paint(ui, pos2(300.0, 60.0), 200.0);
            got.push((format!("{}", floored.height() > 3.0 * 13.0 * 1.3), false));
            let hung = Para::new("Users who hold it lose it", body(13.0), pal.text).lead("−").paint(ui, pos2(10.0, 200.0), 400.0);
            got.push((format!("{}", hung.min.x), false));
        });
        assert!(got[0].1 && got[0].0.starts_with('…') && got[0].0.ends_with("leaf"), "{:?}", got[0]);
        assert!(!got[0].0.starts_with("…\u{301}"), "no mark torn from its letter");
        assert_eq!(got[1], ("/srv".to_string(), false), "a short path stays whole");
        let drawn = texts(&out);
        assert!(drawn.iter().any(|(t, _)| t == "DESTINATION"), "the head in capitals: {drawn:?}");
        let hint = drawn.iter().find(|(t, _)| t == "· another drive").expect("the hint, from its dot");
        let head = drawn.iter().find(|(t, _)| t == "DESTINATION").expect("the head").1;
        assert!(hint.1.min.x > head.max.x + 4.0, "a space after the head");
        assert_eq!(got[2].0, "2", "two lines, no more");
        let dash = drawn.iter().find(|(t, _)| t == "−").expect("the lead in a column of its own").1;
        let words = drawn.iter().find(|(t, _)| t.starts_with("Users who")).expect("the words").1;
        assert!(words.min.x >= dash.max.x + 7.0, "the words hang beside the dash: {dash:?} {words:?}");
    }

    #[test]
    fn a_foot_lays_its_buttons_from_either_end_and_says_which_was_clicked() {
        let ctx = context();
        let size = vec2(600.0, 200.0);
        let row = Rect::from_min_size(pos2(20.0, 50.0), vec2(500.0, FORM_BUTTON_H));
        let clicked = Cell::new(None);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let got = foot_at(ui, Id::new("probe-foot"), row, &[("◂ up", false)], &[("close", false), ("Add ▸", true)], None, &pal);
            if got.is_some() {
                clicked.set(got);
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let drawn = texts(&out);
        assert!(drawn.iter().any(|(t, _)| t == "UP") && drawn.iter().any(|(t, _)| t == "ADD"), "bare words: {drawn:?}");
        let first = ctx.read_response(Id::new("probe-foot").with(0usize)).expect("start").rect;
        let last = ctx.read_response(Id::new("probe-foot").with(2usize)).expect("end").rect;
        assert_eq!((first.min.x, last.max.x), (row.min.x, row.max.x), "from the left, to the right");
        let close = ctx.read_response(Id::new("probe-foot").with(1usize)).expect("close").rect;
        assert!((last.min.x - close.max.x - 10.0).abs() < 0.01, "10 points apart");
        for events in click_events(close.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(clicked.get(), Some(1), "counted from the start");
    }

    #[test]
    fn an_unfocused_long_field_is_cut_with_an_ellipsis_and_a_focused_one_shows_no_torn_letter() {
        let ctx = context();
        let size = vec2(400.0, 200.0);
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(160.0, FIELD_H));
        let long = "mstrfed1:eyJ0IjoiYWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXoifQ";
        let out = pass(&ctx, size, Vec::new(), &mut |ui| {
            let _ = field_box(ui, Id::new("probe-idle"), rect, &Input::new(long, 0).mono(), &Pal::now());
        });
        let shape = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == long => Some(t.galley.clone()),
                _ => None,
            })
            .expect("the line drawn");
        assert!(shape.size().x <= rect.width() - 2.0 * FIELD_PAD + 0.5, "cut to the box: {}", shape.size().x);
        assert!(shape.rows[0].row.glyphs.last().is_some_and(|g| g.chr == '…'), "with an ellipsis");
        // Scrolled to its end, the first letter in view starts at or after
        // the view's edge.
        let galley = shape;
        assert_eq!(whole_glyph(&galley, 0.0), 0.0);
        let x = whole_glyph(&galley, 3.0);
        assert!(x >= 3.0 && galley.rows[0].row.glyphs.iter().any(|g| (g.pos.x - x).abs() < 0.01), "a letter's edge: {x}");
    }

    #[test]
    fn a_modal_comes_up_at_its_top_however_it_was_left_scrolled() {
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-scroller");
        let up = Cell::new(true);
        let at = Cell::new(0usize);
        // Where the last pass drew rows 0 and 29 (egui's own record of a
        // widget can be a discarded pass's).
        let first = Cell::new(Rect::NOTHING);
        let last = Cell::new(Rect::NOTHING);
        let mut run = |ui: &mut Ui| {
            if !up.get() {
                return;
            }
            let pal = Pal::now();
            let _ = Dialog::new(id, over, 400.0, "Rows").show(ui, &pal, |ui| {
                for i in 0..30 {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    match i {
                        0 => first.set(rect),
                        29 => last.set(rect),
                        _ => {}
                    }
                    if i == at.get() {
                        reveal(ui, id, i, rect);
                    }
                }
            });
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let home = first.get().min.y;
        // The keys move to the last row: within the one frame, with no
        // other input, the body stands where it shows it.
        at.set(29);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let row = last.get();
        assert!(row.max.y <= size.y - 16.0 - 24.0 + 0.5, "the cursor's row whole in the body: {row:?}");
        assert!(first.get().min.y < home - 100.0, "the body scrolled");
        // Down for a pass, then up again: at its top on its first pass.
        up.set(false);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        up.set(true);
        at.set(0);
        let _ = pass(&ctx, size, Vec::new(), &mut run);

        assert!((first.get().min.y - home).abs() < 0.5, "at its top: {:?} for {home}", first.get());
    }

    #[test]
    fn a_gate_has_no_close_and_wears_the_warnings_gold_and_its_title_wraps_whole() {
        let ctx = context();
        let size = vec2(600.0, 400.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-gate");
        let title = "Remove Boards of Canada - Music Has the Right to Children (1998) [FLAC] from Transmission?";
        let answered = Cell::new(None);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let sentences = vec![Para::new("The files stay.", body(14.0), pal.gold), Para::new("Only the record goes.", body(14.0), pal.gold)];
            if let Some(go) = gate(ui, id, over, title, sentences, ["Keep", "Remove"], &pal).inner {
                answered.set(Some(go));
            }
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert!(ctx.read_response(id.with("close")).is_none(), "no close");
        let galley = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == title => Some(t.galley.clone()),
                _ => None,
            })
            .expect("the title");
        assert!(galley.rows.len() >= 2, "wrapped, its question kept");
        assert!(!galley.elided, "never cut short");
        assert_eq!(galley.job.sections[0].format.color, Pal::now().gold, "in the warning's gold");
        let drawn = texts(&out);
        let at = |s: &str| drawn.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s} drawn: {drawn:?}")).1;
        assert!((at("Only the record goes.").min.y - at("The files stay.").max.y - 6.0).abs() < 0.5, "its sentences 6 points apart");
        let keep = ctx.read_response(id.with("foot").with(0usize)).expect("the safe choice").rect;
        assert!(keep.min.y - at("Only the record goes.").max.y >= 20.0 - 0.5, "the foot 20 points under them");
        for events in click_events(keep.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(answered.get(), Some(false), "the safe choice keeps");
    }

    #[test]
    fn a_held_modal_keeps_its_top_as_its_body_grows() {
        let ctx = context();
        let size = vec2(600.0, 500.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-held");
        let rows = Cell::new(0usize);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let _ = Dialog::new(id, over, 400.0, "Path").hold(200.0).show(ui, &pal, |ui| {
                ui.add_space(20.0);
                for _ in 0..rows.get() {
                    ui.add_space(30.0);
                }
            });
        };
        let close_y = |ctx: &egui::Context| ctx.read_response(id.with("close")).expect("the close").rect.center().y;
        for _ in 0..2 {
            let _ = pass(&ctx, size, Vec::new(), &mut run);
        }
        let short = close_y(&ctx);
        rows.set(6);
        for _ in 0..2 {
            let _ = pass(&ctx, size, Vec::new(), &mut run);
        }
        assert!((close_y(&ctx) - short).abs() < 0.5, "the title held where it stood");
    }

    #[test]
    fn a_pinned_foot_stands_whole_under_the_bodys_view_while_a_long_body_scrolls_over_it() {
        let ctx = context();
        let id = Id::new("probe-footed");
        for (h, rows) in [(500.0, 3), (300.0, 30)] {
            let size = vec2(600.0, h);
            let over = Rect::from_min_size(Pos2::ZERO, size);
            let mut run = |ui: &mut Ui| {
                let pal = Pal::now();
                let dialog = Dialog::new(id, over, 400.0, "Sheet").foot(54.0);
                let room = dialog.body_room(ui);
                assert!(room.y <= h - 32.0 - 2.0 * MODAL_PAD - TITLE_H - MODAL_GAP - 54.0 + 0.01, "the foot's room is the body's no more: {room:?}");
                let _ = dialog.show_footed(
                    ui,
                    &pal,
                    |ui| {
                        for k in 0..rows {
                            line(ui, 24.0, &format!("row {k:02}"), body(14.0), pal.text);
                        }
                    },
                    |ui, _| {
                        ui.add_space(20.0);
                        line(ui, 34.0, "FOOT", body(14.0), pal.text);
                    },
                );
            };
            let mut out = pass(&ctx, size, Vec::new(), &mut run);
            for _ in 0..2 {
                out = pass(&ctx, size, Vec::new(), &mut run);
            }
            let clipped = |words: &str| {
                out.shapes.iter().find_map(|c| match &c.shape {
                    Shape::Text(t) if t.galley.text() == words => Some((Rect::from_min_size(t.pos, t.galley.size()), c.clip_rect)),
                    _ => None,
                })
            };
            let (foot, clip) = clipped("FOOT").expect("the foot drawn");
            assert!(clip.contains_rect(foot) && foot.max.y <= h - 16.0 - MODAL_PAD + 0.5, "{h}: the foot whole in the window: {foot:?} in {clip:?}");
            let (first, view) = clipped("row 00").expect("the body drawn");
            assert!(first.min.y >= view.min.y - 0.5, "{h}: the body from its top");
            if rows == 30 {
                assert!(view.max.y <= foot.min.y - 20.0 + 0.5, "{h}: the scrolled body's view ends over the foot's room: {view:?} over {foot:?}");
            } else {
                // Row 00's middle 12 under the body's top; the foot's line
                // 20 under the three rows, its middle 17 into it.
                let want = first.center().y - 12.0 + 3.0 * 24.0 + 20.0 + 17.0;
                assert!((foot.center().y - want).abs() < 1.0, "a short body: the foot right under it: {first:?} {foot:?}");
            }
        }
    }

    /// Every one-line text a pass drew with where it stands and what
    /// clipped it.
    fn clipped_texts(out: &egui::FullOutput) -> Vec<(String, Rect, Rect)> {
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.rows.len() == 1 => Some((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()), c.clip_rect)),
                _ => None,
            })
            .collect()
    }

    /// The one-line texts a pass drew torn by their clip's foot or its top:
    /// in view in part, not whole.
    fn torn(out: &egui::FullOutput) -> Vec<String> {
        let cut = |r: Rect, edge: f32| edge > r.min.y + 0.5 && edge < r.max.y - 0.5;
        clipped_texts(out).into_iter().filter(|(_, r, clip)| clip.intersects(*r) && (cut(*r, clip.max.y) || cut(*r, clip.min.y))).map(|(t, ..)| t).collect()
    }

    #[test]
    fn a_pinned_head_stands_whole_over_the_bodys_view_wherever_the_body_is_scrolled() {
        let ctx = context();
        let id = Id::new("probe-headed");
        let size = vec2(600.0, 340.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let at = Cell::new(0usize);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let dialog = Dialog::new(id, over, 400.0, "Sheet").head(44.0).foot(54.0);
            let room = dialog.body_room(ui);
            assert!(room.y <= size.y - 32.0 - 2.0 * MODAL_PAD - TITLE_H - MODAL_GAP - 44.0 - 54.0 + 0.01, "the head's room is the body's no more: {room:?}");
            let _ = dialog.show_pinned(
                ui,
                &pal,
                |ui| {
                    line(ui, 30.0, "HEAD", body(14.0), pal.text);
                },
                |ui| {
                    for k in 0..30 {
                        let row = line(ui, 24.0, &format!("row {k:02}"), body(14.0), pal.text);
                        if k == at.get() {
                            reveal(ui, id, k, row);
                        }
                    }
                },
                |ui, _| {
                    ui.add_space(20.0);
                    line(ui, 34.0, "FOOT", body(14.0), pal.text);
                },
            );
        };
        let settle = |run: &mut dyn FnMut(&mut Ui)| {
            let mut out = pass(&ctx, size, Vec::new(), run);
            for _ in 0..2 {
                out = pass(&ctx, size, Vec::new(), run);
            }
            out
        };
        let out = settle(&mut run);
        let find = |out: &egui::FullOutput, words: &str| clipped_texts(out).into_iter().find(|(t, ..)| t == words).unwrap_or_else(|| panic!("{words:?} drawn"));
        let (_, head, clip) = find(&out, "HEAD");
        assert!(clip.contains_rect(head), "the head whole: {head:?} in {clip:?}");
        let (_, first, view) = find(&out, "row 00");
        assert!(first.min.y >= head.max.y && view.min.y >= head.max.y - 0.5, "the body under the head: {first:?} {view:?}");
        // The keys at the last row: the body scrolls under the head, which
        // stands where it stood, whole.
        at.set(29);
        let out = settle(&mut run);
        let (_, moved, clip) = find(&out, "HEAD");
        assert!((moved.min.y - head.min.y).abs() < 0.5 && clip.contains_rect(moved), "the head held whole: {moved:?} in {clip:?}");
        let (_, last, view) = find(&out, "row 29");
        assert!(view.contains_rect(last) && view.min.y >= moved.max.y - 0.5, "the last row whole under the head: {last:?} in {view:?}");
        let (_, gone, view) = find(&out, "row 00");
        assert!(!view.intersects(gone), "the first rows scrolled away under it");
    }

    #[test]
    fn a_scrolled_bodys_view_ends_between_its_rows_and_the_keys_bring_a_row_in_tearing_none() {
        let ctx = context();
        let id = Id::new("probe-rows");
        // A body 180 points tall for rows 28 points apart: its foot falls
        // inside the seventh.
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let at = Cell::new(0usize);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let _ = Dialog::new(id, over, 400.0, "Rows").show(ui, &pal, |ui| {
                for k in 0..30 {
                    if k > 0 {
                        ui.add_space(4.0);
                    }
                    let row = line(ui, 24.0, &format!("row {k:02}"), body(14.0), pal.text);
                    if k == at.get() {
                        reveal(ui, id, k, row);
                    }
                }
            });
        };
        let settle = |run: &mut dyn FnMut(&mut Ui)| {
            let mut out = pass(&ctx, size, Vec::new(), run);
            for _ in 0..2 {
                out = pass(&ctx, size, Vec::new(), run);
            }
            out
        };
        let out = settle(&mut run);
        let view = |out: &egui::FullOutput| clipped_texts(out).into_iter().find(|(t, ..)| t == "row 00").map(|(.., clip)| clip).expect("the body drawn");
        let shown = |out: &egui::FullOutput| clipped_texts(out).into_iter().filter(|(t, r, clip)| t.starts_with("row ") && clip.contains_rect(*r)).map(|(t, ..)| t).collect::<Vec<_>>();
        assert!(torn(&out).is_empty(), "at its top, no row torn: {:?}", torn(&out));
        assert_eq!(shown(&out).len(), 6, "six rows whole, the seventh under the view's foot: {:?}", shown(&out));
        let full = size.y - 32.0 - 2.0 * MODAL_PAD - TITLE_H - MODAL_GAP;
        assert!(view(&out).height() < full - 1.0, "the view ended over the row it would cut: {:?}", view(&out));
        // The keys far down and back up: each row comes in whole, none torn
        // at either end of the view.
        for k in [20, 29, 3, 0] {
            at.set(k);
            let out = settle(&mut run);
            let row = format!("row {k:02}");
            assert!(shown(&out).contains(&row), "{row} in view: {:?}", shown(&out));
            assert!(torn(&out).is_empty(), "at {row}, no row torn: {:?}", torn(&out));
        }
        // At rest the pass asks for no other: no repaint loop.
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        assert_eq!(delay, Some(std::time::Duration::MAX), "a body at rest asks for no pass of its own");
    }

    #[test]
    fn a_body_whose_rows_say_nothing_scrolls_a_row_at_a_time_as_the_keys_step_past_its_foot() {
        let ctx = context();
        let id = Id::new("probe-silent-rows");
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let at = Cell::new(0usize);
        let (first, cursor) = (Cell::new(Rect::NOTHING), Cell::new(Rect::NOTHING));
        // Rows set at places of the body's own, as the Users room's grant
        // sets its libraries: none says where it is.
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let _ = Dialog::new(id, over, 400.0, "Rows").show(ui, &pal, |ui| {
                let w = ui.available_width();
                for k in 0..30 {
                    let (_, rect) = ui.allocate_space(vec2(w, 30.0));
                    if k == 0 {
                        first.set(rect);
                    }
                    if k == at.get() {
                        cursor.set(rect);
                        reveal(ui, id, k, rect);
                    }
                }
            });
        };
        let settle = |run: &mut dyn FnMut(&mut Ui)| {
            for _ in 0..3 {
                let _ = pass(&ctx, size, Vec::new(), run);
            }
        };
        settle(&mut run);
        let home = first.get().min.y;
        let foot = ctx.data(|d| d.get_temp::<BodyView>(id.with("view"))).expect("the body's view").view.max.y;
        let mut was = 0.0;
        let mut moved = 0;
        for k in 1..16 {
            at.set(k);
            settle(&mut run);
            let scrolled = home - first.get().min.y;
            assert!(cursor.get().max.y <= foot + 0.5, "row {k} whole in view: {:?} over {foot}", cursor.get());
            assert!(scrolled - was <= 30.0 + 0.5, "a step down moves the body a row at most, not a page: {was} then {scrolled} at row {k}");
            if scrolled > was + 0.5 {
                moved += 1;
            }
            was = scrolled;
        }
        assert!(moved >= 8, "the body followed the keys down: {moved} steps moved it");
    }

    /// The ink of the text `words` a pass drew, and what clipped it.
    fn ink_of(out: &egui::FullOutput, words: &str) -> (Rect, Rect) {
        out.shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == words => Some((t.visual_bounding_rect(), c.clip_rect)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words:?} drawn: {:?}", texts(out)))
    }

    /// A modal's body wheeled as far down as it goes, and the passes egui
    /// eases the wheel over.
    fn wheel_to_end(ctx: &egui::Context, size: Vec2, run: &mut dyn FnMut(&mut Ui)) -> egui::FullOutput {
        let turn = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -5000.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::default() };
        let _ = pass(ctx, size, vec![egui::Event::PointerMoved(pos2(size.x / 2.0, size.y / 2.0)), turn], run);
        for _ in 0..60 {
            let _ = pass(ctx, size, Vec::new(), run);
        }
        pass(ctx, size, vec![egui::Event::PointerGone], run)
    }

    #[test]
    fn a_fields_box_stands_whole_under_a_view_whose_top_cuts_only_its_label() {
        // The Torrents room's entries at the GUI's floor: the body scrolls
        // only a few points, its view's top through the field's label. The
        // label goes; its box, with the caret, stays in sight.
        let ctx = context();
        let id = Id::new("probe-field-cut");
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let (boxed, caret) = (Cell::new(Rect::NOTHING), Cell::new(None));
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let dialog = Dialog::new(id, over, 400.0, "Map vinyl");
            // Half a label more than the view holds: the body at its end has
            // its view's top through the label's capitals.
            let room = dialog.body_room(ui).y;
            let _ = dialog.show(ui, &pal, |ui| {
                let typed = field(ui, Id::new("probe-path"), "PATH AS SEEN", &Input::new("/srv", 4).focused(true, ""), &pal);
                boxed.set(typed.response.rect);
                caret.set(typed.caret);
                ui.add_space(room - FIELD_ROW_H + LABEL_H / 2.0);
            });
        };
        for _ in 0..3 {
            let _ = pass(&ctx, size, Vec::new(), &mut run);
        }
        let out = wheel_to_end(&ctx, size, &mut run);
        let view = ctx.data(|d| d.get_temp::<BodyView>(id.with("view"))).expect("the body's view").view;
        let (label, _) = ink_of(&out, "PATH AS SEEN");
        assert!(label.min.y < view.min.y, "the body scrolled into its label: {label:?} over {view:?}");
        assert!(view.min.y >= label.max.y - 0.5, "the label left out whole, none of its capitals torn: {label:?} under {view:?}");
        let boxed = boxed.get();
        assert!(view.expand(0.5).contains_rect(boxed), "the box whole in view: {boxed:?} in {view:?}");
        let caret = caret.get().expect("the focused field's caret");
        assert!(view.contains(caret - vec2(0.0, 1.0)), "its caret in sight, where the candidates float: {caret:?} in {view:?}");
    }

    #[test]
    fn a_line_shows_whole_where_the_views_foot_cuts_only_the_empty_room_under_its_words() {
        // The Federation mint at the GUI's default size: the view's foot
        // reached a line of ticks' room under its boxes, never its boxes or
        // its words, and the line went. A label, a check line, a line of
        // ticks and a list's row each say where their words are, not their
        // row's room, so each stands whole there; the keyboard's check
        // line, its look as tall as its row, goes whole instead.
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        for (k, (piece, row_h)) in [("label", LABEL_H), ("check", HIT), ("ticks", 32.0), ("list", 34.0), ("focused", HIT)].into_iter().enumerate() {
            let id = Id::new("probe-room-under").with(k);
            let mut run = |ui: &mut Ui| {
                let pal = Pal::now();
                let dialog = Dialog::new(id, over, 400.0, "Rows");
                let room = dialog.body_room(ui).y;
                let _ = dialog.show(ui, &pal, |ui| {
                    // The row's foot 2 points under the view's.
                    ui.add_space(room - row_h + 2.0);
                    match piece {
                        "label" => {
                            label(ui, "LIBRARIES", &pal);
                        }
                        "check" | "focused" => {
                            let _ = check_line(ui, Id::new("probe-check"), true, "server audio", "", piece == "focused", &pal);
                        }
                        "ticks" => {
                            let items = [("kids".to_string(), false), ("radio-archive".to_string(), true)];
                            let _ = tick_grid(ui, Id::new("probe-ticks"), &items, None, 3, row_h, &pal);
                        }
                        _ => {
                            let (rect, _) = list_row(ui, Id::new("probe-list"), row_h, false, &pal);
                            text(ui, pos2(rect.min.x + 12.0, rect.center().y), "b11c0d0e0b", mono(12.5), pal.text, rect.width(), Align2::LEFT_CENTER);
                        }
                    }
                    ui.add_space(60.0);
                });
            };
            let mut out = pass(&ctx, size, Vec::new(), &mut run);
            for _ in 0..2 {
                out = pass(&ctx, size, Vec::new(), &mut run);
            }
            let words = match piece {
                "label" => "LIBRARIES",
                "check" | "focused" => "server audio",
                "ticks" => "radio-archive",
                _ => "b11c0d0e0b",
            };
            let (ink, clip) = ink_of(&out, words);
            if piece == "focused" {
                assert!(clip.max.y <= ink.min.y + 0.5, "the keyboard's line goes whole, its look never torn: {ink:?} under {clip:?}");
            } else {
                assert!(clip.expand(0.5).contains_rect(ink), "{piece}: its words whole in view: {ink:?} in {clip:?}");
            }
        }
    }

    #[test]
    fn a_views_foot_ends_over_a_forms_button_whose_words_it_would_cut_and_never_hides_a_gates() {
        // Federation's new ticket at the GUI's default size: the view's foot
        // ran a few points into its buttons, a sliver of them under the
        // ticket. A form's buttons are a row down to their words: a view
        // whose foot would cut the words ends over the buttons; one whose
        // foot falls under the words lets them stand, read and clicked; a
        // gate's answers are never hidden for the view's foot.
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        for (k, (gate_foot, shown)) in [(false, 6.0), (false, 28.0), (true, 6.0)].into_iter().enumerate() {
            let id = Id::new("probe-foot-cut").with(k);
            let button = Cell::new(Rect::NOTHING);
            let mut run = |ui: &mut Ui| {
                let pal = Pal::now();
                let dialog = Dialog::new(id, over, 400.0, "Ticket");
                let room = dialog.body_room(ui).y;
                let _ = dialog.show(ui, &pal, |ui| {
                    // The buttons' top `shown` points over the view's foot.
                    ui.add_space(room - shown);
                    button.set(Rect::from_min_size(ui.cursor().min, vec2(1.0, FORM_BUTTON_H)));
                    if gate_foot {
                        let _ = answers(ui, Id::new("probe-answers"), &Answers { keep: "Keep", lead: false, go: Some("Remove"), also: &[] }, &pal);
                    } else {
                        let _ = foot(ui, Id::new("probe-foot"), &[], &[("Done", true)], None, &pal);
                    }
                    ui.add_space(60.0);
                });
            };
            for _ in 0..3 {
                let _ = pass(&ctx, size, Vec::new(), &mut run);
            }
            let view = ctx.data(|d| d.get_temp::<BodyView>(id.with("view"))).expect("the body's view").view;
            let top = button.get().min.y;
            if k == 0 {
                assert!(view.max.y <= top + 0.5, "no sliver of the button: the view ends over it: {view:?} over {top}");
            } else {
                let why = if gate_foot { "a gate's answers" } else { "the words whole" };
                assert!(view.max.y >= top + shown - 0.5, "{why}: the buttons stand under the view's foot: {view:?} over {top}");
            }
        }
    }

    #[test]
    fn a_list_hung_over_a_modal_stops_inside_its_frame_over_its_pinned_foot() {
        let ctx = context();
        let size = vec2(600.0, 400.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        for footed in [true, false] {
            let id = Id::new("probe-hung-over").with(footed);
            let (window, floor, foot) = (Cell::new(Rect::NOTHING), Cell::new(0.0), Cell::new(Rect::NOTHING));
            let mut run = |ui: &mut Ui| {
                let pal = Pal::now();
                let dialog = Dialog::new(id, over, 400.0, "Sheet").foot(if footed { 54.0 } else { 0.0 });
                let shown = dialog.show_footed(
                    ui,
                    &pal,
                    |ui| {
                        for k in 0..6 {
                            line(ui, 24.0, &format!("row {k}"), body(14.0), pal.text);
                        }
                    },
                    |ui, _| {
                        ui.add_space(20.0);
                        foot.set(line(ui, 34.0, "FOOT", body(14.0), pal.text));
                    },
                );
                window.set(shown.window);
                floor.set(hung_floor(ui, id).expect("the modal's floor"));
                // Ten entries hung from under the body's first row: more
                // than stand over the foot or inside the frame.
                let top = shown.window.min.y + MODAL_PAD + TITLE_H + MODAL_GAP + 24.0;
                let frame = hung_frame(pos2(shown.window.min.x + 120.0, top), 160.0, 10);
                let words = |ui: &Ui, k: usize, room: Rect, _on: bool| {
                    text(ui, room.left_center(), &format!("entry {k}"), body(14.0), pal.text, room.width(), Align2::LEFT_CENTER);
                };
                let _ = hung_over(ui, id.with("list"), id, frame, Some(0), 10, 10, |_| None, &pal, words);
            };
            let mut out = pass(&ctx, size, Vec::new(), &mut run);
            for _ in 0..2 {
                out = pass(&ctx, size, Vec::new(), &mut run);
            }
            let entries: Vec<Rect> = clipped_texts(&out).into_iter().filter(|(t, ..)| t.starts_with("entry ")).map(|(_, r, _)| r).collect();
            assert!(!entries.is_empty() && entries.len() < 10, "{footed}: some entries, not all: {}", entries.len());
            let lowest = entries.iter().map(|r| r.max.y).fold(0.0, f32::max);
            assert!(lowest <= floor.get() && floor.get() <= window.get().max.y - MODAL_PAD + 0.5, "{footed}: inside the frame: {lowest} over {} in {:?}", floor.get(), window.get());
            if footed {
                assert!(floor.get() <= foot.get().min.y - 20.0 + 0.5, "over the pinned foot's room: {} over {:?}", floor.get(), foot.get());
            }
        }
    }

    #[test]
    fn a_list_that_hangs_shows_the_entries_that_keep_its_cursor_in_sight() {
        assert_eq!(hung_first(None, 5, 8), 0);
        assert_eq!(hung_first(Some(2), 5, 8), 0, "the cursor in the first five: from the top");
        assert_eq!(hung_first(Some(5), 5, 8), 1, "the cursor just past them: the list a step down");
        assert_eq!(hung_first(Some(7), 5, 8), 3, "on the last: the last five");
        assert_eq!(hung_first(Some(7), 10, 8), 0, "room for all: from the top");
    }

    #[test]
    fn a_lit_field_inks_its_words_in_the_accent_only_while_it_has_the_keyboard() {
        let ctx = context();
        let size = vec2(400.0, 200.0);
        let pal = Pal::now();
        for (focused, lit, ink) in [(true, true, pal.accent), (false, true, pal.text), (true, false, pal.text)] {
            let mut run = |ui: &mut Ui| {
                let input = Input::new("Car music", 9).focused(focused, "");
                let input = if lit { input.lit() } else { input };
                let _ = field_box(ui, Id::new("probe-lit"), Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, FIELD_H)), &input, &Pal::now());
            };
            let out = pass(&ctx, size, Vec::new(), &mut run);
            let colors: Vec<Color32> = out
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    Shape::Text(t) if t.galley.text() == "Car music" => Some(t.galley.job.sections.iter().map(|s| s.format.color).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            assert!(!colors.is_empty() && colors.iter().all(|c| *c == ink), "focused {focused}, lit {lit}: {colors:?}");
        }
    }

    #[test]
    fn an_empty_table_says_so_on_its_first_rows_line_and_takes_no_more_room() {
        let ctx = context();
        let size = vec2(600.0, 400.0);
        let cols = [Col::left("Name", 0.0)];
        let after = Cell::new(0.0);
        let out = pass(&ctx, size, Vec::new(), &mut |ui| {
            let top = ui.cursor().min.y;
            let _ = Table::new(Id::new("probe-empty"), &cols, 0).empty("(nothing added yet)").show(ui, &Pal::now(), |_, _, _| {});
            after.set(ui.cursor().min.y - top);
        });
        let words = texts(&out);
        let said = words.iter().find(|(t, _)| t == "(nothing added yet)").expect("the words").1;
        assert!((said.center().y - (TABLE_HEAD + 20.0)).abs() < 1.0, "on the first row's line: {said:?}");
        assert!((after.get() - (TABLE_HEAD + 40.0)).abs() < 0.5, "the headings and one row: {}", after.get());
    }

    #[test]
    fn a_fresh_listing_starts_at_its_top_and_a_revealed_row_comes_in_on_its_pass() {
        let ctx = context();
        let size = vec2(400.0, 400.0);
        let key = Cell::new(1u32);
        let cursor = Cell::new(Some(25usize));
        let reveal_row = Cell::new(None);
        let rows = std::cell::RefCell::new(Vec::new());
        let mut run = |ui: &mut Ui| {
            rows.borrow_mut().clear();
            let t = Table::new(Id::new("probe-list"), &[], 40)
                .headless()
                .row_height(30.0)
                .height(150.0)
                .cursor(cursor.get())
                .reveal(reveal_row.take())
                .content(Id::new(key.get()));
            let _ = t.show(ui, &Pal::now(), |_, i, row| {
                // Whole in the view: what a row shows.
                if row.rect.min.y >= -0.5 && row.rect.max.y <= 150.5 {
                    rows.borrow_mut().push(i);
                }
            });
        };
        let drawn = |i: usize| rows.borrow().contains(&i);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!(drawn(25) && !drawn(0), "the cursor brought in on the first pass");
        // Another listing, its cursor on its first row: at its top.
        key.set(2);
        cursor.set(Some(0));
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!(drawn(0) && !drawn(25), "a new listing at its top");
        // A row revealed, the cursor left where it is.
        reveal_row.set(Some(30));
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!(drawn(30), "revealed on the pass it is asked for");
    }

    #[test]
    fn a_click_in_a_rows_trail_is_no_rows_and_shows_no_hand() {
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let cols = [Col::left("User", 0.0)];
        let picked = Cell::new(None);
        let mut run = |ui: &mut Ui| {
            let shown = Table::new(Id::new("probe-trail"), &cols, 3).trail(50.0).show(ui, &Pal::now(), |_, _, _| {});
            if shown.row.is_some() {
                picked.set(shown.row);
            }
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let in_trail = pos2(size.x - 20.0, 34.0 + 20.0);
        let mut last = None;
        for events in click_events(in_trail) {
            last = Some(pass(&ctx, size, events, &mut run));
        }
        assert_eq!(picked.get(), None, "the trail selects nothing");
        assert_ne!(last.map(|o| o.platform_output.cursor_icon), Some(CursorIcon::PointingHand), "and shows no hand");
        for events in click_events(pos2(40.0, 34.0 + 20.0)) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(picked.get(), Some(0), "the selection area does");
    }

    #[test]
    fn a_state_lines_cadence_stands_only_where_the_whole_line_fits_beside_it() {
        let ctx = context();
        let pal = Pal::now();
        let parts = [("running".to_string(), strong(14.0), pal.ok), (" — music → /srv/backup".to_string(), body(14.0), pal.text)];
        let polls = cadence("polls every 2 s", &pal);
        let figure: Vec<(&str, bool)> = polls.iter().map(|(s, f, _)| (s.as_str(), *f == mono(12.0))).collect();
        assert_eq!(figure, [("polls every ", false), ("2", true), (" s", false)], "the figure alone in the monospace, the unit's space the words'");
        assert_eq!(figure_in("reloads every 30 s"), "30");
        assert_eq!(figure_in("every 1,5 s."), "1,5", "a decimal comma kept, the sentence's point not");
        assert_eq!(figure_in("at 12:30, daily"), "12:30");
        assert_eq!(figure_in("never"), "");
        let (wide, narrow) = (Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 20.0)), Rect::from_min_size(pos2(0.0, 40.0), vec2(220.0, 20.0)));
        let out = pass(&ctx, vec2(800.0, 200.0), Vec::new(), &mut |ui| {
            let _ = state_line(ui, wide, pal.ok, &parts, &polls);
            let _ = state_line(ui, narrow, pal.ok, &parts, &polls);
        });
        let drawn = texts(&out);
        let right: Vec<Rect> = drawn.iter().filter(|(t, _)| t == "polls every 2 s").map(|(_, r)| *r).collect();
        assert_eq!(right.len(), 1, "on the wide row only: {drawn:?}");
        assert!((right[0].max.x - wide.max.x).abs() < 1.0 && wide.contains(right[0].center()), "at the wide row's end: {right:?}");
        let words: Vec<Rect> = drawn.iter().filter(|(t, _)| t.starts_with("running — music")).map(|(_, r)| *r).collect();
        assert_eq!(words.len(), 2, "the state in one run on each row: {drawn:?}");
        assert!(words.iter().all(|r| (r.min.x - 16.0).abs() < 0.5), "from the indent: {words:?}");
        assert!(words[1].max.x <= narrow.max.x + 0.5, "and cut to the narrow row: {words:?}");
    }

    #[test]
    fn a_rooms_foot_tells_its_story_only_with_nothing_busy_and_no_note() {
        let ctx = context();
        let pal = Pal::now();
        let story = [("music → /srv/backup".to_string(), body(13.0), pal.text)];
        let row = |y: f32| Rect::from_min_size(pos2(0.0, y), vec2(500.0, NOTE_H));
        let note = ("could not reach the server".to_string(), true);
        let out = pass(&ctx, vec2(600.0, 240.0), Vec::new(), &mut |ui| {
            foot_line(ui, row(0.0), None, None, &story, &pal);
            foot_line(ui, row(40.0), Some("saving…"), Some(&note), &story, &pal);
            foot_line(ui, row(80.0), None, Some(&note), &story, &pal);
            // A busy line with no words is none: the folder list asked for
            // as one types blanked the note, and the story with it.
            foot_line(ui, row(120.0), Some(""), Some(&note), &story, &pal);
            foot_line(ui, row(160.0), Some(""), None, &story, &pal);
        });
        let drawn = texts(&out);
        // The rows each line stands on, told by its middle, which sits within
        // a point and a half of its row's: the system's UI face stands a run a
        // point higher or lower on one platform than on another (San Francisco
        // on a Mac, Segoe on Windows), and which row says what is the point.
        let rows = |s: &str| {
            drawn.iter().filter(|(t, _)| t == s).map(|(_, r)| r.center().y)
                .map(|y| {
                    let top = (y / 40.0).floor() * 40.0;
                    assert!((y - (top + NOTE_H / 2.0)).abs() <= 1.5, "{s:?} centred in its row: {drawn:?}");
                    top
                })
                .collect::<Vec<f32>>()
        };
        assert_eq!(rows(&story[0].0), [0.0, 160.0], "the story with nothing else to say alone: {drawn:?}");
        assert_eq!(rows("saving…"), [40.0], "busy wins over the note");
        assert_eq!(rows("! could not reach the server"), [80.0, 120.0], "the note, an error behind its mark, over the story");
    }

    /// A form's refusal, in the gold beside its button, leads with the mark
    /// as the cells' does (Users' password said it with one in the terminal
    /// and without in the window), and is cut to the same room.
    #[test]
    fn a_foots_refusal_leads_with_its_mark_and_is_cut_short_of_the_button() {
        let ctx = context();
        let pal = Pal::now();
        let long = "the server refused it ".repeat(12);
        let row = |y: f32| Rect::from_min_size(pos2(20.0, y), vec2(500.0, FORM_BUTTON_H));
        let out = pass(&ctx, vec2(600.0, 240.0), Vec::new(), &mut |ui| {
            let _ = foot_at(ui, Id::new("probe-refused"), row(20.0), &[], &[("Save", true)], Some("a password is needed"), &pal);
            let _ = foot_at(ui, Id::new("probe-long"), row(100.0), &[], &[("Save", true)], Some(long.as_str()), &pal);
        });
        let drawn = texts(&out);
        let at = |s: &str| drawn.iter().find(|(t, _)| t.starts_with(s)).unwrap_or_else(|| panic!("{s} drawn: {drawn:?}")).1;
        assert!((at("! a password is needed").min.x - 20.0).abs() < 0.5, "from the row's left: {drawn:?}");
        let button = ctx.read_response(Id::new("probe-long").with(0usize)).expect("the button").rect;
        assert!(at("! the server refused it").max.x <= button.min.x - 16.0 + 0.5, "16 short of the button: {drawn:?}");
    }

    #[test]
    fn a_short_fields_note_stands_beside_its_box_where_it_fits_and_under_it_where_not() {
        let ctx = context();
        let note = "a-z, 0-9 and dashes";
        let boxes = std::cell::RefCell::new(Vec::new());
        let out = pass(&ctx, vec2(800.0, 400.0), Vec::new(), &mut |ui| {
            let pal = Pal::now();
            let input = Input::new("field-recordings", 0);
            for (k, (top, w)) in [(0.0, 600.0), (200.0, 300.0)].into_iter().enumerate() {
                let column = Rect::from_min_size(pos2(20.0, top), vec2(w, 150.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
                let typed = field_beside(&mut child, Id::new("probe-beside").with(k), "Name", &input, 264.0, note, &pal);
                boxes.borrow_mut().push(typed.response.rect);
            }
        });
        let boxes = boxes.into_inner();
        let notes: Vec<Rect> = texts(&out).into_iter().filter(|(t, _)| t == note).map(|(_, r)| r).collect();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert_eq!(boxes[0].width(), 264.0, "the box its own width, not the column's");
        assert!((notes[0].min.x - (boxes[0].max.x + 16.0)).abs() < 0.5, "16 points beside the box: {notes:?} {boxes:?}");
        assert!((notes[0].center().y - boxes[0].center().y).abs() < 1.0, "on its line");
        assert!(notes[1].min.y >= boxes[1].max.y && (notes[1].min.x - boxes[1].min.x).abs() < 0.5, "under it where it does not fit");
    }

    #[test]
    fn a_cells_tip_is_registered_only_where_its_words_were_cut() {
        let ctx = context();
        let cols = [Col::left("Name", 60.0), Col::left("Path", 0.0)];
        let _ = pass(&ctx, vec2(600.0, 300.0), Vec::new(), &mut |ui| {
            let _ = Table::new(Id::new("probe-tips"), &cols, 1).show(ui, &Pal::now(), |ui, _, row| {
                let _ = cell_tipped(ui, row, 0, "a long name that runs on", "whole", body(14.0), Color32::WHITE, Id::new("probe-cut"));
                let _ = cell_tipped(ui, row, 1, "short", "whole", body(14.0), Color32::WHITE, Id::new("probe-whole"));
            });
        });
        assert!(ctx.read_response(Id::new("probe-cut")).is_some(), "a tip over the cut cell");
        assert!(ctx.read_response(Id::new("probe-whole")).is_none(), "none over the whole one");
    }

    #[test]
    fn a_groups_ring_reaches_past_the_column_round_what_was_drawn_since_its_top() {
        let ctx = context();
        let got = Cell::new(Rect::NOTHING);
        let _ = pass(&ctx, vec2(600.0, 400.0), Vec::new(), &mut |ui| {
            let column = Rect::from_min_max(pos2(100.0, 50.0), pos2(400.0, 300.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
            let top = child.cursor().min.y;
            child.add_space(40.0);
            got.set(ring_since(&child, top, &Pal::now()));
        });
        assert_eq!(got.get(), Rect::from_min_max(pos2(92.0, 48.0), pos2(408.0, 92.0)));
    }

    #[test]
    fn a_ticket_broken_anywhere_fills_its_lines_where_its_marks_would_end_them_short() {
        let ctx = context();
        let ticket = format!("mstrfed1:{}", "eyJ0-Ijoi_YWJj".repeat(12));
        let glyph = Cell::new(0.0);
        let out = pass(&ctx, vec2(800.0, 400.0), Vec::new(), &mut |ui| {
            glyph.set(width_of(ui, "m", mono(12.5)));
            let _ = Para::new(&ticket, mono(12.5), Color32::WHITE).anywhere().paint(ui, pos2(10.0, 10.0), 200.0);
            let _ = Para::new(&ticket, mono(12.5), Color32::WHITE).paint(ui, pos2(400.0, 10.0), 200.0);
        });
        let galleys: Vec<(Pos2, std::sync::Arc<egui::Galley>)> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == ticket => Some((t.pos, t.galley.clone())),
                _ => None,
            })
            .collect();
        // The narrowest of the lines a wrap ended, the last left out.
        let shortest = |left: bool| {
            let galley = &galleys.iter().find(|(at, _)| (at.x < 200.0) == left).expect("both drawn").1;
            let ended = &galley.rows[..galley.rows.len() - 1];
            ended.iter().map(|r| r.rect().width()).fold(f32::INFINITY, f32::min)
        };
        let glyph = glyph.get();
        assert!(shortest(true) > 200.0 - 2.0 * glyph, "every line filled: {}", shortest(true));
        assert!(shortest(false) < 200.0 - 4.0 * glyph, "a dash ends the default's lines short: {}", shortest(false));
    }

    #[test]
    fn a_verdict_hangs_its_words_beside_its_mark_in_two_lines_at_most() {
        let ctx = context();
        let pal = Pal::now();
        let long = "connection failed: ".to_string() + &"the daemon refused the request ".repeat(12);
        let out = pass(&ctx, vec2(800.0, 300.0), Vec::new(), &mut |ui| {
            let _ = verdict(ui, pos2(10.0, 10.0), 300.0, "reachable — Transmission 4.0.6", &["4.0.6"], pal.ok, Some(true));
            let _ = verdict(ui, pos2(10.0, 100.0), 300.0, &long, &[], pal.gold, Some(false));
            let _ = verdict(ui, pos2(400.0, 10.0), 300.0, "checking the path…", &[], pal.dim, None);
            // Nothing to say has no mark: a "!" alone would warn of nothing.
            let _ = verdict(ui, pos2(400.0, 100.0), 300.0, "", &[], pal.gold, Some(false));
        });
        let drawn = texts(&out);
        let at = |s: &str| drawn.iter().find(|(t, _)| t.starts_with(s)).unwrap_or_else(|| panic!("{s} drawn: {drawn:?}")).1;
        assert!((at("reachable").min.x - 30.0).abs() < 0.5, "the words 20 points in, beside the mark");
        assert!((at("checking").min.x - 400.0).abs() < 0.5, "no mark, no indent");
        assert!(at("connection failed").height() < 3.0 * 13.5 * 1.3 - 1.0, "two lines at most");
        // What the pass drew that is no text, by where it stands.
        let marks_in = |x0: f32, x1: f32| {
            out.shapes
                .iter()
                .filter(|c| !matches!(c.shape, Shape::Text(_)))
                .map(|c| c.shape.visual_bounding_rect())
                .filter(|r| r.is_positive() && r.min.x >= x0 && r.max.x <= x1)
                .count()
        };
        assert_eq!(marks_in(5.0, 25.0), 1, "the check before its words, and no dash before the others");
        let bangs: Vec<Rect> = drawn.iter().filter(|(t, _)| t == "!").map(|(_, r)| *r).collect();
        assert_eq!(bangs.len(), 1, "a warning's mark, typed, and none for no words: {drawn:?}");
        assert!((bangs[0].center().x - 16.0).abs() < 0.5, "where the check stands: {:?}", bangs[0]);
        let stands = |s: &str| baselines(&out).into_iter().find(|(t, _)| t.starts_with(s)).expect("drawn").1[0].1;
        assert!((stands("!") - stands("connection failed")).abs() < 0.6, "on its words' baseline");
        assert_eq!(marks_in(395.0, 415.0), 0, "and none for the third");
    }

    /// A warning's paragraph starts its words where the text "! " puts
    /// them, so one under a warning set in a single line stands on its edge
    /// (the Libraries room's Name window has the two), and its wrapped lines
    /// hang under them. Its mark is the words' face, on their baseline, where
    /// a figure in the monospace comes first; and no words have no mark.
    #[test]
    fn a_warnings_paragraph_starts_its_words_where_its_marks_text_would() {
        let ctx = context();
        let ink = Color32::WHITE;
        let long = "nobody signs in until a user is added ".repeat(4);
        let out = pass(&ctx, vec2(800.0, 400.0), Vec::new(), &mut |ui| {
            let _ = Para::new(&warned("one line"), body(13.0), ink).paint(ui, pos2(10.0, 10.0), 700.0);
            let _ = Para::warned(&long, body(13.0), ink).paint(ui, pos2(10.0, 60.0), 300.0);
            let parts = figured("3 of them failed", &[], body(13.0), mono(12.5), ink);
            let _ = Para::runs(&parts).led_by_warning(body(13.0)).paint(ui, pos2(10.0, 200.0), 300.0);
            let _ = Para::warned("", body(13.0), ink).paint(ui, pos2(10.0, 300.0), 300.0);
        });
        // Where each letter of each line of the text that starts with `s`
        // stands across the screen.
        let letters = |s: &str| -> Vec<Vec<f32>> {
            let text = out.shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Text(t) if t.galley.text().starts_with(s) => Some(t),
                _ => None,
            });
            let text = text.unwrap_or_else(|| panic!("{s:?} not drawn: {:?}", texts(&out)));
            text.galley.rows.iter().map(|row| row.row.glyphs.iter().map(|g| text.pos.x + row.pos.x + g.pos.x).collect()).collect()
        };
        let edge = letters("! one line")[0][2];
        let rows = letters("nobody signs in");
        assert!(rows.len() > 1, "it wraps");
        for row in &rows {
            assert!((row[0] - edge).abs() < 1.0, "every line starts at {edge}: {}", row[0]);
        }
        assert!((letters("3 of them failed")[0][0] - edge).abs() < 1.0, "the figure's line too");
        let bangs: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) if t.galley.text() == "!" => Some(t.galley.job.sections[0].format.font_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(bangs, [body(13.0), body(13.0)], "one mark a warning, in the words' face, and none for no words");
        let stands = |k: usize, s: &str| baselines(&out).into_iter().filter(|(t, _)| t.starts_with(s)).nth(k).expect("drawn").1[0].1;
        // The first text that starts so is the single line, then the long one's.
        assert!((stands(2, "!") - stands(0, "3 of them")).abs() < 0.6, "the mark on the figure's baseline");
    }

    /// Words set smaller than the mark that leads them (a sentence that is a
    /// figure alone) stand on its baseline: its face counts in how deep
    /// their first line stands. Were theirs alone counted, they would stand
    /// higher, and the mark hang under them.
    #[test]
    fn words_smaller_than_their_mark_stand_on_its_baseline() {
        let ctx = context();
        let out = pass(&ctx, vec2(400.0, 100.0), Vec::new(), &mut |ui| {
            let _ = Para::new("small", body(10.0), Color32::WHITE).led_by_warning(body(16.0)).paint(ui, pos2(10.0, 20.0), 300.0);
        });
        let lines = baselines(&out);
        let on = |s: &str| lines.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s:?} drawn: {lines:?}")).1[0].1;
        assert!((on("!") - on("small")).abs() < 0.1, "one baseline: {} and {}", on("!"), on("small"));
    }

    #[test]
    fn a_folder_browser_leaves_its_foot_room_and_says_when_a_folder_is_empty() {
        let ctx = context();
        let names: Vec<String> = (0..40).map(|i| format!("d{i:02}")).collect();
        let buttons = [("up", false), ("open", false), ("Add this folder", true), ("close", false)];
        let ended = Cell::new(0.0);
        let empty_at = Cell::new(Rect::NOTHING);
        let out = pass(&ctx, vec2(800.0, 600.0), Vec::new(), &mut |ui| {
            let pal = Pal::now();
            // A short modal body: the list gives way to the foot under it.
            let short = Rect::from_min_size(pos2(20.0, 20.0), vec2(400.0, 260.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(short).layout(Layout::top_down(Align::Min)));
            let _ = folder_browser(&mut child, Id::new("probe-browse"), "/srv", &names, 0, "(no folders in here)", BROWSE_ROWS, &buttons, &pal);
            ended.set(child.cursor().min.y);
            let other = Rect::from_min_size(pos2(440.0, 20.0), vec2(300.0, 260.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(other).layout(Layout::top_down(Align::Min)));
            let top = child.cursor().min.y;
            let _ = folder_browser(&mut child, Id::new("probe-empty"), "/srv/empty", &[], 0, "(no folders in here)", BROWSE_ROWS, &buttons, &pal);
            empty_at.set(Rect::from_min_max(pos2(other.min.x, top), child.cursor().min));
        });
        assert!(ended.get() <= 20.0 + 260.0 + 0.5, "the foot whole under the list: {}", ended.get());
        let foot = ctx.read_response(Id::new("probe-browse").with("foot").with(3usize)).expect("the foot's last").rect;
        assert!(foot.max.y <= 20.0 + 260.0 + 0.5, "{foot:?}");
        let said = texts(&out).into_iter().find(|(t, _)| t == "(no folders in here)").expect("the empty words").1;
        assert!((said.min.x - (440.0 + CELL_PAD)).abs() < 0.5, "on the first row's line, as a table's: {said:?}");
        let first_row = empty_at.get().min.y + 18.0 + 12.0;
        assert!((said.center().y - (first_row + FOLDER_ROW_H / 2.0)).abs() < 1.0, "{said:?} {:?}", empty_at.get());
    }

    /// Every glyph a pass drew, by the text it belongs to: its letter and
    /// its baseline on the screen.
    fn baselines(out: &egui::FullOutput) -> Vec<(String, Vec<(char, f32)>)> {
        out.shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) => {
                    let glyphs = t.galley.rows.iter().flat_map(|row| row.row.glyphs.iter().map(move |g| (g.chr, t.pos.y + row.pos.y + g.pos.y)));
                    Some((t.galley.text().to_string(), glyphs.collect()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn figures_stand_on_their_words_baseline_and_an_led_on_their_small_letters() {
        let ctx = context();
        let pal = Pal::now();
        let mut leds = Vec::new();
        let out = pass(&ctx, vec2(1200.0, 400.0), Vec::new(), &mut |ui| {
            // A figure in its sentence, wrapped as a verdict wraps it.
            let parts = with_figures("reachable — Transmission 4.0.6 · RPC 17", &["4.0.6", "17"], body(13.5), mono(12.5), pal.ok);
            let _ = Para::runs(&parts).rows(2).paint(ui, pos2(10.0, 20.0), 900.0);
            // And in one line of runs, centred on its row.
            let _ = runs(ui, pos2(10.0, 100.0), &with_figures("polls every 30 s", &["30"], body(13.0), mono(12.0), pal.dim), 600.0, Align2::LEFT_CENTER);
            // Two lines centred on one point, apart, at a size that shows
            // a face's own centring.
            let _ = text(ui, pos2(10.0, 200.0), "words", body(40.0), pal.text, 400.0, Align2::LEFT_CENTER);
            let _ = text(ui, pos2(500.0, 200.0), "4096", mono(40.0), pal.text, 400.0, Align2::LEFT_CENTER);
            leds = vec![led_mid(ui, 200.0, &body(40.0), false), led_mid(ui, 200.0, &strong(40.0), true)];
        });
        let lines = baselines(&out);
        let all = |s: &str| lines.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s:?} drawn: {lines:?}")).1.clone();
        let spread = |glyphs: &[(char, f32)]| {
            let ys = glyphs.iter().filter(|(c, _)| c.is_alphanumeric()).map(|(_, y)| *y);
            ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min)
        };
        let verdict = all("reachable — Transmission 4.0.6 · RPC 17");
        assert!(spread(&verdict) <= 1.0, "the version and the number on the words' baseline: {verdict:?}");
        let cadence = all("polls every 30 s");
        assert!(spread(&cadence) <= 1.0, "{cadence:?}");
        let (words, figure) = (all("words"), all("4096"));
        let (b_words, b_figure) = (words[0].1, figure[0].1);
        assert!((b_words - b_figure).abs() <= 1.0, "a monospace line centred beside words sits on their baseline: {b_words} {b_figure}");
        // The LED: on the middle of the small letters' ink, as "words" drew
        // them ("w", "o", "r" and "s"; the "d" reaches higher), within a
        // point, the band's edges and the baseline each landing on a pixel —
        // not on the line's middle, which the room a face leaves for accents
        // over them puts several points higher in Segoe UI, and the room
        // Calibri leaves under them 4 lower; and higher on capitals than on
        // small letters.
        let small = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == "words" => {
                    let row = &t.galley.rows[0];
                    let ink = row.row.glyphs.iter().filter(|g| g.chr != 'd').map(|g| {
                        let top = t.pos.y + row.pos.y + g.pos.y + g.uv_rect.offset.y;
                        (top, top + g.uv_rect.size.y)
                    });
                    Some(ink.fold((f32::MAX, f32::MIN), |(a, b), (top, foot)| (a.min(top), b.max(foot))))
                }
                _ => None,
            })
            .expect("\"words\" drawn");
        let middle = (small.0 + small.1) / 2.0;
        assert!((leds[0] - middle).abs() <= 1.0, "on the small letters' middle: {leds:?}, their ink {small:?}, baseline {b_words}");
        assert!(leds[1] < leds[0], "a capital's middle is higher: {leds:?}");
    }

    /// A line's capitals stand centred where [`caps_mid`] is asked to put
    /// them, in either weight and at any size, or up to a pixel over it, as
    /// the letters' own ink shows; and the line's place is a whole pixel,
    /// which egui's rounding leaves as it is.
    #[test]
    fn a_lines_capitals_stand_centred_on_the_middle_caps_mid_is_asked_for() {
        let ctx = context();
        let pal = Pal::now();
        let lines = [(body(60.0), "HEN"), (strong(60.0), "HIM"), (body(13.0), "HUE"), (strong(12.5), "HIT")];
        let mid = |k: usize| 60.0 + 80.0 * k as f32;
        let out = pass(&ctx, vec2(600.0, 400.0), Vec::new(), &mut |ui| {
            for (k, (font, words)) in lines.iter().enumerate() {
                let at = pos2(10.0, caps_mid(ui, Rangef::new(mid(k) - 40.0, mid(k) + 40.0), font));
                let _ = text(ui, at, words, font.clone(), pal.text, 500.0, Align2::LEFT_CENTER);
            }
        });
        for (k, (font, words)) in lines.iter().enumerate() {
            let ink = out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == *words => {
                    let row = &t.galley.rows[0];
                    let glyph = &row.row.glyphs[0];
                    let top = t.pos.y + row.pos.y + glyph.pos.y + glyph.uv_rect.offset.y;
                    Some((top, top + glyph.uv_rect.size.y, t.pos.y))
                }
                _ => None,
            });
            let (top, foot, at) = ink.expect("the line drawn");
            let off = (top + foot) / 2.0 - mid(k);
            assert!((-1.0..=0.02).contains(&off), "{font:?}: its H from {top} to {foot}, about {}", mid(k));
            assert!((at - at.round()).abs() <= 0.02, "{font:?}: the line at {at}");
        }
    }

    /// A line on a row too short for its capitals to stand centred and its
    /// feet inside stands higher, so that the feet of its letters stay in the
    /// row, in either weight and at every scale: 13-point words with their
    /// lowest letters on a 14-point row. In the Mac's face a 13-point line
    /// with its capitals centred on a 16-point row ran a pixel under it.
    #[test]
    fn a_line_on_a_short_row_keeps_its_feet_inside_it() {
        let pal = Pal::now();
        let lines = [(body(13.0), "Gypsy jig (quickly), pocz\u{105}tek"), (strong(13.0), "Gypsy jig [quickly], pocz\u{105}tek"), (body(12.5), "Qualquer can\u{e7}\u{e3}o")];
        let row = |k: usize| Rangef::new(40.0 + 30.0 * k as f32, 54.0 + 30.0 * k as f32);
        for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let ctx = context();
            style_once(&ctx, &pal);
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 200.0))), ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            let mut out = ctx.run_ui(input, |ui| {
                for (k, (font, words)) in lines.iter().enumerate() {
                    let at = pos2(10.0, caps_mid(ui, row(k), font));
                    let _ = text(ui, at, words, font.clone(), pal.text, 580.0, Align2::LEFT_CENTER);
                }
            });
            out.textures_delta.clear();
            for (k, (_, words)) in lines.iter().enumerate() {
                let foot = out.shapes.iter().find_map(|c| match &c.shape {
                    Shape::Text(t) if t.galley.text() == *words => Some(t.pos.round_to_pixels(ppp).y + t.galley.mesh_bounds.max.y),
                    _ => None,
                });
                let foot = foot.expect("the line drawn");
                assert!(foot <= row(k).max + 0.01, "{ppp}: {words:?} to {foot}, its row to {}", row(k).max);
            }
        }
    }

    /// Where a line stands on its baseline is read where egui drew its first
    /// letter, at every scale, in the UI face at any size, on a row of any
    /// depth under the face's ascent. egui stands the letter on the row's
    /// height in whole pixels and reports that height rounded to a 32nd of a
    /// point. Read off the reported height, a letter egui stood on a pixel's
    /// half rounded the other way: with egui's own Ubuntu Light for the UI
    /// face, at 150 %, the queue's count stood a pixel under Files' line one
    /// beside it, on cells of every size.
    #[test]
    fn a_lines_baseline_is_read_where_egui_drew_its_first_letter() {
        let ctx = context();
        let mut off = Vec::new();
        for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0))), ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            let mut out = ctx.run_ui(input, |ui| {
                for size in (40..=64).map(|q| q as f32 / 4.0) {
                    let lay = |height: Option<f32>| {
                        let mut job = LayoutJob::default();
                        job.append("Hx", 0.0, TextFormat { font_id: body(size), line_height: height, ..Default::default() });
                        ui.painter().layout_job(job)
                    };
                    let ascent = lay(None).rows[0].row.glyphs[0].font_ascent;
                    for depth in (1..=10).map(|half| half as f32 / 2.0) {
                        let galley = lay(Some(ascent + depth));
                        let row = &galley.rows[0];
                        let drawn = row.pos.y + row.row.glyphs[0].pos.y;
                        if first_baseline(&galley) != Some(drawn) {
                            off.push(format!("{size} points at {ppp}, {depth} under the ascent: {:?}, drawn on {drawn}", first_baseline(&galley)));
                        }
                    }
                }
            });
            out.textures_delta.clear();
        }
        assert!(off.is_empty(), "{} lines read off where egui drew them, first {:?}", off.len(), off.first());
    }

    #[test]
    fn a_tags_words_are_one_line_of_what_egui_draws() {
        for (tag, line) in [
            ("Intro", "Intro"),
            ("Intro\n", "Intro"),
            ("Part 1\r\nPart 2", "Part 1Part 2"),
            ("\tA \u{7}B", "A B"),
            ("\u{2764}\u{fe0f} Song", "\u{2764} Song"),
            ("\n", ""),
            ("", ""),
        ] {
            assert_eq!(one_line(tag), line, "{tag:?}");
        }
        assert!(matches!(one_line("Intro"), Cow::Borrowed(_)), "copied only where something is dropped");
    }

    /// The rows of a list that a field narrows are told to the host, those on
    /// view and the thumb's column with them, for once the list is narrowed and
    /// the thumb gone, rows stand there; and the 5 points round them where egui has
    /// a press be a row's, which in a window it is not: the window's own ground is
    /// right under the pointer there. No other list tells any, and once taken they
    /// are gone.
    #[test]
    fn a_narrowed_tables_rows_are_told_to_the_host_once() {
        let ctx = context();
        const TOP: f32 = 20.0;
        let size = vec2(600.0, TOP + 250.0);
        let told_in = |in_a_window: bool, len: usize, narrowed: bool, press: Option<Pos2>| {
            let (mut told, mut opened) = (None, None);
            // (egui brings a bar in over a few passes.)
            for turn in 0..11 {
                let button = |pos: Pos2, pressed: bool| {
                    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() }
                };
                let events = match (turn, press) {
                    (8, Some(at)) => vec![egui::Event::PointerMoved(at)],
                    (9, Some(at)) => vec![button(at, true)],
                    (10, Some(at)) => vec![button(at, false)],
                    _ => Vec::new(),
                };
                let size = if in_a_window { vec2(600.0, 600.0) } else { size };
                pass(&ctx, size, events, &mut |ui| {
                    let mut list = |ui: &mut Ui| {
                        ui.add_space(TOP);
                        let table = Table::new(Id::new("probe-narrowed").with((len, narrowed)), &[], len).headless();
                        let shown = table.narrowed(narrowed).show(ui, &Pal::now(), |_, _, _| {});
                        opened = opened.or(shown.row);
                    };
                    if in_a_window {
                        let over = Rect::from_min_size(Pos2::ZERO, size);
                        let _ = Dialog::new(Id::new("probe-window"), over, 400.0, "Path").show(ui, &Pal::now(), &mut list);
                    } else {
                        list(ui);
                    }
                    told = take_narrowed(ui.ctx());
                    assert_eq!(take_narrowed(ui.ctx()), None, "taken once");
                });
            }
            (told, opened)
        };
        let told = |len: usize, narrowed: bool, press: Option<Pos2>| told_in(false, len, narrowed, press);
        for (len, foot, what) in [(3, 120.0, "three rows of 40"), (20, 240.0, "six whole rows of twenty, and the thumb")] {
            let rows = told(len, true, None).0.expect(what).shrink(5.0);
            let (from, to) = (pos2(0.0, TOP), pos2(size.x, TOP + foot));
            assert!(rows.min.distance(from) < 0.5 && rows.max.distance(to) < 0.5, "{what}: {rows:?}");
        }
        for (up, row) in [(4.0, Some(0)), (6.0, None)] {
            let at = pos2(300.0, TOP - up);
            let (rows, opened) = told(3, true, Some(at));
            assert_eq!((opened, rows.is_some_and(|rows| rows.contains(at))), (row, row.is_some()), "a press {up} points over the first row");
        }
        let in_a_window = told_in(true, 3, true, None).0.expect("the window's rows");
        for (up, row) in [(-1.0, Some(0)), (1.0, None), (4.0, None)] {
            let at = pos2(in_a_window.center().x, in_a_window.min.y - up);
            let (rows, opened) = told_in(true, 3, true, Some(at));
            assert_eq!((opened, rows.is_some_and(|rows| rows.contains(at))), (row, row.is_some()), "in a window, a press {up} points over them");
        }
        assert_eq!(told(3, false, None), (None, None), "a list no field narrows");
        assert_eq!(told(0, true, None), (None, None), "an empty one");
    }

    #[test]
    fn a_table_ends_on_whole_rows_and_leaves_its_thumb_room_while_it_overflows() {
        assert_eq!(whole_rows(250.0, 40.0), 240.0);
        assert_eq!(whole_rows(240.0, 40.0), 240.0, "a view of whole rows keeps them");
        assert_eq!(whole_rows(30.0, 40.0), 30.0, "less than a row stays what it is");

        let ctx = context();
        let size = vec2(600.0, 30.0 + 4.0 + 250.0);
        let cols = [Col::left("Name", 0.0)];
        let drawn: std::cell::RefCell<Vec<(usize, Rect)>> = Default::default();
        let clip = Cell::new(Rect::NOTHING);
        let run_with = |len: usize| {
            drawn.borrow_mut().clear();
            let out = pass(&ctx, size, Vec::new(), &mut |ui| {
                let _ = Table::new(Id::new("probe-whole").with(len), &cols, len).cursor(Some(0)).show(ui, &Pal::now(), |ui, i, row| {
                    drawn.borrow_mut().push((i, row.rect));
                    clip.set(ui.clip_rect());
                });
            });
            (out, drawn.borrow().clone())
        };
        // Twenty rows in 250 points: a view of six whole rows, none cut at
        // its foot, every row BAR_ROOM short of the edge, and the thumb
        // there.
        // (egui brings a bar in over a few passes.)
        for _ in 0..8 {
            let _ = run_with(20);
        }
        let (out, rows) = run_with(20);
        let view_foot = 34.0 + 240.0;
        assert!((clip.get().max.y - view_foot).abs() < 0.5, "the view ends with the sixth row: {:?}", clip.get());
        let seen: Vec<Rect> = rows.iter().map(|(_, r)| *r).filter(|r| r.intersects(clip.get().shrink(0.5))).collect();
        assert!(seen.iter().all(|r| clip.get().contains_rect(*r)), "whole rows only: {rows:?}");
        assert_eq!(seen.len(), 6, "{rows:?}");
        assert!(rows.iter().all(|(_, r)| (r.max.x - (size.x - BAR_ROOM)).abs() < 0.5), "room for the thumb: {rows:?}");
        let ring = rows[0].1;
        let thumbs: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) if (r.rect.width() - THUMB_W).abs() < 0.5 && r.rect.max.x > size.x - 1.0 && r.fill.a() > 0 => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(thumbs.len(), 1, "the thumb at the edge: {thumbs:?}");
        assert!(!thumbs[0].intersects(ring.shrink(0.5)), "clear of the cursor's ring: {:?} {ring:?}", thumbs[0]);
        assert!(thumbs[0].max.y <= view_foot + 0.5, "in the view: {:?}", thumbs[0]);
        // Three rows fit: the whole width, and no thumb.
        let (_, rows) = run_with(3);
        assert!(rows.iter().all(|(_, r)| (r.max.x - size.x).abs() < 0.5), "{rows:?}");
    }

    #[test]
    fn a_tick_box_lights_its_own_edge_under_the_pointer_wherever_it_stands() {
        let ctx = context();
        let pal = Pal::now();
        let size = vec2(600.0, 300.0);
        let cols = [Col::left("User", 0.0), Col::center("Admin", 60.0)];
        let tick_at = Cell::new(Pos2::ZERO);
        let card_at = Cell::new(Rect::NOTHING);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            Table::new(Id::new("probe-ticks"), &cols, 2).height(80.0).show(ui, &pal, |ui, i, row| {
                let at = row.cell(1).center();
                let _ = tick_mark(ui, at, false, pal.ok, &pal);
                if i == 0 {
                    tick_at.set(at);
                }
            });
            ui.add_space(20.0);
            let top = ui.cursor().min.y;
            let _ = tick_card(ui, Id::new("probe-card"), true, "Accept requests", "anyone may ask", false, &pal);
            card_at.set(Rect::from_min_size(pos2(ui.max_rect().min.x, top), vec2(ui.max_rect().width(), 60.0)));
        };
        // The edge each tick box was drawn with, by its centre.
        let edges = |out: &egui::FullOutput| -> Vec<(Pos2, Color32)> {
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    Shape::Rect(r) if (r.rect.width() - BOX).abs() < 0.5 && r.stroke.width > 0.0 => Some((r.rect.center(), r.stroke.color)),
                    _ => None,
                })
                .collect()
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let box_at = tick_at.get();
        let edge_of = |out: &egui::FullOutput, at: Pos2| edges(out).into_iter().find(|(c, _)| c.distance(at) < 1.0).map(|(_, e)| e);
        // On the box: its own edge lights, though the row takes the click.
        let mut out = None;
        for _ in 0..2 {
            out = Some(pass(&ctx, size, vec![egui::Event::PointerMoved(box_at + vec2(5.0, 5.0))], &mut run));
        }
        let out = out.expect("a pass");
        assert_eq!(edge_of(&out, box_at), Some(pal.text), "the box under the pointer");
        // On the row's words: the row is raised, the box stays at rest.
        let out = pass(&ctx, size, vec![egui::Event::PointerMoved(pos2(40.0, box_at.y))], &mut run);
        assert_eq!(edge_of(&out, box_at), Some(pal.dim), "the box at rest beside the pointer");
        // A tick card: the box lights with the card the click is.
        let card = card_at.get();
        let mark = pos2(card.min.x + 24.0, card.min.y + 20.0);
        let rest = pass(&ctx, size, vec![egui::Event::PointerMoved(pos2(5.0, 5.0))], &mut run);
        assert_eq!(edge_of(&rest, mark), Some(pal.ok));
        let lit = pass(&ctx, size, vec![egui::Event::PointerMoved(card.center())], &mut run);
        assert_eq!(edge_of(&lit, mark), Some(lift(pal.ok, 70)), "the box's own edge, not only the card's");
    }

    #[test]
    fn ticks_wrap_and_narrow_their_columns_before_they_cut_a_name() {
        // The federate form's libraries at its 512 points: the long name's
        // column as wide as it wants, the others sharing what is left.
        let wants = [87.0, 117.0, 181.0, 80.0, 99.0, 70.0];
        let cols = grid_columns(&wants, 512.0, 8.0, 3);
        assert_eq!(cols.len(), 3);
        assert!(cols[2] >= 181.0 && cols[0] >= 87.0 && cols[1] >= 117.0, "no name cut: {cols:?}");
        assert!((cols.iter().sum::<f32>() + 16.0 - 512.0).abs() < 0.01, "the grid spans the column: {cols:?}");
        assert_eq!(grid_columns(&[60.0, 70.0, 80.0, 90.0], 512.0, 8.0, 3), vec![(512.0 - 16.0) / 3.0; 3], "short names: even columns");
        assert_eq!(grid_columns(&[300.0, 300.0, 300.0], 512.0, 8.0, 3).len(), 1, "a column fewer, then one");
        assert_eq!(grid_columns(&[700.0], 512.0, 8.0, 3), vec![512.0], "one too long for any column is cut");

        // The add form's six libraries in a line too short for them: two
        // lines, every one placed, none past the line's end.
        let wants = [110.0, 120.0, 180.0, 95.0, 105.0, 90.0];
        let placed = flow(&wants, 608.0, 4.0);
        assert_eq!(placed.len(), 6, "every library has its tick");
        assert_eq!(placed.iter().map(|(line, ..)| *line).max(), Some(1), "wrapped once: {placed:?}");
        assert!(placed.iter().all(|(_, x, w)| x + w <= 608.0 + 0.01), "{placed:?}");
        assert_eq!(placed[4], (1, 0.0, 105.0), "the next line starts at the left");
        assert_eq!(flow(&[700.0, 50.0], 608.0, 4.0), vec![(0, 0.0, 608.0), (1, 0.0, 50.0)], "one wider than a line is cut to it");

        // Drawn: the long name whole, beside the others.
        let ctx = context();
        let names = ["archive", "audiobooks", "field-recordings-2024", "music", "podcasts", "vinyl"];
        let items: Vec<(String, bool)> = names.iter().map(|n| (n.to_string(), true)).collect();
        let out = pass(&ctx, vec2(600.0, 300.0), Vec::new(), &mut |ui| {
            let column = Rect::from_min_size(pos2(20.0, 20.0), vec2(512.0, 200.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
            let _ = tick_grid(&mut child, Id::new("probe-grid"), &items, Some(2), 3, TICK_H, &Pal::now());
        });
        let drawn: Vec<String> = texts(&out).into_iter().map(|(t, _)| t).collect();
        assert!(names.iter().all(|n| drawn.iter().any(|t| t == n)), "every name whole, the focused one in its semibold too: {drawn:?}");
    }

    #[test]
    fn a_cut_cells_tooltip_hangs_under_it_clear_of_the_next_rows_controls() {
        let ctx = context();
        let size = vec2(900.0, 400.0);
        // The folder column narrower than its path's tooltip, as Libraries'
        // is: a tooltip left-aligned under it would reach the box beyond.
        let cols = [Col::left("Name", 0.0), Col::left("Folder", 300.0), Col::center("Symlinks", 80.0)];
        let path = "/Volumes/NAS/Archive/Lossless Rips/2019 Remasters/Box Sets/and a good deal more besides";
        let boxes: std::cell::RefCell<Vec<Rect>> = Default::default();
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            boxes.borrow_mut().clear();
            Table::new(Id::new("probe-tips"), &cols, 3).inert().show(ui, &pal, |ui, i, row| {
                let _ = path_cell(ui, row, 1, path, mono(12.5), pal.soft, Id::new("probe-tip").with(i));
                let at = row.cell(2).center();
                let _ = checkbox(ui, Id::new("probe-box").with(i), at, false, &pal);
                boxes.borrow_mut().push(Rect::from_center_size(at, Vec2::splat(HIT)));
            });
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        // The pointer on the first row's folder, near the cell's right.
        let over = pos2(size.x - CELL_PAD - 80.0 - COL_GAP - 30.0, 34.0 + 20.0);
        let mut out = None;
        for _ in 0..3 {
            out = Some(pass(&ctx, size, vec![egui::Event::PointerMoved(over)], &mut run));
        }
        let out = out.expect("a pass");
        let tip = texts(&out).into_iter().find(|(t, _)| t == path).expect("the whole path in its tooltip").1;
        let next = boxes.borrow()[1];
        assert!(!tip.intersects(next), "the tooltip over the next row's box: {tip:?} {next:?}");
        assert!(tip.min.y > 34.0 + 40.0 - 0.5, "under the row: {tip:?}");
    }

    #[test]
    fn every_cards_glyph_stands_in_its_box() {
        let ctx = context();
        let centre = pos2(100.0, 100.0);
        for glyph in [Glyph::Folder, Glyph::User, Glyph::Tray, Glyph::Ticket, Glyph::File] {
            let out = pass(&ctx, vec2(200.0, 200.0), Vec::new(), &mut |ui| draw_glyph(ui, centre, glyph, Color32::WHITE));
            let bounds = out.shapes.iter().map(|c| c.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(bounds.is_positive(), "{glyph:?} draws");
            // Its 16 points and half its stroke either side.
            assert!(Rect::from_center_size(centre, Vec2::splat(16.0 + 2.0)).contains_rect(bounds), "{glyph:?} in its 16 points: {bounds:?}");
        }
    }

    #[test]
    fn a_scrim_over_the_ground_is_what_the_capture_measured() {
        assert_eq!(under_scrim(Color32::from_rgb(0x12, 0x13, 0x1c)), Color32::from_rgb(13, 13, 20));
        assert_eq!(under_scrim(Color32::BLACK), Color32::from_rgb(SCRIM.r(), SCRIM.g(), SCRIM.b()), "black shows the scrim alone");
    }

    // ── Pictures, steps and a button at rest ──────────────────────────────

    /// One pass that says what it uploaded and freed, which the pass
    /// helper lets go of unread: the uploads of an image `size` big, and
    /// how many textures it freed. The rest is let go of as there.
    fn pass_keeping(ctx: &egui::Context, size: [usize; 2], run: &mut dyn FnMut(&mut Ui)) -> (Vec<egui::epaint::ImageDelta>, usize) {
        style_once(ctx, &Pal::now());
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| run(ui));
        let set = out.textures_delta.set.values().flatten().filter(|d| d.image.size() == size).cloned().collect();
        let freed = out.textures_delta.free.len();
        out.textures_delta.clear();
        (set, freed)
    }

    #[test]
    fn a_picture_is_uploaded_once_and_let_go_when_it_changes() {
        let ctx = context();
        let made = Cell::new(0);
        let key = Cell::new(1u64);
        let id = Id::new("probe-picture");
        let size = [8, 2];
        let mut run = |ui: &mut Ui| {
            let handle = texture(ui.ctx(), id, key.get(), true, || {
                made.set(made.get() + 1);
                Some(egui::ColorImage::filled(size, Color32::RED))
            });
            assert!(handle.is_some(), "the picture is there");
        };
        // Uploaded on its first pass, by nearest neighbour as a crisp one;
        // never on the passes after it.
        let (first, _) = pass_keeping(&ctx, size, &mut run);
        assert_eq!(first.len(), 1, "uploaded on its first pass");
        assert_eq!(first[0].options, egui::TextureOptions::NEAREST, "a crisp one by nearest neighbour");
        for _ in 0..3 {
            let (later, _) = pass_keeping(&ctx, size, &mut run);
            assert!(later.is_empty(), "never again");
        }
        assert_eq!(made.get(), 1, "made once");
        // Another picture under the same id: made, and the old one let go.
        key.set(2);
        let (changed, freed_then) = pass_keeping(&ctx, size, &mut run);
        assert_eq!((made.get(), changed.len()), (2, 1), "the new one made and uploaded");
        let (_, freed_after) = pass_keeping(&ctx, size, &mut run);
        assert_eq!(freed_then + freed_after, 1, "and the old one freed");
        // One that cannot be made is not asked for again.
        let tries = Cell::new(0);
        for _ in 0..3 {
            let _ = pass_keeping(&ctx, size, &mut |ui| {
                let none = texture(ui.ctx(), Id::new("probe-none"), 7, false, || {
                    tries.set(tries.get() + 1);
                    None
                });
                assert!(none.is_none());
            });
        }
        assert_eq!(tries.get(), 1, "a picture that cannot be made is asked for once");
    }

    #[test]
    fn a_picture_is_drawn_whole_and_centred_in_its_rect() {
        let ctx = context();
        let drawn = Cell::new(Rect::NOTHING);
        let tall = Cell::new(Rect::NOTHING);
        let _ = pass_keeping(&ctx, [400, 100], &mut |ui| {
            let wide = texture(ui.ctx(), Id::new("probe-wide"), 1, false, || Some(egui::ColorImage::filled([400, 100], Color32::WHITE)));
            let wide = wide.expect("made");
            drawn.set(picture(ui, Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 200.0)), &wide));
            tall.set(picture(ui, Rect::from_min_size(pos2(10.0, 10.0), vec2(800.0, 50.0)), &wide));
        });
        assert_eq!(drawn.get(), Rect::from_min_size(pos2(10.0, 85.0), vec2(200.0, 50.0)), "the width it has, its shape kept, centred");
        assert_eq!(tall.get(), Rect::from_min_size(pos2(310.0, 10.0), vec2(200.0, 50.0)), "the height it has, centred across");
    }

    #[test]
    fn a_step_line_lights_the_steps_done_the_one_at_and_none_after() {
        let ctx = context();
        let pal = Pal::now();
        let at = Cell::new(Rect::NOTHING);
        let out = pass(&ctx, vec2(400.0, 100.0), Vec::new(), &mut |ui| at.set(step_leds(ui, 300.0, 50.0, 2, 4, &pal)));
        let leds: Vec<(f32, Color32)> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) if (r.rect.width() - 6.0).abs() < 0.01 && (r.rect.height() - 6.0).abs() < 0.01 => Some((r.rect.center().x, r.fill)),
                _ => None,
            })
            .collect();
        assert_eq!(leds.iter().map(|(_, c)| *c).collect::<Vec<_>>(), [pal.ok, pal.accent, pal.unlit, pal.unlit]);
        assert!(leds.windows(2).all(|w| (w[1].0 - w[0].0 - 10.0).abs() < 0.01), "6 points and 4 apart: {leds:?}");
        assert_eq!(at.get(), Rect::from_min_max(pos2(300.0 - 36.0, 47.0), pos2(300.0, 53.0)), "ending at its right");
    }

    #[test]
    fn a_button_at_rest_takes_no_click_and_shows_no_hand_but_is_hovered_for_its_tip() {
        let ctx = context();
        let size = vec2(400.0, 200.0);
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(140.0, FORM_BUTTON_H));
        let id = Id::new("probe-off");
        let (clicked, hovered) = (Cell::new(false), Cell::new(false));
        let mut run = |ui: &mut Ui| {
            let response = form_button_off(ui, id, rect, "Continue ▸", &Pal::now());
            clicked.set(clicked.get() || response.clicked());
            hovered.set(response.hovered());
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let words = texts(&out);
        let label = words.iter().find(|(t, _)| t == "CONTINUE").expect("the bare capitals");
        let color = out.shapes.iter().find_map(|c| match &c.shape {
            Shape::Text(t) if t.galley.text() == "CONTINUE" => t.galley.job.sections.first().map(|s| s.format.color),
            _ => None,
        });
        assert!(rect.contains(label.1.center()), "{label:?}");
        assert_eq!(color, Some(Pal::now().dim), "dim");
        let mut last = None;
        for events in click_events(rect.center()) {
            last = Some(pass(&ctx, size, events, &mut run));
        }
        assert!(!clicked.get(), "no click");
        assert!(hovered.get(), "hovered, for the tip");
        assert_ne!(last.map(|o| o.platform_output.cursor_icon), Some(CursorIcon::PointingHand), "no hand");
    }

    // ── Feet that stack ───────────────────────────────────────────────────

    /// Where a foot's rects stand, as (x, row, width) with the rows 44
    /// points apart: a button and the 10 under it.
    fn placed(laid: &[Rect]) -> Vec<(f32, usize, f32)> {
        laid.iter().map(|r| (r.min.x, (r.min.y / (FORM_BUTTON_H + FOOT_GAP)).round() as usize, r.width())).collect()
    }

    #[test]
    fn a_foot_keeps_one_row_where_it_fits_and_stacks_whole_where_it_does_not() {
        // All on one row: the start from the left, the end ending at the
        // right, as every board's page lays them.
        let (laid, h) = foot_layout(&[60.0, 70.0], &[80.0, 90.0], 500.0);
        assert_eq!(placed(&laid), [(0.0, 0, 60.0), (70.0, 0, 70.0), (320.0, 0, 80.0), (410.0, 0, 90.0)]);
        assert_eq!(h, FORM_BUTTON_H);
        // The browser's four from the left, in a window too narrow for
        // them: the last starts a row of its own from the left, whole.
        let (laid, h) = foot_layout(&[60.0, 80.0, 220.0, 100.0], &[], 420.0);
        assert_eq!(placed(&laid), [(0.0, 0, 60.0), (70.0, 0, 80.0), (160.0, 0, 220.0), (0.0, 1, 100.0)]);
        assert_eq!(h, 2.0 * FORM_BUTTON_H + FOOT_GAP);
        // A gate's two at the right: side by side where they fit; else the
        // one that goes through keeps the first row and the safe one comes
        // under it, both ending at the right edge.
        let (laid, _) = foot_layout(&[], &[150.0, 120.0], 400.0);
        assert_eq!(placed(&laid), [(120.0, 0, 150.0), (280.0, 0, 120.0)]);
        let (laid, h) = foot_layout(&[], &[250.0, 200.0], 400.0);
        assert_eq!(placed(&laid), [(150.0, 1, 250.0), (200.0, 0, 200.0)]);
        assert_eq!(h, 2.0 * FORM_BUTTON_H + FOOT_GAP);
        // The end clear of the start's last button, the gap between, or on
        // a row of its own.
        let (laid, _) = foot_layout(&[200.0], &[190.0], 400.0);
        assert_eq!(placed(&laid), [(0.0, 0, 200.0), (210.0, 0, 190.0)], "just fits");
        let (laid, _) = foot_layout(&[200.0], &[191.0], 400.0);
        assert_eq!(placed(&laid), [(0.0, 0, 200.0), (209.0, 1, 191.0)], "a point over");
        // A button wider than the foot takes a row, cut to it.
        let (laid, _) = foot_layout(&[], &[300.0, 40.0], 100.0);
        assert_eq!(placed(&laid), [(0.0, 1, 100.0), (60.0, 0, 40.0)]);
        assert_eq!(foot_layout(&[], &[], 300.0).1, FORM_BUTTON_H, "an empty foot keeps its row");
    }

    #[test]
    fn a_gate_in_a_narrow_room_stacks_its_answers_and_each_still_answers() {
        let ctx = context();
        let size = vec2(420.0, 500.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-narrow-gate");
        let (keep, go) = ("Keep everything where it is", "Remove it anyway");
        let answered = Cell::new(None);
        let window = Cell::new(Rect::NOTHING);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let shown = gate(ui, id, over, "Remove it?", vec![Para::new("It goes.", body(14.0), pal.gold)], [keep, go], &pal);
            window.set(shown.window);
            if let Some(went) = shown.inner {
                answered.set(Some(went));
            }
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let rect = |k: usize| ctx.read_response(id.with("foot").with(k)).unwrap_or_else(|| panic!("answer {k} drawn")).rect;
        let (safe, through) = (rect(0), rect(1));
        assert!((safe.max.x - through.max.x).abs() < 0.01 && (safe.min.y - through.max.y - FOOT_GAP).abs() < 0.01, "going through above: {safe:?} {through:?}");
        assert!(window.get().contains_rect(safe) && window.get().contains_rect(through), "both in the window: {:?}", window.get());
        let words: Vec<String> = texts(&out).into_iter().map(|(t, _)| t).collect();
        assert!(words.iter().any(|t| *t == keep.to_uppercase()) && words.iter().any(|t| *t == go.to_uppercase()), "whole: {words:?}");
        for events in click_events(through.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(answered.take(), Some(true), "going through goes through");
        for events in click_events(safe.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(answered.take(), Some(false), "the safe one keeps");
    }

    #[test]
    fn a_short_narrow_browser_gives_its_list_up_to_the_whole_stacked_foot() {
        let ctx = context();
        let names: Vec<String> = (0..40).map(|i| format!("d{i:02}")).collect();
        let buttons = [("up", false), ("open", false), ("Add this very folder here", true), ("close it", false)];
        let body = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 230.0));
        let ended = Cell::new(0.0);
        let _ = pass(&ctx, vec2(400.0, 400.0), Vec::new(), &mut |ui| {
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            let _ = folder_browser(&mut child, Id::new("probe-stack"), "/srv", &names, 0, "", 9, &buttons, &Pal::now());
            ended.set(child.cursor().min.y);
        });
        let foot = |k: usize| ctx.read_response(Id::new("probe-stack").with("foot").with(k)).expect("drawn").rect;
        assert!(foot(3).min.y > foot(0).max.y, "stacked: {:?} {:?}", foot(0), foot(3));
        assert!(ended.get() <= body.max.y + 0.5, "the whole foot in the body: {}", ended.get());
        let row = ctx.read_response(Id::new("probe-stack").with("list").with("row").with(0usize)).expect("a row kept").rect;
        assert!(foot(0).min.y - row.max.y >= 20.0 - 0.5, "the list 20 over the foot at least: {row:?}");
    }

    #[test]
    fn a_browsers_gaps_close_up_only_as_far_as_its_foot_needs() {
        // A row of the list and a foot of three rows, 122 points.
        let rest = 30.0 + 122.0;
        // Room for the path and the rest with the 12 and the 20, or more,
        // or no end to it: as drawn.
        assert_eq!(browser_gaps(18.0 + 12.0 + 20.0 + rest, rest), (12.0, 20.0));
        assert_eq!(browser_gaps(300.0, 30.0 + 78.0), (12.0, 20.0));
        assert_eq!(browser_gaps(f32::INFINITY, 30.0 + 34.0), (12.0, 20.0));
        // Two points short (a modal at the cells' floor, 200 points of body):
        // a point from each.
        assert_eq!(browser_gaps(200.0, rest), (11.0, 19.0));
        // A sum's crumbs short take nothing; half a point takes a whole one.
        assert_eq!(browser_gaps(202.0 - 0.001, rest), (12.0, 20.0));
        assert_eq!(browser_gaps(199.5, rest), (11.0, 18.0));
        // Half the two: each halved.
        assert_eq!(browser_gaps(18.0 + 16.0 + 30.0 + 34.0, 30.0 + 34.0), (6.0, 10.0));
        // More than the two together: none, and the body scrolls.
        assert_eq!(browser_gaps(150.0, rest), (0.0, 0.0));
    }

    #[test]
    fn a_browser_a_little_short_for_its_foot_closes_its_gaps_and_keeps_its_row_and_the_whole_foot() {
        let ctx = context();
        let names: Vec<String> = (0..40).map(|i| format!("d{i:02}")).collect();
        let buttons = [("up", false), ("open", false), ("Add this very folder here", true), ("close it", false)];
        let (left, w) = (20.0, 300.0);
        let foot_h = Cell::new(0.0);
        let ended = Cell::new(0.0);
        // The body three points short of the path, a row and the foot with
        // the 12 and the 20, whatever the face makes of the foot.
        let mut run = |ui: &mut Ui| {
            foot_h.set(foot_rects(ui, &buttons, &[], w).1);
            let body = Rect::from_min_size(pos2(left, 20.0), vec2(w, 18.0 + 12.0 + 30.0 + 20.0 + foot_h.get() - 3.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            let _ = folder_browser(&mut child, Id::new("probe-tight"), "/srv", &names, 5, "", 9, &buttons, &Pal::now());
            ended.set(child.cursor().min.y);
        };
        let _ = pass(&ctx, vec2(400.0, 400.0), Vec::new(), &mut run);
        let _ = pass(&ctx, vec2(400.0, 400.0), Vec::new(), &mut run);
        let bottom = 20.0 + 18.0 + 12.0 + 30.0 + 20.0 + foot_h.get() - 3.0;
        let foot = |k: usize| ctx.read_response(Id::new("probe-tight").with("foot").with(k)).expect("drawn").rect;
        let row = ctx.read_response(Id::new("probe-tight").with("list").with("row").with(5usize)).expect("the cursor's row").rect;
        assert!((row.height() - FOLDER_ROW_H).abs() < 0.01, "one row, the cursor's, whole: {row:?}");
        assert!((row.min.y - (20.0 + 18.0 + 11.0)).abs() < 0.01, "11 under the path: {row:?}");
        assert!((foot(0).min.y - row.max.y - 18.0).abs() < 0.01, "18 over the foot: {row:?} {:?}", foot(0));
        let last = (0..4).map(foot).fold(f32::MIN, |y, r| y.max(r.max.y));
        assert!(last <= bottom + 0.01 && ended.get() <= bottom + 0.01, "the whole foot in the body: {last} {} {bottom}", ended.get());
    }

    /// With no folders and no words for none, the list draws no row and
    /// takes no room, so a body just tall enough for the path and the foot
    /// with the 12 and the 20 keeps them both.
    #[test]
    fn a_browser_with_no_row_keeps_its_gaps_in_a_body_just_tall_enough_without_one() {
        let ctx = context();
        let buttons = [("up", false), ("open", false), ("Add this very folder here", true), ("close it", false)];
        let (left, w) = (20.0, 300.0);
        let foot_h = Cell::new(0.0);
        let mut run = |ui: &mut Ui| {
            foot_h.set(foot_rects(ui, &buttons, &[], w).1);
            let body = Rect::from_min_size(pos2(left, 20.0), vec2(w, 18.0 + 12.0 + 20.0 + foot_h.get()));
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            let _ = folder_browser(&mut child, Id::new("probe-bare"), "/srv/bare", &[], 0, "", 9, &buttons, &Pal::now());
        };
        let _ = pass(&ctx, vec2(400.0, 400.0), Vec::new(), &mut run);
        let foot = |k: usize| ctx.read_response(Id::new("probe-bare").with("foot").with(k)).expect("drawn").rect;
        assert!((foot(0).min.y - (20.0 + 18.0 + 12.0 + 20.0)).abs() < 0.01, "the foot 12 and 20 under the path: {:?}", foot(0));
        let last = (0..4).map(foot).fold(f32::MIN, |y, r| y.max(r.max.y));
        assert!((last - (20.0 + 18.0 + 12.0 + 20.0 + foot_h.get())).abs() < 0.01, "the whole foot in the body, to its end: {last}");
    }

    /// A folder browser in a modal over a room that stands off the pixels
    /// (an admin room's, its cells' rect in points) settles wherever it
    /// stands and however far its gaps close, at 100% and at 125%: a
    /// further pass asks for no other height, and the whole foot stands in
    /// the body's view. The height the modal remembers moves its window by
    /// fractions of a pixel, and the body has the same room wherever the
    /// window stands.
    #[test]
    fn a_browser_in_a_modal_off_the_pixels_settles_with_its_whole_foot() {
        let names: Vec<String> = (0..40).map(|i| format!("d{i:02}")).collect();
        let buttons = [("up", false), ("open", false), ("Add this very folder here", true), ("close it", false)];
        let size = vec2(800.0, 700.0);
        // A window 400 wide with a one-line title: 88 points of padding
        // and title over and under its body.
        let (width, fixed) = (400.0, 2.0 * MODAL_PAD + TITLE_H + MODAL_GAP);
        for zoom in [1.0, 1.25] {
            let ctx = context();
            ctx.set_zoom_factor(zoom);
            let mut foot_h = 0.0;
            let _ = pass(&ctx, size, Vec::new(), &mut |ui| foot_h = foot_rects(ui, &buttons, &[], width - 2.0 * MODAL_PAD).1);
            // The body too short for the path, a row and the foot with the
            // 12 and the 20 by a fraction of a point, by a point and more,
            // by half the two gaps, by all of them but a fraction, and by
            // all of them, where the body is exactly as tall as the path,
            // the row and the foot.
            for (case, short) in [0.3, 1.3, 16.7, 31.3, 32.0].into_iter().enumerate() {
                for step in 0..6 {
                    let id = Id::new("probe-off-pixels").with(case).with(step);
                    let budget = 18.0 + 12.0 + 30.0 + 20.0 + foot_h - short;
                    let over = Rect::from_min_size(pos2(0.0, 30.519 + 0.13 * step as f32), vec2(600.0, budget + fixed + 32.0));
                    let mut run = |ui: &mut Ui| {
                        let pal = Pal::now();
                        let _ = Dialog::new(id, over, width, "Folders").show(ui, &pal, |ui| {
                            folder_browser(ui, id, "/srv", &names, 5, "", 9, &buttons, &pal)
                        });
                    };
                    for _ in 0..4 {
                        let _ = pass(&ctx, size, Vec::new(), &mut run);
                    }
                    let out = pass(&ctx, size, Vec::new(), &mut run);
                    let at = format!("at {zoom}, over from {} and {} tall", over.min.y, over.height());
                    let settled = out.platform_output.num_completed_passes == 1 && !out.platform_output.requested_discard();
                    assert!(settled, "{at}: settled, not {:?}", out.platform_output.request_discard_reasons);
                    let view = ctx.data(|d| d.get_temp::<BodyView>(id.with("view"))).expect("the body").view;
                    for k in 0..4usize {
                        let b = ctx.read_response(id.with("foot").with(k)).expect("drawn").rect;
                        assert!(b.min.y >= view.min.y - 0.01 && b.max.y <= view.max.y + 0.01, "{at}: button {k} whole in view, {b:?} in {view:?}");
                    }
                }
            }
        }
    }

    // ── Cards, headings and pictures halved ──────────────────────────────

    /// The edge and the fill a pass drew round `rect`, the last of each.
    fn look_of(out: &egui::FullOutput, rect: Rect) -> (Option<Color32>, Option<Color32>) {
        let at = |r: &Rect| (r.min - rect.min).length() < 0.01 && (r.max - rect.max).length() < 0.01;
        let shapes = || out.shapes.iter().filter_map(|c| if let Shape::Rect(r) = &c.shape { at(&r.rect).then_some(r) } else { None });
        let edge = shapes().filter(|r| r.stroke.width > 0.0).last().map(|r| r.stroke.color);
        let fill = shapes().filter(|r| r.fill != Color32::TRANSPARENT).last().map(|r| r.fill);
        (edge, fill)
    }

    #[test]
    fn a_cards_keyboard_look_wins_over_the_pointer_on_a_link_and_a_tick_alike() {
        let ctx = context();
        let pal = Pal::now();
        let size = vec2(600.0, 400.0);
        let link = Rect::from_min_size(pos2(20.0, 20.0), vec2(420.0, 56.0));
        let focus = Cell::new(false);
        let tick = Cell::new(Rect::NOTHING);
        let clicked = Cell::new(false);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            if link_card(ui, Id::new("probe-link"), link, "The admin panel", focus.get(), &pal).clicked() {
                clicked.set(true);
            }
            let column = Rect::from_min_size(pos2(20.0, 120.0), vec2(500.0, 100.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(column).layout(Layout::top_down(Align::Min)));
            let _ = tick_card(&mut child, Id::new("probe-tick-card"), false, "Updates", "check daily", focus.get(), &pal);
            tick.set(Rect::from_min_size(column.min, vec2(500.0, 60.0)));
        };
        let at_rest = pass(&ctx, size, vec![egui::Event::PointerMoved(pos2(590.0, 390.0))], &mut run);
        assert_eq!(look_of(&at_rest, link), (Some(pal.edge), Some(pal.panel)), "at rest");
        assert_eq!(look_of(&at_rest, tick.get()), (Some(pal.edge), Some(pal.panel)));
        let words: Vec<(String, Rect)> = texts(&at_rest);
        let label = words.iter().find(|(t, _)| t == "The admin panel").expect("the label").1;
        assert!((label.min.x - (link.min.x + LINK_PAD)).abs() < 0.5, "18 in: {label:?}");
        for (card, name) in [(link, "the link"), (tick.get(), "the tick")] {
            focus.set(false);
            let _ = pass(&ctx, size, vec![egui::Event::PointerMoved(card.center())], &mut run);
            let hovered = pass(&ctx, size, Vec::new(), &mut run);
            assert_eq!(look_of(&hovered, card), (Some(pal.dim), Some(pal.raised)), "{name} under the pointer");
            focus.set(true);
            let both = pass(&ctx, size, Vec::new(), &mut run);
            assert_eq!(look_of(&both, card), (Some(pal.accent), Some(pal.raised)), "{name}: the keyboard's look wins");
            let _ = pass(&ctx, size, vec![egui::Event::PointerMoved(pos2(590.0, 390.0))], &mut run);
            let focused = pass(&ctx, size, Vec::new(), &mut run);
            assert_eq!(look_of(&focused, card), (Some(pal.accent), Some(pal.raised)), "{name}: the keyboard's look alone");
        }
        for events in click_events(link.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(clicked.get(), "the whole card is the click");
    }

    #[test]
    fn a_quiet_button_is_as_wide_as_its_words_and_lights_them_under_the_pointer() {
        let ctx = context();
        let size = vec2(600.0, 200.0);
        let at = pos2(40.0, 60.0);
        let (clicked, words_w) = (Cell::new(false), Cell::new(0.0));
        let mut run = |ui: &mut Ui| {
            words_w.set(width_of(ui, "Skip for now", body(13.0)));
            if quiet_button(ui, Id::new("probe-quiet"), at, "Skip for now", 300.0, &Pal::now()).clicked() {
                clicked.set(true);
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let rect = ctx.read_response(Id::new("probe-quiet")).expect("drawn").rect;
        assert_eq!(rect, Rect::from_min_size(pos2(at.x, at.y - HIT / 2.0), vec2(words_w.get(), HIT)), "the words' width, a control's height");
        let color = |out: &egui::FullOutput| {
            out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == "Skip for now" => t.galley.job.sections.first().map(|s| s.format.color),
                _ => None,
            })
        };
        assert_eq!(color(&out), Some(Pal::now().dim), "dim at rest");
        let _ = pass(&ctx, size, vec![egui::Event::PointerMoved(rect.center())], &mut run);
        assert_eq!(color(&pass(&ctx, size, Vec::new(), &mut run)), Some(Pal::now().text), "lit under the pointer");
        // Past the words' end is no part of it.
        for events in click_events(pos2(rect.max.x + 6.0, at.y)) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(!clicked.get());
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(clicked.get());
    }

    #[test]
    fn a_heading_takes_its_height_and_a_scrolled_body_brings_its_control_just_into_view() {
        let ctx = context();
        let after = Cell::new(0.0);
        let _ = pass(&ctx, vec2(600.0, 400.0), Vec::new(), &mut |ui| {
            let top = ui.cursor().min.y;
            heading(ui, "Extras", "Optional features", &Pal::now());
            after.set(ui.cursor().min.y - top);
        });
        assert!((after.get() - HEADING_H).abs() < 0.01, "{}", after.get());
        // Fresh: from the top, brought down to a control under the view.
        let run = |a: f32, b: f32| Rangef::new(a, b);
        assert_eq!(kept_offset(true, 90.0, None, 200.0), (0.0, true), "up afresh: its top");
        assert_eq!(kept_offset(false, 90.0, None, 200.0), (90.0, false), "where the wheel left it");
        assert_eq!(kept_offset(true, 0.0, Some(run(260.0, 320.0)), 200.0), (120.0, true), "just far enough down");
        assert_eq!(kept_offset(false, 120.0, Some(run(60.0, 120.0)), 200.0), (60.0, true), "just far enough up");
        assert_eq!(kept_offset(false, 120.0, Some(run(150.0, 210.0)), 200.0), (120.0, false), "in view: unmoved");
        assert_eq!(kept_offset(false, 0.0, Some(run(300.0, 600.0)), 200.0), (300.0, true), "taller than the view: its top");
    }

    #[test]
    fn a_select_chip_is_as_wide_as_its_words_and_takes_the_click() {
        let ctx = context();
        let size = vec2(400.0, 100.0);
        let clicked = Cell::new(false);
        let wants = Cell::new((0.0, 0.0));
        let mut run = |ui: &mut Ui| {
            wants.set((select_chip_width(ui, "日本語"), select_chip_width(ui, "Deutsch")));
            if select_chip(ui, Id::new("probe-chip"), pos2(24.0, 30.0), "Deutsch", &Pal::now()).clicked() {
                clicked.set(true);
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let rect = ctx.read_response(Id::new("probe-chip")).expect("drawn").rect;
        assert_eq!(rect, Rect::from_min_size(pos2(24.0, 30.0 - HIT / 2.0), vec2(wants.get().1, HIT)));
        assert!(wants.get().0 < wants.get().1, "as wide as its words: {:?}", wants.get());
        let words = texts(&out).into_iter().find(|(t, _)| t == "Deutsch").expect("the words").1;
        assert!((words.min.x - (24.0 + 30.0)).abs() < 0.5 && rect.contains_rect(words), "{words:?} in {rect:?}");
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert!(clicked.get());
    }

    /// A list's sentences start on one edge whatever leads them: a warning
    /// among the upsides has its "!" in the middle of their "+" column. A
    /// dash is no mark any more: it is set as the words are.
    #[test]
    fn a_listed_sentence_hangs_beside_its_mark_and_any_other_is_set_as_it_is() {
        let ctx = context();
        let c = Color32::WHITE;
        let out = pass(&ctx, vec2(800.0, 300.0), Vec::new(), &mut |ui| {
            let _ = Para::listed("+ Anyone can reach it", body(14.0), c).paint(ui, pos2(10.0, 10.0), 400.0);
            let _ = Para::listed("− Nobody signs in", body(14.0), c).paint(ui, pos2(10.0, 60.0), 400.0);
            let _ = Para::listed("+3 is no mark", body(14.0), c).paint(ui, pos2(10.0, 110.0), 400.0);
            let _ = Para::warned_listed("Everyone has full control", body(14.0), c).paint(ui, pos2(10.0, 160.0), 400.0);
        });
        let drawn: Vec<String> = texts(&out).into_iter().map(|(t, _)| t).collect();
        for w in ["+", "Anyone can reach it", "− Nobody signs in", "+3 is no mark", "!", "Everyone has full control"] {
            assert!(drawn.iter().any(|t| t == w), "{w} drawn: {drawn:?}");
        }
        let set = |w: &str| {
            let text = out.shapes.iter().find_map(|clipped| match &clipped.shape {
                Shape::Text(t) if t.galley.text() == w => Some(Rect::from_min_size(t.pos, t.galley.size())),
                _ => None,
            });
            text.unwrap_or_else(|| panic!("{w} not drawn: {drawn:?}"))
        };
        let (up, down) = (set("Anyone can reach it").min.x, set("Everyone has full control").min.x);
        assert!((up - down).abs() < 0.6, "one edge: {up} and {down}");
        let (plus, bang) = (set("+").center().x, set("!").center().x);
        assert!((plus - bang).abs() < 0.6, "one column: {plus} and {bang}");
    }

    /// A picture is never sampled at under half its pixels (the window's
    /// textures have no mipmaps): halved until it is at most twice what it
    /// is drawn at, whole where the screen's pixels are as many, each half
    /// the mean of the premultiplied texels under it.
    #[test]
    fn a_picture_is_halved_to_within_twice_the_pixels_it_is_drawn_at() {
        let size = vec2(1224.0, 306.0);
        let band = |h: f32| Rect::from_min_size(pos2(280.0, 64.0), vec2(720.0, h));
        assert_eq!(halvings(size, band(93.0), 1.0), 1, "372 pixels wide: the 612 half");
        assert_eq!(halvings(size, band(93.0), 1.5), 1, "558 wide: still the half");
        assert_eq!(halvings(size, band(93.0), 2.0), 0, "744 wide: the whole");
        assert_eq!(halvings(size, band(93.0), 3.0), 0, "never more than whole");
        assert_eq!(halvings(size, band(24.0), 1.0), 3, "drawn 24 tall: an eighth");
        assert_eq!(halvings(size, Rect::from_min_size(Pos2::ZERO, vec2(100.0, 93.0)), 1.0), 3, "a narrow band, by its width");
        for (h, ppp) in [(93.0, 1.0), (93.0, 1.25), (60.0, 1.0), (24.0, 2.0)] {
            let n = halvings(size, band(h), ppp);
            let ratio = size.y / 2f32.powi(n as i32) / (h * ppp);
            assert!(ratio <= 2.0 + 1e-3, "{h} at {ppp}: {n} halvings sample at {ratio}");
        }
        // Each texel the mean of the four under it, an odd last column
        // left out.
        let red = Color32::from_rgba_premultiplied(200, 0, 0, 200);
        let two = egui::ColorImage::new([2, 2], vec![red, Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT]);
        assert_eq!(halved(&two).pixels, [Color32::from_rgba_premultiplied(50, 0, 0, 50)]);
        let three = egui::ColorImage::new([3, 1], vec![red, red, Color32::TRANSPARENT]);
        assert_eq!((halved(&three).size, halved(&three).pixels), ([1, 1], vec![red]));
    }

    #[test]
    fn a_dialog_as_wide_as_its_width_says_keeps_its_title_on_one_line() {
        let ctx = context();
        let size = vec2(1000.0, 500.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let title = "Sprache wählen, bitte, für die ganze Einrichtung";
        let (width, bare_body) = (Cell::new(0.0), Cell::new(0.0));
        let mut run = |ui: &mut Ui| {
            width.set(dialog_width(ui, title, 120.0));
            bare_body.set(dialog_width(ui, "", 300.0));
            let _ = Dialog::new(Id::new("probe-width"), over, width.get(), title).show(ui, &Pal::now(), |ui| ui.add_space(40.0));
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert!(width.get() > 120.0 + 2.0 * MODAL_PAD, "the title wants more than the body: {}", width.get());
        assert_eq!(bare_body.get(), 300.0 + 2.0 * MODAL_PAD, "a body wider than its title: the body and the padding");
        let galley = out.shapes.iter().find_map(|c| match &c.shape {
            Shape::Text(t) if t.galley.text() == title => Some(t.galley.clone()),
            _ => None,
        });
        assert_eq!(galley.expect("the title").rows.len(), 1, "one line beside the close");
    }

    /// The runs of `s` [`figured`] sets in the figure face.
    fn figures_in(s: &str, also: &[&str]) -> Vec<String> {
        let figure = mono(12.5);
        let parts = figured(s, also, body(13.5), figure.clone(), Color32::WHITE);
        let whole: String = parts.iter().map(|(s, ..)| s.as_str()).collect();
        assert_eq!(whole, s, "the words kept whole, spaces and all");
        parts.into_iter().filter(|(_, font, _)| *font == figure).map(|(s, ..)| s).collect()
    }

    #[test]
    fn a_sentences_figures_are_set_in_the_monospace_and_its_words_are_not() {
        assert_eq!(figures_in("21.4 of 59.6 GB used · 1,284 tracks", &[]), ["21.4", "59.6", "1,284"]);
        assert_eq!(figures_in("Update available · v0.13.0 → v0.14.0", &[]), ["v0.13.0", "v0.14.0"]);
        assert_eq!(figures_in("v0.14.0-5-g4e94418 (dev build)", &[]), ["v0.14.0-5-g4e94418"], "a dev build whole");
        let port = "COM3 · CH9102 · serial 5B1F007751 · 921600 baud";
        assert_eq!(figures_in(port, &["COM3"]), ["COM3", "5B1F007751", "921600"], "a port only by name; a chip is a word");
        assert_eq!(figures_in("mstream-mp3-player v0.14.0 · QIO · ELF fa4e0000.", &[]), ["v0.14.0", "fa4e0000"], "the full stop left out");
        assert!(figures_in("M5Stack Core2 · FAT32 · a decade", &[]).is_empty(), "names and words with a digit in them stay words");
        assert_eq!(figures_in("64 % battery · set at 14:03 (it was 3.2 s off)", &[]), ["64", "14:03", "3.2"]);
        assert_eq!(figures_in("writing v0.14.0… 62% · about 15 s left", &[]), ["v0.14.0", "62%", "15"], "a percentage with its sign");
        assert_eq!(figures_in("v0.8.0に更新しました", &[]), ["v0.8.0"], "a figure ends where its script does");
        // A note's path: the file named for its number keeps its extension
        // in the words' face, so a cut falls in the words, not in a figure.
        let note = "EACCES: permission denied, open '/srv/music/2024/07 Track 12.flac' (errno -13)";
        assert_eq!(figures_in(note, &[]), ["12", "13"], "a path and a file's extension stay words");
        assert_eq!(figures_in("ELF 11c35a4a.bin · 2026.11.25.log · 1.5e3", &[]), ["11c35a4a", "2026.11.25", "1.5e3"], "a point a letter follows ends a figure, any other joins it");
        // A name the caller names a figure is one whole, its extension and
        // all, whatever it starts with; one it does not name keeps the cut.
        let build = "4MB-merged.bin · v0.8.0 · 1,048,576 B";
        assert_eq!(figures_in(build, &["4MB-merged.bin"]), ["4MB-merged.bin", "v0.8.0", "1,048,576"], "a file named in `also` whole");
        assert_eq!(figures_in("0.8.1-rc1.bin, read", &["0.8.1-rc1.bin"]), ["0.8.1-rc1.bin"], "and less the mark it ends on");
        assert_eq!(figures_in(build, &["firmware.bin"]), ["4MB-merged", "v0.8.0", "1,048,576"], "another file's extension stays a word");
    }

    #[test]
    fn a_share_lights_whole_segments_a_sliver_one_and_the_last_only_when_whole() {
        assert_eq!(fill_lit(0, 114), 0);
        assert_eq!(fill_lit(1, 114), 1, "a sliver still shows a segment");
        assert_eq!(fill_lit(359, 114), 41, "the canvas's 21.4 of 59.6 GB");
        assert_eq!(fill_lit(996, 114), 113, "not quite full never shows full");
        assert_eq!(fill_lit(1000, 114), 114);
        assert_eq!(fill_lit(2000, 10), 10, "past the whole is whole, no more");
    }

    #[test]
    fn a_text_button_is_its_words_and_answers_the_pointer_only_while_live() {
        let ctx = context();
        let size = vec2(500.0, 200.0);
        let clicked = Cell::new(0);
        let live = Cell::new(true);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let at = pos2(20.0, 50.0);
            if text_button(ui, Id::new("probe-text"), at, "Write v0.14.0 again", Some(Lead::Shut), &[], 400.0, live.get(), &pal).clicked() {
                clicked.set(clicked.get() + 1);
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let drawn = texts(&out);
        let words = drawn.iter().find(|(t, _)| t == "Write v0.14.0 again").expect("its words, the figure's run among them");
        assert!(words.1.min.x >= 20.0 + LEAD_W - 0.5, "after its lead: {:?}", words.1);
        let rect = ctx.read_response(Id::new("probe-text")).expect("its target").rect;
        assert_eq!(rect.height(), TEXT_BUTTON_H);
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(clicked.get(), 1, "a click");
        let out = pass(&ctx, size, vec![egui::Event::PointerMoved(rect.center())], &mut run);
        assert_eq!(out.platform_output.cursor_icon, CursorIcon::PointingHand, "the hand over it");
        live.set(false);
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(clicked.get(), 1, "at rest under something, it takes no click");
    }

    #[test]
    fn the_tall_primary_acts_when_enabled_and_says_why_not_otherwise() {
        let ctx = context();
        let size = vec2(500.0, 200.0);
        let rect = Rect::from_min_size(pos2(200.0, 40.0), vec2(180.0, TALL_H));
        let clicked = Cell::new(0);
        let enabled = Cell::new(true);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let response = tall_button(ui, Id::new("probe-tall"), rect, "Update ▸", enabled.get(), true, &pal);
            // The caller's why, while it waits.
            let response = if enabled.get() { response } else { response.on_hover_text("one board at a time") };
            if response.clicked() {
                clicked.set(clicked.get() + 1);
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert!(texts(&out).iter().any(|(t, _)| t == "UPDATE"), "the cells' arrow off, in capitals: {:?}", texts(&out));
        assert!(tall_button_width_probe(&ctx, "Update ▸", true) > tall_button_width_probe(&ctx, "Update ▸", false), "the pointer's room");
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(clicked.get(), 1);
        enabled.set(false);
        for events in click_events(rect.center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(clicked.get(), 1, "disabled: no click");
        let out = pass(&ctx, size, vec![egui::Event::PointerMoved(rect.center())], &mut run);
        assert_ne!(out.platform_output.cursor_icon, CursorIcon::PointingHand, "and no hand");
        // But it still senses the pointer, so the caller's tooltip says why
        // (in a context of its own: egui shows none where the pointer
        // rests after a click).
        let ctx = context();
        let _ = pass(&ctx, size, vec![egui::Event::PointerMoved(rect.center())], &mut run);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert!(ctx.read_response(Id::new("probe-tall")).is_some_and(|r| r.hovered()), "the waiting primary under the pointer");
        assert!(texts(&out).iter().any(|(t, _)| t == "one board at a time"), "its why in the tooltip: {:?}", texts(&out));
    }

    fn tall_button_width_probe(ctx: &egui::Context, label: &str, enabled: bool) -> f32 {
        let w = Cell::new(0.0);
        let _ = pass(ctx, vec2(400.0, 100.0), Vec::new(), &mut |ui| w.set(tall_button_width(ui, label, enabled)));
        w.get()
    }

    /// What `measure` gives back of a pass over a room of `size`.
    fn measured<T: Default>(ctx: &egui::Context, size: Vec2, measure: impl Fn(&Ui) -> T) -> T {
        let got = std::cell::RefCell::new(T::default());
        let _ = pass(ctx, size, Vec::new(), &mut |ui| *got.borrow_mut() = measure(ui));
        got.into_inner()
    }

    #[test]
    fn a_gates_answers_stand_side_by_side_or_stack_and_its_go_waits() {
        let ctx = context();
        let size = vec2(800.0, 300.0);
        let laid = |w: f32, go: Option<&'static str>| {
            measured(&ctx, size, |ui| answers_rects(ui, &Answers { keep: "Keep v0.13.0", lead: true, go, also: &[] }, w))
        };
        // Room for both: side by side at the foot's end, the go last.
        let (both, h) = laid(500.0, Some("Update"));
        assert_eq!(h, FORM_BUTTON_H);
        let (keep, go) = (both[0], both[1]);
        assert!((go.max.x - 500.0).abs() < 0.01 && (go.min.x - keep.max.x - FOOT_GAP).abs() < 0.01 && keep.min.y == go.min.y, "{both:?}");
        // Short of that: the go keeps the first row, the keep under it, both
        // ending at the foot's end.
        let (stacked, h) = laid(keep.width() + go.width(), Some("Update"));
        assert_eq!(h, 2.0 * FORM_BUTTON_H + FOOT_GAP);
        assert!(stacked[1].min.y == 0.0 && stacked[0].min.y == FORM_BUTTON_H + FOOT_GAP, "{stacked:?}");
        assert!((stacked[0].max.x - stacked[1].max.x).abs() < 0.01, "{stacked:?}");
        // While the go waits on the gate's box: the keep alone at the end.
        let (alone, h) = laid(500.0, None);
        assert_eq!((alone.len(), h), (1, FORM_BUTTON_H));
        assert!((alone[0].max.x - 500.0).abs() < 0.01 && (alone[0].width() - keep.width()).abs() < 0.01);
        // The keep's lead takes its pointer's 6 points and the 8 after it.
        let led = measured(&ctx, size, |ui| keep_button_width(ui, "Keep v0.13.0", true, &[]) - keep_button_width(ui, "Keep v0.13.0", false, &[]));
        assert!((led - KEEP_LEAD).abs() < 0.01, "{led}");
    }

    #[test]
    fn a_gate_of_the_pages_own_answers_with_its_keep_led_back_and_its_go_only_once_offered() {
        let ctx = context();
        let size = vec2(800.0, 400.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-gate-with");
        let go = Cell::new(false);
        let answered = Cell::new(None);
        let ticked = Cell::new(0);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let a = Answers { keep: "Not now", lead: true, go: go.get().then_some("Remove 214 and sync"), also: &[] };
            let shown = gate_with(ui, id, over, "Remove 214 files from the card?", &a, &pal, |ui| {
                Para::new("They are gone from the server.", body(14.0), pal.text).show(ui);
                check_line(ui, id.with("box"), go.get(), "Remove them anyway", "", false, &pal).clicked()
            });
            if let Some(went) = shown.inner.0 {
                answered.set(Some(went));
            }
            if shown.inner.1 {
                ticked.set(ticked.get() + 1);
            }
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let pal = Pal::now();
        assert!(texts(&out).iter().any(|(t, _)| t == "NOT NOW"), "the keep's words in capitals: {:?}", texts(&out));
        let lead = out.shapes.iter().any(|c| matches!(&c.shape, Shape::Path(p) if p.fill == pal.on_accent && p.points.len() == 3));
        assert!(lead, "led by the pointer turned back");
        assert!(ctx.read_response(id.with("foot").with(1usize)).is_none(), "no go while it waits");
        let rect = |id: Id| ctx.read_response(id).unwrap_or_else(|| panic!("{id:?} drawn")).rect;
        for events in click_events(rect(id.with("box")).center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(ticked.get(), 1, "the box's click is the page's");
        go.set(true);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        for events in click_events(rect(id.with("foot").with(1usize)).center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(answered.take(), Some(true), "the go, once offered, goes through");
        for events in click_events(rect(id.with("foot").with(0usize)).center()) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(answered.take(), Some(false), "the keep keeps");
    }

    #[test]
    fn a_modal_drawn_afresh_for_another_key_comes_back_to_its_top() {
        let ctx = context();
        let size = vec2(600.0, 300.0);
        let over = Rect::from_min_size(Pos2::ZERO, size);
        let id = Id::new("probe-afresh");
        let key = std::cell::RefCell::new("the first".to_string());
        let at = Cell::new(0usize);
        let first = Cell::new(Rect::NOTHING);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let key = key.borrow().clone();
            let _ = Dialog::new(id, over, 400.0, "Rows").gate(&pal).afresh(&key).show(ui, &pal, |ui| {
                for i in 0..30 {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    if i == 0 {
                        first.set(rect);
                    }
                    if i == at.get() {
                        reveal(ui, id, i, rect);
                    }
                }
            });
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let home = first.get().min.y;
        at.set(29);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!(first.get().min.y < home - 100.0, "the body scrolled: {:?}", first.get());
        // The same one again, nothing brought into view: it stays.
        at.set(usize::MAX);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!(first.get().min.y < home - 100.0, "and stays: {:?}", first.get());
        // Another in its place, under the same id: at its top.
        *key.borrow_mut() = "the next".to_string();
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!((first.get().min.y - home).abs() < 0.5, "afresh at its top: {:?} for {home}", first.get());
    }

    #[test]
    fn a_dialogs_body_room_is_the_room_it_hands_its_body() {
        let ctx = context();
        let size = vec2(560.0, 333.3);
        let over = Rect::from_min_max(pos2(0.0, 0.7), size.to_pos2());
        let title = "A sheet's title long enough to wrap beside its close in a narrow window";
        let (known, handed) = (Cell::new(Vec2::ZERO), Cell::new(Vec2::ZERO));
        let mut run = |ui: &mut Ui| {
            let dialog = Dialog::new(Id::new("probe-room"), over, 640.0, title);
            known.set(dialog.body_room(ui));
            let _ = dialog.show(ui, &Pal::now(), |ui| {
                handed.set(ui.max_rect().size());
                ui.add_space(900.0);
            });
        };
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        let _ = pass(&ctx, size, Vec::new(), &mut run);
        assert!((known.get() - handed.get()).length() < 0.01, "known {:?}, handed {:?}", known.get(), handed.get());
    }

    #[test]
    fn a_list_that_hangs_holds_whole_entries_lights_its_cursor_and_takes_a_click_only_on_an_entry_with_an_id() {
        assert_eq!(hung_fits(100.0, 100.0 + 2.0 * HUNG_IN + 3.0 * HUNG_ROW_H), 3);
        assert_eq!(hung_fits(100.0, 100.0 + 2.0 * HUNG_IN + 3.0 * HUNG_ROW_H - 0.5), 2, "part of an entry is no room");
        assert_eq!(hung_fits(100.0, 90.0), 0);
        assert_eq!(hung_width(100.0, 3, 3), 100.0 + 2.0 * HUNG_PAD + 2.0 * HUNG_IN);
        assert_eq!(hung_width(100.0, 3, 8), 100.0 + 2.0 * HUNG_PAD + HUNG_GUTTER + 2.0 * HUNG_IN, "the thumb's gutter while it holds fewer");
        assert_eq!(hung_left(50.0) + HUNG_IN + HUNG_PAD, 50.0 + SELECT_PAD, "its words under the box's");
        let frame = hung_frame(pos2(40.0, 60.0), 200.0, 3);
        assert_eq!(frame.height(), 3.0 * HUNG_ROW_H + 2.0 * HUNG_IN);
        let ctx = context();
        let size = vec2(400.0, 300.0);
        let picked = Cell::new(None);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let id_of = |k: usize| (k != 1).then(|| Id::new("probe-hung").with(k));
            let words = |ui: &Ui, k: usize, room: Rect, on: bool| {
                let ink = if on { pal.on_accent } else { pal.text };
                text(ui, room.left_center(), &format!("entry {k}"), body(14.0), ink, room.width(), Align2::LEFT_CENTER);
            };
            if let Some(k) = hung_list(ui, frame, 0, 3, 3, Some(2), id_of, &pal, words) {
                picked.set(Some(k));
            }
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let pal = Pal::now();
        let at = |words: &str| texts(&out).into_iter().find(|(t, _)| t == words).unwrap_or_else(|| panic!("{words:?} drawn")).1;
        let lit = |r: Rect| out.shapes.iter().any(|c| matches!(&c.shape, Shape::Rect(s) if s.fill == pal.accent && s.rect.contains(r.center())));
        assert!(lit(at("entry 2")) && !lit(at("entry 0")), "the cursor's entry lit");
        assert!((at("entry 0").min.x - (frame.min.x + HUNG_IN + HUNG_PAD)).abs() < 0.5, "its words padded in");
        let (zero, one) = (at("entry 0").center(), at("entry 1").center());
        for events in click_events(one) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(picked.get(), None, "an entry with no id takes nothing");
        for events in click_events(zero) {
            let _ = pass(&ctx, size, events, &mut run);
        }
        assert_eq!(picked.get(), Some(0));
    }

    #[test]
    fn a_hung_lists_thumb_stands_in_a_gutter_of_its_own_its_cursor_stopping_short_of_it() {
        let ctx = context();
        let size = vec2(400.0, 300.0);
        let frame = hung_frame(pos2(40.0, 60.0), hung_width(120.0, 3, 8), 3);
        let room = Cell::new(Rect::NOTHING);
        let mut run = |ui: &mut Ui| {
            let pal = Pal::now();
            let words = |_: &Ui, k: usize, r: Rect, _: bool| {
                if k == 0 {
                    room.set(r);
                }
            };
            let _ = hung_list(ui, frame, 0, 3, 8, Some(0), |_| None, &pal, words);
        };
        let out = pass(&ctx, size, Vec::new(), &mut run);
        let pal = Pal::now();
        let fills = |c: Color32| out.shapes.iter().filter_map(|s| match &s.shape { Shape::Rect(r) if r.fill == c => Some(r.rect), _ => None }).collect::<Vec<_>>();
        let (cursor, thumb) = (fills(pal.accent), fills(pal.dim.gamma_multiply(THUMB_REST)));
        assert_eq!((cursor.len(), thumb.len()), (1, 1), "the cursor lit and the thumb drawn");
        assert!(cursor[0].max.x + 1.0 <= thumb[0].min.x, "the cursor stops short of the thumb: {:?} {:?}", cursor[0], thumb[0]);
        assert!(thumb[0].max.x <= frame.max.x - HUNG_IN, "the thumb inside the frame: {:?}", thumb[0]);
        assert!((room.get().width() - 120.0).abs() < 0.01, "the entry's words keep their room beside the gutter: {:?}", room.get());
    }

    #[test]
    fn a_closed_lists_box_keeps_its_least_width_and_grows_with_its_words() {
        let ctx = context();
        let size = vec2(600.0, 100.0);
        assert_eq!(measured(&ctx, size, |ui| select_box_width(ui, "—", &[], 14.0)), SELECT_LEAST);
        let words = "A server with a rather long name";
        let (long, want) = measured(&ctx, size, |ui| (select_box_width(ui, words, &[], 14.0), 3.0 * SELECT_PAD + SELECT_CHEVRON + width_of(ui, words, strong(14.0))));
        assert!(long > SELECT_LEAST && (long - want).abs() < 0.01, "{long} for {want}");
    }

    #[test]
    fn spaced_prose_keeps_its_words_leading_where_it_opens_on_a_figure() {
        let ctx = context();
        let tail = " and a tail of words long enough to wrap onto a second line here";
        let pitch = |s: &str| {
            measured(&ctx, vec2(600.0, 300.0), |ui| {
                let parts = figured(s, &[], body(13.5), mono(12.5), Color32::WHITE);
                let galley = Para::runs(&parts).spaced(20.0).paint(ui, Pos2::ZERO, 220.0);
                galley.height()
            })
        };
        let (figure, words) = (pitch(&format!("41.2 of 63.8 GB used{tail}")), pitch(&format!("Used, 41.2 of 63.8 GB{tail}")));
        assert!(figure > 30.0 && (figure - words).abs() < 0.01, "both wrap 20 points apart: {figure} and {words}");
    }

    #[test]
    fn a_cards_head_stands_its_right_figure_on_the_names_baseline_or_leaves_it_out() {
        let ctx = context();
        let size = vec2(600.0, 100.0);
        let (name, right) = ("M5Stack Core2", "COM3");
        let w = Cell::new(400.0);
        let next = Cell::new(0.0);
        let mut run = |ui: &mut Ui| next.set(card_head(ui, pos2(20.0, 30.0), w.get(), name, right, &Pal::now()));
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert_eq!(next.get(), 30.0 + HEAD_H);
        let lines = baselines(&out);
        let baseline = |s: &str| lines.iter().find(|(t, _)| t == s).and_then(|(_, g)| g.first().map(|(_, y)| *y)).unwrap_or_else(|| panic!("{s:?} drawn"));
        assert!((baseline(name) - baseline(right)).abs() < 0.5, "on the name's baseline");
        let at = texts(&out).into_iter().find(|(t, _)| t == right).map(|(_, r)| r).expect("the figure");
        assert!((at.max.x - 420.0).abs() < 1.0, "at the head's end: {at:?}");
        let (name_w, right_w) = measured(&ctx, size, |ui| (width_of(ui, name, strong(16.0)), width_of(ui, right, mono(12.5))));
        w.set(name_w + HEAD_CLEAR + right_w - 1.0);
        let out = pass(&ctx, size, Vec::new(), &mut run);
        assert!(!texts(&out).iter().any(|(t, _)| t == right), "within 16 points of the name: left out");
    }

    #[test]
    fn a_lists_thumb_is_as_long_as_its_share_and_stands_where_its_view_does() {
        let ctx = context();
        let pane = Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, 180.0));
        let thumb = |first: usize| {
            let out = pass(&ctx, vec2(400.0, 300.0), Vec::new(), &mut |ui| list_thumb(ui, pane, 10, 40, first, &Pal::now()));
            out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Rect(r) if r.rect.width() == THUMB_W => Some(r.rect),
                _ => None,
            })
        };
        let top = thumb(0).expect("a thumb");
        assert_eq!((top.min.y, top.height(), top.max.x), (pane.min.y, 45.0, pane.max.x), "a quarter of the pane at its top");
        let foot = thumb(30).expect("a thumb");
        assert!((foot.max.y - pane.max.y).abs() < 0.01, "the newest lines: at its foot");
    }

    #[test]
    fn a_keyed_text_button_wears_the_accent_and_the_pointer_wins_over_it() {
        let ctx = context();
        let size = vec2(500.0, 200.0);
        let at = pos2(20.0, 50.0);
        let ink = |out: &egui::FullOutput| {
            out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == "Choose a file…" => Some(t.galley.job.sections[0].format.color),
                _ => None,
            })
        };
        let mut run = |ui: &mut Ui| {
            let _ = text_button_keyed(ui, Id::new("probe-keyed"), at, "Choose a file…", &[], 300.0, true, &Pal::now());
        };
        let pal = Pal::now();
        assert_eq!(ink(&pass(&ctx, size, Vec::new(), &mut run)), Some(pal.accent), "the keyboard's");
        assert_eq!(ink(&pass(&ctx, size, vec![egui::Event::PointerMoved(at + vec2(10.0, 0.0))], &mut run)), Some(pal.text), "the pointer's");
    }

    /// What stands beside a paragraph on its baseline ([`Para::baseline`])
    /// — a line of the UI face or of the monospace centred on the middle
    /// [`mid_on`] gives, runs led by a figure set by [`runs_on`] — stands
    /// on it: on the pixel egui rounds the paragraph's first line to,
    /// whether its words are the UI face's alone or led by a figure, its
    /// top on a whole point or between, within a hundredth of a point.
    /// Centred by the face's ascent, as the MP3 tab once set its free
    /// figure and its scan's share, they stood up to a point off it in
    /// Segoe UI, more in a face whose ascent egui rounds the other way.
    #[test]
    fn what_stands_beside_a_paragraph_stands_on_its_baseline() {
        let ctx = context();
        let white = Color32::WHITE;
        let mut placed = Vec::new();
        let out = pass(&ctx, vec2(900.0, 1200.0), Vec::new(), &mut |ui| {
            let mut y = 20.0;
            for size in [12.5, 13.0, 13.5, 14.0] {
                for nudge in [0.0, 0.3, 0.6] {
                    for led in [false, true] {
                        let k = placed.len();
                        let words = format!("Para{k}");
                        let parts = if led { vec![(format!("12.{k}"), mono(12.5), white), (format!(" {words}"), body(size), white)] } else { vec![(words, body(size), white)] };
                        let para = Para::runs(&parts).spaced(20.0);
                        let top = y + nudge;
                        let on = top + para.baseline(ui);
                        let whole: String = parts.iter().map(|(s, ..)| s.as_str()).collect();
                        let _ = para.paint(ui, pos2(10.0, top), 300.0);
                        let _ = text(ui, pos2(320.0, mid_on(ui, on, size)), &format!("Text{k}"), body(size), white, 200.0, Align2::LEFT_CENTER);
                        let _ = text(ui, pos2(440.0, mid_on(ui, on, 12.5)), &format!("Mono{k}"), mono(12.5), white, 200.0, Align2::LEFT_CENTER);
                        let _ = runs_on(ui, 880.0, on, &[(format!("38.{k}"), mono(12.5), white), (format!(" free{k}"), body(13.5), white)], 300.0, Align::Max);
                        placed.push((whole, [format!("Text{k}"), format!("Mono{k}"), format!("38.{k} free{k}")]));
                        y += 24.0;
                    }
                }
            }
        });
        let lines = baselines(&out);
        let on = |s: &str| lines.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("{s:?} drawn")).1[0].1;
        for (para, beside) in &placed {
            for b in beside {
                assert!((on(b) - on(para)).abs() < 0.01, "{b:?} on {para:?}'s baseline: {} and {}", on(b), on(para));
            }
        }
    }

    /// A centred line led by a CJK letter stands where the same line led by
    /// a Latin one stands, in every face the kit centres a line in — the UI
    /// face, its semibold, the monospace, and runs of them — whichever CJK
    /// face the system lends behind them (Yu Gothic for Japanese, YaHei for
    /// Chinese on Windows), and so does a paragraph's baseline: within a
    /// quarter of a point on the fine grid. Re-stood on the CJK face's own
    /// baseline, the top strip's marked tab, in the semibold, stood its
    /// Japanese name 4 points under where it stood at rest and cut its feet
    /// off at the strip's foot.
    #[test]
    fn a_line_led_by_a_cjk_letter_stands_as_one_led_by_a_latin_letter() {
        let Some(lang) = crate::setup::tests::in_own_process(&["ja", "zh"]) else { return };
        let ctx = context();
        ctx.set_pixels_per_point(8.0);
        let white = Color32::WHITE;
        let mut tops = Vec::new();
        let mut paras = Vec::new();
        let _ = pass(&ctx, vec2(900.0, 400.0), Vec::new(), &mut |ui| {
            for (k, font) in [body(12.5), strong(12.5), mono(12.5), strong(13.0)].into_iter().enumerate() {
                let y = 30.0 + 40.0 * k as f32;
                let cjk = text(ui, pos2(10.0, y), "日本語", font.clone(), white, 400.0, Align2::LEFT_CENTER);
                let latin = text(ui, pos2(450.0, y), "H日本語", font.clone(), white, 400.0, Align2::LEFT_CENTER);
                tops.push((format!("{font:?}"), cjk.min.y, latin.min.y));
            }
            let figure = |lead: &str| vec![(format!("{lead}日本語 "), body(13.0), white), ("12".to_string(), mono(12.0), white)];
            let cjk = runs(ui, pos2(10.0, 220.0), &figure(""), 400.0, Align2::LEFT_CENTER);
            let latin = runs(ui, pos2(450.0, 220.0), &figure("H"), 400.0, Align2::LEFT_CENTER);
            tops.push(("runs".to_string(), cjk.min.y, latin.min.y));
            for font in [body(13.0), strong(13.0)] {
                paras.push((format!("{font:?}"), Para::new("日本語", font.clone(), white).baseline(ui), Para::new("H日本語", font, white).baseline(ui)));
            }
        });
        for (what, cjk, latin) in tops {
            assert!((cjk - latin).abs() <= 0.25, "{lang} {what}: led by an ideograph its top at {cjk}, led by a capital at {latin}");
        }
        for (what, cjk, latin) in paras {
            assert!((cjk - latin).abs() <= 0.25, "{lang} {what}: a paragraph's baseline {cjk} led by an ideograph, {latin} by a capital");
        }
    }
}
/// The chrome's pieces, each held to what it promises.
#[cfg(test)]
mod chrome_pieces {
    use super::*;

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        super::super::panel::fonts(&ctx);
        style_once(&ctx, &Pal::now());
        dwell(&ctx);
        ctx
    }

    const SCREEN: Vec2 = vec2(400.0, 200.0);

    /// One pass at `time` seconds with `events`; its shapes.
    fn pass(ctx: &egui::Context, time: f64, events: Vec<egui::Event>, run: &mut dyn FnMut(&mut Ui)) -> Vec<egui::epaint::ClippedShape> {
        let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| run(ui));
        out.textures_delta.clear();
        out.shapes
    }

    fn moved(at: Pos2) -> egui::Event {
        egui::Event::PointerMoved(at)
    }

    fn button(at: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() }
    }

    /// A control acts on the press, as the cells' do: once, on the pass the
    /// press came in, not on hover nor on the release; a press and its
    /// release in one pass are a press too; and a pass egui runs again
    /// hears none of it.
    #[test]
    fn a_control_is_pressed_on_the_press_once() {
        let ctx = context();
        let control = Rect::from_min_size(pos2(40.0, 20.0), vec2(60.0, 20.0));
        let on = control.center();
        let presses = std::cell::Cell::new(0);
        let run = |ui: &mut Ui| {
            if pressed(&ui.interact(control, Id::new("probe"), Sense::click())) {
                presses.set(presses.get() + 1);
            }
        };
        pass(&ctx, 0.0, vec![moved(on)], &mut |ui| run(ui));
        pass(&ctx, 0.1, Vec::new(), &mut |ui| run(ui));
        assert_eq!(presses.get(), 0, "hover is no press");
        pass(&ctx, 0.2, vec![button(on, true)], &mut |ui| run(ui));
        assert_eq!(presses.get(), 1, "the press");
        pass(&ctx, 0.3, Vec::new(), &mut |ui| run(ui));
        pass(&ctx, 0.4, vec![button(on, false)], &mut |ui| run(ui));
        assert_eq!(presses.get(), 1, "held and released: nothing more");
        pass(&ctx, 0.9, vec![button(on, true), button(on, false)], &mut |ui| run(ui));
        assert_eq!(presses.get(), 2, "a tap inside one pass");
        let runs = std::cell::Cell::new(0);
        pass(&ctx, 1.5, vec![button(on, true)], &mut |ui| {
            run(ui);
            runs.set(runs.get() + 1);
            ui.ctx().request_discard("a second run");
        });
        assert_eq!(runs.get(), 2, "egui ran the pass again");
        assert_eq!(presses.get(), 3, "once, though egui ran the pass again");
        pass(&ctx, 1.6, vec![button(on, false)], &mut |ui| run(ui));
        let off = pos2(300.0, 150.0);
        pass(&ctx, 2.0, vec![moved(off), button(off, true)], &mut |ui| run(ui));
        assert_eq!(presses.get(), 3, "a press off it is not its");
    }

    /// A list that picks on the press picks its entry as the button goes
    /// down; one that picks on the click waits for the release.
    #[test]
    fn a_hung_list_picks_on_the_press_or_on_the_click() {
        let ctx = context();
        let pal = Pal::now();
        let frame = hung_frame(pos2(20.0, 20.0), 160.0, 3);
        let second = pos2(60.0, frame.min.y + 2.0 + HUNG_ROW_H * 1.5);
        for (round, (pick, on_press)) in [(Pick::Press, Some(1)), (Pick::Click, None)].into_iter().enumerate() {
            let mut picked = Vec::new();
            let mut run = |ui: &mut Ui| {
                let id_of = |k: usize| Some(Id::new(("probe-row", k)));
                picked.push(hung_list_by(ui, frame, 0, 3, 3, None, id_of, pick, &pal, |_, _, _, _| {}));
            };
            // egui's clock runs on from one round to the next.
            let t = 10.0 * round as f64;
            pass(&ctx, t, vec![moved(second)], &mut run);
            pass(&ctx, t + 0.1, Vec::new(), &mut run);
            pass(&ctx, t + 0.2, vec![button(second, true)], &mut run);
            pass(&ctx, t + 0.3, vec![button(second, false)], &mut run);
            pass(&ctx, t + 1.0, vec![moved(pos2(390.0, 190.0))], &mut run);
            let released = if on_press.is_some() { None } else { Some(1) };
            assert_eq!((picked[2], picked[3]), (on_press, released), "{pick:?}: on the press, then on the release");
        }
    }

    /// The tooltip waits out the cells' dwell on its target, then hangs
    /// under its middle, inside the screen, its shapes clipped to the box
    /// it returns; none in the dwell after a key.
    #[test]
    fn a_tooltip_hangs_under_its_target_after_the_dwell() {
        let ctx = context();
        let pal = Pal::now();
        let target = Rect::from_min_size(pos2(340.0, 0.0), vec2(40.0, 16.0));
        let shown = std::cell::Cell::new(None);
        let run = |ui: &mut Ui, since_key: Option<std::time::Duration>| {
            let response = ui.interact(target, Id::new("probe-tip"), Sense::click());
            shown.set(tip_under(&response, "Add a server", since_key, &pal).shown);
        };
        pass(&ctx, 0.0, vec![moved(target.center())], &mut |ui| run(ui, None));
        pass(&ctx, 0.2, Vec::new(), &mut |ui| run(ui, None));
        assert_eq!(shown.get(), None, "not before the dwell");
        let shapes = pass(&ctx, 0.8, Vec::new(), &mut |ui| run(ui, None));
        let tip = shown.get().expect("after it");
        assert!((tip.min.y - (target.max.y + TIP_UNDER)).abs() <= 1.0, "{TIP_UNDER} points under the target: {tip:?}");
        assert!(tip.max.x <= SCREEN.x && tip.min.x >= 0.0, "pulled in at the edge: {tip:?}");
        assert!(tip.width() <= TIP_W, "{tip:?}");
        assert!(tip.center().x < target.center().x + 0.5, "it would have passed the edge centred: {tip:?}");
        let boxed = shapes.iter().filter(|shape| shape.clip_rect == tip).count();
        assert!(boxed >= 3, "the fill, the hairline and the words, clipped to the box: {boxed} of {}", shapes.len());
        // The canvas's 6 by 10 round the words inside the hairline, as
        // egui's own tooltip pads a page's within its frame's stroke.
        let words = shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) => Some(Rect::from_min_size(t.pos, t.galley.size())),
                _ => None,
            })
            .expect("the words");
        let inside = TIP_PAD + Vec2::splat(TIP_EDGE);
        assert_eq!(words.min - tip.min, inside, "the padding inside the hairline: {words:?} in {tip:?}");
        let (right, foot) = (tip.max.x - words.max.x, tip.max.y - words.max.y);
        assert!((right - inside.x).abs() <= 0.5 && (foot - inside.y).abs() <= 0.5, "and after the words: {right} {foot}");
        pass(&ctx, 0.9, Vec::new(), &mut |ui| run(ui, Some(std::time::Duration::from_millis(100))));
        assert_eq!(shown.get(), None, "none in the dwell after a key");
    }

    /// The tooltip keeps the cells' dwell (`Surface::dwell_tick`), not
    /// egui's, which counts from the pointer's last move: the pointer moving
    /// on its target neither restarts the wait nor hides a tooltip shown, so
    /// a slow sweep across it ripens it the dwell after the pointer came on;
    /// a pass off the target ends the dwell, and back on it starts again.
    /// While it waits it says when it would show, from the very pass the
    /// pointer came on in; in the dwell after a key, when both have ended.
    #[test]
    fn a_tooltip_keeps_the_cells_dwell_on_its_target() {
        let ctx = context();
        let pal = Pal::now();
        let target = Rect::from_min_size(pos2(100.0, 0.0), vec2(80.0, 16.0));
        let away = pos2(10.0, 190.0);
        let on = |dx: f32| pos2(target.min.x + 2.0 + dx, target.center().y);
        let tip = std::cell::Cell::new(Tip::default());
        let since_key = std::cell::Cell::new(None);
        let mut run = |ui: &mut Ui| {
            let response = ui.interact(target, Id::new("probe-dwell"), Sense::click());
            tip.set(tip_under(&response, "Add a server", since_key.get(), &pal));
        };
        let dwell = crate::kit::TIP_DELAY.as_secs_f64();
        let waits = |tip: Tip, left: f64, what: &str| {
            assert_eq!(tip.shown, None, "{what}: not yet shown");
            let wake = tip.wake.unwrap_or_else(|| panic!("{what}: a wake")).as_secs_f64();
            assert!((wake - left).abs() < 1e-6, "{what}: the wake when it would show, {left}: {wake}");
        };
        // Laid out once with the pointer away, so the move's own pass finds
        // the target under it.
        pass(&ctx, 0.0, vec![moved(away)], &mut run);
        assert_eq!(tip.get(), Tip::default(), "off the target: nothing");
        pass(&ctx, 1.0, vec![moved(on(0.0))], &mut run);
        waits(tip.get(), dwell, "the move's own pass");
        for k in 1..5 {
            let t = 0.1 * f64::from(k);
            pass(&ctx, 1.0 + t, vec![moved(on(15.0 * k as f32))], &mut run);
            waits(tip.get(), dwell - t, "sweeping across it");
        }
        pass(&ctx, 1.0 + dwell, vec![moved(on(75.0))], &mut run);
        let shown = tip.get().shown.expect("ripe the dwell after the pointer came on, though it never stood still");
        assert_eq!(tip.get().wake, None, "shown: no wake");
        pass(&ctx, 1.0 + dwell + 0.05, vec![moved(on(74.0))], &mut run);
        assert_eq!(tip.get().shown, Some(shown), "a point's move on the target keeps it up");
        pass(&ctx, 2.0, vec![moved(away)], &mut run);
        assert_eq!(tip.get(), Tip::default(), "off the target: gone");
        pass(&ctx, 2.1, vec![moved(on(30.0))], &mut run);
        waits(tip.get(), dwell, "back on: the dwell again");
        // A key a moment ago: it shows once the key's dwell ends too.
        since_key.set(Some(std::time::Duration::from_millis(50)));
        pass(&ctx, 2.3, Vec::new(), &mut run);
        waits(tip.get(), dwell - 0.05, "in the dwell after a key");
    }

    /// The transport's paint: the frame's fill only while hot, each mark
    /// in its 14 points at its middle; the seek track's thumb at the played
    /// share, the ghost's outline where a press would land; a picture
    /// fitted whole with its corners rounded.
    #[test]
    fn the_transports_pieces_paint_where_they_say() {
        let ctx = context();
        let pal = Pal::now();
        let button = Rect::from_min_size(pos2(10.0, 10.0), vec2(40.0, 44.0));
        let fills = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().filter(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == pal.raised)).count()
        };
        let rest = pass(&ctx, 0.0, Vec::new(), &mut |ui| frame_button(ui, button, Mark::Play, pal.gold, pal.gold, 2.0, false, &pal));
        let hot = pass(&ctx, 0.1, Vec::new(), &mut |ui| frame_button(ui, button, Mark::Play, pal.gold, pal.gold, 2.0, true, &pal));
        assert_eq!((fills(&rest), fills(&hot)), (0, 1), "the raised fill while hot only");
        for mark in [Mark::Prev, Mark::Next, Mark::Play, Mark::Pause, Mark::Repeat, Mark::Shuffle] {
            let shapes = pass(&ctx, 0.2, Vec::new(), &mut |ui| self::mark(ui, button.center(), mark, pal.text));
            let ink = shapes.iter().map(|s| s.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(ink.width() <= 16.0 && ink.height() <= 16.0, "{mark:?} in its 14 points: {ink:?}");
            assert!((ink.center() - button.center()).length() < 1.5, "{mark:?} at the middle: {ink:?}");
        }
        let track = Rect::from_min_size(pos2(20.0, 100.0), vec2(200.0, 16.0));
        let shapes = pass(&ctx, 0.3, Vec::new(), &mut |ui| seek_track(ui, track, 0.25, Some(0.75), &pal));
        let thumbs: Vec<Rect> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.rect.width() == THUMB_W => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(thumbs.len(), 2, "the thumb and the ghost: {thumbs:?}");
        assert!((thumbs[0].center().x - (track.min.x + 50.0)).abs() < 0.5, "the thumb at a quarter: {thumbs:?}");
        assert!((thumbs[1].center().x - (track.min.x + 150.0)).abs() < 0.5, "the ghost at three quarters: {thumbs:?}");
        assert!((thumbs[0].center().y - track.center().y).abs() < 0.5);
        let image = egui::ColorImage::new([8, 4], vec![Color32::RED; 32]);
        let texture = ctx.load_texture("probe-picture", image, egui::TextureOptions::LINEAR);
        let slot = Rect::from_min_size(pos2(100.0, 100.0), vec2(64.0, 64.0));
        let mut at = Rect::NOTHING;
        let shapes = pass(&ctx, 0.4, Vec::new(), &mut |ui| at = picture_in(ui, slot, &texture, 3));
        assert_eq!(at, Rect::from_center_size(slot.center(), vec2(64.0, 32.0)), "whole, its shape kept");
        let textured = shapes.iter().any(|s| match &s.shape {
            Shape::Rect(r) => r.rect == at && r.corner_radius == CornerRadius::same(3) && r.fill_texture_id() == texture.id(),
            _ => false,
        });
        assert!(textured, "a textured rect with its corners rounded");
    }
}

/// What the chrome's faces share, each held to what it computes.
#[cfg(test)]
mod chrome_shared {
    use super::*;

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        super::super::panel::fonts(&ctx);
        style_once(&ctx, &Pal::now());
        dwell(&ctx);
        ctx
    }

    const SCREEN: Vec2 = vec2(400.0, 200.0);

    /// One pass at `time` seconds with `events`; its shapes.
    fn pass(ctx: &egui::Context, time: f64, events: Vec<egui::Event>, run: &mut dyn FnMut(&mut Ui)) -> Vec<egui::epaint::ClippedShape> {
        let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| run(ui));
        out.textures_delta.clear();
        out.shapes
    }

    fn button(at: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::default() }
    }

    /// A pass hears where its press came down, a tap's too, whose release
    /// came with it and which egui no longer holds the origin of; a pass
    /// with the button held from before hears none, nor does a pass egui
    /// runs again; of two presses the last is the press.
    #[test]
    fn a_pass_hears_its_press_a_taps_among_them() {
        let ctx = context();
        let (at, other) = (pos2(50.0, 40.0), pos2(300.0, 150.0));
        let heard = std::cell::RefCell::new(Vec::new());
        let origin = std::cell::RefCell::new(Vec::new());
        let mut run = |ui: &mut Ui| {
            heard.borrow_mut().push(pass_press(ui));
            origin.borrow_mut().push(ui.input(|i| i.pointer.press_origin()));
        };
        pass(&ctx, 0.0, vec![egui::Event::PointerMoved(at), button(at, true), button(at, false)], &mut run);
        assert_eq!((heard.borrow()[0], origin.borrow()[0]), (Some(at), None), "a tap: heard, though egui let go of its origin");
        pass(&ctx, 0.5, vec![button(at, true)], &mut run);
        pass(&ctx, 0.6, Vec::new(), &mut run);
        assert_eq!((heard.borrow()[1], heard.borrow()[2]), (Some(at), None), "a press, then the button held: once");
        pass(&ctx, 0.7, vec![button(at, false)], &mut run);
        let mut runs = 0;
        let mut twice = Vec::new();
        pass(&ctx, 1.0, vec![button(other, true)], &mut |ui| {
            runs += 1;
            twice.push(pass_press(ui));
            ui.ctx().request_discard("a second run");
        });
        assert_eq!(runs, 2, "egui ran the pass again");
        assert_eq!(twice, vec![Some(other), None], "the second run hears nothing");
        pass(&ctx, 1.1, vec![button(other, false)], &mut |_| {});
        let mut both = Vec::new();
        pass(&ctx, 2.0, vec![button(at, true), button(at, false), button(other, true)], &mut |ui| both = pass_presses(ui));
        assert_eq!(both, vec![at, other], "both, in order");
        let mut last = None;
        pass(&ctx, 2.1, vec![button(other, false), button(at, true), button(at, false), button(other, true)], &mut |ui| last = pass_press(ui));
        assert_eq!(last, Some(other), "the last one");
    }

    /// A tip worded with its key's tail keeps the key only while key hints
    /// are on; one with no tail is its words.
    #[test]
    fn a_tips_key_shows_only_with_key_hints() {
        let tip = "Open the visualizer in its own window — V";
        assert_eq!(tip_key(tip, true), ("Open the visualizer in its own window", Some("V")));
        assert_eq!(tip_key(tip, false), ("Open the visualizer in its own window", None));
        assert_eq!(tip_key("Add a server", true), ("Add a server", None));
        assert_eq!(tip_words(tip, true), tip);
        assert_eq!(tip_words(tip, false), "Open the visualizer in its own window");
        // Only the last dash names a key: words with a dash of their own
        // keep it.
        assert_eq!(tip_key("Copy — the whole log — y", false), ("Copy — the whole log", None));
    }

    /// The keyed tooltip waits out the dwell, then sets its key after its
    /// words on their baseline, in the monospace in the secondary ink, only
    /// while key hints are on; inside the screen, clipped to the box it
    /// returns.
    #[test]
    fn a_keyed_tip_sets_its_key_after_its_words() {
        let ctx = context();
        let pal = Pal::now();
        let target = Rect::from_min_size(pos2(300.0, 0.0), vec2(80.0, 16.0));
        let tip = "Open it here — V";
        for (round, hints) in [true, false].into_iter().enumerate() {
            let t = 10.0 * round as f64;
            let shown = std::cell::Cell::new(None);
            let mut run = |ui: &mut Ui| {
                let response = ui.interact(target, Id::new("probe-keyed"), Sense::click());
                shown.set(tip_keyed(ui, &response, tip, hints, None, &pal).shown);
            };
            pass(&ctx, t, vec![egui::Event::PointerMoved(target.center())], &mut run);
            pass(&ctx, t + 0.2, Vec::new(), &mut run);
            assert_eq!(shown.get(), None, "not before the dwell");
            let shapes = pass(&ctx, t + 0.8, Vec::new(), &mut run);
            let boxed = shown.get().expect("after it");
            assert!(boxed.max.x <= SCREEN.x && (boxed.min.y - (target.max.y + TIP_UNDER)).abs() <= 1.0, "{boxed:?}");
            let galley = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(text) if s.clip_rect == boxed => Some(text.galley.clone()),
                    _ => None,
                })
                .expect("its words, clipped to the box");
            assert_eq!(galley.rows.len(), 1, "one line: {:?}", galley.job.text);
            let sections = &galley.job.sections;
            if hints {
                assert_eq!(galley.job.text, tip);
                let key = sections.last().unwrap();
                let range = key.byte_range.start.0..key.byte_range.end.0;
                assert_eq!((&galley.job.text[range], key.format.color, &key.format.font_id.family), ("V", pal.soft, &FontFamily::Monospace));
                let glyphs = &galley.rows[0].row.glyphs;
                let (first, last) = (glyphs.first().unwrap(), glyphs.last().unwrap());
                assert!((first.pos.y - last.pos.y).abs() < 0.5, "the key on the words' baseline: {} {}", first.pos.y, last.pos.y);
            } else {
                assert_eq!((galley.job.text.as_str(), sections.len()), ("Open it here", 1), "no key without key hints");
            }
            pass(&ctx, t + 5.0, vec![egui::Event::PointerMoved(pos2(10.0, 190.0))], &mut |_| {});
        }
    }

    /// A line's width cut to its room is the width [`text`] draws it at:
    /// whole where it fits, no wider than the room where it is cut.
    #[test]
    fn a_cut_lines_width_is_the_width_it_draws() {
        let ctx = context();
        let font = body(12.5);
        let words = "http://a-rather-long-server-name.example.org:3000";
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let whole = width_of(ui, words, font.clone());
            assert_eq!(cut_width(ui, words, font.clone(), whole + 10.0), whole, "whole where it fits");
            for room in [40.0, 90.0, whole / 2.0] {
                let drawn = text(ui, pos2(0.0, 20.0), words, font.clone(), Color32::WHITE, room, Align2::LEFT_CENTER);
                let cut = cut_width(ui, words, font.clone(), room);
                assert_eq!(cut, drawn.width(), "as text draws it in {room}");
                assert!(cut <= room + 0.01 && cut < whole, "cut to {room}: {cut}");
            }
        });
        out.textures_delta.clear();
    }

    /// A step brighter is the boards' step: the strong edge to the dim, the
    /// dim to the text colour, the gold to the hot accent, and no further;
    /// a transport frame under the pointer takes it on its frame and mark.
    #[test]
    fn a_step_brighter_is_the_boards_step() {
        let ctx = context();
        let pal = Pal::now();
        assert_eq!(brighter(pal.edge_strong, &pal), pal.dim);
        assert_eq!(brighter(pal.dim, &pal), pal.text);
        assert_eq!(brighter(pal.gold, &pal), pal.accent_hot);
        assert_eq!((brighter(pal.text, &pal), brighter(pal.ok, &pal)), (pal.text, pal.ok), "as bright as they go");
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(40.0, 44.0));
        let shapes = pass(&ctx, 0.0, Vec::new(), &mut |ui| frame_button(ui, rect, Mark::Prev, pal.edge_strong, pal.dim, 1.0, true, &pal));
        let frame = shapes.iter().find_map(|s| match &s.shape {
            Shape::Rect(r) if r.rect == rect && r.stroke.width > 0.0 => Some(r.stroke.color),
            _ => None,
        });
        assert_eq!(frame, Some(pal.dim), "the frame a step brighter");
        let marks = shapes.iter().filter(|s| matches!(&s.shape, Shape::Path(p) if p.fill == pal.text)).count();
        assert!(marks >= 1, "the mark a step brighter");
    }

    /// The shadow's reach holds the whole of the shadow painted under a
    /// frame: a host that leaves the float its reach cuts none of it.
    #[test]
    fn the_shadows_reach_holds_its_shadow() {
        let frame = Rect::from_min_size(pos2(100.0, 40.0), vec2(160.0, 90.0));
        let shadow = lifted().as_shape(frame, square()).visual_bounding_rect();
        let reach = lifted_reach(frame);
        assert!(reach.expand(0.5).contains_rect(shadow), "{shadow:?} in {reach:?}");
        assert!(reach.max.y - frame.max.y > frame.min.y - reach.min.y, "deeper under it than over it: {reach:?}");
    }

    /// A star stands its ink's middle where it is asked, its two side points
    /// a radius out either side of it, less their tenth of a turn; half of
    /// one fills its left half only; none of one is its outline.
    #[test]
    fn a_star_fills_its_share_from_the_left() {
        let ctx = context();
        let at = pos2(60.0, 50.0);
        for (fill, filled) in [(1.0, true), (0.5, true), (0.0, false)] {
            let shapes = pass(&ctx, 0.0, Vec::new(), &mut |ui| star(ui, at, fill, Color32::GOLD));
            let outline = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Path(p) if p.closed => Some(Rect::from_points(&p.points)),
                    _ => None,
                })
                .expect("its outline");
            assert!((outline.center().y - at.y).abs() < 0.01, "its ink's middle at {at:?}: {outline:?}");
            let across = 2.0 * STAR_R * (std::f32::consts::PI / 10.0).cos();
            assert!((outline.center().x - at.x).abs() < 0.01 && (outline.width() - across).abs() < 0.05, "{outline:?}");
            let mesh = shapes.iter().find(|s| matches!(&s.shape, Shape::Mesh(_)));
            assert_eq!(mesh.is_some(), filled, "{fill}: filled or not");
            if let Some(mesh) = mesh {
                let shown = mesh.clip_rect.max.x;
                let want = outline.min.x + fill * 2.0 * STAR_R;
                assert!((shown - want).abs() <= 1.5, "{fill} of it from the left: {shown} for {want}");
            }
        }
    }

    /// A star row reads the wire's 0–10 as the cells' stars do, a whole star
    /// for each two and a half for an odd one: each lit star filled that far
    /// in the gold with a gold outline, the rest a dim outline; their middles
    /// a pitch apart from a radius past the row's left, on the row's middle,
    /// inside the width it says; each box a pitch wide about its star, the
    /// row's height, against the next. The star under the pointer keeps its
    /// share of fill in the text colour: lit, whole; half lit, half filled;
    /// unlit, a text outline with no fill; the others as at rest. A busy ring
    /// is a 1.3 stroke round its middle, its ink as wide as asked. Filled
    /// under the pointer, a star would read as set before its press; read
    /// from a glyph, a half star would be lost.
    #[test]
    fn a_star_row_lights_whole_and_half_stars_and_the_one_under_the_pointer() {
        let ctx = context();
        let pal = Pal::now();
        let (left, row) = (160.5, Rangef::new(188.0, 208.0));
        // A star a pass drew: its outline's box and ink, and its fill's share
        // and ink, none where it has no fill.
        type Star = (Rect, Color32, Option<(f32, Color32)>);
        let solid = |mode: &egui::epaint::ColorMode| match mode {
            egui::epaint::ColorMode::Solid(color) => *color,
            _ => panic!("an outline in one ink"),
        };
        let stars = |shapes: &[egui::epaint::ClippedShape]| {
            let mut fill = None;
            let mut drawn: Vec<Star> = Vec::new();
            for c in shapes {
                match &c.shape {
                    Shape::Mesh(mesh) => fill = Some((c.clip_rect.max.x, mesh.vertices[0].color)),
                    Shape::Path(path) if path.closed => {
                        let outline = Rect::from_points(&path.points);
                        // The fill's clip ends its share of two radii past
                        // the middle's radius to the left.
                        let share = |reach: f32| ((reach - (outline.center().x - STAR_R)) / STAR_R).round() / 2.0;
                        drawn.push((outline, solid(&path.stroke.color), fill.take().map(|(reach, ink)| (share(reach), ink))));
                    }
                    other => panic!("a star's mesh or outline: {other:?}"),
                }
            }
            drawn
        };
        for rating in 0..=10u32 {
            let mut boxes = [Rect::NOTHING; 5];
            let shapes = pass(&ctx, 0.0, Vec::new(), &mut |ui| boxes = star_row(ui, left, row, rating, None, &pal));
            let drawn = stars(&shapes);
            assert_eq!(drawn.len(), 5, "{rating}: five stars");
            for (k, (outline, ink, fill)) in drawn.iter().enumerate() {
                let x = left + STAR_R + k as f32 * STAR_PITCH;
                let mid = outline.center();
                assert!((mid.x - x).abs() < 0.01 && (mid.y - row.center()).abs() < 0.01, "{rating}, star {k}: its middle at {x}: {mid:?}");
                assert!(outline.min.x >= left - 0.01 && outline.max.x <= left + star_row_width() + 0.01, "{rating}, star {k} in the row's width");
                let share = (rating as f32 / 2.0 - k as f32).clamp(0.0, 1.0);
                let lit = share > 0.0;
                assert_eq!((*ink, *fill), (if lit { pal.gold } else { pal.dim }, lit.then_some((share, pal.gold))), "{rating}, star {k}");
                assert_eq!(boxes[k], Rect::from_x_y_ranges(Rangef::new(x - 5.5, x + 5.5), row), "{rating}, star {k}'s box, 11 wide");
            }
            assert!(boxes.windows(2).all(|pair| pair[0].max.x == pair[1].min.x), "{rating}: the boxes abut");
        }

        // 3.5 of 5: three whole stars, a half and an unlit one.
        let rest = stars(&pass(&ctx, 0.0, Vec::new(), &mut |ui| {
            let _ = star_row(ui, left, row, 7, None, &pal);
        }));
        for (hot, fill, what) in [(0, Some(1.0), "a lit star"), (3, Some(0.5), "a half star"), (4, None, "an unlit star")] {
            let drawn = stars(&pass(&ctx, 0.0, Vec::new(), &mut |ui| {
                let _ = star_row(ui, left, row, 7, Some(hot), &pal);
            }));
            assert_eq!((drawn[hot].1, drawn[hot].2), (pal.text, fill.map(|share| (share, pal.text))), "{what} under the pointer");
            assert!(drawn.iter().zip(&rest).enumerate().all(|(k, (now, was))| k == hot || now == was), "{what}: the others as at rest");
        }

        let at = pos2(177.0, 234.0);
        for size in [10.0, 12.0] {
            let shapes = pass(&ctx, 0.0, Vec::new(), &mut |ui| busy_ring(ui, at, size, pal.gold));
            let ring = match shapes.as_slice() {
                [c] => match &c.shape {
                    Shape::Circle(ring) => (ring.center, ring.stroke, ring.fill, ring.radius),
                    other => panic!("a ring: {other:?}"),
                },
                other => panic!("one ring: {other:?}"),
            };
            assert_eq!((ring.0, ring.1, ring.2), (at, Stroke::new(1.3, pal.gold), Color32::TRANSPARENT), "{size}: stroked, unfilled, on its middle");
            // egui's stroke lies outside its radius, which the box egui gives
            // for the shape does not say.
            assert!((2.0 * (ring.3 + ring.1.width) - size).abs() < 0.01, "{size} across: {ring:?}");
        }
    }

    /// A step's mark stands in its 8 points, a plus as tall as wide; a
    /// level's segment is its size with its left middle where it is asked.
    #[test]
    fn a_steps_mark_and_a_levels_segment_stand_where_they_say() {
        let ctx = context();
        let at = pos2(40.0, 40.0);
        for plus in [false, true] {
            let shapes = pass(&ctx, 0.0, Vec::new(), &mut |ui| step_mark(ui, at, plus, Color32::WHITE));
            let ink = shapes.iter().map(|s| s.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(ink.width() <= 8.0 && (ink.center() - at).length() < 0.5, "{plus}: {ink:?}");
            assert_eq!(ink.height() > 4.0, plus, "{plus}: {ink:?}");
        }
        let mut rect = Rect::NOTHING;
        let shapes = pass(&ctx, 0.1, Vec::new(), &mut |ui| rect = level_segment(ui, at, Color32::WHITE));
        assert_eq!(rect, Rect::from_min_size(pos2(at.x, at.y - LEVEL_SEG.y / 2.0), LEVEL_SEG));
        assert!(shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.rect == rect && r.corner_radius == CornerRadius::same(1))));
    }
}

/// The Library frame's pieces, each held to what it promises.
#[cfg(test)]
mod frame_pieces {
    use std::cell::{Cell, RefCell};

    use egui::PointerButton::{self, Middle, Primary, Secondary};

    use super::*;

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        super::super::panel::fonts(&ctx);
        style_once(&ctx, &Pal::now());
        dwell(&ctx);
        ctx
    }

    const SCREEN: Vec2 = vec2(400.0, 200.0);

    /// Passes over one context, a tenth of a second apart.
    struct Rig {
        ctx: egui::Context,
        time: f64,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { ctx: context(), time: 0.0 }
        }

        /// The next pass, with `events`: what it put out.
        fn pass(&mut self, events: Vec<egui::Event>, run: &mut dyn FnMut(&mut Ui)) -> egui::FullOutput {
            self.time += 0.1;
            let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
            let mut out = self.ctx.run_ui(input, |ui| run(ui));
            out.textures_delta.clear();
            out
        }

        /// The next pass, with `events`, which egui runs twice.
        fn twice(&mut self, events: Vec<egui::Event>, run: &mut dyn FnMut(&mut Ui)) {
            let mut runs = 0;
            let _ = self.pass(events, &mut |ui| {
                run(ui);
                runs += 1;
                ui.ctx().request_discard("a second run");
            });
            assert_eq!(runs, 2, "egui ran the pass again");
        }
    }

    fn moved(at: Pos2) -> egui::Event {
        egui::Event::PointerMoved(at)
    }

    fn button(at: Pos2, button: PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::default() }
    }

    /// Whether a pass asked for the hand.
    fn hand_in(out: &egui::FullOutput) -> bool {
        out.platform_output.cursor_icon == CursorIcon::PointingHand
    }

    /// A control half of whose rect is live lights, shows the hand and takes
    /// its press on that half alone: not on its other half, nor on the gap
    /// beside it, though egui hovers and presses it on both; one with none
    /// of it live is not there to egui at all. The press is taken once, on
    /// the pass it came in: a tap's too, none while it is held, none where
    /// egui runs the pass again. A face that is not lit lights nothing and
    /// shows no hand, and still takes its press. On egui's word alone a nav
    /// line lit under a cells layer, and a press on the ground beside a
    /// control worked it.
    #[test]
    fn a_gate_senses_nothing_off_its_live_cells_and_takes_only_its_own_press() {
        let mut rig = Rig::new();
        let control = Rect::from_min_size(pos2(40.0, 20.0), vec2(60.0, 20.0));
        let off = Rect::from_min_size(pos2(200.0, 20.0), vec2(60.0, 20.0));
        let live = [Rect::from_min_max(Pos2::ZERO, pos2(70.0, SCREEN.y))];
        let (own, dead, gap) = (pos2(55.0, 30.0), pos2(85.0, 30.0), pos2(37.0, 30.0));
        let lit = Cell::new(true);
        // What egui says of the control, and what the gate makes of it.
        let (hovered, down, hot) = (Cell::new(false), Cell::new(false), Cell::new(false));
        let took: RefCell<Vec<Pos2>> = RefCell::default();
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, lit.get());
            assert!(gate.sense(ui, off, Id::new("probe-off")).is_none(), "none of it live: nothing to sense");
            assert!(!gate.hot(None) && !gate.over(None) && gate.took(ui, None).is_none(), "and it answers nothing");
            let half = gate.sense(ui, control, Id::new("probe-half")).expect("half of it is live");
            hovered.set(half.hovered());
            down.set(pressed(&half));
            hot.set(gate.hot(Some(&half)));
            took.borrow_mut().extend(gate.took(ui, Some(&half)));
            assert!(gate.live_at(own) && gate.live_at(gap) && !gate.live_at(dead), "the live half and the gap beside it");
        };
        let _ = rig.pass(vec![moved(pos2(390.0, 190.0))], &mut run);
        assert!(rig.ctx.read_response(Id::new("probe-off")).is_none(), "nothing of it for egui to hover or press");

        for (at, lights, what) in [(own, true, "its live half"), (dead, false, "its other half"), (gap, false, "the gap beside it")] {
            let out = rig.pass(vec![moved(at)], &mut run);
            assert!(hovered.get(), "{what}: egui hovers it there");
            assert_eq!((hot.get(), hand_in(&out)), (lights, lights), "{what}: lit, with the hand");
            let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
            assert!(down.get(), "{what}: egui presses it there");
            assert_eq!(took.take(), if lights { vec![at] } else { Vec::new() }, "{what}: its press");
            let _ = rig.pass(Vec::new(), &mut run);
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert!(took.take().is_empty(), "{what}: held and let go, no more");
        }
        let _ = rig.pass(vec![moved(own)], &mut run);
        let _ = rig.pass(vec![button(own, Primary, true), button(own, Primary, false)], &mut run);
        assert_eq!(took.take(), [own], "a tap inside one pass");
        rig.twice(vec![button(own, Primary, true)], &mut run);
        assert_eq!(took.take(), [own], "once, though egui ran the pass again");
        let _ = rig.pass(vec![button(own, Primary, false)], &mut run);

        lit.set(false);
        let out = rig.pass(vec![moved(own)], &mut run);
        assert!(hovered.get() && !hot.get() && !hand_in(&out), "not lit: no light and no hand");
        let _ = rig.pass(vec![button(own, Primary, true)], &mut run);
        assert_eq!(took.take(), [own], "its press all the same");
    }

    /// A press is the control's it came down on, wherever the pointer went
    /// after it in the same pass: the verb's when it slipped off the verb
    /// onto its row, the row's when it slipped onto the verb, and theirs
    /// still when it went further than a click may, its release with it or
    /// not. Of two presses in a pass the last is taken, by its control
    /// alone; on a verb that moved away since, or under a control of a
    /// higher layer, it is neither's. Told by where the pointer stood as the
    /// pass ended, a press on an item's remove that slipped a few points
    /// played the item, and a thumb pressed on the move was not taken.
    #[test]
    fn a_gates_press_is_the_controls_it_came_down_on_wherever_the_pointer_went_after() {
        let mut rig = Rig::new();
        let row = Rect::from_min_size(pos2(10.0, 20.0), vec2(290.0, 48.0));
        let verb = Rect::from_min_size(pos2(260.0, 20.0), vec2(20.0, 16.0));
        let live = [Rect::from_min_size(Pos2::ZERO, SCREEN)];
        let (moved_by, covered) = (Cell::new(0.0), Cell::new(false));
        let took: RefCell<Vec<(&str, Pos2)>> = RefCell::default();
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, true);
            for (name, rect) in [("row", row), ("verb", verb.translate(vec2(moved_by.get(), 0.0)))] {
                let response = gate.sense(ui, rect, Id::new(name));
                took.borrow_mut().extend(gate.took(ui, response.as_ref()).map(|at| (name, at)));
            }
            if covered.get() {
                let area = egui::Area::new(Id::new("probe-over")).order(egui::Order::Foreground).fixed_pos(Pos2::ZERO).constrain(false).fade_in(false);
                area.show(ui.ctx(), |ui| ui.interact(verb, Id::new("probe-popup"), Sense::click()));
            }
        };
        let (on_verb, on_row, far) = (pos2(262.0, 28.0), pos2(258.0, 28.0), pos2(50.0, 150.0));
        let _ = rig.pass(vec![moved(on_row)], &mut run);
        for (down, to, who) in [(on_verb, on_row, "verb"), (on_row, on_verb, "row"), (on_verb, far, "verb"), (on_row, far, "row")] {
            for tap in [false, true] {
                let mut events = vec![moved(down), button(down, Primary, true), moved(to)];
                if tap {
                    events.push(button(to, Primary, false));
                }
                let _ = rig.pass(events, &mut run);
                assert_eq!(took.take(), [(who, down)], "from {down:?} to {to:?}, let go there {tap}");
                let _ = rig.pass(if tap { Vec::new() } else { vec![button(to, Primary, false)] }, &mut run);
                assert!(took.take().is_empty(), "once");
            }
        }
        let _ = rig.pass(vec![moved(on_row), button(on_row, Primary, true), button(on_row, Primary, false), button(on_verb, Primary, true)], &mut run);
        let _ = rig.pass(vec![button(on_verb, Primary, false)], &mut run);
        assert_eq!(took.take(), [("verb", on_verb)], "of two presses the last, its control's alone");
        moved_by.set(-100.0);
        let _ = rig.pass(vec![button(on_verb, Primary, true)], &mut run);
        assert!(took.take().is_empty(), "where the verb stood a pass ago: lost, not its row's");
        moved_by.set(0.0);
        let _ = rig.pass(vec![button(on_verb, Primary, false)], &mut run);
        covered.set(true);
        let _ = rig.pass(Vec::new(), &mut run);
        for (at, who) in [(on_verb, None), (on_row, Some("row"))] {
            let _ = rig.pass(vec![moved(at), button(at, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert_eq!(took.take(), who.map(|who| (who, at)).into_iter().collect::<Vec<_>>(), "a popup's control over the verb alone");
        }
    }

    /// A row stays lit under a control drawn in it, which egui hovers in its
    /// stead, and a press there is the control's alone; a point on the edge
    /// where two rows meet is the lower one's alone. While a button is held
    /// only what it came down on lights. Without the first a queue's item
    /// blinked out under its own verbs, without the second two items lit at
    /// once, and without the last a drag lit every item it crossed.
    #[test]
    fn a_gated_row_stays_lit_under_its_verb_and_no_other_lights_while_a_press_is_held() {
        let mut rig = Rig::new();
        let rows = [Rect::from_min_size(pos2(10.0, 20.0), vec2(290.0, 48.0)), Rect::from_min_size(pos2(10.0, 68.0), vec2(290.0, 48.0))];
        let verb = Rect::from_min_size(pos2(260.0, 20.0), vec2(20.0, 16.0));
        let (first, second, edge) = (pos2(100.0, 44.0), pos2(100.0, 92.0), pos2(100.0, 68.0));
        let live = [Rect::from_min_size(Pos2::ZERO, SCREEN)];
        let lit = Cell::new(true);
        // What lights: the first row, its verb, the second row.
        let seen = Cell::new((false, false, false));
        let took: RefCell<Vec<(&str, Pos2)>> = RefCell::default();
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, lit.get());
            let [a, v, b] = [(rows[0], "first"), (verb, "verb"), (rows[1], "second")].map(|(rect, name)| (name, gate.sense(ui, rect, Id::new(name))));
            seen.set((gate.over(a.1.as_ref()), gate.hot(v.1.as_ref()), gate.over(b.1.as_ref())));
            for (name, response) in [a, v, b] {
                took.borrow_mut().extend(gate.took(ui, response.as_ref()).map(|at| (name, at)));
            }
        };
        let _ = rig.pass(vec![moved(pos2(390.0, 190.0))], &mut run);
        assert_eq!(seen.get(), (false, false, false), "nothing under the pointer");
        let out = rig.pass(vec![moved(verb.center())], &mut run);
        assert_eq!((seen.get(), hand_in(&out)), ((true, true, false), true), "on the verb: its row stays lit under it");
        let out = rig.pass(vec![moved(first)], &mut run);
        assert_eq!((seen.get(), hand_in(&out)), ((true, false, false), true), "on the row itself");
        let _ = rig.pass(vec![moved(edge)], &mut run);
        assert_eq!(seen.get(), (false, false, true), "on the edge the two share: the lower row alone");
        let _ = rig.pass(vec![button(edge, Primary, true)], &mut run);
        let _ = rig.pass(vec![button(edge, Primary, false)], &mut run);
        assert_eq!(took.take(), [("second", edge)], "its press there");

        // A press on the verb is the verb's alone; held, dragged over the
        // other row, it lights nothing; let go there, the row lights.
        let at = verb.center();
        let _ = rig.pass(vec![moved(at)], &mut run);
        let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
        assert_eq!(took.take(), [("verb", at)], "the verb's, not its row's");
        let out = rig.pass(vec![moved(second)], &mut run);
        assert_eq!((seen.get(), hand_in(&out)), ((false, false, false), false), "held over the other row");
        let _ = rig.pass(vec![button(second, Primary, false)], &mut run);
        let _ = rig.pass(Vec::new(), &mut run);
        assert_eq!(seen.get(), (false, false, true), "let go there");
        assert!(took.take().is_empty(), "a release takes nothing");

        // Of either button: what the press came down on stays lit under it.
        for held in [Primary, Secondary] {
            let _ = rig.pass(vec![moved(first)], &mut run);
            let _ = rig.pass(vec![button(first, held, true)], &mut run);
            assert_eq!(seen.get(), (true, false, false), "{held:?}: the row pressed");
            let _ = rig.pass(vec![moved(second)], &mut run);
            assert_eq!(seen.get(), (false, false, false), "{held:?}: dragged off it, nothing");
            let _ = rig.pass(vec![button(second, held, false)], &mut run);
        }
        assert_eq!(took.take(), [("first", first)], "and only the primary press is a press");

        lit.set(false);
        let out = rig.pass(vec![moved(verb.center())], &mut run);
        assert_eq!((seen.get(), hand_in(&out)), ((false, false, false), false), "a face that is not lit");
    }

    /// A gate says when a control came up under the pointer in its pass, where
    /// the pass before laid it out nowhere: once, and only where the pointer
    /// will light it, on a live point of it and on a face that is lit. Its
    /// host draws again at once for it.
    #[test]
    fn a_gate_says_when_a_control_came_up_under_the_pointer() {
        let mut rig = Rig::new();
        let control = Rect::from_min_size(pos2(40.0, 20.0), vec2(60.0, 20.0));
        let live = [Rect::from_min_max(Pos2::ZERO, pos2(70.0, SCREEN.y))];
        let (there, lit, fresh) = (Cell::new(false), Cell::new(true), Cell::new(false));
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, lit.get());
            if there.get() {
                let _ = gate.sense(ui, control, Id::new("probe-fresh"));
            }
            fresh.set(gate.fresh());
        };
        let (own, dead, away, foot) = (pos2(55.0, 30.0), pos2(85.0, 30.0), pos2(20.0, 150.0), pos2(55.0, 40.0));
        for (at, shines, says, what) in [
            (own, true, true, "under the pointer"),
            (dead, true, false, "on cells another has"),
            (away, true, false, "elsewhere"),
            (foot, true, false, "on its lower edge, the next control's"),
            (own, false, false, "a face that is not lit"),
        ] {
            there.set(false);
            lit.set(shines);
            let _ = rig.pass(vec![moved(at)], &mut run);
            assert!(!fresh.get(), "{what}: nothing there");
            there.set(true);
            let _ = rig.pass(Vec::new(), &mut run);
            assert_eq!(fresh.get(), says, "{what}: it came up");
            let _ = rig.pass(Vec::new(), &mut run);
            assert!(!fresh.get(), "{what}: there since");
        }
    }

    /// A gate says when a control moved under a still pointer, as when one came
    /// up there: in the pass that moved it and no other, though the control was
    /// laid out in the pass before, elsewhere; and never again for one whose box
    /// runs on past its part's clip, which stands still.
    #[test]
    fn a_gate_says_when_a_control_moved_under_the_pointer() {
        let mut rig = Rig::new();
        let live = [Rect::from_min_max(Pos2::ZERO, SCREEN.to_pos2())];
        let (top, clip, fresh) = (Cell::new(20.0), Cell::new(false), Cell::new(false));
        let mut run = |ui: &mut Ui| {
            if clip.get() {
                ui.set_clip_rect(Rect::from_min_max(Pos2::ZERO, pos2(SCREEN.x, 45.0)));
            }
            let gate = Gate::of(ui, &live, true);
            let _ = gate.sense(ui, Rect::from_min_size(pos2(40.0, top.get()), vec2(60.0, 20.0)), Id::new("probe-moved"));
            fresh.set(gate.fresh());
        };
        let _ = rig.pass(vec![moved(pos2(55.0, 50.0))], &mut run);
        let _ = rig.pass(Vec::new(), &mut run);
        assert!(!fresh.get(), "over the pointer, still");
        for clipped in [false, true] {
            clip.set(clipped);
            top.set(40.0);
            let _ = rig.pass(Vec::new(), &mut run);
            assert!(fresh.get(), "it moved under the pointer, clipped {clipped}");
            let _ = rig.pass(Vec::new(), &mut run);
            assert!(!fresh.get(), "there since, clipped {clipped}");
            top.set(20.0);
            let _ = rig.pass(Vec::new(), &mut run);
            assert!(!fresh.get(), "it moved away, clipped {clipped}");
        }
    }

    /// A right press is a rect's where it came down on a live point of it,
    /// whatever control egui gave it, and once: not on a dead point of it,
    /// nor where egui runs the pass again; a primary press is none of it,
    /// and a right press is no control's press. Read off egui's click it
    /// waited for the release and went to the verb under the pointer.
    #[test]
    fn a_gate_hears_a_right_press_on_the_live_points_of_a_rect() {
        let mut rig = Rig::new();
        let rows = [Rect::from_min_size(pos2(10.0, 20.0), vec2(290.0, 48.0)), Rect::from_min_size(pos2(10.0, 68.0), vec2(290.0, 48.0))];
        let verb = Rect::from_min_size(pos2(110.0, 20.0), vec2(20.0, 16.0));
        let live = [Rect::from_min_max(Pos2::ZERO, pos2(150.0, SCREEN.y))];
        let heard: RefCell<Vec<(usize, Pos2)>> = RefCell::default();
        let took = Cell::new(0);
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, true);
            for (k, rect) in [(0, rows[0]), (2, verb), (1, rows[1])] {
                let response = gate.sense(ui, rect, Id::new("probe").with(k));
                took.set(took.get() + usize::from(gate.took(ui, response.as_ref()).is_some()));
            }
            for (k, row) in rows.iter().enumerate() {
                heard.borrow_mut().extend(gate.context_in(ui, *row).map(|at| (k, at)));
            }
        };
        let _ = rig.pass(Vec::new(), &mut run);
        for (at, row, what) in [
            (pos2(100.0, 44.0), Some(0), "the first row"),
            (verb.center(), Some(0), "its verb"),
            (pos2(100.0, 68.0), Some(1), "the edge the two share"),
            (pos2(200.0, 44.0), None, "a dead point of the first"),
            (pos2(100.0, 150.0), None, "no row"),
        ] {
            let _ = rig.pass(vec![moved(at)], &mut run);
            let _ = rig.pass(vec![button(at, Secondary, true)], &mut run);
            let want: Vec<(usize, Pos2)> = row.map(|row| (row, at)).into_iter().collect();
            assert_eq!(heard.take(), want, "{what}");
            let _ = rig.pass(vec![button(at, Secondary, false)], &mut run);
            assert!(heard.take().is_empty(), "{what}: its release is none");
        }
        assert_eq!(took.get(), 0, "no control's press");
        let at = pos2(100.0, 44.0);
        rig.twice(vec![moved(at), button(at, Secondary, true)], &mut run);
        assert_eq!(heard.take(), [(0, at)], "once, though egui ran the pass again");
        let _ = rig.pass(vec![button(at, Secondary, false)], &mut run);
        let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
        assert_eq!((heard.take().len(), took.get()), (0, 1), "a primary press is the row's press, no right press");
    }

    /// A pass hears each button's presses, in the order they came, apart
    /// from the others', and which buttons were let go in it; a pass with
    /// none of them, or one egui runs again, hears none. A pass that took
    /// any button's press for the primary's would play a queue's item on a
    /// right press; one that heard them in both runs would act twice.
    #[test]
    fn pass_presses_of_hears_each_button_once() {
        /// Where each button's presses came down, and which were let go.
        type Heard = ([Vec<Pos2>; 3], [bool; 3]);
        let mut rig = Rig::new();
        let (a, b, c) = (pos2(50.0, 40.0), pos2(300.0, 150.0), pos2(120.0, 90.0));
        let heard: RefCell<Vec<Heard>> = RefCell::default();
        let mut run = |ui: &mut Ui| {
            let buttons = [Primary, Secondary, Middle];
            let presses = buttons.map(|of| pass_presses_of(ui, of));
            assert_eq!(pass_presses(ui), presses[0], "the primary's, as every caller hears them");
            heard.borrow_mut().push((presses, buttons.map(|of| pass_released(ui, of))));
        };
        let none = || ([Vec::new(), Vec::new(), Vec::new()], [false; 3]);
        rig.twice(vec![moved(a), button(a, Primary, true), button(a, Primary, false), button(b, Secondary, true), button(c, Primary, true)], &mut run);
        assert_eq!(heard.take(), [([vec![a, c], vec![b], Vec::new()], [true, false, false]), none()], "each its own, the second run none");
        let _ = rig.pass(Vec::new(), &mut run);
        assert_eq!(heard.take(), [none()], "held: no press");
        rig.twice(vec![moved(b), button(b, Secondary, false), button(b, Middle, true), button(b, Middle, false)], &mut run);
        assert_eq!(heard.take(), [([Vec::new(), Vec::new(), vec![b]], [false, true, true]), none()], "let go in this pass, wherever the pointer is");
        let _ = rig.pass(vec![button(a, Primary, false)], &mut run);
        assert_eq!(heard.take(), [([Vec::new(), Vec::new(), Vec::new()], [true, false, false])], "the primary's release");
    }

    /// An icon's look in a short slot draws the canvas's paths about the
    /// slot's middle, inside its 12 points and the slot: More's three dots
    /// in a line, Grip's six, two by three. Each icon is in its tone at rest
    /// and in the text colour under the pointer, only Remove in the danger
    /// red there, and none of them fills its slot. Grip's dots stand in a
    /// box 10 points wide: set from the left of a 12-point one, they stand a
    /// point beside the line's middle. A red that is not Remove's, or not
    /// the pointer's, warns of nothing.
    #[test]
    fn icon_look_inks_more_grip_and_remove_as_the_canvas_does() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let slot = Rect::from_min_size(pos2(100.0, 40.0), vec2(20.0, 16.0));
        let mid = slot.center();
        let mut look = |icon: Icon, hot: bool| rig.pass(Vec::new(), &mut |ui| icon_look(ui, slot, icon, pal.dim, hot, &pal)).shapes;
        let pair = |y: f32| [vec2(-2.0, y), vec2(2.0, y)];
        for (icon, radius, places) in [
            (Icon::More, 1.2, vec![vec2(-3.5, 0.0), Vec2::ZERO, vec2(3.5, 0.0)]),
            (Icon::Grip, 1.1, [pair(-3.5), pair(0.0), pair(3.5)].concat()),
        ] {
            let dots: Vec<(Vec2, f32)> = look(icon, false)
                .iter()
                .filter_map(|c| match &c.shape {
                    Shape::Circle(dot) => Some((dot.center - mid, dot.radius)),
                    _ => None,
                })
                .collect();
            assert_eq!(dots, places.into_iter().map(|at| (at, radius)).collect::<Vec<_>>(), "{icon:?}: the canvas's dots about the middle");
        }
        for icon in [Icon::More, Icon::Grip, Icon::Remove, Icon::Close, Icon::Add] {
            for (hot, ink) in [(false, pal.dim), (true, if icon == Icon::Remove { pal.danger } else { pal.text })] {
                let shapes = look(icon, hot);
                let inks = shapes.iter().map(|c| match &c.shape {
                    Shape::Circle(dot) => dot.fill,
                    Shape::LineSegment { stroke, .. } => stroke.color,
                    other => panic!("{icon:?}: neither a dot nor a stroke: {other:?}"),
                });
                assert!(inks.clone().count() > 0 && inks.clone().all(|c| c == ink), "{icon:?}, hot {hot}: {:?}", inks.collect::<Vec<_>>());
                let span = shapes.iter().map(|c| c.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
                assert!(slot.contains_rect(span) && Rect::from_center_size(mid, Vec2::splat(12.0)).contains_rect(span), "{icon:?} in its box: {span:?}");
                assert!((span.center() - mid).length() < 0.01, "{icon:?} at the slot's middle: {span:?}");
            }
        }
    }

    /// What a pass inked, shape by shape: the box its points span (a ring's
    /// is the circle down the middle of its stroke, which egui draws outside
    /// its radius), the width it is stroked in or none for a fill, and its
    /// ink.
    fn inked(out: &egui::FullOutput) -> Vec<(Rect, Option<f32>, Color32)> {
        let solid = |mode: &egui::epaint::ColorMode| match mode {
            egui::epaint::ColorMode::Solid(color) => *color,
            _ => panic!("a path in one ink"),
        };
        out.shapes
            .iter()
            .map(|c| match &c.shape {
                Shape::LineSegment { points, stroke } => (Rect::from_two_pos(points[0], points[1]), Some(stroke.width), stroke.color),
                Shape::Path(path) if path.fill == Color32::TRANSPARENT => (Rect::from_points(&path.points), Some(path.stroke.width), solid(&path.stroke.color)),
                Shape::Path(path) => (Rect::from_points(&path.points), None, path.fill),
                Shape::Circle(ring) => (Rect::from_center_size(ring.center, Vec2::splat(2.0 * ring.radius + ring.stroke.width)), Some(ring.stroke.width), ring.stroke.color),
                Shape::Rect(r) => (r.rect, None, r.fill),
                other => panic!("no mark's shape: {other:?}"),
            })
            .collect()
    }

    /// Whether two boxes are one, to a rounding.
    fn same_box(a: Rect, b: Rect) -> bool {
        (a.min - b.min).length() < 1e-3 && (a.max - b.max).length() < 1e-3
    }

    /// The Library's icons ink their boards' paths about the middle of their
    /// boxes, inside them, each in its board's stroke: back's chevron, forward
    /// its mirror and play's solid triangle in 10 points, add next's double
    /// chevron in 12, queue all's plus in 10 (the 12-point add stays the top
    /// bar's), the folder's outline in 12 and the filter's magnifier in 12; at
    /// rest in their tone, under the pointer in the text colour. A mark at a size
    /// scales its strokes with its paths: shuffle at line two's 12 points is
    /// stroked 1.2 and stays in its box, and every mark at 14 draws the
    /// transport's paths, whose own keep their 1.6. The crumb's step is a
    /// triangle 3.5 by 6, smaller than the pointer's 6 by 8. In the
    /// transport's stroke a mark at 12 weighs a third over the board's.
    #[test]
    fn the_new_icons_and_marks_ink_inside_their_boxes_as_the_boards_draw_them() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let at = pos2(100.0, 50.0);
        let slot = Rect::from_center_size(at, Vec2::splat(20.0));
        let span = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        // Each icon, its box, and its board's pieces in that box: what each
        // spans, and its stroke, or none for a fill.
        let icons = [
            (Icon::Back, 10.0, vec![(span(3.0, 1.5, 6.5, 8.5), Some(1.5))]),
            (Icon::Forward, 10.0, vec![(span(3.5, 1.5, 7.0, 8.5), Some(1.5))]),
            (Icon::Play, 10.0, vec![(span(2.5, 1.5, 8.5, 8.5), None)]),
            (Icon::AddNext, 12.0, vec![(span(2.5, 2.5, 6.0, 9.5), Some(1.5)), (span(6.5, 2.5, 10.0, 9.5), Some(1.5))]),
            (Icon::AddAll, 10.0, vec![(span(5.0, 1.0, 5.0, 9.0), Some(1.5)), (span(1.0, 5.0, 9.0, 5.0), Some(1.5))]),
            (Icon::Folder, 12.0, vec![(span(1.5, 3.0, 10.5, 10.0), Some(1.3))]),
            (Icon::Glass, 12.0, vec![(span(1.5, 1.5, 8.5, 8.5), Some(1.4)), (span(7.7, 7.7, 10.7, 10.7), Some(1.4))]),
        ];
        for (icon, side, pieces) in icons {
            let corner = (at - Vec2::splat(side / 2.0)).to_vec2();
            let out = rig.pass(Vec::new(), &mut |ui| icon_look(ui, slot, icon, pal.dim, false, &pal));
            let drawn = inked(&out);
            assert_eq!(drawn.len(), pieces.len(), "{icon:?}: {drawn:?}");
            for (got, (want, stroke)) in drawn.iter().zip(pieces) {
                let want = want.translate(corner);
                assert!(same_box(got.0, want) && got.1 == stroke && got.2 == pal.dim, "{icon:?}: {got:?} for {want:?} stroked {stroke:?}");
            }
            let ink = out.shapes.iter().map(|c| c.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(Rect::from_center_size(at, Vec2::splat(side)).contains_rect(ink), "{icon:?} inside its {side}-point box: {ink:?}");
            let hot = rig.pass(Vec::new(), &mut |ui| icon_look(ui, slot, icon, pal.dim, true, &pal));
            assert!(inked(&hot).iter().all(|got| got.2 == pal.text), "{icon:?} in the text colour under the pointer");
        }

        let small = rig.pass(Vec::new(), &mut |ui| mark_sized(ui, at, Mark::Shuffle, 12.0, pal.dim));
        let strokes: Vec<f32> = inked(&small).iter().filter_map(|got| got.1).collect();
        assert!(!strokes.is_empty() && strokes.iter().all(|w| (w - 1.2).abs() < 1e-6), "shuffle at 12 stroked 1.2: {strokes:?}");
        let ink = small.shapes.iter().map(|c| c.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
        assert!(Rect::from_center_size(at, Vec2::splat(12.0)).contains_rect(ink), "in its 12 points: {ink:?}");
        for mark in [Mark::Prev, Mark::Next, Mark::Play, Mark::Pause, Mark::Repeat, Mark::Shuffle] {
            let transport = inked(&rig.pass(Vec::new(), &mut |ui| self::mark(ui, at, mark, pal.dim)));
            let sized = inked(&rig.pass(Vec::new(), &mut |ui| mark_sized(ui, at, mark, 14.0, pal.dim)));
            let paths = |drawn: &[(Rect, Option<f32>, Color32)]| drawn.iter().map(|got| got.0).collect::<Vec<_>>();
            assert_eq!(paths(&transport), paths(&sized), "{mark:?}: at 14 the transport's paths");
            assert!(transport.iter().all(|got| got.1.is_none_or(|w| w == 1.6)), "{mark:?}: the transport's keep 1.6");
            assert!(sized.iter().all(|got| got.1.is_none_or(|w| (w - 1.4).abs() < 1e-6)), "{mark:?}: 1.6 for every 16 points");
        }

        let step = inked(&rig.pass(Vec::new(), &mut |ui| small_pointer(ui, at, pal.dim)));
        let want = Rect::from_min_max(at + vec2(-2.0, -3.0), at + vec2(1.5, 3.0));
        assert!(step.len() == 1 && same_box(step[0].0, want) && step[0].1.is_none() && step[0].2 == pal.dim, "a solid 3.5 by 6: {step:?}");
        let pick = inked(&rig.pass(Vec::new(), &mut |ui| pointer(ui, at, pal.dim)));
        assert_eq!(pick[0].0.size(), vec2(6.0, 8.0), "the pointer's 6 by 8");
    }

    /// Every rect a pass filled, in order, with its corners and its colour;
    /// it drew nothing else.
    fn fills(out: &egui::FullOutput) -> Vec<(Rect, CornerRadius, Color32)> {
        out.shapes
            .iter()
            .map(|c| match &c.shape {
                Shape::Rect(r) if r.stroke.is_empty() => (r.rect, r.corner_radius, r.fill),
                other => panic!("no filled rect: {other:?}"),
            })
            .collect()
    }

    /// The marked row is the raised fill over the whole of its rect, its
    /// corners square, under the accent's rule 2 points wide down its left
    /// edge; the raised box is that fill with the desk's corners. A vertical
    /// rule inks the point-wide column from where it is asked for, between
    /// its two ends and in the edge colour, at 100, 125 and 200 %: set on
    /// the column's left edge, it stands a pixel to its left at 200 %.
    #[test]
    fn the_marked_row_has_a_left_rule_and_vrule_stands_on_its_pixel_column() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let row = Rect::from_min_size(pos2(0.0, 32.0), vec2(124.0, 16.0));
        let out = rig.pass(Vec::new(), &mut |ui| marked_row(ui, row, &pal));
        let rule = Rect::from_min_size(row.min, vec2(2.0, 16.0));
        assert_eq!(fills(&out), [(row, CornerRadius::ZERO, pal.raised), (rule, CornerRadius::ZERO, pal.accent)], "the fill, then its rule at the left");
        let item = Rect::from_min_size(pos2(20.0, 56.0), vec2(232.0, 48.0));
        let out = rig.pass(Vec::new(), &mut |ui| raised_box(ui, item, &pal));
        assert_eq!(fills(&out), [(item, CornerRadius::same(3), pal.raised)], "the canvas's corners of 3");

        let (x, top, bottom) = (124.0, 32.0, 152.0);
        for scale in [1.0, 1.25, 2.0] {
            let mut rig = Rig::new();
            rig.ctx.set_zoom_factor(scale);
            let _ = rig.pass(Vec::new(), &mut |_| {});
            let out = rig.pass(Vec::new(), &mut |ui| vrule(ui, x, top, bottom, &pal));
            assert_eq!(out.pixels_per_point, scale);
            let inked: Vec<Pos2> = rig
                .ctx
                .tessellate(out.shapes, out.pixels_per_point)
                .into_iter()
                .flat_map(|job| match job.primitive {
                    egui::epaint::Primitive::Mesh(mesh) => mesh.vertices,
                    _ => Vec::new(),
                })
                .filter(|v| v.color == pal.edge)
                .map(|v| v.pos)
                .collect();
            assert!(!inked.is_empty(), "at {scale}: drawn in the edge colour");
            let column = Rect::from_min_max(pos2(x, top), pos2(x + 1.0, bottom));
            assert!(inked.iter().all(|at| column.contains(*at)), "at {scale}: on the column from {x}, {top} to {bottom}: {inked:?}");
        }
    }

    // The form button, the quiet button and the select chip as the kit drew
    // them whole, before their looks came apart from their presses.

    fn form_button_whole(ui: &Ui, id: Id, rect: Rect, label: &str, primary: bool, pal: &Pal) -> Response {
        let label = bare(label);
        let response = hand(ui.interact(rect, id, Sense::click()));
        let hovered = response.hovered();
        let color = if primary {
            ui.painter().rect_filled(rect, square(), if hovered { pal.accent_hot } else { pal.accent });
            pal.on_accent
        } else {
            if hovered {
                ui.painter().rect_filled(rect, square(), pal.raised);
            }
            ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
            if hovered { pal.text } else { pal.dim }
        };
        caps(ui, rect.center(), label, FORM_BUTTON_SIZE, color, rect.width(), Align2::CENTER_CENTER);
        response
    }

    fn quiet_button_whole(ui: &Ui, id: Id, at: Pos2, label: &str, max_w: f32, pal: &Pal) -> Response {
        let w = width_of(ui, label, body(13.0)).min(max_w).max(8.0);
        let rect = Rect::from_min_size(pos2(at.x, at.y - HIT / 2.0), vec2(w, HIT));
        let response = hand(ui.interact(rect, id, Sense::click()));
        let ink = if response.hovered() { pal.text } else { pal.dim };
        text(ui, at, label, body(13.0), ink, max_w.max(1.0), Align2::LEFT_CENTER);
        response
    }

    fn select_chip_whole(ui: &Ui, id: Id, at: Pos2, words: &str, pal: &Pal) -> Response {
        let w = select_chip_width(ui, words);
        let rect = Rect::from_min_size(pos2(at.x, at.y - HIT / 2.0), vec2(w, HIT));
        let response = hand(ui.interact(rect, id, Sense::click()));
        let hovered = response.hovered();
        ui.painter().rect_filled(rect, square(), if hovered { pal.raised } else { pal.panel });
        ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, pal.edge), StrokeKind::Inside);
        let ink = if hovered { pal.text } else { pal.soft };
        chevron(ui, pos2(rect.min.x + 16.0, at.y), ink, false);
        text(ui, pos2(rect.min.x + 30.0, at.y), words, body(13.0), ink, w, Align2::LEFT_CENTER);
        response
    }

    /// The words `s` a pass drew: where, and the face and the ink of their
    /// first run.
    fn words_in(out: &egui::FullOutput, s: &str) -> (Rect, FontId, Color32) {
        out.shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == s => {
                    let format = &t.galley.job.sections[0].format;
                    Some((Rect::from_min_size(t.pos, t.galley.size()), format.font_id.clone(), format.color))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{s:?} drawn"))
    }

    /// The form button, the quiet button and the select chip draw, at rest
    /// and under the pointer, shape for shape what they drew when their
    /// paint and their press were one, on the same target with the same
    /// hand; and each one's look alone, told what the pointer does, draws
    /// that too and takes nothing. Quiet words of another size stand on a
    /// target as tall as asked and as wide as they are. Without it a page's
    /// button and a face's, the same piece, could part by a shade or a
    /// point.
    #[test]
    fn the_looks_apart_from_their_presses_draw_what_the_buttons_drew() {
        let mut rig = Rig::new();
        let pal = &Pal::now();
        let id = Id::new("probe-look");
        let (rect, at) = (Rect::from_min_size(pos2(30.5, 43.25), vec2(180.0, FORM_BUTTON_H)), pos2(30.5, 60.25));
        let (form, quiet, chip) = ("Pick a random song ▸", "Skip for now", "Recently played");
        type Button<'a> = Box<dyn Fn(&Ui) -> Response + 'a>;
        type Look<'a> = Box<dyn Fn(&Ui, bool) + 'a>;
        let mut cases: Vec<(&str, Button, Button, Look)> = Vec::new();
        for (what, primary) in [("the primary", true), ("the form's button", false)] {
            cases.push((
                what,
                Box::new(move |ui: &Ui| form_button(ui, id, rect, form, primary, pal)),
                Box::new(move |ui: &Ui| form_button_whole(ui, id, rect, form, primary, pal)),
                Box::new(move |ui: &Ui, hot| form_button_look(ui, rect, form, primary, hot, pal)),
            ));
        }
        for (what, max_w) in [("the quiet button", 300.0), ("the quiet button, cut", 40.0)] {
            cases.push((
                what,
                Box::new(move |ui: &Ui| quiet_button(ui, id, at, quiet, max_w, pal)),
                Box::new(move |ui: &Ui| quiet_button_whole(ui, id, at, quiet, max_w, pal)),
                Box::new(move |ui: &Ui, hot| quiet_look(ui, at, quiet, 13.0, max_w, hot, pal)),
            ));
        }
        cases.push((
            "the select chip",
            Box::new(move |ui: &Ui| select_chip(ui, id, at, chip, pal)),
            Box::new(move |ui: &Ui| select_chip_whole(ui, id, at, chip, pal)),
            Box::new(move |ui: &Ui, hot| select_chip_look(ui, select_chip_rect(ui, at, chip), chip, hot, false, pal)),
        ));
        for (what, button, whole, look) in &cases {
            let mut drawn = Vec::new();
            for hot in [false, true] {
                let pointer = if hot { pos2(40.0, 60.0) } else { pos2(390.0, 190.0) };
                let target = Cell::new(Rect::NOTHING);
                // Once first, so the pass after it finds the pointer on it.
                let _ = rig.pass(vec![moved(pointer)], &mut |ui| target.set(button(ui).rect));
                let now = rig.pass(Vec::new(), &mut |ui| target.set(button(ui).rect));
                let on = target.get();
                let was = rig.pass(Vec::new(), &mut |ui| target.set(whole(ui).rect));
                assert!(now.shapes == was.shapes, "{what}, hot {hot}: as it was drawn: {:?} for {:?}", now.shapes, was.shapes);
                assert_eq!((on, hand_in(&now), hand_in(&was)), (target.get(), hot, hot), "{what}, hot {hot}: its target and its hand");
                let alone = rig.pass(Vec::new(), &mut |ui| look(ui, hot));
                assert!(alone.shapes == now.shapes, "{what}, hot {hot}: the look alone: {:?} for {:?}", alone.shapes, now.shapes);
                let alone = rig.pass(Vec::new(), &mut |ui| look(ui, hot));
                assert!(rig.ctx.read_response(id).is_none() && !hand_in(&alone), "{what}: the look takes nothing");
                drawn.push(now.shapes);
            }
            assert!(!drawn[0].is_empty() && drawn[0] != drawn[1], "{what}: the pointer changes its look");
        }

        let got = Cell::new((Rect::NOTHING, Rect::NOTHING, 0.0));
        let _ = rig.pass(Vec::new(), &mut |ui| {
            got.set((quiet_rect(ui, at, "clear", 12.5, 20.0, 300.0), quiet_rect(ui, at, "clear", 12.5, 20.0, 15.0), width_of(ui, "clear", body(12.5))));
        });
        let (whole, cut, w) = got.get();
        assert_eq!(whole, Rect::from_min_size(pos2(at.x, at.y - 10.0), vec2(w, 20.0)), "as wide as its words, as tall as asked");
        assert_eq!((cut.min, cut.width()), (whole.min, 15.0), "no wider than its room");
        for (hot, ink) in [(false, pal.dim), (true, pal.text)] {
            let out = rig.pass(Vec::new(), &mut |ui| quiet_look(ui, at, "clear", 12.5, 300.0, hot, pal));
            let (drawn, font, color) = words_in(&out, "clear");
            assert_eq!((font, color), (body(12.5), ink), "hot {hot}");
            assert!(drawn.min.x == whole.min.x && (drawn.width() - w).abs() < 0.01, "on its target: {drawn:?} in {whole:?}");
        }
    }

    // The field box and the tall primary as the kit drew them whole, before
    // their looks came apart from their sensing.

    fn field_box_whole(ui: &Ui, id: Id, rect: Rect, input: &Input, pal: &Pal) -> Typed {
        let sense = if input.enabled { Sense::click() } else { Sense::hover() };
        let mut response = ui.interact(rect, id, sense);
        if input.enabled {
            response = response.on_hover_cursor(CursorIcon::Text);
        }
        let hovered = input.enabled && response.hovered();
        let focused = input.enabled && input.focused;
        let (fill, edge, ink) = if input.enabled {
            let edge = if hovered {
                pal.dim
            } else if focused {
                pal.accent
            } else {
                pal.edge_strong
            };
            (pal.ground, edge, if focused && input.lit { pal.accent } else { pal.text })
        } else {
            (pal.panel, pal.edge, pal.dim)
        };
        ui.painter().rect_filled(rect, square(), fill);
        ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, edge), StrokeKind::Inside);

        let mut view = rect.shrink2(vec2(FIELD_PAD, 0.0));
        if input.search {
            let o = pos2(rect.min.x + 10.0, rect.center().y - 7.0);
            let stroke = Stroke::new(1.4, pal.dim);
            ui.painter().circle_stroke(o + vec2(6.0, 6.0), 4.2 - stroke.width / 2.0, stroke);
            ui.painter().line_segment([o + vec2(9.2, 9.2), o + vec2(12.5, 12.5)], stroke);
            view.min.x = rect.min.x + 30.0;
        }

        let font = if input.mono { mono(12.5) } else { body(14.0) };
        let (line, caret_at, composing) = field_line(input);
        let clip = ui.painter().with_clip_rect(view.intersect(ui.clip_rect()));
        let reach = ui.painter().with_clip_rect(view.with_min_x(view.min.x - FIELD_PAD / 2.0).intersect(ui.clip_rect()));
        if line.is_empty() && !input.placeholder.is_empty() {
            let galley = ui.painter().layout_no_wrap(input.placeholder.to_string(), font.clone(), pal.dim);
            reach.galley(pos2(view.min.x, rect.center().y - galley.size().y / 2.0), galley, pal.dim);
        }
        let mut job = field_job(&line, composing, font.clone(), ink);
        if !focused {
            job.wrap = TextWrapping::truncate_at_width(view.width().max(1.0));
        }
        let galley = ui.painter().layout_job(job);
        let caret_x = galley.pos_from_cursor(CCursor::new(caret_at)).min.x;
        let memory = id.with("window");
        let offset = if focused {
            let last = ui.ctx().data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0);
            let offset = scroll_to_caret(last, caret_x, galley.size().x, view.width());
            ui.ctx().data_mut(|d| d.insert_temp(memory, offset));
            offset
        } else {
            ui.ctx().data_mut(|d| d.remove::<f32>(memory));
            0.0
        };
        let origin = pos2(view.min.x - offset, rect.center().y - galley.size().y / 2.0);
        if offset > 0.0 {
            let from = view.min.x + whole_glyph(&galley, offset) - offset;
            clip.with_clip_rect(clip.clip_rect().with_min_x(from.max(clip.clip_rect().min.x))).galley(origin, galley, ink);
        } else {
            reach.galley(origin, galley, ink);
        }

        let caret = focused.then(|| {
            let x = (origin.x + caret_x).round();
            let h = font.size + 5.0;
            let bar = Rect::from_min_size(pos2(x, rect.center().y - h / 2.0), vec2(1.0, h));
            ui.painter().rect_filled(bar, 0.0, pal.accent);
            pos2(x, bar.max.y)
        });
        Typed { response, caret }
    }

    fn tall_button_whole(ui: &Ui, id: Id, rect: Rect, label: &str, enabled: bool, live: bool, pal: &Pal) -> Response {
        let acts = enabled && live;
        let response = ui.interact(rect, id, if acts { Sense::click() } else { Sense::hover() });
        let response = if acts { hand(response) } else { response };
        let ink = match (enabled, acts && response.hovered()) {
            (false, _) => pal.dim,
            (true, true) => pal.accent_hot,
            (true, false) => pal.accent,
        };
        ui.painter().rect_stroke(rect, square(), Stroke::new(1.0, ink), StrokeKind::Inside);
        let label = bare(label);
        let words = caps_width(ui, label, TALL_SIZE);
        let mark = if enabled { TALL_MARK } else { 0.0 };
        let left = (rect.center().x - (words + mark) / 2.0).max(rect.min.x + 1.0);
        let room = (rect.max.x - left - mark).max(1.0);
        let drawn = caps(ui, pos2(left, rect.center().y), label, TALL_SIZE, ink, room, Align2::LEFT_CENTER);
        if enabled {
            pointer(ui, pos2(drawn.max.x + 10.0 + 2.5, led_mid(ui, rect.center().y, &strong(TALL_SIZE), true)), ink);
        }
        response
    }

    /// The field box draws every kind of field, at rest and under the
    /// pointer, shape for shape as it did when its paint and its sensing
    /// were one, with the same target, caret and cursor; and its look alone,
    /// told whether the pointer lights it, draws that too and takes nothing.
    /// A long value's window, kept from pass to pass, stays where it stood
    /// as the caret steps back inside it, as it did, and only the memory
    /// keeps it there.
    /// A field's look at Files' 24 points, words of 13, stands its 12-point
    /// magnifier 9 in and its words, its placeholder and its caret 27 in, the
    /// caret 18 tall; its edge is strong at rest, dim under the pointer and
    /// the accent's while focused; a long value is windowed to its caret
    /// short of the clear the box keeps at its end, and cut with an ellipsis
    /// there at rest. Without the twin a field of Admin's or the MP3 tab's
    /// could move by a point when Files' came apart from it.
    #[test]
    fn a_field_look_at_24_pt_and_field_box_draws_what_it_drew() {
        let mut rig = Rig::new();
        let pal = &Pal::now();
        let id = Id::new("probe-field-look");
        let rect = Rect::from_min_size(pos2(20.5, 40.25), vec2(260.0, FIELD_H));
        let long = "/Volumes/NAS/Field Recordings 2024/a very long folder name/track.flac";
        let inputs = [
            ("empty, with a placeholder", Input::new("", 0).placeholder("Search the library")),
            ("a value at rest", Input::new("Field Recordings", 5)),
            ("focused", Input::new("Field Recordings", 5).focused(true, "")),
            ("long, focused at its end", Input::new(long, long.chars().count()).focused(true, "")),
            ("long at rest, in the monospace", Input::new(long, 0).mono()),
            ("searching", Input::new("cassini", 7).focused(true, "").search()),
            ("searching, empty", Input::new("", 0).search().placeholder("filter")),
            ("composing", Input::new("ab", 1).focused(true, "\u{304b}\u{306a}")),
            ("masked", Input::new("secret", 6).focused(true, "").masked()),
            ("lit", Input::new("track.flac", 3).focused(true, "").lit()),
            ("disabled", Input::new("Field Recordings", 5).enabled(false)),
        ];
        for (what, input) in &inputs {
            let style = FieldStyle { size: 14.0, pad: FIELD_PAD, glass: input.search.then_some((14.0, 30.0)), end: 0.0, caps: false };
            for hot in [false, true] {
                let pointer = if hot { rect.center() } else { pos2(390.0, 190.0) };
                let typed = RefCell::new(None);
                let probe = |ui: &Ui, whole: bool| {
                    let got = if whole { field_box_whole(ui, id, rect, input, pal) } else { field_box(ui, id, rect, input, pal) };
                    *typed.borrow_mut() = Some((got.response.rect, got.caret));
                };
                // Once first, so the pass after it finds the pointer on it.
                let _ = rig.pass(vec![moved(pointer)], &mut |ui| probe(ui, false));
                let now = rig.pass(Vec::new(), &mut |ui| probe(ui, false));
                let now_typed = typed.take();
                let was = rig.pass(Vec::new(), &mut |ui| probe(ui, true));
                assert!(now.shapes == was.shapes, "{what}, hot {hot}: as it was drawn: {:?} for {:?}", now.shapes, was.shapes);
                assert_eq!(now_typed, typed.take(), "{what}, hot {hot}: its target and its caret");
                assert_eq!(now.platform_output.cursor_icon, was.platform_output.cursor_icon, "{what}, hot {hot}: its cursor");
                let lit = hot && input.enabled;
                let alone = rig.pass(Vec::new(), &mut |ui| {
                    let _ = field_look(ui, id, rect, input, &style, lit, pal);
                });
                assert!(alone.shapes == now.shapes, "{what}, hot {hot}: the look alone: {:?} for {:?}", alone.shapes, now.shapes);
                let alone = rig.pass(Vec::new(), &mut |ui| {
                    let _ = field_look(ui, id, rect, input, &style, lit, pal);
                });
                assert!(rig.ctx.read_response(id).is_none() && alone.platform_output.cursor_icon == CursorIcon::Default, "{what}: the look takes nothing");
            }
        }

        // The window kept from pass to pass: a long value focused at its end,
        // then its caret six letters back, still in view, under one id; drawn
        // by the field box and by its twin, each from no memory.
        let memory = id.with("window");
        let _ = rig.pass(vec![moved(pos2(390.0, 190.0))], &mut |_| {});
        let end = long.chars().count();
        let mut kept = Vec::new();
        for whole in [false, true] {
            rig.ctx.data_mut(|d| d.remove::<f32>(memory));
            let mut passes = Vec::new();
            for caret in [end, end - 6] {
                let input = Input::new(long, caret).focused(true, "");
                let foot = Cell::new(None);
                let out = rig.pass(Vec::new(), &mut |ui| {
                    let typed = if whole { field_box_whole(ui, id, rect, &input, pal) } else { field_box(ui, id, rect, &input, pal) };
                    foot.set(typed.caret);
                });
                passes.push((out.shapes, foot.get()));
            }
            kept.push(passes);
        }
        assert!(kept[0] == kept[1], "the window kept as it was: {:?} for {:?}", kept[0], kept[1]);
        rig.ctx.data_mut(|d| d.remove::<f32>(memory));
        let fresh = Cell::new(None);
        let _ = rig.pass(Vec::new(), &mut |ui| fresh.set(field_box(ui, id, rect, &Input::new(long, end - 6).focused(true, ""), pal).caret));
        assert_ne!(fresh.get(), kept[0][1].1, "from no memory the caret stands elsewhere: the memory held it");

        // Files' filter: 24 points tall, words of 13, the 12-point magnifier
        // 9 in and the words 27, a clear kept at its end.
        let files = FieldStyle { size: 13.0, pad: 9.0, glass: Some((12.0, 27.0)), end: 22.0, caps: true };
        let field = Rect::from_min_max(pos2(20.0, 52.0), pos2(388.0, 76.0));
        let (left, mid) = (field.min.x, field.center().y);
        let look = |rig: &mut Rig, input: Input, hot: bool| {
            let caret = Cell::new(None);
            let out = rig.pass(Vec::new(), &mut |ui| caret.set(field_look(ui, id, field, &input, &files, hot, pal)));
            (out, caret.get())
        };
        let edge = |out: &egui::FullOutput| {
            out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Rect(r) if r.rect == field && r.stroke.width == 1.0 => Some(r.stroke.color),
                _ => None,
            })
        };

        let (out, caret) = look(&mut rig, Input::new("", 0).focused(true, ""), false);
        assert_eq!(caret, Some(pos2(left + 27.0, mid + 9.0)), "before a letter: the caret 27 in, its foot 9 under the middle");
        let bar = out.shapes.iter().any(|c| matches!(&c.shape, Shape::Rect(r) if r.fill == pal.accent && r.rect == Rect::from_min_size(pos2(left + 27.0, mid - 9.0), vec2(1.0, 18.0))));
        assert!(bar, "a steady caret 18 tall");
        assert_eq!(edge(&out), Some(pal.accent), "the accent's edge while focused");
        let o = pos2(left + 9.0, mid - 6.0);
        let ring = out.shapes.iter().any(|c| match &c.shape {
            Shape::Circle(ring) => (ring.center - (o + vec2(5.0, 5.0))).length() < 1e-3 && (ring.radius - 2.8).abs() < 1e-3 && ring.stroke == Stroke::new(1.4, pal.dim),
            _ => false,
        });
        assert!(ring, "the 12-point magnifier 9 in, dim");
        assert!(!out.shapes.iter().any(|c| matches!(&c.shape, Shape::Text(t) if !t.galley.text().is_empty())), "no words before a letter");

        let (out, caret) = look(&mut rig, Input::new("cassini v", 9).focused(true, ""), true);
        let (words, font, ink) = words_in(&out, "cassini v");
        assert_eq!((words.min.x, font, ink), (left + 27.0, body(13.0), pal.text), "the value 27 in, in words of 13");
        assert!(caret.is_some_and(|foot| foot.x >= words.max.x - 0.5 && foot.y == mid + 9.0), "the caret after it: {caret:?} {words:?}");
        assert_eq!(edge(&out), Some(pal.dim), "the pointer's edge wins, as field_box's does");

        for (hot, ink) in [(false, pal.edge_strong), (true, pal.dim)] {
            let (out, caret) = look(&mut rig, Input::new("", 0).placeholder("filter"), hot);
            let (words, font, color) = words_in(&out, "filter");
            assert_eq!((words.min.x, font, color, caret), (left + 27.0, body(13.0), pal.dim, None), "hot {hot}: the placeholder dim, 27 in");
            assert_eq!(edge(&out), Some(ink), "hot {hot}: its edge");
        }

        let end = field.max.x - 22.0;
        let (out, caret) = look(&mut rig, Input::new(long, long.chars().count()).focused(true, ""), false);
        let foot = caret.expect("focused");
        assert!(foot.x <= end && foot.x > end - 4.0, "the caret windowed into view short of the clear: {foot:?}");
        let clip = out.shapes.iter().find_map(|c| matches!(&c.shape, Shape::Text(t) if t.galley.text() == long).then_some(c.clip_rect));
        assert_eq!(clip.map(|clip| clip.max.x), Some(end), "the value clipped where the clear begins");
        let (out, _) = look(&mut rig, Input::new(long, 0), false);
        let cut = out.shapes.iter().find_map(|c| match &c.shape {
            Shape::Text(t) if t.galley.text().starts_with("/Volumes") => Some(t.galley.size().x),
            _ => None,
        });
        assert!(cut.is_some_and(|w| w <= end - (left + 27.0) + 0.5), "at rest cut with an ellipsis before the clear: {cut:?}");
    }

    /// The tall primary draws, enabled or not, live or not, at rest and under
    /// the pointer, shape for shape as it did when its paint and its press
    /// were one, on the same target with the same hand; and its look alone,
    /// told whether the pointer lights it, draws that too and takes nothing.
    /// Without the twin Try again and Add a server in Files' egui face, which
    /// sense through the frame's gate, could part from every page's primary
    /// by a shade.
    #[test]
    fn the_tall_buttons_look_apart_from_its_press_draws_what_it_drew() {
        let mut rig = Rig::new();
        let pal = &Pal::now();
        let id = Id::new("probe-tall-look");
        let rect = Rect::from_min_size(pos2(30.5, 40.25), vec2(180.0, TALL_H));
        let label = "Try again";
        for (enabled, live) in [(true, true), (false, true), (true, false)] {
            let mut drawn = Vec::new();
            for hot in [false, true] {
                let pointer = if hot { rect.center() } else { pos2(390.0, 190.0) };
                let target = Cell::new(Rect::NOTHING);
                let _ = rig.pass(vec![moved(pointer)], &mut |ui| target.set(tall_button(ui, id, rect, label, enabled, live, pal).rect));
                let now = rig.pass(Vec::new(), &mut |ui| target.set(tall_button(ui, id, rect, label, enabled, live, pal).rect));
                let on = target.get();
                let was = rig.pass(Vec::new(), &mut |ui| target.set(tall_button_whole(ui, id, rect, label, enabled, live, pal).rect));
                let what = format!("enabled {enabled}, live {live}, hot {hot}");
                assert!(now.shapes == was.shapes, "{what}: as it was drawn: {:?} for {:?}", now.shapes, was.shapes);
                let acts = enabled && live && hot;
                assert_eq!((on, hand_in(&now), hand_in(&was)), (target.get(), acts, acts), "{what}: its target and its hand");
                let alone = rig.pass(Vec::new(), &mut |ui| tall_button_look(ui, rect, label, enabled, acts, pal));
                assert!(alone.shapes == now.shapes, "{what}: the look alone: {:?} for {:?}", alone.shapes, now.shapes);
                let alone = rig.pass(Vec::new(), &mut |ui| tall_button_look(ui, rect, label, enabled, acts, pal));
                assert!(rig.ctx.read_response(id).is_none() && !hand_in(&alone), "{what}: the look takes nothing");
                drawn.push(now.shapes);
            }
            assert_eq!(drawn[0] != drawn[1], enabled && live, "enabled {enabled}, live {live}: the pointer lights it only where it acts");
        }
    }

    /// While its list hangs a select chip's words are in the accent's
    /// semibold, under the pointer or not, and the chip keeps the box it had
    /// at rest, its fill, its edge and its chevron the pointer's as ever: a
    /// wider face takes of the room after the words and is cut before the
    /// box's edge. A box measured anew for the semibold would grow under the
    /// list it opens.
    #[test]
    fn a_lit_select_chip_wears_the_accents_semibold_inside_the_box_it_had() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        for words in ["Recently played", "Songs played last, in the house and out of it"] {
            for hot in [false, true] {
                let boxed = Cell::new(Rect::NOTHING);
                let mut draw = |lit: bool| {
                    rig.pass(Vec::new(), &mut |ui| {
                        boxed.set(select_chip_rect(ui, pos2(24.0, 60.0), words));
                        select_chip_look(ui, boxed.get(), words, hot, lit, &pal);
                    })
                };
                let (rest, lit) = (draw(false), draw(true));
                let ((was, plain, quiet), (now, font, ink)) = (words_in(&rest, words), words_in(&lit, words));
                assert_eq!((plain, quiet), (body(13.0), if hot { pal.text } else { pal.soft }), "{words:?}, hot {hot}: at rest");
                assert_eq!((font, ink), (strong(13.0), pal.accent), "{words:?}, hot {hot}: lit");
                assert_eq!(now.min.x, was.min.x, "from where they stood");
                assert!(now.max.x <= boxed.get().max.x - 1.0, "{words:?} inside the box's edge: {now:?} in {:?}", boxed.get());
                let beside = |out: &egui::FullOutput| out.shapes.iter().filter(|c| !matches!(c.shape, Shape::Text(_))).cloned().collect::<Vec<_>>();
                assert!(beside(&rest) == beside(&lit), "the fill, the edge and the chevron as ever");
                // A face so much wider that they cannot stand whole.
                let narrow = boxed.get().with_max_x(boxed.get().max.x - 20.0);
                let out = rig.pass(Vec::new(), &mut |ui| select_chip_look(ui, narrow, words, hot, true, &pal));
                let (cut, ..) = words_in(&out, words);
                assert!(cut.max.x <= narrow.max.x - 1.0 && cut.width() < now.width(), "{words:?} cut inside the edge: {cut:?} in {narrow:?}");
            }
        }
    }

    /// A list's column, its rows and how many of them show: a thumb 40
    /// points long with 120 to run, 4 a row.
    const TRACK: Rect = Rect { min: pos2(380.0, 20.0), max: pos2(386.0, 180.0) };
    const ROWS: usize = 40;
    const VIEW: usize = 10;

    /// A model's list under a live thumb, which what the thumb reports moves
    /// as the frame's duties move theirs: the press's act, then the drag.
    struct List {
        rig: Rig,
        first: usize,
        /// Whether its cells are live, and whether egui runs its passes
        /// twice.
        live: bool,
        again: bool,
    }

    /// What a pass over a [`List`] gave: what its runs reported between
    /// them, each once at most, the thumb it drew and its colour, and
    /// whether it asked for the hand.
    struct Step {
        jump: Option<(Pos2, usize)>,
        drag: Option<usize>,
        thumb: Rect,
        color: Color32,
        hand: bool,
    }

    impl Step {
        /// What it reported.
        fn told(&self) -> (Option<(Pos2, usize)>, Option<usize>) {
            (self.jump, self.drag)
        }

        /// How it drew the thumb: its colour, and the hand.
        fn look(&self) -> (Color32, bool) {
            (self.color, self.hand)
        }
    }

    impl List {
        fn new(first: usize) -> List {
            List { rig: Rig::new(), first, live: true, again: false }
        }

        /// The next pass, with `events`.
        fn step(&mut self, events: Vec<egui::Event>) -> Step {
            let live = if self.live { vec![Rect::from_min_size(Pos2::ZERO, SCREEN)] } else { Vec::new() };
            let (first, again) = (self.first, self.again);
            let mut given: Vec<Thumbed> = Vec::new();
            let out = self.rig.pass(events, &mut |ui| {
                let gate = Gate::of(ui, &live, true);
                given.push(live_thumb(ui, Id::new("probe-thumb"), TRACK, ROWS, VIEW, first, &gate, &Pal::now()));
                if again {
                    ui.ctx().request_discard("a second run");
                }
            });
            assert_eq!(given.len(), if again { 2 } else { 1 });
            let jumps: Vec<(Pos2, usize)> = given.iter().filter_map(|run| run.jump).collect();
            let drags: Vec<usize> = given.iter().filter_map(|run| run.drag).collect();
            assert!(jumps.len() <= 1 && drags.len() <= 1, "reported once: {given:?}");
            let drawn = fills(&out);
            assert_eq!(drawn.len(), 1, "the thumb alone: {drawn:?}");
            let (thumb, corners, color) = drawn[0];
            assert_eq!((corners, given.last().unwrap().rect), (CornerRadius::same(3), Some(thumb)));
            self.first = jumps.first().map_or(self.first, |(_, row)| *row);
            self.first = drags.first().copied().unwrap_or(self.first);
            Step { jump: jumps.first().copied(), drag: drags.first().copied(), thumb, color, hand: hand_in(&out) }
        }
    }

    /// The point of [`TRACK`] `y` down the screen.
    fn on_track(y: f32) -> Pos2 {
        pos2(TRACK.center().x, y)
    }

    /// The hand works a live thumb as it works the server log's: a press on
    /// the track brings its middle under it, one on the thumb takes it where
    /// it came down and moves nothing, and held it follows the hand by whole
    /// rows, on the track or off it and no further than its ends, to the
    /// release, its accent and the hand kept. Held still, or moved within
    /// its row, it reports nothing: reported on every pass, a scroll to
    /// where the view stood redrew the player a hundred times a second under
    /// a thumb no one moved.
    #[test]
    fn a_live_thumb_jumps_takes_and_lets_go_by_whole_rows() {
        let pal = Pal::now();
        let (rest, held) = (pal.dim.gamma_multiply(THUMB_REST), (pal.accent, true));
        let on = on_track;
        let mut list = List::new(0);
        let _ = list.step(vec![moved(on(140.0))]);
        let step = list.step(vec![button(on(140.0), Primary, true)]);
        assert_eq!((step.told(), step.look()), ((Some((on(140.0), 25)), None), held), "a press on the track: a jump, and the thumb in the hand");
        let step = list.step(Vec::new());
        assert_eq!((step.told(), step.thumb.center().y), ((None, None), 140.0), "held still: nothing more, its middle under the hand");
        for (to, row, what) in [
            (on(141.0), None, "moved within its row"),
            (pos2(200.0, 100.0), Some(15), "moved off the track"),
            (pos2(200.0, -50.0), Some(0), "over its top"),
            (on(500.0), Some(30), "past its foot"),
        ] {
            let step = list.step(vec![moved(to)]);
            assert_eq!((step.told(), step.look()), ((None, row), held), "{what}");
            let step = list.step(Vec::new());
            assert_eq!((step.told(), step.look()), ((None, None), held), "{what}, then still");
        }
        let step = list.step(vec![button(on(500.0), Primary, false)]);
        assert_eq!((step.told(), step.look()), ((None, None), (rest, false)), "let go");
        assert_eq!(list.step(vec![moved(on(60.0))]).told(), (None, None), "and followed no more");

        // The thumb, at the list's end: 140 to 180.
        let _ = list.step(vec![moved(on(150.0))]);
        let step = list.step(vec![button(on(150.0), Primary, true)]);
        assert_eq!((step.told(), step.look()), ((None, None), held), "a press on the thumb takes it and moves nothing");
        assert_eq!(list.step(vec![moved(on(130.0))]).told(), (None, Some(25)), "20 points up, five rows: held where it was taken");
        let step = list.step(vec![moved(on(110.0)), button(on(110.0), Primary, false), moved(on(60.0))]);
        assert_eq!((step.told(), step.look()), ((None, Some(20)), (pal.dim, true)), "a move, the release and a move in one pass: the first move alone");

        // Presses whose release or moves come in the same pass.
        let step = list.step(vec![button(on(40.0), Primary, true), button(on(40.0), Primary, false)]);
        assert_eq!((step.told(), step.look()), ((Some((on(40.0), 0)), None), (pal.dim, true)), "a tap: a jump, and nothing held");
        assert_eq!(list.step(vec![moved(on(90.0))]).told(), (None, None));
        let step = list.step(vec![button(on(140.0), Primary, true), moved(on(40.0))]);
        assert_eq!((step.told(), list.first), ((Some((on(140.0), 25)), Some(0)), 0), "a press and a move back: the jump, then the way back from it");
        let _ = list.step(vec![button(on(40.0), Primary, false)]);
        let _ = list.step(vec![button(on(30.0), Primary, true)]);
        let step = list.step(vec![moved(on(90.0)), button(on(90.0), Primary, false), button(on(170.0), Primary, true)]);
        assert_eq!((step.told(), list.first), ((Some((on(170.0), 30)), None), 30), "a move before the press is over: where the press brings it");
        let _ = list.step(vec![button(on(170.0), Primary, false)]);

        // Passes egui runs twice: [`List::step`] holds each to one report.
        list.again = true;
        assert_eq!(list.step(vec![button(on(60.0), Primary, true)]).told(), (Some((on(60.0), 5)), None), "a press");
        let step = list.step(vec![moved(on(100.0))]);
        assert_eq!((step.told(), step.look()), ((None, Some(15)), held), "a move, the thumb still in the hand");
        let step = list.step(vec![button(on(100.0), Primary, false)]);
        assert_eq!((step.told(), step.look()), ((None, None), (pal.dim, true)), "the release");
    }

    /// At rest a live thumb is the kit's, where `list_thumb` stands it, the
    /// dim under the pointer with the hand, and none is drawn while the list
    /// shows its every row. Over dead cells it lights nothing and takes no
    /// press, while a hold that began over live ones goes on to its release.
    /// A thumb that no pass drew since is let go of: its release came while
    /// its list was folded away, and kept, the hold moved the list with no
    /// button down once the list was back.
    #[test]
    fn a_live_thumb_is_the_kits_at_rest_and_keeps_no_hold_it_did_not_draw() {
        let pal = Pal::now();
        let (rest, lit, held) = ((pal.dim.gamma_multiply(THUMB_REST), false), (pal.dim, true), (pal.accent, true));
        let on = on_track;
        for first in [0, 7, 30] {
            let mut list = List::new(first);
            let kit = list.rig.pass(vec![moved(pos2(10.0, 10.0))], &mut |ui| list_thumb(ui, TRACK, VIEW, ROWS, first, &pal));
            let step = list.step(Vec::new());
            assert_eq!(fills(&kit), [(step.thumb, CornerRadius::same(3), step.color)], "row {first} at its top: the kit's thumb");
            assert_eq!((step.told(), step.look()), ((None, None), rest), "at rest");
            let step = list.step(vec![moved(on(170.0))]);
            assert_eq!((step.told(), step.look()), ((None, None), lit), "the pointer on its track");
        }
        let mut rig = Rig::new();
        for (len, visible, track) in [(VIEW, VIEW, TRACK), (3, VIEW, TRACK), (0, 0, TRACK), (ROWS, VIEW, TRACK.with_max_y(TRACK.min.y))] {
            let given = Cell::new(Thumbed { rect: Some(TRACK), ..Thumbed::default() });
            let out = rig.pass(Vec::new(), &mut |ui| {
                let gate = Gate::of(ui, &[], true);
                given.set(live_thumb(ui, Id::new("probe-none"), track, len, visible, 0, &gate, &pal));
            });
            assert!(given.get() == Thumbed::default() && out.shapes.is_empty(), "{len} rows, {visible} in view of {track:?}: none");
        }
        // As short as a thumb gets, and still on its track at either end,
        // and where the list has shortened under its view.
        for first in [0, 3990, 4100] {
            let given = Cell::new(None);
            let _ = rig.pass(Vec::new(), &mut |ui| {
                let gate = Gate::of(ui, &[], true);
                given.set(live_thumb(ui, Id::new("probe-long"), TRACK, 4000, VIEW, first, &gate, &pal).rect);
            });
            let thumb = given.get().expect("a thumb");
            assert!(thumb.height() == THUMB_MIN && TRACK.expand(0.01).contains_rect(thumb), "from row {first}: {thumb:?}");
        }
        // A track no longer than its thumb: held, it has nowhere to go.
        let live = [TRACK.with_max_y(TRACK.min.y + 10.0)];
        let given = Cell::new(Thumbed::default());
        for events in [vec![moved(on(25.0))], vec![button(on(25.0), Primary, true)], vec![moved(on(90.0))], vec![button(on(90.0), Primary, false)]] {
            let _ = rig.pass(events, &mut |ui| {
                let gate = Gate::of(ui, &live, true);
                given.set(live_thumb(ui, Id::new("probe-short"), live[0], ROWS, VIEW, 7, &gate, &pal));
            });
            assert_eq!(given.get(), Thumbed { rect: Some(live[0]), ..Thumbed::default() }, "as long as its track, and still");
        }

        let mut list = List::new(0);
        list.live = false;
        let step = list.step(vec![moved(on(140.0))]);
        assert_eq!((step.told(), step.look()), ((None, None), rest), "dead cells: no light and no hand");
        let step = list.step(vec![button(on(140.0), Primary, true)]);
        assert_eq!((step.told(), step.look()), ((None, None), rest), "and no press");
        assert_eq!(list.step(vec![moved(on(100.0))]).told(), (None, None));
        let _ = list.step(vec![button(on(100.0), Primary, false)]);
        list.live = true;
        let _ = list.step(vec![moved(on(30.0))]);
        let _ = list.step(vec![button(on(30.0), Primary, true)]);
        list.live = false;
        let step = list.step(vec![moved(on(50.0))]);
        assert_eq!((step.told(), step.look()), ((None, Some(5)), held), "a hold begun over live cells goes on");
        let step = list.step(vec![button(on(50.0), Primary, false)]);
        assert_eq!((step.told(), step.look()), ((None, None), rest), "to its release");

        // Held while its list is folded away, the button let go there or
        // not: nothing is held when it is back.
        for released in [true, false] {
            let mut list = List::new(0);
            let _ = list.step(vec![moved(on(30.0))]);
            assert_eq!(list.step(vec![button(on(30.0), Primary, true)]).look(), held);
            let away = if released { vec![button(on(30.0), Primary, false)] } else { Vec::new() };
            let _ = list.rig.pass(away, &mut |_| {});
            let step = list.step(vec![moved(on(90.0))]);
            assert_eq!((step.told(), step.color == pal.accent), ((None, None), false), "released {released}: let go of");
        }
    }

    /// The band a model's rows stand in, eight rows of [`ROW_H`].
    const BAND: Rect = Rect { min: pos2(40.0, 20.0), max: pos2(340.0, 180.0) };
    const ROW_H: f32 = 20.0;

    /// Slot `k`'s box in [`BAND`].
    fn slot_box(k: usize) -> Rect {
        Rect::from_min_size(pos2(BAND.min.x, BAND.min.y + ROW_H * k as f32), vec2(BAND.width() - BAR_ROOM, ROW_H))
    }

    /// The middle of slot `k`'s words, well off its verb.
    fn on_slot(k: usize) -> Pos2 {
        pos2(100.0, slot_box(k).center().y)
    }

    /// How a row stood for its face: its slot, its entry, the entry its press
    /// goes to, and whether it was lit, ringed and sensed.
    type Stood = (usize, usize, Option<usize>, bool, bool, bool);

    /// What one run of a pass over a [`Model`] gave: its report, how each row
    /// stood, and where a lit row's verb took a press.
    struct Run {
        shown: RowsShown,
        stood: Vec<Stood>,
        verb: Option<(usize, Pos2)>,
    }

    impl Run {
        /// The rows lit: their slots and entries.
        fn lit(&self) -> Vec<(usize, usize)> {
            self.stood.iter().filter(|s| s.3).map(|s| (s.0, s.1)).collect()
        }
    }

    /// A model's list under [`ModelRows`] over [`BAND`]: its entries' keys,
    /// the window the model gives each pass, its cursor and the live points.
    /// A lit row hangs one verb, 20 points wide 2 in from its end.
    struct Model {
        rig: Rig,
        keys: Vec<u64>,
        first: usize,
        cursor: Option<usize>,
        live: Vec<Rect>,
    }

    impl Model {
        fn new(len: u64) -> Model {
            Model { rig: Rig::new(), keys: (100..100 + len).collect(), first: 0, cursor: None, live: vec![Rect::from_min_size(Pos2::ZERO, SCREEN)] }
        }

        fn id() -> Id {
            Id::new("probe-rows")
        }

        /// The next pass, with `events`, which egui runs twice if `again`:
        /// each run's, and what the pass put out.
        fn pass(&mut self, events: Vec<egui::Event>, again: bool) -> (Vec<Run>, egui::FullOutput) {
            let visible = ModelRows::fit(BAND, ROW_H).min(self.keys.len());
            let (keys, first, cursor, live) = (&self.keys, self.first, self.cursor, &self.live);
            let pal = Pal::now();
            let mut runs = Vec::new();
            let out = self.rig.pass(events, &mut |ui| {
                let gate = Gate::of(ui, live, true);
                let rows = ModelRows { id: Model::id(), band: BAND, row_h: ROW_H, first, visible, len: keys.len(), cursor, verbs: 1, gate: &gate };
                let (mut stood, mut verb) = (Vec::new(), None);
                let shown = rows.show(ui, &pal, |i| keys[i], |ui, look| {
                    stood.push((look.slot, look.index, look.pressed, look.hot, look.cursor, look.sensed));
                    if look.hot {
                        let at = Rect::from_min_size(pos2(look.rect.max.x - 22.0, look.rect.min.y), vec2(20.0, ROW_H));
                        let response = gate.sense(ui, at, look.verb_id(0));
                        verb = verb.or(gate.took(ui, response.as_ref()).map(|at| (look.slot, at)));
                    }
                });
                runs.push(Run { shown, stood, verb });
                if again && runs.len() == 1 {
                    ui.ctx().request_discard("a second run");
                }
            });
            assert_eq!(runs.len(), 1 + usize::from(again), "egui's runs of the pass");
            (runs, out)
        }
    }

    /// Rows over a model fit whole rows to their band, as many as the Files
    /// room's bands hold at every window a board draws, none where not one
    /// fits, and a row where a rounding is short of one. Each slot ends
    /// [`BAR_ROOM`] short of the band, the thumb's column stands at its right
    /// beside the rows on view, and the thumb in it only while the list
    /// overflows. A row's id is its slot's: a notch of the wheel under a
    /// still pointer lights the entry that came into that slot at once, which
    /// by the entry's id would wait for the pointer to move. Only a row with
    /// live points is sensed, and only it lights; the cursor's row wears the
    /// raised fill and the ring, a lit one the raised fill, and no other row
    /// is filled.
    #[test]
    fn model_rows_fit_whole_rows_and_name_each_slot_by_place() {
        let band = |top: f32, bottom: f32| Rect::from_min_max(pos2(136.0, top), pos2(512.0, bottom));
        let boards = [
            (80.0, 400.0, 16),
            (96.0, 396.0, 15),
            (80.0, 380.0, 15),
            (96.0, 376.0, 14),
            (80.0, 280.0, 10),
            (96.0, 276.0, 9),
            (80.0, 300.0, 11),
            (80.0, 720.0, 32),
            (80.0, 700.0, 31),
        ];
        for (top, bottom, rows) in boards {
            assert_eq!(ModelRows::fit(band(top, bottom), 20.0), rows, "{top} to {bottom}");
        }
        assert_eq!(ModelRows::fit(band(80.0, 399.995), 20.0), 16, "a rounding short of a row is a row");
        assert_eq!(ModelRows::fit(band(80.0, 399.0), 20.0), 15, "a point short is not");
        assert_eq!(ModelRows::fit(band(80.0, 99.0), 20.0), 0, "not one row");
        assert_eq!(ModelRows::fit(band(80.0, 60.0), 20.0), 0, "a band upside down");
        assert_eq!(ModelRows::fit(band(80.0, 400.0), 0.0), 0, "rows of no height");

        let mut model = Model::new(30);
        let boxes = Cell::new([Rect::NOTHING; 4]);
        let _ = model.rig.pass(Vec::new(), &mut |ui| {
            let gate = Gate::of(ui, &[], true);
            let rows = |visible: usize| ModelRows { id: Model::id(), band: BAND, row_h: ROW_H, first: 0, visible, len: 30, cursor: None, verbs: 0, gate: &gate };
            boxes.set([rows(8).slot(0), rows(8).slot(3), rows(8).track(), rows(3).track()]);
        });
        let [first, fourth, track, short] = boxes.get();
        assert_eq!(first, Rect::from_min_max(BAND.min, pos2(BAND.max.x - BAR_ROOM, BAND.min.y + ROW_H)), "BAR_ROOM short of the band");
        assert_eq!(fourth, first.translate(vec2(0.0, 3.0 * ROW_H)), "a row down a slot");
        assert_eq!(track, Rect::from_min_max(pos2(BAND.max.x - THUMB_W, BAND.min.y), BAND.max), "the thumb's column");
        assert_eq!(short, track.with_max_y(BAND.min.y + 3.0 * ROW_H), "beside the rows on view");
        let (runs, _) = model.pass(Vec::new(), false);
        let thumb = runs[0].shown.thumb.rect.expect("thirty entries overflow eight rows");
        assert!(track.expand(0.01).contains_rect(thumb), "{thumb:?} in {track:?}");
        let (runs, _) = Model::new(8).pass(Vec::new(), false);
        assert_eq!(runs[0].shown.thumb, Thumbed::default(), "eight fit: no thumb");

        // The pointer still on slot 2, and the wheel's notch.
        let still = on_slot(2);
        let (runs, _) = model.pass(vec![moved(still)], false);
        assert_eq!(runs[0].lit(), [(2, 2)], "the pointer's row");
        model.first = 1;
        let (runs, _) = model.pass(Vec::new(), false);
        assert_eq!(runs[0].lit(), [(2, 3)], "a notch: the next entry lit in its slot at once");
        assert!(model.rig.ctx.read_response(Model::id().with(2)).is_some(), "a row's id is its slot's");

        // Live cells over the first three rows alone.
        model.live = vec![Rect::from_min_max(BAND.min, pos2(BAND.max.x, BAND.min.y + 3.0 * ROW_H))];
        let (runs, _) = model.pass(vec![moved(on_slot(4))], false);
        let sensed: Vec<usize> = runs[0].stood.iter().filter(|s| s.5).map(|s| s.0).collect();
        assert_eq!((sensed, runs[0].stood.len()), (vec![0, 1, 2], 8), "only the rows with live points sensed, every row drawn");
        assert!(runs[0].lit().is_empty(), "the pointer on a dead row lights it not");

        let pal = Pal::now();
        model.live = vec![Rect::from_min_size(Pos2::ZERO, SCREEN)];
        model.cursor = Some(2);
        let _ = model.pass(vec![moved(on_slot(3))], false);
        let (runs, out) = model.pass(Vec::new(), false);
        let ringed: Vec<usize> = runs[0].stood.iter().filter(|s| s.4).map(|s| s.0).collect();
        assert_eq!(ringed, [1], "entry 2 in slot 1");
        let raised: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) if r.fill == pal.raised => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(raised, [slot_box(1), slot_box(3)], "the cursor's row and the lit one");
        let ring = out.shapes.iter().any(|c| matches!(&c.shape, Shape::Rect(r) if r.rect == slot_box(1) && r.stroke.color == pal.accent));
        assert!(ring, "the cursor's ring");
    }

    /// Rows over a model give a press to the entry the last pass drew in its
    /// slot. Where the view stepped between the pass that drew and the one
    /// that heard the press (a notch, a key), the press is that entry's, not
    /// the one at its index now, and so is a right press, which is no press.
    /// Where the list was replaced under it (a drill, a relist, a filter's
    /// keystroke) or shortened past it, the press is lost. With no record of
    /// the last pass it is this pass's entry's, but a right press is no
    /// row's: the rows were not on screen (a folder listing, an empty one),
    /// and it would open the sheet of a track nobody saw. A run egui makes
    /// again hears none of it. A press on a row's verb is the verb's, and the
    /// row stays lit in that pass, so the verb it went to is still drawn. By
    /// the index alone a press on a folder that a drill replaced would play
    /// the track that came to stand there.
    #[test]
    fn model_rows_give_a_press_to_what_the_last_pass_drew_there() {
        let mut model = Model::new(30);
        let at = on_slot(0);
        let _ = model.pass(Vec::new(), false);
        let _ = model.pass(vec![moved(at)], false);
        model.first = 2;
        let (runs, _) = model.pass(vec![button(at, Primary, true)], false);
        assert_eq!(runs[0].shown.pressed, Some((at, 0)), "the view stepped two: the entry the last pass drew there");
        assert_eq!((runs[0].stood[0].1, runs[0].stood[0].2), (2, Some(0)), "and the row's look says so, entry 2 in its slot now");
        let _ = model.pass(vec![button(at, Primary, false)], false);

        model.first = 3;
        let (runs, _) = model.pass(vec![button(at, Secondary, true)], false);
        assert_eq!((runs[0].shown.context, runs[0].shown.pressed), (Some((at, 2)), None), "a right press: the entry drawn there, and no press");
        let _ = model.pass(vec![button(at, Secondary, false)], false);

        model.keys = (500..530).collect();
        let (runs, _) = model.pass(vec![button(at, Primary, true)], false);
        assert_eq!((runs[0].shown.pressed, runs[0].stood[0].2), (None, None), "the list replaced: lost");
        let _ = model.pass(vec![button(at, Primary, false)], false);

        model.keys.truncate(3);
        model.first = 0;
        let (runs, _) = model.pass(vec![button(at, Primary, true)], false);
        assert_eq!((runs[0].shown.pressed, runs[0].stood[0].2), (None, None), "the list shortened past the entry: lost");
        let _ = model.pass(vec![button(at, Primary, false)], false);

        model.rig.ctx.data_mut(|d| d.remove::<Drawn>(Model::id().with("drawn")));
        let second = on_slot(1);
        let (runs, _) = model.pass(vec![moved(second), button(second, Primary, true)], false);
        assert_eq!(runs[0].shown.pressed, Some((second, 1)), "no record: this pass's entry");
        let _ = model.pass(vec![button(second, Primary, false)], false);
        model.rig.ctx.data_mut(|d| d.remove::<Drawn>(Model::id().with("drawn")));
        let (runs, _) = model.pass(vec![button(second, Secondary, true)], false);
        let pairs = (runs[0].shown.context, runs[0].shown.pressed, runs[0].stood[1].2);
        assert_eq!(pairs, (None, None, Some(1)), "no record: a right press on rows nobody saw is nobody's");
        let _ = model.pass(vec![button(second, Secondary, false)], false);

        model.keys = (100..130).collect();
        let _ = model.pass(vec![moved(at)], false);
        let (runs, _) = model.pass(vec![button(at, Primary, true)], true);
        assert_eq!((runs[0].shown.pressed, runs[1].shown.pressed), (Some((at, 0)), None), "heard once, though egui ran the pass again");
        let _ = model.pass(vec![button(at, Primary, false)], false);

        // The verb of slot 0, 2 in from its end: the pointer onto it, then
        // its press.
        let verb = pos2(slot_box(0).max.x - 12.0, at.y);
        let _ = model.pass(vec![moved(verb)], false);
        let (runs, _) = model.pass(Vec::new(), false);
        assert_eq!(runs[0].lit(), [(0, 0)], "the row lit under its verb");
        let (runs, _) = model.pass(vec![button(verb, Primary, true)], false);
        assert_eq!((runs[0].verb, runs[0].shown.pressed), (Some((0, verb)), None), "the verb's press, not its row's");
        assert_eq!(runs[0].lit(), [(0, 0)], "and its row lit in the pass that presses it");
        let _ = model.pass(vec![button(verb, Primary, false)], false);
    }

    /// [`modal_window`] as the kit drew it whole, before its window's ground
    /// came apart from its scrim.
    fn modal_window_whole(ui: &mut Ui, over: Rect, window: Rect, edge: Color32, pal: &Pal) {
        let _scrim = ui.allocate_rect(over, Sense::click_and_drag());
        ui.painter().rect_filled(over, 0.0, SCRIM);
        ui.painter().add(lifted().as_shape(window, square()));
        ui.painter().rect_filled(window, square(), pal.panel);
        ui.painter().rect_stroke(window, square(), Stroke::new(1.0, edge), StrokeKind::Inside);
    }

    /// A page's modal window, its ground now the one the chrome's windows
    /// stand on, draws shape for shape what it drew, in the strong edge and
    /// in a gate's gold; and its scrim still swallows a press off the window,
    /// which a control of the page under it takes with no window up. Without
    /// it Admin's, the MP3 tab's and the wizard's modals could move with the
    /// chrome's windows, or the page under them wake.
    #[test]
    fn the_page_dialogs_window_draws_what_it_drew() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let over = Rect::from_min_size(pos2(20.0, 10.0), vec2(360.0, 180.0));
        let window = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 100.0));
        for edge in [pal.edge_strong, pal.gold] {
            let now = rig.pass(Vec::new(), &mut |ui| modal_window(ui, over, window, edge, &pal));
            let was = rig.pass(Vec::new(), &mut |ui| modal_window_whole(ui, over, window, edge, &pal));
            assert!(!now.shapes.is_empty() && now.shapes == was.shapes, "as it was drawn: {:?} for {:?}", now.shapes, was.shapes);
        }

        let beneath = Rect::from_min_size(pos2(30.0, 20.0), vec2(40.0, 20.0));
        let at = beneath.center();
        let up = Cell::new(true);
        let woke = Cell::new(false);
        let mut run = |ui: &mut Ui| {
            let response = ui.interact(beneath, Id::new("probe-beneath"), Sense::click());
            woke.set(woke.get() || response.hovered() || pressed(&response));
            if up.get() {
                modal_window(ui, over, window, pal.edge_strong, &pal);
            }
        };
        for (shown, wakes) in [(false, true), (true, false)] {
            up.set(shown);
            woke.set(false);
            let _ = rig.pass(vec![moved(pos2(390.0, 195.0))], &mut run);
            let _ = rig.pass(vec![moved(at)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert_eq!(woke.get(), wakes, "the window up {shown}: the page's control under the scrim hovered or pressed");
        }
    }

    /// Under a modal of the host's that dims the whole window a page's modal
    /// paints its window and no scrim: the host's lies over the page and its
    /// modal alike. What takes the presses beside the window stays, so the
    /// page under it wakes for none. The host's modal gone, or up and dimming
    /// nothing, the scrim is painted as ever. Two scrims would show a room
    /// under the servers' form darker than the window round it.
    #[test]
    fn a_pages_modal_lays_no_scrim_under_one_that_dims_the_window() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let over = Rect::from_min_size(pos2(20.0, 10.0), vec2(360.0, 180.0));
        let window = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 100.0));
        let beneath = Rect::from_min_size(pos2(30.0, 20.0), vec2(40.0, 20.0));
        let at = beneath.center();
        let woke = Cell::new(false);
        let mut drawn = Vec::new();
        for above in [Above::default(), Above { window_dims: false, dialog: true }, Above { window_dims: true, dialog: true }] {
            let mut run = |ui: &mut Ui| {
                note_above(ui.ctx(), above);
                let response = ui.interact(beneath, Id::new("probe-beneath"), Sense::click());
                woke.set(woke.get() || response.hovered() || pressed(&response));
                modal_window(ui, over, window, pal.edge_strong, &pal);
            };
            let _ = rig.pass(vec![moved(pos2(390.0, 195.0))], &mut run);
            drawn.push(rig.pass(Vec::new(), &mut run).shapes);
            for events in [vec![moved(at)], vec![button(at, Primary, true)], vec![button(at, Primary, false)]] {
                let _ = rig.pass(events, &mut run);
            }
            assert!(!woke.get(), "{above:?}: the page's control beside the window hovered or pressed");
        }
        let scrim = |shape: &Shape| matches!(shape, Shape::Rect(r) if r.fill == SCRIM);
        assert!(drawn[0] == drawn[1] && drawn[0].iter().any(|c| scrim(&c.shape)), "its own scrim where nothing dims the window: {:?}", drawn[1]);
        let ground: Vec<_> = drawn[0].iter().filter(|c| !scrim(&c.shape)).cloned().collect();
        assert!(!ground.is_empty() && drawn[2] == ground, "the window alone, as it was: {:?} for {ground:?}", drawn[2]);
    }

    /// A page's open field under a dialog of the host's rests: the strong
    /// edge, under the pointer too, no caret drawn or given, none of the
    /// input method's letters and a lit field's ink the text's. Its long
    /// value stays where it was scrolled to, and as the dialog goes it is
    /// drawn as it was before, caret and all, though the caret would not
    /// have brought it there again. Without it an Admin form's field and the
    /// servers' form over it showed a caret each.
    #[test]
    fn a_pages_open_field_rests_under_a_dialog_and_is_as_it_was_after() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let id = Id::new("probe-away");
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(200.0, FIELD_H));
        let long = "/Volumes/NAS/Field Recordings 2024/a very long folder name/track.flac";
        let end = long.chars().count();
        let look = |rig: &mut Rig, above: Above, caret: usize, composition: &str| {
            let foot = Cell::new(None);
            let mut run = |ui: &mut Ui| {
                note_above(ui.ctx(), above);
                foot.set(field_box(ui, id, rect, &Input::new(long, caret).lit().focused(true, composition), &pal).caret);
            };
            // The pointer on it, known from the pass before.
            let _ = rig.pass(vec![moved(rect.center())], &mut run);
            (rig.pass(Vec::new(), &mut run).shapes, foot.get())
        };
        let edge = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().find_map(|c| match &c.shape {
                Shape::Rect(r) if r.rect == rect && r.stroke.width == 1.0 => Some(r.stroke.color),
                _ => None,
            })
        };
        let words = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) => Some((t.pos, c.clip_rect, t.galley.text().to_string(), t.galley.job.sections[0].format.color)),
                _ => None,
            })
        };
        let inked = |shapes: &[egui::epaint::ClippedShape]| shapes.iter().any(|c| matches!(&c.shape, Shape::Rect(r) if r.fill == pal.accent));

        // Scrolled to its end, then the caret back into it, still in view.
        let _ = look(&mut rig, Above::default(), end, "");
        let (before, foot) = look(&mut rig, Above::default(), end - 6, "");
        assert!(foot.is_some() && inked(&before), "with the keys: its caret");
        assert_eq!(edge(&before), Some(pal.dim), "lit by the pointer on it");
        let (at, clip, text, ink) = words(&before).expect("its words");
        assert!(at.x < rect.min.x && ink == pal.accent, "scrolled, in the accent: {at:?}");

        let away = Above { window_dims: true, dialog: true };
        let (rests, caret) = look(&mut rig, away, end - 6, "\u{304b}\u{306a}");
        assert!(caret.is_none() && !inked(&rests), "under a dialog: no caret");
        assert_eq!(edge(&rests), Some(pal.edge_strong), "at rest, the pointer on it or not");
        assert_eq!(words(&rests), Some((at, clip, text, pal.text)), "its words where they stood, no composition among them");

        assert_eq!(look(&mut rig, Above::default(), end - 6, ""), (before, foot), "the dialog gone: as it was");
    }

    /// A window laid on the chrome reports a press off it as its catcher's
    /// and one on its frame as its frame's, each once, on the press; a press
    /// on a control laid after it over the frame is the control's alone, and
    /// off the face's live cells nothing takes one. The hand shows over the
    /// catcher only where the modal closes on it, never over the frame, never
    /// off the live cells. It paints its ground and no scrim: the host's is
    /// the one. Without it a press beside the sheet would be swallowed, or
    /// one on its frame close it.
    #[test]
    fn a_windows_catcher_reports_a_press_off_it_and_its_frame_one_on_it() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
        // The window's right 40 points are the cells' (a quit gate's buttons).
        let live = [Rect::from_min_max(Pos2::ZERO, pos2(360.0, SCREEN.y))];
        let window = Window::centred(screen, 200.0, 100.0, 1.0);
        let control = Rect::from_min_size(window.inner.min, vec2(40.0, 20.0));
        let hand = Cell::new(true);
        let (laid, took) = (Cell::new(Laid::default()), Cell::new(None));
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &live, true);
            laid.set(lay(ui, &gate, Id::new("probe-window"), screen, window, hand.get(), &pal));
            took.set(gate.took(ui, gate.sense(ui, control, Id::new("probe-control")).as_ref()));
        };
        let out = rig.pass(vec![moved(pos2(395.0, 195.0))], &mut run);
        // Through a clip of its part alone, never the screen's.
        let ground = rig.pass(Vec::new(), &mut |ui| {
            ui.set_clip_rect(window.part(screen));
            window_ground(ui, window.frame, pal.edge_strong, &pal);
        });
        assert!(out.shapes == ground.shapes, "its ground and nothing else: {:?}", out.shapes);
        assert!(out.shapes.iter().all(|shape| shape.clip_rect == lifted_reach(window.frame)), "clipped to its part: {:?}", out.shapes);

        let (off, frame, on_control, dead) = (pos2(20.0, 20.0), pos2(window.frame.min.x + 4.0, window.frame.center().y), control.center(), pos2(380.0, 20.0));
        // Where the press came down, and whether the catcher, the frame or
        // the control took it.
        for (at, [scrim, guard, own], what) in [
            (off, [true, false, false], "off the window"),
            (frame, [false, true, false], "on its frame"),
            (on_control, [false, false, true], "on a control laid after it"),
            (dead, [false, false, false], "off the live cells"),
        ] {
            let _ = rig.pass(vec![moved(at)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
            let want = (scrim.then_some(at), guard.then_some(at), own.then_some(at));
            assert_eq!((laid.get().scrim, laid.get().frame, took.get()), want, "{what}");
            let _ = rig.pass(Vec::new(), &mut run);
            assert_eq!((laid.get(), took.get()), (Laid::default(), None), "{what}: held, nothing more");
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert_eq!((laid.get(), took.get()), (Laid::default(), None), "{what}: its release takes nothing");
        }

        for (closes, at, shows, what) in [
            (true, off, true, "the catcher of a modal that closes on it"),
            (false, off, false, "the catcher of one that does not"),
            (true, frame, false, "the frame"),
            (true, dead, false, "off the live cells"),
        ] {
            hand.set(closes);
            let _ = rig.pass(vec![moved(pos2(window.frame.center().x, window.frame.max.y - 4.0))], &mut run);
            let out = rig.pass(vec![moved(at)], &mut run);
            assert_eq!(hand_in(&out), shows, "the hand on {what}");
        }
    }

    /// A window centres on the screen with 16 points kept on every side and
    /// its edges on whole pixels: the track sheet's five, six and seven rows
    /// where the board and the floor put them, and wide; cut to the screen
    /// less its 16s where it would overrun; at the odd windows that fall
    /// between pixels, at 125 and 150 %, on its pixels still, inside its
    /// 16s, centred to a pixel and as big as asked or as the room allows.
    /// Held under a row it stands centred across, its top on the pixel at
    /// or under the one asked, its foot no lower than 16 above the screen's.
    /// A window off its pixel blurs its hairline; one held a pixel high
    /// stands on the row it is held under.
    #[test]
    fn a_window_centres_on_the_screen_or_holds_under_a_row_on_whole_pixels() {
        let screen = |w: f32, h: f32| Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let edges = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        for (w, h, rows, want) in [
            (800.0, 480.0, 5, edges(136.0, 96.0, 664.0, 384.0)),
            (800.0, 480.0, 6, edges(136.0, 82.0, 664.0, 398.0)),
            (800.0, 480.0, 7, edges(136.0, 68.0, 664.0, 412.0)),
            (800.0, 384.0, 5, edges(136.0, 48.0, 664.0, 336.0)),
            (800.0, 384.0, 7, edges(136.0, 20.0, 664.0, 364.0)),
            (1280.0, 800.0, 5, edges(376.0, 256.0, 904.0, 544.0)),
        ] {
            let sheet = Window::centred(screen(w, h), 528.0, 148.0 + 28.0 * rows as f32, 1.0);
            assert_eq!((sheet.frame, sheet.inner), (want, want.shrink(24.0)), "{rows} rows at {w}x{h}");
        }
        let cut = Window::centred(screen(800.0, 384.0), 900.0, 600.0, 1.0);
        assert_eq!(cut.frame, edges(16.0, 16.0, 784.0, 368.0), "cut to the screen less its 16s");

        let on_pixel = |x: f32, ppp: f32| ((x * ppp) - (x * ppp).round()).abs() < 1e-3;
        let odd = [(802.4, 389.6, 1.25), (802.4, 389.6, 1.5), (800.8, 480.8, 1.25), (1001.0 / 1.5, 577.0 / 1.5, 1.5), (800.0, 480.0, 1.5)];
        for (w, h, ppp) in odd {
            let screen = screen(w, h);
            for (ask_w, ask_h) in [(528.0, 288.0), (528.0, 344.0), (416.0, 172.0), (2000.0, 2000.0)] {
                let at = Window::centred(screen, ask_w, ask_h, ppp).frame;
                let what = format!("{ask_w}x{ask_h} on {w}x{h} at {ppp}: {at:?}");
                assert!([at.min.x, at.min.y, at.max.x, at.max.y].into_iter().all(|x| on_pixel(x, ppp)), "on its pixels: {what}");
                assert!(screen.shrink(16.0).expand(1e-3).contains_rect(at), "16 kept: {what}");
                assert!(at.width() <= ask_w + 1e-3 && at.height() <= ask_h + 1e-3, "no bigger than asked: {what}");
                let (room_w, room_h) = (ask_w.min(w - 32.0), ask_h.min(h - 32.0));
                assert!(at.width() > room_w - 2.0 / ppp && at.height() > room_h - 2.0 / ppp, "as big as it may be: {what}");
                let off = (at.center() - screen.center()).abs();
                assert!(off.x <= 1.0 / ppp + 1e-3 && off.y <= 1.0 / ppp + 1e-3, "centred to a pixel: {what}");
            }
        }

        // The lead form under Peer recs' band row (96-112, and 80-96 at the
        // floor with hints off): 4 under it, its rows' height asked.
        let held = Window::held(screen(800.0, 480.0), 116.0, 528.0, 148.0 + 4.0 * 28.0, 1.0);
        assert_eq!(held.frame, edges(136.0, 116.0, 664.0, 376.0), "four rows under the band");
        let held = Window::held(screen(800.0, 384.0), 100.0, 528.0, 148.0 + 5.0 * 28.0, 1.0);
        assert_eq!(held.frame, edges(136.0, 100.0, 664.0, 368.0), "five rows asked at the floor: its foot 16 above the screen's");
        for (w, h, ppp) in odd {
            let screen = screen(w, h);
            // A band row's foot off the pixels, as 7 rows of 14.98 points are.
            for top in [7.0 * 14.98 + 4.0, 116.0, 250.3] {
                let at = Window::held(screen, top, 528.0, 288.0, ppp).frame;
                let what = format!("held at {top} on {w}x{h} at {ppp}: {at:?}");
                assert!(on_pixel(at.min.y, ppp) && on_pixel(at.max.y, ppp) && on_pixel(at.min.x, ppp), "on its pixels: {what}");
                assert!(at.min.y >= top - 1e-3 && at.min.y < top + 1.0 / ppp, "on the pixel at or under its top: {what}");
                assert!(at.max.y <= h - 16.0 + 1e-3 && at.height() <= 288.0 + 1e-3, "its foot 16 clear: {what}");
                let centred = Window::centred(screen, 528.0, 288.0, ppp).frame;
                assert_eq!((at.min.x, at.max.x), (centred.min.x, centred.max.x), "centred across as a centred one: {what}");
            }
        }
    }

    /// A window's close is the kit's cross in a 28-point square centred 8
    /// points in from the padding's right on the head's first row: the
    /// cross dim at rest; under the pointer raised, the cross in the text
    /// colour, with the hand. It takes its press on the press, once, and after
    /// the cells' dwell its tooltip says "Close", "Close — Esc" with key
    /// hints. Off the face's live cells it is drawn at rest and takes
    /// nothing. A page Dialog's close acts on egui's click, on the release.
    #[test]
    fn a_windows_close_is_the_cross_in_a_28_point_square_and_takes_the_press() {
        let _en = crate::setup::tests::in_locale("en");
        let mut rig = Rig::new();
        let pal = Pal::now();
        let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
        let window = Window::centred(screen, 300.0, 150.0, 1.0);
        let live = RefCell::new(vec![screen]);
        let hints = Cell::new(false);
        let got = Cell::new((None, Tip::default(), Rect::NOTHING));
        let mut run = |ui: &mut Ui| {
            let live = live.borrow();
            let gate = Gate::of(ui, &live, true);
            got.set(close(ui, &gate, Id::new("probe-window"), window, hints.get(), None, &pal));
        };
        // The cross's strokes' inks, and the fills under it.
        let looks = |out: &egui::FullOutput| {
            let (mut inks, mut fills) = (Vec::new(), Vec::new());
            for c in &out.shapes {
                match &c.shape {
                    Shape::LineSegment { stroke, .. } => inks.push(stroke.color),
                    Shape::Rect(r) if r.fill != Color32::TRANSPARENT && r.stroke.is_empty() => fills.push((r.rect, r.fill)),
                    _ => {}
                }
            }
            (inks, fills)
        };
        let away = pos2(5.0, 5.0);
        let out = rig.pass(vec![moved(away)], &mut run);
        let mid = pos2(window.inner.max.x - 8.0, window.inner.min.y + 10.0);
        assert_eq!(got.get().2, Rect::from_center_size(mid, Vec2::splat(HIT)), "28 points square, 8 in on the head's first row");
        assert_eq!(looks(&out), (vec![pal.dim; 2], Vec::new()), "at rest: the cross dim, no fill");
        assert!(!hand_in(&out));

        let out = rig.pass(vec![moved(mid)], &mut run);
        assert_eq!(looks(&out), (vec![pal.text; 2], vec![(got.get().2, pal.raised)]), "under the pointer: raised, the cross in the text colour");
        assert!(hand_in(&out), "the hand");
        let _ = rig.pass(vec![button(mid, Primary, true)], &mut run);
        assert_eq!(got.get().0, Some(mid), "its press, on the press");
        let _ = rig.pass(Vec::new(), &mut run);
        assert_eq!(got.get().0, None, "held: once");
        let _ = rig.pass(vec![button(mid, Primary, false)], &mut run);
        assert_eq!(got.get().0, None, "the release takes nothing");

        for (keyed, says) in [(false, "Close"), (true, "Close \u{2014} Esc")] {
            hints.set(keyed);
            rig.time += 1.0;
            let out = rig.pass(Vec::new(), &mut run);
            let tip = got.get().1.shown.expect("its tooltip, after the dwell");
            let words = out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) if c.clip_rect == tip => Some(t.galley.text().to_string()),
                _ => None,
            });
            assert_eq!(words.as_deref(), Some(says), "key hints {keyed}");
            assert!(tip.min.y >= got.get().2.max.y, "under the close: {tip:?}");
        }

        *live.borrow_mut() = vec![Rect::from_min_max(Pos2::ZERO, pos2(window.inner.max.x - 30.0, SCREEN.y))];
        let _ = rig.pass(vec![moved(away)], &mut run);
        let out = rig.pass(vec![moved(mid)], &mut run);
        assert_eq!(looks(&out), (vec![pal.dim; 2], Vec::new()), "off the live cells: at rest");
        assert!(!hand_in(&out) && got.get().1 == Tip::default(), "no hand and no tooltip");
        let _ = rig.pass(vec![button(mid, Primary, true)], &mut run);
        assert_eq!(got.get().0, None, "and no press");
        let _ = rig.pass(vec![button(mid, Primary, false)], &mut run);
    }

    /// A window's title stands on the first row of its head in a Dialog's
    /// title's face and ink, clear of its close, and its body starts 20
    /// points under it, on a pixel; a title that wraps takes its body down
    /// a line. Without it the picker's title and its New playlist row would
    /// part from a page Dialog's by a point.
    #[test]
    fn a_windows_title_stands_on_its_first_row_and_its_body_20_under_it() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let window = Window::centred(Rect::from_min_size(Pos2::ZERO, SCREEN), 300.0, 150.0, 1.0);
        let top = Cell::new(0.0);
        let title = "Add to playlist";
        let out = rig.pass(Vec::new(), &mut |ui| top.set(window_title(ui, window, title, &pal)));
        assert_eq!(top.get(), window.inner.min.y + 40.0, "the body 20 under the title's row");
        let (drawn, font, color) = words_in(&out, title);
        assert_eq!((font, color), (strong(16.0), pal.text));
        assert!(drawn.min.x == window.inner.min.x && (drawn.center().y - (window.inner.min.y + 10.0)).abs() <= 0.5, "on the first row: {drawn:?}");

        let long = "A name long enough to wrap in the window, past the close at its right";
        let out = rig.pass(Vec::new(), &mut |ui| top.set(window_title(ui, window, long, &pal)));
        let (drawn, _, _) = words_in(&out, long);
        assert!(drawn.max.x <= window.inner.max.x - CLOSE_ROOM + 0.5, "clear of the close: {drawn:?}");
        let below = top.get();
        assert!(below > window.inner.min.y + 40.0 && (below - below.round()).abs() < 1e-3, "the body a line lower, on a pixel: {below}");
    }

    // The list row and the icon button as the kit drew them whole, before
    // the row's look came apart from its press and the remove's red from
    // the icon's ink.

    fn list_row_whole(ui: &mut Ui, id: Id, h: f32, on: bool, pal: &Pal) -> (Rect, Response) {
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if on || h <= WORDS_BAND {
            body_row(ui, rect.min.y, rect.max.y);
        } else {
            words_row(ui, rect.center().y);
        }
        let response = hand(ui.interact(rect, id, Sense::click()));
        if on {
            cursor_look(ui, rect, pal);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, square(), pal.raised);
        }
        (rect, response)
    }

    fn icon_button_whole(ui: &Ui, id: Id, at: Pos2, icon: Icon, tone: Color32, pal: &Pal) -> Response {
        let rect = Rect::from_center_size(at, Vec2::splat(HIT));
        let response = hand(ui.interact(rect, id, Sense::click()));
        let hot = response.hovered();
        if hot {
            ui.painter().rect_filled(rect, square(), pal.raised);
        }
        let ink = match (hot, icon) {
            (false, _) => tone,
            (true, Icon::Remove) => pal.danger,
            (true, _) => pal.text,
        };
        draw_icon(ui, at, icon, ink);
        response
    }

    /// A list row's look alone draws the keyboard's (the raised fill and the
    /// accent's ring) on its cursor, under the pointer or not; the raised
    /// fill under the pointer elsewhere; nothing at rest. A destructive
    /// word's ink is its own at rest and the danger red only under the
    /// pointer (ruling 5). The list row and the icon button, a remove among
    /// them, draw at rest and under the pointer shape for shape what they
    /// drew, on the same target with the same hand. Without it Remove from
    /// queue would stand red at rest, or a page's list row and the sheet's
    /// part by a shade.
    #[test]
    fn a_list_rows_look_and_danger_red_only_under_the_pointer() {
        let mut rig = Rig::new();
        let pal = &Pal::now();
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(240.0, 28.0));
        // Each rect a pass drew: its fill, and its stroke's ink or none.
        let looks = |out: &egui::FullOutput| -> Vec<(Rect, Color32, Option<Color32>)> {
            out.shapes
                .iter()
                .map(|c| match &c.shape {
                    Shape::Rect(r) => (r.rect, r.fill, (!r.stroke.is_empty()).then_some(r.stroke.color)),
                    other => panic!("a row's look is rects: {other:?}"),
                })
                .collect()
        };
        let (raised, ring) = ((rect, pal.raised, None), (rect, Color32::TRANSPARENT, Some(pal.accent)));
        for (on, hot, want, what) in [
            (false, false, vec![], "at rest"),
            (false, true, vec![raised], "under the pointer"),
            (true, false, vec![raised, ring], "the cursor"),
            (true, true, vec![raised, ring], "the cursor under the pointer"),
        ] {
            let out = rig.pass(Vec::new(), &mut |ui| list_row_look(ui, rect, on, hot, pal));
            assert_eq!(looks(&out), want, "{what}");
        }
        for rest in [pal.text, pal.dim] {
            assert_eq!((danger_ink(rest, false, pal), danger_ink(rest, true, pal)), (rest, pal.danger), "its own at rest, red under the pointer");
        }

        let id = Id::new("probe-look");
        let at = pos2(200.0, 120.0);
        type Drawn<'a> = Box<dyn Fn(&mut Ui) -> Response + 'a>;
        let mut cases: Vec<(String, Pos2, Drawn, Drawn)> = Vec::new();
        for on in [false, true] {
            cases.push((
                format!("a list row, the cursor {on}"),
                pos2(40.0, 14.0),
                Box::new(move |ui: &mut Ui| list_row(ui, id, HUNG_ROW_H, on, pal).1),
                Box::new(move |ui: &mut Ui| list_row_whole(ui, id, HUNG_ROW_H, on, pal).1),
            ));
        }
        for icon in [Icon::Remove, Icon::Close] {
            cases.push((
                format!("{icon:?}'s icon button"),
                at,
                Box::new(move |ui: &mut Ui| icon_button(ui, id, at, icon, pal.dim, pal)),
                Box::new(move |ui: &mut Ui| icon_button_whole(ui, id, at, icon, pal.dim, pal)),
            ));
        }
        for (what, over, button, whole) in &cases {
            for hot in [false, true] {
                let pointer = if hot { *over } else { pos2(390.0, 190.0) };
                let target = Cell::new(Rect::NOTHING);
                // Once first, so the pass after it finds the pointer on it.
                let _ = rig.pass(vec![moved(pointer)], &mut |ui| target.set(button(ui).rect));
                let now = rig.pass(Vec::new(), &mut |ui| target.set(button(ui).rect));
                let on = target.get();
                let was = rig.pass(Vec::new(), &mut |ui| target.set(whole(ui).rect));
                assert!(now.shapes == was.shapes, "{what}, hot {hot}: as it was drawn: {:?} for {:?}", now.shapes, was.shapes);
                assert_eq!((on, hand_in(&now), hand_in(&was)), (target.get(), hot, hot), "{what}, hot {hot}: its target and its hand");
            }
        }
    }

    /// The words of the tooltip standing in `tip`: what is painted clipped to
    /// its box.
    fn tip_in(out: &egui::FullOutput, tip: &Tip) -> Option<String> {
        let tip = tip.shown?;
        out.shapes.iter().find_map(|c| match &c.shape {
            Shape::Text(t) if c.clip_rect == tip => Some(t.galley.text().to_string()),
            _ => None,
        })
    }

    /// The rects a pass filled in `color`, in order.
    fn filled(out: &egui::FullOutput, color: Color32) -> Vec<(Rect, CornerRadius)> {
        let in_color = |c: &egui::epaint::ClippedShape| match &c.shape {
            Shape::Rect(r) if r.fill == color => Some((r.rect, r.corner_radius)),
            _ => None,
        };
        out.shapes.iter().filter_map(in_color).collect()
    }

    /// A letter strip's 27 targets stand side by side from its left, as tall
    /// as it, each a 27th of it: 13.6 points in the 376-point room the queue
    /// leaves, 20 and no more in a wide one, 12 at the least. A letter some
    /// row starts with is in the text colour, any other dim, each about its
    /// target's middle. Under the pointer one is raised, in the text
    /// colour's semibold, with the hand, the others as they were. A press on
    /// a dim letter lands on the nearest one present, the one before it
    /// first, and after the dwell its tooltip names that one, with no key.
    /// With no row at all, and off the live cells, a letter stands at rest
    /// and takes nothing. Told by the letter alone, a press on Q would go
    /// nowhere, and its tooltip would say otherwise.
    #[test]
    fn a_letter_strip_spans_its_line_and_a_dim_letter_lands_on_the_nearest_present() {
        let _en = crate::setup::tests::in_locale("en");
        let mut rig = Rig::new();
        let pal = Pal::now();
        let of = |letter: &str| crate::kit::letter_bucket(letter);
        // The Artists board's: no artist under Q, X or Y.
        let mut some = [true; STRIP_BUCKETS];
        for letter in ["Q", "X", "Y"] {
            some[of(letter)] = false;
        }
        let all = Rect::from_min_size(Pos2::ZERO, vec2(2000.0, SCREEN.y));
        let (present, room, live) = (Cell::new(some), Cell::new(376.0), Cell::new(all));
        let got = RefCell::new(TargetsShown::default());
        // The room's line from 8 in, short of its right by 8, as a room lays
        // the strip.
        let mut run = |ui: &mut Ui| {
            let live = [live.get()];
            let gate = Gate::of(ui, &live, true);
            let strip = Rect::from_min_size(pos2(8.0, 40.0), vec2(room.get() - 8.0, 20.0));
            got.replace(letters(ui, &gate, Id::new("probe-letters"), strip, &present.get(), None, &pal));
        };
        let away = pos2(390.0, 190.0);
        for (w, pitch) in [(1000.0, 20.0), (540.0, 532.0 / 27.0), (200.0, 12.0), (376.0, 368.0 / 27.0)] {
            room.set(w);
            let _ = rig.pass(vec![moved(away)], &mut run);
            let targets = got.borrow().targets.clone();
            assert_eq!(targets.len(), STRIP_BUCKETS, "{w} wide: every letter is a target");
            for (k, (rect, _)) in targets.iter().enumerate() {
                let want = Rect::from_min_size(pos2(8.0 + k as f32 * pitch, 40.0), vec2(pitch, 20.0));
                assert!((rect.min - want.min).length() < 1e-2 && (rect.max - want.max).length() < 1e-2, "{w} wide, {k}: {rect:?} for {want:?}");
            }
        }

        // At rest in the queue's room.
        let rest = rig.pass(Vec::new(), &mut run);
        let boxes: Vec<Rect> = got.borrow().targets.iter().map(|(rect, _)| *rect).collect();
        let glyph = |bucket: usize| crate::kit::bucket_glyph(bucket).to_string();
        for bucket in 0..STRIP_BUCKETS {
            let (drawn, font, ink) = words_in(&rest, &glyph(bucket));
            assert_eq!((font, ink), (body(12.5), if some[bucket] { pal.text } else { pal.dim }), "{}", glyph(bucket));
            assert!((drawn.center().x - boxes[bucket].center().x).abs() < 0.6, "{} about its middle: {drawn:?}", glyph(bucket));
        }
        assert!(filled(&rest, pal.raised).is_empty() && !hand_in(&rest), "nothing raised, no hand");

        // Under the pointer, then after the dwell.
        let (q, lands) = (of("Q"), of("P"));
        let on_q = boxes[q].center();
        let out = rig.pass(vec![moved(on_q)], &mut run);
        assert_eq!(filled(&out, pal.raised), [(boxes[q], CornerRadius::same(3))], "its target raised, alone");
        let (_, font, ink) = words_in(&out, "Q");
        assert_eq!((font, ink, hand_in(&out)), (strong(12.5), pal.text, true), "the text colour's semibold, with the hand");
        for bucket in (0..STRIP_BUCKETS).filter(|bucket| *bucket != q) {
            assert_eq!(words_in(&out, &glyph(bucket)), words_in(&rest, &glyph(bucket)), "{} as it was", glyph(bucket));
        }
        assert_eq!(got.borrow().tip.shown, None, "no tooltip before the dwell");
        rig.time += crate::kit::TIP_DELAY.as_secs_f64();
        let out = rig.pass(Vec::new(), &mut run);
        assert_eq!(tip_in(&out, &got.borrow().tip).as_deref(), Some("Jump to P"), "where a press on Q lands, and no key");
        assert_eq!(got.borrow().targets[q], (boxes[q], lands), "as the dumps are told");

        // A press lands on the nearest present, the one before it first.
        for (letter, lands) in [("Q", "P"), ("X", "W"), ("Y", "Z"), ("A", "A"), ("#", "#")] {
            let at = boxes[of(letter)].center();
            let _ = rig.pass(vec![moved(at)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
            assert_eq!(got.borrow().pressed, Some((at, of(lands))), "a press on {letter}");
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert_eq!(got.borrow().pressed, None, "{letter}: once, on the press");
        }

        // Off the live cells, and with no row at all.
        let half = Rect::from_min_max(Pos2::ZERO, pos2(boxes[q].min.x, SCREEN.y));
        for (cells, rows, left, what) in [(half, some, q, "off the live cells"), (all, [false; STRIP_BUCKETS], 0, "with no row")] {
            live.set(cells);
            present.set(rows);
            let _ = rig.pass(vec![moved(on_q)], &mut run);
            rig.time += 1.0;
            let out = rig.pass(vec![button(on_q, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(on_q, Primary, false)], &mut run);
            let shown = got.borrow().clone();
            assert_eq!((shown.pressed, shown.targets.len(), shown.tip), (None, left, Tip::default()), "{what}: no press and no tooltip");
            let (_, font, ink) = words_in(&out, "Q");
            assert_eq!((font, ink, hand_in(&out)), (body(12.5), pal.dim, false), "{what}: at rest");
            assert!(filled(&out, pal.raised).is_empty(), "{what}: nothing raised");
        }
    }

    /// The low switch stands 24 points tall, ending where it is asked to: its
    /// words in the body face, the room asked for either side of each, a
    /// point-wide rule between two, and two points round them all, the
    /// outer one its edge; as wide as [`LowSwitch::width`] says, at either
    /// room. The one chosen is raised over an accent rule at its foot, its
    /// word in the accent, under the pointer too; the others are dim, and
    /// raised with the word in the text colour there. Nothing moves as they
    /// light: every word keeps its face. The hand and the tooltip are on all
    /// of them, and so is the press, the chosen one's as the cells' is. Off
    /// the live cells it stands at rest and takes nothing. With the lit word
    /// in the semibold, as a text button's is, the line beside it would
    /// shift under the pointer.
    #[test]
    fn a_low_switch_marks_its_choice_and_moves_nothing_under_the_pointer() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let labels = ["Tags", "Generated", "Both"].map(String::from);
        let (end, pad, dead) = (pos2(380.0, 60.0), Cell::new(10.0), Cell::new(false));
        let all = [Rect::from_min_size(Pos2::ZERO, SCREEN)];
        // What it said of its width, and its words'.
        let measured = Cell::new((0.0, 0.0));
        let got = RefCell::new(TargetsShown::default());
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, if dead.get() { &[] } else { &all }, true);
            let switch = LowSwitch { labels: &labels, chosen: 0, pad: pad.get(), tip: "Genre source" };
            measured.set((switch.width(ui), labels.iter().map(|label| width_of(ui, label, body(12.5))).sum()));
            got.replace(switch.show(ui, &gate, Id::new("probe-switch"), end, None, &pal));
        };
        let away = pos2(20.0, 190.0);
        for room in [6.0, 10.0] {
            pad.set(room);
            let rest = rig.pass(vec![moved(away)], &mut run);
            let (w, words) = measured.get();
            assert!((w - (words + 6.0 * room + 2.0 + 4.0)).abs() < 0.01, "{room}: the words, six rooms, two rules, two points at each end: {w}");
            let outer = Rect::from_min_max(pos2(end.x - w, 48.0), pos2(end.x, 72.0));
            assert_eq!(filled(&rest, pal.panel), [(outer, CornerRadius::same(3))], "{room}: its ground, 24 tall");
            let edges = rest.shapes.iter().filter_map(|c| match &c.shape {
                Shape::Rect(r) if !r.stroke.is_empty() => Some((r.rect, r.stroke)),
                _ => None,
            });
            assert_eq!(edges.collect::<Vec<_>>(), [(outer, Stroke::new(1.0, pal.edge_strong))], "{room}: the strong edge round it");
            let shown = got.borrow().clone();
            let boxes: Vec<Rect> = shown.targets.iter().map(|(rect, _)| *rect).collect();
            assert_eq!(shown.targets.iter().map(|(_, place)| *place).collect::<Vec<_>>(), [0, 1, 2], "{room}: a press on each is its own");
            assert!(boxes.iter().all(|rect| rect.y_range() == Rangef::new(50.0, 70.0)), "{room}: 20 tall: {boxes:?}");
            assert!((boxes[0].min.x - outer.min.x - 2.0).abs() < 0.01 && (boxes[2].max.x - outer.max.x + 2.0).abs() < 0.01, "{room}: 2 in: {boxes:?}");
            let rules: Vec<Rect> = filled(&rest, pal.edge_strong).into_iter().map(|(rect, _)| rect).collect();
            let between = |k: usize| Rect::from_x_y_ranges(boxes[k].max.x..=boxes[k + 1].min.x, boxes[k].y_range());
            assert!(same_box(rules[0], between(0)) && same_box(rules[1], between(1)) && rules.len() == 2, "{room}: a rule between two: {rules:?}");
            assert!(rules.iter().all(|rule| (rule.width() - 1.0).abs() < 0.01), "{room}: a point wide: {rules:?}");

            // Its marks, at rest and with the pointer on each.
            let looks = |out: &egui::FullOutput| labels.each_ref().map(|label| words_in(out, label));
            let at_rest = looks(&rest);
            for (place, (drawn, font, ink)) in at_rest.iter().enumerate() {
                assert_eq!((font, *ink), (&body(12.5), if place == 0 { pal.accent } else { pal.dim }), "{room}, {place}");
                assert!((drawn.center().x - boxes[place].center().x).abs() < 0.6, "{room}, {place}: about its middle: {drawn:?}");
            }
            assert_eq!(filled(&rest, pal.raised), [(boxes[0], CornerRadius::same(2))], "{room}: the chosen one raised");
            let foot = boxes[0].with_min_y(68.0);
            assert_eq!(filled(&rest, pal.accent), [(foot, CornerRadius::ZERO)], "{room}: over an accent rule at its foot");
            assert!(!hand_in(&rest), "{room}: no hand");
            for (place, rect) in boxes.iter().enumerate() {
                let at = rect.center();
                let out = rig.pass(vec![moved(at)], &mut run);
                assert!(hand_in(&out), "{room}, {place}: the hand");
                if place == 0 {
                    assert!(out.shapes == rest.shapes, "{room}: the chosen one keeps its look under the pointer");
                } else {
                    let raised: Vec<Rect> = filled(&out, pal.raised).into_iter().map(|(rect, _)| rect).collect();
                    assert_eq!(raised, [boxes[0], *rect], "{room}, {place}: raised under the pointer");
                    let mut want = at_rest.clone();
                    want[place].2 = pal.text;
                    assert_eq!(looks(&out), want, "{room}, {place}: its word in the text colour, and nothing moved");
                }
                rig.time += crate::kit::TIP_DELAY.as_secs_f64();
                let out = rig.pass(Vec::new(), &mut run);
                assert_eq!(tip_in(&out, &got.borrow().tip).as_deref(), Some("Genre source"), "{room}, {place}: its tooltip");
                let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
                assert_eq!(got.borrow().pressed, Some((at, place)), "{room}, {place}: its press");
                let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
                assert_eq!(got.borrow().pressed, None, "{room}, {place}: once");
            }

            // Off the live cells.
            let _ = rig.pass(vec![moved(away)], &mut run);
            dead.set(true);
            let at = boxes[1].center();
            let _ = rig.pass(vec![moved(at)], &mut run);
            let out = rig.pass(vec![button(at, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert!(out.shapes == rest.shapes && !hand_in(&out), "{room}: off the live cells, at rest");
            assert_eq!(*got.borrow(), TargetsShown::default(), "{room}: and it takes nothing");
            dead.set(false);
        }
    }

    /// Every text a pass drew: its words, its box, its face, its ink, and the
    /// width it was cut at where it was cut.
    fn lines(out: &egui::FullOutput) -> Vec<(String, Rect, FontId, Color32, Option<f32>)> {
        let line = |c: &egui::epaint::ClippedShape| match &c.shape {
            Shape::Text(t) => {
                let (job, rect) = (&t.galley.job, Rect::from_min_size(t.pos, t.galley.size()));
                let format = &job.sections[0].format;
                Some((t.galley.text().to_string(), rect, format.font_id.clone(), format.color, t.galley.elided.then_some(job.wrap.max_width)))
            }
            _ => None,
        };
        out.shapes.iter().filter_map(line).collect()
    }

    /// A row of chips stands 20 points tall from where it is asked to, 6 apart,
    /// each a lamp 7 in on the middle of the words' small letters, its words 6
    /// after that in the body face, and 7 after them. On, the two are in the
    /// ok green; off, unlit and dim. The keyboard's hand puts its raised fill
    /// and its ring round a chip and changes nothing else of it but the unlit
    /// lamp, which is a shade that shows on that fill. Under the pointer, with
    /// the hand, an off chip's words are in the text colour and an on one's
    /// stay green, the ring stays, no other fill comes and nothing moves; and
    /// there is no tooltip. A press on a chip is told once, whatever its
    /// state, and none off the live cells. Guards a hand that hides whether
    /// its class is on, and a press on a lit chip that shows nothing.
    #[test]
    fn a_row_of_toggle_chips_shows_each_ones_state_under_the_hand_and_the_pointer_too() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let labels = ["Artists", "Albums", "Files", "Lyrics"].map(String::from);
        let on = [true, true, false, false];
        let all = [Rect::from_min_size(Pos2::ZERO, SCREEN)];
        let (held, dead) = (Cell::new(None), Cell::new(false));
        let got = RefCell::new(TargetsShown::default());
        let measured = RefCell::new((Vec::new(), 0.0, 0.0));
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, if dead.get() { &[] } else { &all }, true);
            let font = body(12.5);
            let mid = caps_mid(ui, Rangef::new(50.0, 70.0), &font);
            measured.replace((labels.iter().map(|label| width_of(ui, label, font.clone())).collect(), led_mid(ui, mid, &font, false), mid));
            let chips = ToggleChips { labels: &labels, on: &on, held: held.get(), room: 2000.0 };
            got.replace(chips.show(ui, &gate, Id::new("probe-chips"), pos2(8.0, 60.0), &pal));
        };
        let away = pos2(390.0, 190.0);
        let ring = |out: &egui::FullOutput| {
            let edge = |c: &egui::epaint::ClippedShape| match &c.shape {
                Shape::Rect(r) if !r.stroke.is_empty() => Some((r.rect, r.stroke)),
                _ => None,
            };
            out.shapes.iter().filter_map(edge).collect::<Vec<_>>()
        };
        for hand in [None, Some(0), Some(3)] {
            held.set(hand);
            let rest = rig.pass(vec![moved(away)], &mut run);
            let (words, lamp_mid, mid) = measured.borrow().clone();
            let shown = got.borrow().clone();
            assert_eq!(shown.targets.iter().map(|(_, place)| *place).collect::<Vec<_>>(), [0, 1, 2, 3], "a press on each is its own");
            let boxes: Vec<Rect> = shown.targets.iter().map(|(rect, _)| *rect).collect();
            let lamps: Vec<(Rect, Color32)> = [pal.ok, pal.unlit, pal.edge_strong]
                .into_iter()
                .flat_map(|ink| filled(&rest, ink).into_iter().map(move |(rect, corners)| (rect, corners, ink)))
                .map(|(rect, corners, ink)| {
                    assert_eq!((rect.size(), corners), (vec2(6.0, 6.0), CornerRadius::same(1)), "the desk's lamp");
                    (rect, ink)
                })
                .collect();
            let at_rest = lines(&rest);
            let mut x = 8.0;
            for place in 0..4 {
                let what = format!("the hand on {hand:?}, chip {place}");
                let want = Rect::from_min_size(pos2(x, 50.0), vec2(7.0 + 6.0 + 6.0 + words[place] + 7.0, 20.0));
                assert!(same_box(boxes[place], want), "{what}: {:?} for {want:?}", boxes[place]);
                let lamp = Rect::from_center_size(pos2(x + 10.0, lamp_mid), vec2(6.0, 6.0));
                let lit = if on[place] {
                    pal.ok
                } else if hand == Some(place) {
                    pal.edge_strong
                } else {
                    pal.unlit
                };
                assert!(lamps.iter().any(|(rect, ink)| same_box(*rect, lamp) && *ink == lit), "{what}: its lamp: {lamps:?}");
                let (says, rect, font, ink, cut) = &at_rest[place];
                assert_eq!((says, font, *ink, cut), (&labels[place], &body(12.5), if on[place] { pal.ok } else { pal.dim }, &None), "{what}");
                assert!((rect.min.x - x - 19.0).abs() < 0.01 && (rect.center().y - mid).abs() < 0.6, "{what}: its words 6 after the lamp: {rect:?}");
                x = want.max.x + 6.0;
            }
            let hands: Vec<Rect> = hand.map(|place| boxes[place]).into_iter().collect();
            assert_eq!((lamps.len(), hand_in(&rest)), (4, false), "a lamp each, and no hand");
            assert_eq!(filled(&rest, pal.raised), hands.iter().map(|rect| (*rect, CornerRadius::same(3))).collect::<Vec<_>>(), "the hand's fill alone");
            let rings: Vec<(Rect, Stroke)> = hands.iter().map(|rect| (*rect, Stroke::new(1.0, pal.accent))).collect();
            assert_eq!(ring(&rest), rings, "and its ring");

            for place in 0..4 {
                let what = format!("the hand on {hand:?}, the pointer on chip {place}");
                let at = boxes[place].center();
                let out = rig.pass(vec![moved(at)], &mut run);
                let mut want = at_rest.clone();
                want[place].3 = if on[place] { pal.ok } else { pal.text };
                assert_eq!(lines(&out), want, "{what}: its words' ink, and nothing moved");
                let fills = |out: &egui::FullOutput| [pal.ok, pal.unlit, pal.edge_strong, pal.raised].map(|ink| filled(out, ink));
                assert_eq!((fills(&out), ring(&out), hand_in(&out)), (fills(&rest), ring(&rest), true), "{what}: the lamps, the fill and the ring as they were");
                rig.time += crate::kit::TIP_DELAY.as_secs_f64();
                let out = rig.pass(Vec::new(), &mut run);
                assert_eq!((got.borrow().tip, lines(&out).len()), (Tip::default(), 4), "{what}: no tooltip");
                let _ = rig.pass(vec![button(at, Primary, true)], &mut run);
                assert_eq!(got.borrow().pressed, Some((at, place)), "{what}: its press");
                let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
                assert_eq!(got.borrow().pressed, None, "{what}: once");
            }
            // The gap between two chips is neither's.
            let gap = pos2(boxes[0].max.x + 3.0, 60.0);
            let _ = rig.pass(vec![moved(gap)], &mut run);
            let out = rig.pass(vec![button(gap, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(gap, Primary, false)], &mut run);
            assert!(got.borrow().pressed.is_none() && out.shapes == rest.shapes, "a press between two chips");

            let _ = rig.pass(vec![moved(away)], &mut run);
            dead.set(true);
            let at = boxes[2].center();
            let _ = rig.pass(vec![moved(at)], &mut run);
            let out = rig.pass(vec![button(at, Primary, true)], &mut run);
            let _ = rig.pass(vec![button(at, Primary, false)], &mut run);
            assert!(out.shapes == rest.shapes && !hand_in(&out), "off the live cells, at rest");
            assert_eq!(*got.borrow(), TargetsShown::default(), "and it takes nothing");
            dead.set(false);
        }
    }

    /// As its room narrows a row of chips stands closer together first, 4
    /// points where there were 7 and 6; then its words are smaller, half a
    /// point at a time, down to 11; and only then are they cut, all of them,
    /// sharing what the lamps and the air leave in proportion to their
    /// widths. It is as roomy as it can be in every one of those rooms, ends
    /// inside it, and is one line of as many lamps whatever it gives up.
    /// Guards a row in Russian or Japanese that runs into the queue, and one
    /// long word cut to nothing beside short ones left whole.
    #[test]
    fn a_row_of_toggle_chips_closes_up_then_shrinks_and_only_then_cuts_its_words() {
        let mut rig = Rig::new();
        let pal = Pal::now();
        let labels = ["Artists", "Albums", "Filenames", "Songs"].map(String::from);
        let all = [Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 200.0))];
        let room = Cell::new(2000.0);
        let got = RefCell::new(TargetsShown::default());
        let widths = RefCell::new(Vec::new());
        // The sizes the words may have, and their widths in each.
        let sizes = [12.5, 12.0, 11.5, 11.0];
        let mut run = |ui: &mut Ui| {
            let gate = Gate::of(ui, &all, true);
            widths.replace(sizes.map(|size| labels.iter().map(|label| width_of(ui, label, body(size))).collect::<Vec<f32>>()).to_vec());
            let chips = ToggleChips { labels: &labels, on: &[true, false, true, false], held: None, room: room.get() };
            got.replace(chips.show(ui, &gate, Id::new("probe-chips"), pos2(8.0, 60.0), &pal));
        };
        let _ = rig.pass(Vec::new(), &mut run);
        let at_size = widths.borrow().clone();
        let words = |k: usize| at_size[k].iter().sum::<f32>();
        // Each step: how wide the row stands in it, its size, its air.
        let airy = words(0) + 4.0 * 26.0 + 3.0 * 6.0;
        let close = |k: usize| words(k) + 4.0 * 18.0 + 3.0 * 4.0;
        let steps = [(airy, 0, 7.0, 6.0), (close(0), 0, 4.0, 4.0), (close(1), 1, 4.0, 4.0), (close(2), 2, 4.0, 4.0), (close(3), 3, 4.0, 4.0)];
        assert!(steps.windows(2).all(|pair| pair[0].0 > pair[1].0 + 1.0), "each step is the narrower: {steps:?}");
        for (k, (wide, size, pad, gap)) in steps.into_iter().enumerate() {
            // The most room and the least it stands in as it does here.
            let most = if k == 0 { 2000.0 } else { steps[k - 1].0 - 0.1 };
            for given in [most, wide + 0.01] {
                room.set(given);
                let out = rig.pass(Vec::new(), &mut run);
                let (drawn, boxes) = (lines(&out), got.borrow().targets.clone());
                let mut x = 8.0;
                for (place, (says, rect, font, _, cut)) in drawn.iter().enumerate() {
                    let what = format!("step {k} in {given}: {says}");
                    assert_eq!((font, cut), (&body(sizes[size]), &None), "{what}: whole");
                    let want = Rect::from_min_size(pos2(x, 50.0), vec2(pad + 6.0 + gap + at_size[size][place] + pad, 20.0));
                    assert!(same_box(boxes[place].0, want) && (rect.min.x - x - pad - 6.0 - gap).abs() < 0.01, "{what}: {boxes:?}");
                    x = want.max.x + gap;
                }
                assert!((x - gap - 8.0 - wide).abs() < 0.01 && wide <= given, "step {k} in {given}: {x}");
            }
        }

        // Too narrow for any: cut, as far as a few letters each.
        for given in [close(3) - 0.1, close(3) - 12.0, close(3) - 0.3 * words(3)] {
            room.set(given);
            let out = rig.pass(Vec::new(), &mut run);
            let (drawn, boxes) = (lines(&out), got.borrow().targets.clone());
            let left = given - 4.0 * 18.0 - 3.0 * 4.0;
            for (place, (says, rect, font, _, cut)) in drawn.iter().enumerate() {
                let what = format!("cut in {given}: {says}");
                let share = (at_size[3][place] / words(3) * left).floor();
                let chip = boxes[place].0;
                assert_eq!((says, font), (&labels[place], &body(11.0)), "{what}");
                // egui leaves a word whole that is under a point too wide.
                assert!(cut.map_or(at_size[3][place] < share + 1.0, |at| at == share), "{what}: at its share, {share}: {cut:?}");
                assert!((chip.width() - 18.0 - share).abs() < 0.01 && (rect.min.x - chip.min.x - 14.0).abs() < 0.01, "{what}: the lamp and the air as they were: {chip:?}");
                assert!(rect.max.x < chip.max.x - 3.0, "{what}: inside its chip: {rect:?} {chip:?}");
            }
            let lamps = filled(&out, pal.ok).len() + filled(&out, pal.unlit).len();
            assert_eq!((lamps, drawn.len()), (4, 4), "in {given}: every chip and its lamp");
            assert!(boxes.windows(2).all(|pair| (pair[1].0.min.x - pair[0].0.max.x - 4.0).abs() < 0.01), "in {given}: 4 apart: {boxes:?}");
            assert!(boxes[3].0.max.x - 8.0 <= given + 0.01, "in {given}: the row ends in it: {boxes:?}");
        }
    }

    /// Search's five classes stand whole on one line in the 368 points the
    /// open queue leaves the room at the opening size, in every language and
    /// every scale, in this system's UI face and in Noto Sans, whatever size
    /// that sets them at. Guards a class cut in the window most people open,
    /// in a language whose words for the five are longer than English's.
    #[test]
    fn searchs_classes_stand_whole_on_one_line_in_every_language() {
        let langs = ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];
        let Some(lang) = crate::setup::tests::in_own_process(&langs) else { return };
        let pal = Pal::now();
        use rust_i18n::t;
        let labels = [t!("gui.class.artists"), t!("gui.class.albums"), t!("gui.class.titles"), t!("gui.class.files"), t!("gui.class.lyrics")].map(String::from);
        let all = [Rect::from_min_size(Pos2::ZERO, SCREEN)];
        for (face, fonts) in crate::gui::browse::egui_view::tests::faces() {
            for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
                let what = format!("{lang} in {face} at {scale}");
                let mut rig = Rig::new();
                if let Some(fonts) = &fonts {
                    rig.ctx.set_fonts(fonts.clone());
                }
                rig.ctx.set_zoom_factor(scale);
                let mut shown = TargetsShown::default();
                let mut run = |ui: &mut Ui| {
                    let gate = Gate::of(ui, &all, true);
                    let chips = ToggleChips { labels: &labels, on: &[true; 5], held: None, room: 368.0 };
                    shown = chips.show(ui, &gate, Id::new("probe-chips"), pos2(8.0, 60.0), &pal);
                };
                let _ = rig.pass(Vec::new(), &mut run);
                let out = rig.pass(Vec::new(), &mut run);
                assert_eq!(out.pixels_per_point, scale, "{what}");
                let drawn = lines(&out);
                assert_eq!(drawn.iter().map(|line| line.0.clone()).collect::<Vec<_>>(), labels, "{what}");
                for ((says, rect, _, _, cut), (chip, _)) in drawn.iter().zip(&shown.targets) {
                    assert!(cut.is_none() && chip.y_range() == Rangef::new(50.0, 70.0), "{what}: {says} whole, on the line");
                    assert!(rect.max.x <= chip.max.x - 4.0 + 0.01, "{what}: {says} inside its chip: {rect:?} {chip:?}");
                }
                assert!(shown.targets.windows(2).all(|pair| pair[1].0.min.x - pair[0].0.max.x >= 4.0 - 0.01), "{what}: apart: {:?}", shown.targets);
                assert!(shown.targets[4].0.max.x <= 376.0, "{what}: in its 368 points: {:?}", shown.targets);
            }
        }
    }
}

/// What a pass says in the gold, for the tests of a page's warnings.
#[cfg(test)]
pub(crate) mod said {
    use super::*;

    /// Each text of `out` in the gold. A warning's mark set beside its words
    /// ([`Para::warned`], [`verdict`]) is put back before them, so a warning
    /// reads "! words" however it was drawn, as it does in the cells; a mark
    /// with no words beside it is a fault.
    pub(crate) fn gold(out: &egui::FullOutput) -> Vec<String> {
        let gold = Pal::now().gold;
        let (mut marks, mut words) = (Vec::new(), Vec::new());
        for clipped in &out.shapes {
            let Shape::Text(text) = &clipped.shape else { continue };
            let ink = text.galley.job.sections.first().map_or(text.fallback_color, |s| s.format.color);
            if ink != gold {
                continue;
            }
            if text.galley.text() == WARN.trim_end() {
                marks.push(text.pos);
            } else {
                words.push((text.pos, text.galley.text().to_string()));
            }
        }
        for mark in marks {
            let beside = words.iter_mut().find(|(at, _)| (at.y - mark.y).abs() < 6.0 && at.x > mark.x && at.x - mark.x < 24.0);
            let (_, said) = beside.unwrap_or_else(|| panic!("a mark with no words at {mark:?}"));
            said.insert_str(0, WARN);
        }
        words.into_iter().map(|(_, said)| said).collect()
    }
}

/// What a pass paints, pixel by pixel, as the window's GPU fills it: for a
/// test of what is seen, where the shapes alone do not tell. A stroke's soft
/// edge and a small dot's come of egui's tessellator, past the box its points
/// span.
#[cfg(test)]
pub(crate) mod raster {
    use egui::epaint::{Mesh, Primitive, Vertex};

    use super::*;

    /// A window's pixels, from its top left, each its red, green and blue
    /// from nothing to 1.
    pub(crate) struct Picture {
        pub(crate) wide: usize,
        pub(crate) high: usize,
        pub(crate) pixels: Vec<[f32; 3]>,
    }

    impl Picture {
        pub(crate) fn at(&self, x: usize, y: usize) -> [f32; 3] {
            self.pixels[y * self.wide + x]
        }
    }

    /// The pass `out` of `ctx`, over a window `size` points large and filled
    /// with `ground`. Every pixel is taken at its middle, a triangle's edge
    /// is one triangle's alone, and what is painted goes over what is there
    /// in egui's own colours, as its shader mixes them. A cover is left out:
    /// only the fonts' texture is read.
    pub(crate) fn picture(ctx: &egui::Context, out: egui::FullOutput, size: Vec2, ground: Color32) -> Picture {
        let ppp = out.pixels_per_point;
        let (wide, high) = ((size.x * ppp).round() as usize, (size.y * ppp).round() as usize);
        let part = |c: u8| f32::from(c) / 255.0;
        let mut picture = Picture { wide, high, pixels: vec![[part(ground.r()), part(ground.g()), part(ground.b())]; wide * high] };
        let atlas = ctx.fonts(|fonts| fonts.image());
        for job in ctx.tessellate(out.shapes, ppp) {
            let Primitive::Mesh(mesh) = &job.primitive else { continue };
            if mesh.texture_id == egui::TextureId::default() {
                fill(&mut picture, mesh, job.clip_rect, ppp, &atlas);
            }
        }
        picture
    }

    /// `mesh` over `picture`, inside `clip`.
    fn fill(picture: &mut Picture, mesh: &Mesh, clip: Rect, ppp: f32, atlas: &egui::ColorImage) {
        let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        // On the edge from `a` to `b`: the triangle's own where the edge is
        // its top or runs down its left.
        let owns = |a: [f64; 2], b: [f64; 2]| (a[1] == b[1] && b[0] > a[0]) || b[1] < a[1];
        for corners in mesh.indices.as_chunks::<3>().0 {
            let mut v: [&Vertex; 3] = corners.map(|k| &mesh.vertices[k as usize]);
            let at = |v: &Vertex| [f64::from(v.pos.x * ppp), f64::from(v.pos.y * ppp)];
            let mut area = side(at(v[0]), at(v[1]), at(v[2]));
            if area < 0.0 {
                v.swap(1, 2);
                area = -area;
            }
            if area <= 0.0 {
                continue;
            }
            let [a, b, c] = v.map(at);
            let span = |k: usize, low: f32, high: f32, most: usize| {
                let least = a[k].min(b[k]).min(c[k]).max(f64::from(low * ppp).round());
                let last = a[k].max(b[k]).max(c[k]).min(f64::from(high * ppp).round());
                (least.floor().max(0.0) as usize)..(last.ceil().max(0.0) as usize).min(most)
            };
            let (left, right) = ((clip.min.x * ppp).round() as usize, (clip.max.x * ppp).round() as usize);
            let (top, foot) = ((clip.min.y * ppp).round() as usize, (clip.max.y * ppp).round() as usize);
            for y in span(1, clip.min.y, clip.max.y, picture.high).filter(|y| (top..foot).contains(y)) {
                for x in span(0, clip.min.x, clip.max.x, picture.wide).filter(|x| (left..right).contains(x)) {
                    let p = [x as f64 + 0.5, y as f64 + 0.5];
                    let shares = [side(b, c, p), side(c, a, p), side(a, b, p)];
                    let edges = [owns(b, c), owns(c, a), owns(a, b)];
                    if shares.iter().zip(edges).any(|(share, own)| *share < 0.0 || (*share == 0.0 && !own)) {
                        continue;
                    }
                    let share = shares.map(|share| (share / area) as f32);
                    let mix = |of: &dyn Fn(&Vertex) -> f32| (0..3).map(|k| share[k] * of(v[k])).sum::<f32>();
                    let texel = sample(atlas, mix(&|v| v.uv.x), mix(&|v| v.uv.y));
                    let ink = [0, 1, 2, 3].map(|k| mix(&|v| f32::from(v.color.to_array()[k]) / 255.0) * texel[k]);
                    let under = &mut picture.pixels[y * picture.wide + x];
                    for k in 0..3 {
                        under[k] = ink[k] + under[k] * (1.0 - ink[3]);
                    }
                }
            }
        }
    }

    /// The fonts' texture at `u`, `v`, between its four nearest texels.
    fn sample(atlas: &egui::ColorImage, u: f32, v: f32) -> [f32; 4] {
        let [wide, high] = atlas.size;
        let (x, y) = (u * wide as f32 - 0.5, v * high as f32 - 0.5);
        let texel = |dx: usize, dy: usize| {
            let near = |at: f32, by: usize, most: usize| (at.floor().max(0.0) as usize + by).min(most - 1);
            atlas.pixels[near(y, dy, high) * wide + near(x, dx, wide)].to_array().map(|c| f32::from(c) / 255.0)
        };
        let (fx, fy) = ((x - x.floor()) * f32::from(x >= 0.0), (y - y.floor()) * f32::from(y >= 0.0));
        let texels = [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)];
        [0, 1, 2, 3].map(|k| texels.iter().map(|(dx, dy, share)| texel(*dx, *dy)[k] * share).sum())
    }
}

/// Keep a copy's marks, and the kit's rings, as they are seen.
#[cfg(test)]
mod copy_marks {
    use super::raster::{Picture, picture};
    use super::*;

    const SHAPES: [CopyShape; 5] = [CopyShape::Check, CopyShape::Down, CopyShape::Clock, CopyShape::Bang, CopyShape::Cross];
    const SCREEN: Vec2 = vec2(40.0, 40.0);

    /// `draw`'s paint in white on black, in a window of [`SCREEN`] at `ppp`
    /// pixels a point.
    fn seen(ppp: f32, mut draw: impl FnMut(&Ui)) -> Picture {
        let ctx = egui::Context::default();
        super::super::panel::fonts(&ctx);
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let mut out = ctx.run_ui(input, |ui| draw(ui));
        out.textures_delta.clear();
        assert_eq!(out.pixels_per_point, ppp);
        picture(&ctx, out, SCREEN, Color32::BLACK)
    }

    /// Each mark keeps its ink, soft edges and all, inside its box of 12
    /// points at every scale, on the middle of whole points and beside it,
    /// and with its middle halfway across a pixel both ways (at 125 % a row
    /// 20.4 down puts it there), so a row's lead of 20 holds it and nothing
    /// beside it is touched; and it is bold: some of it is lit whole. Guards a
    /// ring stroked outside its radius, as egui strokes one, which ran over
    /// the box's edge, and a mark that greys, or grows past its box, on half
    /// a pixel.
    #[test]
    fn a_copys_mark_keeps_its_ink_inside_its_twelve_points() {
        for ppp in [1.0_f32, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let half = ((20.0 * ppp).round() + 0.5) / ppp;
            for at in [pos2(20.0, 20.0), pos2(20.3, 19.6), pos2(half, half), pos2(20.0, half)] {
                let own = Rect::from_center_size(at, vec2(12.0, 12.0));
                for shape in SHAPES {
                    let shot = seen(ppp, |ui| copy_mark(ui, at, shape, Color32::WHITE));
                    let mut most = 0.0_f32;
                    for (x, y) in (0..shot.high).flat_map(|y| (0..shot.wide).map(move |x| (x, y))) {
                        let [lit, ..] = shot.at(x, y);
                        most = most.max(lit);
                        let pixel = Rect::from_min_size(pos2(x as f32, y as f32) / ppp, Vec2::splat(1.0 / ppp));
                        assert!(lit < 0.004 || pixel.intersect(own).is_positive(), "{shape:?} at {ppp}, {at:?}: {lit} at {pixel:?}, out of {own:?}");
                    }
                    assert!(most > 0.95, "{shape:?} at {ppp}, {at:?}: nowhere lit whole: {most}");
                }
            }
        }
    }

    /// Every ring of the kit's ends where its board has it, measured by its
    /// ink: the farthest pixel lit by half, up and to the left of its middle
    /// where nothing else of the mark is, stands within a pixel inside the
    /// board's edge and no more than a quarter of one past it, at 100, 125,
    /// 150 and 200 %. Every one of them was half its stroke too wide, for
    /// egui strokes a circle outside its radius; the box egui gives for the
    /// shape counts half of the stroke, so a test of that box saw nothing.
    #[test]
    fn a_ring_ends_where_its_board_has_it() {
        let (at, white, pal) = (pos2(20.0, 20.0), Color32::WHITE, Pal::now());
        // Each ring's middle from its mark's, and how far from there it goes.
        type Ring<'a> = (&'a str, Vec2, f32, &'a dyn Fn(&Ui));
        let rings: [Ring; 7] = [
            ("a busy ring of 10", Vec2::ZERO, 5.0, &|ui: &Ui| busy_ring(ui, at, 10.0, white)),
            ("a busy ring of 12", Vec2::ZERO, 6.0, &|ui: &Ui| busy_ring(ui, at, 12.0, white)),
            ("the magnifier in 12", vec2(-1.0, -1.0), 4.2, &|ui: &Ui| draw_icon(ui, at, Icon::Glass, white)),
            ("the magnifier in 14", vec2(-1.0, -1.0), 4.9, &|ui: &Ui| magnifier(ui, at - Vec2::splat(7.0), 14.0, white)),
            ("a user's head", vec2(-2.0, -3.0), 3.35, &|ui: &Ui| draw_glyph(ui, at, Glyph::User, white)),
            ("a choice's mark", Vec2::ZERO, 7.0, &|ui: &Ui| radio_mark(ui, at, true, white, &pal)),
            ("a ring of 5 stroked 1.4", Vec2::ZERO, 5.7, &|ui: &Ui| circle_ring(ui.painter(), at, 5.0, Stroke::new(1.4, white))),
        ];
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for (what, off, edge, draw) in rings {
                let shot = seen(ppp, |ui| draw(ui));
                let mut far = 0.0_f32;
                for (x, y) in (0..shot.high).flat_map(|y| (0..shot.wide).map(move |x| (x, y))) {
                    let from = pos2(x as f32 + 0.5, y as f32 + 0.5) / ppp - (at + off);
                    if from.x <= 0.0 && from.y <= 0.0 && shot.at(x, y)[0] > 0.5 {
                        far = far.max(from.length());
                    }
                }
                let past = (far - edge) * ppp;
                assert!(past > -1.0 && past < 0.25, "{what} at {ppp}: its ink ends {past} pixels past {edge}");
            }
        }
    }

    /// The exclamation mark reads as a bar and a dot at 100 %, where a pixel
    /// is a point: between the two a whole row of pixels is all but dark, a
    /// fifth lit at the most. Guards the dot where the board has it, whose
    /// soft edge greyed that row and drew the mark into one stick.
    #[test]
    fn the_exclamation_mark_keeps_its_dot_apart() {
        let shot = seen(1.0, |ui| copy_mark(ui, pos2(20.0, 20.0), CopyShape::Bang, Color32::WHITE));
        let rows: Vec<f32> = (14..26).map(|y| (0..shot.wide).map(|x| shot.at(x, y)[0]).fold(0.0, f32::max)).collect();
        let lit = |rows: &[f32]| rows.iter().any(|row| *row > 0.8);
        let apart = (1..rows.len() - 1).any(|k| rows[k] < 0.2 && lit(&rows[..k]) && lit(&rows[k + 1..]));
        assert!(apart, "the bar, a gap, the dot, from the box's top: {rows:?}");
    }

    /// The arrow, the exclamation mark and the cross are the same either side
    /// of their middle at every scale. Guards the arrow's shaft drawn as a
    /// line of its own, which egui moves onto whole pixels: at 150 % it stood
    /// half a pixel to the right of its head.
    #[test]
    fn the_even_marks_are_even_at_every_scale() {
        for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
            for shape in [CopyShape::Down, CopyShape::Bang, CopyShape::Cross] {
                let shot = seen(ppp, |ui| copy_mark(ui, pos2(20.0, 20.0), shape, Color32::WHITE));
                for (x, y) in (0..shot.high).flat_map(|y| (0..shot.wide / 2).map(move |x| (x, y))) {
                    let (one, other) = (shot.at(x, y)[0], shot.at(shot.wide - 1 - x, y)[0]);
                    assert!((one - other).abs() < 0.02, "{shape:?} at {ppp}: {one} and {other} at {x}, {y} and across");
                }
            }
        }
    }

    /// The clock's ring stands on the board's circle, half its stroke either
    /// side of 4.6 points, and its hands meet at its middle.
    #[test]
    fn the_clocks_ring_stands_on_its_circle() {
        let shot = seen(3.0, |ui| copy_mark(ui, pos2(20.0, 20.0), CopyShape::Clock, Color32::WHITE));
        // Along the row left of its middle, which no hand is on.
        let lit = |r: f32| shot.at(((20.0 - r) * 3.0).floor() as usize, 60)[0];
        assert!(lit(4.6) > 0.95 && lit(3.2) < 0.05 && lit(5.8) < 0.05, "{:?}", [3.2, 4.6, 5.8].map(lit));
        assert!(shot.at(60, 60)[0] > 0.95, "its hands at its middle");
    }
}
