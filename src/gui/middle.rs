//! The Library's frame drawn by egui in the GUI's window: the nav column, an
//! armed pick's banner on the row under the strip, and the queue panel, round
//! the room. A room with a face of its own is a part of the frame too, drawn
//! by egui on the session's own server: Files (src/gui/files/egui_view.rs)
//! and, once their face is whole ([`LISTS_ON`]), the six list rooms at their
//! lists; a peer's Files and every other room the cells draw as they always
//! have. It is a part of the chrome's pass (src/gui/chrome.rs), and its face
//! is `egui_view`; what is here happens in the cells' own draw.
//!
//! Where egui draws the frame, the Library marks its slot in the cells' draw
//! order ([`mark`]) instead of drawing the nav and the banner. Where the room
//! is egui's, its slot stands where the cells would draw it ([`room_slot`]):
//! it windows the room's list and notes the open filter's caret as their
//! draw would, and draws and registers nothing. At the queue's place
//! in that order, after the room's, the panel still takes its step for this
//! frame and marks a slot of its own ([`queue_slot`]), and is not drawn.
//! What the cells register after a part's slot lies over that part, as it
//! would lie over the same part in cells: the chrome claims none of those
//! cells, and cuts the part's paint round the overlays.
//!
//! A room the cells draw may reach out of its columns with a control. The
//! Sonic road's Save stands over the nav at 100 columns, and keeps its cells
//! there ([`room_close`]). The words of Manage Servers run on past the
//! queue's rule in some languages, and the queue lies over them. (In cells it
//! lies over them only where it has a song.)
//!
//! The chrome's modal layer stands over the frame: the track sheet and its
//! layers, and the empty queue's Recently played list, which hangs from the
//! chip the queue's face drew in the same pass. While one stands the frame
//! claims none of the pointer and lights nothing.

use ratatui::layout::{Position, Rect};

use super::window::panel::Cells;
use super::{FILES_NAV, Gui, bar, browse, capture_banner, content_rect, dj, files, library, nav, queue};
use crate::kit::Mark;

pub(crate) mod egui_view;

/// Whether the list rooms are egui's in the running window: not until their
/// face is whole. The tests open them by forcing the faces
/// (`ChromeUi::forced`).
const LISTS_ON: bool = false;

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
    /// The cell the open filter's caret stood in as the last pass drew it,
    /// which the room's slot notes as the caret's before this frame's pass;
    /// None while the filter does not take the keys.
    pub(super) caret: Option<Position>,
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
    /// The room's controls that reach into the nav or the banner, copied as
    /// the room closed. A layer that drops the registries draws later in the
    /// frame, so it cannot take this copy away.
    pub spill: Vec<Rect>,
    /// The registry at the queue panel's slot, after the room; None while the
    /// queue is folded.
    pub queue_from: Option<Mark>,
    pub parts: Parts,
    pub nav: nav::Lines,
    /// The face that draws the room, while `parts.room` stands, and what the
    /// room's slot laid out for it.
    pub face: Option<Room>,
    pub room: Option<RoomSlot>,
    /// The queue panel's window, while the queue has items.
    pub queue: Option<queue::Window>,
}

/// The faces a room inside the frame may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Room {
    /// Files.
    Files,
    /// The list rooms' (src/gui/library.rs): Artists, Genres, Recent, Rated,
    /// Last played and Most played, each at its list, and a genre's songs.
    Lists,
}

/// Where the frame's parts stand, in cells.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Parts {
    /// The nav: the columns left of the room's, from row 1 (where the
    /// floor's rise puts Files) to the bar.
    pub nav: Rect,
    /// Row 1 over the room's columns, while a pick's banner stands.
    pub banner: Option<Rect>,
    /// The room's columns, from the row over its first, where its line one
    /// reaches, to the bar, while the room up has an egui face of its own
    /// ([`face_of`]); None while the cells draw it.
    pub room: Option<Rect>,
    /// The queue panel: the columns from its rule on, from row 1 to the bar,
    /// while the queue is open.
    pub queue: Option<Rect>,
}

impl Parts {
    /// The parts that stand.
    #[cfg(test)]
    pub(crate) fn all(&self) -> impl Iterator<Item = Rect> {
        self.before_the_queue().chain(self.queue)
    }

    /// Those that stand and that the cells draw before the room, which then
    /// lies over them: the nav and the banner.
    pub(crate) fn under_the_room(&self) -> impl Iterator<Item = Rect> {
        [Some(self.nav), self.banner].into_iter().flatten()
    }

    /// Those that stand and whose slot is the frame's own mark, the cells
    /// drawing nothing between it and them: the nav, the banner and a room
    /// egui draws. What the cells register after the mark lies over them.
    pub(crate) fn before_the_queue(&self) -> impl Iterator<Item = Rect> {
        self.under_the_room().chain(self.room)
    }
}

