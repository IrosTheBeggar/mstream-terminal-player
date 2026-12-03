//! The Library's frame drawn by egui in the GUI's window: the nav column, an
//! armed pick's banner on the row under the strip, and the queue panel, round
//! a room that the cells draw as they always have. It is a part of the
//! chrome's pass (src/gui/chrome.rs), and its face is `egui_view`; what is
//! here happens in the cells' own draw.
//!
//! Where egui draws the frame, the Library marks its slot in the cells' draw
//! order ([`mark`]) instead of drawing the nav and the banner. At the queue's
//! place in that order the panel still takes its step for this frame
//! ([`queue_slot`]), and is not drawn. What the cells register after the mark
//! lies over the frame, as it would lie over the cells' nav, banner and
//! queue: the chrome claims none of those cells, and cuts the frame's paint
//! round the overlays.
//!
//! A room may reach out of its columns with a control: the Sonic road's Save
//! stands over the nav at 100 columns. Such a control keeps its cells
//! ([`room_close`]).

use ratatui::layout::Rect;

use super::{Gui, bar, capture_banner, content_rect, dj, nav, queue};
use crate::kit::Mark;

pub(crate) mod egui_view;

/// Whether egui draws the frame once the window's panel is ready. Off until
/// the frame's faces are drawn: the cells draw the frame till then.
pub(super) const FRAME_ON: bool = false;

/// The Recently played list's width, as the cells hang it; and how many songs
/// it always has room for above the bar, as many as the cells show in the
/// smallest window that draws the screens.
const LIST_W: u16 = 31;
const LIST_SONGS: u16 = 5;

/// The frame's state on the Gui.
#[derive(Default)]
pub(crate) struct MiddleUi {
    /// This frame's slot and what it laid out there, while egui draws the
    /// frame; None otherwise.
    pub(super) mark: Option<MiddleMark>,
    /// Where the chrome's last pass drew the empty queue's Recently played
    /// chip, in cells; None where it drew none.
    pub(super) recent_chip: Option<Rect>,
}

impl MiddleUi {
    /// A frame begins to draw: the last one's slot is gone, so a frame that
    /// draws no Library (another screen, the mini player) has none.
    pub(super) fn begin_frame(&mut self) {
        self.mark = None;
    }
}

/// The frame's slot in the cells' draw order, and what it laid out there.
#[derive(Clone, Debug)]
pub(super) struct MiddleMark {
    /// The registry where the Library began to draw, and whether the pointer
    /// stood then (the Library's modals stash it for the screen).
    pub mark: Mark,
    pub pointer: bool,
    /// The registry where the room began to draw.
    pub room_from: Option<Mark>,
    /// The room's controls that reach into the frame, copied as the room
    /// closed. A layer that drops the registries draws later in the frame, so
    /// it cannot take this copy away.
    pub spill: Vec<Rect>,
    pub parts: Parts,
    pub nav: nav::Lines,
    /// The queue panel's window, while the queue has items.
    pub queue: Option<queue::Window>,
}

/// Where the frame's parts stand, in cells.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Parts {
    /// The nav: the columns left of the room's, from row 1 (where the
    /// floor's rise puts Files) to the bar.
    pub nav: Rect,
    /// Row 1 over the room's columns, while a pick's banner stands.
    pub banner: Option<Rect>,
    /// The queue panel: the columns right of the room's, from row 1 to the
    /// bar, while the queue is open.
    pub queue: Option<Rect>,
}

impl Parts {
    /// The parts that stand.
    pub(crate) fn all(&self) -> impl Iterator<Item = Rect> {
        [Some(self.nav), self.banner, self.queue].into_iter().flatten()
    }
}

/// The frame's slot, where the Library begins to draw in a window `area`
/// big: the registry as it stands, where the parts stand (the banner's while
/// `banner`), and the nav's lines as the cells count them.
pub(super) fn mark(gui: &mut Gui, area: Rect, banner: bool) {
    let content = content_rect(area.width, area.height, gui.queue_open, gui.footer());
    let height = bar::top(area, gui.footer()) - 1;
    let from_row_1 = |x: u16, width: u16, height: u16| Rect { x, y: 1, width, height };
    let parts = Parts {
        nav: from_row_1(0, content.x, height),
        banner: banner.then(|| from_row_1(content.x, content.width, 1)),
        queue: gui.queue_open.then(|| from_row_1(content.right(), area.width - content.right(), height)),
    };
    gui.middle.mark = Some(MiddleMark {
        mark: gui.ui.mark(),
        pointer: gui.ui.pointer.is_some(),
        room_from: None,
        spill: Vec::new(),
        parts,
        nav: nav::lines(gui, area),
        queue: None,
    });
}

