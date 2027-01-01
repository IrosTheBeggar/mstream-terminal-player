//! The cells rooms in Japanese and in Chinese, whose letters are two cells
//! wide: each word a press answers is drawn whole, and answers on all of
//! itself. A room that counted a word's letters for its cells drew the next
//! word over its end, and a press on its second half did nothing.

use super::*;
use crate::api::types::{Genre, GenreList, GenreSource, JourneyStop, PlaylistSummary, Track, TrackMetadata};
use crate::config::{PeerEntry, ServerEntry};
use crate::tui::app::{SonicSide, SonicView};
use crate::tui::worker::{LibraryData, LibraryNode};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

const HOST: &str = "http://attic.local:3000";
const OFFICE: &str = "http://office.local:3000";

/// A look at the rooms: what is on screen, how the terminal shows it, and
/// what is wrong with it.
struct Look {
    at: String,
    buffer: Buffer,
    faults: Vec<String>,
}

impl Look {
    fn new(code: &str) -> Look {
        Look { at: code.to_string(), buffer: Buffer::empty(Rect::default()), faults: Vec::new() }
    }

    /// `gui` drawn in the terminal's opening size, which `what` names.
    fn draw(&mut self, what: &str, gui: &mut Gui) {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        self.buffer = terminal.backend().buffer().clone();
        self.at = format!("{} {what}", &self.at[..2]);
    }

    /// The glyphs of row `y` as the terminal shows them, each with its
    /// column: one two cells wide hides the cell after it.
    fn glyphs(&self, y: u16) -> Vec<(u16, &str)> {
        let (mut row, mut x) = (Vec::new(), 0);
        while x < self.buffer.area.width {
            let glyph = self.buffer[(x, y)].symbol();
            row.push((x, glyph));
            x += crate::kit::width(glyph).max(1) as u16;
        }
        row
    }

    /// Where `words` stand whole: their first column, the one after their
    /// last, and their row.
    fn find(&self, words: &str) -> Option<(u16, u16, u16)> {
        (0..self.buffer.area.height).find_map(|y| {
            let row = self.glyphs(y);
            let line: String = row.iter().map(|(_, glyph)| *glyph).collect();
            let (at, mut bytes) = (line.find(words)?, 0);
            let (x, _) = row.iter().find(|(_, glyph)| {
                bytes += glyph.len();
                bytes > at
            })?;
            Some((*x, *x + crate::kit::width(words) as u16, y))
        })
    }

    /// `words` stand whole; None, and a fault, where they do not.
    fn whole(&mut self, words: &str) -> Option<(u16, u16, u16)> {
        let found = self.find(words);
        if found.is_none() {
            let rows: Vec<String> =
                (0..self.buffer.area.height).map(|y| self.glyphs(y).into_iter().map(|(_, glyph)| glyph).collect::<String>()).collect();
            self.faults.push(format!("{}: {words:?} is not whole:\n{}", self.at, rows.join("\n")));
        }
        found
    }

    /// `act` answers on all of `words`, which stand whole there.
    fn answers(&mut self, gui: &Gui, act: &Act, words: &str) {
        let rects = gui.ui.clicks.iter().filter(|(rect, answer)| answer == act && rect.height == 1);
        let there: Vec<(String, u16)> = rects
            .map(|(rect, _)| {
                let glyphs = self.glyphs(rect.y).into_iter().filter(|(x, _)| (rect.x..rect.right()).contains(x));
                (glyphs.map(|(_, glyph)| glyph).collect(), rect.width)
            })
            .collect();
        let whole = (words.to_string(), crate::kit::width(words) as u16);
        if !there.contains(&whole) {
            self.faults.push(format!("{}: {act:?} answers on {there:?}, not on {whole:?}", self.at));
        }
    }

    fn same<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, got: T, wanted: T) {
        if got != wanted {
            self.faults.push(format!("{}: {what} at {got:?}, not {wanted:?}", self.at));
        }
    }
}

/// A connected session, its queue closed.
fn connected() -> Gui {
    let mut gui = Gui::new(Config::default(), false, App::new(Some(HOST.into()), None, None));
    gui.app.connected = true;
    gui.app.session.server = HOST.into();
    gui.app.session.server_id = HOST.into();
    gui.queue_open = false;
    gui
}

fn track(path: &str, title: &str) -> Track {
    let metadata = TrackMetadata {
        title: Some(title.into()),
        duration: Some(258.0),
        musical_key: Some("8A".into()),
        bpm: Some(130),
        has_lyrics: true,
        ..TrackMetadata::default()
    };
    Track { filepath: path.into(), metadata }
}

