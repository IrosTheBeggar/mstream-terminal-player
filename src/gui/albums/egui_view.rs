//! The walls of covers and the album's page drawn by egui in the GUI's own
//! window, parts of the Library's frame, which the chrome hosts
//! (src/gui/middle.rs): the Albums room's wall, an artist's wall inside a
//! list room, and an album's page opened from either, on the session's own
//! server. A peer's session keeps all three in cells.
//!
//! What every browse room draws alike is in a module of their own
//! (src/gui/browse/egui_view.rs): the room's geometry, the way back, the
//! opener, the count, line two, the strips, the rows, and what a room says
//! with none. What is here is these rooms' own.
//!
//! An album's page ([`show_album`]) is a browse room with a line one of its
//! own: the way back to the wall it was opened from, the album, its credit
//! and its year, and the count (the AlbumTracks board). It gives way in points
//! in the order the cells' does ([`fit`]).
//!
//! A wall ([`show_wall`]) has line one, line two with no verbs, for it lists
//! no song, on the Albums room's the strips, and a page of cards under them,
//! each a cover and two lines of words (the Albums and Artists boards). It
//! turns pages and never scrolls, by the pager at line one's right. How many
//! cards a page holds is worked out in one place ([`grid`]), which its keys,
//! its presses and its room's slot go by too (`albums::grid`); the face draws
//! by the slot's answer. A cover wears the art's thumbnail, and where it wants
//! more pixels than that has, the sharper copy the window makes of it
//! (`cover::egui_view::sharp_picture`).

use std::borrow::Cow;
use std::collections::HashMap;

use egui::{Align, Align2, Id, Rangef, Ui, pos2, vec2};
use rust_i18n::t;
use unicode_segmentation::UnicodeSegmentation;

use super::{AlbumHead, Grid, card_lines};
use crate::api::types::Album;
use crate::gui::browse::egui_view::{
    BACK, BACK_GAP, Body, BrowseCx, BrowseShown, Controls, FIGURES, Geom, IN, Letters, Pen, STEP, WORDS, geom, opener, step, strips,
    way_back,
};
use crate::gui::cover::egui_view::{Sharpener, keep_slots, sharp_picture};
use crate::gui::keep_doors::{self, LADDER};
use crate::gui::moods::StripPart;
use crate::gui::window::studio::{self, Icon, Run, body, mono, strong};
use crate::gui::{Act, servers};
use crate::tui::art::Art;

// ── The wall's grid ────────────────────────────────────────────────────────

/// A card: its cover's side, which is its width, and its height, the cover,
/// 4 points of air and two lines of 16 (Albums.dc.html, THE GRID).
const CARD_W: f32 = 96.0;
const CARD_H: f32 = 132.0;
/// The room between two cards: the least of it across, where the gutters
/// share what the columns leave, and the most of it down.
const CARD_GAP: f32 = 16.0;
/// The least room between two rows, which close up that far where it fits one
/// more (the owner's 2026-12-15 answer). Always 16 apart, a page held a row
/// of cards fewer than the cells' in many windows, a maximized one at 1080p
/// among them, under most of a row of air.
const CLOSE_GAP: f32 = 8.0;

/// How many cards a page of the wall holds in the room laid out by `at`, at
/// `ppp` pixels a point: as many whole columns and rows of cards as stand in
/// the band under line two and the lines kept for the strips, one of each at
/// the least, where a card may run on past the bar. A pixel short of a row
/// is a row: the band's edges round to whole pixels, and at 800×452 the two
/// rows that just fit under one strip stand a pixel short, where the page
/// would lose half its cards.
pub(crate) fn grid(at: &Geom, ppp: f32) -> Grid {
    let pixel = 1.0 / ppp.max(f32::MIN_POSITIVE);
    let fit = |room: f32, card: f32, gap: f32| (((room + gap + pixel) / (card + gap)).floor() as usize).max(1);
    Grid { cols: fit(at.rows.width(), CARD_W, CARD_GAP), rows: fit(at.rows.height(), CARD_H, CLOSE_GAP) }
}

