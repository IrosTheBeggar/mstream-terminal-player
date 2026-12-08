//! The nav's egui face, headless: the column drawn from the lines the Gui
//! counts for either face, in a context of its own, as the chrome's pass runs
//! a part (a child over its cells, clipped to them, on the ground). What a
//! press there should work is asked of the cells' registry, the same Gui
//! drawn with the faces off. Where a line stands is the cells', and
//! hard-coded; words are measured in the face in use, which is not Segoe UI
//! on every machine.

use std::sync::Arc;

use egui::{Color32, CursorIcon, Event, FontId, FullOutput, Galley, Modifiers, PointerButton, Rangef, RawInput, Shape, Vec2, ViewportId, vec2};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

use super::*;
use crate::gui::window::panel;
use crate::gui::{ALBUMS_NAV, DJ_NAV, FILES_NAV, Faces, GENRES_NAV, Gui, NAV, SETTINGS_NAV, SONIC_NAV, bar, nav, render, ytdl};
use crate::setup::tests::{in_locale, in_own_process};

/// The session's server, and the one the DJ is armed on.
const HOST: &str = ytdl::tests::HOST;

/// Where the column's hairline stands as the window opens: the middle of
/// column 15, at 8 points a cell.
const EDGE: f32 = 124.0;

/// A session whose nav shows every room, Files up, the key hints on or off:
/// Files, Search, the LIBRARY group's eight, all six tools and Settings.
fn every_room(hints: bool) -> Gui {
    let mut gui = ytdl::tests::seated(1);
    let can = &mut gui.app.capabilities;
    can.discovery_path = true;
    can.discovery = true;
    can.discovery_taste = 3;
    can.discovery_p2p = true;
    can.discovery_p2p_peers = 1;
    gui.active = FILES_NAV;
    gui.config.gui.key_hints = hints;
    gui.ui.key_hints = hints;
    gui
}

/// The same session as a peer's guest: four of the LIBRARY group's lines are
/// blank, and the tools a guest has are packed.
fn guest(hints: bool) -> Gui {
    let mut gui = every_room(hints);
    gui.app.session.peer = Some((HOST.into(), 7));
    gui
}

/// The window's cells as it opens, in points.
const CELL: Vec2 = vec2(8.0, 16.0);

/// A window of `w` by `h` cells, `cell` points each.
fn cells_at(w: u16, h: u16, cell: Vec2) -> Cells {
    let points = egui::Rect::from_min_size(Pos2::ZERO, vec2(f32::from(w), f32::from(h)) * cell);
    Cells { points, grid: Rect::new(0, 0, w, h), ppp: 1.0 }
}

fn moved(at: Pos2) -> Event {
    Event::PointerMoved(at)
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() }
}

/// Words a pass drew: what they say whole, where, their ink and face, the
/// room added between their letters, the baseline their first one stands on,
/// and how they were laid out.
struct Words {
    text: String,
    rect: egui::Rect,
    ink: Color32,
    font: FontId,
    tracked: f32,
    baseline: f32,
    galley: Arc<Galley>,
}

impl Words {
    /// The letters drawn, an ellipsis where they were cut.
    fn drawn(&self) -> String {
        self.galley.rows.iter().flat_map(|row| row.row.glyphs.iter().map(|g| g.chr)).collect()
    }

    /// Where their ink ends, drawn at `ppp` pixels a point: egui stands a
    /// text on a whole pixel as it paints it.
    fn foot(&self, ppp: f32) -> f32 {
        self.rect.min.round_to_pixels(ppp).y + self.galley.mesh_bounds.max.y
    }
}

/// What a pass of the column gave: what its last run returned, the presses
/// its runs took added up, how many runs egui made, and what it drew; and,
/// measured off the face in use, how far under a line's middle names and
/// headings stand on their baseline with their capitals on it, and a lamp
/// beside a name is centred.
struct Shot {
    shown: NavShown,
    presses: Vec<(Pos2, Act)>,
    runs: usize,
    full: FullOutput,
    names: f32,
    headings: f32,
    lamp: f32,
}

