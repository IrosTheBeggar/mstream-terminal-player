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
use crate::gui::search::RowSaid;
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

/// A text a pass drew: its words, what of them shows with the mark of a cut,
/// where, its first run's face and ink and
/// every run's ink, where its line's own letters stand on their baseline,
/// whether it was cut and the width it was cut at (the whole point egui
/// rounded the asked width to), the words of its underlined runs, and where
/// its ink fell.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    pub(crate) words: String,
    pub(crate) shown: String,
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
                        shown: glyphs.iter().map(|g| g.chr).collect(),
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

    /// How wide a way back's word stands, at rest or lit, whichever is the
    /// wider: where its box ends and what follows it starts.
    pub(crate) fn word_width(&self, word: &str) -> f32 {
        self.width(word, strong(13.0)).max(self.width(word, body(13.0)))
    }

    /// The room set in `fonts`, and the test's measures with it.
    pub(crate) fn set_in(&mut self, fonts: egui::FontDefinitions) {
        self.ctx.set_fonts(fonts.clone());
        self.ruler.set_fonts(fonts);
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
    systems(&["NotoSans-Regular.ttf"], &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"])
}

/// The room's faces with the first of `regular` this system has as the UI
/// face, and the first of `strong` for the strong words, egui's own behind
/// them; None where it has not both.
fn systems(regular: &[&str], strong: &[&str]) -> Option<egui::FontDefinitions> {
    let windows = std::env::var_os("WINDIR").map(|dir| std::path::PathBuf::from(dir).join("Fonts"));
    let linux = ["noto", "dejavu", "liberation"].into_iter().flat_map(|dir| [format!("/usr/share/fonts/truetype/{dir}"), format!("/usr/share/fonts/{dir}")]);
    let mac = std::path::PathBuf::from("/System/Library/Fonts/Supplemental");
    let dirs: Vec<std::path::PathBuf> = windows.into_iter().chain(linux.map(std::path::PathBuf::from)).chain([mac]).collect();
    let read = |names: &[&str]| dirs.iter().flat_map(|dir| names.iter().map(move |name| dir.join(name))).find_map(|path| std::fs::read(path).ok());
    let (regular, strong) = (read(regular)?, read(strong)?);
    let mut fonts = egui::FontDefinitions::default();
    for (name, face) in [("system", regular), ("system-strong", strong)] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(face)));
    }
    let behind = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: &[&str]| first.iter().map(|name| name.to_string()).chain(behind.iter().cloned()).collect::<Vec<String>>();
    fonts.families.insert(egui::FontFamily::Proportional, family(&["system"]));
    fonts.families.insert(egui::FontFamily::Name(crate::gui::window::panel::STRONG.into()), family(&["system-strong", "system"]));
    Some(fonts)
}

/// Faces whose regular sets every word wider than their semibold does: egui's
/// monospace for the words, and its narrow face for the semibold. So a system
/// has some words, where the two find a script in different fonts, or one
/// figure, as Segoe UI its "1".
pub(crate) fn wider_at_rest() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::empty();
    for (name, face) in [("wide", epaint_default_fonts::HACK_REGULAR), ("narrow", epaint_default_fonts::UBUNTU_LIGHT)] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(face)));
    }
    let strong_words = egui::FontFamily::Name(crate::gui::window::panel::STRONG.into());
    for (family, face) in [(egui::FontFamily::Proportional, "wide"), (egui::FontFamily::Monospace, "wide"), (strong_words, "narrow")] {
        fonts.families.insert(family, vec![face.into()]);
    }
    fonts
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

/// [`faces`], and the widths of the faces other systems have, where this one
/// has them: Verdana or DejaVu Sans, as wide as a Linux desktop's; Arial or
/// Liberation Sans, as narrow as a Mac's.
pub(crate) fn every_face() -> Vec<(&'static str, Option<egui::FontDefinitions>)> {
    let wide = systems(&["verdana.ttf", "Verdana.ttf", "DejaVuSans.ttf"], &["verdanab.ttf", "Verdana Bold.ttf", "DejaVuSans-Bold.ttf"]);
    let narrow = systems(&["arial.ttf", "Arial.ttf", "LiberationSans-Regular.ttf"], &["arialbd.ttf", "Arial Bold.ttf", "LiberationSans-Bold.ttf"]);
    let more = [("a wide face", wide), ("a narrow face", narrow)];
    faces().into_iter().chain(more.into_iter().filter_map(|(face, fonts)| Some((face, Some(fonts?))))).collect()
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
    use crate::gui::window::panel::tests::where_the_bolds_end;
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
        let inside = ink.min.y >= line.min - 0.01 && ink.max.y <= line.max + 0.01;
        assert!(inside, "{what}: the ink of {says:?} {ink:?} out of {line:?}; {}", where_the_bolds_end());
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
            let way = WayBack { on: pen.at.line_one, id: Id::new(room), act: Act::LibBack, word: "Vela\nTrio", stepped: false };
            let end = way_back(&mut pen, &way, short);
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

/// What an album's page says on its line one stands whole on any other line a
/// room gives it, its pieces as far apart: the way back, with the room's own
/// act, the small pointer where the room asks for one, the album with its
/// credit, the year and the count, and nothing of it on line one. Guards
/// Search's place line, 36 points under an album's, left with a word or a
/// target up there.
#[test]
fn a_line_that_says_where_the_room_stands_is_all_on_the_line_it_is_given() {
    let head = AlbumHead {
        back: "Albums".into(),
        title: "Cassini".into(),
        credit: Some("Vela".into()),
        named: false,
        year: Some(2019),
        count: Some("9 items".into()),
    };
    let under = Rangef::new(96.0, 116.0);
    for (on, act, stepped) in [(ONE, Act::LibBack, false), (under, Act::SearchBack, true)] {
        let mut rig = Rig::sized(160, 50, true);
        let mut pass = || {
            rig.drawn_by(Vec::new(), |ui, cx| {
                let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 2), out: BrowseShown::default() };
                let way = WayBack { on, id: Id::new("a room's"), act: act.clone(), word: &head.back, stepped };
                album_line(&mut pen, &way, &head, None);
                pen.out
            })
        };
        let shot = pass();
        let line = shot.line(on);
        let words: Vec<&str> = line.iter().map(|text| text.words.as_str()).collect();
        assert_eq!(words, ["Albums", "Cassini \u{2014} Vela", " · 2019", "9 items"], "{on:?}");
        assert_eq!(shot.texts().len(), 4, "{on:?}: and no word off it");
        assert!(line.iter().all(|text| near(text.baseline, rig.baseline(on))), "{on:?}: on its baseline: {line:?}");
        let button = egui::Rect::from_x_y_ranges(LEFT..=AFTER_BACK + rig.width("Albums", strong(WORDS)), on);
        assert!(matches!(&shot.out.spots[..], [(rect, does)] if same(*rect, button) && *does == act), "{on:?}: {:?}", shot.out.spots);
        let pointers = shot.inked_in(egui::Rect::from_x_y_ranges(button.max.x..=button.max.x + 21.0, on)).len();
        assert_eq!((pointers, shot.inked().len()), (usize::from(stepped), 1 + usize::from(stepped)), "{on:?}: the chevron, and the pointer");
        let after = button.max.x + if stepped { 21.0 } else { 16.0 };
        assert!(near(line[1].rect.min.x, after) && near(line[3].rect.max.x, 984.0), "{on:?}: {line:?}");
    }
}

