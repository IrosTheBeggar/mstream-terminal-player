//! The Library frame's host, headless: its face forced on beside the
//! chrome's other parts, with no window, so no pass runs in a frame, and what
//! is tested is what the cells drew and registered, what the frame's slot
//! kept, and what the chrome reads of both.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

use super::*;
use crate::api::types::{JourneyStop, Track, TrackMetadata};
use crate::config::ServerEntry;
use crate::gui::queue::tests::{gui_with, queued};
use crate::gui::window::panel::Claims;
use crate::gui::{Act, Faces, List, RowVerb, SETTINGS_NAV, SONIC_NAV, SettingsRoom, chrome, render};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Effect, Entry, SonicSide, SonicView, Tab};
use crate::tui::worker::ApiCmd;

/// Every part of the chrome egui's, the Library's frame among them.
pub(crate) const FRAME: Faces = Faces { strip: true, bar: true, quick: true, middle: true };

/// The session's server in the queue's fixture.
const HOST: &str = "http://host:3000";

fn song(path: &str, title: &str) -> Track {
    Track { filepath: path.into(), metadata: TrackMetadata { title: Some(title.into()), ..Default::default() } }
}

/// A connected session with a folder and a song listed in Files and `songs`
/// songs queued, every part of the chrome egui's.
pub(crate) fn frame_gui(songs: usize) -> Gui {
    let row = |i: usize| queued(&format!("music/{i}.mp3"), &format!("Song {i}"), Some("Vela"), Some(&format!("{i}.jpeg")), 180.0, HOST);
    let mut gui = gui_with((0..songs).map(row).collect());
    gui.app.files.set(vec![
        Entry::Dir { label: "Ambient".into(), path: "music/Ambient".into() },
        Entry::Track { label: "Night Drive".into(), track: Box::new(song("music/a.mp3", "Night Drive")) },
    ]);
    gui.chrome.forced = Some(FRAME);
    gui
}

/// The same with no song queued and the DJ armed, which offers its openers
/// there, `recent` songs played last among them.
pub(crate) fn openers_gui(recent: usize) -> Gui {
    let mut gui = frame_gui(0);
    gui.app.dj_server = Some(HOST.into());
    let songs = (0..recent).map(|i| song(&format!("music/r{i}.mp3"), &format!("Recent {i}"))).collect();
    gui.app.dj_recent = Some((HOST.into(), Some(songs)));
    gui
}

/// A road of the Sonic path's over the room, whose Save is the one control of
/// a room's that reaches over the nav's columns while the queue is open.
fn road_gui() -> Gui {
    let mut gui = frame_gui(3);
    gui.app.capabilities.discovery_path = true;
    gui.active = SONIC_NAV;
    gui.app.tab = Tab::SonicPath;
    let stop = |path: &str, title: &str, t: f64| JourneyStop {
        filepath: path.into(),
        t,
        similarity: 1.0,
        metadata: TrackMetadata { title: Some(title.into()), ..Default::default() },
    };
    let sonic = &mut gui.app.sonic;
    sonic.start = Some(song("lib/a.mp3", "A"));
    sonic.end = Some(song("lib/b.mp3", "B"));
    sonic.view = SonicView::Results;
    sonic.fetched = true;
    sonic.stops = vec![stop("lib/a.mp3", "A", 0.0), stop("lib/b.mp3", "B", 1.0)];
    gui
}

/// One frame at `w`×`h`, its rows.
pub(crate) fn draw_at(gui: &mut Gui, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect()
}

fn draw(gui: &mut Gui) -> Vec<String> {
    draw_at(gui, 100, 30)
}

fn grid() -> Rect {
    Rect::new(0, 0, 100, 30)
}

/// The parts at 100×30, the bar's top on row 25: the nav, the banner's row
/// and the queue panel.
const NAV: Rect = Rect { x: 0, y: 1, width: 17, height: 24 };
const AIR: Rect = Rect { x: 17, y: 1, width: 47, height: 1 };
const QUEUE: Rect = Rect { x: 66, y: 1, width: 34, height: 24 };

/// Whether the cells drew nothing in `rect`.
fn blank(rows: &[String], rect: Rect) -> bool {
    rect.positions().all(|at| rows[usize::from(at.y)].chars().nth(usize::from(at.x)) == Some(' '))
}

/// Whether the cells registered no press and no right press in `rect`.
fn unregistered(gui: &Gui, rect: Rect) -> bool {
    rect.positions().all(|at| gui.ui.hit(at).is_none() && gui.ui.hit_context(at).is_none())
}