/// The room between two rows of a page of `rows`, in the room laid out by
/// `at`: [`CARD_GAP`] where they all stand that far apart, else what the cards
/// leave shared out, so that the last row ends on the bar's top.
fn row_gap(at: &Geom, rows: usize) -> f32 {
    if rows < 2 {
        return CARD_GAP;
    }
    ((at.rows.height() - CARD_H * rows as f32) / (rows - 1) as f32).min(CARD_GAP)
}

/// Card `k` of a page of `grid`, in the room laid out by `at`: from the
/// room's left across, the columns sharing what is left of it among the
/// gutters, so that the last ends 8 in under the pager's end, and the rows
/// [`row_gap`] apart. Each starts on a whole pixel, as a picture should; a
/// row on the one over where it falls between two, so the last stands no
/// nearer the bar than [`grid`] reckoned it.
fn card(at: &Geom, ppp: f32, grid: Grid, k: usize) -> egui::Rect {
    let Grid { cols, rows } = grid;
    let (col, row) = ((k % cols) as f32, (k / cols) as f32);
    let gutter = (at.right - IN - at.left - CARD_W * cols as f32) / (cols - 1).max(1) as f32;
    let x = at.left + col * (CARD_W + gutter);
    let y = at.rows.min.y + row * (CARD_H + row_gap(at, rows));
    // A thousandth of a pixel is arithmetic's.
    let min = pos2((x * ppp).round() / ppp, (y * ppp + 0.001).floor() / ppp);
    egui::Rect::from_min_size(min, vec2(CARD_W, CARD_H))
}

// ── Line one: what gives way ───────────────────────────────────────────────

