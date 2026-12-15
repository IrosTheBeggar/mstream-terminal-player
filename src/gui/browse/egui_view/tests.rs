//! What the tests of a browse room's egui face stand on, headless: passes of
//! a face alone on a plain Ui, handed a view built by hand or read off a Gui
//! the cells drew, styled and timed as the chrome runs it, over the cells of
//! a window 8 by 16 points a cell; and what a pass drew, read back by its
//! words, its marks and its fills. Every measure is taken from the face in
//! use: a room is set in the system's UI face, which is not Segoe UI on
//! every machine. Files' tests stand on it, and the list rooms'.

use egui::epaint::Shape;
use egui::{CursorIcon, Event, FontId, FullOutput, Modifiers, PointerButton, RawInput, ViewportId};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::api::types::{MoodFilter, MoodLevel, MoodScale};
use crate::gui::{Gui, chrome, content_rect, middle, render};

/// The room's part of a window `w` by `h` cells, as the frame's slot gives
/// it: the content's columns from the row over the room's first (the
/// banner's under a pick) to the bar.
pub(crate) fn part(w: u16, h: u16, hints: bool, banner: bool, open: bool) -> Rect {
    let content = content_rect(w, h, open, hints);
    let top = 1 + u16::from(banner);
    let bar = h - bar::BAR_ROWS - u16::from(hints);
    Rect { x: content.x, y: top, width: content.width, height: bar - top }
}

/// The room's edges at 100 columns of 8 points with the queue open: its
/// left, where words start after back's slot, and where what ends at its
/// right ends, 8 in from it.
pub(crate) const LEFT: f32 = 136.0;
pub(crate) const AFTER_BACK: f32 = 160.0;
pub(crate) const END: f32 = 504.0;
/// Line one and line two at 100×30, round the top of the room's first row
/// (32) and under it.
pub(crate) const ONE: Rangef = Rangef { min: 28.0, max: 48.0 };
pub(crate) const TWO: Rangef = Rangef { min: 52.0, max: 76.0 };

/// Where the rows end at 100×30 with the queue open: 10 points short of the
/// room's right, the thumb's room, which they keep whether it stands or not.
pub(crate) const ROWS_END: f32 = 502.0;
/// A point off the room, on no control of it.
pub(crate) const AWAY: Pos2 = Pos2 { x: 4.0, y: 4.0 };

/// A text a pass drew: its words, where, its first run's face and ink and
/// every run's ink, where its line's own letters stand on their baseline,
/// whether it was cut and the width it was cut at (the whole point egui
/// rounded the asked width to), the words of its underlined runs, and where
/// its ink fell.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    pub(crate) words: String,
    pub(crate) rect: egui::Rect,
    pub(crate) font: FontId,
    pub(crate) ink: Color32,
    pub(crate) inks: Vec<Color32>,
    pub(crate) baseline: f32,
    pub(crate) cut: bool,
    pub(crate) wrap: f32,
    pub(crate) underlined: Vec<String>,
    pub(crate) inked: egui::Rect,
}

/// A piece of a mark a pass inked: the box its points span (a ring's whole
/// circle), the width it is stroked in or none for a fill, and its ink.
pub(crate) type Inked = (egui::Rect, Option<f32>, Color32);

/// What a pass of the face drew, what its last run gave, the presses, the
/// right presses and the plain acts its runs gave between them, as the host
/// adds them up, and whether a control came up under the pointer.
pub(crate) struct Shot {
    pub(crate) out: BrowseShown,
    pub(crate) presses: Vec<(Pos2, Act)>,
    pub(crate) contexts: Vec<(Pos2, Act)>,
    pub(crate) plain: Vec<Act>,
    pub(crate) fresh: bool,
    pub(crate) full: FullOutput,
}

