//! The queue panel's egui face, headless: the Gui's own queue, windowed by
//! the panel's own step, drawn in a context of its own, styled and timed as
//! the chrome runs it, over the cells the panel has of a window 8 by 16
//! points a cell. What it shows and what a press on it does is held against
//! the panel the cells draw of the same Gui. Every measure is taken from the
//! face in use: the panel is set in the system's UI face, which is not
//! Segoe UI on every machine.

use egui::emath::GuiRounding;
use egui::epaint::{CornerRadius, Shape};
use egui::{Color32, CursorIcon, Event, FontId, FullOutput, Modifiers, PointerButton, RawInput, Stroke, ViewportId, vec2};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

use super::*;
use crate::gui::queue::tests::{gui_with, queued};
use crate::gui::{Gui, List, render};
use crate::kit::theme::th;
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::{DjMark, Focus};

const HOME: &str = "http://host:3000";

/// Every language the player speaks.
const LOCALES: [&str; 10] = ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];

/// The panel's edges at 100 columns of 8 points: its rule, its words' left,
/// the items' right while the queue overflows and while it does not, and
/// where an item's words start.
const RULE: f32 = 528.0;
const LEFT: f32 = 544.0;
const SHORT: f32 = 776.0;
const RIGHT: f32 = 792.0;
const WORDS: f32 = 596.0;

/// The top of the item at slot `k`, rows of 16 points: half a row over the
/// cells' row 4, three rows apart.
fn top(k: usize) -> f32 {
    56.0 + 48.0 * k as f32
}

/// A `w`×`h` grid in a window of 8 by 16 points a cell, as it opens.
fn cells_at(w: u16, h: u16) -> Cells {
    let points = egui::Rect::from_min_size(Pos2::ZERO, vec2(f32::from(w) * 8.0, f32::from(h) * 16.0));
    Cells { points, grid: Rect::new(0, 0, w, h), ppp: 1.0 }
}

/// The panel's part of the frame over `grid`: the last 34 columns, from its
/// rule on, from row 1 to the bar's top.
fn part(gui: &Gui, grid: Rect) -> Rect {
    Rect { x: grid.width - 34, y: 1, width: 34, height: bar::top(grid, gui.footer()) - 1 }
}

/// A track to queue: an artist and an album where it has them, 4:12 long.
fn track(title: &str, artist: Option<&str>, album: Option<&str>) -> Queued {
    let mut item = queued(&format!("music/{title}.mp3"), title, artist, None, 252.0, HOME);
    item.track.metadata.album = album.map(str::to_string);
    item
}

/// `n` tracks queued, "Track 00" on.
fn tracks(n: usize) -> Gui {
    gui_with((0..n).map(|i| track(&format!("Track {i:02}"), Some("Vela"), Some("Cassini"))).collect())
}

/// A cover `side` pixels square.
fn picture(side: u32) -> Art {
    Art::from_rgb(side, side, vec![120; (side * side * 3) as usize]).expect("a picture")
}

/// A frame of the Gui's with the panel in cells, as a terminal of `w`×`h`
/// shows it.
fn in_cells(gui: &mut Gui, w: u16, h: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
    terminal.backend().buffer().clone()
}

/// `n` cells of `buffer`'s row `y` from column `x`.
fn cell_words(buffer: &Buffer, x: u16, y: u16, n: u16) -> String {
    (x..x + n).map(|x| buffer[(x, y)].symbol()).collect()
}

fn moved(at: Pos2) -> Event {
    Event::PointerMoved(at)
}

fn button(at: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::default() }
}

/// A text a pass drew: its words, where, the face and the ink of its first
/// run, where its line's own letters stand on their baseline, whether it was
/// cut, and where its ink fell, stood on a whole pixel as egui paints it.
#[derive(Clone, Debug)]
struct Drawn {
    words: String,
    rect: egui::Rect,
    font: FontId,
    ink: Color32,
    baseline: f32,
    cut: bool,
    inked: egui::Rect,
}

/// What a pass of the face drew, what its last run gave, the presses, the
/// right presses and the plain acts its runs gave between them, as the host
/// adds them, and whether a control came up under the pointer.
struct Shot {
    out: QueueShown,
    presses: Vec<(Pos2, Act)>,
    contexts: Vec<(Pos2, Act)>,
    plain: Vec<Act>,
    fresh: bool,
    full: FullOutput,
}

impl Shot {
    fn texts(&self) -> Vec<Drawn> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) => {
                    let format = &t.galley.job.sections.first()?.format;
                    let row = t.galley.rows.first()?;
                    // A letter of another script stands on its own face's
                    // baseline: the line's is its Latin letters'.
                    let glyphs = &row.row.glyphs;
                    let glyph = glyphs.iter().find(|g| g.chr.is_ascii_alphanumeric()).or(glyphs.first())?;
                    Some(Drawn {
                        words: t.galley.text().to_string(),
                        rect: egui::Rect::from_min_size(t.pos, t.galley.size()),
                        font: format.font_id.clone(),
                        ink: format.color,
                        baseline: t.pos.y + row.pos.y + glyph.pos.y,
                        cut: t.galley.elided,
                        inked: t.galley.mesh_bounds.translate(t.pos.round_to_pixels(t.galley.pixels_per_point).to_vec2()),
                    })
                }
                _ => None,
            })
            .collect()
    }

    fn text(&self, words: &str) -> Drawn {
        let texts = self.texts();
        let drawn: Vec<&str> = texts.iter().map(|d| d.words.as_str()).collect();
        texts.iter().find(|d| d.words == words).cloned().unwrap_or_else(|| panic!("{words:?} drawn: {drawn:?}"))
    }

    fn has(&self, words: &str) -> bool {
        self.texts().iter().any(|d| d.words == words)
    }

    /// The texts of the item at slot `k`, its lengths among them, by the line
    /// they stand on.
    fn lines(&self, k: usize) -> [Vec<Drawn>; 3] {
        let texts = self.texts();
        [0, 1, 2].map(|line| {
            let mid = top(k) + 16.0 * line as f32 + 8.0;
            texts.iter().filter(|d| (d.rect.center().y - mid).abs() < 4.0).cloned().collect()
        })
    }

    /// The rects filled in `color`, with their corners.
    fn fills(&self, color: Color32) -> Vec<(egui::Rect, CornerRadius)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill == color && r.fill_texture_id() == egui::TextureId::default() => Some((r.rect, r.corner_radius)),
                _ => None,
            })
            .collect()
    }

    /// The icons' dots and strokes among the items: where each stands,
    /// whether it is a dot, and its colour.
    fn marks(&self) -> Vec<(Pos2, bool, Color32)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Circle(dot) => Some((dot.center, true, dot.fill)),
                Shape::LineSegment { points, stroke } => Some((points[0] + (points[1] - points[0]) / 2.0, false, stroke.color)),
                _ => None,
            })
            .filter(|(at, ..)| at.x > LEFT && at.y >= top(0))
            .collect()
    }

    /// The icon drawn in `slot`: its dots, its strokes and their one colour.
    fn mark(&self, slot: egui::Rect) -> Option<(usize, usize, Color32)> {
        let marks: Vec<_> = self.marks().into_iter().filter(|(at, ..)| slot.contains(*at)).collect();
        let (_, _, ink) = *marks.first()?;
        assert!(marks.iter().all(|(_, _, color)| *color == ink), "one colour in {slot:?}: {marks:?}");
        let dots = marks.iter().filter(|(_, dot, _)| *dot).count();
        Some((dots, marks.len() - dots, ink))
    }

    /// The boxes stroked with `stroke`.
    fn outlined(&self, stroke: Stroke) -> Vec<egui::Rect> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.stroke == stroke => Some(r.rect),
                _ => None,
            })
            .collect()
    }

    /// The pictures drawn, with their corners and their textures.
    fn pictures(&self) -> Vec<(egui::Rect, CornerRadius, egui::TextureId)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => Some((r.rect, r.corner_radius, r.fill_texture_id())),
                _ => None,
            })
            .collect()
    }

    /// The lines stroked in `color`, by their ends.
    fn strokes(&self, color: Color32) -> Vec<[Pos2; 2]> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, stroke } if stroke.color == color => Some(*points),
                _ => None,
            })
            .collect()
    }

    /// Whether the pass asked for the hand.
    fn hand(&self) -> bool {
        self.full.platform_output.cursor_icon == CursorIcon::PointingHand
    }
}

/// Passes of the face over one context, a tenth of a second apart, each
/// over the panel's part of a frame of the Gui's, all of it live and lit
/// unless a test says otherwise.
struct Rig {
    ctx: egui::Context,
    /// A context in the same faces, for a test to measure in: a pass of the
    /// face's own would lose what its last one laid out.
    ruler: egui::Context,
    cells: Cells,
    /// The panel's live cells, in points, where a test leaves it only some.
    live: Option<Vec<egui::Rect>>,
    lit: bool,
    since_key: Option<Duration>,
    time: f64,
    /// egui runs the next pass twice.
    again: bool,
}

impl Rig {
    fn new(w: u16, h: u16) -> Rig {
        let context = || {
            let ctx = egui::Context::default();
            crate::gui::window::panel::fonts_for_titles(&ctx);
            ctx
        };
        Rig { ctx: context(), ruler: context(), cells: cells_at(w, h), live: None, lit: true, since_key: None, time: 0.0, again: false }
    }

