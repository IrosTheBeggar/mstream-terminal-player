//! Files' room drawn by egui, headless: its geometry on the cells, which the
//! room's slot and the chrome's pass both lay it out by; and its face alone,
//! on the rig the browse rooms' faces share (`browse::egui_view::tests`),
//! handed a view built by hand or read off a Gui the cells drew.

use std::hash::Hash;

use egui::epaint::Shape;
use egui::{FontId, PointerButton, Pos2, Rangef, Stroke};
use ratatui::layout::Rect;

use super::*;
use crate::api::types::{JobMark, Track, TrackMetadata};
use crate::gui::browse::egui_view::tests::*;
use crate::gui::browse::egui_view::{Geom, Places, Rows};
use crate::gui::keep_doors::{PageSpot, Spot, sig, spot_words};
use crate::gui::middle::tests::{FRAME, files_view, frame_gui};
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::strong;
use crate::gui::ytdl::{YtAct, yt};
use crate::gui::ytdl_here::{HereAct, SpotTone, SpotWords};
use crate::gui::{Gui, List, RowVerb, servers};
use crate::setup::tests::in_locale;
use crate::tui::app::{Entry, Tab};

impl Face for FilesView<'_> {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown {
        super::show(ui, self, cx)
    }
}

impl Rig {
    /// How wide the crumb of `path` stands whole: "Files", the step's 17
    /// points, the path's head and its leaf, each as it is drawn.
    fn crumb_width(&self, path: &str) -> f32 {
        let leaf = path.rfind('/').map_or(0, |at| at + 1);
        let w = |s: &str| self.width(s, body(13.0));
        w(&t!("gui.nav.files")) + 17.0 + w(&path[..leaf]) + w(&path[leaf..])
    }
}

/// The room stands on the cells' edges, its bands measured in points from
/// the top of its first row, where the boards put them at the opening size:
/// line one from 4 over that row to 16 under, line two from 20 under to 44,
/// the rows from 48 under to the bar, as many whole rows of 20 points as fit
/// there. 16 rows at 800×480, 10 at the floor with key hints, 32 at
/// 1280×800; the room 16 points lower under a pick's banner, and to 776 with
/// the queue folded. On cells of no whole number of points (a window of
/// 1003 by 487 pixels at 125 %, 101 by 26 cells, 7.94 by 14.98 points each)
/// its edges still stand on whole pixels, and its rows stop over the bar,
/// as many of them as fit. Counted by a slot on other numbers, the list
/// would show a row past the bar, or leave one empty.
#[test]
fn the_rooms_geometry_stands_on_the_cells_and_its_rows_stop_over_the_bar() {
    // The window in cells, key hints, a pick's banner, the queue open; and
    // the room's left, right and first row's top, the bar's top, the rows.
    let table = [
        ((100, 30, false, false, true), (136.0, 512.0, 32.0, 400.0, 16)),
        ((100, 30, false, true, true), (136.0, 512.0, 48.0, 400.0, 15)),
        ((100, 30, true, false, true), (136.0, 512.0, 32.0, 384.0, 15)),
        ((100, 30, true, true, true), (136.0, 512.0, 48.0, 384.0, 14)),
        ((100, 30, false, false, false), (136.0, 776.0, 32.0, 400.0, 16)),
        ((100, 24, true, false, true), (136.0, 512.0, 32.0, 288.0, 10)),
        ((100, 24, true, true, true), (136.0, 512.0, 48.0, 288.0, 9)),
        ((100, 24, false, false, true), (136.0, 512.0, 32.0, 304.0, 11)),
        ((160, 50, false, false, true), (136.0, 992.0, 32.0, 720.0, 32)),
        ((160, 50, true, false, true), (136.0, 992.0, 32.0, 704.0, 31)),
    ];
    for ((w, h, hints, banner, open), (left, right, top, bar, fit)) in table {
        let what = format!("{w}×{h}, hints {hints}, banner {banner}, queue {open}");
        let at = geom(Cells::opening(Rect::new(0, 0, w, h)), part(w, h, hints, banner, open), 0);
        let rows = egui::Rect::from_min_max(pos2(left, top + 48.0), pos2(right, bar));
        let lines = (Rangef::new(top - 4.0, top + 16.0), Rangef::new(top + 20.0, top + 44.0));
        assert_eq!(at, Geom { left, right, top, line_one: lines.0, line_two: lines.1, strips: [None, None], rows, fit }, "{what}");
    }

    // A window of no whole number of points a cell, at the scales it may
    // come in.
    for (w, h, ppp) in [(1003.0, 487.0, 1.25), (802.0, 389.0, 1.0), (1604.0, 778.0, 2.0)] {
        let grid = Rect::new(0, 0, 101, 26);
        let cells = Cells { points: egui::Rect::from_min_max(Pos2::ZERO, pos2(w / ppp, h / ppp)), grid, ppp };
        let what = format!("{w}×{h} pixels at {ppp}, {:?} a cell", cells.cell());
        assert!(cells.cell().y < 15.0 && cells.cell().x < 8.0, "{what}");
        let part = part(101, 26, false, false, true);
        let at = geom(cells, part, 0);
        let bar = cells.rect(Rect { y: part.bottom(), height: 1, ..part }).min.y;
        for edge in [at.left, at.right, at.top, bar] {
            assert!((edge * ppp - (edge * ppp).round()).abs() < 0.01, "{what}: {edge} is on no whole pixel");
        }
        assert_eq!((at.rows.min.y, at.rows.max.y), (at.top + 48.0, bar), "{what}: the band from 48 under the top to the bar");
        let foot = |rows: usize| at.rows.min.y + 20.0 * rows as f32;
        assert!(at.fit > 0 && foot(at.fit) <= bar + 0.01, "{what}: {} rows end at {}, the bar at {bar}", at.fit, foot(at.fit));
        assert!(foot(at.fit + 1) > bar + 0.01, "{what}: another row would fit");
    }
}

// ── The head: line one and line two ────────────────────────────────────────

/// The room's two lines as a test hands them to the face, owned.
#[derive(Clone)]
struct Lines {
    back: bool,
    path: String,
    count: Option<String>,
    /// The spot's words: the door's, or on a `peer`'s line Keep a copy's,
    /// drawn only while `shown`.
    door: Option<SpotWords>,
    peer: bool,
    shown: bool,
    filter: String,
    live: bool,
    verbs: bool,
    composition: String,
}

impl Lines {
    /// Main's head (Main.dc.html's ROOM HEAD and CONTROLS): a folder below a
    /// library's root with Add from YouTube's door working, ten items with
    /// tracks among them, the filter at rest.
    fn main() -> Lines {
        Lines {
            back: true,
            path: "music/Vela/Cassini".into(),
            count: Some("10 items".into()),
            door: Some(door()),
            peer: false,
            shown: true,
            filter: String::new(),
            live: false,
            verbs: true,
            composition: String::new(),
        }
    }

    /// Main's head in the folder `path`, the door's spot `door` on it.
    fn at(path: &str, door: Option<SpotWords>) -> Lines {
        Lines { path: path.into(), door, ..Lines::main() }
    }

    /// The same on a peer, its page's `spot` in the words it says and
    /// whether it is drawn.
    fn peers(path: &str, spot: Option<(SpotWords, bool)>) -> Lines {
        let shown = spot.as_ref().is_none_or(|(_, shown)| *shown);
        Lines { peer: true, shown, ..Lines::at(path, spot.map(|(words, _)| words)) }
    }

    /// What the face draws from: these lines, over an empty folder, whose
    /// words stand on the first row's line, clear of both.
    fn view(&self) -> FilesView<'_> {
        let page = sig(|hasher| self.path.hash(hasher));
        let spot = |words| if self.peer { HeadSpot::keep(Some(page), (words, self.shown)) } else { HeadSpot::door(words) };
        let head = Head { back: self.back, path: &self.path, tail: self.peer, count: self.count.clone(), spot: self.door.clone().map(spot) };
        let controls = Controls { filter: &self.filter, live: self.live, verbs: self.verbs, switch: None, composition: &self.composition };
        FilesView { head: Some(head), controls: Some(controls), body: Body::Empty(t!("gui.files.empty")) }
    }
}

/// The door's own word, which opens Add from YouTube's window.
fn door() -> SpotWords {
    SpotWords { words: t!("gui.ytdl.door").to_string(), tone: SpotTone::Accent, ticked: false, act: Some(yt(YtAct::Here(HereAct::Open))) }
}

/// The room's view of `gui` as its frame was last drawn.
fn room(gui: &Gui) -> FilesView<'_> {
    files_view(gui).expect("Files' room drawn by egui")
}

/// Main's line one stands where the boards put it. Back's chevron in its
/// 20-point slot at the room's left, dim and with no fill, in the text
/// colour with the hand under the pointer. The crumb 4 after it: "Files"
/// and the path in the body's 13 points, dim, its leaf soft, the step
/// between them the kit's small pointer, a solid 3.5 by 6, not the
/// pointer's 6 by 8. The count dim, its figures in the monospace, ending 8
/// in from the room's right. The door's word in the accent 24 after the
/// crumb as measured, where the count can stand beside it; in a face too
/// wide for both, the count gives way and the word ends 8 in at the latest.
/// All on the line's one baseline. Guards a width written in, the count off
/// its inset, and the transport's pointer for the step.
#[test]
fn line_one_stands_back_crumb_door_and_count_where_the_boards_put_them() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let baseline = rig.baseline(ONE);
    let plain = Lines { door: None, ..Lines::main() };
    let shot = rig.pass(&plain.view(), Vec::new());

    // Back: M6.5 1.5L3 5l3.5 3.5 in a 10-point box about its slot's middle.
    let slot = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, ONE);
    assert_eq!(shot.spot(&Act::BarBack), Some(slot), "back's slot");
    let chevron = egui::Rect::from_min_max(pos2(LEFT + 8.0, 34.5), pos2(LEFT + 11.5, 41.5));
    let back = shot.inked_in(slot);
    assert!(matches!(back[..], [(rect, Some(w), ink)] if same(rect, chevron) && w == 1.5 && ink == pal.dim), "back's chevron, dim: {back:?}");
    assert!(shot.fills(pal.raised).is_empty(), "no fill");
    let hot = rig.rest(&plain.view(), slot.center());
    let lit = hot.inked_in(slot);
    assert!(!lit.is_empty() && lit.iter().all(|(.., ink)| *ink == pal.text) && hot.hand(), "back in the text colour, with the hand");
    assert!(hot.fills(pal.raised).is_empty(), "and still no fill");

    // The crumb.
    let files = shot.text(&t!("gui.nav.files"));
    assert!(near(files.rect.min.x, AFTER_BACK) && files.ink == pal.dim && files.font == body(13.0), "4 after back, dim: {files:?}");
    let step = shot.inked_in(egui::Rect::from_x_y_ranges(files.rect.max.x..=files.rect.max.x + 17.0, ONE));
    let small = |rect: egui::Rect| near(rect.width(), 3.5) && near(rect.height(), 6.0) && near(rect.min.x, files.rect.max.x + 6.5);
    assert!(matches!(step[..], [(rect, None, ink)] if small(rect) && ink == pal.dim), "the small pointer's solid 3.5 by 6, 5 on: {step:?}");
    let (head, leaf) = (shot.text("music/Vela/"), shot.text("Cassini"));
    assert!(near(head.rect.min.x, files.rect.max.x + 17.0) && head.ink == pal.dim, "the path 5 after the step: {head:?}");
    assert!(near(leaf.rect.min.x, head.rect.max.x) && leaf.ink == pal.soft, "its leaf soft, after it: {leaf:?}");
    assert!(near(leaf.rect.max.x, AFTER_BACK + rig.crumb_width("music/Vela/Cassini")), "as wide as it measures");

    // The count.
    let count = shot.text("10 items");
    assert!(near(count.rect.max.x, END) && count.font == mono(12.0), "ending 8 in, its figures in the monospace: {count:?}");
    assert!(count.inks.iter().all(|ink| *ink == pal.dim), "dim: {count:?}");
    for text in [&files, &head, &leaf, &count] {
        assert!(near(text.baseline, baseline), "{:?} on line one's baseline {baseline}: {}", text.words, text.baseline);
    }

    // The door's word.
    let mut rig = Rig::new();
    let main = Lines::main();
    let shot = rig.pass(&main.view(), Vec::new());
    let words = t!("gui.ytdl.door").to_string();
    let (word, word_w) = (shot.text(&words), rig.width(&words, strong(13.0)));
    let after = AFTER_BACK + rig.crumb_width(&main.path) + 24.0;
    assert!(word.ink == pal.accent && word.font == body(13.0) && near(word.baseline, baseline), "in the accent: {word:?}");
    if after + word_w + 8.0 <= END - rig.count_width("10 items") {
        assert!(near(word.rect.min.x, after) && shot.has("10 items"), "24 after the crumb, the count beside it: {word:?}");
    } else {
        let at = after.min(END - word_w);
        assert!(near(word.rect.min.x, at) && !shot.has("10 items"), "a face too wide: the count gone, the word at {at}: {word:?}");
    }
}

/// While a folder lists, line one counts nothing (Q-S2-4): the room's view
/// of a Gui whose folder is listing has no count, and the face draws nothing
/// at the count's place; once the listing is in the count is back. With no
/// count the plain line's crumb runs to 8 in from the room's right, where
/// with one it ends 16 before it, and the door's word stands 24 after the
/// crumb where it fits before that. Guards "0 items" over a folder that is
/// only listing, and a crumb cut short for a count that is not there.
#[test]
fn while_a_folder_lists_the_rooms_line_one_counts_nothing() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let mut gui = frame_gui(0);
    gui.app.files.loading = true;
    drawn(&mut gui);
    let view = room(&gui);
    assert_eq!(view.head.as_ref().map(|head| head.count.clone()), Some(None), "no count while the folder lists");
    let shot = rig.pass(&view, Vec::new());
    assert!(shot.line(ONE).iter().all(|text| !text.words.contains("item")), "nothing at the count's place: {:?}", shot.line(ONE));
    gui.app.files.loading = false;
    drawn(&mut gui);
    assert!(rig.pass(&room(&gui), Vec::new()).has("2 items"), "the listing in, the count is back");

    let path = format!("music/{}Cassini", "Vela/".repeat(12));
    let crumb_end = |shot: &Shot| shot.line(ONE).iter().filter(|t| t.words != "10 items").map(|t| t.rect.max.x).fold(0.0, f32::max);
    let counted = rig.pass(&Lines::at(&path, None).view(), Vec::new());
    let count_left = counted.text("10 items").rect.min.x;
    assert!(crumb_end(&counted) <= count_left - 16.0 + 0.01, "with a count the crumb ends 16 before it");
    let shot = rig.pass(&Lines { count: None, ..Lines::at(&path, None) }.view(), Vec::new());
    let end = crumb_end(&shot);
    assert!(end <= END + 0.01 && END - end < 13.0 && end > count_left, "with none it runs to 8 in: it ends at {end}");

    let main = Lines { count: None, ..Lines::main() };
    let shot = rig.pass(&main.view(), Vec::new());
    let words = t!("gui.ytdl.door").to_string();
    let (word, word_w) = (shot.text(&words), rig.width(&words, strong(13.0)));
    let after = AFTER_BACK + rig.crumb_width(&main.path) + 24.0;
    assert!(near(word.rect.min.x, after.min(END - word_w)), "the door's word 24 after the crumb, 8 in at the latest: {word:?}");
}

/// At a library's top the crumb is "Files" alone in the soft ink, at the
/// room's left, with no back. At a one-library server's top, which is its
/// library, there is no back either (Q-S2-1), as the room's view of such a
/// Gui says: "Files ▸ music" from the room's left, "music" soft. Below it
/// back stands, and the crumb moves 24 over. Guards the dead back, and a
/// top that reads as a folder.
#[test]
fn at_the_top_the_crumb_is_files_alone_in_soft_with_no_back() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let files = t!("gui.nav.files").to_string();
    let slot = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, ONE);
    let top = Lines { back: false, path: String::new(), door: None, ..Lines::main() };
    let shot = rig.pass(&top.view(), Vec::new());
    let alone = shot.text(&files);
    assert!(near(alone.rect.min.x, LEFT) && alone.ink == pal.soft && alone.font == body(13.0), "\"Files\" alone, soft: {alone:?}");
    assert!(shot.spot(&Act::BarBack).is_none() && shot.inked_in(slot).is_empty(), "no back");
    assert_eq!(shot.line(ONE).len(), 2, "\"Files\" and the count: {:?}", shot.line(ONE));

    let mut gui = frame_gui(0);
    gui.app.libraries = vec!["music".into()];
    for (path, back) in [("music", false), ("music/Ambient", true)] {
        gui.app.path = path.into();
        drawn(&mut gui);
        let view = room(&gui);
        assert_eq!(view.head.as_ref().map(|head| head.back), Some(back), "{path}: back where there is somewhere to go");
        let shot = rig.pass(&view, Vec::new());
        assert_eq!(shot.spot(&Act::BarBack).is_some(), back, "{path}: back");
        let crumb = shot.text(&files);
        assert!(near(crumb.rect.min.x, if back { AFTER_BACK } else { LEFT }) && crumb.ink == pal.dim, "{path}: {crumb:?}");
        let leaf = shot.text(path.rsplit('/').next().unwrap_or(path));
        assert_eq!(leaf.ink, pal.soft, "{path}: its leaf soft");
    }
}

