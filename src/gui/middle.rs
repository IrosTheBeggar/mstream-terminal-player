//! The Library's frame drawn by egui in the GUI's window: the nav column, an
//! armed pick's banner on the row under the strip, and the queue panel, round
//! the room. A room with a face of its own is a part of the frame too, drawn
//! by egui: Files (src/gui/files/egui_view.rs), whoever's server is browsed;
//! and on the session's own server the six list rooms, Artists to Most
//! played, at their lists and inside a genre
//! (src/gui/library/egui_view.rs); the walls of covers, the Albums
//! room's and an artist's inside a list room, with the album's page opened
//! from either (src/gui/albums/egui_view.rs); and Search, wherever its own
//! drill stands (src/gui/search/egui_view.rs). A peer's other rooms, until
//! their faces are whole ([`PEER_ROOMS_ON`]), and every other room the cells
//! draw as they always have. It is a part of the chrome's pass
//! (src/gui/chrome.rs), and its face is `egui_view`; what is here happens in
//! the cells' own draw.
//!
//! Where egui draws the frame, the Library marks its slot in the cells' draw
//! order ([`mark`]) instead of drawing the nav and the banner. Where the room
//! is egui's, its slot stands where the cells would draw it ([`room_slot`]):
//! it windows the room's list and notes the caret of its open field, a
//! filter's or Search's box's, as their draw would, asks a peer's page for
//! its copies' marks and settles its spot, and draws and registers
//! nothing. At the queue's place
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

use super::window::panel::{Cells, cells_over};
use super::{ALBUMS_NAV, FILES_NAV, Gui, SEARCH_NAV, albums, bar, browse, capture_banner, content_rect, dj, files, keep_doors, library, nav, queue, search};
use crate::kit::Mark;

pub(crate) mod egui_view;

/// The Recently played list's width, as the cells hang it; and how many songs
/// it always has room for above the bar, as many as the cells show in the
/// smallest window that draws the screens.
const LIST_W: u16 = 31;
const LIST_SONGS: u16 = 5;

/// Whether egui draws a peer's rooms besides Files in the running window: not
/// until each has all it says there, the copies' marks, the page's spot and
/// the read-only. The tests open them by forcing the faces
/// (`ChromeUi::forced`).
const PEER_ROOMS_ON: bool = false;

/// The frame's state on the Gui.
#[derive(Default)]
pub(crate) struct MiddleUi {
    /// This frame's slot and what it laid out there, while egui draws the
    /// frame; None otherwise.
    pub(super) mark: Option<MiddleMark>,
    /// Where the chrome's last pass drew the empty queue's Recently played
    /// chip, in cells; None where it drew none.
    pub(super) recent_chip: Option<Rect>,
    /// The cell the caret of the room's open field, a filter's or Search's,
    /// stood in as the last pass drew it, which the room's slot notes as the
    /// caret's before this frame's pass; None while neither takes the keys.
    pub(super) caret: Option<Position>,
    /// The face whose field that is: the last frame's, whose caret goes with
    /// it once another room is up ([`mark`]).
    pub(super) face: Option<Room>,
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
    /// A wall's of covers (src/gui/albums.rs): the Albums room's, or an
    /// artist's inside a list room.
    Wall,
    /// An album's page's, opened from either wall.
    Album,
    /// Search's (src/gui/search.rs), whatever its drill stands on.
    Search,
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
    /// The strips of a list room or of the Albums room's wall, and how many
    /// lines the geometry keeps for them: read once a frame, here, and the
    /// room's view goes by this reading. None stand in Files, on an artist's
    /// wall or on an album's page; nor in Search, whose lines are kept for
    /// pieces of its own (`search::egui_view::LINES`).
    pub strips: library::Strips,
    /// The room's window on its list, `(first, visible)`, as the cells' draw
    /// windows it: while a session is up and there is a row to draw, and in
    /// Files no folder lists. Search's is over the rows it shows
    /// (`search::shown`). A wall has none: it turns pages.
    pub window: Option<(usize, usize)>,
    /// A wall's page, and the grid it holds: while a session is up and the
    /// wall's list has landed.
    pub wall: Option<albums::WallPage>,
    /// While the filter, or Search's box, takes the keys, the cell the slot
    /// noted as its caret's and the surface's caret count once it was noted:
    /// the pass may refine the cell only where nothing has touched the caret
    /// since.
    pub caret: Option<(Position, u32)>,
    /// A peer's page's spot after what names the page, Keep a copy's word or
    /// how the page's own copy stands, as `keep_doors::page_spot` settled it:
    /// in Files, on an album's page and on an artist's wall, while a session is
    /// up. None in a room that keeps no page, and on one's own server, which
    /// keeps no copies of its own songs.
    pub spot: Option<keep_doors::PageSpot>,
}

