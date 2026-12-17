//! The Search room drawn by egui in the GUI's own window, a part of the
//! Library's frame, which the chrome hosts (src/gui/middle.rs): Search on the
//! session's own server, wherever its drill stands. A peer's Search stays the
//! cells', and so does this one in the running window until its face is whole
//! (`middle::SEARCH_ON`).
//!
//! The room has no line one and no line two (the Search board). From the top
//! of its first row stand the query's field, the class chips and the line
//! that says where the drill stands, as an album's page says it; under them
//! the rows on view, or what the room says with none: no search yet, one on
//! its way, failed or with nothing found, or no session. Where the pieces
//! stand is here; the pen, the rows and that line's pieces are every browse
//! room's (src/gui/browse/egui_view.rs), the field and the chips the kit's.
//! What the room says is told once for both its faces (src/gui/search.rs).

use egui::{Id, Pos2, Rangef, Ui, pos2};
use rust_i18n::t;

use super::{NoRows, PlaceLine};
use crate::gui::browse::egui_view::{BrowseCx, BrowseShown, Geom, IN, Pen, Rows, WayBack, album_line, aside, geom, runs_from};
use crate::gui::window::studio::{self, FieldStyle, Input, ToggleChips};
use crate::gui::{Act, servers};
use crate::tui::app::SEARCH_CLASSES;

/// How many lines the room has its geometry keep for strips. None stands in
/// Search: under two such lines the rows start 88 points under the room's
/// top, where the field, the chips and the place line have ended and the
/// board has the first of them (Search.dc.html, "from y 120").
pub(crate) const LINES: usize = 2;

/// How far in from the field's left its words start, after its glass
/// (Search.dc.html:60, the kit's search field's).
const BOX_WORDS: f32 = 30.0;
/// The field in the look of the admin rooms' search, its words standing by
/// their capitals as every field's of the Library's do. The whole of the box
/// opens it, and nothing in it lets its words go, so it keeps no room at its
/// right for a control.
const BOX: FieldStyle = FieldStyle { size: 14.0, pad: 10.0, glass: Some((14.0, BOX_WORDS)), end: 0.0, caps: true };
/// Where the chips' middle stands under the room's top, and the place line
/// (Search.dc.html:69, "y 74-94"; :73, its words on 98-114, as tall as the
/// way back on it).
const CHIPS_DOWN: f32 = 52.0;
const PLACE: Rangef = Rangef { min: 64.0, max: 84.0 };

/// What the room's face draws from: the model's own, none of it copied but
/// its words.
pub(crate) struct SearchView<'a> {
    /// The field and the chips, while a session is up; None, and the room is
    /// its name alone, dim.
    pub head: Option<Head<'a>>,
    /// What the line under them says (`search::place_line`).
    pub place: Option<PlaceLine>,
    /// How many steps in the drill stands, which tells one place's way back
    /// from the next's.
    pub depth: usize,
    /// What stands under them.
    pub body: Body<'a>,
}

/// What stands under the place line. Not the browse rooms' own: Search has
/// empty lists they have not, a search that failed and one never asked.
pub(crate) enum Body<'a> {
    /// No session: what every room says then (`servers::disconnected_view`).
    Disconnected(servers::Disconnected),
    /// The rows on view, and what names the place they stand in from pass to
    /// pass (`search::place`): a press on one goes by it.
    Rows(Rows<'a>, u64),
    /// No row to show, and what the room says of that, where it says anything
    /// (`search::no_rows`).
    Nothing(Option<NoRows>),
}

/// The query's field and the class chips.
pub(crate) struct Head<'a> {
    /// What the box holds.
    pub query: &'a str,
    /// The box takes the keys.
    pub live: bool,
    /// What the input method composes, before the caret; nothing under a
    /// modal, which holds the keys.
    pub composition: &'a str,
    /// The classes' names, which of them are on, and the one the keyboard's
    /// hand is on, only while it is up.
    pub classes: [String; SEARCH_CLASSES.len()],
    pub on: [bool; SEARCH_CLASSES.len()],
    pub held: Option<usize>,
}

/// Where the open box's caret stands before a letter, on the middle of the
/// field, in the room laid out by `at`: the room's slot notes the cell under
/// it as the caret's until a pass says where the caret was drawn. The field
/// starts at the top of the room's first row.
pub(crate) fn box_start(at: &Geom) -> Pos2 {
    pos2(at.left + BOX_WORDS, at.top + studio::FIELD_H / 2.0)
}

