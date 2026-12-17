//! The Library frame's egui face, headless: a context with the chrome's faces
//! over a window of cells 8 by 16 points each, the frame drawn from a view
//! made by hand, where nothing of the cells stands over it unless a test says
//! so. Words are measured in the face in use.

use egui::emath::GuiRounding;
use egui::{Color32, CursorIcon, Event, FontFamily, FullOutput, Modifiers, RawInput, Shape, ViewportId, vec2};

use super::*;
use crate::gui::window::panel::{STRONG, fonts_for_titles};
use crate::setup::tests::in_locale;

/// The parts of a 100×30 window with the queue open and a pick's banner up,
/// over a room the cells draw (Files' face has tests of its own).
const PARTS: Parts = Parts {
    nav: Rect { x: 0, y: 1, width: 17, height: 24 },
    banner: Some(Rect { x: 17, y: 1, width: 47, height: 1 }),
    room: None,
    queue: Some(Rect { x: 66, y: 1, width: 34, height: 24 }),
};

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::default() }
}

/// The frame's face over a window: where its cells are live, what is cut out
/// of its parts, whether it lights, whether its room is a wall, the banner's
/// words, and egui's time.
struct Rig {
    ctx: egui::Context,
    cells: Cells,
    parts: Parts,
    wall: bool,
    live: Vec<egui::Rect>,
    holes: Vec<egui::Rect>,
    queue_holes: Vec<egui::Rect>,
    lit: bool,
    banner: Option<String>,
    key_hints: bool,
    since_key: Option<Duration>,
    time: f64,
}

/// What a pass gave, and what egui drew.
struct Shot {
    shown: FrameShown,
    full: FullOutput,
}

impl Rig {
    /// All of `parts` live and lit, nothing cut, no words on the banner.
    fn new(parts: Parts) -> Rig {
        let ctx = egui::Context::default();
        fonts_for_titles(&ctx);
        let points = egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 480.0));
        let cells = Cells { points, grid: Rect::new(0, 0, 100, 30), ppp: 1.0 };
        let live = parts.all().map(|part| cells.rect(part)).collect();
        Rig { ctx, cells, parts, wall: false, live, holes: Vec::new(), queue_holes: Vec::new(), lit: true, banner: None, key_hints: false, since_key: None, time: 0.0 }
    }

    /// A pass with no rooms on the nav and nothing on the queue's part: the
    /// faces there have tests of their own.
    fn pass(&self, events: Vec<Event>) -> Shot {
        let pal = Pal::now();
        let lines = nav::Lines { lines: Vec::new(), rule: 2..25 };
        let body = albums::egui_view::WallBody::Loading;
        let wall = albums::egui_view::WallFace { head: None, controls: None, lines: 0, mood: None, letters: None, body };
        let room = self.wall.then_some(RoomView::Wall(wall));
        let view = FrameView { parts: self.parts, nav: &lines, bar_top: 25, banner: self.banner.clone(), room, queue: None, key_hints: self.key_hints };
        let cx = FrameCtx {
            cells: self.cells,
            live: &self.live,
            holes: &self.holes,
            queue_holes: &self.queue_holes,
            lit: self.lit,
            since_key: self.since_key,
            sharper: None,
            pal: &pal,
        };
        let mut shown = FrameShown::default();
        let full = self.run(events, &mut |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            shown = show(ui, &view, &cx);
        });
        Shot { shown, full }
    }

    fn run(&self, events: Vec<Event>, run: &mut dyn FnMut(&mut Ui)) -> FullOutput {
        let mut input = RawInput { screen_rect: Some(self.cells.points), time: Some(self.time), events, ..Default::default() };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.cells.ppp);
        let mut full = self.ctx.run_ui(input, |ui| run(ui));
        full.textures_delta.clear();
        full
    }

    /// The pointer brought to `at`, and the pass after it, which hovers what
    /// the move's pass laid out.
    fn rest(&self, at: Pos2) -> Shot {
        let _ = self.pass(vec![Event::PointerMoved(at)]);
        self.pass(Vec::new())
    }

    /// A press at `at` and its release, by the pass that heard the press.
    fn press(&self, at: Pos2) -> FrameShown {
        let _ = self.rest(at);
        let shot = self.pass(vec![button(at, PointerButton::Primary, true)]);
        let _ = self.pass(vec![button(at, PointerButton::Primary, false)]);
        shot.shown
    }

    /// The middle of the cell at (`x`, `y`).
    fn at(&self, x: u16, y: u16) -> Pos2 {
        self.cells.rect(Rect { x, y, width: 1, height: 1 }).center()
    }
}

