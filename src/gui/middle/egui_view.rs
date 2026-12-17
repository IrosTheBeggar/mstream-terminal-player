//! The Library frame's egui face in the GUI's own window, hosted by the
//! chrome (src/gui/chrome.rs): the nav, an armed pick's banner, the room
//! where it has an egui face of its own ([`RoomView`]) and the queue panel,
//! each in a child of the chrome's pass clipped to its cells, on the ground.
//! Any other room between them is the cells'.
//!
//! A control of the frame answers the pointer only on the cells that the
//! cells' registry leaves the frame (`studio::Gate`). Each part's face
//! reports its presses, its controls and its tooltip, and all of it is
//! gathered here in one shape ([`Told`]). At the end every press that came
//! down on the frame is paired with the control that took it, by the point
//! it came down on ([`paired`]), so the host knows which of a pass's presses
//! were the frame's.

use std::time::Duration;

use egui::{Align2, Id, PointerButton, Pos2, Ui, pos2};
use ratatui::layout::Rect;
use rust_i18n::t;

use super::Parts;
use crate::gui::window::panel::{Cells, Part};
use crate::gui::window::studio::{self, Gate, Icon, Pal, Tip};
use crate::gui::browse::egui_view::{BrowseCx, BrowseShown};
use crate::gui::cover::egui_view::{Sharpener, Want};
use crate::gui::{Act, albums, chrome, files, library, nav, queue, search};

/// The size of the banner's words.
const WORDS: f32 = 13.0;
/// The slot of the banner's close: its width, how far it stands in from the
/// room's right edge, and the gap the words leave before it.
const CLOSE_W: f32 = 20.0;
const CLOSE_IN: f32 = 8.0;
const CLOSE_GAP: f32 = 8.0;

/// What the frame's face draws from.
pub(crate) struct FrameView<'a> {
    pub parts: Parts,
    /// The nav's lines, as the cells count them.
    pub nav: &'a nav::Lines,
    /// The bar's first row, where the frame ends.
    pub bar_top: u16,
    /// The words of an armed pick, while its banner stands: the key they end
    /// with is already cut off where key hints are off.
    pub banner: Option<String>,
    /// What the room draws from, while egui draws it.
    pub room: Option<RoomView<'a>>,
    /// What the queue panel draws from, while it is open.
    pub queue: Option<queue::egui_view::QueueView<'a>>,
    /// Key hints are on: a tooltip names its key.
    pub key_hints: bool,
}

