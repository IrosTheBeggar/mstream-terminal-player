//! Search as a room egui draws, headless: what the frame's slot lays out and
//! does for it where the cells would draw it. No window stands, so the slot
//! lays out on the opening size's cells, 8 by 16 points each. Then its face
//! alone, on the rig the browse rooms' share (`browse::egui_view::tests`),
//! handed the view read off a Gui the cells drew.

use egui::{FontId, Stroke};
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Position;

use super::super::tests::{
    GROWING, LOCALES, Place, album_row, albums_of, found, grown, hits, key, land, land_drill, landed, letters, lyrics, open, places, song_row,
    songs_of, stage, type_search,
};
use super::*;
use crate::gui::browse::egui_view::tests::*;
use crate::gui::keep_doors::tests::{job, land_lookups, own_gui, peer_gui};
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{self, Room, RoomSlot};
use crate::gui::window::studio::{Pal, body, mono, strong};
use crate::gui::{FILES_NAV, Gui, List, PLAYLISTS_NAV, RowVerb, SEARCH_NAV};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Entry, SearchPhase, SonicSide, Tab};
use crate::tui::worker::Event;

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

// ── The face ────────────────────────────────────────────────────────────────

/// The bands of the room's own pieces at 100×30 with the queue open: the
/// field, the chips and the place line.
const FIELD: egui::Rect = egui::Rect { min: Pos2 { x: LEFT, y: 32.0 }, max: Pos2 { x: END, y: 66.0 } };
const CHIPS: Rangef = Rangef { min: 74.0, max: 94.0 };
const SAYS: Rangef = Rangef { min: 96.0, max: 116.0 };

impl Face for SearchView<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        super::show(ui, self, cx)
    }
}

/// The room's view of `gui` after a frame of it at 100×30.
fn room(gui: &mut Gui) -> SearchView<'_> {
    gui.chrome.forced = Some(FRAME);
    drawn(gui);
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Search(view)) => view,
        _ => panic!("Search drawn by egui"),
    }
}

/// [`landed`] with the cursor down, which its Enter left up.
fn at_the_menu(counts: [usize; 5]) -> Gui {
    let mut gui = landed(counts);
    key(&mut gui, KeyCode::Esc);
    gui
}

/// The field at rest is the Search board's: from the room's left to 8 in from
/// its right however wide the window is, 34 tall on the room's first row, in
/// the strong edge, the 14-point glass 10 in and the words searched 30 in, at
/// 14 points in the text colour, cut with an ellipsis where they are too long
/// and on one line whatever was pasted. Empty, it says what it is for, dim.
/// Under the pointer its edge is dim, with the hand and the cells' tooltip,
/// the key in it while key hints are on; and the whole of it is one press that
/// opens the box. Guards a field whose glass or far end takes no press.
#[test]
fn the_field_at_rest_is_the_boards_and_one_press_opens_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = at_the_menu([2, 2, 3, 1, 1]);
    let mut rig = Rig::new();
    let view = room(&mut gui);
    let shot = rig.rest(&view, AWAY);
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.edge_strong)), [FIELD], "its edge");
    let glass = shot.inked_in(egui::Rect::from_min_size(pos2(LEFT + 10.0, 42.0), egui::Vec2::splat(14.0)));
    assert!(glass.len() == 2 && glass.iter().all(|(.., ink)| *ink == pal.dim), "its glass: {glass:?}");
    let words = shot.text("moon");
    assert!(near(words.rect.min.x, LEFT + 30.0) && words.font == body(14.0) && words.ink == pal.text, "{words:?}");
    let baseline = rig.measure(|ui| studio::caps_mid(ui, FIELD.y_range(), &body(14.0)) + studio::centred_baseline(ui, 14.0));
    assert!(near(words.baseline, baseline), "by their capitals: {} on {baseline}", words.baseline);
    assert_eq!((shot.out.caret, shot.spot(&Act::EditQuery)), (None, Some(FIELD)));

    let hot = rig.rest(&view, pos2(END - 4.0, 64.0));
    assert!(hot.outlined(Stroke::new(1.0, pal.dim)) == [FIELD] && hot.hand(), "lit at its far end");
    for at in [FIELD.min + egui::vec2(2.0, 2.0), pos2(LEFT + 16.0, 49.0), words.rect.center(), pos2(END - 4.0, 64.0)] {
        assert_eq!(rig.press(&view, at).presses, [(at, Act::EditQuery)], "at {at:?}");
    }
    for (hints, says) in [(false, "Edit the search"), (true, "Edit the search \u{2014} /")] {
        rig.key_hints = hints;
        let _ = rig.rest(&view, AWAY);
        let _ = rig.rest(&view, words.rect.center());
        rig.dwell();
        assert_eq!(rig.pass(&view, Vec::new()).tip().as_deref(), Some(says), "key hints {hints}");
    }

    let mut wide = Rig::sized(160, 50, true);
    assert_eq!(wide.rest(&view, AWAY).spot(&Act::EditQuery).map(|rect| rect.width()), Some(848.0), "as wide as the room");

    // Too long, and with a line break in it.
    gui.app.query = format!("night\ndrive {}", "to the far side of the moon and back ".repeat(4));
    let view = room(&mut gui);
    let shot = rig.rest(&view, AWAY);
    let words = shot.texts().into_iter().find(|text| FIELD.contains(text.rect.center())).expect("its words");
    assert!(words.cut && words.words.starts_with("nightdrive to") && words.rect.max.x <= END - 10.0 + 0.5, "{words:?}");

    gui.app.query.clear();
    let shot = rig.rest(&room(&mut gui), AWAY);
    let asks = shot.text("(type to search)");
    assert!(near(asks.rect.min.x, LEFT + 30.0) && asks.ink == pal.dim, "{asks:?}");
}

/// While the box takes the keys the field wears the accent's edge, wherever
/// the pointer is, and the steady caret after what was typed, where the host
/// is told it stands. Before a letter it is the caret alone, in the cell the
/// slot notes before any pass, with no placeholder under what the input method
/// composes. Words too long for it are windowed to the caret. Its press is
/// listed still, as the cells register it, but promises nothing: no hand, no
/// dim edge, no tooltip over the words being typed. What the input method
/// composes stands underlined before the caret, and not under a modal, whose
/// it is. Guards a box that loses the typing's look under a resting pointer.
#[test]
fn the_open_box_wears_the_accent_and_its_caret_wherever_the_pointer_is() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = at_the_menu([2, 2, 3, 1, 1]);
    type_search(&mut gui, "cassini");
    let mut rig = Rig::new();
    let wide = rig.width("cassini", body(14.0));
    for at in [AWAY, FIELD.center()] {
        let view = room(&mut gui);
        let _ = rig.rest(&view, at);
        rig.dwell();
        let shot = rig.pass(&view, Vec::new());
        assert_eq!(shot.outlined(Stroke::new(1.0, pal.accent)), [FIELD], "{at:?}: the accent's edge");
        assert!(shot.outlined(Stroke::new(1.0, pal.dim)).is_empty() && !shot.hand(), "{at:?}");
        assert_eq!((shot.out.tip, shot.out.wake), (None, None), "{at:?}: no tooltip, nor one owed");
        assert_eq!(shot.spot(&Act::EditQuery), Some(FIELD), "{at:?}: its press listed");
        let foot = shot.out.caret.expect("its caret's foot");
        assert!((foot.x - (LEFT + 30.0 + wide)).abs() <= 1.0 && foot.y > 49.0 && foot.y < 66.0, "{at:?}: after the words: {foot:?}");
        let bars: Vec<egui::Rect> = shot.fills(pal.accent).into_iter().filter(|rect| near(rect.width(), 1.0)).collect();
        assert!(matches!(bars[..], [bar] if near(bar.max.y, foot.y) && near(bar.min.x, foot.x)), "{at:?}: {bars:?}");
    }
    let at = FIELD.center();
    assert_eq!(rig.press(&room(&mut gui), at).presses, [(at, Act::EditQuery)], "the room's press");

    gui.ui.set_composition("\u{306a}\u{306b}");
    let shot = rig.rest(&room(&mut gui), AWAY);
    let line = shot.text("cassini\u{306a}\u{306b}");
    assert_eq!(line.underlined, ["\u{306a}\u{306b}"], "what is composed, after what was typed");
    assert!(shot.out.caret.expect("the caret").x >= line.rect.max.x - 1.0, "and the caret after it");
    gui.device.quit_gate = true;
    assert!(rig.rest(&room(&mut gui), AWAY).has("cassini"), "the quit's gate has the keys, and the composition");
    gui.device.quit_gate = false;
    gui.ui.set_composition("");

    gui.app.query = "to the far side of the moon and back again ".repeat(3);
    let shot = rig.rest(&room(&mut gui), AWAY);
    let (foot, line) = (shot.out.caret.expect("the caret"), shot.text(&gui.app.query));
    assert!(foot.x > END - 60.0 && foot.x <= END - 10.0 + 1.0 && line.rect.min.x < LEFT && !line.cut, "windowed to the caret: {foot:?} {line:?}");

    gui.app.query.clear();
    let start = opening(&mut gui).caret.expect("the slot's note").0;
    let shot = rig.rest(&room(&mut gui), AWAY);
    assert!(!shot.has("(type to search)"), "no placeholder");
    let foot = shot.out.caret.expect("the caret alone");
    assert_eq!((foot.x, crate::gui::window::panel::caret_cell(foot, rig.cells.points, rig.cells.grid)), (LEFT + 30.0, start), "where the slot noted it");
}

