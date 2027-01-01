//! The Stats screen: the stats page (`src/admin/stats.rs`, `mstream-player
//! stats`) hosted whole under the GUI's top bar (docs/ux-contracts/
//! stats-screen.md) — the same page, the same keys, on the session the GUI
//! already holds. Its client is built from the App's reach, so a Quick
//! Connect tunnel or a peer's parent serves it as it serves the queue. The
//! page keeps its own surface; the screen hands it the keys and the pointer
//! below the bar, folds in and pumps its worker each frame, and puts its
//! hint on the GUI's footer.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use rust_i18n::t;

use super::{Act, DJ_NAV, Gui, Screen, put};
use crate::admin::stats::{self as page, Page};
use crate::admin::{HostedRoom, Outcome, Screen as Hosted, drive_pointer};
use crate::api::Client;
use crate::kit::dim;
use crate::tui::app::{App, Origin, Reach};

/// The screen's state: the page while a session gives it a server, else
/// the reason there is none.
#[derive(Default)]
pub(crate) struct StatsUi {
    pub page: Option<Page>,
    why: Option<String>,
    /// Whether the last frame drew the screen. The mini player stands in
    /// for every screen and draws none of this one, so a page chosen
    /// under it is not on screen: its clocks, its hover and its clicks
    /// are not the frame's (see [`on_screen`]).
    pub drawn: bool,
    /// The page's first row as the last frame drew it: the row under the
    /// top bar, or the one under a pick's banner while that stands there.
    /// The rows above it are the GUI's (see [`pointer`]).
    top: u16,
    /// A press began on the page: its drag and release are the page's.
    pressed: bool,
    /// The last frame drew the page with egui (the window's panel), and
    /// the pointer was over something egui would act on: the hand.
    #[cfg(feature = "window")]
    egui_hand: bool,
}

/// Open the screen: the page on the session's server — a peer session's
/// parent, where its plays are reported (play-reporting contract, clause
/// 8) — or the one line saying why there is no page.
pub(crate) fn open(gui: &mut Gui) {
    gui.stats.page = None;
    gui.stats.why = None;
    gui.stats.pressed = false;
    if !gui.app.connected {
        gui.stats.why = Some(t!("gui.stats.no_session").to_string());
        return;
    }
    let client = match session_reach(&gui.app).and_then(|reach| reach_client(&reach)) {
        Ok(client) => client,
        Err(why) => {
            gui.stats.why = Some(why);
            return;
        }
    };
    gui.stats.page = Some(page::start(client, gui.app.session.username.clone()).hosted());
}

/// How the session's server is reached for a page of the hub's: the
/// session's origin, or a peer session's parent, which keeps the plays
/// and the admin rooms a peer does not have. `Err` carries the reason in
/// words (a tunnel that is down, say). The Admin tab reaches its rooms
/// and its log the same way.
pub(super) fn session_reach(app: &App) -> Result<Reach, String> {
    let target = match &app.session.peer {
        Some((parent, _)) => Origin { server: parent.clone(), peer: None },
        None => app.origin(),
    };
    app.reach(&target)
}

/// A client for `reach`: its base, its trust, its token and, over a
/// tunnel, the bridge's loopback token. A `Client` is built per page,
/// since each page's worker owns its own.
pub(super) fn reach_client(reach: &Reach) -> Result<Client, String> {
    Client::new_with(&reach.base, reach.self_signed)
        .map(|client| client.with_token(reach.token.clone()).with_local_token(reach.local_token.clone()))
        .map_err(|e| e.to_string())
}

/// Leaving drops the page — and its worker with it.
pub(crate) fn close(gui: &mut Gui) {
    gui.stats.page = None;
    gui.stats.why = None;
    gui.stats.pressed = false;
}

/// The session changed under the screen: the page is the new server's.
pub(crate) fn reopen(gui: &mut Gui) {
    if gui.screen == Screen::Stats {
        open(gui);
    }
}