/// A way back says its word whole with the room for it, at rest as lit, and
/// nothing on its line moves as it lights: whatever counts of ones its word
/// has, as a class of Search's says its search's, and the artist "311", in the
/// system's UI face, in Noto Sans, and in faces whose regular is the wider in
/// every word. A "1" of Segoe UI is wider in the regular than in the semibold:
/// measured by the semibold alone, "11 matches" read "11 match…" until the
/// pointer came, with the room empty beside it.
#[test]
fn a_way_backs_word_is_whole_at_rest_and_moves_nothing_as_it_lights() {
    let _en = crate::setup::tests::in_locale("en");
    for (face, fonts) in faces().into_iter().chain([("a wider regular", Some(wider_at_rest()))]) {
        let mut rig = Rig::sized(160, 50, true);
        if let Some(fonts) = fonts {
            rig.set_in(fonts);
        }
        for word in ["11 matches", "1 match", "101 matches", "111 matches", "111+ matches", "117 matches", "311", "Albums"] {
            for stepped in [true, false] {
                let head = AlbumHead { back: word.into(), title: "Titles".into(), credit: None, named: false, year: None, count: Some("11 items".into()) };
                let mut pass = |events: Vec<Event>| {
                    rig.drawn_by(events, |ui, cx| {
                        let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 2), out: BrowseShown::default() };
                        let way = WayBack { on: ONE, id: Id::new("a room's"), act: Act::SearchBack, word: &head.back, stepped };
                        album_line(&mut pen, &way, &head, None);
                        pen.out
                    })
                };
                let what = format!("{face}: {word}, stepped {stepped}");
                let _ = pass(vec![moved(AWAY)]);
                let rest = pass(Vec::new());
                let _ = pass(vec![moved(pos2(LEFT + 10.0, ONE.center()))]);
                let lit = pass(Vec::new());
                assert!(!rest.hand() && lit.hand(), "{what}");
                for (shot, stands) in [(&rest, "at rest"), (&lit, "lit")] {
                    let line = shot.line(ONE);
                    assert!(line[0].words == word && line.iter().all(|text| !text.cut), "{what}, {stands}: {line:?}");
                    let button = shot.spot(&Act::SearchBack).expect("the button");
                    assert!(near(button.max.x, AFTER_BACK + rig.word_width(word)) && line[0].rect.max.x <= button.max.x + 0.01, "{what}, {stands}: {button:?}");
                    assert!(near(line[1].rect.min.x, button.max.x + if stepped { 21.0 } else { 16.0 }), "{what}, {stands}: {line:?}");
                }
            }
        }
    }
}

// ── The page's spot ────────────────────────────────────────────────────────

/// Keep a copy's word on a page of the tests' own, drawn or not.
fn keep_word(shown: bool) -> HeadSpot {
    HeadSpot::keep(None, (SpotWords { words: "keep a copy".into(), tone: SpotTone::Accent, ticked: false, act: Some(Act::KeepWord) }, shown))
}

/// Of a line with the page's spot the count goes, then the year, then the way
/// back's word, in the cells' order, and only then its credit is cut and the
/// name, to 96 points beside the spot; with no room for that, or for all of a
/// shorter name, the spot goes and the name takes its room. A credit gives way
/// before the spot too. While the spot stands the rest of the line is what it
/// would be in a room without the spot's, and with no spot and no read-only
/// planned none is said to stand. Guards two faces that drop their pieces in
/// another order, a name cut to nothing beside a word that stands, and your own
/// server's line moved by what only a peer's has.
#[test]
fn a_line_with_the_pages_spot_gives_way_in_the_cells_order_and_the_spot_goes_last() {
    let _en = crate::setup::tests::in_locale("en");
    let rig = Rig::new();
    const SPOT: f32 = 90.0;
    let long = "The Long Way Round The Harbour At Night";
    // What stands: the count, the year, the way back's word, the name whole,
    // the spot.
    type Told = [bool; 5];
    let steps = |told: Vec<Told>| {
        let mut told = told;
        told.dedup();
        told
    };
    let line = |ui: &Ui, room: f32, name: &'static str, credit: Option<&'static str>, spot: f32| Line {
        room,
        lead: super::lead(ui, "Albums", APART),
        name,
        credit,
        year: 40.0,
        count: 60.0,
        tail: 0.0,
        spot,
    };
    for name in [long, "Dub"] {
        let in_cells = (10..=100).rev().map(|width| {
            let head = keep_doors::Head::album_page(width, "\u{25c2} Albums", name, None, " · 2019", "3 items", 11);
            let plan = keep_doors::fit_album(&head, false);
            [plan.count, plan.year, !plan.short, plan.subject == name, plan.spot]
        });
        let in_points = rig.measure(|ui| {
            let wide = studio::width_of(ui, name, strong(WORDS));
            let told = |room: i32| {
                let stands = fit(ui, &line(ui, room as f32, name, None, SPOT), false);
                assert!(!stands.tail, "{name} in {room}: no read-only");
                assert!(!stands.spot || wide <= stands.room || stands.room >= 96.0, "{name} in {room}: cut to {} beside the spot", stands.room);
                if stands.spot {
                    let without = fit(ui, &line(ui, room as f32 - SPOT, name, None, 0.0), false);
                    assert_eq!(stands, Stands { spot: true, ..without }, "{name} in {room}: the rest as in a room without the spot's");
                }
                [stands.count, stands.year, !stands.short, wide <= stands.room, stands.spot]
            };
            (60..=1400).rev().map(told).collect::<Vec<Told>>()
        });
        let (cells, points) = (steps(in_cells.collect()), steps(in_points));
        assert_eq!(points, cells, "{name}: the points' steps, then the cells'");
        assert_eq!(points.first(), Some(&[true; 5]), "{name}: all of it with the room");
        assert_eq!(points.last().map(|told| told[4]), Some(false), "{name}: and the spot gone at last: {points:?}");
    }

    let credit = "The Boukmanflow Collective";
    let credited = rig.measure(|ui| {
        let stands = |room: i32| fit(ui, &line(ui, room as f32, long, Some(credit), SPOT), false);
        let told = |stands: Stands| [stands.count, stands.year, !stands.short, stands.title.len() > long.len(), stands.spot];
        (60..=1400).rev().map(|room| told(stands(room))).collect::<Vec<Told>>()
    });
    let gone = credited.iter().position(|told| !told[3]).expect("the credit gone in the end");
    let want = [[true; 5], [false, true, true, true, true], [false, false, true, true, true], [false, false, false, true, true]];
    assert_eq!(steps(credited[..gone].to_vec()), want, "the count, the year and the word before the credit");
    assert!(credited[gone][4] && credited[gone..].iter().all(|told| !told[3]), "the credit goes with the spot up, and stays gone");
}

