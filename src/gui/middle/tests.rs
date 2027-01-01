//! The Library frame's host, headless: its face forced on beside the
//! chrome's other parts, with no window, so no pass runs in a frame, and what
//! is tested is what the cells drew and registered, what the frame's slot
//! kept, and what the chrome reads of both.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

use super::*;
use crate::api::types::{Album, Genre, GenreList, GenreSource, GenreSources, JourneyStop, MoodFilter, MoodScale, Track, TrackMetadata};
use crate::config::ServerEntry;
use crate::gui::browse::egui_view::Body;
use crate::gui::moods::{self, RoomMoods};
use crate::gui::queue::tests::{gui_with, queued};
use crate::gui::window::panel::Claims;
use crate::gui::{
    ALBUMS_NAV, ARTISTS_NAV, Act, Faces, GENRES_NAV, LAST_PLAYED_NAV, List, MOST_PLAYED_NAV, NAV as ROOMS, PLAYLISTS_NAV, RATED_NAV, RECENT_NAV,
    RowVerb, SEARCH_NAV, SETTINGS_NAV, SONIC_NAV, SettingsRoom, chrome, render,
};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Effect, Entry, SonicSide, SonicView, Tab};
use crate::tui::worker::{ApiCmd, Event, LibraryData, LibraryNode};

/// Every part of the chrome egui's, the Library's frame among them, the
/// room inside it where it has a face of its own (Files, the list rooms, the
/// walls and the album's page, and Search, whoever's server is browsed), the
/// scrim under a modal that dims the window, and the modal layer: the track
/// sheet and its layers, and the empty queue's Recently played list.
pub(crate) const FRAME: Faces =
    Faces { strip: true, bar: true, quick: true, middle: true, room: true, scrim: true, layers: true };

/// Every part of the chrome egui's but the Library's frame and its room,
/// which the cells draw.
pub(crate) const FRAME_CELLS: Faces = Faces { middle: false, room: false, ..FRAME };

/// Every part of the chrome egui's but the modal layer, which the cells draw
/// over it: the track sheet and its layers, and Recently played.
pub(crate) const LAYERS_CELLS: Faces = Faces { layers: false, ..FRAME };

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

/// What Files' room draws from, while egui draws it.
pub(crate) fn files_view(gui: &Gui) -> Option<files::egui_view::FilesView<'_>> {
    match view(gui)?.room? {
        egui_view::RoomView::Files(room) => Some(room),
        _ => None,
    }
}

/// The nav rows of the six list rooms.
pub(crate) const LISTS: [usize; 6] = [ARTISTS_NAV, GENRES_NAV, RECENT_NAV, RATED_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV];

/// [`frame_gui`] with no song queued and the list room at nav row `nav` up,
/// `data` landed in it.
pub(crate) fn list_gui(nav: usize, data: LibraryData) -> Gui {
    let mut gui = frame_gui(0);
    gui.act(Act::Nav(nav));
    land(&mut gui, data);
    gui
}

/// `data` landed in the list on screen, as the answer to its ask.
pub(crate) fn land(gui: &mut Gui, data: LibraryData) {
    let node = gui.app.library_stack.here().clone();
    let effects = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data });
    gui.pend(effects);
}

/// `n` artists, "Artist 00", "Brtist 01" and on, round the alphabet.
pub(crate) fn artists(n: usize) -> LibraryData {
    LibraryData::Artists((0..n).map(|i| format!("{}rtist {i:02}", char::from(b'A' + (i % 26) as u8))).collect())
}

/// Genres by their tags, each with its songs' number, from a server that
/// has both kinds.
pub(crate) fn genres(list: &[(&str, u32)]) -> LibraryData {
    let genre = |(name, songs): &(&str, u32)| Genre { name: (*name).into(), track_count: Some(*songs) };
    let sources = Some(GenreSources { tag: 2, model: 3 });
    LibraryData::Genres(GenreList { genres: list.iter().map(genre).collect(), sources, shown: GenreSource::Tag })
}

/// `n` songs, "Song 00" on, each 4:12.
pub(crate) fn songs(n: usize) -> LibraryData {
    let one = |i: usize| {
        let metadata = TrackMetadata { title: Some(format!("Song {i:02}")), duration: Some(252.0), ..Default::default() };
        Track { filepath: format!("music/s{i:02}.mp3"), metadata }
    };
    LibraryData::Tracks((0..n).map(one).collect())
}

/// What the list of the room at nav row `nav` holds, a few of them.
pub(crate) fn listed(nav: usize) -> LibraryData {
    match nav {
        ARTISTS_NAV => artists(3),
        GENRES_NAV => genres(&[("ambient", 4), ("techno", 9)]),
        _ => songs(3),
    }
}