    /// The next pass, with `events`, over the frame the Gui draws now: the
    /// panel's own step (`queue::frame`) taken once, as the host takes it.
    fn pass(&mut self, gui: &mut Gui, events: Vec<Event>) -> Shot {
        let (cells, grid) = (self.cells, self.cells.grid);
        (gui.last_width, gui.last_height) = (grid.width, grid.height);
        let fit = super::super::fit(gui);
        let window = super::super::frame(gui, fit);
        let gui = &*gui;
        let view = QueueView {
            items: &gui.app.queue.items,
            art: &gui.app.art,
            window,
            fit,
            current: gui.app.queue.current,
            dragging: gui.actions.drag,
            empty: window.is_none().then(|| dj::empty_queue(gui)),
        };
        self.time += 0.1;
        let part = part(gui, grid);
        let rect = cells.rect(part);
        let pal = Pal::now();
        let (lit, since_key, again) = (self.lit, self.since_key, std::mem::take(&mut self.again));
        let live = self.live.clone().unwrap_or_else(|| vec![rect]);
        let (mut presses, mut contexts, mut plain, mut last, mut runs) = (Vec::new(), Vec::new(), Vec::new(), None, 0);
        let mut fresh = false;
        let mut full = self.ctx.run_ui(input(cells, self.time, events), |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            let builder = egui::UiBuilder::new().id_salt("library-queue").max_rect(rect).layout(egui::Layout::top_down(Align::Min));
            let mut part_ui = ui.new_child(builder);
            part_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            let _ = studio::begin(&part_ui);
            let gate = Gate::of(&part_ui, &live, lit);
            let cx = QueueCx { cells, part, gate: &gate, since_key, pal: &pal };
            let out = show(&part_ui, &view, &cx);
            presses.extend(out.press.clone());
            contexts.extend(out.context.clone());
            plain.extend(out.plain.clone());
            (last, fresh) = (Some(out), gate.fresh());
            runs += 1;
            if again && runs == 1 {
                ui.ctx().request_discard("a second run");
            }
        });
        assert_eq!(runs, if again { 2 } else { 1 }, "egui ran the pass as often as asked");
        full.textures_delta.clear();
        Shot { out: last.expect("a run"), presses, contexts, plain, fresh, full }
    }

    /// The pointer brought to `at`, and the pass after, which hovers what
    /// the move's pass laid out.
    fn rest(&mut self, gui: &mut Gui, at: Pos2) -> Shot {
        let _ = self.pass(gui, vec![moved(at)]);
        self.pass(gui, Vec::new())
    }

    /// The pointer brought to `at` and a press there, then its release: the
    /// press's pass.
    fn press(&mut self, gui: &mut Gui, at: Pos2) -> Shot {
        let _ = self.rest(gui, at);
        let shot = self.pass(gui, vec![button(at, PointerButton::Primary, true)]);
        let _ = self.pass(gui, vec![button(at, PointerButton::Primary, false)]);
        shot
    }

    /// What `read` says in the rig's faces.
    fn measure<R>(&self, read: impl Fn(&Ui) -> R) -> R {
        let mut read_off = None;
        let mut full = self.ruler.run_ui(input(self.cells, 0.0, Vec::new()), |ui| read_off = Some(read(ui)));
        full.textures_delta.clear();
        read_off.expect("a run")
    }

    /// How wide `s` lays out in `font`.
    fn width(&self, s: &str, font: FontId) -> f32 {
        self.measure(|ui| studio::width_of(ui, s, font.clone()))
    }

    /// Where a line of the UI face `size` points stands on its baseline with
    /// its capitals centred on `mid`, on an item's 16-point line, as an
    /// item's lines stand.
    fn capitals(&self, mid: f32, size: f32) -> f32 {
        let line = Rangef::new(mid - 8.0, mid + 8.0);
        self.measure(|ui| studio::caps_mid(ui, line, &body(size)) + studio::centred_baseline(ui, size))
    }

    /// The baseline of the room's line one beside the head: 13-point words
    /// by their capitals on the head's band, 28 to 48, as Files stands them.
    fn room_line_one(&self) -> f32 {
        let band = Rangef::new(28.0, 48.0);
        self.measure(|ui| studio::caps_mid(ui, band, &body(13.0)) + studio::centred_baseline(ui, 13.0))
    }
}

/// A pass's input over `cells`, at their pixels a point.
fn input(cells: Cells, time: f64, events: Vec<Event>) -> RawInput {
    let mut input = RawInput { screen_rect: Some(cells.points), time: Some(time), events, ..Default::default() };
    input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(cells.ppp);
    input
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Where a cell's edge falls at `cells`' scale.
fn edge(cells: Cells, x: u16, y: u16) -> Pos2 {
    cells.rect(Rect { x, y, width: 1, height: 1 }).min
}

/// As many items stand as the cells set rows, the same tracks in the same
/// order, at every height from the floor's 24 rows to 60, with the tips row
/// and without it. Each is the cells' three rows tall, from half a row over
/// the cells' own, and the last ends over the bar; its box runs from the
/// panel's left to the items' right, on the cells' edges at every scale and
/// in a window whose cells are not 8 by 16 points. With a count of its own
/// the face would show other items than the keys page by, or run one under
/// the bar.
#[test]
fn items_stand_from_the_rule_as_many_as_the_cells_rows_at_every_height() {
    let _en = in_locale("en");
    let mut gui = tracks(40);
    let mut rig = Rig::new(100, 30);
    let on = rig.capitals(8.0, 13.0);
    for hints in [false, true] {
        gui.config.gui.key_hints = hints;
        for h in 24..=60 {
            rig.cells = cells_at(100, h);
            let shot = rig.pass(&mut gui, Vec::new());
            let titles: Vec<Drawn> = shot.texts().into_iter().filter(|d| d.words.starts_with("Track ")).collect();
            let cells = in_cells(&mut gui, 100, h);
            let bar_top = bar::top(Rect::new(0, 0, 100, h), hints);
            let rows: Vec<String> = (0..(bar_top - 4) / 3).map(|k| cell_words(&cells, 75, 4 + 3 * k, 8)).collect();
            assert!(rows.iter().all(|row| row.starts_with("Track ")), "{h} rows, hints {hints}: the cells' own: {rows:?}");
            assert_eq!(titles.iter().map(|d| d.words.clone()).collect::<Vec<_>>(), rows, "{h} rows, hints {hints}");
            for (k, title) in titles.iter().enumerate() {
                assert!(near(title.baseline, top(k) + on), "{h} rows: item {k}'s title on {}: {:?}", title.baseline, title.rect);
            }
            let foot = top(titles.len() - 1) + 48.0;
            assert!(foot <= f32::from(bar_top) * 16.0, "{h} rows, hints {hints}: the last item's foot {foot} over the bar");
            let covers = shot.outlined(Stroke::new(1.0, Pal::now().edge_strong));
            assert_eq!(covers.len(), titles.len(), "{h} rows: a cover's slot an item");
        }
    }

    // On the cells' edges: at 125 and 200 %, and where a cell is not 8 by 16.
    gui.config.gui.key_hints = false;
    for (points, ppp) in [(vec2(800.0, 480.0), 1.0), (vec2(800.0, 480.0), 1.25), (vec2(800.0, 480.0), 2.0), (vec2(843.0, 511.0), 1.0)] {
        let cells = Cells { points: egui::Rect::from_min_size(Pos2::ZERO, points), ppp, ..cells_at(100, 30) };
        let at = geom(cells, part(&gui, cells.grid), Some(Window { first: 0, visible: 7, selected: None }), 40, 7);
        for k in 0..7 {
            let (from, to) = (edge(cells, 68, 3 + 3 * k), edge(cells, 99, 6 + 3 * k));
            let want = egui::Rect::from_min_max(pos2(from.x, from.y + 8.0), pos2(to.x - 16.0, to.y + 8.0));
            assert_eq!(item_box(cells, &at, usize::from(k)), want, "{points:?} at {ppp}: item {k}");
        }
        assert_eq!((at.rule_x, at.panel.min.x, at.panel.max.x), (edge(cells, 66, 0).x, edge(cells, 68, 0).x, edge(cells, 99, 0).x));
        assert_eq!((at.panel.max.y, at.head_rule_y), (edge(cells, 0, 25).y, edge(cells, 0, 3).y + 4.0));
        let foot = edge(cells, 0, 24).y + 8.0;
        assert_eq!(at.track, Some(egui::Rect::from_min_max(pos2(at.panel.max.x - 6.0, edge(cells, 0, 3).y + 8.0), pos2(at.panel.max.x, foot))));
    }
}

/// The queue's `count` tracks and how long they all play, as the head words
/// them in the language up, and the head's words without the length.
fn head_words(count: usize, total: &str) -> (String, String) {
    let words = if count == 1 { t!("gui.queue.one").to_string() } else { t!("gui.queue.many", n = count).to_string() };
    (format!("{words} · {total}"), words)
}

/// The head in every language. With nothing queued it is the title alone,
/// over the empty panel's label, with nothing to press. With a queue `clear` stands 12 points after the
/// title as it measures, dim, its target as wide as its word, and a press on
/// it clears; under the pointer its word is in the text colour, with the
/// hand, and after the dwell its tooltip hangs under it. The count ends at
/// the panel's right and gives way to `clear` in points: the length goes
/// where the two would come within 16 points, then the count, so nothing of
/// it is ever nearer, at any width of the panel. `clear` and the count stand
/// on one baseline, the one the room's line one has beside them (13-point
/// words by their capitals on the head's band), and the title is centred
/// where `clear` is. The cells give way in the same order, measured in
/// cells, a blank column from `clear` (multi-server.md clause 34). On the
/// band's middle the head stood off the room's line one, as far as a point
/// and a half, under or over it by the face.
#[test]
fn the_head_counts_and_offers_clear_only_with_a_queue_and_the_count_gives_way() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    let pal = Pal::now();
    let (title, clear) = (t!("gui.queue.title").to_uppercase(), t!("gui.queue.clear").to_string());
    let mut rig = Rig::new(100, 30);

    let mut gui = gui_with(Vec::new());
    let shot = rig.press(&mut gui, pos2(LEFT + 60.0, 38.0));
    let alone: Vec<String> = shot.texts().into_iter().map(|d| d.words).collect();
    assert_eq!(alone, [title.clone(), t!("gui.queue.empty").to_string()], "{locale}: nothing queued");
    assert!(shot.out.press.is_none() && shot.out.spots.is_empty() && !shot.hand(), "{locale}: nor anything to press");
    let hairlines = shot.strokes(pal.edge);
    assert!(hairlines.contains(&[pos2(LEFT, 52.5), pos2(RIGHT, 52.5)]), "{locale}: the rule under the head: {hairlines:?}");
    assert!(hairlines.contains(&[pos2(RULE + 0.5, 32.0), pos2(RULE + 0.5, 400.0)]), "{locale}: the rule down its side: {hairlines:?}");

    // Twelve tracks, 58:40 of them.
    let mut gui = tracks(12);
    for (item, length) in gui.app.queue.items.iter_mut().zip([293.0; 11].into_iter().chain([297.0])) {
        item.track.metadata.duration = Some(length);
    }
    let shot = rig.pass(&mut gui, Vec::new());
    let (head, words) = (shot.text(&title), shot.text(&clear));
    let on = rig.room_line_one();
    // Where `clear`'s line stands on its baseline: its Latin letters', or
    // in a word with none, where the kit stands a line of the UI face
    // centred as it is (egui stands a kana or a hanzi on its own face's
    // baseline, higher).
    let centred = rig.measure(|ui| studio::centred_baseline(ui, 12.5));
    let line_of = |d: &Drawn| if d.words.chars().any(|c| c.is_ascii_alphanumeric()) { d.baseline } else { d.rect.center().y + centred };
    assert_eq!((head.font.clone(), head.ink), (strong(studio::LABEL_SIZE), pal.dim), "{locale}: the title in small capitals");
    assert!(near(head.rect.min.x, LEFT), "{locale}: at the panel's left: {:?}", head.rect);
    let with_clear = near(head.rect.center().y, words.rect.center().y);
    assert!(with_clear, "{locale}: centred where clear is: {:?} and {:?}", head.rect, words.rect);
    assert_eq!((words.font.clone(), words.ink), (body(12.5), pal.dim), "{locale}: clear");
    assert!(near(line_of(&words), on), "{locale}: clear on the room's line one's baseline, {on}: {:?}", words);
    let target = egui::Rect::from_min_size(pos2(head.rect.max.x + 12.0, 28.0), vec2(rig.width(&clear, body(12.5)), 20.0));
    assert!(near(words.rect.min.x, target.min.x), "{locale}: 12 points after the title as it measures");
    let spots: Vec<_> = shot.out.spots.iter().filter(|(_, act)| *act == Act::QueueClear).map(|(rect, _)| *rect).collect();
    assert_eq!(spots.len(), 1, "{locale}: {spots:?}");
    assert!(near(spots[0].min.x, target.min.x) && near(spots[0].max.x, target.max.x) && near(spots[0].min.y, 28.0) && near(spots[0].height(), 20.0), "{locale}: its target: {:?}", spots[0]);

    let shot = rig.press(&mut gui, target.center());
    assert_eq!(shot.out.press, Some((target.center(), Act::QueueClear)), "{locale}: a press on it");
    let shot = rig.rest(&mut gui, target.center());
    assert!(shot.hand() && shot.text(&clear).ink == pal.text, "{locale}: under the pointer");
    rig.time += crate::kit::TIP_DELAY.as_secs_f64();
    let shot = rig.pass(&mut gui, Vec::new());
    let tip = shot.out.tip.expect("its tooltip after the dwell");
    assert!(near(tip.min.y, 48.0 + studio::TIP_UNDER) && shot.has(&t!("gui.queue.clear_tip")), "{locale}: under it: {tip:?}");
    rig.since_key = Some(Duration::from_millis(100));
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.out.tip.is_none() && shot.out.wake.is_some_and(|wake| wake <= Duration::from_millis(400)), "{locale}: hidden in the dwell after a key");
    rig.since_key = None;
    let shot = rig.rest(&mut gui, pos2(target.min.x - 4.0, 38.0));
    assert!(!shot.hand() && shot.text(&clear).ink == pal.dim, "{locale}: beside it, nothing");

    // The panel twice its width, then narrower and narrower, until nothing
    // of the count stands: what does is always the most that keeps 16 points
    // off `clear`.
    let (timed, count) = head_words(12, "58:40");
    let widths = [&timed, &count].map(|words| rig.measure(|ui| studio::runs_width(ui, &studio::figured(words, &[], body(12.5), mono(12.0), pal.dim))));
    let mut seen: Vec<Option<&str>> = Vec::new();
    for w in (100..=1600).rev().step_by(20) {
        rig.cells.points = egui::Rect::from_min_size(Pos2::ZERO, vec2(w as f32, 480.0));
        let panel = geom(rig.cells, part(&gui, rig.cells.grid), None, 12, 7).panel;
        let shot = rig.pass(&mut gui, vec![Event::PointerGone]);
        let room = panel.max.x - 16.0 - shot.text(&title).rect.max.x - 12.0 - rig.width(&clear, body(12.5));
        let stands = [&timed, &count].into_iter().find(|words| shot.has(words)).map(String::as_str);
        let fits = [&timed, &count].into_iter().zip(widths).find(|(_, width)| *width <= room).map(|(words, _)| words.as_str());
        assert_eq!(stands, fits, "{locale}, {w} wide: {room} points for {widths:?}");
        if let Some(words) = stands {
            let (drawn, clear) = (shot.text(words), shot.text(&clear));
            assert!(near(drawn.rect.max.x, panel.max.x) && !drawn.cut, "{locale}, {w} wide: whole, to the panel's right");
            assert!(drawn.rect.min.x >= clear.rect.max.x + 16.0 - 0.01, "{locale}, {w} wide: off clear");
            let one = near(drawn.baseline, on) && near(line_of(&clear), on);
            assert!(one, "{locale}, {w} wide: with clear on the room's line one's baseline, {on}: {} and {:?}", drawn.baseline, clear);
            assert_eq!((drawn.font, drawn.ink), (mono(12.0), pal.dim), "{locale}: its figures in the monospace");
        }
        if seen.last() != Some(&stands) {
            seen.push(stands);
        }
    }
    assert_eq!(seen, [Some(timed.as_str()), Some(count.as_str()), None], "{locale}: the length gives way first, then the count");

    // One track, and a queue whose lengths nobody knows.
    rig.cells = cells_at(100, 30);
    let mut gui = tracks(1);
    let (timed, one) = head_words(1, "4:12");
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.has(&timed) || shot.has(&one), "{locale}: {timed:?} or {one:?}");
    gui.app.queue.items[0].track.metadata.duration = None;
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.has(&one) && !shot.texts().iter().any(|d| d.words.contains('·')), "{locale}: no length known, none told");
}