/// The page's spot stands 24 after what the line says before it, and whether
/// it is drawn, lit or not drawn at all moves nothing else on the line: the way
/// back, the name, the year and the count stand or are gone alike, each where
/// it was, however little room the count has. Drawn it is one control, a press
/// on it its own, and lights in the semibold with the hand; not drawn it is
/// none, and its place is blank and nobody's. Guards a count that comes into
/// the word's room as a row is held, and a line that jumps under the pointer.
#[test]
fn the_pages_spot_drawn_lit_or_hidden_leaves_the_rest_of_the_line_where_it_was() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::sized(100, 30, false);
    let mut counted = Vec::new();
    let mut said = String::from("Cassini ");
    // A letter at a time, so that some name leaves the count what it keeps
    // beside the spot and not what it keeps with none.
    for _ in 0..110 {
        said.push('r');
        let head = AlbumHead { back: "Albums".into(), title: said.clone(), credit: None, named: false, year: Some(2019), count: Some("9 items".into()) };
        let mut pass = |to: Pos2, shown: bool, press: bool| {
            let spot = keep_word(shown);
            let mut draw = |events: Vec<Event>| {
                rig.drawn_by(events, |ui, cx| {
                    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
                    let way = WayBack { on: ONE, id: Id::new("a page's back"), act: Act::LibBack, word: &head.back, stepped: false };
                    album_line(&mut pen, &way, &head, Some(&spot));
                    pen.out
                })
            };
            let _ = draw(vec![moved(to)]);
            let shot = draw(Vec::new());
            if !press {
                return shot;
            }
            let pressed = draw(vec![button(to, true)]);
            let _ = draw(vec![button(to, false)]);
            pressed
        };
        let rest = |shot: &Shot| {
            let others = shot.line(ONE).into_iter().filter(|text| text.words != "keep a copy");
            others.map(|text| (text.words, text.rect, text.cut)).collect::<Vec<_>>()
        };
        let drawn = pass(AWAY, true, false);
        let word = drawn.text("keep a copy");
        let own = drawn.spot(&Act::KeepWord).expect("the word's box");
        assert!(word.ink == pal.accent && word.font == body(13.0) && !word.cut, "{said}: at rest: {word:?}");
        let before = rest(&drawn).into_iter().filter(|(_, rect, _)| rect.min.x < own.min.x).map(|(_, rect, _)| rect.max.x).fold(0.0, f32::max);
        assert!(near(own.min.x, before + 24.0) && near(word.rect.min.x, own.min.x), "{said}: 24 after the line: {own:?} after {before}");
        let lit = pass(own.center(), true, false);
        assert!(lit.hand() && lit.text("keep a copy").font == strong(13.0) && lit.text("keep a copy").ink == pal.text, "{said}: lit");
        let hidden = pass(own.center(), false, false);
        assert!(!hidden.has("keep a copy") && !hidden.hand() && hidden.spot(&Act::KeepWord).is_none(), "{said}: not drawn, no control");
        assert_eq!(rest(&lit), rest(&drawn), "{said}: lit");
        assert_eq!(rest(&hidden), rest(&drawn), "{said}: not drawn");
        counted.push(drawn.has("9 items"));
        if counted.len() == 1 {
            assert_eq!(pass(own.center(), true, true).presses, [(own.center(), Act::KeepWord)], "its press");
            assert!(pass(own.center(), false, true).presses.is_empty(), "and nobody's where it is not drawn");
        }
    }
    counted.dedup();
    assert_eq!(counted, [true, false], "the count stood, and gave way as the name grew");
}

