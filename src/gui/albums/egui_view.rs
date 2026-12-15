//! The walls of covers and the album's page drawn by egui in the GUI's own
//! window, parts of the Library's frame, which the chrome hosts
//! (src/gui/middle.rs): the Albums room's wall, an artist's wall inside a
//! list room, and an album's page opened from either, on the session's own
//! server. A peer's session keeps all three in cells.
//!
//! Their faces are still to draw. What stands here is the wall's grid, which
//! its keys, its presses and its room's slot go by as soon as the wall is
//! egui's (`albums::grid`).

use super::Grid;
use crate::gui::browse::egui_view::Geom;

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

#[cfg(test)]
mod tests;
