//! The Search room drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Search on the
//! session's own server. A peer's Search stays the cells'. Its face is still
//! to draw (`middle::SEARCH_ON`); what is here is where it stands, which the
//! room's slot goes by.
//!
//! The room has no line one and no line two (the Search board). From the top
//! of its first row stand the query's field, the class chips and the line
//! that says where the drill stands, and then the rows, by the geometry every
//! browse room has (src/gui/browse/egui_view.rs).

use egui::{Pos2, pos2};

use crate::gui::browse::egui_view::Geom;
use crate::gui::window::studio;

/// How many lines the room has its geometry keep for strips. None stands in
/// Search: under two such lines the rows start 88 points under the room's
/// top, where the field, the chips and the place line have ended and the
/// board has the first of them (Search.dc.html, "from y 120").
pub(crate) const LINES: usize = 2;

/// How far in from the field's left its words start, after its glass
/// (Search.dc.html:60, the kit's search field's).
const BOX_WORDS: f32 = 30.0;

/// Where the open box's caret stands before a letter, on the middle of the
/// field, in the room laid out by `at`: the room's slot notes the cell under
/// it as the caret's until a pass says where the caret was drawn. The field
/// starts at the top of the room's first row.
pub(crate) fn box_start(at: &Geom) -> Pos2 {
    pos2(at.left + BOX_WORDS, at.top + studio::FIELD_H / 2.0)
}

#[cfg(test)]
mod tests;
