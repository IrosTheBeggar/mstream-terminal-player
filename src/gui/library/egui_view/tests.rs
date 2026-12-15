//! The list rooms drawn by egui, headless: their face alone, on the rig the
//! browse rooms' faces share (`browse::egui_view::tests`), handed a view
//! read off a Gui the cells drew, or one built by hand where a measure is
//! the point.

use egui::{FontId, Pos2, Stroke};

use super::*;
use crate::api::types::{Genre, GenreList, GenreSource, MoodFilter, MoodLevel, MoodScale};
use crate::gui::browse::egui_view::tests::*;
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{LISTS, artists, frame_gui, genres, land, list_gui, relaxed, songs};
use crate::gui::moods::{self, RoomMoods};
use crate::gui::window::studio::Pal;
use crate::gui::{ARTISTS_NAV, GENRES_NAV, Gui, LAST_PLAYED_NAV, List, NAV, RATED_NAV, RECENT_NAV, RowVerb, discover, middle};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::worker::LibraryData;

impl Face for ListsView<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        super::show(ui, self, cx)
    }
}

/// The room's view of `gui` as its frame was last drawn.
fn room(gui: &Gui) -> ListsView<'_> {
    match middle::view(gui).and_then(|frame| frame.room) {
        Some(RoomView::Lists(view)) => view,
        _ => panic!("a list room drawn by egui"),
    }
}

/// Line one of the room `name` at its list, with `count` and, while they are
/// `offered`, the mood Filters' opener, over nothing else; built by hand.
fn root(name: &str, offered: bool, count: &str) -> ListsView<'static> {
    let head = Head { way: Way::Root { opener: offered }, count: Some(count.into()) };
    ListsView { name: name.into(), head: Some(head), controls: None, lines: usize::from(offered), mood: None, letters: None }
}

/// The opener's press.
const FILTERS: Act = Act::Mood(MoodAct::Open { key: false });

/// The pointer's look on a word of line one: its face, its ink, and whether
/// the pass shows the hand.
fn lit(shot: &Shot, words: &str) -> (FontId, egui::Color32, bool) {
    let drawn = shot.text(words);
    (drawn.font, drawn.ink, shot.hand())
}

// ── Line one ───────────────────────────────────────────────────────────────

/// Line one of each room at its list stands where the boards put it: the
/// room's name at its left in the semibold and the text colour, the count
/// dim, its figures in the monospace, ending 8 in from the room's right, on
/// one baseline. Artists, Recent and Rated on a server with mood scores have
/// the Filters' opener 16 after the name, dim, 20 points tall and as wide as
/// in the semibold it lights in: under the pointer in the text colour and
/// the semibold, with the hand and no fill, nothing on the line moving, and
/// no tooltip after the dwell; a press opens the Filters. Genres and the
/// play lists never have one, nor any room on a server without scores. While
/// the list loads with nothing on screen there is no count, and a filter
/// makes it "n of m". Guards an opener drawn where a press would do nothing,
/// and a count of a list still on its way.
#[test]
fn line_one_stands_a_rooms_name_its_opener_and_its_count_where_the_boards_put_them() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let baseline = rig.baseline(ONE);
    let word = t!("gui.moods.mood").to_string();
    for nav in LISTS {
        for scores in [false, true] {
            let name = NAV[nav].label();
            let what = format!("{name}, mood scores {scores}");
            let data = match nav {
                ARTISTS_NAV => artists(3),
                GENRES_NAV => genres(&[("ambient", 4), ("techno", 9), ("jazz", 2)]),
                _ => songs(3),
            };
            let mut gui = list_gui(nav, data);
            gui.app.capabilities.mood_filters = scores;
            drawn(&mut gui);
            let view = room(&gui);
            let shot = rig.rest(&view, AWAY);
            let title = shot.text(&name);
            assert!(near(title.rect.min.x, LEFT) && title.font == strong(13.0) && title.ink == pal.text, "{what}: its name: {title:?}");
            let count = shot.text("3 items");
            assert!(near(count.rect.max.x, END) && count.font == mono(12.0), "{what}: ending 8 in, its figures in the monospace: {count:?}");
            assert!(count.inks.iter().all(|ink| *ink == pal.dim), "{what}: dim: {count:?}");
            let offered = scores && [ARTISTS_NAV, RECENT_NAV, RATED_NAV].contains(&nav);
            assert_eq!((shot.has(&word), shot.spot(&FILTERS).is_some()), (offered, offered), "{what}: the opener");
            assert_eq!(shot.line(ONE).len(), 2 + usize::from(offered), "{what}: nothing else on the line: {:?}", shot.line(ONE));
            for text in shot.line(ONE) {
                assert!(near(text.baseline, baseline), "{what}: {:?} on line one's baseline {baseline}: {}", text.words, text.baseline);
            }
            if !offered {
                continue;
            }
            let opener = shot.text(&word);
            assert!(near(opener.rect.min.x, title.rect.max.x + 16.0) && opener.font == body(13.0) && opener.ink == pal.dim, "{what}: {opener:?}");
            let spot = egui::Rect::from_x_y_ranges(opener.rect.min.x..=opener.rect.min.x + rig.width(&word, strong(13.0)), ONE);
            assert!(shot.spot(&FILTERS).is_some_and(|rect| same(rect, spot)), "{what}: its box, in the semibold: {:?}", shot.spot(&FILTERS));

            let at = spot.center();
            let hot = rig.rest(&view, at);
            assert_eq!(lit(&hot, &word), (strong(13.0), pal.text, true), "{what}: lit");
            assert!(hot.fills(pal.raised).is_empty(), "{what}: no fill");
            let places = |shot: &Shot| shot.line(ONE).into_iter().map(|text| (text.words, text.rect.min.x)).collect::<Vec<_>>();
            assert_eq!(places(&hot), places(&shot), "{what}: nothing moves");
            rig.dwell();
            let still = rig.pass(&view, Vec::new());
            assert!(still.out.tip.is_none() && still.out.wake.is_none(), "{what}: no tooltip");
            assert_eq!(rig.press(&view, at).presses, [(at, FILTERS)], "{what}: its press");
        }
    }

    // No count while the list loads with nothing on screen; n of m under a
    // filter.
    let mut gui = frame_gui(0);
    gui.act(Act::Nav(ARTISTS_NAV));
    drawn(&mut gui);
    assert!(gui.app.library.loading);
    let shot = rig.rest(&room(&gui), AWAY);
    assert!(shot.line(ONE).iter().all(|text| !text.words.contains(char::is_numeric)), "no count: {:?}", shot.line(ONE));
    land(&mut gui, artists(3));
    gui.app.library.apply_filter("art".into());
    drawn(&mut gui);
    assert!(rig.rest(&room(&gui), AWAY).has("1 of 3"), "the filter's count");
}

