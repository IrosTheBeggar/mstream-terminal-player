//! The Search room's shell, headless: who holds the keys while a search is
//! typed, what ends the typing, what each way out of the room leaves behind,
//! and the two hands the room has, the rows' and the chips'.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Position;
use ratatui::style::Modifier;
use rust_i18n::t;
use serde_json::{Value, json};

use super::class_label;
use crate::gui::discover::taste_bar::BarRoom;
use crate::gui::{
    ALBUMS_NAV, ARTISTS_NAV, Act, DISCOVER_NAV, DJ_NAV, FILES_NAV, GENRES_NAV, Gui, LAST_PLAYED_NAV, List, MOST_PLAYED_NAV,
    NAV, PEER_RECS_NAV, PLAYLISTS_NAV, RATED_NAV, RECENT_NAV, RowVerb, SEARCH_NAV, SETTINGS_NAV, SONIC_NAV, Screen,
    SettingsRoom, actions, discover, dj, handle_key, peer_recs, render, ytdl,
};
use crate::kit::theme::th;
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Effect, Entry, Focus, SEARCH_CLASSES, SearchClass, SearchNode, SearchPhase, SeedList, SonicSide, Tab};
use crate::tui::worker::{ApiCmd, Event, LibraryData, LibraryNode};

/// A server nobody answers for: nothing a test does reaches out.
const HOST: &str = "http://host.invalid:3000";

const LOCALES: [&str; 10] = ["en", "de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];

/// The rooms that have a filter of their own.
const FILTERED: [usize; 9] = [
    FILES_NAV, ALBUMS_NAV, ARTISTS_NAV, GENRES_NAV, RECENT_NAV, RATED_NAV, PLAYLISTS_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV,
];

/// A connected session on a server that offers every room.
fn stage() -> Gui {
    let mut gui = peer_recs::kit::peer_gui();
    gui.app.session.server = HOST.into();
    gui.app.session.server_id = HOST.into();
    let ping = crate::api::types::Ping {
        vpaths: vec!["music".into()],
        transcode: Some(crate::api::types::TranscodeInfo::default()),
        no_upload: Some(false),
        ytdl: 1,
        ..Default::default()
    };
    ytdl::observe(&mut gui, &Event::Connected { server: HOST.into(), id: HOST.into(), username: None, token: None, ping: Box::new(ping) });
    gui.queue_open = true;
    gui
}

fn key(gui: &mut Gui, code: KeyCode) {
    assert!(!handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE)), "{code:?} quit");
}

fn type_text(gui: &mut Gui, words: &str) {
    for c in words.chars() {
        key(gui, KeyCode::Char(c));
    }
}

fn buffer(gui: &mut Gui) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
    terminal.backend().buffer().clone()
}

fn line(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect()
}

/// Hits in the server's own shape: so many of each class, in the menu's
/// order.
fn hits(counts: [usize; 5]) -> Value {
    let [artists, albums, title, files, lyrics] = counts;
    let song = |class: &str, i: usize| {
        json!({
            "name": format!("Vela - {class} {i:02}"), "album_art_file": null, "filepath": format!("music/Vela/{class} {i:02}.mp3"),
            "metadata": { "artist": "Vela", "album": "Cassini", "title": format!("{class} {i:02}"), "duration": 200.0 }
        })
    };
    let songs = |class: &str, n: usize| (0..n).map(|i| song(class, i)).collect::<Vec<_>>();
    json!({
        "artists": (0..artists).map(|i| json!({ "name": format!("Artist {i:02}"), "album_art_file": null, "filepath": false })).collect::<Vec<_>>(),
        "albums": (0..albums).map(|i| json!({
            "name": format!("Album {i:02}"), "album_art_file": null, "album_artist": "Vela", "year": 2019, "filepath": false
        })).collect::<Vec<_>>(),
        "title": songs("Song", title), "files": songs("File", files), "lyrics": songs("Line", lyrics),
    })
}

/// `words`' answer lands.
fn land(gui: &mut Gui, words: &str, hits: Value) {
    let results = Box::new(serde_json::from_value(hits).expect("the server's shape"));
    let generation = gui.app.session_gen();
    let effects = gui.app.apply_event(Event::SearchResults { query: words.into(), results, generation });
    gui.pend(effects);
}

/// `/`, and `words` in place of what the box held.
fn type_search(gui: &mut Gui, words: &str) {
    key(gui, KeyCode::Char('/'));
    assert!(gui.app.editing_query && gui.active == SEARCH_NAV, "the box is open");
    while !gui.app.query.is_empty() {
        key(gui, KeyCode::Backspace);
    }
    type_text(gui, words);
}

/// "moon" searched, its hits landed: the class menu, its cursor held as the
/// Enter that asked leaves it.
fn landed(counts: [usize; 5]) -> Gui {
    let mut gui = stage();
    type_search(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    land(&mut gui, "moon", hits(counts));
    assert_eq!(gui.app.search_phase(), SearchPhase::Landed);
    gui.pending.clear();
    gui
}

/// [`landed`], and the next search being typed over it: "light", never asked.
fn typing() -> Gui {
    let mut gui = landed([2, 2, 3, 1, 1]);
    type_search(&mut gui, "light");
    gui
}

fn searches(gui: &Gui) -> usize {
    gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::Search { .. }))).count()
}

// ── The picks ───────────────────────────────────────────────────────────────

/// One of the five picks a song row answers: who asked, how it is armed by
/// its own road, and the room it goes home to — none for the DJ's first song.
#[derive(Clone, Copy)]
struct Pick {
    name: &'static str,
    arm: fn(&mut Gui),
    stands: fn(&Gui) -> bool,
    home: Option<usize>,
}

const PICKS: [Pick; 5] = [
    Pick {
        name: "Sonic Path's",
        arm: |gui| {
            gui.act(Act::SonBrowse(SonicSide::Start));
        },
        stands: |gui| gui.app.capture == Some(Capture::Sonic(SonicSide::Start)),
        home: Some(SONIC_NAV),
    },
    Pick {
        name: "the DJ's first song",
        arm: |gui| {
            gui.act(Act::DjPick);
        },
        stands: |gui| gui.app.capture == Some(Capture::DjSeed),
        home: None,
    },
    Pick {
        name: "Discover's",
        arm: |gui| {
            gui.act(Act::Nav(DISCOVER_NAV));
            <discover::Room as BarRoom>::choose_song(gui);
        },
        stands: |gui| gui.app.capture == Some(Capture::TasteSeed) && !peer_recs::picking(&gui.app),
        home: Some(DISCOVER_NAV),
    },
    Pick {
        name: "Peer recs'",
        arm: |gui| {
            gui.act(Act::Nav(PEER_RECS_NAV));
            <peer_recs::Room as BarRoom>::choose_song(gui);
        },
        stands: |gui| gui.app.capture == Some(Capture::TasteSeed) && peer_recs::picking(&gui.app),
        home: Some(PEER_RECS_NAV),
    },
    Pick {
        name: "the Seeds sheet's",
        arm: arm_seeds,
        stands: |gui| gui.app.capture == Some(Capture::Seeds(SeedList::MoreLike)),
        home: Some(DJ_NAV),
    },
];