/// With nothing queued the panel says so where its first item would begin,
/// and while the DJ is armed hangs the DJ's openers under that: each one's
/// press and spot are the panel's, and the Recently played chip's box is
/// handed back for its list. From the panel's own top the label would stand
/// on the head's rule. With a song queued nothing of it is left.
#[test]
fn an_empty_queue_says_so_where_its_first_item_would_begin_and_hands_its_chip_back() {
    let _en = in_locale("en");
    let mut gui = gui_with(Vec::new());
    let mut rig = Rig::new(100, 30);
    let label = t!("gui.queue.empty").to_string();
    let on = rig.capitals(top(0) + 8.0, 13.0);
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(near(shot.text(&label).baseline, on), "on the first item's first line, {on}: {:?}", shot.text(&label));
    assert!(shot.out.spots.is_empty() && shot.out.recent_chip.is_none(), "the DJ off");

    gui.app.dj_server = Some(HOME.into());
    gui.app.dj_recent = Some((HOME.into(), Some(vec![track("Manor", None, None).track])));
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(near(shot.text(&label).baseline, on), "the label where it was");
    let spots = shot.out.spots.clone();
    let panel = egui::Rect::from_min_max(pos2(LEFT, top(0)), pos2(RIGHT, 400.0));
    assert!(spots.iter().all(|(rect, _)| panel.contains_rect(*rect)), "each in the panel: {spots:?}");
    assert_eq!(spots.iter().map(|(_, act)| act.clone()).collect::<Vec<_>>(), [Act::DjSurprise, Act::DjPick, Act::DjRecentOpen]);
    assert_eq!(shot.out.recent_chip, Some(spots[2].0), "the chip's box, for its list");
    for (rect, act) in spots {
        let shot = rig.press(&mut gui, rect.center());
        assert_eq!(shot.presses, [(rect.center(), act.clone())], "{act:?}");
        assert!(shot.contexts.is_empty() && shot.plain.is_empty(), "{act:?}: no more than the press");
    }

    gui.app.queue.items.push(track("Night Drive", Some("Moon Parade"), None));
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(!shot.has(&label) && shot.out.recent_chip.is_none(), "a song queued");
    assert!(shot.out.spots.iter().all(|(_, act)| !matches!(act, Act::DjSurprise | Act::DjPick | Act::DjRecentOpen)), "its openers gone: {:?}", shot.out.spots);
}

/// An item wears its cover at the canvas's 40 points and its words on three
/// lines, their capitals on each line's middle, at their places, in their
/// faces and tones: the title, the artist under it, the album under that, and
/// the length at the right of the last line, on the album's baseline in the
/// monospace. A missing artist lets the
/// album rise and a missing album leaves the length alone on its line; a
/// track with no title goes by its file, and one with no length shows none.
/// The cover's texture is the picture fitted to the slot; an item whose
/// cover is not decoded, or that has none, has the empty slot's hairline.
/// Words too long are cut with an ellipsis, the last line's short of the
/// length, or of the remove where that is the wider.
#[test]
fn an_item_wears_its_cover_title_artist_album_and_length_with_the_rise() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(100, 30);
    let with_art = |mut item: Queued, file: &str| {
        item.track.metadata.album_art = Some(file.to_string());
        item
    };
    let mut plain = track("", Some(""), Some(""));
    plain.track.filepath = "music/plain.flac".into();
    plain.track.metadata.duration = None;
    let mut gui = gui_with(vec![
        with_art(track("Night Drive", Some("Moon Parade"), Some("Late Shift")), "aa.jpeg"),
        with_art(track("Aurora", None, Some("Orbital")), "bb.jpeg"),
        track("Lattice", Some("Tessellate"), None),
        plain,
    ]);
    gui.app.art.insert("aa.jpeg".into(), Some(picture(128)));
    gui.app.art.insert("bb.jpeg".into(), None);
    let shot = rig.pass(&mut gui, Vec::new());
    let (title, sub) = ((body(13.0), pal.text), (body(12.5), pal.dim));
    for (k, words) in [
        [Some("Night Drive"), Some("Moon Parade"), Some("Late Shift")],
        [Some("Aurora"), Some("Orbital"), None],
        [Some("Lattice"), Some("Tessellate"), None],
        [Some("plain.flac"), None, None],
    ]
    .into_iter()
    .enumerate()
    {
        let lines = shot.lines(k);
        for (line, words) in words.into_iter().enumerate() {
            let drawn: Vec<&Drawn> = lines[line].iter().filter(|d| d.font.family == egui::FontFamily::Proportional).collect();
            assert_eq!(drawn.iter().map(|d| d.words.as_str()).collect::<Vec<_>>(), words.into_iter().collect::<Vec<_>>(), "item {k}, line {line}");
            let Some(drawn) = drawn.first() else { continue };
            let size = if line == 0 { 13.0 } else { 12.5 };
            assert_eq!((drawn.font.clone(), drawn.ink), if line == 0 { title.clone() } else { sub.clone() }, "item {k}, line {line}");
            assert!(near(drawn.rect.min.x, WORDS) && !drawn.cut, "item {k}, line {line}: {:?}", drawn.rect);
            assert!(near(drawn.baseline, rig.capitals(top(k) + 16.0 * line as f32 + 8.0, size)), "item {k}, line {line}: {}", drawn.baseline);
        }
        let lengths: Vec<&Drawn> = lines[2].iter().filter(|d| d.font == mono(12.0)).collect();
        assert_eq!(lengths.len(), usize::from(k < 3), "item {k}'s length on its last line");
        for length in lengths {
            assert_eq!((length.words.as_str(), length.ink), ("4:12", pal.dim));
            assert!(near(length.rect.max.x, RIGHT), "item {k}: no thumb, so at the panel's right: {:?}", length.rect);
            assert!(near(length.baseline, rig.capitals(top(k) + 40.0, 12.5)), "item {k}: on the line's baseline: {}", length.baseline);
        }
    }

    let slot = |k: usize| egui::Rect::from_min_size(pos2(LEFT + 4.0, top(k) + 4.0), vec2(40.0, 40.0));
    let pictures = shot.pictures();
    assert_eq!(pictures.iter().map(|(at, corners, _)| (*at, *corners)).collect::<Vec<_>>(), [(slot(0), CornerRadius::same(3))]);
    let texture = rig.ctx.tex_manager().read().meta(pictures[0].2).map(|meta| meta.size);
    assert_eq!(texture, Some([64, 64]), "128 pixels halved once for 40");
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.edge_strong)), [slot(1), slot(2), slot(3)], "asked for, and none to ask for");

    // Too long for the panel, in a queue that overflows.
    let long = "Words that run on far past the room any panel of any width in any face has for them";
    for (length, what) in [(Some(252.0), "a length"), (Some(5_999_940.0), "a long one"), (None, "none, but the remove's place")] {
        let mut gui = tracks(12);
        gui.app.queue.items[0] = track(long, Some(long), Some(long));
        gui.app.queue.items[0].track.metadata.duration = length;
        let shot = rig.pass(&mut gui, Vec::new());
        let time = length.map(bar::fmt_time).unwrap_or_default();
        let wide = rig.width(&time, mono(12.0));
        assert_eq!(wide > 20.0, length.is_some(), "{what}: {time:?} is {wide} wide");
        let tail = wide.max(20.0) + 8.0;
        for (line, end) in [SHORT, SHORT, SHORT - tail].into_iter().enumerate() {
            let drawn = shot.lines(0)[line].iter().find(|d| d.words == long).cloned().expect("the line's words");
            assert!(drawn.cut && drawn.rect.max.x <= end + 0.01, "{what}, line {line}: cut by {end}: {:?}", drawn.rect);
            let first = rig.width("W", drawn.font.clone());
            assert!(drawn.rect.max.x > end - 3.0 * first, "{what}, line {line}: and not before: {:?}", drawn.rect);
        }
        if let Some(length) = length.map(bar::fmt_time) {
            assert!(near(shot.text(&length).rect.max.x, SHORT), "{what}: the length ends with the items");
        }
    }
}