/// The room between two of line one's pieces: the way back and the album
/// after it (AlbumTracks.dc.html, LINE ONE), a wall's name and its count
/// (Albums.dc.html, LINE ONE), and what the line keeps clear before the count
/// at its right or the pager, as Files' crumb does (the cells' 2 cells).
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
    for keep_doors::Step { count, year, short, .. } in LADDER {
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

/// How far in from the room's left what follows the way back starts: `after`
/// past the word `back`, as wide as it stands in the semibold, or where a
/// crumb starts after Files' back once the chevron is alone.
fn lead(ui: &Ui, back: &str, after: f32) -> (f32, f32) {
    let short = BACK + BACK_GAP;
    (short + studio::width_of(ui, back, strong(WORDS)) + after, short)
}

/// `line` as it `stands` from its left: the way back in the room named
/// `room`, `back` its word, the small pointer after it where the room's line
/// is `stepped` and the word stands, and the name in the semibold and the
/// text colour. Where the name ends.
fn back_and_name(pen: &mut Pen, room: &str, back: &str, stepped: bool, line: &Line, stands: &Stands) -> f32 {
    let end = way_back(pen, Id::new(room).with("back"), back, stands.short);
    if stepped && !stands.short {
        step(pen, end);
    }
    let from = pen.at.left + if stands.short { line.lead.1 } else { line.lead.0 };
    let at = pos2(from, pen.one());
    studio::text(pen.ui, at, &stands.title, strong(WORDS), pen.cx.pal.text, stands.room, Align2::LEFT_CENTER).max.x
}

/// `words` as line one's aside, dim, their figures in the monospace.
fn aside(pen: &Pen, words: &str) -> Vec<Run> {
    studio::figured(words, &[], body(WORDS), mono(FIGURES), pen.cx.pal.dim)
}

/// `runs` whole from `x`, on line one's baseline.
fn runs_from(pen: &Pen, x: f32, runs: &[Run]) {
    let baseline = pen.one() + studio::centred_baseline(pen.ui, WORDS);
    studio::runs_on(pen.ui, x, baseline, runs, studio::runs_width(pen.ui, runs) + 1.0, Align::Min);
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
    let line = Line {
        room: pen.at.right - IN - pen.at.left,
        lead: lead(ui, &back, APART),
        name: &name,
        credit: credit.as_deref(),
        year: year.as_ref().map_or(0.0, wide),
        count: count.as_ref().map_or(0.0, |runs| wide(runs) + APART),
    };
    let stands = fit(ui, &line, head.named);
    let end = back_and_name(pen, PAGE, &back, false, &line, &stands);
    if let Some(runs) = year.filter(|_| stands.year) {
        runs_from(pen, end, &runs);
    }
    if let Some(runs) = count.filter(|_| stands.count) {
        pen.count(&runs);
    }
}

// ── A wall ─────────────────────────────────────────────────────────────────

/// What the egui ids of a wall's own controls are made from: the Albums
/// room's, and an artist's, so a press on the one's pager is never the
/// other's.
const WALL: &str = "library-wall";
const ARTIST_WALL: &str = "library-artist-wall";
/// How far in from the room's right the mood Filters' opener ends, clear of a
/// pager of two digits a side; and the room it leaves before a wider pager,
/// which pulls it along (Albums.dc.html, LINE ONE; the cells' 13 and 3).
const OPENER_IN: f32 = 116.0;
const OPENER_ROOM: f32 = 24.0;
/// The room between a pager's arrow, its slot back's, and the page's words.
const PAGER_GAP: f32 = 4.0;
/// A card's cover, its corners, the line its name stands on and the line
/// under that, and the size of that line's words (Albums.dc.html, A CARD).
const COVER: f32 = 96.0;
const COVER_RADIUS: u8 = 3;
const NAME: Rangef = Rangef { min: 100.0, max: 116.0 };
const BELOW: Rangef = Rangef { min: 116.0, max: 132.0 };
const BELOW_SIZE: f32 = 12.5;
/// How far the raised tile of a card reaches past it at either side and at
/// its foot, and how far over it: line two's box ends that near the cards
/// where the room keeps no line for a strip, and would hide the edge of a
/// taller tile (the board has 6 there too).
const TILE: f32 = 6.0;
const TILE_OVER: f32 = 4.0;

/// The raised tile of card `k` ([`card`]). Its foot stands on the bar's top
/// where that is the nearer, so its ring always closes inside the room, and
/// where the rows have closed up it stops at the tile of the card under it,
/// as that is drawn, which would hide the foot of the ring.
fn tile(at: &Geom, ppp: f32, grid: Grid, k: usize) -> egui::Rect {
    let rect = card(at, ppp, grid, k);
    // The top row's starts where line two's box ends: the part of a pixel
    // the row was moved up by is not the tile's.
    let top = (rect.min.y - TILE_OVER).max(at.rows.min.y - TILE_OVER);
    let under = k / grid.cols + 1 < grid.rows;
    let end = if under { card(at, ppp, grid, k + grid.cols).min.y - TILE_OVER } else { at.rows.max.y };
    let foot = (rect.max.y + TILE).min(end);
    egui::Rect::from_min_max(pos2(rect.min.x - TILE, top), pos2(rect.max.x + TILE, foot))
}
/// What the egui ids of the slots are made from, by their place on the page:
/// the cards', and their covers' textures'.
const CARD: &str = "library-wall-card";
const CARD_COVER: &str = "library-wall-cover";

/// What a wall draws from: the model's own, none of it copied but its words.
pub(crate) struct WallFace<'a> {
    /// Line one while a session is up; None, and it is the Albums room's name
    /// alone, dim: with none an artist's wall is a list room's to say.
    pub head: Option<WallHead<'a>>,
    /// Line two, once the wall's list has landed.
    pub controls: Option<Controls<'a>>,
    /// How many lines the room keeps for its strips, standing or not: what
    /// its slot laid it out by.
    pub lines: usize,
    /// The standing moods in their strip's words (`moods::strip_run`), while
    /// it stands.
    pub mood: Option<Vec<(String, StripPart)>>,
    /// The letters, while theirs stands.
    pub letters: Option<Letters>,
    /// What stands under them all.
    pub body: WallBody<'a>,
}

impl WallFace<'_> {
    /// How many cards it draws.
    pub(crate) fn cards(&self) -> usize {
        match &self.body {
            WallBody::Cards(cards) => cards.visible.len(),
            _ => 0,
        }
    }
}

