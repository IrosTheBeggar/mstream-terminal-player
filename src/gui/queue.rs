//! The queue panel: the App's real queue as rows three cells tall — the
//! cover on the left at the card's own size, the title over the artist
//! over the album, the length on the last line where the hover [x] lands
//! (contract clauses 32 and 34), and the kit's live scrollbar down the
//! screen's edge. The playing row is told by colour and weight rather
//! than a mark: the column is thirty cells wide and the ▸ cost two of
//! them. An experiment, 2026-09-20; the rows grew from two lines to three
//! the same day, for a bigger cover.
//!
//! Covers ride the wall's discipline: the App's own claim, so a cover is
//! asked for once and from the row's own server (contract clause 30), and
//! a [`Slot`] per cover on view with caches of its own, paced by the
//! frame's encode budget. The slots are keyed by the cover, not the row's
//! place: an encoded picture draws anywhere for free, so a scroll moves
//! each row's cover with it and only a cover newly revealed pays an
//! encode — from the thumbnail, which has every pixel a 6x3 box can show.
//! A cover an overlay touched last frame — the header dropdown, a modal,
//! the tooltip — draws as the ▀-mosaic for that frame (the kit's
//! `Surface::overlay`): a picture's cells are skipped by the terminal
//! writer, so the overlay's edge and the frame after it leaves need plain
//! cells to repaint. Every other cover stays pixels.

use std::collections::{HashMap, HashSet};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::kit::theme::th;
use crate::kit::{dim, scroll_list, table_view};

use super::cover::{Pace, Slot};
use super::{Act, Gui, List, bar, bright_bold, put, sel, text_button};

/// The panel drawn by egui in the GUI's own window, a part of the Library's
/// frame (src/gui/middle.rs).
#[cfg(feature = "window")]
pub(super) mod egui_view;

/// The empty panel drawn by egui there: what it says, and the armed DJ's
/// openers.
#[cfg(feature = "window")]
mod empty;

/// The cover's cells: 6x3 is square at the common 10x20 font — the
/// now-playing card's cover, so the panel and the bar agree on a size.
const COVER_W: u16 = 6;
/// A row is as tall as its cover.
const ROW_H: u16 = 3;
/// The words start one cell of air past the cover.
const TEXT_X: u16 = COVER_W + 1;
/// The panel's width from its left edge to the screen's; the separator
/// stands two cells further left, and the rows begin under the title and
/// its rule on rows 2 and 3.
pub(super) const PANEL_W: u16 = 32;
pub(crate) const TOP: u16 = 4;

/// How many covers past the view stay encoded, so a wheel back finds
/// them warm.
const SLACK: usize = 8;

/// The least air between the head's `clear` and its count, in cells: one,
/// where the title keeps two from `clear`, so that an album's head keeps
/// its length — `12 tracks · 47:13` leaves one of the eighteen cells after
/// English `clear`.
const COUNT_GAP: u16 = 1;

pub(crate) struct QueueUi {
    /// A slot per cover on view, keyed by the art's id, each forked from
    /// the probed answer so it has caches of its own. A whole album shares
    /// one slot — one transmission, drawn on every row that wears it.
    slots: HashMap<u64, Slot>,
}

impl QueueUi {
    pub(crate) fn new() -> QueueUi {
        QueueUi { slots: HashMap::new() }
    }

    /// A resize changes the cell-to-pixel mapping every slot encoded
    /// against — the wall's rule, per cover.
    pub(crate) fn on_resize(&mut self) {
        for slot in self.slots.values_mut() {
            slot.on_resize();
        }
    }

    /// Every encode the panel's slots have paid — tests only.
    #[cfg(test)]
    fn encodes(&self) -> u32 {
        self.slots.values().map(Slot::encodes).sum()
    }
}

/// How many rows fit between the panel's head and the note line above
/// the bar: the single-line panel had `height - 13` lines to spend.
/// How many rows fit between the panel's head and the bar's seek line —
/// one row fewer while the screen keeps its tips line.
fn rows_that_fit(height: u16, footer: bool) -> usize {
    (height.saturating_sub(TOP + bar::BAR_ROWS + u16::from(footer)) / ROW_H) as usize
}

/// The queue row under screen row `y`, in the panel's current window —
/// what a grip drag is over (track-actions contract, clause 18).
pub(crate) fn row_at(gui: &Gui, y: u16) -> Option<usize> {
    if y < TOP {
        return None;
    }
    // Only the rows on screen: a drag past the last drawn row lands nowhere,
    // not on a row nobody can see.
    let row = usize::from((y - TOP) / ROW_H);
    if row >= fit(gui) {
        return None;
    }
    let index = gui.queue_view.scroll + row;
    (index < gui.app.queue.items.len()).then_some(index)
}

/// The panel's window this frame, whichever face draws it: its first item,
/// how many show, and the keyboard's cursor, shown only while the panel has
/// the keys and the keyboard holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Window {
    pub first: usize,
    pub visible: usize,
    pub selected: Option<usize>,
}

/// How many items fit in the last drawn frame ([`rows_that_fit`]).
pub(crate) fn fit(gui: &Gui) -> usize {
    rows_that_fit(gui.last_height, gui.footer())
}

/// The panel's step for this frame, `fit` items fitting, whichever face
/// draws it: the playing row revealed when the playing TRACK changes and
/// the cursor's when it moves, the scroll clamped and kept, the covers on
/// view claimed. Once a frame, at the panel's place in the draw. None with
/// an empty queue, which moves nothing.
pub(crate) fn frame(gui: &mut Gui, fit: usize) -> Option<Window> {
    let len = gui.app.queue.items.len();
    if len == 0 {
        return None;
    }
    // The view: the playing row is revealed only when it CHANGES, so the
    // wheel roams freely in between (the kit's table contract).
    let current = gui.app.queue.current;
    // The panel's cursor shows only while it has the keys AND the keyboard
    // holds the cursor (the kit's list-cursor law): a click hands the keys
    // over unlit, ↓ lights the row it played.
    let focused = gui.app.focus == crate::tui::app::Focus::Queue;
    let selected = if focused { gui.queue_view.shown(gui.app.queue.state.selected()) } else { None };
    // The playing TRACK, not its index: a row removed above it moves the
    // index and not the music, and must not yank the view.
    let playing_now = current.and_then(|i| gui.app.queue.items.get(i)).map(|t| t.filepath.clone());
    let started = playing_now != gui.last_playing;
    let reveal = started
        .then_some(current)
        .flatten()
        .or_else(|| (selected != gui.last_qsel).then_some(selected).flatten());
    gui.last_playing = playing_now;
    gui.last_qsel = selected;
    let (first, visible) = table_view(len, reveal, gui.queue_view.scroll, fit);
    gui.queue_view.scroll = first;

    // The covers these rows still owe the cache, claimed through the App's
    // own fetch in one batch — hashmap lookups after the first frame. The
    // rows go on record with it: what the panel shows is what the cache
    // must not evict (performance audit #91).
    let fetches = gui.app.claim_queue_art(first..first + visible);
    gui.pend(fetches);
    Some(Window { first, visible, selected })
}