/// The chips stand on the board's line from the room's left, each called what
/// its class is called everywhere, in the ok green while it is on and dim
/// while it is off. A press on one is that class's, the pointer lights an off
/// one alone, and neither hangs a tooltip. The keyboard's look is round the
/// one the hand is on only while the hand is up. Inside a class they stand
/// where they stood and work the same. Guards a press that lands on the chip
/// beside it, and a chip ringed with the hand down, where `t` does not flip.
#[test]
fn the_chips_say_which_classes_are_on_and_each_takes_its_own_press() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = at_the_menu([2, 2, 3, 1, 1]);
    gui.act(Act::Chip(3));
    let mut rig = Rig::new();
    let names = ["Artists", "Albums", "Titles", "Files", "Lyrics"];
    let boxes = |shot: &Shot| (0..names.len()).map(|i| shot.spot(&Act::Chip(i)).expect("a chip")).collect::<Vec<_>>();
    let view = room(&mut gui);
    let shot = rig.rest(&view, AWAY);
    let stood = boxes(&shot);
    assert!(near(stood[0].min.x, LEFT) && stood.iter().all(|rect| rect.y_range() == CHIPS), "{stood:?}");
    assert!(stood.windows(2).all(|pair| near(pair[1].min.x - pair[0].max.x, 6.0)), "{stood:?}");
    for (i, name) in names.into_iter().enumerate() {
        let drawn = shot.texts().into_iter().find(|text| text.words == name && stood[i].contains(text.rect.center()));
        let drawn = drawn.unwrap_or_else(|| panic!("{name} on its chip"));
        assert_eq!(drawn.ink, if i == 3 { pal.dim } else { pal.ok }, "{name}");
        let hot = rig.rest(&view, stood[i].center());
        let lit = hot.texts().into_iter().find(|text| text.words == name && stood[i].contains(text.rect.center())).expect("its name");
        assert!(lit.ink == if i == 3 { pal.text } else { pal.ok } && hot.hand(), "{name} under the pointer");
        rig.dwell();
        assert_eq!(rig.pass(&view, Vec::new()).out.tip, None, "{name}: no tooltip");
        let at = stood[i].center();
        assert_eq!(rig.press(&view, at).presses, [(at, Act::Chip(i))], "{name}");
    }
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).is_empty(), "no chip ringed with the hand down");

    key(&mut gui, KeyCode::Right);
    assert!(gui.chip_held && gui.chip == 3, "the hand up where the press left it");
    let shot = rig.rest(&room(&mut gui), AWAY);
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.accent)), [stood[3]], "the hand's own chip");
    assert_eq!(boxes(&shot), stood);

    key(&mut gui, KeyCode::Esc);
    open(&mut gui, 2);
    let view = room(&mut gui);
    let at = stood[1].center();
    assert_eq!(rig.press(&view, at).presses, [(at, Act::Chip(1))], "inside a class");
    assert_eq!(boxes(&rig.rest(&view, AWAY)), stood, "where they stood");
}

/// The line under the chips at each step of the drill: at the menu what the
/// search found, dim, its figure in the monospace, and no button; inside a
/// class the way back, the small pointer, the class and its count; nothing
/// while a search is out, after one failed, and before the first. The way back
/// takes its press over its chevron and its word, lights both, and is a button
/// of its own at each step: a press aimed at a class's and heard once the menu
/// or the artist stands there works nothing. Guards two steps out for one
/// press.
#[test]
fn the_line_under_the_chips_says_the_place_and_its_way_back_is_each_steps_own() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = at_the_menu([2, 2, 3, 1, 1]);
    let mut rig = Rig::new();
    let baseline = rig.baseline(SAYS);
    let shot = rig.rest(&room(&mut gui), AWAY);
    let line = shot.line(SAYS);
    assert_eq!(line.iter().map(|text| text.words.as_str()).collect::<Vec<_>>(), ["9 matches"]);
    assert!(near(line[0].rect.min.x, LEFT) && line[0].font == mono(12.0) && line[0].inks.iter().all(|ink| *ink == pal.dim), "{line:?}");
    assert!(near(line[0].baseline, baseline) && shot.spot(&Act::SearchBack).is_none());

    open(&mut gui, 0);
    let view = room(&mut gui);
    let shot = rig.rest(&view, AWAY);
    let line = shot.line(SAYS);
    assert_eq!(line.iter().map(|text| text.words.as_str()).collect::<Vec<_>>(), ["9 matches", "Artists", "2 items"]);
    assert!(line.iter().all(|text| near(text.baseline, baseline)), "{line:?}");
    let way = egui::Rect::from_x_y_ranges(LEFT..=AFTER_BACK + rig.word_width("9 matches"), SAYS);
    assert!(shot.spot(&Act::SearchBack).is_some_and(|rect| same(rect, way)), "{:?}", shot.spot(&Act::SearchBack));
    assert!((line[0].font.clone(), line[0].ink) == (body(13.0), pal.dim), "one word in one face, its figure too");
    assert!((line[1].font.clone(), line[1].ink) == (strong(13.0), pal.text) && near(line[1].rect.min.x, way.max.x + 21.0), "{line:?}");
    assert!(near(line[2].rect.max.x, END), "{line:?}");
    for at in [pos2(LEFT + 10.0, SAYS.center()), line[0].rect.center()] {
        let hot = rig.rest(&view, at);
        let word: (FontId, egui::Color32) = hot.line(SAYS).first().map(|text| (text.font.clone(), text.ink)).expect("its word");
        assert!(word == (strong(13.0), pal.text) && hot.hand(), "lit at {at:?}");
        assert_eq!(rig.press(&view, at).presses, [(at, Act::SearchBack)], "at {at:?}");
    }
    let at = line[1].rect.center();
    assert!(!rig.rest(&view, at).hand() && rig.press(&view, at).presses.is_empty(), "the class's name is no button");

    // Aimed at the class's way back, heard once the menu stands, which has
    // none; and where an artist's stands.
    let at = pos2(LEFT + 10.0, SAYS.center());
    let _ = rig.rest(&view, at);
    key(&mut gui, KeyCode::Char('h'));
    let menu = room(&mut gui);
    assert!(menu.depth == 0 && rig.pass(&menu, vec![button(at, true)]).presses.is_empty(), "nobody's at the menu");
    let _ = rig.pass(&menu, vec![button(at, false)]);
    open(&mut gui, 0);
    let _ = rig.rest(&room(&mut gui), at);
    open(&mut gui, 1);
    let artist = room(&mut gui);
    assert!(artist.depth == 2 && rig.pass(&artist, vec![button(at, true)]).presses.is_empty(), "nobody's");
    let _ = rig.pass(&artist, vec![button(at, false)]);
    assert_eq!(rig.press(&artist, at).presses, [(at, Act::SearchBack)], "its own once it has stood there");

    type_search(&mut gui, "light");
    key(&mut gui, KeyCode::Enter);
    let nothing = |gui: &mut Gui, rig: &mut Rig, what: &str| {
        let shot = rig.rest(&room(gui), AWAY);
        assert!(shot.line(SAYS).is_empty() && shot.spot(&Act::SearchBack).is_none(), "{what}: {:?}", shot.line(SAYS));
    };
    nothing(&mut gui, &mut rig, "a search out");
    land(&mut gui, "light", hits([0; 5]));
    nothing(&mut gui, &mut rig, "one that found nothing");
    let mut gui = stage();
    gui.act(Act::Nav(SEARCH_NAV));
    nothing(&mut gui, &mut rig, "never asked");
}

