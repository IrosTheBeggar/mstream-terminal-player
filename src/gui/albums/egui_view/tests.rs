//! The walls and the album's page as rooms egui draws, headless: the grid
//! their readers go by, and what the frame's slot lays out and does for them
//! where the cells would draw them. No window stands, so the slot lays out on
//! the opening size's cells; the grid's arithmetic is asked of other windows
//! and scales by itself. Then their faces alone, on the rig the browse rooms'
//! share (`browse::egui_view::tests`), handed a view read off a Gui the cells
//! drew.

use std::collections::BTreeSet;

use egui::{PointerButton, Pos2, Rangef, Stroke};
use ratatui::layout::Rect;
use rust_i18n::t;
use serde_json::json;

use super::super::tests::{Stand, album, artist_gui, every_way_in_reaches_its_card, page_gui, song, stand_gui, stands, wall_gui};
use super::super::{Grid, shape, wall_albums, wall_ref};
use super::*;
use crate::api::types::{AlbumCredit, JobMark, MoodFilter, MoodScale, PluginJob, Track};
use crate::gui::browse::egui_view::tests::*;
use crate::gui::browse::egui_view::{Stands, geom};
use crate::gui::keep_doors::{self, tests as copies};
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{self, Room, RoomSlot};
use crate::gui::moods::{self, MoodAct};
use crate::gui::window::ByHand;
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::Pal;
use crate::gui::ytdl_here::SpotWords;
use crate::gui::{ALBUMS_NAV, Faces, Gui, List, RowVerb, discover};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Effect, SonicSide, Tab};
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
/// with one or two under both. At 1280×800 under all of them the rows close
/// up instead, and the four stay. Guards a card drawn over the bar, and a
/// page that turns by more than it shows.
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
        ((160, 50), true, true, WIDE),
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

/// The room under both strips at 800×480 is two rows of cards 16 apart, and
/// its edges round to whole pixels: it holds both rows at every scale, in the
/// columns of the opening size. Where the two fit only closed up and the room
/// is a pixel short of them, at 800×452 under one strip and in the like at
/// 125 and 150 %, they stand all the same: counted without the pixel such a
/// window lost half its cards. In windows whose cells are no whole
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
    for cells in [window(800.0, 452.0, 1.0, 100, 28), window(1000.0, 565.0, 1.25, 100, 28), window(1200.0, 678.0, 1.5, 100, 28)] {
        let at = geom(cells, part(100, 28, false, false, true), 1);
        let short = 2.0 * CARD_H + CLOSE_GAP - at.rows.height();
        assert!(short > 0.1 && short <= 1.0 / cells.ppp + 0.01, "{cells:?}: {short} short");
        assert_eq!(grid(&at, cells.ppp).rows, 2, "{cells:?}: a pixel short of two rows is two");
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
            let tall = |rows: usize| rows as f32 * (CARD_H + CLOSE_GAP) - CLOSE_GAP;
            let wide = |cols: usize| cols as f32 * (CARD_W + CARD_GAP) - CARD_GAP;
            let pixel = 1.0 / cells.ppp + 0.01;
            assert!(rows == 1 || tall(rows) <= at.rows.height() + pixel, "{what}: the last row over the bar");
            assert!(cols == 1 || wide(cols) <= at.rows.width() + pixel, "{what}: the last column in the room");
            assert!(tall(rows + 1) > at.rows.height() && wide(cols + 1) > at.rows.width(), "{what}: no more would fit");
        }
    }
}

/// The rows of cards stand 16 apart where they fit so, and close up, to 8 at
/// the nearest, where that fits one more: then they share the room and the
/// last ends on the bar's top (the owner's 2026-12-15 answer). So a window
/// maximized at 1080p, or on a 3240×2160 screen at 200 %, holds six rows with
/// the letters over them, and 900×600 three, as many as the cells; a second
/// strip still costs each a row. Wherever they stand, the tile of a card and
/// that of the one under it keep off each other. Guards most of a row of air
/// over the bar, a row drawn over it, and a ring whose foot is under the next
/// card's tile.
#[test]
fn a_walls_rows_close_up_where_that_fits_one_more() {
    let window = |px: f32, py: f32, ppp: f32| {
        let points = egui::vec2(px / ppp, py / ppp);
        let grid = Rect::new(0, 0, (points.x / 8.0) as u16, (points.y / 16.0) as u16);
        Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, points), grid, ppp }
    };
    // The rows with no line kept for a strip, one and two, and whether they
    // closed up to stand there.
    let walls = [
        (window(800.0, 480.0, 1.0), [(2, false), (2, false), (2, false)]),
        (window(1920.0, 1017.0, 1.0), [(6, true), (6, true), (5, false)]),
        (window(3240.0, 2034.0, 2.0), [(6, true), (6, true), (5, false)]),
        (window(1920.0, 1017.0, 1.5), [(3, false), (3, false), (3, false)]),
        (window(900.0, 600.0, 1.0), [(3, false), (3, true), (2, false)]),
        (window(1280.0, 720.0, 1.0), [(4, true), (3, false), (3, false)]),
    ];
    for (cells, pages) in walls {
        for (lines, (rows, closed)) in pages.into_iter().enumerate() {
            let at = geom(cells, part(cells.grid.width, cells.grid.height, false, false, true), lines);
            let what = format!("{:?} at {}, {lines} lines: {:?}", cells.points.size(), cells.ppp, at.rows);
            let holds = grid(&at, cells.ppp);
            assert_eq!(holds.rows, rows, "{what}");
            let gap = row_gap(&at, rows);
            assert!(if closed { (8.0..16.0).contains(&gap) } else { near(gap, 16.0) }, "{what}: {gap} apart");
            let pixel = 1.0 / cells.ppp + 0.001;
            let column: Vec<egui::Rect> = (0..rows).map(|row| card(&at, cells.ppp, holds, row * holds.cols)).collect();
            let tile = |row: usize| super::tile(&at, cells.ppp, holds, row * holds.cols);
            for (row, pair) in column.windows(2).enumerate() {
                assert!((pair[1].min.y - pair[0].max.y - gap).abs() <= pixel, "{what}: {pair:?}");
                // Not by a pixel: the ring is no wider at 100 %.
                assert!(tile(row).max.y <= tile(row + 1).min.y, "{what}: one tile over the next");
            }
            let foot = column[rows - 1].max.y;
            assert!(foot <= at.rows.max.y + 0.001, "{what}: the last row over the bar");
            assert!(!closed || foot >= at.rows.max.y - pixel, "{what}: and on its top where they closed up: {foot}");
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

// ── An album's page ────────────────────────────────────────────────────────

impl Face for AlbumFace<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        show_album(ui, self, cx)
    }
}

/// `gui` with every face egui's and the queue open, its frame drawn.
fn shown(mut gui: Gui) -> Gui {
    gui.chrome.forced = Some(FRAME);
    gui.queue_open = true;
    drawn(&mut gui);
    gui
}

/// What the album's page of `gui` draws from, as its frame was last drawn.
fn page(gui: &Gui) -> AlbumFace<'_> {
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Album(view)) => view,
        _ => panic!("an album's page drawn by egui"),
    }
}

/// The album `name` by `credit`, of `year`.
fn node(name: &str, credit: &str, year: Option<i32>) -> LibraryNode {
    LibraryNode::Album { name: name.into(), artist: None, album_artist: AlbumCredit::Known(credit.into()), year, compilation: false }
}

/// `n` of Vela's songs, "Song 01" on, numbered from 1.
fn numbered_songs(n: u32) -> Vec<Track> {
    (1..=n).map(|i| song(&format!("Song {i:02}"), "Vela", (None, Some(i)))).collect()
}

/// Row `k`'s line at 100×30 on a page, which keeps no line for a strip; its
/// box; and a point on its title, clear of its verbs.
fn row(k: usize) -> Rangef {
    let top = 80.0 + 20.0 * k as f32;
    Rangef::new(top, top + 20.0)
}

fn row_box(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, row(k))
}

fn on_row(k: usize) -> Pos2 {
    pos2(LEFT + 60.0, row(k).center())
}

/// What a press on the row of the page's entry `index` does.
fn opens(index: usize) -> Act {
    Act::PaneRow(List::AlbumTracks, index, RowVerb::Open)
}

/// Line one of an album's page stands where the AlbumTracks board puts it:
/// the way back, a chevron and the word for the wall it goes to, one button,
/// dim; the album and its credit 16 after the word's width in the semibold,
/// both in it and in the text colour; the year after them, dim, its figures
/// in the monospace; the count 8 in from the room's right; and all of it on
/// one baseline. Opened from an artist's wall the way back says him, and the
/// credit is not said again. The way back lights, its word in the semibold,
/// with the hand, and moves nothing; a press anywhere on it goes back; a
/// press on the album's words is nobody's; and nothing there has a tooltip.
/// Guards an album that shifts as its way back lights, and an artist said
/// twice on one line.
#[test]
fn an_albums_line_one_is_the_way_back_the_album_its_credit_and_its_year() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let baseline = rig.baseline(ONE);
    let from_the_wall = || shown(page_gui(node("Cassini", "Vela", Some(2019)), numbered_songs(8)));
    let from_vela = || {
        let mut gui = artist_gui("Vela", vec![album("Cassini", "Vela", 2019, None)]);
        gui.act(Act::AlbCell(0));
        land(&mut gui, LibraryData::Tracks(numbered_songs(8)));
        shown(gui)
    };
    for (gui, back, title) in [(from_the_wall(), "Albums", "Cassini \u{2014} Vela"), (from_vela(), "Vela", "Cassini")] {
        let view = page(&gui);
        let shot = rig.rest(&view, AWAY);
        let back_end = AFTER_BACK + rig.width(back, strong(13.0));
        let word = shot.text(back);
        assert!(near(word.rect.min.x, AFTER_BACK) && word.font == body(13.0) && word.ink == pal.dim, "{back}: the way back's word: {word:?}");
        let name = shot.text(title);
        assert!(near(name.rect.min.x, back_end + 16.0) && name.font == strong(13.0) && name.ink == pal.text && !name.cut, "{back}: {name:?}");
        let year = shot.text(" · 2019");
        assert!(near(year.rect.min.x, name.rect.max.x) && year.inks == [pal.dim, pal.dim], "{back}: the year after it, dim: {year:?}");
        assert!(near(year.rect.width(), rig.count_width(" · 2019")), "{back}: its figures in the monospace: {year:?}");
        let count = shot.text("8 items");
        assert!(near(count.rect.max.x, END) && count.font == mono(12.0) && count.ink == pal.dim, "{back}: the count 8 in: {count:?}");
        let on = shot.line(ONE);
        assert!(on.len() == 4 && on.iter().all(|text| near(text.baseline, baseline)), "{back}: on one baseline, and nothing else: {on:?}");

        let button = egui::Rect::from_x_y_ranges(LEFT..=back_end, ONE);
        assert!(shot.spot(&Act::LibBack).is_some_and(|rect| same(rect, button)), "{back}: one button: {:?}", shot.spot(&Act::LibBack));
        for at in [pos2(LEFT + 10.0, ONE.center()), word.rect.center()] {
            let hot = rig.rest(&view, at);
            assert!(hot.hand() && hot.text(back).font == strong(13.0) && hot.text(back).ink == pal.text, "{back}: lit at {at:?}");
            assert!(near(hot.text(title).rect.min.x, name.rect.min.x), "{back}: the album stays");
            rig.dwell();
            assert!(rig.pass(&view, Vec::new()).out.tip.is_none(), "{back}: no tooltip");
            assert_eq!(rig.press(&view, at).presses, [(at, Act::LibBack)], "{back}: back");
        }
        let at = name.rect.center();
        assert!(!rig.rest(&view, at).hand() && rig.press(&view, at).presses.is_empty(), "{back}: nobody's on the album's name");
    }

    // The artist's loose tracks: no credit but the opener's, and no year.
    let singles = shown(page_gui(LibraryNode::album("", Some("Vela".into())), numbered_songs(1)));
    let shot = rig.rest(&page(&singles), AWAY);
    assert!(shot.has("Singles \u{2014} Vela") && shot.line(ONE).len() == 3, "the name-less bucket: {:?}", shot.line(ONE));
}

/// What of a head stands, told the same of either face: its count, its year,
/// its way back's word, and of its credit and its name whether each is whole,
/// cut or gone.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    count: bool,
    year: bool,
    word: bool,
    credit: Option<bool>,
    name: bool,
}

/// `told` without its repeats, side by side.
fn steps(told: impl Iterator<Item = Told>) -> Vec<Told> {
    let mut steps: Vec<Told> = told.collect();
    steps.dedup();
    steps
}

/// As its line narrows a point at a time, an album's head gives its pieces up
/// in the very order the cells' does a cell at a time: the count, the year,
/// the way back to its chevron, the credit cut and then gone, the name cut.
/// Once a credit has gone the line stands as it would with none, the way
/// back, the year and the count back where they fit. An artist the way back
/// names is said beside the album only once the word has gone. What stands is
/// as wide as its room at the most, and nothing is cut while a piece that
/// goes before it stands. Guards a second order in points, in which the year
/// outlives the word, and a line with room to spare that stays without its
/// count.
#[test]
fn an_albums_head_gives_way_in_points_in_the_cells_order() {
    let _en = in_locale("en");
    crate::kit::theme::pin_modern_terminal();
    let rig = Rig::new();
    let long = "The Boukmanflow Collective And Friends Of Theirs";
    // The way back's word, the album, its credit, and whether they are one.
    let heads = [
        ("Albums", "Borrowed Tapes", None, false),
        ("Albums", "Dummy", Some(long), false),
        ("Albums", "The Long Way Round The Harbour At Night", Some("Vela"), false),
        (long, "Borrowed Tapes", Some(long), true),
    ];
    for (back, name, credit, named) in heads {
        let in_cells = (10..=100).rev().map(|width| {
            let head = keep_doors::Head::album_page(width, &format!("◂ {back}"), name, credit, " · 2019", "3 items", 0);
            let plan = keep_doors::fit_album(&head, named);
            let whole = credit.map(|credit| format!(" \u{2014} {credit}"));
            Told { count: plan.count, year: plan.year, word: !plan.short, credit: plan.credit.as_ref().map(|_| plan.credit == whole), name: plan.subject == name }
        });
        let in_points = rig.measure(|ui| {
            let runs = |words: &str| studio::runs_width(ui, &studio::figured(words, &[], body(13.0), mono(12.0), egui::Color32::WHITE));
            let word = studio::width_of(ui, back, strong(13.0));
            let mut told = Vec::new();
            for room in (80..=800).rev() {
                let line = Line {
                    room: room as f32,
                    lead: (24.0 + word + 16.0, 24.0),
                    name,
                    credit,
                    year: runs(" · 2019"),
                    count: runs("3 items") + 16.0,
                    tail: 0.0,
                    spot: 0.0,
                };
                let stands = fit(ui, &line, named);
                let credited = stands.title.len() > name.len();
                if credit.is_some() && !named && !credited {
                    assert_eq!(stands, fit(ui, &Line { credit: None, ..line }, false), "{name} in {room}: as with no credit");
                }
                let Stands { short, title, room: given, year, count, .. } = stands;
                let wide = studio::width_of(ui, &title, strong(13.0));
                let whole = wide <= given;
                let used = if short { 24.0 } else { line.lead.0 } + wide.min(given) + if year { line.year } else { 0.0 } + if count { line.count } else { 0.0 };
                assert!(used <= line.room, "{name} in {room}: {used} used by {title:?}");
                assert!(whole || (short && !year && !count), "{name} in {room}: cut with a piece before it standing: {title:?}");
                told.push(Told { count, year, word: !short, credit: credited.then_some(whole), name: whole || credited });
            }
            told
        });
        // What comes back as a credit goes is each face's own widths' to say.
        let stands = |told: &Told| credit.is_none() || named || told.credit.is_some();
        let (cells, points) = (steps(in_cells.take_while(stands)), steps(in_points.into_iter().take_while(stands)));
        assert_eq!(points, cells, "{back} / {name} / {credit:?}: the points' steps, then the cells'");
        assert!(points.len() >= 4, "{back} / {name} / {credit:?}: {points:?}");
    }
}

