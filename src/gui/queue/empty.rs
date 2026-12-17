//! The empty queue drawn by egui in the GUI's own window, a part of the queue
//! panel on the chrome's layer (src/gui/chrome.rs): the words that say it is
//! empty and, while the DJ is armed, the ways to give it an opening song
//! (auto-dj contract, clauses 16 and 62). A press on one reports the act its
//! cells register.
//!
//! The look is the canvas's (the Queue board's fifth crop; decision D13).
//! The label stands dim on the first item's first line, and with the DJ off
//! it is all there is. Armed, there stand under it: the hint, dim, wrapped
//! at the panel's width in three lines at most, as the cells wrap theirs;
//! two form buttons as wide as the panel, the lead for a random song and one
//! for a song of the library, bare of the cells' arrows; and, where the
//! server has songs played last, a select chip for their list. Words too
//! long for a button are cut with an ellipsis in its box (R5). At the floor,
//! under a hint of three lines, it all ends 40 points above the bar.
//!
//! The list itself is the chrome's modal layer's, drawn by egui from the
//! chip this same pass drew (src/gui/dj/egui_view.rs); the chip's place is
//! handed back too, for the list's slot to close it where no chip stands.
//! While it hangs the chip is lit, as the cells light their words, and
//! takes no press: the list's catcher, over the whole window, has them all.

use egui::{Align2, Id, Pos2, Rangef, Rect, Ui, pos2, vec2};
use rust_i18n::t;

use crate::gui::Act;
use crate::gui::dj::EmptyQueue;
use crate::gui::window::studio::{self, FORM_BUTTON_H, Gate, HIT, Pal, Para, body};

/// A line of the panel's words, and the air between the openers.
const LINE: f32 = 16.0;
const GAP: f32 = 8.0;
/// The label's words, and the hint's.
const SIZE: f32 = 13.0;
/// The most lines the hint takes, the cells' three.
const HINT_LINES: usize = 3;

/// What the empty queue's face did this pass.
#[derive(Default)]
pub(crate) struct EmptyShown {
    /// This pass's press, where an opener took it, and the opener's act.
    pub press: Option<(Pos2, Act)>,
    /// Each opener and its act, for the script's dumps; not the chip while
    /// its list hangs.
    pub spots: Vec<(Rect, Act)>,
    /// Where Recently played's chip is drawn, for its list to hang by.
    pub chip: Option<Rect>,
}

/// The empty queue on `ui` (a child over the queue's cells, clipped to them,
/// the ground painted) in `panel`, the panel's column from the first item's
/// top, whose first line is the label's, down to the bar; and what the armed
/// DJ `offers` under it.
pub(crate) fn show(ui: &Ui, panel: Rect, offers: EmptyQueue, gate: &Gate, pal: &Pal) -> EmptyShown {
    let mut out = EmptyShown::default();
    let (left, width) = (panel.min.x, panel.width());
    let at = pos2(left, studio::caps_mid(ui, Rangef::new(panel.min.y, panel.min.y + LINE), &body(SIZE)));
    studio::text(ui, at, &t!("gui.queue.empty"), body(SIZE), pal.dim, width, Align2::LEFT_CENTER);
    if !offers.armed {
        return out;
    }
    let hint = Para::new(&t!("gui.queue.empty_dj_hint"), body(SIZE), pal.dim).spaced(LINE).rows(HINT_LINES);
    let mut top = hint.paint(ui, pos2(left, panel.min.y + LINE + GAP), width).max.y + GAP;
    for (id, words, lead, act) in [
        ("library-queue-random", t!("gui.queue.empty_dj_random"), true, Act::DjSurprise),
        ("library-queue-choose", t!("gui.queue.empty_dj_choose"), false, Act::DjPick),
    ] {
        let rect = Rect::from_min_size(pos2(left, top), vec2(width, FORM_BUTTON_H));
        let hot = opener(ui, gate, &mut out, rect, id, act);
        studio::form_button_look(ui, rect, &words, lead, hot, pal);
        top = rect.max.y + GAP;
    }
    if offers.recent {
        let words = t!("gui.dj.first_recent");
        let rect = studio::select_chip_rect(ui, pos2(left, top + HIT / 2.0), &words);
        let hot = !offers.open && opener(ui, gate, &mut out, rect, "library-queue-recent", Act::DjRecentOpen);
        studio::select_chip_look(ui, rect, &words, hot, offers.open, pal);
        out.chip = Some(rect);
    }
    out
}

