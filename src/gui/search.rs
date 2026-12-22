//! The Search room: the query card, the five class chips, the line that says
//! where the drill stands, and the App's Search pane beneath — the class menu
//! with its hit counts, then whatever a drill opened. Its cells face
//! ([`draw`]), its acts ([`act`]) and its keys ([`box_key`] while the query
//! takes text, [`handle_key`] while it does not) are here; the pieces the
//! browse rooms share with it (the marked rows, the text field, the row verbs)
//! are the shell's. What the room says is told once for both its faces: where
//! it stands ([`place_line`]), each row ([`row_words`]), and what a list with
//! no row is ([`no_rows`]).

use std::borrow::Cow;
use std::cmp::Reverse;
use std::ops::Range;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use rust_i18n::t;
use unicode_segmentation::UnicodeSegmentation;

use crate::api::types::{SearchResults, name_key};
use crate::kit::theme::{Theme, Tier, th};
use crate::kit::{dim, scroll_list, width};
use crate::tui::app::entries::search_counts;
use crate::tui::app::{Action, App, Entry, PAGE_STEP, SEARCH_CLASSES, SearchClass, SearchNode, SearchPhase, Tab};
use crate::tui::worker::LibraryNode;

use super::albums::{AlbumHead, SongWords, another};
use super::{
    Act, Gui, List, SEARCH_NAV, Words, accent, back_glyph, bar, bright_bold, clip_lead, cut_mark, discover, draw_worded_rows,
    forward_glyph, keep_doors, put, put_named, right_at, sel, servers, text_field,
};

#[cfg(feature = "window")]
pub(crate) mod egui_view;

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

/// The room's window on the rows shown, `(first, visible)` by their places
/// among them, in `fit` rows, its cursor settled on one: once a frame, by the
/// face that draws the room. None where no row shows, and what would have
/// brought the cursor into view waits for one.
pub(super) fn window(gui: &mut Gui, fit: usize) -> Option<(usize, usize)> {
    if !gui.app.connected {
        return None;
    }
    settle(gui);
    let rows = shown(gui);
    if rows.is_empty() {
        return None;
    }
    let cursor = gui.app.search.state.selected().and_then(|at| rows.iter().position(|row| *row == at));
    Some(gui.search_view.window(rows.len(), cursor, fit))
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

    /// "20", or "30+" where there may be more.
    fn figure(self) -> String {
        format!("{}{}", self.hits, if self.more { "+" } else { "" })
    }

    /// In the words of the `stem` family: "20 matches", "30+ items". With a
    /// plus the many's form, the count being no number the rule could take.
    fn words(self, stem: &str) -> String {
        if !self.more {
            return discover::plural(stem, self.hits as u64);
        }
        let many = format!("{stem}_many");
        t!(many.as_str(), count = self.figure()).to_string()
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
    let artist = artist_of(from);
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

/// What a row of the list says, in either face (the owner's 2026-12-16
/// answer): what it is, and after it, standing back, what tells it from the
/// next or why it matched.
pub(crate) struct RowSaid<'a> {
    pub name: Cow<'a, str>,
    pub aside: Option<Aside>,
    /// What stands at the row's right: a class's count. None where a row has
    /// nothing there, or a song's length, which is the face's own.
    pub detail: Option<String>,
}

/// What stands after a row's name.
pub(crate) enum Aside {
    /// An album's artist and year: cut at its end.
    Words(String),
    /// The folder of a file. It is cut at its head, so the part that tells
    /// stays in view, as every path of the GUI's is.
    Folder(String),
    /// The line of a song's that matched, which starts where the word that
    /// matched is in view.
    Line(Line),
}

/// The line of a song's lyrics that a search matched, and where in it the
/// word stands that says why.
pub(crate) struct Line {
    pub words: String,
    hit: Option<Hit>,
}

/// The word of a line that says why it matched ([`hit`]), in the line's bytes.
struct Hit {
    /// Where the word before it starts; none before the line's first.
    before: Option<usize>,
    word: Range<usize>,
}

impl Line {
    /// The line `words`, searched by `terms` ([`terms`]).
    fn of(words: String, terms: &[Vec<String>]) -> Line {
        let hit = hit(&words, terms);
        Line { words, hit }
    }

    /// The line from where it shows the word that matched, in the room `fits`
    /// measures: whole where the line fits, or where a cut at its end still
    /// shows the word whole; else behind `mark` from the word before that
    /// one, where the two of them fit, or from the word itself. What is left
    /// of it is cut at its end, as any words are. With no such word, or no
    /// room for a letter of it between two marks, the line as it is.
    ///
    /// It starts on a word's first letter, so an ellipsis the server began
    /// the line with gives way to the mark. Signs alone may stand before the
    /// line's first word, a row of notes: they give way for it too, but not
    /// one sign, whose room the mark would take.
    pub(crate) fn at_the_match(&self, mark: char, fits: impl Fn(&str) -> bool) -> Cow<'_, str> {
        let words = self.words.as_str();
        let Some(Hit { before, word }) = &self.hit else { return words.into() };
        let shows = |head: &str, from: usize, to: usize| fits(&format!("{head}{}", &words[from..])) || fits(&format!("{head}{}{mark}", &words[from..to]));
        let gains = words[..word.start].graphemes(true).nth(1).is_some();
        if !gains || shows("", 0, word.end) {
            return words.into();
        }
        let head = mark.to_string();
        let letter = word.start + words[word.start..].graphemes(true).next().map_or(0, str::len);
        let from = match before {
            Some(before) if shows(&head, *before, word.end) => *before,
            _ if shows(&head, word.start, letter) => word.start,
            _ => return words.into(),
        };
        format!("{head}{}", &words[from..]).into()
    }
}