impl Shot {
    fn words(&self) -> Vec<Words> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) => {
                    let format = &t.galley.job.sections.first()?.format;
                    let row = t.galley.rows.first()?;
                    Some(Words {
                        text: t.galley.text().to_string(),
                        rect: egui::Rect::from_min_size(t.pos, t.galley.size()),
                        ink: format.color,
                        font: format.font_id.clone(),
                        tracked: format.extra_letter_spacing,
                        baseline: t.pos.y + row.pos.y + row.row.glyphs.first()?.pos.y,
                        galley: t.galley.clone(),
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// The words of the line at `at`, the only ones there.
    fn on(&self, at: egui::Rect) -> Words {
        let mut there: Vec<Words> = self.words().into_iter().filter(|w| at.y_range().contains(w.rect.center().y)).collect();
        assert_eq!(there.len(), 1, "one line of words at {at:?}: {:?}", there.iter().map(|w| &w.text).collect::<Vec<_>>());
        there.remove(0)
    }

    /// The rects filled in `color`.
    fn fills(&self, color: Color32) -> Vec<egui::Rect> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill == color => Some(r.rect),
                _ => None,
            })
            .collect()
    }

    /// Every stroke drawn, by its ends and its colour.
    fn strokes(&self) -> Vec<([Pos2; 2], Color32)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, stroke } => Some((*points, stroke.color)),
                _ => None,
            })
            .collect()
    }

    /// Everything drawn but the words of the line at `at`.
    fn beside(&self, at: egui::Rect) -> Vec<Shape> {
        let on_it = |shape: &Shape| matches!(shape, Shape::Text(t) if at.y_range().contains(t.pos.y + t.galley.size().y / 2.0));
        self.full.shapes.iter().map(|clipped| clipped.shape.clone()).filter(|shape| !on_it(shape)).collect()
    }

    fn hand(&self) -> bool {
        self.full.platform_output.cursor_icon == CursorIcon::PointingHand
    }
}

/// The column over a window of cells, as the chrome's pass runs it: live on
/// all of the nav's cells, and lit, unless a test says otherwise.
struct Rig {
    ctx: egui::Context,
    cells: Cells,
    lines: Lines,
    bar_top: u16,
    live: Vec<egui::Rect>,
    lit: bool,
    /// egui runs the next pass twice.
    again: bool,
}

impl Rig {
    /// `gui`'s column in a window of `w` by `h` cells, as it opens.
    fn of(gui: &Gui, w: u16, h: u16) -> Rig {
        Rig::sized(gui, w, h, CELL)
    }

    /// [`Rig::of`] in a window whose cells are `cell` points each.
    fn sized(gui: &Gui, w: u16, h: u16, cell: Vec2) -> Rig {
        let ctx = egui::Context::default();
        panel::fonts_for_titles(&ctx);
        let cells = cells_at(w, h, cell);
        let bar_top = bar::top(cells.grid, gui.footer());
        let lines = nav::lines(gui, cells.grid);
        let mut rig = Rig { ctx, cells, lines, bar_top, live: Vec::new(), lit: true, again: false };
        rig.live = vec![rig.part()];
        rig
    }

    /// The nav's cells, the frame's part they are: columns 0 to 16, from row
    /// 1 to the bar.
    fn part(&self) -> egui::Rect {
        self.cells.rect(Rect { x: 0, y: 1, width: 17.min(self.cells.grid.width), height: self.bar_top.saturating_sub(1) })
    }

