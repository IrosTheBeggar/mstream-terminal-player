//! The Search room's shell, headless: who holds the keys while a search is
//! typed, what ends the typing, what each way out of the room leaves behind,
//! and the two hands the room has, the rows' and the chips'. Then what it
//! says, as its cells draw it: the place line, the counts, the words of a
//! list with no row and those of each row.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Position;
use ratatui::style::Modifier;
use rust_i18n::t;
use serde_json::{Value, json};

use super::class_label;
use crate::api::types::{Genre, GenreList, PlaylistSummary};
use crate::gui::discover::taste_bar::BarRoom;
use crate::gui::{
    ALBUMS_NAV, ARTISTS_NAV, Act, DISCOVER_NAV, DJ_NAV, FILES_NAV, GENRES_NAV, Gui, LAST_PLAYED_NAV, List, MOST_PLAYED_NAV,
    NAV, PEER_RECS_NAV, PLAYLISTS_NAV, RATED_NAV, RECENT_NAV, RowVerb, SEARCH_NAV, SETTINGS_NAV, SONIC_NAV, Screen,
    SettingsRoom, actions, discover, dj, handle_key, peer_recs, render, ytdl,
};
use crate::kit::theme::{Tier, palette, th};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Effect, Entry, Focus, SEARCH_CLASSES, SearchClass, SearchNode, SearchPhase, SeedList, SonicSide, Tab};
use crate::tui::worker::{ApiCmd, Event, LibraryData, LibraryNode};

/// A server nobody answers for: nothing a test does reaches out.
const HOST: &str = "http://host.invalid:3000";

