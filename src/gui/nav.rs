//! The Library's nav column, the shell's left edge: Files and Search, the
//! LIBRARY group's eight rooms, the TOOLS the session can use, packed, and
//! Settings alone on the content's last row, with the rule between the
//! column and the room. Which line each stands on, and how far the rooms
//! rise on a short frame, is counted once ([`lines`]) for whichever face
//! draws the column; its cells face is here ([`draw`]), moved whole from
//! the shell.

use std::ops::Range;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::kit::dim;
use crate::kit::theme::th;

use super::{
    ALBUMS_NAV, Act, DISCOVER_NAV, DJ_NAV, FILES_NAV, Gui, LAST_PLAYED_NAV, MOST_PLAYED_NAV, NAV,
    PEER_RECS_NAV, PLAYLISTS_NAV, RATED_NAV, RECENT_NAV, SEARCH_NAV, SONIC_NAV, TORRENT_NAV,
    YOUTUBE_NAV, bar, bright_bold, content_rect, discover, forward_glyph, peer_recs, put, ytdl,
};

/// The column drawn by egui in the GUI's own window, in the Library's frame.
#[cfg(feature = "window")]
pub(super) mod egui_view;

/// The TOOLS group's rooms, top to bottom (not `NAV`'s order: the sonic
/// room's index is below Auto DJ's, and Peer recs is last in the array but
/// drawn under Discover; peer-recs contract §1.1).
pub(super) const TOOLS: [usize; 6] = [DJ_NAV, SONIC_NAV, DISCOVER_NAV, PEER_RECS_NAV, TORRENT_NAV, YOUTUBE_NAV];

/// Whether the nav draws room `i`: absent is absent, never greyed.
pub(super) fn shown(gui: &Gui, i: usize) -> bool {
    match i {
        // The sonic room rides the ping's flag: no placeholder row, and
        // digit 9 goes dead with it (contract §1).
        SONIC_NAV => gui.app.capabilities.discovery_path,
        // The Discover room likewise, and not for a peer's guest, who has
        // no history there (discovery-page clause 1).
        DISCOVER_NAV => discover::gate(&gui.app),
        // The Peer recs room rides the four flags and an own session, until
        // a re-ping says the network is off (peer-recs contract §1.1). No
        // `connected` term, as Discover has none: a short disconnect keeps
        // the row (plan D31).
        PEER_RECS_NAV => peer_recs::gate(&gui.app),
        // Add YouTube shows where its room can work (add-from-youtube
        // clause 1).
        YOUTUBE_NAV => ytdl::available(gui),
        // A peer has no playlists, no play counts for its guest
        // (library-rooms clause 23) and no ratings (clause 37).
        PLAYLISTS_NAV | LAST_PLAYED_NAV | MOST_PLAYED_NAV | RATED_NAV => gui.app.session.peer.is_none(),
        _ => true,
    }
}

/// One line of the column, as the cells place it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    /// LIBRARY or TOOLS, while the rise leaves it its row.
    Heading { row: u16, words: String },
    /// A room the nav shows: its row, its index in [`NAV`], its name,
    /// whether it is the room up and, for Auto DJ, whether the DJ is armed
    /// (its dot).
    Room { row: u16, index: usize, label: String, current: bool, armed: bool },
}

/// The column's lines, in the cells' draw order (the headings, then the
/// rooms in [`NAV`]'s, which is not top to bottom), and the rows its rule
/// runs, from row 2 to the bar's top.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lines {
    pub lines: Vec<Line>,
    pub rule: Range<u16>,
}

