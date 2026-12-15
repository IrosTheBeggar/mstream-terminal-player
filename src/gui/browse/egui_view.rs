//! A browse room's face drawn by egui in the GUI's own window: what every
//! browse room of the Library's frame draws alike (src/gui/middle.rs). Files
//! draws by it, with a line one of its own (src/gui/files/egui_view.rs), and
//! so do the list rooms (src/gui/library/egui_view.rs) and an album's page
//! (src/gui/albums/egui_view.rs).
//!
//! The look is the canvas's (Main's CONTROLS and ROWS patterns, the
//! RoomHead, Rows, Density, Floor and Wide boards). The room stands in the
//! cells' columns, from the row over its first to the bar. Its bands are
//! measured in points from the top of its first row: line one round that
//! row, line two under it, then the rows, whole rows of 20 points down to
//! the bar ([`geom`]).
//!
//! Line two is the filter (a field at rest, the whole line while it takes
//! the keys, a chip once kept) and the whole-list verbs, which give way in
//! points, from the tail, as the cells' do; over a list of genres Genres'
//! switch stands in their place, and the chip gives way to it. What lights
//! under the pointer is measured in the semibold it lights in, so nothing
//! moves then. Under the two lines a room may keep lines of its own for a
//! strip; then stand the rows on view, or what the room says with none,
//! where the Rows board puts it: a folder listing, an empty one, or no
//! session (what every room says then, `servers::disconnected_view`).
//!
//! The model's list is the only scroll. The room's slot in the cells' draw
//! order windows the list once a frame by the rows this geometry holds
//! (`middle::room_slot`), and the face draws the window it is handed and
//! keeps no place of its own. A press does what the cells' does there, on
//! the press, and only on the cells the registry leaves the frame
//! (`studio::Gate`).
//!
//! Line one is each room's own. What more than one of them has on it, the way
//! back by name and the mood Filters' opener, is here, and so are the strips
//! that stand on the lines a room keeps: the moods' and the letters'.
//!
//! A room draws with the one [`Pen`]. Its own pieces are free functions over
//! it, never methods of a second `impl Pen`: two of one name, in two rooms'
//! modules, would clash.

use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use egui::{Align, Align2, Color32, FontId, Id, Pos2, Rangef, Response, Stroke, StrokeKind, Ui, pos2, vec2};
use ratatui::layout::Rect;
use rust_i18n::t;

use crate::api::types::GenreSource;
use crate::gui::albums::SongWords;
use crate::gui::cover::egui_view::Want;
use crate::gui::moods::{MoodAct, StripPart};
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::{
    self, FieldStyle, Gate, Icon, Input, LowSwitch, Mark, ModelRows, Pal, RowLook, Run, TargetsShown, Tip, body, mono, strong,
};
use crate::gui::{Act, List, RowVerb, bar, keep_doors, library, servers};
use crate::kit::STRIP_BUCKETS;
use crate::tui::app::{Entry, Tab};
use crate::tui::worker::LibraryNode;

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
/// y 80"), or the first line a room keeps for a strip, the rows under it;
/// how tall such a line is (Albums.dc.html:81, "y 80-100"); and each row
/// (ruling 1).
const ROWS_DOWN: f32 = 48.0;
const STRIP_H: f32 = 20.0;
const ROW_H: f32 = 20.0;

/// Every word of the room, and the figures of its count (Main.dc.html:70,
/// 74, 77).
pub(crate) const WORDS: f32 = 13.0;
pub(crate) const FIGURES: f32 = 12.0;
/// How far in from the room's right what ends there ends: the count, line
/// two's verbs, the open filter (Main.dc.html:65, 82; RoomHead.dc.html:97).
pub(crate) const IN: f32 = 8.0;
/// Back's slot, and the crumb that far after it (RoomHead.dc.html:42).
pub(crate) const BACK: f32 = 20.0;
pub(crate) const BACK_GAP: f32 = 4.0;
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
/// Genres' switch: the room either side of each of its words
/// (Lists.dc.html:159), the less they have where the filter at rest would
/// come too near it, and the least room it leaves the filter before it, as
/// the verbs do.
const SWITCH_PAD: f32 = 10.0;
const SWITCH_TIGHT: f32 = 6.0;
const SWITCH_ROOM: f32 = 16.0;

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
/// The room between a genre's name and its songs' number
/// (Lists.dc.html:171).
const NUMBER_GAP: f32 = 5.0;
/// The room between the column an album's numbers stand in and its titles
/// (D-S5-20).
const TITLE_GAP: f32 = 8.0;
/// The small pointer between the way back and what it leads back from: its
/// box, the room before it and the room after it (Artists.dc.html:190-197),
/// and how much of the line the three take.
const STEP_W: f32 = 7.0;
const STEP_BEFORE: f32 = 8.0;
const STEP_AFTER: f32 = 6.0;
pub(crate) const STEP: f32 = STEP_BEFORE + STEP_W + STEP_AFTER;
/// The mood strip's clear, and the room between the run and it
/// (Lists.dc.html:206-214).
const CLEAR: f32 = 20.0;
const CLEAR_GAP: f32 = 8.0;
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