/// Files on two songs.
fn files() -> Gui {
    let mut gui = connected();
    gui.act(Act::Nav(FILES_NAV));
    let song = |path: &str, title: &str| Entry::Track { label: title.into(), track: Box::new(track(path, title)) };
    gui.app.files.set(vec![Entry::Parent, song("music/a.mp3", "夜に駆ける"), song("music/b.mp3", "群青")]);
    gui
}

/// What the server answers for the Library's `node`.
fn land(gui: &mut Gui, node: LibraryNode, data: LibraryData) {
    let effects = gui.app.apply_event(Event::Library { generation: gui.app.session_gen(), node, dest: Tab::Library, data });
    gui.pend(effects);
}

fn row_of(gui: &Gui, act: &Act) -> Rect {
    gui.ui.clicks.iter().find(|(_, answer)| answer == act).map(|(rect, _)| *rect).expect("its row")
}

/// Line one and the bar of a list, the navigation beside them.
fn list_rooms(look: &mut Look) {
    let mut gui = files();
    // Auto DJ is on, so its row ends in the dot.
    gui.app.dj_server = Some(HOST.into());
    look.draw("Files", &mut gui);
    look.answers(&gui, &Act::BarFilter, &format!("/ {}", t!("gui.bar.filter")));
    look.answers(&gui, &Act::BarPlay, &format!("▸ {}", t!("gui.bar.play")));
    look.answers(&gui, &Act::BarQueueAll, &format!("+ {}", t!("gui.bar.queue")));
    look.answers(&gui, &Act::BarShuffle, &format!("⇄ {}", t!("gui.shuffle_word")));
    for line in nav::lines(&gui, look.buffer.area).lines {
        if let nav::Line::Room { index, label, current, armed, .. } = line {
            let words = format!("{}{label}{}", if current { "▸ " } else { "" }, if armed { " •" } else { "" });
            look.answers(&gui, &Act::Nav(index), &words);
        }
    }

    // Beside the queue the verbs have less room, and these two all of theirs.
    gui.queue_open = true;
    look.draw("Files, the queue open", &mut gui);
    look.answers(&gui, &Act::BarPlay, &format!("▸ {}", t!("gui.bar.play")));
    look.answers(&gui, &Act::BarQueueAll, &format!("+ {}", t!("gui.bar.queue")));
    gui.queue_open = false;

    gui.app.files.filter = "夜に駆ける".into();
    look.draw("Files, filtered", &mut gui);
    look.answers(&gui, &Act::BarFilter, "/ 夜に駆ける");
    look.answers(&gui, &Act::BarClear, "[X]");

    let mut gui = connected();
    let genres = GenreList {
        genres: vec![Genre { name: "昭和歌謡".into(), track_count: Some(2) }],
        sources: None,
        shown: GenreSource::default(),
    };
    gui.act(Act::Nav(GENRES_NAV));
    land(&mut gui, LibraryNode::Genres(GenreSource::default()), LibraryData::Genres(genres));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    let genre = gui.app.library_stack.here().clone();
    land(&mut gui, genre, LibraryData::Tracks(vec![track("a.mp3", "夜明け"), track("b.mp3", "夕焼け")]));
    look.draw("a genre", &mut gui);
    look.answers(&gui, &Act::LibBack, &format!("◂ {}", t!("gui.nav.genres")));
    look.whole(&format!("◂ {} ▸ 昭和歌謡", t!("gui.nav.genres")));
}

/// The blend's row while it is off: its value is a word, and the + after it
/// stands where a press on it raises the blend.
fn settings(look: &mut Look) {
    let mut gui = connected();
    gui.active = SETTINGS_NAV;
    gui.app.crossfade = 0.0;
    look.draw("Settings", &mut gui);
    look.answers(&gui, &Act::BlendDown, "-");
    look.answers(&gui, &Act::BlendUp, "+");
}

/// A song's sheet: its rating, and the facts after it, three cells apart.
fn sheet(look: &mut Look) {
    let mut gui = files();
    gui.act(Act::More(Tab::Files, 1));
    look.draw("a song's sheet", &mut gui);
    look.whole(&format!("☆☆☆☆☆ {}   ♪ 8A   130 BPM   {}", t!("gui.act.rate"), t!("gui.act.lyrics")));
}