/// In the 376 points the open queue leaves the room an album's line one is
/// drawn as it was planned. A long name keeps its line to itself, the way
/// back its chevron, cut with an ellipsis 8 in from the room's right; a long
/// credit is cut there and the name stands; with no room for a credit at all
/// it goes, and the word, the year and the count come back. A name, a credit
/// and an artist on the way back with a line break in them are one line, and
/// names in kana or hanzi stand on the line's baseline. Guards a line planned
/// in one face and drawn in another, and a name that runs into the queue.
#[test]
fn an_albums_line_one_is_drawn_as_it_gives_way() {
    let _en = in_locale("en");
    let (mut rig, ruler) = (Rig::new(), Rig::new());
    let words = |shot: &Shot| shot.line(ONE).into_iter().map(|text| text.words).collect::<Vec<_>>();
    let mut head = |name: &str, credit: &str, says: &[&str]| -> Vec<Drawn> {
        let gui = shown(page_gui(node(name, credit, Some(2019)), numbered_songs(3)));
        let shot = rig.rest(&page(&gui), AWAY);
        assert_eq!(words(&shot), says, "{name:?} by {credit:?}");
        whole_or_cut(&shot, egui::Rect::from_min_max(pos2(LEFT, ONE.min), pos2(512.0, 400.0)), name);
        shot.line(ONE)
    };
    let name = "The Long Way Round The Harbour At Night And Back Again By Morning";
    let on = head(name, "Vela", &[name]);
    assert!(on[0].cut && near(on[0].rect.min.x, AFTER_BACK) && near(on[0].wrap, (END - AFTER_BACK).floor()), "{on:?}");
    let long = "The Boukmanflow Collective And All Of Their Friends From Home";
    let both = format!("Cassini \u{2014} {long}");
    let on = head("Cassini", long, &[&both]);
    assert!(on[0].cut && near(on[0].rect.min.x, AFTER_BACK) && on[0].rect.max.x <= END + 0.01, "{on:?}");
    // A name that leaves the credit a hair less than the 96 points it is cut
    // to at the least: it goes, and the word is back, and the year if it
    // fits after it.
    let least = END - AFTER_BACK - ruler.width(" \u{2014} ", strong(13.0)) - 96.0;
    let mut name = String::from("The Harbour ");
    while ruler.width(&name, strong(13.0)) <= least {
        name.push('i');
    }
    let word = AFTER_BACK + ruler.width("Albums", strong(13.0)) + 16.0;
    let year = word + ruler.width(&name, strong(13.0)) + ruler.count_width(" · 2019") <= END;
    let back = ["Albums", &name, " · 2019"];
    let on = head(&name, long, &back[..2 + usize::from(year)]);
    assert!(on.iter().all(|text| !text.cut && text.rect.max.x <= END), "the credit gone, its room given back: {on:?}");
    head("Cas\nsini", "Ve\tla", &["Albums", "Cassini \u{2014} Vela", " · 2019", "3 items"]);

    let mut gui = artist_gui("Ve\nla", vec![album("Cassini", "Vela", 2019, None)]);
    gui.act(Act::AlbCell(0));
    land(&mut gui, LibraryData::Tracks(numbered_songs(3)));
    assert_eq!(words(&rig.rest(&page(&shown(gui)), AWAY))[0], "Vela", "the artist on the way back on one line");

    let baseline = rig.baseline(ONE);
    for script in ["日本語の歌", "中文歌曲"] {
        if !rig.ruler.fonts_mut(|fonts| fonts.has_glyphs(&strong(13.0), script)) {
            continue;
        }
        let gui = shown(page_gui(node(&format!("{script} Vela"), "Vela", Some(2019)), numbered_songs(3)));
        let shot = rig.rest(&page(&gui), AWAY);
        assert!(shot.line(ONE).len() == 4 && shot.line(ONE).iter().all(|text| near(text.baseline, baseline)), "{script}: {:?}", shot.line(ONE));
    }
}

/// On an album's page each song is its number, its title and its length: the
/// number dim in the monospace, at the right of a column as wide as the
/// album's widest that starts where names do, the title 8 after it, all on
/// the row's baseline. A song of another artist's says him after its title,
/// dim in the regular; the album's own says nobody. `..` leads, dim, where
/// names start. The playing song's triangle and title are in the ok green,
/// and under the pointer or the cursor a title is in the text colour's
/// semibold, while the number and the artist keep their ink and their place.
/// Typing a filter moves no title. An album whose songs have no number, and
/// an artist's loose tracks, have no column. Guards a column that jumps as a
/// filter hides the tenth song, and an artist that slides as his row lights.
#[test]
fn an_albums_songs_stand_by_their_numbers_and_name_another_artist() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let column = rig.width("10", mono(12.0));
    let number_end = AFTER_BACK + column;
    let title_at = number_end + 8.0;
    let mut songs = numbered_songs(10);
    songs[2] = song("Song 03", "Orbit", (None, Some(3)));
    songs[4] = song("Song 05", "Vela", (None, None));
    let mut gui = page_gui(node("Cassini", "Vela", None), songs);
    gui.app.now_playing = Some(gui.app.library.entries.iter().find_map(|entry| match entry {
        crate::tui::app::Entry::Track { track, .. } if track.title_or_file() == "Song 04" => Some((**track).clone()),
        _ => None,
    }).expect("the fourth song"));
    let mut gui = shown(gui);

    let says = |shot: &Shot, k: usize| shot.line(row(k)).into_iter().map(|text| text.words).collect::<Vec<_>>();
    let at_rest = rig.rest(&page(&gui), AWAY);
    let out = at_rest.text("..");
    assert!(row(0).contains(out.rect.center().y) && near(out.rect.min.x, AFTER_BACK) && out.ink == pal.dim, "`..` first: {out:?}");
    assert_eq!(says(&at_rest, 1), ["1", "Song 01", "0:08"]);
    assert_eq!(says(&at_rest, 3), ["3", "Song 03", " · Orbit", "0:08"], "another's");
    assert_eq!(says(&at_rest, 5), ["Song 05", "0:08"], "a song with no number");
    assert_eq!(says(&at_rest, 10), ["10", "Song 10", "0:08"]);
    for k in 1..=10 {
        let on = at_rest.line(row(k));
        let baseline = rig.baseline(row(k));
        assert!(on.iter().all(|text| near(text.baseline, baseline)), "row {k} on one baseline: {on:?}");
        let title = on.iter().find(|text| text.words.starts_with("Song")).expect("its title");
        assert!(near(title.rect.min.x, title_at), "row {k}: its title 8 after the column: {title:?}");
        if let Some(number) = on.iter().find(|text| text.words.parse::<u32>().is_ok()) {
            assert!(near(number.rect.max.x, number_end) && number.font == mono(12.0) && number.ink == pal.dim, "row {k}: {number:?}");
        }
    }
    let playing = at_rest.text("Song 04");
    assert!(playing.font == strong(13.0) && playing.ink == pal.ok, "the playing one: {playing:?}");
    let artist = at_rest.text(" · Orbit");
    assert!(artist.font == body(13.0) && artist.ink == pal.dim, "{artist:?}");
    assert!(near(artist.rect.min.x, title_at + rig.width("Song 03", strong(13.0)).max(rig.width("Song 03", body(13.0)))), "{artist:?}");

    // Lit, under the pointer and then under the cursor: the title alone.
    let hot = rig.rest(&page(&gui), on_row(3));
    assert_eq!(hot.fills(pal.raised), [row_box(3)], "raised");
    gui.app.library.state.select(Some(3));
    gui.albums.wall.tracks.held = true;
    drawn(&mut gui);
    let held = rig.rest(&page(&gui), AWAY);
    assert_eq!(held.outlined(Stroke::new(1.0, pal.accent)), [row_box(3)], "ringed");
    for (what, shot) in [("under the pointer", &hot), ("under the cursor", &held)] {
        let title = shot.text("Song 03");
        assert!(title.font == strong(13.0) && title.ink == pal.text && near(title.rect.min.x, title_at), "{what}: {title:?}");
        for words in ["3", " · Orbit"] {
            let (was, is) = (at_rest.text(words), shot.text(words));
            assert!(same(was.rect, is.rect) && (was.ink, was.font) == (is.ink, is.font.clone()), "{what}: {words:?} as it was: {is:?}");
        }
    }
    gui.albums.wall.tracks.held = false;

    gui.app.library.apply_filter("song 0".into());
    drawn(&mut gui);
    let narrowed = rig.rest(&page(&gui), AWAY);
    assert!(!narrowed.has("Song 10") && near(narrowed.text("Song 01").rect.min.x, title_at), "the tenth hidden, the titles stay");
    gui.app.library.apply_filter("orbit".into());
    drawn(&mut gui);
    assert_eq!(says(&rig.rest(&page(&gui), AWAY), 1), ["3", "Song 03", " · Orbit", "0:08"], "found by the artist");

    let bare = shown(page_gui(node("Cassini", "Vela", None), vec![song("Song 01", "Orbit", (None, None))]));
    let singles = shown(page_gui(LibraryNode::album("", Some("Vela".into())), vec![song("Song 01", "Orbit", (None, Some(7)))]));
    for (what, gui) in [("no number on the album", bare), ("loose tracks", singles)] {
        let shot = rig.rest(&page(&gui), AWAY);
        assert_eq!(says(&shot, 1), ["Song 01", " · Orbit", "0:08"], "{what}");
        assert!(near(shot.text("Song 01").rect.min.x, AFTER_BACK), "{what}: no column");
    }
}

/// A song's title and the artist after it keep the room a name keeps: they
/// end 8 short of the longest length at rest and 8 short of the verbs under
/// the pointer. A long artist is cut there with an ellipsis; a title that
/// leaves him no room is cut itself, and the mark after it says there is
/// more, even where the title alone would just have stood whole. Guards an
/// artist dropped without a mark, and one drawn over the length or under the
/// verbs.
#[test]
fn a_title_and_its_artist_are_cut_together_in_a_names_room() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let title_at = AFTER_BACK + rig.width("1", mono(12.0)) + 8.0;
    let at_rest = ROWS_END - 8.0 - rig.width("99:59", mono(12.0)) - 8.0;
    let under_verbs = 408.0 - 8.0;
    let artist = "The Boukmanflow Collective And All Of Their Friends From Home";
    let long = "The Long Way Round The Harbour At Night And Back Again By Morning";
    // A title as wide as the room at rest within a few points.
    let mut just = String::from("W");
    while rig.width(&format!("{just}i"), body(13.0)) < (at_rest - title_at).floor() - 2.0 {
        just.push('i');
    }
    let songs = vec![song("Short", artist, (None, Some(1))), song(long, "Orbit", (None, Some(2))), song(&just, "Orbit", (None, Some(3)))];
    let gui = shown(page_gui(node("Cassini", "Vela", None), songs));
    for (k, title) in [(1, "Short"), (2, long), (3, &just)] {
        for (at, end) in [(AWAY, at_rest), (on_row(k), under_verbs)] {
            let shot = rig.rest(&page(&gui), at);
            let on = shot.line(row(k));
            let words: Vec<&Drawn> = on.iter().filter(|text| text.font.size == 13.0).collect();
            let what = format!("{title:?} with the pointer at {at:?}: {words:?}");
            let last = words.last().expect("its title");
            assert!(last.cut && last.rect.max.x <= end + 0.01 && end - last.rect.max.x < 20.0, "cut in its room, to {end}: {what}");
            let whole = title == "Short";
            assert_eq!((words.len(), words[0].words.starts_with(title), words[0].cut), (1 + usize::from(whole), true, !whole), "{what}");
        }
    }
}

/// An album's page answers as Files does, on its own list: a press on a row
/// opens it, on `..` too; a song's four verbs stand under the pointer, with
/// no pick armed, each for its own entry; a right press opens its sheet, and
/// on `..` none. A press goes to the song the last pass drew where the view
/// scrolled since, and to nothing where another album, its songs the same,
/// came to stand there. Guards a verb that plays the song beside, and a press
/// aimed at one album that plays another.
#[test]
fn an_albums_rows_answer_for_the_song_that_was_on_screen() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let mut gui = shown(page_gui(node("Cassini", "Vela", None), numbered_songs(40)));
    let on_verb = |k: usize, j: usize| pos2(418.0 + 24.0 * j as f32, row(k).center());
    for (k, context) in [(0, None), (2, Some(Act::More(Tab::Library, 2)))] {
        assert_eq!(rig.press(&page(&gui), on_row(k)).presses, [(on_row(k), opens(k))], "row {k}");
        let _ = rig.rest(&page(&gui), on_row(k));
        let shot = rig.pass(&page(&gui), vec![right(on_row(k), true)]);
        assert_eq!(shot.contexts, context.map(|act| (on_row(k), act)).into_iter().collect::<Vec<_>>(), "row {k}'s sheet");
        let _ = rig.pass(&page(&gui), vec![right(on_row(k), false)]);
    }
    let verb = |verb| Act::PaneRow(List::AlbumTracks, 2, verb);
    for (j, act) in [verb(RowVerb::Now), verb(RowVerb::Next), verb(RowVerb::Queue), Act::More(Tab::Library, 2)].into_iter().enumerate() {
        assert_eq!(rig.press(&page(&gui), on_verb(2, j)).presses, [(on_verb(2, j), act)], "verb {j}");
    }
    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    drawn(&mut gui);
    let picked = rig.press(&page(&gui), on_verb(2, 2)).presses;
    assert!(matches!(picked[..], [(_, Act::PaneRow(List::AlbumTracks, _, RowVerb::Open))]), "under a pick a row is picked, no verb: {picked:?}");
    gui.app.capture = None;

    // Between the pass that drew a row and the one that hears its press.
    let across = |gui: &mut Gui, change: &dyn Fn(&mut Gui)| {
        let mut rig = Rig::new();
        drawn(gui);
        let _ = rig.rest(&page(gui), on_row(2));
        change(gui);
        drawn(gui);
        rig.pass(&page(gui), vec![pressed_with(on_row(2), PointerButton::Primary, true)]).presses
    };
    assert_eq!(across(&mut gui, &|gui| gui.albums.wall.tracks.scroll = 5), [(on_row(2), opens(2))], "scrolled: the song that was there");
    gui.albums.wall.tracks.scroll = 0;
    let other = |gui: &mut Gui| {
        gui.act(Act::LibBack);
        let effects = gui.app.open_library_node(node("Dummy", "Vela", None), false);
        gui.pend(effects);
        land(gui, LibraryData::Tracks(numbered_songs(40)));
    };
    assert_eq!(across(&mut gui, &other), [], "another album: lost");
}

