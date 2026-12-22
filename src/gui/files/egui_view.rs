//! The Files room drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Files on the
//! session's own server and on a peer's.
//!
//! What every browse room draws alike is in a module of their own
//! (src/gui/browse/egui_view.rs): the room's geometry, line two, the rows on
//! view, and what a room says with none; and the page's spot, which an
//! album's page and a wall on a peer have too. What is here is Files' own,
//! its line one (Main's ROOM HEAD pattern, the RoomHead, Floor and Wide
//! boards) and what the room draws from.
//!
//! Line one is back, the crumb, the page's spot and the count: on your own
//! server the spot is Add from YouTube's door word; on a peer it is Keep a
//! copy's word, or how the folder's own copy stands, and the crumb ends in
//! " · read-only". It gives way in points, in the cells' order: on the
//! spot's line read-only first, then the count, then the crumb from its
//! left, then the spot; on the plain line read-only, then the crumb. What
//! lights under the pointer has the room of the wider of its two faces, the
//! one at rest and the semibold it lights in, so nothing moves then; and how
//! a copy stands has the word's room at the least, so nothing moves as it
//! starts and is kept.

use egui::{Align2, Color32, Id, Ui, pos2};
use rust_i18n::t;
use unicode_segmentation::UnicodeSegmentation;

use crate::gui::Act;
use crate::gui::browse::egui_view::{
    BACK, BACK_GAP, Body, BrowseCx, BrowseShown, Controls, FIGURES, HeadSpot, IN, Pen, SPOT_GAP, SPOT_ROOM, WORDS, draw_spot, geom,
};
use crate::gui::discover;
use crate::gui::window::studio::{self, Icon, Pal, body, mono};

/// Its page's name for Keep a copy's word ([`HeadSpot::keep`]).
pub(crate) const KEEP: &str = "library-files-keep";

/// The crumb's step: its box, and the room either side of it
/// (Main.dc.html:70-71).
const STEP_W: f32 = 7.0;
const STEP_GAP: f32 = 5.0;
/// The least room the crumb is cut to while the spot can still stand (the
/// cells' 12 cells), and the room the plain line's crumb keeps before the
/// count (their 2).
const CRUMB_FLOOR: f32 = 96.0;
const COUNT_ROOM: f32 = 16.0;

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

/// Line one: back, the crumb, the page's spot and the count.
pub(crate) struct Head<'a> {
    /// Files has somewhere to go back to (`files::has_back`).
    pub back: bool,
    pub path: &'a str,
    /// A peer's folder, which takes nothing: the crumb ends in
    /// " · read-only".
    pub tail: bool,
    /// `n items`, or `n of m` while a filter narrows them; none while a
    /// folder lists (`files::count`).
    pub count: Option<String>,
    /// Add from YouTube's door on your own server, Keep a copy's word or how
    /// the folder's copy stands on a peer.
    pub spot: Option<HeadSpot>,
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one, line two
/// while a session is up, and under them the rows on view, or what the room
/// says with none: a folder listing, an empty one, or no session.
pub(crate) fn show(ui: &Ui, view: &FilesView, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
    match &view.head {
        Some(head) => self::head(&mut pen, head),
        None => pen.alone(&t!("gui.nav.files")),
    }
    if let Some(controls) = &view.controls {
        pen.controls(controls);
    }
    match &view.body {
        Body::Rows(rows) => pen.rows(rows, view.head.as_ref().map_or("", |head| head.path)),
        Body::Listing => pen.listing(),
        Body::Empty(words) => pen.empty(words),
        Body::Disconnected(state) => pen.disconnected(state),
    }
    pen.out
}

/// How line one stands, measured: the spot's line, the spot at `spot` and
/// the crumb in `crumb` points, its read-only and the count standing or
/// gone; or the plain line, its crumb in `crumb` points before the count,
/// which stands.
enum One {
    Spot { spot: f32, crumb: f32, tail: bool, count: bool },
    Plain { crumb: f32, tail: bool },
}

/// A piece of the crumb: words in their ink, or the step between "Files"
/// and the path.
enum Piece {
    Words(String, Color32),
    Step,
}

/// The crumb whole: "Files", the step and `path`, its leaf (after its last
/// '/') in the soft ink. Where the libraries are listed, above them all,
/// "Files" alone, soft too, for it is the leaf there (D-S2-16).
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

