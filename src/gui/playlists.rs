//! The Playlists room: the server's playlists as a browsable list — open
//! one and play it, or manage the list itself (create, rename, delete).
//!
//! Contract: docs/ux-contracts/playlists.md (clause numbers below cite
//! it). The design of record is the mobile browser tab's server-playlists
//! view; every element here maps to an idiom this GUI already draws — the
//! albums room's drill, the kit's affirmative add-card, the servers
//! room's hover row verbs, the sonic save prompt's modal — which is why
//! this feature carries no canvas of its own.

use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::kit::theme::th;
use crate::kit::{ListView, dim, modal_frame_on, scroll_list};
use crate::tui::app::{Action, Entry};
use crate::tui::worker::{ApiCmd, LibraryNode};

use super::{Act, Gui, List, accent, bright_bold, put, sel};

/// The room's own state: the name dialog, the delete gate, and the two
/// levels' wheels. The rows themselves are the App's library pane.
pub(crate) struct PlaylistsUi {
    /// The name dialog: `rename_of` is the old name when renaming, `None`
    /// when creating; `name` is the draft.
    pub dialog: Option<PlDialog>,
    /// The delete gate, holding the name it asks about (clause 30).
    pub confirm: Option<String>,
    /// When it was asked for: a press on its Delete within
    /// [`DOUBLE_CLICK`] of that is no answer.
    pub asked: Option<Instant>,
    /// The list level's viewport, and the drilled tracks' own.
    pub list: ListView,
    pub tracks: ListView,
}

pub(crate) struct PlDialog {
    pub rename_of: Option<String>,
    pub name: String,
}

impl PlaylistsUi {
    pub(crate) fn new() -> Self {
        PlaylistsUi {
            dialog: None,
            confirm: None,
            asked: None,
            list: ListView::default(),
            tracks: ListView::default(),
        }
    }
}

/// How far apart the two halves of a double click may be. With the queue open
/// in a window of some 120 columns a row's [X] lies where the question's
/// Delete comes up, so that a double click on it asked and deleted. A server's
/// `remove` lies where its own question's Remove does, at the size the window
/// opens in with some ten servers in the list (servers.rs).
pub(super) const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// The playlist a drilled view is inside of, if any.
fn drilled(gui: &Gui) -> Option<String> {
    match gui.app.library_node() {
        LibraryNode::Playlist(name) => Some(name.clone()),
        _ => None,
    }
}

/// Whether the library pane currently holds this room's data at all — a
/// fresh nav entry fetches, and until the answer lands the pane may still
/// be another room's walk.
fn holds_playlists(gui: &Gui) -> bool {
    matches!(gui.app.library_node(), LibraryNode::Playlists | LibraryNode::Playlist(_))
}

// ── Drawing ─────────────────────────────────────────────────────────────────

pub(crate) fn draw(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    put(
        frame,
        content.x,
        content.y,
        &t!("gui.nav.playlists"),
        Style::default().add_modifier(Modifier::BOLD),
    );
    if !gui.app.connected {
        super::servers::draw_disconnected(frame, gui, content, 2);
        return;
    }
    if !holds_playlists(gui) {
        put(frame, content.x, content.y + 2, &t!("busy.listing"), accent());
        return;
    }
    match drilled(gui) {
        Some(name) => draw_tracks(frame, gui, content, &name),
        None => draw_list(frame, gui, content),
    }
}