/// Whether a press at `at` takes hold of a scroll bar of the cells'.
fn arms_a_bar(gui: &mut Gui, at: Position) -> bool {
    gui.ui.arm_bars(at);
    let held = gui.ui.holding_bar();
    gui.ui.release();
    held
}

/// Where `act` is registered this frame.
fn registered(gui: &Gui, act: &Act) -> Rect {
    let clicks = gui.ui.clicks_since(Mark::default());
    clicks.iter().find(|(_, a)| a == act).unwrap_or_else(|| panic!("{act:?} registered")).0
}

/// Where egui draws the frame, the cells draw nothing in its parts and
/// register nothing there, no press, right press or scroll bar: the nav's
/// columns, a pick's banner over the room, the queue panel's columns. The
/// room between them is drawn and registered as ever, from column 17. A part
/// still drawn in cells would lie under egui's and take its presses.
#[test]
fn where_egui_draws_the_frame_the_cells_leave_the_nav_banner_and_queue_blank_and_register_nothing_there() {
    let _en = in_locale("en");
    let mut gui = frame_gui(12);
    let rows = draw(&mut gui);
    assert!(blank(&rows, NAV) && unregistered(&gui, NAV), "the nav's columns:\n{}", rows.join("\n"));
    assert!(blank(&rows, QUEUE) && unregistered(&gui, QUEUE), "the queue's:\n{}", rows.join("\n"));
    assert!(blank(&rows, AIR) && unregistered(&gui, AIR), "row 1 over the room");
    assert!(!arms_a_bar(&mut gui, Position { x: 99, y: 10 }), "no scroll bar beside the items");
    assert!(rows[2].chars().skip(17).collect::<String>().starts_with("Files"), "the room from column 17: {:?}", rows[2]);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 5 }), Some(Act::PaneRow(List::Files, 0, RowVerb::Open)));
    assert_eq!(gui.ui.hit_context(Position { x: 20, y: 6 }), Some(Act::More(Tab::Files, 1)), "the song's right press");

    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    let rows = draw(&mut gui);
    assert_eq!(gui.middle.mark.as_ref().and_then(|mark| mark.parts.banner), Some(AIR));
    assert!(blank(&rows, AIR) && unregistered(&gui, AIR), "the banner's row is egui's: {:?}", rows[1]);
    assert!(!rows.iter().any(|row| row.contains("Pick the start song")), "nor is the banner in cells anywhere");

    // The same Gui with the frame in cells draws and registers all of it.
    gui.chrome.forced = Some(Faces { middle: false, ..FRAME });
    let rows = draw(&mut gui);
    assert!(gui.middle.mark.is_none());
    assert!(!blank(&rows, NAV) && !unregistered(&gui, NAV));
    assert!(!blank(&rows, QUEUE) && !unregistered(&gui, QUEUE));
    assert!(rows[2].contains("Pick the start song"), "the cells' banner, on the room's row");
    assert!(arms_a_bar(&mut gui, Position { x: 99, y: 10 }));
}

/// Under a pick's banner a room the cells draw starts a row lower, as it
/// does under the cells' banner: the banner's part is row 1, row 2 is air
/// and the room runs from row 3, where its keys count its rows from
/// (`room_rect`). With no pick the room starts on row 2 and row 1 is no
/// part of the frame's.
#[test]
fn under_a_picks_banner_a_cells_room_still_starts_a_row_lower() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    let room = |row: &str| row.chars().skip(17).take(47).collect::<String>();
    let rows = draw(&mut gui);
    assert_eq!(gui.middle.mark.as_ref().map(|mark| mark.parts.banner), Some(None));
    assert!(room(&rows[2]).starts_with("Files"), "{:?}", rows[2]);
    assert_eq!(gui.room_rect().y, 2);

    gui.app.capture = Some(Capture::Sonic(SonicSide::End));
    let rows = draw(&mut gui);
    let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
    assert_eq!(parts.banner, Some(AIR));
    assert!(room(&rows[1]).trim().is_empty() && room(&rows[2]).trim().is_empty(), "the banner's row is egui's, the next is air: {:?}", &rows[1..3]);
    assert!(room(&rows[3]).starts_with("Files"), "the room a row lower: {:?}", rows[3]);
    assert_eq!(gui.room_rect().y, 3);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 6 }), Some(Act::PaneRow(List::Files, 0, RowVerb::Open)), "its rows too");
    assert_eq!((parts.nav, parts.queue), (NAV, Some(QUEUE)), "the nav and the queue do not move");
}