/// The room at nav row `nav` asked under a mood, its old rows standing until
/// the answer lands: its strip is up.
pub(crate) fn relaxed(gui: &mut Gui, nav: usize) {
    gui.app.capabilities.mood_filters = true;
    let filter = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    let _ = moods::apply(gui, nav, RoomMoods { filter, ..RoomMoods::default() });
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

/// The same in Settings, a room the cells draw inside the frame.
fn settings_gui(songs: usize) -> Gui {
    let mut gui = frame_gui(songs);
    gui.active = SETTINGS_NAV;
    gui
}

/// `count` songs listed in Files, with no folder.
fn tracks(count: usize) -> Vec<Entry> {
    let one = |i: usize| Entry::Track { label: format!("Song {i}"), track: Box::new(song(&format!("music/{i}.mp3"), &format!("Song {i}"))) };
    (0..count).map(one).collect()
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

/// The parts at 100×30, the bar's top on row 25: the nav, the banner's row,
/// Files' room and the queue panel.
const NAV: Rect = Rect { x: 0, y: 1, width: 17, height: 24 };
const AIR: Rect = Rect { x: 17, y: 1, width: 47, height: 1 };
const ROOM: Rect = Rect { x: 17, y: 1, width: 47, height: 24 };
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
/// columns, a pick's banner over the room, the queue panel's columns. A room
/// the cells draw between them (Settings) is drawn and registered as ever,
/// from column 17. A part still drawn in cells would lie under egui's and
/// take its presses.
#[test]
fn where_egui_draws_the_frame_the_cells_leave_the_nav_banner_and_queue_blank_and_register_nothing_there() {
    let _en = in_locale("en");
    let mut gui = settings_gui(12);
    let rows = draw(&mut gui);
    assert!(blank(&rows, NAV) && unregistered(&gui, NAV), "the nav's columns:\n{}", rows.join("\n"));
    assert!(blank(&rows, QUEUE) && unregistered(&gui, QUEUE), "the queue's:\n{}", rows.join("\n"));
    assert!(blank(&rows, AIR) && unregistered(&gui, AIR), "row 1 over the room");
    assert!(!arms_a_bar(&mut gui, Position { x: 99, y: 10 }), "no scroll bar beside the items");
    assert!(rows[2].chars().skip(17).collect::<String>().starts_with("PLAYBACK"), "the room from column 17: {:?}", rows[2]);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 4 }), Some(Act::Row(1)), "its rows' presses");

    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    let rows = draw(&mut gui);
    assert_eq!(gui.middle.mark.as_ref().and_then(|mark| mark.parts.banner), Some(AIR));
    assert!(blank(&rows, AIR) && unregistered(&gui, AIR), "the banner's row is egui's: {:?}", rows[1]);
    assert!(!rows.iter().any(|row| row.contains("Pick the start song")), "nor is the banner in cells anywhere");

    // The same Gui with the frame in cells draws and registers all of it.
    gui.chrome.forced = Some(FRAME_CELLS);
    let rows = draw(&mut gui);
    assert!(gui.middle.mark.is_none());
    assert!(!blank(&rows, NAV) && !unregistered(&gui, NAV));
    assert!(!blank(&rows, QUEUE) && !unregistered(&gui, QUEUE));
    assert!(rows[2].contains("Pick the start song"), "the cells' banner, on the room's row");
    assert!(arms_a_bar(&mut gui, Position { x: 99, y: 10 }));
}

/// A room the cells draw inside the frame (Settings) is no part of it, and is
/// drawn and claimed as before the frame had a room of its own: from column
/// 17, its first line on row 2, its rows' presses the cells registry's, the
/// chrome claiming the nav and the queue alone. Under a pick's banner it
/// starts a row lower, as under the cells' banner: the banner's part is row
/// 1, row 2 is air and the room runs from row 3, where its keys count its
/// rows from (`room_rect`). With no pick row 1 is no part of the frame's.
#[test]
fn a_cells_room_inside_the_frame_is_drawn_and_claimed_as_before() {
    let _en = in_locale("en");
    let mut gui = settings_gui(3);
    let room = |row: &str| row.chars().skip(17).take(47).collect::<String>();
    let rows = draw(&mut gui);
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert_eq!((mark.parts.banner, mark.parts.room, mark.room.is_none()), (None, None, true), "no banner, no room part");
    assert!(room(&rows[2]).starts_with("PLAYBACK"), "{:?}", rows[2]);
    assert_eq!(gui.room_rect().y, 2);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 4 }), Some(Act::Row(1)));
    assert_eq!(gui.chrome.claims.context, [NAV, QUEUE], "the frame's parts alone");
    assert!(view(&gui).is_some_and(|view| view.room.is_none()), "no room's view");

    gui.app.capture = Some(Capture::Sonic(SonicSide::End));
    let rows = draw(&mut gui);
    let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
    assert_eq!((parts.banner, parts.room), (Some(AIR), None));
    assert!(room(&rows[1]).trim().is_empty() && room(&rows[2]).trim().is_empty(), "the banner's row is egui's, the next is air: {:?}", &rows[1..3]);
    assert!(room(&rows[3]).starts_with("PLAYBACK"), "the room a row lower: {:?}", rows[3]);
    assert_eq!(gui.room_rect().y, 3);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 5 }), Some(Act::Row(1)), "its rows too");
    assert_eq!((parts.nav, parts.queue), (NAV, Some(QUEUE)), "the nav and the queue do not move");
    assert_eq!(gui.chrome.claims.context, [NAV, AIR, QUEUE]);
}