/// Quick config's Seeds, More like's Add song: over whatever room is up, and
/// to Files by no nav row. The first ↓ shows the sheet's hand, the second
/// steps it off the mode.
fn arm_seeds(gui: &mut Gui) {
    gui.act(Act::DjQuick(dj::QuickAct::Press(dj::quick::QStop::Seeds)));
    key(gui, KeyCode::Down);
    key(gui, KeyCode::Down);
    key(gui, KeyCode::Char(' '));
    assert_eq!((gui.screen, gui.active), (Screen::Library, FILES_NAV));
}

impl Pick {
    fn armed(&self, gui: &mut Gui) {
        (self.arm)(gui);
        assert!((self.stands)(gui), "{}: armed", self.name);
    }
}

// ── Who holds the keys ──────────────────────────────────────────────────────

/// A way out of a room, named for what an assertion says.
type Door = (String, Box<dyn Fn(&mut Gui)>);

/// Every way out of Search that can leave its box as it stood: a nav row by
/// itself, and what changes the room without one.
fn doors() -> Vec<Door> {
    let mut doors: Vec<Door> = vec![
        ("the nav's row".into(), Box::new(|_| {})),
        ("another tab, and the nav's row".into(), Box::new(|gui| {
            gui.act(Act::Screen(Screen::NowPlaying));
        })),
        ("quick config's Add song".into(), Box::new(arm_seeds)),
        ("Let me choose, from Now Playing".into(), Box::new(|gui| {
            gui.act(Act::Screen(Screen::NowPlaying));
            gui.act(Act::DjPick);
            assert_eq!((gui.screen, gui.active), (Screen::Library, FILES_NAV), "the App brought the browser up");
        })),
    ];
    for pick in PICKS {
        // Armed, and Search opened under its banner: the pick stands there.
        let over_search = move |gui: &mut Gui| {
            pick.armed(gui);
            gui.act(Act::Nav(SEARCH_NAV));
            type_search(gui, "light");
            assert!((pick.stands)(gui), "{}: stands over Search", pick.name);
        };
        doors.push((format!("{} banner's [X]", pick.name), Box::new(move |gui| {
            over_search(gui);
            gui.act(Act::CaptureCancel);
        })));
        doors.push((format!("the MP3 tab, with {} pick", pick.name), Box::new(move |gui| {
            over_search(gui);
            gui.act(Act::Screen(Screen::Device));
        })));
        doors.push((format!("a song for {} pick", pick.name), Box::new(move |gui| {
            over_search(gui);
            gui.act(Act::PaneRow(List::Search, 2, RowVerb::Open));
            type_search(gui, "light");
            gui.act(Act::PaneRow(List::Search, 1, RowVerb::Open));
            assert_eq!(gui.app.capture, None, "{}: answered", pick.name);
        })));
    }
    doors
}

/// Search's box takes keys only while Search is the room up: whichever way
/// the room was left with the box open, the next room's filter gets what is
/// typed into it, and Enter there asks no search. The App asks the box
/// before the filter, so a box left open took the filter's letters unseen,
/// and Enter searched for them.
#[test]
fn a_filter_typed_after_any_way_out_of_search_is_that_rooms() {
    let _en = in_locale("en");
    for (what, leave) in doors() {
        for room in FILTERED {
            let what = format!("{what}, {}", NAV[room].label());
            let mut gui = typing();
            leave(&mut gui);
            if dj::modal_open(&gui) {
                // The Seeds sheet, back over its room with its pick gone.
                key(&mut gui, KeyCode::Esc);
            }
            if gui.active != room || gui.screen != Screen::Library {
                gui.act(Act::Nav(room));
            }
            assert_eq!((gui.active, gui.screen), (room, Screen::Library), "{what}");
            key(&mut gui, KeyCode::Char('f'));
            type_text(&mut gui, "zq");
            let tab = gui.browse_tab();
            assert_eq!(gui.app.pane_for(tab).filter, "zq", "{what}: the filter's");
            assert_eq!((gui.app.query.as_str(), gui.app.editing_query), ("moon", false), "{what}: Search rests on its words");
            gui.pending.clear();
            key(&mut gui, KeyCode::Enter);
            assert_eq!((searches(&gui), gui.app.filtering), (0, false), "{what}: Enter keeps the filter");
        }
    }
}

/// Every nav row ends the edit, the rooms without a filter among them: their
/// own fields and keys are asked after the box too.
#[test]
fn every_nav_row_out_of_search_shuts_its_box() {
    let _en = in_locale("en");
    for room in (0..NAV.len()).filter(|room| *room != SEARCH_NAV) {
        let mut gui = typing();
        gui.act(Act::Nav(room));
        assert_eq!(gui.active, room, "{}: the gates let it in", NAV[room].label());
        assert_eq!((gui.app.query.as_str(), gui.app.editing_query), ("moon", false), "{}", NAV[room].label());
    }
}