    fn pass(&mut self, events: Vec<Event>) -> Shot {
        let mut input = RawInput { screen_rect: Some(self.cells.points), events, ..Default::default() };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.cells.ppp);
        let pal = Pal::now();
        let (part, again) = (self.part(), std::mem::take(&mut self.again));
        let (cells, bar_top) = (self.cells, self.bar_top);
        let (mut presses, mut last, mut runs) = (Vec::new(), None, 0);
        let mut full = self.ctx.run_ui(input, |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            let builder = egui::UiBuilder::new().id_salt("a-part").max_rect(part).layout(egui::Layout::top_down(egui::Align::Min));
            let mut child = ui.new_child(builder);
            child.set_clip_rect(part.intersect(ui.clip_rect()));
            let _ = studio::begin(&child);
            let gate = Gate::of(&child, &self.live, self.lit);
            let shown = show(&child, &self.lines, &NavCx { cells, bar_top, gate: &gate, pal: &pal });
            presses.extend(shown.press.clone());
            let line = Rangef::new(-cells.cell().y / 2.0, cells.cell().y / 2.0);
            let mid = |font: &FontId| studio::caps_mid(&child, line, font);
            let [names, headings] = [body(SIZE), strong(studio::LABEL_SIZE)].map(|font| mid(&font) + studio::centred_baseline(&child, font.size));
            last = Some((shown, names, headings, studio::led_mid(&child, mid(&body(SIZE)), &body(SIZE), false)));
            runs += 1;
            if again && runs == 1 {
                ui.ctx().request_discard("a second run");
            }
        });
        // No GPU here to take the font atlas: let go of it on purpose.
        full.textures_delta.clear();
        let (shown, names, headings, lamp) = last.expect("a run");
        Shot { shown, presses, runs, full, names, headings, lamp }
    }

    /// Two passes with nothing new, the second's.
    fn settle(&mut self) -> Shot {
        let _ = self.pass(Vec::new());
        self.pass(Vec::new())
    }

    /// The pointer brought to `at`, and the pass after.
    fn rest(&mut self, at: Pos2) -> Shot {
        let _ = self.pass(vec![moved(at)]);
        self.pass(Vec::new())
    }

    /// The pointer brought to `at` and a press there, then its release: the
    /// presses the press's pass took.
    fn press(&mut self, at: Pos2) -> Vec<(Pos2, Act)> {
        let _ = self.rest(at);
        let shot = self.pass(vec![button(at, true)]);
        let _ = self.pass(vec![button(at, false)]);
        shot.presses
    }

    /// The rooms' lines, in their order: each one's room and row.
    fn rooms(&self) -> Vec<(usize, u16)> {
        let room = |line: &Line| match line {
            Line::Room { row, index, .. } => Some((*index, *row)),
            Line::Heading { .. } => None,
        };
        self.lines.lines.iter().filter_map(room).collect()
    }

    /// `row`'s line: from the window's left edge to the hairline.
    fn line(&self, row: u16) -> egui::Rect {
        let cell = self.cells.cell();
        egui::Rect::from_min_size(pos2(0.0, f32::from(row) * cell.y), vec2(15.5 * cell.x, cell.y))
    }

    /// Where `room`'s line stands.
    fn line_of(&self, room: usize) -> egui::Rect {
        self.line(self.rooms().into_iter().find(|(index, _)| *index == room).expect("the room shown").1)
    }

    /// How wide `s` lays out in `font`.
    fn width(&self, s: &str, font: FontId) -> f32 {
        self.measure(|ui| studio::width_of(ui, s, font.clone()))
    }

    fn measure(&self, mut of: impl FnMut(&Ui) -> f32) -> f32 {
        let mut w = 0.0;
        let input = RawInput { screen_rect: Some(self.cells.points), ..Default::default() };
        let mut full = self.ctx.run_ui(input, |ui| w = of(ui));
        full.textures_delta.clear();
        w
    }
}