/// A text a pass drew: its words, its box, its first run's face and colour,
/// whether it was cut, the line its first letter stands on, and where its ink
/// ends, stood on a whole pixel as egui paints it.
struct Drawn {
    words: String,
    rect: egui::Rect,
    font: egui::FontId,
    color: Color32,
    cut: bool,
    baseline: f32,
    foot: f32,
}

fn drawn(full: &FullOutput) -> Vec<Drawn> {
    full.shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) => {
                let (section, row) = (text.galley.job.sections.first()?, text.galley.rows.first()?);
                Some(Drawn {
                    words: text.galley.text().to_string(),
                    rect: egui::Rect::from_min_size(text.pos, text.galley.size()),
                    font: section.format.font_id.clone(),
                    color: section.format.color,
                    cut: text.galley.elided,
                    baseline: text.pos.y + row.pos.y + row.row.glyphs.first()?.pos.y,
                    foot: text.pos.round_to_pixels(text.galley.pixels_per_point).y + text.galley.mesh_bounds.max.y,
                })
            }
            _ => None,
        })
        .collect()
}

/// The words the pass drew that begin with `start`.
fn find(full: &FullOutput, start: &str) -> Option<Drawn> {
    drawn(full).into_iter().find(|text| text.words.starts_with(start))
}

/// How many straight strokes in `color` the pass drew inside `rect`.
fn strokes_in(full: &FullOutput, rect: egui::Rect, color: Color32) -> usize {
    let one = |shape: &Shape| matches!(shape, Shape::LineSegment { points, stroke } if stroke.color == color && points.iter().all(|at| rect.contains(*at)));
    full.shapes.iter().filter(|clipped| one(&clipped.shape)).count()
}

/// Each part that stands is a part of the paint, on the ground of its own
/// cells and cut round what is cut out of it: the queue's cuts are its own,
/// as the cells lay less over the queue than over the nav. A part that does
/// not stand, the queue folded or no pick's banner, is none, and the room
/// between them is never painted.
#[test]
fn each_part_stands_on_the_ground_of_its_own_cells() {
    let ground = Pal::now().ground;
    for (banner, queue) in [(true, true), (false, true), (true, false), (false, false)] {
        let parts = Parts { banner: PARTS.banner.filter(|_| banner), queue: PARTS.queue.filter(|_| queue), ..PARTS };
        let mut rig = Rig::new(parts);
        rig.holes = vec![egui::Rect::from_min_max(pos2(96.0, 352.0), pos2(288.0, 400.0))];
        rig.queue_holes = vec![egui::Rect::from_min_max(pos2(600.0, 100.0), pos2(700.0, 140.0))];
        let shot = rig.pass(Vec::new());
        let cuts = |part: Rect| if Some(part) == PARTS.queue { rig.queue_holes.clone() } else { rig.holes.clone() };
        let expected: Vec<Part> = parts.all().map(|part| Part { rect: rig.cells.rect(part), holes: cuts(part) }).collect();
        assert_eq!(shot.shown.parts, expected, "banner {banner}, queue {queue}");
        let fills: Vec<egui::Rect> = shot
            .full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.fill == ground => Some(rect.rect.intersect(clipped.clip_rect)),
                _ => None,
            })
            .collect();
        assert_eq!(fills, expected.iter().map(|part| part.rect).collect::<Vec<_>>(), "banner {banner}, queue {queue}: the ground of each");
        let room = rig.cells.rect(Rect { x: 17, y: 2, width: 47, height: 23 });
        assert!(shot.full.shapes.iter().all(|clipped| !clipped.clip_rect.intersect(room).is_positive()), "nothing in the room");
    }
}

