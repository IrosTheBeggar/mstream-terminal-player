//! Search as a room egui draws, headless: what the frame's slot lays out and
//! does for it where the cells would draw it. No window stands, so the slot
//! lays out on the opening size's cells, 8 by 16 points each.

use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Position;

use super::super::tests::{hits, key, land, landed, open, stage, type_search};
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{self, Room, RoomSlot};
use crate::gui::{Act, FILES_NAV, Gui, PLAYLISTS_NAV, SEARCH_NAV};
use crate::setup::tests::in_locale;
use crate::tui::app::{Capture, SearchPhase, SonicSide};

/// A frame of `gui` at `w`×`h` with every face egui's, and what the room's
/// slot laid out in it for Search.
fn slot(gui: &mut Gui, (w, h): (u16, u16)) -> RoomSlot {
    gui.chrome.forced = Some(FRAME);
    draw_at(gui, w, h);
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert_eq!(mark.face, Some(Room::Search));
    mark.room.clone().expect("the room's slot")
}

fn opening(gui: &mut Gui) -> RoomSlot {
    slot(gui, (100, 30))
}

/// Thirty titles opened, under their `..`.
fn titles() -> Gui {
    let mut gui = landed([2, 2, 30, 1, 1]);
    open(&mut gui, 2);
    gui.search_view.stow();
    assert_eq!(gui.app.search.entries.len(), 31);
    gui
}

/// Where egui draws Search the slot windows its rows by the whole rows of 20
/// points under its field, its chips and its place line, 88 under the top of
/// the room: fourteen at the opening size, seven at the floor with key hints
/// and a pick's banner. It is over the rows shown: a class switched off is not
/// counted, and the cursor is settled off it. A cursor picked up comes into
/// view, and waits to while no row shows: every class off, a search out, no
/// session. Guards a last row under the bar, and a window that counts the
/// class that is not there.
#[test]
fn searchs_slot_windows_the_rows_it_shows_under_its_own_pieces() {
    let _en = in_locale("en");
    // The window in cells, key hints, a pick's banner: the rows that fit.
    let windows = [
        ((100, 30), false, false, 14),
        ((100, 30), false, true, 13),
        ((100, 24), false, false, 9),
        ((100, 24), true, false, 8),
        ((100, 24), true, true, 7),
        ((160, 50), false, false, 30),
    ];
    for (size, hints, pick, fit) in windows {
        let what = format!("{size:?}, hints {hints}, a pick {pick}");
        let mut gui = titles();
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        gui.app.capture = pick.then_some(Capture::Sonic(SonicSide::Start));
        let slot = slot(&mut gui, size);
        assert_eq!((slot.geom.fit, slot.window), (fit, Some((0, fit))), "{what}: the rows on view");
        assert_eq!(slot.geom.rows.min.y, slot.geom.top + 88.0, "{what}: the rows from the place line's foot");
        assert!(!slot.strips.mood && !slot.strips.letters, "{what}: no strip stands");
    }

    // The keyboard's cursor on the 21st title: the view ends on it.
    let mut gui = titles();
    gui.app.search.state.select(Some(21));
    gui.search_view.pick_up();
    assert_eq!(opening(&mut gui).window, Some((8, 14)), "the cursor revealed on the last row");
    assert!(!gui.search_view.reveal && gui.search_view.scroll == 8, "the reveal spent, the scroll written back");

    // At the menu, the class under the cursor switched off, then every one.
    let mut gui = landed([2, 2, 3, 1, 1]);
    gui.app.search.state.select(Some(1));
    gui.classes_on[1] = false;
    assert_eq!(opening(&mut gui).window, Some((0, 4)), "four classes of five");
    assert_eq!(gui.app.search.state.selected(), Some(2), "the cursor on the next that shows");
    gui.classes_on = [false; 5];
    gui.search_view.reveal = true;
    assert_eq!(opening(&mut gui).window, None, "none of them");
    assert!(gui.search_view.reveal, "the reveal waits for a row");

    // A search out has emptied the list of the last one's.
    let mut gui = titles();
    type_search(&mut gui, "light");
    key(&mut gui, KeyCode::Enter);
    assert_eq!(gui.app.search_phase(), SearchPhase::Out);
    assert_eq!(opening(&mut gui).window, None, "no row to draw");
    assert!(gui.search_view.reveal, "the cursor Enter picked up waits");
    land(&mut gui, "light", hits([0, 1, 0, 1, 0]));
    assert_eq!(opening(&mut gui).window, Some((0, 2)), "its two classes");

    let mut gui = titles();
    gui.app.connected = false;
    gui.search_view.reveal = true;
    let left = opening(&mut gui);
    assert_eq!((left.window, left.geom.fit, gui.search_view.reveal), (None, 14, true), "no session: the room alone");
}