/// The playing item is told as the cells tell it, by colour and weight: its
/// title in the ok green and the semibold, the line under it in the green
/// alone, whichever of the artist and the album that is, its last line dim;
/// the other items stay as they were. A pick of the DJ's wears its badge
/// before the title, ≈ for a sonic one and ∞ for a classic one, dim on the
/// playing item too, its title 4 points after it.
#[test]
fn the_playing_item_is_ok_and_semibold_and_a_dj_pick_wears_its_badge() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(100, 30);
    let pick = |mut item: Queued, sonic: bool| {
        item.dj = Some(DjMark { sonic });
        item
    };
    let mut gui = gui_with(vec![
        track("Night Drive", Some("Moon Parade"), Some("Late Shift")),
        track("Aurora", None, Some("Orbital")),
        pick(track("Perihelion", Some("Perihelion Brass"), Some("Brass Orbit")), false),
        pick(track("Lattice", Some("Tessellate"), None), true),
    ]);
    for playing in [None, Some(0), Some(1), Some(2), Some(3)] {
        gui.app.queue.current = playing;
        let shot = rig.pass(&mut gui, Vec::new());
        let cells = in_cells(&mut gui, 100, 30);
        for (k, item) in gui.app.queue.items.iter().enumerate() {
            let lines = shot.lines(k);
            let badge = item.dj.map(|mark| if mark.sonic { "≈" } else { "∞" });
            let mut from = WORDS;
            if let Some(badge) = badge {
                let drawn = lines[0].iter().find(|d| d.words == badge).expect("its badge");
                assert_eq!((drawn.font.clone(), drawn.ink), (body(13.0), pal.dim), "{badge}, playing {playing:?}");
                assert!(near(drawn.rect.min.x, WORDS), "where the words start: {:?}", drawn.rect);
                from = drawn.rect.max.x + 4.0;
            }
            assert_eq!(lines[0].len(), 1 + usize::from(badge.is_some()), "a title, and a pick's badge: {:?}", lines[0]);
            let title = lines[0].iter().find(|d| d.words == item.title_or_file()).expect("its title");
            assert!(near(title.rect.min.x, from), "item {k}'s title from {from}: {:?}", title.rect);
            let up = playing == Some(k);
            assert_eq!((title.font.clone(), title.ink), if up { (strong(13.0), pal.ok) } else { (body(13.0), pal.text) }, "item {k}, playing {playing:?}");
            // Against the cells': each line of the same words.
            let y = 4 + 3 * k as u16;
            let shift = if badge.is_some() { 2 } else { 0 };
            let told = |y: u16, x: u16| (buffer_ok(&cells, x, y), cells[(x, y)].modifier.contains(Modifier::BOLD));
            assert_eq!(told(y, 75 + shift), (up, up), "the cells' title, playing {playing:?}");
            assert!(badge.is_none_or(|badge| cells[(75, y)].symbol() == badge), "{badge:?}: the cells' badge");
            for line in [1, 2] {
                let words: Vec<&Drawn> = lines[line].iter().filter(|d| d.font == body(12.5)).collect();
                let in_cells = cell_words(&cells, 75, y + line as u16, 18).trim().to_string();
                assert_eq!(words.iter().map(|d| d.words.as_str()).collect::<Vec<_>>().join(""), in_cells, "item {k}, line {line}");
                for drawn in words {
                    assert_eq!(drawn.ink, if up && line == 1 { pal.ok } else { pal.dim }, "item {k}, line {line}, playing {playing:?}");
                    assert_eq!(told(y + line as u16, 75), (drawn.ink == pal.ok, false), "item {k}, line {line}: as the cells");
                }
            }
        }
    }
}

/// Whether the cells draw a cell's words in the ok green.
fn buffer_ok(buffer: &Buffer, x: u16, y: u16) -> bool {
    buffer[(x, y)].fg == th().ok
}

/// In every language the head's words stand whole, or cut with an ellipsis
/// inside their places, in the face in use: the title from the panel's left,
/// `clear` before the panel's right, each letter's ink inside the head's 20
/// points, the CJK faces' among them. And an item's words tagged in kana,
/// hanzi or hangul, in every script the system has a face for, stand on the
/// UI face's own baseline on each of its lines, as its Latin letters show,
/// at rest, playing and under the pointer, and the length stands on it too;
/// the ink of each line is inside its own 16 points. On its fallback's
/// baseline such a title stood points under the one beside it.
#[test]
fn every_language_lays_the_queue_out_in_its_own_face() {
    use crate::gui::window::panel::tests::where_the_bolds_end;
    let Some(locale) = in_own_process(&LOCALES) else { return };
    let mut rig = Rig::new(100, 30);
    let mut gui = tracks(12);
    let shot = rig.pass(&mut gui, Vec::new());
    let (title, clear) = (t!("gui.queue.title").to_uppercase(), t!("gui.queue.clear").to_string());
    let words = [(shot.text(&title), LEFT, RIGHT), (shot.text(&clear), shot.text(&title).rect.max.x + 12.0, RIGHT)];
    for (drawn, from, to) in &words {
        assert!(near(drawn.rect.min.x, *from) && drawn.rect.max.x <= to + 0.01, "{locale}: {:?} in its place: {:?}", drawn.words, drawn.rect);
        let whole = if drawn.words == title { rig.measure(|ui| studio::small_caps_width(ui, &title)) } else { rig.width(&clear, body(12.5)) };
        assert_eq!(drawn.cut, whole > to - from + 0.01, "{locale}: {:?} whole, or cut where it would not fit", drawn.words);
        let inside = drawn.inked.min.y >= 28.0 && drawn.inked.max.y <= 48.0;
        assert!(inside, "{locale}: {:?} inside the head: {:?}; {}", drawn.words, drawn.inked, where_the_bolds_end());
    }

    // No space in them: egui counts one as missing.
    for script in ["日本語の歌", "中文歌曲", "한국어노래"] {
        if !rig.ruler.fonts_mut(|fonts| fonts.has_glyphs(&body(13.0), script)) {
            continue;
        }
        let words = format!("{script} Vela");
        let mut gui = gui_with(vec![track("Vela", Some("Vela"), Some("Vela")), track(&words, Some(&words), Some(&words))]);
        for (playing, at, what) in [(None, AWAY, "at rest"), (Some(1), AWAY, "playing"), (None, on(1), "under the pointer")] {
            gui.app.queue.current = playing;
            let shot = rig.rest(&mut gui, at);
            for (line, size) in [(0, 13.0), (1, 12.5), (2, 12.5)] {
                let mid = top(1) + 16.0 * line as f32 + 8.0;
                let baseline = rig.capitals(mid, size);
                let drawn = shot.lines(1)[line].iter().find(|d| d.words == words).cloned().expect("the line's words");
                assert!(near(drawn.baseline, baseline), "{locale}: {words:?} {what}, line {line}: on {baseline}: {}", drawn.baseline);
                assert!(drawn.inked.min.y >= mid - 8.0 && drawn.inked.max.y <= mid + 8.0, "{locale}: {words:?} {what}, line {line}: its ink {:?} about {mid}; {}", drawn.inked, where_the_bolds_end());
            }
            let length = shot.lines(1)[2].iter().find(|d| d.words == "4:12").map(|d| d.baseline);
            assert_eq!(length.is_some(), at == AWAY, "{locale}: {what}: the length, or the remove in its place");
            assert!(length.is_none_or(|baseline| near(baseline, rig.capitals(top(1) + 40.0, 12.5))), "{locale}: {what}: the length beside {words:?}: {length:?}");
        }
    }
}

/// The slots of the verbs of the item at slot `k`, as the canvas sets them:
/// the grip's, the sheet's, the remove's.
fn verbs(k: usize) -> [egui::Rect; 3] {
    let at = |x: f32, w: f32, line: f32| egui::Rect::from_min_size(pos2(LEFT + x, top(k) + 16.0 * line), vec2(w, 16.0));
    [at(192.0, 16.0, 0.0), at(212.0, 20.0, 0.0), at(212.0, 20.0, 2.0)]
}

/// The box of the item at slot `k` while the queue overflows.
fn boxed(k: usize) -> egui::Rect {
    egui::Rect::from_min_max(pos2(LEFT, top(k)), pos2(SHORT, top(k) + 48.0))
}

/// A point of the item at slot `k` that is none of its verbs': on its artist.
fn on(k: usize) -> Pos2 {
    pos2(WORDS + 30.0, top(k) + 24.0)
}

/// Nowhere near the panel.
const AWAY: Pos2 = pos2(100.0, 200.0);

/// What the cells' registry works at `at`, the panel drawn in cells with the
/// pointer on `on`: a press there, and a right press.
fn in_registry(rig: &Rig, gui: &mut Gui, at: Pos2, on: Pos2) -> (Option<Act>, Option<Act>) {
    gui.ui.pointer = Some(rig.cells.under(on));
    in_cells(gui, 100, 30);
    gui.ui.pointer = None;
    let cell = rig.cells.under(at);
    (gui.ui.hit(cell), gui.ui.hit_context(cell))
}