/// The list level: the affirmative New card above the rows it feeds (the
/// kit's own words for it), then the playlists — hover reveals rename and
/// the [X] remove, the servers room's idiom (clauses 1–4).
fn draw_list(frame: &mut Frame, gui: &mut Gui, content: Rect) {
    let count = super::bar_count(
        gui,
        super::discover::plural("gui.files.items", gui.app.library.counts().1 as u64),
    );
    put(frame, super::right_at(content, &count), content.y, &count, dim());
    super::draw_bar_controls(frame, gui, content, content.y + 1);

    let card_w = content.width.min(60);
    let card = Rect { x: content.x, y: content.y + 3, width: card_w, height: 3 };
    let hover = gui.ui.hovers(card);
    let color = if hover { th().bright } else { th().ok };
    let block = ratatui::widgets::Block::default()
        .borders(ratatui::widgets::Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::default().fg(color));
    let inner = block.inner(card);
    frame.render_widget(block, card);
    let label = format!("+ {}", t!("gui.pl.new"));
    let x = inner.x + (inner.width.saturating_sub(crate::kit::width(&label) as u16)) / 2;
    put(frame, x, inner.y, &label, Style::default().fg(color).add_modifier(Modifier::BOLD));
    gui.ui.click(card, Act::PlNew);

    // entries[0] is the pane's Parent row — the way back to a Library root
    // this room's nav replaces, so the list starts at 1.
    // The playlist rows by pane index; their labels are read in place when
    // drawn, so a long list costs nothing per frame beyond its window.
    let names: Vec<usize> = gui
        .app
        .library
        .entries
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, entry)| matches!(entry, Entry::Node { .. }).then_some(i))
        .collect();

    let list = Rect {
        x: content.x,
        y: card.y + 4,
        width: content.width.saturating_sub(2),
        height: content.height.saturating_sub(8),
    };
    if names.is_empty() {
        let words = if gui.app.library.loading {
            t!("busy.listing").to_string()
        } else if !gui.app.library.filter.is_empty() {
            // The filter matched nothing — different words from "none
            // exist", and the way back is one key (clause 30).
            t!("gui.files.empty").to_string()
        } else {
            t!("gui.pl.empty").to_string()
        };
        let style = if gui.app.library.loading { accent() } else { dim() };
        put(frame, list.x, list.y, &words, style);
        return;
    }

    let selected = gui.app.library.state.selected();
    let sel_pos = selected.and_then(|sel| names.iter().position(|i| *i == sel));
    let (first, visible) = gui.playlists.list.window(names.len(), sel_pos, list.height as usize);
    // Lit only while the keyboard holds it (the kit's list-cursor law).
    let shown = gui.playlists.list.shown(selected);

    let rename_label = t!("gui.pl.rename_verb").to_string();
    let rename_w = crate::kit::width(&rename_label) as u16;
    for (row, index) in names.iter().skip(first).take(visible).enumerate() {
        let Entry::Node { label: name, .. } = &gui.app.library.entries[*index] else { continue };
        let y = list.y + row as u16;
        let rect = Rect { x: list.x, y, width: list.width, height: 1 };
        let hover = gui.ui.hovers(rect);
        let is_sel = *index == shown.unwrap_or(usize::MAX);
        if is_sel {
            frame.render_widget(ratatui::widgets::Block::default().style(sel()), rect);
        }
        let style = match (is_sel, hover) {
            (true, _) => sel().add_modifier(Modifier::BOLD),
            (false, true) => bright_bold(),
            (false, false) => Style::default(),
        };
        let verbs_w = rename_w + 6;
        put(
            frame,
            list.x,
            y,
            &super::bar::clip(name, list.width.saturating_sub(verbs_w + 1) as usize),
            style,
        );
        gui.ui.note_narrowed(rect);
        gui.ui.click(rect, Act::PlRow(*index));
        if hover {
            // The record's ⋮ menu, worn as the row's own verbs: rename
            // dim-to-bright, the [X] wearing the destructive color only
            // under the pointer (clause 3; the kit's per-row remove).
            let rx = rect.right().saturating_sub(verbs_w);
            let rename_rect = Rect { x: rx, y, width: rename_w, height: 1 };
            let rhover = gui.ui.hovers(rename_rect);
            put(frame, rx, y, &rename_label, if rhover { bright_bold() } else { dim() });
            gui.ui.click(rename_rect, Act::PlRename(*index));
            let x_rect = Rect { x: rect.right().saturating_sub(4), y, width: 3, height: 1 };
            let xhover = gui.ui.hovers(x_rect);
            let xstyle = if xhover {
                Style::default().fg(th().danger).add_modifier(Modifier::BOLD)
            } else {
                dim()
            };
            put(frame, x_rect.x, y, "[X]", xstyle);
            gui.ui.click(x_rect, Act::PlDelete(*index));
        }
    }
    scroll_list(
        frame,
        &mut gui.ui,
        Rect { x: content.right().saturating_sub(1), y: list.y, width: 1, height: list.height },
        names.len(),
        visible,
        first,
        Act::ScrollBy(List::Playlists, -1),
        Act::ScrollBy(List::Playlists, 1),
        |first| Act::ScrollTo(List::Playlists, first),
    );
}

/// Inside a playlist: the tracks, the shared pane rows — activate plays,
/// the hover [+] queues one, Parent walks back (clauses 40–41). The
/// albums room's drilled shape, name for name.
fn draw_tracks(frame: &mut Frame, gui: &mut Gui, content: Rect, name: &str) {
    let crumb = format!(
        "{} {} {}",
        t!("gui.nav.playlists"),
        super::forward_glyph(),
        name
    );
    let count = super::bar_count(
        gui,
        super::discover::plural("gui.files.items", gui.app.library.counts().1 as u64),
    );
    let count_x = super::right_at(content, &count);
    put(frame, count_x, content.y, &count, dim());
    let mut x = content.x;
    x += super::draw_bar_back(frame, gui, x, content.y);
    put(
        frame,
        x,
        content.y,
        &super::bar::clip(&crumb, count_x.saturating_sub(x + 2) as usize),
        dim(),
    );
    super::draw_bar_controls(frame, gui, content, content.y + 1);

    let entries = &gui.app.library.entries;
    if entries.len() <= 1 && gui.app.library.loading {
        put(frame, content.x, content.y + 3, &t!("busy.listing"), accent());
        return;
    }
    let list = Rect {
        x: content.x,
        y: content.y + 3,
        width: content.width.saturating_sub(2),
        height: content.height.saturating_sub(3),
    };
    let selected = gui.app.library.state.selected();
    let (first, visible) = gui.playlists.tracks.window(entries.len(), selected, list.height as usize);
    let shown = gui.playlists.tracks.shown(selected);
    let rows: Vec<(usize, &Entry)> =
        entries.iter().enumerate().skip(first).take(visible).collect();
    let len = entries.len();
    let playing = gui.app.playing_here();
    super::draw_pane_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        list,
        shown,
        List::PlaylistTracks,
        gui.app.capture.is_none(),
    );
    scroll_list(
        frame,
        &mut gui.ui,
        Rect { x: content.right().saturating_sub(1), y: list.y, width: 1, height: list.height },
        len,
        visible,
        first,
        Act::ScrollBy(List::PlaylistTracks, -1),
        Act::ScrollBy(List::PlaylistTracks, 1),
        |first| Act::ScrollTo(List::PlaylistTracks, first),
    );
}

