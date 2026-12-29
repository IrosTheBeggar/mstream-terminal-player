//! The Files room: the App's Files pane under its browse bar, on the
//! session's own server or a peer's. Line one is the crumb — back ◂, the
//! path and the honest count, a peer's read-only with its copy state —
//! line two the controls every browse room shares, then the rows. Its
//! cells face is here ([`draw`]), moved whole from the shell; the pieces
//! the other browse rooms share with it (the controls line, the marked
//! rows, the count, back) stay there. In the GUI's own window Files, on the
//! session's own server and on a peer's, has an egui face inside the
//! Library's frame (`egui_view`), which draws from the same model (`view`).

use ratatui::Frame;
use ratatui::layout::Rect;
use rust_i18n::t;

use crate::kit::{dim, scroll_list};
use crate::tui::app::Entry;

use super::{
    Act, Gui, List, accent, bar_count, clip_lead, discover, draw_bar_back, draw_bar_controls, draw_marked_rows,
    forward_glyph, keep_doors, put, right_at, servers, ytdl_here,
};

#[cfg(feature = "window")]
pub(crate) mod egui_view;

/// The Files browser: the App's Files pane, drawn kit-style. Clicking a
/// row is the TUI's Enter aimed by the mouse; the hovered track row
/// reveals a [+] that queues just that one.
pub(super) fn draw(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    let list = Rect {
        x: content.x,
        y: content.y + 3,
        width: content.width.saturating_sub(2),
        height: content.height.saturating_sub(3),
    };
    // The rows on screen, and their marks asked before the bar draws: the
    // open folder's own copy state stands on it (keep-a-copy spec §5.0).
    let window = (gui.app.connected && !gui.app.files.loading && !gui.app.files.entries.is_empty()).then(|| {
        let selected = gui.app.files.state.selected();
        gui.files_view.window(gui.app.files.entries.len(), selected, list.height as usize)
    });
    if gui.app.connected {
        marks(gui, window.unwrap_or_default());
        draw_bar(frame, gui, content);
    } else {
        put(frame, content.x, content.y, &t!("gui.nav.files"), dim());
    }

    if !gui.app.connected {
        servers::draw_disconnected(frame, gui, content, 2);
        return;
    }
    if gui.app.files.loading {
        put(frame, content.x, content.y + 3, &t!("busy.listing"), accent());
        return;
    }

    let Some((first, visible)) = window else {
        put(frame, content.x, content.y + 3, &t!("gui.files.empty"), dim());
        return;
    };
    let entries = &gui.app.files.entries;
    let selected = gui.app.files.state.selected();
    // Lit only while the keyboard holds it (the kit's list-cursor law).
    let shown = gui.files_view.shown(selected);

    let len = entries.len();
    let rows: Vec<(usize, &Entry)> =
        entries.iter().enumerate().skip(first).take(visible).collect();
    let playing = gui.app.now_playing.as_ref().map(|t| t.filepath.as_str());
    // A connected server's folder rows wear their folder copies, its file
    // rows their songs' (keep-a-copy spec §5.4; the user's 2026-10-27 call).
    let marks = keep_doors::row_marks(&gui.app, &rows, true);
    draw_marked_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        &marks,
        list,
        shown,
        List::Files,
        gui.app.capture.is_none(),
    );
    scroll_list(
        frame,
        &mut gui.ui,
        Rect { x: content.right() - 1, y: list.y, width: 1, height: list.height },
        len,
        visible,
        first,
        Act::ScrollBy(List::Files, -1),
        Act::ScrollBy(List::Files, 1),
        |first| Act::ScrollTo(List::Files, first),
    );
    // A filter that left only the way out says so under it (Q-S2-3).
    if nothing_matched(gui) && list.height > 1 {
        put(frame, list.x, list.y + 1, &t!("gui.files.empty"), dim());
    }
}

/// A filter left only the way out: it is not empty, and nothing but `..`
/// survives it (`..` survives every filter, the way out of the folder,
/// not a result in it). Below a library's root every folder has one, so
/// without a word the lone row read as a list; both faces say the empty
/// words under it (browser-top-bar clause 30).
fn nothing_matched(gui: &Gui) -> bool {
    let files = &gui.app.files;
    !files.filter.is_empty() && files.counts().0 == 0 && !files.entries.is_empty()
}

