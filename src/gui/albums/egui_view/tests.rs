//! The walls and the album's page as rooms egui draws, headless: the grid
//! their readers go by, and what the frame's slot lays out and does for them
//! where the cells would draw them. No window stands, so the slot lays out on
//! the opening size's cells; the grid's arithmetic is asked of other windows
//! and scales by itself. Then their faces alone, on the rig the browse rooms'
//! share (`browse::egui_view::tests`), handed a view read off a Gui the cells
//! drew.

use egui::{PointerButton, Pos2, Rangef, Stroke};
use ratatui::layout::Rect;
use rust_i18n::t;

use super::super::tests::{Stand, album, artist_gui, every_way_in_reaches_its_card, page_gui, song, stand_gui, stands, wall_gui};
use super::super::{Grid, shape, wall_albums, wall_ref};
use super::*;
use crate::api::types::{AlbumCredit, MoodFilter, Track};
use crate::gui::browse::egui_view::geom;
use crate::gui::browse::egui_view::tests::*;
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{self, Room, RoomSlot};
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::Pal;
use crate::gui::{ALBUMS_NAV, Act, Faces, Gui, List, RowVerb, keep_doors};
use crate::setup::tests::in_locale;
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
                };
                let stands = fit(ui, &line, named);
                let credited = stands.title.len() > name.len();
                if credit.is_some() && !named && !credited {
                    assert_eq!(stands, fit(ui, &Line { credit: None, ..line }, false), "{name} in {room}: as with no credit");
                }
                let Stands { short, title, room: given, year, count } = stands;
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
