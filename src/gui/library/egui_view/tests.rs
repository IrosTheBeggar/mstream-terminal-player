//! The list rooms drawn by egui, headless: their face alone, on the rig the
//! browse rooms' faces share (`browse::egui_view::tests`), handed a view
//! read off a Gui the cells drew, or one built by hand where a measure is
//! the point.

use egui::{FontId, PointerButton, Pos2, Rangef, Stroke};

use super::*;
use crate::api::types::{Genre, GenreList, GenreSource, GenreSources, MoodFilter, MoodLevel, MoodScale, Track, TrackMetadata};
use crate::gui::browse::egui_view::tests::*;
use crate::gui::keep_doors::tests::{job, land_lookups, own_gui, peer_gui, tapes};
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{FRAME, LISTS, artists, draw_at, frame_gui, genres, land, list_gui, listed, relaxed, songs};
use crate::gui::moods::{self, MoodAct, RoomMoods};
use crate::gui::window::studio::Pal;
use crate::gui::{ARTISTS_NAV, GENRES_NAV, Gui, LAST_PLAYED_NAV, List, MOST_PLAYED_NAV, NAV, RATED_NAV, RECENT_NAV, RowVerb, discover, middle};
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{Capture, Entry, SonicSide, Tab};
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
    let head = Head { way: Way::Root { opener: offered, tail: false }, count: Some(count.into()) };
    let (lines, body) = (usize::from(offered), Body::Empty("".into()));
    ListsView { name: name.into(), head: Some(head), controls: None, lines, mood: None, letters: None, place: 0, body }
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

/// On a peer a list's name ends in " · read-only", regular and dim, on line
/// one's baseline, the count at the right as ever, and none of it a control.
/// It stands while the list loads, with no count. Short of room the read-only
/// goes first, then the count, and only then is the name cut, 8 in from the
/// room's right. Guards a count given up for the read-only in a wide face,
/// and one laid over the other.
#[test]
fn a_peers_list_says_read_only_after_its_name_and_drops_it_before_its_count() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let tail = crate::gui::keep_doors::read_only_tail();
    let peers = |name: &str, count: Option<&str>| {
        let head = Head { way: Way::Root { opener: false, tail: true }, count: count.map(str::to_string) };
        ListsView { head: Some(head), ..root(name, false, "") }
    };
    let shot = rig.rest(&peers("Artists", Some("3 items")), AWAY);
    let (name, reads, count) = (shot.text("Artists"), shot.text(&tail), shot.text("3 items"));
    assert!(near(name.rect.min.x, LEFT) && name.font == strong(13.0) && name.ink == pal.text, "{name:?}");
    assert!(near(reads.rect.min.x, name.rect.max.x) && reads.font == body(13.0) && reads.ink == pal.dim && !reads.cut, "at its end: {reads:?}");
    assert!(near(count.rect.max.x, END) && shot.line(ONE).len() == 3, "{:?}", shot.line(ONE));
    let baseline = rig.baseline(ONE);
    assert!(shot.line(ONE).iter().all(|text| near(text.baseline, baseline)), "on one baseline: {:?}", shot.line(ONE));
    assert!(shot.out.spots.is_empty(), "no control: {:?}", shot.out.spots);
    let loads = rig.rest(&peers("Artists", None), AWAY);
    assert!(loads.has(&tail) && loads.line(ONE).len() == 2, "while it loads: {:?}", loads.line(ONE));

    let mut steps = Vec::new();
    let mut long = String::from("Artists ");
    for _ in 0..60 {
        long.push('m');
        let shot = rig.rest(&peers(&long, Some("3 items")), AWAY);
        let line = shot.line(ONE);
        assert!(line.windows(2).all(|pair| pair[0].rect.max.x <= pair[1].rect.min.x + 0.01), "{long}: nothing over the next: {line:?}");
        assert!(line.iter().all(|text| text.rect.max.x <= END + 0.01), "{long}: 8 in: {line:?}");
        steps.push((shot.has(&tail), shot.has("3 items"), !shot.text(&long).cut));
    }
    steps.dedup();
    assert_eq!(steps, [(true, true, true), (false, true, true), (false, false, true), (false, false, false)]);
}

/// Whose server a list room is on: how a Gui of it is made, and whether it is
/// a peer's.
type Whose = (fn() -> Gui, bool);

/// A peer's, and your own.
const WHOSE: [Whose; 2] = [(peer_gui, true), (own_gui, false)];

/// The room at nav row `nav` of a server `up` makes, its list on its way, the
/// queue open.
fn asked_on(up: fn() -> Gui, nav: usize) -> Gui {
    let mut gui = up();
    gui.chrome.forced = Some(FRAME);
    gui.queue_open = true;
    gui.act(Act::Nav(nav));
    gui
}

/// The three lists a peer has, Artists, Genres and Recent, say read-only
/// after their name: while the list is on its way, once it is there, and
/// beside a filter's "n of m". A genre's songs do not, whose line names the
/// genre; nor does any of them on your own server. Guards a list of a peer's
/// that does not say it takes nothing (multi-server clause 26), and one of
/// your own that does.
#[test]
fn a_peers_lists_say_read_only_and_a_genre_and_your_own_do_not() {
    let _en = in_locale("en");
    let tail = keep_doors::read_only_tail();
    let mut rig = Rig::new();
    let mut line = |gui: &mut Gui| -> Vec<String> {
        drawn(gui);
        rig.rest(&room(gui), AWAY).line(ONE).into_iter().map(|text| text.words).collect()
    };
    for (up, peers) in WHOSE {
        for nav in [ARTISTS_NAV, GENRES_NAV, RECENT_NAV] {
            let name = NAV[nav].label();
            let what = format!("{name}, a peer's {peers}");
            let says = |count: Option<&str>| -> Vec<String> {
                [Some(name.clone()), peers.then(|| tail.clone()), count.map(str::to_string)].into_iter().flatten().collect()
            };
            let mut gui = asked_on(up, nav);
            assert_eq!(line(&mut gui), says(None), "{what}: on its way");
            land(&mut gui, listed(nav));
            assert_eq!(line(&mut gui), says(Some(if nav == GENRES_NAV { "2 items" } else { "3 items" })), "{what}: landed");
            if nav == ARTISTS_NAV {
                gui.app.library.apply_filter("art".into());
                assert_eq!(line(&mut gui), says(Some("1 of 3")), "{what}: a filter's");
            }
            if nav == GENRES_NAV {
                gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
                assert_eq!(line(&mut gui), ["Genres", "ambient"], "{what}: a genre, on its way");
                land(&mut gui, songs(3));
                assert_eq!(line(&mut gui), ["Genres", "ambient", "3 items"], "{what}: and landed");
            }
        }
    }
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
        assert!(boxes(&shot, &pal).is_empty() && !shot.has("o"), "{what}: none with no session: {:?}", shot.line(TWO));
        assert!([Act::BarFilter, Act::BarClear, Act::BarPlay].iter().all(|act| shot.spot(act).is_none()), "{what}: nor its presses");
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
        // With no session what a room says then stands there.
        if gui.app.connected {
            let top = gui.app.library.entries.iter().find(|entry| !matches!(entry, Entry::Parent));
            let on_top = shot.line(Rangef::new(from, from + 20.0)).first().map(|text| text.words.clone());
            assert_eq!(on_top.as_deref(), top.map(Entry::label), "{what}: the first row under them");
        }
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

/// Where the system's regular sets the run wider than its semibold, the
/// strip is measured by the regular: a run whole in the semibold but too
/// long for the room in the regular is cut with its ellipsis, the clear ends
/// 8 in from the room's right, and the run has its tooltip, all of it. So it
/// is where the two faces find a script in different fonts, as Japanese with
/// a Korean face alone does. Guards a strip cut short with nothing to say
/// so.
#[test]
fn a_mood_strip_wider_in_the_regular_is_cut_by_it_and_says_so() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    rig.set_in(wider_at_rest());

    let scales = [(MoodScale::Valence, "happy"), (MoodScale::Energy, "aggressive"), (MoodScale::Voice, "instrumental")];
    let filter = scales.into_iter().fold(MoodFilter::NONE, |filter, (scale, value)| filter.press(scale, value)).toggle_tag("party");
    let filter = filter.with_level(MoodLevel::Loose);
    let whole: String = moods::strip_run(filter, "en").into_iter().map(|(words, _)| words).collect();
    let limit = END - 28.0 - LEFT;
    let wide = [strong(13.0), body(13.0)].map(|font| rig.width(&whole, font));
    assert!(wide[0] < limit && wide[1] > limit, "whole in the semibold, too long in the regular: {wide:?} of {limit}");

    let gui = rated_under(filter);
    let view = room(&gui);
    let shot = rig.rest(&view, AWAY);
    let run = shot.text(&whole);
    assert!(run.cut && near(run.wrap, limit.floor()), "{run:?}");
    let clear = shot.spot(&Act::Mood(MoodAct::Drop)).expect("the clear");
    assert!(near(clear.max.x, END), "the clear 8 in: {clear:?}");
    let _ = rig.rest(&view, pos2(LEFT + 60.0, FIRST.center()));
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

// ── The rows ───────────────────────────────────────────────────────────────

/// Row `k`'s line at 100×30 in a room that keeps no line for a strip.
fn row(k: usize) -> Rangef {
    let top = 80.0 + 20.0 * k as f32;
    Rangef::new(top, top + 20.0)
}

/// Row `k`'s box, and its lead slot.
fn row_box(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, row(k))
}