/// What stands under a wall's two lines and the lines it keeps for its
/// strips.
pub(crate) enum WallBody<'a> {
    /// No session: what every room says then (`servers::disconnected_view`).
    Disconnected(servers::Disconnected),
    /// The wall's list is first on its way.
    Loading,
    /// No card to show, and these words say why (`albums::no_cards`).
    Empty(Cow<'static, str>),
    Cards(Cards<'a>),
}

/// The cards of the page up.
pub(crate) struct Cards<'a> {
    /// The wall's list, and the page's albums by their places on it, laid out
    /// by the slot's grid, whose rows a page that is not full leaves empty.
    pub albums: &'a [Album],
    pub visible: &'a [usize],
    pub grid: Grid,
    /// The artist whose wall it is, if one's, whom a card does not say again
    /// (`albums::card_lines`).
    pub of: Option<&'a str>,
    /// Every cover the App has asked for, by its file.
    pub art: &'a HashMap<String, Option<Art>>,
    /// The card the keyboard's hand is on, by its place on the page, only
    /// while it holds it.
    pub held: Option<usize>,
    /// What names the list the cards are of from pass to pass: the wall's
    /// node's hash (`keep_doors::hash_node`), and the App's count of the lists
    /// that landed (`App::albums_rev`). The two walls share that count, and an
    /// album's place on one list is another album's on the other.
    pub list: (u64, u64),
}

/// What a pass drew in the cards' slots, kept for the next: the pass, the list
/// they were of, and each slot's album by its place there.
type Stood = (u64, (u64, u64), Vec<usize>);

/// A wall's line one.
pub(crate) struct WallHead<'a> {
    /// The artist whose wall it is, inside a list room; None on the Albums
    /// room's own.
    pub artist: Option<&'a str>,
    /// `n albums`, or `n of m` while a filter narrows them
    /// (`albums::wall_count`); none while the list is first on its way, when
    /// nothing else stands on the line either.
    pub count: Option<String>,
    /// The mood Filters are offered here (`moods::offered_here`).
    pub opener: bool,
    /// The page up, from 1, and of how many, while there is a card to page.
    pub pager: Option<(usize, usize)>,
}

/// The wall on `ui`, a child over its part of the window and the column of air
/// at its left, clipped to them, on the ground the part was laid on
/// (`middle::egui_view::show`): the page's cards, or what the wall says with
/// none, its list on its way, nothing on it to show, or no session; then line
/// one, line two, and the strips that stand. A press on a letter turns to the
/// page of the first album of it. `sharper` is where the covers find their
/// sharper copies. The cards are drawn first: the tile round one of the top
/// row reaches into the line over it.
pub(crate) fn show_wall(ui: &Ui, view: &WallFace, cx: &BrowseCx, sharper: Option<&dyn Sharpener>) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, view.lines), out: BrowseShown::default() };
    match &view.body {
        WallBody::Disconnected(state) => pen.disconnected(state),
        WallBody::Loading => pen.searching(&t!("gui.alb.loading")),
        WallBody::Empty(words) => pen.empty(words),
        WallBody::Cards(cards) => self::cards(&mut pen, cards, sharper),
    }
    match &view.head {
        None => pen.alone(&t!("gui.nav.albums")),
        Some(head) => match head.artist {
            None => root_head(&mut pen, head),
            Some(artist) => artist_head(&mut pen, artist, head),
        },
    }
    if let Some(controls) = &view.controls {
        pen.controls(controls);
    }
    strips(&mut pen, WALL, view.mood.as_deref(), view.letters.as_ref(), Act::AlbJump);
    pen.out
}

/// Line one of the Albums room's wall: its name in the semibold at the room's
/// left, the count 16 after it, the opener at its own column and the pager at
/// the right (clause 31). The opener stands whatever the wall holds and never
/// moves with the count. The count, its words dim and its figures in the
/// monospace, is cut 16 before it ([`cut_count`]), before the pager where
/// there is none, or 8 in from the room's right with neither.
fn root_head(pen: &mut Pen, head: &WallHead) {
    let (ui, at) = (pen.ui, pen.at);
    let name = t!("gui.nav.albums");
    studio::text(ui, pos2(at.left, pen.one()), &name, strong(WORDS), pen.cx.pal.text, at.right - IN - at.left, Align2::LEFT_CENTER);
    let pager = head.pager.map(|pages| self::pager(pen, WALL, pages));
    let mut end = pager.map_or(at.right - IN, |left| left - APART);
    if head.opener {
        let edge = pager.map_or(f32::INFINITY, |left| left - OPENER_ROOM).min(at.right - OPENER_IN);
        let x = edge - studio::width_of(ui, &t!("gui.moods.mood"), strong(WORDS));
        opener(pen, WALL, x);
        end = x - APART;
    }
    if let Some(count) = &head.count {
        let from = at.left + studio::width_of(ui, &name, strong(WORDS)) + APART;
        runs_from(pen, from, &cut_count(ui, aside(pen, count), end - from));
    }
}

