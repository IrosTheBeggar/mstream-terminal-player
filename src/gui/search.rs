//! The Search room: the query card, the five class chips, and the App's
//! Search pane beneath — the class menu with its hit counts, then whatever a
//! drill opened. Its cells face ([`draw`]), its acts ([`act`]) and its keys
//! ([`box_key`] while the query takes text, [`handle_key`] while it does not)
//! are here; the pieces the browse rooms share with it (the marked rows, the
//! text field, the row verbs) are the shell's.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::kit::theme::th;
use crate::kit::{dim, scroll_list};
use crate::tui::app::{Action, App, Entry, SEARCH_CLASSES, SearchClass, SearchNode, SearchPhase, Tab};

use super::{
    Act, Gui, List, SEARCH_NAV, bar, bright_bold, draw_marked_rows, keep_doors, put, sel, servers, text_field,
};

/// A class's slot in [`SEARCH_CLASSES`] — the chip order.
fn class_idx(class: SearchClass) -> usize {
    SEARCH_CLASSES.iter().position(|c| *c == class).unwrap_or(0)
}

pub(super) fn class_label(class: SearchClass) -> String {
    match class {
        SearchClass::Artists => t!("gui.class.artists").to_string(),
        SearchClass::Albums => t!("gui.class.albums").to_string(),
        SearchClass::Titles => t!("gui.class.titles").to_string(),
        SearchClass::Files => t!("gui.class.files").to_string(),
        SearchClass::Lyrics => t!("gui.class.lyrics").to_string(),
    }
}

// ── Acts and keys ───────────────────────────────────────────────────────────

/// The room's acts. Returns true when the act was its own.
pub(super) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act {
        Act::Chip(i) => {
            gui.chip = *i;
            gui.classes_on[*i] = !gui.classes_on[*i];
        }
        Act::EditQuery => open_box(gui),
        _ => return false,
    }
    true
}

/// Whether `act` works the room's list, and so ends the typing over it: a
/// press on a row or on a verb of one, or for a song's sheet, after which the
/// keys are the list's. Not a class chip, which asks nothing, nor the wheel
/// or the thumb.
pub(super) fn acts_on_the_list(act: &Act) -> bool {
    matches!(act, Act::PaneRow(List::Search, ..) | Act::More(Tab::Search, _))
}

/// The room comes up, by its nav row or with a session: the box opens by
/// itself where a search is the next thing to do, with nothing asked yet or
/// the last one failed. One on its way, or landed, is what is being waited
/// for or looked at: it stands, and the keys are its list's.
pub(super) fn arrive(gui: &mut Gui) {
    match gui.app.search_phase() {
        SearchPhase::Never | SearchPhase::Failed => open_box(gui),
        SearchPhase::Out | SearchPhase::Landed => gui.app.tab = Tab::Search,
    }
}

/// Open the box, which needs a session to ask. The rows' cursor goes down:
/// the box swallows the arrows, so it would be lit and dead.
fn open_box(gui: &mut Gui) {
    if gui.app.connected {
        gui.search_view.stow();
        gui.forward(Action::StartSearch);
    }
}

/// Whether the box is taking text in its own room.
pub(super) fn box_open(gui: &Gui) -> bool {
    gui.active == SEARCH_NAV && gui.app.editing_query
}

/// End the typing where there is any, the box saying its rows' words again.
/// Never by the App's Cancel: with no prompt left to take it, that opens the
/// App's help screen.
pub(super) fn end_edit(gui: &mut Gui) {
    if gui.app.editing_query {
        gui.app.end_query_edit();
    }
}

/// The query box owns the keyboard while it is taking text — q, the
/// digits and the transport letters are all just letters here. `None` when it
/// is not.
pub(super) fn box_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if !box_open(gui) {
        return None;
    }
    match key.code {
        KeyCode::Enter => {
            // The query typed is the list walked (the kit's list-cursor
            // law): the hits arrive with the cursor up on the first, and the
            // keys theirs, the queue panel's focus with them. A blank one
            // asked for none.
            gui.forward(Action::Submit);
            if gui.app.search_phase() == SearchPhase::Out {
                gui.seat(List::Search);
                gui.search_view.pick_up();
            }
        }
        KeyCode::Esc => end_edit(gui),
        KeyCode::Backspace => gui.forward(Action::Backspace),
        KeyCode::Char(c) => gui.forward(Action::Input(c)),
        _ => {}
    }
    Some(false)
}