/// While the room is a wall of covers its paint starts a column of cells
/// before its part, over the air at the nav's right, where the tile round a
/// card of the first column reaches: the room's ground is laid there, after
/// the nav's, and the nav's hairline, half a column before it, still shows.
/// Any other room keeps to its own columns. The frame's cells and its presses
/// are the same either way: one on that column is the ground's. Clipped at
/// the room's left, the tile's ring under the keyboard's cursor lost its
/// side on every wall's first card.
#[test]
fn a_walls_paint_takes_the_air_column_at_its_left_and_the_hairline_shows() {
    let pal = Pal::now();
    let room = Rect { x: 17, y: 1, width: 47, height: 24 };
    let parts = Parts { banner: None, room: Some(room), ..PARTS };
    for wall in [false, true] {
        let mut rig = Rig::new(parts);
        rig.wall = wall;
        let shot = rig.pass(Vec::new());
        let nav = rig.cells.rect(PARTS.nav);
        let painted = rig.cells.rect(if wall { Rect { x: 16, width: 48, ..room } } else { room });
        assert_eq!(shot.shown.parts.iter().map(|part| part.rect).collect::<Vec<_>>(), [nav, painted, rig.cells.rect(PARTS.queue.unwrap())], "wall {wall}");
        let ground = |clipped: &egui::epaint::ClippedShape| matches!(&clipped.shape, Shape::Rect(rect) if rect.fill == pal.ground && clipped.clip_rect == painted);
        let rule = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
            Shape::LineSegment { points, stroke } if clipped.clip_rect == nav && stroke.color == pal.edge && points[0].x == points[1].x => Some(points[0].x),
            _ => None,
        };
        let rules: Vec<f32> = shot.full.shapes.iter().filter_map(rule).collect();
        assert!(shot.full.shapes.iter().any(ground), "wall {wall}: its ground");
        assert!(matches!(rules[..], [x] if x + 0.5 <= painted.min.x), "wall {wall}: the nav's hairline stands clear of it: {rules:?}");

        let at = rig.at(16, 12);
        assert_eq!(rig.press(at).presses, [(at, None)], "wall {wall}: the air's press is the ground's");
    }
}

/// Every press that came down on a live cell of the frame is reported, left
/// and right apart, where it came down and in order; with no control there it
/// is the ground's. One off the frame, or on cells of it that something of
/// the cells' lies over, is not the frame's to report.
#[test]
fn every_press_on_a_live_cell_of_the_frame_is_reported_where_it_came_down() {
    let mut rig = Rig::new(PARTS);
    // Something of the cells' over the nav's rows 10 to 12.
    let nav = rig.cells.rect(PARTS.nav);
    rig.live = vec![nav.with_max_y(160.0), nav.with_min_y(208.0), rig.cells.rect(PARTS.queue.unwrap())];
    let (on, off, dead, queue) = (rig.at(5, 4), rig.at(40, 12), rig.at(5, 11), rig.at(80, 20));
    let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
    let _ = rig.pass(Vec::new());
    let presses = [(on, left), (off, left), (dead, left), (queue, left), (queue, right), (dead, right), (off, right), (on, right)];
    let events: Vec<Event> = presses.iter().flat_map(|&(at, of)| [button(at, of, true), button(at, of, false)]).collect();
    let shown = rig.pass(events).shown;
    assert_eq!(shown.presses, [(on, None), (queue, None)]);
    assert_eq!(shown.contexts, [(queue, None), (on, None)]);
    let shown = rig.pass(Vec::new()).shown;
    assert!(shown.presses.is_empty() && shown.contexts.is_empty(), "a press is reported by the pass that heard it");
}

/// The gatherer pairs each press with the act that took it at its own point,
/// left and right apart: with two presses on one point, the last, which is
/// the one a control takes; with none there, the ground's. The plain acts,
/// the spots and the tooltips of the parts are kept in their order, and the
/// wake is the soonest of theirs: were it the last part's, a tooltip waiting
/// out its dwell on another part would show late.
#[test]
fn the_gatherer_pairs_each_press_with_the_act_that_took_it_at_its_own_point() {
    let rig = Rig::new(PARTS);
    let (a, b, c) = (rig.at(3, 4), rig.at(3, 8), rig.at(80, 8));
    let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
    let presses = [(a, left), (b, left), (b, left), (c, left), (c, right), (a, right)];
    let events: Vec<Event> = presses.iter().flat_map(|&(at, of)| [button(at, of, true), button(at, of, false)]).collect();
    let (spot, tip) = (rig.cells.rect(Rect::new(0, 4, 15, 1)), rig.cells.rect(Rect::new(70, 9, 9, 2)));
    let mut shown = FrameShown::default();
    let _ = rig.run(events, &mut |ui| {
        let gate = Gate::of(ui, &rig.live, true);
        let mut frame = Gathered::default();
        frame.add(Told {
            press: Some((b, Act::Nav(3))),
            spots: vec![(spot, Act::Nav(3))],
            wake: Some(Duration::from_millis(300)),
            ..Told::default()
        });
        frame.add(Told {
            context: Some((c, Act::QueueMore(2))),
            plain: vec![Act::QueueDragTo(1)],
            spots: vec![(tip, Act::QueueRow(2))],
            tip: Some(tip),
            wake: Some(Duration::from_millis(100)),
            ..Told::default()
        });
        frame.add(Told { wake: Some(Duration::from_millis(200)), ..Told::default() });
        shown = frame.done(ui, &gate);
    });
    assert_eq!(shown.presses, [(a, None), (b, None), (b, Some(Act::Nav(3))), (c, None)]);
    assert_eq!(shown.contexts, [(c, Some(Act::QueueMore(2))), (a, None)]);
    assert_eq!(shown.plain, [Act::QueueDragTo(1)]);
    assert_eq!(shown.spots, [(spot, Act::Nav(3)), (tip, Act::QueueRow(2))]);
    assert_eq!(shown.parts, [Part { rect: tip, holes: Vec::new() }]);
    assert_eq!(shown.wake, Some(Duration::from_millis(100)));
}

