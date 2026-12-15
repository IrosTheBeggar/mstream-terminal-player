//! The list rooms drawn by egui, headless: their face alone, on the rig the
//! browse rooms' faces share (`browse::egui_view::tests`), handed a view
//! read off a Gui the cells drew, or one built by hand where a measure is
//! the point.

use egui::{FontId, Pos2};

use super::*;
use crate::api::types::{Genre, GenreList};
use crate::gui::browse::egui_view::tests::*;
use crate::gui::middle::egui_view::RoomView;
use crate::gui::middle::tests::{LISTS, artists, genres, land, list_gui, songs};
use crate::gui::window::studio::Pal;
use crate::gui::{ARTISTS_NAV, GENRES_NAV, Gui, List, NAV, RATED_NAV, RECENT_NAV, RowVerb, discover, middle};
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

/// The room `name` at its list, with `count` on line one and the mood
/// Filters' opener while it is `offered`, built by hand.
fn root(name: &str, offered: bool, count: &str) -> ListsView<'static> {
    let head = Head { way: Way::Root { opener: offered }, count: Some(count.into()) };
    ListsView { name: name.into(), head: Some(head), lines: usize::from(offered) }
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
    let mut gui = crate::gui::middle::tests::frame_gui(0);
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
    middle::tests::relaxed(&mut chosen, ARTISTS_NAV);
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
