//! Search as a room egui draws, headless: what the frame's slot lays out and
//! does for it where the cells would draw it. No window stands, so the slot
//! lays out on the opening size's cells, 8 by 16 points each. Then its face
//! alone, on the rig the browse rooms' share (`browse::egui_view::tests`),
//! handed the view read off a Gui the cells drew.

use egui::{FontId, Stroke};
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Position;

use super::super::tests::{LOCALES, Place, hits, key, land, landed, open, places, stage, type_search};
use super::*;
use crate::gui::browse::egui_view::tests::*;
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{FRAME, draw_at};
use crate::gui::middle::{self, Room, RoomSlot};
use crate::gui::window::studio::{Pal, body, mono, strong};
use crate::gui::{FILES_NAV, Gui, PLAYLISTS_NAV, SEARCH_NAV};
use crate::setup::tests::{in_locale, in_own_process};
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
    let way = egui::Rect::from_x_y_ranges(LEFT..=AFTER_BACK + rig.width("9 matches", strong(13.0)), SAYS);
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

    // Aimed at the class's way back, heard where an artist's stands.
    let at = pos2(LEFT + 10.0, SAYS.center());
    let _ = rig.rest(&view, at);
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
        let whole = 24.0 + wide(&self.back) + 21.0;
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

/// The place line in rooms from 116 cells wide down to 47, the narrowest there
/// is, in ten languages, over names short, long, Japanese and joined: what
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
        for width in (47..=116u16).rev().step_by(3) {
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
            assert_eq!(name.cut, cut, "{what}: {name:?}");
            assert!(line.windows(2).all(|pair| pair[0].rect.max.x <= pair[1].rect.min.x + 0.01), "{what}: {line:?}");
            assert!(line.iter().all(|text| text.rect.max.x <= end + 0.01), "{what}: {line:?}");
            if counted {
                let count = &line[line.len() - 1];
                assert!(near(count.rect.max.x, end) && count.rect.min.x - line[line.len() - 2].rect.max.x >= 16.0 - 0.01, "{what}: {line:?}");
            }
            let button = if worded { 24.0 + rig.width(&place.back, strong(13.0)) } else { 20.0 };
            assert!(shot.spot(&Act::SearchBack).is_some_and(|rect| near(rect.width(), button)), "{what}: {:?}", shot.spot(&Act::SearchBack));
            feet_inside(&shot, 1.0, &[FIELD.y_range(), CHIPS, SAYS], &what);
        }
    }
}
