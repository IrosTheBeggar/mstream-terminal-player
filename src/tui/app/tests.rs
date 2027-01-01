//! The app's tests, moved out whole (audit #54): they had grown to 43%
//! of app.rs. `use super::*;` keeps them exactly the tests they were.

use super::*;
use crate::api::types::{
    AlbumCredit, DirEntry, FileEntry, FileMetadata, GenreList, GenreSources, SearchResults, TrackMetadata,
};

mod walk;

/// English words under assertion: the locale lock, and English pinned —
/// the locale is process-wide, and the tests that switch it hold the
/// lock while they draw in another language.
fn english() -> std::sync::RwLockReadGuard<'static, ()> {
    let guard = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    rust_i18n::set_locale("en");
    guard
}

fn track(path: &str) -> Track {
    Track { filepath: path.to_string(), metadata: TrackMetadata::default() }
}

/// A queue row from the test server, for tests that build a `Queue` by hand.
fn item(path: &str) -> Queued {
    Queued { dj: None, origin: Origin { server: "http://host:3000".into(), peer: None }, track: track(path) }
}

#[test]
fn removing_the_only_track_while_it_plays_reports_it_was_current() {
    // The emptied-queue outcome has to count as removing the current row —
    // a one-track queue has nowhere else to point, and reporting false
    // here would leave playback running on a track no longer queued.
    let mut queue = Queue::default();
    queue.replace(vec![item("solo")]);
    queue.start(0);
    assert!(queue.remove(0), "the emptied queue took the playing row with it");
    assert_eq!(queue.current, None);
}

/// The source the app actually asked for. A status has to name it to be
/// about the track now playing, so tests cannot invent one.
fn played_url(effects: &[Effect]) -> String {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Audio(AudioCmd::Play { url, .. }) => Some(url.clone()),
            _ => None,
        })
        .expect("expected a play effect")
}

/// What the audio thread would send when the track those effects started
/// runs out. Built from the play rather than named by hand for the same
/// reason [`played_url`] exists: an event about a source nobody asked for
/// is one the app is entitled to ignore.
fn ended(effects: &[Effect]) -> Event {
    Event::TrackEnded { source: played_url(effects) }
}

fn failed(effects: &[Effect], error: &str) -> Event {
    Event::PlaybackFailed { source: played_url(effects), error: error.to_string() }
}

fn track_by(path: &str, artist: &str) -> Track {
    Track {
        filepath: path.to_string(),
        metadata: TrackMetadata { artist: Some(artist.to_string()), ..Default::default() },
    }
}

/// A session against a fully-featured server. Capabilities are set
/// explicitly because they change what the UI offers — a default (empty)
/// set would silently be testing the degraded path.
fn connected_app() -> App {
    let mut app = App::new(Some("http://host:3000".into()), Some("tok".into()), None);
    app.connected = true;
    app.capabilities = crate::api::types::Capabilities {
        discovery: true,
        discovery_path: true,
        discovery_p2p: false,
        federation_discovery: false,
        federation_browse: false,
        federation_direct: false,
        stats: true,
        discovery_taste: 0,
        discovery_p2p_peers: 0,
        discovery_plugins: false,
        uploads: true,
        mood_filters: false,
    };
    // What a real ping does on the way in: the Auto-DJ rows depend on it.
    app.dj_panel.rebuild(&app.dj, None, false);
    app
}

fn listing(path: &str, dirs: &[&str], files: &[&str]) -> DirListing {
    DirListing {
        path: path.to_string(),
        directories: dirs.iter().map(|d| DirEntry { name: (*d).to_string() }).collect(),
        files: files
            .iter()
            .map(|f| FileEntry {
                name: (*f).to_string(),
                kind: Some("mp3".into()),
                ..Default::default()
            })
            .collect(),
    }
}

/// A folder's listing, as the session's own server answers it now.
fn listed(app: &App, listing: DirListing) -> Event {
    app.listed(listing)
}

/// The ask for a folder, as the App makes it now.
fn folder_ask(app: &App, path: impl Into<String>) -> ApiCmd {
    ApiCmd::Browse { path: path.into(), generation: app.session_gen() }
}

/// `ask` fails, as the worker says it of one whose own answer cannot.
fn came_to_nothing(ask: ApiCmd) -> Event {
    Event::Failed { ask: Box::new(ask), why: "no answer".into() }
}

/// The folder at `path`, asked of the session's server, does not come.
fn folder_failed(app: &App, path: impl Into<String>) -> Event {
    came_to_nothing(folder_ask(app, path))
}

/// The list of `node`, asked of the session's server for `dest`, does not
/// come.
fn list_failed(app: &App, node: LibraryNode, dest: Tab) -> Event {
    came_to_nothing(ApiCmd::Library { node, dest, generation: app.session_gen() })
}

#[test]
fn listing_becomes_entries_with_qualified_paths() {
    let entries = entries_from_listing(&listing("/lib/Artist/", &["Album"], &["song.mp3"]), "");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0], Entry::Parent);
    assert!(matches!(&entries[1], Entry::Dir { path, .. } if path == "lib/Artist/Album"));
    assert!(
        matches!(&entries[2], Entry::Track { track, .. } if track.filepath == "lib/Artist/song.mp3")
    );
}

/// Connect for real, so the library list comes from a ping rather than
/// being poked into the field the browser reads.
fn app_with_libraries(vpaths: &[&str]) -> App {
    let mut app = connected_app();
    app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::new(crate::api::types::Ping {
            vpaths: vpaths.iter().map(|v| (*v).to_string()).collect(),
            ..Default::default()
        }),
    });
    app
}

#[test]
fn the_only_library_is_the_top_of_the_browser() {
    let mut app = app_with_libraries(&["library"]);
    app.path = "library".into();
    app.apply_event(listed(&app, listing("library", &["Artist"], &[])));

    // Nothing above it: the list of libraries would be this one row.
    assert!(!app.files.entries.contains(&Entry::Parent), "{:?}", app.files.entries);
    assert!(app.handle_action(Action::Back).is_empty(), "back asks for nothing");
    assert_eq!(app.path, "library", "and stays put");

    // A folder inside it still has its way back.
    app.handle_action(Action::Activate);
    assert_eq!(app.path, "library/Artist");
    app.apply_event(listed(&app, listing(
        "library/Artist",
        &["Album"],
        &[],
    )));
    assert!(app.files.entries.contains(&Entry::Parent));
    // No request: the trail already holds the listing we came through.
    assert!(app.handle_action(Action::Back).is_empty());
    assert_eq!(app.path, "library");
    assert!(!app.files.entries.contains(&Entry::Parent), "and the top has no way up");
}

#[test]
fn the_connected_line_reads_as_it_did_in_english() {
    // The e2e legs and the GUI smoke wait for the ping's "connected to";
    // the line went into the locale (2026-12-10) with English unchanged.
    let _english = english();
    for (vpaths, want) in [
        (&["music"][..], "connected to http://host:3000 (1 library)"),
        (&["music", "podcasts"][..], "connected to http://host:3000 (2 libraries)"),
        (&[][..], "connected to http://host:3000 (0 libraries)"),
    ] {
        let app = app_with_libraries(vpaths);
        assert_eq!(app.message.as_ref().map(|m| m.text.as_str()), Some(want));
    }
}

#[test]
fn the_connected_line_is_in_the_locale_with_its_count_in_the_locales_plural() {
    // The PR 108 tour's German, Polish, Russian and Japanese: the line
    // read "connected to … (2 li…" beside the locale's own words.
    let Some(code) = crate::setup::tests::in_own_process(&["de", "pl", "ru", "ja"]) else { return };
    let line = |vpaths: &[&str]| app_with_libraries(vpaths).message.map(|m| m.text).unwrap_or_default();
    let (one, two, five) = (line(&["a"]), line(&["a", "b"]), line(&["a", "b", "c", "d", "e"]));
    let want: [&str; 3] = match code {
        "de" => [
            "verbunden mit http://host:3000 (1 Bibliothek)",
            "verbunden mit http://host:3000 (2 Bibliotheken)",
            "verbunden mit http://host:3000 (5 Bibliotheken)",
        ],
        "pl" => [
            "połączono z http://host:3000 (1 biblioteka)",
            "połączono z http://host:3000 (2 biblioteki)",
            "połączono z http://host:3000 (5 bibliotek)",
        ],
        "ru" => [
            "подключено к http://host:3000 (1 библиотека)",
            "подключено к http://host:3000 (2 библиотеки)",
            "подключено к http://host:3000 (5 библиотек)",
        ],
        _ => [
            "http://host:3000 に接続しました（ライブラリ 1 件）",
            "http://host:3000 に接続しました（ライブラリ 2 件）",
            "http://host:3000 に接続しました（ライブラリ 5 件）",
        ],
    };
    assert_eq!([one.as_str(), two.as_str(), five.as_str()], want, "{code}");
}

#[test]
fn the_connected_lines_family_has_every_locales_forms() {
    // Read where the plural rule sends each count: Polish and Russian part
    // a dozen from twenty-two and twenty-one from eleven, and no locale
    // but English says the English words.
    let line = |count: u64, code: &str| {
        let key = format!("conn.connected_{}", plural_form_in(count, code));
        rust_i18n::t!(key.as_str(), server = "nas", count = count, locale = code).to_string()
    };
    for (count, pl, ru) in [
        (1, "1 biblioteka", "1 библиотека"),
        (4, "4 biblioteki", "4 библиотеки"),
        (12, "12 bibliotek", "12 библиотек"),
        (21, "21 bibliotek", "21 библиотека"),
        (22, "22 biblioteki", "22 библиотеки"),
        (111, "111 bibliotek", "111 библиотек"),
    ] {
        assert!(line(count, "pl").ends_with(&format!("({pl})")), "{}", line(count, "pl"));
        assert!(line(count, "ru").ends_with(&format!("({ru})")), "{}", line(count, "ru"));
    }
    for (code, _) in crate::setup::LANGS.iter().skip(1) {
        for count in [0, 1, 2, 5, 21] {
            let read = line(count, code);
            assert!(!read.contains("connected") && !read.contains("librar"), "{code}: {read}");
            assert!(read.contains("nas") && read.contains(&count.to_string()), "{code}: {read}");
        }
    }
}

#[test]
fn several_libraries_keep_the_list_of_them_reachable() {
    // With a choice to make, the top-level listing is worth going back to.
    let mut app = app_with_libraries(&["music", "podcasts"]);
    app.path = "music".into();
    app.apply_event(listed(&app, listing("music", &["Artist"], &[])));

    assert!(app.files.entries.contains(&Entry::Parent));
    assert_eq!(
        app.handle_action(Action::Back),
        vec![app.ask_folder(String::new())]
    );
}

fn type_filter(app: &mut App, text: &str) {
    app.handle_action(Action::StartFilter);
    for c in text.chars() {
        app.handle_action(Action::Input(c));
    }
}

fn labels(app: &App) -> Vec<&str> {
    app.pane().entries.iter().map(Entry::label).collect()
}

/// Open the Library tab's Playlists node and answer it with these names.
///
/// Playlists are a library node like any other now, so getting to them is
/// the same drill as getting to artists — which is the point of the move.
fn browsing_playlists(app: &mut App, names: &[&str]) {
    app.select_tab(1);
    let at = app
        .library
        .entries
        .iter()
        .position(|e| e.label() == "Playlists")
        .expect("the library menu offers playlists");
    app.library.state.select(Some(at));
    app.handle_action(Action::Activate);
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlists,
        dest: Tab::Library,
        data: LibraryData::Playlists(
            names
                .iter()
                .map(|name| crate::api::types::PlaylistSummary { name: (*name).to_string() })
                .collect(),
        ),
    });
}

#[test]
fn a_filter_narrows_the_list_without_losing_the_way_out() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing(
        "/lib/",
        &["Bassnectar", "Basshunter", "Portishead"],
        &["bass solo.mp3"],
    )));

    type_filter(&mut app, "BASS");
    // Case folds both ways, files and folders alike, and `..` is not a
    // result so it is never filtered away.
    assert_eq!(labels(&app), vec!["..", "Bassnectar", "Basshunter", "bass solo.mp3"]);
    assert_eq!(app.pane().counts(), (3, 4));

    // Narrowing further happens on the keystroke, with nothing to submit.
    app.handle_action(Action::Input('h'));
    assert_eq!(labels(&app), vec!["..", "Basshunter"]);

    // Backspacing widens again, from the list that was never thrown away.
    app.handle_action(Action::Backspace);
    assert_eq!(labels(&app).len(), 4);
}

#[test]
fn a_growing_filter_narrows_what_is_shown_and_ends_where_a_fresh_one_would() {
    // Performance audit #111: a key that only adds to the needle narrows
    // the rows on screen in place rather than rescanning (and re-cloning)
    // the whole list — and every step must show exactly what typing the
    // same text into an unfiltered list shows, in the same order.
    let names: Vec<String> = (0..400).map(|i| format!("{} Band {i}", ["Amber", "AMBIENT", "Bass", "Ämber"][i % 4])).collect();
    let dirs: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = |app: &App| labels(app).into_iter().map(str::to_string).collect::<Vec<_>>();
    let fresh = |text: &str| {
        let mut app = connected_app();
        app.apply_event(listed(&app, listing("/lib/", &dirs, &["amber solo.mp3"])));
        app.pane_mut().apply_filter(text.to_string());
        shown(&app)
    };
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &dirs, &["amber solo.mp3"])));
    type_filter(&mut app, "");
    for (typed, key) in [("a", 'a'), ("am", 'm'), ("amb", 'b'), ("amb ", ' '), ("amb b", 'b'), ("amb b1", '1')] {
        let rows = app.pane().entries.as_ptr();
        app.handle_action(Action::Input(key));
        assert_eq!(shown(&app), fresh(typed), "after {typed:?}");
        if typed.len() > 1 {
            assert_eq!(app.pane().entries.as_ptr(), rows, "{typed:?} narrowed the rows where they stand");
        }
    }
    assert_eq!(labels(&app)[0], "..", "the way out survives every step");
    assert_eq!(app.pane().counts().1, 401, "and nothing was lost behind the filter");

    // Widening — a Backspace, or an edit that is not a longer needle —
    // starts again from the whole list.
    app.handle_action(Action::Backspace);
    assert_eq!(shown(&app), fresh("amb b"));
    for _ in 0..3 {
        app.handle_action(Action::Backspace);
    }
    assert_eq!(shown(&app), fresh("am"));
    app.pane_mut().apply_filter("bass".into());
    assert_eq!(shown(&app), fresh("bass"));
    app.pane_mut().apply_filter(String::new());
    assert_eq!(labels(&app).len(), 402);
}

#[test]
fn a_filter_survives_being_typed_but_not_a_new_listing() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &["Alpha", "Beta"], &[])));

    type_filter(&mut app, "alp");
    app.handle_action(Action::Submit);
    assert!(!app.filtering, "the prompt closes");
    assert_eq!(app.pane().filter, "alp", "and what was typed stays");
    assert_eq!(labels(&app), vec!["..", "Alpha"]);

    // A different list is not the list the filter was typed against.
    app.handle_action(Action::Down); // onto Alpha, the only row it left
    app.handle_action(Action::Activate);
    app.apply_event(listed(&app, listing("/lib/Alpha/", &["One", "Two"], &[])));
    assert!(app.pane().filter.is_empty());
    assert_eq!(labels(&app), vec!["..", "One", "Two"]);
}

#[test]
fn escaping_a_filter_puts_the_whole_list_back() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &["Alpha", "Beta"], &[])));

    type_filter(&mut app, "alp");
    app.handle_action(Action::Cancel);
    assert!(!app.filtering);
    assert!(app.pane().filter.is_empty());
    assert_eq!(labels(&app), vec!["..", "Alpha", "Beta"]);

    // Backspacing past the start leaves too, having changed nothing.
    type_filter(&mut app, "");
    app.handle_action(Action::Backspace);
    assert!(!app.filtering);
    assert_eq!(labels(&app).len(), 3);
}

#[test]
fn the_column_behind_a_filtered_pick_holds_the_whole_folder() {
    // The filter found the row; the folder it was in is the context worth
    // keeping. Coming back out has nothing hidden and no filter left to
    // explain why.
    let mut app = connected_app();
    app.apply_event(listed(&app, listing(
        "/lib/",
        &["Alpha", "Beta", "Betamax"],
        &[],
    )));

    type_filter(&mut app, "betam");
    assert_eq!(labels(&app), vec!["..", "Betamax"]);
    app.handle_action(Action::Submit);
    app.handle_action(Action::Activate);
    assert_eq!(app.path, "lib/Betamax");

    let step = &app.files.trail[0];
    assert_eq!(
        step.entries.iter().map(Entry::label).collect::<Vec<_>>(),
        vec!["..", "Alpha", "Beta", "Betamax"]
    );
    assert_eq!(step.entries[step.chosen].label(), "Betamax", "marked where we went in");

    app.apply_event(listed(&app, listing("/lib/Betamax/", &["Tape"], &[])));
    app.handle_action(Action::Back);
    assert_eq!(labels(&app), vec!["..", "Alpha", "Beta", "Betamax"]);
    assert!(app.pane().filter.is_empty(), "and no filter came back with it");
}

#[test]
fn a_drill_moves_the_listing_into_its_column_rather_than_copying_it() {
    // Performance audit #112: every drill replaces the pane straight after
    // pushing its column, so the column takes the rows themselves — the
    // shown list, or the whole one behind a filter — not a copy of them.
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &["Alpha", "Beta", "Betamax"], &[])));
    let rows = app.files.entries.as_ptr();
    app.files.state.select(Some(2)); // Beta
    app.handle_action(Action::Activate);
    assert_eq!(app.files.trail[0].entries.as_ptr(), rows, "the rows moved into the column");
    assert_eq!(app.files.trail[0].chosen, 2);
    assert!(app.files.entries.is_empty() && app.files.loading, "the pane waits for its reply");

    app.apply_event(listed(&app, listing("/lib/Beta/", &["One", "Two", "Twelve"], &[])));
    type_filter(&mut app, "twe");
    app.handle_action(Action::Submit);
    let whole = app.files.unfiltered.as_ref().unwrap().as_ptr();
    app.handle_action(Action::Activate);
    assert_eq!(app.files.trail[1].entries.as_ptr(), whole, "the whole folder, not the filtered view");
    assert_eq!(app.files.trail[1].entries[app.files.trail[1].chosen].label(), "Twelve");
    assert!(app.files.filter.is_empty() && app.files.unfiltered.is_none());

    // Back walks out through both, with nothing hidden.
    app.apply_event(listed(&app, listing("/lib/Beta/Twelve/", &[], &["x.mp3"])));
    app.handle_action(Action::Back);
    assert_eq!(labels(&app), vec!["..", "One", "Two", "Twelve"]);
    app.handle_action(Action::Back);
    assert_eq!(labels(&app), vec!["..", "Alpha", "Beta", "Betamax"]);
}

#[test]
fn every_tab_filters_its_own_list() {
    use crate::tui::worker::{LibraryData, LibraryNode};
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &["Alpha", "Beta"], &[])));
    type_filter(&mut app, "alp");
    app.handle_action(Action::Submit);

    app.select_tab(1);
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Root,
        data: LibraryData::Artists(vec!["Bassnectar".into(), "Portishead".into()]),
    });
    assert!(app.pane().filter.is_empty(), "a tab does not inherit another's filter");
    type_filter(&mut app, "port");
    app.handle_action(Action::Submit);
    assert_eq!(labels(&app), vec!["..", "Portishead"]);

    app.select_tab(0);
    assert_eq!(app.pane().filter, "alp", "and keeps its own when you come back");
    assert_eq!(labels(&app), vec!["..", "Alpha"]);
}

#[test]
fn root_listing_has_no_parent_entry() {
    let entries = entries_from_listing(&listing("/", &["lib"], &[]), "");
    assert_eq!(entries.len(), 1);
    assert!(matches!(&entries[0], Entry::Dir { .. }));
}

#[test]
fn navigating_into_and_back_out_of_directories() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/", &["lib"], &[])));

    let effects = app.handle_action(Action::Activate);
    assert_eq!(effects, vec![app.ask_folder("lib".into())]);
    assert_eq!(app.path, "lib");

    app.apply_event(listed(&app, listing("/lib/", &["Artist"], &[])));
    app.handle_action(Action::Down); // onto "Artist"
    let effects = app.handle_action(Action::Activate);
    assert_eq!(effects, vec![app.ask_folder("lib/Artist".into())]);

    // Back up one level. The listing is already in hand, so this costs
    // nothing and lands on the row we came through rather than the top.
    let effects = app.handle_action(Action::Back);
    assert!(effects.is_empty(), "going back asks the server for nothing");
    assert_eq!(app.path, "lib");
    assert_eq!(app.files.entries.len(), 2, "'..' and Artist, restored");
    assert_eq!(app.files.state.selected(), Some(1), "back on Artist");

    let effects = app.handle_action(Action::Back);
    assert!(effects.is_empty());
    assert_eq!(app.path, "");
    // At the root there is nowhere further up.
    assert!(app.handle_action(Action::Back).is_empty());
}

#[test]
fn a_listing_for_a_folder_already_left_does_not_teleport_the_view() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &["Alpha", "Beta"], &[])));

    // Into Alpha on a slow link, and straight back out before it answers.
    app.handle_action(Action::Activate);
    assert_eq!(app.path, "lib/Alpha");
    app.handle_action(Action::Back);
    assert_eq!(app.path, "lib");

    // Alpha answers now. It used to be applied whatever had happened in
    // the meantime, putting its rows and its path back on a screen the
    // user had left — and the trail beside them still described the way
    // out of lib, so the two disagreed with nothing to settle it.
    app.apply_event(listed(&app, listing("/lib/Alpha/", &["One", "Two"], &[])));
    assert_eq!(app.path, "lib");
    assert_eq!(labels(&app), vec!["..", "Alpha", "Beta"]);
}

#[test]
fn the_listing_that_opens_the_browser_is_taken_whatever_it_says() {
    // `~` is a question only the server can answer, and a remembered path
    // is a hope about how it spells things. Either way the first listing
    // is the one that says where we are, and there is nothing on screen
    // yet for it to overwrite.
    let mut app = connected_app();
    app.path = "music/Artist".into();
    app.apply_event(listed(&app, listing("/library/", &["Alpha"], &[])));
    assert_eq!(app.path, "library");

    // And only the first: from here on the rule is the ordinary one.
    app.apply_event(listed(&app, listing("/elsewhere/", &["Beta"], &[])));
    assert_eq!(app.path, "library");
    assert_eq!(labels(&app), vec!["..", "Alpha"]);
}

#[test]
fn enter_on_a_track_queues_the_directory_and_starts_there() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing(
        "/lib/",
        &["sub"],
        &["a.mp3", "b.mp3", "c.mp3"],
    )));

    // Rows: [.., sub, a, b, c]. The cursor starts on "sub", not on "..".
    assert_eq!(app.files.state.selected(), Some(1));
    for _ in 0..2 {
        app.handle_action(Action::Down); // onto "b"
    }
    let effects = app.handle_action(Action::Activate);

    assert_eq!(app.queue.items.len(), 3, "only playable rows are queued");
    assert_eq!(app.queue.current, Some(1), "playback starts at the selected track");
    match &effects[0] {
        Effect::Audio(AudioCmd::Play { url, .. }) => {
            assert_eq!(url, "http://host:3000/media/lib/b.mp3?token=tok");
        }
        other => panic!("expected a play effect, got {other:?}"),
    }
}

#[test]
fn an_end_from_the_track_left_behind_does_not_walk_the_queue_on() {
    // The audio thread notices an end by polling, so an end and a skip
    // can cross in the post. Taking one for the other costs the user the
    // track they just chose: it is passed over without a note played.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b"), track("c")]);
    let first = app.handle_action(Action::PlayPause);
    app.handle_action(Action::NextTrack);
    assert_eq!(app.queue.current, Some(1));

    let effects = app.apply_event(ended(&first));
    assert!(effects.is_empty(), "nothing is asked of the audio thread");
    assert_eq!(app.queue.current, Some(1), "b is still what we are on, not c");
}

#[test]
fn queue_advances_on_track_end_and_stops_at_the_end() {
    let mut app = connected_app();
    app.replace_queue(vec![track("lib/a.mp3"), track("lib/b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);

    let effects = app.apply_event(ended(&effects));
    assert_eq!(app.queue.current, Some(1));
    assert!(matches!(effects[0], Effect::Audio(AudioCmd::Play { .. })));

    // End of the last track with repeat off: stop, don't wrap.
    let effects = app.apply_event(ended(&effects));
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.queue.current, None);
    assert!(app.now_playing.is_none());
}

#[test]
fn a_shuffled_queue_still_ends_when_repeat_is_off() {
    // Shuffle has no position to run out of, so the end has to be
    // counted: it used to draw another track forever while the
    // indicator said repeat was off.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b"), track("c")]);
    app.queue.shuffle = true;

    let mut effects = app.handle_action(Action::PlayPause);
    for started in 1..3 {
        effects = app.apply_event(ended(&effects));
        assert!(
            matches!(effects.first(), Some(Effect::Audio(AudioCmd::Play { .. }))),
            "track {started} ended, the pass goes on"
        );
    }
    let effects = app.apply_event(ended(&effects));
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)], "three starts was the pass");
    assert_eq!(app.queue.current, None);

    // Stopped is not stuck: the engine reports idle, and space deals a
    // fresh pass rather than the queue being spent for good.
    app.apply_event(Event::Status(PlayerStatus::default()));
    let effects = app.handle_action(Action::PlayPause);
    assert!(matches!(effects.first(), Some(Effect::Audio(AudioCmd::Play { .. }))));
    let effects = app.apply_event(ended(&effects));
    assert!(
        matches!(effects.first(), Some(Effect::Audio(AudioCmd::Play { .. }))),
        "the new pass is not billed for the old one's plays"
    );
}

#[test]
fn jump_to_playing_hands_the_queue_the_cursor() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::PlayPause);

    app.handle_action(Action::JumpToPlaying);
    assert_eq!(app.focus, Focus::Queue);
    assert_eq!(app.queue.state.selected(), app.queue.current);
}

#[test]
fn jump_to_playing_in_the_fullscreen_view_turns_to_the_queue_tab() {
    // The full-screen view keeps its queue on a tab, where focus means
    // nothing — and a focus quietly parked on the queue would leave the
    // browser screen driving the hidden column after `0` back.
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::PlayPause);
    app.fullscreen = !app.fullscreen;
    app.now_tab = NowTab::Visualizer;

    app.handle_action(Action::JumpToPlaying);
    assert_eq!(app.now_tab(), NowTab::Queue, "the tab with the cursor comes up");
    assert_eq!(app.focus, Focus::Browser, "the other screen's focus is left alone");
}

#[test]
fn escape_with_nothing_to_call_off_does_not_swallow_the_next_one() {
    // Esc with nothing up used to open the key list — a flag only the
    // terminal player drew, and whose next Esc closed it and did nothing
    // else, a pick armed in between included.
    let mut app = connected_app();
    assert!(app.handle_action(Action::Cancel).is_empty(), "nothing to call off is nothing");
    app.capture = Some(Capture::TasteSeed);
    app.handle_action(Action::Cancel);
    assert!(app.capture.is_none(), "the next Esc calls the pick off");
}

/// Put the cursor on the Auto-DJ tab of the full-screen view, which is the
/// only place its settings are edited now.
fn on_the_dj_tab(app: &mut App) {
    app.fullscreen = !app.fullscreen;
    while app.now_tab() != NowTab::AutoDj {
        app.handle_action(Action::NowTabNext);
    }
}

/// Index of the Sonic Path tab among the visible ones.
fn sonic_tab(app: &App) -> usize {
    app.tabs().iter().position(|t| *t == Tab::SonicPath).expect("sonic path is available")
}

#[test]
fn the_track_coming_up_never_wears_the_state_of_the_one_that_ended() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    let effects = app.handle_action(Action::PlayPause);
    let first = played_url(&effects);
    app.apply_event(Event::Status(PlayerStatus {
        source: first.clone(),
        playing: true,
        position: 174.0,
        duration: 174.0,
        ..Default::default()
    }));
    assert!(app.status.playing);

    // It runs out and the queue moves on. Nothing is sounding yet, and
    // saying so under the next track's name is what read as the player
    // stopping between every song.
    let effects = app.apply_event(Event::TrackEnded { source: first.clone() });
    assert_eq!(app.queue.current, Some(1));
    assert!(app.is_starting());
    assert_eq!(app.status.position, 0.0, "the old position does not carry over");

    // The poll that comes next is the engine still describing the track
    // that ended -- an empty source, because it cleared it.
    app.apply_event(Event::Status(PlayerStatus::default()));
    assert!(app.is_starting(), "a status about nothing is not the answer");
    assert_eq!(app.status.source, played_url(&effects));

    // The answer names what was asked for.
    app.apply_event(Event::Status(PlayerStatus {
        source: played_url(&effects),
        playing: true,
        ..Default::default()
    }));
    assert!(!app.is_starting());
    assert!(app.status.playing);
}

#[test]
fn a_length_already_known_is_shown_before_the_engine_confirms_it() {
    // The bar had no total until the first status came back, so a track
    // whose length the library already told us started out as `--:--`.
    let mut app = connected_app();
    let mut long = track("a");
    long.metadata.duration = Some(221.0);
    app.replace_queue(vec![long]);
    app.handle_action(Action::PlayPause);
    assert_eq!(app.status.duration, 221.0);
}

#[test]
fn repeat_all_wraps_but_repeat_one_only_traps_automatic_advance() {
    let mut queue = Queue {
        items: vec![item("a"), item("b")],
        current: Some(1),
        ..Default::default()
    };

    assert_eq!(queue.next_index(false), None);
    queue.repeat = Repeat::All;
    assert_eq!(queue.next_index(false), Some(0));

    queue.repeat = Repeat::One;
    queue.current = Some(0);
    assert_eq!(queue.next_index(false), Some(0), "auto-advance repeats the track");
    assert_eq!(queue.next_index(true), Some(1), "a manual skip escapes repeat-one");
}

#[test]
fn previous_restarts_the_track_when_past_the_grace_window() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.play_index(1);

    app.status.position = 10.0;
    assert_eq!(
        app.handle_action(Action::PrevTrack),
        vec![Effect::Audio(AudioCmd::Seek(0.0))]
    );

    app.status.position = 1.0;
    app.handle_action(Action::PrevTrack);
    assert_eq!(app.queue.current, Some(0));
}

#[test]
fn previous_counts_from_a_restart_still_in_flight() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.play_index(1);
    app.status.position = 120.0;
    assert_eq!(app.handle_action(Action::PrevTrack), vec![Effect::Audio(AudioCmd::Seek(0.0))]);
    // The restart waits on the network, so the status still says two
    // minutes in when the second press comes. It goes back a track, as it
    // would once the restart had landed, instead of restarting again.
    app.handle_action(Action::PrevTrack);
    assert_eq!(app.queue.current, Some(0));
}

#[test]
fn removing_the_playing_track_stops_playback() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b"), track("c")]);
    app.play_index(1);
    app.focus = Focus::Queue;
    app.queue.state.select(Some(1));

    let effects = app.handle_action(Action::RemoveFromQueue);
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.queue.items.len(), 2);
    assert_eq!(app.queue.current, None);
}

#[test]
fn removing_an_earlier_track_keeps_the_current_one_playing() {
    let mut queue = Queue {
        items: vec![item("a"), item("b"), item("c")],
        current: Some(2),
        ..Default::default()
    };
    assert!(!queue.remove(0));
    assert_eq!(queue.current, Some(1), "index follows the still-playing track");
}

#[test]
fn adding_to_an_empty_idle_queue_starts_playback() {
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &[], &["a.mp3"])));
    let effects = app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.len(), 1);
    assert!(matches!(effects[0], Effect::Audio(AudioCmd::Play { .. })));

    // A second add while something is loaded just queues.
    app.status.source = "http://host/media/lib/a.mp3".into();
    let effects = app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.len(), 2);
    assert!(effects.is_empty());
}

/// The queue verbs act on a row the full-screen view shows, and on nothing
/// where it shows none: on any tab but Similar, and on Similar while it
/// looks. They reached past the view to the browser, so `a` over the lyrics
/// queued whatever song Files' cursor had been left on. Similar's own row
/// is queued still, and the browser's once the view is down.
#[test]
fn a_verb_in_the_full_screen_view_queues_no_song_out_of_sight() {
    let mut app = connected_app();
    browsing(&mut app, &["hidden"], 0);
    let mut playing = track("playing");
    playing.metadata.has_lyrics = true;
    app.replace_queue(vec![playing]);
    app.play_index(0);
    app.fullscreen = true;
    for tab in NOW_TABS {
        app.now_tab = tab;
        assert_eq!(app.now_tab(), tab, "this song and this server have the tab");
        // `a` twice: the first press on Similar is what sends it looking.
        for verb in [Action::AddToQueue, Action::AddToQueue, Action::AddNext, Action::PlayNow] {
            app.handle_action(verb.clone());
            let queued: Vec<&str> = app.queue.items.iter().map(|row| row.filepath.as_str()).collect();
            assert_eq!(queued, ["playing"], "{verb:?} on {tab:?}");
        }
    }

    app.now_tab = NowTab::Discover;
    assert!(app.now_discover.as_ref().is_some_and(|shown| shown.pending), "it was still looking");
    let generation = app.session_gen();
    app.apply_event(Event::Discover { tracks: vec![near("near", 0.9)], note: None, seed: "playing".into(), generation });
    app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.last().unwrap().filepath, "near", "the row in hand");
    app.fullscreen = false;
    app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.last().unwrap().filepath, "hidden", "in sight again");
}

#[test]
fn a_failed_browse_takes_its_column_back_with_it() {
    let mut app = connected_app();
    app.path = String::new();
    let listing = || {
        vec![
            Entry::Dir { label: "Air/".into(), path: "library/Air".into() },
            Entry::Dir { label: "Boukmanflow/".into(), path: "library/Boukmanflow".into() },
        ]
    };
    // Three rounds of the reported gesture: click a folder, watch the
    // tunnel eat the request. Before the undo, every round stacked
    // another copy of this listing on the trail — unclosable at the root.
    for _ in 0..3 {
        app.files.set(listing());
        app.files.state.select(Some(0));
        let effects = app.handle_action(Action::Activate);
        assert!(
            effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Browse { path, .. }) if path == "library/Air")),
            "the click asks the server"
        );
        assert_eq!(app.path, "library/Air");
        assert_eq!(app.files.trail.len(), 1, "one column pushed on the way in");

        assert!(app.files.entries.is_empty() && app.files.loading, "waiting, not showing stale rows");

        app.apply_event(folder_failed(&app, "library/Air"));
        assert_eq!(app.path, "", "the failed browse walks its path back");
        assert!(app.files.trail.is_empty(), "and takes its column with it");
        // The rows come back off that column: the way in emptied the pane so
        // the wait could spin, and an error must not leave it looking empty.
        assert_eq!(app.files.entries, listing(), "the folder we are standing in is back");
        assert_eq!(app.files.state.selected(), Some(0), "on the row that was clicked");
        assert!(!app.files.loading);
    }
    // A listing that does answer keeps its navigation.
    app.files.set(listing());
    app.files.state.select(Some(0));
    app.handle_action(Action::Activate);
    app.apply_event(listed(&app, crate::api::types::DirListing {
        path: "/library/Air/".into(),
        directories: Vec::new(),
        files: Vec::new(),
    }));
    assert_eq!(app.path, "library/Air");
    // An unrelated error later must not undo a browse that already landed.
    app.apply_event(Event::Error("art fetch failed".into()));
    assert_eq!(app.path, "library/Air");
}

/// Every waveform request in these effects, by filepath.
fn waveforms_asked(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Waveform { filepath, .. }) => Some(filepath.clone()),
            _ => None,
        })
        .collect()
}

/// A song of the test server's, as its shape is filed.
fn here(path: &str) -> SeedKey {
    SeedKey::new(&item(path).origin, path)
}

/// The answer to the ask for its shape.
fn shape_of(path: &str, bars: Option<Vec<u8>>, settled: bool) -> Event {
    Event::Waveform { filepath: path.into(), origin: item(path).origin, bars, settled }
}

#[test]
fn a_waveform_is_asked_for_once_per_track() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);

    let effects = app.handle_action(Action::PlayPause);
    assert!(waveforms_asked(&effects).contains(&"a".to_string()), "the shape of what started");

    // Asking again for the same track costs nothing: the placeholder the
    // first ask left is what stops it, exactly as it does for art.
    let effects = app.play_index(0);
    assert!(waveforms_asked(&effects).is_empty(), "{effects:?}");

    app.apply_event(shape_of("a", Some(vec![7; 800]), true));
    assert_eq!(app.waveforms.get(&here("a")).unwrap().as_ref().unwrap().len(), 800);

    // And a server with nothing to give is remembered just as firmly — a
    // track with no shape must not be re-asked on every replay.
    app.apply_event(shape_of("a", None, true));
    assert!(app.waveforms.get(&here("a")).unwrap().is_none());
    assert!(waveforms_asked(&app.play_index(0)).is_empty());
}

#[test]
fn a_shape_nobody_answered_for_is_asked_for_again() {
    // The endpoint's own documentation says the first call can take as long
    // as ffmpeg takes. A request that falls over is the likeliest outcome
    // for exactly the track that most needs one — so it must leave the slot
    // free, or one bad moment is the last word on that track all session.
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    assert!(waveforms_asked(&app.handle_action(Action::PlayPause)).contains(&"a".to_string()));

    app.apply_event(shape_of("a", None, false));
    assert!(!app.waveforms.contains_key(&here("a")), "nothing was learned, so nothing is remembered");
    assert!(
        waveforms_asked(&app.play_index(0)).contains(&"a".to_string()),
        "and playing it again asks again"
    );

    // A settled "no shape" still stops the asking — the two must not have
    // been collapsed the other way round either.
    app.apply_event(shape_of("a", None, true));
    assert!(waveforms_asked(&app.play_index(0)).is_empty());
}

#[test]
fn the_next_tracks_waveform_is_fetched_before_it_plays() {
    // Generating one costs an ffmpeg decode — up to half a minute — so a
    // shape asked for when the track starts can arrive well into it. The
    // announcement machinery already worked out what is coming, for the
    // crossfade; this rides along with it.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);

    let effects = app.handle_action(Action::PlayPause);
    let asked = waveforms_asked(&effects);
    assert!(asked.contains(&"a".to_string()), "what is playing: {asked:?}");
    assert!(asked.contains(&"b".to_string()), "and what is coming: {asked:?}");

    // It lands while the first track is still on, and is waiting when the
    // second starts — which is the whole point.
    app.apply_event(shape_of("b", Some(vec![9; 800]), true));
    let effects = app.handle_action(Action::NextTrack);
    assert!(waveforms_asked(&effects).is_empty(), "already in hand: {effects:?}");
    assert!(app.waveforms.get(&here("b")).unwrap().is_some());
}

#[test]
fn a_queue_edit_moves_the_prefetch_with_it() {
    // The prefetch reads the announcement, so it has to follow one: a queue
    // edit that changes what comes next changes which shape is worth having.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::PlayPause);
    assert!(app.waveforms.contains_key(&here("b")));

    // Drop 'b' and put 'c' in its place.
    app.queue.state.select(Some(1));
    app.focus = Focus::Queue;
    app.handle_action(Action::RemoveFromQueue);
    app.push_queue(track("c"));
    let effects = app.handle_action(Action::JumpToPlaying);
    assert!(waveforms_asked(&effects).contains(&"c".to_string()), "{effects:?}");
}

/// Two servers with a song under one path: the second played in the first
/// one's shape, and was never asked for its own.
#[test]
fn a_waveform_belongs_to_its_server() {
    let mut app = connected_app();
    app.servers.push(KnownServer { id: OFFICE.into(), token: Some("ot".into()), ..faraway() });
    app.push_queue(track("music/a.mp3"));
    app.queue.push(at(OFFICE, "music/a.mp3"));
    let effects = app.handle_action(Action::PlayPause);
    assert_eq!(waveforms_asked(&effects), ["music/a.mp3", "music/a.mp3"], "each server for its own");
    app.apply_event(shape_of("music/a.mp3", Some(vec![1; 800]), true));
    assert_eq!(app.playing_shape(), Some([1; 800].as_slice()));

    app.handle_action(Action::NextTrack);
    assert_eq!(app.playing_shape(), None, "a plain bar until office says");
    let office = |bars: Option<Vec<u8>>, settled: bool| Event::Waveform {
        filepath: "music/a.mp3".into(),
        origin: at(OFFICE, "music/a.mp3").origin,
        bars,
        settled,
    };
    // One that went unanswered gives back its own slot alone.
    app.apply_event(office(None, false));
    assert!(app.waveforms.get(&here("music/a.mp3")).is_some_and(Option::is_some));
    app.apply_event(office(Some(vec![2; 800]), true));
    assert_eq!(app.playing_shape(), Some([2; 800].as_slice()));
    // And the first one's again, late, is not taken for it.
    app.apply_event(shape_of("music/a.mp3", Some(vec![3; 800]), true));
    assert_eq!(app.playing_shape(), Some([2; 800].as_slice()));
}

/// A song played while its server is on its way: the ask went to the client
/// of the server left, where the new one does not answer, and what came was
/// filed as the new one's. A connected server's songs are asked of it by its
/// address as well, but where that is a port its tunnel has left: another may
/// have it next, and the session's token with it.
#[test]
fn a_shape_is_asked_of_no_other_server() {
    let by_address = |effects: &[Effect], server: &str| {
        let asked = |e: &Effect| matches!(e, Effect::Api(ApiCmd::Waveform { reach: Some(reach), .. }) if reach.base == server);
        assert!(effects.iter().any(asked), "of {server}, by its address: {effects:?}");
    };
    let mut app = connected_app();
    app.push_queue(track("music/a.mp3"));
    by_address(&app.play_index(0), "http://host:3000");

    let mut app = connected_app();
    app.queue.push(at(OFFICE, "music/a.mp3"));
    app.adopt_server(office_session(), None);
    by_address(&app.play_index(0), OFFICE);
    // One that has no address yet is asked for nothing.
    app.waveforms.clear();
    app.session.server.clear();
    assert!(app.fetch_waveform("music/a.mp3", &at(OFFICE, "music/a.mp3").origin).is_none());

    let mut app = connected_app();
    let (left, now) = ("http://127.0.0.1:4242", "http://127.0.0.1:5151");
    let (token, tunnel_code) = (Some("t".into()), Some("mstr1:far".into()));
    app.session = Session { server: left.into(), server_id: FARAWAY.into(), token, tunnel_code, ..Default::default() };
    app.tunnels.insert(FARAWAY.into(), tunnel_up(now));
    let row = at(FARAWAY, "music/a.mp3").origin;
    assert!(app.fetch_waveform("music/a.mp3", &row).is_none());
    app.session.server = now.into();
    by_address(&Vec::from_iter(app.fetch_waveform("music/a.mp3", &row)), now);
}

/// A server given another address while its song plays keeps the shape under
/// the playhead. One still out, whose answer goes by the old name, is asked
/// for again, the playing song's too: a song's start alone asked for that,
/// and its bar stayed plain to the end.
#[test]
fn a_server_given_another_address_keeps_its_shapes() {
    const MOVED: &str = "http://host.lan:3000";
    for landed in [true, false] {
        let mut app = connected_app();
        app.replace_queue(vec![track("a"), track("b")]);
        app.handle_action(Action::PlayPause);
        if landed {
            app.apply_event(shape_of("a", Some(vec![1; 800]), true));
        }
        app.rename_server("http://host:3000", MOVED);
        let shape = [1; 800];
        assert_eq!(app.playing_shape(), landed.then_some(shape.as_slice()));
        let kept: &[SeedKey] = &[SeedKey::new(&at(MOVED, "a").origin, "a")];
        assert_eq!(app.waveform_order, if landed { kept } else { &[] });
        let asked = waveforms_asked(&app.apply_event(Event::PlaylistNames { seq: 0, names: None }));
        assert_eq!(asked, if landed { vec!["b"] } else { vec!["a", "b"] });
        let anew = Event::Waveform { filepath: "a".into(), origin: at(MOVED, "a").origin, bars: Some(vec![1; 800]), settled: true };
        app.apply_event(anew);
        assert_eq!(app.playing_shape(), Some(shape.as_slice()));
    }
}

#[test]
fn opening_a_folder_spins_instead_of_showing_the_one_you_left() {
    // Reported live: a folder opened and its parent's rows stayed on screen
    // for a beat while the listing was out — with the trail column beside
    // them already moved on, so it read as a folder that opened into itself.
    // Every other tab's drill-in cleared; the file browser was the one that
    // did not.
    let mut app = connected_app();
    app.path = "library".into();
    app.files.set(vec![
        Entry::Dir { label: "Air".into(), path: "library/Air".into() },
        Entry::Track { label: "loose.mp3".into(), track: Box::new(track("library/loose.mp3")) },
    ]);
    app.files.state.select(Some(0));

    app.handle_action(Action::Activate);
    assert!(app.files.entries.is_empty(), "the folder you left is not the folder you opened");
    assert!(app.files.loading, "and the wait says so");


    app.apply_event(listed(&app, listing("library/Air", &[], &["a.mp3"])));
    assert!(!app.files.loading);
    assert_eq!(app.files.entries.len(), 2, "'..' and the track");
}

/// A neighbour as the server sends one: a path and how close it is.
fn near(path: &str, similarity: f64) -> crate::api::types::SimilarTrack {
    crate::api::types::SimilarTrack {
        filepath: path.to_string(),
        similarity,
        metadata: TrackMetadata::default(),
    }
}

/// Put the cursor on the full-screen view's Discover tab.
fn on_the_now_discover_tab(app: &mut App) {
    app.fullscreen = !app.fullscreen;
    while app.now_tab() != NowTab::Discover {
        app.handle_action(Action::NowTabNext);
    }
}

#[test]
fn the_full_screen_panel_still_just_follows_the_speakers() {
    // It is glanced at while a track plays, so it steers itself: no seed to
    // choose, no menu, one question re-asked when the answer would change.
    let mut app = connected_app();
    app.replace_queue(vec![track("first"), track("second")]);
    app.play_index(0);
    assert!(app.now_discover.is_none(), "nothing until the tab is looked at");

    on_the_now_discover_tab(&mut app);
    assert_eq!(app.now_discover.as_ref().unwrap().seed, "first");

    app.apply_event(Event::Discover {
        tracks: vec![near("near-one", 0.94), near("near-two", 0.9)],
        note: None,
        seed: "first".into(),
        generation: app.session_gen(),
    });
    assert_eq!(app.now_discover.as_ref().unwrap().tracks.len(), 2);

    // `a` queues the row under the cursor rather than reaching past the
    // panel to whatever the hidden browser had selected; Enter plays it.
    app.handle_action(Action::Down);
    app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.last().unwrap().filepath, "near-two");

    // The track changing re-aims it, and the old answer is dropped.
    app.handle_action(Action::NextTrack);
    assert_eq!(app.now_discover.as_ref().unwrap().seed, "second");
    app.apply_event(Event::Discover {
        tracks: vec![near("stale", 0.5)],
        note: None,
        seed: "first".into(),
        generation: app.session_gen(),
    });
    assert!(app.now_discover.as_ref().unwrap().tracks.is_empty());
    assert!(app.now_discover.as_ref().unwrap().pending);
}

/// The songs whose neighbours these effects ask for.
fn looks_asked(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Discover { seed, .. }) => Some(seed.filepath.clone()),
            _ => None,
        })
        .collect()
}

/// The Similar tab opened by its number, and what that asks.
fn open_similar(app: &mut App) -> Vec<String> {
    app.fullscreen = true;
    let at = app.now_tabs().iter().position(|tab| *tab == NowTab::Discover).expect("the tab stands");
    looks_asked(&app.handle_action(Action::SelectNowTab(at)))
}

/// A look for `seed`'s neighbours that found nobody to answer it.
fn look_lost(app: &App, seed: &str) -> Event {
    Event::DiscoverFailed { seed: seed.into(), generation: app.session_gen(), why: "could not reach server".into() }
}

/// Row `index` started, with what the shell's funnel adds to it.
fn play_settled(app: &mut App, index: usize) -> Vec<Effect> {
    let effects = app.play_index(index);
    app.settle(effects)
}

/// Office answers, and it can say what is similar.
fn office_with_similar() -> Event {
    let ping = crate::api::types::Ping { vpaths: vec!["music".into()], discovery: true, ..Default::default() };
    Event::Connected {
        server: OFFICE.into(),
        id: OFFICE.into(),
        username: None,
        token: Some("ot".into()),
        ping: Box::new(ping),
    }
}

/// Similar opened while the server was down said so and never asked again,
/// not when the server was back and the tab was opened anew: the failed look
/// went on standing for the answer. And asked again on the spot, it would be
/// asked for after every event, for as long as the server is down.
#[test]
fn a_look_that_failed_is_asked_again_when_the_tab_is_opened_again_and_not_before() {
    let mut app = connected_app();
    app.replace_queue(vec![track("first"), track("second")]);
    app.play_index(0);
    assert_eq!(open_similar(&mut app), ["first"]);

    let lost = look_lost(&app, "first");
    assert!(looks_asked(&app.apply_event(lost)).is_empty());
    let shown = app.now_discover.as_ref().unwrap();
    assert_eq!((shown.pending, shown.failed, shown.note.as_deref()), (false, true, Some(LOOK_LOST)));
    assert!(app.message.as_ref().is_some_and(|m| m.text == "could not reach server"), "{:?}", app.message);
    for _ in 0..3 {
        assert!(looks_asked(&app.apply_event(Event::PlaylistNames { seq: 0, names: None })).is_empty());
        assert!(looks_asked(&app.handle_action(Action::Down)).is_empty());
    }

    app.handle_action(Action::SelectNowTab(0));
    assert_eq!(open_similar(&mut app), ["first"], "opened again");
    assert!(app.now_discover.as_ref().unwrap().pending);
    assert!(looks_asked(&app.apply_event(Event::PlaylistNames { seq: 0, names: None })).is_empty(), "once");

    // The server's own "nothing close" is an answer, and is kept.
    app.apply_event(Event::Discover {
        tracks: Vec::new(),
        note: Some("nothing in your library sounds like this".into()),
        seed: "first".into(),
        generation: app.session_gen(),
    });
    app.handle_action(Action::SelectNowTab(0));
    assert!(open_similar(&mut app).is_empty(), "it has been answered");

    // Another song is another question, wherever the last one ended.
    assert_eq!(looks_asked(&app.handle_action(Action::NextTrack)), ["second"]);
    let lost = look_lost(&app, "second");
    app.apply_event(lost);
    assert_eq!(looks_asked(&play_settled(&mut app, 0)), ["first"]);
}

/// Any ask's failure ended the look too, and so did a 401 to another
/// server's token: the tab said that the look had not come back, with its
/// answer on the way.
#[test]
fn only_its_own_failure_ends_a_look() {
    let looking = || {
        let mut app = connected_app();
        app.replace_queue(vec![track("first")]);
        app.play_index(0);
        assert_eq!(open_similar(&mut app), ["first"]);
        app
    };
    let mut app = looking();
    for other in [Event::Error("couldn't rename Road: gone".into()), refused_to("another server's"), look_lost(&app, "second")] {
        app.apply_event(other);
        assert!(app.now_discover.as_ref().unwrap().pending, "still out");
    }
    // One to the session's own, which it was asked with, is its end; and to
    // the one it was asked with, where the session has a newer one by now.
    for renewed in [false, true] {
        let mut app = looking();
        if renewed {
            app.session.token = Some("newer".into());
        }
        app.apply_event(refused_to("tok"));
        assert!(app.now_discover.as_ref().unwrap().failed, "renewed: {renewed}");
    }
}

/// A server was switched to with Similar open: the last one's neighbours
/// stayed under the song, and a song the two servers have by one path took
/// the last one's answer for its own. Neither server is asked about a song
/// of the other.
#[test]
fn similar_songs_belong_to_the_server_they_were_asked_of() {
    let mut app = connected_app();
    app.push_queue(track("music/a.mp3"));
    app.queue.push(at(OFFICE, "music/a.mp3"));
    app.play_index(0);
    assert_eq!(open_similar(&mut app), ["music/a.mp3"]);
    let left = app.session_gen();
    let answer = |of: &str, generation: u64| Event::Discover {
        tracks: vec![near(of, 0.9)],
        note: None,
        seed: "music/a.mp3".into(),
        generation,
    };
    app.apply_event(answer("music/theirs.mp3", left));
    assert_eq!(app.now_discover.as_ref().unwrap().tracks.len(), 1);

    app.adopt_server(office_session(), None);
    assert!(app.now_discover.is_none(), "the last server's songs went with it");
    let effects = app.apply_event(office_with_similar());
    assert!(app.playing_elsewhere() && app.on_now_discover());
    assert!(looks_asked(&effects).is_empty() && app.now_discover.is_none(), "office does not know that song");

    // Its own of the same path it is asked about, and the late answer of the
    // server left is not taken for its.
    assert_eq!(looks_asked(&app.handle_action(Action::NextTrack)), ["music/a.mp3"]);
    app.apply_event(answer("music/theirs.mp3", left));
    app.apply_event(Event::DiscoverFailed { seed: "music/a.mp3".into(), generation: left, why: "gone".into() });
    let shown = app.now_discover.as_ref().unwrap();
    assert!(shown.pending && shown.tracks.is_empty(), "{shown:?}");
    app.apply_event(answer("music/ours.mp3", app.session_gen()));
    assert_eq!(app.now_discover.as_ref().unwrap().tracks[0].filepath, "music/ours.mp3");
}

/// While a server is on its way nothing is asked: where that Connect fails
/// the question goes to the server left, and its answer stood for the new
/// one's. Once it is there the open tab asks by itself.
#[test]
fn a_look_waits_for_the_server_to_come() {
    let mut app = connected_app();
    app.queue.push(at(OFFICE, "music/a.mp3"));
    app.fullscreen = true;
    app.now_tab = NowTab::Discover;
    app.adopt_server(office_session(), None);
    assert!(looks_asked(&play_settled(&mut app, 0)).is_empty(), "office has not answered");
    let effects = app.apply_event(office_with_similar());
    assert_eq!(looks_asked(&effects), ["music/a.mp3"]);
}

#[test]
fn opening_a_playlist_spins_instead_of_showing_the_list_of_playlists() {
    let mut app = connected_app();
    browsing_playlists(&mut app, &["phone", "car"]);

    app.library.state.select(Some(1)); // past the ".."
    app.handle_action(Action::Activate);
    assert!(app.library.entries.is_empty(), "the list of playlists is not this playlist");
    assert!(app.library.loading);

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlist("phone".into()),
        dest: Tab::Library,
        data: LibraryData::Tracks(vec![track("a")]),
    });
    assert!(!app.library.loading);
    assert_eq!(app.library.entries.len(), 2, "'..' and the track");
}

#[test]
fn back_at_the_root_drains_an_orphaned_column() {
    let mut app = connected_app();
    app.path = String::new();
    browsing(&mut app, &["a", "b"], 0);
    // Strand a column the way the pre-undo bug did.
    let orphan = Trail { entries: app.files.entries.clone(), chosen: 1 };
    app.files.trail.push(orphan);

    app.handle_action(Action::Back);
    assert!(app.files.trail.is_empty(), "Back drains the orphan even at the root");
    assert_eq!(app.files.state.selected(), Some(1), "restored with its remembered cursor");
    // With nothing stranded, Back at the root stays a no-op.
    assert!(app.handle_action(Action::Back).is_empty());
    assert!(app.files.trail.is_empty());
}

#[test]
fn every_class_a_search_matched_is_reachable() {
    use crate::api::types::{SearchGroup, SearchTrack};
    let mut app = connected_app();
    app.select_tab(2);
    let hit = |p: &str| SearchTrack {
        name: p.to_string(),
        filepath: p.to_string(),
        ..Default::default()
    };
    app.search_submitted = Some("moon".into());
    app.apply_event(Event::SearchResults {
        generation: app.session_gen(),
        query: "moon".into(),
        results: Box::new(SearchResults {
            artists: vec![SearchGroup { name: "Moon Hooch".into(), album_art_file: None, ..Default::default() }],
            albums: vec![],
            title: vec![hit("lib/a.mp3")],
            files: vec![hit("lib/a.mp3"), hit("lib/b.mp3")],
            lyrics: vec![],
        }),
    });

    // The artist hit used to be counted into a sentence and thrown away.
    // Classes that matched nothing stay out of the menu.
    let menu: Vec<&str> = app
        .search
        .entries
        .iter()
        .filter_map(|e| match e {
            Entry::Search { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(menu, vec!["Artists", "Titles", "Filenames"]);
    assert_eq!(app.search_summary.as_deref(), Some("4 matches"));

    // Opening a class needs no request -- the whole reply is in hand.
    assert!(app.handle_action(Action::Activate).is_empty(), "no request to open a class");
    assert_eq!(app.search_node(), &SearchNode::Class(SearchClass::Artists));

    // And the artist opens the same place the Library tab would, with the
    // search tab named as the destination so the reply cannot land in the
    // wrong column.
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library {
            generation: app.session_gen(),
            node: LibraryNode::Artist("Moon Hooch".into()),
            dest: Tab::Search,
        })]
    );

    // A track that matched on two classes is listed under both, which is
    // the point: it says the match was found two ways.
    app.handle_action(Action::Back);
    app.handle_action(Action::Back);
    app.handle_action(Action::Down);
    app.handle_action(Action::Down);
    app.handle_action(Action::Activate);
    assert_eq!(app.search_node(), &SearchNode::Class(SearchClass::Files));
    assert_eq!(app.search.entries.len(), 3, "'..' plus both filename hits");
}

#[test]
fn unauthorized_returns_to_the_connect_screen() {
    let mut app = connected_app();
    app.apply_event(refused(&app));
    assert!(!app.connected);
    assert!(app.session.token.is_none());
}

#[test]
fn a_late_needs_login_cannot_unseat_a_live_session() {
    // Found live: a second connection attempt answered after the tunnel
    // had already connected, and dragged the connected UI to a login form
    // for a server the user had abandoned.
    let mut app = connected_app();
    let left = "http://192.168.1.71:3999";
    app.apply_event(Event::NeedsLogin { server: left.into(), id: left.into(), token: None });
    assert!(app.connected, "the live session survives");
    assert_eq!(app.session.server, "http://host:3000", "and stays on its own server");
}

/// A session on the sample pairing code with its tunnel asked for, which is
/// what a launch on a saved tunnel server does: the app, the code's identity
/// and the code.
fn dialling() -> (App, String, String) {
    let code = crate::quickconnect::testing::sample_code();
    let id = crate::quickconnect::testing::sample_id();
    let mut app = App::new(Some(id.clone()), None, None).with_tunnel(Some(code.clone()));
    let effects = app.start();
    assert!(
        matches!(effects.as_slice(), [Effect::Api(ApiCmd::TunnelOpen { id: asked, .. })] if *asked == id),
        "{effects:?}"
    );
    (app, id, code)
}

#[test]
fn a_dial_that_fails_says_so_and_stops_connecting() {
    let (mut app, id, _) = dialling();
    assert!(app.connecting);
    app.apply_event(Event::TunnelFailed {
        id: id.clone(),
        rejected: true,
        why: "tunnel handshake rejected — wrong or rotated connect secret".into(),
    });
    assert!(!app.connecting);
    assert!(app.message.as_ref().is_some_and(|m| m.text.contains("rejected")), "{:?}", app.message);
    assert_eq!(
        app.tunnels.get(&id),
        Some(&TunnelState::Down { rejected: true, why: "tunnel handshake rejected — wrong or rotated connect secret".into() })
    );
}

#[test]
fn a_tunnel_session_is_remembered_by_identity_not_by_its_loopback_port() {
    // The bug this pins: the loopback bridge got saved as the server, so
    // the next run dialled a port that no longer existed, and the token
    // was filed under a URL that could never match again.
    let (mut app, id, code) = dialling();
    app.apply_event(Event::TunnelUp {
        id: id.clone(),
        local_url: "http://127.0.0.1:51234".into(),
        local_token: "lt".into(),
    });
    // The server behind the tunnel wants a sign-in, and gets one: the shell
    // sends it to the bridge, filed under the identity.
    app.apply_event(Event::NeedsLogin { server: "http://127.0.0.1:51234".into(), id: id.clone(), token: None });
    app.apply_event(Event::Connected {
        server: "http://127.0.0.1:51234".into(),
        id: id.clone(),
        username: Some("alice".into()),
        token: Some("tok".into()),
        ping: Box::new(Default::default()),
    });

    // What gets written down is the identity...
    assert_eq!(app.session.server_id, id);
    // ...while requests and stream URLs still go over the bridge.
    assert_eq!(app.session.server, "http://127.0.0.1:51234");
    let kept = app.session.tunnel_code.as_deref();
    assert_eq!(kept, Some(code.as_str()), "kept, or there's no way back");
}

#[test]
fn a_public_tunnel_server_is_still_worth_saving() {
    // No login means no token and no username — but without the pairing
    // code stored, the server is unreachable next time.
    let (mut app, id, _) = dialling();
    let effects = app.apply_event(Event::Connected {
        server: "http://127.0.0.1:5000".into(),
        id,
        username: None,
        token: None,
        ping: Box::new(Default::default()),
    });
    assert!(effects.contains(&Effect::SaveSession), "got {effects:?}");
}

#[test]
fn reconnecting_to_a_tunnel_server_dials_its_code_again() {
    let app = App::new(Some("mstream+iroh://endpointabc".into()), Some("tok".into()), None);
    // The identity is not an address, so it must not reach the endpoint —
    // only the dialler.
    assert!(app.session.server.is_empty(), "nothing can be requested from an identity");

    let mut app = app.with_tunnel(Some("mstr1:saved".into()));
    let effects = app.start();
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::TunnelOpen {
            id: "mstream+iroh://endpointabc".into(),
            credential: "mstr1:saved".into(),
        })]
    );
    assert!(app.connecting);

    // Up: the saved token rides the connect through the bridge.
    let effects = app.apply_event(Event::TunnelUp {
        id: "mstream+iroh://endpointabc".into(),
        local_url: "http://127.0.0.1:5100".into(),
        local_token: "lt".into(),
    });
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Connect {
            server: "http://127.0.0.1:5100".into(),
            identity: "mstream+iroh://endpointabc".into(),
            token: Some("tok".into()),
            self_signed: false,
            peer: None,
            local_token: Some("lt".into()),
        })],
        "the saved token rides the re-dialled tunnel"
    );
}

#[test]
fn a_remembered_tunnel_server_dials_with_the_code_from_the_book() {
    // The session may hold no code of its own — a peer's parent, a
    // server reached from the book — so the saved pairing serves.
    let mut app = App::new(Some("mstream+iroh://endpointabc".into()), None, None);
    app.servers.push(KnownServer {
        id: "mstream+iroh://endpointabc".into(),
        name: "quick connect · endpointabc".into(),
        token: None,
        username: None,
        self_signed: false,
        peer: None,
        pairing: Some("mstr1:fromthebook".into()),
        dj: Default::default(),
    });
    let effects = app.start();
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::TunnelOpen {
            id: "mstream+iroh://endpointabc".into(),
            credential: "mstr1:fromthebook".into(),
        })]
    );
}

// ── Direct access to a peer (contract clause 27) ─────────────────────────

const ATTIC: &str = "http://attic:3000";

fn nas() -> String {
    crate::config::peer_identity(ATTIC, 3)
}

/// A guest ticket as the worker hands it to the App: issued `ago` seconds
/// ago, good for `left` more.
fn guest(name: &str, ago: u64, left: u64) -> crate::api::types::DirectTicket {
    let now = std::time::SystemTime::now();
    crate::api::types::DirectTicket {
        ticket: format!("mstrfedg1:{name}"),
        guest_token: format!("guest-{name}"),
        endpoint_id: None,
        issued_at: Some(now - secs(ago)),
        expires_at: Some(now + secs(left)),
    }
}

fn granted(name: &str) -> Event {
    Event::DirectAccess { parent: ATTIC.into(), id: 3, answer: crate::api::types::DirectAnswer::Granted(guest(name, 60, 86_340)) }
}

fn nas_row(path: &str) -> Queued {
    Queued { dj: None, origin: Origin { server: ATTIC.into(), peer: Some(3) }, track: track(path) }
}

/// Connected to the parent, which offers direct access; the peer is in the book.
fn federated_app() -> App {
    let mut app = App::new(Some(ATTIC.into()), Some("at".into()), None);
    app.connected = true;
    app.servers = vec![
        KnownServer {
            id: ATTIC.into(),
            name: ATTIC.into(),
            token: Some("at".into()),
            username: None,
            self_signed: false,
            peer: None,
            pairing: None, dj: Default::default(),
        },
        KnownServer {
            id: nas(),
            name: "Nas".into(),
            token: None,
            username: None,
            self_signed: false,
            peer: Some((ATTIC.into(), 3)),
            pairing: None, dj: Default::default(),
        },
    ];
    app.direct_offered.insert(ATTIC.into());
    app
}

fn direct_asks(effects: &[Effect]) -> Vec<(i64, bool)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::DirectAccess { id, refresh, .. }) => Some((*id, *refresh)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_parent_that_offers_direct_access_is_remembered_from_its_ping() {
    let mut app = App::new(Some(ATTIC.into()), Some("at".into()), None);
    app.apply_event(Event::Connected {
        server: ATTIC.into(),
        id: ATTIC.into(),
        username: None,
        token: Some("at".into()),
        ping: Box::new(crate::api::types::Ping { federation_direct: true, ..Default::default() }),
    });
    assert!(app.direct_offered.contains(ATTIC));
    assert!(app.capabilities.federation_direct);
    // The flag going off is information too.
    app.apply_event(Event::Connected {
        server: ATTIC.into(),
        id: ATTIC.into(),
        username: None,
        token: Some("at".into()),
        ping: Box::new(crate::api::types::Ping::default()),
    });
    assert!(!app.direct_offered.contains(ATTIC));
}

#[test]
fn a_queued_peer_row_asks_its_parent_for_direct_access_once() {
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    let now = crate::clock::Instant::now();
    let effects = app.tick_at(now);
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::Api(ApiCmd::DirectAccess { parent, id: 3, reach, refresh: false })]
                if parent == ATTIC && reach.base == ATTIC && reach.token.as_deref() == Some("at") && reach.peer.is_none()
        ),
        "the access call rides the parent, plainly: {effects:?}"
    );
    assert!(app.direct.get(&nas()).is_some_and(|s| s.asking));
    assert!(direct_asks(&app.tick_at(now + secs(1))).is_empty(), "one ask in flight, not one per tick");

    // A parent that does not offer it is never asked.
    let mut plain = federated_app();
    plain.direct_offered.clear();
    plain.queue.push(nas_row("music/y.mp3"));
    assert!(direct_asks(&plain.tick_at(now)).is_empty());
}

#[test]
fn a_granted_ticket_dials_the_peer_and_its_rows_play_from_its_own_tunnel() {
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    let now = crate::clock::Instant::now();
    app.tick_at(now);

    // Meanwhile the row rides the parent's proxy.
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/y.mp3?token=at");

    app.apply_event(granted("T1"));
    let state = app.direct.get(&nas()).expect("a ticket in hand");
    assert!(!state.asking);
    assert_eq!(state.ticket.as_ref().map(|t| t.ticket.as_str()), Some("mstrfedg1:T1"));

    // The peer's own tunnel is a target now, dialled with the ticket.
    let effects = app.tick_at(now + secs(1));
    assert!(
        effects.contains(&Effect::Api(ApiCmd::TunnelOpen { id: nas(), credential: "mstrfedg1:T1".into() })),
        "{effects:?}"
    );
    assert!(direct_asks(&effects).is_empty(), "the ticket is fresh: nothing to ask");

    // Up: plain /media with the guest token in the ordinary slot.
    app.apply_event(Event::TunnelUp { id: nas(), local_url: "http://127.0.0.1:5000".into(), local_token: "lt".into() });
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://127.0.0.1:5000/media/music/y.mp3?token=guest-T1&__lt=lt");
    // Its cover too, from the peer itself — the compressed rendition the
    // proxy was asked for, not the original.
    assert!(
        matches!(app.reach(&Origin { server: ATTIC.into(), peer: Some(3) }), Ok(Reach { base, peer: None, .. }) if base == "http://127.0.0.1:5000")
    );
    let reach = app.reach(&Origin { server: ATTIC.into(), peer: Some(3) }).unwrap();
    assert_eq!(reach.client().unwrap().art_url("y.jpeg", true).unwrap(), "http://127.0.0.1:5000/album-art/y.jpeg?compress=l&__lt=lt");
}

#[test]
fn a_peer_row_asks_for_no_shape_over_either_transport() {
    // Waveforms are off the federation allowlist; the rig showed the peer's
    // wall refusing the ask over the direct tunnel.
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    let effects = app.play_index(0);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Waveform { .. }))), "proxy: {effects:?}");

    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.tunnels.insert(nas(), tunnel_up("http://127.0.0.1:5000"));
    app.waveforms.clear();
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://127.0.0.1:5000/media/music/y.mp3?token=guest-T1&__lt=lt");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Waveform { .. }))), "direct: {effects:?}");
}

#[test]
fn a_parent_that_declines_keeps_the_peer_on_the_proxy_for_the_session() {
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    let now = crate::clock::Instant::now();
    app.tick_at(now);
    app.apply_event(Event::DirectAccess {
        parent: ATTIC.into(),
        id: 3,
        answer: crate::api::types::DirectAnswer::Denied("an older build".into()),
    });
    assert!(app.direct.get(&nas()).is_some_and(|s| s.denied));
    assert!(direct_asks(&app.tick_at(now + secs(3600))).is_empty(), "declined for the session");
    assert!(!app.tunnel_targets().contains(&nas()));
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/y.mp3?token=at");
}

#[test]
fn a_stale_ticket_is_renewed_in_place_and_a_failure_waits_for_the_gap() {
    assert!(!ticket_stale(&guest("fresh", 60, 86_340), std::time::SystemTime::now()));
    assert!(ticket_stale(&guest("old", 3 * 3600, 3600), std::time::SystemTime::now()), "three quarters gone");
    assert!(ticket_stale(&guest("dead", 86_400, 0), std::time::SystemTime::now() + secs(1)));

    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    app.tunnels.insert(nas(), tunnel_up("http://127.0.0.1:5000"));
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 3 * 3600, 3600)), ..Default::default() });
    let now = crate::clock::Instant::now();
    assert_eq!(direct_asks(&app.tick_at(now)), vec![(3, false)], "stale: asked, not as a refusal");

    // Empty-handed: the next ask waits for the gap, not the next tick.
    app.apply_event(Event::DirectAccess {
        parent: ATTIC.into(),
        id: 3,
        answer: crate::api::types::DirectAnswer::Failed("Peer unreachable".into()),
    });
    let failed = crate::clock::Instant::now();
    assert!(direct_asks(&app.tick_at(now + secs(60))).is_empty());
    assert_eq!(direct_asks(&app.tick_at(failed + secs(301))), vec![(3, false)]);

    // A new ticket swaps in place: same port, only what is asked for from
    // now on carries the new token.
    let effects = app.apply_event(granted("T2"));
    assert!(
        effects.contains(&Effect::Api(ApiCmd::TunnelCredential { id: nas(), credential: "mstrfedg1:T2".into() })),
        "{effects:?}"
    );
    assert!(matches!(app.tunnels.get(&nas()), Some(TunnelState::Up { .. })));
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://127.0.0.1:5000/media/music/y.mp3?token=guest-T2&__lt=lt");
}

#[test]
fn a_refused_guest_ticket_is_re_minted_at_once_and_the_proxy_serves_meanwhile() {
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    let now = crate::clock::Instant::now();
    let effects = app.tick_at(now);
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelOpen { id: nas(), credential: "mstrfedg1:T1".into() })));

    // The peer says NO: not a re-pair — the parent re-mints, now.
    app.apply_event(Event::TunnelFailed { id: nas(), rejected: true, why: "handshake rejected — the guest token was refused".into() });
    assert_eq!(app.direct.get(&nas()).and_then(|s| s.refused.clone()), Some("mstrfedg1:T1".into()));
    let effects = app.tick_at(now + secs(1));
    assert_eq!(direct_asks(&effects), vec![(3, true)], "a re-mint, asked at once");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::TunnelOpen { .. }))), "the refused ticket is not dialled again");
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/y.mp3?token=at");

    // A fresh ticket: the reconcile dials again with it.
    app.apply_event(granted("T2"));
    let effects = app.tick_at(now + secs(2));
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelOpen { id: nas(), credential: "mstrfedg1:T2".into() })), "{effects:?}");

    // The same refused ticket handed out again: the gap applies.
    let mut again = federated_app();
    again.queue.push(nas_row("music/y.mp3"));
    again.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), refused: Some("mstrfedg1:T1".into()), ..Default::default() });
    assert_eq!(direct_asks(&again.tick_at(now)), vec![(3, true)]);
    again.apply_event(granted("T1"));
    assert!(direct_asks(&again.tick_at(now + secs(30))).is_empty());
    assert_eq!(direct_asks(&again.tick_at(now + secs(61))), vec![(3, true)]);
}

#[test]
fn a_peer_whose_tunnel_is_up_is_browsed_through_it_and_back_when_it_goes() {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(Event::TunnelUp { id: nas(), local_url: "http://127.0.0.1:5000".into(), local_token: "lt".into() });

    let effects = app.adopt_server(
        Session { server: ATTIC.into(), server_id: nas(), token: Some("at".into()), peer: Some((ATTIC.into(), 3)), ..Default::default() },
        Some("music".into()),
    );
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Connect {
            server: "http://127.0.0.1:5000".into(),
            identity: nas(),
            token: Some("guest-T1".into()),
            self_signed: false,
            peer: None,
            local_token: Some("lt".into()),
        })]
    );
    app.apply_event(Event::Connected {
        server: "http://127.0.0.1:5000".into(),
        id: nas(),
        username: None,
        token: Some("guest-T1".into()),
        ping: Box::new(Default::default()),
    });
    assert!(app.session_is_direct());
    assert_eq!(app.session.server_id, nas(), "filed under the peer's identity");
    assert!(app.session.peer.is_some(), "still a peer session: read-only, capabilities pinned");
    assert_eq!(app.capabilities, crate::api::types::Capabilities::default());

    // Its own rows play plainly from its tunnel…
    app.push_queue(track("music/z.mp3"));
    assert_eq!(app.queue.items[0].origin, Origin { server: ATTIC.into(), peer: Some(3) }, "the row's identity is transport-free");
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://127.0.0.1:5000/media/music/z.mp3?token=guest-T1&__lt=lt");

    // …and when the tunnel goes, the session moves back onto the parent's
    // proxies without re-opening the browser.
    let path_before = app.path.clone();
    let effects = app.apply_event(Event::TunnelClosed { id: nas() });
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Retarget {
            identity: nas(),
            session: nas(),
            server: ATTIC.into(),
            token: Some("at".into()),
            self_signed: false,
            peer: Some(3),
            local_token: None,
        })]
    );
    app.apply_event(Event::Retargeted { identity: nas(), server: format!("{ATTIC}/"), token: Some("at".into()) });
    assert_eq!(app.session.server, format!("{ATTIC}/"));
    assert_eq!(app.session.token.as_deref(), Some("at"));
    assert_eq!(app.path, path_before, "the browse stack stays");
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/z.mp3?token=at");
}

#[test]
fn a_browsed_peer_goes_direct_when_its_own_tunnel_comes_up() {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    // Browsing the peer through the parent today.
    app.adopt_server(
        Session { server: ATTIC.into(), server_id: nas(), token: Some("at".into()), peer: Some((ATTIC.into(), 3)), ..Default::default() },
        None,
    );
    app.apply_event(Event::Connected {
        server: ATTIC.into(),
        id: nas(),
        username: None,
        token: Some("at".into()),
        ping: Box::default(),
    });
    assert!(!app.session_is_direct());

    let effects = app.apply_event(Event::TunnelUp { id: nas(), local_url: "http://127.0.0.1:5000".into(), local_token: "lt".into() });
    assert!(
        effects.contains(&Effect::Api(ApiCmd::Retarget {
            identity: nas(),
            session: nas(),
            server: "http://127.0.0.1:5000".into(),
            token: Some("guest-T1".into()),
            self_signed: false,
            peer: None,
            local_token: Some("lt".into()),
        })),
        "{effects:?}"
    );
    app.apply_event(Event::Retargeted { identity: nas(), server: "http://127.0.0.1:5000/".into(), token: Some("guest-T1".into()) });
    assert!(app.session_is_direct());
}

#[test]
fn a_401_on_a_direct_session_renews_the_ticket_instead_of_asking_for_a_sign_in() {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(Event::TunnelUp { id: nas(), local_url: "http://127.0.0.1:5000".into(), local_token: "lt".into() });
    app.adopt_server(
        Session { server: ATTIC.into(), server_id: nas(), token: Some("at".into()), peer: Some((ATTIC.into(), 3)), ..Default::default() },
        None,
    );
    app.apply_event(Event::Connected {
        server: "http://127.0.0.1:5000".into(),
        id: nas(),
        username: None,
        token: Some("guest-T1".into()),
        ping: Box::default(),
    });

    app.apply_event(refused(&app));
    assert!(app.connected, "no sign-in form for a guest token");
    assert!(app.files.loading, "the browser's first folder is still waited for");
    assert_eq!(app.direct.get(&nas()).and_then(|s| s.refused.clone()), Some("mstrfedg1:T1".into()));
    let now = crate::clock::Instant::now();
    assert_eq!(direct_asks(&app.tick_at(now)), vec![(3, true)]);
    // The new token rides both the tunnel and the session.
    let effects = app.apply_event(granted("T2"));
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelCredential { id: nas(), credential: "mstrfedg1:T2".into() })));
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Retarget { token: Some(t), .. }) if t == "guest-T2")), "{effects:?}");
}

/// Browsing the peer: what a switch to it hands the App.
fn nas_session() -> Session {
    Session { server: ATTIC.into(), server_id: nas(), token: Some("at".into()), peer: Some((ATTIC.into(), 3)), ..Default::default() }
}

/// The peer's own tunnel up at port 5000, its ticket T1 in hand, and the
/// session switched to it: the Connect over that tunnel is out.
fn reaching_nas_directly() -> App {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    let effects = app.adopt_server(nas_session(), Some("music".into()));
    assert_eq!(connects(&effects), [(NAS_BRIDGE.to_string(), None, Some("guest-T1".to_string()))]);
    app
}

const NAS_BRIDGE: &str = "http://127.0.0.1:5000";

/// The Connects among `effects`: address, peer row id, token.
fn connects(effects: &[Effect]) -> Vec<(String, Option<i64>, Option<String>)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Connect { server, peer, token, .. }) => Some((server.clone(), *peer, token.clone())),
            _ => None,
        })
        .collect()
}

/// The way through the parent's proxies, as [`connects`] tells it.
fn through_attic() -> Vec<(String, Option<i64>, Option<String>)> {
    vec![(ATTIC.to_string(), Some(3), Some("at".to_string()))]
}

/// A Connect over the peer's own tunnel wrote the tunnel's address into the
/// session before anything had answered. When it failed and the tunnel then
/// went, Try again asked that address, dead by now and with the parent's
/// token, and said "offline" for as long as it was pressed.
#[test]
fn a_direct_connect_that_fails_leaves_the_session_at_its_parents_address() {
    let mut app = reaching_nas_directly();
    app.apply_event(did_not_answer(&nas()));
    assert_eq!((app.session.server.as_str(), app.session.token.as_deref()), (ATTIC, Some("at")));
    assert!(!app.connecting);
    app.apply_event(Event::TunnelClosed { id: nas() });
    assert_eq!(connects(&app.reconnect()), through_attic());
}

/// The session's address moves with the Connected alone, so a 401 of the
/// server just left, landing while the Connect is out, would be read as the
/// new session's: its parent's token dropped, "sign in again" said of a
/// server nothing has asked yet. Read as the peer's own, as it was, it
/// refused a good ticket.
#[test]
fn a_401_of_the_server_left_says_nothing_of_the_connect_that_is_out() {
    let mut app = reaching_nas_directly();
    app.message = None;
    let event = refused(&app);
    assert_eq!(form_after(&mut app, event), None, "no form");
    assert!(app.connecting, "the Connect is still out");
    assert_eq!(app.session.token.as_deref(), Some("at"));
    assert!(app.message.is_none(), "{:?}", app.message);
    assert_eq!(app.direct.get(&nas()).and_then(|s| s.refused.clone()), None, "the ticket is good");
}

/// A move onto the peer's tunnel was out when the session went elsewhere and
/// came back. Its answer, landing while the new Connect is out, put the
/// tunnel's address and the guest token into a session that may never ride
/// them: the same dead address for Try again.
#[test]
fn a_move_answered_while_a_connect_is_out_moves_nothing() {
    let mut app = reaching_nas_directly();
    app.apply_event(Event::Retargeted { identity: nas(), server: format!("{NAS_BRIDGE}/"), token: Some("guest-T1".into()) });
    assert_eq!((app.session.server.as_str(), app.session.token.as_deref()), (ATTIC, Some("at")));
}

/// Nas picked, another server and then Nas again: it is connected twice, and
/// its own tunnel comes up between the two answers. The second one says where
/// the session goes, and the worker goes there as the App takes it: the move
/// asked before it is over, whatever comes of that. Taken, the session would be
/// on the tunnel, with the guest's token, and all that it asks would go by attic
/// with attic's. The move asked after it moves the session.
#[test]
fn a_move_asked_before_the_session_was_connected_again_moves_nothing() {
    let bridge = [(NAS_BRIDGE.to_string(), Some("guest-T1".to_string()))];
    for first in [moved("guest-T1"), not_moved()] {
        let mut app = federated_app();
        app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
        for picked in [nas_session(), office_session(), nas_session()] {
            app.adopt_server(picked, None);
        }
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        let up = Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() };
        assert_eq!(moves(&app.apply_event(up)), bridge);
        assert_eq!(moves(&app.apply_event(connected_to(ATTIC, &nas(), "at"))), bridge, "asked again");
        app.message = None;

        assert!(app.apply_event(first).is_empty());
        assert_eq!((app.session.server.as_str(), app.session.token.as_deref()), (ATTIC, Some("at")));
        assert!(app.message.is_none() && app.move_retry.is_none(), "{:?}", app.message);
        assert!(moves(&ticks(&mut app)).is_empty(), "the second is out");
        app.apply_event(moved("guest-T1"));
        assert!(app.session_is_direct());
    }
}

/// A read's 401, to the token the session has.
fn refused(app: &App) -> Event {
    Event::Unauthorized { token: app.session.token.clone() }
}

/// A read's 401, to a token the session need not have.
fn refused_to(token: &str) -> Event {
    Event::Unauthorized { token: Some(token.into()) }
}

/// The Connect over the peer's own tunnel, answered with a 401.
fn turned_away(guest: &str) -> Event {
    Event::NeedsLogin { server: format!("{NAS_BRIDGE}/"), id: nas(), token: Some(guest.into()) }
}

/// The parent asks for a sign-in, on the way to its peer.
fn attic_asks() -> Event {
    Event::NeedsLogin { server: ATTIC.into(), id: nas(), token: Some("at".into()) }
}

fn declined() -> Event {
    let answer = crate::api::types::DirectAnswer::Denied("federation is off there".into());
    Event::DirectAccess { parent: ATTIC.into(), id: 3, answer }
}

/// The session seated on the peer's own tunnel.
fn on_nas_directly() -> App {
    let mut app = reaching_nas_directly();
    app.apply_event(Event::Connected {
        server: NAS_BRIDGE.into(),
        id: nas(),
        username: None,
        token: Some("guest-T1".into()),
        ping: Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() }),
    });
    assert!(app.session_is_direct());
    app
}

/// Who asked, by its address, where the window's sign-in form opens on
/// `event`: the shell looks at each before the App has it
/// (`gui::servers::observe`), and asks the App whether a sign-in is wanted.
/// Then the App has it.
fn form_after(app: &mut App, event: Event) -> Option<String> {
    let at = match &event {
        Event::NeedsLogin { token, .. } if app.guest_turned_away(token) => None,
        Event::NeedsLogin { server, id, token } if app.wants_sign_in(id, token) => Some(server.clone()),
        Event::Unauthorized { token } if app.signed_out_by(token) => Some(app.session.server.clone()),
        _ => None,
    };
    app.apply_event(event);
    at
}

/// Nobody was asked to sign in, or the session would be neither up nor on its
/// way ([`form_after`]): a password would go to another operator's server.
fn no_form(app: &App) {
    assert!(app.connected || app.connecting, "{:?}", app.message);
}

/// The sign-in the window's form sends for a session (`gui::servers::submit_form`):
/// what was typed goes where the account's server stands now, under its
/// identity, and names the peer it is made for. None while its tunnel is down.
fn signing_in(app: &App, account: &str) -> Option<ApiCmd> {
    let (server, local_token) = app.sign_in_address(account)?;
    Some(ApiCmd::Login {
        server,
        identity: account.into(),
        username: "paul".into(),
        password: "pw".into(),
        self_signed: false,
        local_token,
        peer: app.peer_behind(account),
    })
}

/// Any ticket in hand was ridden, whatever was known of it: one the peer had
/// refused, one past its day after a night asleep, one whose parent offers
/// direct access no longer. Each got a 401 for its Connect. The parent's
/// proxies serve until another ticket comes.
#[test]
fn a_guest_ticket_in_doubt_is_not_connected_with() {
    type Doubt = fn(&mut App);
    let doubts: [(&str, Doubt); 4] = [
        ("refused", |app| app.direct.get_mut(&nas()).unwrap().refused = Some("mstrfedg1:T1".into())),
        ("expired", |app| app.direct.get_mut(&nas()).unwrap().ticket = Some(guest("T1", 86_400, 0))),
        ("declined", |app| app.direct.get_mut(&nas()).unwrap().denied = true),
        ("no longer offered", |app| app.direct_offered.clear()),
    ];
    for (what, doubt) in doubts {
        let mut app = federated_app();
        app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
        app.tunnels.insert(nas(), tunnel_up(NAS_BRIDGE));
        doubt(&mut app);
        assert_eq!(connects(&app.adopt_server(nas_session(), None)), through_attic(), "{what}");
    }
}

/// A peer's wall answers a guest token it stopped honouring with a 401, and a
/// Connect's 401 reads as "sign in": the form opened at the loopback address
/// of the peer's own tunnel, where a password would go to another operator's
/// server. The ticket is refused, and the parent's proxies take the session.
#[test]
fn a_peers_own_tunnel_asking_for_a_sign_in_sends_the_session_through_its_parent() {
    let _en = english();
    let mut app = reaching_nas_directly();
    let effects = app.apply_event(turned_away("guest-T1"));
    assert_eq!(connects(&effects), through_attic());
    assert!(app.connecting);
    no_form(&app);
    assert_eq!(app.message.as_ref().map(|m| m.text.as_str()), Some("Renewing access to Nas…"));
    assert_eq!((app.session.server_id.clone(), app.session.peer.clone()), (nas(), Some((ATTIC.to_string(), 3))));
    assert_eq!(direct_asks(&app.tick_at(crate::clock::Instant::now())), [(3, true)], "a re-mint, at once");
    // The parent asking is another matter: its sign-in is its own.
    assert_eq!(form_after(&mut app, attic_asks()).as_deref(), Some(ATTIC));
}

/// The parent declined direct access while the Connect was out, so the
/// tunnel is off the App's list before the peer's answer lands. Looked for
/// there alone, the address was anybody's, and the form opened at it.
#[test]
fn a_peers_tunnel_already_let_go_still_opens_no_form() {
    let mut app = reaching_nas_directly();
    app.apply_event(declined());
    assert!(!app.tunnels.contains_key(&nas()));
    let effects = app.apply_event(turned_away("guest-T1"));
    assert_eq!(connects(&effects), through_attic());
    no_form(&app);

    // The same of a session seated on it: the move to the proxies is out
    // when a second read's 401 lands.
    let mut app = on_nas_directly();
    app.apply_event(refused(&app));
    let effects = app.apply_event(declined());
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Retarget { peer: Some(3), .. }))), "{effects:?}");
    app.apply_event(refused(&app));
    assert!(app.connected, "the session stands");
    no_form(&app);
}

/// The session went to another server while the peer's Connect was out. Its
/// 401 filed the peer's identity under that server and put the form at the
/// peer's tunnel, over a Connect that was well on its way.
#[test]
fn a_peers_tunnel_asking_after_the_session_left_changes_nothing() {
    let mut app = reaching_nas_directly();
    app.adopt_server(Session { server: ATTIC.into(), server_id: ATTIC.into(), token: Some("at".into()), ..Default::default() }, None);
    app.message = None;
    let effects = app.apply_event(turned_away("guest-T1"));
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(app.session.server_id, ATTIC);
    assert!(app.connecting && app.message.is_none(), "{:?}", app.message);
    no_form(&app);
    assert!(app.direct[&nas()].refused.is_some(), "the peer did refuse it");
}

/// A new ticket came while the Connect with the old one was out: the 401 is
/// the old one's. Refused along with it, a good ticket would sit unused
/// until the parent had minted yet another.
#[test]
fn a_ticket_newer_than_the_connect_is_not_refused_with_it() {
    let mut app = reaching_nas_directly();
    app.apply_event(granted("T2"));
    let effects = app.apply_event(turned_away("guest-T1"));
    assert_eq!(app.direct[&nas()].refused, None);
    assert_eq!(connects(&effects), [(NAS_BRIDGE.to_string(), None, Some("guest-T2".to_string()))], "asked with the new one");
    // And refused in its turn, it is the parent's.
    let effects = app.apply_event(turned_away("guest-T2"));
    assert_eq!(connects(&effects), through_attic());
    no_form(&app);
}

const OFFICE: &str = "http://office:3000";

fn attic_session() -> Session {
    Session { server: ATTIC.into(), server_id: ATTIC.into(), token: Some("at".into()), ..Default::default() }
}

fn office_session() -> Session {
    Session { server: OFFICE.into(), server_id: OFFICE.into(), token: Some("ot".into()), ..Default::default() }
}

/// A song rated, put into a playlist or drawn with its cover while its server
/// was on its way: the worker had the client of the server left still, which
/// was asked for the song of that name, and kept the stars. The song's own is
/// asked, by its address, or nobody. Where nobody was, the picker of the
/// playlists waited all the same, and said "listing…" until it was closed.
#[test]
fn a_rating_a_playlist_and_a_cover_go_to_no_server_but_the_songs_own() {
    let _en = english();
    // Who is asked for a song of `server`'s, and with which token.
    let asked = |app: &mut App, server: &str| -> Vec<Option<(String, Option<String>)>> {
        let row = at(server, "music/a.mp3");
        let mut effects = app.rate_track(&row.origin, "music/a.mp3", Some(8));
        effects.extend(app.add_to_playlist(&row.origin, "music/a.mp3", "Mix"));
        let mut covered = row;
        covered.track.metadata.album_art = Some("aa.jpeg".into());
        app.queue.push(covered);
        app.art.clear();
        effects.extend(app.fetch_queue_art(app.queue.items.len() - 1));
        let whom = |effect: Effect| match effect {
            Effect::Api(cmd) => cmd.reach().map(|reach| (reach.base.clone(), reach.token.clone())),
            other => panic!("{other:?}"),
        };
        effects.into_iter().map(whom).collect()
    };
    let by = |base: &str, token: &str| vec![Some((base.to_string(), Some(token.to_string()))); 3];
    let host = "http://host:3000";
    let mut app = connected_app();
    assert_eq!(asked(&mut app, host), [None, None, None], "its own client, while it is connected");
    app.adopt_server(office_session(), None);
    assert_eq!(asked(&mut app, OFFICE), by(OFFICE, "ot"), "on its way");
    app.apply_event(did_not_answer(OFFICE));
    assert_eq!(asked(&mut app, OFFICE), by(OFFICE, "ot"), "and offline");

    // A tunnel's port is asked while the tunnel is its server's: another's
    // may have it next.
    let mut app = connected_app();
    let bridge = "http://127.0.0.1:4242";
    let (token, tunnel_code) = (Some("t".into()), Some("mstr1:far".into()));
    app.adopt_server(Session { server_id: FARAWAY.into(), token, tunnel_code, ..Default::default() }, None);
    app.session.server = bridge.into();
    app.tunnels.insert("mstream+iroh://barn".into(), tunnel_up(bridge));
    assert!(asked(&mut app, FARAWAY).is_empty());
    assert!(app.message.as_ref().is_some_and(|m| m.text.contains("is offline")), "{:?}", app.message);
    assert!(app.fetch_playlist_names(&at(FARAWAY, "music/a.mp3").origin).is_empty());
    assert_eq!(app.playlist_names, PlaylistNames::Failed, "no answer is on its way");
    app.tunnels.clear();
    app.tunnels.insert(FARAWAY.into(), tunnel_up(bridge));
    assert_eq!(asked(&mut app, FARAWAY), by(bridge, "t"));

    // Nor is an address that takes no request made up for by the session's.
    let mut app = connected_app();
    app.servers.push(KnownServer { id: "nas:3000".into(), ..faraway() });
    assert!(asked(&mut app, "nas:3000").is_empty());
}

/// The picker opened on a song, and on one of another server's before the
/// names had come: the first one's, coming late, took the place of the
/// second's, and a song was added to a playlist of a name its server may not
/// have. Where they did not come, the second picker said that its own could
/// not be listed.
#[test]
fn a_picker_lists_the_names_it_asked_for_itself() {
    let names = |name: &str| Some(vec![name.to_string()]);
    for late in [None, names("Road")] {
        let mut app = connected_app();
        app.servers.push(known_server(OFFICE));
        let ask = |app: &mut App, server: &str| {
            let effects = app.fetch_playlist_names(&at(server, "music/a.mp3").origin);
            let [Effect::Api(ApiCmd::PlaylistNames { seq, .. })] = effects[..] else { panic!("{server}: {effects:?}") };
            seq
        };
        let first = ask(&mut app, "http://host:3000");
        let second = ask(&mut app, OFFICE);
        app.apply_event(Event::PlaylistNames { seq: first, names: late.clone() });
        assert_eq!(app.playlist_names, PlaylistNames::Unasked, "its own are on their way");
        app.apply_event(Event::PlaylistNames { seq: second, names: names("Mix") });
        app.apply_event(Event::PlaylistNames { seq: first, names: late });
        assert_eq!(app.playlist_names, PlaylistNames::Listed(vec!["Mix".into()]));
    }
}

/// What Auto DJ asks its server went to the server left as well, while the
/// session was on its way to the DJ's: the songs picked there were queued as
/// this one's, and Preview, what the server offers, its genres and Recently
/// played were the other's. So were the genres while Auto DJ had no server
/// yet and the one picked was not connected.
#[test]
fn auto_dj_asks_no_server_but_its_own() {
    let _en = english();
    let asked = |app: &mut App, server: &str| -> Vec<Option<(String, Option<String>)>> {
        app.lane.pending = false;
        app.dj_panel.sample_pending = false;
        let mut effects = app.request_turn();
        effects.extend(app.sample_dj());
        effects.extend(app.probe_dj());
        effects.extend(app.dj_want_recent(server));
        effects.extend(app.dj_genres_ask(crate::api::types::GenreSource::Tag));
        effects.extend(app.open_genre_picker());
        let whom = |effect: Effect| match effect {
            Effect::Api(cmd) => cmd.reach().map(|reach| (reach.base.clone(), reach.token.clone())),
            other => panic!("{other:?}"),
        };
        effects.into_iter().map(whom).collect()
    };
    let by = |base: &str, token: &str| vec![Some((base.to_string(), Some(token.to_string()))); 6];
    let host = "http://host:3000";
    let mut app = connected_app();
    app.arm_dj(host.into());
    assert_eq!(asked(&mut app, host), vec![None; 6], "its own client, while it is connected");
    app.adopt_server(office_session(), None);
    app.arm_dj(OFFICE.into());
    assert_eq!(asked(&mut app, OFFICE), by(OFFICE, "ot"), "on its way");
    app.apply_event(did_not_answer(OFFICE));
    assert_eq!(asked(&mut app, OFFICE), by(OFFICE, "ot"), "and offline");

    // A server whose tunnel is down is asked nothing. A turn is owed then,
    // and the list of the genres, which was the session's, says why it has
    // none.
    app.servers.push(faraway());
    app.arm_dj(FARAWAY.into());
    assert!(asked(&mut app, FARAWAY).is_empty() && app.lane.owed);
    let genres = app.dj_panel.genres.as_ref().expect("the list is open");
    assert_eq!((genres.loading, genres.failed.as_deref()), (false, Some("that server is not reachable yet")));

    // Nor is another asked for the genres while there is no server for it.
    let mut app = connected_app();
    app.adopt_server(office_session(), None);
    app.apply_event(did_not_answer(OFFICE));
    let sheet: fn(&mut App) -> Vec<Effect> = |app| app.dj_genres_ask(GenreSource::Tag);
    let picker: fn(&mut App) -> Vec<Effect> = App::open_genre_picker;
    for open in [sheet, picker] {
        assert!(open(&mut app).is_empty());
        let genres = app.dj_panel.genres.as_ref().expect("the list is open");
        let why = "Auto DJ needs a server — connect to one first.";
        assert_eq!((genres.loading, genres.failed.as_deref()), (false, Some(why)));
    }
}

/// `id` did not answer its Connect, or took no such password.
fn did_not_answer(id: &str) -> Event {
    Event::ConnectFailed { id: id.into(), why: "no answer".into() }
}

/// A Connect answered, as the worker says it: `id` is the server browsed.
fn connected_to(server: &str, id: &str, token: &str) -> Event {
    let ping = Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() });
    Event::Connected { server: server.into(), id: id.into(), username: None, token: Some(token.into()), ping }
}

/// Nas' answer to an account that sees `libraries` there.
fn connected_seeing(libraries: &[&str]) -> Event {
    let mut answer = connected_to(ATTIC, &nas(), "at");
    let Event::Connected { ping, .. } = &mut answer else { unreachable!() };
    ping.vpaths = libraries.iter().map(|name| name.to_string()).collect();
    answer
}

/// The user went on to another server before the first had answered: the late
/// answer seated the first one all the same, its folder asked for and its
/// waits begun, under a Connect still out for the second. A tunnel that
/// second one waited for then connected the first one through it, with the
/// first one's token.
#[test]
fn a_server_answering_after_the_session_went_on_seats_nothing() {
    for (server, id, token) in [(NAS_BRIDGE, nas(), "guest-T1"), (ATTIC, nas(), "at"), (ATTIC, ATTIC.into(), "at")] {
        let mut app = reaching_nas_directly();
        app.adopt_server(office_session(), None);
        let effects = app.apply_event(connected_to(server, &id, token));
        assert!(effects.is_empty(), "{id}: {effects:?}");
        assert!(!app.connected && app.connecting, "{id}: office has not answered");
        app.apply_event(did_not_answer(OFFICE));
        assert_eq!((app.session.server_id.as_str(), app.session.peer.clone()), (OFFICE, None), "{id}");
        assert_eq!(connects(&app.reconnect()), [(OFFICE.to_string(), None, Some("ot".to_string()))], "{id}");
        app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
        assert!(app.connected);
    }
}

/// A server left while its tunnel was still being dialled: the tunnel came up
/// all the same, and the server picked since was connected through it, its
/// own token handed to the one left. A dial that failed ended the wait for
/// the server picked, in words about the last.
#[test]
fn a_tunnel_dialled_for_a_server_left_connects_nothing() {
    let bridge = "http://127.0.0.1:4242";
    let session = || Session {
        server_id: FARAWAY.into(),
        token: Some("t".into()),
        tunnel_code: Some("mstr1:far".into()),
        ..Default::default()
    };
    let dialling = || {
        let mut app = connected_app();
        app.servers.push(faraway());
        let effects = app.adopt_server(session(), None);
        assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]), "{effects:?}");
        app
    };
    let up = || Event::TunnelUp { id: FARAWAY.into(), local_url: bridge.into(), local_token: "lt".into() };

    let mut app = dialling();
    assert_eq!(connects(&app.adopt_server(office_session(), None)), [(OFFICE.to_string(), None, Some("ot".to_string()))]);
    let effects = app.apply_event(up());
    assert!(connects(&effects).is_empty(), "office's token is for office: {effects:?}");
    assert_eq!(app.session.server, OFFICE);

    let mut app = dialling();
    app.adopt_server(office_session(), None);
    app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: true, why: "wrong or rotated".into() });
    assert!(app.connecting && app.message.is_none(), "office has not answered: {:?}", app.message);

    // Seated by its answer alone, as the server of a pasted code is.
    let mut app = dialling();
    app.connecting = false;
    app.apply_event(connected_to(ATTIC, ATTIC, "at"));
    assert_eq!(app.session.server_id, ATTIC);
    let effects = app.apply_event(up());
    assert!(connects(&effects).is_empty(), "attic's is for attic: {effects:?}");

    // Left, and picked again before it was up: it is waited for again.
    let mut app = dialling();
    app.adopt_server(office_session(), None);
    app.adopt_server(session(), None);
    assert_eq!(connects(&app.apply_event(up())), [(bridge.to_string(), None, Some("t".to_string()))]);
}

/// The columns behind Files and the library outlived the server they were
/// walked on: with a folder open there, the next server stood at its top with
/// the way back lit, and Back put the last one's folders under its name. So
/// did a folder being opened as the server was left: the next one's failure
/// put the last one's path back, and Try again opened the next one there.
#[test]
fn nothing_behind_the_rooms_goes_on_to_the_next_server() {
    let on_attic = || {
        let mut app = federated_app();
        app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
        open_an_album(&mut app);
        open_a_folder(&mut app);
        app
    };
    let rows = |app: &App| app.files.entries.iter().map(|e| e.label().to_string()).collect::<Vec<_>>();

    let mut app = on_attic();
    app.apply_event(listed(&app, listing("music/Air", &["Moon"], &[])));
    assert!(app.files_has_back() && !app.library.trail.is_empty());
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    app.apply_event(listed(&app, listing("music", &["Boards"], &[])));
    assert!(!app.files_has_back(), "nas is at its top: {:?}", app.path);
    assert!(app.library.trail.is_empty());
    let before = rows(&app);
    app.handle_action(Action::Back);
    assert_eq!(rows(&app), before, "attic's folders under nas's name");

    let mut app = on_attic();
    app.adopt_server(nas_session(), None);
    app.apply_event(did_not_answer(&nas()));
    assert_eq!((app.path.as_str(), rows(&app).len()), ("", 0), "nas has shown nothing yet");
    assert_eq!(connects(&app.reconnect()), through_attic());
    let its_top = |app: &App| [folder_ask(app, crate::api::BEST_START)];
    assert_eq!(rooms_asked(&app.apply_event(connected_to(ATTIC, &nas(), "at"))), its_top(&app));

    // Seated by its answer alone, as the server of a pasted code is: at its
    // top, or where the shell knows that it was left. That is said of this
    // one alone.
    let mut app = on_attic();
    app.filtering = true;
    assert_eq!(rooms_asked(&app.apply_event(connected_to(OFFICE, OFFICE, "ot"))), its_top(&app));
    assert!(!app.filtering, "the next key is no letter of attic's filter");
    app.opens_at = Some("music/Moon".into());
    assert_eq!(rooms_asked(&app.apply_event(connected_to(ATTIC, ATTIC, "at"))), [folder_ask(&app, "music/Moon")]);
    assert_eq!(rooms_asked(&app.apply_event(connected_to(OFFICE, OFFICE, "ot"))), its_top(&app));
}

/// A server reached once the last one's pairing code had been found gone was
/// asked for that one's folder, with its token, and saved with its account.
#[test]
fn a_server_opened_after_one_whose_code_is_gone_carries_nothing_of_it() {
    let mut app = App::new(Some(ATTIC.into()), Some("at".into()), Some("paul".into()));
    app.session.server_id = FARAWAY.into();
    app.path = "music/Air".into();
    assert!(app.begin().is_empty() && app.session.server_id.is_empty());
    let (id, ping) = (OFFICE.to_string(), Box::default());
    let answered = Event::Connected { server: OFFICE.into(), id, username: None, token: None, ping };
    assert_eq!(rooms_asked(&app.apply_event(answered)), [folder_ask(&app, crate::api::BEST_START)]);
    assert!(app.session.token.is_none() && app.session.username.is_none());
}

/// The first folder after a sign-in has whatever name it comes by, so one
/// asked for before, and only then on its way, was taken for it: Files opened
/// at a folder that had been left again, and the one it had asked for was let
/// go by.
#[test]
fn a_new_sign_in_opens_files_at_the_folder_it_asks_for() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("music".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
    app.files.state.select(Some(0));
    assert_eq!(rooms_asked(&app.handle_action(Action::Activate)), [folder_ask(&app, "music/Air")]);
    let late = listed(&app, listing("music/Air", &["Moon"], &[]));
    app.handle_action(Action::Back);
    app.apply_event(refused(&app));
    assert!(!app.connected && app.path == "music");
    assert_eq!(rooms_asked(&app.apply_event(connected_to(ATTIC, &nas(), "anew"))), [folder_ask(&app, "music")]);
    app.apply_event(late);
    assert!(app.files.loading && app.path == "music", "{:?}", app.path);
    app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
    assert_eq!((app.path.as_str(), labels(&app), app.files.loading), ("music", vec!["Air", "Cassini"], false));
}

/// Back, pressed while a server's first folder was being opened, was undone
/// as that answered: it was taken, whatever folder it was of, and the one
/// Back had asked for was then let go by.
#[test]
fn back_holds_while_a_servers_first_folder_is_being_opened() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("music/Air".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music")]);
    app.apply_event(listed(&app, listing("music/Air", &["Moon"], &[])));
    assert!(app.files.loading && app.path == "music", "{:?}", app.path);
    app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
    assert!(!app.files.loading && app.path == "music");

    // Nor does the first folder's own failure undo it.
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("music/Gone".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    app.handle_action(Action::Back);
    app.message = None;
    app.apply_event(folder_failed(&app, "music/Gone"));
    assert!(app.files.loading && app.message.is_none(), "the one above is on its way");
    app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
    assert_eq!((app.path.as_str(), app.files.entries.is_empty()), ("music", false));

    // With no folder named yet there is nothing above. The list of libraries
    // was asked for, and where that came first it stood under the name of the
    // only one there is.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert!(rooms_asked(&app.handle_action(Action::Back)).is_empty());
    app.apply_event(listed(&app, listing("music", &["Air"], &[])));
    assert!(!app.files.loading && app.path == "music", "{:?}", app.path);

    // Where an error had said that it did not come, Back asks for the top,
    // the one library there is: its list stood under that library's name
    // after one step in and one out.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert!(!app.files_has_back());
    app.apply_event(folder_failed(&app, crate::api::BEST_START));
    app.connected = false;
    assert!(!app.files_has_back(), "nobody is there to ask");
    app.connected = true;
    assert!(app.files_has_back());
    app.files.apply_filter("a".into());
    assert!(app.files_has_back(), "a filter over no rows hides none");
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music")]);
    app.apply_event(listed(&app, listing("music", &["Air"], &[])));
    assert_eq!((app.path.as_str(), labels(&app), app.files_has_back()), ("music", vec!["Air"], false));

    // A saved `/` opens the list of the libraries, and a list of one is a
    // top as well: Back stood over it.
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("/".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert!(!app.files_has_back() && rooms_asked(&app.handle_action(Action::Back)).is_empty());
    app.apply_event(listed(&app, listing("/", &["music"], &[])));
    assert!(rooms_asked(&app.handle_action(Action::Back)).is_empty());
    assert_eq!((app.path.as_str(), labels(&app), app.files_has_back()), ("", vec!["music"], false));
    app.files.apply_filter("no such one".into());
    assert!(app.files.entries.is_empty() && !app.files_has_back(), "nor over a filter that finds nothing");
    // Where that did not come either, the library itself is asked for.
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("/".into()));
    let first = rooms_asked(&app.apply_event(connected_to(ATTIC, &nas(), "at"))).pop().expect("its first folder");
    app.apply_event(came_to_nothing(first));
    assert!(app.files_has_back());
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music")]);
}

/// Back out of the folder a server was opened in has no column to show. Where
/// the folder above did not come, the rows of the one left stood under its
/// name for good. They are back then, under their own. While it is on its way
/// there are none: the window said "listing…", and Play took them unseen.
#[test]
fn a_back_that_fails_leaves_the_folder_it_was_pressed_in() {
    let back = || {
        let mut app = federated_app();
        app.adopt_server(nas_session(), Some("music/Air/Live".into()));
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        app.apply_event(listed(&app, listing("music/Air/Live", &["Moon"], &[])));
        assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music/Air")]);
        app
    };
    let failed = |app: &mut App, above: &str| {
        app.apply_event(folder_failed(app, above));
        let rows: Vec<&str> = app.files.entries.iter().filter(|e| matches!(e, Entry::Dir { .. })).map(Entry::label).collect();
        assert_eq!((app.path.as_str(), rows, app.files.trail.len()), ("music/Air/Live", vec!["Moon"], 0));
        assert!(!app.files.loading && app.files.filter.is_empty() && app.files.unfiltered.is_none());
    };
    let mut app = back();
    assert!(app.files.entries.is_empty());
    failed(&mut app, "music/Air");
    // It was pressed twice, with nothing answered in between.
    let mut app = back();
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music")]);
    failed(&mut app, "music");
    // A filter was typed meanwhile, against nothing: it hid the rows.
    let mut app = back();
    app.files.apply_filter("air".into());
    failed(&mut app, "music/Air");
    // Answered, it stands whatever fails later.
    let mut app = back();
    app.apply_event(listed(&app, listing("music/Air", &["Live"], &[])));
    app.apply_event(Event::Error("a cover failed".into()));
    assert_eq!(app.path, "music/Air");
}

/// The folder a server was left in can be gone by the next visit, and the one
/// above it as well. Back was undone as that failed, though nothing of the
/// first had ever been shown: it asked for it again with every press, and no
/// other way led out of there. Above the top there is nothing to climb to:
/// where that does not come, it is asked for again from where Back was.
#[test]
fn back_climbs_out_of_a_folder_that_is_gone_with_the_one_above() {
    for jumped in [false, true] {
        let mut app = federated_app();
        app.adopt_server(nas_session(), (!jumped).then(|| "music/Old/Live".into()));
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        if jumped {
            app.apply_event(listed(&app, listing("music", &["Air"], &[])));
            let effects = app.jump_to_folder("music/Old/Live".into());
            app.note_pending(&effects);
            assert_eq!(rooms_asked(&effects), [folder_ask(&app, "music/Old/Live")]);
        }
        app.apply_event(folder_failed(&app, "music/Old/Live"));
        for above in ["music/Old", "music", "music"] {
            assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, above)], "jumped: {jumped}");
            app.apply_event(folder_failed(&app, above));
            assert!(app.path == "music/Old" && app.files_has_back() && !app.files.loading, "{:?}", app.path);
        }
        app.handle_action(Action::Back);
        app.apply_event(listed(&app, listing("music", &["Air"], &[])));
        assert_eq!((app.path.as_str(), labels(&app), app.files_has_back()), ("music", vec!["Air"], false));
    }
}

/// With rows to go back to, Back was undone wherever the folder above did not
/// come, and the next press asked for that one again: where it is gone for
/// good, or the account signed in now does not see it, none led out of there.
/// It is asked for once more, for the line may have failed, and the press
/// after that goes on from there.
#[test]
fn back_goes_on_past_a_folder_above_that_does_not_come() {
    let comes = |app: &mut App, path: &str, rows: &[&str]| app.apply_event(listed(app, listing(path, rows, &[])));
    let opened = || {
        let mut app = federated_app();
        app.adopt_server(nas_session(), Some("music/Band/Old/Live".into()));
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        comes(&mut app, "music/Band/Old/Live", &["Moon"]);
        app
    };
    let mut app = opened();
    let fails = |app: &mut App, above: &str| {
        assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(app, above)]);
        app.apply_event(folder_failed(app, above));
        assert_eq!((app.path.as_str(), labels(app)), ("music/Band/Old/Live", vec!["..", "Moon"]));
    };
    for above in ["music/Band/Old", "music/Band/Old", "music/Band", "music/Band", "music", "music", "music"] {
        fails(&mut app, above);
        app.handle_action(Action::Down);
    }
    // A folder opened there since is not further out, whether it came or not,
    // and once it came Back starts anew.
    app.files.state.select(Some(1));
    app.handle_action(Action::Activate);
    app.apply_event(folder_failed(&app, "music/Band/Old/Live/Moon"));
    fails(&mut app, "music/Band/Old");
    fails(&mut app, "music/Band/Old");
    app.handle_action(Action::Activate);
    comes(&mut app, "music/Band/Old/Live/Moon", &["Deep"]);
    assert!(rooms_asked(&app.handle_action(Action::Back)).is_empty() && app.path == "music/Band/Old/Live");
    fails(&mut app, "music/Band/Old");
    fails(&mut app, "music/Band/Old");
    // It came after all, for an ask of before and too late to be shown: it is
    // there. Nor is it gone for the next account, which may see it.
    app.handle_action(Action::Down);
    comes(&mut app, "music/Band/Old", &["Live"]);
    assert_eq!((app.path.as_str(), labels(&app)), ("music/Band/Old/Live", vec!["..", "Moon"]));
    fails(&mut app, "music/Band/Old");
    fails(&mut app, "music/Band/Old");
    app.apply_event(connected_seeing(&["music", "podcasts"]));
    fails(&mut app, "music/Band/Old");
    fails(&mut app, "music/Band/Old");
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music/Band")]);
    comes(&mut app, "music/Band", &["Old"]);
    assert_eq!((app.path.as_str(), labels(&app), app.files_has_back()), ("music/Band", vec!["..", "Old"], true));
    // Pressed twice before anything answered, it is the second one's folder
    // that is asked for once more, and the one above that after it.
    let mut app = opened();
    assert_eq!(rooms_asked(&app.handle_action(Action::Back)), [folder_ask(&app, "music/Band/Old")]);
    for above in ["music/Band", "music/Band", "music"] {
        fails(&mut app, above);
    }
}

/// The list of the libraries stood under the name of a server's only one: Back
/// from there, and from any folder where the account signed in next sees that
/// one alone. It has a name of its own, and is behind no library that is the
/// only one. What another account was shown is not the way back.
#[test]
fn the_list_of_the_libraries_never_stands_under_the_name_of_one() {
    let comes = |app: &mut App, path: &str, rows: &[&str]| app.apply_event(listed(app, listing(path, rows, &[])));
    let open = |app: &mut App, row: &str, path: &str| {
        app.files.state.select(app.files.entries.iter().position(|e| e.label() == row));
        assert_eq!(rooms_asked(&app.handle_action(Action::Activate)), [folder_ask(app, path)]);
    };
    let back = |app: &mut App| rooms_asked(&app.handle_action(Action::Back));
    let shown = |app: &App| (app.path.clone(), labels(app).join(" "), app.files_has_back());
    let at_the_only_one = || ("music".to_string(), "Air".to_string(), false);
    // One library, and its list opened by a saved `/`. Back before the
    // library has come leads to that list again, and stays there.
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("/".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    comes(&mut app, "/", &["music"]);
    for signed_in_anew in [false, true] {
        open(&mut app, "music", "music");
        if signed_in_anew {
            app.apply_event(refused_to("at"));
            app.apply_event(connected_to(ATTIC, &nas(), "at"));
        }
        assert!(back(&mut app).is_empty());
        for _ in 0..2 {
            assert_eq!(shown(&app), (String::new(), "music".into(), false), "signed in anew: {signed_in_anew}");
            comes(&mut app, "music", &["Air"]);
        }
    }
    open(&mut app, "music", "music");
    comes(&mut app, "music", &["Air"]);
    assert_eq!(shown(&app), at_the_only_one());
    assert!(back(&mut app).is_empty());
    assert_eq!(shown(&app), at_the_only_one());
    // Two, and the account that signs in next sees one of them: from its top,
    // from a folder in it, and from the other one, which it does not see.
    for (row, inside) in [("music", false), ("music", true), ("podcasts", false)] {
        for came in [None, Some(false), Some(true)] {
            let mut app = federated_app();
            app.adopt_server(nas_session(), None);
            app.apply_event(connected_seeing(&["music", "podcasts"]));
            comes(&mut app, "", &["music", "podcasts"]);
            open(&mut app, row, row);
            comes(&mut app, row, &["Air"]);
            assert_eq!(shown(&app), (row.into(), ".. Air".into(), true));
            if inside {
                open(&mut app, "Air", "music/Air");
                comes(&mut app, "music/Air", &["Moon"]);
            }
            app.apply_event(refused_to("at"));
            let opening = rooms_asked(&app.apply_event(connected_seeing(&["music"]))).pop().expect("its folder");
            // The folder is on its way still, or it failed, or it came.
            match came {
                None => Vec::new(),
                Some(true) if inside => comes(&mut app, "music/Air", &["Moon"]),
                Some(true) if row == "music" => comes(&mut app, row, &["Air"]),
                Some(_) => app.apply_event(came_to_nothing(opening)),
            };
            let at_its_top = row == "music" && !inside;
            assert_eq!(app.files_has_back(), !at_its_top, "{row}, inside: {inside}, came: {came:?}");
            let asked = if at_its_top { vec![] } else { vec![folder_ask(&app, "music")] };
            assert_eq!(back(&mut app), asked, "{row}, inside: {inside}, came: {came:?}");
            comes(&mut app, "music", &["Air"]);
            assert_eq!(shown(&app), at_the_only_one());
            assert!(back(&mut app).is_empty());
            assert_eq!(shown(&app), at_the_only_one());
        }
    }
    // At the list as it signs in, whose rows stand until the first folder has
    // been listed. One of them is opened, and left again.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_seeing(&["music", "podcasts"]));
    comes(&mut app, "", &["music", "podcasts"]);
    app.apply_event(refused_to("at"));
    app.apply_event(connected_seeing(&["music"]));
    open(&mut app, "podcasts", "podcasts");
    comes(&mut app, "music", &["Air"]);
    assert!(back(&mut app).is_empty());
    assert_eq!(shown(&app), (String::new(), "music podcasts".into(), false));
    // Two all along. The folder that was on its way as it signed in anew was
    // asked for twice. The first ask failed and put it back, and the second
    // lands after a key: the column it was opened from went with the first.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_seeing(&["music", "podcasts"]));
    comes(&mut app, "", &["music", "podcasts"]);
    open(&mut app, "music", "music");
    comes(&mut app, "music", &["Air"]);
    open(&mut app, "Air", "music/Air");
    app.apply_event(refused_to("at"));
    app.apply_event(connected_seeing(&["music", "podcasts"]));
    app.apply_event(folder_failed(&app, "music/Air"));
    app.handle_action(Action::Down);
    comes(&mut app, "music/Air", &["Moon"]);
    assert_eq!(shown(&app), ("music/Air".into(), ".. Moon".into(), true));
    assert_eq!(back(&mut app), [folder_ask(&app, "music")], "asked for, and not the list in its place");
}

/// A folder asked for twice may come although the first ask failed. That had
/// put the way into it back, or a Back, and the folder was thrown away as it
/// came.
#[test]
fn a_folder_is_shown_although_its_first_asks_failure_had_put_the_way_there_back() {
    let comes = |app: &mut App, path: &str, rows: &[&str]| {
        app.apply_event(listed(app, listing(path, rows, &[])));
    };
    let opened = || {
        let mut app = federated_app();
        app.adopt_server(nas_session(), Some("music/Air".into()));
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        comes(&mut app, "music/Air", &["Live", "Moon"]);
        app
    };
    let open = |app: &mut App, row: &str| {
        app.files.state.select(app.files.entries.iter().position(|e| e.label() == row));
        assert_eq!(rooms_asked(&app.handle_action(Action::Activate)), [folder_ask(app, format!("music/Air/{row}"))]);
    };
    let shown = |app: &App| (app.path.clone(), labels(app).join(" "), app.files.trail.len());
    let failed = |app: &mut App, folder: &str| {
        app.apply_event(folder_failed(app, folder));
        assert_eq!(shown(app), ("music/Air".into(), ".. Live Moon".into(), 0));
    };
    // Further in, and Back is answered from the column.
    let mut app = opened();
    open(&mut app, "Moon");
    failed(&mut app, "music/Air/Moon");
    comes(&mut app, "music/Air/Moon", &["Deep"]);
    assert_eq!(shown(&app), ("music/Air/Moon".into(), ".. Deep".into(), 1));
    app.handle_action(Action::Back);
    assert_eq!(shown(&app), ("music/Air".into(), ".. Live Moon".into(), 0));
    // Further out.
    let mut app = opened();
    app.handle_action(Action::Back);
    failed(&mut app, "music");
    comes(&mut app, "music", &["Air"]);
    assert_eq!(shown(&app), ("music".into(), "Air".into(), 0));
    // Signed in to the server again as it was on its way.
    let mut app = opened();
    open(&mut app, "Moon");
    app.apply_event(refused_to("at"));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    failed(&mut app, "music/Air/Moon");
    comes(&mut app, "music/Air/Moon", &["Deep"]);
    assert_eq!(shown(&app), ("music/Air/Moon".into(), ".. Deep".into(), 1));
    // Not once the rows that were put back are in use, or something else was
    // opened, though that is left again.
    for walked in [true, false] {
        let mut app = opened();
        open(&mut app, "Moon");
        failed(&mut app, "music/Air/Moon");
        if walked {
            app.handle_action(Action::Down);
        } else {
            open(&mut app, "Live");
            app.handle_action(Action::Back);
        }
        comes(&mut app, "music/Air/Moon", &["Deep"]);
        assert_eq!(shown(&app), ("music/Air".into(), ".. Live Moon".into(), 0), "walked: {walked}");
    }
}

/// Signed in to the same server again, the rows are the ones of before until
/// its folder has been listed anew. One of theirs that was opened meanwhile
/// was left again as that came, and Back then showed them under the name of
/// the folder above.
#[test]
fn a_row_opened_before_its_folder_is_listed_again_stays_open() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), Some("music/Air".into()));
    for _ in 0..2 {
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        if app.files.entries.is_empty() {
            app.apply_event(listed(&app, listing("music/Air", &["Moon"], &[])));
        }
    }
    app.files.state.select(Some(1));
    assert_eq!(rooms_asked(&app.handle_action(Action::Activate)), [folder_ask(&app, "music/Air/Moon")]);
    app.apply_event(listed(&app, listing("music/Air", &["Moon"], &[])));
    app.apply_event(listed(&app, listing("music/Air/Moon", &["Deep"], &[])));
    assert_eq!((app.path.as_str(), labels(&app), app.files.trail.len()), ("music/Air/Moon", vec!["..", "Deep"], 1));
}

/// Two servers have a "music" each. The listing of the one that was left came
/// while the next one's first folder was on its way, was taken for that, and
/// stood there under its name.
#[test]
fn a_folder_of_the_server_left_never_stands_in_the_next_ones() {
    for (what, opens_at) in [("its top", None), ("the same folder", Some("music"))] {
        let mut app = federated_app();
        let late = listed(&app, listing("music", &["Attic's own"], &[]));
        app.adopt_server(nas_session(), opens_at.map(str::to_string));
        app.apply_event(connected_to(ATTIC, &nas(), "at"));
        app.room_asks.renewals = 1;
        app.apply_event(late);
        assert!(app.files.loading && app.files.entries.is_empty(), "{what}: {:?}", labels(&app));
        assert_eq!(app.room_asks.renewals, 1, "{what}: nor does it say that this one's ticket is good");
        app.apply_event(listed(&app, listing("music", &["Boards"], &[])));
        assert_eq!((labels(&app), app.files.loading), (vec!["Boards"], false), "{what}");
        assert_eq!(app.room_asks.renewals, 0, "{what}");
    }
}

/// A jump, as Show in folder and a torrent's receipt make one, is the last
/// move in Files. The way back from a row opened just before it was kept, so
/// where the folder jumped to did not come, Files went back to the one that
/// row was in. And a server's first folder, still on its way, took its place.
#[test]
fn a_jump_to_a_folder_stands_whatever_files_was_at() {
    let mut app = federated_app();
    app.apply_event(listed(&app, listing("music", &["Air"], &[])));
    open_a_folder(&mut app);
    let effects = app.jump_to_folder("music/Moon".into());
    app.note_pending(&effects);
    assert_eq!(rooms_asked(&effects), [folder_ask(&app, "music/Moon")]);
    app.apply_event(folder_failed(&app, "music/Moon"));
    assert_eq!((app.path.as_str(), app.files.loading), ("music/Moon", false));

    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    let effects = app.jump_to_folder("music/Moon".into());
    app.note_pending(&effects);
    app.apply_event(listed(&app, listing("music", &["Air", "Moon"], &[])));
    assert!(app.files.loading && app.path == "music/Moon", "{:?}", app.path);
    app.apply_event(listed(&app, listing("music/Moon", &["Deep"], &[])));
    assert_eq!((app.path.as_str(), labels(&app)), ("music/Moon", vec!["..", "Deep"]));
}

/// A playlist that the server would not rename.
fn not_renamed() -> Event {
    came_to_nothing(ApiCmd::RenamePlaylist { from: "Road".into(), to: "Night".into() })
}

/// Any error ended every wait there was. A seek refused, or a playlist not
/// renamed, put back the way into the folder that was on its way: the press
/// on its row was lost.
#[test]
fn a_folder_on_its_way_outlasts_whatever_else_goes_wrong() {
    let mut app = federated_app();
    app.apply_event(listed(&app, listing("music", &["Air"], &[])));
    open_a_folder(&mut app);
    for (event, says) in [(Event::Error("cannot seek".into()), "cannot seek"), (not_renamed(), "no answer")] {
        app.apply_event(event);
        let said = app.message.as_ref().map(|m| (m.text.as_str(), m.kind));
        assert_eq!(said, Some((says, MessageKind::Error)), "it is said all the same");
        assert!(app.files.loading && app.path == "music/Air", "{says}: {:?}", app.path);
    }
    app.apply_event(listed(&app, listing("music/Air", &["Moon"], &[])));
    assert_eq!((app.path.as_str(), labels(&app), app.files.trail.len()), ("music/Air", vec!["..", "Moon"], 1));
}

/// Two servers have a "music" each, and a list of albums. What the one that
/// was left did not answer ended the waits for the next one's, by the same
/// name, and was said over it.
#[test]
fn what_the_server_left_did_not_answer_ends_no_wait_of_the_next_ones() {
    let albums = LibraryNode::Albums(crate::api::types::MoodFilter::NONE);
    let mut app = federated_app();
    let late = [folder_failed(&app, "music"), list_failed(&app, albums.clone(), Tab::Library)];
    app.adopt_server(nas_session(), Some("music".into()));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    open_the_albums(&mut app);
    app.message = None;
    for failure in late {
        let what = format!("{failure:?}");
        app.apply_event(failure);
        assert!(app.files.loading && app.library.loading && app.message.is_none(), "{what}: {:?}", app.message);
    }
    // Its own end them.
    app.apply_event(folder_failed(&app, "music"));
    assert!(!app.files.loading && app.library.loading);
    app.apply_event(list_failed(&app, albums, Tab::Library));
    assert!(!app.library.loading);
}

/// One mood was chosen, and another before that one's list had come. The
/// first one's failure put the choice back to what the rows had been asked
/// under, and the list of the second was thrown away as it came.
#[test]
fn a_mood_that_fails_leaves_the_one_chosen_after_it() {
    use crate::api::types::{MoodFilter, MoodLevel, MoodScale};
    let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    let strict = relaxed.with_level(MoodLevel::Strict);
    let mut app = connected_app();
    let _ = app.open_library_node(LibraryNode::Rated(MoodFilter::NONE), true);
    let generation = app.session_gen();
    let land = |app: &mut App, moods: MoodFilter, data: LibraryData| {
        app.apply_event(Event::Library { generation, dest: Tab::Library, node: LibraryNode::Rated(moods), data })
    };
    land(&mut app, MoodFilter::NONE, LibraryData::Tracks(vec![track("demo/a.mp3")]));
    for moods in [relaxed, strict] {
        let effects = app.switch_moods(moods);
        app.note_pending(&effects);
    }
    app.apply_event(list_failed(&app, LibraryNode::Rated(relaxed), Tab::Library));
    assert_eq!(app.library_node(), &LibraryNode::Rated(strict));
    assert!(app.library.loading && app.mood_ask_out() && !app.moods_put_back && app.message.is_none());
    land(&mut app, strict, LibraryData::Songs(mood_songs(&[("demo/Host.mp3", Some(0.865))])));
    assert_eq!((song_rows(&app.library), app.library.loading), (vec!["Host".to_string()], false));
}

/// The same artist is on its way in the Search tab and in the Library. One
/// ask's failure ended both waits, and the other room said "(nothing here)"
/// until its rows came.
#[test]
fn an_artist_out_in_two_rooms_fails_in_the_one_it_was_asked_for() {
    for library_fails in [true, false] {
        let mut app = federated_app();
        open_a_found_artist(&mut app);
        let SearchNode::Library(artist) = app.search_node().clone() else { panic!("no artist was opened") };
        let effects = app.open_library_node(artist, true);
        app.note_pending(&effects);
        let failure = if library_fails { library_failed(&app) } else { found_artist_failed(&app) };
        app.apply_event(failure);
        assert_eq!((app.library.loading, app.search.loading), (!library_fails, library_fails));
    }
}

/// A list left before it had come failed, and that was said over the one
/// opened since. Nobody waits for it. A playlist that was not saved is said
/// always: it is not there, and no room shows that.
#[test]
fn a_list_since_left_fails_in_silence_and_a_playlist_not_saved_never_does() {
    use crate::api::types::MoodFilter;
    let mut app = connected_app();
    open_the_albums(&mut app);
    let effects = app.open_library_node(LibraryNode::Recent(MoodFilter::NONE), true);
    app.note_pending(&effects);
    app.apply_event(list_failed(&app, LibraryNode::Albums(MoodFilter::NONE), Tab::Library));
    assert!(app.library.loading && app.message.is_none(), "{:?}", app.message);
    app.apply_event(came_to_nothing(ApiCmd::SavePlaylist { name: "Road".into(), files: vec!["a".into()] }));
    assert_eq!(app.message.as_ref().map(|m| (m.text.as_str(), m.kind)), Some(("no answer", MessageKind::Error)));
}

/// A genre was on its way as another room was opened from what is in hand.
/// What the genre then came to was dropped, as it has to be, and "loading
/// Ambient…" stood over the other room's rows until something else was said.
#[test]
fn no_line_says_loading_over_a_list_that_was_in_hand() {
    let genres = LibraryNode::Genres(GenreSource::Tag);
    for (wall, fails) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut app = connected_app();
        open_an_album(&mut app);
        let effects = app.open_library_node(genres.clone(), true);
        app.note_pending(&effects);
        let ambient = crate::api::types::Genre { name: "Ambient".into(), track_count: None };
        app.apply_event(Event::Library {
            generation: app.session_gen(),
            node: genres.clone(),
            dest: Tab::Library,
            data: LibraryData::Genres(GenreList { genres: vec![ambient], ..Default::default() }),
        });
        app.library.state.select(app.library.entries.iter().position(|e| matches!(e, Entry::Node { .. })));
        app.handle_action(Action::Activate);
        let genre = app.library_node().clone();
        assert!(app.message.as_ref().is_some_and(|m| m.text.starts_with("loading Ambient")), "{:?}", app.message);
        if wall {
            app.seat_albums_from_cache();
        } else {
            assert!(app.open_library_node(genres.clone(), true).is_empty(), "nothing is asked");
        }
        let left = if fails {
            list_failed(&app, genre, Tab::Library)
        } else {
            let data = LibraryData::Tracks(vec![track("a")]);
            Event::Library { generation: app.session_gen(), node: genre, dest: Tab::Library, data }
        };
        app.apply_event(left);
        assert!(app.message.is_none(), "wall: {wall}, fails: {fails}: {:?}", app.message);
        assert!(!app.library.loading);
    }
}

/// The folder of a server that never came stood as "listing…", with nothing
/// asked: where its tunnel did not open or closed again, and where the code
/// that opens it was gone.
#[test]
fn a_server_no_tunnel_leads_to_leaves_no_folder_loading() {
    let not_opened = Event::TunnelFailed { id: FARAWAY.into(), rejected: false, why: "no answer".into() };
    let ends = [
        ("no code", None, None),
        ("not opened", Some("mstr1:far"), Some(not_opened)),
        ("closed", Some("mstr1:far"), Some(Event::TunnelClosed { id: FARAWAY.into() })),
    ];
    for (how, code, end) in ends {
        let mut app = connected_app();
        let tunnel_code = code.map(str::to_string);
        app.adopt_server(Session { server_id: FARAWAY.into(), tunnel_code, ..Default::default() }, None);
        if let Some(end) = end {
            assert!(app.files.loading && app.connecting, "{how}: it is waited for");
            app.apply_event(end);
        }
        assert!(!app.files.loading && !app.connecting, "{how}");
    }
}

/// A path from "a" to "b" on its way.
fn plotting() -> App {
    let mut app = connected_app();
    app.sonic.set_side(SonicSide::Start, Some(track("a")));
    app.sonic.set_side(SonicSide::End, Some(track("b")));
    assert!(!app.build_sonic_path().is_empty() && app.sonic.pending);
    app
}

/// The path said that none was found while it was still being plotted, for
/// another pair's had failed. An end changed meanwhile left "plotting…" for
/// good, as the answer was one to drop. One that was cleared is no other end.
#[test]
fn a_path_waits_for_its_own_answer_and_for_no_other() {
    let road = |app: &App, end: &str| {
        came_to_nothing(ApiCmd::Journey { start: "a".into(), end: end.into(), length: app.sonic.length })
    };
    let mut app = plotting();
    app.apply_event(road(&app, "c"));
    assert!(app.sonic.pending && app.message.is_none(), "{:?}", app.message);
    app.apply_event(road(&app, "b"));
    assert!(!app.sonic.pending && app.message.is_some());

    let mut app = plotting();
    app.sonic.set_side(SonicSide::End, None);
    app.apply_event(road(&app, "b"));
    assert!(!app.sonic.pending, "cleared");

    let mut app = plotting();
    app.capture_sonic_side(SonicSide::End, track("c"));
    assert!(!app.sonic.pending, "changed");
}

/// Another end chosen in the results asks for the path to it at once (the
/// sonic-path contract's clause 22), and the path to the old one, still on
/// its way, was shown under the new names as it came. It also ended the wait:
/// had the new one failed then, nothing would have said so. The last request
/// wins (clause 23).
#[test]
fn a_path_between_the_old_ends_is_not_shown_between_the_new() {
    let path = |end: &str, length: u32| Event::Journey {
        start: "a".into(),
        end: end.into(),
        length,
        stops: vec![stop("a", 0.0), stop(end, 1.0)],
        note: None,
        issue: crate::tui::worker::JourneyIssue::None,
    };
    let mut app = plotting();
    let length = app.sonic.length;
    app.capture_sonic_side(SonicSide::End, track("c"));
    assert!(!app.build_sonic_path().is_empty(), "asked for anew");
    app.apply_event(path("b", length));
    assert!(app.sonic.pending && app.sonic.stops.is_empty(), "the old path, and the wait for the new one stands");
    app.apply_event(path("c", length));
    let shown: Vec<&str> = app.sonic.stops.iter().map(|stop| stop.filepath.as_str()).collect();
    assert!(!app.sonic.pending && shown == ["a", "c"], "{shown:?}");
}

/// Why there is no path is asked of the server, and any error at all took
/// that for unanswered: the reason was dropped as it came.
#[test]
fn why_there_is_no_path_is_waited_for_whatever_else_goes_wrong() {
    let asking = || {
        let mut app = plotting();
        app.apply_event(Event::Journey {
            start: "a".into(),
            end: "b".into(),
            stops: Vec::new(),
            note: None,
            length: app.sonic.length,
            issue: crate::tui::worker::JourneyIssue::Disabled,
        });
        assert!(app.sonic.probe);
        app
    };
    let mut app = asking();
    app.apply_event(not_renamed());
    app.apply_event(Event::DiscoveryProbe { available: true, taste: false });
    assert_eq!(app.sonic.empty, SonicEmpty::ScanPending);
    let mut app = asking();
    app.apply_event(came_to_nothing(ApiCmd::DiscoveryProbe));
    assert!(!app.sonic.probe, "its own failure ends it");
}

/// A 401 says which token it refuses, and not what was asked with it. One
/// from another server, which Auto DJ plays from or a queued song is on,
/// ended the path on its way, the asking why there is none, and both of
/// Discover's halves. Each of them goes by the token it went out with.
#[test]
fn a_sign_in_refused_ends_what_was_asked_with_it_and_nothing_else() {
    let plot = |app: &mut App| {
        let asked = app.build_sonic_path();
        app.note_pending(&asked);
    };
    let mut app = taste_app();
    app.sonic.set_side(SonicSide::Start, Some(track("a")));
    app.sonic.set_side(SonicSide::End, Some(track("b")));
    plot(&mut app);
    let asked = app.taste_open();
    app.note_pending(&asked);
    app.apply_event(refused_to("another server's"));
    assert!(app.sonic.pending, "the path is on its way");
    assert!(app.taste.library.pending && app.taste.peers.pending, "and both halves are");

    // Signed in anew since, and the path asked for once more.
    app.session.token = Some("newer".into());
    plot(&mut app);
    app.apply_event(refused_to("tok"));
    assert!(app.sonic.pending, "asked with the token there is");
    assert!(!app.taste.asking(), "asked with the one refused");
    assert!(app.taste.library.failed.is_some() && app.taste.peers.failed.is_some(), "Try again is offered");
    app.session.token = Some("newest".into());
    app.apply_event(refused_to("newer"));
    assert!(!app.sonic.pending);

    // Why there is no path.
    let mut app = plotting();
    app.apply_event(Event::Journey {
        start: "a".into(),
        end: "b".into(),
        stops: Vec::new(),
        note: None,
        length: app.sonic.length,
        issue: crate::tui::worker::JourneyIssue::Disabled,
    });
    app.apply_event(refused_to("another server's"));
    assert!(app.sonic.probe, "the reason is on its way");
    app.session.token = Some("newer".into());
    app.apply_event(refused_to("tok"));
    assert!(!app.sonic.probe);

    // The session is over, and the worker still asks with its token.
    let mut app = plotting();
    app.apply_event(refused(&app));
    plot(&mut app);
    app.apply_event(refused_to("tok"));
    assert!(!app.sonic.pending, "nothing else would end it");
}

/// Any error ended the wait for the server picked, a cover's that would not
/// load too, and the peer left before it had answered was seated by its late
/// answer. Office is what was picked: it is waited for until it answers
/// itself, and where that says no it is the session still, and offline. The
/// worker's last client is the peer's then, and nothing is read by it.
#[test]
fn a_peer_answering_after_the_session_went_on_takes_no_seat() {
    for (server, token) in [(NAS_BRIDGE, "guest-T1"), (ATTIC, "at")] {
        let mut app = reaching_nas_directly();
        app.adopt_server(office_session(), None);
        app.apply_event(Event::Error("a cover failed".into()));
        assert!(app.apply_event(connected_to(server, &nas(), token)).is_empty(), "{server}");
        assert!(app.connecting, "{server}: office has not answered");
        assert!(app.apply_event(did_not_answer(OFFICE)).is_empty(), "{server}");
        assert_eq!((app.session.server_id.as_str(), &app.session.peer), (OFFICE, &None), "{server}");
        assert!(!app.connected && !app.connecting, "{server}");
        assert!(rooms_asked(&ticks(&mut app)).is_empty(), "{server}");
    }
}

/// Another account's answer, or another peer's of the same parent: whose wait
/// is over says the server it names, and no other's ends one. The parent asks
/// for both of its peers, with the one account.
#[test]
fn a_server_picked_is_waited_for_until_it_answers_itself() {
    let shed = crate::config::peer_identity(ATTIC, 5);
    let to_shed = || Session {
        server: ATTIC.into(),
        server_id: crate::config::peer_identity(ATTIC, 5),
        token: Some("at".into()),
        peer: Some((ATTIC.into(), 5)),
        ..Default::default()
    };
    for (session, picked) in [(office_session as fn() -> Session, OFFICE), (to_shed, shed.as_str())] {
        let mut app = reaching_nas_directly();
        let folder = folder_failed(&app, crate::api::BEST_START);
        app.adopt_server(session(), None);
        let late = [
            Event::Error("couldn't rename Road: gone".into()),
            folder,
            did_not_answer(&nas()),
            connected_to(ATTIC, &nas(), "at"),
            Event::NeedsLogin { server: ATTIC.into(), id: nas(), token: None },
        ];
        for event in late {
            let (what, names_no_ask) = (format!("{picked}: {event:?}"), matches!(event, Event::Error(_)));
            app.message = None;
            assert!(app.apply_event(event).is_empty(), "{what}");
            assert!(app.connecting && !app.connected, "{what}");
            assert_eq!(app.message.is_some(), names_no_ask, "{what}");
            assert_eq!(app.session.server_id, picked, "{what}");
        }
        app.message = None;
        app.apply_event(did_not_answer(picked));
        assert!(!app.connecting && app.message.as_ref().is_some_and(|m| m.text == "no answer"), "{picked}");
    }
}

/// A server can be asked twice, picked again before it has answered. Once it
/// is up, the failure of the other ask is no news of it.
#[test]
fn a_failure_after_the_session_is_up_is_not_told() {
    let mut app = federated_app();
    app.adopt_server(office_session(), None);
    app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
    app.message = None;
    assert!(app.apply_event(did_not_answer(OFFICE)).is_empty());
    assert!(app.connected && app.message.is_none(), "{:?}", app.message);
}

/// The sign-in that the window's form had sent was no wait to the App, for
/// the server's asking for it had ended that of the Connect. A server left
/// before it answered was seated over the one being signed in to, and so was
/// another peer of the same parent's.
#[test]
fn nobody_is_seated_over_the_server_that_is_being_signed_in_to() {
    let shed = crate::config::peer_identity(ATTIC, 5);
    for session in [attic_session as fn() -> Session, nas_session] {
        let mut app = federated_app();
        let folder = folder_ask(&app, crate::api::BEST_START);
        app.adopt_server(session(), None);
        let picked = app.session.server_id.clone();
        app.apply_event(Event::NeedsLogin { server: ATTIC.into(), id: picked.clone(), token: Some("at".into()) });
        assert!(!app.connecting, "it has answered");
        app.signing_in = true;
        for (server, late) in [(OFFICE, OFFICE), (ATTIC, ATTIC), (ATTIC, shed.as_str())] {
            if late == picked {
                continue;
            }
            assert!(app.apply_event(connected_to(server, late, "at")).is_empty(), "{late} over {picked}");
            app.apply_event(did_not_answer(late));
            app.apply_event(Event::Error("couldn't rename Road: gone".into()));
            app.apply_event(came_to_nothing(folder.clone()));
            assert!(app.signing_in && !app.connected, "{late} over {picked}");
            assert_eq!(app.session.server_id, picked);
        }
        app.apply_event(connected_to(ATTIC, &picked, "new"));
        assert!(app.connected && !app.signing_in, "{picked}");
        assert_eq!((app.session.server_id.as_str(), app.session.token.as_deref()), (picked.as_str(), Some("new")));
    }
}

/// With nothing asked for the session, a Connected is a pasted code's, whose
/// sign-in may come back as a peer. That was seated as a server of one's own:
/// it lost "read-only", its tunnel was wanted by nobody, and the guest
/// token's 401 opened a sign-in at another operator's server.
#[test]
fn a_peer_seated_by_its_answer_alone_is_the_peer() {
    for (server, token) in [(NAS_BRIDGE, "guest-T1"), (ATTIC, "at")] {
        let mut app = reaching_nas_directly();
        app.adopt_server(office_session(), None);
        app.apply_event(did_not_answer(OFFICE));
        app.apply_event(connected_to(server, &nas(), token));
        assert_eq!(app.session.peer, Some((ATTIC.to_string(), 3)), "{server}");
        assert_eq!((app.session.server_id.clone(), app.session.server.as_str()), (nas(), server));
        assert_eq!(app.capabilities, crate::api::types::Capabilities::default(), "{server}: pinned off");
        assert_eq!(app.session_is_direct(), server == NAS_BRIDGE);
        if server == NAS_BRIDGE {
            assert!(app.tunnel_targets().contains(&nas()), "its tunnel is the session's");
            app.apply_event(refused(&app));
            assert!(app.connected);
            no_form(&app);
        }
    }
    // The server picked answers after all, and is no peer.
    let mut app = reaching_nas_directly();
    app.adopt_server(office_session(), None);
    app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1"));
    app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
    assert_eq!((app.session.server_id.as_str(), app.session.peer.clone()), (OFFICE, None));
}

/// The parent picked while its peer's Connect was out, both answering in
/// their turn. Taken for the peer's own reconnect, the parent's answer left
/// the peer's name over the parent's folders.
#[test]
fn a_parent_answering_after_its_peer_is_seated_as_itself() {
    let mut app = reaching_nas_directly();
    app.adopt_server(attic_session(), None);
    app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1"));
    app.apply_event(connected_to(ATTIC, ATTIC, "at"));
    assert_eq!((app.session.server_id.as_str(), app.session.peer.clone()), (ATTIC, None));
    assert_eq!((app.session.server.as_str(), app.session.token.as_deref()), (ATTIC, Some("at")));
}

/// The parent was picked, and its peer before the parent had answered. The
/// parent's late answer connected the peer's session at the parent's own
/// address: its folders under the peer's name. And with a session connected,
/// the peer's refusal of its ticket had nothing go on through the parent.
#[test]
fn a_parents_late_answer_does_not_stand_for_its_peers() {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    app.adopt_server(attic_session(), None);
    app.adopt_server(nas_session(), Some("music".into()));
    let effects = app.apply_event(connected_to(ATTIC, ATTIC, "at"));
    assert!(effects.is_empty(), "nothing is asked of attic for Nas: {effects:?}");
    assert!(!app.connected && app.connecting, "Nas has not answered yet");
    assert_eq!((app.session.server_id.clone(), app.session.peer.clone()), (nas(), Some((ATTIC.to_string(), 3))));

    let effects = app.apply_event(turned_away("guest-T1"));
    assert_eq!(connects(&effects), through_attic());
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert!(app.connected);
    assert_eq!(app.session.server_id, nas());
}

/// Two Connects over the peer's tunnel out at once: away and back before the
/// first had answered, both with the one ticket. Each refusal had the parent
/// asked, the second Connect landing on a room already in use and opening it
/// anew. The first says all there is to say of the ticket.
#[test]
fn two_direct_connects_refused_go_through_the_parent_once() {
    let mut app = reaching_nas_directly();
    app.adopt_server(office_session(), None);
    assert_eq!(connects(&app.adopt_server(nas_session(), None)).len(), 1);
    let refusal = || turned_away("guest-T1");
    assert_eq!(connects(&app.apply_event(refusal())), through_attic());
    let effects = app.apply_event(refusal());
    assert!(effects.is_empty() && app.connecting, "it is on its way through attic: {effects:?}");
    no_form(&app);

    // Back at a peer whose ticket is known to be refused, the session goes
    // through the parent at once: the first Connect's 401 has nothing to add.
    let mut app = reaching_nas_directly();
    app.adopt_server(office_session(), None);
    app.direct.get_mut(&nas()).unwrap().refused = Some("mstrfedg1:T1".into());
    assert_eq!(connects(&app.adopt_server(nas_session(), None)), through_attic());
    assert!(connects(&app.apply_event(refusal())).is_empty(), "it is on its way through attic");

    // One that failed is answered too, and is waited for no longer.
    let mut app = reaching_nas_directly();
    app.apply_event(did_not_answer(&nas()));
    assert_eq!(connects(&app.reconnect()).len(), 1);
    assert_eq!(connects(&app.apply_event(refusal())), through_attic());
}

/// A newer ticket came between two Connects. The first one's refusal was
/// charged to the second's token, the good one, and the session went through
/// the parent while the peer had just let it in.
#[test]
fn a_refusal_is_the_oldest_connects_and_not_the_newest_ones() {
    let mut app = reaching_nas_directly();
    app.adopt_server(office_session(), None);
    app.apply_event(granted("T2"));
    let effects = app.adopt_server(nas_session(), None);
    assert_eq!(connects(&effects), [(NAS_BRIDGE.to_string(), None, Some("guest-T2".to_string()))]);
    let effects = app.apply_event(turned_away("guest-T1"));
    assert_eq!(app.direct[&nas()].refused, None, "nobody refused T2");
    assert!(connects(&effects).is_empty(), "{effects:?}");
    app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T2"));
    assert!(app.connected && app.session_is_direct());
    // Both are answered: the next refusal is the next Connect's.
    app.adopt_server(nas_session(), None);
    let effects = app.apply_event(turned_away("guest-T2"));
    assert_eq!(connects(&effects), through_attic());
}

/// A refused ticket's tunnel is let go after its grace, off the list before
/// the worker says it is closed. Asked of the list alone, the session was on
/// no tunnel, and stayed at the closed port: every press a connection error,
/// though the parent's proxies would have served. It moves with the tick that
/// lets the tunnel go, and once, whatever is said of the tunnel after.
#[test]
fn a_tunnel_let_go_under_a_refused_ticket_sends_the_session_to_the_parent() {
    let to_attic = [(ATTIC.to_string(), Some("at".to_string()))];
    let start = crate::clock::Instant::now();
    let refused = || {
        let mut app = reading_nas_directly();
        open_a_folder(&mut app);
        app.apply_event(refused(&app));
        assert_eq!(direct_asks(&app.tick_at(start)), [(3, true)]);
        app
    };
    let let_go = |app: &mut App| {
        app.tick_at(start + secs(1));
        let effects = app.tick_at(start + secs(12));
        assert!(effects.contains(&Effect::Api(ApiCmd::TunnelClose { id: nas() })), "{effects:?}");
        assert_eq!(moves(&effects), to_attic);
    };

    // attic failed the renewal, and the tunnel goes.
    let mut app = refused();
    app.apply_event(not_granted());
    let_go(&mut app);
    assert!(moves(&app.apply_event(Event::TunnelClosed { id: nas() })).is_empty(), "once");
    app.apply_event(moved_to_attic());
    assert_eq!((app.session.server.as_str(), app.session_on_peer_bridge()), (ATTIC, false));

    // attic is slow, and declines once the tunnel has gone: one move, which
    // brings the folder.
    for closed_first in [false, true] {
        let mut app = refused();
        let_go(&mut app);
        let closed = Event::TunnelClosed { id: nas() };
        let both = if closed_first { [closed, declined()] } else { [declined(), closed] };
        for said in both {
            assert!(moves(&app.apply_event(said)).is_empty(), "closed first: {closed_first}: once");
        }
        assert_eq!(rooms_asked(&app.apply_event(moved_to_attic())), [folder_ask(&app, "music/Air")]);
    }

    // It fails once the tunnel has gone: the move brings the folder yet.
    let mut app = refused();
    let_go(&mut app);
    app.apply_event(Event::TunnelClosed { id: nas() });
    app.apply_event(not_granted());
    assert_eq!(rooms_asked(&app.apply_event(moved_to_attic())), [folder_ask(&app, "music/Air")]);

    // Declined with the tunnel still up: its closing asks for no second move.
    let mut app = refused();
    assert_eq!(moves(&app.apply_event(declined())), to_attic);
    assert!(moves(&app.apply_event(Event::TunnelClosed { id: nas() })).is_empty());
}

/// A peer's own tunnel came up while its session was on the way through the
/// parent, or the ticket for one that was up already. Either moves a session
/// as it comes, and there was none to move: it stayed on the longer way until
/// the parent's next ticket, most of a day on.
#[test]
fn a_peers_own_way_that_opens_before_its_session_does_is_taken_once_it_has() {
    let bridge_up = || Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() };
    let answers = |app: &mut App| app.apply_event(connected_to(ATTIC, &nas(), "at"));
    let to_nas = |guest: &str| [(NAS_BRIDGE.to_string(), Some(guest.to_string()))];
    let holding = |ticket| {
        let mut app = federated_app();
        app.direct.insert(nas(), DirectState { ticket: Some(ticket), ..Default::default() });
        app
    };

    // The tunnel. The first folder waits for no move.
    let mut app = holding(guest("T1", 60, 86_340));
    assert_eq!(connects(&app.adopt_server(nas_session(), Some("music".into()))), through_attic());
    assert!(moves(&app.apply_event(bridge_up())).is_empty(), "no session to move yet");
    let effects = answers(&mut app);
    assert_eq!(moves(&effects), to_nas("guest-T1"));
    let first = effects.iter().position(|e| matches!(e, Effect::Api(ApiCmd::Browse { .. })));
    assert!(first < effects.iter().position(|e| matches!(e, Effect::Api(ApiCmd::Retarget { .. }))), "{effects:?}");
    app.apply_event(moved("guest-T1"));
    assert!(app.session_is_direct());

    // The ticket: the one in hand had run out.
    let mut app = holding(guest("T1", 86_400, 0));
    app.apply_event(bridge_up());
    assert_eq!(connects(&app.adopt_server(nas_session(), None)), through_attic());
    assert!(moves(&app.apply_event(granted("T2"))).is_empty(), "no session to move yet");
    assert_eq!(moves(&answers(&mut app)), to_nas("guest-T2"));

    // Its move failed, it goes on by the parent: it is made again a little
    // later, and with the next ticket at once.
    let mut app = holding(guest("T1", 60, 86_340));
    app.adopt_server(nas_session(), None);
    app.apply_event(bridge_up());
    assert_eq!(moves(&answers(&mut app)), to_nas("guest-T1"));
    app.apply_event(not_moved());
    let failed = app.move_retry.as_ref().unwrap().failed_at;
    assert!(moves(&app.tick_at(failed)).is_empty());
    assert_eq!(moves(&app.tick_at(failed + secs(5))), to_nas("guest-T1"));
    app.apply_event(not_moved());
    assert_eq!(moves(&app.apply_event(granted("T2"))), to_nas("guest-T2"));

    // None where that way is shut, and none where the session came by it.
    let mut run_out = holding(guest("T1", 86_400, 0));
    run_out.apply_event(bridge_up());
    let mut refused = holding(guest("T1", 60, 86_340));
    refused.apply_event(bridge_up());
    refused.direct.get_mut(&nas()).unwrap().refused = Some("mstrfedg1:T1".into());
    for (what, mut app) in [("run out", run_out), ("refused", refused), ("no tunnel", holding(guest("T1", 60, 86_340)))] {
        assert_eq!(connects(&app.adopt_server(nas_session(), None)), through_attic(), "{what}");
        assert!(moves(&answers(&mut app)).is_empty(), "{what}");
    }
    let effects = reaching_nas_directly().apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1"));
    assert!(moves(&effects).is_empty(), "{effects:?}");
}

/// The peer's tunnel closed, and the one move to the parent's proxies failed:
/// the session stayed at the closed port, every press a connection error,
/// until its server was left and picked again. The move is made again by the
/// tunnels' ladder, and its failure is said once. Moved, or gone elsewhere,
/// the session is due none.
#[test]
fn a_move_away_from_a_closed_port_that_failed_is_made_again() {
    let to_attic = [(ATTIC.to_string(), Some("at".to_string()))];
    let failed_at = |app: &App| app.move_retry.as_ref().expect("a failure").failed_at;
    let failing = || {
        let mut app = reading_nas_directly();
        assert_eq!(moves(&app.apply_event(Event::TunnelClosed { id: nas() })), to_attic);
        assert!(moves(&ticks(&mut app)).is_empty(), "it is out");
        app.apply_event(not_moved());
        app
    };

    let mut app = failing();
    assert!(app.message.take().is_some(), "said the first time");
    for wait in [5, 10, 20, 40, 60, 60] {
        let failed = failed_at(&app);
        assert!(moves(&app.tick_at(failed + secs(wait) - std::time::Duration::from_millis(1))).is_empty(), "before {wait}");
        assert_eq!(moves(&app.tick_at(failed + secs(wait))), to_attic, "{wait}");
        app.apply_event(not_moved());
        assert!(app.message.is_none(), "and not again: {:?}", app.message);
    }
    let later = failed_at(&app) + secs(3600);
    app.tick_at(later);
    app.apply_event(moved_to_attic());
    assert!(!app.session_on_peer_bridge() && app.move_retry.is_none());
    assert!(moves(&app.tick_at(later + secs(3600))).is_empty(), "it has moved");

    let mut app = failing();
    let later = failed_at(&app) + secs(3600);
    app.adopt_server(office_session(), None);
    assert!(moves(&app.tick_at(later)).is_empty(), "left, on the way");
    app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
    assert!(moves(&app.tick_at(later)).is_empty(), "and there");

    // The port is a server's of one's own by then: no more the session's.
    let mut app = failing();
    app.apply_event(Event::TunnelUp { id: FARAWAY.into(), local_url: NAS_BRIDGE.into(), local_token: "ft".into() });
    let failed = failed_at(&app);
    assert_eq!(moves(&app.tick_at(failed + secs(5))), to_attic);
}

/// Nas answers over its own tunnel as that closes, and by then the port is
/// another server's. Seated there, the session goes on to attic's proxies.
#[test]
fn an_answer_that_seats_the_session_at_another_servers_port_does_not_keep_it_there() {
    let up = |id: &str| Event::TunnelUp { id: id.into(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() };
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(up(&nas()));
    assert_eq!(connects(&app.adopt_server(nas_session(), None)), [(NAS_BRIDGE.to_string(), None, Some("guest-T1".to_string()))]);
    app.apply_event(Event::TunnelClosed { id: nas() });
    app.apply_event(up(FARAWAY));
    app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1"));
    assert_eq!(moves(&ticks(&mut app)), [(ATTIC.to_string(), Some("at".to_string()))]);
}

/// The peer's tunnel closed while its parent, a Quick Connect server, had none
/// up either: there was nowhere to move to, so nothing was sent and nothing
/// failed, and the parent's tunnel coming up again moved nobody. Nor where
/// that was handed the very port the peer's had: the guest token went on to
/// the parent. The ticket in hand told the two apart, until the parent took it
/// back or sent the next one: the session was taken for one on the proxies.
#[test]
fn a_move_that_had_nowhere_to_go_is_made_once_the_parents_tunnel_is_up() {
    use crate::api::types::DirectAnswer;
    for parents in ["http://127.0.0.1:7000", "http://127.0.0.1:6000"] {
        for answer in [DirectAnswer::Denied("federation is off there".into()), DirectAnswer::Granted(guest("S2", 60, 86_340))] {
            a_parent_comes_up_at(parents, answer);
        }
    }
}

/// The parent's tunnel comes up at `parents`. The first move there fails, and
/// the parent gives its `answer` to an ask for a ticket before it does.
fn a_parent_comes_up_at(parents: &str, answer: crate::api::types::DirectAnswer) {
    const OWN: &str = "http://127.0.0.1:6000";
    let pid = crate::config::peer_identity(FARAWAY, 7);
    let up = |id: &str, local_url: &str| Event::TunnelUp { id: id.into(), local_url: local_url.into(), local_token: "lt".into() };
    let mut app = connected_app();
    app.servers.push(faraway());
    app.direct_offered.insert(FARAWAY.into());
    app.direct.insert(pid.clone(), DirectState { ticket: Some(guest("S1", 60, 86_340)), ..Default::default() });
    app.apply_event(up(&pid, OWN));
    let peer = Some((FARAWAY.to_string(), 7));
    let session = Session { server_id: pid.clone(), token: Some("t".into()), tunnel_code: Some("mstr1:far".into()), peer, ..Default::default() };
    assert_eq!(connects(&app.adopt_server(session, None)), [(OWN.to_string(), None, Some("guest-S1".to_string()))]);
    app.apply_event(connected_to(OWN, &pid, "guest-S1"));
    assert!(app.session_is_direct());

    assert!(moves(&app.apply_event(Event::TunnelClosed { id: pid.clone() })).is_empty(), "nowhere to go");
    let effects = ticks(&mut app);
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::TunnelOpen { id, .. }) if id == FARAWAY)), "{effects:?}");
    assert!(moves(&effects).is_empty(), "it is being dialled");
    app.apply_event(up(FARAWAY, parents));
    let to_parent = [(parents.to_string(), Some("t".to_string()))];
    assert_eq!(moves(&ticks(&mut app)), to_parent);
    assert!(moves(&ticks(&mut app)).is_empty(), "once");

    assert!(moves(&app.apply_event(Event::DirectAccess { parent: FARAWAY.into(), id: 7, answer })).is_empty(), "it is out");
    app.message = None;
    app.apply_event(Event::RetargetFailed { identity: pid.clone(), why: "timed out".into(), refused: None });
    let said = app.message.take().map(|message| message.text);
    assert_eq!(said, Some(format!("{}: timed out", app.server_name_of(&pid))), "there is no path to stay on");
    let failed = app.move_retry.as_ref().expect("a failure").failed_at;
    assert_eq!(moves(&app.tick_at(failed + secs(5))), to_parent, "still at the port that was let go");
    app.apply_event(Event::Retargeted { identity: pid, server: parents.into(), token: Some("t".into()) });
    assert!(moves(&app.tick_at(failed + secs(3600))).is_empty(), "it has moved");
}

/// A session that reads Nas through attic. The move onto Nas' own tunnel, which
/// came up meanwhile, had no answer, or the token `refused`.
fn by_attic_after_a_move_that_failed(refused: Option<&str>) -> App {
    let mut app = by_attic_as_a_move_fails(refused);
    assert!(app.message.take().is_some(), "said the first time");
    app
}

/// [`by_attic_after_a_move_that_failed`], with what was said of it still up.
fn by_attic_as_a_move_fails(refused: Option<&str>) -> App {
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.adopt_server(nas_session(), None);
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    let effects = app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert_eq!(moves(&effects), [(NAS_BRIDGE.to_string(), Some("guest-T1".to_string()))]);
    app.message = None;
    app.apply_event(Event::RetargetFailed { identity: nas(), why: "no".into(), refused: refused.map(str::to_string) });
    app
}

/// The line was English in every language, and of a ticket that was refused it
/// gave the command line's advice, to sign in with `mstream-player login`.
#[test]
fn a_move_that_failed_is_said_in_the_players_own_words() {
    let _en = english();
    let said = |refused| by_attic_as_a_move_fails(refused).message.map(|message| message.text);
    let name = by_attic_as_a_move_fails(None).server_name_of(&nas());
    assert_eq!(said(None), Some(t!("conn.move_failed", server = name, why = "no").to_string()));
    assert_eq!(said(Some("guest-T1")), Some(t!("conn.move_refused", server = name).to_string()));
    for key in ["conn.move_failed", "conn.move_refused"] {
        assert!(t!(key, locale = "de").contains("Verbindung"), "German has words of its own for {key}");
    }
}

/// Nas takes none of the tickets attic has for it, and each new one moves the
/// session, which stays on attic's proxies. With no move due between them the
/// failure was forgotten, and said again with every ticket: once a minute, for
/// as long as Nas was browsed.
#[test]
fn a_move_refused_with_one_ticket_after_another_is_said_once() {
    let mut app = by_attic_after_a_move_that_failed(Some("guest-T1"));
    for ticket in ["T2", "T3"] {
        assert!(moves(&ticks(&mut app)).is_empty(), "none is due to a ticket that was refused");
        let guest = format!("guest-{ticket}");
        assert_eq!(moves(&app.apply_event(granted(ticket))), [(NAS_BRIDGE.to_string(), Some(guest.clone()))]);
        app.apply_event(Event::RetargetFailed { identity: nas(), why: "401".into(), refused: Some(guest) });
        assert!(app.message.is_none(), "{ticket}: {:?}", app.message);
    }
    // Another server's session has its own.
    app.adopt_server(office_session(), None);
    assert!(app.move_retry.is_none());
}

/// A tunnel that has lost its way is up while it dials again, on the same
/// port. A read waits there for ten seconds, and what is pressed meanwhile
/// waits behind a move onto it: made again by the ladder, that held a session
/// up once a minute which attic's proxies served at once.
#[test]
fn a_tunnel_that_dials_again_is_moved_onto_once_it_is_connected() {
    use crate::quickconnect::TunnelStatus;
    let to_nas = [(NAS_BRIDGE.to_string(), Some("guest-T1".to_string()))];
    let says = |app: &mut App, status| moves(&app.apply_event(Event::TunnelStatus { id: nas(), status }));
    let mut app = by_attic_after_a_move_that_failed(None);
    let later = app.move_retry.as_ref().unwrap().failed_at + secs(3600);
    assert!(says(&mut app, TunnelStatus::Reconnecting).is_empty());
    assert!(moves(&app.tick_at(later)).is_empty(), "attic serves it meanwhile");
    assert!(says(&mut app, TunnelStatus::Connected).is_empty());
    assert_eq!(moves(&app.tick_at(later)), to_nas);

    // Nor is one just seated by attic's answer held up there.
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.adopt_server(nas_session(), None);
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    says(&mut app, TunnelStatus::Reconnecting);
    assert!(moves(&app.apply_event(connected_to(ATTIC, &nas(), "at"))).is_empty());
    says(&mut app, TunnelStatus::Connected);
    assert_eq!(moves(&ticks(&mut app)), to_nas);

    // A new ticket comes meanwhile: it is for the tunnel, and no reason to go
    // there sooner.
    let mut app = by_attic_after_a_move_that_failed(None);
    says(&mut app, TunnelStatus::Reconnecting);
    let effects = app.apply_event(granted("T2"));
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelCredential { id: nas(), credential: "mstrfedg1:T2".into() })), "{effects:?}");
    assert!(moves(&effects).is_empty());
    says(&mut app, TunnelStatus::Connected);
    let later = app.move_retry.as_ref().unwrap().failed_at + secs(3600);
    assert_eq!(moves(&app.tick_at(later)), [(NAS_BRIDGE.to_string(), Some("guest-T2".to_string()))]);

    // Nor is one picked while its tunnel dials again asked there.
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    says(&mut app, TunnelStatus::Reconnecting);
    assert_eq!(connects(&app.adopt_server(nas_session(), None)), through_attic());
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    says(&mut app, TunnelStatus::Connected);
    assert_eq!(moves(&ticks(&mut app)), to_nas);
}

/// A peer's own tunnel came up, and ten seconds on its parent's was let go.
/// Where the session still went by the parent, for its move had failed or a
/// sign-in was being typed there, every press was a connection error from
/// then on. And where it had moved, Keep a copy, Stats and Admin had nobody
/// to ask: the window's button did nothing, and said nothing.
#[test]
fn a_tunnelled_parent_is_kept_for_as_long_as_its_peer_is_browsed() {
    const LOCAL: &str = "http://127.0.0.1:4242";
    const OWN: &str = "http://127.0.0.1:6000";
    let pid = crate::config::peer_identity(FARAWAY, 7);
    let start = crate::clock::Instant::now();
    let reaching = || {
        let mut app = connected_app();
        app.servers.push(faraway());
        app.direct_offered.insert(FARAWAY.into());
        app.direct.insert(pid.clone(), DirectState { ticket: Some(guest("S1", 60, 86_340)), ..Default::default() });
        app.apply_event(Event::TunnelUp { id: FARAWAY.into(), local_url: LOCAL.into(), local_token: "lt".into() });
        let session = Session {
            server_id: pid.clone(),
            token: Some("t".into()),
            tunnel_code: Some("mstr1:far".into()),
            peer: Some((FARAWAY.into(), 7)),
            ..Default::default()
        };
        assert_eq!(connects(&app.adopt_server(session, None)), [(LOCAL.to_string(), Some(7), Some("t".to_string()))]);
        app
    };
    let own_up = |app: &mut App| {
        app.apply_event(Event::TunnelUp { id: pid.clone(), local_url: OWN.into(), local_token: "lt".into() })
    };
    // What a minute more lets go.
    let let_go = |app: &mut App| {
        let mut effects = app.tick_at(start);
        effects.extend(app.tick_at(start + secs(60)));
        effects.contains(&Effect::Api(ApiCmd::TunnelClose { id: FARAWAY.into() }))
    };

    let mut app = reaching();
    own_up(&mut app);
    let asks = Event::NeedsLogin { server: LOCAL.into(), id: pid.clone(), token: Some("t".into()) };
    assert_eq!(form_after(&mut app, asks).as_deref(), Some(LOCAL));
    assert!(!let_go(&mut app), "the sign-in goes there");

    let mut app = reaching();
    app.apply_event(connected_to(LOCAL, &pid, "t"));
    assert_eq!(moves(&own_up(&mut app)), [(OWN.to_string(), Some("guest-S1".to_string()))]);
    assert!(!let_go(&mut app), "the move is out");
    app.apply_event(Event::RetargetFailed { identity: pid.clone(), why: "no answer".into(), refused: None });
    assert!(!let_go(&mut app), "its reads go by the parent");

    let mut app = reaching();
    app.apply_event(connected_to(LOCAL, &pid, "t"));
    own_up(&mut app);
    app.apply_event(Event::Retargeted { identity: pid.clone(), server: OWN.into(), token: Some("guest-S1".into()) });
    assert!(app.session_is_direct() && !let_go(&mut app), "a copy is the parent's to make");
    assert!(app.reach(&Origin { server: FARAWAY.into(), peer: None }).is_ok());
    app.adopt_server(office_session(), None);
    assert!(let_go(&mut app), "nothing goes by the parent any more");
}

/// A peer the player opens on goes by its parent, which is not browsed first
/// and so never said that it hands out direct access: the peer stayed on the
/// longer way for the whole run. The parent's own ping, asked for Keep a
/// copy, says it.
#[test]
fn a_parent_never_browsed_says_whether_it_hands_out_direct_access() {
    for (offers, asks) in [(true, vec![(3, false)]), (false, Vec::new())] {
        let mut app = federated_app();
        app.direct_offered.clear();
        app.adopt_server(nas_session(), None);
        let effects = app.apply_event(connected_to(ATTIC, &nas(), "at"));
        assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::OwnPing { server, .. }) if server == ATTIC)), "{effects:?}");
        let now = crate::clock::Instant::now();
        assert!(direct_asks(&app.tick_at(now)).is_empty(), "nothing is known of it yet");
        let ping = Some(Box::new(crate::api::types::Ping { federation_direct: offers, ..Default::default() }));
        app.apply_event(Event::OwnPing { server: ATTIC.into(), ping });
        assert_eq!(direct_asks(&app.tick_at(now + secs(1))), asks, "offers: {offers}");
    }
}

/// A parent behind a pairing code asked for a sign-in, on the way to its
/// peer. The session was filed under the parent from there on, and what the
/// sign-in opened was another server: the folder one was in was gone.
#[test]
fn a_tunnelled_parents_sign_in_for_its_peer_leaves_the_session_the_peers() {
    const LOCAL: &str = "http://127.0.0.1:7000";
    let parent = crate::quickconnect::testing::sample_id();
    let pid = crate::config::peer_identity(&parent, 3);
    let mut app = federated_app();
    app.apply_event(Event::TunnelUp { id: parent.clone(), local_url: LOCAL.into(), local_token: "lt".into() });
    let peer = Some((parent.clone(), 3));
    let tunnel_code = Some(crate::quickconnect::testing::sample_code());
    let session = Session { server: parent, server_id: pid.clone(), tunnel_code, peer: peer.clone(), ..Default::default() };
    app.adopt_server(session, Some("music/Air".into()));
    assert!(app.connecting, "through the parent's tunnel");
    let form = form_after(&mut app, Event::NeedsLogin { server: LOCAL.into(), id: pid.clone(), token: None });
    assert_eq!((form.as_deref(), app.session.server_id.as_str()), (Some(LOCAL), pid.as_str()));
    let parent = app.session.peer.as_ref().map(|(parent, _)| parent.clone()).unwrap();
    assert!(
        matches!(
            signing_in(&app, &app.keep_session_owner()),
            Some(ApiCmd::Login { server, identity, peer: Some(3), local_token: Some(_), .. }) if server == LOCAL && identity == parent
        ),
        "the sign-in is the parent's, and is made for the peer"
    );
    app.apply_event(connected_to(LOCAL, &pid, "new"));
    assert_eq!((app.session.server_id.as_str(), &app.session.peer), (pid.as_str(), &peer));
    assert_eq!((app.path.as_str(), app.session.token.as_deref()), ("music/Air", Some("new")));
}

/// Seated on the peer's own tunnel, Files' opening folder answered.
fn reading_nas_directly() -> App {
    let mut app = on_nas_directly();
    app.apply_event(listed(&app, listing("music", &["Air", "Cassini"], &[])));
    assert!(!app.files.loading);
    app.message = None;
    app
}

/// What the rooms ask among `effects`: a search with no number, for it has
/// another each time that it is asked.
fn rooms_asked(effects: &[Effect]) -> Vec<ApiCmd> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Search { query, generation, .. }) => {
                Some(ApiCmd::Search { query: query.clone(), seq: 0, generation: *generation })
            }
            Effect::Api(cmd @ (ApiCmd::Browse { .. } | ApiCmd::Library { .. })) => Some(cmd.clone()),
            _ => None,
        })
        .collect()
}

/// The addresses and tokens the session is moved to among `effects`.
fn moves(effects: &[Effect]) -> Vec<(String, Option<String>)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Retarget { server, token, .. }) => Some((server.clone(), token.clone())),
            _ => None,
        })
        .collect()
}

/// The session's move answered: it reads over the peer's tunnel as `guest`.
fn moved(guest: &str) -> Event {
    Event::Retargeted { identity: nas(), server: format!("{NAS_BRIDGE}/"), token: Some(guest.into()) }
}

/// The session's move, which the peer did not answer.
fn not_moved() -> Event {
    Event::RetargetFailed { identity: nas(), why: "timed out".into(), refused: None }
}

/// The parent could not get a ticket for the peer.
fn not_granted() -> Event {
    let answer = crate::api::types::DirectAnswer::Failed("502 Bad Gateway".into());
    Event::DirectAccess { parent: ATTIC.into(), id: 3, answer }
}

/// The session's move back to the parent's proxies, answered.
fn moved_to_attic() -> Event {
    Event::Retargeted { identity: nas(), server: ATTIC.into(), token: Some("at".into()) }
}

fn ticks(app: &mut App) -> Vec<Effect> {
    app.tick_at(crate::clock::Instant::now())
}

/// One press whose answer a room waits for, and how that answer fails.
struct Wait {
    what: &'static str,
    press: fn(&mut App) -> Vec<Effect>,
    fails: fn(&App) -> Event,
}

fn library_failed(app: &App) -> Event {
    list_failed(app, app.library_node().clone(), Tab::Library)
}

fn found_artist_failed(app: &App) -> Event {
    let SearchNode::Library(node) = app.search_node() else { panic!("no artist was opened") };
    list_failed(app, node.clone(), Tab::Search)
}

fn open_a_folder(app: &mut App) -> Vec<Effect> {
    app.tab = Tab::Files;
    app.focus = Focus::Browser;
    app.files.state.select(Some(app.files.entries.iter().position(|e| e.label() == "Air").unwrap()));
    app.handle_action(Action::Activate)
}

fn open_the_albums(app: &mut App) -> Vec<Effect> {
    let effects = app.open_library_node(LibraryNode::Albums(crate::api::types::MoodFilter::NONE), true);
    app.note_pending(&effects);
    effects
}

/// The list answers, and its album is opened.
fn open_an_album(app: &mut App) -> Vec<Effect> {
    open_the_albums(app);
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Albums(crate::api::types::MoodFilter::NONE),
        dest: Tab::Library,
        data: LibraryData::Albums(vec![crate::api::types::Album { name: Some("Lumen".into()), ..Default::default() }]),
    });
    app.focus = Focus::Browser;
    app.library.state.select(Some(1));
    app.handle_action(Action::Activate)
}

fn search_moon(app: &mut App) -> Vec<Effect> {
    searched(app, "moon")
}

/// The search answers, and its artist is opened out of the class.
fn open_a_found_artist(app: &mut App) -> Vec<Effect> {
    searched(app, "moon");
    land_search(app, "moon", &["Moonstruck"]);
    app.handle_action(Action::Activate);
    app.handle_action(Action::Activate)
}

const WAITS: [Wait; 5] = [
    Wait { what: "a folder", press: open_a_folder, fails: |app| folder_failed(app, "music/Air") },
    Wait { what: "a list", press: open_the_albums, fails: library_failed },
    Wait { what: "an album", press: open_an_album, fails: library_failed },
    Wait {
        what: "a search",
        press: search_moon,
        fails: |app| search_failed(app, "moon", app.search_seq),
    },
    Wait { what: "a found artist", press: open_a_found_artist, fails: found_artist_failed },
];

/// Where the three rooms stand: the place, the ways out, the rows, the
/// waits, and how the search is.
fn rooms(app: &App) -> String {
    let pane = |pane: &Pane| {
        let rows: Vec<&str> = pane.entries.iter().map(Entry::label).collect();
        format!("{rows:?} out {} waits {}", pane.trail.len(), pane.loading)
    };
    format!(
        "{} {}\n{:?} {}\n{:?} {:?} {}",
        app.path,
        pane(&app.files),
        app.library_node(),
        pane(&app.library),
        app.search_phase(),
        app.search_node(),
        pane(&app.search)
    )
}

/// A guest ticket that ran out while a room waited emptied the room: the 401
/// put its wait out, so it said "(nothing here)", "Nothing here yet" or
/// "Could not finish the search", and the renewal that came a moment later
/// asked nothing. The room waits on, and is asked again once.
#[test]
fn a_room_waiting_when_the_guest_ticket_lapses_is_asked_again_once_renewed() {
    let _en = english();
    for Wait { what, press, .. } in WAITS {
        let mut app = reading_nas_directly();
        let asked = rooms_asked(&press(&mut app));
        assert_eq!(asked.len(), 1, "{what}: {asked:?}");
        let waiting = rooms(&app);

        assert!(rooms_asked(&app.apply_event(refused(&app))).is_empty(), "{what}");
        assert_eq!(rooms(&app), waiting, "{what}: it waits as it did");
        assert_eq!(app.message.as_ref().map(|m| m.text.as_str()), Some("Renewing access to Nas…"), "{what}");
        assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)], "{what}");
        assert!(ticks(&mut app).is_empty(), "{what}: the parent is asked once");
        let effects = app.apply_event(granted("T2"));
        assert_eq!(moves(&effects), [(NAS_BRIDGE.to_string(), Some("guest-T2".to_string()))], "{what}");
        assert!(rooms_asked(&effects).is_empty(), "{what}: not of the client that was refused");
        assert_eq!(rooms(&app), waiting, "{what}");

        assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), asked, "{what}: asked again");
        assert_eq!(rooms(&app), waiting, "{what}");
        assert!(app.message.is_none(), "{what}: renewed, and no longer said to be renewing: {:?}", app.message);
        assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty(), "{what}: once");
        assert!(ticks(&mut app).is_empty(), "{what}");
    }
}

/// The re-ask fails as the ask it repeats would have: a drill's way in is
/// still undone, or it stood over an empty folder.
#[test]
fn a_room_asked_again_that_fails_ends_as_its_first_ask_would() {
    for Wait { what, press, fails } in WAITS {
        let mut plain = reading_nas_directly();
        press(&mut plain);
        let end = fails(&plain);
        plain.apply_event(end);

        let mut app = reading_nas_directly();
        press(&mut app);
        app.apply_event(refused(&app));
        ticks(&mut app);
        app.apply_event(granted("T2"));
        app.apply_event(moved("guest-T2"));
        let end = fails(&app);
        app.apply_event(end);
        assert_eq!(rooms(&app), rooms(&plain), "{what}");
    }
}

/// The ask that met the lapse may fail yet, by the tunnel it went through:
/// that is not the failure of the one made with the new ticket. Under one
/// number the room said that the search had failed, with its answer on its way.
#[test]
fn a_search_asked_again_outlasts_the_failure_of_its_first_ask() {
    let mut app = reading_nas_directly();
    search_moon(&mut app);
    let first = app.search_seq;
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert_eq!(app.apply_event(moved("guest-T2")), search_ask(&app, "moon"));
    app.apply_event(search_failed(&app, "moon", first));
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Out, true));
    assert!(app.message.is_none(), "{:?}", app.message);
    fail_search(&mut app, "moon");
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Failed, false), "its own");
}

/// The folder the browser opens at, whose answer says where it is: asked
/// again as the opening it still is, or its answer would be taken for one of
/// a folder left.
#[test]
fn a_lapse_as_the_browser_opens_asks_for_the_opening_folder_again() {
    let mut app = on_nas_directly();
    assert!(app.files.loading);
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), [folder_ask(&app, "music")]);
    app.apply_event(listed(&app, listing("music/library", &["Air"], &[])));
    assert_eq!((app.path.as_str(), app.files.loading), ("music/library", false));
}

/// Three rooms waiting, and the 401 that comes for each: the parent is asked
/// for one ticket, and each room asked again once.
#[test]
fn rooms_waiting_together_are_each_asked_again_and_the_parent_once() {
    let mut app = reading_nas_directly();
    let mut asked = rooms_asked(&open_a_folder(&mut app));
    asked.extend(rooms_asked(&open_the_albums(&mut app)));
    asked.extend(rooms_asked(&search_moon(&mut app)));
    app.apply_event(refused(&app));
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
    app.apply_event(refused(&app));
    app.apply_event(refused(&app));
    assert!(direct_asks(&ticks(&mut app)).is_empty(), "one ask is out for the ticket already");
    app.apply_event(granted("T2"));
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), asked);
    assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty());

    // The one ask fails: that is the answer to all three, and none of the
    // later 401s has the parent asked again for it.
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    open_the_albums(&mut app);
    search_moon(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.apply_event(refused(&app));
    app.apply_event(refused(&app));
    let answer = crate::api::types::DirectAnswer::Failed("502 Bad Gateway".into());
    app.apply_event(Event::DirectAccess { parent: ATTIC.into(), id: 3, answer });
    assert!(!app.files.loading && !app.library.loading && !app.search.loading);
    assert_eq!(app.search_phase(), SearchPhase::Failed);
    assert!(direct_asks(&ticks(&mut app)).is_empty(), "the gap holds");
}

/// Nothing waited: the ticket is renewed, and no room is asked for what it
/// already shows.
#[test]
fn a_lapse_with_nothing_out_asks_nothing_again() {
    let mut app = reading_nas_directly();
    let shown = rooms(&app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty());
    assert_eq!(rooms(&app), shown);
}

/// Nothing waited, and the renewal fails: that is no error to anyone, and the
/// line that said access was being renewed said so until something else did.
#[test]
fn a_renewal_nobody_waited_for_that_fails_takes_its_line_down() {
    let failures: [fn(&mut App); 2] = [
        |app| {
            app.apply_event(not_granted());
        },
        |app| {
            app.apply_event(granted("T1"));
        },
    ];
    for fail in failures {
        let mut app = reading_nas_directly();
        app.apply_event(refused(&app));
        let line = app.message.as_ref().map(|m| m.text.clone()).expect("the line");
        ticks(&mut app);
        assert_eq!(app.message.as_ref().map(|m| &m.text), Some(&line), "while the parent is asked");
        fail(&mut app);
        ticks(&mut app);
        assert!(app.message.is_none(), "{:?}", app.message);
    }
}

/// A room answered, left, or asked for something newer meanwhile is not
/// asked for the old thing: Back out of the folder leaves nothing to ask for,
/// and a newer press is its own ask.
#[test]
fn a_room_gone_on_meanwhile_is_not_asked_for_what_it_left() {
    // Out of the folder by Back.
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    app.handle_action(Action::Back);
    app.apply_event(granted("T2"));
    assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty());
    assert_eq!(app.path, "music");

    // Nor is it told that it failed.
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.handle_action(Action::Back);
    app.apply_event(not_granted());
    assert_ne!(app.message.as_ref().map(|m| m.kind), Some(MessageKind::Error));

    // Answered after all: the 401 was another read's.
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    app.apply_event(listed(&app, listing("music/Air", &[], &["a.mp3"])));
    app.apply_event(granted("T2"));
    assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty());

    // Newer words, which wait behind the move and are answered after it.
    let mut app = reading_nas_directly();
    search_moon(&mut app);
    app.apply_event(refused(&app));
    assert_eq!(searched(&mut app, "light"), search_ask(&app, "light"));
    app.apply_event(granted("T2"));
    assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty(), "the newer ask is out");
    land_search(&mut app, "light", &["Light Years"]);
    assert_eq!(app.search_phase(), SearchPhase::Landed);
}

/// A press while the ticket was being renewed went out with the old one, and
/// its 401 may land on either side of the move. After it, it was taken for
/// the new ticket's: a good ticket refused, and the parent, which hands the
/// same one out for a while, had nothing better to give.
#[test]
fn a_newer_ask_refused_on_either_side_of_the_move_is_asked_again_once() {
    // Before.
    let mut app = reading_nas_directly();
    search_moon(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    searched(&mut app, "light");
    app.apply_event(refused(&app));
    assert!(ticks(&mut app).is_empty(), "the ticket is being renewed already");
    app.apply_event(granted("T2"));
    assert_eq!(app.apply_event(moved("guest-T2")), search_ask(&app, "light"));

    // After.
    let mut app = reading_nas_directly();
    search_moon(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    searched(&mut app, "light");
    app.apply_event(granted("T2"));
    app.apply_event(moved("guest-T2"));
    assert_eq!(app.apply_event(refused_to("guest-T1")), search_ask(&app, "light"));
    assert_eq!(app.direct[&nas()].refused, None, "the new ticket is good");
    assert!(ticks(&mut app).is_empty());
    assert_eq!(app.search_phase(), SearchPhase::Out);

    // After a move to the parent's proxies, where a 401 asks for a sign-in.
    let mut app = reading_nas_directly();
    search_moon(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    searched(&mut app, "light");
    app.apply_event(declined());
    app.apply_event(moved_to_attic());
    assert_eq!(app.apply_event(refused_to("guest-T1")), search_ask(&app, "light"));
    assert!(app.connected && app.session.token.is_some(), "attic refused nobody");
    no_form(&app);
    // The next is of the ask that went to attic: its own sign-in.
    let event = refused(&app);
    assert_eq!(form_after(&mut app, event).as_deref(), Some(ATTIC));
    assert!(!app.connected);
}

/// Two rooms out on the old ticket, and the second one's 401 late: both had
/// been asked again by then, so it found nothing on the old ticket and was
/// taken for the token in hand. The good new ticket was refused, or, on the
/// parent's proxies, the user signed out of the parent.
#[test]
fn a_late_401_to_the_ticket_left_behind_says_nothing_of_the_new_token() {
    for to_attic in [false, true] {
        let mut app = reading_nas_directly();
        open_a_folder(&mut app);
        search_moon(&mut app);
        app.apply_event(refused(&app));
        ticks(&mut app);
        app.apply_event(if to_attic { declined() } else { granted("T2") });
        let effects = app.apply_event(if to_attic { moved_to_attic() } else { moved("guest-T2") });
        assert_eq!(rooms_asked(&effects).len(), 2, "both are asked again");
        let effects = app.apply_event(refused_to("guest-T1"));
        assert!(effects.is_empty(), "{effects:?}");
        assert!(app.connected && app.session.token.is_some(), "to attic: {to_attic}: signed out");
        assert_eq!(app.direct[&nas()].refused, None, "nobody refused the new one");
        assert!(app.files.loading && app.search_phase() == SearchPhase::Out, "they wait on");
        no_form(&app);
    }
}

/// Keep a copy asks the parent. The parent's 401 to it, with the peer read
/// over its own tunnel, was taken for the peer's: a good guest ticket was
/// refused and another asked for, at every poll of the copies.
#[test]
fn a_parents_401_to_keep_a_copy_refuses_no_guest_ticket() {
    let mut app = reading_nas_directly();
    a_copy_starting(&mut app);
    app.apply_event(refused_to("at"));
    assert!(!app.keep.gate.asking, "it is answered");
    assert_eq!(app.direct[&nas()].refused, None, "the peer said nothing");
    assert!(direct_asks(&ticks(&mut app)).is_empty());
    assert!(app.connected && app.session_is_direct());
}

/// Signed in again at the parent for its peer, with an ask still out on the
/// token from before: its 401 signed the user straight out again.
#[test]
fn a_401_to_the_token_from_before_a_sign_in_does_not_undo_it() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "new"));
    app.apply_event(refused_to("at"));
    assert!(app.connected, "attic takes the new one");
    assert_eq!(app.session.token.as_deref(), Some("new"));
    no_form(&app);
}

/// Two servers picked one after the other, the first of them answering with
/// "sign in": the form opened at that one, over the Connect to the second,
/// and a password typed for the second went to the first.
#[test]
fn a_server_left_that_asks_for_a_sign_in_opens_no_form() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.adopt_server(office_session(), None);
    app.message = None;
    app.apply_event(attic_asks());
    assert!(app.connecting && app.message.is_none(), "office has not answered: {:?}", app.message);
    no_form(&app);

    // Back at Nas, attic's form is up, and office asks for a sign-in now.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    assert_eq!(form_after(&mut app, attic_asks()).as_deref(), Some(ATTIC));
    let office = Event::NeedsLogin { server: OFFICE.into(), id: OFFICE.into(), token: Some("ot".into()) };
    assert_eq!(form_after(&mut app, office), None, "the form stays where it is");

    // Neither has an account: no token tells them apart.
    let public = |server: &str| Session { server: server.into(), server_id: server.into(), ..Default::default() };
    let mut app = App::new(None, None, None);
    app.adopt_server(public(OFFICE), None);
    app.adopt_server(public(ATTIC), None);
    app.apply_event(Event::NeedsLogin { server: OFFICE.into(), id: OFFICE.into(), token: None });
    no_form(&app);
}

/// Connected twice over, the second time refused: the session is up, and the
/// refusal of a Connect ends none. It was begun again under the user's hands,
/// or a sign-in opened over it.
#[test]
fn a_connect_refused_after_another_was_answered_changes_nothing() {
    let mut app = on_nas_directly();
    assert!(connects(&app.apply_event(turned_away("guest-T1"))).is_empty());
    assert!(app.connected);

    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    app.apply_event(attic_asks());
    assert!(app.connected);
    no_form(&app);
}

/// The system hands a port that a peer's tunnel let go to the next one, here
/// a server of one's own. Its 401 was taken for the peer's, and no sign-in
/// was ever offered.
#[test]
fn a_port_a_peers_tunnel_had_is_the_next_ones() {
    let mut app = federated_app();
    app.apply_event(Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    app.apply_event(Event::TunnelClosed { id: nas() });
    app.apply_event(Event::TunnelUp { id: faraway().id, local_url: NAS_BRIDGE.into(), local_token: "ft".into() });
    app.session = Session {
        server: NAS_BRIDGE.into(),
        server_id: faraway().id,
        token: Some("far".into()),
        ..Default::default()
    };
    let event = refused(&app);
    assert_eq!(form_after(&mut app, event).as_deref(), Some(NAS_BRIDGE));
    assert!(!app.connected);
}

/// The port a peer's tunnel let go may be the next one's before the session
/// has moved off it. The peer's songs and covers were asked for there with
/// that one's loopback token, and its server was sent the guest's.
#[test]
fn a_song_asked_for_at_a_port_let_go_carries_no_other_tunnels_token() {
    let mut app = on_nas_directly();
    let local = |app: &App| app.reach(&app.origin()).unwrap().local_token;
    assert_eq!(local(&app).as_deref(), Some("lt"));
    app.apply_event(Event::TunnelClosed { id: nas() });
    app.apply_event(Event::TunnelUp { id: faraway().id, local_url: NAS_BRIDGE.into(), local_token: "ft".into() });
    assert_eq!((app.session.server.as_str(), local(&app)), (NAS_BRIDGE, None));
}

/// A room waits for the ticket to be renewed when another 401 lands, to a
/// token the session has nothing to do with: the parent's own, to Keep a
/// copy. The room was asked again at once, with the ticket just refused.
#[test]
fn a_401_to_another_token_asks_no_room_before_its_ticket_is_renewed() {
    let mut app = reading_nas_directly();
    let asked = rooms_asked(&open_a_folder(&mut app));
    app.apply_event(refused(&app));
    assert!(rooms_asked(&app.apply_event(refused_to("at"))).is_empty(), "nothing is renewed yet");
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), asked);
}

/// The new ticket refused in its turn, with the room still waiting.
#[test]
fn a_ticket_renewed_twice_asks_the_room_again_each_time() {
    for Wait { what, press, .. } in WAITS {
        let mut app = reading_nas_directly();
        let asked = rooms_asked(&press(&mut app));
        for next in ["T2", "T3"] {
            app.apply_event(refused(&app));
            assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)], "{what}: {next}");
            app.apply_event(granted(next));
            assert_eq!(rooms_asked(&app.apply_event(moved(&format!("guest-{next}")))), asked, "{what}: {next}");
        }
    }
}

/// A peer that takes every new ticket for the move and refuses it for the
/// read would have its parent mint for as long as the room stood there.
#[test]
fn a_room_refused_with_every_new_ticket_is_not_asked_for_ever() {
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    let mut asks = 0;
    for n in 2..12 {
        app.apply_event(refused(&app));
        ticks(&mut app);
        app.apply_event(granted(&format!("T{n}")));
        asks += rooms_asked(&app.apply_event(moved(&format!("guest-T{n}")))).len();
        if !app.files.loading {
            break;
        }
    }
    assert_eq!(asks, 2);
    assert_eq!((app.path.as_str(), app.files.loading), ("music", false), "it ends as a failed browse");
    assert_eq!(app.message.as_ref().map(|m| m.kind), Some(MessageKind::Error));
    assert_eq!(rooms_asked(&open_a_folder(&mut app)), [folder_ask(&app, "music/Air")], "a press asks afresh");
    app.apply_event(refused(&app));
    assert!(app.files.loading, "and is renewed like the first");
}

/// The parent declines direct access instead of renewing it: its proxies
/// take the session, and the room is asked again through them.
#[test]
fn a_renewal_declined_asks_the_room_again_through_the_parent() {
    for Wait { what, press, .. } in WAITS {
        let mut app = reading_nas_directly();
        let asked = rooms_asked(&press(&mut app));
        let waiting = rooms(&app);
        app.apply_event(refused(&app));
        ticks(&mut app);
        let effects = app.apply_event(declined());
        assert_eq!(moves(&effects), [(ATTIC.to_string(), Some("at".to_string()))], "{what}");
        assert_eq!(rooms(&app), waiting, "{what}");
        assert_eq!(rooms_asked(&app.apply_event(moved_to_attic())), asked, "{what}");
        assert!(!app.session_is_direct() && app.connected, "{what}");
        assert_eq!(rooms(&app), waiting, "{what}");
    }
}

/// A wait for a renewal that does not come would have no end: "searching…"
/// for as long as the room was open. Whichever way the renewal fails, the
/// room ends as it does when its ask fails, and the next press asks again.
#[test]
fn a_renewal_that_fails_ends_the_wait_as_an_error_does() {
    let _en = english();
    type Failure = fn() -> Vec<Event>;
    let failures: [(&str, Failure, &str); 3] = [
        ("failed", || vec![not_granted()], "Nas: 502 Bad Gateway"),
        ("the same ticket", || vec![granted("T1")], "Couldn't renew access to Nas."),
        // Not that it stays where it is: that is the ticket refused.
        ("not moved", || vec![granted("T2"), not_moved()], "Nas: timed out"),
    ];
    for (how, events, says) in failures {
        for Wait { what, press, fails } in WAITS {
            let mut plain = reading_nas_directly();
            press(&mut plain);
            let end = fails(&plain);
            plain.apply_event(end);

            let mut app = reading_nas_directly();
            let asked = rooms_asked(&press(&mut app));
            app.apply_event(refused(&app));
            ticks(&mut app);
            for event in events() {
                app.apply_event(event);
            }
            ticks(&mut app);
            assert_eq!(rooms(&app), rooms(&plain), "{what}, {how}");
            let note = app.message.as_ref().map(|m| (m.text.as_str(), m.kind));
            assert_eq!(note, Some((says, MessageKind::Error)), "{what}, {how}");
            assert!(app.connected, "{what}, {how}");

            // The next press asks, and is renewed like the first.
            assert_eq!(rooms_asked(&press(&mut app)), asked, "{what}, {how}");
            app.apply_event(refused(&app));
            let effects = ticks(&mut app);
            if how == "not moved" {
                assert!(direct_asks(&effects).is_empty(), "{what}: T2 is good, and in hand");
            } else {
                assert_eq!(direct_asks(&effects), [(3, true)], "{what}, {how}");
                app.apply_event(granted("T3"));
            }
            assert_eq!(rooms_asked(&app.apply_event(moved("guest-T3"))), asked, "{what}, {how}");
        }
    }
}

/// A move that failed left the session on the ticket it had, and that
/// ticket's next 401 found a newer one in hand, which nobody had refused and
/// nothing moved the session onto.
#[test]
fn a_401_after_a_failed_move_moves_the_session_again() {
    let mut app = reading_nas_directly();
    app.apply_event(granted("T2"));
    app.apply_event(not_moved());
    open_a_folder(&mut app);
    let effects = app.apply_event(refused(&app));
    assert_eq!(moves(&effects), [(NAS_BRIDGE.to_string(), Some("guest-T2".to_string()))]);
    assert_eq!(app.direct[&nas()].refused, None);
    assert!(moves(&app.apply_event(refused(&app))).is_empty(), "the move is out");
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), [folder_ask(&app, "music/Air")]);
}

/// The peer refused the new ticket at the move itself: its key replaced
/// meanwhile. The ticket stood as good, so each press had its 401, the same
/// move and the same refusal, and the parent was not asked for a better one
/// before this one grew old, most of a day later. A press asks it; the App
/// on its own asks no more often than after any refusal.
#[test]
fn a_ticket_refused_at_the_move_is_renewed_as_any_refused_one_is() {
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    app.apply_event(granted("T2"));
    app.apply_event(Event::RetargetFailed { identity: nas(), why: "401".into(), refused: Some("guest-T2".into()) });
    assert_eq!((app.path.as_str(), app.files.loading), ("music", false), "the room is told");
    assert_eq!(app.direct[&nas()].refused.as_deref(), Some("mstrfedg1:T2"));
    assert!(direct_asks(&ticks(&mut app)).is_empty(), "the gap holds, or it would mint without end");

    let asked = rooms_asked(&open_a_folder(&mut app));
    let effects = app.apply_event(refused(&app));
    assert!(moves(&effects).is_empty(), "not to T2 again: {effects:?}");
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
    app.apply_event(granted("T3"));
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T3"))), asked);

    // A move to the parent's proxies refused says nothing of the guest's.
    let mut app = reading_nas_directly();
    app.apply_event(Event::RetargetFailed { identity: nas(), why: "401".into(), refused: Some("at".into()) });
    assert_eq!(app.direct[&nas()].refused, None);
}

/// The 401 of a read still on the old ticket, with the new one in hand and
/// the move out: the new one was marked refused, and another asked for.
#[test]
fn a_401_refuses_the_ticket_the_session_reads_with_and_no_newer_one() {
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(granted("T2"));
    let effects = app.apply_event(refused(&app));
    assert!(moves(&effects).is_empty(), "the move is out already: {effects:?}");
    assert_eq!(app.direct[&nas()].refused, None);
    assert!(direct_asks(&ticks(&mut app)).is_empty());
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), [folder_ask(&app, "music/Air")]);
}

/// An ask for the next ticket was out already, the old one near its end,
/// when the 401 came. The parent may answer that ask with the same ticket,
/// which says nothing of the refusal: it is asked again, for a new one,
/// before the room gives up.
#[test]
fn an_ask_from_before_the_refusal_does_not_answer_for_it() {
    let mut app = reading_nas_directly();
    app.direct.get_mut(&nas()).unwrap().ticket = Some(guest("T1", 80_000, 6_400));
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, false)], "near its end");
    let asked = rooms_asked(&open_a_folder(&mut app));
    app.apply_event(refused(&app));
    app.apply_event(granted("T1"));
    assert!(app.files.loading, "it waits on");
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)], "a new one is asked for");
    app.apply_event(granted("T2"));
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T2"))), asked);

    // No more does its failure.
    let mut app = reading_nas_directly();
    app.direct.get_mut(&nas()).unwrap().ticket = Some(guest("T1", 80_000, 6_400));
    ticks(&mut app);
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    app.apply_event(not_granted());
    assert!(app.files.loading, "it waits on");
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
}

/// The parent is a Quick Connect server, whose tunnel was let go while the
/// peer's own served. It is dialled for the asking, and then the peer's is,
/// with the new ticket: the room waits through both. The tick that dialled
/// ended the wait, with the renewal on its way.
#[test]
fn a_room_waits_while_a_tunnel_it_needs_is_dialled() {
    let mut app = reading_nas_directly();
    let parent = faraway().id;
    let pid = crate::config::peer_identity(&parent, 3);
    let state = app.direct.remove(&nas()).unwrap();
    app.direct.insert(pid.clone(), state);
    app.tunnels.clear();
    app.apply_event(Event::TunnelUp { id: pid.clone(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    app.session.server_id = pid.clone();
    app.session.peer = Some((parent.clone(), 3));
    app.servers.push(faraway());
    app.direct_offered.insert(parent.clone());
    let opens = |effects: &[Effect], tunnel: &str| {
        effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::TunnelOpen { id, .. }) if id == tunnel))
    };

    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    assert!(opens(&ticks(&mut app), &parent));
    assert!(app.files.loading, "the parent's is dialling");
    app.apply_event(Event::TunnelClosed { id: pid.clone() });
    app.apply_event(Event::TunnelUp { id: parent.clone(), local_url: "http://127.0.0.1:6000".into(), local_token: "pt".into() });
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
    let answer = crate::api::types::DirectAnswer::Granted(guest("T2", 60, 86_340));
    app.apply_event(Event::DirectAccess { parent, id: 3, answer });
    assert!(opens(&ticks(&mut app), &pid));
    assert!(app.files.loading, "the peer's is dialling");
    let bridge = "http://127.0.0.1:5001";
    let up = Event::TunnelUp { id: pid, local_url: bridge.into(), local_token: "lt".into() };
    assert_eq!(moves(&app.apply_event(up)), [(bridge.to_string(), Some("guest-T2".to_string()))]);
}

/// What the rooms waited for at the server left is nothing to the next: a
/// move that failed there ended the wait for the first folder here.
#[test]
fn a_wait_at_the_server_left_is_not_the_next_ones() {
    let mut app = reading_nas_directly();
    app.direct_offered.clear();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    app.adopt_server(nas_session(), None);
    app.apply_event(not_moved());
    assert!(app.files.loading, "the Connect is out");
}

/// Connected over the peer's tunnel, then, picked again, through the parent,
/// with a list refused in between. The second answer forgot that it waited
/// for a renewal, and it loaded for ever. The folder is asked anew with the
/// Connect, and waits for its own answer.
#[test]
fn a_list_refused_between_two_connects_does_not_wait_for_ever() {
    let mut app = reaching_nas_directly();
    app.apply_event(Event::TunnelClosed { id: nas() });
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1"));
    open_the_albums(&mut app);
    app.apply_event(refused_to("guest-T1"));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    ticks(&mut app);
    app.apply_event(not_granted());
    assert!(!app.library.loading, "it is told");
    assert!(app.files.loading, "attic's answer is out");
}

/// The parent's word about another of its peers, which the queue has rows of,
/// is nothing to a room that waits here.
#[test]
fn another_peers_ticket_not_granted_ends_no_wait_here() {
    let mut app = reading_nas_directly();
    let asked = DirectState { asking: true, last_ask: Some(crate::clock::Instant::now()), ..Default::default() };
    app.direct.insert(crate::config::peer_identity(ATTIC, 4), asked);
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    let answer = crate::api::types::DirectAnswer::Failed("502 Bad Gateway".into());
    app.apply_event(Event::DirectAccess { parent: ATTIC.into(), id: 4, answer });
    assert!(app.files.loading);
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
}

/// The peer's tunnel closing takes the session back to the parent's proxies
/// when it is this peer's and the session is on it, a move onto a new ticket
/// out or not: that one comes too late to a closed port.
#[test]
fn only_the_sessions_own_tunnel_going_moves_it() {
    let to_attic = [(ATTIC.to_string(), Some("at".to_string()))];
    let loft = crate::config::peer_identity(ATTIC, 4);
    let mut app = reading_nas_directly();
    app.apply_event(Event::TunnelUp { id: loft.clone(), local_url: "http://127.0.0.1:5004".into(), local_token: "lt".into() });
    assert!(moves(&app.apply_event(Event::TunnelClosed { id: loft })).is_empty(), "another peer's");

    app.apply_event(granted("T2"));
    assert_eq!(moves(&app.apply_event(Event::TunnelClosed { id: nas() })), to_attic, "the move to T2 is out");
    app.apply_event(not_moved());
    app.apply_event(moved_to_attic());
    assert!(moves(&app.apply_event(declined())).is_empty(), "it is at attic's proxies");
}

/// Two tickets granted in a row, a move for each: the first one failed ends
/// no wait that the second serves.
#[test]
fn a_room_waits_for_the_second_move_when_the_first_fails() {
    let mut app = reading_nas_directly();
    let asked = rooms_asked(&open_a_folder(&mut app));
    app.apply_event(refused(&app));
    app.apply_event(granted("T2"));
    app.apply_event(granted("T3"));
    app.apply_event(not_moved());
    assert!(app.files.loading);
    assert_eq!(rooms_asked(&app.apply_event(moved("guest-T3"))), asked);
}

/// Two lapses with no answer between them, and a room gives up. One answered
/// in between starts the count again, and a move no room waited for does not
/// count: a session of some days had its next lapse end as a failure.
#[test]
fn only_renewals_without_an_answer_between_them_are_counted() {
    let mut app = reading_nas_directly();
    let mut lapse = |n: usize| {
        let asked = rooms_asked(&open_a_folder(&mut app));
        app.apply_event(refused(&app));
        ticks(&mut app);
        app.apply_event(granted(&format!("T{n}")));
        assert_eq!(rooms_asked(&app.apply_event(moved(&format!("guest-T{n}")))), asked, "lapse {n}");
        app.apply_event(listed(&app, listing("music/Air", &[], &["a.mp3"])));
        app.handle_action(Action::Back);
        for day in ["a", "b", "c"] {
            app.apply_event(granted(&format!("T{n}{day}")));
            app.apply_event(moved(&format!("guest-T{n}{day}")));
        }
    };
    (2..6).for_each(&mut lapse);
}

/// An ask for an album's credit: its number, its session's, and the artist.
type CreditAsked = (u64, u64, String);

fn credit_asks(effects: &[Effect]) -> Vec<CreditAsked> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::AlbumCredit { seq, generation, artist }) => Some((*seq, *generation, artist.clone())),
            _ => None,
        })
        .collect()
}

/// The album asked for as `node` answers with one song of Vela's, which names
/// no credit.
fn lumen_lands(app: &mut App, node: &LibraryNode) -> Vec<Effect> {
    let (generation, node) = (app.session_gen(), node.clone());
    let data = LibraryData::Tracks(vec![track_by("music/Lumen/01.mp3", "Vela")]);
    app.apply_event(Event::Library { generation, node, dest: Tab::Library, data })
}

fn it_is_velas(ask: &CreditAsked) -> Event {
    let row = crate::api::types::ArtistAlbumRow {
        name: Some("Lumen".into()),
        album_artist: Some("Vela".into()),
        credit_listed: true,
        ..Default::default()
    };
    Event::AlbumCredit { seq: ask.0, generation: ask.1, rows: Some(vec![row]), refused: None }
}

fn credit_refused_to(ask: &CreditAsked, token: &str) -> Event {
    Event::AlbumCredit { seq: ask.0, generation: ask.1, rows: None, refused: Some(token.into()) }
}

/// A 401 to an album's credit was "no rows": the page had no credit, and
/// with it no word and no marks, until the album was left and opened again.
/// It is asked once more, once access is renewed or at once where it was
/// refused to a token the session has left, and counts as no room's renewal.
#[test]
fn an_albums_credit_refused_to_a_guest_is_asked_once_more() {
    let on_an_album = || {
        let mut app = reading_nas_directly();
        open_an_album(&mut app);
        let node = app.library_node().clone();
        let asked = credit_asks(&lumen_lands(&mut app, &node));
        assert_eq!(asked.len(), 1);
        (app, asked[0].clone())
    };
    let names_vela = |app: &mut App, ask: &CreditAsked| {
        assert_eq!(ask.2, "Vela");
        app.apply_event(it_is_velas(ask));
        assert_eq!(app.album_credit_words().as_deref(), Some("Vela"));
        assert_eq!(app.room_asks.renewals, 0, "the rooms have theirs yet");
    };

    // Renewed.
    let renewed = || {
        let (mut app, first) = on_an_album();
        assert!(credit_asks(&app.apply_event(credit_refused_to(&first, "guest-T1"))).is_empty(), "not with that token");
        assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
        assert!(app.album_credit_resolving());
        app.apply_event(granted("T2"));
        let again = credit_asks(&app.apply_event(moved("guest-T2")));
        assert_eq!(again.len(), 1);
        (app, again[0].clone())
    };
    let (mut app, again) = renewed();
    names_vela(&mut app, &again);

    // The renewal took longer than the eight seconds an answer is waited for.
    let (mut app, first) = on_an_album();
    app.apply_event(credit_refused_to(&first, "guest-T1"));
    assert_eq!(direct_asks(&ticks(&mut app)), [(3, true)]);
    app.tick_at(crate::clock::Instant::now() + secs(9));
    assert!(app.album_credit_resolving(), "nothing of it is out");
    app.apply_event(granted("T2"));
    let again = credit_asks(&app.apply_event(moved("guest-T2")));
    names_vela(&mut app, &again[0]);

    // Refused to the next one too: that is its answer.
    let (mut app, again) = renewed();
    assert!(app.apply_event(credit_refused_to(&again, "guest-T2")).is_empty(), "no third time");
    assert!(!app.album_credit_resolving() && app.connected);

    // The session had moved before the old token's refusal came.
    let (mut app, first) = on_an_album();
    app.apply_event(granted("T2"));
    assert!(credit_asks(&app.apply_event(moved("guest-T2"))).is_empty(), "it is out");
    let again = credit_asks(&app.apply_event(credit_refused_to(&first, "guest-T1")));
    assert_eq!(again.len(), 1);
    names_vela(&mut app, &again[0]);

    // The renewal does not come: the page's marks wait for nothing.
    let (mut app, first) = on_an_album();
    app.apply_event(credit_refused_to(&first, "guest-T1"));
    ticks(&mut app);
    app.apply_event(not_granted());
    assert!(!app.album_credit_resolving());

    // The page was left meanwhile.
    let (mut app, first) = on_an_album();
    app.apply_event(credit_refused_to(&first, "guest-T1"));
    open_the_albums(&mut app);
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert!(credit_asks(&app.apply_event(moved("guest-T2"))).is_empty());
}

/// An album left and opened again while its credit was still being asked: the
/// answer was put on the page that waited for its tracks, and those, asked for
/// without a credit, were taken for another page's. "Loading" stood until the
/// album was left. A renewal asks for both at once, and either may be first.
#[test]
fn an_album_opened_again_takes_its_tracks_before_its_credit() {
    let on_lumen = || {
        let mut app = reading_nas_directly();
        open_an_album(&mut app);
        let node = app.library_node().clone();
        let asked = credit_asks(&lumen_lands(&mut app, &node)).remove(0);
        (app, node, asked)
    };
    let open_again = |app: &mut App, node: &LibraryNode| {
        open_the_albums(app);
        let effects = app.open_library_node(node.clone(), true);
        app.note_pending(&effects);
        assert!(app.library.loading);
    };
    let (mut app, node, first) = on_lumen();
    open_again(&mut app, &node);
    app.apply_event(it_is_velas(&first));
    let anew = credit_asks(&lumen_lands(&mut app, &node)).remove(0);
    assert!(!app.library.loading && matches!(app.library.entries.last(), Some(Entry::Track { .. })));
    app.apply_event(it_is_velas(&anew));
    assert_eq!(app.album_credit_words().as_deref(), Some("Vela"));

    let (mut app, node, first) = on_lumen();
    app.apply_event(credit_refused_to(&first, "guest-T1"));
    open_again(&mut app, &node);
    ticks(&mut app);
    app.apply_event(granted("T2"));
    assert!(credit_asks(&app.apply_event(moved("guest-T2"))).is_empty(), "its tracks first");
    assert_eq!(credit_asks(&lumen_lands(&mut app, &node)).len(), 1);
}

/// Nothing will renew it. The parent offers direct access no longer: its
/// proxies take the session. Or the parent is a Quick Connect server whose
/// own tunnel is down, so nobody can be asked: the wait is over.
#[test]
fn a_ticket_nothing_will_renew_leaves_no_room_waiting() {
    let mut app = reading_nas_directly();
    let asked = rooms_asked(&open_a_folder(&mut app));
    app.direct_offered.clear();
    assert_eq!(moves(&app.apply_event(refused(&app))), [(ATTIC.to_string(), Some("at".to_string()))]);
    ticks(&mut app);
    assert!(app.files.loading, "the move is out");
    assert_eq!(rooms_asked(&app.apply_event(moved_to_attic())), asked);

    let mut app = reading_nas_directly();
    let parent = format!("{}attic", crate::quickconnect::TUNNEL_ID_PREFIX);
    let pid = crate::config::peer_identity(&parent, 3);
    let state = app.direct.remove(&nas()).unwrap();
    app.direct.insert(pid.clone(), state);
    app.session.server_id = pid;
    app.session.peer = Some((parent.clone(), 3));
    app.direct_offered.insert(parent.clone());
    app.tunnels.insert(parent, TunnelState::Down { rejected: true, why: "the code was turned off".into() });
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    assert_eq!((app.path.as_str(), app.files.loading), ("music", false));
    assert!(app.message.as_ref().unwrap().text.ends_with("the code was turned off"), "{:?}", app.message);
}

/// The session went elsewhere before the renewal came: what waited was the
/// peer's, and is asked of nobody. Back at the peer, its Connected browses,
/// and nothing is asked twice.
#[test]
fn a_session_gone_elsewhere_or_connected_anew_asks_nothing_again() {
    let ping = || Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() });
    for Wait { what, press, .. } in WAITS {
        let mut app = reading_nas_directly();
        press(&mut app);
        app.apply_event(refused(&app));
        ticks(&mut app);
        let attic = Session { server: ATTIC.into(), server_id: ATTIC.into(), token: Some("at".into()), ..Default::default() };
        app.adopt_server(attic, None);
        assert!(moves(&app.apply_event(granted("T2"))).is_empty(), "{what}: not this session's");
        app.apply_event(Event::Connected {
            server: ATTIC.into(),
            id: ATTIC.into(),
            username: None,
            token: Some("at".into()),
            ping: ping(),
        });
        assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty(), "{what}");
        assert_eq!(app.session.server, ATTIC, "{what}");

        app.adopt_server(nas_session(), Some("music".into()));
        let effects = app.apply_event(Event::Connected {
            server: NAS_BRIDGE.into(),
            id: nas(),
            username: None,
            token: Some("guest-T2".into()),
            ping: ping(),
        });
        assert_eq!(rooms_asked(&effects), [folder_ask(&app, "music")], "{what}: the Connected's own");
        assert!(rooms_asked(&app.apply_event(moved("guest-T2"))).is_empty(), "{what}");
    }
}

/// Picked twice before the parent answered, the peer is connected twice, and
/// a list opened in between is asked with the parent's token. The second
/// answer forgot that. Moved onto the peer's tunnel, the late 401 was nobody's
/// and the list loaded for ever.
#[test]
fn a_list_asked_between_two_connects_is_asked_again_after_the_move() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    let asked = rooms_asked(&open_the_albums(&mut app));
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    app.apply_event(moved("guest-T1"));
    assert!(rooms_asked(&app.apply_event(refused_to("at"))).contains(&asked[0]));
}

/// The worker had moved already, and had not said so, as a list was opened:
/// it went with the new ticket. That one refused in its turn, after another
/// move, is neither the token the App asked with nor the one it has.
#[test]
fn a_list_asked_as_the_session_moves_is_asked_again_after_the_next_move() {
    let mut app = reading_nas_directly();
    let asked = rooms_asked(&open_the_albums(&mut app));
    app.apply_event(moved("guest-T2"));
    app.apply_event(moved("guest-T3"));
    assert_eq!(rooms_asked(&app.apply_event(refused_to("guest-T2"))), asked[..]);
    assert!(app.apply_event(refused_to("guest-T2")).is_empty(), "it is out with the token there is");
}

/// The peer's folder window open and its start out, asked of the parent.
fn a_copy_starting(app: &mut App) {
    let folder = app.keep_folder("music/Air").expect("a folder of the peer's");
    app.keep_open_off(folder);
    app.keep.flow.as_mut().expect("its window").phase = super::keep::KeepPhase::Starting { ticket: 7 };
    app.keep.gate.asking = true;
}

/// Keep a copy asks the parent, of whom the peer's 401 to a room says
/// nothing: a start that was out went back to the choosing. Nor is it an
/// answer to a preview of Auto DJ's, which says itself that it was refused.
#[test]
fn a_guests_401_to_a_room_ends_no_wait_of_keep_a_copys() {
    let mut app = reading_nas_directly();
    a_copy_starting(&mut app);
    app.dj_panel.sample_pending = true;
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    assert_eq!(app.keep.flow.as_ref().unwrap().phase, super::keep::KeepPhase::Starting { ticket: 7 });
    assert!(app.keep.gate.asking);
    assert!(app.dj_panel.sample_pending, "its own answer is still to come");
    // Nor does an error, which names no ask.
    app.apply_event(Event::Error("no answer".into()));
    assert!(app.keep.gate.asking);
}

/// Keep a copy's window says that its start was refused with a 401.
fn start_refused(app: &App) -> bool {
    use super::keep::KeepPhase;
    let phase = &app.keep.flow.as_ref().expect("its window").phase;
    matches!(phase, KeepPhase::Refused(crate::api::PluginFailure::Refused { status: 401, .. }))
}

/// The parent's own token may be the dead one: its 401 to Keep a copy's
/// start left the window saying "starting" until it was closed, no mark and
/// no word coming either. It ends Keep's waits, with a room waiting or none,
/// and no wait of the room's, which asked the peer. The window says why.
#[test]
fn a_parents_401_leaves_no_wait_of_keep_a_copys_for_ever() {
    for reading in [false, true] {
        let mut app = reading_nas_directly();
        if reading {
            open_a_folder(&mut app);
        }
        a_copy_starting(&mut app);
        assert!(app.apply_event(refused_to("at")).is_empty());
        assert!(start_refused(&app) && !app.keep.gate.asking, "reading: {reading}");
        assert_eq!(app.files.loading, reading, "the peer has not answered");
    }
}

/// Keep a copy's state is set aside with a question of its out as the user
/// goes on to another own server. The 401 to it ended the waits in front,
/// which asked office, and left attic's: back there, Keep a copy was never
/// offered.
#[test]
fn a_401_ends_the_waits_of_keep_a_copy_at_the_server_that_refused() {
    let mut app = reading_nas_directly();
    app.servers.push(KnownServer { id: OFFICE.into(), token: Some("ot".into()), ..app.servers[0].clone() });
    a_copy_starting(&mut app);
    app.adopt_server(office_session(), None);
    app.keep.gate.asking = true;
    app.apply_event(refused_to("at"));
    assert!(app.keep.gate.asking, "office is still to answer");
    app.adopt_server(nas_session(), None);
    assert!(!app.keep.gate.asking, "attic has");
}

/// The same of a parent with no accounts, which starts to ask for one: its
/// 401 names no token, and the window said "starting" until it was closed.
#[test]
fn a_401_to_no_token_ends_the_waits_of_keep_a_copy_at_a_parent_without_accounts() {
    let mut app = reading_nas_directly();
    app.servers[0].token = None;
    a_copy_starting(&mut app);
    app.apply_event(Event::Unauthorized { token: None });
    assert!(start_refused(&app));
    assert!(app.connected && app.session_is_direct(), "the peer said nothing");
}

/// attic takes copies: its flags, and its answer to the gate they open.
fn attic_takes_copies(app: &mut App) {
    let ping = crate::api::types::Ping { discovery_plugins: true, ..Default::default() };
    app.keep_own_pinged(ATTIC.into(), Some(Box::new(ping)));
    let listing = serde_json::json!({
        "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["folder"] }],
        "jobs": { "allowed": true }
    });
    let plugins = Ok(Box::new(serde_json::from_value(listing).expect("a listing")));
    app.apply_event(Event::KeepGate { generation: app.keep.epoch, plugins, destination: None });
    assert!(app.keep_listed());
}

/// What each frame of the folder `music/{name}` asks of its row's marks.
fn marks_asked(app: &mut App, name: &str) -> usize {
    use super::keep::{MarkAsk, MarksPage};
    let row = format!("music/{name}/live");
    let effects = app.keep_marks_ask(&MarksPage::Files(format!("music/{name}")), &[MarkAsk::Folder(&row)]);
    effects.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::JobsLookup { .. }))).count()
}

/// The parent's sign-in had died, and the peer was read over its own tunnel,
/// which no 401 of the parent's ends. What a frame asks of the parent and has
/// not got, it asks again: the page's marks were looked up as fast as the
/// refusals came, and so were the folders of an open picker, for as long as
/// they were on screen. Refused, they are as failed as with any other answer.
#[test]
fn what_a_frame_asks_of_a_parent_that_refuses_it_is_asked_once() {
    let _en = english();
    let mut app = reading_nas_directly();
    attic_takes_copies(&mut app);
    assert_eq!(marks_asked(&mut app, "Air"), 1);
    app.apply_event(refused_to("at"));
    assert_eq!(marks_asked(&mut app, "Air"), 0, "it would be refused again");
    assert_eq!(marks_asked(&mut app, "Cassini"), 1, "another page asks for itself");
    app.apply_event(refused_to("at"));
    assert_eq!(marks_asked(&mut app, "Air"), 1, "and this one when it is opened anew");

    let folders = |app: &mut App| app.keep_dest_list("/copies").len();
    assert_eq!(folders(&mut app), 1);
    app.apply_event(refused_to("at"));
    assert_eq!(folders(&mut app), 0);
    let told = app.keep_dest_folders("/copies");
    let words = |folders: &super::keep::Folders| match folders {
        super::keep::Folders::Failed(why) => why.words().to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(told.map(words).as_deref(), Some("session expired — sign in again"));
}

/// Signed in again at the parent on the way to its peer, the user had that
/// sign-in for the one session: it was not saved, so all else that asks the
/// parent, Keep a copy and the peer's ticket too, went on with the token that
/// had died, and the next start asked for the password again. A Connect with
/// no sign-in before it has nothing to save.
#[test]
fn a_sign_in_made_for_a_peer_is_saved() {
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    assert!(!app.apply_event(connected_to(ATTIC, &nas(), "at")).contains(&Effect::SaveSession), "it had it");

    app.adopt_server(nas_session(), None);
    app.apply_event(attic_asks());
    let ping = Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() });
    let (username, token) = (Some("paul".into()), Some("new".into()));
    let signed_in = Event::Connected { server: ATTIC.into(), id: nas(), username, token, ping };
    let effects = app.apply_event(signed_in);
    assert!(effects.contains(&Effect::SaveSession));
    // What is asked of the parent beside it does not go with the dead one.
    assert_eq!(app.servers[0].token.as_deref(), Some("new"));
    assert!(!format!("{effects:?}").contains("\"at\""), "{effects:?}");

    // Over the peer's tunnel the token is a guest's, whoever is signed in.
    let mut app = reaching_nas_directly();
    app.session.username = Some("paul".into());
    assert!(!app.apply_event(connected_to(NAS_BRIDGE, &nas(), "guest-T1")).contains(&Effect::SaveSession));
}

/// The parent takes its own sign-in no longer, and the peer's ticket has run
/// out: each press ended in the words the command line has for a 401, in
/// English and naming a command.
#[test]
fn a_parent_that_takes_its_sign_in_no_longer_is_not_told_of_in_the_command_lines_words() {
    let _en = english();
    let mut app = reading_nas_directly();
    open_a_folder(&mut app);
    app.apply_event(refused(&app));
    ticks(&mut app);
    let answer = crate::api::types::DirectAnswer::SignedOut;
    app.apply_event(Event::DirectAccess { parent: ATTIC.into(), id: 3, answer });
    assert!(!app.files.loading);
    let said = app.message.as_ref().map(|m| (m.text.as_str(), m.kind));
    assert_eq!(said, Some(("Couldn't renew access to Nas.", MessageKind::Error)));
}

/// The Genres list of the DJ's own server, refused: that ends no session, and
/// the picker said "loading genres" until it was closed. Nor does the answer
/// that comes after all find it shut.
#[test]
fn a_401_ends_the_genres_pickers_loading() {
    let _en = english();
    let sheet: fn(&mut App) -> Vec<Effect> = |app| app.dj_genres_ask(GenreSource::Tag);
    let picker: fn(&mut App) -> Vec<Effect> = App::open_genre_picker;
    for open in [sheet, picker] {
        let mut app = federated_app();
        app.servers.push(KnownServer { id: OFFICE.into(), token: Some("ot".into()), ..app.servers[0].clone() });
        app.dj_server = Some(OFFICE.into());
        assert_eq!(open(&mut app).len(), 1);
        app.apply_event(refused_to("ot"));
        assert!(app.connected, "attic refused nobody");
        let genres = app.dj_panel.genres.as_ref().expect("it stands open");
        assert_eq!((genres.loading, genres.failed.as_deref()), (false, Some("session expired — sign in again")));
        app.apply_event(Event::Genres { seq: app.dj_panel.genres_seq, genres: Vec::new() });
        let genres = app.dj_panel.genres.as_ref().expect("it stands open");
        assert_eq!((genres.loading, genres.failed.as_deref()), (false, None));
    }
}

/// The genres of the other kind asked for, or those of the server that the DJ
/// has been moved to, while a list was on its way: the first ask's failure,
/// coming late, took the list away that had landed since, and "Could not load
/// genres" stood in its place. Where it was a list that came late, of a server
/// the DJ had left, that one's genres stood there.
#[test]
fn a_late_answer_changes_no_genre_list_asked_for_since() {
    type Open = fn(&mut App) -> Vec<Effect>;
    let models: Open = |app| app.dj_genres_ask(GenreSource::Model);
    let tags: Open = |app| app.dj_genres_ask(GenreSource::Tag);
    let picker: Open = App::open_genre_picker;
    // What an ask comes to: a list of one, or no answer.
    let answer = |ask: &Effect, name: Option<&str>| {
        let list = name.map(|name| vec![Genre { name: name.into(), track_count: None }]);
        match (ask, list) {
            (Effect::Api(ApiCmd::Genres { seq, .. }), Some(genres)) => Event::Genres { seq: *seq, genres },
            (Effect::Api(ApiCmd::DjGenres { seq, source, .. }), Some(genres)) => {
                Event::DjGenres { seq: *seq, source: *source, genres, sources: None }
            }
            (Effect::Api(ApiCmd::Genres { seq, .. } | ApiCmd::DjGenres { seq, .. }), None) => {
                Event::GenresFailed { seq: *seq, why: "no answer".into() }
            }
            _ => panic!("no ask for the genres: {ask:?}"),
        }
    };
    for (first, since, moved) in [(models, tags, false), (tags, tags, true), (picker, picker, true)] {
        for late in [None, Some("Polka")] {
            let mut app = connected_app();
            app.servers.push(known_server(OFFICE));
            let old = first(&mut app).remove(0);
            if moved {
                app.close_dj_picker();
                app.dj_server = Some(OFFICE.into());
            }
            let new = since(&mut app).remove(0);
            app.apply_event(answer(&old, late));
            assert!(app.dj_panel.genres.as_ref().is_some_and(|list| list.loading), "its own are on their way");
            app.apply_event(answer(&new, Some("Dub")));
            app.apply_event(answer(&old, late));
            let list = app.dj_panel.genres.as_ref().expect("it stands open");
            assert_eq!(list.all, ["Dub"]);
            assert_eq!(list.failed, None);
        }
    }
}

/// The address of the server that is on its way edited in the servers room:
/// the session took the new name at once, so the answer to the Connect that
/// was out was another server's by then, and "reaching…" stood for ever, with
/// no Try again. Whoever renames it is told to connect it anew.
#[test]
fn a_server_renamed_while_it_is_on_its_way_waits_for_nobody() {
    for session in [attic_session as fn() -> Session, nas_session] {
        let mut app = federated_app();
        app.adopt_server(session(), None);
        assert!(app.rename_server(ATTIC, "http://attic.lan:3000"));
        assert!(!app.connecting, "nothing it could be answered with is taken for it");
        assert_eq!(app.reconnect().len(), 1, "and it can be tried again");
        // Nor did it answer where it was: that is not the place to ask.
        let picked = app.session.server_id.clone();
        app.apply_event(did_not_answer(&picked));
        assert!(!app.connecting);
        assert!(app.rename_server("http://attic.lan:3000", ATTIC));
    }
    // Another's name, and one that is up, are no news to a Connect.
    let mut app = federated_app();
    app.adopt_server(office_session(), None);
    assert!(!app.rename_server(ATTIC, "http://attic.lan:3000"));
    assert!(app.connecting);
    // One read over the peer's own tunnel is: that goes by the old name. So
    // is one whose move onto it is out: its answer names the old one.
    assert!(reading_nas_directly().rename_server(ATTIC, "http://attic.lan:3000"));
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    let bridge_up = Event::TunnelUp { id: nas(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() };
    assert_eq!(moves(&app.apply_event(bridge_up)).len(), 1);
    assert!(app.rename_server(ATTIC, "http://attic.lan:3000"));
    // Through the parent it goes on. The worker knows it by the name it was
    // connected as, and moves it as that one's.
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    assert!(!app.rename_server(ATTIC, "http://attic.lan:3000"));
    let renamed = crate::config::peer_identity("http://attic.lan:3000", 3);
    app.direct.insert(renamed.clone(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    let effects = app.apply_event(Event::TunnelUp { id: renamed.clone(), local_url: NAS_BRIDGE.into(), local_token: "lt".into() });
    let moved = effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::Retarget { identity, session, .. }) => Some((identity.clone(), session.clone())),
        _ => None,
    });
    assert_eq!(moved, Some((renamed, nas())));
}

/// A peer browsed through its parent has no guest ticket: a 401 is the
/// parent's session gone, its sign-in is offered, and nothing waits.
#[test]
fn a_401_of_a_peer_through_its_parent_is_still_the_parents() {
    for Wait { what, press, .. } in WAITS {
        let mut app = federated_app();
        assert_eq!(connects(&app.adopt_server(nas_session(), Some("music".into()))), through_attic());
        app.apply_event(Event::Connected {
            server: ATTIC.into(),
            id: nas(),
            username: None,
            token: Some("at".into()),
            ping: Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() }),
        });
        app.apply_event(listed(&app, listing("music", &["Air"], &[])));
        press(&mut app);
        let event = refused(&app);
        assert_eq!(form_after(&mut app, event).as_deref(), Some(ATTIC), "{what}");
        assert!(!app.connected, "{what}");
        assert!(!app.files.loading && !app.library.loading && !app.search.loading, "{what}");
        assert_ne!(app.search_phase(), SearchPhase::Out, "{what}");
    }
}

#[test]
fn a_401_on_a_direct_row_renews_the_ticket_and_plays_the_row_again_or_through_the_proxy() {
    let _en = english();
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.tunnels.insert(nas(), tunnel_up("http://127.0.0.1:5000"));
    app.queue.push(nas_row("music/y.mp3"));
    app.play_index(0);

    let effects = app.playback_failed("request failed: 401 Unauthorized".into());
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.tunnel_wait, Some(TunnelWait { index: 0, id: nas() }));
    assert!(app.message.as_ref().is_some_and(|m| m.text == "Renewing access to Nas…"), "{:?}", app.message);
    let now = crate::clock::Instant::now();
    assert_eq!(direct_asks(&app.tick_at(now)), vec![(3, true)]);

    // Renewed: the row plays again with the new token.
    let effects = app.apply_event(granted("T2"));
    assert_eq!(played_url(&effects), "http://127.0.0.1:5000/media/music/y.mp3?token=guest-T2&__lt=lt");
    assert!(app.tunnel_wait.is_none());

    // Or declined: the peer's tunnel goes and the row plays through the
    // parent.
    let mut app = federated_app();
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.tunnels.insert(nas(), tunnel_up("http://127.0.0.1:5000"));
    app.queue.push(nas_row("music/y.mp3"));
    app.play_index(0);
    app.playback_failed("request failed: 401 Unauthorized".into());
    let effects = app.apply_event(Event::DirectAccess {
        parent: ATTIC.into(),
        id: 3,
        answer: crate::api::types::DirectAnswer::Denied("federation is off there".into()),
    });
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelClose { id: nas() })));
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/y.mp3?token=at");
}

#[test]
fn a_running_peer_tunnel_that_gives_up_on_its_token_has_it_re_minted() {
    let mut app = federated_app();
    app.queue.push(nas_row("music/y.mp3"));
    app.direct.insert(nas(), DirectState { ticket: Some(guest("T1", 60, 86_340)), ..Default::default() });
    app.tunnels.insert(nas(), tunnel_up("http://127.0.0.1:5000"));
    let now = crate::clock::Instant::now();
    assert!(direct_asks(&app.tick_at(now)).is_empty(), "fresh and up: nothing to ask");

    app.apply_event(Event::TunnelStatus { id: nas(), status: crate::quickconnect::TunnelStatus::Rejected });
    assert_eq!(app.direct.get(&nas()).and_then(|s| s.refused.clone()), Some("mstrfedg1:T1".into()));
    assert_eq!(direct_asks(&app.tick_at(now + secs(1))), vec![(3, true)]);
    // The tunnel is still there: the new ticket swaps in, and the crate
    // re-dials with it at once.
    let effects = app.apply_event(granted("T2"));
    assert!(effects.contains(&Effect::Api(ApiCmd::TunnelCredential { id: nas(), credential: "mstrfedg1:T2".into() })), "{effects:?}");

    // Refused too, before the tunnel was connected with it: the next is asked
    // for after the gap, or attic would mint them as fast as Nas says no.
    app.apply_event(Event::TunnelStatus { id: nas(), status: crate::quickconnect::TunnelStatus::Rejected });
    assert_eq!(app.direct.get(&nas()).and_then(|s| s.refused.clone()), Some("mstrfedg1:T2".into()));
    assert!(direct_asks(&app.tick_at(now + secs(30))).is_empty());
    assert_eq!(direct_asks(&app.tick_at(now + secs(62))), vec![(3, true)]);
    // One it was connected with is another matter.
    app.apply_event(granted("T3"));
    app.apply_event(Event::TunnelStatus { id: nas(), status: crate::quickconnect::TunnelStatus::Connected });
    app.apply_event(Event::TunnelStatus { id: nas(), status: crate::quickconnect::TunnelStatus::Rejected });
    assert_eq!(direct_asks(&app.tick_at(now + secs(63))), vec![(3, true)]);
    // And the one after that is a new one again.
    app.apply_event(granted("T4"));
    app.apply_event(Event::TunnelStatus { id: nas(), status: crate::quickconnect::TunnelStatus::Rejected });
    assert!(direct_asks(&app.tick_at(now + secs(64))).is_empty(), "never connected with it");

    // A Quick Connect tunnel saying the same is a re-pair, not a retry.
    let mut qc = connected_app();
    qc.servers.push(faraway());
    qc.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    qc.apply_event(Event::TunnelStatus { id: FARAWAY.into(), status: crate::quickconnect::TunnelStatus::Rejected });
    assert!(qc.direct.is_empty());
}

#[test]
fn a_tunnel_parent_is_kept_for_the_access_call_and_let_go_once_the_peer_is_direct() {
    // The peer's parent is a Quick Connect server: its tunnel carries the
    // proxy path until the peer is direct, and the access call whenever
    // the ticket is due.
    let mut app = connected_app();
    let parent = "mstream+iroh://faraway";
    let pid = crate::config::peer_identity(parent, 7);
    app.servers.push(faraway());
    app.servers.push(KnownServer { id: pid.clone(), name: "Shed".into(), token: None, username: None, self_signed: false, peer: Some((parent.into(), 7)), pairing: None, dj: Default::default() });
    app.direct_offered.insert(parent.into());
    app.queue.push(Queued { dj: None, origin: Origin { server: parent.into(), peer: Some(7) }, track: track("music/s.mp3") });

    // No ticket yet: the parent is wanted (the proxy, and the access call).
    assert!(app.tunnel_targets().contains(parent));
    assert!(!app.tunnel_targets().contains(&pid));

    // A fresh ticket and the peer's own tunnel up: the parent is let go.
    app.direct.insert(pid.clone(), DirectState { ticket: Some(guest("S1", 60, 86_340)), ..Default::default() });
    app.tunnels.insert(pid.clone(), tunnel_up("http://127.0.0.1:6000"));
    assert!(app.tunnel_targets().contains(&pid));
    assert!(!app.tunnel_targets().contains(parent), "the bytes no longer cross the parent");

    // The ticket going stale wants the parent back for the re-mint.
    app.direct.insert(pid.clone(), DirectState { ticket: Some(guest("S1", 3 * 3600, 3600)), ..Default::default() });
    assert!(app.tunnel_targets().contains(parent));
}

#[test]
fn the_targets_ask_each_origin_once_in_the_order_the_queue_names_them() {
    // Performance audit #108: a queue comes in long runs from one origin,
    // and the targets walk each origin once — same sets, same first-seen
    // order (reconcile_direct asks in it), however many rows repeat them.
    let mut app = connected_app();
    let parent = "mstream+iroh://faraway";
    app.servers.push(faraway());
    app.direct_offered.insert(parent.into());
    let peer = |id: i64, path: &str| Queued { dj: None, origin: Origin { server: parent.into(), peer: Some(id) }, track: track(path) };
    let mut rows = Vec::new();
    for run in 0..6 {
        for i in 0..500 {
            let path = format!("music/{run}/{i}.mp3");
            rows.push(match run % 3 {
                0 => peer(9, &path),
                1 => at(FARAWAY, &path),
                _ => peer(7, &path),
            });
        }
    }
    rows.push(item("music/here.mp3"));
    app.queue.replace(rows);
    let peers: Vec<(String, i64)> = app.peer_targets().into_iter().map(|(_, parent, id)| (parent, id)).collect();
    assert_eq!(peers, [(parent.to_string(), 9), (parent.to_string(), 7)], "each peer once, first seen first");
    assert_eq!(app.queue_origins().len(), 4);
    let wanted = app.tunnel_targets();
    assert!(wanted.contains(parent) && wanted.contains(FARAWAY));
    assert_eq!(wanted.len(), 1, "the tunnel server is the peers' parent: one tunnel, {wanted:?}");

    // One access ask per peer, however many rows are its, in that order.
    app.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    let asks = direct_asks(&app.tick_at(crate::clock::Instant::now()));
    assert_eq!(asks, [(9, false), (7, false)]);
}

#[test]
fn every_change_to_the_queues_rows_moves_its_revision() {
    // Performance audit #108: the saver watches the revision instead of
    // hashing every row, so every writer of the rows must move it — and a
    // step that changes nothing need not.
    let mut app = connected_app();
    let mut last = app.queue.rev();
    let mut moved = |app: &App, what: &str| {
        assert_ne!(app.queue.rev(), last, "{what} moves the revision");
        last = app.queue.rev();
    };
    app.replace_queue(vec![track("a.mp3"), track("b.mp3"), track("c.mp3")]);
    moved(&app, "replace");
    app.push_queue(track("d.mp3"));
    moved(&app, "push");
    app.queue.insert_next(item("e.mp3"));
    moved(&app, "insert next");
    app.queue.move_row(0, 2);
    moved(&app, "a move");
    app.queue.remove(1);
    moved(&app, "a removal");
    app.servers.push(KnownServer { id: "http://b".into(), name: "b".into(), token: None, username: None, self_signed: false, peer: None, pairing: None, dj: Default::default() });
    app.queue.push(at("http://b", "b/x.mp3"));
    moved(&app, "push");
    app.drop_server_items("http://b");
    moved(&app, "a server's rows swept");
    app.rename_server("http://host:3000", "http://host:3001");
    moved(&app, "a rename");
    let origin = app.queue.items[0].origin.clone();
    let path = app.queue.items[0].filepath.clone();
    app.rate_track(&origin, &path, Some(6));
    moved(&app, "a rating written into the row");
    let mut block = track(&path);
    block.metadata.title = Some("Learned".into());
    app.consume_track_info(path.clone(), Some(block));
    moved(&app, "a tag the row lacked, filled in from the details block");

    // The review of #106: a block that only confirms what the row already
    // says — a sheet opened on a tagged track — is no change to the rows,
    // and neither is the rating the row already wears.
    let still = app.queue.rev();
    let mut block = track(&path);
    block.metadata.title = Some("Other".into());
    block.metadata.rating = Some(6);
    app.consume_track_info(path.clone(), Some(block));
    app.rate_track(&origin, &path, Some(6));
    assert_eq!(app.queue.items[0].track.metadata.title.as_deref(), Some("Learned"), "a fill, not an overwrite");
    assert_eq!(app.queue.rev(), still, "a details block with nothing new moves nothing");
    app.queue.clear();
    moved(&app, "a clear");

    let still = app.queue.rev();
    app.queue.move_row(0, 0);
    app.queue.remove(5);
    app.rate_track(&origin, "not/queued.mp3", Some(2));
    assert_eq!(app.queue.rev(), still, "nothing changed, nothing moved");
}

// ── Tunnels follow the queue (contract clause 38) ───────────────────────

fn tunnel_up(local_url: &str) -> TunnelState {
    TunnelState::Up {
        local_url: local_url.into(),
        local_token: "lt".into(),
        status: crate::quickconnect::TunnelStatus::Connected,
        path: None,
    }
}

/// A saved Quick Connect server with a pairing code in the book.
fn faraway() -> KnownServer {
    KnownServer {
        id: "mstream+iroh://faraway".into(),
        name: "quick connect · faraway".into(),
        token: Some("t".into()),
        username: None,
        self_signed: false,
        peer: None,
        pairing: Some("mstr1:far".into()),
        dj: Default::default(),
    }
}

const FARAWAY: &str = "mstream+iroh://faraway";

fn secs(n: u64) -> std::time::Duration {
    std::time::Duration::from_secs(n)
}

#[test]
fn a_queued_row_on_a_tunnel_server_has_its_tunnel_dialled() {
    // Whichever server is browsed: the session is on a standard server.
    let mut app = connected_app();
    app.servers.push(faraway());
    let now = crate::clock::Instant::now();
    assert!(app.tick_at(now).is_empty(), "nothing queued, nothing to dial");

    app.queue.push(at(FARAWAY, "music/far.mp3"));
    let effects = app.tick_at(now);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::TunnelOpen { id: FARAWAY.into(), credential: "mstr1:far".into() })]
    );
    assert_eq!(app.tunnels.get(FARAWAY), Some(&TunnelState::Dialling));
    assert!(app.tick_at(now + secs(1)).is_empty(), "one dial in flight, not one per tick");
}

#[test]
fn a_tunnel_nothing_references_is_released_after_the_grace() {
    let mut app = connected_app();
    app.servers.push(faraway());
    app.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    let now = crate::clock::Instant::now();
    assert!(app.tick_at(now).is_empty(), "wanted and up: nothing to do");

    app.queue.items.clear();
    assert!(app.tick_at(now).is_empty(), "the grace starts");
    assert!(app.tick_at(now + secs(9)).is_empty(), "and holds");
    let effects = app.tick_at(now + secs(10));
    assert_eq!(effects, vec![Effect::Api(ApiCmd::TunnelClose { id: FARAWAY.into() })]);
    assert!(!app.tunnels.contains_key(FARAWAY));
    assert!(app.tick_at(now + secs(20)).is_empty(), "closed once");
}

#[test]
fn a_row_arriving_inside_the_grace_keeps_the_tunnel() {
    // A restore, a clear-then-refill and the launch's empty queue all pass
    // through "nothing queued" for a moment.
    let mut app = connected_app();
    app.servers.push(faraway());
    app.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    let now = crate::clock::Instant::now();
    assert!(app.tick_at(now).is_empty(), "the grace starts");
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    assert!(app.tick_at(now + secs(5)).is_empty(), "wanted again: the release is cancelled");
    assert!(app.tick_at(now + secs(30)).is_empty(), "and stays cancelled");
    assert!(matches!(app.tunnels.get(FARAWAY), Some(TunnelState::Up { .. })));
}

#[test]
fn the_ladder_spaces_the_dials_and_a_refused_code_is_never_redialled_on_its_own() {
    assert_eq!(tunnel_retry_delay(1), secs(5));
    assert_eq!(tunnel_retry_delay(2), secs(10));
    assert_eq!(tunnel_retry_delay(3), secs(20));
    assert_eq!(tunnel_retry_delay(4), secs(40));
    assert_eq!(tunnel_retry_delay(5), secs(60));
    assert_eq!(tunnel_retry_delay(10), secs(60));
    assert_eq!(tunnel_retry_delay(11), secs(300));

    let mut app = connected_app();
    app.servers.push(faraway());
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    let now = crate::clock::Instant::now();
    assert!(matches!(app.tick_at(now).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));

    app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: false, why: "no answer".into() });
    let failed = app.tunnel_retry.get(FARAWAY).expect("on the ladder").failed_at;
    assert!(app.tick_at(failed + secs(4)).is_empty(), "the first rung is five seconds");
    assert!(matches!(app.tick_at(failed + secs(5)).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));

    app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: false, why: "no answer".into() });
    let failed = app.tunnel_retry.get(FARAWAY).expect("still on the ladder").failed_at;
    assert_eq!(app.tunnel_retry.get(FARAWAY).unwrap().failures, 2);
    assert!(app.tick_at(failed + secs(9)).is_empty(), "the second rung is ten");
    assert!(matches!(app.tick_at(failed + secs(10)).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));

    // Up: the ladder is forgotten.
    app.apply_event(Event::TunnelUp {
        id: FARAWAY.into(),
        local_url: "http://127.0.0.1:4242".into(),
        local_token: "lt".into(),
    });
    assert!(!app.tunnel_retry.contains_key(FARAWAY));

    // Refused: a rotated code is a re-pair, not a retry.
    app.tunnels.remove(FARAWAY);
    assert!(matches!(app.tick_at(failed + secs(60)).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));
    app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: true, why: "rejected".into() });
    let failed = app.tunnel_retry.get(FARAWAY).unwrap().failed_at;
    assert!(app.tick_at(failed + secs(3600)).is_empty(), "never on its own");
    assert!(matches!(app.tunnels.get(FARAWAY), Some(TunnelState::Down { rejected: true, .. })));
}

#[test]
fn a_row_on_a_tunnel_not_yet_up_is_held_and_starts_when_it_comes_up() {
    let _en = english();
    // Contract clause 37's tunnel step: brought up and re-seeded without
    // skipping.
    let mut app = connected_app();
    app.servers.push(faraway());
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    app.push_queue(track("music/near.mp3"));

    // Not even asked for yet — but dialable, so it is waited for.
    let effects = app.play_index(0);
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.tunnel_wait, Some(TunnelWait { index: 0, id: FARAWAY.into() }));
    assert_eq!(app.queue.current, Some(0));
    assert!(app.now_playing.as_ref().is_some_and(|t| t.filepath == "music/far.mp3"));
    assert!(
        app.message.as_ref().is_some_and(|m| m.text == "Connecting to quick connect · faraway…"),
        "{:?}",
        app.message
    );

    // The reconcile dials it on the next tick.
    let now = crate::clock::Instant::now();
    assert!(matches!(app.tick_at(now).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));

    // Up: the held row plays from the loopback, with both tokens.
    let effects = app.apply_event(Event::TunnelUp {
        id: FARAWAY.into(),
        local_url: "http://127.0.0.1:4242".into(),
        local_token: "lt".into(),
    });
    assert_eq!(played_url(&effects), "http://127.0.0.1:4242/media/music/far.mp3?token=t&__lt=lt");
    assert!(app.tunnel_wait.is_none());
}

/// The tunnel of the server picked did not come up at its first dial, and did
/// at a later one. Until the user tried again its session had no address: the
/// row held for the tunnel was skipped as that came up, with every other of
/// the server's behind it, and what was asked for one of them was refused as
/// if the server were offline.
#[test]
fn the_picked_servers_songs_play_when_its_tunnel_comes_up_at_a_later_dial() {
    let bridge = "http://127.0.0.1:4242";
    let mut app = App::new(Some(FARAWAY.into()), Some("t".into()), None).with_tunnel(Some("mstr1:far".into()));
    app.servers.push(faraway());
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    assert!(matches!(app.start().as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));
    assert_eq!(app.play_index(0), vec![Effect::Audio(AudioCmd::Stop)]);
    app.arm_dj(FARAWAY.into());
    assert!(app.tunnel_wait.is_some() && app.lane.owed, "its song and a turn of Auto DJ's wait for it");
    app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: false, why: "no answer".into() });
    let failed = app.tunnel_retry.get(FARAWAY).expect("on the ladder").failed_at;
    assert!(matches!(app.tick_at(failed + secs(5)).as_slice(), [Effect::Api(ApiCmd::TunnelOpen { .. })]));

    // Another server's tunnel comes up first: that is no way to this one.
    let barn = "mstream+iroh://barn".to_string();
    app.apply_event(Event::TunnelUp { id: barn, local_url: "http://127.0.0.1:4343".into(), local_token: "bt".into() });
    assert!(app.session.server.is_empty() && app.tunnel_wait.is_some(), "at {:?}", app.session.server);

    let effects =
        app.apply_event(Event::TunnelUp { id: FARAWAY.into(), local_url: bridge.into(), local_token: "lt".into() });
    assert_eq!(played_url(&effects), format!("{bridge}/media/music/far.mp3?token=t&__lt=lt"));
    let there = |reach: Option<&Reach>| reach.map(|r| (r.base.clone(), r.token.clone(), r.local_token.clone()));
    let over_it = Some((bridge.to_string(), Some("t".to_string()), Some("lt".to_string())));
    assert_eq!(there(dj_request(&effects).expect("the turn owed").reach.as_ref()), over_it);
    // The browser stays offline: that waits for the user.
    assert!(connects(&effects).is_empty() && !app.connected && !app.connecting, "{effects:?}");

    let song = at(FARAWAY, "music/far.mp3").origin;
    let rated = app.rate_track(&song, "music/far.mp3", Some(8));
    let [Effect::Api(rating)] = rated.as_slice() else { panic!("one write: {rated:?}") };
    assert_eq!(there(rating.reach()), over_it);
}

#[test]
fn a_held_row_keeps_its_restored_spot_for_when_the_tunnel_comes_up() {
    let mut app = connected_app();
    app.servers.push(faraway());
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    app.resume_spot = Some((0, 42.5));

    let effects = app.play_row_resuming(0);
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.resume_spot, Some((0, 42.5)), "the spot is spent by a play, not by a wait");

    let effects = app.apply_event(Event::TunnelUp {
        id: FARAWAY.into(),
        local_url: "http://127.0.0.1:4242".into(),
        local_token: "lt".into(),
    });
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Seek(42.5))), "{effects:?}");
    assert_eq!(app.resume_spot, None);
}

#[test]
fn a_refused_tunnel_skips_the_held_row_with_a_word_and_an_unanswered_one_keeps_waiting() {
    let _en = english();
    let mut app = connected_app();
    app.servers.push(faraway());
    app.queue.push(at(FARAWAY, "music/far.mp3"));
    app.push_queue(track("music/near.mp3"));
    app.play_index(0);
    assert!(app.tunnel_wait.is_some());

    // No answer: the ladder will dial again; the row waits, nothing plays.
    let effects =
        app.apply_event(Event::TunnelFailed { id: FARAWAY.into(), rejected: false, why: "no answer".into() });
    assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "{effects:?}");
    assert!(app.tunnel_wait.is_some());
    assert_eq!(app.queue.current, Some(0));

    // Refused: nothing will bring it up, so the row walks on.
    let effects = app.apply_event(Event::TunnelFailed {
        id: FARAWAY.into(),
        rejected: true,
        why: "tunnel handshake rejected — wrong or rotated connect secret".into(),
    });
    assert_eq!(played_url(&effects), "http://host:3000/media/music/near.mp3?token=tok");
    assert!(app.tunnel_wait.is_none());
    assert!(
        app.message.as_ref().is_some_and(|m| m.text.contains("won’t play") && m.text.contains("rejected")),
        "{:?}",
        app.message
    );
}

#[test]
fn a_switch_away_keeps_the_tunnel_the_queue_still_needs() {
    // Contract clause 11 with clause 38: the session leaves its tunnel
    // server; the queue's rows keep the tunnel until they leave too.
    let mut app = App::new(Some(FARAWAY.into()), Some("t".into()), None).with_tunnel(Some("mstr1:far".into()));
    app.connected = true;
    app.session.server = "http://127.0.0.1:4242".into();
    app.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    app.servers.push(faraway());
    app.push_queue(track("music/far.mp3"));
    assert_eq!(app.queue.items[0].origin.server, FARAWAY);

    app.adopt_server(
        Session { server: "http://office:3000".into(), server_id: "http://office:3000".into(), ..Default::default() },
        None,
    );
    let now = crate::clock::Instant::now();
    assert!(app.tick_at(now).is_empty());
    assert!(app.tick_at(now + secs(60)).is_empty(), "wanted by the queue: never released");
    assert!(matches!(app.tunnels.get(FARAWAY), Some(TunnelState::Up { .. })));

    // …and released once the last row leaves.
    app.queue.items.clear();
    assert!(app.tick_at(now + secs(60)).is_empty());
    assert_eq!(app.tick_at(now + secs(70)), vec![Effect::Api(ApiCmd::TunnelClose { id: FARAWAY.into() })]);
}

#[test]
fn a_playing_row_from_another_server_asks_that_server_for_its_cover_and_shape() {
    // Contract clause 30: the art URL is built from the row's own server.
    let mut app = connected_app();
    app.servers.push(faraway());
    app.tunnels.insert(FARAWAY.into(), tunnel_up("http://127.0.0.1:4242"));
    let mut far = at(FARAWAY, "music/far.mp3");
    far.track.metadata.album_art = Some("far.jpg".into());
    app.queue.push(far);
    let mut near = track("music/near.mp3");
    near.metadata.album_art = Some("near.jpg".into());
    app.push_queue(near);

    let effects = app.play_index(0);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Api(ApiCmd::AlbumArt { file, reach: Some(Reach { base, local_token, .. }), .. })
                if file == "far.jpg" && base == "http://127.0.0.1:4242" && local_token.as_deref() == Some("lt")
        )),
        "the cover comes from the row's server: {effects:?}"
    );
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Api(ApiCmd::Waveform { filepath, reach: Some(_), .. }) if filepath == "music/far.mp3"
        )),
        "and so does the shape: {effects:?}"
    );

    // The session's own row asks the session.
    let effects = app.play_index(1);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Api(ApiCmd::AlbumArt { file, reach: None, .. }) if file == "near.jpg"
        )),
        "{effects:?}"
    );
}

#[test]
fn a_remembered_tunnel_with_no_code_says_so_instead_of_hanging() {
    let _en = english();
    // Credentials deleted, or a config.toml copied to a new machine
    // without the file holding its secrets.
    let mut app = App::new(Some("mstream+iroh://endpointabc".into()), None, None);
    assert!(app.start().is_empty(), "nothing to dial, so nothing is attempted");
    assert!(!app.connecting, "and it doesn't sit on a connecting screen forever");
    assert!(app.session.server_id.is_empty(), "the unreachable server is let go");
    let message = &app.message.as_ref().unwrap().text;
    assert!(message.contains("pairing code"), "got: {message}");
}

#[test]
fn a_tunnel_is_shown_by_name_rather_than_by_port() {
    let mut app = App::new(None, None, None);
    app.session.server = "http://127.0.0.1:51234".into();
    app.session.server_id = "mstream+iroh://endpointabcdef123456".into();
    let shown = app.server_display();
    assert!(shown.starts_with("quick connect"), "got: {shown}");
    assert!(!shown.contains("127.0.0.1"), "the port is an implementation detail");

    // A direct server is shown as itself.
    let mut app = App::new(None, None, None);
    app.session.server = "https://demo.mstream.io".into();
    app.session.server_id = "https://demo.mstream.io".into();
    assert_eq!(app.server_display(), "https://demo.mstream.io");
}

#[test]
fn an_open_tunnel_that_wants_a_sign_in_says_so() {
    let _en = english();
    // The secret gates the pipe, not the API — so the tunnel coming up
    // means "now sign in", not "you're in".
    let (mut app, id, _) = dialling();
    app.apply_event(Event::TunnelUp {
        id: id.clone(),
        local_url: "http://127.0.0.1:51234".into(),
        local_token: "lt".into(),
    });
    app.apply_event(Event::NeedsLogin { server: "http://127.0.0.1:51234".into(), id: id.clone(), token: None });
    assert!(!app.connecting);
    assert_eq!(app.session.server_id, id, "already filed under its identity");
    assert!(app.message.as_ref().is_some_and(|m| m.text.contains("tunnel open")), "{:?}", app.message);
}

#[test]
fn an_expired_session_drops_its_token_and_stays_on_its_server() {
    let mut app = connected_app();
    app.apply_event(refused(&app));
    assert!(!app.connected);
    assert_eq!(app.session.server, "http://host:3000", "stays on the server in use");
    assert!(app.session.token.is_none());
}

#[test]
fn a_self_signed_session_carries_its_trust_into_every_connect() {
    // The flag rides the entry → the session → the command, so the worker
    // builds the one lenient client for the one server that opted in.
    let mut app = App::new(Some("https://attic.local:3000".into()), None, None);
    app.session.self_signed = true;
    let effects = app.start();
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Api(ApiCmd::Connect { self_signed: true, .. }))),
        "begin() carries the flag: {effects:?}"
    );

    // And a switch seats it fresh for the next server.
    let effects = app.adopt_server(
        Session {
            server: "http://office.local:3000".into(),
            server_id: "http://office.local:3000".into(),
            ..Default::default()
        },
        Some("music/Ambient".into()),
    );
    assert!(!app.session.self_signed, "trust never leaks across servers");
    assert_eq!(app.path, "music/Ambient", "the entry's last path comes along");
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Api(ApiCmd::Connect { self_signed: false, .. })))
    );
}

/// A queue row from a named server, for the cross-server tests.
fn at(server: &str, path: &str) -> Queued {
    Queued { dj: None, origin: Origin { server: server.to_string(), peer: None }, track: track(path) }
}

#[test]
fn a_queued_track_remembers_the_server_it_came_from() {
    // Contract clause 30: every queued track carries its origin.
    let mut app = connected_app();
    app.push_queue(track("music/a.mp3"));
    assert_eq!(app.queue.items[0].origin, Origin { server: "http://host:3000".into(), peer: None });

    // A tunnel session stamps its identity, never the loopback port the
    // bridge happens to be on this run.
    let mut app = App::new(Some("http://127.0.0.1:5123".into()), None, None);
    app.session.server_id = "mstream+iroh://endpoint".into();
    app.push_queue(track("music/a.mp3"));
    assert_eq!(app.queue.items[0].origin.server, "mstream+iroh://endpoint");
}

#[test]
fn adopting_a_server_keeps_the_music_and_the_queue() {
    // Contract clause 11: a switch changes the browsed server and nothing
    // else. Clause 30: each row then plays from its own server.
    let mut app = App::new(Some("http://attic.local:3000".into()), Some("attic-token".into()), None);
    app.connected = true;
    app.servers = vec![
        KnownServer {
            id: "http://attic.local:3000".into(),
            name: "http://attic.local:3000".into(),
            token: Some("attic-token".into()),
            username: None,
            self_signed: false, peer: None, pairing: None, dj: Default::default() },
        KnownServer {
            id: "http://office.local:3000".into(),
            name: "http://office.local:3000".into(),
            token: Some("office-token".into()),
            username: None,
            self_signed: true, peer: None, pairing: None, dj: Default::default() },
    ];
    app.push_queue(track("music/a.mp3"));
    app.push_queue(track("music/b.mp3"));
    app.queue.current = Some(0);
    app.now_playing = Some(track("music/a.mp3"));

    let effects = app.adopt_server(
        Session {
            server: "http://office.local:3000".into(),
            server_id: "http://office.local:3000".into(),
            token: Some("office-token".into()),
            self_signed: true,
            ..Default::default()
        },
        None,
    );
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Connect { .. }))));
    assert!(app.now_playing.is_some(), "what is streaming already has its URL");
    assert_eq!(app.queue.items.len(), 2, "the queue comes along");
    assert_eq!(app.queue.current, Some(0));
    assert!(!app.connected, "connected again only when the new server answers");

    // Office answers. The attic row still plays from the attic, with the
    // attic's own token, and nothing about its certificate is special.
    app.apply_event(Event::Connected {
        server: "http://office.local:3000".into(),
        id: "http://office.local:3000".into(),
        username: None,
        token: Some("office-token".into()),
        ping: Box::default(),
    });
    let effects = app.play_index(1);
    assert_eq!(played_url(&effects), "http://attic.local:3000/media/music/b.mp3?token=attic-token");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Trust(_))));

    // A row queued on office plays from office, whose certificate the
    // entry trusts by choice — the stream client is told so.
    app.push_queue(track("music/c.mp3"));
    let effects = app.play_index(2);
    assert_eq!(played_url(&effects), "http://office.local:3000/media/music/c.mp3?token=office-token");
    assert!(effects.iter().any(|e| matches!(e, Effect::Trust(s) if s == "http://office.local:3000")));
}

#[test]
fn a_row_on_a_closed_tunnel_walks_on_like_a_refused_one() {
    let _en = english();
    // Contract clauses 30 and 37: a tunnel row is reachable only while its
    // bridge is open; until then it is skipped with a word, not a stall.
    let mut app = connected_app();
    app.servers.push(KnownServer {
        id: "mstream+iroh://faraway".into(),
        name: "mstream+iroh://faraway".into(),
        token: Some("t".into()),
        username: None,
        self_signed: false, peer: None, pairing: None, dj: Default::default() });
    app.queue.push(at("mstream+iroh://faraway", "music/far.mp3"));
    app.push_queue(track("music/near.mp3"));

    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://host:3000/media/music/near.mp3?token=tok");
    assert!(
        app.message.as_ref().is_some_and(|m| m.text.contains("tunnel is closed")),
        "said why: {:?}",
        app.message
    );

    // While its tunnel is being dialled the row is held, not skipped
    // (contract clause 37): nothing plays, the row is current, and the
    // line says what it waits on. (The skip budget is what a played track
    // resets; nothing has played here, so it is reset by hand.)
    app.failures = 0;
    app.tunnels.insert("mstream+iroh://faraway".into(), TunnelState::Dialling);
    let effects = app.play_index(0);
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.tunnel_wait, Some(TunnelWait { index: 0, id: "mstream+iroh://faraway".into() }));
    assert_eq!(app.queue.current, Some(0));
    assert!(
        app.message.as_ref().is_some_and(|m| m.text.contains("Connecting to quick connect · faraway")),
        "said what it waits on: {:?}",
        app.message
    );

    // Once its tunnel is up the same row plays through the loopback, with
    // the token the entry saved and the bridge's own loopback token.
    app.failures = 0;
    app.tunnels.insert(
        "mstream+iroh://faraway".into(),
        TunnelState::Up {
            local_url: "http://127.0.0.1:4242".into(),
            local_token: "lt".into(),
            status: crate::quickconnect::TunnelStatus::Connected,
            path: None,
        },
    );
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://127.0.0.1:4242/media/music/far.mp3?token=t&__lt=lt");
}

#[test]
fn a_restored_queue_opens_paused_at_its_spot_and_drops_rows_whose_server_is_gone() {
    // Contract clause 40: rows from a server no longer known are dropped,
    // the playing row keeps its place, the position comes back, and
    // nothing plays until asked — then that row, from that second.
    let mut app = connected_app();
    app.servers = vec![KnownServer { id: "http://b".into(), name: "http://b".into(), token: Some("bt".into()), username: None, self_signed: false , peer: None, pairing: None, dj: Default::default() }];
    let mut long = at("http://b", "music/2.mp3");
    long.track.metadata.duration = Some(300.0);
    let snapshot = QueueSnapshot {
        version: QUEUE_SNAPSHOT_VERSION,
        stamp: None,
        index: Some(2),
        position: 42.5,
        shuffle: true,
        repeat: "all".into(),
        items: vec![
            at("http://host:3000", "music/1.mp3"),
            at("http://gone", "music/lost.mp3"),
            long,
            at("http://gone", "music/lost2.mp3"),
        ],
        retired: Vec::new(),
    };
    assert!(app.restore_queue(snapshot));
    assert_eq!(app.queue.items.len(), 2, "the two rows whose servers are known");
    assert_eq!(app.queue.current, Some(1), "the playing row, renumbered");
    assert_eq!(app.resume_spot, Some((1, 42.5)));
    assert!(app.queue.shuffle && app.queue.repeat == Repeat::All);
    assert!(app.now_playing.is_some(), "shown, not played");
    assert!(app.status.is_idle());

    // The first play is that row, from the spot; the seek rides behind it.
    let effects = app.handle_action(Action::PlayPause);
    assert_eq!(played_url(&effects), "http://b/media/music/2.mp3?token=bt");
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Seek(p)) if (*p - 42.5).abs() < 1e-9)));
    assert!(app.resume_spot.is_none(), "spent");

    // A position at the end restarts the track; a file from another
    // shape is ignored; a snapshot with nothing known restores nothing.
    assert_eq!(clamp_resume_position(299.2, Some(300.0)), 0.0);
    assert_eq!(clamp_resume_position(12.0, Some(300.0)), 12.0);
    assert_eq!(clamp_resume_position(12.0, None), 12.0);
    assert_eq!(clamp_resume_position(-3.0, None), 0.0);
    let mut fresh = connected_app();
    assert!(!fresh.restore_queue(QueueSnapshot {
        version: QUEUE_SNAPSHOT_VERSION + 1,
        stamp: None,
        index: None,
        position: 0.0,
        shuffle: false,
        repeat: "off".into(),
        items: vec![at("http://host:3000", "music/1.mp3")],
        retired: Vec::new(),
    }));
    assert!(!fresh.restore_queue(QueueSnapshot {
        version: QUEUE_SNAPSHOT_VERSION,
        stamp: None,
        index: Some(0),
        position: 0.0,
        shuffle: false,
        repeat: "off".into(),
        items: vec![at("http://gone", "music/1.mp3")],
        retired: Vec::new(),
    }));
    assert!(fresh.queue.items.is_empty());
}

#[test]
fn a_snapshot_round_trips_and_keeps_a_held_spot_until_something_plays() {
    // Contract clause 39: what is written is what comes back; a checkpoint
    // taken while a restored spot is still held writes that spot, not
    // track 1 / 0:00.
    let mut app = connected_app();
    app.push_queue(track("music/a.mp3"));
    app.push_queue(track("music/b.mp3"));
    let effects = app.play_index(1);
    app.status = PlayerStatus { playing: true, position: 17.0, source: played_url(&effects), ..Default::default() };
    let snapshot = app.queue_snapshot().expect("a queue to save");
    assert_eq!((snapshot.index, snapshot.position), (Some(1), 17.0));
    let text = serde_json::to_string(&snapshot).unwrap();
    let back: QueueSnapshot = serde_json::from_str(&text).unwrap();
    assert_eq!(back, snapshot);

    let mut again = connected_app();
    assert!(again.restore_queue(back));
    assert_eq!(again.resume_spot, Some((1, 17.0)));
    let held = again.queue_snapshot().unwrap();
    assert_eq!((held.index, held.position), (Some(1), 17.0), "the held spot, not 0:00");

    // An empty queue has nothing to write.
    assert!(App::new(None, None, None).queue_snapshot().is_none());
}

#[test]
fn the_borrowed_snapshot_writes_exactly_what_the_owned_one_does() {
    // Performance audit #106: the saver serializes the rows where they
    // stand instead of cloning them first — and must not change a byte.
    let mut app = connected_app();
    let mut tagged = track("music/b.flac");
    tagged.metadata.title = Some("Bé".into());
    tagged.metadata.genres = vec!["Ambient".into()];
    tagged.metadata.duration = Some(61.5);
    app.push_queue(track("music/a.mp3"));
    app.push_queue(tagged);
    app.queue.items[1].dj = Some(DjMark { sonic: true });
    let effects = app.play_index(1);
    app.status = PlayerStatus { playing: true, position: 17.25, source: played_url(&effects), ..Default::default() };
    let owned = serde_json::to_string(&app.queue_snapshot().unwrap()).unwrap();
    let borrowed = serde_json::to_string(&app.queue_snapshot_ref(None).unwrap()).unwrap();
    assert_eq!(borrowed, owned);
    // The shape of old: nothing new in a file with no stamp and nothing
    // let go, so an older player reads it as it always did.
    assert!(owned.starts_with(r#"{"version":1,"index":1,"position":17.25,"shuffle":false,"repeat":"off","items":[{"#), "{owned}");
    assert!(!owned.contains("stamp") && !owned.contains("retired"), "{owned}");

    // Stamped and with rows let go, the two still agree, and read back whole.
    app.queue.retired = vec!["music/old.mp3".into()];
    let mut owned = app.queue_snapshot().unwrap();
    owned.stamp = Some(7);
    let text = serde_json::to_string(&owned).unwrap();
    assert_eq!(serde_json::to_string(&app.queue_snapshot_ref(Some(7)).unwrap()).unwrap(), text);
    assert_eq!(serde_json::from_str::<QueueSnapshot>(&text).unwrap(), owned);
}

#[test]
fn a_checkpoint_place_is_taken_only_by_the_rows_it_names() {
    // Performance audit #106: the ten-second checkpoint writes the place
    // alone; it stands for the rows of the same stamp, never for others.
    let mut app = connected_app();
    app.push_queue(track("music/a.mp3"));
    app.push_queue(track("music/b.mp3"));
    let mut snapshot = app.queue_snapshot().unwrap();
    snapshot.stamp = Some(41);
    let place = QueuePlace { version: QUEUE_SNAPSHOT_VERSION, stamp: 41, index: Some(1), position: 88.0 };
    let other = QueuePlace { stamp: 40, ..place.clone() };
    let newer = QueuePlace { version: QUEUE_SNAPSHOT_VERSION + 1, ..place.clone() };
    let mut unstamped = snapshot.clone();
    unstamped.stamp = None;
    assert!(!snapshot.clone().adopt(&other), "another write's place");
    assert!(!snapshot.clone().adopt(&newer), "another shape's");
    assert!(!unstamped.adopt(&place), "rows an older player wrote have no place");
    assert!(snapshot.adopt(&place));
    assert_eq!((snapshot.index, snapshot.position), (Some(1), 88.0));
}

/// An Auto DJ pick on the test server.
fn dj_row(path: &str) -> Queued {
    Queued { dj: Some(DjMark { sonic: false }), ..item(path) }
}

#[test]
fn a_restored_dj_queue_keeps_its_last_hundred_played_picks_and_remembers_the_rest() {
    // Contract clause 40, performance audit #106: the DJ only appends, so
    // with it armed a restore brings back the last DJ_PLAYED_KEPT of its
    // played rows; every row the user queued and every row still to come
    // stays, and the let-go paths still count as queued to the DJ.
    let rows = |dj_played: usize| {
        let mut items: Vec<Queued> = (0..dj_played).map(|i| dj_row(&format!("dj/{i:03}.mp3"))).collect();
        items.insert(10, item("mine/early.mp3"));
        items.push(dj_row("dj/playing.mp3"));
        items.push(dj_row("dj/next.mp3"));
        items
    };
    let snapshot = |dj_played: usize, shuffle: bool, repeat: &str| QueueSnapshot {
        version: QUEUE_SNAPSHOT_VERSION,
        stamp: None,
        index: Some(dj_played + 1),
        position: 30.0,
        shuffle,
        repeat: repeat.into(),
        items: rows(dj_played),
        retired: vec!["dj/older.mp3".into()],
    };
    let mut app = connected_app();
    app.dj_server = Some(HOST.into());
    assert!(app.restore_queue(snapshot(130, false, "off")));
    let paths: Vec<&str> = app.queue.items.iter().map(|i| i.filepath.as_str()).collect();
    assert_eq!(paths.len(), 1 + DJ_PLAYED_KEPT + 2, "the user's row, the last hundred picks, the playing and the next");
    assert_eq!(paths[0], "mine/early.mp3", "what the user queued comes back wherever it stood");
    assert_eq!(paths[1], "dj/030.mp3", "the thirty oldest picks are let go");
    assert_eq!(app.queue.current, Some(DJ_PLAYED_KEPT + 1));
    assert_eq!(app.queue.items[app.queue.current.unwrap()].filepath, "dj/playing.mp3", "the spot rides its row");
    assert_eq!(app.resume_spot, Some((DJ_PLAYED_KEPT + 1, 30.0)));
    assert_eq!(app.queue.retired.len(), 31);
    assert_eq!((app.queue.retired[0].as_str(), app.queue.retired[30].as_str()), ("dj/older.mp3", "dj/029.mp3"));
    assert_eq!(app.queue_snapshot().unwrap().retired, app.queue.retired, "and they are saved with the queue");

    // A pick the DJ let go is as queued as any row: not queued again.
    let epoch = app.lane.epoch;
    app.apply_event(pick(epoch, vec![track("dj/005.mp3"), track("dj/next.mp3")]));
    assert_eq!(app.queue.items.len(), 1 + DJ_PLAYED_KEPT + 2, "nothing new");
    app.apply_event(pick(epoch, vec![track("dj/005.mp3"), track("dj/fresh.mp3")]));
    assert_eq!(app.queue.items.last().unwrap().filepath, "dj/fresh.mp3");

    // Nothing is let go while its rows are still to come or the DJ is off:
    // shuffled, wrapping, or disarmed.
    for (shuffle, repeat, armed) in [(true, "off", true), (false, "all", true), (false, "off", false)] {
        let mut app = connected_app();
        app.dj_server = armed.then(|| HOST.to_string());
        assert!(app.restore_queue(snapshot(130, shuffle, repeat)));
        assert_eq!(app.queue.items.len(), 133, "shuffle {shuffle}, repeat {repeat}, armed {armed}");
        assert_eq!(app.queue.retired, ["dj/older.mp3"], "what was let go before stays let go");
    }

    // The memory is bounded, oldest out; a new queue forgets it.
    let mut app = connected_app();
    app.dj_server = Some(HOST.into());
    let mut big = snapshot(DJ_PLAYED_KEPT + DJ_RETIRED_CAP + 5, false, "one");
    big.retired = Vec::new();
    assert!(app.restore_queue(big));
    assert_eq!(app.queue.retired.len(), DJ_RETIRED_CAP);
    assert_eq!(app.queue.retired[0], "dj/005.mp3", "the oldest five fell out");
    app.replace_queue(vec![track("x.mp3")]);
    assert!(app.queue.retired.is_empty());

    // The saved row's server is gone: the spot is the row after it,
    // counted among the rows kept. The saved index clamped would skip
    // ahead by the thirty let go (the review's note) — here, to the last.
    let mut app = connected_app();
    app.dj_server = Some(HOST.into());
    let mut gone = snapshot(130, false, "off");
    gone.items[131] = Queued { dj: Some(DjMark { sonic: false }), ..at("http://gone", "dj/playing.mp3") };
    gone.items.extend([dj_row("dj/next2.mp3"), dj_row("dj/next3.mp3")]);
    assert!(app.restore_queue(gone));
    assert_eq!(app.queue.items.len(), 1 + DJ_PLAYED_KEPT + 3, "the gone row dropped, the thirty let go");
    let spot = app.queue.current.expect("a spot");
    assert_eq!(app.queue.items[spot].filepath, "dj/next.mp3", "the row after the one that is gone");
    assert_eq!(app.resume_spot, Some((spot, 30.0)));
    assert_eq!(app.resume_track.as_deref(), Some("dj/next.mp3"));

    // And a saved index past the rows lands on the last (clause 40).
    let mut app = connected_app();
    let mut past = snapshot(130, false, "off");
    past.index = Some(999);
    assert!(app.restore_queue(past));
    assert_eq!(app.queue.current, Some(132), "clamped to the last row");
}

#[test]
fn add_next_lands_after_the_playing_row_and_play_now_starts_it() {
    // Contract clauses 32 and 33.
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/music", &[], &["a.mp3", "b.mp3", "c.mp3"])));
    app.focus = Focus::Browser;

    // Nothing playing: Add next goes to the end and starts nothing.
    app.files.state.select(Some(1)); // a.mp3 (row 0 is the Parent row)
    let effects = app.handle_action(Action::AddNext);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "never autoplays");
    assert_eq!(app.queue.items.len(), 1);
    assert!(app.status.is_idle());

    // Playing row 0 with another row after it: Add next cuts in at 1.
    app.push_queue(track("music/z.mp3"));
    let effects = app.play_index(0);
    app.status = PlayerStatus { playing: true, source: played_url(&effects), ..Default::default() };
    app.files.state.select(Some(2)); // b.mp3
    app.handle_action(Action::AddNext);
    let paths: Vec<&str> = app.queue.items.iter().map(|i| i.filepath.as_str()).collect();
    assert_eq!(paths, ["music/a.mp3", "music/b.mp3", "music/z.mp3"]);
    assert_eq!(app.queue.current, Some(0), "the playing row stays where it is");

    // Play now: in at 1 again, and started at once.
    app.files.state.select(Some(3)); // c.mp3
    let effects = app.handle_action(Action::PlayNow);
    assert_eq!(played_url(&effects), "http://host:3000/media/music/c.mp3?token=tok");
    let paths: Vec<&str> = app.queue.items.iter().map(|i| i.filepath.as_str()).collect();
    assert_eq!(paths, ["music/a.mp3", "music/c.mp3", "music/b.mp3", "music/z.mp3"]);
    assert_eq!(app.queue.current, Some(1));
}

#[test]
fn a_move_lands_every_row_where_taking_it_out_and_putting_it_back_would() {
    // Performance audit #114: a move rotates the rows between its two ends
    // instead of shifting the whole tail twice. Every pair of ends, both
    // ways, against the remove-and-insert it replaces — rows and current.
    let names: Vec<String> = (0..12).map(|i| format!("r{i}")).collect();
    for from in 0..12 {
        for to in 0..12 {
            for current in [None, Some(0), Some(from), Some(to), Some(5), Some(11)] {
                let mut queue = Queue { items: names.iter().map(|n| item(n)).collect(), current, ..Default::default() };
                let mut expected: Vec<&str> = names.iter().map(String::as_str).collect();
                let moved = expected.remove(from);
                expected.insert(to, moved);
                let playing = current.map(|c| names[c].as_str());
                queue.move_row(from, to);
                assert_eq!(queue.items.iter().map(|i| i.filepath.as_str()).collect::<Vec<_>>(), expected, "{from} -> {to}");
                assert_eq!(queue.current.map(|c| queue.items[c].filepath.as_str()), playing, "{from} -> {to}: current stays on its track");
            }
        }
    }
}

#[test]
fn moving_a_queued_row_keeps_current_on_its_track() {
    // The pure rule: current follows the track it was on.
    let mut queue = Queue { items: vec![item("a"), item("b"), item("c"), item("d")], current: Some(1), ..Default::default() };
    queue.move_row(3, 0); // d to the front: b slides to 2
    assert_eq!(queue.items.iter().map(|i| i.filepath.as_str()).collect::<Vec<_>>(), ["d", "a", "b", "c"]);
    assert_eq!(queue.current, Some(2));
    queue.move_row(2, 3); // the playing row itself moves
    assert_eq!(queue.current, Some(3));
    queue.move_row(0, 2); // d past the playing row: it slides back up
    assert_eq!(queue.items.iter().map(|i| i.filepath.as_str()).collect::<Vec<_>>(), ["a", "c", "d", "b"]);
    assert_eq!(queue.current, Some(3));
    queue.move_row(9, 0); // out of range: nothing
    assert_eq!(queue.current, Some(3));

    // Through the keys, on the queue column: the highlighted row moves
    // and stays highlighted; off the queue the keys do nothing.
    let mut app = connected_app();
    app.push_queue(track("1"));
    app.push_queue(track("2"));
    app.push_queue(track("3"));
    app.focus = Focus::Queue;
    app.queue.state.select(Some(0));
    app.handle_action(Action::MoveQueueDown);
    assert_eq!(app.queue.items.iter().map(|i| i.filepath.as_str()).collect::<Vec<_>>(), ["2", "1", "3"]);
    assert_eq!(app.queue.state.selected(), Some(1));
    app.focus = Focus::Browser;
    app.handle_action(Action::MoveQueueUp);
    assert_eq!(app.queue.items[0].filepath, "2", "the browser's keys are its own");
}

#[test]
fn a_peers_rows_play_through_the_parents_stream_proxy() {
    // Contract clauses 27 and 30: a peer's origin names its parent, and
    // its bytes come through the parent's proxy with the parent's token.
    let mut app = connected_app();
    app.queue.push(Queued {
        dj: None,
        origin: Origin { server: "http://host:3000".into(), peer: Some(3) },
        track: track("music/x.mp3"),
    });
    let effects = app.play_index(0);
    assert_eq!(
        played_url(&effects),
        "http://host:3000/api/v1/federation/peers/3/stream/music/x.mp3?token=tok"
    );

    // From a session on another server, the parent is reached through
    // the book — and a parent removed takes the peer's rows too.
    let mut app = App::new(Some("http://office:3000".into()), None, None);
    app.connected = true;
    app.servers = vec![KnownServer {
        id: "http://attic:3000".into(),
        name: "http://attic:3000".into(),
        token: Some("at".into()),
        username: None,
        self_signed: false,
        peer: None, pairing: None, dj: Default::default() }];
    app.queue.push(Queued {
        dj: None,
        origin: Origin { server: "http://attic:3000".into(), peer: Some(5) },
        track: track("music/y.mp3"),
    });
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/5/stream/music/y.mp3?token=at");
    app.drop_server_items("http://attic:3000");
    assert!(app.queue.items.is_empty(), "a parent's removal sweeps its peers' rows");
}

#[test]
fn a_peer_session_stamps_its_rows_and_keeps_none_of_the_optional_features() {
    // Contract clauses 26 and 27.
    let mut app = App::new(Some("http://attic:3000".into()), Some("at".into()), None);
    app.servers = vec![KnownServer {
        id: "mstream+peer://3@http://attic:3000".into(),
        name: "Nas".into(),
        token: None,
        username: None,
        self_signed: false,
        peer: Some(("http://attic:3000".into(), 3)), pairing: None, dj: Default::default() }];
    let effects = app.adopt_server(
        Session {
            server: "http://attic:3000".into(),
            server_id: "mstream+peer://3@http://attic:3000".into(),
            username: Some("paul".into()),
            token: Some("at".into()),
            peer: Some(("http://attic:3000".into(), 3)),
            ..Default::default()
        },
        None,
    );
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::Api(ApiCmd::Connect { server, peer: Some(3), .. }) if server == "http://attic:3000"
    )));
    let ping = crate::api::types::Ping { discovery: true, discovery_path: true, ..Default::default() };
    app.apply_event(Event::Connected {
        server: "http://attic:3000".into(),
        id: "mstream+peer://3@http://attic:3000".into(),
        username: None,
        token: None,
        ping: Box::new(ping),
    });
    assert_eq!(app.session.server_id, "mstream+peer://3@http://attic:3000", "filed under the peer");
    assert_eq!(app.capabilities, crate::api::types::Capabilities::default(), "pinned off");
    assert_eq!(app.server_display(), "Nas via http://attic:3000");
    app.push_queue(track("music/z.mp3"));
    assert_eq!(app.queue.items[0].origin, Origin { server: "http://attic:3000".into(), peer: Some(3) });
    let effects = app.play_index(0);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/3/stream/music/z.mp3?token=at");
}

#[test]
fn a_parents_ping_asks_for_its_peers_and_the_answer_is_saved() {
    // Contract clause 20.
    let mut app = App::new(Some("http://attic:3000".into()), None, None);
    let ping = crate::api::types::Ping { federation_browse: true, ..Default::default() };
    let effects = app.apply_event(Event::Connected {
        server: "http://attic:3000".into(),
        id: "http://attic:3000".into(),
        username: None,
        token: None,
        ping: Box::new(ping),
    });
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::FederationPeers { parent }) if parent == "http://attic:3000")));

    let effects = app.apply_event(Event::FederationPeers {
        parent: "http://attic:3000".into(),
        peers: Some(vec![crate::api::types::PeerListing { id: 3, name: "Nas".into() }]),
    });
    assert_eq!(
        effects,
        vec![Effect::SavePeers { parent: "http://attic:3000".into(), listed: vec![(3, "Nas".into())] }]
    );
    // A failed ask changes nothing.
    assert!(app.apply_event(Event::FederationPeers { parent: "http://attic:3000".into(), peers: None }).is_empty());

    // Without the flag, the parent's peers are marked missing.
    let effects = app.apply_event(Event::Connected {
        server: "http://attic:3000".into(),
        id: "http://attic:3000".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    assert!(effects.iter().any(|e| matches!(e, Effect::SavePeers { parent, listed } if parent == "http://attic:3000" && listed.is_empty())));
}

#[test]
fn a_removed_server_takes_its_rows_and_playback_lands_on_the_next_survivor() {
    // The pure rule first (contract clause 35).
    let items = vec![at("a", "1"), at("b", "2"), at("a", "3"), at("b", "4")];
    let sweep = queue_without(&items, "a", Some(0)).unwrap();
    assert_eq!(sweep.keep.iter().map(|i| i.filepath.as_str()).collect::<Vec<_>>(), ["2", "4"]);
    assert_eq!((sweep.index, sweep.current_survives), (Some(0), false), "the first survivor after it");
    let sweep = queue_without(&items, "a", Some(1)).unwrap();
    assert_eq!((sweep.index, sweep.current_survives), (Some(0), true), "the current row, renumbered");
    let sweep = queue_without(&items, "b", Some(3)).unwrap();
    assert_eq!((sweep.index, sweep.current_survives), (Some(1), false), "nothing after it: the last");
    assert!(queue_without(&items, "c", Some(0)).is_none(), "nothing dropped, nothing to do");
    let sweep = queue_without(&[at("a", "1")], "a", Some(0)).unwrap();
    assert!(sweep.keep.is_empty() && sweep.index.is_none());

    // Playing row 0 on the session's server; removing that server plays
    // the survivor, which lives on the other one.
    let mut app = connected_app();
    app.servers = vec![KnownServer { id: "http://b".into(), name: "http://b".into(), token: None, username: None, self_signed: false , peer: None, pairing: None, dj: Default::default() }];
    app.queue.items = vec![at("http://host:3000", "music/1.mp3"), at("http://b", "music/2.mp3")];
    let effects = app.play_index(0);
    app.status = PlayerStatus { playing: true, source: played_url(&effects), ..Default::default() };
    let effects = app.drop_server_items("http://host:3000");
    assert_eq!(app.queue.items.len(), 1);
    assert_eq!(played_url(&effects), "http://b/media/music/2.mp3");

    // Idle, and the whole queue was the removed server's: it empties as a
    // Clear would, quietly.
    let mut app = connected_app();
    app.queue.items = vec![at("http://host:3000", "music/1.mp3")];
    let effects = app.drop_server_items("http://host:3000");
    assert!(app.queue.items.is_empty());
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Stop))));
    assert!(app.message.is_none(), "no toast for a sweep");
}

#[test]
fn searching_from_the_query_box_emits_one_search() {
    let mut app = connected_app();
    app.handle_action(Action::StartSearch);
    assert_eq!(app.tab, Tab::Search);

    for c in "moon".chars() {
        app.handle_action(Action::Input(c));
    }
    let effects = app.handle_action(Action::Submit);
    assert_eq!(effects, vec![Effect::Api(ApiCmd::Search { query: "moon".into(), seq: 1, generation: app.session_gen() })]);
    assert!(!app.editing_query);
}

#[test]
fn opening_the_playlists_node_asks_every_time() {
    // The old tab cached its list and only fetched on first visit, so a
    // playlist made anywhere else never appeared. A library node is asked
    // for on the way in like every other, which is the behaviour worth
    // having and came free with the move.
    let mut app = connected_app();
    app.select_tab(1);
    let at = app.library.entries.iter().position(|e| e.label() == "Playlists").unwrap();
    app.library.state.select(Some(at));

    let asked = |effects: &[Effect]| {
        effects.iter().any(|e| {
            matches!(e, Effect::Api(ApiCmd::Library { node: LibraryNode::Playlists, .. }))
        })
    };
    assert!(asked(&app.handle_action(Action::Activate)));
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlists,
        dest: Tab::Library,
        data: LibraryData::Playlists(vec![crate::api::types::PlaylistSummary {
            name: "Roadtrip".into(),
        }]),
    });
    assert_eq!(labels(&app), vec!["..", "Roadtrip"]);

    // Out and back in asks again.
    app.handle_action(Action::Back);
    assert!(asked(&app.handle_action(Action::Activate)));
}

#[test]
fn a_pane_knows_when_its_contents_are_still_on_the_wire() {
    let mut app = connected_app();
    assert!(!app.library.loading);

    app.select_tab(1);
    app.handle_action(Action::Activate); // into Artists
    assert!(app.library.loading, "asking marks the pane, not the call site");
    // Only the pane that was asked for — leaving the tab mid-flight must
    // not leave a spinner turning somewhere it was never requested.
    assert!(!app.files.loading && !app.search.loading);

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        dest: Tab::Library,
        data: LibraryData::Artists(Vec::new()),
    });
    assert!(!app.library.loading, "the reply lands through Pane::set");
}

#[test]
fn a_request_that_fails_is_no_longer_pending() {
    let mut app = connected_app();
    app.select_tab(1);
    app.handle_action(Action::Activate);
    // Nothing calls `Pane::set` on the way out of a failure, so this is the
    // one path that would otherwise spin forever.
    app.apply_event(library_failed(&app));
    assert!(!app.library.loading);
}

#[test]
fn playlist_tracks_open_and_close() {
    let mut app = connected_app();
    browsing_playlists(&mut app, &["Roadtrip"]);

    app.library.state.select(Some(1));
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library {
            generation: app.session_gen(),
            node: LibraryNode::Playlist("Roadtrip".into()),
            dest: Tab::Library,
        })]
    );

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlist("Roadtrip".into()),
        dest: Tab::Library,
        data: LibraryData::Tracks(vec![track("lib/a.mp3")]),
    });
    assert_eq!(labels(&app), vec!["..", "a.mp3"]);

    let effects = app.handle_action(Action::Back);
    assert!(effects.is_empty(), "the playlist list came back off the trail");
    assert_eq!(labels(&app), vec!["..", "Roadtrip"], "the one playlist, restored");
    assert_eq!(app.library_node(), &LibraryNode::Playlists);
}

#[test]
fn a_playlist_answering_after_it_was_left_does_not_open_over_the_top() {
    let mut app = connected_app();
    browsing_playlists(&mut app, &["Roadtrip", "Dinner"]);

    // Open one and change your mind before it answers. Which node is open
    // is decided on the way in rather than by whatever replied last, so a
    // late reply can be told apart from a wanted one — the drill's own
    // stale-reply rule, which playlists now get for nothing.
    app.library.state.select(Some(1));
    app.handle_action(Action::Activate);
    assert_eq!(app.library_node(), &LibraryNode::Playlist("Roadtrip".into()));
    app.handle_action(Action::Back);
    assert_eq!(app.library_node(), &LibraryNode::Playlists);

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlist("Roadtrip".into()),
        dest: Tab::Library,
        data: LibraryData::Tracks(vec![track("lib/a.mp3")]),
    });
    assert_eq!(labels(&app), vec!["..", "Roadtrip", "Dinner"], "the list is still the list");

    // The same rule when the change of mind is another playlist: the one
    // on screen must be the one named at the top of it.
    app.library.state.select(Some(2));
    app.handle_action(Action::Activate);
    assert_eq!(app.library_node(), &LibraryNode::Playlist("Dinner".into()));
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlist("Roadtrip".into()),
        dest: Tab::Library,
        data: LibraryData::Tracks(vec![track("lib/a.mp3")]),
    });
    assert!(app.library.entries.is_empty(), "Roadtrip's tracks are not it");
    assert!(app.library.loading, "and Dinner is still coming");

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        node: LibraryNode::Playlist("Dinner".into()),
        dest: Tab::Library,
        data: LibraryData::Tracks(vec![track("lib/b.mp3")]),
    });
    assert_eq!(labels(&app), vec!["..", "b.mp3"], "the one asked for lands");
}

#[test]
fn library_tab_opens_on_a_static_menu_without_a_request() {
    let mut app = connected_app();
    let effects = app.select_tab(1);
    assert!(effects.is_empty(), "the mode menu costs no round-trip");
    assert_eq!(app.library.entries.len(), 7);
    assert_eq!(app.library_node(), &LibraryNode::Root);

    let labels: Vec<&str> = app
        .library
        .entries
        .iter()
        .map(|e| match e {
            Entry::Node { label, .. } => label.as_str(),
            _ => "?",
        })
        .collect();
    assert_eq!(labels, ["Artists", "Albums", "Genres", "Recently Added", "Playlists", "Recently Played", "Most Played"]);
    // Recent unfiltered, and no Rated row: the mood filters and that room
    // are the GUI's (library-rooms clauses 30 and 33).
    assert!(app.library.entries.iter().any(|e| matches!(
        e,
        Entry::Node { node: LibraryNode::Recent(moods), .. } if *moods == crate::api::types::MoodFilter::NONE
    )));
    assert!(!app.library.entries.iter().any(|e| matches!(e, Entry::Node { node: LibraryNode::Rated(_), .. })));
}

#[test]
fn drilling_from_artists_to_an_album_of_tracks() {
    let mut app = connected_app();
    app.select_tab(1);

    // Artists
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library { generation: app.session_gen(), node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE), dest: Tab::Library })]
    );
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Artists(vec!["Signal Chain".into(), "Terminal Test".into()]),
    });
    assert_eq!(app.library.entries.len(), 3); // ".." + two artists

    // One artist's albums
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library {
            generation: app.session_gen(),
            node: LibraryNode::Artist("Signal Chain".into()),
            dest: Tab::Library,
        })]
    );
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Artist("Signal Chain".into()),
        data: LibraryData::Albums(vec![Album {
            name: Some("Second Album".into()),
            artist: Some("Signal Chain".into()),
            year: Some(2025),
            album_art_file: None,
            ..Default::default()
        }]),
    });

    // That album's tracks
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library {
            generation: app.session_gen(),
            node: LibraryNode::Album {
                name: "Second Album".into(),
                artist: Some("Signal Chain".into()),
                album_artist: AlbumCredit::Unknown,
                year: Some(2025),
                compilation: false,
            },
            dest: Tab::Library,
        })]
    );
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Album {
            name: "Second Album".into(),
            artist: Some("Signal Chain".into()),
            album_artist: AlbumCredit::Unknown,
            year: Some(2025),
            compilation: false,
        },
        data: LibraryData::Tracks(vec![track("testlib/a.mp3"), track("testlib/b.mp3")]),
    });

    // Playing from here queues the album and starts at the selected track.
    let effects = app.handle_action(Action::Activate);
    assert_eq!(app.queue.items.len(), 2);
    assert!(matches!(effects[0], Effect::Audio(AudioCmd::Play { .. })));
}

#[test]
fn back_walks_the_library_stack_to_the_menu() {
    let mut app = connected_app();
    app.select_tab(1);
    app.handle_action(Action::Activate); // → Artists
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Artists(vec!["Solo".into()]),
    });
    app.handle_action(Action::Activate); // → Artist("Solo")

    let effects = app.handle_action(Action::Back);
    assert!(effects.is_empty(), "the artist list came back off the trail");
    assert_eq!(app.library_node(), &LibraryNode::Artists(crate::api::types::MoodFilter::NONE));

    let effects = app.handle_action(Action::Back);
    assert!(effects.is_empty(), "returning to the static menu needs no request");
    assert_eq!(app.library_node(), &LibraryNode::Root);
    assert_eq!(app.library.entries.len(), 7, "the menu: five ways in and the two play lists");

    // Already at the top.
    assert!(app.handle_action(Action::Back).is_empty());
}

#[test]
fn a_reply_for_an_abandoned_view_is_discarded() {
    let mut app = connected_app();
    app.select_tab(1);
    app.handle_action(Action::Activate); // asked for Artists
    app.handle_action(Action::Back); // …then changed our mind

    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Artists(vec!["Ghost".into()]),
    });
    assert_eq!(app.library_node(), &LibraryNode::Root);
    assert_eq!(app.library.entries.len(), 7, "the menu is untouched by the late reply");
}

#[test]
fn genres_show_track_counts_and_lead_to_songs() {
    let mut app = connected_app();
    app.tab = Tab::Library;
    app.library_stack.restart();
    app.library_stack.enter(LibraryNode::Genres(GenreSource::Both));
    // A server that predates the source filter: no `sources`, so every
    // genre's songs are asked for whole.
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Genres(GenreSource::Both),
        data: LibraryData::Genres(GenreList {
            genres: vec![
                Genre { name: "Ambient".into(), track_count: Some(2) },
                Genre { name: "Electronic".into(), track_count: None },
            ],
            ..GenreList::default()
        }),
    });

    assert_eq!(
        app.library.entries[1],
        Entry::Node { label: "Ambient (2)".into(), node: LibraryNode::Genre("Ambient".into(), GenreSource::Both) }
    );
    assert_eq!(
        app.library.entries[2],
        Entry::Node { label: "Electronic".into(), node: LibraryNode::Genre("Electronic".into(), GenreSource::Both) }
    );

    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::Library {
            generation: app.session_gen(),
            node: LibraryNode::Genre("Ambient".into(), GenreSource::Both),
            dest: Tab::Library,
        })]
    );
}

#[test]
fn a_genre_list_of_one_kind_asks_its_songs_with_that_kind_and_switches_in_place() {
    let mut app = connected_app();
    app.tab = Tab::Library;
    let generation = app.session_gen();
    let asks = |effects: &[Effect], node: LibraryNode| {
        effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Library { node: n, .. }) if *n == node))
    };
    let both = GenreSources { tag: 2, model: 5 };
    let list = |shown| {
        LibraryData::Genres(GenreList {
            genres: vec![Genre { name: "Dub".into(), track_count: Some(3) }],
            sources: Some(both),
            shown,
        })
    };
    let effects = app.open_library_node(LibraryNode::Genres(GenreSource::Model), true);
    assert!(asks(&effects, LibraryNode::Genres(GenreSource::Model)));
    app.apply_event(Event::Library {
        node: LibraryNode::Genres(GenreSource::Model),
        dest: Tab::Library,
        data: list(GenreSource::Model),
        generation,
    });
    assert_eq!(
        app.library.entries[1],
        Entry::Node { label: "Dub (3)".into(), node: LibraryNode::Genre("Dub".into(), GenreSource::Model) },
        "a generated genre's songs are its generated songs"
    );

    // The switch swaps the list in place: the same depth, asked afresh.
    let depth_before = app.library_stack.parent().cloned();
    let effects = app.switch_genre_source(GenreSource::Tag);
    assert!(asks(&effects, LibraryNode::Genres(GenreSource::Tag)));
    assert_eq!(app.library_stack.here(), &LibraryNode::Genres(GenreSource::Tag));
    assert_eq!(app.library_stack.parent().cloned(), depth_before, "no new level");
    // The other kind's reply, landing late, is not this view's.
    app.apply_event(Event::Library {
        node: LibraryNode::Genres(GenreSource::Model),
        dest: Tab::Library,
        data: list(GenreSource::Model),
        generation,
    });
    assert!(app.library.entries.is_empty(), "the stale kind is dropped");
    app.apply_event(Event::Library {
        node: LibraryNode::Genres(GenreSource::Tag),
        dest: Tab::Library,
        data: list(GenreSource::Tag),
        generation,
    });
    assert!(matches!(&app.library.entries[1], Entry::Node { node: LibraryNode::Genre(_, GenreSource::Tag), .. }));

    // Anywhere else, the switch does nothing.
    let _ = app.open_library_node(LibraryNode::Recent(crate::api::types::MoodFilter::NONE), true);
    assert!(app.switch_genre_source(GenreSource::Both).is_empty());
}

#[test]
fn albums_without_an_artist_still_resolve() {
    // The all-albums endpoint omits the artist field; the album name alone
    // has to be enough to fetch tracks.
    let mut app = connected_app();
    app.library_stack.restart();
    app.library_stack.enter(LibraryNode::Albums(crate::api::types::MoodFilter::NONE));
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Albums(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Albums(vec![Album {
            name: Some("Phase Three".into()),
            artist: None,
            year: Some(2026),
            album_art_file: None,
            ..Default::default()
        }]),
    });

    assert_eq!(
        app.library.entries[1],
        Entry::Node {
            label: "Phase Three (2026)".into(),
            node: LibraryNode::Album { name: "Phase Three".into(), artist: None, album_artist: AlbumCredit::Unknown, year: Some(2026), compilation: false },
        }
    );
}

#[test]
fn recently_added_lists_tracks_directly() {
    let mut app = connected_app();
    app.library_stack.restart();
    app.library_stack.enter(LibraryNode::Recent(crate::api::types::MoodFilter::NONE));
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Recent(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Tracks(vec![track("testlib/new.mp3")]),
    });
    assert_eq!(app.library.entries.len(), 2); // ".." + the track
    assert!(matches!(app.library.entries[1], Entry::Track { .. }));
}

/// A filtered song list's answer: each song with its match.
fn mood_songs(rows: &[(&str, Option<f64>)]) -> Vec<crate::api::types::MoodSong> {
    rows.iter().map(|(path, at)| crate::api::types::MoodSong { track: track(path), mood_match: *at }).collect()
}

/// Swing, Host and Civil Attack, in the server's order, as the demo
/// library's relaxed songs score them.
fn demo_songs() -> Vec<crate::api::types::MoodSong> {
    mood_songs(&[
        ("demo/Swing.mp3", Some(0.555)),
        ("demo/Host.mp3", Some(0.865)),
        ("demo/Civil Attack.mp3", Some(0.524)),
    ])
}

/// The pane's track rows by file name, in their order on screen.
fn song_rows(pane: &Pane) -> Vec<String> {
    pane.entries
        .iter()
        .filter_map(|e| match e {
            Entry::Track { track, .. } => Some(track.file_name().trim_end_matches(".mp3").to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_filtered_song_list_lands_in_its_own_order_and_sort_songs_reorders_it_in_hand() {
    let relaxed = crate::api::types::MoodFilter::NONE.press(crate::api::types::MoodScale::Energy, "relaxed");
    for node in [LibraryNode::Recent(relaxed), LibraryNode::Rated(relaxed)] {
        let mut app = connected_app();
        app.library_stack.restart();
        app.library_stack.enter(node.clone());
        let effects = app.apply_event(Event::Library {
            generation: app.session_gen(),
            dest: Tab::Library,
            node: node.clone(),
            data: LibraryData::Songs(demo_songs()),
        });
        assert!(effects.is_empty());
        assert_eq!(song_rows(&app.library), ["Swing", "Host", "Civil Attack"], "{node:?}: the server's order");
        assert!(matches!(app.library.entries[0], Entry::Parent), "the way out leads, as in every listing");

        // In hand: no request either way, and back exactly.
        assert!(app.sort_songs(true));
        assert_eq!(song_rows(&app.library), ["Host", "Swing", "Civil Attack"], "{node:?}: best first");
        assert_eq!(app.library.state.selected(), Some(1), "the cursor rests on the first song");
        assert!(!app.sort_songs(true), "already in that order");
        assert!(app.sort_songs(false));
        assert_eq!(song_rows(&app.library), ["Swing", "Host", "Civil Attack"], "{node:?}: its own again");

        // A text filter standing: the shown rows and the hidden ones alike.
        app.library.apply_filter("s".into());
        assert_eq!(song_rows(&app.library), ["Swing", "Host"]);
        assert!(app.sort_songs(true));
        assert_eq!(song_rows(&app.library), ["Host", "Swing"], "the shown rows");
        app.library.apply_filter("st".into());
        assert_eq!(song_rows(&app.library), ["Host"], "narrowing keeps the order");
        app.library.clear_filter();
        assert_eq!(song_rows(&app.library), ["Host", "Swing", "Civil Attack"], "and the hidden ones");
    }

    // Nothing to rank where the list has no matches: an unfiltered Recent.
    let mut app = connected_app();
    let recent = LibraryNode::Recent(crate::api::types::MoodFilter::NONE);
    app.library_stack.restart();
    app.library_stack.enter(recent.clone());
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: recent,
        data: LibraryData::Tracks(vec![track("demo/b.mp3"), track("demo/a.mp3")]),
    });
    assert!(!app.sort_songs(true));
    assert_eq!(song_rows(&app.library), ["b", "a"]);
}

#[test]
fn a_songs_answer_under_match_lands_best_first() {
    let relaxed = crate::api::types::MoodFilter::NONE.press(crate::api::types::MoodScale::Energy, "relaxed");
    let mut app = connected_app();
    app.songs_by_match = true;
    let rated = LibraryNode::Rated(relaxed);
    app.library_stack.restart();
    app.library_stack.enter(rated.clone());
    let mut songs = demo_songs();
    songs.push(crate::api::types::MoodSong { track: track("demo/Unscored.mp3"), mood_match: None });
    songs.insert(0, crate::api::types::MoodSong { track: track("demo/Also Unscored.mp3"), mood_match: None });
    let generation = app.session_gen();
    app.apply_event(Event::Library { generation, dest: Tab::Library, node: rated, data: LibraryData::Songs(songs) });
    assert_eq!(
        song_rows(&app.library),
        ["Host", "Swing", "Civil Attack", "Also Unscored", "Unscored"],
        "the surest first, the unscored last in the server's order"
    );
    assert_eq!(app.library.state.selected(), Some(1));
    assert!(app.sort_songs(false));
    assert_eq!(song_rows(&app.library), ["Also Unscored", "Swing", "Host", "Civil Attack", "Unscored"]);
}

#[test]
fn switch_moods_keeps_the_rows_and_drops_the_old_filters_answer() {
    use crate::api::types::{MoodFilter, MoodScale};
    let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    let lists: [fn(MoodFilter) -> LibraryNode; 2] = [LibraryNode::Recent, LibraryNode::Rated];
    for list in lists {
        let mut app = connected_app();
        let _ = app.open_library_node(list(MoodFilter::NONE), true);
        let generation = app.session_gen();
        let land = |app: &mut App, moods: MoodFilter, data: LibraryData| {
            app.apply_event(Event::Library { generation, dest: Tab::Library, node: list(moods), data })
        };
        land(&mut app, MoodFilter::NONE, LibraryData::Tracks(vec![track("demo/a.mp3"), track("demo/b.mp3")]));
        assert_eq!(song_rows(&app.library), ["a", "b"]);

        let effects = app.switch_moods(relaxed);
        assert_eq!(effects, vec![Effect::Api(ApiCmd::Library { generation, node: list(relaxed), dest: Tab::Library })]);
        assert_eq!(app.library_node(), &list(relaxed), "swapped in place");
        assert_eq!(song_rows(&app.library), ["a", "b"], "the rows stand until the answer lands");
        assert!(app.switch_moods(relaxed).is_empty(), "the same filter asks nothing");

        // The old filter's answer, late: dropped. The new one fills.
        land(&mut app, MoodFilter::NONE, LibraryData::Tracks(vec![track("demo/old.mp3")]));
        assert_eq!(song_rows(&app.library), ["a", "b"]);
        land(&mut app, relaxed, LibraryData::Songs(mood_songs(&[("demo/Host.mp3", Some(0.865))])));
        assert_eq!(song_rows(&app.library), ["Host"]);
    }
}

#[test]
fn a_failed_mood_ask_puts_the_list_back_and_the_same_filter_asks_again() {
    use crate::api::types::{MoodFilter, MoodScale};
    let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    let mut app = connected_app();
    let _ = app.open_library_node(LibraryNode::Rated(MoodFilter::NONE), true);
    let generation = app.session_gen();
    let land = |app: &mut App, moods: MoodFilter, data: LibraryData| {
        app.apply_event(Event::Library { generation, dest: Tab::Library, node: LibraryNode::Rated(moods), data })
    };
    land(&mut app, MoodFilter::NONE, LibraryData::Tracks(vec![track("demo/a.mp3")]));
    let effects = app.switch_moods(relaxed);
    app.note_pending(&effects);
    assert_eq!(effects.len(), 1);
    assert!(app.mood_ask_out());
    // A server that refuses it: the node goes back to the rows' own filter.
    app.apply_event(list_failed(&app, LibraryNode::Rated(relaxed), Tab::Library));
    assert_eq!(app.library_node(), &LibraryNode::Rated(MoodFilter::NONE));
    assert!(app.moods_put_back && !app.mood_ask_out());
    assert_eq!(song_rows(&app.library), ["a"]);
    assert_eq!(app.switch_moods(relaxed).len(), 1, "the same filter asks again");
    // An answer that lands stands: a later error puts nothing back.
    app.moods_put_back = false;
    land(&mut app, relaxed, LibraryData::Songs(mood_songs(&[("demo/Host.mp3", Some(0.865))])));
    assert!(!app.mood_ask_out());
    app.apply_event(Event::Error("art fetch failed".into()));
    assert_eq!(app.library_node(), &LibraryNode::Rated(relaxed));
    assert!(!app.moods_put_back);
}

#[test]
fn a_lone_level_never_reaches_the_taste_body() {
    use crate::api::types::{MoodFilter, MoodLevel, MoodScale};
    let mut app = taste_app();
    app.capabilities.discovery_taste = 2;
    app.capabilities.mood_filters = true;
    app.taste.moods = MoodFilter::NONE.with_level(MoodLevel::Loose);
    let effects = app.taste_ask();
    assert_eq!(taste_ask(&effects, TastePart::Main).2.moods, None, "a level alone filters nothing");

    let vocals = MoodFilter::NONE.press(MoodScale::Voice, "vocals").with_level(MoodLevel::Loose);
    app.taste.moods = vocals;
    let effects = app.taste_ask();
    let (_, _, body) = taste_ask(&effects, TastePart::Main);
    assert_eq!(
        serde_json::to_value(&body).unwrap()["moods"],
        serde_json::json!({ "voice": "vocals", "threshold": 0.3 })
    );
}

#[test]
fn remembered_preferences_are_applied_and_handed_back() {
    let saved = crate::config::PlayerPrefs {
        volume: 0.35,
        repeat: "all".into(),
        shuffle: true,
        autodj_server: Some("http://host:3000".into()),
        autodj_home: None,
        autodj: String::new(),
        crossfade_seconds: 4.5,
        gapless: true,
        blend_skips: true,
        pause_fade: true,
        resume_queue: true,
        dj: Default::default(),
        extra: Default::default(),
    };
    let app = App::new(None, None, None).with_prefs(&saved);
    assert_eq!(app.volume, 0.35);
    assert_eq!(app.queue.repeat, Repeat::All);
    assert!(app.queue.shuffle);
    assert_eq!(app.dj_server.as_deref(), Some("http://host:3000"), "remembered as on comes back armed");
    assert_eq!(app.crossfade, 4.5);
    assert!(app.gapless);
    assert!(app.blend_skips);
    assert!(app.pause_fade);

    // What goes out matches what came in — in the current spelling: the
    // genre rule's legacy "off" comes back as its two keys — so a restart
    // is a no-op, and the second round trip is the identity.
    let mut expected = saved.clone();
    expected.dj.genre_filter = Some(false);
    expected.dj.genre_mode = "whitelist".into();
    // And the length window says what "no maximum" is in this file.
    expected.dj.length_ceiling = Some(dj::LENGTH_RAIL_SECONDS);
    let out = app.prefs();
    assert_eq!(out, expected);
    assert_eq!(App::new(None, None, None).with_prefs(&out).prefs(), out, "stable from then on");
}

#[test]
fn nonsense_preferences_fall_back_rather_than_refusing_to_start() {
    // A hand-edited config shouldn't be able to brick the player.
    let saved = crate::config::PlayerPrefs {
        volume: 9.0,
        repeat: "sideways".into(),
        shuffle: false,
        autodj_server: None,
        autodj_home: None,
        autodj: "disco".into(),
        crossfade_seconds: f32::NAN,
        gapless: false,
        blend_skips: false,
        pause_fade: false,
        resume_queue: true,
        dj: Default::default(),
        extra: Default::default(),
    };
    let app = App::new(None, None, None).with_prefs(&saved);
    assert_eq!(app.volume, 1.0, "volume is clamped");
    assert_eq!(app.queue.repeat, Repeat::Off);
    assert!(app.dj_server.is_none());
    assert_eq!(app.crossfade, 0.0, "a NaN blend is no blend");
}

/// A browser pane holding tracks, with one highlighted.
fn browsing(app: &mut App, names: &[&str], selected: usize) {
    let entries: Vec<Entry> = names
        .iter()
        .map(|n| Entry::Track { label: (*n).to_string(), track: Box::new(track(n)) })
        .collect();
    app.files.set(entries);
    app.files.state.select(Some(selected));
}

fn stop(path: &str, t: f64) -> crate::api::types::JourneyStop {
    crate::api::types::JourneyStop {
        filepath: path.into(),
        t,
        similarity: 0.9,
        ..Default::default()
    }
}

#[test]
fn the_browser_opens_where_the_server_thinks_best() {
    // With one library the old opening screen was a list of exactly one
    // row, which everyone stepped through to reach any music.
    let mut app = App::new(Some("http://host:3000".into()), Some("t".into()), None);
    let effects = app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::new(Default::default()),
    });
    assert!(
        effects.contains(&app.ask_folder(crate::api::BEST_START.into())),
        "got {effects:?}"
    );

    // A remembered path still wins — being put back where you were beats
    // being taken somewhere tidy.
    let mut app = App::new(Some("http://host:3000".into()), Some("t".into()), None);
    app.path = "library/Artist".into();
    let effects = app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::new(Default::default()),
    });
    assert!(
        effects.contains(&app.ask_folder("library/Artist".into())),
        "got {effects:?}"
    );
}

#[test]
fn going_up_from_a_library_still_asks_for_the_list() {
    // `~` and `""` are different questions: the second is the only way to
    // see the other libraries, so navigating up must keep using it.
    let mut app = connected_app();
    app.apply_event(listed(&app, listing("/lib/", &[], &[])));
    assert_eq!(app.path, "lib");
    let effects = app.handle_action(Action::Back);
    assert_eq!(effects, vec![app.ask_folder(String::new())]);
}

#[test]
fn a_listing_carries_the_tags_the_server_sent_with_it() {
    let listing = DirListing {
        path: "/library/Artist/Album".into(),
        directories: Vec::new(),
        files: vec![
            FileEntry {
                name: "01 - Song.mp3".into(),
                kind: Some("mp3".into()),
                metadata: Some(FileMetadata {
                    filepath: "library/Artist/Album/01 - Song.mp3".into(),
                    metadata: Some(TrackMetadata {
                        title: Some("Song".into()),
                        artist: Some("Artist".into()),
                        duration: Some(238.655),
                        bpm: Some(130),
                        ..Default::default()
                    }),
                }),
            },
            // On disk but not in the database — scanned since, or never.
            // The row still has to work, just without the extras.
            FileEntry {
                name: "02 - Unscanned.mp3".into(),
                kind: Some("mp3".into()),
                metadata: Some(FileMetadata {
                    filepath: "library/Artist/Album/02 - Unscanned.mp3".into(),
                    metadata: None,
                }),
            },
        ],
    };

    let tracks: Vec<Track> = entries_from_listing(&listing, "")
        .into_iter()
        .filter_map(|e| match e {
            Entry::Track { track, .. } => Some(*track),
            _ => None,
        })
        .collect();

    assert_eq!(tracks[0].metadata.duration, Some(238.655));
    assert_eq!(tracks[0].metadata.bpm, Some(130));
    assert_eq!(tracks[0].display_name(), "Artist - Song");
    assert_eq!(tracks[0].filepath, "library/Artist/Album/01 - Song.mp3");

    assert_eq!(tracks[1].metadata, TrackMetadata::default());
    assert_eq!(tracks[1].display_name(), "02 - Unscanned.mp3", "falls back to the name");
}

#[test]
fn a_listing_without_metadata_still_builds_its_own_paths() {
    // What an older server answers, and what the fallback request gets:
    // no `metadata` key at all. The path has to come from the folder plus
    // the filename, exactly as it did before.
    let listing = DirListing {
        path: "/library/Artist".into(),
        directories: Vec::new(),
        files: vec![FileEntry {
            name: "loose.mp3".into(),
            kind: Some("mp3".into()),
            metadata: None,
        }],
    };
    match &entries_from_listing(&listing, "")[1] {
        Entry::Track { track, .. } => {
            assert_eq!(track.filepath, "library/Artist/loose.mp3");
            assert_eq!(track.metadata, TrackMetadata::default());
        }
        other => panic!("expected a track, got {other:?}"),
    }
}

#[test]
fn a_playlist_file_is_not_offered_as_a_track() {
    // Found live: an album folder held `001-2pac-greatest_hits.m3u`, and
    // Enter queues everything on screen, so the playlist file went into
    // the queue and the decoder rejected it — stopping the album on the
    // first row. mStream's own Auto-DJ excludes these for this reason.
    let listing = DirListing {
        path: "/library/2Pac/Greatest Hits".into(),
        directories: Vec::new(),
        files: vec![
            FileEntry {
                name: "001-2pac-greatest_hits.m3u".into(),
                kind: Some("m3u".into()),
                ..Default::default()
            },
            FileEntry {
                name: "201 - Keep Ya Head Up.mp3".into(),
                kind: Some("mp3".into()),
                ..Default::default()
            },
        ],
    };
    let entries = entries_from_listing(&listing, "");
    let labels: Vec<&str> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Track { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, vec!["201 - Keep Ya Head Up.mp3"]);

    // A format this player can't decode is still audio, and still listed:
    // it should fail loudly when played, not disappear from the library.
    assert!(is_audio(Some("opus")));
    assert!(is_audio(Some("mp3")));
    assert!(is_audio(None), "an unclassified file is given the benefit of the doubt");
    for playlist in ["m3u", "M3U", "m3u8", "pls", "cue"] {
        assert!(!is_audio(Some(playlist)), "{playlist} is a list, not a track");
    }
}

#[test]
fn a_track_that_will_not_play_is_skipped_rather_than_stopping_everything() {
    let _en = english();
    // The queue used to stop dead on the first unplayable file: the
    // message appeared and nothing moved. One bad file should cost one
    // track, not the session.
    let mut app = connected_app();
    app.replace_queue(vec![track("broken"), track("fine"), track("also-fine")]);
    let started = app.handle_action(Action::PlayPause);

    let effects = app.apply_event(failed(&started, "unrecognised format"));
    assert_eq!(app.queue.current, Some(1), "moved on to the next track");
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    let message = &app.message.as_ref().unwrap().text;
    assert!(message.contains("won’t play"), "got: {message}");
    assert!(message.contains("broken"), "and names the track: {message}");
}

#[test]
fn a_failure_from_a_track_already_left_is_not_pinned_on_this_one() {
    // An open can take as long as the network does to give up, and the
    // user does not wait. The answer used to arrive with no name on it
    // and be read as being about whatever was playing by then: it said
    // "skipping <the track they had just chosen>", stepped past it
    // unheard, and counted a failure against a track nothing had been
    // tried on.
    let mut app = connected_app();
    app.replace_queue(vec![track("stalled.mp3"), track("chosen.mp3"), track("after.mp3")]);
    let stalled = app.handle_action(Action::PlayPause);
    let chosen = app.handle_action(Action::NextTrack);

    let effects = app.apply_event(failed(&stalled, "connection timed out"));
    let message = app.message.as_ref().map(|m| m.text.as_str()).unwrap_or_default();
    assert!(!message.contains("chosen"), "the wrong track is blamed: {message}");
    assert!(effects.is_empty(), "and the queue does not move");
    assert_eq!(app.queue.current, Some(1), "it stays on the track that was chosen");
    assert_eq!(app.failures, 0, "which has not failed — nothing has been tried on it");
    assert!(app.is_starting(), "and is still starting, so its own status is still wanted");

    // The failure that really is about it still lands.
    app.apply_event(failed(&chosen, "unrecognised format"));
    assert_eq!(app.queue.current, Some(2));
    assert!(app.message.as_ref().unwrap().text.contains("chosen"));
}

#[test]
fn a_queue_where_nothing_plays_gives_up_instead_of_looping() {
    let _en = english();
    // With repeat on, skipping past every broken track would go round
    // forever, hammering the server and never making a sound.
    let mut app = connected_app();
    app.queue.repeat = Repeat::All;
    app.replace_queue(vec![track("a"), track("b")]);
    let started = app.handle_action(Action::PlayPause);

    let next = app.apply_event(failed(&started, "nope"));
    let effects = app.apply_event(failed(&next, "nope"));
    assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)], "it stops rather than wrapping");
    assert_eq!(app.queue.current, None);
    assert!(app.message.as_ref().unwrap().text.contains("check the files or server"));
}

#[test]
fn running_out_of_queue_ends_the_run_of_failures() {
    let _en = english();
    // Repeat off: the walk dies at the queue's end, not at the give-up
    // threshold. The count used to survive that ending one short of the
    // limit, and the first hiccup after the network came back was
    // declared the end of everything on a queue that was otherwise fine.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b"), track("c")]);
    app.handle_action(Action::PlayPause);
    let second = app.handle_action(Action::NextTrack);
    // b and c will not decode; the walk fails through them and runs out.
    let third = app.apply_event(failed(&second, "unrecognised format"));
    let ended = app.apply_event(failed(&third, "unrecognised format"));
    assert_eq!(ended, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.queue.current, None, "the walk ran out of queue");
    assert_eq!(app.failures, 0, "and the run of failures ended with it");

    // The engine reports the stop the dead end asked for, as it would live.
    app.apply_event(Event::Status(PlayerStatus::default()));

    // Later, one track hiccups. That is a skip, not the end of everything.
    let again = app.handle_action(Action::PlayPause);
    app.apply_event(failed(&again, "one bad moment"));
    let message = app.message.as_ref().unwrap().text.clone();
    assert!(message.contains("won’t play"), "{message}");
    assert!(!message.contains("check the files or server"), "{message}");
}

#[test]
fn a_failure_that_reads_as_the_networks_probes_the_server_first() {
    let _en = english();
    // Contract clause 37: a transient failure asks the row's server
    // whether it answers; one that does means the row's own open failed —
    // retried a bounded number of times, then skipped.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    let started = app.handle_action(Action::PlayPause);
    let a_url = played_url(&started);

    let effects = app.apply_event(failed(&started, "request failed: connection reset by peer"));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::Api(ApiCmd::Probe { server, base, .. })]
                if server == "http://host:3000" && base == "http://host:3000"
        ),
        "{effects:?}"
    );
    assert_eq!(app.queue.current, Some(0), "nothing moves until the probe answers");
    assert_eq!(app.failures, 0);

    // The server answers: the same row again, twice, then the walk.
    let retry = app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: true });
    assert_eq!(played_url(&retry), a_url, "retry one");
    let effects = app.apply_event(failed(&retry, "request failed: connection reset by peer"));
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::Probe { .. })]));
    let retry = app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: true });
    assert_eq!(played_url(&retry), a_url, "retry two");
    let effects = app.apply_event(failed(&retry, "request failed: connection reset by peer"));
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::Probe { .. })]));
    let skipped = app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: true });
    assert!(played_url(&skipped).contains("/b"), "out of retries: the next row");
    assert_eq!(app.failures, 1);
    assert!(app.message.as_ref().unwrap().text.contains("won’t play"));

    // A probe answering for a row the user has already left is stale.
    let effects = app.apply_event(failed(&skipped, "no answer from the server after 20s"));
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::Probe { .. })]));
    app.handle_action(Action::PrevTrack);
    assert!(app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: true }).is_empty());
}

#[test]
fn an_unreachable_server_holds_the_row_and_resumes_when_it_answers() {
    let _en = english();
    // Contract clause 37: no connectivity pauses and holds — the row is
    // never skipped — and the server is asked again on a cadence.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    let started = app.handle_action(Action::PlayPause);
    let a_url = played_url(&started);
    app.apply_event(failed(&started, "no answer from the server after 20s"));
    let held = app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: false });
    assert_eq!(held, vec![Effect::Audio(AudioCmd::Stop)]);
    assert_eq!(app.stall.as_ref().map(|s| s.index), Some(0), "held on the row");
    assert_eq!(app.queue.current, Some(0));
    assert!(app.message.as_ref().unwrap().text.contains("Lost the connection"));

    // Asked again only once the cadence has passed.
    let asked = app.stall.as_ref().unwrap().asked;
    assert!(app.tick_at(asked + std::time::Duration::from_secs(1)).is_empty());
    let effects = app.tick_at(asked + std::time::Duration::from_secs(6));
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::Probe { .. })]), "{effects:?}");
    assert!(app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: false }).is_empty());
    assert!(app.stall.is_some(), "still held");

    // Back: the row starts where the walk stopped.
    let resumed = app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: true });
    assert_eq!(played_url(&resumed), a_url);
    assert!(app.stall.is_none());

    // The user can always move on: a skip while held ends the hold.
    app.apply_event(failed(&resumed, "no answer from the server after 20s"));
    app.apply_event(Event::Reachable { server: "http://host:3000".into(), reachable: false });
    assert!(app.stall.is_some());
    let next = app.handle_action(Action::NextTrack);
    assert!(played_url(&next).contains("/b"));
    assert!(app.stall.is_none());
}

#[test]
fn one_track_playing_forgives_the_failures_before_it() {
    // The give-up counter is about a *run* of failures. A queue with one
    // bad file every few tracks must keep going indefinitely.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    let started = app.handle_action(Action::PlayPause);
    let effects = app.apply_event(failed(&started, "nope"));
    assert_eq!(app.failures, 1);

    let url = played_url(&effects);
    app.apply_event(Event::Status(PlayerStatus { source: url, ..Default::default() }));
    assert_eq!(app.failures, 0, "a track that loaded clears the run");
}

/// A Sonic Path to the highlighted track, asked for the way the room asks:
/// the destination set and the start taken from what is playing, the tab
/// opened, and the path built once both ends are known.
fn plot_to_highlighted(app: &mut App) -> Vec<Effect> {
    let Some(Entry::Track { track, .. }) = app.pane().selected() else {
        panic!("the cursor is not on a track");
    };
    let picked = (**track).clone();
    // Aiming somewhere new is a new path, not an edit of the last one.
    app.sonic.view = SonicView::Setup;
    app.sonic.stops.clear();
    app.sonic.fetched = false;
    app.sonic.note = None;
    app.sonic.end = Some(picked);
    if app.sonic.start.is_none() {
        app.sonic.start = app.now_playing.clone();
    }
    app.sonic_stack.restart();
    let mut effects = app.open_sonic_tab();
    if app.sonic.ready() {
        effects.extend(app.build_sonic_path());
    }
    effects
}

/// Put the cursor on the Sonic Path row with this action.
fn on_sonic_row(app: &mut App, row: SonicRow) {
    let at = app
        .sonic_pane
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Sonic { row: r, .. } if *r == row))
        .unwrap_or_else(|| panic!("no {row:?} row in {:?}", app.sonic_pane.entries));
    app.sonic_pane.state.select(Some(at));
}

#[test]
fn a_disabled_journey_probes_before_naming_a_reason() {
    use crate::tui::worker::JourneyIssue;
    // The route's 403 reads the same for "switched off" and "nothing
    // scanned yet" — so the answer is a re-ping, not a guess, and the user
    // never reads an explanation that then gets retracted.
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);

    let effects = app.consume_journey(Vec::new(), None, JourneyIssue::Disabled);
    assert!(app.sonic.probe, "the reason is still being asked for");
    assert!(app.sonic.note.is_none(), "nothing is claimed yet");
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::DiscoveryProbe))),
        "the ping was asked for: {effects:?}"
    );

    // The flag still on: the scan simply hasn't run — worth retrying.
    app.apply_event(Event::DiscoveryProbe { available: true, taste: false });
    assert!(!app.sonic.probe);
    assert_eq!(app.sonic.empty, SonicEmpty::ScanPending);
    assert!(
        app.sonic.note.as_deref().unwrap_or("").contains("hasn't analyzed"),
        "got: {:?}",
        app.sonic.note
    );

    // And the flag gone: the feature was switched off under us.
    app.sonic.probe = true;
    app.apply_event(Event::DiscoveryProbe { available: false, taste: false });
    assert_eq!(app.sonic.empty, SonicEmpty::TurnedOff);
    assert!(
        app.sonic.note.as_deref().unwrap_or("").contains("switched off"),
        "got: {:?}",
        app.sonic.note
    );

    // A probe nobody is waiting for changes nothing.
    let note = app.sonic.note.clone();
    app.apply_event(Event::DiscoveryProbe { available: true, taste: false });
    assert_eq!(app.sonic.note, note, "an unasked probe is ignored");
}

#[test]
fn the_listing_verbs_play_queue_and_shuffle_once() {
    // The browser bar's three verbs (contract: browser-top-bar 10–12).
    let mut app = connected_app();
    browsing(&mut app, &["one", "two", "three"], 0);

    let effects = app.play_listing(false);
    assert!(!effects.is_empty(), "play starts the engine");
    assert_eq!(
        app.queue.items.iter().map(|t| t.filepath.as_str()).collect::<Vec<_>>(),
        vec!["one", "two", "three"],
        "play keeps the listing's order"
    );

    // Queue all appends and says how many; already playing, so no restart.
    let effects = app.queue_listing();
    assert!(effects.is_empty(), "already playing — nothing restarts");
    assert_eq!(app.queue.items.len(), 6, "the listing was appended");
    assert!(
        app.message.as_ref().is_some_and(|m| m.text.contains("queued 3")),
        "got: {:?}",
        app.message
    );

    // Shuffle reorders ONCE — the record's semantic: the mode is not
    // touched, and the same songs are all still there.
    fastrand::seed(7);
    let shuffled_mode_before = app.queue.shuffle;
    app.play_listing(true);
    assert_eq!(app.queue.shuffle, shuffled_mode_before, "the shuffle MODE is untouched");
    let mut played: Vec<_> = app.queue.items.iter().map(|t| t.filepath.clone()).collect();
    played.sort();
    assert_eq!(played, vec!["one", "three", "two"], "a permutation, nothing lost");
}

#[test]
fn a_playlist_change_reasks_an_open_playlists_view() {
    // Create, rename and delete are silent — the row changing is the
    // confirmation — but a Playlists view on screen is looking at a list
    // that just changed, so it re-asks. Anywhere else: nothing.
    let mut app = connected_app();
    app.open_library_node(LibraryNode::Playlists, true);
    let effects = app.apply_event(Event::PlaylistCreated);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            Effect::Api(ApiCmd::Library { node: LibraryNode::Playlists, .. })
        )),
        "the open view re-asks: {effects:?}"
    );
    assert!(app.message.is_none(), "the new row is the confirmation, not a toast");

    app.open_library_node(LibraryNode::Albums(crate::api::types::MoodFilter::NONE), true);
    let effects = app.apply_event(Event::PlaylistDeleted);
    assert!(effects.is_empty(), "no refresh for a view not on screen: {effects:?}");
}

#[test]
fn the_artists_and_genres_lists_are_kept_for_the_session_and_seat_a_return() {
    // Performance audit #99: the two root lists change only with a
    // rescan; once answered, opening the room again seats the session's
    // copy — a fresh drill, no request — and a new server forgets them.
    use crate::api::types::Genre;
    let asks = |effects: &[Effect], node: LibraryNode| {
        effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::Library { node: n, .. }) if *n == node))
    };
    let mut app = connected_app();
    let effects = app.open_library_node(LibraryNode::Artists(crate::api::types::MoodFilter::NONE), true);
    assert!(asks(&effects, LibraryNode::Artists(crate::api::types::MoodFilter::NONE)), "the first opening asks");
    let generation = app.session_gen();
    app.apply_event(Event::Library {
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        dest: Tab::Library,
        data: LibraryData::Artists(vec!["Air".into(), "Bonobo".into()]),
        generation,
    });
    app.library.state.select(Some(2));
    app.handle_action(Action::Activate); // down into Bonobo
    assert!(matches!(app.library_stack.here(), LibraryNode::Artist(_)));

    let effects = app.open_library_node(LibraryNode::Artists(crate::api::types::MoodFilter::NONE), true);
    assert!(effects.is_empty(), "a return asks nothing: {effects:?}");
    assert!(matches!(app.library_stack.here(), LibraryNode::Artists(_)), "at the root again");
    assert!(app.library.trail.is_empty() && !app.library.loading);
    assert_eq!(app.library.entries.iter().map(Entry::label).collect::<Vec<_>>(), ["..", "Air", "Bonobo"]);

    let effects = app.open_library_node(LibraryNode::Genres(GenreSource::Tag), true);
    assert!(asks(&effects, LibraryNode::Genres(GenreSource::Tag)));
    app.apply_event(Event::Library {
        node: LibraryNode::Genres(GenreSource::Tag),
        dest: Tab::Library,
        data: LibraryData::Genres(GenreList {
            genres: vec![Genre { name: "Dub".into(), track_count: Some(3) }],
            ..GenreList::default()
        }),
        generation,
    });
    assert!(app.open_library_node(LibraryNode::Genres(GenreSource::Tag), true).is_empty());
    // The copy is of the kind it was asked for; another kind asks.
    assert!(asks(
        &app.open_library_node(LibraryNode::Genres(GenreSource::Model), true),
        LibraryNode::Genres(GenreSource::Model)
    ));
    let recent = LibraryNode::Recent(crate::api::types::MoodFilter::NONE);
    assert!(asks(&app.open_library_node(recent.clone(), true), recent), "recent means now");

    // Forgotten on request (the GUI's second choice of the room), and with
    // the server.
    app.forget_root_list(&LibraryNode::Genres(GenreSource::Tag));
    assert!(asks(
        &app.open_library_node(LibraryNode::Genres(GenreSource::Tag), true),
        LibraryNode::Genres(GenreSource::Tag)
    ));
    app.shed_server_state();
    assert!(app.artists.is_none() && app.genre_list.is_none());
    assert!(asks(&app.open_library_node(LibraryNode::Artists(crate::api::types::MoodFilter::NONE), true), LibraryNode::Artists(crate::api::types::MoodFilter::NONE)));

    // And with the account (the review's note): a reconnect as the same
    // user, or one that names none, keeps them; another user on the same
    // server may see other libraries, and forgets them.
    let connected = |username: Option<&str>| Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: username.map(str::to_string),
        token: None,
        ping: Box::default(),
    };
    app.apply_event(connected(Some("alice")));
    app.artists = Some(vec!["Air".into()]);
    app.genre_list = Some((GenreSource::Tag, GenreList::default()));
    app.apply_event(connected(Some("alice")));
    app.apply_event(connected(None));
    assert!(app.artists.is_some() && app.genre_list.is_some(), "the same account keeps its lists");
    app.apply_event(connected(Some("bob")));
    assert!(app.artists.is_none() && app.genre_list.is_none(), "another account's are not its own");
    assert!(asks(&app.open_library_node(LibraryNode::Artists(crate::api::types::MoodFilter::NONE), true), LibraryNode::Artists(crate::api::types::MoodFilter::NONE)));
}

#[test]
fn a_random_pick_lands_on_the_side_that_asked() {
    let mut app = connected_app();
    let generation = app.session_gen();
    app.apply_event(Event::SonicRandom {
        side: SonicSide::End,
        generation,
        track: Some(Box::new(track("lib/lucky.mp3"))),
    });
    assert_eq!(
        app.sonic.end.as_ref().map(|t| t.filepath.as_str()),
        Some("lib/lucky.mp3"),
        "the pick filled the end that asked"
    );

    // An empty library answers with words, not silence.
    app.apply_event(Event::SonicRandom { side: SonicSide::Start, generation, track: None });
    assert!(app.sonic.start.is_none());
    assert!(
        app.message.as_ref().is_some_and(|m| m.text.contains("couldn't fetch")),
        "got: {:?}",
        app.message
    );
}

/// A random song was asked of the server that was left. It filled an end of
/// the next one's path as it came, threw away the path that was up there and
/// let go of a pick that was armed. Where it failed, that was said over the
/// next one. One of its own lands.
#[test]
fn a_random_song_of_the_server_left_changes_no_path_of_the_next_ones() {
    let mut app = connected_app();
    let left = app.session_gen();
    app.adopt_server(office_session(), None);
    app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
    app.sonic.set_side(SonicSide::Start, Some(track("a")));
    app.sonic.set_side(SonicSide::End, Some(track("b")));
    app.build_sonic_path();
    app.apply_event(Event::Journey {
        start: "a".into(),
        end: "b".into(),
        length: app.sonic.length,
        stops: vec![stop("a", 0.0), stop("b", 1.0)],
        note: None,
        issue: crate::tui::worker::JourneyIssue::None,
    });
    app.arm_capture(Capture::Sonic(SonicSide::Start));
    app.message = None;
    let lucky = |generation: u64| Event::SonicRandom {
        side: SonicSide::End,
        generation,
        track: Some(Box::new(track("lib/lucky.mp3"))),
    };
    let none = Event::SonicRandom { side: SonicSide::End, generation: left, track: None };
    let failed = came_to_nothing(ApiCmd::SonicRandom { side: SonicSide::End, generation: left });
    for late in [lucky(left), none, failed] {
        let what = format!("{late:?}");
        app.apply_event(late);
        assert_eq!(app.sonic.end.as_ref().map(|t| t.filepath.as_str()), Some("b"), "{what}");
        assert_eq!((app.sonic.view, app.sonic.stops.len()), (SonicView::Results, 2), "{what}");
        assert_eq!(app.capture, Some(Capture::Sonic(SonicSide::Start)), "{what}");
        assert!(app.message.is_none(), "{what}: {:?}", app.message);
    }
    app.apply_event(lucky(app.session_gen()));
    assert_eq!(app.sonic.end.as_ref().map(|t| t.filepath.as_str()), Some("lib/lucky.mp3"));
}

#[test]
fn changing_the_length_asks_for_a_different_arc() {
    // The stops aren't a list to trim — a shorter path is a different set
    // of waypoints, so it has to be replotted. Sliding the length does not
    // ask on its own, though: that would be a request per keystroke.
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("mid", 0.5), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });
    assert!(!app.sonic.pending);

    on_sonic_row(&mut app, SonicRow::Length);
    assert!(app.handle_action(Action::Activate).is_empty(), "a slide is not a request");
    assert_eq!(app.sonic.length, 15);

    on_sonic_row(&mut app, SonicRow::Regenerate);
    let effects = app.handle_action(Action::Activate);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Api(ApiCmd::Journey { length: 15, .. })]
    ));
    assert!(app.sonic.pending, "waiting on the new arc");

    // And it stops at the ends the server accepts rather than asking for
    // a length it would reject.
    on_sonic_row(&mut app, SonicRow::Length);
    for _ in 0..40 {
        app.handle_action(Action::Back);
    }
    assert_eq!(app.sonic.length, 4);
    assert!(app.handle_action(Action::Back).is_empty(), "nothing left to move");
}

#[test]
fn playing_a_sonic_path_replaces_the_queue_and_starts_it() {
    let mut app = connected_app();
    app.replace_queue(vec![track("old")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "old".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("mid", 0.5), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });

    on_sonic_row(&mut app, SonicRow::Play);
    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        app.queue.items.iter().map(|t| t.filepath.as_str()).collect::<Vec<_>>(),
        vec!["from", "mid", "to"],
        "the path is the queue, in order"
    );
    assert_eq!(app.queue.current, Some(0));
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    // The path stays on screen — it is a place, not a modal that spends
    // itself the moment it is used.
    assert_eq!(app.tab, Tab::SonicPath);
    assert_eq!(app.sonic.stops.len(), 3);
}

#[test]
fn queueing_a_sonic_path_adds_to_what_is_already_there() {
    let mut app = connected_app();
    app.replace_queue(vec![track("old")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "old".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });

    on_sonic_row(&mut app, SonicRow::QueueAll);
    app.handle_action(Action::Activate);
    assert_eq!(
        app.queue.items.iter().map(|t| t.filepath.as_str()).collect::<Vec<_>>(),
        vec!["old", "from", "to"],
        "onto the end, not over the top"
    );
    assert_eq!(app.queue.current, Some(0), "and what was playing goes on playing");
}

#[test]
fn a_stop_row_is_an_ordinary_track_row() {
    // The whole reason the stops are Entry::Track: `a` queues one, and
    // Enter plays the path from there — no new keys, no new rules.
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("mid", 0.5), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });

    let mid = app
        .sonic_pane
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Track { track, .. } if track.filepath == "mid"))
        .expect("the stops are track rows");
    app.sonic_pane.state.select(Some(mid));
    app.handle_action(Action::AddToQueue);
    assert_eq!(app.queue.items.last().unwrap().filepath, "mid");

    let effects = app.handle_action(Action::Activate);
    assert_eq!(
        app.queue.items.iter().map(|t| t.filepath.as_str()).collect::<Vec<_>>(),
        vec!["from", "mid", "to"],
        "Enter takes the whole path and starts where the cursor is"
    );
    assert_eq!(app.queue.current, Some(1));
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
}

#[test]
fn picking_a_song_from_the_library_fills_the_end_that_asked() {
    // The webapp's capture flow: arm a field, go and click a song
    // anywhere, and it lands in the field instead of the queue.
    let mut app = connected_app();
    browsing(&mut app, &["chosen"], 0);
    app.select_tab(sonic_tab(&app));

    on_sonic_row(&mut app, SonicRow::End(SonicSide::End));
    app.handle_action(Action::Activate); // into the End song's menu
    on_sonic_row(&mut app, SonicRow::PickFromLibrary);
    app.handle_action(Action::Activate);

    assert_eq!(app.capture, Some(Capture::Sonic(SonicSide::End)));
    assert_eq!(app.tab, Tab::Files, "and it puts you where the songs are");

    // Enter on a track now fills the field rather than playing it.
    let effects = app.handle_action(Action::Activate);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))),
        "an armed pick does not start playback"
    );
    assert!(app.queue.items.is_empty(), "nor queue anything");
    assert_eq!(app.sonic.end.as_ref().unwrap().filepath, "chosen");
    assert_eq!(app.capture, None, "one row, then it disarms");
    assert_eq!(app.tab, Tab::SonicPath, "and hands you back to the panel");
}

#[test]
fn an_armed_pick_is_called_off_by_escape() {
    let mut app = connected_app();
    browsing(&mut app, &["a"], 0);
    app.select_tab(sonic_tab(&app));
    on_sonic_row(&mut app, SonicRow::End(SonicSide::Start));
    app.handle_action(Action::Activate);
    on_sonic_row(&mut app, SonicRow::PickFromLibrary);
    app.handle_action(Action::Activate);
    assert_eq!(app.capture, Some(Capture::Sonic(SonicSide::Start)));

    app.handle_action(Action::Cancel);
    assert_eq!(app.capture, None);
    assert_eq!(app.tab, Tab::SonicPath, "back where the arming was asked for");

    // And Enter means play again.
    app.select_tab(0);
    let effects = app.handle_action(Action::Activate);
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
}

#[test]
fn use_playing_song_takes_what_is_on_the_speakers() {
    let mut app = connected_app();
    app.replace_queue(vec![track("sounding")]);
    app.play_index(0);
    app.select_tab(sonic_tab(&app));

    on_sonic_row(&mut app, SonicRow::End(SonicSide::End));
    app.handle_action(Action::Activate);
    on_sonic_row(&mut app, SonicRow::UsePlaying);
    app.handle_action(Action::Activate);
    assert_eq!(app.sonic.end.as_ref().unwrap().filepath, "sounding");
    assert_eq!(app.capture, None, "nothing was armed — it was already in hand");
}

#[test]
fn clearing_an_end_puts_the_row_back_to_not_set() {
    let mut app = connected_app();
    app.select_tab(sonic_tab(&app));
    app.sonic.set_side(SonicSide::Start, Some(track("a")));

    on_sonic_row(&mut app, SonicRow::End(SonicSide::Start));
    app.handle_action(Action::Activate);
    on_sonic_row(&mut app, SonicRow::Clear);
    app.handle_action(Action::Activate);
    assert!(app.sonic.start.is_none());
    assert!(matches!(app.sonic_stack.here(), SonicNode::Root), "and it comes back out");
}

#[test]
fn saving_a_path_as_a_playlist_asks_for_a_name_first() {
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("mid", 0.5), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });

    on_sonic_row(&mut app, SonicRow::SavePlaylist);
    assert!(app.handle_action(Action::Activate).is_empty(), "nothing is written yet");
    assert!(app.sonic_playlist_name.is_some(), "the prompt is up");

    // Whatever was suggested is replaced by what gets typed.
    for _ in 0..80 {
        app.handle_action(Action::Backspace);
    }
    for c in "Night drive".chars() {
        app.handle_action(Action::Input(c));
    }
    let effects = app.handle_action(Action::Submit);
    assert_eq!(
        effects,
        vec![Effect::Api(ApiCmd::SavePlaylist {
            name: "Night drive".into(),
            files: vec!["from".into(), "mid".into(), "to".into()],
        })]
    );
    assert!(app.sonic_playlist_name.is_none(), "and the prompt closes");

    app.apply_event(Event::PlaylistSaved { name: "Night drive".into(), count: 3 });
    assert!(app.message.as_ref().unwrap().text.contains("Night drive"));
}

#[test]
fn the_path_says_what_it_is_doing_and_why_it_came_back_empty() {
    // A results view with no stops under the controls and no word about
    // why is the one state this tab must never be in.
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);

    let status = |app: &App| {
        app.sonic_pane.entries.iter().find_map(|e| match e {
            Entry::Sonic { label, row: SonicRow::Status, .. } => Some(label.clone()),
            _ => None,
        })
    };
    assert!(status(&app).unwrap().contains("plotting"), "the wait is visible");

    // The server's own explanation outranks ours: it names the end that is
    // holding things up, which "no path found" would throw away.
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: Vec::new(),
        note: Some("the destination hasn't been analysed yet".into()),
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });
    assert_eq!(status(&app).as_deref(), Some("the destination hasn't been analysed yet"));

    // And with no explanation, an empty answer still gets one.
    app.sonic.note = None;
    app.refresh_sonic_rows();
    assert!(status(&app).unwrap().contains("no path found"));

    // Enter on it does nothing rather than something invented.
    let at = app
        .sonic_pane
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Sonic { row: SonicRow::Status, .. }))
        .unwrap();
    app.sonic_pane.state.select(Some(at));
    assert!(app.handle_action(Action::Activate).is_empty());

    // A failure nothing will answer must not leave the tab plotting forever.
    on_sonic_row(&mut app, SonicRow::Regenerate);
    app.handle_action(Action::Activate);
    assert!(app.sonic.pending);
    let road = ApiCmd::Journey { start: "from".into(), end: "to".into(), length: app.sonic.length };
    app.apply_event(came_to_nothing(road));
    assert!(!app.sonic.pending);
    assert!(!status(&app).unwrap().contains("plotting"));
}

#[test]
fn start_over_clears_both_ends_and_the_path() {
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("from", 0.0), stop("to", 1.0)],
        note: None,
        length: app.sonic.length, issue: crate::tui::worker::JourneyIssue::None
    });

    on_sonic_row(&mut app, SonicRow::StartOver);
    app.handle_action(Action::Activate);
    assert_eq!(app.sonic.view, SonicView::Setup);
    assert!(app.sonic.start.is_none() && app.sonic.end.is_none());
    assert!(app.sonic.stops.is_empty());
    assert_eq!(app.sonic.length, 14, "back to the default length too");
}

#[test]
fn search_replies_that_pass_each_other_cannot_swap_the_results() {
    // Reads answer on their own threads now, so the reply for an old
    // search can land after the reply for the current one. Only the
    // query last submitted is still wanted.
    let mut app = connected_app();
    app.select_tab(2);
    for c in "one".chars() {
        app.handle_action(Action::Input(c));
    }
    app.handle_action(Action::Submit);
    app.handle_action(Action::StartSearch);
    for _ in 0.."one".len() {
        app.handle_action(Action::Backspace);
    }
    for c in "two".chars() {
        app.handle_action(Action::Input(c));
    }
    app.handle_action(Action::Submit);

    let stale = app.apply_event(Event::SearchResults {
        generation: app.session_gen(),
        query: "one".into(),
        results: Box::default(),
    });
    assert!(stale.is_empty());
    assert_eq!(app.search_summary, None, "the overtaken search says nothing");

    app.apply_event(Event::SearchResults {
        generation: app.session_gen(),
        query: "two".into(),
        results: Box::default(),
    });
    assert_eq!(app.search_summary.as_deref(), Some("0 matches"), "the current one lands");
}

// ── One search's rows, count and words ──────────────────────────────────────

/// `words` typed into Search's box in place of what stood there.
fn typed_search(app: &mut App, words: &str) {
    app.handle_action(Action::StartSearch);
    while !app.query.is_empty() {
        app.handle_action(Action::Backspace);
    }
    for c in words.chars() {
        app.handle_action(Action::Input(c));
    }
}

/// `words` searched from the box: what the App asks.
fn searched(app: &mut App, words: &str) -> Vec<Effect> {
    typed_search(app, words);
    app.handle_action(Action::Submit)
}

/// `words`' answer lands: an artist, and the titles named.
fn land_search(app: &mut App, words: &str, titles: &[&str]) {
    use crate::api::types::{SearchGroup, SearchTrack};
    let hit = |title: &&str| SearchTrack {
        name: format!("Vela - {title}"),
        filepath: format!("lib/{title}.mp3"),
        metadata: TrackMetadata { title: Some(title.to_string()), artist: Some("Vela".into()), ..Default::default() },
        ..Default::default()
    };
    let results = SearchResults {
        artists: vec![SearchGroup { name: "Vela".into(), ..Default::default() }],
        title: titles.iter().map(hit).collect(),
        ..Default::default()
    };
    app.apply_event(Event::SearchResults { generation: app.session_gen(), query: words.into(), results: Box::new(results) });
}

/// The failure of ask `seq`, which was for `words`.
fn search_failed(app: &App, words: &str, seq: u64) -> Event {
    Event::SearchFailed { query: words.into(), seq, generation: app.session_gen(), why: "could not reach server".into() }
}

/// `words`' search comes to nothing, by the newest ask's number.
fn fail_search(app: &mut App, words: &str) {
    app.apply_event(search_failed(app, words, app.search_seq));
}

/// The open class: the second row of the menu `land_search` makes.
fn open_titles(app: &mut App) {
    app.handle_action(Action::Down);
    app.handle_action(Action::Activate);
    assert_eq!(app.search_node(), &SearchNode::Class(SearchClass::Titles));
}

/// The ask a search has just made.
fn search_ask(app: &App, words: &str) -> Vec<Effect> {
    vec![Effect::Api(ApiCmd::Search { query: words.into(), seq: app.search_seq, generation: app.session_gen() })]
}

/// A search took the place of the last one in the box at once, and in the
/// list only when its reply landed: the old rows and the old count stood
/// under the new words, and Back, whose way out had gone with the stack, did
/// nothing to them. A slow server left that for seconds, and a failed search
/// for good.
#[test]
fn a_search_empties_the_last_ones_rows_count_and_hits_as_it_is_asked() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    land_search(&mut app, "moon", &["Moonstruck", "Moon Bridge"]);
    open_titles(&mut app);
    assert_eq!(labels(&app), vec!["..", "Vela - Moonstruck", "Vela - Moon Bridge"]);

    assert_eq!(searched(&mut app, "light"), search_ask(&app, "light"));
    assert!(app.search.entries.is_empty(), "the last search's rows: {:?}", labels(&app));
    assert_eq!((app.search_summary.as_deref(), app.search_hits.is_some()), (None, false), "its count and its hits");
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Out, true));
    // Nothing to go back to: it answers nothing the box says.
    assert!(app.handle_action(Action::Back).is_empty());
    assert!(app.search.entries.is_empty() && app.search.loading && app.search_node() == &SearchNode::Root);

    land_search(&mut app, "light", &["Light Years"]);
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Landed, false));
    assert_eq!((labels(&app), app.search_summary.as_deref()), (vec!["Artists", "Titles"], Some("2 matches")));
    open_titles(&mut app);
    app.handle_action(Action::Back);
    assert_eq!(labels(&app), vec!["Artists", "Titles"], "and out of a class by Back");
}

/// Enter pressed again on a slow server asked the same words again, and the
/// second answer, landing after the first had been opened, put the user back
/// at the menu out of the class he was reading.
#[test]
fn the_same_words_are_asked_once_while_they_are_out_and_land_once() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    assert!(searched(&mut app, " moon ").is_empty(), "already out");
    assert_eq!((app.search_phase(), app.editing_query, app.query.as_str()), (SearchPhase::Out, false, "moon"));
    // Words asked between two asks of the same ones: two answers to them.
    searched(&mut app, "light");
    assert_eq!(searched(&mut app, "moon"), search_ask(&app, "moon"));
    land_search(&mut app, "moon", &["Moonstruck"]);
    open_titles(&mut app);
    land_search(&mut app, "moon", &["Moonstruck"]);
    assert_eq!(app.search_node(), &SearchNode::Class(SearchClass::Titles), "the open class stands");
    assert_eq!(app.search.trail.len(), 1, "and the way out of it");
    // Landed, the same words are a new search: the library may have changed.
    assert_eq!(searched(&mut app, "moon"), search_ask(&app, "moon"));
}

/// A failed search was an error like any other: its wait went out only
/// because every pane's did, the last search's rows stood under its words,
/// and nothing could tell a shell that it had failed.
#[test]
fn a_search_that_fails_says_why_keeps_its_words_and_gives_way_to_the_next() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    land_search(&mut app, "moon", &["Moonstruck"]);
    searched(&mut app, "light");
    // Files is waiting too, on an ask of its own.
    app.files.loading = true;
    fail_search(&mut app, "light");
    assert!(app.search.entries.is_empty() && app.search_hits.is_none(), "moon's hits are not light's");
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Failed, false));
    assert!(app.files.loading, "another pane's wait is its own");
    let said = app.message.as_ref().map(|m| (m.text.as_str(), m.kind));
    assert_eq!(said, Some(("could not reach server", MessageKind::Error)));
    assert_eq!((app.query.as_str(), app.searched()), ("light", Some("light")));
    // Enter on the same words asks them again.
    assert_eq!(searched(&mut app, "light"), search_ask(&app, "light"));
    land_search(&mut app, "light", &["Light Years"]);
    assert_eq!((app.search_phase(), labels(&app)), (SearchPhase::Landed, vec!["Artists", "Titles"]));
}

/// Replies pass each other, failures too. One of a search no longer waited
/// for says nothing: not of other words, not of another server, and not once
/// the same words have landed.
#[test]
fn a_failure_of_a_search_no_longer_wanted_is_dropped() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    let (left, first) = (app.session_gen(), app.search_seq);
    searched(&mut app, "light");
    let note = app.message.as_ref().map(|m| m.text.clone());
    app.apply_event(search_failed(&app, "moon", first));
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Out, true), "light is still out");
    assert_eq!(app.message.as_ref().map(|m| m.text.clone()), note, "and the note is still light's");
    land_search(&mut app, "light", &["Light Years"]);
    fail_search(&mut app, "light");
    assert_eq!((app.search_phase(), app.message.is_none()), (SearchPhase::Landed, true), "a second ask's failure, its first landed");

    app.shed_server_state();
    searched(&mut app, "light");
    app.apply_event(Event::SearchFailed { query: "light".into(), seq: app.search_seq, generation: left, why: "gone".into() });
    assert_eq!(app.search_phase(), SearchPhase::Out, "the old server's failure is not the new one's");
}

/// Moon, light, moon, and the first moon fails: told by its words alone it was
/// taken for the third's, and the room said that the search had failed with
/// its answer on its way. A failure is the newest ask's or nobody's. An answer
/// is good whichever ask it is of, also after the newest was called failed.
#[test]
fn a_failure_of_an_older_ask_of_the_same_words_leaves_the_newest_out() {
    for newest_fails in [false, true] {
        let mut app = connected_app();
        searched(&mut app, "moon");
        let first = app.search_seq;
        searched(&mut app, "light");
        searched(&mut app, "moon");
        let note = app.message.as_ref().map(|m| m.text.clone());
        app.apply_event(search_failed(&app, "moon", first));
        assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Out, true), "the third is still out");
        assert_eq!(app.message.as_ref().map(|m| m.text.clone()), note, "and the note is its own");
        if newest_fails {
            fail_search(&mut app, "moon");
            assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Failed, false));
        }
        land_search(&mut app, "moon", &["Moonstruck"]);
        assert_eq!((app.search_phase(), labels(&app)), (SearchPhase::Landed, vec!["Artists", "Titles"]));
    }
}

/// Any pane's error put out every pane's wait. With the list emptied as a
/// search is asked, that left the classic player saying "type a query and
/// press Enter" over a search still on its way.
#[test]
fn another_panes_failure_leaves_a_search_out_and_its_spinner_turning() {
    let mut app = connected_app();
    open_the_albums(&mut app);
    searched(&mut app, "moon");
    app.apply_event(library_failed(&app));
    assert!(!app.library.loading);
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Out, true));
    land_search(&mut app, "moon", &["Moonstruck"]);
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Landed, false));
    // Landed, the pane's wait is a drill's, and ends with that one's.
    app.handle_action(Action::Activate);
    app.handle_action(Action::Activate);
    assert!(app.search.loading, "an artist on his way");
    app.apply_event(Event::Error("couldn't rename Road: gone".into()));
    assert!(app.search.loading, "still on the way");
    app.apply_event(found_artist_failed(&app));
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Landed, false));
}

/// Signed in without an account over a saved token the server had refused:
/// its reads carry none, so a 401 names none, and is the session's all the
/// same. Taken for another's, no sign-in would be offered and the folder
/// waited for would never come.
#[test]
fn a_401_that_names_no_token_is_the_sessions() {
    let mut app = connected_app();
    app.session.token = Some("saved".into());
    assert_eq!(form_after(&mut app, Event::Unauthorized { token: None }).as_deref(), Some("http://host:3000"));
    assert!(!app.connected);
}

/// A 401 is the session's, and names no ask: whatever was out is over with
/// it. A search left out for good would say "searching" until another one.
#[test]
fn a_session_gone_bad_ends_a_search_that_was_out_and_leaves_one_that_landed() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    app.apply_event(refused(&app));
    assert_eq!((app.search_phase(), app.search.loading, app.searched()), (SearchPhase::Failed, false, Some("moon")));
    // Its own answer, were it only another ask's 401: still the one wanted.
    land_search(&mut app, "moon", &["Moonstruck"]);
    app.apply_event(refused(&app));
    assert_eq!((app.search_phase(), app.search_hits.is_some()), (SearchPhase::Landed, true));
}

/// Esc ended the typing and kept the text, so "light", never searched, stood
/// over moon's rows and moon's count.
#[test]
fn esc_puts_back_the_words_last_searched_and_keeps_what_was_typed_where_nothing_was() {
    let mut app = connected_app();
    typed_search(&mut app, "light");
    app.handle_action(Action::Cancel);
    assert_eq!((app.editing_query, app.query.as_str(), app.search_phase()), (false, "light", SearchPhase::Never));
    searched(&mut app, "moon");
    typed_search(&mut app, "light");
    app.handle_action(Action::Cancel);
    assert_eq!((app.editing_query, app.query.as_str()), (false, "moon"), "while it is out");
    land_search(&mut app, "moon", &["Moonstruck"]);
    typed_search(&mut app, "light");
    assert_eq!((app.query.as_str(), app.searched()), ("light", Some("moon")), "the rows are still moon's");
    app.handle_action(Action::Cancel);
    assert_eq!((app.editing_query, app.query.as_str()), (false, "moon"), "and once it landed");
    assert_eq!((labels(&app), app.search_phase()), (vec!["Artists", "Titles"], SearchPhase::Landed));
}

/// Enter on a blank box is an Esc: it asked nothing before either, but left
/// the box blank over the last search's rows.
#[test]
fn a_blank_enter_asks_nothing_and_puts_the_words_searched_back() {
    let mut app = connected_app();
    assert!(searched(&mut app, "   ").is_empty());
    assert_eq!((app.editing_query, app.query.as_str(), app.search_phase()), (false, "", SearchPhase::Never), "spaces are no words");
    searched(&mut app, "moon");
    land_search(&mut app, "moon", &["Moonstruck"]);
    for blank in ["", "  "] {
        assert!(searched(&mut app, blank).is_empty());
        assert_eq!((app.editing_query, app.query.as_str(), app.search_phase()), (false, "moon", SearchPhase::Landed), "{blank:?}");
        assert_eq!(labels(&app), vec!["Artists", "Titles"], "{blank:?}");
    }
}

/// The server refuses a query of more than 512 UTF-16 units whole, and a
/// paste brings up to 4096 characters. The box says what was asked: its
/// spaces stayed, and so did the words never sent.
#[test]
fn a_query_is_asked_trimmed_and_cut_to_what_a_server_takes() {
    let mut app = connected_app();
    assert_eq!(searched(&mut app, "  moon river  "), search_ask(&app, "moon river"));
    assert_eq!(app.query, "moon river");
    // A character of two units that would end on the 513th goes whole.
    let long = format!("{}\u{1F319}\u{1F319}", "a".repeat(511));
    assert_eq!(searched(&mut app, &long), search_ask(&app, &"a".repeat(511)));
    assert_eq!(app.query.encode_utf16().count(), 511);
    let fits = format!("{}\u{1F319}", "a".repeat(510));
    assert_eq!(searched(&mut app, &fits), search_ask(&app, &fits), "512 exactly is taken");
    // Units, not bytes: these are three bytes and one unit each.
    let kana = "\u{3042}".repeat(512);
    assert_eq!(searched(&mut app, &kana), search_ask(&app, &kana));
    // Cut at a space, it is trimmed again, and is what the reply answers.
    let spaced = format!("{} {}", "b".repeat(511), "c".repeat(20));
    assert_eq!(searched(&mut app, &spaced), search_ask(&app, &"b".repeat(511)));
    land_search(&mut app, &"b".repeat(511), &["Long"]);
    assert_eq!(app.search_phase(), SearchPhase::Landed);
}

/// A server let go kept "2 matches" under an empty box, the place in its
/// hits and an open box, with the next server's keys going into it unseen.
#[test]
fn a_session_let_go_takes_searchs_count_its_place_and_an_open_box() {
    let mut app = connected_app();
    searched(&mut app, "moon");
    land_search(&mut app, "moon", &["Moonstruck"]);
    open_titles(&mut app);
    typed_search(&mut app, "light");
    app.shed_server_state();
    assert_eq!((app.search_summary.as_deref(), app.search_hits.is_some()), (None, false));
    assert_eq!((app.search_node(), app.search.trail.len()), (&SearchNode::Root, 0), "the place in its hits");
    assert_eq!((app.editing_query, app.query.as_str(), app.searched()), (false, "", None), "the box, shut and empty");
    assert_eq!(app.search_phase(), SearchPhase::Never);
    assert!(app.handle_action(Action::Back).is_empty() && app.search.entries.is_empty(), "nothing of it to walk");
    // And one that was out is not waited for.
    searched(&mut app, "moon");
    app.shed_server_state();
    assert_eq!((app.search_phase(), app.search.loading), (SearchPhase::Never, false));
}

/// The note while a search is out was English in every language, with the
/// words in a programmer's quotes: a backslash showed twice.
#[test]
fn the_note_while_a_search_is_out_quotes_the_words_as_they_are() {
    let _en = english();
    let mut app = connected_app();
    searched(&mut app, r#"AC\DC "live""#);
    assert_eq!(app.message.as_ref().unwrap().text, r#"searching for “AC\DC "live"”…"#);
    land_search(&mut app, r#"AC\DC "live""#, &["Live"]);
    assert!(app.message.is_none(), "and goes when it lands");
}

#[test]
fn a_path_reply_for_a_length_since_changed_keeps_waiting() {
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    let first = app.sonic.length;
    // Ask for a longer one before the first reply lands.
    on_sonic_row(&mut app, SonicRow::Length);
    app.handle_action(Action::Activate);
    on_sonic_row(&mut app, SonicRow::Regenerate);
    app.handle_action(Action::Activate);

    // The reply to the original length answers a request nobody is
    // tracking any more: the stops stay empty and the tab keeps waiting.
    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("stale", 0.0)],
        note: None,
        length: first, issue: crate::tui::worker::JourneyIssue::None
    });
    assert!(app.sonic.stops.is_empty(), "an arc of the wrong length is not this arc");
    assert!(app.sonic.pending, "still waiting on the length actually asked for");

    app.apply_event(Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: vec![stop("fresh", 0.0)],
        note: None,
        length: first + 1, issue: crate::tui::worker::JourneyIssue::None
    });
    assert_eq!(app.sonic.stops.len(), 1);
    assert!(!app.sonic.pending);
}

#[test]
fn drilling_out_of_search_lights_the_search_tab_spinner() {
    // The destination now travels with the command, so note_pending can't
    // forget a case: the old SearchDrill command wasn't in its table at
    // all, and this spinner never lit.
    let mut app = connected_app();
    app.select_tab(2);
    app.search_submitted = Some("moon".into());
    app.apply_event(Event::SearchResults {
        generation: app.session_gen(),
        query: "moon".into(),
        results: Box::new(crate::api::types::SearchResults {
            artists: vec![crate::api::types::SearchGroup {
                name: "Moon Hooch".into(),
                album_art_file: None,
                ..Default::default()
            }],
            ..Default::default()
        }),
    });
    app.handle_action(Action::Activate); // into the Artists class
    app.handle_action(Action::Activate); // into the artist — a request
    assert!(app.search.loading, "the tab that asked is the tab that spins");
}

#[test]
fn a_path_reply_that_arrives_after_start_over_is_dropped() {
    let mut app = connected_app();
    app.replace_queue(vec![track("from")]);
    app.play_index(0);
    browsing(&mut app, &["to"], 0);
    plot_to_highlighted(&mut app);
    app.reset_sonic_path();

    app.apply_event(Event::Journey { start: "from".into(), end: "to".into(), stops: vec![stop("late", 0.0)], note: None, length: 14, issue: crate::tui::worker::JourneyIssue::None });
    assert!(app.sonic.stops.is_empty(), "a path nobody is waiting for is not drawn");
    assert_eq!(app.queue.items.len(), 1, "and nothing is queued behind the user's back");
}

#[test]
fn jumping_to_what_is_playing_goes_to_the_queue() {
    // Browsing takes you a long way from the music — several tabs and two
    // drill-downs — so one key has to lead back.
    let mut app = connected_app();
    let named = Track {
        filepath: "b".into(),
        metadata: TrackMetadata {
            artist: Some("Band".into()),
            title: Some("Song".into()),
            ..Default::default()
        },
    };
    app.replace_queue(vec![track("a"), named, track("c")]);
    app.play_index(1);
    // Wander off.
    app.focus = Focus::Browser;
    app.queue.state.select(Some(0));

    // Moving the cursor is all it does — nothing about playback changes.
    // (It can still carry a waveform prefetch, the way any dispatch can:
    // that rides the funnel rather than belonging to this action.)
    let effects = app.handle_action(Action::JumpToPlaying);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(_))), "{effects:?}");
    assert_eq!(app.focus, Focus::Queue);
    assert_eq!(app.queue.state.selected(), Some(1), "the playing row, not the first");
    assert!(app.message.as_ref().unwrap().text.contains("Band - Song"));
}

#[test]
fn jumping_with_nothing_playing_says_so() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    assert!(app.handle_action(Action::JumpToPlaying).is_empty());
    assert_eq!(app.focus, Focus::Browser, "the cursor stays where it was");
    assert!(app.message.as_ref().unwrap().text.contains("nothing is playing"));
}

#[test]
fn the_genre_chooser_takes_space_rather_than_pausing_the_music() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);

    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Genres).unwrap();
    app.handle_action(Action::Activate);

    // Space toggles a genre in there rather than pausing the music.
    app.replace_queue(vec![track("a")]);
    let effects = app.handle_action(Action::PickerToggle);
    assert!(effects.is_empty(), "no playback from inside the chooser");

    app.handle_action(Action::Cancel);
}

#[test]
fn the_genre_rows_arrows_cycle_the_rule_and_the_switch_keeps_the_mode() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Genres).unwrap();
    assert!(!app.dj.genre_filter);
    app.adjust_dj_row(1);
    assert_eq!((app.dj.genre_filter, app.dj.genre_mode), (true, dj::GenreMode::Whitelist));
    app.adjust_dj_row(1);
    assert_eq!(app.dj.genre_mode, dj::GenreMode::Blacklist);
    app.adjust_dj_row(1);
    assert!(!app.dj.genre_filter, "off again");
    assert_eq!(app.dj.genre_mode, dj::GenreMode::Blacklist, "the mode is kept while off");
    // The switch itself (both shells' checkbox) toggles without touching the
    // mode — a click on a checked whitelist must never land on blacklist.
    app.dj_edit(crate::tui::app::DjEdit::Step(DjRow::Genres, 1));
    assert_eq!((app.dj.genre_filter, app.dj.genre_mode), (true, dj::GenreMode::Blacklist));
    // The GUI's Genres sheet writes the rule whole — the way it cuts, the
    // kind of genre, the list — and the switch still never touches the mode.
    app.dj_edit(crate::tui::app::DjEdit::GenreRule {
        mode: dj::GenreMode::Whitelist,
        source: GenreSource::Model,
        genres: vec!["Jazz".into(), "Jazz".into(), "Dub".into()],
    });
    assert_eq!((app.dj.genre_filter, app.dj.genre_mode), (true, dj::GenreMode::Whitelist));
    assert_eq!(app.dj.genres, vec!["Jazz", "Dub"], "each once");
    assert_eq!(app.dj.genre_source, GenreSource::Model);
    app.dj_edit(crate::tui::app::DjEdit::Step(DjRow::Genres, 1));
    assert_eq!((app.dj.genre_filter, app.dj.genre_mode), (false, dj::GenreMode::Whitelist));
    // An empty list is the filter off, the mode and the kind kept.
    app.dj_edit(crate::tui::app::DjEdit::GenreRule {
        mode: dj::GenreMode::Blacklist,
        source: GenreSource::Model,
        genres: Vec::new(),
    });
    assert_eq!((app.dj.genre_filter, app.dj.genre_mode), (false, dj::GenreMode::Blacklist));
}

#[test]
fn choosing_a_genre_switches_the_filter_on() {
    // Picking genres while the mode is off would do nothing at all, which
    // reads as the chooser being broken.
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Genres).unwrap();
    assert_eq!(app.dj_panel.selected(), DjRow::Genres);

    let effects = app.handle_action(Action::Activate);
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::Genres { .. })]), "{effects:?}");
    assert!(app.dj_panel.genres.as_ref().unwrap().loading);

    let genres = vec![
        Genre { name: "Ambient".into(), track_count: Some(4) },
        Genre { name: "Techno".into(), track_count: Some(9) },
    ];
    app.apply_event(Event::Genres { seq: app.dj_panel.genres_seq, genres });
    let picker = app.dj_panel.genres.as_ref().unwrap();
    assert_eq!(picker.all, vec!["Ambient", "Techno"]);
    assert!(!picker.loading);

    app.handle_action(Action::PickerToggle); // toggle "Ambient"
    assert_eq!(app.dj.genres, vec!["Ambient"]);
    assert!(app.dj.genre_filter, "switched on for you");
    assert_eq!(app.dj.genre_mode, dj::GenreMode::Whitelist, "in the default mode");

    // And toggling it back off leaves nothing selected.
    app.handle_action(Action::PickerToggle);
    assert!(app.dj.genres.is_empty());

    app.handle_action(Action::Submit);
    assert!(app.dj_panel.genres.is_none(), "Enter closes the chooser");
    assert_eq!(app.now_tab(), NowTab::AutoDj, "back to the tab, not out of it");
}

#[test]
fn sampling_asks_for_picks_without_queueing_any() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    // The sample is its own row now: `p` is "previous track" everywhere in
    // this view, so the ask had to be something no other key wanted.
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Sample).unwrap();

    let effects = app.handle_action(Action::Activate);
    match effects.as_slice() {
        [Effect::Api(ApiCmd::AutoDjSample { count, .. })] => assert_eq!(*count, 3),
        other => panic!("unexpected {other:?}"),
    }
    assert!(app.dj_panel.sample_pending);
    // A second press while one is out must not pile on.
    assert!(app.handle_action(Action::Activate).is_empty());

    app.apply_event(Event::AutoDjSample {
        tracks: vec![track("one"), track("two")],
        pool: Some(crate::api::types::SonicReport {
            similarity: Some(0.71),
            pool_size: 1247,
        }),
        note: None,
    });
    let panel = &app.dj_panel;
    assert_eq!(panel.sample.len(), 2);
    assert_eq!(panel.pool.as_ref().unwrap().pool_size, 1247);
    assert!(!panel.sample_pending);
    assert!(app.queue.items.is_empty(), "a sample is not a queue");
}

/// Both ends of a path begin unset, whatever plays, and one is set only as it
/// is chosen. While neither had been, the song that played was put in as the
/// Start each time the tab came up: behind a pick that was let go there was a
/// Start that nobody had chosen, and it could be another server's song.
#[test]
fn the_ends_of_a_path_begin_unset_whatever_plays() {
    let mut app = connected_app();
    app.replace_queue(vec![track("playing")]);
    app.play_index(0);
    let sides = [SonicSide::Start, SonicSide::End];
    let ends = |app: &App| sides.map(|side| app.sonic.side(side).map(|t| t.filepath.clone()));

    let sonic = sonic_tab(&app);
    app.select_tab(sonic);
    assert_eq!(ends(&app), [None, None], "as the tab comes up");
    for side in sides {
        app.arm_capture(Capture::Sonic(side));
        app.handle_action(Action::Cancel);
        assert_eq!((app.tab, app.capture), (Tab::SonicPath, None));
        assert_eq!(ends(&app), [None, None], "behind a pick for the {side:?} that was let go");
    }

    // What is chosen stands as the tab is left and come back to, and what is
    // cleared stays so.
    app.sonic.set_side(SonicSide::End, Some(track("b")));
    app.select_tab(0);
    app.select_tab(sonic);
    assert_eq!(ends(&app), [None, Some("b".to_string())]);
    app.sonic.set_side(SonicSide::End, None);
    app.select_tab(0);
    app.select_tab(sonic);
    assert_eq!(ends(&app), [None, None]);
    app.reset_sonic_path();
    app.select_tab(0);
    app.select_tab(sonic);
    assert_eq!(ends(&app), [None, None], "started over");
}

/// What was chosen for a path, and an armed pick, stay as the same server
/// comes back. Build had met a sign-in that had run out, and as soon as the
/// user was signed in again both ends were gone, the length was back at 14,
/// and a pick was let go without a word. They go with the server and with the
/// account, and where the server that comes back plots no paths any more.
#[test]
fn what_was_chosen_for_a_path_stays_as_the_same_server_comes_back() {
    const HERE: &str = "http://host:3000";
    let up = |host: &str, who: Option<&str>, discovery_path: bool| Event::Connected {
        server: host.into(),
        id: host.into(),
        username: who.map(str::to_string),
        token: who.map(|_| "new".to_string()),
        ping: Box::new(crate::api::types::Ping { discovery: true, discovery_path, ..Default::default() }),
    };
    for (what, back, stays) in [
        ("signed in again", up(HERE, Some("alice"), true), true),
        ("tried again", up(HERE, None, true), true),
        ("signed in as somebody else", up(HERE, Some("bob"), true), false),
        ("back without paths", up(HERE, None, false), false),
        ("another server", up(OFFICE, None, true), false),
    ] {
        let mut app = connected_app();
        app.session.username = Some("alice".into());
        app.sonic.set_side(SonicSide::Start, Some(track("a")));
        app.sonic.set_side(SonicSide::End, Some(track("b")));
        app.sonic.length = 20;
        app.capture = Some(Capture::DjSeed);
        let token = app.session.token.clone();
        app.apply_event(Event::Unauthorized { token });
        assert!(!app.connected, "{what}: the sign-in has run out");
        app.apply_event(back);
        assert!(app.connected, "{what}");
        let ends = [SonicSide::Start, SonicSide::End].map(|side| app.sonic.side(side).is_some());
        let want = if stays { ([true; 2], 20, Some(Capture::DjSeed)) } else { ([false; 2], 14, None) };
        assert_eq!((ends, app.sonic.length, app.capture), want, "{what}");
    }
}

/// A path asked of the server that was left fails without a word under the
/// next one. It was waited for until the next one had answered, so what the
/// last one refused was taken for the next one's answer: that one was asked
/// why it plots none, or a song was said to have no analysis there.
#[test]
fn a_path_asked_of_the_server_left_fails_without_a_word() {
    use crate::tui::worker::JourneyIssue;
    let refused = |issue: JourneyIssue, note: Option<&str>| Event::Journey {
        start: "from".into(),
        end: "to".into(),
        stops: Vec::new(),
        note: note.map(str::to_string),
        length: 14,
        issue,
    };
    let off = || refused(JourneyIssue::Disabled, None);
    for (what, heard, late) in [
        ("it plots none", None, off()),
        ("a song has no analysis", None, refused(JourneyIssue::NotAnalyzed, Some("no analysis yet"))),
        ("why it plots none", Some(off()), Event::DiscoveryProbe { available: false, taste: false }),
    ] {
        let mut app = connected_app();
        app.sonic.set_side(SonicSide::Start, Some(track("from")));
        app.sonic.set_side(SonicSide::End, Some(track("to")));
        assert!(!app.build_sonic_path().is_empty(), "{what}: the path is asked for");
        if let Some(event) = heard {
            app.apply_event(event);
        }
        assert!(app.sonic.pending || app.sonic.probe, "{what}: and waited for");

        app.adopt_server(office_session(), None);
        let said = |app: &App| app.message.as_ref().map(|message| message.text.clone());
        let before = said(&app);
        let effects = app.apply_event(late);
        assert!(effects.is_empty(), "{what}: the next one is asked nothing for it: {effects:?}");
        assert_eq!((app.sonic.note.as_deref(), app.sonic.probe, said(&app)), (None, false, before), "{what}");
    }
}

#[test]
fn changing_the_length_stops_waiting_for_a_path_of_the_old_one() {
    // A reply whose length is not the current one is dropped, so once the
    // slider moves, nothing is coming — and a wait kept for it left the row
    // saying "plotting…" for the rest of the session.
    let mut app = connected_app();
    let sonic = sonic_tab(&app);
    app.select_tab(sonic);
    app.sonic.set_side(SonicSide::Start, Some(track("a")));
    app.sonic.set_side(SonicSide::End, Some(track("b")));
    app.refresh_sonic_rows();

    // Build, from the row that builds.
    let build = app
        .sonic_pane
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Sonic { row: SonicRow::Build, .. }))
        .expect("a Build row");
    app.sonic_pane.state.select(Some(build));
    assert!(!app.handle_action(Action::Activate).is_empty(), "the request goes out");
    assert!(app.sonic.pending);

    let was = app.sonic.length;
    let length = app
        .sonic_pane
        .entries
        .iter()
        .position(|e| matches!(e, Entry::Sonic { row: SonicRow::Length, .. }))
        .expect("a Length row");
    app.sonic_pane.state.select(Some(length));
    assert!(app.sonic_step(1).is_some(), "→ on the length row is the adjuster");
    assert_ne!(app.sonic.length, was, "the slider moved");
    assert!(!app.sonic.pending, "nothing is coming, so nothing is being waited for");

    // And the reply plotted for the old length is still ignored when it
    // lands — clearing the wait must not have opened a door for it.
    app.apply_event(Event::Journey {
        start: "a".into(),
        end: "b".into(),
        length: was,
        stops: Vec::new(),
        note: None,
        issue: crate::tui::worker::JourneyIssue::None,
    });
    assert!(!app.sonic.fetched, "a path of the wrong length is not this panel's answer");
}

#[test]
fn a_wait_nothing_will_answer_is_given_up_on() {
    use crate::tui::worker::{DjFailure, DjNote};
    // The Auto-DJ sample cannot be asked for again while its flag is up,
    // and the panel, no modal any more, is never closed: a preview that
    // failed has to say so in its own answer.
    let mut app = connected_app();
    app.replace_queue(vec![track("first")]);
    app.play_index(0);
    app.fullscreen = true;
    while app.now_tab() != NowTab::AutoDj {
        app.handle_action(Action::NowTabNext);
    }
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Sample).unwrap();
    app.handle_action(Action::Activate);
    assert!(app.dj_panel.sample_pending);

    app.apply_event(Event::Error("cannot seek".into()));
    assert!(app.dj_panel.sample_pending, "what else goes wrong is not its answer");
    app.apply_event(Event::AutoDjSample {
        tracks: Vec::new(),
        pool: None,
        note: Some(DjNote::PreviewFailed(DjFailure::Network("the server hung up".into()))),
    });

    assert!(!app.dj_panel.sample_pending, "the sample row is askable again");

    // Asking again is the point of clearing it.
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Sample).unwrap();
    assert!(!app.handle_action(Action::Activate).is_empty(), "the sample can be re-asked");
    assert!(app.dj_panel.sample_pending);
    // The session ends with a 401 to something else, and the preview is on
    // its way as before. One that is refused itself says so.
    app.apply_event(refused(&app));
    assert!(app.dj_panel.sample_pending, "its own answer is still to come");
    app.apply_event(Event::AutoDjSample {
        tracks: Vec::new(),
        pool: None,
        note: Some(DjNote::PreviewFailed(DjFailure::Auth)),
    });
    assert!(!app.dj_panel.sample_pending, "a 401 of its own is an answer too");
}

#[test]
fn the_cooldown_list_does_not_repeat_an_artist() {
    // Three tracks by the same artist should not spend the whole cooldown.
    let mut app = connected_app();
    app.replace_queue(vec![
        track_by("a", "Alpha"),
        track_by("b", "Alpha"),
        track_by("c", "Beta"),
    ]);
    app.play_index(0);
    app.play_index(1);
    app.play_index(2);
    assert_eq!(app.recent_artists(), vec!["Beta", "Alpha"]);
}

#[test]
fn selection_stays_in_bounds() {
    let mut pane = Pane::default();
    pane.set(vec![Entry::Parent, Entry::Node { label: "x".into(), node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE) }]);
    pane.move_by(-5);
    assert_eq!(pane.state.selected(), Some(0));
    pane.move_by(50);
    assert_eq!(pane.state.selected(), Some(1));

    // An empty pane has nothing selected and must not panic.
    pane.set(Vec::new());
    pane.move_by(1);
    assert_eq!(pane.state.selected(), None);
}

#[test]
fn the_counts_leave_out_the_way_out_whether_or_not_there_is_one() {
    // Asked every frame, so answered from the length: `..` leads a listing
    // or is absent (performance audit #109).
    let node = |label: &str| Entry::Node { label: label.into(), node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE) };
    let mut pane = Pane::default();
    pane.set(vec![Entry::Parent, node("Alpha"), node("Beta"), node("Gamma")]);
    assert_eq!(pane.counts(), (3, 3));
    pane.apply_filter("et".into());
    assert_eq!(pane.counts(), (1, 3), "Beta, behind the kept `..`");
    pane.apply_filter("zzz".into());
    assert_eq!(pane.counts(), (0, 3), "only the way out is left");

    // A library's top has no way out to leave out.
    pane.set(vec![node("Alpha"), node("Beta")]);
    assert_eq!(pane.counts(), (2, 2));
    pane.apply_filter("alp".into());
    assert_eq!(pane.counts(), (1, 2));
    pane.set(Vec::new());
    assert_eq!(pane.counts(), (0, 0));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "below the first row")]
fn a_way_out_below_the_first_row_is_caught_where_the_list_lands() {
    let node = |label: &str| Entry::Node { label: label.into(), node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE) };
    Pane::default().set(vec![node("Alpha"), Entry::Parent]);
}

// ── Album art ───────────────────────────────────────────────────────────────

fn track_with_cover(path: &str, cover: &str) -> Track {
    let mut track = track(path);
    track.metadata.album_art = Some(cover.to_string());
    track
}

/// The lookup the cover visualizer performs each frame: the playing
/// track's art, if the server had any and it has arrived.
fn now_art(app: &App) -> Option<&crate::tui::art::Art> {
    let file = app.now_playing.as_ref()?.metadata.album_art.as_ref()?;
    app.art.get(file)?.as_ref()
}

#[test]
fn starting_a_track_asks_for_its_cover_once() {
    let mut app = connected_app();
    app.replace_queue(vec![
        track_with_cover("lib/a.mp3", "aa.jpeg"),
        track_with_cover("lib/b.mp3", "aa.jpeg"),
        track("lib/plain.mp3"),
    ]);

    let effects = app.play_index(0);
    let asked = Effect::Api(ApiCmd::AlbumArt { file: "aa.jpeg".into(), reach: None, small: false });
    assert!(effects.contains(&asked), "got {effects:?}");

    // The next track shares the cover and the first ask is still out; the
    // placeholder in the cache is what keeps this from asking again.
    let effects = app.play_index(1);
    assert!(!effects.contains(&asked), "got {effects:?}");

    // No tagged cover, nothing to ask for.
    let effects = app.play_index(2);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. }))),
        "got {effects:?}"
    );
}

#[test]
fn a_cover_reply_reaches_the_playing_track_whenever_it_lands() {
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg")]);
    app.play_index(0);
    assert_eq!(now_art(&app), None, "nothing has arrived yet");

    // The reply lands — including one that took long enough for the track
    // to have been paused, seeked, anything but skipped.
    let art = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(art.clone()), settled: true, small: false });
    assert_eq!(now_art(&app), Some(&art));

    // "The server has no cover for this" is also an answer, and it must
    // not leave the previous track's art on screen.
    app.replace_queue(vec![track_with_cover("lib/b.mp3", "bb.jpeg")]);
    app.play_index(0);
    app.apply_event(Event::AlbumArt { file: "bb.jpeg".into(), art: None, settled: true, small: false });
    assert_eq!(now_art(&app), None);
}

#[test]
fn a_cover_nobody_answered_for_is_asked_for_again() {
    // The wifi dying mid-fetch is the likeliest way to lose a cover, and
    // it used to be the last word: the placeholder stayed, the fetch was
    // never retried, and the album stayed coverless for the rest of the
    // session while the waveform beside it quietly recovered. The
    // waveform's rule, applied here.
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg")]);
    let asked = Effect::Api(ApiCmd::AlbumArt { file: "aa.jpeg".into(), reach: None, small: false });
    assert!(app.play_index(0).contains(&asked));

    // The fetch dies with the network: nothing was learned, so nothing is
    // remembered, and the next play asks again.
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: None, settled: false, small: false });
    assert!(!app.art.contains_key("aa.jpeg"), "an unanswered ask gives the slot back");
    // Not at once: the GUI claims covers every frame, and a hop that keeps
    // failing was asked again ten times a second (the review's finding).
    assert!(!app.play_index(0).contains(&asked), "not again inside the pause");
    age_rung(&mut app.art_retry, "aa.jpeg", 5);
    assert!(app.play_index(0).contains(&asked), "and after it, playing it again asks again");
    assert!(app.art_retry.contains_key("aa.jpeg"), "the rung stays until an answer, so a second failure climbs");

    // The server's own "there is no art" still settles it — the two must
    // not have been collapsed the other way round either.
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: None, settled: true, small: false });
    assert!(app.art.get("aa.jpeg").is_some_and(|art| art.is_none()));
    assert!(!app.play_index(0).contains(&asked));
}

#[test]
fn the_art_cache_is_bounded() {
    let mut app = connected_app();
    for n in 0..ART_CACHE_CAP {
        app.replace_queue(vec![track_with_cover("lib/a.mp3", &format!("{n}.jpeg"))]);
        app.play_index(0);
    }
    assert_eq!(app.art.len(), ART_CACHE_CAP);

    // One more lets the oldest cover go rather than growing without
    // bound — or starting over, which re-asked for a whole wall.
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "again.jpeg")]);
    app.play_index(0);
    assert_eq!(app.art.len(), ART_CACHE_CAP);
    assert!(!app.art.contains_key("0.jpeg") && app.art.contains_key("again.jpeg"));
}

// ── Crossfade announcements and handovers (Phase C3) ────────────────────────

/// The last announcement in a batch of effects — what the engine will hold.
fn announced_url(effects: &[Effect]) -> Option<String> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::Audio(AudioCmd::PrepareNext { url, .. }) => Some(url.clone()),
        _ => None,
    })
}

/// Play the first of `tracks` with the blend on, and let one status flow so
/// the announcement hook has had its dispatch. Returns the playing URL and
/// the announced one.
fn blending(app: &mut App, tracks: &[&str]) -> (String, String) {
    app.crossfade = 6.0;
    app.replace_queue(tracks.iter().map(|t| track(t)).collect());
    let play = app.play_index(0);
    let url = played_url(&play);
    let status = PlayerStatus { source: url.clone(), playing: true, ..Default::default() };
    let effects = app.apply_event(Event::Status(status));
    let announced = announced_url(&effects).expect("the next track should be announced");
    (url, announced)
}

#[test]
fn a_playing_queue_announces_its_next_track_once() {
    let mut app = connected_app();
    let (url, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);
    assert!(announced.contains("b.mp3"), "{announced}");

    // The announcement stands: statuses keep flowing and nothing re-sends
    // it while the queue it was made against holds.
    let status = PlayerStatus { source: url, playing: true, ..Default::default() };
    let again = app.apply_event(Event::Status(status));
    assert_eq!(announced_url(&again), None, "no re-announcement without a change");
}

#[test]
fn no_crossfade_means_no_announcements() {
    let mut app = connected_app();
    app.replace_queue(vec![track("lib/a.mp3"), track("lib/b.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let effects = app
        .apply_event(Event::Status(PlayerStatus { source: url, playing: true, ..Default::default() }));
    assert_eq!(announced_url(&effects), None);
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))),
        "nothing to withdraw either — the blend was never on"
    );
}

#[test]
fn editing_the_queue_reannounces_what_now_follows() {
    let mut app = connected_app();
    let (url, _) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);
    let status = PlayerStatus { source: url, playing: true, ..Default::default() };

    // The announced track leaves the queue: what follows is now c, and the
    // next dispatch — any dispatch — says so.
    app.queue.remove(1);
    let effects = app.apply_event(Event::Status(status.clone()));
    let announced = announced_url(&effects).expect("a replacement announcement");
    assert!(announced.contains("c.mp3"), "{announced}");

    // And when nothing follows at all, the announcement is withdrawn.
    app.queue.remove(1);
    let effects = app.apply_event(Event::Status(status));
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))),
        "an announcement with no track behind it is taken back"
    );
}

#[test]
fn the_direct_clear_gets_past_every_mode_the_c_key_waits_for() {
    // The control face's clear (gui/control.rs) is no key. The DJ's
    // opening question, its genre and sources pickers and its skip-word
    // field each have the keyboard, and each dropped `ClearQueue` — which
    // stays so for the key. The direct clear empties the queue under the
    // mode, leaves the mode up, and runs what the action funnel runs after
    // a clear: here, the blend's announced next row taken back.
    let modes: [(&str, fn(&mut App), fn(&App) -> bool); 4] = [
        ("the opening question", |app| app.dj_chooser = Some(Default::default()), |app| app.dj_chooser.is_some()),
        ("the genre picker", |app| app.dj_panel.genres = Some(GenrePicker::default()), |app| app.dj_panel.genres.is_some()),
        ("the sources picker", |app| app.dj_panel.sources = Some(GenrePicker::default()), |app| app.dj_panel.sources.is_some()),
        ("the skip-word field", |app| app.dj_keyword = Some("lo".into()), |app| app.dj_keyword.as_deref() == Some("lo")),
    ];
    for (mode, open, up) in modes {
        let mut app = connected_app();
        let (_, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3"]);
        assert!(announced.contains("b.mp3"), "{announced}");
        open(&mut app);

        let keyed = app.handle_action(Action::ClearQueue);
        assert_eq!(app.queue.items.len(), 2, "{mode} takes the key: {keyed:?}");
        assert!(app.now_playing.is_some(), "{mode}: a C typed at it stops nothing");

        let effects = app.clear_queue();
        assert!(app.queue.items.is_empty(), "{mode}: the direct clear empties the queue");
        assert!(app.now_playing.is_none() && app.queue.current.is_none(), "{mode}: nothing is on");
        assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Stop))), "{mode}: {effects:?}");
        assert!(
            effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))),
            "{mode}: the engine forgets the old next row: {effects:?}"
        );
        assert!(up(&app), "{mode} is still up");
    }
}

#[test]
fn a_handover_moves_the_cursor_without_starting_anything() {
    let mut app = connected_app();
    let (url, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);

    let effects =
        app.apply_event(Event::HandedOver { from: url, to: announced });
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))),
        "the audio already moved; a Play would start the track over"
    );
    assert_eq!(app.queue.current, Some(1), "the cursor followed the blend");
    assert_eq!(app.now_playing.as_ref().unwrap().filepath, "lib/b.mp3");
    // The same dispatch announces what follows the adopted track.
    assert!(announced_url(&effects).expect("the chain continues").contains("c.mp3"));
}

#[test]
fn a_handover_the_queue_no_longer_describes_falls_back_to_a_real_play() {
    let mut app = connected_app();
    let (url, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3"]);

    // The engine blended into b, but by the time the event lands the queue
    // has been rebuilt around different tracks entirely.
    app.replace_queue(vec![track("lib/x.mp3"), track("lib/y.mp3")]);
    let effects = app.apply_event(Event::HandedOver { from: url, to: announced });
    assert!(
        played_url(&effects).contains("x.mp3"),
        "a queue that moved on plays its own front, properly"
    );
}

#[test]
fn a_missed_blend_still_plays_the_track_that_was_announced() {
    // Shuffle rolls dice, and the announcement is the roll. When the blend
    // misses — the track ran out before the engine could hand over, so a
    // TrackEnded arrives instead — the same track must play. Re-rolling
    // here would make the played order diverge from the announced one.
    let mut app = connected_app();
    app.queue.shuffle = true;
    let (url, announced) =
        blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3", "lib/d.mp3"]);

    let effects = app.apply_event(Event::TrackEnded { source: url });
    assert_eq!(
        played_url(&effects),
        announced,
        "the roll made at announcement time is the roll that plays"
    );
}

#[test]
fn a_push_behind_the_wrap_reannounces_the_new_tail() {
    // Playing the last row under repeat-all announces the wrap to row 0.
    // A pushed track changes the answer without touching anything the
    // snapshots see — the linear re-check is what catches it (review
    // finding: the new track was skipped for a whole pass).
    let mut app = connected_app();
    app.crossfade = 6.0;
    app.queue.repeat = Repeat::All;
    app.replace_queue(vec![track("lib/a.mp3"), track("lib/b.mp3")]);
    let play = app.play_index(1);
    let url = played_url(&play);
    let status = PlayerStatus { source: url.clone(), playing: true, ..Default::default() };
    let effects = app.apply_event(Event::Status(status.clone()));
    assert!(announced_url(&effects).expect("the wrap").contains("a.mp3"));

    app.push_queue(track("lib/c.mp3"));
    let effects = app.apply_event(Event::Status(status));
    let announced = announced_url(&effects).expect("the push changed the answer");
    assert!(announced.contains("c.mp3"), "{announced}");

    // And the missed-blend path plays the same corrected pick.
    let effects = app.apply_event(Event::TrackEnded { source: url });
    assert_eq!(played_url(&effects), announced);
}

#[test]
fn restarting_the_playing_track_reannounces_the_next() {
    // A restart is a Play, and every Play wipes the engine's pending next.
    // The announcement must not stand on this side while the engine holds
    // nothing (review finding: restarts silently cost the next blend).
    let mut app = connected_app();
    let (url, first) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);

    app.play_index(0); // Enter on the row already playing
    let status = PlayerStatus { source: url, playing: true, ..Default::default() };
    let effects = app.apply_event(Event::Status(status));
    let again = announced_url(&effects).expect("the announcement was re-sent");
    assert_eq!(again, first, "same pick, told to the engine afresh");
}

#[test]
fn a_duplicate_next_is_never_announced_and_still_advances() {
    // The same file twice in a row: a blend into it would change nothing
    // status can show — no HandedOver, a stalled cursor, and the copy
    // played again on the missed-blend path (review finding). So it is
    // never announced, and the transition takes the ordinary road.
    let mut app = connected_app();
    app.crossfade = 6.0;
    app.replace_queue(vec![track("lib/x.mp3"), track("lib/x.mp3"), track("lib/y.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let status = PlayerStatus { source: url.clone(), playing: true, ..Default::default() };
    let effects = app.apply_event(Event::Status(status));
    assert_eq!(announced_url(&effects), None, "a track never blends into itself");

    // The ordinary end walks the cursor to the second copy, once — and the
    // same dispatch already announces y, the different track behind it.
    let effects = app.apply_event(Event::TrackEnded { source: url.clone() });
    assert_eq!(played_url(&effects), url, "the copy plays under its own name");
    assert_eq!(app.queue.current, Some(1), "and the cursor moved to it");
    assert!(announced_url(&effects).expect("y follows").contains("y.mp3"));
}

/// Two servers with a song at the same path: the second was taken for the
/// first once more, and came in with a gap where every other song blends.
#[test]
fn a_song_at_the_same_path_of_another_server_is_blended_into() {
    let mut app = connected_app();
    app.crossfade = 6.0;
    app.servers.push(known_server("http://attic:3000"));
    app.queue.replace(vec![at("http://host:3000", "lib/x.mp3"), at("http://attic:3000", "lib/x.mp3")]);
    let url = played_url(&app.play_index(0));
    let status = PlayerStatus { source: url.clone(), playing: true, ..Default::default() };
    let effects = app.apply_event(Event::Status(status.clone()));
    let next = announced_url(&effects).expect("another file, whatever its path");
    assert!(next != url && next.contains("x.mp3"), "{url} into {next}");

    // The row is changed for the same path of the server that plays: what was
    // announced is no longer what follows.
    app.queue.items[1].origin = app.queue.items[0].origin.clone();
    let effects = app.apply_event(Event::Status(status.clone()));
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))), "{effects:?}");
    app.queue.items[1] = at("http://attic:3000", "lib/x.mp3");
    assert_eq!(announced_url(&app.apply_event(Event::Status(status))), Some(next.clone()));

    // The hand-over shows, and the cursor goes with it.
    app.apply_event(Event::HandedOver { from: url, to: next });
    assert_eq!(app.queue.current, Some(1));
}

/// One server saved under two spellings: its song has one address, and a
/// blend from the one into the other would show nowhere.
#[test]
fn a_song_at_the_address_that_plays_is_not_blended_into() {
    let mut app = connected_app();
    app.crossfade = 6.0;
    app.servers.push(KnownServer { token: Some("tok".into()), ..known_server("http://HOST:3000") });
    app.queue.replace(vec![at("http://host:3000", "lib/x.mp3"), at("http://HOST:3000", "lib/x.mp3")]);
    let url = played_url(&app.play_index(0));
    assert_eq!(app.queue_url(&app.queue.items[1]).as_ref(), Some(&url), "one address");
    let status = PlayerStatus { source: url, playing: true, ..Default::default() };
    assert_eq!(announced_url(&app.apply_event(Event::Status(status))), None);
}

#[test]
fn the_fallback_adopts_the_copy_ahead_not_behind() {
    // Duplicate filepaths are legal; an engine handover reconciled through
    // the fallback scan must land on the copy ahead of the cursor, not
    // walk backwards into rows already heard (review finding).
    let mut app = connected_app();
    app.crossfade = 6.0;
    app.replace_queue(vec![
        track("lib/a.mp3"),
        track("lib/b.mp3"),
        track("lib/a.mp3"),
        track("lib/c.mp3"),
    ]);
    let play = app.play_index(1);
    let url = played_url(&play);
    app.apply_event(Event::Status(PlayerStatus {
        source: url.clone(),
        playing: true,
        ..Default::default()
    }));
    let to = app.queue_url(&app.queue.items[2]).unwrap();

    // The announcement is gone (whatever invalidated it); only the scan
    // remains to say which row the engine meant.
    app.announced = None;
    app.apply_event(Event::HandedOver { from: url, to });
    assert_eq!(app.queue.current, Some(2), "the copy ahead, not row 0");
}

#[test]
fn a_handover_racing_a_user_play_is_ignored() {
    let mut app = connected_app();
    let (url, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);

    // The user picked something else and its Play is still opening: the
    // engine's handover describes a past that has been overruled.
    app.starting = Some("http://host:3000/media/elsewhere.mp3".into());
    app.apply_event(Event::HandedOver { from: url, to: announced });
    assert_eq!(app.queue.current, Some(0), "the cursor stayed with the user's intent");
    assert_eq!(app.now_playing.as_ref().unwrap().filepath, "lib/a.mp3");
}

#[test]
fn a_handover_from_a_track_already_left_is_ignored() {
    let mut app = connected_app();
    let (_url, announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);

    app.apply_event(Event::HandedOver {
        from: "http://host:3000/media/somewhere-else.mp3".into(),
        to: announced,
    });
    assert_eq!(app.queue.current, Some(0), "stale news moves nothing");
}

#[test]
fn toggling_rules_reannounces_through_the_action_funnel() {
    // The refresh hook rides handle_action too — a settings keystroke must
    // carry its announcement change in the same action's effects, not wait
    // for the next status tick (review finding: only the event funnel was
    // ever exercised).
    let mut app = connected_app();
    let (_url, _announced) = blending(&mut app, &["lib/a.mp3", "lib/b.mp3", "lib/c.mp3"]);

    let effects = app.handle_action(Action::ToggleShuffle);
    assert!(
        announced_url(&effects).is_some(),
        "new rules, new roll, told to the engine in the same keystroke"
    );

    // A repeat change under SHUFFLE has only the snapshot to catch it —
    // the linear re-check is skipped there — so it gets its own assert
    // (the fix-verify pass called this the one uncovered corner).
    let effects = app.handle_action(Action::ToggleRepeat); // All, shuffle still on
    assert!(
        announced_url(&effects).is_some(),
        "a repeat change re-rolls a shuffled announcement via the snapshot"
    );

    // Off -> All keeps a next; All -> One withdraws it — repeat-one never
    // blends, and the withdrawal must not wait for a status tick either.
    app.handle_action(Action::ToggleShuffle); // shuffle back off
    let effects = app.handle_action(Action::ToggleRepeat); // One
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))),
        "repeat-one withdraws the announcement in the same keystroke"
    );
}

#[test]
fn gapless_announces_the_next_track_without_a_blend() {
    // The announcement machinery serves both transitions: gapless needs
    // the engine to hold something appendable, blend or no blend.
    let mut app = connected_app();
    app.gapless = true;
    app.replace_queue(vec![track("lib/a.mp3"), track("lib/b.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let effects = app
        .apply_event(Event::Status(PlayerStatus { source: url, playing: true, ..Default::default() }));
    assert!(
        announced_url(&effects).expect("announced for the append").contains("b.mp3"),
        "crossfade off, gapless on — the next track is still told ahead"
    );
}

#[test]
fn gapless_repeat_one_announces_its_own_seam() {
    // The engine loops the seam only if it holds something appendable, and
    // under repeat-one the only appendable thing is the track itself. The
    // duplicate-refusal must stand aside for exactly this case — the
    // cursor never moves, which is what makes it safe.
    let mut app = connected_app();
    app.gapless = true;
    app.queue.repeat = Repeat::One;
    app.replace_queue(vec![track("lib/a.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let effects = app.apply_event(Event::Status(PlayerStatus {
        source: url.clone(),
        playing: true,
        ..Default::default()
    }));
    assert_eq!(
        announced_url(&effects).as_deref(),
        Some(url.as_str()),
        "the seam announces the track to itself"
    );

    // With a blend configured instead, the refusal stands: blends never
    // self-blend.
    app.crossfade = 6.0;
    app.announced = None;
    let effects = app.apply_event(Event::Status(PlayerStatus {
        source: url,
        playing: true,
        ..Default::default()
    }));
    assert_eq!(announced_url(&effects), None, "a blend never blends into itself");
}

#[test]
fn a_lone_track_under_repeat_all_gets_its_seam() {
    // One track on repeat-all loops exactly like repeat-one, and the
    // engine's candidate logic treats them alike; the app was starving
    // this disguise of the seam (fix-round review).
    let mut app = connected_app();
    app.gapless = true;
    app.queue.repeat = Repeat::All;
    app.replace_queue(vec![track("lib/only.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let effects = app.apply_event(Event::Status(PlayerStatus {
        source: url.clone(),
        playing: true,
        ..Default::default()
    }));
    assert_eq!(
        announced_url(&effects).as_deref(),
        Some(url.as_str()),
        "the disguised loop announces its seam too"
    );
}

#[test]
fn turning_crossfade_on_withdraws_a_standing_seam_announcement() {
    // The seam announces the track to itself, which is lawful only while
    // gapless-without-blend holds. Crossfade coming on must take the seam
    // with it in the next batch — left standing, the engine holds a self to
    // blend into (the pending-seam bug).
    let mut app = connected_app();
    app.gapless = true;
    app.queue.repeat = Repeat::One;
    app.replace_queue(vec![track("lib/a.mp3")]);
    let play = app.play_index(0);
    let url = played_url(&play);
    let effects = app.apply_event(Event::Status(PlayerStatus {
        source: url.clone(),
        playing: true,
        ..Default::default()
    }));
    assert_eq!(announced_url(&effects).as_deref(), Some(url.as_str()), "the seam stands");

    // The shell's Settings room sets the blend on the app; whatever batch
    // comes next settles it.
    app.crossfade = 1.0;
    let effects = app.apply_event(Event::Status(PlayerStatus {
        source: url,
        playing: true,
        ..Default::default()
    }));
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::ClearNext))),
        "the batch after the blend was armed disarmed the seam: {effects:?}"
    );
}

#[test]
fn connecting_tells_the_engine_the_blend_length() {
    let mut app = connected_app();
    app.crossfade = 4.0;
    let effects = app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::new(Default::default()),
    });
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Audio(AudioCmd::SetCrossfade(s)) if *s == 4.0)),
        "the config's blend length reaches the audio thread with the session"
    );
    assert!(
        effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::SetBlendSkips(_))))
            && effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::SetPauseFade(_)))),
        "the C6 pair travel with it"
    );
}

#[test]
fn the_transport_answers_with_no_session_up() {
    // No session is no bar to the transport: the queue's rows from other
    // servers keep it live (multi-server contract, clauses 11 and 13).
    let mut app = App::new(Some("http://host:3000".into()), None, None);
    assert!(!app.connected);
    app.handle_action(Action::ToggleShuffle);
    assert!(app.queue.shuffle);
}

// ── Auto DJ (docs/ux-contracts/auto-dj.md) ──────────────────────────────────

const HOST: &str = "http://host:3000";

fn dj_probe_effect(effects: &[Effect]) -> Option<(&str, &Option<crate::tui::app::Reach>)> {
    effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::DjProbe { identity, reach }) => Some((identity.as_str(), reach)),
        _ => None,
    })
}

fn dj_request(effects: &[Effect]) -> Option<&crate::tui::worker::DjRequest> {
    effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::AutoDj(request)) => Some(request.as_ref()),
        _ => None,
    })
}

fn pick(epoch: u64, songs: Vec<Track>) -> Event {
    Event::AutoDjPick { epoch, songs, ignore_list: vec![7], sonic: true, note: None, failure: None }
}

/// A session that is really playing something, as the top-up rule wants.
fn playing(app: &mut App) {
    app.status.source = "http://host:3000/media/x".into();
}

#[test]
fn the_old_mode_arms_on_the_remembered_server_at_start() {
    // The three-mode panel's "on" never named a server (the contract's
    // migration table): it arms on the remembered session's, and the file
    // is written the new way from then on.
    let saved = crate::config::PlayerPrefs { autodj: "tempo+key".into(), ..Default::default() };
    let mut app = App::new(Some(HOST.into()), Some("tok".into()), None).with_prefs(&saved);
    assert!(app.dj_server.is_none(), "nothing is known until the session is");
    app.start();
    assert_eq!(app.dj_server.as_deref(), Some(HOST));
    let out = app.prefs();
    assert_eq!(out.autodj_server.as_deref(), Some(HOST));
    assert!(out.autodj.is_empty(), "the old key is never written again");
}

#[test]
fn the_toggle_starts_on_play_froms_server_and_stop_always_stops() {
    let _en = english();
    let mut app = connected_app();
    // The GUI's shell: Play from is on its screen.
    app.dj_shows_play_from = true;
    let known = |id: &str| KnownServer {
        id: id.into(),
        name: id.into(),
        token: None,
        username: None,
        self_signed: false,
        peer: None,
        pairing: None,
        dj: Default::default(),
    };
    app.servers = vec![known(HOST), known("http://other:3000")];
    app.replace_queue(vec![track("a"), track("b")]);

    let effects = app.handle_action(Action::ToggleAutoDj);
    assert_eq!(app.dj_server.as_deref(), Some(HOST), "armed for the session's server");
    assert!(app.message.as_ref().unwrap().text.contains("Auto DJ on"));
    let (identity, reach) = dj_probe_effect(&effects).expect("the server is probed");
    assert_eq!(identity, HOST);
    assert!(reach.is_none(), "the session's own server rides its client");
    assert!(dj_request(&effects).is_none(), "two rows waiting: nothing to top up yet (clause 1)");
    assert!(app.dj_info.is_some(), "and the session's ping stands in until the probe answers");
    let first_lane = app.lane.epoch;

    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_server.is_none(), "on here means off");
    assert!(app.message.as_ref().unwrap().text.contains("Auto DJ off"));

    // Armed on one server, the toggle while another is browsed stops it:
    // Stop always stops (the record's fix — it used to move the DJ there,
    // so one button meant two things). Browsing moves nothing.
    app.handle_action(Action::ToggleAutoDj);
    let armed_lane = app.lane.epoch;
    assert!(armed_lane > first_lane);
    app.session.server = "http://other:3000".into();
    app.session.server_id = "http://other:3000".into();
    assert_eq!(app.dj_server.as_deref(), Some(HOST), "a switch of the browsed server moves nothing");
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_server.is_none(), "on anywhere means off");

    // Start goes back to Play from's home — where the DJ last ran — not to
    // the server being browsed.
    assert_eq!(app.dj_play_from().as_deref(), Some(HOST));
    let effects = app.handle_action(Action::ToggleAutoDj);
    assert_eq!(app.dj_server.as_deref(), Some(HOST));
    let (identity, reach) = dj_probe_effect(&effects).expect("the home is probed");
    assert_eq!(identity, HOST);
    assert!(reach.is_some(), "another server than the session's rides a reach of its own");
    assert!(app.prefs().autodj_home.as_deref() == Some(HOST), "and the home is remembered");

    // Play from names another server: a running DJ starts afresh there; an
    // idle one only remembers it. A home no longer in the book gives way
    // to the session's.
    let lane = app.lane.epoch;
    app.dj_play_from_set("http://other:3000".into());
    assert_eq!(app.dj_server.as_deref(), Some("http://other:3000"));
    assert!(app.lane.epoch > lane, "a new lane on the new home");
    app.handle_action(Action::ToggleAutoDj);
    app.dj_play_from_set(HOST.into());
    assert!(app.dj_server.is_none(), "off stays off");
    assert_eq!(app.dj_play_from().as_deref(), Some(HOST));
    app.servers.retain(|s| s.id != HOST);
    assert_eq!(app.dj_play_from().as_deref(), Some("http://other:3000"), "the session's stands in");
}

/// The TUI's tab has no Play from row, so a home would be a server nobody
/// can see or change: its `A` starts the DJ where it stands, as it always
/// has — and that server is the home the GUI's Start goes to afterwards.
#[test]
fn a_shell_with_no_play_from_starts_the_dj_on_the_server_it_stands_on() {
    let _en = english();
    let mut app = connected_app();
    let known = |id: &str| KnownServer {
        id: id.into(),
        name: id.into(),
        token: None,
        username: None,
        self_signed: false,
        peer: None,
        pairing: None,
        dj: Default::default(),
    };
    app.servers = vec![known(HOST), known("http://other:3000")];
    app.replace_queue(vec![track("a"), track("b")]);
    assert!(!app.dj_shows_play_from, "the App's own default is the TUI's");

    app.handle_action(Action::ToggleAutoDj);
    assert_eq!(app.dj_server.as_deref(), Some(HOST));
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_server.is_none(), "Stop always stops here too");

    // Browsing another server, Start is for that one — not for the server
    // the DJ last ran on.
    app.session.server = "http://other:3000".into();
    app.session.server_id = "http://other:3000".into();
    assert_eq!(app.dj_play_from().as_deref(), Some("http://other:3000"));
    app.handle_action(Action::ToggleAutoDj);
    assert_eq!(app.dj_server.as_deref(), Some("http://other:3000"));
    assert_eq!(app.prefs().autodj_home.as_deref(), Some("http://other:3000"), "and it is the home now");
}

#[test]
fn a_sheets_edit_applies_whole_and_a_changed_sonic_setting_gives_the_pool_another_go() {
    use crate::tui::worker::DjNote;
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::ToggleAutoDj);
    app.lane.sonic_drop = Some(DjNote::SonicRange);
    app.lane.warned_sonic = true;
    let here = app.origin();
    app.seeds.push_pick(SeedKey::new(&here, "lib/x.mp3"), track("lib/x.mp3"), SeedFrom::Pick, crate::clock::Instant::now());
    // Sonic similarity: closed as it stood, nothing is retried.
    app.dj_edit(DjEdit::Sonic { on: true, floor: 55, anchor: dj::SonicAnchor::Rolling });
    assert!(app.lane.sonic_drop.is_some());
    // Changed — the floor in points, the anchor — the lane that had dropped
    // the pool gets another go, and may say so once more.
    app.dj_edit(DjEdit::Sonic { on: true, floor: 48, anchor: dj::SonicAnchor::Locked });
    assert_eq!((app.dj.sonic_min_similarity, app.dj.sonic_anchor), (0.48, dj::SonicAnchor::Locked));
    assert!(app.lane.sonic_drop.is_none() && !app.lane.warned_sonic);
    assert_eq!(app.seeds.positives(&here), ["lib/x.mp3"], "the session's sound is kept while it stays on");
    assert!(app.seeds.frozen(), "Stay close froze the lists");
    app.dj_edit(DjEdit::Sonic { on: false, floor: 48, anchor: dj::SonicAnchor::Locked });
    assert!(!app.dj.sonic);
    assert_eq!(app.seeds.positives(&here), ["lib/x.mp3"], "switched off, the seeds stay (clause 23)");
    app.dj_edit(DjEdit::Sonic { on: true, floor: 99, anchor: dj::SonicAnchor::Locked });
    assert_eq!(app.dj.sonic_min_similarity, dj::SONIC_MAX_SIMILARITY, "held inside the band");

    // Beat matching.
    app.dj_edit(DjEdit::Tempo { on: true, tolerance: 99 });
    assert!(app.dj.bpm);
    assert_eq!(app.dj.bpm_tolerance, dj::BPM_TOLERANCE_MAX);

    // Length: crossed bounds change places; both sides empty — a typed
    // zero is empty too — is Any, which is the window off.
    app.dj_edit(DjEdit::LengthWindow { min: Some(360), max: Some(120), unknown: true });
    assert_eq!((app.dj.length, app.dj.min_seconds, app.dj.max_seconds), (true, 120, 360));
    assert!(app.dj.allow_unknown_length);
    app.dj_edit(DjEdit::LengthWindow { min: None, max: Some(4000), unknown: false });
    assert_eq!(app.dj.length_bounds(), Some((None, Some(4000))), "past the old bar's end, to the second");
    app.dj_edit(DjEdit::LengthWindow { min: None, max: Some(0), unknown: false });
    assert_eq!((app.dj.length, app.dj.min_seconds, app.dj.max_seconds), (false, 0, dj::LENGTH_RAIL_SECONDS));

    // Skip words: the list whole — trimmed, each once whatever its case —
    // and an empty one is the filter off.
    app.dj_edit(DjEdit::Keywords(vec![" live ".into(), "LIVE".into(), "".into(), "remix".into()]));
    assert_eq!(app.dj.keywords, vec!["live", "remix"]);
    assert!(app.dj.keyword_filter);
    app.dj_edit(DjEdit::Keywords(Vec::new()));
    assert!(app.dj.keywords.is_empty() && !app.dj.keyword_filter);
}

#[test]
fn smart_filters_go_with_a_pick_only_to_a_server_that_said_it_has_scores() {
    use crate::api::types::{MoodFilter, MoodScale};
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    let relaxed = MoodFilter::NONE.press(MoodScale::Energy, "relaxed");
    app.dj_edit(DjEdit::Moods(relaxed));
    assert_eq!(app.dj.moods, relaxed);
    let body = |app: &mut App| {
        app.lane.pending = false;
        let effects = app.request_turn();
        serde_json::to_value(dj_request(&effects).expect("a turn").ask.request()).unwrap()
    };
    assert!(body(&mut app).get("moods").is_none(), "the session's ping says no scores");
    let mut info = app.dj_info.clone().expect("the session stands in");
    info.mood_filters = true;
    app.dj_info = Some(info);
    assert_eq!(body(&mut app)["moods"], serde_json::json!({ "energy": "relaxed" }));
    // Before the server has answered at all, the key stays home.
    app.dj_info = None;
    assert!(body(&mut app).get("moods").is_none());
}

#[test]
fn the_rooms_gates_read_the_dj_servers_own_answer() {
    use crate::tui::worker::DjServerInfo;
    let mut app = connected_app();
    app.dj_info = None;
    assert!(app.dj_sonic_gate().is_none() && app.dj_mood_gate().is_none(), "nobody knows yet: nothing is gated");
    let info = |version: &str, discovery: bool, ready: Option<bool>, moods: bool| DjServerInfo {
        version: Some(version.into()),
        discovery,
        discovery_ready: ready,
        libraries: vec!["Music".into()],
        mood_filters: moods,
        auto_dj: None,
    };
    app.dj_info = Some(info("6.10.0", true, Some(true), false));
    assert_eq!(app.dj_sonic_gate(), Some(DjGate::NeedsServer(dj::FLOOR_SONIC)), "the version outranks the flag");
    assert_eq!(app.dj_mood_gate(), Some(DjGate::NoMoodData));
    assert_eq!(app.dj_floor_gate(dj::FLOOR_BATCH), Some(DjGate::NeedsServer(dj::FLOOR_BATCH)));
    assert_eq!(app.dj_floor_gate(dj::FLOOR_FILTERS), None);
    app.dj_info = Some(info("6.33.1", true, Some(false), true));
    assert_eq!(app.dj_sonic_gate(), Some(DjGate::StillScanning));
    assert!(app.dj_mood_gate().is_none());
    app.dj_info = Some(info("6.33.1", false, None, true));
    assert_eq!(app.dj_sonic_gate(), Some(DjGate::DiscoveryOff));
    // A fork's version cannot be compared: it hides nothing.
    app.dj_info = Some(info("velvet", true, None, true));
    assert!(app.dj_sonic_gate().is_none() && app.dj_floor_gate(dj::FLOOR_BATCH).is_none());
}

#[test]
fn recently_played_is_asked_of_the_server_an_opener_is_for_and_a_song_of_it_opens_the_session() {
    let _en = english();
    let mut app = connected_app();
    // Switched on with nothing queued: the question, and the ask for what
    // was played last on the server it is about.
    let effects = app.handle_action(Action::ToggleAutoDj);
    assert!(matches!(effects.as_slice(), [Effect::Api(ApiCmd::DjRecent { identity, .. })] if identity == HOST));
    assert!(app.dj_recent_songs().is_empty(), "out: nothing to offer yet");
    // Another server's answer is not this one's.
    app.apply_event(Event::DjRecent { identity: "http://elsewhere:3000".into(), tracks: vec![track("x")] });
    assert!(app.dj_recent_songs().is_empty());
    app.apply_event(Event::DjRecent { identity: HOST.into(), tracks: vec![track("lib/a.mp3"), track("lib/b.mp3")] });
    assert_eq!(app.dj_recent_songs().len(), 2);
    // A song of it is the seed, on the server it was played on; what is
    // remembered is the way to start, not the song.
    let effects = app.answer_dj_start_recent(1, true);
    assert!(app.dj_chooser.is_none());
    assert_eq!(app.dj_server.as_deref(), Some(HOST));
    assert_eq!(app.queue.items.len(), 1);
    assert_eq!(app.queue.items[0].filepath, "lib/b.mp3");
    assert!(app.queue.items[0].dj.is_none(), "the user's choice wears no badge");
    assert_eq!(app.dj.empty_queue, dj::EmptyQueueStart::Recent);
    assert!(dj_request(&effects).is_some(), "and the followers are asked for");
    assert_eq!(app.dj_home.as_deref(), Some(HOST), "Play from holds where the DJ runs");
    // Remembered, the next empty start asks again, its list to come down.
    app.handle_action(Action::ToggleAutoDj);
    app.queue.items.clear();
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_chooser.as_ref().is_some_and(|chooser| chooser.recent_open));
    assert_eq!(app.dj_recent_songs().len(), 2, "the list in hand stands while the new one is out");
    // An index past the list answers nothing.
    assert!(app.answer_dj_start_recent(9, false).is_empty());
    assert!(app.dj_chooser.is_some());
}

#[test]
fn the_top_up_fires_only_on_a_live_last_row() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::ToggleAutoDj);
    playing(&mut app);

    let effects = app.play_index(0);
    assert!(dj_request(&effects).is_none(), "one track still waiting");
    let effects = app.play_index(1);
    let request = dj_request(&effects).expect("the last row pulls in a turn");
    assert_eq!(request.identity, HOST);
    assert_eq!(request.epoch, app.lane.epoch);
    assert!(app.lane.pending);
    // A second trigger while the first is unanswered must not pile on.
    assert!(app.maybe_autodj().is_empty());

    // Idle index emissions never top up (clause 13); nor does a failure walk.
    app.lane.pending = false;
    app.status.source.clear();
    assert!(app.maybe_autodj().is_empty(), "idle");
    playing(&mut app);
    app.failures = 1;
    assert!(app.maybe_autodj().is_empty(), "walking failed tracks");
    app.failures = 0;
    assert!(!app.maybe_autodj().is_empty());
}

#[test]
fn a_turn_carries_the_lane_and_the_playing_track() {
    let mut app = connected_app();
    app.dj.artist_cooldown = 2;
    app.replace_queue(vec![track_by("a", "Alpha"), track_by("b", "Beta"), track_by("c", "Gamma")]);
    app.handle_action(Action::ToggleAutoDj);
    playing(&mut app);
    app.play_index(0);
    app.play_index(1);
    let effects = app.play_index(2);
    let request = dj_request(&effects).expect("the queue ran out");
    assert!(request.reach.is_none(), "the session's own client");
    assert_eq!(request.ask.recent_artists, vec!["Gamma", "Beta", "Alpha"], "newest first");
    assert_eq!(request.ask.settings.artist_cooldown, 2);
    // The lane's first pick: the song playing joins More like (clause 15)
    // and seeds the turn, since it lives on the DJ's server.
    assert_eq!(request.ask.sonic_seeds, vec!["c"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);
    assert!(!request.ask.opener);
}

#[test]
fn a_batch_lands_in_order_wears_the_badge_and_plays_when_the_queue_ran_dry() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.queue.current = Some(0);
    app.lane.pending = true;

    // The first song is already queued and is skipped; the rest land in order.
    let effects = app.apply_event(pick(app.lane.epoch, vec![track("a"), track("b"), track("c")]));
    let paths: Vec<&str> = app.queue.items.iter().map(|t| t.filepath.as_str()).collect();
    assert_eq!(paths, ["a", "b", "c"]);
    assert!(app.queue.items[0].dj.is_none(), "the user's row wears no badge");
    assert_eq!(app.queue.items[1].dj, Some(crate::tui::app::DjMark { sonic: true }));
    assert_eq!(app.lane.ignore, vec![7], "the cursor is kept for the next turn");
    assert!(!app.lane.pending);
    assert_eq!(
        app.seeds.positives(&app.origin()),
        ["b"],
        "b started, so More like holds b; c joins when it starts (clause 15)"
    );
    // Idle on the last row: the first new row plays at once (clause 14).
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    assert_eq!(app.queue.current, Some(1));
}

#[test]
fn a_reply_from_another_lane_is_dropped_and_so_is_one_after_off() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.lane.pending = true;
    let stale = app.lane.epoch;
    app.lane.reset(); // a queue clear, say
    app.lane.pending = true;
    let effects = app.apply_event(pick(stale, vec![track("late")]));
    assert_eq!(app.queue.items.len(), 1, "the dead lane's track stays out");
    assert!(effects.is_empty());
    assert!(app.lane.pending, "and the live lane's own wait stands");

    let epoch = app.lane.epoch;
    app.handle_action(Action::ToggleAutoDj); // off
    let effects = app.apply_event(pick(epoch + 1, vec![track("later")]));
    assert_eq!(app.queue.items.len(), 1);
    assert!(effects.is_empty());
}

#[test]
fn a_degrade_is_said_once_per_lane_and_an_auth_failure_too() {
    let _en = english();
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    let epoch = app.lane.epoch;
    app.message = None;
    app.apply_event(Event::AutoDjPick {
        epoch,
        songs: vec![track("b")],
        ignore_list: vec![],
        sonic: false,
        note: Some(crate::tui::worker::DjNote::SonicRange),
        failure: None,
    });
    assert!(app.message.as_ref().unwrap().text.contains("similarity range"));
    app.message = None;
    app.apply_event(Event::AutoDjPick {
        epoch,
        songs: vec![track("c")],
        ignore_list: vec![],
        sonic: false,
        note: Some(crate::tui::worker::DjNote::SonicRange),
        failure: None,
    });
    // The second turn is announced as a pick, not as the note again.
    assert!(!app.message.as_ref().unwrap().text.contains("similarity range"), "once per lane");

    app.apply_event(Event::AutoDjPick {
        epoch,
        songs: vec![],
        ignore_list: vec![],
        sonic: false,
        note: None,
        failure: Some(crate::tui::worker::DjFailure::Auth),
    });
    assert!(app.message.as_ref().unwrap().text.contains("session expired"));
    assert!(app.dj_armed(), "the DJ stays armed for the next queue end");
    app.message = None;
    app.apply_event(Event::AutoDjPick {
        epoch,
        songs: vec![],
        ignore_list: vec![],
        sonic: false,
        note: None,
        failure: Some(crate::tui::worker::DjFailure::Network("down".into())),
    });
    assert!(app.message.is_none(), "an offline queue end is normal");
    assert!(app.lane.owed, "and the turn is owed");
}

#[test]
fn switching_on_with_an_empty_queue_asks_and_the_opener_seeds_the_session() {
    let mut app = connected_app();
    let effects = app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_chooser.is_some(), "the opening question");
    assert!(
        matches!(effects.as_slice(), [Effect::Api(ApiCmd::DjRecent { identity, reach: None })] if identity == HOST),
        "and nothing goes out but the ask for what was played last: {effects:?}"
    );
    assert!(app.dj_server.is_none(), "not armed until it is answered");

    // Surprise me: the filtered opener, one song, nothing else.
    let effects = app.handle_action(Action::Activate);
    assert!(app.dj_chooser.is_none());
    let request = dj_request(&effects).expect("the opener goes out");
    assert!(request.ask.opener);
    assert!(request.ask.ignore_list.is_empty());
    assert_eq!(request.identity, HOST);
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert!(body.get("limit").is_none() && body.get("similarTo").is_none());

    let effects = app.apply_event(pick(request.epoch, vec![track("opener")]));
    assert_eq!(app.dj_server.as_deref(), Some(HOST), "the seed arms the DJ");
    assert_eq!(app.queue.items.len(), 1);
    assert_eq!(app.queue.items[0].filepath, "opener");
    assert!(app.queue.items[0].dj.is_some(), "the DJ chose it");
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    assert!(dj_request(&effects).is_some(), "and the followers are asked for (clause 7)");
    assert!(app.lane.followers);
}

#[test]
fn the_openers_failure_leaves_the_dj_off_in_the_records_words() {
    let _en = english();
    let mut app = connected_app();
    app.dj.empty_queue = dj::EmptyQueueStart::Random;
    let effects = app.handle_action(Action::ToggleAutoDj);
    let request = dj_request(&effects).expect("remembered: no question asked");
    app.apply_event(Event::AutoDjPick {
        epoch: request.epoch,
        songs: vec![],
        ignore_list: vec![],
        sonic: false,
        note: None,
        failure: Some(crate::tui::worker::DjFailure::NoMatch),
    });
    assert!(app.dj_server.is_none());
    assert!(app.message.as_ref().unwrap().text.contains("No songs match your Auto DJ filters"));
}

#[test]
fn the_chooser_remembers_when_asked_and_esc_leaves_the_dj_off() {
    let _en = english();
    let mut app = connected_app();
    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::Cancel);
    assert!(app.dj_chooser.is_none() && app.dj_server.is_none(), "dismissed: off");

    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::Down); // Let me choose
    app.handle_action(Action::PickerToggle); // remember this
    app.handle_action(Action::Activate);
    assert_eq!(app.dj.empty_queue, dj::EmptyQueueStart::Pick, "remembered");
    assert_eq!(app.capture, Some(Capture::DjSeed), "the library, under the banner");
    assert!(app.message.as_ref().unwrap().text.contains("Pick the opening song"));
    assert!(app.dj_server.is_none(), "not before a row lands");
    // Esc on the road leaves it off.
    app.handle_action(Action::Cancel);
    assert!(app.capture.is_none() && app.dj_server.is_none());
}

#[test]
fn let_me_choose_arms_on_the_row_that_lands() {
    let mut app = connected_app();
    app.dj.empty_queue = dj::EmptyQueueStart::Pick;
    app.handle_action(Action::ToggleAutoDj);
    assert_eq!(app.capture, Some(Capture::DjSeed));
    browsing(&mut app, &["one", "two"], 1);
    let effects = app.handle_action(Action::Activate);
    assert_eq!(app.dj_server.as_deref(), Some(HOST));
    assert_eq!(app.queue.items.len(), 1);
    assert_eq!(app.queue.items[0].filepath, "two");
    assert!(app.queue.items[0].dj.is_none(), "the user chose it");
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));
    assert!(app.capture.is_none());
}

#[test]
fn a_removed_server_takes_its_dj_with_it() {
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.drop_server_items(HOST);
    assert!(app.dj_server.is_none());
}

#[test]
fn the_djs_tunnel_server_is_a_target_while_armed_and_its_turn_is_owed_until_it_serves() {
    let mut app = connected_app();
    app.servers.push(faraway());
    app.replace_queue(vec![track("a")]);
    app.dj_server = Some("mstream+iroh://faraway".into());
    assert!(app.tunnel_targets().contains("mstream+iroh://faraway"), "tunnel follows the DJ");

    playing(&mut app);
    app.queue.current = Some(0);
    app.tunnels.insert("mstream+iroh://faraway".into(), crate::tui::app::TunnelState::Dialling);
    assert!(app.maybe_autodj().is_empty(), "nothing to ask while it dials");
    assert!(app.lane.owed);

    let effects = app.apply_event(Event::TunnelUp {
        id: "mstream+iroh://faraway".into(),
        local_url: "http://127.0.0.1:5555".into(),
        local_token: "lt".into(),
    });
    let request = dj_request(&effects).expect("the owed turn goes out");
    let reach = request.reach.as_ref().expect("over the tunnel's bridge");
    assert_eq!(reach.base, "http://127.0.0.1:5555");
    assert_eq!(reach.local_token.as_deref(), Some("lt"));
    assert!(dj_probe_effect(&effects).is_some(), "and the server is probed");
    assert!(!app.lane.owed);
}

/// The queue ran out while the DJ's server did not answer, and the turn that
/// failed was owed. Only a tunnel that came up asked for it again: with a
/// server at an address of its own, connected once more by Try again, nothing
/// played until the user started a song.
#[test]
fn an_owed_turn_is_asked_for_as_the_djs_server_is_connected_again() {
    let owing = || {
        let mut app = connected_app();
        app.servers.push(KnownServer { id: OFFICE.into(), token: Some("ot".into()), pairing: None, ..faraway() });
        app.adopt_server(office_session(), None);
        app.apply_event(did_not_answer(OFFICE));
        app.queue.push(at(OFFICE, "music/last.mp3"));
        app.queue.current = Some(0);
        let epoch = dj_request(&app.arm_dj(OFFICE.into())).expect("asked at its own address").epoch;
        app.apply_event(Event::AutoDjPick {
            epoch,
            songs: vec![],
            ignore_list: vec![],
            sonic: false,
            note: None,
            failure: Some(crate::tui::worker::DjFailure::Network("down".into())),
        });
        assert!(app.lane.owed);
        app
    };

    // Try again, and it answers: the session's own client asks, once it is
    // seated there.
    let mut app = owing();
    assert_eq!(connects(&app.reconnect()), [(OFFICE.to_string(), None, Some("ot".to_string()))]);
    let effects = app.apply_event(connected_to(OFFICE, OFFICE, "ot"));
    let seat = effects.iter().position(|e| matches!(e, Effect::Api(ApiCmd::Seat { .. })));
    let turn = effects.iter().position(|e| matches!(e, Effect::Api(ApiCmd::AutoDj(turn)) if turn.reach.is_none()));
    assert!(seat.is_some() && seat < turn && !app.lane.owed, "{effects:?}");

    // Another one that is connected is no news of it.
    let mut app = owing();
    app.adopt_server(attic_session(), None);
    let effects = app.apply_event(connected_to(ATTIC, ATTIC, "at"));
    assert!(app.connected && dj_request(&effects).is_none() && app.lane.owed, "{effects:?}");
}

#[test]
fn the_dj_tab_only_offers_rows_the_settings_and_the_server_allow() {
    let mut app = connected_app();
    let rows = app.dj_panel.rows.clone();
    assert!(rows.contains(&DjRow::Strictness) && rows.contains(&DjRow::Anchor), "sonic is on by default");
    assert!(rows.contains(&DjRow::Bpm) && !rows.contains(&DjRow::Tolerance), "a switch off hides its detail");
    assert!(rows.contains(&DjRow::Rating) && !rows.contains(&DjRow::Sources));

    app.dj.sonic = false;
    app.dj.bpm = true;
    app.dj_panel.rebuild(&app.dj, None, false);
    let rows = &app.dj_panel.rows;
    assert!(!rows.contains(&DjRow::Strictness) && rows.contains(&DjRow::Tolerance));

    // A server known to predate the filters hides them; two libraries want
    // a Sources row; a peer has no rating.
    let info = crate::tui::worker::DjServerInfo {
        version: Some("6.6.0".into()),
        discovery: false,
        discovery_ready: None,
        libraries: vec!["Music".into(), "Audiobooks".into()],
        mood_filters: false,
        auto_dj: None,
    };
    app.dj_panel.rebuild(&app.dj, Some(&info), true);
    let rows = &app.dj_panel.rows;
    assert!(!rows.contains(&DjRow::Bpm) && !rows.contains(&DjRow::Harmonic) && !rows.contains(&DjRow::Genres));
    assert!(rows.contains(&DjRow::Sources) && !rows.contains(&DjRow::Rating));
    assert!(rows.contains(&DjRow::Sample), "Preview stays");
}

// ── Track actions ───────────────────────────────────────────────────────────

fn rated(path: &str, rating: Option<u32>) -> Track {
    let mut t = track(path);
    t.metadata.rating = rating;
    t
}

#[test]
fn a_rating_patches_every_copy_at_once_and_a_refusal_reverts_it() {
    let _en = english();
    let mut app = connected_app();
    let t = rated("lib/a.mp3", Some(4));
    app.push_queue(t.clone());
    app.files.set(vec![Entry::Track { label: "a".into(), track: Box::new(t.clone()) }]);
    let origin = app.origin();
    let effects = app.rate_track(&origin, "lib/a.mp3", Some(8));
    assert!(
        matches!(effects.as_slice(), [Effect::Api(ApiCmd::RateSong { filepath, rating: Some(8), seq: 1, .. })] if filepath == "lib/a.mp3"),
        "{effects:?}"
    );
    assert_eq!(app.queue.items[0].metadata.rating, Some(8), "the queue's copy changed at once");
    assert!(matches!(&app.files.entries[0], Entry::Track { track, .. } if track.metadata.rating == Some(8)), "the pane's too");
    app.apply_event(Event::Rated { filepath: "lib/a.mp3".into(), rating: Some(8), seq: 1, error: Some("boom".into()) });
    assert_eq!(app.queue.items[0].metadata.rating, Some(4), "refused: the previous value is back");
    assert!(app.message.as_ref().unwrap().text.contains("Could not save rating"));
}

/// Search's hits are copies like any other: a class is made of them each
/// time it is opened. Rated on the class's own rows alone, a song had its
/// old stars back as soon as the class was left and opened again, and under
/// the other classes it was found by it never had the new ones.
#[test]
fn a_rating_given_in_search_stands_when_its_class_is_opened_again_and_in_the_others() {
    use crate::api::types::SearchTrack;
    let mut app = connected_app();
    let hit = |path: &str| SearchTrack {
        name: "Vela - Moonstruck".into(),
        filepath: path.into(),
        metadata: TrackMetadata {
            title: Some("Moonstruck".into()),
            artist: Some("Vela".into()),
            rating: Some(4),
            ..Default::default()
        },
        ..Default::default()
    };
    searched(&mut app, "moon");
    let results = SearchResults {
        title: vec![hit("lib/a.mp3"), hit("lib/b.mp3")],
        files: vec![hit("lib/a.mp3")],
        lyrics: vec![hit("lib/a.mp3")],
        ..Default::default()
    };
    app.apply_event(Event::SearchResults { generation: app.session_gen(), query: "moon".into(), results: Box::new(results) });
    // The class at `row` of the menu, opened: its songs' ratings.
    let opened = |app: &mut App, row: usize| -> Vec<Option<u32>> {
        app.search.state.select(Some(row));
        app.handle_action(Action::Activate);
        let rows = app.search.entries.iter();
        rows.filter_map(|e| match e {
            Entry::Track { track, .. } => Some(track.metadata.rating),
            _ => None,
        })
        .collect()
    };
    assert_eq!(opened(&mut app, 0), [Some(4), Some(4)]);
    let origin = app.origin();
    app.rate_track(&origin, "lib/a.mp3", Some(10));
    app.handle_action(Action::Back);
    assert_eq!(opened(&mut app, 0), [Some(10), Some(4)], "Titles again, and its other song as it was");
    for other in [1, 2] {
        app.handle_action(Action::Back);
        assert_eq!(opened(&mut app, other), [Some(10)], "class {other}");
    }
    // Refused, the old one is back in all of them.
    app.apply_event(Event::Rated { filepath: "lib/a.mp3".into(), rating: Some(10), seq: 1, error: Some("boom".into()) });
    for class in [0, 1, 2] {
        app.handle_action(Action::Back);
        assert_eq!(opened(&mut app, class)[0], Some(4), "class {class}");
    }
}

#[test]
fn the_latest_rating_wins_over_an_older_refusal() {
    let mut app = connected_app();
    app.push_queue(rated("lib/a.mp3", Some(2)));
    let origin = app.origin();
    app.rate_track(&origin, "lib/a.mp3", Some(6));
    app.rate_track(&origin, "lib/a.mp3", Some(10));
    app.apply_event(Event::Rated { filepath: "lib/a.mp3".into(), rating: Some(6), seq: 1, error: Some("late".into()) });
    assert_eq!(app.queue.items[0].metadata.rating, Some(10), "the newer write stands");
    app.apply_event(Event::Rated { filepath: "lib/a.mp3".into(), rating: Some(10), seq: 2, error: None });
    assert_eq!(app.queue.items[0].metadata.rating, Some(10));
    assert!(app.rating_writes.is_empty(), "both writes are accounted for");
}

#[test]
fn a_peers_track_takes_no_rating_and_no_playlist() {
    let mut app = connected_app();
    let peer = Origin { server: "http://parent:3000".into(), peer: Some(3) };
    assert!(app.rate_track(&peer, "lib/a.mp3", Some(8)).is_empty());
    assert!(app.add_to_playlist(&peer, "lib/a.mp3", "Mix").is_empty());
}

#[test]
fn adding_to_a_playlist_asks_the_tracks_server_and_says_so() {
    let _en = english();
    let mut app = connected_app();
    let origin = app.origin();
    let effects = app.add_to_playlist(&origin, "lib/a.mp3", " Mix ");
    assert!(
        matches!(effects.as_slice(), [Effect::Api(ApiCmd::AddToPlaylist { playlist, song, .. })] if playlist == "Mix" && song == "lib/a.mp3"),
        "{effects:?}"
    );
    app.apply_event(Event::AddedToPlaylist { playlist: "Mix".into(), error: None });
    assert_eq!(app.message.as_ref().unwrap().text, "Added to Mix");
    app.apply_event(Event::AddedToPlaylist { playlist: "Mix".into(), error: Some("boom".into()) });
    assert!(app.message.as_ref().unwrap().text.starts_with("Couldn't add to the playlist"));
}

#[test]
fn the_tabs_keyword_row_takes_typed_words_and_x_removes_the_last() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Keywords).unwrap();
    app.handle_action(Action::Activate);
    assert_eq!(app.dj_keyword.as_deref(), Some(""), "Enter opens the entry");
    for c in "live".chars() {
        app.handle_action(Action::Input(c));
    }
    app.handle_action(Action::Submit);
    assert_eq!(app.dj.keywords, vec!["live"]);
    assert!(app.dj.keyword_filter, "a word switches the filter on");
    assert_eq!(app.dj_keyword.as_deref(), Some(""), "ready for the next word");
    app.handle_action(Action::Submit);
    assert!(app.dj_keyword.is_none(), "Enter on nothing leaves");
    app.handle_action(Action::Activate);
    app.handle_action(Action::Cancel);
    assert!(app.dj_keyword.is_none(), "Esc leaves");
    app.handle_action(Action::RemoveFromQueue);
    assert!(app.dj.keywords.is_empty(), "x takes the last word back");
    assert_eq!(app.now_tab(), NowTab::AutoDj, "still on the tab");
}

#[test]
fn a_failed_genres_load_ends_the_pickers_loading_with_the_reason() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Genres).unwrap();
    app.handle_action(Action::Activate);
    assert!(app.dj_panel.genres.as_ref().is_some_and(|p| p.loading), "Enter opens the picker, loading");
    app.apply_event(Event::GenresFailed { seq: app.dj_panel.genres_seq, why: "boom".into() });
    let picker = app.dj_panel.genres.as_ref().unwrap();
    assert!(!picker.loading, "no longer loading");
    assert_eq!(picker.failed.as_deref(), Some("boom"));
}

#[test]
fn adjusting_a_row_changes_the_setting_it_names() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    let go = |app: &mut App, row: DjRow| {
        app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == row).unwrap();
    };
    go(&mut app, DjRow::SongsPerFetch);
    app.handle_action(Action::NowRight);
    assert_eq!(app.dj.songs_per_fetch, 5);
    for _ in 0..40 {
        app.handle_action(Action::NowRight);
    }
    assert_eq!(app.dj.songs_per_fetch, dj::SONGS_PER_FETCH_MAX, "clamped at the top");
    for _ in 0..40 {
        app.handle_action(Action::NowLeft);
    }
    assert_eq!(app.dj.songs_per_fetch, 1, "and at the bottom");

    go(&mut app, DjRow::Strictness);
    app.handle_action(Action::NowRight);
    assert_eq!(app.dj.sonic_min_similarity, 0.6, "a step of .05");
    for _ in 0..20 {
        app.handle_action(Action::NowRight);
    }
    assert_eq!(app.dj.sonic_min_similarity, dj::SONIC_MAX_SIMILARITY);

    go(&mut app, DjRow::Bpm);
    app.handle_action(Action::NowRight);
    assert!(app.dj.bpm && app.dj_panel.rows.contains(&DjRow::Tolerance), "the switch reveals its detail");
    go(&mut app, DjRow::Tolerance);
    app.handle_action(Action::NowLeft);
    assert_eq!(app.dj.bpm_tolerance, 7);

    go(&mut app, DjRow::Length);
    app.handle_action(Action::Activate);
    assert!(app.dj.length);
    go(&mut app, DjRow::Shortest);
    app.handle_action(Action::NowRight);
    assert_eq!(app.dj.min_seconds, 15, "fifteen-second steps");
    assert!(app.dj_panel.rows.contains(&DjRow::UnknownLength), "a real bound reveals the unknown row");
}

#[test]
fn dj_tab_settings_are_remembered() {
    let mut app = connected_app();
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::SongsPerFetch).unwrap();
    app.handle_action(Action::NowRight); // five songs a turn
    let saved = app.prefs();
    assert_eq!(saved.dj.songs_per_fetch, 5);
    let restored = App::new(None, None, None).with_prefs(&saved);
    assert_eq!(restored.dj, app.dj);
}

#[test]
fn the_sources_chooser_keeps_one_library_on() {
    let _en = english();
    let mut app = connected_app();
    app.servers.push(KnownServer {
        id: HOST.into(),
        name: "host".into(),
        token: None,
        username: None,
        self_signed: false,
        peer: None,
        pairing: None,
        dj: Default::default(),
    });
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(crate::tui::worker::DjServerInfo {
        version: Some("6.28.0".into()),
        discovery: true,
        discovery_ready: Some(true),
        libraries: vec!["Music".into(), "Audiobooks".into()],
        mood_filters: false,
        auto_dj: None,
    });
    app.dj_panel.rebuild(&app.dj, app.dj_info.as_ref(), false);
    on_the_dj_tab(&mut app);
    app.dj_panel.row = app.dj_panel.rows.iter().position(|r| *r == DjRow::Sources).unwrap();
    app.handle_action(Action::Activate);
    assert!(app.dj_panel.sources.is_some());
    let effects = app.handle_action(Action::PickerToggle); // Music off
    assert_eq!(app.dj_sources_off(), vec!["Music"]);
    assert!(matches!(effects.as_slice(), [Effect::SaveDjLibrary { server, .. }] if server == HOST));
    app.handle_action(Action::Down);
    let effects = app.handle_action(Action::PickerToggle); // Audiobooks off too?
    assert!(effects.is_empty());
    assert_eq!(app.dj_sources_off(), vec!["Music"], "the last source stays on");
    assert!(app.message.as_ref().unwrap().text.contains("At least one source"));
}

// ── Auto DJ's seeds (auto-dj.md, clauses 23 and 64–66) ──────────────────────

/// What a current mStream says of itself, negatives (`features.autoDj`)
/// included.
fn takes_negatives() -> crate::tui::worker::DjServerInfo {
    crate::tui::worker::DjServerInfo {
        version: Some("6.34.0".into()),
        discovery: true,
        discovery_ready: Some(true),
        libraries: vec!["Music".into()],
        mood_filters: false,
        auto_dj: Some(1),
    }
}

/// A seed's key on the test server.
fn seed(path: &str) -> SeedKey {
    SeedKey::new(&Origin { server: HOST.into(), peer: None }, path)
}

/// The DJ armed on the session's server, which takes negatives: the user's
/// `a`, then a turn's `picks` landed — the first of them playing, as the
/// queue had run dry, and so More like's first row.
fn seeded(picks: &[&str]) -> App {
    let mut app = stats_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    app.apply_event(pick(app.lane.epoch, picks.iter().map(|p| track(p)).collect()));
    app
}

/// What the open play session has heard, set by hand.
fn heard(app: &mut App, ms: u64) {
    app.stats.session.as_mut().expect("a play session is open").played_ms = ms;
}

fn queue_paths(app: &App) -> Vec<&str> {
    app.queue.items.iter().map(|t| t.filepath.as_str()).collect()
}

fn sample_request(effects: &[Effect]) -> Option<&crate::tui::worker::DjRequest> {
    effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::AutoDjSample { request, .. }) => Some(request.as_ref()),
        _ => None,
    })
}

fn known_server(id: &str) -> KnownServer {
    KnownServer {
        id: id.into(),
        name: id.into(),
        token: None,
        username: None,
        self_signed: false,
        peer: None,
        pairing: None,
        dj: Default::default(),
    }
}

#[test]
fn a_dj_pick_joins_more_like_as_it_starts_once_and_only_this_lanes() {
    let mut app = seeded(&["b", "c"]);
    let here = app.origin();
    assert_eq!(app.seeds.positives(&here), ["b"], "b started; c is only queued (clause 15)");
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Pick);
    assert!(!app.seeds.more_like[0].pinned);

    // The same row starting again — a probe's retry, a repeat-one replay —
    // is the same track: nothing moves.
    app.seeds.push_pick(seed("x"), track("x"), SeedFrom::Pick, crate::clock::Instant::now());
    app.play_index(1);
    assert_eq!(app.seeds.positives(&here), ["x", "b"], "once per track");
    app.play_index(2);
    assert_eq!(app.seeds.positives(&here), ["c", "x", "b"]);
    app.play_index(0);
    assert_eq!(app.seeds.positives(&here), ["c", "x", "b"], "the user's own row never joins");

    // A DJ row this lane never queued — an earlier lane's, a restored
    // queue's — never joins either.
    app.queue.push(Queued { origin: here.clone(), dj: Some(DjMark { sonic: true }), track: track("restored") });
    app.play_index(3);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("restored")));

    // Stay close pushes nothing; nor does a DJ that is off.
    let mut app = seeded(&["b", "c", "d"]);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.play_index(2);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("c")), "Stay close");
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    app.handle_action(Action::ToggleAutoDj);
    assert!(!app.dj_armed());
    app.play_index(3);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("d")), "off");
}

#[test]
fn a_blend_into_a_pick_is_its_start_and_the_top_up_already_holds_it() {
    let mut app = seeded(&["b", "c"]);
    app.crossfade = 6.0;
    let url = played_url(&app.play_index(1));
    let status = PlayerStatus { source: url.clone(), playing: true, ..Default::default() };
    let announced = announced_url(&app.apply_event(Event::Status(status))).expect("c is announced");
    let effects = app.apply_event(Event::HandedOver { from: url, to: announced });
    assert_eq!(app.queue.current, Some(2));
    let request = dj_request(&effects).expect("the last row asks the top-up");
    assert_eq!(request.ask.sonic_seeds, ["c", "b"], "c joined before the turn was built (clause 15)");
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert!(body.get("lessLike").is_none(), "no negatives, no key");
}

#[test]
fn a_seeded_start_holds_to_its_first_song_in_either_mode_and_stay_close_pins_a_chosen_one() {
    // Drift: the first song is More like's first row — and the followers,
    // the lane's first pick, find it there already (clause 15).
    let mut app = connected_app();
    app.dj.empty_queue = dj::EmptyQueueStart::Pick;
    app.handle_action(Action::ToggleAutoDj);
    browsing(&mut app, &["one", "two"], 1);
    let effects = app.handle_action(Action::Activate);
    assert_eq!(app.seeds.positives(&app.origin()), ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["two"]);

    // Stay close where the Seeds sheet shows the pin: a song the user chose
    // joins More like pinned, as Add song would (decision 37), and the lane
    // holds to it.
    let mut app = connected_app().with_seeds_sheet(true);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.dj.empty_queue = dj::EmptyQueueStart::Pick;
    app.handle_action(Action::ToggleAutoDj);
    browsing(&mut app, &["one", "two"], 1);
    let effects = app.handle_action(Action::Activate);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.positives(&app.origin()), ["two"]);
    assert!(app.seeds.more_like[0].pinned, "pinned, the user's own");
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Manual);
    assert!(app.lane.stay_anchored);

    // The TUI shows no pin: the first real pick holds to it as Stay close's
    // one song (decision 41).
    let mut app = connected_app();
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.dj.empty_queue = dj::EmptyQueueStart::Pick;
    app.handle_action(Action::ToggleAutoDj);
    browsing(&mut app, &["one", "two"], 1);
    let effects = app.handle_action(Action::Activate);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["two"]);
    let rows: Vec<(&str, bool, SeedFrom)> =
        app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.pinned, s.from)).collect();
    assert_eq!(rows, [("two", false, SeedFrom::Anchor)], "unpinned, Stay close's one song");
    assert!(app.lane.stay_anchored);
}

#[test]
fn drift_falls_back_on_the_playing_song_but_never_a_less_like_one() {
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).unwrap().ask.sonic_seeds, ["b"], "no row: the playing song");
    app.seeds.add_manual(SeedList::LessLike, seed("b"), track("b"), crate::clock::Instant::now());
    app.lane.pending = false;
    let effects = app.request_turn();
    let ask = &dj_request(&effects).unwrap().ask;
    assert!(ask.sonic_seeds.is_empty(), "a Less like song never stands in");
    assert_eq!(ask.less_like, ["b"]);
}

#[test]
fn stay_close_holds_to_one_song_on_a_real_turn_and_previews_it_without_keeping_it() {
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    // Preview shows what the next pick would hold to, and keeps nothing.
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["b"]);
    assert!(app.seeds.more_like.is_empty() && !app.lane.stay_anchored);
    // The real turn admits it, once.
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).unwrap().ask.sonic_seeds, ["b"]);
    assert_eq!(app.seeds.positives(&app.origin()), ["b"]);
    assert!(app.lane.stay_anchored);

    // Every row removed: no positives at all — and nothing comes back —
    // while the negatives still go.
    app.seeds.add_manual(SeedList::LessLike, seed("z"), track("z"), crate::clock::Instant::now());
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.lane.pending = false;
    let effects = app.request_turn();
    let body = serde_json::to_value(dj_request(&effects).unwrap().ask.request()).unwrap();
    assert!(body.get("similarTo").is_none() && body.get("minSimilarity").is_none(), "{body}");
    assert_eq!(body["lessLike"], serde_json::json!(["z"]));
    assert!(app.seeds.more_like.is_empty(), "nothing is added back");

    // Into Stay close again: the admission is re-armed.
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    assert!(!app.lane.stay_anchored);
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).unwrap().ask.sonic_seeds, ["b"]);
}

#[test]
fn every_way_to_the_mode_freezes_and_thaws_the_lists_with_it() {
    let mut app = connected_app();
    let agree = |app: &App| app.seeds.frozen() == (app.dj.sonic_anchor == dj::SonicAnchor::Locked);
    assert!(agree(&app) && !app.seeds.frozen());
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    assert!(agree(&app) && app.seeds.frozen(), "the Seeds sheet");
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    assert!(agree(&app) && !app.seeds.frozen());
    app.dj_edit(DjEdit::Step(DjRow::Anchor, 1));
    assert!(agree(&app) && app.seeds.frozen(), "the TUI's Anchor row");
    app.dj_edit(DjEdit::Step(DjRow::Anchor, -1));
    assert!(agree(&app) && !app.seeds.frozen());
    app.dj_edit(DjEdit::Sonic { on: true, floor: 55, anchor: dj::SonicAnchor::Locked });
    assert!(agree(&app) && app.seeds.frozen(), "a Sonic edit naming another mode");
    app.dj_edit(DjEdit::Sonic { on: true, floor: 60, anchor: dj::SonicAnchor::Locked });
    assert!(agree(&app) && app.seeds.frozen(), "and one naming the same");
    let stay = crate::config::PlayerPrefs {
        dj: crate::config::AutoDjPrefs { sonic_anchor: "locked".into(), ..Default::default() },
        ..Default::default()
    };
    let loaded = App::new(Some(HOST.into()), None, None).with_prefs(&stay);
    assert!(agree(&loaded) && loaded.seeds.frozen(), "a Stay close file loads frozen");
}

#[test]
fn negatives_go_only_to_a_server_that_said_it_takes_them_and_never_on_the_opener() {
    use crate::tui::worker::DjServerInfo;
    let mut app = seeded(&["b", "c"]);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, crate::clock::Instant::now());
    let less_like = |app: &mut App| {
        app.lane.pending = false;
        let effects = app.request_turn();
        dj_request(&effects).unwrap().ask.less_like.clone()
    };
    assert_eq!(less_like(&mut app), ["s"]);
    let gates = [
        ("autoDj 0", DjServerInfo { auto_dj: Some(0), ..takes_negatives() }),
        ("no probe answered", DjServerInfo { auto_dj: None, ..takes_negatives() }),
        ("readiness unsaid", DjServerInfo { discovery_ready: None, ..takes_negatives() }),
        ("still scanning", DjServerInfo { discovery_ready: Some(false), ..takes_negatives() }),
        ("discovery off", DjServerInfo { discovery: false, ..takes_negatives() }),
    ];
    for (why, info) in gates {
        app.dj_info = Some(info);
        assert!(less_like(&mut app).is_empty(), "{why}");
    }
    app.dj_info = Some(takes_negatives());
    app.dj.sonic = false;
    assert!(less_like(&mut app).is_empty(), "sonic off");
    app.dj.sonic = true;
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    assert_eq!(less_like(&mut app), ["s"], "Stay close sends them too");

    // The opener: the library's filters and nothing else (clause 3).
    app.lane.pending = false;
    let effects = app.dj_surprise();
    let request = dj_request(&effects).expect("the opener");
    assert!(request.ask.opener);
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert!(body.get("lessLike").is_none(), "{body}");
}

#[test]
fn needs_a_newer_server_waits_for_a_probe_that_said_so() {
    use crate::tui::worker::DjServerInfo;
    let mut app = connected_app();
    assert!(!app.dj_lacks_negatives() && !app.dj_takes_negatives(), "nobody knows yet");
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_info.is_some(), "the session's provisional answer");
    assert!(!app.dj_lacks_negatives() && !app.dj_takes_negatives(), "it says nothing of negatives");
    app.dj_info = Some(DjServerInfo { auto_dj: Some(0), ..takes_negatives() });
    assert!(app.dj_lacks_negatives() && !app.dj_takes_negatives());
    app.dj_info = Some(takes_negatives());
    assert!(!app.dj_lacks_negatives() && app.dj_takes_negatives());
}

#[test]
fn a_quick_skip_of_a_dj_pick_leaves_more_like_and_with_learn_joins_less_like() {
    let mut app = seeded(&["b", "c", "d", "e"]);
    let here = app.origin();
    heard(&mut app, 5_000);
    let effects = app.handle_action(Action::NextTrack);
    assert_eq!(app.queue.current, Some(2));
    assert_eq!(app.seeds.positives(&here), ["c"], "b left More like, Learn off and all");
    assert!(app.seeds.less_like.is_empty(), "Learn from skips is off by default");
    assert!(dj_request(&effects).is_none(), "nothing to re-roll");

    app.dj_edit(DjEdit::LearnSkips(true));
    heard(&mut app, 5_000);
    let effects = app.handle_action(Action::NextTrack);
    assert_eq!(app.seeds.negatives(&here), ["c"]);
    assert_eq!(app.seeds.positives(&here), ["d"]);
    assert_eq!(app.lane.skip_gen, 1);
    let request = dj_request(&effects).expect("the learned skip re-rolls the rows ahead");
    assert_eq!(request.ask.less_like, ["c"]);

    // A pin in More like holds: the song stays, and nothing is learned.
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    app.dj_edit(DjEdit::SeedPin { list: SeedList::MoreLike, key: seed("b"), pinned: true });
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(app.seeds.holds(SeedList::MoreLike, &seed("b")) && app.seeds.less_like.is_empty());
}

#[test]
fn only_a_next_off_a_short_listen_that_moves_on_is_a_quick_skip() {
    let quiet = |app: &App| app.seeds.less_like.is_empty() && app.seeds.holds(SeedList::MoreLike, &seed("b"));
    let learning = |picks: &[&str]| {
        let mut app = seeded(picks);
        app.dj_edit(DjEdit::LearnSkips(true));
        app
    };
    // A play by the server's rule, or a mis-click.
    let mut app = learning(&["b", "c"]);
    heard(&mut app, 30_000);
    app.handle_action(Action::NextTrack);
    assert!(quiet(&app), "thirty seconds is a play");
    let mut app = learning(&["b", "c"]);
    heard(&mut app, 999);
    app.handle_action(Action::NextTrack);
    assert!(quiet(&app), "under a second");
    // Repeat-one: the Next moves here, but it is no skip.
    let mut app = learning(&["b", "c"]);
    app.queue.repeat = Repeat::One;
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert_eq!(app.queue.current, Some(2));
    assert!(quiet(&app), "repeat-one");
    // The last row, and a wrap.
    let mut app = learning(&["b"]);
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(quiet(&app), "the last row");
    let mut app = learning(&["b"]);
    app.queue.repeat = Repeat::All;
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert_eq!(app.queue.current, Some(0));
    assert!(quiet(&app), "a wrap");
    // A queue-row tap and the error walk are not skips at all.
    let mut app = learning(&["b", "c"]);
    heard(&mut app, 5_000);
    app.play_index(2);
    assert!(app.seeds.less_like.is_empty(), "a tap");
    let mut app = learning(&["b", "c"]);
    heard(&mut app, 5_000);
    app.skip_failed(None);
    assert!(quiet(&app), "the error walk");
    // The user's own row; and Stay close.
    let mut app = learning(&["b", "c"]);
    app.play_index(0);
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(quiet(&app), "the user's row");
    let mut app = learning(&["b", "c"]);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(quiet(&app), "Stay close");
}

#[test]
fn a_re_skip_restarts_the_clock_but_changes_nothing_the_server_reads() {
    let mut app = seeded(&["b", "c", "d"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    let earlier = crate::clock::Instant::now();
    app.seeds.quick_skip(&seed("b"), &track("b"), true, earlier);
    app.seeds.quick_skip(&seed("x"), &track("x"), true, earlier);
    assert_eq!(app.seeds.negatives(&app.origin()), ["x", "b"]);
    // A turn is out when the skip comes.
    app.lane.pending = false;
    assert!(dj_request(&app.request_turn()).is_some());
    let epoch = app.lane.epoch;
    heard(&mut app, 5_000);
    let before = crate::clock::Instant::now();
    let effects = app.handle_action(Action::NextTrack);
    assert_eq!(app.seeds.negatives(&app.origin()), ["b", "x"], "newest again");
    assert!(app.seeds.less_like[0].since >= before, "its clock restarted");
    assert_eq!(app.lane.skip_gen, 0, "the same set: no re-roll");
    assert!(dj_request(&effects).is_none());
    // So the pick already out is no stale one: it lands.
    app.apply_event(pick(epoch, vec![track("f")]));
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d", "f"]);
}

#[test]
fn a_learned_skip_re_rolls_the_djs_rows_ahead_and_never_the_users() {
    let mut app = seeded(&["b", "c"]);
    app.queue.push(item("d"));
    app.apply_event(pick(app.lane.epoch, vec![track("e")]));
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d", "e"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    heard(&mut app, 5_000);
    let effects = app.handle_action(Action::NextTrack);
    let request = dj_request(&effects).expect("the re-roll is asked at once");
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert_eq!(body["lessLike"], serde_json::json!(["b"]));
    assert_eq!(body["similarTo"], serde_json::json!(["c"]), "c started before the turn was built");
    app.apply_event(pick(app.lane.epoch, vec![track("x"), track("y")]));
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d", "x", "y"], "e became x, y appended, d stayed");
    assert!(app.queue.items[4].dj.is_some() && app.queue.items[3].dj.is_none());
    assert_eq!(app.lane.reroll_gen, app.lane.skip_gen, "the debt is settled");
    // The next landing is an ordinary one: it appends.
    app.apply_event(pick(app.lane.epoch, vec![track("z")]));
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d", "x", "y", "z"]);
}

#[test]
fn a_re_roll_never_lands_a_song_twice() {
    // X and Y were queued by an earlier lane: not in this lane's cursor, so
    // the server may serve one of them again.
    let setup = || {
        let mut app = seeded(&["p", "q"]);
        let here = app.origin();
        for path in ["X", "Y"] {
            app.queue.push(Queued { origin: here.clone(), dj: Some(DjMark { sonic: true }), track: track(path) });
        }
        app.dj_edit(DjEdit::LearnSkips(true));
        heard(&mut app, 5_000);
        let effects = app.handle_action(Action::NextTrack);
        assert!(dj_request(&effects).is_some());
        app
    };
    let mut app = setup();
    assert_eq!(seeds::reroll_slots(&app.queue.items, app.queue.current, false), [3, 4]);
    app.apply_event(pick(app.lane.epoch, vec![track("Y")]));
    assert_eq!(queue_paths(&app), ["a", "p", "q", "X", "Y"], "Y keeps its own place");
    assert_eq!(app.lane.reroll_gen, app.lane.skip_gen);
    let mut app = setup();
    app.apply_event(pick(app.lane.epoch, vec![track("Y"), track("Z")]));
    assert_eq!(queue_paths(&app), ["a", "p", "q", "Z", "Y"], "X became Z; Y stayed");
}

#[test]
fn a_re_roll_appends_with_no_playing_row_or_under_shuffle() {
    let out = || {
        let mut app = seeded(&["b", "c", "d"]);
        app.dj_edit(DjEdit::LearnSkips(true));
        heard(&mut app, 5_000);
        assert!(dj_request(&app.handle_action(Action::NextTrack)).is_some());
        app
    };
    // The playing row was removed while the re-roll was out.
    let mut app = out();
    app.queue.remove(2);
    assert_eq!(app.queue.current, None);
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    assert_eq!(queue_paths(&app), ["a", "b", "d", "x"], "nothing replaced");
    // Shuffle switched on meanwhile.
    let mut app = out();
    app.queue.shuffle = true;
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d", "x"], "nothing dropped under shuffle");
    // A learned skip under shuffle teaches the lists and re-rolls nothing.
    let mut app = seeded(&["b", "c", "d"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    app.queue.shuffle = true;
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert_eq!(app.seeds.negatives(&app.origin()), ["b"]);
    assert_eq!(app.lane.skip_gen, 0);
}

#[test]
fn a_pick_asked_before_a_learned_skip_is_asked_again() {
    let mut app = seeded(&["b", "c", "d"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    app.lane.pending = false;
    assert!(dj_request(&app.request_turn()).is_some());
    let epoch = app.lane.epoch;
    let cursor = app.lane.ignore.clone();
    heard(&mut app, 5_000);
    let effects = app.handle_action(Action::NextTrack);
    assert!(dj_request(&effects).is_none(), "one turn out at a time");
    let stale = Event::AutoDjPick {
        epoch,
        songs: vec![track("stale")],
        ignore_list: vec![99],
        sonic: true,
        note: None,
        failure: None,
    };
    let effects = app.apply_event(stale);
    assert_eq!(queue_paths(&app), ["a", "b", "c", "d"], "its songs go");
    assert_eq!(app.lane.ignore, cursor, "and its cursor");
    let request = dj_request(&effects).expect("asked again at once");
    assert_eq!(request.ask.less_like, ["b"]);
    assert!(app.lane.pending);
    // A clear while the re-roll is out: the new lane drops it.
    let epoch = app.lane.epoch;
    app.handle_action(Action::ClearQueue);
    app.apply_event(pick(epoch, vec![track("x")]));
    assert!(app.queue.items.is_empty());
}

#[test]
fn a_new_queue_keeps_the_pins_and_the_skips_and_the_box_lets_the_pins_go() {
    let setup = |ticked: bool| {
        let mut app = seeded(&["b", "c"]);
        app.dj_edit(DjEdit::SeedPin { list: SeedList::MoreLike, key: seed("b"), pinned: true });
        app.play_index(2);
        app.seeds.quick_skip(&seed("s"), &track("s"), true, crate::clock::Instant::now());
        app.seeds.add_manual(SeedList::LessLike, seed("l"), track("l"), crate::clock::Instant::now());
        app.dj_edit(DjEdit::ClearPinsOnQueueClear(ticked));
        app
    };
    let mut app = setup(false);
    let since = app.seeds.less_like.iter().find(|s| s.key == seed("s")).unwrap().since;
    app.handle_action(Action::ClearQueue);
    let here = app.origin();
    assert_eq!(app.seeds.positives(&here), ["b"], "the DJ's own pick went, the pin stayed");
    assert_eq!(app.seeds.negatives(&here), ["l", "s"]);
    assert_eq!(app.seeds.less_like[1].since, since, "the skip keeps its clock");

    // Ticked: the pins of both lists go, the skip stays, and the file
    // holds no pin from now on.
    let mut app = setup(true);
    app.handle_action(Action::ClearQueue);
    assert!(app.seeds.more_like.is_empty());
    assert_eq!(app.seeds.negatives(&here), ["s"]);
    let prefs = app.prefs();
    assert!(prefs.dj.more_like_pins.is_empty() && prefs.dj.less_like_pins.is_empty());

    // A clear of an empty queue only starts a lane.
    let mut app = setup(true);
    app.handle_action(Action::ClearQueue);
    app.seeds.add_manual(SeedList::MoreLike, seed("m"), track("m"), crate::clock::Instant::now());
    app.handle_action(Action::ClearQueue);
    assert_eq!(app.seeds.positives(&here), ["m"], "nothing was cleared");

    // A play that replaces the queue is a new queue for the seeds (decision
    // 27): the DJ's pick goes, the pin and the skips stay — and the lane
    // stays the lane. c's top-up is still out, so the new queue's start is
    // settled on one, which the play started (clause 15).
    let mut app = setup(false);
    let since = app.seeds.less_like.iter().find(|s| s.key == seed("s")).unwrap().since;
    let epoch = app.lane.epoch;
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert_eq!(queue_paths(&app), ["one", "two"], "the queue was replaced");
    assert_eq!(app.seeds.positives(&here), ["one", "b"], "c, the DJ's pick, went; the pin stayed");
    assert_eq!(app.seeds.negatives(&here), ["l", "s"]);
    assert_eq!(app.seeds.less_like[1].since, since, "the skip keeps its clock");
    assert_eq!(app.lane.epoch, epoch, "no new lane");
    // Ticked, its pins go as a clear's do.
    let mut app = setup(true);
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert_eq!(app.seeds.positives(&here), ["one"], "the pin went; one opens the new queue");
    assert_eq!(app.seeds.negatives(&here), ["s"]);
    // A replace of an empty queue clears nothing.
    let mut app = setup(true);
    app.handle_action(Action::ClearQueue);
    app.seeds.add_manual(SeedList::MoreLike, seed("m"), track("m"), crate::clock::Instant::now());
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert_eq!(app.seeds.positives(&here), ["m"], "nothing was cleared");
}

#[test]
fn sonic_off_keeps_the_seeds_from_the_tuis_row_too() {
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::Step(DjRow::Sonic, 1));
    assert!(!app.dj.sonic);
    assert_eq!(app.seeds.positives(&app.origin()), ["b"]);
    app.dj_edit(DjEdit::Step(DjRow::Sonic, 1));
    app.lane.pending = false;
    assert_eq!(dj_request(&app.request_turn()).unwrap().ask.sonic_seeds, ["b"], "picked up where it stood");
}

#[test]
fn the_stored_pins_learn_and_the_box_are_remembered_and_no_skip_is() {
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    app.dj_edit(DjEdit::ClearPinsOnQueueClear(true));
    app.dj_edit(DjEdit::SeedPin { list: SeedList::MoreLike, key: seed("b"), pinned: true });
    app.play_index(2);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, crate::clock::Instant::now());
    app.seeds.add_manual(SeedList::LessLike, seed("l"), track("l"), crate::clock::Instant::now());
    let prefs = app.prefs();
    assert!(prefs.dj.learn_from_skips && prefs.dj.clear_pins_on_queue_clear);
    let paths = |rows: &[crate::config::SeedPrefs]| rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
    assert_eq!(paths(&prefs.dj.more_like_pins), ["b"], "the pin, not the DJ's own pick");
    assert_eq!(paths(&prefs.dj.less_like_pins), ["l"], "the pin, not the skip");
    assert_eq!(prefs.dj.more_like_pins[0].server, HOST);

    let back = App::new(Some(HOST.into()), None, None).with_prefs(&prefs);
    assert!(back.dj.learn_from_skips && back.dj.clear_pins_on_queue_clear);
    assert_eq!(back.seeds.positives(&back.origin()), ["b"]);
    assert_eq!(back.seeds.negatives(&back.origin()), ["l"]);
    assert!(back.seeds.more_like.iter().chain(&back.seeds.less_like).all(|s| s.pinned));
}

#[test]
fn a_removed_server_takes_its_seeds_and_a_renamed_one_keeps_them() {
    let now = crate::clock::Instant::now();
    let mut app = seeded(&["b", "c"]);
    let peer = Origin { server: HOST.into(), peer: Some(4) };
    let other = Origin { server: "http://other:3000".into(), peer: None };
    app.seeds.add_manual(SeedList::MoreLike, seed("pinned"), track("pinned"), now);
    app.seeds.add_manual(SeedList::LessLike, SeedKey::new(&peer, "theirs"), track("theirs"), now);
    app.seeds.add_manual(SeedList::LessLike, SeedKey::new(&other, "far"), track("far"), now);

    // A rename follows: the rows, the lane's own picks, Play from's home.
    app.rename_server(HOST, "http://new:3000");
    let moved = Origin { server: "http://new:3000".into(), peer: None };
    assert_eq!(app.seeds.positives(&moved), ["pinned", "b"]);
    assert!(app.lane.picked.contains(&SeedKey::new(&moved, "c")));
    assert_eq!(app.dj_home.as_deref(), Some("http://new:3000"));
    let peer = Origin { server: "http://new:3000".into(), peer: Some(4) };
    assert_eq!(app.seeds.negatives(&peer), ["theirs"]);

    // A forgotten peer takes its rows alone; its parent takes the rest.
    app.drop_peer_items("http://new:3000", 4);
    assert!(app.seeds.negatives(&peer).is_empty());
    assert_eq!(app.seeds.positives(&moved), ["pinned", "b"]);
    app.drop_server_items("http://new:3000");
    assert!(app.seeds.positives(&moved).is_empty(), "pinned or not");
    assert_eq!(app.seeds.negatives(&other), ["far"], "another server's row stays");
}

/// attic lists Nas under another number, for it was taken off there and added
/// again: all that is kept of it by the old one follows, and what is kept of
/// attic and of attic's other servers stays. The session waits (its reads name
/// the number it was seated with), and a row held for Nas' access is played.
#[test]
fn what_is_kept_of_a_connected_server_follows_it_to_its_new_number() {
    let now = crate::clock::Instant::now();
    let numbered = |peer: i64| Origin { server: ATTIC.into(), peer: Some(peer) };
    let owed = |peer: i64| crate::tui::app::stats::Owed {
        origin: numbered(peer),
        play: crate::tui::app::stats::Play {
            id: format!("p{peer}"),
            file_path: "music/y.mp3".into(),
            peer_id: Some(peer),
            started_at: 1,
            ended_at: 2,
            played_ms: 1,
            duration_ms: None,
            outcome: crate::tui::app::stats::Outcome::Completed,
            source: "queue".into(),
            session_id: "s".into(),
            pause_count: 0,
            track: None,
        },
        account: None,
    };
    let mut app = federated_app();
    app.adopt_server(nas_session(), None);
    app.apply_event(connected_to(ATTIC, &nas(), "at"));
    let mut lofts = nas_row("music/z.mp3");
    lofts.origin = numbered(4);
    app.queue.items = vec![nas_row("music/y.mp3"), lofts, at(ATTIC, "music/x.mp3")];
    app.stats.outbox = vec![owed(3), owed(4)];
    (app.dj_server, app.dj_home) = (Some(nas()), Some(nas()));
    app.seeds.add_manual(SeedList::MoreLike, SeedKey::new(&numbered(3), "theirs"), track("theirs"), now);
    app.lane.picked = [SeedKey::new(&numbered(3), "p"), SeedKey::new(&numbered(4), "q")].into_iter().collect();
    app.tunnel_wait = Some(TunnelWait { index: 0, id: nas() });

    let renumbered = crate::config::peer_identity(ATTIC, 9);
    app.servers[1].id = renumbered.clone();
    app.servers[1].peer = Some((ATTIC.into(), 9));
    let effects = app.renumbered(&nas(), &renumbered);
    assert_eq!(played_url(&effects), "http://attic:3000/api/v1/federation/peers/9/stream/music/y.mp3?token=at");
    assert!(app.tunnel_wait.is_none());
    let rows: Vec<Option<i64>> = app.queue.items.iter().map(|item| item.origin.peer).collect();
    assert_eq!(rows, [Some(9), Some(4), None]);
    let plays: Vec<(Option<i64>, Option<i64>)> = app.stats.outbox.iter().map(|owed| (owed.origin.peer, owed.play.peer_id)).collect();
    assert_eq!(plays, [(Some(9), Some(9)), (Some(4), Some(4))], "a number attic does not list is let go by there");
    assert_eq!((app.dj_server.as_deref(), app.dj_home.as_deref()), (Some(&*renumbered), Some(&*renumbered)));
    assert_eq!(app.seeds.positives(&numbered(9)), ["theirs"]);
    assert!(app.lane.picked.contains(&SeedKey::new(&numbered(9), "p")) && app.lane.picked.contains(&SeedKey::new(&numbered(4), "q")));
    assert_eq!((app.session.server_id.as_str(), &app.session.peer), (&*nas(), &Some((ATTIC.to_string(), 3))));

    // And it is called by its name till the session has gone over.
    let name = app.servers[1].name.clone();
    assert_eq!((app.server_display(), app.server_name_of(&nas())), (format!("{name} via {ATTIC}"), name));
    app.adopt_server(attic_session(), None);
    assert_eq!(app.server_name_of(&nas()), nas(), "no other session's");
    let elsewhere = "http://elsewhere:3000";
    app.adopt_server(Session { server: elsewhere.into(), server_id: elsewhere.into(), ..Session::default() }, None);
    assert_eq!(app.server_name_of(elsewhere), crate::quickconnect::display_server(elsewhere), "nor is it a server's that is not saved");
}

#[test]
fn a_removal_that_empties_the_queue_is_a_new_lane_though_the_dj_stays() {
    // The DJ on the session's server, the queue wholly another's: its
    // removal empties the queue, a new lane by clause 10 — the pick out
    // is dropped (clause 11) and the DJ's unpinned More like rows go,
    // the pin staying. The box is a user's new queue's — a clear or a
    // replacing play — never a removal's (decision 27).
    let mut app = seeded(&["b", "c"]);
    let here = app.origin();
    app.dj_edit(DjEdit::ClearPinsOnQueueClear(true));
    app.seeds.add_manual(SeedList::MoreLike, seed("pin"), track("pin"), crate::clock::Instant::now());
    assert_eq!(app.seeds.positives(&here), ["pin", "b"]);
    app.servers.push(known_server("http://other:3000"));
    app.queue.items = vec![at("http://other:3000", "x")];
    app.queue.current = Some(0);
    playing(&mut app);
    let epoch = app.lane.epoch;
    let effects = app.maybe_autodj();
    assert_eq!(dj_request(&effects).expect("the top-up goes out").epoch, epoch);
    assert!(app.lane.pending);

    app.drop_server_items("http://other:3000");
    assert!(app.queue.items.is_empty());
    assert!(app.dj_armed(), "the DJ's own server is still here");
    assert_ne!(app.lane.epoch, epoch, "a new lane");
    assert!(!app.lane.pending);
    assert_eq!(app.seeds.positives(&here), ["pin"], "the DJ's own pick goes, the pin stays");
    let effects = app.apply_event(pick(epoch, vec![track("late")]));
    assert!(app.queue.items.is_empty(), "the late pick never fills the emptied queue");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))));

    // A pick owed — the DJ's tunnel down as the queue ran out — goes the
    // same way: nothing is asked for the emptied queue when it is back.
    app.queue.items = vec![at("http://other:3000", "y")];
    app.queue.current = Some(0);
    app.lane.owed = true;
    app.drop_server_items("http://other:3000");
    assert!(app.queue.items.is_empty() && !app.lane.owed);
}

#[test]
fn the_pins_of_a_server_the_app_no_longer_has_go_at_load() {
    let row = |server: &str, peer: Option<i64>, path: &str| crate::config::SeedPrefs {
        server: server.into(),
        peer,
        path: path.into(),
        ..Default::default()
    };
    let saved = "http://saved:3000";
    let prefs = crate::config::PlayerPrefs {
        dj: crate::config::AutoDjPrefs {
            more_like_pins: vec![
                row(HOST, None, "live"),
                row(saved, None, "kept"),
                row("http://gone:3000", None, "gone"),
                row(saved, Some(4), "peer"),
            ],
            less_like_pins: vec![row("http://gone:3000", None, "x"), row(&format!("{saved}/"), None, "y")],
            ..Default::default()
        },
        ..Default::default()
    };
    let mut app = App::new(Some(HOST.into()), None, None).with_prefs(&prefs);
    assert_eq!(app.seeds.more_like.len(), 4, "the servers are not known yet");
    app.servers = vec![known_server(saved)];
    app.seeds_drop_unknown();
    let paths: Vec<&str> = app.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
    assert_eq!(paths, ["live", "kept", "peer"], "the live session's, a saved one's, a peer's with its parent");
    assert_eq!(app.seeds.less_like.len(), 1);
    assert_eq!(app.seeds.less_like[0].key.path, "y");
}

#[test]
fn add_song_lands_a_pinned_row_from_the_rooms_own_server() {
    let mut app = connected_app();
    assert!(app.seeds_pickable(), "the DJ off: Play from's server is the session's");
    app.arm_capture(Capture::Seeds(SeedList::MoreLike));
    browsing(&mut app, &["one", "two"], 1);
    app.handle_action(Action::Activate);
    assert!(app.capture.is_none());
    assert_eq!(app.seeds.positives(&app.origin()), ["two"]);
    assert!(app.seeds.more_like[0].pinned && app.seeds.more_like[0].from == SeedFrom::Manual);
    assert!(app.seeds_refused.is_none());

    // Into Less like: the other list's row moves over, pinned.
    app.arm_capture(Capture::Seeds(SeedList::LessLike));
    browsing(&mut app, &["one", "two"], 1);
    app.handle_action(Action::Activate);
    assert!(app.seeds.more_like.is_empty());
    assert_eq!(app.seeds.negatives(&app.origin()), ["two"]);

    // Cancel: nothing changes, and the room is the GUI's to go back to.
    app.arm_capture(Capture::Seeds(SeedList::MoreLike));
    let effects = app.handle_action(Action::Cancel);
    assert!(effects.is_empty() && app.capture.is_none());
    assert!(app.seeds.more_like.is_empty());

    // Stop leaves a seed pick standing: the sheet works with the DJ off.
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.arm_capture(Capture::Seeds(SeedList::MoreLike));
    app.handle_action(Action::ToggleAutoDj);
    assert!(!app.dj_armed());
    assert_eq!(app.capture, Some(Capture::Seeds(SeedList::MoreLike)));
}

#[test]
fn add_song_is_refused_once_the_rooms_server_is_not_the_one_browsed() {
    let mut app = connected_app();
    app.servers = vec![known_server(HOST), known_server("http://other:3000")];
    app.arm_capture(Capture::Seeds(SeedList::MoreLike));
    // The room's server changes under the pick: the DJ now runs elsewhere.
    app.dj_server = Some("http://other:3000".into());
    assert!(!app.seeds_pickable());
    browsing(&mut app, &["one"], 0);
    app.handle_action(Action::Activate);
    assert!(app.capture.is_none(), "the pick is spent either way");
    assert!(app.seeds.more_like.is_empty());
    assert_eq!(app.seeds_refused, Some(SeedRefusal::OtherServer("http://other:3000".into())));
    // With the DJ off, the room's server is Play from's.
    app.dj_server = None;
    app.dj_shows_play_from = true;
    app.dj_home = Some("http://other:3000".into());
    assert!(!app.seeds_pickable(), "Play from names another server");
    app.dj_home = Some(HOST.into());
    assert!(app.seeds_pickable());

    // A list that can take no row refuses, quietly.
    let mut app = connected_app();
    let now = crate::clock::Instant::now();
    for i in 0..seeds::SEEDS_MAX {
        let path = format!("p{i}");
        app.seeds.add_manual(SeedList::LessLike, seed(&path), track(&path), now);
    }
    app.arm_capture(Capture::Seeds(SeedList::LessLike));
    browsing(&mut app, &["one"], 0);
    app.handle_action(Action::Activate);
    assert_eq!(app.seeds_refused, Some(SeedRefusal::Full));
    assert!(!app.seeds.holds(SeedList::LessLike, &seed("one")));
}

#[test]
fn an_unpinned_skip_expires_on_the_tick_but_not_while_stay_close_holds_it() {
    let mut app = connected_app();
    let start = crate::clock::Instant::now();
    app.seeds.quick_skip(&seed("s"), &track("s"), true, start);
    let thirty = std::time::Duration::from_secs(30 * 60);
    app.tick_at(start + thirty - std::time::Duration::from_secs(1));
    assert!(app.seeds.holds(SeedList::LessLike, &seed("s")), "29:59");
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.tick_at(start + thirty * 2);
    assert!(app.seeds.holds(SeedList::LessLike, &seed("s")), "Stay close pauses the clock");
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    app.tick_at(start + thirty + std::time::Duration::from_secs(60));
    assert!(!app.seeds.holds(SeedList::LessLike, &seed("s")), "past its life in Drift time");
}

// ── The owner's second answers (2026-11-17): blend in new music, keep
// everything shown, add the chosen song (clauses 12, 15, 66; decisions 27,
// 35–37) ────────────────────────────────────────────────────────────────────

/// A new queue of `names` whose last row starts while playing: the lane's
/// first real pick, and what it sent.
fn new_queue_first_pick(app: &mut App, names: &[&str]) -> Vec<Effect> {
    browsing(app, names, 0);
    app.play_listing(false);
    playing(app);
    app.play_index(names.len() - 1)
}

#[test]
fn a_new_queues_first_pick_blends_the_song_playing_beside_the_pins() {
    let mut app = seeded(&["b", "c"]);
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), crate::clock::Instant::now());
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    let request = dj_request(&effects).expect("the last row asks the lane's first pick");
    assert_eq!(request.ask.sonic_seeds, ["two", "p"], "the song playing, beside the pin");
    let rows: Vec<(&str, bool, SeedFrom)> =
        app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.pinned, s.from)).collect();
    assert_eq!(rows, [("two", false, SeedFrom::Opener), ("p", true, SeedFrom::Manual)], "b went with the new queue");

    // A later pick of the lane blends nothing: the song then playing is no
    // lane's first.
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    app.queue.push(item("three"));
    let effects = app.play_index(3);
    assert!(dj_request(&effects).is_some(), "the last row asks again");
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("three")));
}

#[test]
fn the_blend_is_drifts_and_never_a_listed_song_another_servers_or_a_lanes_pick() {
    let now = crate::clock::Instant::now();
    // Stay close: no blend — its one song to start instead.
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), 1);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor, "Stay close's one song, not a blend");

    // A Less like song: the user's word wins — not blended, not sent.
    let mut app = seeded(&["b", "c"]);
    app.seeds.add_manual(SeedList::LessLike, seed("two"), track("two"), now);
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    let ask = &dj_request(&effects).expect("the lane's first pick").ask;
    assert!(ask.sonic_seeds.is_empty(), "a Less like song never stands in");
    assert_eq!(ask.less_like, ["two"]);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("two")));

    // A pin already: it keeps its place and its pin.
    let mut app = seeded(&["b", "c"]);
    app.seeds.add_manual(SeedList::MoreLike, seed("two"), track("two"), now);
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p", "two"]);
    assert!(app.seeds.more_like.iter().all(|s| s.pinned && s.from == SeedFrom::Manual));

    // Another server's row: the lane picks from the DJ's server alone.
    let mut app = seeded(&["b", "c"]);
    app.handle_action(Action::ClearQueue);
    app.servers.push(known_server("http://other:3000"));
    app.queue.items = vec![at("http://other:3000", "x")];
    app.queue.current = Some(0);
    playing(&mut app);
    assert!(dj_request(&app.maybe_autodj()).is_some(), "the lane's first pick");
    assert!(app.seeds.more_like.is_empty(), "another server's song never joins");

    // Sonic off: the song joins all the same, and nothing is sent of it.
    let mut app = seeded(&["b", "c"]);
    app.dj.sonic = false;
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    let body = serde_json::to_value(dj_request(&effects).expect("the lane's first pick").ask.request()).unwrap();
    assert!(body.get("similarTo").is_none(), "{body}");
    assert_eq!(app.seeds.positives(&app.origin()), ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);

    // Eight pins: the song does not stay, and the eight go out.
    let mut app = seeded(&["b", "c"]);
    let pins: Vec<String> = (0..seeds::SEEDS_MAX).map(|i| format!("p{i}")).collect();
    for path in &pins {
        app.seeds.add_manual(SeedList::MoreLike, seed(path), track(path), now);
    }
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    let newest_first: Vec<String> = pins.iter().rev().cloned().collect();
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, newest_first);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("two")));

    // This lane's own pick, out when the queue is replaced: it still lands
    // (no new lane), after the new rows, and joins as it starts — never as
    // the blend, which the replacing play settled on the row it started
    // (decision 27), so the new music stands beside it.
    let mut app = seeded(&["b", "c"]);
    playing(&mut app);
    assert!(dj_request(&app.play_index(2)).is_some() && app.lane.pending, "c, the last, asked");
    let epoch = app.lane.epoch;
    browsing(&mut app, &["one", "two"], 0);
    assert!(dj_request(&app.play_listing(false)).is_none(), "one is out already");
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("one", SeedFrom::Opener)], "b and c went with the new queue; one, which started, opens it");
    assert!(app.lane.asked && app.lane.blended == Some(seed("one")));
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    assert_eq!(queue_paths(&app), ["one", "two", "x"], "the pick out lands after the new rows");
    let effects = app.play_index(2);
    assert_eq!(app.lane.epoch, epoch, "no new lane");
    assert_eq!(app.seeds.positives(&app.origin()), ["x", "one"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Pick, "x joins as a pick, never the blend");
    assert_eq!(app.lane.blended, Some(seed("one")));
    assert_eq!(dj_request(&effects).expect("x, the last, asks").ask.sonic_seeds, ["x", "one"]);
}

#[test]
fn every_fresh_start_blends_the_song_playing() {
    // Stop, then Start, on the last row playing: Start's own turn is the
    // lane's first pick.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::ToggleAutoDj);
    playing(&mut app);
    app.play_index(1);
    assert!(app.lane.asked && app.seeds.holds(SeedList::MoreLike, &seed("b")));
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.seeds.more_like.is_empty(), "the song a lane opened on went with it");
    let effects = app.handle_action(Action::ToggleAutoDj);
    assert_eq!(dj_request(&effects).expect("Start on the last row asks at once").ask.sonic_seeds, ["b"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);

    // A launch: an earlier run's DJ row is no pick of this lane, so it is
    // the song this lane opens on.
    let prefs = crate::config::PlayerPrefs {
        autodj_server: Some(HOST.into()),
        dj: crate::config::AutoDjPrefs {
            more_like_pins: vec![crate::config::SeedPrefs {
                server: HOST.into(),
                path: "pin".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    let mut app = connected_app().with_prefs(&prefs);
    assert!(app.restore_queue(QueueSnapshot {
        version: QUEUE_SNAPSHOT_VERSION,
        stamp: None,
        index: Some(1),
        position: 0.0,
        shuffle: false,
        repeat: "off".into(),
        items: vec![item("a"), dj_row("b")],
        retired: Vec::new(),
    }));
    playing(&mut app);
    // No probe has answered at a launch.
    app.dj_info = Some(takes_negatives());
    let effects = app.maybe_autodj();
    assert_eq!(dj_request(&effects).expect("the restored last row asks").ask.sonic_seeds, ["b", "pin"]);
    assert!(app.seeds.more_like[0].from == SeedFrom::Opener && !app.seeds.more_like[0].pinned);

    // The DJ's tunnel dialling: the pick owed is not the lane's first yet;
    // the one the tunnel's return asks is.
    let mut app = connected_app();
    app.servers.push(faraway());
    app.queue.items = vec![at(FARAWAY, "x")];
    app.queue.current = Some(0);
    app.dj_server = Some(FARAWAY.into());
    playing(&mut app);
    app.tunnels.insert(FARAWAY.into(), crate::tui::app::TunnelState::Dialling);
    assert!(app.maybe_autodj().is_empty(), "nothing to ask while it dials");
    assert!(app.lane.owed && !app.lane.asked);
    assert!(app.seeds.more_like.is_empty());
    // Known before the tunnel answers, so its return asks no probe.
    app.dj_info = Some(takes_negatives());
    let effects = app.apply_event(Event::TunnelUp {
        id: FARAWAY.into(),
        local_url: "http://127.0.0.1:5555".into(),
        local_token: "lt".into(),
    });
    assert_eq!(dj_request(&effects).expect("the owed turn goes out").ask.sonic_seeds, ["x"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);
    assert!(app.lane.asked);

    // A move of the DJ: a new lane on the new server, whose own turn
    // brings the song playing there.
    let other = "http://other:3000";
    let mut app = connected_app();
    app.servers = vec![known_server(HOST), known_server(other)];
    app.queue.items = vec![at(other, "x"), at(other, "y")];
    app.queue.current = Some(1);
    app.dj_server = Some(HOST.into());
    app.lane.asked = true;
    let epoch = app.lane.epoch;
    let effects = app.dj_move_to(other.into());
    assert!(app.lane.epoch > epoch, "a new lane");
    assert_eq!(dj_request(&effects).expect("its first pick").identity, other);
    assert_eq!(app.seeds.positives(&Origin { server: other.into(), peer: None }), ["y"]);
    assert!(app.seeds.more_like[0].from == SeedFrom::Opener && !app.seeds.more_like[0].pinned);
    assert!(app.lane.asked);
}

#[test]
fn preview_shows_the_blend_without_keeping_it() {
    let now = crate::clock::Instant::now();
    // The DJ off: Preview is of Play from's server.
    let mut app = connected_app();
    app.seeds.add_manual(SeedList::MoreLike, seed("pin"), track("pin"), now);
    app.replace_queue(vec![track("a"), track("b")]);
    app.play_index(0);
    // No probe has answered with the DJ off.
    app.dj_info = Some(takes_negatives());
    let before = app.seeds.clone();
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["a", "pin"]);
    assert_eq!(app.seeds, before, "shown, not kept");
    assert!(!app.lane.asked);

    // Armed, on a row before the last: no turn has been asked.
    let mut app = connected_app();
    app.seeds.add_manual(SeedList::MoreLike, seed("pin"), track("pin"), now);
    app.replace_queue(vec![track("a"), track("b")]);
    app.handle_action(Action::ToggleAutoDj);
    playing(&mut app);
    app.play_index(0);
    assert!(!app.lane.pending);
    let before = app.seeds.clone();
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["a", "pin"]);
    assert_eq!(app.seeds, before, "shown, not kept");
    assert!(!app.lane.asked, "Preview never spends the lane's first pick");
    // The real turn keeps it.
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real turn").ask.sonic_seeds, ["a", "pin"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);
    assert!(app.lane.asked);
}

#[test]
fn every_play_that_replaces_the_queue_is_a_new_queue_for_the_seeds() {
    // The DJ armed by `seeded`'s recipe, idle: its unpinned pick in More
    // like and the lane's first pick spent — and Stay close's one song, as
    // a lane that had held to one would have it.
    fn armed(mut app: App) -> App {
        app.replace_queue(vec![track("a")]);
        app.handle_action(Action::ToggleAutoDj);
        app.dj_info = Some(takes_negatives());
        app.apply_event(pick(app.lane.epoch, vec![track("b")]));
        assert!(app.seeds.holds(SeedList::MoreLike, &seed("b")) && app.lane.asked);
        app.lane.stay_anchored = true;
        // Idle: the pick's Play was asked for, and nothing has answered it.
        app.status.source.clear();
        app
    }
    fn journey(app: &mut App) {
        browsing(app, &["to"], 0);
        plot_to_highlighted(app);
        let length = app.sonic.length;
        // From the song that plays, in the plays of this test one or another.
        let start = app.sonic.start.as_ref().expect("a start").filepath.clone();
        app.apply_event(Event::Journey {
            start,
            end: "to".into(),
            stops: vec![stop("from", 0.0), stop("mid", 0.5), stop("to", 1.0)],
            note: None,
            length,
            issue: crate::tui::worker::JourneyIssue::None,
        });
        assert_eq!(app.sonic.stops.len(), 3, "the path is plotted");
    }
    // Idle throughout, so no turn goes out to spend the next pick — not even
    // where a play starts the last row.
    let check = |app: &App, epoch: u64, rows: &[&str], what: &str| {
        let mut queued = queue_paths(app);
        queued.sort_unstable();
        let mut want = rows.to_vec();
        want.sort_unstable();
        assert_eq!(queued, want, "{what}: the play's rows");
        assert!(!app.seeds.holds(SeedList::MoreLike, &seed("b")), "{what}: the DJ's pick went");
        assert!(!app.lane.asked, "{what}: the next real pick blends");
        assert!(!app.lane.stay_anchored, "{what}: Stay close's one song re-armed");
        assert_eq!(app.lane.epoch, epoch, "{what}: no new lane");
    };

    // The library: Play from here, Play, Shuffle.
    let mut app = armed(stats_app());
    let epoch = app.lane.epoch;
    browsing(&mut app, &["one", "two"], 1);
    app.handle_action(Action::Activate);
    check(&app, epoch, &["one", "two"], "Play from here");
    let mut app = armed(stats_app());
    let epoch = app.lane.epoch;
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    check(&app, epoch, &["one", "two"], "Play");
    let mut app = armed(stats_app());
    let epoch = app.lane.epoch;
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(true);
    check(&app, epoch, &["one", "two"], "Shuffle");

    // A sonic path: its Play row, and a play from one of its stops.
    let mut app = armed(stats_app());
    journey(&mut app);
    let epoch = app.lane.epoch;
    on_sonic_row(&mut app, SonicRow::Play);
    app.handle_action(Action::Activate);
    check(&app, epoch, &["from", "mid", "to"], "a sonic path's Play");
    let mut app = armed(stats_app());
    journey(&mut app);
    let epoch = app.lane.epoch;
    app.play_sonic_from(1);
    check(&app, epoch, &["from", "mid", "to"], "a sonic path's stop");

    // Discover: a song's Play from, a connected server's row's, its Play,
    // and an album played.
    let mut app = armed(answered_taste());
    let epoch = app.lane.epoch;
    app.activate_taste_row(TasteRow::Song(1), TasteVerb::PlayFrom);
    check(&app, epoch, &["music/a.mp3", "music/b.mp3"], "Discover's song");
    let mut app = armed(answered_taste());
    let epoch = app.lane.epoch;
    app.activate_taste_row(TasteRow::Peer { group: 0, row: 0 }, TasteVerb::PlayFrom);
    check(&app, epoch, &["music/peer.mp3", "music/peer2.mp3"], "a connected server's row");
    let mut app = armed(answered_taste());
    app.taste.tab = crate::tui::app::TasteTab::Library;
    let epoch = app.lane.epoch;
    app.taste_play_all(false);
    check(&app, epoch, &["music/a.mp3", "music/b.mp3"], "Discover's Play");
    let mut app = armed(answered_taste());
    let epoch = app.lane.epoch;
    app.taste_peer_album(0, true);
    let generation = app.session_gen();
    app.apply_event(Event::TasteAlbum {
        generation,
        tracks: None,
        name: "Theirs".into(),
        artist: Some("Them".into()),
        album_artist: None,
        peer: Some(3),
        play: true,
    });
    check(&app, epoch, &["music/peer.mp3"], "an album played");
}

#[test]
fn a_replacing_play_in_stay_close_keeps_every_row_and_re_arms_the_one_song() {
    // A row carried on the DJ's server holds the new queue's lane at once.
    let mut app = seeded(&["b", "c"]).with_seeds_sheet(true);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.request_turn();
    assert!(app.lane.stay_anchored, "b holds this lane");
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    let kept = app.seeds.clone();
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert_eq!(app.seeds, kept, "Stay close keeps every row it shows");
    assert!(!app.lane.stay_anchored, "its one song is re-armed");
    playing(&mut app);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["b"]);
    assert_eq!(app.seeds, kept, "nothing admitted: b is something to stay close to");
    assert!(app.lane.stay_anchored);

    // Every row removed in this lane, so its picks send no positives — the
    // new queue's lane takes one song to start.
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.request_turn();
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    assert!(app.lane.stay_anchored && app.seeds.more_like.is_empty());
    let effects = new_queue_first_pick(&mut app, &["one", "two"]);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.positives(&app.origin()), ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);

    // The TUI shows no sheet, so its Stay close starts over with each new
    // queue (decision 41): the frozen pick goes, and the new queue's lane
    // takes one song to start.
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.request_turn();
    assert!(app.lane.stay_anchored, "b holds this lane");
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert!(app.seeds.more_like.is_empty(), "b, a frozen pick, went with the new queue");
    assert!(!app.lane.stay_anchored);
    playing(&mut app);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two"]);
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("two", SeedFrom::Anchor)]);
}

/// The DJ armed on `app`'s own server, idle, a turn's `b` and `c` landed —
/// then what a degrade leaves (clause 30): the worker's lane let its pool
/// go, the gold line up. Its epoch.
fn degraded(app: &mut App) -> u64 {
    use crate::tui::worker::DjNote;
    let id = app.origin().server;
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    app.apply_event(pick(app.lane.epoch, vec![track("b"), track("c")]));
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_suppress_pool(&id, epoch);
    app.lane.sonic_drop = Some(DjNote::SonicRange);
    app.lane.warned_sonic = true;
    assert!(crate::tui::worker::dj_pool_suppressed(&id, epoch));
    epoch
}

#[test]
fn a_replacing_play_gives_a_lane_that_let_its_pool_go_another_go() {
    // The owner's "try again" (decision 43): a play that replaces the queue
    // retries sonic matching, as a More like edit does; the rest of the
    // lane stands.
    let id = "http://pool-retry.test:3000";
    let mut app = app_on(id);
    let epoch = degraded(&mut app);
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert!(app.lane.sonic_drop.is_none(), "the gold line goes");
    assert!(!app.lane.warned_sonic);
    assert!(!crate::tui::worker::dj_pool_suppressed(id, epoch), "the pool is asked for again");
    assert_eq!(app.lane.epoch, epoch, "still the lane");
    playing(&mut app);
    let effects = app.play_index(1);
    let request = dj_request(&effects).expect("the lane's first pick");
    assert_eq!(request.ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);
    // With the lane's pool back, this is the body the worker sends.
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert!(body.get("similarTo").is_some() && body.get("minSimilarity").is_some(), "{body}");

    // Clear queue already starts a new lane, whose pool was never let go.
    let id = "http://pool-clear.test:3000";
    let mut app = app_on(id);
    let epoch = degraded(&mut app);
    app.handle_action(Action::ClearQueue);
    assert!(app.lane.sonic_drop.is_none());
    assert!(app.lane.epoch > epoch);
    assert!(!crate::tui::worker::dj_pool_suppressed(id, app.lane.epoch));
    app.queue.push(at(id, "one"));
    playing(&mut app);
    let effects = app.play_index(0);
    let request = dj_request(&effects).expect("the next queue's first pick");
    let body = serde_json::to_value(request.ask.request()).unwrap();
    assert!(body.get("similarTo").is_some(), "{body}");
}

#[test]
fn a_pick_out_before_the_retry_cannot_undo_it() {
    use crate::tui::worker::DjNote;
    // A replacing play keeps the lane, so a pick already out lands; one
    // composed before the retry, degrading after it, must not let the new
    // pool go again (decision 43: the pool's generation).
    let id = "http://pool-race.test:3000";
    let mut app = app_on(id);
    app.replace_queue(vec![track("a")]);
    // One row and no current: the arm asks, and that pick is out.
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.lane.pending);
    app.dj_info = Some(takes_negatives());
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    // The worker degrades that pick: the lane's pool let go, and it lands
    // saying so.
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_suppress_pool(id, epoch);
    let degrade = |songs: Vec<Track>| Event::AutoDjPick {
        epoch,
        songs,
        ignore_list: vec![],
        sonic: false,
        note: Some(DjNote::SonicRange),
        failure: None,
    };
    app.apply_event(degrade(vec![track("x")]));
    assert!(app.lane.sonic_drop.is_none() && !app.lane.warned_sonic, "no gold line");
    assert!(!crate::tui::worker::dj_pool_suppressed(id, epoch), "composed before the retry: its degrade is not the new pool's");
    assert_eq!(queue_paths(&app), ["one", "two", "x"], "the pick already out still lands");

    // A turn composed after the retry still says so.
    app.lane.pending = false;
    assert!(dj_request(&app.request_turn()).is_some());
    app.apply_event(degrade(vec![track("y")]));
    assert_eq!(app.lane.sonic_drop, Some(DjNote::SonicRange));
}

#[test]
fn a_pick_out_at_a_replacing_play_leaves_the_new_queue_its_own_start() {
    // A replacing play keeps the lane (decision 27), so a pick already out
    // lands after the new rows — and must not become the new queue's start:
    // that start is settled on the row the play started, so the new music
    // still joins (clause 15). Played through to the late pick, each track
    // running out in turn.
    let through = |app: &mut App, started: Vec<Effect>| -> Vec<Effect> {
        app.apply_event(status_at(&played_url(&started), 1.0, false));
        app.apply_event(ended(&started))
    };
    let replaced_with_a_pick_out = |app: &mut App| -> Vec<Effect> {
        app.replace_queue(vec![track("a")]);
        // One row and no current: the arm asks, and that pick is out.
        app.handle_action(Action::ToggleAutoDj);
        assert!(app.lane.pending);
        app.dj_info = Some(takes_negatives());
        browsing(app, &["one", "two"], 0);
        let started = app.play_listing(false);
        app.note_pending(&started);
        app.apply_event(pick(app.lane.epoch, vec![track("x")]));
        assert_eq!(queue_paths(app), ["one", "two", "x"], "the pick already out lands after the new rows");
        let started = through(app, started);
        assert_eq!(app.queue.current, Some(1));
        assert!(dj_request(&started).is_none(), "two is not the last row");
        let started = through(app, started);
        assert_eq!(app.queue.current, Some(2), "x, the late pick, plays");
        started
    };

    // Drift: one, which the play started, is the blend; x joins as a pick.
    let mut app = app_on("http://settle-drift.test:3000");
    let here = app.origin();
    let started = replaced_with_a_pick_out(&mut app);
    let request = dj_request(&started).expect("x, the last row, asks");
    assert_eq!(request.ask.sonic_seeds, ["x", "one"], "the new music beside the late pick");
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("x", SeedFrom::Pick), ("one", SeedFrom::Opener)]);
    assert_eq!(app.lane.blended, Some(SeedKey::new(&here, "one")));

    // The TUI's Stay close, nothing pinned: the new queue's one song is
    // one, never the late pick.
    let mut app = connected_app();
    app.session.server = "http://settle-stay.test:3000".into();
    app.session.server_id = "http://settle-stay.test:3000".into();
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let started = replaced_with_a_pick_out(&mut app);
    let request = dj_request(&started).expect("x, the last row, asks");
    assert_eq!(request.ask.sonic_seeds, ["one"], "the new queue's one song");
    let rows: Vec<(&str, SeedFrom, bool)> =
        app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from, s.pinned)).collect();
    assert_eq!(rows, [("one", SeedFrom::Anchor, false)]);
    assert!(app.lane.stay_anchored && app.lane.stay_admitted);
}

#[test]
fn stay_close_keeps_every_row_through_a_clear_and_stop_and_start() {
    let mut app = seeded(&["b", "c"]).with_seeds_sheet(true);
    let now = crate::clock::Instant::now();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let kept = app.seeds.clone();
    let flags: Vec<(&str, bool)> =
        kept.more_like.iter().chain(&kept.less_like).map(|s| (s.key.path.as_str(), s.pinned)).collect();
    assert_eq!(flags, [("p", true), ("b", false), ("s", false)]);
    // Stop, then Start on the queue still there (Start on an empty one only
    // asks the opening question): two new lanes.
    let epoch = app.lane.epoch;
    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_armed() && app.lane.epoch > epoch);
    assert_eq!(app.seeds, kept, "every row with its flag and its clock, still frozen");
    app.handle_action(Action::ClearQueue);
    assert_eq!(app.seeds, kept, "a clear too");
    // The next queue's first pick: p and b hold it, nothing is admitted.
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p", "b"]);
    assert_eq!(app.seeds, kept);

    // Stay close's one song outlives a clear, and holds the next lane.
    let mut app = seeded(&["b", "c"]).with_seeds_sheet(true);
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.request_turn();
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor, "b, playing, held to");
    app.handle_action(Action::ClearQueue);
    assert_eq!(app.seeds.positives(&app.origin()), ["b"], "its one song stays");
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["b"]);
    assert_eq!(app.seeds.more_like.len(), 1, "no second song");
    assert!(app.lane.stay_anchored);

    // The TUI shows no sheet (decision 41): Stop and Start and a clear keep
    // More like's pins alone, and the skip with its clock stopped.
    let mut app = seeded(&["b", "c"]);
    let now = crate::clock::Instant::now();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let tui = |app: &App, what: &str| {
        assert_eq!(app.seeds.positives(&app.origin()), ["p"], "{what}: b went, the pin stayed");
        let skips: Vec<(&str, crate::clock::Instant)> =
            app.seeds.less_like.iter().map(|s| (s.key.path.as_str(), s.since)).collect();
        assert_eq!(skips, [("s", now)], "{what}: the skip, its clock untouched");
        assert!(app.seeds.frozen(), "{what}: still Stay close");
    };
    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_armed());
    tui(&app, "Stop and Start");
    app.handle_action(Action::ClearQueue);
    tui(&app, "a clear");
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p"]);

    // …and its one song does not outlive a clear: the next queue's lane
    // takes one of its own.
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed("b") });
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.request_turn();
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor, "b, playing, held to");
    app.handle_action(Action::ClearQueue);
    assert!(app.seeds.more_like.is_empty(), "its one song went with the queue");
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["one"]);
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("one", SeedFrom::Anchor)]);
}

#[test]
fn stay_close_keeps_every_row_through_a_restart() {
    let mut app = seeded(&["b", "c"]).with_seeds_sheet(true);
    let now = crate::clock::Instant::now();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let prefs = app.prefs();
    let flags = |rows: &[crate::config::SeedPrefs]| rows.iter().map(|r| (r.path.clone(), r.pinned)).collect::<Vec<_>>();
    assert_eq!(flags(&prefs.dj.more_like_pins), [("p".to_string(), true), ("b".to_string(), false)]);
    assert_eq!(flags(&prefs.dj.less_like_pins), [("s".to_string(), false)]);
    assert!(prefs.dj.less_like_pins[0].drift_ms.is_some(), "the skip with the Drift time it had run");
    assert!(prefs.dj.more_like_pins.iter().all(|r| r.drift_ms.is_none()));

    let rows = |app: &App| {
        app.seeds.more_like.iter().chain(&app.seeds.less_like).map(|s| (s.key.path.clone(), s.pinned)).collect::<Vec<_>>()
    };
    let mut back = App::new(Some(HOST.into()), None, None).with_seeds_sheet(true).with_prefs(&prefs);
    assert!(back.seeds.frozen());
    assert_eq!(rows(&back), [("p".to_string(), true), ("b".to_string(), false), ("s".to_string(), false)]);
    // Back in Drift only the user's own pin stays pinned, and the skip's
    // clock takes up where it stopped.
    back.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    let launched = crate::clock::Instant::now();
    assert_eq!(rows(&back)[..2], [("p".to_string(), true), ("b".to_string(), false)]);
    back.tick_at(launched + std::time::Duration::from_secs(29 * 60));
    assert!(back.seeds.holds(SeedList::LessLike, &seed("s")), "its clock was paused, not run");
    back.tick_at(launched + std::time::Duration::from_secs(30 * 60 + 1));
    assert!(!back.seeds.holds(SeedList::LessLike, &seed("s")), "past its life in Drift time");

    // The same file in Drift: the pin alone.
    let mut drift = prefs.clone();
    drift.dj.sonic_anchor = "rolling".into();
    let back = App::new(Some(HOST.into()), None, None).with_prefs(&drift);
    assert!(!back.seeds.frozen());
    assert_eq!(rows(&back), [("p".to_string(), true)]);

    // The TUI shows no sheet (decision 41): its file keeps the pin alone…
    let mut app = seeded(&["b", "c"]);
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let kept = app.prefs();
    assert_eq!(flags(&kept.dj.more_like_pins), [("p".to_string(), true)]);
    assert!(kept.dj.less_like_pins.is_empty(), "the skip is not kept");
    assert!(kept.dj.more_like_pins.iter().all(|r| r.drift_ms.is_none()));
    // …and opening it on the desktop's file lets go of the unpinned rows
    // desktop Stay close kept, still in Stay close.
    let back = App::new(Some(HOST.into()), None, None).with_prefs(&prefs);
    assert!(back.seeds.frozen());
    assert_eq!(rows(&back), [("p".to_string(), true)]);
}

#[test]
fn the_box_in_stay_close_lets_every_row_go() {
    let setup = || {
        let mut app = seeded(&["b", "c"]).with_seeds_sheet(true);
        let now = crate::clock::Instant::now();
        app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
        app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
        app.dj_edit(DjEdit::ClearPinsOnQueueClear(true));
        app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
        app
    };
    let emptied = |app: &App, what: &str| {
        assert!(app.seeds.more_like.is_empty() && app.seeds.less_like.is_empty(), "{what}: every row drawn pinned went");
        assert!(app.seeds.frozen(), "{what}: the mode is not the box's");
        let prefs = app.prefs();
        assert!(prefs.dj.more_like_pins.is_empty() && prefs.dj.less_like_pins.is_empty(), "{what}: nothing kept");
    };
    // Clear queue, then a row played as the last: the next lane takes one
    // song to start.
    let mut app = setup();
    app.handle_action(Action::ClearQueue);
    emptied(&app, "a clear");
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["one"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);

    // A play that replaces the queue, the same.
    let mut app = setup();
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    emptied(&app, "a replacing play");
    playing(&mut app);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);

    // The TUI shows no sheet (decision 41): the box lets the stored pins
    // go and the skip stays, round 1's box, still frozen.
    let mut app = seeded(&["b", "c"]);
    let now = crate::clock::Instant::now();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.seeds.quick_skip(&seed("s"), &track("s"), true, now);
    app.dj_edit(DjEdit::ClearPinsOnQueueClear(true));
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.handle_action(Action::ClearQueue);
    assert!(app.seeds.more_like.is_empty(), "the pin went, and b with the new queue");
    let skips: Vec<&str> = app.seeds.less_like.iter().map(|s| s.key.path.as_str()).collect();
    assert_eq!(skips, ["s"], "the skip stays");
    assert!(app.seeds.frozen());
    let prefs = app.prefs();
    assert!(prefs.dj.more_like_pins.is_empty() && prefs.dj.less_like_pins.is_empty(), "no pin left to keep");
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["one"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);
}

#[test]
fn stay_close_adds_a_chosen_first_song_pinned_and_random_adds_nothing() {
    let now = crate::clock::Instant::now();
    // Where the Seeds sheet shows the pin (decision 41).
    let stay_close = || {
        let mut app = connected_app().with_seeds_sheet(true);
        app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), crate::clock::Instant::now());
        app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
        app
    };
    // Let me choose: the library's pick opens the session.
    let choose = |app: &mut App| -> Vec<Effect> {
        app.dj.empty_queue = dj::EmptyQueueStart::Pick;
        app.handle_action(Action::ToggleAutoDj);
        browsing(app, &["one", "two"], 1);
        app.handle_action(Action::Activate)
    };
    let rows = |app: &App| -> Vec<(String, bool, SeedFrom)> {
        app.seeds.more_like.iter().map(|s| (s.key.path.clone(), s.pinned, s.from)).collect()
    };

    let mut app = stay_close();
    let effects = choose(&mut app);
    assert_eq!(rows(&app), [("two".into(), true, SeedFrom::Manual), ("p".into(), true, SeedFrom::Manual)]);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["two", "p"]);

    // Recently played: the same, with its song.
    let mut app = stay_close();
    app.handle_action(Action::ToggleAutoDj);
    app.apply_event(Event::DjRecent { identity: HOST.into(), tracks: vec![track("lib/a.mp3"), track("lib/b.mp3")] });
    let effects = app.answer_dj_start_recent(1, false);
    assert_eq!(rows(&app), [("lib/b.mp3".into(), true, SeedFrom::Manual), ("p".into(), true, SeedFrom::Manual)]);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["lib/b.mp3", "p"]);

    // Surprise me: the DJ's song, not the user's — nothing added.
    let mut app = stay_close();
    app.dj.empty_queue = dj::EmptyQueueStart::Random;
    let effects = app.handle_action(Action::ToggleAutoDj);
    let opener = dj_request(&effects).expect("the opener").epoch;
    let effects = app.apply_event(pick(opener, vec![track("x")]));
    assert_eq!(queue_paths(&app), ["x"]);
    assert_eq!(rows(&app), [("p".into(), true, SeedFrom::Manual)]);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["p"]);

    // Eight rows drawn pinned: nothing added, and the song plays first.
    let mut app = stay_close();
    for i in 1..seeds::SEEDS_MAX {
        let path = format!("p{i}");
        app.seeds.add_manual(SeedList::MoreLike, seed(&path), track(&path), now);
    }
    assert!(!app.seeds.can_take(SeedList::MoreLike));
    let before = app.seeds.clone();
    let effects = choose(&mut app);
    assert_eq!(app.seeds, before);
    assert_eq!(queue_paths(&app), ["two"]);
    assert!(effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "the song plays first");

    // A Less like song moves over, as Add song would move it.
    let mut app = stay_close();
    app.seeds.add_manual(SeedList::LessLike, seed("two"), track("two"), now);
    choose(&mut app);
    assert_eq!(rows(&app)[0], ("two".into(), true, SeedFrom::Manual));
    assert!(!app.seeds.holds(SeedList::LessLike, &seed("two")));

    // Sonic on or off.
    let mut app = stay_close();
    app.dj.sonic = false;
    choose(&mut app);
    assert_eq!(rows(&app)[0], ("two".into(), true, SeedFrom::Manual));

    // Drift, as before: the opener joins unpinned.
    let mut app = connected_app();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    choose(&mut app);
    assert_eq!(rows(&app), [("two".into(), false, SeedFrom::Opener), ("p".into(), true, SeedFrom::Manual)]);

    // The TUI shows no pin: nothing is added, and the pin holds the lane
    // (decision 41).
    let mut app = connected_app();
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), now);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let effects = choose(&mut app);
    assert_eq!(rows(&app), [("p".into(), true, SeedFrom::Manual)]);
    assert_eq!(dj_request(&effects).expect("the followers").ask.sonic_seeds, ["p"]);
}

// ── The owner's afternoon answers (2026-11-17, round 3): a ninth row, the
// pool's retry, the blend's quick skip, the TUI's old rules (decisions
// 39–44) ───────────────────────────────────────────────────────────────────

/// `[one, two]` armed with Learn from skips on, a pin p, the server taking
/// negatives: two, the last row, starts, and its lane's first pick blends
/// it into More like (clause 15).
fn blended_two() -> App {
    let mut app = stats_app();
    app.replace_queue(vec![track("one"), track("two")]);
    // Two rows, no current: the arm asks nothing.
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    app.dj_edit(DjEdit::LearnSkips(true));
    app.seeds.add_manual(SeedList::MoreLike, seed("p"), track("p"), crate::clock::Instant::now());
    playing(&mut app);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two", "p"]);
    assert_eq!(app.lane.blended, Some(seed("two")));
    app
}

/// The lane's pick x lands after the blend, two is heard for five seconds,
/// and Next: what that asked.
fn skip_the_blend(app: &mut App) -> Vec<Effect> {
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    heard(app, 5_000);
    app.handle_action(Action::NextTrack)
}

#[test]
fn a_quick_skip_of_the_blended_song_takes_it_out_and_learns_nothing() {
    // The owner's "take it out" (decision 39), with Learn from skips on.
    let mut app = blended_two();
    let effects = skip_the_blend(&mut app);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("two")), "out of More like, as a skipped pick leaves");
    assert!(app.seeds.less_like.is_empty(), "no Less like row: nothing is learned from the user's own song");
    assert_eq!(app.lane.skip_gen, 0, "no re-roll");
    assert_eq!(app.lane.passed_over, [seed("two")]);
    let ask = &dj_request(&effects).expect("x, the last row now, asks").ask;
    assert!(ask.less_like.is_empty(), "no negative sent");
    assert_eq!(ask.pass_over, ["two"], "the lane's picks pass over it");
    assert_eq!(ask.sonic_seeds, ["x", "p"]);
}

#[test]
fn a_blended_dj_pick_from_an_earlier_lane_keeps_the_dj_picks_rule() {
    // The phone's first cut switched learning off for these rows (BRIEF-3
    // rule 2): the guard is the row's own DJ flag, not "it was blended".
    let mut app = seeded(&["b", "c"]);
    app.dj_edit(DjEdit::LearnSkips(true));
    // Stop, then Start: two new lanes; b is current but not the last, so
    // Start asks nothing.
    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_armed() && !app.lane.pending);
    // Stop forgot what the server said; Start's stand-in knows nothing of
    // negatives.
    app.dj_info = Some(takes_negatives());
    playing(&mut app);
    // c, the old lane's pick, opens the new lane.
    let effects = app.play_index(2);
    assert_eq!(app.lane.blended, Some(seed("c")));
    assert!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds.contains(&"c".to_string()));
    app.apply_event(pick(app.lane.epoch, vec![track("y")]));
    heard(&mut app, 5_000);
    let effects = app.handle_action(Action::NextTrack);
    assert!(!app.seeds.holds(SeedList::MoreLike, &seed("c")));
    assert_eq!(app.seeds.negatives(&app.origin()), ["c"], "learned, blended or not");
    assert_eq!(app.lane.skip_gen, 1);
    assert!(app.lane.passed_over.is_empty(), "the DJ served it: the cursor keeps it out");
    assert_eq!(dj_request(&effects).expect("y, the last row now, asks").ask.less_like, ["c"]);
}

#[test]
fn the_lanes_picks_pass_over_the_skipped_blend_until_a_new_lane() {
    let mut app = blended_two();
    skip_the_blend(&mut app);
    // Preview shows what the next pick would do.
    app.lane.pending = false;
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.pass_over, ["two"]);
    // A replacing play is no new lane (decision 27): the pass-over stands;
    // the new queue's start blends a song of its own.
    browsing(&mut app, &["three", "four"], 0);
    app.play_listing(false);
    assert!(app.lane.blended.is_none(), "the lane's start starts over");
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.pass_over, ["two"]);
    assert_eq!(app.lane.blended, Some(seed("three")));
    // The opener asks for a new session: nothing to pass over.
    let effects = app.dj_surprise();
    assert!(dj_request(&effects).expect("the opener").ask.pass_over.is_empty());
    // Stop, then Start: a new lane lets both marks go.
    app.handle_action(Action::ToggleAutoDj);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.lane.passed_over.is_empty() && app.lane.blended.is_none());

    // The marks follow a re-addressed server (decision 39): the blend's
    // skip is still the blend's…
    let new = Origin { server: "http://new:3000".into(), peer: None };
    let mut app = blended_two();
    app.rename_server(HOST, &new.server);
    assert_eq!(app.lane.blended, Some(SeedKey::new(&new, "two")));
    let effects = skip_the_blend(&mut app);
    assert!(!app.seeds.holds(SeedList::MoreLike, &SeedKey::new(&new, "two")));
    assert!(app.seeds.less_like.is_empty(), "nothing learned");
    assert_eq!(app.lane.passed_over, [SeedKey::new(&new, "two")]);
    assert_eq!(dj_request(&effects).expect("x, the last row now, asks").ask.pass_over, ["two"]);
    // …and the pass-over still names it.
    let mut app = blended_two();
    skip_the_blend(&mut app);
    app.rename_server(HOST, &new.server);
    assert_eq!(app.lane.passed_over, [SeedKey::new(&new, "two")]);
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.pass_over, ["two"]);
}

#[test]
fn a_track_ending_after_its_queue_was_cleared_or_removed_asks_no_pick() {
    // BRIEF-3 rule 7 on this player (decision 40): the clear is one call on
    // the App's thread, but its Stop is answered later — until then the
    // status still names the thrown-away track, and its end, already on its
    // way, read as the queue's end. The precondition is held, not raced
    // for: the last row playing, no pick out, every answer empty.
    let none = |epoch: u64| Event::AutoDjPick {
        epoch,
        songs: vec![],
        ignore_list: vec![],
        sonic: false,
        note: None,
        failure: Some(crate::tui::worker::DjFailure::NoMatch),
    };
    let armed = || {
        let mut app = stats_app();
        app.replace_queue(vec![track("a")]);
        app.handle_action(Action::ToggleAutoDj);
        app.dj_info = Some(takes_negatives());
        app.apply_event(none(app.lane.epoch));
        // a from idle; its first status asks the top-up, which comes back
        // empty too.
        let played = app.handle_action(Action::PlayPause);
        let url = played_url(&played);
        app.apply_event(status_at(&url, 1.0, false));
        app.apply_event(none(app.lane.epoch));
        assert_eq!((app.queue.current, app.queue.items.len()), (Some(0), 1), "the last row playing");
        assert!(!app.lane.pending, "no pick out");
        (app, played, url)
    };
    let cleared = || {
        let (mut app, played, url) = armed();
        let epoch = app.lane.epoch;
        app.handle_action(Action::ClearQueue);
        assert!(app.queue.items.is_empty() && app.lane.epoch > epoch && !app.lane.asked);
        (app, played, url)
    };
    let asked_nothing = |app: &App, effects: &[Effect], what: &str| {
        assert!(dj_request(effects).is_none(), "{what}: no pick for the emptied queue");
        assert!(!app.lane.pending && !app.lane.asked, "{what}: the new lane's first pick unspent");
        assert!(app.queue.items.is_empty() && app.seeds.more_like.is_empty(), "{what}");
    };

    // The track ran out just as the user cleared.
    let (mut app, played, _) = cleared();
    let effects = app.apply_event(ended(&played));
    asked_nothing(&app, &effects, "an end");

    // A crossfade the engine had committed to.
    let (mut app, _, url) = cleared();
    let effects = app.apply_event(Event::HandedOver { from: url, to: "http://host:3000/media/next".into() });
    asked_nothing(&app, &effects, "a handover");
    // The armed DJ waits for the next queue, whose first pick is the new
    // lane's.
    app.queue.push(item("one"));
    playing(&mut app);
    let effects = app.play_index(0);
    assert_eq!(dj_request(&effects).expect("the next queue's first pick").ask.sonic_seeds, ["one"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Opener);

    // A removal of the server the whole queue belonged to.
    let other = "http://other:3000";
    let mut app = stats_app();
    app.servers.push(known_server(other));
    app.queue.items = vec![at(other, "x")];
    app.queue.current = Some(0);
    app.dj_server = Some(HOST.into());
    app.dj_info = Some(takes_negatives());
    playing(&mut app);
    assert!(!app.lane.pending);
    app.drop_server_items(other);
    let effects = app.apply_event(Event::TrackEnded { source: "http://host:3000/media/x".into() });
    assert!(dj_request(&effects).is_none(), "a removal's emptied queue asks nothing either");
    assert!(!app.lane.asked && app.queue.items.is_empty());

    // A play that replaces the queue onto a row that waits for its tunnel
    // (multi-server clause 37) sends a Stop and no Play, so the status still
    // names the track left behind: its end, or its hand-over, is not the
    // parked row's — read so, it skipped the user's choice, or asked the
    // lane's first pick with no song to blend (decision 40).
    let wait = Some(TunnelWait { index: 0, id: FARAWAY.into() });
    for rows in [1, 2] {
        for handover in [false, true] {
            let what = format!("{rows} rows, {}", if handover { "a handover" } else { "an end" });
            let (mut app, played, url) = armed();
            app.servers.push(KnownServer { token: Some("t".into()), ..known_server(FARAWAY) });
            app.tunnels.insert(FARAWAY.into(), TunnelState::Dialling);
            let far: Vec<Queued> = (0..rows).map(|i| at(FARAWAY, &format!("music/far{i}.mp3"))).collect();
            let effects = app.play_replacing(far, 0);
            app.note_pending(&effects);
            assert!(effects.iter().all(|e| !matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "{what}: parked");
            assert_eq!(app.tunnel_wait, wait, "{what}");
            let effects = if handover {
                app.apply_event(Event::HandedOver { from: url, to: "http://host:3000/media/next".into() })
            } else {
                app.apply_event(ended(&played))
            };
            assert!(dj_request(&effects).is_none(), "{what}: no pick");
            assert_eq!((app.queue.current, &app.tunnel_wait), (Some(0), &wait), "{what}: the user's choice still waits");
            assert!(!app.lane.asked, "{what}: the new queue's first pick unspent");
        }
    }
}

#[test]
fn a_pinned_blend_stay_close_and_a_seeded_start_change_nothing_on_a_quick_skip() {
    // A pin the user set since: the row stays put, and its skip says
    // nothing (BRIEF-3 rule 3).
    let mut app = blended_two();
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    app.dj_edit(DjEdit::SeedPin { list: SeedList::MoreLike, key: seed("two"), pinned: true });
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(app.seeds.more_like.iter().any(|s| s.key == seed("two") && s.pinned));
    assert!(app.seeds.less_like.is_empty() && app.lane.passed_over.is_empty());

    // Stay close changes nothing (rule 6): the lists are frozen.
    let mut app = blended_two();
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(app.seeds.holds(SeedList::MoreLike, &seed("two")));
    assert!(app.seeds.less_like.is_empty() && app.lane.passed_over.is_empty());

    // A seeded start's first song is never the blend (rule 5): it is in
    // More like already when the followers' pick comes.
    let mut app = stats_app();
    app.dj_edit(DjEdit::LearnSkips(true));
    app.dj.empty_queue = dj::EmptyQueueStart::Pick;
    app.handle_action(Action::ToggleAutoDj);
    browsing(&mut app, &["one", "two"], 1);
    app.handle_action(Action::Activate);
    app.dj_info = Some(takes_negatives());
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("two", SeedFrom::Opener)]);
    assert!(app.lane.blended.is_none(), "a seeded start's first song is never the blend");
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    heard(&mut app, 5_000);
    app.handle_action(Action::NextTrack);
    assert!(app.seeds.holds(SeedList::MoreLike, &seed("two")), "the user's chosen opener stays");
    assert!(app.seeds.less_like.is_empty());
}

#[test]
fn stay_close_takes_the_new_servers_song_as_a_ninth_row_past_another_servers_eight() {
    // A move of the DJ in Stay close keeps every row the GUI shows (clause
    // 66), so eight of the old server's fill More like; the new lane's one
    // song comes in all the same (the owner's "let it in as a 9th row",
    // decision 42): nothing is removed, the pick and Preview carry it, the
    // file keeps it.
    let now = crate::clock::Instant::now();
    let far = Origin { server: "http://other:3000".into(), peer: None };
    let mut app = connected_app().with_seeds_sheet(true);
    app.servers = vec![known_server(HOST), known_server(&far.server)];
    // Drift on the other server: three pins and five picks there.
    for name in ["p1", "p2", "p3"] {
        app.seeds.add_manual(SeedList::MoreLike, SeedKey::new(&far, name), track(name), now);
    }
    for name in ["k1", "k2", "k3", "k4", "k5"] {
        app.seeds.push_pick(SeedKey::new(&far, name), track(name), SeedFrom::Pick, now);
    }
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX);
    app.dj_server = Some(far.server.clone());
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    // An album here, its last song playing; then Play from is set to here.
    app.queue.items = vec![item("one"), item("two")];
    app.queue.current = Some(1);
    playing(&mut app);
    let kept = app.seeds.clone();
    let effects = app.dj_move_to(HOST.into());
    assert!(app.dj_sonic_usable(), "sonic is on, and this server can answer it");
    assert_eq!(dj_request(&effects).expect("the new lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 1);
    let first = &app.seeds.more_like[0];
    assert_eq!((first.key.clone(), first.from, first.pinned), (seed("two"), SeedFrom::Anchor, false));
    assert_eq!(app.seeds.more_like[1..], kept.more_like[..], "nothing removed");
    assert!(app.lane.stay_anchored && app.lane.stay_admitted);
    // Preview shows what that pick sent, and keeps nothing more.
    let held = app.seeds.clone();
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds, held);

    // Full all the same: Add song finds no room.
    assert!(!app.seeds.can_take(SeedList::MoreLike));
    app.arm_capture(Capture::Seeds(SeedList::MoreLike));
    browsing(&mut app, &["three"], 0);
    app.handle_action(Action::Activate);
    assert_eq!(app.seeds_refused, Some(SeedRefusal::Full));
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 1);

    // A new queue: two holds its lane — one song a lane.
    app.lane.pending = false;
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    playing(&mut app);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the new queue's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 1, "anchored: one song a lane");

    // The file keeps all nine, and the GUI loads them back; the TUI loads
    // the pins alone.
    let prefs = app.prefs();
    let rows = &prefs.dj.more_like_pins;
    assert_eq!(rows.len(), seeds::SEEDS_MAX + 1);
    assert_eq!(rows.iter().filter(|r| r.pinned).count(), 3);
    let back = App::new(Some(HOST.into()), None, None).with_seeds_sheet(true).with_prefs(&prefs);
    assert!(back.seeds.frozen());
    assert_eq!(back.seeds.more_like.len(), seeds::SEEDS_MAX + 1, "nothing at load trims it");
    let tui = App::new(Some(HOST.into()), None, None).with_prefs(&prefs);
    let pins: Vec<&str> = tui.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
    assert_eq!(pins, ["p3", "p2", "p1"]);

    // Another move: one more row a server move.
    let third = "http://third:3000";
    app.servers.push(known_server(third));
    app.queue.items = vec![at(third, "t")];
    app.queue.current = Some(0);
    app.dj_move_to(third.into());
    // The move forgot what it knew, and no stand-in answers for a server
    // that is not the session's: the move's own turn went without sonic.
    app.dj_info = Some(takes_negatives());
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["t"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 2, "one more a server move");

    // Back in Drift the caps apply: the pins and five unpinned rows, the
    // oldest unpinned gone.
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    let paths: Vec<&str> = app.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
    assert_eq!(paths, ["t", "two", "k5", "k4", "k3", "p3", "p2", "p1"]);

    // The TUI's Stay close keeps its pins alone through the move — eight of
    // them fill More like there, and the song comes in as a ninth row too.
    let mut app = connected_app();
    app.servers = vec![known_server(HOST), known_server(&far.server)];
    for i in 1..=seeds::SEEDS_MAX {
        let name = format!("p{i}");
        app.seeds.add_manual(SeedList::MoreLike, SeedKey::new(&far, &name), track(&name), now);
    }
    app.dj_server = Some(far.server.clone());
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.queue.items = vec![item("one"), item("two")];
    app.queue.current = Some(1);
    playing(&mut app);
    let effects = app.dj_move_to(HOST.into());
    assert_eq!(dj_request(&effects).expect("the new lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 1);
}

/// Sixteen rows on another server, as eight server moves past eight pins
/// would leave them: pushed by hand, so the bar alone is under test.
fn sixteen_on_another_server() -> App {
    let now = crate::clock::Instant::now();
    let far = Origin { server: "http://other:3000".into(), peer: None };
    let mut app = connected_app().with_seeds_sheet(true);
    app.servers = vec![known_server(HOST), known_server(&far.server)];
    for i in 1..=seeds::SEEDS_MAX {
        let name = format!("p{i}");
        app.seeds.add_manual(SeedList::MoreLike, SeedKey::new(&far, &name), track(&name), now);
    }
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    for i in 1..=seeds::SEEDS_MAX {
        let name = format!("a{i}");
        let key = SeedKey::new(&far, &name);
        let row = Seed { key, track: track(&name), pinned: false, from: SeedFrom::Anchor, since: now, ran: std::time::Duration::ZERO };
        app.seeds.more_like.insert(0, row);
    }
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_STORED_MAX);
    // The DJ armed here, on an album whose last song plays.
    app.replace_queue(vec![track("one"), track("two")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    playing(&mut app);
    app
}

#[test]
fn stay_close_at_sixteen_rows_holds_to_nothing_and_preview_agrees() {
    // All a restart brings back (decision 42): the one song finds no room,
    // nothing is evicted, neither the pick nor Preview carries a positive,
    // and the log says so once each time the rule looks.
    let mut app = sixteen_on_another_server();
    let kept = app.seeds.clone();
    let effects = app.play_index(1);
    assert!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds.is_empty());
    assert_eq!(app.seeds, kept, "two is not taken, and nothing is evicted for it");
    assert!(app.lane.logged_stay_full, "the log says so");
    assert!(!app.lane.stay_anchored, "a row removed lets a later pick look again");
    let effects = app.sample_dj();
    assert!(sample_request(&effects).expect("a preview").ask.sonic_seeds.is_empty());
    assert_eq!(app.seeds, kept);

    // A new queue looks again, and a switch into Stay close: each says so anew.
    app.lane.pending = false;
    browsing(&mut app, &["one", "two"], 0);
    app.play_listing(false);
    assert!(!app.lane.logged_stay_full, "a new queue");
    playing(&mut app);
    let effects = app.play_index(1);
    assert!(dj_request(&effects).expect("the new queue's first pick").ask.sonic_seeds.is_empty());
    assert!(app.lane.logged_stay_full && app.seeds == kept);
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Rolling));
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    assert!(!app.lane.logged_stay_full, "a switch into Stay close");

    // A row removed: the next real pick takes the song playing as the
    // sixteenth row, once.
    let mut app = sixteen_on_another_server();
    app.play_index(1);
    let far = Origin { server: "http://other:3000".into(), peer: None };
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: SeedKey::new(&far, "a1") });
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_STORED_MAX);
    assert_eq!((app.seeds.more_like[0].key.clone(), app.seeds.more_like[0].from), (seed("two"), SeedFrom::Anchor));
    assert!(app.lane.stay_anchored && app.lane.stay_admitted);
}

/// A connected app on a server of its own: the worker's memory of a lane
/// (its pool, its refused seeds) is process-wide and keyed by server and
/// epoch, and App epochs restart at the same small numbers — so a test
/// that writes it stands alone (plan C3).
fn app_on(id: &str) -> App {
    let mut app = connected_app().with_seeds_sheet(true);
    app.session.server = id.into();
    app.session.server_id = id.into();
    app
}

/// Stay close on `app`'s own server with `pins` pinned rows, `[one, two]`
/// queued and the DJ armed, something playing.
fn stay_close_on(app: &mut App, pins: usize) {
    let here = app.origin();
    let now = crate::clock::Instant::now();
    for i in 1..=pins {
        let name = format!("p{i}");
        app.seeds.add_manual(SeedList::MoreLike, SeedKey::new(&here, &name), track(&name), now);
    }
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    app.replace_queue(vec![track("one"), track("two")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    playing(app);
}

#[test]
fn stay_close_takes_the_song_playing_when_the_server_refused_every_row() {
    // The phone's review (addendum (c)): a More like whose every row the
    // server refused in this lane has nothing to stay close to either.
    let id = "http://refused-a.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, 3);
    let here = app.origin();
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p3", "p2", "p1"]);
    assert!(app.lane.stay_anchored);
    // The server refuses all three (clause 31), and the pick lands.
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_mark_dead(id, epoch, &["p1", "p2", "p3"]);
    app.apply_event(pick(epoch, vec![track("x")]));
    // Preview agrees with the next pick, and keeps nothing.
    let before = app.seeds.clone();
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds, before);
    app.dj_panel.sample_pending = false;
    // The next real pick takes the song playing, beside the rows refused.
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["two"]);
    let rows: Vec<(&str, SeedFrom, bool)> =
        app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from, s.pinned)).collect();
    assert_eq!(rows[0], ("two", SeedFrom::Anchor, false));
    assert_eq!(app.seeds.positives(&here), ["two", "p3", "p2", "p1"], "the refused rows stay listed");
    assert!(app.lane.stay_anchored && app.lane.stay_admitted);
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, ["two"]);

    // A full list of rows its server refused takes the song as a ninth row.
    let id = "http://refused-b.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, seeds::SEEDS_MAX);
    app.play_index(1);
    let epoch = app.lane.epoch;
    let pins: Vec<String> = (1..=seeds::SEEDS_MAX).map(|i| format!("p{i}")).collect();
    let refused: Vec<&str> = pins.iter().map(String::as_str).collect();
    crate::tui::worker::dj_mark_dead(id, epoch, &refused);
    app.apply_event(pick(epoch, vec![track("x")]));
    app.lane.pending = false;
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like.len(), seeds::SEEDS_MAX + 1);
}

#[test]
fn a_pick_past_eight_usable_rows_leaves_the_stand_in_out_before_a_pin() {
    // The phone's review (addendum (a)): rows refused in one lane are
    // usable again in the next, so More like can hold nine a pick can
    // send — the user's pins go out, and the stand-in stays home.
    let mut app = connected_app().with_seeds_sheet(true);
    let now = crate::clock::Instant::now();
    for i in 1..=seeds::SEEDS_MAX {
        let name = format!("p{i}");
        app.seeds.add_manual(SeedList::MoreLike, seed(&name), track(&name), now);
    }
    app.dj_edit(DjEdit::SeedMode(dj::SonicAnchor::Locked));
    let row = Seed { key: seed("two"), track: track("two"), pinned: false, from: SeedFrom::Anchor, since: now, ran: std::time::Duration::ZERO };
    app.seeds.more_like.insert(0, row);
    app.replace_queue(vec![track("one"), track("two")]);
    app.handle_action(Action::ToggleAutoDj);
    app.dj_info = Some(takes_negatives());
    playing(&mut app);
    let kept = app.seeds.clone();
    let pins: Vec<String> = (1..=seeds::SEEDS_MAX).rev().map(|i| format!("p{i}")).collect();
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, pins, "the eight pins; the stand-in stays home");
    assert_eq!(app.seeds, kept);
    assert!(app.lane.stay_anchored);
    let effects = app.sample_dj();
    assert_eq!(sample_request(&effects).expect("a preview").ask.sonic_seeds, pins);
}

#[test]
fn a_song_the_server_refused_this_lane_is_no_song_to_stay_close_to() {
    let id = "http://refused-c.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, 0);
    // As a Drift fallback found it (clause 31).
    crate::tui::worker::dj_mark_dead(id, app.lane.epoch, &["two"]);
    let effects = app.play_index(1);
    assert!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds.is_empty());
    assert!(app.seeds.more_like.is_empty());
    assert!(!app.lane.stay_anchored, "the lane keeps looking");
    let effects = app.sample_dj();
    assert!(sample_request(&effects).expect("a preview").ask.sonic_seeds.is_empty());
    // The next song that plays comes in.
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    let effects = app.play_index(2);
    assert_eq!(dj_request(&effects).expect("x, the last, asks").ask.sonic_seeds, ["x"]);
    let rows: Vec<(&str, SeedFrom)> = app.seeds.more_like.iter().map(|s| (s.key.path.as_str(), s.from)).collect();
    assert_eq!(rows, [("x", SeedFrom::Anchor)]);
    assert!(app.lane.stay_admitted);
}

#[test]
fn after_its_own_song_a_stay_close_lane_takes_no_other_though_the_server_refuses_it() {
    let id = "http://refused-d.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, 0);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);
    assert!(app.lane.stay_admitted);
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_mark_dead(id, epoch, &["two"]);
    app.apply_event(pick(epoch, vec![track("x")]));
    let effects = app.play_index(2);
    assert!(dj_request(&effects).expect("x, the last, asks").ask.sonic_seeds.is_empty());
    let rows: Vec<&str> = app.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
    assert_eq!(rows, ["two"], "one song a lane");
    assert!(app.lane.stay_anchored);
    let effects = app.sample_dj();
    assert!(sample_request(&effects).expect("a preview").ask.sonic_seeds.is_empty());
}

#[test]
fn a_stay_close_list_the_user_emptied_stays_empty() {
    let mut app = connected_app().with_seeds_sheet(true);
    stay_close_on(&mut app, 3);
    let effects = app.play_index(1);
    assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p3", "p2", "p1"]);
    app.apply_event(pick(app.lane.epoch, vec![track("x")]));
    for name in ["p1", "p2", "p3"] {
        app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: seed(name) });
    }
    let effects = app.play_index(2);
    assert!(dj_request(&effects).expect("x, the last, asks").ask.sonic_seeds.is_empty());
    assert!(app.seeds.more_like.is_empty(), "nothing comes in for a list the user emptied");
    assert!(app.lane.stay_anchored);
    let effects = app.sample_dj();
    assert!(sample_request(&effects).expect("a preview").ask.sonic_seeds.is_empty());
}

#[test]
fn a_stay_close_lane_the_user_leaves_with_refused_rows_alone_takes_no_song() {
    // The phone's "never for the user's removals" (decision 42): the server
    // refused p1 and the lane stayed close to p2; the user then takes p2
    // out — removed, or moved to Less like. Only refused rows are left, but
    // the user's edit, not a refusal, left them: nothing comes in.
    for (k, moved) in [false, true].into_iter().enumerate() {
        let id = format!("http://emptied-{k}.test:3000");
        let mut app = app_on(&id);
        stay_close_on(&mut app, 2);
        let here = app.origin();
        let effects = app.play_index(1);
        assert_eq!(dj_request(&effects).expect("the lane's first pick").ask.sonic_seeds, ["p2", "p1"]);
        let epoch = app.lane.epoch;
        crate::tui::worker::dj_mark_dead(&id, epoch, &["p1"]);
        app.apply_event(pick(epoch, vec![track("x")]));
        let effects = app.request_turn();
        assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["p2"], "p1 refused");
        app.apply_event(pick(epoch, vec![track("y")]));
        let p2 = SeedKey::new(&here, "p2");
        if moved {
            app.dj_edit(DjEdit::SeedMove { from: SeedList::MoreLike, key: p2.clone() });
            assert!(app.seeds.holds(SeedList::LessLike, &p2));
        } else {
            app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: p2 });
        }
        let effects = app.sample_dj();
        assert!(sample_request(&effects).expect("a preview").ask.sonic_seeds.is_empty(), "moved: {moved}");
        app.dj_panel.sample_pending = false;
        let effects = app.request_turn();
        assert!(dj_request(&effects).expect("a real pick").ask.sonic_seeds.is_empty(), "moved: {moved}: no positives");
        let rows: Vec<&str> = app.seeds.more_like.iter().map(|s| s.key.path.as_str()).collect();
        assert_eq!(rows, ["p1"], "moved: {moved}: nothing taken");
        assert!(app.lane.stay_anchored && !app.lane.stay_admitted);
    }

    // A refusal of every row is the server's, whatever the user removes of
    // them after: the lane takes the song playing, as the phone does.
    let id = "http://emptied-refused.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, 3);
    let here = app.origin();
    app.play_index(1);
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_mark_dead(id, epoch, &["p1", "p2", "p3"]);
    app.apply_event(pick(epoch, vec![track("x")]));
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: SeedKey::new(&here, "p3") });
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["two"]);
    assert_eq!((app.seeds.more_like[0].key.path.as_str(), app.seeds.more_like[0].from), ("two", SeedFrom::Anchor));

    // A song added since is something to stay close to again, and its own
    // refusal is the server's: the lane then takes the song playing.
    let id = "http://emptied-added.test:3000";
    let mut app = app_on(id);
    stay_close_on(&mut app, 2);
    let here = app.origin();
    app.play_index(1);
    let epoch = app.lane.epoch;
    crate::tui::worker::dj_mark_dead(id, epoch, &["p1"]);
    app.apply_event(pick(epoch, vec![track("x")]));
    app.dj_edit(DjEdit::SeedRemove { list: SeedList::MoreLike, key: SeedKey::new(&here, "p2") });
    app.seeds_picked(SeedList::MoreLike, track("q"));
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["q"]);
    app.apply_event(pick(epoch, vec![track("y")]));
    crate::tui::worker::dj_mark_dead(id, epoch, &["q"]);
    let effects = app.request_turn();
    assert_eq!(dj_request(&effects).expect("a real pick").ask.sonic_seeds, ["two"]);
    assert_eq!(app.seeds.more_like[0].from, SeedFrom::Anchor);
    assert!(app.lane.stay_admitted);
}

// ── Play reporting (docs/ux-contracts/play-reporting.md) ──────────────────

fn stats_app() -> App {
    let mut app = connected_app();
    app.session.server = "http://host:3000".into();
    app.session.server_id = "http://host:3000".into();
    app
}

fn status_at(url: &str, position: f64, paused: bool) -> Event {
    Event::Status(PlayerStatus { playing: true, paused, position, duration: 200.0, volume: 1.0, source: url.to_string() })
}

/// The batch a tick sent, if any: its body, its reach and its ids.
fn reported(effects: &[Effect]) -> Option<(serde_json::Value, Reach, Vec<String>)> {
    effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::ReportPlays { reach, body, ids }) => Some((body.clone(), reach.clone(), ids.clone())),
        _ => None,
    })
}

#[test]
fn a_play_that_runs_out_is_reported_completed_with_the_time_listened() {
    let mut app = stats_app();
    let mut first = item("a.mp3");
    first.track.metadata.duration = Some(200.0);
    app.queue.replace(vec![first, item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in 0..=12 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    let effects = app.apply_event(ended(&effects));
    assert!(matches!(effects.first(), Some(Effect::Audio(AudioCmd::Play { .. }))), "the queue advances");
    let effects = app.tick();
    let (body, reach, ids) = reported(&effects).expect("the finished play goes out on the next tick");
    assert_eq!(reach.base, "http://host:3000");
    assert_eq!(ids.len(), 1);
    let play = &body["plays"][0];
    assert_eq!(play["filePath"], "a.mp3");
    assert_eq!(play["outcome"], "completed");
    assert_eq!(play["playedMs"], 12_000);
    assert_eq!(play["durationMs"], 200_000);
    assert_eq!(play["source"], "manual");
    assert_eq!(body["client"]["name"], "mstream-terminal-player");
    assert_eq!(app.stats.session.as_ref().map(|s| s.file_path.as_str()), Some("b.mp3"), "the next track's session is open");
    assert!(reported(&app.tick()).is_none(), "one batch in flight at a time");
}

#[test]
fn a_skip_is_reported_skipped_a_seek_adds_no_time_and_a_pause_is_counted() {
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in [0.0, 1.0, 2.0] {
        app.apply_event(status_at(&url, p, false));
    }
    app.apply_event(status_at(&url, 2.0, true)); // paused
    app.apply_event(status_at(&url, 2.0, true));
    app.apply_event(status_at(&url, 2.0, false)); // resumed
    app.apply_event(status_at(&url, 50.0, false)); // a seek: adds nothing
    app.apply_event(status_at(&url, 51.0, false));
    app.apply_event(status_at(&url, 52.0, false));
    app.skip(true);
    let (body, ..) = reported(&app.tick()).expect("the skipped play goes out");
    let play = &body["plays"][0];
    assert_eq!(play["outcome"], "skipped");
    assert_eq!(play["playedMs"], 4_000, "two seconds before the pause, two after the seek");
    assert_eq!(play["pauseCount"], 1);
}

#[test]
fn a_session_under_a_second_is_never_posted() {
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    app.apply_event(status_at(&url, 0.0, false));
    app.apply_event(status_at(&url, 0.5, false));
    app.skip(true);
    assert!(reported(&app.tick()).is_none());
    assert!(app.stats.outbox.is_empty());
}

#[test]
fn a_kept_batch_waits_a_minute_and_a_settled_or_dropped_one_leaves_the_outbox() {
    use crate::tui::worker::ReportOutcome;
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    let effects = app.skip(true);
    let (_, _, ids) = reported(&app.tick()).expect("posted");
    app.apply_event(Event::PlaysReported { ids: ids.clone(), outcome: ReportOutcome::Kept("offline".into()) });
    assert_eq!(app.stats.outbox.len(), 1, "kept");
    let now = crate::clock::Instant::now();
    assert!(reported(&app.tick_at(now)).is_none(), "not before the minute");
    let (_, _, again) = reported(&app.tick_at(now + std::time::Duration::from_secs(61))).expect("the minute is up");
    assert_eq!(again, ids);
    app.apply_event(Event::PlaysReported { ids: ids.clone(), outcome: ReportOutcome::Settled(ids.clone()) });
    assert!(app.stats.outbox.is_empty(), "settled");

    // The second track, dropped by the server: it leaves too.
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    // The last row: the skip stops playback, and the Stop the app sends
    // is what closes the session (the hook the action funnel runs).
    let effects = app.skip(true);
    app.note_pending(&effects);
    let (_, _, ids) = reported(&app.tick()).expect("posted");
    app.apply_event(Event::PlaysReported { ids, outcome: ReportOutcome::Dropped("malformed".into()) });
    assert!(app.stats.outbox.is_empty(), "dropped");
}

#[test]
fn a_peer_rows_play_goes_to_the_parent_with_the_peer_id_and_a_snapshot() {
    let mut app = stats_app();
    let mut row = item("music/peer.mp3");
    row.origin.peer = Some(3);
    row.track.metadata.title = Some("Peer song".into());
    row.track.metadata.artist = Some("Them".into());
    app.queue.replace(vec![row, item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    app.skip(true);
    let (body, reach, _) = reported(&app.tick()).expect("posted to the parent");
    assert_eq!(reach.peer, None, "never through the peer proxy");
    assert_eq!(reach.base, "http://host:3000");
    let play = &body["plays"][0];
    assert_eq!(play["peerId"], 3);
    assert_eq!(play["track"]["title"], "Peer song");
    assert_eq!(play["track"]["artist"], "Them");
}

#[test]
fn a_server_without_the_stats_api_gets_one_legacy_scrobble_at_thirty_seconds_and_no_batch() {
    let mut app = stats_app();
    app.capabilities.stats = false;
    app.queue.replace(vec![item("a.mp3"), item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    let mut scrobbles = 0;
    for p in 0..=35 {
        let effects = app.apply_event(status_at(&url, f64::from(p), false));
        scrobbles += effects.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::Scrobble { .. }))).count();
        if p < 30 {
            assert_eq!(scrobbles, 0, "not before thirty seconds");
        }
    }
    assert_eq!(scrobbles, 1, "once");
    app.skip(true);
    assert!(reported(&app.tick()).is_none(), "no batch for a server without the Stats API");
    assert!(app.stats.outbox.is_empty());
}

#[test]
fn the_outbox_and_a_checkpointed_session_survive_a_restart() {
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    let effects = app.skip(true); // a's play is owed; b's session opens
    let url = played_url(&effects);
    for p in 0..=7 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    let snapshot = app.stats_snapshot().expect("something to keep");
    assert_eq!(snapshot.outbox.len(), 1);
    assert!(snapshot.inflight.is_some());
    let text = serde_json::to_string(&snapshot).unwrap();
    let back: super::stats::StatsSnapshot = serde_json::from_str(&text).unwrap();
    let mut next = stats_app();
    next.restore_stats(back);
    assert_eq!(next.stats.instance_id, app.stats.instance_id, "one id per install");
    assert_eq!(next.stats.outbox.len(), 2, "the owed play and the session left behind");
    let recovered = &next.stats.outbox[1].play;
    assert_eq!((recovered.outcome, recovered.played_ms), (super::stats::Outcome::Stopped, 7_000));
    let (body, ..) = reported(&next.tick()).expect("owed plays go out on the first tick");
    assert_eq!(body["plays"].as_array().unwrap().len(), 2);
}

// ── The adversarial review's regressions (2026-09-26) ───────────────────────

#[test]
fn a_long_run_of_unreachable_rows_walks_without_recursing() {
    let _en = english();
    // Hundreds of restored rows from a server that is gone used to re-enter
    // `play_index` once per row and overflow the stack (the review's 450
    // rows on a Windows main thread). A thread with a small stack proves
    // the walk is flat: it ends in the one Stop, with the rows counted.
    let walked = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let mut app = connected_app();
            let rows: Vec<Queued> = (0..600).map(|i| at("http://gone", &format!("music/lost{i}.mp3"))).collect();
            app.queue.replace(rows);
            let effects = app.play_index(0);
            assert_eq!(effects, vec![Effect::Audio(AudioCmd::Stop)], "every row failed: the walk ends in one Stop");
            assert!(app.queue.current.is_none() && app.now_playing.is_none());
            app.message.as_ref().map(|m| m.text.clone()).unwrap_or_default()
        })
        .unwrap()
        .join()
        .expect("the walk must not overflow the stack");
    assert!(walked.contains("Can't play these tracks"), "{walked}");
}

#[test]
fn a_last_row_started_from_idle_asks_for_its_turn_when_it_starts_playing() {
    // Arm, then start the one row from a stopped player: the top-up rule saw
    // an idle status when the row started; the first status of the play is
    // when it can see a live last row (auto-dj clause 13).
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    assert!(app.dj_armed());
    app.lane.pending = false;
    let effects = app.play_index(0);
    app.note_pending(&effects); // the shells' hook: the Play arms the starting gate
    assert!(dj_request(&effects).is_none(), "idle at the start: nothing yet");
    let url = played_url(&effects);
    let effects = app.apply_event(status_at(&url, 0.0, false));
    assert!(dj_request(&effects).is_some(), "the play's first status looks at the queue's end: {effects:?}");
}

#[test]
fn the_queues_end_with_the_dj_armed_asks_for_the_turn_that_never_came() {
    // A turn that failed (owed) or never fired: the end of the queue is the
    // retry (auto-dj clauses 32–33) rather than silence with the DJ on.
    let mut app = connected_app();
    app.replace_queue(vec![track("a")]);
    app.handle_action(Action::ToggleAutoDj);
    playing(&mut app);
    let _ = app.play_index(0);
    app.lane.pending = false;
    let effects = app.skip(true);
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop)));
    assert!(dj_request(&effects).is_some(), "the queue's end asks again: {effects:?}");
}

#[test]
fn a_stray_status_folds_nothing_and_a_lap_of_a_looping_track_is_a_play_of_its_own() {
    let mut app = stats_app();
    let mut first = item("a.mp3");
    first.track.metadata.duration = Some(10.0);
    app.queue.replace(vec![first, item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    // The tail of a track that failed to give way names another source:
    // it adds nothing to this row's session, and resets no failure count.
    app.failures = 2;
    app.apply_event(status_at("http://host:3000/media/other.mp3", 50.0, false));
    assert_eq!(app.stats.session.as_ref().unwrap().played_ms, 0, "a foreign source folds nothing");
    assert_eq!(app.failures, 2, "and resets nothing about this row");
    // Gapless repeat-one: the position runs to the end and starts over on
    // the same source. That is a completed play and a fresh session.
    for p in 0..=9 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    app.apply_event(status_at(&url, 0.5, false));
    assert_eq!(app.stats.outbox.len(), 1, "the lap posted a play");
    assert_eq!(app.stats.outbox[0].play.outcome, super::stats::Outcome::Completed);
    let again = app.stats.session.as_ref().expect("a fresh session opened for the next lap");
    assert_eq!(again.source_url.as_deref(), Some(url.as_str()));
    assert!(again.played_ms < 1000, "the new lap starts from nothing");
}

#[test]
fn one_kept_server_does_not_hold_another_servers_plays_behind_it() {
    use crate::tui::worker::ReportOutcome;
    let mut app = stats_app();
    app.servers.push(KnownServer {
        id: "http://away:4000".into(),
        name: "away".into(),
        token: Some("ta".into()),
        username: None,
        self_signed: false,
        peer: None,
        pairing: None,
        dj: Default::default(),
    });
    let away = Queued { dj: None, origin: Origin { server: "http://away:4000".into(), peer: None }, track: track("far.mp3") };
    app.queue.replace(vec![away, item("home.mp3")]);
    // The away row plays and is skipped: its play is owed to away.
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    let effects = app.skip(true);
    let url = played_url(&effects);
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    // The away server keeps the batch: the home play, ended now, still goes
    // out while away waits its minute — before, away's batch was retried
    // forever first and home's plays never left.
    let (_, reach, ids) = reported(&app.tick()).expect("away's batch");
    assert!(reach.base.starts_with("http://away:4000"), "{reach:?}");
    app.apply_event(Event::PlaysReported { ids, outcome: ReportOutcome::Kept("offline".into()) });
    let effects = app.skip(true);
    app.note_pending(&effects);
    let now = crate::clock::Instant::now();
    let (_, reach, _) = reported(&app.tick_at(now)).expect("home's batch goes out at once");
    assert!(reach.base.starts_with("http://host:3000"), "{reach:?}");
}

#[test]
fn a_connected_for_another_identity_starts_a_fresh_session_without_the_old_token() {
    let mut app = connected_app();
    app.session.token = Some("tok-a".into());
    app.session.username = Some("paul".into());
    app.apply_event(Event::Connected {
        server: "http://127.0.0.1:5000".into(),
        id: "mstream+iroh://endpointb".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    assert_eq!(app.session.server_id, "mstream+iroh://endpointb");
    assert!(app.session.token.is_none(), "the old server's token does not ride to the new one");
    assert!(app.session.username.is_none());
    // A reconnect to the same identity keeps what it had.
    app.session.token = Some("tok-b".into());
    app.apply_event(Event::Connected {
        server: "http://127.0.0.1:5000".into(),
        id: "mstream+iroh://endpointb".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    assert_eq!(app.session.token.as_deref(), Some("tok-b"));
}

/// A server that comes up in the place of another, by its answer alone, had
/// the other's word on certificates: one that nobody vouches for was taken from
/// it, or its own, which the user had said yes to, was refused. It has what is
/// saved of it, a connected server what is saved of its parent, whatever its own
/// entry says, and a tunnel none. One that is not saved keeps what it was asked
/// with. So is the account's name saved, which nobody's took the place of: what
/// is played there is reported under it, and the server chosen again known by it.
#[test]
fn a_server_that_comes_up_in_the_place_of_another_has_its_own_trust_and_account() {
    let [shed, new, barn] = ["https://shed:3000", "https://new:3000", "mstream+iroh://endpointb"];
    let of_shed = crate::config::peer_identity(shed, 7);
    let nas = nas();
    let cases = [
        // The server, where it answers, the last one's flag, and its own.
        (OFFICE, OFFICE, true, false),
        (shed, shed, false, true),
        (of_shed.as_str(), shed, false, true),
        (of_shed.as_str(), NAS_BRIDGE, false, true),
        (nas.as_str(), ATTIC, true, false),
        (barn, NAS_BRIDGE, true, false),
        (new, new, true, true),
        (new, new, false, false),
    ];
    for (id, server, last, own) in cases {
        let mut app = federated_app();
        app.servers.push(known_server(OFFICE));
        app.servers.push(KnownServer { self_signed: true, username: Some("ann".into()), ..known_server(shed) });
        app.servers.push(KnownServer { peer: Some((shed.into(), 7)), ..known_server(&of_shed) });
        app.session.self_signed = last;
        app.session.username = Some("bo".into());
        app.apply_event(connected_to(server, id, "t"));
        assert_eq!(app.session.server_id, id);
        assert_eq!(app.session.self_signed, own, "{id} at {server}, after one with {last}");
        let who = (crate::config::account_of(id) == shed).then_some("ann");
        assert_eq!(app.session.username.as_deref(), who, "{id}");
    }
}

#[test]
fn a_restored_spot_follows_its_track_through_queue_edits() {
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("b.mp3"), item("c.mp3"), item("d.mp3")]);
    app.queue.current = Some(2);
    app.now_playing = Some(track("c.mp3"));
    app.resume_spot = Some((2, 95.0));
    app.resume_track = Some("c.mp3".into());
    // A row removed above: Space still resumes C at 1:35, where it stands now.
    let _ = app.remove_queue_row(0);
    assert_eq!(app.queue.current, Some(1));
    let effects = app.handle_action(Action::PlayPause);
    assert!(played_url(&effects).contains("c.mp3"), "{effects:?}");
    assert!(effects.contains(&Effect::Audio(AudioCmd::Seek(95.0))));
    // The spot's own row removed: whatever plays next starts from nothing.
    let mut app = stats_app();
    app.queue.replace(vec![item("a.mp3"), item("c.mp3"), item("d.mp3")]);
    app.queue.current = Some(1);
    app.now_playing = Some(track("c.mp3"));
    app.resume_spot = Some((1, 95.0));
    app.resume_track = Some("c.mp3".into());
    let _ = app.remove_queue_row(1);
    let effects = app.handle_action(Action::PlayPause);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Seek(_)))), "no seek into another track: {effects:?}");
}

#[test]
fn a_reply_from_the_server_the_session_left_fills_nothing() {
    // The review's stale-reply hole: a slow Artists answer from the old
    // server landed after the switch and filled the new server's Artists,
    // and playing a hit stamped the new server as its origin. The ask is
    // stamped with the session generation; a reply must carry it.
    let mut app = connected_app();
    app.select_tab(1);
    app.handle_action(Action::Activate); // into Artists on the old server
    let old = app.session_gen();
    app.shed_server_state();
    assert_ne!(app.session_gen(), old, "a switch moves the generation on");
    // The new server's own walk wants the same node.
    app.library_stack.enter(LibraryNode::Artists(crate::api::types::MoodFilter::NONE));
    app.apply_event(Event::Library {
        generation: old,
        dest: Tab::Library,
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Artists(vec!["Old Server's Band".into()]),
    });
    assert!(app.library.entries.is_empty(), "the old server's answer is dropped: {:?}", labels(&app));
    app.apply_event(Event::Library {
        generation: app.session_gen(),
        dest: Tab::Library,
        node: LibraryNode::Artists(crate::api::types::MoodFilter::NONE),
        data: LibraryData::Artists(vec!["Signal Chain".into()]),
    });
    assert_eq!(labels(&app), vec!["..", "Signal Chain"], "the new server's answer lands");
}

#[test]
fn a_search_reply_from_the_server_the_session_left_is_dropped_even_for_the_same_words() {
    let mut app = connected_app();
    app.handle_action(Action::StartSearch);
    for c in "moon".chars() {
        app.handle_action(Action::Input(c));
    }
    app.handle_action(Action::Submit);
    let old = app.session_gen();
    app.shed_server_state();
    assert!(app.search_submitted.is_none(), "a switch wants no search of the old server's");
    // The same words, typed again on the new server.
    app.handle_action(Action::StartSearch);
    for c in "moon".chars() {
        app.handle_action(Action::Input(c));
    }
    app.handle_action(Action::Submit);
    app.apply_event(Event::SearchResults { generation: old, query: "moon".into(), results: Box::default() });
    assert!(app.search_hits.is_none(), "the old server's hits are not the new server's");
    app.apply_event(Event::SearchResults {
        generation: app.session_gen(),
        query: "moon".into(),
        results: Box::default(),
    });
    assert!(app.search_hits.is_some());
}

#[test]
fn a_re_login_on_a_proxied_peer_signs_in_through_the_parent_and_keeps_the_peer() {
    // The review's finding: the parent's token expired while a peer was
    // browsed through it; the sign-in pinged the parent plainly, so the
    // header named the peer while the browser listed the parent's library
    // and new rows carried the wrong origin. The sign-in names the peer.
    let mut app = App::new(None, None, None);
    let parent = "http://10.0.0.5:3000";
    app.connected = true;
    app.session.server = parent.into();
    app.session.server_id = crate::config::peer_identity(parent, 3);
    app.session.peer = Some((parent.into(), 3));
    app.session.token = Some("stale".into());

    app.apply_event(refused(&app));
    assert_eq!(app.session.server, parent, "the sign-in aims at the parent, which holds the accounts");
    assert_eq!(app.peer_behind(parent), Some(3), "and carries the peer");
    // A sign-in at a server that is not the peer's parent carries none.
    app.session.peer = Some(("http://10.0.0.9:3000".into(), 3));
    assert_eq!(app.peer_behind(parent), None);
}

#[test]
fn an_owed_play_waits_for_the_account_it_was_made_under() {
    // The review's finding (a shared config directory): one user quits
    // mid-song, another signs in to the same server, and the first user's
    // play was posted as the second's listening. The play carries its
    // account and waits for it.
    let mut app = stats_app();
    app.session.username = Some("alice".into());
    let mut first = item("a.mp3");
    first.track.metadata.duration = Some(200.0);
    app.queue.replace(vec![first, item("b.mp3")]);
    let effects = app.handle_action(Action::PlayPause);
    let url = played_url(&effects);
    assert_eq!(app.stats.session.as_ref().and_then(|s| s.account.clone()).as_deref(), Some("alice"));
    for p in 0..=12 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    app.apply_event(ended(&effects));
    assert_eq!(app.stats.outbox[0].account.as_deref(), Some("alice"), "the play is stamped");

    // Bob signs in before the flush: alice's play is held, not posted as his.
    app.session.username = Some("bob".into());
    assert!(reported(&app.tick()).is_none(), "nothing goes out under bob");
    assert_eq!(app.stats.outbox.len(), 1, "and nothing is dropped");
    // A play from before the stamp existed (no account) posts as it always did.
    let mut legacy = app.stats.outbox[0].clone();
    legacy.play.id = "legacy".into();
    legacy.account = None;
    app.stats.outbox.push(legacy);
    app.stats.flush_wanted = true;
    let (body, _, ids) = reported(&app.tick()).expect("the unstamped play goes out");
    assert_eq!(ids, vec!["legacy".to_string()]);
    assert_eq!(body["plays"].as_array().unwrap().len(), 1);
    app.stats_reported(ids, crate::tui::worker::ReportOutcome::Settled(vec!["legacy".into()]));

    // Alice is back: her play goes out.
    app.session.username = Some("alice".into());
    app.stats.flush_wanted = true;
    let (_, _, ids) = reported(&app.tick()).expect("alice's play goes out under alice");
    assert_eq!(ids.len(), 1);
}

#[test]
fn a_details_block_answering_after_a_newer_rating_keeps_the_new_rating() {
    // The review's race: rate a track while its details fetch is still out,
    // and the older reply's rating won in the sheet and the bar's card while
    // the queue's copy was right.
    let mut app = connected_app();
    app.queue.replace(vec![item("a.mp3")]);
    let origin = Origin { server: "http://host:3000".into(), peer: None };
    let asked = app.fetch_track_info(&origin, "a.mp3");
    assert!(matches!(asked.as_slice(), [Effect::Api(ApiCmd::TrackInfo { .. })]), "{asked:?}");
    app.rate_track(&origin, "a.mp3", Some(8));
    let mut block = track("a.mp3");
    block.metadata.rating = Some(4); // the server's copy from before the write
    app.consume_track_info("a.mp3".into(), Some(block));
    assert_eq!(app.track_info.as_ref().and_then(|t| t.metadata.rating), Some(8), "the newer write stands in the block");
    assert_eq!(app.rating_of("a.mp3"), Some(8));

    // A block asked for after the write is the truth and is taken whole.
    app.fetch_track_info(&origin, "a.mp3");
    let mut block = track("a.mp3");
    block.metadata.rating = Some(2);
    app.consume_track_info("a.mp3".into(), Some(block));
    assert_eq!(app.rating_of("a.mp3"), Some(2));
    assert_eq!(app.rating_known("nowhere.mp3"), None, "no copy, no word");
}

#[test]
fn a_full_art_cache_lets_go_of_the_oldest_cover_nothing_on_screen_needs() {
    // The review's finding: the cache evicted by clearing everything at the
    // cap, so a wall page over the cap re-asked for its covers every frame.
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "queued.jpeg")]);
    app.queue_on_view(0..1);
    app.now_playing = Some(track_with_cover("lib/p.mp3", "playing.jpeg"));
    app.fetch_art_from("queued.jpeg", None, true);
    app.fetch_art_from("playing.jpeg", None, true);
    for i in 0..ART_CACHE_CAP - 2 {
        app.fetch_art_from(&format!("wall{i}.jpeg"), None, true);
    }
    assert_eq!(app.art.len(), ART_CACHE_CAP);
    app.fetch_art_from("new.jpeg", None, true);
    assert_eq!(app.art.len(), ART_CACHE_CAP, "one out, one in");
    assert!(!app.art.contains_key("wall0.jpeg"), "the oldest unpinned cover went");
    for kept in ["queued.jpeg", "playing.jpeg", "new.jpeg", "wall1.jpeg"] {
        assert!(app.art.contains_key(kept), "{kept} stays");
    }
    // A slot given back by an unanswered ask is forgotten, not evicted twice.
    app.art.remove("wall1.jpeg");
    app.fetch_art_from("newer.jpeg", None, true);
    assert!(app.art.contains_key("wall2.jpeg") && app.art.contains_key("newer.jpeg"), "nothing else went for a gap");
}

#[test]
fn the_action_sheets_cover_stays_while_the_sheet_does() {
    // The review of performance audit #91: the sheet draws its track's
    // cover from the cache without claiming it, and with queued rows no
    // longer pinned a claim elsewhere could evict it from the open sheet.
    let mut app = connected_app();
    let art = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    app.fetch_art_file("sheet.jpeg");
    app.apply_event(Event::AlbumArt { file: "sheet.jpeg".into(), art: Some(art), settled: true, small: true });
    app.set_sheet_on_view(Some("sheet.jpeg".into()));
    for i in 0..2 * ART_CACHE_CAP {
        app.fetch_art_file(&format!("wall{i}.jpeg"));
    }
    assert!(app.art.get("sheet.jpeg").is_some_and(Option::is_some), "the oldest entry, and still here");
    assert_eq!(app.art.len(), ART_CACHE_CAP);

    // Closed, it is one more cover.
    app.set_sheet_on_view(None);
    app.fetch_art_file("after.jpeg");
    assert!(!app.art.contains_key("sheet.jpeg"));
}

#[test]
fn a_cover_that_lands_after_the_cache_let_go_of_its_claim_is_still_evictable() {
    // Performance audit #90: a wall page flipped past before its covers
    // landed was filed back outside the eviction order — kept for the
    // session, past the cap, with its source bytes. Dropped instead, it
    // would be asked for again every frame while it is still on screen.
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "queued.jpeg")]);
    app.queue_on_view(0..1);
    app.fetch_art_from("queued.jpeg", None, true);
    for i in 0..ART_CACHE_CAP {
        app.fetch_art_file(&format!("old{i}.jpeg"));
    }
    for i in 0..ART_CACHE_CAP {
        app.fetch_art_file(&format!("new{i}.jpeg"));
    }
    assert!(!app.art.contains_key("old0.jpeg"), "the first page's claims went while still out");

    let art = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    for i in 0..ART_CACHE_CAP {
        app.apply_event(Event::AlbumArt { file: format!("old{i}.jpeg"), art: Some(art.clone()), settled: true, small: true });
    }
    assert_eq!(app.art.len(), ART_CACHE_CAP, "the answers are kept, and the cap holds");
    assert_eq!(app.art_order.len(), app.art.len(), "every entry is one eviction can reach");
    assert!(app.art.contains_key("old255.jpeg") && app.art.contains_key("queued.jpeg"));

    // Reachable means it goes: a fresh page lets every one of them go.
    for i in 0..ART_CACHE_CAP {
        app.fetch_art_file(&format!("next{i}.jpeg"));
    }
    assert!(app.art.keys().all(|k| k.starts_with("next") || k == "queued.jpeg"), "nothing outlived the cap");
    assert_eq!(app.art.len(), ART_CACHE_CAP);
}

#[test]
fn a_shape_that_lands_after_the_cache_let_go_of_its_claim_is_still_evictable() {
    // The waveforms' copy of the covers' rule (performance audit #90).
    let mut app = connected_app();
    let origin = Origin { server: "http://host:3000".into(), peer: None };
    for i in 0..2 * ART_CACHE_CAP {
        app.fetch_waveform(&format!("t{i}.mp3"), &origin);
    }
    for i in 0..ART_CACHE_CAP {
        app.apply_event(shape_of(&format!("t{i}.mp3"), Some(vec![1]), true));
    }
    assert_eq!(app.waveforms.len(), ART_CACHE_CAP);
    assert_eq!(app.waveform_order.len(), app.waveforms.len());
}

/// Pretend `name`'s last failed ask happened `secs` ago.
fn age_rung<K, Q>(retry: &mut HashMap<K, TunnelRetry>, name: &Q, secs: u64)
where
    K: std::borrow::Borrow<Q> + Eq + std::hash::Hash,
    Q: Eq + std::hash::Hash + ?Sized,
{
    retry.get_mut(name).expect("a failure on the ladder").failed_at =
        crate::clock::Instant::now() - std::time::Duration::from_secs(secs);
}

fn unanswered(file: &str) -> Event {
    Event::AlbumArt { file: file.into(), art: None, settled: false, small: true }
}

#[test]
fn a_wall_cover_whose_ask_failed_waits_its_rung_before_it_is_asked_again() {
    // Performance audit #89: the wall and the queue panel claim whatever
    // is missing on every frame, so a cover the server kept failing was
    // asked for every other frame — ~500 requests a second for a 300x90
    // wall answering 500. The slot is still given back; the next ask waits
    // out the tunnels' ladder.
    let mut app = connected_app();
    assert!(app.fetch_art_file("aa.jpeg").is_some());
    app.apply_event(unanswered("aa.jpeg"));
    assert!(!app.art.contains_key("aa.jpeg"), "the slot is given back, as ever");
    assert!(!app.wants_art("aa.jpeg") && app.fetch_art_file("aa.jpeg").is_none(), "but the next frame does not ask");

    age_rung(&mut app.art_retry, "aa.jpeg", 5);
    assert!(app.wants_art("aa.jpeg") && app.fetch_art_file("aa.jpeg").is_some(), "five seconds on, it does");

    // A second failure climbs a rung.
    app.apply_event(unanswered("aa.jpeg"));
    age_rung(&mut app.art_retry, "aa.jpeg", 6);
    assert!(app.fetch_art_file("aa.jpeg").is_none(), "ten seconds, this time");
    age_rung(&mut app.art_retry, "aa.jpeg", 10);
    assert!(app.fetch_art_file("aa.jpeg").is_some());

    // An answer, even "no art", is the end of the ladder.
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: None, settled: true, small: true });
    assert!(app.art_retry.is_empty());
}

#[test]
fn a_queue_rows_cover_whose_ask_failed_waits_its_rung_too() {
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg")]);
    assert!(app.fetch_queue_art(0).is_some());
    app.apply_event(unanswered("aa.jpeg"));
    assert!(app.fetch_queue_art(0).is_none());
    age_rung(&mut app.art_retry, "aa.jpeg", 5);
    assert!(app.fetch_queue_art(0).is_some());

    // A new way to the server is news: what failed is asked for at once.
    app.apply_event(unanswered("aa.jpeg"));
    assert!(app.fetch_queue_art(0).is_none());
    app.apply_event(Event::Retargeted { identity: "elsewhere".into(), server: "http://x/".into(), token: None });
    assert!(app.fetch_queue_art(0).is_some());
}

#[test]
fn failed_asks_leave_no_names_behind_in_the_eviction_order() {
    // Performance audit #89: each re-claim pushed the name onto the order
    // again, and the order was only pruned at the cap — which a cache of
    // failures never reaches. ~90 MB an hour for one failing wall page.
    let mut app = connected_app();
    let origin = Origin { server: "http://host:3000".into(), peer: None };
    for _ in 0..1000 {
        assert!(!app.fetch_art_from("aa.jpeg", None, true).is_empty());
        app.apply_event(unanswered("aa.jpeg"));
        assert!(app.fetch_waveform("a.mp3", &origin).is_some());
        app.apply_event(shape_of("a.mp3", None, false));
    }
    assert!(app.art_order.is_empty() && app.art.is_empty());
    assert!(app.waveform_order.is_empty() && app.waveforms.is_empty());
}

#[test]
fn a_long_outage_across_a_big_wall_leaves_only_the_rungs_still_worth_keeping() {
    // The review of performance audit #89: a rung went only with a settled
    // answer or a way coming up, so an outage browsed across a big wall
    // left one behind per cover shown, outside any cap.
    let mut app = connected_app();
    for i in 0..RETRY_KEPT - 30 {
        let name = format!("gone{i}.jpeg");
        app.fetch_art_file(&name);
        app.apply_event(unanswered(&name));
        age_rung(&mut app.art_retry, &name, 180);
    }
    for i in 0..30 {
        let name = format!("near{i}.jpeg");
        app.fetch_art_file(&name);
        app.apply_event(unanswered(&name));
        app.apply_event(unanswered(&name));
    }
    assert_eq!(app.art_retry.len(), RETRY_KEPT, "under the bound, nothing goes");

    app.fetch_art_file("new.jpeg");
    app.apply_event(unanswered("new.jpeg"));
    assert_eq!(app.art_retry.len(), 31, "past it, the rungs two minutes old go");
    assert!((0..30).all(|i| app.art_retry[&format!("near{i}.jpeg")].failures == 2), "the rest keep their place");
    assert!(app.fetch_art_file("gone0.jpeg").is_some(), "and a name let go is asked as it was, its wait long over");
}

#[test]
fn the_next_tracks_shape_whose_ask_failed_is_not_asked_after_every_event() {
    // Performance audit #89: the prefetch runs after every event, so a
    // failing next-track shape was asked for ten times a second.
    let mut app = connected_app();
    app.replace_queue(vec![track("a"), track("b")]);
    assert!(waveforms_asked(&app.handle_action(Action::PlayPause)).contains(&"b".to_string()));

    let effects = app.apply_event(shape_of("b", None, false));
    assert!(waveforms_asked(&effects).is_empty(), "{effects:?}");
    let effects = app.apply_event(Event::PlaylistNames { seq: 0, names: None });
    assert!(waveforms_asked(&effects).is_empty(), "{effects:?}");

    age_rung(&mut app.waveform_retry, &here("b"), 5);
    let effects = app.apply_event(Event::PlaylistNames { seq: 0, names: None });
    assert_eq!(waveforms_asked(&effects), vec!["b".to_string()]);
}

#[test]
fn a_long_auto_dj_session_keeps_the_art_cache_at_its_cap() {
    // Performance audit #91: every queue row was pinned, played rows too,
    // and Auto DJ only appends — so once 256 albums had played, every new
    // one grew the cache for good. Only what can be on screen is spared.
    let mut app = connected_app();
    let art = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    for n in 0..400 {
        app.push_queue(track_with_cover(&format!("lib/{n}.mp3"), &format!("{n}.jpeg")));
        app.play_index(n);
        app.apply_event(Event::AlbumArt { file: format!("{n}.jpeg"), art: Some(art.clone()), settled: true, small: false });
    }
    assert_eq!(app.art.len(), ART_CACHE_CAP, "one out, one in, however long the queue");
    assert!(now_art(&app).is_some(), "and the playing cover is never the one that goes");
}

#[test]
fn a_long_session_keeps_the_shape_cache_at_its_cap() {
    // The shapes had the same rule — every queued filepath pinned — and so
    // the same growth, a shape a track (performance audit #91).
    let mut app = connected_app();
    for n in 0..400 {
        app.push_queue(track(&format!("lib/{n}.mp3")));
    }
    for n in 0..399 {
        app.play_index(n);
        for filepath in [format!("lib/{n}.mp3"), format!("lib/{}.mp3", n + 1)] {
            app.apply_event(shape_of(&filepath, Some(vec![1]), true));
        }
    }
    assert!(app.waveforms.len() <= ART_CACHE_CAP, "{}", app.waveforms.len());
    for held in ["lib/398.mp3", "lib/399.mp3"] {
        assert!(app.waveforms.get(&here(held)).is_some_and(|bars| bars.is_some()), "{held}: playing and next stay");
    }
}

// ── The GUI's Discover room (docs/ux-contracts/discovery-page.md) ──────────

use crate::api::types::{TasteRequest, TasteResponse};
use crate::tui::worker::{TasteFailure, TastePart};

/// A session on a server with the whole page: the taste route and federated
/// peers (discovery-page clause 1) — and p2p leads advertised, which the
/// play-now room never asks for.
fn taste_app() -> App {
    let mut app = stats_app();
    app.capabilities.discovery_taste = 1;
    app.capabilities.discovery_p2p = true;
    app.capabilities.federation_discovery = true;
    app
}

/// The taste asks a set of effects carries, by part.
fn taste_asks(effects: &[Effect]) -> Vec<(u64, u64, TastePart, TasteRequest)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::Taste { seq, generation, part, body }) => Some((*seq, *generation, *part, (**body).clone())),
            _ => None,
        })
        .collect()
}

fn taste_ask(effects: &[Effect], part: TastePart) -> (u64, u64, TasteRequest) {
    taste_asks(effects)
        .into_iter()
        .find(|(_, _, p, _)| *p == part)
        .map(|(seq, generation, _, body)| (seq, generation, body))
        .unwrap_or_else(|| panic!("no {part:?} ask in {effects:?}"))
}

/// A Main answer as the server words it (plan §3.1): two history seeds,
/// an album and two songs, one lead.
fn taste_main() -> TasteResponse {
    serde_json::from_value(serde_json::json!({
        "window": 30, "widenedFrom": null, "seedSource": "history", "fallback": false,
        "seeds": [
            { "hash": "h1", "filepath": "music/seed1.mp3", "metadata": { "title": "Seed one", "artist": "A" },
              "outcome": "completed", "lastPlayed": "2026-10-04T21:10:00.000Z", "plays": 3, "pinned": false, "analyzed": true },
            { "hash": "h2", "filepath": "music/seed2.mp3", "metadata": { "title": "Seed two" },
              "outcome": "stopped", "plays": 1 }
        ],
        "excluded": [{ "hash": "old", "filepath": "music/old.mp3", "metadata": {} }],
        "dropped": 0, "notAnalyzed": false,
        "model": { "id": "effnet-discogs", "version": "1" },
        "library": {
            "filter": "fresh",
            "tracks": [
                { "filepath": "music/a.mp3", "similarity": 0.83, "seedHash": "h1",
                  "metadata": { "title": "Song A", "artist": "X", "duration": 200 }, "playCount": 0, "lastPlayed": null },
                { "filepath": "music/b.mp3", "similarity": 0.8, "seedHash": "h2",
                  "metadata": { "title": "Song B" }, "playCount": 4, "lastPlayed": "2026-01-01T00:00:00.000Z" }
            ],
            "albums": [{ "name": "Album", "year": 2001, "album_art_file": "c.jpg", "album_artist": "X",
                         "artists": ["X"], "track_count": 12, "similarity": 0.84, "scopedTracks": 11,
                         "playedTracks": 0, "lastPlayed": null, "tracks": ["music/c1.mp3"] }],
            "capped": false
        },
        "network": { "results": [{ "artist": "Lead", "title": "Far", "recordingMbid": "MB-1", "similarity": 0.7,
                                    "peer": { "endpointId": "e1", "name": "Sam's" }, "source": "p2p", "seedHash": "h1" }],
                     "searched": { "peers": 3, "tracks": 7421 } },
        "peers": null
    }))
    .unwrap()
}

fn taste_peers() -> TasteResponse {
    serde_json::from_value(serde_json::json!({
        "window": 30, "seedSource": "history", "fallback": false, "seeds": [],
        "library": null, "network": null,
        "peers": {
            "peers": [
                { "id": 3, "name": "Attic", "reachable": true, "mismatched": false, "lastSeen": "2026-10-05T10:00:00.000Z",
                  "results": [
                      { "artist": "Them", "title": "Peer song", "album": "Theirs", "duration": 180, "similarity": 0.9,
                        "filepath": "music/peer.mp3", "peer": { "id": 3, "name": "Attic" }, "source": "federation", "seedHash": null },
                      { "artist": "Them", "title": "Second", "duration": 120, "similarity": 0.8,
                        "filepath": "music/peer2.mp3", "peer": { "id": 3, "name": "Attic" }, "source": "federation" }
                  ] },
                { "id": 5, "name": "Gone", "reachable": false, "mismatched": false, "lastSeen": null, "results": [] },
                { "id": 6, "name": "Odd", "reachable": true, "mismatched": true, "results": [
                      { "artist": "Zed", "title": "Other model", "filepath": "music/z.mp3", "similarity": 0.5,
                        "peer": { "id": 6, "name": "Odd" }, "source": "federation" }
                  ] }
            ],
            "searched": { "peers": 3, "unreachable": 1, "mismatched": 1 }
        }
    }))
    .unwrap()
}

/// Land a Main answer for the Main ask `effects` carry; what the App
/// does next — the peers ask that follows it (clause 30).
fn land_main(app: &mut App, effects: &[Effect], answer: TasteResponse) -> Vec<Effect> {
    let (seq, generation, _) = taste_ask(effects, TastePart::Main);
    app.apply_event(Event::Taste { seq, generation, part: TastePart::Main, answer: Ok(Box::new(answer)) })
}

/// Open the room and land both parts: Main, then the peers ask its answer
/// sends.
fn answered_taste() -> App {
    let mut app = taste_app();
    let effects = app.taste_open();
    let next = land_main(&mut app, &effects, taste_main());
    let (peers, generation, _) = taste_ask(&next, TastePart::Peers);
    app.apply_event(Event::Taste { seq: peers, generation, part: TastePart::Peers, answer: Ok(Box::new(taste_peers())) });
    app
}

#[test]
fn the_discover_room_asks_main_then_the_peers_pinned_to_its_batch() {
    let mut app = taste_app();
    let effects = app.taste_open();
    let asks = taste_asks(&effects);
    assert_eq!(asks.len(), 1, "Main alone goes first — each call draws its own batch: {asks:?}");
    let (main_seq, generation, main) = taste_ask(&effects, TastePart::Main);
    assert_eq!(generation, app.session_gen());
    assert_eq!(main.sources, vec!["library"], "never the p2p network, even advertised");
    // The window always (the default 30 when none was chosen — the server
    // keeps nothing, clause 15); no limits (clause 30); nothing else.
    assert_eq!(main.window, Some(30));
    assert_eq!(main.new_artists_only, Some(false));
    let wire = serde_json::to_value(&main).unwrap();
    assert_eq!(wire, serde_json::json!({ "window": 30, "sources": ["library"], "newArtistsOnly": false }));
    assert!(
        effects.iter().all(|e| matches!(e, Effect::Api(ApiCmd::Taste { .. }))),
        "the taste asks and nothing else — no prefs: {effects:?}"
    );
    // The peers half waits on Main, and says so (clause 32).
    assert!(app.taste.library.first_wait() && app.taste.peers.first_wait() && app.taste.asking());

    // Main lands: the peers ask follows, pinned to its whole batch with a
    // seed limit of its size, so the server adds no seed of its own.
    let next = land_main(&mut app, &effects, taste_main());
    let asks = taste_asks(&next);
    assert_eq!(asks.len(), 1, "{asks:?}");
    let (peers_seq, _, peers) = taste_ask(&next, TastePart::Peers);
    assert_ne!(main_seq, peers_seq, "each part takes its own seq");
    assert_eq!(peers.sources, vec!["peers"]);
    assert_eq!(peers.pin, vec!["music/seed1.mp3".to_string(), "music/seed2.mp3".to_string()]);
    assert_eq!(peers.limit, Some(crate::api::types::TasteLimit { seeds: Some(2) }));
    assert_eq!((peers.window, peers.exclude.clone()), (Some(30), Vec::new()));
    assert!(!app.taste.library.pending && app.taste.peers.pending);
    app.apply_event(Event::Taste {
        seq: peers_seq,
        generation,
        part: TastePart::Peers,
        answer: Ok(Box::new(taste_peers())),
    });
    assert!(!app.taste.asking() && app.taste.peers.data.is_some());
    let seeds: Vec<&str> = app.taste.head.as_ref().unwrap().seeds.iter().map(|s| s.hash.as_str()).collect();
    assert_eq!(seeds, ["h1", "h2"], "the seeds modal keeps Main's batch — the one the peers were built from");

    // The batch is the answer's seeds alone — a resolved pin is among them
    // (first, as the server leads with it), an unresolved one is not sent,
    // so it cannot push a seed out at the cap and let the server add its
    // own; the server's PIN_CAP (12) caps it.
    let mut app = taste_app();
    app.taste_open();
    app.taste_add_pin(track("music/gone.mp3")).unwrap();
    app.taste_add_pin(track("music/mine.mp3")).unwrap();
    let effects = app.taste_ask_again();
    let mut big = taste_main();
    let template = big.seeds[0].clone();
    big.seeds = (0..14)
        .map(|i| {
            let mut seed = template.clone();
            seed.hash = format!("s{i}");
            seed.filepath = if i == 0 { "music/mine.mp3".into() } else { format!("music/s{i}.mp3") };
            seed.pinned = i == 0;
            seed
        })
        .collect();
    let next = land_main(&mut app, &effects, big);
    let (_, _, peers) = taste_ask(&next, TastePart::Peers);
    assert_eq!(peers.pin.len(), crate::tui::app::taste::TASTE_PIN_CAP);
    assert_eq!(peers.pin[0], "music/mine.mp3", "the pin once, where the answer put it");
    assert!(!peers.pin.contains(&"music/gone.mp3".to_string()), "an unresolved pin is no seed: {:?}", peers.pin);
    assert_eq!(peers.pin[11], "music/s11.mp3", "the twelfth seed is not pushed out");
    assert_eq!(peers.limit.and_then(|l| l.seeds), Some(12));

    // A remembered window rides every ask.
    let mut app = taste_app();
    app.taste.window = Some(90);
    let effects = app.taste_open();
    assert_eq!(taste_ask(&effects, TastePart::Main).2.window, Some(90));
    let next = land_main(&mut app, &effects, taste_main());
    assert_eq!(taste_ask(&next, TastePart::Peers).2.window, Some(90));

    // The connected servers ride federationDiscovery (clause 30).
    let mut app = taste_app();
    app.capabilities.federation_discovery = false;
    let effects = app.taste_open();
    let asks = taste_asks(&effects);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].3.sources, vec!["library"]);
    assert!(!app.taste.peers.asked);

    // No gate, no ask; nor in a peer session (clause 1).
    let mut app = taste_app();
    app.capabilities.discovery_taste = 0;
    assert!(app.taste_open().is_empty());
    let mut app = taste_app();
    app.session.peer = Some(("http://host:3000".into(), 3));
    assert!(app.taste_open().is_empty());
}

/// The Discover room's album strips (the 2026-10-11 strip log): the
/// library's albums best match first, and the connected servers' playable
/// rows grouped by server + album + artist the webapp's `peerAlbums` way.
#[test]
fn the_album_strips_rank_and_group_as_the_webapp_does() {
    let mut app = taste_app();
    let peers: TasteResponse = serde_json::from_value(serde_json::json!({
        "peers": { "peers": [
            { "id": 3, "name": "Attic", "reachable": true, "results": [
                { "artist": "Them", "title": "One", "album": "Theirs", "similarity": 0.7, "filepath": "a/1.mp3" },
                { "artist": "them ", "title": "Two", "album": " THEIRS", "similarity": 0.9, "filepath": "a/2.mp3", "art": "t.jpg" },
                { "artist": "Other", "title": "Three", "album": "Theirs", "similarity": 0.8, "filepath": "a/3.mp3", "albumArt": "o.jpg" },
                { "artist": "Them", "title": "Loose", "similarity": 0.95, "filepath": "a/4.mp3" },
                { "artist": "Them", "title": "No file", "album": "Ghost", "similarity": 0.99 }
            ] },
            { "id": 5, "name": "Den", "reachable": true, "results": [
                { "artist": "Them", "title": "Elsewhere", "album": "Theirs", "similarity": 0.85, "filepath": "d/1.mp3" }
            ] },
            { "id": 6, "name": "Odd", "reachable": true, "mismatched": true, "results": [
                { "artist": "Zed", "title": "Z", "album": "Zeds", "similarity": 0.99, "filepath": "z.mp3" }
            ] },
            { "id": 9, "name": "Gone", "reachable": false, "results": [] }
        ], "searched": { "peers": 4 } }
    }))
    .unwrap();
    app.taste.peers.data = peers.peers;
    let albums = app.taste.peer_albums();
    let seen: Vec<_> = albums
        .iter()
        .map(|a| (a.peer, a.server.as_str(), a.album.as_str(), a.artist.as_deref(), a.art.as_deref(), a.rows.clone()))
        .collect();
    // By its best row; one server's case and blanks folded together, the
    // best row's spelling kept; another server's same album apart; a row
    // with no album, no file, or from a server that did not answer on this
    // model joins nothing.
    assert_eq!(
        seen,
        vec![
            (3, "Attic", "THEIRS", Some("them"), Some("t.jpg"), vec![(0, 1), (0, 0)]),
            (5, "Den", "Theirs", Some("Them"), None, vec![(1, 0)]),
            (3, "Attic", "Theirs", Some("Other"), Some("o.jpg"), vec![(0, 2)]),
        ]
    );
    // Twelve at most, as the webapp caps its strip.
    let many: Vec<serde_json::Value> = (0..15)
        .map(|i| serde_json::json!({ "artist": "A", "title": "T", "album": format!("Album {i}"), "similarity": 0.5, "filepath": format!("m/{i}.mp3") }))
        .collect();
    let peers: TasteResponse = serde_json::from_value(serde_json::json!({
        "peers": { "peers": [ { "id": 3, "name": "Attic", "reachable": true, "results": many } ], "searched": { "peers": 1 } }
    }))
    .unwrap();
    app.taste.peers.data = peers.peers;
    let albums = app.taste.peer_albums();
    assert_eq!(albums.len(), 12);
    assert_eq!(albums[0].album, "Album 0", "ties keep the server's order");
    // The library's strip: best match first, ties in the server's order,
    // capped the same.
    let mut main = taste_main();
    let library = main.library.as_mut().unwrap();
    library.albums = (0..14)
        .map(|i| crate::api::types::TasteAlbum {
            name: Some(format!("L{i}")),
            similarity: if i == 5 { 0.99 } else { 0.5 },
            ..Default::default()
        })
        .collect();
    app.taste.library.data = main.library;
    let strip = app.taste.library_strip();
    assert_eq!(strip.len(), 12);
    assert_eq!(strip[..3], [5, 0, 1]);
}

/// A connected server's album on the strip plays or queues through its
/// server; unreachable, it queues the rows that matched at once.
#[test]
fn a_connected_servers_album_is_asked_of_its_server_with_its_origin() {
    let mut app = answered_taste();
    let effects = app.taste_peer_album(0, false);
    let ask = effects.iter().find_map(|e| match e {
        Effect::Api(ApiCmd::TasteAlbum { name, artist, peer, reach, play, .. }) => {
            Some((name.clone(), artist.clone(), *peer, reach.as_ref().map(|r| (r.base.clone(), r.peer)), *play))
        }
        _ => None,
    });
    assert_eq!(
        ask,
        Some(("Theirs".into(), Some("Them".into()), Some(3), Some((app.session.server.clone(), Some(3))), false)),
        "{effects:?}"
    );
    // The reach is the command's: the worker builds a client for the peer.
    assert!(effects.iter().all(|e| match e {
        Effect::Api(cmd) => cmd.reach().is_some_and(|r| r.peer == Some(3)),
        _ => false,
    }));
    // Landed with nothing listed: the matched rows, the peer's origin.
    let generation = app.session_gen();
    app.apply_event(Event::TasteAlbum {
        generation,
        tracks: None,
        name: "Theirs".into(),
        artist: Some("Them".into()),
        album_artist: None,
        peer: Some(3),
        play: false,
    });
    let queued: Vec<_> = app.queue.items.iter().map(|q| (q.filepath.as_str(), q.origin.peer)).collect();
    assert_eq!(queued, vec![("music/peer.mp3", Some(3))]);
    // An index past the strip asks nothing.
    assert!(app.taste_peer_album(5, true).is_empty());
}

#[test]
fn a_taste_answer_lands_its_parts_and_every_visit_asks_again() {
    let mut app = answered_taste();
    let t = &app.taste;
    assert_eq!(t.library.data.as_ref().unwrap().tracks.len(), 2);
    assert_eq!(t.library.data.as_ref().unwrap().albums[0].scoped_tracks, 11);
    assert_eq!(app.taste.peer_lines(), vec![(0, 0), (0, 1)], "no rows from an unreachable or mismatched server");
    assert_eq!(t.head.as_ref().unwrap().seeds.len(), 2);
    assert!(t.head.as_ref().unwrap().library.is_none(), "the lists live in the slots");
    assert!(!t.asking() && t.library.failed.is_none());
    assert_eq!(t.shown_window(), Some(30));
    // By name alone: the credit is an album artist, `album-songs`' `artist` a
    // track-artist filter.
    assert_eq!(app.taste_album_node(0), Some(LibraryNode::album("Album", None)));

    // Clause 3: no answer is reused — a visit right after one asks again,
    // and the old rows stand until the new land (clause 32).
    let effects = app.taste_open();
    assert_eq!(taste_asks(&effects).len(), 1, "Main; the peers follow its answer");
    assert!(app.taste.library.data.is_some(), "a re-ask keeps the rows standing (clause 32)");
    assert!(app.taste.head.is_some(), "and the seeds modal its seeds");
    assert!(app.taste.library.pending && !app.taste.library.first_wait());
    // G while the room is up asks at once.
    let mut app = answered_taste();
    assert_eq!(taste_asks(&app.taste_ask_again()).len(), 1);
    assert!(app.taste.peers.pending && app.taste.peers.data.is_some(), "the peers' rows stand while they wait");
}

/// Pins and drops are the visit's (clause 13, 14): `G` keeps them, a fresh
/// visit lets them go — and the window stays, the room's own memory.
#[test]
fn a_fresh_visit_lets_the_pins_and_drops_go_and_g_keeps_them() {
    let mut app = answered_taste();
    app.taste_add_pin(track("music/p.mp3")).unwrap();
    app.taste_seeds_closed(&["h1".into()], &[], true);
    app.taste.window = Some(7);
    let again = app.taste_ask_again();
    let (_, _, body) = taste_ask(&again, TastePart::Main);
    assert_eq!((body.pin.clone(), body.exclude.clone(), body.window), (vec!["music/p.mp3".to_string()], vec!["h1".to_string()], Some(7)));
    let mut answer = taste_main();
    answer.seeds[0].filepath = "music/p.mp3".into();
    answer.seeds[0].pinned = true;
    let (_, _, peers) = taste_ask(&land_main(&mut app, &again, answer), TastePart::Peers);
    assert_eq!(peers.pin, vec!["music/p.mp3".to_string(), "music/seed2.mp3".to_string()], "the pin and the batch");
    assert_eq!((peers.exclude, peers.window), (body.exclude, Some(7)), "both parts carry the drops and the window");

    let fresh = app.taste_open();
    let (_, _, body) = taste_ask(&fresh, TastePart::Main);
    assert!(body.pin.is_empty() && body.exclude.is_empty(), "{body:?}");
    assert_eq!(body.window, Some(7), "the window is not the visit's");
    assert!(app.taste.pins.is_empty() && app.taste.dropped.is_empty());
}

#[test]
fn a_stale_taste_reply_or_one_from_another_generation_fills_nothing() {
    let mut app = taste_app();
    let first = app.taste_open();
    let (old, generation, _) = taste_ask(&first, TastePart::Main);
    let second = app.taste_ask_again();
    let (new, _, _) = taste_ask(&second, TastePart::Main);
    app.apply_event(Event::Taste { seq: old, generation, part: TastePart::Main, answer: Ok(Box::new(taste_main())) });
    assert!(app.taste.library.data.is_none() && app.taste.head.is_none(), "last ask wins (clause 31)");
    assert!(app.taste.library.pending, "still waiting for the newer ask");

    // The right seq from a session the App has since left.
    app.apply_event(Event::Taste {
        seq: new,
        generation: generation.wrapping_add(1),
        part: TastePart::Main,
        answer: Ok(Box::new(taste_main())),
    });
    assert!(app.taste.library.data.is_none(), "another generation fills nothing");
    app.apply_event(Event::Taste { seq: new, generation, part: TastePart::Main, answer: Ok(Box::new(taste_main())) });
    assert!(app.taste.library.data.is_some());

    // A server switch drops the answer and the pins, keeps the tab and the
    // window.
    app.taste.tab = crate::tui::app::TasteTab::Servers;
    app.taste.window = Some(90);
    app.taste.pins.push(crate::tui::app::taste::TastePin { track: track("music/p.mp3") });
    app.shed_server_state();
    assert!(app.taste.library.data.is_none() && app.taste.pins.is_empty() && app.taste.head.is_none());
    assert_eq!((app.taste.tab, app.taste.window), (crate::tui::app::TasteTab::Servers, Some(90)));
}

#[test]
fn a_library_row_queues_with_the_sessions_origin() {
    let mut app = answered_taste();
    let origin = app.origin();
    app.activate_taste_row(TasteRow::Song(1), TasteVerb::Queue);
    let queued = app.queue.items.last().unwrap();
    assert_eq!(queued.filepath, "music/b.mp3");
    assert_eq!(queued.origin, origin);
    assert_eq!(queued.origin.peer, None);

    // Play from here: the tab's songs replace the queue, the row plays.
    let effects = app.activate_taste_row(TasteRow::Song(1), TasteVerb::PlayFrom);
    let paths: Vec<&str> = app.queue.items.iter().map(|q| q.filepath.as_str()).collect();
    assert_eq!(paths, ["music/a.mp3", "music/b.mp3"], "albums are containers, not songs");
    assert_eq!(app.queue.current, Some(1));
    assert_eq!(played_url(&effects), "http://host:3000/media/music/b.mp3?token=tok");
}

#[test]
fn a_peers_row_queues_with_the_peer_origin_streams_through_the_proxy_and_reports_its_peer() {
    let mut app = answered_taste();
    let effects = app.activate_taste_row(TasteRow::Peer { group: 0, row: 0 }, TasteVerb::PlayFrom);
    assert_eq!(
        app.queue.items.iter().map(|q| q.origin.clone()).collect::<Vec<_>>(),
        vec![Origin { server: "http://host:3000".into(), peer: Some(3) }; 2],
        "the tab's playable rows, each the parent's with its peer (clause 62)"
    );
    let url = played_url(&effects);
    assert_eq!(url, "http://host:3000/api/v1/federation/peers/3/stream/music/peer.mp3?token=tok");

    // Its play goes to the parent with the peer's id and the row's
    // snapshot (play-reporting clause 7).
    for p in 0..=5 {
        app.apply_event(status_at(&url, f64::from(p), false));
    }
    app.skip(true);
    let (body, reach, _) = reported(&app.tick()).expect("posted to the parent");
    assert_eq!(reach.base, "http://host:3000");
    assert_eq!(reach.peer, None, "never through the peer proxy");
    let play = &body["plays"][0];
    assert_eq!(play["peerId"], 3);
    assert_eq!(play["filePath"], "music/peer.mp3");
    assert_eq!(play["track"]["title"], "Peer song");
    assert_eq!(play["track"]["artist"], "Them");

    // Add next keeps the peer origin too.
    app.activate_taste_row(TasteRow::Peer { group: 0, row: 1 }, TasteVerb::Next);
    let next = &app.queue.items[app.queue.current.unwrap() + 1];
    assert_eq!((next.filepath.as_str(), next.origin.peer), ("music/peer2.mp3", Some(3)));
    // A row that is not there does nothing, nor one the room does not show:
    // a server on another sonic model.
    assert!(app.activate_taste_row(TasteRow::Peer { group: 1, row: 0 }, TasteVerb::Now).is_empty());
    assert!(app.activate_taste_row(TasteRow::Peer { group: 2, row: 0 }, TasteVerb::Now).is_empty());
}

#[test]
fn the_whole_list_verbs_act_on_the_tab_in_front() {
    let mut app = answered_taste();
    app.taste.tab = crate::tui::app::TasteTab::Servers;
    app.taste_queue_all();
    assert_eq!(app.queue.items.len(), 2);
    assert!(app.queue.items.iter().all(|q| q.origin.peer == Some(3)));

    app.taste.tab = crate::tui::app::TasteTab::Library;
    let effects = app.taste_play_all(true);
    assert_eq!(app.queue.items.len(), 2, "replaced, not appended");
    assert!(app.queue.items.iter().all(|q| q.origin.peer.is_none()));
    assert!(matches!(effects.iter().find(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), Some(_)));
}

#[test]
fn a_forbidden_answer_reprobes_once_and_latches_off_or_scan_pending() {
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    let effects = app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Err(TasteFailure::Forbidden) });
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::DiscoveryProbe))), "{effects:?}");
    assert!(taste_asks(&effects).is_empty(), "a refused Main asks no peers");
    assert!(!app.taste.peers.pending, "the half that waited on it waits no more");
    assert_eq!(app.taste.latch, TasteLatch::Probing);

    // Re-entered while the probe is out: a fresh visit that waits for the
    // verdict instead of asking over it.
    assert!(app.taste_open().is_empty());
    assert_eq!(app.taste.latch, TasteLatch::Probing);

    // The gate gone: switched off, nothing asked again on re-entry.
    app.apply_event(Event::DiscoveryProbe { available: true, taste: false });
    assert_eq!(app.taste.latch, TasteLatch::Off);
    assert!(!app.taste.asking());
    assert!(app.taste_open().is_empty());
    // The next ping is the word on the gate: a flag that came back asks.
    app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: Some("tok".into()),
        ping: Box::new(crate::api::types::Ping {
            discovery: true,
            discovery_taste: 1,
            federation_discovery: true,
            ..Default::default()
        }),
    });
    assert_eq!(app.taste.latch, TasteLatch::Clear);
    assert!(app.capabilities.taste());
    assert!(!taste_asks(&app.taste_open()).is_empty());

    // The gate still on: the scan has not run; Check again asks.
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Err(TasteFailure::Forbidden) });
    app.apply_event(Event::DiscoveryProbe { available: true, taste: true });
    assert_eq!(app.taste.latch, TasteLatch::ScanPending);
    assert!(app.taste.scan_pending());
    assert!(!taste_asks(&app.taste_ask_again()).is_empty());
    assert_eq!(app.taste.latch, TasteLatch::Clear);

    // A failed probe leaves no "asking…" standing.
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Err(TasteFailure::Forbidden) });
    app.apply_event(Event::Error("cannot seek".into()));
    assert_eq!(app.taste.latch, TasteLatch::Probing, "another thing's failure is not its");
    app.apply_event(came_to_nothing(ApiCmd::DiscoveryProbe));
    assert_eq!(app.taste.latch, TasteLatch::Clear);

    // The sonic room's probe is its own: an unasked one moves nothing here.
    let mut app = answered_taste();
    app.apply_event(Event::DiscoveryProbe { available: true, taste: false });
    assert_eq!(app.taste.latch, TasteLatch::Clear);
}

#[test]
fn a_failed_part_says_so_and_the_other_stands() {
    let mut app = answered_taste();
    let effects = app.taste_ask_again();
    let next = land_main(&mut app, &effects, taste_main());
    let (peers, generation, _) = taste_ask(&next, TastePart::Peers);
    app.apply_event(Event::Taste {
        seq: peers,
        generation,
        part: TastePart::Peers,
        answer: Err(TasteFailure::Failed("server error 500: boom".into())),
    });
    assert_eq!(app.taste.peers.failed.as_deref(), Some("server error 500: boom"));
    assert!(app.taste.peers.data.is_some(), "the failed half's old rows stand (clause 83)");
    assert!(app.taste.library.failed.is_none() && !app.taste.library.pending, "the library stands");
    assert!(app.message.is_none() || app.message.as_ref().is_some_and(|m| m.kind != MessageKind::Error));

    // A failed Main fails the half that waited on it too, and asks no
    // peers: Try again asks both (clause 83).
    let effects = app.taste_ask_again();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    let next = app.apply_event(Event::Taste {
        seq: main,
        generation,
        part: TastePart::Main,
        answer: Err(TasteFailure::Failed("server error 500: boom".into())),
    });
    assert!(taste_asks(&next).is_empty(), "{next:?}");
    assert!(!app.taste.asking());
    assert_eq!(app.taste.library.failed.as_deref(), Some("server error 500: boom"));
    assert_eq!(app.taste.peers.failed.as_deref(), Some("server error 500: boom"));
    assert!(app.taste.library.data.is_some() && app.taste.peers.data.is_some(), "the old rows stand");
}

/// Each call draws its own batch, so the peers ask follows the Main answer
/// it is built from (clause 30): never a stale Main's, never a random
/// seed's, never with federation discovery gone.
#[test]
fn the_taste_peers_ask_follows_only_the_latest_main_and_never_a_random_one() {
    // A stale Main asks no peers; the latest one does, pinned to its batch.
    let mut app = taste_app();
    let first = app.taste_open();
    let second = app.taste_ask_again();
    let mut old = taste_main();
    old.seeds.truncate(1);
    assert!(taste_asks(&land_main(&mut app, &first, old)).is_empty(), "a stale Main triggers nothing");
    assert!(app.taste.peers.pending, "the peers still wait on the newer Main");
    let next = land_main(&mut app, &second, taste_main());
    assert_eq!(taste_ask(&next, TastePart::Peers).2.pin.len(), 2);
    // A Main landing twice (a retried delivery) asks the peers once.
    assert!(taste_asks(&land_main(&mut app, &second, taste_main())).is_empty());

    // A random Main asks no peers: the DIM line instead (clause 22).
    let mut app = answered_taste();
    let effects = app.taste_ask_again();
    let mut random = taste_main();
    random.seed_source = crate::api::types::SeedSource::Random;
    random.fallback = true;
    random.seeds.truncate(1);
    let next = land_main(&mut app, &effects, random);
    assert!(taste_asks(&next).is_empty(), "{next:?}");
    let peers = &app.taste.peers;
    assert!(!peers.pending && peers.not_asked_random && !peers.absent && peers.data.is_none());

    // Federation discovery gone by the time Main lands: no peers ask.
    let mut app = taste_app();
    let effects = app.taste_open();
    app.capabilities.federation_discovery = false;
    assert!(taste_asks(&land_main(&mut app, &effects, taste_main())).is_empty());
    assert!(!app.taste.peers.pending && !app.taste.asking());

    // An answer with no seed at all asks none either.
    let mut app = taste_app();
    let effects = app.taste_open();
    let mut bare = taste_main();
    bare.seeds.clear();
    bare.not_analyzed = true;
    assert!(taste_asks(&land_main(&mut app, &effects, bare)).is_empty());
    assert!(!app.taste.peers.pending);
}

#[test]
fn a_window_change_asks_both_parts_with_it_and_nothing_to_remember() {
    let mut app = answered_taste();
    let effects = app.set_taste_window(7);
    let (_, _, main) = taste_ask(&effects, TastePart::Main);
    let (_, _, peers) = taste_ask(&land_main(&mut app, &effects, taste_main()), TastePart::Peers);
    assert_eq!((main.window, peers.window), (Some(7), Some(7)));
    assert_eq!(app.taste.window, Some(7));
    for body in [&main, &peers] {
        let wire = serde_json::to_value(body).unwrap();
        for gone in ["remember", "filter", "staleDays"] {
            assert!(wire.get(gone).is_none(), "{gone} is a 400 now: {wire}");
        }
    }
}

/// The seeds modal's drops are the visit's (clause 13): sent as `exclude`
/// on every ask until "use again" or a fresh visit — never stored.
#[test]
fn closing_the_seeds_modal_sends_the_visits_drops_and_use_again_takes_one_back() {
    let mut app = answered_taste();
    assert!(app.taste_seeds_closed(&[], &[], false).is_empty(), "nothing changed, nothing asked");

    let effects = app.taste_seeds_closed(&["h2".into()], &[], false);
    let (_, _, main) = taste_ask(&effects, TastePart::Main);
    assert!(effects.iter().all(|e| matches!(e, Effect::Api(ApiCmd::Taste { .. }))), "no prefs: {effects:?}");
    let effects = land_main(&mut app, &effects, taste_main());
    let (_, _, peers) = taste_ask(&effects, TastePart::Peers);
    assert_eq!(main.exclude, vec!["h2".to_string()]);
    assert_eq!(peers.exclude, vec!["h2".to_string()], "both parts carry the drops");
    assert!(effects.iter().all(|e| matches!(e, Effect::Api(ApiCmd::Taste { .. }))), "no prefs: {effects:?}");
    // Closing again with the same drop asks nothing new.
    assert!(app.taste_seeds_closed(&["h2".into()], &[], false).is_empty());
    // A later ask in the visit still carries it.
    assert_eq!(taste_ask(&app.taste_ask_again(), TastePart::Main).2.exclude, vec!["h2".to_string()]);

    // The answer's `excluded` rows are the DROPPED section — this visit's
    // drops only.
    let mut answer = taste_main();
    answer.excluded = serde_json::from_value(serde_json::json!([
        { "hash": "h2", "filepath": "music/seed2.mp3", "metadata": {} },
        { "hash": "stranger", "filepath": "music/x.mp3", "metadata": {} }
    ]))
    .unwrap();
    app.taste.head = Some(answer);
    let shown: Vec<&str> = app.taste.dropped_seeds().iter().map(|e| e.hash.as_str()).collect();
    assert_eq!(shown, ["h2"]);

    // Use again: out of the list, and asked at once.
    let effects = app.taste_seeds_closed(&[], &["h2".into()], false);
    assert!(taste_ask(&effects, TastePart::Main).2.exclude.is_empty());
    assert!(app.taste.dropped.is_empty());
    // A restore of something never dropped changes nothing.
    assert!(app.taste_seeds_closed(&[], &["old".into()], false).is_empty());

    // A pin changed in the modal asks with it.
    assert!(app.taste_add_pin(track("music/pin.mp3")).is_ok());
    let effects = app.taste_seeds_closed(&[], &[], true);
    assert_eq!(taste_ask(&effects, TastePart::Main).2.pin, vec!["music/pin.mp3".to_string()]);
}

/// The server refuses an `exclude` past 200: a long visit sends the newest.
#[test]
fn the_exclusions_keep_to_the_servers_cap_newest_kept() {
    let mut app = answered_taste();
    let cap = crate::tui::app::taste::TASTE_EXCLUDE_CAP;
    let drops: Vec<String> = (0..cap + 3).map(|i| format!("x{i}")).collect();
    let effects = app.taste_seeds_closed(&drops, &[], false);
    let exclude = taste_ask(&effects, TastePart::Main).2.exclude;
    assert_eq!(exclude.len(), cap);
    assert_eq!(exclude.first().map(String::as_str), Some("x3"), "the oldest trimmed");
    assert_eq!(exclude.last().map(String::as_str), Some(format!("x{}", cap + 2).as_str()));
}

#[test]
fn taste_pins_are_explicit_capped_at_eight_and_another_pick_passes_the_shown_picks_over() {
    let mut app = answered_taste();
    assert_eq!(app.taste_add_pin(track("music/seed1.mp3")), Err(TastePinRefusal::AlreadyThere), "a seed already");
    for i in 0..TASTE_MAX_PINS {
        assert!(app.taste_add_pin(track(&format!("music/p{i}.mp3"))).is_ok());
    }
    assert_eq!(app.taste_add_pin(track("music/nine.mp3")), Err(TastePinRefusal::Full));
    assert!(app.taste_unpin("music/p0.mp3"));

    // Another pick (clause 21): the plain ask again with every random pick
    // shown this visit passed over (the server draws afresh per call; the
    // exclusions keep it off the ones already shown) — never a pin, never
    // drawn as a dropped seed.
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    let mut random = taste_main();
    random.seed_source = crate::api::types::SeedSource::Random;
    random.fallback = true;
    random.seeds.truncate(1);
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Ok(Box::new(random.clone())) });
    let effects = app.taste_another_pick();
    let (seq, _, body) = taste_ask(&effects, TastePart::Main);
    assert_eq!((body.exclude, body.pin.len()), (vec!["h1".to_string()], 0));
    assert!(effects.iter().all(|e| matches!(e, Effect::Api(ApiCmd::Taste { .. }))), "{effects:?}");
    let mut next = random.clone();
    next.seeds[0].hash = "h9".into();
    next.excluded = serde_json::from_value(serde_json::json!([{ "hash": "h1", "filepath": "music/seed1.mp3" }])).unwrap();
    app.apply_event(Event::Taste { seq, generation, part: TastePart::Main, answer: Ok(Box::new(next)) });
    assert!(app.taste.dropped_seeds().is_empty(), "a passed-over pick is not a dropped seed");
    let effects = app.taste_another_pick();
    let (seq, _, body) = taste_ask(&effects, TastePart::Main);
    assert_eq!(body.exclude, vec!["h1".to_string(), "h9".to_string()]);
    // No pick left — every song the server could draw was shown: the list
    // starts over and the room asks once more, without the passed-over
    // picks, instead of landing a false scan-pending card.
    let mut none_left = random.clone();
    none_left.seeds.clear();
    none_left.not_analyzed = true;
    let effects =
        app.apply_event(Event::Taste { seq, generation, part: TastePart::Main, answer: Ok(Box::new(none_left.clone())) });
    let (seq, _, body) = taste_ask(&effects, TastePart::Main);
    assert!(body.exclude.is_empty() && app.taste.skipped.is_empty() && app.taste.shown_random.is_empty(), "{body:?}");
    assert!(!app.taste.scan_pending(), "the card's last answer stands while it asks again");
    assert_eq!(app.taste.head.as_ref().unwrap().seeds[0].hash, "h9");
    assert!(app.taste.library.pending);
    // Once only: with nothing passed over, an empty answer is the truth.
    let effects = app.apply_event(Event::Taste { seq, generation, part: TastePart::Main, answer: Ok(Box::new(none_left)) });
    assert!(taste_asks(&effects).is_empty(), "{effects:?}");
    assert!(app.taste.scan_pending());
    // Around a chosen song, another pick lets that pick go.
    app.taste_add_pin(track("music/chosen.mp3")).unwrap();
    let effects = app.taste_another_pick();
    assert!(taste_ask(&effects, TastePart::Main).2.pin.is_empty());
    // A fresh visit forgets the passed-over picks.
    assert!(taste_ask(&app.taste_open(), TastePart::Main).2.exclude.is_empty());

    // Every random pick shown this visit is passed over, whatever ask drew
    // it — `G` draws afresh too — so an earlier pick never comes back; `G`
    // itself passes nothing over (RULE 1).
    let mut app = taste_app();
    let effects = app.taste_open();
    land_main(&mut app, &effects, random.clone());
    let effects = app.taste_ask_again();
    assert!(taste_ask(&effects, TastePart::Main).2.exclude.is_empty(), "G is a plain re-ask");
    let mut other = random.clone();
    other.seeds[0].hash = "h5".into();
    land_main(&mut app, &effects, other);
    let effects = app.taste_another_pick();
    assert_eq!(taste_ask(&effects, TastePart::Main).2.exclude, vec!["h1".to_string(), "h5".to_string()]);
    // A chosen song the server cannot resolve falls back to the random draw
    // as well: no pick left there starts the list over too, the pin kept,
    // never a false scan-pending card (the webapp's noPickLeft).
    let mut none_left = random.clone();
    none_left.seeds.clear();
    none_left.not_analyzed = true;
    land_main(&mut app, &effects, random.clone());
    let effects = app.taste_picked(track("music/gone.mp3")).unwrap();
    let body = taste_ask(&effects, TastePart::Main).2;
    assert_eq!((body.pin.len(), body.exclude.len()), (1, 2), "{body:?}");
    let effects = land_main(&mut app, &effects, none_left);
    let body = taste_ask(&effects, TastePart::Main).2;
    assert_eq!((body.pin, body.exclude), (vec!["music/gone.mp3".to_string()], Vec::new()));
    assert!(!app.taste.scan_pending());

    // Around a song chosen on the card, another pick lets the pin go AND
    // passes over the random pick the card showed before it — never back
    // to that earlier pick.
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Ok(Box::new(random.clone())) });
    app.taste_choose_song();
    let effects = app.answer_capture(Capture::TasteSeed, track("music/chosen.mp3"));
    let (seq, _, body) = taste_ask(&effects, TastePart::Main);
    assert_eq!(body.pin, vec!["music/chosen.mp3".to_string()]);
    let mut pinned = random.clone();
    pinned.seed_source = crate::api::types::SeedSource::Pinned;
    pinned.seeds[0].hash = "hp".into();
    pinned.seeds[0].pinned = true;
    app.apply_event(Event::Taste { seq, generation, part: TastePart::Main, answer: Ok(Box::new(pinned)) });
    assert!(app.taste.no_history, "the card stands around the pick");
    let (_, _, body) = taste_ask(&app.taste_another_pick(), TastePart::Main);
    assert_eq!((body.exclude, body.pin.len()), (vec!["h1".to_string()], 0));

    // The capture pick pins and asks; a peer session refuses it.
    let mut app = answered_taste();
    app.taste_choose_song();
    assert_eq!(app.capture, Some(Capture::TasteSeed));
    let effects = app.answer_capture(Capture::TasteSeed, track("music/picked.mp3"));
    assert_eq!(taste_ask(&effects, TastePart::Main).2.pin, vec!["music/picked.mp3".to_string()]);

    // Pin the playing song: only the session's own row.
    let mut app = answered_taste();
    assert!(!app.taste_can_pin_playing(), "nothing plays");
    app.activate_taste_row(TasteRow::Peer { group: 0, row: 0 }, TasteVerb::Now);
    assert!(!app.taste_can_pin_playing(), "a peer's row is not a seed here");
    app.activate_taste_row(TasteRow::Song(0), TasteVerb::Now);
    assert!(app.taste_can_pin_playing());
    assert!(app.taste_pin_playing());
    assert!(!app.taste_can_pin_playing(), "already pinned");
}

#[test]
fn the_fallback_card_is_learned_from_a_pinless_random_answer_and_kept_until_history() {
    let mut app = taste_app();
    let effects = app.taste_open();
    let mut random = taste_main();
    random.seed_source = crate::api::types::SeedSource::Random;
    random.fallback = true;
    assert!(taste_asks(&land_main(&mut app, &effects, random.clone())).is_empty(), "no peers for a random seed");
    assert!(app.taste.no_history);
    assert!(app.taste.library.data.is_some(), "the library still answers around the random pick");
    assert!(app.taste.peers.not_asked_random && !app.taste.peers.absent, "the DIM line (clause 22)");

    // A pinned answer keeps the card; one with history seeds lets it go.
    app.taste_add_pin(track("music/pin.mp3")).unwrap();
    let effects = app.taste_ask();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    let mut pinned = taste_main();
    pinned.seed_source = crate::api::types::SeedSource::Pinned;
    for seed in &mut pinned.seeds {
        seed.pinned = true;
    }
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Ok(Box::new(pinned)) });
    assert!(app.taste.no_history, "kept while only pins seed");
    let effects = app.taste_ask();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Ok(Box::new(taste_main())) });
    assert!(!app.taste.no_history);

    // A null source for a seed that is not random hides its tab (clause 40).
    let effects = app.taste_ask();
    let effects = land_main(&mut app, &effects, taste_main());
    let (peers, generation, _) = taste_ask(&effects, TastePart::Peers);
    let mut no_peers = taste_peers();
    no_peers.peers = None;
    app.apply_event(Event::Taste { seq: peers, generation, part: TastePart::Peers, answer: Ok(Box::new(no_peers)) });
    assert!(app.taste.peers.absent && !app.taste.peers.not_asked_random);
}

#[test]
fn the_remembered_tab_reads_its_two_words_and_nothing_else() {
    use crate::tui::app::TasteTab;
    for tab in [TasteTab::Library, TasteTab::Servers] {
        assert_eq!(TasteTab::parse(tab.as_str()), Some(tab));
    }
    assert_eq!(TasteTab::parse("peers"), Some(TasteTab::Servers), "the tab's name before the play-now page");
    assert_eq!(TasteTab::parse("network"), None, "a tab that left the room");
    assert_eq!(TasteTab::parse("stats"), None);
}

#[test]
fn a_session_gone_bad_ends_every_taste_wait_so_the_room_asks_again() {
    let mut app = taste_app();
    let effects = app.taste_open();
    let (main, generation, _) = taste_ask(&effects, TastePart::Main);
    app.apply_event(refused(&app));
    assert!(!app.taste.asking(), "no part left saying asking…");
    assert!(app.taste.library.failed.is_some() && app.taste.peers.failed.is_some(), "Try again is offered (clause 83)");
    // A re-login to the same server resets nothing (session.rs: not a
    // fresh server); the next visit asks.
    app.connected = true;
    assert_eq!(taste_asks(&app.taste_open()).len(), 1, "the room asks again on its own");
    // An old reply that lands after all is dropped by its seq, not
    // mistaken for the new ask's.
    app.apply_event(Event::Taste { seq: main, generation, part: TastePart::Main, answer: Ok(Box::new(taste_main())) });
    assert!(app.taste.library.pending, "the newer ask still waits");
}

#[test]
fn nothing_the_gui_last_drew_is_evicted_for_a_late_answer() {
    // With every queue row no longer pinned, the screen is: the wall's
    // page and the queue panel's rows. Answers for a page flipped past
    // land after the new page is up, and must not push it out.
    let mut app = connected_app();
    let rows: Vec<Track> = (0..40).map(|n| track_with_cover(&format!("lib/{n}.mp3"), &format!("q{n}.jpeg"))).collect();
    app.replace_queue(rows);
    app.queue_on_view(10..30);
    for index in 10..30 {
        app.fetch_queue_art(index);
    }
    for i in 0..ART_CACHE_CAP {
        app.fetch_art_file(&format!("old{i}.jpeg"));
    }
    let page: Vec<String> = (0..180).map(|i| format!("page{i}.jpeg")).collect();
    assert!(!app.wall_on_view_is(page.iter().map(String::as_str)));
    app.set_wall_on_view(page.clone());
    assert!(app.wall_on_view_is(page.iter().map(String::as_str)));
    for file in &page {
        app.fetch_art_file(file);
    }
    let art = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    for i in 0..ART_CACHE_CAP {
        app.apply_event(Event::AlbumArt { file: format!("old{i}.jpeg"), art: Some(art.clone()), settled: true, small: true });
    }
    assert!(app.art.len() <= ART_CACHE_CAP);
    assert!(page.iter().all(|file| app.art.contains_key(file)), "the wall's page stands");
    assert!((10..30).all(|n| app.art.contains_key(&format!("q{n}.jpeg"))), "the panel's rows stand");
}

#[test]
fn a_wall_page_is_claimed_in_one_batch_that_evicts_as_single_claims_did() {
    // Performance audit #101: at the cap every claim rebuilt the pinned
    // set by cloning names — a page turn against a long queue paid it a
    // hundred and fifty times over. One borrowed set per batch evicts the
    // same covers in the same order.
    let mut app = connected_app();
    let rows: Vec<Track> = (0..3000).map(|n| track_with_cover(&format!("lib/{n}.mp3"), &format!("q{}.jpeg", n % 300))).collect();
    app.replace_queue(rows);
    for rows in [0..20, 20..40] {
        assert_eq!(app.claim_queue_art(rows).len(), 20, "one claim per distinct cover shown");
    }
    for i in 0..ART_CACHE_CAP - 40 {
        app.fetch_art_file(&format!("old{i}.jpeg"));
    }
    assert_eq!(app.art.len(), ART_CACHE_CAP);

    let page: Vec<String> = (0..150).map(|i| format!("page{i}.jpeg")).collect();
    app.set_wall_on_view(page.clone());
    let claims = app.claim_wall_art();
    assert_eq!(covers_asked(&claims).len(), 150);
    assert_eq!(app.art.len(), ART_CACHE_CAP, "one out for each one in");
    assert!(page.iter().all(|file| app.art.contains_key(file)));
    assert!((20..40).all(|n| app.art.contains_key(&format!("q{n}.jpeg"))), "the panel's rows on record stay");
    assert!((0..20).all(|n| !app.art.contains_key(&format!("q{n}.jpeg"))), "rows scrolled past are the oldest, and go");
    assert!((0..130).all(|i| !app.art.contains_key(&format!("old{i}.jpeg"))), "then the oldest wall covers, in order");
    assert!(app.art.contains_key("old130.jpeg"));
    assert_eq!(app.art_order.len(), app.art.len());
    assert!(app.claim_wall_art().is_empty(), "the next frame owes nothing");
}

/// Every cover ask in these effects, by file, in dispatch order.
fn covers_asked(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::AlbumArt { file, .. }) => Some(file.clone()),
            _ => None,
        })
        .collect()
}

/// Every withdrawal in these effects, by file.
fn covers_withdrawn(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Api(ApiCmd::ArtWithdraw { file }) => Some(file.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_page_of_covers_is_asked_small_top_cell_last_and_what_it_evicted_unasked_is_withdrawn() {
    // Performance audit #88: a page's covers queue in their server's art
    // lane, served newest first — so the batch goes out last cell first,
    // and the top-left cover is the first answered. A claim the page
    // evicted before its answer came is withdrawn, so a lane still holding
    // it drops it instead of spending the link on a page flipped past.
    let mut app = connected_app();
    for i in 0..ART_CACHE_CAP {
        app.fetch_art_file(&format!("old{i}.jpeg"));
    }
    let answered = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    for i in 0..10 {
        app.apply_event(Event::AlbumArt { file: format!("old{i}.jpeg"), art: Some(answered.clone()), settled: true, small: true });
    }
    let page: Vec<String> = (0..20).map(|i| format!("page{i}.jpeg")).collect();
    app.set_wall_on_view(page.clone());
    let effects = app.claim_wall_art();

    let asked = covers_asked(&effects);
    assert_eq!(asked.first().map(String::as_str), Some("page19.jpeg"));
    assert_eq!(asked.last().map(String::as_str), Some("page0.jpeg"), "served last in, first out: the top cell first");
    assert!(effects.iter().all(|e| !matches!(e, Effect::Api(ApiCmd::AlbumArt { small: false, .. }))), "all small");

    let withdrawn = covers_withdrawn(&effects);
    assert_eq!(withdrawn, (10..20).map(|i| format!("old{i}.jpeg")).collect::<Vec<_>>(), "only the unanswered go back");
    let first_ask = effects.iter().position(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { .. }))).unwrap();
    assert!(effects[..first_ask].iter().all(|e| matches!(e, Effect::Api(ApiCmd::ArtWithdraw { .. }))), "withdrawn before anything is asked");

    // The playing track's cover never queues behind a page.
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "playing.jpeg")]);
    let effects = app.play_index(0);
    assert!(effects.iter().any(|e| matches!(e, Effect::Api(ApiCmd::AlbumArt { small: false, file, .. }) if file == "playing.jpeg")));
}

#[test]
fn a_connect_withdraws_every_claim_still_unanswered_as_it_empties_the_cache() {
    // The review of performance audit #88: a Connected empties the cache,
    // since a cover's name means something only to the server that minted
    // it. Its unanswered claims went without a word, so a lane went on
    // asking the server the user had left for a page of them.
    let mut app = connected_app();
    for i in 0..30 {
        app.fetch_art_file(&format!("left{i}.jpeg"));
    }
    let answered = crate::tui::art::Art::from_rgb(1, 1, vec![1, 2, 3]).unwrap();
    for i in 0..10 {
        app.apply_event(Event::AlbumArt { file: format!("left{i}.jpeg"), art: Some(answered.clone()), settled: true, small: true });
    }
    let effects = app.apply_event(Event::Connected {
        server: "http://other:3000".into(),
        id: "http://other:3000".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    let mut withdrawn = covers_withdrawn(&effects);
    withdrawn.sort();
    let mut unanswered: Vec<String> = (10..30).map(|i| format!("left{i}.jpeg")).collect();
    unanswered.sort();
    assert_eq!(withdrawn, unanswered, "only the unanswered go back");
    assert!(app.art.is_empty() && app.art_order.is_empty());
    assert!(covers_asked(&effects).is_empty());
}

#[test]
fn the_playing_track_asks_for_the_original_of_a_cover_the_wall_fetched_small() {
    // Performance audit #92: wall cells and queue rows ask for the
    // server's 256 px copy; the playing track's big box may draw the
    // original's pixels, so it asks for that — once — and shows the small
    // copy meanwhile.
    let mut app = connected_app();
    let small = decoded_cover(256);
    let full = decoded_cover(640);
    assert!(matches!(app.fetch_art_file("aa.jpeg"), Some(Effect::Api(ApiCmd::AlbumArt { small: true, .. }))));
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(small.clone()), settled: true, small: true });

    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg")]);
    let original = Effect::Api(ApiCmd::AlbumArt { file: "aa.jpeg".into(), reach: None, small: false });
    assert!(app.play_index(0).contains(&original), "the original, for the big box");
    assert_eq!(now_art(&app), Some(&small), "the small copy stands in until it lands");
    assert!(app.fetch_queue_art(0).is_none(), "and the row does not ask small again");

    // It lands behind the small copy's thumbnail and id: the queue row and
    // the card keep the picture they drew, the big box draws the bytes
    // (the integration check of #92).
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(full.clone()), settled: true, small: false });
    let now = now_art(&app).unwrap();
    assert_eq!((now.id(), now.rgb()), (small.id(), small.rgb()));
    assert_eq!((now.source(), now.source_id()), (full.source(), full.source_id()));
    assert!(!app.play_index(0).contains(&original), "asked once");
}

/// A cover decoded from real bytes, `side` pixels square: what the server
/// sends, source kept — the small copy at 256, an original past it.
fn decoded_cover(side: u32) -> crate::tui::art::Art {
    let pixels = image::RgbImage::from_fn(side, side, |x, y| image::Rgb([x as u8, y as u8, side as u8]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    crate::tui::art::decode(&bytes.into_inner()).unwrap()
}

#[test]
fn a_connect_mid_track_asks_for_the_playing_cover_at_full_size_again() {
    // A connect empties the cache — a switch and back, a re-login, a Quick
    // Connect add — and only a track's start asked for the original: the
    // queue panel re-asking first left Now Playing's big box, the card and
    // the mini player on the small copy for the rest of the track (the
    // integration check of performance audit #92).
    let mut app = connected_app();
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg"), track_with_cover("lib/b.mp3", "bb.jpeg")]);
    app.play_index(0);
    let full = decoded_cover(640);
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(full.clone()), settled: true, small: false });
    let effects = app.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    let original = Effect::Api(ApiCmd::AlbumArt { file: "aa.jpeg".into(), reach: None, small: false });
    assert!(effects.contains(&original), "{effects:?}");
    assert_eq!(covers_asked(&app.claim_queue_art(0..2)), vec!["bb.jpeg".to_string()], "the panel asks only the rest");
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(full.clone()), settled: true, small: false });
    assert_eq!(now_art(&app).map(|art| art.source()), Some(full.source()));

    // Nothing playing, nothing asked.
    let mut idle = connected_app();
    let effects = idle.apply_event(Event::Connected {
        server: "http://host:3000".into(),
        id: "http://host:3000".into(),
        username: None,
        token: None,
        ping: Box::default(),
    });
    assert!(covers_asked(&effects).is_empty(), "{effects:?}");
}

#[test]
fn a_small_copy_that_lands_after_the_original_was_asked_for_is_not_the_answer() {
    let mut app = connected_app();
    let small = crate::tui::art::Art::from_rgb(1, 1, vec![1, 1, 1]).unwrap();
    app.fetch_art_file("aa.jpeg");
    app.replace_queue(vec![track_with_cover("lib/a.mp3", "aa.jpeg")]);
    app.play_index(0);
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: Some(small.clone()), settled: true, small: true });
    assert_eq!(now_art(&app), None, "still waiting on the original");
    app.apply_event(Event::AlbumArt { file: "aa.jpeg".into(), art: None, settled: false, small: true });
    assert!(app.art.contains_key("aa.jpeg"), "and the small ask failing gives back nothing it no longer holds");

    // The original failing where a small copy stands keeps the small copy.
    let mut app = connected_app();
    app.fetch_art_file("bb.jpeg");
    app.apply_event(Event::AlbumArt { file: "bb.jpeg".into(), art: Some(small.clone()), settled: true, small: true });
    app.replace_queue(vec![track_with_cover("lib/b.mp3", "bb.jpeg")]);
    app.play_index(0);
    app.apply_event(Event::AlbumArt { file: "bb.jpeg".into(), art: None, settled: false, small: false });
    assert_eq!(now_art(&app), Some(&small));
    let original = Effect::Api(ApiCmd::AlbumArt { file: "bb.jpeg".into(), reach: None, small: false });
    assert!(!app.play_index(0).contains(&original), "not inside its rung");
    age_rung(&mut app.art_retry, "bb.jpeg", 5);
    assert!(app.play_index(0).contains(&original), "and the next start past it asks again");
}

#[test]
fn the_window_shown_is_the_one_asked_while_it_is_out() {
    let mut app = answered_taste();
    assert_eq!(app.taste.shown_window(), Some(30));
    let (_, _, main) = taste_ask(&app.set_taste_window(7), TastePart::Main);
    assert_eq!(main.window, Some(7));
    assert_eq!(app.taste.shown_window(), Some(7), "the dropdown marks the pick, not the old answer's");
    // Back to 30 before 7 lands: a real change, asked.
    let (_, _, main) = taste_ask(&app.set_taste_window(30), TastePart::Main);
    assert_eq!(main.window, Some(30));
    assert!(app.set_taste_window(30).is_empty(), "the window shown again changes nothing");

    // A 401 ends the wait with 7 still asked and 30 still drawn: picking
    // 30 is asked, so the room, the ask and `[gui]` cannot part ways.
    let mut app = answered_taste();
    taste_ask(&app.set_taste_window(7), TastePart::Main);
    app.apply_event(refused(&app));
    app.connected = true;
    assert_eq!(app.taste.shown_window(), Some(30));
    let (_, _, main) = taste_ask(&app.set_taste_window(30), TastePart::Main);
    assert_eq!(main.window, Some(30));
    assert_eq!(app.taste.window, Some(30));
}

// ── The Discover room's plug-ins (discovery-page clauses 100–149) ─────────

mod keep {
    use super::*;
    use crate::api::PluginFailure;
    use crate::api::types::{
        CancelAnswer, CollectionDestinationView, DiscoveryPluginsResponse, JobCancelled, JobLookup, JobMark,
        JobScope, JobStarted, PluginJob, PluginJobList, PluginLink, SongTag,
    };
    use crate::tui::app::keep::{
        ChoiceSize, CopyTitle, Fact, JobsIndicator, KEEP_POLL_MAX, KeepChoice, KeepNote, KeepPhase, KeepStage,
        KeepTarget, KeepVerb, KeepWatch, LinksStatus, OffWhy, OtherCopy,
    };
    use crate::tui::worker::{KeepFacts, KeepFactsAsk, KeepSong};

    const B: i64 = 1;
    const C: i64 = 4;

    /// A connected server's row as the taste route sends it — with the keys
    /// the plug-in schema strips (`albumArt`, `similarity`, `seedHash`,
    /// `genreTags`), so "sent unchanged" means exactly that.
    fn fed_row(peer: i64, title: &str, artist: &str, album: &str, similarity: f64) -> serde_json::Value {
        let name = if peer == B { "Stage Peer B" } else { "Stage Peer C" };
        serde_json::json!({
            "artist": artist, "title": title, "album": album, "year": 2019, "duration": 8.4,
            "similarity": similarity, "seedHash": null, "genreTags": ["Hip-Hop"], "albumArt": "c0ffee.jpg",
            "filepath": format!("peerlib/{artist}/{album}/{title}.mp3"),
            "peer": { "id": peer, "name": name }, "source": "federation",
        })
    }

    /// Borrowed Tapes' three songs on Stage Peer B as its listing names
    /// them: each tagged as the stage's row is, Boukmanflow and 2019.
    fn tapes_songs() -> Vec<KeepSong> {
        ["Late Train Verse", "Corner Store Loop", "Rooftop Cypher"]
            .iter()
            .map(|title| KeepSong {
                filepath: format!("peerlib/Boukmanflow/Borrowed Tapes/{title}.mp3"),
                artist: Some("Boukmanflow".into()),
                year: Some(2019),
                genre: None,
                ..Default::default()
            })
            .collect()
    }

    /// The stage's sample (the canvas's): Stage Peer B holds Late Train
    /// Verse and Corner Store Loop of Boukmanflow's Borrowed Tapes and a
    /// compilation's two songs, Stage Peer C Rooftop Cypher of Borrowed
    /// Tapes.
    fn keep_peers() -> TasteResponse {
        let mut kim = fed_row(B, "Kim Song", "Peer Kim", "Mixtape Vol 1", 0.6);
        kim["albumArtist"] = serde_json::json!("Various Artists");
        let mut lou = fed_row(B, "Lou Song", "Peer Lou", "Mixtape Vol 1", 0.5);
        lou["albumArtist"] = serde_json::json!("various artists ");
        serde_json::from_value(serde_json::json!({
            "seedSource": "history", "seeds": [], "library": null, "network": null,
            "peers": {
                "peers": [
                    { "id": B, "name": "Stage Peer B", "reachable": true, "mismatched": false, "results": [
                        fed_row(B, "Late Train Verse", "Boukmanflow", "Borrowed Tapes", 0.9),
                        fed_row(B, "Corner Store Loop", "Boukmanflow", "Borrowed Tapes", 0.7),
                        kim, lou,
                    ] },
                    { "id": C, "name": "Stage Peer C", "reachable": true, "mismatched": false, "results": [
                        fed_row(C, "Rooftop Cypher", "Boukmanflow", "Borrowed Tapes", 0.8),
                    ] }
                ],
                "searched": { "peers": 2, "unreachable": 0, "mismatched": 0 }
            }
        }))
        .unwrap()
    }

    fn listing(allowed: bool) -> DiscoveryPluginsResponse {
        serde_json::from_value(serde_json::json!({
            "plugins": [
                { "name": "links", "title": "Open elsewhere", "capabilities": ["links"], "scopes": ["song"] },
                { "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["song", "album", "artist", "artist-missing", "folder"] }
            ],
            "jobs": { "allowed": allowed }
        }))
        .unwrap()
    }

    fn destination(vpath: Option<&str>) -> CollectionDestinationView {
        serde_json::from_value(serde_json::json!({
            "destination": vpath.map(|v| serde_json::json!({ "vpath": v, "base": "", "layout": "{{ALBUMARTIST}}/{{ALBUM}}", "source": "default" })),
            "libraries": [{ "vpath": "copies" }], "defaultLayout": "{{ALBUMARTIST}}/{{ALBUM}}", "variables": ["ARTIST", "ALBUM"]
        }))
        .unwrap()
    }

    /// A server with the room, its connected servers and its plug-ins, an
    /// account that may upload.
    fn plugin_app() -> App {
        let mut app = taste_app();
        app.capabilities.discovery_plugins = true;
        app.capabilities.uploads = true;
        app
    }

    fn gate_asks(effects: &[Effect]) -> usize {
        effects.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::KeepGate { .. }))).count()
    }

    fn lookups(effects: &[Effect]) -> Vec<(u64, Vec<serde_json::Value>)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::JobsLookup { seq, recs, .. }) => Some((*seq, recs.clone())),
                _ => None,
            })
            .collect()
    }

    fn job_asks(effects: &[Effect]) -> Vec<u64> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::Jobs { seq, .. }) => Some(*seq),
                _ => None,
            })
            .collect()
    }

    fn starts(effects: &[Effect]) -> Vec<(u64, serde_json::Value, JobScope)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::JobStart { ticket, rec, scope, plugin, .. }) => {
                    assert_eq!(plugin, "federation-copy");
                    Some((*ticket, (**rec).clone(), *scope))
                }
                _ => None,
            })
            .collect()
    }

    /// Open the room and land everything: Main, the peers, the gate — and
    /// the effects the last landing sent (the lookup, the first list ask).
    fn keep_room(listed: DiscoveryPluginsResponse, dest: Option<&str>) -> (App, Vec<Effect>) {
        let mut app = plugin_app();
        let opened = app.taste_open();
        assert_eq!(gate_asks(&opened), 1, "a visit asks the gate: {opened:?}");
        let next = land_main(&mut app, &opened, taste_main());
        let (peers, generation, _) = taste_ask(&next, TastePart::Peers);
        let landed = app.apply_event(Event::Taste { seq: peers, generation, part: TastePart::Peers, answer: Ok(Box::new(keep_peers())) });
        assert!(lookups(&landed).is_empty(), "no lookup before the gate says copies run here");
        let destination = listed.copies(JobScope::Song).then(|| Ok(Box::new(destination(dest))));
        let effects = app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(listed)), destination });
        (app, effects)
    }

    fn ready_room() -> (App, Vec<Effect>) {
        keep_room(listing(true), Some("copies"))
    }

    fn row_at(app: &App, title: &str) -> (usize, usize) {
        app.taste
            .peer_lines()
            .into_iter()
            .find(|&(g, r)| app.taste.peer_row(g, r).and_then(|(_, l)| l.title.clone()).as_deref() == Some(title))
            .unwrap_or_else(|| panic!("no row {title}"))
    }

    fn copy_job(id: i64, key: &str, scope: Option<&str>, state: &str, peer: i64, result: serde_json::Value) -> PluginJob {
        serde_json::from_value(serde_json::json!({
            "id": id, "plugin": "federation-copy", "key": key, "state": state,
            "params": scope.map(|s| serde_json::json!({ "scope": s })),
            "recommendation": { "artist": "Boukmanflow", "title": "Late Train Verse", "album": "Borrowed Tapes",
                "peer": { "id": peer, "name": if peer == B { "Stage Peer B" } else { "Stage Peer C" } } },
            "result": result, "progress": if state == "running" { serde_json::json!(0.52) } else { serde_json::Value::Null },
            "statusText": if state == "running" { serde_json::json!("song 2 of 3 · Late Train Verse") } else { serde_json::Value::Null },
        }))
        .unwrap()
    }

    /// A lookup answer for the rows asked, in their order: each row's keys
    /// from its own fields, and `jobs` under whichever key they carry.
    fn answer_lookup(app: &mut App, effects: &[Effect], jobs: &[PluginJob]) -> Vec<Effect> {
        let (seq, recs) = lookups(effects).pop().expect("a lookup");
        let results: Vec<JobLookup> = recs.iter().map(|rec| lookup_of(rec, jobs)).collect();
        let generation = app.session_gen();
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(results) })
    }

    fn keys_of(rec: &serde_json::Value) -> Vec<(String, String)> {
        let text = |k: &str| rec.get(k).and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        vec![
            ("song".into(), format!("text:{}", text("title"))),
            ("album".into(), format!("album:{}|{}", rec.get("albumArtist").and_then(|v| v.as_str()).map(|s| s.trim().to_lowercase()).unwrap_or_else(|| text("artist")), text("album"))),
            ("artist".into(), format!("artist:{}", text("artist"))),
            ("artist-missing".into(), format!("artist-missing:{}", text("artist"))),
            ("folder".into(), format!("folder:{}", text("filepath"))),
        ]
    }

    fn lookup_of(rec: &serde_json::Value, jobs: &[PluginJob]) -> JobLookup {
        let keys = keys_of(rec);
        JobLookup {
            key: Some(keys[0].1.clone()),
            keys: keys.iter().map(|(s, k)| (s.clone(), serde_json::json!(k))).collect(),
            jobs: jobs.iter().filter(|j| keys.iter().any(|(_, k)| Some(k.as_str()) == j.key.as_deref())).cloned().collect(),
        }
    }

    #[test]
    fn the_gate_needs_the_flag_the_copy_plugin_jobs_an_upload_right_and_a_library() {
        let (app, _) = ready_room();
        assert!(app.keep_gate() && app.keep_listed() && app.links_gate());
        let late = row_at(&app, "Late Train Verse");
        // At open; Every album by joins once the artist's albums there
        // answer (the user's 2026-10-27 decision).
        assert_eq!(app.keep_choices(KeepTarget::Row { group: late.0, row: late.1 }), vec![KeepChoice::Song, KeepChoice::Album]);
        // Each missing half hides every entry point — never grey.
        let (refused, _) = keep_room(listing(false), Some("copies"));
        assert!(!refused.keep_gate() && !refused.keep_listed());
        assert!(refused.links_gate(), "Open elsewhere has its own gate");
        assert!(refused.keep_choices(KeepTarget::Row { group: late.0, row: late.1 }).is_empty());
        let (nowhere, _) = keep_room(listing(true), None);
        assert!(!nowhere.keep_gate() && nowhere.keep_listed(), "a null destination: no library to land in");
        let (mut no_upload, _) = ready_room();
        no_upload.capabilities.uploads = false;
        assert!(!no_upload.keep_gate());
        // No flag: the gate is never asked, nothing shows.
        let mut off = taste_app();
        assert_eq!(gate_asks(&off.taste_open()), 0);
        assert!(!off.keep_gate() && !off.links_gate());
        // A peer session asks nothing of the plug-ins.
        let mut peer = plugin_app();
        peer.session.peer = Some(("http://host:3000".into(), 3));
        assert!(peer.keep_ask_gate().is_empty());
        // A failed listing hides everything until the next visit asks again.
        let mut failed = plugin_app();
        let opened = failed.taste_open();
        let generation = failed.session_gen();
        failed.apply_event(Event::KeepGate { generation, plugins: Err(PluginFailure::Unreachable("down".into())), destination: None });
        assert!(!failed.keep_gate() && failed.keep.gate.failed.is_some());
        drop(opened);
        assert_eq!(gate_asks(&failed.taste_open()), 1);
        // A gate reply from the server the session left fills nothing.
        let mut moved = plugin_app();
        moved.taste_open();
        let stale = moved.session_gen() + 1;
        moved.apply_event(Event::KeepGate { generation: stale, plugins: Ok(Box::new(listing(true))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        assert!(moved.keep.gate.plugins.is_none());
    }

    #[test]
    fn the_rows_are_looked_up_unchanged_once_the_gate_opens_and_after_every_peers_answer() {
        let (mut app, effects) = ready_room();
        let asked = lookups(&effects);
        assert_eq!(asked.len(), 1, "{effects:?}");
        // Every row that plays, its raw JSON exactly as it came.
        let lines = app.taste.peer_lines();
        let raw: Vec<serde_json::Value> = lines.iter().map(|&(g, r)| app.taste.peer_row(g, r).unwrap().1.raw.clone()).collect();
        assert_eq!(asked[0].1, raw);
        assert_eq!(asked[0].1[0]["albumArt"], "c0ffee.jpg", "nothing stripped here: the server's schema does that");
        assert_eq!(job_asks(&effects).len(), 1, "and the list once, for the indicator");
        // A new peers answer: its rows lose the old marks at once and are looked up.
        let late = row_at(&app, "Late Train Verse");
        let running = copy_job(7, "text:late train verse", None, "running", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[running]);
        assert_eq!(app.keep_row_mark(late.0, late.1), Some(JobMark::Copying));
        let again = app.taste_ask_again();
        let next = land_main(&mut app, &again, taste_main());
        let (peers, generation, _) = taste_ask(&next, TastePart::Peers);
        let old_lookup = lookups(&effects);
        let landed = app.apply_event(Event::Taste { seq: peers, generation, part: TastePart::Peers, answer: Ok(Box::new(keep_peers())) });
        assert_eq!(app.keep_row_mark(late.0, late.1), None, "the old answer's marks went with it");
        assert_eq!(lookups(&landed).len(), 1);
        // The old lookup's answer, landing late, fills nothing.
        let (seq, recs) = old_lookup[0].clone();
        let stale: Vec<JobLookup> = recs.iter().map(|rec| lookup_of(rec, &[copy_job(7, "text:late train verse", None, "running", B, serde_json::Value::Null)])).collect();
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(stale) });
        assert_eq!(app.keep_row_mark(late.0, late.1), None);
        answer_lookup(&mut app, &landed, &[]);
        assert_eq!(app.keep_row_mark(late.0, late.1), None);
    }

    #[test]
    fn marks_are_per_server_and_a_tile_wears_only_its_album_and_artist_copies() {
        let (mut app, effects) = ready_room();
        // Stage Peer C's album copy of Borrowed Tapes: C's row and tile, never B's.
        let theirs = copy_job(30, "album:boukmanflow|borrowed tapes", Some("album"), "running", C, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[theirs]);
        let late = row_at(&app, "Late Train Verse");
        let roof = row_at(&app, "Rooftop Cypher");
        assert_eq!(app.keep_row_mark(late.0, late.1), None);
        assert_eq!(app.keep_row_mark(roof.0, roof.1), Some(JobMark::Copying));
        let albums = app.taste.peer_albums();
        let b_tapes = albums.iter().find(|a| a.peer == B && a.album == "Borrowed Tapes").unwrap();
        let c_tapes = albums.iter().find(|a| a.peer == C && a.album == "Borrowed Tapes").unwrap();
        assert_eq!(app.keep_tile_mark(b_tapes), None);
        assert_eq!(app.keep_tile_mark(c_tapes), Some(JobMark::Copying));
        // A song copy marks its row only, never the tile.
        let (mut app, effects) = ready_room();
        let song = copy_job(31, "text:late train verse", None, "done", B, serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3" } }));
        answer_lookup(&mut app, &effects, &[song]);
        let albums = app.taste.peer_albums();
        let b_tapes = albums.iter().find(|a| a.peer == B && a.album == "Borrowed Tapes").unwrap();
        assert_eq!(app.keep_row_mark(late.0, late.1), Some(JobMark::Kept));
        assert_eq!(app.keep_tile_mark(b_tapes), None, "one song of the album is not the album");
        // No marks at all while the listing says copies do not run here.
        let (refused, _) = keep_room(listing(false), Some("copies"));
        assert_eq!(refused.keep_row_mark(late.0, late.1), None);
    }

    #[test]
    fn a_compilation_is_one_tile_by_its_album_artist() {
        let (app, _) = ready_room();
        let albums = app.taste.peer_albums();
        let comp: Vec<_> = albums.iter().filter(|a| a.album == "Mixtape Vol 1").collect();
        assert_eq!(comp.len(), 1, "one tile whoever sings each song: {albums:?}");
        let comp = comp[0];
        assert_eq!(comp.rows.len(), 2);
        assert_eq!(comp.artist.as_deref(), Some("Various Artists"), "the tile's artist row is the album artist");
        assert_eq!((comp.album_artist.as_deref(), comp.track_artist.as_deref()), (Some("Various Artists"), Some("Peer Kim")));
        // Borrowed Tapes stays one tile per server, by its track artist.
        assert_eq!(albums.iter().filter(|a| a.album == "Borrowed Tapes").count(), 2);
        let tapes = albums.iter().find(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
        assert_eq!((tapes.artist.as_deref(), tapes.album_artist.as_deref()), (Some("Boukmanflow"), None));
    }

    #[test]
    fn a_compilation_tile_is_asked_by_its_album_artist_and_falls_back_to_its_rows() {
        let (mut app, _) = ready_room();
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Mixtape Vol 1").unwrap();
        let effects = app.taste_peer_album(index, false);
        let (name, artist, album_artist) = effects
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::TasteAlbum { name, artist, album_artist, peer: Some(B), .. }) => {
                    Some((name.clone(), artist.clone(), album_artist.clone()))
                }
                _ => None,
            })
            .expect("asked of its server");
        assert_eq!((name.as_str(), artist, album_artist.as_deref()), ("Mixtape Vol 1", None, Some("Various Artists")));
        // Nothing listed: the two rows that matched, by the tile's own key.
        let generation = app.session_gen();
        app.apply_event(Event::TasteAlbum { generation, tracks: None, name, artist: None, album_artist, peer: Some(B), play: false });
        let queued: Vec<&str> = app.queue.items.iter().map(|q| q.filepath.as_str()).collect();
        assert_eq!(queued, vec!["peerlib/Peer Kim/Mixtape Vol 1/Kim Song.mp3", "peerlib/Peer Lou/Mixtape Vol 1/Lou Song.mp3"]);
    }

    #[test]
    fn a_rows_keep_sends_the_row_unchanged_and_a_tiles_sends_its_best_row_as_the_album() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let late = row_at(&app, "Late Train Verse");
        let raw = app.taste.peer_row(late.0, late.1).unwrap().1.raw.clone();
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        // The facts are asked through the peer's reach, with the copy's own selectors.
        let (reach, ask) = opened
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::KeepFacts { reach, ask, .. }) => Some((reach.clone(), (**ask).clone())),
                _ => None,
            })
            .expect("the sizes are asked");
        assert_eq!(reach.and_then(|r| r.peer), Some(B));
        assert_eq!(ask, KeepFactsAsk { album: Some("Borrowed Tapes".into()), artist: Some("Boukmanflow".into()), album_artist: None, year: Some(2019), ..Default::default() });
        assert!(lookups(&opened).is_empty(), "its row was looked up already");
        let view = app.keep_view().unwrap();
        assert_eq!((view.choice, view.scope), (KeepChoice::Song, JobScope::Song));
        assert!(matches!(view.stage, KeepStage::Choose { verb: Some(KeepVerb::Song), other: None }));
        let effects = app.keep_start();
        let started = starts(&effects);
        assert_eq!(started.len(), 1);
        assert_eq!((started[0].1.clone(), started[0].2), (raw.clone(), JobScope::Song), "the row exactly as it came");
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Starting));
        assert!(app.keep_start().is_empty(), "no second start while one is out");
        // Album: the same row, scope album.
        app.keep_close();
        app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        app.keep_pick(KeepChoice::Album);
        let started = starts(&app.keep_start());
        assert_eq!((started[0].1.clone(), started[0].2), (raw, JobScope::Album));
        // A tile: album focus, no This song, its best row with scope album.
        app.keep_close();
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
        assert_eq!(app.keep_choices(KeepTarget::Tile(index)), vec![KeepChoice::Album, KeepChoice::Artist]);
        app.keep_open(KeepTarget::Tile(index));
        let view = app.keep_view().unwrap();
        assert!(view.subject.album_focus());
        assert_eq!(view.choice, KeepChoice::Album);
        app.keep_pick(KeepChoice::Song);
        assert_eq!(app.keep_view().unwrap().choice, KeepChoice::Album, "a tile has no This song");
        let started = starts(&app.keep_start());
        let best = app.taste.peer_row(late.0, late.1).unwrap().1.raw.clone();
        assert_eq!((started[0].1.clone(), started[0].2), (best, JobScope::Album), "the tile's best row, never a song job");
        // A compilation tile copies the whole album by its row, unchanged; no artist copy.
        app.keep_close();
        let comp = app.taste.peer_albums().iter().position(|a| a.album == "Mixtape Vol 1").unwrap();
        assert_eq!(app.keep_choices(KeepTarget::Tile(comp)), vec![KeepChoice::Album]);
        app.keep_open(KeepTarget::Tile(comp));
        let started = starts(&app.keep_start());
        assert_eq!(started[0].1["albumArtist"], "Various Artists");
        assert_eq!(started[0].2, JobScope::Album);
    }

    fn open_late(app: &mut App) -> (usize, usize) {
        let late = row_at(app, "Late Train Verse");
        app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        late
    }

    fn land_start(app: &mut App, effects: &[Effect], answer: Result<JobStarted, PluginFailure>) -> Vec<Effect> {
        let ticket = starts(effects)[0].0;
        let generation = app.session_gen();
        app.apply_event(Event::JobStarted { ticket, generation, answer: answer.map(Box::new) })
    }

    #[test]
    fn a_start_follows_its_job_and_a_refusal_keeps_the_choice_with_the_servers_words() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        let effects = app.keep_start();
        let refused = PluginFailure::Refused { status: 429, words: "you have 20 jobs queued or running — wait for some to finish (the limit is 20)".into() };
        let landed = land_start(&mut app, &effects, Err(refused.clone()));
        assert_eq!(gate_asks(&landed), 0, "a refusal in the server's words asks the gate nothing");
        let view = app.keep_view().unwrap();
        assert_eq!(view.stage, KeepStage::Refused { failure: refused, verb: Some(KeepVerb::Song) });
        app.keep_pick(KeepChoice::Album);
        assert_eq!(app.keep_view().unwrap().choice, KeepChoice::Album, "the choice stays editable");
        // Started: it follows the job, live, polled.
        let effects = app.keep_start();
        let job = copy_job(40, "album:boukmanflow|borrowed tapes", Some("album"), "queued", B, serde_json::Value::Null);
        land_start(&mut app, &effects, Ok(JobStarted { job: job.clone(), created: true }));
        match app.keep_view().unwrap().stage {
            KeepStage::Job { job, outcome, action } => {
                assert_eq!(job.id, 40);
                assert!(outcome.live());
                assert_eq!(action, Some(crate::api::types::JobAction::Cancel));
            }
            other => panic!("{other:?}"),
        }
        // The row and its tile mark it at once (the start's job folded in).
        let late = row_at(&app, "Late Train Verse");
        assert_eq!(app.keep_row_mark(late.0, late.1), Some(JobMark::Waiting));
        // `x` or Cancel copy: the followed copy's cancel, once.
        let cancel = app.keep_cancel();
        assert!(matches!(cancel.as_slice(), [Effect::Api(ApiCmd::JobCancel { id: 40, .. })]), "{cancel:?}");
        assert!(app.keep_cancel().is_empty());
        // Another server's live copy covering it (200, created: false): the choice, its server, no primary.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let generation = app.session_gen();
        app.apply_event(Event::Jobs { seq: job_asks(&effects)[0], generation, answer: Ok(Box::new(PluginJobList::default())) });
        open_late(&mut app);
        app.keep_pick(KeepChoice::Album);
        let effects = app.keep_start();
        let theirs = copy_job(41, "album:boukmanflow|borrowed tapes", Some("album"), "running", C, serde_json::Value::Null);
        land_start(&mut app, &effects, Ok(JobStarted { job: theirs.clone(), created: false }));
        let that = OtherCopy { server: "Stage Peer C".into(), job_id: 41, cancelling: false };
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: None, other: Some(that.clone()) });
        assert!(app.keep_start().is_empty(), "the primary is hidden while it runs");
        // The choice stays the user's, as where a lookup found that copy
        // first: a scope it does not cover brings Add back and its lines go;
        // back on the album, they return.
        app.keep_pick(KeepChoice::Song);
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Song), other: None });
        app.keep_pick(KeepChoice::Album);
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: None, other: Some(that) });
        // `x cancel that copy`: Stage Peer C's, named on screen, once —
        // nothing of this server's is followed for `keep_cancel`.
        let cancel = app.keep_cancel_other();
        assert!(matches!(cancel.as_slice(), [Effect::Api(ApiCmd::JobCancel { id: 41, .. })]), "{cancel:?}");
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Choose { other: Some(OtherCopy { cancelling: true, .. }), .. }));
        assert!(app.keep_cancel_other().is_empty() && app.keep_cancel().is_empty());
        // It ends: the primary is back.
        let mut done = theirs;
        done.state = crate::api::types::JobState::Done;
        app.keep.watch = KeepWatch::Modal;
        let polled = app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(2));
        let seq = job_asks(&polled)[0];
        app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Album), other: None });
        // …and the choice still moves.
        app.keep_pick(KeepChoice::Song);
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Song), other: None });
    }

    #[test]
    fn a_start_whose_window_closed_while_it_was_out_is_said_once_it_answers() {
        let open_and_start = || {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, &[]);
            open_late(&mut app);
            let effects = app.keep_start();
            (app, effects)
        };
        // Esc on `[ Adding… ]`: the start still lands, and the status line
        // is handed the copy it started — once. An open window says it itself.
        for closed in [true, false] {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, &[]);
            let generation = app.session_gen();
            app.apply_event(Event::Jobs { seq: job_asks(&effects)[0], generation, answer: Ok(Box::new(PluginJobList::default())) });
            open_late(&mut app);
            let effects = app.keep_start();
            if closed {
                app.keep_close();
            }
            assert!(app.keep_take_landed().is_empty(), "nothing yet");
            let queued = copy_job(42, "text:late train verse", None, "queued", B, serde_json::Value::Null);
            land_start(&mut app, &effects, Ok(JobStarted { job: queued.clone(), created: true }));
            assert_eq!(app.keep_take_landed(), if closed { vec![Ok(queued.clone())] } else { Vec::new() });
            assert!(app.keep_take_landed().is_empty(), "taken once");
            // Seen live, its end is news as any copy's.
            let mut done = queued;
            done.state = crate::api::types::JobState::Done;
            app.keep.watch = KeepWatch::Room;
            let polled = app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(5));
            app.apply_event(Event::Jobs { seq: job_asks(&polled)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
            let news = app.keep_take_news().iter().map(|j| j.id).collect::<Vec<_>>();
            assert_eq!(news, if closed { vec![42] } else { Vec::new() }, "closed: {closed}");
        }
        // Refused: the refusal, for its words.
        let (mut app, effects) = open_and_start();
        app.keep_close();
        let busy = PluginFailure::Refused { status: 429, words: "you have 20 jobs queued or running".into() };
        land_start(&mut app, &effects, Err(busy.clone()));
        assert_eq!(app.keep_take_landed(), vec![Err(busy)]);
        // A window still open says it itself.
        let (mut app, effects) = open_and_start();
        land_start(&mut app, &effects, Ok(JobStarted { job: copy_job(43, "text:late train verse", None, "queued", B, serde_json::Value::Null), created: true }));
        assert!(app.keep_take_landed().is_empty());
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Job { .. }));
    }

    #[test]
    fn another_servers_live_copy_names_its_server_and_x_cancels_that_copy() {
        // Stage Peer C's live copy of Borrowed Tapes, found by the tile's
        // lookup: the choice stays, the primary waits, its cancel is named.
        let (mut app, effects) = ready_room();
        let theirs = copy_job(30, "album:boukmanflow|borrowed tapes", Some("album"), "running", C, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, std::slice::from_ref(&theirs));
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
        app.keep_open(KeepTarget::Tile(index));
        let that = OtherCopy { server: "Stage Peer C".into(), job_id: 30, cancelling: false };
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: None, other: Some(that) });
        assert!(app.keep_cancel().is_empty(), "nothing of this server's to cancel");
        let cancel = app.keep_cancel_other();
        assert!(matches!(cancel.as_slice(), [Effect::Api(ApiCmd::JobCancel { id: 30, .. })]), "{cancel:?}");
        let cancelling = |app: &App| matches!(app.keep_view().unwrap().stage, KeepStage::Choose { other: Some(OtherCopy { cancelling: true, .. }), .. });
        assert!(cancelling(&app), "the word hides while its cancel is out");
        assert!(app.keep_cancel_other().is_empty(), "once");
        // The cancel taken: it is stopping — still nothing to press.
        let mut stopping = theirs;
        stopping.cancel_requested = true;
        let generation = app.session_gen();
        app.apply_event(Event::JobCancelled { generation, id: 30, answer: Ok(CancelAnswer::Cancelled(Box::new(JobCancelled { job: Some(stopping), outcome: Some("requested".into()) }))) });
        assert!(cancelling(&app));
        assert!(app.keep_cancel_other().is_empty());
        // A scope it does not cover: Add is back, and that copy says nothing.
        app.keep_pick(KeepChoice::Artist);
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Artist), other: None });
        assert!(app.keep_cancel_other().is_empty());
    }

    #[test]
    fn the_modal_opens_on_its_scopes_own_job_and_reads_its_outcome() {
        // A kept song: the outcome, its file, Play your copy.
        let (mut app, effects) = ready_room();
        let kept = copy_job(50, "text:late train verse", None, "done", B, serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3", "title": "Late Train Verse", "artist": "Boukmanflow", "album": "Borrowed Tapes" } }));
        answer_lookup(&mut app, &effects, &[kept]);
        open_late(&mut app);
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Following(50));
        let view = app.keep_view().unwrap();
        let KeepStage::Job { outcome, action, .. } = view.stage else { panic!("{:?}", view.stage) };
        assert!(outcome.kept());
        assert_eq!(action, Some(crate::api::types::JobAction::Play));
        // Play your copy: the user's own file, the session's origin.
        app.keep_again();
        let item = app.queue.items.last().expect("queued");
        assert_eq!((item.filepath.as_str(), item.origin.peer), ("copies/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3", None));
        assert_eq!(item.metadata.title.as_deref(), Some("Late Train Verse"));
        // Cancelled: Start again brings the choice back.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[copy_job(51, "text:late train verse", None, "cancelled", B, serde_json::Value::Null)]);
        open_late(&mut app);
        assert!(app.keep_again().is_empty());
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Song), .. }));
        // Failed: Retry starts the same copy again, as it was started.
        let (mut app, effects) = ready_room();
        let failed = copy_job(52, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[failed.clone()]);
        open_late(&mut app);
        let retried = starts(&app.keep_again());
        assert_eq!((retried[0].1.clone(), retried[0].2), (failed.recommendation.clone(), JobScope::Song));
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Starting));
        // Another server's FINISHED album copy is not this one's: the choice, idle.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[copy_job(53, "album:boukmanflow|borrowed tapes", Some("album"), "done", C, serde_json::json!({ "counts": { "total": 1, "copied": 1, "skipped": 0, "failed": 0 } }))]);
        let late = row_at(&app, "Late Train Verse");
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
        app.keep_open(KeepTarget::Tile(index));
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Album), other: None });
        assert_eq!(app.keep_row_mark(late.0, late.1), None);
    }

    #[test]
    fn a_choice_a_wider_copy_already_kept_opens_on_that_copy_never_on_add() {
        use crate::api::types::{JobAction, JobOutcome};
        // The user's 2026-10-20 report: "Only the albums you don't have"
        // copied Stage Peer B's Borrowed Tapes, and Album still said Add.
        let late_file = "peerlib/Boukmanflow/Borrowed Tapes/Late Train Verse.mp3";
        let landed = "copies/Boukmanflow/Borrowed Tapes/Late Train Verse.mp3";
        let songs = serde_json::json!({ "total": 1, "skipped": [], "failed": [],
            "copied": [{ "from": late_file, "vpath": "copies", "filepath": landed, "title": "Late Train Verse", "artist": "Boukmanflow", "album": "Borrowed Tapes" }] });
        let walk = serde_json::json!({ "scope": "artist-missing", "artist": { "name": "Boukmanflow" },
            "albums": [{ "name": "Borrowed Tapes", "songs": songs, "stopped": null }], "skippedAlbums": [],
            "songs": songs, "counts": { "total": 1, "copied": 1, "skipped": 0, "failed": 0 }, "stopped": null,
            "peer": { "id": B, "name": "Stage Peer B" } });
        let missing = copy_job(70, "artist-missing:boukmanflow", Some("artist-missing"), "done", B, walk.clone());
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[missing]);
        // The tile: Album reads in your collection, with your copy of the
        // missing albums; Play your copy plays what that walk put in the
        // library for the album.
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
        app.keep_open(KeepTarget::Tile(index));
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Covered(70));
        let view = app.keep_view().unwrap();
        assert_eq!(view.borrowed, Some(JobScope::ArtistMissing));
        let KeepStage::Job { job, outcome, action } = view.stage else { panic!("{:?}", view.stage) };
        assert!(outcome.kept(), "{outcome:?}");
        assert_eq!((job.scope(), action), (Some(JobScope::Album), Some(JobAction::Play)));
        assert!(starts(&app.keep_again()).is_empty(), "nothing to copy again");
        assert_eq!(app.queue.items.last().map(|q| (q.filepath.as_str(), q.origin.peer)), Some((landed, None)));
        // A gap in that walk's account of the album: Retry copies the album
        // from the tile's row — never the artist copy again.
        let mut gap = walk;
        gap["albums"][0]["songs"]["failed"] = serde_json::json!([{ "from": "peerlib/Boukmanflow/Borrowed Tapes/Corner Store Loop.mp3", "error": "gone" }]);
        gap["albums"][0]["songs"]["total"] = serde_json::json!(2);
        let (mut gapped, looked) = ready_room();
        answer_lookup(&mut gapped, &looked, &[copy_job(70, "artist-missing:boukmanflow", Some("artist-missing"), "done", B, gap)]);
        gapped.keep_open(KeepTarget::Tile(index));
        let view = gapped.keep_view().unwrap();
        let KeepStage::Job { action, .. } = view.stage else { panic!("{:?}", view.stage) };
        assert_eq!(action, Some(JobAction::Retry));
        let started = starts(&gapped.keep_again());
        assert_eq!((started[0].1.clone(), started[0].2), (view.subject.rec.clone(), JobScope::Album));
        assert!(matches!(gapped.keep_view().unwrap().stage, KeepStage::Starting));
        // The row: This song reads in your collection, its landed file;
        // Play your copy plays the user's own file.
        app.keep_close();
        open_late(&mut app);
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Covered(70));
        let KeepStage::Job { outcome, action, .. } = app.keep_view().unwrap().stage else { panic!("not the copy") };
        assert_eq!((outcome, action), (JobOutcome::Copied { filepath: landed.into(), vpath: Some("copies".into()) }, Some(JobAction::Play)));
        app.keep_again();
        assert_eq!(app.queue.items.last().map(|q| (q.filepath.as_str(), q.origin.peer)), Some((landed, None)));
        // A song its lists do not name: the choice, Add song.
        app.keep_close();
        let corner = row_at(&app, "Corner Store Loop");
        app.keep_open(KeepTarget::Row { group: corner.0, row: corner.1 });
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Song), .. }));
        // Stage Peer C's Borrowed Tapes: Stage Peer B's copy is not its own.
        app.keep_close();
        let theirs = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == C).unwrap();
        app.keep_open(KeepTarget::Tile(theirs));
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Album), other: None });
        // The album's own copy arriving live takes the covered choice over.
        app.keep_close();
        app.keep_open(KeepTarget::Tile(index));
        let own = copy_job(71, "album:boukmanflow|borrowed tapes", Some("album"), "queued", B, serde_json::Value::Null);
        let generation = app.session_gen();
        app.apply_event(Event::Jobs { seq: job_asks(&effects)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![own], runner: None })) });
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Following(71));
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Job { outcome: JobOutcome::Queued, .. }));
    }

    #[test]
    fn a_song_copied_from_another_server_says_whose_and_a_borrowed_outcome_whose_copy_spoke() {
        use crate::api::types::JobOutcome;
        let late_file = "peerlib/Boukmanflow/Borrowed Tapes/Late Train Verse.mp3";
        let landed = "copies/Boukmanflow/Borrowed Tapes/Late Train Verse.mp3";
        let song = |id: i64, peer: i64| copy_job(id, "text:late train verse", None, "done", peer, serde_json::json!({ "copied": { "vpath": "copies", "filepath": landed } }));
        let open = |jobs: &[PluginJob]| {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, jobs);
            open_late(&mut app);
            app.keep_view().unwrap()
        };
        // The song job came from Stage Peer C; the window is Stage Peer B's row.
        let view = open(&[song(80, C)]);
        assert!(matches!(view.stage, KeepStage::Job { outcome: JobOutcome::Copied { .. }, .. }), "{:?}", view.stage);
        assert_eq!((view.copied_from.as_deref(), view.borrowed), (Some("Stage Peer C"), None));
        // Its own server's: nothing more to say.
        let view = open(&[song(81, B)]);
        assert_eq!((view.copied_from, view.borrowed), (None, None));
        // A song kept by this server's album copy: with your album copy.
        let walked = |scope: &str, id: i64| {
            let songs = serde_json::json!({ "total": 1, "skipped": [], "failed": [], "copied": [{ "from": late_file, "vpath": "copies", "filepath": landed }] });
            let result = if scope == "album" {
                serde_json::json!({ "scope": "album", "songs": songs, "stopped": null, "peer": { "id": B } })
            } else {
                serde_json::json!({ "scope": scope, "albums": [{ "name": "Borrowed Tapes", "songs": songs, "stopped": null }], "skippedAlbums": [],
                    "songs": songs, "stopped": null, "peer": { "id": B } })
            };
            copy_job(id, &format!("{scope}:boukmanflow"), Some(scope), "done", B, result)
        };
        let mut album = walked("album", 82);
        album.key = Some("album:boukmanflow|borrowed tapes".into());
        let view = open(&[album]);
        assert!(matches!(view.stage, KeepStage::Job { outcome: JobOutcome::Copied { .. }, .. }), "{:?}", view.stage);
        assert_eq!((view.copied_from, view.borrowed), (None, Some(JobScope::Album)));
        // …or by every album by the artist: that copy's scope.
        let view = open(&[walked("artist", 83)]);
        assert_eq!(view.borrowed, Some(JobScope::Artist));
        // The choice, where nothing speaks for it: nothing borrowed.
        let view = open(&[]);
        assert!(matches!(view.stage, KeepStage::Choose { .. }));
        assert_eq!((view.copied_from, view.borrowed), (None, None));
    }

    #[test]
    fn choose_again_brings_the_choice_back_where_it_stood_and_reads_the_place_now() {
        let (mut app, effects) = ready_room();
        let kept = copy_job(90, "text:late train verse", None, "done", B, serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/old/Boukmanflow/Borrowed Tapes/02.mp3" } }));
        answer_lookup(&mut app, &effects, &[kept]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "old".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]), "where it landed");
        assert!(app.keep_view().unwrap().choose_again());
        app.keep_choose_again();
        let view = app.keep_view().unwrap();
        assert_eq!((view.choice, &view.stage), (KeepChoice::Song, &KeepStage::Choose { verb: Some(KeepVerb::Song), other: None }));
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]), "the account's place now");
        app.keep_pick(KeepChoice::Album);
        assert_eq!(starts(&app.keep_start())[0].2, JobScope::Album, "any choice, added from there");
        // Where its word does not stand, `c` does nothing: after a cancel
        // (Add again is its way back), after a refusal, while a copy runs.
        let mut refused = copy_job(91, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        refused.error = Some("Stage Peer B does not allow copies with this server's key".into());
        for job in [
            copy_job(92, "text:late train verse", None, "cancelled", B, serde_json::Value::Null),
            refused,
            copy_job(93, "text:late train verse", None, "running", B, serde_json::Value::Null),
        ] {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, std::slice::from_ref(&job));
            open_late(&mut app);
            assert!(!app.keep_view().unwrap().choose_again());
            app.keep_choose_again();
            assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Following(job.id));
        }
        // A compilation's tile offers one choice: nothing to choose again.
        let (mut app, effects) = ready_room();
        let comp = copy_job(94, "album:various artists|mixtape vol 1", Some("album"), "failed", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[comp]);
        let index = app.taste.peer_albums().iter().position(|a| a.album == "Mixtape Vol 1").unwrap();
        app.keep_open(KeepTarget::Tile(index));
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Job { .. }));
        assert!(!app.keep_view().unwrap().choose_again());
    }

    #[test]
    fn play_your_copy_after_an_album_queues_its_songs_in_album_order() {
        use crate::api::types::JobAction;
        let file = |title: &str| format!("peerlib/Boukmanflow/Borrowed Tapes/{title}.mp3");
        let mine = |title: &str| format!("copies/Boukmanflow/Borrowed Tapes/{title}.mp3");
        let owned = "music/Boukmanflow/Borrowed Tapes/Corner Store Loop.mp3".to_string();
        let copied = |title: &str| serde_json::json!({ "from": file(title), "vpath": "copies", "filepath": mine(title), "title": title, "artist": "Boukmanflow", "album": "Borrowed Tapes" });
        // Copied out of the album's order, one song already yours.
        let result = serde_json::json!({ "scope": "album", "stopped": null,
            "songs": { "total": 3, "copied": [copied("Rooftop Cypher"), copied("Late Train Verse")],
                "skipped": [{ "from": file("Corner Store Loop"), "why": "owned", "at": owned }], "failed": [] },
            "counts": { "total": 3, "copied": 2, "skipped": 1, "failed": 0 } });
        let album = copy_job(95, "album:boukmanflow|borrowed tapes", Some("album"), "done", B, result);
        let open = |app: &mut App, listing: Option<Vec<KeepSong>>| {
            let index = app.taste.peer_albums().iter().position(|a| a.album == "Borrowed Tapes" && a.peer == B).unwrap();
            let opened = app.keep_open(KeepTarget::Tile(index));
            let seq = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).unwrap();
            let generation = app.session_gen();
            app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: listing, ..KeepFacts::default() }) });
        };
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, std::slice::from_ref(&album));
        // Something plays: the album goes in right after it, the first started.
        app.queue.replace(vec![item("music/now.mp3"), item("music/later.mp3")]);
        app.queue.current = Some(0);
        open(&mut app, Some(tapes_songs()));
        let KeepStage::Job { action, .. } = app.keep_view().unwrap().stage else { panic!("not the copy") };
        assert_eq!(action, Some(JobAction::Play));
        let effects = app.keep_again();
        let queued: Vec<String> = app.queue.items.iter().map(|q| q.filepath.clone()).collect();
        assert_eq!(queued, ["music/now.mp3".to_string(), mine("Late Train Verse"), owned.clone(), mine("Rooftop Cypher"), "music/later.mp3".into()]);
        assert_eq!(app.queue.current, Some(1));
        assert!(played_url(&effects).contains("Late%20Train%20Verse") || played_url(&effects).contains("Late Train Verse"), "{effects:?}");
        assert!(app.queue.items[1..4].iter().all(|q| q.origin.peer.is_none()), "the user's own library");
        assert_eq!(app.queue.items[1].metadata.title.as_deref(), Some("Late Train Verse"));
        // Nothing plays and the listing never answered: the result's order.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, std::slice::from_ref(&album));
        open(&mut app, None);
        app.keep_again();
        let queued: Vec<String> = app.queue.items.iter().map(|q| q.filepath.clone()).collect();
        assert_eq!(queued, [mine("Rooftop Cypher"), mine("Late Train Verse"), owned.clone()]);
        assert_eq!(app.queue.current, Some(0));
        // Queued rather than played: appended in the album's order behind
        // what is there, nothing started while something plays; an empty,
        // idle queue starts its first.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, std::slice::from_ref(&album));
        app.queue.replace(vec![item("music/now.mp3")]);
        app.queue.current = Some(0);
        open(&mut app, Some(tapes_songs()));
        let effects = app.keep_play_copy(&album, false);
        let queued: Vec<String> = app.queue.items.iter().map(|q| q.filepath.clone()).collect();
        assert_eq!(queued, ["music/now.mp3".to_string(), mine("Late Train Verse"), owned.clone(), mine("Rooftop Cypher")]);
        assert_eq!(app.queue.current, Some(0), "the playing row plays on");
        assert!(!effects.iter().any(|e| matches!(e, Effect::Audio(AudioCmd::Play { .. }))), "{effects:?}");
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, std::slice::from_ref(&album));
        open(&mut app, Some(tapes_songs()));
        let effects = app.keep_play_copy(&album, false);
        assert_eq!(app.queue.items.len(), 3);
        assert_eq!(app.queue.current, Some(0));
        assert!(played_url(&effects).contains("Late"), "{effects:?}");
        // A result that names no files (counts alone): Close, nothing queued.
        let mut counted = album;
        counted.result = Some(serde_json::json!({ "scope": "album", "stopped": null, "counts": { "total": 3, "copied": 3, "skipped": 0, "failed": 0 } }));
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[counted]);
        open(&mut app, Some(tapes_songs()));
        let KeepStage::Job { action, .. } = app.keep_view().unwrap().stage else { panic!("not the copy") };
        assert_eq!(action, None);
        assert!(app.keep_again().is_empty() && app.queue.items.is_empty());
    }

    #[test]
    fn the_sizes_land_and_only_the_albums_you_dont_have_shows_by_name() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let late = row_at(&app, "Late Train Verse");
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let view = app.keep_view().unwrap();
        assert_eq!(view.choices[1].1, ChoiceSize::Album { songs: Fact::Asking }, "DIM … until the sizes land");
        assert_eq!(view.choices[0].1, ChoiceSize::Song { seconds: Some(8.4), format: Some("mp3".into()) });
        assert_eq!(view.missing, None, "the checkbox waits for the sizes");
        let seq = opened
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq),
                _ => None,
            })
            .unwrap();
        let row = |name: &str, artist: Option<&str>| crate::api::types::ArtistAlbumRow {
            name: Some(name.into()),
            album_artist: artist.map(str::to_string),
            ..Default::default()
        };
        let facts = KeepFacts {
            album_songs: Some(tapes_songs()),
            peer_albums: Some(vec![crate::api::types::ArtistAlbumRow { year_min: Some(2017), ..row("Borrowed Tapes", Some("Boukmanflow")) }]),
            local_albums: Some(vec![row("One", None), row("Two", None), row("Three", None)]),
            ..Default::default()
        };
        let generation = app.session_gen();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(facts) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.choices[1].1, ChoiceSize::Album { songs: Fact::Known(3) });
        assert_eq!(view.choices[2].1, ChoiceSize::Artist { albums: Fact::Known(1), have: Fact::Known(3) });
        assert_eq!(view.missing, Some((true, 1)), "one of theirs missing by name, three of the artist's here: ticked from the start");
        app.keep_set_missing(true);
        let view = app.keep_view().unwrap();
        assert_eq!((view.choice, view.scope, view.missing), (KeepChoice::Artist, JobScope::ArtistMissing, Some((true, 1))));
        assert!(matches!(view.stage, KeepStage::Choose { verb: Some(KeepVerb::Missing(1)), .. }));
        // The one album it would take is named where it lands (clause 105).
        let landing = view.landing.as_ref().map(|l| (l.crumbs(), l.per_album));
        assert_eq!(landing, Some((vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()], false)));
        assert_eq!(view.one_missing, Some(("Borrowed Tapes".into(), Some(2017))), "its year from the listing");
        assert_eq!(starts(&app.keep_start())[0].2, JobScope::ArtistMissing);
        // Hidden until the sizes land: nothing to tick, and the tick it keeps
        // counts for nothing — the song's own scope.
        app.keep_close();
        app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        app.keep_set_missing(true);
        let view = app.keep_view().unwrap();
        assert_eq!((view.missing, view.choice, view.scope), (None, KeepChoice::Song, JobScope::Song), "hidden until the sizes land: nothing to tick");
        // Everything of theirs here by name: no checkbox.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let seq = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).unwrap();
        let facts = KeepFacts { album_songs: Some(tapes_songs()), peer_albums: Some(vec![row("Borrowed Tapes", Some("Boukmanflow"))]), local_albums: Some(vec![row("borrowed  TAPES", None)]), ..Default::default() };
        let generation = app.session_gen();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(facts.clone()) });
        assert_eq!(app.keep_view().unwrap().missing, None);
        // An only-missing copy of this server that still wants the user (it
        // failed) keeps the box offered — once the sizes land, never while
        // they are asked; nothing missing by name, it has no count to say.
        let (mut app, effects) = ready_room();
        let failed = copy_job(80, "artist-missing:boukmanflow", Some("artist-missing"), "failed", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[failed]);
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        assert_eq!(app.keep_view().unwrap().missing, None, "the sizes asked: hidden, a copy held or not");
        app.keep_set_missing(true);
        assert_eq!(app.keep_view().unwrap().choice, KeepChoice::Song, "hidden: the box moves nothing");
        let seq = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).unwrap();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(facts) });
        assert_eq!(app.keep_view().unwrap().missing, Some((true, 0)));
        app.keep_set_missing(true);
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Missing(0)), .. }));
        // A stale facts answer (an older open) fills nothing.
        app.apply_event(Event::KeepFacts { seq: seq + 99, generation, facts: Box::new(KeepFacts::default()) });
        assert_eq!(app.keep_view().unwrap().choices[1].1, ChoiceSize::Album { songs: Fact::Known(3) });
    }

    #[test]
    fn the_poll_runs_only_while_a_copy_is_live_and_shown_and_backs_off() {
        let (mut app, effects) = ready_room();
        let first = job_asks(&effects)[0];
        let generation = app.session_gen();
        let now = crate::clock::Instant::now();
        let live = copy_job(60, "text:late train verse", None, "running", B, serde_json::Value::Null);
        app.apply_event(Event::Jobs { seq: first, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![live.clone()], runner: None })) });
        // Away from the room: never.
        assert!(job_asks(&app.tick_at(now + std::time::Duration::from_secs(30))).is_empty());
        // In the room: every 4 s while live.
        app.keep_watch(KeepWatch::Room);
        let asked = app.tick_at(now + std::time::Duration::from_secs(5));
        assert_eq!(job_asks(&asked).len(), 1);
        assert!(job_asks(&app.tick_at(now + std::time::Duration::from_secs(6))).is_empty(), "one ask in flight");
        let seq = job_asks(&asked)[0];
        // A failure backs off: 8 s, then 16 s.
        app.apply_event(Event::Jobs { seq, generation, answer: Err(PluginFailure::Unreachable("down".into())) });
        let at = now + std::time::Duration::from_secs(5);
        assert_eq!(app.keep_next_try(at), Some(std::time::Duration::from_secs(8)));
        assert!(job_asks(&app.tick_at(at + std::time::Duration::from_secs(7))).is_empty());
        let asked = app.tick_at(at + std::time::Duration::from_secs(8));
        let seq = job_asks(&asked)[0];
        // A modal open: 1.5 s; it answers, the failures are forgiven.
        app.keep_watch(KeepWatch::Modal);
        app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![live.clone()], runner: None })) });
        assert_eq!(app.keep_next_try(at), None);
        let t = at + std::time::Duration::from_secs(8);
        assert!(job_asks(&app.tick_at(t + std::time::Duration::from_millis(1400))).is_empty());
        let asked = app.tick_at(t + std::time::Duration::from_millis(1500));
        let seq = job_asks(&asked)[0];
        // It finished: news for the status line, the rows looked up again — and the poll stops.
        let mut done = live;
        done.state = crate::api::types::JobState::Done;
        done.result = Some(serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/x.mp3" } }));
        let landed = app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
        assert_eq!(lookups(&landed).len(), 1, "after a job ends");
        let news = app.keep_take_news();
        assert_eq!(news.iter().map(|j| j.id).collect::<Vec<_>>(), vec![60]);
        assert!(app.keep_take_news().is_empty(), "said once");
        assert!(job_asks(&app.tick_at(t + std::time::Duration::from_secs(60))).is_empty(), "nothing live: no poll");
        assert!(crate::tui::app::keep::keep_backoff(crate::tui::app::keep::KEEP_POLL_ROOM, 9) == KEEP_POLL_MAX);
    }

    #[test]
    fn a_page_load_is_not_news_and_a_cancel_that_lost_the_race_says_so() {
        let (mut app, effects) = ready_room();
        let first = job_asks(&effects)[0];
        let generation = app.session_gen();
        let done = copy_job(70, "text:late train verse", None, "done", B, serde_json::Value::Null);
        app.apply_event(Event::Jobs { seq: first, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
        assert!(app.keep_take_news().is_empty(), "only a job seen live and now finished is news");
        // A cancel: out once; a 409 is the server's word it had already finished.
        let live = copy_job(71, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, serde_json::Value::Null);
        app.keep.book.jobs.insert(71, live);
        let cancel = app.keep_cancel_job(71);
        assert!(matches!(cancel.as_slice(), [Effect::Api(ApiCmd::JobCancel { id: 71, .. })]), "{cancel:?}");
        assert!(app.keep_cancel_job(71).is_empty(), "one cancel at a time");
        assert!(app.copies_rows().iter().any(|r| r.job.id == 71 && r.cancelling));
        let landed = app.apply_event(Event::JobCancelled { generation, id: 71, answer: Ok(CancelAnswer::AlreadyFinished) });
        assert_eq!(app.keep_take_note(), Some(KeepNote::TooLate { title: Some("Borrowed Tapes".into()) }));
        assert_eq!(job_asks(&landed).len(), 1, "the list is asked again for the outcome");
        // A cancel that took: the job as it now stands.
        let mut stopping = copy_job(72, "text:corner store loop", None, "running", B, serde_json::Value::Null);
        app.keep.book.jobs.insert(72, stopping.clone());
        app.keep_cancel_job(72);
        stopping.cancel_requested = true;
        app.apply_event(Event::JobCancelled { generation, id: 72, answer: Ok(CancelAnswer::Cancelled(Box::new(JobCancelled { job: Some(stopping), outcome: Some("requested".into()) }))) });
        let row = app.copies_rows().into_iter().find(|r| r.job.id == 72).unwrap();
        assert!(row.job.stopping() && row.action.is_none(), "stopping: no button");
    }

    #[test]
    fn the_copies_list_orders_supersedes_titles_and_lights_the_indicator() {
        let (mut app, effects) = ready_room();
        let first = job_asks(&effects)[0];
        let generation = app.session_gen();
        assert_eq!(app.keep_indicator(), None, "nothing live or failed: hidden");
        let mut artist = copy_job(5, "artist-missing:boukmanflow", Some("artist-missing"), "queued", B, serde_json::Value::Null);
        artist.recommendation["artist"] = serde_json::json!("Color Out");
        let jobs = vec![
            copy_job(9, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, serde_json::Value::Null),
            artist,
            copy_job(6, "text:rooftop cypher", None, "queued", C, serde_json::Value::Null),
            copy_job(8, "text:static lullaby", None, "failed", C, serde_json::Value::Null),
            copy_job(7, "text:northern signal", None, "done", B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } })),
            // A retried failure: the newer job of the same key and server supersedes it.
            copy_job(3, "text:northern signal", None, "failed", B, serde_json::Value::Null),
            // The same album from the other server is its own row.
            copy_job(2, "album:boukmanflow|borrowed tapes", Some("album"), "done", C, serde_json::json!({ "counts": { "total": 1, "copied": 1, "skipped": 0, "failed": 0 } })),
        ];
        app.apply_event(Event::Jobs { seq: first, generation, answer: Ok(Box::new(PluginJobList { jobs, runner: None })) });
        let rows = app.copies_rows();
        assert_eq!(rows.iter().map(|r| r.job.id).collect::<Vec<_>>(), vec![9, 5, 6, 8, 7, 2], "running, waiting in slot order, GOLD, finished");
        assert_eq!(rows[0].title, CopyTitle::Album("Borrowed Tapes".into()));
        assert_eq!(rows[1].title, CopyTitle::Artist { artist: "Color Out".into(), missing_only: true });
        assert_eq!(rows[2].title, CopyTitle::Song("Late Train Verse".into()));
        assert_eq!((rows[2].from.as_deref(), rows[5].from.as_deref()), (Some("Stage Peer C"), Some("Stage Peer C")));
        assert_eq!(app.keep_indicator(), Some(JobsIndicator { live: true, failed: true }));
        assert!(app.copies_clearable());
        // Opening the Copies modal asks the list now — one ask at a time.
        let opened = app.copies_open();
        assert_eq!(job_asks(&opened).len(), 1);
        assert!(app.copies_open().is_empty(), "one ask at a time");
        let generation = app.session_gen();
        app.apply_event(Event::Jobs { seq: job_asks(&opened)[0], generation, answer: Err(PluginFailure::Unreachable("down".into())) });
        assert!(app.keep.book.failed.is_some() && app.copies_rows().len() == 6, "a failed refresh keeps the rows");
        // Clear finished: what went leaves, the list and the rows are asked again.
        let clear = app.copies_clear();
        assert!(matches!(clear.as_slice(), [Effect::Api(ApiCmd::JobsClear { .. })]));
        let landed = app.apply_event(Event::JobsCleared { generation, answer: Ok(4) });
        assert_eq!(app.copies_rows().iter().map(|r| r.job.id).collect::<Vec<_>>(), vec![9, 5, 6]);
        assert_eq!((job_asks(&landed).len(), lookups(&landed).len()), (1, 1));
        assert_eq!(app.keep_indicator(), Some(JobsIndicator { live: true, failed: false }));
        // The gate closed: no indicator, whatever runs.
        app.capabilities.uploads = false;
        assert_eq!(app.keep_indicator(), None);
    }

    #[test]
    fn a_copies_retry_starts_the_same_copy_and_a_refusal_is_a_note() {
        let (mut app, effects) = ready_room();
        let first = job_asks(&effects)[0];
        let generation = app.session_gen();
        let stopped = copy_job(12, "album:boukmanflow|borrowed tapes", Some("album"), "done", B,
            serde_json::json!({ "scope": "album", "counts": { "total": 3, "copied": 1, "skipped": 0, "failed": 2 }, "stopped": "quota" }));
        let refused = copy_job(13, "text:rooftop cypher", None, "failed", C, serde_json::Value::Null);
        let mut refused = refused;
        refused.error = Some("Stage Peer C does not allow copies with this server's key".into());
        app.apply_event(Event::Jobs { seq: first, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![stopped.clone(), refused], runner: None })) });
        assert!(app.copies_act(13).is_empty(), "no Retry after a refusal");
        let effects = app.copies_act(12);
        let started = starts(&effects);
        assert_eq!((started[0].1.clone(), started[0].2), (stopped.recommendation, JobScope::Album), "the same copy: it takes only the gaps");
        land_start(&mut app, &effects, Err(PluginFailure::Refused { status: 429, words: "you have 20 jobs queued or running".into() }));
        assert_eq!(app.keep_take_note(), Some(KeepNote::StartFailed(PluginFailure::Refused { status: 429, words: "you have 20 jobs queued or running".into() })));
        // A peer that is no longer paired: the room is asked again instead.
        let mut unpaired = copy_job(14, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        unpaired.error = Some("this server is no longer paired with that peer".into());
        app.keep.book.jobs.insert(14, unpaired);
        let effects = app.copies_act(14);
        assert!(starts(&effects).is_empty());
        assert_eq!(taste_ask(&effects, TastePart::Main).0 > 0, true, "{effects:?}");
    }

    #[test]
    fn open_elsewhere_asks_on_open_and_keeps_https_links_only() {
        let (mut app, _) = ready_room();
        let late = row_at(&app, "Late Train Verse");
        let effects = app.links_open(KeepTarget::Row { group: late.0, row: late.1 });
        let (seq, plugin, rec) = effects
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::PluginLinks { seq, plugin, rec, .. }) => Some((*seq, plugin.clone(), (**rec).clone())),
                _ => None,
            })
            .expect("asked on open");
        assert_eq!(plugin, "links");
        assert_eq!(rec, app.taste.peer_row(late.0, late.1).unwrap().1.raw);
        assert_eq!(app.keep.links.as_ref().unwrap().status, LinksStatus::Asking);
        let link = PluginLink { id: "deezer".into(), label: "Deezer".into(), url: "https://www.deezer.com/search/x".into(), kind: "search".into() };
        let generation = app.session_gen();
        app.apply_event(Event::PluginLinks { seq, generation, answer: Ok(vec![link.clone()]) });
        assert_eq!(app.keep.links.as_ref().unwrap().status, LinksStatus::Ready(vec![link]));
        app.links_close();
        assert!(app.keep.links.is_none());
        // Without a links plug-in: nothing asked.
        let (mut bare, _) = keep_room(
            serde_json::from_value(serde_json::json!({ "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["song"] }], "jobs": { "allowed": true } })).unwrap(),
            Some("copies"),
        );
        assert!(bare.links_open(KeepTarget::Row { group: late.0, row: late.1 }).is_empty());
    }

    // ── Where copies land (clauses 105, 142–148) ──────────────────────────

    fn place(vpath: &str, base: &str, layout: &str, source: &str) -> crate::api::types::CollectionDestination {
        crate::api::types::CollectionDestination {
            vpath: vpath.into(),
            base: base.into(),
            layout: layout.into(),
            source: Some(source.into()),
        }
    }

    fn view_of(destination: Option<crate::api::types::CollectionDestination>) -> CollectionDestinationView {
        CollectionDestinationView {
            destination,
            libraries: serde_json::from_value(serde_json::json!([{ "vpath": "music", "template": "{{ARTIST}}/{{YEAR}} - {{ALBUM}}" }, { "vpath": "copies" }])).unwrap(),
            default_layout: Some("{{ALBUMARTIST}}/{{ALBUM}}".into()),
            ..CollectionDestinationView::default()
        }
    }

    fn reads(effects: &[Effect]) -> Vec<u64> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::DestinationRead { seq, .. }) => Some(*seq),
                _ => None,
            })
            .collect()
    }

    fn start_places(effects: &[Effect]) -> Vec<Option<Option<crate::api::types::CollectionDestination>>> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::JobStart { destination, .. }) => Some(destination.clone()),
                _ => None,
            })
            .collect()
    }

    fn landing_of(app: &App) -> Option<Vec<String>> {
        app.keep_view().unwrap().landing.map(|l| l.crumbs())
    }

    #[test]
    fn every_keep_a_copy_reads_its_destination_again_and_a_failed_read_keeps_what_is_drawn() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let late = row_at(&app, "Late Train Verse");
        let generation = app.session_gen();
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let first = reads(&opened);
        assert_eq!(first.len(), 1, "read with the open: {opened:?}");
        // The last place known draws meanwhile; the answer replaces it.
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        let saved = place("copies", "from-peers", "{{ALBUMARTIST}}/{{ALBUM}}", "user");
        app.apply_event(Event::DestinationRead { seq: first[0], generation, answer: Ok(Box::new(view_of(Some(saved.clone())))) });
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "from-peers".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        assert_eq!(app.keep_view().unwrap().destination.and_then(|d| d.source).as_deref(), Some("user"));
        // Closed and opened again: asked again, never once per visit.
        app.keep_close();
        let again = reads(&app.keep_open(KeepTarget::Row { group: late.0, row: late.1 }));
        assert_eq!(again.len(), 1);
        // A read that fails keeps what is drawn; an older one fills nothing.
        app.apply_event(Event::DestinationRead { seq: again[0], generation, answer: Err(PluginFailure::Unreachable("down".into())) });
        assert_eq!(app.keep_destination(), Some(&saved));
        app.apply_event(Event::DestinationRead { seq: first[0], generation, answer: Ok(Box::new(view_of(None))) });
        assert_eq!(app.keep_destination(), Some(&saved), "a read since replaced fills nothing");
        // A read that finds nowhere: the upload right's plain line, the gate closed.
        app.keep_close();
        let last = reads(&app.keep_open(KeepTarget::Row { group: late.0, row: late.1 }))[0];
        app.apply_event(Event::DestinationRead { seq: last, generation, answer: Ok(Box::new(view_of(None))) });
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Off(OffWhy::Uploads));
        assert!(!app.keep_gate() && app.keep_start().is_empty());
    }

    #[test]
    fn a_start_sends_the_place_shown_and_a_changed_one_is_refused_and_read_again() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        let shown = app.keep_destination().cloned();
        let effects = app.keep_start();
        assert_eq!(start_places(&effects), vec![Some(shown.clone())], "the place LANDS IN drew");
        // Starting: LANDS IN reads the place the start sent.
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        // 409 destination_changed: nothing started, LANDS IN from the answer at once, read again.
        let music = place("music", "", "{{ARTIST}}/{{YEAR}} - {{ALBUM}}", "default");
        let landed = land_start(&mut app, &effects, Err(PluginFailure::DestinationChanged(Some(Some(music.clone())))));
        assert_eq!(reads(&landed).len(), 1, "{landed:?}");
        let view = app.keep_view().unwrap();
        assert!(matches!(view.stage, KeepStage::Refused { failure: PluginFailure::DestinationChanged(_), verb: Some(KeepVerb::Song) }));
        assert_eq!(view.landing.map(|l| l.crumbs()), Some(vec!["music".into(), "Boukmanflow".into(), "2019 - Borrowed Tapes".into()]));
        assert!(app.keep.book.jobs.is_empty(), "no job");
        // Add again sends the place now drawn.
        let effects = app.keep_start();
        assert_eq!(start_places(&effects), vec![Some(Some(music))]);
        // A 409 that names no place this client reads: what is drawn stays,
        // the GOLD line stands and the view is read again — never Nowhere.
        let landed = land_start(&mut app, &effects, Err(PluginFailure::DestinationChanged(None)));
        assert_eq!(reads(&landed).len(), 1);
        let view = app.keep_view().unwrap();
        assert!(matches!(view.stage, KeepStage::Refused { failure: PluginFailure::DestinationChanged(None), verb: Some(KeepVerb::Song) }));
        assert_eq!(view.landing.map(|l| l.crumbs()), Some(vec!["music".into(), "Boukmanflow".into(), "2019 - Borrowed Tapes".into()]));
        assert!(app.keep_gate(), "the gate stays open");
        // A 409 that says nowhere: the upload right's plain line.
        let effects = app.keep_start();
        land_start(&mut app, &effects, Err(PluginFailure::DestinationChanged(Some(None))));
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Off(OffWhy::Uploads));
        // Another account's live copy is a 409 of its own words: the choice stays.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        let effects = app.keep_start();
        let theirs = PluginFailure::Refused { status: 409, words: "someone else on this server is already getting this — try again in a moment".into() };
        assert!(reads(&land_start(&mut app, &effects, Err(theirs.clone()))).is_empty(), "nothing to read again");
        assert_eq!(app.keep_view().unwrap().stage, KeepStage::Refused { failure: theirs, verb: Some(KeepVerb::Song) });
    }

    #[test]
    fn a_right_gone_is_one_plain_line_by_the_first_part_of_the_gate_that_no_longer_holds() {
        let started = || {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, &[]);
            open_late(&mut app);
            let effects = app.keep_start();
            (app, effects)
        };
        let gate = |app: &mut App, listed: DiscoveryPluginsResponse, dest: Option<&str>| {
            let generation = app.session_gen();
            let destination = listed.copies(JobScope::Song).then(|| Ok(Box::new(destination(dest))));
            app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(listed)), destination });
        };
        let stage = |app: &App| app.keep_view().unwrap().stage;
        // A 403 naming uploading: the upload right — and the gate asked again.
        let (mut app, effects) = started();
        let landed = land_start(&mut app, &effects, Err(PluginFailure::Refused { status: 403, words: "Uploading Disabled".into() }));
        assert_eq!(gate_asks(&landed), 1, "{landed:?}");
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Uploads));
        assert_eq!(landing_of(&app), None, "no place: nothing will land");
        app.keep_pick(KeepChoice::Album);
        assert_eq!(app.keep_view().unwrap().choice, KeepChoice::Song, "no choice left to edit");
        assert!(app.keep_start().is_empty());
        // The gate's answer naming nowhere now: every way in leaves the room.
        gate(&mut app, listing(true), None);
        assert!(!app.keep_gate());
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Uploads));
        // Any other 403: the right to start copies — kept whatever the gate
        // says after it, unless a part of the gate went too.
        let (mut app, effects) = started();
        assert_eq!(gate_asks(&land_start(&mut app, &effects, Err(PluginFailure::Refused { status: 403, words: "Forbidden".into() }))), 1);
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Jobs));
        gate(&mut app, listing(true), Some("copies"));
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Jobs), "a 403 is a right gone, whatever the gate holds");
        let no_copy: DiscoveryPluginsResponse = serde_json::from_value(serde_json::json!({
            "plugins": [{ "name": "links", "capabilities": ["links"], "scopes": ["song"] }], "jobs": { "allowed": true } })).unwrap();
        gate(&mut app, no_copy.clone(), None);
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Plugin), "the first part that no longer holds");
        // A 404: the server's words in GOLD, the gate asked again — Off once
        // it says the plug-in went.
        let (mut app, effects) = started();
        let gone = PluginFailure::Refused { status: 404, words: "Not Found".into() };
        assert_eq!(gate_asks(&land_start(&mut app, &effects, Err(gone.clone()))), 1);
        assert_eq!(stage(&app), KeepStage::Refused { failure: gone.clone(), verb: Some(KeepVerb::Song) });
        gate(&mut app, listing(true), Some("copies"));
        assert_eq!(stage(&app), KeepStage::Refused { failure: gone, verb: Some(KeepVerb::Song) }, "a gate that holds: the words stay");
        gate(&mut app, no_copy, None);
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Plugin));
        assert!(!app.keep_gate());
        // A gate asked again while choosing: jobs no longer allowed.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        assert_eq!(gate_asks(&app.keep_ask_gate()), 1);
        gate(&mut app, listing(false), Some("copies"));
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Jobs));
        // The chosen scope no longer run: Off for that choice.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        app.keep_ask_gate();
        let songs_only: DiscoveryPluginsResponse = serde_json::from_value(serde_json::json!({
            "plugins": [{ "name": "federation-copy", "capabilities": ["acquire"], "scopes": ["song"] }], "jobs": { "allowed": true } })).unwrap();
        gate(&mut app, songs_only, Some("copies"));
        assert_eq!(stage(&app), KeepStage::Choose { verb: Some(KeepVerb::Song), other: None }, "the song still copies");
        app.keep_pick(KeepChoice::Album);
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Plugin));
        // The upload right gone (a new ping): the upload right's line.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        app.capabilities.uploads = false;
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Uploads));
        // Both rights gone: the first part that no longer holds, uploads.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        app.keep_ask_gate();
        gate(&mut app, listing(false), Some("copies"));
        app.capabilities.uploads = false;
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Uploads));
        // A re-ask that fails outright lists nothing: the plug-in's line (a
        // failed listing closes every way in) — after a 404's words too.
        let (mut app, effects) = started();
        land_start(&mut app, &effects, Err(PluginFailure::Refused { status: 404, words: "Not Found".into() }));
        let generation = app.session_gen();
        app.apply_event(Event::KeepGate { generation, plugins: Err(PluginFailure::Unreachable("down".into())), destination: None });
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Plugin));
        // A copy that stands keeps showing it — a live one, and an ended
        // one whose primary plays or closes.
        let (mut app, effects) = ready_room();
        let kept = copy_job(96, "text:late train verse", None, "done", B, serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/x.mp3" } }));
        answer_lookup(&mut app, &effects, &[kept]);
        open_late(&mut app);
        app.capabilities.uploads = false;
        assert!(matches!(stage(&app), KeepStage::Job { .. }));
        let (mut app, effects) = ready_room();
        let running = copy_job(95, "text:late train verse", None, "running", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[running]);
        open_late(&mut app);
        app.keep_ask_gate();
        gate(&mut app, listing(false), Some("copies"));
        assert!(matches!(stage(&app), KeepStage::Job { .. }), "a live copy runs on whatever the gate");
        // An ended one whose Retry would start nothing now: the plain line,
        // Close — never a dead Retry.
        let (mut app, effects) = ready_room();
        let failed = copy_job(94, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        answer_lookup(&mut app, &effects, &[failed]);
        open_late(&mut app);
        assert!(matches!(stage(&app), KeepStage::Job { action: Some(crate::api::types::JobAction::Retry), .. }));
        app.keep_ask_gate();
        gate(&mut app, listing(false), Some("copies"));
        assert_eq!(stage(&app), KeepStage::Off(OffWhy::Jobs));
        assert_eq!(landing_of(&app), None);
        assert!(app.keep_again().is_empty());
        // Once the gate holds again, the outcome and its Retry are back.
        app.keep_ask_gate();
        gate(&mut app, listing(true), Some("copies"));
        assert!(matches!(stage(&app), KeepStage::Job { action: Some(crate::api::types::JobAction::Retry), .. }), "{:?}", stage(&app));
        // A start from the Copies list refused 403: its note — and the gate asked again.
        let (mut app, effects) = ready_room();
        let failed = copy_job(97, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        let generation = app.session_gen();
        app.apply_event(Event::Jobs { seq: job_asks(&effects)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![failed], runner: None })) });
        let effects = app.copies_act(97);
        let refusal = PluginFailure::Refused { status: 403, words: "Forbidden".into() };
        assert_eq!(gate_asks(&land_start(&mut app, &effects, Err(refusal.clone()))), 1);
        assert_eq!(app.keep_take_note(), Some(KeepNote::StartFailed(refusal)));
    }

    #[test]
    fn a_copy_reads_its_pinned_place_while_it_runs_and_where_it_landed_once_it_ended() {
        let pinned = |mut job: PluginJob, place: Option<crate::api::types::CollectionDestination>| {
            job.params.destination = Some(place);
            job
        };
        let old = place("copies", "old", "{{ARTIST}}/{{ALBUM}}", "user");
        // Running: the pinned place, whatever the account saved since.
        let (mut app, effects) = ready_room();
        let running = pinned(copy_job(60, "text:late train verse", None, "running", B, serde_json::Value::Null), Some(old.clone()));
        answer_lookup(&mut app, &effects, &[running.clone()]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "old".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        // Pinned to nowhere: no LANDS IN at all.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[pinned(running.clone(), None)]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), None);
        // Ended: where its file landed — never the account's place now.
        let (mut app, effects) = ready_room();
        let done = pinned(copy_job(61, "text:late train verse", None, "done", B,
            serde_json::json!({ "copied": { "vpath": "copies", "filepath": "copies/old/Boukmanflow/Borrowed Tapes/02.mp3" } })), Some(old.clone()));
        answer_lookup(&mut app, &effects, &[done]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "old".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        // Ended with nothing landed: the place it ran with (its result's, else its pin).
        let (mut app, effects) = ready_room();
        let failed = pinned(copy_job(62, "text:late train verse", None, "failed", B, serde_json::Value::Null), Some(old.clone()));
        answer_lookup(&mut app, &effects, &[failed.clone()]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "old".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        // The account's place moved since: Retry lands there, and the modal
        // says so under LANDS IN before the press (the webapp's retryPath) —
        // then sends the place it said, so a stale one is the server's 409.
        let now = app.keep_destination().cloned().expect("the account's place");
        let again = |app: &App| app.keep_view().unwrap().again.map(|l| l.crumbs());
        assert_eq!(again(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        let effects = app.keep_again();
        assert_eq!(start_places(&effects), vec![Some(Some(now.clone()))]);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]), "starting: the place sent");
        // Pinned where the account still is: nothing more to say.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[pinned(failed.clone(), Some(now.clone()))]);
        open_late(&mut app);
        assert_eq!(again(&app), None);
        // A running copy has no Retry to speak for.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[running.clone()]);
        open_late(&mut app);
        assert_eq!(again(&app), None);
        // A job from before the pin with nothing known of where it ran: LANDS
        // IN stays hidden — an ended copy never reads the account's place
        // now — and the retry's place is said instead.
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[copy_job(63, "text:late train verse", None, "failed", B, serde_json::Value::Null)]);
        open_late(&mut app);
        assert_eq!(landing_of(&app), None, "an ended copy never reads the account's place now");
        assert_eq!(again(&app), Some(vec!["copies".into(), "Boukmanflow".into(), "Borrowed Tapes".into()]));
        assert_eq!(start_places(&app.keep_again()), vec![Some(Some(now))]);
    }

    #[test]
    fn a_file_in_the_way_offers_retry_only_once_the_place_moved() {
        use crate::api::types::JobAction;
        // Skipped where the account's place still is: Retry would meet the
        // same file, so the window offers Close — and the Copies list nothing.
        let here = place("copies", "", "{{ALBUMARTIST}}/{{ALBUM}}", "default");
        let mut exists = copy_job(98, "text:late train verse", None, "done", B,
            serde_json::json!({ "skipped": "exists", "filepath": "copies/Boukmanflow/Borrowed Tapes/Late Train Verse.mp3" }));
        exists.params.destination = Some(Some(here));
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[exists]);
        open_late(&mut app);
        let action = |app: &App| match app.keep_view().unwrap().stage {
            KeepStage::Job { action, .. } => action,
            other => panic!("{other:?}"),
        };
        assert_eq!((action(&app), app.keep_view().unwrap().again), (None, None));
        assert!(app.keep_again().is_empty());
        assert!(app.copies_act(98).is_empty(), "the list's Retry would send the same place");
        // Where files land changed (Save in the picker): "Retry adds to"
        // the new place, and Retry sends it.
        let moved = place("copies", "from-peers", "{{ALBUMARTIST}}/{{ALBUM}}", "user");
        let (_, seq) = app.keep_dest_save(Some(moved.clone()));
        let generation = app.session_gen();
        app.apply_event(Event::DestinationSaved { seq: seq.unwrap(), generation, answer: Ok(Box::new(view_of(Some(moved.clone())))) });
        assert_eq!(action(&app), Some(JobAction::Retry));
        assert_eq!(
            app.keep_view().unwrap().again.map(|l| l.crumbs()),
            Some(vec!["copies".into(), "from-peers".into(), "Boukmanflow".into(), "Borrowed Tapes".into()])
        );
        assert_eq!(start_places(&app.keep_again()), vec![Some(Some(moved))]);
    }

    #[test]
    fn an_album_copy_draws_a_slot_for_each_songs_own_artist_until_its_files_landed() {
        // The 2026-10-22 bug: "copies › From friends › Boukmanflow" for a
        // compilation whose songs the server files under three artists.
        let friends = place("copies", "", "From friends/{{ARTIST}}", "user");
        let slot = Some(vec!["copies".to_string(), "From friends".into(), "‹artist›".into()]);
        let song = |title: &str, artist: &str| KeepSong {
            filepath: format!("peerlib/{artist}/Mixtape Vol 1/{title}.mp3"),
            artist: Some(artist.into()),
            year: Some(2019),
            genre: None,
            ..Default::default()
        };
        let open_mixtape = |jobs: &[PluginJob]| {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, jobs);
            let comp = app.taste.peer_albums().iter().position(|a| a.album == "Mixtape Vol 1").unwrap();
            let opened = app.keep_open(KeepTarget::Tile(comp));
            let generation = app.session_gen();
            app.apply_event(Event::DestinationRead { seq: reads(&opened)[0], generation, answer: Ok(Box::new(view_of(Some(friends.clone())))) });
            let facts = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).unwrap();
            (app, facts)
        };
        let land_songs = |app: &mut App, seq: u64, songs: Vec<KeepSong>| {
            let generation = app.session_gen();
            app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(songs), ..KeepFacts::default() }) });
        };
        // Before the album's listing answers: a compilation's artist is each song's.
        let (mut app, facts) = open_mixtape(&[]);
        assert_eq!(app.keep_view().unwrap().scope, JobScope::Album);
        assert_eq!(landing_of(&app), slot);
        // The listing: two artists, still a slot — named for the note under it.
        land_songs(&mut app, facts, vec![song("Kim Song", "Peer Kim"), song("Lou Song", "Peer Lou")]);
        assert_eq!(landing_of(&app), slot);
        assert_eq!(app.keep_view().unwrap().landing.map(|l| l.slots()), Some(vec![SongTag::Artist]));
        // Starting: the place the start sent, drawn the same.
        let effects = app.keep_start();
        assert_eq!(start_places(&effects), vec![Some(Some(friends.clone()))]);
        assert_eq!(landing_of(&app), slot);
        // Queued and running: its pin, drawn the same.
        let mut job = copy_job(70, "album:various artists|mixtape vol 1", Some("album"), "queued", B, serde_json::Value::Null);
        job.params.destination = Some(Some(friends.clone()));
        land_start(&mut app, &effects, Ok(JobStarted { job, created: true }));
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Job { .. }));
        assert_eq!(landing_of(&app), slot);
        // Every song by one artist: that artist's folder, compilation or not.
        let (mut app, facts) = open_mixtape(&[]);
        land_songs(&mut app, facts, vec![song("Kim Song", "Peer Kim"), song("Kim Two", "Peer Kim")]);
        assert_eq!(landing_of(&app), Some(vec!["copies".into(), "From friends".into(), "Peer Kim".into()]));
        // A failed copy pinned elsewhere: Retry adds to the account's place
        // now, with its slot.
        let old = place("copies", "old", "{{ALBUMARTIST}}/{{ALBUM}}", "user");
        let mut failed = copy_job(71, "album:various artists|mixtape vol 1", Some("album"), "failed", B, serde_json::Value::Null);
        failed.params.destination = Some(Some(old));
        let (app, _) = open_mixtape(&[failed]);
        let view = app.keep_view().unwrap();
        assert_eq!(view.landing.map(|l| l.crumbs()), Some(vec!["copies".into(), "old".into(), "Various Artists".into(), "Mixtape Vol 1".into()]));
        assert_eq!(view.again.map(|l| l.crumbs()), slot);
        // Ended with its files landed: the real folder they share — no slot.
        let landed = serde_json::json!({ "scope": "album", "songs": { "total": 2, "skipped": [], "failed": [], "copied": [
            { "filepath": "copies/From friends/Peer Kim/Kim Song.mp3" }, { "filepath": "copies/From friends/Peer Lou/Lou Song.mp3" }] } });
        let mut done = copy_job(72, "album:various artists|mixtape vol 1", Some("album"), "done", B, landed);
        done.params.destination = Some(Some(friends.clone()));
        let (app, _) = open_mixtape(&[done]);
        let view = app.keep_view().unwrap();
        assert!(matches!(view.stage, KeepStage::Job { .. }), "{:?}", view.stage);
        assert_eq!(view.landing.map(|l| (l.crumbs(), l.slots())), Some((vec!["copies".into(), "From friends".into()], vec![])));
    }

    #[test]
    fn a_copies_list_restart_sends_the_place_the_copy_ran_with() {
        // From the Copies list, which shows no place: the pin; a job from
        // before the pin, the place its result names (2 songs in copies/old,
        // the account now on music: the server says 409, never a quiet
        // landing in music — clause 145); else the account's place.
        let old = place("copies", "old", "{{ARTIST}}/{{ALBUM}}", "user");
        let result = serde_json::json!({ "scope": "album", "destination": { "vpath": "copies", "base": "old", "layout": "{{ARTIST}}/{{ALBUM}}", "source": "user" },
            "songs": { "total": 3, "copied": [{ "filepath": "copies/old/Boukmanflow/Borrowed Tapes/01.mp3" }, { "filepath": "copies/old/Boukmanflow/Borrowed Tapes/02.mp3" }],
                "skipped": [], "failed": [{ "title": "Late Train Verse" }] },
            "counts": { "total": 3, "copied": 2, "skipped": 0, "failed": 1 }, "stopped": null });
        let restart = |job: PluginJob| {
            let (mut app, effects) = ready_room();
            answer_lookup(&mut app, &effects, std::slice::from_ref(&job));
            let generation = app.session_gen();
            let music = place("music", "", "{{ARTIST}}/{{YEAR}} - {{ALBUM}}", "default");
            let seq = reads(&app.keep_dest_read())[0];
            app.apply_event(Event::DestinationRead { seq, generation, answer: Ok(Box::new(view_of(Some(music.clone())))) });
            assert_eq!(app.keep_destination(), Some(&music));
            start_places(&app.copies_act(job.id))
        };
        let pre_pin = copy_job(64, "album:boukmanflow|borrowed tapes", Some("album"), "done", B, result.clone());
        assert_eq!(pre_pin.params.destination, None, "from before the pin");
        assert_eq!(restart(pre_pin), vec![Some(Some(old.clone()))], "its result's place, checked");
        let mut pinned = copy_job(65, "album:boukmanflow|borrowed tapes", Some("album"), "done", B, result);
        pinned.params.destination = Some(Some(place("copies", "elsewhere", "{{ARTIST}}/{{ALBUM}}", "user")));
        assert_eq!(restart(pinned).first().cloned().flatten().flatten().map(|d| d.base), Some("elsewhere".into()), "the pin first");
        let unknown = copy_job(66, "text:late train verse", None, "failed", B, serde_json::Value::Null);
        assert_eq!(restart(unknown).first().cloned().flatten().flatten().map(|d| d.vpath), Some("music".into()), "else the account's place");
    }

    #[test]
    fn a_save_is_one_at_a_time_its_view_replaces_the_gates_and_its_answer_is_taken_once() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        let saved = place("copies", "from-peers", "{{ALBUMARTIST}}/{{ALBUM}}", "user");
        let (effects, sent) = app.keep_dest_save(Some(saved.clone()));
        let (seq, generation) = match effects.as_slice() {
            [Effect::Api(ApiCmd::DestinationSave { seq, generation, destination, .. })] => {
                assert_eq!(destination.as_ref(), Some(&saved));
                (*seq, *generation)
            }
            other => panic!("{other:?}"),
        };
        assert_eq!((sent, app.keep_dest_saving()), (Some(seq), Some(seq)), "the picker keeps its own");
        let refusal = PluginFailure::Refused { status: 400, words: "destination base folder: That path cannot be used.".into() };
        app.apply_event(Event::DestinationSaved { seq, generation, answer: Err(refusal.clone()) });
        assert_eq!(app.keep_dest_saving(), None);
        assert_eq!(app.keep_dest_take_saved(), Some((seq, Err(refusal))));
        assert_eq!(app.keep_dest_take_saved(), None, "taken once");
        assert_ne!(app.keep_destination(), Some(&saved), "a refusal changes nothing");
        // Saved: the answer's view is the gate's — LANDS IN reads it.
        let (effects, _) = app.keep_dest_save(None);
        let Some(Effect::Api(ApiCmd::DestinationSave { seq, destination: None, .. })) = effects.first() else { panic!("{effects:?}") };
        app.apply_event(Event::DestinationSaved { seq: *seq, generation, answer: Ok(Box::new(view_of(Some(saved.clone())))) });
        assert_eq!(app.keep_dest_take_saved(), Some((*seq, Ok(()))));
        assert_eq!(app.keep_destination(), Some(&saved));
        assert_eq!(app.keep_dest_view().map(|v| v.libraries.len()), Some(2));
        // A save sent while one is out (a picker opened again) supersedes
        // it: the first one's refusal is no one's to say, its view still the
        // server's word — and the second's answer is the one taken.
        let first = app.keep_dest_save(Some(saved.clone())).1.unwrap();
        let second = app.keep_dest_save(None).1.unwrap();
        app.apply_event(Event::DestinationSaved { seq: first, generation, answer: Err(PluginFailure::Unreachable("down".into())) });
        assert_eq!((app.keep_dest_take_saved(), app.keep_dest_saving()), (None, Some(second)));
        let back = place("copies", "", "{{ALBUMARTIST}}/{{ALBUM}}", "default");
        app.apply_event(Event::DestinationSaved { seq: second, generation, answer: Ok(Box::new(view_of(Some(back.clone())))) });
        assert_eq!(app.keep_dest_take_saved(), Some((second, Ok(()))));
        assert_eq!(app.keep_destination(), Some(&back));
    }

    #[test]
    fn a_read_sent_before_a_save_never_puts_back_the_place_from_before_it() {
        // A slow server: the open's read is still out when the picker saves,
        // and the save answers first. The read's older view draws nothing,
        // and neither does a gate asked before the save (clause 144).
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        let late = row_at(&app, "Late Train Verse");
        let generation = app.session_gen();
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let read = reads(&opened)[0];
        assert_eq!(gate_asks(&app.keep_ask_gate()), 1, "a new visit asks the gate again");
        let saved = place("copies", "from-peers", "{{ALBUMARTIST}}/{{ALBUM}}", "user");
        let seq = app.keep_dest_save(Some(saved.clone())).1.unwrap();
        app.apply_event(Event::DestinationSaved { seq, generation, answer: Ok(Box::new(view_of(Some(saved.clone())))) });
        assert_eq!(app.keep_destination(), Some(&saved));
        let old = place("copies", "", "{{ARTIST}}/{{ALBUM}}", "default");
        app.apply_event(Event::DestinationRead { seq: read, generation, answer: Ok(Box::new(view_of(Some(old.clone())))) });
        assert_eq!(app.keep_destination(), Some(&saved), "the read from before the save draws nothing");
        app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(listing(true))), destination: Some(Ok(Box::new(view_of(Some(old.clone()))))) });
        assert_eq!(app.keep_destination(), Some(&saved), "nor the gate asked before it");
        assert!(app.keep_gate(), "its listing still lands");
        // The next Add sends the place the save left, never a 409 for it.
        app.keep_close();
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let effects = app.keep_start();
        assert_eq!(start_places(&effects), vec![Some(Some(saved.clone()))]);
        // A read sent after the save is news again: it draws.
        app.apply_event(Event::DestinationRead { seq: reads(&opened)[0], generation, answer: Ok(Box::new(view_of(Some(old.clone())))) });
        assert_eq!(app.keep_destination(), Some(&old));
    }

    #[test]
    fn the_folders_are_asked_once_each_one_at_a_time_and_go_with_the_picker() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        let generation = app.session_gen();
        let asked = app.keep_dest_list("/copies");
        let Some(Effect::Api(ApiCmd::DestinationFolders { seq, path, .. })) = asked.first() else { panic!("{asked:?}") };
        assert_eq!(path, "/copies");
        assert!(app.keep_dest_list("/copies").is_empty(), "once");
        assert!(app.keep_dest_list("/copies/from-peers").is_empty(), "one at a time: it waits");
        assert_eq!(app.keep_dest_folders("/copies"), Some(&crate::tui::app::keep::Folders::Asking));
        let next = app.apply_event(Event::DestinationFolders { seq: *seq, generation, path: "/copies".into(), answer: Ok(vec!["from-peers".into()]) });
        assert_eq!(app.keep_dest_folders("/copies"), Some(&crate::tui::app::keep::Folders::Listed(vec!["from-peers".into()])));
        let Some(Effect::Api(ApiCmd::DestinationFolders { seq, path, .. })) = next.first() else { panic!("the one waiting: {next:?}") };
        assert_eq!(path, "/copies/from-peers");
        app.apply_event(Event::DestinationFolders { seq: *seq, generation, path: path.clone(), answer: Err(PluginFailure::Refused { status: 404, words: "nope".into() }) });
        assert!(matches!(app.keep_dest_folders("/copies/from-peers"), Some(crate::tui::app::keep::Folders::Failed(_))));
        app.keep_dest_forget();
        assert_eq!(app.keep_dest_folders("/copies"), None);
        assert_eq!(app.keep_dest_list("/copies").len(), 1, "asked again once the picker opens again");
    }

    #[test]
    fn a_server_switch_closes_the_window_and_keeps_each_own_servers_state() {
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[copy_job(7, "text:late train verse", None, "running", B, serde_json::Value::Null)]);
        let late = open_late(&mut app);
        assert!(app.keep_row_mark(late.0, late.1).is_some());
        // The room's answer goes: its rows' marks with it; the gate stands.
        app.reset_taste();
        assert!(app.keep_row_mark(late.0, late.1).is_none());
        assert!(app.keep_gate());
        // A switch to another own server: the window closes, the state parks,
        // and that server's — a fresh one — is in front.
        app.session = Session { server: "http://other:3000".into(), ..Default::default() };
        app.shed_server_state();
        assert!(app.keep.gate.plugins.is_none() && app.keep.flow.is_none());
        assert!(!app.keep_gate());
        // Back: its gate, its jobs, as it left them.
        app.session = Session { server: "http://host:3000".into(), token: Some("tok".into()), ..Default::default() };
        app.shed_server_state();
        assert!(app.keep_gate() && app.keep.flow.is_none());
        assert!(app.keep.book.jobs.contains_key(&7) || app.copies_rows().is_empty());
        // A session gone bad clears every wait: no start stays "starting…".
        let (mut app, effects) = ready_room();
        answer_lookup(&mut app, &effects, &[]);
        open_late(&mut app);
        app.keep_start();
        app.apply_event(refused(&app));
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Choose);
        // A gate ask out when the session went bad would hold every later
        // visit's back: it is let go.
        let mut app = plugin_app();
        app.taste_open();
        assert!(app.keep_ask_gate().is_empty(), "one gate ask at a time");
        app.apply_event(refused(&app));
        app.connected = true;
        app.taste_reconnected();
        assert_eq!(gate_asks(&app.taste_open()), 1);
    }

    // ── Keep a copy while browsing a connected server (the design-term-fed
    // spec §12.2; the user's 2026-10-27 decisions) ──────────────────────────

    use crate::api::types::{AlbumCredit, ArtistAlbumRow, JobLanding, Ping};
    use crate::tui::app::keep::{FolderCap, FolderLanding, IntoPlace, KeepFocus, MarkAsk, MarksPage};

    const HOST: &str = "http://host:3000";

    fn peer_b() -> String {
        crate::config::peer_identity(HOST, B)
    }

    fn book() -> Vec<KnownServer> {
        let server = |id: String, name: &str, peer: Option<(String, i64)>| KnownServer {
            id,
            name: name.into(),
            token: if peer.is_none() { Some("tok".into()) } else { None },
            username: None,
            self_signed: false,
            peer,
            pairing: None,
            dj: Default::default(),
        };
        vec![server(HOST.into(), HOST, None), server(peer_b(), "Stage Peer B", Some((HOST.into(), B)))]
    }

    /// A listing with the folder cap.
    fn capped(cap: u64) -> DiscoveryPluginsResponse {
        let mut listed = listing(true);
        listed.jobs.max_folder_songs = Some(cap);
        listed
    }

    /// The user's own server, its ping's flags kept on the way in, the
    /// gate answered; Stage Peer B in the book.
    fn own_app() -> App {
        let mut app = plugin_app();
        app.servers = book();
        let asked = app.keep_connected();
        assert_eq!(gate_asks(&asked), 1, "a session's way in asks the gate: {asked:?}");
        let generation = app.session_gen();
        let landed = app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(capped(1000))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        // The list asked once for the indicator: nothing yet.
        for seq in job_asks(&landed) {
            app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList::default())) });
        }
        assert!(app.keep_gate());
        app
    }

    /// A move onto Stage Peer B: the switch, then the peer's `Connected`,
    /// under its own identity as the worker answers — its effects.
    fn onto_peer(app: &mut App) -> Vec<Effect> {
        app.adopt_server(Session { server: HOST.into(), server_id: peer_b(), token: Some("tok".into()), peer: Some((HOST.into(), B)), ..Default::default() }, None);
        let ping = Ping { vpaths: vec!["peerlib".into()], ..Ping::default() };
        app.apply_event(Event::Connected { server: HOST.into(), id: peer_b(), username: None, token: None, ping: Box::new(ping) })
    }

    fn reach_of(effects: &[Effect]) -> Vec<Option<(String, Option<i64>)>> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Api(
                    ApiCmd::KeepGate { reach, .. }
                    | ApiCmd::JobsLookup { reach, .. }
                    | ApiCmd::Jobs { reach, .. }
                    | ApiCmd::JobStart { reach, .. }
                    | ApiCmd::DestinationRead { reach, .. },
                ) => Some(reach.as_ref().map(|r| (r.base.clone(), r.peer))),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn on_a_connected_server_the_gate_is_its_own_servers_asked_through_its_reach() {
        let mut app = own_app();
        let generation = app.session_gen();
        let moved = onto_peer(&mut app);
        assert_ne!(app.session_gen(), generation, "the session moved on");
        // Kept across the move onto its connected server (gap 12): its gate
        // stands; the peer's own flags are pinned off, its parent's read.
        assert!(app.keep_gate() && app.keep_listed());
        assert!(!app.capabilities.discovery_plugins && app.keep_caps().discovery_plugins && app.keep_caps().uploads);
        // Asked again on the move, of the own server, through its reach.
        assert_eq!(gate_asks(&moved), 1);
        assert_eq!(reach_of(&moved), vec![Some((HOST.to_string(), None))]);
        // The gate's answer to the ask from before the move lands in the
        // same state, by its generation.
        assert_ne!(generation, app.session_gen());
        app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(capped(7))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        assert_eq!(app.keep.gate.plugins.as_ref().and_then(|p| p.jobs.max_folder_songs), Some(7));
        // Copies in every room on it (the user's 2026-10-27 decision): its
        // ask, through the own server's reach.
        assert!(app.keep_copies_ready());
        let asked = app.copies_open();
        assert_eq!(reach_of(&asked), vec![Some((HOST.to_string(), None))]);
        // A parked own server's state takes its own answers: a list asked
        // there, the session gone to another own server meanwhile.
        let seq = job_asks(&app.copies_try_again()).first().copied().unwrap_or_else(|| job_asks(&asked)[0]);
        let asked_at = app.keep.epoch;
        app.adopt_server(Session { server: "http://other:3000".into(), server_id: "http://other:3000".into(), ..Default::default() }, None);
        app.apply_event(Event::Connected { server: "http://other:3000".into(), id: "http://other:3000".into(), username: None, token: None, ping: Box::new(Ping::default()) });
        let job = copy_job(77, "text:late train verse", None, "running", B, serde_json::Value::Null);
        app.apply_event(Event::Jobs { seq, generation: asked_at, answer: Ok(Box::new(PluginJobList { jobs: vec![job], runner: None })) });
        assert!(app.copies_rows().is_empty(), "never the state in front");
        onto_peer(&mut app);
        assert_eq!(app.copies_rows().len(), 1, "its own state took it");
        // A move straight onto a peer whose parent was never pinged: one probe
        // ping first, then the gate.
        let mut cold = plugin_app();
        cold.servers = book();
        let moved = onto_peer(&mut cold);
        assert_eq!(gate_asks(&moved), 0);
        let Some(Effect::Api(ApiCmd::OwnPing { server, reach })) = moved.iter().find(|e| matches!(e, Effect::Api(ApiCmd::OwnPing { .. }))) else {
            panic!("a probe ping: {moved:?}")
        };
        assert_eq!((server.as_str(), reach.base.as_str(), reach.peer), (HOST, HOST, None));
        assert!(onto_peer(&mut cold).iter().filter(|e| matches!(e, Effect::Api(ApiCmd::OwnPing { .. }))).count() <= 1);
        let ping = Ping { discovery_plugins: true, no_upload: Some(false), ..Ping::default() };
        let pinged = cold.apply_event(Event::OwnPing { server: HOST.into(), ping: Some(Box::new(ping)) });
        assert_eq!(gate_asks(&pinged), 1, "its flags say plug-ins: the gate");
        assert_eq!(reach_of(&pinged), vec![Some((HOST.to_string(), None))]);
        // An own server that says no plug-ins: nothing asked, nothing shown.
        let mut off = plugin_app();
        off.servers = book();
        onto_peer(&mut off);
        let pinged = off.apply_event(Event::OwnPing { server: HOST.into(), ping: Some(Box::new(Ping::default())) });
        assert!(gate_asks(&pinged) == 0 && !off.keep_gate());
    }

    #[test]
    fn each_own_server_keeps_its_state_and_a_queue_items_window_brings_its_own_forward() {
        let mut app = own_app();
        let epoch = app.keep.epoch;
        onto_peer(&mut app);
        assert!(app.keep_gate() && app.keep.epoch != epoch, "one state for the server and its connected servers, its asks stamped anew");
        // Another own server: its own state in front, the first parked.
        app.servers.push(KnownServer { id: "http://other:3000".into(), name: "Other".into(), token: Some("o".into()), username: None, self_signed: false, peer: None, pairing: None, dj: Default::default() });
        app.adopt_server(Session { server: "http://other:3000".into(), server_id: "http://other:3000".into(), token: Some("o".into()), ..Default::default() }, None);
        app.apply_event(Event::Connected { server: "http://other:3000".into(), id: "http://other:3000".into(), username: None, token: None, ping: Box::new(Ping::default()) });
        assert!(!app.keep_gate() && app.keep.owner == "http://other:3000");
        // A queue item of Stage Peer B: judged by its own server's parked
        // gate, its window brings that state forward, closing puts it back.
        let late = Track {
            filepath: "peerlib/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3".into(),
            metadata: TrackMetadata { title: Some("Late Train Verse".into()), artist: Some("Boukmanflow".into()), album: Some("Borrowed Tapes".into()), ..Default::default() },
        };
        let target = app.keep_track(&Origin { server: HOST.into(), peer: Some(B) }, &late, None).expect("a connected server's song");
        assert_eq!(app.keep_choices(target.clone()), vec![KeepChoice::Song]);
        let opened = app.keep_open(target);
        assert!(app.keep.flow.is_some() && crate::config::same_server(&app.keep.owner, HOST));
        assert!(reach_of(&opened).iter().all(|r| r.as_ref().map(|(b, p)| (b.as_str(), *p)) == Some((HOST, None))), "its own server's: {opened:?}");
        app.tick_at(crate::clock::Instant::now());
        assert!(crate::config::same_server(&app.keep.owner, HOST), "the window holds it in front");
        app.keep_close();
        assert_eq!(app.keep.owner, "http://other:3000", "the session's own again");
        // A peer its parent no longer lists: no way in.
        app.keep_peers_listed(HOST, vec![9]);
        let gone = app.keep_track(&Origin { server: HOST.into(), peer: Some(B) }, &late, None).unwrap();
        assert!(app.keep_choices(gone).is_empty());
    }

    /// Another own server browsed, a copy of a queued song of Stage Peer B's
    /// running, and the window open on it. The session's own server answered
    /// its probe ping: the window was gone with that, and stood there again
    /// when its server was next in front. And a Cancel that failed once the
    /// window was closed was said then, over whatever was open.
    #[test]
    fn a_queue_items_window_stays_and_its_cancel_is_heard_whichever_server_is_browsed() {
        let mut app = with_another_server_browsed();
        queue_items_window(&mut app, "Late Train Verse");
        app.apply_event(Event::OwnPing { server: OTHER.into(), ping: Some(plugged_ping()) });
        assert!(app.keep.flow.is_some() && app.keep.owner == HOST, "{}", app.keep.owner);

        let cancel = |app: &mut App| {
            let cancel = app.copies_act(71);
            let Some(Effect::Api(ApiCmd::JobCancel { generation, .. })) = cancel.first() else { panic!("{cancel:?}") };
            app.keep_close();
            assert_eq!(app.keep.owner, OTHER);
            *generation
        };
        let generation = cancel(&mut app);
        app.apply_event(Event::JobCancelled { id: 71, generation, answer: Err(PluginFailure::Unreachable("no answer".into())) });
        assert!(app.keep_take_note().is_none(), "not in the list of the server in front");
        assert!(matches!(app.keep_take_parked_note(), Some(KeepNote::CancelFailed(_))));
        assert!(app.keep_take_parked_note().is_none(), "said once");
        // One that took was said no sooner than its server was browsed.
        queue_items_window(&mut app, "Late Train Verse");
        let generation = cancel(&mut app);
        let job = Some(copy_job(71, "text:late train verse", None, "cancelled", B, serde_json::Value::Null));
        app.apply_event(Event::JobCancelled { id: 71, generation, answer: Ok(CancelAnswer::Cancelled(Box::new(JobCancelled { job, outcome: None }))) });
        assert_eq!(app.keep_take_news().iter().map(|job| job.id).collect::<Vec<_>>(), [71]);

        // So with a start whose window was closed before it was answered.
        let (ticket, generation) = queue_items_start(&mut app);
        app.keep_close();
        app.apply_event(Event::JobStarted { ticket, generation, answer: Err(PluginFailure::Unreachable("no answer".into())) });
        assert_eq!(app.keep.owner, OTHER);
        assert!(matches!(app.keep_take_landed()[..], [Err(_)]));
    }

    /// A 401 names no ask. One to the list, which is asked for as long as a
    /// start is out, said of the start that it was refused; and where that had
    /// been taken the window went on saying so, the copy running.
    #[test]
    fn a_start_that_was_said_to_be_refused_is_followed_where_it_was_taken() {
        for (closed_before, closed_after) in [(false, false), (false, true), (true, false)] {
            let what = format!("closed before the 401: {closed_before}, after: {closed_after}");
            let mut app = with_another_server_browsed();
            let (ticket, generation) = queue_items_start(&mut app);
            if closed_before {
                app.keep_close();
            }
            app.apply_event(Event::Unauthorized { token: Some("tok".into()) });
            if closed_before {
                assert!(matches!(app.keep_take_landed()[..], [Err(_)]), "{what}");
            } else {
                assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Refused { .. }), "{what}");
            }
            if closed_after {
                app.keep_close();
            }
            let job = copy_job(72, "text:night bus", None, "queued", B, serde_json::Value::Null);
            app.apply_event(Event::JobStarted { ticket, generation, answer: Ok(Box::new(JobStarted { job: job.clone(), created: true })) });
            if closed_before || closed_after {
                assert_eq!(app.keep_take_landed(), [Ok(job)], "{what}");
            } else {
                assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Job { .. }), "{what}");
                assert!(app.keep_take_landed().is_empty(), "the window says it");
            }
        }
    }

    const OTHER: &str = "http://other:3000";

    fn plugged_ping() -> Box<Ping> {
        Box::new(Ping { discovery_plugins: true, ..Ping::default() })
    }

    /// Another own server browsed, and a copy of `HOST`'s running, 71.
    fn with_another_server_browsed() -> App {
        let mut app = peer_app();
        let copy = copy_job(71, "text:late train verse", None, "running", B, serde_json::Value::Null);
        let asked = app.copies_open();
        let (seq, generation) = (job_asks(&asked)[0], app.session_gen());
        app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![copy], runner: None })) });
        app.servers.push(KnownServer { id: OTHER.into(), name: "Other".into(), token: Some("o".into()), username: None, self_signed: false, peer: None, pairing: None, dj: Default::default() });
        app.adopt_server(Session { server: OTHER.into(), server_id: OTHER.into(), token: Some("o".into()), ..Default::default() }, None);
        app.apply_event(Event::Connected { server: OTHER.into(), id: OTHER.into(), username: None, token: Some("o".into()), ping: plugged_ping() });
        app
    }

    /// Keep a copy open on a queued song of Stage Peer B's.
    fn queue_items_window(app: &mut App, title: &str) {
        let song = peer_track(&format!("Boukmanflow/Borrowed Tapes/{title}.mp3"), title, "Boukmanflow", "Borrowed Tapes", None);
        let target = app.keep_track(&Origin { server: HOST.into(), peer: Some(B) }, &song, None).unwrap();
        app.keep_open(target);
    }

    /// And its start out: the ticket and the generation it went with.
    fn queue_items_start(app: &mut App) -> (u64, u64) {
        queue_items_window(app, "Night Bus");
        let start = app.keep_start();
        let Some(Effect::Api(ApiCmd::JobStart { ticket, generation, .. })) = start.first() else { panic!("{start:?}") };
        (*ticket, *generation)
    }

    /// Stage Peer B browsed, its own server's gate open.
    fn peer_app() -> App {
        let mut app = own_app();
        onto_peer(&mut app);
        app
    }

    fn peer_track(file: &str, title: &str, artist: &str, album: &str, credit: Option<&str>) -> Track {
        Track {
            filepath: format!("peerlib/{file}"),
            metadata: TrackMetadata {
                title: Some(title.into()),
                artist: Some(artist.into()),
                album: Some(album.into()),
                album_artist: credit.map(str::to_string),
                year: Some(2019),
                duration: Some(8.0),
                ..Default::default()
            },
        }
    }

    /// Open an album page on the peer and land its songs.
    fn album_page(app: &mut App, node: LibraryNode, tracks: Vec<Track>) -> Vec<Effect> {
        app.open_library_node(node.clone(), true);
        let generation = app.session_gen();
        app.apply_event(Event::Library { generation, dest: Tab::Library, node, data: LibraryData::Tracks(tracks) })
    }

    fn tapes_node(credit: AlbumCredit) -> LibraryNode {
        LibraryNode::Album { name: "Borrowed Tapes".into(), artist: None, album_artist: credit, year: Some(2019), compilation: false }
    }

    #[test]
    fn a_connected_servers_things_are_targets_with_their_own_recommendations() {
        let mut app = peer_app();
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        let late = peer_track("Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"));
        // A song off any page: no credit of the page's — never its own album-artist.
        let song = app.keep_track(&origin, &late, None).unwrap();
        assert_eq!(song.focus(), KeepFocus::Song);
        assert!(matches!(&song, KeepTarget::Track { album_artist: AlbumCredit::Unknown, .. }));
        // On its album page with a known credit: the page's credit rides along.
        album_page(&mut app, tapes_node(AlbumCredit::Known("Boukmanflow".into())), vec![late.clone()]);
        let on_page = app.keep_track(&origin, &late, Some(Tab::Library)).unwrap();
        assert!(matches!(&on_page, KeepTarget::Track { album_artist: AlbumCredit::Known(c), .. } if c == "Boukmanflow"));
        assert_eq!(app.keep_choices(on_page.clone()), vec![KeepChoice::Song, KeepChoice::Album], "Album at once with the page's credit");
        assert_eq!(app.keep_choices(song), vec![KeepChoice::Song], "Album waits for its credit");
        // Its recommendation (spec §5.0): source, server, the song's fields.
        app.keep_open(on_page);
        let rec = app.keep_view().unwrap().subject.rec;
        assert_eq!(rec, serde_json::json!({ "source": "federation", "peer": { "id": B, "name": "Stage Peer B" },
            "filepath": "peerlib/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3", "title": "Late Train Verse", "artist": "Boukmanflow",
            "album": "Borrowed Tapes", "albumArtist": "Boukmanflow", "year": 2019, "duration": 8.0 }));
        app.keep_close();
        // The album page itself: album focus, its credit; the artist's too unless a compilation.
        let page = app.keep_album_page().expect("the page's credit is known");
        assert_eq!(page.focus(), KeepFocus::Album);
        let rec = |app: &mut App, target: KeepTarget| {
            app.keep_open(target);
            let rec = app.keep_view().expect("its window").subject.rec;
            app.keep_close();
            rec
        };
        assert_eq!(rec(&mut app, page), serde_json::json!({ "source": "federation", "peer": { "id": B, "name": "Stage Peer B" },
            "album": "Borrowed Tapes", "albumArtist": "Boukmanflow", "artist": "Boukmanflow", "year": 2019 }));
        // A wall's card: a known credit, never the singles bucket or a null.
        let card = |name: Option<&str>, credit: serde_json::Value, compilation: bool| -> crate::api::types::Album {
            serde_json::from_value(serde_json::json!({ "name": name, "year": 2024, "album_artist": credit, "compilation": compilation })).unwrap()
        };
        let sampler = app.keep_album_card(&card(Some("Night Market Sampler"), serde_json::json!("Various Artists"), false)).unwrap();
        assert_eq!(rec(&mut app, sampler.clone())["artist"], serde_json::Value::Null, "a compilation's credit is no one's own");
        assert_eq!(app.keep_choices(sampler), vec![KeepChoice::Album]);
        assert!(app.keep_album_card(&card(Some("Split Series"), serde_json::Value::Null, false)).is_none(), "credits disagree");
        assert!(app.keep_album_card(&card(None, serde_json::json!("Boukmanflow"), false)).is_none(), "the singles bucket");
        // A folder below a library's top; the top and `/` are none.
        let folder = app.keep_folder("/peerlib/Boukmanflow/").unwrap();
        assert_eq!(folder, KeepTarget::Folder { origin: origin.clone(), path: "peerlib/Boukmanflow".into(), name: "Boukmanflow".into() });
        assert!(app.keep_folder("peerlib").is_none() && app.keep_folder("").is_none());
        assert_eq!(rec(&mut app, folder.clone()), serde_json::json!({ "source": "federation", "peer": { "id": B, "name": "Stage Peer B" }, "filepath": "peerlib/Boukmanflow", "title": "Boukmanflow" }));
        assert_eq!(app.keep_choices(folder), [FolderLanding::Mirror, FolderLanding::Into, FolderLanding::Tags].map(KeepChoice::Folder).to_vec());
        // A pin is the target itself.
        let pinned = app.keep_pin(app.keep_album_page().unwrap()).unwrap();
        assert_eq!(pinned.server(), "Stage Peer B");
        assert_eq!(app.keep_find(&pinned), app.keep_album_page());
        // On the user's own server, none of them.
        let own = own_app();
        assert!(own.keep_folder("music/Boukmanflow").is_none() && own.keep_album_page().is_none());
        assert!(own.keep_track(&own.origin(), &late, None).is_none());
    }

    #[test]
    fn an_album_pages_credit_is_found_once_and_stored_on_its_node() {
        let mut app = peer_app();
        // Step 2: the songs' own album-artist agree — at once, nothing asked.
        let a = peer_track("Boukmanflow/Borrowed Tapes/01.mp3", "Rooftop Cypher", "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"));
        let b = peer_track("Boukmanflow/Borrowed Tapes/02.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", Some("boukmanflow"));
        let asked = album_page(&mut app, tapes_node(AlbumCredit::Unknown), vec![a.clone(), b.clone()]);
        assert!(!asked.iter().any(|e| matches!(e, Effect::Api(ApiCmd::AlbumCredit { .. }))));
        assert!(matches!(app.library_stack.here(), LibraryNode::Album { album_artist: AlbumCredit::Known(c), .. } if c == "Boukmanflow"));
        assert_eq!(app.album_credit_words().as_deref(), Some("Boukmanflow"), "the page names it beside the album");
        assert!(app.keep_album_page().is_some(), "and its way in stands");
        // They disagree: never a way in; the page names both.
        let split = peer_track("ALM/Split Series/01.mp3", "One", "ALM", "Split Series", Some("ALM"));
        let other = peer_track("Boukmanflow/Split Series/02.mp3", "Two", "Boukmanflow", "Split Series", Some("Boukmanflow"));
        let node = LibraryNode::Album { name: "Split Series".into(), artist: None, album_artist: AlbumCredit::Unknown, year: None, compilation: false };
        album_page(&mut app, node, vec![split, other]);
        assert_eq!(app.album_credit_words().as_deref(), Some("ALM, Boukmanflow"));
        assert!(app.keep_album_page().is_none());
        // The opener's word stands: a card's null is the listing's artists.
        let opened = LibraryNode::Album { name: "Split Series".into(), artist: None, album_artist: AlbumCredit::Disagree(vec!["ALM".into(), "Boukmanflow".into()]), year: Some(2022), compilation: false };
        let asked = album_page(&mut app, opened, vec![]);
        assert!(asked.is_empty() && app.album_credit_words().as_deref() == Some("ALM, Boukmanflow"));
        // Step 3: an older server's songs name none — its artist's albums, once.
        let old = |title: &str| peer_track(&format!("Boukmanflow/Second Shift/{title}.mp3"), title, "Boukmanflow", "Second Shift", None);
        let node = LibraryNode::Album { name: "Second Shift".into(), artist: None, album_artist: AlbumCredit::Unknown, year: Some(2023), compilation: false };
        let asked = album_page(&mut app, node.clone(), vec![old("Clock In"), old("Break")]);
        let Some(Effect::Api(ApiCmd::AlbumCredit { seq, generation, artist })) = asked.first() else { panic!("{asked:?}") };
        assert_eq!(artist, "Boukmanflow");
        assert!(app.album_credit_resolving() && app.album_credit_words().is_none(), "nothing drawn while it resolves");
        let rows = vec![ArtistAlbumRow { name: Some("Second Shift".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, year: Some(2023), ..Default::default() }];
        app.apply_event(Event::AlbumCredit { seq: *seq, generation: *generation, rows: Some(rows), refused: None });
        assert!(!app.album_credit_resolving());
        assert_eq!(app.album_credit_words().as_deref(), Some("Boukmanflow"));
        // No answer in 8 s: unknown, for this visit.
        let later = LibraryNode::Album { name: "Second Shift".into(), artist: None, album_artist: AlbumCredit::Unknown, year: Some(2024), compilation: false };
        let asked = album_page(&mut app, later, vec![old("Clock In")]);
        assert!(matches!(asked.first(), Some(Effect::Api(ApiCmd::AlbumCredit { .. }))));
        app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(9));
        assert!(!app.album_credit_resolving() && app.album_credit_words().is_none());
        // The user's own server: its songs' word only, nothing asked.
        let mut own = own_app();
        let asked = album_page(&mut own, LibraryNode::album("Second Shift", None), vec![old("Clock In")]);
        assert!(asked.is_empty());
    }

    #[test]
    fn a_folders_window_offers_its_three_landings_their_places_and_the_cap() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let folder = app.keep_folder("peerlib/Boukmanflow").unwrap();
        let opened = app.keep_open(folder);
        // The facts: the folder's recursive listing, of the peer, once.
        let (seq, reach, ask) = opened
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::KeepFacts { seq, reach, ask, .. }) => Some((*seq, reach.clone(), (**ask).clone())),
                _ => None,
            })
            .expect("the facts");
        assert_eq!((ask.folder.as_deref(), reach.and_then(|r| r.peer)), (Some("peerlib/Boukmanflow"), Some(B)));
        let view = app.keep_view().unwrap();
        assert_eq!((view.subject.focus, view.choice), (KeepFocus::Folder, KeepChoice::Folder(FolderLanding::Mirror)));
        assert!(!view.changes(), "no `d change` under As on {{server}}");
        assert_eq!(view.into, Some(IntoPlace { vpath: "copies".into(), path: "Boukmanflow".into() }), "the saved library, the pressed folder's name");
        assert!(matches!(view.stage, KeepStage::Choose { verb: Some(KeepVerb::Folder), .. }), "Add never waits on the count: {:?}", view.stage);
        // Listed: nine songs, every landing alike.
        let files: Vec<String> = ["Borrowed Tapes/01.mp3", "Borrowed Tapes/02.mp3", "Borrowed Tapes/03.mp3", "Harbour Lights/01.mp3", "Harbour Lights/02.mp3", "Harbour Lights/03.mp3", "Second Shift/01.mp3", "Second Shift/02.mp3", "Second Shift/03.mp3", "../x.mp3"]
            .iter()
            .map(|f| format!("peerlib/Boukmanflow/{f}"))
            .collect();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { folder_files: Some(files), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert!(view.choices.iter().all(|(_, size)| *size == ChoiceSize::Folder { songs: Fact::Known(9) }));
        // As on the server: the folder's path inside its library.
        assert_eq!(view.landing.as_ref().map(|l| l.crumbs()), Some(vec!["copies".to_string(), "Boukmanflow".into()]));
        // A place line per landing: the window draws the chosen one's.
        let place = view.destination.clone().expect("a place");
        let places: Vec<Vec<String>> = [JobLanding::Mirror, view.into.clone().unwrap().landing()].iter().map(|l| view.folder_landing_at(&place, l).crumbs()).collect();
        assert_eq!(places, vec![vec!["copies".to_string(), "Boukmanflow".into()], vec!["copies".to_string(), "Boukmanflow".into()]], "Into starts named as the pressed folder");
        // Into a folder…: the chooser's place, d change.
        app.keep_pick(KeepChoice::Folder(FolderLanding::Into));
        app.keep_set_into("copies", "From Sam");
        let view = app.keep_view().unwrap();
        assert!(view.changes());
        assert_eq!(view.landing.as_ref().map(|l| l.crumbs()), Some(vec!["copies".to_string(), "From Sam".into()]));
        // By your layout: its tags read once at most 100 songs, on the
        // landing's first choosing; until they answer, slots, one folder per album.
        app.keep_pick(KeepChoice::Folder(FolderLanding::Tags));
        let view = app.keep_view().unwrap();
        let landing = view.landing.clone().unwrap();
        assert_eq!((landing.crumbs(), landing.per_album), (vec!["copies".to_string(), "‹artist›".into()], true));
        let tags = app.tick_at(crate::clock::Instant::now());
        let Some(Effect::Api(ApiCmd::KeepFolderTags { seq: tags_seq, reach, filepaths, .. })) = tags.iter().find(|e| matches!(e, Effect::Api(ApiCmd::KeepFolderTags { .. }))) else {
            panic!("the tags read: {tags:?}")
        };
        assert_eq!((filepaths.len(), reach.as_ref().and_then(|r| r.peer)), (9, Some(B)));
        assert!(!app.tick_at(crate::clock::Instant::now()).iter().any(|e| matches!(e, Effect::Api(ApiCmd::KeepFolderTags { .. }))), "once");
        let tagged: Vec<Track> = filepaths
            .iter()
            .map(|f| {
                let album = f.split('/').nth(2).unwrap().to_string();
                Track { filepath: f.clone(), metadata: TrackMetadata { artist: Some("Boukmanflow".into()), album: Some(album), album_artist: Some("Boukmanflow".into()), year: Some(2019), ..Default::default() } }
            })
            .collect();
        app.apply_event(Event::KeepFolderTags { seq: *tags_seq, generation, tracks: Some(tagged) });
        let landing = app.keep_view().unwrap().landing.unwrap();
        assert_eq!((landing.crumbs(), landing.per_album), (vec!["copies".to_string(), "Boukmanflow".into()], true), "three albums: one folder per album");
        // The start bodies: each landing as the route takes it.
        let start = |app: &mut App, landing: FolderLanding| {
            app.keep_pick(KeepChoice::Folder(landing));
            let effects = app.keep_start();
            let sent = effects.iter().find_map(|e| match e {
                Effect::Api(ApiCmd::JobStart { rec, scope, landing, destination, .. }) => Some(((**rec).clone(), *scope, landing.clone(), destination.clone())),
                _ => None,
            });
            if let Some(flow) = app.keep.flow.as_mut() {
                flow.phase = KeepPhase::Choose;
            }
            sent.expect("a start")
        };
        let (rec, scope, landing, shown) = start(&mut app, FolderLanding::Mirror);
        assert_eq!((rec["filepath"].as_str(), scope, landing), (Some("peerlib/Boukmanflow"), JobScope::Folder, Some(JobLanding::Mirror)));
        assert_eq!(shown.flatten().map(|d| d.vpath), Some("copies".into()), "the place shown");
        assert_eq!(start(&mut app, FolderLanding::Into).2, Some(JobLanding::Into { vpath: Some("copies".into()), path: "From Sam".into() }));
        assert_eq!(start(&mut app, FolderLanding::Tags).2, Some(JobLanding::Tags));
        // Past the plug-in's cap, before any start: no landings, no place, Close.
        app.keep_close();
        let generation = app.session_gen();
        app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(capped(5))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        let opened = app.keep_open(app.keep_folder("peerlib/Boukmanflow").unwrap());
        let seq = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).unwrap();
        let nine = (1..=9).map(|i| format!("peerlib/Boukmanflow/{i}.mp3")).collect();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { folder_files: Some(nine), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.cap, Some(FolderCap { count: 9, cap: 5 }));
        assert!(view.landing.is_none() && matches!(view.stage, KeepStage::Choose { verb: None, .. }));
        assert!(app.keep_start().is_empty(), "nothing to add");
    }

    #[test]
    fn a_folder_copys_life_reads_its_own_landing() {
        let mut app = peer_app();
        let folder = app.keep_folder("peerlib/Boukmanflow/Borrowed Tapes").unwrap();
        let opened = app.keep_open(folder);
        let (seq, recs) = lookups(&opened).pop().expect("its own lookup");
        assert_eq!(recs[0]["filepath"], "peerlib/Boukmanflow/Borrowed Tapes");
        // Its folder copy, live, into a folder: followed, Into its own landing.
        let params = serde_json::json!({ "scope": "folder", "landing": { "vpath": "copies", "path": "From Sam" },
            "destination": { "vpath": "copies", "base": "", "layout": "{{ALBUMARTIST}}/{{ALBUM}}" } });
        let mut live = copy_job(90, "folder:tapes", Some("folder"), "running", B, serde_json::Value::Null);
        live.params = serde_json::from_value(params).unwrap();
        live.recommendation = recs[0].clone();
        let found = JobLookup {
            key: Some("text:x".into()),
            keys: [("song".to_string(), serde_json::json!("text:x")), ("folder".to_string(), serde_json::json!("folder:tapes"))].into_iter().collect(),
            jobs: vec![live.clone(), copy_job(91, "text:x", None, "done", B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }))],
        };
        let generation = app.session_gen();
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(vec![found]) });
        let view = app.keep_view().unwrap();
        assert_eq!(app.keep.flow.as_ref().unwrap().phase, KeepPhase::Following(90), "its folder copy, never a song's");
        assert_eq!(view.landing.map(|l| l.crumbs()), Some(vec!["copies".to_string(), "From Sam".into()]), "Into its own landing");
        // Kept: In the folder its result names, Play your copy; the Copies
        // list names it by its folder, and Retry or Add again reuse its landing.
        let result = serde_json::json!({ "scope": "folder", "folder": { "path": "peerlib/Boukmanflow/Borrowed Tapes", "name": "Borrowed Tapes", "landed": "copies/From Sam" },
            "layout": "folder", "songs": { "total": 2, "copied": [{ "from": "peerlib/Boukmanflow/Borrowed Tapes/02.mp3", "filepath": "copies/From Sam/02.mp3" }, { "from": "peerlib/Boukmanflow/Borrowed Tapes/01.mp3", "filepath": "copies/From Sam/01.mp3" }], "skipped": [], "failed": [] }, "stopped": null });
        let mut kept = PluginJob { state: crate::api::types::JobState::Done, result: Some(result), progress: None, status_text: None, ..live.clone() };
        kept.updated_at = Some(2);
        let asked = app.copies_open();
        app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![kept.clone()], runner: None })) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.landing.map(|l| l.crumbs()), Some(vec!["copies".to_string(), "From Sam".into()]));
        let KeepStage::Job { action, .. } = view.stage else { panic!() };
        assert_eq!(action, Some(crate::api::types::JobAction::Play));
        assert_eq!(app.copies_rows()[0].title, CopyTitle::Folder("Borrowed Tapes".into()));
        app.keep_again();
        let queued: Vec<&str> = app.queue.items.iter().map(|q| q.track.filepath.as_str()).collect();
        assert_eq!(queued, ["copies/From Sam/01.mp3", "copies/From Sam/02.mp3"], "path order, from the user's own server");
        assert!(app.queue.items.iter().all(|q| q.origin == Origin { server: HOST.into(), peer: None }));
        let mut failed = PluginJob { state: crate::api::types::JobState::Failed, result: None, error: Some("gone".into()), ..kept.clone() };
        failed.updated_at = Some(3);
        let asked = app.copies_try_again();
        app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![failed.clone()], runner: None })) });
        let effects = app.copies_act(90);
        let sent = effects.iter().find_map(|e| match e { Effect::Api(ApiCmd::JobStart { landing, scope, .. }) => Some((landing.clone(), *scope)), _ => None });
        assert_eq!(sent, Some((Some(JobLanding::Into { vpath: Some("copies".into()), path: "From Sam".into() }), JobScope::Folder)));
        // Cancelled: Add again brings the landings back, the dot on its own.
        let cancelled = PluginJob { state: crate::api::types::JobState::Cancelled, error: None, updated_at: Some(4), ..failed };
        let asked = app.copies_try_again();
        app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![cancelled], runner: None })) });
        if let Some(flow) = app.keep.flow.as_mut() {
            flow.choice = KeepChoice::Folder(FolderLanding::Mirror);
            flow.into = IntoPlace::default();
        }
        app.keep_again();
        let view = app.keep_view().unwrap();
        assert_eq!((view.choice, view.into), (KeepChoice::Folder(FolderLanding::Into), Some(IntoPlace { vpath: "copies".into(), path: "From Sam".into() })));
    }

    #[test]
    fn an_artists_window_is_the_box_alone_counted_by_theirs_and_names_what_it_leaves_out() {
        let mut app = peer_app();
        let generation = app.session_gen();
        app.open_library_node(LibraryNode::Artist("Boukmanflow".into()), true);
        let wall: Vec<crate::api::types::Album> = serde_json::from_value(serde_json::json!([
            { "name": "Borrowed Tapes", "year": 2019, "album_artist": "Boukmanflow", "artists": ["Boukmanflow"] },
            { "name": "Harbour Lights", "year": 2021, "album_artist": "Boukmanflow", "artists": ["Boukmanflow"] },
            { "name": "Second Shift", "year": 2023, "album_artist": "Boukmanflow", "artists": ["Boukmanflow"] },
            { "name": "Night Market Sampler", "year": 2024, "album_artist": "Various Artists", "artists": ["Color Out", "Boukmanflow", "ALM"], "compilation": true },
            { "name": null, "album_artist": "Boukmanflow", "artists": ["Boukmanflow"] }
        ]))
        .unwrap();
        app.apply_event(Event::Library { generation, dest: Tab::Library, node: LibraryNode::Artist("Boukmanflow".into()), data: LibraryData::Albums(wall) });
        let target = app.keep_artist_wall().expect("theirs ≥ 1");
        assert_eq!(app.keep_choices(target.clone()), vec![KeepChoice::Artist]);
        let opened = app.keep_open(target);
        let (seq, ask) = opened.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, ask, .. }) => Some((*seq, (**ask).clone())), _ => None }).unwrap();
        assert!(ask.listed, "the wall's own listing: not asked again");
        let view = app.keep_view().unwrap();
        assert_eq!(view.choices, vec![(KeepChoice::Artist, ChoiceSize::Artist { albums: Fact::Known(3), have: Fact::Asking })], "theirs, never the wall's five");
        assert_eq!(view.left_out, Some(crate::api::types::LeftOut { albums: vec!["Night Market Sampler".into()], singles: true }));
        // Your library holds one of the three: the box, ticked, two missing.
        let local = vec![ArtistAlbumRow { name: Some("Harbour Lights".into()), credit_listed: true, ..Default::default() }];
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { local_albums: Some(local), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.missing, Some((true, 2)));
        assert!(matches!(view.stage, KeepStage::Choose { verb: Some(KeepVerb::Missing(2)), .. }), "{:?}", view.stage);
        app.keep_set_missing(false);
        assert!(matches!(app.keep_view().unwrap().stage, KeepStage::Choose { verb: Some(KeepVerb::Artist), .. }));
        let sent = starts(&app.keep_start());
        assert_eq!((sent[0].1.clone(), sent[0].2), (serde_json::json!({ "source": "federation", "peer": { "id": B, "name": "Stage Peer B" }, "artist": "Boukmanflow" }), JobScope::Artist));
        // Various Artists, and an artist with nothing of theirs: no way in.
        app.keep_close();
        for (artist, wall) in [("Various Artists", serde_json::json!([{ "name": "Night Market Sampler", "album_artist": "Various Artists", "artists": ["Various Artists"] }])),
            ("Lantern Choir", serde_json::json!([{ "name": "Night Market Sampler", "album_artist": "Various Artists", "artists": ["Lantern Choir"], "compilation": true }]))] {
            app.open_library_node(LibraryNode::Artist(artist.into()), true);
            let albums = serde_json::from_value(wall).unwrap();
            app.apply_event(Event::Library { generation, dest: Tab::Library, node: LibraryNode::Artist(artist.into()), data: LibraryData::Albums(albums) });
            assert!(app.keep_artist_wall().is_none(), "{artist}");
        }
    }

    #[test]
    fn a_connected_servers_page_asks_its_rows_marks_in_batches_and_keeps_them() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let tracks: Vec<Track> = (0..150)
            .map(|i| peer_track(&format!("Boukmanflow/Borrowed Tapes/{i:03}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow")))
            .collect();
        album_page(&mut app, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tracks.clone());
        let page = MarksPage::Library(app.library_stack.here().clone());
        let mut asks = vec![MarkAsk::AlbumPage];
        asks.extend(tracks.iter().map(MarkAsk::Song));
        // One lookup of at most 100: the page's own ask first, then its rows.
        let first = app.keep_marks_ask(&page, &asks);
        let (seq, recs) = lookups(&first).pop().expect("a lookup");
        assert_eq!(recs.len(), 100);
        assert_eq!(recs[0], serde_json::json!({ "source": "federation", "peer": { "id": B, "name": "Stage Peer B" }, "album": "Borrowed Tapes", "albumArtist": "Boukmanflow", "artist": "Boukmanflow", "year": 2019 }));
        assert_eq!(reach_of(&first), vec![Some((HOST.to_string(), None))], "the own server's lookup");
        assert!(app.keep_marks_ask(&page, &asks).is_empty(), "one out at a time");
        // The album copying (this server's), a song copied from elsewhere.
        let album = copy_job(60, "album:boukmanflow|borrowed tapes", Some("album"), "running", B, serde_json::Value::Null);
        let song = copy_job(61, "text:song 1", None, "done", C, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }));
        let results: Vec<JobLookup> = recs.iter().map(|rec| lookup_of(rec, &[album.clone(), song.clone()])).collect();
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(results) });
        assert_eq!(app.keep_page_state(), Some(JobMark::Copying), "the header's state");
        assert_eq!(app.keep_song_mark(&tracks[1]), Some(JobMark::Kept), "a song copy is the recording, from any server");
        assert_eq!(app.keep_song_mark(&tracks[2]), None, "nothing while the album copy is live");
        // The rest, in the next lookup; then nothing more is asked.
        let second = app.keep_marks_ask(&page, &asks);
        let (seq2, recs2) = lookups(&second).pop().expect("the rest");
        assert_eq!(recs2.len(), 51);
        app.apply_event(Event::JobsLookup { seq: seq2, generation, answer: Err(PluginFailure::Unreachable("down".into())) });
        assert_eq!(app.keep_song_mark(&tracks[120]), None, "a failed lookup draws nothing");
        assert!(app.keep_marks_ask(&page, &asks).is_empty(), "asked once; a failed one is not asked again");
        // The album copy ends: the rows that held it are asked again — only them.
        let mut done = album.clone();
        done.state = crate::api::types::JobState::Done;
        done.result = Some(serde_json::json!({ "scope": "album", "stopped": null, "songs": { "total": 2,
            "copied": [{ "from": tracks[2].filepath, "filepath": "copies/a.mp3" }], "skipped": [{ "from": tracks[3].filepath, "why": "owned", "at": "music/b.mp3" }],
            "failed": [{ "from": tracks[4].filepath, "error": "gone" }] } }));
        app.keep_watch(KeepWatch::Room);
        let polled = app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(5));
        let jobs_seq = job_asks(&polled).first().copied().unwrap_or_else(|| job_asks(&app.copies_try_again())[0]);
        app.apply_event(Event::Jobs { seq: jobs_seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
        assert_eq!(
            [2, 3, 4, 5].map(|i| app.keep_song_mark(&tracks[i])),
            [Some(JobMark::Kept), Some(JobMark::Yours), Some(JobMark::Failed), None],
            "ended, read through each song"
        );
        let again = app.keep_marks_ask(&page, &asks);
        assert_eq!(lookups(&again).pop().map(|(_, recs)| recs.len()), Some(100), "the rows that held it, at most 100 again");
        // Another server's album copy never marks this server's page.
        let (seq, recs) = lookups(&again).pop().unwrap();
        let other = copy_job(70, "album:boukmanflow|borrowed tapes", Some("album"), "done", C, serde_json::json!({ "scope": "album", "counts": { "total": 1, "copied": 1, "skipped": 0, "failed": 0 } }));
        let mut theirs = peer_app();
        album_page(&mut theirs, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tracks.clone());
        let theirs_seq = lookups(&theirs.keep_marks_ask(&page, &asks[..1])).pop().unwrap().0;
        theirs.apply_event(Event::JobsLookup { seq: theirs_seq, generation: theirs.session_gen(), answer: Ok(vec![lookup_of(&recs[0], std::slice::from_ref(&other))]) });
        assert_eq!(theirs.keep_page_state(), None);
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(recs.iter().map(|rec| lookup_of(rec, std::slice::from_ref(&song))).collect()) });
        // The gate closed keeps the marks: only the flag counts (gap 28).
        app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = false;
        assert!(!app.keep_gate());
        assert_eq!(app.keep_song_mark(&tracks[1]), Some(JobMark::Kept));
        // Another page: a fresh holder.
        let recent = app.keep_marks_ask(&MarksPage::Library(LibraryNode::Recent(MoodFilter::NONE)), &[MarkAsk::Song(&tracks[0])]);
        assert_eq!(lookups(&recent).pop().map(|(_, recs)| recs.len()), Some(1));
        assert_eq!(app.keep_song_mark(&tracks[1]), None, "its marks went with the page");
    }

    #[test]
    fn a_walls_cards_wear_their_albums_copies_and_searchs_song_hits_their_own() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let card = |name: &str, credit: serde_json::Value| -> crate::api::types::Album {
            serde_json::from_value(serde_json::json!({ "name": name, "year": 2019, "album_artist": credit })).unwrap()
        };
        let cards = [card("Borrowed Tapes", serde_json::json!("Boukmanflow")), card("Harbour Lights", serde_json::json!("Boukmanflow")), card("Split Series", serde_json::Value::Null)];
        let page = MarksPage::Library(LibraryNode::Albums(MoodFilter::NONE));
        let asks: Vec<MarkAsk> = cards.iter().map(MarkAsk::Card).collect();
        let asked = app.keep_marks_ask(&page, &asks);
        let (seq, recs) = lookups(&asked).pop().unwrap();
        assert_eq!(recs.len(), 2, "a card whose credits disagree asks nothing");
        // Borrowed Tapes: an every-album copy that ended, as its walk saw the
        // album; Harbour Lights: a song copy of it and an artist copy still
        // running — neither marks a card.
        let walk = serde_json::json!({ "scope": "artist", "albums": [{ "name": "Borrowed Tapes", "songs": { "total": 1, "copied": [{ "from": "x" }], "skipped": [], "failed": [] } }],
            "skippedAlbums": [], "songs": { "total": 1, "copied": [{ "from": "x" }], "skipped": [], "failed": [] }, "stopped": null });
        let walked = copy_job(95, "artist:boukmanflow", Some("artist"), "done", B, walk);
        let running = copy_job(96, "artist:boukmanflow", Some("artist"), "running", B, serde_json::Value::Null);
        let song = copy_job(97, "text:", None, "done", B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }));
        let found = vec![lookup_of(&recs[0], &[walked]), lookup_of(&recs[1], &[running, song])];
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(found) });
        assert_eq!(cards.iter().map(|c| app.keep_card_mark(c)).collect::<Vec<_>>(), [Some(JobMark::Kept), None, None]);
        // Search's song hits: the rows on screen, their own copies.
        let hit = peer_track("Boukmanflow/Borrowed Tapes/02.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"));
        let search = MarksPage::Search("late".into());
        let asked = app.keep_marks_ask(&search, &[MarkAsk::Song(&hit)]);
        let (seq, recs) = lookups(&asked).pop().unwrap();
        // Off its album page, a song row's mark is keyed by its own
        // album-artist — a compilation's songs wear its album copy's marks.
        assert_eq!(recs[0]["albumArtist"], "Boukmanflow");
        let mine = copy_job(98, "text:late train verse", None, "queued", B, serde_json::Value::Null);
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(vec![lookup_of(&recs[0], &[mine])]) });
        assert_eq!(app.keep_song_mark(&hit), Some(JobMark::Waiting));
        assert!(app.keep_marks_ask(&search, &[MarkAsk::Song(&hit)]).is_empty(), "kept for the page");
    }

    #[test]
    fn an_untagged_files_song_learns_its_tags_and_its_choices_append() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        let bare = Track { filepath: "peerlib/Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3".into(), metadata: TrackMetadata::default() };
        let opened = app.keep_open(app.keep_track(&origin, &bare, None).unwrap());
        // Until its tags answer: the file's name, This song alone.
        let view = app.keep_view().unwrap();
        assert_eq!((view.subject.title.as_deref(), view.choices.len()), (Some("02 - Late Train Verse.mp3"), 1));
        assert_eq!(view.subject.rec["title"], "02 - Late Train Verse.mp3");
        assert!(opened.iter().any(|e| matches!(e, Effect::Api(ApiCmd::TrackInfo { filepath, .. }) if filepath == &bare.filepath)), "its tags asked: {opened:?}");
        // They land: title, byline, recommendation; the facts asked again.
        let tagged = peer_track("Boukmanflow/Borrowed Tapes/02 - Late Train Verse.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"));
        let again = app.apply_event(Event::TrackInfo { filepath: bare.filepath.clone(), track: Some(Box::new(tagged)) });
        let view = app.keep_view().unwrap();
        assert_eq!((view.subject.title.as_deref(), view.subject.track_artist.as_deref(), view.subject.album.as_deref()), (Some("Late Train Verse"), Some("Boukmanflow"), Some("Borrowed Tapes")));
        assert_eq!((view.subject.rec["title"].as_str(), view.subject.rec["artist"].as_str()), (Some("Late Train Verse"), Some("Boukmanflow")));
        let seq = again.iter().find_map(|e| match e { Effect::Api(ApiCmd::KeepFacts { seq, .. }) => Some(*seq), _ => None }).expect("the facts again");
        // Its album's songs agree on their credit, its artist has albums of
        // theirs there: Album and Every album by join, the dot stays.
        let songs = vec![KeepSong { filepath: "peerlib/x.mp3".into(), album_artist: Some("Boukmanflow".into()), ..KeepSong::default() }];
        let rows = vec![ArtistAlbumRow { name: Some("Borrowed Tapes".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, ..Default::default() }];
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(songs), peer_albums: Some(rows), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.choices.iter().map(|(c, _)| *c).collect::<Vec<_>>(), vec![KeepChoice::Song, KeepChoice::Album, KeepChoice::Artist]);
        assert_eq!(view.choice, KeepChoice::Song);
        app.keep_pick(KeepChoice::Album);
        let sent = starts(&app.keep_start());
        assert_eq!((sent[0].1["albumArtist"].as_str(), sent[0].2), (Some("Boukmanflow"), JobScope::Album), "the found credit keys the album copy");
        // A connected server's queue item while the user's own server is
        // browsed: its own server's state, the session's reach.
        let mut own = own_app();
        let target = own.keep_track(&origin, &bare, None).unwrap();
        assert_eq!(own.keep_choices(target.clone()), vec![KeepChoice::Song]);
        let opened = own.keep_open(target);
        assert!(reach_of(&opened).iter().all(Option::is_none), "the session is that server: {opened:?}");
    }

    #[test]
    fn a_folder_row_wears_its_folder_copies_alone() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let page = MarksPage::Files("peerlib/Boukmanflow".into());
        let asks = [MarkAsk::Folder("peerlib/Boukmanflow"), MarkAsk::Folder("peerlib/Boukmanflow/Borrowed Tapes"), MarkAsk::Folder("peerlib")];
        let asked = app.keep_marks_ask(&page, &asks);
        let (seq, recs) = lookups(&asked).pop().unwrap();
        assert_eq!(recs.len(), 2, "a library's top is no folder copy");
        let folder = copy_job(80, "folder:tapes", Some("folder"), "running", B, serde_json::Value::Null);
        let album = copy_job(81, "album:tapes", Some("album"), "done", B, serde_json::json!({ "scope": "album", "counts": { "total": 1, "copied": 1, "skipped": 0, "failed": 0 } }));
        let found = |folder_key: &str, jobs: Vec<PluginJob>| JobLookup {
            key: Some("text:t".into()),
            keys: [("song".to_string(), serde_json::json!("text:t")), ("album".to_string(), serde_json::json!("album:tapes")), ("folder".to_string(), serde_json::json!(folder_key))].into_iter().collect(),
            jobs,
        };
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(vec![found("folder:bouk", vec![album.clone()]), found("folder:tapes", vec![folder, album])]) });
        assert_eq!(app.keep_folder_mark("peerlib/Boukmanflow/Borrowed Tapes"), Some(JobMark::Copying));
        assert_eq!(app.keep_folder_mark("peerlib/Boukmanflow"), None, "a folder kept as an album says so on its card, never on its row");
        assert_eq!(app.keep_page_state(), None);
        // The ping says no plug-ins: no lookups, no marks.
        let mut off = peer_app();
        off.apply_event(Event::OwnPing { server: HOST.into(), ping: Some(Box::new(Ping::default())) });
        assert!(off.keep_marks_ask(&page, &asks).is_empty());
    }

    /// The facts a window's open (or a re-ask) sent: its seq and its ask.
    fn facts_ask(effects: &[Effect]) -> (u64, KeepFactsAsk) {
        effects
            .iter()
            .find_map(|e| match e {
                Effect::Api(ApiCmd::KeepFacts { seq, ask, .. }) => Some((*seq, (**ask).clone())),
                _ => None,
            })
            .expect("the facts asked")
    }

    #[test]
    fn a_songs_album_is_found_whole_never_by_its_artists_share() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        // Split Series, its page saying its credits disagree: its song never
        // offers Album, whatever the window finds (rule 1).
        let one = peer_track("ALM/Split Series/01.mp3", "One", "ALM", "Split Series", Some("ALM"));
        let two = peer_track("Boukmanflow/Split Series/02.mp3", "Two", "Boukmanflow", "Split Series", Some("Boukmanflow"));
        let split = LibraryNode::Album { name: "Split Series".into(), artist: None, album_artist: AlbumCredit::Disagree(vec!["ALM".into(), "Boukmanflow".into()]), year: Some(2022), compilation: false };
        album_page(&mut app, split, vec![one.clone(), two.clone()]);
        let target = app.keep_track(&origin, &two, Some(Tab::Library)).unwrap();
        assert!(matches!(&target, KeepTarget::Track { album_artist: AlbumCredit::Disagree(_), .. }));
        assert_eq!(app.keep_choices(target.clone()), vec![KeepChoice::Song]);
        let opened = app.keep_open(target);
        let (seq, ask) = facts_ask(&opened);
        assert!(!ask.whole);
        // His share agrees on him, and he has albums of his own: Every album
        // by joins, Album never.
        let share = KeepSong { filepath: two.filepath.clone(), album_artist: Some("Boukmanflow".into()), ..KeepSong::default() };
        let rows = vec![ArtistAlbumRow { name: Some("Borrowed Tapes".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, ..Default::default() }];
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(vec![share.clone()]), peer_albums: Some(rows), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.choices.iter().map(|(c, _)| *c).collect::<Vec<_>>(), vec![KeepChoice::Song, KeepChoice::Artist]);
        assert_eq!(view.subject.album_artist, None);
        app.keep_close();
        // The same song off its page (Recent): its album's songs by name and
        // year alone — both artists' — so they disagree: no Album.
        app.open_library_node(LibraryNode::Recent(MoodFilter::NONE), true);
        app.apply_event(Event::Library { generation, dest: Tab::Library, node: LibraryNode::Recent(MoodFilter::NONE), data: LibraryData::Tracks(vec![two.clone()]) });
        let target = app.keep_track(&origin, &two, Some(Tab::Library)).unwrap();
        assert!(matches!(&target, KeepTarget::Track { album_artist: AlbumCredit::Unknown, .. }));
        let opened = app.keep_open(target);
        let (seq, ask) = facts_ask(&opened);
        assert_eq!((ask.whole, ask.album_artist.as_deref(), ask.album.as_deref()), (true, None, Some("Split Series")));
        let whole = vec![KeepSong { filepath: one.filepath.clone(), album_artist: Some("ALM".into()), ..KeepSong::default() }, share];
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(whole), ..KeepFacts::default() }) });
        assert_eq!(app.keep_view().unwrap().choices.iter().map(|(c, _)| *c).collect::<Vec<_>>(), vec![KeepChoice::Song]);
        app.keep_close();
        // A compilation's song off its page: the whole album agrees on
        // Various Artists — Album counts its three songs, what its copy (by
        // that credit) takes.
        let cypher = peer_track("Various Artists/Night Market Sampler/02.mp3", "Night Market Cypher", "Boukmanflow", "Night Market Sampler", Some("Various Artists"));
        let opened = app.keep_open(app.keep_track(&origin, &cypher, None).unwrap());
        let (seq, ask) = facts_ask(&opened);
        assert!(ask.whole && ask.artist.as_deref() == Some("Boukmanflow"), "its artist's albums still asked: {ask:?}");
        let sampler: Vec<KeepSong> = ["Lantern Street", "Night Market Cypher", "Paper Lanterns"]
            .iter()
            .map(|t| KeepSong { filepath: format!("peerlib/Various Artists/Night Market Sampler/{t}.mp3"), album_artist: Some("Various Artists".into()), ..KeepSong::default() })
            .collect();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(sampler), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert!(view.choices.contains(&(KeepChoice::Album, ChoiceSize::Album { songs: Fact::Known(3) })), "{:?}", view.choices);
        app.keep_pick(KeepChoice::Album);
        let sent = starts(&app.keep_start());
        assert_eq!((sent[0].1["albumArtist"].as_str(), sent[0].2), (Some("Various Artists"), JobScope::Album));
        app.keep_close();
        // An older server's songs name no credit: step 3 finds it among the
        // artist's albums, and the album's songs are asked again by it —
        // Album counts what its copy takes, waiting meanwhile.
        let clock = peer_track("Boukmanflow/Second Shift/01.mp3", "Clock In", "Boukmanflow", "Second Shift", None);
        let opened = app.keep_open(app.keep_track(&origin, &clock, None).unwrap());
        let (seq, _) = facts_ask(&opened);
        let bare = |n: usize| (0..n).map(|i| KeepSong { filepath: format!("peerlib/x/{i}.mp3"), ..KeepSong::default() }).collect::<Vec<_>>();
        let rows = vec![ArtistAlbumRow { name: Some("Second Shift".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, year: Some(2019), ..Default::default() }];
        let again = app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { album_songs: Some(bare(5)), peer_albums: Some(rows), ..KeepFacts::default() }) });
        let (songs_seq, ask) = facts_ask(&again);
        assert_eq!((ask.album.as_deref(), ask.album_artist.as_deref(), ask.artist.as_deref(), ask.whole), (Some("Second Shift"), Some("Boukmanflow"), None, false));
        assert!(app.keep_view().unwrap().choices.contains(&(KeepChoice::Album, ChoiceSize::Album { songs: Fact::Asking })));
        app.apply_event(Event::KeepFacts { seq: songs_seq, generation, facts: Box::new(KeepFacts { album_songs: Some(bare(3)), ..KeepFacts::default() }) });
        assert!(app.keep_view().unwrap().choices.contains(&(KeepChoice::Album, ChoiceSize::Album { songs: Fact::Known(3) })));
    }

    #[test]
    fn a_pages_credit_goes_to_its_own_songs_never_to_another_album_of_its_name() {
        let mut app = peer_app();
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        let mine = peer_track("Boukmanflow/Greatest Hits/01.mp3", "Hit One", "Boukmanflow", "Greatest Hits", Some("Boukmanflow"));
        let theirs = peer_track("ALM/Greatest Hits/01.mp3", "Other Hit", "ALM", "Greatest Hits", Some("ALM"));
        let node = LibraryNode::Album { name: "Greatest Hits".into(), artist: None, album_artist: AlbumCredit::Known("Boukmanflow".into()), year: Some(2019), compilation: false };
        album_page(&mut app, node.clone(), vec![mine.clone()]);
        // The page's own song, drawn there: its credit, Album at once.
        let on_page = app.keep_track(&origin, &mine, Some(Tab::Library)).unwrap();
        assert!(matches!(&on_page, KeepTarget::Track { album_artist: AlbumCredit::Known(c), .. } if c == "Boukmanflow"));
        // ALM's album of the same name — from Search, the queue, the playing
        // card, Files, even the Library pane: never Boukmanflow's credit.
        for from in [None, Some(Tab::Search), Some(Tab::Files), Some(Tab::Library)] {
            let target = app.keep_track(&origin, &theirs, from).unwrap();
            assert!(matches!(&target, KeepTarget::Track { album_artist: AlbumCredit::Unknown, .. }), "{from:?}");
            assert_eq!(app.keep_choices(target), vec![KeepChoice::Song], "{from:?}");
        }
        // The page's own song as a queue item: the queue is no page.
        assert!(matches!(app.keep_track(&origin, &mine, None), Some(KeepTarget::Track { album_artist: AlbumCredit::Unknown, .. })));
        // Their marks' recs on the page: each by its own credit.
        let page = MarksPage::Library(node);
        let (_, recs) = lookups(&app.keep_marks_ask(&page, &[MarkAsk::Song(&theirs), MarkAsk::Song(&mine)])).pop().unwrap();
        assert_eq!((recs[0]["albumArtist"].as_str(), recs[1]["albumArtist"].as_str()), (Some("ALM"), Some("Boukmanflow")));
        // Search's drilled album lends its credit to its own rows, in Search.
        let alms = LibraryNode::Album { name: "Greatest Hits".into(), artist: None, album_artist: AlbumCredit::Known("ALM".into()), year: Some(2019), compilation: false };
        app.search_stack.enter(SearchNode::Library(alms));
        app.search.set(vec![Entry::Track { label: "Other Hit".into(), track: Box::new(theirs.clone()) }]);
        assert!(matches!(app.keep_track(&origin, &theirs, Some(Tab::Search)), Some(KeepTarget::Track { album_artist: AlbumCredit::Known(c), .. }) if c == "ALM"));
        assert!(matches!(app.keep_track(&origin, &mine, Some(Tab::Search)), Some(KeepTarget::Track { album_artist: AlbumCredit::Unknown, .. })));
    }

    #[test]
    fn an_album_pages_rows_wait_for_its_credit_and_ask_with_it_its_own_ask_first() {
        let mut app = peer_app();
        let old = |title: &str| peer_track(&format!("Boukmanflow/Second Shift/{title}.mp3"), title, "Boukmanflow & ALM", "Second Shift", None);
        let node = LibraryNode::Album { name: "Second Shift".into(), artist: None, album_artist: AlbumCredit::Unknown, year: Some(2023), compilation: false };
        let tracks = vec![old("Clock In"), old("Break")];
        let asked = album_page(&mut app, node.clone(), tracks.clone());
        let Some(Effect::Api(ApiCmd::AlbumCredit { seq, generation, .. })) = asked.first() else { panic!("{asked:?}") };
        let (seq, generation) = (*seq, *generation);
        let asks: Vec<MarkAsk> = std::iter::once(MarkAsk::AlbumPage).chain(tracks.iter().map(MarkAsk::Song)).collect();
        assert!(app.keep_marks_ask(&MarksPage::Library(node), &asks).is_empty(), "nothing while its credit is asked");
        let rows = vec![ArtistAlbumRow { name: Some("Second Shift".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, year: Some(2023), ..Default::default() }];
        app.apply_event(Event::AlbumCredit { seq, generation, rows: Some(rows), refused: None });
        let page = MarksPage::Library(app.library_stack.here().clone());
        let (_, recs) = lookups(&app.keep_marks_ask(&page, &asks)).pop().expect("the page's lookup");
        assert_eq!(recs.len(), 3);
        assert!(recs[0]["album"] == "Second Shift" && recs[0].get("title").is_none(), "the page's own ask first: {recs:?}");
        assert!(recs[1..].iter().all(|rec| rec["albumArtist"] == "Boukmanflow"), "its rows carry its credit: {recs:?}");
    }

    #[test]
    fn a_step_3_answer_for_a_page_left_behind_writes_nothing_on_the_page_now_open() {
        let mut app = peer_app();
        let old = peer_track("Boukmanflow/Second Shift/01.mp3", "Clock In", "Boukmanflow", "Second Shift", None);
        let first = LibraryNode::Album { name: "Second Shift".into(), artist: None, album_artist: AlbumCredit::Unknown, year: Some(2023), compilation: false };
        let asked = album_page(&mut app, first, vec![old]);
        let Some(Effect::Api(ApiCmd::AlbumCredit { seq, generation, .. })) = asked.first() else { panic!("{asked:?}") };
        let (seq, generation) = (*seq, *generation);
        // Another album opened meanwhile, its credit known.
        album_page(&mut app, tapes_node(AlbumCredit::Known("Boukmanflow".into())), vec![]);
        let rows = vec![ArtistAlbumRow { name: Some("Second Shift".into()), album_artist: Some("ALM".into()), credit_listed: true, year: Some(2023), ..Default::default() }];
        app.apply_event(Event::AlbumCredit { seq, generation, rows: Some(rows), refused: None });
        assert_eq!(app.library_stack.here(), &tapes_node(AlbumCredit::Known("Boukmanflow".into())));
        assert_eq!(app.album_credit_words().as_deref(), Some("Boukmanflow"));
    }

    #[test]
    fn a_lookup_a_401_dropped_is_asked_again_and_its_late_answer_fills_nothing() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let tracks: Vec<Track> = (0..3).map(|i| peer_track(&format!("Boukmanflow/Borrowed Tapes/{i}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"))).collect();
        album_page(&mut app, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tracks.clone());
        let page = MarksPage::Library(app.library_stack.here().clone());
        let asks: Vec<MarkAsk> = std::iter::once(MarkAsk::AlbumPage).chain(tracks.iter().map(MarkAsk::Song)).collect();
        let (seq, recs) = lookups(&app.keep_marks_ask(&page, &asks)).pop().unwrap();
        // Any request failing (a cover, say) leaves it out. The session gone
        // bad ends it: once signed in anew the page's rows are asked again,
        // first, on the next frame.
        app.apply_event(Event::Error("cover gone".into()));
        assert!(lookups(&app.keep_marks_ask(&page, &asks)).is_empty(), "it is out still");
        app.apply_event(refused(&app));
        app.connected = true;
        let (again, recs_again) = lookups(&app.keep_marks_ask(&page, &asks)).pop().expect("asked again");
        assert_eq!(recs_again, recs);
        let kept = copy_job(62, "text:song 1", None, "done", B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }));
        let answer = |recs: &[serde_json::Value]| Ok(recs.iter().map(|rec| lookup_of(rec, std::slice::from_ref(&kept))).collect());
        app.apply_event(Event::JobsLookup { seq, generation, answer: answer(&recs) });
        assert_eq!(app.keep_song_mark(&tracks[1]), None, "the dropped lookup's late answer fills nothing");
        app.apply_event(Event::JobsLookup { seq: again, generation, answer: answer(&recs_again) });
        assert_eq!(app.keep_song_mark(&tracks[1]), Some(JobMark::Kept));
    }

    #[test]
    fn a_pages_marks_are_worked_out_as_their_jobs_change_never_as_they_are_read() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let tracks: Vec<Track> = (0..30).map(|i| peer_track(&format!("Boukmanflow/Borrowed Tapes/{i:02}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"))).collect();
        album_page(&mut app, tapes_node(AlbumCredit::Known("Boukmanflow".into())), tracks.clone());
        let page = MarksPage::Library(app.library_stack.here().clone());
        let asks: Vec<MarkAsk> = std::iter::once(MarkAsk::AlbumPage).chain(tracks.iter().map(MarkAsk::Song)).collect();
        let (seq, recs) = lookups(&app.keep_marks_ask(&page, &asks)).pop().unwrap();
        // A done every-album copy that walked 40 albums of 12 songs.
        let songs = |album: usize| serde_json::json!({ "total": 12, "skipped": [], "failed": [],
            "copied": (0..12).map(|i| serde_json::json!({ "from": format!("peerlib/Boukmanflow/A{album}/{i}.mp3"), "filepath": "copies/x.mp3" })).collect::<Vec<_>>() });
        let albums: Vec<serde_json::Value> = (0..40).map(|a| serde_json::json!({ "name": if a == 0 { "Borrowed Tapes".to_string() } else { format!("A{a}") }, "songs": songs(a) })).collect();
        let walk = serde_json::json!({ "scope": "artist", "albums": albums, "skippedAlbums": [], "songs": songs(0), "stopped": null });
        let done = copy_job(63, "artist:boukmanflow", Some("artist"), "done", B, walk);
        app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(recs.iter().map(|rec| lookup_of(rec, std::slice::from_ref(&done))).collect()) });
        let worked = app.keep_marks_worked();
        assert_eq!(worked, recs.len(), "once each, as they landed");
        for _ in 0..50 {
            for track in &tracks {
                app.keep_song_mark(track);
            }
            app.keep_page_state();
        }
        assert_eq!(app.keep_marks_worked(), worked, "reading them works out nothing");
        assert!(app.keep_marks_ask(&page, &asks).is_empty());
        assert_eq!(app.keep_marks_worked(), worked, "nor does a frame with nothing new");
        // A job that changes: the rows that hold its key, those alone.
        let song = copy_job(64, "text:song 1", None, "queued", B, serde_json::Value::Null);
        let asked = app.copies_open();
        app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![song], runner: None })) });
        assert_eq!(app.keep_marks_worked(), worked + 1);
        assert_eq!(app.keep_song_mark(&tracks[1]), Some(JobMark::Waiting));
    }

    #[test]
    fn scrolling_a_long_list_asks_its_marks_a_block_at_a_time() {
        use crate::tui::app::keep::{LOOKUP_BATCH, marks_block};
        let mut app = peer_app();
        let generation = app.session_gen();
        let walk = |app: &mut App, page: &MarksPage, own: Option<MarkAsk<'_>>, tracks: &[Track], firsts: Vec<usize>| -> usize {
            let mut sent = 0;
            for first in firsts {
                let block = marks_block(first, 30, tracks.len());
                let asks: Vec<MarkAsk> = own.into_iter().chain(tracks[block].iter().map(MarkAsk::Song)).collect();
                for (seq, recs) in lookups(&app.keep_marks_ask(page, &asks)) {
                    assert!(recs.len() <= LOOKUP_BATCH);
                    sent += 1;
                    app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(recs.iter().map(|rec| lookup_of(rec, &[])).collect()) });
                }
            }
            sent
        };
        let recent: Vec<Track> = (0..2000).map(|i| peer_track(&format!("Boukmanflow/Recent/{i:04}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", None)).collect();
        // A row at a time, each lookup answered at once (a LAN server).
        let page = MarksPage::Library(LibraryNode::Recent(MoodFilter::NONE));
        assert!(walk(&mut app, &page, None, &recent, (0..1970).collect()) <= 21);
        // The wheel's steps of 3, on a genre's page.
        let page = MarksPage::Library(LibraryNode::Genre("Hip-Hop".into(), GenreSource::Tag));
        assert!(walk(&mut app, &page, None, &recent, (0..1970).step_by(3).collect()) <= 21);
        // Files, a folder of 1,000, its own ask first.
        let files: Vec<Track> = recent[..1000].to_vec();
        let page = MarksPage::Files("peerlib/Boukmanflow/Recent".into());
        assert!(walk(&mut app, &page, Some(MarkAsk::Folder("peerlib/Boukmanflow/Recent")), &files, (0..970).collect()) <= 11);
        // The blocks: whole ones holding what is on screen, never past the end.
        assert_eq!(marks_block(0, 30, 2000), 0..99);
        assert_eq!(marks_block(80, 30, 2000), 0..198);
        assert_eq!(marks_block(1990, 30, 2000), 1980..2000);
        assert_eq!(marks_block(0, 0, 2000), 0..0);
    }

    #[test]
    fn a_copy_that_ends_asks_again_only_the_rows_the_page_lists_again() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let tracks: Vec<Track> = (0..300).map(|i| peer_track(&format!("Boukmanflow/Recent/{i:03}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", None)).collect();
        let page = MarksPage::Library(LibraryNode::Recent(MoodFilter::NONE));
        let asks: Vec<MarkAsk> = tracks.iter().map(MarkAsk::Song).collect();
        // Every row listed and answered, each holding an artist copy still
        // running.
        let running = copy_job(66, "artist:boukmanflow", Some("artist"), "running", B, serde_json::Value::Null);
        loop {
            let asked = lookups(&app.keep_marks_ask(&page, &asks));
            let Some((seq, recs)) = asked.into_iter().next() else { break };
            app.apply_event(Event::JobsLookup { seq, generation, answer: Ok(recs.iter().map(|rec| lookup_of(rec, std::slice::from_ref(&running))).collect()) });
        }
        // It ends (the poll): every row that held it goes stale, none asked.
        let stirred = app.keep_marks_stirred();
        app.keep_watch(KeepWatch::Room);
        let polled = app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(5));
        let mut done = running.clone();
        done.state = crate::api::types::JobState::Done;
        app.apply_event(Event::Jobs { seq: job_asks(&polled)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![done], runner: None })) });
        assert!(app.keep_marks_stirred() > stirred);
        // The page lists the block on screen: those rows alone are asked.
        let shown: Vec<MarkAsk> = tracks[..99].iter().map(MarkAsk::Song).collect();
        let again = lookups(&app.keep_marks_ask(&page, &shown));
        assert_eq!(again.iter().map(|(_, recs)| recs.len()).collect::<Vec<_>>(), vec![99]);
    }

    /// A copy cleared elsewhere (the web app's Clear finished) leaves the
    /// list this client polls while another copy runs: a page's row that
    /// shows it is asked again, and its mark goes with the answer. Asked,
    /// never dropped on the list's word alone: the list stops at the
    /// newest hundred, and a copy pushed off its end is still the row's.
    #[test]
    fn a_copy_the_server_lists_no_more_is_asked_again_where_a_page_shows_it() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let here = "peerlib/Boukmanflow/Borrowed Tapes";
        let songs: Vec<Track> = (0..2).map(|i| peer_track(&format!("Boukmanflow/Borrowed Tapes/{i}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", None)).collect();
        let page = MarksPage::Files(here.into());
        let asks = [MarkAsk::Folder(here), MarkAsk::Song(&songs[0]), MarkAsk::Song(&songs[1])];
        let stopped = copy_job(70, &format!("folder:{}", here.to_lowercase()), Some("folder"), "done", B,
            serde_json::json!({ "scope": "folder", "counts": { "total": 3, "copied": 1, "skipped": 0, "failed": 2 }, "stopped": "quota" }));
        let running = copy_job(71, "text:song 1", None, "running", B, serde_json::Value::Null);
        let start = crate::clock::Instant::now();
        app.keep_watch(KeepWatch::Room);
        let polled = |app: &mut App, after: u64, jobs: Vec<PluginJob>| {
            let asked = app.tick_at(start + std::time::Duration::from_secs(after));
            app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs, runner: None })) })
        };
        let asked = app.keep_marks_ask(&page, &asks);
        answer_lookup(&mut app, &asked, &[running.clone(), stopped.clone()]);
        polled(&mut app, 10, vec![running.clone(), stopped.clone()]);
        assert_eq!((app.keep_page_state(), app.keep_song_mark(&songs[1])), (Some(JobMark::Stopped), Some(JobMark::Copying)));
        let stirred = app.keep_marks_stirred();
        polled(&mut app, 20, vec![running.clone(), stopped.clone()]);
        assert_eq!(app.keep_marks_stirred(), stirred, "a list that says the same asks nothing");
        // Cleared elsewhere, the other copy still running.
        polled(&mut app, 30, vec![running.clone()]);
        assert!(app.keep_marks_stirred() > stirred, "the page lists its rows again");
        let again = app.keep_marks_ask(&page, &asks);
        assert_eq!(lookups(&again)[0].1.len(), 1, "the open folder's alone: the song's copy is listed still");
        answer_lookup(&mut app, &again, std::slice::from_ref(&running));
        assert_eq!((app.keep_page_state(), app.keep_song_mark(&songs[1])), (None, Some(JobMark::Copying)));
        polled(&mut app, 40, vec![running]);
        assert!(app.keep_marks_ask(&page, &asks).is_empty(), "asked once");
    }

    /// The same of a copy cleared here, in the Copies list over the page: the
    /// page said how it had ended until it was left. One pushed off the
    /// list's end is cleared with the rest, though this client's own list
    /// never had it.
    #[test]
    fn a_copy_cleared_here_is_asked_again_where_a_page_shows_it() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let here = "peerlib/Boukmanflow/Borrowed Tapes";
        let songs: Vec<Track> = (0..2).map(|i| peer_track(&format!("Boukmanflow/Borrowed Tapes/{i}.mp3"), &format!("Song {i}"), "Boukmanflow", "Borrowed Tapes", None)).collect();
        let page = MarksPage::Files(here.into());
        let asks = [MarkAsk::Folder(here), MarkAsk::Song(&songs[0]), MarkAsk::Song(&songs[1])];
        let stopped = copy_job(70, &format!("folder:{}", here.to_lowercase()), Some("folder"), "done", B,
            serde_json::json!({ "scope": "folder", "counts": { "total": 3, "copied": 1, "skipped": 0, "failed": 2 }, "stopped": "quota" }));
        let kept = copy_job(60, "text:song 0", None, "done", B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }));
        let running = copy_job(71, "text:song 1", None, "running", B, serde_json::Value::Null);
        app.keep_watch(KeepWatch::Room);
        let asked = app.keep_marks_ask(&page, &asks);
        answer_lookup(&mut app, &asked, &[running.clone(), stopped.clone(), kept]);
        let list = app.tick_at(crate::clock::Instant::now() + std::time::Duration::from_secs(10));
        app.apply_event(Event::Jobs { seq: job_asks(&list)[0], generation, answer: Ok(Box::new(PluginJobList { jobs: vec![running.clone(), stopped], runner: None })) });
        let marks = |app: &App| (app.keep_page_state(), app.keep_song_mark(&songs[0]), app.keep_song_mark(&songs[1]));
        assert_eq!(marks(&app), (Some(JobMark::Stopped), Some(JobMark::Kept), Some(JobMark::Copying)));
        app.apply_event(Event::JobsCleared { generation, answer: Ok(2) });
        let again = app.keep_marks_ask(&page, &asks);
        assert_eq!(lookups(&again).iter().map(|(_, recs)| recs.len()).collect::<Vec<_>>(), [2], "the two that ended");
        answer_lookup(&mut app, &again, std::slice::from_ref(&running));
        assert_eq!(marks(&app), (None, None, Some(JobMark::Copying)));
    }

    /// A connected server is read over a tunnel of its own while the user's
    /// own server, reached by Quick Connect, is being dialled anew. The
    /// window asked the connected one what the user has, so nothing was
    /// missing; and Keep a copy's buttons and Copies' did nothing, and said
    /// nothing.
    #[test]
    fn a_press_says_so_while_the_own_server_is_out_of_reach() {
        let no_answer = |failure: &PluginFailure| matches!(failure, PluginFailure::Unreachable(_));
        let mut app = peer_app();
        let failed = copy_job(70, "text:song 1", None, "failed", B, serde_json::Value::Null);
        let moving = copy_job(71, "text:song 2", None, "running", B, serde_json::Value::Null);
        let asked = app.copies_open();
        let (seq, generation) = (job_asks(&asked)[0], app.session_gen());
        app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs: vec![failed, moving], runner: None })) });
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        let song = peer_track("Boukmanflow/Borrowed Tapes/3.mp3", "Song 3", "Boukmanflow", "Borrowed Tapes", Some("Boukmanflow"));
        let target = app.keep_track(&origin, &song, None).unwrap();
        let near = app.keep_open(target.clone());
        assert!(!facts_ask(&near).1.own_away);
        app.keep_close();

        // Out of reach: its peer is in the list still.
        let own = app.servers.iter().position(|s| s.id == HOST).unwrap();
        let own = app.servers.remove(own);
        let bare = Track { metadata: TrackMetadata::default(), ..song.clone() };
        app.keep_open(app.keep_track(&origin, &bare, None).unwrap());
        assert!(facts_ask(&app.keep_track_info_landed(&song)).1.own_away, "nor once a song's tags are known");
        app.keep_close();
        let opened = app.keep_open(target);
        assert!(facts_ask(&opened).1.own_away, "{opened:?}");
        assert!(app.keep_start().is_empty());
        let stage = app.keep_view().unwrap().stage;
        assert!(matches!(&stage, KeepStage::Refused { failure, verb: Some(_) } if no_answer(failure)), "{stage:?}");
        assert!(app.copies_act(70).is_empty());
        assert!(matches!(app.keep_take_note(), Some(KeepNote::StartFailed(failure)) if no_answer(&failure)), "a retry");
        assert!(app.copies_act(71).is_empty());
        assert!(matches!(app.keep_take_note(), Some(KeepNote::CancelFailed(failure)) if no_answer(&failure)), "a cancel");
        assert!(app.copies_clear().is_empty());
        assert!(matches!(app.keep_take_note(), Some(KeepNote::ClearFailed(failure)) if no_answer(&failure)), "a clear");
        let (sent, seq) = app.keep_dest_save(None);
        assert!(sent.is_empty() && app.keep_dest_saving().is_none());
        assert!(matches!(app.keep_dest_take_saved(), Some((of, Err(failure))) if Some(of) == seq && no_answer(&failure)), "a save");

        // It is back, and the same press goes out.
        app.servers.push(own);
        assert_eq!(starts(&app.keep_start()).len(), 1);
    }

    /// The list out as Clear finished is answered, or a Retry, was read
    /// before it. Taken after it, it brought every cleared copy back, with
    /// nothing running that would ask again; and it took the new copy off
    /// the list, and put the failed one it is made after back there.
    #[test]
    fn a_list_asked_before_a_clear_or_a_retry_is_let_go_by() {
        let failed = copy_job(70, "text:song 1", None, "failed", B, serde_json::Value::Null);
        let answered = |app: &mut App, asked: &[Effect], jobs: Vec<PluginJob>| {
            let (seq, generation) = (job_asks(asked)[0], app.session_gen());
            app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs, runner: None })) });
        };
        let listed = |app: &App| app.copies_rows().iter().map(|row| row.job.id).collect::<Vec<_>>();
        let over_a_list = || {
            let mut app = peer_app();
            let asked = app.copies_open();
            answered(&mut app, &asked, vec![failed.clone()]);
            assert_eq!(listed(&app), [70]);
            let before = app.copies_open();
            (app, before)
        };

        let (mut app, before) = over_a_list();
        app.copies_clear();
        let generation = app.session_gen();
        let anew = app.apply_event(Event::JobsCleared { generation, answer: Ok(1) });
        answered(&mut app, &before, vec![failed.clone()]);
        assert!(listed(&app).is_empty(), "cleared");
        answered(&mut app, &anew, Vec::new());
        assert!(listed(&app).is_empty() && app.keep.book.asking.is_none());
        // The clear has its answer: a 401 from here on is another ask's.
        app.session.token = Some("guest".into());
        app.apply_event(Event::Unauthorized { token: Some("tok".into()) });
        assert!(app.keep_take_note().is_none());

        let (mut app, before) = over_a_list();
        let retry = app.copies_act(70);
        let job = copy_job(71, "text:song 1", None, "queued", B, serde_json::Value::Null);
        let anew = land_start(&mut app, &retry, Ok(JobStarted { job: job.clone(), created: true }));
        answered(&mut app, &before, vec![failed.clone()]);
        assert_eq!(listed(&app), [71], "the one it is made after is old news");
        answered(&mut app, &anew, vec![job, failed.clone()]);
        assert_eq!(listed(&app), [71]);
    }

    /// A page's row may still wait for its first answer as a copy ends or is
    /// cleared, and that answer was read before: it said nothing of the copy,
    /// or drew the one just cleared, until the page was opened anew.
    #[test]
    fn a_row_still_waiting_for_its_answer_is_asked_again_too() {
        let here = "peerlib/Boukmanflow/Borrowed Tapes";
        let song = peer_track("Boukmanflow/Borrowed Tapes/1.mp3", "Song 1", "Boukmanflow", "Borrowed Tapes", None);
        let (page, asks) = (MarksPage::Files(here.into()), [MarkAsk::Folder(here), MarkAsk::Song(&song)]);
        let job = |state: &str| copy_job(71, "text:song 1", None, state, B, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }));
        let list = |app: &mut App, jobs: Vec<PluginJob>| {
            let asked = app.copies_try_again();
            let (seq, generation) = (job_asks(&asked)[0], app.session_gen());
            app.apply_event(Event::Jobs { seq, generation, answer: Ok(Box::new(PluginJobList { jobs, runner: None })) });
        };

        let mut app = peer_app();
        list(&mut app, vec![job("running")]);
        let first = app.keep_marks_ask(&page, &asks);
        list(&mut app, vec![job("done")]);
        answer_lookup(&mut app, &first, &[]);
        assert_eq!(app.keep_song_mark(&song), None, "read before it was there");
        let again = app.keep_marks_ask(&page, &asks);
        answer_lookup(&mut app, &again, &[job("done")]);
        assert_eq!(app.keep_song_mark(&song), Some(JobMark::Kept));
        list(&mut app, vec![job("done")]);
        assert!(app.keep_marks_ask(&page, &asks).is_empty(), "a list that says the same asks nothing");
        let mut app = peer_app();
        let first = app.keep_marks_ask(&page, &asks);
        list(&mut app, vec![job("done")]);
        answer_lookup(&mut app, &first, &[job("done")]);
        assert!(app.keep_marks_ask(&page, &asks).is_empty(), "nor does one that takes nothing away");

        let mut app = peer_app();
        let first = app.keep_marks_ask(&page, &asks);
        let generation = app.session_gen();
        app.apply_event(Event::JobsCleared { generation, answer: Ok(1) });
        answer_lookup(&mut app, &first, &[job("done")]);
        let again = app.keep_marks_ask(&page, &asks);
        answer_lookup(&mut app, &again, &[]);
        assert_eq!(app.keep_song_mark(&song), None, "cleared");
    }

    /// A lookup and the list are asked apart, and either may land after the
    /// other though it was read before it. What is newer stands: an ended
    /// copy was drawn as copying until the next list, and one whose end had
    /// been said was seen live again, so that list said it a second time.
    #[test]
    fn the_newer_of_a_lookup_and_the_list_stands() {
        let here = "peerlib/Boukmanflow/Borrowed Tapes";
        let song = peer_track("Boukmanflow/Borrowed Tapes/1.mp3", "Song 1", "Boukmanflow", "Borrowed Tapes", None);
        let (page, asks) = (MarksPage::Files(here.into()), [MarkAsk::Song(&song)]);
        let result = serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } });
        let running = PluginJob { updated_at: Some(1_000), ..copy_job(71, "text:song 1", None, "running", B, serde_json::Value::Null) };
        let done = PluginJob { updated_at: Some(2_000), finished_at: Some(2_000), ..copy_job(71, "text:song 1", None, "done", B, result) };
        let list = |app: &mut App, job: &PluginJob| {
            let asked = app.copies_try_again();
            let (seq, generation) = (job_asks(&asked)[0], app.session_gen());
            let answer = Ok(Box::new(PluginJobList { jobs: vec![job.clone()], runner: None }));
            app.apply_event(Event::Jobs { seq, generation, answer });
            app.keep_take_news().len()
        };

        let mut app = peer_app();
        assert_eq!(list(&mut app, &running), 0);
        let asked = app.keep_marks_ask(&page, &asks);
        answer_lookup(&mut app, &asked, std::slice::from_ref(&done));
        assert_eq!(app.keep_song_mark(&song), Some(JobMark::Kept), "the list is the older");
        assert_eq!(list(&mut app, &done), 1, "its end is said");

        let mut app = peer_app();
        assert_eq!(list(&mut app, &running), 0);
        let asked = app.keep_marks_ask(&page, &asks);
        assert_eq!(list(&mut app, &done), 1);
        answer_lookup(&mut app, &asked, std::slice::from_ref(&running));
        assert_eq!(app.keep_song_mark(&song), Some(JobMark::Kept), "the lookup is the older");
        assert_eq!(list(&mut app, &done), 0, "said once");
    }

    /// With no copy running nothing asks the list, so what this client
    /// remembers of a copy cleared elsewhere stays: it was put over every
    /// answer that no longer named the copy, on each visit to its page. What
    /// an answer was too early for still goes over it: a copy running, and
    /// how one it names has ended since.
    #[test]
    fn a_finished_copy_an_answer_does_not_name_is_gone() {
        let mut app = peer_app();
        let generation = app.session_gen();
        let here = "peerlib/Boukmanflow/Borrowed Tapes";
        let song = peer_track("Boukmanflow/Borrowed Tapes/1.mp3", "Song 1", "Boukmanflow", "Borrowed Tapes", None);
        let page = MarksPage::Files(here.into());
        let asks = [MarkAsk::Folder(here), MarkAsk::Song(&song)];
        let folder = |state: &str, result| copy_job(70, &format!("folder:{}", here.to_lowercase()), Some("folder"), state, B, result);
        let stopped = folder("done", serde_json::json!({ "scope": "folder", "counts": { "total": 3, "copied": 1, "skipped": 0, "failed": 2 }, "stopped": "quota" }));
        let running = copy_job(71, "text:song 1", None, "running", B, serde_json::Value::Null);
        let visit = |app: &mut App, named: &[PluginJob]| {
            let above = "peerlib/Boukmanflow";
            let elsewhere = app.keep_marks_ask(&MarksPage::Files(above.into()), &[MarkAsk::Folder(above)]);
            answer_lookup(app, &elsewhere, &[]);
            let asked = app.keep_marks_ask(&page, &asks);
            answer_lookup(app, &asked, named);
            (app.keep_page_state(), app.keep_song_mark(&song))
        };
        let listed = |app: &mut App, jobs: Vec<PluginJob>| {
            let asked = app.copies_try_again();
            app.apply_event(Event::Jobs { seq: job_asks(&asked)[0], generation, answer: Ok(Box::new(PluginJobList { jobs, runner: None })) });
        };
        listed(&mut app, vec![stopped.clone()]);
        assert_eq!(visit(&mut app, std::slice::from_ref(&stopped)), (Some(JobMark::Stopped), None));
        assert_eq!(visit(&mut app, &[]), (None, None), "cleared in the web app");
        listed(&mut app, vec![running, stopped]);
        let before = folder("running", serde_json::Value::Null);
        assert_eq!(visit(&mut app, &[before]), (Some(JobMark::Stopped), Some(JobMark::Copying)));
    }

    #[test]
    fn a_folder_of_exactly_the_cap_is_no_cap() {
        let mut app = peer_app();
        let generation = app.session_gen();
        app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(capped(9))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        let opened = app.keep_open(app.keep_folder("peerlib/Boukmanflow").unwrap());
        let (seq, _) = facts_ask(&opened);
        let nine = (1..=9).map(|i| format!("peerlib/Boukmanflow/{i}.mp3")).collect();
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { folder_files: Some(nine), ..KeepFacts::default() }) });
        let view = app.keep_view().unwrap();
        assert_eq!(view.cap, None, "exceeds, not reaches (spec §6.5.5)");
        assert!(matches!(view.stage, KeepStage::Choose { verb: Some(KeepVerb::Folder), .. }));
    }

    #[test]
    fn the_discover_rooms_windows_never_say_what_an_artist_copy_leaves_out() {
        let (mut app, _) = ready_room();
        let generation = app.session_gen();
        let late = row_at(&app, "Late Train Verse");
        let opened = app.keep_open(KeepTarget::Row { group: late.0, row: late.1 });
        let (seq, _) = facts_ask(&opened);
        let rows = vec![
            ArtistAlbumRow { name: Some("Borrowed Tapes".into()), album_artist: Some("Boukmanflow".into()), credit_listed: true, ..Default::default() },
            ArtistAlbumRow { name: Some("Night Market Sampler".into()), album_artist: Some("Various Artists".into()), artists: vec!["Boukmanflow".into()], credit_listed: true, compilation: true, ..Default::default() },
        ];
        app.apply_event(Event::KeepFacts { seq, generation, facts: Box::new(KeepFacts { peer_albums: Some(rows), ..KeepFacts::default() }) });
        app.keep_pick(KeepChoice::Artist);
        let view = app.keep_view().unwrap();
        assert_eq!((view.choice, view.left_out), (KeepChoice::Artist, None), "spec §6: the Discover room's windows as built");
    }

    #[test]
    fn a_queue_items_own_server_is_asked_when_its_sheet_opens_and_its_row_stands_next_time() {
        // The session on another own server, never on the item's.
        let mut app = connected_app();
        app.session.server = "http://other:3000".into();
        app.session.server_id = "http://other:3000".into();
        app.capabilities.discovery_plugins = true;
        app.servers = book();
        app.servers.push(KnownServer { id: "http://other:3000".into(), name: "Other".into(), token: Some("o".into()), username: None, self_signed: false, peer: None, pairing: None, dj: Default::default() });
        app.keep_sync();
        let origin = Origin { server: HOST.into(), peer: Some(B) };
        let late = peer_track("Boukmanflow/Borrowed Tapes/02.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", None);
        assert!(app.keep_choices(app.keep_track(&origin, &late, None).unwrap()).is_empty(), "nothing known of its server");
        // Its sheet opens: its own server's flags (a probe ping), then its gate.
        let pinged = app.keep_ask_owner(&origin);
        let Some(Effect::Api(ApiCmd::OwnPing { server, .. })) = pinged.first() else { panic!("{pinged:?}") };
        assert_eq!(server, HOST);
        assert!(app.keep_ask_owner(&origin).is_empty(), "one ask at a time");
        let ping = Ping { discovery_plugins: true, no_upload: Some(false), ..Ping::default() };
        let asked = app.apply_event(Event::OwnPing { server: HOST.into(), ping: Some(Box::new(ping)) });
        let Some(Effect::Api(ApiCmd::KeepGate { generation, reach })) = asked.iter().find(|e| matches!(e, Effect::Api(ApiCmd::KeepGate { .. }))) else { panic!("{asked:?}") };
        assert_eq!(reach.as_ref().map(|r| (r.base.as_str(), r.peer)), Some((HOST, None)));
        assert_eq!(app.keep.owner, "http://other:3000", "the session's own state in front");
        app.apply_event(Event::KeepGate { generation: *generation, plugins: Ok(Box::new(capped(1000))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
        // The next time its sheet opens: its row.
        assert_eq!(app.keep_choices(app.keep_track(&origin, &late, None).unwrap()), vec![KeepChoice::Song]);
        assert!(app.keep_ask_owner(&origin).is_empty(), "asked once");
    }

    /// The ping that asks a queued song's own server says as well that it
    /// hands out direct access: its connected server came up on a tunnel of
    /// its own, and ten seconds on the own server's was let go. The song's
    /// sheet went on offering Keep a copy, and every press of it said that
    /// the server had not answered.
    #[test]
    fn a_queued_songs_own_server_keeps_its_tunnel_while_a_copy_can_be_asked_of_it() {
        const OTHER: &str = "http://other:3000";
        const OWN: &str = "http://127.0.0.1:4242";
        let shed = crate::config::peer_identity(FARAWAY, 7);
        let start = crate::clock::Instant::now();
        // What its ping says of copies, and whether its tunnel is let go.
        for (copies, let_go) in [(true, false), (false, true)] {
            let mut app = connected_app();
            app.session.server = OTHER.into();
            app.session.server_id = OTHER.into();
            let known = |id: &str, name: &str, peer: Option<(String, i64)>| KnownServer { id: id.into(), name: name.into(), token: None, username: None, self_signed: false, peer, pairing: None, dj: Default::default() };
            app.servers = vec![known(OTHER, "Other", None), faraway(), known(&shed, "Shed", Some((FARAWAY.into(), 7)))];
            app.keep_sync();
            let origin = Origin { server: FARAWAY.into(), peer: Some(7) };
            let late = peer_track("Boukmanflow/Borrowed Tapes/02.mp3", "Late Train Verse", "Boukmanflow", "Borrowed Tapes", None);
            app.queue.push(Queued { dj: None, origin: origin.clone(), track: late.clone() });
            app.tick_at(start);
            app.apply_event(Event::TunnelUp { id: FARAWAY.into(), local_url: OWN.into(), local_token: "lt".into() });

            // The song's sheet opens: the ping, and the gate behind it.
            assert!(matches!(app.keep_ask_owner(&origin)[..], [Effect::Api(ApiCmd::OwnPing { .. }), ..]));
            let ping = Ping { discovery_plugins: copies, no_upload: Some(false), federation_direct: true, ..Ping::default() };
            for effect in app.apply_event(Event::OwnPing { server: FARAWAY.into(), ping: Some(Box::new(ping)) }) {
                if let Effect::Api(ApiCmd::KeepGate { generation, .. }) = effect {
                    app.apply_event(Event::KeepGate { generation, plugins: Ok(Box::new(capped(1000))), destination: Some(Ok(Box::new(destination(Some("copies"))))) });
                }
            }
            // Its connected server comes up on a tunnel of its own.
            assert_eq!(direct_asks(&app.tick_at(start + secs(1))), [(7, false)]);
            app.apply_event(Event::DirectAccess { parent: FARAWAY.into(), id: 7, answer: crate::api::types::DirectAnswer::Granted(guest("S1", 60, 86_340)) });
            assert!(app.tick_at(start + secs(2)).iter().any(|e| matches!(e, Effect::Api(ApiCmd::TunnelOpen { id, .. }) if *id == shed)));
            app.apply_event(Event::TunnelUp { id: shed.clone(), local_url: "http://127.0.0.1:6000".into(), local_token: "lt".into() });

            let mut effects = app.tick_at(start + secs(3));
            effects.extend(app.tick_at(start + secs(60)));
            assert_eq!(effects.contains(&Effect::Api(ApiCmd::TunnelClose { id: FARAWAY.into() })), let_go, "copies: {copies}");
            if copies {
                app.keep_open(app.keep_track(&origin, &late, None).unwrap());
                let sent = app.keep_start();
                let asked = sent.iter().find_map(|e| match e {
                    Effect::Api(ApiCmd::JobStart { reach: Some(reach), .. }) => Some((reach.base.as_str(), reach.peer)),
                    _ => None,
                });
                assert_eq!(asked, Some((OWN, None)), "{sent:?}");
            }
        }
    }
}