/// While an album's songs are on their way its page says so in the searching
/// shape on the first row's line, and counts nothing; one that holds no song
/// says "Nothing here yet" there alone, dim, with no `..` row, for the way
/// back is on line one; and a filter that matches none leaves `..` with the
/// empty words on the row under it. Line one and line two stand over each,
/// the whole-list verbs over songs alone. Guards "0 items" over an album
/// still on its way, and a lone `..` read as an album.
#[test]
fn an_albums_page_says_why_it_has_no_song_to_show() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let under = |shot: &Shot| shot.texts().into_iter().filter(|text| text.rect.center().y > row(0).min).collect::<Vec<_>>();
    let mut gui = wall_gui(1);
    gui.act(Act::AlbCell(0));
    let mut gui = shown(gui);
    assert!(gui.app.library.loading);
    let shot = rig.rest(&page(&gui), AWAY);
    let [said] = &under(&shot)[..] else { panic!("one line under the head: {:?}", under(&shot)) };
    assert!(said.words == t!("busy.listing") && said.ink == pal.accent && near(said.rect.min.x, LEFT + 78.0) && near(said.baseline, rig.baseline(row(0))), "{said:?}");
    assert!(shot.has("Album 00 \u{2014} Artist 00") && shot.has(" · 2000"), "its name, its credit and its year stand: {:?}", shot.line(ONE));
    assert!(!shot.line(ONE).iter().any(|text| text.words.contains("item")), "no count: {:?}", shot.line(ONE));
    assert!(shot.spot(&Act::BarFilter).is_some() && shot.spot(&Act::BarPlay).is_none(), "line two, the filter alone");

    land(&mut gui, LibraryData::Tracks(Vec::new()));
    drawn(&mut gui);
    let shot = rig.rest(&page(&gui), AWAY);
    let [said] = &under(&shot)[..] else { panic!("one line under the head: {:?}", under(&shot)) };
    assert!(said.words == t!("gui.lib.empty") && said.ink == pal.dim && near(said.rect.min.x, LEFT) && near(said.baseline, rig.baseline(row(0))), "{said:?}");
    assert!(shot.has("0 items") && shot.spot(&opens(0)).is_none(), "no row");

    let mut gui = shown(page_gui(node("Cassini", "Vela", None), numbered_songs(3)));
    assert!(rig.rest(&page(&gui), AWAY).spot(&Act::BarPlay).is_some(), "an album to play whole");
    gui.app.library.apply_filter("zzz".into());
    drawn(&mut gui);
    let shot = rig.rest(&page(&gui), AWAY);
    let said: Vec<(String, f32)> = under(&shot).into_iter().map(|text| (text.words, text.baseline)).collect();
    let wants = [("..".to_string(), rig.baseline(row(0))), (t!("gui.files.empty").to_string(), rig.baseline(row(1)))];
    assert!(said.len() == 2 && said.iter().zip(&wants).all(|(said, want)| said.0 == want.0 && near(said.1, want.1)), "{said:?}");
    assert!(shot.has("0 of 3") && shot.spot(&opens(0)).is_some(), "{:?}", shot.line(ONE));
}

// ── An album's page on a peer ──────────────────────────────────────────────

/// What `up` brings on a peer's session, drawn by egui with the queue open,
/// the copies it looks up answered from `jobs`.
fn peers(up: &dyn Fn(&mut Gui), jobs: &[PluginJob]) -> Gui {
    let mut gui = copies::peer_gui();
    up(&mut gui);
    let mut gui = shown(gui);
    copies::land_lookups(&mut gui, jobs);
    drawn(&mut gui);
    gui
}

/// The page of Boukmanflow's Borrowed Tapes, its three songs landed.
fn borrowed(gui: &mut Gui) {
    copies::album_page(gui, copies::tapes_node(AlbumCredit::Known("Boukmanflow".into())), copies::tapes(Some("Boukmanflow")));
}

/// The key of that album's copies.
const BORROWED: &str = "album:boukmanflow|borrowed tapes";

/// The copy under `key` of a whole album or of all of an artist's, as its
/// `scope` says, standing at `mark`.
fn copy(mark: JobMark, scope: &str, key: &str) -> PluginJob {
    let mut job = copies::folder_job(mark);
    (job.key, job.params.scope) = (Some(key.into()), Some(scope.into()));
    job
}

/// How a state is said in English where egui says it, `word` its own, in what
/// ink, and how far in after its check: "! " before the three troubles in the
/// gold, a check before the two that came through.
fn said_of(mark: JobMark, word: &str, pal: &Pal) -> (String, egui::Color32, f32) {
    match mark {
        JobMark::Copying => (word.into(), pal.accent, 0.0),
        JobMark::Kept => (word.into(), pal.ok, 16.0),
        JobMark::Yours => (word.into(), pal.dim, 16.0),
        JobMark::Failed | JobMark::Stopped | JobMark::Refused => (format!("! {word}"), pal.gold, 0.0),
        JobMark::Waiting | JobMark::Stopping | JobMark::Cancelled => (word.into(), pal.dim, 0.0),
    }
}

/// A page's spot as Keep a copy hands it to the face, drawn and a button: the
/// word, or the state `mark`.
fn keeps(mark: Option<JobMark>) -> SpotWords {
    let spot = keep_doors::PageSpot { cells: 0, planned: Some(keep_doors::Spot { mark, live: true }), shown: true };
    keep_doors::spot_words(&spot).expect("a page with a spot").0
}

/// The words on line one, from the left.
fn line_one(shot: &Shot) -> Vec<String> {
    shot.line(ONE).into_iter().map(|text| text.words).collect()
}

/// On a peer's album Keep a copy's word stands 24 after the year, in the
/// accent, or in its place how the album's own copy stands: in its token, a
/// trouble behind its "! ", kept and yours led by the kit's check. A copy that
/// was cancelled leaves the word. Either is one button on the line's baseline,
/// and a press on it is Keep a copy's. While a song is held the word goes and
/// a state stays, and nothing else on the line moves. In a room wide enough
/// for all of it in any face. Guards a page that says nothing of its copy, one
/// that says it of a row's, and a line that closes up as a song is picked up.
#[test]
fn a_peers_album_says_keep_a_copy_or_how_its_copy_stands_after_its_year() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::sized(160, 30, true);
    let baseline = rig.baseline(ONE);
    for state in std::iter::once(None).chain(copies::MARKS.map(Some)) {
        let jobs: Vec<PluginJob> = state.map(|(mark, _)| copy(mark, "album", BORROWED)).into_iter().collect();
        let mut gui = peers(&borrowed, &jobs);
        let state = state.filter(|(mark, _)| *mark != JobMark::Cancelled);
        let (said, ink, indent) = state.map_or_else(|| ("keep a copy".into(), pal.accent, 0.0), |(mark, word)| said_of(mark, word, &pal));
        let rest = rig.rest(&page(&gui), AWAY);
        assert_eq!(line_one(&rest), ["Albums", "Borrowed Tapes \u{2014} Boukmanflow", " · 2019", said.as_str(), "3 items"], "{said}");
        let (year, word) = (rest.text(" · 2019"), rest.text(&said));
        let own = rest.spot(&Act::KeepWord).unwrap_or_else(|| panic!("{said}: a button"));
        assert!(near(own.min.x, year.rect.max.x + 24.0) && near(word.rect.min.x, own.min.x + indent), "{said}: 24 after the year: {own:?}, {word:?}, {year:?}");
        assert!(word.ink == ink && word.font == body(13.0) && !word.cut && near(word.baseline, baseline), "{said}: {word:?}");
        let check = rest.inked_in(egui::Rect::from_x_y_ranges(own.min.x..=own.min.x + 10.0, ONE));
        let inks: Vec<egui::Color32> = check.iter().map(|(.., ink)| *ink).collect();
        assert_eq!(inks, if indent > 0.0 { vec![ink] } else { Vec::new() }, "{said}: its check: {check:?}");
        assert_eq!(rig.press(&page(&gui), own.center()).presses, [(own.center(), Act::KeepWord)], "{said}: its press");

        gui.app.library.state.select(Some(1));
        gui.albums.wall.tracks.held = true;
        drawn(&mut gui);
        let held = rig.rest(&page(&gui), AWAY);
        let others = |shot: &Shot| shot.line(ONE).into_iter().filter(|text| text.words != said).map(|text| (text.words, text.rect)).collect::<Vec<_>>();
        assert_eq!(held.has(&said), state.is_some(), "{said}: with a song held");
        assert_eq!(others(&held), others(&rest), "{said}: and the rest of the line where it was");
    }
}

/// A peer's album has no word before its credit is known, for Keep a copy
/// could not name the album: while it is asked the line is the way back, the
/// name and the year, and with the answer the credit and the word are there.
/// The artist's loose tracks, and an album whose songs are credited apart, have
/// none. Guards a word whose press would open nothing.
#[test]
fn a_peers_album_has_no_word_before_its_credit_is_known() {
    let _en = in_locale("en");
    let mut rig = Rig::sized(160, 30, true);
    let mut gui = peers(&|gui| copies::album_page(gui, copies::tapes_node(AlbumCredit::Unknown), copies::tapes(None)), &[]);
    let asked = |effect: &Effect| match effect {
        Effect::Api(ApiCmd::AlbumCredit { seq, generation, .. }) => Some((*seq, *generation)),
        _ => None,
    };
    let (seq, generation) = gui.pending.iter().find_map(asked).expect("its credit asked");
    assert_eq!(line_one(&rig.rest(&page(&gui), AWAY)), ["Albums", "Borrowed Tapes", " · 2019", "3 items"], "while it is asked");
    assert_eq!(page(&gui).spot, None);

    let rows = copies::bouk_wall().iter().map(Album::as_row).collect();
    let effects = gui.app.apply_event(Event::AlbumCredit { seq, generation, rows: Some(rows), refused: None });
    gui.pend(effects);
    drawn(&mut gui);
    let known = rig.rest(&page(&gui), AWAY);
    assert_eq!(line_one(&known), ["Albums", "Borrowed Tapes \u{2014} Boukmanflow", " · 2019", "keep a copy", "3 items"], "once it is known");
    assert!(known.spot(&Act::KeepWord).is_some());

    let split = LibraryNode::Album {
        name: "Split Series".into(),
        artist: None,
        album_artist: AlbumCredit::Disagree(vec!["ALM".into(), "Boukmanflow".into()]),
        year: Some(2022),
        compilation: false,
    };
    for (node, title) in [(LibraryNode::album("", None), "Singles"), (split, "Split Series \u{2014} ALM, Boukmanflow")] {
        let gui = peers(&|gui| copies::album_page(gui, node.clone(), copies::tapes(None)), &[]);
        let shot = rig.rest(&page(&gui), AWAY);
        assert!(shot.has(title) && !shot.has("keep a copy") && shot.spot(&Act::KeepWord).is_none(), "{title}: {:?}", line_one(&shot));
    }
}

/// The songs of a peer's album lead with how their copies stand, what the
/// album's copy did with each: copied, already here, or failed; `..` leads with
/// nothing. Each mark is in its token, and after the dwell says its word
/// alone, with no glyph and no "! ". A press on it opens the song's row, as one
/// on its title does. On your own server the same page asks nothing of the
/// copies, and has neither a mark nor the word. Guards marks a row too high
/// under `..`, a mark that takes its row's press, and Keep a copy offered of
/// what is yours.
#[test]
fn a_peers_songs_lead_with_their_copies_marks_and_say_them_in_words() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let from = |k: usize| copies::tapes(Some("Boukmanflow"))[k].filepath.clone();
    let account = json!({ "scope": "album", "stopped": null, "songs": { "total": 3,
        "copied": [{ "from": from(0), "filepath": "copies/a.mp3" }],
        "skipped": [{ "from": from(1), "why": "owned", "at": "music/b.mp3" }],
        "failed": [{ "from": from(2) }] } });
    let gui = peers(&borrowed, &[copies::job(50, BORROWED, Some("album"), "done", 1, account)]);
    let Body::Rows(rows) = page(&gui).body else { panic!("its rows") };
    assert_eq!(rows.marks, [None, Some(JobMark::Kept), Some(JobMark::Yours), Some(JobMark::Failed)]);

    let mut rig = Rig::new();
    let lead = |k: usize| egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, row(k));
    let rest = rig.rest(&page(&gui), AWAY);
    assert!(rest.inked_in(lead(0)).is_empty(), "`..` has none");
    for (k, words, ink) in [(1, "kept", pal.ok), (2, "yours", pal.dim), (3, "failed", pal.gold)] {
        let mark = rest.inked_in(lead(k));
        assert!(!mark.is_empty() && mark.iter().all(|(.., own)| *own == ink), "{words}: {mark:?}");
        let at = lead(k).center();
        let _ = rig.rest(&page(&gui), at);
        rig.dwell();
        assert_eq!(rig.pass(&page(&gui), Vec::new()).tip().as_deref(), Some(words), "its tooltip");
        assert_eq!(rig.press(&page(&gui), at).presses, [(at, opens(k))], "{words}: the row's press");
    }

    let mut own = copies::own_gui();
    borrowed(&mut own);
    let mut own = shown(own);
    assert!(copies::land_lookups(&mut own, &[]).is_empty(), "nothing asked");
    let view = page(&own);
    assert!(view.spot.is_none() && matches!(&view.body, Body::Rows(rows) if rows.marks.is_empty()), "your own");
    assert!(!rig.rest(&view, AWAY).has("keep a copy"));
}

/// That how a page's own copy stands moves nothing on its line one, in the
/// language up: with each state in the word's place the rest of the line, as
/// `draw` lays it out for a spot, is what it was with the word, each piece
/// where it was, and the state starts where the word did, though it be the
/// wider; the room a column narrower at a time, from one that holds the whole
/// line to one that holds little of it. What stood on the way: the spot or
/// not, and how many pieces beside it.
fn holds_still<F: Face>(rig: &mut Rig, what: &str, draw: &dyn Fn(HeadSpot) -> F) -> BTreeSet<(bool, usize)> {
    let word = keeps(None);
    let tick = |spot: &SpotWords| if spot.ticked { 16.0 } else { 0.0 };
    let marks = copies::MARKS.into_iter().map(|(mark, _)| mark).filter(|mark| *mark != JobMark::Cancelled);
    let states: Vec<SpotWords> = marks.map(|mark| keeps(Some(mark))).collect();
    let mut stood = BTreeSet::new();
    for width in (30..=90).rev() {
        rig.part.width = width;
        // The line without its spot, and where that starts, its check's room
        // and all.
        let mut line = |spot: &SpotWords| {
            let shot = rig.pass(&draw(HeadSpot::keep(None, (spot.clone(), true))), Vec::new());
            let (own, rest): (Vec<Drawn>, Vec<Drawn>) = shot.line(ONE).into_iter().partition(|text| text.words == spot.words);
            let rest: Vec<_> = rest.into_iter().map(|text| (text.words, text.rect, text.cut)).collect();
            (own.first().map(|text| text.rect.min.x - tick(spot)), rest)
        };
        let (from, with) = line(&word);
        for spot in &states {
            let (at, rest) = line(spot);
            assert_eq!(rest, with, "{what}, {width} columns, {:?}: the rest of the line", spot.words);
            let there = match (at, from) {
                (Some(at), Some(from)) => near(at, from),
                (at, from) => at == from,
            };
            assert!(there, "{what}, {width} columns, {:?}: from {at:?}, the word from {from:?}", spot.words);
        }
        stood.insert((from.is_some(), with.len()));
    }
    stood
}

/// As a copy of an album waits, comes over and is kept, its page's line one
/// stands as it did with the word, in every language and however little of it
/// there is room for ([`holds_still`]). Guards the way back's word and the
/// year coming back as a copy starts, and going again as it is let go, with no
/// press.
#[test]
fn a_copy_that_starts_and_is_kept_leaves_an_albums_line_one_where_the_word_had_it() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let mut rig = Rig::sized(160, 30, true);
    let gui = peers(&borrowed, &[]);
    let stood = holds_still(&mut rig, locale, &|spot| AlbumFace { spot: Some(spot), body: Body::Listing, ..page(&gui) });
    assert!(stood.len() >= 4, "{locale}: the pieces beside the word gave way: {stood:?}");
}

// ── A wall ─────────────────────────────────────────────────────────────────

impl Face for WallFace<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        show_wall(ui, self, cx, None)
    }
}

/// What the wall of `gui` draws from, as its frame was last drawn.
fn wall_of(gui: &Gui) -> WallFace<'_> {
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Wall(view)) => view,
        _ => panic!("a wall drawn by egui"),
    }
}

