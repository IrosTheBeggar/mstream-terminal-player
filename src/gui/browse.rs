//! The browse rooms drawn by egui inside the Library's frame (middle.rs):
//! the rooms that list under the browse bar, its line one and its line two.
//! Here is the part of their faces every one of them shares (`egui_view`):
//! where the room's lines and its rows stand, line two, the rows on view and
//! what a room says with none. Each room's own module keeps its line one,
//! its model and its cells face (files.rs). The cells' side of the same
//! sharing is the shell's (`draw_bar_controls`, `draw_marked_rows`).

pub(crate) mod egui_view;
