//! The Search room: the query card, the five class chips, the line that says
//! where the drill stands, and the App's Search pane beneath — the class menu
//! with its hit counts, then whatever a drill opened. Its cells face
//! ([`draw`]), its acts ([`act`]) and its keys ([`box_key`] while the query
//! takes text, [`handle_key`] while it does not) are here; the pieces the
//! browse rooms share with it (the marked rows, the text field, the row verbs)
//! are the shell's. What the room says is told once for both its faces: where
//! it stands ([`place_line`]), and what a list with no row is ([`no_rows`]).

use std::borrow::Cow;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;

use crate::api::types::{SearchResults, name_key};
use crate::kit::theme::th;
use crate::kit::{dim, scroll_list, width};
use crate::tui::app::entries::search_counts;
use crate::tui::app::{Action, App, Entry, PAGE_STEP, SEARCH_CLASSES, SearchClass, SearchNode, SearchPhase, Tab};
use crate::tui::worker::LibraryNode;

use super::albums::AlbumHead;
use super::{
    Act, Gui, List, SEARCH_NAV, accent, back_glyph, bar, bright_bold, discover, draw_marked_rows, forward_glyph, keep_doors, put,
    right_at, servers, text_field,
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

// ── The rows shown ──────────────────────────────────────────────────────────

/// The pane rows on show, by their places in the pane: at the menu the
/// classes whose chip is on, inside a class or a drill every row. The draw
/// and the keys both go by this, so a press and a key mean the rows seen.
pub(super) fn shown(gui: &Gui) -> Vec<usize> {
    let on = |entry: &Entry| match entry {
        Entry::Search { node: SearchNode::Class(class), .. } => gui.classes_on[class_idx(*class)],
        _ => true,
    };
    gui.app.search.entries.iter().enumerate().filter(|(_, entry)| on(entry)).map(|(i, _)| i).collect()
}

/// Seat the cursor on a row shown: where it is if that row shows, else the
/// next that does, else the one before; the first from none, and none where
/// nothing shows. Asked before anything reads it, since a chip, a landing and
/// a way back can each leave it on a class switched off, which Enter opened
/// unseen.
pub(super) fn settle(gui: &mut Gui) {
    let rows = shown(gui);
    let cursor = &mut gui.app.search.state;
    let seat = match cursor.selected() {
        Some(at) => rows.iter().find(|row| **row >= at).or(rows.last()),
        None => rows.first(),
    };
    if cursor.selected() != seat.copied() {
        cursor.select(seat.copied());
    }
}

/// A walking key: a stowed cursor is picked up where it rests and nothing
/// moves; a held one steps `delta` rows among those shown, stopping at the
/// ends, and comes into view. Not the App's own walk, which counts the rows
/// a chip hides.
fn walk(gui: &mut Gui, delta: isize) {
    gui.seat(List::Search);
    settle(gui);
    let walks = gui.search_view.held;
    gui.search_view.pick_up();
    if walks {
        let rows = shown(gui);
        let at = gui.app.search.state.selected().and_then(|at| rows.iter().position(|row| *row == at));
        if let Some(at) = at {
            let to = at.saturating_add_signed(delta).min(rows.len() - 1);
            gui.app.search.state.select(Some(rows[to]));
        }
    }
}

/// Switch class `i` on or off. The server answers every class at once, so
/// nothing is asked; the cursor leaves a row that went.
fn flip(gui: &mut Gui, i: usize) {
    gui.classes_on[i] = !gui.classes_on[i];
    settle(gui);
}

/// Where the room's drill stands: the menu, the class, or what was opened out
/// of it, and how deep. Two places differ in it, whatever their rows read.
pub(super) fn place(app: &App) -> u64 {
    keep_doors::sig(|h| {
        use std::hash::Hash;
        let node = app.search_node();
        std::mem::discriminant(node).hash(h);
        match node {
            SearchNode::Root => {}
            SearchNode::Class(class) => class_idx(*class).hash(h),
            SearchNode::Library(node) => keep_doors::hash_node(node, h),
        }
        app.search.trail.len().hash(h);
    })
}

// ── What the room says ──────────────────────────────────────────────────────

/// What a server gives of a class at the most. It does not say that it had
/// more, so a class this full may be a part of one.
const SEARCH_CAP: usize = 30;

/// So many hits, and whether the server may have had more of them.
#[derive(Clone, Copy)]
struct Found {
    hits: usize,
    more: bool,
}

impl Found {
    /// What `class` found. More than [`SEARCH_CAP`] is the whole of it, from
    /// a server older than the cap.
    fn class(results: &SearchResults, class: SearchClass) -> Found {
        let hits = search_counts(results)[class_idx(class)];
        Found { hits, more: hits == SEARCH_CAP }
    }

    /// What the search found, of every class, whatever the chips hide.
    fn all(results: &SearchResults) -> Found {
        let counts = search_counts(results);
        Found { hits: counts.iter().sum(), more: counts.contains(&SEARCH_CAP) }
    }

    /// In the words of the `stem` family: "20 matches", "30+ items". With a
    /// plus the many's form, the count being no number the rule could take.
    fn words(self, stem: &str) -> String {
        if !self.more {
            return discover::plural(stem, self.hits as u64);
        }
        let many = format!("{stem}_many");
        t!(many.as_str(), count = format!("{}+", self.hits)).to_string()
    }
}

/// What the line under the chips says, in either face.
pub(crate) enum PlaceLine {
    /// At the class menu: how much the search found, alone.
    Menu(String),
    /// Inside a class, an artist or an album: the way back by the name of
    /// where it goes, what was opened, and how much it holds — an album as its
    /// own page says it. No count while it is on its way, nor of what did not
    /// come.
    Inside(AlbumHead),
}

/// [`PlaceLine`] of where the drill stands. None with nothing to stand in: no
/// search, one that is out or failed, and one that found nothing.
pub(super) fn place_line(gui: &Gui) -> Option<PlaceLine> {
    let app = &gui.app;
    let results = app.search_hits.as_deref().filter(|results| !results.is_empty())?;
    let found = || Found::all(results).words("gui.search.matches");
    let (here, from) = (app.search_node(), app.search_stack.parent());
    let count = match here {
        SearchNode::Root => return Some(PlaceLine::Menu(found())),
        SearchNode::Class(class) => Some(Found::class(results, *class).words("gui.files.items")),
        SearchNode::Library(_) => {
            (!app.search.entries.is_empty()).then(|| discover::plural("gui.files.items", app.search.counts().1 as u64))
        }
    };
    let name = |node: &SearchNode| match node {
        SearchNode::Root => found(),
        SearchNode::Class(class) => class_label(*class),
        SearchNode::Library(node) => node_name(node),
    };
    let (credit, year) = match here {
        // The artist's loose songs are no album's, and have no credit to say.
        SearchNode::Library(LibraryNode::Album { name, artist, album_artist, year, .. }) if !name.trim().is_empty() => {
            (album_artist.words().or_else(|| artist.clone()).filter(|credit| !credit.trim().is_empty()), *year)
        }
        _ => (None, None),
    };
    let artist = match from {
        Some(SearchNode::Library(LibraryNode::Artist(artist))) => Some(artist.as_str()),
        _ => None,
    };
    Some(PlaceLine::Inside(AlbumHead {
        back: name(from.unwrap_or(&SearchNode::Root)),
        title: name(here),
        named: artist.is_some() && credit.is_some() && name_key(artist) == name_key(credit.as_deref()),
        credit,
        year,
        count,
    }))
}

/// The name of an artist or an album opened out of the hits.
fn node_name(node: &LibraryNode) -> String {
    match node {
        LibraryNode::Album { name, .. } if name.trim().is_empty() => t!("gui.lib.singles").to_string(),
        LibraryNode::Album { name, .. } | LibraryNode::Artist(name) => name.clone(),
        // Nothing else is opened from here.
        _ => String::new(),
    }
}

/// What the list says with no row to show: which of the many empty lists it
/// is.
pub(crate) enum NoRows {
    /// On its way, in the accent as every wait's words are.
    Waiting(Cow<'static, str>),
    /// Not to be had: gold, its "! " before it.
    Failed(String),
    /// There is nothing: dim.
    Empty(Cow<'static, str>),
}

/// [`NoRows`] as the room stands, asked where no row shows; None before the
/// first search, when there is nothing to say.
pub(super) fn no_rows(gui: &Gui) -> Option<NoRows> {
    let found_none = gui.app.search_hits.as_deref().is_some_and(SearchResults::is_empty);
    Some(match gui.app.search_phase() {
        SearchPhase::Never => return None,
        SearchPhase::Out => NoRows::Waiting(t!("gui.search.searching")),
        SearchPhase::Failed => NoRows::Failed(format!("! {}", t!("gui.search.failed"))),
        SearchPhase::Landed if gui.app.search.loading => NoRows::Waiting(t!("busy.listing")),
        SearchPhase::Landed if found_none => NoRows::Empty(t!("gui.search.none")),
        // Every class it found is switched off, or what was opened did not
        // come.
        SearchPhase::Landed => NoRows::Empty(t!("gui.files.empty")),
    })
}

/// Whether what was opened holds nothing: its `..` stands alone, which without
/// a word under it read as a list.
pub(super) fn holds_nothing(gui: &Gui) -> bool {
    let pane = &gui.app.search;
    !pane.entries.is_empty() && pane.counts().1 == 0
}

// ── Acts and keys ───────────────────────────────────────────────────────────

/// The room's acts. Returns true when the act was its own.
pub(super) fn act(gui: &mut Gui, act: &Act) -> bool {
    match act {
        // The pointer's: it leaves the hand's place here, and the hand down.
        Act::Chip(i) => {
            gui.chip = *i;
            gui.chip_held = false;
            flip(gui, *i);
        }
        Act::EditQuery => open_box(gui),
        Act::SearchBack => step_out(gui),
        _ => return false,
    }
    true
}

/// Whether `act` works the room's list, and so ends the typing over it: a
/// press on a row or on a verb of one, for a song's sheet, or on the way back
/// out of the list, after which the keys are the list's. Not a class chip,
/// which asks nothing, nor the wheel or the thumb.
pub(super) fn acts_on_the_list(act: &Act) -> bool {
    matches!(act, Act::PaneRow(List::Search, ..) | Act::More(Tab::Search, _) | Act::SearchBack)
}

/// One step out of the drill, by `h` or by the way back, which stands while
/// what was opened is on its way and after it failed. The row it came through
/// comes into view, as Files' does.
fn step_out(gui: &mut Gui) {
    gui.seat(List::Search);
    let before = place(&gui.app);
    gui.forward(Action::Back);
    if place(&gui.app) != before {
        gui.search_view.reveal = true;
        // The class it came through may be switched off since.
        settle(gui);
    }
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

/// Open the box, which needs a session to ask. Both hands go down: the box
/// swallows their keys, so either would be lit and dead.
fn open_box(gui: &mut Gui) {
    if gui.app.connected {
        stow_hands(gui);
        gui.forward(Action::StartSearch);
    }
}

/// Put the room's two hands down, the rows' cursor and the chips' hand.
pub(super) fn stow_hands(gui: &mut Gui) {
    gui.search_view.stow();
    gui.chip_held = false;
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

/// Search browsing: the same pane keys as Files, plus the chips' hand on
/// ←/→ and `t` to flip the class under it. The two hands may be up together,
/// their keys being different ones; Esc stows both. `None` when the room is not up,
/// or the key is not one of its own.
pub(super) fn handle_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if gui.active != SEARCH_NAV {
        return None;
    }
    // Whatever the key does, it does to a row on show.
    settle(gui);
    match key.code {
        KeyCode::Down => walk(gui, 1),
        KeyCode::Up => walk(gui, -1),
        KeyCode::PageDown => walk(gui, PAGE_STEP),
        KeyCode::PageUp => walk(gui, -PAGE_STEP),
        // Enter and back bring the cursor into view, as Files' do, so no key
        // acts on a row nobody sees (Q-S2-2, Q-S4-1): Enter where it was held
        // — stowed, it does nothing — and back where the place moved.
        KeyCode::Enter => {
            let held = gui.search_view.held;
            gui.row_verb(List::Search, Action::Activate);
            if held {
                gui.search_view.reveal = true;
            }
        }
        KeyCode::Char('h') | KeyCode::Backspace => step_out(gui),
        KeyCode::Char('a') => gui.row_verb(List::Search, Action::AddToQueue),
        KeyCode::Char('N') => gui.row_verb(List::Search, Action::AddNext),
        KeyCode::Char('P') => gui.row_verb(List::Search, Action::PlayNow),
        KeyCode::Esc if gui.search_view.held || gui.chip_held => stow_hands(gui),
        // The chips' hand: stowed, its keys only bring it up where it was.
        KeyCode::Left | KeyCode::Right | KeyCode::Char('t') if !gui.chip_held => gui.chip_held = true,
        KeyCode::Left => gui.chip = gui.chip.saturating_sub(1),
        KeyCode::Right => gui.chip = (gui.chip + 1).min(SEARCH_CLASSES.len() - 1),
        KeyCode::Char('t') => flip(gui, gui.chip),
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
    // What a press does, until it has: over the words being typed, the
    // tooltip is in their way.
    if !editing {
        gui.ui.tip_keyed(card, t!("gui.search.edit_tip").to_string());
    }

    // The class chips: toggle words wearing their state (the bar's toggle
    // grammar), two cells apart, and one where the row would outgrow the
    // room — Japanese, at the floor.
    let chips_y = content.y + 3;
    let labels = SEARCH_CLASSES.map(class_label);
    let widths = labels.each_ref().map(|label| width(label) as u16);
    let gaps = labels.len() as u16 - 1;
    let gap = if widths.iter().sum::<u16>() + 2 * gaps > content.width { 1 } else { 2 };
    let mut x = content.x;
    for (i, label) in labels.iter().enumerate() {
        let rect = Rect { x, y: chips_y, width: widths[i], height: 1 };
        let on = gui.classes_on[i];
        let style = if gui.chip_held && gui.chip == i {
            // The hand: a slab of the chip's own state, not the selection's
            // one colour, under which on and off looked alike.
            Style::default().bg(if on { th().ok } else { th().dim }).fg(th().on_accent).add_modifier(Modifier::BOLD)
        } else if on {
            // Under the pointer too, so the press that switches it off shows.
            Style::default().fg(th().ok).add_modifier(Modifier::BOLD)
        } else if gui.ui.hovers(rect) {
            bright_bold()
        } else {
            dim()
        };
        put(frame, x, chips_y, label, style);
        gui.ui.click(rect, Act::Chip(i));
        x += rect.width + gap;
    }

    draw_place(frame, gui, Rect { y: chips_y + 1, height: 1, ..content });

    // The rows shown, each with its place in the pane, so clicks land on the
    // right entry whatever a chip hides.
    settle(gui);
    let visible_rows = shown(gui);

    let list = Rect {
        x: content.x,
        y: chips_y + 3,
        width: content.width - 2,
        height: content.height.saturating_sub(6 + 2),
    };
    if visible_rows.is_empty() {
        match no_rows(gui) {
            None => {}
            Some(NoRows::Waiting(words)) => put(frame, list.x, list.y, &words, accent()),
            Some(NoRows::Failed(words)) => put(frame, list.x, list.y, &words, Style::default().fg(th().gold)),
            Some(NoRows::Empty(words)) => put(frame, list.x, list.y, &words, dim()),
        }
        return;
    }
    let selected = gui.app.search.state.selected();
    let sel_pos = selected.and_then(|sel| visible_rows.iter().position(|i| *i == sel));
    let (first, visible) = gui.search_view.window(visible_rows.len(), sel_pos, list.height as usize);
    let lit = gui.search_view.shown(selected);
    // A connected server's song hits wear their songs' copies (the user's
    // 2026-10-27 call): asked for the hits on screen, by the words they
    // answer, the box open or not.
    let total = visible_rows.len();
    if gui.app.session.peer.is_some() {
        // The block of hits that holds those on screen.
        marks(gui, &visible_rows[keep_doors::near(first, visible, total)]);
    }
    let entries = &gui.app.search.entries;
    let rows: Vec<(usize, &Entry)> =
        visible_rows[first..first + visible].iter().filter_map(|&i| entries.get(i).map(|e| (i, e))).collect();
    let marks = keep_doors::row_marks(&gui.app, &rows, false);
    let playing = gui.app.now_playing.as_ref().map(|t| t.filepath.as_str());
    draw_marked_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        &marks,
        list,
        lit,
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
    if holds_nothing(gui) && list.height > 1 {
        put(frame, list.x, list.y + 1, &t!("gui.files.empty"), dim());
    }
}

/// The place line on `line` ([`place_line`]): at the menu the count alone, dim;
/// inside, the way back, the small pointer and what was opened, an album's
/// credit and year after it, and the count at the right, giving way as the
/// album page's line does (`keep_doors::fit_album`).
fn draw_place(frame: &mut Frame, gui: &mut Gui, line: Rect) {
    let AlbumHead { back, title, credit, named, year, count } = match place_line(gui) {
        None => return,
        Some(PlaceLine::Menu(found)) => {
            put(frame, line.x, line.y, &bar::clip(&found, line.width as usize), dim());
            return;
        }
        Some(PlaceLine::Inside(head)) => head,
    };
    let back_full = format!("{} {back}", back_glyph());
    let way = format!("{} ", forward_glyph());
    let year = year.map(|year| format!(" · {year}")).unwrap_or_default();
    let count = count.unwrap_or_default();
    // The count ends a cell in, as a browse room's does (browser-top-bar
    // clause 1).
    let head = keep_doors::Head::search_place(line.width.saturating_sub(1), &back_full, &way, &title, credit.as_deref(), &year, &count);
    let plan = keep_doors::fit_album(&head, named);
    let back_label = if plan.short { back_glyph().to_string() } else { back_full };
    let button = Rect { width: width(&back_label) as u16, ..line };
    let hover = gui.ui.hovers(button);
    put(frame, line.x, line.y, &back_label, if hover { bright_bold() } else { dim() });
    gui.ui.click(button, Act::SearchBack);
    let bold = Style::default().add_modifier(Modifier::BOLD);
    // The pointer goes with the word it points from.
    if !plan.short {
        put(frame, button.right() + 1, line.y, &way, bold);
    }
    let name = format!("{}{}", plan.subject, plan.credit.unwrap_or_default());
    let x = line.x + if plan.short { head.lead.1 } else { head.lead.0 };
    put(frame, x, line.y, &name, bold);
    if plan.year {
        put(frame, x + width(&name) as u16, line.y, &year, dim());
    }
    if plan.count {
        put(frame, right_at(line, &count), line.y, &count, dim());
    }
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