/// The browse bar's line two.
pub(crate) struct Controls<'a> {
    /// What the filter holds.
    pub filter: &'a str,
    /// The filter takes the keys: the line is its field.
    pub live: bool,
    /// The list holds playable rows: play, queue all and shuffle stand.
    pub verbs: bool,
    /// The kind Genres' switch stands on, where its list offers the choice
    /// (`library::switch_on`). It stands where the verbs would, which a list
    /// of genres never has.
    pub switch: Option<GenreSource>,
    /// What the input method composes, before the caret; nothing under a
    /// modal, which holds the keys.
    pub composition: &'a str,
}

/// What stands under the two lines, and under those the room keeps for its
/// strips.
pub(crate) enum Body<'a> {
    /// No session: what every room says then (`servers::disconnected_view`).
    Disconnected(servers::Disconnected),
    /// The list is on its way, and nothing of it is on screen.
    Listing,
    /// The list holds nothing to show, and these words say so.
    Empty(Cow<'static, str>),
    Rows(Rows<'a>),
}

/// The rows on view: the model's window over its entries.
pub(crate) struct Rows<'a> {
    /// Whose rows they are: what their acts name.
    pub list: List,
    /// The entries drawn, and how many of the list's own are passed over
    /// before them (a root's hidden `..`): a press on one names it by its
    /// place in the list, its place here and those before.
    pub entries: &'a [Entry],
    pub skip: usize,
    /// The slot's window: the entry at the top of the view, and how many are
    /// on view, by their places here, as the cursor's is.
    pub first: usize,
    pub visible: usize,
    /// The keyboard's cursor, only while it holds it (`ListView::shown`).
    pub cursor: Option<usize>,
    /// The playing track's file.
    pub playing: Option<&'a str>,
    /// No pick is armed: a track under the pointer offers its verbs.
    pub verbs: bool,
    /// How an album's page says its songs; None anywhere else, where a song
    /// is its entry's label.
    pub songs: Option<SongWords>,
    /// A filter stands or types and only `..` survives it: the empty words go
    /// on the row under it.
    pub nothing_matched: bool,
}

/// What the face is handed besides the view.
pub(crate) struct BrowseCx<'a> {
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
pub(crate) struct BrowseShown {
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
    /// The covers a wall's cards want sharper, in the order they drew.
    pub wants: Vec<Want>,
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
    /// The lines the room keeps for its strips, 20 tall each from 48 under
    /// the top, whether one stands on them or not: none, the first, or both.
    pub strips: [Option<Rangef>; 2],
    /// The rows' band, from 48 under the top, or from the foot of the strips'
    /// lines, to the bar's, the room's left to its right; and how many whole
    /// rows of 20 points it holds.
    pub rows: egui::Rect,
    pub fit: usize,
}