/// Search browsing: the same pane keys as Files, plus the chip cursor on
/// ←/→ and `t` to flip the class under it. `None` when the room is not up,
/// or the key is not one of its own.
pub(super) fn handle_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if gui.active != SEARCH_NAV {
        return None;
    }
    match key.code {
        KeyCode::Down => gui.walk(List::Search, Action::Down),
        KeyCode::Up => gui.walk(List::Search, Action::Up),
        KeyCode::Enter => gui.row_verb(List::Search, Action::Activate),
        KeyCode::Char('h') | KeyCode::Backspace => {
            gui.seat(List::Search);
            gui.forward(Action::Back);
        }
        KeyCode::Char('a') => gui.row_verb(List::Search, Action::AddToQueue),
        KeyCode::Char('N') => gui.row_verb(List::Search, Action::AddNext),
        KeyCode::Char('P') => gui.row_verb(List::Search, Action::PlayNow),
        KeyCode::Esc if gui.search_view.held => gui.search_view.stow(),
        KeyCode::Left => gui.chip = gui.chip.saturating_sub(1),
        KeyCode::Right => gui.chip = (gui.chip + 1).min(SEARCH_CLASSES.len() - 1),
        KeyCode::Char('t') => {
            let chip = gui.chip;
            return Some(gui.act(Act::Chip(chip)));
        }
        _ => return None,
    }
    Some(false)
}

// ── The cells' face ─────────────────────────────────────────────────────────