/// The same Gui drawn in cells, every face off: its registry says what a
/// press on each cell works there.
fn draw_cells(gui: &mut Gui, cells: Cells) {
    gui.chrome.forced = Some(Faces::default());
    let mut terminal = Terminal::new(TestBackend::new(cells.grid.width, cells.grid.height)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
}

/// Each line on its cells' row as the boards set it, at the window's opening
/// size, at the floor with key hints on (every heading gone, Files in row 1),
/// wide, and in a window of larger cells: a heading in dim small capitals 8
/// points in, a room's name 20 in, 12.5 points and dim, each with its
/// capitals on the row's middle; the room up alone on the raised fill of its
/// whole line, under every name, with the accent's 2 points down its left
/// edge, its name in the semibold text colour at the same place; Auto DJ's
/// lamp, 6 points of ok green, 6 after its name while the
/// DJ is armed, the room up or not; the hairline down column 15's middle
/// from row 2 to the bar, at the floor too; and nothing else. A name set
/// from the cells' place would move as the room came up, and a fill painted
/// after it would hide it.
#[test]
fn the_nav_draws_each_room_on_its_line_in_the_canvas_look() {
    let _en = in_locale("en");
    let pal = Pal::now();
    for (w, h, hints, cell, foot) in [
        (100, 30, false, CELL, 400.0),
        (100, 24, true, CELL, 288.0),
        (160, 50, false, CELL, 720.0),
        (100, 30, false, vec2(10.0, 24.0), 600.0),
    ] {
        for (up, armed) in [(FILES_NAV, false), (GENRES_NAV, true), (DJ_NAV, true), (SETTINGS_NAV, true)] {
            let what = format!("{w}×{h} of {cell:?}, {:?} up, armed {armed}", NAV[up]);
            let mut gui = every_room(hints);
            gui.active = up;
            gui.app.dj_server = armed.then(|| HOST.to_string());
            let mut rig = Rig::sized(&gui, w, h, cell);
            let shot = rig.settle();
            assert_eq!(rig.rooms().len(), NAV.len(), "{what}: every room");
            assert_eq!(shot.words().len(), rig.lines.lines.len(), "{what}: a line of words each, and no others");
            for line in &rig.lines.lines {
                let (row, words) = match line {
                    Line::Heading { row, words } => (*row, words),
                    Line::Room { row, label, .. } => (*row, label),
                };
                let at = rig.line(row);
                let drawn = shot.on(at);
                assert_eq!(drawn.text, *words, "{what}");
                let (x, look, off) = match line {
                    Line::Heading { .. } => {
                        assert!(drawn.tracked > 1.0, "{what}: {words} spaced out: {}", drawn.tracked);
                        (8.0, (pal.dim, strong(studio::LABEL_SIZE)), shot.headings)
                    }
                    Line::Room { current: true, .. } => (20.0, (pal.text, strong(12.5)), shot.names),
                    Line::Room { .. } => (20.0, (pal.dim, body(12.5)), shot.names),
                };
                assert_eq!((drawn.ink, drawn.font.clone()), look, "{what}: {words}");
                assert_eq!(drawn.rect.min.x, x, "{what}: {words}");
                let baseline = at.center().y + off;
                assert!((drawn.baseline - baseline).abs() <= 0.5, "{what}: {words} on {} for {baseline}", drawn.baseline);
                assert!(at.y_range().contains(drawn.baseline), "{what}: {words} on its row");
            }

            // The room up's mark, under its name and every other: the lines
            // do not stand in NAV's order, and a fill painted after the name
            // over it would cover the feet of its letters.
            let marked = rig.line_of(up);
            assert_eq!(shot.fills(pal.raised), [marked], "{what}: one line raised");
            assert_eq!(shot.fills(pal.accent), [marked.with_max_x(2.0)], "{what}: its rule");
            let at_shape = |is: &dyn Fn(&Shape) -> bool| shot.full.shapes.iter().position(|clipped| is(&clipped.shape)).expect("drawn");
            let fill = at_shape(&|shape| matches!(shape, Shape::Rect(r) if r.fill == pal.raised));
            let words = at_shape(&|shape| matches!(shape, Shape::Text(_)));
            assert!(fill < words, "{what}: every name over the fill");

            // Auto DJ's lamp, on its name's small letters.
            let (line, lamps) = (rig.line_of(DJ_NAV), shot.fills(pal.ok));
            assert_eq!(lamps.len(), usize::from(armed), "{what}: Auto DJ's lamp: {lamps:?}");
            for lamp in lamps {
                let at = pos2(shot.on(line).rect.max.x + 6.0 + 3.0, line.center().y + shot.lamp);
                assert!((lamp.center() - at).length() < 0.01 && lamp.size() == vec2(6.0, 6.0), "{what}: the lamp {lamp:?} for {at:?}");
                assert!(line.contains_rect(lamp), "{what}: on its line");
            }

            let x = 15.5 * cell.x + 0.5;
            assert_eq!(shot.strokes(), [([pos2(x, 2.0 * cell.y), pos2(x, foot)], pal.edge)], "{what}: the hairline, and no other stroke");
        }
    }
}

/// A press anywhere on a room's line reports the act its cells register: at
/// the cells' label, at the line's middle, and at its far right, where the
/// cells' target has ended with the words. So it is with every room shown and
/// as a peer's guest, at the opening size and at the floor. On every other
/// row of the column, a heading's or a blank one, neither face takes a press.
/// Nor does egui's take one past the hairline, or on a cell the registry
/// keeps from the frame. A press counts once, though egui runs the pass
/// again, and a tap is one. Each line is a spot for the dumps, with its act.
/// The lines do not stand in NAV's order, so an act taken from a line's place
/// would open another room.
#[test]
fn a_press_anywhere_on_a_nav_line_opens_its_room_as_the_cells_label_does() {
    let _en = in_locale("en");
    for (peer, w, h, hints) in [(false, 100, 30, false), (false, 100, 24, true), (true, 100, 30, false), (true, 100, 24, true)] {
        let who = if peer { "a guest" } else { "every room" };
        let mut gui = if peer { guest(hints) } else { every_room(hints) };
        draw_cells(&mut gui, cells_at(w, h, CELL));
        let mut rig = Rig::of(&gui, w, h);
        let rooms = rig.rooms();
        let spots: Vec<(egui::Rect, Act)> = rooms.iter().map(|(room, row)| (rig.line(*row), Act::Nav(*room))).collect();
        assert_eq!(rig.settle().shown.spots, spots, "{who}, {w}×{h}: each line and its act");
        for row in 1..rig.bar_top {
            let (line, what) = (rig.line(row), format!("{who}, {w}×{h}, row {row}"));
            let act = rooms.iter().find(|(_, at)| *at == row).map(|(room, _)| Act::Nav(*room));
            // Column 3: a label's first letter, the room up's too.
            for cell in [Position { x: 3, y: row }, rig.cells.under(line.center())] {
                assert_eq!(gui.ui.hit(cell), act, "{what}: the cells at {cell:?}");
            }
            assert_eq!(gui.ui.hit(Position { x: 14, y: row }), None, "{what}: the cells' words end before column 14");
            let (mid, first) = (line.center(), rig.cells.rect(Rect { x: 3, y: row, width: 1, height: 1 }).center());
            for at in [first, mid, pos2(0.0, mid.y), pos2(EDGE - 1.0, mid.y), pos2(mid.x, line.min.y), pos2(mid.x, line.max.y - 1.0)] {
                let want: Vec<(Pos2, Act)> = act.clone().map(|act| (at, act)).into_iter().collect();
                assert_eq!(rig.press(at), want, "{what}: at {at:?}");
            }
        }
    }

    let gui = every_room(false);
    let mut rig = Rig::of(&gui, 100, 30);
    let files = rig.line_of(FILES_NAV);
    for past in [EDGE, EDGE + 2.0, 135.0] {
        assert!(rig.press(pos2(past, files.center().y)).is_empty(), "past the hairline, at {past}");
    }
    let at = files.center();
    let _ = rig.rest(at);
    rig.again = true;
    let shot = rig.pass(vec![button(at, true)]);
    assert_eq!((shot.runs, shot.presses), (2, vec![(at, Act::Nav(FILES_NAV))]), "once, though egui ran the pass again");
    assert!(rig.pass(vec![button(at, false)]).presses.is_empty(), "nothing on the release");
    assert_eq!(rig.pass(vec![button(at, true), button(at, false)]).presses, [(at, Act::Nav(FILES_NAV))], "a tap");

    // A layer of the cells' over the right of the column, then over it all.
    rig.live = vec![rig.part().with_max_x(60.0)];
    let _ = rig.settle();
    let (left, right) = (pos2(30.0, at.y), pos2(90.0, at.y));
    assert_eq!(rig.press(left), [(left, Act::Nav(FILES_NAV))], "the live part of the line");
    assert!(rig.press(right).is_empty(), "not the part under the layer");
    rig.live.clear();
    let _ = rig.settle();
    assert!(rig.press(left).is_empty(), "nothing of it live");
    // Not lit, it still takes a press on its live cells: lit is only its look.
    (rig.live, rig.lit) = (vec![rig.part()], false);
    let _ = rig.settle();
    assert_eq!(rig.press(left), [(left, Act::Nav(FILES_NAV))], "not lit");
}

/// The pointer lights the one room it is on, anywhere on its line: the name
/// in the text colour, its face and its place kept, no fill, the hand. On the
/// room up it shows the hand, for its press, and changes nothing of its look.
/// There is neither on a heading, on a blank row or past the hairline, nor on
/// any line while the frame is not lit (a modal, a popup), nor on a cell the
/// registry keeps from the frame: there the column is drawn at rest. A room
/// up that answered as the others do would lose its mark under the pointer.
#[test]
fn the_pointer_lights_a_room_not_current_with_the_hand_and_never_restyles_the_current_one() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = every_room(false);
    gui.active = ALBUMS_NAV;
    gui.app.dj_server = Some(HOST.into());
    let mut rig = Rig::of(&gui, 100, 30);
    let rest = rig.rest(pos2(400.0, 200.0));
    assert!(!rest.hand());
    for (room, row) in rig.rooms() {
        let line = rig.line(row);
        for x in [0.0, 62.0, EDGE - 1.0] {
            let (shot, what) = (rig.rest(pos2(x, line.center().y)), format!("{:?} at {x}", NAV[room]));
            assert!(shot.hand(), "{what}: the hand");
            if room == ALBUMS_NAV {
                assert!(shot.full.shapes == rest.full.shapes, "{what}: the room up as it was");
                continue;
            }
            let (name, was) = (shot.on(line), rest.on(line));
            assert_eq!((name.ink, &name.font, name.rect), (pal.text, &body(12.5), was.rect), "{what}");
            assert!(shot.beside(line) == rest.beside(line), "{what}: nothing else changed");
        }
    }

    let genres = rig.line_of(GENRES_NAV);
    let off = [rig.line(4).center(), rig.line(5).center(), rig.line(14).center(), pos2(EDGE + 2.0, genres.center().y)];
    for at in off {
        let shot = rig.rest(at);
        assert!(!shot.hand() && shot.full.shapes == rest.full.shapes, "nothing lights at {at:?}");
    }
    let albums = rig.line_of(ALBUMS_NAV);
    rig.lit = false;
    for at in [genres.center(), albums.center()] {
        let shot = rig.rest(at);
        assert!(!shot.hand() && shot.full.shapes == rest.full.shapes, "not lit: nothing at {at:?}");
    }
    rig.lit = true;
    rig.live = vec![rig.part().with_max_x(60.0)];
    for (x, lights) in [(30.0, true), (90.0, false)] {
        for line in [genres, albums] {
            let shot = rig.rest(pos2(x, line.center().y));
            let changed = lights && line == genres;
            assert_eq!((shot.hand(), shot.full.shapes != rest.full.shapes), (lights, changed), "live to 60, at {x}");
        }
    }
}

