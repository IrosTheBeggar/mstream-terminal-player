//! The Files room drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Files on the
//! session's own server. A peer's Files and every other room stay the
//! cells'.
//!
//! What every browse room draws alike is in a module of their own
//! (src/gui/browse/egui_view.rs): the room's geometry, line two, the rows on
//! view, and what a room says with none. What is here is Files' own, its
//! line one (Main's ROOM HEAD pattern, the RoomHead, Floor and Wide boards)
//! and what the room draws from.
//!
//! Line one is back, the crumb, Add from YouTube's door word and the count.
//! It gives way in points, in the cells' order: on the door's line the count
//! first, then the crumb from its left, then the word; on the plain line the
//! crumb alone. What lights under the pointer is measured in the semibold it
//! lights in, so nothing moves then.

use egui::{Align2, Color32, Id, Ui, pos2};
use rust_i18n::t;
use unicode_segmentation::UnicodeSegmentation;

use crate::gui::browse::egui_view::{BACK, BACK_GAP, Body, BrowseCx, BrowseShown, Controls, FIGURES, IN, Pen, WORDS, geom};
use crate::gui::window::studio::{self, Icon, Pal, body, mono, strong};
use crate::gui::ytdl_here::{SpotTone, SpotWords};
use crate::gui::{Act, ytdl_here};

/// The crumb's step: its box, and the room either side of it
/// (Main.dc.html:70-71).
const STEP_W: f32 = 7.0;
const STEP_GAP: f32 = 5.0;
/// The door's word after the crumb (the cells' 3 cells); the least room the
/// crumb is cut to while the word can still stand (their 12); the room the
/// word keeps before the count (Q-S2-7: the cells keep 2 cells, and Main's
/// count would go); and the room the plain line's crumb keeps before it
/// (their 2).
const SPOT_GAP: f32 = 24.0;
const CRUMB_FLOOR: f32 = 96.0;
const DOOR_ROOM: f32 = 8.0;
const COUNT_ROOM: f32 = 16.0;
/// `added`'s check before its word: the kit's 10-point box and the room
/// after it, a verb's mark's (D-S2-23).
const TICK: f32 = 10.0;
const TICK_GAP: f32 = 6.0;

/// What the room's face draws from: the model's own, none of it copied but
/// its words.
pub(crate) struct FilesView<'a> {
    /// Line one while a session is up; None, and it is "Files" alone, dim.
    pub head: Option<Head<'a>>,
    /// Line two, while a session is up.
    pub controls: Option<Controls<'a>>,
    /// What stands under them.
    pub body: Body<'a>,
}

/// Line one: back, the crumb, Add from YouTube's door and the count.
pub(crate) struct Head<'a> {
    /// Files has somewhere to go back to (`files::has_back`).
    pub back: bool,
    pub path: &'a str,
    /// `n items`, or `n of m` while a filter narrows them; none while a
    /// folder lists (`files::count`).
    pub count: Option<String>,
    /// The door's spot wherever its word stands, its act only where the door
    /// works (`ytdl_here::door_spot`).
    pub door: Option<ytdl_here::SpotWords>,
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one, line two
/// while a session is up, and under them the rows on view, or what the room
/// says with none: a folder listing, an empty one, or no session.
pub(crate) fn show(ui: &Ui, view: &FilesView, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
    match &view.head {
        Some(head) => self::head(&mut pen, head),
        None => alone(&pen),
    }
    if let Some(controls) = &view.controls {
        pen.controls(controls);
    }
    match &view.body {
        Body::Rows(rows) => pen.rows(rows, view.head.as_ref().map_or("", |head| head.path)),
        Body::Listing => pen.listing(),
        Body::Empty => pen.empty(),
        Body::Disconnected(state) => pen.disconnected(state),
    }
    pen.out
}

/// How line one stands, measured: the door's line, its word at `word` and
/// the crumb in `crumb` points, the count standing or gone; or the plain
/// line, its crumb in `crumb` points before the count, which stands.
enum One {
    Door { word: f32, crumb: f32, count: bool },
    Plain { crumb: f32 },
}

/// A piece of the crumb: words in their ink, or the step between "Files"
/// and the path.
enum Piece {
    Words(String, Color32),
    Step,
}

/// The crumb whole: "Files", the step and `path`, its leaf (after its last
/// '/') in the soft ink. At a library's top "Files" alone, soft too, for it
/// is the leaf there (D-S2-16).
fn crumb(path: &str, pal: &Pal) -> Vec<Piece> {
    let files = t!("gui.nav.files").to_string();
    if path.is_empty() {
        return vec![Piece::Words(files, pal.soft)];
    }
    let leaf = path.rfind('/').map_or(0, |at| at + 1);
    vec![
        Piece::Words(files, pal.dim),
        Piece::Step,
        Piece::Words(path[..leaf].to_string(), pal.dim),
        Piece::Words(path[leaf..].to_string(), pal.soft),
    ]
}