/// The banner's face is handed the words the cells would draw: the key at
/// their end only while key hints are on, and none with no pick armed.
#[test]
fn the_banners_words_are_the_cells() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    let words = "Pick the start song — click a track anywhere in the library";
    for (hints, words) in [(false, words.to_string()), (true, format!("{words} · Esc cancels"))] {
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        draw(&mut gui);
        let view = view(&gui).expect("the frame's view");
        assert_eq!((view.banner, view.key_hints), (Some(words), hints));
    }
    gui.app.capture = None;
    draw(&mut gui);
    assert_eq!(view(&gui).and_then(|view| view.banner), None);
}

/// The frame's parts are the nav's columns and those from the queue's rule on,
/// from row 1 to the bar: the queue's only while it is open, and both shorter
/// by the tips row. The room's own columns, the air between them and the rule,
/// and the bar's rows are never the frame's.
#[test]
fn the_frames_parts_are_the_columns_the_room_leaves_from_row_1_to_the_bar() {
    let _en = in_locale("en");
    for (w, h, hints) in [(100, 30, false), (100, 24, true), (100, 24, false), (160, 50, false)] {
        for open in [true, false] {
            let mut gui = frame_gui(3);
            gui.config.gui.key_hints = hints;
            gui.ui.key_hints = hints;
            gui.queue_open = open;
            draw_at(&mut gui, w, h);
            let what = format!("{w}×{h}, hints {hints}, queue {open}");
            let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
            let room = content_rect(w, h, open, hints);
            let top = h - bar::BAR_ROWS - u16::from(hints);
            assert_eq!(parts.nav, Rect::new(0, 1, 17, top - 1), "{what}");
            assert_eq!(parts.queue, open.then(|| Rect::new(w - 34, 1, 34, top - 1)), "{what}");
            let room = Rect { width: room.width + if open { 2 } else { 0 }, ..room };
            assert!(parts.all().all(|part| !part.intersects(room)), "{what}: the room's columns");
            assert_eq!(parts.all().count(), 1 + usize::from(open), "{what}");
            assert!(parts.all().all(|part| part.bottom() == top), "{what}: down to the bar");
            let view = view(&gui).expect("the frame's view");
            assert_eq!((view.parts, view.bar_top, view.key_hints), (parts, top, hints), "{what}");
            assert_eq!(*view.nav, nav::lines(&gui, Rect::new(0, 0, w, h)), "{what}: the cells' lines");
            assert_eq!(view.banner, None, "{what}");
        }
    }
}

/// A room's control that reaches over the nav keeps its cells: at 100
/// columns with the queue open, the Sonic road's Save stands over the nav's
/// right edge. Its cells are not the frame's to claim, the press there is
/// Save's, and the frame's paint is cut round all of it, so the button shows
/// whole. The room's other controls cut nothing.
#[test]
fn a_rooms_spilled_controls_keep_their_cells() {
    let _en = in_locale("en");
    let mut gui = road_gui();
    draw(&mut gui);
    let save = registered(&gui, &Act::SonSave);
    let over = save.intersection(NAV);
    assert!(!over.is_empty() && over != save, "Save reaches over the nav's columns: {save:?}");
    let live = chrome::live(&gui, grid());
    for at in over.positions() {
        assert_eq!(gui.ui.hit(at), Some(Act::SonSave), "the press at {at:?}");
        assert!(!live.middle.iter().any(|rect| rect.contains(at)), "not the frame's at {at:?}");
        assert!(!gui.chrome.claims.holds(at) && !gui.chrome.claims.holds_context(at));
    }
    for at in NAV.positions().filter(|at| !over.contains(*at)) {
        assert!(gui.chrome.claims.holds(at) && gui.chrome.claims.holds_context(at), "the rest of the nav is, {at:?}");
    }
    assert_eq!(chrome::holes(&gui, grid()).middle, [save], "the frame's paint is cut round it, and round nothing else");

    gui.queue_open = false;
    draw(&mut gui);
    assert!(!registered(&gui, &Act::SonSave).intersects(NAV), "with the queue folded the road has the room");
    assert!(chrome::holes(&gui, grid()).middle.is_empty());
}