impl Place {
    /// What stands in `room` points, worked out apart from the code that draws
    /// it: whether the way back keeps its word, the name with what credit is
    /// said, whether that is cut, and whether the year and the count stand.
    /// The order is the cells' (`Place::stands`), each piece as wide as it is
    /// drawn, 16 points before the count, a credit cut to 96 at the least.
    fn stands_in(&self, rig: &Rig, room: f32) -> (bool, String, bool, bool, bool) {
        let wide = |words: &str| rig.width(words, strong(13.0));
        let year = self.year.map_or(0.0, |year| rig.count_width(year));
        let count = self.count.as_deref().map_or(0.0, |count| rig.count_width(count) + 16.0);
        let whole = 24.0 + rig.word_width(&self.back) + 21.0;
        let tries = [(whole, year, count), (whole, year, 0.0), (whole, 0.0, 0.0), (24.0, 0.0, 0.0)];
        let steps = |name: &str| {
            let stood = tries.into_iter().find(|(lead, year, count)| lead + wide(name) + year + count <= room)?;
            Some((stood.0 == whole, name.to_string(), false, stood.1 > 0.0, stood.2 > 0.0))
        };
        let bare = || steps(&self.name).unwrap_or_else(|| (false, self.name.clone(), true, false, false));
        let Some(credit) = self.credit else { return bare() };
        if self.named && let Some(said) = steps(&self.name) && said.0 {
            return said;
        }
        let both = format!("{} \u{2014} {credit}", self.name);
        steps(&both).unwrap_or_else(|| {
            let least = 24.0 + wide(&self.name) + wide(" \u{2014} ") + wide(credit).min(96.0);
            if least <= room { (false, both, true, false, false) } else { bare() }
        })
    }
}

/// The place line in rooms from 116 cells of 8 points wide down to 38, under
/// the narrowest there is (47 cells at 150 %, 306 points), in ten languages,
/// over names short, long, Japanese and joined: what
/// does not fit goes in the album page's one order, no piece ever meets the
/// next nor runs out of the room, 16 points stand before the count, and the
/// way back is there to press whatever went. Every line of it keeps its ink
/// inside its own 20 points. Guards a name under the count in a language whose
/// words outran the points they were measured in.
#[test]
fn the_place_line_gives_way_as_the_album_pages_does_in_every_language() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    for (place, mut gui) in places() {
        let mut rig = Rig::sized(160, 50, true);
        let view = room(&mut gui);
        for width in (38..=116u16).rev().step_by(3) {
            rig.part.width = width;
            let what = format!("{locale}: {} in {width} cells", place.what);
            let end = LEFT + f32::from(width) * 8.0 - 8.0;
            let (worded, title, cut, dated, counted) = place.stands_in(&rig, end - LEFT);
            let shot = rig.rest(&view, AWAY);
            let line = shot.line(SAYS);
            let said: Vec<&str> = line.iter().map(|text| text.words.as_str()).collect();
            let wanted = [(worded, place.back.as_str()), (true, title.as_str()), (dated, place.year.unwrap_or("")), (counted, place.count.as_deref().unwrap_or(""))];
            assert_eq!(said, wanted.into_iter().filter_map(|(stands, words)| stands.then_some(words)).collect::<Vec<_>>(), "{what}");
            let name = &line[usize::from(worded)];
            // egui leaves words whole that are a hair wider than their room.
            let hair = || cut && rig.width(&title, strong(13.0)) <= name.wrap + 1.0;
            assert!(name.cut == cut || hair(), "{what}: {name:?}");
            assert!(line.windows(2).all(|pair| pair[0].rect.max.x <= pair[1].rect.min.x + 0.01), "{what}: {line:?}");
            assert!(line.iter().all(|text| text.rect.max.x <= end + 0.01), "{what}: {line:?}");
            if counted {
                let count = &line[line.len() - 1];
                assert!(near(count.rect.max.x, end) && count.rect.min.x - line[line.len() - 2].rect.max.x >= 16.0 - 0.01, "{what}: {line:?}");
            }
            let button = if worded { 24.0 + rig.word_width(&place.back) } else { 20.0 };
            assert!(shot.spot(&Act::SearchBack).is_some_and(|rect| near(rect.width(), button)), "{what}: {:?}", shot.spot(&Act::SearchBack));
            let rows = (0..usize::from(rig.part.height)).map(row);
            let bands: Vec<Rangef> = [FIELD.y_range(), CHIPS, SAYS].into_iter().chain(rows).collect();
            feet_inside(&shot, 1.0, &bands, &what);
        }
    }
}

// ── The rows, and the room with none ────────────────────────────────────────

/// Row `k`'s line on view at 100×30: 20 points each from the Search board's
/// 120.
fn row(k: usize) -> Rangef {
    let top = 120.0 + 20.0 * k as f32;
    Rangef::new(top, top + 20.0)
}

fn row_box(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, row(k))
}

/// A point on row `k`'s name, clear of a song's verbs.
fn on_row(k: usize) -> Pos2 {
    pos2(LEFT + 60.0, row(k).center())
}

/// What a press on the row of the pane's entry `index` does.
fn opens(index: usize) -> Act {
    Act::PaneRow(List::Search, index, RowVerb::Open)
}

/// The rows a pass listed, each with what a press on it does.
fn listed(shot: &Shot) -> Vec<(egui::Rect, Act)> {
    shot.out.spots.iter().filter(|(_, act)| matches!(act, Act::PaneRow(_, _, RowVerb::Open))).cloned().collect()
}

/// What a row says: its name, what stands back beside it, and what is at its
/// right.
pub(in crate::gui::search) struct Says {
    pub name: String,
    pub aside: String,
    pub right: String,
}

/// What egui says on each row on view of `gui`, read by its ink as the cells'
/// is, in a room with the space for all of it. The room is left to the face
/// that had it.
pub(in crate::gui::search) fn rows_say(gui: &mut Gui) -> Vec<Says> {
    let pal = Pal::now();
    let forced = gui.chrome.forced;
    let mut rig = Rig::sized(160, 50, true);
    let view = room(gui);
    let visible = if let Body::Rows(rows, _) = &view.body { rows.visible } else { 0 };
    let shot = rig.pass(&view, Vec::new());
    let right = rig.cells.rect(rig.part).max.x - 18.0;
    let said = |k: usize| {
        let mut said = Says { name: String::new(), aside: String::new(), right: String::new() };
        for text in shot.line(row(k)) {
            assert!(!text.cut, "room for all of it: {text:?}");
            let part = match text.ink {
                _ if near(text.rect.max.x, right) => &mut said.right,
                ink if ink == pal.dim => &mut said.aside,
                _ => &mut said.name,
            };
            part.push_str(&text.words);
        }
        said
    };
    let said = (0..visible).map(said).collect();
    gui.chrome.forced = forced;
    said
}

