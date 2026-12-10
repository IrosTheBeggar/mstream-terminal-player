//! The empty queue's Recently played list drawn by egui in the GUI's own
//! window, on the chrome's layer (src/gui/chrome.rs): the kit's list that
//! hangs, from the chip the queue panel's face drew in the same pass
//! (Queue.dc.html:175-189). It lays no scrim (Q-S3-3 b): the window under it
//! stands at rest, undimmed and dead, and a press anywhere off it closes it.
//!
//! The Gui's state stays the model. Its slot in the cells' draw order
//! closes it where it no longer stands and marks where it would draw
//! (`dj::recent_slot`), registering nothing; its keys and the wheel stay
//! the GUI's. A press is taken on the press, only on the cells the layer
//! holds of the pointer (`Live.layer`).
//!
//! Its songs are still to draw: for now the face lays its catcher alone,
//! and the window keeps the cells' list (`chrome::LAYERS_ON`).

use egui::{Id, Order, PointerButton, Pos2, Rect, Ui};

use super::RecentView;
use crate::gui::window::panel::{Cells, Part};
use crate::gui::window::studio::{Gate, Pal};
use crate::gui::{Act, middle};

/// What the list's face is handed besides the view.
#[allow(dead_code)] // used from commit 26
pub(crate) struct RecentCx<'a> {
    /// Where the grid's cells stand in points this pass.
    pub cells: Cells,
    /// Where the layer holds the pointer, in points (`Live.layer`): the grid
    /// less what the cells stacked over the list's slot.
    pub live: &'a [Rect],
    /// What is cut out of the list's paint, in points (`Holes.layer`).
    pub holes: &'a [Rect],
    /// The chip the queue panel's face drew this pass, which the list hangs
    /// from, and the bar's top, which it stands clear of.
    pub chip: Rect,
    pub bar_top: f32,
    pub pal: &'a Pal,
}

/// What a run of the face gave: its presses, as the sheet's
/// (`actions::egui_view::SheetShown`), its spots, and its part of the paint.
#[derive(Default)]
pub(crate) struct RecentShown {
    pub presses: Vec<(Pos2, Option<Act>)>,
    pub spots: Vec<(Rect, Act)>,
    pub part: Option<Part>,
}

/// The empty queue's Recently played list, hung from its chip as this pass
/// drew it, in an area of its own over the whole window. For now its
/// catcher alone, which closes it on a press anywhere and shows the hand, as
/// the cells' catcher does.
pub(crate) fn show(ui: &mut Ui, _view: &RecentView, cx: &RecentCx) -> RecentShown {
    let mut shown = RecentShown::default();
    let screen = cx.cells.points;
    let id = Id::new("library-recent");
    let ctx = ui.ctx().clone();
    let area = egui::Area::new(id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        let gate = Gate::of(ui, cx.live, true);
        let catcher = gate.sense(ui, screen, id.with("catcher"));
        let _ = gate.hot(catcher.as_ref());
        shown.spots.push((screen, Act::DjRecentClose));
        let taken = gate.took(ui, catcher.as_ref()).map(|at| (at, Act::DjRecentClose)).into_iter().collect();
        shown.presses = middle::egui_view::paired(ui, &gate, PointerButton::Primary, taken);
    });
    shown
}
