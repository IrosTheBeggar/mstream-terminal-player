//! The queue panel drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): the rule
//! down its side, its head, the items on view with their covers, the verbs
//! of the item under the pointer, the keyboard's cursor, a grip's drag and
//! the thumb. What it says while nothing is queued, and the DJ's openers,
//! are a file of their own (queue/empty.rs).
//!
//! The look is the canvas's (Main's PATTERN: QUEUE PANEL, the Queue board's
//! crops, the Wide board; decisions D8 to D12 and D14). The panel stands in
//! the cells' columns. Its head is a row 20 points tall round the cells' row
//! 2: the title in small capitals, `clear` 12 points after it while
//! something is queued, and at the right how many tracks there are and how
//! long they play, which give way to `clear`; its words where Files' line
//! one beside it stands its own, at any size of the cells, so on that line's
//! baseline while no pick's banner stands.
//!
//! Under the head's rule come the items, as many as the cells fit. Each is
//! the cells' three rows tall and half a row higher than the cells set it:
//! the cover, then the title, the artist and the album on three 16-point
//! lines, and the length at the right of the last. The playing item is told
//! by the ok green and the semibold, as in the cells, and a DJ's pick by a
//! dim badge before its title. The item under the pointer is raised and
//! shows its grip, its sheet's dots and its remove. The cursor rings its
//! item's title line. A grip drags its item from place to place, and that
//! item alone is raised. While the queue overflows a thumb stands beside
//! the items.
//!
//! The model's list is the only scroll: the face draws the window it is
//! handed (`queue::frame`) and keeps no place of its own, and the thumb asks
//! the model for the item it wants first. A press does what the cells'
//! registry does there, on the press, and only on the cells the registry
//! leaves the frame ([`Gate`]). What a held press does as the pointer moves
//! is reported only where it changes the model, for each act the host is
//! handed makes it draw again at once.
//!
//! Every id is a slot's (an item's place on view), never an item's. egui
//! finds what is under the pointer by the last pass's ids, so after a notch
//! of the wheel the item that came under a still pointer lights at once. And
//! it keeps a texture under each id for good (`studio::texture`), so a
//! slot's next cover must take the place of its last.

use std::borrow::Cow;
use std::collections::HashMap;
use std::time::Duration;

use egui::{Align, Align2, CursorIcon, Event, Id, PointerButton, Pos2, Rangef, Response, Ui, Vec2, pos2, vec2};
use ratatui::layout::Rect;
use rust_i18n::t;

use super::{PANEL_W, ROW_H, TOP, Window, empty};
use crate::gui::window::panel::Cells;
use crate::gui::window::studio::{self, Gate, Icon, Pal, body, mono, strong};
use crate::gui::{Act, List, bar, browse, cover, dj};
use crate::tui::app::Queued;
use crate::tui::art::Art;