/// The face that draws the room up, where it has one (`Faces.room`): Files',
/// whoever's the server. On the session's own server also Search's, wherever
/// its drill stands; the list rooms' at a list; a wall's or an album's page's,
/// in the Albums room or on a list room's drill. With no session a room says
/// what every room says then, wherever its drill was left, a list room by the
/// list rooms' face and the Albums room by the wall's. A peer's other rooms are
/// the cells' until their faces are on ([`peer_rooms_on`]), and every other
/// room is.
fn face_of(gui: &Gui) -> Option<Room> {
    if !gui.faces.room {
        return None;
    }
    if gui.active == FILES_NAV {
        return Some(Room::Files);
    }
    if gui.app.session.peer.is_some() && !peer_rooms_on(gui) {
        return None;
    }
    if gui.active == SEARCH_NAV {
        return Some(Room::Search);
    }
    if library::is_list(gui) {
        return Some(Room::Lists);
    }
    if gui.app.connected && albums::page_up(gui) {
        return Some(Room::Album);
    }
    (gui.active == ALBUMS_NAV || albums::wall_up(gui)).then_some(Room::Wall)
}

/// Whether a peer's rooms besides Files have egui faces ([`PEER_ROOMS_ON`]), or
/// a test forces the faces.
#[cfg_attr(not(test), allow(unused_variables))]
fn peer_rooms_on(gui: &Gui) -> bool {
    #[cfg(test)]
    if gui.chrome.forced.is_some() {
        return true;
    }
    PEER_ROOMS_ON
}

/// The part of a window `area` big that a room egui draws stands in: the
/// content's columns, `open` while the queue is, from the row over the room's
/// first, where its line one reaches, to the bar, over the tips row while the
/// `footer` stands; a row lower under a pick's `banner`, whose row is then
/// the one over the room's first. Told once, for the frame's slot and for the
/// wall's grid between frames.
fn room_part(area: Rect, open: bool, footer: bool, banner: bool) -> Rect {
    let content = content_rect(area.width, area.height, open, footer);
    let top = 1 + u16::from(banner);
    Rect { x: content.x, y: top, width: content.width, height: bar::top(area, footer) - top }
}

/// Where the cells of the window, `area` big, stand in points: as the panel
/// has them, or the opening size's where no panel stands (the tests).
fn cells_of(gui: &Gui, area: Rect) -> Cells {
    gui.panel.as_ref().and_then(|panel| panel.cells(area)).unwrap_or_else(|| Cells::opening(area))
}

/// How many cards a page holds of the wall up, where egui draws it
/// ([`face_of`]), worked out from what the next frame's slot will lay the
/// room out by, so a key between two frames turns the page on screen; None
/// where the cells draw the wall, or none is up. Never asked inside a pass,
/// which holds the panel's lock: the wall's face goes by its slot's.
pub(super) fn wall_grid(gui: &mut Gui) -> Option<albums::Grid> {
    if face_of(gui) != Some(Room::Wall) {
        return None;
    }
    let area = Rect { x: 0, y: 0, width: gui.last_width, height: gui.last_height };
    let cells = cells_of(gui, area);
    let part = room_part(area, gui.queue_open, gui.footer(), capture_banner(gui).is_some());
    let at = browse::egui_view::geom(cells, part, albums::strips(gui).lines);
    Some(albums::egui_view::grid(&at, cells.ppp))
}