/// The banner's row in the window, and its close's slot on it: 20 points wide
/// and as tall as the row, its right edge 8 points in from the room's.
fn air_row(rig: &Rig) -> (egui::Rect, egui::Rect) {
    let row = rig.cells.rect(PARTS.banner.unwrap());
    (row, egui::Rect::from_min_max(pos2(row.max.x - 28.0, row.min.y), pos2(row.max.x - 8.0, row.max.y)))
}

/// An armed pick's banner stands on the air row over the room's columns. Its
/// words are in the accent's semibold at 13 points, from the room's left edge,
/// their capitals on the row's middle: whole where they fit, and cut with an
/// ellipsis where they would come within 8 points of the close. The close is the
/// kit's cross in its slot at the right, and a press on it, only on it, lets
/// the pick go; a press on the words is the ground's. Without words the row
/// is bare ground and offers no close.
#[test]
fn a_picks_banner_stands_on_the_air_row_and_its_close_cancels() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(PARTS);
    let (row, close) = air_row(&rig);
    let words = "Pick the start song";
    rig.banner = Some(words.into());
    let _ = rig.pass(Vec::new());
    let shot = rig.pass(Vec::new());
    let text = find(&shot.full, words).expect("the words");
    assert_eq!((text.font, text.color), (egui::FontId::new(13.0, FontFamily::Name(STRONG.into())), pal.accent));
    assert_eq!(text.rect.min.x, row.min.x, "from the room's left edge");
    let mut middle = 0.0;
    let _ = rig.run(Vec::new(), &mut |ui| {
        middle = studio::caps_mid(ui, row.y_range(), &studio::strong(13.0)) + studio::centred_baseline(ui, 13.0);
    });
    assert!((text.baseline - middle).abs() <= 0.51, "its capitals on the row's middle: {} on {middle}", text.baseline);
    assert!(!text.cut, "whole");
    assert_eq!(strokes_in(&shot.full, close, pal.dim), 2, "the close's cross, dim");
    let closes = |shot: &Shot| shot.shown.spots.iter().filter(|(_, act)| *act == Act::CaptureCancel).map(|(rect, _)| *rect).collect::<Vec<egui::Rect>>();
    assert_eq!(closes(&shot), [close]);

    // Grown a word at a time, to the first that is cut: whole while the words
    // fit before the gap, give or take the point egui rounds by.
    let room = close.min.x - 8.0 - row.min.x;
    let font = egui::FontId::new(13.0, FontFamily::Name(STRONG.into()));
    let mut long = String::from(words);
    loop {
        rig.banner = Some(long.clone());
        let shot = rig.pass(Vec::new());
        let mut whole = 0.0;
        let _ = rig.run(Vec::new(), &mut |ui| whole = studio::width_of(ui, &long, font.clone()));
        let text = find(&shot.full, words).expect("the words");
        assert!(text.cut || whole <= room + 1.0, "cut: {whole} points of words in {room}");
        assert!(!text.cut || whole > room - 1.0, "whole: {whole} points of words in {room}");
        assert!(text.rect.max.x <= row.min.x + room + 1.0, "clear of the close: {:?}", text.rect);
        assert_eq!(strokes_in(&shot.full, close, pal.dim), 2, "the close stands beside them");
        if text.cut {
            break;
        }
        long.push_str(" ab");
    }
    rig.banner = Some(words.into());

    let at = close.center();
    assert_eq!(rig.press(at).presses, [(at, Some(Act::CaptureCancel))], "the close");
    for corner in [close.min + vec2(0.5, 0.5), close.max - vec2(0.5, 0.5)] {
        assert_eq!(rig.press(corner).presses, [(corner, Some(Act::CaptureCancel))], "all of its slot, {corner:?}");
    }
    for beside in [pos2(row.min.x + 4.0, at.y), pos2(close.min.x - 2.0, at.y), pos2(close.max.x + 2.0, at.y)] {
        assert_eq!(rig.press(beside).presses, [(beside, None)], "the ground at {beside:?}");
    }
    // A tap whose release comes in the same pass.
    let _ = rig.rest(at);
    let tap = rig.pass(vec![button(at, PointerButton::Primary, true), button(at, PointerButton::Primary, false)]);
    assert_eq!(tap.shown.presses, [(at, Some(Act::CaptureCancel))], "a tap");
    let _ = rig.pass(Vec::new());
    let right = rig.pass(vec![button(at, PointerButton::Secondary, true)]).shown;
    assert_eq!((right.presses.len(), right.contexts), (0, vec![(at, None)]), "a right press there works nothing");
    let _ = rig.pass(vec![button(at, PointerButton::Secondary, false)]);

    rig.banner = None;
    let _ = rig.pass(Vec::new());
    let shot = rig.pass(Vec::new());
    assert!(closes(&shot).is_empty(), "no close");
    assert!(!drawn(&shot.full).iter().any(|text| text.rect.intersects(row)) && strokes_in(&shot.full, row, pal.dim) == 0, "bare ground");
    assert_eq!(rig.press(at).presses, [(at, None)], "whose press it is");
}