/// Files on the session's own server is a part of the frame where its room
/// has an egui face: the room's columns from the row under the strip, where
/// its line one reaches, to the bar; from the banner's row down under a pick,
/// and wider with the queue folded. So are the six list rooms, the Albums
/// room and Search there, and every one of them on a peer, their faces on.
/// Every other room, and Files with the room's face off, are none, whoever's
/// the server: the cells draw them. Guards a room of a peer's left out of the
/// frame that its own server's is in.
#[test]
fn the_rooms_with_a_face_are_a_part_of_the_frame_on_the_own_server_and_on_a_peer() {
    let _en = in_locale("en");
    let room = |gui: &mut Gui| -> Option<Rect> {
        draw(gui);
        gui.middle.mark.as_ref().expect("the frame's slot").parts.room
    };
    let mut gui = frame_gui(3);
    assert_eq!(room(&mut gui), Some(ROOM));
    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    assert_eq!(room(&mut gui), Some(Rect { y: 2, height: 23, ..ROOM }), "under a pick's banner");
    gui.app.capture = None;
    gui.queue_open = false;
    assert_eq!(room(&mut gui), Some(Rect { width: 80, ..ROOM }), "the queue folded");
    gui.queue_open = true;

    for (index, up) in ROOMS.iter().enumerate() {
        gui.active = index;
        let own = [FILES_NAV, ALBUMS_NAV, SEARCH_NAV].contains(&index) || LISTS.contains(&index);
        assert_eq!(room(&mut gui), own.then_some(ROOM), "{up:?}");
        gui.app.session.peer = Some((HOST.into(), 3));
        assert_eq!(room(&mut gui), own.then_some(ROOM), "a peer's {up:?}");
        gui.app.session.peer = None;
    }
    gui.active = FILES_NAV;
    assert_eq!(room(&mut gui), Some(ROOM));
    gui.chrome.forced = Some(Faces { room: false, ..FRAME });
    assert_eq!(room(&mut gui), None, "the room's face off");
    gui.app.session.peer = Some((HOST.into(), 3));
    assert_eq!(room(&mut gui), None, "and a peer's with it");
}