fn lead(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, row(k))
}

/// A point on row `k`'s name, clear of a song's verbs, and the middle of
/// verb `j`'s slot on it.
fn on_row(k: usize) -> Pos2 {
    pos2(LEFT + 60.0, row(k).center())
}

fn on_verb(k: usize, j: usize) -> Pos2 {
    pos2(418.0 + 24.0 * j as f32, row(k).center())
}

/// What a press on the row of the pane's entry `index` does.
fn opens(index: usize) -> Act {
    Act::PaneRow(List::Library, index, RowVerb::Open)
}

/// A genre of `name` with its songs' number, or none given.
fn genre(name: &str, songs: Option<u32>) -> Genre {
    Genre { name: name.into(), track_count: songs }
}

/// Genres with `list` in it, drawn.
fn genres_of(list: Vec<Genre>) -> Gui {
    let mut gui = list_gui(GENRES_NAV, LibraryData::Genres(GenreList { genres: list, ..GenreList::default() }));
    drawn(&mut gui);
    gui
}

/// A song with its artist and title, `seconds` long.
fn song(artist: &str, title: &str, seconds: f64) -> Track {
    let metadata = TrackMetadata { artist: Some(artist.into()), title: Some(title.into()), duration: Some(seconds), ..Default::default() };
    Track { filepath: format!("music/{title}.flac"), metadata }
}

const LONG: &str = "Psychedelic post-progressive chamber folk from the far side of the moon and back";

/// An artist's row is its name alone, and a genre's its name and its songs'
/// number, "(4)" in the monospace, dim, 5 after the name. No lead, no length
/// and no verb stands on either, and a right press there is nobody's. The
/// name starts 24 in, in the text colour; under the pointer the row is
/// raised, and under the cursor ringed, the name in the semibold, and the
/// number where it stood, dim still, since it stands 5 after the name's
/// width in the semibold whatever the row's state. What is set apart is what
/// the server counted and nothing else: an artist called "Nirvana (UK)" and
/// a genre "Rock (live)" or "Jazz (1959)" with no number stand whole, and
/// "Prog (70s)" with five songs keeps its brackets in its name. A name too
/// long for the row is cut 8 short of the row's end, an artist's, or before
/// its number, whole, a genre's. A press opens the row's own entry. Guards a
/// bracket in a name read as a count, and a number that jumps as its row
/// lights.
#[test]
fn a_drill_row_is_its_name_and_a_genres_number_after_it_that_never_moves() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let name_at = LEFT + 24.0;
    let end = ROWS_END - 8.0;

    let names = ["Nirvana (UK)", "Air (2)", LONG];
    let mut gui = list_gui(ARTISTS_NAV, LibraryData::Artists(names.map(String::from).to_vec()));
    drawn(&mut gui);
    let shot = rig.rest(&room(&gui), AWAY);
    for (k, name) in names.into_iter().enumerate() {
        let on = shot.line(row(k));
        let [text] = &on[..] else { panic!("{name}: one text on its row: {on:?}") };
        assert!(text.words == name && text.font == body(13.0) && text.ink == pal.text && near(text.rect.min.x, name_at), "{text:?}");
        assert!(near(text.baseline, rig.baseline(row(k))) && shot.inked_in(lead(k)).is_empty(), "{name}: on its row's baseline, no lead");
    }
    let cut = shot.text(LONG);
    assert!(cut.cut && near(cut.wrap, (end - name_at).floor()), "an artist's to 8 short of the row's end: {cut:?}");

    // The genre, its songs, its name as it is drawn and its number.
    let table = [
        ("Ambient", Some(4), "Ambient", Some("(4)")),
        ("Rock (live)", None, "Rock (live)", None),
        ("Prog (70s)", Some(5), "Prog (70s)", Some("(5)")),
        ("Jazz (1959)", None, "Jazz (1959)", None),
        (LONG, Some(1234), LONG, Some("(1234)")),
    ];
    let mut gui = genres_of(table.iter().map(|(name, songs, ..)| genre(name, *songs)).collect());
    let numbers = |shot: &Shot| -> Vec<(String, egui::Rect, FontId, egui::Color32)> {
        let on_row = |text: &Drawn| text.rect.center().y >= 80.0 && text.words.starts_with('(');
        shot.texts().into_iter().filter(on_row).map(|text| (text.words, text.rect, text.font, text.ink)).collect()
    };
    let at_rest = rig.rest(&room(&gui), AWAY);
    for (k, (_, _, name, number)) in table.iter().enumerate() {
        let on = at_rest.line(row(k));
        assert_eq!(on.iter().map(|text| text.words.as_str()).collect::<Vec<_>>(), std::iter::once(*name).chain(*number).collect::<Vec<_>>(), "row {k}");
        assert!(near(on[0].rect.min.x, name_at) && on[0].font == body(13.0) && on[0].ink == pal.text, "{:?}", on[0]);
        let Some(number) = number else { continue };
        let (figures, wide) = (rig.width(number, mono(12.0)), rig.width(name, strong(13.0)));
        let room = (end - figures - 5.0 - name_at).floor();
        assert!(on[1].font == mono(12.0) && on[1].ink == pal.dim && near(on[1].baseline, on[0].baseline), "{name}: its number: {:?}", on[1]);
        assert!(near(on[1].rect.min.x, name_at + wide.min(room) + 5.0), "{name}: 5 after the name in the semibold: {:?}", on[1]);
        assert!(on[1].rect.max.x <= end + 0.01 && near(on[0].wrap, room), "{name}: cut for its number, which ends 8 in: {:?}", on[0]);
    }
    let stood = numbers(&at_rest);
    assert_eq!(stood.len(), 3);
    for (k, (_, _, name, _)) in table.iter().enumerate() {
        let hot = rig.rest(&room(&gui), on_row(k));
        assert_eq!(hot.fills(pal.raised), [row_box(k)], "{name}: raised");
        assert_eq!(lit(&hot, name), (strong(13.0), pal.text, true), "{name}: lit");
        assert_eq!(numbers(&hot), stood, "{name}: the numbers stay, dim");
        assert!(hot.out.spots.iter().all(|(_, act)| !matches!(act, Act::More(..) | Act::PaneRow(_, _, RowVerb::Now | RowVerb::Next | RowVerb::Queue))), "{name}: no verbs");
        assert_eq!(rig.press(&room(&gui), on_row(k)).presses, [(on_row(k), opens(k + 1))], "{name}: opens, the hidden `..` counted");
        let _ = rig.rest(&room(&gui), on_row(k));
        assert!(rig.pass(&room(&gui), vec![right(on_row(k), true)]).contexts.is_empty(), "{name}: no sheet");
        let _ = rig.pass(&room(&gui), vec![right(on_row(k), false)]);
    }
    gui.app.library.state.select(Some(1));
    gui.library.view.held = true;
    drawn(&mut gui);
    let held = rig.rest(&room(&gui), AWAY);
    assert_eq!(held.outlined(Stroke::new(1.0, pal.accent)), [row_box(0)], "the cursor's row ringed");
    assert!(held.text("Ambient").font == strong(13.0) && numbers(&held) == stood, "its number where it stood");
}