/// The crumb cut to `room` points from its left, in two steps (D-S2-17):
/// "Files ▸" goes whole, an ellipsis in its place, then as few of the
/// path's first graphemes as will do, never a part of one. A sliver of
/// "Files" would say nothing, and the step is no letter to cut. The soft
/// keeps to the leaf, or to all after the ellipsis once the cut reaches
/// into it.
fn cut_crumb(ui: &Ui, path: &str, room: f32, pal: &Pal) -> Vec<Piece> {
    let whole = crumb(path, pal);
    if path.is_empty() || width(ui, &whole) <= room {
        return whole;
    }
    let leaf = path.rfind('/').map_or(0, |at| at + 1);
    let from = |at: usize| {
        let soft = at.max(leaf);
        vec![Piece::Words(format!("\u{2026}{}", &path[at..soft]), pal.dim), Piece::Words(path[soft..].to_string(), pal.soft)]
    };
    // The narrower the tail the likelier it fits: the fewest graphemes off
    // the path's head, found by halves.
    let starts: Vec<usize> = path.grapheme_indices(true).map(|(at, _)| at).chain([path.len()]).collect();
    let (mut lo, mut hi) = (0, starts.len() - 1);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if width(ui, &from(starts[mid])) <= room {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    from(starts[lo])
}

/// How wide the crumb's `pieces` stand, each as it is drawn.
fn width(ui: &Ui, pieces: &[Piece]) -> f32 {
    let wide = |piece: &Piece| match piece {
        Piece::Words(words, _) => studio::width_of(ui, words, body(WORDS)),
        Piece::Step => STEP_GAP + STEP_W + STEP_GAP,
    };
    pieces.iter().map(wide).sum()
}

/// How wide the door's spot stands: `added`'s check, and its words in the
/// semibold they light in, so the pointer on it moves nothing on the line.
fn door_width(ui: &Ui, door: &SpotWords) -> f32 {
    let tick = if door.ticked { TICK + TICK_GAP } else { 0.0 };
    tick + studio::width_of(ui, &door.words, strong(WORDS))
}

/// Line one with no session: "Files" alone, dim, at the room's left.
fn alone(pen: &Pen) {
    let (at, pal) = (pen.at, pen.cx.pal);
    let room = at.right - IN - at.left;
    studio::text(pen.ui, pos2(at.left, pen.one()), &t!("gui.nav.files"), body(WORDS), pal.dim, room, Align2::LEFT_CENTER);
}

/// Line one: back where Files has somewhere to go, the crumb after it
/// (at the room's left without it), the door's word 24 after the crumb
/// where it stands, the count at the right. Short of room, measured in
/// points (D-S2-18): with the door the count goes first, then the crumb
/// is cut from its left, to 96 points at the least, then the door's line
/// gives way to the plain one; on the plain line the count stands and the
/// crumb is cut 16 before it. With no count, while a folder lists, the
/// line is laid out as though the count had already gone (Q-S2-4).
fn head(pen: &mut Pen, head: &Head) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    if head.back {
        back(pen);
    }
    let x0 = if head.back { at.left + BACK + BACK_GAP } else { at.left };
    let path = studio::one_line(head.path);
    let count = head.count.as_deref().map(|count| studio::figured(count, &[], body(WORDS), mono(FIGURES), pal.dim));
    let count_w = count.as_deref().map(|runs| studio::runs_width(ui, runs));
    let whole = width(ui, &crumb(&path, pal));
    match lay_one(pen, head.door.as_ref(), x0, whole, count_w) {
        One::Door { word, crumb, count: stands } => {
            draw_crumb(pen, &path, x0, crumb);
            if let Some(door) = &head.door {
                draw_door(pen, door, word);
            }
            if let Some(runs) = count.filter(|_| stands) {
                pen.count(&runs);
            }
        }
        One::Plain { crumb } => {
            draw_crumb(pen, &path, x0, crumb);
            if let Some(runs) = count {
                pen.count(&runs);
            }
        }
    }
}