/// The six list rooms and the Albums room on the session's own server are a
/// part of the frame wherever their drill stands, in Files' columns, and the
/// cells draw and register nothing there: a list, while it loads as once it
/// has landed, and a genre's songs by the list rooms' face; the Albums room's
/// wall and an artist's by the wall's; an album opened from either by its
/// page's. With no session a room says what every room says then, wherever
/// its drill was left: a list room by the lists' face, the Albums room by the
/// wall's. One left nowhere, as a server switched while another screen stood
/// leaves it, is the frame's too. A peer's are the same faces', and any with
/// the room's face off are the cells'. Search is its own face's, whatever the
/// Library's drill stands on. Read by the drill alone, a wall or an album left
/// behind in another room (Search, Playlists) would be drawn over it.
#[test]
fn the_list_rooms_and_the_albums_room_are_a_part_of_the_frame_wherever_they_are_drilled() {
    let _en = in_locale("en");
    let face_up = |gui: &mut Gui, what: &str| -> Option<Room> {
        let rows = draw(gui);
        let mark = gui.middle.mark.as_ref().expect("the frame's slot");
        let (part, face) = (mark.parts.room, mark.face);
        assert_eq!((part, mark.room.is_some()), (face.map(|_| ROOM), face.is_some()), "{what}: the part and the slot by the face");
        assert_eq!(blank(&rows, ROOM) && unregistered(gui, ROOM), face.is_some(), "{what}: the cells draw it, or egui does:\n{}", rows.join("\n"));
        let drawn = view(gui).expect("the frame's view").room.map(|room| match room {
            egui_view::RoomView::Files(_) => Room::Files,
            egui_view::RoomView::Lists(_) => Room::Lists,
            egui_view::RoomView::Wall(_) => Room::Wall,
            egui_view::RoomView::Album(_) => Room::Album,
            egui_view::RoomView::Search(_) => Room::Search,
        });
        assert_eq!(drawn, face, "{what}: the view is its face's");
        face
    };
    // The same drill on a peer's session, with the room's face off, with no
    // session, in a room with a face of its own, and in one that has none.
    let elsewhere = |gui: &mut Gui, what: &str, offline: Room| {
        let up = gui.active;
        let own = face_up(gui, what);
        gui.app.session.peer = Some((HOST.into(), 3));
        assert_eq!((face_up(gui, what), own.is_some()), (own, true), "{what}: a peer's, as one's own");
        gui.app.session.peer = None;
        gui.chrome.forced = Some(Faces { room: false, ..FRAME });
        assert_eq!(face_up(gui, what), None, "{what}: with the room's face off");
        gui.chrome.forced = Some(FRAME);
        gui.app.connected = false;
        assert_eq!(face_up(gui, what), Some(offline), "{what}: no session");
        gui.app.connected = true;
        for (other, face) in [(SEARCH_NAV, Some(Room::Search)), (PLAYLISTS_NAV, None)] {
            gui.active = other;
            assert_eq!(face_up(gui, what), face, "{what}: left behind in {}", ROOMS[other].label());
        }
        gui.active = up;
    };
    for nav in LISTS {
        let what = ROOMS[nav].label();
        let mut gui = frame_gui(0);
        gui.act(Act::Nav(nav));
        assert!(gui.app.library.loading, "{what}");
        assert_eq!(face_up(&mut gui, &what), Some(Room::Lists), "{what}: while its list loads");
        land(&mut gui, listed(nav));
        assert_eq!(face_up(&mut gui, &what), Some(Room::Lists), "{what}: its list landed");
        elsewhere(&mut gui, &what, Room::Lists);
    }

    // Into a genre, its songs on their way and landed, and out.
    let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    assert!(matches!(gui.app.library_stack.here(), LibraryNode::Genre(..)), "inside a genre");
    assert_eq!(face_up(&mut gui, "a genre"), Some(Room::Lists), "a genre's songs, on their way");
    land(&mut gui, songs(3));
    assert_eq!(face_up(&mut gui, "a genre"), Some(Room::Lists), "and landed");
    gui.act(Act::LibBack);
    assert_eq!(face_up(&mut gui, "the genres again"), Some(Room::Lists));

    // Onto a wall, the Albums room's and an artist's, its albums on their way
    // and landed; into an album of it; and out.
    let albums = || {
        let album = |name: &str| Album { name: Some(name.into()), artist: Some("Artist 00".into()), ..Default::default() };
        LibraryData::Albums(vec![album("Dummy"), album("Third")])
    };
    for (nav, offline) in [(ALBUMS_NAV, Room::Wall), (ARTISTS_NAV, Room::Lists)] {
        let what = ROOMS[nav].label();
        let mut gui = frame_gui(0);
        gui.act(Act::Nav(nav));
        if nav == ARTISTS_NAV {
            land(&mut gui, listed(nav));
            gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
            assert!(matches!(gui.app.library_stack.here(), LibraryNode::Artist(_)), "on an artist's wall");
        }
        assert_eq!(face_up(&mut gui, &what), Some(Room::Wall), "{what}: the wall, its albums on their way");
        land(&mut gui, albums());
        assert_eq!(face_up(&mut gui, &what), Some(Room::Wall), "{what}: and landed");
        elsewhere(&mut gui, &format!("{what}, its wall"), offline);

        gui.act(Act::AlbCell(0));
        assert!(matches!(gui.app.library_stack.here(), LibraryNode::Album { .. }), "{what}: inside the album");
        assert_eq!(face_up(&mut gui, &what), Some(Room::Album), "{what}: an album, its songs on their way");
        land(&mut gui, songs(3));
        assert_eq!(face_up(&mut gui, &what), Some(Room::Album), "{what}: and landed");
        elsewhere(&mut gui, &format!("{what}, an album"), offline);
        gui.act(Act::LibBack);
        assert_eq!(face_up(&mut gui, &what), Some(Room::Wall), "{what}: the wall again");
    }

    // The drill left nowhere.
    for (nav, face) in [(ARTISTS_NAV, Room::Lists), (ALBUMS_NAV, Room::Wall)] {
        let mut gui = frame_gui(0);
        gui.active = nav;
        assert_eq!(gui.app.library_stack.here(), &LibraryNode::Root);
        assert_eq!(face_up(&mut gui, "the drill nowhere"), Some(face));
    }
}

/// In the running window Search is egui's, with no test asking for it
/// ([`ChromeUi::forced`]): as soon as the window's panel stands, with a session
/// and without one, on the session's own server and on a peer's. Guards a room
/// every test sees in egui and nobody else does.
///
/// [`ChromeUi::forced`]: crate::gui::chrome::ChromeUi
#[test]
fn search_is_egui_in_the_window_and_so_is_a_peers() {
    let mut gui = frame_gui(0);
    gui.act(Act::Nav(SEARCH_NAV));
    // As the window's own panel leaves them.
    (gui.faces, gui.chrome.forced) = (FRAME, None);
    assert_eq!(face_of(&gui), Some(Room::Search));
    gui.app.connected = false;
    assert_eq!(face_of(&gui), Some(Room::Search), "no session");
    gui.app.connected = true;
    gui.app.session.peer = Some((HOST.into(), 3));
    assert_eq!(face_of(&gui), Some(Room::Search), "a peer's");
    gui.app.connected = false;
    assert_eq!(face_of(&gui), Some(Room::Search), "a peer's that does not answer");
}