impl Shot {
    pub(crate) fn texts(&self) -> Vec<Drawn> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(t) if !t.galley.text().is_empty() => {
                    let job = &t.galley.job;
                    let format = &job.sections.first()?.format;
                    let row = t.galley.rows.first()?;
                    let glyphs = &row.row.glyphs;
                    let glyph = glyphs.iter().find(|g| g.chr.is_ascii_alphanumeric()).or(glyphs.first())?;
                    let under = job.sections.iter().filter(|s| s.format.underline.width > 0.0);
                    Some(Drawn {
                        words: t.galley.text().to_string(),
                        rect: egui::Rect::from_min_size(t.pos, t.galley.size()),
                        font: format.font_id.clone(),
                        ink: format.color,
                        inks: job.sections.iter().map(|s| s.format.color).collect(),
                        baseline: t.pos.y + row.pos.y + glyph.pos.y,
                        cut: t.galley.elided,
                        wrap: job.wrap.max_width,
                        underlined: under.map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect(),
                        inked: t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                    })
                }
                _ => None,
            })
            .collect()
    }

    pub(crate) fn text(&self, words: &str) -> Drawn {
        let texts = self.texts();
        let drawn: Vec<&str> = texts.iter().map(|d| d.words.as_str()).collect();
        texts.iter().find(|d| d.words == words).cloned().unwrap_or_else(|| panic!("{words:?} drawn: {drawn:?}"))
    }

    pub(crate) fn has(&self, words: &str) -> bool {
        self.texts().iter().any(|d| d.words == words)
    }

    /// The texts with their middle on `line`, from the left, none of a
    /// tooltip's.
    pub(crate) fn line(&self, line: Rangef) -> Vec<Drawn> {
        let tip = self.out.tip.unwrap_or(egui::Rect::NOTHING);
        let mut on: Vec<Drawn> =
            self.texts().into_iter().filter(|d| line.contains(d.rect.center().y) && !tip.contains(d.rect.center())).collect();
        on.sort_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x));
        on
    }

    /// Every piece of a mark the pass inked: strokes, fills and rings.
    pub(crate) fn inked(&self) -> Vec<Inked> {
        let solid = |mode: &egui::epaint::ColorMode| match mode {
            egui::epaint::ColorMode::Solid(color) => *color,
            _ => panic!("a path in one ink"),
        };
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, stroke } => Some((egui::Rect::from_two_pos(points[0], points[1]), Some(stroke.width), stroke.color)),
                Shape::Path(path) if path.fill == Color32::TRANSPARENT => {
                    Some((egui::Rect::from_points(&path.points), Some(path.stroke.width), solid(&path.stroke.color)))
                }
                Shape::Path(path) => Some((egui::Rect::from_points(&path.points), None, path.fill)),
                Shape::Circle(dot) if dot.fill != Color32::TRANSPARENT => {
                    Some((egui::Rect::from_center_size(dot.center, egui::Vec2::splat(2.0 * dot.radius)), None, dot.fill))
                }
                Shape::Circle(ring) => {
                    Some((egui::Rect::from_center_size(ring.center, egui::Vec2::splat(2.0 * ring.radius)), Some(ring.stroke.width), ring.stroke.color))
                }
                _ => None,
            })
            .collect()
    }

    /// Those whose box has its middle in `area`.
    pub(crate) fn inked_in(&self, area: egui::Rect) -> Vec<Inked> {
        self.inked().into_iter().filter(|(rect, ..)| area.contains(rect.center())).collect()
    }

    /// The rects filled in `color`.
    pub(crate) fn fills(&self, color: Color32) -> Vec<egui::Rect> {
        self.rounded(color).into_iter().map(|(rect, _)| rect).collect()
    }

    /// The rects filled in `color`, with their corners.
    pub(crate) fn rounded(&self, color: Color32) -> Vec<(egui::Rect, egui::CornerRadius)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill == color => Some((r.rect, r.corner_radius)),
                _ => None,
            })
            .collect()
    }

    /// The boxes stroked with `stroke`.
    pub(crate) fn outlined(&self, stroke: Stroke) -> Vec<egui::Rect> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.stroke == stroke => Some(r.rect),
                _ => None,
            })
            .collect()
    }

    /// Where the control that does `act` stands, as the pass listed it.
    pub(crate) fn spot(&self, act: &Act) -> Option<egui::Rect> {
        self.out.spots.iter().find(|(_, a)| a == act).map(|(rect, _)| *rect)
    }

    /// The tooltip's words, while one shows: what is painted clipped to its
    /// box, as the tooltip's painter is, and not the rows under it.
    pub(crate) fn tip(&self) -> Option<String> {
        let tip = self.out.tip?;
        let words = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
            Shape::Text(t) if clipped.clip_rect == tip => Some(t.galley.text().to_string()),
            _ => None,
        };
        Some(self.full.shapes.iter().filter_map(words).collect())
    }

    /// Whether the pass asked for the hand.
    pub(crate) fn hand(&self) -> bool {
        self.full.platform_output.cursor_icon == CursorIcon::PointingHand
    }
}

