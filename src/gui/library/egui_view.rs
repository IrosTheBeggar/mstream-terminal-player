//! The list rooms drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Artists,
//! Genres, Recent, Rated, Last played and Most played on the session's own
//! server, each at its list, and a genre's songs. An artist's wall and an
//! album's page inside these rooms, and every one of them on a peer's
//! session, stay the cells'.
//!
//! What every browse room draws alike is in a module of their own
//! (src/gui/browse/egui_view.rs): the room's geometry, the pen, the count.
//! What is here is the list rooms' own, line one.
//!
//! Line one is the room's name, the mood Filters' opener where the room
//! offers them, and the count (the Lists and Artists boards); inside a
//! genre it is the way back to the genres and the genre's name, as the
//! Artists board's wall head stands (D-S4-6). What lights under the pointer
//! is measured in the semibold it lights in, so nothing moves then.

use egui::{Align2, Id, Ui, pos2};
use rust_i18n::t;

use crate::gui::Act;
use crate::gui::browse::egui_view::{BACK, BACK_GAP, BrowseCx, BrowseShown, FIGURES, IN, Pen, WORDS, geom};
use crate::gui::moods::MoodAct;
use crate::gui::window::studio::{self, Icon, body, mono, strong};

/// The opener after the room's name (the cells' 2 cells;
/// Lists.dc.html:177).
const OPENER_GAP: f32 = 16.0;
/// The small pointer between the way back and the genre: its box, the room
/// before it and the room after it (Artists.dc.html:190-197).
const STEP_W: f32 = 7.0;
const STEP_BEFORE: f32 = 8.0;
const STEP_AFTER: f32 = 6.0;
/// The room a genre's name keeps before the count, as Files' crumb does.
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
    /// How many lines the room keeps for its strips, standing or not: what
    /// its slot laid it out by.
    pub lines: usize,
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
    /// The room's list: its name, and the mood Filters' opener after it
    /// where the room offers them (`moods::offered_here`).
    Root { opener: bool },
    /// Inside this genre: the way back to the genres, and its name.
    Genre(&'a str),
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one.
pub(crate) fn show(ui: &Ui, view: &ListsView, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, view.lines), out: BrowseShown::default() };
    match &view.head {
        Some(head) => self::head(&mut pen, &view.name, head),
        None => pen.alone(&view.name),
    }
    pen.out
}

/// Line one at the room's list: its name in the semibold at the room's left,
/// the opener after it, and the count at the right, which no opener ever
/// meets (clause 31). Inside a genre: the way back, the small pointer and
/// the genre's name, both in the text colour, the name in the semibold and
/// cut 16 points before the count, or 8 in from the room's right while
/// there is none.
fn head(pen: &mut Pen, name: &str, head: &Head) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let count = head.count.as_deref().map(|count| studio::figured(count, &[], body(WORDS), mono(FIGURES), pal.dim));
    let end = at.right - IN;
    let line = pen.one();
    match head.way {
        Way::Root { opener } => {
            studio::text(ui, pos2(at.left, line), name, strong(WORDS), pal.text, end - at.left, Align2::LEFT_CENTER);
            if opener {
                self::opener(pen, at.left + studio::width_of(ui, name, strong(WORDS)) + OPENER_GAP);
            }
        }
        Way::Genre(genre) => {
            let step = way_back(pen) + STEP_BEFORE;
            let middle = studio::led_mid(ui, line, &body(WORDS), true);
            studio::small_pointer(ui, pos2(step + STEP_W / 2.0, middle), pal.text);
            let from = step + STEP_W + STEP_AFTER;
            let end = count.as_deref().map_or(end, |runs| end - studio::runs_width(ui, runs) - COUNT_ROOM);
            // At the whole points under its room, where egui cuts.
            let room = (end - from).floor();
            studio::text(ui, pos2(from, line), &studio::one_line(genre), strong(WORDS), pal.text, room, Align2::LEFT_CENTER);
        }
    }
    if let Some(runs) = count {
        pen.count(&runs);
    }
}

/// The mood Filters' opener from `x` on line one: its word dim, in the text
/// colour and the semibold under the pointer, with the hand and no fill. A
/// press opens the Filters, the keyboard's hand stowed. No tooltip: the word
/// says it (clause 31).
fn opener(pen: &mut Pen, x: f32) {
    let word = t!("gui.moods.mood");
    let rect = egui::Rect::from_x_y_ranges(x..=x + studio::width_of(pen.ui, &word, strong(WORDS)), pen.at.line_one);
    let response = pen.control(rect, Id::new("library-lists-mood"), Act::Mood(MoodAct::Open { key: false }));
    lit_word(pen, &word, rect, pen.cx.gate.hot(response.as_ref()));
}

/// The way back to the genres at the room's left, one button: the kit's
/// chevron in back's slot and the word after it, both dim, and in the text
/// colour, the word in the semibold, under the pointer. A press goes back,
/// as `h` does. No tooltip: the word says it. Its right edge, which lighting
/// it does not move.
fn way_back(pen: &mut Pen) -> f32 {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let word = t!("gui.nav.genres");
    let from = at.left + BACK + BACK_GAP;
    let rect = egui::Rect::from_x_y_ranges(at.left..=from + studio::width_of(ui, &word, strong(WORDS)), at.line_one);
    let response = pen.control(rect, Id::new("library-lists-back"), Act::LibBack);
    let hot = pen.cx.gate.hot(response.as_ref());
    studio::icon_look(ui, rect.with_max_x(at.left + BACK), Icon::Back, pal.dim, hot, pal);
    lit_word(pen, &word, rect.with_min_x(from), hot);
    rect.max.x
}

/// `word` from the left of `rect`, its box on line one, as wide as it stands
/// in the semibold: dim, and in the text colour and the semibold while
/// `hot`.
fn lit_word(pen: &Pen, word: &str, rect: egui::Rect, hot: bool) {
    let pal = pen.cx.pal;
    let (ink, font) = if hot { (pal.text, strong(WORDS)) } else { (pal.dim, body(WORDS)) };
    studio::text(pen.ui, pos2(rect.min.x, pen.one()), word, font, ink, rect.width() + 1.0, Align2::LEFT_CENTER);
}

#[cfg(test)]
mod tests;