/// The class menu lists the classes whose chip is on, closed up, 20 points
/// each from where the board has the first, each with what it found at its
/// right; and everything that goes by a row goes by its own class: the dumps,
/// the keyboard's ring, a press. A press opens the class it is on, whatever
/// is hidden over it. Nothing about the chips stands on a row: no class is
/// said twice. Guards the press on the second row that opened the class that
/// was not there.
#[test]
fn the_menu_lists_the_classes_it_shows_and_a_press_opens_the_one_under_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = at_the_menu([30, 2, 3, 1, 2]);
    gui.act(Act::Chip(1));
    let mut rig = Rig::new();
    let shot = rig.rest(&room(&mut gui), AWAY);
    let words = |shot: &Shot, k: usize| shot.line(row(k)).into_iter().map(|text| (text.words, text.ink)).collect::<Vec<_>>();
    for (k, (name, count)) in [("Artists", "30+"), ("Titles", "3"), ("Files", "1"), ("Lyrics", "2")].into_iter().enumerate() {
        assert_eq!(words(&shot, k), [(name.to_string(), pal.text), (count.to_string(), pal.dim)], "row {k}");
        let line = shot.line(row(k));
        assert!(near(line[0].rect.min.x, AFTER_BACK) && near(line[1].rect.max.x, ROWS_END - 8.0), "row {k}: {line:?}");
    }
    assert!(shot.line(row(4)).is_empty(), "no fifth");
    let stands = |k: usize, at: usize| (row_box(k), opens(at));
    assert_eq!(listed(&shot), [stands(0, 0), stands(1, 2), stands(2, 3), stands(3, 4)]);
    assert!(thumbs(&shot, &pal).is_empty() && shot.outlined(Stroke::new(1.0, pal.accent)).is_empty(), "no thumb, and no ring with the cursor down");
    assert_eq!(shot.text("38+ matches").ink, pal.dim, "the count of them all, the hidden class's too");

    key(&mut gui, KeyCode::Down);
    key(&mut gui, KeyCode::Down);
    assert_eq!(gui.app.search.state.selected(), Some(2));
    let view = room(&mut gui);
    assert_eq!(rig.rest(&view, AWAY).outlined(Stroke::new(1.0, pal.accent)), [row_box(1)], "the cursor on the second row shown");
    let at = on_row(1);
    let presses = rig.press(&view, at).presses;
    assert_eq!(presses, [(at, opens(2))]);
    gui.act(opens(2));
    let view = room(&mut gui);
    assert!(rig.rest(&view, AWAY).line(SAYS).iter().any(|text| text.words == "Titles"), "inside Titles");
}

/// Far down a class each row on view is its own hit's: its words, the line of
/// the song that matched, what a press and a right press on it do, and the
/// keyboard's ring, under a thumb that stands for how far. The rows are the
/// browse rooms' own: under the pointer a song offers its four verbs in its
/// length's place, and while a pick is armed none. Guards words counted from
/// the top of the list drawn on rows counted from the top of the view.
#[test]
fn far_down_a_class_each_row_is_its_own_hits() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut answer = hits([0, 0, 0, 0, 30]);
    for i in 0..30 {
        answer["lyrics"][i]["snippet"] = format!("moon {i}").into();
    }
    let mut gui = found(answer);
    open(&mut gui, 0);
    gui.app.search.state.select(Some(12));
    gui.search_view.pick_up();
    gui.search_view.reveal = false;
    gui.search_view.scroll = 9;
    let view = room(&mut gui);
    let mut rig = Rig::new();
    let shot = rig.rest(&view, AWAY);
    assert_eq!(listed(&shot), (0..14).map(|k| (row_box(k), opens(9 + k))).collect::<Vec<_>>(), "fourteen rows from the tenth");
    for k in 0..14 {
        let line = shot.line(row(k));
        let said: Vec<&str> = line.iter().map(|text| text.words.as_str()).collect();
        // The class's `..` is the pane's first row.
        assert_eq!(said, [format!("Vela - Line {:02}", 8 + k), format!(" \u{b7} moon {}", 8 + k), "3:20".into()], "row {k}");
        assert!(line[0].font == if k == 3 { strong(13.0) } else { body(13.0) } && line[1].ink == pal.dim, "row {k}: {line:?}");
    }
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.accent)), [row_box(3)], "the cursor's row");
    assert_eq!(thumbs(&shot, &pal).len(), 1, "fourteen of thirty-one");

    let (at, k) = (on_row(5), 5);
    let hot = rig.rest(&view, at);
    let verb = |verb| Act::PaneRow(List::Search, 9 + k, verb);
    let verbs: Vec<Act> = hot.out.spots.iter().filter(|(rect, _)| rect.y_range() == row(k) && near(rect.width(), 20.0)).map(|(_, act)| act.clone()).collect();
    assert_eq!(verbs, [verb(RowVerb::Now), verb(RowVerb::Next), verb(RowVerb::Queue), Act::More(Tab::Search, 9 + k)]);
    assert!(hot.line(row(k)).iter().all(|text| text.words != "3:20"), "in its length's place");
    assert_eq!(rig.press(&view, at).presses, [(at, opens(9 + k))]);
    let _ = rig.rest(&view, at);
    assert_eq!(rig.pass(&view, vec![right(at, true)]).contexts, [(at, Act::More(Tab::Search, 9 + k))], "its sheet");
    let _ = rig.pass(&view, vec![right(at, false)]);

    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    // The banner's row moves the room a row down in the frame, not here.
    let view = room(&mut gui);
    assert!(rig.rest(&view, at).out.spots.iter().all(|(rect, _)| !near(rect.width(), 20.0) || rect.y_range() == SAYS), "a pick armed: no verbs");
}

/// On a peer a song that has a copy wears the copy's mark in its lead, in the
/// titles, the files and an album opened here: its own row and no other, in
/// the mark's ink, with its words alone for the tooltip. A class of the menu
/// wears none. The line that says the place says nothing of copies, neither
/// read-only nor the word nor how the album's own copy stands. On your own
/// server nothing is asked of the copies and no row wears one. Guards marks a
/// row off under the `..`, and Search's album page taken for the Albums
/// room's.
#[test]
fn a_peers_hits_wear_their_copys_mark_and_the_place_line_says_nothing_of_copies() {
    use serde_json::{Value, json};
    let _en = in_locale("en");
    let pal = Pal::now();
    let jobs = [
        job(57, "text:song 01", None, "done", 1, json!({ "copied": { "filepath": "copies/x.mp3" } })),
        job(58, "text:file 00", None, "running", 1, Value::Null),
        job(59, "album:vela|album 00", Some("album"), "running", 1, Value::Null),
    ];
    let lead = |k: usize| row_box(k).with_max_x(LEFT + 20.0);
    // What it is, the step there, and the one row that wears a mark: its ink
    // and its words.
    type Step = (&'static str, fn(&mut Gui), Option<(usize, egui::Color32, &'static str)>);
    let walk: [Step; 4] = [
        ("the menu", |_| {}, None),
        ("the titles", |gui| open(gui, 2), Some((2, pal.ok, "kept"))),
        (
            "the files",
            |gui| {
                key(gui, KeyCode::Char('h'));
                open(gui, 3);
            },
            Some((1, pal.accent, "copying\u{2026}")),
        ),
        (
            "an album",
            |gui| {
                key(gui, KeyCode::Char('h'));
                open(gui, 1);
                open(gui, 1);
                land_drill(gui, songs_of(json!([song_row("Drift", "Vela", None, Some(1)), song_row("Song 01", "Vela", None, Some(2))])));
            },
            Some((2, pal.ok, "kept")),
        ),
    ];
    let servers: [(fn() -> Gui, bool); 2] = [(peer_gui, true), (own_gui, false)];
    for (whose, peers) in servers {
        let mut rig = Rig::new();
        let mut gui = whose();
        gui.queue_open = true;
        type_search(&mut gui, "moon");
        key(&mut gui, KeyCode::Enter);
        land(&mut gui, "moon", hits([1, 1, 3, 2, 0]));
        for (what, step, wears) in walk {
            let what = format!("{what}, a peer's {peers}");
            step(&mut gui);
            let _ = room(&mut gui);
            let asked = !land_lookups(&mut gui, &jobs).is_empty();
            assert_eq!(asked, peers && wears.is_some(), "{what}: its songs asked for");
            let view = room(&mut gui);
            let shot = rig.rest(&view, AWAY);
            assert!(!listed(&shot).is_empty(), "{what}: it has rows");
            let marked: Vec<(usize, egui::Color32)> =
                (0..14).filter_map(|k| shot.inked_in(lead(k)).first().map(|(.., ink)| (k, *ink))).collect();
            let wears = wears.filter(|_| peers);
            assert_eq!(marked, wears.iter().map(|(k, ink, _)| (*k, *ink)).collect::<Vec<_>>(), "{what}: the rows that wear a mark");
            assert!(shot.spot(&Act::KeepWord).is_none(), "{what}: no word");
            let line = shot.line(SAYS);
            assert!(!line.is_empty() && line.iter().all(|text| !["read-only", "keep", "copying"].iter().any(|word| text.words.contains(word))), "{what}: {line:?}");
            if let Some((k, _, says)) = wears {
                let _ = rig.rest(&view, lead(k).center());
                rig.dwell();
                assert_eq!(rig.pass(&view, Vec::new()).tip().as_deref(), Some(says), "{what}: its tooltip");
            }
        }
    }
}