/// In every language, each room's name at rest and as the room up, and each
/// heading, stands whole in its line, or is cut with an ellipsis where the
/// face in use is too wide for it; each ends at least 8 points before the
/// hairline, Auto DJ's lamp with its name. Polish's sonic room is cut in
/// every face (R5). The cells run a name they have no room for on under their
/// rule into the room's columns.
#[test]
fn every_language_stands_whole_or_cut_inside_the_nav_column() {
    let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let pal = Pal::now();
    let mut gui = every_room(false);
    gui.app.dj_server = Some(HOST.into());
    let mut rig = Rig::of(&gui, 100, 30);
    for up in 0..NAV.len() {
        gui.active = up;
        rig.lines = nav::lines(&gui, rig.cells.grid);
        let shot = rig.settle();
        for line in &rig.lines.lines {
            // Its words as drawn, how wide they are whole, and their room.
            let (row, words, whole, room) = match line {
                Line::Heading { row, words } => (*row, words.to_uppercase(), rig.measure(|ui| studio::small_caps_width(ui, words)), 108.0),
                Line::Room { row, label, current, armed, .. } => {
                    let font = if *current { strong(12.5) } else { body(12.5) };
                    (*row, label.clone(), rig.width(label, font), if *armed { 84.0 } else { 96.0 })
                }
            };
            let drawn = shot.on(rig.line(row));
            let what = format!("{locale}, {up} up: {words}, {whole} wide in {room}");
            assert_eq!(drawn.text, words, "{what}");
            // egui lets words half a point wider than their room stand whole.
            let cut = drawn.galley.elided;
            assert!(if whole <= room { !cut } else { cut || whole <= room + 1.0 }, "{what}: cut {cut}");
            let letters = drawn.drawn();
            if cut {
                assert!(letters.ends_with('…') && letters.chars().count() > 2, "{what}: cut with an ellipsis: {letters:?}");
            } else {
                assert_eq!(letters, words, "{what}: whole");
            }
            assert!(drawn.rect.max.x <= EDGE - 8.0 + 1.0, "{what}: ends at {}", drawn.rect.max.x);
            if let Line::Room { index, .. } = line
                && (locale, *index) == ("pl", SONIC_NAV)
            {
                assert!(cut, "{what}: R5's cut");
            }
        }
        let lamps = shot.fills(pal.ok);
        assert_eq!(lamps.len(), 1, "{locale}, {up} up: Auto DJ's lamp");
        assert!(lamps[0].max.x <= EDGE - 8.0 + 1.0, "{locale}, {up} up: the lamp before the hairline: {:?}", lamps[0]);
    }
}