/// How far the head's row reaches over the cells' row 2, and how far under
/// that row the head's rule stands.
const HEAD_OVER: f32 = 4.0;
/// How far under the top of row 3 the first item begins, half a cell row
/// over the cells' own.
const ITEMS_DOWN: f32 = 8.0;
/// The room the items leave at the panel's right while the queue overflows:
/// the thumb's 6 points and 10 before it.
const THUMB_ROOM: f32 = 16.0;
/// The head's `clear`: the size of its word, how tall its target stands, how
/// far after the title it starts, and the least room between it and the
/// count.
const CLEAR_SIZE: f32 = 12.5;
const CLEAR_H: f32 = 20.0;
const CLEAR_GAP: f32 = 12.0;
const COUNT_CLEAR: f32 = 16.0;
/// The size of the words of the room's line one, beside the head across the
/// panel's rule: while no pick's banner stands, Files' line one starts where
/// the head does, round row 2, and the two read as one line. The boards
/// flex-centre both in the band, within a fifth of a point of each other,
/// which on whole pixels is one baseline; the head's words stand on the
/// baseline that 13-point words standing by `caps_mid` on Files' line one's
/// band have, as the room's do. That band is the 20 points from the head's
/// top, whatever the cells' height. The head's own ends on row 2's foot, 19
/// points under its top on cells about 15 points tall, and words stood by
/// its middle came a pixel off the room's.
const ROOM_WORDS: f32 = 13.0;
/// An item's cover: its side, how far in from the item's corner it stands,
/// and its own corners, the desk's.
const COVER: f32 = 40.0;
const COVER_IN: f32 = 4.0;
const COVER_RADIUS: u8 = 3;
/// How far past the panel's left edge an item's words start, and how tall
/// each of its three lines is.
const WORDS_IN: f32 = 52.0;
const LINE: f32 = 16.0;
/// The words' sizes: the title's, the two lines' under it, and the lengths'
/// in the monospace.
const TITLE_SIZE: f32 = 13.0;
const SUB_SIZE: f32 = 12.5;
const TIME_SIZE: f32 = 12.0;
/// From the badge of a DJ's pick to its title.
const BADGE_GAP: f32 = 4.0;
/// How wide the remove is, which takes the length's place at the end of an
/// item's last line, and the least room between that line's words and it.
const REMOVE_W: f32 = 20.0;
const TAIL_GAP: f32 = 8.0;
/// How far before the grip the title of the item under the pointer ends.
const TITLE_CLEAR: f32 = 16.0;
/// The cursor's ring: how far before and after the title's words it reaches,
/// and how far over and under their line, for the letters' feet.
const RING_PAD: f32 = 4.0;
const RING_OVER: f32 = 1.0;

/// What the panel draws from: the model's own, none of it copied.
pub(crate) struct QueueView<'a> {
    /// The queue, and the covers its items name, by their files.
    pub items: &'a [Queued],
    pub art: &'a HashMap<String, Option<Art>>,
    /// The items on view and the keyboard's cursor (`queue::frame`); None
    /// while the queue is empty.
    pub window: Option<Window>,
    /// How many items the panel holds (`queue::fit`).
    pub fit: usize,
    /// The playing item.
    pub current: Option<usize>,
    /// The item a grip drags.
    pub dragging: Option<usize>,
    /// What the empty queue offers, while it is empty.
    pub empty: Option<dj::EmptyQueue>,
}

/// What the face is handed besides the view.
pub(crate) struct QueueCx<'a> {
    /// Where the grid's cells stand in points.
    pub cells: Cells,
    /// The panel's part of the frame, in cells: the grid's last 34 columns,
    /// from the panel's rule on, from row 1 to the bar's top.
    pub part: Rect,
    /// What the pointer works of the frame this pass.
    pub gate: &'a Gate<'a>,
    /// The time since the last key, which hides a tooltip for the dwell.
    pub since_key: Option<Duration>,
    pub pal: &'a Pal,
}

/// What one run of the face did.
#[derive(Default)]
pub(crate) struct QueueShown {
    /// This pass's primary press, where a control of the panel's took it,
    /// with its act: taken on the press, as the cells take it.
    pub press: Option<(Pos2, Act)>,
    /// A right press of this pass on an item, with the sheet it opens.
    pub context: Option<(Pos2, Act)>,
    /// What a held press asks of the model as the pointer moves, each only
    /// where it would change it.
    pub plain: Vec<Act>,
    /// Every control but the thumb, where it stands and what a press on it
    /// does, in the order they stack, for the script's dumps. A press on the
    /// thumb's track does another thing on every point of it.
    pub spots: Vec<(egui::Rect, Act)>,
    /// The tooltip's box, while one shows, or how long until one does.
    pub tip: Option<egui::Rect>,
    pub wake: Option<Duration>,
    /// Where the empty queue's Recently played chip stands.
    pub recent_chip: Option<egui::Rect>,
}