/// The column's lines in a frame `area` big, the one count both faces place
/// them by.
pub(crate) fn lines(gui: &Gui, area: Rect) -> Lines {
    // Files and Search at the top; the LIBRARY group's eight rooms, each
    // on its own line (the rows a peer hides are its last four); then the
    // tools, the record's desktop-rail group: Auto DJ, the
    // capability-gated sonic room, the Discover room, the Peer recs room,
    // Add torrent and the gated Add YouTube, packed — a hidden room's line
    // goes to the rooms under it, so the group never shows a hole. With all
    // six, nineteen rows, to Add YouTube's 20. Where Settings, on the
    // content's last row, would meet the last of them, the rooms rise a
    // line at a time and only as far as they must: into the blank under
    // Search, then over the TOOLS heading, then over the LIBRARY heading,
    // and last, with all six tools at the 100 × 24 floor with key hints on,
    // into the blank row under the top tabs, Files and Search with them —
    // so Settings keeps the last row alone (discovery-page clause 2,
    // peer-recs contract §1.1).
    //
    // The Settings row sits on the content's last row, above the bar.
    let set_y = content_rect(area.width, area.height, gui.queue_open, gui.footer()).bottom() - 1;
    let tools: Vec<usize> = TOOLS.into_iter().filter(|&i| shown(gui, i)).collect();
    // How many lines the rooms rise: the last tool, on 14 + its count
    // (Add YouTube's 20 with all six), ends above Settings. The LIBRARY
    // group rises past the blank and, on the third line, its heading; the
    // tools past the TOOLS heading as well; on the fourth, everything from
    // Files down moves into row 1. The rule `│` still starts on row 2.
    let rise = (15 + tools.len() as u16).saturating_sub(set_y).min(4);
    let lift = rise.min(1) + u16::from(rise >= 3) + u16::from(rise == 4);
    let top = u16::from(rise == 4);
    let mut lines = Vec::new();
    if rise < 3 {
        lines.push(Line::Heading { row: 5 - lift, words: t!("gui.nav.library").to_string() });
    }
    if rise < 2 {
        lines.push(Line::Heading { row: 14 - lift, words: t!("gui.nav.tools").to_string() });
    }
    for (i, id) in NAV.iter().enumerate() {
        if !shown(gui, i) {
            continue;
        }
        // A tool's line is its place among the tools shown.
        let tool = tools.iter().position(|&t| t == i);
        let row = match (i, tool) {
            (_, Some(n)) => 15 - rise + n as u16,
            (FILES_NAV, _) => 2 - top,
            (SEARCH_NAV, _) => 3 - top,
            (ALBUMS_NAV..=RECENT_NAV, _) => 5 + i as u16 - lift,
            (RATED_NAV, _) => 10 - lift,
            (PLAYLISTS_NAV, _) => 11 - lift,
            (LAST_PLAYED_NAV, _) => 12 - lift,
            (MOST_PLAYED_NAV, _) => 13 - lift,
            _ => set_y,
        };
        // The Auto DJ row wears the DJ's live state, the record's card
        // line: a dot in the ok colour while it is armed anywhere.
        let armed = i == DJ_NAV && gui.app.dj_armed();
        lines.push(Line::Room { row, index: i, label: id.label(), current: i == gui.active, armed });
    }
    // The rule between the nav and the content runs down to the bar.
    Lines { lines, rule: 2..bar::top(area, gui.footer()) }
}

/// The column in cells, each line where [`lines`] counts it: the headings
/// dim; the room up in the accent, BOLD, the forward glyph two cells before
/// its name, which stands where the others' do; those dim, bright under the
/// pointer; each room its own words' click target, Auto DJ's dot among them.
pub(super) fn draw(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    let forward = forward_glyph();
    let Lines { lines, rule } = lines(gui, area);
    for line in lines {
        match line {
            Line::Heading { row, words } => put(frame, 1, row, &words, dim()),
            Line::Room { row, index, label, current, armed } => {
                let x = if current { 1 } else { 3 };
                let text = if current { format!("{forward} {label}") } else { label };
                let dot = armed.then_some(" •");
                let cells = |text: &str| crate::kit::width(text) as u16;
                let text_w = cells(&text);
                let width = text_w + dot.map_or(0, cells);
                let rect = Rect { x, y: row, width, height: 1 };
                let hover = gui.ui.hovers(rect);
                let style = match (current, hover) {
                    (true, _) => Style::default().fg(th().accent).add_modifier(Modifier::BOLD),
                    (false, true) => bright_bold(),
                    (false, false) => dim(),
                };
                put(frame, x, row, &text, style);
                if let Some(dot) = dot {
                    put(frame, x + text_w, row, dot, Style::default().fg(th().ok));
                }
                gui.ui.click(rect, Act::Nav(index));
            }
        }
    }
    for y in rule {
        put(frame, 15, y, "│", dim());
    }
}
