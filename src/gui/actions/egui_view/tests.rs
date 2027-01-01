//! The sheet's face, alone: its geometry from the model's counts, and the
//! face drawn headless over a view built by hand, in a context of its own
//! styled and timed as the chrome runs it, over a window of 8 by 16 points
//! a cell. Every measure is taken from the face in use: the sheet is set in
//! the system's UI face, which is not Segoe UI on every machine.

use egui::epaint::{CornerRadius, Shape};
use egui::{Event, FullOutput, RawInput, Stroke, ViewportId};
use rust_i18n::t;

use super::*;
use crate::api::types::JobMark;
use crate::gui::actions::{RowView, SheetAction};
use crate::gui::keep::{LineTone, LinkLine};
use crate::kit::ListView;
use crate::setup::tests::in_locale;

/// A window of `w` by `h` points at 100 %, 8 by 16 points a cell.
fn cells(w: f32, h: f32) -> Cells {
    let grid = ratatui::layout::Rect::new(0, 0, (w / 8.0) as u16, (h / 16.0) as u16);
    Cells { points: Rect::from_min_size(Pos2::ZERO, vec2(w, h)), grid, ppp: 1.0 }
}

/// One of the sheet's rows as the view words it: live, in `tone`.
fn row(action: SheetAction, tone: RowTone) -> RowView {
    RowView { action, words: action.label(), tone, live: true, lead: None, plugin: None, job: None }
}

/// The TrackSheet board's sheet: Cassini VI on your own server, rated 7 on
/// the wire (three and a half stars), its key, tempo and lyrics, its cover
/// named, five rows, the cursor on Play now as the sheet opens.
fn cassini() -> SheetView {
    use SheetAction::{AddEnd, AddNext, AddPlaylist, Info, PlayNow};
    SheetView {
        head: Head {
            title: "Cassini VI".into(),
            byline: "Vela \u{b7} Cassini".into(),
            spec: "FLAC \u{b7} 898 kbps \u{b7} 44.1 kHz \u{b7} 3:21".into(),
            art: Some("cassini.jpg".into()),
        },
        badges: Badges {
            rating: Some(7),
            facts: vec![Badge::Figures("\u{266a} 11B".into()), Badge::Figures("96 BPM".into()), Badge::Words("Lyrics".into())],
            from: None,
        },
        rows: [PlayNow, AddNext, AddEnd, AddPlaylist, Info].map(|action| row(action, RowTone::Text)).to_vec(),
        cursor: Some(0),
        layer: Layer::None,
        lead: false,
    }
}

/// The PeerRecs board's lead form: Escape Velocity from Nightjar, online,
/// no cover and no stars, its four rows (Preview, its clip idle, then Get
/// it, Open elsewhere… and Copy title), the cursor on Get it as it opens.
fn escape_velocity() -> SheetView {
    use SheetAction::{CopyTitle, GetIt, OpenElsewhere, Preview};
    let mut preview = row(Preview, RowTone::Text);
    preview.lead = Some(Clip::Idle);
    SheetView {
        head: Head {
            title: "Escape Velocity".into(),
            byline: "The Hohmann Transfer \u{b7} Burn".into(),
            spec: "4:12".into(),
            art: None,
        },
        badges: Badges { rating: None, facts: Vec::new(), from: Some(("Nightjar".into(), true)) },
        rows: vec![preview, row(GetIt(0), RowTone::Accent), row(OpenElsewhere, RowTone::Text), row(CopyTitle, RowTone::Text)],
        cursor: Some(1),
        layer: Layer::None,
        lead: true,
    }
}

/// A cover `side` pixels square, decoded.
fn picture(side: u32) -> Art {
    Art::from_rgb(side, side, vec![120; (side * side * 3) as usize]).expect("a picture")
}

fn moved(at: Pos2) -> Event {
    Event::PointerMoved(at)
}

/// A pass's input over `cells`, at their pixels a point.
fn input(cells: Cells, time: f64, events: Vec<Event>) -> RawInput {
    let mut input = RawInput { screen_rect: Some(cells.points), time: Some(time), events, ..Default::default() };
    input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(cells.ppp);
    input
}

/// A text a pass drew: its words, where, the face and the ink of its first
/// run, where its line's own letters stand on their baseline, and whether
/// it was cut.
#[derive(Clone, Debug)]
struct Drawn {
    words: String,
    rect: Rect,
    font: FontId,
    ink: Color32,
    baseline: f32,
    cut: bool,
}

/// What a pass of the face drew and gave, and where its geometry stood.
struct Shot {
    shown: SheetShown,
    geom: SheetGeom,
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
                    // A letter of another face stands on that face's
                    // baseline: the line's is its Latin letters', or its
                    // Cyrillic ones' (a mark before them, a tick, may be
                    // another face's).
                    let glyphs = &row.row.glyphs;
                    let own = |g: &&egui::epaint::text::Glyph| g.chr.is_alphabetic() && u32::from(g.chr) < 0x2e80;
                    let glyph = glyphs.iter().find(|g| g.chr.is_ascii_alphanumeric()).or_else(|| glyphs.iter().find(own)).or(glyphs.first())?;
                    Some(Drawn {
                        words: t.galley.text().to_string(),
                        rect: Rect::from_min_size(t.pos, t.galley.size()),
                        font: format.font_id.clone(),
                        ink: format.color,
                        baseline: t.pos.y + row.pos.y + glyph.pos.y,
                        cut: t.galley.elided,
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

    /// The texts whose middle stands in `band`, from the left.
    fn on(&self, band: Rect) -> Vec<Drawn> {
        let mut on: Vec<Drawn> = self.texts().into_iter().filter(|d| band.contains(d.rect.center())).collect();
        on.sort_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x));
        on
    }

    /// The rects filled in `color` with no picture, and their corners.
    fn fills(&self, color: Color32) -> Vec<(Rect, CornerRadius)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill == color && r.blur_width == 0.0 && r.fill_texture_id() == egui::TextureId::default() => {
                    Some((r.rect, r.corner_radius))
                }
                _ => None,
            })
            .collect()
    }

    /// The boxes stroked with `stroke`.
    fn outlined(&self, stroke: Stroke) -> Vec<Rect> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.stroke == stroke => Some(r.rect),
                _ => None,
            })
            .collect()
    }

    /// The blurred rects, the shadows, with their fills.
    fn shadows(&self) -> Vec<(Rect, Color32)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.blur_width > 0.0 => Some((r.rect, r.fill)),
                _ => None,
            })
            .collect()
    }

    /// The pictures drawn, with their corners.
    fn pictures(&self) -> Vec<(Rect, CornerRadius)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => Some((r.rect, r.corner_radius)),
                _ => None,
            })
            .collect()
    }

    /// The strokes of lines drawn, by their middles and inks.
    fn segments(&self) -> Vec<(Pos2, Color32)> {
        self.full
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, stroke } => Some((points[0] + (points[1] - points[0]) / 2.0, stroke.color)),
                _ => None,
            })
            .collect()
    }

    /// Whether the pass asked for the hand.
    fn hand(&self) -> bool {
        self.full.platform_output.cursor_icon == egui::CursorIcon::PointingHand
    }

    /// The marks standing in `rect`, no words: a bar of the pause mark, the
    /// play mark's triangle or a ring, each with its ink.
    fn marks(&self, rect: Rect) -> Vec<(&'static str, Color32)> {
        self.full
            .shapes
            .iter()
            .filter(|clipped| rect.contains(clipped.shape.visual_bounding_rect().center()))
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(r) if r.blur_width == 0.0 && r.rect.width() < rect.width() => Some(("bar", r.fill)),
                Shape::Path(path) if path.closed => Some(("triangle", path.fill)),
                Shape::Circle(circle) => Some(("ring", circle.stroke.color)),
                _ => None,
            })
            .collect()
    }
}

/// Passes of the face over one context, a tenth of a second apart, over a
/// window of `cells`, all of it live unless a test says otherwise.
struct Rig {
    ctx: egui::Context,
    /// A context in the same faces, for a test to measure in: a pass of the
    /// face's own would lose what its last one laid out.
    ruler: egui::Context,
    cells: Cells,
    /// The layer's live cells, in points, where a test leaves it only some.
    live: Option<Vec<Rect>>,
    /// Peer recs' band row, in cells, where the windows are held under it.
    held: Option<ratatui::layout::Rect>,
    /// The model's view over the picker's names, which the slot windows
    /// (`ActionsUi.pick_view`).
    pick: ListView,
    /// The model's view over Song Info's facts (`ActionsUi.info_view`).
    info: ListView,
    /// Open elsewhere's lines, while its list hangs from the sheet's row,
    /// and the model's view over them (`LinksUi.view`).
    links: Option<LinksView>,
    hung: ListView,
    /// What the input method composes.
    composition: String,
    key_hints: bool,
    time: f64,
    /// The face's area has been laid out once: egui's first pass of a new
    /// area only sizes it, drawing nothing and taking no press.
    sized: bool,
}

impl Rig {
    fn new(w: f32, h: f32) -> Rig {
        let context = || {
            let ctx = egui::Context::default();
            crate::gui::window::panel::fonts_for_titles(&ctx);
            ctx
        };
        let cells = cells(w, h);
        let (pick, info, hung, composition) = (ListView::default(), ListView::default(), ListView::default(), String::new());
        let (live, held, links) = (None, None, None);
        Rig { ctx: context(), ruler: context(), cells, live, held, pick, info, links, hung, composition, key_hints: false, time: 0.0, sized: false }
    }

    /// [`Rig::new`] at `ppp` pixels a point.
    fn scaled(w: f32, h: f32, ppp: f32) -> Rig {
        let mut rig = Rig::new(w, h);
        rig.cells.ppp = ppp;
        rig
    }

    /// The next pass over `view`, the cover it names decoded as `art` or not
    /// yet, hearing `events`, laid out as the sheet's slot lays it out: from
    /// the view's counts on the rig's cells, held under the rig's band row,
    /// the picker's names, Song Info's facts and Open elsewhere's lines
    /// windowed by the rig's views over them.
    fn pass(&mut self, view: &SheetView, art: Option<&Art>, events: Vec<Event>) -> Shot {
        if !self.sized {
            self.sized = true;
            let _ = self.pass(view, art, Vec::new());
        }
        let links = self.links.clone().filter(|_| view.layer == Layer::Links);
        let counts = Counts::of(view, view.cursor.unwrap_or(0), links.as_ref(), self.held);
        let geom = geom(self.cells, &counts);
        let hung = match (&links, geom.links) {
            (Some(links), Some(at)) => Some(self.hung.window(links.lines.len(), links.held, at.fit)),
            _ => None,
        };
        let names = match &view.layer {
            Layer::Picker(PickerView { names: Names::Listed(names), naming: None, row, .. }) => {
                Some(self.pick.window(names.len(), Some(row.saturating_sub(1)), geom.fit))
            }
            _ => None,
        };
        let info = match &view.layer {
            Layer::Info(info) => Some(self.info.window(info.facts.len(), None, geom.fit)),
            _ => None,
        };
        let slot = SheetSlot { cells: self.cells, counts, geom: geom.clone(), links: hung, info, names, caret: None };
        let of = SheetViewOf { view: view.clone(), slot: &slot, links, art, composition: &self.composition, key_hints: self.key_hints };
        let live = self.live.clone().unwrap_or_else(|| vec![self.cells.points]);
        let pal = Pal::now();
        let cx = SheetCx { cells: self.cells, live: &live, holes: &[], since_key: None, pal: &pal };
        self.time += 0.1;
        let mut shown = None;
        let mut full = self.ctx.run_ui(input(self.cells, self.time, events), |ui| {
            studio::style_once(ui.ctx(), &pal);
            studio::dwell(ui.ctx());
            shown = Some(show(ui, &of, &cx));
        });
        full.textures_delta.clear();
        Shot { shown: shown.expect("a run"), geom, full }
    }