/// Where the panel's pieces stand, in points: its edges are the cells', the
/// rest is measured from them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geom {
    /// The left edge of the rule down the panel's side.
    pub rule_x: f32,
    /// The panel's words and items, from the head's top to the bar's.
    pub panel: egui::Rect,
    /// The head's row, and the top of the rule under it.
    pub head: egui::Rect,
    pub head_rule_y: f32,
    /// Where the items end: before the thumb's room while the queue
    /// overflows, and while they keep it ([`keep_thumb_room`]); else at the
    /// panel's edge.
    pub items_right: f32,
    /// The thumb's track beside the items, while the queue overflows.
    pub track: Option<egui::Rect>,
}

/// The panel's [`Geom`] in `part`, for a queue of `len` items in a panel
/// that holds `fit`. Its columns are the cells': the words from 32 before
/// the grid's right edge to one before it, the rule two before the words.
pub(crate) fn geom(cells: Cells, part: Rect, window: Option<Window>, len: usize, fit: usize) -> Geom {
    let column = |from_right: u16| cells.rect(Rect { x: part.right().saturating_sub(from_right), y: part.y, width: 1, height: 1 }).min.x;
    let (left, right) = (column(PANEL_W), column(1));
    // Row 2, the cells' head.
    let row = cells.rect(Rect { x: part.x, y: cells.grid.y + TOP - 2, width: part.width, height: 1 });
    let top = row.min.y - HEAD_OVER;
    let overflow = window.is_some() && len > fit;
    let track = fit.checked_sub(1).filter(|_| overflow).map(|last| {
        egui::Rect::from_min_max(pos2(right - studio::THUMB_W, rows(cells, 0).min), pos2(right, rows(cells, last).max))
    });
    Geom {
        rule_x: column(PANEL_W + 2),
        panel: egui::Rect::from_min_max(pos2(left, top), pos2(right, cells.rect(part).max.y)),
        head: egui::Rect::from_min_max(pos2(left, top), pos2(right, row.max.y)),
        head_rule_y: row.max.y + HEAD_OVER,
        items_right: if overflow { right - THUMB_ROOM } else { right },
        track,
    }
}

/// The top and the foot of the item at slot `k`: three of the cells' rows,
/// from row 3 on, moved half a row down.
fn rows(cells: Cells, k: usize) -> Rangef {
    let y = cells.grid.y + TOP - 1 + k as u16 * ROW_H;
    let at = cells.rect(Rect { x: cells.grid.x, y, width: cells.grid.width, height: ROW_H });
    Rangef::new(at.min.y + ITEMS_DOWN, at.max.y + ITEMS_DOWN)
}

/// The box of the item at slot `k`.
pub(crate) fn item_box(cells: Cells, geom: &Geom, k: usize) -> egui::Rect {
    egui::Rect::from_x_y_ranges(geom.panel.min.x..=geom.items_right, rows(cells, k))
}

/// The item a grip drag at `at` is over, of a queue of `len`: the one on view
/// at that height, from the panel's rule rightward, where the cells follow
/// a drag too. None over the head or past the last item on view: a drag
/// there lands nowhere.
pub(crate) fn item_at(cells: Cells, geom: &Geom, window: Window, len: usize, at: Pos2) -> Option<usize> {
    if at.x < geom.rule_x {
        return None;
    }
    let k = (0..window.visible).find(|k| {
        let rows = rows(cells, *k);
        rows.min <= at.y && at.y < rows.max
    })?;
    Some(window.first + k).filter(|index| *index < len)
}

/// What an item offers under the pointer: its grip and its sheet's dots at
/// the end of its first line, its remove at the end of its last.
#[derive(Clone, Copy)]
enum Verb {
    Grip,
    More,
    Remove,
}

const VERBS: [Verb; 3] = [Verb::Grip, Verb::More, Verb::Remove];

impl Verb {
    /// What egui keeps the verb of slot `k` by.
    fn id(self, k: usize) -> Id {
        let name = match self {
            Verb::Grip => "library-queue-grip",
            Verb::More => "library-queue-more",
            Verb::Remove => "library-queue-remove",
        };
        Id::new(name).with(k)
    }