/// A song's row is Files' own: the playing one's triangle and name in the ok
/// green, "artist - title" 24 in, the length at the right, and under the
/// pointer, with no pick armed, its four verbs in the length's place, each
/// on this list's entry; a right press opens its sheet. They stand so on
/// Rated and inside a genre, where `..` leads, dim, and a press on it opens
/// it. Guards a verb that plays Files' entry of the same number, and one
/// that plays the song beside.
#[test]
fn a_song_wears_files_row_its_verbs_and_its_sheet_on_this_list() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let songs = || vec![song("Vela", "Cassini III", 365.0), song("Vela", "Cassini IV", 302.0), song("", "Untitled", 61.0)];
    let rated = || list_gui(RATED_NAV, LibraryData::Tracks(songs()));
    let inside = || {
        let mut gui = genres_of(vec![genre("Ambient", Some(3))]);
        gui.act(opens(1));
        land(&mut gui, LibraryData::Tracks(songs()));
        gui
    };
    // Where the first song stands on view: under `..` inside a genre. Its
    // entry is the pane's second in both.
    for (what, mut gui, first) in [("Rated", rated(), 0), ("a genre", inside(), 1)] {
        gui.app.now_playing = Some(songs()[1].clone());
        drawn(&mut gui);
        let view = room(&gui);
        let shot = rig.rest(&view, AWAY);
        if first == 1 {
            let out = shot.text("..");
            assert!(row(0).contains(out.rect.center().y) && out.ink == pal.dim && near(out.rect.min.x, LEFT + 24.0), "{what}: {out:?}");
            assert_eq!(rig.press(&view, on_row(0)).presses, [(on_row(0), opens(0))], "{what}: the way out");
        } else {
            assert!(!shot.has(".."), "{what}: the hidden `..`");
        }
        let (name, length) = (shot.text("Vela - Cassini III"), shot.text("6:05"));
        assert!(name.font == body(13.0) && name.ink == pal.text && near(name.rect.min.x, LEFT + 24.0) && row(first).contains(name.rect.center().y), "{what}: {name:?}");
        assert!(length.font == mono(12.0) && length.ink == pal.dim && near(length.rect.max.x, ROWS_END - 8.0), "{what}: {length:?}");
        let playing = shot.text("Vela - Cassini IV");
        assert!(playing.font == strong(13.0) && playing.ink == pal.ok, "{what}: the playing one: {playing:?}");
        let mark = shot.inked_in(lead(first + 1));
        assert!(matches!(mark[..], [(_, None, ink)] if ink == pal.ok), "{what}: its triangle: {mark:?}");
        assert!(shot.has("Untitled") && shot.inked_in(lead(first)).is_empty(), "{what}: no lead on the rest");

        let verbs = |index: usize| {
            let verb = |verb| Act::PaneRow(List::Library, index, verb);
            [verb(RowVerb::Now), verb(RowVerb::Next), verb(RowVerb::Queue), Act::More(Tab::Library, index)]
        };
        for (j, act) in verbs(1).into_iter().enumerate() {
            let at = on_verb(first, j);
            let hot = rig.rest(&view, at);
            assert!(hot.spot(&act).is_some_and(|spot| spot.contains(at)) && !hot.has("6:05"), "{what}: verb {j} in the length's place");
            assert_eq!(rig.press(&view, at).presses, [(at, act)], "{what}: verb {j}'s press");
        }
        let _ = rig.rest(&view, on_row(first));
        let shot = rig.pass(&view, vec![right(on_row(first), true)]);
        assert_eq!(shot.contexts, [(on_row(first), Act::More(Tab::Library, 1))], "{what}: its sheet");
        let _ = rig.pass(&view, vec![right(on_row(first), false)]);

        gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
        let shot = rig.rest(&room(&gui), on_verb(first, 2));
        assert!(shot.has("6:05") && shot.spot(&verbs(1)[2]).is_none(), "{what}: under a pick the length stays, no verbs");
        assert_eq!(rig.press(&room(&gui), on_verb(first, 2)).presses, [(on_verb(first, 2), opens(1))], "{what}: and a press picks the song");
    }
}

