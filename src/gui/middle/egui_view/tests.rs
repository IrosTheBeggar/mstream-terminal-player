//! The Library frame's egui face, headless: a context with the chrome's faces
//! over a window of cells 8 by 16 points each, the frame drawn from a view
//! made by hand, where nothing of the cells stands over it unless a test says
//! so.

use egui::{Event, FullOutput, Modifiers, RawInput, Shape, vec2};

use super::*;
use crate::gui::window::panel::fonts_for_titles;

/// The parts of a 100×30 window with the queue open and a pick's banner up.
const PARTS: Parts = Parts {
    nav: Rect { x: 0, y: 1, width: 17, height: 24 },
    banner: Some(Rect { x: 17, y: 1, width: 47, height: 1 }),
    queue: Some(Rect { x: 64, y: 1, width: 36, height: 24 }),
};

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::default() }
}

/// The frame's face over a window: where its cells are live, what is cut out
/// of it, and whether it lights.
struct Rig {
    ctx: egui::Context,
    cells: Cells,
    parts: Parts,
    live: Vec<egui::Rect>,
    holes: Vec<egui::Rect>,
    lit: bool,
}

/// What a pass gave, and what egui drew.
struct Shot {
    shown: FrameShown,
    full: FullOutput,
}

impl Rig {
    /// All of `parts` live and lit, nothing cut.
    fn new(parts: Parts) -> Rig {
        let ctx = egui::Context::default();
        fonts_for_titles(&ctx);
        let points = egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 480.0));
        let cells = Cells { points, grid: Rect::new(0, 0, 100, 30), ppp: 1.0 };
        let live = parts.all().map(|part| cells.rect(part)).collect();
        Rig { ctx, cells, parts, live, holes: Vec::new(), lit: true }
    }

    fn pass(&self, events: Vec<Event>) -> Shot {
        let pal = Pal::now();
        let lines = nav::Lines { lines: Vec::new(), rule: 2..25 };
        let view = FrameView { parts: self.parts, nav: &lines, bar_top: 25, banner: None, key_hints: false };
        let cx = FrameCtx { cells: self.cells, live: &self.live, holes: &self.holes, lit: self.lit, since_key: None, pal: &pal };
        let input = RawInput { screen_rect: Some(self.cells.points), events, ..Default::default() };
        let mut shown = FrameShown::default();
        let mut full = self.ctx.run_ui(input, |ui| shown = show(ui, &view, &cx));
        full.textures_delta.clear();
        Shot { shown, full }
    }

    /// The middle of the cell at (`x`, `y`).
    fn at(&self, x: u16, y: u16) -> Pos2 {
        self.cells.rect(Rect { x, y, width: 1, height: 1 }).center()
    }
}

/// Each part that stands is a part of the paint, on the ground of its own
/// cells and cut round what is cut out of the frame; a part that does not
/// stand, the queue folded or no pick's banner, is none, and the room between
/// them is never painted.
#[test]
fn each_part_stands_on_the_ground_of_its_own_cells() {
    let ground = Pal::now().ground;
    for (banner, queue) in [(true, true), (false, true), (true, false), (false, false)] {
        let parts = Parts { banner: PARTS.banner.filter(|_| banner), queue: PARTS.queue.filter(|_| queue), ..PARTS };
        let mut rig = Rig::new(parts);
        rig.holes = vec![egui::Rect::from_min_max(egui::pos2(96.0, 352.0), egui::pos2(288.0, 400.0))];
        let shot = rig.pass(Vec::new());
        let expected: Vec<Part> = parts.all().map(|part| Part { rect: rig.cells.rect(part), holes: rig.holes.clone() }).collect();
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
    let input = RawInput { screen_rect: Some(rig.cells.points), events, ..Default::default() };
    let mut shown = FrameShown::default();
    let mut full = rig.ctx.run_ui(input, |ui| {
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
    full.textures_delta.clear();
    assert_eq!(shown.presses, [(a, None), (b, None), (b, Some(Act::Nav(3))), (c, None)]);
    assert_eq!(shown.contexts, [(c, Some(Act::QueueMore(2))), (a, None)]);
    assert_eq!(shown.plain, [Act::QueueDragTo(1)]);
    assert_eq!(shown.spots, [(spot, Act::Nav(3)), (tip, Act::QueueRow(2))]);
    assert_eq!(shown.parts, [Part { rect: tip, holes: Vec::new() }]);
    assert_eq!(shown.wake, Some(Duration::from_millis(100)));
}