/// An opener in `rect` that works `act`: its press taken and its spot listed
/// in `out`. Returns whether the pointer lights it.
fn opener(ui: &Ui, gate: &Gate, out: &mut EmptyShown, rect: Rect, id: &str, act: Act) -> bool {
    let response = gate.sense(ui, rect, Id::new(id));
    if let Some(press) = gate.took(ui, response.as_ref()) {
        out.press = Some((press, act.clone()));
    }
    out.spots.push((rect, act));
    gate.hot(response.as_ref())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::{Color32, CursorIcon, Event, FontId, FullOutput, Galley, Modifiers, PointerButton, RawInput, Shape, ViewportId};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::{Position, Rect as CellRect};

    use super::*;
    use crate::api::types::{Track, TrackMetadata};
    use crate::gui::queue::tests::gui_with;
    use crate::gui::window::panel::{Cells, fonts_for_titles};
    use crate::gui::window::studio::strong;
    use crate::gui::{Faces, Gui, bar, dj, render};
    use crate::setup::tests::{in_locale, in_own_process};
    use crate::tui::worker::Event as News;

    /// The session's server, and the one the DJ is armed on.
    const HOST: &str = "http://host:3000";

    /// Everything the armed DJ can offer, its list up or not.
    const OFFERS: EmptyQueue = EmptyQueue { armed: true, recent: true, open: false };
    const OPEN: EmptyQueue = EmptyQueue { armed: true, recent: true, open: true };

    /// A session whose queue ran out with the DJ armed, the songs played
    /// last on its server in hand.
    fn armed_gui() -> Gui {
        let mut gui = gui_with(Vec::new());
        gui.app.dj_server = Some(HOST.into());
        // What an armed DJ's empty queue asks for, and the answer.
        gui.pend(Vec::new());
        let song = |title: &str| Track {
            filepath: format!("{title}.mp3"),
            metadata: TrackMetadata { title: Some(title.into()), ..TrackMetadata::default() },
        };
        let effects = gui.app.apply_event(News::DjRecent { identity: HOST.into(), tracks: vec![song("Manor"), song("High Hopes")] });
        gui.pend(effects);
        gui
    }

    /// The Gui drawn in cells at the window's opening size, every face off:
    /// its rows. Its registry then says what a press on each cell works.
    fn draw_cells(gui: &mut Gui) -> Vec<String> {
        gui.chrome.forced = Some(Faces::default());
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..30).map(|y| (0..100).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect()
    }

    /// What a press on the first cell of `needle` works in those rows.
    fn cells_act(gui: &Gui, rows: &[String], needle: &str) -> Option<Act> {
        let at = rows.iter().enumerate().find_map(|(y, row)| {
            let x = row[..row.find(needle)?].chars().count();
            Some(Position { x: x as u16, y: y as u16 })
        });
        gui.ui.hit(at.unwrap_or_else(|| panic!("no {needle:?} in the cells:\n{}", rows.join("\n"))))
    }

    fn moved(at: Pos2) -> Event {
        Event::PointerMoved(at)
    }

    fn button(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() }
    }

    /// Words a pass drew: what they say whole, where, their ink and face, the
    /// baseline their first letter stands on, and how they were laid out.
    struct Words {
        text: String,
        rect: Rect,
        ink: Color32,
        font: FontId,
        baseline: f32,
        galley: Arc<Galley>,
    }

    impl Words {
        /// The letters drawn, an ellipsis where they were cut.
        fn drawn(&self) -> String {
            self.galley.rows.iter().flat_map(|row| row.row.glyphs.iter().map(|g| g.chr)).collect()
        }

        /// Its lines, each from its top to its foot, where they were drawn.
        fn lines(&self) -> Vec<egui::Rangef> {
            let top = self.rect.min.y;
            self.galley.rows.iter().map(|row| egui::Rangef::new(top + row.rect().min.y, top + row.rect().max.y)).collect()
        }
    }

    /// What a pass of the face gave: what its last run returned, the presses
    /// its runs took added up, how many runs egui made, what it drew, and how
    /// far under its line's middle the label stands on its baseline in the
    /// face in use.
    struct Shot {
        shown: EmptyShown,
        presses: Vec<(Pos2, Act)>,
        runs: usize,
        full: FullOutput,
        label: f32,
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
                            rect: Rect::from_min_size(t.pos, t.galley.size()),
                            ink: format.color,
                            font: format.font_id.clone(),
                            baseline: t.pos.y + row.pos.y + row.row.glyphs.first()?.pos.y,
                            galley: t.galley.clone(),
                        })
                    }
                    _ => None,
                })
                .collect()
        }

        fn find(&self, words: &str) -> Words {
            let mut all = self.words();
            let at = all.iter().position(|w| w.text == words);
            let at = at.unwrap_or_else(|| panic!("{words:?} drawn: {:?}", all.iter().map(|w| &w.text).collect::<Vec<_>>()));
            all.remove(at)
        }

        /// The rects filled in `color`.
        fn fills(&self, color: Color32) -> Vec<Rect> {
            self.rects(|r| r.fill == color)
        }

        /// The rects edged in `color`.
        fn edges(&self, color: Color32) -> Vec<Rect> {
            self.rects(|r| r.stroke.width > 0.0 && r.stroke.color == color)
        }

        fn rects(&self, of: impl Fn(&egui::epaint::RectShape) -> bool) -> Vec<Rect> {
            self.full
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Rect(r) if of(r) => Some(r.rect),
                    _ => None,
                })
                .collect()
        }

        /// How far down the window the face drew, its part's ground aside.
        fn foot(&self, pal: &Pal) -> f32 {
            let drawn = self.full.shapes.iter().map(|clipped| &clipped.shape).filter(|shape| !matches!(shape, Shape::Rect(r) if r.fill == pal.ground));
            drawn.map(|shape| shape.visual_bounding_rect().max.y).fold(0.0, f32::max)
        }

        fn hand(&self) -> bool {
            self.full.platform_output.cursor_icon == CursorIcon::PointingHand
        }
    }

    /// The face in the queue's panel over a window of cells, as the chrome's
    /// pass runs a part of it: live on all of the panel's cells, and lit,
    /// unless a test says otherwise.
    struct Rig {
        ctx: egui::Context,
        screen: Rect,
        /// The queue's cells, the frame's part they are, and the panel in it.
        part: Rect,
        panel: Rect,
        offers: EmptyQueue,
        live: Vec<Rect>,
        lit: bool,
        /// egui runs the next pass twice.
        again: bool,
    }

    impl Rig {
        /// A window of `w` by `h` cells, 8 by 16 points each, key hints on or
        /// off: the panel in its 31 columns short of the last, from 8 points
        /// under row 3's top to the bar.
        fn new(w: u16, h: u16, hints: bool, offers: EmptyQueue) -> Rig {
            let ctx = egui::Context::default();
            fonts_for_titles(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(f32::from(w) * 8.0, f32::from(h) * 16.0));
            let cells = Cells { points: screen, grid: CellRect::new(0, 0, w, h), ppp: 1.0 };
            let bar_top = bar::top(cells.grid, hints);
            let corner = |x: u16, y: u16| cells.rect(CellRect { x, y, width: 1, height: 1 }).min;
            let panel = Rect::from_min_max(corner(w - 32, 3) + vec2(0.0, 8.0), corner(w - 1, bar_top));
            let part = cells.rect(CellRect { x: w - 34, y: 1, width: 34, height: bar_top - 1 });
            Rig { ctx, screen, part, panel, offers, live: vec![part], lit: true, again: false }
        }

        fn pass(&mut self, events: Vec<Event>) -> Shot {
            self.pass_at(1.0, events)
        }

        fn pass_at(&mut self, ppp: f32, events: Vec<Event>) -> Shot {
            let mut input = RawInput { screen_rect: Some(self.screen), events, ..Default::default() };
            input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            let pal = Pal::now();
            let again = std::mem::take(&mut self.again);
            let (mut presses, mut last, mut runs) = (Vec::new(), None, 0);
            let mut full = self.ctx.run_ui(input, |ui| {
                studio::style_once(ui.ctx(), &pal);
                studio::dwell(ui.ctx());
                let builder = egui::UiBuilder::new().id_salt("a-part").max_rect(self.part).layout(egui::Layout::top_down(egui::Align::Min));
                let mut child = ui.new_child(builder);
                child.set_clip_rect(self.part.intersect(ui.clip_rect()));
                let _ = studio::begin(&child);
                let gate = Gate::of(&child, &self.live, self.lit);
                let shown = show(&child, self.panel, self.offers, &gate, &pal);
                presses.extend(shown.press.clone());
                let line = Rangef::new(-LINE / 2.0, LINE / 2.0);
                last = Some((shown, studio::caps_mid(&child, line, &body(13.0)) + studio::centred_baseline(&child, 13.0)));
                runs += 1;
                if again && runs == 1 {
                    ui.ctx().request_discard("a second run");
                }
            });
            // No GPU here to take the font atlas: let go of it on purpose.
            full.textures_delta.clear();
            let (shown, label) = last.expect("a run");
            Shot { shown, presses, runs, full, label }
        }

        /// Two passes with nothing new, the second's.
        fn settle(&mut self) -> Shot {
            self.settle_at(1.0)
        }

        /// [`Rig::settle`] at `ppp` pixels a point.
        fn settle_at(&mut self, ppp: f32) -> Shot {
            let _ = self.pass_at(ppp, Vec::new());
            self.pass_at(ppp, Vec::new())
        }

        /// The pointer brought to `at`, and the pass after.
        fn rest(&mut self, at: Pos2) -> Shot {
            let _ = self.pass(vec![moved(at)]);
            self.pass(Vec::new())
        }

        /// The pointer brought to `at` and a press there, then its release:
        /// the presses the press's pass took.
        fn press(&mut self, at: Pos2) -> Vec<(Pos2, Act)> {
            let _ = self.rest(at);
            let shot = self.pass(vec![button(at, true)]);
            let _ = self.pass(vec![button(at, false)]);
            shot.presses
        }

        fn measure(&self, mut of: impl FnMut(&Ui) -> f32) -> f32 {
            let mut w = 0.0;
            let input = RawInput { screen_rect: Some(self.screen), ..Default::default() };
            let mut full = self.ctx.run_ui(input, |ui| w = of(ui));
            full.textures_delta.clear();
            w
        }
    }

    /// With the DJ off the panel says it is empty and no more, whatever the
    /// server has to offer: an opener would have no DJ to open. Armed, it is
    /// the board's fifth crop: the hint from 24 points down in lines 16
    /// apart, three at most; 8 under it the amber button, 8 under that the
    /// other, each the panel wide and 34 tall; and, with songs played last in
    /// hand, 8 under that their chip, handed back for their list. Each wears
    /// its piece's look, and is a spot with its act.
    #[test]
    fn empty_the_queue_says_so_and_armed_offers_its_openers() {
        let _en = in_locale("en");
        let pal = Pal::now();
        let (label, hint) = ("(nothing queued yet)", "Auto DJ is on and needs an opening song.");
        for recent in [false, true] {
            let mut rig = Rig::new(100, 30, false, EmptyQueue { armed: false, recent, open: false });
            let shot = rig.settle();
            assert_eq!(shot.words().iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), [label], "the DJ off");
            let none = shot.shown.spots.is_empty() && shot.shown.chip.is_none() && shot.fills(pal.accent).is_empty();
            assert!(none, "the DJ off, recent {recent}: {:?}", shot.shown.spots);

            rig.offers = EmptyQueue { armed: true, recent, open: false };
            let shot = rig.settle();
            let (left, top) = (rig.panel.min.x, rig.panel.min.y);
            assert_eq!((left, top, rig.panel.width()), (544.0, 56.0, 248.0), "the board's panel");
            let drawn = shot.find(label);
            assert_eq!((drawn.ink, drawn.font.clone(), drawn.rect.min.x), (pal.dim, body(13.0), left));
            let baseline = top + 8.0 + shot.label;
            assert!((drawn.baseline - baseline).abs() <= 0.5, "the label's capitals on its line's middle: {} for {baseline}", drawn.baseline);
            let drawn = shot.find(hint);
            assert_eq!((drawn.ink, drawn.font.clone()), (pal.dim, body(13.0)));
            assert_eq!(drawn.rect.min, pos2(left, top + 24.0), "the hint");
            assert!(!drawn.galley.elided, "whole");
            let lines = drawn.lines();
            assert!((1..=3).contains(&lines.len()), "{lines:?}");
            for (k, line) in lines.iter().enumerate() {
                let from = top + 24.0 + 16.0 * k as f32;
                assert_eq!((line.min, line.max), (from, from + 16.0), "line {k} of the hint");
            }

            let from = top + 24.0 + 16.0 * lines.len() as f32 + 8.0;
            if lines.len() == 2 {
                assert_eq!(from, 120.0, "as the board stands them under two lines");
            }
            let boxed = |k: usize, w: f32, h: f32| Rect::from_min_size(pos2(left, from + 42.0 * k as f32), vec2(w, h));
            let (random, choose) = (boxed(0, 248.0, 34.0), boxed(1, 248.0, 34.0));
            assert_eq!(shot.fills(pal.accent), [random], "the amber button");
            assert_eq!(shot.edges(pal.edge_strong), [choose], "the other");
            for (words, rect, ink) in [("PICK A RANDOM SONG", random, pal.on_accent), ("CHOOSE A SONG", choose, pal.dim)] {
                let drawn = shot.find(words);
                assert_eq!((drawn.ink, drawn.font.clone()), (ink, strong(11.5)), "{words}");
                assert!((drawn.rect.center().x - rect.center().x).abs() <= 1.0 && rect.contains(drawn.rect.center()), "{words} in its middle");
            }
            let mut spots = vec![(random, Act::DjSurprise), (choose, Act::DjPick)];
            if recent {
                let drawn = shot.find("Recently played");
                assert_eq!((drawn.ink, drawn.font.clone()), (pal.soft, body(13.0)));
                let chip = boxed(2, 40.0 + drawn.rect.width(), 28.0);
                let was = shot.shown.chip.expect("handed back");
                assert!((was.min - chip.min).length() < 0.01 && (was.max - chip.max).length() < 0.1, "the chip {was:?} for {chip:?}");
                assert_eq!((shot.fills(pal.panel), shot.edges(pal.edge)), (vec![was], vec![was]), "its look");
                spots.push((was, Act::DjRecentOpen));
            } else {
                assert!(shot.shown.chip.is_none() && shot.fills(pal.panel).is_empty(), "no songs, no chip");
            }
            assert_eq!(shot.shown.spots, spots);
            assert_eq!(shot.words().len(), 2 + spots.len(), "and no other words");
        }
    }

    /// A press anywhere on an opener reports the act the cells register on
    /// its words for the same Gui. It counts once, though egui runs the pass
    /// again, and a tap is one. None counts on the label, on the hint or in
    /// the air between, nor where the cells laid something over an opener.
    #[test]
    fn a_press_on_each_opener_is_its_cells_act_and_on_the_words_none() {
        let _en = in_locale("en");
        let mut gui = armed_gui();
        let rows = draw_cells(&mut gui);
        assert_eq!(dj::empty_queue(&gui), OFFERS);
        let mut rig = Rig::new(100, 30, false, dj::empty_queue(&gui));
        let spots = rig.settle().shown.spots;
        assert_eq!(spots.len(), 3);
        for (needle, (rect, act)) in ["Pick a random song", "Choose a song", "Recently played"].into_iter().zip(&spots) {
            assert_eq!(cells_act(&gui, &rows, needle).as_ref(), Some(act), "{needle} in cells");
            for at in [rect.center(), rect.min + vec2(0.5, 0.5), rect.max - vec2(0.5, 0.5)] {
                assert_eq!(rig.press(at), [(at, act.clone())], "{needle} at {at:?}");
            }
        }
        let (random, choose, chip) = (spots[0].0, spots[1].0, spots[2].0);
        let between = |a: Rect, b: Rect| pos2(a.center().x, (a.max.y + b.min.y) / 2.0);
        for off in [
            pos2(560.0, 64.0),
            pos2(560.0, 88.0),
            between(random, choose),
            between(choose, chip),
            pos2(chip.max.x + 2.0, chip.center().y),
            pos2(random.min.x - 2.0, random.center().y),
        ] {
            assert!(rig.press(off).is_empty(), "nothing at {off:?}");
        }
        let at = choose.center();
        let _ = rig.rest(at);
        rig.again = true;
        let shot = rig.pass(vec![button(at, true)]);
        assert_eq!((shot.runs, shot.presses), (2, vec![(at, Act::DjPick)]), "once, though egui ran the pass again");
        assert!(rig.pass(vec![button(at, false)]).presses.is_empty(), "nothing on the release");
        assert_eq!(rig.pass(vec![button(at, true), button(at, false)]).presses, [(at, Act::DjPick)], "a tap");

        // A layer of the cells' from the middle of the second button down.
        rig.live = vec![rig.part.with_max_y(choose.center().y)];
        let _ = rig.settle();
        let (over, under) = (choose.center() - vec2(0.0, 5.0), choose.center() + vec2(0.0, 5.0));
        assert_eq!(rig.press(over), [(over, Act::DjPick)], "the live part of it");
        assert!(rig.press(under).is_empty() && rig.press(chip.center()).is_empty(), "nothing under the layer");
    }

    /// While its list hangs the chip is lit: its words in the accent's
    /// semibold, in the box it had, under the pointer too and with no hand.
    /// It takes no press and is no spot. In cells the words are no control
    /// then either, and a press there is the list's catcher's, which closes
    /// the list; a chip that took it would open the list again. Its box is
    /// handed back all the same, for the list to hang by, and the other
    /// openers are as they were.
    #[test]
    fn the_chip_is_lit_and_takes_no_press_while_its_list_hangs() {
        let _en = in_locale("en");
        let pal = Pal::now();
        let mut gui = armed_gui();
        let mut rig = Rig::new(100, 30, false, dj::empty_queue(&gui));
        let shut = rig.settle();
        let chip = shut.shown.chip.expect("drawn");

        gui.act(Act::DjRecentOpen);
        let rows = draw_cells(&mut gui);
        assert_eq!(cells_act(&gui, &rows, "Recently played"), Some(Act::DjRecentClose), "the cells' catcher over it");
        rig.offers = dj::empty_queue(&gui);
        assert_eq!(rig.offers, OPEN);
        let shot = rig.settle();
        assert_eq!(shot.shown.chip, Some(chip), "in the box it had");
        let words = shot.find("Recently played");
        assert_eq!((words.ink, words.font.clone()), (pal.accent, strong(13.0)), "lit");
        assert_eq!(shot.shown.spots, shut.shown.spots[..2], "no spot");
        let over = rig.rest(chip.center());
        assert!(!over.hand() && over.full.shapes == shot.full.shapes, "the pointer changes nothing of it");
        assert!(rig.press(chip.center()).is_empty(), "no press of its own");
        for (rect, act) in &shut.shown.spots[..2] {
            assert_eq!(rig.press(rect.center()), [(rect.center(), act.clone())]);
        }
    }

    /// The pointer lights the one opener it is on, with the hand, in its
    /// piece's look: the amber button brighter, the other raised with its
    /// words in the text colour, and the chip likewise. Nothing lights
    /// between them or on the words over them, while the frame is not lit (a
    /// modal, a popup), or on a cell the registry keeps from the frame.
    #[test]
    fn the_pointer_lights_the_opener_it_is_on_with_the_hand() {
        let _en = in_locale("en");
        let pal = Pal::now();
        let mut rig = Rig::new(100, 30, false, OFFERS);
        let rest = rig.rest(pos2(100.0, 200.0));
        assert!(!rest.hand());
        let [random, choose, chip] = [0, 1, 2].map(|k| rest.shown.spots[k].0);

        let shot = rig.rest(random.center());
        assert!(shot.hand() && shot.fills(pal.accent_hot) == [random] && shot.fills(pal.accent).is_empty(), "the amber button");
        assert_eq!(shot.find("CHOOSE A SONG").ink, pal.dim, "the other at rest");
        for (rect, words, lead) in [(choose, "CHOOSE A SONG", "PICK A RANDOM SONG"), (chip, "Recently played", "CHOOSE A SONG")] {
            let shot = rig.rest(rect.center());
            assert!(shot.hand(), "{words}: the hand");
            assert_eq!((shot.fills(pal.raised), shot.find(words).ink), (vec![rect], pal.text), "{words}");
            assert_eq!(shot.find(lead).ink, rest.find(lead).ink, "{lead} at rest");
            assert_eq!(shot.fills(pal.accent), [random], "{words}: the amber button at rest");
        }

        let dark = |rig: &mut Rig, at: Pos2, what: &str| {
            let shot = rig.rest(at);
            assert!(!shot.hand() && shot.full.shapes == rest.full.shapes, "{what}: nothing lights at {at:?}");
        };
        for at in [pos2(560.0, 64.0), pos2(560.0, 88.0), pos2(random.center().x, random.max.y + 4.0), pos2(chip.max.x + 2.0, chip.center().y)] {
            dark(&mut rig, at, "off them");
        }
        rig.lit = false;
        for at in [random.center(), choose.center(), chip.center()] {
            dark(&mut rig, at, "not lit");
        }
        rig.lit = true;
        rig.live = vec![rig.part.with_max_y(choose.center().y)];
        for at in [choose.center() + vec2(0.0, 5.0), chip.center()] {
            dark(&mut rig, at, "under a layer of the cells'");
        }
    }

    /// At the floor with key hints on, where the bar stands highest (its top
    /// at 288), all of it ends by 248 at every scale: under the hint's own
    /// lines, and in a panel so narrow that the hint needs more than its three
    /// and is cut there with an ellipsis, each line 16 points, as the buttons'
    /// words are cut in their boxes. A hint of as many lines as its words
    /// want, or of taller ones, would push the last opener down to the bar.
    #[test]
    fn the_openers_end_above_the_bar_at_the_floor_under_a_hint_of_any_length() {
        let _en = in_locale("en");
        let pal = Pal::now();
        for (offers, ppp) in [(OFFERS, 1.0), (OPEN, 1.0), (OFFERS, 1.25), (OFFERS, 1.5), (OPEN, 1.75), (OPEN, 2.0)] {
            let mut rig = Rig::new(100, 24, true, offers);
            assert_eq!((rig.panel.min.y, rig.panel.max.y), (56.0, 288.0), "from the first item to the bar");
            let shot = rig.settle_at(ppp);
            assert!(shot.foot(&pal) <= 248.01, "at {ppp}: down to {}", shot.foot(&pal));

            // Forty letters in a column of ten.
            rig.panel.max.x = rig.panel.min.x + 60.0;
            let shot = rig.settle_at(ppp);
            let hint = shot.find("Auto DJ is on and needs an opening song.");
            assert!(hint.galley.elided && hint.drawn().ends_with('…'), "at {ppp}: cut with an ellipsis: {:?}", hint.drawn());
            let (lines, chip) = (hint.lines(), shot.shown.chip.expect("drawn"));
            assert!(lines.len() == 3 && (lines[2].max - 128.0).abs() < 0.01, "at {ppp}: three lines of 16 points: {lines:?}");
            assert!((chip.max.y - 248.0).abs() < 0.01 && shot.foot(&pal) <= 248.01, "at {ppp}: the chip {chip:?}, all of it down to {}", shot.foot(&pal));
            for (words, (button, _)) in ["PICK A RANDOM SONG", "CHOOSE A SONG"].into_iter().zip(&shot.shown.spots) {
                let drawn = shot.find(words);
                assert!(drawn.galley.elided && drawn.drawn().ends_with('…'), "at {ppp}: {words} cut with an ellipsis: {:?}", drawn.drawn());
                let inside = drawn.rect.min.x >= button.min.x - 1.0 && drawn.rect.max.x <= button.max.x + 1.0;
                assert!(inside, "at {ppp}: {words} inside its box: {:?} in {button:?}", drawn.rect);
            }
        }
    }

    /// In every language the label, the hint's lines and the openers' words
    /// stand whole inside their boxes, or are cut there with an ellipsis
    /// where the face in use is too wide for them (Portuguese's and French's
    /// random song in the faces of Linux and the Mac: R5). The chip's words
    /// are whole at rest, and all of it ends above the bar at the floor.
    #[test]
    fn every_language_stands_the_openers_whole_or_cut_inside_their_boxes() {
        let Some(locale) = in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
        let pal = Pal::now();
        let (label, hint) = (t!("gui.queue.empty").to_string(), t!("gui.queue.empty_dj_hint").to_string());
        let (random, choose, recent) = (t!("gui.queue.empty_dj_random"), t!("gui.queue.empty_dj_choose"), t!("gui.dj.first_recent"));
        for offers in [OFFERS, OPEN] {
            let mut rig = Rig::new(100, 24, true, offers);
            let shot = rig.settle();
            let panel = rig.panel;
            // `words` drawn inside `room` from side to side, whole where they
            // are no wider, else cut with an ellipsis (egui lets words half a
            // point wider than their room stand whole).
            let inside = |words: &str, whole: f32, room: Rect| {
                let drawn = shot.find(words);
                let what = format!("{locale}: {words:?}, {whole} wide in {room:?}: {:?}", drawn.rect);
                let cut = drawn.galley.elided;
                assert!(if whole <= room.width() { !cut } else { cut || whole <= room.width() + 1.0 }, "{what}, cut {cut}");
                let letters = drawn.drawn();
                assert!(if cut { letters.ends_with('…') && letters.chars().count() > 2 } else { letters == words }, "{what}: {letters:?}");
                assert!(drawn.rect.min.x >= room.min.x - 1.0 && drawn.rect.max.x <= room.max.x + 1.0, "{what}: inside");
                drawn
            };
            inside(&label, rig.measure(|ui| studio::width_of(ui, &label, body(13.0))), panel);
            let drawn = shot.find(&hint);
            assert!((1..=3).contains(&drawn.lines().len()), "{locale}: the hint's lines: {:?}", drawn.lines());
            assert!(!drawn.galley.elided || drawn.drawn().ends_with('…'), "{locale}: whole, or cut with an ellipsis: {:?}", drawn.drawn());
            assert!(drawn.galley.rows.iter().all(|row| row.row.size.x <= panel.width() + 1.0), "{locale}: each inside the panel");

            let boxes = [shot.shown.spots[0].0, shot.shown.spots[1].0];
            for (words, rect) in [&random, &choose].into_iter().zip(boxes) {
                assert_eq!((rect.min.x, rect.max.x), (panel.min.x, panel.max.x), "{locale}: the panel wide");
                let whole = rig.measure(|ui| studio::form_button_width(ui, words)) - 36.0;
                let drawn = inside(&words.to_uppercase(), whole, rect);
                assert!(rect.contains(drawn.rect.center()), "{locale}: {words} on its button");
            }
            let chip = shot.shown.chip.expect("drawn");
            assert!(panel.contains_rect(chip), "{locale}: the chip {chip:?} in the panel");
            let words = chip.with_min_x(chip.min.x + 30.0).with_max_x(chip.max.x - if offers.open { 2.0 } else { 10.0 });
            let font = if offers.open { strong(13.0) } else { body(13.0) };
            let drawn = inside(&recent, rig.measure(|ui| studio::width_of(ui, &recent, font.clone())), words);
            assert!(offers.open || !drawn.galley.elided, "{locale}: the chip's words whole at rest");
            assert!(shot.foot(&pal) <= 248.0, "{locale}: down to {}", shot.foot(&pal));
        }
    }

    /// Nothing panics in a panel squeezed to nothing, or at any scale, the
    /// list up or not, with a press where the panel starts.
    #[test]
    fn nothing_panics_squeezed_or_scaled() {
        let _en = in_locale("en");
        for offers in [OFFERS, OPEN, EmptyQueue::default()] {
            for (width, height, ppp) in [(248.0, 232.0, 1.25), (248.0, 232.0, 2.0), (30.0, 20.0, 1.0), (1.0, 1.0, 1.5), (0.0, 0.0, 1.0)] {
                let mut rig = Rig::new(100, 24, true, offers);
                rig.panel.max = rig.panel.min + vec2(width, height);
                for events in [Vec::new(), vec![moved(rig.panel.min)], vec![button(rig.panel.min, true)], vec![button(rig.panel.min, false)]] {
                    let _ = rig.pass_at(ppp, events);
                }
            }
        }
    }
}