fn playlists(look: &mut Look) {
    let mut gui = connected();
    gui.act(Act::Nav(PLAYLISTS_NAV));
    let named = ["朝の散歩", "夜のドライブ"].map(|name| PlaylistSummary { name: name.into() });
    land(&mut gui, LibraryNode::Playlists, LibraryData::Playlists(named.into()));
    look.draw("Playlists", &mut gui);
    let card = row_of(&gui, &Act::PlNew);
    if let Some((x, right, _)) = look.whole(&format!("+ {}", t!("gui.pl.new"))) {
        let (left, rest) = (x - card.x, card.right() - right);
        if left.abs_diff(rest) > 1 {
            look.faults.push(format!("{}: New playlist stands {left} cells in, {rest} from the right", look.at));
        }
    }

    let row = row_of(&gui, &Act::PlRow(1));
    gui.ui.pointer = Some(Position { x: row.x + 2, y: row.y });
    look.draw("Playlists, a row under the pointer", &mut gui);
    look.answers(&gui, &Act::PlRename(1), &t!("gui.pl.rename_verb"));
    look.answers(&gui, &Act::PlDelete(1), "[X]");
    gui.ui.pointer = None;

    gui.act(Act::PlNew);
    look.draw("the name of a new playlist", &mut gui);
    look.answers(&gui, &Act::PlOk, &t!("gui.pl.create"));
    gui.act(Act::PlCancel);
    gui.act(Act::PlDelete(1));
    look.draw("a playlist's delete", &mut gui);
    look.answers(&gui, &Act::PlConfirm, &t!("gui.pl.delete"));
    look.answers(&gui, &Act::PlCancel, &t!("gui.pl.cancel"));
}

fn servers(look: &mut Look) {
    let mut gui = connected();
    let peer = PeerEntry { parent: HOST.into(), id: 7, name: "夜の図書館".into(), missing: false, hidden: false };
    gui.config.servers = vec![
        ServerEntry { url: HOST.into(), ..ServerEntry::default() },
        ServerEntry { url: OFFICE.into(), ..ServerEntry::default() },
        ServerEntry { url: config::peer_identity(HOST, 7), peer: Some(peer), ..ServerEntry::default() },
    ];
    gui.act(Act::SrvMenu);
    look.draw("the server menu", &mut gui);
    for row in servers::menu_view(&gui).expect("the menu is open").rows {
        look.whole(&row.name);
        if let Some(peer) = row.peer {
            look.whole(&format!("{} · {}", row.name, peer.via));
        }
    }
    gui.act(Act::SrvCloseDrop);

    gui.settings_room = Some(SettingsRoom::Servers);
    gui.active = SETTINGS_NAV;
    // The rows' order has the peer under its parent, and then the other
    // server.
    gui.act(Act::SrvRow(2));
    look.draw("Servers, on another server", &mut gui);
    look.answers(&gui, &Act::SrvSwitch(OFFICE.into()), &t!("gui.srv.act_switch"));
    look.answers(&gui, &Act::SrvEdit(OFFICE.into()), &t!("gui.srv.act_edit"));
    look.answers(&gui, &Act::SrvDefault(OFFICE.into()), &t!("gui.srv.act_default"));
    look.answers(&gui, &Act::SrvRemove(OFFICE.into()), &t!("gui.srv.act_remove"));
    gui.app.bundled_server = Some(OFFICE.into());
    look.draw("Servers, on the installer's own", &mut gui);
    look.whole(&format!("{}   {}", t!("gui.srv.act_default"), t!("gui.srv.bundled")));
    let note = t!("gui.srv.bundled_note");
    let said = gui.ui.tips.iter().find(|(_, words)| *words == note).map(|(rect, _)| usize::from(rect.width));
    look.same("the cells that say why", said, Some(crate::kit::width(&t!("gui.srv.bundled"))));

    gui.act(Act::SrvEdit(OFFICE.into()));
    look.draw("a server's form", &mut gui);
    // It has no account, so the form is on "public".
    let (on, off) = check_glyphs();
    for (field, words, tick) in [(3, t!("gui.srv.self_signed"), off), (4, t!("gui.srv.public"), on)] {
        look.answers(&gui, &Act::FormToggle(field), &format!("{tick} {words}"));
    }
}

