//! The Library's nav drawn by egui in the GUI's own window, a part of the
//! Library's frame on the chrome's layer (src/gui/chrome.rs). It draws the
//! lines [`lines`](super::lines) counts for either face, each on its cells'
//! row, and a press on a room reports the act its cells register.
//!
//! The look is the canvas's (Main's PATTERN: NAV and the Nav board;
//! decisions D2-D4). A line runs from the window's left edge to a hairline
//! down the middle of the cells' rule, its words' capitals on its middle, so
//! that the feet of its letters stand inside it. A group's heading is dim
//! small capitals 8 points in. A room's name stands 20 in, dim, and in the
//! text colour under the pointer, with no fill. The room up is marked: the
//! raised fill over its line, under every name, the accent's rule down its
//! left edge, and its name in the text colour and the semibold at the same
//! place, so no name moves as the rooms change. Auto DJ's lamp, ok green,
//! follows its name while the DJ is armed. A name too long for the column is
//! cut with an ellipsis (R5). Nothing else marks a line: no digit, no tooltip,
//! and nothing is greyed.
//!
//! A room's target is its whole line, where the cells' is its words. It acts
//! on the press, as the cells do, and only on the cells their registry leaves
//! the frame ([`Gate`]); only there does the hand show and a name light. The
//! room up takes its press too, as its cells do, and keeps its look under
//! the pointer.

use egui::emath::GuiRounding;
use egui::{Align2, Id, Pos2, Ui, pos2};
use ratatui::layout::Rect;

use super::{Line, Lines};
use crate::gui::Act;
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::{self, Gate, Pal, body, strong};

/// The rooms' names.
const SIZE: f32 = 12.5;
/// How far in from the column's left edge a group's heading stands, and a
/// room's name.
const HEADING_IN: f32 = 8.0;
const NAME_IN: f32 = 20.0;
/// The air a line keeps before the hairline.
const END: f32 = 8.0;
/// Auto DJ's lamp (`studio::led`'s 6 points), and the air before it.
const LAMP: f32 = 6.0;
const LAMP_GAP: f32 = 6.0;
/// The column the cells draw their rule in.
const RULE_COLUMN: u16 = 15;

/// What the nav's face is handed besides its lines.
pub(crate) struct NavCx<'a> {
    /// Where the grid's cells stand in points.
    pub cells: Cells,
    /// The bar's first row (`bar::top`), where the column's hairline ends.
    pub bar_top: u16,
    /// The frame's gate, through which the lines answer the pointer.
    pub gate: &'a Gate<'a>,
    pub pal: &'a Pal,
}

/// What the nav's face did this pass.
#[derive(Default)]
pub(crate) struct NavShown {
    /// This pass's press, where a room's line took it, and the room's act.
    pub press: Option<(Pos2, Act)>,
    /// Each room's line and what a press on it does, for the script's dumps.
    pub spots: Vec<(egui::Rect, Act)>,
}

/// The column on `ui` (a child over the nav's cells, clipped to them, the
/// ground painted): the hairline from the rule's first row to the bar, and
/// each of `lines` on its row.
pub(crate) fn show(ui: &Ui, lines: &Lines, cx: &NavCx) -> NavShown {
    let mut out = NavShown::default();
    let (cells, pal) = (cx.cells, cx.pal);
    let edge = hairline(cells);
    let on_row = |y: u16| cells.rect(Rect { x: cells.grid.x, y, width: 1, height: 1 }).with_max_x(edge);
    studio::vrule(ui, edge, on_row(lines.rule.start).min.y, on_row(cx.bar_top).min.y, pal);
    for line in &lines.lines {
        if let Line::Room { row, current: true, .. } = line {
            studio::marked_row(ui, on_row(*row), pal);
        }
    }
    for line in &lines.lines {
        match line {
            Line::Heading { row, words } => {
                let at = on_row(*row);
                let at = pos2(at.min.x + HEADING_IN, studio::caps_mid(ui, at.center().y, &strong(studio::LABEL_SIZE)));
                studio::small_caps(ui, at, words, pal.dim, edge - END - at.x, Align2::LEFT_CENTER);
            }
            Line::Room { row, index, label, current, armed } => {
                let (at, act) = (on_row(*row), Act::Nav(*index));
                let response = cx.gate.sense(ui, at, Id::new("library-nav").with(*index));
                // Asked of the room up too: the hand is its press's.
                let hot = cx.gate.hot(response.as_ref());
                let (font, ink) = match (*current, hot) {
                    (true, _) => (strong(SIZE), pal.text),
                    (false, true) => (body(SIZE), pal.text),
                    (false, false) => (body(SIZE), pal.dim),
                };
                let (x, mid) = (at.min.x + NAME_IN, studio::caps_mid(ui, at.center().y, &body(SIZE)));
                let lamp = if *armed { LAMP_GAP + LAMP } else { 0.0 };
                let name = studio::text(ui, pos2(x, mid), label, font, ink, edge - END - lamp - x, Align2::LEFT_CENTER);
                if *armed {
                    let y = studio::led_mid(ui, mid, &body(SIZE), false);
                    studio::led(ui, pos2(name.max.x + LAMP_GAP + LAMP / 2.0, y), pal.ok);
                }
                if let Some(press) = cx.gate.took(ui, response.as_ref()) {
                    out.press = Some((press, act.clone()));
                }
                out.spots.push((at, act));
            }
        }
    }
    out
}

/// Where the column's hairline stands: the middle of the cells' rule, on a
/// whole pixel.
fn hairline(cells: Cells) -> f32 {
    let rule = cells.rect(Rect { x: cells.grid.x + RULE_COLUMN, y: cells.grid.y, width: 1, height: 1 });
    rule.center().x.round_to_pixels(cells.ppp)
}

#[cfg(test)]
mod tests;