/// At a room's list the `..` that leads the pane is hidden, and every row
/// drawn still answers with its pane's entry, from the list's top or scrolled:
/// the first song's is the second. The cursor rings the row of its entry,
/// and none while it rests on the hidden one, as it does once a filter
/// leaves nothing: then no row is drawn, and nothing breaks. Inside a genre a
/// filter that matches nothing leaves `..` with the empty words under it,
/// dim; one that matches, or none, says nothing. The thumb's jump counts the
/// rows drawn. Guards a press one entry off, and a panic on the hidden row.
#[test]
fn the_hidden_way_out_leaves_each_row_its_own_entry() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let ring = Stroke::new(1.0, pal.accent);
    let empty = t!("gui.files.empty").to_string();
    let mut gui = list_gui(RECENT_NAV, songs(60));
    for (scroll, held) in [(0, None), (0, Some(1)), (7, Some(9)), (7, Some(3)), (7, Some(0))] {
        gui.library.view.scroll = scroll;
        gui.library.view.held = held.is_some();
        gui.app.library.state.select(held.or(Some(1)));
        drawn(&mut gui);
        let shot = rig.rest(&room(&gui), AWAY);
        let what = format!("from {scroll}, the cursor on {held:?}");
        assert!(row(0).contains(shot.text(&format!("Song {scroll:02}")).rect.center().y), "{what}: the first on view");
        let acts: Vec<Act> = shot.out.spots.iter().filter(|(_, act)| matches!(act, Act::PaneRow(..))).map(|(_, act)| act.clone()).collect();
        assert_eq!(acts, (0..16).map(|k| opens(scroll + k + 1)).collect::<Vec<_>>(), "{what}: each row's entry");
        let rings: Vec<egui::Rect> = held.and_then(|index| index.checked_sub(1 + scroll)).map(row_box).into_iter().collect();
        assert_eq!(shot.outlined(ring), rings, "{what}: the cursor's row");
        assert_eq!(rig.press(&room(&gui), on_row(2)).presses, [(on_row(2), opens(scroll + 3))], "{what}: a press");
        let _ = rig.rest(&room(&gui), AWAY);
    }
    gui.library.view.scroll = 0;
    drawn(&mut gui);
    let track = pos2(509.0, 390.0);
    let jump = rig.press(&room(&gui), track).presses;
    assert!(matches!(jump[..], [(at, Act::ScrollTo(List::Library, first))] if at == track && (30..=44).contains(&first)), "the thumb's jump: {jump:?}");

    gui.app.library.apply_filter("nobody".into());
    gui.library.view.pick_up();
    drawn(&mut gui);
    assert_eq!((gui.app.library.state.selected(), gui.library.view.held), (Some(0), true), "the cursor on the hidden row");
    let shot = rig.rest(&room(&gui), AWAY);
    assert!(shot.out.spots.iter().all(|(_, act)| !matches!(act, Act::PaneRow(..))) && shot.outlined(ring).is_empty(), "no row, no ring");
    assert!(row(0).contains(shot.text(&empty).rect.center().y), "the empty words on the first row");

    let mut gui = genres_of(vec![genre("Ambient", Some(3))]);
    gui.act(opens(1));
    land(&mut gui, songs(3));
    for (filter, typing, says) in [("", false, false), ("zzz", true, true), ("zzz", false, true), ("song 01", false, false)] {
        gui.app.library.apply_filter(filter.into());
        gui.app.filtering = typing;
        drawn(&mut gui);
        let shot = rig.rest(&room(&gui), AWAY);
        assert!(row(0).contains(shot.text("..").rect.center().y), "{filter:?}: the way out first");
        let words = shot.line(row(1)).into_iter().find(|text| text.words == empty);
        assert_eq!(words.is_some(), says, "{filter:?}, typing {typing}: the empty words under it");
        assert!(words.is_none_or(|text| near(text.rect.min.x, LEFT) && text.ink == pal.dim && near(text.baseline, rig.baseline(row(1)))), "{filter:?}");
    }
}

/// A press acts on the entry that was on screen as it came down: the view
/// scrolled between the pass that drew a row and the one that hears the
/// press on it, and the press, a song's verb and a right press are of the
/// entry that was there. Where the list itself changed in between, the press
/// is lost, and goes to nothing that came to stand there: a genre opened, a
/// filter's keystroke, the genres asked by the other kind, which hold the
/// same names, and another room of songs with the same songs in it. The
/// answer a mood asked for is the same list with other songs: a press on one
/// still in its place goes to it, and on one that is not, nowhere. Guards a
/// press on a genre that plays a song, and one on Tags' Techno that opens
/// Generated's.
#[test]
fn a_press_acts_on_the_row_that_was_on_screen_and_is_lost_when_the_list_changed() {
    let _en = in_locale("en");
    type Pass = (Vec<(Pos2, Act)>, Vec<(Pos2, Act)>);
    // The pointer at `at` on `gui`'s room, `change`, and what the pass that
    // draws the change makes of a press of `of` there.
    let across = |gui: &mut Gui, at: Pos2, of: PointerButton, change: &dyn Fn(&mut Gui)| -> Pass {
        let mut rig = Rig::new();
        drawn(gui);
        let _ = rig.rest(&room(gui), at);
        change(gui);
        drawn(gui);
        let shot = rig.pass(&room(gui), vec![pressed_with(at, of, true)]);
        (shot.presses, shot.contexts)
    };
    let (left, sheet) = (PointerButton::Primary, PointerButton::Secondary);
    for (at, of, act) in [
        (on_row(2), left, opens(3)),
        (on_verb(2, 2), left, Act::PaneRow(List::Library, 3, RowVerb::Queue)),
        (on_row(2), sheet, Act::More(Tab::Library, 3)),
    ] {
        let mut gui = list_gui(RECENT_NAV, songs(60));
        let heard = across(&mut gui, at, of, &|gui| gui.library.view.scroll = 3);
        let wants = if of == left { (vec![(at, act.clone())], Vec::new()) } else { (Vec::new(), vec![(at, act.clone())]) };
        assert_eq!(heard, wants, "{act:?}: the entry that was there");
    }

    const KINDS: [(&str, u32); 3] = [("ambient", 4), ("dub", 2), ("techno", 9)];
    type Up = fn() -> Gui;
    type Change = fn(&mut Gui);
    let kinds: Up = || list_gui(GENRES_NAV, genres(&KINDS));
    let recent: Up = || list_gui(RECENT_NAV, songs(12));
    // What changed, and the words that stand under the press then.
    let lost: [(&str, Up, Change, &str); 4] = [
        (
            "a genre opened",
            kinds,
            |gui| {
                gui.act(opens(2));
                land(gui, songs(12));
            },
            "Song 00",
        ),
        ("a filter's keystroke", recent, |gui| gui.app.library.apply_filter("1".into()), "Song 10"),
        (
            "the other kind's genres",
            kinds,
            |gui| {
                gui.act(Act::GenreSource(GenreSource::Model));
                let list = KINDS.map(|(name, songs)| genre(name, Some(songs))).to_vec();
                land(gui, LibraryData::Genres(GenreList { genres: list, shown: GenreSource::Model, ..GenreList::default() }));
            },
            "dub",
        ),
        (
            "another room with the same songs",
            recent,
            |gui| {
                gui.act(Act::Nav(LAST_PLAYED_NAV));
                land(gui, songs(12));
            },
            "Song 01",
        ),
    ];
    for (what, up, change, there) in lost {
        for of in [left, sheet] {
            let mut gui = up();
            assert_eq!(across(&mut gui, on_row(1), of, &change), (Vec::new(), Vec::new()), "{what}, {of:?}: lost");
            let shot = Rig::new().pass(&room(&gui), Vec::new());
            assert!(shot.line(row(1)).iter().any(|text| text.words == there), "{what}: {there} stands under it: {:?}", shot.line(row(1)));
        }
    }

    for (k, kept) in [(1, true), (2, false)] {
        let mut gui = list_gui(RATED_NAV, songs(5));
        gui.app.capabilities.mood_filters = true;
        // One line kept for the moods' strip, so the rows stand a row lower.
        let at = on_row(k + 1);
        let heard = across(&mut gui, at, left, &|gui| {
            relaxed(gui, RATED_NAV);
            let LibraryData::Tracks(mut answer) = songs(5) else { return };
            answer.remove(2);
            land(gui, LibraryData::Tracks(answer));
        });
        let wants = if kept { vec![(at, opens(k + 1))] } else { Vec::new() };
        assert_eq!(heard.0, wants, "a mood's answer, the song in row {k} still there: {kept}");
    }
}

