//! The Files room drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Files on the
//! session's own server. A peer's Files and every other room stay the
//! cells'.
//!
//! The look is the canvas's (Main's ROOM HEAD, CONTROLS and ROWS patterns,
//! the RoomHead, Rows, Density, Floor and Wide boards). The room stands in
//! the cells' columns, from the row over its first to the bar. Its bands are
//! measured in points from the top of its first row: line one round that
//! row, line two under it, then the rows, whole rows of 20 points down to
//! the bar ([`geom`]).
//!
//! Line one is back, the crumb, Add from YouTube's door word and the count;
//! line two the filter (a field at rest, the whole line while it takes the
//! keys, a chip once kept) and the whole-list verbs. Each gives way in
//! points, in the cells' order: on the door's line the count first, then
//! the crumb from its left, then the word; on the plain line the crumb
//! alone; on line two the verbs from the tail. What lights under the
//! pointer is measured in the semibold it lights in, so nothing moves then.
//! Under them stand the rows on view, or what the room says with none,
//! where the Rows board puts it: a folder listing, an empty one, or no
//! session (what every room says then, `servers::disconnected_view`).
//!
//! The model's list is the only scroll. The room's slot in the cells' draw
//! order windows Files' list once a frame by the rows this geometry holds
//! (`middle::room_slot`), and the face draws the window it is handed and
//! keeps no place of its own. A press does what the cells' does there, on
//! the press, and only on the cells the registry leaves the frame
//! (`studio::Gate`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use egui::{Align, Align2, Color32, Id, Pos2, Rangef, Response, Stroke, StrokeKind, Ui, pos2, vec2};
use ratatui::layout::Rect;
use rust_i18n::t;
use unicode_segmentation::UnicodeSegmentation;

use crate::gui::window::panel::Cells;
use crate::gui::window::studio::{self, FieldStyle, Gate, Icon, Input, Mark, ModelRows, Pal, RowLook, Run, body, mono, strong};
use crate::gui::ytdl_here::{SpotTone, SpotWords};
use crate::gui::{Act, List, RowVerb, bar, servers, ytdl_here};
use crate::tui::app::{Entry, Tab};

/// How far line one reaches over the room's first row, and how far under
/// that row's top it ends: 20 points, its words on the row (Main.dc.html:61,
/// "y 28-48" where the first row's top is 32).
const ONE_OVER: f32 = 4.0;
const ONE_UNDER: f32 = 16.0;
/// How tall line one is, whatever the cells' height: the queue's head,
/// which starts where it does across the panel's rule while no pick's banner
/// stands, stands its words on as many points from its top
/// (queue/egui_view.rs).
pub(crate) const LINE_ONE: f32 = ONE_OVER + ONE_UNDER;
/// Where line two begins under the first row's top, and how tall it is
/// (Main.dc.html:76, "y 52-76").
const TWO_DOWN: f32 = 20.0;
const TWO_H: f32 = 24.0;
/// Where the rows begin under the first row's top (Main.dc.html:94, "from
/// y 80"), and how tall each is (ruling 1).
const ROWS_DOWN: f32 = 48.0;
const ROW_H: f32 = 20.0;

/// Every word of the room, and the figures of its count (Main.dc.html:70,
/// 74, 77).
const WORDS: f32 = 13.0;
const FIGURES: f32 = 12.0;
/// How far in from the room's right what ends there ends: the count, line
/// two's verbs, the open filter (Main.dc.html:65, 82; RoomHead.dc.html:97).
const IN: f32 = 8.0;
/// Back's slot, and the crumb that far after it (RoomHead.dc.html:42).
const BACK: f32 = 20.0;
const BACK_GAP: f32 = 4.0;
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
/// The filter at rest, which never grows with the room (Main.dc.html:79;
/// Wide.dc.html:73).
const FIELD_W: f32 = 120.0;
/// The filter's magnifier, as the boards draw it on line two.
const GLASS: f32 = 12.0;
/// The clear inside the open field and the chip: its slot, and how far in
/// from the box's edge it stands (RoomHead.dc.html:101, 125).
const CLOSE: f32 = 20.0;
const CLOSE_IN: f32 = 2.0;
/// The chip: its magnifier and its words from its left, the most its words
/// run (the cells cut them at 24 characters), and the room after them
/// that the chip's press keeps (RoomHead.dc.html:121-123).
const CHIP_GLASS: f32 = 8.0;
const CHIP_WORDS_IN: f32 = 26.0;
const CHIP_WORDS: f32 = 192.0;
const CHIP_PAD: f32 = 4.0;
/// A verb of line two: the room before its mark, between its mark and its
/// word, and after its word; between two verbs; and the least room they
/// leave the filter before them (the cells' 2 cells) (Main.dc.html:82-83).
const VERB_PAD: f32 = 6.0;
const VERB_GAP: f32 = 4.0;
const VERBS_ROOM: f32 = 16.0;