/// `view` is the Now Playing screen's rect, which keeps the top bar's row
/// for the TUI view's own title; the page wants the rows under the bar.
pub(crate) fn draw(frame: &mut Frame, gui: &mut Gui, view: Rect) {
    gui.stats.drawn = true;
    let view = Rect { y: view.y + 1, height: view.height.saturating_sub(1), ..view };
    gui.stats.top = view.y;
    // In a window of its own the page is drawn by egui over these cells,
    // which stay blank (window/panel.rs), and stays in sight round whatever
    // of the GUI's the cells draw over it; keys still reach it as below.
    #[cfg(feature = "window")]
    {
        gui.stats.egui_hand = false;
        let above = gui.above_the_page();
        if let (Some(panel), Some(page)) = (gui.panel.clone(), gui.stats.page.as_mut()) {
            let grid = frame.area();
            let shown = panel.show(view, grid, &mut |ui| {
                super::window::studio::note_above(ui.ctx(), above);
                page::egui_view::show(ui, page);
            });
            if let Some(shown) = shown {
                gui.stats.egui_hand = shown.hand;
                return;
            }
        }
    }
    match gui.stats.page.as_mut() {
        Some(page) => page::cells::render_hosted(frame, page, view),
        None => {
            let why = gui.stats.why.clone().unwrap_or_default();
            put(frame, view.x + 2, view.y + 1, &why, dim());
        }
    }
}

/// Whether a modal of the page's is up.
pub(super) fn modal_up(gui: &Gui) -> bool {
    gui.stats.page.as_ref().is_some_and(Page::modal_open)
}

/// The screen's keys (contract clause 4). Returns true to quit.
pub(crate) fn handle_key(gui: &mut Gui, key: KeyEvent) -> bool {
    let modal = modal_up(gui);
    if !modal {
        match key.code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('T') => return gui.act(Act::Screen(Screen::Library)),
            // The Admin tab, as from the Library (admin-screen contract,
            // clause 1).
            KeyCode::Char('M') => return gui.act(Act::Screen(Screen::Admin)),
            // The MP3 Player tab (mp3-player-screen contract, entry 2).
            KeyCode::Char('K') => return gui.act(Act::Screen(Screen::Device)),
            KeyCode::Char('0') => return gui.act(Act::Screen(Screen::NowPlaying)),
            KeyCode::Char('V') => return gui.act(Act::VizWindow),
            KeyCode::Char(c @ '1'..='9') => return gui.act(Act::Nav(c as usize - '1' as usize)),
            KeyCode::Char('D') => return gui.act(Act::Nav(DJ_NAV)),
            _ => {}
        }
    }
    let Some(page) = gui.stats.page.as_mut() else {
        if key.code == KeyCode::Esc {
            return gui.act(Act::Screen(Screen::Library));
        }
        return false;
    };
    // The page first: Esc closes its modal or lets go of its row; with
    // nothing left to close the page says Quit, which here is the way back.
    if matches!(page.key(key), Some(Outcome::Quit)) {
        return gui.act(Act::Screen(Screen::Library));
    }
    false
}

/// The footer's line (contract clause 6): the page's own hint, then the
/// way back while nothing on the page is selected or open.
pub(crate) fn tips(gui: &Gui) -> String {
    let back = t!("gui.tips.stats_back").to_string();
    let Some(page) = gui.stats.page.as_ref() else { return back };
    let hint = page::footer_hint(page);
    if page.modal_open() || page.sel.is_some() { hint } else { format!("{hint} · {back}") }
}