/// A spot looks alike on line one and, smaller, on a card: its words in the
/// regular of the size asked, in its tone, or while it is lit in the semibold
/// and the text colour; a check in its first 10 points in the same ink, the
/// words 16 in after it and at its left without one; and in too little room
/// the words are cut there, the check's room taken off. Guards a card's state
/// at line one's size, a check in another ink than its word, and a word that
/// runs on over the next card.
#[test]
fn a_spot_looks_alike_at_either_size_and_is_cut_where_its_room_ends() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new();
    let states = [(JobMark::Kept, pal.ok), (JobMark::Yours, pal.dim), (JobMark::Copying, pal.accent), (JobMark::Failed, pal.gold)];
    for (mark, tone) in states {
        let short = keep_doors::mark_words(mark);
        let long = SpotWords { words: format!("{} and what it would say in a longer language", short.words), ..short.clone() };
        let indent = if short.ticked { 16.0 } else { 0.0 };
        for (spot, cut) in [(&short, false), (&long, true)] {
            for size in [WORDS, 12.5] {
                for hot in [false, true] {
                    let what = format!("{mark:?} at {size}, lit {hot}, cut {cut}");
                    let shot = rig.drawn_by(Vec::new(), |ui, cx| {
                        let at = pos2(LEFT, studio::caps_mid(ui, ONE, &body(size)));
                        spot_look(ui, at, spot, size, 96.0, hot, cx.pal);
                        BrowseShown::default()
                    });
                    let (ink, font) = if hot { (pal.text, strong(size)) } else { (tone, body(size)) };
                    let word = shot.text(&spot.words);
                    assert!(near(word.rect.min.x, LEFT + indent) && word.font == font && word.ink == ink, "{what}: {word:?}");
                    assert!(word.cut == cut && near(word.wrap, 96.0 - indent), "{what}: {word:?}");
                    let check = shot.inked_in(egui::Rect::from_x_y_ranges(LEFT..=LEFT + 10.0, ONE));
                    assert_eq!(check.iter().map(|(.., ink)| *ink).collect::<Vec<_>>(), if spot.ticked { vec![ink] } else { Vec::new() }, "{what}: {check:?}");
                }
            }
        }
    }
}

// ── Keep a copy's marks ────────────────────────────────────────────────────

/// Everything a copy can stand at.
const MARKS: [JobMark; 9] = [
    JobMark::Waiting,
    JobMark::Copying,
    JobMark::Stopping,
    JobMark::Kept,
    JobMark::Yours,
    JobMark::Failed,
    JobMark::Stopped,
    JobMark::Refused,
    JobMark::Cancelled,
];

/// Each way a copy stands has its mark and its ink, and by the two egui tells
/// apart what the cells do by their glyph and its token, and nothing more:
/// one coming over, in the accent, from one that stops, dim. Guards a mark
/// added to one face alone, or in another token there.
#[test]
fn a_copys_mark_and_its_ink_tell_what_the_cells_glyph_and_token_tell() {
    use crate::gui::keep::{mark_glyph, mark_style};
    let pal = Pal::now();
    let of = |mark| (job_shape(mark), job_ink(mark, &pal));
    let want = [
        (CopyShape::Clock, pal.dim),
        (CopyShape::Down, pal.accent),
        (CopyShape::Down, pal.dim),
        (CopyShape::Check, pal.ok),
        (CopyShape::Check, pal.dim),
        (CopyShape::Bang, pal.gold),
        (CopyShape::Bang, pal.gold),
        (CopyShape::Bang, pal.gold),
        (CopyShape::Cross, pal.dim),
    ];
    assert_eq!(MARKS.map(of), want);
    for (one, other) in MARKS.iter().flat_map(|one| MARKS.iter().map(move |other| (*one, *other))) {
        let (a, b) = (of(one), of(other));
        assert_eq!(a.0 == b.0, mark_glyph(one) == mark_glyph(other), "{one:?} and {other:?}: the mark");
        assert_eq!(a.1 == b.1, mark_style(one) == mark_style(other), "{one:?} and {other:?}: the ink");
    }
}

/// Row `k`'s lead slot, in a room that keeps two lines for strips.
fn lead(k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(LEFT..=LEFT + 20.0, low_row(k))
}

/// What a pass painted in row `k`'s lead, and not what fills the row.
fn led(shot: &Shot, k: usize) -> Vec<Shape> {
    let inside = |shape: &&Shape| lead(k).contains_rect(shape.visual_bounding_rect());
    shot.full.shapes.iter().map(|clipped| &clipped.shape).filter(inside).cloned().collect()
}

/// What `draw` alone paints on the middle of row `k`'s lead.
fn alone(k: usize, draw: impl Fn(&Ui, Pos2)) -> Vec<Shape> {
    let shot = Rig::new().drawn_by(Vec::new(), |ui, _| {
        draw(ui, lead(k).center());
        BrowseShown::default()
    });
    led(&shot, k)
}

/// The mark alone of a copy that stands at `mark`, on row `k`.
fn worn(k: usize, mark: JobMark) -> Vec<Shape> {
    alone(k, |ui, at| studio::copy_mark(ui, at, job_shape(mark), job_ink(mark, &Pal::now())))
}

/// Nine songs, and nine folders, a row for each of [`MARKS`].
fn songs_and_folders() -> [(&'static str, &'static [Entry]); 2] {
    let folder = |k: usize| Entry::Dir { label: format!("Demos {k}"), path: format!("music/Demos {k}") };
    [("a song", kept((0..9).map(|k| file(&format!("{k}.mp3"))).collect())), ("a folder", kept((0..9).map(folder).collect()))]
}

