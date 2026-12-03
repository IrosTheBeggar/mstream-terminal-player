//! The queue panel's egui face, headless: the Gui's own queue, windowed by
//! the panel's own step, drawn in a context of its own, styled and timed as
//! the chrome runs it, over the cells the panel has of a window 8 by 16
//! points a cell. What it shows and what a press on it does is held against
//! the panel the cells draw of the same Gui. Every measure is taken from the
//! face in use: the panel is set in the system's UI face, which is not
//! Segoe UI on every machine.

use egui::epaint::{CornerRadius, Shape};
use egui::{Color32, CursorIcon, Event, FontId, FullOutput, Modifiers, PointerButton, RawInput, Stroke, ViewportId, vec2};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

use super::*;
use crate::gui::queue::tests::{gui_with, queued};
use crate::gui::{Gui, render};
use crate::kit::theme::th;
use crate::setup::tests::{in_locale, in_own_process};
use crate::tui::app::DjMark;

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

/// The panel's part of the frame over `grid`: the last 36 columns, from row
/// 1 to the bar's top.
fn part(gui: &Gui, grid: Rect) -> Rect {
    Rect { x: grid.width - 36, y: 1, width: 36, height: bar::top(grid, gui.footer()) - 1 }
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
/// cut, and where its ink fell.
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

/// What a pass of the face drew, and what its last run gave.
struct Shot {
    out: QueueShown,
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
                        inked: t.galley.mesh_bounds.translate(t.pos.to_vec2()),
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
    since_key: Option<Duration>,
    time: f64,
}

impl Rig {
    fn new(w: u16, h: u16) -> Rig {
        let context = || {
            let ctx = egui::Context::default();
            crate::gui::window::panel::fonts_for_titles(&ctx);
            ctx
        };
        Rig { ctx: context(), ruler: context(), cells: cells_at(w, h), since_key: None, time: 0.0 }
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
        let since_key = self.since_key;
        let live = [rect];
        let mut last = None;
        let mut full = self.ctx.run_ui(input(cells, self.time, events), |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            let builder = egui::UiBuilder::new().id_salt("library-queue").max_rect(rect).layout(egui::Layout::top_down(Align::Min));
            let mut part_ui = ui.new_child(builder);
            part_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            let _ = studio::begin(&part_ui);
            let gate = Gate::of(&part_ui, &live, true);
            let cx = QueueCx { cells, part, gate: &gate, since_key, pal: &pal };
            last = Some(show(&part_ui, &view, &cx));
        });
        full.textures_delta.clear();
        Shot { out: last.expect("a run"), full }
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

    /// Where a line of the UI face `size` points stands on its baseline,
    /// centred on `mid`.
    fn baseline(&self, mid: f32, size: f32) -> f32 {
        mid + self.measure(|ui| studio::centred_baseline(ui, size))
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
                assert!(near(title.rect.center().y, top(k) + 8.0), "{h} rows: item {k}'s title: {:?}", title.rect);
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
/// with nothing to press. With a queue `clear` stands 12 points after the
/// title as it measures, dim, its target as wide as its word, and a press on
/// it clears; under the pointer its word is in the text colour, with the
/// hand, and after the dwell its tooltip hangs under it. The count ends at
/// the panel's right, on `clear`'s baseline, and gives way to it in points:
/// the length goes where the two would come within 16 points, then the
/// count, so nothing of it is ever nearer, at any width of the panel. The
/// cells count letters, and their `clear` runs into a title of wide ones.
#[test]
fn the_head_counts_and_offers_clear_only_with_a_queue_and_the_count_gives_way() {
    let Some(locale) = in_own_process(&LOCALES) else { return };
    let pal = Pal::now();
    let (title, clear) = (t!("gui.queue.title").to_uppercase(), t!("gui.queue.clear").to_string());
    let mut rig = Rig::new(100, 30);

    let mut gui = gui_with(Vec::new());
    let shot = rig.press(&mut gui, pos2(LEFT + 60.0, 38.0));
    let alone: Vec<String> = shot.texts().into_iter().map(|d| d.words).collect();
    assert_eq!(alone, [title.clone()], "{locale}: nothing queued");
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
    assert_eq!((head.font.clone(), head.ink), (strong(studio::LABEL_SIZE), pal.dim), "{locale}: the title in small capitals");
    assert!(near(head.rect.min.x, LEFT) && near(head.rect.center().y, 38.0), "{locale}: at the panel's left: {:?}", head.rect);
    assert_eq!((words.font.clone(), words.ink), (body(12.5), pal.dim), "{locale}: clear");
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
    let on = rig.baseline(38.0, 12.5);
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
            assert!(near(drawn.baseline, on), "{locale}, {w} wide: on clear's baseline, {on}: {}", drawn.baseline);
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

/// An item wears its cover at the canvas's 40 points and its words on three
/// lines, at their places, in their faces and tones: the title, the artist
/// under it, the album under that, and the length at the right of the last
/// line, on the album's baseline in the monospace. A missing artist lets the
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
            assert!(near(drawn.baseline, rig.baseline(top(k) + 16.0 * line as f32 + 8.0, size)), "item {k}, line {line}: {}", drawn.baseline);
        }
        let lengths: Vec<&Drawn> = lines[2].iter().filter(|d| d.font == mono(12.0)).collect();
        assert_eq!(lengths.len(), usize::from(k < 3), "item {k}'s length on its last line");
        for length in lengths {
            assert_eq!((length.words.as_str(), length.ink), ("4:12", pal.dim));
            assert!(near(length.rect.max.x, RIGHT), "item {k}: no thumb, so at the panel's right: {:?}", length.rect);
            assert!(near(length.baseline, rig.baseline(top(k) + 40.0, 12.5)), "item {k}: on the line's baseline: {}", length.baseline);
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
/// points, the CJK faces' among them.
#[test]
fn every_language_lays_the_queue_out_in_its_own_face() {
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
        assert!(drawn.inked.min.y >= 28.0 && drawn.inked.max.y <= 48.0, "{locale}: {:?} inside the head: {:?}", drawn.words, drawn.inked);
    }
}