fn sonic(look: &mut Look) {
    let mut gui = connected();
    gui.app.capabilities.discovery_path = true;
    gui.active = SONIC_NAV;
    gui.app.tab = Tab::SonicPath;
    look.draw("Sonic path", &mut gui);
    for side in [SonicSide::Start, SonicSide::End] {
        look.answers(&gui, &Act::SonUse(side), &t!("gui.sonic.use_playing"));
        look.answers(&gui, &Act::SonRandom(side), &t!("gui.sonic.random"));
        look.answers(&gui, &Act::SonBrowse(side), &t!("gui.sonic.browse"));
    }
    // The bar two cells after its name, the hint a cell short of the card's
    // right.
    let room = gui.room_rect();
    let bar = row_of(&gui, &Act::SonLen(sonic::cell_length(0)));
    if let Some((_, right, y)) = look.whole(&t!("gui.sonic.length").to_uppercase()) {
        look.same("the length's bar", (bar.x, bar.y), (right + 2, y));
    }
    if let Some((_, right, _)) = look.whole(&t!("gui.sonic.adjust")) {
        look.same("the hint's right", right, room.x + room.width.min(60) - 1);
    }

    gui.app.now_playing = Some(track("music/n.mp3", "群青"));
    gui.act(Act::SonMenu(SonicSide::Start));
    look.draw("the ways to pick a song", &mut gui);
    look.whole(&format!("{} 群青", t!("gui.sonic.use_playing")));
    gui.act(Act::SonMenuClose);

    let (first, last) = (track("music/a.mp3", "夜に駆ける"), track("music/b.mp3", "群青"));
    let stop = |track: &Track, t: f64| JourneyStop {
        filepath: track.filepath.clone(),
        t,
        similarity: 0.8,
        metadata: track.metadata.clone(),
    };
    gui.app.sonic.stops = vec![stop(&first, 0.0), stop(&track("music/c.mp3", "怪物"), 0.5), stop(&last, 1.0)];
    (gui.app.sonic.start, gui.app.sonic.end) = (Some(first), Some(last));
    gui.app.sonic.view = SonicView::Results;
    gui.app.sonic.fetched = true;
    look.draw("a path", &mut gui);
    look.answers(&gui, &Act::SonStartOver, &t!("gui.sonic.start_over"));
    look.answers(&gui, &Act::SonMenu(SonicSide::Start), "夜に駆ける");
    look.answers(&gui, &Act::SonMenu(SonicSide::End), "群青");
    look.answers(&gui, &Act::SonBuild, &t!("gui.sonic.regenerate"));
    // The column's name and the ends' tags share one right edge, a cell
    // short of the rows'.
    let edge = row_of(&gui, &Act::SonRow(0)).right() - 1;
    for words in [t!("gui.sonic.match_col").to_uppercase(), t!("gui.sonic.start_tag").into(), t!("gui.sonic.end_tag").into()] {
        if let Some((_, right, _)) = look.whole(&words) {
            look.same(&format!("the right of {words}"), right, edge);
        }
    }

    gui.act(Act::SonSave);
    look.draw("the path's name", &mut gui);
    look.answers(&gui, &Act::SonSaveOk, &t!("gui.sonic.save_ok"));
    gui.act(Act::SonSaveCancel);
    gui.app.sonic.stops.clear();
    look.draw("no path between the two", &mut gui);
    look.answers(&gui, &Act::SonBuild, &t!("gui.sonic.retry"));
}

/// Under the pointer the first and the last song of a sonic path have a `[+]`
/// beside their tag, which was drawn over the end of it where the tag is
/// longer than the English one: in Japanese and Chinese, and in five more.
#[test]
fn a_paths_ends_have_their_plus_clear_of_their_tag_in_every_language() {
    let codes = ["en", "de", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"];
    let Some(code) = crate::setup::tests::in_own_process(&codes) else { return };
    let mut look = Look::new(code);
    let mut gui = connected();
    gui.app.capabilities.discovery_path = true;
    gui.active = SONIC_NAV;
    gui.app.tab = Tab::SonicPath;
    let stop = |title: &str| JourneyStop {
        filepath: format!("music/{title}.mp3"),
        t: 0.5,
        similarity: 0.8,
        metadata: track("music/a.mp3", title).metadata,
    };
    let long = "夜に駆ける".repeat(9);
    gui.app.sonic.stops = vec![stop(&long), stop("怪物"), stop(&long)];
    gui.app.sonic.view = SonicView::Results;
    gui.app.sonic.fetched = true;
    gui.sonic.rcursor = None;
    look.draw("a path", &mut gui);
    for (row, tag) in [(0, Some(t!("gui.sonic.start_tag"))), (1, None), (2, Some(t!("gui.sonic.end_tag")))] {
        let at = row_of(&gui, &Act::SonRow(row));
        gui.ui.pointer = Some(Position { x: at.x + 2, y: at.y });
        look.draw("a path's row under the pointer", &mut gui);
        look.answers(&gui, &Act::SonQueueStop(row), "[+]");
        if let Some((_, _, y)) = tag.and_then(|tag| look.whole(&tag)) {
            look.same("the tag's row", y, row_of(&gui, &Act::SonRow(row)).y);
        }
    }
    assert!(look.faults.is_empty(), "{} faults:\n{}", look.faults.len(), look.faults.join("\n"));
}

/// Each room's words, in Japanese and in Chinese: drawn whole, and pressed
/// on all of themselves.
#[test]
fn a_word_two_cells_a_letter_is_drawn_whole_and_pressed_on_all_of_itself() {
    let Some(code) = crate::setup::tests::in_own_process(&["ja", "zh"]) else { return };
    let mut look = Look::new(code);
    for room in [list_rooms, settings, sheet, playlists, servers, sonic] {
        room(&mut look);
    }
    assert!(look.faults.is_empty(), "{} faults:\n{}", look.faults.len(), look.faults.join("\n"));
}