/// In the running window each of a peer's rooms has the face it has on the
/// session's own server, with no test asking for it ([`ChromeUi::forced`]),
/// with a session and without one: Files, Search, every list room, a genre's
/// songs, both walls and an album's page of either. The rooms nobody's face
/// draws are the cells' there too, and with the room's face off so is every
/// one. Guards a room of a peer's that every test sees in egui and nobody else
/// does.
///
/// [`ChromeUi::forced`]: crate::gui::chrome::ChromeUi
#[test]
fn a_peers_rooms_are_egui_in_the_window_as_ones_own_are() {
    // The face with the faces as the window's own panel leaves them, on the
    // session's own server and on a peer's, and there with the room's off.
    let faces_of = |gui: &mut Gui| -> [Option<Room>; 3] {
        let (forced, faces) = (gui.chrome.forced.take(), gui.faces);
        gui.faces = FRAME;
        let own = face_of(gui);
        gui.app.session.peer = Some((HOST.into(), 3));
        let peers = face_of(gui);
        gui.faces.room = false;
        let off = face_of(gui);
        gui.app.session.peer = None;
        (gui.chrome.forced, gui.faces) = (forced, faces);
        [own, peers, off]
    };
    let mut gui = frame_gui(0);
    for (index, room) in ROOMS.iter().enumerate() {
        gui.active = index;
        for connected in [true, false] {
            gui.app.connected = connected;
            let face = match index {
                FILES_NAV => Some(Room::Files),
                SEARCH_NAV => Some(Room::Search),
                ALBUMS_NAV => Some(Room::Wall),
                _ => LISTS.contains(&index).then_some(Room::Lists),
            };
            assert_eq!(faces_of(&mut gui), [face, face, None], "{}, connected: {connected}", room.label());
        }
    }

    // Down each drill of the Library rooms.
    let album = || LibraryData::Albums(vec![Album { name: Some("Dummy".into()), artist: Some("Artist 00".into()), ..Default::default() }]);
    let on_both = |gui: &mut Gui, face: Room| assert_eq!(faces_of(gui), [Some(face), Some(face), None]);
    let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut gui, songs(3));
    on_both(&mut gui, Room::Lists);
    for nav in [ALBUMS_NAV, ARTISTS_NAV] {
        let mut gui = frame_gui(0);
        gui.act(Act::Nav(nav));
        if nav == ARTISTS_NAV {
            land(&mut gui, listed(nav));
            gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
        }
        land(&mut gui, album());
        on_both(&mut gui, Room::Wall);
        gui.act(Act::AlbCell(0));
        land(&mut gui, songs(3));
        on_both(&mut gui, Room::Album);
    }
}

/// Where egui draws Files, the cells draw nothing in the room's columns and
/// register nothing there, no press, right press or scroll bar, though its
/// list overflows; the room neither opened nor closed in cells, so nothing of
/// theirs spilled over the nav. The tips row under the bar is the cells'
/// still, as with the room in cells. A cells click left there would take a
/// press under egui's control.
#[test]
fn where_egui_draws_files_the_cells_draw_and_register_nothing_in_its_columns() {
    let _en = in_locale("en");
    let mut gui = frame_gui(12);
    gui.app.files.set(tracks(40));
    let rows = draw(&mut gui);
    assert!(blank(&rows, ROOM) && unregistered(&gui, ROOM), "the room's columns:\n{}", rows.join("\n"));
    assert!(!arms_a_bar(&mut gui, Position { x: 63, y: 10 }), "no scroll bar of the cells'");
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert!(mark.room_from.is_none() && mark.spill.is_empty(), "no room opened in cells");
    assert!(mark.room.is_some(), "the room's slot ran");

    // The same Gui with Files in cells: its rows and its scroll bar there.
    gui.chrome.forced = Some(Faces { room: false, ..FRAME });
    let rows = draw(&mut gui);
    assert!(!blank(&rows, ROOM) && !unregistered(&gui, ROOM));
    assert!(arms_a_bar(&mut gui, Position { x: 63, y: 10 }));

    let tips = |gui: &mut Gui| draw(gui)[29].clone();
    gui.config.gui.key_hints = true;
    gui.ui.key_hints = true;
    let cells = tips(&mut gui);
    gui.chrome.forced = Some(FRAME);
    assert!(!cells.trim().is_empty(), "the tips row");
    assert_eq!(tips(&mut gui), cells, "the tips row, the cells' still");
}