/// The frame's slot, where the Library begins to draw in a window `area`
/// big: the registry as it stands, where the parts stand (the banner's while
/// `banner`, the room's while egui draws it), and the nav's lines as the
/// cells count them. Where another face draws the room than last frame, or the
/// cells do, the caret the last pass drew in it goes: it is no field's of the
/// room up now, whose own may open in this same frame.
pub(super) fn mark(gui: &mut Gui, area: Rect, banner: bool) {
    let content = content_rect(area.width, area.height, gui.queue_open, gui.footer());
    let height = bar::top(area, gui.footer()) - 1;
    let from_row_1 = |x: u16, width: u16, height: u16| Rect { x, y: 1, width, height };
    // The air between the room and the queue's rule is the room's: a word of
    // it may run on as far as that.
    let rule = area.width.saturating_sub(queue::PANEL_W + 2);
    let face = face_of(gui);
    if gui.middle.face != face {
        (gui.middle.face, gui.middle.caret) = (face, None);
    }
    let parts = Parts {
        nav: from_row_1(0, content.x, height),
        banner: banner.then(|| from_row_1(content.x, content.width, 1)),
        room: face.map(|_| room_part(area, gui.queue_open, gui.footer(), banner)),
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
/// with the lines a list room keeps for its strips, or Search for its own
/// pieces; and the room's window on its list, by the cells' rule (a session up
/// and something to draw, and in Files its folder listed; a list room's rows
/// stand while a mood asks for them again; Search's cursor settled on a row
/// shown) in the whole rows of 20 points the face draws. Once a frame,
/// here: a keyboard move's or a click's reveal is spent on the rows the face
/// shows, and waits while there are none. No panel stands in the tests,
/// whose cells are the window's opening size's at every scale.
///
/// A wall has a page in the window's place, and does here what its cells'
/// draw does besides paint (`albums::wall_slot`); the cells' own cover slots
/// are let go, for egui draws in none of them.
///
/// A peer's room asks its copies' marks and then settles its page's spot, which
/// reads them ([`peer_duties`]), every frame it is up: while a folder or an
/// album lists, and under a modal, a popup and the quit's gate too.
///
/// While the filter takes the keys, or Search's box does, the slot also notes
/// its caret, here in the cells' order, where their field would: in the cell
/// the last pass drew it in, or before any pass where the field's words start.
/// A modal drawn
/// after it lays itself over the note, as over a cells field's, and the
/// window turns the input method off. The pass, which runs after every
/// modal, may only refine the cell ([`caret_after_pass`]). The slot never
/// asks the surface's blink: the face's caret is steady, and no frame is
/// owed for it. A wall whose list has not landed has no line two for the
/// field to stand on, and notes none, or the window would turn the input
/// method on for a field that is not there.
pub(super) fn room_slot(gui: &mut Gui) {
    let Some((part, face)) = gui.middle.mark.as_ref().and_then(|mark| mark.parts.room.zip(mark.face)) else { return };
    let cells = cells_of(gui, Rect { x: 0, y: 0, width: gui.last_width, height: gui.last_height });
    let strips = match face {
        Room::Files | Room::Album => library::Strips::default(),
        Room::Lists => library::strips(gui),
        Room::Wall => albums::strips(gui),
        Room::Search => library::Strips { lines: search::egui_view::LINES, ..library::Strips::default() },
    };
    let geom = browse::egui_view::geom(cells, part, strips.lines);
    let window = match face {
        Room::Files => files_window(gui, geom.fit),
        Room::Lists => library::window(gui, geom.fit),
        Room::Album => albums::album_slot(gui, geom.fit),
        Room::Search => search::window(gui, geom.fit),
        Room::Wall => None,
    };
    let wall = if face == Room::Wall {
        albums::let_go_slots(gui);
        albums::wall_slot(gui)
    } else {
        None
    };
    let spot = peer_duties(gui, face, window, wall.as_ref());
    let mut slot = RoomSlot { cells, geom, strips, window, wall, caret: None, spot };
    // The room's field, where it takes the keys: where its words start.
    let field = if face == Room::Search {
        search::box_open(gui).then(|| search::egui_view::box_start(&slot.geom))
    } else {
        let stands = face != Room::Wall || slot.wall.is_some();
        (stands && gui.app.filtering && gui.browse_room()).then(|| browse::egui_view::filter_start(&slot.geom))
    };
    if let Some(start) = field.filter(|_| gui.app.connected) {
        let at = gui.middle.caret.unwrap_or_else(|| slot.cells.under(start));
        gui.ui.note_caret(at);
        slot.caret = Some((at, gui.ui.caret_seq()));
        if let Some(rows) = narrowed(&slot, face) {
            gui.ui.note_narrowed(cells_over(rows, cells.points, cells.grid));
        }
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

/// What the cells of the room `face` draws do on a peer besides paint, in
/// their order, over the slot's `window` on its rows or its `wall`'s page: the
/// marks of its copies asked, the page's own first, then on a page with a spot
/// that spot settled, which reads them. Asked the other way round, the first
/// frame of a folder would say how the last one's copy stands. Each room knows
/// its own (`library::duties`, `albums::wall_duties`, `albums::page_duties`,
/// `search::duties`). A frame without them, and the App lets go of the marks,
/// their poll and the word's visit (`keep_doors::watch`): so a page asks with
/// nothing on view as well, while its folder or its songs are on their way. A
/// list and Search, which keep no page, ask nothing then, as their cells do
/// not. None where there is no spot, and nothing asked at all on one's own
/// server and with no session.
fn peer_duties(gui: &mut Gui, face: Room, window: Option<(usize, usize)>, wall: Option<&albums::WallPage>) -> Option<keep_doors::PageSpot> {
    if !gui.app.connected || gui.app.session.peer.is_none() {
        return None;
    }
    match face {
        Room::Files => {
            files::marks(gui, window.unwrap_or_default());
            Some(keep_doors::page_spot(gui))
        }
        Room::Lists => {
            library::duties(gui, window);
            None
        }
        Room::Wall => albums::wall_duties(gui, wall.map_or(&[][..], |page| page.visible.as_slice())),
        Room::Album => Some(albums::page_duties(gui, window)),
        Room::Search => {
            search::duties(gui, window);
            None
        }
    }
}

/// The pass drew the caret of the room's open field with its foot in `cell`:
/// noted there, where nothing since the room's slot noted it touched the caret.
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

/// The rows on view of a list that the room's filter narrows, their thumb's
/// column with them, or a wall's cards. None in Search, whose box asks the
/// server: what it found stands until the answer.
fn narrowed(slot: &RoomSlot, face: Room) -> Option<egui::Rect> {
    let band = slot.geom.rows;
    match (&slot.wall, slot.window) {
        _ if face == Room::Search => None,
        (Some(page), _) => albums::egui_view::cards_over(&slot.geom, slot.cells.ppp, page.grid, page.visible.len()),
        (None, Some((_, visible))) => Some(band.with_max_y(band.min.y + browse::egui_view::ROW_H * visible as f32)),
        (None, None) => None,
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
        room: mark.face.zip(mark.room.as_ref()).map(|(face, slot)| match face {
            Room::Files => egui_view::RoomView::Files(files::view(gui, slot)),
            Room::Lists => egui_view::RoomView::Lists(library::view(gui, slot)),
            Room::Wall => egui_view::RoomView::Wall(albums::wall_view(gui, slot)),
            Room::Album => egui_view::RoomView::Album(albums::album_view(gui, slot)),
            Room::Search => egui_view::RoomView::Search(search::view(gui, slot)),
        }),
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