/// What the room's slot laid out in the cells' draw order, for a room egui
/// draws.
#[derive(Clone, Debug)]
pub(crate) struct RoomSlot {
    /// Where the window's cells stood in points as the slot ran
    /// (`Panel::cells`), and the room's geometry on them.
    pub cells: Cells,
    pub geom: browse::egui_view::Geom,
    /// A list room's strips, and how many lines the geometry keeps for them:
    /// read once a frame, here, and the room's view goes by this reading.
    /// None stand in Files.
    #[allow(dead_code)] // used from commit 9
    pub strips: library::Strips,
    /// The room's window on its list, `(first, visible)`, as the cells' draw
    /// windows it: while a session is up and there is a row to draw, and in
    /// Files no folder lists.
    pub window: Option<(usize, usize)>,
    /// While the filter takes the keys, the cell the slot noted as its
    /// caret's and the surface's caret count once it was noted: the pass
    /// may refine the cell only where nothing has touched the caret since.
    pub caret: Option<(Position, u32)>,
}

/// Whether the list rooms are egui's where the room's face is on: in the
/// running window once their face is whole, and to a test as soon as it
/// forces the faces.
#[cfg_attr(not(test), allow(unused_variables))]
fn lists_on(gui: &Gui) -> bool {
    #[cfg(test)]
    if gui.chrome.forced.is_some() {
        return true;
    }
    LISTS_ON
}

/// The face that draws the room up, where it has one (`Faces.room`) and the
/// session is on its own server: Files', and the list rooms' at a list or
/// with no session. A peer's rooms, an artist's wall and an album's page
/// inside a list room, and every other room are the cells'.
fn face_of(gui: &Gui) -> Option<Room> {
    if !gui.faces.room || gui.app.session.peer.is_some() {
        return None;
    }
    if gui.active == FILES_NAV {
        return Some(Room::Files);
    }
    (lists_on(gui) && library::is_list(gui)).then_some(Room::Lists)
}

/// The frame's slot, where the Library begins to draw in a window `area`
/// big: the registry as it stands, where the parts stand (the banner's while
/// `banner`, the room's while egui draws it), and the nav's lines as the
/// cells count them.
pub(super) fn mark(gui: &mut Gui, area: Rect, banner: bool) {
    let content = content_rect(area.width, area.height, gui.queue_open, gui.footer());
    let height = bar::top(area, gui.footer()) - 1;
    let from_row_1 = |x: u16, width: u16, height: u16| Rect { x, y: 1, width, height };
    // The air between the room and the queue's rule is the room's: a word of
    // it may run on as far as that.
    let rule = area.width.saturating_sub(queue::PANEL_W + 2);
    // A room's line one stands on the row over the room's first, the
    // banner's under a pick.
    let face = face_of(gui);
    let top = 1 + u16::from(banner);
    let parts = Parts {
        nav: from_row_1(0, content.x, height),
        banner: banner.then(|| from_row_1(content.x, content.width, 1)),
        room: face.map(|_| Rect { x: content.x, y: top, width: content.width, height: height + 1 - top }),
        queue: gui.queue_open.then(|| from_row_1(rule, area.width - rule, height)),
    };
    gui.middle.mark = Some(MiddleMark {
        mark: gui.ui.mark(),
        pointer: gui.ui.pointer.is_some(),
        room_from: None,
        spill: Vec::new(),
        queue_from: None,
        parts,
        nav: nav::lines(gui, area),
        face,
        room: None,
        queue: None,
    });
}

/// Whether the room up is egui's this frame: the frame's slot gave it a part.
pub(super) fn room_is_egui(gui: &Gui) -> bool {
    gui.middle.mark.as_ref().is_some_and(|mark| mark.parts.room.is_some())
}