/// What a room with an egui face of its own draws from, by its face.
pub(crate) enum RoomView<'a> {
    Files(files::egui_view::FilesView<'a>),
    /// A list room's, at its list or inside a genre.
    Lists(library::egui_view::ListsView<'a>),
    /// A wall's of covers, the Albums room's or an artist's inside a list
    /// room, whatever it has to show.
    Wall(albums::egui_view::WallFace<'a>),
    /// An album's page, opened from the Albums room's wall or an artist's.
    Album(albums::egui_view::AlbumFace<'a>),
    /// Search's, wherever its drill stands.
    Search(search::egui_view::SearchView<'a>),
}

impl RoomView<'_> {
    /// The room on `ui`, the child over its part of the frame; a wall's
    /// covers may find their sharper copies in `sharper`.
    fn show(&self, ui: &Ui, cx: &BrowseCx, sharper: Option<&dyn Sharpener>) -> BrowseShown {
        match self {
            RoomView::Files(view) => files::egui_view::show(ui, view, cx),
            RoomView::Lists(view) => library::egui_view::show(ui, view, cx),
            RoomView::Wall(view) => albums::egui_view::show_wall(ui, view, cx, sharper),
            RoomView::Album(view) => albums::egui_view::show_album(ui, view, cx),
            RoomView::Search(view) => search::egui_view::show(ui, view, cx),
        }
    }
}

impl FrameView<'_> {
    /// How many cards the frame draws, with a cover each: none but on a wall.
    pub(crate) fn cards(&self) -> usize {
        match &self.room {
            Some(RoomView::Wall(wall)) => wall.cards(),
            _ => 0,
        }
    }
}

/// What the frame's face is handed besides the view.
pub(crate) struct FrameCtx<'a> {
    /// Where the grid's cells stand in points.
    pub cells: Cells,
    /// The cells where a press on the frame is the chrome's, in points.
    pub live: &'a [egui::Rect],
    /// What is cut out of the paint of the nav, the banner and an egui room,
    /// in points, and out of the queue's.
    pub holes: &'a [egui::Rect],
    pub queue_holes: &'a [egui::Rect],
    /// The frame lights under the pointer (`middle::lit`).
    pub lit: bool,
    /// The time since the last key, which hides a tooltip for the dwell.
    pub since_key: Option<Duration>,
    /// Where a wall's cards find their covers' sharper copies.
    pub sharper: Option<&'a dyn Sharpener>,
    pub pal: &'a Pal,
}

/// What one run of the frame's face gave. The presses and the plain acts are
/// what the run heard. egui hands a pass's events to its first run only, so
/// the host adds these up over a pass's runs; the rest is the last run's.
#[derive(Default)]
pub(crate) struct FrameShown {
    /// The primary presses of the pass that came down on a live cell of the
    /// frame, in order, each with the act of the control that took it: none
    /// for a press on the frame's ground.
    pub presses: Vec<(Pos2, Option<Act>)>,
    /// The secondary presses there, likewise.
    pub contexts: Vec<(Pos2, Option<Act>)>,
    /// What a held press did as the pointer moved.
    pub plain: Vec<Act>,
    /// The frame's controls and what a press on each works, in the order
    /// they stack.
    pub spots: Vec<(egui::Rect, Act)>,
    /// Where the frame's parts and its tooltip stand, and what is cut out of
    /// each.
    pub parts: Vec<Part>,
    /// How soon the next pass is owed, if it is: at once, after a control came
    /// up under the pointer, which egui lights only from the pass after; or
    /// when a tooltip has waited out its dwell.
    pub wake: Option<Duration>,
    /// The empty queue's Recently played chip, where it is drawn.
    pub recent_chip: Option<egui::Rect>,
    /// The caret's foot in the room's open field, a filter or Search's box,
    /// while it is drawn.
    pub caret: Option<Pos2>,
    /// The covers the room's slots want sharper, in the order they drew.
    pub wants: Vec<Want>,
}

/// The frame on `ui`, the whole window: each part that stands, drawn by its
/// face in its child, on the ground, in the cells' order: the nav, the
/// banner, an egui room, the queue.
///
/// The tile round a wall's card reaches 6 points past it, and the first
/// column's cards start at the room's left. So a wall's child is a column of
/// cells wider there, over the air the nav keeps at its right, where the nav
/// paints nothing but its ground and its hairline stands clear. It is in
/// every state of a wall, so the paint does not shift as its list lands. The
/// room's geometry, its claims and its part in cells stay the content's
/// columns.
pub(crate) fn show(ui: &mut Ui, view: &FrameView, cx: &FrameCtx) -> FrameShown {
    let gate = Gate::of(ui, cx.live, cx.lit);
    let mut frame = Gathered::default();
    let part = frame.part(ui, cx.cells, view.parts.nav, cx.holes, "frame-nav");
    let rooms = nav::egui_view::NavCx { cells: cx.cells, bar_top: view.bar_top, gate: &gate, pal: cx.pal };
    let shown = nav::egui_view::show(&part, view.nav, &rooms);
    frame.add(Told { press: shown.press, spots: shown.spots, ..Told::default() });
    if let Some(cells) = view.parts.banner {
        let part = frame.part(ui, cx.cells, cells, cx.holes, "frame-banner");
        if let Some(words) = &view.banner {
            frame.add(banner(&part, cx.cells.rect(cells), words, view.key_hints, cx, &gate));
        }
    }
    if let Some(cells) = view.parts.room {
        let air = u16::from(matches!(view.room, Some(RoomView::Wall(_)))).min(cells.x);
        let painted = Rect { x: cells.x - air, width: cells.width + air, ..cells };
        let part = frame.part(ui, cx.cells, painted, cx.holes, "frame-room");
        if let Some(room) = &view.room {
            let browse =
                BrowseCx { cells: cx.cells, part: cells, gate: &gate, key_hints: view.key_hints, since_key: cx.since_key, pal: cx.pal };
            let shown = room.show(&part, &browse, cx.sharper);
            frame.shown.caret = shown.caret;
            frame.shown.wants = shown.wants;
            frame.add(Told {
                press: shown.press,
                context: shown.context,
                plain: shown.plain,
                spots: shown.spots,
                tip: shown.tip,
                wake: shown.wake,
            });
        }
    }
    if let Some(cells) = view.parts.queue {
        let part = frame.part(ui, cx.cells, cells, cx.queue_holes, "frame-queue");
        if let Some(panel) = &view.queue {
            let songs = queue::egui_view::QueueCx { cells: cx.cells, part: cells, gate: &gate, since_key: cx.since_key, pal: cx.pal };
            let shown = queue::egui_view::show(&part, panel, &songs);
            frame.shown.recent_chip = shown.recent_chip;
            frame.add(Told {
                press: shown.press,
                context: shown.context,
                plain: shown.plain,
                spots: shown.spots,
                tip: shown.tip,
                wake: shown.wake,
            });
        }
    }
    frame.done(ui, &gate)
}

/// An armed pick's banner on `row`, the row under the strip over the room's
/// columns (Main's AIR ROW). Its words stand in the accent's semibold from
/// the room's left edge, their capitals on the row's middle (the feet of
/// their letters inside it), cut with an ellipsis before they reach the
/// close. The close, at the right, is the kit's cross in a slot as tall as
/// the row: dim, in the text colour under the pointer. A press on it lets the
/// pick go, as a press on the cells' [X] does, and its tooltip is the cells'.
fn banner(ui: &Ui, row: egui::Rect, words: &str, key_hints: bool, cx: &FrameCtx, gate: &Gate) -> Told {
    let right = row.max.x - CLOSE_IN;
    let close = egui::Rect::from_min_max(pos2(right - CLOSE_W, row.min.y), pos2(right, row.max.y));
    let room = close.min.x - CLOSE_GAP - row.min.x;
    let font = studio::strong(WORDS);
    let at = pos2(row.min.x, studio::caps_mid(ui, row.y_range(), &font));
    studio::text(ui, at, words, font, cx.pal.accent, room, Align2::LEFT_CENTER);
    let response = gate.sense(ui, close, Id::new("library-banner-close"));
    let hot = gate.hot(response.as_ref());
    studio::icon_look(ui, close, Icon::Close, cx.pal.dim, hot, cx.pal);
    let tip = match &response {
        Some(response) if hot => studio::tip_keyed(ui, response, &t!("gui.bar.pick_cancel_tip"), key_hints, cx.since_key, cx.pal),
        _ => Tip::default(),
    };
    Told {
        press: gate.took(ui, response.as_ref()).map(|at| (at, Act::CaptureCancel)),
        spots: vec![(close, Act::CaptureCancel)],
        tip: tip.shown,
        wake: tip.wake,
        ..Told::default()
    }
}

/// What one part's face reported of a run, in the one shape the frame
/// gathers. Each face fills in what it has.
#[derive(Default)]
struct Told {
    /// The press a control took, with its act; and a right press likewise.
    press: Option<(Pos2, Act)>,
    context: Option<(Pos2, Act)>,
    plain: Vec<Act>,
    spots: Vec<(egui::Rect, Act)>,
    /// The tooltip the face shows, or how long until it shows one.
    tip: Option<egui::Rect>,
    wake: Option<Duration>,
}

/// What the parts' faces reported of a run, gathered.
#[derive(Default)]
struct Gathered {
    presses: Vec<(Pos2, Act)>,
    contexts: Vec<(Pos2, Act)>,
    shown: FrameShown,
}

impl Gathered {
    /// A part's child of `ui` over its `cells` of `grid`, on the ground. It is
    /// a part of the paint, cut round its `holes`.
    fn part(&mut self, ui: &mut Ui, grid: Cells, cells: Rect, holes: &[egui::Rect], salt: &str) -> Ui {
        let rect = grid.rect(cells);
        self.shown.parts.push(Part { rect, holes: holes.to_vec() });
        chrome::part_ui(ui, rect, salt)
    }

    /// What a part's face reported. A tooltip is a part of its own with
    /// nothing cut out of it, as the cells' tooltips stand over everything.
    fn add(&mut self, told: Told) {
        self.presses.extend(told.press);
        self.contexts.extend(told.context);
        self.shown.plain.extend(told.plain);
        self.shown.spots.extend(told.spots);
        self.shown.parts.extend(told.tip.map(|rect| Part { rect, holes: Vec::new() }));
        self.shown.wake = self.shown.wake.into_iter().chain(told.wake).min();
    }

    /// The run's report, its presses paired with the acts that took them; the
    /// next pass owed at once where a control came up under the pointer.
    fn done(mut self, ui: &Ui, gate: &Gate) -> FrameShown {
        self.shown.presses = paired(ui, gate, PointerButton::Primary, self.presses);
        self.shown.contexts = paired(ui, gate, PointerButton::Secondary, self.contexts);
        if gate.fresh() {
            self.shown.wake = Some(Duration::ZERO);
        }
        self.shown
    }
}

/// This pass's presses of `button` that came down on a live point of the
/// frame, in order, each with the act taken at its point, or none where it
/// came down on the frame's ground. Of two presses on one point the last has
/// the act: the gate gives a control no other. The modal layer's faces pair
/// theirs so too, a window's frame off its controls their ground.
pub(crate) fn paired(ui: &Ui, gate: &Gate, button: PointerButton, taken: Vec<(Pos2, Act)>) -> Vec<(Pos2, Option<Act>)> {
    let on_frame = studio::pass_presses_of(ui, button).into_iter().filter(|at| gate.live_at(*at));
    let mut presses: Vec<(Pos2, Option<Act>)> = on_frame.map(|at| (at, None)).collect();
    for (at, act) in taken {
        if let Some((_, pair)) = presses.iter_mut().rfind(|(pos, pair)| *pos == at && pair.is_none()) {
            *pair = Some(act);
        }
    }
    presses
}

#[cfg(test)]
mod tests;