    /// Where it stands in the box of its item.
    fn slot(self, item: egui::Rect) -> egui::Rect {
        let (from_right, w, line) = match self {
            Verb::Grip => (40.0, 16.0, 0.0),
            Verb::More => (20.0, 20.0, 0.0),
            Verb::Remove => (REMOVE_W, REMOVE_W, 2.0),
        };
        egui::Rect::from_min_size(pos2(item.max.x - from_right, item.min.y + line * LINE), vec2(w, LINE))
    }

    /// Its icon, what a press on it does to item `index`, and its tooltip.
    fn works(self, index: usize) -> (Icon, Act, Cow<'static, str>) {
        match self {
            Verb::Grip => (Icon::Grip, Act::QueueGrip(index), t!("gui.queue.grip_tip")),
            Verb::More => (Icon::More, Act::QueueMore(index), t!("gui.act.more_tip")),
            Verb::Remove => (Icon::Remove, Act::QueueRemove(index), t!("gui.queue.remove_tip")),
        }
    }
}

/// How an item stands: whether it plays, whether the keyboard's cursor is on
/// it, whether the pointer is, and whether a grip drags it.
#[derive(Clone, Copy)]
struct Look {
    playing: bool,
    cursor: bool,
    hot: bool,
    dragged: bool,
}

/// Where the hand is while it holds the primary button down: the pointer's
/// place, or in the pass that hears the release the place it let go at, so
/// a last move that came with the release counts. None with no button down,
/// and in the pass of a press: its act is applied first, and what the hand
/// held before it is over.
fn held_at(ui: &Ui) -> Option<Pos2> {
    if studio::pass_press(ui).is_some() {
        return None;
    }
    ui.input(|i| {
        let let_go = i.events.iter().find_map(|event| match *event {
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => Some(pos),
            _ => None,
        });
        let_go.or_else(|| i.pointer.latest_pos().filter(|_| i.pointer.primary_down()))
    })
}

/// Where the hand went after its press at `press` in the very pass that hears
/// it, up to its release: a quick drag in a slow frame may be all in one
/// pass. None where it did not move.
fn went_after(ui: &Ui, press: Pos2) -> Option<Pos2> {
    ui.input(|i| {
        let (mut held, mut went) = (false, None);
        for event in &i.events {
            match *event {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => (held, went) = (pos == press, None),
                Event::PointerButton { button: PointerButton::Primary, pressed: false, .. } => held = false,
                Event::PointerMoved(pos) if held => went = Some(pos),
                _ => {}
            }
        }
        went
    })
}

/// The first item on view as the last pass drew the panel, which a press that
/// this pass hears came down on; this `window`'s where the last pass drew no
/// items. The frame may have moved the view since (the track changed, the
/// wheel turned), and the press is of the item that was on screen when it
/// came, as in cells, whose press goes by the frame last drawn. By this
/// window's it would remove, or play, an item nobody saw there.
fn pressed_first(ui: &Ui, window: Window) -> usize {
    let id = Id::new("library-queue-first");
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| {
        let last = d.get_temp::<(u64, usize)>(id).filter(|(drew, _)| drew + 1 == pass);
        d.insert_temp(id, (pass, window.first));
        last.map_or(window.first, |(_, first)| first)
    })
}

/// While the pointer is on the panel, or was as egui last saw it, the items
/// keep the room they left the thumb, though the queue has come to fit. An
/// item's verbs hang from its end: a remove pressed again and again would
/// move from under the hand with the press that brought the queue to fit, and
/// the next would play the item it came down on. (egui is told that the
/// pointer is gone while the cells hold a press, as a middle one there.)
fn keep_thumb_room(ui: &Ui, cx: &QueueCx, at: &mut Geom) {
    let id = Id::new("library-queue-thumb-room");
    let part = cx.cells.rect(cx.part);
    let (left, was_on) = ui.ctx().data(|d| d.get_temp::<(bool, bool)>(id)).unwrap_or_default();
    let on = ui.input(|i| i.pointer.hover_pos()).map_or(was_on, |pos| part.contains(pos));
    let keep = at.track.is_some() || (left && on);
    if keep {
        at.items_right = at.panel.max.x - THUMB_ROOM;
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, (keep, on)));
}