/// The feet of the banner's letters stand inside its row, at every scale. A
/// line centred on the row's middle may stand low, as Segoe UI's does: the
/// feet ran out under the row, where the banner's part ends, and were cut
/// off.
#[test]
fn the_feet_of_the_banners_letters_stand_inside_its_row() {
    let _en = in_locale("en");
    for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        let mut rig = Rig::new(PARTS);
        rig.cells.ppp = ppp;
        rig.banner = Some("Pick the start song, gladly".into());
        let _ = rig.pass(Vec::new());
        let shot = rig.pass(Vec::new());
        let (row, text) = (air_row(&rig).0, find(&shot.full, "Pick").expect("the words"));
        assert!(text.foot <= row.max.y + 0.01, "{ppp}: to {} of {}", text.foot, row.max.y);
    }
}

/// A control that comes up under a still pointer owes the next pass at once:
/// the close as a popup that held its cells goes, or as a key arms a pick.
/// egui lights only what the pass before laid out, so the close would stay
/// dim, with the arrow on it, until something else drew. That pass lights it,
/// and owes no other but the tooltip's.
#[test]
fn a_control_that_comes_up_under_a_still_pointer_owes_the_next_pass_at_once() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let dwell = crate::kit::TIP_DELAY;
    let mut rig = Rig::new(PARTS);
    let (_, close) = air_row(&rig);
    let (at, live) = (close.center(), rig.live.clone());
    let lit = |shot: &Shot| strokes_in(&shot.full, close, pal.text) == 2;
    for popup in [true, false] {
        // The pointer rests where the close will be, the frame's cells a
        // popup's, or no pick armed.
        (rig.live, rig.lit) = if popup { (Vec::new(), false) } else { (live.clone(), true) };
        rig.banner = popup.then(|| "Pick the start song".into());
        let _ = rig.rest(at);
        assert_eq!(rig.pass(Vec::new()).shown.wake, None, "popup {popup}: at rest");
        (rig.live, rig.lit) = (live.clone(), true);
        rig.banner = Some("Pick the start song".into());
        let shot = rig.pass(Vec::new());
        assert_eq!((lit(&shot), shot.shown.wake), (false, Some(Duration::ZERO)), "popup {popup}: it came up");
        let shot = rig.pass(Vec::new());
        assert_eq!((lit(&shot), shot.shown.wake), (true, Some(dwell)), "popup {popup}: lit, its tooltip's dwell begun");
    }
}