/// The pointer on the page's rows, below the top bar and below a pick's
/// banner while one stands under it, on the page's own surface — the hub's
/// own routine, so the two cannot drift apart (contract clause 5) — and
/// the drag and release of a press that began on the page, even on the rows
/// above, where a thumb dragged to the top overshoots: a release the
/// page never saw would leave its held arrow stepping and its thumb
/// following later drags. A GUI modal or the header's server menu owns the
/// pointer while it is open. The page lets go of the pointer then, and
/// where it goes above the page's rows: nothing stays lit there and nothing
/// held steps on. True when the event was the screen's to take, whether or
/// not a page was up to take it.
pub(crate) fn pointer(gui: &mut Gui, mouse: MouseEvent) -> bool {
    if !on_screen(gui) {
        // A button lifted ends a press and a hold the page began — a
        // scrollbar arrow pressed before the window dropped to the mini
        // player keeps stepping in `frame` until it hears the release —
        // whether or not the page is drawn now to take anything else
        // (performance audit #102 follow-up). The event is still the mini
        // player's.
        if matches!(mouse.kind, MouseEventKind::Up(_)) {
            gui.stats.pressed = false;
            if let Some(page) = gui.stats.page.as_mut() {
                page.ui().release();
            }
        }
        return false;
    }
    let held = gui.stats.pressed && matches!(mouse.kind, MouseEventKind::Drag(_) | MouseEventKind::Up(_));
    // A release ends the press wherever it lands, whoever takes it.
    if matches!(mouse.kind, MouseEventKind::Up(_)) {
        gui.stats.pressed = false;
    }
    // Above the page's rows the pointer is the GUI's: the top bar's row, and
    // a pick's banner under it, whose [X] lets the pick go.
    if (mouse.row < gui.stats.top && !held) || gui.modal_open() || gui.servers.drop_open {
        if let Some(page) = gui.stats.page.as_mut() {
            HostedRoom::leave(page);
        }
        return false;
    }
    if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
        gui.stats.pressed = true;
    }
    let Some(page) = gui.stats.page.as_mut() else { return true };
    if matches!(drive_pointer(page, mouse), Some(Outcome::Quit)) {
        gui.act(Act::Screen(Screen::Library));
    }
    true
}

/// The page's worker's answers, before the draw — the hub's order, so an
/// answer is on screen the frame it lands (performance audit #82). True
/// when anything came: a frame to draw.
pub(crate) fn absorb(gui: &mut Gui) -> bool {
    gui.stats.page.as_mut().is_some_and(Page::absorb)
}

/// Whether the screen is chosen AND the last frame drew it — not so under
/// the mini player, which keeps the page, and its worker, for the window
/// to grow back to.
fn on_screen(gui: &Gui) -> bool {
    gui.screen == Screen::Stats && gui.stats.drawn
}

/// Whether the page's last frame is out of date on its clocks alone (the
/// kit's [`crate::kit::Surface::stale`]) — only while it is on screen.
/// A page the mini player stands in for drew no frame to be out of date:
/// its surface said stale for as long as it went undrawn, and the loop
/// redrew the mini player every pass (performance audit #102 follow-up).
pub(crate) fn stale(gui: &mut Gui) -> bool {
    on_screen(gui) && gui.stats.page.as_mut().is_some_and(|page| page.ui().stale())
}

/// Whether the page has a call out with its worker — the GUI's loop waits
/// briskly for the answer while it does (`kit::pace`).
pub(crate) fn awaiting(gui: &Gui) -> bool {
    gui.stats.page.as_ref().is_some_and(Page::awaiting)
}

/// What the page's per-frame duties found.
#[derive(Default)]
pub(crate) struct Duties {
    /// The pointer is over one of the page's clickables: the hand.
    pub over: bool,
    /// A held control stepped: a frame to draw.
    pub stepped: bool,
}

/// The page's own per-frame duties, after the draw: its worker's next
/// call, a held control, the tooltip clock.
pub(crate) fn frame(gui: &mut Gui) -> Duties {
    let shown = on_screen(gui);
    let Some(page) = gui.stats.page.as_mut() else { return Duties::default() };
    page.pump();
    let mut stepped = false;
    if let Some(act) = page.ui().hold_action() {
        page.act(act);
        stepped = true;
    }
    page.ui().dwell_tick();
    #[cfg(feature = "window")]
    let over = page.ui().hovering_clickable() || gui.stats.egui_hand;
    #[cfg(not(feature = "window"))]
    let over = page.ui().hovering_clickable();
    Duties { over: shown && over, stepped }
}