/// With the room's face off and the frame's on, which only a test asks for
/// now (the window turns both on together), Files is the cells' inside the
/// egui frame, as it was before the frame had a room: drawn from column 17,
/// its rows' presses and a song's right press registered, a row lower under a
/// pick's banner; no room part, no slot, no view, the chrome claiming the nav
/// and the queue alone. It is the oracle the room's controls are held to
/// (`chrome::tests`).
#[test]
fn with_the_room_off_files_is_the_cells_inside_the_frame() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    gui.chrome.forced = Some(Faces { room: false, ..FRAME });
    let rows = draw(&mut gui);
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert_eq!((mark.parts.room, mark.room.is_none()), (None, true));
    assert!(blank(&rows, NAV) && blank(&rows, QUEUE), "the frame is egui's");
    assert!(rows[2].chars().skip(17).collect::<String>().starts_with("Files"), "the room from column 17: {:?}", rows[2]);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 5 }), Some(Act::PaneRow(List::Files, 0, RowVerb::Open)));
    assert_eq!(gui.ui.hit_context(Position { x: 20, y: 6 }), Some(Act::More(Tab::Files, 1)), "the song's right press");
    assert_eq!(gui.chrome.claims.context, [NAV, QUEUE]);
    assert!(view(&gui).is_some_and(|view| view.room.is_none()));

    gui.app.capture = Some(Capture::Sonic(SonicSide::End));
    let rows = draw(&mut gui);
    assert!(rows[3].chars().skip(17).collect::<String>().starts_with("Files"), "a row lower: {:?}", rows[3]);
    assert_eq!(gui.ui.hit(Position { x: 20, y: 6 }), Some(Act::PaneRow(List::Files, 0, RowVerb::Open)));
}

/// The room's slot windows Files' list where the cells' draw would, once a
/// frame, by the whole rows of 20 points its face shows: 16 at 800×480, 15
/// under a banner or with key hints, 10 at the floor with key hints, 32 at
/// 1280×800. It windows only with a session up, the folder listed and
/// something in it; a reveal asked while a folder lists waits for the
/// listing. The cursor revealed is on the face's rows, not the cells' 20,
/// and the view's window is the slot's. Windowed twice, or by the cells'
/// rows, a reveal would be spent on rows nobody sees.
#[test]
fn the_rooms_slot_windows_the_files_view_once_by_whole_20_pt_rows() {
    let _en = in_locale("en");
    let slot = |gui: &Gui| gui.middle.mark.as_ref().and_then(|mark| mark.room.clone()).expect("the room's slot");
    // The window in cells, key hints, a pick's banner, the queue open: the
    // rows that fit.
    let fits = [
        ((100, 30, false, false, true), 16),
        ((100, 30, false, true, true), 15),
        ((100, 30, true, false, true), 15),
        ((100, 30, true, true, true), 14),
        ((100, 30, false, false, false), 16),
        ((100, 24, true, false, true), 10),
        ((100, 24, true, true, true), 9),
        ((100, 24, false, false, true), 11),
        ((160, 50, false, false, true), 32),
        ((160, 50, true, false, true), 31),
    ];
    for ((w, h, hints, banner, open), fit) in fits {
        let what = format!("{w}×{h}, hints {hints}, banner {banner}, queue {open}");
        let mut gui = frame_gui(3);
        gui.app.files.set(tracks(60));
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        gui.queue_open = open;
        gui.app.capture = banner.then_some(Capture::Sonic(SonicSide::Start));
        draw_at(&mut gui, w, h);
        let slot = slot(&gui);
        assert_eq!((slot.geom.fit, slot.window), (fit, Some((0, fit))), "{what}");
        assert_eq!(slot.cells, Cells::opening(Rect::new(0, 0, w, h)), "{what}: the opening's cells, no panel standing");
    }

    // The keyboard's cursor on the 21st song, a reveal asked: the view ends on
    // it, by the face's 16 rows.
    let mut gui = frame_gui(3);
    gui.app.files.set(tracks(60));
    gui.app.files.state.select(Some(20));
    gui.files_view.pick_up();
    draw(&mut gui);
    assert_eq!(slot(&gui).window, Some((5, 16)), "the cursor revealed on the last row");
    assert!(!gui.files_view.reveal && gui.files_view.scroll == 5, "the reveal spent, the scroll written back");
    let room = files_view(&gui).expect("the room's view");
    let Body::Rows(rows) = room.body else { panic!("the rows") };
    assert_eq!((rows.first, rows.visible, rows.cursor), (5, 16, Some(20)), "the view's window is the slot's");

    // A click's reveal, asked as a folder lists: it waits for the listing.
    gui.files_view.scroll = 0;
    gui.files_view.reveal = true;
    gui.app.files.state.select(Some(40));
    gui.app.files.loading = true;
    draw(&mut gui);
    assert_eq!(slot(&gui).window, None, "no window while a folder lists");
    assert!(gui.files_view.reveal, "the reveal waits");
    assert!(files_view(&gui).is_some_and(|room| matches!(room.body, Body::Listing)));
    gui.app.files.loading = false;
    draw(&mut gui);
    assert_eq!(slot(&gui).window, Some((25, 16)), "the listing landed, the row revealed");
    assert!(!gui.files_view.reveal);

    // Nothing listed, and no session: no window, and nothing spent.
    gui.files_view.reveal = true;
    gui.app.files.set(Vec::new());
    draw(&mut gui);
    assert_eq!(slot(&gui).window, None, "nothing listed");
    assert!(files_view(&gui).is_some_and(|room| matches!(room.body, Body::Empty(_))));
    gui.app.files.set(tracks(60));
    gui.app.connected = false;
    draw(&mut gui);
    assert_eq!(slot(&gui).window, None, "no session");
    assert!(files_view(&gui).is_some_and(|room| room.head.is_none() && matches!(room.body, Body::Disconnected(_))));
    assert!(gui.files_view.reveal, "still asked");
}