/// A wall with line one's `head` and nothing under it, built by hand.
fn headed(head: WallHead) -> WallFace {
    WallFace { head: Some(head), controls: None, lines: 0, mood: None, letters: None, body: WallBody::Empty("".into()) }
}

/// The room's right edge at 100 columns, the queue open and folded.
const RIGHT: [(bool, f32); 2] = [(true, 512.0), (false, 776.0)];
/// The Filters' opener's press.
const FILTERS: Act = Act::Mood(MoodAct::Open { key: false });
/// The first line kept for a strip at 100×30, and the second under it.
const FIRST: Rangef = Rangef { min: 80.0, max: 100.0 };
const SECOND: Rangef = Rangef { min: 100.0, max: 120.0 };

/// The Albums room's line one stands where the Albums board puts it, with the
/// queue open and folded: the name in the semibold at the room's left; the
/// count 16 after it, dim, its figures in the monospace; the Filters' opener
/// ending 116 in from the room's right; and the pager ending 8 in, two
/// chevrons in 20 points each, 4 from the page's words between them, all on
/// one baseline. An arrow with a page that way is in the accent, and lights
/// in the text colour with the hand and no fill; a press turns that way. At
/// an end it is dim and senses nothing. Nothing has a tooltip. The words'
/// room is the widest page's, so nothing moves as the ninth page turns to the
/// tenth. Guards an arrow that slides from under the hand pressing it.
#[test]
fn the_albums_line_one_is_its_name_its_count_the_opener_and_the_pager() {
    let _en = in_locale("en");
    let pal = Pal::now();
    for (open, right) in RIGHT {
        let what = format!("queue open {open}");
        let mut rig = Rig::sized(100, 30, open);
        let mut gui = shown(wall_gui(142));
        gui.app.capabilities.mood_filters = true;
        gui.queue_open = open;
        let pages = if open { 24 } else { 15 };
        let mut at_page = |rig: &mut Rig, page: usize| {
            gui.albums.wall.page = page - 1;
            drawn(&mut gui);
            let shot = rig.rest(&wall_of(&gui), AWAY);
            assert!(shot.has(&format!("{page}/{pages}")), "{what}: page {page}: {:?}", shot.line(ONE));
            shot
        };
        let shot = at_page(&mut rig, 2);
        let baseline = rig.baseline(ONE);
        let (name, count, word) = (shot.text("Albums"), shot.text("142 albums"), shot.text("mood"));
        assert!(near(name.rect.min.x, LEFT) && name.font == strong(13.0) && name.ink == pal.text, "{what}: {name:?}");
        assert!(near(count.rect.min.x, LEFT + rig.width("Albums", strong(13.0)) + 16.0), "{what}: 16 after the name: {count:?}");
        assert!(count.font == mono(12.0) && count.inks == [pal.dim, pal.dim] && near(count.rect.width(), rig.count_width("142 albums")), "{what}: {count:?}");
        let label = shot.text(&format!("2/{pages}"));
        let forward = egui::Rect::from_x_y_ranges(right - 28.0..=right - 8.0, ONE);
        let back_end = forward.min.x - 4.0 - rig.width(&format!("{pages}/{pages}"), mono(12.0)) - 4.0;
        let back = egui::Rect::from_x_y_ranges(back_end - 20.0..=back_end, ONE);
        // A pager of two digits a side is as wide as the column allows for,
        // to a tenth of a point.
        let ends = (right - 116.0).min(back.min.x - 24.0);
        assert!(right - 116.0 - ends < 0.2, "{what}: {ends}");
        let opener = egui::Rect::from_x_y_ranges(ends - rig.width("mood", strong(13.0))..=ends, ONE);
        assert!(shot.spot(&FILTERS).is_some_and(|spot| same(spot, opener)), "{what}: the opener's box: {:?}", shot.spot(&FILTERS));
        assert!(near(word.rect.min.x, opener.min.x) && word.font == body(13.0) && word.ink == pal.dim, "{what}: {word:?}");

        assert!(near(label.rect.max.x, forward.min.x - 4.0) && label.font == mono(12.0) && label.ink == pal.dim, "{what}: {label:?}");
        assert!(shot.line(ONE).len() == 4 && shot.line(ONE).iter().all(|text| near(text.baseline, baseline)), "{what}: {:?}", shot.line(ONE));
        let chevron = |slot: egui::Rect, x: f32| egui::Rect::from_min_size(slot.center() + egui::vec2(x - 5.0, -3.5), egui::vec2(3.5, 7.0));
        let arrows = [(back, 3.0, Act::AlbPage(-1)), (forward, 3.5, Act::AlbPage(1))];
        for (slot, from, act) in arrows.clone() {
            let mark = shot.inked_in(slot);
            assert!(matches!(mark[..], [(rect, Some(1.5), ink)] if same(rect, chevron(slot, from)) && ink == pal.accent), "{what}, {act:?}: its chevron, live: {mark:?}");
            assert!(shot.spot(&act).is_some_and(|spot| same(spot, slot)), "{what}, {act:?}: {:?}", shot.spot(&act));
        }
        let gui_at = |page: usize| {
            let mut gui = shown(wall_gui(142));
            gui.app.capabilities.mood_filters = true;
            gui.queue_open = open;
            gui.albums.wall.page = page - 1;
            drawn(&mut gui);
            gui
        };
        let gui = gui_at(2);
        for (slot, at, act) in [(Some(back), back.center(), Act::AlbPage(-1)), (Some(forward), forward.center(), Act::AlbPage(1)), (None, opener.center(), FILTERS)] {
            let hot = rig.rest(&wall_of(&gui), at);
            assert!(hot.hand() && hot.fills(pal.raised).is_empty(), "{what}, {act:?}: the hand, no fill");
            assert!(slot.is_none_or(|slot| hot.inked_in(slot).iter().all(|(.., ink)| *ink == pal.text)), "{what}, {act:?}: lit");
            assert_eq!(hot.out.spots, shot.out.spots, "{what}, {act:?}: nothing moves");
            rig.dwell();
            assert!(rig.pass(&wall_of(&gui), Vec::new()).out.tip.is_none(), "{what}, {act:?}: no tooltip");
            assert_eq!(rig.press(&wall_of(&gui), at).presses, [(at, act)], "{what}");
        }
        for at in [label.rect.center(), name.rect.center(), count.rect.center()] {
            assert!(!rig.rest(&wall_of(&gui), at).hand() && rig.press(&wall_of(&gui), at).presses.is_empty(), "{what}: nobody's at {at:?}");
        }

        // The ends, and from the ninth page to the tenth.
        for (page, dead, live) in [(1, 0, 1), (pages, 1, 0)] {
            let gui = gui_at(page);
            let (slot, _, act) = &arrows[dead];
            let shot = rig.rest(&wall_of(&gui), slot.center());
            assert!(!shot.hand() && shot.inked_in(*slot).iter().all(|(.., ink)| *ink == pal.dim), "{what}, page {page}: dim, under the pointer too");
            assert!(shot.spot(act).is_none() && rig.press(&wall_of(&gui), slot.center()).presses.is_empty(), "{what}, page {page}: it senses nothing");
            assert!(shot.spot(&arrows[live].2).is_some(), "{what}, page {page}: the other works");
        }
        assert_eq!(rig.rest(&wall_of(&gui_at(9)), AWAY).out.spots, rig.rest(&wall_of(&gui_at(10)), AWAY).out.spots, "{what}: nothing moves");
    }
}

/// On the Albums room's wall the opener stands at its column whatever the
/// count and the pager, until a pager of three digits a side or more pulls it
/// to end 24 before its back arrow. The count gives way to it, 16 kept, and
/// no figure of it is ever drawn in part, in any language, in the 376 points
/// the open queue leaves the room or the 640 without it, for a library of
/// five figures, whole or under a filter, and pagers to 9999/9999: cut, it
/// ends with the ellipsis after a whole figure or inside its words. Its first
/// figure always stands, with no ellipsis where that has no room. With no
/// opener it runs to 16 before the pager, and with no pager either to 8 in
/// from the room's right. Guards "120 из 12…", which says another number.
#[test]
fn no_figure_of_a_walls_count_is_drawn_in_part_in_any_language() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let name = t!("gui.nav.albums").to_string();
    let word = t!("gui.moods.mood").to_string();
    let plain = [1, 142, 9_999, 99_999].map(|n| discover::plural("gui.alb.count", n));
    let narrowed = [(0, 25), (120, 1_234), (1_234, 12_345), (88_888, 99_999)].map(|(shown, total)| t!("gui.bar.of", shown = shown, total = total).to_string());
    let pagers = [None, Some((1, 1)), Some((2, 15)), Some((99, 99)), Some((206, 206)), Some((9_999, 9_999))];
    let mut cuts = 0;
    for (open, right) in RIGHT {
        let mut rig = Rig::sized(100, 30, open);
        let from = LEFT + rig.width(&name, strong(13.0)) + 16.0;
        let word_w = rig.width(&word, strong(13.0));
        for (count, pager, opener) in plain
            .iter()
            .chain(&narrowed)
            .flat_map(|count| pagers.map(|pager| (count, pager)))
            .flat_map(|(count, pager)| [false, true].map(|opener| (count, pager, opener)))
        {
            let what = format!("{locale}, queue open {open}, {count:?}, {pager:?}, the opener {opener}");
            let shot = rig.rest(&headed(WallHead { artist: None, count: Some(count.clone()), spot: None, opener, pager }), AWAY);
            let pager_at = pager.map(|(_, pages)| right - 56.0 - rig.width(&format!("{pages}/{pages}"), mono(12.0)));
            let edge = pager_at.map_or(f32::INFINITY, |at| at - 24.0).min(right - 116.0);
            assert_eq!(shot.spot(&FILTERS).is_some(), opener, "{what}");
            assert!(!opener || shot.spot(&FILTERS).is_some_and(|spot| near(spot.max.x, edge)), "{what}: its column: {:?}", shot.spot(&FILTERS));
            let limit = if opener { edge - word_w - 16.0 } else { pager_at.map_or(right - 8.0, |at| at - 16.0) };

            let drawn = shot.line(ONE).into_iter().find(|text| near(text.rect.min.x, from)).unwrap_or_else(|| panic!("{what}: the count"));
            let figures = |words: &str| words.split_whitespace().filter(|word| word.starts_with(|c: char| c.is_ascii_digit())).map(String::from).collect::<Vec<_>>();
            let (whole, says) = (figures(count), figures(&drawn.words.replace('\u{2026}', " ")));
            assert!(!says.is_empty() && says[..] == whole[..says.len()], "{what}: a figure in part: {drawn:?}");
            let fits = rig.count_width(count) <= limit - from;
            assert_eq!(drawn.words == *count, fits, "{what}: cut only where it has to be: {drawn:?}");
            let alone = drawn.words == whole[0];
            assert!(fits || alone || drawn.words.ends_with('\u{2026}'), "{what}: {drawn:?}");
            assert!(drawn.rect.max.x <= limit + 0.01 || alone, "{what}: 16 kept: {drawn:?}, to {limit}");
            assert!(drawn.rect.max.x <= if opener { edge - word_w } else { limit }, "{what}: never over what follows: {drawn:?}");
            assert!(!drawn.cut, "{what}: cut by the face, not by egui: {drawn:?}");
            cuts += usize::from(!fits);
        }
    }
    assert!(cuts > 0 || locale != "ru", "a count too long for its room");
}

/// Line one of an artist's wall stands where the Artists board puts it: the
/// way back, its word "Artists"; the small pointer and the artist after it,
/// as a genre's head has them; the count 16 after his name; and the pager,
/// dead at both ends of a wall of one page. There is no opener though the
/// server has mood scores. A name with a line break in it is one line. Short
/// of room before the pager it gives way in the cells' order: the count, the
/// way back to its chevron with the pointer, then his name is cut with an
/// ellipsis, 16 before the pager, or 8 in from the room's right where a filter
/// left nothing to page. A peer's spot stands through all of them, and goes
/// after them, in the cells' order too. Guards an artist's name drawn under
/// the pager.
#[test]
fn an_artists_line_one_is_the_way_back_his_name_the_count_and_the_pager() {
    let _en = in_locale("en");
    crate::kit::theme::pin_modern_terminal();
    let pal = Pal::now();
    let mut rig = Rig::new();
    let of = |artist: &str| {
        let mut gui = shown(artist_gui(artist, vec![album("One", artist, 2019, None); 6]));
        gui.app.capabilities.mood_filters = true;
        drawn(&mut gui);
        gui
    };
    let gui = of("Ve\nla");
    let shot = rig.rest(&wall_of(&gui), AWAY);
    let back_end = AFTER_BACK + rig.width("Artists", strong(13.0));
    let button = egui::Rect::from_x_y_ranges(LEFT..=back_end, ONE);
    assert!(shot.spot(&Act::LibBack).is_some_and(|spot| same(spot, button)), "the way back, one button: {:?}", shot.spot(&Act::LibBack));
    let pointer = shot.inked_in(egui::Rect::from_x_y_ranges(back_end..=back_end + 21.0, ONE));
    assert!(matches!(pointer[..], [(rect, None, ink)] if near(rect.min.x, back_end + 9.5) && ink == pal.text), "the pointer: {pointer:?}");
    let (name, count) = (shot.text("Vela"), shot.text("6 albums"));
    assert!(near(name.rect.min.x, back_end + 21.0) && name.font == strong(13.0) && name.ink == pal.text, "{name:?}");
    assert!(near(count.rect.min.x, name.rect.max.x + 16.0) && count.ink == pal.dim && near(count.baseline, rig.baseline(ONE)), "{count:?}");
    assert!(shot.has("1/1") && shot.spot(&Act::AlbPage(1)).is_none() && shot.spot(&Act::AlbPage(-1)).is_none(), "one page: both arrows dead");
    assert!(shot.spot(&FILTERS).is_none() && shot.line(ONE).len() == 4, "no opener: {:?}", shot.line(ONE));
    let pager_at = 512.0 - 56.0 - rig.width("1/1", mono(12.0));
    assert!(matches!(shot.inked_in(egui::Rect::from_x_y_ranges(pager_at..=pager_at + 20.0, ONE))[..], [(_, _, ink)] if ink == pal.dim), "dim");
    for at in [button.center(), pos2(LEFT + 10.0, ONE.center())] {
        assert!(near(rig.rest(&wall_of(&gui), at).text("Vela").rect.min.x, name.rect.min.x), "he stays as it lights");
        assert_eq!(rig.press(&wall_of(&gui), at).presses, [(at, Act::LibBack)]);
    }

    let long = "The Boukmanflow Collective And All Of Their Friends From Home";
    let mut gui = of(long);
    let shot = rig.rest(&wall_of(&gui), AWAY);
    let name = shot.text(long);
    assert!(near(name.rect.min.x, AFTER_BACK) && name.cut && near(name.wrap, (pager_at - 16.0 - AFTER_BACK).floor()), "{name:?}");
    assert!(!shot.has("Artists") && !shot.has("6 albums") && shot.has("1/1"), "the chevron alone: {:?}", shot.line(ONE));
    gui.app.library.apply_filter("no such album".into());
    drawn(&mut gui);
    let shot = rig.rest(&wall_of(&gui), AWAY);
    assert!(!shot.has("1/1") && near(shot.text(long).wrap, (END - AFTER_BACK).floor()), "no card to page: {:?}", shot.line(ONE));

    // On your own server, and on a peer with the word: whether that stands,
    // and the rest.
    for (word, count) in [(None, 4), (Some(keeps(None)), 5)] {
        let in_cells = (10..=120).rev().map(|width| {
            let spot = word.as_ref().map_or(0, |word| word.words.len() as u16);
            let head = keep_doors::Head::artist_wall(width, "◂ Artists", "▸ ", long, Some("6 albums"), 7, spot);
            let plan = keep_doors::fit(&head);
            (plan.spot, Told { count: plan.count, year: false, word: !plan.short, credit: None, name: plan.subject == long })
        });
        let in_points = rig.measure(|ui| {
            let count = studio::runs_width(ui, &studio::figured("6 albums", &[], body(13.0), mono(12.0), egui::Color32::WHITE)) + 16.0;
            let wide = studio::width_of(ui, long, strong(13.0));
            let spot = word.clone().map_or(0.0, |word| SPOT_GAP + HeadSpot::keep(None, (word, true)).room(ui));
            let line = |room: u16| Line { room: f32::from(room), lead: lead(ui, "Artists", STEP), name: long, credit: None, year: 0.0, count, tail: 0.0, spot };
            let told = |stands: Stands| (stands.spot, Told { count: stands.count, year: stands.year, word: !stands.short, credit: None, name: wide <= stands.room });
            (80..=900).rev().map(|room| told(fit(ui, &line(room), false))).collect::<Vec<_>>()
        });
        let mut cells: Vec<(bool, Told)> = in_cells.collect();
        let mut points = in_points;
        cells.dedup();
        points.dedup();
        assert!(points == cells && cells.len() == count, "the points' steps {points:?}, the cells' {cells:?}");
    }
}

