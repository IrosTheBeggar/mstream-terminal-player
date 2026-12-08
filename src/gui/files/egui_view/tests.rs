//! Files' room drawn by egui, headless: its geometry on the cells, which the
//! room's slot and the chrome's pass both lay it out by.

use super::*;
use crate::gui::{bar, content_rect};

/// The room's part of a window `w` by `h` cells, as the frame's slot gives
/// it: the content's columns from the row over the room's first (the
/// banner's under a pick) to the bar.
fn part(w: u16, h: u16, hints: bool, banner: bool, open: bool) -> Rect {
    let content = content_rect(w, h, open, hints);
    let top = 1 + u16::from(banner);
    let bar = h - bar::BAR_ROWS - u16::from(hints);
    Rect { x: content.x, y: top, width: content.width, height: bar - top }
}

/// The room stands on the cells' edges, its bands measured in points from
/// the top of its first row, where the boards put them at the opening size:
/// line one from 4 over that row to 16 under, line two from 20 under to 44,
/// the rows from 48 under to the bar, as many whole rows of 20 points as fit
/// there. 16 rows at 800×480, 10 at the floor with key hints, 32 at
/// 1280×800; the room 16 points lower under a pick's banner, and to 776 with
/// the queue folded. On cells of no whole number of points (a window of
/// 1003 by 487 pixels at 125 %, 101 by 26 cells, 7.94 by 14.98 points each)
/// its edges still stand on whole pixels, and its rows stop over the bar,
/// as many of them as fit. Counted by a slot on other numbers, the list
/// would show a row past the bar, or leave one empty.
#[test]
fn the_rooms_geometry_stands_on_the_cells_and_its_rows_stop_over_the_bar() {
    // The window in cells, key hints, a pick's banner, the queue open; and
    // the room's left, right and first row's top, the bar's top, the rows.
    let table = [
        ((100, 30, false, false, true), (136.0, 512.0, 32.0, 400.0, 16)),
        ((100, 30, false, true, true), (136.0, 512.0, 48.0, 400.0, 15)),
        ((100, 30, true, false, true), (136.0, 512.0, 32.0, 384.0, 15)),
        ((100, 30, true, true, true), (136.0, 512.0, 48.0, 384.0, 14)),
        ((100, 30, false, false, false), (136.0, 776.0, 32.0, 400.0, 16)),
        ((100, 24, true, false, true), (136.0, 512.0, 32.0, 288.0, 10)),
        ((100, 24, true, true, true), (136.0, 512.0, 48.0, 288.0, 9)),
        ((100, 24, false, false, true), (136.0, 512.0, 32.0, 304.0, 11)),
        ((160, 50, false, false, true), (136.0, 992.0, 32.0, 720.0, 32)),
        ((160, 50, true, false, true), (136.0, 992.0, 32.0, 704.0, 31)),
    ];
    for ((w, h, hints, banner, open), (left, right, top, bar, fit)) in table {
        let what = format!("{w}×{h}, hints {hints}, banner {banner}, queue {open}");
        let at = geom(Cells::opening(Rect::new(0, 0, w, h)), part(w, h, hints, banner, open));
        let rows = egui::Rect::from_min_max(pos2(left, top + 48.0), pos2(right, bar));
        let lines = (Rangef::new(top - 4.0, top + 16.0), Rangef::new(top + 20.0, top + 44.0));
        assert_eq!(at, Geom { left, right, top, line_one: lines.0, line_two: lines.1, rows, fit }, "{what}");
    }

    // A window of no whole number of points a cell, at the scales it may
    // come in.
    for (w, h, ppp) in [(1003.0, 487.0, 1.25), (802.0, 389.0, 1.0), (1604.0, 778.0, 2.0)] {
        let grid = Rect::new(0, 0, 101, 26);
        let cells = Cells { points: egui::Rect::from_min_max(Pos2::ZERO, pos2(w / ppp, h / ppp)), grid, ppp };
        let what = format!("{w}×{h} pixels at {ppp}, {:?} a cell", cells.cell());
        assert!(cells.cell().y < 15.0 && cells.cell().x < 8.0, "{what}");
        let part = part(101, 26, false, false, true);
        let at = geom(cells, part);
        let bar = cells.rect(Rect { y: part.bottom(), height: 1, ..part }).min.y;
        for edge in [at.left, at.right, at.top, bar] {
            assert!((edge * ppp - (edge * ppp).round()).abs() < 0.01, "{what}: {edge} is on no whole pixel");
        }
        assert_eq!((at.rows.min.y, at.rows.max.y), (at.top + 48.0, bar), "{what}: the band from 48 under the top to the bar");
        let foot = |rows: usize| at.rows.min.y + 20.0 * rows as f32;
        assert!(at.fit > 0 && foot(at.fit) <= bar + 0.01, "{what}: {} rows end at {}, the bar at {bar}", at.fit, foot(at.fit));
        assert!(foot(at.fit + 1) > bar + 0.01, "{what}: another row would fit");
    }
}