/// The close lights under the pointer, its cross in the text colour with the
/// hand and no fill under it: on its live cells alone, and only while the
/// frame may light. Off it, under something of the cells' or with the frame
/// unlit (a modal or a popup up) it rests; its press is only the gate's live
/// cells' to take.
#[test]
fn a_banners_close_lights_only_where_it_is_live_and_the_frame_may() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(PARTS);
    let (row, close) = air_row(&rig);
    rig.banner = Some("Pick the start song".into());
    let at = close.center();
    let lit = |shot: &Shot| {
        let (text, dim) = (strokes_in(&shot.full, close, pal.text), strokes_in(&shot.full, close, pal.dim));
        let hand = shot.full.platform_output.cursor_icon == CursorIcon::PointingHand;
        assert!(matches!((text, dim, hand), (2, 0, true) | (0, 2, false)), "the cross and the hand agree: {text} {dim} {hand}");
        let raised = shot.full.shapes.iter().any(|clipped| matches!(&clipped.shape, Shape::Rect(rect) if rect.fill == pal.raised));
        assert!(!raised, "never a fill");
        hand
    };
    assert!(lit(&rig.rest(at)), "under the pointer");
    assert!(!lit(&rig.rest(pos2(close.min.x - 2.0, at.y))), "beside it, though egui would reach for it");
    rig.lit = false;
    assert!(!lit(&rig.rest(at)), "a modal or a popup up");
    rig.lit = true;

    // Something of the cells' over its right half.
    rig.live = vec![row.with_max_x(at.x)];
    let (left, right) = (pos2(close.min.x + 2.0, at.y), pos2(close.max.x - 2.0, at.y));
    assert!(lit(&rig.rest(left)), "its live half");
    assert!(!lit(&rig.rest(right)), "under what the cells laid over it");
    assert_eq!(rig.press(left).presses, [(left, Some(Act::CaptureCancel))]);
    assert!(rig.press(right).presses.is_empty(), "that press is the cells'");
    rig.live = Vec::new();
    assert!(!lit(&rig.rest(at)), "nothing of it live");
    assert!(rig.press(at).presses.is_empty());
}

/// The close's tooltip is the cells', after the cells' dwell: the words with
/// the key at their end only while key hints are on, in a box under the row
/// that is a part of the paint with nothing cut out. The pass the pointer
/// came in says when it is due. None comes while the frame may not light, and
/// in the dwell after a key it waits that out first.
#[test]
fn a_banners_close_hangs_the_cells_tooltip_after_the_dwell() {
    let _en = in_locale("en");
    let mut rig = Rig::new(PARTS);
    rig.holes = vec![egui::Rect::from_min_max(pos2(0.0, 100.0), pos2(800.0, 200.0))];
    rig.queue_holes = rig.holes.clone();
    let (row, close) = air_row(&rig);
    rig.banner = Some("Pick the start song".into());
    let dwell = crate::kit::TIP_DELAY;
    let away = rig.at(40, 20);
    // The pointer brought onto the close: the wake that very pass gave, and
    // the pass once the dwell has ended.
    let ripe = |rig: &mut Rig| -> (Option<Duration>, Shot) {
        rig.time += 10.0;
        let _ = rig.rest(away);
        let wake = rig.pass(vec![Event::PointerMoved(close.center())]).shown.wake;
        rig.time += dwell.as_secs_f64();
        (wake, rig.pass(Vec::new()))
    };
    let tips = |shot: &Shot| shot.shown.parts.iter().filter(|part| part.holes.is_empty()).map(|part| part.rect).collect::<Vec<egui::Rect>>();

    for (key_hints, words) in [(false, "cancel the pick"), (true, "cancel the pick — Esc")] {
        rig.key_hints = key_hints;
        let (wake, shot) = ripe(&mut rig);
        assert_eq!(wake, Some(dwell), "the whole dwell, from the pass the pointer came in");
        let shown = tips(&shot);
        assert_eq!(shown.len(), 1, "key hints {key_hints}: one tooltip: {shown:?}");
        assert_eq!(shown[0].min.y, row.max.y + studio::TIP_UNDER, "under the row");
        let text = find(&shot.full, "cancel").expect("the tooltip's words");
        assert_eq!(text.words, words, "key hints {key_hints}");
        assert!(shown[0].contains_rect(text.rect.shrink(0.5)), "in its box");
        assert_eq!(shot.shown.wake, None, "shown: no wake");
        assert!(tips(&rig.rest(away)).is_empty(), "the pointer gone");
    }
    rig.lit = false;
    let (wake, shot) = ripe(&mut rig);
    assert!(wake.is_none() && tips(&shot).is_empty(), "the frame may not light");
    rig.lit = true;
    rig.since_key = Some(Duration::from_millis(100));
    let (_, shot) = ripe(&mut rig);
    assert!(tips(&shot).is_empty(), "in the dwell after a key");
    assert_eq!(shot.shown.wake, Some(dwell - Duration::from_millis(100)), "which it waits out");
}