/// Inside a genre line one is the way back, one button of the kit's back
/// chevron in back's slot and "Genres" after it, both dim; then the small
/// solid pointer 8 after the word's width in the semibold and the genre 6
/// after that, both in the text colour, the genre in the semibold; and the
/// count at the right. The pointer on the chevron or on the word lights both,
/// the word in the semibold, with the hand, and moves nothing; a press on
/// either goes back; one on the pointer or the genre is nobody's; there is
/// no tooltip. A long name is cut with an ellipsis, at the whole points, 16
/// points before the count, and while the songs are on their way, with no
/// count, 8 in from the room's right. A name with a line break in it is one
/// line. Guards a genre that shifts as the way back lights, and a name cut
/// short for a count that is not there.
#[test]
fn inside_a_genre_line_one_is_the_way_back_and_the_genres_name() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let long = "Psychedelic post-progressive chamber folk\nfrom the far side of the moon and back again";
    let genre = |name: &str| Genre { name: name.into(), track_count: Some(2) };
    let mut gui = list_gui(GENRES_NAV, LibraryData::Genres(GenreList { genres: vec![genre("Techno"), genre(long)], ..GenreList::default() }));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut gui, songs(2));
    drawn(&mut gui);
    let view = room(&gui);
    let shot = rig.rest(&view, AWAY);
    let back = t!("gui.nav.genres").to_string();
    let back_end = AFTER_BACK + rig.width(&back, strong(13.0));

    let slot = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, ONE);
    let chevron = egui::Rect::from_min_max(pos2(LEFT + 8.0, 34.5), pos2(LEFT + 11.5, 41.5));
    let mark = shot.inked_in(slot);
    assert!(matches!(mark[..], [(rect, Some(w), ink)] if same(rect, chevron) && w == 1.5 && ink == pal.dim), "back's chevron, dim: {mark:?}");
    let word = shot.text(&back);
    assert!(near(word.rect.min.x, AFTER_BACK) && word.font == body(13.0) && word.ink == pal.dim, "the word 24 in, dim: {word:?}");
    let step = shot.inked_in(egui::Rect::from_x_y_ranges(back_end..=back_end + 21.0, ONE));
    let small = |rect: egui::Rect| near(rect.width(), 3.5) && near(rect.height(), 6.0) && near(rect.min.x, back_end + 8.0 + 1.5);
    assert!(matches!(step[..], [(rect, None, ink)] if small(rect) && ink == pal.text), "the small pointer 8 after it, in the text colour: {step:?}");
    let name = shot.text("Techno");
    assert!(near(name.rect.min.x, back_end + 21.0) && name.font == strong(13.0) && name.ink == pal.text, "the genre 6 after it: {name:?}");
    assert!(near(shot.text("2 items").rect.max.x, END), "the count 8 in");
    let baseline = rig.baseline(ONE);
    assert!(shot.line(ONE).iter().all(|text| near(text.baseline, baseline)), "on one baseline: {:?}", shot.line(ONE));

    let button = egui::Rect::from_x_y_ranges(LEFT..=back_end, ONE);
    assert!(shot.spot(&Act::LibBack).is_some_and(|rect| same(rect, button)), "one button: {:?}", shot.spot(&Act::LibBack));
    for at in [slot.center(), word.rect.center()] {
        let hot = rig.rest(&view, at);
        assert_eq!(lit(&hot, &back), (strong(13.0), pal.text, true), "at {at:?}: the word lit");
        assert!(hot.inked_in(slot).iter().all(|(.., ink)| *ink == pal.text) && hot.fills(pal.raised).is_empty(), "at {at:?}: the chevron with it, no fill");
        assert!(near(hot.text("Techno").rect.min.x, name.rect.min.x), "at {at:?}: the genre stays");
        rig.dwell();
        assert!(rig.pass(&view, Vec::new()).out.tip.is_none(), "at {at:?}: no tooltip");
        assert_eq!(rig.press(&view, at).presses, [(at, Act::LibBack)], "at {at:?}: back");
    }
    for at in [pos2(back_end + 11.0, ONE.center()), name.rect.center()] {
        assert!(!rig.rest(&view, at).hand() && rig.press(&view, at).presses.is_empty(), "nobody's at {at:?}");
    }

    // The long one, its songs on their way and landed.
    gui.act(Act::LibBack);
    gui.act(Act::PaneRow(List::Library, 2, RowVerb::Open));
    let one_line = long.replace('\n', "");
    let from = back_end + 21.0;
    drawn(&mut gui);
    let shot = rig.rest(&room(&gui), AWAY);
    let name = shot.text(&one_line);
    assert!(name.cut && near(name.wrap, (END - from).floor()) && name.rect.max.x <= END + 0.01, "with no count, 8 in: {name:?}");
    assert_eq!(shot.line(ONE).len(), 2, "and no count: {:?}", shot.line(ONE));
    land(&mut gui, songs(2));
    drawn(&mut gui);
    let shot = rig.rest(&room(&gui), AWAY);
    let (name, count) = (shot.text(&one_line), shot.text("2 items"));
    let room = END - rig.count_width("2 items") - 16.0 - from;
    assert!(name.cut && near(name.wrap, room.floor()), "the whole points of {room}: {name:?}");
    assert!(name.rect.max.x <= count.rect.min.x - 16.0 + 0.01, "16 before the count: {name:?} {count:?}");
}