/// The words `query` searches a line for, as the server takes them apart
/// (mStream's search-query.js and SQLite's FTS5): parted by spaces, one that
/// `-` leads left out, for it names what is not there, and each the words the
/// index reads in it ("don't" is two), the last of which may go on.
fn terms(query: &str) -> Vec<Vec<String>> {
    let term = |typed: &str| indexed(typed).into_iter().map(|at| folded(&typed[at])).collect::<Vec<_>>();
    query.split_whitespace().filter(|typed| !typed.starts_with('-')).map(term).filter(|term| !term.is_empty()).collect()
}

/// What stands inside a word to a reader where the index parts it: the
/// apostrophe, and the accents and the turned quote typed for one; Catalan's
/// dot ("col·lecció"); and three marks of no width, the two that keep letters
/// apart or together, as Persian writes, and the soft hyphen.
const JOINS: [&str; 9] = ["'", "\u{2019}", "\u{2018}", "`", "\u{b4}", "\u{b7}", "\u{200c}", "\u{200d}", "\u{ad}"];

/// The word of `line` that the longest of `terms` to be found there begins,
/// the first such: a line matched by several words says the most by that one,
/// where "a" or "the" stands in any. One of [`JOINS`] joins what the index
/// parts, "l'été" being one word to a reader: the word starts and ends where
/// that one does.
fn hit(line: &str, terms: &[Vec<String>]) -> Option<Hit> {
    let words = indexed(line);
    let read: Vec<String> = words.iter().map(|at| folded(&line[at.clone()])).collect();
    let begins = |term: &Vec<String>, at: usize| {
        let Some(((last, whole), here)) = term.split_last().zip(read.get(at..at + term.len())) else { return false };
        here[..whole.len()] == *whole && here[whole.len()].starts_with(last)
    };
    let letters = |term: &Vec<String>| term.iter().map(|word| word.chars().count()).sum::<usize>();
    let found = |term: &Vec<String>| (0..words.len()).find(|at| begins(term, *at)).map(|at| (Reverse(letters(term)), at, term.len()));
    let (_, at, len) = terms.iter().filter_map(found).min()?;
    let joined = |at: usize| at > 0 && JOINS.contains(&&line[words[at - 1].end..words[at].start]);
    let starts = |at: usize| (0..=at).rev().find(|at| !joined(*at)).unwrap_or(at);
    let first = starts(at);
    let last = (at + len..words.len()).take_while(|at| joined(*at)).last().unwrap_or(at + len - 1);
    let before = first.checked_sub(1).map(|at| words[starts(at)].start);
    Some(Hit { before, word: words[first].start..words[last].end })
}

/// The words the server's index reads in `text`, in its bytes: each a run of
/// letters and figures and the accents that stand on them.
fn indexed(text: &str) -> Vec<Range<usize>> {
    use unicode_normalization::char::is_combining_mark;
    let (mut words, mut from) = (Vec::new(), None);
    for (at, c) in text.char_indices() {
        let inside = c.is_alphanumeric() || from.is_some() && is_combining_mark(c);
        match from {
            None if inside => from = Some(at),
            Some(start) if !inside => {
                words.push(start..at);
                from = None;
            }
            _ => {}
        }
    }
    words.extend(from.map(|start| start..text.len()));
    words
}

