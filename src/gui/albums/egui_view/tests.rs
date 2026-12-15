//! The walls and the album's page as rooms egui draws, headless: the grid
//! their readers go by, and what the frame's slot lays out and does for them
//! where the cells would draw them. No window stands, so the slot lays out on
//! the opening size's cells; the grid's arithmetic is asked of other windows
//! and scales by itself.

use ratatui::layout::Rect;

use super::super::tests::{Stand, album, artist_gui, every_way_in_reaches_its_card, page_gui, song, stand_gui, stands, wall_gui};
use super::super::{Grid, shape, wall_albums, wall_ref};
use super::*;
use crate::api::types::MoodFilter;
use crate::gui::browse::egui_view::geom;
use crate::gui::browse::egui_view::tests::part;
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{Room, RoomSlot};
use crate::gui::window::panel::Cells;
use crate::gui::{ALBUMS_NAV, Act, Faces, Gui};
use crate::setup::tests::in_locale;
use crate::tui::app::{Effect, Tab};
use crate::tui::worker::{ApiCmd, Event, LibraryData, LibraryNode};

/// A frame of `gui` at `w`×`h` with every face egui's, and what the room's
/// slot laid out in it, the room's face being `face`.
fn slot(gui: &mut Gui, (w, h): (u16, u16), face: Room) -> RoomSlot {
    gui.chrome.forced = Some(FRAME);
    draw_at(gui, w, h);
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert_eq!(mark.face, Some(face));
    mark.room.clone().expect("the room's slot")
}

fn opening(gui: &mut Gui, face: Room) -> RoomSlot {
    slot(gui, (100, 30), face)
}

/// The albums on a frame's page, by name.
fn names(gui: &Gui, slot: &RoomSlot) -> Vec<String> {
    let albums = wall_albums(gui).expect("the wall's list");
    let visible = &slot.wall.as_ref().expect("the wall's page").visible;
    visible.iter().map(|at| albums[*at].name.clone().expect("a name")).collect()
}

/// `data` landed as the answer to what the room on screen asked.
fn land(gui: &mut Gui, data: LibraryData) {
    let node = gui.app.library_stack.here().clone();
    let effects = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data });
    gui.pend(effects);
}

/// The files of the covers `gui` asked for, by name, one for each ask.
fn covers_asked(gui: &Gui) -> Vec<String> {
    let file = |effect: &Effect| match effect {
        Effect::Api(ApiCmd::AlbumArt { file, .. }) => Some(file.clone()),
        _ => None,
    };
    let mut files: Vec<String> = gui.pending.iter().filter_map(file).collect();
    files.sort();
    files
}

/// Where egui draws a wall its page holds the cards of the grid in points:
/// with the queue open and folded, six and ten at the opening size, three and
/// five at the floor, twenty-eight and forty at 1280×800, with no line kept
/// for a strip, one or two. Where the tips line, a pick's banner and the
/// strips' lines leave less than a row of cards, the page is a row shorter:
/// at the opening size with two lines under either of the first two, and
/// with one or two under both; at 1280×800 with two under both. Guards a
/// card drawn over the bar, and a page that turns by more than it shows.
#[test]
fn a_page_holds_as_many_cards_as_stand_whole_over_the_bar() {
    let _en = in_locale("en");
    const SMALL: [(usize, usize); 3] = [(6, 10); 3];
    const WIDE: [(usize, usize); 3] = [(28, 40); 3];
    const FLOOR: [(usize, usize); 3] = [(3, 5); 3];
    // The window in cells, key hints, a pick: the cards with the queue open
    // and folded, by how many strips stand.
    let pages = [
        ((100, 30), false, false, SMALL),
        ((100, 30), true, false, [(6, 10), (6, 10), (3, 5)]),
        ((100, 30), false, true, [(6, 10), (6, 10), (3, 5)]),
        ((100, 30), true, true, [(6, 10), (3, 5), (3, 5)]),
        ((100, 24), false, false, FLOOR),
        ((100, 24), true, false, FLOOR),
        ((100, 24), false, true, FLOOR),
        ((100, 24), true, true, FLOOR),
        ((160, 50), false, false, WIDE),
        ((160, 50), true, false, WIDE),
        ((160, 50), false, true, WIDE),
        ((160, 50), true, true, [(28, 40), (28, 40), (21, 30)]),
    ];
    for (size, hints, pick, cards) in pages {
        for (strips, (open, folded)) in cards.into_iter().enumerate() {
            for (queue, holds) in [(true, open), (false, folded)] {
                let stand = Stand { size, queue, hints, pick, strips };
                let mut gui = stand_gui(stand);
                let slot = slot(&mut gui, size, Room::Wall);
                let page = slot.wall.as_ref().expect("the wall's page");
                assert_eq!((page.grid.capacity(), page.visible.len()), (holds, holds), "{stand:?}");
                assert_eq!(page.pages, 60_usize.div_ceil(holds), "{stand:?}");
            }
        }
    }
}