/// The count is never dropped for the opener, and never meets it (clause
/// 31): in every language, in the 376 points the open queue leaves the room,
/// each room's name, the opener after it in the semibold it lights in, and a
/// count of five figures, plain or under a filter, stand whole with 16
/// points and more between the last two. Nothing gives way on this line, so
/// a language whose words outran it would run one over the other.
#[test]
fn the_count_never_meets_the_opener_in_any_language() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let mut rig = Rig::new();
    let counts = [discover::plural("gui.files.items", 99_999), t!("gui.bar.of", shown = 88_888, total = 99_999).to_string()];
    let word = t!("gui.moods.mood").to_string();
    for nav in LISTS {
        let name = NAV[nav].label();
        for count in &counts {
            let what = format!("{locale}, {name}, {count:?}");
            let shot = rig.rest(&root(&name, true, count), AWAY);
            let opener = shot.spot(&FILTERS).unwrap_or_else(|| panic!("{what}: the opener"));
            let drawn = [shot.text(&name), shot.text(&word), shot.text(count)];
            assert!(drawn.iter().all(|text| !text.cut), "{what}: whole: {drawn:?}");
            assert!(near(drawn[2].rect.max.x, END), "{what}: the count 8 in");
            let between = drawn[2].rect.min.x - opener.max.x;
            assert!(between >= 16.0, "{what}: {between} points between the opener and the count");
        }
    }
}