/// The cut round a room's control stands under a layer that drops the cells'
/// registries after it: the DJ's opening question over the road. The
/// registry holds no Save then, nor does the question cover its cells over
/// the nav, so only the copy the slot kept leaves it whole: without it the
/// nav's ground would paint over Save's left end. The frame takes no press
/// anywhere under the question.
#[test]
fn a_rooms_spill_still_cuts_the_frames_paint_under_a_layer_that_drops_the_registries() {
    let _en = in_locale("en");
    let mut gui = road_gui();
    draw(&mut gui);
    let save = registered(&gui, &Act::SonSave);
    let over = save.intersection(NAV);
    assert!(!over.is_empty());

    gui.app.dj_chooser = Some(Default::default());
    draw(&mut gui);
    assert!(gui.ui.clicks_since(Mark::default()).iter().all(|(_, act)| *act != Act::SonSave), "the question dropped Save's press");
    let frame = gui.middle.mark.clone().expect("the frame's slot");
    let question = gui.ui.overlays_since(frame.mark).to_vec();
    assert!(!question.is_empty() && !question.iter().any(|rect| rect.intersects(over)), "the question is elsewhere: {question:?}");
    let holes = chrome::holes(&gui, grid()).middle;
    assert!(holes.contains(&save), "Save's cells over the nav are left to it: {holes:?}");
    assert!(question.iter().all(|rect| holes.contains(rect)), "and the question's to the question");
    assert_eq!(chrome::live(&gui, grid()).middle, Vec::<Rect>::new());
    assert!(gui.chrome.claims.context.is_empty());
}

/// The Manage servers room, its cursor on a server that is not the default
/// and is reached by its code, which has the most verbs; the queue open, 12
/// songs in it.
fn servers_gui() -> Gui {
    let mut gui = frame_gui(12);
    for url in ["http://attic.local:3000", "mstream+iroh://endpointabcdef123456"] {
        gui.config.servers.push(ServerEntry { url: url.into(), ..Default::default() });
    }
    gui.active = SETTINGS_NAV;
    gui.settings_room = Some(SettingsRoom::Servers);
    gui.servers.cursor = 1;
    gui
}

/// A room's word that runs on past its columns, as far as the queue's rule, is
/// whole and takes its press, as in cells: in English the Manage servers
/// room's remove, on the server that is connected, ends in the air before the
/// rule. Were the air the queue's, its ground would lie over the last letter.
#[test]
fn a_rooms_word_that_ends_before_the_queues_rule_is_whole() {
    let _en = in_locale("en");
    let mut gui = servers_gui();
    gui.app.connected = true;
    gui.app.session.server_id = gui.config.servers[1].url.clone();
    let rows = draw(&mut gui);
    let remove = registered(&gui, &Act::SrvRemove(1));
    assert!(remove.right() > 64 && remove.right() <= QUEUE.x, "the word ends in the air: {remove:?}");
    let word: String = rows[usize::from(remove.y)].chars().skip(usize::from(remove.x)).take(usize::from(remove.width)).collect();
    assert_eq!(word, "remove");
    for at in remove.positions() {
        assert!(!gui.chrome.claims.holds(at) && gui.ui.hit(at) == Some(Act::SrvRemove(1)), "the room's at {at:?}");
    }
}

/// A room's words that run on past the queue's rule lie under the queue, which
/// the cells draw after the room: in Spanish the Manage servers room's remove
/// stands on the songs' columns. The queue keeps those cells, left presses,
/// right ones and the hand, and nothing is cut out of it: else the word would
/// stand across a song, and a press on that song would ask to remove the
/// server.
#[test]
fn a_rooms_words_that_run_under_the_queue_lie_under_it() {
    if in_own_process(&["es"]).is_none() {
        return;
    }
    let mut gui = servers_gui();
    draw(&mut gui);
    let remove = registered(&gui, &Act::SrvRemove(1));
    let over = remove.intersection(QUEUE);
    assert!(over.right() > 70, "the word reaches the songs' columns: {remove:?}");
    for at in over.positions() {
        assert!(gui.chrome.claims.holds(at) && gui.chrome.claims.holds_context(at), "the queue's at {at:?}");
    }
    let holes = chrome::holes(&gui, grid());
    assert_eq!((holes.middle, holes.queue), (Vec::new(), Vec::new()), "nothing is cut out of the frame for it");
    for (at, shows) in [(over.positions().last(), false), (Some(Position { x: 40, y: 12 }), true)] {
        gui.ui.pointer = at;
        assert_eq!(chrome::hand(&gui, true), shows, "the hand the cells ask for, at {at:?}");
    }
    gui.ui.pointer = None;

    gui.chrome.forced = Some(Faces { middle: false, ..FRAME });
    draw(&mut gui);
    for at in over.positions().filter(|at| at.x >= 68) {
        assert!(matches!(gui.ui.hit(at), Some(Act::QueueRow(_))), "in cells the song has the press at {at:?}: {:?}", gui.ui.hit(at));
    }
}