/// A row's lead slot, and how far in from the row's left its name starts
/// (Main.dc.html:106, 114).
const LEAD: f32 = 20.0;
const NAME_IN: f32 = 24.0;
/// The room a name leaves before its length, or before a track's first verb
/// (D-S2-11, D-S2-12).
const NAME_CLEAR: f32 = 8.0;
/// A track's verbs under the pointer: each one's slot, the room between
/// two, and how far in from the row's end the last ends (Density.dc.html:95).
const VERB: f32 = 20.0;
const VERB_APART: f32 = 4.0;
const VERB_END: f32 = 2.0;
/// How many verbs a track's row hangs.
const ROW_VERBS: usize = 4;
/// The longest length a name keeps room for at rest whatever its own, so
/// that names stand cut alike down the list; a track of 100 minutes or more
/// cuts its own a little sooner (D-S2-12).
const LONGEST: &str = "99:59";

/// What the room says with no session, under the top of its first row
/// (Rows.dc.html:118-120): its line, the hint under it, each 20 points
/// tall, and the tall primary (D-S2-24).
const STATE_LINE: f32 = 24.0;
const STATE_HINT: f32 = 48.0;
const STATE_BUTTON: f32 = 76.0;

/// How far in from the filter's left its words, and an empty field's
/// caret, start.
const FILTER_IN: f32 = 27.0;
/// The filter on line two in the field's look: words of 13, the magnifier
/// 9 in (the edge and 8), the words [`FILTER_IN`], standing by `caps_mid`
/// as the verbs and the kept chip beside them do. The open field keeps its
/// clear's room at its right (RoomHead.dc.html:97-101).
const AT_REST: FieldStyle = FieldStyle { size: WORDS, pad: 9.0, glass: Some((GLASS, FILTER_IN)), end: 0.0, caps: true };
const OPEN: FieldStyle = FieldStyle { size: WORDS, pad: 9.0, glass: Some((GLASS, FILTER_IN)), end: CLOSE_IN + CLOSE, caps: true };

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

/// The browse bar's line two, Files' for now.
pub(crate) struct Controls<'a> {
    /// What the filter holds.
    pub filter: &'a str,
    /// The filter takes the keys: the line is its field.
    pub live: bool,
    /// The list holds playable rows: play, queue all and shuffle stand.
    pub verbs: bool,
    /// What the input method composes, before the caret; nothing under a
    /// modal, which holds the keys.
    pub composition: &'a str,
}

/// What stands under the two lines.
pub(crate) enum Body<'a> {
    /// No session: what every room says then (`servers::disconnected_view`).
    Disconnected(servers::Disconnected),
    /// A folder lists.
    Listing,
    /// The folder holds nothing to show.
    Empty,
    Rows(Rows<'a>),
}

/// The rows on view: the model's window over its entries.
pub(crate) struct Rows<'a> {
    pub entries: &'a [Entry],
    /// The slot's window: the entry at the top of the view, and how many are
    /// on view.
    pub first: usize,
    pub visible: usize,
    /// The keyboard's cursor, only while it holds it (`ListView::shown`).
    pub cursor: Option<usize>,
    /// The playing track's file.
    pub playing: Option<&'a str>,
    /// No pick is armed: a track under the pointer offers its verbs.
    pub verbs: bool,
    /// A filter stands or types and only `..` survives it: the empty words go
    /// on the row under it.
    pub nothing_matched: bool,
}

/// What the face is handed besides the view.
pub(crate) struct FilesCx<'a> {
    /// Where the grid's cells stand in points.
    pub cells: Cells,
    /// The room's part of the frame, in cells: its columns, from the row over
    /// its first to the bar's top.
    pub part: Rect,
    /// What the pointer works of the frame this pass.
    pub gate: &'a Gate<'a>,
    /// Key hints are on: a tooltip names its key.
    pub key_hints: bool,
    /// The time since the last key, which hides a tooltip for the dwell.
    pub since_key: Option<Duration>,
    pub pal: &'a Pal,
}

/// What one run of the face did.
#[derive(Default)]
pub(crate) struct FilesShown {
    /// This pass's primary press, where a control of the room's took it, with
    /// its act: taken on the press, as the cells take it.
    pub press: Option<(Pos2, Act)>,
    /// A right press of this pass on a track's row, with the sheet it opens.
    pub context: Option<(Pos2, Act)>,
    /// What a held press asks of the model as the pointer moves.
    pub plain: Vec<Act>,
    /// The room's controls, where each stands and what a press on it does, in
    /// the order they stack, for the script's dumps.
    pub spots: Vec<(egui::Rect, Act)>,
    /// The tooltip's box, while one shows, or how long until one does.
    pub tip: Option<egui::Rect>,
    pub wake: Option<Duration>,
    /// The open filter's caret foot, while it is drawn: where the input
    /// method floats its words.
    pub caret: Option<Pos2>,
}

/// Where the room's pieces stand, in points: its edges are the cells', its
/// bands measured from the top of its first row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geom {
    /// The room's left, its first column's left edge, and its right, the
    /// left edge of the column after its last.
    pub left: f32,
    pub right: f32,
    /// The top of the room's first row, where the cells' line one stands;
    /// line one, 4 over it to 16 under; line two, 20 under it to 44.
    pub top: f32,
    pub line_one: Rangef,
    pub line_two: Rangef,
    /// The rows' band, from 48 under the top to the bar's, the room's left
    /// to its right, and how many whole rows of 20 points it holds.
    pub rows: egui::Rect,
    pub fit: usize,
}