/// A room's view, as a pass of its face draws it.
pub(crate) trait Face {
    fn show(&self, ui: &Ui, cx: &BrowseCx) -> BrowseShown;
}

/// Passes of the face over one context, a tenth of a second apart, each over
/// the room's part of a window 8 by 16 points a cell, all of it live and lit
/// unless a test says otherwise.
pub(crate) struct Rig {
    pub(crate) ctx: egui::Context,
    /// A context in the same faces, for a test to measure in: a pass of the
    /// face's own would lose what its last one laid out.
    pub(crate) ruler: egui::Context,
    pub(crate) cells: Cells,
    pub(crate) part: Rect,
    /// The live cells, in points, where a test leaves the room only some.
    pub(crate) live: Option<Vec<egui::Rect>>,
    pub(crate) lit: bool,
    pub(crate) key_hints: bool,
    pub(crate) time: f64,
}

impl Rig {
    /// Over the room at 100×30 with the queue open.
    pub(crate) fn new() -> Rig {
        Rig::sized(100, 30, true)
    }

    /// Over the room of a window `w` by `h` cells, the queue open or folded.
    pub(crate) fn sized(w: u16, h: u16, open: bool) -> Rig {
        let context = || {
            let ctx = egui::Context::default();
            crate::gui::window::panel::fonts_for_titles(&ctx);
            ctx
        };
        let cells = Cells::opening(Rect::new(0, 0, w, h));
        Rig { ctx: context(), ruler: context(), cells, part: part(w, h, false, false, open), live: None, lit: true, key_hints: false, time: 0.0 }
    }

    /// The next pass, hearing `events`.
    pub(crate) fn pass(&mut self, view: &impl Face, events: Vec<Event>) -> Shot {
        self.drawn_by(events, |room, cx| view.show(room, cx))
    }

    /// Line two's verbs alone, drawn by the face's own pen beside a filter
    /// whose right edge stands at `ends`: where each stood.
    pub(crate) fn verbs_beside(&mut self, ends: f32) -> Vec<(egui::Rect, Act)> {
        let shot = self.drawn_by(Vec::new(), |room, cx| {
            let mut pen = Pen { ui: room, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
            pen.verbs(ends);
            pen.out
        });
        shot.out.spots
    }

    /// The next pass, hearing `events`, the room drawn by `draw`.
    pub(crate) fn drawn_by(&mut self, events: Vec<Event>, draw: impl Fn(&Ui, &BrowseCx) -> BrowseShown) -> Shot {
        self.time += 0.1;
        let (cells, part, lit, key_hints) = (self.cells, self.part, self.lit, self.key_hints);
        let rect = cells.rect(part);
        let live = self.live.clone().unwrap_or_else(|| vec![rect]);
        let pal = Pal::now();
        let (mut presses, mut contexts, mut plain, mut last, mut fresh) = (Vec::new(), Vec::new(), Vec::new(), None, false);
        let mut full = self.ctx.run_ui(input(cells, self.time, events), |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            let builder = egui::UiBuilder::new().id_salt("frame-room").max_rect(rect).layout(egui::Layout::top_down(Align::Min));
            let mut room = ui.new_child(builder);
            room.set_clip_rect(rect.intersect(ui.clip_rect()));
            let _ = studio::begin(&room);
            let gate = Gate::of(&room, &live, lit);
            let cx = BrowseCx { cells, part, gate: &gate, key_hints, since_key: None, pal: &pal };
            let out = draw(&room, &cx);
            presses.extend(out.press.clone());
            contexts.extend(out.context.clone());
            plain.extend(out.plain.clone());
            (last, fresh) = (Some(out), gate.fresh());
        });
        full.textures_delta.clear();
        Shot { out: last.expect("a run"), presses, contexts, plain, fresh, full }
    }

    /// The pointer brought to `at`, and the pass after, which hovers what the
    /// move's pass laid out.
    pub(crate) fn rest(&mut self, view: &impl Face, at: Pos2) -> Shot {
        let _ = self.pass(view, vec![Event::PointerMoved(at)]);
        self.pass(view, Vec::new())
    }