/// The item under the pointer is raised, and no other. Its title is in the
/// semibold and ends 16 points before its verbs; the rest of its words stay
/// where they were; the hand shows. At the end of its first line it offers
/// the grip and the sheet's dots, and at the end of its last the remove, in
/// the length's place. Each is dim, and in the text colour while the pointer
/// is on it; the remove is in the danger red then, and only then (ruling 5):
/// red with its whole item, it would warn of a press that plays. The item
/// stays lit under them, or it would blink as the pointer reached for one.
/// After the dwell each hangs its tooltip, in words alone, the last item's
/// over the bar's rows. Nothing of it on a face that does not light, nor on
/// cells that are another's.
#[test]
fn hover_raises_the_item_and_offers_grip_more_and_remove_red_only_under_the_pointer() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let long = "A title that runs on far past the room an item has for its words";
    let mut gui = tracks(12);
    gui.app.queue.items[2] = track(long, Some("Juno Hale"), Some("Haze Atlas"));
    let mut rig = Rig::new(100, 30);
    let rest = rig.rest(&mut gui, AWAY);
    let [grip, more, remove] = verbs(2);
    let raised = |shot: &Shot| shot.fills(pal.raised).into_iter().map(|(rect, _)| rect).collect::<Vec<_>>();
    assert!(raised(&rest).is_empty() && rest.marks().is_empty() && !rest.hand(), "the pointer elsewhere");
    assert!(rest.out.wake.is_none() && rest.out.tip.is_none(), "and no pass owed");

    for (at, over, what) in [
        (pos2(LEFT + 20.0, top(2) + 24.0), None, "its cover"),
        (on(2), None, "its words"),
        (grip.center(), Some(grip), "its grip"),
        (more.center(), Some(more), "its sheet's dots"),
        (remove.center(), Some(remove), "its remove"),
    ] {
        let shot = rig.rest(&mut gui, at);
        assert_eq!(shot.fills(pal.raised), [(boxed(2), CornerRadius::same(3))], "{what}: its item is raised, and no other");
        assert!(shot.hand(), "{what}: the hand");
        let tone = |slot: egui::Rect, lit: Color32| if over == Some(slot) { lit } else { pal.dim };
        let marks = [(grip, 6, 0, tone(grip, pal.text)), (more, 3, 0, tone(more, pal.text)), (remove, 0, 2, tone(remove, pal.danger))];
        assert_eq!(shot.marks().len(), 11, "{what}: the item's own and no other's: {:?}", shot.marks());
        for (slot, dots, strokes, ink) in marks {
            assert_eq!(shot.mark(slot), Some((dots, strokes, ink)), "{what}: in {slot:?}");
        }
        let title = shot.text(long);
        assert_eq!((title.font.clone(), title.ink), (strong(13.0), pal.text), "{what}: its title");
        assert!(title.cut && title.rect.max.x <= grip.min.x - 16.0 + 0.01, "{what}: its title short of the grip: {:?}", title.rect);
        for words in ["Juno Hale", "Haze Atlas"] {
            assert_eq!(shot.text(words).rect, rest.text(words).rect, "{what}: {words} where it was");
        }
        let lengths = |shot: &Shot| shot.texts().iter().filter(|d| d.words == "4:12").map(|d| d.rect.center().y).collect::<Vec<_>>();
        let others: Vec<f32> = lengths(&rest).into_iter().filter(|y| !boxed(2).y_range().contains(*y)).collect();
        assert_eq!((others.len(), lengths(&shot)), (6, others.clone()), "{what}: its own length alone gave its place");
    }

    for (k, v, words) in [(2, 0, t!("gui.queue.grip_tip")), (2, 1, t!("gui.act.more_tip")), (2, 2, t!("gui.queue.remove_tip")), (6, 2, t!("gui.queue.remove_tip"))] {
        let slot = verbs(k)[v];
        let _ = rig.rest(&mut gui, AWAY);
        let shot = rig.rest(&mut gui, slot.center());
        assert!(shot.out.tip.is_none() && !shot.has(&words), "{words}: not in the dwell");
        assert!(shot.out.wake.is_some_and(|wake| !wake.is_zero() && wake <= crate::kit::TIP_DELAY), "{words}: its pass owed when that ends: {:?}", shot.out.wake);
        rig.time += crate::kit::TIP_DELAY.as_secs_f64();
        let shot = rig.pass(&mut gui, Vec::new());
        let tip = shot.out.tip.unwrap_or_else(|| panic!("{words}: after the dwell"));
        assert!(shot.has(&words) && shot.out.wake.is_none(), "{words}: alone, with no key after them");
        assert!(near(tip.min.y, slot.max.y + studio::TIP_UNDER), "{words}: under its verb: {tip:?}");
        assert!((tip.center().x - slot.center().x).abs() <= 1.0 || tip.max.x == 800.0, "{words}: centred, or pulled in at the window's edge: {tip:?}");
        assert_eq!(tip.max.y > 400.0, k == 6, "{words}: the last item's over the bar's rows: {tip:?}");
        assert!(rig.cells.points.contains_rect(tip), "{words}: inside the window: {tip:?}");
    }

    rig.lit = false;
    let shot = rig.rest(&mut gui, remove.center());
    assert!(raised(&shot).is_empty() && shot.marks().is_empty() && !shot.hand(), "a face that does not light");
    rig.lit = true;
    rig.live = Some(vec![egui::Rect::from_min_max(pos2(LEFT, 16.0), pos2(RIGHT, top(2) + 20.0))]);
    let shot = rig.rest(&mut gui, remove.center());
    assert!(raised(&shot).is_empty() && shot.marks().is_empty() && !shot.hand(), "cells that are another's");
    let shot = rig.rest(&mut gui, more.center());
    assert_eq!((raised(&shot), shot.mark(more)), (vec![boxed(2)], Some((3, 0, pal.text))), "and those beside them its own");
}

/// A press does what the cells' registry does at the same place of the same
/// item, with their pointer on it. On an item's cover or any of its lines it
/// plays it; on its verbs it takes hold of it, opens its sheet or removes
/// it; on the head's `clear` it clears. It is reported once, on the press,
/// where it came down, with the item's own index wherever the view is
/// scrolled to. The release reports nothing, nor does a press beside the
/// items. The dumps list each control with that act, a verb over its item.
#[test]
fn a_press_on_an_item_works_what_the_cells_registry_works_there() {
    let _en = in_locale("en");
    let mut gui = tracks(12);
    let mut rig = Rig::new(100, 30);
    for first in [0, 3, 5] {
        gui.queue_view.scroll = first;
        for k in [0, 1, 6] {
            let i = first + k;
            let [grip, more, remove] = verbs(k);
            let line = |line: usize| pos2(WORDS + 30.0, top(k) + 16.0 * line as f32 + 8.0);
            for (at, act) in [
                (line(0), Act::QueueRow(i)),
                (line(1), Act::QueueRow(i)),
                (line(2), Act::QueueRow(i)),
                (pos2(LEFT + 20.0, top(k) + 24.0), Act::QueueRow(i)),
                (grip.center(), Act::QueueGrip(i)),
                (more.center(), Act::QueueMore(i)),
                (remove.center(), Act::QueueRemove(i)),
            ] {
                let shot = rig.press(&mut gui, at);
                assert_eq!(shot.presses, [(at, act.clone())], "view from {first}, slot {k}");
                assert!(shot.contexts.is_empty(), "no right press");
                assert_eq!(in_registry(&rig, &mut gui, at, on(k)).0, Some(act.clone()), "view from {first}, slot {k}: the cells");
                let listed = shot.out.spots.iter().rev().find(|(rect, _)| rect.contains(at)).map(|(_, act)| act.clone());
                assert_eq!(listed, Some(act), "view from {first}, slot {k}: the dumps");
            }
        }
    }
    let clear = rig.pass(&mut gui, Vec::new()).text("clear").rect.center();
    assert_eq!(rig.press(&mut gui, clear).presses, [(clear, Act::QueueClear)]);
    assert_eq!(in_registry(&rig, &mut gui, clear, clear).0, Some(Act::QueueClear), "the cells' clear");
    for (at, what) in [(pos2(780.0, 200.0), "beside the items"), (pos2(700.0, 52.0), "the head's rule"), (pos2(536.0, 200.0), "before the panel"), (pos2(700.0, 396.0), "under the last item")] {
        assert!(rig.press(&mut gui, at).presses.is_empty(), "{what}");
    }

    // Held, then let go: no more than the press.
    let at = on(2);
    let _ = rig.rest(&mut gui, at);
    rig.again = true;
    assert_eq!(rig.pass(&mut gui, vec![button(at, PointerButton::Primary, true)]).presses.len(), 1, "once, though egui ran the pass again");
    assert!(rig.pass(&mut gui, Vec::new()).presses.is_empty(), "held");
    assert!(rig.pass(&mut gui, vec![button(at, PointerButton::Primary, false)]).presses.is_empty(), "let go");
}

/// A press belongs to the control that stood where it came down. A tap that
/// brings the pointer with it, where a verb would come up, is the item's, as
/// in the cells, whose registry has no verb until a frame drew one. Once the
/// verbs are up a press on one is the verb's, even where the pointer slipped
/// off it, or off the item, before the pass ended. Held on it, the item
/// stays lit under its verb, and no other lights. While a button is down
/// egui hovers the pressed verb alone: an item lit only where egui says the
/// pointer is on it would drop its verbs in the very pass that presses one,
/// and the press would be nobody's.
#[test]
fn a_press_is_the_items_until_its_verbs_have_come_up_and_then_theirs() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = tracks(12);
    let mut rig = Rig::new(100, 30);
    let [grip, _, remove] = verbs(3);
    let down = |at: Pos2| button(at, PointerButton::Primary, true);
    let up = |at: Pos2| button(at, PointerButton::Primary, false);

    let _ = rig.rest(&mut gui, AWAY);
    let at = remove.center();
    let shot = rig.pass(&mut gui, vec![moved(at), down(at), up(at)]);
    assert_eq!(shot.presses, [(at, Act::QueueRow(3))], "a tap where the remove would come up");
    assert_eq!(in_registry(&rig, &mut gui, at, AWAY).0, Some(Act::QueueRow(3)), "as in the cells");

    let off = pos2(remove.min.x - 4.0, at.y);
    for (to, what) in [(at, "where it came down"), (off, "slipped onto the item"), (on(5), "slipped onto another item"), (AWAY, "slipped off the panel")] {
        for tap in [false, true] {
            let _ = rig.rest(&mut gui, at);
            let mut events = vec![down(at), moved(to)];
            if tap {
                events.push(up(to));
            }
            let shot = rig.pass(&mut gui, events);
            assert_eq!(shot.presses, [(at, Act::QueueRemove(3))], "{what}, let go there {tap}");
            let _ = rig.pass(&mut gui, if tap { Vec::new() } else { vec![up(to)] });
        }
    }

    let _ = rig.rest(&mut gui, at);
    let shot = rig.pass(&mut gui, vec![down(at)]);
    let lit = |shot: &Shot| shot.fills(pal.raised).into_iter().map(|(rect, _)| rect).collect::<Vec<_>>();
    assert_eq!((lit(&shot), shot.mark(remove)), (vec![boxed(3)], Some((0, 2, pal.danger))), "pressed: lit as it was");
    let shot = rig.pass(&mut gui, Vec::new());
    assert_eq!((lit(&shot), shot.mark(remove)), (vec![boxed(3)], Some((0, 2, pal.danger))), "held there");
    let shot = rig.rest(&mut gui, on(5));
    assert!(lit(&shot).is_empty() && shot.marks().is_empty(), "held over another item: nothing lights");
    let shot = rig.pass(&mut gui, vec![up(on(5))]);
    assert_eq!(lit(&shot), [boxed(5)], "let go over it");
    // Over its neighbour, within a click's reach: egui says the item pressed
    // was clicked, and hovers it alone.
    let (foot, head) = (pos2(on(3).x, top(4) - 2.0), pos2(on(4).x, top(4) + 2.0));
    let _ = rig.rest(&mut gui, foot);
    let _ = rig.pass(&mut gui, vec![down(foot)]);
    let shot = rig.pass(&mut gui, vec![moved(head), up(head)]);
    assert_eq!(lit(&shot), [boxed(4)], "let go a few points on, over the next item: that one lights");
    let _ = rig.rest(&mut gui, grip.center());
    let shot = rig.pass(&mut gui, vec![down(grip.center())]);
    assert_eq!(shot.presses, [(grip.center(), Act::QueueGrip(3))], "a press on the grip takes hold");
    let _ = rig.pass(&mut gui, vec![up(grip.center())]);
}