/// A press goes to the row the last pass drew under it, and to nothing where
/// another list came to stand there as it was made: a class opened, an
/// artist's albums landed in the place of the hits, a class switched back on
/// over it. Two artists' listings are two places however alike their rows.
/// So is a right press, which over a song would open its sheet and end the
/// typing. Guards a double press on a class that played the song under it.
#[test]
fn a_press_is_lost_where_another_list_came_under_it() {
    let _en = in_locale("en");
    let at = on_row(1);
    type Change = (&'static str, fn() -> Gui, fn(&mut Gui));
    let changes: [Change; 4] = [
        ("a class opened", || at_the_menu([0, 2, 3, 1, 2]), |gui| open(gui, 1)),
        (
            "an artist's albums landed",
            || {
                let mut gui = at_the_menu([2, 2, 3, 1, 2]);
                open(&mut gui, 0);
                gui
            },
            |gui| {
                open(gui, 2);
                land_drill(gui, albums_of(serde_json::json!([album_row("Cassini", &["Vela"], Some(2019))])));
            },
        ),
        (
            "a class switched on over it",
            || {
                let mut gui = at_the_menu([2, 2, 3, 1, 2]);
                gui.act(Act::Chip(1));
                gui
            },
            |gui| {
                gui.act(Act::Chip(1));
            },
        ),
        (
            "another artist's albums of the same names",
            || {
                let mut gui = at_the_menu([2, 2, 3, 1, 2]);
                open(&mut gui, 0);
                open(&mut gui, 1);
                land_drill(&mut gui, albums_of(serde_json::json!([album_row("Cassini", &["Vela"], Some(2019))])));
                gui
            },
            |gui| {
                key(gui, KeyCode::Char('h'));
                open(gui, 2);
                land_drill(gui, albums_of(serde_json::json!([album_row("Cassini", &["Vela"], Some(2019))])));
            },
        ),
    ];
    type Press = fn(Pos2, bool) -> egui::Event;
    let buttons: [(&str, Press); 2] = [("a press", button), ("a right press", right)];
    for ((what, up, change), (kind, of)) in changes.into_iter().flat_map(|change| buttons.map(|of| (change, of))) {
        let what = format!("{what}, {kind}");
        let (mut rig, mut gui) = (Rig::new(), up());
        let _ = rig.rest(&room(&mut gui), at);
        assert!(!listed(&rig.pass(&room(&mut gui), Vec::new())).is_empty());
        change(&mut gui);
        let view = room(&mut gui);
        let shot = rig.pass(&view, vec![of(at, true)]);
        assert!(listed(&shot).iter().any(|(rect, _)| rect.contains(at)), "{what}: a row stands there");
        assert!(shot.presses.is_empty() && shot.contexts.is_empty(), "{what}: {:?} {:?}", shot.presses, shot.contexts);
        let _ = rig.pass(&view, vec![of(at, false)]);
        let _ = rig.rest(&view, at);
        let heard = rig.pass(&view, vec![of(at, true)]);
        // Of the rows that come, a song alone has a sheet for a right press.
        let song = matches!(gui.app.search.entries.get(1), Some(Entry::Track { .. }));
        let own = if kind == "a press" { (1, 0) } else { (0, usize::from(song)) };
        assert_eq!((heard.presses.len(), heard.contexts.len()), own, "{what}: its own once it has stood there");
    }
}

/// With no row to show the room says which of the many empty lists it is, on
/// the line its first row would stand on: nothing before the first search;
/// that one is on its way, in the accent after the kit's searching shape; that
/// it failed, gold behind its "! "; that it found nothing, and that every
/// class it found is switched off, dim; that an artist is being opened, and
/// that he did not come. One that came and holds nothing keeps its `..`, with
/// the words on the row under it. The field and the chips stand over all of
/// them. Guards "(nothing here)" over a search still out.
#[test]
fn a_room_with_no_row_says_which_empty_it_is_where_the_first_would_stand() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut says = |gui: &mut Gui, what: &str, wanted: &[(usize, &str, egui::Color32)]| {
        let shot = rig.rest(&room(gui), AWAY);
        let under: Vec<(usize, Drawn)> = (0..14).flat_map(|k| shot.line(row(k)).into_iter().map(move |text| (k, text))).collect();
        let said: Vec<(usize, &str, egui::Color32)> = under.iter().map(|(k, text)| (*k, text.words.as_str(), text.ink)).collect();
        assert_eq!(said, wanted, "{what}");
        let segments = shot.fills(pal.unlit).into_iter().filter(|rect| near(rect.width(), 5.0) && row(0).contains(rect.center().y)).count();
        let waits = wanted.iter().any(|(.., ink)| *ink == pal.accent);
        assert_eq!(segments > 0, waits, "{what}: the searching shape");
        for (k, text) in &under {
            let from = if waits { LEFT + 78.0 } else if text.words == ".." { AFTER_BACK } else { LEFT };
            assert!(near(text.rect.min.x, from) && near(text.baseline, rig.baseline(row(*k))), "{what}: {text:?}");
        }
        assert!(shot.spot(&Act::EditQuery).is_some() && (0..5).all(|i| shot.spot(&Act::Chip(i)).is_some()), "{what}: under the field and the chips");
    };
    let mut gui = stage();
    gui.act(Act::Nav(SEARCH_NAV));
    says(&mut gui, "the box open, nothing asked", &[]);
    key(&mut gui, KeyCode::Esc);
    says(&mut gui, "nothing asked", &[]);
    type_search(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    says(&mut gui, "out", &[(0, "searching\u{2026}", pal.accent)]);
    let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
    gui.app.apply_event(Event::SearchFailed { query: "moon".into(), seq, generation, why: "could not reach server".into() });
    says(&mut gui, "failed", &[(0, "! Could not finish the search", pal.gold)]);
    type_search(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    land(&mut gui, "moon", hits([0; 5]));
    says(&mut gui, "nothing found", &[(0, "No matches found.", pal.dim)]);

    let mut gui = at_the_menu([2, 0, 3, 0, 0]);
    gui.act(Act::Chip(0));
    gui.act(Act::Chip(2));
    says(&mut gui, "every class it found off", &[(0, "(nothing here)", pal.dim)]);
    gui.act(Act::Chip(0));
    open(&mut gui, 0);
    open(&mut gui, 1);
    says(&mut gui, "an artist on his way", &[(0, "listing\u{2026}", pal.accent)]);
    gui.app.apply_event(Event::Error("server error 500".into()));
    says(&mut gui, "who did not come", &[(0, "(nothing here)", pal.dim)]);
    key(&mut gui, KeyCode::Char('h'));
    open(&mut gui, 1);
    land_drill(&mut gui, albums_of(serde_json::json!([])));
    says(&mut gui, "and who has nothing", &[(0, "..", pal.dim), (1, "(nothing here)", pal.dim)]);
}

/// With no session Search is its name, dim, where the other rooms' names
/// stand, over what every room says then, whatever search was left in it and
/// though its box was open: no field, no chip, no row, and no caret. Guards a
/// box to type in with no server to ask.
#[test]
fn with_no_session_search_is_its_name_over_what_every_room_says() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    for (what, typed) in [("a drill left", false), ("the box left open", true)] {
        let mut gui = at_the_menu([2, 2, 3, 1, 1]);
        if typed {
            type_search(&mut gui, "light");
        } else {
            open(&mut gui, 2);
        }
        gui.app.connected = false;
        let view = room(&mut gui);
        let shot = rig.rest(&view, AWAY);
        assert_eq!(shot.line(ONE).iter().map(|text| (text.words.as_str(), text.ink)).collect::<Vec<_>>(), [("Search", pal.dim)], "{what}");
        let hint = shot.text(&t!("gui.srv.offline_hint"));
        assert!(near(hint.rect.min.x, LEFT) && hint.ink == pal.dim, "{what}: {hint:?}");
        assert_eq!(shot.out.spots.iter().map(|(_, act)| act.clone()).collect::<Vec<_>>(), [Act::SrvRetry], "{what}: one thing to press");
        assert!(shot.out.caret.is_none() && !shot.has("Artists") && !shot.has("Vela - Song 00"), "{what}: {:?}", shot.texts());
        let at = shot.spot(&Act::SrvRetry).expect("Try again").center();
        assert_eq!(rig.press(&view, at).presses, [(at, Act::SrvRetry)], "{what}");
    }
}

/// The name a row of the list drew on `line` and what it shows after it, the
/// dot that parts them left out, each as it is cut; none after a name that
/// stands alone or one line with it.
fn name_and_line(line: &[Drawn]) -> (&Drawn, Option<(&Drawn, &str)>) {
    let after = line.get(1).and_then(|text| Some((text, text.shown.strip_prefix(" \u{b7} ")?)));
    (&line[0], after)
}

/// A lyrics hit's line shows the word that matched, whole, wherever the row
/// has the room for it behind its ellipsis: at the window's opening size, at
/// the floor and wide, after a short name and a long one, the match at the
/// line's start, in its middle and at its end, accented, in Korean's wide
/// letters, by the start of a word, by the longest of several, after a "don`t" and
/// behind a run of signs. It starts on a word, the one before the match or the
/// match, one ellipsis before it, and starts there under the pointer too,
/// whose verbs cover its end. Guards the line of "lighthouse" that ended two
/// words short of it.
#[test]
fn a_lyrics_line_shows_the_word_that_matched_in_every_window() {
    let _en = in_locale("en");
    const KEEP: &str = "Keep a lamp on for the late boats, keep a lighthouse in your window";
    let notes = format!("{} Lighthouse turned and turned and turned again", ["\u{266a}"; 20].join(" "));
    // What was searched, the line, the match, and the word before it.
    let cases = [
        ("lighthouse", "Lighthouse, lighthouse, who is home and who is out on the water", "Lighthouse", "Lighthouse"),
        ("light", KEEP, "lighthouse", "a lighthouse"),
        ("lighthouse", "Nobody is left on the island now to wind the old lighthouse", "lighthouse", "old lighthouse"),
        ("lighthouse", "\u{2026}no weather worth a word to anyone and the lighthouse turned and turned\u{2026}", "lighthouse", "the lighthouse"),
        ("window boats", KEEP, "window", "your window"),
        ("keep a lighthouse", KEEP, "lighthouse", "a lighthouse"),
        ("ete", "Et je chantais avec toi tout bas et tout l'\u{e9}t\u{e9} sur la plage", "l'\u{e9}t\u{e9}", "tout l'\u{e9}t\u{e9}"),
        (
            "\u{b4f1}\u{b300}", "\u{bc24}\u{bc14}\u{b2e4} \u{c704}\u{c5d0} \u{c624}\u{b298}\u{b3c4} \u{d63c}\u{c790} \u{c11c} \u{c788}\u{b294} \u{b4f1}\u{b300}\u{b97c} \u{bcf4}\u{c558}\u{b124}",
            "\u{b4f1}\u{b300}\u{b97c}", "\u{c788}\u{b294} \u{b4f1}\u{b300}\u{b97c}",
        ),
        ("leave", "I told you once and I told you twice so don`t leave me here tonight", "leave", "don`t leave"),
        ("lighthouse", &notes, "Lighthouse", "Lighthouse"),
        ("sun", KEEP, "", ""),
    ];
    for (w, h) in [(100, 30), (100, 24), (160, 50)] {
        let mut rig = Rig::sized(w, h, true);
        let part = rig.cells.rect(rig.part);
        let top = geom(rig.cells, rig.part, LINES).rows.min.y;
        let on = |k: usize| Rangef::new(top + 20.0 * k as f32, top + 20.0 * (k + 1) as f32);
        let regular = |rig: &Rig, words: &str| rig.width(words, body(13.0));
        for name in ["Vigil", "Juno Hale - Vigil", "The Cassini Division - Encke"] {
            for (searched, line, word, from) in cases {
                let what = format!("{w}x{h}, {name}, {searched}: {line}");
                let mut gui = lyrics(searched, name, &[line]);
                gui.chrome.forced = Some(FRAME);
                draw_at(&mut gui, w, h);
                let view = fitted(&rig, &gui);
                let rest = rig.rest(&view, AWAY).line(on(1));
                let lit = rig.rest(&view, pos2(part.min.x + 60.0, on(1).center())).line(on(1));
                let (said, Some((at_rest, shows))) = name_and_line(&rest) else { panic!("{what}: {rest:?}") };
                assert_eq!(said.words, name, "{what}");
                let words = at_rest.words.trim_start_matches(" \u{b7} ");
                let whole = words == line;
                let starts = [from, word].map(|at| format!("\u{2026}{}", &line[line.find(at).unwrap()..]));
                assert!(whole || !word.is_empty() && starts.iter().any(|start| start == words), "{what}: {words}");
                assert!(!shows.contains("\u{2026}\u{2026}"), "{what}: {shows}");
                // The room there is for it after the dot, and what the match
                // takes of it between two ellipses.
                let wants = regular(&rig, &format!(" \u{b7} \u{2026}{word}\u{2026}"));
                if !word.is_empty() && wants <= at_rest.wrap - 1.0 {
                    assert!(shows.contains(word), "{what}: {shows}");
                }
                // The whole line, or the word before the match, where the
                // verbs leave it the room.
                let beside = (part.max.x - 10.0 - 2.0 - 92.0 - 8.0 - at_rest.rect.min.x).floor() - 1.0;
                if regular(&rig, &format!(" \u{b7} {line}")) <= beside {
                    assert!(whole && !at_rest.cut, "{what}: {shows}");
                }
                if !whole && regular(&rig, &format!(" \u{b7} \u{2026}{from}\u{2026}")) <= beside {
                    assert_eq!(words, starts[0], "{what}: from the word before it");
                }
                if let Some((text, shows)) = name_and_line(&lit).1 {
                    assert_eq!((&text.words, text.rect.min), (&at_rest.words, at_rest.rect.min), "{what}: where it stood");
                    let clear = beside - regular(&rig, " \u{b7} ") >= 96.0;
                    assert!(word.is_empty() || !clear || wants > beside || shows.contains(word), "{what}, under the pointer: {shows}");
                }
            }
        }
    }
}

/// Under the pointer what stands after a song's name goes where its verbs
/// would leave an ellipsis or two of it and no letter, or of a folder cut at
/// its head fewer than four: the name stands alone then. What still shows
/// stands where it stood. So it is with a folder, the line that matched and
/// the artist of an album's song, however long the name. Guards the folder
/// cut at its head that was cut again at its end, "· ……".
#[test]
fn no_row_of_eguis_says_two_ellipses_with_nothing_between_them() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let verbs = ROWS_END - 2.0 - 92.0 - 8.0;
    for (kind, of) in GROWING {
        let (mut gone, mut kept) = (0, 0);
        for from in [1, 14, 27, 40] {
            let mut gui = of(from);
            let view = room(&mut gui);
            let rest = rig.rest(&view, AWAY);
            for k in 1..=13 {
                let name = grown(from + k - 1);
                let what = format!("{kind} after {name}");
                let line = rest.line(row(k));
                let lit = rig.rest(&view, on_row(k)).line(row(k));
                assert!(lit.iter().all(|text| text.words != "3:20"), "{what}: the verbs are up");
                for text in line.iter().chain(&lit) {
                    assert!(!text.shown.contains("\u{2026}\u{2026}"), "{what}: {:?}", text.shown);
                }
                let (_, Some((was, _))) = name_and_line(&line) else {
                    assert!(lit.len() == 1 && lit[0].words == name, "{what}: {lit:?}");
                    continue;
                };
                // The first letters of it there must be, and the room.
                let headless = was.words.starts_with(" \u{b7} \u{2026}");
                let least = if kind.contains("folder") && headless { 4 } else { 1 };
                let nth = was.words.char_indices().filter(|(_, c)| c.is_alphanumeric()).nth(least - 1);
                let wants = nth.map_or(f32::INFINITY, |(at, c)| {
                    let start = format!("{}\u{2026}", &was.words[..at + c.len_utf8()]);
                    rig.width(&start, body(13.0)).min(rig.width(&was.words, body(13.0)))
                });
                let room = (verbs - was.rect.min.x).floor();
                match name_and_line(&lit).1 {
                    Some((is, shows)) => {
                        assert!(letters(shows) >= least && wants <= room + 1.0, "{what}: {shows:?}");
                        assert_eq!((&is.words, is.rect.min), (&was.words, was.rect.min), "{what}: where it stood");
                        assert!(is.rect.max.x <= verbs + 0.01, "{what}: before the verbs: {is:?}");
                        kept += 1;
                    }
                    None => {
                        assert!(lit.len() == 1 && lit[0].words == name, "{what}: the name alone: {lit:?}");
                        assert!(wants > room - 2.0, "{what}: it had the room: {wants} of {room}");
                        gone += 1;
                    }
                }
            }
        }
        assert!(gone > 2 && kept > 10, "{kind}: {gone} gone, {kept} kept");
    }
}