/// With no session line one is the room's name alone, dim, at its left
/// (D-S4-18), whatever list was left and whatever mood was chosen: no
/// opener, no count, no way back out of a genre. Guards a press on a room
/// that has nothing to open.
#[test]
fn with_no_session_line_one_is_the_rooms_name_alone() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut left = list_gui(GENRES_NAV, genres(&[("techno", 9)]));
    left.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut left, songs(3));
    let mut chosen = list_gui(ARTISTS_NAV, artists(40));
    relaxed(&mut chosen, ARTISTS_NAV);
    for (gui, name) in [(&mut left, "Genres"), (&mut chosen, "Artists")] {
        gui.app.connected = false;
        drawn(gui);
        let view = room(gui);
        let shot = rig.rest(&view, AWAY);
        let alone = shot.text(name);
        assert!(near(alone.rect.min.x, LEFT) && alone.ink == pal.dim && alone.font == body(13.0), "{name}: {alone:?}");
        assert_eq!(shot.line(ONE).len(), 1, "{name}: alone: {:?}", shot.line(ONE));
        assert!(shot.spot(&FILTERS).is_none() && shot.spot(&Act::LibBack).is_none(), "{name}: nothing to press on it");
        let at = Pos2::new(alone.rect.max.x + 18.0, ONE.center());
        assert!(rig.press(&view, at).presses.is_empty(), "{name}: nor where the opener stood");
    }
}

// ── Line two and the strips ────────────────────────────────────────────────

/// The first line kept for a strip at 100×30, and the second under it.
const FIRST: Rangef = Rangef { min: 80.0, max: 100.0 };
const SECOND: Rangef = Rangef { min: 100.0, max: 120.0 };

/// The boxes line two stands in the strong edge, from the left: the filter
/// at rest or kept, and Genres' switch.
fn boxes(shot: &Shot, pal: &Pal) -> Vec<egui::Rect> {
    let mut edged = shot.outlined(Stroke::new(1.0, pal.edge_strong));
    edged.retain(|rect| rect.y_range() == TWO);
    edged.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    edged
}

/// Where the rows start in the room as `gui`'s last frame laid it out.
fn rows_from(gui: &Gui) -> f32 {
    gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()).expect("the room's slot").geom.rows.min.y
}

/// Line two is the one every browse room wears. The filter stands at rest on
/// each of them, and its press opens it; open, it is the whole line, with
/// what was typed and its clear, and nothing else; kept, a chip of its
/// words. The whole-list verbs stand over songs, a room's own or a genre's,
/// and never over artists or genres, which hold none. With no session there
/// is no line two. Guards a play over a list of containers.
#[test]
fn line_two_is_the_filter_with_the_verbs_over_songs_alone() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let field = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 120.0, TWO);
    for nav in LISTS {
        let what = NAV[nav].label();
        let held = ![ARTISTS_NAV, GENRES_NAV].contains(&nav);
        let data = match nav {
            ARTISTS_NAV => artists(3),
            GENRES_NAV => genres(&[("ambient", 4), ("techno", 9)]),
            _ => songs(3),
        };
        let mut gui = list_gui(nav, data);
        drawn(&mut gui);
        let view = room(&gui);
        let shot = rig.rest(&view, AWAY);
        assert_eq!(shot.spot(&Act::BarFilter), Some(field), "{what}: the filter at rest");
        assert_eq!(shot.spot(&Act::BarPlay).is_some(), held, "{what}: the verbs");
        assert_eq!(rig.press(&view, field.center()).presses, [(field.center(), Act::BarFilter)], "{what}: its press");

        gui.act(Act::BarFilter);
        gui.app.library.apply_filter("o".into());
        drawn(&mut gui);
        let shot = rig.rest(&room(&gui), AWAY);
        assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&egui::Rect::from_x_y_ranges(LEFT..=END, TWO)), "{what}: open, the whole line");
        assert!(shot.out.caret.is_some() && shot.spot(&Act::BarClear).is_some(), "{what}: its caret and its clear");
        assert_eq!(shot.line(TWO).into_iter().map(|text| text.words).collect::<Vec<_>>(), ["o"], "{what}: and nothing else");
        gui.app.filtering = false;
        drawn(&mut gui);
        let chip = rig.rest(&room(&gui), AWAY).text("o");
        assert!(chip.font == strong(13.0) && chip.ink == pal.accent && near(chip.rect.min.x, LEFT + 26.0), "{what}: kept: {chip:?}");

        gui.app.connected = false;
        drawn(&mut gui);
        let shot = rig.rest(&room(&gui), AWAY);
        assert!(shot.line(TWO).is_empty() && shot.spot(&Act::BarFilter).is_none(), "{what}: none with no session: {:?}", shot.line(TWO));
    }

    let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4)]));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut gui, songs(3));
    drawn(&mut gui);
    assert!(rig.rest(&room(&gui), AWAY).spot(&Act::BarPlay).is_some(), "over a genre's songs");
}