/// While the box is open every character typed is text, the queue panel
/// holding the focus or not: a press on a queue row gives it the panel, and
/// `C` in "Cassini" cleared the queue, `<` and `>` moved its rows. Enter
/// hands the keys to the hits, so the next arrow walks them and not the
/// queue.
#[test]
fn every_letter_typed_in_the_box_is_text_with_the_queue_holding_the_focus() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    gui.act(Act::PaneRow(List::Search, 2, RowVerb::Open));
    gui.act(Act::PaneRow(List::Search, 1, RowVerb::Queue));
    gui.act(Act::PaneRow(List::Search, 2, RowVerb::Queue));
    let queued = gui.app.queue.items.len();
    assert!(queued >= 2);
    for c in (' '..='~').chain("éçかー".chars()) {
        type_search(&mut gui, "");
        gui.act(Act::QueueRow(0));
        assert_eq!(gui.app.focus, Focus::Queue, "the press gives the panel the keys");
        let was = (gui.app.volume, gui.queue_open, gui.app.queue.shuffle);
        key(&mut gui, KeyCode::Char(c));
        assert_eq!(gui.app.query, c.to_string(), "{c:?}");
        assert_eq!((gui.app.queue.items.len(), gui.active, gui.screen), (queued, SEARCH_NAV, Screen::Library), "{c:?}");
        assert_eq!((gui.app.volume, gui.queue_open, gui.app.queue.shuffle), was, "{c:?}");
        assert!(gui.app.editing_query && !gui.modal_open(), "{c:?}");
        key(&mut gui, KeyCode::Esc);
        assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (false, "moon"), "the first Esc is the box's");
        assert_eq!(gui.app.focus, Focus::Queue, "and the panel keeps the focus a press gave it");
    }

    type_search(&mut gui, "Cassini");
    gui.act(Act::QueueRow(0));
    key(&mut gui, KeyCode::Enter);
    land(&mut gui, "Cassini", hits([2, 2, 3, 1, 1]));
    assert_eq!(gui.app.focus, Focus::Browser, "the search asked: the keys are its hits'");
    key(&mut gui, KeyCode::Down);
    assert_eq!(gui.app.search.state.selected(), Some(1), "\u{2193} walks them");
    assert_eq!(gui.app.queue.state.selected(), Some(0), "and not the queue");
}

/// Something done to the GUI, beside what names it.
type Step = fn(&mut Gui);

/// What a pick can be let go over: Search's box and a room's filter, each in
/// its room.
const PROMPTS: [(&str, usize, Step); 2] = [
    ("Search's box", SEARCH_NAV, |gui| {
        gui.act(Act::Nav(SEARCH_NAV));
        type_search(gui, "au");
    }),
    ("a filter", FILES_NAV, |gui| {
        gui.act(Act::Nav(FILES_NAV));
        key(gui, KeyCode::Char('f'));
        type_text(gui, "au");
        assert!(gui.app.filtering);
    }),
];

/// Home, the pick gone: the room that asked, or the room it was let go in.
fn went_home(gui: &Gui, pick: &Pick, room: usize, what: &str) {
    assert_eq!(gui.app.capture, None, "{what}: the pick is gone");
    assert_eq!((gui.screen, gui.active), (Screen::Library, pick.home.unwrap_or(room)), "{what}: home");
    assert_eq!(dj::modal_open(gui), pick.home == Some(DJ_NAV), "{what}: the Seeds sheet comes back with its own pick alone");
    no_prompt(gui, what);
}

fn no_prompt(gui: &Gui, what: &str) {
    assert!(!gui.app.editing_query && !gui.app.filtering, "{what}: no prompt left under it");
    assert!(!gui.app.show_help, "{what}: no Cancel too many, which is the App's help screen");
}

/// The banner's `[X]` lets each of the five picks go in one press, whatever
/// is being typed under it. It sent one Cancel, which the prompt took, and
/// went home with the pick still armed: the next song pressed in any room was
/// swallowed by it.
#[test]
fn the_banners_x_lets_every_pick_go_over_every_prompt() {
    let _en = in_locale("en");
    for pick in &PICKS {
        for (prompt, room, open) in PROMPTS {
            let what = format!("{} pick over {prompt}", pick.name);
            let mut gui = stage();
            pick.armed(&mut gui);
            open(&mut gui);
            assert!((pick.stands)(&gui), "{what}: stands");
            gui.act(Act::CaptureCancel);
            went_home(&gui, pick, room, &what);
        }
        // The deepest the prompts go: the box, under the DJ's word field on
        // Now Playing, whose own banner has the [X].
        let what = format!("{} pick over two prompts", pick.name);
        let mut gui = stage();
        pick.armed(&mut gui);
        gui.act(Act::Nav(SEARCH_NAV));
        type_search(&mut gui, "au");
        gui.act(Act::Screen(Screen::NowPlaying));
        gui.app.dj_keyword = Some("li".into());
        gui.act(Act::CaptureCancel);
        assert_eq!((gui.app.capture, gui.app.dj_keyword.clone()), (None, None), "{what}");
        assert!(!gui.app.show_help, "{what}");
        if let Some(home) = pick.home {
            assert_eq!((gui.screen, gui.active), (Screen::Library, home), "{what}: home");
        }
    }
    // With no pick there is nothing to let go, and no Cancel is sent.
    let mut gui = stage();
    gui.act(Act::CaptureCancel);
    assert!(!gui.app.show_help);
}

/// Esc takes one layer at a time: the prompt first, the pick standing and no
/// room changed, then the pick, which goes home. For every pick over every
/// prompt, the queue panel holding the focus or not.
#[test]
fn esc_ends_the_prompt_and_the_next_esc_lets_every_pick_go() {
    let _en = in_locale("en");
    for pick in &PICKS {
        for (prompt, room, open) in PROMPTS {
            for queue in [false, true] {
                let what = format!("{} pick over {prompt}, the queue's focus {queue}", pick.name);
                let mut gui = stage();
                pick.armed(&mut gui);
                open(&mut gui);
                if queue {
                    gui.app.focus = Focus::Queue;
                }
                key(&mut gui, KeyCode::Esc);
                no_prompt(&gui, &what);
                assert!((pick.stands)(&gui), "{what}: the pick still stands");
                assert_eq!((gui.screen, gui.active), (Screen::Library, room), "{what}: and nothing went home");
                if queue {
                    gui.app.focus = Focus::Browser;
                }
                key(&mut gui, KeyCode::Esc);
                went_home(&gui, pick, room, &what);
            }
        }
    }
}

/// Esc never sends a pick home while it still stands: over Sonic Path's name
/// for a saved path, which is asked after the pick's own Esc, it shuts the
/// name alone and no room changes. Discover's and Peer recs' went home armed
/// there, behind a room that looked done with them.
#[test]
fn esc_over_the_sonic_rooms_name_leaves_a_pick_standing_where_it_is() {
    let _en = in_locale("en");
    for pick in PICKS.iter().filter(|pick| pick.home != Some(SONIC_NAV)) {
        let mut gui = stage();
        pick.armed(&mut gui);
        gui.act(Act::Nav(SONIC_NAV));
        gui.app.sonic_playlist_name = Some("Night".into());
        key(&mut gui, KeyCode::Esc);
        assert_eq!(gui.app.sonic_playlist_name, None, "{}: the name is shut", pick.name);
        assert!((pick.stands)(&gui), "{}: the pick stands", pick.name);
        assert_eq!(gui.active, SONIC_NAV, "{}: and nothing went home", pick.name);
        key(&mut gui, KeyCode::Esc);
        went_home(&gui, pick, SONIC_NAV, pick.name);
    }
}