/// While Search's box takes the keys its slot notes the caret, where the input
/// method floats its words and what lets a paste in: before any pass where the
/// field's words start, 30 points in on its middle, and after one in the cell
/// the pass drew it in. It asks the surface for no blink. The quit's gate over
/// the box holds the keys, and the caret is nobody's before the pass and after
/// it; with no session there is no box, and with the box shut no caret. Guards
/// an input method that cannot be opened over the box, and one left on under a
/// modal.
#[test]
fn the_open_boxs_caret_is_noted_by_the_slot_and_nobodys_under_a_modal() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    assert_eq!((opening(&mut gui).caret, gui.ui.caret_at()), (None, None), "the box shut");
    type_search(&mut gui, "cassini");
    let (start, drawn) = (Position { x: 20, y: 3 }, Position { x: 26, y: 3 });
    let noted = opening(&mut gui).caret;
    assert_eq!((noted, gui.ui.caret_at()), (Some((start, gui.ui.caret_seq())), Some(start)), "where its words start");
    assert_eq!(gui.ui.caret_next_flip(), None, "and no blink owed");
    middle::caret_after_pass(&mut gui, drawn);
    assert_eq!(gui.ui.caret_at(), Some(drawn), "where the pass drew it");
    opening(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(drawn), "and so in the next frame, before its pass");

    gui.device.quit_gate = true;
    opening(&mut gui);
    assert_eq!(gui.ui.caret_at(), None, "the quit's gate holds the keys");
    middle::caret_after_pass(&mut gui, drawn);
    assert_eq!(gui.ui.caret_at(), None, "and the pass notes nothing under it");
    gui.device.quit_gate = false;

    gui.app.connected = false;
    assert_eq!((opening(&mut gui).caret, gui.ui.caret_at()), (None, None), "no session: no box");
    gui.app.connected = true;
    assert!(opening(&mut gui).caret.is_some());
    key(&mut gui, KeyCode::Esc);
    assert_eq!((opening(&mut gui).caret, gui.middle.caret, gui.ui.caret_at()), (None, None, None), "Esc shuts it");
}

/// The cell a pass drew one room's caret in is never noted for another's
/// field: from Files' open filter into Search, whose box opens by itself in
/// the same press; from the box into Files, the filter opened before a frame
/// was drawn; and into the box from a room the cells drew since. Each starts
/// where its own words do. Guards an input method that opens its window where
/// the last room's caret stood.
#[test]
fn a_room_change_lets_the_last_rooms_caret_go() {
    let _en = in_locale("en");
    let (box_start, filter_start, far) = (Position { x: 20, y: 3 }, Position { x: 20, y: 4 }, Position { x: 40, y: 4 });
    let files = |gui: &mut Gui| {
        gui.chrome.forced = Some(FRAME);
        draw_at(gui, 100, 30);
        assert_eq!(gui.middle.face, Some(Room::Files));
        gui.ui.caret_at()
    };
    let mut gui = stage();
    gui.act(Act::Nav(FILES_NAV));
    key(&mut gui, KeyCode::Char('f'));
    assert_eq!(files(&mut gui), Some(filter_start), "Files' open filter");
    middle::caret_after_pass(&mut gui, far);
    assert_eq!(files(&mut gui), Some(far));

    gui.act(Act::Nav(SEARCH_NAV));
    assert!(gui.app.editing_query && !gui.app.filtering, "the box opens by itself");
    opening(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(box_start), "the box's own");
    middle::caret_after_pass(&mut gui, far);

    gui.act(Act::Nav(FILES_NAV));
    key(&mut gui, KeyCode::Char('f'));
    assert_eq!(files(&mut gui), Some(filter_start), "the filter's own");

    gui.act(Act::Nav(SEARCH_NAV));
    opening(&mut gui);
    middle::caret_after_pass(&mut gui, far);
    gui.act(Act::Nav(PLAYLISTS_NAV));
    draw_at(&mut gui, 100, 30);
    assert_eq!((gui.middle.face, gui.middle.caret, gui.ui.caret_at()), (None, None, None), "a room the cells draw");
    gui.act(Act::Nav(SEARCH_NAV));
    opening(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(box_start), "and the box anew");
}
