//! The sheet's face, alone: its geometry from the model's counts.

use egui::Rangef;

use super::*;

/// A window of `w` by `h` points at 100 %, 8 by 16 points a cell.
fn cells(w: f32, h: f32) -> Cells {
    let grid = ratatui::layout::Rect::new(0, 0, (w / 8.0) as u16, (h / 16.0) as u16);
    Cells { points: Rect::from_min_size(Pos2::ZERO, vec2(w, h)), grid, ppp: 1.0 }
}

/// A sheet of `rows` rows, its cursor on the first, `layer` over it with `n`
/// of its own.
fn counts(rows: usize, layer: LayerKind, n: usize) -> Counts {
    Counts { rows, cursor: 0, held: None, layer, n, links_row: None }
}

fn edges(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

/// The geometry lays each window out from the model's counts alone where
/// the boards and §6 of the slice's design put it, on the window's whole
/// pixels: the track sheet 528 points wide and as tall as its rows, centred,
/// its head, badge row and rows on their bands, every row on view where the
/// window holds them all; the picker with as many names under New playlist
/// as the window holds, or one row saying why there are none; the New
/// playlist form and its field's row; Song Info with as many facts as fit;
/// and the room Open elsewhere's list may hang in, its foot under its row's
/// and its top under the close. Where the window holds fewer rows than the
/// sheet has, they are windowed round the cursor. A window off its board's
/// place, or a list windowed by more than its window shows, fails here: the
/// slot windows the model's lists by these counts.
#[test]
fn the_sheets_windows_stand_from_the_counts_where_the_boards_put_them() {
    for (w, h, rows, frame, first_row) in [
        (800.0, 480.0, 5, edges(136.0, 96.0, 664.0, 384.0), 220.0),
        (800.0, 480.0, 6, edges(136.0, 82.0, 664.0, 398.0), 206.0),
        (800.0, 480.0, 7, edges(136.0, 68.0, 664.0, 412.0), 192.0),
        (800.0, 384.0, 5, edges(136.0, 48.0, 664.0, 336.0), 172.0),
        (800.0, 384.0, 7, edges(136.0, 20.0, 664.0, 364.0), 144.0),
        (1280.0, 800.0, 5, edges(376.0, 256.0, 904.0, 544.0), 380.0),
    ] {
        let what = format!("{w}×{h}, {rows} rows");
        let at = geom(cells(w, h), &counts(rows, LayerKind::None, 0));
        assert_eq!(at.screen, edges(0.0, 0.0, w, h), "{what}");
        assert_eq!(at.sheet.frame, frame, "{what}: the sheet");
        assert_eq!(at.head, Rect::from_min_size(frame.min + vec2(24.0, 24.0), vec2(480.0, 56.0)), "{what}: the head");
        assert_eq!(at.badges.y_range(), Rangef::new(at.head.max.y + 12.0, at.head.max.y + 32.0), "{what}: the badge row");
        assert_eq!(at.rows, Rect::from_min_size(pos2(frame.min.x + 24.0, first_row), vec2(480.0, 28.0 * rows as f32)), "{what}: the rows");
        assert_eq!((at.rows_first, at.rows_fit), (0, rows), "{what}: every row on view");
        assert_eq!((at.layer, at.links, at.field, at.fit), (None, None, None, 0), "{what}: nothing over it");
    }

    // A window too short for the sheet's seven rows holds five, from the
    // cursor's back.
    for (cursor, first) in [(0, 0), (4, 0), (5, 1), (6, 2)] {
        let at = geom(cells(800.0, 320.0), &Counts { cursor, ..counts(7, LayerKind::None, 0) });
        assert_eq!((at.rows_first, at.rows_fit, at.rows.height()), (first, 5, 140.0), "the cursor on row {cursor}");
    }

    // The picker: New playlist and the names the window holds, or the row
    // that says there are none.
    for (w, h, names, frame, fit) in [
        (800.0, 480.0, 6, edges(192.0, 98.0, 608.0, 382.0), 6),
        (800.0, 480.0, 30, edges(192.0, 28.0, 608.0, 452.0), 11),
        (800.0, 384.0, 6, edges(192.0, 50.0, 608.0, 334.0), 6),
        (800.0, 384.0, 30, edges(192.0, 22.0, 608.0, 362.0), 8),
        (1280.0, 800.0, 30, edges(432.0, 20.0, 848.0, 780.0), 23),
        (800.0, 480.0, 0, edges(192.0, 168.0, 608.0, 312.0), 0),
    ] {
        let at = geom(cells(w, h), &counts(5, LayerKind::Picker, names));
        assert_eq!((at.layer.map(|window| window.frame), at.fit), (Some(frame), fit), "the picker at {w}×{h}, {names} names");
    }
    let at = geom(cells(800.0, 480.0), &counts(5, LayerKind::Naming, 0));
    assert_eq!(at.layer.map(|window| window.frame), Some(edges(192.0, 166.0, 608.0, 314.0)), "New playlist's form");
    assert_eq!(at.field, Some(edges(216.0, 230.0, 584.0, 264.0)), "its field's row");

    // Song Info: as many facts as fit.
    for (w, h, frame, fit) in [
        (800.0, 480.0, edges(120.0, 25.0, 680.0, 455.0), 19),
        (800.0, 384.0, edges(120.0, 22.0, 680.0, 362.0), 14),
        (1280.0, 800.0, edges(360.0, 185.0, 920.0, 615.0), 19),
    ] {
        let at = geom(cells(w, h), &counts(5, LayerKind::Info, 19));
        assert_eq!((at.layer.map(|window| window.frame), at.fit), (Some(frame), fit), "Song Info at {w}×{h}");
    }

    // Open elsewhere's list beside a connected song's sixth row.
    let hung = |bottom: f32, top_limit: f32| LinksGeom { bottom, top_limit, right: 640.0, fit: 8 };
    for (h, links) in [(480.0, hung(376.0, 134.0)), (384.0, hung(328.0, 86.0))] {
        let at = geom(cells(800.0, h), &Counts { links_row: Some(5), ..counts(6, LayerKind::Links, 6) });
        assert_eq!(at.links, Some(links), "Open elsewhere's list at 800×{h}");
        assert_eq!(at.layer, None, "{h}: no window of its own");
    }
}
