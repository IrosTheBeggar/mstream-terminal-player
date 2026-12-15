//! The walls of covers and the album's page drawn by egui in the GUI's own
//! window, parts of the Library's frame, which the chrome hosts
//! (src/gui/middle.rs): the Albums room's wall, an artist's wall inside a
//! list room, and an album's page opened from either, on the session's own
//! server. A peer's session keeps all three in cells.
//!
//! An album's page ([`show_album`]) is a browse room. What every one of them draws
//! alike is in a module of their own (src/gui/browse/egui_view.rs): the
//! room's geometry, the way back, the count, line two, the rows, and what a
//! room says with none. What is here is its line one: the way back to the
//! wall it was opened from, the album, its credit and its year, and the count
//! (the AlbumTracks board). It gives way in points in the order the cells'
//! does ([`fit`]).
//!
//! The walls' face is still to draw. What stands here of it is the grid,
//! which its keys, its presses and its room's slot go by as soon as the wall
//! is egui's (`albums::grid`).

use egui::{Align, Align2, Id, Ui, pos2};

use super::{AlbumHead, Grid};
use crate::gui::browse::egui_view::{
    BACK, BACK_GAP, Body, BrowseCx, BrowseShown, Controls, FIGURES, Geom, IN, Pen, WORDS, geom, way_back,
};
use crate::gui::keep_doors::{LADDER, Step};
use crate::gui::window::studio::{self, Run, body, mono, strong};

// ── The wall's grid ────────────────────────────────────────────────────────

/// A card: its cover's side, which is its width, and its height, the cover,
/// 4 points of air and two lines of 16 (Albums.dc.html, THE GRID).
const CARD_W: f32 = 96.0;
const CARD_H: f32 = 132.0;
/// The room between two cards, down the page, and the least of it across,
/// where the gutters share what the columns leave.
const CARD_GAP: f32 = 16.0;

/// How many cards a page of the wall holds in the room laid out by `at`, at
/// `ppp` pixels a point: as many whole columns and rows of cards as stand in
/// the band under line two and the lines kept for the strips, one of each at
/// the least, where a card may run on past the bar. A pixel short of a row
/// is a row: the band's edges round to whole pixels, and at 130 % the two
/// rows that exactly fit under both strips at 800×480 stand a part of a pixel
/// short, where the page would lose half its cards.
pub(crate) fn grid(at: &Geom, ppp: f32) -> Grid {
    let pixel = 1.0 / ppp.max(f32::MIN_POSITIVE);
    let fit = |room: f32, card: f32| (((room + CARD_GAP + pixel) / (card + CARD_GAP)).floor() as usize).max(1);
    Grid { cols: fit(at.rows.width(), CARD_W), rows: fit(at.rows.height(), CARD_H) }
}

// ── Line one: what gives way ───────────────────────────────────────────────

/// The room between two of line one's pieces: the way back and the album
/// after it (AlbumTracks.dc.html, LINE ONE), and what the line keeps clear
/// before its count, as Files' crumb does (the cells' 2 cells).
const APART: f32 = 16.0;
/// What joins an album's name and its credit, and the least a credit is cut
/// to before it goes (the cells' 12 cells).
const CREDIT_SEP: &str = " \u{2014} ";
const CREDIT_FLOOR: f32 = 96.0;

/// A line one measured in points, each piece as wide as it is drawn: what
/// `keep_doors::Head` is in cells.
struct Line<'a> {
    /// From the room's left to where the line ends.
    room: f32,
    /// Where the name starts: after the way back whole, and after its chevron
    /// alone.
    lead: (f32, f32),
    name: &'a str,
    credit: Option<&'a str>,
    /// The year, and the count with the room it keeps before it; 0 for none.
    year: f32,
    count: f32,
}

/// How a [`Line`] stands once it fits.
#[derive(Clone, Debug, PartialEq)]
struct Stands {
    /// The way back is its chevron alone.
    short: bool,
    /// The name, the credit after it while it stands, and the room they are
    /// drawn in, which cuts them where it is the less.
    title: String,
    room: f32,
    year: bool,
    count: bool,
}

/// `line` with what does not fit gone, as the cells' line gives way
/// (`keep_doors::fit_album`), by the one order the two faces share
/// ([`LADDER`]): the count, the year, then the way back to its chevron. Then
/// the credit is cut, to [`CREDIT_FLOOR`] at the least, and goes; and last the
/// name is cut. A credit that went whole gives the way back, the year and the
/// count back as far as they fit without it. One that the way back names
/// (`named`) is said only once the word has gone.
fn fit(ui: &Ui, line: &Line, named: bool) -> Stands {
    let bare = named.then(|| fit_with(ui, line, None)).filter(|bare| !bare.short);
    bare.unwrap_or_else(|| fit_with(ui, line, line.credit))
}