    /// The pointer brought to `at`, and the pass after, which hovers what
    /// the move's pass laid out.
    fn rest(&mut self, view: &SheetView, at: Pos2) -> Shot {
        let _ = self.pass(view, None, vec![moved(at)]);
        self.pass(view, None, Vec::new())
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

    /// Where a line in `font` stands on its baseline by its capitals on
    /// `row`, as the sheet stands each of its lines.
    fn baseline(&self, row: Rangef, font: FontId) -> f32 {
        self.measure(|ui| studio::caps_mid(ui, row, &font) + studio::centred_baseline(ui, font.size))
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A sheet of `rows` rows, its cursor on the first, `layer` over it with `n`
/// of its own.
fn counts(rows: usize, layer: LayerKind, n: usize) -> Counts {
    Counts { rows, cursor: 0, held: None, layer, n, links_row: None, state_lines: 1 }
}

fn edges(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

/// The geometry lays each window out from the model's counts alone where
/// the boards and §6 of the slice's design put it, on the window's whole
/// pixels: the track sheet 528 points wide and as tall as its rows, centred,
/// its head, badge row and rows on their bands, every row on view where the
/// window holds them all; the picker with as many names under New playlist
/// as the window holds, or one row saying why there are none; the New
/// playlist form and its field's row; Song Info with as many facts as fit;
/// and the room Open elsewhere's list may hang in, its foot under its row's
/// and its top under the close. Where the window holds fewer rows than the
/// sheet has, they are windowed round the cursor. A window off its board's
/// place, or a list windowed by more than its window shows, fails here: the
/// slot windows the model's lists by these counts.
#[test]
fn the_sheets_windows_stand_from_the_counts_where_the_boards_put_them() {
    for (w, h, rows, frame, first_row) in [
        (800.0, 480.0, 5, edges(136.0, 96.0, 664.0, 384.0), 220.0),
        (800.0, 480.0, 6, edges(136.0, 82.0, 664.0, 398.0), 206.0),
        (800.0, 480.0, 7, edges(136.0, 68.0, 664.0, 412.0), 192.0),
        (800.0, 384.0, 5, edges(136.0, 48.0, 664.0, 336.0), 172.0),
        (800.0, 384.0, 7, edges(136.0, 20.0, 664.0, 364.0), 144.0),
        (1280.0, 800.0, 5, edges(376.0, 256.0, 904.0, 544.0), 380.0),
    ] {
        let what = format!("{w}×{h}, {rows} rows");
        let at = geom(cells(w, h), &counts(rows, LayerKind::None, 0));
        assert_eq!(at.screen, edges(0.0, 0.0, w, h), "{what}");
        assert_eq!(at.sheet.frame, frame, "{what}: the sheet");
        assert_eq!(at.head, Rect::from_min_size(frame.min + vec2(24.0, 24.0), vec2(480.0, 56.0)), "{what}: the head");
        assert_eq!(at.badges.y_range(), Rangef::new(at.head.max.y + 12.0, at.head.max.y + 32.0), "{what}: the badge row");
        assert_eq!(at.rows, Rect::from_min_size(pos2(frame.min.x + 24.0, first_row), vec2(480.0, 28.0 * rows as f32)), "{what}: the rows");
        assert_eq!((at.rows_first, at.rows_fit), (0, rows), "{what}: every row on view");
        assert_eq!((at.layer, at.links, at.field, at.fit), (None, None, None, 0), "{what}: nothing over it");
    }

    // A window too short for the sheet's seven rows holds five, from the
    // cursor's back.
    for (cursor, first) in [(0, 0), (4, 0), (5, 1), (6, 2)] {
        let at = geom(cells(800.0, 320.0), &Counts { cursor, ..counts(7, LayerKind::None, 0) });
        assert_eq!((at.rows_first, at.rows_fit, at.rows.height()), (first, 5, 140.0), "the cursor on row {cursor}");
    }

    // The picker: New playlist and the names the window holds, or the row
    // that says there are none.
    for (w, h, names, frame, fit) in [
        (800.0, 480.0, 6, edges(192.0, 98.0, 608.0, 382.0), 6),
        (800.0, 480.0, 30, edges(192.0, 28.0, 608.0, 452.0), 11),
        (800.0, 384.0, 6, edges(192.0, 50.0, 608.0, 334.0), 6),
        (800.0, 384.0, 30, edges(192.0, 22.0, 608.0, 362.0), 8),
        (1280.0, 800.0, 30, edges(432.0, 20.0, 848.0, 780.0), 23),
        (800.0, 480.0, 0, edges(192.0, 168.0, 608.0, 312.0), 0),
    ] {
        let at = geom(cells(w, h), &counts(5, LayerKind::Picker, names));
        assert_eq!((at.layer.map(|window| window.frame), at.fit), (Some(frame), fit), "the picker at {w}×{h}, {names} names");
    }
    let at = geom(cells(800.0, 480.0), &counts(5, LayerKind::Naming, 0));
    assert_eq!(at.layer.map(|window| window.frame), Some(edges(192.0, 166.0, 608.0, 314.0)), "New playlist's form");
    assert_eq!(at.field, Some(edges(216.0, 230.0, 584.0, 264.0)), "its field's row");

    // Song Info: as many facts as fit.
    for (w, h, frame, fit) in [
        (800.0, 480.0, edges(120.0, 25.0, 680.0, 455.0), 19),
        (800.0, 384.0, edges(120.0, 22.0, 680.0, 362.0), 14),
        (1280.0, 800.0, edges(360.0, 185.0, 920.0, 615.0), 19),
    ] {
        let at = geom(cells(w, h), &counts(5, LayerKind::Info, 19));
        assert_eq!((at.layer.map(|window| window.frame), at.fit), (Some(frame), fit), "Song Info at {w}×{h}");
    }

    // Open elsewhere's list beside a connected song's sixth row.
    let hung = |bottom: f32, top_limit: f32| LinksGeom { bottom, top_limit, right: 640.0, fit: 8 };
    for (h, links) in [(480.0, hung(376.0, 134.0)), (384.0, hung(328.0, 86.0))] {
        let at = geom(cells(800.0, h), &Counts { links_row: Some(5), ..counts(6, LayerKind::Links, 6) });
        assert_eq!(at.links, Some(links), "Open elsewhere's list at 800×{h}");
        assert_eq!(at.layer, None, "{h}: no window of its own");
    }
}

/// The track sheet stands where the TrackSheet board puts it at 800×480:
/// its window 136-664 by 96-384 on its ground (the lifted shadow 10 under
/// it, the panel's fill, the strong edge's hairline), every shape of it
/// clipped inside its part; the cover 160-216 by 120-176 with the desk's
/// corners; the title from 228 in the 16-point semibold in the text
/// colour, cut before the close's 40 points (at 600); the byline in the
/// body and the spec in the monospace, both dim, each line by its capitals
/// on its row (the title's 120-140, the byline's 140-158, the spec's
/// 158-176); the close's 28-point square at 618-646 by 116-144, its cross
/// dim. A window off its place, or a title running under the close, fails
/// here.
#[test]
fn the_track_sheet_stands_where_the_board_puts_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    let mut view = cassini();
    view.head.title = "Cassini VI, live at Kepler: the long version, with the encore and the crowd".into();
    let shot = rig.pass(&view, Some(&picture(112)), Vec::new());
    let frame = edges(136.0, 96.0, 664.0, 384.0);
    assert_eq!(shot.geom.sheet.frame, frame);
    assert_eq!(shot.shadows(), [(frame.translate(vec2(0.0, 10.0)), Color32::from_black_alpha(115))], "the lifted shadow");
    assert_eq!(shot.fills(pal.panel), [(frame, CornerRadius::same(3))], "the panel's fill");
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.edge_strong)), [frame], "the strong edge's hairline");
    let part = studio::lifted_reach(frame);
    assert_eq!(shot.shown.parts.iter().map(|part| part.rect).collect::<Vec<_>>(), [part], "its part");
    let clips: Vec<Rect> = shot.full.shapes.iter().map(|shape| shape.clip_rect).collect();
    assert!(clips.iter().all(|clip| part.contains_rect(*clip)), "every shape clipped inside its part: {clips:?}");
    assert!(clips.iter().filter(|clip| **clip == part).count() > 1, "its paint through a clip of its part: {clips:?}");

    assert_eq!(shot.pictures(), [(edges(160.0, 120.0, 216.0, 176.0), CornerRadius::same(3))], "the cover");
    let title = shot.text(&view.head.title);
    assert_eq!((title.font, title.ink, title.cut), (strong(16.0), pal.text, true), "the title");
    assert!(near(title.rect.min.x, 228.0) && title.rect.max.x <= 600.01, "from 228, cut before 600: {:?}", title.rect);
    for (words, font, row) in [
        (&view.head.title, strong(16.0), Rangef::new(120.0, 140.0)),
        (&view.head.byline, body(13.0), Rangef::new(140.0, 158.0)),
        (&view.head.spec, mono(12.0), Rangef::new(158.0, 176.0)),
    ] {
        let drawn = shot.text(words);
        assert_eq!(drawn.font, font, "{words:?}");
        assert!(near(drawn.rect.min.x, 228.0), "{words:?} from 228: {:?}", drawn.rect);
        let on = rig.baseline(row, font);
        assert!(near(drawn.baseline, on), "{words:?} by its capitals on {row:?}: {} for {on}", drawn.baseline);
    }
    assert_eq!((shot.text(&view.head.byline).ink, shot.text(&view.head.spec).ink), (pal.dim, pal.dim), "the byline and the spec dim");

    let close = edges(618.0, 116.0, 646.0, 144.0);
    assert!(shot.shown.spots.contains(&(close, Act::SheetClose)), "the close's square: {:?}", shot.shown.spots);
    let cross: Vec<Color32> = shot.segments().into_iter().filter(|(at, _)| close.contains(*at)).map(|(_, ink)| ink).collect();
    assert_eq!(cross, [pal.dim; 2], "its cross, dim");
}

/// The head keeps its rows whatever stands in them (D-S3-16): with a cover
/// named the words start at 228 while the picture is still to land, its
/// slot standing as the strong edge's hairline, and they stay there as the
/// picture lands; with none named they start at the cover's place, 160,
/// and no slot stands; with no byline the spec stays on its own row. As
/// the server's full block lands, its words in place of the row's own, the
/// badge row and the rows stand where they stood. With the words placed by
/// the decoded picture the title would jump 68 points as it decodes; with
/// the lines stacked the spec would climb a row.
#[test]
fn the_head_keeps_its_rows_with_or_without_a_cover_or_its_lines() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    let (frame, slot) = (edges(136.0, 96.0, 664.0, 384.0), edges(160.0, 120.0, 216.0, 176.0));
    let hairlines = |shot: &Shot| shot.outlined(Stroke::new(1.0, pal.edge_strong));
    let view = cassini();
    let waiting = rig.pass(&view, None, Vec::new());
    assert_eq!(hairlines(&waiting), [frame, slot], "the frame's hairline, then the cover's empty slot");
    assert!(waiting.pictures().is_empty(), "no picture yet");
    let landed = rig.pass(&view, Some(&picture(112)), Vec::new());
    assert_eq!(landed.pictures().len(), 1, "the picture landed");
    for words in [&view.head.title, &view.head.byline, &view.head.spec] {
        let (was, now) = (waiting.text(words), landed.text(words));
        assert!(near(was.rect.min.x, 228.0), "{words:?} beside the slot: {:?}", was.rect);
        assert_eq!((was.rect, was.baseline), (now.rect, now.baseline), "{words:?} unmoved as the picture lands");
    }

    let mut bare = cassini();
    bare.head.art = None;
    let shot = rig.pass(&bare, None, Vec::new());
    assert!(near(shot.text("Cassini VI").rect.min.x, 160.0), "no cover named: from its place");
    assert!(shot.pictures().is_empty() && hairlines(&shot) == [frame], "and no slot");

    let mut lone = cassini();
    lone.head.byline.clear();
    let shot = rig.pass(&lone, None, Vec::new());
    let (spec, was) = (shot.text(&lone.head.spec), waiting.text(&view.head.spec));
    assert_eq!((spec.rect, spec.baseline), (was.rect, was.baseline), "no byline: the spec on its own row");

    let mut full = cassini();
    full.head.title = "Cassini VI (Remastered)".into();
    full.head.byline = "Vela \u{b7} Cassini (Deluxe Edition)".into();
    full.head.spec = "FLAC \u{b7} 1411 kbps \u{b7} 96 kHz \u{b7} 3:21".into();
    let shot = rig.pass(&full, None, Vec::new());
    let on = |shot: &Shot, band: Rect| shot.on(band).into_iter().map(|d| (d.words, d.rect)).collect::<Vec<_>>();
    for (band, what) in [(waiting.geom.badges, "the badge row"), (waiting.geom.rows, "the rows")] {
        assert!(!on(&waiting, band).is_empty(), "{what} drawn");
        assert_eq!(on(&shot, band), on(&waiting, band), "{what} unmoved as the full block lands");
    }
    assert_eq!(shot.geom, waiting.geom, "nor the window");
}