/// The room keeps a line of 20 points under line two wherever a strip could
/// stand on it, and the rows start under what it keeps (Q-S4-2). Last played
/// keeps none, nor do 24 artists: their rows start at 80. Rated on a server
/// with mood scores and no mood chosen keeps one blank, its rows from 100,
/// and a press on it is nobody's. Forty artists have their letters there,
/// and a filter that leaves fewer than 25 stands the letters down and moves
/// no row. Under a mood the moods take the first line and the letters the
/// second, over the old rows until the answer lands; an answer under 25
/// artists gives the second line back. A filter under a mood leaves the
/// second line blank. With no session there is none, whatever stood. Guards
/// rows that jump as letters are typed, and a press on a line that looks
/// empty.
#[test]
fn a_line_is_kept_for_each_strip_that_could_stand_and_the_rows_start_under_them() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let letter = |shot: &Shot, line: Rangef| shot.line(line).iter().any(|text| text.words == "#");
    let moods = |shot: &Shot, line: Rangef| shot.line(line).iter().any(|text| text.words == "Relaxed");
    let mut stands = |gui: &mut Gui, what: &str, from: f32, first: (bool, bool), second: (bool, bool)| {
        drawn(gui);
        assert_eq!(rows_from(gui), from, "{what}: the rows from {from}");
        let shot = rig.rest(&room(gui), AWAY);
        let found = [FIRST, SECOND].map(|line| (moods(&shot, line), letter(&shot, line)));
        assert_eq!(found, [first, second], "{what}: the moods, then the letters, on each line");
        for (line, stood) in [(FIRST, first), (SECOND, second)] {
            if line.min < from && stood == (false, false) {
                assert!(shot.line(line).is_empty() && shot.out.spots.iter().all(|(rect, _)| !line.contains(rect.center().y)), "{what}: blank");
                let at = pos2(LEFT + 30.0, line.center());
                assert!(rig.press(&room(gui), at).presses.is_empty() && !rig.rest(&room(gui), at).hand(), "{what}: nobody's");
            }
        }
    };
    let (neither, letters, moods) = ((false, false), (false, true), (true, false));
    stands(&mut list_gui(LAST_PLAYED_NAV, songs(60)), "Last played", 80.0, neither, neither);
    stands(&mut list_gui(ARTISTS_NAV, artists(24)), "24 artists", 80.0, neither, neither);
    let mut rated = list_gui(RATED_NAV, songs(60));
    rated.app.capabilities.mood_filters = true;
    stands(&mut rated, "Rated, no mood chosen", 100.0, neither, neither);
    relaxed(&mut rated, RATED_NAV);
    stands(&mut rated, "Rated under a mood", 100.0, moods, neither);

    let mut gui = list_gui(ARTISTS_NAV, artists(40));
    stands(&mut gui, "forty artists", 100.0, letters, neither);
    gui.app.library.apply_filter("artist".into());
    stands(&mut gui, "forty artists, two left", 100.0, neither, neither);
    gui.app.library.apply_filter(String::new());
    relaxed(&mut gui, ARTISTS_NAV);
    stands(&mut gui, "forty artists under a mood, the answer out", 120.0, moods, letters);
    gui.app.library.apply_filter("artist".into());
    stands(&mut gui, "the same, two left", 120.0, moods, neither);
    gui.app.library.apply_filter(String::new());
    land(&mut gui, artists(24));
    stands(&mut gui, "24 artists under a mood", 100.0, moods, neither);
    relaxed(&mut gui, ARTISTS_NAV);
    land(&mut gui, artists(40));
    gui.app.connected = false;
    stands(&mut gui, "no session", 80.0, neither, neither);
}