// ── Every face, scale and language ─────────────────────────────────────────

/// The room's view of `gui` as its frame was last drawn.
fn up(gui: &Gui) -> SearchView<'_> {
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Search(view)) => view,
        _ => panic!("Search drawn by egui"),
    }
}

/// [`up`] with no more rows on view than the window the rig stands for holds,
/// as its slot would have them.
fn fitted<'a>(rig: &Rig, gui: &'a Gui) -> SearchView<'a> {
    let mut view = up(gui);
    if let Body::Rows(rows, _) = &mut view.body {
        rows.visible = rows.visible.min(geom(rig.cells, rig.part, LINES).fit);
    }
    view
}

/// Thirty hits of each class, the server's most, the first two of each called
/// `named`: an artist; an album, by its credit too; a song, by its title and
/// its artist; a file, by the folders it is in, and the second by its own
/// name; and the line of a song's that matched.
fn hits_named(named: &str) -> serde_json::Value {
    let mut answer = hits([30; 5]);
    for i in 0..2 {
        answer["artists"][i]["name"] = named.into();
        (answer["albums"][i]["name"], answer["albums"][i]["album_artist"]) = (named.into(), named.into());
        for class in ["title", "lyrics"] {
            let tags = &mut answer[class][i]["metadata"];
            (tags["title"], tags["artist"]) = (named.into(), named.into());
            answer[class][i]["snippet"] = named.into();
        }
        answer["files"][i]["filepath"] = format!("music/{named}/{named}/{}.mp3", ["File", named][i]).into();
    }
    answer
}