/// The door's line gives way in points, in the cells' order. With the count
/// beside it the door's word stands 24 after the crumb while 8 points stand
/// between the word, measured in its semibold, and the count (Q-S2-7).
/// Short of that the count goes, and the word ends 8 in at the latest, the
/// crumb cut from its left to end 24 before it. Where that would leave the
/// crumb less than 96 points, or less than itself, the line is the plain
/// one: the word gone, the count back. Deeper and deeper paths, under the
/// door's word and under one wider than the boards', step it through all
/// three; a room narrower column by column brings the count 8 to 16 points
/// from the word, and there it stands. The pointer on the word lights it
/// in the semibold it was measured in, and moves nothing on the line. Over
/// a Gui's Files, line one stands still as the track sheet, the server menu,
/// quick config or the quit's gate comes up over it (Q-S2-6): back, the
/// crumb, the word and the count where they stood, the word at rest under
/// the pointer and sensed by nothing, a press on it nobody's. Guards the
/// cells' give-way in counted cells, a count that flickers under the
/// pointer, and line one jumping beside a popup.
#[test]
fn the_door_line_gives_way_count_first_then_the_crumb_then_the_word() {
    #[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
    enum Way {
        Whole,
        Cut,
        Plain,
    }
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let count_w = rig.count_width("10 items");
    let count_left = END - count_w;
    let mut wide = t!("gui.ytdl.door").to_string();
    while rig.width(&wide, strong(13.0)) <= END - AFTER_BACK - 24.0 - 96.0 {
        wide.push_str(" here");
    }
    let paths: Vec<String> = std::iter::once("a/b".to_string()).chain((0..12).map(|k| format!("music/{}Cassini", "Vela/".repeat(k)))).collect();
    let mut seen = Vec::new();
    for words in [door().words, wide] {
        let spot = SpotWords { words: words.clone(), ..door() };
        let word_w = rig.width(&words, strong(13.0));
        let mut was = Way::Whole;
        for path in &paths {
            let what = format!("{words:?} after {path:?}");
            let shot = rig.pass(&Lines::at(path, Some(spot.clone())).view(), Vec::new());
            let crumb = rig.crumb_width(path);
            let after = AFTER_BACK + crumb + 24.0;
            let word_x = after.min(END - word_w);
            let way = if after + word_w + 8.0 <= count_left {
                Way::Whole
            } else if word_x >= after || word_x - 24.0 - AFTER_BACK >= crumb.min(96.0) {
                Way::Cut
            } else {
                Way::Plain
            };
            let ends = shot.line(ONE).iter().filter(|t| t.words != words && t.words != "10 items").map(|t| t.rect.max.x).fold(0.0, f32::max);
            match way {
                Way::Whole => {
                    let (word, count) = (shot.text(&words), shot.text("10 items"));
                    assert!(near(word.rect.min.x, after) && near(count.rect.max.x, END), "{what}: all of it stands");
                    assert!(count.rect.min.x - (word.rect.min.x + word_w) >= 8.0 - 0.01, "{what}: 8 points before the count");
                    assert!(near(ends, after - 24.0), "{what}: the crumb whole, to {ends}");
                }
                Way::Cut => {
                    assert!(near(shot.text(&words).rect.min.x, word_x) && !shot.has("10 items"), "{what}: the count gone, the word at {word_x}");
                    assert!(ends <= word_x - 24.0 + 0.01, "{what}: the crumb ends 24 before it, at {ends}");
                }
                Way::Plain => {
                    assert!(!shot.has(&words) && near(shot.text("10 items").rect.max.x, END), "{what}: the plain line, its count");
                    assert!(shot.out.spots.iter().all(|(_, act)| !matches!(act, Act::Yt(_))), "{what}: and no door to press");
                    assert!(ends <= count_left - 16.0 + 0.01, "{what}: the crumb 16 before the count, to {ends}");
                }
            }
            assert!(way >= was, "{what}: {way:?} after {was:?}");
            was = way;
            seen.push(way);
        }
    }
    for way in [Way::Whole, Way::Cut, Way::Plain] {
        assert!(seen.contains(&way), "{way:?} among {seen:?}");
    }

    // The room a column narrower at a time, from one wide enough in the face
    // in use to leave 16 points or more between the word and the count: the
    // count 8 points nearer the word each time, so once 8 to 16 points from
    // it, where it stands. It goes nearer than 8, and comes back with the
    // plain line.
    let mut narrowing = Rig::sized(160, 30, true);
    let lines = Lines::at("music/Cassini", Some(door()));
    let (crumb, word_w) = (narrowing.crumb_width(&lines.path), narrowing.width(&door().words, strong(13.0)));
    let after = AFTER_BACK + crumb + 24.0;
    let roomy = ((after + word_w + 16.0 + count_w + 8.0) / 8.0).ceil() as u16 - narrowing.part.x;
    let mut reserve = false;
    for width in (30..=roomy.max(47)).rev() {
        narrowing.part.width = width;
        let right = f32::from(narrowing.part.right()) * 8.0 - 8.0;
        let room = right - count_w - (after + word_w);
        let plain = room < 8.0 && after > right - word_w && right - word_w - 24.0 - AFTER_BACK < crumb.min(96.0);
        let shot = narrowing.pass(&lines.view(), Vec::new());
        assert_eq!(shot.has("10 items"), room >= 8.0 || plain, "{width} columns: {room} points from the word to the count");
        reserve |= (8.0..16.0).contains(&room);
    }
    assert!(reserve, "a room that left the count 8 to 16 points from the word");

    // The pointer on the word.
    let lines = Lines::at("a/b", Some(door()));
    let rest = rig.pass(&lines.view(), Vec::new());
    let at = rest.text(&door().words).rect.center();
    let hot = rig.rest(&lines.view(), at);
    let lit = hot.text(&door().words);
    assert!(lit.font == strong(13.0) && lit.ink == pal.text && hot.hand(), "lit in the semibold, with the hand: {lit:?}");
    let places = |shot: &Shot| shot.line(ONE).into_iter().map(|t| (t.words, t.rect.min.x)).collect::<Vec<_>>();
    assert_eq!(places(&hot), places(&rest), "and nothing on the line moves");

    // Over a Gui's Files, what comes up over the door.
    let door_gui = || {
        let mut gui = crate::gui::ytdl_here::tests::files_gui(1);
        gui.queue_open = true;
        gui.chrome.forced = Some(FRAME);
        gui
    };
    // Line one as a pass drew it: each text's words, box, face and ink, and
    // back's.
    let line_one = |shot: &Shot| {
        let texts: Vec<(String, egui::Rect, FontId, Color32)> = shot.line(ONE).into_iter().map(|t| (t.words, t.rect, t.font, t.ink)).collect();
        (texts, shot.inked_in(egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, ONE)))
    };
    let mut gui = door_gui();
    drawn(&mut gui);
    let mut rig = Rig::new();
    hosted(&mut rig, &gui);
    let spot = room(&gui).head.and_then(|head| head.spot).expect("the door works").words;
    let rest = rig.pass(&room(&gui), Vec::new());
    let stood = line_one(&rest);
    let at = rest.text(&spot.words).rect.center();
    gui.ui.pointer = Some(rig.cells.under(at));
    drawn(&mut gui);
    hosted(&mut rig, &gui);
    let lit = rig.rest(&room(&gui), at);
    assert!(lit.hand() && lit.text(&spot.words).font == strong(13.0), "with nothing up the word lights");
    let open = spot.act.clone().expect("the door's press");
    assert_eq!(rig.press(&room(&gui), at).presses, [(at, open)], "and a press on it opens the door's window");

    type Up = fn(&mut Gui);
    let states: [(&str, Up); 4] = [
        ("the track sheet", |gui| {
            gui.act(Act::NowMore);
        }),
        ("the server menu", |gui| {
            gui.act(Act::SrvMenu);
        }),
        ("quick config", |gui| {
            gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        }),
        ("the quit's gate", |gui| gui.device.quit_gate = true),
    ];
    for (what, up) in states {
        let mut gui = door_gui();
        gui.ui.pointer = Some(rig.cells.under(at));
        up(&mut gui);
        drawn(&mut gui);
        let mut rig = Rig::new();
        hosted(&mut rig, &gui);
        let view = room(&gui);
        assert_eq!(view.head.as_ref().and_then(|head| head.spot.clone()), Some(HeadSpot::door(SpotWords { act: None, ..spot.clone() })), "{what}: the spot stands, dead");
        let shot = rig.rest(&view, at);
        assert_eq!(line_one(&shot), stood, "{what}: back, the crumb, the word and the count where they stood, at rest");
        assert!(!shot.hand() && shot.out.spots.iter().all(|(_, act)| !matches!(act, Act::Yt(_))), "{what}: the word sensed by nothing");
        assert!(rig.press(&view, at).presses.is_empty(), "{what}: a press on the word is nobody's");
    }
}

/// The plain line keeps its count, 8 in from the room's right, and cuts the
/// crumb from its left to end 16 points before it: whole while it fits; then
/// "Files ▸" goes whole, an ellipsis in its place before the path; then the
/// path loses its first graphemes, as few as will do and never a part of
/// one, in Japanese and with combining accents as in English. The leaf
/// stays soft, or all after the ellipsis once the cut reaches into it.
/// Guards a torn grapheme, the leaf lost, and a sliver of "Files" left.
#[test]
fn the_plain_line_keeps_its_count_and_cuts_the_crumb_from_the_left() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let (files, ellipsis) = (t!("gui.nav.files").to_string(), "\u{2026}");
    let deeper = "Vela/Ring/Moon/Dust/".repeat(4);
    let accented = "Cafe\u{301} Re\u{301}sume\u{301} ".repeat(6);
    let mut paths: Vec<String> = (0..deeper.len()).map(|k| format!("music/{}Cassini", &deeper[..k])).collect();
    paths.push(format!("{}/東京の夜の窓", "夜の窓と雨上がりの街".repeat(3)));
    paths.push(format!("music/{accented}/{accented}"));
    let (mut whole, mut went, mut cut) = (false, false, false);
    for path in &paths {
        let shot = rig.pass(&Lines::at(path, None).view(), Vec::new());
        let count = shot.text("10 items");
        assert!(near(count.rect.max.x, END), "{path:?}: the count stands 8 in");
        let room = count.rect.min.x - 16.0 - AFTER_BACK;
        let crumb: Vec<Drawn> = shot.line(ONE).into_iter().filter(|t| t.words != count.words).collect();
        let (last, shown) = (crumb.last().expect("a crumb"), crumb.iter().map(|t| t.words.as_str()).collect::<String>());
        assert!(last.rect.max.x <= AFTER_BACK + room + 0.01, "{path:?}: the crumb ends 16 before the count: {shown:?}");
        assert_eq!(last.ink, pal.soft, "{path:?}: its end soft");
        let step = shot.inked_in(egui::Rect::from_x_y_ranges(AFTER_BACK..=END, ONE));
        let leaf_at = path.rfind('/').map_or(0, |at| at + 1);
        if shown.starts_with(&files) {
            whole = true;
            assert_eq!(shown, format!("{files}{path}"), "{path:?}: whole");
            assert!(rig.crumb_width(path) <= room + 0.01 && step.len() == 1, "{path:?}: whole where it fits, the step in it");
            continue;
        }
        let tail = shown.strip_prefix(ellipsis).unwrap_or_else(|| panic!("{path:?}: cut with an ellipsis: {shown:?}"));
        let from = path.len() - tail.len();
        assert!(path.ends_with(tail) && path.grapheme_indices(true).any(|(at, _)| at == from), "{path:?}: whole graphemes off its head: {shown:?}");
        assert!(rig.crumb_width(path) > room && step.is_empty(), "{path:?}: cut only where it does not fit, \"Files\" and its step gone");
        // The cut's two pieces, dim to the leaf and soft from it, as wide as
        // they stand.
        let pieces = |from: usize| {
            let soft = from.max(leaf_at);
            rig.width(&format!("{ellipsis}{}", &path[from..soft]), body(13.0)) + rig.width(&path[soft..], body(13.0))
        };
        if from == 0 {
            went = true;
        } else {
            cut = true;
            let back = path[..from].grapheme_indices(true).next_back().map_or(0, |(at, _)| at);
            assert!(pieces(back) > room, "{path:?}: as few graphemes gone as will do: {shown:?}");
        }
        assert_eq!(last.words, path[from.max(leaf_at)..], "{path:?}: soft to the leaf, or from the ellipsis");
        assert!(crumb[..crumb.len() - 1].iter().all(|t| t.ink == pal.dim), "{path:?}: dim before it");
    }
    assert!(whole && went && cut, "whole {whole}, \"Files\" gone {went}, the path cut {cut}");
}

/// The door's spot says what it is in one word, in its tone, where the
/// door's word stands: the door's own word in the accent, a press on it
/// opening Add from YouTube's window; `adding` in the accent and `added`
/// led by the kit's check in the ok green, neither taking a press; `!
/// failed` in the gold, a press on it opening the room, where its row is.
/// Only a spot with a press lights under the pointer, in the text colour
/// and the semibold, with the hand. None has a tooltip. Guards a press on
/// words that only say, and the cells' glyph for the check.
#[test]
fn the_door_spot_says_its_job_in_one_word_with_its_tone_and_its_press() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let spot = |words: String, tone, ticked, act| SpotWords { words, tone, ticked, act };
    let spots = [
        (door(), pal.accent),
        (spot(t!("gui.ytdl.word.adding").to_string(), SpotTone::Accent, false, None), pal.accent),
        (spot(t!("gui.ytdl.word.added").to_string(), SpotTone::Ok, true, None), pal.ok),
        (spot(format!("! {}", t!("gui.ytdl.word.failed")), SpotTone::Gold, false, Some(yt(YtAct::List))), pal.gold),
    ];
    for (spot, tone) in spots {
        let what = spot.words.clone();
        let mut rig = Rig::new();
        let lines = Lines::at("music/Vela", Some(spot.clone()));
        let shot = rig.pass(&lines.view(), Vec::new());
        let word = shot.text(&spot.words);
        let x = AFTER_BACK + rig.crumb_width("music/Vela") + 24.0;
        assert!(word.ink == tone && word.font == body(13.0), "{what}: in its tone: {word:?}");
        let tick = shot.inked_in(egui::Rect::from_x_y_ranges(x..=x + 10.0, ONE));
        if spot.ticked {
            assert!(near(word.rect.min.x, x + 16.0), "{what}: 6 after the check");
            assert!(matches!(tick[..], [(_, Some(_), ink)] if ink == pal.ok), "{what}: the kit's check in the ok green: {tick:?}");
        } else {
            assert!(near(word.rect.min.x, x) && tick.is_empty(), "{what}: 24 after the crumb");
        }
        let sensed = shot.out.spots.iter().find(|(_, act)| matches!(act, Act::Yt(_))).map(|(_, act)| act.clone());
        assert_eq!(sensed, spot.act, "{what}: sensed only with a press");

        let at = word.rect.center();
        let hot = rig.rest(&lines.view(), at);
        let (lit, acts) = (hot.text(&spot.words), spot.act.is_some());
        assert_eq!((lit.font == strong(13.0), lit.ink == pal.text, hot.hand()), (acts, acts, acts), "{what}: lit only with a press");
        rig.dwell();
        let still = rig.pass(&lines.view(), Vec::new());
        assert!(still.out.tip.is_none() && still.out.wake.is_none(), "{what}: no tooltip");
        let pressed = rig.press(&lines.view(), at);
        assert_eq!(pressed.presses, spot.act.map(|act| (at, act)).into_iter().collect::<Vec<_>>(), "{what}: its press");
    }
}

/// The word on a peer's page, and every state its own copy may stand in, in
/// the word's place.
const KEEPS: [Option<JobMark>; 9] = [
    None,
    Some(JobMark::Waiting),
    Some(JobMark::Copying),
    Some(JobMark::Stopping),
    Some(JobMark::Kept),
    Some(JobMark::Yours),
    Some(JobMark::Failed),
    Some(JobMark::Stopped),
    Some(JobMark::Refused),
];

/// A peer's page's spot as Keep a copy hands it to the face: the word, or
/// the state `mark`, a button while `live`, drawn or keeping its room.
fn keeps(mark: Option<JobMark>, live: bool, shown: bool) -> (SpotWords, bool) {
    spot_words(&PageSpot { cells: 0, planned: Some(Spot { mark, live }), shown }).expect("a page with a spot")
}

/// What the crumb of a peer ends in.
fn read_only() -> String {
    format!(" · {}", t!("gui.srv.read_only"))
}

/// A line's texts as they stand: words, box, face and ink.
fn stands(texts: Vec<Drawn>) -> Vec<(String, egui::Rect, FontId, Color32)> {
    texts.into_iter().map(|text| (text.words, text.rect, text.font, text.ink)).collect()
}