/// On a peer a song that has a copy wears the copy's mark in its lead, in
/// Recent, whose `..` is hidden, and inside a genre, whose `..` leads: that
/// song's row and no other, with the mark's words alone for its tooltip and no
/// glyph before them. An artist's row and a genre's wear none. On your own
/// server nothing is asked of the copies and no row wears one. Guards a mark
/// one row off by the hidden way out, a glyph said twice, and your own list
/// asking for the copies of its own songs.
#[test]
fn a_peers_song_wears_its_copys_mark_in_recent_and_inside_a_genre() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let kept = [job(57, "text:late train verse", None, "done", 1, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }))];
    for (up, peers) in WHOSE {
        for (nav, first) in [(RECENT_NAV, 0), (GENRES_NAV, 1)] {
            let what = format!("{}, a peer's {peers}", NAV[nav].label());
            let mut rig = Rig::new();
            let mut gui = asked_on(up, nav);
            if nav == GENRES_NAV {
                land(&mut gui, listed(nav));
                drawn(&mut gui);
                assert!(land_lookups(&mut gui, &kept).is_empty(), "{what}: no song, nothing asked");
                let shot = rig.rest(&room(&gui), AWAY);
                assert!((0..2).all(|k| shot.inked_in(lead(k)).is_empty()), "{what}: no mark on a genre's row");
                gui.act(opens(1));
            }
            land(&mut gui, LibraryData::Tracks(tapes(None)));
            drawn(&mut gui);
            assert_eq!(land_lookups(&mut gui, &kept).len(), if peers { 3 } else { 0 }, "{what}: its songs asked for");
            drawn(&mut gui);
            let view = room(&gui);
            let shot = rig.rest(&view, AWAY);
            assert!(row(first + 1).contains(shot.text("Boukmanflow - Late Train Verse").rect.center().y), "{what}: the second song");
            for k in 0..first + 3 {
                let mark = shot.inked_in(lead(k));
                assert_eq!(!mark.is_empty(), peers && k == first + 1, "{what}: row {k}'s mark: {mark:?}");
                assert!(mark.iter().all(|(.., ink)| *ink == pal.ok), "{what}: kept, in the ok green: {mark:?}");
            }
            let _ = rig.rest(&view, lead(first + 1).center());
            rig.dwell();
            assert_eq!(rig.pass(&view, Vec::new()).tip().as_deref(), peers.then_some("kept"), "{what}: its tooltip");
        }
    }
}

/// The marks are those of the rows on view, however far the list is scrolled:
/// in a peer's Recent of forty songs, scrolled ten down, the one that is kept
/// wears its mark where it stands. Guards marks told from the list's top, a
/// song's worn by the row it scrolled to.
#[test]
fn a_scrolled_lists_marks_are_its_rows_on_view() {
    let _en = in_locale("en");
    let kept = [job(57, "text:song 21", None, "done", 1, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } }))];
    let mut gui = asked_on(peer_gui, RECENT_NAV);
    land(&mut gui, songs(40));
    gui.library.view.scroll = 10;
    drawn(&mut gui);
    assert!(!land_lookups(&mut gui, &kept).is_empty(), "its songs asked for");
    drawn(&mut gui);
    let shot = Rig::new().pass(&room(&gui), Vec::new());
    assert!(row(0).contains(shot.text("Song 10").rect.center().y), "from the eleventh");
    let marked: Vec<usize> = (0..16).filter(|k| !shot.inked_in(lead(*k)).is_empty()).collect();
    assert_eq!(marked, [11], "Song 21's row, and no other");
}

// ── With no list ───────────────────────────────────────────────────────────

/// A list on its way, and one with nothing in it, say so on the first line
/// under those the room keeps for its strips, line one and line two standing
/// over them. On its way: the searching shape at the room's left and
/// "listing…" in the accent 10 after its ten segments, in each of the six
/// rooms and inside a genre. How long a list will be is not known until it
/// lands, so on Artists it stands on 80 to 100, and forty artists then start
/// a line lower, under their letters; with mood scores a line is kept from
/// the start, and the words stand under it. Nothing there: that the server
/// has nothing for it, dim, in the room's own words; or, where a filter
/// narrowed it, typing or kept, or a mood did, the empty words, with the
/// mood's strip still up to be let go. While the genres of the other kind are
/// on their way the switch stands, on the kind asked for. A drill left
/// nowhere says the server has nothing. Guards "nothing here" over a list
/// that is only on its way, and a room whose mood emptied it with no way
/// back.
#[test]
fn a_list_on_its_way_and_an_empty_one_say_so_under_the_lines_kept() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let listing = t!("busy.listing").to_string();
    let (nothing, unmatched) = (t!("gui.lib.empty").to_string(), t!("gui.files.empty").to_string());
    // The one line the room says, on row `k`, and that the head stands.
    let says = |rig: &mut Rig, gui: &mut Gui, what: &str, words: &str, k: usize| {
        drawn(gui);
        let shot = rig.rest(&room(gui), AWAY);
        let under: Vec<Drawn> = shot.texts().into_iter().filter(|text| text.rect.center().y > row(0).min && text.ink != pal.ok).collect();
        let [said] = &under[..] else { panic!("{what}: one line under the head: {under:?}") };
        let waits = words == listing;
        let (from, ink) = if waits { (LEFT + 78.0, pal.accent) } else { (LEFT, pal.dim) };
        assert!(said.words == words && near(said.rect.min.x, from) && said.ink == ink && said.font == body(13.0), "{what}: {said:?}");
        assert!(near(said.baseline, rig.baseline(row(k))), "{what}: on row {k}: {said:?}");
        let segments = shot.fills(pal.unlit).into_iter().filter(|rect| near(rect.width(), 5.0) && row(k).contains(rect.center().y)).count();
        assert_eq!(segments > 0, waits, "{what}: the searching shape");
        assert!(!shot.line(ONE).is_empty() && !shot.line(TWO).is_empty(), "{what}: under line one and line two");
        shot
    };
    for nav in LISTS {
        let what = NAV[nav].label();
        let mut gui = frame_gui(0);
        gui.act(Act::Nav(nav));
        says(&mut rig, &mut gui, &format!("{what}, on its way"), &listing, 0);
        let nobody = match nav {
            ARTISTS_NAV => artists(0),
            GENRES_NAV => genres(&[]),
            _ => songs(0),
        };
        land(&mut gui, nobody);
        says(&mut rig, &mut gui, &format!("{what}, nothing in it"), &nothing, 0);
    }

    // Artists, with scores: a line kept from the start. Forty of them then.
    let mut gui = frame_gui(0);
    gui.app.capabilities.mood_filters = true;
    gui.act(Act::Nav(ARTISTS_NAV));
    says(&mut rig, &mut gui, "Artists with scores, on its way", &listing, 1);
    let mut gui = frame_gui(0);
    gui.act(Act::Nav(ARTISTS_NAV));
    says(&mut rig, &mut gui, "Artists without, on its way", &listing, 0);
    land(&mut gui, artists(40));
    drawn(&mut gui);
    assert_eq!(rows_from(&gui), row(1).min, "forty artists start a line lower");

    // A filter, typing and kept.
    for typing in [true, false] {
        let mut gui = list_gui(ARTISTS_NAV, artists(3));
        gui.app.library.apply_filter("nobody".into());
        gui.app.filtering = typing;
        says(&mut rig, &mut gui, &format!("a filter, typing {typing}"), &unmatched, 0);
    }
    // A mood: its strip stands over the words, and while the answer is out
    // over the rows that were there.
    let mut gui = list_gui(RATED_NAV, songs(3));
    relaxed(&mut gui, RATED_NAV);
    drawn(&mut gui);
    let shot = rig.rest(&room(&gui), AWAY);
    assert!(gui.app.library.loading && shot.has("Song 00") && !shot.has(&listing), "the old rows until the answer lands");
    land(&mut gui, songs(0));
    let shot = says(&mut rig, &mut gui, "a mood nothing matches", &unmatched, 1);
    assert!(shot.has("Relaxed") && shot.spot(&Act::Mood(MoodAct::Drop)).is_some(), "its strip still up");

    // Into a genre, and the genres of the other kind.
    let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4), ("techno", 9)]));
    gui.act(Act::GenreSource(GenreSource::Model));
    let shot = says(&mut rig, &mut gui, "the other kind's genres, on their way", &listing, 0);
    assert_eq!(shot.text("Generated").ink, pal.accent, "the switch on the kind asked for");
    let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4), ("techno", 9)]));
    gui.act(opens(1));
    let shot = says(&mut rig, &mut gui, "a genre's songs, on their way", &listing, 0);
    assert!(shot.spot(&Act::LibBack).is_some() && shot.has("ambient"), "the way back and the genre's name stand");

    // The drill left nowhere.
    let mut gui = frame_gui(0);
    gui.active = ARTISTS_NAV;
    gui.app.tab = Tab::Library;
    let shot = says(&mut rig, &mut gui, "a drill left nowhere", &nothing, 0);
    assert!(shot.has("Artists") && shot.has("0 items"), "under the room's name: {:?}", shot.line(ONE));
}