// ── An artist's wall on a peer ─────────────────────────────────────────────

/// Boukmanflow's wall, its four albums landed, three of them Boukmanflow's own.
fn boukmanflows(gui: &mut Gui) {
    copies::artist_wall(gui, "Boukmanflow", copies::bouk_wall());
}

/// The key of the copies of all of Boukmanflow's.
const ALL_OF_IT: &str = "artist:boukmanflow";

/// On a peer's artist's wall Keep a copy's word stands 24 after the count, or
/// in its place how the copy of all the artist made stands, said as an album's
/// page says it; a cancelled one leaves the word. It is a button that does
/// Keep a copy, and the pager stays at the room's right. While a card is held
/// the word goes, a state stays, and nothing else on the line moves. In a room
/// wide enough for all of it in any face. Guards the spot in the count's place
/// or over the pager, and how one album stands said of them all.
#[test]
fn a_peers_artist_says_keep_a_copy_or_how_the_copy_stands_after_the_count() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::sized(160, 30, true);
    let baseline = rig.baseline(ONE);
    let one_album = copy(JobMark::Waiting, "album", BORROWED);
    for state in std::iter::once(None).chain(copies::MARKS.map(Some)) {
        let of_all = state.map(|(mark, _)| copy(mark, "artist", ALL_OF_IT));
        let jobs: Vec<PluginJob> = of_all.into_iter().chain([one_album.clone()]).collect();
        let mut gui = peers(&boukmanflows, &jobs);
        let state = state.filter(|(mark, _)| *mark != JobMark::Cancelled);
        let (said, ink, indent) = state.map_or_else(|| ("keep a copy".into(), pal.accent, 0.0), |(mark, word)| said_of(mark, word, &pal));
        let rest = rig.rest(&wall_of(&gui), AWAY);
        assert_eq!(line_one(&rest), ["Artists", "Boukmanflow", "4 albums", said.as_str(), "1/1"], "{said}");
        let (name, count) = (rest.text("Boukmanflow"), rest.text("4 albums"));
        let word = rest.line(ONE).swap_remove(3);
        let own = rest.spot(&Act::KeepWord).unwrap_or_else(|| panic!("{said}: a button"));
        assert!(near(count.rect.min.x, name.rect.max.x + 16.0) && near(own.min.x, count.rect.max.x + 24.0), "{said}: 24 after the count: {own:?}, {count:?}");
        assert!(near(word.rect.min.x, own.min.x + indent) && near(word.baseline, baseline) && word.ink == ink && !word.cut, "{said}: {word:?}");
        assert_eq!(rig.press(&wall_of(&gui), own.center()).presses, [(own.center(), Act::KeepWord)], "{said}: its press");

        gui.library.wall.held = true;
        drawn(&mut gui);
        let held = rig.rest(&wall_of(&gui), AWAY);
        let others = |shot: &Shot| {
            let mut line = shot.line(ONE);
            line.retain(|text| text.words != said);
            line.into_iter().map(|text| (text.words, text.rect)).collect::<Vec<_>>()
        };
        assert_eq!(line_one(&held).contains(&said), state.is_some(), "{said}: with a card held");
        assert_eq!(others(&held), others(&rest), "{said}: and the rest of the line where it was");
    }
}

/// No word stands where Keep a copy has nothing to copy: on Various Artists'
/// wall, on one of an artist who is only on others' albums, and on your own
/// server. The Albums room's wall has none on a peer either, nor says there
/// that it is read-only. Guards a word whose press would open nothing.
#[test]
fn a_wall_with_nothing_of_its_artists_own_has_no_word() {
    let _en = in_locale("en");
    let mut rig = Rig::sized(160, 30, true);
    let sampler = || copies::bouk_wall().split_off(3);
    for artist in ["Various Artists", "Lantern Choir"] {
        let gui = peers(&|gui| copies::artist_wall(gui, artist, sampler()), &[]);
        assert_eq!(line_one(&rig.rest(&wall_of(&gui), AWAY)), ["Artists", artist, "1 album", "1/1"]);
    }
    let mut own = copies::own_gui();
    boukmanflows(&mut own);
    let own = shown(own);
    assert_eq!(line_one(&rig.rest(&wall_of(&own), AWAY)), ["Artists", "Boukmanflow", "4 albums", "1/1"], "your own");
    let root = peers(&all_albums, &[]);
    assert_eq!(line_one(&rig.rest(&wall_of(&root), AWAY)), ["Albums", "4 albums", "1/1"], "the Albums room's");
}

/// The Albums room on its wall, Boukmanflow's four albums landed.
fn all_albums(gui: &mut Gui) {
    gui.act(Act::Nav(ALBUMS_NAV));
    land(gui, LibraryData::Albums(copies::bouk_wall()));
}

/// As a copy of all an artist made waits, comes over and is kept, line one of
/// the wall stands as it did with the word, in every language and however
/// little of it there is room for ([`holds_still`]); and the widest of what
/// stands there ends 16 before the pager at the nearest, as whatever ends the
/// line there does. Guards the count coming back as a copy starts, and a word
/// drawn into the pager's arrow.
#[test]
fn a_copy_that_starts_and_is_kept_leaves_an_artists_line_one_where_the_word_had_it() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let mut rig = Rig::sized(160, 30, true);
    let count = discover::plural("gui.alb.count", 4);
    let wall = |spot: HeadSpot| headed(WallHead { artist: Some("Boukmanflow"), count: Some(count.clone()), spot: Some(spot), opener: false, pager: Some((1, 1)) });
    let stood = holds_still(&mut rig, locale, &wall);
    assert!(stood.len() >= 4, "{locale}: the pieces beside the word gave way: {stood:?}");
    // How wide a spot stands, and how far before the pager: its figures, and
    // before them its arrow in back's slot.
    let mut stands = |spot: &SpotWords, width: u16| {
        rig.part.width = width;
        let shot = rig.pass(&wall(HeadSpot::keep(None, (spot.clone(), true))), Vec::new());
        let own = shot.spot(&Act::KeepWord)?;
        Some((own.width(), shot.text("1/1").rect.min.x - PAGER_GAP - BACK - own.max.x))
    };
    // The word, or a state of the copy where that is the wider one: so it is in
    // a face that draws a box for each letter of Chinese.
    let marks = copies::MARKS.into_iter().map(|(mark, _)| Some(mark)).filter(|mark| *mark != Some(JobMark::Cancelled));
    let spots = std::iter::once(None).chain(marks).map(keeps);
    let wide: Vec<(f32, SpotWords)> = spots.map(|spot| (stands(&spot, 90).expect("room for it").0, spot)).collect();
    let (_, widest) = wide.iter().max_by(|a, b| a.0.total_cmp(&b.0)).expect("the word");
    let nearest = (30..=90).filter_map(|width| stands(widest, width)).map(|(_, before)| before).fold(f32::INFINITY, f32::min);
    assert!((16.0 - 0.01..16.0 + 8.0).contains(&nearest), "{locale}: 16 before the pager, a column's width over at the most: {nearest}, {widest:?}");
}

/// A press is the spot's it was aimed at: one on Keep a copy's word of an
/// album's page, heard by the pass that drew an artist's wall in its place,
/// opens nothing, nor does one on the wall's heard by the page. The two words
/// lie over one another here. Guards a press meant for one album that takes
/// all the artist made.
#[test]
fn a_press_aimed_at_an_albums_word_is_never_the_artists() {
    let _en = in_locale("en");
    let short = LibraryNode::Album { name: "EP".into(), artist: None, album_artist: AlbumCredit::Known("Boukmanflow".into()), year: Some(2019), compilation: false };
    let album = peers(&|gui| copies::album_page(gui, short.clone(), copies::tapes(Some("Boukmanflow"))), &[]);
    let artist = peers(&boukmanflows, &[]);
    let views = [up(&album), up(&artist)];
    let mut rig = Rig::sized(160, 30, true);
    let boxes = [0, 1].map(|k| rig.pass(&views[k], Vec::new()).spot(&Act::KeepWord).expect("the word"));
    let both = boxes[0].intersect(boxes[1]);
    assert!(both.is_positive(), "{boxes:?}");
    let at = both.center();
    for (from, to) in [(0, 1), (1, 0)] {
        let _ = rig.rest(&views[from], at);
        let shot = rig.pass(&views[to], vec![button(at, true), button(at, false)]);
        assert!(shot.presses.is_empty(), "nobody's: {:?}", shot.presses);
        assert_eq!(rig.press(&views[to], at).presses, [(at, Act::KeepWord)], "and the next is its own");
    }
}

// ── A wall's strips and its cards ──────────────────────────────────────────

/// The Albums room's wall stands its strips on the lines kept for them: the
/// letters on the first over 25 albums or more, and a line lower while the
/// moods' stands on it. A press on a letter jumps to the first album of it
/// among those shown, and the moods' clear lets them go. Once a filter leaves
/// fewer than 25 the letters' line is blank and takes no press. An artist's
/// wall has neither, however many albums he has. Guards a strip drawn over
/// the first row of covers, and letters that count albums a filter hides.
#[test]
fn a_walls_strips_stand_on_the_lines_kept_for_them() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let stand = |strips: usize| shown(stand_gui(Stand { size: (100, 30), queue: true, hints: false, pick: false, strips }));
    let letters = |shot: &Shot, line: Rangef| shot.line(line).iter().map(|text| text.words.as_str()).collect::<String>();
    const ALL: &str = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let target = |bucket: &str, line: Rangef| {
        let pitch = (END - LEFT) / 27.0;
        pos2(LEFT + pitch * (crate::kit::letter_bucket(bucket) as f32 + 0.5), line.center())
    };

    // Two albums of each letter, Vela's and Orbit's.
    let two = |letter: char| [("one", "Vela"), ("two", "Orbit")].map(|(name, artist)| album(&format!("{letter} {name}"), artist, 2019, None));
    let mut gui = shown(wall_gui(1));
    land(&mut gui, LibraryData::Albums(('A'..='Z').flat_map(two).collect()));
    let at = target("S", FIRST);
    for (filter, lands) in [("", Some(36)), ("vela", Some(18)), ("s ", None)] {
        gui.app.library.apply_filter(filter.into());
        drawn(&mut gui);
        let shot = rig.rest(&wall_of(&gui), AWAY);
        let says = if lands.is_some() { ALL } else { "" };
        assert_eq!((letters(&shot, FIRST).as_str(), letters(&shot, SECOND).as_str()), (says, ""), "{filter:?}: the letters alone, or a blank line");
        let wants: Vec<(Pos2, Act)> = lands.map(|place| (at, Act::AlbJump(place))).into_iter().collect();
        assert_eq!(rig.press(&wall_of(&gui), at).presses, wants, "{filter:?}: the first S of those shown");
    }

    let gui = stand(2);
    let shot = rig.rest(&wall_of(&gui), AWAY);
    assert_eq!((letters(&shot, FIRST).as_str(), letters(&shot, SECOND).as_str()), ("Relaxed", ALL), "the moods', and the letters' under it");
    let (at, first) = (target("S", SECOND), wall_ref(&gui).view.strip.1[crate::kit::letter_bucket("S")]);
    assert_eq!(rig.press(&wall_of(&gui), at).presses, [(at, Act::AlbJump(first))]);
    let clear = shot.spot(&Act::Mood(MoodAct::Drop)).expect("the clear");
    assert!(clear.y_range() == FIRST, "{clear:?}");
    assert_eq!(rig.press(&wall_of(&gui), clear.center()).presses, [(clear.center(), Act::Mood(MoodAct::Drop))]);

    let shot = rig.rest(&wall_of(&stand(0)), AWAY);
    assert!(letters(&shot, FIRST).is_empty() && letters(&shot, SECOND).is_empty(), "sixty of Vela's albums, no strip");
}

/// A cover as a server sends one, `side` pixels square in `shade`: an art that
/// keeps its bytes.
fn photo(side: u32, shade: u8) -> Art {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(side, side, image::Rgb([shade; 3])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    crate::tui::art::decode(&png.into_inner()).expect("a picture")
}

/// The pictures a pass drew, each with its corners and its texture.
fn pictures(shot: &Shot) -> Vec<(egui::Rect, egui::CornerRadius, egui::TextureId)> {
    let shapes = shot.full.shapes.iter();
    let picture = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
        egui::Shape::Rect(rect) if rect.fill_texture_id() != egui::TextureId::default() => Some((rect.rect, rect.corner_radius, rect.fill_texture_id())),
        _ => None,
    };
    shapes.filter_map(picture).collect()
}

/// The empty covers' slots a pass drew: the hairlines 96 points square.
fn empty_slots(shot: &Shot, pal: &Pal) -> Vec<egui::Rect> {
    let mut slots = shot.outlined(Stroke::new(1.0, pal.edge_strong));
    slots.retain(|rect| near(rect.width(), 96.0) && near(rect.height(), 96.0));
    slots
}

/// The cards a pass listed, in their order on the page: each its act and its
/// box.
fn cards_of(shot: &Shot) -> Vec<(Act, egui::Rect)> {
    shot.out.spots.iter().filter(|(_, act)| matches!(act, Act::AlbCell(_))).map(|(rect, act)| (act.clone(), *rect)).collect()
}

/// The tile round a card: 6 past it at its sides and its foot, 4 over it.
fn tile(card: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(card.min - egui::vec2(6.0, 4.0), card.max + egui::vec2(6.0, 6.0))
}