/// On a peer the crumb ends in " · read-only", dim, right after its leaf: at
/// `/` after "Files" alone, at a library's top, and in a folder. There, 24
/// after it, stands Keep a copy's spot where the door's word would: the word
/// in the accent, or the folder's own copy in one word, its tone as the
/// cells': copying in the accent, kept in the ok green, a trouble behind its
/// "! " in the gold, the rest dim, kept and yours led by the kit's check. Any
/// of them lights under the pointer while its press opens the window, moving
/// nothing on the line; with no press it stands at rest, sensed by nothing;
/// and one that is not drawn leaves its room blank, everything else where it
/// stood. None has a tooltip. In a room wide enough for all of it in any
/// face. Guards the tail in the leaf's ink or on a line that lost it at the
/// top, a state in the word's ink, and a line that closes up as a row is
/// picked up.
#[test]
fn a_peers_line_one_says_read_only_and_keeps_a_copy_where_the_door_would_stand() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::sized(160, 30, true);
    let (baseline, tail, end) = (rig.baseline(ONE), read_only(), 984.0);
    let tail_w = rig.width(&tail, body(13.0));
    let files = t!("gui.nav.files").to_string();
    for (path, back, leaf) in [("", false, files.as_str()), ("peerlib", true, "peerlib")] {
        let lines = Lines { back, ..Lines::peers(path, None) };
        let shot = rig.pass(&lines.view(), Vec::new());
        let (leaf, reads, count) = (shot.text(leaf), shot.text(&tail), shot.text("10 items"));
        assert_eq!(leaf.ink, pal.soft, "{path:?}: the leaf");
        assert!(near(reads.rect.min.x, leaf.rect.max.x) && reads.ink == pal.dim && reads.font == body(13.0), "{path:?}: {reads:?} after {leaf:?}");
        assert!(near(reads.baseline, baseline) && near(count.rect.max.x, end), "{path:?}: {reads:?} {count:?}");
        assert_eq!(shot.line(ONE).last().map(|text| text.words.clone()), Some("10 items".into()), "{path:?}: no word");
        assert!(shot.spot(&Act::KeepWord).is_none(), "{path:?}");
    }

    let path = "peerlib/Boukmanflow";
    let x = AFTER_BACK + rig.crumb_width(path) + tail_w + 24.0;
    for mark in KEEPS {
        let (words, tone, ticked) = match mark {
            None => ("keep a copy", pal.accent, false),
            Some(JobMark::Waiting) => ("waiting", pal.dim, false),
            Some(JobMark::Copying) => ("copying\u{2026}", pal.accent, false),
            Some(JobMark::Stopping) => ("stopping\u{2026}", pal.dim, false),
            Some(JobMark::Kept) => ("kept", pal.ok, true),
            Some(JobMark::Yours) => ("yours", pal.dim, true),
            Some(JobMark::Failed) => ("! failed", pal.gold, false),
            Some(JobMark::Stopped) => ("! stopped", pal.gold, false),
            Some(JobMark::Refused) => ("! refused", pal.gold, false),
            Some(JobMark::Cancelled) => unreachable!("it leaves the word"),
        };
        let live = Lines::peers(path, Some(keeps(mark, true, true)));
        let shot = rig.rest(&live.view(), AWAY);
        let word = shot.text(words);
        let indent = if ticked { 16.0 } else { 0.0 };
        assert!(near(word.rect.min.x, x + indent) && near(word.baseline, baseline), "{words}: 24 after read-only: {word:?}, {x}");
        assert!(word.ink == tone && word.font == body(13.0) && !word.cut, "{words}: in its tone: {word:?}");
        let tick = shot.inked_in(egui::Rect::from_x_y_ranges(x..=x + 10.0, ONE));
        assert_eq!(tick.iter().map(|(.., ink)| *ink).collect::<Vec<_>>(), if ticked { vec![tone] } else { Vec::new() }, "{words}: its check: {tick:?}");
        assert!(near(shot.text(&tail).rect.max.x, x - 24.0) && shot.has("10 items"), "{words}: with all of the line");

        let button = shot.spot(&Act::KeepWord).expect("a button");
        assert!(near(button.min.x, x) && near(button.width(), indent + rig.width(words, strong(13.0))), "{words}: {button:?}");
        let at = button.center();
        let hot = rig.rest(&live.view(), at);
        let lit = hot.text(words);
        assert!(lit.font == strong(13.0) && lit.ink == pal.text && !lit.cut && hot.hand(), "{words}: lit: {lit:?}");
        let places = |shot: &Shot| shot.line(ONE).into_iter().map(|t| (t.words, t.rect.min.x)).collect::<Vec<_>>();
        assert_eq!(places(&hot), places(&shot), "{words}: and nothing moves");
        rig.dwell();
        let still = rig.pass(&live.view(), Vec::new());
        assert!(still.out.tip.is_none() && still.out.wake.is_none(), "{words}: no tooltip");
        assert_eq!(rig.press(&live.view(), at).presses, [(at, Act::KeepWord)], "{words}: its press");

        let rest = stands(shot.line(ONE));
        let dead = rig.rest(&Lines::peers(path, Some(keeps(mark, false, true))).view(), at);
        assert_eq!(stands(dead.line(ONE)), rest, "{words}: dead, it stands at rest under the pointer");
        assert!(dead.spot(&Act::KeepWord).is_none() && !dead.hand(), "{words}: sensed by nothing");
        for live in [true, false] {
            let hidden = Lines::peers(path, Some(keeps(mark, live, false)));
            let shot = rig.rest(&hidden.view(), at);
            let without: Vec<_> = rest.iter().filter(|(said, ..)| said != words).cloned().collect();
            assert_eq!((stands(shot.line(ONE)), without.len()), (without, rest.len() - 1), "{words}: not drawn, its room kept");
            assert!(shot.inked_in(button).is_empty() && shot.spot(&Act::KeepWord).is_none() && !shot.hand(), "{words}: and nothing there");
            assert!(rig.press(&hidden.view(), at).presses.is_empty(), "{words}: nor a press");
        }
    }

    // Short of room, where the spot has put the count out and cut the crumb:
    // hidden, it gives neither back.
    let mut rig = Rig::new();
    let deep = |shown: bool| Lines::peers("peerlib/Vela/Cassini/Live at the Kepler Observatory", Some(keeps(None, true, shown)));
    let mut stood = stands(rig.rest(&deep(true).view(), AWAY).line(ONE));
    assert_eq!(stood.pop().map(|(words, ..)| words), Some("keep a copy".into()));
    assert!(stood[0].0.starts_with('\u{2026}'), "the crumb cut: {stood:?}");
    assert_eq!(stands(rig.rest(&deep(false).view(), AWAY).line(ONE)), stood, "hidden, short of room");
}

/// Every word of either spot stands whole at rest as it does lit, and moves
/// nothing between the two, in the system's face, in Noto Sans, and in faces
/// whose regular sets every word wider than their semibold. Guards a word
/// cut by an ellipsis until the pointer came, with the line empty beside it.
#[test]
fn a_spots_word_is_whole_at_rest_and_moves_nothing_as_it_lights() {
    let _en = in_locale("en");
    for (face, fonts) in faces().into_iter().chain([("a wider regular", Some(wider_at_rest()))]) {
        let mut rig = Rig::sized(160, 30, true);
        if let Some(fonts) = fonts {
            rig.set_in(fonts);
        }
        let spots = KEEPS.map(|mark| Lines::peers("music/Vela", Some(keeps(mark, true, true))));
        for lines in spots.iter().chain([&Lines::at("music/Vela", Some(door()))]) {
            let words = &lines.door.as_ref().expect("a spot").words;
            let act = lines.door.as_ref().and_then(|spot| spot.act.clone()).expect("a button");
            let rest = rig.rest(&lines.view(), AWAY);
            let lit = rig.rest(&lines.view(), rest.text(words).rect.center());
            for (shot, font) in [(&rest, body(13.0)), (&lit, strong(13.0))] {
                let word = shot.text(words);
                assert!(!word.cut && word.font == font, "{face}: {word:?}");
                let button = shot.spot(&act).expect("a button");
                assert!(word.rect.max.x <= button.max.x + 0.01, "{face}: {word:?} in {button:?}");
            }
            let places = |shot: &Shot| shot.line(ONE).into_iter().map(|t| (t.words, t.rect.min.x)).collect::<Vec<_>>();
            assert_eq!(places(&rest), places(&lit), "{face}: {words}");
        }
    }
}

/// A press is the spot's it was aimed at: one on Add from YouTube's word,
/// heard by the pass that drew a peer's in its place, opens nothing, and one
/// on Keep a copy's opens no YouTube window; a session may move between the
/// two. Nor does one on a folder's word, heard once Backspace has the folder
/// above up. Guards two of them under one name.
#[test]
fn a_press_aimed_at_one_spot_is_never_the_other_ones() {
    let _en = in_locale("en");
    let own = Lines::at("music/Vela", Some(door()));
    let peers = |path| Lines { back: true, ..Lines::peers(path, Some(keeps(None, true, true))) };
    let (folder, inside) = (peers("music/Vela"), peers("music/Vela/CD 1"));
    let mut rig = Rig::sized(160, 30, true);
    let (door, keep) = (door().words, t!("gui.discover.keep.keep_word").to_string());
    for two in [[(&own, &door), (&folder, &keep)], [(&folder, &keep), (&inside, &keep)]] {
        // Where the two words lie over one another, so that a press stands on
        // both.
        let boxes = two.map(|(lines, words)| rig.pass(&lines.view(), Vec::new()).text(words).rect);
        let both = boxes[0].intersect(boxes[1]);
        assert!(both.is_positive(), "{boxes:?}");
        for (from, to) in [(two[0].0, two[1].0), (two[1].0, two[0].0)] {
            let _ = rig.rest(&from.view(), both.center());
            let press = vec![button(both.center(), true), button(both.center(), false)];
            assert!(rig.pass(&to.view(), press).presses.is_empty(), "nobody's: {} to {}", from.path, to.path);
        }
    }
}

/// While a peer's folder lists there is no count, and the line stands as it
/// will with one of two figures: whether read-only is on it, and where the
/// spot stands, is settled before the folder lands. So as it does the count
/// comes in at the right, where it fits, and nothing else changes, with a
/// spot and without one. The room a column narrower at a time, from one that
/// holds all of it to one where the count goes too, however narrow the face
/// makes that. Guards read-only gone with the count, which drew the word to
/// the left at every drill and let it out again as the folder landed; and
/// read-only let in by the count's room, which at the opening size put it on
/// for as long as a folder listed.
#[test]
fn as_a_peers_folder_lands_its_count_comes_in_and_nothing_else_moves() {
    let _en = in_locale("en");
    let mut rig = Rig::sized(160, 30, true);
    let tail = read_only();
    let word = t!("gui.discover.keep.keep_word").to_string();
    for spot in [Some(keeps(None, true, true)), None] {
        let landed = Lines { count: Some("10 items".into()), ..Lines::peers("music/Vela", spot.clone()) };
        let listing = Lines { count: None, ..landed.clone() };
        let mut ways = std::collections::BTreeSet::new();
        for width in (8..=90).rev() {
            rig.part.width = width;
            let before = rig.pass(&listing.view(), Vec::new());
            let after = rig.pass(&landed.view(), Vec::new());
            // Below that the line is the plain one, its crumb cut for the
            // count.
            if !after.has(if spot.is_some() { word.as_str() } else { "Files" }) {
                break;
            }
            let mut line = stands(after.line(ONE));
            line.retain(|(words, ..)| words != "10 items");
            assert_eq!(stands(before.line(ONE)), line, "{width} columns: the count alone comes in");
            ways.insert((after.has(&tail), after.has("10 items")));
        }
        let steps = if spot.is_some() { vec![(false, false), (false, true), (true, true)] } else { vec![(false, true), (true, true)] };
        assert_eq!(ways.into_iter().collect::<Vec<_>>(), steps, "every step of it: read-only, and the count");
    }
}

/// The same at the size the window opens in, for folders of a peer's library
/// and in whatever face the system has: the word stands where it stood while
/// the folder listed, and read-only is on both lines or on neither. Guards
/// the 65 points the word went to the left at every drill.
#[test]
fn at_the_opening_size_a_drill_moves_neither_the_word_nor_read_only() {
    let _en = in_locale("en");
    let word = t!("gui.discover.keep.keep_word").to_string();
    let mut rig = Rig::new();
    for path in ["peerlib/Boukmanflow", "peerlib/Boukmanflow/Borrowed Tapes"] {
        let landed = Lines::peers(path, Some(keeps(None, true, true)));
        let listing = rig.pass(&Lines { count: None, ..landed.clone() }.view(), Vec::new());
        for count in ["10 items", "37 items"] {
            let shot = rig.pass(&Lines { count: Some(count.into()), ..landed.clone() }.view(), Vec::new());
            assert_eq!(shot.has(&read_only()), listing.has(&read_only()), "{path}, {count}: read-only");
            let (was, is) = (listing.text(&word).rect.min.x, shot.text(&word).rect.min.x);
            assert!(near(was, is), "{path}, {count}: the word went from {was} to {is}");
        }
    }
}

/// How the folder's copy stands takes the word's place and moves nothing: as a
/// copy waits, comes over and is kept, and as it stops or fails, the crumb,
/// read-only and the count are what they were with the word, each where it
/// was, and the state starts where the word did, in every language, the room a
/// column narrower at a time down to one that cuts the crumb. A state that is
/// wider than the word, as one with its check may be in Japanese or Chinese,
/// has its own width and is left out. Guards read-only and the count coming back as a copy
/// starts, and going again as its state is let go, with no press.
#[test]
fn a_copy_that_starts_and_is_kept_leaves_a_peers_line_one_where_the_word_had_it() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let mut rig = Rig::sized(160, 30, true);
    let (word, _) = keeps(None, true, true);
    let word_w = rig.word_width(&word.words);
    let fits = |rig: &Rig, spot: &SpotWords| rig.word_width(&spot.words) + if spot.ticked { 16.0 } else { 0.0 } <= word_w;
    let states: Vec<SpotWords> = KEEPS[1..].iter().map(|mark| keeps(*mark, true, true).0).filter(|spot| fits(&rig, spot)).collect();
    assert!(states.len() >= if locale == "en" { 8 } else { 4 }, "{locale}: mostly the narrower: {states:?}");
    let mut stood = std::collections::BTreeSet::new();
    for width in (30..=90).rev() {
        rig.part.width = width;
        // The line without its spot, and where that starts, its check's room
        // and all.
        let mut line = |spot: &SpotWords| {
            let shot = rig.pass(&Lines::peers("peerlib/Boukmanflow", Some((spot.clone(), true))).view(), Vec::new());
            let (own, rest): (Vec<_>, Vec<_>) = stands(shot.line(ONE)).into_iter().partition(|(said, ..)| *said == spot.words);
            (own.first().map(|(_, rect, ..)| rect.min.x - if spot.ticked { 16.0 } else { 0.0 }), rest)
        };
        let (from, with) = line(&word);
        for spot in &states {
            let (at, rest) = line(spot);
            assert_eq!(rest, with, "{locale}, {width} columns, {:?}: the rest of the line", spot.words);
            let there = match (at, from) {
                (Some(at), Some(from)) => near(at, from),
                (at, from) => at == from,
            };
            assert!(there, "{locale}, {width} columns, {:?}: from {at:?}, the word from {from:?}", spot.words);
        }
        stood.insert((from.is_some(), with.len()));
    }
    assert!(stood.len() >= 4, "{locale}: the word and the pieces beside it gave way: {stood:?}");
}