/// The MP3 Player tab lets an armed pick go as it opens, as the `[X]` does:
/// on that tab Enter and Esc start and leave a write. With a prompt open its
/// one Cancel went to the prompt, and the pick stood under the tab.
#[test]
fn the_mp3_tab_lets_every_pick_go_over_every_prompt() {
    let _en = in_locale("en");
    for pick in &PICKS {
        for (prompt, room, open) in PROMPTS {
            let what = format!("{} pick over {prompt}", pick.name);
            let mut gui = stage();
            pick.armed(&mut gui);
            open(&mut gui);
            gui.act(Act::Screen(Screen::Device));
            assert_eq!((gui.screen, gui.app.capture), (Screen::Device, None), "{what}");
            // Only Sonic Path's goes home under the tab; no sheet comes up
            // over it.
            let home = if pick.home == Some(SONIC_NAV) { SONIC_NAV } else { room };
            assert_eq!(gui.active, home, "{what}");
            assert!(!gui.modal_open(), "{what}");
            no_prompt(&gui, &what);
        }
    }
}

// ── What ends the typing ────────────────────────────────────────────────────

/// A press that acts on the list ends the typing over it, the box saying the
/// list's own words again, and does what it says: every verb of every kind of
/// row, and a song's sheet, by its `[⋯]` or a right press. The box kept the
/// keys, so the next ↓ was swallowed and an `a` typed.
#[test]
fn a_press_that_acts_on_the_list_ends_the_typing() {
    let _en = in_locale("en");
    let open = |i: usize| Act::PaneRow(List::Search, i, RowVerb::Open);
    let titles = |gui: &Gui| gui.app.search_node() == &SearchNode::Class(SearchClass::Titles);
    type Did<'a> = &'a dyn Fn(&Gui) -> bool;
    let cases: [(&str, Option<usize>, Act, Did); 8] = [
        ("a class", None, open(2), &titles),
        ("an artist", Some(0), open(1), &|gui| matches!(gui.app.search_node(), SearchNode::Library(LibraryNode::Artist(_)))),
        ("the way out", Some(2), open(0), &|gui| gui.app.search_node() == &SearchNode::Root),
        ("a song", Some(2), open(1), &|gui| gui.app.queue.items.len() == 3),
        ("play now", Some(2), Act::PaneRow(List::Search, 1, RowVerb::Now), &|gui| !gui.app.queue.items.is_empty()),
        ("add next", Some(2), Act::PaneRow(List::Search, 1, RowVerb::Next), &|gui| gui.app.queue.items.len() == 1),
        ("add", Some(2), Act::PaneRow(List::Search, 1, RowVerb::Queue), &|gui| gui.app.queue.items.len() == 1),
        ("the sheet", Some(2), Act::More(Tab::Search, 1), &actions::modal_open),
    ];
    for (what, class, act, did) in cases {
        let mut gui = landed([2, 2, 3, 1, 1]);
        if let Some(class) = class {
            gui.act(open(class));
        }
        type_search(&mut gui, "light");
        gui.act(act);
        assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (false, "moon"), "{what}");
        assert!(did(&gui), "{what}: and did what it says");
        assert_eq!(searches(&gui), 0, "{what}: nothing searched");
    }
}

/// What does not act on the list leaves the typing be: a class chip, which
/// asks nothing, the wheel, the list's thumb, and a press in the queue.
#[test]
fn a_chip_the_wheel_the_thumb_and_the_queue_leave_the_box_open() {
    let _en = in_locale("en");
    for act in [Act::Chip(1), Act::ScrollBy(List::Search, 1), Act::ScrollTo(List::Search, 2), Act::QueueRow(0)] {
        let mut gui = typing();
        gui.act(act.clone());
        assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (true, "light"), "{act:?}");
        key(&mut gui, KeyCode::Char('s'));
        assert_eq!(gui.app.query, "lights", "{act:?}: and typing goes on");
    }
}

// ── Arriving ────────────────────────────────────────────────────────────────

/// Search opens its box by itself where a search is the next thing to do,
/// nothing asked yet or the last one failed, and not over one on its way or
/// landed: by its nav row from another room or pressed again, and as a session
/// arrives with the room up. A search empties its hits as it goes out, and
/// "no hits" was the test: looking at Files while it ran and coming back
/// opened the box over the wait, and the hits landed under a box that took
/// the arrows.
#[test]
fn the_box_opens_by_itself_where_a_search_is_next_and_nowhere_else() {
    let _en = in_locale("en");
    let phases: [(SearchPhase, Step, bool); 4] = [
        (SearchPhase::Never, |_| {}, true),
        (SearchPhase::Out, |gui| {
            type_search(gui, "moon");
            key(gui, KeyCode::Enter);
        }, false),
        (SearchPhase::Failed, |gui| {
            type_search(gui, "moon");
            key(gui, KeyCode::Enter);
            let generation = gui.app.session_gen();
            gui.app.apply_event(Event::SearchFailed { query: "moon".into(), generation, why: "could not reach server".into() });
        }, true),
        (SearchPhase::Landed, |gui| {
            type_search(gui, "moon");
            key(gui, KeyCode::Enter);
            land(gui, "moon", hits([2, 0, 3, 0, 0]));
        }, false),
    ];
    let ways: [(&str, Step); 3] = [
        ("from another room", |gui| {
            gui.act(Act::Nav(FILES_NAV));
            gui.act(Act::Nav(SEARCH_NAV));
        }),
        ("its own row again", |gui| {
            gui.act(Act::Nav(SEARCH_NAV));
        }),
        ("the session back", |gui| {
            gui.active = SEARCH_NAV;
            gui.app.tab = Tab::Files;
            gui.reopen_room();
        }),
    ];
    for (phase, stand, opens) in phases {
        for (what, way) in ways {
            let mut gui = stage();
            stand(&mut gui);
            assert_eq!(gui.app.search_phase(), phase);
            way(&mut gui);
            assert_eq!((gui.active, gui.app.tab), (SEARCH_NAV, Tab::Search), "{phase:?}, {what}");
            assert_eq!(gui.app.editing_query, opens, "{phase:?}, {what}");
            assert!(!opens || !gui.search_view.held, "{phase:?}, {what}: no row lit under the box");
        }
    }

    // The hits that land after coming back are the keys' at once.
    let mut gui = stage();
    type_search(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    gui.act(Act::Nav(FILES_NAV));
    gui.act(Act::Nav(SEARCH_NAV));
    land(&mut gui, "moon", hits([2, 0, 3, 0, 0]));
    for _ in 0..2 {
        key(&mut gui, KeyCode::Down);
    }
    assert_eq!((gui.app.query.as_str(), gui.app.search.state.selected()), ("moon", Some(1)));
}

/// With no session the box cannot open, and the session that comes opens it,
/// on a first start and on a switch that let the last server's search go
/// alike; not over another screen. It stayed shut, so `/` pressed while the
/// player was still reaching its server did nothing for good.
#[test]
fn a_session_that_comes_to_search_opens_its_box() {
    let _en = in_locale("en");
    let mut gui = stage();
    gui.app.connected = false;
    key(&mut gui, KeyCode::Char('/'));
    assert_eq!((gui.active, gui.app.editing_query), (SEARCH_NAV, false), "no session, no box");
    gui.app.connected = true;
    gui.reopen_room();
    assert!(gui.app.editing_query, "a first start");
    type_text(&mut gui, "ab");
    assert_eq!(gui.app.query, "ab");

    let mut gui = landed([2, 2, 3, 1, 1]);
    gui.app.connected = false;
    gui.app.shed_server_state();
    gui.app.connected = true;
    gui.reopen_room();
    assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (true, ""), "a switch");

    let mut gui = stage();
    gui.active = SEARCH_NAV;
    gui.act(Act::Screen(Screen::NowPlaying));
    gui.reopen_room();
    assert!(!gui.app.editing_query, "not under another screen");
}

