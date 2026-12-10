//! Open elsewhere's list drawn by egui over the track sheet, in the sheet's
//! area (src/gui/actions/egui_view.rs), as the kit hangs a list from a
//! modal's row (docs/ui-kit.md, "Hung from a modal's row"; D-S3-25): beside
//! the sheet's Open elsewhere… row, its last line level with the row,
//! rising over the rows above to no higher than 4 points under the sheet's
//! close; its right on the rows' right, as wide as its widest line, 256
//! points at least, but never over the row's label. A press off it folds
//! it, the sheet staying (D-S3-38), as the cells' catcher folds theirs.
//!
//! Its lines are the cells' (`keep::links_view`), wrapped by their count,
//! each cut with an ellipsis where its room ends, so the faces say the
//! same lines; the model's view over them windows them (the sheet's slot),
//! and while they overflow a thumb moves that view. The keys and the wheel
//! stay the GUI's: the wheel finds the list where the pass says it stood.

use egui::{Align2, Color32, Id, Rect, Ui, pos2, vec2};
use rust_i18n::t;

use super::{Run, SheetCx, SheetGeom, SheetViewOf, WORDS};
use crate::gui::Act;
use crate::gui::discover::DiscAct;
use crate::gui::keep::{LineTone, LinkLine};
use crate::gui::window::panel::Part;
use crate::gui::window::studio::{self, Gate, Pal, body, strong};

/// The list's id, its frame's, its lines' and its thumb's root.
const LINKS: &str = "library-sheet-links";
/// The list's least width (the cells' 30 cells inside and their frame), and
/// how far its frame keeps from the end of its row's label, which wins
/// where the two cross, as in the cells.
const LEAST_W: f32 = 256.0;
const LABEL_CLEAR: f32 = 16.0;
/// The narrowest it stands where the label leaves less still: the cells'
/// 12 cells, so its frame never turns inside out.
const NARROWEST: f32 = 96.0;
/// How much further in than a head a link and Try again stand, under it:
/// the cells' two cells (discovery-page.md clause 140).
const LINK_IN: f32 = 16.0;

/// Open elsewhere's list over the sheet laid out by `geom`, while its view
/// has lines (`view.links`) on the model's window over them (the slot's),
/// beside the row whose label ends at `label` (§6.8). First its catcher
/// over the whole window, laid with the area's clip and with the hand, which
/// folds the list on a press anywhere off it; its frame, which takes a press
/// and does nothing; then, through a clip of its part, the kit's hung
/// ground (the panel's fill, the accent's hairline, the lifted shadow) and
/// its lines ([`line`]), as many as stand whole between the row's foot and
/// the close, from the view's first. While they overflow, a thumb in the
/// kit's gutter at their right: a press on its track brings the view there,
/// and held it moves the view with the hand. Where the list stood, for the
/// wheel; None where it has no line to show.
pub(super) fn show(ui: &mut Ui, gate: &Gate, geom: &SheetGeom, view: &SheetViewOf, label: f32, cx: &SheetCx, run: &mut Run) -> Option<Rect> {
    let (hung, links) = (geom.links?, view.links.as_ref()?);
    let lines = &links.lines;
    let len = lines.len();
    // The model's window, kept to the lines this pass's room holds.
    let (first, visible) = view.slot.links.unwrap_or((0, 0));
    let first = first.min(len);
    let n = visible.min(studio::hung_fits(hung.top_limit, hung.bottom)).min(len - first);
    if n == 0 {
        return None;
    }
    let (screen, pal, ppp) = (geom.screen, cx.pal, ui.pixels_per_point());
    // As wide as its widest line, on whole pixels, 256 at least; but the
    // label wins where it leaves less, the lines then cut. Never a clamp,
    // whose floor may stand over its ceiling and panic.
    let widest = lines.iter().map(|line| width(ui, line)).fold(0.0, f32::max);
    let natural = (studio::hung_width(widest, n, len) * ppp - 1e-3).ceil() / ppp;
    let w = natural.max(LEAST_W).min(hung.right - (label + LABEL_CLEAR)).max(NARROWEST);
    // Its left on the pixel at or right of where the width puts it, so it
    // never crosses the label.
    let left = ((hung.right - w) * ppp - 1e-3).ceil() / ppp;
    let tall = n as f32 * studio::HUNG_ROW_H + 2.0 * studio::HUNG_IN;
    let frame = studio::hung_frame(pos2(left, hung.bottom - tall), hung.right - left, n);

    let id = Id::new(LINKS);
    let fold = Act::Disc(DiscAct::LinksFold);
    let catcher = gate.sense(ui, screen, id.with("scrim"));
    let _ = gate.hot(catcher.as_ref());
    let _ = gate.sense(ui, frame, id.with("frame"));
    run.taken.extend(gate.took(ui, catcher.as_ref()).map(|at| (at, fold.clone())));
    // What the list draws from here on stands inside its part.
    let part = studio::lifted_reach(frame).intersect(screen);
    ui.set_clip_rect(part);
    run.shown.parts.push(Part { rect: part, holes: cx.holes.to_vec() });
    run.shown.spots.push((screen, fold));
    run.shown.spots.push((frame, Act::Guard));
    studio::hung_ground(ui, frame, pal);

    let gutter = if n < len { studio::HUNG_GUTTER } else { 0.0 };
    let entry_w = (frame.width() - 2.0 * studio::HUNG_IN - gutter).max(1.0);
    for (k, index) in (first..first + n).enumerate() {
        let top = frame.min.y + studio::HUNG_IN + studio::HUNG_ROW_H * k as f32;
        let row = Rect::from_min_size(pos2(frame.min.x + studio::HUNG_IN, top), vec2(entry_w, studio::HUNG_ROW_H));
        line(ui, gate, row, k, &lines[index], links.held == Some(index), pal, run);
    }
    if n < len {
        // In the middle of its gutter, as far in from the frame's top and
        // foot as from its sides, as the kit hangs its thumb.
        let pane = frame.shrink(studio::HUNG_IN + (studio::HUNG_GUTTER - studio::THUMB_W) / 2.0);
        let track = Rect::from_min_max(pos2(pane.max.x - studio::THUMB_W, pane.min.y), pane.max);
        let thumb = studio::live_thumb(ui, id.with("thumb"), track, len, n, first, gate, pal);
        run.taken.extend(thumb.jump.map(|(at, first)| (at, Act::Disc(DiscAct::LinksJump(first)))));
        run.shown.plain.extend(thumb.drag.map(|first| Act::Disc(DiscAct::LinksJump(first))));
    }
    Some(frame)
}