/// The room's [`Geom`] for its `part` of the frame (its columns, from the row
/// over its first to the bar) on `cells`: the slot's, which windows the list
/// by its `fit`, and the pass's, so the two agree to the pixel. Its edges
/// stand on the cells' whole pixels, and its rows never reach past the bar,
/// whatever size the cells are.
pub(crate) fn geom(cells: Cells, part: Rect) -> Geom {
    let room = cells.rect(part);
    let top = cells.rect(Rect { y: part.y + 1, height: 1, ..part }).min.y;
    let rows = egui::Rect::from_min_max(pos2(room.min.x, (top + ROWS_DOWN).min(room.max.y)), room.max);
    Geom {
        left: room.min.x,
        right: room.max.x,
        top,
        line_one: Rangef::new(top - ONE_OVER, top + ONE_UNDER),
        line_two: Rangef::new(top + TWO_DOWN, top + TWO_DOWN + TWO_H),
        rows,
        fit: ModelRows::fit(rows, ROW_H),
    }
}

/// Where the open filter's caret stands before a letter, on the middle of
/// line two, in the room laid out by `at`: the room's slot notes the cell
/// under it as the caret's until a pass says where the caret was drawn.
pub(crate) fn filter_start(at: &Geom) -> Pos2 {
    pos2(at.left + FILTER_IN, at.line_two.center())
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): line one, line two
/// while a session is up, and under them the rows on view, or what the room
/// says with none: a folder listing, an empty one, or no session.
pub(crate) fn show(ui: &Ui, view: &FilesView, cx: &FilesCx) -> FilesShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part), out: FilesShown::default() };
    match &view.head {
        Some(head) => pen.head(head),
        None => pen.alone(),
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

/// What names `entry` of the folder at `path` from pass to pass, which a
/// press goes by ([`ModelRows::show`]): the folder, the kind of row, and
/// the file or the folder it stands for. `..` leads every folder below a
/// library's root: keyed by itself, a press on it as a drill landed would
/// climb out of the folder just opened.
fn key(path: &str, entry: &Entry) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    std::mem::discriminant(entry).hash(&mut hasher);
    match entry {
        Entry::Track { track, .. } => track.filepath.hash(&mut hasher),
        Entry::Dir { path, .. } => path.hash(&mut hasher),
        other => other.label().hash(&mut hasher),
    }
    hasher.finish()
}

/// Verb `j` of a track's row, in the order they stand: its icon, what a
/// press on it does to the entry at `index`, and its tooltip worded whole
/// with its key. Play now, add next, add to the end, and the sheet
/// (Main.dc.html:117-129).
fn row_verb(j: usize, index: usize) -> (Icon, Act, String) {
    let verb = |verb| Act::PaneRow(List::Files, index, verb);
    let (icon, act, tip) = match j {
        0 => (Icon::Play, verb(RowVerb::Now), t!("gui.files.now_tip")),
        1 => (Icon::AddNext, verb(RowVerb::Next), t!("gui.files.next_tip")),
        2 => (Icon::Add, verb(RowVerb::Queue), t!("gui.files.queue_tip")),
        _ => (Icon::More, Act::More(Tab::Files, index), t!("gui.act.more_tip")),
    };
    (icon, act, tip.to_string())
}

/// The slot of verb `j` on the row `rect`: [`VERB`] wide, the row's height,
/// the last [`VERB_END`] in from its end and each [`VERB_APART`] before the
/// next.
fn verb_slot(rect: egui::Rect, j: usize) -> egui::Rect {
    let right = rect.max.x - VERB_END - (ROW_VERBS - 1 - j) as f32 * (VERB + VERB_APART);
    egui::Rect::from_x_y_ranges(right - VERB..=right, rect.y_range())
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

/// Line two's whole-list verbs, in the order they stand, the last going
/// first where the line is short of room.
#[derive(Clone, Copy)]
enum Verb {
    Play,
    QueueAll,
    Shuffle,
}

const VERBS: [Verb; 3] = [Verb::Play, Verb::QueueAll, Verb::Shuffle];

impl Verb {
    /// Its word.
    fn words(self) -> String {
        match self {
            Verb::Play => t!("gui.bar.play"),
            Verb::QueueAll => t!("gui.bar.queue"),
            Verb::Shuffle => t!("gui.shuffle_word"),
        }
        .to_string()
    }

    /// Its mark's box: play's and queue all's 10 points, shuffle's 12
    /// (Main.dc.html:84, 87, 90).
    fn mark_w(self) -> f32 {
        if let Verb::Shuffle = self { 12.0 } else { 10.0 }
    }

    /// What a press on it does, the key its tooltip names, and what egui
    /// keeps it by.
    fn works(self) -> (Act, &'static str, &'static str) {
        match self {
            Verb::Play => (Act::BarPlay, "p", "library-files-play"),
            Verb::QueueAll => (Act::BarQueueAll, "A", "library-files-queue-all"),
            Verb::Shuffle => (Act::BarShuffle, "S", "library-files-shuffle"),
        }
    }

    /// Its mark in `ink`, centred on `at`: play's triangle, queue all's
    /// plus, shuffle's arrows stroked for their 12 points.
    fn mark(self, ui: &Ui, at: Pos2, ink: Color32) {
        match self {
            Verb::Play => studio::icon(ui, at, Icon::Play, ink),
            Verb::QueueAll => studio::icon(ui, at, Icon::AddAll, ink),
            Verb::Shuffle => studio::mark_sized(ui, at, Mark::Shuffle, self.mark_w(), ink),
        }
    }
}

/// The pass as the room's pieces draw it, and what it gave.
struct Pen<'a> {
    ui: &'a Ui,
    cx: &'a FilesCx<'a>,
    at: Geom,
    out: FilesShown,
}

