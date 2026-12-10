//! The empty queue's Recently played list drawn by egui in the GUI's own
//! window, on the chrome's layer (src/gui/chrome.rs): the kit's list that
//! hangs, from the chip the queue panel's face drew in the same pass
//! (Queue.dc.html:175-189; D-S3-27), on the queue's column to 8 points
//! short of the window's right; at the floor it rises over the openers, as
//! the cells' does, so five songs show (D19). It lays no scrim (Q-S3-3 b):
//! the window under it stands at rest, undimmed and dead, and a press
//! anywhere off it closes it.
//!
//! The Gui's state stays the model. Its slot in the cells' draw order
//! closes it where it no longer stands and marks where it would draw
//! (`dj::recent_slot`), registering nothing; its keys and the wheel stay
//! the GUI's, walking its cursor, which the list keeps in sight. A press is
//! taken on the press, only on the cells the layer holds of the pointer
//! (`Live.layer`). Without the panel the cells draw the list, as in a
//! terminal (`dj::draw_recent_list`).

use std::time::Duration;

use egui::{Align2, Id, Order, PointerButton, Pos2, Rect, Ui, pos2, vec2};

use super::RecentView;
use crate::api::types::Track;
use crate::gui::window::panel::{Cells, Part};
use crate::gui::window::studio::{self, Gate, Pal, body};
use crate::gui::{Act, middle};

/// The songs' words: the body at 13, as every list that hangs sets its
/// entries.
const WORDS: f32 = 13.0;
/// How far the list keeps from the window's right, and from the bar's top.
const RIGHT_KEEP: f32 = 8.0;
const BAR_KEEP: f32 = 4.0;
/// The songs the list shows at the least where it has them, rising over
/// the openers for them at the floor (D19).
const LEAST: usize = 5;

/// What the list's face is handed besides the view.
pub(crate) struct RecentCx<'a> {
    /// Where the grid's cells stand in points this pass.
    pub cells: Cells,
    /// Where the layer holds the pointer, in points (`Live.layer`): the grid
    /// less what the cells stacked over the list's slot.
    pub live: &'a [Rect],
    /// What is cut out of the list's paint, in points (`Holes.layer`).
    pub holes: &'a [Rect],
    /// The chip the queue panel's face drew this pass, which the list hangs
    /// from, and the bar's top, which it stands clear of.
    pub chip: Rect,
    pub bar_top: f32,
    pub pal: &'a Pal,
}

/// What a run of the face gave: its presses, as the sheet's
/// (`actions::egui_view::SheetShown`), its spots, its part of the paint,
/// and how soon the next pass is owed: at once where a song came up under
/// the pointer, which egui lights only from the pass after.
#[derive(Default)]
pub(crate) struct RecentShown {
    pub presses: Vec<(Pos2, Option<Act>)>,
    pub spots: Vec<(Rect, Act)>,
    pub part: Option<Part>,
    pub wake: Option<Duration>,
}