/// A list room's slot windows its list where the cells' draw would, once a
/// frame, by the whole rows of 20 points its strips' lines leave: 16 of them
/// with no line kept, as in Files, 15 with one and 14 with two at 800×480;
/// 11, 10 and 9 at the floor, one fewer with key hints; 32, 31 and 30 at
/// 1280×800. A line is kept wherever a strip could stand (Q-S4-2): over 25
/// artists or more, and over a song list whose room offers the mood Filters,
/// chosen or not; two only while a mood stands over such a list of artists,
/// whose letters then stand under it. Last played keeps none. A filter that
/// narrows the artists under 25 stands their letters down and keeps their
/// line. The cursor, whose place counts the hidden `..`, is revealed on the
/// rows drawn, and a root filtered to nothing under a held cursor, which
/// rests on the hidden row then, has no window. A genre's songs still on
/// their way have none, and a reveal asked waits for them; rows a mood asks
/// for again keep theirs; with no session there is no window, no line and no
/// strip, whatever list was left. Windowed twice, or by the cells' rows, a
/// reveal would be spent on rows nobody sees.
#[test]
fn a_list_rooms_slot_windows_its_list_by_the_rows_its_strip_lines_leave() {
    let _en = in_locale("en");
    let slot = |gui: &Gui| gui.middle.mark.as_ref().and_then(|mark| mark.room.clone()).expect("the room's slot");
    type Up = fn() -> Gui;
    let moodless: Up = || list_gui(LAST_PLAYED_NAV, songs(60));
    let offered: Up = || {
        let mut gui = list_gui(RATED_NAV, songs(60));
        gui.app.capabilities.mood_filters = true;
        gui
    };
    let lettered: Up = || list_gui(ARTISTS_NAV, artists(60));
    let both: Up = || {
        let mut gui = list_gui(ARTISTS_NAV, artists(60));
        relaxed(&mut gui, ARTISTS_NAV);
        gui
    };
    let rooms = [("Last played", moodless, 0), ("Rated, its moods offered", offered, 1), ("sixty artists", lettered, 1), ("sixty artists under a mood", both, 2)];
    // The window in cells and key hints: the rows that fit with no line.
    for ((w, h, hints), fit) in [((100, 30, false), 16), ((100, 24, false), 11), ((100, 24, true), 10), ((160, 50, false), 32)] {
        for (what, up, lines) in rooms {
            let what = format!("{what} at {w}×{h}, hints {hints}");
            let mut gui = up();
            gui.config.gui.key_hints = hints;
            gui.ui.key_hints = hints;
            draw_at(&mut gui, w, h);
            let slot = slot(&gui);
            assert_eq!((slot.strips.lines, slot.geom.strips.iter().flatten().count()), (lines, lines), "{what}: the lines kept");
            assert_eq!((slot.geom.fit, slot.window), (fit - lines, Some((0, fit - lines))), "{what}: the rows on view");
            assert_eq!(slot.geom.rows.min.y, slot.geom.top + 48.0 + 20.0 * lines as f32, "{what}: the rows from the foot of the lines");
        }
    }

    // The letters stand down under 25 rows, and their line stays.
    let mut gui = lettered();
    gui.app.library.apply_filter("artist".into());
    draw(&mut gui);
    assert!(gui.app.library.entries.len() < 25, "narrowed");
    assert_eq!(slot(&gui).strips.lines, 1, "the line kept");

    // The keyboard's cursor on the 21st artist, the pane's row after the
    // hidden `..`: the view ends on it, by the face's 15 rows.
    let mut gui = lettered();
    gui.app.library.state.select(Some(21));
    gui.library.view.pick_up();
    draw(&mut gui);
    assert_eq!(slot(&gui).window, Some((6, 15)), "the cursor revealed on the last row");
    assert!(!gui.library.view.reveal && gui.library.view.scroll == 6, "the reveal spent, the scroll written back");
    gui.app.library.apply_filter("nobody".into());
    gui.library.view.pick_up();
    draw(&mut gui);
    assert_eq!(gui.app.library.state.selected(), Some(0), "the cursor on the hidden row");
    assert_eq!(slot(&gui).window, None, "a root filtered to nothing");

    // Into a genre with the cursor held: the reveal waits for its songs.
    let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4), ("techno", 60)]));
    gui.act(Act::PaneRow(List::Library, 2, RowVerb::Open));
    gui.library.view.reveal = true;
    draw(&mut gui);
    assert_eq!((slot(&gui).window, gui.library.view.reveal), (None, true), "its songs on their way");
    land(&mut gui, songs(60));
    draw(&mut gui);
    assert_eq!((slot(&gui).window, gui.library.view.reveal), (Some((0, 16)), false), "its songs landed");

    // Asked again under a mood the old rows stand, windowed.
    let mut gui = both();
    draw(&mut gui);
    assert!(gui.app.library.loading && slot(&gui).window.is_some(), "the old rows windowed until the answer lands");

    // No session, sixty artists left in the pane.
    gui.app.connected = false;
    gui.library.view.reveal = true;
    draw(&mut gui);
    let left = slot(&gui);
    assert_eq!((left.strips, left.window, left.geom.fit), (library::Strips::default(), None, 16), "no session: no line, no window");
    assert!(gui.library.view.reveal, "still asked");
}