/// `/` goes to Search by the nav's own door, so the room left is left whole:
/// its filter with its prompt, the note about it, the Settings sub-room, the
/// cursors. It jumped past all of it. With Search up it only opens the box,
/// and a note about this room stays.
#[test]
fn slash_leaves_the_room_as_its_nav_row_does() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    gui.act(Act::Nav(FILES_NAV));
    gui.app.files.set(vec![Entry::Dir { label: "Ambient".into(), path: "music/Ambient".into() }]);
    key(&mut gui, KeyCode::Char('f'));
    type_text(&mut gui, "am");
    key(&mut gui, KeyCode::Enter);
    assert!(gui.files_view.held);
    gui.note = Some(("about Files".into(), false));
    key(&mut gui, KeyCode::Char('/'));
    assert_eq!((gui.active, gui.app.tab, gui.app.editing_query), (SEARCH_NAV, Tab::Search, true), "the box, over results that stand");
    assert_eq!((gui.app.files.filter.as_str(), gui.app.filtering, gui.files_view.held), ("", false, false));
    assert_eq!(gui.note, None);

    let mut gui = stage();
    gui.act(Act::Nav(SETTINGS_NAV));
    gui.settings_room = Some(SettingsRoom::Servers);
    key(&mut gui, KeyCode::Char('/'));
    assert_eq!((gui.active, gui.settings_room, gui.app.editing_query), (SEARCH_NAV, None, true));

    key(&mut gui, KeyCode::Esc);
    gui.note = Some(("about Search".into(), false));
    key(&mut gui, KeyCode::Char('/'));
    assert!(gui.app.editing_query && gui.note.is_some(), "already there: the box alone");
}

/// Opening the box puts the rows' hand down, by the `/` key and by the card
/// alike, and Esc does not bring it back: the box swallows the arrows, so a
/// row left lit under it was one no key worked.
#[test]
fn opening_the_box_stows_the_rows_cursor() {
    let _en = in_locale("en");
    for by_key in [true, false] {
        let mut gui = landed([2, 2, 3, 1, 1]);
        assert!(gui.search_view.held);
        if by_key {
            key(&mut gui, KeyCode::Char('/'));
        } else {
            gui.act(Act::EditQuery);
        }
        assert!(gui.app.editing_query && !gui.search_view.held);
        key(&mut gui, KeyCode::Esc);
        assert!(!gui.app.editing_query && !gui.search_view.held);
    }
}

/// The card's tooltip says what a press on it does, so it stands while the
/// box is shut and goes while it takes the keys, where a press does nothing
/// and the tooltip lay over the list under the words being typed.
#[test]
fn the_cards_tooltip_keeps_away_while_the_box_takes_the_keys() {
    let _en = in_locale("en");
    let tipped = |gui: &mut Gui| {
        buffer(gui);
        gui.ui.tips.iter().any(|(_, words)| words.starts_with("Edit the search"))
    };
    let mut gui = landed([2, 2, 3, 1, 1]);
    assert!(tipped(&mut gui));
    key(&mut gui, KeyCode::Char('/'));
    assert!(!tipped(&mut gui));
    key(&mut gui, KeyCode::Esc);
    assert!(tipped(&mut gui));
}

// ── The tips line ───────────────────────────────────────────────────────────

/// The tips line is the field's while a field takes the keys: Search's box
/// and every room's filter, with the queue panel holding the focus, and under
/// a pick's banner. It named the queue's keys, `C` clear among them, over a
/// box that took `C` as a letter, and Esc for the pick over an Esc that ended
/// the typing.
#[test]
fn the_tips_line_answers_for_the_field_that_takes_the_keys() {
    let _en = in_locale("en");
    let tips = |gui: &mut Gui| line(&buffer(gui), 29).trim().to_string();
    let hints = |gui: &mut Gui| {
        gui.config.gui.key_hints = true;
        gui.ui.key_hints = true;
    };
    for queue in [false, true] {
        for pick in std::iter::once(None).chain(PICKS.iter().map(Some)) {
            let what = format!("the queue's focus {queue}, {} pick", pick.map_or("no", |pick| pick.name));
            let mut gui = stage();
            hints(&mut gui);
            if let Some(pick) = pick {
                pick.armed(&mut gui);
            }
            gui.act(Act::Nav(SEARCH_NAV));
            assert!(gui.app.editing_query);
            if queue {
                gui.app.focus = Focus::Queue;
            }
            assert_eq!(tips(&mut gui), "type · Enter search · Esc cancel", "{what}: the box's");
            for room in FILTERED {
                gui.act(Act::Nav(room));
                key(&mut gui, KeyCode::Char('f'));
                if queue {
                    gui.app.focus = Focus::Queue;
                }
                assert_eq!(tips(&mut gui), t!("gui.tips.filter"), "{what}: {}'s filter", NAV[room].label());
                key(&mut gui, KeyCode::Esc);
                gui.app.focus = Focus::Browser;
            }
        }
    }
    // Shut, the panel's own keys are named again.
    let mut gui = stage();
    hints(&mut gui);
    gui.act(Act::Nav(SEARCH_NAV));
    key(&mut gui, KeyCode::Esc);
    gui.app.focus = Focus::Queue;
    assert_eq!(tips(&mut gui), t!("gui.tips.queue_stowed"));
}