/// A control that comes up under the pointer lights a pass late, since egui
/// hovers only what its last pass laid out. The gate tells its host of it, who
/// owes the next pass at once: for a verb under a pointer that came onto its
/// item in one move, and for an item under one that rested where the first
/// track is queued. Without that the remove would stay dim, its tooltip's
/// dwell not begun, until the player next drew for a reason of its own.
#[test]
fn a_control_that_comes_up_under_the_pointer_asks_for_the_pass_that_lights_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = tracks(12);
    let mut rig = Rig::new(100, 30);
    let [_, _, remove] = verbs(3);
    let _ = rig.rest(&mut gui, AWAY);
    let shot = rig.pass(&mut gui, vec![moved(remove.center())]);
    assert_eq!((shot.mark(remove), shot.fresh), (Some((0, 2, pal.dim)), true), "come up in this pass");
    let shot = rig.pass(&mut gui, Vec::new());
    assert_eq!((shot.mark(remove), shot.fresh), (Some((0, 2, pal.danger)), false), "lit in the next");
    assert_eq!(shot.out.wake, Some(crate::kit::TIP_DELAY), "its dwell begun");
    let shot = rig.rest(&mut gui, on(3));
    assert_eq!((shot.fresh, shot.out.wake), (false, None), "on its words, where nothing waits");

    let mut gui = gui_with(Vec::new());
    let shot = rig.rest(&mut gui, on(0));
    assert_eq!((shot.fresh, shot.out.wake), (false, None), "nothing queued");
    gui.app.queue.items.push(track("Night Drive", Some("Moon Parade"), None));
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.fills(pal.raised).is_empty() && shot.fresh, "the first track under the pointer");
    let shot = rig.pass(&mut gui, Vec::new());
    assert_eq!((shot.fills(pal.raised).len(), shot.out.wake), (1, None), "lit on the next pass");
}

/// A right press anywhere on an item opens its sheet, as in the cells: on
/// its cover, its words and its verbs, out to its edges. It is reported
/// once, on the press, where it came down, and is no control's primary
/// press. Beside the items, on the head, or on cells that are another's, it
/// is none.
#[test]
fn a_right_press_anywhere_on_an_item_reports_its_sheet() {
    let _en = in_locale("en");
    let mut gui = tracks(12);
    gui.queue_view.scroll = 2;
    let mut rig = Rig::new(100, 30);
    let right = |at: Pos2, pressed: bool| button(at, PointerButton::Secondary, pressed);
    for k in [0, 6] {
        let inside = boxed(k).shrink(0.5);
        let [grip, more, remove] = verbs(k);
        for at in [inside.min, inside.right_top(), inside.left_bottom(), inside.max, on(k), grip.center(), more.center(), remove.center()] {
            let _ = rig.rest(&mut gui, at);
            rig.again = true;
            let shot = rig.pass(&mut gui, vec![right(at, true)]);
            assert_eq!(shot.contexts, [(at, Act::QueueMore(2 + k))], "slot {k} at {at:?}, though egui ran the pass again");
            assert!(shot.presses.is_empty(), "no primary press");
            assert!(rig.pass(&mut gui, vec![right(at, false)]).contexts.is_empty(), "nor is its release one");
        }
        assert_eq!(in_registry(&rig, &mut gui, on(k), on(k)).1, Some(Act::QueueMore(2 + k)), "slot {k}: as in the cells");
    }
    for at in [pos2(780.0, 200.0), pos2(789.0, 200.0), pos2(700.0, 38.0), pos2(700.0, 396.0), pos2(536.0, 200.0)] {
        let _ = rig.rest(&mut gui, at);
        assert!(rig.pass(&mut gui, vec![right(at, true)]).contexts.is_empty(), "no item at {at:?}");
        let _ = rig.pass(&mut gui, vec![right(at, false)]);
    }
    rig.live = Some(vec![egui::Rect::from_min_max(pos2(LEFT, 16.0), pos2(RIGHT, top(1)))]);
    let _ = rig.rest(&mut gui, on(1));
    assert!(rig.pass(&mut gui, vec![right(on(1), true)]).contexts.is_empty(), "another's cells");
}

/// The keyboard's cursor rings its item's title line: raised, from 4 points
/// before the words to the items' end, the title in the semibold inside it,
/// the feet of its letters too (a ring 16 points tall ran through them). The
/// artist under it keeps its own tone (D10; the cells set the accent
/// behind its words). It shows only while the panel has the keys and the
/// keyboard holds the cursor. On the playing item the title stays in the ok
/// green; under the pointer the item is raised too, and its verbs stand over
/// the ring.
#[test]
fn the_cursor_rings_the_title_line_only_while_the_queue_holds_the_keys_and_the_cursor() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let long = "Gypsy jig, a title that runs on far past the room an item has for it";
    let mut gui = tracks(12);
    gui.app.queue.items[2] = track(long, Some("Juno Hale"), Some("Haze Atlas"));
    gui.app.queue.state.select(Some(2));
    let mut rig = Rig::new(100, 30);
    let accent = Stroke::new(1.0, pal.accent);
    let ring = egui::Rect::from_min_max(pos2(WORDS - 4.0, top(2) - 1.0), pos2(SHORT, top(2) + 17.0));
    for (focus, held) in [(Focus::Browser, false), (Focus::Browser, true), (Focus::Queue, false)] {
        (gui.app.focus, gui.queue_view.held) = (focus, held);
        let shot = rig.rest(&mut gui, AWAY);
        assert!(shot.outlined(accent).is_empty() && shot.fills(pal.raised).is_empty(), "{focus:?}, held {held}: no cursor");
        assert_eq!(shot.text(long).font, body(13.0), "{focus:?}, held {held}");
    }
    (gui.app.focus, gui.queue_view.held) = (Focus::Queue, true);
    for playing in [None, Some(2)] {
        gui.app.queue.current = playing;
        let shot = rig.rest(&mut gui, AWAY);
        assert_eq!(shot.outlined(accent), [ring], "round the title line");
        assert_eq!(shot.fills(pal.raised), [(ring, CornerRadius::same(3))], "which alone is raised");
        let title = shot.text(long);
        let tone = if playing.is_some() { pal.ok } else { pal.text };
        assert_eq!((title.font.clone(), title.ink), (strong(13.0), tone), "playing {playing:?}");
        assert!(title.cut && title.rect.max.x <= SHORT - 4.0 + 0.01, "cut inside the ring: {:?}", title.rect);
        assert!(ring.contains_rect(title.inked), "its letters' feet inside it: {:?}", title.inked);
        let artist = shot.text("Juno Hale");
        assert_eq!((artist.font, artist.ink), (body(12.5), if playing.is_some() { pal.ok } else { pal.dim }), "playing {playing:?}: the artist");
    }
    let shot = rig.rest(&mut gui, on(2));
    assert_eq!((shot.outlined(accent), shot.marks().len()), (vec![ring], 11), "under the pointer");
    assert!(shot.fills(pal.raised).contains(&(boxed(2), CornerRadius::same(3))));
    let title = shot.text(long);
    assert!(title.rect.max.x <= verbs(2)[0].min.x - 16.0 + 0.01, "its title short of the verbs: {:?}", title.rect);
}

/// The panel keeps its controls and its covers by their slots on view, never
/// by the items. After a notch of the wheel with the pointer still, the pass
/// that shows the new view lights the item now under the pointer, its verbs
/// among them (a press that this pass hears came down on the view before it,
/// and is of the item there then); and the covers that scroll past leave as
/// many textures as there are slots. egui finds what is under the pointer from
/// the last pass's ids, and the chrome runs no second pass after a notch:
/// kept by its item, the hover would go with the item that moved from under
/// the pointer, and a press there would be nobody's. And it keeps a texture
/// under each id for good, every cover of a long queue's with them.
#[test]
fn slot_ids_keep_the_hover_on_the_item_under_the_pointer_after_a_wheel_notch() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = tracks(12);
    let mut rig = Rig::new(100, 30);
    let [_, _, remove] = verbs(2);
    for (at, what) in [(on(2), "on its words"), (remove.center(), "on its remove")] {
        gui.queue_view.scroll = 0;
        let shot = rig.rest(&mut gui, at);
        assert_eq!(shot.text("Track 02").font, strong(13.0), "{what}");
        for notch in 1..=3 {
            gui.act(Act::ScrollBy(List::Queue, 1));
            let shot = rig.pass(&mut gui, Vec::new());
            assert_eq!(shot.fills(pal.raised), [(boxed(2), CornerRadius::same(3))], "{what}, {notch}: the slot under the pointer");
            let lit: Vec<String> = shot.texts().into_iter().filter(|d| d.font == strong(13.0)).map(|d| d.words).collect();
            assert_eq!(lit, [format!("Track {:02}", 2 + notch)], "{what}, {notch}: the item there now");
            let ink = if at == remove.center() { pal.danger } else { pal.dim };
            assert_eq!((shot.mark(remove), shot.hand()), (Some((0, 2, ink)), true), "{what}, {notch}");
        }
        gui.act(Act::ScrollBy(List::Queue, 1));
        let shot = rig.pass(&mut gui, vec![button(at, PointerButton::Primary, true)]);
        let act = if at == remove.center() { Act::QueueRemove(5) } else { Act::QueueRow(5) };
        assert_eq!(shot.presses, [(at, act)], "{what}: a press in the pass of a notch, on the item that was there");
        let _ = rig.pass(&mut gui, vec![button(at, PointerButton::Primary, false)]);
    }

    for (i, item) in gui.app.queue.items.iter_mut().enumerate() {
        item.track.metadata.album_art = Some(format!("{i}.jpeg"));
        gui.app.art.insert(format!("{i}.jpeg"), Some(picture(128)));
    }
    gui.queue_view.scroll = 0;
    let textures = |rig: &Rig| rig.ctx.tex_manager().read().num_allocated();
    let before = textures(&rig);
    for notch in 0..=5 {
        assert_eq!(rig.pass(&mut gui, Vec::new()).pictures().len(), 7, "{notch}: a cover a slot");
        assert_eq!(textures(&rig), before + 7, "{notch}: and a texture a slot");
        gui.act(Act::ScrollBy(List::Queue, 1));
    }
}