/// In every language, in the system's face and in Noto Sans, at every scale
/// and in windows dragged to an odd size, a peer's line one gives way in
/// points, piece by piece, as its widths say: all of it while it fits, the
/// spot 24 after the crumb and 8 before the count, how a copy stands with the
/// word's room at the least; then without read-only;
/// then without the count, the spot 8 in from the room's right at the latest;
/// then with the crumb cut from its left, to 96 points; then the plain line,
/// without the spot: all of it, the count 16 after; without read-only; and at
/// last its crumb cut. With no count, or no spot, the pieces it has go in the
/// same order, read-only where a count of two figures would put it out. Once
/// read-only is gone the line stands, piece for piece, as your own server's
/// would with a spot of that room. No piece lies over another, and every line's
/// letters keep inside it. The room is the narrowest that holds each
/// step, and a column less. No window is so narrow that the spot goes: the
/// part of the frame alone is taken to that. Guards a piece out of turn, a
/// spot that lost its word's room to a hair, and the cells' whole folders cut
/// where the window cuts letters.
#[test]
fn a_peers_line_one_gives_way_read_only_first_then_the_count_the_crumb_and_the_spot() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Way {
        Whole,
        NoTail,
        NoCount,
        Cut,
        Plain,
        PlainNoTail,
        PlainCut,
    }
    let (files, tail) = (t!("gui.nav.files").to_string(), read_only());
    let items = crate::gui::discover::plural("gui.files.items", 1234);
    let deep = "peerlib/Vela/Cassini/Live at the Kepler Observatory";
    let every: Vec<Option<(SpotWords, bool)>> = std::iter::once(None).chain(KEEPS.map(|mark| Some(keeps(mark, true, true)))).collect();
    let mut seen = std::collections::BTreeSet::new();
    for (face, fonts) in faces() {
        for (k, (window, cells, part)) in windows().into_iter().enumerate() {
            let mut rig = Rig::new();
            if let Some(fonts) = &fonts {
                rig.set_in(fonts.clone());
            }
            (rig.cells, rig.part) = (cells, part);
            // Everything at the opening size; the word and the widest path in
            // the other windows.
            let (paths, spots) = if k == 0 { (vec!["", "peerlib", "peerlib/Boukmanflow", deep], &every[..]) } else { (vec![deep], &every[1..2]) };
            let (tail_w, count_w) = (rig.width(&tail, body(13.0)), rig.count_width(&items));
            let word_w = rig.width(&t!("gui.discover.keep.keep_word"), strong(13.0));
            // The count to come, which read-only leaves room for already.
            let to_come = rig.count_width(&crate::gui::discover::plural("gui.files.items", 10));
            for (path, spot) in paths.iter().flat_map(|path| spots.iter().map(move |spot| (*path, spot))) {
                let back = !path.is_empty();
                let at = geom(cells, part, 0);
                let x0 = at.left + if back { 24.0 } else { 0.0 };
                let crumb = if back { rig.crumb_width(path) } else { rig.width(&files, body(13.0)) };
                let indent = spot.as_ref().map_or(0.0, |(spot, _)| if spot.ticked { 16.0 } else { 0.0 });
                let own_w = spot.as_ref().map(|(spot, _)| indent + rig.width(&spot.words, strong(13.0)));
                let spot_w = own_w.map(|own| own.max(word_w));
                for count in [Some(count_w), None] {
                    let lines = Lines { back, count: count.map(|_| items.clone()), ..Lines::peers(path, spot.clone()) };
                    // The steps, each with the least room from the crumb's
                    // start that holds it.
                    let mut steps: Vec<(Way, f32)> = Vec::new();
                    if let Some(spot) = spot_w {
                        steps.push((Way::Whole, crumb + tail_w + 24.0 + spot + 8.0 + count.unwrap_or(to_come)));
                        steps.extend(count.map(|count| (Way::NoTail, crumb + 24.0 + spot + 8.0 + count)));
                        steps.extend([(Way::NoCount, crumb + 24.0 + spot), (Way::Cut, crumb.min(96.0) + 24.0 + spot)]);
                    }
                    let after = count.map_or(0.0, |count| 16.0 + count);
                    steps.extend([(Way::Plain, crumb + tail_w + 16.0 + count.unwrap_or(to_come)), (Way::PlainNoTail, crumb + after), (Way::PlainCut, 0.0)]);
                    let room = |width: u16| cells.rect(Rect { width, ..part }).max.x - 8.0 - x0;
                    let most = cells.grid.width - part.x;
                    let mut widths = vec![part.width];
                    for (_, least) in &steps {
                        let holds = (14..=most).find(|width| room(*width) >= *least).unwrap_or(most);
                        widths.extend([holds, holds - 1]);
                    }
                    for width in widths {
                        rig.part.width = width;
                        let room = room(width);
                        if steps.iter().any(|(_, least)| (room - least).abs() < 0.01) {
                            continue;
                        }
                        let way = steps.iter().find(|(_, least)| *least <= room).expect("the last holds in any").0;
                        // Narrower than an ellipsis nothing is left to cut.
                        if way == Way::PlainCut && room - after < 16.0 {
                            continue;
                        }
                        seen.insert(way);
                        let what = format!("{locale}, {face}, {window}, {width} columns, {path:?}, {:?}, count {}: {way:?}", spot.as_ref().map(|(s, _)| &s.words), count.is_some());
                        let shot = rig.pass(&lines.view(), Vec::new());
                        let line = shot.line(at.line_one);
                        let find = |words: &str| line.iter().find(|text| text.words == words);
                        for pair in line.windows(2) {
                            assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.01, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                        }
                        let bands = [at.line_one, at.line_two, Rangef::new(at.rows.min.y, at.rows.min.y + 20.0)];
                        feet_inside(&shot, cells.ppp, &bands, &what);

                        let reads = matches!(way, Way::Whole | Way::Plain);
                        let counts = count.is_some() && !matches!(way, Way::NoCount | Way::Cut);
                        let says = spot.as_ref().filter(|_| way <= Way::Cut).map(|(spot, _)| spot.words.as_str());
                        assert_eq!((find(&tail).is_some(), find(&items).is_some()), (reads, counts), "{what}: read-only, and the count: {line:?}");
                        if let Some(reads) = find(&tail) {
                            assert!(near(reads.rect.min.x, x0 + crumb), "{what}: read-only right after the crumb: {reads:?}");
                        }
                        if let Some(count) = find(&items) {
                            assert!(near(count.rect.max.x, x0 + room), "{what}: the count 8 in: {count:?}");
                        }
                        let drawn = spot.as_ref().and_then(|(spot, _)| find(&spot.words));
                        assert_eq!(drawn.map(|text| text.words.as_str()), says, "{what}: the spot");
                        let spot_x = match way {
                            Way::Whole => x0 + crumb + tail_w + 24.0,
                            Way::NoTail | Way::NoCount => x0 + crumb + 24.0,
                            _ => x0 + room - spot_w.unwrap_or(0.0),
                        };
                        if let Some(word) = drawn {
                            assert!(near(word.rect.min.x, spot_x + indent) && !word.cut, "{what}: the spot at {spot_x}: {word:?}");
                        }
                        let others: Vec<&Drawn> = line.iter().filter(|text| Some(text.words.as_str()) != says && text.words != tail && text.words != items).collect();
                        let shown: String = others.iter().map(|text| text.words.as_str()).collect();
                        let ends = others.last().map_or(x0, |text| text.rect.max.x);
                        match way {
                            // As much of the path's end as its room holds.
                            Way::Cut => {
                                let end = shown.strip_prefix('\u{2026}').unwrap_or_else(|| panic!("{what}: {shown:?}"));
                                assert!(path.ends_with(end) && ends <= spot_x - 24.0 + 0.01, "{what}: {shown:?} to {ends}");
                                assert!(end == path || ends > spot_x - 24.0 - 16.0, "{what}: no more than it had to: {shown:?} to {ends}");
                            }
                            // "Files" alone is cut by the face, whose cut
                            // words end on a whole point.
                            Way::PlainCut => {
                                assert!(ends <= x0 + room - after + 1.0, "{what}: {shown:?} to {ends}, the count 16 after {}", x0 + room - after);
                            }
                            _ => assert!(shown == format!("{files}{path}") && near(ends, x0 + crumb), "{what}: whole: {shown:?} to {ends}"),
                        }

                        // The door has the room of its own words alone.
                        if !reads && own_w == spot_w {
                            let own = rig.pass(&Lines { peer: false, ..lines.clone() }.view(), Vec::new());
                            let inked = |shot: &Shot| shot.inked_in(egui::Rect::from_x_y_ranges(at.left..=at.right, at.line_one));
                            assert_eq!((stands(own.line(at.line_one)), inked(&own)), (stands(line), inked(&shot)), "{what}: as your own server's");
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen.len(), 7, "{locale}: every step stood somewhere: {seen:?}");
}

/// The filter at rest is a field 120 points wide and 24 tall at the room's
/// left, which never grows with the room: on the ground in the strong edge,
/// its magnifier 9 in and "filter" 27 in, both dim, "filter" on the baseline
/// of the verbs beside it. Under the pointer its edge turns dim, with the
/// hand; a press opens the filter; after the dwell its tooltip is "filter",
/// and "filter — f" with key hints on. Guards a glyph in the tip, the field
/// growing in a wide room, and its words a pixel off the line's.
#[test]
fn the_filter_at_rest_is_a_field_that_opens_the_filter() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let lines = Lines::main();
    let field = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 120.0, TWO);
    let glass = egui::Rect::from_x_y_ranges(LEFT + 9.0..=LEFT + 21.0, 58.0..=70.0);
    let word = t!("gui.bar.filter").to_string();
    for open in [true, false] {
        let mut rig = Rig::sized(100, 30, open);
        let shot = rig.pass(&lines.view(), Vec::new());
        assert_eq!(shot.spot(&Act::BarFilter), Some(field), "the queue open {open}: 120 points wide");
        assert!(shot.outlined(Stroke::new(1.0, pal.edge_strong)).contains(&field), "the strong edge");
        let ring = shot.inked_in(glass);
        assert!(ring.len() == 2 && ring.iter().all(|(.., ink)| *ink == pal.dim), "the magnifier 9 in, dim: {ring:?}");
        let words = shot.text(&word);
        assert!(near(words.rect.min.x, LEFT + 27.0) && words.ink == pal.dim && words.font == body(13.0), "{words:?}");
        let play = shot.text(&t!("gui.bar.play"));
        assert!(near(words.baseline, play.baseline), "the queue open {open}: on the verbs' baseline: {words:?} {play:?}");
    }

    let mut rig = Rig::new();
    let at = pos2(LEFT + 60.0, 64.0);
    let hot = rig.rest(&lines.view(), at);
    assert!(hot.outlined(Stroke::new(1.0, pal.dim)).contains(&field) && hot.hand(), "its edge dim under the pointer, with the hand");
    for hints in [false, true] {
        rig.key_hints = hints;
        let _ = rig.rest(&lines.view(), at);
        rig.dwell();
        let tip = rig.pass(&lines.view(), Vec::new()).tip();
        let want = if hints { format!("{word} \u{2014} f") } else { word.clone() };
        assert_eq!(tip, Some(want), "key hints {hints}");
        let _ = rig.rest(&lines.view(), pos2(300.0, 300.0));
    }
    assert_eq!(rig.press(&lines.view(), at).presses, [(at, Act::BarFilter)], "a press opens the filter");
}

/// While the filter takes the keys line two is its field, to 8 in from the
/// room's right: the accent's edge, the magnifier dim 9 in, what was typed
/// from 27 in in the text colour, not the accent, on the baseline of the
/// verbs and of the chip Enter makes of it, what the input method composes
/// underlined after it and the caret after that, 18 points tall in the
/// accent and steady from pass to pass. Before a letter no placeholder, the
/// caret 27 in. A long value is windowed so the caret shows. The clear
/// stands inside its right end and lets the filter go; a press on the words
/// is nobody's and shows no hand; no verbs stand. Guards a press on the
/// field doing something, the caret off view, field_box's lit accent or
/// placeholder, and words that jump a pixel as Enter keeps them.
#[test]
fn the_live_filter_is_the_whole_line_with_its_value_caret_composition_and_clear() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let field = egui::Rect::from_x_y_ranges(LEFT..=END, TWO);
    let carets = |shot: &Shot| shot.fills(pal.accent).into_iter().filter(|r| near(r.width(), 1.0)).collect::<Vec<_>>();
    let live = |filter: &str, composition: &str| Lines { live: true, filter: filter.into(), composition: composition.into(), ..Lines::main() };
    let words_in = LEFT + 27.0;

    let typed = live("cassini v", "");
    let shot = rig.pass(&typed.view(), Vec::new());
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&field), "the whole line, in the accent's edge");
    let ring = shot.inked_in(egui::Rect::from_x_y_ranges(LEFT + 9.0..=LEFT + 21.0, 58.0..=70.0));
    assert!(ring.len() == 2 && ring.iter().all(|(.., ink)| *ink == pal.dim), "the magnifier dim: {ring:?}");
    let value = shot.text("cassini v");
    assert!(near(value.rect.min.x, words_in) && value.ink == pal.text && value.font == body(13.0), "the value: {value:?}");
    let kept = rig.pass(&Lines { filter: "cassini v".into(), ..Lines::main() }.view(), Vec::new());
    let (chip, play) = (kept.text("cassini v"), kept.text(&t!("gui.bar.play")));
    assert!(near(value.baseline, play.baseline) && near(value.baseline, chip.baseline), "on the verbs' baseline, as Enter's chip: {play:?} {chip:?}");
    let caret = carets(&shot);
    let after = (words_in + rig.width("cassini v", body(13.0))).round();
    assert!(matches!(caret[..], [bar] if near(bar.height(), 18.0) && near(bar.min.x, after)), "the caret after it: {caret:?}");
    rig.time += 0.6;
    assert_eq!(carets(&rig.pass(&typed.view(), Vec::new())), caret, "steady");
    let verbs = [t!("gui.bar.play").to_string(), t!("gui.bar.queue").to_string(), t!("gui.shuffle_word").to_string()];
    assert!(verbs.iter().all(|verb| !shot.has(verb)) && shot.spot(&Act::BarPlay).is_none(), "no verbs");
    let clear = egui::Rect::from_x_y_ranges(END - 22.0..=END - 2.0, 54.0..=74.0);
    assert_eq!(shot.spot(&Act::BarClear), Some(clear), "the clear inside its right end");
    let cross = shot.inked_in(clear);
    assert!(cross.len() == 2 && cross.iter().all(|(_, width, ink)| *width == Some(1.6) && *ink == pal.dim), "the cross, dim: {cross:?}");

    let empty = rig.pass(&live("", "").view(), Vec::new());
    assert!(empty.line(TWO).is_empty(), "before a letter no placeholder: {:?}", empty.line(TWO));
    assert!(matches!(carets(&empty)[..], [bar] if near(bar.min.x, words_in)), "the caret 27 in");

    let composing = rig.pass(&live("cassini", "\u{304b}").view(), Vec::new());
    let line = composing.text("cassini\u{304b}");
    assert_eq!(line.underlined, ["\u{304b}"], "the composition underlined after what was typed");
    let after = (words_in + rig.width("cassini\u{304b}", body(13.0))).round();
    assert!(matches!(carets(&composing)[..], [bar] if (bar.min.x - after).abs() <= 1.0), "the caret after the composition");

    let long = live(&"cassini viii ".repeat(12), "");
    let caret = carets(&rig.pass(&long.view(), Vec::new()));
    assert!(matches!(caret[..], [bar] if bar.min.x >= words_in && bar.max.x <= END - 22.0), "windowed to the caret: {caret:?}");

    let on_words = pos2(LEFT + 60.0, 64.0);
    assert!(!rig.rest(&typed.view(), on_words).hand(), "the arrow over the words");
    assert!(rig.press(&typed.view(), on_words).presses.is_empty(), "a press on the words is nobody's");
    assert_eq!(rig.press(&typed.view(), clear.center()).presses, [(clear.center(), Act::BarClear)], "the clear lets it go");
}

/// A filter kept stands as a chip 52 points wider than its words: the strong
/// edge on the ground, the magnifier 8 in and the words 26 in, both in the
/// accent's semibold at rest and in the text colour under the pointer, with
/// the hand. A press on the magnifier, on the words or on the 4 points after
/// them opens the filter on them again; the clear inside its right end lets
/// it go. Words past 192 points are cut with an ellipsis, and play still
/// stands beside the widest chip. Guards a press on the chip's magnifier
/// lost, and a chip that pushes play out.
#[test]
fn a_standing_filter_is_a_chip_as_wide_as_its_words_with_its_clear_inside() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let chip = Lines { filter: "cassini v".into(), ..Lines::main() };
    let w = rig.width("cassini v", strong(13.0));
    let shot = rig.pass(&chip.view(), Vec::new());
    let frame = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 52.0 + w, TWO);
    let edges = shot.outlined(Stroke::new(1.0, pal.edge_strong));
    assert!(edges.iter().any(|rect| same(*rect, frame)), "as wide as its words and 52: {edges:?}");
    let glass = egui::Rect::from_x_y_ranges(LEFT + 8.0..=LEFT + 20.0, 58.0..=70.0);
    let ring = shot.inked_in(glass);
    assert!(ring.len() == 2 && ring.iter().all(|(.., ink)| *ink == pal.accent), "the magnifier 8 in, in the accent: {ring:?}");
    let words = shot.text("cassini v");
    assert!(near(words.rect.min.x, LEFT + 26.0) && words.font == strong(13.0) && words.ink == pal.accent, "{words:?}");

    let hot = rig.rest(&chip.view(), words.rect.center());
    let lit = hot.inked_in(glass).iter().all(|(.., ink)| *ink == pal.text);
    assert!(hot.text("cassini v").ink == pal.text && lit && hot.hand(), "both in the text colour under the pointer");
    for (at, what) in [(glass.center(), "the magnifier"), (words.rect.center(), "the words"), (pos2(LEFT + 26.0 + w + 2.0, 64.0), "the room after them")] {
        assert_eq!(rig.press(&chip.view(), at).presses, [(at, Act::BarFilter)], "a press on {what}");
    }
    let clear = egui::Rect::from_x_y_ranges(LEFT + 30.0 + w..=LEFT + 50.0 + w, 54.0..=74.0);
    assert!(shot.spot(&Act::BarClear).is_some_and(|rect| same(rect, clear)), "the clear inside its right end");
    assert_eq!(rig.press(&chip.view(), clear.center()).presses, [(clear.center(), Act::BarClear)]);

    let sixty: String = "Symphony No 9 in D minor Op 125 Choral ".repeat(2).chars().take(60).collect();
    let long = Lines { filter: sixty, ..Lines::main() };
    let shot = rig.pass(&long.view(), Vec::new());
    let cut = shot.line(TWO).into_iter().find(|t| t.font == strong(13.0)).expect("the chip's words");
    assert!(cut.cut && cut.rect.width() <= 192.0 + 0.01, "cut at 192 points: {cut:?}");
    let frame = shot.outlined(Stroke::new(1.0, pal.edge_strong)).into_iter().find(|rect| near(rect.min.y, TWO.min)).expect("the chip");
    assert!(frame.width() <= 244.0 + 0.01, "the widest chip: {frame:?}");
    assert!(shot.spot(&Act::BarPlay).is_some(), "play stands beside it");
}