/// A page's cards stand where the Albums and Wide boards put them, 96 by 132
/// points each, from the room's left and the foot of the lines kept for the
/// strips: across, the columns share what is left to 8 in from the room's
/// right, under the pager's end, and down they are 16 apart. Each card is one
/// press, its place on the page. Its cover's slot is its top 96 points, an
/// empty one's the hairline with corners of 3; the name stands on the 16-point
/// line 4 under it in the body's 13 and the text colour, and the year and the
/// artist on the next, 12.5 and dim. A page that is not full draws the cards
/// it has. At scales where a point is no whole number of pixels each card
/// still starts on one. Guards a wall left ragged at its right, a cover
/// smeared across two pixels, and a press that opens the card beside.
#[test]
fn a_page_of_cards_stands_where_the_boards_put_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    // The window in cells, the queue open, and the columns' left edges.
    let walls: [((u16, u16), bool, &[f32]); 4] = [
        ((100, 30), true, &[136.0, 272.0, 408.0]),
        ((100, 30), false, &[136.0, 270.0, 404.0, 538.0, 672.0]),
        ((160, 50), true, &[136.0, 261.0 + 1.0 / 3.0, 386.0 + 2.0 / 3.0, 512.0, 637.0 + 1.0 / 3.0, 762.0 + 2.0 / 3.0, 888.0]),
        ((100, 24), true, &[136.0, 272.0, 408.0]),
    ];
    for ((w, h), open, lefts) in walls {
        // At 115 % the room's own edges fall between two pixels, and the rows
        // of cards too.
        for (ppp, slack) in [(1.0, 0.5), (1.15, 1.5), (1.25, 0.5), (1.5, 0.5)] {
            let what = format!("{w}×{h}, queue open {open}, at {ppp}");
            let mut gui = wall_gui(142);
            (gui.chrome.forced, gui.queue_open) = (Some(FRAME), open);
            let holds = slot(&mut gui, (w, h), Room::Wall).wall.expect("the wall's page").visible.len();
            let mut rig = Rig::sized(w, h, open);
            rig.cells.ppp = ppp;
            let shot = rig.rest(&wall_of(&gui), AWAY);
            let drawn = cards_of(&shot);
            assert_eq!((drawn.len(), holds % lefts.len()), (holds, 0), "{what}: whole rows of cards");
            for (k, (act, rect)) in drawn.iter().enumerate() {
                // 142 albums keep a line for their letters.
                let top = 100.0 + 148.0 * (k / lefts.len()) as f32;
                assert_eq!(act, &Act::AlbCell(k), "{what}");
                let off = (rect.min - pos2(lefts[k % lefts.len()], top)).abs().max_elem();
                assert!(off <= slack / ppp + 0.001 && near(rect.width(), 96.0) && near(rect.height(), 132.0), "{what}: card {k}: {rect:?}");
                let pixels = rect.min.to_vec2() * ppp;
                assert!((pixels - pixels.round()).length() < 0.01, "{what}: card {k} on a whole pixel: {pixels:?}");
            }
            let slots: Vec<egui::Rect> = drawn.iter().map(|(_, rect)| rect.with_max_y(rect.min.y + 96.0)).collect();
            let empty = empty_slots(&shot, &pal);
            assert!(empty.len() == holds && empty.iter().zip(&slots).all(|(drew, slot)| same(*drew, *slot)), "{what}: the empty covers: {empty:?}");

            let (_, card) = drawn[0];
            let (name, below) = (shot.text("Album 00"), shot.text("2000 · Artist 00"));
            let line = |from: f32| Rangef::new(card.min.y + from, card.min.y + from + 16.0);
            assert!(near(name.rect.min.x, card.min.x) && name.font == body(13.0) && name.ink == pal.text, "{what}: {name:?}");
            assert!(near(below.rect.min.x, card.min.x) && below.font == body(12.5) && below.ink == pal.dim, "{what}: {below:?}");
            assert!(line(100.0).contains(name.baseline) && line(116.0).contains(below.baseline), "{what}: each on its own line: {name:?} {below:?}");
        }
    }

    let mut gui = shown(wall_gui(8));
    gui.albums.wall.page = 1;
    drawn(&mut gui);
    let shot = Rig::new().rest(&wall_of(&gui), AWAY);
    assert_eq!(cards_of(&shot).into_iter().map(|(act, _)| act).collect::<Vec<_>>(), [Act::AlbCell(0), Act::AlbCell(1)], "the last page's two");
    assert!(shot.has("Album 06") && shot.has("Album 07") && !shot.has("Album 05"), "{:?}", shot.texts());
}

/// Under the pointer a card stands on the raised tile, 6 past it at its sides
/// and its foot and 4 over it, its name in the semibold, with the hand. The
/// keyboard's card wears the accent's ring round the same tile, only while it
/// holds it, and keeps that look under the pointer. Its second line stays dim
/// and no card moves. A press anywhere on a card opens it, on its cover, its
/// words or the air under them; the tile's reach and the gutters are nobody's;
/// there is no tooltip after the dwell, and a right press does nothing. Guards
/// a tile that takes the press of the card beside, and a ring left behind by a
/// hand that let go.
#[test]
fn a_card_stands_on_a_tile_under_the_pointer_and_wears_the_ring_under_the_keyboard() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut gui = shown(wall_gui(24));
    let rest = rig.rest(&wall_of(&gui), AWAY);
    let cards = cards_of(&rest);
    let (card, beside) = (cards[4].1, cards[1].1);
    let ring = Stroke::new(1.0, pal.accent);
    assert!(rest.fills(pal.raised).is_empty() && rest.outlined(ring).is_empty(), "no tile at rest");
    for at in [card.min + egui::vec2(40.0, 40.0), card.min + egui::vec2(40.0, 98.0), card.left_bottom() + egui::vec2(60.0, -4.0)] {
        let hot = rig.rest(&wall_of(&gui), at);
        assert_eq!(hot.rounded(pal.raised), [(tile(card), egui::CornerRadius::same(3))], "raised at {at:?}");
        assert!(hot.hand() && hot.outlined(ring).is_empty(), "the hand, no ring");
        let (name, below) = (hot.text("Album 04"), hot.text("2004 · Artist 04"));
        assert!(name.font == strong(13.0) && name.ink == pal.text && below.font == body(12.5) && below.ink == pal.dim, "{name:?} {below:?}");
        assert!(near(name.baseline, rest.text("Album 04").baseline) && near(name.rect.min.x, card.min.x), "its name where it stood: {name:?}");
        assert_eq!(hot.text("Album 01").font, body(13.0), "the card over it at rest");
        assert_eq!((cards_of(&hot), empty_slots(&hot, &pal)), (cards.clone(), empty_slots(&rest, &pal)), "nothing moves");
        rig.dwell();
        assert!(rig.pass(&wall_of(&gui), Vec::new()).out.tip.is_none(), "no tooltip");
        assert_eq!(rig.press(&wall_of(&gui), at).presses, [(at, Act::AlbCell(4))], "opens at {at:?}");
        let _ = rig.rest(&wall_of(&gui), at);
        let shot = rig.pass(&wall_of(&gui), vec![right(at, true)]);
        assert!(shot.contexts.is_empty() && shot.presses.is_empty(), "no right press");
        let _ = rig.pass(&wall_of(&gui), vec![right(at, false)]);
    }
    for at in [card.left_center() - egui::vec2(3.0, 0.0), card.center_bottom() + egui::vec2(0.0, 3.0), card.center_top() - egui::vec2(0.0, 2.0)] {
        assert!(!rig.rest(&wall_of(&gui), at).hand() && rig.press(&wall_of(&gui), at).presses.is_empty(), "nobody's at {at:?}");
    }

    (gui.albums.wall.cursor, gui.albums.wall.held) = (4, true);
    drawn(&mut gui);
    for (at, also) in [(AWAY, None), (card.center(), None), (beside.center(), Some(beside))] {
        let held = rig.rest(&wall_of(&gui), at);
        assert_eq!(held.outlined(ring), [tile(card)], "ringed with the pointer at {at:?}");
        let mut tiles = held.fills(pal.raised);
        tiles.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        assert_eq!(tiles, also.into_iter().chain([card]).map(tile).collect::<Vec<_>>(), "its tile, and the pointer's");
        assert!(held.text("Album 04").font == strong(13.0) && held.hand() == (at != AWAY), "its name in the semibold");
    }
    gui.albums.wall.held = false;
    drawn(&mut gui);
    assert!(rig.rest(&wall_of(&gui), AWAY).outlined(ring).is_empty(), "stowed, no ring");
}

/// Ten of Boukmanflow's albums, Tape 0 to Tape 9, of 2010 on.
fn tape_list() -> Vec<Album> {
    (0..10).map(|k| copies::card(Some(&format!("Tape {k}")), json!("Boukmanflow"), 2010 + k, false)).collect()
}

/// The artist's wall with the ten on it, and the Albums room's.
fn tapes_wall(gui: &mut Gui) {
    copies::artist_wall(gui, "Boukmanflow", tape_list());
}

fn all_tapes(gui: &mut Gui) {
    gui.act(Act::Nav(ALBUMS_NAV));
    land(gui, LibraryData::Albums(tape_list()));
}

/// Their copies: Tape 0 to Tape 8 in the nine states a copy can be in, in the
/// order of [`copies::MARKS`]. Tape 9 has none.
fn tape_jobs() -> Vec<PluginJob> {
    let one = |(k, (mark, _)): (usize, (JobMark, &str))| PluginJob { id: 80 + k as i64, ..copy(mark, "album", &format!("album:boukmanflow|tape {k}")) };
    copies::MARKS.into_iter().enumerate().map(one).collect()
}

/// What stands on the second line of the card in `card`, and nothing else
/// there.
fn below(shot: &Shot, card: egui::Rect) -> Drawn {
    let line = card.with_min_y(card.min.y + 116.0);
    let mut on: Vec<Drawn> = shot.texts().into_iter().filter(|text| line.contains(text.rect.center())).collect();
    assert_eq!(on.len(), 1, "one text under the name: {on:?}");
    on.remove(0)
}

/// On a peer a card whose album has a copy says how that stands in the year's
/// place, in each of the nine states, the cancelled one too, which leaves the
/// word on a page's line one: in the line's 12.5 and on its baseline, in its
/// token, a trouble behind its "! ", kept and yours led by the kit's check. A
/// card with no copy says its year. The state looks the same under the pointer
/// and the keyboard's ring, has no tooltip, and a press on it opens the album,
/// as anywhere on the card. Guards a state in the year's dim, one that turns
/// white and bold with its card's name, and one whose press opens Keep a copy.
#[test]
fn a_peers_card_says_how_its_copy_stands_in_place_of_its_year() {
    let _en = in_locale("en");
    let pal = Pal::now();
    // The queue folded, for ten cards on the page.
    let mut rig = Rig::sized(100, 30, false);
    let mut gui = copies::peer_gui();
    tapes_wall(&mut gui);
    gui.chrome.forced = Some(FRAME);
    drawn(&mut gui);
    copies::land_lookups(&mut gui, &tape_jobs());
    drawn(&mut gui);
    let rest = rig.rest(&wall_of(&gui), AWAY);
    let cards: Vec<egui::Rect> = cards_of(&rest).into_iter().map(|(_, card)| card).collect();
    assert_eq!(cards.len(), 10);
    let year = below(&rest, cards[9]);
    assert!(year.words == "2019" && year.ink == pal.dim && near(year.rect.min.x, cards[9].min.x), "no copy, its year: {year:?}");
    for (k, (mark, word)) in copies::MARKS.into_iter().enumerate() {
        let (said, ink, indent) = said_of(mark, word, &pal);
        let card = cards[k];
        let state = below(&rest, card);
        assert!(state.words == said && state.ink == ink && state.font == body(12.5) && !state.cut, "{said}: {state:?}");
        assert!(near(state.rect.min.x, card.min.x + indent), "{said}: after its check: {state:?}");
        assert!(near(state.baseline - card.min.y, year.baseline - cards[9].min.y), "{said}: where a year stands: {state:?}");
        let led = egui::Rect::from_x_y_ranges(card.min.x..=card.min.x + 10.0, card.min.y + 116.0..=card.max.y);
        let looks = |shot: &Shot| (below(shot, card).ink, below(shot, card).font, below(shot, card).rect, shot.inked_in(led));
        let (.., check) = looks(&rest);
        assert_eq!(check.iter().map(|(.., ink)| *ink).collect::<Vec<_>>(), if indent > 0.0 { vec![ink] } else { Vec::new() }, "{said}: its check: {check:?}");

        let at = state.rect.center();
        let hot = rig.rest(&wall_of(&gui), at);
        assert_eq!(hot.text(&format!("Tape {k}")).font, strong(13.0), "{said}: its card lit");
        assert_eq!(looks(&hot), looks(&rest), "{said}: and the state as it was");
        rig.dwell();
        assert!(rig.pass(&wall_of(&gui), Vec::new()).out.tip.is_none(), "{said}: no tooltip");
        assert_eq!(rig.press(&wall_of(&gui), at).presses, [(at, Act::AlbCell(k))], "{said}: its press opens the album");

        (gui.library.wall.cursor, gui.library.wall.held) = (k, true);
        drawn(&mut gui);
        assert_eq!(looks(&rig.rest(&wall_of(&gui), AWAY)), looks(&rest), "{said}: under the ring too");
        gui.library.wall.held = false;
        drawn(&mut gui);
    }
}

/// Both walls' cards say it, the Albums room's in place of the year and the
/// artist, and each card of the page up its own album's: on the second page of
/// ten albums, the last three states and then the one with no copy. On your
/// own server no card does, and nothing is asked. Guards the states of the
/// first page worn by the second's cards, and a mark on what is yours.
#[test]
fn the_cards_of_either_wall_say_their_own_albums_copies() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    type Walls = [(fn(&mut Gui), &'static str); 2];
    const WALLS: Walls = [(tapes_wall, "2019"), (all_tapes, "2019 · Boukmanflow")];
    for (up, last) in WALLS {
        let mut says = |gui: &Gui| -> Vec<String> {
            let shot = rig.rest(&wall_of(gui), AWAY);
            cards_of(&shot).into_iter().map(|(_, card)| below(&shot, card).words).collect()
        };
        let mut gui = peers(&up, &tape_jobs());
        assert_eq!(says(&gui), ["waiting", "copying\u{2026}", "stopping\u{2026}", "kept", "yours", "! failed"], "{last}: the first page");
        (gui.albums.wall.page, gui.library.wall.page) = (1, 1);
        drawn(&mut gui);
        copies::land_lookups(&mut gui, &tape_jobs());
        drawn(&mut gui);
        assert_eq!(says(&gui), ["! stopped", "! refused", "cancelled", last], "{last}: the second");

        let mut own = copies::own_gui();
        up(&mut own);
        let mut own = shown(own);
        assert!(copies::land_lookups(&mut own, &tape_jobs()).is_empty(), "{last}: your own asks nothing");
        assert!(matches!(&wall_of(&own).body, WallBody::Cards(cards) if cards.marks.is_empty()), "{last}: and has no mark");
        assert_eq!(says(&own)[0], last.replace("2019", "2010"), "{last}: its year");
    }
}

/// A card's words stay under its cover: a name or a second line too long is
/// cut with an ellipsis at its 96 points, at rest and in the wider semibold
/// under the pointer, and one with a line break in it is one line. The server's
/// name-less bucket reads "Singles". On an artist's wall a card says its year
/// alone and another's album its artist too, and an album with nothing to say
/// there has no second line. Names in kana, hanzi or hangul stand on the line's
/// own baseline, and their feet inside it. Guards a title drawn into the
/// gutter, which the next card's cover would cut mid-letter.
#[test]
fn a_cards_words_are_cut_at_its_covers_width() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let mut gui = shown(wall_gui(1));
    let long = "The Long Way Round The Harbour At Night";
    let has = |script: &str| rig.measure(|ui| ui.ctx().fonts_mut(|fonts| fonts.has_glyphs(&body(13.0), script)));
    let script = ["日本語の歌", "中文歌曲", "한국어노래"].into_iter().find(|script| has(script));
    let script = format!("{} Vela", script.unwrap_or("Plain"));
    let mut bucket = album("", "Orbit", 2001, None);
    (bucket.name, bucket.year) = (None, None);
    land(&mut gui, LibraryData::Albums(vec![album(long, "The Boukmanflow Collective", 2019, None), album("Dum\nmy", "Ve\nla", 2020, None), bucket, album(&script, "Vela", 2021, None)]));
    drawn(&mut gui);
    let cards = cards_of(&rig.rest(&wall_of(&gui), AWAY));
    for at in [AWAY, cards[0].1.center()] {
        let shot = rig.rest(&wall_of(&gui), at);
        for words in [long, "2019 · The Boukmanflow Collective"] {
            let text = shot.text(words);
            assert!(text.cut && near(text.wrap, 96.0) && text.rect.max.x <= cards[0].1.max.x + 0.01, "at {at:?}: {text:?}");
        }
        whole_or_cut(&shot, egui::Rect::from_min_max(pos2(LEFT, ONE.min), pos2(512.0, 400.0)), "the wall");
    }
    let shot = rig.rest(&wall_of(&gui), AWAY);
    assert!(shot.has("Dummy") && shot.has("2020 · Vela") && shot.has("Singles") && shot.has("Orbit"), "{:?}", shot.texts());
    let line = Rangef::new(cards[3].1.min.y + 100.0, cards[3].1.min.y + 116.0);
    let text = shot.text(&script);
    assert!(near(text.baseline, rig.baseline(line)) && line.contains(text.inked.min.y) && line.contains(text.inked.max.y), "{text:?} on {line:?}");

    // A year of 0 is none.
    let albums = vec![album("Cassini", "Vela", 2019, None), album("Split", "Orbit", 2018, None), album("Demo", "Vela", 0, None)];
    let gui = shown(artist_gui("Vela", albums));
    let shot = rig.rest(&wall_of(&gui), AWAY);
    let says = |card: egui::Rect| {
        let on = |text: &Drawn| card.contains(text.rect.center());
        shot.texts().into_iter().filter(on).map(|text| text.words).collect::<Vec<_>>().join(" / ")
    };
    let said: Vec<String> = cards_of(&shot).into_iter().map(|(_, card)| says(card)).collect();
    assert_eq!(said, ["Cassini / 2019", "Split / 2018 · Orbit", "Demo"]);
}