/// A press is of the item that was on screen as it came down, though the pass
/// that hears it shows another there: the track changed in between and the
/// view went to it. Its act, a right press's and a verb's too, is that item's,
/// as in the cells, whose press goes by the frame last drawn; what is drawn
/// and what the dumps list are the new view's. By its slot alone the press
/// would remove a song nobody saw there. Where that item is no more, the
/// press works nothing; nor does a grip take hold of a song that the view has
/// moved from under it, which the next pass would drag back under the still
/// pointer.
#[test]
fn a_press_is_of_the_item_that_was_on_screen_as_it_came_down() {
    let _en = in_locale("en");
    let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
    let [grip, more, remove] = verbs(2).map(|slot| slot.center());
    for (at, of, act) in [
        (on(2), left, Act::QueueRow(22)),
        (more, left, Act::QueueMore(22)),
        (remove, left, Act::QueueRemove(22)),
        (on(2), right, Act::QueueMore(22)),
        (remove, right, Act::QueueMore(22)),
    ] {
        let mut gui = tracks(40);
        gui.queue_view.scroll = 20;
        let mut rig = Rig::new(100, 30);
        assert!(rig.rest(&mut gui, at).has("Track 22"), "{act:?}: the view before");
        gui.app.queue.current = Some(1);
        let shot = rig.pass(&mut gui, vec![button(at, of, true)]);
        assert!(shot.has("Track 01") && !shot.has("Track 22"), "{act:?}: the view went to the track that plays");
        let took = if of == left { [shot.presses, shot.contexts] } else { [shot.contexts, shot.presses] };
        assert_eq!(took, [vec![(at, act.clone())], Vec::new()], "{act:?}: the item that was there");
        let listed = shot.out.spots.iter().find(|(rect, _)| rect.contains(on(2))).map(|(_, act)| act.clone());
        assert_eq!(listed, Some(Act::QueueRow(gui.queue_view.scroll + 2)), "{act:?}: the dumps list what is there now");
    }

    let mut gui = tracks(40);
    gui.queue_view.scroll = 20;
    let mut rig = Rig::new(100, 30);
    let _ = rig.rest(&mut gui, grip);
    gui.app.queue.current = Some(1);
    for events in [vec![button(grip, left, true)], Vec::new(), vec![button(grip, left, false)]] {
        let shot = rig.pass(&mut gui, events);
        assert!(shot.presses.is_empty() && shot.plain.is_empty(), "the grip: {:?} {:?}", shot.presses, shot.plain);
        apply(&mut gui, &shot);
    }
    assert_eq!(gui.app.queue.items[22].title_or_file(), "Track 22", "where it was");

    for (at, of) in [(on(6), left), (verbs(6)[2].center(), left), (on(6), right)] {
        let mut gui = tracks(40);
        gui.queue_view.scroll = 33;
        let mut rig = Rig::new(100, 30);
        assert!(rig.rest(&mut gui, at).has("Track 39"));
        gui.app.queue.items.truncate(10);
        let shot = rig.pass(&mut gui, vec![button(at, of, true)]);
        assert!(shot.has("Track 09") && shot.presses.is_empty() && shot.contexts.is_empty(), "no such item now: {:?}", shot.presses);
    }
}

/// A remove pressed again in one spot removes again, through the press that
/// brings the queue to fit its panel. An item's verbs hang from its end, and
/// while the pointer is on the panel the items keep the room they left the
/// thumb: were they to take it at once, the second press would come down on
/// the item and play it. A press the cells take there, for which egui is told
/// that the pointer is gone, changes nothing of that. Once the pointer is off
/// the panel the items run to its right, and stay there when it comes back;
/// with no pointer there they do at once. The thumb itself is gone at once.
#[test]
fn a_remove_pressed_again_in_one_spot_removes_again_as_the_queue_comes_to_fit() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = tracks(9);
    let mut rig = Rig::new(100, 30);
    let at = verbs(2)[2].center();
    let thumb = |shot: &Shot| [pal.dim.gamma_multiply(studio::THUMB_REST), pal.dim].into_iter().any(|color| shot.fills(color).iter().any(|(rect, _)| rect.width() == 6.0));
    for left in [8, 7, 6, 5] {
        let shot = rig.press(&mut gui, at);
        assert_eq!(shot.presses, [(at, Act::QueueRemove(2))], "{left} left after it");
        apply(&mut gui, &shot);
        assert_eq!(gui.app.queue.items.len(), left);
        let shot = rig.rest(&mut gui, at);
        assert!(shot.fills(pal.raised).contains(&(boxed(2), CornerRadius::same(3))), "{left} left: the item where it was: {:?}", shot.fills(pal.raised));
        assert_eq!((shot.mark(verbs(2)[2]), thumb(&shot)), (Some((0, 2, pal.danger)), left > 7), "{left} left: its remove too, and the thumb while they overflow");
        let _ = rig.pass(&mut gui, vec![Event::PointerGone]);
    }
    let lengths = |shot: &Shot| shot.texts().into_iter().filter(|d| d.words == "4:12").map(|d| d.rect.max.x).collect::<Vec<f32>>();
    for (at, end, n, what) in [(on(2), SHORT, 4, "the pointer on the panel still"), (AWAY, RIGHT, 5, "gone from it"), (on(2), RIGHT, 4, "and back")] {
        let ends = lengths(&rig.rest(&mut gui, at));
        assert!(ends.len() == n && ends.iter().all(|x| near(*x, end)), "{what}: the lengths at {end}: {ends:?}");
    }

    let (mut gui, mut rig) = (tracks(9), Rig::new(100, 30));
    let _ = rig.pass(&mut gui, Vec::new());
    gui.app.queue.items.truncate(5);
    let ends = lengths(&rig.pass(&mut gui, Vec::new()));
    assert!(ends.len() == 5 && ends.iter().all(|x| near(*x, RIGHT)), "no pointer there: {ends:?}");
}

/// An item's raised box and its cursor's ring lie under the words of every
/// item. The feet of the letters over them reach their edge, and a box
/// painted after the words of the item over it would cut them off.
#[test]
fn an_items_box_and_ring_lie_under_its_neighbours_words() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = tracks(12);
    gui.app.queue.items[0] = track("Track 00", Some("Vela"), Some("Gypsy jig"));
    let mut rig = Rig::new(100, 30);
    for cursor in [false, true] {
        if cursor {
            gui.app.queue.state.select(Some(1));
            (gui.app.focus, gui.queue_view.held) = (Focus::Queue, true);
        }
        let shot = rig.rest(&mut gui, if cursor { AWAY } else { on(1) });
        let place = |is: &dyn Fn(&Shape) -> bool| shot.full.shapes.iter().position(|clipped| is(&clipped.shape)).expect("drawn");
        let raised = place(&|shape| matches!(shape, Shape::Rect(r) if r.fill == pal.raised));
        let words = place(&|shape| matches!(shape, Shape::Text(t) if t.galley.text() == "Gypsy jig"));
        assert!(raised < words, "cursor {cursor}: the fill {raised}, the album over it {words}");
    }
}

/// The ink of each of an item's lines stands inside that line's own 16 points,
/// at every scale: at rest, under the pointer and under the cursor. A line
/// centred on its middle may stand low, as Segoe UI's does, its letters' feet
/// on the next one.
#[test]
fn the_ink_of_an_items_lines_stands_inside_them_at_every_scale() {
    let _en = in_locale("en");
    let words = "Gypsy Jig";
    for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        let mut gui = gui_with((0..7).map(|_| track(words, Some(words), Some(words))).collect());
        gui.app.queue.state.select(Some(1));
        (gui.app.focus, gui.queue_view.held) = (Focus::Queue, true);
        let mut rig = Rig::new(100, 30);
        rig.cells.ppp = ppp;
        let shot = rig.rest(&mut gui, on(2));
        for k in 0..7 {
            for (line, drawn) in shot.lines(k).iter().enumerate() {
                let drawn = drawn.iter().find(|d| d.words == words).expect("the line's words");
                let from = top(k) + 16.0 * line as f32;
                let inside = drawn.inked.min.y >= from - 0.01 && drawn.inked.max.y <= from + 16.0 + 0.01;
                assert!(inside, "{ppp}, item {k}, line {line}: {:?} in {from} and 16", drawn.inked);
            }
        }
    }
}

/// A tag's line breaks and other control characters are dropped, as the cells
/// drop them, with the selectors that ask for a symbol's picture; and a tag of
/// nothing else is none. egui ended the line at a break, with an ellipsis for
/// what came after it, and drew a tab as four spaces and a bell as a box.
#[test]
fn a_tags_control_characters_are_not_drawn() {
    let _en = in_locale("en");
    let mut gui = gui_with(vec![
        track("Intro\n", Some("Part 1\nPart 2"), Some("\nOutro\t")),
        track("\u{7}Hearts \u{2764}\u{fe0f}", Some("\r\n"), Some("Late Shift")),
    ]);
    let mut rig = Rig::new(100, 30);
    let shot = rig.pass(&mut gui, Vec::new());
    let cells = in_cells(&mut gui, 100, 30);
    for (k, words) in [["Intro", "Part 1Part 2", "Outro"], ["Hearts \u{2764}", "Late Shift", ""]].into_iter().enumerate() {
        for (line, words) in words.into_iter().enumerate() {
            let drawn: Vec<(String, bool)> = shot.lines(k)[line].iter().filter(|d| d.words != "4:12").map(|d| (d.words.clone(), d.cut)).collect();
            let want: Vec<(String, bool)> = [words].into_iter().filter(|words| !words.is_empty()).map(|words| (words.to_string(), false)).collect();
            assert_eq!(drawn, want, "item {k}, line {line}");
            if k == 0 {
                assert_eq!(cell_words(&cells, 75, 4 + line as u16, 18).trim(), words, "line {line}: as the cells");
            }
        }
    }
}

/// What the frame's duties do with what a pass gave, after its draw: its
/// presses' acts, then what the held press asks for.
fn apply(gui: &mut Gui, shot: &Shot) {
    for act in shot.presses.iter().map(|(_, act)| act).chain(&shot.plain) {
        let _ = gui.act(act.clone());
    }
}