/// [`hits_named`] landed and the class at the menu's row `class` opened.
fn inside(named: &str, class: usize) -> Gui {
    let mut gui = found(hits_named(named));
    open(&mut gui, class);
    gui
}

/// The second artist of the hits opened, twelve albums of his landed, the
/// first of them `named` and by another whose name is as long.
fn his(named: &str) -> Gui {
    let mut gui = inside(named, 0);
    open(&mut gui, 2);
    let another = format!("Not {named}");
    let row = |i: i32| if i == 0 { album_row(named, &[&another], Some(2000)) } else { album_row("Cassini", &[named], Some(2000 + i)) };
    land_drill(&mut gui, albums_of((0..12).map(row).collect::<Vec<_>>().into()));
    gui
}

/// The first album of the hits opened, its twenty-two songs on two disks
/// landed, the first of them `named` and by another whose name is as long.
fn album(named: &str) -> Gui {
    let mut gui = inside(named, 1);
    open(&mut gui, 1);
    let row = |i: u32| {
        let (title, artist) = if i == 1 { (named, format!("Not {named}")) } else { ("Drift", "Vela".into()) };
        song_row(title, &artist, Some(1 + i / 12), Some(i))
    };
    land_drill(&mut gui, songs_of((1..=22).map(row).collect::<Vec<_>>().into()));
    gui
}

fn then(mut gui: Gui, keys: &[KeyCode]) -> Gui {
    for code in keys {
        key(&mut gui, *code);
    }
    gui
}

/// "light" searched and not answered.
fn out() -> Gui {
    let mut gui = at_the_menu([2, 2, 3, 1, 1]);
    type_search(&mut gui, "light");
    then(gui, &[KeyCode::Enter])
}

/// The same, failed.
fn failed() -> Gui {
    let mut gui = out();
    let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
    gui.app.apply_event(Event::SearchFailed { query: "light".into(), seq, generation, why: "could not reach server".into() });
    gui
}

/// Every line of the room keeps the ink of its letters inside it in each of
/// the [`windows`], in the UI face and in Noto Sans where the system has it:
/// the words in the field, at rest, lit, and typed with what the input method
/// composes after them; the chips, lit and under the keyboard's hand; the
/// place line at the menu and inside a class, an artist and an album, its way
/// back lit; the rows of each class, at rest, under the pointer and under the
/// cursor, a name, what follows it and what is at its right; and what the
/// room says with none; with names full of letters that reach down: g, j, p,
/// q, y, brackets, ogoneks and cedillas. Whatever the window the five chips
/// end in the room, none over the next and each wide enough to press, and no
/// row reaches past the bar. Guards a line placed on a fraction of a pixel,
/// which stands its feet on the line under it.
#[test]
fn every_line_of_search_keeps_its_feet_inside_at_every_scale() {
    let _en = in_locale("en");
    let deep = "Gypsy jig (quickly), pocz\u{105}tek, can\u{e7}\u{e3}o";
    let menu = || {
        let mut gui = found(hits_named(deep));
        gui.app.query = deep.into();
        gui
    };
    let typing = || {
        let mut gui = menu();
        type_search(&mut gui, "jig (q)");
        gui
    };
    let opening = || {
        let mut gui = inside(deep, 0);
        open(&mut gui, 1);
        gui
    };
    // What the pointer is brought to, off the room or on a control of it.
    let on = |act: Act| move |shot: &Shot| shot.spot(&act).unwrap_or_else(|| panic!("{act:?} stands")).center();
    type At = Box<dyn Fn(&Shot) -> Pos2>;
    let away = || -> At { Box::new(|_| AWAY) };
    let on_the_third = || -> At { Box::new(|shot| listed(shot)[2].0.left_center() + egui::vec2(60.0, 0.0)) };
    // Made one at a time: a table of as many Guis would not stand on a test
    // thread's stack.
    type Case<'a> = (&'static str, &'a dyn Fn() -> Gui, At);
    let cases: [Case; 21] = [
        ("the menu", &menu, away()),
        ("the field lit", &menu, Box::new(on(Act::EditQuery))),
        ("the box open", &typing, away()),
        ("a chip lit", &menu, Box::new(on(Act::Chip(2)))),
        ("the hand on a chip", &|| then(menu(), &[KeyCode::Right, KeyCode::Char('t')]), away()),
        ("a class lit", &menu, on_the_third()),
        ("a class held", &|| then(menu(), &[KeyCode::Down, KeyCode::Down]), away()),
        ("the artists, one lit", &|| inside(deep, 0), on_the_third()),
        ("the albums", &|| inside(deep, 1), away()),
        ("the titles, one lit", &|| inside(deep, 2), on_the_third()),
        ("the files", &|| inside(deep, 3), away()),
        ("the files, one lit", &|| inside(deep, 3), on_the_third()),
        ("the lyrics, one held", &|| then(inside(deep, 4), &[KeyCode::Down, KeyCode::Down]), away()),
        ("his albums", &|| his(deep), away()),
        ("his way back lit", &|| his(deep), Box::new(on(Act::SearchBack))),
        ("an album, a song lit", &|| album(deep), on_the_third()),
        ("its way back lit", &|| album("Gypsy (jq)"), Box::new(on(Act::SearchBack))),
        ("an artist on his way", &opening, away()),
        ("a search out", &out, away()),
        ("one that failed", &failed, away()),
        ("one that found nothing", &|| found(hits([0; 5])), away()),
    ];
    let drawn_once = |(what, make, at): Case<'_>| {
        let mut gui = make();
        gui.ui.set_composition("gj\u{306a}");
        let _ = room(&mut gui);
        (what, gui, at)
    };
    let cases: Vec<(&str, Gui, At)> = cases.into_iter().map(drawn_once).collect();
    for ((face, fonts), (window, cells, part)) in faces().iter().flat_map(|face| windows().into_iter().map(move |window| (face, window))) {
        let mut rig = Rig { cells, part, ..Rig::new() };
        if let Some(fonts) = fonts {
            rig.ctx.set_fonts(fonts.clone());
            rig.ruler.set_fonts(fonts.clone());
        }
        let stands = geom(cells, part, LINES);
        let band = |from: f32, to: f32| Rangef::new(stands.top + from, stands.top + to);
        let row = |k: usize| Rangef::new(stands.rows.min.y + 20.0 * k as f32, stands.rows.min.y + 20.0 * (k + 1) as f32);
        let bands: Vec<Rangef> = [band(0.0, 34.0), band(42.0, 62.0), band(64.0, 84.0)].into_iter().chain((0..stands.fit).map(row)).collect();
        assert!(bands.windows(2).all(|pair| pair[0].max <= pair[1].min + 0.01), "{window}: no line over the next: {bands:?}");
        for (what, gui, at) in &cases {
            let what = format!("{face}, {window}, {what}");
            let view = fitted(&rig, gui);
            let at = at(&rig.rest(&view, AWAY));
            let shot = rig.rest(&view, at);
            assert_eq!(shot.hand(), at != AWAY, "{what}: lit");
            let texts = feet_inside(&shot, cells.ppp, &bands, &what);
            assert!(texts >= 7, "{what}: {texts} lines drawn");
            let chips: Vec<egui::Rect> = (0..5).map(|i| shot.spot(&Act::Chip(i)).expect("a chip")).collect();
            assert!(chips[4].max.x <= stands.right - 8.0 + 0.01, "{what}: the chips in the room: {chips:?}");
            assert!(chips.windows(2).all(|pair| pair[0].max.x < pair[1].min.x) && chips.iter().all(|chip| chip.width() > 24.0), "{what}: {chips:?}");
            let bar = cells.rect(part).max.y;
            assert!(listed(&shot).iter().all(|(rect, _)| rect.max.y <= bar + 0.01), "{what}: whole rows over the bar");
        }
    }
}