/// The badge row says the rating's words 8 after the fifth star's box,
/// "3.5" in the monospace in the gold, "Rate" dim in the body while the
/// song is unrated; then the key and the tempo in the monospace and Lyrics
/// in the body, dim, each 16 after the last; on a song that is not yours,
/// from the row's left, and then "from {server}" dim, 24 after it the ok
/// LED, 6 points square, and 6 after it "online" dim, which stand only
/// while the server answers; every word on one baseline, the body's by its
/// capitals on the row. A fact that would end past the row's right is left
/// out and the next tried, as the cells leave it: a long key leaves the
/// tempo out, a longer one itself, and nothing runs out of the window.
/// Measured in the face in use.
#[test]
fn the_badge_row_says_its_facts_and_gives_way_fact_by_fact() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    let row = Rangef::new(188.0, 208.0);
    let line = rig.baseline(row, body(13.0));
    let words = |said: &[Drawn]| said.iter().map(|d| d.words.clone()).collect::<Vec<_>>();
    let apart = |said: &[Drawn], what: &str| {
        for pair in said.windows(2) {
            assert!(near(pair[1].rect.min.x, pair[0].rect.max.x + 16.0), "{what}: 16 apart: {:?}, {:?}", pair[0], pair[1]);
        }
        assert!(said.iter().all(|d| near(d.baseline, line)), "{what}: one baseline, {line}: {said:?}");
        assert!(said.iter().all(|d| d.rect.max.x <= 640.01 && !d.cut), "{what}: whole, inside the row: {said:?}");
    };

    let shot = rig.pass(&cassini(), None, Vec::new());
    assert_eq!(shot.geom.badges.y_range(), row, "the badge row's band");
    let said = shot.on(shot.geom.badges);
    assert_eq!(words(&said), ["3.5", "\u{266a} 11B", "96 BPM", "Lyrics"]);
    let looks: Vec<(FontId, Color32)> = said.iter().map(|d| (d.font.clone(), d.ink)).collect();
    assert_eq!(looks, [(mono(12.0), pal.gold), (mono(12.0), pal.dim), (mono(12.0), pal.dim), (body(13.0), pal.dim)]);
    assert!(near(said[0].rect.min.x, 160.0 + 5.0 * 11.0 + 8.0), "8 after the fifth star's box: {:?}", said[0].rect);
    apart(&said, "an own song");

    let mut unrated = cassini();
    unrated.badges.rating = Some(0);
    let shot = rig.pass(&unrated, None, Vec::new());
    let said = shot.on(shot.geom.badges);
    assert_eq!(words(&said), ["Rate", "\u{266a} 11B", "96 BPM", "Lyrics"], "unrated");
    assert_eq!((said[0].font.clone(), said[0].ink), (body(13.0), pal.dim), "Rate, dim");
    assert!(near(said[0].rect.min.x, 223.0), "in the rating's place: {:?}", said[0].rect);
    apart(&said, "unrated");

    // A connected server's song: no stars, whose song it is, online.
    let mut theirs = cassini();
    theirs.badges = Badges { rating: None, facts: vec![Badge::Figures("96 BPM".into())], from: Some(("Stage Peer B".into(), true)) };
    let shot = rig.pass(&theirs, None, Vec::new());
    let said = shot.on(shot.geom.badges);
    assert_eq!(words(&said), ["96 BPM", "from Stage Peer B", "online"]);
    assert!(near(said[0].rect.min.x, 160.0), "from the row's left: {:?}", said[0].rect);
    assert!(near(said[1].rect.min.x, said[0].rect.max.x + 16.0) && said[1].ink == pal.dim && said[1].font == body(13.0), "{:?}", said[1]);
    let led = shot.fills(pal.ok);
    assert_eq!(led.len(), 1, "the ok LED");
    let (led, corners) = led[0];
    assert!(near(led.min.x, said[1].rect.max.x + 24.0) && near(led.width(), 6.0) && near(led.height(), 6.0), "24 after it: {led:?}");
    assert_eq!(corners, CornerRadius::same(1));
    assert!(row.contains(led.center().y), "on the row: {led:?}");
    assert!(near(said[2].rect.min.x, led.max.x + 6.0) && said[2].ink == pal.dim, "online 6 after it: {:?}", said[2]);
    assert!(said.iter().all(|d| near(d.baseline, line)), "one baseline: {said:?}");
    theirs.badges.from = Some(("Stage Peer B".into(), false));
    let shot = rig.pass(&theirs, None, Vec::new());
    assert_eq!(words(&shot.on(shot.geom.badges)), ["96 BPM", "from Stage Peer B"], "offline: no LED, no online");
    assert!(shot.fills(pal.ok).is_empty());

    // The give-way: a key that leaves no room for the tempo leaves it out,
    // and Lyrics stands after the key where it still fits; a key that
    // would itself run past the row is left out, the tempo in its place.
    let figures = |s: &str| rig.width(s, mono(12.0));
    let first = 223.0 + figures("3.5") + 16.0;
    let (tempo, lyrics) = (figures("96 BPM"), rig.width("Lyrics", body(13.0)));
    let keyed = |n: usize| format!("\u{266a} {}", "B".repeat(n));
    let key = (1..200).map(keyed).find(|key| first + figures(key) + 16.0 + tempo > 640.0).expect("a key that leaves no room for the tempo");
    let mut want = vec!["3.5".to_string(), key.clone()];
    if first + figures(&key) + 16.0 + lyrics <= 640.0 {
        want.push("Lyrics".into());
    }
    let mut long = cassini();
    long.badges.facts[0] = Badge::Figures(key);
    let shot = rig.pass(&long, None, Vec::new());
    let said = shot.on(shot.geom.badges);
    assert_eq!(words(&said), want, "the tempo left out");
    apart(&said, "a long key");
    long.badges.facts[0] = Badge::Figures(keyed(80));
    let shot = rig.pass(&long, None, Vec::new());
    let said = shot.on(shot.geom.badges);
    assert_eq!(words(&said), ["3.5", "96 BPM", "Lyrics"], "a key too long left out itself");
    assert!(near(said[1].rect.min.x, first), "the tempo in its place: {:?}", said[1].rect);
    apart(&said, "a key too long");
}

/// The rows wear the kit's list row's look (D-S3-17, D-S3-18): the
/// keyboard's cursor, which stands on Play now as the sheet opens, the
/// raised fill and the accent's ring, its words in the semibold; the
/// pointer's row the raised fill and the semibold, with the hand; every
/// other row at rest, its words in the body in the text colour. Each row
/// is 28 points, 160 to 640 on a queue item's six-row sheet from 206, its
/// words 12 in at 14 by their capitals on the row. Remove from queue
/// stands in the text colour at rest and on the keyboard's cursor, and
/// turns the danger red only under the pointer (ruling 5). A cursor lost
/// at the open, a row lit by nothing, or Remove red at rest fails here.
#[test]
fn the_rows_wear_the_cursors_ring_the_pointers_fill_and_remove_red_only_under_it() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut gui = crate::gui::middle::tests::frame_gui(3);
    gui.act(Act::QueueMore(0));
    let view = super::super::view(&gui).expect("a queue item's sheet");
    assert_eq!(view.cursor, Some(0), "the cursor on Play now from the open");
    let labels: Vec<String> = view.rows.iter().map(|row| row.words.clone()).collect();
    assert_eq!(labels, ["Play now", "Add next", "Add to end of queue", "Add to playlist", "Song Info", "Remove from queue"]);
    let mut rig = Rig::new(800.0, 480.0);
    let slot = |k: usize| edges(160.0, 206.0 + 28.0 * k as f32, 640.0, 234.0 + 28.0 * k as f32);
    let raised = |shot: &Shot| shot.fills(pal.raised).into_iter().map(|(rect, _)| rect).collect::<Vec<_>>();
    let ringed = |shot: &Shot| shot.outlined(Stroke::new(1.0, pal.accent));
    // On the window's frame beside the head's words: no row, no hand.
    let frame = pos2(500.0, 150.0);

    let shot = rig.rest(&view, frame);
    assert_eq!(shot.geom.rows, edges(160.0, 206.0, 640.0, 374.0), "six rows of 28");
    assert_eq!((raised(&shot), ringed(&shot)), (vec![slot(0)], vec![slot(0)]), "the cursor's row raised and ringed");
    assert!(!shot.hand(), "no hand on the frame");
    for (k, words) in labels.iter().enumerate() {
        let drawn = shot.text(words);
        let font = if k == 0 { strong(14.0) } else { body(14.0) };
        assert_eq!((drawn.font.clone(), drawn.ink), (font.clone(), pal.text), "{words:?} at rest");
        assert!(near(drawn.rect.min.x, 172.0), "{words:?} 12 in: {:?}", drawn.rect);
        let on = rig.baseline(slot(k).y_range(), font);
        assert!(near(drawn.baseline, on), "{words:?} by its capitals on its row: {} for {on}", drawn.baseline);
    }

    let shot = rig.rest(&view, slot(2).center());
    assert_eq!((raised(&shot), ringed(&shot)), (vec![slot(0), slot(2)], vec![slot(0)]), "the pointer's row raised");
    let lit = shot.text("Add to end of queue");
    assert_eq!((lit.font, lit.ink), (strong(14.0), pal.text), "the pointer's row in the semibold");
    assert!(shot.hand(), "the hand on a row");

    let shot = rig.rest(&view, slot(5).center());
    let remove = shot.text("Remove from queue");
    assert_eq!((remove.font, remove.ink), (strong(14.0), pal.danger), "Remove red under the pointer");
    assert_eq!(raised(&shot), [slot(0), slot(5)]);
    let mut keyed = view.clone();
    keyed.cursor = Some(5);
    let shot = rig.rest(&keyed, frame);
    let remove = shot.text("Remove from queue");
    assert_eq!((remove.font, remove.ink), (strong(14.0), pal.text), "Remove on the keyboard's cursor: not red");
    assert_eq!(ringed(&shot), [slot(5)]);
}

/// Keep a copy… rests in the accent in the body, as the TrackSheet board
/// describes it, Open elsewhere… at rest in the text colour; while Open
/// elsewhere's list hangs from its row, Open elsewhere… stands in the
/// accent's semibold and wears no ring, the list holding the keyboard's
/// (the view gives its cursor up), and nothing of the sheet beneath the
/// list lights or shows the hand under the pointer. Keep a copy… in the
/// text colour, or a ring left on the row the list hangs from, fails here.
#[test]
fn keep_a_copy_rests_in_the_accent_and_open_elsewhere_lights_while_its_list_hangs() {
    use SheetAction::{AddEnd, AddNext, Info, KeepCopy, OpenElsewhere, PlayNow};
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut view = cassini();
    view.badges = Badges { rating: None, facts: Vec::new(), from: Some(("Stage Peer B".into(), true)) };
    let tones = [(PlayNow, RowTone::Text), (AddNext, RowTone::Text), (AddEnd, RowTone::Text), (KeepCopy, RowTone::Accent), (Info, RowTone::Text), (OpenElsewhere, RowTone::Text)];
    view.rows = tones.map(|(action, tone)| row(action, tone)).to_vec();
    let mut rig = Rig::new(800.0, 480.0);
    let slot = |k: usize| edges(160.0, 206.0 + 28.0 * k as f32, 640.0, 234.0 + 28.0 * k as f32);
    let frame = pos2(500.0, 150.0);

    let shot = rig.rest(&view, frame);
    let (keep, open) = (shot.text(&KeepCopy.label()), shot.text(&OpenElsewhere.label()));
    assert_eq!((keep.font, keep.ink), (body(14.0), pal.accent), "Keep a copy… in the accent at rest");
    assert_eq!((open.font, open.ink), (body(14.0), pal.text), "Open elsewhere… at rest");

    view.rows[5].tone = RowTone::Lit;
    view.cursor = None;
    view.layer = Layer::Links;
    let shot = rig.rest(&view, slot(3).center());
    let open = shot.text(&OpenElsewhere.label());
    assert_eq!((open.font, open.ink), (strong(14.0), pal.accent), "the list hangs: the accent's semibold");
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).is_empty(), "and no ring");
    assert!(shot.fills(pal.raised).is_empty() && !shot.hand(), "nothing beneath the list lights");
    assert_eq!(shot.text(&KeepCopy.label()).font, body(14.0), "Keep a copy… at rest under the pointer");
}

/// A row under a still pointer lights in the pass after the sheet's first
/// two: egui's first pass of the sheet's area only sizes it, and in the
/// pass after nothing of it is hovered yet, though its rows stood in the
/// first and none of them comes up fresh. That pass owes the next at once,
/// which raises the row and shows the hand, and owes nothing more. Owing
/// none, the row stayed dim under the arrow until the hand moved.
#[test]
fn the_pass_after_the_sheets_first_owes_the_next_where_nothing_is_hovered_yet() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    // The sheet's area laid out by hand from its first pass on.
    rig.sized = true;
    let view = cassini();
    let row = edges(160.0, 276.0, 640.0, 304.0);
    let _ = rig.pass(&view, None, vec![moved(row.center())]);
    let after = rig.pass(&view, None, Vec::new());
    assert!(!after.hand() && !after.fills(pal.raised).iter().any(|(rect, _)| *rect == row), "nothing hovered yet");
    assert_eq!(after.shown.wake, Some(Duration::ZERO), "the next pass owed at once");
    let lit = rig.pass(&view, None, Vec::new());
    assert!(lit.hand() && lit.fills(pal.raised).iter().any(|(rect, _)| *rect == row), "the row raised, with the hand");
    assert_eq!(lit.shown.wake, None, "and nothing more owed");
}

/// The lead's form is the track sheet's look (D-S3-15), held in Peer recs
/// under the band's row (D-S3-7, D-S3-14, §6.5): its top 4 points under the
/// row's foot, whichever row the band stands on (row 6, a row lower under a
/// pick's banner, row 5 or 4 at the floor with the key hints off or on), its
/// foot no lower than 16 above the window's, as tall as the rows that room
/// holds; at the floor a five- or a six-row form shows four, windowed round
/// the cursor. Its head has no cover, its words from the cover's place, and
/// its badge row no stars: whose the lead is from the row's left, the LED 24
/// after it and "online"; a peer's label too long for the row is cut with an
/// ellipsis, so "online" still stands. A form centred on the window stood
/// on the band; one held by a gap that shrinks stood flush on its row.
#[test]
fn the_lead_form_wears_the_sheets_look_held_under_the_band_row() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let band = |y: u16| ratatui::layout::Rect::new(17, y, 80, 1);
    let held = |rows: usize, cursor: usize, y: u16| Counts { cursor, held: Some(band(y)), ..counts(rows, LayerKind::None, 0) };
    for (w, h, y, rows, top, foot, on_view) in [
        (800.0, 480.0, 6, 4, 116.0, 376.0, 4),
        (800.0, 480.0, 6, 5, 116.0, 404.0, 5),
        (800.0, 480.0, 7, 4, 132.0, 392.0, 4),
        (800.0, 480.0, 7, 5, 132.0, 420.0, 5),
        (800.0, 384.0, 5, 4, 100.0, 360.0, 4),
        (800.0, 384.0, 5, 5, 100.0, 360.0, 4),
        (800.0, 384.0, 4, 4, 84.0, 344.0, 4),
        (800.0, 384.0, 4, 5, 84.0, 344.0, 4),
        (1280.0, 800.0, 6, 4, 116.0, 376.0, 4),
        (1280.0, 800.0, 6, 5, 116.0, 404.0, 5),
    ] {
        let what = format!("{w}×{h}, the band on row {y}, {rows} rows");
        let at = geom(cells(w, h), &held(rows, 0, y));
        let left = (w - 528.0) / 2.0;
        assert_eq!(at.sheet.frame, edges(left, top, left + 528.0, foot), "{what}");
        assert_eq!(at.sheet.frame.min.y, 16.0 * f32::from(y + 1) + 4.0, "{what}: 4 under the band row");
        assert!(at.sheet.frame.max.y <= h - 16.0, "{what}: 16 clear of the window's foot");
        assert_eq!((at.rows_first, at.rows_fit, at.rows.height()), (0, on_view, 28.0 * on_view as f32), "{what}: the rows on view");
    }
    for y in [5, 4] {
        for (cursor, first) in [(0, 0), (3, 0), (4, 1), (5, 2)] {
            let at = geom(cells(800.0, 384.0), &held(6, cursor, y));
            assert_eq!((at.rows_first, at.rows_fit), (first, 4), "six rows at the floor, the band on row {y}, the cursor on {cursor}");
        }
    }

    let mut rig = Rig::new(800.0, 480.0);
    rig.held = Some(band(6));
    let view = escape_velocity();
    let shot = rig.pass(&view, None, Vec::new());
    let frame = edges(136.0, 116.0, 664.0, 376.0);
    assert_eq!(shot.geom.sheet.frame, frame, "held under the band row");
    assert_eq!(shot.outlined(Stroke::new(1.0, pal.edge_strong)), [frame], "no cover's slot");
    assert!(shot.pictures().is_empty(), "no cover");
    for (words, font, ink, row) in [
        ("Escape Velocity", strong(16.0), pal.text, Rangef::new(140.0, 160.0)),
        ("The Hohmann Transfer \u{b7} Burn", body(13.0), pal.dim, Rangef::new(160.0, 178.0)),
        ("4:12", mono(12.0), pal.dim, Rangef::new(178.0, 196.0)),
    ] {
        let drawn = shot.text(words);
        assert_eq!((drawn.font.clone(), drawn.ink), (font.clone(), ink), "{words:?}");
        assert!(near(drawn.rect.min.x, 160.0), "{words:?} from the cover's place: {:?}", drawn.rect);
        let on = rig.baseline(row, font);
        assert!(near(drawn.baseline, on), "{words:?} by its capitals on {row:?}: {} for {on}", drawn.baseline);
    }
    let said = shot.on(shot.geom.badges);
    let words: Vec<&str> = said.iter().map(|d| d.words.as_str()).collect();
    assert_eq!(words, ["from Nightjar", "online"], "no stars, no rating's words");
    assert!(near(said[0].rect.min.x, 160.0), "from the row's left: {:?}", said[0].rect);
    let led = shot.fills(pal.ok);
    assert!(led.len() == 1 && near(led[0].0.min.x, said[0].rect.max.x + 24.0), "the LED 24 after it: {led:?}");

    let mut long = escape_velocity();
    long.badges.from = Some(("Nightjar Collective of the Long Hohmann Transfer Orbit, Burn Division".repeat(3), true));
    let shot = rig.pass(&long, None, Vec::new());
    let said = shot.on(shot.geom.badges);
    assert_eq!(said.len(), 2, "the peer and online: {said:?}");
    assert!(said[0].words.starts_with("from Nightjar") && said[0].words.ends_with('\u{2026}'), "the peer's label cut: {:?}", said[0].words);
    assert_eq!(said[1].words, "online", "online kept");
    assert!(said[1].rect.max.x <= 640.01, "inside the row: {:?}", said[1].rect);
    let led = shot.fills(pal.ok);
    assert!(led.len() == 1 && near(led[0].0.min.x, said[0].rect.max.x + 24.0), "the LED between them: {led:?}");
}

