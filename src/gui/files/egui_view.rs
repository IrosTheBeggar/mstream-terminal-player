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
//! The model's list is the only scroll. The room's slot in the cells' draw
//! order windows Files' list once a frame by the rows this geometry holds
//! (`middle::room_slot`), and the face draws the window it is handed and
//! keeps no place of its own. A press does what the cells' does there, on
//! the press, and only on the cells the registry leaves the frame
//! (`studio::Gate`).

use std::time::Duration;

use egui::{Pos2, Rangef, Ui, pos2};
use ratatui::layout::Rect;

use crate::gui::window::panel::Cells;
use crate::gui::window::studio::{Gate, ModelRows, Pal};
use crate::gui::{Act, servers, ytdl_here};
use crate::tui::app::Entry;

/// How far line one reaches over the room's first row, and how far under
/// that row's top it ends: 20 points, its words on the row (Main.dc.html:61,
/// "y 28-48" where the first row's top is 32).
const ONE_OVER: f32 = 4.0;
const ONE_UNDER: f32 = 16.0;
/// Where line two begins under the first row's top, and how tall it is
/// (Main.dc.html:76, "y 52-76").
const TWO_DOWN: f32 = 20.0;
const TWO_H: f32 = 24.0;
/// Where the rows begin under the first row's top (Main.dc.html:94, "from
/// y 80"), and how tall each is (ruling 1).
const ROWS_DOWN: f32 = 48.0;
const ROW_H: f32 = 20.0;

/// What the room's face draws from: the model's own, none of it copied but
/// its words.
#[allow(dead_code)] // used from commit 16
pub(crate) struct FilesView<'a> {
    /// Line one while a session is up; None, and it is "Files" alone, dim.
    pub head: Option<Head<'a>>,
    /// Line two, while a session is up.
    pub controls: Option<Controls<'a>>,
    /// What stands under them.
    pub body: Body<'a>,
}

/// Line one: back, the crumb, Add from YouTube's door and the count.
#[allow(dead_code)] // used from commit 15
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
#[allow(dead_code)] // used from commit 15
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
#[allow(dead_code)] // used from commit 17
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
#[allow(dead_code)] // used from commit 16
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
#[allow(dead_code)] // used from commit 15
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
}

/// Where the room's pieces stand, in points: its edges are the cells', its
/// bands measured from the top of its first row.
#[allow(dead_code)] // used from commit 16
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

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`). Its lines, its rows
/// and what it says with no list are still to draw; until they are, the
/// window keeps the cells' Files (`middle::ROOM_ON`).
pub(crate) fn show(_ui: &Ui, _view: &FilesView, _cx: &FilesCx) -> FilesShown {
    FilesShown::default()
}

#[cfg(test)]
mod tests;