/// The grid the keys, the presses, the wheel and the letters ask for between
/// two frames is the one egui's last frame laid the page out by, at every
/// size and in every state; where the cells draw the same wall it is theirs,
/// as it is before any frame. Guards one reader on the cells' rows and
/// another on the points', which part under the tips line and two strips.
#[test]
fn the_grid_is_the_points_where_egui_draws_the_wall_and_the_cells_elsewhere() {
    let _en = in_locale("en");
    let mut apart = 0;
    for stand in stands() {
        let mut gui = stand_gui(stand);
        let slot = slot(&mut gui, stand.size, Room::Wall);
        let points = slot.wall.as_ref().expect("the wall's page").grid;
        assert_eq!(super::super::grid(&mut gui), points, "{stand:?}: between frames");
        assert_eq!(grid(&slot.geom, slot.cells.ppp), points, "{stand:?}: of the room as the slot laid it out");

        gui.chrome.forced = Some(Faces { room: false, ..FRAME });
        draw_at(&mut gui, stand.size.0, stand.size.1);
        let cells = shape(&mut gui);
        let cells = Grid { cols: cells.cols, rows: cells.rows };
        assert_eq!(super::super::grid(&mut gui), cells, "{stand:?}: the cells' wall");
        assert!(points.cols == cells.cols && points.rows <= cells.rows, "{stand:?}: {points:?}, the cells' {cells:?}");
        apart += usize::from(points != cells);
    }
    assert!(apart > 0, "a state where the two are not one page");

    let mut gui = stand_gui(Stand { size: (100, 30), queue: true, hints: true, pick: false, strips: 2 });
    (gui.last_width, gui.last_height) = (100, 30);
    gui.chrome.forced = Some(FRAME);
    assert_eq!(super::super::grid(&mut gui), Grid { cols: 3, rows: 2 }, "before any frame, the cells'");
}

/// The room under both strips at 800×480 is exactly two rows of cards tall,
/// and its edges round to whole pixels: it holds both rows at every scale,
/// in the columns of the opening size. Counted without the pixel, a window
/// at 115 or 130 % lost half its cards. In windows whose cells are no whole
/// number of points the page is as many rows as stand over the bar, the last
/// card losing a pixel of the air at its foot at the most, and no row that
/// would fit is left out.
#[test]
fn a_rounding_short_of_a_row_is_a_row_at_every_scale() {
    let window = |px: f32, py: f32, ppp: f32, w: u16, h: u16| {
        let points = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(px / ppp, py / ppp));
        Cells { points, grid: Rect::new(0, 0, w, h), ppp }
    };
    for ppp in [1.0_f32, 1.05, 1.1, 1.15, 1.25, 1.3, 1.4, 1.5, 1.75, 1.8, 1.9, 2.0, 2.25, 2.5, 3.0] {
        let cells = window((800.0 * ppp).round(), (480.0 * ppp).round(), ppp, 100, 30);
        for (open, cols) in [(true, 3), (false, 5)] {
            let at = geom(cells, part(100, 30, false, false, open), 2);
            assert_eq!(grid(&at, ppp), Grid { cols, rows: 2 }, "at {ppp}, queue {open}: {:?}", at.rows);
        }
    }
    let odd = [
        window(1003.0, 487.0, 1.25, 101, 26),
        window(802.0, 389.0, 1.0, 101, 26),
        window(1604.0, 778.0, 2.0, 101, 26),
        window(1203.0, 585.0, 1.5, 101, 26),
        window(1001.0, 601.0, 1.25, 100, 30),
        window(1001.0, 577.0, 1.5, 100, 24),
        window(2000.0, 1117.0, 1.25, 160, 44),
    ];
    for cells in odd {
        for (open, hints, lines) in [(true, false, 0), (false, false, 1), (true, true, 2), (false, true, 0)] {
            let at = geom(cells, part(cells.grid.width, cells.grid.height, hints, false, open), lines);
            let Grid { cols, rows } = grid(&at, cells.ppp);
            let what = format!("{cells:?}, queue {open}, hints {hints}, {lines} lines: {cols} by {rows} in {:?}", at.rows);
            let tall = |rows: usize| rows as f32 * (CARD_H + CARD_GAP) - CARD_GAP;
            let wide = |cols: usize| cols as f32 * (CARD_W + CARD_GAP) - CARD_GAP;
            let pixel = 1.0 / cells.ppp + 0.01;
            assert!(rows == 1 || tall(rows) <= at.rows.height() + pixel, "{what}: the last row over the bar");
            assert!(cols == 1 || wide(cols) <= at.rows.width() + pixel, "{what}: the last column in the room");
            assert!(tall(rows + 1) > at.rows.height() && wide(cols + 1) > at.rows.width(), "{what}: no more would fit");
        }
    }
}