/// [`fit`] with `credit` after the name, or none.
fn fit_with(ui: &Ui, line: &Line, credit: Option<&str>) -> Stands {
    let wide = |words: &str| studio::width_of(ui, words, strong(WORDS));
    let title = credit.map_or_else(|| line.name.to_string(), |credit| format!("{}{CREDIT_SEP}{credit}", line.name));
    let title_w = wide(&title);
    for Step { count, year, short, .. } in LADDER {
        let (count, year) = (count && line.count > 0.0, year && line.year > 0.0);
        let lead = if short { line.lead.1 } else { line.lead.0 };
        let used = lead + title_w + if year { line.year } else { 0.0 } + if count { line.count } else { 0.0 };
        if used <= line.room {
            return Stands { short, title, room: title_w + 1.0, year, count };
        }
    }
    let left = line.room - line.lead.1;
    if let Some(credit) = credit
        && wide(line.name) + wide(CREDIT_SEP) + wide(credit).min(CREDIT_FLOOR) > left
    {
        return fit_with(ui, line, None);
    }
    // Cut at the whole points under its room, where egui cuts.
    Stands { short: true, title, room: left.floor(), year: false, count: false }
}

/// `words` as line one's aside, dim, their figures in the monospace.
fn aside(pen: &Pen, words: &str) -> Vec<Run> {
    studio::figured(words, &[], body(WORDS), mono(FIGURES), pen.cx.pal.dim)
}

// ── An album's page ────────────────────────────────────────────────────────

/// What the egui ids of the page's own controls are made from.
const PAGE: &str = "library-album";

/// What an album's page draws from: the model's own, none of it copied but
/// its words.
pub(crate) struct AlbumFace<'a> {
    pub head: AlbumHead,
    pub controls: Controls<'a>,
    /// What names the album on screen from pass to pass, its node's hash
    /// (`keep_doors::hash_node`): a press on a row goes by it.
    pub place: u64,
    /// What stands under the two lines.
    pub body: Body<'a>,
}

/// The page on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one, line two,
/// and the album's rows, or what the page says with none, its songs on their
/// way or an album that holds no song. No strip can stand over it, and it
/// keeps no line for one.
pub(crate) fn show_album(ui: &Ui, view: &AlbumFace, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, 0), out: BrowseShown::default() };
    page_head(&mut pen, &view.head);
    pen.controls(&view.controls);
    match &view.body {
        Body::Rows(rows) => pen.rows(rows, view.place),
        Body::Listing => pen.listing(),
        Body::Empty(words) => pen.empty(words),
        Body::Disconnected(state) => pen.disconnected(state),
    }
    pen.out
}

/// Line one: the way back, named for where it goes; the album 16 after it, in
/// the semibold and the text colour, its credit after a dash in the same; its
/// year after a dot, dim, its figures in the monospace; and the count at the
/// room's right. Short of room it gives way ([`fit`]), and shrunk to its
/// chevron the way back leaves the album 24 in, as Files' back leaves its
/// crumb. The way back is the one control on it.
fn page_head(pen: &mut Pen, head: &AlbumHead) {
    let ui = pen.ui;
    let (back, name) = (studio::one_line(&head.back), studio::one_line(&head.title));
    let credit = head.credit.as_deref().map(studio::one_line);
    let year = head.year.map(|year| aside(pen, &format!(" · {year}")));
    let count = head.count.as_deref().map(|count| aside(pen, count));
    let wide = |runs: &Vec<Run>| studio::runs_width(ui, runs);
    let short = BACK + BACK_GAP;
    let line = Line {
        room: pen.at.right - IN - pen.at.left,
        lead: (short + studio::width_of(ui, &back, strong(WORDS)) + APART, short),
        name: &name,
        credit: credit.as_deref(),
        year: year.as_ref().map_or(0.0, wide),
        count: count.as_ref().map_or(0.0, |runs| wide(runs) + APART),
    };
    let stands = fit(ui, &line, head.named);
    let end = way_back(pen, Id::new(PAGE).with("back"), &back, stands.short);
    let from = end + if stands.short { BACK_GAP } else { APART };
    let mid = pen.one();
    let title = studio::text(ui, pos2(from, mid), &stands.title, strong(WORDS), pen.cx.pal.text, stands.room, Align2::LEFT_CENTER);
    if let Some(runs) = year.filter(|_| stands.year) {
        let baseline = mid + studio::centred_baseline(ui, WORDS);
        studio::runs_on(ui, title.max.x, baseline, &runs, line.year + 1.0, Align::Min);
    }
    if let Some(runs) = count.filter(|_| stands.count) {
        pen.count(&runs);
    }
}

#[cfg(test)]
mod tests;