/// Line one of an artist's wall (clause 7): the way back to the artists, the
/// small pointer, the artist in the semibold and the text colour, the count
/// 16 after his name, and the pager at the right. Short of room before the
/// pager it gives way as an album's does ([`fit`]): the count, then the way
/// back to its chevron, its word and the pointer going together, then his
/// name is cut. It has no opener.
fn artist_head(pen: &mut Pen, artist: &str, head: &WallHead) {
    let ui = pen.ui;
    let (back, name) = (t!("gui.nav.artists"), studio::one_line(artist));
    let pager = head.pager.map(|pages| self::pager(pen, ARTIST_WALL, pages));
    let count = head.count.as_deref().map(|count| aside(pen, count));
    let line = Line {
        room: pager.map_or(pen.at.right - IN, |left| left - APART) - pen.at.left,
        lead: lead(ui, &back, STEP),
        name: &name,
        credit: None,
        year: 0.0,
        count: count.as_ref().map_or(0.0, |runs| APART + studio::runs_width(ui, runs)),
    };
    let stands = fit(ui, &line, false);
    let end = back_and_name(pen, ARTIST_WALL, &back, true, &line, &stands);
    if let Some(runs) = count.filter(|_| stands.count) {
        runs_from(pen, end + APART, &runs);
    }
}

/// The pager in the room named `room`, ending 8 in from its right: the page up
/// of how many, dim in the monospace, between back's chevron and forward's. An
/// arrow with a page that way is in the accent, in the text colour under the
/// pointer with the hand, and a press turns there; at an end it is dim and
/// senses nothing. No tooltips. The words' box is as wide as the widest of
/// them, and they end at the forward arrow's, so nothing on the line moves as
/// a page turns into the tens, only when the number of pages does. Where it
/// starts.
fn pager(pen: &mut Pen, room: &str, (page, pages): (usize, usize)) -> f32 {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let slot = |right: f32| egui::Rect::from_x_y_ranges(right - BACK..=right, at.line_one);
    let forward = slot(at.right - IN);
    let end = forward.min.x - PAGER_GAP;
    let wide = studio::width_of(ui, &format!("{pages}/{pages}"), mono(FIGURES));
    let back = slot(end - wide - PAGER_GAP);
    for (slot, icon, delta, live) in [(back, Icon::Back, -1, page > 1), (forward, Icon::Forward, 1, page < pages)] {
        let response = live.then(|| pen.control(slot, Id::new(room).with(("page", delta)), Act::AlbPage(delta))).flatten();
        let hot = pen.cx.gate.hot(response.as_ref());
        studio::icon_look(ui, slot, icon, if live { pal.accent } else { pal.dim }, hot, pal);
    }
    let figures = studio::mid_on(ui, pen.one() + studio::centred_baseline(ui, WORDS), FIGURES);
    studio::text(ui, pos2(end, figures), &format!("{page}/{pages}"), mono(FIGURES), pal.dim, wide + 1.0, Align2::RIGHT_CENTER);
    back.min.x
}

/// The Albums wall's count, `runs`, in `room` points: whole, or cut between
/// its runs or inside its words, never inside a figure, which would say
/// another number. One that does not fit whole goes whole with all after it,
/// the ellipsis in its place ("1234 из…"). Its first figure always stands,
/// with no ellipsis where there is no room for that either.
fn cut_count(ui: &Ui, runs: Vec<Run>, room: f32) -> Vec<Run> {
    let fits = |runs: &[Run]| studio::runs_width(ui, runs) <= room;
    if fits(&runs) {
        return runs;
    }
    let figure = |run: &Run| run.1 == mono(FIGURES);
    let first = runs.iter().position(figure).unwrap_or(0);
    // Where it may be cut: the run, and how much of it stays. A figure's end
    // alone, and after any letter of the words.
    let mut places: Vec<(usize, usize)> = Vec::new();
    for (k, run) in runs.iter().enumerate().skip(first) {
        if figure(run) {
            places.push((k, run.0.len()));
        } else {
            places.extend(run.0.grapheme_indices(true).map(|(at, letter)| (k, at + letter.len())));
        }
    }
    let cut_at = |&(k, end): &(usize, usize)| -> Vec<Run> {
        let mut cut = runs[..=k].to_vec();
        cut[k].0 = runs[k].0[..end].trim_end().to_string();
        cut.push(("\u{2026}".into(), body(WORDS), runs[k].2));
        cut
    };
    places.iter().rev().map(cut_at).find(|cut| fits(cut)).unwrap_or_else(|| runs[..=first].to_vec())
}