/// The room on `ui`, a child over its part of the window, clipped to it, on
/// the ground the part was laid on (`chrome::part_ui`): the field, the chips
/// and the place line while a session is up, else the room's name alone; and
/// under them the rows on view, or what the room says with none.
pub(crate) fn show(ui: &Ui, view: &SearchView, cx: &BrowseCx) -> BrowseShown {
    let mut pen = Pen { ui, cx, at: geom(cx.cells, cx.part, LINES), out: BrowseShown::default() };
    match &view.head {
        Some(head) => {
            field(&mut pen, head);
            chips(&mut pen, head);
        }
        None => pen.alone(&t!("gui.nav.search")),
    }
    if let Some(place) = &view.place {
        self::place(&mut pen, place, view.depth);
    }
    match &view.body {
        Body::Disconnected(state) => pen.disconnected(state),
        Body::Rows(rows, place) => pen.rows(rows, place),
        Body::Nothing(None) => {}
        Body::Nothing(Some(NoRows::Waiting(words))) => pen.searching(words),
        Body::Nothing(Some(NoRows::Failed(words))) => pen.failed(words),
        Body::Nothing(Some(NoRows::Empty(words))) => pen.empty(words),
    }
    pen.out
}

/// The query's field, from the room's left to 8 in from its right whatever
/// the window's width, the whole of it one press that opens it as `/` does.
/// At rest: the strong edge, its words cut with an ellipsis or, with none,
/// the placeholder dim; under the pointer the dim edge and its tooltip. While
/// it takes the keys: the accent's edge, wherever the pointer is, the words
/// windowed to the steady caret with what the input method composes
/// underlined before it, no placeholder, and no tooltip over the words being
/// typed; its press, which changes nothing then, is the room's still, and
/// shows no hand. Its caret's foot goes to the host, where the input method
/// floats.
fn field(pen: &mut Pen, head: &Head) {
    let (ui, at, pal) = (pen.ui, pen.at, pen.cx.pal);
    let rect = egui::Rect::from_min_max(pos2(at.left, at.top), pos2(at.right - IN, at.top + studio::FIELD_H));
    let id = Id::new("library-search-box");
    let response = pen.control(rect, id, Act::EditQuery);
    let value = studio::one_line(head.query);
    let input = Input::new(&value, value.chars().count());
    if head.live {
        pen.out.caret = studio::field_look(ui, id, rect, &input.focused(true, head.composition), &BOX, false, pal);
        return;
    }
    let hot = pen.cx.gate.hot(response.as_ref());
    studio::field_look(ui, id, rect, &input.placeholder(&t!("gui.search.placeholder")), &BOX, hot, pal);
    if let Some(response) = response.filter(|_| hot) {
        pen.tip(&response, &t!("gui.search.edit_tip"));
    }
}

/// The class chips on one line under the field, from the room's left, the
/// kit's ([`ToggleChips`]): they say which classes the menu shows, and a press
/// on one switches it. They stand, and work, inside a class too.
fn chips(pen: &mut Pen, head: &Head) {
    let at = pen.at;
    let chips = ToggleChips { labels: &head.classes, on: &head.on, held: head.held, room: at.right - IN - at.left };
    let from = pos2(at.left, at.top + CHIPS_DOWN);
    let shown = chips.show(pen.ui, pen.cx.gate, Id::new("library-search-chips"), from, pen.cx.pal);
    pen.targets(shown, Act::Chip);
}

/// Where the drill stands, under the chips: at the menu how much the search
/// found, alone at the left; inside, what an album's page says on its line one
/// ([`album_line`]), the small pointer always after the way back. The way back
/// stands on one spot at every step of the drill, so egui keeps it by the
/// step: under one name, a press aimed at one place's was heard by the next
/// one's, two steps out for one press.
fn place(pen: &mut Pen, place: &PlaceLine, depth: usize) {
    let on = Rangef::new(pen.at.top + PLACE.min, pen.at.top + PLACE.max);
    match place {
        PlaceLine::Menu(found) => runs_from(pen, on, pen.at.left, &aside(pen, found)),
        PlaceLine::Inside(head) => {
            let id = Id::new("library-search-back").with(depth);
            album_line(pen, &WayBack { on, id, act: Act::SearchBack, word: &head.back, stepped: true }, head);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