/// The room's [`Geom`] for its `part` of the frame (its columns, from the row
/// over its first to the bar) on `cells`, with `strips` lines kept for its
/// strips, two at the most: the slot's, which windows the list by its `fit`,
/// and the pass's, so the two agree to the pixel. Its edges stand on the
/// cells' whole pixels, and its rows never reach past the bar, whatever size
/// the cells are.
pub(crate) fn geom(cells: Cells, part: Rect, strips: usize) -> Geom {
    let room = cells.rect(part);
    let top = cells.rect(Rect { y: part.y + 1, height: 1, ..part }).min.y;
    let strip = |k: usize| Rangef::new(top + ROWS_DOWN + STRIP_H * k as f32, top + ROWS_DOWN + STRIP_H * (k + 1) as f32);
    let strips = [0, 1].map(|k| (k < strips).then(|| strip(k)));
    let under = strips.iter().flatten().last().map_or(top + ROWS_DOWN, |line| line.max);
    let rows = egui::Rect::from_min_max(pos2(room.min.x, under.min(room.max.y)), room.max);
    Geom {
        left: room.min.x,
        right: room.max.x,
        top,
        line_one: Rangef::new(top - ONE_OVER, top + ONE_UNDER),
        line_two: Rangef::new(top + TWO_DOWN, top + TWO_DOWN + TWO_H),
        strips,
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

/// What names `entry` of the list at `place` from pass to pass, which a
/// press goes by ([`ModelRows::show`]): the place (a folder's path, the
/// library's node), the kind of row, and the file, the folder or the node it
/// stands for. `..` leads every list below a root: keyed by itself, a press
/// on it as a drill landed would climb out of what it just opened. A
/// genre's node carries its kind, so the same name in the other kind's list
/// is another row.
fn key(place: &impl Hash, entry: &Entry) -> u64 {
    let mut hasher = DefaultHasher::new();
    place.hash(&mut hasher);
    std::mem::discriminant(entry).hash(&mut hasher);
    match entry {
        Entry::Track { track, .. } => track.filepath.hash(&mut hasher),
        Entry::Dir { path, .. } => path.hash(&mut hasher),
        Entry::Node { node, .. } => keep_doors::hash_node(node, &mut hasher),
        other => other.label().hash(&mut hasher),
    }
    hasher.finish()
}

/// A genre's name and its songs' number, "(9)", in its row's words; None
/// for any other row, and for a genre the server gave no number. Told by
/// the genre's own name, which may itself end in brackets.
fn numbered(entry: &Entry) -> Option<(&str, &str)> {
    let Entry::Node { label, node: LibraryNode::Genre(name, _) } = entry else { return None };
    let number = label.strip_prefix(name.as_str())?.strip_prefix(' ')?;
    Some((name, number))
}

impl Rows<'_> {
    /// What a press on the row of entry `index` does, as Enter does there.
    fn open(&self, index: usize) -> Act {
        Act::PaneRow(self.list, self.skip + index, RowVerb::Open)
    }

    /// The sheet of the track at `index`, which a right press on its row
    /// opens.
    fn sheet(&self, index: usize) -> Act {
        Act::More(self.list.tab().unwrap_or(Tab::Files), self.skip + index)
    }

    /// Verb `j` of a track's row, in the order they stand: its icon, what a
    /// press on it does to the entry at `index`, and its tooltip worded whole
    /// with its key. Play now, add next, add to the end, and the sheet
    /// (Main.dc.html:117-129).
    fn verb(&self, j: usize, index: usize) -> (Icon, Act, String) {
        let verb = |verb| Act::PaneRow(self.list, self.skip + index, verb);
        let (icon, act, tip) = match j {
            0 => (Icon::Play, verb(RowVerb::Now), t!("gui.files.now_tip")),
            1 => (Icon::AddNext, verb(RowVerb::Next), t!("gui.files.next_tip")),
            2 => (Icon::Add, verb(RowVerb::Queue), t!("gui.files.queue_tip")),
            _ => (Icon::More, self.sheet(index), t!("gui.act.more_tip")),
        };
        (icon, act, tip.to_string())
    }
}

/// The slot of verb `j` on the row `rect`: [`VERB`] wide, the row's height,
/// the last [`VERB_END`] in from its end and each [`VERB_APART`] before the
/// next.
fn verb_slot(rect: egui::Rect, j: usize) -> egui::Rect {
    let right = rect.max.x - VERB_END - (ROW_VERBS - 1 - j) as f32 * (VERB + VERB_APART);
    egui::Rect::from_x_y_ranges(right - VERB..=right, rect.y_range())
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
            Verb::Play => (Act::BarPlay, "p", "library-bar-play"),
            Verb::QueueAll => (Act::BarQueueAll, "A", "library-bar-queue-all"),
            Verb::Shuffle => (Act::BarShuffle, "S", "library-bar-shuffle"),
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

/// Genres' switch as line two has room for it: its kinds' words, the kind
/// it stands on, the room either side of each word, and where it starts.
struct Kinds {
    words: [String; 3],
    on: usize,
    pad: f32,
    left: f32,
}

/// The pass as the room's pieces draw it, and what it gave.
pub(crate) struct Pen<'a> {
    pub(crate) ui: &'a Ui,
    pub(crate) cx: &'a BrowseCx<'a>,
    pub(crate) at: Geom,
    pub(crate) out: BrowseShown,
}

impl Pen<'_> {
    /// Where line one's words stand centred: their capitals on its middle.
    pub(crate) fn one(&self) -> f32 {
        studio::caps_mid(self.ui, self.at.line_one, &body(WORDS))
    }

    /// Where line two's words stand centred, likewise.
    pub(crate) fn two(&self) -> f32 {
        studio::caps_mid(self.ui, self.at.line_two, &body(WORDS))
    }

    /// Line one with no session: the room's `name` alone, dim, at its left.
    pub(crate) fn alone(&self, name: &str) {
        let (at, pal) = (self.at, self.cx.pal);
        let room = at.right - IN - at.left;
        studio::text(self.ui, pos2(at.left, self.one()), name, body(WORDS), pal.dim, room, Align2::LEFT_CENTER);
    }

    /// The count, its figures in the monospace, dim, ending 8 in from the
    /// room's right on line one's baseline. It takes no press.
    pub(crate) fn count(&self, runs: &[Run]) {
        let ui = self.ui;
        let baseline = self.one() + studio::centred_baseline(ui, WORDS);
        studio::runs_on(ui, self.at.right - IN, baseline, runs, studio::runs_width(ui, runs) + 1.0, Align::Max);
    }

    /// Line two: the filter; and while it does not take the keys, the
    /// whole-list verbs over a list that holds tracks, and Genres' switch
    /// over one that offers the choice.
    pub(crate) fn controls(&mut self, controls: &Controls) {
        if controls.live {
            self.open_field(controls);
            return;
        }
        let kinds = controls.switch.map(|on| self.kinds(on));
        let ends = if controls.filter.is_empty() {
            self.rest_field()
        } else {
            self.chip(controls.filter, kinds.as_ref().map(|kinds| kinds.left))
        };
        if controls.verbs {
            self.verbs(ends);
        }
        if let Some(kinds) = &kinds {
            self.switch(kinds);
        }
    }

    /// Genres' switch on the kind `on`, measured to end 8 in from the room's
    /// right. Its words have 10 points either side, or 6 where that would
    /// bring it within 16 points of the filter at rest, which cannot be cut.
    /// Decided by the filter at rest alone, it is one width beside a kept
    /// one too, which gives way to it ([`Pen::chip`]).
    fn kinds(&self, on: GenreSource) -> Kinds {
        let words = GenreSource::ALL.map(|kind| library::source_label(kind).to_string());
        let on = GenreSource::ALL.iter().position(|kind| *kind == on).unwrap_or(0);
        let left = |pad: f32| self.at.right - IN - LowSwitch { labels: &words, chosen: on, pad, tip: "" }.width(self.ui);
        let roomy = left(SWITCH_PAD) >= self.at.left + FIELD_W + SWITCH_ROOM;
        let pad = if roomy { SWITCH_PAD } else { SWITCH_TIGHT };
        let left = left(pad);
        Kinds { words, on, pad, left }
    }

    /// Genres' switch, the kit's low one ([`LowSwitch`]), on line two. A
    /// press on a kind asks for that list, on the one up too, which asks
    /// nothing again. One tooltip for the three, which names no key: the
    /// switch has none.
    fn switch(&mut self, kinds: &Kinds) {
        let tip = t!("gui.lib.genre_source_tip");
        let switch = LowSwitch { labels: &kinds.words, chosen: kinds.on, pad: kinds.pad, tip: &tip };
        let end = pos2(self.at.right - IN, self.at.line_two.center());
        let shown = switch.show(self.ui, self.cx.gate, Id::new("library-bar-switch"), end, self.cx.since_key, self.cx.pal);
        self.targets(shown, |place| Act::GenreSource(GenreSource::ALL[place]));
    }

    /// The filter at rest: a field 120 points wide at the room's left, its
    /// magnifier and "filter" dim, its edge dim under the pointer. A press
    /// opens the filter, as `f` does. Its right edge.
    fn rest_field(&mut self) -> f32 {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let rect = egui::Rect::from_x_y_ranges(at.left..=at.left + FIELD_W, at.line_two);
        let id = Id::new("library-bar-filter");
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
        self.out.caret = studio::field_look(ui, Id::new("library-bar-filter"), rect, &input, &OPEN, false, pal);
        self.clear(rect.max.x - CLOSE_IN);
    }

    /// A filter kept (Enter): a box as wide as its words, the strong edge,
    /// the magnifier and the words in the accent's semibold, the words cut
    /// at 192 points (D-S2-19), and before that where the box would come
    /// within 16 points of Genres' switch, which starts at `switch`; the
    /// clear inside its right end. A press on the magnifier or the words
    /// opens the filter on them again, and the pointer there lights both in
    /// the text colour (D-S2-29); no tooltip. Its right edge.
    fn chip(&mut self, filter: &str, switch: Option<f32>) -> f32 {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        let (left, line) = (at.left, at.line_two);
        let words = studio::one_line(filter);
        let font = strong(WORDS);
        // At the whole points under its room, where egui cuts.
        let after = CHIP_PAD + CLOSE + CLOSE_IN;
        let before = switch.map(|switch| (switch - SWITCH_ROOM - after - left - CHIP_WORDS_IN).floor());
        let room = before.map_or(CHIP_WORDS, |room| room.min(CHIP_WORDS));
        let words_end = left + CHIP_WORDS_IN + studio::cut_width(ui, &words, font.clone(), room);
        let rect = egui::Rect::from_x_y_ranges(left..=words_end + after, line);
        ui.painter().rect_filled(rect, studio::square(), pal.ground);
        ui.painter().rect_stroke(rect, studio::square(), Stroke::new(1.0, pal.edge_strong), StrokeKind::Inside);
        // The board's button: the magnifier, the words and the room after
        // them, inside the edge.
        let target = egui::Rect::from_x_y_ranges(left + 1.0..=words_end + CHIP_PAD, line.min + 1.0..=line.max - 1.0);
        let response = self.control(target, Id::new("library-bar-chip"), Act::BarFilter);
        let ink = if self.cx.gate.hot(response.as_ref()) { pal.text } else { pal.accent };
        studio::icon(ui, pos2(left + CHIP_GLASS + GLASS / 2.0, line.center()), Icon::Glass, ink);
        studio::text(ui, pos2(left + CHIP_WORDS_IN, self.two()), &words, font, ink, room, Align2::LEFT_CENTER);
        self.clear(rect.max.x - CLOSE_IN);
        rect.max.x
    }

    /// The clear, its slot ending at `end` inside a box on line two: dim, in
    /// the text colour under the pointer. A press lets the filter go, as Esc
    /// does.
    fn clear(&mut self, end: f32) {
        let (ui, line, pal) = (self.ui, self.at.line_two, self.cx.pal);
        let slot = egui::Rect::from_x_y_ranges(end - CLOSE..=end, line.min + CLOSE_IN..=line.max - CLOSE_IN);
        let response = self.control(slot, Id::new("library-bar-clear"), Act::BarClear);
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
    pub(crate) fn verbs(&mut self, ends: f32) {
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

    /// The rows on view, whole rows of 20 points down the rows' band
    /// ([`Geom::rows`]), short of the thumb's room whether it stands or not
    /// ([`ModelRows`]): each raised under the pointer and ringed under the
    /// keyboard's cursor, with its lead, its name and its length, and a
    /// track's verbs under the pointer. A press on a row does what Enter
    /// does there, to the entry the last pass drew in that slot, and to
    /// nothing where the list at `place` changed since, or another stands
    /// there (D-S2-8); a right press on a track's row opens its sheet. The
    /// thumb beside them while the list overflows. Where a filter left only
    /// `..`, the empty words on the row under it (Q-S2-3).
    pub(crate) fn rows(&mut self, rows: &Rows, place: impl Hash) {
        let (ui, cx) = (self.ui, self.cx);
        let model = ModelRows {
            id: Id::new("library-rows").with(rows.list as u8),
            band: self.at.rows,
            row_h: ROW_H,
            first: rows.first,
            visible: rows.visible,
            len: rows.entries.len(),
            cursor: rows.cursor,
            verbs: ROW_VERBS,
            gate: cx.gate,
        };
        let widest = rows.songs.as_ref().and_then(|songs| songs.widest.as_deref());
        let column = widest.map_or(0.0, |number| studio::width_of(ui, number, mono(FIGURES)) + TITLE_GAP);
        let keyed = |index: usize| rows.entries.get(index).map_or(0, |entry| key(&place, entry));
        let shown = model.show(ui, cx.pal, keyed, |_, look| self.row(rows, look, column));
        if let Some((at, index)) = shown.pressed {
            self.out.press = Some((at, rows.open(index)));
        }
        let track = |index: &usize| matches!(rows.entries.get(*index), Some(Entry::Track { .. }));
        if let Some((at, index)) = shown.context.filter(|(_, index)| track(index)) {
            self.out.context = Some((at, rows.sheet(index)));
        }
        if let Some((at, first)) = shown.thumb.jump {
            self.out.press = Some((at, Act::ScrollTo(rows.list, first)));
        }
        self.out.plain.extend(shown.thumb.drag.map(|first| Act::ScrollTo(rows.list, first)));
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
    ///
    /// A step into the library (an artist, a genre) stands in a list of its
    /// own kind, which holds no track, so its name runs to 8 short of the
    /// row's end. A genre's keeps room there for its songs' number, dim in
    /// the monospace, 5 after the name's width in the semibold however the
    /// row stands, so it never moves (D-S4-15).
    ///
    /// On an album's page ([`Rows::songs`]) a song's name is its title, and
    /// its artist after it where he is not the album's ([`Pen::titled`]). They
    /// start `column` further in, past the numbers: each at its column's
    /// right, dim in the monospace however the row stands. `..` starts where
    /// names do.
    fn row(&mut self, rows: &Rows, look: &RowLook, column: f32) {
        let Some(entry) = rows.entries.get(look.index) else { return };
        if look.sensed {
            self.out.spots.push((look.rect, rows.open(look.index)));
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

        let song = rows.songs.as_ref().zip(track).map(|(songs, track)| songs.row(track));
        let from = rect.min.x + NAME_IN + if song.is_some() { column } else { 0.0 };
        let mid = studio::caps_mid(ui, rect.y_range(), &body(WORDS));
        let time = track.and_then(|track| track.metadata.duration).map(bar::fmt_time).unwrap_or_default();
        let numbered = numbered(entry);
        let label = song.as_ref().map(|song| song.title).or(numbered.map(|(name, _)| name));
        let name = studio::one_line(label.unwrap_or(entry.label()));
        let end = if verbs {
            verb_slot(rect, 0).min.x - NAME_CLEAR
        } else if let Entry::Node { .. } = entry {
            let number = numbered.map_or(0.0, |(_, number)| NUMBER_GAP + studio::width_of(ui, number, mono(FIGURES)));
            rect.max.x - IN - number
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
        match song.as_ref().and_then(|song| song.artist) {
            Some(artist) => self.titled(pos2(from, mid), (&name, font, ink), artist, room),
            None => {
                studio::text(ui, pos2(from, mid), &name, font, ink, room, Align2::LEFT_CENTER);
            }
        }
        let figures = studio::mid_on(ui, mid + studio::centred_baseline(ui, WORDS), FIGURES);
        if let Some(number) = song.as_ref().and_then(|song| song.number.as_deref()) {
            studio::text(ui, pos2(from - TITLE_GAP, figures), number, mono(FIGURES), pal.dim, column, Align2::RIGHT_CENTER);
        }
        if verbs {
            self.row_verbs(rows, look);
        } else if let Some((_, number)) = numbered {
            let after = from + studio::width_of(ui, &name, strong(WORDS)).min(room) + NUMBER_GAP;
            studio::text(ui, pos2(after, figures), number, mono(FIGURES), pal.dim, rect.width(), Align2::LEFT_CENTER);
        } else if !time.is_empty() {
            let at = pos2(rect.max.x - IN, figures);
            studio::text(ui, at, &time, mono(FIGURES), pal.dim, rect.width(), Align2::RIGHT_CENTER);
        }
    }

    /// A song's title from `at`, in its face and ink, and after it the artist
    /// an album's page names beside it, " · Orbit", dim in the regular however
    /// the row stands. It starts where the title ends in the semibold, or in
    /// the regular where that is the wider (a script the two faces find in
    /// different fonts), so it does not move as the row lights. Where the
    /// title leaves it no room for its dot and a mark, the two are one line
    /// cut at `room`, and the mark after the title says there is more.
    fn titled(&self, at: Pos2, (title, font, ink): (&str, FontId, Color32), artist: &str, room: f32) {
        let (ui, pal) = (self.ui, self.cx.pal);
        let artist = format!(" · {}", studio::one_line(artist));
        let after = studio::width_of(ui, title, strong(WORDS)).max(studio::width_of(ui, title, body(WORDS)));
        if after + studio::width_of(ui, " · \u{2026}", body(WORDS)) > room {
            studio::runs(ui, at, &[(title.into(), font, ink), (artist, body(WORDS), pal.dim)], room, Align2::LEFT_CENTER);
            return;
        }
        studio::text(ui, at, title, font, ink, after + 1.0, Align2::LEFT_CENTER);
        studio::text(ui, at + vec2(after, 0.0), &artist, body(WORDS), pal.dim, (room - after).floor(), Align2::LEFT_CENTER);
    }

    /// A track's verbs in the length's place, each in its slot ([`verb_slot`],
    /// kept by the row's place, [`RowLook::verb_id`]): dim, in the text
    /// colour under the pointer, with its tooltip after the dwell. A press on
    /// one does its verb to the entry the last pass drew on the row, or to
    /// nothing where that entry left its place ([`RowLook::pressed`]); the
    /// dumps list it for the entry there now.
    fn row_verbs(&mut self, rows: &Rows, look: &RowLook) {
        let (ui, pal) = (self.ui, self.cx.pal);
        for j in 0..ROW_VERBS {
            let (icon, act, tip) = rows.verb(j, look.index);
            let pressed = look.pressed.map(|index| rows.verb(j, index).1);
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

    /// While a list is on its way: "listing…" ([`Pen::searching`]).
    pub(crate) fn listing(&self) {
        self.searching(&t!("busy.listing"));
    }

    /// While what the room shows is on its way, on the first row's line: the
    /// kit's searching shape, ten unlit segments at the room's left, and
    /// `words` in the accent after them, cut 8 in from the room's right
    /// (Rows.dc.html:139).
    pub(crate) fn searching(&self, words: &str) {
        let (ui, at, pal) = (self.ui, self.at, self.cx.pal);
        if let Some(line) = self.row_line(0) {
            let mid = studio::caps_mid(ui, line, &body(WORDS));
            studio::searching_at(ui, pos2(at.left, mid), words, at.right - IN - at.left, pal);
        }
    }

    /// A list with nothing to show: the room's `words` for it, dim, on the
    /// first row's line (Rows.dc.html:153).
    pub(crate) fn empty(&self, words: &str) {
        if let Some(line) = self.row_line(0) {
            self.words_on(line, words, self.cx.pal.dim);
        }
    }

    /// What the room says while no session is up, where the Rows board
    /// puts it (D-S2-24): "reaching…" in the accent while a connect is out; the server that would not answer in
    /// the gold, led by "! ", its hint dim under it, and Try again; with no
    /// server saved, the words saying so, dim, and Add a server, the way in.
    pub(crate) fn disconnected(&mut self, state: &servers::Disconnected) {
        let pal = self.cx.pal;
        let said = self.state_line(STATE_LINE);
        match state {
            servers::Disconnected::Reaching => self.words_on(said, &t!("busy.reaching"), pal.accent),
            servers::Disconnected::Offline { line, hint } => {
                self.words_on(said, line, pal.gold);
                self.words_on(self.state_line(STATE_HINT), hint, pal.dim);
                self.tall(&t!("gui.srv.retry"), "library-bar-retry", Act::SrvRetry);
            }
            servers::Disconnected::NoServer { line } => {
                self.words_on(said, line, pal.dim);
                self.tall(&t!("gui.srv.add"), "library-bar-add", Act::SrvAdd);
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
    pub(crate) fn row_line(&self, k: usize) -> Option<Rangef> {
        let top = self.at.rows.min.y + ROW_H * k as f32;
        (k < self.at.fit).then(|| Rangef::new(top, top + ROW_H))
    }

    /// The 20-point line `down` under the top of the room's first row.
    pub(crate) fn state_line(&self, down: f32) -> Rangef {
        Rangef::new(self.at.top + down, self.at.top + down + ROW_H)
    }

    /// `words` in `ink` at the room's left on `line`, their capitals on its
    /// middle, cut with an ellipsis 8 in from the room's right.
    pub(crate) fn words_on(&self, line: Rangef, words: &str, ink: Color32) {
        let (ui, at) = (self.ui, self.at);
        let mid = studio::caps_mid(ui, line, &body(WORDS));
        studio::text(ui, pos2(at.left, mid), words, body(WORDS), ink, at.right - IN - at.left, Align2::LEFT_CENTER);
    }

    /// A control of the room's in `rect`, which does `act`: sensed where some
    /// of it is live ([`Gate::sense`]), its press of this pass taken there,
    /// and listed for the dumps.
    pub(crate) fn control(&mut self, rect: egui::Rect, id: Id, act: Act) -> Option<Response> {
        let pressed = Some(act.clone());
        self.control_for(rect, id, act, pressed)
    }

    /// [`Pen::control`] for a control whose press of this pass does
    /// `pressed`, what was on screen there as it came down, or nothing: a
    /// row's verb, whose entry may have moved or gone since.
    pub(crate) fn control_for(&mut self, rect: egui::Rect, id: Id, act: Act, pressed: Option<Act>) -> Option<Response> {
        let gate = self.cx.gate;
        let response = gate.sense(self.ui, rect, id)?;
        if let Some(press) = gate.took(self.ui, Some(&response)).zip(pressed) {
            self.out.press = Some(press);
        }
        self.out.spots.push((rect, act));
        Some(response)
    }

    /// What a piece of the kit's with several targets gave (the letters, a
    /// low switch): its press and its targets, each with the act `acts`
    /// makes of what it lands on, and its tooltip.
    pub(crate) fn targets(&mut self, shown: TargetsShown, acts: impl Fn(usize) -> Act) {
        if let Some((at, lands)) = shown.pressed {
            self.out.press = Some((at, acts(lands)));
        }
        self.out.spots.extend(shown.targets.into_iter().map(|(rect, lands)| (rect, acts(lands))));
        self.tipped(shown.tip);
    }

    /// The tooltip of the lit control `response`: its words alone, and
    /// " — key" after them while key hints are on (D-S2-22).
    pub(crate) fn tip(&mut self, response: &Response, words: &str) {
        self.tipped(studio::tip_keyed(self.ui, response, words, self.cx.key_hints, self.cx.since_key, self.cx.pal));
    }

    /// The room shows `tip`, or waits for it.
    fn tipped(&mut self, tip: Tip) {
        self.out.tip = tip.shown.or(self.out.tip);
        self.out.wake = self.out.wake.into_iter().chain(tip.wake).min();
    }
}

// ── What some of the rooms share: the way back by name, and the strips ─────
//
// A room hands each of these a name of its own for its controls (`room`, or
// an id made from it). A press is a control's by the box the last pass laid
// it out in, so under one name a press on a room's way back or on one of
// its letters would be the next room's, where a drill or the nav brought
// that up under the hand.

/// The way back at the room's left, one button: the kit's chevron in back's
/// slot and `word`, where it goes, after it, both dim, and in the text
/// colour, the word in the semibold, under the pointer. A press goes back,
/// as `h` does. No tooltip: the word says it. `short` of room it is its
/// chevron alone. Its right edge, which lighting it does not move.
pub(crate) fn way_back(pen: &mut Pen, id: Id, word: &str, short: bool) -> f32 {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let word = studio::one_line(word);
    let slot = egui::Rect::from_x_y_ranges(at.left..=at.left + BACK, at.line_one);
    let from = slot.max.x + BACK_GAP;
    let rect = if short { slot } else { slot.with_max_x(from + studio::width_of(ui, &word, strong(WORDS))) };
    let response = pen.control(rect, id, Act::LibBack);
    let hot = pen.cx.gate.hot(response.as_ref());
    studio::icon_look(ui, slot, Icon::Back, pal.dim, hot, pal);
    if !short {
        lit_word(pen, &word, rect.with_min_x(from), hot);
    }
    rect.max.x
}

/// The small solid pointer after the way back, whose right edge is at
/// `after`, in the text colour: where what stands on the line after it
/// starts.
pub(crate) fn step(pen: &Pen, after: f32) -> f32 {
    let middle = studio::led_mid(pen.ui, pen.one(), &body(WORDS), true);
    let from = after + STEP_BEFORE;
    studio::small_pointer(pen.ui, pos2(from + STEP_W / 2.0, middle), pen.cx.pal.text);
    from + STEP_W + STEP_AFTER
}

/// The mood Filters' opener from `x` on line one: its word dim, in the text
/// colour and the semibold under the pointer, with the hand and no fill. A
/// press opens the Filters, the keyboard's hand stowed. No tooltip: the word
/// says it (clause 31).
pub(crate) fn opener(pen: &mut Pen, room: &str, x: f32) {
    let word = t!("gui.moods.mood");
    let rect = egui::Rect::from_x_y_ranges(x..=x + studio::width_of(pen.ui, &word, strong(WORDS)), pen.at.line_one);
    let response = pen.control(rect, Id::new(room).with("mood"), Act::Mood(MoodAct::Open { key: false }));
    lit_word(pen, &word, rect, pen.cx.gate.hot(response.as_ref()));
}

/// `word` from the left of `rect`, its box on line one, as wide as it stands
/// in the semibold: dim, and in the text colour and the semibold while
/// `hot`.
fn lit_word(pen: &Pen, word: &str, rect: egui::Rect, hot: bool) {
    let pal = pen.cx.pal;
    let (ink, font) = if hot { (pal.text, strong(WORDS)) } else { (pal.dim, body(WORDS)) };
    studio::text(pen.ui, pos2(rect.min.x, pen.one()), word, font, ink, rect.width() + 1.0, Align2::LEFT_CENTER);
}

/// The strips that stand, on the lines the room keeps for them
/// ([`Geom::strips`]): the moods' on the first (the Lists board), and the
/// letters' on the next, or on the first while no mood stands (the Artists,
/// Albums and Moods boards). A line whose strip does not stand is blank
/// ground, and takes no press. A press on a letter does `jumps` to the place
/// of the first of it.
pub(crate) fn strips(pen: &mut Pen, room: &str, mood: Option<&[(String, StripPart)]>, letters: Option<&Letters>, jumps: impl Fn(usize) -> Act) {
    let mut lines = pen.at.strips.into_iter().flatten();
    if let Some(run) = mood
        && let Some(line) = lines.next()
    {
        mood_strip(pen, room, line, run);
    }
    if let Some(letters) = letters
        && let Some(line) = lines.next()
    {
        letter_strip(pen, room, line, letters, jumps);
    }
}

/// The standing moods' strip on `line` (clause 35): `run` from the room's
/// left, the moods and tags in the ok green, the level's word in the text
/// colour, the separators dim, and the clear 8 after it. The run is one
/// press, which opens the Filters, and under the pointer all of it is in the
/// text colour and the semibold, with the hand; the clear is dim, in the
/// text colour under the pointer, never a fill, and a press on it lets every
/// mood go. The run's box is as wide as the run in the semibold, so the clear
/// stands still, and so is told whether it is too long for the room: then it
/// is cut with an ellipsis, the clear ends 8 in from the room's right, and
/// the run's tooltip is all of it. Neither has a tooltip else. Where the two
/// faces find a script in different fonts the regular may be the wider, and
/// both go by it: measured by the semibold alone, the run at rest was cut
/// with room beside it and nothing to say so.
fn mood_strip(pen: &mut Pen, room: &str, line: Rangef, run: &[(String, StripPart)]) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let tone = |part: &StripPart| match part {
        StripPart::Mood => pal.ok,
        StripPart::Level => pal.text,
        StripPart::Sep => pal.dim,
    };
    let rest: Vec<Run> = run.iter().map(|(words, part)| (words.clone(), body(WORDS), tone(part))).collect();
    let lit: Vec<Run> = run.iter().map(|(words, _)| (words.clone(), strong(WORDS), pal.text)).collect();
    let limit = at.right - IN - CLEAR - CLEAR_GAP - at.left;
    let whole = studio::runs_width(ui, &lit).max(studio::runs_width(ui, &rest));
    let cut = whole > limit;
    let rect = egui::Rect::from_x_y_ranges(at.left..=at.left + whole.min(limit), line);
    let response = pen.control(rect, Id::new(room).with("strip"), Act::Mood(MoodAct::Open { key: false }));
    let hot = pen.cx.gate.hot(response.as_ref());
    // Cut at the whole points under its room, where egui cuts.
    let words = if cut { limit.floor() } else { whole + 1.0 };
    let mid = studio::caps_mid(ui, line, &body(WORDS));
    studio::runs(ui, pos2(at.left, mid), if hot { &lit } else { &rest }, words, Align2::LEFT_CENTER);
    if let Some(response) = response.filter(|_| hot && cut) {
        pen.tip(&response, &run.iter().map(|(words, _)| words.as_str()).collect::<String>());
    }

    let slot = egui::Rect::from_x_y_ranges(rect.max.x + CLEAR_GAP..=rect.max.x + CLEAR_GAP + CLEAR, line);
    let response = pen.control(slot, Id::new(room).with("clear"), Act::Mood(MoodAct::Drop));
    studio::icon_look(ui, slot, Icon::Close, pal.dim, pen.cx.gate.hot(response.as_ref()), pal);
}

/// What a room's letters stand for: those something on its list starts
/// with, and the first such of each, by its place among what is drawn
/// (`kit::letter_index`).
pub(crate) struct Letters {
    pub present: [bool; STRIP_BUCKETS],
    pub first_of: [usize; STRIP_BUCKETS],
}

/// The letters on `line` (clauses 10–13), the kit's ([`studio::letters`]),
/// from the room's left to 8 in from its right. A press does `jumps` to the
/// place of the first of the letter it lands on.
fn letter_strip(pen: &mut Pen, room: &str, line: Rangef, letters: &Letters, jumps: impl Fn(usize) -> Act) {
    let strip = egui::Rect::from_x_y_ranges(pen.at.left..=pen.at.right - IN, line);
    let id = Id::new(room).with("letters");
    let shown = studio::letters(pen.ui, pen.cx.gate, id, strip, &letters.present, pen.cx.since_key, pen.cx.pal);
    pen.targets(shown, |bucket| jumps(letters.first_of[bucket]));
}

#[cfg(test)]
pub(crate) mod tests;