/// A lead's rows say what the cells' lead form says (§6.4): Preview leads
/// with its clip's mark in a 10-point box 12 in, its word 8 after it at
/// 190: the play mark in the accent while the clip is idle or paused, the
/// pause mark while it sounds, a gold ring while it resolves; with no clip
/// this visit the play mark dim and "No preview" dim, inert (no hand, no
/// fill, a press on it the frame's). Get it stands in the accent, and the
/// plug-in it is for 16 after it, dim and regular on the cursor too, on its
/// word's baseline; the job word at the row's end, 12 in, in its mark's
/// tone; a plug-in too long for the room before a long job word is cut 8
/// short of it, the job word whole; while Open elsewhere's list hangs the
/// view gives no job word and none stands. In the languages whose job
/// words run longest too. A plug-in over its job word, or a job word beside
/// the list, fails here. The long plug-in is measured too long for its row
/// in the face in use: a name only Segoe's widths made too long fitted
/// whole in macOS's face, and the cut went untested there.
#[test]
fn the_lead_forms_preview_get_it_and_job_words() {
    let Some(_code) = crate::setup::tests::in_own_process(&["de", "en", "ru"]) else { return };
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    let slot = |shot: &Shot, k: usize| Rect::from_min_size(shot.geom.rows.min + vec2(0.0, 28.0 * k as f32), vec2(480.0, 28.0));
    // On the window's frame beside the head's words.
    let away = pos2(560.0, 150.0);
    for (clip, mark, ink) in [
        (Clip::Idle, vec!["triangle"], pal.accent),
        (Clip::Paused, vec!["triangle"], pal.accent),
        (Clip::Playing, vec!["bar", "bar"], pal.accent),
        (Clip::Busy, vec!["ring"], pal.gold),
        (Clip::Muted, vec!["triangle"], pal.dim),
    ] {
        let mut view = escape_velocity();
        view.rows[0].lead = Some(clip);
        if clip == Clip::Muted {
            view.rows[0].words = t!("gui.peer_recs.no_preview").to_string();
            (view.rows[0].tone, view.rows[0].live) = (RowTone::Muted, false);
        }
        let shot = rig.rest(&view, away);
        let row = slot(&shot, 0);
        let marks = shot.marks(Rect::from_min_max(pos2(172.0, row.min.y), pos2(182.0, row.max.y)));
        assert_eq!(marks, mark.iter().map(|kind| (*kind, ink)).collect::<Vec<_>>(), "{clip:?}'s mark");
        let word = shot.text(&view.rows[0].words);
        assert!(near(word.rect.min.x, 190.0), "{clip:?}: its word 8 after the mark: {:?}", word.rect);
        if clip == Clip::Muted {
            assert_eq!(word.ink, pal.dim, "No preview dim");
            let shot = rig.rest(&view, row.center());
            assert!(!shot.hand() && !shot.fills(pal.raised).iter().any(|(rect, _)| *rect == row), "muted: nothing lights");
            let tap = vec![Event::PointerButton { pos: row.center(), button: PointerButton::Primary, pressed: true, modifiers: Default::default() }];
            assert_eq!(rig.pass(&view, None, tap).shown.presses, [(row.center(), None)], "muted: a press is the frame's");
            let _ = rig.pass(&view, None, vec![Event::PointerButton { pos: row.center(), button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        }
    }

    let mut view = escape_velocity();
    view.rows[1].plugin = Some("Peer fetch".into());
    for (cursor, font) in [(Some(1), strong(14.0)), (Some(3), body(14.0))] {
        view.cursor = cursor;
        let shot = rig.rest(&view, away);
        let get_it = shot.text(&view.rows[1].words);
        assert_eq!((get_it.font, get_it.ink), (font, pal.accent), "Get it in the accent, the cursor on {cursor:?}");
        assert!(near(get_it.rect.min.x, 172.0), "12 in: {:?}", get_it.rect);
        let plugin = shot.text("Peer fetch");
        assert_eq!((plugin.font, plugin.ink), (body(12.5), pal.dim), "its plug-in dim and regular, the cursor on {cursor:?}");
        assert!(near(plugin.rect.min.x, get_it.rect.max.x + 16.0), "16 after it: {:?} after {:?}", plugin.rect, get_it.rect);
        assert!(near(plugin.baseline, get_it.baseline), "on its baseline: {} for {}", plugin.baseline, get_it.baseline);
    }

    let words = |mark: JobMark| match mark {
        JobMark::Copying => crate::gui::keep::ell(&t!("gui.peer_recs.downloading")),
        other => crate::gui::keep::mark_word(other),
    };
    for (mark, ink) in [(JobMark::Copying, pal.accent), (JobMark::Kept, pal.ok), (JobMark::Failed, pal.gold), (JobMark::Waiting, pal.dim)] {
        view.rows[1].job = Some((words(mark), mark));
        let shot = rig.rest(&view, away);
        let job = shot.text(&words(mark));
        assert_eq!((job.font, job.ink), (body(12.5), ink), "{mark:?}'s word in its tone");
        assert!(near(job.rect.max.x, 628.0) && !job.cut, "{mark:?}: whole, its end 12 in: {:?}", job.rect);
        assert!(near(job.baseline, shot.text(&view.rows[1].words).baseline), "{mark:?}: on the row's baseline");
    }

    // Too long for its room in any face: grown until it outruns the whole
    // row as measured in the face in use (in macOS's, narrower than
    // Segoe's, one telling of the phrase fitted whole).
    let mut far = String::from("Peer fetch");
    while rig.width(&far, body(12.5)) <= 480.0 {
        far.push_str(" through the long way round, by the river and over the hills");
    }
    view.rows[1].plugin = Some(far);
    view.rows[1].job = Some((words(JobMark::Refused), JobMark::Refused));
    let shot = rig.rest(&view, away);
    let job = shot.text(&words(JobMark::Refused));
    let plugin = shot.texts().into_iter().find(|d| d.words.starts_with("Peer fetch")).expect("the plug-in");
    assert!(plugin.cut && plugin.rect.max.x <= job.rect.min.x - 8.0 + 0.01, "cut 8 short of the job word: {:?}, {:?}", plugin.rect, job.rect);
    assert!(near(job.rect.max.x, 628.0) && !job.cut, "the job word whole: {:?}", job.rect);

    view.rows[1].job = None;
    view.rows[2].tone = RowTone::Lit;
    (view.cursor, view.layer) = (None, Layer::Links);
    let shot = rig.rest(&view, away);
    let said: Vec<String> = shot.on(slot(&shot, 1)).into_iter().map(|d| d.words).collect();
    assert_eq!(said, [view.rows[1].words.clone(), view.rows[1].plugin.clone().unwrap_or_default()], "the list hangs: no job word");
}

/// A press of the primary button at `at`, or its release.
fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// Cassini's sheet, its cursor on Add to playlist, the picker over it with
/// `names`, its cursor on row `row` (New playlist is 0).
fn picking(names: Names, row: usize) -> SheetView {
    let picker = PickerView { row, names, naming: None, title: "Cassini VI".into() };
    SheetView { cursor: Some(3), layer: Layer::Picker(picker), ..cassini() }
}

/// `n` playlists' names, in order.
fn mixes(n: usize) -> Names {
    Names::Listed((0..n).map(|k| format!("Mix {k:02}")).collect())
}

/// The picker over the sheet (D-S3-22, §6.6): at 800×480 with six names its
/// window 192-608 by 98-382 on the kit's ground, its part pushed; its title
/// "Add to playlist" in the 16-point semibold from 216 on 122-142; its close
/// 562-590 by 118-146; New playlist on 162-190, the kit's plus centred on
/// 234 and its word from 248, both in the accent, the keyboard's ring on it
/// as the picker opens; the names under it from 190, 28 each, their words 12
/// in at 14 in the text colour by their capitals on their rows, and no
/// thumb. The pointer's name raised and semibold with the hand, its press
/// adding to that name. With thirty names the window holds eleven (eight
/// at the floor), the keys' cursor brought into view, and a thumb stands at
/// the names' right, the names stopping 10 short of it: a press on its
/// track brings the view there; held and moved it moves the view. A name
/// past the frame, or a list that ends with no thumb, fails here.
#[test]
fn the_picker_leads_with_new_playlist_and_windows_its_names_from_the_cursor() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    // On the scrim, off every window.
    let away = pos2(400.0, 20.0);
    let view = picking(mixes(6), 0);
    let shot = rig.rest(&view, away);
    let frame = edges(192.0, 98.0, 608.0, 382.0);
    assert!(shot.outlined(Stroke::new(1.0, pal.edge_strong)).contains(&frame), "the picker's window: {:?}", shot.outlined(Stroke::new(1.0, pal.edge_strong)));
    assert!(shot.shown.parts.iter().any(|part| part.rect == studio::lifted_reach(frame)), "its part: {:?}", shot.shown.parts);
    let title = shot.texts().into_iter().find(|d| d.words == "Add to playlist" && d.font == strong(16.0)).expect("its title");
    assert!(near(title.rect.min.x, 216.0) && Rangef::new(122.0, 142.0).contains(title.rect.center().y), "its title on its row: {:?}", title.rect);
    let spots = &shot.shown.spots;
    let new = edges(216.0, 162.0, 584.0, 190.0);
    for spot in [(edges(0.0, 0.0, 800.0, 480.0), Act::PickClose), (frame, Act::Guard), (edges(562.0, 118.0, 590.0, 146.0), Act::PickClose), (new, Act::PickNew)] {
        assert!(spots.contains(&spot), "{spot:?} in {spots:?}");
    }
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&new), "the ring on New playlist as the picker opens");
    let plus: Vec<Pos2> = shot.segments().into_iter().filter(|(at, ink)| *ink == pal.accent && new.contains(*at)).map(|(at, _)| at).collect();
    assert!(plus.len() == 2 && plus.iter().all(|at| near(at.x, 234.0)), "the plus at 228-240: {plus:?}");
    let word = shot.text("New playlist");
    assert_eq!((word.font, word.ink), (strong(14.0), pal.accent), "New playlist on the cursor");
    assert!(near(word.rect.min.x, 248.0), "8 after the plus: {:?}", word.rect);
    let row = |k: usize| edges(216.0, 190.0 + 28.0 * k as f32, 584.0, 218.0 + 28.0 * k as f32);
    for k in 0..6 {
        let name = format!("Mix {k:02}");
        let drawn = shot.text(&name);
        assert_eq!((drawn.font.clone(), drawn.ink), (body(14.0), pal.text), "{name}");
        assert!(near(drawn.rect.min.x, 228.0), "{name} 12 in: {:?}", drawn.rect);
        let on = rig.baseline(row(k).y_range(), body(14.0));
        assert!(near(drawn.baseline, on), "{name} by its capitals on its row: {} for {on}", drawn.baseline);
        assert!(spots.contains(&(row(k), Act::PickPlaylist(name.clone()))), "{name}'s row: {spots:?}");
    }
    let thumbs = |shot: &Shot| {
        let inks = [pal.dim.gamma_multiply(studio::THUMB_REST), pal.dim, pal.accent];
        inks.into_iter().flat_map(|ink| shot.fills(ink)).map(|(rect, _)| rect).filter(|rect| near(rect.width(), studio::THUMB_W) && near(rect.max.x, 584.0)).collect::<Vec<_>>()
    };
    assert!(thumbs(&shot).is_empty(), "all six on view: no thumb");

    let shot = rig.rest(&view, row(2).center());
    let lit = shot.text("Mix 02");
    assert_eq!((lit.font, lit.ink), (strong(14.0), pal.text), "the pointer's name in the semibold");
    assert!(shot.fills(pal.raised).iter().any(|(rect, _)| *rect == row(2)) && shot.hand(), "raised, with the hand");
    let at = row(2).center();
    let shot = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(shot.shown.presses, [(at, Some(Act::PickPlaylist("Mix 02".into())))], "its press adds to it");
    let _ = rig.pass(&view, None, vec![button(at, false)]);

    for (h, fit) in [(480.0, 11), (384.0, 8)] {
        let mut rig = Rig::new(800.0, h);
        let shot = rig.rest(&picking(mixes(30), 0), away);
        let names = shot.texts().into_iter().filter(|d| d.words.starts_with("Mix ")).count();
        assert_eq!(names, fit, "thirty names at 800×{h}");
        assert_eq!(thumbs(&shot).len(), 1, "a thumb at 800×{h}");
    }
    let mut rig = Rig::new(800.0, 480.0);
    let top = 28.0 + 24.0 + 40.0 + 28.0;
    let named = |k: usize| edges(216.0, top + 28.0 * k as f32, 574.0, top + 28.0 * (k + 1) as f32);
    let view = picking(mixes(30), 20);
    rig.pick.reveal = true;
    let shot = rig.rest(&view, away);
    assert_eq!(rig.pick.scroll, 9, "the keys' cursor, Mix 19, brought into view at its foot");
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&named(10)), "ringed on the last row on view");
    assert!(shot.shown.spots.contains(&(named(10), Act::PickPlaylist("Mix 19".into()))), "the names 10 short of the thumb");
    let thumb = thumbs(&shot);
    assert_eq!(thumb.len(), 1, "the thumb");
    assert!(near(thumb[0].min.x, 578.0) && thumb[0].min.y > top && thumb[0].max.y < top + 28.0 * 11.0, "beside the names, from the view's place: {thumb:?}");

    let track = pos2(581.0, top + 4.0);
    let _ = rig.rest(&view, track);
    let shot = rig.pass(&view, None, vec![button(track, true)]);
    assert_eq!(shot.shown.presses, [(track, Some(Act::ScrollTo(List::Picker, 0)))], "a press on its track brings the view there");
    rig.pick.scroll = 0;
    let _ = rig.pass(&view, None, vec![button(track, false)]);
    let shot = rig.rest(&view, track);
    let grip = thumbs(&shot)[0].center();
    let _ = rig.rest(&view, grip);
    let shot = rig.pass(&view, None, vec![button(grip, true)]);
    assert!(shot.shown.plain.is_empty(), "a press on the thumb takes hold of it");
    let shot = rig.pass(&view, None, vec![moved(grip + vec2(0.0, 120.0))]);
    let first = match shot.shown.plain.as_slice() {
        [Act::ScrollTo(List::Picker, first)] => *first,
        other => panic!("held and moved, the view moves: {other:?}"),
    };
    assert!(first > 0, "down the names: {first}");
    let _ = rig.pass(&view, None, vec![button(grip + vec2(0.0, 120.0), false)]);
}