/// Esc in the box throws away what was typed, so every language's tips call
/// it what they do in another field where it does, a library's name. "Esc
/// done" read as a way to keep it.
#[test]
fn the_boxs_esc_is_a_cancel_in_every_language() {
    for locale in LOCALES {
        let last = |line: &str| line.rsplit(" · ").next().expect("a last part").to_string();
        let (edit, name) = (t!("gui.tips.search_edit", locale = locale), t!("admin.hint_name", locale = locale));
        assert!(last(&edit).starts_with("Esc "), "{locale}: {edit}");
        assert_eq!(last(&edit), last(&name), "{locale}");
    }
}

// ── The rows' cursor ────────────────────────────────────────────────────────

/// The class the cursor is on, at the menu.
fn on_class(gui: &Gui) -> Option<SearchClass> {
    match gui.app.search.selected()? {
        Entry::Search { node: SearchNode::Class(class), .. } => Some(*class),
        other => panic!("not the menu: {other:?}"),
    }
}

/// The lit row of the list as drawn, by its place among the rows shown; none
/// where none is lit. Two lit is a fault of its own.
fn lit_row(gui: &mut Gui) -> Option<usize> {
    let buffer = buffer(gui);
    let room = gui.room_rect();
    let lit: Vec<u16> = (room.y + 6..room.bottom()).filter(|y| buffer[(room.x, *y)].bg == th().accent).collect();
    assert!(lit.len() < 2, "rows {lit:?} are lit");
    lit.first().map(|y| usize::from(y - room.y - 6))
}

/// Whichever classes are switched off, the menu's cursor is on one that
/// shows: where it stands as they go, at each step of ↑ and ↓, and under
/// Enter, which opens the class lit. With none shown there is no cursor and
/// Enter does nothing. The keys walked the pane, hidden rows and all, so the
/// light went out and Enter opened a class that was not on screen.
#[test]
fn no_class_switched_off_is_under_the_cursor_nor_opened_whichever_is_off() {
    let _en = in_locale("en");
    for on in 0..32u8 {
        let on = |i: usize| on & (1 << i) != 0;
        let shown: Vec<SearchClass> = (0..5).filter(|i| on(*i)).map(|i| SEARCH_CLASSES[i]).collect();
        let what = format!("{shown:?} shown");
        // The chips pressed one at a time under the held cursor, and set
        // before the search is asked: Enter, Enter opens what is lit.
        for before in [false, true] {
            let mut gui = if before { stage() } else { landed([2, 2, 3, 1, 1]) };
            for i in (0..5).filter(|i| !on(*i)) {
                gui.act(Act::Chip(i));
            }
            if before {
                type_search(&mut gui, "moon");
                key(&mut gui, KeyCode::Enter);
                land(&mut gui, "moon", hits([2, 2, 3, 1, 1]));
                let mut first = landed([2, 2, 3, 1, 1]);
                first.classes_on = gui.classes_on;
                key(&mut first, KeyCode::Enter);
                let opened = shown.first().map_or(SearchNode::Root, |class| SearchNode::Class(*class));
                assert_eq!(first.app.search_node(), &opened, "{what}: Enter, Enter");
            } else {
                assert!(on_class(&gui).is_none_or(|class| shown.contains(&class)), "{what}: on {:?}", on_class(&gui));
                assert_eq!(on_class(&gui).is_none(), shown.is_empty(), "{what}");
            }
            for _ in 0..6 {
                key(&mut gui, KeyCode::Up);
            }
            assert_eq!(on_class(&gui), shown.first().copied(), "{what}: the top");
            let mut walked: Vec<SearchClass> = on_class(&gui).into_iter().collect();
            for place in 0..shown.len() {
                assert_eq!(lit_row(&mut gui), Some(place), "{what}: the row under the cursor is lit");
                key(&mut gui, KeyCode::Down);
                walked.extend(on_class(&gui));
            }
            walked.dedup();
            assert_eq!(walked, shown, "{what}: \u{2193} steps over what is hidden, and stops at the last");
            key(&mut gui, KeyCode::Enter);
            let opened = shown.last().map_or(SearchNode::Root, |class| SearchNode::Class(*class));
            assert_eq!(gui.app.search_node(), &opened, "{what}: Enter opens the one lit");
            key(&mut gui, KeyCode::Char('h'));
            assert_eq!(on_class(&gui), shown.last().copied(), "{what}: and h comes back to it");
        }
    }
}

/// A class switched off under the cursor hands it to the next that shows,
/// else to the one before; one switched off elsewhere leaves it be. With
/// every class off there is none, and the first that comes back takes it.
/// Switched off from inside it, its row is gone when `h` comes back.
#[test]
fn a_class_switched_off_hands_the_cursor_to_the_next_shown_else_the_one_before() {
    use SearchClass::{Albums, Artists, Files, Lyrics, Titles};
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    for _ in 0..2 {
        key(&mut gui, KeyCode::Down);
    }
    assert_eq!(on_class(&gui), Some(Titles));
    for (chip, then) in [(0, Some(Titles)), (2, Some(Files)), (3, Some(Lyrics)), (4, Some(Albums)), (1, None), (3, Some(Files)), (0, Some(Files))] {
        gui.act(Act::Chip(chip));
        assert_eq!(on_class(&gui), then, "chip {chip} of {:?}", gui.classes_on);
    }
    assert_eq!(lit_row(&mut gui), Some(1), "and still lit: Artists, then Files");

    let mut gui = landed([2, 2, 3, 1, 1]);
    key(&mut gui, KeyCode::Enter);
    assert_eq!(gui.app.search_node(), &SearchNode::Class(Artists));
    gui.act(Act::Chip(0));
    assert_eq!(gui.app.search.state.selected(), Some(1), "inside a class a chip hides nothing");
    key(&mut gui, KeyCode::Char('h'));
    assert_eq!(on_class(&gui), Some(Albums));
}