/// How line one stands with a crumb `whole` points wide from `x0`, a
/// count `count` wide, and the door's spot where it is shown. The word's
/// room is the semibold's, so a hover never puts the count out.
fn lay_one(pen: &Pen, door: Option<&SpotWords>, x0: f32, whole: f32, count: Option<f32>) -> One {
    let right = pen.at.right - IN;
    let count_left = count.map(|w| right - w);
    if let Some(door) = door {
        let word_w = door_width(pen.ui, door);
        let after = x0 + whole + SPOT_GAP;
        if count_left.is_some_and(|left| after + word_w + DOOR_ROOM <= left) {
            return One::Door { word: after, crumb: whole, count: true };
        }
        // The count gone, or none to give: the word ends 8 in at the
        // latest, and the crumb gives way from its left. Where the word
        // keeps its place the crumb is whole, its room not worked back
        // out of it, a hair short.
        let word = after.min(right - word_w);
        if word >= after {
            return One::Door { word, crumb: whole, count: false };
        }
        let room = word - SPOT_GAP - x0;
        if room >= CRUMB_FLOOR.min(whole) {
            return One::Door { word, crumb: room, count: false };
        }
    }
    One::Plain { crumb: count_left.map_or(right, |left| left - COUNT_ROOM) - x0 }
}

/// Back, in its slot at the room's left: dim, in the text colour under
/// the pointer, never a fill. A press goes back, as `h` does.
fn back(pen: &mut Pen) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let slot = egui::Rect::from_x_y_ranges(at.left..=at.left + BACK, at.line_one);
    let response = pen.control(slot, Id::new("library-files-back"), Act::BarBack);
    let hot = pen.cx.gate.hot(response.as_ref());
    studio::icon_look(ui, slot, Icon::Back, pal.dim, hot, pal);
    if let Some(response) = response.filter(|_| hot) {
        pen.tip(&response, &t!("gui.bar.back_tip"));
    }
}

/// The crumb from `x`, cut to `room` points ([`cut_crumb`]), in the
/// body's 13 points: its words dim, its leaf soft, its step the kit's
/// small pointer with its middle on the capitals', as the board centres
/// it on the line. It takes no press.
fn draw_crumb(pen: &Pen, path: &str, x: f32, room: f32) {
    let (ui, pal) = (pen.ui, pen.cx.pal);
    let (mid, end) = (pen.one(), x + room);
    let mut x = x;
    for piece in cut_crumb(ui, path, room, pal) {
        match piece {
            // Measured to fit, it stands whole: only "Files" alone, at a
            // library's top in a room narrower than it, is cut here.
            Piece::Words(words, ink) if !words.is_empty() => {
                let room = (end - x).max(0.0) + 0.5;
                x = studio::text(ui, pos2(x, mid), &words, body(WORDS), ink, room, Align2::LEFT_CENTER).max.x;
            }
            Piece::Words(..) => {}
            Piece::Step => {
                let at = pos2(x + STEP_GAP + STEP_W / 2.0, studio::led_mid(ui, mid, &body(WORDS), true));
                studio::small_pointer(ui, at, pal.dim);
                x += STEP_GAP + STEP_W + STEP_GAP;
            }
        }
    }
}

/// The door's spot at `x` on line one, in its tone: Add from YouTube's
/// word, or the job it started there in a word, `added` led by the kit's
/// check. A spot that does something (the door's own word, `! failed`)
/// lights under the pointer in the text colour and the semibold, with the
/// hand, and a press does it. One that only says (`adding`, `added`),
/// and any spot under a modal, a popup or the quit's gate (Q-S2-6),
/// stands at rest, sensed by nothing. No tooltip: the word says it.
fn draw_door(pen: &mut Pen, door: &SpotWords, x: f32) {
    let (ui, pal) = (pen.ui, pen.cx.pal);
    let w = door_width(ui, door);
    let rect = egui::Rect::from_x_y_ranges(x..=x + w, pen.at.line_one);
    let response = door.act.clone().and_then(|act| pen.control(rect, Id::new("library-files-door"), act));
    let hot = pen.cx.gate.hot(response.as_ref());
    let tone = match door.tone {
        SpotTone::Accent => pal.accent,
        SpotTone::Ok => pal.ok,
        SpotTone::Gold => pal.gold,
    };
    let (ink, font) = if hot { (pal.text, strong(WORDS)) } else { (tone, body(WORDS)) };
    let mid = pen.one();
    let mut from = x;
    if door.ticked {
        studio::check(ui, pos2(from + TICK / 2.0, studio::led_mid(ui, mid, &body(WORDS), false)), ink);
        from += TICK + TICK_GAP;
    }
    studio::text(ui, pos2(from, mid), &door.words, font, ink, x + w - from + 1.0, Align2::LEFT_CENTER);
}

#[cfg(test)]
mod tests;