/// The page's cards, each in its place ([`card`]): its cover in 96 points
/// square, the empty slot's hairline until that is decoded or where the album
/// has none; its name under it in the text colour, and its second line dim,
/// each on one line cut with an ellipsis at the cover's width. Under the
/// pointer a card stands on a raised tile, its name in the semibold, with the
/// hand; on the one the keyboard holds the tile wears the accent's ring,
/// pointer or no pointer. No card has a tooltip, a verb or a right press.
///
/// The tile is paint: a press opens the album on the card's own box, and the
/// one the last pass drew there, or nothing. A page turned by the wheel, a
/// filter's keystroke, a list that landed or another wall's that came up
/// between the two leaves another album in the slot, and the press is lost.
/// So it is where the last pass drew no wall, for a wall comes up by a drill
/// or another room, and the press was aimed at what stood there before.
fn cards(pen: &mut Pen, cards: &Cards, sharper: Option<&dyn Sharpener>) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let memory = Id::new(CARD).with("stood");
    let pass = ui.ctx().cumulative_pass_nr();
    let last = ui.ctx().data(|d| d.get_temp::<Stood>(memory)).filter(|(drew, list, _)| drew + 1 == pass && *list == cards.list);
    for (k, &place) in cards.visible.iter().enumerate() {
        let Some(album) = cards.albums.get(place) else { continue };
        let rect = card(&at, ui.pixels_per_point(), cards.grid, k);
        let opens = Act::AlbCell(k);
        let pressed = last.as_ref().is_some_and(|(.., stood)| stood.get(k) == Some(&place)).then(|| opens.clone());
        let response = pen.control_for(rect, Id::new(CARD).with(k), opens, pressed);
        let hot = pen.cx.gate.hot(response.as_ref());
        let held = cards.held == Some(k);
        let tile = tile(&at, ui.pixels_per_point(), cards.grid, k);
        if held {
            studio::cursor_look(ui, tile, pal);
        } else if hot {
            studio::raised_box(ui, tile, pal);
        }

        let slot = egui::Rect::from_min_size(rect.min, vec2(COVER, COVER));
        let art = album.album_art_file.as_deref().and_then(|file| cards.art.get(file)).and_then(Option::as_ref);
        let (_, want) = sharp_picture(ui, Id::new(CARD_COVER).with(k), slot, art, COVER_RADIUS, sharper, pal);
        pen.out.wants.extend(want);

        let (name, below) = card_lines(album, cards.of);
        for (line, words, size, lit, ink) in [(NAME, name, WORDS, held || hot, pal.text), (BELOW, below, BELOW_SIZE, false, pal.dim)] {
            // By the regular however it stands, so lighting it moves nothing.
            let mid = studio::caps_mid(ui, Rangef::new(rect.min.y + line.min, rect.min.y + line.max), &body(size));
            let font = if lit { strong(size) } else { body(size) };
            studio::text(ui, pos2(rect.min.x, mid), &studio::one_line(&words), font, ink, CARD_W, Align2::LEFT_CENTER);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp::<Stood>(memory, (pass, cards.list, cards.visible.to_vec())));
}

/// A pass drew `cards` of them: the textures of the covers an earlier page
/// drew past these are let go ([`keep_slots`]). Asked in every pass, with 0
/// where no wall is drawn.
pub(crate) fn keep_covers(ctx: &egui::Context, cards: usize) {
    keep_slots(ctx, Id::new(CARD_COVER), cards);
}

#[cfg(test)]
mod tests;