/// `entries` on view in Files, from the top, each with the mark of its place.
fn marked(entries: &'static [Entry]) -> Rows<'static> {
    let marks = MARKS.map(Some).to_vec();
    Rows { list: List::Files, words: None, marks, ..hits(entries, Places::After(0), Vec::new()) }
}

/// A row leads with its copy's mark, on the middle of its lead's 20 points,
/// in its own token however the row stands: at rest, under the cursor's
/// ring, and with the pointer on its name or on the mark, where the row
/// lights and the mark does not. A folder with one has no outline under it;
/// the playing song's triangle stands in any mark's place; and a row whose
/// copy says nothing leads as it always did. The marks are the rows' on view,
/// not the list's. Guards a mark over a folder's outline, one that takes the
/// text colour with its row, and the marks of a list scrolled down worn a
/// page too high.
#[test]
fn a_row_leads_with_its_copys_mark_in_its_token_however_it_stands() {
    let pal = Pal::now();
    let mut rig = Rig::new();
    for (what, entries) in songs_and_folders() {
        for (k, mark) in MARKS.into_iter().enumerate() {
            let own = worn(k, mark);
            assert!(!own.is_empty(), "{mark:?}: it is drawn");
            let (on_name, on_mark) = (pos2(LEFT + 60.0, low_row(k).center()), lead(k).center());
            for (cursor, at, lit) in [(None, AWAY, false), (Some(k), AWAY, true), (None, on_name, true), (None, on_mark, true), (Some(k), on_mark, true)] {
                let rows = || Rows { cursor, ..marked(entries) };
                let _ = listed(&mut rig, vec![moved(at)], &rows);
                let shot = listed(&mut rig, Vec::new(), &rows);
                let what = format!("{what}, {mark:?}, the cursor {cursor:?}, the pointer at {at:?}");
                assert_eq!(led(&shot, k), own, "{what}");
                assert_eq!(shot.fills(pal.raised).iter().any(|rect| rect.contains(on_name)), lit, "{what}: the row's own light");
            }
        }
        let outline = |k: usize| if what == "a folder" { alone(k, |ui, at| studio::icon(ui, at, Icon::Folder, Pal::now().dim)) } else { Vec::new() };
        let _ = listed(&mut rig, vec![moved(AWAY)], &|| marked(entries));
        for (marks, says) in [(Vec::new(), "none at all"), (vec![Some(JobMark::Kept), None], "none here"), (vec![Some(JobMark::Kept)], "fewer than the rows")] {
            let shot = listed(&mut rig, Vec::new(), &|| Rows { marks: marks.clone(), ..marked(entries) });
            assert_eq!(led(&shot, 1), outline(1), "{what}: {says}");
        }
        let shot = listed(&mut rig, Vec::new(), &|| Rows { first: 3, visible: 2, marks: vec![Some(JobMark::Failed), None], ..marked(entries) });
        assert_eq!((led(&shot, 0), led(&shot, 1)), (worn(0, JobMark::Failed), outline(1)), "{what}: the rows on view");
    }
    let [(_, songs), _] = songs_and_folders();
    let shot = listed(&mut rig, Vec::new(), &|| Rows { playing: Some("3.mp3"), ..marked(songs) });
    let triangle = alone(3, |ui, at| studio::pointer(ui, at - vec2(0.5, 0.0), Pal::now().ok));
    assert_eq!((led(&shot, 3), led(&shot, 2)), (triangle, worn(2, MARKS[2])), "the playing song's triangle, and no mark");
}

/// The pointer on a mark hangs its words after the dwell, alone: no glyph
/// before them, and no key after them while key hints are on. The tooltip
/// hangs 4 under the row on the middle of the lead, not of the row. The mark
/// is no control: the row under it stays lit, with the hand and a song's
/// verbs, a press there opens it as one on its name does, a right press opens
/// a song's sheet, and the dumps list the controls they list with no mark.
/// Guards the cells' "× cancelled", and a mark that takes its row's press.
#[test]
fn a_marks_tooltip_is_its_words_alone_and_its_row_works_under_it() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let said = ["waiting", "copying\u{2026}", "stopping\u{2026}", "kept", "yours", "failed", "stopped", "refused", "cancelled"];
    let mut rig = Rig::new();
    for (what, entries) in songs_and_folders() {
        let rows = || marked(entries);
        for (k, (mark, words)) in MARKS.into_iter().zip(said).enumerate() {
            let what = format!("{what}, {mark:?}");
            let at = lead(k).center();
            for hints in [false, true] {
                rig.key_hints = hints;
                let _ = listed(&mut rig, vec![moved(AWAY)], &rows);
                let _ = listed(&mut rig, vec![moved(at)], &rows);
                let shot = listed(&mut rig, Vec::new(), &rows);
                assert!(shot.tip().is_none() && shot.out.wake.is_some(), "{what}: the dwell first, and the pass it asks for");
                rig.dwell();
                let shot = listed(&mut rig, Vec::new(), &rows);
                assert_eq!(shot.tip().as_deref(), Some(words), "{what}, key hints {hints}");
                let tip = shot.out.tip.expect("its box");
                assert!(near(tip.min.y, low_row(k).max + 4.0) && (tip.center().x - at.x).abs() <= 1.0, "{what}: under the lead: {tip:?}");
            }
            let shot = listed(&mut rig, Vec::new(), &rows);
            let name = &shot.line(low_row(k))[0];
            assert!(shot.hand() && name.font == strong(13.0), "{what}: the row lit under it: {name:?}");
            assert!(shot.fills(pal.raised).contains(&egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, low_row(k))), "{what}: and raised");
            let bare = listed(&mut rig, Vec::new(), &|| Rows { marks: Vec::new(), ..rows() });
            assert_eq!(shot.out.spots, bare.out.spots, "{what}: the controls listed, its verbs among them");
            let _ = listed(&mut rig, Vec::new(), &rows);
            let shot = listed(&mut rig, vec![button(at, true)], &rows);
            assert_eq!(shot.presses, [(at, Act::PaneRow(List::Files, k, RowVerb::Open))], "{what}: a press opens the row");
            let _ = listed(&mut rig, vec![button(at, false)], &rows);
            let shot = listed(&mut rig, vec![right(at, true)], &rows);
            let sheet = what.starts_with("a song").then_some((at, Act::More(Tab::Files, k)));
            assert_eq!(shot.contexts, sheet.into_iter().collect::<Vec<_>>(), "{what}: a right press");
            let _ = listed(&mut rig, vec![right(at, false)], &rows);
        }
    }
}