/// The whole-list verbs stand only while the list holds tracks and the
/// filter does not take the keys: play, queue all and shuffle, each its
/// mark, 6, its word, 6 points either side, 4 apart, ending 8 in. In a room
/// wide enough for all three, play's mark and word in the accent, the
/// others dim, all in the body at rest; under the pointer each in the text
/// colour and the semibold, with the hand and no fill, nothing moving.
/// Queue all's mark is the 10-point plus, shuffle's drawn at 12 points
/// stroked 1.2. Where the filter at rest or a chip crowds them they go from
/// the tail while less than 16 points would stand between them, shuffle
/// first: at 800×480 beside the filter at rest, and beside a chip one
/// letter longer at a time, as many stand as leave 16 points before them
/// and one more would not; three, two and play alone each stand at some
/// step, and the widest chip leaves play alone. Beside a filter's edge an
/// eighth of a point short of where three, then two, leave exactly 16
/// points, and on a quarter point at a time to an eighth short of two
/// points, they stand; as far past it, one fewer. Guards verbs moving under
/// the pointer, play popped, every verb alike, and a room before the verbs
/// of other than 16 points, to an eighth of a point, in any face: the
/// letter sweep alone caught only a room some points off, by where its
/// chips' edges fell in the face in use.
#[test]
fn the_verbs_stand_only_with_tracks_and_give_way_from_the_tail_without_moving_under_the_pointer() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    // 1280×800's room, ending at 984: wide enough for all three in any face.
    let mut roomy = Rig::sized(160, 30, true);
    let end = 984.0;
    let verbs = [
        (Act::BarPlay, t!("gui.bar.play").to_string(), 10.0),
        (Act::BarQueueAll, t!("gui.bar.queue").to_string(), 10.0),
        (Act::BarShuffle, t!("gui.shuffle_word").to_string(), 12.0),
    ];
    let acts: Vec<Act> = verbs.iter().map(|(act, ..)| act.clone()).collect();
    let stood = |shot: &Shot| -> Vec<(Act, egui::Rect)> {
        shot.out.spots.iter().filter(|(_, act)| acts.contains(act)).map(|(rect, act)| (act.clone(), *rect)).collect()
    };
    // Each verb's box: its mark and its word in the semibold, 6 either side
    // and between.
    let boxed: Vec<f32> = verbs.iter().map(|(_, words, mark)| 6.0 + mark + 6.0 + rig.width(words, strong(13.0)) + 6.0).collect();
    let wide = |k: usize| boxed[k];

    let main = Lines::main();
    let shot = roomy.pass(&main.view(), Vec::new());
    let boxes = stood(&shot);
    assert_eq!(boxes.iter().map(|(act, _)| act.clone()).collect::<Vec<_>>(), acts, "all three beside the filter at rest");
    assert!(near(boxes[2].1.max.x, end), "ending 8 in");
    assert!(shot.fills(pal.raised).is_empty(), "no fill");
    for (k, (_, words, mark)) in verbs.iter().enumerate() {
        let rect = boxes[k].1;
        assert!(near(rect.width(), wide(k)) && rect.y_range() == TWO, "{words}: {rect:?}");
        if k > 0 {
            assert!(near(rect.min.x - boxes[k - 1].1.max.x, 4.0), "{words}: 4 after the one before");
        }
        let tone = if k == 0 { pal.accent } else { pal.dim };
        let text = shot.text(words);
        assert!(text.ink == tone && text.font == body(13.0) && near(text.rect.min.x, rect.min.x + 12.0 + mark), "{words}: {text:?}");
        let inked = shot.inked_in(egui::Rect::from_x_y_ranges(rect.min.x..=rect.min.x + 12.0 + mark, TWO));
        assert!(!inked.is_empty() && inked.iter().all(|(.., ink)| *ink == tone), "{words}: its mark in its tone: {inked:?}");
        let piece = |(r, w, _): &Inked| (near(r.width(), 0.0) || near(r.height(), 0.0)) && near(r.width().max(r.height()), 8.0) && *w == Some(1.5);
        let span = inked.iter().fold(egui::Rect::NOTHING, |all, (r, ..)| all.union(*r));
        match k {
            0 => assert!(matches!(inked[..], [(r, None, _)] if near(r.width(), 6.0) && near(r.height(), 7.0)), "play's triangle: {inked:?}"),
            1 => assert!(inked.len() == 2 && inked.iter().all(piece), "queue all's 10-point plus: {inked:?}"),
            _ => assert!(inked.iter().all(|(_, w, _)| *w == Some(1.2)) && span.width() <= 12.0 && span.height() <= 12.0, "shuffle at 12: {inked:?}"),
        }
    }

    for (k, (act, words, mark)) in verbs.iter().enumerate() {
        let at = boxes[k].1.center();
        let hot = roomy.rest(&main.view(), at);
        assert_eq!(stood(&hot), boxes, "{words}: nothing moves under the pointer");
        let text = hot.text(words);
        let inked = hot.inked_in(egui::Rect::from_x_y_ranges(boxes[k].1.min.x..=boxes[k].1.min.x + 12.0 + mark, TWO));
        assert!(text.font == strong(13.0) && text.ink == pal.text && inked.iter().all(|(.., ink)| *ink == pal.text), "{words}: lit");
        assert!(hot.hand() && hot.fills(pal.raised).is_empty(), "{words}: the hand, no fill");
        assert_eq!(roomy.press(&main.view(), at).presses, [(at, act.clone())], "{words}: its press");
    }

    for (lines, what) in [(Lines { verbs: false, ..Lines::main() }, "no tracks"), (Lines { live: true, ..Lines::main() }, "the filter open")] {
        let shot = rig.pass(&lines.view(), Vec::new());
        assert!(stood(&shot).is_empty() && verbs.iter().all(|(_, words, _)| !shot.has(words)), "{what}: none");
    }

    // The rule to the point, whatever the face's widths: the face's own pen
    // draws the verbs beside a filter's edge an eighth of a point either side
    // of where all three, then play and queue all, leave exactly 16 points
    // before them, and on a quarter point at a time to an eighth short of two
    // points off. Short of that edge they stand; past it the tail one goes.
    let all = rig.verbs_beside(LEFT);
    assert_eq!(all.iter().map(|(_, act)| act.clone()).collect::<Vec<_>>(), acts, "all three beside an edge at the room's left");
    for n in [3, 2] {
        let edge = END - (all[n - 1].0.max.x - all[0].0.min.x) - 16.0;
        for step in 0..8 {
            let off = 0.125 + 0.25 * step as f32;
            for (ends, count) in [(edge - off, n), (edge + off, n - 1)] {
                let beside = rig.verbs_beside(ends);
                let what = format!("an edge {:+} points from where {n} leave 16", ends - edge);
                assert!(beside.iter().map(|(_, act)| act.clone()).eq(acts[..count].iter().cloned()), "{what}: {count} should stand from play: {beside:?}");
                assert!(near(beside[count - 1].0.max.x, END), "{what}: ending 8 in");
            }
        }
    }

    // At 800×480 beside the filter at rest, then beside a chip one letter
    // longer at a time up to the widest. No letter is 16 points wide, so in
    // any face some step leaves the verbs fewer than 16 points from the
    // field, and every count of them stands at some step.
    let sixty: String = "Symphony No 9 in D minor Op 125 Choral ".repeat(2).chars().take(60).collect();
    let mut seen = [false; 3];
    for filter in std::iter::once(String::new()).chain((1..=60).map(|k| sixty.chars().take(k).collect())) {
        let shot = rig.pass(&Lines { filter: filter.clone(), ..Lines::main() }.view(), Vec::new());
        let field = shot.outlined(Stroke::new(1.0, pal.edge_strong)).into_iter().find(|rect| near(rect.min.y, TWO.min)).expect("the field");
        let boxes = stood(&shot);
        let n = boxes.len();
        assert!(n >= 1 && boxes.iter().map(|(act, _)| act.clone()).eq(acts[..n].iter().cloned()), "{filter:?}: from the tail: {boxes:?}");
        assert!(near(boxes[n - 1].1.max.x, END), "{filter:?}: ending 8 in");
        let left = boxes[0].1.min.x;
        assert!(n == 1 || left - field.max.x >= 16.0 - 0.01, "{filter:?}: 16 points from the field");
        if n < 3 {
            assert!(left - 4.0 - wide(n) - field.max.x < 16.0, "{filter:?}: another would come within 16 points of the field");
        }
        seen[n - 1] = true;
    }
    assert_eq!(seen, [true; 3], "play alone, two verbs and all three, each beside some chip");
    let widest = rig.pass(&Lines { filter: "Symphony No 9 in D minor Op 125 Choral ".repeat(2), ..Lines::main() }.view(), Vec::new());
    assert_eq!(stood(&widest).iter().map(|(act, _)| act.clone()).collect::<Vec<_>>(), [Act::BarPlay], "the widest chip leaves play alone");
}

// ── The rows ───────────────────────────────────────────────────────────────

/// Row `k`'s line at 100×30: 20 points tall, from 48 under the top of the
/// room's first row.
fn row(k: usize) -> Rangef {
    let top = 80.0 + 20.0 * k as f32;
    Rangef::new(top, top + 20.0)
}

/// Row `k`'s box.
fn row_box(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, row(k))
}

/// A point on row `k`'s name, clear of its verbs.
fn on_row(k: usize) -> Pos2 {
    pos2(LEFT + 100.0, row(k).center())
}

/// Row `k`'s lead slot.
fn lead(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, row(k))
}

/// Verb `j`'s slot on row `k`: play now at 408, add next at 432, add to the
/// end at 456 and the sheet at 480, each 20 wide.
fn verb_at(k: usize, j: usize) -> egui::Rect {
    let left = 408.0 + 24.0 * j as f32;
    egui::Rect::from_x_y_ranges(left..=left + 20.0, row(k))
}

/// What verb `j` of a track's row does to the entry at `index`.
fn verb_act(j: usize, index: usize) -> Act {
    match j {
        0 => Act::PaneRow(List::Files, index, RowVerb::Now),
        1 => Act::PaneRow(List::Files, index, RowVerb::Next),
        2 => Act::PaneRow(List::Files, index, RowVerb::Queue),
        _ => Act::More(Tab::Files, index),
    }
}

/// A track of the folder, `seconds` long, named for its file.
fn track(name: &str, seconds: f64) -> Entry {
    let metadata = TrackMetadata { title: Some(name.into()), duration: Some(seconds), ..Default::default() };
    let track = Track { filepath: format!("music/Vela/Cassini/{name}"), metadata };
    Entry::Track { label: name.into(), track: Box::new(track) }
}

/// A folder in the folder.
fn folder(name: &str) -> Entry {
    Entry::Dir { label: name.into(), path: format!("music/Vela/Cassini/{name}") }
}

/// `n` tracks, "Track 00" on, each 4:12.
fn tracks(n: usize) -> Vec<Entry> {
    (0..n).map(|i| track(&format!("Track {i:02}"), 252.0)).collect()
}

/// A folder's listing as a test hands it to the face, owned: Main's head
/// over the rows of `entries` from `first` on, as many as `fit`.
struct Listed {
    lines: Lines,
    entries: Vec<Entry>,
    first: usize,
    fit: usize,
    cursor: Option<usize>,
    playing: Option<String>,
    verbs: bool,
    nothing_matched: bool,
    /// The marks of the rows on view, a peer's.
    marks: Vec<Option<JobMark>>,
}

impl Listed {
    /// Main's folder (Main.dc.html's ROWS): `..`, two folders and eight
    /// tracks, the fourth playing.
    fn main() -> Listed {
        let tracks = [("I", 252.0), ("II", 228.0), ("III", 365.0), ("IV", 302.0), ("V", 280.0), ("VI", 201.0), ("VII", 433.0), ("VIII", 357.0)];
        let mut entries = vec![Entry::Parent, folder("Demos"), folder("Live at Kepler")];
        entries.extend(tracks.iter().enumerate().map(|(i, (n, seconds))| track(&format!("{:02} Cassini {n}.flac", i + 1), *seconds)));
        Listed { playing: Some("music/Vela/Cassini/04 Cassini IV.flac".into()), ..Listed::of(entries) }
    }

    /// `entries` from the top, 16 rows of them on view at 100×30.
    fn of(entries: Vec<Entry>) -> Listed {
        Listed { lines: Lines::main(), entries, first: 0, fit: 16, cursor: None, playing: None, verbs: true, nothing_matched: false, marks: Vec::new() }
    }

    /// What the face draws from: the window over the entries as the slot
    /// lays it out (`ListView::window`).
    fn view(&self) -> FilesView<'_> {
        let visible = self.fit.min(self.entries.len());
        let rows = Rows {
            list: List::Files,
            entries: &self.entries,
            places: Places::After(0),
            first: self.first.min(self.entries.len() - visible),
            visible,
            cursor: self.cursor,
            playing: self.playing.as_deref(),
            verbs: self.verbs,
            words: None,
            marks: self.marks.clone(),
            nothing_matched: self.nothing_matched,
        };
        FilesView { body: Body::Rows(rows), ..self.lines.view() }
    }
}

/// The rows a pass listed for the dumps: each one's box and its entry.
fn listed_rows(shot: &Shot) -> Vec<(egui::Rect, usize)> {
    let row = |(rect, act): &(egui::Rect, Act)| match act {
        Act::PaneRow(List::Files, index, RowVerb::Open) => Some((*rect, *index)),
        _ => None,
    };
    shot.out.spots.iter().filter_map(row).collect()
}

/// The rows' verbs a pass listed for the dumps, each where it stands.
fn listed_verbs(shot: &Shot) -> Vec<(egui::Rect, Act)> {
    let verb = |act: &Act| matches!(act, Act::PaneRow(List::Files, _, RowVerb::Now | RowVerb::Next | RowVerb::Queue) | Act::More(..));
    shot.out.spots.iter().filter(|(_, act)| verb(act)).cloned().collect()
}

/// Rows stand 20 points tall from 48 under the room's first row, from the
/// room's left to 10 points short of its right, as many whole rows of the
/// list as fit over the bar: Main's eleven, sixteen of a long list at
/// 800×480, thirty-two at 1280×800. They end there whether the thumb stands
/// or not, so nothing hung from a row's end moves as the list comes to fit;
/// the thumb stands in that room, 6 wide at the right beside the rows on
/// view, only while the list overflows. Guards verbs that move as the list
/// comes to fit, and a row past the bar.
#[test]
fn rows_stand_20_pt_from_the_head_and_end_bar_room_short_always() {
    let _en = in_locale("en");
    let pal = Pal::now();
    for (w, h, right, fit) in [(100, 30, 512.0, 16), (160, 50, 992.0, 32)] {
        let mut rig = Rig::sized(w, h, true);
        for n in [11, 40] {
            let what = format!("{n} entries at {w}×{h}");
            let listed = Listed { fit, ..Listed::of(tracks(n)) };
            let shot = rig.rest(&listed.view(), AWAY);
            let boxes: Vec<(egui::Rect, usize)> = (0..n.min(fit)).map(|k| (egui::Rect::from_x_y_ranges(LEFT..=right - 10.0, row(k)), k)).collect();
            assert_eq!(listed_rows(&shot), boxes, "{what}: whole rows of 20 points, 10 short of the right");
            let thumb = thumbs(&shot, &pal);
            if n > fit {
                let beside = |rect: egui::Rect| near(rect.min.x, right - 6.0) && near(rect.max.x, right) && rect.min.y >= 80.0 && rect.max.y <= row(fit - 1).max + 0.01;
                assert!(matches!(thumb[..], [(rect, _)] if beside(rect)), "{what}: the thumb beside the rows: {thumb:?}");
            } else {
                assert!(thumb.is_empty(), "{what}: no thumb: {thumb:?}");
            }
        }
    }
}

/// Each row wears its kind. `..` is dim, with no lead. A folder's name is in
/// the text colour, its outline dim in the lead slot, with no length. A
/// track's name is in the text colour 24 points in, and its length dim in
/// the monospace, ending 8 points before the row's end on the name's
/// baseline. The playing track's triangle and name are in the ok green, the
/// name in the semibold. At rest a name is cut 8 points before the wider of
/// its length and "99:59", at the whole points under that room, where egui
/// cuts, so names stand cut alike down the list, and a track of over 100
/// minutes cuts its own a little sooner. Guards a length off the name's
/// baseline, a name run under its length, a name half a point into its
/// room where the figures leave it a fraction (by the width it is cut at,
/// so in any face, though the extra point adds no letter in some), and the
/// cells' glyph for the playing mark.
#[test]
fn a_row_wears_its_lead_name_and_length_by_its_kind() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let shot = rig.rest(&Listed::main().view(), AWAY);
    let name_at = LEFT + 24.0;

    let parent = shot.text("..");
    assert!(near(parent.rect.min.x, name_at) && parent.ink == pal.dim && parent.font == body(13.0), "`..` dim: {parent:?}");
    assert!(shot.inked_in(lead(0)).is_empty(), "no lead on `..`");

    let demos = shot.text("Demos");
    assert!(near(demos.rect.min.x, name_at) && demos.ink == pal.text && demos.font == body(13.0), "a folder: {demos:?}");
    let outline = egui::Rect::from_min_max(pos2(LEFT + 5.5, row(1).min + 7.0), pos2(LEFT + 14.5, row(1).min + 14.0));
    let drawn = shot.inked_in(lead(1));
    assert!(matches!(drawn[..], [(rect, Some(w), ink)] if same(rect, outline) && w == 1.3 && ink == pal.dim), "its outline, dim: {drawn:?}");
    assert_eq!(shot.line(row(1)).len(), 1, "and no length");

    let (name, length) = (shot.text("01 Cassini I.flac"), shot.text("4:12"));
    assert!(near(name.rect.min.x, name_at) && name.ink == pal.text && name.font == body(13.0), "a track: {name:?}");
    assert!(near(length.rect.max.x, ROWS_END - 8.0) && length.ink == pal.dim && length.font == mono(12.0), "its length: {length:?}");
    let baseline = rig.baseline(row(3));
    assert!(near(name.baseline, baseline) && near(length.baseline, baseline), "on one baseline, {baseline}: {name:?} {length:?}");
    assert!(shot.inked_in(lead(3)).is_empty(), "no lead on a track that is not playing");

    let playing = shot.text("04 Cassini IV.flac");
    assert!(playing.ink == pal.ok && playing.font == strong(13.0), "the playing track: {playing:?}");
    let triangle = egui::Rect::from_center_size(pos2(LEFT + 10.0, row(6).center()), egui::vec2(6.0, 8.0));
    let mark = shot.inked_in(lead(6));
    assert!(matches!(mark[..], [(rect, None, ink)] if same(rect, triangle) && ink == pal.ok), "its triangle in the middle of the lead: {mark:?}");
    assert_eq!(shot.text("5:02").ink, pal.dim, "its length dim");

    let long = "a recording of the whole night side of Cassini, from dusk to dawn";
    let names = [format!("Side A, {long}"), format!("Side B, {long}")];
    let listed = Listed::of(vec![track(&names[0], 252.0), track(&names[1], 7425.0)]);
    let shot = rig.rest(&listed.view(), AWAY);
    let figures = |s: &str| rig.width(s, mono(12.0));
    let mut ends = Vec::new();
    for (name, length) in names.iter().zip(["4:12", "123:45"]) {
        let room = ROWS_END - 8.0 - figures(length).max(figures("99:59")) - 8.0 - name_at;
        let drawn = shot.text(name);
        // egui cuts at whole points, the nearest to the width it is asked:
        // the name is asked the whole points under its room, whatever the
        // face makes of the extra point.
        let cut = rig.measure(|ui| studio::cut_width(ui, name, body(13.0), room.floor()));
        assert!(drawn.cut && near(drawn.rect.width(), cut), "beside {length}: cut to the whole points of {room}: {drawn:?}");
        assert!(near(drawn.wrap, room.floor()), "beside {length}: cut at {}, the whole points under {room}", drawn.wrap);
        let figures_at = shot.text(length);
        assert!(drawn.rect.max.x <= figures_at.rect.min.x - 8.0 + 0.01, "beside {length}: 8 before it: {drawn:?} {figures_at:?}");
        ends.push(name_at + room);
    }
    assert!(ends[1] < ends[0], "a track of over 100 minutes cuts its name sooner: {ends:?}");
}