/// With no session a list room is its name, dim, over what every room says
/// then, where Files says it: a connect out, the server that would not
/// answer with Try again, or none saved with Add a server. There is no line
/// two, no strip and no line kept for one, and no row, though forty artists
/// under a mood were left in the pane; nor is there inside a genre. A press
/// on the tall button does what it says. Guards letters and rows left to
/// press over a server that is gone.
#[test]
fn with_no_session_a_list_room_says_what_files_does_whatever_list_was_left() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let (said, hint) = (Rangef::new(56.0, 76.0), Rangef::new(80.0, 100.0));
    let forty = || {
        let mut gui = list_gui(ARTISTS_NAV, artists(40));
        relaxed(&mut gui, ARTISTS_NAV);
        gui
    };
    let inside = || {
        let mut gui = list_gui(GENRES_NAV, genres(&[("ambient", 4)]));
        gui.act(opens(1));
        land(&mut gui, songs(30));
        gui
    };
    type Away = fn(&mut Gui);
    // A line it says: where, its words, and their ink.
    type Line = (Rangef, String, egui::Color32);
    let states: [(&str, Away, Line, Option<Act>); 3] = [
        ("a connect out", |gui| gui.app.connecting = true, (said, t!("busy.reaching").to_string(), pal.accent), None),
        ("a server that would not answer", |_| {}, (hint, t!("gui.srv.offline_hint").to_string(), pal.dim), Some(Act::SrvRetry)),
        (
            "none saved",
            |gui| {
                gui.app.session.server.clear();
                gui.app.session.server_id.clear();
            },
            (said, t!("gui.no_server").to_string(), pal.dim),
            Some(Act::SrvAdd),
        ),
    ];
    for (what, away, (line, words, ink), press) in states {
        for (left, name, mut gui) in [("forty artists under a mood", "Artists", forty()), ("a genre's songs", "Genres", inside())] {
            let what = format!("{what}, {left}");
            gui.app.connected = false;
            away(&mut gui);
            drawn(&mut gui);
            let view = room(&gui);
            let shot = rig.rest(&view, AWAY);
            assert_eq!(shot.line(ONE).iter().map(|text| (text.words.as_str(), text.ink)).collect::<Vec<_>>(), [(name, pal.dim)], "{what}: its name, dim");
            let text = shot.text(&words);
            assert!(near(text.baseline, rig.baseline(line)) && text.ink == ink && near(text.rect.min.x, LEFT), "{what}: {text:?}");
            let acts: Vec<Act> = shot.out.spots.iter().map(|(_, act)| act.clone()).collect();
            assert_eq!(acts, press.iter().cloned().collect::<Vec<_>>(), "{what}: nothing else to press");
            assert!(!shot.has("#") && !shot.has("Relaxed") && !shot.has("Song 00") && !shot.has("Artist 00"), "{what}: no strip, no row");
            if let Some(act) = &press {
                let at = shot.spot(act).expect("the tall button").center();
                assert_eq!(rig.press(&view, at).presses, [(at, act.clone())], "{what}: its press");
            }
        }
    }
}

// ── Every face, scale and language ─────────────────────────────────────────

/// The room at nav row `nav` at its list on a server with mood scores,
/// `data` landed under `filter`.
fn scored(nav: usize, filter: MoodFilter, data: LibraryData) -> Gui {
    let mut gui = frame_gui(0);
    gui.app.capabilities.mood_filters = true;
    gui.act(Act::Nav(nav));
    if !filter.is_empty() {
        let _ = moods::apply(&mut gui, nav, RoomMoods { filter, ..RoomMoods::default() });
    }
    land(&mut gui, data);
    gui
}

/// `n` rows of the kind the room at nav row `nav` lists, its genres from a
/// server that has both kinds.
fn many(nav: usize, n: usize) -> LibraryData {
    match nav {
        ARTISTS_NAV => artists(n),
        GENRES_NAV => {
            let names: Vec<String> = (0..n).map(|i| format!("{}enre {i}", char::from(b'A' + (i % 26) as u8))).collect();
            genres(&names.iter().map(|name| (name.as_str(), 1234)).collect::<Vec<_>>())
        }
        _ => songs(n),
    }
}

/// The room of `gui` as the window the rig stands for lays it out: as many
/// rows on view as its part holds, as its slot windows them there.
fn fitted<'a>(rig: &Rig, gui: &'a Gui) -> ListsView<'a> {
    let mut view = room(gui);
    if let Body::Rows(rows) = &mut view.body {
        rows.visible = geom(rig.cells, rig.part, view.lines).fit.min(rows.entries.len() - rows.first);
    }
    view
}