/// Line one: back where Files has somewhere to go, the crumb after it
/// (at the room's left without it), a peer's " · read-only" right after
/// that, dim, the spot 24 after both where the page has one, the count at
/// the right. Short of room, measured in points (D-S2-18): with a spot
/// read-only goes first, then the count, then the crumb is cut from its
/// left, to 96 points at the least, then the spot's line gives way to the
/// plain one; on the plain line read-only goes, then the crumb is cut 16
/// before the count, which stands. With no count, while a folder lists,
/// read-only stands where it will with one of two figures: gone with the
/// count, or let in by its room, it would move the spot at every drill and
/// again as the listing lands. The rest of the line is laid out as though
/// the count had already gone (Q-S2-4), which moves nothing. A spot that is
/// not drawn keeps its room.
fn head(pen: &mut Pen, head: &Head) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    if head.back {
        back(pen);
    }
    let x0 = if head.back { at.left + BACK + BACK_GAP } else { at.left };
    let path = studio::one_line(head.path);
    let count = head.count.as_deref().map(|count| count_runs(count, pal));
    let count_w = count.as_deref().map(|runs| studio::runs_width(ui, runs));
    let tail = head.tail.then(crate::gui::keep_doors::read_only_tail);
    let tail_w = tail.as_deref().map(|tail| studio::width_of(ui, tail, body(WORDS)));
    let whole = width(ui, &crumb(&path, pal));
    let (spot, room, reads, counts) = match lay_one(pen, head.spot.as_ref(), x0, whole, tail_w, count_w) {
        One::Spot { spot, crumb, tail, count } => (Some(spot), crumb, tail, count),
        One::Plain { crumb, tail } => (None, crumb, tail, true),
    };
    let end = draw_crumb(pen, &path, x0, room);
    if let Some((tail, wide)) = tail.zip(tail_w).filter(|_| reads) {
        studio::text(ui, pos2(end, pen.one()), &tail, body(WORDS), pal.dim, wide + 0.5, Align2::LEFT_CENTER);
    }
    if let Some((x, spot)) = spot.zip(head.spot.as_ref()) {
        draw_spot(pen, spot, x);
    }
    if let Some(runs) = count.filter(|_| counts) {
        pen.count(at.line_one, &runs);
    }
}

/// How line one stands with a crumb `whole` points wide from `x0`, a
/// peer's read-only `tail` wide, a count `count` wide, and the page's spot,
/// drawn or not. The spot's room is the most its words take, so a hover
/// never puts the count out, and on a peer as much as the word takes, so
/// neither a copy that starts nor one that is kept moves the line
/// ([`HeadSpot::room`]).
fn lay_one(pen: &Pen, spot: Option<&HeadSpot>, x0: f32, whole: f32, tail: Option<f32>, count: Option<f32>) -> One {
    let right = pen.at.right - IN;
    let count_left = count.map(|w| right - w);
    // Where the count stands, or will: read-only gives way to either.
    let to_come = || right - studio::runs_width(pen.ui, &count_runs(&discover::plural("gui.files.items", 10), pen.cx.pal));
    let kept = tail.map(|tail| (tail, count_left.unwrap_or_else(to_come)));
    if let Some(spot) = spot {
        let spot_w = spot.room(pen.ui);
        if let Some((tail, left)) = kept
            && x0 + whole + tail + SPOT_GAP + spot_w + SPOT_ROOM <= left
        {
            return One::Spot { spot: x0 + whole + tail + SPOT_GAP, crumb: whole, tail: true, count: count.is_some() };
        }
        let after = x0 + whole + SPOT_GAP;
        if count_left.is_some_and(|left| after + spot_w + SPOT_ROOM <= left) {
            return One::Spot { spot: after, crumb: whole, tail: false, count: true };
        }
        // The count gone, or none to give: the spot ends 8 in at the
        // latest, and the crumb gives way from its left. Where the spot
        // keeps its place the crumb is whole, its room not worked back
        // out of it, a hair short.
        let at = after.min(right - spot_w);
        if at >= after {
            return One::Spot { spot: at, crumb: whole, tail: false, count: false };
        }
        let room = at - SPOT_GAP - x0;
        if room >= CRUMB_FLOOR.min(whole) {
            return One::Spot { spot: at, crumb: room, tail: false, count: false };
        }
    }
    let room = count_left.map_or(right, |left| left - COUNT_ROOM) - x0;
    One::Plain { crumb: room, tail: kept.is_some_and(|(tail, left)| x0 + whole + tail + COUNT_ROOM <= left) }
}

/// The count's words as line one draws them, its figures in the monospace.
fn count_runs(count: &str, pal: &Pal) -> Vec<studio::Run> {
    studio::figured(count, &[], body(WORDS), mono(FIGURES), pal.dim)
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
/// it on the line. It takes no press. Returns where it ends.
fn draw_crumb(pen: &Pen, path: &str, x: f32, room: f32) -> f32 {
    let (ui, pal) = (pen.ui, pen.cx.pal);
    let (mid, end) = (pen.one(), x + room);
    let mut x = x;
    for piece in cut_crumb(ui, path, room, pal) {
        match piece {
            // Measured to fit, it stands whole: only "Files" alone, above
            // the libraries in a room narrower than it, is cut here.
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
    x
}

#[cfg(test)]
mod tests;