/// A card's cover is its album's picture as soon as the App has decoded it,
/// whole in its slot with corners of 3, the others' slots empty still. At
/// 100 % the thumbnail fills the slot and nothing more is asked. At 150 % each
/// cover asks for the sharper copy of its slot's 144 pixels, in the page's
/// order, and wears it once it is made, asking nothing then though it stays
/// on the list, or the copy would not be kept. Guards a wall blurrier than the
/// cells' in a window at 150 %, and one that has its covers made again at
/// every pass.
#[test]
fn a_cover_fills_its_slot_and_is_made_sharper_where_the_thumbnail_is_not_enough() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = shown(wall_gui(6));
    for (file, shade) in [("aa00.jpeg", 60), ("aa02.jpeg", 120)] {
        gui.app.art.insert(file.into(), Some(photo(256, shade)));
    }
    gui.app.art.insert("aa03.jpeg".into(), None);
    drawn(&mut gui);
    let view = wall_of(&gui);
    let corners = egui::CornerRadius::same(3);
    for (ppp, wants) in [(1.0, 0), (1.5, 2)] {
        let mut rig = Rig::new();
        rig.cells.ppp = ppp;
        let made = ByHand::default();
        let mut pass = || {
            let mut shot = rig.drawn_by(Vec::new(), |ui, cx| show_wall(ui, &view, cx, Some(&made)));
            let asked: Vec<bool> = shot.out.wants.iter().map(|want| want.source.is_some()).collect();
            made.publish(std::mem::take(&mut shot.out.wants));
            (shot, asked)
        };
        let (shot, asked) = pass();
        let slots: Vec<egui::Rect> = [0, 2].map(|k| cards_of(&shot)[k].1.with_max_y(cards_of(&shot)[k].1.min.y + 96.0)).to_vec();
        let drew = pictures(&shot);
        assert!(drew.len() == 2 && drew.iter().zip(&slots).all(|((rect, round, _), slot)| same(*rect, *slot) && *round == corners), "at {ppp}: {drew:?}");
        assert_eq!((empty_slots(&shot, &pal).len(), asked), (4, vec![true; wants]), "at {ppp}: the rest empty");
        let sizes: Vec<(u32, u32)> = std::iter::from_fn(|| made.make_one()).map(|key| key.size).collect();
        assert_eq!(sizes, vec![(144, 144); wants], "at {ppp}");
        let (shot, asked) = pass();
        let worn = pictures(&shot);
        assert_eq!(asked, vec![false; wants], "at {ppp}: on the list, with nothing asked");
        assert!(worn.iter().zip(&drew).all(|(now, was)| (now.2 != was.2) == (wants > 0)), "at {ppp}: the copies worn: {worn:?}, then {drew:?}");
        assert_eq!(pictures(&pass().0), worn, "at {ppp}: and kept");
    }
}

/// A press opens the album the last pass drew in the slot it came down on, or
/// nothing. It opens it where that album still stands in its slot: under a
/// filter that hides none before it, or with the queue folded, which widens
/// the page. It is lost where another does, a page turned by the wheel, a
/// filter's keystroke; where the list itself is another's, the same albums
/// landed again among them, or another artist's; and where the last pass drew
/// no wall, its list landing as the hand came down. Guards an album opened by
/// a press aimed at the one before it, and by one aimed at nothing.
#[test]
fn a_press_opens_the_album_that_was_on_screen_or_nothing() {
    let _en = in_locale("en");
    // The pointer on card `k` of `gui`'s wall, `change`, and what the pass
    // that draws the change makes of a press there.
    let across = |mut gui: Gui, k: usize, change: &dyn Fn(&mut Gui)| {
        let mut rig = Rig::new();
        let probe = Rig::new().rest(&wall_of(&shown(wall_gui(24))), AWAY);
        let at = cards_of(&probe)[k].1.center();
        let _ = rig.rest(&wall_of(&gui), at);
        change(&mut gui);
        drawn(&mut gui);
        if !gui.queue_open {
            rig.part = part(100, 30, false, false, false);
        }
        let shot = rig.pass(&wall_of(&gui), vec![button(at, true)]);
        assert!(cards_of(&shot).iter().any(|(_, rect)| rect.contains(at)), "a card stands there");
        shot.presses.into_iter().map(|(_, act)| act).collect::<Vec<_>>()
    };
    let wall = || shown(wall_gui(24));
    let vela = || shown(artist_gui("Vela", vec![album("One", "Vela", 2019, None); 24]));
    let again = |gui: &mut Gui| {
        let albums = gui.app.albums.clone().expect("the wall's list");
        land(gui, LibraryData::Albums(albums));
    };
    assert_eq!(across(wall(), 1, &|_| ()), [Act::AlbCell(1)], "the wall stands still");
    assert_eq!(across(wall(), 1, &|gui| gui.app.library.apply_filter("album 0".into())), [Act::AlbCell(1)], "ten left, the second still second");
    // Folded, the queue widens the wall to five columns: the first card
    // stands where it did.
    assert_eq!(across(wall(), 0, &|gui| gui.queue_open = false), [Act::AlbCell(0)], "a wider page");
    let turned = |gui: &mut Gui| {
        gui.act(Act::AlbPage(1));
    };
    assert_eq!(across(wall(), 1, &turned), [], "a page turned");
    assert_eq!(across(wall(), 1, &|gui| gui.app.library.apply_filter("album 1".into())), [], "a filter's keystroke");
    assert_eq!(across(wall(), 1, &again), [], "the list landed again");
    let other = |gui: &mut Gui| {
        gui.act(Act::LibBack);
        let effects = gui.app.open_library_node(LibraryNode::Artist("Orbit".into()), false);
        gui.pend(effects);
        land(gui, LibraryData::Albums(vec![album("Two", "Orbit", 2019, None); 24]));
    };
    assert_eq!(across(vela(), 1, &other), [], "another artist's wall");
    let mut asked = wall_gui(1);
    (asked.app.albums, asked.app.library.loading) = (None, true);
    let landed = |gui: &mut Gui| land(gui, LibraryData::Albums(vec![album("One", "Vela", 2019, None); 24]));
    assert_eq!(across(shown(asked), 1, &landed), [], "no card there as the hand came down");
}

/// A wall with no card says why. While its list is first on its way line one
/// is its name, the Albums room's in the semibold or the artist's after his
/// way back, and nothing else: no count, no opener, no pager, no line two and
/// no strip, with "loading albums…" in the searching shape under the line kept
/// for the moods'; where the list did not come, "Nothing here yet" is there,
/// dim. An empty library says so, dim; a filter or a mood that left
/// nothing says "(nothing here)" instead, the count, the filter, the opener
/// and the moods' strip standing over it to let it go, the pager gone; and so
/// the artists' walls say. With no session the Albums room is its name, dim,
/// over what every room says then. Guards "0 albums" over a wall still on its
/// way, a wall that loads for ever, and a mood with no way back out of it.
#[test]
fn a_wall_says_why_it_has_no_card_to_show() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut says = |gui: Gui, what: &str, line: Rangef, words: &str, ink: egui::Color32| -> Shot {
        let gui = shown(gui);
        let shot = rig.rest(&wall_of(&gui), AWAY);
        let said = shot.text(words);
        let from = if ink == pal.accent { LEFT + 78.0 } else { LEFT };
        assert!(said.ink == ink && near(said.rect.min.x, from) && near(said.baseline, rig.baseline(line)), "{what}: {said:?} on {line:?}");
        assert!(cards_of(&shot).is_empty() && shot.texts().iter().all(|text| text.rect.center().y < line.max), "{what}: nothing under it");
        assert!(shot.spot(&Act::AlbPage(1)).is_none() && !shot.has("1/1"), "{what}: no pager");
        shot
    };
    let scored = |mut gui: Gui| {
        gui.app.capabilities.mood_filters = true;
        gui
    };
    let loading = t!("gui.alb.loading").to_string();
    let (empty, nothing) = (t!("gui.alb.empty").to_string(), t!("gui.files.empty").to_string());
    let here = t!("gui.lib.empty").to_string();

    let mut gui = wall_gui(1);
    (gui.app.albums, gui.app.library.loading) = (None, true);
    let shot = says(scored(gui), "the Albums room's, on its way", SECOND, &loading, pal.accent);
    assert!(matches!(&shot.line(ONE)[..], [name] if name.words == "Albums" && name.font == strong(13.0)), "its name alone: {:?}", shot.line(ONE));
    assert!(shot.out.spots.is_empty(), "nothing to press: {:?}", shot.out.spots);
    let mut gui = artist_gui("Vela", Vec::new());
    (gui.app.artist_albums, gui.app.library.loading) = (None, true);
    let shot = says(scored(gui), "an artist's, on its way", FIRST, &loading, pal.accent);
    let line: Vec<String> = shot.line(ONE).into_iter().map(|text| text.words).collect();
    assert_eq!((line, shot.out.spots.len()), (vec!["Artists".to_string(), "Vela".into()], 1), "his way back and his name");

    let mut gui = wall_gui(1);
    gui.app.albums = None;
    says(scored(gui), "the Albums room's, that did not come", SECOND, &here, pal.dim);
    let mut gui = artist_gui("Vela", Vec::new());
    gui.app.artist_albums = None;
    says(scored(gui), "an artist's, that did not come", FIRST, &here, pal.dim);

    let shot = says(wall_gui(0), "an empty library", FIRST, &empty, pal.dim);
    assert!(shot.has("0 albums") && shot.spot(&Act::BarFilter).is_some(), "{:?}", shot.line(ONE));
    says(artist_gui("Vela", Vec::new()), "an artist with none", FIRST, &empty, pal.dim);
    for make in [|| wall_gui(3), || artist_gui("Vela", vec![album("One", "Vela", 2019, None); 3])] {
        let mut gui = make();
        gui.app.library.apply_filter("no such album".into());
        let shot = says(gui, "a filter", FIRST, &nothing, pal.dim);
        assert!(shot.has("0 of 3") && shot.spot(&Act::BarClear).is_some(), "{:?}", shot.line(ONE));
    }
    let mut gui = scored(wall_gui(3));
    let filter = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    let _ = moods::apply(&mut gui, ALBUMS_NAV, moods::RoomMoods { filter, ..Default::default() });
    land(&mut gui, LibraryData::Albums(Vec::new()));
    let shot = says(gui, "a mood", SECOND, &nothing, pal.dim);
    assert!(shot.has("0 albums") && shot.has("Relaxed") && shot.spot(&Act::Mood(MoodAct::Drop)).is_some(), "the strip to let it go");
    assert!(shot.spot(&FILTERS).is_some(), "and the opener");

    let mut gui = scored(wall_gui(3));
    gui.app.connected = false;
    let gui = shown(gui);
    let shot = rig.rest(&wall_of(&gui), AWAY);
    assert!(matches!(&shot.line(ONE)[..], [name] if name.words == "Albums" && name.ink == pal.dim && name.font == body(13.0)), "{:?}", shot.line(ONE));
    assert!(cards_of(&shot).is_empty() && shot.spot(&Act::SrvAdd).is_some(), "no server saved: the way in: {:?}", shot.out.spots);
}

// ── Every face, scale and language ─────────────────────────────────────────

/// What the Albums room, or a list room's drill, has up.
enum Up<'a> {
    Wall(WallFace<'a>),
    Page(AlbumFace<'a>),
}

impl Face for Up<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        match self {
            Up::Wall(wall) => wall.show(ui, cx),
            Up::Page(page) => page.show(ui, cx),
        }
    }
}

/// What `gui` has up, as its frame was last drawn.
fn up(gui: &Gui) -> Up<'_> {
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Wall(view)) => Up::Wall(view),
        Some(RoomView::Album(view)) => Up::Page(view),
        _ => panic!("a wall or an album's page drawn by egui"),
    }
}

/// [`up`] as the window the rig stands for lays it out, in no more room than
/// the frame had: the cards of its page that its grid holds there, in the
/// grid's columns, or as many rows as its part does, as its slot would.
fn fitted<'a>(rig: &Rig, gui: &'a Gui) -> Up<'a> {
    let mut view = up(gui);
    match &mut view {
        Up::Wall(wall) => {
            let holds = grid(&geom(rig.cells, rig.part, wall.lines), rig.cells.ppp);
            if let WallBody::Cards(cards) = &mut wall.body {
                cards.grid = holds;
                cards.visible = &cards.visible[..cards.visible.len().min(holds.capacity())];
            }
        }
        Up::Page(page) => {
            if let Body::Rows(rows) = &mut page.body {
                rows.visible = geom(rig.cells, rig.part, 0).fit.min(rows.entries.len() - rows.first);
            }
        }
    }
    view
}

/// `gui` on a server that filters by mood, its wall asked for again under
/// `filter`, `albums` the answer.
fn under_moods(mut gui: Gui, filter: MoodFilter, albums: Vec<Album>) -> Gui {
    gui.app.capabilities.mood_filters = true;
    let _ = moods::apply(&mut gui, ALBUMS_NAV, moods::RoomMoods { filter, ..Default::default() });
    land(&mut gui, LibraryData::Albums(albums));
    gui
}