// ── Modals ──────────────────────────────────────────────────────────────────

pub(crate) fn draw_modals(frame: &mut Frame, gui: &mut Gui, area: Rect) {
    if let Some(dialog) = &gui.playlists.dialog {
        let (title, action) = match &dialog.rename_of {
            Some(_) => (t!("gui.pl.rename_title"), t!("gui.pl.rename_verb")),
            None => (t!("gui.pl.new"), t!("gui.pl.create")),
        };
        let name = dialog.name.clone();
        gui.ui.click(area, Act::PlCancel);
        let inner = modal_frame_on(frame, &mut gui.ui, area, 52, 7, th().accent);
        put(frame, inner.x + 1, inner.y, &title, accent().add_modifier(Modifier::BOLD));
        crate::kit::modal_close(frame, &mut gui.ui, inner, Act::PlCancel);
        super::text_field(frame, &mut gui.ui, inner.x + 1, inner.y + 2, &name, name.chars().count(), inner.width.saturating_sub(2), Style::default());
        put(frame, inner.x + 1, inner.y + 4, &t!("gui.pl.dialog_hint"), dim());
        let action_w = crate::kit::width(&action) as u16;
        let rect = Rect {
            x: inner.right().saturating_sub(action_w + 1),
            y: inner.bottom().saturating_sub(1),
            width: action_w,
            height: 1,
        };
        let hover = gui.ui.hovers(rect);
        put(
            frame,
            rect.x,
            rect.y,
            &action,
            if hover { bright_bold() } else { accent().add_modifier(Modifier::BOLD) },
        );
        gui.ui.click(rect, Act::PlOk);
    }

    if let Some(name) = gui.playlists.confirm.clone() {
        // The delete gate: a warning modal — gold border, no [X], the safe
        // choice wearing the primary color (clause 30; the kit's law).
        gui.ui.click(area, Act::PlCancel);
        let inner = modal_frame_on(frame, &mut gui.ui, area, 52, 6, th().gold);
        put(
            frame,
            inner.x + 1,
            inner.y,
            &t!("gui.pl.confirm_title"),
            Style::default().fg(th().gold).add_modifier(Modifier::BOLD),
        );
        put(
            frame,
            inner.x + 1,
            inner.y + 2,
            &super::bar::clip(&name, inner.width.saturating_sub(2) as usize),
            Style::default().add_modifier(Modifier::BOLD),
        );
        let del = t!("gui.pl.delete").to_string();
        let cancel = t!("gui.pl.cancel").to_string();
        let (del_w, cancel_w) = (crate::kit::width(&del) as u16, crate::kit::width(&cancel) as u16);
        let del_x = inner.right().saturating_sub(del_w + 1);
        let cancel_x = del_x.saturating_sub(cancel_w + 3);
        let y = inner.bottom().saturating_sub(1);
        let cancel_rect = Rect { x: cancel_x, y, width: cancel_w, height: 1 };
        let chover = gui.ui.hovers(cancel_rect);
        put(
            frame,
            cancel_x,
            y,
            &cancel,
            if chover { bright_bold() } else { accent().add_modifier(Modifier::BOLD) },
        );
        gui.ui.click(cancel_rect, Act::PlCancel);
        let del_rect = Rect { x: del_x, y, width: del_w, height: 1 };
        let dhover = gui.ui.hovers(del_rect);
        let dstyle = if dhover {
            Style::default().fg(th().danger).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th().danger)
        };
        put(frame, del_x, y, &del, dstyle);
        gui.ui.click(del_rect, Act::PlConfirm);
    }
}

pub(crate) fn modal_open(gui: &Gui) -> bool {
    gui.playlists.dialog.is_some() || gui.playlists.confirm.is_some()
}

// ── Acting ──────────────────────────────────────────────────────────────────