/// The panel on `ui`, a child over its part of the window, clipped to it,
/// the ground painted: the rule down its side, its head and the rule under
/// it, the items on view and their thumb. With nothing queued, the head's
/// title alone, and under its rule what the empty queue says and offers.
pub(crate) fn show(ui: &Ui, view: &QueueView, cx: &QueueCx) -> QueueShown {
    let mut at = geom(cx.cells, cx.part, view.window, view.items.len(), view.fit);
    keep_thumb_room(ui, cx, &mut at);
    let first = view.window.map_or(0, |window| pressed_first(ui, window));
    let mut pen = Pen { ui, view, cx, at, first, out: QueueShown::default() };
    studio::vrule(ui, at.rule_x, at.panel.min.y + HEAD_OVER, at.panel.max.y, cx.pal);
    pen.head();
    studio::rule(ui, at.panel.min.x, at.panel.max.x, at.head_rule_y, cx.pal);
    if let Some(window) = view.window {
        // Every item's box under every item's words.
        let stand: Vec<Option<(egui::Rect, Look)>> = (0..window.visible).map(|k| pen.stands(window, k)).collect();
        for (k, stand) in stand.into_iter().enumerate() {
            if let Some((rect, look)) = stand {
                pen.item(window.first + k, k, rect, look);
            }
        }
        pen.drag(window);
        pen.thumb(window);
    } else if let Some(offers) = view.empty {
        pen.empty(offers);
    }
    pen.out
}

/// The pass as the panel's pieces draw it, and what it gave.
struct Pen<'a> {
    ui: &'a Ui,
    view: &'a QueueView<'a>,
    cx: &'a QueueCx<'a>,
    at: Geom,
    /// The first item a press of this pass was shown ([`pressed_first`]).
    first: usize,
    out: QueueShown,
}