/// Every line of a wall and of an album's page keeps the ink of its letters
/// inside it in each of the [`windows`], in the UI face and in Noto Sans where
/// the system has it: line one with the opener and the pager, an artist's and
/// an album's with their ways back, at rest and lit; the filter; the moods'
/// strip and the letters, J and Q among them; a card's name and the line
/// under it, at rest, under the pointer and under the cursor; a song's
/// number, its title and another's name after it; and what either says with
/// nothing to show; with names full of letters that reach down: g, j, p, q,
/// y, brackets, ogoneks and cedillas. The cards stand whole over the bar, as
/// many as the grid counts there, and end in the room at its right. Cards
/// placed on a fraction of a pixel stood a name's feet on the line under it,
/// and a grid counted from the cells' own height would lay a row of them
/// under the bar.
#[test]
fn every_line_of_a_wall_and_an_albums_page_keeps_its_feet_inside_at_every_scale() {
    let _en = in_locale("en");
    let deep = "ypsy jig (quickly), pocz\u{105}tek, can\u{e7}\u{e3}o";
    let mood = MoodFilter::NONE.press(MoodScale::Energy, "aggressive").toggle_tag("party");
    let names = |i: usize| format!("{}{}", char::from(b'A' + (i % 26) as u8), [deep, "g (jq)"][i % 2]);
    let albums = || (0..60).map(|i| album(&names(i), "Quigley (jp)", 1979, None)).collect::<Vec<_>>();
    let wall = || under_moods(wall_gui(1), mood, albums());
    let his = || {
        let mut albums = albums();
        albums[1].artist = Some("Peggy (qj)".into());
        artist_gui("Quigley (jp)", albums)
    };
    let held = |mut gui: Gui| {
        let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
        (wall.cursor, wall.held) = (1, true);
        gui
    };
    let album_page = || {
        let songs = (1..=12).map(|i| song(&names(i as usize), if i % 2 == 0 { "Quigley (jp)" } else { "Peggy (qj)" }, (Some(1 + i / 7), Some(i))));
        page_gui(node("Gypsy (jq)", "Quigley (jp)", Some(1979)), songs.collect())
    };
    let on_a_song = || {
        let mut gui = album_page();
        gui.app.library.state.select(Some(3));
        gui.albums.wall.tracks.held = true;
        gui
    };
    let filtered = |mut gui: Gui, needle: &str| {
        gui.app.library.apply_filter(needle.into());
        gui
    };
    let waiting = |mut gui: Gui| {
        gui.app.capabilities.mood_filters = true;
        (gui.app.albums, gui.app.artist_albums) = (None, None);
        gui
    };
    let opening = || {
        let mut gui = wall_gui(1);
        gui.act(Act::AlbCell(0));
        gui
    };
    // What the pointer is brought to, off the room or on a control of it.
    let on = |act: Act| move |shot: &Shot| shot.spot(&act).unwrap_or_else(|| panic!("{act:?} stands")).center();
    type At = Box<dyn Fn(&Shot) -> Pos2>;
    let away = || -> At { Box::new(|_| AWAY) };
    // Made one at a time: a table of as many Guis would not stand on a test
    // thread's stack.
    type Case<'a> = (&'static str, &'a dyn Fn() -> Gui, At);
    let cases: [Case; 21] = [
        ("sixty albums", &wall, away()),
        ("a card lit", &wall, Box::new(on(Act::AlbCell(0)))),
        ("a card held", &|| held(wall()), away()),
        ("the opener lit", &wall, Box::new(on(FILTERS))),
        ("an arrow lit", &wall, Box::new(on(Act::AlbPage(1)))),
        ("the moods' strip lit", &wall, Box::new(|shot| shot.text("Aggressive \u{b7} Party").rect.center())),
        ("J lit", &wall, Box::new(|shot| shot.text("J").rect.center())),
        ("Q lit", &wall, Box::new(|shot| shot.text("Q").rect.center())),
        ("a filter kept", &|| filtered(wall(), "jig (q"), away()),
        ("a wall on its way", &|| waiting(wall_gui(1)), away()),
        ("a mood nothing matches", &|| under_moods(wall_gui(1), mood, Vec::new()), away()),
        ("an artist's wall", &his, away()),
        ("his way back lit", &|| held(his()), Box::new(on(Act::LibBack))),
        ("an album", &album_page, away()),
        ("its way back lit", &album_page, Box::new(on(Act::LibBack))),
        ("a song lit", &album_page, Box::new(on(opens(1)))),
        ("a song held", &on_a_song, away()),
        ("a song found", &|| filtered(album_page(), "peggy"), away()),
        ("no song found", &|| filtered(album_page(), "no such song"), away()),
        ("an album on its way", &opening, away()),
        ("an album with no songs", &|| page_gui(node("Gypsy (jq)", "Quigley (jp)", None), Vec::new()), away()),
    ];
    let cases: Vec<(&str, Gui, At)> = cases.into_iter().map(|(what, make, at)| (what, shown(make()), at)).collect();
    for ((face, fonts), (window, cells, part)) in faces().iter().flat_map(|face| windows().into_iter().map(move |window| (face, window))) {
        let mut rig = Rig { cells, part, ..Rig::new() };
        if let Some(fonts) = fonts {
            rig.ctx.set_fonts(fonts.clone());
            rig.ruler.set_fonts(fonts.clone());
        }
        for (what, gui, at) in &cases {
            let what = format!("{face}, {window}, {what}");
            let view = fitted(&rig, gui);
            let at = at(&rig.rest(&view, AWAY));
            let shot = rig.rest(&view, at);
            assert_eq!(shot.hand(), at != AWAY, "{what}: lit");
            // While its list is on its way a wall has no line two.
            let (lines, least) = match &view {
                Up::Wall(wall) => (wall.lines, if wall.controls.is_some() { 4 } else { 2 }),
                Up::Page(_) => (0, 4),
            };
            let stands = geom(cells, part, lines);
            let cards: Vec<egui::Rect> = cards_of(&shot).into_iter().map(|(_, rect)| rect).collect();
            let words = cards.iter().flat_map(|card| [(100.0, 116.0), (116.0, 132.0)].map(|(from, to)| Rangef::new(card.min.y + from, card.min.y + to)));
            let row = |k: usize| Rangef::new(stands.rows.min.y + 20.0 * k as f32, stands.rows.min.y + 20.0 * (k + 1) as f32);
            let rows = (0..if cards.is_empty() { stands.fit } else { 0 }).map(row);
            let strips = stands.strips.into_iter().flatten();
            let bands: Vec<Rangef> = [stands.line_one, stands.line_two].into_iter().chain(strips).chain(words).chain(rows).collect();
            let texts = feet_inside(&shot, cells.ppp, &bands, &what);
            assert!(texts >= least, "{what}: {texts} lines drawn");

            let Up::Wall(WallFace { body: WallBody::Cards(page), .. }) = &view else { continue };
            assert!(cards.len() == page.visible.len() && cards.len() >= page.grid.cols, "{what}: {} cards in {:?}", cards.len(), page.grid);
            let pixel = 1.0 / cells.ppp + 0.01;
            let over_the_bar = |card: &egui::Rect| card.max.y <= cells.rect(part).max.y + pixel && card.max.x <= stands.right - 8.0 + pixel;
            assert!(cards.iter().all(over_the_bar), "{what}: whole, in the room: {cards:?}");
        }
    }
}

/// In every language the words of a wall and of an album's page stand whole,
/// or cut with an ellipsis, inside the room and the boxes they are given, at
/// the window's opening size and wide. On line one the room's name, the
/// opener, the pager, the way back and the counts are whole (the Albums
/// room's count cuts itself, `cut_count`), and an artist's, an album's and a
/// credit's names alone are cut; on line two, a kept filter. Under them the
/// moods' strip, every mood chosen, over the letters; the cards' names and
/// the lines under them, each within its cover's width, the name-less
/// bucket's among them; a song's number, its title and another's name after
/// it; and what either says with its list on its way, with none, with one a
/// filter or a mood emptied, or no session. No words on a line run over the
/// next, no control reaches past 8 in from the room's right, and each
/// tooltip is whole inside the window: the letters', a cut strip's, and an
/// album's verbs'. A language whose words outran their box would run over the
/// next, or out of the room, whose edge would cut them with nothing to say
/// so.
#[test]
fn every_language_lays_the_walls_and_album_pages_out_inside_their_columns() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    const LONG: &str = "The Boukmanflow Collective And All Of Their Friends From The Far Side Of The Harbour";
    let long_filter = "a filter that runs on long past the room a kept filter's chip has";
    let filtered = |mut gui: Gui, needle: &str| {
        gui.app.library.apply_filter(needle.into());
        gui
    };
    let scored = |mut gui: Gui| {
        gui.app.capabilities.mood_filters = true;
        gui
    };
    // A wall's albums: one with no name, one with nothing but long ones.
    let albums = |n: usize| {
        let mut albums: Vec<Album> = (0..n).map(|i| album(&format!("{} {i}", char::from(b'A' + (i * 26 / n) as u8)), "Vela", 2019, None)).collect();
        if let [bucket, long, ..] = &mut albums[..] {
            bucket.name = None;
            (long.name, long.artist) = (Some(LONG.into()), Some(LONG.into()));
        }
        albums
    };
    let last = |mut gui: Gui| {
        let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
        wall.page = 9_999;
        gui
    };
    let wall = |n: usize| under_moods(wall_gui(1), MoodFilter::NONE, albums(n));
    let inside = |name: &str, credit: &str, n: u32| {
        let mut songs = numbered_songs(n);
        for song in songs.iter_mut().take(2) {
            (song.metadata.title, song.metadata.artist) = (Some(LONG.into()), Some(LONG.into()));
        }
        page_gui(node(name, credit, Some(2019)), songs)
    };
    let typing = || {
        let mut gui = filtered(wall(1234), "night");
        gui.app.filtering = true;
        gui
    };
    let asked = |mut gui: Gui| {
        (gui.app.albums, gui.app.artist_albums) = (None, None);
        gui
    };
    let opening = || {
        let mut gui = artist_gui("Vela", albums(3));
        gui.act(Act::AlbCell(2));
        gui
    };
    let away = |connecting: bool, server: &str| {
        let mut gui = wall(30);
        (gui.app.connected, gui.app.connecting) = (false, connecting);
        (gui.app.session.server, gui.app.session.server_id) = (server.into(), server.into());
        gui
    };
    const HOST: &str = "http://host:3000";
    // Made one at a time: a table of as many Guis would not stand on a test
    // thread's stack.
    let rooms: [(&str, &dyn Fn() -> Gui); 26] = [
        ("the albums", &|| wall(1234)),
        ("the last page", &|| last(wall(1234))),
        ("no moods to filter by", &|| wall_gui(1234)),
        ("\"1\" kept", &|| filtered(wall(1234), "1")),
        ("a long filter kept", &|| filtered(wall(1234), long_filter)),
        ("the filter open", &typing),
        ("every mood, over the letters", &|| under_moods(wall_gui(1), everything(), albums(1234))),
        ("every mood, nothing left", &|| under_moods(wall_gui(1), everything(), Vec::new())),
        ("an empty library", &|| scored(wall_gui(0))),
        ("the albums on their way", &|| asked(scored(wall_gui(1)))),
        ("Vela's wall", &|| scored(artist_gui("Vela", albums(1234)))),
        ("his last page", &|| last(artist_gui("Vela", albums(1234)))),
        ("a long name's wall", &|| artist_gui(LONG, albums(40))),
        ("a long name's on their way", &|| asked(artist_gui(LONG, Vec::new()))),
        ("nothing of his", &|| filtered(artist_gui("Vela", albums(40)), "no such album")),
        ("an artist with none", &|| artist_gui("Vela", Vec::new())),
        ("an album", &|| inside("Cassini", "Vela", 1234)),
        ("an album of a long name", &|| inside(LONG, "Vela", 12)),
        ("an album of a long credit", &|| inside("Cassini", LONG, 12)),
        ("an album, \"1\" kept", &|| filtered(inside("Cassini", "Vela", 1234), "1")),
        ("an album, a long filter kept", &|| filtered(inside("Cassini", "Vela", 12), long_filter)),
        ("an album of his, its songs on their way", &opening),
        ("an album with no songs", &|| page_gui(node("Cassini", "Vela", Some(2019)), Vec::new())),
        ("a connect out", &|| away(true, HOST)),
        ("a server that would not answer", &|| away(false, HOST)),
        ("none saved", &|| away(false, "")),
    ];

    for (w, h) in [(100, 30), (160, 50)] {
        let mut rig = Rig::sized(w, h, true);
        let part = rig.cells.rect(rig.part);
        let end = part.max.x - 8.0;
        for (what, make) in rooms {
            let mut gui = make();
            (gui.chrome.forced, gui.queue_open) = (Some(FRAME), true);
            draw_at(&mut gui, w, h);
            let view = up(&gui);
            let (controls, lines, listed) = match &view {
                Up::Wall(wall) => (wall.controls.is_some(), wall.lines, false),
                Up::Page(page) => (true, 0, matches!(page.body, Body::Rows(_))),
            };
            let top = geom(rig.cells, rig.part, lines).rows.min.y;
            // The first card, or the second row.
            let over = pos2(LEFT + 60.0, top + 30.0);
            for (at, under) in [(AWAY, "at rest"), (over, "the pointer on it")] {
                let what = format!("{locale}, {w}x{h}, {what}, {under}");
                let shot = rig.rest(&view, at);
                whole_or_cut(&shot, part, &what);
                let cut = |line: Rangef| shot.line(line).into_iter().filter(|text| text.cut).map(|text| text.words).collect::<Vec<_>>();
                assert!(cut(ONE).iter().all(|words| words.contains(LONG)), "{what}: a name alone gives way: {:?}", cut(ONE));
                // Where there is no line two, what the room says may stand there.
                assert!(!controls || cut(TWO).iter().all(|words| words == long_filter), "{what}: a kept filter alone gives way: {:?}", cut(TWO));
                let cards = cards_of(&shot);
                let strips = (0..lines).map(|k| Rangef::new(80.0 + 20.0 * k as f32, 100.0 + 20.0 * k as f32));
                let rows = (0..).map(|k| Rangef::new(top + 20.0 * k as f32, top + 20.0 * (k + 1) as f32)).take_while(|line| cards.is_empty() && line.max <= part.max.y);
                for line in [ONE, TWO].into_iter().chain(strips).chain(rows) {
                    let on = shot.line(line);
                    for pair in on.windows(2) {
                        assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                    }
                    let within = if line.min >= top && listed { part.max.x - 18.0 } else { end };
                    assert!(on.last().is_none_or(|last| last.rect.max.x <= within + 0.5), "{what}: {line:?} ends by {within}: {on:?}");
                }
                for (_, card) in &cards {
                    let says: Vec<Drawn> = shot.texts().into_iter().filter(|text| card.contains(text.rect.center())).collect();
                    assert!(!says.is_empty() && says.iter().all(|text| text.rect.min.x >= card.min.x - 0.01 && text.rect.max.x <= card.max.x + 0.01), "{what}: in {card:?}: {says:?}");
                }
                for (rect, act) in &shot.out.spots {
                    assert!(part.contains_rect(*rect) && rect.max.x <= end + 0.01, "{what}: {act:?} in the room, 8 in: {rect:?}");
                }
            }
        }

        // Each tooltip, whole: the rest of these rooms' controls have none.
        let what = format!("{locale}, {w}x{h}");
        let mut hung = |mut gui: Gui, at: Pos2, find: &dyn Fn(&Shot) -> Vec<Pos2>| {
            (gui.chrome.forced, gui.queue_open) = (Some(FRAME), true);
            draw_at(&mut gui, w, h);
            let shot = rig.rest(&up(&gui), at);
            let points = find(&shot);
            for at in &points {
                tips_whole(&mut rig, &up(&gui), *at, &what);
            }
            points.len()
        };
        let all = |shot: &Shot, of: fn(&Act) -> bool| shot.out.spots.iter().filter(|(_, act)| of(act)).map(|(rect, _)| rect.center()).collect::<Vec<_>>();
        let letters = hung(wall(1234), AWAY, &|shot| all(shot, |act| matches!(act, Act::AlbJump(_))));
        // Where it is whole it has none.
        let run: String = moods::strip_run(everything(), locale).into_iter().map(|(words, _)| words).collect();
        let _ = hung(under_moods(wall_gui(1), everything(), albums(40)), AWAY, &|shot| {
            Some(shot.text(&run)).filter(|run| run.cut).map(|run| run.rect.center()).into_iter().collect()
        });
        let of_songs = |act: &Act| matches!(act, Act::BarFilter | Act::BarPlay | Act::PaneRow(_, _, RowVerb::Now | RowVerb::Next | RowVerb::Queue) | Act::More(..));
        let verbs = hung(inside("Cassini", "Vela", 12), on_row(2), &|shot| all(shot, of_songs));
        assert_eq!((letters, verbs), (27, 6), "{what}: the letters', and the filter's, play's and a song's four");
    }
}