/// One of the list's lines in its entry `row`, the `k`th on view: a head
/// (CANONICAL, SEARCH) in the small capitals, dim, 10 in; words 10 in, in
/// the body in their tone's ink ("asking…" the accent, the failure the gold
/// behind its "! ", no links dim); a link in the text colour and Try again
/// in the accent, 16 further in, under their heads, each raised under the
/// pointer with the hand, and the one the keys hold (`held`) filled in the
/// accent, its words in the ink on it. A link's press opens it, Try
/// again's asks again; a press on a head or on words is the frame's. Each
/// is cut with an ellipsis where its room ends. A link's id is its place on
/// view, its number in the answer and its label, and Try again's its place:
/// one that comes up under a still pointer as the list moves is new to
/// egui and lights at once (library-shell.md clause 28), and a press on a
/// place whose line changed since the pass the hand saw (an answer landed,
/// the list moved) takes nothing.
#[allow(clippy::too_many_arguments)]
fn line(ui: &Ui, gate: &Gate, row: Rect, k: usize, line: &LinkLine, held: bool, pal: &Pal, run: &mut Run) {
    let (x, end) = (row.min.x + studio::HUNG_PAD, row.max.x - studio::HUNG_PAD);
    let put = |x: f32, words: &str, ink: Color32| {
        let font = body(WORDS);
        let mid = studio::caps_mid(ui, row.y_range(), &font);
        studio::text(ui, pos2(x, mid), &studio::one_line(words), font, ink, (end - x).floor().max(1.0), Align2::LEFT_CENTER);
    };
    let id = Id::new(LINKS);
    let (words, act, key, rest) = match line {
        LinkLine::Head(words) => {
            let mid = studio::caps_mid(ui, row.y_range(), &strong(studio::LABEL_SIZE));
            studio::small_caps(ui, pos2(x, mid), &studio::one_line(words), pal.dim, (end - x).floor().max(1.0), Align2::LEFT_CENTER);
            return;
        }
        LinkLine::Words(words, tone) => {
            put(x, words, tone_ink(*tone, pal));
            return;
        }
        LinkLine::Link(index, label) => (label.clone(), DiscAct::LinkOpen(*index), id.with(("link", k, *index, label.as_str())), pal.text),
        LinkLine::Retry => (t!("gui.discover.retry").to_string(), DiscAct::LinksRetry, id.with(("retry", k)), pal.accent),
    };
    let response = gate.sense(ui, row, key);
    studio::hung_entry_look(ui, row, held, gate.hot(response.as_ref()), pal);
    put(x + LINK_IN, &words, if held { pal.on_accent } else { rest });
    run.control(ui, gate, row, response.as_ref(), Act::Disc(act));
}

/// A words line's ink: asking in the accent, a failure in the gold, no
/// links dim (the cells' `line_style`).
fn tone_ink(tone: LineTone, pal: &Pal) -> Color32 {
    match tone {
        LineTone::Accent => pal.accent,
        LineTone::Gold => pal.gold,
        LineTone::Dim => pal.dim,
    }
}

/// How wide `line` stands in its entry past the entry's padding, as
/// [`line`] sets it: a head in the small capitals, words in the body, a
/// link and Try again 16 further in.
fn width(ui: &Ui, line: &LinkLine) -> f32 {
    match line {
        LinkLine::Head(words) => studio::small_caps_width(ui, &studio::one_line(words)),
        LinkLine::Words(words, _) => studio::width_of(ui, &studio::one_line(words), body(WORDS)),
        LinkLine::Link(_, label) => LINK_IN + studio::width_of(ui, &studio::one_line(label), body(WORDS)),
        LinkLine::Retry => LINK_IN + studio::width_of(ui, &t!("gui.discover.retry"), body(WORDS)),
    }
}