impl Pen<'_> {
    /// The head: the title, and while something is queued `clear` after it
    /// and the count at the panel's right, its figures in the monospace.
    /// `clear` and the count stand where Files' line one stands its words,
    /// on the 20 points from the head's top ([`ROOM_WORDS`]), so on that
    /// line's baseline while no pick's banner stands; the title centred
    /// where `clear` is; `clear`'s target is the head's band. The count keeps
    /// [`COUNT_CLEAR`] from `clear`: where it would come nearer it loses the
    /// length, and where it still would, it is left out whole (D9).
    fn head(&mut self) {
        let (ui, pal, head) = (self.ui, self.cx.pal, self.at.head);
        let line_one = Rangef::new(head.min.y, head.min.y + browse::egui_view::LINE_ONE);
        let baseline = studio::caps_mid(ui, line_one, &body(ROOM_WORDS)) + studio::centred_baseline(ui, ROOM_WORDS);
        let mid = baseline - studio::centred_baseline(ui, CLEAR_SIZE);
        let title = studio::small_caps(ui, pos2(head.min.x, mid), &t!("gui.queue.title"), pal.dim, head.width(), Align2::LEFT_CENTER);
        let items = self.view.items;
        if items.is_empty() {
            return;
        }
        let words = t!("gui.queue.clear");
        let from = title.max.x + CLEAR_GAP;
        let room = (head.max.x - from).max(1.0);
        let target = studio::quiet_rect(ui, pos2(from, head.center().y), &words, CLEAR_SIZE, CLEAR_H, room);
        let clear = self.control(target, Id::new("library-queue-clear"), Act::QueueClear, Some(Act::QueueClear));
        let hot = self.cx.gate.hot(clear.as_ref());
        studio::quiet_look(ui, pos2(from, mid), &words, CLEAR_SIZE, room, hot, pal);
        if let Some(clear) = clear.filter(|_| hot) {
            self.tip(&clear, &t!("gui.queue.clear_tip"));
        }

        let total: f64 = items.iter().filter_map(|item| item.metadata.duration).sum();
        let count = match items.len() {
            1 => t!("gui.queue.one").to_string(),
            n => t!("gui.queue.many", n = n).to_string(),
        };
        let timed = (total > 0.0).then(|| format!("{count} · {}", bar::fmt_time(total)));
        let room = head.max.x - target.max.x - COUNT_CLEAR;
        let fits = timed
            .into_iter()
            .chain([count])
            .map(|words| studio::figured(&words, &[], body(CLEAR_SIZE), mono(TIME_SIZE), pal.dim))
            .find(|runs| studio::runs_width(ui, runs) <= room);
        if let Some(runs) = fits {
            studio::runs_on(ui, head.max.x, baseline, &runs, room + 1.0, Align::Max);
        }
    }

    /// The item that a press of this pass at slot `k` was shown, where the
    /// queue has it still.
    fn pressed(&self, k: usize) -> Option<usize> {
        Some(self.first + k).filter(|index| *index < self.view.items.len())
    }

    /// How the item at slot `k` of the `window` stands, where the queue has
    /// one, and its box: raised under the pointer, its title line ringed
    /// under the cursor. A press on it plays it, and a right press anywhere
    /// on it opens its sheet. While a grip drags an item nothing lights under
    /// the pointer, and the dragged one is raised wherever the model has put
    /// it.
    fn stands(&mut self, window: Window, k: usize) -> Option<(egui::Rect, Look)> {
        let index = window.first + k;
        if index >= self.view.items.len() {
            return None;
        }
        let (ui, gate, pal) = (self.ui, self.cx.gate, self.cx.pal);
        let rect = item_box(self.cx.cells, &self.at, k);
        let pressed = self.pressed(k);
        let response = self.control(rect, Id::new("library-queue-item").with(k), Act::QueueRow(index), pressed.map(Act::QueueRow));
        if let (Some(at), Some(pressed)) = (gate.context_in(ui, rect), pressed) {
            self.out.context = Some((at, Act::QueueMore(pressed)));
        }
        let look = Look {
            playing: self.view.current == Some(index),
            cursor: window.selected == Some(index),
            hot: self.view.dragging.is_none() && (gate.over(response.as_ref()) || self.on_verb(k)),
            dragged: self.view.dragging == Some(index),
        };
        if look.hot || look.dragged {
            studio::raised_box(ui, rect, pal);
        }
        if look.cursor {
            let from = pos2(rect.min.x + WORDS_IN - RING_PAD, rect.min.y - RING_OVER);
            studio::cursor_look(ui, egui::Rect::from_min_max(from, pos2(rect.max.x, rect.min.y + LINE + RING_OVER)), pal);
        }
        Some((rect, look))
    }

    /// Item `index` in its box `rect` at slot `k`: its cover and its words,
    /// and under the pointer its verbs; its grip alone, in the text colour,
    /// while that drags it.
    fn item(&mut self, index: usize, k: usize, rect: egui::Rect, look: Look) {
        let Some(item) = self.view.items.get(index) else { return };
        let (ui, pal) = (self.ui, self.cx.pal);
        self.cover(item, rect, k);
        self.words(item, rect, look);
        if look.hot {
            self.verbs(rect, k, index);
        } else if look.dragged {
            studio::icon_look(ui, Verb::Grip.slot(rect), Icon::Grip, pal.dim, true, pal);
        }
    }

    /// Whether the pointer, or this pass's press, is on a verb the last pass
    /// drew in slot `k`. egui hovers a pressed verb alone, not the item under
    /// it: an item lit by [`Gate::over`] only would drop its verbs in the
    /// very pass that presses one, and the press would be nobody's.
    fn on_verb(&self, k: usize) -> bool {
        VERBS.iter().any(|verb| {
            let stood = self.ui.ctx().read_response(verb.id(k));
            self.cx.gate.hot(stood.as_ref()) || self.cx.gate.took(self.ui, stood.as_ref()).is_some()
        })
    }

    /// The verbs of item `index` at slot `k`, in its box `rect`: each dim,
    /// and in the text colour while the pointer is on it, or the danger red
    /// for the remove, with its tooltip after the dwell. A grip takes hold
    /// only of the item that stands there now: one the view has moved from
    /// under the pointer would be dragged back there with no move of the
    /// hand.
    fn verbs(&mut self, rect: egui::Rect, k: usize, index: usize) {
        let (ui, pal) = (self.ui, self.cx.pal);
        for verb in VERBS {
            let (icon, act, words) = verb.works(index);
            let slot = verb.slot(rect);
            let pressed = self.pressed(k).filter(|pressed| !matches!(verb, Verb::Grip) || *pressed == index).map(|pressed| verb.works(pressed).1);
            let response = self.control(slot, verb.id(k), act, pressed);
            let hot = self.cx.gate.hot(response.as_ref());
            studio::icon_look(ui, slot, icon, pal.dim, hot, pal);
            if let Some(response) = response.filter(|_| hot) {
                self.tip(&response, &words);
            }
        }
    }

    /// An item's cover, in the texture of slot `k`; until it is decoded, or
    /// with none, the empty slot's hairline.
    fn cover(&self, item: &Queued, rect: egui::Rect, k: usize) {
        let slot = egui::Rect::from_min_size(rect.min + Vec2::splat(COVER_IN), Vec2::splat(COVER));
        let file = item.metadata.album_art.as_deref();
        let art = file.and_then(|file| self.view.art.get(file)).and_then(|art| art.as_ref());
        cover::egui_view::picture(self.ui, Id::new("library-queue-cover").with(k), slot, art, COVER_RADIUS, self.cx.pal);
    }

    /// An item's three lines in its box `rect`, each with its capitals on its
    /// middle, so that the feet of its letters stand inside it, and cut with
    /// an ellipsis where its room ends.
    ///
    /// The title, after a badge where the DJ picked it, one for a sonic pick
    /// and one for a classic one. Under it the artist, then the album, each
    /// where the track has one, so a missing one lets the other rise. At the
    /// right of the last line the length, on that line's baseline; the words
    /// there are cut for the wider of it and the remove that takes its
    /// place, so the pointer never moves them. The playing item's title is
    /// in the ok green and the semibold, and the line under it in the green.
    /// Under the pointer, the cursor or a drag the title is in the semibold
    /// too, cut short of the verbs, or inside the ring.
    fn words(&self, item: &Queued, rect: egui::Rect, look: Look) {
        let (ui, pal) = (self.ui, self.cx.pal);
        let (left, right) = (rect.min.x + WORDS_IN, rect.max.x);
        let mid = |line: usize| {
            let size = if line == 0 { TITLE_SIZE } else { SUB_SIZE };
            let top = rect.min.y + LINE * line as f32;
            studio::caps_mid(ui, Rangef::new(top, top + LINE), &body(size))
        };
        let mut x = left;
        if let Some(mark) = item.dj {
            let badge = if mark.sonic { "≈" } else { "∞" };
            x = studio::text(ui, pos2(left, mid(0)), badge, body(TITLE_SIZE), pal.dim, right - left, Align2::LEFT_CENTER).max.x + BADGE_GAP;
        }
        let lifted = look.hot || look.dragged;
        let font = if look.playing || look.cursor || lifted { strong(TITLE_SIZE) } else { body(TITLE_SIZE) };
        let ink = if look.playing { pal.ok } else { pal.text };
        let end = match (lifted, look.cursor) {
            (true, _) => Verb::Grip.slot(rect).min.x - TITLE_CLEAR,
            (false, true) => right - RING_PAD,
            (false, false) => right,
        };
        let title = studio::one_line(item.title_or_file());
        studio::text(ui, pos2(x, mid(0)), &title, font, ink, end - x, Align2::LEFT_CENTER);

        let time = item.metadata.duration.map(bar::fmt_time).unwrap_or_default();
        let tail = studio::width_of(ui, &time, mono(TIME_SIZE)).max(REMOVE_W) + TAIL_GAP;
        let subs = [item.metadata.artist.as_deref(), item.metadata.album.as_deref()];
        let subs = subs.into_iter().flatten().map(studio::one_line).filter(|words| !words.is_empty());
        for (line, words) in (1..).zip(subs) {
            let room = right - left - if line == 2 { tail } else { 0.0 };
            let ink = if look.playing && line == 1 { pal.ok } else { pal.dim };
            studio::text(ui, pos2(left, mid(line)), &words, body(SUB_SIZE), ink, room, Align2::LEFT_CENTER);
        }
        if !time.is_empty() && !look.hot {
            let baseline = mid(2) + studio::centred_baseline(ui, SUB_SIZE);
            let at = pos2(right, studio::mid_on(ui, baseline, TIME_SIZE));
            studio::text(ui, at, &time, mono(TIME_SIZE), pal.dim, right - left, Align2::RIGHT_CENTER);
        }
    }

    /// A grip's drag, while the model has one on or this pass's press begins
    /// one: over another item on view it asks the model to move the dragged
    /// one there, and the hand shows throughout. It goes by the pointer's
    /// place alone. The grip that began it was pressed in a slot where another
    /// item may stand by now, and egui hovers nothing else while it is held.
    fn drag(&mut self, window: Window) {
        let held = match &self.out.press {
            Some((press, Act::QueueGrip(from))) => Some(*from).zip(went_after(self.ui, *press)),
            _ => self.view.dragging.zip(held_at(self.ui)),
        };
        let Some((from, at)) = held else { return };
        self.ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let to = item_at(self.cx.cells, &self.at, window, self.view.items.len(), at);
        if let Some(to) = to.filter(|to| *to != from) {
            self.out.plain.push(Act::QueueDragTo(to));
        }
    }

    /// The thumb beside the items, while the queue overflows: a press on its
    /// track brings the view there, and held it moves the view with the hand
    /// ([`studio::live_thumb`]).
    fn thumb(&mut self, window: Window) {
        let Some(track) = self.at.track else { return };
        let (view, cx) = (self.view, self.cx);
        let id = Id::new("library-queue-thumb");
        let shown = studio::live_thumb(self.ui, id, track, view.items.len(), view.fit, window.first, cx.gate, cx.pal);
        if let Some((at, first)) = shown.jump {
            self.out.press = Some((at, Act::ScrollTo(List::Queue, first)));
        }
        self.out.plain.extend(shown.drag.map(|first| Act::ScrollTo(List::Queue, first)));
    }

    /// The empty queue's words and the openers of the armed DJ ([`empty`]),
    /// from where the first item would begin down to the bar.
    fn empty(&mut self, offers: dj::EmptyQueue) {
        let panel = self.at.panel.with_min_y(rows(self.cx.cells, 0).min);
        let shown = empty::show(self.ui, panel, offers, self.cx.gate, self.cx.pal);
        self.out.press = shown.press;
        self.out.spots.extend(shown.spots);
        self.out.recent_chip = shown.chip;
    }

    /// A control of the panel's in `rect`, which does `act`: sensed where some
    /// of it is live ([`Gate::sense`]), and listed for the dumps. The press of
    /// this pass that it took does `pressed`, what that press was shown there.
    fn control(&mut self, rect: egui::Rect, id: Id, act: Act, pressed: Option<Act>) -> Option<Response> {
        let gate = self.cx.gate;
        let response = gate.sense(self.ui, rect, id)?;
        if let Some(press) = gate.took(self.ui, Some(&response)).zip(pressed) {
            self.out.press = Some(press);
        }
        self.out.spots.push((rect, act));
        Some(response)
    }

    /// The tooltip of the lit control `response`.
    fn tip(&mut self, response: &Response, words: &str) {
        let tip = studio::tip_under(response, words, self.cx.since_key, self.cx.pal);
        self.out.tip = tip.shown.or(self.out.tip);
        self.out.wake = self.out.wake.into_iter().chain(tip.wake).min();
    }
}

#[cfg(test)]
mod tests;