/// While Files' open filter is egui's, its caret is noted for the input
/// method and nothing asks the surface's blink: egui's caret is steady, so
/// no frame is owed for a flip nobody sees. With the room's face off the
/// cells' own open filter blinks, and keeps its clock as ever. Asked by the
/// room's slot, the blink would wake the player twice a second for nothing.
#[test]
fn the_room_keeps_no_blink_clock() {
    let _en = in_locale("en");
    let mut gui = frame_gui(3);
    gui.app.files.apply_filter("night".into());
    gui.app.filtering = true;
    draw(&mut gui);
    assert!(gui.ui.caret_at().is_some(), "the open filter's caret noted");
    assert_eq!(gui.ui.caret_next_flip(), None, "and no blink owed");
    gui.chrome.forced = Some(Faces { room: false, ..FRAME });
    draw(&mut gui);
    assert!(gui.ui.caret_at().is_some() && gui.ui.caret_next_flip().is_some(), "the cells' field blinks");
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

/// The frame's parts are the nav's columns, Files' room's and those from the
/// queue's rule on, from row 1 to the bar: the queue's only while it is open,
/// and all of them shorter by the tips row. The room's part is its own
/// columns alone: the air between them and the rule, and the bar's rows, are
/// never the frame's, and no two parts meet.
#[test]
fn the_frames_parts_are_the_nav_the_room_and_the_queue_from_row_1_to_the_bar() {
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
            assert_eq!(parts.room, Some(Rect::new(room.x, 1, room.width, top - 1)), "{what}: the room's columns");
            assert_eq!(parts.queue, open.then(|| Rect::new(w - 34, 1, 34, top - 1)), "{what}");
            let columns = Rect { y: 1, width: room.width + if open { 2 } else { 0 }, height: top - 1, ..room };
            let mut others = [Some(parts.nav), parts.queue].into_iter().flatten();
            assert!(others.all(|part| !part.intersects(columns)), "{what}: the room's columns and the air");
            for (k, part) in parts.all().enumerate() {
                assert!(parts.all().skip(k + 1).all(|other| !other.intersects(part)), "{what}: {part:?} meets another");
            }
            assert_eq!(parts.all().count(), 2 + usize::from(open), "{what}");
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
    let act = Act::SrvRemove(gui.config.servers[1].url.clone());
    let remove = registered(&gui, &act);
    assert!(remove.right() > 64 && remove.right() <= QUEUE.x, "the word ends in the air: {remove:?}");
    let word: String = rows[usize::from(remove.y)].chars().skip(usize::from(remove.x)).take(usize::from(remove.width)).collect();
    assert_eq!(word, "remove");
    for at in remove.positions() {
        assert!(!gui.chrome.claims.holds(at) && gui.ui.hit(at).as_ref() == Some(&act), "the room's at {at:?}");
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
    let remove = registered(&gui, &Act::SrvRemove(gui.config.servers[1].url.clone()));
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

    gui.chrome.forced = Some(FRAME_CELLS);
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
    assert_eq!(before.0.context, [NAV, ROOM, QUEUE]);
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
    cells.chrome.forced = Some(FRAME_CELLS);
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
/// rows with a hint of two lines and of three), where the cells draw the
/// list: from the chip's last row, on the panel's columns and as wide as the
/// cells hang it. Near the bar it hangs from higher up, over the openers, so
/// it keeps room for five songs, or for all of them where there are fewer:
/// at the floor the egui chip would leave it one, and on the third line's
/// hint would hang it over the bar.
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
        gui.chrome.forced = Some(LAYERS_CELLS);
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
/// popup of the chrome's is up and no modal: the sheet and a Sonic dialog
/// each stash the pointer for the screen beneath, as every modal that dims
/// the window does (D-S3-39), and the frame is unlit under either.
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
    assert!(!gui.middle.mark.as_ref().unwrap().pointer, "a Sonic dialog stashes it too");
    assert!(!lit(&gui, false), "and the frame is unlit under it");
}