/// Every line of a list room keeps the ink of its letters inside it in each
/// of the [`windows`], in the UI face and in Noto Sans where the system has
/// it: line one with the opener, at rest and lit, and inside a genre with
/// its way back lit; the kept filter beside Genres' switch, and the
/// switch's word under the pointer; the moods' strip and the letters, J and
/// Q among them, at rest and lit; an artist's row and a genre's with its
/// number, at rest, under the pointer and under the cursor; and what the
/// room says with no row; with names full of letters that reach down: g, j,
/// p, q, y, brackets, ogoneks and cedillas. The rows stand from the foot of
/// the strips' lines, 20 points each, the last of them over the bar. A
/// strip's letters set by the middle of their line box would stand their
/// feet on the first row's fill, and on cells a fraction of a point short a
/// row counted from the cells' own height would lie under the bar.
#[test]
fn every_line_of_a_list_room_keeps_its_feet_inside_at_every_scale() {
    let _en = in_locale("en");
    let deep = "ypsy jig (quickly), pocz\u{105}tek, can\u{e7}\u{e3}o";
    let mood = MoodFilter::NONE.press(MoodScale::Energy, "aggressive").toggle_tag("party");
    let names = |n: usize| (0..n).map(|i| format!("{}{deep} {i}", char::from(b'A' + (i % 26) as u8))).collect::<Vec<_>>();
    let with_cursor = |mut gui: Gui| {
        gui.app.library.state.select(Some(3));
        gui.library.view.held = true;
        gui
    };
    let forty = || with_cursor(scored(ARTISTS_NAV, mood, LibraryData::Artists(names(40))));
    let kinds = || {
        let list = names(5).into_iter().map(|name| genre(&name, Some(79))).collect();
        let sources = Some(GenreSources { tag: 2, model: 3 });
        let mut gui = with_cursor(scored(GENRES_NAV, MoodFilter::NONE, LibraryData::Genres(GenreList { genres: list, sources, shown: GenreSource::Tag })));
        gui.app.library.apply_filter("jig (q".into());
        gui
    };
    let inside = || {
        let mut gui = genres_of(vec![genre(&format!("G{deep}"), Some(3))]);
        gui.act(opens(1));
        land(&mut gui, LibraryData::Tracks(vec![song("Q", deep, 6012.0), song("J", deep, 79.0)]));
        gui
    };
    let waiting = || {
        let mut gui = frame_gui(0);
        gui.app.capabilities.mood_filters = true;
        gui.act(Act::Nav(RECENT_NAV));
        gui
    };
    // What the pointer is brought to, off the room or on a control of it.
    let on = |act: Act| move |shot: &Shot| shot.spot(&act).unwrap_or_else(|| panic!("{act:?} stands")).center();
    type At = Box<dyn Fn(&Shot) -> Pos2>;
    let mut cases: Vec<(&str, Gui, At)> = vec![
        ("forty artists", forty(), Box::new(|_| AWAY)),
        ("the opener lit", forty(), Box::new(on(FILTERS))),
        ("the moods' strip lit", forty(), Box::new(|shot| shot.text("Aggressive \u{b7} Party").rect.center())),
        ("J lit", forty(), Box::new(on(Act::LibJump(9)))),
        ("Q lit", forty(), Box::new(on(Act::LibJump(16)))),
        ("an artist lit", forty(), Box::new(on(opens(2)))),
        ("genres, a filter kept", kinds(), Box::new(|_| AWAY)),
        ("a kind lit", kinds(), Box::new(on(Act::GenreSource(GenreSource::Model)))),
        ("a genre lit", kinds(), Box::new(on(opens(1)))),
        ("inside a genre", inside(), Box::new(|_| AWAY)),
        ("the way back lit", inside(), Box::new(on(Act::LibBack))),
        ("a song lit", inside(), Box::new(on(opens(1)))),
        ("a list on its way", waiting(), Box::new(|_| AWAY)),
        ("a mood nothing matches", scored(RECENT_NAV, mood, songs(0)), Box::new(|_| AWAY)),
    ];
    for (_, gui, _) in &mut cases {
        drawn(gui);
    }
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
            let stands = geom(cells, part, view.lines);
            let row = |k: usize| Rangef::new(stands.rows.min.y + 20.0 * k as f32, stands.rows.min.y + 20.0 * (k + 1) as f32);
            let strips = stands.strips.into_iter().flatten();
            let bands: Vec<Rangef> = [stands.line_one, stands.line_two].into_iter().chain(strips).chain((0..stands.fit).map(row)).collect();
            let texts = feet_inside(&shot, cells.ppp, &bands, &what);
            assert!(texts >= 4, "{what}: {texts} lines drawn");
            let rows: Vec<Rangef> = shot.out.spots.iter().filter(|(_, act)| matches!(act, Act::PaneRow(_, _, RowVerb::Open))).map(|(rect, _)| rect.y_range()).collect();
            let visible = if let Body::Rows(rows) = &view.body { rows.visible } else { 0 };
            assert_eq!(rows.len(), visible, "{what}: the rows on view");
            assert!(rows.iter().enumerate().all(|(k, on)| near(on.min, row(k).min) && near(on.max, row(k).max)), "{what}: 20 points each: {rows:?}");
            assert!(rows.last().is_none_or(|last| last.max <= cells.rect(part).max.y + 0.01), "{what}: over the bar: {rows:?}");
        }
    }
}