/// On the second page egui shows, what a press on a card opens, what the
/// keyboard's hand holds for `c` and opens by Enter, and where a letter's
/// jump lands it are each the album of that place on the page, in every state
/// a page is laid out in, those where the cells hold another row among them.
/// Guards the album a page's worth away, opened by a key that counted the
/// cells' cards.
#[test]
fn a_press_the_hand_and_a_letter_reach_the_album_egui_shows_in_that_place() {
    let _en = in_locale("en");
    for stand in stands() {
        every_way_in_reaches_its_card(stand_gui(stand), stand, &|gui| {
            let slot = slot(gui, stand.size, Room::Wall);
            names(gui, &slot).into_iter().enumerate().map(|(i, name)| (Act::AlbCell(i), name)).collect()
        });
    }
}

/// The lines a wall keeps for its strips go by a list room's rule (Q-S4-2):
/// one wherever either could stand, on a server that filters by mood or over
/// 25 albums or more, whether a text filter leaves the letters standing or
/// not; two while a mood stands over as many; none on a small wall with no
/// moods, and none on an artist's, however many albums he has. While the list
/// is first asked for the moods' line is kept already. A typed filter moves
/// no card: the grid's top stays where it was.
#[test]
fn a_wall_keeps_a_line_wherever_a_strip_could_stand_and_an_artists_none() {
    let _en = in_locale("en");
    let read = |gui: &mut Gui| {
        let slot = opening(gui, Room::Wall);
        assert_eq!(slot.geom.strips.iter().flatten().count(), slot.strips.lines, "the lines kept");
        assert_eq!(slot.geom.rows.min.y, slot.geom.top + 48.0 + 20.0 * slot.strips.lines as f32, "the cards under them");
        (slot.strips.mood, slot.strips.letters, slot.strips.lines)
    };
    let mut gui = wall_gui(24);
    assert_eq!(read(&mut gui), (false, false, 0), "24 albums");
    gui.app.capabilities.mood_filters = true;
    assert_eq!(read(&mut gui), (false, false, 1), "the moods offered");

    let mut gui = wall_gui(40);
    assert_eq!(read(&mut gui), (false, true, 1), "40 albums");
    gui.app.library.apply_filter("album 0".into());
    assert_eq!(read(&mut gui), (false, false, 1), "ten of them: the letters down, their line kept");
    gui.app.library.apply_filter("no such album".into());
    assert_eq!(read(&mut gui), (false, false, 1), "and none of them");

    for (strips, says) in [(0, (false, false, 0)), (1, (false, true, 1)), (2, (true, true, 2))] {
        let mut gui = stand_gui(Stand { size: (100, 30), queue: true, hints: false, pick: false, strips });
        assert_eq!(read(&mut gui), says, "sixty albums, {strips} strips");
    }

    let mut gui = wall_gui(1);
    gui.app.capabilities.mood_filters = true;
    gui.app.albums = None;
    let slot = opening(&mut gui, Room::Wall);
    assert_eq!((slot.strips.lines, slot.wall.is_none()), (1, true), "its list on its way");
}

/// Where egui draws a wall its slot does what the cells' draw does besides
/// paint, once a frame: the page and the hand are held inside what there is,
/// the page goes on record and asks for its covers once, and another
/// artist's wall starts afresh. The cells' own cover slots are let go, and
/// come back with the cells. With no session it only lays the room out.
/// Guards a wall in egui whose covers are never asked for, or are dropped
/// from the cache while they are on screen.
#[test]
fn a_walls_slot_holds_the_page_asks_for_its_covers_once_and_lets_the_cells_slots_go() {
    let _en = in_locale("en");
    let mut gui = wall_gui(25);
    draw_at(&mut gui, 100, 30);
    assert_eq!(gui.albums.slots.len(), 10, "the cells' wall");
    gui.pending.clear();
    (gui.albums.wall.page, gui.albums.wall.cursor) = (9, 9);

    gui.app.connected = false;
    let left = opening(&mut gui, Room::Wall);
    assert!(left.wall.is_none() && left.window.is_none() && left.strips.lines == 0, "no session: the room alone");
    assert_eq!((gui.albums.wall.page, gui.albums.wall.cursor, covers_asked(&gui).len()), (9, 9, 0));

    gui.app.connected = true;
    let page = opening(&mut gui, Room::Wall).wall.expect("the wall's page");
    assert_eq!((page.page, page.pages, &page.visible[..]), (2, 3, &[20, 21, 22, 23, 24][..]));
    assert_eq!((gui.albums.wall.page, gui.albums.wall.cursor), (2, 4), "held inside the last page");
    let files: Vec<String> = (20..25).map(|i| format!("aa{i}.jpeg")).collect();
    assert!(gui.app.wall_on_view_is(files.iter().map(String::as_str)), "the page on record");
    assert_eq!(covers_asked(&gui), files);
    opening(&mut gui, Room::Wall);
    assert_eq!(covers_asked(&gui).len(), 5, "asked for once");
    assert!(gui.albums.slots.is_empty(), "the cells' slots let go");
    gui.chrome.forced = None;
    draw_at(&mut gui, 100, 30);
    assert_eq!(gui.albums.slots.len(), 10, "and back with the cells");

    let mut gui = artist_gui("Vela", vec![album("One", "Vela", 2019, None); 25]);
    gui.queue_open = false;
    opening(&mut gui, Room::Wall);
    (gui.library.wall.page, gui.library.wall.cursor, gui.library.wall.held) = (2, 3, true);
    assert_eq!(opening(&mut gui, Room::Wall).wall.expect("his page").page, 2, "his own page stands");
    gui.act(Act::LibBack);
    let effects = gui.app.open_library_node(LibraryNode::Artist("Orbit".into()), false);
    gui.pend(effects);
    assert!(opening(&mut gui, Room::Wall).wall.is_none(), "the next one's albums are on their way");
    let wall = &gui.library.wall;
    assert_eq!((wall.of.as_deref(), wall.page, wall.cursor, wall.held), (Some("Orbit"), 0, 0, false), "a wall of his own");
}