impl Pen<'_> {
    /// Where line one's words stand centred: their capitals on its middle.
    fn one(&self) -> f32 {
        studio::caps_mid(self.ui, self.at.line_one, &body(WORDS))
    }

    /// Where line two's words stand centred, likewise.
    fn two(&self) -> f32 {
        studio::caps_mid(self.ui, self.at.line_two, &body(WORDS))
    }

    /// Line one with no session: "Files" alone, dim, at the room's left.
    fn alone(&self) {
        let (at, pal) = (self.at, self.cx.pal);
        let room = at.right - IN - at.left;
        studio::text(self.ui, pos2(at.left, self.one()), &t!("gui.nav.files"), body(WORDS), pal.dim, room, Align2::LEFT_CENTER);
    }

    /// Line one: back where Files has somewhere to go, the crumb after it
    /// (at the room's left without it), the door's word 24 after the crumb
    /// where it stands, the count at the right. Short of room, measured in
    /// points (D-S2-18): with the door the count goes first, then the crumb
    /// is cut from its left, to 96 points at the least, then the door's line
    /// gives way to the plain one; on the plain line the count stands and the
    /// crumb is cut 16 before it. With no count, while a folder lists, the
    /// line is laid out as though the count had already gone (Q-S2-4).
    fn head(&mut self, head: &Head) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        if head.back {
            self.back();
        }
        let x0 = if head.back { at.left + BACK + BACK_GAP } else { at.left };
        let path = studio::one_line(head.path);
        let count = head.count.as_deref().map(|count| studio::figured(count, &[], body(WORDS), mono(FIGURES), pal.dim));
        let count_w = count.as_deref().map(|runs| studio::runs_width(ui, runs));
        let whole = width(ui, &crumb(&path, pal));
        match self.lay_one(head.door.as_ref(), x0, whole, count_w) {
            One::Door { word, crumb, count: stands } => {
                self.crumb(&path, x0, crumb);
                if let Some(door) = &head.door {
                    self.door(door, word);
                }
                if let Some(runs) = count.filter(|_| stands) {
                    self.count(&runs);
                }
            }
            One::Plain { crumb } => {
                self.crumb(&path, x0, crumb);
                if let Some(runs) = count {
                    self.count(&runs);
                }
            }
        }
    }

    /// How line one stands with a crumb `whole` points wide from `x0`, a
    /// count `count` wide, and the door's spot where it is shown. The word's
    /// room is the semibold's, so a hover never puts the count out.
    fn lay_one(&self, door: Option<&SpotWords>, x0: f32, whole: f32, count: Option<f32>) -> One {
        let right = self.at.right - IN;
        let count_left = count.map(|w| right - w);
        if let Some(door) = door {
            let word_w = door_width(self.ui, door);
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
    fn back(&mut self) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let slot = egui::Rect::from_x_y_ranges(at.left..=at.left + BACK, at.line_one);
        let response = self.control(slot, Id::new("library-files-back"), Act::BarBack);
        let hot = self.cx.gate.hot(response.as_ref());
        studio::icon_look(ui, slot, Icon::Back, pal.dim, hot, pal);
        if let Some(response) = response.filter(|_| hot) {
            self.tip(&response, &t!("gui.bar.back_tip"));
        }
    }

    /// The crumb from `x`, cut to `room` points ([`cut_crumb`]), in the
    /// body's 13 points: its words dim, its leaf soft, its step the kit's
    /// small pointer with its middle on the capitals', as the board centres
    /// it on the line. It takes no press.
    fn crumb(&self, path: &str, x: f32, room: f32) {
        let (ui, pal) = (self.ui, self.cx.pal);
        let (mid, end) = (self.one(), x + room);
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
    fn door(&mut self, door: &SpotWords, x: f32) {
        let (ui, pal) = (self.ui, self.cx.pal);
        let w = door_width(ui, door);
        let rect = egui::Rect::from_x_y_ranges(x..=x + w, self.at.line_one);
        let response = door.act.clone().and_then(|act| self.control(rect, Id::new("library-files-door"), act));
        let hot = self.cx.gate.hot(response.as_ref());
        let tone = match door.tone {
            SpotTone::Accent => pal.accent,
            SpotTone::Ok => pal.ok,
            SpotTone::Gold => pal.gold,
        };
        let (ink, font) = if hot { (pal.text, strong(WORDS)) } else { (tone, body(WORDS)) };
        let mid = self.one();
        let mut from = x;
        if door.ticked {
            studio::check(ui, pos2(from + TICK / 2.0, studio::led_mid(ui, mid, &body(WORDS), false)), ink);
            from += TICK + TICK_GAP;
        }
        studio::text(ui, pos2(from, mid), &door.words, font, ink, x + w - from + 1.0, Align2::LEFT_CENTER);
    }

    /// The count, its figures in the monospace, dim, ending 8 in from the
    /// room's right on line one's baseline. It takes no press.
    fn count(&self, runs: &[Run]) {
        let ui = self.ui;
        let baseline = self.one() + studio::centred_baseline(ui, WORDS);
        studio::runs_on(ui, self.at.right - IN, baseline, runs, studio::runs_width(ui, runs) + 1.0, Align::Max);
    }

    /// Line two: the filter, and while the list holds tracks and the filter
    /// does not take the keys, the whole-list verbs.
    fn controls(&mut self, controls: &Controls) {
        if controls.live {
            self.open_field(controls);
            return;
        }
        let ends = if controls.filter.is_empty() { self.rest_field() } else { self.chip(controls.filter) };
        if controls.verbs {
            self.verbs(ends);
        }
    }

    /// The filter at rest: a field 120 points wide at the room's left, its
    /// magnifier and "filter" dim, its edge dim under the pointer. A press
    /// opens the filter, as `f` does. Its right edge.
    fn rest_field(&mut self) -> f32 {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let rect = egui::Rect::from_x_y_ranges(at.left..=at.left + FIELD_W, at.line_two);
        let id = Id::new("library-files-filter");
        let response = self.control(rect, id, Act::BarFilter);
        let hot = self.cx.gate.hot(response.as_ref());
        let word = t!("gui.bar.filter");
        studio::field_look(ui, id, rect, &Input::new("", 0).placeholder(&word), &AT_REST, hot, pal);
        if let Some(response) = response.filter(|_| hot) {
            self.tip(&response, &format!("{word} \u{2014} f"));
        }
        rect.max.x
    }

    /// The open filter: the whole line to 8 in, the accent's edge, the
    /// magnifier dim, what was typed in the text colour and what the input
    /// method composes underlined after it, windowed to the steady caret;
    /// before a letter the caret alone, with no placeholder (D-S2-30). The
    /// clear inside its right end. The keys work it: its words take no
    /// press and it has no look under the pointer, which shows the arrow.
    /// Its caret's foot goes to the host, where the input method floats.
    fn open_field(&mut self, controls: &Controls) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let rect = egui::Rect::from_x_y_ranges(at.left..=at.right - IN, at.line_two);
        let value = studio::one_line(controls.filter);
        let input = Input::new(&value, value.chars().count()).focused(true, controls.composition);
        self.out.caret = studio::field_look(ui, Id::new("library-files-filter"), rect, &input, &OPEN, false, pal);
        self.clear(rect.max.x - CLOSE_IN);
    }

    /// A filter kept (Enter): a box as wide as its words, the strong edge,
    /// the magnifier and the words in the accent's semibold, the words cut
    /// at 192 points (D-S2-19), the clear inside its right end. A press on
    /// the magnifier or the words opens the filter on them again, and the
    /// pointer there lights both in the text colour (D-S2-29); no tooltip.
    /// Its right edge.
    fn chip(&mut self, filter: &str) -> f32 {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let (left, line) = (at.left, at.line_two);
        let words = studio::one_line(filter);
        let font = strong(WORDS);
        let words_end = left + CHIP_WORDS_IN + studio::cut_width(ui, &words, font.clone(), CHIP_WORDS);
        let rect = egui::Rect::from_x_y_ranges(left..=words_end + CHIP_PAD + CLOSE + CLOSE_IN, line);
        ui.painter().rect_filled(rect, studio::square(), pal.ground);
        ui.painter().rect_stroke(rect, studio::square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
        // The board's button: the magnifier, the words and the room after
        // them, inside the edge.
        let target = egui::Rect::from_x_y_ranges(left + 1.0..=words_end + CHIP_PAD, line.min + 1.0..=line.max - 1.0);
        let response = self.control(target, Id::new("library-files-chip"), Act::BarFilter);
        let ink = if self.cx.gate.hot(response.as_ref()) { pal.text } else { pal.accent };
        studio::icon(ui, pos2(left + CHIP_GLASS + GLASS / 2.0, line.center()), Icon::Glass, ink);
        studio::text(ui, pos2(left + CHIP_WORDS_IN, self.two()), &words, font, ink, CHIP_WORDS, Align2::LEFT_CENTER);
        self.clear(rect.max.x - CLOSE_IN);
        rect.max.x
    }

    /// The clear, its slot ending at `end` inside a box on line two: dim, in
    /// the text colour under the pointer. A press lets the filter go, as Esc
    /// does.
    fn clear(&mut self, end: f32) {
        let (ui, line, pal) = (self.ui, self.at.line_two, self.cx.pal);
        let slot = egui::Rect::from_x_y_ranges(end - CLOSE..=end, line.min + CLOSE_IN..=line.max - CLOSE_IN);
        let response = self.control(slot, Id::new("library-files-clear"), Act::BarClear);
        let hot = self.cx.gate.hot(response.as_ref());
        studio::icon_look(ui, slot, Icon::Close, pal.dim, hot, pal);
        if let Some(response) = response.filter(|_| hot) {
            self.tip(&response, &t!("gui.bar.clear_tip"));
        }
    }

    /// The whole-list verbs, ending 8 in from the room's right, 4 apart.
    /// Where they would come within 16 points of `ends`, the filter's right
    /// edge, they go from the tail, shuffle first; play stays. Each is as
    /// wide as it stands in the semibold, so none moves when one lights.
    fn verbs(&mut self, ends: f32) {
        let ui = self.ui;
        let verbs: Vec<(Verb, String, f32)> = VERBS
            .iter()
            .map(|verb| {
                let words = verb.words();
                let w = VERB_PAD + verb.mark_w() + VERB_PAD + studio::width_of(ui, &words, strong(WORDS)) + VERB_PAD;
                (*verb, words, w)
            })
            .collect();
        let span = |n: usize| verbs[..n].iter().map(|(_, _, w)| w).sum::<f32>() + VERB_GAP * (n - 1) as f32;
        let right = self.at.right - IN;
        let mut n = verbs.len();
        while n > 1 && right - span(n) - ends < VERBS_ROOM {
            n -= 1;
        }
        let mut x = right - span(n);
        for (verb, words, w) in &verbs[..n] {
            self.verb(*verb, words, x, *w);
            x += w + VERB_GAP;
        }
    }

    /// `verb` in its box from `x`, `w` wide: its mark, then its word, play in
    /// the accent and the others dim; under the pointer in the text colour
    /// and the semibold, with the hand, never a fill. Its mark stands on the
    /// middle of the word's small letters.
    fn verb(&mut self, verb: Verb, words: &str, x: f32, w: f32) {
        let (ui, pal) = (self.ui, self.cx.pal);
        let (act, key, id) = verb.works();
        let rect = egui::Rect::from_x_y_ranges(x..=x + w, self.at.line_two);
        let response = self.control(rect, Id::new(id), act);
        let hot = self.cx.gate.hot(response.as_ref());
        let tone = if let Verb::Play = verb { pal.accent } else { pal.dim };
        let (ink, font) = if hot { (pal.text, strong(WORDS)) } else { (tone, body(WORDS)) };
        let mid = self.two();
        verb.mark(ui, pos2(x + VERB_PAD + verb.mark_w() / 2.0, studio::led_mid(ui, mid, &body(WORDS), false)), ink);
        let from = x + VERB_PAD + verb.mark_w() + VERB_PAD;
        studio::text(ui, pos2(from, mid), words, font, ink, x + w - from, Align2::LEFT_CENTER);
        if let Some(response) = response.filter(|_| hot) {
            self.tip(&response, &format!("{words} \u{2014} {key}"));
        }
    }

    /// The rows on view, whole rows of 20 points from 48 under the room's
    /// first row, short of the thumb's room whether it stands or not
    /// ([`ModelRows`]): each raised under the pointer and ringed under the
    /// keyboard's cursor, with its lead, its name and its length, and a
    /// track's verbs under the pointer. A press on a row does what Enter
    /// does there, to the entry the last pass drew in that slot, and to
    /// nothing where the folder's listing changed since (D-S2-8); a right
    /// press on a track's row opens its sheet. The thumb beside them while
    /// the list overflows. Where a filter left only `..`, the empty words on
    /// the row under it (Q-S2-3).
    fn rows(&mut self, rows: &Rows, path: &str) {
        let (ui, cx) = (self.ui, self.cx);
        let model = ModelRows {
            id: Id::new("library-files-rows"),
            band: self.at.rows,
            row_h: ROW_H,
            first: rows.first,
            visible: rows.visible,
            len: rows.entries.len(),
            cursor: rows.cursor,
            verbs: ROW_VERBS,
            gate: cx.gate,
        };
        let keyed = |index: usize| rows.entries.get(index).map_or(0, |entry| key(path, entry));
        let shown = model.show(ui, cx.pal, keyed, |_, look| self.row(rows, look));
        if let Some((at, index)) = shown.pressed {
            self.out.press = Some((at, Act::PaneRow(List::Files, index, RowVerb::Open)));
        }
        let track = |index: &usize| matches!(rows.entries.get(*index), Some(Entry::Track { .. }));
        if let Some((at, index)) = shown.context.filter(|(_, index)| track(index)) {
            self.out.context = Some((at, Act::More(Tab::Files, index)));
        }
        if let Some((at, first)) = shown.thumb.jump {
            self.out.press = Some((at, Act::ScrollTo(List::Files, first)));
        }
        self.out.plain.extend(shown.thumb.drag.map(|first| Act::ScrollTo(List::Files, first)));
        if rows.nothing_matched {
            self.nothing_matched();
        }
    }

    /// The row `look` of `rows`. Its spot first, where it was sensed, then
    /// its verbs': a dump names the verb on a verb's cells and the row on
    /// the rest of it (D-S2-27). The lead: the playing track's triangle in
    /// the ok green, a folder's outline dim, else nothing. The name 24 in:
    /// `..` dim, the playing track in the ok green, the rest in the text
    /// colour, and under the pointer or the cursor in the text colour and
    /// the semibold, the playing one in the green still (D-S2-14, D-S2-31).
    /// A track's length at the right, dim in the monospace, on the name's
    /// baseline (D-S2-13). Under the pointer a track that is not the
    /// cursor's, with no pick armed, offers its verbs in the length's place,
    /// the name cut 8 before them; else the name keeps room for the longest
    /// length, so that nothing moves as the pointer comes and goes.
    fn row(&mut self, rows: &Rows, look: &RowLook) {
        let Some(entry) = rows.entries.get(look.index) else { return };
        if look.sensed {
            self.out.spots.push((look.rect, Act::PaneRow(List::Files, look.index, RowVerb::Open)));
        }
        let (ui, pal, rect) = (self.ui, self.cx.pal, look.rect);
        let track = match entry {
            Entry::Track { track, .. } => Some(track),
            _ => None,
        };
        let playing = track.is_some_and(|track| rows.playing == Some(track.filepath.as_str()));
        let lit = look.hot || look.cursor;
        let verbs = track.is_some() && look.hot && !look.cursor && rows.verbs;

        let lead = pos2(rect.min.x + LEAD / 2.0, rect.center().y);
        if playing {
            // The triangle's ink runs from 2.5 before `at` to 3.5 after:
            // its middle on the slot's.
            studio::pointer(ui, lead - vec2(0.5, 0.0), pal.ok);
        } else if let Entry::Dir { .. } = entry {
            studio::icon(ui, lead, Icon::Folder, pal.dim);
        }

        let from = rect.min.x + NAME_IN;
        let mid = studio::caps_mid(ui, rect.y_range(), &body(WORDS));
        let time = track.and_then(|track| track.metadata.duration).map(bar::fmt_time).unwrap_or_default();
        let end = if verbs {
            verb_slot(rect, 0).min.x - NAME_CLEAR
        } else {
            let tail = studio::width_of(ui, &time, mono(FIGURES)).max(studio::width_of(ui, LONGEST, mono(FIGURES)));
            rect.max.x - IN - tail - NAME_CLEAR
        };
        let font = if lit || playing { strong(WORDS) } else { body(WORDS) };
        let ink = match entry {
            _ if playing => pal.ok,
            Entry::Parent if !lit => pal.dim,
            _ => pal.text,
        };
        // egui cuts a line at the whole point nearest the width it is asked
        // (its galley cache rounds it), and the figures' width leaves this
        // room a fraction: the whole points under it keep the name 8 before
        // its length in any face, never half a point nearer.
        let room = (end - from).floor();
        studio::text(ui, pos2(from, mid), &studio::one_line(entry.label()), font, ink, room, Align2::LEFT_CENTER);
        if verbs {
            self.row_verbs(look);
        } else if !time.is_empty() {
            let baseline = mid + studio::centred_baseline(ui, WORDS);
            let at = pos2(rect.max.x - IN, studio::mid_on(ui, baseline, FIGURES));
            studio::text(ui, at, &time, mono(FIGURES), pal.dim, rect.width(), Align2::RIGHT_CENTER);
        }
    }

    /// A track's verbs in the length's place, each in its slot ([`verb_slot`],
    /// kept by the row's place, [`RowLook::verb_id`]): dim, in the text
    /// colour under the pointer, with its tooltip after the dwell. A press on
    /// one does its verb to the entry the last pass drew on the row, or to
    /// nothing where that entry left its place ([`RowLook::pressed`]); the
    /// dumps list it for the entry there now.
    fn row_verbs(&mut self, look: &RowLook) {
        let (ui, pal) = (self.ui, self.cx.pal);
        for j in 0..ROW_VERBS {
            let (icon, act, tip) = row_verb(j, look.index);
            let pressed = look.pressed.map(|index| row_verb(j, index).1);
            let slot = verb_slot(look.rect, j);
            let response = self.control_for(slot, look.verb_id(j), act, pressed);
            let hot = self.cx.gate.hot(response.as_ref());
            studio::icon_look(ui, slot, icon, pal.dim, hot, pal);
            if let Some(response) = response.filter(|_| hot) {
                self.tip(&response, &tip);
            }
        }
    }

    /// The empty words, dim, at the room's left on the row under a lone
    /// `..`: a filter left only the way out of the folder, which alone would
    /// read as a list (Q-S2-3). Where the room holds one row, nowhere.
    fn nothing_matched(&self) {
        if let Some(line) = self.row_line(1) {
            self.words_on(line, &t!("gui.files.empty"), self.cx.pal.dim);
        }
    }

    /// While a folder lists, on the first row's line: the kit's searching
    /// shape, ten unlit segments at the room's left, and "listing…" in the
    /// accent after them, cut 8 in from the room's right (Rows.dc.html:139).
    fn listing(&self) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        if let Some(line) = self.row_line(0) {
            let mid = studio::caps_mid(ui, line, &body(WORDS));
            studio::searching_at(ui, pos2(at.left, mid), &t!("busy.listing"), at.right - IN - at.left, pal);
        }
    }

    /// A folder with nothing to show: the empty words, dim, on the first
    /// row's line (Rows.dc.html:153).
    fn empty(&self) {
        if let Some(line) = self.row_line(0) {
            self.words_on(line, &t!("gui.files.empty"), self.cx.pal.dim);
        }
    }

    /// What the room says while no session is up, where the Rows board
    /// puts it, a row higher than the cells (D-S2-24): "reaching…" in the
    /// accent while a connect is out; the server that would not answer in
    /// the gold, led by "! ", its hint dim under it, and Try again; with no
    /// server saved, the words saying so, dim, and Add a server, the way in.
    fn disconnected(&mut self, state: &servers::Disconnected) {
        let pal = self.cx.pal;
        let said = self.state_line(STATE_LINE);
        match state {
            servers::Disconnected::Reaching => self.words_on(said, &t!("busy.reaching"), pal.accent),
            servers::Disconnected::Offline { line, hint } => {
                self.words_on(said, line, pal.gold);
                self.words_on(self.state_line(STATE_HINT), hint, pal.dim);
                self.tall(&t!("gui.srv.retry"), "library-files-retry", Act::SrvRetry);
            }
            servers::Disconnected::NoServer { line } => {
                self.words_on(said, line, pal.dim);
                self.tall(&t!("gui.srv.add"), "library-files-add", Act::SrvAdd);
            }
        }
    }

    /// The kit's tall primary at the room's left, 76 under the top of its
    /// first row, as wide as its words want and no wider than the room
    /// less 8: its frame and its capitals in the accent, the hot accent and
    /// the hand under the pointer. A press does `act`. No tooltip: its words
    /// say it.
    fn tall(&mut self, label: &str, id: &str, act: Act) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let w = studio::tall_button_width(ui, label, true).min(at.right - IN - at.left);
        let rect = egui::Rect::from_min_size(pos2(at.left, at.top + STATE_BUTTON), vec2(w, studio::TALL_H));
        let response = self.control(rect, Id::new(id), act);
        let hot = self.cx.gate.hot(response.as_ref());
        studio::tall_button_look(ui, rect, label, true, hot, pal);
    }

    /// Row `k`'s line, 20 points from the rows' top down; none where the
    /// room does not hold that row.
    fn row_line(&self, k: usize) -> Option<Rangef> {
        let top = self.at.rows.min.y + ROW_H * k as f32;
        (k < self.at.fit).then(|| Rangef::new(top, top + ROW_H))
    }

    /// The 20-point line `down` under the top of the room's first row.
    fn state_line(&self, down: f32) -> Rangef {
        Rangef::new(self.at.top + down, self.at.top + down + ROW_H)
    }

    /// `words` in `ink` at the room's left on `line`, their capitals on its
    /// middle, cut with an ellipsis 8 in from the room's right.
    fn words_on(&self, line: Rangef, words: &str, ink: Color32) {
        let (ui, at) = (self.ui, self.at);
        let mid = studio::caps_mid(ui, line, &body(WORDS));
        studio::text(ui, pos2(at.left, mid), words, body(WORDS), ink, at.right - IN - at.left, Align2::LEFT_CENTER);
    }

    /// A control of the room's in `rect`, which does `act`: sensed where some
    /// of it is live ([`Gate::sense`]), its press of this pass taken there,
    /// and listed for the dumps.
    fn control(&mut self, rect: egui::Rect, id: Id, act: Act) -> Option<Response> {
        let pressed = Some(act.clone());
        self.control_for(rect, id, act, pressed)
    }

    /// [`Pen::control`] for a control whose press of this pass does
    /// `pressed`, what was on screen there as it came down, or nothing: a
    /// row's verb, whose entry may have moved or gone since.
    fn control_for(&mut self, rect: egui::Rect, id: Id, act: Act, pressed: Option<Act>) -> Option<Response> {
        let gate = self.cx.gate;
        let response = gate.sense(self.ui, rect, id)?;
        if let Some(press) = gate.took(self.ui, Some(&response)).zip(pressed) {
            self.out.press = Some(press);
        }
        self.out.spots.push((rect, act));
        Some(response)
    }

    /// The tooltip of the lit control `response`: its words alone, and
    /// " — key" after them while key hints are on (D-S2-22).
    fn tip(&mut self, response: &Response, words: &str) {
        let tip = studio::tip_keyed(self.ui, response, words, self.cx.key_hints, self.cx.since_key, self.cx.pal);
        self.out.tip = tip.shown.or(self.out.tip);
        self.out.wake = self.out.wake.into_iter().chain(tip.wake).min();
    }
}

#[cfg(test)]
mod tests;