/// While the picker's names overflow, New playlist's row stops where the
/// names' rows stop, short of the thumb's gutter, its keyboard ring with it
/// (§6.6: the thumb in a gutter of its own at the names' right). With
/// thirty-four names at 800×480 and at the floor, the picker opening with
/// the cursor on New and the view at its top, New's press and its ring end
/// 10 short of the room's right, and the thumb, standing from the names'
/// top, keeps at least a point clear of the ring. With six names, none
/// overflowing, New spans the room as before. Across the gutter, the ring's
/// corner touched the thumb's top, which hung from it.
#[test]
fn new_playlist_stops_short_of_the_thumbs_gutter_while_the_names_overflow() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let away = pos2(400.0, 20.0);
    let new = |shot: &Shot| shot.shown.spots.iter().find(|(_, act)| *act == Act::PickNew).map(|(rect, _)| *rect).expect("New playlist's press");
    let ringed = |shot: &Shot, rect: Rect| shot.outlined(Stroke::new(1.0, pal.accent)).contains(&rect);
    for h in [480.0, 384.0] {
        let mut rig = Rig::new(800.0, h);
        let shot = rig.rest(&picking(mixes(34), 0), away);
        let inner = shot.geom.layer.expect("the picker").inner;
        let row = new(&shot);
        assert_eq!(row.max.x, inner.max.x - studio::BAR_ROOM, "800×{h}: New stops where the names stop: {row:?}");
        assert!(ringed(&shot, row), "800×{h}: its ring with it");
        let inks = [pal.dim.gamma_multiply(studio::THUMB_REST), pal.dim, pal.accent];
        let thumb = inks
            .into_iter()
            .flat_map(|ink| shot.fills(ink))
            .map(|(rect, _)| rect)
            .find(|rect| near(rect.width(), studio::THUMB_W) && near(rect.max.x, inner.max.x))
            .unwrap_or_else(|| panic!("800×{h}: the thumb"));
        let apart = (thumb.min.x - row.max.x).max(thumb.min.y - row.max.y);
        assert!(apart >= 1.0, "800×{h}: the thumb {thumb:?} {apart} clear of New's ring {row:?}");
    }
    let mut rig = Rig::new(800.0, 480.0);
    let shot = rig.rest(&picking(mixes(6), 0), away);
    let row = new(&shot);
    assert_eq!(row, edges(216.0, 162.0, 584.0, 190.0), "six names: New spans the room");
    assert!(ringed(&shot, row), "its ring with it");
}

/// The picker says why it lists no names under New playlist (D-S3-22,
/// B12): "listing…" while they are asked for, the failure, or none yet,
/// dim in the body at 14 from 228, wrapped on the names' room to two lines
/// at most, each line on its own 28-point row by its capitals, the window a
/// row taller where they wrap (144 points on one line, 172 on two). In
/// every language each stands whole, Japanese's none yet on two lines where
/// the face in use has its glyphs (with none, narrow boxes stand in for
/// them, which fit one); and words too long for two lines are cut on the
/// second, never past the window. A state cut where its instruction starts,
/// or a window that cuts its second line, fails here.
#[test]
fn the_pickers_states_say_listing_failed_or_none_under_new() {
    let Some(code) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    for (names, key) in [(Names::Listing, "busy.listing"), (Names::Failed, "gui.act.playlists_failed"), (mixes(0), "gui.act.no_playlists")] {
        let words = t!(key).to_string();
        let shot = rig.pass(&picking(names, 0), None, Vec::new());
        let frames = shot.outlined(Stroke::new(1.0, pal.edge_strong));
        let window = frames.iter().copied().find(|frame| near(frame.width(), 416.0)).unwrap_or_else(|| panic!("{code} {key}: the picker: {frames:?}"));
        let below = window.min.y + 24.0 + 40.0 + 28.0;
        let lines: Vec<Drawn> = shot.texts().into_iter().filter(|d| d.ink == pal.dim && d.font == body(14.0)).collect();
        assert!((1..=2).contains(&lines.len()), "{code} {key}: {lines:?}");
        for (k, line) in lines.iter().enumerate() {
            let row = Rangef::new(below + 28.0 * k as f32, below + 28.0 * (k + 1) as f32);
            assert!(near(line.rect.min.x, 228.0) && line.rect.max.x <= 584.01 && !line.cut, "{code} {key}: line {k} in the room: {line:?}");
            // A line of kana or hanzi stands on its own face's baseline.
            if line.words.chars().any(|c| c.is_alphabetic() && u32::from(c) < 0x2e80) {
                let on = rig.baseline(row, body(14.0));
                assert!(near(line.baseline, on), "{code} {key}: line {k} by its capitals on {row:?}: {} for {on}", line.baseline);
            } else {
                assert!(row.contains(line.rect.center().y), "{code} {key}: line {k} on {row:?}: {line:?}");
            }
        }
        let said: String = lines.iter().map(|d| d.words.as_str()).collect();
        assert_eq!(bare(&said), bare(&words), "{code} {key}: whole");
        assert_eq!(window.height(), 88.0 + 28.0 * (1 + lines.len()) as f32, "{code} {key}: a row for each line");
        // In a face with Japanese's glyphs its none yet outgrows one line;
        // in one without, each falls back to a narrow box and it fits.
        let glyphs = || rig.measure(|ui| ui.ctx().fonts_mut(|fonts| fonts.has_glyphs(&body(14.0), &words)));
        if code == "ja" && key == "gui.act.no_playlists" && glyphs() {
            assert_eq!(lines.len(), 2, "ja's none yet wraps");
        }
    }
    if code == "en" {
        let window = geom(cells(800.0, 480.0), &counts(5, LayerKind::Picker, 0)).layer.expect("the picker's window");
        let long = "No playlists yet, and none on the way: New playlist creates one. ".repeat(4);
        let lines = rig.measure(|ui| state_lines(ui, &long, window));
        assert!(lines.len() == 2 && lines[1].ends_with('\u{2026}'), "too long for two lines: the second cut: {lines:?}");
        assert!(lines.iter().all(|line| rig.width(line, body(14.0)) <= 584.0 - 228.0 + 0.01), "each inside the room: {lines:?}");
    }
}

/// Cassini's sheet with the picker's New playlist form over it, `name`
/// typed and the caret `caret` letters in, for a song titled `title`.
fn named(name: &str, caret: usize, title: &str) -> SheetView {
    let picker = PickerView { row: 0, names: mixes(3), naming: Some((name.into(), caret)), title: title.into() };
    SheetView { cursor: Some(3), layer: Layer::Picker(picker), ..cassini() }
}

/// The text a pass drew as `words`, and the runs of it underlined.
fn underlined(shot: &Shot, words: &str) -> Option<Vec<String>> {
    shot.full.shapes.iter().find_map(|clipped| match &clipped.shape {
        Shape::Text(text) if text.galley.text() == words => {
            let job = &text.galley.job;
            let under = job.sections.iter().filter(|s| s.format.underline.width > 0.0);
            Some(under.map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect())
        }
        _ => None,
    })
}

/// The picker's New playlist form (D-S3-23, §6.6): at 800×480 its window
/// 192-608 by 166-314, titled "New playlist" from 216 on 190-210; on
/// 230-264 the field from 216 and Create, the primary form button, ending
/// at 584, 8 after the field. The field is focused, the accent's edge, the
/// name typed in the text colour from 10 in, its words by their capitals
/// level with Create's, the steady caret after them, its foot handed to the
/// host; a name longer than the field windowed to the caret wherever the
/// keys take it (End, Home, a word back from the end); what the input
/// method composes underlined at the caret, the caret after it. A press on
/// Create adds the song to the name. Under them on 272-290 the hint, dim,
/// whole with a short title, and with a title of 200 letters that title cut
/// with an ellipsis and "· Esc back" whole inside the window. A caret out
/// of view, words a pixel off Create's, or a hint that loses its keys,
/// fails here.
#[test]
fn the_new_playlist_field_draws_its_value_caret_and_composition_and_create_adds() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let mut rig = Rig::new(800.0, 480.0);
    // On the scrim, off every window.
    let away = pos2(400.0, 20.0);
    let caret = |shot: &Shot| {
        let bars: Vec<Rect> = shot.fills(pal.accent).into_iter().map(|(rect, _)| rect).filter(|rect| near(rect.width(), 1.0)).collect();
        assert_eq!(bars.len(), 1, "one caret: {bars:?}");
        let foot = shot.shown.name_caret.expect("its foot, handed to the host");
        assert!(near(bars[0].min.x, foot.x) && near(bars[0].max.y, foot.y), "the foot under the caret: {foot:?}, {bars:?}");
        bars[0]
    };
    // How far over its baseline a line's capitals have their middle: the
    // name's, and Create's.
    let half = |font: FontId| rig.measure(|ui| studio::centred_baseline(ui, font.size) - studio::led_mid(ui, 0.0, &font, true));
    let (name_half, create_half) = (half(body(14.0)), half(strong(11.5)));

    let shot = rig.rest(&named("Late night", 10, "Cassini VI"), away);
    let frame = edges(192.0, 166.0, 608.0, 314.0);
    assert!(shot.outlined(Stroke::new(1.0, pal.edge_strong)).contains(&frame), "the form's window: {:?}", shot.outlined(Stroke::new(1.0, pal.edge_strong)));
    let title = shot.texts().into_iter().find(|d| d.words == "New playlist" && d.font == strong(16.0)).expect("its title");
    assert!(near(title.rect.min.x, 216.0) && Rangef::new(190.0, 210.0).contains(title.rect.center().y), "its title on its row: {:?}", title.rect);
    let create_w = rig.measure(|ui| studio::form_button_width(ui, &t!("gui.pl.create")));
    let create = edges(584.0 - create_w, 230.0, 584.0, 264.0);
    let field = edges(216.0, 230.0, create.min.x - 8.0, 264.0);
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&field), "the field, focused: the accent's edge");
    assert!(shot.fills(pal.accent).iter().any(|(rect, _)| *rect == create), "Create, the primary, filled in the accent");
    assert!(shot.shown.spots.contains(&(create, Act::PickCreate)), "Create's spot: {:?}", shot.shown.spots);
    let words = shot.text("Late night");
    assert_eq!((words.font.clone(), words.ink), (body(14.0), pal.text), "the name typed");
    assert!(near(words.rect.min.x, 226.0), "10 in: {:?}", words.rect);
    let label = shot.text("CREATE");
    assert_eq!((label.font.clone(), label.ink), (strong(11.5), pal.on_accent), "Create's capitals");
    let (ours, theirs) = (words.baseline - name_half, label.baseline - create_half);
    assert!((ours - theirs).abs() <= 1.0, "the name's capitals level with Create's: {ours} and {theirs}");
    let bar = caret(&shot);
    assert!((bar.min.x - words.rect.max.x).abs() <= 1.0, "the caret after the name: {bar:?}, {:?}", words.rect);

    // A name longer than the field, windowed to the caret as the keys move
    // it: to its end, its start, a word back from the end.
    let long = "Late night drive through the long tunnel under the hills";
    let view_x = Rangef::new(226.0 - 0.5, field.max.x - 10.0 + 1.5);
    let ends = long.chars().count();
    let back = long.rfind(' ').map(|at| long[..=at].chars().count()).expect("a last word");
    for (what, at) in [("End", ends), ("Home", 0), ("a word back", back)] {
        let shot = rig.rest(&named(long, at, "Cassini VI"), away);
        let bar = caret(&shot);
        assert!(view_x.contains(bar.min.x) && view_x.contains(bar.max.x), "{what}: the caret in view: {bar:?}");
        let drawn = shot.text(long);
        match what {
            "End" => assert!(drawn.rect.min.x < 226.0, "End: the name's start scrolled off: {:?}", drawn.rect),
            "Home" => assert!(near(drawn.rect.min.x, 226.0) && near(bar.min.x, 226.0), "Home: from its start: {:?}", drawn.rect),
            _ => {}
        }
    }

    // What the input method composes, underlined at the caret.
    rig.composition = "\u{306a}\u{306b}".into();
    let shot = rig.rest(&named("Late night", 10, "Cassini VI"), away);
    let composed = "Late night\u{306a}\u{306b}";
    assert_eq!(underlined(&shot, composed), Some(vec!["\u{306a}\u{306b}".to_string()]), "the composition underlined after the name");
    assert!((caret(&shot).min.x - shot.text(composed).rect.max.x).abs() <= 1.0, "the caret after it");
    rig.composition.clear();

    // Create adds the song to the name.
    let view = named("Late night", 10, "Cassini VI");
    let at = create.center();
    let _ = rig.rest(&view, at);
    let shot = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(shot.shown.presses, [(at, Some(Act::PickCreate))], "Create's press");
    let _ = rig.pass(&view, None, vec![button(at, false)]);

    // The hint, whole with a short title; with a long one its title cut and
    // its keys whole.
    let shot = rig.rest(&view, away);
    let said = t!("gui.act.name_hint", title = "Cassini VI").to_string();
    let hint = shot.text(&said);
    assert_eq!((hint.font.clone(), hint.ink, hint.cut), (body(13.0), pal.dim, false), "the hint, dim, whole");
    assert!(near(hint.rect.min.x, 216.0), "from the field's left: {:?}", hint.rect);
    let on = rig.baseline(Rangef::new(272.0, 290.0), body(13.0));
    assert!(near(hint.baseline, on), "by its capitals on 272-290: {} for {on}", hint.baseline);
    let title = "Cassini VI, live at Kepler ".repeat(8);
    assert!(title.chars().count() >= 200);
    let shot = rig.rest(&named("Late night", 10, &title), away);
    let hint = shot.texts().into_iter().find(|d| d.words.starts_with("Enter adds ")).expect("the hint");
    assert!(hint.words.ends_with(" to it \u{b7} Esc back") && hint.words.contains('\u{2026}'), "its title cut, its keys whole: {:?}", hint.words);
    assert!(!hint.cut && hint.rect.max.x <= 584.01, "inside the window: {:?}", hint.rect);
}