/// A tooltip hangs from a mark that is drawn, and that the pointer works.
/// None on the playing song's row, whose triangle stands in the mark's
/// place, nor on a row with no mark. None under a dialog or a popup, though
/// it stand elsewhere: the track sheet, the server menu, quick config; and
/// none where a layer of the cells' lies over the lead, though the rest of
/// the row is its own, nor under the quit's gate's box, which lies over this
/// one. The mark is drawn under every one of them. egui alone hovers through
/// all of these: without the gate the tooltip came up over the dialog.
#[test]
fn a_marks_tooltip_hangs_only_where_the_pointer_works_the_mark() {
    let _en = crate::setup::tests::in_locale("en");
    let [(_, songs), _] = songs_and_folders();
    let at = lead(3).center();
    // What hangs after the dwell with the pointer on the fourth row's lead,
    // or is still to come.
    let hangs = |rig: &mut Rig, rows: &dyn Fn() -> Rows<'static>| {
        let _ = listed(rig, vec![moved(at)], rows);
        let _ = listed(rig, Vec::new(), rows);
        rig.dwell();
        let shot = listed(rig, Vec::new(), rows);
        assert!(shot.tip().is_none() || shot.out.wake.is_none());
        (shot.tip().or(shot.out.wake.map(|_| "to come".into())), led(&shot, 3))
    };
    let own = worn(3, JobMark::Kept);
    let rows = || marked(songs);
    assert_eq!(hangs(&mut Rig::new(), &rows), (Some("kept".into()), own.clone()));
    assert_eq!(hangs(&mut Rig::new(), &|| Rows { playing: Some("3.mp3"), ..rows() }).0, None, "the playing song's");
    assert_eq!(hangs(&mut Rig::new(), &|| Rows { marks: vec![Some(JobMark::Kept); 3], ..rows() }).0, None, "a row with no mark");

    type Up = fn(&mut Gui);
    let states: [(&str, Up, bool); 5] = [
        ("nothing up", |_| {}, true),
        ("the quit's gate", |gui| gui.device.quit_gate = true, false),
        ("the track sheet", |gui| {
            gui.act(Act::NowMore);
        }, false),
        ("the server menu", |gui| {
            gui.act(Act::SrvMenu);
        }, false),
        ("quick config", |gui| {
            gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        }, false),
    ];
    for (what, up, works) in states {
        let mut rig = Rig::new();
        let mut gui = middle::tests::frame_gui(3);
        gui.queue_open = true;
        gui.app.now_playing = songs.first().and_then(|song| match song {
            Entry::Track { track, .. } => Some((**track).clone()),
            _ => None,
        });
        gui.ui.pointer = Some(rig.cells.under(at));
        up(&mut gui);
        drawn(&mut gui);
        assert_eq!(gui.modal_open() || gui.servers.drop_open, what != "nothing up", "{what} is up");
        hosted(&mut rig, &gui);
        assert_eq!(hangs(&mut rig, &rows), (works.then(|| "kept".into()), own.clone()), "{what}");
    }

    // A layer over the leads, and one that leaves the right of them.
    for (from, works) in [(LEFT + 20.0, false), (LEFT + 12.0, false), (LEFT + 8.0, true)] {
        let mut rig = Rig::new();
        rig.live = Some(vec![egui::Rect::from_min_max(pos2(from, 0.0), pos2(ROWS_END, 480.0))]);
        assert_eq!(hangs(&mut rig, &rows), (works.then(|| "kept".into()), own.clone()), "the cells' up to {from}");
    }
}

/// A mark that lands under a pointer at rest on its row's lead, as the
/// server's answer does, asks for the pass that hovers it, and its tooltip
/// comes a dwell later with no move. As the copy goes on the tooltip says how
/// it stands now, at once, and it goes with the mark. One that lands beside
/// the pointer asks for nothing. Guards a tooltip that never came until the
/// hand moved.
#[test]
fn a_mark_that_lands_under_a_still_pointer_has_its_tooltip() {
    let _en = crate::setup::tests::in_locale("en");
    let [(_, songs), _] = songs_and_folders();
    let wearing = |mark: Option<JobMark>| move || Rows { marks: vec![mark; 9], ..marked(songs) };
    let mut rig = Rig::new();
    for _ in 0..2 {
        let _ = listed(&mut rig, vec![moved(lead(2).center())], &wearing(None));
    }
    let shot = listed(&mut rig, Vec::new(), &wearing(None));
    assert!(!shot.fresh && shot.out.wake.is_none(), "no mark: nothing owed");
    assert!(listed(&mut rig, Vec::new(), &wearing(Some(JobMark::Copying))).fresh, "it landed there");
    let shot = listed(&mut rig, Vec::new(), &wearing(Some(JobMark::Copying)));
    assert_eq!((shot.fresh, shot.out.wake), (false, Some(crate::kit::TIP_DELAY)), "its dwell begun");
    rig.dwell();
    for (mark, words) in [(Some(JobMark::Copying), Some("copying\u{2026}")), (Some(JobMark::Kept), Some("kept")), (None, None)] {
        assert_eq!(listed(&mut rig, Vec::new(), &wearing(mark)).tip().as_deref(), words, "{mark:?}");
    }

    for _ in 0..2 {
        let _ = listed(&mut rig, vec![moved(pos2(LEFT + 60.0, low_row(2).center()))], &wearing(None));
    }
    let shot = listed(&mut rig, Vec::new(), &wearing(Some(JobMark::Copying)));
    assert!(!shot.fresh && shot.out.wake.is_none(), "the pointer on the name: nothing owed");
}

// ── Rows by a map, and rows with words of their own ────────────────────────

/// Row `k`'s line in a room that keeps two lines for strips.
fn low_row(k: usize) -> Rangef {
    let top = 120.0 + 20.0 * k as f32;
    Rangef::new(top, top + 20.0)
}

/// The next pass of `rows` alone, drawn by the pen as a room that keeps two
/// lines for strips has it.
fn listed(rig: &mut Rig, events: Vec<Event>, rows: &dyn Fn() -> Rows<'static>) -> Shot {
    rig.drawn_by(events, |ui, cx| {
        let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 2), out: BrowseShown::default() };
        pen.rows(&rows(), 7_u64);
        pen.out
    })
}

/// `entries` for as long as the test process runs: rows that borrow them are
/// made anew for every pass.
fn kept(entries: Vec<Entry>) -> &'static [Entry] {
    Vec::leak(entries)
}

/// Rows of Search's, every one of them on view.
fn hits(entries: &'static [Entry], places: Places, said: Vec<RowSaid<'static>>) -> Rows<'static> {
    let visible = match &places {
        Places::After(_) => entries.len(),
        Places::At(places) => places.len(),
    };
    let words = Some(RowWords::Said(said));
    let marks = Vec::new();
    Rows { list: List::Search, entries, places, first: 0, visible, cursor: None, playing: None, verbs: true, words, marks, nothing_matched: false }
}