/// Below the window's floor the mini player takes everything: the frame has
/// no slot, no view and claims nothing, left presses or right. Back at the
/// floor and over it, it stands where it stood.
#[test]
fn the_mini_player_takes_the_frame_off_and_it_comes_back() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    draw(&mut gui);
    let before = (gui.chrome.claims.clone(), gui.middle.mark.as_ref().map(|mark| mark.parts));
    assert_eq!(before.0.context, [NAV, QUEUE]);
    for (w, h) in [(99, 30), (100, 23), (60, 15)] {
        draw_at(&mut gui, w, h);
        assert!(gui.middle.mark.is_none() && view(&gui).is_none(), "{w}×{h}: the mini player");
        assert!(!lit(&gui, false), "{w}×{h}");
        assert_eq!(gui.chrome.claims, Claims::default(), "{w}×{h}");
        let grid = Rect::new(0, 0, w, h);
        assert!(chrome::live(&gui, grid).middle.is_empty() && chrome::holes(&gui, grid).middle.is_empty(), "{w}×{h}");
    }
    draw(&mut gui);
    assert_eq!((gui.chrome.claims.clone(), gui.middle.mark.as_ref().map(|mark| mark.parts)), before, "back as it was");
}

/// At the queue's slot the panel takes its step for the frame, as it does
/// where the cells draw it: the same window on the items, the playing item
/// revealed when the track changes and not again, the same covers asked for,
/// once. Skipped, the panel would show no window and ask for no cover.
#[test]
fn the_queues_slot_takes_the_panels_step_where_the_cells_would_draw_it() {
    let _en = in_locale("en");
    let asks = |gui: &Gui| -> Vec<String> {
        let mut files: Vec<String> = gui
            .pending
            .iter()
            .filter_map(|effect| match effect {
                Effect::Api(ApiCmd::AlbumArt { file, .. }) => Some(file.clone()),
                _ => None,
            })
            .collect();
        files.sort();
        files
    };
    let mut egui = frame_gui(12);
    let mut cells = frame_gui(12);
    cells.chrome.forced = Some(Faces { middle: false, ..FRAME });
    // What plays, and where the wheel left the view: at first the view as it
    // is; the last item, revealed; the same one, the view wheeled away.
    for (playing, wheeled) in [(None, None), (Some(11), None), (Some(11), Some(1)), (Some(2), None)] {
        for gui in [&mut egui, &mut cells] {
            gui.app.queue.current = playing;
            gui.queue_view.scroll = wheeled.unwrap_or(gui.queue_view.scroll);
            draw(gui);
        }
        let what = format!("{playing:?} playing, wheeled {wheeled:?}");
        assert_eq!(egui.queue_view.scroll, cells.queue_view.scroll, "{what}");
        assert_eq!(egui.last_playing, cells.last_playing, "{what}");
        assert_eq!(asks(&egui), asks(&cells), "{what}");
        let window = egui.middle.mark.as_ref().and_then(|mark| mark.queue);
        assert_eq!(window, Some(queue::Window { first: cells.queue_view.scroll, visible: 7, selected: None }), "{what}");
    }
    assert_eq!(asks(&egui).len(), 12, "every item came on view, its cover asked for once");

    let mut empty = frame_gui(0);
    draw(&mut empty);
    assert_eq!(empty.middle.mark.as_ref().map(|mark| mark.queue), Some(None), "an empty queue has no window");
}

/// The songs the open Recently played list shows, and the list's box.
fn recent_list(gui: &Gui) -> (usize, Rect) {
    let clicks = gui.ui.clicks_since(Mark::default());
    let songs = clicks.iter().filter(|(_, act)| matches!(act, Act::DjRecentPick(_))).count();
    let boxes = gui.ui.overlays_since(Mark::default());
    assert_eq!(boxes.len(), 1, "the list alone is up: {boxes:?}");
    (songs, boxes[0])
}