/// Words too long for the column in any face are cut with an ellipsis where
/// their room ends, and use that room: a heading's and a room's 8 points
/// before the hairline, at rest and as the room up, and armed Auto DJ's 12
/// points earlier, for its lamp, which stands whole before the same end. The
/// languages' own words are too short to show each of these cuts in every
/// face.
#[test]
fn words_too_long_for_the_column_are_cut_at_its_end_and_leave_the_lamp_its_room() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let long = "Everything you have ever listened to";
    for up in [ALBUMS_NAV, DJ_NAV, SETTINGS_NAV] {
        let mut gui = every_room(false);
        gui.active = up;
        gui.app.dj_server = Some(HOST.into());
        let mut rig = Rig::of(&gui, 100, 30);
        for line in &mut rig.lines.lines {
            match line {
                Line::Heading { words, .. } => *words = long.into(),
                Line::Room { label, .. } => *label = long.into(),
            }
        }
        let shot = rig.settle();
        for line in &rig.lines.lines {
            let (row, end) = match line {
                Line::Heading { row, .. } => (*row, EDGE - 8.0),
                Line::Room { row, armed, .. } => (*row, EDGE - 8.0 - if *armed { 12.0 } else { 0.0 }),
            };
            let (drawn, what) = (shot.on(rig.line(row)), format!("row {row}, {:?} up", NAV[up]));
            assert!(drawn.galley.elided && drawn.drawn().ends_with('…'), "{what}: cut with an ellipsis: {:?}", drawn.drawn());
            // Cut by whole letters, the widest of them under 14 points.
            let right = drawn.rect.max.x;
            assert!(right <= end + 1.0 && right > end - 14.0, "{what}: ends at {right}, its room at {end}");
        }
        let (name, lamps) = (shot.on(rig.line_of(DJ_NAV)).rect, shot.fills(pal.ok));
        assert_eq!(lamps.len(), 1, "Auto DJ's lamp");
        assert!((lamps[0].min.x - name.max.x - 6.0).abs() < 0.01 && lamps[0].max.x <= EDGE - 8.0 + 1.0, "after its name and before the end: {:?}", lamps[0]);
    }
}