    /// The pointer brought to `at` and a press there, then its release: the
    /// press's pass.
    pub(crate) fn press(&mut self, view: &impl Face, at: Pos2) -> Shot {
        let _ = self.rest(view, at);
        let shot = self.pass(view, vec![button(at, true)]);
        let _ = self.pass(view, vec![button(at, false)]);
        shot
    }

    /// The pointer kept still for the cells' tooltip dwell.
    pub(crate) fn dwell(&mut self) {
        self.time += crate::kit::TIP_DELAY.as_secs_f64();
    }

    /// What `read` says in the rig's faces.
    pub(crate) fn measure<R>(&self, read: impl Fn(&Ui) -> R) -> R {
        let mut read_off = None;
        let mut full = self.ruler.run_ui(input(self.cells, 0.0, Vec::new()), |ui| read_off = Some(read(ui)));
        full.textures_delta.clear();
        read_off.expect("a run")
    }

    /// How wide `s` lays out in `font`.
    pub(crate) fn width(&self, s: &str, font: FontId) -> f32 {
        self.measure(|ui| studio::width_of(ui, s, font.clone()))
    }

    /// How wide a count lays out, its figures in the monospace.
    pub(crate) fn count_width(&self, count: &str) -> f32 {
        self.measure(|ui| studio::runs_width(ui, &studio::figured(count, &[], body(13.0), mono(12.0), Color32::WHITE)))
    }

    /// Where a line of the body's 13 points stands on its baseline in
    /// `line`, its capitals on the line's middle.
    pub(crate) fn baseline(&self, line: Rangef) -> f32 {
        self.measure(|ui| studio::caps_mid(ui, line, &body(13.0)) + studio::centred_baseline(ui, 13.0))
    }
}

/// A pass's input over `cells`, at their pixels a point.
fn input(cells: Cells, time: f64, events: Vec<Event>) -> RawInput {
    let mut input = RawInput { screen_rect: Some(cells.points), time: Some(time), events, ..Default::default() };
    input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(cells.ppp);
    input
}

pub(crate) fn button(at: Pos2, pressed: bool) -> Event {
    pressed_with(at, PointerButton::Primary, pressed)
}

pub(crate) fn right(at: Pos2, pressed: bool) -> Event {
    pressed_with(at, PointerButton::Secondary, pressed)
}

pub(crate) fn pressed_with(at: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::default() }
}

pub(crate) fn moved(at: Pos2) -> Event {
    Event::PointerMoved(at)
}

pub(crate) fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

pub(crate) fn same(a: egui::Rect, b: egui::Rect) -> bool {
    (a.min - b.min).length() < 0.01 && (a.max - b.max).length() < 0.01
}

/// One frame of the Gui's at 100×30, drawn in cells as the window draws it
/// before the chrome's pass.
pub(crate) fn drawn(gui: &mut Gui) {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
}

/// The frame's live cells of `gui`, in the rig's points, and whether the
/// frame lights, as the chrome's pass hands them to its gate.
pub(crate) fn hosted(rig: &mut Rig, gui: &Gui) {
    let live = chrome::live(gui, rig.cells.grid);
    rig.lit = middle::lit(gui, !live.popup.is_empty());
    rig.live = Some(live.middle.iter().map(|cells| rig.cells.rect(*cells)).collect());
}

/// The thumbs a pass drew, 6 wide, each in its look: at rest, under the
/// pointer, or held.
pub(crate) fn thumbs(shot: &Shot, pal: &Pal) -> Vec<(egui::Rect, Color32)> {
    let looks = [pal.dim.gamma_multiply(studio::THUMB_REST), pal.dim, pal.accent];
    looks.into_iter().flat_map(|ink| shot.fills(ink).into_iter().map(move |rect| (rect, ink))).filter(|(rect, _)| near(rect.width(), 6.0)).collect()
}