/// Search: the query card, the five class chips (the search params — the
/// server answers every class at once, so the choice is instant), and the
/// App's Search pane beneath: the class menu with hit counts, then
/// whatever a drill opened — artists into albums into tracks, all through
/// the shared state machine.
pub(super) fn draw(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    if !gui.app.connected {
        servers::draw_disconnected(frame, gui, content, 0);
        return;
    }

    // The query card: a kit input — accent border and caret while it takes
    // keys, dim at rest, one click to wake it.
    let editing = gui.app.editing_query;
    let card = Rect { x: content.x, y: content.y, width: content.width, height: 3 };
    let card_hover = gui.ui.hovers(card);
    let border = if editing {
        Style::default().fg(th().accent)
    } else if card_hover {
        Style::default().fg(th().bright)
    } else {
        dim()
    };
    let block = ratatui::widgets::Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(border);
    let inner = block.inner(card);
    frame.render_widget(block, card);
    let field = inner.width.saturating_sub(2) as usize;
    if editing {
        let cursor = gui.app.query.chars().count();
        text_field(frame, &mut gui.ui, inner.x + 1, inner.y, &gui.app.query, cursor, field as u16, Style::default());
    } else if gui.app.query.is_empty() {
        put(frame, inner.x + 1, inner.y, &t!("gui.search.placeholder"), dim());
    } else {
        put(frame, inner.x + 1, inner.y, &bar::clip(&gui.app.query, field), Style::default());
    }
    gui.ui.click(card, Act::EditQuery);
    gui.ui.tip_keyed(card, t!("gui.search.edit_tip").to_string());

    // The class chips: toggle words wearing their state (the bar's toggle
    // grammar), the chip cursor as the one selection bg.
    let mut x = content.x;
    let chips_y = content.y + 3;
    for (i, class) in SEARCH_CLASSES.iter().enumerate() {
        let label = class_label(*class);
        let rect = Rect { x, y: chips_y, width: label.chars().count() as u16, height: 1 };
        let hover = gui.ui.hovers(rect);
        let style = if gui.chip == i && gui.cursor.is_none() && !editing {
            sel().add_modifier(Modifier::BOLD)
        } else if hover {
            bright_bold()
        } else if gui.classes_on[i] {
            Style::default().fg(th().ok).add_modifier(Modifier::BOLD)
        } else {
            dim()
        };
        put(frame, x, chips_y, &label, style);
        gui.ui.click(rect, Act::Chip(i));
        x += rect.width + 2;
    }

    // The summary (the App's own words) — or the busy line while the
    // reply is out.
    if let Some(summary) = gui.app.search_summary.clone() {
        put(frame, content.x, chips_y + 1, &bar::clip(&summary, content.width as usize), dim());
    }

    if gui.app.search_hits.is_none() {
        return;
    }

    // The pane, class-filtered at the MENU level only: a chip turned off
    // hides its class row; inside a drill every row shows. Rows pair with
    // their pane index, so clicks land on the right entry either way.
    let entries = &gui.app.search.entries;
    let at_menu = entries.iter().all(|e| matches!(e, Entry::Search { .. }));
    let visible_rows: Vec<(usize, &Entry)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| match e {
            Entry::Search { node: SearchNode::Class(c), .. } if at_menu => {
                gui.classes_on[class_idx(*c)]
            }
            _ => true,
        })
        .collect();

    let list = Rect {
        x: content.x,
        y: chips_y + 3,
        width: content.width - 2,
        height: content.height.saturating_sub(6 + 2),
    };
    if visible_rows.is_empty() {
        put(frame, list.x, list.y, &t!("gui.files.empty"), dim());
        return;
    }
    let selected = gui.app.search.state.selected();
    let sel_pos = selected.and_then(|sel| visible_rows.iter().position(|(i, _)| *i == sel));
    let (first, visible) = gui.search_view.window(visible_rows.len(), sel_pos, list.height as usize);
    let shown = gui.search_view.shown(selected);
    // A connected server's song hits wear their songs' copies (the user's
    // 2026-10-27 call): asked for the hits on screen, by the words they
    // answer, the box open or not.
    let total = visible_rows.len();
    let indices: Vec<usize> = visible_rows[first..first + visible].iter().map(|(i, _)| *i).collect();
    if gui.app.session.peer.is_some() {
        // The block of hits that holds those on screen.
        let near: Vec<usize> = visible_rows[keep_doors::near(first, visible, total)].iter().map(|(i, _)| *i).collect();
        marks(gui, &near);
    }
    let entries = &gui.app.search.entries;
    let rows: Vec<(usize, &Entry)> = indices.iter().filter_map(|&i| entries.get(i).map(|e| (i, e))).collect();
    let marks = keep_doors::row_marks(&gui.app, &rows, false);
    let playing = gui.app.now_playing.as_ref().map(|t| t.filepath.as_str());
    draw_marked_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        &marks,
        list,
        shown,
        List::Search,
        gui.app.capture.is_none(),
    );
    scroll_list(
        frame,
        &mut gui.ui,
        Rect { x: content.right() - 1, y: list.y, width: 1, height: list.height },
        total,
        visible,
        first,
        Act::ScrollBy(List::Search, -1),
        Act::ScrollBy(List::Search, 1),
        |first| Act::ScrollTo(List::Search, first),
    );
}

/// Search's marks on a connected server, asked of the App's holder (the
/// user's 2026-10-27 call): the song hits on screen or near — the pane's
/// rows at `indices` — by the words searched, which are theirs whatever is
/// being typed on the card. By the card's text, each letter was another page:
/// every ✓ went, and was looked up again when the typing ended.
fn marks(gui: &mut Gui, indices: &[usize]) {
    fn rows_of<'a>(app: &'a App, indices: &[usize]) -> Vec<(usize, &'a Entry)> {
        indices.iter().filter_map(|&i| app.search.entries.get(i).map(|e| (i, e))).collect()
    }
    let Some(query) = gui.app.searched().map(str::to_string) else { return };
    let rows_sig = keep_doors::sig(|h| {
        use std::hash::Hash;
        query.hash(h);
        keep_doors::hash_rows(&rows_of(&gui.app, indices), h);
    });
    let page = crate::tui::app::keep::MarksPage::Search(query);
    keep_doors::ask(gui, page, keep_doors::Own::None, rows_sig, |app| keep_doors::list_rows(&rows_of(app, indices), false));
}

#[cfg(test)]
mod tests;