/// In every language a list room's words stand whole, or cut with an
/// ellipsis, inside the room and the boxes it keeps for them, at the
/// window's opening size and wide. On line one the room's name, the opener
/// and the count are always whole, and inside a genre the way back and the
/// count, the genre's name alone giving way; on line two what is cut is a
/// kept filter. Under them the moods' strip, every mood chosen, its clear
/// inside the room, over the letters; the rows, at rest and the pointer on
/// one, their words 8 in from the row's end; and what the room says with a
/// list on its way, an empty one, one a filter or a mood emptied, or no
/// session. No words on a line run over the next, no control reaches past 8
/// in from the room's right, and each tooltip is whole inside the window: a
/// letter's, the switch's, a cut strip's, the verbs' and a song's. A
/// language whose words outran their box would run over the next, or out of
/// the room, whose edge would cut them with nothing to say so.
#[test]
fn every_language_lays_the_list_rooms_out_inside_their_columns() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let long_filter = "a filter that runs on long past the room a kept filter's chip has";
    let mut rooms: Vec<(String, Gui)> = Vec::new();
    for nav in LISTS {
        let what = NAV[nav].label();
        let full = || scored(nav, MoodFilter::NONE, many(nav, 1234));
        rooms.push((what.clone(), full()));
        for filter in ["1", long_filter] {
            let mut gui = full();
            gui.app.library.apply_filter(filter.into());
            rooms.push((format!("{what}, {filter:?} kept"), gui));
        }
        let mut gui = frame_gui(0);
        gui.app.capabilities.mood_filters = true;
        gui.act(Act::Nav(nav));
        rooms.push((format!("{what}, on its way"), gui));
        rooms.push((format!("{what}, nothing in it"), scored(nav, MoodFilter::NONE, many(nav, 0))));
    }
    let mut open = scored(GENRES_NAV, MoodFilter::NONE, many(GENRES_NAV, 1234));
    open.app.library.apply_filter("night".into());
    open.app.filtering = true;
    rooms.push(("the filter open".into(), open));
    rooms.push(("every mood, over the letters".into(), scored(ARTISTS_NAV, everything(), many(ARTISTS_NAV, 1234))));
    rooms.push(("every mood, nothing left".into(), scored(RATED_NAV, everything(), songs(0))));
    let entered = |name: &str| {
        let mut gui = genres_of(vec![genre(name, Some(1234))]);
        gui.act(opens(1));
        gui
    };
    for name in ["Ambient", LONG] {
        rooms.push((format!("inside {name}, on its way"), entered(name)));
        let mut gui = entered(name);
        land(&mut gui, songs(1234));
        rooms.push((format!("inside {name}"), gui));
    }
    for (what, connecting, named) in [("a connect out", true, true), ("a server that would not answer", false, true), ("none saved", false, false)] {
        let mut gui = scored(MOST_PLAYED_NAV, MoodFilter::NONE, songs(30));
        (gui.app.connected, gui.app.connecting) = (false, connecting);
        if !named {
            gui.app.session.server.clear();
            gui.app.session.server_id.clear();
        }
        rooms.push((what.into(), gui));
    }

    for (w, h) in [(100, 30), (160, 50)] {
        let mut rig = Rig::sized(w, h, true);
        let part = rig.cells.rect(rig.part);
        let end = part.max.x - 8.0;
        for (what, gui) in &mut rooms {
            draw_at(gui, w, h);
            let (view, top) = (room(gui), rows_from(gui));
            for (at, under) in [(AWAY, "at rest"), (pos2(LEFT + 60.0, top + 50.0), "the third row under the pointer")] {
                let what = format!("{locale}, {w}x{h}, {what}, {under}");
                let shot = rig.rest(&view, at);
                whole_or_cut(&shot, part, &what);
                let cut = |line: Rangef| shot.line(line).into_iter().filter(|text| text.cut).map(|text| text.words).collect::<Vec<_>>();
                assert!(cut(ONE).iter().all(|words| words == LONG), "{what}: a genre's name alone gives way: {:?}", cut(ONE));
                // With no session what the room says stands across line two.
                assert!(view.controls.is_none() || cut(TWO).iter().all(|words| words == long_filter), "{what}: a kept filter alone gives way: {:?}", cut(TWO));
                for line in [ONE, TWO].into_iter().chain((0..).map(row).take_while(|line| line.max <= part.max.y)) {
                    let on = shot.line(line);
                    for pair in on.windows(2) {
                        assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                    }
                    let within = if line.min >= top && matches!(view.body, Body::Rows(_)) { part.max.x - 18.0 } else { end };
                    assert!(on.last().is_none_or(|last| last.rect.max.x <= within + 0.5), "{what}: {line:?} ends by {within}: {on:?}");
                }
                for (rect, act) in &shot.out.spots {
                    assert!(part.contains_rect(*rect) && rect.max.x <= end + 0.01, "{what}: {act:?} in the room, 8 in: {rect:?}");
                }
            }
        }

        // Each tooltip, whole.
        let what = format!("{locale}, {w}x{h}");
        let mut hung = |nav: usize, filter: MoodFilter, find: &dyn Fn(&Shot) -> Vec<Pos2>| {
            let mut gui = scored(nav, filter, many(nav, 1234));
            draw_at(&mut gui, w, h);
            let shot = rig.rest(&room(&gui), pos2(LEFT + 60.0, rows_from(&gui) + 50.0));
            let points = find(&shot);
            for at in &points {
                tips_whole(&mut rig, &room(&gui), *at, &what);
            }
            points.len()
        };
        let all = |shot: &Shot, of: fn(&Act) -> bool| shot.out.spots.iter().filter(|(_, act)| of(act)).map(|(rect, _)| rect.center()).collect::<Vec<_>>();
        let letters = hung(ARTISTS_NAV, MoodFilter::NONE, &|shot| all(shot, |act| matches!(act, Act::LibJump(_))));
        let kinds = hung(GENRES_NAV, MoodFilter::NONE, &|shot| all(shot, |act| matches!(act, Act::GenreSource(_))));
        // Where it is whole it has none.
        let run: String = moods::strip_run(everything(), locale).into_iter().map(|(words, _)| words).collect();
        let _ = hung(RATED_NAV, everything(), &|shot| Some(shot.text(&run)).filter(|run| run.cut).map(|run| run.rect.center()).into_iter().collect());
        let of_songs = |act: &Act| matches!(act, Act::BarFilter | Act::BarPlay | Act::PaneRow(_, _, RowVerb::Now | RowVerb::Next | RowVerb::Queue) | Act::More(..));
        let verbs = hung(RECENT_NAV, MoodFilter::NONE, &|shot| all(shot, of_songs));
        assert_eq!((letters, kinds, verbs), (27, 3, 6), "{what}: the letters', the kinds', and the filter's, play's and a song's four");
    }
}

/// A line kept for a strip moves the rows under a pointer that stays where it
/// is: back from a genre, whose songs keep none, to genres enough for the
/// letters, each row stands a line lower. egui lights what its last pass laid
/// out, so the pass that moves them owes the next at once, and raises no row
/// the pointer is not on; the next raises the row now under it and owes
/// nothing more. From a song's name, and from one of its verbs, whose old
/// place raised the row below the pointer.
/// Guards a row left at rest, or the wrong one lit, until the hand moves.
#[test]
fn rows_that_a_strips_line_moves_light_at_once_under_a_still_pointer() {
    let _en = in_locale("en");
    let pal = Pal::now();
    // The rows' alone: Genres' switch, on line two, raises the kind it is on.
    let raised = |shot: &Shot| -> Vec<egui::Rect> { shot.fills(pal.raised).into_iter().filter(|rect| rect.min.y >= row(0).min).collect() };
    let names: Vec<String> = (0..30).map(|i| format!("Genre {i:02}")).collect();
    let list: Vec<(&str, u32)> = names.iter().map(|name| (name.as_str(), 3)).collect();
    for (at, what) in [(on_row(4), "from a song's name"), (on_verb(4, 1), "from a song's verb")] {
        let mut gui = list_gui(GENRES_NAV, genres(&list));
        gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
        land(&mut gui, songs(30));
        drawn(&mut gui);
        let mut rig = Rig::new();
        let _ = rig.rest(&room(&gui), at);
        let shot = rig.pass(&room(&gui), Vec::new());
        assert_eq!((raised(&shot), shot.fresh), (vec![row_box(4)], false), "{what}: the song lit");

        gui.act(Act::LibBack);
        drawn(&mut gui);
        assert_eq!(rows_from(&gui), row(1).min, "{what}: the genres start a line lower");
        let shot = rig.pass(&room(&gui), Vec::new());
        assert!(shot.fresh, "{what}: the next pass is owed");
        assert!(raised(&shot).iter().all(|rect| rect.contains(at)), "{what}: no other row lit: {:?}", raised(&shot));
        let shot = rig.pass(&room(&gui), Vec::new());
        assert_eq!((raised(&shot), shot.fresh), (vec![row_box(4)], false), "{what}: the genre there lit, nothing more owed");
        assert!(shot.hand(), "{what}: with the hand");
    }
}