/// The Files room's marks on a connected server, asked of the App's holder
/// (keep-a-copy spec §5.0): the open folder's own copy first — below a
/// library's top — then the folder and file rows on screen. Asked every frame
/// the room is up, by the cells' draw or by the slot egui's face has in its
/// place (`middle::room_slot`).
pub(super) fn marks(gui: &mut Gui, (first, visible): (usize, usize)) {
    if gui.app.session.peer.is_none() {
        return;
    }
    let path = gui.app.path.clone();
    let near = keep_doors::near(first, visible, gui.app.files.entries.len());
    let rows_sig = keep_doors::sig(|h| {
        use std::hash::Hash;
        path.hash(h);
        let rows: Vec<(usize, &Entry)> = gui.app.files.entries.iter().enumerate().skip(near.start).take(near.len()).collect();
        keep_doors::hash_rows(&rows, h);
    });
    let page = crate::tui::app::keep::MarksPage::Files(path.clone());
    keep_doors::ask(gui, page, keep_doors::Own::Folder(path), rows_sig, |app| {
        let rows: Vec<(usize, &Entry)> = app.files.entries.iter().enumerate().skip(near.start).take(near.len()).collect();
        keep_doors::list_rows(&rows, true)
    });
}

/// Back stands where Files has somewhere to go: below the browse root, or
/// a trail to drain ([`App::files_has_back`]). A one-library server's top
/// is its library, so neither the own server's line nor a peer's crumb
/// shows a back there that would do nothing (browser-top-bar clause 1).
///
/// [`App::files_has_back`]: crate::tui::app::App::files_has_back
pub(super) fn has_back(gui: &Gui) -> bool {
    gui.app.files_has_back()
}

/// Files' count on line one (browser-top-bar clause 3): its items, or "n of
/// m" while a filter narrows them — and none while a folder lists, since a
/// drill empties the pane before its reply and "0 items" said the folder
/// was empty (Q-S2-4). Every Files line one reads it: the own server's, the
/// door's and a peer's crumb.
pub(super) fn count(gui: &Gui) -> Option<String> {
    if gui.app.files.loading {
        return None;
    }
    Some(bar_count(gui, discover::plural("gui.files.items", gui.app.files.counts().1 as u64)))
}

/// What the room's egui face draws from, read off the Gui after the cells
/// drew, with the window the room's slot laid out (`middle::room_slot`):
/// what the cells' Files reads, in the same order. With no session, "Files"
/// alone and what a room says then; while a folder lists, that; with nothing
/// on view, the empty words; else the rows on view. On a peer line one ends
/// its crumb in read-only and has the spot the slot settled where the door
/// would be, and the rows on view wear their copies' marks; the holder those
/// are read from is the App's, which this only reads.
#[cfg(feature = "window")]
pub(super) fn view<'a>(gui: &'a Gui, slot: &super::middle::RoomSlot) -> egui_view::FilesView<'a> {
    use super::browse::egui_view::{Body, HeadSpot, Places, Rows};
    use egui_view::{FilesView, Head};
    if !gui.app.connected {
        return FilesView { head: None, controls: None, body: Body::Disconnected(servers::disconnected_view(gui)) };
    }
    // The door is on one's own server alone, and the copies on a peer: a page
    // has one spot at the most.
    let spot = match &slot.spot {
        Some(page) => keep_doors::spot_words(page).map(|spot| HeadSpot::keep(keep_doors::page_id(gui), spot)),
        None => ytdl_here::door_spot(gui).map(HeadSpot::door),
    };
    let head = Head {
        back: has_back(gui),
        path: &gui.app.path,
        tail: gui.app.session.peer.is_some(),
        count: count(gui),
        spot,
    };
    let controls = super::browse::controls(gui, gui.app.pane().has_tracks(), None);
    let files = &gui.app.files;
    let body = match slot.window {
        _ if files.loading => Body::Listing,
        None => Body::Empty(t!("gui.files.empty")),
        Some((first, visible)) => Body::Rows(Rows {
            list: List::Files,
            entries: &files.entries,
            places: Places::After(0),
            first,
            visible,
            cursor: gui.files_view.shown(files.state.selected()),
            playing: gui.app.now_playing.as_ref().map(|track| track.filepath.as_str()),
            verbs: gui.app.capture.is_none(),
            words: None,
            marks: if gui.app.session.peer.is_some() {
                let shown: Vec<_> = files.entries.iter().enumerate().skip(first).take(visible).collect();
                keep_doors::row_marks(&gui.app, &shown, true)
            } else {
                Vec::new()
            },
            nothing_matched: nothing_matched(gui),
        }),
    };
    FilesView { head: Some(head), controls: Some(controls), body }
}