/// `word` as the server compares it: in lower case, the Latin and the Greek
/// letters and the Russian ё without their accents, the two sigmas one. A
/// mark of another script's tells one letter from another (й from и, が from
/// か) and stays.
fn folded(word: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    let mut bare = false;
    let stays = |c: &char| {
        if is_combining_mark(*c) {
            return !bare;
        }
        bare = *c < '\u{400}' || *c == '\u{435}';
        true
    };
    word.to_lowercase().nfd().filter(stays).map(|c| if c == '\u{3c2}' { '\u{3c3}' } else { c }).nfc().collect()
}

/// The words of the rows on view.
pub(crate) enum RowWords<'a> {
    /// An album's songs, as its own page says them; its `..` by its label.
    Songs(SongWords),
    /// Any other list's rows, one for one.
    Said(Vec<RowSaid<'a>>),
}

/// The words of `rows`, the rows on view by their places in the pane.
pub(super) fn row_words<'a>(app: &App, rows: &[(usize, &'a Entry)]) -> RowWords<'a> {
    let here = app.search_node();
    if let SearchNode::Library(album @ LibraryNode::Album { .. }) = here {
        return RowWords::Songs(SongWords::of(album, artist_of(app.search_stack.parent()), app.search.all()));
    }
    let results = app.search_hits.as_deref();
    let of = artist_of(Some(here)).map(|artist| name_key(Some(artist)));
    let searched = match here {
        SearchNode::Class(SearchClass::Lyrics) => app.searched().map(terms).unwrap_or_default(),
        _ => Vec::new(),
    };
    let said = |(at, entry): &(usize, &'a Entry)| {
        let label = |aside: Option<Aside>| RowSaid { name: entry.label().into(), aside, detail: None };
        match (*entry, here) {
            (Entry::Search { node: SearchNode::Class(class), .. }, _) => RowSaid {
                name: class_label(*class).into(),
                aside: None,
                detail: results.map(|results| Found::class(results, *class).figure()),
            },
            (Entry::Node { node: node @ LibraryNode::Album { .. }, .. }, _) => {
                RowSaid { name: node_name(node).into(), aside: whose(node, of.as_deref()).map(Aside::Words), detail: None }
            }
            // It matched by its path, so the file is what it is called by.
            (Entry::Track { track, .. }, SearchNode::Class(SearchClass::Files)) => {
                let folder = track.filepath.rsplit_once('/').map(|(folder, _)| folder).filter(|folder| !folder.is_empty());
                RowSaid { name: track.file_name().into(), aside: folder.map(|folder| Aside::Folder(folder.to_string())), detail: None }
            }
            (Entry::Track { track, .. }, SearchNode::Class(SearchClass::Lyrics)) => {
                // The class's hits stand in their own order under its `..`.
                let hit = results.zip(at.checked_sub(1)).and_then(|(results, at)| results.lyrics.get(at));
                let line = hit.filter(|hit| hit.filepath == track.filepath).and_then(|hit| hit.snippet.as_deref());
                // On one line: the server leaves the song's line breaks in.
                let line = line.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "));
                label(line.filter(|line| !line.is_empty()).map(|line| Aside::Line(Line::of(line, &searched))))
            }
            _ => label(None),
        }
    };
    RowWords::Said(rows.iter().map(said).collect())
}