/// The empty queue's Recently played list hangs under its chip, as the last
/// pass drew it (a window draws none in a test: the chip is set by hand, its
/// rows with a hint of two lines and of three): from the chip's last row, on
/// the panel's columns and as wide as the cells hang it. Near the bar it
/// hangs from higher up, over the openers, so it keeps room for five songs,
/// or for all of them where there are fewer: at the floor the egui chip would
/// leave it one, and on the third line's hint would hang it over the bar.
#[test]
fn the_recently_played_list_hangs_under_the_egui_chip_and_keeps_five_songs_at_the_floor() {
    let _en = in_locale("en");
    let (two_lines, three_lines) = (Rect::new(68, 12, 17, 3), Rect::new(68, 13, 17, 3));
    // The window, the hints, the chip, the songs in hand; the list's first
    // row, and the songs it shows.
    let cases = [
        (100, 30, false, two_lines, 3, 15, 3),
        (100, 30, false, three_lines, 3, 16, 3),
        (100, 30, false, two_lines, 20, 15, 8),
        (100, 24, false, two_lines, 20, 12, 5),
        (100, 24, false, three_lines, 20, 12, 5),
        (100, 24, true, two_lines, 20, 11, 5),
        (100, 24, true, three_lines, 20, 11, 5),
        (100, 24, true, two_lines, 5, 11, 5),
        (100, 24, true, two_lines, 2, 14, 2),
        (100, 24, true, three_lines, 1, 15, 1),
        (160, 50, false, Rect::new(128, 12, 17, 3), 20, 15, 20),
    ];
    for (w, h, hints, chip, songs, first, shown) in cases {
        let what = format!("{w}×{h}, hints {hints}, a chip on {chip:?}, {songs} songs");
        let mut gui = openers_gui(songs);
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        draw_at(&mut gui, w, h);
        gui.middle.recent_chip = Some(chip);
        gui.act(Act::DjRecentOpen);
        draw_at(&mut gui, w, h);
        assert!(gui.dj.recent.is_some(), "{what}: the list stands");
        let (on_view, at) = recent_list(&gui);
        assert_eq!((at.x, at.y, at.width), (w - 32, first, 31), "{what}");
        assert_eq!(on_view, shown, "{what}");
        assert!(on_view >= songs.min(5), "{what}");
        assert!(at.y <= chip.bottom(), "{what}: never lower than the chip's foot");
        assert!(at.bottom() <= bar::top(Rect::new(0, 0, w, h), hints), "{what}: over the bar: {at:?}");
        // It stands from frame to frame, the chip drawn under it.
        draw_at(&mut gui, w, h);
        assert_eq!(recent_list(&gui), (on_view, at), "{what}: and the frame after");
    }
}

/// Where the last pass drew no chip there is nothing for the Recently played
/// list to hang under, and it closes: the panel's folded, the songs gone, the
/// frame just come back.
#[test]
fn the_recently_played_list_closes_where_no_chip_is_drawn() {
    let _en = in_locale("en");
    let mut gui = openers_gui(3);
    draw(&mut gui);
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    assert_eq!(gui.dj.recent, None, "no chip");

    let chip = Some(Rect::new(68, 12, 17, 3));
    gui.middle.recent_chip = chip;
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    assert_eq!(gui.dj.recent, Some(0), "a chip");
    gui.middle.recent_chip = None;
    draw(&mut gui);
    assert_eq!(gui.dj.recent, None, "the chip gone");

    gui.middle.recent_chip = chip;
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    gui.queue_open = false;
    draw(&mut gui);
    assert_eq!(gui.dj.recent, None, "the panel folded");
}

/// The frame lights only where the pointer stood as the Library drew, no
/// popup of the chrome's is up and no modal: the cells' nav lights under the
/// playlist and Sonic dialogs, which do not stash the pointer, and the frame
/// does not.
#[test]
fn the_frame_lights_only_with_the_pointer_and_nothing_up_over_it() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    draw(&mut gui);
    assert!(!lit(&gui, false), "no pointer yet");
    gui.ui.pointer = Some(Position { x: 4, y: 6 });
    draw(&mut gui);
    assert!(lit(&gui, false));
    assert!(!lit(&gui, true), "a popup of the chrome's holds the pointer");

    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    assert!(!gui.middle.mark.as_ref().unwrap().pointer && !lit(&gui, false), "the sheet stashes the pointer");
    gui.act(Act::SheetClose);
    draw(&mut gui);
    assert!(lit(&gui, false), "the sheet gone");

    gui.sonic.menu = Some(SonicSide::Start);
    draw(&mut gui);
    assert!(gui.middle.mark.as_ref().unwrap().pointer, "a Sonic dialog stashes none");
    assert!(!lit(&gui, false), "and the frame is unlit under it all the same");
}
