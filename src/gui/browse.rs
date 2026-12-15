//! The browse rooms drawn by egui inside the Library's frame (middle.rs):
//! the rooms that list under the browse bar, its line one and its line two.
//! Here is the part of their faces every one of them shares (`egui_view`):
//! where the room's lines and its rows stand, line two, the rows on view and
//! what a room says with none; and what line two draws from ([`controls`]).
//! Each room's own module keeps its line one, its model and its cells face
//! (files.rs). The cells' side of the same sharing is the shell's
//! (`draw_bar_controls`, `draw_marked_rows`).

use super::Gui;
use crate::api::types::GenreSource;

pub(crate) mod egui_view;

/// What line two draws from in the browse room up, as its cells read it: what
/// its pane's filter holds; the whole-list verbs where `verbs`, a list that
/// can be played whole; and Genres' switch on the kind `switch`, where that
/// room offers the choice.
pub(super) fn controls(gui: &Gui, verbs: bool, switch: Option<GenreSource>) -> egui_view::Controls<'_> {
    egui_view::Controls {
        filter: &gui.app.pane().filter,
        live: gui.app.filtering && gui.browse_room(),
        verbs,
        switch,
        // A modal holds the keys, and what the input method composes is its.
        composition: if gui.modal_open() { "" } else { gui.ui.composition() },
    }
}