/// Whose the album `node` is and its year, "Vela · 2019", or the one that is
/// known; under an artist, `of` his name's key, whose it is only where it is
/// another's (the owner's 2026-12-15 answer). An album its rows credit to
/// different artists is nobody's to name on a row, and an artist's loose songs
/// are no album.
fn whose(node: &LibraryNode, of: Option<&str>) -> Option<String> {
    let LibraryNode::Album { name, artist, album_artist, year, .. } = node else { return None };
    if name.trim().is_empty() {
        return None;
    }
    let artist = album_artist.known().or(artist.as_deref()).filter(|artist| another(artist, of.unwrap_or_default()));
    let parts: Vec<String> = artist.map(str::to_string).into_iter().chain(year.map(|year| year.to_string())).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The artist whose albums `node` lists.
fn artist_of(node: Option<&SearchNode>) -> Option<&str> {
    match node {
        Some(SearchNode::Library(LibraryNode::Artist(artist))) => Some(artist),
        _ => None,
    }
}

impl RowSaid<'_> {
    /// The row's words from `at`, the name in the row's `style` and what
    /// follows it dim, or on the keyboard's row (`held`) in the selection's
    /// colours. `whole` is the room the row has at rest and `beside` what its
    /// verbs leave of that, while they are up (`verbs`).
    ///
    /// What gives way at its head, a folder and a line that matched, is cut
    /// there once, to the room beside the verbs, so it does not move as the
    /// pointer comes. Where the name leaves it less than [`HEAD_CUT_FLOOR`]
    /// there it has the row's, and the verbs cover its end: cut to so little
    /// it said nothing, pointer or no pointer. Where they cover all it says
    /// the name stands alone ([`tells`]).
    pub(super) fn put(&self, frame: &mut Frame, at: (u16, u16), verbs: bool, (whole, beside): (usize, usize), style: Style, held: bool) {
        let after = |room: usize| room.saturating_sub(width(&self.name) + 3);
        let once = |words: &str| if width(words) <= after(beside) || after(beside) >= HEAD_CUT_FLOOR { after(beside) } else { after(whole) };
        let aside = self.aside.as_ref().and_then(|aside| {
            let shown = match aside {
                Aside::Words(words) => Cow::Borrowed(words.as_str()),
                Aside::Folder(folder) => Cow::Owned(clip_lead(folder, once(folder))),
                Aside::Line(line) => {
                    let room = once(&line.words);
                    line.at_the_match(cut_mark(), |words| width(words) <= room)
                }
            };
            (!verbs || tells(&shown, aside.least(&shown), |words| width(words) <= after(beside))).then_some(shown)
        });
        let room = if verbs { beside } else { whole };
        put_named(frame, at, room, (&self.name, style), (aside.as_deref(), if held { sel() } else { dim() }));
    }
}

impl Aside {
    /// How many letters of `shown`, what its row shows of it, must stand
    /// beside the verbs for it to stand there at all ([`tells`]): a folder cut
    /// at its head is no name any more under four.
    pub(crate) fn least(&self, shown: &str) -> usize {
        match self {
            Aside::Folder(folder) if folder != shown => 4,
            _ => 1,
        }
    }
}

/// Whether the room `fits` measures leaves `shown`, which stands back after a
/// row's name and is cut at its end there, `least` letters or figures to
/// read. Beside a row's verbs what has fewer goes: cut to its ellipsis it told
/// nothing, and what was cut at its head too was two of them.
pub(crate) fn tells(shown: &str, least: usize, fits: impl Fn(&str) -> bool) -> bool {
    let mut letters = shown.grapheme_indices(true).filter(|(_, grapheme)| grapheme.contains(char::is_alphanumeric));
    match letters.nth(least - 1) {
        Some((at, letter)) => fits(shown) || fits(&format!("{}\u{2026}", &shown[..at + letter.len()])),
        // "!!!" is a name too, whole.
        None => least == 1 && fits(shown),
    }
}

/// The least that what gives way at its head is cut to beside its row's verbs,
/// as a head's credit is (`keep_doors`).
const HEAD_CUT_FLOOR: usize = 12;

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

/// What Search's egui face draws from, read off the Gui after the cells drew,
/// with what the room's slot laid out (`middle::room_slot`): what the cells'
/// own draw reads. The rows are those shown, each of its own place in the
/// pane, and the slot's window, like the cursor, goes by their places among
/// them. With no session, the room's name alone and what a room says then,
/// however its drill was left. On a peer the songs on view wear their copies'
/// marks, read off the App's holder; the line under the chips says nothing of
/// copies, there or on an album opened here.
#[cfg(feature = "window")]
pub(super) fn view<'a>(gui: &'a Gui, slot: &super::middle::RoomSlot) -> egui_view::SearchView<'a> {
    use super::browse::egui_view::{Places, Rows};
    use egui_view::{Body, Head, SearchView};
    let depth = gui.app.search.trail.len();
    if !gui.app.connected {
        let body = Body::Disconnected(servers::disconnected_view(gui));
        return SearchView { head: None, place: None, depth, body };
    }
    let head = Head {
        query: &gui.app.query,
        live: box_open(gui),
        // A modal holds the keys, and what the input method composes is its.
        composition: if gui.modal_open() { "" } else { gui.ui.composition() },
        classes: SEARCH_CLASSES.map(class_label),
        on: gui.classes_on,
        held: gui.chip_held.then_some(gui.chip),
    };
    let body = match slot.window {
        None => Body::Nothing(no_rows(gui)),
        Some((first, visible)) => {
            let (rows, entries) = (shown(gui), &gui.app.search.entries);
            let cursor = gui.search_view.shown(gui.app.search.state.selected());
            let on_view: Vec<(usize, &Entry)> =
                rows.iter().skip(first).take(visible).filter_map(|&at| entries.get(at).map(|entry| (at, entry))).collect();
            let rows = Rows {
                list: List::Search,
                entries,
                first,
                visible,
                cursor: cursor.and_then(|at| rows.iter().position(|row| *row == at)),
                places: Places::At(rows),
                playing: gui.app.now_playing.as_ref().map(|track| track.filepath.as_str()),
                verbs: gui.app.capture.is_none(),
                words: Some(row_words(&gui.app, &on_view)),
                marks: keep_doors::row_marks(&gui.app, &on_view, false),
                nothing_matched: holds_nothing(gui),
            };
            Body::Rows(rows, place(&gui.app))
        }
    };
    SearchView { head: Some(head), place: place_line(gui), depth, body }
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