/// The letters over forty artists stand on their line from the room's left,
/// # and A to Z side by side over the 368 points to 8 in from its right,
/// each a 27th of them. A letter some artist starts with is in the text
/// colour, one none does dim, and under the pointer a letter is raised, in
/// the semibold, with the hand. A press jumps to the first row drawn under
/// its letter, by its place past the hidden `..`, and a dim letter's to the
/// nearest one that has some, the one before it first, which its tooltip
/// names after the dwell, with no key though key hints are on. A filter that
/// leaves 25 rows or more narrows the letters to what it leaves, and the
/// places with them. Guards a jump a row off, and a letter that goes
/// nowhere.
#[test]
fn the_letters_jump_to_the_first_row_they_start() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    rig.key_hints = true;
    // The Artists board's: none under #, Q, X or Y.
    let names: Vec<String> = ('A'..='Z').filter(|c| !"QXY".contains(*c)).flat_map(|c| ["da", "rno", "ro"].map(|tail| format!("{c}{tail}"))).collect();
    let mut gui = list_gui(ARTISTS_NAV, LibraryData::Artists(names.clone()));
    drawn(&mut gui);
    let view = room(&gui);
    let pitch = (END - LEFT) / 27.0;
    let target = |bucket: usize| egui::Rect::from_x_y_ranges(LEFT + pitch * bucket as f32..=LEFT + pitch * (bucket + 1) as f32, FIRST);
    let bucket = |letter: &str| crate::kit::letter_bucket(letter);
    let shot = rig.rest(&view, AWAY);
    let letters = shot.line(FIRST);
    assert_eq!(letters.iter().map(|text| text.words.as_str()).collect::<String>(), "#ABCDEFGHIJKLMNOPQRSTUVWXYZ");
    let place = |letter: &str| names.iter().position(|name| name.starts_with(letter)).expect("an artist");
    for (k, text) in letters.iter().enumerate() {
        let lone = ["#", "Q", "X", "Y"].contains(&text.words.as_str());
        assert!(text.ink == if lone { pal.dim } else { pal.text } && text.font == body(12.5), "{text:?}");
        assert!((text.rect.center().x - target(k).center().x).abs() < 0.6, "{}: about its target's middle: {text:?}", text.words);
    }
    // Each letter, and the artist's it lands on.
    for (letter, lands) in [("A", "A"), ("M", "M"), ("Z", "Z"), ("#", "A"), ("Q", "P"), ("X", "W"), ("Y", "Z")] {
        let spot = target(bucket(letter));
        let hot = rig.rest(&view, spot.center());
        assert_eq!(lit(&hot, letter), (strong(12.5), pal.text, true), "{letter}: lit");
        assert!(matches!(hot.fills(pal.raised)[..], [rect] if same(rect, spot)), "{letter}: raised: {:?}", hot.fills(pal.raised));
        rig.dwell();
        let tip = rig.pass(&view, Vec::new()).tip();
        assert_eq!(tip, Some(t!("gui.lib.jump_tip", letter = lands).to_string()), "{letter}: its tooltip");
        assert_eq!(rig.press(&view, spot.center()).presses, [(spot.center(), Act::LibJump(place(lands)))], "{letter}: its press");
    }

    // Fewer left by a filter, the letters by what it leaves.
    gui.app.library.apply_filter("r".into());
    drawn(&mut gui);
    let left: Vec<String> = gui.app.library.entries[1..].iter().map(|entry| entry.label().to_string()).collect();
    assert!((25..names.len()).contains(&left.len()), "narrowed: {}", left.len());
    let at = target(bucket("M")).center();
    let first = left.iter().position(|name| name.starts_with('M')).expect("an artist");
    assert_ne!(first, place("M"), "another place");
    assert_eq!(rig.press(&room(&gui), at).presses, [(at, Act::LibJump(first))], "among what is left");
}

/// Every scale and every tag set, and a level: the longest run of moods.
fn everything() -> MoodFilter {
    let scales = [(MoodScale::Valence, "happy"), (MoodScale::Energy, "aggressive"), (MoodScale::Voice, "instrumental")];
    let filter = scales.into_iter().fold(MoodFilter::NONE, |filter, (scale, value)| filter.press(scale, value));
    ["acoustic", "party", "danceable"].into_iter().fold(filter, MoodFilter::toggle_tag).with_level(MoodLevel::Loose)
}

/// Rated under `filter`, its answer landed.
fn rated_under(filter: MoodFilter) -> Gui {
    let mut gui = list_gui(RATED_NAV, songs(3));
    gui.app.capabilities.mood_filters = true;
    let _ = moods::apply(&mut gui, RATED_NAV, RoomMoods { filter, ..RoomMoods::default() });
    land(&mut gui, songs(3));
    drawn(&mut gui);
    gui
}