/// The pointer on a track raises its row, the desk's raised fill with its
/// 3-point corners, its name in the semibold, cut 8 points before the
/// verbs that take its length's place: play now, add next, add to the end
/// and the sheet, 20 points each, 4 apart, the last 2 in (408, 432, 456 and
/// 480 at 800×480), each the boards' icon, dim, and in the text colour
/// under the pointer, with the hand, and listed for the dumps after their
/// row, so a dump names the verb on its cells. Each one's tooltip comes
/// after the dwell, its words alone and with its key while key hints are
/// on, 4 points under it and centred on it. Guards verbs off the boards'
/// places, and a tooltip hung elsewhere.
#[test]
fn the_pointer_raises_a_track_and_offers_its_four_verbs() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let listed = Listed::main();
    let shot = rig.rest(&listed.view(), on_row(8));
    assert_eq!(shot.rounded(pal.raised), [(row_box(8), egui::CornerRadius::same(3))], "the raised fill over the row");
    let name = shot.text("06 Cassini VI.flac");
    assert!(name.font == strong(13.0) && name.ink == pal.text && name.rect.max.x <= 400.0 + 0.01, "the semibold, 8 before the verbs: {name:?}");
    assert!(!shot.has("3:21") && shot.hand(), "the length gone, the hand");
    let places: Vec<(egui::Rect, Act)> = (0..4).map(|j| (verb_at(8, j), verb_act(j, 8))).collect();
    assert_eq!(listed_verbs(&shot), places, "the four verbs where the boards put them");
    let first = shot.out.spots.iter().position(|spot| *spot == places[0]).expect("play now listed");
    assert_eq!(shot.out.spots[first - 1], (row_box(8), Act::PaneRow(List::Files, 8, RowVerb::Open)), "listed after their row, for the dumps");
    let icon = |shot: &Shot, j: usize| shot.inked_in(verb_at(8, j));
    for j in 0..4 {
        assert!(!icon(&shot, j).is_empty() && icon(&shot, j).iter().all(|(.., ink)| *ink == pal.dim), "verb {j} dim: {:?}", icon(&shot, j));
    }
    let triangle = icon(&shot, 0);
    assert!(matches!(triangle[..], [(r, None, _)] if near(r.width(), 6.0) && near(r.height(), 7.0)), "play now's triangle: {triangle:?}");
    assert!(icon(&shot, 1).len() == 2 && icon(&shot, 1).iter().all(|(_, w, _)| *w == Some(1.5)), "add next's chevrons");
    assert!(icon(&shot, 2).len() == 2 && icon(&shot, 2).iter().all(|(_, w, _)| *w == Some(1.6)), "add to the end's plus");
    assert!(icon(&shot, 3).len() == 3 && icon(&shot, 3).iter().all(|(_, w, _)| w.is_none()), "the sheet's three dots");

    let tips = [t!("gui.files.now_tip"), t!("gui.files.next_tip"), t!("gui.files.queue_tip"), t!("gui.act.more_tip")];
    for (j, tip) in tips.iter().enumerate() {
        let at = verb_at(8, j).center();
        let hot = rig.rest(&listed.view(), at);
        for k in 0..4 {
            let ink = if k == j { pal.text } else { pal.dim };
            assert!(icon(&hot, k).iter().all(|(.., i)| *i == ink), "the pointer on verb {j}: verb {k} in its ink");
        }
        assert!(hot.hand() && hot.fills(pal.raised).contains(&row_box(8)), "verb {j}: the hand, the row still raised");
        for hints in [false, true] {
            rig.key_hints = hints;
            let _ = rig.rest(&listed.view(), at);
            rig.dwell();
            let shot = rig.pass(&listed.view(), Vec::new());
            assert_eq!(shot.tip().as_deref(), Some(studio::tip_words(tip, hints)), "verb {j}, key hints {hints}");
            let hung = shot.out.tip.expect("a tooltip");
            assert!((hung.center().x - at.x).abs() <= 0.5 && (hung.min.y - row(8).max - 4.0).abs() <= 0.5, "verb {j}: 4 under it, centred: {hung:?}");
            let _ = rig.rest(&listed.view(), AWAY);
        }
        rig.key_hints = false;
    }
}

/// No verbs stand where a press would not do them. The keyboard's cursor's
/// row keeps its ring and its length, its name in the semibold. A folder and
/// `..` under the pointer are raised, their names in the text colour and
/// the semibold, `..` no longer dim. Under an armed pick a track's row is
/// raised and keeps its length, and a press on it picks it. Guards a verb
/// queueing what a press would capture, and a dim semibold `..`.
#[test]
fn no_verbs_on_the_cursor_row_on_a_folder_or_under_an_armed_pick() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let ring = Stroke::new(1.0, pal.accent);
    let listed = Listed { cursor: Some(5), ..Listed::main() };
    let shot = rig.rest(&listed.view(), on_row(5));
    assert!(listed_verbs(&shot).is_empty() && shot.outlined(ring) == [row_box(5)], "the cursor's row: its ring, no verbs");
    assert!(shot.text("03 Cassini III.flac").font == strong(13.0) && shot.has("6:05"), "its name in the semibold, its length kept");

    let listed = Listed::main();
    for (k, words) in [(1, "Demos"), (0, "..")] {
        let shot = rig.rest(&listed.view(), on_row(k));
        assert_eq!(shot.fills(pal.raised), [row_box(k)], "{words}: raised");
        assert!(listed_verbs(&shot).is_empty() && shot.hand(), "{words}: the hand, no verbs");
        let name = shot.text(words);
        assert_eq!((name.font, name.ink), (strong(13.0), pal.text), "{words}: the text colour and the semibold");
    }

    let picking = Listed { verbs: false, ..Listed::main() };
    let shot = rig.rest(&picking.view(), on_row(8));
    assert_eq!(shot.fills(pal.raised), [row_box(8)], "under a pick: raised");
    assert!(listed_verbs(&shot).is_empty() && shot.has("3:21"), "its length kept, no verbs");
    assert_eq!(shot.text("06 Cassini VI.flac").font, strong(13.0));
    let at = verb_at(8, 2).center();
    assert_eq!(rig.press(&picking.view(), at).presses, [(at, Act::PaneRow(List::Files, 8, RowVerb::Open))], "a press where a verb would be picks the row");
}

/// The keyboard's cursor rings its row only while the keyboard holds it: the
/// room's view of a Gui has none while the cursor is stowed, and the list's
/// own while it is held. On its row the raised fill and the accent's ring,
/// both with the desk's 3-point corners, the name in the semibold: `..` in
/// the text colour, the playing track in the ok green with its triangle.
/// The pointer on another row moves it nowhere. Guards the pointer lighting
/// the cursor, and a cursor drawn while the keyboard has let it go.
#[test]
fn the_cursor_rings_its_row_only_while_the_keyboard_holds_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let cursor = |gui: &Gui| match room(gui).body {
        Body::Rows(rows) => rows.cursor,
        _ => panic!("Files' rows"),
    };
    let mut gui = frame_gui(0);
    gui.app.files.state.select(Some(1));
    for held in [false, true] {
        gui.files_view.held = held;
        drawn(&mut gui);
        assert_eq!(cursor(&gui), held.then_some(1), "held {held}");
    }

    let mut rig = Rig::new();
    let ring = Stroke::new(1.0, pal.accent);
    let shot = rig.rest(&Listed::main().view(), AWAY);
    assert!(shot.outlined(ring).is_empty() && shot.fills(pal.raised).is_empty(), "no cursor, no ring");
    for (k, words, ink) in [(4, "02 Cassini II.flac", pal.text), (0, "..", pal.text), (6, "04 Cassini IV.flac", pal.ok)] {
        let listed = Listed { cursor: Some(k), ..Listed::main() };
        let shot = rig.rest(&listed.view(), AWAY);
        assert_eq!(shot.rounded(pal.raised), [(row_box(k), egui::CornerRadius::same(3))], "{words}: raised");
        let ringed = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
            Shape::Rect(r) if r.stroke == ring => Some((r.rect, r.corner_radius)),
            _ => None,
        };
        let rings: Vec<_> = shot.full.shapes.iter().filter_map(ringed).collect();
        assert_eq!(rings, [(row_box(k), egui::CornerRadius::same(3))], "{words}: ringed");
        let name = shot.text(words);
        assert_eq!((name.font, name.ink), (strong(13.0), ink), "{words}: its name");
        let elsewhere = rig.rest(&listed.view(), on_row(9));
        assert_eq!(elsewhere.outlined(ring), [row_box(k)], "{words}: the pointer elsewhere moves nothing");
    }
    let listed = Listed { cursor: Some(6), ..Listed::main() };
    let mark = rig.rest(&listed.view(), AWAY).inked_in(lead(6));
    assert!(matches!(mark[..], [(_, None, ink)] if ink == pal.ok), "the playing triangle kept inside the ring: {mark:?}");
}

/// A right press anywhere on a track's row opens its sheet, out to the row's
/// edges, its verbs too: reported once, on the press, and no primary press.
/// On `..`, a folder, line one, line two, under the rows, or between a row's
/// end and the thumb's column it is none. Guards a sheet for a folder.
#[test]
fn a_right_press_on_a_track_row_opens_its_sheet_and_elsewhere_nothing() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let listed = Listed::main();
    let inside = row_box(8).shrink(0.5);
    let verbs = (0..4).map(|j| verb_at(8, j).center());
    for at in [inside.min, inside.right_top(), inside.left_bottom(), inside.max, on_row(8)].into_iter().chain(verbs) {
        let _ = rig.rest(&listed.view(), at);
        let shot = rig.pass(&listed.view(), vec![right(at, true)]);
        assert_eq!(shot.contexts, [(at, Act::More(Tab::Files, 8))], "at {at:?}");
        assert!(shot.presses.is_empty(), "at {at:?}: no primary press");
        assert!(rig.pass(&listed.view(), vec![right(at, false)]).contexts.is_empty(), "at {at:?}: nor its release");
    }
    let elsewhere = [
        (on_row(0), "`..`"),
        (on_row(1), "a folder"),
        (pos2(LEFT + 60.0, 38.0), "line one"),
        (pos2(LEFT + 60.0, 64.0), "line two"),
        (pos2(300.0, 350.0), "under the rows"),
        (pos2(506.0, row(8).center()), "past the row's end"),
    ];
    for (at, what) in elsewhere {
        let _ = rig.rest(&listed.view(), at);
        assert!(rig.pass(&listed.view(), vec![right(at, true)]).contexts.is_empty(), "{what}");
        let _ = rig.pass(&listed.view(), vec![right(at, false)]);
    }
}

/// A press acts on the entry that was on screen as it came down. The view
/// stepped between the pass that drew a row and the one that hears the
/// press on it: the press, a verb's and a right press are of the entry the
/// last pass drew there, while what is drawn and listed is the new view's.
/// The listing changed instead, a drill under the pointer, a filter's
/// keystroke, a relist that put another entry there: the press is lost, and
/// no act goes with it, `..` of a folder just opened among them. The same
/// listing listed again keeps it. A drill whose listing stood between, so
/// that the rows under the press were never on screen, loses it too, a
/// right press as well as a press. Guards a press on a folder that plays a
/// track, one on `..` that climbs out of the folder it opened, and a sheet
/// opened on a track nobody saw.
#[test]
fn a_press_acts_on_the_row_that_was_on_screen_and_is_lost_when_the_listing_changed() {
    let _en = in_locale("en");
    let queue = verb_at(2, 2).center();
    for (at, button, act) in [
        (on_row(2), PointerButton::Primary, Act::PaneRow(List::Files, 2, RowVerb::Open)),
        (queue, PointerButton::Primary, Act::PaneRow(List::Files, 2, RowVerb::Queue)),
        (on_row(2), PointerButton::Secondary, Act::More(Tab::Files, 2)),
    ] {
        let mut rig = Rig::new();
        let mut listed = Listed::of(tracks(40));
        assert!(rig.rest(&listed.view(), at).has("Track 02"), "{act:?}: the view before");
        listed.first = 3;
        let shot = rig.pass(&listed.view(), vec![pressed_with(at, button, true)]);
        assert!(shot.has("Track 05") && !shot.has("Track 02"), "{act:?}: the view stepped three");
        let took = if button == PointerButton::Primary { [shot.presses, shot.contexts] } else { [shot.contexts, shot.presses] };
        assert_eq!(took, [vec![(at, act.clone())], Vec::new()], "{act:?}: the entry that was there");
        let released = rig.pass(&listed.view(), vec![pressed_with(at, button, false)]);
        assert!(listed_rows(&released).contains(&(row_box(2), 5)), "{act:?}: the dumps list what is there now");
    }

    type Change = fn(&mut Listed);
    let drill: Change = |listed| {
        listed.lines.path = "music/Vela/Cassini/Demos".into();
        listed.entries = std::iter::once(Entry::Parent).chain((1..6).map(|i| track(&format!("Demos/Take {i}"), 60.0))).collect();
    };
    let changes: [(usize, &str, Change); 5] = [
        (3, "a drill", drill),
        (0, "a drill, on `..`", drill),
        (3, "a filter's keystroke", |listed| listed.entries.retain(|entry| matches!(entry, Entry::Parent) || entry.label().contains('V'))),
        (3, "a relist that put another there", |listed| {
            listed.entries.remove(2);
        }),
        (3, "the same listing again", |listed| listed.entries = Listed::main().entries),
    ];
    for (k, what, change) in changes {
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            let mut rig = Rig::new();
            let mut listed = Listed::main();
            let at = on_row(k);
            let _ = rig.rest(&listed.view(), at);
            change(&mut listed);
            let shot = rig.pass(&listed.view(), vec![pressed_with(at, button, true)]);
            let kept = match (what, button) {
                ("the same listing again", PointerButton::Primary) => (vec![(at, Act::PaneRow(List::Files, k, RowVerb::Open))], Vec::new()),
                ("the same listing again", _) => (Vec::new(), vec![(at, Act::More(Tab::Files, k))]),
                _ => (Vec::new(), Vec::new()),
            };
            assert_eq!((shot.presses, shot.contexts), kept, "{what}, {button:?}");
        }
    }

    // A drill whose listing stood between: the rows under the press were
    // never on screen.
    for button in [PointerButton::Primary, PointerButton::Secondary] {
        let mut rig = Rig::new();
        let mut listed = Listed::main();
        let at = on_row(3);
        let _ = rig.rest(&listed.view(), at);
        drill(&mut listed);
        let _ = rig.pass(&FilesView { body: Body::Listing, ..listed.lines.view() }, Vec::new());
        let shot = rig.pass(&listed.view(), vec![pressed_with(at, button, true)]);
        assert_eq!((shot.presses, shot.contexts), (Vec::new(), Vec::new()), "a drill through its listing, {button:?}");
        let _ = rig.pass(&listed.view(), vec![pressed_with(at, button, false)]);
    }
}

/// A row stays lit in the pass that presses one of its verbs, its verbs
/// drawn, so the press is the verb's: play now, add next, add to the end or
/// the sheet of the entry on the row. egui hovers the verb alone, and a row
/// lit by that alone would drop its verbs in the very pass that presses one.
/// Guards a verb's press that was nobody's.
#[test]
fn a_row_stays_lit_while_its_verb_takes_the_press() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let listed = Listed::main();
    for j in 0..4 {
        let at = verb_at(8, j).center();
        let _ = rig.rest(&listed.view(), at);
        let shot = rig.pass(&listed.view(), vec![button(at, true)]);
        assert_eq!(shot.presses, [(at, verb_act(j, 8))], "verb {j}: its press");
        assert_eq!(shot.fills(pal.raised), [row_box(8)], "verb {j}: the row raised as it is pressed");
        assert_eq!(listed_verbs(&shot).len(), 4, "verb {j}: its verbs drawn");
        let _ = rig.pass(&listed.view(), vec![button(at, false)]);
    }
}

/// Rows are kept by their slots on view, never by their entries. After a
/// notch of the wheel with the pointer still, the pass that shows the new
/// view lights the row now under the pointer, its verbs among them, and a
/// press in the pass of a notch is of the entry that was there. egui finds
/// what is under the pointer from the last pass's ids: kept by its entry,
/// the hover would go with the entry that moved away. Guards the hover on
/// the entry that scrolled off.
#[test]
fn slot_ids_light_the_row_now_under_a_still_pointer_after_a_wheel_notch() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut listed = Listed::of(tracks(40));
    let queue = verb_at(2, 2);
    for (at, on_verb) in [(on_row(2), false), (queue.center(), true)] {
        listed.first = 0;
        assert_eq!(rig.rest(&listed.view(), at).text("Track 02").font, strong(13.0), "on its verb {on_verb}");
        for notch in 1..=3 {
            listed.first = notch;
            let shot = rig.pass(&listed.view(), Vec::new());
            assert_eq!(shot.fills(pal.raised), [row_box(2)], "on its verb {on_verb}, notch {notch}: the slot under the pointer");
            let lit: Vec<String> = shot.texts().into_iter().filter(|d| d.font == strong(13.0)).map(|d| d.words).collect();
            assert_eq!(lit, [format!("Track {:02}", 2 + notch)], "on its verb {on_verb}, notch {notch}: the entry there now");
            let ink = if on_verb { pal.text } else { pal.dim };
            let mark = shot.inked_in(queue);
            assert!(!mark.is_empty() && mark.iter().all(|(.., i)| *i == ink) && shot.hand(), "on its verb {on_verb}, notch {notch}: {mark:?}");
        }
        listed.first = 4;
        let shot = rig.pass(&listed.view(), vec![button(at, true)]);
        let act = if on_verb { verb_act(2, 5) } else { Act::PaneRow(List::Files, 5, RowVerb::Open) };
        assert_eq!(shot.presses, [(at, act)], "on its verb {on_verb}: a press in the pass of a notch, of the entry that was there");
        let _ = rig.pass(&listed.view(), vec![button(at, false)]);
    }
}

