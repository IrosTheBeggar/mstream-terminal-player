//! The list rooms drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Artists,
//! Genres, Recent, Rated, Last played and Most played on the session's own
//! server, each at its list, and a genre's songs. An artist's wall and an
//! album's page inside these rooms are the walls' faces' to draw
//! (src/gui/albums/egui_view.rs), and every one of them on a peer's session
//! stays the cells'.
//!
//! What every browse room draws alike is in a module of their own
//! (src/gui/browse/egui_view.rs): the room's geometry, the pen, the count,
//! the way back, the opener, line two, Genres' switch with it, the strips on
//! the lines the room keeps for them (`library::Strips`), the rows, and what
//! a room says with none. What is here is the list rooms' own: line one.
//!
//! Line one is the room's name, the mood Filters' opener where the room
//! offers them, or a peer's read-only in its place, and the count (the Lists
//! and Artists boards); inside a genre it is the way back to the genres and
//! the genre's name, as the Artists board's wall head stands (D-S4-6). What
//! lights under the pointer is measured in the semibold it lights in, so
//! nothing moves then.

use egui::{Align2, Id, Ui, pos2};
use rust_i18n::t;

use crate::gui::browse::egui_view::{
    Body, BrowseCx, BrowseShown, Controls, FIGURES, IN, Letters, Line, Pen, WORDS, WayBack, fit, geom, opener, step, strips, way_back,
};
use crate::gui::moods::StripPart;
use crate::gui::window::studio::{self, body, mono, strong};
use crate::gui::{Act, keep_doors};

/// What the egui ids of these rooms' controls are made from.
const ROOM: &str = "library-lists";
/// The opener after the room's name (the cells' 2 cells;
/// Lists.dc.html:177).
const OPENER_GAP: f32 = 16.0;
/// The room a genre's name keeps before the count, and a peer's list's name
/// with its read-only, as Files' crumb does.
const COUNT_ROOM: f32 = 16.0;

/// What the room's face draws from: the model's own, none of it copied but
/// its words.
pub(crate) struct ListsView<'a> {
    /// The room's name: what line one opens on at the room's list, and all
    /// it holds with no session.
    pub name: String,
    /// Line one while a session is up; None, and it is the room's name
    /// alone, dim.
    pub head: Option<Head<'a>>,
    /// Line two, while a session is up.
    pub controls: Option<Controls<'a>>,
    /// How many lines the room keeps for its strips, standing or not: what
    /// its slot laid it out by.
    pub lines: usize,
    /// The standing moods in their strip's words (`moods::strip_run`), while
    /// it stands.
    pub mood: Option<Vec<(String, StripPart)>>,
    /// The letters, while theirs stands.
    pub letters: Option<Letters>,
    /// What names the list on screen from pass to pass, its node's hash
    /// (`keep_doors::hash_node`): a press on a row goes by it.
    pub place: u64,
    /// What stands under them all.
    pub body: Body<'a>,
}

/// Line one: where the drill stands, and the count.
pub(crate) struct Head<'a> {
    pub way: Way<'a>,
    /// `n items`, or `n of m` while a filter narrows them; none while the
    /// list loads with nothing on screen (`library::count`).
    pub count: Option<String>,
}

/// Where the drill stands, which says how line one opens.
pub(crate) enum Way<'a> {
    /// The room's list: its name, and after it the mood Filters' opener where
    /// the room offers them (`moods::offered_here`), or a peer's
    /// " · read-only" (`tail`), whose rooms offer none.
    Root { opener: bool, tail: bool },
    /// Inside this genre: the way back to the genres, and its name.
    Genre(&'a str),
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one, and while
/// a session is up line two and the strips that stand, the moods' on the
/// first line kept for one and the letters' on the next. Under them all the
/// rows on view, or what the room says with none: a list on its way, an
/// empty one, or no session.
pub(crate) fn show(ui: &Ui, view: &ListsView, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, view.lines), out: BrowseShown::default() };
    match &view.head {
        Some(head) => self::head(&mut pen, &view.name, head),
        None => pen.alone(&view.name),
    }
    if let Some(controls) = &view.controls {
        pen.controls(controls);
    }
    // A press on a letter brings the first row of the one it lands on to the
    // top of the view.
    strips(&mut pen, ROOM, view.mood.as_deref(), view.letters.as_ref(), Act::LibJump);
    match &view.body {
        Body::Rows(rows) => pen.rows(rows, view.place),
        Body::Listing => pen.listing(),
        Body::Empty(words) => pen.empty(words),
        Body::Disconnected(state) => pen.disconnected(state),
    }
    pen.out
}

/// Line one at the room's list: its name in the semibold at the room's left,
/// the opener after it, and the count at the right, which no opener ever
/// meets (clause 31). On a peer " · read-only" is at the name's end, dim, as
/// at Files' crumb's, and short of room the line gives way as an album's does
/// ([`fit`]): the read-only, then the count, then the name is cut. Inside a
/// genre: the way back, the small pointer and the genre's name, both in the
/// text colour, the name in the semibold and cut 16 points before the count,
/// or 8 in from the room's right while there is none.
fn head(pen: &mut Pen, name: &str, head: &Head) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let mut count = head.count.as_deref().map(|count| studio::figured(count, &[], body(WORDS), mono(FIGURES), pal.dim));
    let end = at.right - IN;
    let line = pen.one();
    match head.way {
        Way::Root { opener, tail: false } => {
            studio::text(ui, pos2(at.left, line), name, strong(WORDS), pal.text, end - at.left, Align2::LEFT_CENTER);
            if opener {
                self::opener(pen, ROOM, at.left + studio::width_of(ui, name, strong(WORDS)) + OPENER_GAP);
            }
        }
        Way::Root { tail: true, .. } => {
            let tail = keep_doors::read_only_tail();
            let planned = Line {
                room: end - at.left,
                lead: (0.0, 0.0),
                name,
                credit: None,
                year: 0.0,
                count: count.as_deref().map_or(0.0, |runs| COUNT_ROOM + studio::runs_width(ui, runs)),
                tail: studio::width_of(ui, &tail, body(WORDS)),
                spot: 0.0,
            };
            let stands = fit(ui, &planned, false);
            let from = pos2(at.left, line);
            let after = studio::text(ui, from, &stands.title, strong(WORDS), pal.text, stands.room, Align2::LEFT_CENTER).max.x;
            if stands.tail {
                studio::text(ui, pos2(after, line), &tail, body(WORDS), pal.dim, planned.tail + 0.5, Align2::LEFT_CENTER);
            }
            count = count.filter(|_| stands.count);
        }
        Way::Genre(genre) => {
            let genres = t!("gui.nav.genres");
            let way = WayBack { on: at.line_one, id: Id::new(ROOM).with("back"), act: Act::LibBack, word: &genres, stepped: true };
            let back = way_back(pen, &way, false);
            let from = step(pen, way.on, back);
            let end = count.as_deref().map_or(end, |runs| end - studio::runs_width(ui, runs) - COUNT_ROOM);
            // At the whole points under its room, where egui cuts.
            let room = (end - from).floor();
            studio::text(ui, pos2(from, line), &studio::one_line(genre), strong(WORDS), pal.text, room, Align2::LEFT_CENTER);
        }
    }
    if let Some(runs) = count {
        pen.count(at.line_one, &runs);
    }
}

#[cfg(test)]
mod tests;