/// The standing moods' strip is where the Lists board puts it, on the first
/// line kept: the moods in the ok green, the separators dim, the level's
/// word in the text colour, all in the body at the room's left, and 8 after
/// the run as it measures in the semibold the clear, the kit's cross in 20
/// points, dim. The run is one press, which opens the Filters: the pointer
/// anywhere on it lights all of it in the text colour and the semibold, with
/// the hand, and moves nothing. The clear lights in the text colour with no
/// fill, and a press on it lets every mood go. Neither has a tooltip, until
/// the run is too long for the room: then it is cut with an ellipsis, 28
/// points kept after it for the clear, which ends 8 in from the room's
/// right, and the run's tooltip is all of it. Guards a clear pushed out of
/// the room by a long run, and one that jumps as the run lights.
#[test]
fn the_mood_strip_names_the_moods_and_its_clear_lets_them_go() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let gui = rated_under(MoodFilter::NONE.press(MoodScale::Energy, "relaxed").toggle_tag("party").with_level(MoodLevel::Strict));
    let view = room(&gui);
    let words = "Relaxed \u{b7} Party \u{b7} Strict";
    let shot = rig.rest(&view, AWAY);
    let run = shot.text(words);
    assert!(near(run.rect.min.x, LEFT) && run.font == body(13.0) && near(run.baseline, rig.baseline(FIRST)), "{run:?}");
    assert_eq!(run.inks, [pal.ok, pal.dim, pal.ok, pal.dim, pal.text], "the moods ok, the level in the text colour");
    let end = LEFT + rig.width(words, strong(13.0));
    let on_line = |shot: &Shot| shot.out.spots.iter().filter(|(rect, _)| rect.y_range() == FIRST).cloned().collect::<Vec<_>>();
    let clear = egui::Rect::from_x_y_ranges(end + 8.0..=end + 28.0, FIRST);
    let spots = on_line(&shot);
    assert!(matches!(&spots[..], [(words, open), (close, Act::Mood(MoodAct::Drop))]
        if *open == FILTERS && (words.max.x - end).abs() < 0.5 && near(words.min.x, LEFT) && (close.min - clear.min).length() < 0.5), "{spots:?}");
    let cross = shot.inked_in(clear);
    assert!(cross.len() == 2 && cross.iter().all(|(_, width, ink)| *width == Some(1.6) && *ink == pal.dim), "the cross, dim: {cross:?}");

    for at in [pos2(LEFT + 3.0, FIRST.center()), run.rect.center(), pos2(end - 1.0, FIRST.center())] {
        let hot = rig.rest(&view, at);
        assert_eq!(lit(&hot, words), (strong(13.0), pal.text, true), "at {at:?}: all of it lit");
        assert!(hot.text(words).inks.iter().all(|ink| *ink == pal.text), "at {at:?}: in the one ink");
        assert_eq!(on_line(&hot), spots, "at {at:?}: the clear stays");
        rig.dwell();
        assert!(rig.pass(&view, Vec::new()).out.tip.is_none(), "at {at:?}: no tooltip for a run that stands whole");
        assert_eq!(rig.press(&view, at).presses, [(at, FILTERS)], "at {at:?}: opens the Filters");
    }
    let at = clear.center();
    let hot = rig.rest(&view, at);
    assert!(hot.hand() && hot.inked_in(clear).iter().all(|(.., ink)| *ink == pal.text) && hot.fills(pal.raised).is_empty(), "the clear lit, no fill");
    rig.dwell();
    assert!(rig.pass(&view, Vec::new()).out.tip.is_none(), "no tooltip on the clear");
    assert_eq!(rig.press(&view, at).presses, [(at, Act::Mood(MoodAct::Drop))], "lets them go");
    assert!(!rig.rest(&view, pos2(end + 4.0, FIRST.center())).hand(), "nothing between the two");

    // The longest, cut.
    let gui = rated_under(everything());
    let view = room(&gui);
    let whole: String = moods::strip_run(everything(), "en").into_iter().map(|(words, _)| words).collect();
    let limit = END - 28.0 - LEFT;
    assert!(rig.width(&whole, strong(13.0)) > limit, "too long for the room");
    let shot = rig.rest(&view, AWAY);
    let run = shot.text(&whole);
    assert!(run.cut && near(run.wrap, limit.floor()), "cut at the whole points of {limit}: {run:?}");
    let spots = on_line(&shot);
    assert!(near(spots[0].0.max.x, END - 28.0) && near(spots[1].0.max.x, END), "28 kept, the clear 8 in from the right: {spots:?}");
    let at = pos2(LEFT + 60.0, FIRST.center());
    let hot = rig.rest(&view, at);
    assert!(hot.text(&whole).cut && on_line(&hot) == spots, "cut where it stood, lit");
    rig.dwell();
    let tip = rig.pass(&view, Vec::new()).tip().expect("its tooltip");
    assert_eq!(tip.replace('\n', " "), whole, "all of it");
}