/// The name a list index holds, when it is a playlist row.
fn name_at(gui: &Gui, index: usize) -> Option<String> {
    match gui.app.library.entries.get(index) {
        Some(Entry::Node { label, .. }) => Some(label.clone()),
        _ => None,
    }
}

pub(crate) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act.clone() {
        Act::PlNew => {
            gui.playlists.dialog = Some(PlDialog { rename_of: None, name: String::new() });
        }
        Act::PlRename(index) => {
            if let Some(name) = name_at(gui, index) {
                gui.playlists.dialog =
                    Some(PlDialog { rename_of: Some(name.clone()), name });
            }
        }
        Act::PlDelete(index) => {
            gui.playlists.confirm = name_at(gui, index);
            gui.playlists.asked = Some(Instant::now());
        }
        Act::PlOk => {
            let Some(dialog) = gui.playlists.dialog.take() else {
                return true;
            };
            let name = dialog.name.trim().to_string();
            match dialog.rename_of {
                // Cancel, empty and the unchanged name are no-ops — the
                // record's dialog contract (clauses 10, 20).
                None if name.is_empty() => {}
                None => gui.pend(vec![crate::tui::app::Effect::Api(
                    ApiCmd::CreatePlaylist { name },
                )]),
                Some(old) if name.is_empty() || name == old => {}
                Some(old) => gui.pend(vec![crate::tui::app::Effect::Api(
                    ApiCmd::RenamePlaylist { from: old, to: name },
                )]),
            }
        }
        Act::PlConfirm => {
            if gui.playlists.asked.is_some_and(|asked| asked.elapsed() < DOUBLE_CLICK) {
                return true;
            }
            if let Some(name) = gui.playlists.confirm.take() {
                gui.pend(vec![crate::tui::app::Effect::Api(ApiCmd::DeletePlaylist { name })]);
            }
        }
        Act::PlCancel => {
            gui.playlists.dialog = None;
            gui.playlists.confirm = None;
        }
        Act::PlRow(index) => {
            gui.app.tab = crate::tui::app::Tab::Library;
            gui.app.focus = crate::tui::app::Focus::Browser;
            gui.app.library.state.select(Some(index));
            gui.playlists.list.reveal = true;
            // A click opens unlit (the kit's list-cursor law); Enter picks
            // the tracks' cursor back up after this.
            gui.playlists.list.stow();
            gui.playlists.tracks.stow();
            gui.forward(Action::Activate);
            gui.playlists.tracks.scroll = 0;
        }
        _ => return false,
    }
    true
}

/// The room's wheel: whichever level is on screen scrolls (the router's
/// exhaustive match sent us here).
pub(crate) fn wheel(gui: &mut Gui, delta: i32) {
    let list = if drilled(gui).is_some() { List::PlaylistTracks } else { List::Playlists };
    gui.act(Act::ScrollBy(list, delta));
}

// ── Keys ────────────────────────────────────────────────────────────────────

pub(crate) fn handle_key(
    gui: &mut Gui,
    key: ratatui::crossterm::event::KeyEvent,
) -> Option<bool> {
    use ratatui::crossterm::event::KeyCode;

    // The dialogs first — a text field owns nearly every key, and the
    // delete gate answers only its own.
    if let Some(dialog) = &mut gui.playlists.dialog {
        match key.code {
            KeyCode::Enter => return Some(gui.act(Act::PlOk)),
            KeyCode::Esc => gui.playlists.dialog = None,
            KeyCode::Backspace => {
                dialog.name.pop();
            }
            KeyCode::Char(c) => dialog.name.push(c),
            _ => {}
        }
        return Some(false);
    }
    if gui.playlists.confirm.is_some() {
        match key.code {
            // y confirms, as at every such question: never the key that
            // asked, which goes on arriving while it is held. Enter stays
            // the safe way out of a warning gate (the kit's primary is
            // Cancel). It is nobody's second click, however soon.
            KeyCode::Char('y') => {
                gui.playlists.asked = None;
                return Some(gui.act(Act::PlConfirm));
            }
            KeyCode::Esc | KeyCode::Enter => return Some(gui.act(Act::PlCancel)),
            _ => {}
        }
        return Some(false);
    }
    if gui.active != super::PLAYLISTS_NAV || !gui.app.connected || !holds_playlists(gui) {
        return None;
    }

    match drilled(gui) {
        // The kit's list-cursor law in both lists: a walking key picks the
        // cursor up then walks, the row keys want it up, Esc stows it.
        Some(_) => match key.code {
            KeyCode::Down => gui.walk(List::PlaylistTracks, Action::Down),
            KeyCode::Up => gui.walk(List::PlaylistTracks, Action::Up),
            KeyCode::Enter => gui.row_verb(List::PlaylistTracks, Action::Activate),
            KeyCode::Esc if gui.playlists.tracks.held => gui.playlists.tracks.stow(),
            KeyCode::Char('h') | KeyCode::Backspace => gui.forward(Action::Back),
            KeyCode::Char('a') => gui.row_verb(List::PlaylistTracks, Action::AddToQueue),
            KeyCode::Char('N') => gui.row_verb(List::PlaylistTracks, Action::AddNext),
            KeyCode::Char('P') => gui.row_verb(List::PlaylistTracks, Action::PlayNow),
            _ => return None,
        },
        None => match key.code {
            KeyCode::Down => step_names(gui, 1),
            KeyCode::Up => step_names(gui, -1),
            KeyCode::Esc => gui.playlists.list.stow(),
            KeyCode::Enter if gui.playlists.list.held => {
                if let Some(i) = gui.app.library.state.selected() {
                    let quit = gui.act(Act::PlRow(i));
                    // Opened by key: the hand stays up, on the tracks now.
                    gui.playlists.tracks.pick_up();
                    return Some(quit);
                }
            }
            KeyCode::Char('n') => return Some(gui.act(Act::PlNew)),
            KeyCode::Char('e') if gui.playlists.list.held => {
                if let Some(i) = gui.app.library.state.selected() {
                    return Some(gui.act(Act::PlRename(i)));
                }
            }
            KeyCode::Char('x') if gui.playlists.list.held => {
                if let Some(i) = gui.app.library.state.selected() {
                    return Some(gui.act(Act::PlDelete(i)));
                }
            }
            // The row keys with the cursor stowed: nothing.
            KeyCode::Enter | KeyCode::Char('e' | 'x') => {}
            _ => return None,
        },
    }
    Some(false)
}