/// PageUp and PageDown walk Search's rows ten at a time as they walk Files':
/// the first only picks the cursor up, the ends hold, and at the menu they
/// stop at the last class shown. They did nothing.
#[test]
fn the_page_keys_walk_searchs_rows() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 30, 1, 1]);
    gui.act(Act::PaneRow(List::Search, 2, RowVerb::Open));
    assert!(!gui.search_view.held);
    let at = |gui: &Gui| gui.app.search.state.selected();
    for (code, then) in [
        (KeyCode::PageDown, 1), (KeyCode::PageDown, 11), (KeyCode::PageDown, 21), (KeyCode::PageDown, 30), (KeyCode::PageDown, 30),
        (KeyCode::PageUp, 20), (KeyCode::PageUp, 10), (KeyCode::PageUp, 0), (KeyCode::PageUp, 0),
    ] {
        key(&mut gui, code);
        assert_eq!(at(&gui), Some(then), "{code:?}");
        assert!(lit_row(&mut gui).is_some(), "{code:?}: in view");
    }

    let mut gui = landed([2, 2, 3, 1, 1]);
    gui.act(Act::Chip(4));
    gui.act(Act::Chip(0));
    key(&mut gui, KeyCode::PageDown);
    assert_eq!(on_class(&gui), Some(SearchClass::Files));
    key(&mut gui, KeyCode::PageUp);
    assert_eq!(on_class(&gui), Some(SearchClass::Albums));
}

/// Enter into a list and `h` back out bring the cursor into view, so no key
/// acts on a row nobody sees (Q-S2-2, Q-S4-1). The list entered kept the
/// scroll of the one left, and the one come back to the scroll of the one
/// entered. Stowed, `h` still brings the place back in view, unlit.
#[test]
fn enter_and_back_bring_the_cursor_into_view() {
    let _en = in_locale("en");
    let mut gui = landed([30, 2, 3, 1, 1]);
    key(&mut gui, KeyCode::Enter);
    for _ in 0..24 {
        key(&mut gui, KeyCode::Down);
        buffer(&mut gui);
    }
    assert_eq!(gui.app.search.state.selected(), Some(25));
    assert!(gui.search_view.scroll > 2);
    key(&mut gui, KeyCode::Enter);
    let SearchNode::Library(node) = gui.app.search_node().clone() else { panic!("into the artist") };
    // Frames drawn while the albums are on their way spend nothing.
    assert_eq!(lit_row(&mut gui), None);
    let albums = (0..40).map(|i| serde_json::from_value(json!({ "name": format!("Album {i:02}"), "album_art_file": null })).unwrap()).collect();
    let generation = gui.app.session_gen();
    gui.app.apply_event(Event::Library { generation, dest: Tab::Search, node, data: LibraryData::Albums(albums) });
    assert_eq!(gui.app.search.entries.len(), 41);
    assert_eq!((gui.app.search.state.selected(), lit_row(&mut gui)), (Some(1), Some(0)), "the first album, at the top");

    gui.act(Act::ScrollTo(List::Search, 0));
    buffer(&mut gui);
    key(&mut gui, KeyCode::Char('h'));
    assert_eq!(gui.app.search.state.selected(), Some(25), "back on the artist");
    assert!(lit_row(&mut gui).is_some(), "in view");

    // By the pointer, the keys' hand down: the row comes back in view.
    gui.act(Act::PaneRow(List::Search, 25, RowVerb::Open));
    gui.act(Act::ScrollTo(List::Search, 0));
    buffer(&mut gui);
    key(&mut gui, KeyCode::Char('h'));
    buffer(&mut gui);
    let height = usize::from(gui.room_rect().height) - 8;
    assert!((gui.search_view.scroll..gui.search_view.scroll + height).contains(&25), "{}", gui.search_view.scroll);
    assert!(!gui.search_view.held);
}

// ── The chips ───────────────────────────────────────────────────────────────

/// The chips as drawn: each one's columns on the chips' row, by the presses
/// registered there.
fn chip_spans(gui: &Gui) -> Vec<std::ops::RangeInclusive<u16>> {
    let room = gui.room_rect();
    (0..SEARCH_CLASSES.len())
        .map(|i| {
            let xs: Vec<u16> = (room.x..room.right())
                .filter(|x| gui.ui.hit(Position { x: *x, y: room.y + 3 }) == Some(Act::Chip(i)))
                .collect();
            let (first, last) = (*xs.first().expect("a chip"), *xs.last().expect("a chip"));
            assert_eq!(xs.len(), usize::from(last - first) + 1, "chip {i} is one run of cells");
            first..=last
        })
        .collect()
}

/// A chip as its cells have it: its state's colour as ink, or as the slab
/// the hand lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    On,
    Off,
    Lit,
    HeldOn,
    HeldOff,
}

fn looks(gui: &mut Gui) -> Vec<Look> {
    let buffer = buffer(gui);
    let y = gui.room_rect().y + 3;
    let theme = th();
    chip_spans(gui)
        .into_iter()
        .map(|span| {
            let look = |x: u16| {
                let cell = &buffer[(x, y)];
                let bold = cell.modifier.contains(Modifier::BOLD);
                match (cell.fg, cell.bg) {
                    (fg, bg) if fg == theme.on_accent && bg == theme.ok && bold => Look::HeldOn,
                    (fg, bg) if fg == theme.on_accent && bg == theme.dim && bold => Look::HeldOff,
                    (fg, _) if fg == theme.ok && bold => Look::On,
                    (fg, _) if fg == theme.bright && bold => Look::Lit,
                    (fg, _) if fg == theme.dim && !bold => Look::Off,
                    other => panic!("a chip in {other:?}, bold {bold}"),
                }
            };
            let first = look(*span.start());
            assert!(span.clone().all(|x| look(x) == first), "one look the chip through");
            first
        })
        .collect()
}