/// What comes up under a still pointer asks for the pass that lights it:
/// egui lights only what its last pass laid out. A row's verbs under a
/// pointer that came onto them in one move, the thumb as the list comes to
/// overflow under it, the clear as the filter opens, the chip as it is kept,
/// the door's word as its line comes, Try again as a connect fails. The
/// pass after lights it and begins its dwell. Where nothing came up under
/// the pointer, nothing is owed.
/// Guards a control left dim until the next move.
#[test]
fn what_comes_up_under_a_still_pointer_lights_at_once() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let listed = Listed::main();
    let queue = verb_at(8, 2);
    let _ = rig.rest(&listed.view(), AWAY);
    assert!(rig.pass(&listed.view(), vec![moved(queue.center())]).fresh, "a row's verbs");
    let shot = rig.pass(&listed.view(), Vec::new());
    assert!(!shot.fresh && shot.inked_in(queue).iter().all(|(.., ink)| *ink == pal.text), "lit on the next pass");
    assert_eq!(shot.out.wake, Some(crate::kit::TIP_DELAY), "its dwell begun");
    let shot = rig.rest(&listed.view(), on_row(3));
    assert!(!shot.fresh && shot.out.wake.is_none(), "on a name, nothing owed");

    let mut listed = Listed::of(tracks(11));
    let at = pos2(509.0, row(5).center());
    assert!(thumbs(&rig.rest(&listed.view(), at), &pal).is_empty(), "no thumb");
    listed.entries = tracks(40);
    assert!(rig.pass(&listed.view(), Vec::new()).fresh, "the thumb as the list comes to overflow");
    let shot = rig.pass(&listed.view(), Vec::new());
    assert!(!shot.fresh && thumbs(&shot, &pal).iter().all(|(_, ink)| *ink == pal.dim), "lit on the next pass");

    let words = |lines: Lines| -> Lines { Lines { filter: "cassini".into(), ..lines } };
    let main = Lines::main();
    let after = AFTER_BACK + rig.crumb_width(&main.path) + 24.0;
    let steps = [
        ("the clear", pos2(END - 12.0, 64.0), main.clone(), Lines { live: true, ..main.clone() }),
        ("the chip", pos2(LEFT + 40.0, 64.0), words(Lines { live: true, ..main.clone() }), words(main.clone())),
        ("the door's word", pos2(after + 4.0, ONE.center()), Lines { door: None, ..main.clone() }, main.clone()),
    ];
    for (what, at, before, then) in steps {
        let _ = rig.rest(&before.view(), at);
        assert!(rig.pass(&then.view(), Vec::new()).fresh, "{what}");
        assert!(rig.pass(&then.view(), Vec::new()).hand(), "{what}: lit on the next pass");
    }

    let reaching = disconnected(servers::Disconnected::Reaching);
    let offline = disconnected(servers::Disconnected::Offline { line: "! offline".into(), hint: "Try again.".into() });
    let _ = rig.rest(&reaching, pos2(LEFT + 30.0, 130.0));
    assert!(rig.pass(&offline, Vec::new()).fresh, "Try again, as the connect fails");
    assert!(rig.pass(&offline, Vec::new()).hand(), "Try again: lit on the next pass");
}

/// The thumb stands beside the rows while the list overflows: the quiet dim
/// at rest, the dim under the pointer, the accent held, with the hand. A
/// press on its track beside it brings the view there as the press's act;
/// a press on it takes hold of it and asks nothing; held, it moves the view
/// by whole rows as the hand moves, told only where the row at the top would
/// change, and no row lights under the hand; held still, it asks nothing.
/// Guards the player drawing again every 10 ms, and a thumb in one look.
#[test]
fn the_thumb_jumps_takes_and_drags_files_by_whole_rows_and_held_still_asks_nothing() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let mut listed = Listed::of(tracks(40));
    let rest = pal.dim.gamma_multiply(studio::THUMB_REST);
    let thumb = |shot: &Shot| match thumbs(shot, &pal)[..] {
        [one] => one,
        ref many => panic!("one thumb: {many:?}"),
    };
    let (at_rest, ink) = thumb(&rig.rest(&listed.view(), AWAY));
    assert!(ink == rest && near(at_rest.min.y, 80.0) && near(at_rest.min.x, 506.0), "at rest, at the top: {at_rest:?}");
    let track = |y: f32| pos2(509.0, y);
    let hot = rig.rest(&listed.view(), track(390.0));
    assert_eq!(thumb(&hot).1, pal.dim, "the dim under the pointer");

    let shot = rig.pass(&listed.view(), vec![button(track(390.0), true)]);
    let first = match shot.presses[..] {
        [(at, Act::ScrollTo(List::Files, first))] if at == track(390.0) => first,
        ref other => panic!("a press on the track: {other:?}"),
    };
    assert!(first > 0 && shot.plain.is_empty(), "the view brought there: {first}");
    listed.first = first;
    let held = rig.pass(&listed.view(), Vec::new());
    assert!(thumb(&held).1 == pal.accent && held.hand() && held.plain.is_empty(), "held still: in the accent, with the hand, asking nothing");
    let _ = rig.pass(&listed.view(), vec![button(track(390.0), false)]);

    listed.first = 0;
    let grip = thumb(&rig.rest(&listed.view(), AWAY)).0.center();
    let _ = rig.rest(&listed.view(), grip);
    let shot = rig.pass(&listed.view(), vec![button(grip, true)]);
    assert!(shot.presses.is_empty() && shot.plain.is_empty(), "a press on the thumb takes hold of it");
    let mut told = Vec::new();
    for y in [grip.y + 40.0, grip.y + 41.0, grip.y + 120.0, 900.0, 900.0] {
        let shot = rig.pass(&listed.view(), vec![moved(pos2(300.0, y))]);
        match shot.plain[..] {
            [] => {}
            [Act::ScrollTo(List::Files, first)] => {
                assert_ne!(first, listed.first, "only to another row");
                listed.first = first;
                told.push(first);
            }
            ref other => panic!("{other:?}"),
        }
        assert!(shot.fills(pal.raised).is_empty() && listed_verbs(&shot).is_empty(), "at {y}: no row lights under it");
        assert!(rig.pass(&listed.view(), Vec::new()).plain.is_empty(), "at {y}: held still, nothing");
    }
    assert!(told.len() >= 2 && told.windows(2).all(|w| w[0] < w[1]) && told.last() == Some(&24), "down by whole rows to the last view: {told:?}");
    let _ = rig.pass(&listed.view(), vec![button(pos2(300.0, 900.0), false)]);
}

/// Names in kana, hanzi or hangul, in every script the system has a face
/// for, stand on the UI face's baseline on their row, as the Latin letters
/// after them show, at rest, playing and under the pointer, and their ink
/// stays inside the row. On its fallback face's own baseline such a name
/// stood a point or more under the length beside it. A script with no face
/// here is skipped.
#[test]
fn kana_hanzi_and_hangul_names_stand_on_the_rows_baseline() {
    let _en = in_locale("en");
    let mut rig = Rig::new();
    let baseline = rig.baseline(row(1));
    for script in ["日本語の歌", "中文歌曲", "한국어노래"] {
        if !rig.ruler.fonts_mut(|fonts| fonts.has_glyphs(&body(13.0), script)) {
            continue;
        }
        let name = format!("{script} Vela");
        let mut listed = Listed::of(vec![track("Vela", 252.0), track(&name, 252.0)]);
        for (playing, at, what) in [(false, AWAY, "at rest"), (true, AWAY, "playing"), (false, on_row(1), "under the pointer")] {
            listed.playing = playing.then(|| format!("music/Vela/Cassini/{name}"));
            let drawn = rig.rest(&listed.view(), at).text(&name);
            assert!(near(drawn.baseline, baseline), "{name:?} {what}: on {baseline}: {}", drawn.baseline);
            assert!(row(1).contains(drawn.inked.min.y) && row(1).contains(drawn.inked.max.y), "{name:?} {what}: its ink {:?} in its row", drawn.inked);
        }
    }
}

/// A filter that leaves only the way out says so in the room too (Q-S2-3):
/// below a library's root a filter that matches nothing leaves `..` alone on
/// the first row, typing or kept, and the room's view says nothing matched;
/// the empty words stand dim at the room's left on the row under it, 100 to
/// 120 at 800×480, on that row's baseline, and line one counts none of
/// them. A filter that matches says nothing of the kind. At a root, with no
/// `..`, nothing is left, and the view is the empty list's. Guards a lone
/// `..` read as a list.
#[test]
fn a_filter_that_leaves_only_the_way_out_says_nothing_matched_in_the_room() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let empty = t!("gui.files.empty").to_string();
    let mut rig = Rig::new();
    let mut gui = frame_gui(0);
    gui.app.path = "music/Vela".into();
    let below = vec![Entry::Parent, folder("Ambient"), track("Night Drive", 252.0)];
    let listed = |gui: &mut Gui, entries: &[Entry], filter: &str, typing: bool| {
        gui.app.files.set(entries.to_vec());
        gui.app.files.apply_filter(filter.into());
        gui.app.filtering = typing;
        drawn(gui);
    };
    for typing in [true, false] {
        listed(&mut gui, &below, "zzz", typing);
        let view = room(&gui);
        assert!(matches!(&view.body, Body::Rows(rows) if rows.nothing_matched && rows.entries.len() == 1), "typing {typing}: `..` alone");
        let count = view.head.as_ref().and_then(|head| head.count.clone()).unwrap_or_default();
        assert!(count.starts_with("0 "), "typing {typing}: none counted: {count:?}");
        let shot = rig.pass(&view, Vec::new());
        assert!(row(0).contains(shot.text("..").rect.center().y), "typing {typing}: `..` on the first row");
        let words = shot.text(&empty);
        assert!(near(words.rect.min.x, LEFT) && words.ink == pal.dim && words.font == body(13.0), "typing {typing}: {words:?}");
        assert!(near(words.baseline, rig.baseline(row(1))), "typing {typing}: on the second row's baseline: {words:?}");
    }

    listed(&mut gui, &below, "night", false);
    let view = room(&gui);
    assert!(matches!(&view.body, Body::Rows(rows) if !rows.nothing_matched), "a filter that matches");
    assert!(!rig.pass(&view, Vec::new()).has(&empty), "says nothing of the kind");

    listed(&mut gui, &below[1..], "zzz", false);
    let view = room(&gui);
    assert!(matches!(view.body, Body::Empty(_)), "at a root nothing is left");
    assert!(rig.pass(&view, Vec::new()).line(row(1)).is_empty(), "and nothing stands under the first row");
}

// ── With no list ───────────────────────────────────────────────────────────

/// The room with no session: "Files" alone on line one, no line two, and
/// what a room says then under them.
fn disconnected(state: servers::Disconnected) -> FilesView<'static> {
    FilesView { head: None, controls: None, body: Body::Disconnected(state) }
}

/// What the room says with no list stands where the Rows board puts it. A
/// folder listing, under the head, which stands as it does over the
/// folder's rows, whatever of it the face leaves room for: the searching
/// shape's ten unlit segments 5 by 10, 2 apart, at the room's left on the
/// first row's line, 80 to 100 at 800×480, and "listing…" in the accent 10
/// after them. An empty folder: the empty words, dim, there, under the head
/// likewise. With no session line one is "Files" alone, dim, and there is
/// no line two. A connect out: "reaching the server…" in the accent on 56
/// to 76. A server that would not answer: its line in the
/// gold, led by "! ", there, and the hint, dim, on 80 to 100, each cut with
/// an ellipsis 8 in from the room's right; then Try again, the kit's tall
/// primary, at the room's left from 108 to 152, as wide as its words want,
/// its frame in the accent, in the hot accent with the hand under the
/// pointer, no tooltip, and a press on it asks for the server again. None
/// saved: the words saying so, dim, cut where the room is short of them,
/// and Add a server, whose press opens the form. Guards a state drawn a row
/// low as the cells' are, and a long hint run into the thumb's column.
#[test]
fn listing_empty_and_disconnected_say_so_where_the_boards_put_them() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let first = rig.baseline(row(0));
    let main = Lines::main();
    // The head as it stands over a folder's rows in the face in use: line
    // one's words and line two's, and the controls on both, which no body
    // under them moves.
    let head = |shot: &Shot| {
        let words: Vec<(String, egui::Rect)> = shot.line(ONE).into_iter().chain(shot.line(TWO)).map(|t| (t.words, t.rect)).collect();
        let controls: Vec<(egui::Rect, Act)> = shot.out.spots.iter().filter(|(rect, _)| rect.max.y <= TWO.max).cloned().collect();
        (words, controls)
    };
    let over_rows = head(&Rig::new().pass(&Listed::main().view(), Vec::new()));
    assert!(over_rows.1.iter().any(|(_, act)| *act == Act::BarFilter), "the head over rows: {over_rows:?}");

    let shot = rig.pass(&FilesView { body: Body::Listing, ..main.view() }, Vec::new());
    let words = shot.text(&t!("busy.listing"));
    assert!(near(words.rect.min.x, LEFT + 78.0) && words.ink == pal.accent && near(words.baseline, first), "listing: {words:?}");
    let segments = shot.fills(pal.unlit);
    assert!(segments.iter().all(|rect| near(rect.width(), 5.0) && row(0).contains(rect.min.y) && row(0).contains(rect.max.y)), "{segments:?}");
    let mut columns: Vec<f32> = segments.iter().map(|rect| rect.min.x).collect();
    columns.sort_by(f32::total_cmp);
    columns.dedup_by(|a, b| near(*a, *b));
    let apart: Vec<f32> = (0..10).map(|k| LEFT + 7.0 * k as f32).collect();
    assert!(columns.len() == 10 && columns.iter().zip(&apart).all(|(x, at)| near(*x, *at)), "ten segments, 2 apart: {columns:?}");
    assert_eq!(head(&shot), over_rows, "listing: under the head");

    let shot = rig.pass(&main.view(), Vec::new());
    let empty = shot.text(&t!("gui.files.empty"));
    assert!(near(empty.rect.min.x, LEFT) && empty.ink == pal.dim && empty.font == body(13.0) && near(empty.baseline, first), "{empty:?}");
    assert_eq!(head(&shot), over_rows, "empty: under the head");

    let (said, under) = (rig.baseline(Rangef::new(56.0, 76.0)), rig.baseline(Rangef::new(80.0, 100.0)));
    let shot = rig.pass(&disconnected(servers::Disconnected::Reaching), Vec::new());
    let files = shot.text(&t!("gui.nav.files"));
    assert!(near(files.rect.min.x, LEFT) && files.ink == pal.dim && near(files.baseline, rig.baseline(ONE)), "\"Files\" alone, dim: {files:?}");
    assert_eq!(shot.line(ONE).len(), 1, "and nothing else on line one");
    let field = shot.outlined(Stroke::new(1.0, pal.edge_strong));
    assert!(shot.out.spots.is_empty() && field.is_empty(), "no line two: {:?} {field:?}", shot.out.spots);
    let reaching = shot.text(&t!("busy.reaching"));
    assert!(near(reaching.rect.min.x, LEFT) && reaching.ink == pal.accent && near(reaching.baseline, said), "{reaching:?}");

    let server = format!("http://{}.local:3000", "a-server-with-a-long-name".repeat(3));
    let line = format!("! {}", t!("gui.srv.offline", server = server));
    let hint = format!("{} {}", t!("gui.srv.offline_hint"), "It may be asleep, or its address may have changed.".repeat(2));
    let offline = disconnected(servers::Disconnected::Offline { line: line.clone(), hint: hint.clone() });
    let shot = rig.rest(&offline, AWAY);
    let (gold, dim) = (shot.text(&line), shot.text(&hint));
    assert!(near(gold.rect.min.x, LEFT) && gold.ink == pal.gold && near(gold.baseline, said), "the line in the gold: {gold:?}");
    assert!(near(dim.rect.min.x, LEFT) && dim.ink == pal.dim && near(dim.baseline, under), "the hint dim under it: {dim:?}");
    for cut in [&gold, &dim] {
        assert!(cut.cut && cut.rect.max.x <= END + 0.01, "cut 8 in from the right: {cut:?}");
    }
    let tall = |rig: &Rig, label: &str| {
        let w = rig.measure(|ui| studio::tall_button_width(ui, label, true));
        egui::Rect::from_min_size(pos2(LEFT, 108.0), egui::vec2(w, studio::TALL_H))
    };
    let retry = tall(&rig, &t!("gui.srv.retry"));
    assert!(shot.spot(&Act::SrvRetry).is_some_and(|spot| same(spot, retry)), "Try again at {retry:?}: {:?}", shot.out.spots);
    let frame = shot.outlined(Stroke::new(1.0, pal.accent));
    assert!(matches!(frame[..], [rect] if same(rect, retry)), "its frame in the accent: {frame:?}");
    assert!(shot.has(&t!("gui.srv.retry").to_uppercase()), "its words in capitals");
    let hot = rig.rest(&offline, retry.center());
    let lit = hot.outlined(Stroke::new(1.0, pal.accent_hot));
    assert!(matches!(lit[..], [rect] if same(rect, retry)) && hot.hand(), "the hot accent and the hand: {lit:?}");
    rig.dwell();
    let still = rig.pass(&offline, Vec::new());
    assert!(still.out.tip.is_none() && still.out.wake.is_none(), "no tooltip");
    assert_eq!(rig.press(&offline, retry.center()).presses, [(retry.center(), Act::SrvRetry)], "a press asks for the server again");

    let none = t!("gui.no_server").to_string();
    let saved = disconnected(servers::Disconnected::NoServer { line: none.clone() });
    let shot = rig.rest(&saved, AWAY);
    let words = shot.text(&none);
    assert!(near(words.rect.min.x, LEFT) && words.ink == pal.dim && near(words.baseline, said), "{words:?}");
    assert!(words.rect.max.x <= END + 0.01 && words.cut == (rig.width(&none, body(13.0)) > END - LEFT), "cut where the room is short: {words:?}");
    let add = tall(&rig, &t!("gui.srv.add"));
    assert!(shot.spot(&Act::SrvAdd).is_some_and(|spot| same(spot, add)), "Add a server at {add:?}: {:?}", shot.out.spots);
    assert_eq!(rig.press(&saved, add.center()).presses, [(add.center(), Act::SrvAdd)], "a press opens the form");
}

// ── Every face, scale and language ─────────────────────────────────────────