/// Genres on a server with both kinds has its switch at line two's right,
/// ending 8 in: 24 points tall, the kind on screen marked in the accent, the
/// others dim, a press on each asking for that kind, the one up among them,
/// and each with the one tooltip. It is gone while the filter's field holds
/// the line, inside a genre, and on a server with one kind. Guards a switch
/// that stands over the open field, or chooses the kind beside the one
/// pressed.
#[test]
fn the_genre_switch_stands_at_line_twos_right_and_chooses_the_kind() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4), ("techno", 9)]));
    drawn(&mut gui);
    let view = room(&gui);
    let shot = rig.rest(&view, AWAY);
    let edged = boxes(&shot, &pal);
    assert!(matches!(edged[..], [filter, switch] if near(filter.max.x, LEFT + 120.0) && near(switch.max.x, END)), "the filter, and the switch 8 in: {edged:?}");
    let kinds = [("Tags", GenreSource::Tag), ("Generated", GenreSource::Model), ("Both", GenreSource::Both)];
    for (word, kind) in kinds {
        let text = shot.text(word);
        let (ink, act) = (if kind == GenreSource::Tag { pal.accent } else { pal.dim }, Act::GenreSource(kind));
        assert!(text.ink == ink && text.font == body(12.5) && edged[1].contains_rect(text.rect.shrink2(egui::vec2(0.0, 1.0))), "{word}: {text:?}");
        let segment = shot.spot(&act).unwrap_or_else(|| panic!("{word}'s segment"));
        assert!(segment.contains(text.rect.center()), "{word}: in its own segment");
        let hot = rig.rest(&view, segment.center());
        assert!(hot.hand() && hot.text(word).rect == text.rect, "{word}: the hand, and it does not move");
        rig.dwell();
        assert_eq!(rig.pass(&view, Vec::new()).tip(), Some(t!("gui.lib.genre_source_tip").to_string()), "{word}: its tooltip");
        assert_eq!(rig.press(&view, segment.center()).presses, [(segment.center(), act)], "{word}: its press");
    }

    let switched = |shot: &Shot| shot.out.spots.iter().any(|(_, act)| matches!(act, Act::GenreSource(_)));
    gui.act(Act::BarFilter);
    drawn(&mut gui);
    assert!(!switched(&rig.rest(&room(&gui), AWAY)), "the field holds the line");
    gui.act(Act::BarClear);
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut gui, songs(3));
    drawn(&mut gui);
    assert!(!switched(&rig.rest(&room(&gui), AWAY)), "none inside a genre");
    let one = GenreList { genres: vec![Genre { name: "Dub".into(), track_count: Some(3) }], sources: None, shown: GenreSource::Both };
    let mut gui = list_gui(GENRES_NAV, LibraryData::Genres(one));
    drawn(&mut gui);
    assert!(!switched(&rig.rest(&room(&gui), AWAY)), "nor where the server has one kind");
}

/// In every language Genres' switch keeps 16 points from the filter at its
/// left, in the 376 points the open queue leaves the room: from the field at
/// rest, which cannot be cut, the switch's words standing closer together
/// where that is what it takes; and from a kept filter, whose words are cut
/// for it and keep 40 points and more. It is one width beside either. In a
/// wide room its words have all their room and the chip its 192 points. The
/// cells let a long filter run under their switch, and the switch has no
/// key.
#[test]
fn a_kept_filter_gives_way_to_the_genre_switch_in_every_language() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let pal = Pal::now();
    let long = "a filter that runs on long past the room a kept filter's chip has";
    for (w, tight) in [(100, true), (160, false)] {
        let mut rig = Rig::sized(w, 30, true);
        let right = rig.cells.rect(rig.part).max.x - 8.0;
        let mut widths = Vec::new();
        for filter in ["", "a", long] {
            let what = format!("{locale}, {w} columns, {filter:?}");
            let mut view = root(&t!("gui.nav.genres"), false, "2");
            view.controls = Some(Controls { filter, live: false, verbs: false, switch: Some(GenreSource::Model), composition: "" });
            let shot = rig.rest(&view, AWAY);
            let edged = boxes(&shot, &pal);
            let [field, switch] = edged[..] else { panic!("{what}: the filter and the switch: {edged:?}") };
            assert!(near(switch.max.x, right), "{what}: the switch 8 in: {switch:?}");
            assert!(switch.min.x - field.max.x >= 16.0 - 0.01, "{what}: 16 points between them: {field:?} {switch:?}");
            let kinds: Vec<egui::Rect> = shot.out.spots.iter().filter(|(_, act)| matches!(act, Act::GenreSource(_))).map(|(rect, _)| *rect).collect();
            assert!(kinds.len() == 3 && kinds.iter().all(|kind| switch.contains_rect(*kind)), "{what}: its three kinds inside it: {kinds:?}");
            let words: Vec<Drawn> = shot.line(TWO).into_iter().filter(|text| switch.contains(text.rect.center())).collect();
            assert!(words.len() == 3 && words.iter().zip(&kinds).all(|(text, kind)| !text.cut && text.rect.min.x >= kind.min.x + 6.0 - 0.01), "{what}: whole: {words:?}");
            widths.push(switch.width());
            if filter == long {
                let chip = shot.text(long);
                assert!(chip.cut && chip.wrap >= 40.0, "{what}: the chip cut, 40 points and more of it left: {chip:?}");
                assert!(tight || near(chip.wrap, 192.0), "{what}: all its 192 in a wide room: {chip:?}");
            }
        }
        assert!(widths.iter().all(|width| near(*width, widths[0])), "{locale}, {w} columns: one width: {widths:?}");
    }
}