/// The chips' hand follows the list cursor's law. Nothing is ringed at
/// arrival; the first ←, → or `t` only brings the hand up where it was; then
/// ← and → move it, stopping at the ends, and `t` flips the class under it;
/// Esc stows it, with the rows' cursor where both are up, and an Esc with
/// neither does nothing. One chip was lit from the start, and the first `t`
/// switched a class off that nobody had picked.
#[test]
fn the_chips_hand_comes_up_moves_flips_and_stows() {
    use Look::{HeldOff, HeldOn, Off, On};
    let _en = in_locale("en");
    for first in [KeyCode::Left, KeyCode::Right, KeyCode::Char('t')] {
        let mut gui = landed([2, 2, 3, 1, 1]);
        key(&mut gui, KeyCode::Esc);
        assert_eq!(looks(&mut gui), [On; 5], "{first:?}: nothing ringed at arrival");
        key(&mut gui, first);
        assert_eq!(looks(&mut gui), [HeldOn, On, On, On, On], "{first:?}: the hand up, and that alone");
        assert_eq!(gui.classes_on, [true; 5], "{first:?}");
        for (code, then) in [
            (KeyCode::Left, [HeldOn, On, On, On, On]),
            (KeyCode::Right, [On, HeldOn, On, On, On]),
            (KeyCode::Char('t'), [On, HeldOff, On, On, On]),
            (KeyCode::Right, [On, Off, HeldOn, On, On]),
            (KeyCode::Left, [On, HeldOff, On, On, On]),
            (KeyCode::Char('t'), [On, HeldOn, On, On, On]),
            (KeyCode::Char('t'), [On, HeldOff, On, On, On]),
            (KeyCode::Right, [On, Off, HeldOn, On, On]),
            (KeyCode::Right, [On, Off, On, HeldOn, On]),
            (KeyCode::Right, [On, Off, On, On, HeldOn]),
            (KeyCode::Right, [On, Off, On, On, HeldOn]),
        ] {
            key(&mut gui, code);
            assert_eq!(looks(&mut gui), then, "{first:?}, then {code:?}");
        }
        // Both hands up at once, their keys different ones; Esc stows both.
        key(&mut gui, KeyCode::Down);
        assert!(gui.search_view.held && lit_row(&mut gui).is_some());
        assert_eq!(looks(&mut gui)[4], HeldOn, "\u{2193} leaves the chips' hand up");
        key(&mut gui, KeyCode::Esc);
        assert_eq!((looks(&mut gui)[4], lit_row(&mut gui)), (On, None), "{first:?}: Esc");
        // And comes back up where it was.
        key(&mut gui, KeyCode::Left);
        assert_eq!(looks(&mut gui)[4], HeldOn);
        key(&mut gui, KeyCode::Esc);
        let (chip, classes) = (gui.chip, gui.classes_on);
        key(&mut gui, KeyCode::Esc);
        assert_eq!((gui.active, gui.chip, gui.classes_on), (SEARCH_NAV, chip, classes), "a bare Esc does nothing");
    }
}

/// What puts the chips' hand down besides Esc: a press on any chip, which
/// flips that one and leaves the hand's place there; the box opening, by
/// whichever way; and leaving the room.
#[test]
fn a_press_on_a_chip_the_box_and_leaving_the_room_stow_the_chips_hand() {
    use Look::{HeldOff, Off, On};
    let _en = in_locale("en");
    for pressed in 0..5 {
        let mut gui = landed([2, 2, 3, 1, 1]);
        key(&mut gui, KeyCode::Right);
        buffer(&mut gui);
        let span = chip_spans(&gui).swap_remove(pressed);
        let act = gui.ui.hit(Position { x: *span.end(), y: gui.room_rect().y + 3 }).expect("a chip");
        gui.act(act);
        let mut then = [On; 5];
        then[pressed] = Off;
        assert_eq!(looks(&mut gui), then, "a press on {pressed} flips it, and stows the hand");
        key(&mut gui, KeyCode::Right);
        then[pressed] = HeldOff;
        assert_eq!(looks(&mut gui), then, "which comes up where the press was");
    }
    let ways: [(&str, Step); 4] = [
        ("the / key", |gui| key(gui, KeyCode::Char('/'))),
        ("the card", |gui| {
            gui.act(Act::EditQuery);
        }),
        ("the nav's row", |gui| {
            gui.act(Act::Nav(FILES_NAV));
            gui.act(Act::Nav(SEARCH_NAV));
        }),
        ("a pick's way home", |gui| {
            gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
            gui.act(Act::CaptureCancel);
            gui.act(Act::Nav(SEARCH_NAV));
        }),
    ];
    for (what, way) in ways {
        let mut gui = landed([2, 2, 3, 1, 1]);
        key(&mut gui, KeyCode::Right);
        way(&mut gui);
        assert_eq!(looks(&mut gui), [On; 5], "{what}");
    }
}

/// Under the pointer a chip that is on keeps its colour, so the press that
/// switches it off shows on the chip itself; one that is off brightens; and
/// the hand's slab stays what it is.
#[test]
fn a_chip_under_the_pointer_still_says_whether_it_is_on() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    key(&mut gui, KeyCode::Esc);
    buffer(&mut gui);
    let spans = chip_spans(&gui);
    let y = gui.room_rect().y + 3;
    gui.ui.pointer = Some(Position { x: *spans[1].start(), y });
    assert_eq!(looks(&mut gui)[1], Look::On);
    gui.act(Act::Chip(1));
    assert_eq!(looks(&mut gui)[1], Look::Lit);
    key(&mut gui, KeyCode::Char('t'));
    assert_eq!(looks(&mut gui)[1], Look::HeldOff);
    key(&mut gui, KeyCode::Char('t'));
    assert_eq!(looks(&mut gui)[1], Look::HeldOn);
}

/// In every language the chips stand whole on one line inside the room at
/// the floor's width, apart, and a press on either end of one is its own. A
/// chip took as many cells as it has characters, half what Japanese and
/// Chinese draw: each word was written over by the next, and its second half
/// pressed the neighbour.
#[test]
fn the_chips_stand_apart_whole_and_each_takes_its_own_press_in_every_language() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    let mut gui = landed([2, 2, 3, 1, 1]);
    key(&mut gui, KeyCode::Esc);
    for open in [true, false] {
        gui.queue_open = open;
        let buffer = buffer(&mut gui);
        let (room, spans) = (gui.room_rect(), chip_spans(&gui));
        let y = room.y + 3;
        let mut gaps = Vec::new();
        for (i, span) in spans.iter().enumerate() {
            let words = class_label(SEARCH_CLASSES[i]);
            let cells = crate::kit::width(&words);
            assert_eq!(usize::from(span.end() - span.start()) + 1, cells, "{locale}: {words}");
            // A wide glyph's second cell draws nothing.
            let mut x = *span.start();
            let mut drawn = String::new();
            while x <= *span.end() {
                let symbol = buffer[(x, y)].symbol();
                drawn.push_str(symbol);
                x += crate::kit::width(symbol).max(1) as u16;
            }
            assert_eq!(drawn, words, "{locale}: whole");
            if let Some(next) = spans.get(i + 1) {
                assert!(next.start() > span.end(), "{locale}: {words} and the next");
                gaps.push(next.start() - span.end() - 1);
            }
        }
        assert!(*spans[4].end() < room.right(), "{locale}: inside the room");
        assert!(gaps.iter().all(|gap| *gap == gaps[0] && (1..=2).contains(gap)), "{locale}: {gaps:?}");
        assert!(!open || locale == "ja" || gaps[0] == 2, "{locale}: two cells wherever they fit");
        assert!(open || gaps[0] == 2, "{locale}: the queue folded");
    }
}