/// The room's slot, where the cells would draw the room and draw nothing:
/// where the window's cells stand in points and the room's geometry on them,
/// with the lines a list room keeps for its strips; and the room's window on
/// its list, by the cells' rule (a session up and something to draw, and in
/// Files its folder listed; a list room's rows stand while a mood asks for
/// them again) in the whole rows of 20 points the face draws. Once a frame,
/// here: a keyboard move's or a click's reveal is spent on the rows the face
/// shows, and waits while there are none. No panel stands in the tests,
/// whose cells are the window's opening size's at every scale.
///
/// While the filter takes the keys the slot also notes its caret, here in
/// the cells' order, where their field would: in the cell the last pass drew
/// it in, or before any pass where the field's words start. A modal drawn
/// after it lays itself over the note, as over a cells field's, and the
/// window turns the input method off. The pass, which runs after every
/// modal, may only refine the cell ([`caret_after_pass`]). The slot never
/// asks the surface's blink: the face's caret is steady, and no frame is
/// owed for it.
pub(super) fn room_slot(gui: &mut Gui) {
    let Some((part, face)) = gui.middle.mark.as_ref().and_then(|mark| mark.parts.room.zip(mark.face)) else { return };
    let grid = Rect { x: 0, y: 0, width: gui.last_width, height: gui.last_height };
    let cells = gui.panel.as_ref().and_then(|panel| panel.cells(grid)).unwrap_or_else(|| Cells::opening(grid));
    let strips = match face {
        Room::Files => library::Strips::default(),
        Room::Lists => library::strips(gui),
    };
    let geom = browse::egui_view::geom(cells, part, strips.lines);
    let window = match face {
        Room::Files => files_window(gui, geom.fit),
        Room::Lists => library::window(gui, geom.fit),
    };
    let mut slot = RoomSlot { cells, geom, strips, window, caret: None };
    if gui.app.connected && gui.app.filtering && gui.browse_room() {
        let at = gui.middle.caret.unwrap_or_else(|| slot.cells.under(browse::egui_view::filter_start(&slot.geom)));
        gui.ui.note_caret(at);
        slot.caret = Some((at, gui.ui.caret_seq()));
    } else {
        gui.middle.caret = None;
    }
    if let Some(mark) = gui.middle.mark.as_mut() {
        mark.room = Some(slot);
    }
}

/// This frame's window on Files' list, in `fit` rows: while a session is up,
/// its folder is listed and something is in it.
fn files_window(gui: &mut Gui, fit: usize) -> Option<(usize, usize)> {
    let pane = &gui.app.files;
    if !gui.app.connected || pane.loading || pane.entries.is_empty() {
        return None;
    }
    Some(gui.files_view.window(pane.entries.len(), pane.state.selected(), fit))
}

/// The pass drew the open filter's caret with its foot in `cell`: noted
/// there, where nothing since the room's slot noted it touched the caret.
/// A modal laid over the room since, or a field of its own that took the
/// keys, moved the surface's caret count, and the note stands as they left
/// it; noted after them, the caret would turn the input method back on
/// under a modal, and let a paste into a field without the keys.
pub(super) fn caret_after_pass(gui: &mut Gui, cell: Position) {
    let noted = gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()).and_then(|slot| slot.caret);
    if noted.is_some_and(|(_, seq)| seq == gui.ui.caret_seq()) {
        gui.ui.note_caret(cell);
        gui.middle.caret = Some(cell);
    }
}

/// The room begins to draw, in cells: the registry as it stands.
pub(super) fn room_open(gui: &mut Gui) {
    let from = gui.ui.mark();
    if let Some(mark) = gui.middle.mark.as_mut() {
        mark.room_from = Some(from);
    }
}

/// The room has drawn. Its controls that reach into the nav or the banner are
/// copied, and the paint of those leaves them their cells (`chrome::holes`).
/// Their presses need no copy: the registry answers them, and where a layer
/// drops the registries the frame takes no press at all.
pub(super) fn room_close(gui: &mut Gui) {
    let Some(mark) = gui.middle.mark.as_mut() else { return };
    let Some(from) = mark.room_from.filter(|from| gui.ui.kept(*from)) else { return };
    let reaches = |rect: &Rect| mark.parts.under_the_room().any(|part| part.intersects(*rect));
    mark.spill = gui.ui.clicks_since(from).iter().map(|(rect, _)| *rect).filter(reaches).collect();
}

/// The queue panel's slot, where the cells would draw it: the registry as it
/// stands. The panel takes its step for this frame and claims its covers
/// ([`queue::frame`]); the cells' own cover slots are let go; and the empty
/// queue's Recently played list is told where it hangs ([`recent_anchor`]):
/// the row the cells hang it under where they draw it later in this frame,
/// and where egui draws it, whether the last pass drew a chip for it.
pub(super) fn queue_slot(gui: &mut Gui) {
    let from = gui.ui.mark();
    let window = queue::frame(gui, queue::fit(gui));
    queue::let_go_slots(gui);
    dj::anchor_recent(gui, recent_anchor(gui));
    if let Some(mark) = gui.middle.mark.as_mut() {
        mark.queue_from = Some(from);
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
/// began to draw, no popup of the chrome's holds it, and no modal is up. The
/// quit's gate is none here: a press works the frame under it, so the frame
/// must show what that press would do, as the cells' does.
pub(super) fn lit(gui: &Gui, popup: bool) -> bool {
    !popup && !gui.modal_but_the_gate() && gui.middle.mark.as_ref().is_some_and(|mark| mark.pointer)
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
        room: match (mark.face, mark.room.as_ref()) {
            (Some(Room::Files), Some(slot)) => Some(files::view(gui, slot)),
            // The list rooms' face is still to draw: their part is ground.
            _ => None,
        },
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