/// Mysterons as the server's full block has it at `path`: every one of
/// Song Info's nineteen facts, rated 9 on the wire (four and a half stars).
fn mysterons(path: &str) -> crate::api::types::Track {
    use crate::api::types::{Track, TrackMetadata};
    let metadata = TrackMetadata {
        title: Some("Mysterons".into()),
        artist: Some("Portishead".into()),
        album: Some("Dummy".into()),
        year: Some(1994),
        track: Some(1),
        track_total: Some(11),
        disk: Some(1),
        disc_total: Some(2),
        duration: Some(306.0),
        bpm: Some(70),
        musical_key: Some("8A".into()),
        genres: vec!["Trip hop".into(), "Downtempo".into()],
        format: Some("flac".into()),
        bitrate: Some(912_000),
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        file_size: Some(31_234_567),
        play_count: Some(42),
        rating: Some(9),
        ..Default::default()
    };
    Track { filepath: path.into(), metadata }
}

/// Cassini's sheet with Song Info over it, its cursor on Song Info, the
/// facts of `track` as the view words them.
fn informed(track: &crate::api::types::Track) -> SheetView {
    let facts = super::super::info_facts(track);
    SheetView { cursor: Some(4), layer: Layer::Info(InfoView { facts }), ..cassini() }
}

/// Song Info over the sheet (D-S3-24, §6.7): at 800×480 with the full
/// block's nineteen facts its window 120-680 by 25-455, titled "Song Info"
/// from 144 on 49-69, its close 634-662 by 45-73; one fact a row of 18 from
/// 89, its label dim in the small capitals from 144, its value 8 after a
/// column as wide as the widest label of them all (104 points at least):
/// words in the body and figures in the monospace in the text colour, the
/// path in the monospace's softer ink, the rating the kit's stars with
/// "4.5" in the gold 8 after them; label and value on the body's baseline
/// by its capitals on the row. A path of 300 letters is cut from its left
/// and keeps its file name, inside the window. The stars are paint only:
/// no hand over them, and a press on them is the frame's. Portuguese's and
/// French's labels make the column wider than 104, the values after it. At
/// the floor, where fourteen of the nineteen are on view, no value moves
/// as the facts scroll from the top to the foot, in every language:
/// Spanish's and Russian's widest label, Play count's, is off view at the
/// top and sets the column all the same. Path's end lost, or values that
/// move as the facts scroll, fail here.
#[test]
fn song_info_lists_its_facts_with_measured_labels_and_the_path_cut_from_the_left() {
    let Some(code) = crate::setup::tests::in_own_process(&["en", "es", "fr", "pt", "ru"]) else { return };
    let pal = Pal::now();
    // On the scrim, under every window.
    let away = pos2(400.0, 470.0);
    let path = format!("{}11 Mysterons.flac", "music/Portishead/Dummy (Deluxe Edition)/".repeat(8));
    assert!(path.chars().count() >= 300);
    let view = informed(&mysterons(&path));
    let Layer::Info(info) = &view.layer else { panic!("Song Info") };
    assert_eq!(info.facts.len(), 19, "{code}: every fact");
    let mut rig = Rig::new(800.0, 480.0);
    let widest = |rig: &Rig, facts: &[(String, Fact)]| rig.measure(|ui| facts.iter().map(|(label, _)| studio::small_caps_width(ui, label)).fold(0.0, f32::max));
    let column = widest(&rig, &info.facts).ceil().clamp(104.0, 160.0);
    let x = 144.0 + column + 8.0;
    if code == "pt" || code == "fr" {
        assert!(column > 104.0, "{code}: the column wider than 104: {column}");
    }

    let shot = rig.rest(&view, away);
    let frame = edges(120.0, 25.0, 680.0, 455.0);
    assert!(shot.outlined(Stroke::new(1.0, pal.edge_strong)).contains(&frame), "{code}: Song Info's window");
    let title = shot.texts().into_iter().find(|d| d.words == t!("gui.act.info") && d.font == strong(16.0)).expect("its title");
    assert!(near(title.rect.min.x, 144.0) && Rangef::new(49.0, 69.0).contains(title.rect.center().y), "{code}: its title: {:?}", title.rect);
    let spots = &shot.shown.spots;
    for spot in [(edges(0.0, 0.0, 800.0, 480.0), Act::InfoClose), (frame, Act::Guard), (edges(634.0, 45.0, 662.0, 73.0), Act::InfoClose)] {
        assert!(spots.contains(&spot), "{code}: {spot:?} in {spots:?}");
    }
    let texts = shot.texts();
    let found = |words: &str, font: &FontId| texts.iter().find(|d| d.words == words && d.font == *font).cloned();
    for (k, (label, fact)) in info.facts.iter().enumerate() {
        let row = Rangef::new(89.0 + 18.0 * k as f32, 107.0 + 18.0 * k as f32);
        let line = rig.baseline(row, body(13.0));
        let caps = found(&label.to_uppercase(), &strong(studio::LABEL_SIZE)).unwrap_or_else(|| panic!("{code}: {label:?}'s label"));
        assert!(caps.ink == pal.dim && near(caps.rect.min.x, 144.0) && caps.rect.max.x <= 144.0 + column + 0.01, "{code}: {label:?}'s label in its column: {caps:?}");
        assert!((caps.baseline - line).abs() < 0.51, "{code}: {label:?}'s label on the row's baseline: {} for {line}", caps.baseline);
        let (value, start) = match fact {
            Fact::Words(words) => (found(words, &body(13.0)).map(|d| (d, pal.text)), x),
            Fact::Figures(figures) => (found(figures, &mono(12.0)).map(|d| (d, pal.text)), x),
            Fact::Path(_) => {
                let cut = texts.iter().find(|d| d.words.ends_with("11 Mysterons.flac") && d.font == mono(12.0)).cloned();
                (cut.map(|d| (d, pal.soft)), x)
            }
            Fact::Rating(_) => (found("4.5", &mono(12.0)).map(|d| (d, pal.gold)), x + 5.0 * 11.0 + 8.0),
        };
        let (value, ink) = value.unwrap_or_else(|| panic!("{code}: {label:?}'s value {fact:?}"));
        assert_eq!(value.ink, ink, "{code}: {label:?}'s value's ink");
        assert!(near(value.rect.min.x, start) && value.rect.max.x <= 656.01, "{code}: {label:?}'s value from {start}: {:?}", value.rect);
        assert!(near(value.baseline, line), "{code}: {label:?}'s value on the row's baseline: {} for {line}", value.baseline);
        if let Fact::Path(_) = fact {
            assert!(value.words.starts_with('\u{2026}'), "{code}: the path cut from its left: {:?}", value.words);
        }
    }

    // The stars, paint only.
    let rated = info.facts.iter().position(|(_, fact)| matches!(fact, Fact::Rating(_))).expect("the rating");
    let star = pos2(x + 11.0 * 2.0 + 5.5, 98.0 + 18.0 * rated as f32);
    let shot = rig.rest(&view, star);
    assert!(!shot.hand(), "{code}: no hand over the stars");
    assert!(!shot.shown.spots.iter().any(|(_, act)| matches!(act, Act::Rate(_))), "{code}: no star listed");
    let tap = rig.pass(&view, None, vec![button(star, true)]);
    assert_eq!(tap.shown.presses, [(star, None)], "{code}: a press on them the frame's");
    let _ = rig.pass(&view, None, vec![button(star, false)]);

    // At the floor the facts scroll and no value moves.
    let mut rig = Rig::new(800.0, 384.0);
    if code == "es" || code == "ru" {
        let (all, on_view) = (widest(&rig, &info.facts), widest(&rig, &info.facts[..14]));
        assert!(all > on_view, "{code}: the widest label off view at the top: {all} over {on_view}");
    }
    for scroll in [0, 5] {
        rig.info.scroll = scroll;
        let shot = rig.rest(&view, away);
        let texts = shot.texts();
        let on_view = &info.facts[scroll..scroll + 14];
        let values: Vec<&Drawn> = on_view
            .iter()
            .filter_map(|(_, fact)| match fact {
                Fact::Words(words) => texts.iter().find(|d| d.words == *words && d.font == body(13.0)),
                Fact::Figures(figures) => texts.iter().find(|d| d.words == *figures && d.font == mono(12.0)),
                Fact::Path(_) => texts.iter().find(|d| d.words.ends_with("11 Mysterons.flac")),
                Fact::Rating(_) => None,
            })
            .collect();
        let rated = on_view.iter().filter(|(_, fact)| matches!(fact, Fact::Rating(_))).count();
        assert_eq!(values.len(), 14 - rated, "{code}: scrolled {scroll}: the values on view but the rating's");
        assert!(values.iter().all(|d| near(d.rect.min.x, x)), "{code}: scrolled {scroll}: every value from {x}: {values:?}");
    }
}

/// A connected server's song's sheet, its last row Open elsewhere…, whose
/// list hangs from it: the row in the accent's semibold, the keyboard's
/// cursor given up to the list.
fn hanging() -> SheetView {
    use SheetAction::{AddEnd, AddNext, Info, KeepCopy, OpenElsewhere, PlayNow};
    let tones = [(PlayNow, RowTone::Text), (AddNext, RowTone::Text), (AddEnd, RowTone::Text), (KeepCopy, RowTone::Accent), (Info, RowTone::Text), (OpenElsewhere, RowTone::Lit)];
    SheetView {
        badges: Badges { rating: None, facts: Vec::new(), from: Some(("Stage Peer B".into(), true)) },
        rows: tones.map(|(action, tone)| row(action, tone)).to_vec(),
        cursor: None,
        layer: Layer::Links,
        ..cassini()
    }
}

/// Open elsewhere's lines as the cells word an answer of four links:
/// CANONICAL over its one, SEARCH over three; the keys holding line `held`.
fn l2(held: Option<usize>) -> LinksView {
    let head = |key: &str| LinkLine::Head(t!(key).to_uppercase());
    let link = |k: usize, label: &str| LinkLine::Link(k, label.into());
    let lines = vec![
        head("gui.discover.links.canonical"),
        link(0, "MusicBrainz ISRC"),
        head("gui.discover.links.search"),
        link(1, "Search MusicBrainz"),
        link(2, "Search Deezer"),
        link(3, "Search Apple Music"),
    ];
    LinksView { lines, held }
}

/// `n` search links under their head.
fn searches(n: usize) -> LinksView {
    let head = LinkLine::Head(t!("gui.discover.links.search").to_uppercase());
    let links = (0..n).map(|k| LinkLine::Link(k, format!("Search engine {k:02}")));
    LinksView { lines: std::iter::once(head).chain(links).collect(), held: None }
}

/// Entry `k` of a list that hangs in `frame`: 2 in from its edges, 28 tall.
fn entry(frame: Rect, k: usize) -> Rect {
    Rect::from_min_size(pos2(frame.min.x + 2.0, frame.min.y + 2.0 + 28.0 * k as f32), vec2(frame.width() - 4.0, 28.0))
}