/// Every line of the room on a 20-point row keeps the ink of its letters
/// inside that row at every scale, in the UI face and in Noto Sans where the
/// system has it: line one (back, the crumb, the door's word, the count),
/// line two (the filter at rest, open with a composition and kept, the
/// verbs), the rows at rest, under the pointer, on the cursor and playing,
/// the words under a lone `..`, and what the room says with no list
/// (listing, empty, a connect out, a server that would not answer and its
/// tall button, none saved), with names, a path, a filter and words full of
/// letters that reach down: g, j, p, q, y, brackets, ogoneks and cedillas.
/// A line set by its middle alone stood its feet under its row, where the
/// next row's fill or the part's edge cut them.
#[test]
fn every_line_on_a_20_pt_row_keeps_its_feet_inside_at_every_scale() {
    let _en = in_locale("en");
    let deep = "Gypsy jig (quickly), pocz\u{105}tek, can\u{e7}\u{e3}o";
    let path = "music/Pocz\u{105}tek/Gypsy jig (q)";
    let mut entries = vec![Entry::Parent, folder("Pi\u{119}\u{107} jag\u{f3}d [gjpqy]"), track(deep, 252.0), track("Qualquer can\u{e7}\u{e3}o (gjpqy)", 6012.0)];
    entries.extend(tracks(14));
    let listed = |filter: &str, live: bool| {
        let mut listed = Listed::of(entries.clone());
        listed.lines.path = path.into();
        (listed.lines.filter, listed.lines.live) = (filter.into(), live);
        listed.lines.composition = if live { "j\u{119}".into() } else { String::new() };
        (listed.cursor, listed.playing) = (Some(3), Some(format!("music/Vela/Cassini/{deep}")));
        listed
    };
    let (rest, open, kept) = (listed("", false), listed("gjpqy (\u{105}\u{e7})", true), listed("gjpqy (\u{105}\u{e7})", false));
    let lone = Listed { nothing_matched: true, ..Listed::of(vec![Entry::Parent]) };
    let lines = Lines::at(path, Some(door()));
    let offline = disconnected(servers::Disconnected::Offline {
        line: "! jagody g\u{119}\u{15b}l\u{105} (gjpqy.local:3000)".into(),
        hint: "Is it asleep, or gone? (gjpqy, \u{e7}a)".into(),
    });
    let none = disconnected(servers::Disconnected::NoServer { line: "No server yet: gjpqy (\u{105}\u{e7})".into() });
    let reaching = disconnected(servers::Disconnected::Reaching);
    let hot = disconnected(servers::Disconnected::Offline { line: "! gjpqy".into(), hint: "(gjpqy)".into() });
    // The lines a word may stand on at 100x30: line one, line two and the
    // rows under a session; without one line one, the two lines what the
    // room says stands on, and the tall button.
    let listing: Vec<Rangef> = [ONE, TWO].into_iter().chain((0..16).map(row)).collect();
    let alone = vec![ONE, Rangef::new(56.0, 76.0), Rangef::new(80.0, 100.0), Rangef::new(108.0, 152.0)];
    let cases: [(&str, FilesView, Pos2, &Vec<Rangef>); 11] = [
        ("at rest", rest.view(), AWAY, &listing),
        ("a song under the pointer", rest.view(), on_row(2), &listing),
        ("the filter open", open.view(), AWAY, &listing),
        ("a filter kept", kept.view(), AWAY, &listing),
        ("a lone `..`", lone.view(), AWAY, &listing),
        ("a folder listing", FilesView { body: Body::Listing, ..lines.view() }, AWAY, &listing),
        ("an empty folder", lines.view(), AWAY, &listing),
        ("a connect out", reaching, AWAY, &alone),
        ("a server that would not answer", offline, AWAY, &alone),
        ("none saved", none, AWAY, &alone),
        ("Try again under the pointer", hot, pos2(LEFT + 20.0, 130.0), &alone),
    ];
    let faces = std::iter::once(("the UI face", None)).chain(noto().map(|fonts| ("Noto Sans", Some(fonts))));
    for (face, fonts) in faces {
        for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let mut rig = Rig::new();
            rig.cells.ppp = ppp;
            if let Some(fonts) = &fonts {
                rig.ctx.set_fonts(fonts.clone());
                rig.ruler.set_fonts(fonts.clone());
            }
            for (what, view, at, bands) in &cases {
                let shot = rig.rest(view, *at);
                let texts = feet_inside(&shot, ppp, bands, &format!("{face} at {ppp}, {what}"));
                assert!(texts >= 2, "{face} at {ppp}, {what}: {texts} lines drawn");
            }
        }
    }
}

/// A peer's folder in every language, at the opening size at each scale, at
/// the floor with key hints, wide, and in windows dragged to an odd size, in
/// the system's face, Noto Sans, a wide face and a narrow one: its words stand
/// whole or cut with an ellipsis inside the room, no two over one another, and
/// each keeps the ink of its letters in its line. So for read-only, the word
/// and each way the folder's own copy may stand, and for rows wearing every
/// mark there is, whose names are full of letters that reach down: at rest,
/// under the keyboard's cursor, and with the pointer on a name or on a mark.
/// A mark keeps to its row's lead, with the row's name after it, and its
/// tooltip hangs whole inside the window, the last row's over the bar too.
/// Guards a mark over the name beside it or the row under it on half a pixel,
/// a longer language's state run over the count, and a tooltip off the edge.
#[test]
fn every_language_lays_a_peers_files_out_inside_its_columns_in_every_window_and_face() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let items = crate::gui::discover::plural("gui.files.items", 1234);
    let marks: Vec<JobMark> = KEEPS.into_iter().flatten().chain([JobMark::Cancelled]).collect();
    let deep = "peerlib/Vela/Pocz\u{105}tek (gjpqy)/Live at the Kepler Observatory";
    let long = "Gypsy jig (quickly), a title that runs on far past the room any row of any window has for it, and then on past that, \u{e7}\u{e3}o";
    // `..`, then a folder and a song under each mark, the second song named
    // longer than any room.
    let mut entries = vec![Entry::Parent];
    let mut worn = vec![None];
    for (k, mark) in marks.iter().enumerate() {
        entries.extend([folder(&format!("Pi\u{119}\u{107} jag\u{f3}d [gjpqy] {k}")), track(if k == 1 { long } else { "Qualquer can\u{e7}\u{e3}o (gjpqy)" }, 6012.0)]);
        worn.extend([Some(*mark); 2]);
    }
    let wide = {
        let points = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
        ("wide".to_string(), Cells { points, grid: Rect::new(0, 0, 160, 50), ppp: 1.0 }, part(160, 50, false, false, true))
    };
    let windows: Vec<_> = windows().into_iter().chain([wide]).collect();
    for (face, fonts) in every_face() {
        for (window, cells, part) in &windows {
            let mut rig = Rig::new();
            if let Some(fonts) = &fonts {
                rig.set_in(fonts.clone());
            }
            (rig.cells, rig.part) = (*cells, *part);
            let (at, room) = (geom(*cells, *part, 0), cells.rect(*part));
            let end = at.right - 8.0;
            let line = |k: usize| Rangef::new(at.rows.min.y + 20.0 * k as f32, at.rows.min.y + 20.0 * (k + 1) as f32);
            let bands: Vec<Rangef> = [at.line_one, at.line_two].into_iter().chain((0..at.fit).map(line)).collect();
            let fit = at.fit.min(entries.len());
            let lead = |k: usize| egui::Rect::from_x_y_ranges(at.left..=at.left + 20.0, line(k));
            let name = |k: usize| pos2(at.left + 60.0, line(k).center());
            for (s, spot) in KEEPS.into_iter().enumerate() {
                // Each spot over the rows from another place in the list.
                let first = (s * 2).min(entries.len() - fit);
                let marks = worn[first..first + fit].to_vec();
                let path = if s % 2 == 0 { deep } else { "peerlib/Gypsy" };
                let lines = Lines { count: Some(items.clone()), ..Lines::peers(path, Some(keeps(spot, true, true))) };
                let listed = Listed { lines, first, fit, cursor: Some(first + 3), marks, ..Listed::of(entries.clone()) };
                let view = listed.view();
                for (to, under) in [(AWAY, "at rest"), (name(4), "on a song's name"), (lead(5).center(), "on a mark")] {
                    let what = format!("{locale}, {face}, {window}, {spot:?}, {under}");
                    let shot = rig.rest(&view, to);
                    whole_or_cut(&shot, room, &what);
                    assert!(feet_inside(&shot, cells.ppp, &bands, &what) > fit, "{what}: a line for each row, and the room's");
                    let bounds = [(at.line_one, end), (at.line_two, end)].into_iter().chain((0..fit).map(|k| (line(k), at.right - 10.0 - 8.0)));
                    for (band, ends) in bounds {
                        let on = shot.line(band);
                        for pair in on.windows(2) {
                            assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                        }
                        assert!(on.last().is_none_or(|last| last.rect.max.x <= ends + 0.5), "{what}: ends by {ends}: {on:?}");
                    }
                    for k in 0..fit {
                        let mark = lead(k);
                        let over: Vec<_> = shot.inked().into_iter().filter(|(rect, ..)| rect.intersects(mark.shrink(0.1)) && !mark.expand(0.01).contains_rect(*rect)).collect();
                        assert!(over.is_empty(), "{what}: row {k}'s mark out of its lead {mark:?}: {over:?}");
                        assert!(!shot.inked_in(mark).is_empty() || first + k == 0, "{what}: row {k} wears its mark");
                        let words = shot.line(line(k));
                        assert!(words[0].rect.min.x >= mark.max.x - 0.01, "{what}: row {k}'s name after its lead: {words:?}");
                    }
                }
                tips_whole(&mut rig, &view, lead(fit - 1).center(), &format!("{locale}, {face}, {window}: the last row's mark"));
            }
        }
    }
}

/// In every language the room's words stand whole, or cut with an ellipsis,
/// inside the room and the boxes it keeps for them, at the window's opening
/// size and wide: line one's crumb, Add from YouTube's words (its door, a
/// job under way, landed or failed) and the count, in order, never over one
/// another and ending 8 in from the room's right; line two's filter at rest,
/// open and kept, and the verbs, given way from the tail but play, clear of
/// the filter and ending 8 in; the rows' names before their lengths, or 8
/// before the verbs of the song under the pointer; the words under a lone
/// `..`; what the room says with no list, the tall button's words inside
/// it; and each tooltip whole inside the window. A language whose words
/// outran their box would run over the next, or out of the room, whose edge
/// would cut them with nothing to say so.
#[test]
fn every_language_lays_the_files_room_out_inside_its_columns() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let items = crate::gui::discover::plural("gui.files.items", 1234);
    let of = t!("gui.bar.of", shown = 12, total = 1234).to_string();
    let spot = |words: String, tone, ticked, act| SpotWords { words, tone, ticked, act };
    let spots = [
        door(),
        spot(t!("gui.ytdl.word.adding").to_string(), SpotTone::Accent, false, None),
        spot(t!("gui.ytdl.word.added").to_string(), SpotTone::Ok, true, None),
        spot(format!("! {}", t!("gui.ytdl.word.failed")), SpotTone::Gold, false, Some(yt(YtAct::List))),
    ];
    // Main's folder under line one and line two as a test sets them, in the
    // language's words: back below a library's top, and none at it.
    let listed = |path: &str, door: Option<SpotWords>, filter: &str, live: bool| {
        let count = Some(if filter.is_empty() { items.clone() } else { of.clone() });
        let lines = Lines { back: !path.is_empty(), count, filter: filter.into(), live, ..Lines::at(path, door) };
        Listed { lines, ..Listed::main() }
    };
    let cassini = "music/Vela/Cassini";
    let deep = "music/Vela/Cassini/A folder whose name runs on past any room/And one under it";
    let long = "a filter that runs on long past the room a kept filter's chip has";
    let mut folders: Vec<(String, Listed)> =
        spots.iter().map(|spot| (format!("the door's {:?}", spot.words), listed(cassini, Some(spot.clone()), "", false))).collect();
    folders.push(("a deep folder".into(), listed(deep, Some(door()), "", false)));
    folders.push(("the top".into(), listed("", None, "", false)));
    folders.push(("the filter open".into(), listed(cassini, None, "night drive", true)));
    folders.push(("a filter kept".into(), listed(cassini, Some(door()), long, false)));
    // A filter that left only `..`: none of a total counted, and no song to
    // play.
    let mut lone = listed(cassini, None, "zzz", false);
    (lone.entries, lone.nothing_matched, lone.lines.verbs) = (vec![Entry::Parent], true, false);
    lone.lines.count = Some(t!("gui.bar.of", shown = 0, total = 1234).to_string());
    folders.push(("a lone `..`".into(), lone));
    let listing = Lines { count: None, ..Lines::at(cassini, Some(door())) };
    let empty = Lines { count: Some(items.clone()), ..Lines::at(cassini, None) };
    let mut said: Vec<(String, FilesView)> =
        vec![("a folder listing".into(), FilesView { body: Body::Listing, ..listing.view() }), ("an empty folder".into(), empty.view())];
    let offline = servers::Disconnected::Offline {
        line: format!("! {}", t!("gui.srv.offline", server = "Home server")),
        hint: t!("gui.srv.offline_hint").to_string(),
    };
    for state in [servers::Disconnected::Reaching, offline, servers::Disconnected::NoServer { line: t!("gui.no_server").to_string() }] {
        said.push((format!("{state:?}"), disconnected(state)));
    }

    for (w, h) in [(100, 30), (160, 50)] {
        let mut rig = Rig::sized(w, h, true);
        let room = rig.cells.rect(rig.part);
        let (end, row_end) = (room.max.x - 8.0, room.max.x - 10.0);
        // The first of a song's verbs, and the middle of verb `j` on row `k`.
        let first_verb = row_end - 2.0 - 3.0 * 24.0 - 20.0;
        let verb = |k: usize, j: usize| pos2(first_verb + 24.0 * j as f32 + 10.0, row(k).center());
        for (what, set) in &folders {
            let view = set.view();
            let what = format!("{locale}, {w}x{h}, {what}");
            for (at, under) in [(AWAY, "at rest"), (on_row(4), "a song under the pointer")] {
                let what = format!("{what}, {under}");
                let shot = rig.rest(&view, at);
                whole_or_cut(&shot, room, &what);
                let one = shot.line(ONE);
                for pair in one.windows(2) {
                    assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: {:?} over {:?}", pair[1].words, pair[0].words);
                }
                assert!(one.last().is_none_or(|last| last.rect.max.x <= end + 0.5), "{what}: line one ends 8 in: {one:?}");
                let left = [Act::BarFilter, Act::BarClear].iter().filter_map(|act| shot.spot(act)).fold(room.min.x, |x, rect| x.max(rect.max.x));
                let stand = [Act::BarPlay, Act::BarQueueAll, Act::BarShuffle].map(|act| shot.spot(&act));
                let verbs: Vec<egui::Rect> = stand.iter().flatten().copied().collect();
                let play = set.lines.verbs && !set.lines.live;
                assert_eq!(stand[0].is_some(), play, "{what}: play stands with songs but while the filter is open");
                assert!(stand.windows(2).all(|pair| pair[0].is_some() || pair[1].is_none()), "{what}: the verbs go from the tail: {stand:?}");
                assert!(verbs.iter().all(|verb| verb.min.x >= left && verb.max.x <= end + 0.01), "{what}: the verbs {verbs:?} clear of the filter's {left}, 8 in");
                for k in 0..set.entries.len().min(set.fit) {
                    let on = shot.line(row(k));
                    for pair in on.windows(2) {
                        assert!(pair[1].rect.min.x >= pair[0].rect.max.x - 0.5, "{what}: row {k}: {:?} over {:?}", pair[1].words, pair[0].words);
                    }
                    let ends = if at == on_row(k) { first_verb - 8.0 } else { row_end - 8.0 };
                    assert!(on.last().is_none_or(|last| last.rect.max.x <= ends + 0.5), "{what}: row {k} ends by {ends}: {on:?}");
                }
            }
        }

        // Each tooltip, whole.
        let main = listed(cassini, Some(door()), "", false);
        let view = main.view();
        let what = format!("{locale}, {w}x{h}");
        tips_whole(&mut rig, &view, pos2(LEFT + 10.0, ONE.center()), &format!("{what}: back"));
        tips_whole(&mut rig, &view, pos2(LEFT + 60.0, TWO.center()), &format!("{what}: the filter"));
        let shot = rig.rest(&view, AWAY);
        for act in [Act::BarPlay, Act::BarQueueAll, Act::BarShuffle] {
            if let Some(spot) = shot.spot(&act) {
                tips_whole(&mut rig, &view, spot.center(), &format!("{what}: {act:?}"));
            }
        }
        for j in 0..4 {
            tips_whole(&mut rig, &view, verb(4, j), &format!("{what}: a song's verb {j}"));
        }
        let open = listed(cassini, None, "night drive", true);
        tips_whole(&mut rig, &open.view(), pos2(end - 12.0, TWO.center()), &format!("{what}: the open filter's clear"));

        for (what, view) in &said {
            let what = format!("{locale}, {w}x{h}, {what}");
            let shot = rig.rest(view, AWAY);
            whole_or_cut(&shot, room, &what);
            let under: Vec<Drawn> = shot.texts().into_iter().filter(|text| text.rect.min.y >= TWO.min).collect();
            assert!(under.iter().all(|text| text.rect.max.x <= end + 0.5), "{what}: each line ends 8 in: {under:?}");
            for act in [Act::SrvRetry, Act::SrvAdd] {
                if let Some(button) = shot.spot(&act) {
                    assert!(button.min.x >= room.min.x - 0.01 && button.max.x <= end + 0.01, "{what}: {act:?} in the room: {button:?}");
                    let label = under.iter().filter(|text| button.contains(text.rect.center())).collect::<Vec<_>>();
                    assert!(matches!(label[..], [text] if button.expand(0.5).contains_rect(text.rect)), "{what}: {act:?}'s words inside it: {label:?}");
                }
            }
        }
    }
}