/// In every language the room's words stand whole, or cut with an ellipsis,
/// inside the room, at the window's opening size, at the floor with key hints,
/// wide, and at 1001x577 pixels and 150 %, whose room is the narrowest the
/// tests have, 306 points: before a search, with one typed, out, failed and
/// found empty; at the menu, its classes and their counts; inside each class,
/// an artist and an album, their names short and long; and with no session,
/// when what every room says may be cut. The chips, the placeholder, the
/// counts, the way back by a class's name and all the room says with no row are
/// whole: what is searched for, and what a hit, an artist or an album is
/// called, alone give way, and in the narrowest room the chips' names. No
/// words on a line run over the next, no control reaches past 8 in from the
/// room's right, and each tooltip is whole inside the window. A language whose
/// words outran their box would run over the next, or out of the room, whose
/// edge would cut them with nothing to say so.
#[test]
fn every_language_lays_search_out_inside_its_columns() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    const LONG: &str = "The Boukmanflow Collective And All Of Their Friends From The Far Side Of The Harbour";
    const HOST: &str = "http://host:3000";
    let asked_nothing = || {
        let mut gui = stage();
        gui.act(Act::Nav(SEARCH_NAV));
        gui
    };
    let long_words = || {
        let mut gui = found(hits_named(LONG));
        gui.app.query = LONG.into();
        gui
    };
    let typing = || {
        let mut gui = at_the_menu([30; 5]);
        type_search(&mut gui, "light");
        gui
    };
    let every_off = || {
        let mut gui = at_the_menu([2, 2, 3, 1, 1]);
        gui.classes_on = [false; 5];
        gui
    };
    let opening = || {
        let mut gui = inside("Vela", 0);
        open(&mut gui, 1);
        gui
    };
    let holds_nothing = || {
        let mut gui = opening();
        land_drill(&mut gui, albums_of(serde_json::json!([])));
        gui
    };
    let away = |connecting: bool, server: &str| {
        let mut gui = inside("Vela", 2);
        (gui.app.connected, gui.app.connecting) = (false, connecting);
        (gui.app.session.server, gui.app.session.server_id) = (server.into(), server.into());
        gui
    };
    let states: [(&str, &dyn Fn() -> Gui); 24] = [
        ("the box open, nothing asked", &asked_nothing),
        ("nothing asked", &|| then(asked_nothing(), &[KeyCode::Esc])),
        ("a search out", &out),
        ("one that failed", &failed),
        ("one that found nothing", &|| found(hits([0; 5]))),
        ("the menu", &|| at_the_menu([30; 5])),
        ("one match", &|| at_the_menu([0, 0, 1, 0, 0])),
        ("long words searched", &long_words),
        ("the next search typed", &typing),
        ("every class off, the hand on a chip", &|| then(every_off(), &[KeyCode::Right])),
        ("the artists", &|| inside("Vela", 0)),
        ("the albums", &|| inside("Vela", 1)),
        ("the titles", &|| inside("Vela", 2)),
        ("the files", &|| inside("Vela", 3)),
        ("the lyrics", &|| inside("Vela", 4)),
        ("an artist on his way", &opening),
        ("an artist with nothing", &holds_nothing),
        ("his albums", &|| his("Vela")),
        ("a long name's albums", &|| his(LONG)),
        ("a long name's files", &|| inside(LONG, 3)),
        ("an album of a long name", &|| album(LONG)),
        ("a connect out", &|| away(true, HOST)),
        ("a server that would not answer", &|| away(false, HOST)),
        ("none saved", &|| away(false, "")),
    ];
    let (_, narrow, _) = windows().pop().expect("the narrowest of them");
    assert_eq!((narrow.points.width().round(), narrow.grid.width), (667.0, 100));
    for (w, h, hints, cells) in [(100, 30, false, None), (100, 24, true, None), (160, 50, false, None), (100, 24, false, Some(narrow))] {
        let mut rig = Rig { part: part(w, h, hints, false, true), key_hints: hints, ..Rig::sized(w, h, true) };
        rig.cells = cells.unwrap_or(rig.cells);
        let part = rig.cells.rect(rig.part);
        let end = part.max.x - 8.0;
        let stands = geom(rig.cells, rig.part, LINES);
        let band = |from: f32, to: f32| Rangef::new(stands.top + from, stands.top + to);
        let row = |k: usize| Rangef::new(stands.rows.min.y + 20.0 * k as f32, stands.rows.min.y + 20.0 * (k + 1) as f32);
        let on_the_second = pos2(stands.left + 60.0, row(1).center());
        let shown = |make: &dyn Fn() -> Gui| {
            let mut gui = make();
            (gui.chrome.forced, gui.config.gui.key_hints, gui.ui.key_hints) = (Some(FRAME), hints, hints);
            draw_at(&mut gui, w, h);
            gui
        };
        for (what, make) in states {
            let gui = shown(make);
            let view = fitted(&rig, &gui);
            let lists = matches!(view.body, Body::Rows(..));
            for (at, under) in [(AWAY, "at rest"), (on_the_second, "the pointer on it")] {
                let what = format!("{locale}, {w}x{h} over {} points, {what}, {under}", part.width());
                let shot = rig.rest(&view, at);
                whole_or_cut(&shot, part, &what);
                // Of a long name cut, its start or its end is said.
                let (start, rest) = LONG.split_at(20);
                let named = |words: &str| words.contains(start) || words.contains(rest);
                let a_chips = |text: &Drawn| cells.is_some() && band(42.0, 62.0).contains(text.rect.center().y);
                let cut = shot.texts().into_iter().filter(|text| text.cut && !named(&text.words) && !a_chips(text));
                let cut: Vec<String> = cut.map(|text| text.words).collect();
                assert!(cut.is_empty() || view.head.is_none(), "{what}: a name alone gives way: {cut:?}");
                let lines = [band(0.0, 34.0), band(42.0, 62.0), band(64.0, 84.0)].into_iter().chain((0..stands.fit).map(row));
                for line in lines.filter(|_| view.head.is_some()) {
                    let on = shot.line(line);
                    for pair in on.windows(2) {
                        assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                    }
                    let within = if line.min >= row(0).min && lists { part.max.x - 18.0 } else { end };
                    assert!(on.last().is_none_or(|last| last.rect.max.x <= within + 0.5), "{what}: {line:?} ends by {within}: {on:?}");
                }
                for (rect, act) in &shot.out.spots {
                    assert!(part.contains_rect(*rect) && rect.max.x <= end + 0.01, "{what}: {act:?} in the room, 8 in: {rect:?}");
                }
            }
        }

        // Each tooltip, whole: the rest of the room's controls have none.
        let what = format!("{locale}, {w}x{h}");
        let gui = shown(&|| inside("Vela", 2));
        let tipped = |act: &Act| matches!(act, Act::EditQuery | Act::PaneRow(_, _, RowVerb::Now | RowVerb::Next | RowVerb::Queue) | Act::More(..));
        let view = fitted(&rig, &gui);
        let points: Vec<Pos2> = rig.rest(&view, on_the_second).out.spots.iter().filter(|(_, act)| tipped(act)).map(|(rect, _)| rect.center()).collect();
        assert_eq!(points.len(), 5, "{what}: the field's, and a song's four");
        for at in points {
            tips_whole(&mut rig, &view, at, &what);
        }
    }
}