/// The empty queue's Recently played list, hung from its chip as this pass
/// drew it, in an area of its own over the whole window (§6.9). First its
/// catcher over the whole window, with the hand, which closes it on a press
/// anywhere off it, the chip among it; its frame, which takes a press and
/// does nothing. Then, through a clip of its part, the kit's hung ground
/// (the panel's fill, the accent's hairline, the lifted shadow) from the
/// chip's left to 8 short of the window's right, from the chip's foot, or
/// at the floor from as high as five songs need over the bar's top less 4;
/// as many songs as stand whole over that, from the one that keeps the
/// keyboard's cursor in sight ([`studio::hung_first`]), each a 28-point
/// entry ([`song`]) with the hand, the cursor's filled in the accent and the
/// pointer's raised. A press on a song picks it. While it holds fewer songs
/// than it has, the kit's thumb shows where they stand, and takes nothing:
/// the keys and the wheel walk the cursor.
pub(crate) fn show(ui: &mut Ui, view: &RecentView, cx: &RecentCx) -> RecentShown {
    let mut shown = RecentShown::default();
    let (screen, pal) = (cx.cells.points, cx.pal);
    let len = view.songs.len();
    let floor = cx.bar_top - BAR_KEEP;
    let tall = |n: usize| n as f32 * studio::HUNG_ROW_H + 2.0 * studio::HUNG_IN;
    let top = cx.chip.max.y.min(floor - tall(len.min(LEAST)));
    let n = len.min(studio::hung_fits(top, floor));
    let right = screen.max.x - RIGHT_KEEP;
    let frame = studio::hung_frame(pos2(cx.chip.min.x, top), (right - cx.chip.min.x).max(1.0), n);
    let id = Id::new("library-recent");
    let ctx = ui.ctx().clone();
    // The pass after the area's first, which only sized it, hovers nothing
    // of it yet: a song under a still pointer lights from the next.
    let unseen = studio::sized_unseen(ui, id);
    let area = egui::Area::new(id).order(Order::Foreground).fixed_pos(screen.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        let gate = Gate::of(ui, cx.live, true);
        let catcher = gate.sense(ui, screen, id.with("catcher"));
        let _ = gate.hot(catcher.as_ref());
        let mut taken: Vec<(Pos2, Act)> = gate.took(ui, catcher.as_ref()).map(|at| (at, Act::DjRecentClose)).into_iter().collect();
        shown.spots.push((screen, Act::DjRecentClose));
        if n > 0 {
            let _ = gate.sense(ui, frame, id.with("frame"));
            // What the list draws from here on stands inside its part.
            let part = studio::lifted_reach(frame).intersect(screen);
            ui.set_clip_rect(part);
            shown.part = Some(Part { rect: part, holes: cx.holes.to_vec() });
            shown.spots.push((frame, Act::Guard));
            studio::hung_ground(ui, frame, pal);
            let first = studio::hung_first(Some(view.cursor), n, len);
            let gutter = if n < len { studio::HUNG_GUTTER } else { 0.0 };
            let entry_w = (frame.width() - 2.0 * studio::HUNG_IN - gutter).max(1.0);
            for (k, index) in (first..first + n).enumerate() {
                let top = frame.min.y + studio::HUNG_IN + studio::HUNG_ROW_H * k as f32;
                let row = Rect::from_min_size(pos2(frame.min.x + studio::HUNG_IN, top), vec2(entry_w, studio::HUNG_ROW_H));
                // A song's id is its place and its index, so a press on a
                // place whose song changed since the pass the hand saw (the
                // wheel moved the list) takes nothing.
                let response = gate.sense(ui, row, id.with(("song", k, index)));
                let on = index == view.cursor;
                studio::hung_entry_look(ui, row, on, gate.hot(response.as_ref()), pal);
                song(ui, row, &view.songs[index], on, pal);
                let act = Act::DjRecentPick(index);
                if response.is_some() {
                    shown.spots.push((row, act.clone()));
                }
                taken.extend(gate.took(ui, response.as_ref()).map(|at| (at, act)));
            }
            if n < len {
                // In the middle of its gutter, as the kit hangs its thumb.
                let pane = frame.shrink(studio::HUNG_IN + (studio::HUNG_GUTTER - studio::THUMB_W) / 2.0);
                studio::list_thumb(ui, pane, n, len, first, pal);
            }
        }
        shown.presses = middle::egui_view::paired(ui, &gate, PointerButton::Primary, taken);
        if gate.fresh() || unseen {
            shown.wake = Some(Duration::ZERO);
        }
    });
    shown
}

/// A song's words in its entry `row`, as the cells name it: its title in
/// the text colour and " · artist" dim after it, from 10 in, cut with an
/// ellipsis 10 short of the entry's right; on the keyboard's cursor both in
/// the ink on the accent.
fn song(ui: &Ui, row: Rect, track: &Track, on: bool, pal: &Pal) {
    let (title, artist) = super::song_words(track);
    let (ink, dim) = if on { (pal.on_accent, pal.on_accent) } else { (pal.text, pal.dim) };
    let mut runs = vec![(studio::one_line(&title).into_owned(), body(WORDS), ink)];
    if let Some(artist) = artist {
        runs.push((format!(" \u{b7} {}", studio::one_line(&artist)), body(WORDS), dim));
    }
    let x = row.min.x + studio::HUNG_PAD;
    let mid = studio::caps_mid(ui, row.y_range(), &body(WORDS));
    studio::runs(ui, pos2(x, mid), &runs, (row.max.x - studio::HUNG_PAD - x).floor().max(1.0), Align2::LEFT_CENTER);
}