/// The open filter's caret is noted on a wall only while line two stands: not
/// while the wall's list is first asked for, when line one is all there is,
/// and from the frame it lands. Noted with no field to stand in, it turned
/// the window's input method on and floated it over the loading words.
#[test]
fn the_filters_caret_is_noted_once_a_walls_list_has_landed() {
    let _en = in_locale("en");
    let mut gui = wall_gui(1);
    gui.act(Act::Nav(ALBUMS_NAV));
    gui.app.albums = None;
    gui.act(Act::BarFilter);
    assert!(gui.app.filtering);
    assert!(opening(&mut gui, Room::Wall).caret.is_none() && gui.ui.caret_at().is_none(), "no field yet");
    land(&mut gui, LibraryData::Albums(vec![album("One", "Vela", 2019, None)]));
    assert_eq!(gui.app.library_stack.here(), &LibraryNode::Albums(MoodFilter::NONE));
    let slot = opening(&mut gui, Room::Wall);
    assert!(slot.caret.is_some() && gui.ui.caret_at().is_some(), "the field stands");
}

/// An album's page is windowed where the cells would draw it, by the whole
/// rows of 20 points its face shows, `..` the first of them, with no line
/// kept for a strip: sixteen at 800×480, the keyboard's song revealed on the
/// last of them and the reveal spent. While the songs are on their way, and
/// for an album with none, there is no window and a reveal waits; a filter
/// that leaves only `..` keeps that row. Windowed by the cells' rows, the
/// song the keyboard went to would stand under the bar.
#[test]
fn an_albums_page_is_windowed_by_the_rows_its_face_shows() {
    let _en = in_locale("en");
    let node = LibraryNode::album("Cassini", Some("Vela".into()));
    let songs = |n: u32| (1..=n).map(|i| song(&format!("Song {i:02}"), "Vela", (None, Some(i)))).collect::<Vec<_>>();
    let mut gui = page_gui(node.clone(), songs(40));
    let slot = opening(&mut gui, Room::Album);
    assert_eq!((slot.strips.lines, slot.geom.fit, slot.window, slot.wall.is_none()), (0, 16, Some((0, 16)), true));

    gui.app.library.state.select(Some(20));
    gui.albums.wall.tracks.pick_up();
    assert_eq!(opening(&mut gui, Room::Album).window, Some((5, 16)), "the song revealed on the last row");
    assert!(!wall_ref(&gui).tracks.reveal, "the reveal spent");

    gui.app.library.apply_filter("nothing like it".into());
    assert_eq!(opening(&mut gui, Room::Album).window, Some((0, 1)), "the way out alone");

    let mut gui = page_gui(node.clone(), Vec::new());
    assert_eq!(opening(&mut gui, Room::Album).window, None, "an album with no song");

    let mut gui = wall_gui(1);
    gui.act(Act::AlbCell(0));
    gui.albums.wall.tracks.reveal = true;
    assert!(gui.app.library.loading);
    assert_eq!(opening(&mut gui, Room::Album).window, None, "its songs on their way");
    assert!(wall_ref(&gui).tracks.reveal, "the reveal waits");
    land(&mut gui, LibraryData::Tracks(songs(40)));
    assert!(opening(&mut gui, Room::Album).window.is_some() && !wall_ref(&gui).tracks.reveal);
}