/// The Files room's bar: line 1 the crumb row it always was — back ◂, the
/// path, the honest count — line 2 the shared controls.
fn draw_bar(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    // Add from YouTube's door word on an own-server folder: line 1 drawn
    // its way, the word 3 cells after the crumb (ytdl_here).
    if ytdl_here::draw_line(frame, gui, content) {
        draw_bar_controls(frame, gui, content, content.y + 1);
        return;
    }
    let y = content.y;
    let count = count(gui);
    if gui.app.session.peer.is_some() {
        draw_peer_crumb(frame, gui, content, count.as_deref());
        draw_bar_controls(frame, gui, content, content.y + 1);
        return;
    }
    // The crumb ends two cells before the count; with none while the
    // folder lists, where the count would have ended.
    let end = match &count {
        Some(count) => {
            let count_x = right_at(content, count);
            put(frame, count_x, y, count, dim());
            count_x.saturating_sub(2)
        }
        None => right_at(content, ""),
    };

    let forward_glyph = forward_glyph();
    let mut x = content.x;
    if has_back(gui) {
        x += draw_bar_back(frame, gui, x, y);
    }
    let crumb = if gui.app.path.is_empty() {
        t!("gui.nav.files").to_string()
    } else {
        format!("{} {} {}", t!("gui.nav.files"), forward_glyph, gui.app.path)
    };
    put(frame, x, y, &clip_lead(&crumb, end.saturating_sub(x) as usize), dim());

    draw_bar_controls(frame, gui, content, content.y + 1);
}

/// A connected server's crumb line (contract clause 26: a peer is read-only,
/// and the crumb says so; keep-a-copy spec §4.5, §4.11): back ◂ where it
/// has somewhere to go ([`has_back`]), "Files ▸ {path} · read-only", the
/// key word or the open folder's copy state 3 cells after, the count at
/// the right ([`count`]: none while the folder lists) — giving way as
/// §4.1.4 says, " · read-only" first and the path by whole leading
/// segments, so the folder you are in is always on screen.
fn draw_peer_crumb(frame: &mut Frame, gui: &mut Gui, content: Rect, count: Option<&str>) {
    let y = content.y;
    let cells = |text: &str| crate::kit::width(text) as u16;
    let path = gui.app.path.clone();
    let files = t!("gui.nav.files").to_string();
    let prefix = format!("{files} {} ", forward_glyph());
    let tail = keep_doors::read_only_tail();
    let back = has_back(gui);
    let spot = keep_doors::page_spot(gui);
    // The count ends one cell in (browser-top-bar clause 1).
    let width = content.width.saturating_sub(1);
    let head = keep_doors::Head::crumb(width, back, &prefix, &path, &files, &tail, count, spot.cells);
    let plan = keep_doors::fit(&head);
    let mut x = content.x;
    if back {
        x += draw_bar_back(frame, gui, x, y);
    }
    if !path.is_empty() && !plan.short {
        put(frame, x, y, &prefix, dim());
        x += cells(&prefix);
    }
    put(frame, x, y, &plan.subject, dim());
    x += cells(&plan.subject);
    if plan.tail {
        put(frame, x, y, &tail, dim());
        x += cells(&tail);
    }
    if let Some(count) = count.filter(|_| plan.count) {
        put(frame, right_at(content, count), y, count, dim());
    }
    if let Some(shown) = spot.drawn().filter(|_| plan.spot) {
        keep_doors::draw_spot(frame, gui, x + keep_doors::SPOT_GAP, y, shown);
    }
}