/// The room comes up, by its nav row, with a session, or as another screen
/// gives way to it: the box opens by itself where a search is the next thing
/// to do, with nothing asked yet or the last one failed. One on its way, or
/// landed, is what is being waited for or looked at: it stands, and the keys
/// are its list's.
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
            // asked for none, though a search may be out already.
            let blank = gui.app.query.trim().is_empty();
            gui.forward(Action::Submit);
            if !blank && gui.app.search_phase() == SearchPhase::Out {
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
/// when it has no session and so shows neither a row nor a chip to work (the
/// list rooms' rule), or when the key is not one of its own.
pub(super) fn handle_key(gui: &mut Gui, key: KeyEvent) -> Option<bool> {
    if gui.active != SEARCH_NAV || !gui.app.connected {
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
        let style = chip_style(th(), gui.classes_on[i], gui.chip_held && gui.chip == i, gui.ui.hovers(rect));
        put(frame, x, chips_y, label, style);
        gui.ui.click(rect, Act::Chip(i));
        x += rect.width + gap;
    }

    draw_place(frame, gui, Rect { y: chips_y + 1, height: 1, ..content });

    let list = Rect {
        x: content.x,
        y: chips_y + 3,
        width: content.width - 2,
        height: content.height.saturating_sub(6 + 2),
    };
    let Some((first, visible)) = window(gui, list.height as usize) else {
        match no_rows(gui) {
            None => {}
            Some(NoRows::Waiting(words)) => put(frame, list.x, list.y, &words, accent()),
            Some(NoRows::Failed(words)) => put(frame, list.x, list.y, &words, Style::default().fg(th().gold)),
            Some(NoRows::Empty(words)) => put(frame, list.x, list.y, &words, dim()),
        }
        return;
    };
    // The rows shown, each with its place in the pane, so clicks land on the
    // right entry whatever a chip hides.
    let visible_rows = shown(gui);
    let lit = gui.search_view.shown(gui.app.search.state.selected());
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
    let words = row_words(&gui.app, &rows);
    draw_worded_rows(
        frame,
        &mut gui.ui,
        playing,
        &rows,
        &marks,
        list,
        lit,
        List::Search,
        gui.app.capture.is_none(),
        match &words {
            RowWords::Songs(songs) => Words::Album(songs),
            RowWords::Said(said) => Words::Said(said),
        },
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

/// How a class chip is drawn: its class `on` or off, the hand on it (`held`)
/// or the pointer over it (`hover`).
fn chip_style(theme: &Theme, on: bool, held: bool, hover: bool) -> Style {
    let bold = Style::default().add_modifier(Modifier::BOLD);
    if held {
        // The hand: a slab of the chip's own state, not the selection's one
        // colour, under which on and off looked alike. Off, with 16 colours,
        // the word is not bold: xterm and PuTTY brighten bold black to the
        // dark grey it would stand on.
        let word = if !on && theme.tier == Tier::Ansi { Style::default() } else { bold };
        word.bg(if on { theme.ok } else { theme.dim }).fg(theme.on_accent)
    } else if on {
        // Under the pointer too, so the press that switches it off shows.
        bold.fg(theme.ok)
    } else if hover {
        bold.fg(theme.bright)
    } else {
        Style::default().fg(theme.dim)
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

/// What the cells do on a peer besides paint, where egui draws the room: the
/// marks asked of the block of hits that holds those in the slot's `window` on
/// the rows shown. With none on view nothing is asked, as in cells.
#[cfg(feature = "window")]
pub(super) fn duties(gui: &mut Gui, window: Option<(usize, usize)>) {
    let Some((first, visible)) = window else { return };
    let rows = shown(gui);
    marks(gui, &rows[keep_doors::near(first, visible, rows.len())]);
}

#[cfg(test)]
pub(super) mod tests;