/// The feet of a name's letters stand inside its own line, at every scale,
/// with each room up in turn. A line centred on the middle of a row no taller
/// than itself may stand low, as Segoe UI's does: the last row of the g of
/// "Settings" ran out under the bar, and a marked line's fill covered the
/// feet of the name over it.
#[test]
fn the_feet_of_every_names_letters_stand_inside_its_line() {
    let _en = in_locale("en");
    for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        let mut gui = every_room(false);
        let mut rig = Rig::of(&gui, 100, 30);
        rig.cells.ppp = ppp;
        for (up, room) in NAV.iter().enumerate() {
            gui.active = up;
            rig.lines = nav::lines(&gui, rig.cells.grid);
            let shot = rig.settle();
            for line in &rig.lines.lines {
                let (Line::Heading { row, .. } | Line::Room { row, .. }) = line;
                let (at, drawn) = (rig.line(*row), shot.on(rig.line(*row)));
                assert!(drawn.foot(ppp) <= at.max.y + 0.01, "{ppp}, {room:?} up: {} to {} of {}", drawn.text, drawn.foot(ppp), at.max.y);
            }
        }
    }
}

/// The hairline stands on a whole pixel, within a pixel of the middle of the
/// cells' rule, in a window of any width and at every scale. A fraction of a
/// pixel off, it would blur over two.
#[test]
fn the_hairline_stands_on_a_pixel_in_the_middle_of_the_cells_rule() {
    for ppp in [1.0, 1.25, 1.5, 1.75, 2.0] {
        for width in [800.0, 803.0, 811.2, 1000.0] {
            let points = egui::Rect::from_min_size(Pos2::ZERO, vec2(width, 480.0));
            let cells = Cells { points, grid: Rect::new(0, 0, 100, 30), ppp };
            let at = hairline(cells);
            let px = at * ppp;
            assert!((px - px.round()).abs() < 0.01, "{width} at {ppp}: {at}");
            assert!((at - 15.5 * cells.cell().x).abs() <= 1.0 / ppp + 0.01, "{width} at {ppp}: {at}");
        }
    }
    assert_eq!(hairline(cells_at(100, 30, CELL)), EDGE);
}

/// Nothing panics where the window is squeezed under its grid, or of a cell,
/// or of nothing at all, nor at any scale: each run twice, with a press.
#[test]
fn nothing_panics_squeezed_tiny_or_scaled() {
    let _en = in_locale("en");
    let mut gui = every_room(true);
    gui.app.dj_server = Some(HOST.into());
    let window = |w: f32, h: f32| egui::Rect::from_min_size(Pos2::ZERO, vec2(w, h));
    for (points, grid, ppp) in [
        (window(200.0, 96.0), Rect::new(0, 0, 100, 24), 2.0),
        (window(8.0, 16.0), Rect::new(0, 0, 1, 1), 1.0),
        (window(0.0, 0.0), Rect::new(0, 0, 0, 0), 1.0),
        (window(800.0, 480.0), Rect::new(0, 0, 100, 30), 1.25),
        (window(3200.0, 1920.0), Rect::new(0, 0, 400, 120), 1.0),
    ] {
        let mut rig = Rig::of(&gui, 100, 24);
        rig.cells = Cells { points, grid, ppp };
        rig.live = vec![rig.part()];
        let _ = rig.settle();
        let _ = rig.press(pos2(4.0, 12.0));
    }
}