/// Open elsewhere's list hangs beside its row (D-S3-25, §6.8): at 800×480
/// on a connected server's song's six-row sheet, with six lines, its frame
/// 384-640 by 204-376 on the kit's hung ground (the panel's fill, the
/// accent's hairline, the lifted shadow), painted through a clip of its
/// part; its last line level with its row (346-374), its right on the rows'
/// right; the heads 10 in, each link 16 further in, under its head, every
/// line by its capitals on its entry. With thirty-one lines it rises over
/// the rows above to no higher than 4 under the close (134), eight lines on
/// view and a thumb at their right; at the floor the same, its row 298-326,
/// its top no higher than 86. It is as wide as its widest line, 256 at
/// least; where the row's label leaves less, the label wins: the list
/// stands 16 after the label's end, narrower, its long line cut; where the
/// label leaves nothing, the cells' narrowest, and nothing panics. A list
/// over the close or its label, or a clamp whose floor stood over its
/// ceiling, fails here.
#[test]
fn the_links_list_hangs_beside_its_row_rising_over_the_rows_never_over_the_close() {
    let _en = in_locale("en");
    let pal = Pal::now();
    // On the scrim, over the sheet.
    let away = pos2(400.0, 20.0);
    let view = hanging();
    let mut rig = Rig::new(800.0, 480.0);
    rig.links = Some(l2(None));
    let shot = rig.rest(&view, away);
    let frame = edges(384.0, 204.0, 640.0, 376.0);
    assert_eq!(shot.shown.links_at, Some(frame), "six lines beside the sixth row");
    assert!(shot.outlined(Stroke::new(1.0, pal.accent)).contains(&frame), "the accent's hairline");
    assert!(shot.fills(pal.panel).iter().any(|(rect, _)| *rect == frame), "the panel's fill");
    assert!(shot.shadows().contains(&(frame.translate(vec2(0.0, 10.0)), Color32::from_black_alpha(115))), "the lifted shadow");
    let part = studio::lifted_reach(frame);
    assert!(shot.shown.parts.iter().any(|p| p.rect == part), "its part: {:?}", shot.shown.parts);
    let clipped: Vec<&str> = shot
        .full
        .shapes
        .iter()
        .filter(|shape| shape.clip_rect == part)
        .filter_map(|shape| match &shape.shape {
            Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        })
        .collect();
    assert_eq!(clipped.len(), 6, "every line painted through a clip of its part: {clipped:?}");

    let row = Rangef::new(346.0, 374.0);
    assert_eq!(entry(frame, 5).y_range(), row, "its last line level with its row");
    let lines = [("CANONICAL", 0, 396.0), ("MusicBrainz ISRC", 1, 412.0), ("SEARCH", 2, 396.0), ("Search Apple Music", 5, 412.0)];
    for (words, k, x) in lines {
        let drawn = shot.text(words);
        assert!(near(drawn.rect.min.x, x), "{words:?} from {x}: {:?}", drawn.rect);
        let font = if x < 400.0 { strong(studio::LABEL_SIZE) } else { body(13.0) };
        let on = rig.baseline(entry(frame, k).y_range(), font);
        assert!(near(drawn.baseline, on), "{words:?} by its capitals on its entry: {} for {on}", drawn.baseline);
    }
    let spots = &shot.shown.spots;
    let fold = Act::Disc(DiscAct::LinksFold);
    for spot in [(edges(0.0, 0.0, 800.0, 480.0), fold), (frame, Act::Guard), (entry(frame, 4), Act::Disc(DiscAct::LinkOpen(2)))] {
        assert!(spots.contains(&spot), "{spot:?} in {spots:?}");
    }

    // Thirty-one lines: eight on view, never over the close; at the floor
    // too.
    for (h, frame) in [(480.0, edges(384.0, 148.0, 640.0, 376.0)), (384.0, edges(384.0, 100.0, 640.0, 328.0))] {
        let mut rig = Rig::new(800.0, h);
        rig.links = Some(searches(30));
        let shot = rig.rest(&view, away);
        assert_eq!(shot.shown.links_at, Some(frame), "thirty-one lines at 800×{h}");
        let close = shot.geom.sheet.close_rect();
        assert!(frame.min.y >= close.max.y + 4.0 && frame.min.y - 28.0 < close.max.y + 4.0, "as high as it may stand, under the close {close:?}");
        let links = shot.texts().into_iter().filter(|d| d.words.starts_with("Search engine")).count();
        assert_eq!(links, 7, "the head and seven links on view at 800×{h}");
        let thumb = shot.fills(pal.dim.gamma_multiply(studio::THUMB_REST)).into_iter().filter(|(rect, _)| near(rect.max.x, 636.0)).count();
        assert_eq!(thumb, 1, "a thumb at their right at 800×{h}");
    }

    // A label that leaves less than 256: the list 16 after it, its long
    // line cut.
    let mut rig = Rig::new(800.0, 480.0);
    let label = (1..40).map(|n| format!("Open elsewhere{}", ", far".repeat(n))).find(|w| rig.width(w, strong(14.0)) > 230.0).expect("a long label");
    let mut long = hanging();
    long.rows[5].words = label.clone();
    let mut lines = l2(None);
    lines.lines[1] = LinkLine::Link(0, "MusicBrainz ISRC, the recording's own page with every release it is on".into());
    rig.links = Some(lines);
    let shot = rig.rest(&long, away);
    let end = shot.text(&label).rect.max.x;
    let frame = shot.shown.links_at.expect("the list");
    assert_eq!(frame.min.x, (end + 16.0).ceil(), "16 after the label, which ends at {end}");
    assert!(frame.width() < 256.0 && frame.max.x == 640.0, "narrower, its right where it was: {frame:?}");
    let cut = shot.texts().into_iter().find(|d| d.words.starts_with("MusicBrainz ISRC")).expect("the long link");
    assert!(cut.cut && cut.rect.max.x <= frame.max.x - 12.0 + 0.01, "cut inside its entry: {cut:?}");
    // One that leaves nothing.
    long.rows[5].words = format!("Open elsewhere{}", ", far".repeat(80));
    let shot = rig.rest(&long, away);
    let frame = shot.shown.links_at.expect("the list");
    assert!(near(frame.width(), 96.0) && frame.max.x == 640.0, "the cells' narrowest: {frame:?}");
}

/// Open elsewhere's lines say what the cells' say, each in its look
/// (D-S3-25, D-S3-26): "asking…" in the accent, 10 in; the failure's head
/// with its "! " and its reason in the gold, 10 in, and Try again in the
/// accent 16 further in, filled in the accent with its words in the ink on
/// it where the keys hold it, as they do while it stands alone, its press
/// asking again; "no links" dim; the heads in the small capitals, dim, and
/// the links in the body in the text colour, the one the keys hold filled
/// in the accent with its words in the ink on it, the one under the
/// pointer raised with the hand, its press opening it; a press on a head
/// is the frame's. A link too long for the list is cut with an ellipsis
/// inside its entry. A line in another's ink, or a held line left unfilled,
/// fails here.
#[test]
fn the_links_lists_lines_say_asking_failure_none_heads_and_links() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let away = pos2(400.0, 20.0);
    let view = hanging();
    let look = |shot: &Shot, words: &str| {
        let drawn = shot.text(words);
        (drawn.font, drawn.ink, drawn.rect.min.x)
    };
    let held = |shot: &Shot| shot.fills(pal.accent).into_iter().filter(|(_, corners)| *corners == CornerRadius::same(2)).map(|(rect, _)| rect).collect::<Vec<_>>();

    // Asking: one line, 384-640 by 344-376.
    let mut rig = Rig::new(800.0, 480.0);
    rig.links = Some(LinksView { lines: vec![LinkLine::Words("asking\u{2026}".into(), LineTone::Accent)], held: None });
    let shot = rig.rest(&view, away);
    assert_eq!(shot.shown.links_at, Some(edges(384.0, 344.0, 640.0, 376.0)), "one line, level with its row");
    assert_eq!(look(&shot, "asking\u{2026}"), (body(13.0), pal.accent, 396.0), "asking, in the accent, 10 in");

    // The failure, Try again held.
    let (head, reason) = ("! couldn't get links:", "the links plug-in timed out");
    let failed = vec![LinkLine::Words(head.into(), LineTone::Gold), LinkLine::Words(reason.into(), LineTone::Gold), LinkLine::Retry];
    rig.links = Some(LinksView { lines: failed, held: Some(2) });
    let shot = rig.rest(&view, away);
    let frame = shot.shown.links_at.expect("the failure's list");
    assert_eq!(look(&shot, head), (body(13.0), pal.gold, 396.0), "the failure's head in the gold, behind its bang");
    assert_eq!(look(&shot, reason), (body(13.0), pal.gold, 396.0), "its reason in the gold");
    let again = t!("gui.discover.retry").to_string();
    assert_eq!(look(&shot, &again), (body(13.0), pal.on_accent, 412.0), "Try again 16 further in, held");
    assert_eq!(held(&shot), [entry(frame, 2)], "its entry filled in the accent");
    let at = entry(frame, 2).center();
    let _ = rig.rest(&view, at);
    let tap = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(tap.shown.presses, [(at, Some(Act::Disc(DiscAct::LinksRetry)))], "Try again asks again");
    let _ = rig.pass(&view, None, vec![button(at, false)]);
    rig.links.as_mut().expect("the lines").held = None;
    let shot = rig.rest(&view, away);
    assert_eq!(look(&shot, &again).1, pal.accent, "Try again at rest, in the accent");

    // None.
    let none = "no links for this song";
    rig.links = Some(LinksView { lines: vec![LinkLine::Words(none.into(), LineTone::Dim)], held: None });
    let shot = rig.rest(&view, away);
    assert_eq!(look(&shot, none), (body(13.0), pal.dim, 396.0), "none, dim");

    // The links, the keys holding Search Deezer.
    let mut rig = Rig::new(800.0, 480.0);
    rig.links = Some(l2(Some(4)));
    let shot = rig.rest(&view, away);
    let frame = shot.shown.links_at.expect("the links' list");
    assert_eq!(look(&shot, "CANONICAL"), (strong(studio::LABEL_SIZE), pal.dim, 396.0), "a head in the small capitals, dim");
    assert_eq!(look(&shot, "Search MusicBrainz"), (body(13.0), pal.text, 412.0), "a link in the text colour");
    assert_eq!(look(&shot, "Search Deezer"), (body(13.0), pal.on_accent, 412.0), "the held link in the ink on the accent");
    assert_eq!(held(&shot), [entry(frame, 4)], "its entry filled in the accent");

    // The pointer on Search MusicBrainz: raised, the hand, its press opens
    // it; a press on a head is the frame's.
    let at = entry(frame, 3).center();
    let shot = rig.rest(&view, at);
    let raised: Vec<Rect> = shot.fills(pal.raised).into_iter().map(|(rect, _)| rect).collect();
    assert!(raised.contains(&entry(frame, 3)) && shot.hand(), "the pointer's link raised, with the hand: {raised:?}");
    assert_eq!(look(&shot, "Search MusicBrainz").1, pal.text, "its words as at rest");
    let tap = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(tap.shown.presses, [(at, Some(Act::Disc(DiscAct::LinkOpen(1))))], "its press opens it");
    let _ = rig.pass(&view, None, vec![button(at, false)]);
    let at = entry(frame, 2).center();
    let shot = rig.rest(&view, at);
    assert!(!shot.hand(), "no hand over a head");
    let tap = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(tap.shown.presses, [(at, None)], "a press on a head is the frame's");
    let _ = rig.pass(&view, None, vec![button(at, false)]);

    // A link too long for the list: cut inside its entry.
    let long = "Search MusicBrainz for the recording, its releases and every artist credited on it";
    let mut lines = l2(None);
    lines.lines[3] = LinkLine::Link(1, long.into());
    rig.links = Some(lines);
    let shot = rig.rest(&view, away);
    let frame = shot.shown.links_at.expect("the list");
    let cut = shot.texts().into_iter().find(|d| d.words.starts_with("Search MusicBrainz for")).expect("the long link");
    assert!(cut.cut && cut.rect.max.x <= entry(frame, 3).max.x - 10.0 + 0.01, "cut with an ellipsis inside its entry: {cut:?}");
}

/// A link that comes up under a still pointer as Open elsewhere's list moves
/// lights with no move of the hand (library-shell.md clause 28; the kit's
/// rows, each a slot whose id is its place on view). With thirty searches
/// at 800×480, eight lines on view, the pointer resting on the fourth line
/// raises it with the hand; the list stepped a line by a notch of the
/// wheel, the pass that draws the next link on that line owes the next pass
/// at once, which raises it with the hand and owes nothing more, and a
/// press there opens that link. Keyed by its number in the answer and not
/// its place, the link that came up was no news to egui: nothing lit and no
/// pass was owed, the line dim until the hand moved.
#[test]
fn a_link_that_comes_up_under_a_still_pointer_as_the_list_moves_lights() {
    let _en = in_locale("en");
    let pal = Pal::now();
    let view = hanging();
    let mut rig = Rig::new(800.0, 480.0);
    rig.links = Some(searches(30));
    let frame = rig.rest(&view, pos2(400.0, 20.0)).shown.links_at.expect("the list");
    // The fourth line, short of the thumb's gutter.
    let line = entry(frame, 3);
    let line = Rect::from_min_size(line.min, vec2(line.width() - studio::HUNG_GUTTER, line.height()));
    let at = line.center();
    let raised = |shot: &Shot| shot.fills(pal.raised).iter().any(|(rect, _)| *rect == line);
    let shot = rig.rest(&view, at);
    assert!(raised(&shot) && shot.hand(), "Search engine 02 under the pointer, raised with the hand");

    // A notch of the wheel over the list: its view a line on.
    rig.hung.step(1);
    let moved = rig.pass(&view, None, Vec::new());
    assert!(line.contains(moved.text("Search engine 03").rect.center()), "the next link on the pointer's line");
    assert_eq!(moved.shown.wake, Some(Duration::ZERO), "the link that came up owes the next pass at once");
    let lit = rig.pass(&view, None, Vec::new());
    assert!(raised(&lit) && lit.hand(), "it lights with the hand, the hand still");
    assert_eq!(lit.shown.wake, None, "and nothing more is owed");
    let tap = rig.pass(&view, None, vec![button(at, true)]);
    assert_eq!(tap.shown.presses, [(at, Some(Act::Disc(DiscAct::LinkOpen(3))))], "a press there opens it");
    let _ = rig.pass(&view, None, vec![button(at, false)]);
}