/// A grip's drag takes its item along by whole items. Over another item on
/// view it reports that one's place, once; the item goes there, and the drag
/// goes on from it. It counts anywhere right of the panel's rule, the thumb's
/// side too, but lands on drawn items only: past the last of them, over the
/// head and left of the rule it reports nothing. The place goes by points,
/// for the items stand half a row over the cells' own, and one read by the
/// cell would be half a row off.
///
/// While it lasts the dragged item alone has the hover's look, with its grip
/// in the text colour, wherever the model put it; the hand shows, nothing
/// else lights and no tooltip comes. The last move counts though the release
/// comes in its pass, and a notch of the wheel under a still pointer counts
/// as a move. A target told twice, as a pass egui runs again tells it, moves
/// the item once. The playing item stays the one that plays.
///
/// With no button down, or in the pass of another press, it reports nothing:
/// a drag whose release was lost would take its item along under a hand that
/// holds nothing.
#[test]
fn a_grip_drag_moves_the_item_under_the_pointer_and_lands_only_on_drawn_items() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let cells = cells_at(100, 30);
    let window = Window { first: 3, visible: 7, selected: None };
    let at = geom(cells, Rect { x: 66, y: 1, width: 34, height: 24 }, Some(window), 12, 7);
    for (y, item) in [(40.0, None), (55.9, None), (56.0, Some(3)), (103.9, Some(3)), (104.0, Some(4)), (391.9, Some(9)), (392.0, None), (399.0, None)] {
        assert_eq!(item_at(cells, &at, window, 12, pos2(700.0, y)), item, "{y} down");
    }
    for (x, item) in [(527.9, None), (528.0, Some(5)), (789.0, Some(5)), (799.0, Some(5))] {
        assert_eq!(item_at(cells, &at, window, 12, pos2(x, 160.0)), item, "{x} across");
    }
    assert_eq!(item_at(cells, &at, window, 5, pos2(700.0, 160.0)), None, "no such item");

    let mut gui = tracks(12);
    gui.app.queue.current = Some(0);
    let mut rig = Rig::new(100, 30);
    let button = |at: Pos2, pressed: bool| button(at, PointerButton::Primary, pressed);
    let name = |gui: &Gui, i: usize| gui.app.queue.items[i].title_or_file().to_string();
    let grip = verbs(6)[0].center();
    let _ = rig.rest(&mut gui, grip);
    let shot = rig.pass(&mut gui, vec![button(grip, true)]);
    assert_eq!((&shot.presses[..], &shot.plain[..]), (&[(grip, Act::QueueGrip(6))][..], &[][..]), "the press takes hold and moves nothing");
    apply(&mut gui, &shot);

    // The dragged item's look at slot `k`, and nothing else lit.
    let dragged = |shot: &Shot, k: usize, what: &str| {
        assert_eq!(shot.fills(pal.raised), [(boxed(k), CornerRadius::same(3))], "{what}: raised alone");
        assert_eq!((shot.marks().len(), shot.mark(verbs(k)[0])), (6, Some((6, 0, pal.text))), "{what}: its grip alone, in the text colour");
        let title = shot.text("Track 06");
        assert_eq!((title.font, title.ink), (strong(13.0), pal.text), "{what}: its title");
        assert_eq!(shot.texts().iter().filter(|d| d.words == "4:12").count(), 7, "{what}: every length in its place");
        assert!(shot.hand() && shot.out.tip.is_none() && shot.out.wake.is_none(), "{what}: the hand, no tooltip");
    };
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.plain.is_empty(), "held still");
    dragged(&shot, 6, "held where it was");
    for (to, place, playing, what) in [(on(2), 2, 0, "up"), (pos2(789.0, top(5) + 1.0), 5, 0, "down, over the thumb's side"), (pos2(530.0, top(0) + 47.0), 0, 1, "to the top")] {
        let shot = rig.pass(&mut gui, vec![moved(to)]);
        assert_eq!(shot.plain, [Act::QueueDragTo(place)], "{what}");
        apply(&mut gui, &shot);
        assert_eq!((name(&gui, place), gui.actions.drag, gui.app.queue.current), ("Track 06".into(), Some(place), Some(playing)), "{what}");
        let shot = rig.pass(&mut gui, Vec::new());
        assert!(shot.plain.is_empty(), "{what}: told once");
        dragged(&shot, place, what);
    }
    for (to, what) in [(pos2(700.0, 396.0), "past the last item"), (pos2(700.0, 38.0), "on the head"), (pos2(520.0, 160.0), "left of the rule"), (on(0), "over itself")] {
        let shot = rig.pass(&mut gui, vec![moved(to)]);
        assert!(shot.plain.is_empty(), "{what}: lands nowhere: {:?}", shot.plain);
        dragged(&shot, 0, what);
    }

    let _ = gui.act(Act::ScrollBy(List::Queue, 2));
    let shot = rig.pass(&mut gui, Vec::new());
    assert_eq!(shot.plain, [Act::QueueDragTo(2)], "two notches of the wheel, the pointer still");
    apply(&mut gui, &shot);
    dragged(&rig.pass(&mut gui, Vec::new()), 0, "the third item, first on view");
    rig.again = true;
    let shot = rig.pass(&mut gui, vec![moved(on(3))]);
    assert_eq!(shot.plain, [Act::QueueDragTo(5), Act::QueueDragTo(5)], "each of egui's two runs tells it");
    apply(&mut gui, &shot);
    assert_eq!((name(&gui, 5), gui.actions.drag), ("Track 06".into(), Some(5)), "and it is moved once");
    let shot = rig.pass(&mut gui, vec![moved(on(1)), button(on(1), false)]);
    assert_eq!(shot.plain, [Act::QueueDragTo(3)], "the last move, its release in the same pass");
    apply(&mut gui, &shot);
    let _ = gui.act(Act::QueueDrop);
    assert_eq!(name(&gui, 3), "Track 06");
    let shot = rig.pass(&mut gui, Vec::new());
    assert!(shot.plain.is_empty(), "let go");
    assert_eq!((shot.fills(pal.raised).len(), shot.marks().len()), (1, 11), "the item under the pointer lights again");

    // A drag that stands with no button down, then a press.
    gui.actions.drag = Some(3);
    let shot = rig.rest(&mut gui, on(6));
    assert!(shot.plain.is_empty() && !shot.hand(), "no button down: {:?}", shot.plain);
    let shot = rig.pass(&mut gui, vec![button(on(6), true)]);
    assert!(shot.plain.is_empty(), "the pass of a press: {:?}", shot.plain);
}

/// A drag that comes whole in one pass, its press, its moves and its release
/// (a quick hand in a slow frame), lands where the hand was last before it
/// let go, as in the cells, which take one event after another. With no move
/// between the two, or none onto another item, nothing is moved.
#[test]
fn a_drag_that_comes_whole_in_one_pass_lands_where_the_hand_let_go() {
    let _en = in_locale("en");
    let grip = verbs(6)[0].center();
    let button = |at: Pos2, pressed: bool| button(at, PointerButton::Primary, pressed);
    for (events, to) in [
        (vec![button(grip, true), moved(on(2)), button(on(2), false)], Some(2)),
        (vec![button(grip, true), moved(on(1)), moved(on(4)), button(on(4), false), moved(on(5))], Some(4)),
        (vec![button(grip, true), moved(on(2))], Some(2)),
        (vec![button(grip, true), button(grip, false)], None),
        (vec![button(grip, true), button(grip, false), moved(on(2))], None),
        (vec![moved(on(2)), moved(grip), button(grip, true)], None),
        (vec![button(grip, true), moved(on(6)), button(on(6), false)], None),
    ] {
        let mut gui = tracks(12);
        let mut rig = Rig::new(100, 30);
        let _ = rig.rest(&mut gui, grip);
        let shot = rig.pass(&mut gui, events.clone());
        assert_eq!(shot.presses, [(grip, Act::QueueGrip(6))], "{events:?}");
        assert_eq!(shot.plain, to.map(Act::QueueDragTo).into_iter().collect::<Vec<_>>(), "{events:?}");
        apply(&mut gui, &shot);
        let _ = gui.act(Act::QueueDrop);
        assert_eq!(gui.app.queue.items[to.unwrap_or(6)].title_or_file(), "Track 06", "{events:?}");
    }
}

/// While the queue overflows its thumb stands on the track beside the items,
/// as long as the view's share of them and as far down as the view is, at
/// rest in the kit's quiet dim. A press on the track brings the view there;
/// held, the thumb moves it by whole items, told once each and only where
/// the view would change, and no item it is dragged over lights. Where every
/// item stands there is none, nor any track: the items run to the panel's
/// right, at the opening size and wide.
#[test]
fn the_thumb_stands_only_on_overflow_and_moves_the_view_by_whole_items() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let (rest, held) = (pal.dim.gamma_multiply(studio::THUMB_REST), pal.accent);
    let thumbs = |shot: &Shot| [rest, pal.dim, held].into_iter().flat_map(|color| shot.fills(color)).filter(|(rect, _)| rect.width() == 6.0).map(|(rect, _)| rect).collect::<Vec<_>>();
    for (w, h, n) in [(100, 30, 7), (160, 50, 12), (160, 50, 13)] {
        let mut gui = tracks(n);
        let mut rig = Rig::new(w, h);
        let right = f32::from(w - 1) * 8.0;
        let shot = rig.rest(&mut gui, pos2(right - 3.0, top(1) + 24.0));
        assert!(thumbs(&shot).is_empty(), "{n} of them at {w}×{h}: every one stands");
        let lengths: Vec<f32> = shot.texts().into_iter().filter(|d| d.words == "4:12").map(|d| d.rect.max.x).collect();
        assert!(lengths.len() == n - 1 && lengths.iter().all(|x| near(*x, right)), "{n} at {w}×{h}: the lengths at the panel's right: {lengths:?}");
        assert_eq!(shot.fills(pal.raised).iter().map(|(rect, _)| rect.max.x).collect::<Vec<_>>(), [right], "{n} at {w}×{h}: an item takes the thumb's room");
        let window = Window { first: 0, visible: n, selected: None };
        let at = geom(rig.cells, part(&gui, rig.cells.grid), Some(window), n, super::super::fit(&gui));
        assert_eq!((at.track, at.items_right), (None, right), "{n} at {w}×{h}: no track");
    }

    let mut gui = tracks(12);
    let mut rig = Rig::new(100, 30);
    let thumb = |top: f32| egui::Rect::from_min_size(pos2(786.0, top), vec2(6.0, 196.0));
    // Seven of twelve in 336 points: 196 long, with 140 to run over five.
    for (first, top) in [(0, 56.0), (3, 140.0), (5, 196.0)] {
        gui.queue_view.scroll = first;
        let shot = rig.rest(&mut gui, AWAY);
        assert_eq!((thumbs(&shot), shot.fills(rest).len()), (vec![thumb(top)], 1), "the view from {first}, at rest");
        assert!(shot.plain.is_empty() && shot.presses.is_empty());
    }
    let at = |y: f32| pos2(789.0, y);
    let button = |at: Pos2, pressed: bool| button(at, PointerButton::Primary, pressed);
    let _ = rig.rest(&mut gui, at(70.0));
    let shot = rig.pass(&mut gui, vec![button(at(70.0), true)]);
    assert_eq!(shot.presses, [(at(70.0), Act::ScrollTo(List::Queue, 0))], "a press on the track");
    apply(&mut gui, &shot);
    assert_eq!(gui.queue_view.scroll, 0);
    let shot = rig.pass(&mut gui, Vec::new());
    assert_eq!((shot.fills(held).len(), shot.hand()), (1, true), "held, in the accent, with the hand");
    let _ = rig.pass(&mut gui, vec![button(at(70.0), false)]);

    let _ = rig.rest(&mut gui, at(100.0));
    let shot = rig.pass(&mut gui, vec![button(at(100.0), true)]);
    assert!(shot.presses.is_empty() && shot.plain.is_empty(), "a press on the thumb takes hold of it");
    for (y, first, what) in [(128.0, Some(1), "an item's way down"), (130.0, None, "within it"), (216.0, Some(4), "three more"), (900.0, Some(5), "past the foot"), (900.0, None, "no further")] {
        let shot = rig.pass(&mut gui, vec![moved(pos2(700.0, y))]);
        let told: Vec<Act> = first.map(|first| Act::ScrollTo(List::Queue, first)).into_iter().collect();
        assert_eq!(shot.plain, told, "{what}");
        assert!(shot.fills(pal.raised).is_empty() && shot.marks().is_empty(), "{what}: no item lights under it");
        apply(&mut gui, &shot);
        assert!(rig.pass(&mut gui, Vec::new()).plain.is_empty(), "{what}: held still, nothing");
    }
    let _ = rig.pass(&mut gui, vec![button(pos2(700.0, 380.0), false)]);
    let shot = rig.pass(&mut gui, vec![moved(pos2(700.0, 100.0))]);
    assert!(shot.plain.is_empty() && gui.queue_view.scroll == 5, "let go");
}