/// The room's faces with Noto Sans as the UI face, as a Linux system without
/// another sets it (`panel::system_ui_faces`), where this system has it: its
/// regular, and its semibold, or else its bold, for the strong words; egui's
/// own faces behind them. None where it has not.
pub(crate) fn noto() -> Option<egui::FontDefinitions> {
    let windows = std::env::var_os("WINDIR").map(|dir| std::path::PathBuf::from(dir).join("Fonts"));
    let linux = ["/usr/share/fonts/truetype/noto", "/usr/share/fonts/noto"].map(std::path::PathBuf::from);
    let dirs: Vec<std::path::PathBuf> = windows.into_iter().chain(linux).collect();
    let read = |names: &[&str]| dirs.iter().flat_map(|dir| names.iter().map(move |name| dir.join(name))).find_map(|path| std::fs::read(path).ok());
    let (regular, semibold) = (read(&["NotoSans-Regular.ttf"])?, read(&["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"])?);
    let mut fonts = egui::FontDefinitions::default();
    for (name, face) in [("noto", regular), ("noto-strong", semibold)] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(face)));
    }
    let behind = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: &[&str]| first.iter().map(|name| name.to_string()).chain(behind.iter().cloned()).collect::<Vec<String>>();
    fonts.families.insert(egui::FontFamily::Proportional, family(&["noto"]));
    fonts.families.insert(egui::FontFamily::Name(crate::gui::window::panel::STRONG.into()), family(&["noto-strong", "noto"]));
    Some(fonts)
}

/// The windows a room must stand in, each with the scale it is drawn at: the
/// opening size at five of them, the floor with key hints, and windows
/// dragged to a size whose cells are no whole number of points.
pub(crate) fn windows() -> Vec<(String, Cells, Rect)> {
    let opening = [1.0, 1.25, 1.5, 2.0, 3.0].map(|ppp| (800.0 * ppp, 480.0 * ppp, ppp, 100, 30, false));
    let odd = [
        (800.0, 384.0, 1.0, 100, 24, true),
        (1003.0, 487.0, 1.25, 101, 26, false),
        (802.0, 389.0, 1.0, 101, 26, false),
        (1604.0, 778.0, 2.0, 101, 26, false),
        (1203.0, 585.0, 1.5, 101, 26, false),
        (1001.0, 601.0, 1.25, 100, 30, false),
        (1001.0, 577.0, 1.5, 100, 24, false),
    ];
    let window = |(px, py, ppp, w, h, hints): (f32, f32, f32, u16, u16, bool)| {
        let points = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(px / ppp, py / ppp));
        (format!("{px}x{py} pixels at {ppp}, {w}x{h} cells"), Cells { points, grid: Rect::new(0, 0, w, h), ppp }, part(w, h, hints, false, true))
    };
    opening.into_iter().chain(odd).map(window).collect()
}

/// The faces a room's lines must stand in: the system's UI face, as a rig has
/// it, and Noto Sans where the system has that.
pub(crate) fn faces() -> Vec<(&'static str, Option<egui::FontDefinitions>)> {
    std::iter::once(("the UI face", None)).chain(noto().map(|fonts| ("Noto Sans", Some(fonts)))).collect()
}

/// Every scale and every tag set, and a level: the longest run of moods.
pub(crate) fn everything() -> MoodFilter {
    let scales = [(MoodScale::Valence, "happy"), (MoodScale::Energy, "aggressive"), (MoodScale::Voice, "instrumental")];
    let filter = scales.into_iter().fold(MoodFilter::NONE, |filter, (scale, value)| filter.press(scale, value));
    ["acoustic", "party", "danceable"].into_iter().fold(filter, MoodFilter::toggle_tag).with_level(MoodLevel::Loose)
}

/// That every line of text a pass drew keeps the ink of its letters inside
/// the one of `bands` it stands on, at the rig's scale: how many lines it
/// drew.
pub(crate) fn feet_inside(shot: &Shot, ppp: f32, bands: &[Rangef], what: &str) -> usize {
    use egui::emath::GuiRounding;
    let mut texts = 0;
    for clipped in &shot.full.shapes {
        let Shape::Text(text) = &clipped.shape else { continue };
        if text.galley.text().is_empty() || !text.galley.mesh_bounds.is_positive() {
            continue;
        }
        texts += 1;
        let (says, ink) = (text.galley.text(), text.galley.mesh_bounds.translate(text.pos.round_to_pixels(ppp).to_vec2()));
        let line = bands.iter().find(|band| band.contains(ink.center().y));
        let line = line.unwrap_or_else(|| panic!("{what}: {says:?} on no line: {ink:?}"));
        assert!(ink.min.y >= line.min - 0.01 && ink.max.y <= line.max + 0.01, "{what}: the ink of {says:?} {ink:?} out of {line:?}");
    }
    texts
}