fn said(name: &'static str, aside: Option<Aside>, detail: Option<&str>) -> RowSaid<'static> {
    RowSaid { name: name.into(), aside, detail: detail.map(str::to_string) }
}

/// A song of the file `path`, three minutes long.
fn file(path: &str) -> Entry {
    let metadata = crate::api::types::TrackMetadata { duration: Some(180.0), ..Default::default() };
    Entry::Track { label: path.into(), track: Box::new(crate::api::types::Track { filepath: path.into(), metadata }) }
}

/// Where a list hides some of its pane's entries, its rows close up over
/// them, and each is its own entry's wherever a press, a right press, a verb
/// or the dumps name it; a list no longer than its rows has no thumb,
/// however many more its pane holds. A row that came to stand for another
/// entry between the pass that drew it and the press is nobody's. Guards
/// Search's menu with a class switched off in its middle, where a press on
/// the second row opened the class that was not there.
#[test]
fn rows_that_stand_for_some_of_a_panes_entries_act_on_their_own() {
    use crate::tui::app::{SearchClass, SearchNode};
    let pal = Pal::now();
    let class = |(class, label): (SearchClass, &str)| Entry::Search { label: label.into(), detail: "9".into(), node: SearchNode::Class(class) };
    let names = ["Artists", "Albums", "Titles", "Files", "Lyrics"];
    let classes = [SearchClass::Artists, SearchClass::Albums, SearchClass::Titles, SearchClass::Files, SearchClass::Lyrics];
    let menu = kept(classes.into_iter().zip(names).map(class).collect());
    let shown = |on: &'static [usize]| move || hits(menu, Places::At(on.to_vec()), on.iter().map(|at| said(names[*at], None, None)).collect());
    let opens = |at: usize| Act::PaneRow(List::Search, at, RowVerb::Open);

    let mut rig = Rig::new();
    let shot = listed(&mut rig, Vec::new(), &shown(&[0, 2, 4]));
    let drawn: Vec<String> = (0..4).flat_map(|k| shot.line(low_row(k))).map(|text| text.words).collect();
    assert_eq!(drawn, ["Artists", "Titles", "Lyrics"], "closed up");
    let boxes = |k: usize| egui::Rect::from_x_y_ranges(LEFT..=ROWS_END, low_row(k));
    assert_eq!(shot.out.spots, [(boxes(0), opens(0)), (boxes(1), opens(2)), (boxes(2), opens(4))], "each its own entry's");
    assert!(thumbs(&shot, &pal).is_empty(), "three rows of three");
    let at = pos2(LEFT + 60.0, low_row(1).center());
    let _ = listed(&mut rig, vec![moved(at)], &shown(&[0, 2, 4]));
    let press = vec![button(at, true), button(at, false)];
    assert_eq!(listed(&mut rig, press.clone(), &shown(&[0, 2, 4])).presses, [(at, opens(2))], "a press on the second");
    assert!(listed(&mut rig, press.clone(), &shown(&[0, 1, 2, 4])).presses.is_empty(), "a class came back there as it was pressed");
    assert_eq!(listed(&mut rig, press, &shown(&[0, 1, 2, 4])).presses, [(at, opens(1))], "and its own once it has stood there");

    // From a place on: the second row of the view is the third of the list.
    let shot = listed(&mut rig, Vec::new(), &|| Rows { first: 1, visible: 2, ..shown(&[0, 2, 4])() });
    assert_eq!(shot.out.spots.iter().map(|(_, act)| act.clone()).take(2).collect::<Vec<_>>(), [opens(2), opens(4)]);
    assert_eq!(thumbs(&shot, &pal).len(), 1, "two rows of three");

    let songs = kept(vec![Entry::Parent, file("a/1.mp3"), file("a/2.mp3"), file("a/3.mp3")]);
    let tracks = || hits(songs, Places::At(vec![0, 2, 3]), vec![said("..", None, None), said("2.mp3", None, None), said("3.mp3", None, None)]);
    let _ = listed(&mut rig, vec![moved(at)], &tracks);
    let shot = listed(&mut rig, vec![right(at, true), right(at, false)], &tracks);
    assert_eq!(shot.contexts, [(at, Act::More(Tab::Search, 2))], "its sheet");
    let verbs: Vec<Act> = shot.out.spots[2..6].iter().map(|(_, act)| act.clone()).collect();
    let verb = |verb| Act::PaneRow(List::Search, 2, verb);
    assert_eq!(verbs, [verb(RowVerb::Now), verb(RowVerb::Next), verb(RowVerb::Queue), Act::More(Tab::Search, 2)], "and its verbs");
}

/// What a class found stands at its row's right as a length does, dim in the
/// monospace, 8 in, on the name's baseline, however the row stands; and the
/// class's name runs to 8 points before it, no room kept for a length no
/// class has. Guards a count that lights with its row, and a long class name
/// cut short of an empty column.
#[test]
fn a_rows_detail_stands_where_a_length_does_and_its_name_runs_up_to_it() {
    use crate::tui::app::{SearchClass, SearchNode};
    let pal = Pal::now();
    let long = "A class whose name is as long as no class of any language of ours is, so that it runs on";
    let of = |class| Entry::Search { label: "Titles".into(), detail: "30".into(), node: SearchNode::Class(class) };
    let menu = kept(vec![of(SearchClass::Titles), of(SearchClass::Lyrics)]);
    let rows = || hits(menu, Places::After(0), vec![said("Titles", None, Some("30+")), said(long, None, Some("7"))]);
    let mut rig = Rig::new();
    let mut rest = Vec::new();
    for at in [AWAY, pos2(LEFT + 60.0, low_row(0).center()), pos2(LEFT + 60.0, low_row(1).center())] {
        let _ = listed(&mut rig, vec![moved(at)], &rows);
        let shot = listed(&mut rig, Vec::new(), &rows);
        let lines = [0, 1].map(|k| shot.line(low_row(k)));
        for (line, says) in lines.iter().zip(["30+", "7"]) {
            let [name, detail] = &line[..] else { panic!("a name and a count: {line:?}") };
            assert_eq!((detail.words.as_str(), &detail.font, detail.ink), (says, &mono(12.0), pal.dim));
            assert!(near(detail.rect.max.x, ROWS_END - 8.0) && near(detail.baseline, name.baseline), "{says}: {detail:?}");
        }
        assert!(!lines[0][0].cut, "a short name whole");
        let name = &lines[1][0];
        let before = ROWS_END - 8.0 - rig.width("7", mono(12.0)) - 8.0;
        assert!(name.cut && near(name.wrap, (before - LEFT - 24.0).floor()), "up to 8 before its count: {name:?}");
        let details = lines.map(|line| line[1].rect);
        rest.push(details);
        assert_eq!(details, rest[0], "nothing moves as a row lights");
    }
}

/// What stands after a hit's name stands back, dim in the regular, where the
/// name ends in the semibold, so it does not move as the row lights: whole
/// where there is room, else cut at its end. A hit is said by the words it is
/// handed and never by its label. A file's folder gives way from its head
/// instead, and is cut once for the row at rest and under the pointer, to the
/// room its verbs leave; where the file's name leaves it next to nothing
/// there it has the row's, and the verbs cover its end. Either way what of
/// it shows stands still as the pointer comes. Guards a folder that says
/// "music/…" of every file, and one that slides along its row under the
/// hand.
#[test]
fn what_stands_after_a_hits_name_stands_still_and_a_folder_gives_way_from_its_head() {
    let pal = Pal::now();
    let mut rig = Rig::new();
    let album = LibraryNode::Album {
        name: "Cassini (Remastered)".into(),
        artist: Some("Vela".into()),
        album_artist: Default::default(),
        year: Some(2019),
        compilation: false,
    };
    let path = "music/The Boukmanflow Collective/The Long Way Round The Harbour/Disc 2/01.flac";
    let (folder, _) = path.rsplit_once('/').unwrap();
    // A name that leaves a folder less than 96 points beside the verbs.
    let sep = " · ";
    let beside = 408.0 - 8.0 - AFTER_BACK;
    let mut name = String::from("01 ");
    while beside - rig.width(&name, strong(13.0)) - rig.width(sep, body(13.0)) >= 90.0 {
        name.push('a');
    }
    let name: &'static str = name.leak();
    let wide = "A line of a song that goes on and on past the end of any row of this room there is, and then goes on";
    let entries = kept(vec![Entry::Node { label: "Cassini (Remastered) (2019)".into(), node: album }, file("b.mp3"), file("c.mp3"), file(path), file("music/Vela/02.flac"), file("d.mp3")]);
    let rows = || {
        let folder_of = |folder: &str| Some(Aside::Folder(folder.into()));
        let words = |words: &str| Some(Aside::Words(words.into()));
        let said = vec![
            said("Cassini (Remastered)", words("Vela · 2019"), None),
            said("Vela - Probe", words(wide), None),
            said("Vela - Alone", None, None),
            said("01.flac", folder_of(folder), None),
            said("02.flac", folder_of("music/Vela"), None),
            said(name, folder_of(folder), None),
        ];
        hits(entries, Places::After(0), said)
    };
    let _ = listed(&mut rig, vec![moved(AWAY)], &rows);
    let shot = listed(&mut rig, Vec::new(), &rows);
    let rest = [0, 1, 2, 3, 4, 5].map(|k| shot.line(low_row(k)));
    // A song's row ends with its length.
    let aside = |line: &[Drawn]| line[1].clone();
    let after = |name: &str| AFTER_BACK + rig.width(name, strong(13.0)).max(rig.width(name, body(13.0)));
    for (line, name) in rest.iter().zip(["Cassini (Remastered)", "Vela - Probe", "Vela - Alone", "01.flac", "02.flac", name]) {
        assert_eq!((line[0].words.as_str(), &line[0].font, line[0].ink), (name, &body(13.0), pal.text));
        if name != "Vela - Alone" {
            let aside = aside(line);
            assert_eq!((&aside.font, aside.ink), (&body(13.0), pal.dim), "{name}");
            assert!(near(aside.rect.min.x, after(name)) && near(aside.baseline, line[0].baseline), "{name}: {aside:?}");
        }
    }
    assert_eq!((aside(&rest[0]).words.as_str(), rest[0].len()), (" · Vela · 2019", 2), "an album has no length");
    assert_eq!(rest[2].iter().map(|text| text.words.as_str()).collect::<Vec<_>>(), ["Vela - Alone", "3:00"], "nothing to say after it");
    let line = aside(&rest[1]);
    let ends = ROWS_END - 8.0 - rig.width("99:59", mono(12.0)) - 8.0;
    assert!(line.cut && line.words == format!("{sep}{wide}") && near(line.wrap, ((ends - AFTER_BACK).floor() - (after("Vela - Probe") - AFTER_BACK)).floor()), "cut at its end: {line:?}");
    let tail = |drawn: &Drawn| drawn.words.strip_prefix(&format!("{sep}\u{2026}")).map(str::to_string);
    for (k, end) in [(3, 400.0), (5, ends)] {
        let drawn = aside(&rest[k]);
        let tail = tail(&drawn).unwrap_or_else(|| panic!("its tail behind an ellipsis: {drawn:?}"));
        assert!(folder.ends_with(&tail) && !drawn.cut && drawn.rect.max.x <= end && drawn.rect.max.x > end - 16.0, "{k}: to {end}: {drawn:?}");
    }
    assert_eq!(aside(&rest[4]).words, " · music/Vela", "whole where it fits");

    for (k, at_rest) in rest.iter().enumerate() {
        let at = pos2(LEFT + 60.0, low_row(k).center());
        let _ = listed(&mut rig, vec![moved(at)], &rows);
        let lit = listed(&mut rig, Vec::new(), &rows).line(low_row(k));
        assert_eq!((&lit[0].font, lit[0].ink), (&strong(13.0), pal.text), "{k}: lit");
        if k == 2 {
            continue;
        }
        let (was, is) = (aside(at_rest), aside(&lit));
        assert_eq!((is.words.as_str(), is.ink, is.rect.min), (was.words.as_str(), was.ink, was.rect.min), "{k}: where it stood");
        let covered = [1, 5].contains(&k);
        assert!(if covered { is.cut && is.rect.max.x <= 400.0 } else { is.rect == was.rect }, "{k}: {is:?}, at rest {was:?}");
    }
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