/// The room begins to draw, in cells: the registry as it stands.
pub(super) fn room_open(gui: &mut Gui) {
    let from = gui.ui.mark();
    if let Some(mark) = gui.middle.mark.as_mut() {
        mark.room_from = Some(from);
    }
}

/// The room has drawn. Its controls that reach into a part of the frame are
/// copied, and the frame's paint leaves them their cells (`chrome::holes`).
/// Their presses need no copy: the registry answers them, and where a layer
/// drops the registries the frame takes no press at all.
pub(super) fn room_close(gui: &mut Gui) {
    let Some(mark) = gui.middle.mark.as_mut() else { return };
    let Some(from) = mark.room_from.filter(|from| gui.ui.kept(*from)) else { return };
    let reaches = |rect: &Rect| mark.parts.all().any(|part| part.intersects(*rect));
    mark.spill = gui.ui.clicks_since(from).iter().map(|(rect, _)| *rect).filter(reaches).collect();
}

/// The queue panel's slot, where the cells would draw it. The panel takes its
/// step for this frame and claims its covers ([`queue::frame`]); the cells'
/// own cover slots are let go; and the empty queue's Recently played list,
/// which the cells draw later in this frame, is told where it hangs
/// ([`recent_anchor`]).
pub(super) fn queue_slot(gui: &mut Gui) {
    let window = queue::frame(gui, queue::fit(gui));
    queue::let_go_slots(gui);
    dj::anchor_recent(gui, recent_anchor(gui));
    if let Some(mark) = gui.middle.mark.as_mut() {
        mark.queue = window;
    }
}

/// The row the Recently played list hangs under, on the queue panel's
/// columns: the last row of its chip, as the chrome's last pass drew it. The
/// egui chip stands lower than the cells' opener does, and near the bar that
/// would leave the list little room. There the list hangs from a higher row,
/// over the openers, just high enough to show all its songs, or
/// [`LIST_SONGS`] of them. None where the last pass drew no chip, and the
/// list closes.
fn recent_anchor(gui: &Gui) -> Option<Rect> {
    let chip = gui.middle.recent_chip?;
    let area = Rect { x: 0, y: 0, width: gui.last_width, height: gui.last_height };
    let songs = (gui.app.dj_recent_songs().len() as u16).min(LIST_SONGS);
    // Under the anchor: the list's frame, two rows, round the songs.
    let lowest = bar::top(area, gui.footer()).saturating_sub(3 + songs);
    let y = chip.bottom().saturating_sub(1).min(lowest);
    Some(Rect { x: gui.queue_panel_x() + 2, y, width: LIST_W, height: 1 })
}

/// Whether hover may light the frame: the pointer stood where the Library
/// began to draw, no popup of the chrome's holds it, and no modal is up.
pub(super) fn lit(gui: &Gui, popup: bool) -> bool {
    !popup && !gui.modal_open() && gui.middle.mark.as_ref().is_some_and(|mark| mark.pointer)
}

/// What the frame's face draws from, read off the Gui once the cells have
/// drawn; None where the cells draw the frame, or no Library.
pub(super) fn view(gui: &Gui) -> Option<egui_view::FrameView<'_>> {
    let mark = gui.middle.mark.as_ref()?;
    Some(egui_view::FrameView {
        parts: mark.parts,
        nav: &mark.nav,
        bar_top: mark.parts.nav.bottom(),
        banner: mark.parts.banner.and_then(|_| capture_banner(gui)),
        queue: mark.parts.queue.map(|_| queue::egui_view::QueueView {
            items: &gui.app.queue.items,
            art: &gui.app.art,
            window: mark.queue,
            fit: queue::fit(gui),
            current: gui.app.queue.current,
            dragging: gui.actions.drag,
            empty: mark.queue.is_none().then(|| dj::empty_queue(gui)),
        }),
        key_hints: gui.ui.key_hints,
    })
}

#[cfg(test)]
pub(crate) mod tests;