pub(super) const LOCALES: [&str; 10] = ["en", "de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];

/// The rooms that have a filter of their own.
const FILTERED: [usize; 9] = [
    FILES_NAV, ALBUMS_NAV, ARTISTS_NAV, GENRES_NAV, RECENT_NAV, RATED_NAV, PLAYLISTS_NAV, LAST_PLAYED_NAV, MOST_PLAYED_NAV,
];

/// A connected session on a server that offers every room.
pub(crate) fn stage() -> Gui {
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

pub(crate) fn key(gui: &mut Gui, code: KeyCode) {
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
pub(crate) fn hits(counts: [usize; 5]) -> Value {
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
pub(crate) fn land(gui: &mut Gui, words: &str, hits: Value) {
    let results = Box::new(serde_json::from_value(hits).expect("the server's shape"));
    let generation = gui.app.session_gen();
    let effects = gui.app.apply_event(Event::SearchResults { query: words.into(), results, generation });
    gui.pend(effects);
}

/// `/`, and `words` in place of what the box held.
pub(crate) fn type_search(gui: &mut Gui, words: &str) {
    key(gui, KeyCode::Char('/'));
    assert!(gui.app.editing_query && gui.active == SEARCH_NAV, "the box is open");
    while !gui.app.query.is_empty() {
        key(gui, KeyCode::Backspace);
    }
    type_text(gui, words);
}

/// "moon" searched, its hits landed: the class menu, its cursor held as the
/// Enter that asked leaves it.
pub(crate) fn landed(counts: [usize; 5]) -> Gui {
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
            gui.act(Act::DjChoose(1));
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
        if let Some(home) = pick.home {
            assert_eq!((gui.screen, gui.active), (Screen::Library, home), "{what}: home");
        }
    }
    // With no pick there is nothing to let go.
    let mut gui = stage();
    gui.act(Act::CaptureCancel);
    assert_eq!(gui.app.capture, None);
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

/// "Let me choose" pressed over a filter being typed leaves the room where it
/// is, the App on its pane and its prompt open. What ends that prompt with
/// the pick empties that room's filter, as Esc in it always does: the `[X]`,
/// the first Esc, and the MP3 tab as it opens. The App was put on Files, whose
/// filter was emptied in its stead, and the room stayed narrowed with no
/// prompt to say so.
#[test]
fn a_pick_armed_over_a_rooms_filter_goes_with_that_filter() {
    let _en = in_locale("en");
    let ways: [(&str, Step, Screen, bool); 3] = [
        ("the [X]", |gui| {
            gui.act(Act::CaptureCancel);
        }, Screen::Library, false),
        ("Esc", |gui| key(gui, KeyCode::Esc), Screen::Library, true),
        ("the MP3 tab", |gui| {
            gui.act(Act::Screen(Screen::Device));
        }, Screen::Device, false),
    ];
    for room in FILTERED {
        for (way, go, screen, stands) in ways {
            let what = format!("{way}, {}", NAV[room].label());
            let mut gui = stage();
            gui.act(Act::Nav(room));
            key(&mut gui, KeyCode::Char('f'));
            type_text(&mut gui, "au");
            let tab = gui.browse_tab();
            gui.act(Act::DjPick);
            assert_eq!((gui.active, gui.app.tab, gui.app.filtering), (room, tab, true), "{what}: the prompt still the room's");
            assert_eq!(gui.app.pane_for(tab).filter, "au", "{what}");
            go(&mut gui);
            assert_eq!(gui.app.pane_for(tab).filter, "", "{what}: its filter is gone with the prompt");
            no_prompt(&gui, &what);
            assert_eq!((gui.screen, gui.active, gui.app.capture.is_some()), (screen, room, stands), "{what}");
        }
    }
}

/// Three rows land in the room that is up, each of its kind, "au" in the name
/// of the first alone.
fn three_rows(gui: &mut Gui) {
    let names = ["Aurora", "Cassini", "Kodama"];
    if gui.active == FILES_NAV {
        gui.app.files.set(names.map(|name| Entry::Dir { label: name.into(), path: format!("music/{name}") }).into());
        return;
    }
    let node = gui.app.library_node().clone();
    let data = match &node {
        LibraryNode::Artists(_) => LibraryData::Artists(names.map(String::from).into()),
        LibraryNode::Albums(_) => albums_of(json!(names.map(|name| album_row(name, &["Vela"], None)))),
        LibraryNode::Genres(_) => {
            let genres = names.map(|name| Genre { name: name.into(), track_count: None }).into();
            LibraryData::Genres(GenreList { genres, ..Default::default() })
        }
        LibraryNode::Playlists => LibraryData::Playlists(names.map(|name| PlaylistSummary { name: name.into() }).into()),
        _ => songs_of(json!(names.map(|name| song_row(name, "Vela", None, None)))),
    };
    let generation = gui.app.session_gen();
    gui.app.apply_event(Event::Library { generation, dest: Tab::Library, node, data });
}

/// Auto DJ's first song is picked in the room that is up: by the empty queue's
/// button, at the question over the room, or at the question on Admin, with
/// the room under that tab. A filter kept there is said under the banner as
/// before, with its count, and Esc lets it go before the pick. The room read
/// Files' list for both: it said "3 items" and no filter over the one row
/// left, and the first Esc took the pick and left the filter.
#[test]
fn a_filter_kept_in_a_room_is_said_under_the_djs_pick_and_goes_before_it() {
    let _en = in_locale("en");
    let ways: [(&str, Step); 3] = [
        ("the queue's button", |gui| {
            gui.act(Act::DjPick);
        }),
        ("the question over the room", |gui| {
            gui.act(Act::DjChoose(1));
        }),
        ("the question on Admin", |gui| {
            gui.screen = Screen::Admin;
            gui.act(Act::DjChoose(1));
            gui.act(Act::Screen(Screen::Library));
        }),
    ];
    for room in FILTERED {
        for (way, arm) in ways {
            let what = format!("{way}, {}", NAV[room].label());
            let mut gui = stage();
            gui.act(Act::Nav(room));
            three_rows(&mut gui);
            key(&mut gui, KeyCode::Char('f'));
            type_text(&mut gui, "au");
            key(&mut gui, KeyCode::Enter);
            let kept = [row(&mut gui, 0), row(&mut gui, 1)];
            assert!(kept[0].contains("1 of 3") && kept[1].starts_with("/ au [X]"), "{what}: {kept:?}");
            arm(&mut gui);
            assert_eq!([row(&mut gui, 0), row(&mut gui, 1)], kept, "{what}: under the banner");
            let tab = gui.browse_tab();
            key(&mut gui, KeyCode::Esc);
            assert_eq!(
                (gui.app.pane_for(tab).filter.as_str(), gui.app.capture),
                ("", Some(Capture::DjSeed)),
                "{what}: the filter first"
            );
            key(&mut gui, KeyCode::Esc);
            assert_eq!((gui.active, gui.app.capture), (room, None), "{what}: then the pick");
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
            let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
            gui.app.apply_event(Event::SearchFailed { query: "moon".into(), seq, generation, why: "could not reach server".into() });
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

/// Back on the Library from another screen Search is arrived at as by its nav
/// row: its box is open where a search is the next thing to do, on the server
/// the session went to meanwhile, after a search that failed meanwhile, and
/// where none was asked. One out or landed keeps its shut box and its rows; a
/// box left open over another screen is as it was, what was typed in it too;
/// and another room, or no session, opens none. A server switched from the
/// Stats screen left an empty room with its box shut.
#[test]
fn search_is_arrived_at_from_another_screen_as_from_its_nav_row() {
    let _en = in_locale("en");
    let switched: Step = |gui| {
        gui.app.connected = false;
        gui.app.shed_server_state();
        gui.app.connected = true;
        gui.reopen_room();
    };
    let failed: Step = |gui| {
        let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
        gui.app.apply_event(Event::SearchFailed { query: "moon".into(), seq, generation, why: "could not reach server".into() });
    };
    let asked = || {
        let mut gui = stage();
        type_search(&mut gui, "moon");
        key(&mut gui, KeyCode::Enter);
        gui
    };
    // What stood as the room was left, what came meanwhile, and whether its
    // box is open after, on which words.
    type Left<'a> = (&'static str, &'a dyn Fn() -> Gui, Step, bool, &'static str);
    let left: [Left; 8] = [
        ("another server", &|| landed([2, 2, 3, 1, 1]), switched, true, ""),
        ("a search failed", &asked, failed, true, "moon"),
        ("never asked, its box shut", &|| {
            let mut gui = stage();
            gui.act(Act::Nav(SEARCH_NAV));
            key(&mut gui, KeyCode::Esc);
            gui
        }, |_| {}, true, ""),
        ("a search out", &asked, |_| {}, false, "moon"),
        ("one that landed", &asked, |gui| land(gui, "moon", hits([2, 2, 3, 1, 1])), false, "moon"),
        ("one that stood", &|| landed([2, 2, 3, 1, 1]), |_| {}, false, "moon"),
        ("the box open", &typing, |_| {}, true, "light"),
        ("the session lost", &stage, |gui| gui.app.connected = false, false, ""),
    ];
    for (what, stand, comes, opens, words) in left {
        for screen in [Screen::NowPlaying, Screen::Stats] {
            let mut gui = stand();
            gui.active = SEARCH_NAV;
            let held = gui.search_view.held;
            gui.act(Act::Screen(screen));
            comes(&mut gui);
            gui.act(Act::Screen(Screen::Library));
            assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (opens, words), "{what}");
            assert!(!gui.app.connected || gui.app.tab == Tab::Search, "{what}: its own pane");
            assert_eq!(gui.search_view.held, held && !opens, "{what}: the rows' cursor");
        }
    }

    let mut gui = stage();
    gui.act(Act::Nav(FILES_NAV));
    gui.act(Act::Screen(Screen::Stats));
    gui.act(Act::Screen(Screen::Library));
    assert!(!gui.app.editing_query, "another room's");
    // The Library's own tab, pressed over Search, is no arrival.
    let mut gui = stage();
    gui.act(Act::Nav(SEARCH_NAV));
    key(&mut gui, KeyCode::Esc);
    gui.act(Act::Screen(Screen::Library));
    assert!(!gui.app.editing_query, "Esc's shut box stays shut");
}

/// Enter on an empty box is an Esc, over a search still out too: it asks
/// nothing, the box says the words that are out again, and no row of theirs
/// is lit as they land. The cursor was picked up for hits it had not asked
/// for. The same words again are the search that is out, and pick it up.
#[test]
fn a_blank_enter_over_a_search_out_picks_up_no_cursor() {
    let _en = in_locale("en");
    for (typed, held) in [("", false), ("   ", false), (" moon ", true)] {
        let mut gui = stage();
        type_search(&mut gui, "moon");
        key(&mut gui, KeyCode::Enter);
        type_search(&mut gui, typed);
        gui.app.focus = Focus::Queue;
        key(&mut gui, KeyCode::Enter);
        assert_eq!((gui.app.search_phase(), searches(&gui)), (SearchPhase::Out, 1), "{typed:?}: asked once");
        assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (false, "moon"), "{typed:?}");
        assert_eq!((gui.search_view.held, gui.app.focus == Focus::Browser), (held, held), "{typed:?}: whose keys");
        land(&mut gui, "moon", hits([2, 2, 3, 1, 1]));
        assert_eq!(lit_row(&mut gui), held.then_some(0), "{typed:?}");
    }
}

/// With no session the room shows no row and no chip, so no key works one, at
/// the menu or inside a class, the cursor held or stowed: the list rooms'
/// keys rest then too, and the tips name none of them. The keys that leave
/// the room still do. ↓ and Enter opened a class, or replaced the queue,
/// behind "couldn't connect". The same server back, they work what they left.
#[test]
fn with_no_session_no_key_works_a_row_or_a_chip_nobody_sees() {
    let _en = in_locale("en");
    for (inside, held) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("inside a class {inside}, held {held}");
        let mut gui = landed([2, 2, 3, 1, 1]);
        if inside {
            open(&mut gui, 2);
            key(&mut gui, KeyCode::Down);
        }
        if !held {
            key(&mut gui, KeyCode::Esc);
        }
        gui.app.connected = false;
        gui.config.gui.key_hints = true;
        gui.ui.key_hints = true;
        gui.pending.clear();
        let stands = |gui: &Gui| {
            let hands = (gui.search_view.held, gui.search_view.reveal, gui.chip, gui.chip_held, gui.classes_on);
            (super::place(&gui.app), gui.app.search.state.selected(), hands, gui.app.queue.items.len())
        };
        let before = stands(&gui);
        let chars = ['h', 'a', 'N', 'P', 't', 'm', 'c'].map(KeyCode::Char);
        for code in [KeyCode::Down, KeyCode::Up, KeyCode::PageDown, KeyCode::PageUp, KeyCode::Enter, KeyCode::Left, KeyCode::Right, KeyCode::Backspace]
            .into_iter()
            .chain(chars)
        {
            key(&mut gui, code);
            assert_eq!(stands(&gui), before, "{what}: {code:?}");
            assert!(gui.pending.is_empty() && !gui.modal_open(), "{what}: {code:?} asks and opens nothing");
        }
        assert_eq!(line(&buffer(&mut gui), 29).trim(), t!("gui.tips.base"), "{what}: the tips");

        key(&mut gui, KeyCode::Char('/'));
        assert!(!gui.app.editing_query, "{what}: no box to open");
        key(&mut gui, KeyCode::Char('1'));
        assert_eq!(gui.active, FILES_NAV, "{what}");
        key(&mut gui, KeyCode::Char('7'));
        assert_eq!(gui.active, SEARCH_NAV, "{what}");
        assert!(handle_key(&mut gui, KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)), "{what}: q quits");

        gui.app.connected = true;
        gui.reopen_room();
        key(&mut gui, KeyCode::Down);
        assert_eq!((stands(&gui).0, gui.search_view.held), (before.0, true), "{what}: the same server back");
    }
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
/// the typing. Over a wall of albums, whose cards no arrow moves while its
/// filter is typed, it does not say that they do: `↑ ↓ still move` is the
/// lists' part of the line, in every language its last.
#[test]
fn the_tips_line_answers_for_the_field_that_takes_the_keys() {
    let _en = in_locale("en");
    for locale in LOCALES {
        let line = t!("gui.tips.filter", locale = locale);
        let (rest, last) = line.rsplit_once(" · ").expect("parts");
        assert!(last.starts_with("\u{2191} \u{2193} ") && !rest.contains('\u{2191}'), "{locale}: {line}");
    }
    let whole = t!("gui.tips.filter").to_string();
    let wall = "type to narrow · Enter keeps it · Esc clears".to_string();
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
                let words = if room == ALBUMS_NAV { wall.as_str() } else { &whole };
                assert_eq!(tips(&mut gui), words, "{what}: {}'s filter", NAV[room].label());
                key(&mut gui, KeyCode::Esc);
                gui.app.focus = Focus::Browser;
            }
        }
    }
    // An artist's wall, and the page of an album on it, whose songs the
    // arrows do walk.
    let mut gui = stage();
    hints(&mut gui);
    gui.act(Act::Nav(ARTISTS_NAV));
    let album =
        LibraryNode::Album { name: "Cassini".into(), artist: Some("Vela".into()), album_artist: Default::default(), year: None, compilation: false };
    for (node, words) in [(LibraryNode::Artist("Vela".into()), &wall), (album, &whole)] {
        let effects = gui.app.open_library_node(node, true);
        gui.pend(effects);
        key(&mut gui, KeyCode::Char('f'));
        assert_eq!(&tips(&mut gui), words, "{:?}", gui.app.library_node());
        key(&mut gui, KeyCode::Esc);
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
                    // Bold but on 16 colours, whatever terminal runs the tests.
                    (fg, bg) if fg == theme.on_accent && bg == theme.dim && bold == (theme.tier != Tier::Ansi) => Look::HeldOff,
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

/// The word on the hand's slab can be read on every palette. A terminal of
/// 16 colours may draw bold black as dark grey, which is the ground of the
/// slab of a chip that is off: there the word is black alone. Every other
/// slab keeps its bold, and its state's colour for a ground.
#[test]
fn the_word_under_the_chips_hand_is_legible_on_every_palette() {
    use ratatui::style::Color;
    for tier in [Tier::Truecolor, Tier::C256, Tier::Ansi] {
        let theme = palette(tier);
        for (on, ground) in [(true, theme.ok), (false, theme.dim)] {
            for hover in [false, true] {
                let style = super::chip_style(&theme, on, true, hover);
                assert_eq!((style.bg, style.fg), (Some(ground), Some(theme.on_accent)), "{tier:?}, on {on}");
                let bold = style.add_modifier.contains(Modifier::BOLD);
                assert_eq!(bold, ground != Color::DarkGray, "{tier:?}, on {on}");
            }
        }
    }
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

// ── The place line ──────────────────────────────────────────────────────────

/// Where the place line and the list's first row stand, from the room's top.
const PLACE: u16 = 4;
const FIRST: u16 = 6;

/// The words `buffer` has on row `y` from `xs` on: a wide glyph's second cell
/// skipped, the blanks after them trimmed.
fn words_in(buffer: &Buffer, xs: std::ops::Range<u16>, y: u16) -> String {
    let (mut x, mut words) = (xs.start, String::new());
    while x < xs.end {
        let symbol = buffer[(x, y)].symbol();
        words.push_str(symbol);
        x += crate::kit::width(symbol).max(1) as u16;
    }
    words.trim_end().to_string()
}

/// What the room says on its row `y`.
fn row(gui: &mut Gui, y: u16) -> String {
    let buffer = buffer(gui);
    let room = gui.room_rect();
    words_in(&buffer, room.x..room.right(), room.y + y)
}

/// `left` from the room's left and `right` ending a cell in from its right,
/// as the place line has them.
fn across(gui: &Gui, left: &str, right: &str) -> String {
    let room = usize::from(gui.room_rect().width) - 1;
    let gap = room - crate::kit::width(left) - crate::kit::width(right);
    format!("{left}{}{right}", " ".repeat(gap)).trim_end().to_string()
}

/// The ink of the first cell of the room's row `y`.
fn ink(gui: &mut Gui, y: u16) -> ratatui::style::Color {
    let buffer = buffer(gui);
    let room = gui.room_rect();
    buffer[(room.x, room.y + y)].fg
}

pub(crate) fn open(gui: &mut Gui, index: usize) {
    gui.act(Act::PaneRow(List::Search, index, RowVerb::Open));
}

/// The artist or the album being opened does not come.
pub(crate) fn fail_drill(gui: &mut Gui) {
    let SearchNode::Library(node) = gui.app.search_node().clone() else { panic!("nothing was opened") };
    let ask = Box::new(ApiCmd::Library { node, dest: Tab::Search, generation: gui.app.session_gen() });
    gui.app.apply_event(Event::Failed { ask, why: "server error 500".into() });
}

/// The artist or the album being opened answers with `data`.
pub(crate) fn land_drill(gui: &mut Gui, data: LibraryData) {
    let SearchNode::Library(node) = gui.app.search_node().clone() else { panic!("nothing was opened") };
    let generation = gui.app.session_gen();
    gui.app.apply_event(Event::Library { generation, dest: Tab::Search, node, data });
}

/// One row of an artist's albums, as the server sends it: `artists` the main
/// credits of every row the card stands for, its credit null where they
/// disagree.
pub(crate) fn album_row(name: &str, artists: &[&str], year: Option<i32>) -> Value {
    let credit = if let [only] = artists { Some(only) } else { None };
    json!({
        "name": name, "album_art_file": null, "year": year, "album_artist": credit, "artists": artists, "compilation": false,
        "year_min": year, "year_max": year, "track_count": 2, "duration": 400.0
    })
}

pub(crate) fn albums_of(rows: Value) -> LibraryData {
    LibraryData::Albums(serde_json::from_value(rows).expect("the server's shape"))
}

/// An artist's loose songs as the loader hands them on: no name, and his own
/// name on them, which no listing sends (`worker::load_library`).
fn loose_songs_of(artist: &str) -> crate::api::types::Album {
    let mut row: crate::api::types::Album = serde_json::from_value(json!({
        "name": null, "album_art_file": null, "year": null, "album_artist": null, "artists": [], "compilation": false
    }))
    .expect("the server's shape");
    row.artist = Some(artist.into());
    row
}

/// One song of an album, as the server sends it.
pub(crate) fn song_row(title: &str, artist: &str, disk: Option<u32>, track: Option<u32>) -> Value {
    json!({
        "filepath": format!("music/{artist}/{title}.mp3"),
        "metadata": { "artist": artist, "album": "Cassini", "title": title, "disk": disk, "track": track, "duration": 200.0 }
    })
}

pub(crate) fn songs_of(rows: Value) -> LibraryData {
    LibraryData::Tracks(serde_json::from_value(rows).expect("the server's shape"))
}

/// A way out of a drill, named for what an assertion says.
const WAYS_BACK: [(&str, Step); 2] = [
    ("the way back", |gui| {
        buffer(gui);
        let room = gui.room_rect();
        let act = gui.ui.hit(Position { x: room.x, y: room.y + PLACE });
        assert_eq!(act, Some(Act::SearchBack), "a press on the way back");
        gui.act(Act::SearchBack);
    }),
    ("h", |gui| key(gui, KeyCode::Char('h'))),
];

/// The line under the chips says where the drill stands at every step, and
/// how much is there: the search's count at the menu; inside a class the way
/// back to it, the class and its own count; inside an artist the class he was
/// found in; inside an album the class or the artist it was opened from, its
/// credit and its year. A step out by the way back or by `h` says the last
/// place again. It said "9 matches" at every one of them, and the way out was
/// the `..` row alone.
#[test]
fn the_place_line_says_where_the_drill_stands_at_every_step() {
    let _en = in_locale("en");
    for (way, back) in WAYS_BACK {
        let mut gui = landed([2, 2, 3, 1, 1]);
        let menu = "9 matches".to_string();
        assert_eq!(row(&mut gui, PLACE), menu);
        for (i, (class, count)) in
            [("Artists", "2 items"), ("Albums", "2 items"), ("Titles", "3 items"), ("Files", "1 item"), ("Lyrics", "1 item")]
                .into_iter()
                .enumerate()
        {
            open(&mut gui, i);
            let want = across(&gui, &format!("\u{25c2} 9 matches \u{25b8} {class}"), count);
            assert_eq!(row(&mut gui, PLACE), want);
            back(&mut gui);
            assert_eq!(row(&mut gui, PLACE), menu, "{way}: out of {class}");
        }

        // Into an artist, and one of his albums.
        open(&mut gui, 0);
        let class = row(&mut gui, PLACE);
        open(&mut gui, 1);
        assert_eq!(row(&mut gui, PLACE), "\u{25c2} Artists \u{25b8} Artist 00", "no count on the way");
        land_drill(&mut gui, albums_of(json!([
            album_row("Cassini", &["Artist 00"], Some(1994)), album_row("Split", &["Orbit"], Some(2001)), album_row("Sampler", &["Orbit", "Vela"], None),
        ])));
        let artist = across(&gui, "\u{25c2} Artists \u{25b8} Artist 00", "3 items");
        assert_eq!(row(&mut gui, PLACE), artist);
        // His own album says him once; another's says whose it is, as the
        // album page does, and one its rows disagree on names them.
        for (album, left) in [
            (1, "\u{25c2} Artist 00 \u{25b8} Cassini · 1994"),
            (2, "\u{25c2} Artist 00 \u{25b8} Split — Orbit · 2001"),
            (3, "\u{25c2} Artist 00 \u{25b8} Sampler — Orbit, Vela"),
        ] {
            open(&mut gui, album);
            assert_eq!(row(&mut gui, PLACE), left, "no count on the way");
            land_drill(&mut gui, songs_of(json!([song_row("One", "Orbit", None, Some(1)), song_row("Two", "Orbit", None, Some(2))])));
            let want = across(&gui, left, "2 items");
            assert_eq!(row(&mut gui, PLACE), want);
            back(&mut gui);
            assert_eq!(row(&mut gui, PLACE), artist, "{way}: out of an album, to the artist");
        }
        back(&mut gui);
        assert_eq!(row(&mut gui, PLACE), class, "{way}: to the class");
        back(&mut gui);
        assert_eq!(row(&mut gui, PLACE), menu, "{way}: to the menu");

        // An album hit, from its class.
        open(&mut gui, 1);
        open(&mut gui, 1);
        land_drill(&mut gui, songs_of(json!([song_row("One", "Vela", None, Some(1))])));
        let want = across(&gui, "\u{25c2} Albums \u{25b8} Album 00 — Vela · 2019", "1 item");
        assert_eq!(row(&mut gui, PLACE), want);
    }
}

/// An artist's loose songs, the server's album with no name, are the artist's
/// Singles here as on his wall, with no credit and no year.
#[test]
fn a_nameless_album_is_the_artists_singles_on_the_place_line() {
    let _en = in_locale("en");
    let mut gui = landed([2, 2, 3, 1, 1]);
    open(&mut gui, 0);
    open(&mut gui, 1);
    land_drill(&mut gui, LibraryData::Albums(vec![loose_songs_of("Artist 00")]));
    open(&mut gui, 1);
    assert_eq!(row(&mut gui, PLACE), "\u{25c2} Artist 00 \u{25b8} Singles");
}

/// No phase but a search that found something has a place: nothing is said
/// on the line before a search, while one is out, after one failed and over
/// one that found nothing. The last search's count stood there.
#[test]
fn the_place_line_is_blank_where_there_is_no_place() {
    let _en = in_locale("en");
    let mut gui = stage();
    gui.act(Act::Nav(SEARCH_NAV));
    assert_eq!(row(&mut gui, PLACE), "", "never asked");
    let mut gui = landed([2, 2, 3, 1, 1]);
    open(&mut gui, 2);
    type_search(&mut gui, "light");
    let want = across(&gui, "\u{25c2} 9 matches \u{25b8} Titles", "3 items");
    assert_eq!(row(&mut gui, PLACE), want, "the rows under the next words are still the last search's");
    key(&mut gui, KeyCode::Enter);
    assert_eq!(row(&mut gui, PLACE), "", "out");
    let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
    gui.app.apply_event(Event::SearchFailed { query: "light".into(), seq, generation, why: "could not reach server".into() });
    assert_eq!(gui.app.search_phase(), SearchPhase::Failed);
    assert_eq!(row(&mut gui, PLACE), "", "failed");
    land(&mut gui, "light", hits([0; 5]));
    assert_eq!(gui.app.search_phase(), SearchPhase::Landed);
    assert_eq!(row(&mut gui, PLACE), "", "nothing found");
}

/// The way back is one button, the chevron and its word, dim, and bright
/// under the pointer; nothing else on the line is pressed. It stands while
/// what was opened is on its way and after that failed, and goes back from
/// both: an artist that did not load had no way out but a key. A press on it
/// ends what is typed in the box, the words of the rows coming back, brings
/// the place it came through into view, and leaves the queue panel's focus
/// for the list.
#[test]
fn the_way_back_is_one_button_that_always_stands() {
    let _en = in_locale("en");
    let mut gui = landed([30, 2, 3, 1, 1]);
    open(&mut gui, 0);
    gui.act(Act::ScrollTo(List::Search, 20));
    open(&mut gui, 28);
    buffer(&mut gui);
    let room = gui.room_rect();
    assert_eq!((room.width, room.height), (47, 23));
    let at = |x: u16| Position { x: room.x + x, y: room.y + PLACE };
    let button = "\u{25c2} Artists".chars().count() as u16;
    for fails in [false, true] {
        if fails {
            fail_drill(&mut gui);
        }
        gui.ui.pointer = None;
        let there = buffer(&mut gui);
        for x in 0..room.width {
            let here = if x < button { Some(Act::SearchBack) } else { None };
            assert_eq!(gui.ui.hit(at(x)), here, "cell {x}, the drill failed: {fails}");
        }
        assert_eq!(there[(at(0).x, at(0).y)].fg, th().dim);
        gui.ui.pointer = Some(at(button - 1));
        let lit = buffer(&mut gui);
        assert!((0..button).filter(|x| *x != 1).all(|x| lit[(at(x).x, at(x).y)].fg == th().bright), "lit as one");
        assert_ne!(lit[(at(button + 3).x, at(0).y)].fg, th().bright);
    }
    type_search(&mut gui, "light");
    gui.app.focus = Focus::Queue;
    gui.act(Act::SearchBack);
    assert_eq!((gui.app.editing_query, gui.app.query.as_str()), (false, "moon"), "the edit ended");
    assert_eq!(gui.app.search_node(), &SearchNode::Class(SearchClass::Artists));
    assert_eq!((gui.app.focus, gui.app.search.state.selected()), (Focus::Browser, Some(28)));
    buffer(&mut gui);
    let height = usize::from(room.height) - 8;
    assert!((gui.search_view.scroll..gui.search_view.scroll + height).contains(&28), "in view: {}", gui.search_view.scroll);
    // At the menu there is nowhere to go.
    gui.act(Act::SearchBack);
    gui.act(Act::SearchBack);
    assert_eq!(gui.app.search_node(), &SearchNode::Root);
    assert_eq!(row(&mut gui, PLACE), "37+ matches");
    assert_eq!(gui.ui.hit(at(0)), None);
}

/// A place and what its line has to say, whole.
pub(super) struct Place {
    pub(super) what: &'static str,
    pub(super) back: String,
    pub(super) name: String,
    pub(super) credit: Option<&'static str>,
    pub(super) year: Option<&'static str>,
    pub(super) count: Option<String>,
    /// The way back says the credit.
    pub(super) named: bool,
}

impl Place {
    /// What stands in `room` cells, worked out apart from the code that draws
    /// it: the line's left, whether its end is cut, and whether the count
    /// stands. The count goes first, then the year, then the way back's word
    /// and the small pointer with it; then the credit is cut, to 12 cells at
    /// the least, and goes, giving back what fits without it; then the name is
    /// cut. A credit the way back says is said once its word has gone.
    fn stands(&self, room: usize) -> (String, bool, bool) {
        let width = crate::kit::width;
        let short = "\u{25c2}  ".to_string();
        let whole = format!("\u{25c2} {} \u{25b8} ", self.back);
        let (year, count) = (self.year.unwrap_or(""), self.count.as_deref().unwrap_or(""));
        let steps = |name: &str| {
            let tries = [(&whole, year, count), (&whole, year, ""), (&whole, "", ""), (&short, "", "")];
            tries.into_iter().find_map(|(lead, year, count)| {
                let left = format!("{lead}{name}{year}");
                let used = width(&left) + if count.is_empty() { 0 } else { 2 + width(count) };
                (used <= room).then_some((left, false, !count.is_empty()))
            })
        };
        let bare = || steps(&self.name).unwrap_or_else(|| (format!("{short}{}", self.name), true, false));
        let Some(credit) = self.credit else { return bare() };
        if self.named && let Some(said) = steps(&self.name) && !said.0.starts_with(&short) {
            return said;
        }
        let both = format!("{} — {credit}", self.name);
        steps(&both).unwrap_or_else(|| {
            let least = width(&short) + width(&self.name) + 3 + width(credit).min(12);
            if least <= room { (format!("{short}{both}"), true, false) } else { bare() }
        })
    }
}

/// Every place worth a sweep: names short, long, wide and joined, with and
/// without a credit and a year, under the counts that run longest.
pub(super) fn places() -> Vec<(Place, Gui)> {
    let (albums, artists) = (class_label(SearchClass::Albums), class_label(SearchClass::Artists));
    let sum = t!("gui.search.matches_many", count = "63+").to_string();
    let items = |n: u64| discover::plural("gui.files.items", n);
    let long_artist = "Godspeed You! Black Emperor & The Sinfonietta of the Lower Danube";
    let wide_artist = "東京事変とその仲間たち";
    let joined = "Beyonce\u{301} 👩\u{200d}👩\u{200d}👧";
    let stand = || {
        let mut hits = hits([30, 30, 1, 1, 1]);
        for (i, name) in [long_artist, wide_artist, joined].into_iter().enumerate() {
            hits["artists"][i]["name"] = name.into();
        }
        for (i, (name, credit, year)) in [
            ("Cassini Division (Remastered)", Some("Boards of Canada"), Some(2019)),
            ("無罪モラトリアム", Some("椎名林檎と東京事変"), Some(1999)),
            ("Now That's What I Call the Music of the Spheres, Volume Twelve", None, Some(2004)),
        ]
        .into_iter()
        .enumerate()
        {
            hits["albums"][i]["name"] = name.into();
            hits["albums"][i]["album_artist"] = json!(credit);
            hits["albums"][i]["year"] = json!(year);
        }
        let mut gui = landed([0; 5]);
        type_search(&mut gui, "light");
        key(&mut gui, KeyCode::Enter);
        land(&mut gui, "light", hits);
        key(&mut gui, KeyCode::Esc);
        gui
    };
    let songs = |n: u32| songs_of((1..=n).map(|i| song_row(&format!("Song {i}"), "Vela", None, Some(i))).collect());
    let mut places = Vec::new();
    let mut gui = stand();
    open(&mut gui, 0);
    let count = Some(t!("gui.files.items_many", count = "30+").to_string());
    places.push((Place { what: "a class", back: sum, name: artists.clone(), credit: None, year: None, count, named: false }, gui));
    for (i, (what, name)) in
        [("a long artist", long_artist), ("a wide artist", wide_artist), ("a joined artist", joined)].into_iter().enumerate()
    {
        let mut gui = stand();
        open(&mut gui, 0);
        open(&mut gui, i + 1);
        land_drill(&mut gui, albums_of((0..12).map(|i| album_row(&format!("Album {i}"), &[name], Some(2000 + i))).collect()));
        let place = Place { what, back: artists.clone(), name: name.into(), credit: None, year: None, count: Some(items(12)), named: false };
        places.push((place, gui));
    }
    for (i, (what, name, credit, year)) in [
        ("an album", "Cassini Division (Remastered)", Some("Boards of Canada"), Some(" · 2019")),
        ("a wide album", "無罪モラトリアム", Some("椎名林檎と東京事変"), Some(" · 1999")),
        ("an album its rows disagree on", "Now That's What I Call the Music of the Spheres, Volume Twelve", None, Some(" · 2004")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut gui = stand();
        open(&mut gui, 1);
        open(&mut gui, i + 1);
        land_drill(&mut gui, songs(22));
        places.push((Place { what, back: albums.clone(), name: name.into(), credit, year, count: Some(items(22)), named: false }, gui));
    }
    for (what, artist, at, credit, named) in [
        ("his own album", wide_artist, 2, wide_artist, true),
        ("another's album", wide_artist, 2, "Vela, the Ninth", false),
        ("his own, his name long", long_artist, 1, long_artist, true),
    ] {
        let mut gui = stand();
        open(&mut gui, 0);
        open(&mut gui, at);
        land_drill(&mut gui, albums_of(json!([album_row("Cassini", &[credit], Some(1994))])));
        open(&mut gui, 1);
        land_drill(&mut gui, songs(2));
        let place = Place {
            what,
            back: artist.into(),
            name: "Cassini".into(),
            credit: Some(credit),
            year: Some(" · 1994"),
            count: Some(items(2)),
            named,
        };
        places.push((place, gui));
    }
    places
}

/// The place line in every room from 100 cells wide down past the narrowest
/// there is (47), in ten languages, over names short, long, Japanese and
/// joined: what does not fit goes in the one order, nothing is written past
/// the room nor onto its neighbour, two cells stand before the count, and
/// whatever went, the way back is there to press. Measured in characters, a
/// Japanese name ran under the count.
#[test]
fn the_place_line_gives_way_in_order_at_every_width_in_every_language() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    for (place, mut gui) in places() {
        let mut last = usize::MAX;
        for width in (24..=100u16).rev() {
            let what = format!("{locale}: {} in {width} cells", place.what);
            let (room, buffer) = room_alone(&mut gui, width, None);
            let y = room.y + PLACE;
            let blank = |xs: std::ops::Range<u16>| xs.clone().all(|x| buffer[(x, y)].symbol() == " ");
            assert!(blank(0..room.x) && blank(room.right() - 1..width + 8), "{what}: inside the room");

            let (left, cut, counted) = place.stands(usize::from(width) - 1);
            let said = words_in(&buffer, room.x..room.right(), y);
            let count = place.count.as_deref().filter(|_| counted).unwrap_or("");
            let count_x = room.right() - 1 - crate::kit::width(count) as u16;
            let drawn = words_in(&buffer, room.x..count_x, y);
            assert_eq!(words_in(&buffer, count_x..room.right(), y), count, "{what}: {said}");
            if cut {
                let kept = drawn.strip_suffix('…').unwrap_or_else(|| panic!("{what}: cut, not {drawn:?}"));
                assert!(left.starts_with(kept), "{what}: {drawn:?} of {left:?}");
                // All the room but for a wide glyph's half and a blank before
                // the mark.
                assert!(crate::kit::width(&drawn) + 3 >= usize::from(width), "{what}: {drawn:?}");
            } else {
                assert_eq!(drawn, left, "{what}");
            }

            let button = if drawn.starts_with("\u{25c2}  ") { 1 } else { 2 + crate::kit::width(&place.back) as u16 };
            for x in room.x..room.right() {
                let here = (x < room.x + button).then_some(Act::SearchBack);
                assert_eq!(gui.ui.hit(Position { x, y }), here, "{what}: cell {x}");
            }
            // Nothing that went comes back as the room narrows, but for what
            // a credit gives back when it goes.
            let stands = usize::from(counted) * 4 + usize::from(button > 1);
            assert!(stands <= last || place.credit.is_some(), "{what}");
            last = stands;
        }
    }
}

// ── With no row to show ─────────────────────────────────────────────────────

/// A list with no row says which of the many empty lists it is: nothing
/// before the first search; that the search is on its way; that it failed, in
/// gold behind its mark; that it found nothing; that every class it found is
/// switched off; that an artist is being opened, or could not be. All but the
/// first said "(nothing here)" or nothing at all, the wait among them.
#[test]
fn a_list_with_no_row_says_which_empty_it_is() {
    let _en = in_locale("en");
    let said = |gui: &mut Gui| (row(gui, FIRST), ink(gui, FIRST));
    let files_fails = |gui: &mut Gui| {
        let ask = ApiCmd::Browse { path: "music".into(), generation: gui.app.session_gen() };
        gui.app.apply_event(Event::Failed { ask: Box::new(ask), why: "server error 500".into() });
    };
    let theme = th();
    let mut gui = stage();
    gui.act(Act::Nav(SEARCH_NAV));
    assert_eq!(said(&mut gui).0, "", "never asked");
    type_text(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    assert_eq!(said(&mut gui), ("searching…".into(), theme.accent));
    let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
    gui.app.apply_event(Event::SearchFailed { query: "moon".into(), seq, generation, why: "could not reach server".into() });
    assert_eq!(said(&mut gui), ("! Could not finish the search".into(), theme.gold));
    type_search(&mut gui, "moon");
    key(&mut gui, KeyCode::Enter);
    assert_eq!(said(&mut gui), ("searching…".into(), theme.accent), "asked again");
    files_fails(&mut gui);
    assert_eq!(said(&mut gui), ("searching…".into(), theme.accent), "another room's failure is not its");
    land(&mut gui, "moon", hits([0; 5]));
    assert_eq!(said(&mut gui), ("No matches found.".into(), theme.dim));

    // Every class that matched switched off: the search's count stands over
    // it, for the search did find them.
    let mut gui = landed([2, 0, 3, 0, 0]);
    gui.act(Act::Chip(0));
    gui.act(Act::Chip(2));
    assert_eq!(said(&mut gui), ("(nothing here)".into(), theme.dim));
    assert_eq!(row(&mut gui, PLACE), "5 matches");

    let mut gui = landed([2, 0, 3, 0, 0]);
    open(&mut gui, 0);
    open(&mut gui, 1);
    assert_eq!(said(&mut gui), ("listing…".into(), theme.accent));
    files_fails(&mut gui);
    assert_eq!(said(&mut gui), ("listing…".into(), theme.accent), "nor is it the artist's");
    fail_drill(&mut gui);
    assert_eq!(said(&mut gui), ("(nothing here)".into(), theme.dim));
    assert_eq!(row(&mut gui, PLACE), "\u{25c2} Artists \u{25b8} Artist 00", "and no count of what did not come");

    // One that holds nothing keeps its way out, and says so under it.
    let mut gui = landed([2, 0, 3, 0, 0]);
    open(&mut gui, 0);
    open(&mut gui, 1);
    land_drill(&mut gui, albums_of(json!([])));
    assert_eq!((row(&mut gui, FIRST).as_str(), row(&mut gui, FIRST + 1).as_str()), ("  ..", "(nothing here)"));
    assert_eq!(ink(&mut gui, FIRST + 1), theme.dim);
    let want = across(&gui, "\u{25c2} Artists \u{25b8} Artist 00", "0 items");
    assert_eq!(row(&mut gui, PLACE), want);
}

// ── Counts ──────────────────────────────────────────────────────────────────

/// A server gives thirty of a class at the most and never says so, so a class
/// of thirty is "30+", and a sum that holds one wears the plus too; thirty-one
/// and more, which an old server sends whole, are counted as they are. An
/// artist's thirty albums are all he has, and are thirty.
#[test]
fn a_class_as_full_as_the_server_gives_says_there_may_be_more() {
    let _en = in_locale("en");
    for (counts, menu, class) in [
        ([1, 0, 0, 0, 0], "1 match", "1 item"),
        ([29, 0, 1, 0, 0], "30 matches", "29 items"),
        ([30, 0, 0, 0, 0], "30+ matches", "30+ items"),
        ([30, 30, 30, 30, 30], "150+ matches", "30+ items"),
        ([2, 30, 0, 0, 0], "32+ matches", "2 items"),
        ([31, 0, 0, 0, 0], "31 matches", "31 items"),
    ] {
        let mut gui = landed(counts);
        assert_eq!(row(&mut gui, PLACE), menu, "{counts:?}");
        open(&mut gui, 0);
        let want = across(&gui, &format!("\u{25c2} {menu} \u{25b8} Artists"), class);
        assert_eq!(row(&mut gui, PLACE), want, "{counts:?}");
        open(&mut gui, 1);
        land_drill(&mut gui, albums_of((0..30).map(|i| album_row(&format!("Album {i}"), &["Vela"], None)).collect()));
        let want = across(&gui, "\u{25c2} Artists \u{25b8} Artist 00", "30 items");
        assert_eq!(row(&mut gui, PLACE), want, "{counts:?}");
    }
}

/// The counts take the plural their language has for them, "30+" the many. The
/// App's own sentence is English: "20 matches" stood in every language.
#[test]
fn the_searchs_count_takes_its_languages_plural() {
    let Some(locale) = in_own_process(&["de", "ja", "pl", "ru"]) else { return };
    let want: [&str; 6] = match locale {
        "de" => ["1 Treffer", "2 Treffer", "5 Treffer", "21 Treffer", "22 Treffer", "30+ Treffer"],
        "ja" => ["検索結果 1 件", "検索結果 2 件", "検索結果 5 件", "検索結果 21 件", "検索結果 22 件", "検索結果 30+ 件"],
        "pl" => ["1 wynik", "2 wyniki", "5 wyników", "21 wyników", "22 wyniki", "30+ wyników"],
        _ => ["1 совпадение", "2 совпадения", "5 совпадений", "21 совпадение", "22 совпадения", "30+ совпадений"],
    };
    for (n, want) in [1, 2, 5, 21, 22, 30].into_iter().zip(want) {
        let mut gui = landed([0, 0, n, 0, 0]);
        assert_eq!(row(&mut gui, PLACE), want, "{locale}: {n}");
        open(&mut gui, 0);
        let said = row(&mut gui, PLACE);
        assert!(said.starts_with(&format!("\u{25c2} {want} \u{25b8} ")), "{locale}: {n}: {said}");
    }
}

// ── What a row says ─────────────────────────────────────────────────────────

/// The room drawn by itself, `width` cells wide, the pointer at `pointer`.
fn room_alone(gui: &mut Gui, width: u16, pointer: Option<Position>) -> (ratatui::layout::Rect, Buffer) {
    let room = ratatui::layout::Rect { x: 3, y: 1, width, height: 24 };
    let mut terminal = Terminal::new(TestBackend::new(width + 8, 26)).unwrap();
    gui.ui.begin_frame();
    gui.ui.pointer = pointer;
    terminal.draw(|frame| super::draw(frame, gui, room)).unwrap();
    (room, terminal.backend().buffer().clone())
}

/// The words of the list's row `place` as the room draws it 97 cells wide, in
/// two parts, the name and what stands back after it: told by the dim ink, or
/// on the keyboard's row by what is not bold.
fn name_and_aside(gui: &mut Gui, place: u16) -> (String, String) {
    let (room, buffer) = room_alone(gui, 97, None);
    let (mut name, mut aside) = (String::new(), String::new());
    let mut x = room.x + 2;
    while x < room.right() - 10 {
        let cell = &buffer[(x, room.y + FIRST + place)];
        let back = if cell.bg == th().accent { !cell.modifier.contains(Modifier::BOLD) } else { cell.fg == th().dim };
        if back { aside.push_str(cell.symbol()) } else { name.push_str(cell.symbol()) }
        x += crate::kit::width(cell.symbol()).max(1) as u16;
    }
    (name.trim_end().to_string(), aside.trim_end().to_string())
}

/// What stands at the right of the list's row `place`.
fn right_of(gui: &mut Gui, place: u16) -> String {
    let (room, buffer) = room_alone(gui, 97, None);
    words_in(&buffer, room.right() - 10..room.right(), room.y + FIRST + place).trim_start().to_string()
}

/// `rows` said one under the other from the list's `first` row on, each its
/// name and what stands back after it, whichever of its faces draws the room.
fn says(gui: &mut Gui, what: &str, first: u16, rows: &[(&str, &str)]) {
    for (place, (name, aside)) in rows.iter().enumerate() {
        let said = name_and_aside(gui, first + place as u16);
        assert_eq!(said, (name.to_string(), aside.to_string()), "{what}, row {place}");
    }
    #[cfg(feature = "window")]
    {
        let drawn = super::egui_view::tests::rows_say(gui);
        for (place, row) in rows.iter().enumerate() {
            let said = &drawn[usize::from(first) + place];
            assert_eq!((said.name.as_str(), said.aside.as_str()), *row, "{what}, row {place}, drawn by egui");
        }
    }
}

/// "moon" answered with `hits`, and nothing held.
pub(super) fn found(hits: Value) -> Gui {
    answered("moon", hits)
}

/// `words` searched and answered with `hits`, and nothing held.
pub(super) fn answered(words: &str, hits: Value) -> Gui {
    let mut gui = stage();
    type_search(&mut gui, words);
    key(&mut gui, KeyCode::Enter);
    land(&mut gui, words, hits);
    key(&mut gui, KeyCode::Esc);
    gui
}

/// The Lyrics class opened on one song to each of `lines`, called `name` and
/// said by that line, after `words` were searched.
pub(super) fn lyrics(words: &str, name: &str, lines: &[&str]) -> Gui {
    let song = |(i, line): (usize, &&str)| {
        json!({
            "name": name, "album_art_file": null, "filepath": format!("music/{i:02}.mp3"), "snippet": line,
            "metadata": { "title": name, "duration": 200.0 }
        })
    };
    let songs: Vec<Value> = lines.iter().enumerate().map(song).collect();
    let mut gui = answered(words, json!({ "artists": [], "albums": [], "title": [], "files": [], "lyrics": songs }));
    open(&mut gui, 0);
    gui
}

/// A hit says what it is and why it matched (the owner's 2026-12-16 answer):
/// an album whose it is and its year, so two of one name are told apart; a
/// Files hit its file's name, which is what matched, and its folder; a Lyrics
/// hit the line that matched, on one line however the server broke it. What
/// is not known is not said. Every hit of a file read as its artist and
/// title, with nothing about the file; the line never showed; two albums of a
/// name were two rows alike; and a name's own "(Live)" stood back as a year
/// does.
#[test]
fn a_hit_says_why_it_matched() {
    let _en = in_locale("en");
    let album = |name: &str, credit: Option<&str>, year: Option<i32>| {
        json!({ "name": name, "album_art_file": null, "album_artist": credit, "year": year, "filepath": false })
    };
    let song = |path: &str, name: Option<&str>, artist: Option<&str>, title: Option<&str>, snippet: Option<&str>| {
        json!({
            "name": name, "album_art_file": null, "filepath": path, "snippet": snippet,
            "metadata": { "artist": artist, "title": title, "duration": 200.0 }
        })
    };
    let tagged = |path: &str, snippet: Option<&str>| song(path, Some("Vela - Drift"), Some("Vela"), Some("Drift"), snippet);
    let mut gui = found(json!({
        "artists": [{ "name": "Vela (Live)", "album_art_file": null, "filepath": false }],
        "albums": [
            album("Cassini", Some("Vela"), Some(2019)), album("Cassini", Some("Orbit"), Some(1994)), album("Sampler", None, Some(2001)),
            album("Cassini (Remastered)", Some("Vela"), None), album("Quiet", None, None), album("Undated", Some("Vela"), Some(0)),
            { "name": "From an old server", "album_art_file": null, "filepath": false },
        ],
        "title": [tagged("music/Vela/02.mp3", None), song("music/x.mp3", Some("Drift"), None, Some("Drift (Live)"), None)],
        "files": [
            tagged("music/Vela/1994 Cassini/02 - Drift.mp3", None), tagged("music/loose.mp3", None), tagged("bare.mp3", None),
        ],
        "lyrics": [
            tagged("music/a.mp3", Some("…over the\n  moon\tand\r\nback…")), tagged("music/b.mp3", None), tagged("music/c.mp3", Some(" \n ")),
            song("music/Vela/take 3.mp3", None, None, None, Some("moon")),
        ],
    }));
    let classes: [(&str, &[(&str, &str)]); 5] = [
        ("Artists", &[("Vela (Live)", "")]),
        ("Albums", &[
            ("Cassini", " · Vela · 2019"), ("Cassini", " · Orbit · 1994"), ("Sampler", " · 2001"), ("Cassini (Remastered)", " · Vela"),
            ("Quiet", ""), ("Undated", " · Vela"), ("From an old server", ""),
        ]),
        ("Titles", &[("Vela - Drift", ""), ("Drift (Live)", "")]),
        ("Files", &[("02 - Drift.mp3", " · music/Vela/1994 Cassini"), ("loose.mp3", " · music"), ("bare.mp3", "")]),
        ("Lyrics", &[
            ("Vela - Drift", " · …over the moon and back…"), ("Vela - Drift", ""), ("Vela - Drift", ""), ("take 3.mp3", " · moon"),
        ]),
    ];
    for (i, (class, rows)) in classes.into_iter().enumerate() {
        open(&mut gui, i);
        says(&mut gui, class, 0, &[("", "..")]);
        says(&mut gui, class, 1, rows);
        // The keyboard's row says the same, in the selection's colours.
        key(&mut gui, KeyCode::Down);
        for (name, aside) in rows {
            let place = gui.app.search.state.selected().expect("a row") as u16;
            assert_eq!(lit_row(&mut gui), Some(usize::from(place)), "{class}");
            says(&mut gui, class, place, &[(*name, *aside)]);
            key(&mut gui, KeyCode::Down);
        }
        key(&mut gui, KeyCode::Esc);
        assert_eq!(right_of(&mut gui, 1), if i < 2 { "" } else { "3:20" }, "{class}: a song's length, and no other's");
        key(&mut gui, KeyCode::Char('h'));
    }

    // The song playing keeps its mark and its colour, its folder dim.
    open(&mut gui, 3);
    open(&mut gui, 1);
    let (room, buffer) = room_alone(&mut gui, 97, None);
    let cell = |x: u16| &buffer[(room.x + x, room.y + FIRST + 1)];
    assert_eq!((cell(0).symbol(), cell(2).fg, cell(2 + 18).fg), ("\u{25b8}", th().ok, th().dim));
}

/// An artist opened from Search lists his albums by name and year, whose one
/// is only where it is another's, and his loose songs as his Singles. They
/// read "Vela — Cassini (1994)" under his own name, and "(untitled album)".
#[test]
fn an_artists_albums_say_him_once_and_another_where_it_is_anothers() {
    let _en = in_locale("en");
    let mut gui = found(json!({
        "artists": [{ "name": "Guns N\u{2019} Roses", "album_art_file": null, "filepath": false }],
        "albums": [], "title": [], "files": [], "lyrics": []
    }));
    open(&mut gui, 0);
    open(&mut gui, 1);
    let LibraryData::Albums(mut albums) = albums_of(json!([
        album_row("Illusion", &["GUNS N' ROSES"], Some(1991)), album_row("Split", &["Orbit"], Some(2001)),
        album_row("Sampler (Live)", &["Orbit", "Vela"], Some(2004)), album_row("Undated", &["Guns N' Roses"], None),
        album_row("Guest", &["Orbit"], None),
    ])) else { panic!() };
    albums.push(loose_songs_of("Guns N\u{2019} Roses"));
    land_drill(&mut gui, LibraryData::Albums(albums));
    says(&mut gui, "his albums", 0, &[
        ("", ".."), ("Illusion", " · 1991"), ("Split", " · Orbit · 2001"), ("Sampler (Live)", " · 2004"), ("Undated", ""), ("Guest", " · Orbit"),
        ("Singles", ""),
    ]);
}

/// An album opened from Search lists its songs as its own page does (the
/// owner's 2026-12-15 answer): each by its number and title, its artist only
/// where he is another, its disk where there are two. They read
/// "Vela - Drift", in the server's order, with no number.
#[test]
fn an_album_opened_from_search_reads_as_its_own_page_does() {
    let _en = in_locale("en");
    let songs = || songs_of(json!([
        song_row("One", "Vela", Some(1), Some(1)), song_row("Two", "Orbit", Some(1), Some(2)), song_row("Ten", "VELA", Some(2), Some(10)),
        song_row("Hidden", "Vela", None, None),
    ]));
    let two_disks = [("", ".."), ("One", " 1-1"), ("Two", " 1-2 · Orbit"), ("Ten", "2-10"), ("Hidden", "")];
    // What stands back is the number before the title and the artist after it.
    let reads = |gui: &mut Gui, what: &str, rows: &[(&str, &str)]| {
        for (place, (name, back)) in rows.iter().enumerate() {
            let (title, aside) = name_and_aside(gui, place as u16);
            let aside: String = aside.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!((title.trim_start(), aside.as_str()), (*name, back.trim_start()), "{what}, row {place}");
        }
        #[cfg(feature = "window")]
        {
            let drawn = super::egui_view::tests::rows_say(gui);
            assert_eq!(drawn.len(), rows.len(), "{what}: the rows egui draws");
            for ((place, (name, back)), said) in rows.iter().enumerate().zip(drawn) {
                assert_eq!((said.name.as_str(), said.aside.trim()), (*name, back.trim_start()), "{what}, row {place}, drawn by egui");
            }
        }
    };

    let mut gui = landed([2, 2, 3, 1, 1]);
    key(&mut gui, KeyCode::Esc);
    open(&mut gui, 1);
    open(&mut gui, 1);
    land_drill(&mut gui, songs());
    reads(&mut gui, "by its credit", &two_disks);
    let (room, buffer) = room_alone(&mut gui, 97, None);
    let drawn = |place: u16| words_in(&buffer, room.x..room.right() - 10, room.y + FIRST + place);
    assert_eq!([drawn(1), drawn(2), drawn(3), drawn(4)], ["   1-1  One", "   1-2  Two · Orbit", "  2-10  Ten", "        Hidden"]);

    // Its credit not told, by the artist it was opened from; one disk, and no
    // disk is said.
    let mut gui = found(hits([1, 0, 0, 0, 0]));
    open(&mut gui, 0);
    open(&mut gui, 1);
    let old = json!([{ "name": "Cassini", "album_art_file": null, "year": 1994 }]);
    land_drill(&mut gui, albums_of(old));
    open(&mut gui, 1);
    land_drill(&mut gui, songs_of(json!([song_row("One", "Artist 00", Some(1), Some(1)), song_row("Two", "Orbit", Some(1), Some(2))])));
    reads(&mut gui, "by its opener", &[("", ".."), ("One", "1"), ("Two", "2 · Orbit")]);
    key(&mut gui, KeyCode::Char('h'));

    // His loose songs are many files' and have no order to number.
    land_drill_again(&mut gui, LibraryData::Albums(vec![loose_songs_of("Artist 00")]));
    open(&mut gui, 1);
    land_drill(&mut gui, songs_of(json!([song_row("One", "Artist 00", None, Some(4)), song_row("Two", "Orbit", None, Some(9))])));
    reads(&mut gui, "his loose songs", &[("", ".."), ("One", ""), ("Two", "· Orbit")]);
}

/// The artist on screen opened again, and answered with `data`.
fn land_drill_again(gui: &mut Gui, data: LibraryData) {
    key(gui, KeyCode::Char('h'));
    open(gui, 1);
    land_drill(gui, data);
}

/// A folder gives way from its head, so the part that tells stays, in every
/// room from 100 cells to the narrowest (47), and does not move when the
/// pointer brings the row's verbs: they cover its end at the most, or all of
/// it where they leave a letter or two, and in a room that leaves it twelve
/// cells beside them nothing at all. Nothing on any row reaches the length at
/// its right.
#[test]
fn a_folder_is_cut_from_its_head_and_stays_put_under_the_pointer() {
    let _en = in_locale("en");
    let width = crate::kit::width;
    let paths = [
        ("01.mp3", "music/Vela"),
        ("02 - Drift.mp3", "music/Electronic/Vela/1994 - Cassini Division (Remastered)"),
        ("0123456789 a name as long as the room it has.flac", "music/Vela/Cassini"),
        ("丸の内サディスティック.mp3", "音楽/椎名林檎/無罪モラトリアム"),
        ("Beyonce\u{301}.mp3", "music/👩\u{200d}👩\u{200d}👧/Cafe\u{301} del Mar"),
    ];
    let files: Vec<Value> = paths
        .iter()
        .map(|(file, folder)| json!({
            "name": format!("{folder}/{file}"), "album_art_file": null, "filepath": format!("{folder}/{file}"),
            "metadata": { "artist": "Vela", "title": "Drift", "duration": 200.0 }
        }))
        .collect();
    let mut gui = found(json!({ "artists": [], "albums": [], "title": [], "files": files, "lyrics": [] }));
    open(&mut gui, 0);
    for wide in 47..=100u16 {
        let (room, rest) = room_alone(&mut gui, wide, None);
        // The cells the words have, and those the verbs leave them.
        let (whole, beside) = (usize::from(wide) - 12, usize::from(wide) - 24);
        for (i, (file, folder)) in paths.iter().enumerate() {
            let what = format!("{folder}/{file} in {wide} cells");
            let y = room.y + FIRST + 1 + i as u16;
            let words = |buffer: &Buffer| words_in(buffer, room.x + 2..room.x + 2 + whole as u16, y);
            let said = words(&rest);
            assert!(words_in(&rest, room.x + 2 + whole as u16..room.right() - 7, y).is_empty(), "{what}: clear of the length");
            let (_, lit) = room_alone(&mut gui, wide, Some(Position { x: room.x + 4, y }));
            assert!((room.right() - 17..room.right() - 2).any(|x| lit[(x, y)].symbol() == "+"), "{what}: the verbs are up");
            let under = words_in(&lit, room.x + 2..room.x + 2 + beside as u16, y);
            if width(&said) <= beside {
                assert_eq!(under, said, "{what}: it stays put");
            } else if under == *file {
                // They leave too little of it to read.
                let aside = said.strip_prefix(&format!("{file} · ")).unwrap_or_default();
                let left = crate::gui::bar::clip(aside, beside.saturating_sub(width(file) + 3));
                assert!(letters(&left) < 4, "{what}: {left:?} of {said:?}");
            } else {
                let kept = under.strip_suffix('…').unwrap_or_else(|| panic!("{what}: cut, not {under:?}"));
                assert!(said.starts_with(kept), "{what}: {under:?} of {said:?}");
            }
            let Some(shown) = said.strip_prefix(&format!("{file} · ")) else {
                // Not a cell for it after the name.
                assert!(width(file) + 4 > whole, "{what}: {said:?}");
                continue;
            };
            let room_beside = beside.saturating_sub(width(file) + 3);
            match shown.strip_prefix('…') {
                None => assert_eq!(shown, *folder, "{what}"),
                Some(tail) => {
                    assert!(folder.ends_with(tail), "{what}: {shown:?}");
                    assert!(width(folder) > room_beside, "{what}: it fits beside the verbs");
                    let had = if room_beside >= 12 { room_beside } else { whole - width(file) - 3 };
                    assert!((had - 1..=had).contains(&width(shown)), "{what}: {shown:?} of {had} cells");
                }
            }
            assert!(room_beside < 12 || under == said, "{what}: nothing covered");
        }
    }
}

/// A lyrics hit's line shows the word that matched wherever its row has the
/// room: whole or cut at its end where that shows it, else from the word
/// before it, or from the word itself, behind an ellipsis. What was searched
/// is compared as the server's index compares it: by the start of a word,
/// without case or accents, its quotes and hyphens no letters, and `-word` a
/// word to leave out. Of several words the longest leads: "keep a lighthouse"
/// showed the "Keep" a line began with, and never the lighthouse. The line
/// starts where it does at rest under the pointer, whose verbs cover its end.
/// Three of five hits for "lighthouse" never said the word at the window's
/// opening size, so the line did not say why the song was there.
#[test]
fn a_lyrics_line_shows_the_word_that_matched() {
    let _en = in_locale("en");
    let room = |gui: &mut Gui, wide: u16, place: u16, hover: bool| {
        let y = 1 + FIRST + 1 + place;
        let (room, buffer) = room_alone(gui, wide, hover.then_some(Position { x: 7, y }));
        let ends = room.right() - if hover { 22 } else { 10 };
        words_in(&buffer, room.x + 2..ends, y)
    };
    const KEEP: &str = "Keep a lamp on for the late boats, keep a lighthouse in your window";
    // What was searched, the line, and what the 47 cells of the opening size
    // and of the floor show of it, after a name of five, at rest and under the
    // pointer.
    let mut rows = vec![
        ("ete", "Et je chantais tout l'\u{e9}t\u{e9} sur la plage avec toi", "\u{2026}tout l'\u{e9}t\u{e9} sur la plage a\u{2026}", "\u{2026}tout l'\u{e9}t\u{e9} su\u{2026}"),
        ("\u{c9}T\u{c9}", "Et je chantais tout l\u{2019}e\u{301}te\u{301} sur la plage", "\u{2026}tout l\u{2019}e\u{301}te\u{301} sur la plage", "\u{2026}tout l\u{2019}e\u{301}te\u{301} su\u{2026}"),
        (
            "\u{b4f1}\u{b300}", "\u{bc24}\u{bc14}\u{b2e4} \u{c704}\u{c5d0} \u{d63c}\u{c790} \u{c11c} \u{c788}\u{b294} \u{b4f1}\u{b300}\u{b97c} \u{bcf4}\u{c558}\u{b124} \u{adf8}\u{b0a0}",
            "\u{2026}\u{c788}\u{b294} \u{b4f1}\u{b300}\u{b97c} \u{bcf4}\u{c558}\u{b124} \u{adf8}\u{b0a0}", "\u{2026}\u{c788}\u{b294} \u{b4f1}\u{b300}\u{b97c} \u{2026}",
        ),
        // The longest of the words searched is the one shown, wherever the
        // short ones stand, and of two as long the line's first.
        ("window boats", KEEP, "\u{2026}your window", "\u{2026}your window"),
        ("keep a lighthouse", KEEP, "\u{2026}a lighthouse in your wind\u{2026}", "\u{2026}a lighthouse \u{2026}"),
        ("late lamp", KEEP, "Keep a lamp on for the lat\u{2026}", "Keep a lamp on\u{2026}"),
        // Not "told" nor "them", for the end of "don't".
        ("don't", "I told them all and they said don't go near", "\u{2026}said don't go near", "\u{2026}said don't go\u{2026}"),
    ];
    for words in ["lighthouse", "LIGHT", "\"lighthouse\"", "-lamp lighthouse", "lighthouse-"] {
        rows.extend([
            // At the start, in the middle and at the end.
            (words, "Lighthouse, lighthouse, who is home", "Lighthouse, lighthouse, wh\u{2026}", "Lighthouse, li\u{2026}"),
            (words, KEEP, "\u{2026}a lighthouse in your wind\u{2026}", "\u{2026}a lighthouse \u{2026}"),
            (words, "Nobody is left to wind the old lighthouse", "\u{2026}old lighthouse", "\u{2026}old lighthouse"),
            // No room for the word before it.
            (words, "Every lighthouse is a letter that nobody will open", "\u{2026}lighthouse is a letter th\u{2026}", "\u{2026}lighthouse is\u{2026}"),
            // The server's own ellipsis, before its first word and further on.
            (words, "\u{2026}lighthouse turned and turned again and again\u{2026}", "\u{2026}lighthouse turned and tur\u{2026}", "\u{2026}lighthouse tu\u{2026}"),
            (words, "\u{2026}weather worth a word the lighthouse turned and turned\u{2026}", "\u{2026}lighthouse turned and tur\u{2026}", "\u{2026}lighthouse tu\u{2026}"),
            // None of the words, as from an index that reads more than this.
            (words, "They kept the lamp lit for the boats all winter", "They kept the lamp lit for\u{2026}", "They kept the \u{2026}"),
            (words, "a lighthouse", "a lighthouse", "a lighthouse"),
        ]);
    }
    for (words, line, rest, lit) in &rows {
        let mut gui = lyrics(words, "Vigil", &[line]);
        assert_eq!(room(&mut gui, 47, 0, false), format!("Vigil \u{b7} {rest}"), "{words}: {line}");
        assert_eq!(room(&mut gui, 47, 0, true), format!("Vigil \u{b7} {lit}"), "{words}: {line}, under the pointer");
        for hover in [false, true] {
            assert_eq!(room(&mut gui, 100, 0, hover), format!("Vigil \u{b7} {line}"), "{words}: whole where it fits");
        }
    }

    // A longer name leaves the line the row's whole room, which the verbs
    // then cover; one that leaves no letter of the word its room has the line
    // cut as any is.
    for (name, rest) in [
        ("The Cassini Division", "The Cassini Division \u{b7} \u{2026}lighthouse\u{2026}"),
        ("Vela - Drift Over Harbour", "Vela - Drift Over Harbour \u{b7} \u{2026}light\u{2026}"),
        ("Vela - Drift Across The Harbour", "Vela - Drift Across The Harbour \u{b7} \u{2026}"),
        ("Vela - Drift Across The Harbours", "Vela - Drift Across The Harbours \u{b7}\u{2026}"),
        ("Vela - Drift Across The Whole Harbour", "Vela - Drift Across The Whole Harb\u{2026}"),
    ] {
        assert_eq!(room(&mut lyrics("light", name, &[KEEP]), 47, 0, false), rest);
    }
}

/// What a lyrics hit's row says of `line` in the 47 cells of the window's
/// opening size, after the song's name `name`, `words` having been searched:
/// at rest, or under the pointer (`hover`).
fn line_said(words: &str, name: &str, line: &str, hover: bool) -> String {
    let y = 1 + FIRST + 1;
    let (room, buffer) = room_alone(&mut lyrics(words, name, &[line]), 47, hover.then_some(Position { x: 7, y }));
    let ends = room.right() - if hover { 22 } else { 10 };
    let row = words_in(&buffer, room.x + 2..ends, y);
    row.strip_prefix(&format!("{name} \u{b7} ")).unwrap_or(&row).to_string()
}

/// A lyrics hit's line never starts inside a word, whatever stands between
/// its letters that the index takes for none: the accents and the turned
/// quote typed for an apostrophe, Catalan's dot, the mark of no width Persian
/// writes between two letters, and a soft hyphen. Guards the line that read
/// "…t leave me" after "don`t", only ' and ’ being known for one.
#[test]
fn a_lyrics_line_starts_on_no_letters_out_of_a_word() {
    let _en = in_locale("en");
    let mut rows = vec![
        (
            "meva", "Encara em queda tota la il\u{b7}lusi\u{f3} meva".to_string(),
            "\u{2026}il\u{b7}lusi\u{f3} meva".to_string(), "\u{2026}il\u{b7}lusi\u{f3} meva".to_string(),
        ),
        (
            "\u{6a9}\u{647}",
            "\u{645}\u{646} \u{627}\u{632} \u{627}\u{6cc}\u{646} \u{634}\u{628} \u{62a}\u{627}\u{631}\u{6cc}\u{6a9} \u{648} \u{633}\u{631}\u{62f} \u{647}\u{646}\u{648}\u{632} \
             \u{646}\u{645}\u{6cc}\u{200c}\u{62f}\u{627}\u{646}\u{645} \u{6a9}\u{647} \u{62a}\u{648} \u{6a9}\u{62c}\u{627}\u{6cc}\u{6cc}".to_string(),
            "\u{2026}\u{646}\u{645}\u{6cc}\u{200c}\u{62f}\u{627}\u{646}\u{645} \u{6a9}\u{647} \u{62a}\u{648} \u{6a9}\u{62c}\u{627}\u{6cc}\u{6cc}".to_string(),
            "\u{2026}\u{646}\u{645}\u{6cc}\u{200c}\u{62f}\u{627}\u{646}\u{645} \u{6a9}\u{647} \u{62a}\u{648}\u{2026}".to_string(),
        ),
        (
            // Which no cell is spent on: the buffer drops it.
            "leave", "I told you once so don\u{ad}t leave me here tonight".to_string(),
            "\u{2026}dont leave me here tonight".to_string(), "\u{2026}dont leave me\u{2026}".to_string(),
        ),
    ];
    for mark in ['\'', '\u{2019}', '`', '\u{b4}', '\u{2018}'] {
        rows.push((
            "leave", format!("I told you once so don{mark}t leave me here tonight"),
            format!("\u{2026}don{mark}t leave me here tonig\u{2026}"), format!("\u{2026}don{mark}t leave m\u{2026}"),
        ));
    }
    let mut wrong = Vec::new();
    for (words, line, rest, lit) in &rows {
        for (hover, wants) in [(false, rest), (true, lit)] {
            let said = line_said(words, "Vigil", line, hover);
            if said != *wants {
                wrong.push(format!("{said:?} for {wants:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A match that is the first word of its line shows, however many signs
/// stand before it: a song's text may open with a row of notes, and the server
/// keeps them. One sign alone takes no more than the ellipsis would, and a
/// word the line starts with has nothing to give way, so both stand as they
/// are. Guards the line that was notes and an ellipsis, and never said why
/// the song was there.
#[test]
fn a_lyrics_line_shows_its_first_word_behind_a_run_of_signs() {
    let _en = in_locale("en");
    let notes = format!("{} Lighthouse turned and turned", ["\u{266a}"; 14].join(" "));
    let mut wrong = Vec::new();
    for (name, line, hover, wants) in [
        ("Vigil", notes.as_str(), false, "\u{2026}Lighthouse turned and tur\u{2026}"),
        ("Vigil", &notes, true, "\u{2026}Lighthouse tu\u{2026}"),
        // Twelve cells, then eleven: the word between two ellipses, and not.
        ("The Cassini Division", "\u{266a} Lighthouse turned", false, "\u{2026}Lighthouse\u{2026}"),
        ("The Cassini Divisions", "\"Lighthouse turned", false, "\"Lighthous\u{2026}"),
        ("The Cassini Divisions", "\u{2026}Lighthouse turned", false, "\u{2026}Lighthous\u{2026}"),
        ("The Cassini Divisions A", "Lighthouse turned", false, "Lighthou\u{2026}"),
    ] {
        let said = line_said("lighthouse", name, line, hover);
        if said != wants {
            wrong.push(format!("{said:?} for {wants:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A name of `n` letters and spaces, told from any other length's.
pub(super) fn grown(n: usize) -> String {
    let words = "Harbour Lamps And The Long Way Round Them All At Night";
    words.chars().take(n).collect::<String>().replace(' ', "_")
}

/// What stands after a name whose verbs leave it less and less: what it is,
/// and the list whose thirteen songs' names grow by a letter from so many on.
pub(super) type Growing = (&'static str, fn(usize) -> Gui);
pub(super) const GROWING: [Growing; 5] = [
    ("a folder", |from| growing_files("music/Electronic/Vela/1994 - Cassini", from)),
    ("a short folder", |from| growing_files("music", from)),
    ("a line that matched", |from| growing_lyrics("Over the hills and far away, the moon went down on us", from)),
    ("a line that shows no match", |from| growing_lyrics("Over the hills and far away, the sun went down on us", from)),
    ("a song's artist", |from| {
        let mut gui = landed([2, 2, 3, 1, 1]);
        key(&mut gui, KeyCode::Esc);
        open(&mut gui, 1);
        open(&mut gui, 1);
        land_drill(&mut gui, songs_of((from..from + 13).map(|n| song_row(&grown(n), "The Orbit Collective", None, None)).collect::<Vec<_>>().into()));
        gui
    }),
];

fn growing_files(folder: &str, from: usize) -> Gui {
    let file = |n: usize| {
        let path = format!("{folder}/{}", grown(n));
        json!({ "name": path, "album_art_file": null, "filepath": path, "metadata": { "title": "Drift", "duration": 200.0 } })
    };
    let files: Vec<Value> = (from..from + 13).map(file).collect();
    let mut gui = found(json!({ "artists": [], "albums": [], "title": [], "files": files, "lyrics": [] }));
    open(&mut gui, 0);
    gui
}

fn growing_lyrics(line: &str, from: usize) -> Gui {
    let song = |n: usize| {
        json!({
            "name": grown(n), "album_art_file": null, "filepath": format!("music/{n}.mp3"), "snippet": line,
            "metadata": { "title": grown(n), "duration": 200.0 }
        })
    };
    let songs: Vec<Value> = (from..from + 13).map(song).collect();
    let mut gui = found(json!({ "artists": [], "albums": [], "title": [], "files": [], "lyrics": songs }));
    open(&mut gui, 0);
    gui
}

/// How many letters and figures `words` has.
pub(super) fn letters(words: &str) -> usize {
    words.chars().filter(|c| c.is_alphanumeric()).count()
}

/// Under the pointer what stands after a song's name goes where its verbs
/// would leave an ellipsis or two of it and no letter, or of a folder cut at
/// its head fewer than four: the name stands alone then. What still shows
/// is what stood there at rest, cut where the verbs start. So it is with a
/// folder, the line that matched and the artist of an album's song, however
/// long the name. A folder cut at its head was cut again at its end, and read
/// "03 Cassini III.wav · ……".
#[test]
fn no_row_says_two_ellipses_with_nothing_between_them() {
    let _en = in_locale("en");
    let width = crate::kit::width;
    for (what, of) in GROWING {
        let (mut gone, mut kept) = (0, 0);
        for from in [1, 14, 27, 40] {
            let mut gui = of(from);
            for wide in [47, 60, 100] {
                let (room, rest) = room_alone(&mut gui, wide, None);
                let (whole, beside) = (usize::from(wide) - 12, usize::from(wide) - 24);
                for n in from..from + 13 {
                    let (name, y) = (grown(n), room.y + FIRST + 1 + (n - from) as u16);
                    let what = format!("{what} after {name} in {wide} cells");
                    let said = words_in(&rest, room.x + 2..room.x + 2 + whole as u16, y);
                    let (_, lit) = room_alone(&mut gui, wide, Some(Position { x: room.x + 4, y }));
                    assert!((room.right() - 17..room.right() - 2).any(|x| lit[(x, y)].symbol() == "+"), "{what}: the verbs are up");
                    let under = words_in(&lit, room.x + 2..room.x + 2 + beside as u16, y);
                    assert!(!said.contains("\u{2026}\u{2026}") && !under.contains("\u{2026}\u{2026}"), "{what}: {said:?}, {under:?}");
                    let alone = crate::gui::bar::clip(&name, beside);
                    let Some(aside) = said.strip_prefix(&format!("{name} \u{b7} ")) else {
                        assert!(width(&name) + 4 > whole, "{what}: {said:?}");
                        assert_eq!(under, alone, "{what}");
                        continue;
                    };
                    let shows = crate::gui::bar::clip(aside, beside.saturating_sub(width(&name) + 3));
                    let least = if what.contains("folder") && aside.starts_with('\u{2026}') { 4 } else { 1 };
                    if letters(&shows) >= least {
                        assert_eq!(under, format!("{name} \u{b7} {shows}"), "{what}: what it was at rest");
                        kept += 1;
                    } else {
                        assert_eq!(under, alone, "{what}: the name alone");
                        gone += 1;
                    }
                }
            }
        }
        assert!(gone > 2 && kept > 20, "{what}: {gone} gone, {kept} kept");
    }
}

/// The class menu calls each class what its chip and its place line call it,
/// in every language, and counts it at the right, "30+" where the server gives
/// no more. It said "Filenames" under a chip that says "Files", in English
/// under Japanese chips, and "30" of who knows how many.
#[test]
fn the_class_menu_names_its_classes_as_their_chips_do() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    let counts = [30, 2, 31, 1, 29];
    let mut gui = landed(counts);
    key(&mut gui, KeyCode::Esc);
    #[cfg(feature = "window")]
    {
        let drawn = super::egui_view::tests::rows_say(&mut gui);
        let said: Vec<(&str, &str, &str)> = drawn.iter().map(|row| (row.name.as_str(), row.aside.as_str(), row.right.as_str())).collect();
        let names = SEARCH_CLASSES.map(class_label);
        let wanted: Vec<(&str, &str, &str)> = names.iter().zip(["30+", "2", "31", "1", "29"]).map(|(name, count)| (name.as_str(), "", count)).collect();
        assert_eq!(said, wanted, "{locale}, drawn by egui");
    }
    for (i, class) in SEARCH_CLASSES.into_iter().enumerate() {
        let name = class_label(class);
        assert_eq!(name_and_aside(&mut gui, i as u16), (name.clone(), String::new()), "{locale}");
        assert_eq!(right_of(&mut gui, i as u16), ["30+", "2", "31", "1", "29"][i], "{locale}: {name}");
        open(&mut gui, i);
        let place = row(&mut gui, PLACE);
        assert!(place.contains(&format!(" \u{25b8} {name}  ")), "{locale}: {place}");
        key(&mut gui, KeyCode::Char('h'));
    }
}

/// Every key either of the room's faces draws is in the English file, which
/// the other nine mirror, a count's four forms among them: a key that is not
/// there is drawn as its own name.
#[test]
fn the_rooms_words_are_in_the_locale() {
    let parsed: serde_yaml::Value = serde_yaml::from_str(include_str!("../../../locales/en.yml")).unwrap();
    let word = |key: &str| {
        let mut node = &parsed;
        for part in key.split('.') {
            node = &node[part];
        }
        node.as_str().is_some_and(|said| !said.is_empty())
    };
    let keys: std::collections::BTreeSet<&str> = [include_str!("../search.rs"), include_str!("egui_view.rs")]
        .into_iter()
        .flat_map(|source| ["\"gui.", "\"busy."].map(|head| (source, head)))
        .flat_map(|(source, head)| source.match_indices(head).map(move |(at, _)| &source[at + 1..]))
        .map(|from| &from[..from.find('"').unwrap()])
        .collect();
    for wanted in ["gui.search.matches", "gui.search.searching", "gui.search.failed", "gui.search.none", "gui.files.items"] {
        assert!(keys.contains(wanted), "{wanted} is drawn: {keys:?}");
    }
    for key in keys {
        let family = || ["one", "few", "many", "other"].iter().all(|form| word(&format!("{key}_{form}")));
        assert!(word(key) || family(), "{key} is not in en.yml");
    }
}