/// The cells' cover slots, let go while egui draws the panel: a slot holds
/// the picture it last drew, and egui draws its covers in none of them.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) fn let_go_slots(gui: &mut Gui) {
    gui.queue.slots.clear();
}

pub(crate) fn draw(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    let x = area.width - PANEL_W;
    let footer = gui.footer();
    for y in 2..bar::top(area, footer) {
        put(frame, x - 2, y, "│", dim());
    }
    put(frame, x, 2, &t!("gui.queue.title"), dim());
    put(frame, x, 3, &"─".repeat(31), dim());
    let len = gui.app.queue.items.len();
    if len == 0 {
        put(frame, x, TOP, &t!("gui.queue.empty"), dim());
        // While the DJ is armed, the ways to give it an opening song (auto-dj
        // contract, clause 16).
        super::dj::draw_empty_queue(frame, gui, x, TOP, 31);
        return;
    }
    // The head is measured in cells, as the buffer spends them: counted in
    // letters, `clear` began a cell inside a title of wide ones (キュー),
    // where its first letter was never drawn, and a count with one in it
    // (`12 曲`) ended a cell past the rows' lengths.
    let cells = |text: &str| crate::kit::width(text) as u16;
    // The header's clear (track-actions contract, clause 20): a small dim
    // word two cells after the title, no confirmation.
    let cx = x + cells(&t!("gui.queue.title")) + 2;
    let w = text_button(frame, gui, cx, 2, &t!("gui.queue.clear"), false, Act::QueueClear);
    gui.ui.tip(Rect { x: cx, y: 2, width: w, height: 1 }, t!("gui.queue.clear_tip").to_string());
    let total: f64 = gui.app.queue.items.iter().filter_map(|t| t.metadata.duration).sum();
    let count = if len == 1 {
        t!("gui.queue.one").to_string()
    } else {
        t!("gui.queue.many", n = len).to_string()
    };
    // The count ends where the rows' lengths do and keeps COUNT_GAP from
    // `clear` (multi-server contract, clause 34): where it would come
    // nearer it loses the length, and where it still would it is left out
    // whole. Placed at the edge alone, it ran into `clear` past a hundred
    // minutes and was written over it in a long language.
    let timed = (total > 0.0).then(|| format!("{count} · {}", bar::fmt_time(total)));
    let right = area.width - 2;
    let room = right.saturating_sub(cx + w + COUNT_GAP);
    if let Some(head) = timed.into_iter().chain([count]).find(|head| cells(head) <= room) {
        put(frame, right - cells(&head), 2, &head, dim());
    }

    let current = gui.app.queue.current;
    let Some(Window { first, visible, selected }) = self::frame(gui, rows_that_fit(area.height, footer)) else {
        return;
    };

    // Split borrows: the rows are READ from the App while each slot's
    // caches are written — disjoint fields of the one Gui, the wall's
    // move, so a frame never clones a row or its decoded cover.
    let pace = Pace::frame();
    let mut on_view: HashSet<u64> = HashSet::new();
    {
        let Gui { app, queue: panel, ui, .. } = &mut *gui;
        // The words run from the cover's air to the column's last cell,
        // one short of the rule's end.
        let text_w = usize::from(area.width - 2 - x - TEXT_X);
        for (row, index) in (first..first + visible).enumerate() {
            let Some(item) = app.queue.items.get(index) else { break };
            let y = TOP + row as u16 * ROW_H;
            let is_current = current == Some(index);
            let is_sel = selected == Some(index);
            let rect = Rect { x, y, width: area.width - 1 - x, height: ROW_H };
            let hover = ui.hovers(rect);
            let (title_style, sub_style) = match (is_sel, is_current, hover) {
                // The panel's keyboard cursor (track-actions contract,
                // clause 19): the title line takes the selection colour.
                (true, _, _) => (sel().add_modifier(Modifier::BOLD), sel()),
                (false, true, _) => (
                    Style::default().fg(th().ok).add_modifier(Modifier::BOLD),
                    Style::default().fg(th().ok),
                ),
                (false, false, true) => (bright_bold(), dim()),
                (false, false, false) => (Style::default(), dim()),
            };
            if is_sel {
                let line = Rect { x: x + TEXT_X, y, width: (area.width - 2 - x - TEXT_X).max(1), height: 1 };
                frame.render_widget(ratatui::widgets::Block::default().style(sel()), line);
            }

            // The cover: the picture once it is decoded; the empty slot
            // frame — the card's idiom — until then, or for a track with
            // no art at all.
            let cover = Rect { x, y, width: COVER_W, height: ROW_H };
            let art = item
                .metadata
                .album_art
                .as_deref()
                .and_then(|file| app.art.get(file))
                .and_then(|art| art.as_ref());
            match art {
                Some(art) => {
                    let slot = panel
                        .slots
                        .entry(art.id())
                        .or_insert_with(|| Slot::new(app.graphics.fork()));
                    on_view.insert(art.id());
                    // Text where an overlay stood last frame — the dropdown,
                    // a modal, the tooltip — pixels everywhere else.
                    if ui.covered_last_frame(cover) {
                        slot.draw_mosaic(frame, cover, art);
                    } else {
                        slot.draw_paced(frame, cover, art, &pace);
                    }
                }
                None => bar::cover_slot(frame, x, y, COVER_W, ROW_H),
            }

            let title = item.title_or_file();
            // The DJ's rows wear a badge before the title (auto-dj contract,
            // clause 60): a classic pick and a sonic one differently.
            let badge = match (item.dj, crate::kit::theme::legacy_conhost()) {
                (None, _) => "",
                (Some(_), true) => "* ",
                (Some(mark), false) if mark.sonic => "≈ ",
                (Some(_), false) => "∞ ",
            };
            if !badge.is_empty() {
                put(frame, x + TEXT_X, y, badge, dim());
            }
            let shift = badge.chars().count();
            // On hover the title yields its tail to the grip and the sheet's
            // verb on this line (clauses 17–18).
            let title_w = if hover { text_w.saturating_sub(shift + 7) } else { text_w.saturating_sub(shift) };
            put(frame, x + TEXT_X + shift as u16, y, &bar::clip(title, title_w), title_style);

            // Under the title, the artist then the album, each on a line of
            // its own — a missing one lets the other rise, so the words
            // stand under the title rather than over a gap. The first of
            // them follows the row's colour; the second stays dim. The
            // last line also carries the length, right — or the hover [x]
            // in its place (contract clause 32) — and whatever word shares
            // that line is clipped for the wider of the two, so a hover
            // never moves it.
            let time = item.metadata.duration.map(bar::fmt_time).unwrap_or_default();
            let tail = time.chars().count().max(3) + 1;
            let subs = [item.metadata.artist.as_deref(), item.metadata.album.as_deref()]
                .into_iter()
                .flatten()
                .filter(|words| !words.is_empty());
            for (line, words) in subs.take(usize::from(ROW_H) - 1).enumerate() {
                let ly = y + 1 + line as u16;
                let room = if ly == y + ROW_H - 1 { text_w.saturating_sub(tail) } else { text_w };
                let style = if line == 0 { sub_style } else { dim() };
                put(frame, x + TEXT_X, ly, &bar::clip(words, room), style);
            }
            // A click anywhere on the row plays it; the [x] on hover wins
            // its own cells (last registered, first hit).
            ui.click(rect, Act::QueueRow(index));
            ui.context(rect, Act::QueueMore(index));
            let last = y + ROW_H - 1;
            if hover {
                // The grip and the sheet's verb on the first line (clauses
                // 17–18), registered after the row so they win their cells.
                // Each verb dim at rest and bright under the hand (the text
                // button's rule); the remove wears the destructive colour
                // only under the pointer, the kit's per-row remove.
                let grip = Rect { x: area.width - 7, y, width: 1, height: 1 };
                let grip_style = if ui.hovers(grip) { bright_bold() } else { dim() };
                put(frame, grip.x, y, if crate::kit::theme::legacy_conhost() { "=" } else { "≡" }, grip_style);
                ui.click(grip, Act::QueueGrip(index));
                ui.tip(grip, t!("gui.queue.grip_tip").to_string());
                let more = Rect { x: area.width - 5, y, width: 3, height: 1 };
                let more_style = if ui.hovers(more) { bright_bold() } else { dim() };
                put(frame, more.x, y, if crate::kit::theme::legacy_conhost() { "[.]" } else { "[⋯]" }, more_style);
                ui.click(more, Act::QueueMore(index));
                ui.tip(more, t!("gui.act.more_tip").to_string());
                let cell = Rect { x: area.width - 5, y: last, width: 3, height: 1 };
                let x_style = if ui.hovers(cell) {
                    Style::default().fg(th().danger).add_modifier(Modifier::BOLD)
                } else {
                    dim()
                };
                put(frame, cell.x, cell.y, "[x]", x_style);
                ui.click(cell, Act::QueueRemove(index));
                ui.tip(cell, t!("gui.queue.remove_tip").to_string());
            } else if !time.is_empty() {
                put(frame, area.width - 2 - time.chars().count() as u16, last, &time, dim());
            }
        }
        // The kit's live scrollbar down the screen's last column, the
        // rows' full height: it draws only when rows overflow, and its
        // endcaps, track and thumb answer the pointer.
        scroll_list(
            frame,
            ui,
            Rect {
                x: area.width - 1,
                y: TOP,
                width: 1,
                height: rows_that_fit(area.height, footer) as u16 * ROW_H,
            },
            len,
            visible,
            first,
            Act::ScrollBy(List::Queue, -1),
            Act::ScrollBy(List::Queue, 1),
            |first| Act::ScrollTo(List::Queue, first),
        );
    }
    // Slots for covers that have left the view are let go once the pool
    // outgrows the view by its slack — not before, so a wheel back finds
    // the last few still encoded.
    if gui.queue.slots.len() > on_view.len() + SLACK {
        gui.queue.slots.retain(|id, _| on_view.contains(id));
    }
    // Rows the budget turned away want the very next frame, not the next
    // poll tick — the event loop shortens its wait while this stands.
    if pace.starved() {
        gui.hot = true;
    }
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Position;
    use ratatui::style::Modifier;

    use super::super::{Act, Gui, List, render};
    use crate::api::types::{Track, TrackMetadata};
    use crate::config::Config;
    use crate::kit::theme::th;
    use crate::tui::app::{App, Effect, KnownServer, Origin, Queued, TunnelState};
    use crate::tui::worker::ApiCmd;

    const HOME: &str = "http://host:3000";
    /// The panel's left edge and the words' column on a 100-wide frame;
    /// the rows start on line 4, three lines apiece.
    const X: usize = 68;
    const TEXT: usize = 75;
    const BAR: u16 = 99;

    pub(crate) fn queued(
        filepath: &str,
        title: &str,
        artist: Option<&str>,
        art: Option<&str>,
        duration: f64,
        server: &str,
    ) -> Queued {
        Queued {
            dj: None,
            origin: Origin { server: server.to_string(), peer: None },
            track: Track {
                filepath: filepath.to_string(),
                metadata: TrackMetadata {
                    title: Some(title.to_string()),
                    artist: artist.map(str::to_string),
                    album_art: art.map(str::to_string),
                    duration: Some(duration),
                    ..TrackMetadata::default()
                },
            },
        }
    }

    /// A connected session on HOME with these rows queued.
    pub(crate) fn gui_with(rows: Vec<Queued>) -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.app.connected = true;
        gui.app.session.server = HOME.into();
        gui.app.session.server_id = HOME.into();
        gui.app.queue.items = rows;
        gui
    }

    fn two_rows() -> Gui {
        let mut first =
            queued("a.mp3", "Night Drive", Some("Moon Parade"), Some("aa.jpeg"), 252.0, HOME);
        first.track.metadata.album = Some("Late Shift".into());
        gui_with(vec![first, queued("b.mp3", "Aurora", None, None, 228.0, HOME)])
    }

    fn draw(gui: &mut Gui) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn lines(buffer: &Buffer) -> Vec<String> {
        let area = *buffer.area();
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    /// `n` cells of a line from column `x`, by character.
    fn cells(line: &str, x: usize, n: usize) -> String {
        line.chars().skip(x).take(n).collect()
    }

    fn solid_cover() -> crate::tui::art::Art {
        let png = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        crate::tui::art::decode(&bytes.into_inner()).unwrap()
    }

    fn art_asks(gui: &Gui) -> Vec<(String, Option<String>)> {
        gui.pending
            .iter()
            .filter_map(|e| match e {
                Effect::Api(ApiCmd::AlbumArt { file, reach, .. }) => {
                    Some((file.clone(), reach.as_ref().map(|r| r.base.clone())))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn rows_stand_three_tall_with_the_artist_and_album_under_the_title_and_no_mark() {
        let mut gui = two_rows();
        gui.app.queue.current = Some(0);
        let rows = lines(&draw(&mut gui));
        assert!(cells(&rows[4], TEXT, 11) == "Night Drive", "the title: {:?}", rows[4]);
        assert!(cells(&rows[5], TEXT, 11) == "Moon Parade", "the artist beneath: {:?}", rows[5]);
        assert!(cells(&rows[6], TEXT, 10) == "Late Shift", "the album beneath that: {:?}", rows[6]);
        assert_eq!(cells(&rows[6], 94, 4), "4:12", "the length on the last line");
        assert!(cells(&rows[7], TEXT, 6) == "Aurora", "the next row three lines down: {:?}", rows[7]);
        assert_eq!(cells(&rows[8], TEXT, 20).trim(), "", "no artist, no album: nothing rises");
        assert_eq!(cells(&rows[9], 94, 4), "3:48");
        for (y, row) in rows.iter().enumerate().take(20).skip(4) {
            let column: String = row.chars().skip(X - 2).collect();
            assert!(!column.contains('▸') && !column.contains('>'), "row {y} wears a mark: {column:?}");
        }
        // The slot frame holds the cover's cells while nothing is decoded.
        assert!(cells(&rows[4], X, 6).contains('╭'), "the slot frame: {:?}", cells(&rows[4], X, 6));
        assert_eq!(cells(&rows[4], BAR as usize, 1), " ", "two rows: no scrollbar");
    }

    #[test]
    fn a_lone_album_rises_under_the_title() {
        let mut only_album = queued("c.mp3", "Cassini IV", None, None, 200.0, HOME);
        only_album.track.metadata.album = Some("Orbital".into());
        let mut gui = gui_with(vec![only_album]);
        let rows = lines(&draw(&mut gui));
        assert!(cells(&rows[5], TEXT, 7) == "Orbital", "the album takes the artist's line: {:?}", rows[5]);
        assert_eq!(cells(&rows[6], TEXT, 18).trim(), "", "and leaves the last line to the length");
        assert_eq!(cells(&rows[6], 94, 4), "3:20");
    }

    #[test]
    fn the_playing_row_is_told_by_colour_and_weight() {
        let mut gui = two_rows();
        gui.app.queue.current = Some(0);
        let buffer = draw(&mut gui);
        let title = &buffer[(TEXT as u16, 4)];
        assert_eq!(title.fg, th().ok, "the playing title wears the ok colour");
        assert!(title.modifier.contains(Modifier::BOLD), "and weight");
        let artist = &buffer[(TEXT as u16, 5)];
        assert_eq!(artist.fg, th().ok, "its artist line follows the colour");
        assert!(!artist.modifier.contains(Modifier::BOLD), "without the weight");
        let album = &buffer[(TEXT as u16, 6)];
        assert_ne!(album.fg, th().ok, "the album line stays dim");
        let other = &buffer[(TEXT as u16, 7)];
        assert_ne!(other.fg, th().ok, "the row that is not playing does not");
    }

    #[test]
    fn covers_are_claimed_once_and_through_the_rows_own_server() {
        let other = "http://other:3000";
        let mut gui = gui_with(vec![
            queued("a.mp3", "Home", None, Some("aa.jpeg"), 200.0, HOME),
            queued("b.mp3", "Away", None, Some("bb.jpeg"), 200.0, other),
            queued("c.mp3", "Plain", None, None, 200.0, HOME),
        ]);
        gui.app.servers.push(KnownServer {
            id: other.into(),
            name: "Other".into(),
            token: Some("tok".into()),
            username: None,
            self_signed: false,
            peer: None,
            pairing: None, dj: Default::default(),
        });
        draw(&mut gui);
        let asks = art_asks(&gui);
        assert_eq!(asks.len(), 2, "one ask per cover the rows name: {asks:?}");
        assert!(asks.contains(&("aa.jpeg".to_string(), None)), "the session's own row: {asks:?}");
        assert!(
            asks.contains(&("bb.jpeg".to_string(), Some(other.to_string()))),
            "the other server's row asks its own server: {asks:?}"
        );
        let reach = gui.pending.iter().find_map(|e| match e {
            Effect::Api(ApiCmd::AlbumArt { file, reach, .. }) if file == "bb.jpeg" => reach.clone(),
            _ => None,
        });
        assert_eq!(reach.unwrap().token.as_deref(), Some("tok"), "with its token");

        // A second frame finds every cover claimed and asks for nothing.
        draw(&mut gui);
        assert_eq!(art_asks(&gui).len(), 2, "the claim keeps the panel from asking twice");
    }

    #[test]
    fn a_row_on_a_tunnel_that_is_down_waits_to_be_claimed() {
        let id = crate::quickconnect::testing::sample_id();
        let mut gui =
            gui_with(vec![queued("t.mp3", "Far", None, Some("cc.jpeg"), 200.0, &id)]);
        draw(&mut gui);
        assert!(art_asks(&gui).is_empty(), "nothing to ask while the tunnel is closed");
        assert!(!gui.app.art.contains_key("cc.jpeg"), "and no placeholder stands in the way");
        assert!(
            super::super::next_wait(&gui) > std::time::Duration::ZERO,
            "a refused claim sends nothing: the loop waits, it does not spin"
        );

        gui.app.tunnels.insert(
            id,
            TunnelState::Up {
                local_url: "http://127.0.0.1:5555".into(),
                local_token: "lt".into(),
                status: crate::quickconnect::TunnelStatus::Connected,
                path: None,
            },
        );
        draw(&mut gui);
        let asks = art_asks(&gui);
        assert_eq!(asks, vec![("cc.jpeg".to_string(), Some("http://127.0.0.1:5555".to_string()))]);
        let reach = gui.pending.iter().find_map(|e| match e {
            Effect::Api(ApiCmd::AlbumArt { reach, .. }) => reach.clone(),
            _ => None,
        });
        assert_eq!(reach.unwrap().local_token.as_deref(), Some("lt"), "over the bridge, with its token");
    }

    #[test]
    fn a_decoded_cover_fills_the_rows_left_cells() {
        let mut gui = two_rows();
        gui.app.art.insert("aa.jpeg".into(), Some(solid_cover()));
        let rows = lines(&draw(&mut gui));
        for y in [4usize, 5, 6] {
            let cover = cells(&rows[y], X, 6);
            assert!(
                cover.chars().all(|c| "█▀▄".contains(c)),
                "the mosaic holds the cells of line {y}: {cover:?}"
            );
        }
        // The row without art keeps the frame.
        assert!(cells(&rows[7], X, 6).contains('╭'));
    }

    #[test]
    fn the_hover_x_takes_the_lengths_place_on_the_last_line() {
        let mut gui = two_rows();
        gui.ui.pointer = Some(Position { x: 80, y: 4 });
        let buf = draw(&mut gui);
        let rows = lines(&buf);
        assert_eq!(cells(&rows[6], 95, 3), "[x]", "the [x] on the hovered row's last line");
        assert_ne!(buf[(95, 6)].fg, th().danger, "dim until the hand reaches it");
        // The verbs answer the hand one by one: the remove in the
        // destructive colour, the sheet's verb bright like a text button.
        gui.ui.pointer = Some(Position { x: 96, y: 6 });
        let buf = draw(&mut gui);
        assert_eq!(buf[(95, 6)].fg, th().danger, "the [x] under the pointer wears the destructive colour");
        assert!(buf[(95, 6)].modifier.contains(Modifier::BOLD));
        gui.ui.pointer = Some(Position { x: 96, y: 4 });
        let buf = draw(&mut gui);
        assert_eq!(buf[(95, 4)].fg, th().bright, "the [⋯] under the pointer brightens");
        gui.ui.pointer = Some(Position { x: 80, y: 4 });
        let rows = lines(&draw(&mut gui));
        assert!(!rows[6].contains("4:12"), "in the length's place: {:?}", rows[6]);
        assert!(cells(&rows[6], TEXT, 10) == "Late Shift", "the album did not move");
        assert_eq!(cells(&rows[9], 94, 4), "3:48", "the other row keeps its length");
        assert_eq!(gui.ui.hit(Position { x: 96, y: 6 }), Some(Act::QueueRemove(0)));
        assert_eq!(gui.ui.hit(Position { x: 80, y: 6 }), Some(Act::QueueRow(0)), "any line plays");
        assert_eq!(gui.ui.hit(Position { x: 80, y: 8 }), Some(Act::QueueRow(1)));
    }

    #[test]
    fn a_cover_stands_down_only_under_an_overlay_and_only_while_it_stands() {
        use ratatui_image::picker::ProtocolType;
        // Two rows with covers of their own; two saved servers, so the
        // header dropdown is tall enough (five lines from line 1) to stand
        // over the first row's cover and not the second's.
        let mut gui = gui_with(vec![
            queued("a.mp3", "First", None, Some("aa.jpeg"), 200.0, HOME),
            queued("b.mp3", "Second", None, Some("bb.jpeg"), 200.0, HOME),
        ]);
        gui.config.servers = vec![
            crate::config::ServerEntry { url: "http://attic.local:3000".into(), ..Default::default() },
            crate::config::ServerEntry { url: "http://office.local:3000".into(), ..Default::default() },
        ];
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        gui.app.art.insert("aa.jpeg".into(), Some(solid_cover()));
        gui.app.art.insert("bb.jpeg".into(), Some(solid_cover()));
        let placeholders = |buffer: &Buffer, y: u16| buffer[(X as u16, y)].symbol().contains('\u{10EEEE}');
        let mosaic = |buffer: &Buffer, y: u16| "█▀▄".contains(buffer[(X as u16, y)].symbol());

        settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 2, "both covers encoded");

        // The dropdown opens: this frame draws before it and does not know
        // yet; the frame after, the first row's uncovered line is text and
        // the second row is still pixels.
        gui.servers.drop_open = true;
        draw(&mut gui);
        let buffer = draw(&mut gui);
        assert!(mosaic(&buffer, 6), "the touched cover's free line is text: {:?}", buffer[(X as u16, 6)].symbol());
        assert!(placeholders(&buffer, 7), "the cover below the dropdown keeps its pixels");

        // It closes: one more frame of text repaints what it wrote, then
        // the pixels return — from the warm cache, no encode.
        gui.servers.drop_open = false;
        let buffer = draw(&mut gui);
        assert!(mosaic(&buffer, 4), "the frame after the overlay leaves is text");
        let buffer = draw(&mut gui);
        assert!(placeholders(&buffer, 4), "then pixels again");
        assert_eq!(gui.queue.encodes(), 2, "the overlay's passing cost no encode");
    }

    fn ten_rows() -> Gui {
        gui_with(
            (0..10)
                .map(|i| queued(&format!("{i}.mp3"), &format!("Track {i:02}"), None, None, 100.0, HOME))
                .collect(),
        )
    }

    #[test]
    fn the_view_holds_as_many_rows_as_fit_and_the_wheel_moves_it() {
        let mut gui = ten_rows();
        let all = lines(&draw(&mut gui)).join("\n");
        assert_eq!(super::rows_that_fit(30, false), 7);
        assert!(all.contains("Track 06") && !all.contains("Track 07"), "seven rows fit above the bar:\n{all}");

        gui.queue_view.scroll = 7;
        let all = lines(&draw(&mut gui)).join("\n");
        assert!(all.contains("Track 09") && !all.contains("Track 02"), "the wheel clamps to the end:\n{all}");
        assert_eq!(gui.queue_view.scroll, 3, "and the offset is written back clamped");
    }

    /// The panel's step is one for either face: `frame` called on its own, as
    /// a face other than the cells' calls it, leaves the panel where the
    /// cells' draw leaves it. The playing row is revealed once, when the
    /// TRACK changes and not when its index does; the cursor's row when it
    /// moves, and only while the panel has the keys and the keyboard holds
    /// it; in between the wheel's scroll is kept, clamped; each cover that
    /// comes into view is asked for once. An empty queue has no window and
    /// moves nothing. A face with a step of its own would yank the view from
    /// the wheel, or leave covers unasked for and free to be let go.
    #[test]
    fn the_queue_window_is_the_cells_window() {
        use crate::tui::app::Focus;
        use super::Window;
        let ten = || {
            let row = |i: usize| queued(&format!("{i}.mp3"), &format!("Track {i:02}"), None, Some(&format!("c{i}.jpeg")), 100.0, HOME);
            gui_with((0..10).map(row).collect())
        };
        // What happens; then the first of the seven rows on view, the
        // cursor's row, and the covers asked for on the way.
        type Step = (&'static str, fn(&mut Gui), usize, Option<usize>, std::ops::Range<usize>);
        let steps: [Step; 13] = [
            ("at rest", |_| {}, 0, None, 0..7),
            ("nothing new", |_| {}, 0, None, 0..0),
            ("a track starts below the view", |gui| gui.app.queue.current = Some(9), 3, None, 7..10),
            ("the wheel leaves it", |gui| gui.queue_view.scroll = 0, 0, None, 0..0),
            (
                "a row above it goes: its index moves, not the music",
                |gui| {
                    gui.app.queue.items.remove(0);
                    gui.app.queue.current = Some(8);
                },
                0,
                None,
                0..0,
            ),
            (
                "the panel takes the keys, its cursor stowed",
                |gui| {
                    gui.app.focus = Focus::Queue;
                    gui.app.queue.state.select(Some(8));
                },
                0,
                None,
                0..0,
            ),
            ("the keyboard picks the cursor up", |gui| gui.queue_view.held = true, 2, Some(8), 0..0),
            ("the wheel leaves it", |gui| gui.queue_view.scroll = 0, 0, Some(8), 0..0),
            ("the cursor walks up a row", |gui| gui.app.queue.state.select(Some(7)), 1, Some(7), 0..0),
            (
                "the cursor walks as a track starts: the track's row is the one revealed",
                |gui| {
                    gui.app.queue.state.select(Some(8));
                    gui.app.queue.current = Some(0);
                },
                0,
                Some(8),
                0..0,
            ),
            ("the wheel turns past the end", |gui| gui.queue_view.scroll = 99, 2, Some(8), 0..0),
            ("the keys leave the panel", |gui| gui.app.focus = Focus::Browser, 2, None, 0..0),
            ("the music stops", |gui| gui.app.queue.current = None, 2, None, 0..0),
        ];
        let (mut drawn, mut stepped) = (ten(), ten());
        // What the shell keeps of the frame before the panel's place in it.
        (stepped.last_width, stepped.last_height) = (100, 30);
        assert_eq!(super::fit(&stepped), 7, "the rows the cells fit at 30");
        let kept = |gui: &Gui| (gui.queue_view.scroll, gui.last_playing.clone(), gui.last_qsel, art_asks(gui));
        for (what, step, first, selected, asked) in steps {
            for gui in [&mut drawn, &mut stepped] {
                gui.pending.clear();
                step(gui);
            }
            let fit = super::fit(&stepped);
            let window = super::frame(&mut stepped, fit).expect("rows queued");
            assert_eq!(window, Window { first, visible: 7, selected }, "{what}");
            let mut covers = art_asks(&stepped);
            covers.sort();
            let owed: Vec<(String, Option<String>)> = asked.map(|i| (format!("c{i}.jpeg"), None)).collect();
            assert_eq!(covers, owed, "{what}: the covers asked for");

            let buffer = draw(&mut drawn);
            assert_eq!(kept(&stepped), kept(&drawn), "{what}: as the cells leave it");
            let shown = lines(&buffer);
            for k in 0..window.visible {
                let (title, y) = (drawn.app.queue.items[first + k].title_or_file(), 4 + 3 * k);
                assert_eq!(cells(&shown[y], TEXT, 8), title, "{what}: the cells' row {k}");
                let lit = buffer[(TEXT as u16, y as u16)].bg == th().accent;
                assert_eq!(lit, window.selected == Some(first + k), "{what}: the cells' cursor, row {k}");
            }
        }

        // The queue ran out: no window, and nothing the panel keeps moves.
        for gui in [&mut drawn, &mut stepped] {
            gui.app.queue.items.clear();
            gui.queue_view.scroll = 2;
            (gui.last_playing, gui.last_qsel) = (Some("5.mp3".into()), Some(5));
            gui.pending.clear();
        }
        let before = kept(&stepped);
        assert_eq!(super::frame(&mut stepped, 7), None);
        assert_eq!(kept(&stepped), before, "an empty queue moves nothing");
        draw(&mut drawn);
        assert_eq!(kept(&drawn), before, "nor do the cells");

        // Fewer rows on a shorter frame, a row less under the tips line.
        stepped.last_height = 24;
        stepped.config.gui.key_hints = true;
        assert_eq!(super::fit(&stepped), 4);
    }

    #[test]
    fn the_scrollbar_stands_on_overflow_and_its_ends_and_track_answer() {
        let mut gui = ten_rows();
        let rows = lines(&draw(&mut gui));
        // Down the screen's last column, the rows' full height: twenty-one
        // lines for seven rows of three, ending on the row above the bar.
        assert_eq!(cells(&rows[4], BAR as usize, 1), "▲", "the top cap: {:?}", rows[4]);
        assert_eq!(cells(&rows[24], BAR as usize, 1), "▼", "the bottom cap: {:?}", rows[24]);
        assert_eq!(cells(&rows[5], BAR as usize, 1), "█", "the thumb at the top while first is 0");
        assert_eq!(gui.ui.hit(Position { x: BAR, y: 24 }), Some(Act::ScrollBy(List::Queue, 1)));
        assert_eq!(gui.ui.hit(Position { x: BAR, y: 4 }), Some(Act::ScrollBy(List::Queue, -1)));
        assert!(
            matches!(gui.ui.hit(Position { x: BAR, y: 17 }), Some(Act::ScrollTo(List::Queue, _))),
            "a track cell jumps"
        );
        gui.act(Act::ScrollBy(List::Queue, 1));
        assert_eq!(gui.queue_view.scroll, 1);
        gui.act(Act::ScrollTo(List::Queue, 4));
        let rows = lines(&draw(&mut gui));
        // Ten rows, seven on view: the jump clamps to the last window.
        assert!(rows[4].contains("Track 03"), "the jump landed, clamped: {:?}", rows[4]);
        assert_eq!(cells(&rows[17], BAR as usize, 1), "█", "the thumb rode to the end");
        // The wheel over the panel rides the same act, from the clamped 3.
        gui.wheel(Position { x: 90, y: 10 }, -1);
        assert_eq!(gui.queue_view.scroll, 2);
    }

    /// Ten rows, each with a cover of its own decoded and waiting.
    fn ten_covered_rows() -> Gui {
        use ratatui_image::picker::ProtocolType;
        let mut gui = gui_with(
            (0..10)
                .map(|i| {
                    queued(&format!("{i}.mp3"), &format!("Track {i:02}"), None, Some(&format!("c{i}.jpeg")), 100.0, HOME)
                })
                .collect(),
        );
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        for i in 0..10 {
            gui.app.art.insert(format!("c{i}.jpeg"), Some(solid_cover()));
        }
        gui
    }

    /// Frames until the budget has let every cover on view upgrade.
    fn settle(gui: &mut Gui) -> Buffer {
        let mut buffer = draw(gui);
        for _ in 0..10 {
            if !gui.hot {
                break;
            }
            buffer = draw(gui);
        }
        buffer
    }

    #[test]
    fn a_scroll_moves_the_covers_with_their_rows_and_encodes_only_the_new_one() {
        let mut gui = ten_covered_rows();
        settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 7, "seven covers on view, seven encodes");

        gui.act(Act::ScrollBy(List::Queue, 1));
        settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 8, "one row came into view: one encode, six covers moved");

        gui.act(Act::ScrollBy(List::Queue, -1));
        settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 8, "and back: the cover that left was still warm");

        // The pool holds the view plus its slack, then lets the rest go.
        for _ in 0..5 {
            gui.act(Act::ScrollBy(List::Queue, 1));
            settle(&mut gui);
        }
        assert_eq!(gui.queue.encodes(), 10, "every cover encoded once on its way through");
        assert!(gui.queue.slots.len() <= 5 + super::SLACK, "{} slots", gui.queue.slots.len());
    }

    /// The cells' cover slots go whole once another face draws the panel,
    /// their pictures with them, and the cells' next draw makes them again:
    /// kept, they would hold every cover the cells last drew while nothing
    /// draws in them.
    #[test]
    fn the_cover_slots_let_go_are_made_again_by_the_cells_next_draw() {
        let mut gui = ten_covered_rows();
        settle(&mut gui);
        assert_eq!((gui.queue.slots.len(), gui.queue.encodes()), (7, 7));
        super::let_go_slots(&mut gui);
        assert!(gui.queue.slots.is_empty());
        settle(&mut gui);
        assert_eq!((gui.queue.slots.len(), gui.queue.encodes()), (7, 7), "seven new slots, an encode each");
    }

    #[test]
    fn the_playing_rows_original_leaves_its_cover_in_the_panel_as_drawn() {
        // The panel shows the server's small copies; the track that starts
        // asks for its cover's original (performance audit #92). Landing
        // under a new id, it was a new slot for the row: a re-encode, a
        // new kitty image on every track change, and the old one held
        // until the pool's slack ran out (the integration check).
        use crate::tui::worker::Event;
        use ratatui_image::picker::ProtocolType;
        let mut gui = gui_with(vec![
            queued("a.mp3", "First", None, Some("aa.jpeg"), 200.0, HOME),
            queued("b.mp3", "Second", None, Some("bb.jpeg"), 200.0, HOME),
        ]);
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        let cover = |side: u32, rgb: [u8; 3]| {
            let png = image::RgbImage::from_pixel(side, side, image::Rgb(rgb));
            let mut bytes = std::io::Cursor::new(Vec::new());
            png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            crate::tui::art::decode(&bytes.into_inner()).unwrap()
        };
        draw(&mut gui);
        assert_eq!(art_asks(&gui).len(), 2, "the panel claims both, small");
        for (file, rgb) in [("aa.jpeg", [200, 40, 40]), ("bb.jpeg", [40, 40, 200])] {
            let art = Some(cover(256, rgb));
            gui.app.apply_event(Event::AlbumArt { file: file.into(), art, settled: true, small: true });
        }
        settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 2);

        // The card shows the small copy meanwhile, as the row does.
        let asked = gui.app.play_index(1);
        let original = Effect::Api(ApiCmd::AlbumArt { file: "bb.jpeg".into(), reach: None, small: false });
        assert!(asked.contains(&original), "{asked:?}");
        let buffer = settle(&mut gui);
        assert_eq!(lines(&buffer).concat().matches("a=T").count(), 1, "the card's picture");

        let full = cover(640, [40, 40, 200]);
        let bytes = full.source().to_vec();
        let art = Some(full);
        gui.app.apply_event(Event::AlbumArt { file: "bb.jpeg".into(), art, settled: true, small: false });
        let buffer = settle(&mut gui);
        assert_eq!(gui.queue.encodes(), 2, "the row's picture is the one it drew");
        assert_eq!(gui.queue.slots.len(), 2, "in the slot it drew it in");
        let sent = lines(&buffer).concat();
        assert!(!sent.contains("_G"), "nothing goes to the terminal again, the card's picture included");
        let held = gui.app.art["bb.jpeg"].as_ref().unwrap();
        assert_eq!(held.source(), &bytes[..], "while the big box has the original's bytes");
    }

    #[test]
    fn rows_sharing_a_cover_share_one_slot_and_one_encode() {
        use ratatui_image::picker::ProtocolType;
        let mut gui = gui_with(
            (0..5)
                .map(|i| queued(&format!("{i}.mp3"), &format!("Track {i}"), None, Some("aa.jpeg"), 100.0, HOME))
                .collect(),
        );
        gui.app.graphics = crate::tui::graphics::Graphics::forced(ProtocolType::Kitty);
        gui.app.art.insert("aa.jpeg".into(), Some(solid_cover()));
        let buffer = settle(&mut gui);
        assert_eq!(gui.queue.slots.len(), 1, "one album, one slot");
        assert_eq!(gui.queue.encodes(), 1, "transmitted once");
        for row in 0..5u16 {
            let y = 4 + row * 3;
            assert!(
                buffer[(X as u16, y)].symbol().contains('\u{10EEEE}'),
                "row {row} wears the picture by reference"
            );
        }
    }

    /// `n` rows that play `total` seconds between them, the first taking
    /// what the others leave, so the sum is exact.
    fn queue_of(n: usize, total: f64) -> Gui {
        let each = (total / n as f64).floor();
        let rows = (0..n).map(|i| {
            let length = if i == 0 { total - each * (n - 1) as f64 } else { each };
            queued(&format!("{i}.mp3"), &format!("Track {i}"), None, None, length, HOME)
        });
        gui_with(rows.collect())
    }

    /// The head's count keeps a cell from `clear` and gives way to it
    /// (multi-server contract, clause 34): where it would come nearer it
    /// loses its length, and where it still would it is left out whole.
    /// Past a hundred minutes the head read `clear12 tracks · 138:49`.
    #[test]
    fn the_heads_count_keeps_a_cell_from_clear_and_gives_its_length_up_first() {
        let _en = crate::setup::tests::in_locale("en");
        // Rows, the seconds they play, and the head at the 100 x 30 floor
        // from the panel's left edge to the count's last cell, column 97.
        let heads = [
            (1, 228.0, "QUEUE  clear    1 track · 3:48"),
            // Eighteen cells after `clear`: the length stands, a cell to spare.
            (12, 2329.0, "QUEUE  clear 12 tracks · 38:49"),
            // A hundred minutes and more: a cell short, the length goes.
            (12, 8329.0, "QUEUE  clear         12 tracks"),
            // Many tracks: four figures leave no room for the length.
            (1000, 500.0, "QUEUE  clear       1000 tracks"),
        ];
        for (n, total, head) in heads {
            let rows = lines(&draw(&mut queue_of(n, total)));
            assert_eq!(cells(&rows[2], X, 30), head, "{n} rows, {total} s");
            assert_eq!(cells(&rows[2], X + 30, 1), " ", "{n} rows: the count ends with the rows' lengths");
        }
    }

    /// A long title leaves the count little room: German's head keeps
    /// eight cells for it past a cell of air, where a dozen tracks stand
    /// without their length and a hundred not at all. Both were written
    /// over `leeren`.
    #[test]
    fn under_a_long_title_the_count_gives_up_its_length_then_itself() {
        let Some(_) = crate::setup::tests::in_own_process(&["de"]) else { return };
        let heads = [
            (1, 228.0, "WARTESCHLANGE  leeren  1 Titel"),
            (12, 2329.0, "WARTESCHLANGE  leeren 12 Titel"),
            (123, 8329.0, "WARTESCHLANGE  leeren         "),
        ];
        for (n, total, head) in heads {
            let rows = lines(&draw(&mut queue_of(n, total)));
            assert_eq!(cells(&rows[2], X, 31), format!("{head} "), "{n} rows, {total} s");
        }
    }

    /// In every language the head is measured in cells: the title, `clear`
    /// two cells after it, and the count ending on column 97 with the rows'
    /// lengths, at least a cell after `clear` — with its length only where
    /// that leaves room for it, and left out only where it leaves none for
    /// the count alone. Counted in letters, `clear` began a cell inside
    /// キュー, which hid its first letter, and touched 队列, and a count with
    /// a wide letter ended a cell long.
    #[test]
    fn the_head_is_measured_in_cells_and_its_count_gives_way_in_every_language() {
        use rust_i18n::t;
        let codes = ["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];
        let Some(code) = crate::setup::tests::in_own_process(&codes) else { return };
        let width = |text: &str| crate::kit::width(text);
        // Words as the buffer holds them: a wide letter in its first cell,
        // its second blank.
        let as_cells = |text: &str| -> String {
            use unicode_segmentation::UnicodeSegmentation;
            let blanks = |g: &str| " ".repeat(crate::kit::grapheme_cells(g).saturating_sub(1));
            text.graphemes(true).map(|g| format!("{g}{}", blanks(g))).collect()
        };
        let (title, clear) = (t!("gui.queue.title").to_string(), t!("gui.queue.clear").to_string());
        let at = X + width(&title) + 2;
        let end = at + width(&clear);
        for (n, total) in [(1, 228.0), (12, 2329.0), (12, 8329.0), (123, 8329.0), (1234, 500.0)] {
            let buffer = draw(&mut queue_of(n, total));
            let span = |x: usize, w: usize| (x..x + w).map(|x| buffer[(x as u16, 2)].symbol()).collect::<String>();
            let what = format!("{code}, {n} rows, {total} s: {:?}", span(X, 32));
            assert_eq!(span(X, width(&title)), as_cells(&title), "{what}: the title");
            assert_eq!(span(at - 2, 2), "  ", "{what}: two cells after the title");
            assert_eq!(span(at, width(&clear)), as_cells(&clear), "{what}: `clear`");

            let count = if n == 1 { t!("gui.queue.one").to_string() } else { t!("gui.queue.many", n = n).to_string() };
            let timed = format!("{count} · {}", super::bar::fmt_time(total));
            // From `clear`'s end to the count's last cell, and the cell past it.
            let room = 98 - end;
            let after = span(end, room);
            assert_eq!(span(98, 1), " ", "{what}: nothing past the rows' lengths");
            let shown = [&timed, &count].into_iter().find(|words| after.ends_with(&as_cells(words)));
            match shown {
                Some(words) => {
                    let gap = room - width(words);
                    assert!(gap >= 1, "{what}: a cell at least between `clear` and the count");
                    assert_eq!(after, format!("{}{}", " ".repeat(gap), as_cells(words)), "{what}");
                    if *words == count {
                        assert!(width(&timed) >= room, "{what}: the length went with room for it");
                    }
                }
                None => {
                    assert_eq!(after.trim(), "", "{what}: no count, and nothing in its place");
                    assert!(width(&count) >= room, "{what}: the count went with room for it");
                }
            }
        }
    }

    /// The panel with a cover decoded, same eyeball as the shell's:
    /// `cargo test dump_queue_panel -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_queue_panel() {
        let mut first =
            queued("a.mp3", "Night Drive", Some("Moon Parade"), Some("aa.jpeg"), 252.0, HOME);
        first.track.metadata.album = Some("Late Shift".into());
        let mut gui = gui_with(vec![
            first,
            queued("b.mp3", "Aurora Over the Long Meadow Road", Some("The Very Long Band Name Ensemble"), None, 228.0, HOME),
            queued("c.mp3", "Cassini IV", Some("Orbital Drift"), Some("aa.jpeg"), 3725.0, HOME),
            queued("d.mp3", "Fourth", None, None, 100.0, HOME),
            queued("e.mp3", "Fifth", None, None, 100.0, HOME),
            queued("f.mp3", "Sixth, off the end", None, None, 100.0, HOME),
        ]);
        gui.app.queue.current = Some(1);
        gui.app.art.insert("aa.jpeg".into(), Some(solid_cover()));
        for row in lines(&draw(&mut gui)) {
            println!("|{row}|");
        }
    }
}