/// The tips line for this room's states.
pub(crate) fn tips(gui: &Gui) -> String {
    if gui.playlists.dialog.is_some() {
        return t!("gui.tips.pl_dialog").to_string();
    }
    if gui.playlists.confirm.is_some() {
        return t!("gui.tips.pl_confirm").to_string();
    }
    // Stowed, how to pick the cursor up and what works without a row (the
    // kit's list-cursor law).
    if drilled(gui).is_some() {
        return if gui.playlists.tracks.held {
            t!("gui.tips.pl_tracks").to_string()
        } else {
            t!("gui.tips.tracks_stowed").to_string()
        };
    }
    if gui.playlists.list.held {
        t!("gui.tips.pl_list").to_string()
    } else {
        t!("gui.tips.pl_list_stowed").to_string()
    }
}

/// ↓ ↑ on the names (the kit's list-cursor law): a stowed cursor is picked
/// up where the pane rests it — never row 0, the Parent the nav replaces —
/// and a held one walks between the first name and the last.
pub(crate) fn step_names(gui: &mut Gui, delta: isize) {
    let len = gui.app.library.entries.len();
    if len <= 1 {
        return;
    }
    let last = len - 1;
    let at = gui.app.library.state.selected().unwrap_or(1).clamp(1, last);
    let next = if gui.playlists.list.held {
        (at as isize + delta).clamp(1, last as isize) as usize
    } else {
        at
    };
    gui.app.library.state.select(Some(next));
    gui.playlists.list.pick_up();
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::types::{PlaylistSummary, Track, TrackMetadata};
    use crate::config::Config;
    use crate::tui::app::{App, Effect, Origin, Queued};
    use crate::tui::app::Tab;
    use crate::tui::worker::{Event, LibraryData};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// A connected Gui on the Playlists section with `names` standing —
    /// arrived at the way a user arrives: the nav click asks, the list is
    /// the server's reply.
    fn pl_gui(names: &[&str]) -> Gui {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.app.connected = true;
        gui.queue_open = false;
        gui.act(Act::Nav(super::super::PLAYLISTS_NAV));
        let playlists =
            names.iter().map(|n| PlaylistSummary { name: n.to_string() }).collect();
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Playlists,
            dest: Tab::Library,
            data: LibraryData::Playlists(playlists),
        });
        gui.pend(effects);
        gui.pending.clear(); // the nav's own fetch is not under test
        gui
    }

    fn draw(gui: &mut Gui) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| super::super::render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        let area = *buffer.area();
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    fn key(gui: &mut Gui, code: KeyCode) {
        super::super::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// English words under assertion: the locale lock, and English pinned —
    /// a locale loop elsewhere (discover.rs's) holds the lock while it draws
    /// in another language, and a test reading English beside it unlocked
    /// read German.
    fn english() -> std::sync::RwLockReadGuard<'static, ()> {
        let guard = crate::setup::tests::LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
        rust_i18n::set_locale("en");
        guard
    }

    #[test]
    fn the_list_leads_with_the_new_card_and_names_the_playlists() {
        let _en = english();
        let mut gui = pl_gui(&["Morning", "Road Trip", "Rainy Days"]);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("+ New playlist"), "the create action leads:\n{text}");
        for name in ["Morning", "Road Trip", "Rainy Days"] {
            assert!(text.contains(name), "missing {name:?}:\n{text}");
        }

        let mut gui = pl_gui(&[]);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("No playlists yet"), "the record's empty words:\n{text}");
        assert!(text.contains("+ New playlist"), "creating the first one is the point:\n{text}");
    }

    /// The room's row asks again for a list that did not come. The room
    /// counted as holding its list from the moment it had been asked for, so
    /// the row only brought it back, and "No playlists yet" stood there until
    /// another room's list had been opened in between.
    #[test]
    fn the_rooms_row_asks_again_for_a_list_that_did_not_come() {
        let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
        gui.app.connected = true;
        let asked = |gui: &mut Gui| {
            gui.act(Act::Nav(super::super::PLAYLISTS_NAV));
            let list = |effect: &&Effect| {
                matches!(effect, Effect::Api(ApiCmd::Library { node: LibraryNode::Playlists, .. }))
            };
            std::mem::take(&mut gui.pending).iter().filter(list).count()
        };
        assert_eq!(asked(&mut gui), 1, "a first visit");
        assert_eq!(asked(&mut gui), 0, "the list is on its way");
        // It failed: nothing waits any longer, and nothing came.
        gui.app.library.loading = false;
        assert_eq!(asked(&mut gui), 1, "a list that did not come");

        // A server without a playlist brings a list as well.
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Playlists,
            dest: Tab::Library,
            data: LibraryData::Playlists(Vec::new()),
        });
        gui.pend(effects);
        gui.pending.clear();
        assert_eq!(asked(&mut gui), 0, "an empty one stands");
    }

    #[test]
    fn the_dialog_creates_and_respects_the_no_ops() {
        let _en = english();
        let mut gui = pl_gui(&["Morning"]);
        key(&mut gui, KeyCode::Char('n'));
        assert!(gui.playlists.dialog.is_some(), "n opens the name dialog");
        for c in "Dusk".chars() {
            key(&mut gui, KeyCode::Char(c));
        }
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("New playlist"), "the dialog names its act:\n{text}");
        key(&mut gui, KeyCode::Enter);
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::CreatePlaylist { name }) if name == "Dusk"
            )),
            "create was asked for: {:?}",
            gui.pending
        );

        // Empty is a no-op (clause 10).
        gui.pending.clear();
        key(&mut gui, KeyCode::Char('n'));
        key(&mut gui, KeyCode::Enter);
        assert!(gui.pending.is_empty(), "an empty name asks for nothing");
        assert!(gui.playlists.dialog.is_none());
    }

    #[test]
    fn rename_prefills_and_the_unchanged_name_is_a_no_op() {
        let mut gui = pl_gui(&["Morning"]);
        key(&mut gui, KeyCode::Down); // the cursor up, on Morning
        key(&mut gui, KeyCode::Char('e'));
        let dialog = gui.playlists.dialog.as_ref().expect("e opens rename");
        assert_eq!(dialog.name, "Morning", "prefilled with the current name");
        // Enter with the name untouched: a no-op (clause 20).
        key(&mut gui, KeyCode::Enter);
        assert!(gui.pending.is_empty(), "the unchanged name asks for nothing");

        key(&mut gui, KeyCode::Char('e'));
        key(&mut gui, KeyCode::Char('s'));
        key(&mut gui, KeyCode::Enter);
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::RenamePlaylist { from, to })
                    if from == "Morning" && to == "Mornings"
            )),
            "the rename was asked for: {:?}",
            gui.pending
        );
    }

    #[test]
    fn the_delete_gate_asks_and_y_answers() {
        // The pane arrives with its cursor on the first playlist, unlit —
        // x wants it up (the kit's list-cursor law), and ↓ lights it there.
        let _en = english();
        let mut gui = pl_gui(&["Morning", "Road Trip"]);
        key(&mut gui, KeyCode::Char('x'));
        assert!(gui.playlists.confirm.is_none(), "x on a stowed cursor asks nothing");
        key(&mut gui, KeyCode::Down);
        assert_eq!(gui.app.library.state.selected(), Some(1), "↓ picked the cursor up on the first name");
        key(&mut gui, KeyCode::Char('x'));
        assert_eq!(gui.playlists.confirm.as_deref(), Some("Morning"));
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Confirm Delete Playlist"), "got:\n{text}");
        assert!(text.contains("Morning"), "the gate names what it asks about:\n{text}");

        // Enter and Esc are the safe ways out of a warning gate.
        for keeps in [KeyCode::Enter, KeyCode::Esc] {
            gui.playlists.confirm = Some("Morning".into());
            key(&mut gui, keeps);
            assert!(gui.playlists.confirm.is_none(), "{keeps:?}");
            assert!(gui.pending.is_empty(), "nothing deleted on the safe answer, {keeps:?}");
        }

        // The key that asked never answers: held a moment too long, it
        // deleted the playlist unasked.
        for _ in 0..5 {
            key(&mut gui, KeyCode::Char('x'));
        }
        assert_eq!(gui.playlists.confirm.as_deref(), Some("Morning"), "it asks still");
        assert!(gui.pending.is_empty(), "nothing deleted by a held x: {:?}", gui.pending);
        assert_eq!(tips(&gui), "y deletes it · Enter or Esc keeps it");

        // y is the destructive yes.
        key(&mut gui, KeyCode::Char('y'));
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::DeletePlaylist { name }) if name == "Morning"
            )),
            "the delete was asked for: {:?}",
            gui.pending
        );
    }

    /// With the queue open in a window 120 columns wide the question's Delete
    /// comes up under the pointer that asked. The second half of a double
    /// click deleted the playlist before the question was read.
    #[test]
    fn a_double_click_on_a_rows_x_asks_and_deletes_nothing() {
        use ratatui::crossterm::event::{Event as TermEvent, MouseButton, MouseEvent, MouseEventKind};
        use ratatui::layout::Position;
        let _en = english();
        let names: Vec<String> = (1..=20).map(|n| format!("Playlist {n}")).collect();
        let mut gui = pl_gui(&names.iter().map(String::as_str).collect::<Vec<_>>());
        gui.queue_open = true;
        let draw = |gui: &mut Gui| {
            Terminal::new(TestBackend::new(120, 30)).unwrap().draw(|frame| super::super::render(frame, gui)).unwrap();
        };
        let press = |gui: &mut Gui, at: Position| {
            let mut ctx = super::super::tests::quiet_ctx(gui);
            for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
                let event = MouseEvent { kind, column: at.x, row: at.y, modifiers: KeyModifiers::NONE };
                super::super::input(gui, &mut ctx, TermEvent::Mouse(event));
            }
        };
        let deletes = |gui: &Gui| gui.pending.iter().filter(|e| matches!(e, Effect::Api(ApiCmd::DeletePlaylist { .. }))).count();

        // The cell that is both: on the question's Delete, and on the [X] of
        // the row that is under it.
        gui.act(Act::PlDelete(1));
        draw(&mut gui);
        let cells = (0..30).flat_map(|y| (0..120).map(move |x| Position { x, y }));
        let delete: Vec<Position> = cells.filter(|at| gui.ui.hit(*at) == Some(Act::PlConfirm)).collect();
        gui.act(Act::PlCancel);
        gui.ui.motion(delete[0]);
        draw(&mut gui);
        let both = delete.iter().find(|at| matches!(gui.ui.hit(**at), Some(Act::PlDelete(_))));
        let at = *both.expect("the two lie in one place at this size");

        // The question above left its own time behind.
        gui.playlists.asked = None;
        press(&mut gui, at);
        let asked = gui.playlists.confirm.clone().expect("the first press asks");
        draw(&mut gui);
        // The second is as soon after it, however long this thread stood
        // still: a time still to come is no time gone.
        gui.playlists.asked = gui.playlists.asked.map(|_| Instant::now() + Duration::from_secs(60));
        press(&mut gui, at);
        assert_eq!(gui.playlists.confirm, Some(asked), "it asks still");
        assert_eq!(deletes(&gui), 0, "{:?}", gui.pending);
        // A press that comes later is meant for the question.
        gui.playlists.asked = Some(Instant::now() - DOUBLE_CLICK);
        press(&mut gui, at);
        assert!(gui.playlists.confirm.is_none());
        assert_eq!(deletes(&gui), 1, "{:?}", gui.pending);
    }

    #[test]
    fn activation_drills_and_the_tracks_draw_the_shared_way() {
        let _en = english();
        let mut gui = pl_gui(&["Morning"]);
        // Enter wants the cursor up (the kit's list-cursor law): ↓ picks it
        // up on the first playlist, and the drill keeps the hand on the
        // tracks.
        key(&mut gui, KeyCode::Enter);
        assert!(gui.pending.is_empty(), "Enter on a stowed cursor asks nothing");
        key(&mut gui, KeyCode::Down);
        key(&mut gui, KeyCode::Enter);
        assert!(gui.playlists.tracks.held, "opened by key, the tracks' cursor is up");
        assert!(
            gui.pending.iter().any(|e| matches!(
                e,
                Effect::Api(ApiCmd::Library { node: LibraryNode::Playlist(name), .. })
                    if name == "Morning"
            )),
            "activation asks for the playlist's tracks: {:?}",
            gui.pending
        );
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Playlist("Morning".into()),
            dest: Tab::Library,
            data: LibraryData::Tracks(vec![Track {
                filepath: "lib/one.mp3".into(),
                metadata: TrackMetadata {
                    title: Some("First Light".into()),
                    artist: Some("Vela".into()),
                    duration: Some(200.0),
                    ..TrackMetadata::default()
                },
            }]),
        });
        gui.pend(effects);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Playlists ▸ Morning"), "the crumb names the walk:\n{text}");
        assert!(text.contains("First Light"), "got:\n{text}");
        assert!(text.contains("3:20"), "durations ride the rows:\n{text}");
    }

    #[test]
    fn the_bar_reaches_both_playlist_levels() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let _en = english();
        let mut gui = pl_gui(&["Morning", "Road Trip", "Rainy Days"]);
        gui.queue_open = false;
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("/ filter"), "the list level wears the bar:\n{text}");
        assert!(!text.contains("▸ play"), "names are containers:\n{text}");

        // The filter narrows the names.
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        for c in "rain".chars() {
            super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("Rainy Days"), "got:\n{text}");
        assert!(!text.contains("Morning"), "narrowed out:\n{text}");
        assert!(text.contains("1 of 3"), "got:\n{text}");
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        // Drilled: the tracks make the verbs real; A queues them all.
        gui.act(Act::PlRow(1));
        gui.pending.clear();
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Playlist("Morning".into()),
            dest: Tab::Library,
            data: LibraryData::Tracks(vec![
                Track {
                    filepath: "lib/one.mp3".into(),
                    metadata: TrackMetadata::default(),
                },
                Track {
                    filepath: "lib/two.mp3".into(),
                    metadata: TrackMetadata::default(),
                },
            ]),
        });
        gui.pend(effects);
        let text = draw(&mut gui).join("\n");
        assert!(text.contains("▸ play"), "tracks make the verbs real:\n{text}");
        super::super::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE));
        assert_eq!(gui.app.queue.items.len(), 2, "A queues the playlist");
    }

    /// A playlist's song leads with the triangle while it plays from this
    /// server, and not while another server's song of that path plays, which
    /// is another recording. Guards a list that marks a song nobody hears.
    #[test]
    fn a_playlists_song_is_marked_by_this_servers_own_alone() {
        let _en = english();
        let mut gui = pl_gui(&["Morning"]);
        gui.app.session.server = "http://home:3000".into();
        gui.act(Act::PlRow(1));
        let title = Some("First Light".to_string());
        let song = Track { filepath: "lib/one.mp3".into(), metadata: TrackMetadata { title, ..TrackMetadata::default() } };
        let effects = gui.app.apply_event(Event::Library {
            generation: gui.app.session_gen(),
            node: LibraryNode::Playlist("Morning".into()),
            dest: Tab::Library,
            data: LibraryData::Tracks(vec![song.clone()]),
        });
        gui.pend(effects);
        // The bar and the queue name what plays by its file, the list alone
        // by its title.
        let track = Track { metadata: TrackMetadata::default(), ..song };
        for (server, marked) in [("http://home:3000", true), ("http://office:3000", false)] {
            let origin = Origin { server: server.into(), peer: None };
            gui.app.queue.replace(vec![Queued { origin, dj: None, track: track.clone() }]);
            gui.app.queue.current = Some(0);
            gui.app.now_playing = Some(track.clone());
            let rows = draw(&mut gui);
            let row = rows.iter().find(|row| row.contains("First Light")).expect("its row");
            // The room's columns: the nav's own triangle may be on this line.
            let row: String = row.chars().skip(17).collect();
            assert_eq!(row.contains(crate::gui::forward_glyph()), marked, "while {server}'s plays: {row:?}");
        }
    }

    #[test]
    fn the_wheel_scrolls_whichever_level_is_up() {
        let names: Vec<String> = (0..30).map(|i| format!("List {i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut gui = pl_gui(&refs);
        draw(&mut gui);
        wheel(&mut gui, 1);
        wheel(&mut gui, 1);
        assert_eq!(gui.playlists.list.scroll, 2, "the list level's wheel");
        assert_eq!(gui.playlists.tracks.scroll, 0, "the drilled level stood still");
    }

    #[test]
    fn a_name_typed_into_the_dialog_never_reaches_the_queue_panel() {
        // With the panel holding the keys, the dialog's letters went to the
        // queue first: a `C` in a playlist's name cleared it.
        let mut gui = pl_gui(&["Morning"]);
        gui.queue_open = true;
        gui.app.queue.items = vec![crate::tui::app::Queued {
            dj: None,
            origin: crate::tui::app::Origin { server: "http://host:3000".into(), peer: None },
            track: Track { filepath: "q/a.mp3".into(), metadata: Default::default() },
        }];
        gui.app.focus = crate::tui::app::Focus::Queue;
        key(&mut gui, KeyCode::Char('n'));
        for c in "Chill".chars() {
            key(&mut gui, KeyCode::Char(c));
        }
        assert_eq!(gui.playlists.dialog.as_ref().map(|d| d.name.as_str()), Some("Chill"));
        assert_eq!(gui.app.queue.items.len(), 1, "the queue is untouched");
    }
}