// ── Every language, every scale ─────────────────────────────────────────────

/// In every language the modal layer's words stand inside their windows,
/// each whole or cut with an ellipsis inside its room: at 800×480 and at
/// the floor, a connected server's song's seven-row sheet (whose it is,
/// online), your own rated song's with its facts and Remove, a lead's form
/// with Get it's plug-in and a failed job's word, the picker with names and
/// in each of its states, the New playlist form with a short title and a
/// long one, Song Info with the full block, and Open elsewhere's list
/// asking, failed, with no links and with links under their heads. A text
/// stands in the room of the window its middle is in, the sheet's and its
/// layers' 24 in from their frames, the list's 2 in from its frame; the
/// badge row's facts stand whole or not at all; Song Info's labels stand in
/// a column as wide as the widest, 104 to 160, a longer one cut; the hint's
/// keys stand whole after the song's title; the failure's head stands whole
/// with its "! ". A word that ran out of its window would be cut off by the
/// window's edge, with nothing to say so.
#[test]
fn the_modal_layer_in_every_language_inside_its_windows() {
    use SheetAction::{AddEnd, AddNext, AddPlaylist, GetIt, Info, KeepCopy, OpenElsewhere, PlayNow, Remove};
    let Some(code) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let pal = Pal::now();
    let tone = |action: SheetAction| match action {
        Remove => RowTone::Danger,
        KeepCopy | GetIt(_) => RowTone::Accent,
        _ => RowTone::Text,
    };
    let rows = |actions: &[SheetAction]| actions.iter().map(|action| row(*action, tone(*action))).collect::<Vec<_>>();
    let facts = vec![Badge::Figures("\u{266a} 11B".into()), Badge::Figures("96 BPM".into())];
    let theirs = SheetView {
        badges: Badges { rating: None, facts, from: Some(("Stage Peer B".into(), true)) },
        rows: rows(&[PlayNow, AddNext, AddEnd, KeepCopy, AddPlaylist, Info, OpenElsewhere]),
        ..cassini()
    };
    let mut own = cassini();
    own.badges.facts[2] = Badge::Words(t!("gui.act.lyrics").to_string());
    own.rows = rows(&[PlayNow, AddNext, AddEnd, AddPlaylist, Info, Remove]);
    let mut lead = escape_velocity();
    lead.rows[1].plugin = Some("Peer fetch".into());
    lead.rows[1].job = Some((crate::gui::keep::mark_word(JobMark::Failed), JobMark::Failed));
    let head = format!("! {}", t!("gui.discover.links.failed"));
    let failed = vec![LinkLine::Words(head.clone(), LineTone::Gold), LinkLine::Words("timed out".into(), LineTone::Gold), LinkLine::Retry];
    let lines = |lines: Vec<LinkLine>, held: Option<usize>| Some(LinksView { lines, held });
    let asking = vec![LinkLine::Words(crate::gui::keep::ell(&t!("gui.discover.asking")), LineTone::Accent)];
    let none = vec![LinkLine::Words(t!("gui.discover.links.none").to_string(), LineTone::Dim)];
    let long = "Cassini VI, live at Kepler ".repeat(8);
    let path = format!("{}11 Mysterons.flac", "music/Portishead/Dummy/".repeat(4));
    let views: [(&str, SheetView, Option<LinksView>); 14] = [
        ("a connected server's song's sheet", theirs, None),
        ("your own song's sheet", own, None),
        ("a lead's form", lead, None),
        ("the picker", picking(mixes(3), 1), None),
        ("the picker, listing", picking(Names::Listing, 0), None),
        ("the picker, failed", picking(Names::Failed, 0), None),
        ("the picker, none yet", picking(mixes(0), 0), None),
        ("New playlist", named("Late night", 10, "Cassini VI"), None),
        ("New playlist, a long title", named("Late night", 10, &long), None),
        ("Song Info", informed(&mysterons(&path)), None),
        ("the links, asking", hanging(), lines(asking, None)),
        ("the links, failed", hanging(), lines(failed, Some(2))),
        ("the links, none", hanging(), lines(none, None)),
        ("the links", hanging(), l2(Some(1)).into()),
    ];
    // What follows the song's title in the hint: its keys.
    let keys = t!("gui.act.name_hint", title = "\u{1}").split('\u{1}').nth(1).unwrap_or_default().to_string();
    for (w, h) in [(800.0, 480.0), (800.0, 384.0)] {
        for (what, view, links) in &views {
            let what = format!("{code}, {what} at {w}\u{d7}{h}");
            let mut rig = Rig::new(w, h);
            rig.links = links.clone();
            let shot = rig.rest(view, pos2(4.0, h - 4.0));
            let (geom, screen) = (&shot.geom, shot.geom.screen);
            // Each window's part, which its words paint through, and its room.
            let windows: Vec<(Rect, Rect)> = [
                shot.shown.links_at.map(|frame| (studio::lifted_reach(frame).intersect(screen), frame.shrink(2.0))),
                geom.layer.map(|window| (window.part(screen), window.inner)),
                Some((geom.sheet.part(screen), geom.sheet.inner)),
            ]
            .into_iter()
            .flatten()
            .collect();
            let mut words = 0;
            for clipped in &shot.full.shapes {
                let Shape::Text(text) = &clipped.shape else { continue };
                words += 1;
                let (rect, says) = (Rect::from_min_size(text.pos, text.galley.size()), text.galley.text());
                // The window whose part, the smallest that holds it, it paints in.
                let holding = windows.iter().filter(|(part, _)| part.expand(0.01).contains_rect(clipped.clip_rect));
                let room = holding.min_by(|a, b| a.0.area().total_cmp(&b.0.area())).map(|(_, room)| *room);
                let room = room.unwrap_or_else(|| panic!("{what}: {says:?} in no window, clipped to {:?}", clipped.clip_rect));
                assert!(rect.min.x >= room.min.x - 0.5 && rect.max.x <= room.max.x + 0.5, "{what}: {says:?} in {rect:?}, its room {room:?}");
                if text.galley.elided {
                    let last = text.galley.rows.last().and_then(|row| row.row.glyphs.last()).map(|glyph| glyph.chr);
                    assert_eq!(last, Some('\u{2026}'), "{what}: {says:?} is cut");
                }
            }
            assert!(words > 3, "{what}: {words} lines of words");
            let texts = shot.texts();
            if view.layer == Layer::None {
                let badges: Vec<&Drawn> = texts.iter().filter(|d| geom.badges.contains(d.rect.center())).collect();
                assert!(!badges.is_empty() && badges.iter().all(|d| !d.cut), "{what}: the badge row whole or left out: {badges:?}");
            }
            if let Layer::Info(info) = &view.layer {
                let widest = rig.measure(|ui| info.facts.iter().map(|(label, _)| studio::small_caps_width(ui, label)).fold(0.0, f32::max));
                let column = widest.ceil().clamp(104.0, 160.0);
                let x = geom.layer.expect("Song Info's window").inner.min.x;
                let labels: Vec<&Drawn> = texts.iter().filter(|d| d.font == strong(studio::LABEL_SIZE) && d.ink == pal.dim).collect();
                assert!(!labels.is_empty(), "{what}: its labels");
                for label in labels {
                    assert!(near(label.rect.min.x, x) && label.rect.max.x <= x + column + 0.5, "{what}: {label:?} in its column {column}");
                    assert!(!label.cut || widest > 160.0, "{what}: {label:?} cut only past the column's 160");
                }
            }
            if let Layer::Picker(PickerView { naming: Some(_), .. }) = &view.layer {
                let hint = texts.iter().find(|d| d.font == body(13.0) && d.ink == pal.dim && d.words.contains("Cassini VI"));
                let hint = hint.unwrap_or_else(|| panic!("{what}: the hint"));
                assert!(hint.words.ends_with(&keys) && !hint.cut, "{what}: its keys whole after the title: {hint:?}");
            }
            if links.as_ref().is_some_and(|links| links.lines.first() == Some(&LinkLine::Words(head.clone(), LineTone::Gold))) {
                let drawn = shot.texts().into_iter().find(|d| d.words.starts_with("! ")).unwrap_or_else(|| panic!("{what}: the failure's head"));
                assert!(drawn.words == head && !drawn.cut, "{what}: its head whole, with its bang: {drawn:?}");
            }
        }
    }
}

/// Every line on the sheet's rows and its layers' keeps the feet of its
/// letters inside its row at every scale, 1, 1.25, 1.5, 2 and 3, in the
/// face in use: the head's title, byline and spec rows, the badge row's
/// facts in the body and the monospace, the sheet's 28-point rows, a lead's
/// with Get it's plug-in, the picker's New playlist and names, Song Info's
/// 18-point facts and Open elsewhere's lines and its heads, each with the
/// letters that hang lowest ("gjpqy()", ogoneks). A line stood on its row's
/// middle by its line box would run its feet into the next row, whose fill
/// cuts them off.
#[test]
fn every_line_on_the_sheets_rows_keeps_its_feet_inside_at_every_scale() {
    use egui::emath::GuiRounding;
    let _en = in_locale("en");
    let pal = Pal::now();
    let low = "gjpqy() \u{105}\u{119} \u{17c}\u{f3}\u{142}\u{107}";
    let lowered = |view: &mut SheetView| {
        for row in &mut view.rows {
            row.words = format!("{} {low}", row.words);
        }
    };
    let mut sheet = cassini();
    sheet.head.title = format!("Jupiter {low}");
    sheet.head.byline = format!("Vela {low}");
    sheet.head.spec = format!("FLAC 3:21 {low}");
    sheet.badges.facts = vec![Badge::Figures(format!("({low})")), Badge::Words(format!("Lyrics {low}"))];
    lowered(&mut sheet);
    let mut lead = escape_velocity();
    lead.rows[1].plugin = Some(format!("Peer {low}"));
    lowered(&mut lead);
    let mut track = mysterons("music/gjpqy/\u{105}\u{119}.flac");
    track.metadata.title = Some(format!("Mysterons {low}"));
    track.metadata.genres = vec![format!("Trip hop {low}")];
    let names = Names::Listed(vec![format!("Mix {low}"), format!("Road ({low})")]);
    let links = LinksView {
        lines: vec![
            LinkLine::Head("SEARCH (GJPQY) \u{104}\u{118}".to_string()),
            LinkLine::Link(0, format!("Search {low}")),
            LinkLine::Words(format!("! {low}"), LineTone::Gold),
            LinkLine::Retry,
        ],
        held: Some(1),
    };
    let views: [(&str, SheetView, Option<LinksView>); 5] = [
        ("the sheet", sheet, None),
        ("a lead's form", lead, None),
        ("the picker", SheetView { layer: Layer::Picker(PickerView { row: 1, names, naming: None, title: "Cassini VI".into() }), ..cassini() }, None),
        ("Song Info", informed(&track), None),
        ("Open elsewhere's list", hanging(), Some(links)),
    ];
    for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
        for (what, view, links) in &views {
            let what = format!("{what} at {ppp}");
            let mut rig = Rig::scaled(800.0, 480.0, ppp);
            rig.links = links.clone();
            let shot = rig.rest(view, pos2(4.0, 476.0));
            let geom = &shot.geom;
            // The rows a line may stand on, by the part each window paints
            // through: the sheet's, the layer's over it, the list's.
            let mut parts = Vec::new();
            let head = geom.head.min.y;
            let mut rows = vec![Rangef::new(head, head + 20.0), Rangef::new(head + 20.0, head + 38.0), Rangef::new(head + 38.0, head + 56.0)];
            rows.push(geom.badges.y_range());
            rows.extend((0..geom.rows_fit).map(|k| Rangef::new(geom.rows.min.y + 28.0 * k as f32, geom.rows.min.y + 28.0 * (k + 1) as f32)));
            parts.push((geom.sheet.part(geom.screen), rows));
            if let Some(window) = geom.layer {
                let (title, each, n) = match &view.layer {
                    Layer::Info(_) => (t!("gui.act.info"), 18.0, geom.fit),
                    _ => (t!("gui.act.add_playlist"), 28.0, geom.fit + 1),
                };
                let top = rig.measure(|ui| studio::window_title(ui, window, &title, &pal));
                parts.push((window.part(geom.screen), (0..n).map(|k| Rangef::new(top + each * k as f32, top + each * (k + 1) as f32)).collect()));
            }
            if let Some(frame) = shot.shown.links_at {
                parts.push((studio::lifted_reach(frame).intersect(geom.screen), (0..4).map(|k| entry(frame, k).y_range()).collect()));
            }
            let mut stood = 0;
            for clipped in &shot.full.shapes {
                let Shape::Text(text) = &clipped.shape else { continue };
                let laid = Rect::from_min_size(text.pos, text.galley.size());
                let Some((_, rows)) = parts.iter().find(|(part, _)| *part == clipped.clip_rect) else { continue };
                let Some(row) = rows.iter().find(|row| row.contains(laid.center().y)) else { continue };
                stood += 1;
                let ink = text.galley.mesh_bounds.translate(text.pos.round_to_pixels(ppp).to_vec2());
                let says = text.galley.text();
                assert!(ink.min.y >= row.min - 0.01 && ink.max.y <= row.max + 0.01, "{what}: the ink of {says:?} is in {:?}, its row {row:?}", ink.y_range());
            }
            assert!(stood > 5, "{what}: {stood} lines on rows");
        }
    }
}