/// That the control at `at` hangs a tooltip after the dwell, whole and
/// inside the window.
pub(crate) fn tips_whole(rig: &mut Rig, view: &impl Face, at: Pos2, what: &str) {
    let _ = rig.rest(view, at);
    rig.dwell();
    let shot = rig.pass(view, Vec::new());
    let tip = shot.out.tip.unwrap_or_else(|| panic!("{what}: a tooltip at {at:?}"));
    assert!(rig.cells.points.contains_rect(tip), "{what}: {tip:?} inside the window");
    for clipped in shot.full.shapes.iter().filter(|clipped| clipped.clip_rect == tip) {
        if let Shape::Text(text) = &clipped.shape {
            let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
            assert!(!text.galley.elided && tip.contains_rect(rect), "{what}: {:?} whole in {tip:?}", text.galley.text());
        }
    }
}

/// Short of room a way back is its chevron alone, in back's slot: no word,
/// its button the slot's 20 points, lit and pressed as the whole one is. And
/// it is a control of the room's that drew it: where a drill brought another
/// room's way back up in its place, a press aimed at the first, heard by the
/// pass that drew the second, works nothing. Under one name for all of them
/// it went back twice, out of the album and off the wall it was opened from.
#[test]
fn a_way_back_short_of_room_is_its_chevron_and_is_its_own_rooms_alone() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let pass = |rig: &mut Rig, events: Vec<Event>, room: &str, short: bool| {
        rig.drawn_by(events, |ui, cx| {
            let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
            let end = way_back(&mut pen, Id::new(room), "Vela\nTrio", short);
            assert!(near(end, pen.out.spots[0].0.max.x), "its right edge: {end}");
            pen.out
        })
    };
    let slot = egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, ONE);
    let whole = pass(&mut rig, Vec::new(), "a wall", false);
    assert!(whole.has("VelaTrio"), "its word, on one line: {:?}", whole.texts());
    let both = whole.spot(&Act::LibBack).expect("the button");
    assert!(near(both.max.x, AFTER_BACK + rig.width("VelaTrio", strong(13.0))), "the slot and the word: {both:?}");

    let at = slot.center();
    for _ in 0..2 {
        pass(&mut rig, vec![moved(at)], "a wall", true);
    }
    let short = pass(&mut rig, Vec::new(), "a wall", true);
    assert!(short.texts().is_empty(), "no word: {:?}", short.texts());
    assert!(short.spot(&Act::LibBack).is_some_and(|rect| same(rect, slot)), "the slot alone");
    assert!(short.hand() && matches!(short.inked_in(slot)[..], [(_, _, ink)] if ink == pal.text), "lit: {:?}", short.inked());
    let press = vec![button(at, true), button(at, false)];
    assert!(pass(&mut rig, press.clone(), "an album", true).presses.is_empty(), "the next room's: nobody's press");
    assert_eq!(pass(&mut rig, press, "an album", true).presses, [(at, Act::LibBack)], "and its own once it has stood there");
}

/// Whether a pass's words stand inside `room`, each whole or cut with an
/// ellipsis: what is drawn outside the tooltip, by its galley.
pub(crate) fn whole_or_cut(shot: &Shot, room: egui::Rect, what: &str) {
    let tip = shot.out.tip.unwrap_or(egui::Rect::NOTHING);
    for clipped in shot.full.shapes.iter().filter(|clipped| clipped.clip_rect != tip) {
        let Shape::Text(text) = &clipped.shape else { continue };
        let (says, rect) = (text.galley.text(), egui::Rect::from_min_size(text.pos, text.galley.size()));
        if says.is_empty() {
            continue;
        }
        assert!(rect.min.x >= room.min.x - 0.5 && rect.max.x <= room.max.x + 0.5, "{what}: {says:?} in {rect:?}, the room {room:?}");
        assert!(rect.min.y >= room.min.y - 0.5 && rect.max.y <= room.max.y + 0.5, "{what}: {says:?} in {rect:?}, the room {room:?}");
        if text.galley.elided {
            let last = text.galley.rows.last().and_then(|row| row.row.glyphs.last()).map(|glyph| glyph.chr);
            assert_eq!(last, Some('\u{2026}'), "{what}: {says:?} is cut");
        }
    }
}
