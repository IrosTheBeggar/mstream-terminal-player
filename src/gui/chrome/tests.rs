//! The chrome's hosting, headless: the faces forced on (no window, so no
//! pass runs in the frame and the registry's reading is what is tested),
//! and the pass's body run in a context of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::*;
use crate::api::types::{Album, AlbumCredit, DirListing, FileEntry, FileMetadata, GenreSource, JobMark, MoodFilter, PluginJob, Track, TrackMetadata};
use crate::config::{Config, ServerEntry};
use crate::gui::browse::egui_view::{Geom, HeadSpot, Places, Rows};
use crate::gui::keep_doors::tests as keeping;
use crate::gui::middle::tests::{FRAME, LAYERS_CELLS, LISTS, artists, files_view, frame_gui, genres, land, list_gui, listed, openers_gui, relaxed, songs};
use crate::gui::moods::MoodAct;
use crate::gui::search::tests as searches;
use crate::gui::window::panel::Cells;
use crate::gui::{
    ALBUMS_NAV, ARTISTS_NAV, FILES_NAV, GENRES_NAV, LAST_PLAYED_NAV, List, NAV as ROOMS, RATED_NAV, RECENT_NAV, RowVerb, SEARCH_NAV, SETTINGS_NAV,
    SONIC_NAV, Screen, demo_now, moods, render, ytdl_here,
};
use crate::tui::app::{App, Capture, Effect, Entry, Focus, SearchPhase, SonicSide, Tab};
use crate::tui::worker::{ApiCmd, Event as News, LibraryData, LibraryNode};

/// Every part but the Library's frame and its room, whose own tests take
/// them all (`middle::tests::FRAME`), and the scrim and the modal layer,
/// which slice 1's tests here leave out.
const EVERY: Faces =
    Faces { strip: true, bar: true, quick: true, middle: false, room: false, scrim: false, layers: false };

/// The demo seat playing, the faces forced on.
fn forced_gui() -> Gui {
    let mut gui = Gui::new(Config::default(), false, App::new(None, None, None));
    gui.demo = Some(demo_now());
    gui.chrome.forced = Some(EVERY);
    gui
}

/// One frame at `w`×`h`, its rows.
fn draw_at(gui: &mut Gui, w: u16, h: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| render(frame, gui)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect::<String>()).collect()
}

fn draw(gui: &mut Gui) -> Vec<String> {
    draw_at(gui, 100, 30)
}

fn grid() -> Rect {
    Rect::new(0, 0, 100, 30)
}

fn row0() -> Rect {
    Rect { x: 0, y: 0, width: 100, height: 1 }
}

/// The shell's own note, which rides the bar's bottom row.
const NOTE: &str = "Queue saved";

/// Where egui draws the strip and the bar, the cells leave their rows
/// blank and register nothing on row 0; the bar is still registered, every
/// act at its layout's box; row 0 is the chrome's to take whole; and the
/// card's words and the note are egui's, the note handed to the bar's face
/// in its tone.
#[test]
fn where_egui_draws_the_chrome_the_cells_leave_its_rows_and_keep_the_bars_acts() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    gui.note = Some((NOTE.into(), false));
    let rows = draw(&mut gui);
    let layout = gui.chrome.bar.as_ref().expect("the bar's mark").layout.clone();
    assert!(rows[0].trim().is_empty(), "row 0 is egui's: {:?}", rows[0]);
    for y in layout.rect.top()..layout.rect.bottom() {
        assert!(rows[usize::from(y)].trim().is_empty(), "the bar's row {y} is egui's: {:?}", rows[usize::from(y)]);
    }
    for x in 0..100 {
        assert_eq!(gui.ui.hit(Position { x, y: 0 }), None, "nothing of the cells on row 0 at {x}");
    }
    for (rect, act) in &layout.group {
        assert_eq!(gui.ui.hit(Position { x: rect.x + 1, y: rect.y + 1 }), Some(act.clone()));
    }
    assert_eq!(gui.ui.hit(Position { x: layout.dj.word.x + 2, y: layout.dj.word.y + 1 }), Some(Act::AutoDj));
    assert_eq!(gui.ui.hit_context(Position { x: layout.card.rect.x + 1, y: layout.card.rect.y }), Some(Act::NowMore), "the card's right press, the demo seat's too");
    assert_eq!(gui.chrome.claims, Claims { live: vec![row0()], context: Vec::new(), popup: false });
    assert!(!rows.iter().any(|row| row.contains("Cassini") || row.contains(NOTE)), "no cells words of the card's nor the note's:\n{}", rows.join("\n"));
    let now = gui.bar_now();
    let views = views(&gui, grid(), now.as_ref(), live(&gui, grid()), None, holes(&gui, grid()));
    let note = views.bar.as_ref().and_then(|(view, _)| view.note.clone());
    assert_eq!(note, Some((NOTE.to_string(), bar::NoteTone::Dim)), "the bar's face draws the note");
}

/// The cells chrome stays wherever egui does not draw it: no faces, no
/// claims, the strip and the bar in cells as ever, the note among them.
#[test]
fn without_the_faces_the_cells_draw_the_chrome_as_ever() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    gui.chrome.forced = Some(Faces::default());
    gui.note = Some((NOTE.into(), false));
    let rows = draw(&mut gui);
    assert!(rows[0].contains(" Library ") && rows[0].contains("[+]"), "{:?}", rows[0]);
    assert!(rows.iter().any(|row| row.contains("Cassini IV")), "the card in cells");
    let note = bar::note_rect(grid(), gui.footer());
    assert!(rows[usize::from(note.y)].contains(NOTE), "the note on the bar's bottom row: {:?}", rows[usize::from(note.y)]);
    assert_eq!(gui.chrome.claims, Claims::default());
    assert!(gui.chrome.bar.is_none() && gui.chrome.strip.is_none());
}

/// Row 0 is the chrome's but during an MP3 write; under the add-server
/// form's guard and the track sheet's backdrop it is theirs; where a layer
/// dropped the registries after the strip's slot, nothing of the strip's
/// stands, and nothing panics on a stale count.
#[test]
fn the_strip_is_live_where_the_cells_registry_leaves_it() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).strip, [row0()]);
    assert_eq!(live_with(&gui, grid(), true), Live::default(), "a write holds every press");

    gui.act(Act::SrvAdd);
    draw(&mut gui);
    assert_eq!(live(&gui, grid()), Live::default(), "the form's guard is over row 0");
    gui.act(Act::FormCancel);
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).strip, [row0()]);

    gui.app.now_playing = Some(crate::api::types::Track { filepath: "a.mp3".into(), metadata: Default::default() });
    gui.act(Act::NowMore);
    assert!(crate::gui::actions::modal_open(&gui), "the sheet");
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).strip, Vec::<Rect>::new(), "the sheet's backdrop is over row 0");
    assert_eq!(bar_hot(&gui, &gui.chrome.claims), None);
    gui.act(Act::SheetClose);
    draw(&mut gui);
    let play = gui.chrome.bar.as_ref().unwrap().layout.group[2].0;
    gui.ui.pointer = Some(Position { x: play.x + 1, y: play.y + 1 });
    draw(&mut gui);
    assert!(bar_hot(&gui, &Claims::default()).is_some(), "the bar lit");

    // A layer that drops the registries, then lays its guard.
    gui.ui.clear_registries();
    gui.ui.click(Rect::new(30, 10, 10, 2), Act::Guard);
    assert_eq!(live(&gui, grid()), Live::default(), "the strip's clicks would be gone with the drop");
    assert_eq!(bar_hot(&gui, &Claims::default()), None, "nor does anything of the bar light");
}

/// The server menu and quick config hold the whole grid while up, but
/// what the cells stack over them: the quit's gate's box over the open
/// menu takes its own presses. A sheet the bar card's right press opens
/// over the menu closes the menu as it opens (D-S3-37), so the popup's
/// claim goes with it and the sheet's backdrop takes every press; the menu
/// does not come back as the sheet closes.
#[test]
fn a_popup_holds_the_grid_less_what_the_cells_stack_over_it() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    gui.servers.drop_open = true;
    draw(&mut gui);
    let held = live(&gui, grid());
    assert_eq!(held.popup, [grid()], "the menu up: the whole grid");
    assert!(claims(&held).popup);
    assert_eq!(gui.chrome.claims.live.len(), 2, "row 0's and the grid");

    gui.device.quit_gate = true;
    draw(&mut gui);
    let over: Vec<Rect> = gui.ui.clicks_since(gui.chrome.menu.expect("the menu's slot")).iter().map(|(rect, _)| *rect).collect();
    assert!(!over.is_empty(), "the gate's box, stacked over the menu");
    let held = live(&gui, grid());
    assert!(claims(&held).popup, "the menu holds the grid still");
    for at in grid().positions() {
        let theirs = over.iter().any(|rect| rect.contains(at));
        assert_eq!(held.popup.iter().any(|rect| rect.contains(at)), !theirs, "{at:?}");
    }
    gui.device.quit_gate = false;

    gui.app.now_playing = Some(crate::api::types::Track { filepath: "a.mp3".into(), metadata: Default::default() });
    gui.act(Act::NowMore);
    assert!(!gui.servers.drop_open, "the sheet's opening closed the menu");
    draw(&mut gui);
    let held = live(&gui, grid());
    assert!(held.popup.is_empty() && !claims(&held).popup, "no popup's claim beside the sheet: {held:?}");
    assert!(held.strip.is_empty(), "the sheet's backdrop over row 0 too");
    gui.act(Act::SheetClose);
    draw(&mut gui);
    assert!(!gui.servers.drop_open && live(&gui, grid()).popup.is_empty(), "the menu stays shut as the sheet closes");

    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
    assert!(gui.dj.quick.is_some());
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).popup, [grid()], "quick config up: the whole grid");
    gui.act(Act::Screen(Screen::Stats));
    draw(&mut gui);
    assert!(gui.dj.quick.is_none(), "put down on a screen with no bar");
    assert!(live(&gui, grid()).popup.is_empty());
}

/// The bar lights the control under the pointer, as the cells registered
/// it; nothing under a modal's guard over it, under a popup, or where a
/// modal stashed the pointer for the screen.
#[test]
fn the_bar_lights_only_what_a_press_would_work() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    draw(&mut gui);
    let play = gui.chrome.bar.as_ref().unwrap().layout.group[2].0;
    gui.ui.pointer = Some(Position { x: play.x + 1, y: play.y + 1 });
    draw(&mut gui);
    assert_eq!(gui.chrome.hot, Some((play, Act::PlayPause)));
    let cell = gui.chrome.bar.as_ref().unwrap().layout.volume.cells[4];
    gui.ui.pointer = Some(Position { x: cell.x, y: cell.y });
    draw(&mut gui);
    assert_eq!(gui.chrome.hot, Some((cell, Act::VolSet(4))));

    gui.ui.pointer = Some(Position { x: play.x + 1, y: play.y + 1 });
    gui.act(Act::SrvAdd);
    draw(&mut gui);
    assert_eq!(gui.chrome.hot, None, "under the form's guard");
    gui.act(Act::FormCancel);
    gui.servers.drop_open = true;
    draw(&mut gui);
    assert_eq!(gui.chrome.hot, None, "under the open menu");
    gui.servers.drop_open = false;
    gui.app.now_playing = Some(crate::api::types::Track { filepath: "a.mp3".into(), metadata: Default::default() });
    gui.act(Act::NowMore);
    draw(&mut gui);
    assert!(!gui.chrome.bar.as_ref().unwrap().pointer, "the sheet stashes the pointer for the screen");
    assert_eq!(gui.chrome.hot, None);
}

/// Once the pointer has left the window the bar lights nothing, as the strip
/// and the Library's frame beside it go unlit when egui hears it go: resting
/// on play, play lights; after the panel heard the leave it does not, though
/// the cells keep their pointer on it (the terminal's rule, which never hears
/// a leave). The bar lit from that pointer alone, so the control it last
/// rested on stayed lit after the pointer dropped off the window.
#[test]
fn once_the_pointer_has_left_the_window_nothing_of_the_bar_lights() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    draw(&mut gui);
    let play = gui.chrome.bar.as_ref().unwrap().layout.group[2].0;
    let on = Position { x: play.x + 1, y: play.y + 1 };
    gui.ui.pointer = Some(on);
    draw(&mut gui);
    assert_eq!(gui.chrome.hot, Some((play, Act::PlayPause)), "resting on play, it lights");
    gui.panel = Some(std::sync::Arc::new(crate::gui::window::panel::Panel::after_a_leave()));
    draw(&mut gui);
    assert_eq!(gui.ui.pointer, Some(on), "the cells keep their pointer");
    assert_eq!(gui.chrome.hot, None, "the pointer gone, play does not light");
}

/// Each part is cut round the overlays the cells registered after its
/// slot, and paint in no part round every overlay: a layer the cells draw
/// under the menu cuts nothing of it, one drawn over it does.
#[test]
fn a_part_is_cut_round_only_what_the_cells_stack_over_it() {
    let mut gui = forced_gui();
    let (under, over) = (Rect::new(60, 2, 20, 6), Rect::new(10, 10, 40, 8));
    gui.ui.begin_frame();
    strip_mark(&mut gui);
    gui.ui.overlay(under);
    gui.servers.drop_open = true;
    menu_mark(&mut gui);
    gui.ui.overlay(over);
    let holes = holes(&gui, grid());
    assert_eq!(holes.menu, [over], "the layer under the menu cuts none of it");
    assert_eq!(holes.strip, [under, over], "the strip is under both");
    assert_eq!(holes.every, [under, over]);
    assert!(holes.bar.is_empty() && holes.quick.is_empty(), "no marks, nothing to cut");
}

/// The frame's duties run each press the chrome took, in order, through
/// the cells' preamble then its act: a press that pressed nothing runs the
/// preamble alone, which gives the keys back from the queue; a press on a
/// tab does so too and opens its screen. Once: the presses are gone after.
#[test]
fn the_frames_duties_run_the_chromes_presses_once_preamble_first() {
    let mut gui = forced_gui();
    draw(&mut gui);
    let hold = |gui: &mut Gui| {
        gui.app.focus = Focus::Queue;
        gui.queue_view.held = true;
    };
    hold(&mut gui);
    gui.chrome.presses = vec![(Position { x: 10, y: 0 }, None)];
    gui.hot = false;
    assert!(after_draw(&mut gui));
    assert_eq!(gui.screen, Screen::Library, "a press on nothing acts nothing");
    assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Browser, false), "its preamble gives the keys back from the queue");
    assert!(gui.hot, "the next frame comes briskly");

    hold(&mut gui);
    gui.chrome.presses = vec![(Position { x: 99, y: 0 }, None), (Position { x: 10, y: 0 }, Some(Act::Screen(Screen::Stats)))];
    assert!(after_draw(&mut gui));
    assert_eq!(gui.screen, Screen::Stats);
    assert_eq!((gui.app.focus, gui.queue_view.held), (Focus::Browser, false), "the keys back from the queue");
    assert!(gui.chrome.presses.is_empty());
    assert!(!after_draw(&mut gui), "nothing more");
}

/// The pass's body, run in a context of its own: a press on the Stats
/// tab reports its act once, though egui runs the pass again, and at its
/// cell; every part reports where it stands. The tab stands where the
/// strip's face measures it, in the face in use, not in the cells' slots.
#[test]
fn the_pass_reports_a_press_once_with_its_act_and_its_parts() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    draw(&mut gui);
    let ctx = egui::Context::default();
    crate::gui::window::panel::fonts_for_titles(&ctx);
    let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0)), grid: grid(), ppp: 1.0 };
    let now = gui.bar_now();
    // One pass, its runs' presses added up, the screen's facts its last
    // run's, as the host keeps them.
    let pass = |events: Vec<egui::Event>, again: bool| -> (Out, usize) {
        let input = egui::RawInput { screen_rect: Some(cells.points), events, ..Default::default() };
        let live = live(&gui, grid());
        let views = views(&gui, grid(), now.as_ref(), live, None, holes(&gui, grid()));
        let mut runs = 0;
        let mut out = Out::default();
        let mut output = ctx.run_ui(input, |ui| {
            let mut run = Out::default();
            super::draw(ui, cells, &views, &mut run);
            out.presses.extend(run.presses);
            out.parts = run.parts;
            out.spots = run.spots;
            runs += 1;
            if again && runs == 1 {
                ui.ctx().request_discard("a second run");
            }
        });
        output.textures_delta.clear();
        (out, runs)
    };
    let (laid, _) = pass(Vec::new(), false);
    let at = laid.spots.iter().find(|(_, act)| *act == Act::Screen(Screen::Stats)).expect("the Stats tab").0.center();
    assert!(pass(vec![egui::Event::PointerMoved(at)], false).0.presses.is_empty());
    assert!(pass(Vec::new(), false).0.presses.is_empty());
    let press = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::default() };
    let (out, runs) = pass(vec![press], true);
    assert_eq!(runs, 2, "egui ran the pass again");
    assert_eq!(out.presses.len(), 1, "once: {:?}", out.presses);
    assert_eq!(out.presses[0].1, Some(Act::Screen(Screen::Stats)));
    assert_eq!(cells.under(out.presses[0].0), cells.under(at));
    let strip = cells.rect(row0());
    assert!(out.parts.iter().any(|part| part.rect == strip), "the strip's part");
    let layout = gui.chrome.bar.as_ref().unwrap().layout.clone();
    assert!(out.parts.iter().any(|part| part.rect == cells.rect(layout.rect)), "the bar's");
    assert!(out.spots.iter().any(|(_, act)| *act == Act::Screen(Screen::Stats)));
}

/// The pass's parts stand in the cells' own footprint at the window's
/// opening size, at the floor with the tips row and without it, and wide:
/// the strip in row 0, the bar in its five rows from `bar::top`, the tips
/// row under it left to the cells. The popups are not held to either: the
/// menu hangs from the strip's foot, and quick config rises over the room
/// from the bar's top.
#[test]
fn the_parts_stand_in_the_cells_footprint_and_the_popups_hang_outside_it() {
    let _en = crate::setup::tests::in_locale("en");
    for (w, h, hints) in [(100, 30, false), (100, 24, true), (100, 24, false), (160, 50, false)] {
        let mut gui = forced_gui();
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        let grid = Rect::new(0, 0, w, h);
        let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(f32::from(w) * 8.0, f32::from(h) * 16.0)), grid, ppp: 1.0 };
        let ctx = egui::Context::default();
        crate::gui::window::panel::fonts_for_titles(&ctx);
        let parts = |gui: &mut Gui| -> Vec<Part> {
            draw_at(gui, w, h);
            let now = gui.bar_now();
            let views = views(gui, grid, now.as_ref(), live(gui, grid), None, holes(gui, grid));
            let mut out = Out::default();
            let input = egui::RawInput { screen_rect: Some(cells.points), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| super::draw(ui, cells, &views, &mut out));
            output.textures_delta.clear();
            out.parts
        };
        let at_rest = parts(&mut gui);
        let strip = cells.rect(Rect { x: 0, y: 0, width: w, height: 1 });
        let bar_cells = Rect { x: 0, y: bar::top(grid, hints), width: w, height: bar::BAR_ROWS };
        let bar = cells.rect(bar_cells);
        assert_eq!(gui.chrome.bar.as_ref().map(|mark| mark.layout.rect), Some(bar_cells), "{w}×{h}: the bar's rows as the cells lay them");
        assert_eq!(bar_cells.bottom(), h - u16::from(hints), "{w}×{h}: the tips row under the bar stays the cells'");
        let rects: Vec<egui::Rect> = at_rest.iter().map(|part| part.rect).collect();
        assert_eq!(rects, [strip, bar], "{w}×{h}: the strip in row 0, the bar in its rows, nothing else at rest");

        gui.servers.drop_open = true;
        let menu = parts(&mut gui).into_iter().map(|part| part.rect).find(|rect| *rect != strip && *rect != bar).expect("the menu's part");
        assert!(menu.max.y > strip.max.y && !strip.contains_rect(menu) && !bar.contains_rect(menu), "{w}×{h}: the menu hangs below the strip: {menu:?}");
        gui.servers.drop_open = false;
        gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        let quick = parts(&mut gui).into_iter().map(|part| part.rect).find(|rect| *rect != strip && *rect != bar).expect("quick config's part");
        assert!(quick.min.y < bar.min.y && !bar.contains_rect(quick), "{w}×{h}: quick config rises over the room: {quick:?}");
    }
}

/// The hand over a popup's catcher, as over the cells' (a press there puts
/// the popup away): off the menu while it is up, off quick config while it
/// is, and none on quick config's frame off its rows, the cells' Guard.
#[test]
fn the_hand_shows_over_a_popups_catcher_as_over_the_cells() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0)), grid: grid(), ppp: 1.0 };
    let ctx = egui::Context::default();
    crate::gui::window::panel::fonts_for_titles(&ctx);
    // The pointer brought to `cell`, then passes enough for egui to hover
    // what it laid out in the pass before (an area's first is unseen).
    let cursor_at = |gui: &mut Gui, cell: Position| -> egui::CursorIcon {
        draw(gui);
        let now = gui.bar_now();
        let views = views(gui, grid(), now.as_ref(), live(gui, grid()), None, holes(gui, grid()));
        let at = cells.rect(Rect { x: cell.x, y: cell.y, width: 1, height: 1 }).center();
        let mut icon = egui::CursorIcon::Default;
        for events in [vec![egui::Event::PointerMoved(at)], Vec::new(), Vec::new()] {
            let input = egui::RawInput { screen_rect: Some(cells.points), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| super::draw(ui, cells, &views, &mut Out::default()));
            output.textures_delta.clear();
            icon = output.platform_output.cursor_icon;
        }
        icon
    };
    gui.servers.drop_open = true;
    assert_eq!(cursor_at(&mut gui, Position { x: 10, y: 10 }), egui::CursorIcon::PointingHand, "off the menu: its catcher");
    gui.servers.drop_open = false;
    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
    draw(&mut gui);
    let frame = quick::view(&gui, grid()).expect("quick config up").rect;
    assert_eq!(cursor_at(&mut gui, Position { x: 90, y: 3 }), egui::CursorIcon::PointingHand, "off quick config: its catcher");
    assert_eq!(cursor_at(&mut gui, Position { x: frame.x, y: frame.y }), egui::CursorIcon::Default, "on its frame off its rows: the Guard's");
}

/// A frame drawn as the mini player runs no pass and claims nothing: the
/// open menu's claims of the frame before go with it, so the hand over the
/// mini player's own controls is the cells' and the script's dumps name
/// what the cells registered.
#[test]
fn a_frame_drawn_as_the_mini_player_claims_nothing() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    gui.servers.drop_open = true;
    draw(&mut gui);
    let at = Position { x: 50, y: 10 };
    gui.ui.pointer = Some(at);
    assert!(gui.chrome.claims.popup && gui.chrome.claims.holds(at), "the menu holds the grid");
    assert!(!hand(&gui, true), "the cells' hand gives way to the chrome's on the menu's cells");
    assert_eq!(hit_debug(&gui, at), Some(None), "and the chrome answers the dumps there");
    draw_at(&mut gui, 90, 20);
    assert_eq!(gui.chrome.claims, Claims::default(), "the mini player: nothing claimed");
    assert!(hand(&gui, true), "the cells' hand is the cells'");
    assert_eq!(hit_debug(&gui, at), None, "the cells answer the dumps");
}

/// The chrome's pass at rest paints what its last pass painted, mesh for
/// mesh, so the window presents nothing for it (`Paint::land`): the loop's
/// redraw once a second, and every frame a screen that draws every pass
/// draws, ran a pass like it and presented it. Once the seek line has moved
/// a second of the demo seat's track, the pass paints anew.
#[test]
fn a_chrome_pass_at_rest_paints_what_the_last_one_painted() {
    use crate::gui::window::panel::same_shapes;
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = forced_gui();
    draw(&mut gui);
    let stage = Stage::new();
    let paint = |gui: &Gui| {
        let (_, out) = stage.shot(gui, Vec::new(), false);
        stage.ctx.tessellate(out.shapes, out.pixels_per_point)
    };
    // The first passes lay egui's areas out unseen.
    let _ = (paint(&gui), paint(&gui));
    let last = paint(&gui);
    assert!(!last.is_empty(), "the strip and the bar paint");
    let again = paint(&gui);
    assert!(same_shapes(&again, &last), "at rest: the same meshes in the same clips");
    gui.demo.as_mut().expect("the demo seat").elapsed += 1.0;
    draw(&mut gui);
    assert!(!same_shapes(&paint(&gui), &again), "the seek line moved a second of 302");
}

/// Nothing panics at the floor with the tips row under the bar, nor wide,
/// popups up and every face forced, the pass run in a context of its own.
#[test]
fn every_face_draws_at_the_floor_and_wide() {
    let _en = crate::setup::tests::in_locale("en");
    for (w, h, hints) in [(100, 24, true), (100, 30, false), (160, 50, false), (100, 24, false)] {
        let mut gui = forced_gui();
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        gui.app.session.server = "http://attic.local:3000".into();
        gui.app.session.server_id = "http://attic.local:3000".into();
        for url in ["http://attic.local:3000", "http://office.local:3000"] {
            gui.config.servers.push(ServerEntry { url: url.into(), ..Default::default() });
        }
        gui.servers.drop_open = true;
        draw_at(&mut gui, w, h);
        let grid = Rect::new(0, 0, w, h);
        let ctx = egui::Context::default();
        crate::gui::window::panel::fonts_for_titles(&ctx);
        let cells = Cells { points: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(f32::from(w) * 8.0, f32::from(h) * 16.0)), grid, ppp: 2.0 };
        let now = gui.bar_now();
        for popup in [true, false] {
            gui.servers.drop_open = popup;
            if !popup {
                gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
            }
            draw_at(&mut gui, w, h);
            let views = views(&gui, grid, now.as_ref(), live(&gui, grid), gui.chrome.hot.clone(), holes(&gui, grid));
            assert!(popup == views.menu.is_some() && popup != views.quick.is_some(), "{w}×{h}: the popup's view");
            for _ in 0..2 {
                let input = egui::RawInput { screen_rect: Some(cells.points), ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| super::draw(ui, cells, &views, &mut Out::default()));
                output.textures_delta.clear();
            }
        }
    }
}

// ── The Library's frame, a part of the chrome ───────────────────────────────

/// The frame's parts at 100×30 with the queue open: the nav's columns, Files'
/// room's and the queue panel's, from row 1 to the bar.
const NAV: Rect = Rect { x: 0, y: 1, width: 17, height: 24 };
const ROOM: Rect = Rect { x: 17, y: 1, width: 47, height: 24 };
const QUEUE: Rect = Rect { x: 66, y: 1, width: 34, height: 24 };

/// What a pass heard: its presses and its right presses, each where it came
/// down with the act it works, and what a held press did.
type Heard = (Vec<(egui::Pos2, Option<Act>)>, Vec<(egui::Pos2, Option<Act>)>, Vec<Act>);

/// The chrome's pass, run headless over the window a Gui was drawn for: a
/// context of its own with the chrome's faces, 8 by 16 points a cell, and a
/// clock that each pass puts on by a tenth of a second.
struct Stage {
    ctx: egui::Context,
    cells: Cells,
    clock: std::cell::Cell<f64>,
}

impl Stage {
    fn new() -> Stage {
        Stage::sized(100, 30, 1.0)
    }

    /// [`Stage::new`] over a window of `w` by `h` cells, `ppp` pixels a point.
    fn sized(w: u16, h: u16, ppp: f32) -> Stage {
        let ctx = egui::Context::default();
        crate::gui::window::panel::fonts_for_titles(&ctx);
        let points = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(f32::from(w) * 8.0, f32::from(h) * 16.0));
        Stage { ctx, cells: Cells { points, grid: Rect::new(0, 0, w, h), ppp }, clock: Default::default() }
    }

    /// One pass over `gui` as its last frame left it, hearing `events`: what
    /// it gave.
    fn pass(&self, gui: &Gui, events: Vec<egui::Event>) -> Out {
        self.pass_again(gui, events, false)
    }

    /// [`Stage::pass`], which egui runs twice if `again`, both runs drawn into
    /// the one report as the host draws them.
    fn pass_again(&self, gui: &Gui, events: Vec<egui::Event>, again: bool) -> Out {
        self.shot(gui, events, again).0
    }

    /// [`Stage::pass_again`], and what egui drew.
    fn shot(&self, gui: &Gui, events: Vec<egui::Event>, again: bool) -> (Out, egui::FullOutput) {
        let grid = self.cells.grid;
        let live = live(gui, grid);
        let now = gui.bar_now();
        let views = views(gui, grid, now.as_ref(), live, gui.chrome.hot.clone(), holes(gui, grid));
        self.clock.set(self.clock.get() + 0.1);
        let mut input = egui::RawInput { screen_rect: Some(self.cells.points), time: Some(self.clock.get()), events, ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.cells.ppp);
        let (mut out, mut runs) = (Out::default(), 0);
        let mut output = self.ctx.run_ui(input, |ui| {
            super::draw(ui, self.cells, &views, &mut out);
            runs += 1;
            if again && runs == 1 {
                ui.ctx().request_discard("a second run");
            }
        });
        output.textures_delta.clear();
        assert_eq!(runs, 1 + usize::from(again), "egui's runs of the pass");
        (out, output)
    }

    /// A turn of the window's loop: the frame drawn, its pass, which hears
    /// `events`, and the duties for what it took. What the pass heard: the
    /// presses, the right presses and what a held press did.
    fn turn(&self, gui: &mut Gui, events: Vec<egui::Event>) -> Heard {
        draw_at(gui, self.cells.grid.width, self.cells.grid.height);
        let out = self.pass(gui, events);
        let heard = (out.presses.clone(), out.contexts.clone(), out.plain.clone());
        note_pass(gui, self.cells, out);
        after_draw(gui);
        heard
    }

    /// The pointer brought to `at`, a press of `of` there and its release, a
    /// turn of the loop each: the press's turn.
    fn press(&self, gui: &mut Gui, at: egui::Pos2, of: egui::PointerButton) -> Heard {
        for _ in 0..2 {
            self.turn(gui, vec![egui::Event::PointerMoved(at)]);
        }
        let heard = self.turn(gui, vec![button(at, of, true)]);
        self.turn(gui, vec![button(at, of, false)]);
        heard
    }

    /// The middle of the cell at (`x`, `y`).
    fn at(&self, x: u16, y: u16) -> egui::Pos2 {
        self.cells.rect(Rect { x, y, width: 1, height: 1 }).center()
    }

    /// The part of the pass over `rect`'s cells.
    fn part(&self, out: &Out, rect: Rect) -> Part {
        let rect = self.cells.rect(rect);
        out.parts.iter().find(|part| part.rect == rect).unwrap_or_else(|| panic!("a part on {rect:?}: {:?}", out.parts)).clone()
    }
}

/// A server whose albums can be filtered by mood, its wall up.
fn mood_wall_gui() -> Gui {
    let mut gui = frame_gui(3);
    gui.app.capabilities.mood_filters = true;
    gui.act(Act::Nav(ALBUMS_NAV));
    let effects = gui.app.apply_event(News::Library {
        generation: gui.app.session_gen(),
        node: LibraryNode::Albums(MoodFilter::NONE),
        dest: Tab::Library,
        data: LibraryData::Albums(Vec::new()),
    });
    gui.pend(effects);
    gui
}

/// What the chrome claims of the pointer and cuts out of its parts, as it
/// computed both while the Library's frame was no part of it.
fn before_the_frame(gui: &Gui, grid: Rect) -> (Live, Claims, Holes) {
    let after = |mark: Mark| gui.ui.clicks_since(mark).iter().map(|(rect, _)| *rect).collect::<Vec<Rect>>();
    let faces = gui.faces;
    let mut live = Live::default();
    if let Some((mark, _)) = gui.chrome.strip.filter(|(mark, _)| faces.strip && gui.ui.kept(*mark)) {
        live.strip = cut(Rect { height: 1, ..grid }, &after(mark));
    }
    let popups = [
        (faces.strip && gui.servers.drop_open, gui.chrome.menu),
        (faces.quick && gui.dj.quick.is_some(), gui.chrome.quick),
    ];
    for (up, mark) in popups {
        if let Some(mark) = mark.filter(|mark| up && gui.ui.kept(*mark)) {
            live.popup.extend(cut(grid, &after(mark)));
        }
    }
    let claims = Claims { live: live.strip.iter().chain(&live.popup).copied().collect(), context: Vec::new(), popup: !live.popup.is_empty() };
    let since = |mark: Option<Mark>| mark.map(|mark| gui.ui.overlays_since(mark).to_vec()).unwrap_or_default();
    let holes = Holes {
        strip: since(gui.chrome.strip.map(|(mark, _)| mark)),
        bar: since(gui.chrome.bar.as_ref().map(|mark| mark.after)),
        menu: since(gui.chrome.menu),
        quick: since(gui.chrome.quick),
        middle: Vec::new(),
        queue: Vec::new(),
        every: since(Some(Mark::default())),
        scrim: Vec::new(),
        layer: Vec::new(),
    };
    (live, claims, holes)
}

/// With the frame in cells the strip, the bar, the menu and quick config claim
/// and are cut as they were before the frame was a part of the chrome, and no
/// right press is the chrome's. With the frame in egui nothing of theirs
/// changes either, the cells drawing the sheet. Checked with nothing up, with
/// a pick armed, under a popup, a modal, a sheet and a layer that drops the
/// cells' registries, and on another screen. Where egui draws the sheet too,
/// the layer holds the whole grid and the strip and the popups nothing, the
/// menu shut as the sheet opened.
#[test]
fn with_the_frame_off_every_part_claims_and_cuts_as_on_main() {
    let _en = crate::setup::tests::in_locale("en");
    type Up = fn(&mut Gui);
    let states: [(&str, Up); 9] = [
        ("nothing up", |_| {}),
        ("a pick", |gui| gui.app.capture = Some(Capture::Sonic(SonicSide::Start))),
        ("the server menu", |gui| gui.servers.drop_open = true),
        ("quick config", |gui| {
            gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        }),
        ("the add form", |gui| {
            gui.act(Act::SrvAdd);
        }),
        ("a song's sheet", |gui| {
            gui.act(Act::QueueMore(0));
        }),
        ("a sheet over the menu", |gui| {
            gui.servers.drop_open = true;
            gui.act(Act::QueueMore(0));
        }),
        ("the DJ's question", |gui| gui.app.dj_chooser = Some(Default::default())),
        ("Now Playing", |gui| {
            gui.act(Act::Screen(Screen::NowPlaying));
        }),
    ];
    for (what, up) in states {
        let mut off = frame_gui(3);
        off.chrome.forced = Some(EVERY);
        up(&mut off);
        draw(&mut off);
        let (was, claims_were, holes_were) = before_the_frame(&off, grid());
        assert_eq!(live(&off, grid()), was, "{what}: the cells claimed, by part");
        assert_eq!(off.chrome.claims, claims_were, "{what}: the claims the router holds");
        assert_eq!(holes(&off, grid()), holes_were, "{what}: the cuts");
        assert!(off.middle.mark.is_none() && middle::view(&off).is_none(), "{what}: no slot, no view");

        let sheet = what.contains("sheet");
        let mut on = frame_gui(3);
        assert_eq!(on.chrome.forced, Some(FRAME));
        if sheet {
            on.chrome.forced = Some(LAYERS_CELLS);
        }
        up(&mut on);
        draw(&mut on);
        let (is, cuts) = (live(&on, grid()), holes(&on, grid()));
        assert_eq!((is.strip, is.popup), (was.strip, was.popup), "{what}: the frame drawn, the others' cells");
        assert_eq!(
            (cuts.strip, cuts.bar, cuts.menu, cuts.quick, cuts.every),
            (holes_were.strip, holes_were.bar, holes_were.menu, holes_were.quick, holes_were.every),
            "{what}: and their cuts"
        );

        if sheet {
            let mut layer = frame_gui(3);
            up(&mut layer);
            draw(&mut layer);
            let is = live(&layer, grid());
            assert_eq!((is.layer, is.strip, is.popup), (vec![grid()], Vec::new(), Vec::new()), "{what}: egui's sheet holds the grid");
            assert!(!layer.servers.drop_open, "{what}: the menu shut");
        }
    }
}

/// The frame takes its presses, left and right, where the registry leaves
/// it: on all of its parts with nothing up, a pick's banner and Files' room
/// among them and the queue's only while it is open; less a click the cells
/// laid over one; and nowhere under a sheet's backdrop, where a layer dropped
/// the registries since its slot (the mood Filters), during an MP3 write, or
/// while a popup of the chrome's is up, which holds the grid itself.
#[test]
fn the_frame_is_live_where_the_registry_leaves_it() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE]);
    assert_eq!(gui.chrome.claims, Claims { live: vec![row0(), NAV, ROOM, QUEUE], context: vec![NAV, ROOM, QUEUE], popup: false });
    assert_eq!(live_with(&gui, grid(), true), Live::default(), "a write holds every press");

    let over = Rect::new(2, 5, 10, 2);
    gui.ui.click(over, Act::Guard);
    let left = live(&gui, grid()).middle;
    for at in grid().positions() {
        let part = NAV.contains(at) || ROOM.contains(at) || QUEUE.contains(at);
        assert_eq!(left.iter().any(|rect| rect.contains(at)), part && !over.contains(at), "a click laid over the nav: {at:?}");
    }

    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    gui.queue_open = false;
    draw(&mut gui);
    let (banner, room) = (Rect::new(17, 1, 80, 1), Rect::new(17, 2, 80, 23));
    assert_eq!(live(&gui, grid()).middle, [NAV, banner, room], "a pick's banner over the wider room, the queue folded");
    assert_eq!(gui.chrome.claims.context, [NAV, banner, room]);
    gui.app.capture = None;
    gui.queue_open = true;

    let nothing = |gui: &mut Gui, what: &str| {
        draw(gui);
        assert_eq!(live(gui, grid()).middle, Vec::<Rect>::new(), "{what}");
        assert_eq!(gui.chrome.claims.context, Vec::<Rect>::new(), "{what}");
    };
    gui.act(Act::QueueMore(0));
    nothing(&mut gui, "the sheet's backdrop is over the window");
    gui.act(Act::SheetClose);
    gui.servers.drop_open = true;
    nothing(&mut gui, "the server menu");
    assert!(gui.chrome.claims.popup && gui.chrome.claims.holds(Position { x: 5, y: 10 }), "the menu's press, off it");
    gui.servers.drop_open = false;
    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
    nothing(&mut gui, "quick config");
    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE], "all of them put away");
    gui.ui.clear_registries();
    gui.ui.click(over, Act::Guard);
    assert_eq!(live(&gui, grid()).middle, Vec::<Rect>::new(), "the registries dropped, however little was laid after");

    let mut gui = mood_wall_gui();
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE], "the wall of albums");
    gui.act(Act::Mood(moods::MoodAct::Open { key: false }));
    assert!(moods::is_open(&gui));
    nothing(&mut gui, "the mood Filters dropped the registries");
    assert!(!gui.ui.kept(gui.middle.mark.as_ref().expect("the frame's slot").mark));
}

/// Each part of the frame is cut round every overlay the cells registered
/// after its slot, and none before it: a playlist's name dialog, the song's
/// sheet and the Recently played list where the cells draw them, a tooltip
/// of the room's that reaches over the nav. The queue's slot comes after the
/// room's, so what the room laid over the nav cuts none of the queue, which
/// lies over it in cells too. Each of the frame's parts of the pass carries
/// its cuts, in points rounded out to whole pixels.
#[test]
fn the_frame_is_cut_round_every_overlay_after_its_slot() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    let (under, over, last) = (Rect::new(2, 2, 20, 6), Rect::new(4, 10, 80, 8), Rect::new(30, 12, 60, 5));
    gui.ui.begin_frame();
    gui.ui.overlay(under);
    middle::mark(&mut gui, grid(), false);
    gui.ui.overlay(over);
    middle::queue_slot(&mut gui);
    gui.ui.overlay(last);
    assert_eq!(holes(&gui, grid()).middle, [over, last], "the layer under the frame cuts none of it");
    assert_eq!(holes(&gui, grid()).queue, [last], "nor does one under the queue cut the queue");

    let stage = Stage::new();
    let cut_round = |gui: &Gui, what: &str| -> Vec<Rect> {
        let cuts = holes(gui, grid());
        let mark = gui.middle.mark.as_ref().expect("the frame's slot");
        assert_eq!(cuts.middle, gui.ui.overlays_since(mark.mark), "{what}");
        assert_eq!(cuts.queue, gui.ui.overlays_since(mark.queue_from.expect("the queue's slot")), "{what}");
        let out = stage.pass(gui, Vec::new());
        for (part, cuts) in [(NAV, &cuts.middle), (QUEUE, &cuts.queue)] {
            let points: Vec<egui::Rect> = cuts.iter().map(|rect| stage.cells.hole(*rect)).collect();
            assert_eq!(stage.part(&out, part).holes, points, "{what}: the part on {part:?}");
        }
        cuts.middle
    };
    // The cells of `act`'s presses, each inside a cut.
    let covers = |gui: &Gui, cuts: &[Rect], act: fn(&Act) -> bool, what: &str| {
        let clicks: Vec<Rect> = gui.ui.clicks_since(Mark::default()).iter().filter(|(_, a)| act(a)).map(|(rect, _)| *rect).collect();
        assert!(!clicks.is_empty(), "{what} is up");
        assert!(clicks.iter().all(|click| cuts.iter().any(|cut| cut.intersection(*click) == *click)), "{what}: {clicks:?} in {cuts:?}");
    };

    draw(&mut gui);
    assert!(cut_round(&gui, "nothing up").is_empty());
    gui.active = crate::gui::PLAYLISTS_NAV;
    gui.act(Act::PlNew);
    draw(&mut gui);
    let cuts = cut_round(&gui, "a playlist's name dialog");
    assert!(cuts.len() == 1 && (cuts[0].width, cuts[0].height) == (52, 7), "the dialog's window: {cuts:?}");

    // The sheet and Recently played, where the cells draw them.
    let mut gui = frame_gui(3);
    gui.chrome.forced = Some(LAYERS_CELLS);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let cuts = cut_round(&gui, "the sheet");
    covers(&gui, &cuts, |act| matches!(act, Act::SheetVerb(_)), "the sheet");

    let mut gui = openers_gui(3);
    gui.chrome.forced = Some(LAYERS_CELLS);
    gui.middle.recent_chip = Some(Rect::new(68, 12, 17, 3));
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    let cuts = cut_round(&gui, "the Recently played list");
    covers(&gui, &cuts, |act| matches!(act, Act::DjRecentPick(_)), "the list");

    let mut gui = frame_gui(3);
    draw(&mut gui);
    let target = Rect::new(18, 2, 3, 1);
    gui.ui.tip(target, "A tooltip of the room's, wide enough for the nav");
    gui.ui.pointer = Some(Position { x: 19, y: 2 });
    gui.ui.dwell_tick();
    gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
    draw(&mut gui);
    let cuts = cut_round(&gui, "a tooltip");
    assert!(cuts.len() == 1 && cuts[0].intersects(NAV), "over the nav: {cuts:?}");
}

/// Files on a folder below a library's root, where Add from YouTube's door
/// stands, the queue open, the frame and its room egui's.
fn door_gui() -> Gui {
    let mut gui = crate::gui::ytdl_here::tests::files_gui(1);
    gui.queue_open = true;
    gui.chrome.forced = Some(FRAME);
    gui
}

/// Add from YouTube's window opened over the folder, as its door's press
/// opens it.
fn open_the_door(gui: &mut Gui) {
    use crate::gui::{ytdl, ytdl_here};
    gui.act(ytdl::yt(ytdl::YtAct::Here(ytdl_here::HereAct::Open)));
    assert!(ytdl_here::window_up(gui), "the window is up");
}

/// Files' room on the session's own server is a part of the frame, the
/// chrome's to take the presses on, left and right, where the registry
/// leaves it, as it takes the nav's and the queue's: all of it with nothing
/// up, less a click the cells laid over it, and none of it under a song's
/// sheet, the servers' add form, Add from YouTube's window over the folder,
/// the server menu, after a layer dropped the registries, or during an MP3
/// write. A right press on its ground is the frame's, with no act. Left to
/// the cells there, a press would reach nothing, the cells having drawn
/// nothing; claimed under a modal, it would work the room through the modal.
#[test]
fn the_room_is_live_where_the_registry_leaves_it_and_takes_its_right_presses() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE]);
    assert_eq!(gui.chrome.claims.context, [NAV, ROOM, QUEUE], "its right presses");
    assert_eq!(live_with(&gui, grid(), true), Live::default(), "a write holds every press");

    let over = Rect::new(30, 8, 12, 3);
    gui.ui.click(over, Act::Guard);
    let left = live(&gui, grid()).middle;
    for at in ROOM.positions() {
        assert_eq!(left.iter().any(|rect| rect.contains(at)), !over.contains(at), "a click laid over the room: {at:?}");
    }

    let stage = Stage::new();
    draw(&mut gui);
    let (at, right) = (stage.at(40, 12), egui::PointerButton::Secondary);
    let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
    let out = stage.pass(&gui, vec![button(at, right, true), button(at, right, false)]);
    assert_eq!((out.contexts, out.presses), (vec![(at, None)], Vec::new()), "a right press on the room's ground");

    let nothing = |gui: &mut Gui, what: &str| {
        draw(gui);
        assert_eq!(live(gui, grid()).middle, Vec::<Rect>::new(), "{what}");
        assert_eq!(gui.chrome.claims.context, Vec::<Rect>::new(), "{what}");
    };
    gui.act(Act::More(Tab::Files, 1));
    assert!(gui.actions.sheet.is_some(), "the song's sheet");
    nothing(&mut gui, "the song's sheet");
    assert_eq!(live(&gui, grid()).layer, [grid()], "egui's sheet holds the grid");
    gui.act(Act::SheetClose);
    gui.act(Act::SrvAdd);
    nothing(&mut gui, "the add form");
    gui.act(Act::FormCancel);
    gui.servers.drop_open = true;
    nothing(&mut gui, "the server menu");
    gui.servers.drop_open = false;
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE], "all of them put away");
    gui.ui.clear_registries();
    gui.ui.click(over, Act::Guard);
    assert_eq!(live(&gui, grid()).middle, Vec::<Rect>::new(), "the registries dropped");

    let mut gui = door_gui();
    draw(&mut gui);
    assert_eq!(live(&gui, grid()).middle, [NAV, ROOM, QUEUE], "a folder the door stands on");
    open_the_door(&mut gui);
    nothing(&mut gui, "Add from YouTube's window");
}

/// The room is cut round every overlay the cells registered after the
/// frame's mark, as the nav and the banner are: a tooltip of the cells' hung
/// over it, Add from YouTube's window over the folder; not round a song's
/// sheet egui draws, which registers none and stands over the room's paint.
/// Its part of the pass carries the cuts, in points rounded out to whole
/// pixels. Uncut, egui's room would paint over the cells' modal.
#[test]
fn the_room_is_cut_round_every_overlay_after_the_frames_mark() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let cut_round = |gui: &Gui, what: &str| -> Vec<Rect> {
        let cuts = holes(gui, grid()).middle;
        let mark = gui.middle.mark.as_ref().expect("the frame's slot");
        assert_eq!(cuts, gui.ui.overlays_since(mark.mark), "{what}");
        let out = stage.pass(gui, Vec::new());
        let points: Vec<egui::Rect> = cuts.iter().map(|rect| stage.cells.hole(*rect)).collect();
        assert_eq!(stage.part(&out, ROOM).holes, points, "{what}: the room's part");
        cuts
    };

    let mut gui = frame_gui(3);
    draw(&mut gui);
    assert!(cut_round(&gui, "nothing up").is_empty());
    gui.act(Act::More(Tab::Files, 1));
    draw(&mut gui);
    assert!(cut_round(&gui, "the song's sheet").is_empty(), "egui's sheet registers no overlay");

    let mut gui = frame_gui(3);
    draw(&mut gui);
    let target = Rect::new(30, 6, 3, 1);
    gui.ui.tip(target, "A tooltip of the cells' over the room");
    gui.ui.pointer = Some(Position { x: 31, y: 6 });
    gui.ui.dwell_tick();
    gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
    draw(&mut gui);
    let cuts = cut_round(&gui, "a tooltip");
    assert!(cuts.len() == 1 && cuts[0].intersects(ROOM), "over the room: {cuts:?}");

    let mut gui = door_gui();
    draw(&mut gui);
    open_the_door(&mut gui);
    draw(&mut gui);
    let cuts = cut_round(&gui, "Add from YouTube's window");
    assert!(cuts.iter().any(|cut| cut.intersects(ROOM)), "over the room: {cuts:?}");
}

/// The open filter's caret in Files' room is where the window floats the
/// input method's words, and is nobody's while a modal holds the keys. The
/// room's slot notes it in the cells' order, where their field would: before
/// any pass in the cell where the field's words start on line two, and
/// after one in the cell the last pass drew it in. After a pass the cell
/// under the caret's foot is noted, past the letters typed, where nothing
/// drawn after the slot touched the caret. Under a song's sheet over the
/// open filter the caret is nobody's, before the pass and after it, though
/// egui still draws the field; under Add from YouTube's window it is the
/// window's own field's, and the pass leaves it there. With the filter shut
/// there is none, and the pass draws none. Noted after the pass alone, the
/// caret would turn the input method back on under a modal and let a paste
/// into a field without the keys.
#[test]
fn the_live_filters_caret_is_noted_where_the_cells_note_it_and_refined_after_the_pass() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let slot = |gui: &Gui| gui.middle.mark.as_ref().and_then(|mark| mark.room.clone()).expect("the room's slot");
    let cell = |foot: egui::Pos2| crate::gui::window::panel::caret_cell(foot, stage.cells.points, stage.cells.grid);
    let mut gui = frame_gui(3);
    gui.app.files.apply_filter("night drive".into());
    gui.app.filtering = true;
    draw(&mut gui);
    let start = Position { x: 20, y: 4 };
    assert_eq!(slot(&gui).caret, Some((start, gui.ui.caret_seq())), "the slot's note, where the field's words start");
    assert_eq!(gui.ui.caret_at(), Some(start), "noted on the surface");

    let out = stage.pass(&gui, Vec::new());
    let foot = out.caret.expect("the open field's caret");
    assert!(foot.x > 136.0 + 27.0 + 20.0 && cell(foot) != start, "after the letters: {foot:?}");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!((gui.ui.caret_at(), gui.middle.caret), (Some(cell(foot)), Some(cell(foot))), "the cell under its foot");
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(cell(foot)), "the next frame's slot notes where the last pass drew it");

    gui.act(Act::More(Tab::Files, 0));
    assert!(gui.actions.sheet.is_some() && gui.app.filtering, "a song's sheet over the open filter");
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), None, "the sheet holds the keys");
    let out = stage.pass(&gui, Vec::new());
    assert!(out.caret.is_some(), "the field still drawn under it");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!(gui.ui.caret_at(), None, "and the pass notes nothing under it");
    gui.act(Act::SheetClose);

    gui.app.filtering = false;
    draw(&mut gui);
    assert_eq!((slot(&gui).caret, gui.middle.caret, gui.ui.caret_at()), (None, None, None), "the filter shut");
    assert_eq!(stage.pass(&gui, Vec::new()).caret, None, "and no caret drawn");

    let mut gui = door_gui();
    open_the_door(&mut gui);
    gui.app.filtering = true;
    draw(&mut gui);
    let window = gui.ui.caret_at().expect("the window's own field holds the keys");
    assert!(slot(&gui).caret.is_some(), "the room's slot noted the filter's before the window drew");
    let out = stage.pass(&gui, Vec::new());
    assert!(out.caret.is_some(), "the field drawn under the window");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!(gui.ui.caret_at(), Some(window), "the window's field keeps its caret");
}

/// The rows an open filter narrows are noted beside its caret, those on view and
/// no more: a press on one lets go of the letters still being composed there,
/// and a press on anything else types them first (`Face::lets_go`). So in Files,
/// in a list room, its thumb's column with the rows, on both walls and on an
/// album's page; not in Search, whose box asks the server. Typed before a press
/// on them, the letters would open another row than the one pressed. They begin
/// to the point where the first row does, which under a line of letters is
/// inside a cell: what is above it there is the letters'.
#[test]
fn the_rows_an_open_filter_narrows_are_noted_beside_its_caret() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut inside_a_cell = 0;
    type Room = (&'static str, fn() -> Gui, bool);
    let rooms: [Room; 5] = [
        ("Files", || frame_gui(3), false),
        ("a list room", || list_gui(ARTISTS_NAV, artists(40)), true),
        ("the Albums room's wall", || walls_gui(3, None), false),
        ("an artist's wall", || walls_gui(3, Some("Vela")), false),
        ("an album's page", || album_gui(3, None), false),
    ];
    for (what, up, overflows) in rooms {
        let mut gui = up();
        stage.turn(&mut gui, Vec::new());
        assert_eq!(gui.ui.narrowed(), None, "{what}: the filter shut");
        gui.app.filtering = true;
        stage.turn(&mut gui, Vec::new());
        let rows = gui.ui.narrowed().unwrap_or_else(|| panic!("{what}: no rows noted"));
        let noted = |at: egui::Pos2| rows.holds((at.x / 8.0, at.y / 16.0));
        let n = on_view(&gui);
        assert!(n > 1 && (0..n).all(|k| noted(on_room_row(&gui, k))), "{what}: all {n} on view: {rows:?}");
        let caret = crate::kit::middle_of(gui.ui.caret_at().expect("the filter's caret"));
        assert!(!rows.holds(caret), "{what}: not the field");
        let (part, at, _) = laid_out(&gui);
        let part = crate::kit::Patch::from(part);
        assert!(rows.left > part.left - 0.01 && rows.right < part.right + 0.01, "{what}: in the room: {rows:?} {part:?}");
        let top = |up: f32| noted(egui::pos2(at.left + 100.0, at.rows.min.y - up));
        assert!(top(-1.0) && !top(1.0), "{what}: from the first row's top: {rows:?}");
        inside_a_cell += usize::from(at.rows.min.y % 16.0 > 0.0);
        if overflows {
            assert!(noted(on_room_thumb(&gui)), "{what}: its thumb");
        } else {
            assert!(!noted(egui::pos2(at.left + 100.0, at.rows.max.y - 5.0)), "{what}: not the ground under them: {rows:?}");
        }
    }
    assert!(inside_a_cell > 0, "one of them has its letters over the rows");
    let mut gui = search_gui([2, 3, 30, 2, 2]);
    searches::type_search(&mut gui, "light");
    stage.turn(&mut gui, Vec::new());
    assert_eq!((gui.ui.caret_at().is_some(), gui.ui.narrowed()), (true, None), "Search's box");
}

/// The input method's composition in Files' open filter shows on the
/// window loop's next pass, underlined after what was typed with the caret
/// after it, and the cell the window floats the input method's candidates
/// by moves past it in that pass; with the composition gone, both are as
/// they were. The window hands a composition over with no input, and the
/// open field's caret is steady, so the gated pass found nothing new and
/// skipped its draw: the field went on showing "yo" alone, the candidates
/// where the caret had stood, until something else drew, up to a second
/// later. The cells' blinking caret drew sooner, which hid it there.
#[test]
fn the_open_filter_shows_a_composition_on_the_loops_next_pass_and_the_input_method_moves_past_it() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    gui.app.files.apply_filter("yo".into());
    gui.app.filtering = true;
    composes_on_the_next_pass(gui);
}

/// Search's open box shows a composition as Files' open filter does, on the
/// loop's next pass, and is where the candidates float: its caret is steady
/// too, and nothing else on the room would draw it sooner.
#[test]
fn the_open_search_box_shows_a_composition_on_the_loops_next_pass() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    gui.act(Act::Nav(SEARCH_NAV));
    assert!(gui.app.editing_query, "the box opens by itself");
    for c in "yo".chars() {
        crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    composes_on_the_next_pass(gui);
}

/// `gui`'s open field, "yo" typed in it, under the window's gated loop: a
/// composition handed over draws on the next turn, and so does its end.
fn composes_on_the_next_pass(gui: Gui) {
    use crate::gui::window::face::Face;
    struct Quiet;
    impl crate::gui::Host for Quiet {
        fn pointer(&mut self, _hand: bool) {}
    }
    let stage = Stage::new();
    let cell = |foot: egui::Pos2| crate::gui::window::panel::caret_cell(foot, stage.cells.points, stage.cells.grid);
    let ctx = crate::gui::tests::quiet_ctx(&gui);
    let mut face = crate::gui::GuiFace { gui, ctx };
    face.ctx.gate = true;
    let mut terminal = Terminal::new(crate::gui::tests::IoTest(TestBackend::new(100, 30))).unwrap();
    // A turn of the window's loop: the gated frame half, and where it draws,
    // the chrome's pass: what egui drew, and the open field's caret's foot.
    let mut turn = |face: &mut crate::gui::GuiFace| {
        let before = face.ctx.drawn;
        crate::gui::frame(&mut terminal, &mut face.gui, &mut face.ctx, &mut Quiet).unwrap();
        (face.ctx.drawn > before).then(|| {
            let (out, full) = stage.shot(&face.gui, Vec::new(), false);
            let foot = out.caret.expect("the open field's caret");
            note_pass(&mut face.gui, stage.cells, out);
            (full, foot)
        })
    };
    // Where egui drew `words`, and its underlined runs.
    let drawn = |full: &egui::FullOutput, words: &str| -> Option<(egui::Rect, Vec<String>)> {
        full.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == words => {
                let job = &text.galley.job;
                let under = job.sections.iter().filter(|s| s.format.underline.width > 0.0);
                let underlined = under.map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect();
                Some((egui::Rect::from_min_size(text.pos, text.galley.size()), underlined))
            }
            _ => None,
        })
    };

    let (mut full, mut foot) = turn(&mut face).expect("the first pass draws");
    for _ in 0..8 {
        let Some(again) = turn(&mut face) else { break };
        (full, foot) = again;
    }
    assert!(turn(&mut face).is_none(), "nothing new: the pass skips its draw");
    assert!(drawn(&full, "yo").is_some(), "the field shows what was typed");
    let typed = face.caret_at().expect("the open filter holds the keys");
    assert_eq!(typed, cell(foot), "noted under the caret's foot");

    face.set_composition("\u{306a}\u{306b}");
    let (full, composing) = turn(&mut face).expect("a composition: the loop's next pass draws");
    let (words, underlined) = drawn(&full, "yo\u{306a}\u{306b}").expect("the composition drawn in the field");
    assert_eq!(underlined, ["\u{306a}\u{306b}"], "underlined after what was typed");
    assert!(composing.x > foot.x && composing.x >= words.max.x - 1.0, "the caret after it: {foot:?} then {composing:?}, the words to {}", words.max.x);
    let floated = face.caret_at().expect("still the open filter's");
    assert!(floated == cell(composing) && floated.x > typed.x, "the input method's cell past the composition: {typed:?} then {floated:?}");

    face.set_composition("");
    let (full, gone) = turn(&mut face).expect("the composition gone: the loop's next pass draws");
    assert!(drawn(&full, "yo").is_some() && gone == foot, "the field as it was: {gone:?}");
    assert_eq!(face.caret_at(), Some(typed), "and the input method's cell");
}

fn button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::default() }
}

/// The queue's songs in order, by their numbers ("01234").
fn order(gui: &Gui) -> String {
    gui.app.queue.items.iter().map(|item| item.title_or_file().trim_start_matches("Song ").to_string()).collect()
}

/// The frame's duties run what the passes took in one order: the presses, the
/// right presses, then what a held press did. A press runs the left press's
/// preamble: on the nav it gives the keys back from the queue, on the queue
/// it leaves them there. A right press runs its own, which leaves the keys
/// alone, and opens its sheet only while no modal is up, as in cells. What a
/// held press did runs no preamble. Each runs once, and the next frame comes
/// briskly.
#[test]
fn the_frames_duties_run_presses_then_right_presses_then_plain_acts() {
    let _en = crate::setup::tests::in_locale("en");
    let (nav, queue) = (Position { x: 5, y: 10 }, Position { x: 80, y: 20 });
    // Five songs, the keys with the queue and its cursor up.
    let fresh = || {
        let mut gui = frame_gui(5);
        draw(&mut gui);
        gui.app.focus = Focus::Queue;
        gui.queue_view.held = true;
        gui.hot = false;
        gui
    };
    let keys = |gui: &Gui| (gui.app.focus, gui.queue_view.held);
    let (with_the_queue, given_back) = ((Focus::Queue, true), (Focus::Browser, false));

    let mut gui = fresh();
    gui.chrome.presses = vec![(queue, None)];
    assert!(after_draw(&mut gui));
    assert_eq!(keys(&gui), with_the_queue, "a press on the queue");
    gui.chrome.presses = vec![(nav, None)];
    assert!(after_draw(&mut gui));
    assert_eq!(keys(&gui), given_back, "a press on the nav");
    assert!(gui.hot, "the next frame comes briskly");

    let mut gui = fresh();
    gui.chrome.contexts = vec![(nav, None)];
    assert!(after_draw(&mut gui));
    assert_eq!(keys(&gui), with_the_queue, "a right press leaves the keys, wherever it lands");
    assert!(gui.hot, "the next frame comes briskly");
    gui.chrome.contexts = vec![(queue, Some(Act::QueueMore(1)))];
    assert!(after_draw(&mut gui));
    assert!(gui.actions.sheet.is_some(), "its sheet, with nothing up");

    // Under a modal a right press opens nothing: under one that was up, and
    // under one that a press of the same duties put up, which comes first.
    let mut gui = fresh();
    gui.act(Act::SrvAdd);
    gui.chrome.contexts = vec![(queue, Some(Act::QueueMore(1)))];
    assert!(after_draw(&mut gui));
    assert!(gui.servers.form.is_some() && gui.actions.sheet.is_none(), "the add form was up");
    let mut gui = fresh();
    gui.chrome.presses = vec![(nav, Some(Act::SrvAdd))];
    gui.chrome.contexts = vec![(queue, Some(Act::QueueMore(1)))];
    assert!(after_draw(&mut gui));
    assert!(gui.servers.form.is_some() && gui.actions.sheet.is_none(), "a press put the add form up first");

    // A grip pressed, dragged and let go within one pass: the press arms the
    // drag, which moves the song and is then dropped.
    let mut gui = fresh();
    gui.chrome.presses = vec![(queue, Some(Act::QueueGrip(3)))];
    gui.chrome.acts = vec![Act::QueueDragTo(0), Act::QueueDrop];
    assert!(after_draw(&mut gui));
    assert_eq!((order(&gui).as_str(), gui.actions.drag), ("30124", None));
    assert!(!after_draw(&mut gui), "each runs once");
    assert_eq!(order(&gui), "30124");

    // A right press lets go of a drag whose release was lost, as any press
    // does, before the held press's acts run.
    let mut gui = fresh();
    gui.actions.drag = Some(3);
    gui.chrome.contexts = vec![(queue, None)];
    gui.chrome.acts = vec![Act::QueueDragTo(0)];
    assert!(after_draw(&mut gui));
    assert_eq!((order(&gui).as_str(), gui.actions.drag), ("01234", None));

    // What a held press did, alone.
    let mut gui = fresh();
    gui.actions.drag = Some(3);
    gui.chrome.acts = vec![Act::QueueDragTo(1)];
    assert!(after_draw(&mut gui));
    assert_eq!((order(&gui).as_str(), gui.actions.drag), ("03124", Some(1)), "no preamble lets go of the drag");
    assert_eq!(keys(&gui), with_the_queue, "nor moves the keys");
    assert!(gui.hot, "the next frame comes briskly");
    assert!(!after_draw(&mut gui), "each runs once");
}

/// Each press of a pass gets its own act. Two presses on the frame's ground
/// and one on a tab in the same pass are told apart by where they came down;
/// paired in turn, as they were, the first press on the ground would open the
/// tab's screen from where it landed. A press is reported once though egui
/// runs the pass again, and so is a right press.
#[test]
fn a_press_on_the_frame_counts_once_and_pairs_with_its_own_act() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = frame_gui(3);
    draw(&mut gui);
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    let laid = stage.pass(&gui, Vec::new());
    let tab = laid.spots.iter().find(|(_, act)| *act == Act::Screen(Screen::Stats)).expect("the Stats tab").0.center();
    // The ground of each: right of the nav's rule, and under the songs.
    let (nav, queue) = (stage.at(16, 10), stage.at(80, 20));
    let tap = |at: egui::Pos2| vec![button(at, left, true), button(at, left, false)];
    for again in [false, true] {
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(nav)]);
        let events = [tap(nav), tap(queue), vec![egui::Event::PointerMoved(tab), button(tab, left, true)]].concat();
        let out = stage.pass_again(&gui, events, again);
        assert_eq!(out.presses, [(nav, None), (queue, None), (tab, Some(Act::Screen(Screen::Stats)))], "run again: {again}");
        let _ = stage.pass(&gui, vec![button(tab, left, false), egui::Event::PointerMoved(queue)]);

        let out = stage.pass_again(&gui, vec![button(queue, right, true)], again);
        assert_eq!(out.contexts, [(queue, None)], "run again: {again}, the right press");
        assert!(out.presses.is_empty(), "run again: {again}, it is no primary press");
        let _ = stage.pass(&gui, vec![button(queue, right, false)]);
    }
}

/// Any release of the primary button that the pass hears ends a grip's drag:
/// on the frame, on another screen, in a pass egui runs twice, and in the
/// very pass of its press (a tap on a grip). Otherwise a release reports
/// nothing: not another button's, and not one with no drag on and no press in
/// its pass, so a click on a tab owes no frame for its release. Nor one with
/// the button down again as the pass ends: the press after it lets go of the
/// old drag, and may begin a new one, which must stand.
#[test]
fn any_release_the_chrome_hears_ends_a_grip_drag() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    // On the queue's ground, under the songs; and off the frame, in the room.
    let (at, aside) = (stage.at(80, 22), stage.at(30, 12));
    for (what, screen, again) in [
        ("on the Library", Screen::Library, false),
        ("in a pass egui runs twice", Screen::Library, true),
        ("on another screen", Screen::NowPlaying, false),
    ] {
        let mut gui = frame_gui(5);
        draw(&mut gui);
        let press = stage.pass(&gui, vec![egui::Event::PointerMoved(at), button(at, left, true)]);
        assert!(press.plain.is_empty(), "{what}: the press's own pass");
        gui.act(Act::Screen(screen));
        draw(&mut gui);
        gui.actions.drag = Some(1);
        let moved = stage.pass(&gui, vec![egui::Event::PointerMoved(aside)]);
        assert!(moved.plain.is_empty(), "{what}: a move ends nothing");
        let other = stage.pass(&gui, vec![button(aside, right, true), button(aside, right, false)]);
        assert!(other.plain.is_empty(), "{what}: nor does another button");
        let out = stage.pass_again(&gui, vec![button(aside, left, false)], again);
        assert_eq!(out.plain, [Act::QueueDrop], "{what}: the release, once");
        note_pass(&mut gui, stage.cells, out);
        assert!(after_draw(&mut gui), "{what}");
        assert_eq!(gui.actions.drag, None, "{what}: the drag is over");
        assert!(stage.pass(&gui, Vec::new()).plain.is_empty(), "{what}: and nothing more is owed for it");
    }

    let mut gui = frame_gui(5);
    draw(&mut gui);
    gui.actions.drag = Some(1);
    let other = stage.pass(&gui, vec![button(at, right, true), button(at, right, false)]);
    assert!(other.plain.is_empty(), "another button's release, the primary one up");
    gui.actions.drag = None;
    let _ = stage.pass(&gui, vec![button(at, left, true)]);
    let out = stage.pass(&gui, vec![button(at, left, false)]);
    assert!(out.plain.is_empty(), "no drag on, and the press came in an earlier pass");

    // A tap, nothing dragged before it. The act of its press is put in by
    // hand: the grip's, as the queue's face reports it.
    let mut out = stage.pass(&gui, vec![button(at, left, true), button(at, left, false)]);
    assert_eq!((out.presses.len(), out.plain.as_slice()), (1, [Act::QueueDrop].as_slice()));
    out.presses[0].1 = Some(Act::QueueGrip(2));
    note_pass(&mut gui, stage.cells, out);
    assert!(after_draw(&mut gui));
    assert_eq!(gui.actions.drag, None, "the tap's own release ends what its press began");

    // Let go of one grip and press another, in one pass.
    gui.actions.drag = Some(0);
    let _ = stage.pass(&gui, vec![button(at, left, true)]);
    let mut out = stage.pass(&gui, vec![button(at, left, false), button(at, left, true)]);
    assert!(out.plain.is_empty(), "the button is down again");
    out.presses[0].1 = Some(Act::QueueGrip(4));
    note_pass(&mut gui, stage.cells, out);
    assert!(after_draw(&mut gui));
    assert_eq!(gui.actions.drag, Some(4), "the second grip's drag stands");
}

/// A press on the close of a pick's banner lets the pick go, through the pass
/// and the frame's duties, and the pick goes home as the cells' [X] sends it.
/// After a press on a tab in the same pass it keeps its own act: paired in
/// turn, the press on the tab would have had it. The script's dumps name the
/// close, and nothing on the banner's words.
#[test]
fn a_press_on_a_picks_close_lets_it_go_through_the_duties() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = frame_gui(3);
    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    draw(&mut gui);
    let left = egui::PointerButton::Primary;
    let laid = stage.pass(&gui, Vec::new());
    let spot = |act: Act| laid.spots.iter().find(|(_, a)| *a == act).unwrap_or_else(|| panic!("{act:?} drawn")).0.center();
    let (close, tab) = (spot(Act::CaptureCancel), spot(Act::Screen(Screen::Stats)));
    note_pass(&mut gui, stage.cells, laid);
    assert_eq!(hit_debug(&gui, stage.cells.under(close)), Some(Some(Act::CaptureCancel)), "the dumps name it");
    assert_eq!(hit_debug(&gui, Position { x: 20, y: 1 }), Some(None), "and nothing on its words");

    let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(tab)]);
    let events = vec![button(tab, left, true), button(tab, left, false), egui::Event::PointerMoved(close), button(close, left, true)];
    let out = stage.pass_again(&gui, events, true);
    assert_eq!(out.presses, [(tab, None), (close, Some(Act::CaptureCancel))]);
    let _ = stage.pass(&gui, vec![button(close, left, false)]);

    // The pointer on it. Where the cells did not see it as the Library drew
    // (a modal stashes it) the frame may not light; else the close's tooltip
    // waits out its dwell, and the pass says how long.
    for (seen, wake) in [(None, None), (Some(stage.cells.under(close)), Some(crate::kit::TIP_DELAY))] {
        gui.ui.pointer = seen;
        draw(&mut gui);
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(tab)]);
        assert_eq!(stage.pass(&gui, vec![egui::Event::PointerMoved(close)]).wake, wake, "{seen:?}");
    }

    let out = stage.pass(&gui, vec![button(close, left, true)]);
    assert_eq!(out.presses, [(close, Some(Act::CaptureCancel))]);
    note_pass(&mut gui, stage.cells, out);
    assert!(after_draw(&mut gui));
    assert_eq!((gui.app.capture, gui.active, gui.screen), (None, SONIC_NAV, Screen::Library), "let go, and home");
    draw(&mut gui);
    let out = stage.pass(&gui, vec![button(close, left, false)]);
    assert!(out.spots.iter().all(|(_, act)| *act != Act::CaptureCancel), "no banner");
    assert!(out.parts.iter().all(|part| part.rect != stage.cells.rect(Rect::new(17, 1, 47, 1))), "nor its part");
}

/// What a pass gave is put on the Gui in cells. What it heard joins what
/// waits for the duties already, so two passes between them (the script's
/// dump runs one of its own) lose nothing. What describes the screen takes
/// the place of the last pass's, the chip that is drawn no more among it.
#[test]
fn what_a_pass_gave_is_put_on_the_gui_in_cells() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = frame_gui(3);
    draw(&mut gui);
    let (nav, queue) = (Position { x: 5, y: 10 }, Position { x: 80, y: 20 });
    let gave = |press: Act| Out {
        presses: vec![(stage.at(nav.x, nav.y), Some(press))],
        contexts: vec![(stage.at(queue.x, queue.y), Some(Act::QueueMore(1)))],
        plain: vec![Act::QueueDragTo(2)],
        spots: vec![(stage.cells.rect(Rect::new(0, 4, 15, 1)), Act::Nav(2))],
        scroll: Some(4),
        // Where the board has the chip under a hint of two lines: from inside
        // row 12 to inside row 14.
        recent_chip: Some(egui::Rect::from_min_max(egui::pos2(544.0, 204.0), egui::pos2(668.0, 232.0))),
        ..Out::default()
    };
    note_pass(&mut gui, stage.cells, gave(Act::Nav(2)));
    assert_eq!(gui.middle.recent_chip, Some(Rect::new(68, 12, 16, 3)), "every cell the chip touches");
    note_pass(&mut gui, stage.cells, Out { recent_chip: None, ..gave(Act::Nav(3)) });
    assert_eq!(gui.chrome.presses, [(nav, Some(Act::Nav(2))), (nav, Some(Act::Nav(3)))]);
    assert_eq!(gui.chrome.contexts, vec![(queue, Some(Act::QueueMore(1))); 2]);
    assert_eq!(gui.chrome.acts, vec![Act::QueueDragTo(2); 2]);
    assert_eq!(gui.chrome.spots, [(Rect::new(0, 4, 15, 1), Act::Nav(2))]);
    assert_eq!(gui.servers.drop_scroll, 4);
    assert_eq!(gui.middle.recent_chip, None, "the last pass drew none");
}

/// A press on the empty queue's Recently played chip, as the pass drew it,
/// opens the list (D-S3-27, §6.9), in every language at 100×30, at the floor
/// with the key hints off and on, and at 160×50. Where egui draws it, it
/// hangs from the chip the same pass drew: from the chip's left to 8 points
/// short of the window's right, from the chip's foot, or at the floor from
/// as high as five songs need over the bar's top less 4, rising over the
/// openers; as many songs as stand whole over that, five at least, each
/// its 28-point entry with its press; and a pass over a window grown since
/// the last one hangs it from the chip it drew, not the last pass's. Where
/// the cells draw it, they hang it from the chip in the next frame: from
/// its last row on the panel's columns, or at the floor from higher up,
/// five songs on view. It stands from frame to frame, the chip under it,
/// and has every press while it does; once it is closed the chip's press is
/// its own again. A list a frame behind its chip, or one that shows fewer
/// than five songs at the floor, fails here.
#[test]
fn the_recently_played_list_hangs_from_the_chip_the_same_pass_drew() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let left = egui::PointerButton::Primary;
    // The egui list's frame in a pass (listed after its catcher), its songs,
    // and the chip the pass drew.
    let hung = |out: &Out| -> (egui::Rect, usize, egui::Rect) {
        let songs = out.spots.iter().filter(|(_, act)| matches!(act, Act::DjRecentPick(_))).count();
        let catcher = out.spots.iter().position(|(_, act)| *act == Act::DjRecentClose).expect("the list's catcher");
        let (frame, act) = out.spots[catcher + 1].clone();
        assert_eq!(act, Act::Guard, "{locale}: the list's frame after its catcher: {:?}", out.spots);
        (frame, songs, out.recent_chip.expect("the chip, this pass"))
    };
    // Open in egui at `stage`'s size, `hints` on or off.
    let opened = |stage: &Stage, hints: bool| -> Gui {
        let mut gui = openers_gui(20);
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        stage.turn(&mut gui, Vec::new());
        let at = stage.pass(&gui, Vec::new()).recent_chip.unwrap_or_else(|| panic!("{locale}: the chip is drawn")).center();
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::DjRecentOpen))], "{locale}: a press on the chip, in egui");
        stage.turn(&mut gui, Vec::new());
        gui
    };
    for (w, h, hints) in [(100, 30, false), (100, 24, false), (100, 24, true), (160, 50, false)] {
        let what = format!("{locale}, {w}×{h}, hints {hints}");
        let stage = Stage::sized(w, h, 1.0);
        let gui = opened(&stage, hints);
        let (frame, songs, chip) = hung(&stage.pass(&gui, Vec::new()));
        let bar_top = stage.cells.rect(Rect { x: 0, y: bar::top(stage.cells.grid, hints), width: 1, height: 1 }).min.y;
        let floor = bar_top - 4.0;
        let top = chip.max.y.min(floor - (5.0 * 28.0 + 4.0));
        let at = egui::Rect::from_min_max(egui::pos2(chip.min.x, top), egui::pos2(f32::from(w) * 8.0 - 8.0, top + 28.0 * songs as f32 + 4.0));
        assert_eq!(frame, at, "{what}: from the chip {chip:?}, or high enough for five, over the bar at {bar_top}");
        assert_eq!(songs, studio::hung_fits(top, floor).min(20), "{what}: as many songs as stand whole");
        assert!(songs >= 5, "{what}: five songs at least: {songs}");
    }
    // A window grown since the last pass: the list hangs from the chip this
    // pass drew.
    let (small, wide) = (Stage::new(), Stage::sized(160, 50, 1.0));
    let mut gui = opened(&small, false);
    let (_, _, was) = hung(&small.pass(&gui, Vec::new()));
    draw_at(&mut gui, 160, 50);
    let (frame, _, chip) = hung(&wide.pass(&gui, Vec::new()));
    assert!(chip.min.x > was.min.x && frame.min.x == chip.min.x, "{locale}: from this pass's chip {chip:?}, not the last pass's {was:?}");

    // Where the cells draw it.
    // The songs the list shows, and its box.
    let list = |gui: &Gui| -> (usize, Rect) {
        let songs = gui.ui.clicks_since(Mark::default()).iter().filter(|(_, act)| matches!(act, Act::DjRecentPick(_))).count();
        let boxes = gui.ui.overlays_since(Mark::default());
        assert_eq!(boxes.len(), 1, "{locale}: the list alone is up: {boxes:?}");
        (songs, boxes[0])
    };
    for (w, h, hints) in [(100, 30, false), (100, 24, false), (100, 24, true), (160, 50, false)] {
        let what = format!("{locale}, {w}×{h}, hints {hints}");
        let stage = Stage::sized(w, h, 1.0);
        let mut gui = openers_gui(20);
        gui.chrome.forced = Some(LAYERS_CELLS);
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        stage.turn(&mut gui, Vec::new());
        let chip = gui.middle.recent_chip.unwrap_or_else(|| panic!("{what}: the chip is drawn"));
        let at = stage.cells.rect(chip).center();
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::DjRecentOpen))], "{what}: a press on the chip");
        assert_eq!(gui.dj.recent, Some(0), "{what}: opens the list");

        let (songs, hung) = list(&gui);
        let bar_top = bar::top(stage.cells.grid, hints);
        assert_eq!((hung.x, hung.width), (w - 32, 31), "{what}: on the panel's columns");
        assert!(songs >= 5 && hung.bottom() <= bar_top, "{what}: {songs} songs in {hung:?}, the bar at {bar_top}");
        assert_eq!(hung.y, chip.bottom().min(bar_top - 7), "{what}: from the chip's last row {chip:?}, or high enough for five");
        assert_eq!(gui.middle.recent_chip, Some(chip), "{what}: the chip where it was, under it");
        assert_eq!(gui.chrome.claims, Claims::default(), "{what}: the list has every press");
        stage.turn(&mut gui, Vec::new());
        assert_eq!(list(&gui), (songs, hung), "{what}: and the frame after");

        gui.act(Act::DjRecentClose);
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::DjRecentOpen))], "{what}: closed, its chip's press is its own again");
    }
}

/// What a pass drew on the Library frame's parts, and whether it asked for
/// the hand.
fn on_the_frame(stage: &Stage, gui: &Gui, full: &egui::FullOutput) -> (Vec<egui::Shape>, bool) {
    let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
    let room = parts.room.map(|_| room_paint(stage, gui));
    let parts: Vec<egui::Rect> = parts.all().map(|part| stage.cells.rect(part)).chain(room).collect();
    let shapes = full.shapes.iter().filter(|clipped| parts.contains(&clipped.clip_rect)).map(|clipped| clipped.shape.clone()).collect();
    (shapes, full.platform_output.cursor_icon == egui::CursorIcon::PointingHand)
}

/// Where the verbs of the queue's item at slot `k` stand while the queue
/// overflows at 100 columns, and it is under the pointer: the grip's middle,
/// the sheet's dots' and the remove's.
fn verbs(k: usize) -> [egui::Pos2; 3] {
    let top = 56.0 + 48.0 * k as f32;
    [egui::pos2(744.0, top + 8.0), egui::pos2(766.0, top + 8.0), egui::pos2(766.0, top + 40.0)]
}

/// Whether `act` is one that a press on a control of the frame works.
fn the_frames(act: &Act) -> bool {
    matches!(
        act,
        Act::Nav(_) | Act::CaptureCancel | Act::QueueRow(_) | Act::QueueGrip(_) | Act::QueueMore(_) | Act::QueueRemove(_) | Act::QueueClear | Act::ScrollTo(..)
    )
}

/// Each control of the frame works through the window's loop as its cells
/// work it: the press taken by the pass, its act applied by the frame's
/// duties. A room's line opens its room and gives the keys back from the
/// queue; an item plays and takes them; its dots and a right press anywhere
/// on it open its sheet; its remove removes it; a press on the thumb's track
/// and a drag of the thumb scroll the items; `clear` empties the panel. A
/// grip's drag takes its item along and the release ends it, as a tap on a
/// grip, press and release in one pass, ends at once.
#[test]
fn the_frames_controls_work_through_the_pass_and_the_duties() {
    let _en = crate::setup::tests::in_locale("en");
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    let stage = Stage::new();
    let mut gui = frame_gui(9);
    stage.turn(&mut gui, Vec::new());
    // The middle of the cells of the control that works `act`.
    let at = |gui: &Gui, act: Act| -> egui::Pos2 {
        let spot = gui.chrome.spots.iter().find(|(_, a)| *a == act);
        stage.cells.rect(spot.unwrap_or_else(|| panic!("{act:?} drawn")).0).center()
    };
    let item = |k: usize| egui::pos2(630.0, 56.0 + 48.0 * k as f32 + 24.0);

    assert_eq!(stage.press(&mut gui, item(2), left).0, [(item(2), Some(Act::QueueRow(2)))]);
    assert_eq!((gui.app.queue.current, gui.app.focus), (Some(2), Focus::Queue), "the item plays, and the queue has the keys");
    let albums = at(&gui, Act::Nav(ALBUMS_NAV));
    assert_eq!(stage.press(&mut gui, albums, left).0, [(albums, Some(Act::Nav(ALBUMS_NAV)))]);
    assert_eq!((gui.active, gui.app.focus), (ALBUMS_NAV, Focus::Browser), "the room opens, and the queue gives the keys back");

    for (point, of, what) in [(verbs(1)[1], left, "its dots"), (item(1), right, "a right press on its words"), (verbs(1)[2], right, "a right press on its remove")] {
        stage.press(&mut gui, point, of);
        assert!(gui.actions.sheet.is_some(), "{what}: the item's sheet");
        assert_eq!(order(&gui), "012345678", "{what}");
        gui.act(Act::SheetClose);
    }
    assert_eq!(stage.press(&mut gui, verbs(1)[2], left).0, [(verbs(1)[2], Some(Act::QueueRemove(1)))]);
    assert_eq!(order(&gui), "02345678", "removed");

    // A grip's drag, over two items and let go.
    let grip = verbs(4)[0];
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip)]);
    }
    stage.turn(&mut gui, vec![button(grip, left, true)]);
    assert_eq!((gui.actions.drag, gui.app.focus), (Some(4), Focus::Queue), "the grip is held");
    for (k, songs) in [(2, "02534678"), (0, "50234678")] {
        let (_, _, plain) = stage.turn(&mut gui, vec![egui::Event::PointerMoved(item(k))]);
        assert_eq!(plain, [Act::QueueDragTo(k)]);
        assert_eq!((order(&gui).as_str(), gui.actions.drag), (songs, Some(k)));
        assert_eq!(stage.turn(&mut gui, Vec::new()).2, [], "held still");
    }
    assert_eq!(stage.turn(&mut gui, vec![button(item(0), left, false)]).2, [Act::QueueDrop]);
    assert_eq!((order(&gui).as_str(), gui.actions.drag), ("50234678", None), "let go");
    stage.turn(&mut gui, vec![egui::Event::PointerMoved(item(3))]);
    assert_eq!(order(&gui), "50234678", "and dragged no more");

    // A tap on a grip: its press and its release in one pass, as egui runs it
    // once or again.
    for again in [false, true] {
        let grip = verbs(3)[0];
        for _ in 0..2 {
            stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip)]);
        }
        draw(&mut gui);
        let out = stage.pass_again(&gui, vec![button(grip, left, true), button(grip, left, false)], again);
        assert_eq!((out.presses.as_slice(), out.plain.as_slice()), ([(grip, Some(Act::QueueGrip(3)))].as_slice(), [Act::QueueDrop].as_slice()), "run again: {again}");
        note_pass(&mut gui, stage.cells, out);
        assert!(after_draw(&mut gui));
        assert_eq!((order(&gui).as_str(), gui.actions.drag), ("50234678", None), "run again: {again}");
    }

    // The thumb: eight songs, seven on view.
    let track = egui::pos2(789.0, 390.0);
    assert_eq!(stage.press(&mut gui, track, left).0, [(track, Some(Act::ScrollTo(crate::gui::List::Queue, 1)))]);
    assert_eq!(gui.queue_view.scroll, 1, "its track brings the view there");
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(egui::pos2(789.0, 300.0))]);
    }
    stage.turn(&mut gui, vec![button(egui::pos2(789.0, 300.0), left, true)]);
    assert_eq!(stage.turn(&mut gui, vec![egui::Event::PointerMoved(egui::pos2(789.0, 100.0))]).2, [Act::ScrollTo(crate::gui::List::Queue, 0)]);
    assert_eq!(gui.queue_view.scroll, 0, "dragged to the top");
    stage.turn(&mut gui, vec![button(egui::pos2(789.0, 100.0), left, false)]);

    let clear = at(&gui, Act::QueueClear);
    assert_eq!(stage.press(&mut gui, clear, left).0, [(clear, Some(Act::QueueClear))]);
    assert!(gui.app.queue.items.is_empty(), "cleared");
    stage.turn(&mut gui, Vec::new());
    assert!(gui.chrome.spots.iter().all(|(_, act)| matches!(act, Act::Nav(_)) || !the_frames(act)), "and nothing of the queue's left to press: {:?}", gui.chrome.spots);
}

/// What the hand does in the mini player, which runs no pass, reaches egui
/// with the first pass after it: a move, and the release. The frame comes
/// back as it was all the same: a grip held into the mini player is let go
/// and takes its song nowhere, and a thumb held into it scrolls nothing. Read
/// as a drag, the move would put the song, or the view, where the hand let go
/// of a window that showed no queue. The pass after is as ever.
#[test]
fn what_the_hand_did_in_the_mini_player_moves_nothing_when_the_frame_comes_back() {
    let _en = crate::setup::tests::in_locale("en");
    let left = egui::PointerButton::Primary;
    let there = egui::pos2(700.0, 150.0);
    for (held, what) in [(verbs(3)[0], "a grip"), (egui::pos2(789.0, 100.0), "the thumb")] {
        let stage = Stage::new();
        let mut gui = frame_gui(12);
        gui.queue_view.scroll = 1;
        for _ in 0..2 {
            stage.turn(&mut gui, vec![egui::Event::PointerMoved(held)]);
        }
        stage.turn(&mut gui, vec![button(held, left, true)]);
        let was = (order(&gui), gui.queue_view.scroll);
        draw_at(&mut gui, 90, 20);
        assert!(gui.middle.mark.is_none(), "{what}: the mini player");
        let (presses, _, plain) = stage.turn(&mut gui, vec![egui::Event::PointerMoved(there), button(there, left, false)]);
        assert!(presses.is_empty() && plain.iter().all(|act| *act == Act::QueueDrop), "{what}: {presses:?} {plain:?}");
        assert_eq!((order(&gui), gui.queue_view.scroll, gui.actions.drag), (was.0, was.1, None), "{what}: let go, and nothing moved");
        let after = stage.turn(&mut gui, vec![egui::Event::PointerMoved(egui::pos2(700.0, 300.0))]);
        assert!(after.2.is_empty(), "{what}: nothing is held: {after:?}");

        // The next grip drags as ever.
        let grip = verbs(2)[0];
        for _ in 0..2 {
            stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip)]);
        }
        stage.turn(&mut gui, vec![button(grip, left, true)]);
        let (_, _, plain) = stage.turn(&mut gui, vec![egui::Event::PointerMoved(egui::pos2(630.0, 80.0))]);
        assert!(matches!(plain[..], [Act::QueueDragTo(_)]), "{what}: {plain:?}");
        stage.turn(&mut gui, vec![button(egui::pos2(630.0, 80.0), left, false)]);
    }
}

/// Under a modal of the cells' or a popup of the chrome's the frame answers
/// nothing: it is drawn as it is with the pointer elsewhere, under a modal it
/// asks for no hand, and no control of it takes a press or a right press. The
/// cells stash the pointer under most of their modals, but not under a
/// playlist's gate or a Sonic dialog, and their own nav lights under those:
/// the queue would offer a remove under a modal that has every press. A
/// song's sheet egui draws holds the pointer as a popup does, its catcher
/// showing the hand. The quit's gate is no such modal: it holds no more than
/// its own box, so beside it a press works the frame, which lights to say so,
/// as with nothing up.
#[test]
fn nothing_of_the_frame_lights_shows_the_hand_or_acts_under_a_modal_or_a_popup() {
    let _en = crate::setup::tests::in_locale("en");
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    type Up = fn(&mut Gui);
    let states: [(&str, bool, Up); 7] = [
        ("a song's sheet", true, |gui| {
            gui.act(Act::QueueMore(0));
        }),
        ("a playlist's delete gate", false, |gui| gui.playlists.confirm = Some("Road trip".into())),
        ("a Sonic dialog", false, |gui| gui.sonic.menu = Some(SonicSide::Start)),
        ("the add form", false, |gui| {
            gui.act(Act::SrvAdd);
        }),
        ("the DJ's question", false, |gui| gui.app.dj_chooser = Some(Default::default())),
        ("the server menu", true, |gui| gui.servers.drop_open = true),
        ("quick config", true, |gui| {
            gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        }),
    ];
    // A line of the nav, an item's words, its remove, `clear`, the thumb.
    let points = [egui::pos2(60.0, 56.0), egui::pos2(630.0, 130.0), verbs(1)[2], egui::pos2(604.0, 38.0), egui::pos2(789.0, 100.0)];
    // The pointer brought to `at`, and what the pass after it drew of the
    // frame.
    let see = |stage: &Stage, gui: &mut Gui, at: egui::Pos2| {
        gui.ui.pointer = Some(stage.cells.under(at));
        draw(gui);
        let _ = stage.pass(gui, vec![egui::Event::PointerMoved(at)]);
        let (_, full) = stage.shot(gui, Vec::new(), false);
        on_the_frame(stage, gui, &full)
    };
    let away = egui::pos2(300.0, 470.0);

    // With nothing up each of them answers, and so it does under the quit's
    // gate, whose box covers none of them, as its cells do: a press on the
    // remove there removes, so the remove is drawn.
    for gate in [false, true] {
        let (stage, mut gui) = (Stage::new(), frame_gui(12));
        gui.device.quit_gate = gate;
        let rest = see(&stage, &mut gui, away);
        for at in points {
            let seen = see(&stage, &mut gui, at);
            assert!(seen.1 && seen.0 != rest.0, "the gate {gate}: {at:?} lights");
            let out = stage.pass(&gui, vec![button(at, left, true), button(at, left, false)]);
            let works = out.presses.iter().any(|(_, act)| act.as_ref().is_some_and(the_frames));
            assert!(works || at.x == 789.0, "the gate {gate}: a press at {at:?}, or the thumb taken: {:?}", out.presses);
            if at == verbs(1)[2] {
                assert_eq!(out.presses, [(at, Some(Act::QueueRemove(1)))], "the gate {gate}");
            }
        }
    }

    for (what, popup, up) in states {
        let (stage, mut gui) = (Stage::new(), frame_gui(12));
        up(&mut gui);
        let rest = see(&stage, &mut gui, away);
        assert_eq!(live(&gui, grid()).middle, Vec::<Rect>::new(), "{what}: none of the frame's cells are its own");
        for at in points {
            let (shapes, hand) = see(&stage, &mut gui, at);
            assert!(shapes == rest.0, "{what}: at {at:?} the frame is drawn as with the pointer elsewhere");
            assert!(popup || !hand, "{what}: no hand at {at:?}");
            for of in [left, right] {
                let out = stage.pass(&gui, vec![button(at, of, true), button(at, of, false)]);
                assert!(!out.presses.iter().any(|(_, act)| act.as_ref().is_some_and(the_frames)), "{what}: a press at {at:?}: {:?}", out.presses);
                assert!(out.contexts.is_empty(), "{what}: a right press at {at:?}");
                assert!(out.plain.iter().all(|act| *act == Act::QueueDrop), "{what}: at {at:?}: {:?}", out.plain);
            }
        }
    }
}

/// The frame stands in the cells' own footprint at the window's opening size,
/// at the floor with the tips row and without it, and wide, at every scale.
/// Each part is the very cells the cells would draw it in (the nav's, a
/// pick's banner's, Files' room's from the row over its first, the queue's),
/// its edges on whole pixels, and after the strip and the bar they are all
/// the paint there is: nothing is drawn outside them, in the air before the
/// queue's rule least of all. Each control stands inside a part, and there
/// are as many of the queue's items as the cells set rows.
#[test]
fn the_frame_stands_in_the_cells_footprint_at_the_floor_and_wide_at_every_scale() {
    let _en = crate::setup::tests::in_locale("en");
    for (w, h, hints) in [(100, 30, false), (100, 24, true), (100, 24, false), (160, 50, false)] {
        for (open, banner) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut gui = frame_gui(20);
            gui.config.gui.key_hints = hints;
            gui.ui.key_hints = hints;
            gui.queue_open = open;
            gui.app.capture = banner.then_some(Capture::Sonic(SonicSide::Start));
            for ppp in [1.0, 1.25, 1.5, 2.0] {
                let what = format!("{w}×{h}, hints {hints}, queue {open}, banner {banner}, at {ppp}");
                let stage = Stage::sized(w, h, ppp);
                draw_at(&mut gui, w, h);
                let _ = stage.pass(&gui, Vec::new());
                let (out, full) = stage.shot(&gui, Vec::new(), false);
                let grid = stage.cells.grid;
                let (room, top) = (crate::gui::content_rect(w, h, open, hints), bar::top(grid, hints));
                let mut cells = vec![Rect::new(0, 0, w, 1), Rect::new(0, top, w, bar::BAR_ROWS), Rect::new(0, 1, 17, top - 1)];
                if banner {
                    cells.push(Rect::new(room.x, 1, room.width, 1));
                }
                let under = 1 + u16::from(banner);
                cells.push(Rect::new(room.x, under, room.width, top - under));
                if open {
                    cells.push(Rect::new(w - 34, 1, 34, top - 1));
                }
                let parts: Vec<egui::Rect> = cells.into_iter().map(|rect| stage.cells.rect(rect)).collect();
                assert_eq!(out.parts.iter().map(|part| part.rect).collect::<Vec<_>>(), parts, "{what}");
                for edge in parts.iter().flat_map(|rect| [rect.min.x, rect.min.y, rect.max.x, rect.max.y]) {
                    assert!((edge * ppp - (edge * ppp).round()).abs() < 0.01, "{what}: {edge} is on no whole pixel");
                }
                for clipped in &full.shapes {
                    let inside = parts.iter().any(|part| part.expand(0.01).contains_rect(clipped.clip_rect));
                    assert!(inside || matches!(clipped.shape, egui::Shape::Noop), "{what}: drawn in {:?}: {:?}", clipped.clip_rect, clipped.shape);
                }
                let controls: Vec<&(egui::Rect, Act)> = out.spots.iter().filter(|(_, act)| the_frames(act)).collect();
                for (rect, act) in &controls {
                    assert!(parts[2..].iter().any(|part| part.expand(0.01).contains_rect(*rect)), "{what}: {act:?} in {rect:?}");
                }
                let count = |of: fn(&Act) -> bool| controls.iter().filter(|(_, act)| of(act)).count();
                let items = if open { crate::gui::queue::fit(&gui) } else { 0 };
                assert_eq!(count(|act| matches!(act, Act::QueueRow(_))), items, "{what}: the queue's items");
                assert_eq!(count(|act| *act == Act::CaptureCancel), usize::from(banner), "{what}: the banner's close");
                assert!(count(|act| matches!(act, Act::Nav(_))) > 8, "{what}: the nav's rooms");
            }
        }
    }
}

/// At rest, the pointer off it, on a room's line or on an item's words, the
/// frame asks for no pass. On a control with a tooltip it asks for the one
/// the cells' dwell ends in, which hangs the tooltip as a part with nothing
/// cut out of it, and none after that. A thumb held still reports nothing, so
/// the frame's duties owe no frame: each act they run makes the next come at
/// once, and one reported in every pass would draw the player a hundred times
/// a second.
#[test]
fn the_frame_asks_no_pass_at_rest_and_its_tooltips_wake_it() {
    let _en = crate::setup::tests::in_locale("en");
    let left = egui::PointerButton::Primary;
    let stage = Stage::new();
    let mut gui = frame_gui(12);
    let mut settle = |at: egui::Pos2| {
        gui.ui.pointer = Some(stage.cells.under(at));
        draw(&mut gui);
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
        let _ = stage.pass(&gui, Vec::new());
        stage.shot(&gui, Vec::new(), false)
    };
    for (at, what) in [(egui::pos2(300.0, 200.0), "off it"), (egui::pos2(60.0, 120.0), "on a room's line"), (egui::pos2(630.0, 130.0), "on an item's words")] {
        let (out, full) = settle(at);
        assert_eq!(out.wake, None, "{what}");
        assert_eq!(full.viewport_output[&egui::ViewportId::ROOT].repaint_delay, std::time::Duration::MAX, "{what}: nor does egui ask for one");
    }
    let dwell = crate::kit::TIP_DELAY;
    for (at, words) in [(verbs(1)[0], "drag to reorder"), (egui::pos2(604.0, 38.0), "clear")] {
        let (out, _) = settle(at);
        let parts = out.parts.len();
        assert!(out.wake.is_some_and(|wake| wake > std::time::Duration::ZERO && wake <= dwell), "{words}: {:?}", out.wake);
        stage.clock.set(stage.clock.get() + dwell.as_secs_f64());
        let (out, _) = settle(at);
        assert_eq!((out.parts.len(), out.wake), (parts + 1, None), "{words}: its tooltip, a part of its own");
        assert!(out.parts.last().is_some_and(|part| part.holes.is_empty()), "{words}: with nothing cut out of it");
    }

    // The thumb: seven of twelve on view, 196 points long from 56 down.
    let thumb = egui::pos2(789.0, 100.0);
    let _ = settle(thumb);
    let out = stage.pass(&gui, vec![button(thumb, left, true)]);
    note_pass(&mut gui, stage.cells, out);
    after_draw(&mut gui);
    gui.hot = false;
    for _ in 0..3 {
        let out = stage.pass(&gui, Vec::new());
        assert!(out.plain.is_empty() && out.presses.is_empty(), "held still");
        note_pass(&mut gui, stage.cells, out);
        assert!(!after_draw(&mut gui) && !gui.hot, "no frame is owed for it");
    }
    let out = stage.pass(&gui, vec![egui::Event::PointerMoved(egui::pos2(789.0, 128.0))]);
    assert_eq!(out.plain, [Act::ScrollTo(crate::gui::List::Queue, 1)], "moved an item's way");
    note_pass(&mut gui, stage.cells, out);
    assert!(after_draw(&mut gui) && gui.hot);
}

/// A room's line that comes up under a still pointer, as quick config goes
/// from over it, lights without a move of the hand: the pass that lays it out
/// owes the next at once, which lights it, shows the hand and owes no more.
/// Nothing else would draw then, and the line would stay dim under the arrow.
#[test]
fn a_line_that_comes_up_under_a_still_pointer_lights_in_the_pass_it_owes() {
    let _en = crate::setup::tests::in_locale("en");
    let (stage, mut gui) = (Stage::new(), frame_gui(12));
    let at = egui::pos2(60.0, 120.0);
    let toggle = |gui: &mut Gui| {
        gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        gui.ui.pointer = Some(stage.cells.under(at));
        draw(gui);
    };
    toggle(&mut gui);
    let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
    for _ in 0..3 {
        let _ = stage.pass(&gui, Vec::new());
    }
    toggle(&mut gui);
    assert!(gui.dj.quick.is_none(), "put down again");
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    let hand = |full: &egui::FullOutput| full.platform_output.cursor_icon == egui::CursorIcon::PointingHand;
    assert_eq!((out.wake, hand(&full)), (Some(std::time::Duration::ZERO), false), "it came up");
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    assert_eq!((out.wake, hand(&full)), (None, true), "lit");
}

/// The script's dumps name the frame's controls by what a press there works,
/// a verb over the item it stands in, and nothing on the frame's ground,
/// Files' room's among it. On a room the cells draw the cells' registry
/// answers.
#[test]
fn hit_debug_names_the_frames_controls() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = frame_gui(9);
    let over = verbs(1)[1];
    for _ in 0..3 {
        gui.ui.pointer = Some(stage.cells.under(over));
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(over)]);
    }
    let named = |at: Position| hit_debug(&gui, at);
    let lines = gui.middle.mark.as_ref().expect("the frame's slot").nav.lines.clone();
    let mut rooms = 0;
    for line in lines {
        let (row, act) = match line {
            crate::gui::nav::Line::Heading { row, .. } => (row, None),
            crate::gui::nav::Line::Room { row, index, .. } => (row, Some(Act::Nav(index))),
        };
        rooms += usize::from(act.is_some());
        for x in [0, 3, 14] {
            assert_eq!(named(Position { x, y: row }), Some(act.clone()), "the nav's row {row}, at {x}");
        }
        assert_eq!(named(Position { x: 16, y: row }), Some(None), "past the nav's rule, row {row}");
    }
    assert!(rooms > 8, "the nav's rooms: {rooms}");
    // An item begins half a row down: of its rows the first and the last are
    // shared with its neighbours, and go by the lower item, which the middle
    // of such a cell is on. The two between are its own.
    for k in 0..7_u16 {
        for y in [4, 5] {
            assert_eq!(named(Position { x: 80, y: y + 3 * k }), Some(Some(Act::QueueRow(usize::from(k)))), "the item at {k}");
        }
        assert_eq!(named(Position { x: 80, y: 3 + 3 * k }), Some(Some(Act::QueueRow(usize::from(k)))), "its first row, shared");
    }
    for (x, y, act) in [(93, 7, Act::QueueGrip(1)), (95, 7, Act::QueueMore(1)), (95, 8, Act::QueueRemove(1))] {
        assert_eq!(named(Position { x, y }), Some(Some(act.clone())), "{act:?} over its item");
    }
    assert_eq!(named(stage.cells.under(egui::pos2(604.0, 38.0))), Some(Some(Act::QueueClear)));
    assert_eq!(named(Position { x: 66, y: 10 }), Some(None), "the ground before the items");
    assert_eq!(named(Position { x: 30, y: 10 }), Some(None), "the room's ground, under its two rows");

    let mut gui = frame_gui(9);
    gui.active = SETTINGS_NAV;
    stage.turn(&mut gui, Vec::new());
    assert_eq!(hit_debug(&gui, Position { x: 30, y: 10 }), None, "a cells room's cells are the cells' to answer");
}

/// Without a panel, as `MSTREAM_WINDOW_CELLS=1` leaves the window, the cells
/// draw and register the Library's frame as a terminal has it: the nav's
/// rooms on their rows, a pick's banner over the room a row under the strip's
/// air, the queue's head and its items; and the chrome claims none of it.
#[test]
fn the_window_keeps_the_terminals_library_without_the_panel() {
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(9);
    gui.chrome.forced = None;
    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    assert_eq!(faces(&gui), Faces::default());
    let rows = draw(&mut gui);
    assert!(gui.middle.mark.is_none() && gui.chrome.claims == Claims::default());
    for line in crate::gui::nav::lines(&gui, grid()).lines {
        let (row, words) = match &line {
            crate::gui::nav::Line::Heading { row, words } => (*row, words),
            crate::gui::nav::Line::Room { row, label, .. } => (*row, label),
        };
        assert!(rows[usize::from(row)].starts_with(&format!("  {words}")) || rows[usize::from(row)].contains(words.as_str()), "{words:?} on row {row}: {:?}", rows[usize::from(row)]);
        if let crate::gui::nav::Line::Room { row, index, .. } = line {
            assert_eq!(gui.ui.hit(Position { x: 3, y: row }), Some(Act::Nav(index)), "row {row}");
        }
    }
    assert!(rows[2].contains("Pick the start song") && !rows[1].contains("Pick"), "the banner on the room's row: {:?}", &rows[1..3]);
    assert!(rows[2].contains("QUEUE") && rows[2].contains("clear"), "the queue's head: {:?}", rows[2]);
    let item = Position { x: 80, y: 4 };
    assert_eq!((gui.ui.hit(item), gui.ui.hit_context(item)), (Some(Act::QueueRow(0)), Some(Act::QueueMore(0))));
}

/// In every language the frame's words stand inside their own part, the feet
/// of their letters too, each whole or cut with an ellipsis: at the window's
/// opening size, at the floor with the tips row, and wide, at three scales;
/// over a queue that overflows, tagged in long names and in other scripts,
/// under a pick's banner with the DJ armed, and over the armed empty queue's
/// openers; with the pointer off it, on the nav and on an item. A word that
/// ran out of its part would be cut off by the part's edge, with nothing to
/// say so.
#[test]
fn every_language_lays_the_frame_out_inside_its_parts_at_every_size() {
    use egui::emath::GuiRounding;
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let long = "Words that run on far past the room any panel of any width in any face has for them";
    for (w, h, hints) in [(100, 30, false), (100, 24, true), (160, 50, false)] {
        for ppp in [1.0, 1.25, 2.0] {
            for empty in [false, true] {
                let mut gui = if empty { openers_gui(3) } else { frame_gui(20) };
                gui.config.gui.key_hints = hints;
                gui.ui.key_hints = hints;
                gui.app.dj_server = Some("http://host:3000".into());
                if !empty {
                    gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
                    gui.app.queue.current = Some(0);
                    for (item, words) in gui.app.queue.items.iter_mut().zip([long, "夜の窓と雨上がりの街", "한밤의 라디오 방송", "中文电台的夜晚", long]) {
                        let tags = &mut item.track.metadata;
                        (tags.title, tags.artist, tags.album) = (Some(words.into()), Some(words.into()), Some(words.into()));
                    }
                }
                let stage = Stage::sized(w, h, ppp);
                for at in [egui::pos2(300.0, 200.0), egui::pos2(60.0, 120.0), egui::pos2(f32::from(w) * 8.0 - 170.0, 80.0)] {
                    let what = format!("{locale}, {w}×{h}, hints {hints}, at {ppp}, empty {empty}, the pointer at {at:?}");
                    gui.ui.pointer = Some(stage.cells.under(at));
                    draw_at(&mut gui, w, h);
                    let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
                    let (out, full) = stage.shot(&gui, Vec::new(), false);
                    let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
                    let parts: Vec<egui::Rect> = parts.all().map(|part| stage.cells.rect(part)).collect();
                    let mut words = 0;
                    for clipped in full.shapes.iter().filter(|clipped| parts.contains(&clipped.clip_rect)) {
                        let egui::Shape::Text(text) = &clipped.shape else { continue };
                        words += 1;
                        let (rect, part) = (egui::Rect::from_min_size(text.pos, text.galley.size()), clipped.clip_rect);
                        let says = text.galley.text();
                        assert!(rect.min.x >= part.min.x - 0.5 && rect.max.x <= part.max.x + 0.5, "{what}: {says:?} in {rect:?}, its part {part:?}");
                        let ink = text.galley.mesh_bounds.translate(text.pos.round_to_pixels(ppp).to_vec2());
                        let whole = ink.min.y >= part.min.y - 0.01 && ink.max.y <= part.max.y + 0.01;
                        assert!(whole, "{what}: the ink of {says:?} is in {ink:?}, its part {part:?}");
                        if text.galley.elided {
                            let last = text.galley.rows.last().and_then(|row| row.row.glyphs.last()).map(|glyph| glyph.chr);
                            assert_eq!(last, Some('…'), "{what}: {says:?} is cut");
                        }
                    }
                    assert!(words > 12, "{what}: {words} lines of words");
                    let mut controls = out.spots.iter().filter(|(_, act)| the_frames(act));
                    assert!(controls.all(|(rect, _)| parts.iter().any(|part| part.expand(0.01).contains_rect(*rect))), "{what}: each control in its part");
                }
            }
        }
    }
}

// ── The rooms drawn by egui: Files, the lists, the walls, albums, Search ───

/// The room in cells inside the egui frame, which only a test asks for: the
/// oracle a room's face is held to, control for control.
const CELLS_ROOM: Faces = Faces { room: false, ..FRAME };

/// The slot of the room up, as the last frame laid it out.
fn slot_of(gui: &Gui) -> &middle::RoomSlot {
    gui.middle.mark.as_ref().and_then(|mark| mark.room.as_ref()).expect("a room drawn by egui")
}

/// The room as the last frame laid it out: its part, its geometry, and its
/// window on the list.
fn laid_out(gui: &Gui) -> (Rect, Geom, Option<(usize, usize)>) {
    let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
    let slot = slot_of(gui);
    (parts.room.expect("the room's part"), slot.geom, slot.window)
}

/// How many rows, or on a wall cards, the last frame put on view.
fn on_view(gui: &Gui) -> usize {
    let slot = slot_of(gui);
    let rows = slot.window.map_or(0, |(_, visible)| visible);
    slot.wall.as_ref().map_or(rows, |page| page.visible.len())
}

/// What the room's paint is clipped to: its part, and round a wall the column
/// of the nav's air at its left too, where the tile of a card reaches.
fn room_paint(stage: &Stage, gui: &Gui) -> egui::Rect {
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    let part = mark.parts.room.expect("the room's part");
    let air = u16::from(mark.face == Some(middle::Room::Wall));
    stage.cells.rect(Rect { x: part.x - air, width: part.width + air, ..part })
}

/// A point on the name of the room's row `k`, clear of its verbs; on a wall,
/// the middle of its card `k`, as the last turn drew it.
fn on_room_row(gui: &Gui, k: usize) -> egui::Pos2 {
    if let Some((card, _)) = gui.chrome.spots.iter().find(|(_, act)| *act == Act::AlbCell(k)) {
        return slot_of(gui).cells.rect(*card).center();
    }
    let (_, at, _) = laid_out(gui);
    egui::pos2(at.left + 100.0, at.rows.min.y + 20.0 * k as f32 + 10.0)
}

/// The middle of verb `j` on the room's row `k`: play now, add next, add to
/// the end and the sheet, each 20 points wide and 4 apart, the last ending 2
/// in from the row's end, which is 10 in from the room's right.
fn on_room_verb(gui: &Gui, k: usize, j: usize) -> egui::Pos2 {
    let (_, at, _) = laid_out(gui);
    let end = at.right - 10.0 - 2.0 - 24.0 * (3 - j) as f32;
    egui::pos2(end - 10.0, at.rows.min.y + 20.0 * k as f32 + 10.0)
}

/// A point on the room's thumb, over the third row, while its list stands at
/// the top.
fn on_room_thumb(gui: &Gui) -> egui::Pos2 {
    let (_, at, _) = laid_out(gui);
    egui::pos2(at.right - 3.0, at.rows.min.y + 40.0)
}

/// What verb `j` of a song's row does to the entry at `index`.
fn row_verb(j: usize, index: usize) -> Act {
    match j {
        0 => Act::PaneRow(List::Files, index, RowVerb::Now),
        1 => Act::PaneRow(List::Files, index, RowVerb::Next),
        2 => Act::PaneRow(List::Files, index, RowVerb::Queue),
        _ => Act::More(Tab::Files, index),
    }
}

/// Whether `act` is one that a press on a control of a room egui draws
/// works, Files', a list room's, a wall's, an album's page's or Search's.
fn the_rooms(act: &Act) -> bool {
    matches!(
        act,
        Act::BarBack
            | Act::BarFilter
            | Act::BarClear
            | Act::BarPlay
            | Act::BarQueueAll
            | Act::BarShuffle
            | Act::PaneRow(List::Files | List::Library | List::AlbumTracks | List::Search, ..)
            | Act::More(Tab::Files | Tab::Library | Tab::Search, _)
            | Act::ScrollTo(List::Files | List::Library | List::AlbumTracks | List::Search, _)
            | Act::EditQuery
            | Act::Chip(_)
            | Act::SearchBack
            | Act::Yt(_)
            | Act::Mood(_)
            | Act::LibBack
            | Act::LibJump(_)
            | Act::AlbCell(_)
            | Act::AlbPage(_)
            | Act::AlbJump(_)
            | Act::GenreSource(_)
            | Act::SrvRetry
            | Act::SrvAdd
    )
}

/// The entry of the room's list `act` works on, where it works on one: a
/// wall's card by its place on the page.
fn entry_of(act: &Act) -> Option<usize> {
    match act {
        Act::PaneRow(List::Files | List::Library | List::AlbumTracks | List::Search, index, _)
        | Act::More(Tab::Files | Tab::Library | Tab::Search, index)
        | Act::AlbCell(index) => Some(*index),
        _ => None,
    }
}

/// The entries whose rows, or cards, `acts` open.
fn rows_in(acts: &[Act]) -> BTreeSet<usize> {
    let opens = |act: &Act| match act {
        Act::PaneRow(List::Files | List::Library | List::AlbumTracks | List::Search, index, RowVerb::Open) | Act::AlbCell(index) => Some(*index),
        _ => None,
    };
    acts.iter().filter_map(opens).collect()
}

/// `acts` by name: those that work on no entry, and those of the entries in
/// `both`.
fn by_name(acts: &[Act], both: &BTreeSet<usize>) -> BTreeSet<String> {
    acts.iter().filter(|act| entry_of(act).is_none_or(|index| both.contains(&index))).map(|act| format!("{act:?}")).collect()
}

/// The room's controls off its rows among `controls`, by name, as they are
/// read: line by line from the top, each line from the left. The cells'
/// scroll bar is none of them.
fn as_read(controls: &[(Rect, Act)], room: Rect) -> Vec<String> {
    let scrolls = |act: &Act| matches!(act, Act::ScrollBy(..) | Act::ScrollTo(..));
    let off_the_rows = |(rect, act): &&(Rect, Act)| room.intersection(*rect) == *rect && entry_of(act).is_none() && !scrolls(act);
    let mut read: Vec<&(Rect, Act)> = controls.iter().filter(off_the_rows).collect();
    read.sort_by_key(|(rect, _)| (rect.y, rect.x));
    read.into_iter().map(|(_, act)| format!("{act:?}")).collect()
}

/// Where the keyboard's cursor stands in the list of the room up, or on a
/// wall's page, while it holds it.
fn cursor_held(gui: &Gui) -> Option<usize> {
    let wall = albums::wall_ref(gui);
    let view = match gui.middle.mark.as_ref().and_then(|mark| mark.face)? {
        middle::Room::Files => &gui.files_view,
        middle::Room::Lists => &gui.library.view,
        middle::Room::Album => &wall.tracks,
        middle::Room::Search => &gui.search_view,
        middle::Room::Wall => return wall.held.then_some(wall.cursor),
    };
    view.shown(gui.app.pane().state.selected())
}

/// The room egui draws in `state` offers the controls its cells offer there,
/// and each does what theirs does, the pointer on the row of the pane's
/// entry `pointer`, or the card at that place on a wall's page, in both. The
/// Gui drawn by the window's loop (a turn: the frame, its pass and the
/// duties) is held to the same Gui drawn with the room in cells.
///
/// - What the dumps say a press works on each of the room's controls is what
///   the cells' registry works on theirs: those off the rows, and the rows'
///   for the entries both draw. The cells draw every row the room does, and
///   more; their scroll bar and the thumb are apart.
/// - Those off the rows stand in one order in both, line by line.
/// - A press on each of those, and on each row or card, gives its act, heard
///   by the pass.
/// - A right press on each row the room shows works what a right press on
///   that row's cells works: a song's sheet, which the duties open, and
///   nothing on a folder, an artist, a genre, an album's card or `..`.
///
/// The queue is folded, so neither face's lines give way.
fn same_controls(what: &str, state: &dyn Fn() -> Gui, pointer: Option<usize>) {
    let right = egui::PointerButton::Secondary;
    let stage = Stage::new();
    let (mut gui, mut cells) = (state(), state());
    for gui in [&mut gui, &mut cells] {
        gui.queue_open = false;
    }
    cells.chrome.forced = Some(CELLS_ROOM);
    stage.turn(&mut gui, Vec::new());
    let (room, _, window) = laid_out(&gui);
    assert!(window.is_none_or(|(first, _)| first == 0), "{what}: the list from its top: {window:?}");
    let inside = |rect: &Rect| room.intersection(*rect) == *rect;
    let offers = |gui: &Gui| -> Vec<Act> { gui.chrome.spots.iter().filter(|(rect, _)| inside(rect)).map(|(_, act)| act.clone()).collect() };
    // The row an entry stands on: not its place in the pane where the list's
    // `..` is hidden, nor where a class of Search's switched off is.
    let listed: Vec<usize> = rows_in(&offers(&gui)).into_iter().collect();
    let row_of = |index: usize| listed.iter().position(|entry| *entry == index).expect("a row on view");
    if let Some(index) = pointer {
        let at = on_room_row(&gui, row_of(index));
        gui.ui.pointer = Some(stage.cells.under(at));
        for _ in 0..2 {
            stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
        }
    }
    let shown = offers(&gui);

    // The same Gui with the room in cells, the pointer on the same row: on
    // its name, or on the card's cover.
    draw(&mut cells);
    let opener = |(rect, act): &(Rect, Act)| {
        let index = rows_in(std::slice::from_ref(act)).first().copied()?;
        let x = if matches!(act, Act::AlbCell(_)) { rect.x + 2 } else { room.x + 10 };
        Some((index, Position { x, y: rect.y }))
    };
    let rows: BTreeMap<usize, Position> = cells.ui.clicks_since(Mark::default()).iter().filter_map(opener).collect();
    let row = |index: usize| rows[&index];
    cells.ui.pointer = pointer.map(row);
    draw(&mut cells);
    let scroll_bar = |act: &Act| matches!(act, Act::ScrollBy(..) | Act::ScrollTo(..));
    let oracle: Vec<Act> = room.positions().filter_map(|at| cells.ui.hit(at)).filter(|act| !scroll_bar(act)).collect();

    // The room drew a row for each entry on view, and a song's verbs where
    // the pointer offers them: no pick, and not on the cursor's row.
    assert_eq!(rows_in(&shown).len(), on_view(&gui), "{what}: the rows on view");
    let song = |index: usize| matches!(gui.app.pane().entries.get(index), Some(Entry::Track { .. }));
    let offered = pointer.is_some_and(|index| song(index) && gui.app.capture.is_none() && cursor_held(&gui) != Some(index));
    let verbs = shown.iter().filter(|act| matches!(act, Act::PaneRow(_, _, RowVerb::Now))).count();
    assert_eq!(verbs, usize::from(offered), "{what}: a song's verbs");
    let both: BTreeSet<usize> = rows_in(&shown).intersection(&rows_in(&oracle)).copied().collect();
    assert_eq!(both, rows_in(&shown), "{what}: the cells draw every row the room does");
    assert_eq!(by_name(&shown, &both), by_name(&oracle, &both), "{what}: the room's controls, then the cells'");
    let read = as_read(&gui.chrome.spots, room);
    assert_eq!(read, as_read(cells.ui.clicks_since(Mark::default()), room), "{what}: in one order, the room's, then the cells'");

    let part = stage.cells.rect(room);
    let controls = stage.pass(&gui, Vec::new()).spots;
    let off_the_rows = controls.iter().filter(|(rect, act)| part.contains_rect(*rect) && entry_of(act).is_none());
    let rows_own = controls.iter().filter(|(_, act)| !rows_in(std::slice::from_ref(act)).is_empty());
    let on_its_row = |act: &Act| on_room_row(&gui, row_of(entry_of(act).expect("a row's")));
    let presses = off_the_rows.map(|(rect, act)| (rect.center(), act)).chain(rows_own.map(|(_, act)| (on_its_row(act), act)));
    for (at, act) in presses {
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
        let heard = stage.pass(&gui, vec![button(at, egui::PointerButton::Primary, true), button(at, egui::PointerButton::Primary, false)]);
        assert_eq!(heard.presses, [(at, Some(act.clone()))], "{what}: a press on {act:?}");
    }
    for index in both {
        let at = on_room_row(&gui, row_of(index));
        let (_, contexts, _) = stage.press(&mut gui, at, right);
        let sheet = cells.ui.hit_context(row(index));
        assert_eq!(contexts, [(at, sheet.clone())], "{what}: a right press on row {index}");
        assert_eq!(gui.actions.sheet.is_some(), sheet.is_some(), "{what}: row {index}'s sheet, opened by the duties");
        gui.act(Act::SheetClose);
    }
}

/// `n` more songs in the folder [`door_gui`] stands on, "Track 00.mp3" on.
fn more_songs(gui: &mut Gui, n: usize) {
    let song = |i: usize| {
        let name = format!("Track {i:02}.mp3");
        let metadata = TrackMetadata { duration: Some(200.0), ..TrackMetadata::default() };
        Entry::Track { label: name.clone(), track: Box::new(Track { filepath: format!("Music/Daft Punk/{name}"), metadata }) }
    };
    let mut entries = gui.app.files.entries.clone();
    entries.extend((0..n).map(song));
    gui.app.files.set(entries);
}

/// Files' room drawn by egui offers the controls the cells' Files offers,
/// state by state, and each does what the cells' does there: Main's folder
/// with Add from YouTube's door, the top, a one-library server's top, the
/// filter open, a filter kept, a folder with no songs, a pick armed with the
/// pointer on a song, a song under the pointer, the keyboard's cursor under
/// it, a connect out, a server that would not answer, none saved, and a list
/// longer than the room ([`same_controls`]; the room shows 16 rows where the
/// cells show 20). Guards a control the room forgot or invented, and a view
/// that maps the model wrong: a back, a door, a cursor or a window the cells
/// do not draw.
#[test]
fn the_rooms_controls_are_the_cells_controls_state_by_state() {
    let _en = crate::setup::tests::in_locale("en");
    type State = fn() -> Gui;
    // What stands, the Gui it stands in, and the entry the pointer is on.
    let states: [(&str, State, Option<usize>); 13] = [
        ("Main", door_gui, None),
        ("the top", || frame_gui(3), None),
        (
            "a one-library server's top",
            || {
                let mut gui = frame_gui(3);
                gui.app.libraries = vec!["music".into()];
                gui.app.path = "music".into();
                gui
            },
            None,
        ),
        (
            "the filter open",
            || {
                let mut gui = frame_gui(3);
                gui.app.files.apply_filter("night".into());
                gui.app.filtering = true;
                gui
            },
            None,
        ),
        (
            "a filter kept",
            || {
                let mut gui = frame_gui(3);
                gui.app.files.apply_filter("i".into());
                gui
            },
            None,
        ),
        (
            "no songs",
            || {
                let mut gui = frame_gui(3);
                let folder = |name: &str| Entry::Dir { label: name.into(), path: format!("music/{name}") };
                gui.app.files.set(vec![folder("Ambient"), folder("Jazz")]);
                gui
            },
            None,
        ),
        (
            "a pick, the pointer on a song",
            || {
                let mut gui = door_gui();
                gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
                gui
            },
            Some(3),
        ),
        ("a song under the pointer", door_gui, Some(4)),
        (
            "the cursor's row under the pointer",
            || {
                let mut gui = door_gui();
                gui.app.files.state.select(Some(4));
                gui.files_view.pick_up();
                gui
            },
            Some(4),
        ),
        (
            "a connect out",
            || {
                let mut gui = frame_gui(3);
                (gui.app.connected, gui.app.connecting) = (false, true);
                gui
            },
            None,
        ),
        (
            "a server that would not answer",
            || {
                let mut gui = frame_gui(3);
                gui.app.connected = false;
                gui
            },
            None,
        ),
        (
            "no server saved",
            || {
                let mut gui = frame_gui(3);
                gui.app.connected = false;
                gui.app.session.server.clear();
                gui.app.session.server_id.clear();
                gui
            },
            None,
        ),
        (
            "a list longer than the room",
            || {
                let mut gui = door_gui();
                more_songs(&mut gui, 30);
                gui
            },
            None,
        ),
    ];
    for (what, state, pointer) in states {
        same_controls(what, &state, pointer);
    }
}

/// A peer at the page `arrive` goes to, egui's, `jobs` known of its copies.
fn peers_gui(arrive: impl Fn(&mut Gui), jobs: &[PluginJob]) -> Gui {
    let mut gui = keeping::peer_gui();
    gui.chrome.forced = Some(FRAME);
    arrive(&mut gui);
    draw(&mut gui);
    keeping::land_lookups(&mut gui, jobs);
    gui
}

/// A peer's folder of two folders and three songs, each with a copy but the
/// first folder: one on its way, a song kept, one waiting and one refused.
fn marked_folder(gui: &mut Gui) {
    let mut entries = vec![Entry::Parent, keeping::dir("peerlib/Boukmanflow/Borrowed Tapes"), keeping::dir("peerlib/Boukmanflow/Harbour Lights")];
    entries.extend(keeping::tapes(None).iter().map(keeping::file_row));
    keeping::files_at(gui, "peerlib/Boukmanflow", entries);
}

/// What is known of the copies of [`marked_folder`]'s rows, and `own` of the
/// folder's.
fn marked_jobs(own: Option<JobMark>) -> Vec<PluginJob> {
    let none = serde_json::Value::Null;
    let mut jobs = vec![
        keeping::job(72, "folder:peerlib/boukmanflow/harbour lights", Some("folder"), "running", 1, none.clone()),
        keeping::job(73, "text:rooftop cypher", None, "done", 1, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } })),
        keeping::job(74, "text:late train verse", None, "queued", 4, none.clone()),
        keeping::job(75, "text:corner store loop", None, "failed", 1, none),
    ];
    jobs.extend(own.map(keeping::folder_job));
    jobs
}

/// A page of a peer's that its copies show on.
#[derive(Clone, Copy)]
struct PeersPage {
    what: &'static str,
    /// The way there, all of it landed.
    up: keeping::Step,
    /// What the page's own copy is of, its scope and its key, where line one
    /// has a spot for Keep a copy's word or for how that copy stands.
    own: Option<(&'static str, &'static str)>,
}

/// One of each kind: a folder, an album, an artist's wall, and the lists whose
/// songs alone have copies, Recent's, a genre's and a search's.
fn peers_pages() -> [PeersPage; 6] {
    [
        PeersPage { what: "a folder", up: marked_folder, own: Some(("folder", "folder:peerlib/boukmanflow")) },
        PeersPage {
            what: "an album",
            up: |gui| keeping::album_page(gui, keeping::tapes_node(AlbumCredit::Known("Boukmanflow".into())), keeping::tapes(Some("Boukmanflow"))),
            own: Some(("album", "album:boukmanflow|borrowed tapes")),
        },
        PeersPage {
            what: "an artist's wall",
            up: |gui| keeping::artist_wall(gui, "Boukmanflow", keeping::bouk_wall()),
            own: Some(("artist", "artist:boukmanflow")),
        },
        PeersPage {
            what: "Recent",
            up: |gui| {
                gui.act(Act::Nav(RECENT_NAV));
                land(gui, LibraryData::Tracks(keeping::tapes(None)));
            },
            own: None,
        },
        PeersPage {
            what: "a genre",
            up: |gui| {
                gui.active = GENRES_NAV;
                let asked = gui.app.open_library_node(LibraryNode::Genre("Boom Bap".into(), GenreSource::default()), true);
                gui.pend(asked);
                land(gui, LibraryData::Tracks(keeping::tapes(None)));
            },
            own: None,
        },
        PeersPage {
            what: "a search's titles",
            up: |gui| {
                searches::type_search(gui, "moon");
                searches::key(gui, KeyCode::Enter);
                searches::land(gui, "moon", searches::hits([1, 1, 3, 2, 0]));
                searches::open(gui, 2);
            },
            own: None,
        },
    ]
}

/// The copy under `key` of all that `scope` names, standing at `mark`.
fn copy_of(scope: &str, key: &str, mark: JobMark) -> PluginJob {
    let mut job = keeping::folder_job(mark);
    (job.key, job.params.scope) = (Some(key.into()), Some(scope.into()));
    job
}

/// What is known of the copies of what stands on [`peers_pages`]: those of
/// [`marked_jobs`], one of an album on its way, one of a song found waiting,
/// and `own` of the page's.
fn peers_jobs(page: &PeersPage, own: Option<JobMark>) -> Vec<PluginJob> {
    let none = serde_json::Value::Null;
    let mut jobs = marked_jobs(None);
    jobs.push(keeping::job(76, "album:boukmanflow|harbour lights", Some("album"), "running", 1, none.clone()));
    jobs.push(keeping::job(77, "text:song 01", None, "queued", 1, none));
    jobs.extend(page.own.zip(own).map(|((scope, key), mark)| copy_of(scope, key, mark)));
    jobs
}

/// The rows of the list egui draws, while the room up has some.
fn rows_up(gui: &Gui) -> Option<Rows<'_>> {
    use crate::gui::browse::egui_view::Body;
    use crate::gui::middle::egui_view::RoomView;
    use crate::gui::search::egui_view::Body as Found;
    let body = match middle::view(gui)?.room? {
        RoomView::Files(view) => view.body,
        RoomView::Lists(view) => view.body,
        RoomView::Album(view) => view.body,
        RoomView::Search(view) => {
            let Found::Rows(rows, _) = view.body else { return None };
            return Some(rows);
        }
        RoomView::Wall(_) => return None,
    };
    let Body::Rows(rows) = body else { return None };
    Some(rows)
}

/// How the copies of the rows on view, or of a wall's cards, stand, as egui
/// draws them.
fn marks_up(gui: &Gui) -> Vec<Option<JobMark>> {
    use crate::gui::albums::egui_view::WallBody;
    use crate::gui::middle::egui_view::RoomView;
    match middle::view(gui).and_then(|view| view.room) {
        Some(RoomView::Wall(view)) => match view.body {
            WallBody::Cards(cards) => cards.marks,
            _ => Vec::new(),
        },
        _ => rows_up(gui).map(|rows| rows.marks).unwrap_or_default(),
    }
}

/// The spot of the page up, as egui draws it.
fn spot_up(gui: &Gui) -> Option<HeadSpot> {
    use crate::gui::middle::egui_view::RoomView;
    match middle::view(gui)?.room? {
        RoomView::Files(view) => view.head?.spot,
        RoomView::Album(view) => view.spot,
        RoomView::Wall(view) => view.head?.spot,
        _ => None,
    }
}

/// A peer's Files, drawn by egui, offers the controls the cells' offers, state
/// by state, and each does what the cells' does there: the top of a peer with
/// two libraries, a library's top, a folder with Keep a copy's word, with
/// each of the nine ways its own copy may stand, with a gate closed since its
/// word stood and one closed before it; a folder listing, one with nothing in
/// it, the filter open, kept, and one that leaves nothing; a pick armed; a
/// song and a folder under the pointer, its row held by the keyboard; a
/// connect out and a peer that would not answer; and a folder longer than the
/// room. The word is a control in both where its press works, in one place in
/// the order, and in neither where it does not stand. Guards a peer's control
/// egui forgot or has where the cells have none.
#[test]
fn a_peers_files_controls_are_the_cells_controls_state_by_state() {
    let _en = crate::setup::tests::in_locale("en");
    let folder = |own: Option<JobMark>| move || peers_gui(marked_folder, &marked_jobs(own));
    let gate = |gui: &mut Gui, on: bool| gui.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = on;
    for (mark, _) in keeping::MARKS {
        same_controls(&format!("a peer's folder, {mark:?}"), &folder(Some(mark)), None);
    }
    // A Gui from the folder with its word, and what is done to it.
    let then = |act: &'static dyn Fn(&mut Gui)| {
        move || {
            let mut gui = peers_gui(marked_folder, &marked_jobs(None));
            act(&mut gui);
            gui
        }
    };
    let top = || {
        let libraries = |gui: &mut Gui| {
            gui.app.libraries = vec!["peerlib".into(), "tapes".into()];
            keeping::files_at(gui, "", vec![keeping::dir("peerlib"), keeping::dir("tapes")]);
        };
        peers_gui(libraries, &[])
    };
    let library = || peers_gui(|gui| keeping::files_at(gui, "peerlib", vec![keeping::dir("peerlib/Boukmanflow"), keeping::dir("peerlib/Color Out")]), &[]);
    let closed_since = move || {
        let mut gui = peers_gui(marked_folder, &marked_jobs(None));
        gate(&mut gui, false);
        gui
    };
    let closed_before = |own: Option<JobMark>| {
        move || {
            peers_gui(
                |gui| {
                    gate(gui, false);
                    marked_folder(gui);
                },
                &marked_jobs(own),
            )
        }
    };
    let long = || {
        let song = |i: usize| {
            let mut song = keeping::tapes(None)[0].clone();
            song.filepath = format!("peerlib/Boukmanflow/Big/{i:02}.mp3");
            keeping::file_row(&song)
        };
        peers_gui(|gui| keeping::files_at(gui, "peerlib/Boukmanflow/Big", std::iter::once(Entry::Parent).chain((0..40).map(song)).collect()), &[])
    };
    type State<'a> = (&'a str, &'a dyn Fn() -> Gui, Option<usize>);
    let states: [State; 18] = [
        ("the word", &folder(None), None),
        ("the top of two libraries", &top, None),
        ("a library's top", &library, None),
        ("the gate closed since", &closed_since, None),
        ("the gate closed before", &closed_before(None), None),
        ("a copy under way, the gate closed before", &closed_before(Some(JobMark::Copying)), None),
        ("a folder listing", &then(&|gui| (gui.app.files.loading, _) = (true, gui.app.files.set(Vec::new()))), None),
        ("nothing in it", &then(&|gui| gui.app.files.set(Vec::new())), None),
        ("only the way out", &then(&|gui| gui.app.files.set(vec![Entry::Parent])), None),
        ("the filter open", &then(&|gui| (gui.app.filtering, _) = (true, gui.app.files.apply_filter("o".into()))), None),
        ("a filter kept", &then(&|gui| gui.app.files.apply_filter("late".into())), None),
        ("a filter that leaves nothing", &then(&|gui| gui.app.files.apply_filter("zzz".into())), None),
        ("a pick, the pointer on a song", &then(&|gui| gui.app.capture = Some(Capture::Sonic(SonicSide::Start))), Some(3)),
        ("a marked song under the pointer", &folder(None), Some(3)),
        (
            "the cursor on it",
            &then(&|gui| {
                gui.app.files.state.select(Some(3));
                gui.files_view.pick_up();
            }),
            Some(3),
        ),
        ("a connect out", &then(&|gui| (gui.app.connected, gui.app.connecting) = (false, true)), None),
        ("a peer that would not answer", &then(&|gui| gui.app.connected = false), None),
        ("a folder longer than the room", &long, Some(5)),
    ];
    for (what, state, pointer) in states {
        same_controls(&format!("a peer's Files, {what}"), state, pointer);
    }
}

/// Inside the genre ambient, `n` songs in it.
fn genre_gui(n: usize) -> Gui {
    let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
    gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
    land(&mut gui, songs(n));
    gui
}

/// Forty artists on a server with mood scores, asked for again under a mood:
/// the opener, the moods' strip and its clear, and the letters under it.
fn strips_gui() -> Gui {
    let mut gui = list_gui(ARTISTS_NAV, artists(40));
    relaxed(&mut gui, ARTISTS_NAV);
    gui
}

/// A list room drawn by egui offers the controls the cells' room offers,
/// state by state, and each does what the cells' does there
/// ([`same_controls`]): each of the six at its list on a server without mood
/// scores and with them, where Artists, Recent and Rated have the Filters'
/// opener; forty artists with their letters, the pointer on one, and under a
/// mood with its strip over the letters, every one of the 27 landing where
/// the cells' does; a filter that leaves the letters something to name and
/// one that stands them down; Genres with the filter open, where its switch
/// goes, and kept beside it; a genre's songs, on their way and landed, one
/// under the pointer, under the keyboard's cursor, and filtered away to the
/// lone `..`; a pick armed; a list on its way, one a mood emptied, and one
/// longer than the room; and with no session, whatever was left. Guards a
/// control of these rooms that only the cells have, and a row or a letter an
/// entry off for the `..` a root hides.
#[test]
fn the_list_rooms_controls_are_the_cells_controls_state_by_state() {
    let _en = crate::setup::tests::in_locale("en");
    for nav in LISTS {
        for scores in [false, true] {
            let up = || {
                let mut gui = list_gui(nav, listed(nav));
                gui.app.capabilities.mood_filters = scores;
                gui
            };
            same_controls(&format!("{}, mood scores {scores}", ROOMS[nav].label()), &up, None);
        }
    }
    type State = fn() -> Gui;
    // What stands, the Gui it stands in, and the entry the pointer is on.
    let states: [(&str, State, Option<usize>); 20] = [
        ("forty artists", || list_gui(ARTISTS_NAV, artists(40)), None),
        ("forty artists, the pointer on one", || list_gui(ARTISTS_NAV, artists(40)), Some(4)),
        ("forty artists under a mood", strips_gui, None),
        ("forty artists under a mood, the pointer on one", strips_gui, Some(4)),
        (
            "a filter that leaves all forty",
            || {
                let mut gui = list_gui(ARTISTS_NAV, artists(40));
                gui.app.library.apply_filter("rtist".into());
                gui
            },
            None,
        ),
        (
            "a filter that leaves two",
            || {
                let mut gui = strips_gui();
                gui.app.library.apply_filter("artist".into());
                gui
            },
            None,
        ),
        (
            "Genres, the filter open",
            || {
                let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
                gui.app.library.apply_filter("tech".into());
                gui.app.filtering = true;
                gui
            },
            None,
        ),
        (
            "Genres, a filter kept",
            || {
                let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
                gui.app.library.apply_filter("tech".into());
                gui
            },
            Some(1),
        ),
        (
            "a genre, its songs on their way",
            || {
                let mut gui = list_gui(GENRES_NAV, listed(GENRES_NAV));
                gui.act(Act::PaneRow(List::Library, 2, RowVerb::Open));
                gui
            },
            None,
        ),
        ("a genre's songs, the pointer on the way out", || genre_gui(5), Some(0)),
        ("a genre's song under the pointer", || genre_gui(5), Some(3)),
        (
            "the cursor's row under the pointer",
            || {
                let mut gui = genre_gui(5);
                gui.app.library.state.select(Some(3));
                gui.library.view.pick_up();
                gui
            },
            Some(3),
        ),
        (
            "a filter that leaves only the way out",
            || {
                let mut gui = genre_gui(5);
                gui.app.library.apply_filter("zzz".into());
                gui
            },
            None,
        ),
        (
            "a pick, the pointer on a song",
            || {
                let mut gui = list_gui(RECENT_NAV, songs(5));
                gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
                gui
            },
            Some(2),
        ),
        (
            "Rated under a mood, a song under the pointer",
            || {
                let mut gui = list_gui(RATED_NAV, songs(5));
                relaxed(&mut gui, RATED_NAV);
                gui
            },
            Some(2),
        ),
        (
            "a mood nothing matches",
            || {
                let mut gui = list_gui(RATED_NAV, songs(5));
                relaxed(&mut gui, RATED_NAV);
                land(&mut gui, songs(0));
                gui
            },
            None,
        ),
        (
            "a list on its way",
            || {
                let mut gui = frame_gui(0);
                gui.app.capabilities.mood_filters = true;
                gui.act(Act::Nav(RECENT_NAV));
                gui
            },
            None,
        ),
        ("a list longer than the room", || list_gui(LAST_PLAYED_NAV, songs(60)), Some(7)),
        (
            "a connect out, forty artists left under a mood",
            || {
                let mut gui = strips_gui();
                (gui.app.connected, gui.app.connecting) = (false, true);
                gui
            },
            None,
        ),
        (
            "a server that would not answer, a genre left",
            || {
                let mut gui = genre_gui(5);
                gui.app.connected = false;
                gui
            },
            None,
        ),
    ];
    for (what, state, pointer) in states {
        same_controls(what, &state, pointer);
    }
}

/// A wall and an album's page drawn by egui offer the controls the cells'
/// offer, state by state, and each does what the cells' does there
/// ([`same_controls`]). The Albums room's wall: of one page and of many, on
/// the first, a middle and the last of them, its letters landing where the
/// cells' do; a card under the pointer, and the keyboard's under it; with the
/// Filters' opener, a mood's strip and its clear; a text filter open, kept
/// over the letters and without them, and one that leaves nothing, as a mood
/// does; a pick armed; its list on its way, an empty library; and over key
/// hints with both strips, where the cells hold another row of cards. An
/// artist's, likewise. An album's page, opened from either: its songs on
/// their way, landed, filtered, filtered away to the lone `..`, and none at
/// all; one under the pointer, under the keyboard's cursor, under a pick;
/// and more than the room shows. And with no session, whatever was left.
/// Guards a control only the cells have, a card or a letter a page off, and
/// a press on a card that opens the album beside it.
#[test]
fn the_walls_and_album_pages_controls_are_the_cells_controls_state_by_state() {
    let _en = crate::setup::tests::in_locale("en");
    let scored = |mut gui: Gui| {
        gui.app.capabilities.mood_filters = true;
        gui
    };
    let filtered = |mut gui: Gui, needle: &str| {
        gui.app.library.apply_filter(needle.into());
        gui
    };
    let offline = |mut gui: Gui| {
        gui.app.connected = false;
        gui
    };
    let held = |mut gui: Gui, on: usize| {
        let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
        (wall.cursor, wall.held) = (on, true);
        gui
    };
    let on_page = |mut gui: Gui, page: usize| {
        let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
        wall.page = page;
        gui
    };
    let picking = |mut gui: Gui| {
        gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
        gui
    };
    let mooded = |n: usize| {
        let mut gui = walls_gui(60, None);
        relaxed(&mut gui, ALBUMS_NAV);
        land(&mut gui, lettered(n));
        gui
    };
    let asked = || {
        let mut gui = frame_gui(0);
        gui.act(Act::Nav(ALBUMS_NAV));
        gui
    };
    let his_asked = || {
        let mut gui = walls_gui(3, None);
        gui.act(Act::Nav(ARTISTS_NAV));
        land(&mut gui, LibraryData::Artists(vec!["Vela".into()]));
        gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
        gui
    };
    let typing = || {
        let mut gui = filtered(walls_gui(60, None), "a 0");
        gui.app.filtering = true;
        gui
    };
    let over_hints = || {
        let mut gui = mooded(60);
        gui.config.gui.key_hints = true;
        gui.ui.key_hints = true;
        gui
    };
    let opening = || {
        let mut gui = walls_gui(12, None);
        gui.act(Act::AlbCell(0));
        gui
    };
    let on_a_song = || {
        let mut gui = album_gui(5, None);
        gui.app.library.state.select(Some(3));
        gui.albums.wall.tracks.pick_up();
        gui
    };
    let connecting = || {
        let mut gui = offline(mooded(60));
        gui.app.connecting = true;
        gui
    };
    let none_saved = || {
        let mut gui = offline(walls_gui(12, None));
        gui.app.session.server.clear();
        gui.app.session.server_id.clear();
        gui
    };
    // What stands, the Gui it stands in, and the card or the entry the
    // pointer is on.
    type State<'a> = (&'static str, &'a dyn Fn() -> Gui, Option<usize>);
    let states: [State; 40] = [
        ("three albums, a page of them", &|| walls_gui(3, None), None),
        ("twelve albums, the pointer on a card", &|| walls_gui(12, None), Some(4)),
        ("twelve, the keyboard's card under the pointer", &|| held(walls_gui(12, None), 4), Some(4)),
        ("twelve, moods to filter by", &|| scored(walls_gui(12, None)), None),
        ("sixty albums and their letters", &|| walls_gui(60, None), Some(9)),
        ("sixty, the third page", &|| on_page(walls_gui(60, None), 2), Some(0)),
        ("sixty, the last page", &|| on_page(scored(walls_gui(57, None)), 99), Some(6)),
        ("sixty under a mood", &|| mooded(60), Some(5)),
        ("sixty under a mood, a row short of the cells'", &over_hints, Some(1)),
        ("a pick over the wall", &|| picking(walls_gui(60, None)), Some(1)),
        ("the filter open", &typing, None),
        ("a filter that leaves all sixty", &|| filtered(walls_gui(60, None), "vela"), None),
        ("a filter that leaves three", &|| filtered(walls_gui(60, None), "a 0"), Some(2)),
        ("a filter that leaves none", &|| filtered(scored(walls_gui(60, None)), "no such album"), None),
        ("a mood nothing matches", &|| mooded(0), None),
        ("an empty library", &|| walls_gui(0, None), None),
        ("the albums on their way", &asked, None),
        ("the same where moods are offered", &|| scored(asked()), None),
        ("an artist's twelve", &|| walls_gui(12, Some("Vela")), Some(3)),
        ("an artist's sixty", &|| scored(walls_gui(60, Some("Vela"))), None),
        ("an artist's card held", &|| held(walls_gui(12, Some("Vela")), 0), None),
        ("an artist's last page", &|| on_page(walls_gui(12, Some("Vela")), 1), Some(1)),
        ("a filter that leaves none of his", &|| filtered(walls_gui(12, Some("Vela")), "no such album"), None),
        ("an artist with none", &|| walls_gui(0, Some("Vela")), None),
        ("an artist's on their way", &his_asked, None),
        ("an album, its songs on their way", &opening, None),
        ("an album, the pointer on the way out", &|| album_gui(5, None), Some(0)),
        ("a song under the pointer", &|| album_gui(5, None), Some(3)),
        ("the cursor's song under the pointer", &on_a_song, Some(3)),
        ("an album from an artist's wall", &|| album_gui(5, Some("Vela")), Some(2)),
        ("a filter that leaves one song", &|| filtered(album_gui(5, None), "song 03"), Some(1)),
        ("a filter that leaves only the way out", &|| filtered(album_gui(5, None), "zzz"), None),
        ("an album with no songs", &|| album_gui(0, None), None),
        ("a pick, the pointer on a song", &|| picking(album_gui(5, None)), Some(2)),
        ("an album longer than the room", &|| album_gui(60, None), Some(7)),
        ("a connect out, the wall left under a mood", &connecting, None),
        ("a server that would not answer, a wall left", &|| offline(walls_gui(60, None)), None),
        ("the same, an album left", &|| offline(album_gui(5, None)), None),
        ("the same, an artist's wall left", &|| offline(walls_gui(12, Some("Vela"))), None),
        ("no server saved", &none_saved, None),
    ];
    for (what, state, pointer) in states {
        same_controls(what, state, pointer);
    }
}

/// "moon" searched on the session's own server, so many hits of each class
/// landed in the menu's order, both of the room's hands down, the frame and
/// its room egui's.
fn search_gui(counts: [usize; 5]) -> Gui {
    let mut gui = searches::landed(counts);
    searches::key(&mut gui, KeyCode::Esc);
    gui.chrome.forced = Some(FRAME);
    gui
}

/// [`search_gui`] inside the class at the menu's row `class`, or inside what
/// `then` opens from there.
fn search_drill(class: usize, then: fn(&mut Gui)) -> Gui {
    let mut gui = search_gui([2, 3, 30, 2, 2]);
    searches::open(&mut gui, class);
    then(&mut gui);
    gui
}

/// The first artist of the hits opened, his three albums landed.
fn his_albums(gui: &mut Gui) {
    searches::open(gui, 1);
    let rows = [("Cassini", 2019), ("Huygens", 2021), ("Titan", 2022)].map(|(name, year)| searches::album_row(name, &["Artist 00"], Some(year)));
    searches::land_drill(gui, searches::albums_of(serde_json::json!(rows)));
}

/// The album on the first row under `..` opened, its four songs landed.
fn its_songs(gui: &mut Gui) {
    searches::open(gui, 1);
    let rows: Vec<_> = (1..=4).map(|i| searches::song_row(&format!("Song {i}"), "Vela", None, Some(i))).collect();
    searches::land_drill(gui, searches::songs_of(rows.into()));
}

/// Search drawn by egui offers the controls the cells' offers, state by state,
/// and each does what the cells' does there ([`same_controls`]): before any
/// search, the box open and shut; one out, one that failed and one that found
/// nothing; the class menu, with one of its classes under the pointer, under
/// the keyboard's cursor, and with classes switched off at its top, in its
/// middle and altogether; the chips' hand up; the next search being typed over
/// the last one's rows; a pick armed, its banner over the room; inside each
/// class, the pointer on a hit, on the way out and on the cursor's own, and a
/// class longer than the room; an artist on his way, come, come with nothing
/// and not come, an album of his and one out of the hits; and with no session,
/// whatever was left. Guards a chip, a way back or a box that only the cells
/// have, and a class that opens the one hidden over it.
#[test]
fn searchs_controls_are_the_cells_controls_state_by_state() {
    let _en = crate::setup::tests::in_locale("en");
    let menu = || search_gui([2, 3, 30, 2, 2]);
    let off = |classes: &[usize]| {
        let mut gui = menu();
        for class in classes {
            gui.act(Act::Chip(*class));
        }
        gui
    };
    let asked_nothing = || {
        let mut gui = searches::stage();
        gui.chrome.forced = Some(FRAME);
        gui.act(Act::Nav(SEARCH_NAV));
        gui
    };
    let typing = |mut gui: Gui, words: &str| {
        searches::type_search(&mut gui, words);
        gui
    };
    let out = || {
        let mut gui = typing(menu(), "light");
        searches::key(&mut gui, KeyCode::Enter);
        gui
    };
    let failed = || {
        let mut gui = out();
        let (seq, generation) = (gui.app.search_seq, gui.app.session_gen());
        gui.app.apply_event(News::SearchFailed { query: "light".into(), seq, generation, why: "could not reach server".into() });
        gui
    };
    let pressed = |mut gui: Gui, keys: &[KeyCode]| {
        for code in keys {
            searches::key(&mut gui, *code);
        }
        gui
    };
    let picking = |mut gui: Gui| {
        gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
        gui
    };
    let away = |mut gui: Gui, connecting: bool| {
        (gui.app.connected, gui.app.connecting) = (false, connecting);
        gui
    };
    let none_saved = || {
        let mut gui = away(menu(), false);
        gui.app.session.server.clear();
        gui.app.session.server_id.clear();
        gui
    };
    let nobody = |gui: &mut Gui| {
        searches::open(gui, 1);
        searches::land_drill(gui, searches::albums_of(serde_json::json!([])));
    };
    let lost = |gui: &mut Gui| {
        searches::open(gui, 1);
        gui.app.apply_event(News::Error("server error 500".into()));
    };
    // What stands, the Gui it stands in, and the pane's entry the pointer is
    // on.
    type State<'a> = (&'static str, &'a dyn Fn() -> Gui, Option<usize>);
    let states: [State; 35] = [
        ("nothing asked, the box open", &asked_nothing, None),
        ("nothing asked, the box shut", &|| pressed(asked_nothing(), &[KeyCode::Esc]), None),
        ("a search out", &out, None),
        ("a search that failed", &failed, None),
        ("a search that found nothing", &|| search_gui([0; 5]), None),
        ("the menu", &menu, Some(1)),
        ("the cursor's class under the pointer", &|| pressed(menu(), &[KeyCode::Down, KeyCode::Down]), Some(1)),
        ("a class off in the middle, the pointer under it", &|| off(&[1]), Some(2)),
        ("the first class off", &|| off(&[0]), Some(1)),
        ("two off, the cursor on the last", &|| pressed(off(&[1, 3]), &[KeyCode::Down, KeyCode::PageDown]), Some(4)),
        ("every class off", &|| off(&[0, 1, 2, 3, 4]), None),
        ("the chips' hand up", &|| pressed(off(&[1]), &[KeyCode::Right]), None),
        ("the next search typed over the menu", &|| typing(menu(), "light"), Some(2)),
        ("a pick over the menu", &|| picking(menu()), Some(2)),
        ("a pick over the open box", &|| picking(typing(menu(), "li")), None),
        ("thirty titles, the pointer on one", &|| search_drill(2, |_| {}), Some(7)),
        ("thirty titles, on the way out", &|| search_drill(2, |_| {}), Some(0)),
        ("the cursor's title under the pointer", &|| pressed(search_drill(2, |_| {}), &[KeyCode::Down, KeyCode::Down, KeyCode::Down]), Some(2)),
        ("a pick, the pointer on a title", &|| picking(search_drill(2, |_| {})), Some(2)),
        ("the next search typed over titles", &|| typing(search_drill(2, |_| {}), "light"), Some(3)),
        ("the files", &|| search_drill(3, |_| {}), Some(1)),
        ("the lyrics", &|| search_drill(4, |_| {}), Some(2)),
        ("the artists", &|| search_drill(0, |_| {}), Some(1)),
        ("an artist on his way", &|| search_drill(0, |gui| searches::open(gui, 1)), None),
        ("his albums", &|| search_drill(0, his_albums), Some(2)),
        ("an artist with none", &|| search_drill(0, nobody), None),
        ("an artist who did not come", &|| search_drill(0, lost), None),
        ("an album of his, its songs on their way", &|| search_drill(0, |gui| { his_albums(gui); searches::open(gui, 1) }), None),
        ("its songs", &|| search_drill(0, |gui| { his_albums(gui); its_songs(gui) }), Some(2)),
        ("an album out of the hits", &|| search_drill(1, its_songs), Some(4)),
        ("a connect out, a class left", &|| away(search_drill(2, |_| {}), true), None),
        ("a server that would not answer, an album left", &|| away(search_drill(1, its_songs), false), None),
        ("the same, the box left open", &|| away(typing(menu(), "light"), false), None),
        ("the same, the hand left on a chip", &|| away(pressed(menu(), &[KeyCode::Right]), false), None),
        ("no server saved", &none_saved, None),
    ];
    for (what, state, pointer) in states {
        same_controls(what, state, pointer);
    }
}

/// One of the two players a walk drives side by side, through Search
/// ([`searchs_keys_and_presses_do_in_egui_what_they_do_in_cells`]) or a
/// peer's rooms ([`PeersWalk`]): its Gui, the passes over its window, the loop
/// its input goes through, and what a test leaves out of what it draws.
struct Player {
    stage: Stage,
    gui: Gui,
    ctx: crate::gui::Ctx,
    without: Option<Without>,
}

/// What a peer's page can be drawn without, to see that the walk tells it.
#[derive(Clone, Copy, Debug)]
enum Without {
    /// How its rows' or its cards' copies stand.
    Marks,
    /// Keep a copy's word on line one, or how the page's own copy stands.
    Spot,
}

/// What the room says of itself, its letters and figures alone: the faces set
/// the marks between them each in its own way. A line for the box, the chips,
/// the place line, each row by its entry, and what stands under the last row
/// while there is room for it.
#[derive(Debug, PartialEq)]
struct Says {
    bands: [String; 3],
    rows: BTreeMap<usize, String>,
    under: Option<String>,
}

impl Player {
    /// In Search, on the user's own server.
    fn new(faces: Faces) -> Player {
        let mut player = Player::of(searches::stage(), faces, Stage::new());
        player.gui.pending.clear();
        player
    }

    /// `gui` on `stage`.
    fn of(mut gui: Gui, faces: Faces, stage: Stage) -> Player {
        gui.chrome.forced = Some(faces);
        let ctx = crate::gui::tests::quiet_ctx(&gui);
        let mut player = Player { stage, gui, ctx, without: None };
        player.point(player.off());
        player
    }

    /// A point of the bar's, off the room: [`OFF_THE_ROOM`] at 100x30.
    fn off(&self) -> egui::Pos2 {
        egui::pos2(OFF_THE_ROOM.x, self.stage.cells.points.max.y - 10.0)
    }

    /// A step of the walk, and the pointer taken off the room.
    fn does(&mut self, act: &Do, step: &str) {
        match act {
            Do::Key(code) => self.hears(TermEvent::Key(KeyEvent::new(*code, KeyModifiers::NONE))),
            Do::Type(words) => words.chars().for_each(|c| self.hears(TermEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))),
            Do::Press(act) => self.press(act, MouseButton::Left, step),
            Do::Context(index) => {
                let list = self.gui.room_list().expect("a list up");
                self.press(&Act::PaneRow(list, *index, RowVerb::Open), MouseButton::Right, step);
            }
            Do::Wheel => self.mouse(MouseEventKind::ScrollDown, egui::pos2(300.0, 200.0)),
            Do::Comes(comes) => comes(&mut self.gui),
        }
        self.point(self.off());
    }

    /// An input, as the window's loop hears it.
    fn hears(&mut self, event: TermEvent) {
        let flow = crate::gui::input(&mut self.gui, &mut self.ctx, event);
        assert!(matches!(flow, crate::gui::Flow::Continue), "nothing of the walk quits");
    }

    fn mouse(&mut self, kind: MouseEventKind, at: egui::Pos2) {
        let Position { x: column, y: row } = self.stage.cells.under(at);
        self.hears(TermEvent::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }

    /// The pointer brought to `at`, and what it raises there.
    fn point(&mut self, at: egui::Pos2) {
        self.mouse(MouseEventKind::Moved, at);
        for _ in 0..2 {
            self.stage.turn(&mut self.gui, vec![egui::Event::PointerMoved(at)]);
        }
    }

    /// The controls egui drew and those the cells registered, in points.
    fn controls(&self) -> Vec<(egui::Rect, Act)> {
        let cells = self.gui.ui.clicks_since(Mark::default()).iter().map(|(rect, act)| (self.stage.cells.rect(*rect), act.clone()));
        self.stage.pass(&self.gui, Vec::new()).spots.into_iter().chain(cells).collect()
    }

    /// The room's among them, but for what scrolls it: Search's or Files', and
    /// a peer's page's word.
    fn rooms(&self) -> Vec<(egui::Rect, Act)> {
        let content = self.gui.room_rect();
        let room = self.stage.cells.rect(Rect { y: content.y - 1, height: content.height + 1, ..content }).expand(0.01);
        let works = |act: &Act| the_rooms(act) || *act == Act::KeepWord;
        let its = |(rect, act): &(egui::Rect, Act)| room.contains_rect(*rect) && works(act) && !matches!(act, Act::ScrollTo(..));
        self.controls().into_iter().filter(its).collect()
    }

    /// A press of `of` on the control that does `act`, on whichever face has
    /// it: the chrome's where it claims the cell, else the cells'. A right
    /// press is on the row `act` opens.
    fn press(&mut self, act: &Act, of: MouseButton, what: &str) {
        let middle = |player: &Player, act: &Act| {
            let stands = player.controls().into_iter().rev().find(|(_, does)| does == act);
            stands.unwrap_or_else(|| panic!("{what}: {act:?} stands: {:?}", player.controls())).0.center()
        };
        // A song's verbs stand only while the pointer is on its row. A wall's
        // cards have none.
        if let Some((index, list)) = entry_of(act).zip(self.gui.room_list()) {
            let name = middle(self, &Act::PaneRow(list, index, RowVerb::Open));
            self.point(name);
        }
        let at = middle(self, act);
        self.point(at);
        if self.gui.chrome.claims.holds(self.stage.cells.under(at)) {
            let of = if of == MouseButton::Left { egui::PointerButton::Primary } else { egui::PointerButton::Secondary };
            self.stage.press(&mut self.gui, at, of);
        } else {
            self.mouse(MouseEventKind::Down(of), at);
            self.mouse(MouseEventKind::Up(of), at);
        }
    }

    /// One frame of the window, its rows, less what the player is `without`.
    fn drawn(&mut self) -> Vec<String> {
        let grid = self.stage.cells.grid;
        let rows = draw_at(&mut self.gui, grid.width, grid.height);
        match self.without {
            Some(Without::Marks) => self.gui.app.keep_marks_drop(),
            Some(Without::Spot) => {
                let slot = self.gui.middle.mark.as_mut().and_then(|mark| mark.room.as_mut());
                slot.expect("the room's slot").spot = None;
            }
            None => {}
        }
        rows
    }

    /// What Search says, the pointer off it.
    fn says(&mut self) -> Says {
        let rows = self.drawn();
        let controls = self.rooms();
        let opens = |(rect, act): &(egui::Rect, Act)| rows_in(std::slice::from_ref(act)).first().map(|index| (*index, *rect));
        let listed: BTreeMap<usize, egui::Rect> = controls.iter().filter_map(opens).collect();
        let letters = |words: &str| words.chars().filter(|c| c.is_alphanumeric() || *c == '+').collect::<String>();
        let foot = listed.values().map(|rect| rect.max.y).fold(f32::MIN, f32::max);
        if self.gui.chrome.forced == Some(CELLS_ROOM) {
            let columns = self.gui.room_rect();
            let top = columns.y;
            let line = |y: u16| {
                let row = rows[usize::from(y)].chars().skip(usize::from(columns.x)).take(usize::from(columns.width));
                letters(&row.collect::<String>())
            };
            // The list's last row stands two over the bar (`search::draw`).
            let under = if listed.is_empty() { top + 6 } else { (foot / 16.0) as u16 };
            return Says {
                bands: [1, 3, 4].map(|down| line(top + down)),
                rows: listed.iter().map(|(index, rect)| (*index, line((rect.min.y / 16.0) as u16))).collect(),
                under: (under + 2 < columns.bottom()).then(|| line(under)),
            };
        }
        let (_, at, _) = laid_out(&self.gui);
        let (_, full) = self.stage.shot(&self.gui, Vec::new(), false);
        let room = room_paint(&self.stage, &self.gui);
        let line = |from: f32, to: f32| {
            let mut on: Vec<(f32, String)> = Vec::new();
            // The words being typed are clipped to their field.
            for clipped in full.shapes.iter().filter(|clipped| room.contains_rect(clipped.clip_rect)) {
                if let egui::Shape::Text(text) = &clipped.shape
                    && (from..to).contains(&(text.pos.y + text.galley.size().y / 2.0))
                {
                    on.push((text.pos.x, letters(text.galley.text())));
                }
            }
            on.sort_by(|a, b| a.0.total_cmp(&b.0));
            on.into_iter().map(|(_, words)| words).collect::<String>()
        };
        let under = if listed.is_empty() { at.rows.min.y } else { foot };
        Says {
            bands: [(0.0, 34.0), (42.0, 62.0), (64.0, 84.0)].map(|(from, to)| line(at.top + from, at.top + to)),
            rows: listed.iter().map(|(index, rect)| (*index, line(rect.min.y, rect.max.y))).collect(),
            under: (listed.len() < at.fit).then(|| line(under, under + 20.0)),
        }
    }
}

/// An answer of the worker's, folded in as the loop folds it: what the servers
/// make of it first, then the App, then the room a session that came opens,
/// and a sign-in that is owed last.
fn heard(gui: &mut Gui, event: News) {
    if !crate::gui::servers::observe(gui, &event) {
        return;
    }
    let connected = matches!(event, News::Connected { .. });
    let effects = gui.app.apply_event(event);
    gui.pend(effects);
    if connected && gui.app.connected {
        gui.reopen_room();
    }
    crate::gui::servers::settle(gui);
}

/// The session that comes up on the server `id`.
fn session_on(id: &str) -> News {
    let ping = Box::new(crate::api::types::Ping { vpaths: vec!["music".into()], ..Default::default() });
    News::Connected { server: id.into(), id: id.into(), username: None, token: None, ping }
}

/// What Search's keys and presses move, as both faces read the model: the
/// room up, whose keys they are, the box, where the search and its drill
/// stand, the two hands, the classes shown, an armed pick, the queue and what
/// plays, the windows up and what the status line says.
fn search_model(gui: &Gui) -> String {
    let app = &gui.app;
    let keys = (gui.active, app.tab, app.focus, app.connected, &app.capture);
    let search = (app.search_phase(), &app.query, app.editing_query, app.searched());
    let drill = (app.search_node(), app.search.trail.len(), app.search.entries.len(), app.search.loading, app.search.state.selected());
    let hands = (gui.search_view.held, gui.chip, gui.chip_held, gui.classes_on);
    let songs: Vec<&str> = app.queue.items.iter().map(|item| item.track.filepath.as_str()).collect();
    let up = (app.queue.current, gui.actions.sheet.is_some(), gui.modal_open());
    format!("{keys:?}\n{search:?}\n{drill:?}\n{hands:?}\n{songs:?} {up:?}\n{:?} {:?}", app.message, gui.note)
}

/// What the walk does at a step.
enum Do {
    Key(KeyCode),
    Type(&'static str),
    Press(Act),
    /// A right press on the row of the pane's entry.
    Context(usize),
    /// The wheel over the rows, a step down.
    Wheel,
    /// Something happens by itself: an answer lands, a pick is armed.
    Comes(fn(&mut Gui)),
}

/// One script of keys, presses and answers walks two players side by side,
/// Search in egui in one and in cells in the other, through every state the
/// room has: before a search, one typed, out, failed, landed and found empty;
/// each hand, with classes switched off under them; into a class, an artist
/// and an album and out again by every way back; a song played, queued and its
/// sheet opened by key and by press; the box open over each; a pick let go and
/// one answered; the quit's gate; and the session lost, got back on the same
/// server and got on another. After each step what the script says came of it
/// did, and the two stand alike: the model, what was asked of the server, what
/// can be pressed, in which order it reads, and what the room says ([`Says`]).
/// Where the two show a row more or less of a long list, the rows both show
/// are held to each other. Guards a key or a press that does one thing in the
/// window and another in a terminal, and a word only one of them says.
#[test]
fn searchs_keys_and_presses_do_in_egui_what_they_do_in_cells() {
    use KeyCode::{Backspace, Char, Down, Enter, Esc, Left, PageDown, PageUp, Right, Up};
    let _en = crate::setup::tests::in_locale("en");
    let row = |index: usize, verb: RowVerb| Do::Press(Act::PaneRow(List::Search, index, verb));
    let open = |index: usize| row(index, RowVerb::Open);
    fn at(gui: &Gui) -> Option<usize> {
        gui.app.search.state.selected()
    }
    fn asked(gui: &Gui) -> usize {
        gui.pending.iter().filter(|effect| matches!(effect, Effect::Api(ApiCmd::Search { .. } | ApiCmd::Library { .. }))).count()
    }
    fn phase(gui: &Gui) -> SearchPhase {
        gui.app.search_phase()
    }
    fn queued(gui: &Gui) -> usize {
        gui.app.queue.items.len()
    }
    fn depth(gui: &Gui) -> usize {
        gui.app.search.trail.len()
    }
    fn fails(gui: &mut Gui) {
        let (query, seq, generation) = (gui.app.searched().unwrap_or_default().to_string(), gui.app.search_seq, gui.app.session_gen());
        heard(gui, News::SearchFailed { query, seq, generation, why: "could not reach server".into() });
    }
    fn lands(gui: &mut Gui) {
        searches::land(gui, "moon", searches::hits([2, 3, 30, 1, 2]));
    }
    fn pick(gui: &mut Gui) {
        gui.app.capture = Some(Capture::Sonic(SonicSide::Start));
    }
    const ELSEWHERE: &str = "http://elsewhere.invalid:3000";
    type Check = fn(&Gui) -> bool;
    let script: Vec<(&str, Do, Check)> = vec![
        ("/ opens the box", Do::Key(Char('/')), |g| g.active == SEARCH_NAV && g.app.editing_query),
        ("q and a digit are letters in it", Do::Type("moq7"), |g| g.app.query == "moq7"),
        ("Backspace", Do::Key(Backspace), |g| g.app.query == "moq"),
        ("and again", Do::Key(Backspace), |g| g.app.query == "mo"),
        ("Esc shuts it, nothing asked", Do::Key(Esc), |g| !g.app.editing_query && phase(g) == SearchPhase::Never),
        ("the field's press opens it", Do::Press(Act::EditQuery), |g| g.app.editing_query),
        ("the words go on", Do::Type("on"), |g| g.app.query == "moon"),
        ("Enter asks", Do::Key(Enter), |g| phase(g) == SearchPhase::Out && asked(g) == 1 && !g.app.editing_query),
        ("no row to walk yet", Do::Key(Down), |g| at(g).is_none()),
        ("Files meanwhile", Do::Press(Act::Nav(FILES_NAV)), |g| g.active == FILES_NAV),
        ("back, the box shut over a search out", Do::Press(Act::Nav(SEARCH_NAV)), |g| g.active == SEARCH_NAV && !g.app.editing_query),
        ("it fails", Do::Comes(fails), |g| phase(g) == SearchPhase::Failed),
        ("the box again", Do::Key(Char('/')), |g| g.app.editing_query && g.app.query == "moon"),
        ("the same words are asked again", Do::Key(Enter), |g| phase(g) == SearchPhase::Out && asked(g) == 1),
        ("the box over a search out", Do::Key(Char('/')), |g| g.app.editing_query),
        ("its own words ask nothing more", Do::Key(Enter), |g| phase(g) == SearchPhase::Out && asked(g) == 0 && !g.app.editing_query),
        ("they land", Do::Comes(lands), |g| phase(g) == SearchPhase::Landed && g.search_view.held),
        ("down to Albums", Do::Key(Down), |g| at(g) == Some(1)),
        ("right brings the chips' hand up", Do::Key(Right), |g| g.chip_held && g.chip == 0),
        ("and moves it", Do::Key(Right), |g| g.chip == 1),
        ("t hides the class under the cursor", Do::Key(Char('t')), |g| !g.classes_on[1] && at(g) == Some(2)),
        ("up steps over it", Do::Key(Up), |g| at(g) == Some(0)),
        ("and down", Do::Key(Down), |g| at(g) == Some(2)),
        ("left", Do::Key(Left), |g| g.chip == 0),
        ("a chip's press flips its own and stows the hand", Do::Press(Act::Chip(4)), |g| !g.classes_on[4] && !g.chip_held && g.chip == 4),
        ("PgDn to the last row shown", Do::Key(PageDown), |g| at(g) == Some(3)),
        ("PgUp to the first", Do::Key(PageUp), |g| at(g) == Some(0)),
        ("Lyrics back", Do::Press(Act::Chip(4)), |g| g.classes_on[4]),
        ("Esc stows the cursor", Do::Key(Esc), |g| !g.search_view.held),
        ("Enter works no row then", Do::Key(Enter), |g| depth(g) == 0 && asked(g) == 0),
        ("a class has no sheet", Do::Context(2), |g| g.actions.sheet.is_none() && depth(g) == 0),
        ("a press opens Titles, under the class hidden", open(2), |g| depth(g) == 1 && g.app.search.entries.len() == 31),
        ("the wheel scrolls them", Do::Wheel, |g| g.search_view.scroll > 0 && at(g) == Some(1)),
        ("add to the end", row(5, RowVerb::Queue), |g| queued(g) == 1),
        ("add next", row(6, RowVerb::Next), |g| queued(g) == 2),
        ("play now", row(5, RowVerb::Now), |g| queued(g) == 3 && g.app.queue.current.is_some()),
        ("down picks the cursor up", Do::Key(Down), |g| g.search_view.held && at(g) == Some(5)),
        ("PgDn moves ten", Do::Key(PageDown), |g| at(g) == Some(15)),
        ("a adds it", Do::Key(Char('a')), |g| queued(g) == 4),
        ("N adds it next", Do::Key(Char('N')), |g| queued(g) == 5),
        ("P plays it", Do::Key(Char('P')), |g| queued(g) == 6),
        ("Enter plays the class from it", Do::Key(Enter), |g| queued(g) == 30),
        ("a song's own sheet", Do::Press(Act::More(Tab::Search, 14)), |g| g.actions.sheet.is_some()),
        ("Esc closes it", Do::Key(Esc), |g| g.actions.sheet.is_none()),
        ("so does a right press open it", Do::Context(13), |g| g.actions.sheet.is_some()),
        ("and its close", Do::Press(Act::SheetClose), |g| g.actions.sheet.is_none()),
        ("the box over the titles", Do::Key(Char('/')), |g| g.app.editing_query && !g.search_view.held),
        ("typed in", Do::Type("s"), |g| g.app.query == "moons"),
        ("a chip leaves it open", Do::Press(Act::Chip(0)), |g| g.app.editing_query && !g.classes_on[0]),
        ("the wheel too", Do::Wheel, |g| g.app.editing_query),
        ("a song's press ends it and plays", open(16), |g| !g.app.editing_query && g.app.query == "moon" && queued(g) == 30),
        ("typed again", Do::Key(Char('/')), |g| g.app.editing_query),
        ("a search landed may be asked again, its rows gone at once", Do::Key(Enter), |g| phase(g) == SearchPhase::Out && asked(g) == 1 && g.app.search.entries.is_empty()),
        ("and lands", Do::Comes(lands), |g| phase(g) == SearchPhase::Landed && at(g) == Some(2)),
        ("Titles again", Do::Key(Enter), |g| depth(g) == 1),
        ("the box over the way back", Do::Key(Char('/')), |g| g.app.editing_query),
        ("whose press is one step and shuts it", Do::Press(Act::SearchBack), |g| !g.app.editing_query && depth(g) == 0),
        ("Artists back", Do::Press(Act::Chip(0)), |g| g.classes_on[0]),
        ("and opened", open(0), |g| depth(g) == 1),
        ("down picks up the first", Do::Key(Down), |g| g.search_view.held && at(g) == Some(1)),
        ("Enter opens him", Do::Key(Enter), |g| depth(g) == 2 && asked(g) == 1),
        ("h out while he is on his way", Do::Key(Char('h')), |g| depth(g) == 1 && at(g) == Some(1)),
        ("a press opens him again", open(1), |g| depth(g) == 2 && g.app.search.loading),
        ("he does not come", Do::Comes(|g| heard(g, News::Error("server error 500".into()))), |g| g.app.search.entries.is_empty() && !g.app.search.loading),
        ("the way back stands", Do::Press(Act::SearchBack), |g| depth(g) == 1),
        ("his albums come", Do::Comes(his_albums), |g| depth(g) == 2 && g.app.search.entries.len() == 4),
        ("one of them opened", open(2), |g| depth(g) == 3 && asked(g) == 1),
        ("Backspace out of it", Do::Key(Backspace), |g| depth(g) == 2),
        ("its songs come", Do::Comes(its_songs), |g| depth(g) == 3 && g.app.search.entries.len() == 5),
        ("one played", open(3), |g| queued(g) == 4 && g.app.queue.current == Some(2)),
        ("the way out's row", open(0), |g| depth(g) == 2),
        ("and the class's", open(0), |g| depth(g) == 1),
        ("and the menu", Do::Key(Backspace), |g| depth(g) == 0),
        ("every class off", Do::Comes(|g| g.classes_on = [false; 5]), |g| at(g).is_none()),
        ("no row for Enter", Do::Key(Enter), |g| depth(g) == 0),
        ("Titles on", Do::Press(Act::Chip(2)), |g| at(g) == Some(2)),
        ("a pick armed", Do::Comes(pick), |g| g.app.capture.is_some()),
        ("Titles under its banner", open(2), |g| depth(g) == 1 && g.app.capture.is_some()),
        ("the banner's close lets it go home", Do::Press(Act::CaptureCancel), |g| g.app.capture.is_none() && g.active == SONIC_NAV),
        ("Search as it was left", Do::Press(Act::Nav(SEARCH_NAV)), |g| g.active == SEARCH_NAV && depth(g) == 1),
        ("another pick", Do::Comes(pick), |g| g.app.capture.is_some()),
        ("a song answers it", open(4), |g| g.app.capture.is_none() && g.active == SONIC_NAV && queued(g) == 4),
        ("back to Search", Do::Press(Act::Nav(SEARCH_NAV)), |g| g.active == SEARCH_NAV),
        ("the quit's gate", Do::Comes(|g| g.device.quit_gate = true), |g| g.modal_open()),
        ("a press under it works", Do::Press(Act::Chip(1)), |g| g.classes_on[1]),
        ("and on the way back", Do::Press(Act::SearchBack), |g| depth(g) == 0),
        ("put away", Do::Comes(|g| g.device.quit_gate = false), |g| !g.modal_open()),
        ("typing", Do::Key(Char('/')), |g| g.app.editing_query),
        ("light", Do::Type("light"), |g| g.app.query == "moonlight"),
        ("the session lost", Do::Comes(|g| heard(g, News::Unauthorized { token: g.app.session.token.clone() })), |g| !g.app.connected && !g.modal_open()),
        ("its box is gone, and the sign-in comes once the hands have rested", Do::Comes(|g| {
            g.pressed_at = None;
            crate::gui::servers::settle(g);
        }), |g| g.modal_open()),
        ("its form put away", Do::Comes(|g| { g.act(Act::FormCancel); }), |g| !g.modal_open()),
        ("Files with none", Do::Press(Act::Nav(FILES_NAV)), |g| g.active == FILES_NAV && !g.app.editing_query && g.app.query == "moon"),
        ("no box without a session", Do::Key(Char('/')), |g| g.active == SEARCH_NAV && !g.app.editing_query),
        ("the same server again", Do::Comes(|g| heard(g, session_on(&g.app.session.server_id.clone()))), |g| g.app.connected && !g.app.editing_query),
        ("its rows stand", open(1), |g| depth(g) == 1 && g.app.search.entries.len() == 4),
        ("another server", Do::Comes(|g| {
            let session = crate::tui::app::Session { server: ELSEWHERE.into(), server_id: ELSEWHERE.into(), ..Default::default() };
            let _ = g.app.adopt_server(session, None);
            heard(g, session_on(ELSEWHERE));
        }), |g| g.app.editing_query && g.app.query.is_empty() && depth(g) == 0),
        ("searched", Do::Type("none"), |g| g.app.query == "none"),
        ("asked", Do::Key(Enter), |g| phase(g) == SearchPhase::Out),
        ("it has nothing", Do::Comes(|g| searches::land(g, "none", searches::hits([0; 5]))), |g| phase(g) == SearchPhase::Landed && at(g).is_none()),
    ];

    let (mut egui, mut cells) = (Player::new(FRAME), Player::new(CELLS_ROOM));
    for (step, act, came) in script {
        for player in [&mut egui, &mut cells] {
            player.gui.pending.clear();
            player.does(&act, step);
            assert!(came(&player.gui), "{step}:\n{}\n{:?}", search_model(&player.gui), player.gui.pending);
        }
        they_stand_alike(step, &mut egui, &mut cells);
    }
}

/// That after `step` the two players of the walk stand alike, Search in egui
/// in the one and in cells in the other: the model, what was asked of the
/// server, and while Search is up with no window over it, what can be pressed,
/// in which order it reads, and what the room says; under the quit's gate,
/// what can be pressed off the rows, which its box lies over.
fn they_stand_alike(step: &str, egui: &mut Player, cells: &mut Player) {
    assert_eq!(search_model(&egui.gui), search_model(&cells.gui), "{step}: the model, in egui, then in cells");
    assert_eq!(format!("{:?}", egui.gui.pending), format!("{:?}", cells.gui.pending), "{step}: what was asked, in egui, then in cells");
    if egui.gui.active != SEARCH_NAV || egui.gui.modal_but_the_gate() {
        return;
    }
    let read = |player: &Player| {
        let mut off_the_rows: Vec<_> = player.rooms().into_iter().filter(|(_, act)| entry_of(act).is_none()).collect();
        off_the_rows.sort_by(|(a, _), (b, _)| (a.min.y, a.min.x).partial_cmp(&(b.min.y, b.min.x)).expect("a place"));
        off_the_rows.into_iter().map(|(_, act)| act).collect::<Vec<_>>()
    };
    assert_eq!(read(egui), read(cells), "{step}: in one order");
    // The quit's gate's box lies over the rows and the words: there egui
    // lists no row, and the cells' stay registered under the box.
    if egui.gui.modal_open() {
        return;
    }
    let acts = |player: &Player| player.rooms().into_iter().map(|(_, act)| act).collect::<Vec<_>>();
    let (shown, oracle) = (acts(egui), acts(cells));
    let both: BTreeSet<usize> = rows_in(&shown).intersection(&rows_in(&oracle)).copied().collect();
    let rows = if egui.gui.app.connected { crate::gui::search::shown(&egui.gui).len() } else { 0 };
    let rows = rows.min(laid_out(&egui.gui).1.fit);
    assert_eq!(rows_in(&shown).len(), rows, "{step}: every row the room has the space for: {shown:?}");
    assert!(rows_in(&oracle).len().abs_diff(rows) <= 1 && both.is_empty() == (rows == 0), "{step}: rows both show: {shown:?}\n{oracle:?}");
    assert_eq!(by_name(&shown, &both), by_name(&oracle, &both), "{step}: what can be pressed, in egui, then in cells");
    // With no session egui's room has its name over what both say.
    if egui.gui.app.connected {
        let (mut says, mut oracle) = (egui.says(), cells.says());
        let room = says.under.is_some() && oracle.under.is_some();
        for said in [&mut says, &mut oracle] {
            said.rows.retain(|index, _| both.contains(index));
            said.under = said.under.take().filter(|_| room);
        }
        assert_eq!(says, oracle, "{step}: what the room says, in egui, then in cells");
    }
}

/// What a browse room says of itself, on a page of a peer's, less what each
/// face draws in its own way: the way back and the step, which are vectors in
/// one and glyphs in the other, a state's "◷ ", "✓ " or "× ", which the
/// cells put before its word, and the capitals of Try again's button in egui.
/// A trouble's "! " both say.
#[derive(Debug, PartialEq)]
struct PageSays {
    /// Line one, its spaces out.
    one: String,
    /// Line two, its letters alone.
    two: String,
    /// All that stands under them, line by line, its spaces out; on a wall
    /// what its cards say, one after another ([`card_said`]).
    rest: String,
    /// What each row's lead wears, in the cells' glyph for it, from the top.
    leads: Vec<String>,
}

/// `words` less their spaces and what [`PageSays`] leaves to each face.
fn plain(words: &str) -> String {
    let own = |c: char| c.is_whitespace() || "\u{25c2}\u{25b8}\u{25f7}\u{2713}\u{d7}".contains(c) || ('\u{2500}'..='\u{259f}').contains(&c);
    words.chars().filter(|c| !own(*c)).collect()
}

/// What a wall's card says as [`PageSays`] has it, each face cutting its two
/// lines at a place of its own: its name as far as the cells write it, and how
/// the album's copy stands, or the figures of its year, which its artist
/// follows.
fn card_said(name: &str, below: &str) -> String {
    let name: String = name.chars().take(11).collect();
    let years = below.starts_with(|c: char| c.is_ascii_digit());
    let below: String = below.chars().take(if years { 4 } else { usize::MAX }).collect();
    format!("{}, {}\n", plain(&name), plain(&below))
}

/// The page's own spot in line one as [`PageSays`] has it: Keep a copy's word,
/// or how the page's copy stands.
fn spot_said(one: &str) -> Option<&'static str> {
    let words = std::iter::once("keep a copy").chain(keeping::MARKS.map(|(_, words)| words));
    words.into_iter().find(|words| one.contains(&plain(words)))
}

impl Player {
    /// The entries whose rows stand in the room, by the top of each.
    fn listed(&self) -> BTreeMap<usize, f32> {
        self.rooms().iter().filter_map(|(rect, act)| Some((rows_in(std::slice::from_ref(act)).first().copied()?, rect.min.y))).collect()
    }

    /// Where a wall's cards stand, by their places on its page.
    fn cards(&self) -> BTreeMap<usize, egui::Rect> {
        let card = |(rect, act): (egui::Rect, Act)| if let Act::AlbCell(k) = act { Some((k, rect)) } else { None };
        self.rooms().into_iter().filter_map(card).collect()
    }

    /// What each row's lead wears, in the cells' glyph for it, from the top:
    /// as `rows` show it, the last frame's, or as egui's pass is handed it.
    fn leads(&self, rows: &[String]) -> Vec<String> {
        if self.gui.chrome.forced == Some(CELLS_ROOM) {
            let x = usize::from(self.gui.room_rect().x);
            let tops: BTreeSet<usize> = self.listed().values().map(|top| (top / 16.0) as usize).collect();
            return tops.into_iter().map(|y| rows[y].chars().nth(x).expect("the lead's cell").to_string()).collect();
        }
        let Some(rows) = rows_up(&self.gui) else { return Vec::new() };
        // The entry of row `index`, whatever the list hides of the pane's.
        let entry = |index: usize| match &rows.places {
            Places::After(_) => rows.entries.get(index),
            Places::At(places) => places.get(index).and_then(|at| rows.entries.get(*at)),
        };
        let on_view = (rows.first..rows.first + rows.visible).map_while(|index| Some((index, entry(index)?)));
        let lead = |(index, entry): (usize, &Entry)| {
            let plays = matches!(entry, Entry::Track { track, .. } if rows.playing == Some(track.filepath.as_str()));
            let mark = rows.marks.get(index - rows.first).copied().flatten().map(crate::gui::keep::mark_glyph);
            if plays { "\u{25b8}" } else { mark.unwrap_or(" ") }.to_string()
        };
        on_view.map(lead).collect()
    }

    /// [`Player::leads`] of a frame drawn for it.
    fn row_leads(&mut self) -> Vec<String> {
        let rows = self.drawn();
        self.leads(&rows)
    }

    /// What a browse room says, the pointer off it and every row on view.
    fn page_says(&mut self) -> PageSays {
        let rows = self.drawn();
        let cards = self.cards();
        let leads = if cards.is_empty() { self.leads(&rows) } else { Vec::new() };
        let up = self.gui.app.connected;
        if self.gui.chrome.forced == Some(CELLS_ROOM) {
            let room = self.gui.room_rect();
            let line = |y: u16, from: u16| -> String {
                rows[usize::from(y)].chars().skip(usize::from(room.x + from)).take(usize::from(room.width - from)).collect()
            };
            let rest = if cards.is_empty() {
                let tops: BTreeSet<u16> = self.listed().values().map(|top| (top / 16.0) as u16).collect();
                // A row's words start two in, after its lead.
                let under = room.y + 1 + u16::from(up)..room.bottom();
                under.map(|y| plain(&line(y, if tops.contains(&y) { 2 } else { 0 }))).collect()
            } else {
                // Its two lines are its last.
                let said = |card: &egui::Rect| {
                    let (x, w, foot) = ((card.min.x / 8.0).round() as usize, (card.width() / 8.0).round() as usize, (card.max.y / 16.0).round() as usize);
                    let words = |y: usize| rows[y].chars().skip(x).take(w).collect::<String>();
                    card_said(&words(foot - 2), &words(foot - 1))
                };
                cards.values().map(said).collect()
            };
            return PageSays {
                one: plain(&line(room.y, 0)),
                two: if up { line(room.y + 1, 0).replace("[X]", "").chars().filter(|c| c.is_alphanumeric()).collect() } else { String::new() },
                rest,
                leads,
            };
        }
        let (_, at, _) = laid_out(&self.gui);
        let (_, full) = self.stage.shot(&self.gui, Vec::new(), false);
        let room = room_paint(&self.stage, &self.gui);
        let mut texts: Vec<(i32, egui::Rect, String)> = Vec::new();
        for clipped in full.shapes.iter().filter(|clipped| room.contains_rect(clipped.clip_rect)) {
            if let egui::Shape::Text(text) = &clipped.shape {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                let band = match rect.center().y {
                    mid if at.line_one.contains(mid) => 0,
                    mid if up && at.line_two.contains(mid) => 1,
                    mid => 100 + ((mid - at.rows.min.y) / 20.0).floor() as i32,
                };
                texts.push((band, rect, text.galley.text().to_string()));
            }
        }
        texts.sort_by(|a, b| (a.0, a.1.min.x).partial_cmp(&(b.0, b.1.min.x)).expect("a place"));
        let said = |bands: std::ops::Range<i32>| texts.iter().filter(|(band, ..)| bands.contains(band)).map(|(.., words)| plain(words)).collect::<String>();
        let rest = if cards.is_empty() {
            // The tall button's label is in the cells' letters, set as capitals.
            let retry = plain(&rust_i18n::t!("gui.srv.retry"));
            said(90..200).replace(&retry.to_uppercase(), &retry)
        } else {
            // A card's two lines are the last 32 points of it.
            let on = |card: &egui::Rect, over_its_foot: std::ops::Range<f32>| -> String {
                let there = |rect: &egui::Rect| card.x_range().contains(rect.center().x) && over_its_foot.contains(&(card.max.y - rect.center().y));
                texts.iter().filter(|(_, rect, _)| there(rect)).map(|(.., words)| words.as_str()).collect()
            };
            cards.values().map(|card| card_said(&on(card, 16.0..32.0), &on(card, 0.0..16.0))).collect()
        };
        PageSays { one: said(0..1), two: said(1..2).chars().filter(|c| c.is_alphanumeric()).collect(), rest, leads }
    }
}

/// What the keys and presses in a peer's rooms move, as both faces read the
/// model: what [`files_model`] says, the room up and whose keys they are, the
/// session, how the listing stands, what the filter leaves, the same of the
/// Library's drill, with the hands on its list, its wall and its album, Keep a
/// copy's window and the Copies list, the poll the marks keep, an armed pick,
/// the queue and what plays, and what the status line says. How far a list is
/// scrolled is each face's own.
fn peer_model(gui: &Gui) -> String {
    let app = &gui.app;
    let keys = (gui.active, app.tab, app.focus, gui.queue_view.held, &app.capture, gui.modal_open());
    let session = (app.connected, app.connecting, &app.session.server, &app.session.token, &app.session.peer);
    let listing = (app.files.loading, app.files.trail.len(), app.files.entries.len(), app.files.counts());
    let pane = &app.library;
    let drill = (app.library_node(), pane.trail.len(), pane.loading, pane.entries.len(), pane.counts(), &pane.filter, pane.state.selected());
    let wall = albums::wall_ref(gui);
    let hands = (gui.library.view.held, wall.page, wall.cursor, wall.held, wall.tracks.held);
    let copies = (app.keep_view(), gui.discover.copies.is_some(), app.keep.watch, app.keep_marks_live(), app.keep_page_state());
    let songs: Vec<&str> = app.queue.items.iter().map(|item| item.track.filepath.as_str()).collect();
    format!("{}\n{keys:?}\n{session:?}\n{listing:?}\n{drill:?} {hands:?}\n{copies:?}\n{songs:?}\n{:?} {:?}", files_model(gui), app.message, gui.note)
}

/// Two players in a peer's rooms side by side, egui's and the cells', in a
/// window of one size.
struct PeersWalk {
    players: [Player; 2],
    /// The window is wide enough for both faces to say all of line one; in
    /// the opening one the cells give up more of it than the points need.
    whole: bool,
}

impl PeersWalk {
    fn new(up: &dyn Fn() -> Gui, w: u16, h: u16) -> PeersWalk {
        let players = [FRAME, CELLS_ROOM].map(|faces| Player::of(up(), faces, Stage::sized(w, h, 1.0)));
        PeersWalk { players, whole: w > 100 }
    }

    /// `act` done in both, after which `came` holds and the two stand alike:
    /// what line one says then, or nothing under a window.
    fn does(&mut self, step: &str, act: Do, came: impl Fn(&Gui) -> bool) -> String {
        self.step(step, &|player| player.does(&act, step), &came)
    }

    /// What happens by itself, in both.
    fn comes(&mut self, step: &str, by: &dyn Fn(&mut Gui), came: impl Fn(&Gui) -> bool) -> String {
        let happens = |player: &mut Player| {
            by(&mut player.gui);
            player.point(player.off());
        };
        self.step(step, &happens, &came)
    }

    /// What `jobs` say of the page's copies lands in both, one lookup out at
    /// a time until none is left to ask: a window closed since asks its row
    /// again.
    fn copies(&mut self, step: &str, jobs: &[PluginJob], came: impl Fn(&Gui) -> bool) -> String {
        let lands = |player: &mut Player| {
            while !keeping::land_lookups(&mut player.gui, jobs).is_empty() {
                player.point(player.off());
            }
        };
        self.step(step, &lands, &came)
    }

    fn step(&mut self, step: &str, act: &dyn Fn(&mut Player), came: &dyn Fn(&Gui) -> bool) -> String {
        for player in &mut self.players {
            // What a frame asks of the marks waits for its answer.
            player.gui.pending.retain(|effect| matches!(effect, Effect::Api(ApiCmd::JobsLookup { .. })));
            act(player);
            assert!(came(&player.gui), "{step}:\n{}\n{:?}", peer_model(&player.gui), player.gui.pending);
        }
        self.stand_alike(step)
    }

    /// What the room says in each, egui's first.
    fn both_say(&mut self) -> [String; 2] {
        self.players.each_mut().map(|player| {
            if player.gui.active == SEARCH_NAV {
                format!("{:?}\n{:?}", player.says(), player.row_leads())
            } else {
                format!("{:?}", player.page_says())
            }
        })
    }

    /// That the two stand alike: the model, what was asked of the servers,
    /// and with no window over the room what can be pressed, in one order,
    /// and what the room says. Line one, but for Search, which has none and is
    /// held to its cells as on your own server ([`they_stand_alike`]).
    fn stand_alike(&mut self, step: &str) -> String {
        let [egui, cells] = &mut self.players;
        assert_eq!(peer_model(&egui.gui), peer_model(&cells.gui), "{step}: the model, in egui, then in cells");
        assert_eq!(format!("{:?}", egui.gui.pending), format!("{:?}", cells.gui.pending), "{step}: what was asked, in egui, then in cells");
        let face = egui.gui.middle.mark.as_ref().and_then(|mark| mark.face);
        let Some(face) = face.filter(|_| !egui.gui.modal_but_the_gate() && !egui.gui.servers.drop_open) else {
            return String::new();
        };
        let slot = slot_of(&egui.gui);
        let listed = match face {
            middle::Room::Search => {
                they_stand_alike(step, egui, cells);
                assert_eq!(egui.row_leads(), cells.row_leads(), "{step}: how its songs' copies stand, in egui, then in cells");
                return String::new();
            }
            middle::Room::Files => egui.gui.app.files.entries.len(),
            middle::Room::Lists | middle::Room::Album => egui.gui.app.library.entries.len(),
            middle::Room::Wall => {
                assert!(slot.wall.as_ref().is_none_or(|page| page.visible.len() == page.total), "{step}: every card on view");
                0
            }
        };
        assert!(listed <= slot.geom.fit, "{step}: every row on view");
        let acts = |player: &Player| {
            let mut rooms = player.rooms();
            // By the line it is on, then from the left: on one line a field
            // is taller than a verb.
            let place = |rect: &egui::Rect| ((rect.center().y / 16.0).round(), rect.min.x);
            rooms.sort_by(|(a, _), (b, _)| place(a).partial_cmp(&place(b)).expect("a place"));
            rooms.into_iter().map(|(_, act)| act).collect::<Vec<_>>()
        };
        let named = |acts: &[Act]| by_name(acts, &rows_in(acts));
        let in_order = |acts: &[Act]| acts.iter().filter(|act| entry_of(act).is_none()).cloned().collect::<Vec<_>>();
        let (mut shown, mut oracle) = (acts(egui), acts(cells));
        // The opening window may have no room for the last of line two's
        // verbs in one face and have it in the other: beside a kept filter's
        // chip the cells have none, and with a wide UI face (Linux's DejaVu
        // Sans) the points have none at rest.
        let shuffles = |acts: &[Act]| acts.contains(&Act::BarShuffle);
        let in_egui = shuffles(&shown);
        let given_way = !self.whole && in_egui != shuffles(&oracle);
        if given_way {
            for acts in [&mut shown, &mut oracle] {
                acts.retain(|act| *act != Act::BarShuffle);
            }
        }
        assert_eq!(named(&shown), named(&oracle), "{step}: what can be pressed, in egui, then in cells");
        assert_eq!(in_order(&shown), in_order(&oracle), "{step}: in one order");
        // The quit's gate lies over the room's words.
        if egui.gui.modal_open() {
            return String::new();
        }
        let (says, mut oracle) = (egui.page_says(), cells.page_says());
        // With no session egui has the room's name over what both say, as the
        // cells have in Files alone.
        if !egui.gui.app.connected && face != middle::Room::Files {
            assert_eq!(says.one, plain(&ROOMS[egui.gui.active].label()), "{step}: the room's name");
            oracle.rest = format!("{}{}", oracle.one, oracle.rest);
            oracle.one = says.one.clone();
        }
        if !self.whole {
            assert_eq!(spot_said(&says.one), spot_said(&oracle.one), "{step}: the spot\n{}\n{}", says.one, oracle.one);
            oracle.one = says.one.clone();
        }
        if given_way {
            // Its word is all that the one has and the other has not.
            let (more, less) = if in_egui { (&says.two, &oracle.two) } else { (&oracle.two, &says.two) };
            assert_eq!(more.replacen(&plain(&rust_i18n::t!("gui.shuffle_word")), "", 1), *less, "{step}: line two less Shuffle, then without");
            oracle.two = says.two.clone();
        }
        // A server that would not answer is told on one line, cut in cells.
        if !self.whole
            && !egui.gui.app.connected
            && let Some((from, to)) = oracle.rest.split_once('\u{2026}')
            && says.rest.starts_with(from)
            && says.rest.ends_with(to)
        {
            oracle.rest = says.rest.clone();
        }
        assert_eq!(says, oracle, "{step}: what the room says, in egui, then in cells");
        says.one
    }
}

/// The peer's session as it comes up: its two libraries.
fn peers_session() -> News {
    let ping = Box::new(crate::api::types::Ping { vpaths: vec!["peerlib".into(), "tapes".into()], ..Default::default() });
    News::Connected { server: keeping::HOST.into(), id: crate::config::peer_identity(keeping::HOST, 1), username: None, token: Some("tok".into()), ping }
}

/// A folder of the peer's, as its listing lands: `dirs` and `songs` in it.
fn peers_listing(gui: &mut Gui, path: &str, dirs: &[&str], songs: &[Track]) {
    let file = |song: &Track| FileEntry {
        name: song.filepath.rsplit('/').next().unwrap().into(),
        kind: Some("mp3".into()),
        metadata: Some(FileMetadata { filepath: song.filepath.clone(), metadata: Some(song.metadata.clone()) }),
    };
    let directories = dirs.iter().map(|name| crate::api::types::DirEntry { name: (*name).into() }).collect();
    let listing = Box::new(DirListing { path: format!("/{path}/"), directories, files: songs.iter().map(file).collect() });
    let generation = gui.app.session_gen();
    heard(gui, News::Listing { listing, generation });
}

/// A song that plays from another server leads no row of the server browsed
/// that has its path, in Files, a list, an album and Search, and in Files on a
/// connected server, whose parent is another server too, and so is a second one
/// of the same parent: in egui and in cells. The connected server's row says
/// there how its copy stands. The browsed server's own song of the path leads
/// with the triangle, and so does one that no row of the queue tells the server
/// of. Guards the triangle and the green on a song that nobody hears, and a
/// peer's mark of a copy given up for them.
#[test]
fn a_song_of_another_server_marks_no_row_of_its_path() {
    use crate::tui::app::{Origin, Queued};
    let _en = crate::setup::tests::in_locale("en");
    let files = |mut gui: Gui| {
        let rows = keeping::tapes(None).iter().map(keeping::file_row).collect::<Vec<_>>();
        keeping::files_at(&mut gui, "peerlib/Boukmanflow/Borrowed Tapes", std::iter::once(Entry::Parent).chain(rows).collect());
        gui
    };
    let recent = || {
        let mut gui = keeping::own_gui();
        gui.act(Act::Nav(RECENT_NAV));
        land(&mut gui, LibraryData::Tracks(keeping::tapes(None)));
        gui
    };
    let album = || {
        let mut gui = keeping::own_gui();
        let credit = AlbumCredit::Known("Boukmanflow".into());
        keeping::album_page(&mut gui, keeping::tapes_node(credit), keeping::tapes(Some("Boukmanflow")));
        gui
    };
    let search = || {
        let mut gui = searches::landed([1, 1, 3, 2, 0]);
        searches::open(&mut gui, 2);
        gui
    };
    let tape = keeping::tapes(None)[0].filepath.clone();
    let rooms: [(&str, &str, &dyn Fn() -> Gui); 5] = [
        ("Files", &tape, &|| files(keeping::own_gui())),
        ("a peer's Files", &tape, &|| files(keeping::peer_gui())),
        ("Recent", &tape, &recent),
        ("an album", &tape, &album),
        ("Search", "music/Vela/Song 00.mp3", &search),
    ];
    for (room, path, up) in rooms {
        for (face, faces) in [("egui", FRAME), ("cells", CELLS_ROOM)] {
            let mut player = Player::of(up(), faces, Stage::new());
            player.point(player.off());
            while !keeping::land_lookups(&mut player.gui, &marked_jobs(None)).is_empty() {
                player.point(player.off());
            }
            let here = player.gui.app.origin();
            let other = |peer: Option<i64>| Origin { server: here.server.clone(), peer };
            let next_door = if here.peer.is_some() { other(None) } else { other(Some(2)) };
            let office = Origin { server: "http://office:3000".into(), ..here.clone() };
            for (origin, marked) in [(None, 1), (Some(here.clone()), 1), (Some(next_door), 0), (Some(other(Some(99))), 0), (Some(office), 0)] {
                let what = format!("{room}, in {face}, while {path} plays from {origin:?}");
                let track = Track { filepath: path.into(), metadata: Default::default() };
                let queue = &mut player.gui.app.queue;
                queue.clear();
                if let Some(origin) = origin {
                    queue.push(Queued { origin, dj: None, track: track.clone() });
                    queue.current = Some(0);
                }
                player.gui.app.now_playing = Some(track);
                let leads = player.row_leads();
                let count = |glyph: &str| leads.iter().filter(|lead| *lead == glyph).count();
                assert_eq!(count("\u{25b8}"), marked, "{what}: {leads:?}");
                assert_eq!(count("\u{2713}"), usize::from(here.peer.is_some() && marked == 0), "{what}, its copy kept: {leads:?}");
            }
        }
    }
}

/// Every state a peer's Files has, walked by the same keys, presses and
/// answers in two players side by side, egui's Files and the cells': the top
/// of a peer with two libraries, a library's top, a folder with Keep a copy's
/// word, and each of the nine ways its own copy may stand; its gate closed
/// since; a folder listing, landed, with nothing in it, narrowed and narrowed
/// to nothing; a row held, the queue with the keys, a pick armed; the word's
/// press and `c`, on the page and on the row held; the server away and back;
/// and a guest ticket that runs out while a folder lists, renewed. After each
/// step what the script says came of it did, and the two stand alike: the
/// model, Keep a copy's window among it, what was asked of the servers, what
/// can be pressed and in which order, and what the room says ([`PageSays`]),
/// every word of it in a wide window, and in the opening one all but what one
/// face has no room for there: line one, of which the spot, the shuffle where
/// it gives way, and in the cells the end of a line that says the server is
/// offline. Guards a peer's Files that says or does one thing in the window
/// and another in a terminal, and a lapse that leaves one of them listing for
/// ever.
#[test]
fn a_peers_files_keys_and_presses_do_in_egui_what_they_do_in_cells() {
    let _en = crate::setup::tests::in_locale("en");
    for (w, h) in [(160, 50), (100, 30)] {
        walk_a_peers_files(w, h);
    }
}

fn walk_a_peers_files(w: u16, h: u16) {
    use crate::api::types::{DirectAnswer, DirectTicket};
    use crate::tui::app::DirectState;
    use KeyCode::{Backspace, Char, Down, Enter, Esc, Up};
    const BOUK: &str = "peerlib/Boukmanflow";
    const TAPES: &str = "peerlib/Boukmanflow/Borrowed Tapes";
    const BRIDGE: &str = "http://127.0.0.1:5000";
    let peer = || crate::config::peer_identity(keeping::HOST, 1);
    let open = |index: usize| Do::Press(Act::PaneRow(List::Files, index, RowVerb::Open));
    let at = |gui: &Gui| gui.app.files.state.selected();
    let in_window = |gui: &Gui| gui.app.keep.flow.is_some();
    let asked = |gui: &Gui| -> Vec<String> {
        let browses = |effect: &Effect| match effect {
            Effect::Api(ApiCmd::Browse { path, .. }) => Some(path.clone()),
            _ => None,
        };
        gui.pending.iter().filter_map(browses).collect()
    };
    let at_the_top = || {
        let mut gui = keeping::peer_gui();
        gui.queue_open = true;
        gui.app.libraries = vec!["peerlib".into(), "tapes".into()];
        keeping::files_at(&mut gui, "", vec![keeping::dir("peerlib"), keeping::dir("tapes")]);
        gui
    };
    let mut walk = PeersWalk::new(&at_the_top, w, h);

    // The top of two libraries, a library's top: read-only, and no spot.
    assert_eq!(walk.stand_alike("the top"), "Files\u{b7}read-only2items");
    walk.does("c keeps nothing there", Do::Key(Char('c')), |g| !in_window(g));
    walk.does("down picks the cursor up", Do::Key(Down), |g| g.files_view.held && at(g) == Some(0));
    let one = walk.does("Enter opens the library", Do::Key(Enter), |g| g.app.path == "peerlib" && g.app.files.loading && asked(g) == ["peerlib"]);
    assert!(one.contains("read-only") && !one.contains("items"), "it lists: {one}");
    let one = walk.comes("it lands", &|g| peers_listing(g, "peerlib", &["Boukmanflow", "Color Out"], &[]), |g| !g.app.files.loading);
    assert_eq!(spot_said(&one), None, "a library's top has no spot: {one}");

    // A folder with the word: while it lists, landed, its copies known.
    let one = walk.does("a press opens a folder", open(1), |g| g.app.path == BOUK && g.app.files.loading);
    assert_eq!(spot_said(&one), Some("keep a copy"), "the word while it lists: {one}");
    walk.does("the word's press opens its window, listing or not", Do::Press(Act::KeepWord), in_window);
    walk.does("Esc shuts it", Do::Key(Esc), |g| !in_window(g) && g.app.files.loading);
    let folders = ["Borrowed Tapes", "Harbour Lights", "Second Shift"];
    let one = walk.comes("it lands", &|g| peers_listing(g, BOUK, &folders, &[]), |g| g.app.files.entries.len() == 4);
    assert_eq!(spot_said(&one), Some("keep a copy"), "{one}");
    let lights = keeping::job(72, "folder:peerlib/boukmanflow/harbour lights", Some("folder"), "running", 1, serde_json::Value::Null);
    walk.copies("its copies land", std::slice::from_ref(&lights), |g| g.app.keep_marks_live());
    walk.does("the word's press", Do::Press(Act::KeepWord), in_window);
    walk.does("and Esc", Do::Key(Esc), |g| !in_window(g));
    walk.does("c, the cursor stowed, is the word", Do::Key(Char('c')), |g| !g.files_view.held && in_window(g));
    walk.does("Esc again", Do::Key(Esc), |g| !in_window(g));

    // A row held.
    let one = walk.does("down onto a folder", Do::Key(Down), |g| g.files_view.held && at(g) == Some(1));
    assert_eq!(spot_said(&one), None, "a row held hides the word: {one}");
    let one = walk.does("up onto the way out", Do::Key(Up), |g| at(g) == Some(0));
    assert_eq!(spot_said(&one), Some("keep a copy"), "`..` held is the page's still: {one}");
    walk.does("down again", Do::Key(Down), |g| at(g) == Some(1));
    walk.does("c keeps the folder held", Do::Key(Char('c')), |g| in_window(g));
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g) && g.files_view.held);
    let one = walk.does("Esc stows the cursor", Do::Key(Esc), |g| !g.files_view.held);
    assert_eq!(spot_said(&one), Some("keep a copy"), "{one}");
    walk.does("C opens the Copies", Do::Key(Char('C')), |g| g.discover.copies.is_some());
    walk.does("Esc shuts them", Do::Key(Esc), |g| g.discover.copies.is_none());

    // Into a folder of songs: its rows, their verbs, their sheet, the queue.
    walk.does("a press into a folder of songs", open(1), |g| g.app.path == TAPES && g.app.files.loading);
    walk.comes("its songs", &|g| peers_listing(g, TAPES, &[], &keeping::tapes(None)), |g| g.app.files.entries.len() == 4);
    let copies = [
        keeping::job(73, "text:late train verse", None, "done", 4, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } })),
        keeping::job(74, "text:corner store loop", None, "failed", 1, serde_json::Value::Null),
    ];
    walk.copies("their copies", &copies, |_| true);
    let leads = |walk: &mut PeersWalk| walk.players[0].page_says().leads;
    assert_eq!(leads(&mut walk), [" ", " ", "\u{2713}", "!"], "a song kept, one failed");
    walk.does("a song's sheet, by its verb", Do::Press(Act::More(Tab::Files, 2)), |g| g.actions.sheet.is_some());
    walk.does("Esc shuts it", Do::Key(Esc), |g| g.actions.sheet.is_none());
    walk.does("a right press opens it too", Do::Context(3), |g| g.actions.sheet.is_some());
    walk.does("Esc again", Do::Key(Esc), |g| g.actions.sheet.is_none());
    walk.does("a folder's way out has none", Do::Context(0), |g| g.actions.sheet.is_none() && g.app.path == TAPES);
    walk.does("add to the end", Do::Press(Act::PaneRow(List::Files, 1, RowVerb::Queue)), |g| g.app.queue.items.len() == 1);
    walk.does("add next", Do::Press(Act::PaneRow(List::Files, 2, RowVerb::Next)), |g| g.app.queue.items.len() == 2);
    let one = walk.does("a queue row's press gives it the keys", Do::Press(Act::QueueRow(0)), |g| g.app.focus == Focus::Queue);
    assert_eq!(spot_said(&one), None, "the queue has the keys, and `c`: {one}");
    let one = walk.does("play now, from the room", Do::Press(Act::PaneRow(List::Files, 3, RowVerb::Now)), |g| g.app.focus == Focus::Browser && g.app.queue.items.len() == 3);
    assert_eq!(spot_said(&one), Some("keep a copy"), "{one}");
    assert_eq!(leads(&mut walk)[3], "\u{25b8}", "the song playing leads with its triangle, whatever its copy");
    walk.does("p plays the folder", Do::Key(Char('p')), |g| g.app.queue.items.len() == 3 && g.app.queue.current == Some(0));
    walk.does("queue all, by its press", Do::Press(Act::BarQueueAll), |g| g.app.queue.items.len() == 6);
    walk.does("down holds the song it was left on", Do::Key(Down), |g| g.files_view.held && at(g) == Some(3));
    walk.does("a adds it", Do::Key(Char('a')), |g| g.app.queue.items.len() == 7);
    walk.does("c keeps it", Do::Key(Char('c')), |g| in_window(g));
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g));

    // The filter: open it takes `c`'s letter, kept it narrows.
    let one = walk.does("f opens the filter", Do::Key(Char('f')), |g| g.app.filtering);
    assert_eq!(spot_said(&one), None, "the filter takes text: {one}");
    let one = walk.does("c is a letter in it", Do::Type("corner"), |g| g.app.files.filter == "corner" && !in_window(g));
    // In the opening window the count gives way to the path.
    assert!(one.contains("1of3") || w == 100, "{one}");
    let one = walk.does("Enter keeps it", Do::Key(Enter), |g| !g.app.filtering && g.app.files.filter == "corner");
    assert_eq!(spot_said(&one), None, "and holds its row: {one}");
    walk.does("its chip opens it again", Do::Press(Act::BarFilter), |g| g.app.filtering);
    walk.does("to nothing", Do::Type("zz"), |g| g.app.files.counts().0 == 0);
    walk.does("its clear", Do::Press(Act::BarClear), |g| g.app.files.filter.is_empty() && !g.app.filtering);
    walk.does("f again, and Enter", Do::Key(Char('f')), |g| g.app.filtering);
    walk.does("narrowed", Do::Type("late"), |g| g.app.files.counts().0 == 1);
    walk.does("kept", Do::Key(Enter), |g| !g.app.filtering);
    walk.does("Esc lets the filter go", Do::Key(Esc), |g| g.app.files.filter.is_empty() && g.files_view.held);
    let one = walk.does("and stows the cursor", Do::Key(Esc), |g| !g.files_view.held);
    assert_eq!(spot_said(&one), Some("keep a copy"), "{one}");

    // A pick, answered.
    walk.comes("a pick armed", &|g| g.app.capture = Some(Capture::Sonic(SonicSide::Start)), |g| g.app.capture.is_some());
    walk.does("let go", Do::Press(Act::CaptureCancel), |g| g.app.capture.is_none());
    walk.does("Files again", Do::Press(Act::Nav(FILES_NAV)), |g| g.active == FILES_NAV);

    // Out by back and by a key, and a folder with nothing in it.
    walk.does("back", Do::Press(Act::BarBack), |g| g.app.path == BOUK && !g.app.files.loading);
    walk.does("into another", open(3), |g| g.app.path == "peerlib/Boukmanflow/Second Shift");
    let one = walk.comes("nothing in it", &|g| peers_listing(g, "peerlib/Boukmanflow/Second Shift", &[], &[]), |g| !g.app.files.loading);
    assert!((one.contains("0items") || w == 100) && spot_said(&one) == Some("keep a copy"), "{one}");
    walk.does("Backspace", Do::Key(Backspace), |g| g.app.path == BOUK);

    // Every way the folder's own copy may stand, each on a new visit.
    for (mark, words) in keeping::MARKS {
        walk.does("back to the library", Do::Press(Act::BarBack), |g| g.app.path == "peerlib");
        walk.does("the folder", open(1), |g| g.app.path == BOUK && g.app.files.loading);
        walk.comes("it lands", &|g| peers_listing(g, BOUK, &folders, &[]), |g| !g.app.files.loading);
        let one = walk.copies(words, &[keeping::folder_job(mark)], |_| true);
        let said = if mark == JobMark::Cancelled { "keep a copy" } else { words };
        assert_eq!(spot_said(&one), Some(said), "{one}");
        let trouble = [JobMark::Failed, JobMark::Stopped, JobMark::Refused].contains(&mark);
        assert_eq!(one.contains('!'), trouble, "{words}: {one}");
        walk.does(words, Do::Press(Act::KeepWord), in_window);
        walk.does("Esc", Do::Key(Esc), |g| !in_window(g));
        let one = walk.does("a row held", Do::Key(Down), |g| g.files_view.held && at(g) == Some(1));
        assert_eq!(spot_said(&one), (mark != JobMark::Cancelled).then_some(said), "a state never hides: {one}");
        let one = walk.does("and the way out", Do::Key(Up), |g| at(g) == Some(0));
        assert_eq!(spot_said(&one), Some(said), "{one}");
        walk.does("stowed", Do::Key(Esc), |g| !g.files_view.held);
    }

    // The gate closed since: the word stands for the visit, its press says
    // why; and on the next visit there is none.
    let gate = |on: bool| move |g: &mut Gui| g.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = on;
    let one = walk.comes("the gate closes", &gate(false), |_| true);
    assert_eq!(spot_said(&one), Some("keep a copy"), "{one}");
    walk.does("its press says why", Do::Press(Act::KeepWord), |g| matches!(g.app.keep_view().map(|view| view.stage), Some(crate::tui::app::keep::KeepStage::Off(_))));
    walk.does("Esc", Do::Key(Esc), |g| !in_window(g));
    walk.does("out", Do::Press(Act::BarBack), |g| g.app.path == "peerlib");
    walk.does("and in", open(1), |g| g.app.path == BOUK);
    let one = walk.comes("landed", &|g| peers_listing(g, BOUK, &folders, &[]), |g| !g.app.files.loading);
    assert_eq!(spot_said(&one), None, "a visit under a closed gate: {one}");
    walk.does("c is inert", Do::Key(Char('c')), |g| !in_window(g));
    walk.comes("the gate opens", &gate(true), |_| true);

    // Beside the quit's gate's box the rows work and the spot does not.
    walk.comes("the quit's gate", &|g| g.device.quit_gate = true, |g| g.modal_open());
    assert!(walk.players.iter().all(|player| !player.rooms().iter().any(|(_, act)| *act == Act::KeepWord)), "the spot dead under it");
    walk.does("a row under it", open(2), |g| g.app.path == "peerlib/Boukmanflow/Harbour Lights");
    walk.comes("put away", &|g| g.device.quit_gate = false, |g| !g.modal_open());
    walk.does("out of it as it lists", Do::Key(Char('h')), |g| g.app.path == BOUK && !g.app.files.loading);

    // The server away and back.
    walk.comes("no answer", &|g| g.app.connected = false, |g| !g.app.connected);
    walk.does("Try again", Do::Press(Act::SrvRetry), |g| g.app.connecting);
    walk.comes("it answers", &|g| heard(g, peers_session()), |g| g.app.connected && g.app.files.loading);
    walk.comes("the folder it was left in", &|g| peers_listing(g, &g.app.path.clone(), &folders, &[]), |g| !g.app.files.loading);

    // Over its own tunnel, and a ticket that runs out as a folder lists.
    let ticket = |name: &str| DirectTicket {
        ticket: format!("mstrfedg1:{name}"),
        guest_token: format!("guest-{name}"),
        endpoint_id: None,
        issued_at: None,
        expires_at: None,
    };
    let moved = |name: &str| News::Retargeted { identity: peer(), server: format!("{BRIDGE}/"), token: Some(format!("guest-{name}")) };
    let tunnel = |g: &mut Gui| {
        g.app.direct_offered.insert(keeping::HOST.into());
        g.app.direct.insert(peer(), DirectState { ticket: Some(ticket("T1")), ..Default::default() });
        heard(g, News::TunnelUp { id: peer(), local_url: BRIDGE.into(), local_token: "lt".into() });
        heard(g, moved("T1"));
    };
    walk.comes("its own tunnel", &tunnel, |g| g.app.session_is_direct());
    walk.does("a folder over it", open(1), |g| g.app.files.loading && asked(g).len() == 1);
    let path = walk.players[0].gui.app.path.clone();
    let refused = |g: &mut Gui| heard(g, News::Unauthorized { token: Some("guest-T1".into()) });
    let one = walk.comes("the ticket ran out", &refused, |g| g.app.connected && g.app.files.loading && !g.modal_open() && asked(g).is_empty());
    assert!(!one.contains("items"), "it lists still: {one}");
    assert_eq!(walk.players[0].page_says().rest, "listing\u{2026}");
    let again = |g: &mut Gui| {
        let asks = g.app.tick();
        g.pend(asks);
        heard(g, News::DirectAccess { parent: keeping::HOST.into(), id: 1, answer: DirectAnswer::Granted(ticket("T2")) });
    };
    walk.comes("renewed", &again, |g| g.app.files.loading && asked(g).is_empty());
    walk.comes("moved onto it, and asked again", &|g| heard(g, moved("T2")), |g| g.app.files.loading && asked(g) == [path.clone()]);
    walk.comes("it lands", &|g| peers_listing(g, &path, &[], &keeping::tapes(None)), |g| !g.app.files.loading && g.app.files.entries.len() == 4);
}

/// The walk of a peer's rooms sees how its copies stand and its page's spot:
/// on each kind of page the two players say the same, the page's own copy none
/// or kept, and no longer do once egui's draws the page without the spot, or
/// without what its rows, its cards or its hits wear. Guards the walks below
/// that would pass over a room that says neither.
#[test]
fn the_walk_tells_a_peers_page_drawn_without_its_marks_or_its_spot() {
    let _en = crate::setup::tests::in_locale("en");
    for page in peers_pages() {
        for own in [None, Some(JobMark::Kept)].into_iter().filter(|own| own.is_none() || page.own.is_some()) {
            let what = format!("{}, its own copy {own:?}", page.what);
            let up = || {
                let mut gui = keeping::peer_gui();
                gui.queue_open = true;
                (page.up)(&mut gui);
                gui
            };
            let mut walk = PeersWalk::new(&up, 160, 50);
            walk.copies(&what, &peers_jobs(&page, own), |g| g.app.keep_marks_live());
            let [egui, cells] = walk.both_say();
            assert_eq!(egui, cells, "{what}: whole, in egui, then in cells");
            // The marks last: once dropped they are only asked for again.
            for without in page.own.map(|_| Without::Spot).into_iter().chain([Without::Marks]) {
                walk.players[0].without = Some(without);
                let [egui, cells] = walk.both_say();
                assert_ne!(egui, cells, "{what}: egui's without the {without:?}");
                walk.players[0].without = None;
            }
        }
    }
}

/// A peer's other rooms walked as its Files is
/// ([`a_peers_files_keys_and_presses_do_in_egui_what_they_do_in_cells`]):
/// Recent, Genres and Artists with their read-only, on their way and landed; a
/// genre, which has none; the songs of each with how their copies stand, the cursor on
/// one, its sheet, one queued, the filter; the wall of albums, a card's copy
/// under way and the cursor on a card; an album with Keep a copy's word as it
/// lists and after, by its press and by `c`, on the page and on a song, and
/// with each of the nine ways its own copy may stand; its gate closed since; an
/// artist's wall, which has the word once its list has said whose they are; an
/// album from there; a search's titles and an album found; and the server away
/// and back, under a list and under a wall. After each step what the script
/// says came of it did, and the two stand alike. Guards a room that says or
/// does one thing in the window and another in a terminal: a mark, a word or a
/// read-only that only one of them has, and a `c` that keeps another thing.
#[test]
fn a_peers_other_rooms_keys_and_presses_do_in_egui_what_they_do_in_cells() {
    let _en = crate::setup::tests::in_locale("en");
    for (w, h) in [(160, 50), (100, 30)] {
        walk_a_peers_other_rooms(w, h);
    }
}

fn walk_a_peers_other_rooms(w: u16, h: u16) {
    use KeyCode::{Backspace, Char, Down, Enter, Esc, Up};
    const WORD: Option<&str> = Some("keep a copy");
    let nav = |room: usize| Do::Press(Act::Nav(room));
    let open = |index: usize| Do::Press(Act::PaneRow(List::Library, index, RowVerb::Open));
    let card = |k: usize| Do::Press(Act::AlbCell(k));
    let back = || Do::Press(Act::LibBack);
    let here = |gui: &Gui| gui.app.library_stack.here().clone();
    let at = |gui: &Gui| gui.app.library.state.selected();
    let rows = |gui: &Gui| gui.app.library.entries.len();
    let cards = |gui: &Gui| albums::wall_albums(gui).map_or(0, |albums| albums.len());
    let card_held = |gui: &Gui| albums::wall_ref(gui).held;
    let song_held = |gui: &Gui| albums::wall_ref(gui).tracks.held;
    let in_window = |gui: &Gui| gui.app.keep.flow.is_some();
    let loose = |gui: &mut Gui| land(gui, LibraryData::Tracks(keeping::tapes(None)));
    let credited = |gui: &mut Gui| land(gui, LibraryData::Tracks(keeping::tapes(Some("Boukmanflow"))));
    let walled = |gui: &mut Gui| land(gui, LibraryData::Albums(keeping::bouk_wall()));
    let artists = |gui: &mut Gui| land(gui, LibraryData::Artists(vec!["Alma Vega".into(), "Boukmanflow".into()]));
    // A song kept from another server, one that failed, and an album under way.
    let copies = [
        keeping::job(73, "text:late train verse", None, "done", 4, serde_json::json!({ "copied": { "filepath": "copies/x.mp3" } })),
        keeping::job(74, "text:corner store loop", None, "failed", 1, serde_json::Value::Null),
        keeping::job(76, "album:boukmanflow|harbour lights", Some("album"), "running", 1, serde_json::Value::Null),
    ];
    let leads = |walk: &mut PeersWalk| walk.players[0].page_says().leads;
    let in_files = || {
        let mut gui = keeping::peer_gui();
        gui.queue_open = true;
        keeping::bouk_folder(&mut gui);
        gui
    };
    let mut walk = PeersWalk::new(&in_files, w, h);

    // Recent: read-only, and a song's own copy in its lead.
    let one = walk.does("Recent", nav(RECENT_NAV), |g| g.active == RECENT_NAV && g.app.library.loading);
    assert!(one.ends_with("read-only") && spot_said(&one).is_none(), "on its way: {one}");
    let one = walk.comes("its songs", &loose, |g| rows(g) == 4);
    assert!(one.contains("read-only") && (one.ends_with("3items") || w == 100), "landed: {one}");
    walk.copies("their copies", &copies, |_| true);
    assert_eq!(leads(&mut walk), [" ", "\u{2713}", "!"], "a song kept, one failed");
    walk.does("c keeps nothing, the cursor stowed", Do::Key(Char('c')), |g| !in_window(g));
    walk.does("down picks the cursor up", Do::Key(Down), |g| g.library.view.held && at(g) == Some(1));
    walk.does("c keeps the song held", Do::Key(Char('c')), in_window);
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g) && g.library.view.held);
    walk.does("and stows the cursor", Do::Key(Esc), |g| !g.library.view.held);
    walk.does("a song's sheet, by its verb", Do::Press(Act::More(Tab::Library, 2)), |g| g.actions.sheet.is_some());
    walk.does("Esc shuts it", Do::Key(Esc), |g| g.actions.sheet.is_none());
    walk.does("a right press opens it too", Do::Context(3), |g| g.actions.sheet.is_some());
    walk.does("Esc again", Do::Key(Esc), |g| g.actions.sheet.is_none());
    walk.does("add to the end", Do::Press(Act::PaneRow(List::Library, 1, RowVerb::Queue)), |g| g.app.queue.items.len() == 1);
    walk.does("f opens the filter", Do::Key(Char('f')), |g| g.app.filtering);
    walk.does("to the song kept", Do::Type("late"), |g| g.app.library.counts().0 == 1);
    assert_eq!(leads(&mut walk), ["\u{2713}"], "its mark goes with it");
    walk.does("Enter keeps it", Do::Key(Enter), |g| !g.app.filtering && g.app.library.filter == "late");
    walk.does("Esc lets it go", Do::Key(Esc), |g| g.app.library.filter.is_empty());
    walk.does("and stows the cursor", Do::Key(Esc), |g| !g.library.view.held);

    // Genres is read-only too, and a genre says nothing of it.
    let genres = |gui: &mut Gui| {
        let genre = crate::api::types::Genre { name: "Boom Bap".into(), track_count: None };
        land(gui, LibraryData::Genres(crate::api::types::GenreList { genres: vec![genre], ..Default::default() }));
    };
    let one = walk.does("Genres", nav(GENRES_NAV), |g| g.active == GENRES_NAV && g.app.library.loading);
    assert!(one.contains("read-only") && spot_said(&one).is_none(), "on its way: {one}");
    let one = walk.comes("they land", &genres, |g| rows(g) == 2);
    assert!(one.contains("read-only") && spot_said(&one).is_none(), "landed: {one}");
    let one = walk.does("a genre", open(1), |g| matches!(here(g), LibraryNode::Genre(..)) && g.app.library.loading);
    assert!(!one.contains("read-only") && spot_said(&one).is_none(), "a genre says nothing of it: {one}");
    walk.comes("its songs", &loose, |g| rows(g) == 4);
    walk.copies("their copies", &copies, |_| true);
    assert_eq!(leads(&mut walk), [" ", "\u{25b8}", "\u{2713}", "!"], "under the way out, the song added plays");
    walk.does("the way back", back(), |g| matches!(here(g), LibraryNode::Genres(_)));

    // The wall of albums: how an album's copy stands on its card, no word.
    walk.does("Albums", nav(ALBUMS_NAV), |g| g.active == ALBUMS_NAV && cards(g) == 0);
    walk.comes("they land", &walled, |g| cards(g) == 4);
    let one = walk.copies("their copies", &copies, |g| g.app.keep_marks_live());
    assert_eq!(spot_said(&one), None, "{one}");
    let said = walk.players[0].page_says().rest;
    assert!(said.contains("HarbourLig, copying\u{2026}\n") && said.contains("BorrowedTa, 2019\n"), "{said}");
    walk.does("down picks the hand up", Do::Key(Down), card_held);
    walk.does("c keeps the album held", Do::Key(Char('c')), in_window);
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g) && card_held(g));
    walk.does("and stows the hand", Do::Key(Esc), |g| !card_held(g));
    walk.does("c keeps nothing then", Do::Key(Char('c')), |g| !in_window(g));

    // An album: the word as it lists and landed, and what takes it away.
    let one = walk.does("a card's press opens its album", card(0), |g| matches!(here(g), LibraryNode::Album { .. }) && g.app.library.loading);
    assert_eq!(spot_said(&one), WORD, "the word while it lists: {one}");
    walk.does("its press opens its window", Do::Press(Act::KeepWord), in_window);
    walk.does("Esc shuts it", Do::Key(Esc), |g| !in_window(g) && g.app.library.loading);
    let one = walk.comes("its songs", &credited, |g| rows(g) == 4);
    assert_eq!(spot_said(&one), WORD, "{one}");
    walk.copies("their copies", &copies, |_| true);
    assert_eq!(leads(&mut walk), [" ", "\u{25b8}", "\u{2713}", "!"], "one plays, one is kept, one failed");
    walk.does("the word's press", Do::Press(Act::KeepWord), in_window);
    walk.does("and Esc", Do::Key(Esc), |g| !in_window(g));
    walk.does("c is the word", Do::Key(Char('c')), |g| in_window(g) && !song_held(g));
    walk.does("Esc again", Do::Key(Esc), |g| !in_window(g));
    let one = walk.does("down onto a song", Do::Key(Down), |g| song_held(g) && at(g) == Some(1));
    assert_eq!(spot_said(&one), None, "a song held hides the word: {one}");
    walk.does("c keeps the song", Do::Key(Char('c')), in_window);
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g) && song_held(g));
    let one = walk.does("up onto the way out", Do::Key(Up), |g| at(g) == Some(0));
    assert_eq!(spot_said(&one), WORD, "`..` held is the page's still: {one}");
    walk.does("stowed", Do::Key(Esc), |g| !song_held(g));
    walk.does("a song's sheet, by its verb", Do::Press(Act::More(Tab::Library, 2)), |g| g.actions.sheet.is_some());
    walk.does("Esc shuts it", Do::Key(Esc), |g| g.actions.sheet.is_none());
    walk.does("a right press opens it too", Do::Context(3), |g| g.actions.sheet.is_some());
    walk.does("Esc once more", Do::Key(Esc), |g| g.actions.sheet.is_none());
    let one = walk.does("f opens the filter", Do::Key(Char('f')), |g| g.app.filtering);
    assert_eq!(spot_said(&one), None, "the filter takes text: {one}");
    walk.does("Esc lets it go", Do::Key(Esc), |g| !g.app.filtering);
    let one = walk.does("a queue row's press gives it the keys", Do::Press(Act::QueueRow(0)), |g| g.app.focus == Focus::Queue);
    assert_eq!(spot_said(&one), None, "the queue has the keys, and `c`: {one}");
    let now = Do::Press(Act::PaneRow(List::AlbumTracks, 2, RowVerb::Now));
    let one = walk.does("play now, from the album", now, |g| g.app.focus == Focus::Browser && g.app.queue.items.len() == 2);
    assert_eq!(spot_said(&one), WORD, "{one}");
    assert_eq!(leads(&mut walk)[2], "\u{25b8}", "the song playing leads with its triangle, whatever its copy");

    // Every way the album's own copy may stand, each on a new visit.
    for (mark, words) in keeping::MARKS {
        walk.does("back to the wall", back(), |g| matches!(here(g), LibraryNode::Albums(_)));
        walk.does("the album", card(0), |g| matches!(here(g), LibraryNode::Album { .. }) && g.app.library.loading);
        walk.comes("it lands", &credited, |g| rows(g) == 4);
        let one = walk.copies(words, &[copy_of("album", "album:boukmanflow|borrowed tapes", mark)], |_| true);
        let said = if mark == JobMark::Cancelled { "keep a copy" } else { words };
        assert_eq!(spot_said(&one), Some(said), "{one}");
        walk.does(words, Do::Press(Act::KeepWord), in_window);
        walk.does("Esc", Do::Key(Esc), |g| !in_window(g));
        let one = walk.does("a song held", Do::Key(Down), |g| song_held(g) && at(g) == Some(1));
        assert_eq!(spot_said(&one), (mark != JobMark::Cancelled).then_some(said), "a state never hides: {one}");
        walk.does("stowed", Do::Key(Esc), |g| !song_held(g));
    }

    // The gate closed since: the word for the visit, whose press says why, and
    // none on the next.
    let gate = |on: bool| move |g: &mut Gui| g.app.keep.gate.plugins.as_mut().unwrap().jobs.allowed = on;
    let one = walk.comes("the gate closes", &gate(false), |_| true);
    assert_eq!(spot_said(&one), WORD, "{one}");
    walk.does("its press says why", Do::Press(Act::KeepWord), |g| matches!(g.app.keep_view().map(|view| view.stage), Some(crate::tui::app::keep::KeepStage::Off(_))));
    walk.does("Esc", Do::Key(Esc), |g| !in_window(g));
    walk.does("out", back(), |g| matches!(here(g), LibraryNode::Albums(_)));
    walk.does("and in", card(0), |g| matches!(here(g), LibraryNode::Album { .. }));
    let one = walk.comes("landed", &credited, |g| rows(g) == 4);
    assert_eq!(spot_said(&one), None, "a visit under a closed gate: {one}");
    walk.does("c is inert", Do::Key(Char('c')), |g| !in_window(g));
    walk.comes("the gate opens", &gate(true), |_| true);

    // Artists, and one's wall: the word once its list has said whose they are.
    let one = walk.does("Artists", nav(ARTISTS_NAV), |g| g.active == ARTISTS_NAV && g.app.library.loading);
    assert!(one.ends_with("read-only"), "on their way: {one}");
    walk.comes("they land", &artists, |g| rows(g) == 3);
    let one = walk.does("an artist", open(2), |g| matches!(here(g), LibraryNode::Artist(_)) && cards(g) == 0);
    assert_eq!(spot_said(&one), None, "no word before the list: {one}");
    let one = walk.comes("the albums", &walled, |g| cards(g) == 4);
    assert_eq!(spot_said(&one), WORD, "{one}");
    assert!(one.contains("4albumskeepacopy") || w == 100, "after the count: {one}");
    walk.copies("their copies", &copies, |g| g.app.keep_marks_live());
    let said = walk.players[0].page_says().rest;
    assert!(said.contains("HarbourLig, copying\u{2026}\n") && said.contains("NightMarke, 2024\n"), "{said}");
    walk.does("the word's press", Do::Press(Act::KeepWord), in_window);
    walk.does("and Esc", Do::Key(Esc), |g| !in_window(g));
    let one = walk.does("down picks the hand up", Do::Key(Down), card_held);
    assert_eq!(spot_said(&one), None, "a card held hides the word: {one}");
    walk.does("c keeps the album held", Do::Key(Char('c')), in_window);
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g) && card_held(g));
    let one = walk.does("and stows the hand", Do::Key(Esc), |g| !card_held(g));
    assert_eq!(spot_said(&one), WORD, "{one}");
    for mark in [JobMark::Copying, JobMark::Kept, JobMark::Refused] {
        let words = crate::gui::keep::mark_said(mark);
        let one = walk.does("back to the artists", back(), |g| matches!(here(g), LibraryNode::Artists(_)) && rows(g) == 3);
        assert!(one.contains("read-only"), "{one}");
        walk.does("the artist", open(2), |g| matches!(here(g), LibraryNode::Artist(_)));
        walk.comes("the albums", &walled, |g| cards(g) == 4);
        let one = walk.copies(&words, &[copy_of("artist", "artist:boukmanflow", mark)], |_| true);
        assert_eq!(spot_said(&one), Some(&*words), "{one}");
        let one = walk.does("a card held", Do::Key(Down), card_held);
        assert_eq!(spot_said(&one), Some(&*words), "a state never hides: {one}");
        walk.does("stowed", Do::Key(Esc), |g| !card_held(g));
    }

    // An album opened from the wall, and out by keys.
    let one = walk.does("an album of theirs", card(1), |g| matches!(here(g), LibraryNode::Album { .. }) && g.app.library.loading);
    assert_eq!(spot_said(&one), WORD, "{one}");
    assert!(one.starts_with("BoukmanflowHarbourLights") || w == 100, "{one}");
    walk.comes("its songs", &credited, |g| rows(g) == 4);
    walk.does("h", Do::Key(Char('h')), |g| matches!(here(g), LibraryNode::Artist(_)));
    walk.does("Backspace", Do::Key(Backspace), |g| matches!(here(g), LibraryNode::Artists(_)));

    // Search: how the copies of its songs stand, in a class and in an album.
    let found = |index: usize| Do::Press(Act::PaneRow(List::Search, index, RowVerb::Open));
    let depth = |gui: &Gui| gui.app.search.trail.len();
    walk.does("/ opens the box", Do::Key(Char('/')), |g| g.active == SEARCH_NAV && g.app.editing_query);
    walk.does("moon", Do::Type("moon"), |g| g.app.query == "moon");
    walk.does("Enter asks", Do::Key(Enter), |g| g.app.search_phase() == SearchPhase::Out);
    walk.comes("it lands", &|g| searches::land(g, "moon", searches::hits([1, 1, 3, 2, 0])), |g| g.app.search_phase() == SearchPhase::Landed);
    walk.does("a press opens Titles", found(2), |g| depth(g) == 1 && g.app.search.entries.len() == 4);
    let waits = keeping::job(77, "text:song 01", None, "queued", 1, serde_json::Value::Null);
    walk.copies("their copies", &[waits], |g| g.app.keep_marks_live());
    assert_eq!(walk.players[0].row_leads(), [" ", " ", "\u{25f7}", " "], "one waiting");
    walk.does("down onto a title", Do::Key(Down), |g| g.search_view.held);
    walk.does("c keeps it", Do::Key(Char('c')), in_window);
    walk.does("Esc shuts its window", Do::Key(Esc), |g| !in_window(g));
    walk.does("the way back", Do::Press(Act::SearchBack), |g| depth(g) == 0);
    walk.does("Albums", found(1), |g| depth(g) == 1);
    walk.does("the album found", found(1), |g| depth(g) == 2 && g.app.search.loading);
    let its = |gui: &mut Gui| {
        let song = |title: &str| searches::song_row(title, "Vela", None, None);
        searches::land_drill(gui, searches::songs_of(serde_json::json!([song("Rooftop Cypher"), song("Late Train Verse")])));
    };
    walk.comes("its songs", &its, |g| g.app.search.entries.len() == 3);
    walk.copies("their copies", &copies, |_| true);
    assert_eq!(walk.players[0].row_leads(), [" ", " ", "\u{2713}"], "one kept");

    // The server away and back, under an artist's wall and under the albums'.
    for (room, name) in [(ARTISTS_NAV, "Artists"), (ALBUMS_NAV, "Albums")] {
        walk.does(name, nav(room), |g| g.active == room);
        if room == ARTISTS_NAV {
            walk.comes("they land", &artists, |g| rows(g) == 3);
            walk.does("an artist", open(2), |g| matches!(here(g), LibraryNode::Artist(_)));
        }
        walk.comes("the wall", &walled, |g| cards(g) == 4);
        let one = walk.comes("no answer", &|g| g.app.connected = false, |g| !g.app.connected);
        assert_eq!(one, name, "the room's name alone");
        walk.does("Try again", Do::Press(Act::SrvRetry), |g| g.app.connecting);
        let root = |g: &Gui| matches!(here(g), LibraryNode::Artists(_) | LibraryNode::Albums(_));
        walk.comes("it answers", &|g| heard(g, peers_session()), |g| g.app.connected && root(g));
    }
}

/// What Files' keys move, as both faces read the model: where Files stands,
/// its cursor and whether the keyboard holds it, the filter, the queue's
/// songs in any order (a shuffle is a shuffle) and whether one plays, and
/// the windows up.
fn files_model(gui: &Gui) -> String {
    let mut songs: Vec<&str> = gui.app.queue.items.iter().map(|item| item.track.filepath.as_str()).collect();
    songs.sort_unstable();
    let files = (&gui.app.path, gui.app.files.state.selected(), gui.files_view.held, gui.app.filtering, &gui.app.files.filter);
    let up = (gui.app.queue.current.is_some(), ytdl_here::window_up(gui), gui.actions.sheet.is_some());
    format!("{files:?} {songs:?} {up:?}")
}

/// The listing of the folder Homework, under the one [`door_gui`] stands on,
/// landed: one song.
fn homework(gui: &mut Gui) {
    let metadata = TrackMetadata { duration: Some(328.0), ..TrackMetadata::default() };
    let filepath = "Music/Daft Punk/Homework/Da_Funk.mp3".to_string();
    let song = FileEntry { name: "Da_Funk.mp3".into(), kind: Some("mp3".into()), metadata: Some(FileMetadata { filepath, metadata: Some(metadata) }) };
    let listing = DirListing { path: "/Music/Daft Punk/Homework/".into(), directories: Vec::new(), files: vec![song] };
    let generation = gui.app.session_gen();
    let effects = gui.app.apply_event(News::Listing { listing: Box::new(listing), generation });
    gui.pend(effects);
}

/// The boxes the room's next pass rings in the accent, as the keyboard's
/// cursor is ringed.
fn ringed(stage: &Stage, gui: &Gui) -> Vec<egui::Rect> {
    let (room, ..) = laid_out(gui);
    let room = stage.cells.rect(room);
    let ring = egui::Stroke::new(1.0, Pal::now().accent);
    let (_, full) = stage.shot(gui, Vec::new(), false);
    let in_the_ring = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
        egui::Shape::Rect(rect) if rect.stroke == ring && room.contains_rect(rect.rect) => Some(rect.rect),
        _ => None,
    };
    full.shapes.iter().filter_map(in_the_ring).collect()
}

/// Files' keys drive the model the room's face draws, as they drive the
/// cells': through the window's loop, a turn after each key, Files in egui
/// and the same Gui with Files in cells stand alike after each of down
/// (which picks the cursor up where it rests, and the room rings its row on
/// that turn), PgDn (ten rows on), PgUp, down, up, Enter into a folder, h
/// out of it onto the row it came through, a, N and P on a song, Esc (the
/// cursor stowed, the ring gone), f and Esc (the filter opened and let go),
/// p, A and S (the folder played, queued and shuffled) and y (Add from
/// YouTube's window): where Files stands, its cursor, the filter, the
/// queue's songs, what plays and the windows up. With the filter open, a
/// press on a folder shuts the prompt as it opens the folder (Q-S2-5), so
/// the next p plays that folder and types nothing. Guards a key that reached
/// egui, a face drawing a stale cursor, and a letter typed into a prompt
/// nobody opened.
#[test]
fn the_files_keys_drive_the_model_the_face_draws() {
    let _en = crate::setup::tests::in_locale("en");
    let key = |gui: &mut Gui, code: KeyCode| {
        crate::gui::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
    };
    let (stage, beside) = (Stage::new(), Stage::new());
    let (mut gui, mut cells) = (door_gui(), door_gui());
    for gui in [&mut gui, &mut cells] {
        more_songs(gui, 20);
    }
    cells.chrome.forced = Some(CELLS_ROOM);
    stage.turn(&mut gui, Vec::new());
    beside.turn(&mut cells, Vec::new());
    // The cursor, and the queue's length, before the key. The folder holds
    // 23 songs.
    type Check = fn(&Gui, (Option<usize>, usize)) -> bool;
    fn at(gui: &Gui) -> Option<usize> {
        gui.app.files.state.selected()
    }
    let script: [(KeyCode, &str, Check); 19] = [
        (KeyCode::Down, "down picks the cursor up where it rests", |gui, (was, _)| gui.files_view.held && was.is_some() && at(gui) == was),
        (KeyCode::PageDown, "PgDn moves ten", |gui, (was, _)| at(gui) == was.map(|row| row + 10)),
        (KeyCode::PageUp, "PgUp moves ten back", |gui, (was, _)| at(gui) == was.map(|row| row - 10)),
        (KeyCode::Down, "down walks", |gui, (was, _)| at(gui) == was.map(|row| row + 1)),
        (KeyCode::Up, "up walks back", |gui, (was, _)| at(gui) == was.map(|row| row - 1)),
        (KeyCode::Enter, "Enter opens the folder", |gui, _| gui.app.path == "Music/Daft Punk/Homework"),
        (KeyCode::Char('h'), "h climbs out", |gui, (_, _)| gui.app.path == "Music/Daft Punk" && at(gui) == Some(1)),
        (KeyCode::Down, "down", |gui, (was, _)| at(gui) == was.map(|row| row + 1)),
        (KeyCode::Down, "down onto a song", |gui, _| matches!(gui.app.files.entries.get(at(gui).unwrap_or(0)), Some(Entry::Track { .. }))),
        (KeyCode::Char('a'), "a adds it to the end", |gui, (_, len)| gui.app.queue.items.len() == len + 1),
        (KeyCode::Char('N'), "N adds it next", |gui, (_, len)| gui.app.queue.items.len() == len + 1),
        (KeyCode::Char('P'), "P plays it now", |gui, (_, len)| gui.app.queue.items.len() == len + 1 && gui.app.queue.current.is_some()),
        (KeyCode::Esc, "Esc stows the cursor", |gui, _| !gui.files_view.held),
        (KeyCode::Char('f'), "f opens the filter", |gui, _| gui.app.filtering),
        (KeyCode::Esc, "Esc lets it go", |gui, _| !gui.app.filtering),
        (KeyCode::Char('p'), "p plays the folder", |gui, _| gui.app.queue.items.len() == 23 && gui.app.queue.current == Some(0)),
        (KeyCode::Char('A'), "A queues it all", |gui, (_, len)| gui.app.queue.items.len() == len + 23),
        (KeyCode::Char('S'), "S shuffles it", |gui, _| gui.app.queue.items.len() == 23 && gui.app.queue.current == Some(0)),
        (KeyCode::Char('y'), "y opens Add from YouTube's window", |gui, _| ytdl_here::window_up(gui)),
    ];
    for (code, what, check) in script {
        let before = (at(&gui), gui.app.queue.items.len());
        for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
            key(gui, code);
            if code == KeyCode::Enter {
                homework(gui);
            }
            stage.turn(gui, Vec::new());
        }
        assert!(check(&gui, before), "{what}: {}", files_model(&gui));
        assert_eq!(files_model(&gui), files_model(&cells), "{what}: the room's model, then the cells'");
        let cursor = gui.files_view.shown(at(&gui));
        if code == KeyCode::Down || code == KeyCode::Esc {
            let (_, geom, window) = laid_out(&gui);
            let first = window.map_or(0, |(first, _)| first);
            let rings = ringed(&stage, &gui);
            match cursor {
                Some(row) => {
                    let line = geom.rows.min.y + 20.0 * (row - first) as f32;
                    assert!(matches!(rings[..], [ring] if ring.min.y == line && ring.max.y == line + 20.0), "{what}: the cursor's row ringed: {rings:?}");
                }
                None => assert!(rings.is_empty(), "{what}: no ring: {rings:?}"),
            }
        }
    }

    // The filter open, a press on a folder, then p.
    let stage = Stage::new();
    let mut gui = door_gui();
    stage.turn(&mut gui, Vec::new());
    for c in ['f', 'h', 'o'] {
        key(&mut gui, KeyCode::Char(c));
    }
    stage.turn(&mut gui, Vec::new());
    assert!(gui.app.filtering && gui.app.files.filter == "ho", "the prompt open on \"ho\"");
    let index = gui.app.files.entries.iter().position(|entry| entry.label() == "Homework").expect("Homework among what is left");
    let point = on_room_row(&gui, index);
    let (presses, ..) = stage.press(&mut gui, point, egui::PointerButton::Primary);
    assert_eq!(presses, [(point, Some(Act::PaneRow(List::Files, index, RowVerb::Open)))]);
    assert_eq!(gui.app.path, "Music/Daft Punk/Homework", "the press opened the folder");
    assert!(!gui.app.filtering && gui.app.files.filter.is_empty(), "and shut the prompt");
    homework(&mut gui);
    stage.turn(&mut gui, Vec::new());
    key(&mut gui, KeyCode::Char('p'));
    let songs: Vec<&str> = gui.app.queue.items.iter().map(|item| item.track.filepath.as_str()).collect();
    assert_eq!(songs, ["Music/Daft Punk/Homework/Da_Funk.mp3"], "p plays the folder");
    assert!(!gui.app.filtering && gui.app.files.filter.is_empty(), "and types nothing");
}

/// Under a modal of the cells' or a popup of the chrome's, Files' room
/// answers nothing, as the frame round it: it is drawn as with the pointer
/// elsewhere, under a modal it asks for no hand, and none of its controls
/// takes a press or a right press. That holds under the servers' add form
/// too (D-S2-6), as it now does for the cells' Files (D-S3-39). A song's
/// sheet egui draws holds the pointer as a popup does, its catcher showing
/// the hand. The quit's gate holds no more than its own box: beside it a
/// press works the room, which lights to say so, as with nothing up, and
/// under it nothing does; a right press on a song beside it is heard and
/// opens no sheet, as no right press does in cells while a modal is up.
/// Guards D17 broken by the room: a press through a modal on a row or a verb
/// it hid.
#[test]
fn nothing_of_the_room_lights_shows_the_hand_or_acts_under_a_modal_or_a_popup() {
    let _en = crate::setup::tests::in_locale("en");
    // Files below a library's root, forty songs and more in it.
    let files = || {
        let mut gui = door_gui();
        more_songs(&mut gui, 34);
        gui
    };
    // Back, the filter at rest, a song's name, its add to the end, the thumb.
    let (stage, mut gui) = (Stage::new(), files());
    stage.turn(&mut gui, Vec::new());
    let (_, at, _) = laid_out(&gui);
    let points = [
        egui::pos2(at.left + 10.0, at.line_one.center()),
        egui::pos2(at.left + 60.0, at.line_two.center()),
        on_room_row(&gui, 4),
        on_room_verb(&gui, 4, 2),
        on_room_thumb(&gui),
    ];
    the_room_answers("Files", &files, &points, Some((points[2], Act::More(Tab::Files, 4))));
    let sheet: Over = ("a song's sheet", true, |gui| {
        gui.act(Act::More(Tab::Files, 4));
    });
    for over in OVER.into_iter().chain([sheet]) {
        the_room_is_dead("Files", &files, over, &points);
    }
}

/// What takes the pointer from the room up: its name, whether it is a popup
/// of the chrome's or a window egui draws, whose catcher shows the hand, and
/// how it comes up.
type Over = (&'static str, bool, fn(&mut Gui));

/// Those that come up over every room.
const OVER: [Over; 6] = [
    ("a playlist's delete gate", false, |gui| gui.playlists.confirm = Some("Road trip".into())),
    ("a Sonic dialog", false, |gui| gui.sonic.menu = Some(SonicSide::Start)),
    ("the add form", false, |gui| {
        gui.act(Act::SrvAdd);
    }),
    ("the DJ's question", false, |gui| gui.app.dj_chooser = Some(Default::default())),
    ("the server menu", true, |gui| gui.servers.drop_open = true),
    ("quick config", true, |gui| {
        gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
    }),
];

/// A point of the bar's, off the room.
const OFF_THE_ROOM: egui::Pos2 = egui::Pos2 { x: 300.0, y: 470.0 };

/// The pointer brought to `at`, and what the pass after it drew of the
/// frame, with whether it asked for the hand.
fn see(stage: &Stage, gui: &mut Gui, at: egui::Pos2) -> (Vec<egui::Shape>, bool) {
    gui.ui.pointer = Some(stage.cells.under(at));
    draw(gui);
    let _ = stage.pass(gui, vec![egui::Event::PointerMoved(at)]);
    let (_, full) = stage.shot(gui, Vec::new(), false);
    on_the_frame(stage, gui, &full)
}

/// With nothing up, and beside the quit's gate, each of `points` on the room
/// `up` draws lights, shows the hand and answers a press, the room's thumb by
/// taking hold of it. Under the gate's box, which takes its own presses, none
/// of that is so: the room is drawn as at rest there. A right press on
/// `song`, a point with the sheet it asks for, is heard in both but under the
/// box, and opens it only with nothing up.
fn the_room_answers(room: &str, up: &dyn Fn() -> Gui, points: &[egui::Pos2], song: Option<(egui::Pos2, Act)>) {
    let (left, right) = (egui::PointerButton::Primary, egui::PointerButton::Secondary);
    for gate in [false, true] {
        let what = format!("{room}, the gate {gate}");
        let (stage, mut gui) = (Stage::new(), up());
        gui.device.quit_gate = gate;
        let rest = see(&stage, &mut gui, OFF_THE_ROOM);
        let thumb = on_room_thumb(&gui);
        let boxed = |gui: &Gui, at: egui::Pos2| gate && matches!(gui.ui.hit(stage.cells.under(at)), Some(Act::Guard | Act::QuitSync(_)));
        for at in points.iter().copied() {
            let seen = see(&stage, &mut gui, at);
            let out = stage.pass(&gui, vec![button(at, left, true), button(at, left, false)]);
            let works = out.presses.iter().any(|(_, act)| act.as_ref().is_some_and(the_rooms));
            if boxed(&gui, at) {
                assert!(!seen.1 && seen.0 == rest.0, "{what}: under its box {at:?} is at rest");
                assert!(!works, "{what}: a press on its box at {at:?}: {:?}", out.presses);
                continue;
            }
            assert!(seen.1 && seen.0 != rest.0, "{what}: {at:?} lights");
            assert!(works || at == thumb, "{what}: a press at {at:?}, or the thumb taken: {:?}", out.presses);
        }
        let Some((at, sheet)) = song.clone() else { continue };
        let heard = if boxed(&gui, at) { Vec::new() } else { vec![(at, Some(sheet))] };
        let (_, contexts, _) = stage.press(&mut gui, at, right);
        assert_eq!(contexts, heard, "{what}: a right press on the song");
        assert_eq!(gui.actions.sheet.is_some(), !gate, "{what}: its sheet, only with nothing up");
    }
}

/// With `over` up the room `up` draws has none of its cells, and is drawn
/// with the pointer on any of `points` as with it elsewhere: nothing lights,
/// there is no hand but a catcher's, and no press and no right press works
/// any of its controls.
fn the_room_is_dead(room: &str, up: &dyn Fn() -> Gui, over: Over, points: &[egui::Pos2]) {
    let (over, catches, comes_up) = over;
    let what = format!("{room}, under {over}");
    let (stage, mut gui) = (Stage::new(), up());
    comes_up(&mut gui);
    let rest = see(&stage, &mut gui, OFF_THE_ROOM);
    assert_eq!(live(&gui, grid()).middle, Vec::<Rect>::new(), "{what}: none of the room's cells are its own");
    for at in points.iter().copied() {
        let (shapes, hand) = see(&stage, &mut gui, at);
        assert!(shapes == rest.0, "{what}: at {at:?} the room is drawn as with the pointer elsewhere");
        assert!(catches || !hand, "{what}: no hand at {at:?}");
        for of in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
            let out = stage.pass(&gui, vec![button(at, of, true), button(at, of, false)]);
            assert!(!out.presses.iter().any(|(_, act)| act.as_ref().is_some_and(the_rooms)), "{what}: a press at {at:?}: {:?}", out.presses);
            assert!(out.contexts.is_empty(), "{what}: a right press at {at:?}");
        }
    }
}

/// Under a modal, a popup or a window of the modal layer's the list rooms
/// answer nothing, as Files does, and light nothing and show no hand: forty
/// artists under a mood, with the Filters' opener, the moods' strip, its
/// clear and a letter; Genres' switch; a genre's way back, a song and its
/// verb; the filter, a row and the thumb. So it is under the playing song's
/// sheet, and under the Filters themselves, a cells modal that the egui
/// opener opened. Beside the quit's gate's box each lights and answers, as
/// with nothing up. Guards a mood let go, or a genre's kind changed, through a
/// window over them.
#[test]
fn nothing_of_a_list_room_lights_shows_the_hand_or_acts_under_a_modal_or_a_popup() {
    let _en = crate::setup::tests::in_locale("en");
    let rooms: [UnderTest; 3] = [
        ("forty artists under a mood", strips_gui, vec![FILTERS, Act::Mood(MoodAct::Drop), Act::LibJump(4), Act::BarFilter]),
        (
            "thirty genres",
            || {
                let names: Vec<String> = (0..30).map(|i| format!("genre {i:02}")).collect();
                let list: Vec<(&str, u32)> = names.iter().map(|name| (name.as_str(), 4)).collect();
                list_gui(GENRES_NAV, genres(&list))
            },
            vec![Act::GenreSource(GenreSource::Model), Act::GenreSource(GenreSource::Both), Act::BarFilter],
        ),
        ("a genre's songs", || genre_gui(60), vec![Act::LibBack, Act::BarPlay, Act::PaneRow(List::Library, 4, RowVerb::Queue)]),
    ];
    for room in rooms {
        the_library_room_yields(room);
    }
}

/// So do the walls and an album's page: sixty albums under a mood, on their
/// second page, with a card, the opener, the moods' strip and its clear, a
/// letter, the filter and both of the pager's arrows; an artist's, with his
/// way back; and an album's, with its way back, play, a song, its verb and
/// the thumb. Guards an album opened, or a page turned, through a window over
/// the wall.
#[test]
fn nothing_of_a_wall_or_an_album_lights_shows_the_hand_or_acts_under_a_modal_or_a_popup() {
    let _en = crate::setup::tests::in_locale("en");
    let rooms: [UnderTest; 3] = [
        (
            "sixty albums under a mood",
            || {
                let mut gui = walls_gui(60, None);
                relaxed(&mut gui, ALBUMS_NAV);
                land(&mut gui, lettered(60));
                gui.albums.wall.page = 1;
                gui
            },
            // The letter is S, whose first album is "S 42".
            vec![FILTERS, Act::Mood(MoodAct::Drop), Act::AlbJump(42), Act::BarFilter, Act::AlbPage(-1), Act::AlbPage(1)],
        ),
        ("an artist's twelve", || walls_gui(12, Some("Vela")), vec![Act::LibBack, Act::BarFilter, Act::AlbPage(1)]),
        ("an album's songs", || album_gui(60, None), vec![Act::LibBack, Act::BarPlay, Act::PaneRow(List::AlbumTracks, 4, RowVerb::Queue)]),
    ];
    for room in rooms {
        the_library_room_yields(room);
    }
}

/// So does Search: a class of thirty songs with the field, a chip that is off,
/// the way back, a song, its verb and the thumb. With the box open over the
/// menu, whose field asks for no hand and is lit already, nothing changes
/// under the pointer and no press reaches the field, a chip or a class through
/// a window; and its caret goes with the keys: nobody's under each of them but
/// the server menu, which any key closes on its way to the box. Guards a class
/// switched off, or the box opened, through a window over the room, and an
/// input method left on under one.
#[test]
fn nothing_of_search_lights_shows_the_hand_or_acts_under_a_modal_or_a_popup() {
    let _en = crate::setup::tests::in_locale("en");
    let titles = || {
        let mut gui = search_drill(2, |_| {});
        gui.act(Act::Chip(3));
        gui
    };
    the_library_room_yields(("thirty titles", titles, vec![Act::EditQuery, Act::Chip(3), Act::SearchBack, Act::PaneRow(List::Search, 4, RowVerb::Queue)]));

    let typing = || {
        let mut gui = search_gui([2, 3, 30, 2, 2]);
        searches::type_search(&mut gui, "light");
        gui
    };
    let (stage, mut gui) = (Stage::new(), typing());
    stage.turn(&mut gui, Vec::new());
    let typed = gui.ui.caret_at().expect("the open box's caret");
    let chip = stage.pass(&gui, Vec::new()).spots.into_iter().find(|(_, act)| *act == Act::Chip(1)).expect("a chip").0.center();
    let (_, at, _) = laid_out(&gui);
    let points = [egui::pos2(at.left + 60.0, at.top + 17.0), chip, on_room_row(&gui, 2)];
    for over in OVER {
        the_room_is_dead("the open box", &typing, over, &points);
        let mut gui = typing();
        over.2(&mut gui);
        stage.turn(&mut gui, Vec::new());
        assert!(gui.app.editing_query, "the box open under {}", over.0);
        assert_eq!(gui.ui.caret_at(), gui.servers.drop_open.then_some(typed), "under {}", over.0);
    }
}

/// Quick config and the empty queue's Recently played list take every key, so
/// the caret of the field open under them is nobody's while they stand, in
/// egui and in cells: Search's box, and Files' filter. Closed, the field has
/// it again where it stood. The window has the input method on, and types a
/// paste, wherever a caret is noted: quick config came up from the bar's
/// chevron over the open box, and the two spaces of a pasted line brought its
/// hand up and pressed the DJ's setting under it.
#[test]
fn quick_config_and_recently_played_take_the_caret_of_the_field_under_them() {
    let _en = crate::setup::tests::in_locale("en");
    type Step = fn(&mut Gui);
    let fields: [(&str, Step); 2] = [
        ("Search's box", |gui| {
            gui.act(Act::Nav(SEARCH_NAV));
            assert!(gui.app.editing_query, "the box opens by itself");
        }),
        ("Files' filter", |gui| gui.app.filtering = true),
    ];
    let over: [(&str, Step, Step); 2] = [
        (
            "quick config",
            |gui| {
                gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
                assert!(gui.dj.quick.is_some());
            },
            |gui| {
                gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Close));
            },
        ),
        (
            "Recently played",
            |gui| {
                gui.act(Act::DjRecentOpen);
            },
            |gui| {
                gui.act(Act::DjRecentClose);
            },
        ),
    ];
    for (drawn, faces) in [("in egui", FRAME), ("in cells", Faces::default())] {
        for (field, open) in fields {
            for (what, comes, goes) in over {
                let what = format!("{field} under {what}, {drawn}");
                let (stage, mut gui) = (Stage::new(), openers_gui(3));
                gui.chrome.forced = Some(faces);
                open(&mut gui);
                let turn = |gui: &mut Gui| {
                    stage.turn(gui, Vec::new());
                    gui.ui.caret_at()
                };
                let _ = turn(&mut gui);
                let stood = turn(&mut gui);
                assert!(stood.is_some(), "{what}: its caret with nothing over it");
                comes(&mut gui);
                for _ in 0..2 {
                    let caret = turn(&mut gui);
                    assert!(gui.dj.quick.is_some() || gui.dj.recent.is_some(), "{what}: it stands");
                    assert_eq!(caret, None, "{what}");
                }
                goes(&mut gui);
                assert_eq!(turn(&mut gui), stood, "{what}: closed");
            }
        }
    }
}

const FILTERS: Act = Act::Mood(MoodAct::Open { key: false });

/// A room of the Library's drill, or Search, how it comes up, and the controls
/// pressed there beside its fourth row or card, and the thumb where it lists
/// rows.
type UnderTest = (&'static str, fn() -> Gui, Vec<Act>);

/// The room lights and answers with nothing over it and under the quit's
/// gate ([`the_room_answers`]), and does neither under each of [`OVER`], the
/// playing song's sheet, and the Filters where it offers them
/// ([`the_room_is_dead`]).
fn the_library_room_yields((what, up, controls): UnderTest) {
    let (stage, mut gui) = (Stage::new(), up());
    stage.turn(&mut gui, Vec::new());
    let row = on_room_row(&gui, 4);
    // A song's verbs stand only under the pointer.
    gui.ui.pointer = Some(stage.cells.under(row));
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(row)]);
    }
    let spots = stage.pass(&gui, Vec::new()).spots;
    let thumb = laid_out(&gui).2.map(|_| on_room_thumb(&gui));
    let mut points: Vec<egui::Pos2> = [row].into_iter().chain(thumb).collect();
    for control in controls {
        // The opener and the strip's words do the same.
        let stand = spots.iter().filter(|(_, act)| *act == control).map(|(rect, _)| rect.center()).collect::<Vec<_>>();
        assert_eq!(stand.len(), if control == FILTERS { 2 } else { 1 }, "{what}: {control:?} stands");
        points.extend(stand);
    }
    let song = matches!(gui.app.pane().entries.get(4), Some(Entry::Track { .. })).then_some((row, Act::More(gui.app.tab, 4)));
    the_room_answers(what, &up, &points, song);

    let sheet: Over = ("the playing song's sheet", true, |gui| {
        gui.app.now_playing = Some(Track { filepath: "music/s00.mp3".into(), metadata: Default::default() });
        gui.act(Act::NowMore);
    });
    let filters: Over = ("the Filters", false, |gui| {
        gui.act(FILTERS);
    });
    let offered = moods::offered_here(&gui).then_some(filters);
    for over in OVER.into_iter().chain([sheet]).chain(offered) {
        the_room_is_dead(what, &up, over, &points);
    }
}

/// The script's dumps name the room's controls by what a press there works:
/// back, the filter at rest, Add from YouTube's door where it works; on a
/// song's row the pointer raised, the row's open on its name and each verb
/// on its own cells, for the face lists a row before its verbs (D-S2-27)
/// and a dump reads the last one listed on a cell; a kept filter on its
/// magnifier as on its words, and its clear; nothing on the crumb or the
/// thumb, nor on the door's word under the quit's gate, where a press on it
/// works nothing. Listed after its verbs, a row would name itself on every
/// verb's cells, and the tour would read a press on add to the end as one
/// that plays.
#[test]
fn hit_debug_names_the_rooms_controls() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = door_gui();
    more_songs(&mut gui, 20);
    stage.turn(&mut gui, Vec::new());
    let (_, at, _) = laid_out(&gui);
    let named = |gui: &Gui, point: egui::Pos2| hit_debug(gui, stage.cells.under(point));
    // Row 3, the first song's: the cell its middle is in is its own, for
    // neither row beside it reaches into that cell.
    let over = on_room_row(&gui, 3);
    let cell = stage.cells.under(over);
    let rows = stage.cells.rect(Rect { x: cell.x, y: cell.y, width: 1, height: 1 }).y_range();
    let row = egui::Rangef::new(at.rows.min.y + 60.0, at.rows.min.y + 80.0);
    assert!(row.contains(rows.min) && row.contains(rows.max), "the cell {rows:?} inside the row {row:?}");
    for _ in 0..3 {
        gui.ui.pointer = Some(cell);
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(over)]);
    }
    assert_eq!(named(&gui, over), Some(Some(Act::PaneRow(List::Files, 3, RowVerb::Open))), "the row, on its name");
    for j in 0..4 {
        assert_eq!(named(&gui, on_room_verb(&gui, 3, j)), Some(Some(row_verb(j, 3))), "verb {j}, on its own cells");
    }
    assert_eq!(named(&gui, egui::pos2(at.left + 10.0, at.line_one.center())), Some(Some(Act::BarBack)), "back");
    assert_eq!(named(&gui, egui::pos2(at.left + 60.0, at.line_one.center())), Some(None), "the crumb");
    assert_eq!(named(&gui, egui::pos2(at.left + 60.0, at.line_two.center())), Some(Some(Act::BarFilter)), "the filter at rest");
    let (door, act) = gui.chrome.spots.iter().find(|(_, act)| matches!(act, Act::Yt(_))).cloned().expect("the door's word");
    let word = Position { x: door.x + door.width / 2, y: door.y + door.height / 2 };
    assert_eq!(hit_debug(&gui, word), Some(Some(act)), "the door, where it works");
    assert_eq!(named(&gui, egui::pos2(at.right - 3.0, at.rows.min.y + 40.0)), Some(None), "the thumb");

    gui.device.quit_gate = true;
    stage.turn(&mut gui, Vec::new());
    assert_eq!(hit_debug(&gui, word), Some(None), "the door's word under the quit's gate");
    gui.device.quit_gate = false;

    gui.app.files.apply_filter("digital".into());
    stage.turn(&mut gui, Vec::new());
    assert_eq!(named(&gui, egui::pos2(at.left + 14.0, at.line_two.center())), Some(Some(Act::BarFilter)), "the kept filter's magnifier");
    assert_eq!(named(&gui, egui::pos2(at.left + 34.0, at.line_two.center())), Some(Some(Act::BarFilter)), "its words");
    let clear = gui.chrome.spots.iter().find(|(_, act)| *act == Act::BarClear).map(|(rect, _)| *rect).expect("its clear");
    let middle = Position { x: clear.x + clear.width / 2, y: clear.y + clear.height / 2 };
    assert_eq!(hit_debug(&gui, middle), Some(Some(Act::BarClear)), "its clear");
}

/// The script's dumps name Search's controls as they name the other rooms':
/// the field at rest and open, each chip by its class, the way back inside a
/// drill and nothing on its line at the menu, and a row by the entry it
/// stands for, the class under a hidden one its own. Guards a tour that reads
/// a press on the field as one on nothing.
#[test]
fn hit_debug_names_searchs_controls() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = search_gui([2, 3, 30, 2, 2]);
    gui.act(Act::Chip(1));
    let named = |gui: &mut Gui, down: f32| {
        stage.turn(gui, Vec::new());
        let (_, at, _) = laid_out(gui);
        // In a cell of the piece's own: of two that share one, a dump reads
        // the lower.
        hit_debug(gui, stage.cells.under(egui::pos2(at.left + 12.0, at.top + down)))
    };
    let opens = |index: usize| Some(Some(Act::PaneRow(List::Search, index, RowVerb::Open)));
    assert_eq!(named(&mut gui, 17.0), Some(Some(Act::EditQuery)), "the field");
    assert_eq!(named(&mut gui, 52.0), Some(Some(Act::Chip(0))), "the first chip");
    assert_eq!(named(&mut gui, 74.0), Some(None), "the count at the menu");
    assert_eq!(named(&mut gui, 90.0), opens(0), "the first class");
    assert_eq!(named(&mut gui, 118.0), opens(2), "and the one after the hidden");
    let chip = gui.chrome.spots.iter().find(|(_, act)| *act == Act::Chip(4)).map(|(rect, _)| *rect).expect("the last chip");
    let middle = Position { x: chip.x + chip.width / 2, y: chip.y + chip.height / 2 };
    assert_eq!(hit_debug(&gui, middle), Some(Some(Act::Chip(4))), "the last chip");

    searches::open(&mut gui, 2);
    assert_eq!(named(&mut gui, 74.0), Some(Some(Act::SearchBack)), "the way back");
    searches::type_search(&mut gui, "light");
    assert_eq!(named(&mut gui, 17.0), Some(Some(Act::EditQuery)), "the open field");
}

/// Between its list and an artist's wall the Artists room goes from one face
/// of the frame's to another. A press, or a right press, aimed at an artist's
/// row as the frame drew the list, and heard by the pass of the frame that
/// drew the wall in its place, works nothing: the album that came to stand
/// under it is not opened, and none of the cells' is there to take it. Back
/// out of the wall the list stands again, and a press on a row opens it.
/// Guards an album opened by the hand that was still on its artist.
#[test]
fn a_press_that_spans_the_drill_into_a_wall_works_nothing() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let albums = |artist: &str| {
        let album = |i: usize| Album { name: Some(format!("Album {i}")), artist: Some(artist.into()), ..Default::default() };
        LibraryData::Albums((0..12).map(album).collect())
    };
    for of in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
        let mut gui = list_gui(ARTISTS_NAV, artists(3));
        stage.turn(&mut gui, Vec::new());
        // On the artist's name, where the wall's first card stands then.
        let at = on_room_row(&gui, 2) - egui::vec2(60.0, 0.0);
        for _ in 0..2 {
            stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
        }
        // Enter opened the artist as the hand came down.
        gui.act(Act::PaneRow(List::Library, 3, RowVerb::Open));
        land(&mut gui, albums("Crtist 02"));
        let (presses, contexts, _) = stage.turn(&mut gui, vec![button(at, of, true)]);
        let mark = gui.middle.mark.as_ref().expect("the frame's slot");
        assert_eq!((mark.face, gui.ui.hit(stage.cells.under(at))), (Some(middle::Room::Wall), None), "{of:?}: the wall stands there, egui's");
        assert_eq!(hit_debug(&gui, stage.cells.under(at)), Some(Some(Act::AlbCell(0))), "{of:?}: its first card under the hand");
        assert!(presses.iter().chain(&contexts).all(|(_, act)| act.is_none()), "{of:?}: {presses:?} {contexts:?}");
        stage.turn(&mut gui, vec![button(at, of, false)]);
        assert_eq!(gui.app.library_stack.here(), &LibraryNode::Artist("Crtist 02".into()), "{of:?}: the wall stands, no album opened");

        gui.act(Act::LibBack);
        stage.turn(&mut gui, Vec::new());
        let (presses, ..) = stage.press(&mut gui, at, egui::PointerButton::Primary);
        assert_eq!(presses, [(at, Some(Act::PaneRow(List::Library, 3, RowVerb::Open)))], "{of:?}: the list again");
        assert_eq!(gui.app.library_stack.here(), &LibraryNode::Artist("Crtist 02".into()), "{of:?}: its row opened");
    }
}

/// `n` albums for a wall, "A 00" to "Z ..", in alphabetical order.
fn lettered(n: usize) -> LibraryData {
    let name = |i: usize| format!("{} {i:02}", char::from(b'A' + (i * 26 / n) as u8));
    let album = |i: usize| Album { name: Some(name(i)), artist: Some("Vela".into()), album_art_file: Some(format!("{i}.jpeg")), ..Default::default() };
    LibraryData::Albums((0..n).map(album).collect())
}

/// The Albums room's wall of `n` albums, and `artist`'s over it where one is
/// named: the Artists room opened on him, his own `n` albums landed.
fn walls_gui(n: usize, artist: Option<&str>) -> Gui {
    let mut gui = frame_gui(0);
    gui.act(Act::Nav(ALBUMS_NAV));
    land(&mut gui, lettered(n));
    if let Some(artist) = artist {
        gui.act(Act::Nav(ARTISTS_NAV));
        land(&mut gui, LibraryData::Artists(vec![artist.into()]));
        gui.act(Act::PaneRow(List::Library, 1, RowVerb::Open));
        land(&mut gui, lettered(n));
    }
    gui
}

/// The first of twelve albums opened from the Albums room's wall, or from
/// `artist`'s where one is named, its `n` songs landed: "Song 00" on,
/// numbered, every third another artist's.
fn album_gui(n: usize, artist: Option<&str>) -> Gui {
    let song = |i: usize| {
        let by = if i % 3 == 2 { "Orbit" } else { "Vela" };
        let (title, artist) = (Some(format!("Song {i:02}")), Some(by.to_string()));
        let metadata = TrackMetadata { title, artist, track: Some(i as u32 + 1), duration: Some(200.0), ..TrackMetadata::default() };
        Track { filepath: format!("music/s{i:02}.mp3"), metadata }
    };
    let mut gui = walls_gui(12, artist);
    gui.act(Act::AlbCell(0));
    land(&mut gui, LibraryData::Tracks((0..n).map(song).collect()));
    gui
}

/// A press on a card goes to the album of the wall it was drawn on. Aimed at
/// an artist's wall and heard by the pass after `2` brought the Albums room
/// up, whose wall has a card in the same place, it opens nothing: the Albums
/// room stands from its cache, no list landed between the two, and the cards
/// are the same number down each list. On the wall that stands, a press opens
/// its album through the duties, and closes the open filter. Guards the
/// Albums room's fourth album, opened by a press on an artist's fourth.
#[test]
fn a_press_that_spans_two_walls_works_nothing() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let mut gui = walls_gui(12, Some("Vela"));
    stage.turn(&mut gui, Vec::new());
    assert_eq!(gui.middle.mark.as_ref().and_then(|mark| mark.face), Some(middle::Room::Wall), "his wall");
    let at = on_room_row(&gui, 3);
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
    }
    let landed = gui.app.albums_rev;
    gui.act(Act::Nav(ALBUMS_NAV));
    let (presses, ..) = stage.turn(&mut gui, vec![button(at, left, true)]);
    assert_eq!((gui.app.albums_rev, hit_debug(&gui, stage.cells.under(at))), (landed, Some(Some(Act::AlbCell(3)))), "the other wall's card, no list landed");
    assert_eq!(presses, [(at, None)], "the press is nobody's");
    stage.turn(&mut gui, vec![button(at, left, false)]);
    assert!(matches!(gui.app.library_stack.here(), LibraryNode::Albums(_)), "no album opened");

    gui.act(Act::BarFilter);
    let (presses, ..) = stage.press(&mut gui, at, left);
    assert_eq!(presses, [(at, Some(Act::AlbCell(3)))]);
    let LibraryNode::Album { name, .. } = gui.app.library_stack.here() else { panic!("an album opened") };
    assert_eq!((name.as_str(), gui.app.filtering), ("G 03", false), "the fourth, and the prompt shut");
}

/// The ring round the card the keyboard holds closes inside the wall's paint
/// and nothing is painted over it, so all four of its sides show: the first
/// card's of an artist's wall, whose left reaches into the nav's air and whose
/// top stands on line two's foot, with the filter at rest and open; and the
/// last card's of a page that ends on the bar's top, under both strips, or 4
/// short of it, over key hints with one line kept, where its foot stands on
/// the bar's top instead of 6 under the card. At every scale the window is
/// drawn at. Guards a ring with its top under the filter's box, its left cut
/// at the room's edge, or no foot.
#[test]
fn the_ring_round_a_held_card_closes_inside_the_walls_paint() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = studio::Pal::now();
    let held = |mut gui: Gui, cursor: usize| {
        draw(&mut gui);
        let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
        (wall.cursor, wall.held) = (cursor, true);
        gui
    };
    let open = || {
        let mut gui = walls_gui(12, Some("Vela"));
        gui.act(Act::BarFilter);
        gui
    };
    let both = || {
        let mut gui = walls_gui(60, None);
        relaxed(&mut gui, ALBUMS_NAV);
        land(&mut gui, lettered(60));
        gui
    };
    let hints = || {
        let mut gui = walls_gui(60, None);
        gui.config.gui.key_hints = true;
        gui.ui.key_hints = true;
        gui
    };
    // The wall, the card, and how far under it the ring's foot stands.
    let walls: [(&str, Gui, usize, f32); 4] = [
        ("an artist's first card", walls_gui(12, Some("Vela")), 0, 6.0),
        ("the same under the open filter", open(), 0, 6.0),
        ("the last under both strips", both(), 5, 0.0),
        ("the last over the tips line", hints(), 5, 4.0),
    ];
    for (what, gui, cursor, under) in walls {
        let mut gui = held(gui, cursor);
        draw(&mut gui);
        for ppp in [1.0, 1.15, 1.25, 1.5, 2.0] {
            let what = format!("{what}, at {ppp}");
            let stage = Stage::sized(100, 30, ppp);
            let (out, full) = stage.shot(&gui, Vec::new(), false);
            let card = out.spots.iter().find(|(_, act)| *act == Act::AlbCell(cursor)).map(|(rect, _)| *rect).expect("the card");
            let ring = |shape: &egui::Shape| match shape {
                egui::Shape::Rect(rect) if rect.stroke == egui::Stroke::new(1.0, pal.accent) && rect.rect.contains_rect(card.shrink(1.0)) && rect.rect.width() < 120.0 => Some(rect.rect),
                _ => None,
            };
            let drew = full.shapes.iter().enumerate().find_map(|(k, clipped)| ring(&clipped.shape).map(|rect| (k, clipped.clip_rect, rect)));
            let (k, clip, rect) = drew.unwrap_or_else(|| panic!("{what}: its ring"));
            assert!(clip.expand(0.01).contains_rect(rect), "{what}: {rect:?} inside the paint {clip:?}");
            assert!((rect.min.x - (card.min.x - 6.0)).abs() < 0.01 && (rect.max.x - (card.max.x + 6.0)).abs() < 0.01, "{what}: {rect:?} round {card:?}");
            assert!((rect.max.y - (card.max.y + under)).abs() <= 1.0 / ppp + 0.01, "{what}: its foot {under} under the card: {rect:?} {card:?}");
            for over in &full.shapes[k + 1..] {
                let egui::Shape::Rect(shape) = &over.shape else { continue };
                let painted = shape.rect.intersect(over.clip_rect).intersect(rect);
                let hides = shape.fill != egui::Color32::TRANSPARENT && painted.width() > 0.01 && painted.height() > 0.01;
                assert!(!hides || rect.shrink(1.0).contains_rect(painted), "{what}: {painted:?} over the ring {rect:?}");
            }
        }
    }
}

/// The covers a wall drew hold their textures no longer than it is up: a page
/// with fewer cards lets go of the rest, and another room of all of them, the
/// next time the wall comes back making its own again. Held by their slots for
/// the session, a wide window's page would keep its covers through every other
/// room.
#[test]
fn a_walls_covers_let_their_textures_go_with_the_wall() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = walls_gui(8, None);
    for i in 0..8 {
        gui.app.art.insert(format!("{i}.jpeg"), crate::tui::art::Art::from_rgb(8, 8, vec![90; 8 * 8 * 3]));
    }
    let textures = |gui: &mut Gui| {
        stage.turn(gui, Vec::new());
        stage.ctx.tex_manager().read().num_allocated()
    };
    gui.act(Act::Nav(FILES_NAV));
    let before = textures(&mut gui);
    gui.act(Act::Nav(ALBUMS_NAV));
    assert_eq!(textures(&mut gui), before + 6, "a cover to a card");
    gui.act(Act::AlbPage(1));
    assert_eq!(textures(&mut gui), before + 2, "the last page's two");
    gui.act(Act::AlbPage(-1));
    assert_eq!(textures(&mut gui), before + 6);
    gui.act(Act::Nav(FILES_NAV));
    assert_eq!(textures(&mut gui), before, "none once the wall is gone");
}

/// At rest Files' room asks for no pass: the pointer on the crumb, on a
/// folder's row, on a song's name with its verbs up, on the ground under the
/// rows, and on the open filter, whose caret is steady. On a control with a
/// tooltip (back, the filter at rest, play, a song's add to the end) it asks
/// for the pass its dwell ends in, the sooner of what the frame owes, which
/// hangs the tooltip as a part with nothing cut out of it, and none after
/// that. A pass owed at rest would draw the player a hundred times a second;
/// one not owed would leave a tooltip waiting for the hand to move.
#[test]
fn the_room_asks_no_pass_at_rest_and_its_tooltips_wake_it() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = door_gui();
    stage.turn(&mut gui, Vec::new());
    let (_, at, _) = laid_out(&gui);
    let (one, two) = (at.line_one.center(), at.line_two.center());
    let settle = |gui: &mut Gui, to: egui::Pos2| {
        gui.ui.pointer = Some(stage.cells.under(to));
        draw(gui);
        let _ = stage.pass(gui, vec![egui::Event::PointerMoved(to)]);
        let _ = stage.pass(gui, Vec::new());
        stage.shot(gui, Vec::new(), false)
    };
    let still = |gui: &mut Gui, to: egui::Pos2, what: &str| {
        let (out, full) = settle(gui, to);
        assert_eq!(out.wake, None, "{what}");
        assert_eq!(full.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX, "{what}: nor does egui ask for one");
    };
    let (folder, song) = (on_room_row(&gui, 1), on_room_row(&gui, 4));
    still(&mut gui, egui::pos2(at.left + 60.0, one), "on the crumb");
    still(&mut gui, folder, "on a folder's row");
    still(&mut gui, song, "on a song's name, its verbs up");
    still(&mut gui, egui::pos2(at.left + 100.0, at.rows.max.y - 4.0), "on the ground under the rows");
    gui.act(Act::BarFilter);
    gui.app.files.apply_filter("da".into());
    still(&mut gui, egui::pos2(at.left + 60.0, two), "on the open filter");
    gui.act(Act::BarClear);

    stage.turn(&mut gui, Vec::new());
    let play = gui.chrome.spots.iter().find(|(_, act)| *act == Act::BarPlay).map(|(rect, _)| stage.cells.rect(*rect).center()).expect("play");
    let dwell = crate::kit::TIP_DELAY;
    let tipped = [
        (egui::pos2(at.left + 10.0, one), "back"),
        (egui::pos2(at.left + 60.0, two), "the filter"),
        (play, "play"),
        (on_room_verb(&gui, 4, 2), "a song's add to the end"),
    ];
    for (to, what) in tipped {
        let (out, _) = settle(&mut gui, to);
        let parts = out.parts.len();
        assert!(out.wake.is_some_and(|wake| wake > Duration::ZERO && wake <= dwell), "{what}: {:?}", out.wake);
        stage.clock.set(stage.clock.get() + dwell.as_secs_f64());
        let (out, _) = settle(&mut gui, to);
        assert_eq!((out.parts.len(), out.wake), (parts + 1, None), "{what}: its tooltip, a part of its own");
        assert!(out.parts.last().is_some_and(|part| part.holes.is_empty()), "{what}: with nothing cut out of it");
    }
}

/// Without a panel, as `MSTREAM_WINDOW_CELLS=1` leaves the window, Files is
/// the cells' as a terminal draws it: no slot of the frame's and nothing the
/// chrome claims, its line one, its filter and its rows drawn and registered
/// by the cells, a song's right press among them; and so is a peer's, its
/// line one saying read-only. With the frame's faces on, a peer's Files is
/// a part of the frame as one's own server's is: its slot and its view, the
/// cells drawing and registering nothing there, the chrome claiming it with
/// the nav and the queue. An egui room without the panel would leave Files
/// blank, and cells left drawn under egui's would take its presses.
#[test]
fn the_window_keeps_the_terminals_files_without_the_panel_and_egui_has_a_peers_with_it() {
    if crate::setup::tests::in_own_process(&["en"]).is_none() {
        return;
    }
    // SAFETY: this process runs this test alone (`in_own_process`).
    unsafe { std::env::set_var("MSTREAM_WINDOW_CELLS", "1") };
    assert!(!crate::gui::window::panel::wanted(), "the variable sets the panel aside");
    unsafe { std::env::remove_var("MSTREAM_WINDOW_CELLS") };
    assert!(crate::gui::window::panel::wanted(), "and with none the panel stands");

    let mut gui = door_gui();
    gui.chrome.forced = None;
    assert_eq!(faces(&gui), Faces::default());
    let rows = draw(&mut gui);
    assert!(gui.middle.mark.is_none() && gui.chrome.claims == Claims::default(), "no slot of the frame's, nothing claimed");
    let room = gui.room_rect();
    let line = |y: u16| rows[usize::from(y)].chars().skip(usize::from(room.x)).collect::<String>();
    assert!(line(room.y).contains("Music/Daft Punk"), "line one in cells: {:?}", line(room.y));
    assert_eq!(gui.ui.hit(Position { x: room.x, y: room.y }), Some(Act::BarBack));
    assert_eq!(gui.ui.hit(Position { x: room.x + 2, y: room.y + 1 }), Some(Act::BarFilter));
    let song = Position { x: room.x + 5, y: room.y + 3 + 4 };
    assert_eq!((gui.ui.hit(song), gui.ui.hit_context(song)), (Some(Act::PaneRow(List::Files, 4, RowVerb::Open)), Some(Act::More(Tab::Files, 4))));

    let mut gui = frame_gui(3);
    gui.app.session.peer = Some(("http://host:3000".into(), 3));
    let song = Position { x: 20, y: 6 };
    for faces in [None, Some(FRAME)] {
        gui.chrome.forced = faces;
        let rows = draw(&mut gui);
        let room = |y: usize| rows[y].chars().skip(17).take(47).collect::<String>();
        if faces.is_none() {
            assert!(gui.middle.mark.is_none() && gui.chrome.claims == Claims::default(), "a peer's without the panel: no slot, nothing claimed");
            assert!(room(2).starts_with("Files · read-only"), "the cells' line one: {:?}", rows[2]);
            assert_eq!((gui.ui.hit(song), gui.ui.hit_context(song)), (Some(Act::PaneRow(List::Files, 1, RowVerb::Open)), Some(Act::More(Tab::Files, 1))));
            continue;
        }
        let mark = gui.middle.mark.as_ref().expect("the frame's slot");
        assert_eq!((mark.parts.room, mark.room.is_some()), (Some(ROOM), true), "a peer's Files: a part, and its slot");
        assert!(files_view(&gui).is_some(), "and its view");
        assert_eq!(gui.chrome.claims.context, [NAV, ROOM, QUEUE], "claimed with the frame's others");
        assert!((1..25).all(|y| room(y).trim().is_empty()), "nothing of the cells':\n{}", rows.join("\n"));
        assert_eq!((gui.ui.hit(song), gui.ui.hit_context(song)), (None, None), "nor a press");
    }
}

/// While egui draws a page of a peer's in the running loop, a frame and its
/// pass at a time, what its copies are known by lives on from one frame to
/// the next, and through everything that can come up over the page, open as
/// long as it likes: the marks once looked up, the poll a copy under way
/// keeps, and the visit in which the word stood. Under a dialog, a popup and
/// the quit's gate the spot is drawn and takes no press; its gate closed
/// meanwhile, it answers again once they are gone, for the visit alone holds
/// it then. So for the word and for a copy's state, in Files, on an album's
/// page and on an artist's wall; and in the lists and the search that have
/// marks alone. Guards a slot that skips its page's duties under a modal: the
/// next frame let go of the marks, the poll and the visit, and the word was
/// gone when the dialog was.
#[test]
fn a_peers_page_keeps_its_marks_and_its_visit_frame_after_frame_under_every_dialog() {
    use crate::tui::app::keep::KeepWatch;
    let _en = crate::setup::tests::in_locale("en");
    let spot = |gui: &Gui| spot_up(gui).map(|spot| (spot.words.words, spot.words.act, spot.shown));
    // The windows only a page with a copy of its own opens.
    const ITS_OWN: [&str; 3] = ["Keep a copy", "Where copies land", "the Into a folder chooser"];
    let pages = peers_pages().into_iter().flat_map(|page| [None, Some(JobMark::Kept)].map(|own| (page, own)));
    for (page, own) in pages.filter(|(page, own)| page.own.is_some() || own.is_none()) {
        for (over, up) in keeping::over_a_page().into_iter().filter(|(over, _)| page.own.is_some() || !ITS_OWN.contains(over)) {
            let what = format!("{over} over {}, its own copy {own:?}", page.what);
            let (stage, mut gui) = (Stage::new(), keeping::peer_gui());
            gui.chrome.forced = Some(FRAME);
            gui.queue_open = over == keeping::RECENTLY_PLAYED;
            (page.up)(&mut gui);
            stage.turn(&mut gui, Vec::new());
            while !keeping::land_lookups(&mut gui, &peers_jobs(&page, own)).is_empty() {
                stage.turn(&mut gui, Vec::new());
            }
            let words = if own.is_some() { "kept" } else { "keep a copy" };
            let said = |act: Option<Act>| page.own.map(|_| (words.to_string(), act, true));
            stage.turn(&mut gui, Vec::new());
            let (wears, worked) = (marks_up(&gui), gui.app.keep_marks_worked());
            assert!(wears.iter().any(Option::is_some), "{what}: its copies say how they stand: {wears:?}");
            for _ in 0..3 {
                stage.turn(&mut gui, Vec::new());
                assert_eq!((spot(&gui), marks_up(&gui)), (said(Some(Act::KeepWord)), wears.clone()), "{what}: at rest");
                assert_eq!(gui.app.keep_marks_worked(), worked, "{what}: worked out once");
            }

            up(&mut gui);
            if gui.queue_open {
                // Its list hangs from the chip the last pass drew, and only
                // now has the queue songs to offer one for.
                stage.turn(&mut gui, Vec::new());
                gui.act(Act::DjRecentOpen);
            }
            gui.app.keep.gate.view.as_mut().unwrap().destination = None;
            for _ in 0..4 {
                stage.turn(&mut gui, Vec::new());
                assert!(gui.modal_open() || gui.servers.drop_open, "{what}: it is up");
                assert_eq!((spot(&gui), marks_up(&gui)), (said(None), wears.clone()), "{what}: under it");
                assert_eq!(gui.app.keep_marks_worked(), worked, "{what}: the marks it had");
                assert!(gui.app.keep_marks_live() && gui.app.keep.watch != KeepWatch::Away, "{what}: and their poll");
            }

            keeping::put_away(&mut gui);
            stage.turn(&mut gui, Vec::new());
            assert_eq!((spot(&gui), marks_up(&gui)), (said(Some(Act::KeepWord)), wears), "{what}: gone, a button again");
        }
    }
}

/// Where the last pass laid Keep a copy's spot out on a peer's page, with
/// nothing up.
fn on_the_word(stage: &Stage, gui: &Gui) -> egui::Rect {
    let spots = stage.pass(gui, Vec::new()).spots;
    spots.iter().find(|(_, act)| *act == Act::KeepWord).map(|(rect, _)| *rect).expect("the page's spot")
}

/// Whatever comes up over a page of a peer's that egui draws and that has a
/// copy of its own, a folder, an album or an artist's wall, its spot stands in
/// line one as it stood at rest and is dead: with the pointer on it nothing of
/// the frame changes, there is no hand but one for a control of what is up,
/// the pass lists no such control, and no press and no right press there opens
/// Keep a copy. So for the word and a copy that is kept, in Files for one on
/// its way and one that failed too, under every dialog, popup and window there
/// is and under the quit's gate. With nothing up each lights, shows the hand and opens the
/// window. Guards a word that lights under a dialog, that a press reaches
/// through it, or that leaves line one as the dialog opens.
#[test]
fn a_peers_spot_stands_at_rest_and_dead_under_every_dialog() {
    let _en = crate::setup::tests::in_locale("en");
    // The texts and vectors of the spot, wherever else the frame changed.
    let at_the_spot = |shapes: &[egui::Shape], spot: egui::Rect| -> Vec<egui::Shape> {
        let inside = |shape: &&egui::Shape| !matches!(shape, egui::Shape::Noop) && spot.expand(1.0).contains_rect(shape.visual_bounding_rect());
        shapes.iter().filter(inside).cloned().collect()
    };
    let [folder, album, wall, ..] = peers_pages();
    let states = [
        (folder, None),
        (folder, Some(JobMark::Kept)),
        (folder, Some(JobMark::Copying)),
        (folder, Some(JobMark::Failed)),
        (album, None),
        (album, Some(JobMark::Kept)),
        (wall, None),
        (wall, Some(JobMark::Kept)),
    ];
    for (page, own) in states {
        // The window of a copy under way chooses nothing, so nor where.
        let opens = |what: &str| own != Some(JobMark::Copying) || what != "Where copies land";
        for (what, up) in keeping::over_a_page().into_iter().filter(|(what, _)| opens(what)) {
            let what = format!("{}, {own:?} under {what}", page.what);
            let (stage, mut gui) = (Stage::new(), peers_gui(page.up, &peers_jobs(&page, own)));
            gui.queue_open = what.ends_with(keeping::RECENTLY_PLAYED);
            stage.turn(&mut gui, Vec::new());
            let spot = on_the_word(&stage, &gui);
            let open = see(&stage, &mut gui, OFF_THE_ROOM).0;
            let lit = see(&stage, &mut gui, spot.center());
            assert!(lit.1 && at_the_spot(&lit.0, spot) != at_the_spot(&open, spot), "{what}: with nothing up it lights");
            assert!(!at_the_spot(&open, spot).is_empty(), "{what}: it is drawn");

            up(&mut gui);
            if gui.queue_open {
                stage.turn(&mut gui, Vec::new());
                gui.act(Act::DjRecentOpen);
            }
            let rest = see(&stage, &mut gui, OFF_THE_ROOM).0;
            assert!(gui.modal_open() || gui.servers.drop_open, "{what}: it is up");
            assert_eq!(at_the_spot(&rest, spot), at_the_spot(&open, spot), "{what}: the spot as at rest");
            let over = see(&stage, &mut gui, spot.center());
            assert!(over.0 == rest, "{what}: nothing lights");
            assert!(!stage.pass(&gui, Vec::new()).spots.iter().any(|(_, act)| *act == Act::KeepWord), "{what}: no control");
            for of in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
                let out = stage.pass(&gui, vec![button(spot.center(), of, true), button(spot.center(), of, false)]);
                let dead = !out.presses.iter().chain(&out.contexts).any(|(_, act)| *act == Some(Act::KeepWord)) && out.contexts.iter().all(|(_, act)| act.is_none());
                assert!(dead, "{what}: {:?} {:?}", out.presses, out.contexts);
                assert!(!over.1 || of != egui::PointerButton::Primary || out.presses.iter().any(|(_, act)| act.is_some()), "{what}: a hand for nothing");
            }
        }

        // With nothing up its press is Keep a copy's.
        let what = format!("{}, {own:?}", page.what);
        let (stage, mut gui) = (Stage::new(), peers_gui(page.up, &peers_jobs(&page, own)));
        stage.turn(&mut gui, Vec::new());
        let spot = on_the_word(&stage, &gui);
        let (presses, ..) = stage.press(&mut gui, spot.center(), egui::PointerButton::Primary);
        assert_eq!(presses, [(spot.center(), Some(Act::KeepWord))], "{what}");
        assert!(gui.app.keep.flow.is_some(), "{what}: its window");
    }
}

/// A peer's folder, its rows wearing marks, answers as one's own does: the
/// way back, the filter, a marked song's name, its verb and a marked folder's
/// row each light, show the hand and act, with nothing up and beside the
/// quit's gate's box, where Keep a copy's spot alone is dead; and none does
/// under a modal or a popup. A right press on the song opens its sheet with
/// nothing up. Guards rows that die with the spot, and a room that answers
/// through a dialog on a peer alone.
#[test]
fn a_peers_folder_answers_under_the_quits_gate_and_under_nothing_else() {
    let _en = crate::setup::tests::in_locale("en");
    let folder = || {
        let mut gui = peers_gui(marked_folder, &marked_jobs(Some(JobMark::Kept)));
        gui.queue_open = true;
        gui
    };
    let (stage, mut gui) = (Stage::new(), folder());
    stage.turn(&mut gui, Vec::new());
    let (_, at, _) = laid_out(&gui);
    let points = [
        egui::pos2(at.left + 10.0, at.line_one.center()),
        egui::pos2(at.left + 60.0, at.line_two.center()),
        on_room_row(&gui, 2),
        on_room_row(&gui, 3),
        on_room_verb(&gui, 3, 2),
    ];
    the_room_answers("a peer's folder", &folder, &points, Some((points[3], Act::More(Tab::Files, 3))));
    for over in OVER {
        the_room_is_dead("a peer's folder", &folder, over, &points);
    }
}

/// A row's mark says itself in a tooltip of its own, a part of the pass with
/// nothing cut out of it, once the pointer has stood on it for the dwell: the
/// pass before says when it is to come (`Out.wake`), none is asked for after
/// it, and none with the pointer on the row's name or on a lead with no mark.
/// A mark that lands under a pointer at rest is owed a pass at once, and
/// brings its tooltip a dwell later, the hand still. The press there is its
/// row's. Guards a tooltip cut away with its row, one that waits for the hand
/// to move, and a pass owed for ever under a mark.
#[test]
fn a_marks_tooltip_hangs_from_its_row_and_the_pass_that_brings_it_is_asked_for() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = peers_gui(marked_folder, &marked_jobs(None));
    stage.turn(&mut gui, Vec::new());
    let (_, at, _) = laid_out(&gui);
    let lead = |k: usize| egui::pos2(at.left + 10.0, at.rows.min.y + 20.0 * k as f32 + 10.0);
    let settle = |gui: &mut Gui, to: egui::Pos2| {
        gui.ui.pointer = Some(stage.cells.under(to));
        draw(gui);
        let _ = stage.pass(gui, vec![egui::Event::PointerMoved(to)]);
        let _ = stage.pass(gui, Vec::new());
        stage.shot(gui, Vec::new(), false)
    };
    let says = |full: &egui::FullOutput, words: &str| {
        full.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == words))
    };
    let dwell = crate::kit::TIP_DELAY;
    let later = || stage.clock.set(stage.clock.get() + dwell.as_secs_f64());
    let parts = settle(&mut gui, OFF_THE_ROOM).0.parts.len();
    // The rows: `..`, a folder, one copying, a song kept, one waiting, one failed.
    for (k, words) in [(2, "copying\u{2026}"), (3, "kept"), (4, "waiting"), (5, "failed")] {
        let (out, full) = settle(&mut gui, lead(k));
        assert!(out.wake.is_some_and(|wake| wake > Duration::ZERO && wake <= dwell), "{words}: {:?}", out.wake);
        assert!(!says(&full, words) && out.parts.len() == parts, "{words}: not before the dwell");
        later();
        let (out, full) = settle(&mut gui, lead(k));
        assert_eq!((out.parts.len(), out.wake), (parts + 1, None), "{words}: a part of its own, and no pass owed");
        assert!(says(&full, words), "{words}: the mark's words alone");
        assert!(out.parts.last().is_some_and(|part| part.holes.is_empty()), "{words}: with nothing cut out of it");
        let out = stage.pass(&gui, vec![button(lead(k), egui::PointerButton::Primary, true), button(lead(k), egui::PointerButton::Primary, false)]);
        assert!(out.presses.iter().any(|(_, act)| *act == Some(Act::PaneRow(List::Files, k, RowVerb::Open))), "{words}: the row's press");
    }
    for (to, what) in [(on_room_row(&gui, 3), "on a marked row's name"), (lead(1), "on a lead with no mark")] {
        let (out, _) = settle(&mut gui, to);
        assert_eq!((out.wake, out.parts.len()), (None, parts), "{what}");
    }

    // The mark lands under the pointer, which stays where it is.
    let mut gui = keeping::peer_gui();
    gui.chrome.forced = Some(FRAME);
    marked_folder(&mut gui);
    stage.turn(&mut gui, Vec::new());
    assert_eq!(settle(&mut gui, lead(3)).0.wake, None, "no mark yet");
    assert!(!keeping::land_lookups(&mut gui, &marked_jobs(None)).is_empty(), "its rows were asked for");
    draw(&mut gui);
    assert_eq!(stage.pass(&gui, Vec::new()).wake, Some(Duration::ZERO), "it lands: a pass at once, which hovers it");
    let wake = stage.pass(&gui, Vec::new()).wake;
    assert!(wake.is_some_and(|wake| wake > Duration::ZERO && wake <= dwell), "and one as its dwell ends: {wake:?}");
    later();
    draw(&mut gui);
    let _ = stage.pass(&gui, Vec::new());
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    assert!(says(&full, "kept") && out.wake.is_none(), "and its tooltip, the hand still");
}

/// Without a panel the six list rooms, a genre's songs and forty artists
/// under their letters are the cells' as a terminal draws them: no slot of the
/// frame's and nothing the chrome claims, the room's columns letter for
/// letter what the cells draw there with the frame in egui and the room in
/// cells, and each press and right press there the same. With the room's
/// face on, none of it is drawn or registered. Guards a list room the
/// window leaves blank where no pass runs, and a cells list that lost a
/// control to the face.
#[test]
fn the_window_keeps_the_terminals_list_rooms_without_the_panel() {
    let _en = crate::setup::tests::in_locale("en");
    let mut rooms: Vec<(String, Gui)> = LISTS.into_iter().map(|nav| (ROOMS[nav].label(), list_gui(nav, listed(nav)))).collect();
    rooms.push(("a genre".into(), genre_gui(5)));
    rooms.push(("forty artists under a mood".into(), strips_gui()));
    for (what, gui) in rooms {
        let first = gui.app.library.entries.iter().find(|entry| !matches!(entry, Entry::Parent)).expect("an entry").label().to_string();
        the_terminals_without_the_panel(&what, gui, &first, &Act::PaneRow(List::Library, 1, RowVerb::Open));
    }
}

/// So the walls and the album's page: sixty albums under a mood with their
/// letters, an artist's, and an album opened from each. Guards a wall that
/// stays blank under `MSTREAM_WINDOW_CELLS=1`.
#[test]
fn the_window_keeps_the_terminals_walls_and_album_pages_without_the_panel() {
    let _en = crate::setup::tests::in_locale("en");
    let mut mooded = walls_gui(60, None);
    relaxed(&mut mooded, ALBUMS_NAV);
    land(&mut mooded, lettered(60));
    let song = Act::PaneRow(List::AlbumTracks, 1, RowVerb::Open);
    let rooms = [
        ("sixty albums under a mood", mooded, "A 00", Act::AlbCell(0)),
        ("an artist's twelve", walls_gui(12, Some("Vela")), "A 00", Act::AlbCell(0)),
        ("an album", album_gui(5, None), "1  Song 00", song.clone()),
        ("an album from an artist's wall", album_gui(5, Some("Vela")), "1  Song 00", song),
    ];
    for (what, gui, first, opens) in rooms {
        the_terminals_without_the_panel(what, gui, first, &opens);
    }
}

/// So Search: the class menu, the box open over it, a class and an album
/// opened from an artist, and a search that found nothing, whose press is the
/// box's. Guards a Search that stays blank under `MSTREAM_WINDOW_CELLS=1`.
#[test]
fn the_window_keeps_the_terminals_search_without_the_panel() {
    let _en = crate::setup::tests::in_locale("en");
    let typing = || {
        let mut gui = search_gui([2, 3, 30, 2, 2]);
        searches::type_search(&mut gui, "light");
        gui
    };
    let album = || {
        search_drill(0, |gui| {
            his_albums(gui);
            its_songs(gui);
        })
    };
    let opens = |index: usize| Act::PaneRow(List::Search, index, RowVerb::Open);
    // Made one at a time: a table of as many Guis would not stand on a test
    // thread's stack.
    type Room<'a> = (&'static str, &'a dyn Fn() -> Gui, &'static str, Act);
    let rooms: [Room; 5] = [
        ("the menu", &|| search_gui([2, 3, 30, 2, 2]), "Artists", opens(0)),
        ("the box open", &typing, "light", opens(2)),
        ("thirty titles", &|| search_drill(2, |_| {}), "Vela - Song 00", opens(1)),
        ("an album of an artist's", &album, "Song 1", opens(1)),
        ("nothing found", &|| search_gui([0; 5]), "No matches found.", Act::EditQuery),
    ];
    for (what, up, first, opens) in rooms {
        the_terminals_without_the_panel(what, up(), first, &opens);
    }
}

/// With every face of the window's on, a peer's Search is egui's, as one's own
/// is: a part of the frame between the nav and the queue, claimed with them,
/// with its slot and its view, and the cells draw and register nothing there;
/// its card, its chips, its way back and its rows are controls of the pass. Its
/// open box is egui's field, whose caret is steady, and no blink is owed for
/// it. Guards a peer's Search left blank, or drawn by the two of them.
#[test]
fn a_peers_search_is_egui_inside_the_window_with_its_faces_on() {
    let _en = crate::setup::tests::in_locale("en");
    let peers = |mut gui: Gui| {
        gui.app.session.peer = Some(("http://host:3000".into(), 3));
        gui
    };
    let (stage, mut gui) = (Stage::new(), peers(search_drill(2, |_| {})));
    let rows = draw(&mut gui);
    let mark = gui.middle.mark.as_ref().expect("the frame's slot");
    assert_eq!((mark.parts.room, mark.face, mark.room.is_some()), (Some(ROOM), Some(middle::Room::Search), true), "a part, its face, its slot");
    assert!(middle::view(&gui).is_some_and(|view| view.room.is_some()), "and its view");
    assert_eq!(gui.chrome.claims.context, [NAV, ROOM, QUEUE], "claimed with the frame's others");
    let says = |y: usize| rows[y].chars().skip(usize::from(ROOM.x)).take(usize::from(ROOM.width)).collect::<String>();
    assert!((1..25).all(|y| says(y).trim().is_empty()), "nothing of the cells':\n{}", rows.join("\n"));
    assert!(gui.room_rect().positions().all(|at| gui.ui.hit(at).is_none() && gui.ui.hit_context(at).is_none()), "nor a press");
    let spots = stage.pass(&gui, Vec::new()).spots;
    for act in [Act::EditQuery, Act::Chip(0), Act::SearchBack, Act::PaneRow(List::Search, 1, RowVerb::Open)] {
        assert!(spots.iter().any(|(_, does)| *does == act), "{act:?} is egui's: {spots:?}");
    }

    let mut gui = peers(search_gui([2, 3, 30, 2, 2]));
    searches::type_search(&mut gui, "light");
    draw(&mut gui);
    assert!(gui.ui.caret_at().is_some() && gui.ui.caret_next_flip().is_none(), "the slot notes the box's caret, and owes no blink");
    assert!(stage.pass(&gui, Vec::new()).caret.is_some(), "egui's field");
}

/// `gui`'s room without a panel: the cells', its `first` row or card and the
/// press that `opens` it among what they draw and register; the same cells
/// and presses inside the egui frame with the room in cells; and none of
/// them with the room's face on.
fn the_terminals_without_the_panel(what: &str, mut gui: Gui, first: &str, opens: &Act) {
    type Told = (Vec<String>, Vec<(Option<Act>, Option<Act>)>);
    // What the cells drew and registered in the room's columns, under the
    // row a banner would take.
    let told = |gui: &mut Gui, faces: Option<Faces>| -> Told {
        gui.chrome.forced = faces;
        let rows = draw(gui);
        let room = gui.room_rect();
        let columns = usize::from(room.x)..usize::from(room.right());
        let words = (room.top()..room.bottom()).map(|y| rows[usize::from(y)].chars().skip(columns.start).take(columns.len()).collect()).collect();
        (words, room.positions().map(|at| (gui.ui.hit(at), gui.ui.hit_context(at))).collect())
    };
    let (words, presses) = told(&mut gui, None);
    assert_eq!(faces(&gui), Faces::default(), "{what}");
    assert!(gui.middle.mark.is_none() && gui.chrome.claims == Claims::default(), "{what}: no slot of the frame's, nothing claimed");
    assert!(words.iter().any(|line| line.contains(first)), "{what}: its first row in cells:\n{}", words.join("\n"));
    assert!(presses.iter().any(|(act, _)| act.as_ref() == Some(opens)), "{what}: and its press");

    assert_eq!(told(&mut gui, Some(CELLS_ROOM)), (words, presses), "{what}: the same cells inside the egui frame");
    let (words, presses) = told(&mut gui, Some(FRAME));
    assert!(words.iter().all(|line| line.trim().is_empty()) && presses.iter().all(|press| *press == (None, None)), "{what}: egui's, the cells none");
}

/// Files' room stands in the cells' footprint at the floor with key hints
/// and without, at the window's opening size and wide, the queue open and
/// folded, at every scale. Its part runs where the room runs (§6.1): the
/// content's columns, from the row over its first, whose top is 32 points
/// down, to the bar; under a session as many whole rows of 20 points as fit
/// over the bar, each from the room's left to 10 short of its right, the
/// thumb in that room beside the rows drawn; and every primitive it paints,
/// a song's verbs under the pointer among them, and with no session its
/// words and its tall button, lies inside that part, a text by its line's
/// box across and by its ink up and down: a letter's side bearing is its
/// face's, and a line set at the room's left edge stands there. At the
/// floor with key hints and eleven entries the thumb runs from 506 to 512
/// and from 80 to 262: ten rows of eleven, over the rows' 200 points. A
/// primitive past the part would be cut off by its edge, over the bar or by
/// the queue.
#[test]
fn the_room_stands_in_the_cells_footprint_at_the_floor_and_wide_at_every_scale() {
    let _en = crate::setup::tests::in_locale("en");
    // The window in cells and key hints, with §6.1's numbers there: the
    // bar's top, and the whole rows of 20 points over it.
    let windows = [(100, 24, true, 288.0, 10), (100, 24, false, 304.0, 11), (100, 30, false, 400.0, 16), (160, 50, false, 720.0, 32)];
    for (w, h, hints, floor, fit) in windows {
        for open in [true, false] {
            for ppp in [1.0, 1.25, 2.0, 3.0] {
                let what = format!("{w}x{h}, hints {hints}, queue {open}, at {ppp}");
                let stage = Stage::sized(w, h, ppp);
                let content = crate::gui::content_rect(w, h, open, hints);
                let bar = bar::top(stage.cells.grid, hints);
                let (left, right) = (f32::from(content.x) * 8.0, f32::from(content.right()) * 8.0);
                // §6.1's rights: 512 with the queue open at 100 columns, 776
                // with it folded, 992 at 160; folded at 160, which §6.1
                // leaves out, the content's own.
                let edge = match (w, open) {
                    (100, true) => 512.0,
                    (100, false) => 776.0,
                    (_, true) => 992.0,
                    _ => right,
                };
                assert_eq!((left, right, f32::from(bar) * 16.0), (136.0, edge, floor), "{what}: the room's edges and the bar's top");
                let in_the_part = |gui: &Gui, full: &egui::FullOutput, what: &str| {
                    assert_eq!(laid_out(gui).0, Rect::new(content.x, 1, content.width, bar - 1), "{what}: the room's part");
                    painted_in_its_part(&stage, gui, full, what);
                };

                // A long folder, the pointer on a song.
                let mut gui = door_gui();
                more_songs(&mut gui, 40);
                gui.config.gui.key_hints = hints;
                gui.ui.key_hints = hints;
                gui.queue_open = open;
                stage.turn(&mut gui, Vec::new());
                let song = on_room_row(&gui, 4);
                gui.ui.pointer = Some(stage.cells.under(song));
                for _ in 0..2 {
                    stage.turn(&mut gui, vec![egui::Event::PointerMoved(song)]);
                }
                let (out, full) = stage.shot(&gui, Vec::new(), false);
                let (_, at, window) = laid_out(&gui);
                assert_eq!((at.left, at.right, at.top, at.rows.max.y, at.fit), (left, right, 32.0, floor, fit), "{what}: the room's edges and rows");
                assert_eq!(window, Some((0, fit)), "{what}: whole rows on view");
                let opens = |act: &Act| matches!(act, Act::PaneRow(List::Files, _, RowVerb::Open));
                let rows: Vec<egui::Rect> = out.spots.iter().filter(|(_, act)| opens(act)).map(|(rect, _)| *rect).collect();
                let row = |k: usize| egui::Rect::from_x_y_ranges(left..=right - 10.0, 80.0 + 20.0 * k as f32..=100.0 + 20.0 * k as f32);
                assert_eq!(rows, (0..fit).map(row).collect::<Vec<_>>(), "{what}: the rows");
                let verbs = out.spots.iter().filter(|(_, act)| entry_of(act) == Some(4) && !opens(act)).count();
                assert_eq!(verbs, 4, "{what}: the song's verbs up");
                let thumb = room_thumbs(&full, right);
                let beside = |rect: egui::Rect| rect.min.y >= 80.0 - 0.01 && rect.max.y <= 80.0 + 20.0 * fit as f32 + 0.01;
                assert!(matches!(thumb[..], [rect] if beside(rect)), "{what}: the thumb beside the rows: {thumb:?}");
                in_the_part(&gui, &full, &what);

                // No session: its words and Try again.
                gui.app.connected = false;
                stage.turn(&mut gui, Vec::new());
                let (_, full) = stage.shot(&gui, Vec::new(), false);
                in_the_part(&gui, &full, &format!("{what}, offline"));
            }
        }
    }

    // At the floor with key hints, eleven entries: ten on view, and the thumb.
    let stage = Stage::sized(100, 24, 1.0);
    let mut gui = door_gui();
    more_songs(&mut gui, 5);
    gui.config.gui.key_hints = true;
    gui.ui.key_hints = true;
    stage.turn(&mut gui, Vec::new());
    let (_, full) = stage.shot(&gui, Vec::new(), false);
    assert_eq!((gui.app.files.entries.len(), laid_out(&gui).2), (11, Some((0, 10))), "ten of eleven on view");
    let thumb = room_thumbs(&full, 512.0);
    let floor = |rect: egui::Rect| rect.min.x == 506.0 && rect.min.y == 80.0 && (rect.max.y - 262.0).abs() < 0.5;
    assert!(matches!(thumb[..], [rect] if floor(rect)), "the floor's thumb, 506 to 512 by 80 to 262: {thumb:?}");
}

/// The thumbs a pass drew at the room's `right`, 6 wide, in any of their
/// three looks.
fn room_thumbs(full: &egui::FullOutput, right: f32) -> Vec<egui::Rect> {
    let pal = Pal::now();
    let looks = [pal.dim.gamma_multiply(studio::THUMB_REST), pal.dim, pal.accent];
    let thumb = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
        egui::Shape::Rect(rect) if looks.contains(&rect.fill) && rect.rect.max.x == right && (rect.rect.width() - 6.0).abs() < 0.01 => Some(rect.rect),
        _ => None,
    };
    full.shapes.iter().filter_map(thumb).collect()
}

/// That every primitive a pass painted in the room's part lies inside it. A
/// text by its line's box across, so that a letter's side bearing at the
/// room's edge is its face's (DejaVu's "T" inks a point left of where it
/// stands), and by its ink up and down, its feet. Over the nav's air, which
/// is in a wall's paint, a card's tile alone.
fn painted_in_its_part(stage: &Stage, gui: &Gui, full: &egui::FullOutput, what: &str) {
    use egui::emath::GuiRounding;
    let (part, ..) = laid_out(gui);
    let (room, columns) = (room_paint(stage, gui), stage.cells.rect(part));
    let mut drawn = 0;
    for clipped in full.shapes.iter().filter(|clipped| clipped.clip_rect == room) {
        let bounds = match &clipped.shape {
            egui::Shape::Text(text) => {
                let at = text.pos.round_to_pixels(stage.cells.ppp).to_vec2();
                let (laid, ink) = (text.galley.rect.translate(at), text.galley.mesh_bounds.translate(at));
                egui::Rect::from_x_y_ranges(laid.x_range(), ink.y_range())
            }
            shape => shape.visual_bounding_rect(),
        };
        if !bounds.is_finite() || bounds.is_negative() {
            continue;
        }
        drawn += 1;
        assert!(room.expand(0.5).contains_rect(bounds), "{what}: {bounds:?} out of the room's {room:?}: {:?}", clipped.shape);
        let tile = matches!(clipped.shape, egui::Shape::Rect(_)) && bounds.width() > 100.0;
        assert!(tile || bounds.min.x >= columns.min.x - 0.5, "{what}: over the nav's air: {:?}", clipped.shape);
    }
    assert!(drawn > 2, "{what}: {drawn} primitives");
}

/// A peer's Files stands where the user's own does, in every language, at the
/// opening size, at the floor with key hints and wide, at every scale, the
/// queue open and folded: its part is the content's columns from the row over
/// its first to the bar, and all it paints lies in it, with the word, beside
/// a crumb too long for the line as well, and with a copy's state, at rest,
/// with the pointer on the spot, on a song's name with its verbs, and on a
/// row's mark with its tooltip up, while the folder lists, and with no
/// session. Every row's whole height is over the bar; the spot is a control on
/// line one wherever it stands, clear of the way back, and its words are drawn
/// whole; and the tooltip is a part of its own, whole inside the window. (In
/// windows of an odd size the face's own tests stand it.) Guards a word run
/// under the queue in a language longer than English, and a tooltip its row's
/// part cuts.
#[test]
fn a_peers_files_stands_in_its_part_in_every_language_and_every_window() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let sizes = [(100, 30, false), (100, 24, true), (160, 50, false)];
    let windows = sizes.into_iter().flat_map(|size| [1.0, 1.25, 1.5, 2.0, 3.0].map(|ppp| (size, ppp)));
    for ((w, h, hints), ppp) in windows {
        let short = "peerlib/Boukmanflow";
        let deep = "peerlib/Boukmanflow/Live at the Kepler Observatory, the second night of three";
        let states = [
            (None, short, false),
            (None, deep, true),
            (Some(JobMark::Refused), short, true),
            (Some(JobMark::Stopping), short, false),
            (Some(JobMark::Kept), short, true),
        ];
        for (own, path, open) in states {
            let what = format!("{locale}, {w}x{h} at {ppp}, {path}, {own:?}, queue {open}");
            let stage = Stage::sized(w, h, ppp);
            let cells = stage.cells;
            let mut gui = keeping::peer_gui();
            gui.chrome.forced = Some(FRAME);
            (gui.config.gui.key_hints, gui.ui.key_hints, gui.queue_open) = (hints, hints, open);
            marked_folder(&mut gui);
            let mut entries = gui.app.files.entries.clone();
            entries.extend((0..40).map(|k| {
                let mut song = keeping::tapes(None)[0].clone();
                song.filepath = format!("peerlib/Boukmanflow/Big/{k:02} - Rooftop Cypher, the long version for the end of the night.mp3");
                keeping::file_row(&song)
            }));
            keeping::files_at(&mut gui, path, entries);
            stage.turn(&mut gui, Vec::new());
            while !keeping::land_lookups(&mut gui, &marked_jobs(own)).is_empty() {
                stage.turn(&mut gui, Vec::new());
            }
            stage.turn(&mut gui, Vec::new());

            let content = crate::gui::content_rect(w, h, open, hints);
            let bar = bar::top(cells.grid, hints);
            let part = Rect::new(content.x, 1, content.width, bar - 1);
            let (_, at, shown) = laid_out(&gui);
            let fit = shown.expect("its rows").1;
            assert!(at.rows.min.y + 20.0 * fit as f32 <= cells.rect(Rect { y: bar, height: 1, ..part }).min.y + 0.01, "{what}: whole rows over the bar");
            let spot = on_the_word(&stage, &gui);
            assert!(spot.min.x >= at.left + 20.0 && spot.max.x <= at.right - 8.0 + 0.01, "{what}: the spot on line one: {spot:?}");
            assert!((spot.center().y - at.line_one.center()).abs() < 1.0, "{what}: {spot:?}");
            let mark = egui::pos2(at.left + 10.0, on_room_row(&gui, 3).y);
            for (to, under, dwell) in [
                (stage.cells.points.max - egui::vec2(20.0, 10.0), "at rest", false),
                (spot.center(), "on the spot", false),
                (on_room_row(&gui, 3), "on a song", false),
                (mark, "on a mark", true),
            ] {
                let what = format!("{what}, the pointer {under}");
                gui.ui.pointer = Some(cells.under(to));
                draw_at(&mut gui, w, h);
                let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(to)]);
                let _ = stage.pass(&gui, Vec::new());
                if dwell {
                    stage.clock.set(stage.clock.get() + crate::kit::TIP_DELAY.as_secs_f64());
                }
                let (out, full) = stage.shot(&gui, Vec::new(), false);
                assert_eq!(laid_out(&gui).0, part, "{what}: the room's part");
                painted_in_its_part(&stage, &gui, &full, &what);
                let in_the_spot = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
                    egui::Shape::Text(text) if spot.contains(text.pos + text.galley.size() / 2.0) => Some(!text.galley.elided),
                    _ => None,
                };
                assert_eq!(full.shapes.iter().filter_map(in_the_spot).collect::<Vec<_>>(), [true], "{what}: the spot's words whole");
                if dwell {
                    let (said, room) = (crate::gui::keep::mark_said(JobMark::Kept), room_paint(&stage, &gui));
                    let says = |shape: &egui::Shape| matches!(shape, egui::Shape::Text(text) if text.galley.text() == said && !text.galley.elided);
                    let mut tips = full.shapes.iter().filter(|clipped| clipped.clip_rect != room && says(&clipped.shape)).map(|clipped| clipped.clip_rect);
                    let tip = tips.next().unwrap_or_else(|| panic!("{what}: a tooltip that says {said:?}"));
                    let own = out.parts.iter().any(|part| part.rect == tip && part.holes.is_empty());
                    assert!(own && cells.points.contains_rect(tip), "{what}: its tooltip, whole in the window: {tip:?}");
                }
            }
            // While it lists, and with no session.
            gui.app.files.set(Vec::new());
            for (loading, connected) in [(true, true), (false, false)] {
                (gui.app.files.loading, gui.app.connected) = (loading, connected);
                stage.turn(&mut gui, Vec::new());
                let (_, full) = stage.shot(&gui, Vec::new(), false);
                painted_in_its_part(&stage, &gui, &full, &format!("{what}, listing {loading}, connected {connected}"));
            }
        }
    }
}

/// A peer's other rooms stand where its Files does
/// ([`a_peers_files_stands_in_its_part_in_every_language_and_every_window`]),
/// in every language, at the opening size, at the floor with key hints and
/// wide, at every scale, the queue open and folded: an album's page and an
/// artist's wall, with the word and with how a copy stands, their names short
/// and too long for the line; Recent with its read-only; and a search's titles.
/// All each paints lies in its part, at rest, with the pointer on the spot and
/// on a row or a card; the spot is a control on line one, clear of the way back
/// and inside the room, and its words are drawn whole. Guards a word run under
/// the queue or a card's state over its neighbour, in a language longer than
/// English.
#[test]
fn a_peers_other_rooms_stand_in_their_part_in_every_language_and_every_window() {
    let Some(locale) = crate::setup::tests::in_own_process(&["de", "en", "es", "fr", "it", "ja", "pl", "pt", "ru", "zh"]) else { return };
    let long_album = PeersPage {
        what: "an album of a long name",
        up: |gui| {
            let name = "Live at the Kepler Observatory, the second night of three";
            let node = LibraryNode::Album {
                name: name.into(),
                artist: None,
                album_artist: AlbumCredit::Known("Boukmanflow".into()),
                year: Some(2019),
                compilation: false,
            };
            keeping::album_page(gui, node, keeping::tapes(Some("Boukmanflow")));
        },
        own: Some(("album", "album:boukmanflow|live at the kepler observatory, the second night of three")),
    };
    let long_artist = PeersPage {
        what: "an artist of a long name",
        up: |gui| {
            let name = "Boukmanflow and the Kepler Observatory Night Orchestra of Lisbon";
            keeping::artist_wall(gui, name, vec![keeping::card(Some("Borrowed Tapes"), serde_json::json!(name), 2019, false); 3]);
        },
        own: Some(("artist", "artist:boukmanflow and the kepler observatory night orchestra of lisbon")),
    };
    let [_, album, wall, recent, _, titles] = peers_pages();
    let states = [
        (album, None, true),
        (album, Some(JobMark::Refused), false),
        (long_album, None, true),
        (wall, Some(JobMark::Stopping), true),
        (long_artist, None, true),
        (long_artist, Some(JobMark::Kept), false),
        (recent, None, true),
        (titles, None, false),
    ];
    let sizes = [(100, 30, false), (100, 24, true), (160, 50, false)];
    let windows = sizes.into_iter().flat_map(|size| [1.0, 1.25, 1.5, 2.0, 3.0].map(|ppp| (size, ppp)));
    for ((w, h, hints), ppp) in windows {
        for (page, own, open) in states {
            let what = format!("{locale}, {w}x{h} at {ppp}, {}, {own:?}, queue {open}", page.what);
            let stage = Stage::sized(w, h, ppp);
            let mut gui = keeping::peer_gui();
            gui.chrome.forced = Some(FRAME);
            (gui.config.gui.key_hints, gui.ui.key_hints, gui.queue_open) = (hints, hints, open);
            (page.up)(&mut gui);
            stage.turn(&mut gui, Vec::new());
            while !keeping::land_lookups(&mut gui, &peers_jobs(&page, own)).is_empty() {
                stage.turn(&mut gui, Vec::new());
            }
            stage.turn(&mut gui, Vec::new());

            let content = crate::gui::content_rect(w, h, open, hints);
            let part = Rect::new(content.x, 1, content.width, bar::top(stage.cells.grid, hints) - 1);
            let at = laid_out(&gui).1;
            let spot = page.own.map(|_| on_the_word(&stage, &gui));
            if let Some(spot) = spot {
                assert!(spot.min.x >= at.left + 20.0 && spot.max.x <= at.right - 8.0 + 0.01, "{what}: the spot on line one: {spot:?}");
                assert!((spot.center().y - at.line_one.center()).abs() < 1.0, "{what}: {spot:?}");
            }
            let rest = stage.cells.points.max - egui::vec2(20.0, 10.0);
            for (to, under) in [Some((rest, "at rest")), spot.map(|spot| (spot.center(), "on the spot")), Some((on_room_row(&gui, 1), "on a row"))].into_iter().flatten() {
                let what = format!("{what}, the pointer {under}");
                gui.ui.pointer = Some(stage.cells.under(to));
                draw_at(&mut gui, w, h);
                let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(to)]);
                let _ = stage.pass(&gui, Vec::new());
                let (_, full) = stage.shot(&gui, Vec::new(), false);
                assert_eq!(laid_out(&gui).0, part, "{what}: the room's part");
                painted_in_its_part(&stage, &gui, &full, &what);
                if let Some(spot) = spot {
                    let in_the_spot = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
                        egui::Shape::Text(text) if spot.contains(text.pos + text.galley.size() / 2.0) => Some(!text.galley.elided),
                        _ => None,
                    };
                    assert_eq!(full.shapes.iter().filter_map(in_the_spot).collect::<Vec<_>>(), [true], "{what}: the spot's words whole");
                }
            }
        }
    }
}

/// A list room stands where Files does, in its columns from the row over its
/// first to the bar, at the floor with key hints and without, at the
/// window's opening size and wide, the queue open and folded, at every
/// scale. Under the lines it keeps for its strips, none over the songs last
/// played, one for forty artists' letters, two with a mood over them, stand
/// as many whole rows as fit over the bar: 16, 15 and 14 at the opening
/// size, 11, 10 and 9 at the floor, one fewer with key hints, and 32, 31 and
/// 30 at 1280x800. Each runs to 10 short of the room's right, the thumb in
/// that room; the strips' controls stand on their lines and end 8 short of
/// it, the letters no wider than 20 points each however wide the room; and
/// every primitive, with a row under the pointer, lies inside the room's
/// part. A row past the bar would be cut by it, and a letter or a clear past
/// the room's edge would lie under the queue.
#[test]
fn a_list_room_stands_in_the_cells_footprint_at_the_floor_and_wide_at_every_scale() {
    let _en = crate::setup::tests::in_locale("en");
    type Up = fn() -> Gui;
    let rooms: [(&str, Up, usize); 3] = [
        ("sixty songs last played", || list_gui(LAST_PLAYED_NAV, songs(60)), 0),
        ("forty artists", || list_gui(ARTISTS_NAV, artists(40)), 1),
        ("forty artists under a mood", strips_gui, 2),
    ];
    // The window in cells and key hints, and the rows with no line kept.
    for (w, h, hints, whole) in [(100, 24, true, 10), (100, 24, false, 11), (100, 30, false, 16), (160, 50, false, 32)] {
        for open in [true, false] {
            for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
                for (room, up, lines) in rooms {
                    let what = format!("{room}, {w}x{h}, hints {hints}, queue {open}, at {ppp}");
                    let stage = Stage::sized(w, h, ppp);
                    let mut gui = up();
                    gui.config.gui.key_hints = hints;
                    gui.ui.key_hints = hints;
                    gui.queue_open = open;
                    stage.turn(&mut gui, Vec::new());
                    let row = on_room_row(&gui, 4);
                    gui.ui.pointer = Some(stage.cells.under(row));
                    for _ in 0..2 {
                        stage.turn(&mut gui, vec![egui::Event::PointerMoved(row)]);
                    }
                    let (out, full) = stage.shot(&gui, Vec::new(), false);
                    let content = crate::gui::content_rect(w, h, open, hints);
                    let (part, at, window) = laid_out(&gui);
                    let bar = bar::top(stage.cells.grid, hints);
                    assert_eq!(part, Rect::new(content.x, 1, content.width, bar - 1), "{what}: the room's part");
                    let (fit, from) = (whole - lines, 80.0 + 20.0 * lines as f32);
                    assert_eq!((at.fit, window), (fit, Some((0, fit))), "{what}: whole rows on view");
                    let stands = |of: fn(&Act) -> bool| out.spots.iter().filter(|(_, act)| of(act)).map(|(rect, _)| *rect).collect::<Vec<_>>();
                    let place = |k: usize| egui::Rect::from_x_y_ranges(at.left..=at.right - 10.0, from + 20.0 * k as f32..=from + 20.0 * (k + 1) as f32);
                    let rows = stands(|act| matches!(act, Act::PaneRow(List::Library, _, RowVerb::Open)));
                    assert_eq!(rows, (0..fit).map(place).collect::<Vec<_>>(), "{what}: the rows");
                    assert!(rows.iter().all(|row| row.max.y <= f32::from(bar) * 16.0), "{what}: over the bar");
                    let thumb = room_thumbs(&full, at.right);
                    assert!(matches!(thumb[..], [rect] if rect.min.y >= from - 0.01 && rect.max.y <= from + 20.0 * fit as f32 + 0.01), "{what}: the thumb: {thumb:?}");

                    // The strips, the moods' over the letters'.
                    let (letters, clear) = (stands(|act| matches!(act, Act::LibJump(_))), stands(|act| *act == Act::Mood(MoodAct::Drop)));
                    assert_eq!((letters.len(), clear.len()), (27 * usize::from(lines > 0), usize::from(lines > 1)), "{what}: the strips");
                    let line = |k: usize| egui::Rangef::new(80.0 + 20.0 * k as f32, 100.0 + 20.0 * k as f32);
                    let wide = ((at.right - 8.0 - at.left) / 27.0).clamp(12.0, 20.0);
                    let on = |rect: &egui::Rect, k: usize| rect.y_range() == line(k) && rect.min.x >= at.left && rect.max.x <= at.right - 8.0 + 0.01;
                    assert!(letters.iter().all(|rect| on(rect, lines - 1) && (rect.width() - wide).abs() < 0.01), "{what}: the letters, {wide} each: {letters:?}");
                    assert!(clear.iter().all(|rect| on(rect, 0)), "{what}: the clear: {clear:?}");
                    painted_in_its_part(&stage, &gui, &full, &what);
                }
            }
        }
    }
}

/// A wall and an album's page stand where Files does, in its columns from the
/// row over its first to the bar, at the floor with key hints and without, at
/// the window's opening size and wide, the queue open and folded, at every
/// scale. Under the lines a wall keeps for its strips, none on an artist's
/// and two under a mood over sixty albums, stand as many cards as §6.7 gives
/// the page, none of them past the bar, the last column ending 8 short of the
/// room's right; an album's rows are as many as Files'. Every primitive lies
/// inside the room's part, or over the column of air at a wall's left where
/// that is a card's tile: with the first card under the pointer and the last
/// under the cursor's ring, and with a song under the pointer. No pass is
/// owed at rest. A tile or a ring past the part would be cut by its edge, and
/// a card past the bar would lie under it.
#[test]
fn a_wall_and_an_albums_page_stand_in_the_cells_footprint_at_the_floor_and_wide_at_every_scale() {
    let _en = crate::setup::tests::in_locale("en");
    let mooded: fn() -> Gui = || {
        let mut gui = walls_gui(60, None);
        relaxed(&mut gui, ALBUMS_NAV);
        land(&mut gui, lettered(60));
        gui
    };
    // The window in cells and key hints; the cards a page holds, the queue
    // open and folded, with no line kept and with two; and an album's rows.
    let windows = [
        ((100, 24), true, [(3, 5), (3, 5)], 10),
        ((100, 24), false, [(3, 5), (3, 5)], 11),
        ((100, 30), true, [(6, 10), (3, 5)], 15),
        ((100, 30), false, [(6, 10), (6, 10)], 16),
        ((160, 50), false, [(28, 40), (28, 40)], 32),
    ];
    for ((w, h), hints, [his, all], rows) in windows {
        for (open, ppp) in [true, false].into_iter().flat_map(|open| [1.0, 1.25, 1.5, 2.0, 3.0].map(|ppp| (open, ppp))) {
            let stage = Stage::sized(w, h, ppp);
            let content = crate::gui::content_rect(w, h, open, hints);
            let bar = f32::from(bar::top(stage.cells.grid, hints)) * 16.0;
            // The room drawn with the pointer on its row or its card `over`,
            // what the last turn held, and its cards or its rows.
            let shown = |mut gui: Gui, over: usize, held: Option<usize>, what: &str| -> Vec<egui::Rect> {
                gui.config.gui.key_hints = hints;
                gui.ui.key_hints = hints;
                gui.queue_open = open;
                stage.turn(&mut gui, Vec::new());
                if let Some(cursor) = held {
                    let wall = if gui.active == ALBUMS_NAV { &mut gui.albums.wall } else { &mut gui.library.wall };
                    (wall.cursor, wall.held) = (cursor, true);
                }
                let at = on_room_row(&gui, over);
                gui.ui.pointer = Some(stage.cells.under(at));
                for _ in 0..2 {
                    stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
                }
                let (out, full) = stage.shot(&gui, Vec::new(), false);
                assert!(out.wake.is_none(), "{what}: no pass owed at rest: {:?}", out.wake);
                assert_eq!(laid_out(&gui).0, Rect::new(content.x, 1, content.width, (bar / 16.0) as u16 - 1), "{what}: the room's part");
                painted_in_its_part(&stage, &gui, &full, what);
                out.spots.iter().filter(|(_, act)| !rows_in(std::slice::from_ref(act)).is_empty()).map(|(rect, _)| *rect).collect()
            };
            let (left, right) = (f32::from(content.x) * 8.0, f32::from(content.right()) * 8.0);
            for (room, up, lines, (wide, folded)) in [("an artist's wall", (|| walls_gui(60, Some("Vela"))) as fn() -> Gui, 0, his), ("a wall under a mood", mooded, 2, all)] {
                let what = format!("{room}, {w}x{h}, hints {hints}, queue {open}, at {ppp}");
                let holds = if open { wide } else { folded };
                let cards = shown(up(), 0, Some(holds - 1), &what);
                assert_eq!(cards.len(), holds, "{what}: the page's cards");
                let top = 80.0 + 20.0 * lines as f32;
                assert_eq!((cards[0].min.x, cards[0].min.y), (left, top), "{what}: the first");
                let last = cards[holds - 1].max;
                let pixel = 1.0 / ppp + 0.01;
                assert!(last.y <= bar + pixel && (last.x - (right - 8.0)).abs() <= pixel, "{what}: the last: {last:?}");
            }
            let what = format!("an album's page, {w}x{h}, hints {hints}, queue {open}, at {ppp}");
            let songs = shown(album_gui(60, None), 4, None, &what);
            let place = |k: usize| egui::Rect::from_x_y_ranges(left..=right - 10.0, 80.0 + 20.0 * k as f32..=100.0 + 20.0 * k as f32);
            assert_eq!(songs, (0..rows).map(place).collect::<Vec<_>>(), "{what}: its rows");
        }
    }
}

/// Search stands where Files does, in its columns from the row over its first
/// to the bar, at the floor with key hints and without, at the window's
/// opening size and wide, the queue open and folded, with a pick's banner over
/// it and without, at every scale. Under its field, its chips and its place
/// line stand as many whole rows as fit over the bar: 14 at the opening size,
/// 9 at the floor and 8 with key hints, 30 at 1280x800, and one fewer under a
/// banner, which moves all of it a row down. Each row runs to 10 short of the
/// room's right, the thumb in that room; the field ends 8 short of it however
/// wide the room. Every primitive lies inside the room's part, with a song
/// under the pointer, the hand on a chip, the box open, and with no session;
/// and none of them owes a pass at rest. A row past the bar would be cut by
/// it, and a pass owed at rest would draw the player a hundred times a second.
#[test]
fn search_stands_in_the_cells_footprint_at_the_floor_and_wide_at_every_scale() {
    let _en = crate::setup::tests::in_locale("en");
    let pressed = |mut gui: Gui, keys: &[KeyCode]| {
        for code in keys {
            searches::key(&mut gui, *code);
        }
        gui
    };
    let menu = || search_gui([2, 3, 30, 2, 2]);
    let left = || {
        let mut gui = search_drill(2, |_| {});
        gui.app.connected = false;
        gui
    };
    // What stands, and the row the pointer is on, or else the field.
    type State<'a> = (&'static str, &'a dyn Fn() -> Gui, Option<usize>);
    let states: [State; 4] = [
        ("thirty titles", &|| search_drill(2, |_| {}), Some(4)),
        ("the hand on a chip", &|| pressed(menu(), &[KeyCode::Right, KeyCode::Right, KeyCode::Down]), Some(1)),
        ("the box open", &|| pressed(menu(), &[KeyCode::Char('/'), KeyCode::Char('s')]), None),
        ("no session", &left, None),
    ];
    // The window in cells and key hints, and the rows with no banner.
    for (w, h, hints, whole) in [(100, 24, true, 8), (100, 24, false, 9), (100, 30, false, 14), (160, 50, false, 30)] {
        for (open, banner) in [(true, false), (false, false), (true, true), (false, true)] {
            for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
                let stage = Stage::sized(w, h, ppp);
                let content = crate::gui::content_rect(w, h, open, hints);
                let bar = bar::top(stage.cells.grid, hints);
                let (top, fit) = (if banner { 48.0 } else { 32.0 }, whole - usize::from(banner));
                for (room, up, over) in states {
                    let what = format!("{room}, {w}x{h}, hints {hints}, queue {open}, a banner {banner}, at {ppp}");
                    let mut gui = up();
                    gui.config.gui.key_hints = hints;
                    gui.ui.key_hints = hints;
                    gui.queue_open = open;
                    gui.app.capture = banner.then_some(Capture::Sonic(SonicSide::Start));
                    stage.turn(&mut gui, Vec::new());
                    let (part, at, window) = laid_out(&gui);
                    assert_eq!(part, Rect::new(content.x, 1 + u16::from(banner), content.width, bar - 1 - u16::from(banner)), "{what}: the room's part");
                    assert_eq!((at.top, at.fit, at.rows.min.y), (top, fit, top + 88.0), "{what}: its first row, and the rows");
                    let over = over.map_or(egui::pos2(at.left + 60.0, top + 17.0), |k| on_room_row(&gui, k));
                    gui.ui.pointer = Some(stage.cells.under(over));
                    for _ in 0..2 {
                        stage.turn(&mut gui, vec![egui::Event::PointerMoved(over)]);
                    }
                    let (out, full) = stage.shot(&gui, Vec::new(), false);
                    assert_eq!(out.wake, None, "{what}: no pass owed at rest");
                    painted_in_its_part(&stage, &gui, &full, &what);
                    let Some((first, visible)) = window else {
                        assert!(!gui.app.connected, "{what}: rows on view");
                        continue;
                    };
                    assert_eq!((first, visible), (0, fit.min(gui.app.search.entries.len())), "{what}: whole rows on view");
                    let stands = |of: fn(&Act) -> bool| out.spots.iter().filter(|(_, act)| of(act)).map(|(rect, _)| *rect).collect::<Vec<_>>();
                    let place = |k: usize| egui::Rect::from_x_y_ranges(at.left..=at.right - 10.0, top + 88.0 + 20.0 * k as f32..=top + 108.0 + 20.0 * k as f32);
                    let rows = stands(|act| matches!(act, Act::PaneRow(List::Search, _, RowVerb::Open)));
                    assert_eq!(rows, (0..visible).map(place).collect::<Vec<_>>(), "{what}: the rows");
                    assert!(rows.iter().all(|row| row.max.y <= f32::from(bar) * 16.0), "{what}: over the bar");
                    let field = egui::Rect::from_x_y_ranges(at.left..=at.right - 8.0, top..=top + 34.0);
                    assert_eq!(stands(|act| *act == Act::EditQuery), [field], "{what}: the field");
                    let chips = stands(|act| matches!(act, Act::Chip(_)));
                    let on_their_line = |rect: &egui::Rect| rect.y_range() == egui::Rangef::new(top + 42.0, top + 62.0) && rect.max.x <= field.max.x;
                    assert!(chips.len() == 5 && chips.iter().all(on_their_line), "{what}: the chips: {chips:?}");
                    let thumb = room_thumbs(&full, at.right);
                    let beside = |rect: egui::Rect| rect.min.y >= at.rows.min.y - 0.01 && rect.max.y <= at.rows.min.y + 20.0 * fit as f32 + 0.01;
                    let scrolls = gui.app.search.entries.len() > fit;
                    assert!(thumb.len() == usize::from(scrolls) && thumb.iter().all(|rect| beside(*rect)), "{what}: the thumb: {thumb:?}");
                }
            }
        }
    }
}

/// Line one of Files, of a list room, of a wall and of an album's page, and
/// the queue's head, share row 2's band across the panel's rule, and read as
/// one line: the room's crumb, its name or the album's, and its count, and
/// the head's `clear` and its count, stand on one baseline, at the window's
/// opening size, at the floor with key hints and without, and wide, at every
/// scale, and on cells of no whole number of points (101 by 26 over 1003 by
/// 487 pixels at 125 %, 802 by 389 at 100 %, 1604 by 778 at 200 % and 1203 by
/// 585 at 150 %), in the face in use. The head stood its words on the band's
/// middle by their line box, off the room's line one, which stands by its
/// capitals (DESIGN-S2 §6): a point and a half under it in Segoe UI, a point
/// over it in Arial. Then by its own band's capitals, which on those cells
/// ends on row 2's foot, 19 points under its top where line one has 20, and
/// on most of them stood a pixel off the room's.
#[test]
fn the_rooms_line_one_and_the_queue_head_stand_on_one_baseline_at_every_size_and_scale() {
    let _en = crate::setup::tests::in_locale("en");
    let two = |key: &str| crate::gui::discover::plural(key, 2);
    let (clear, tracks) = (rust_i18n::t!("gui.queue.clear").to_string(), rust_i18n::t!("gui.queue.many", n = 3).to_string());
    let mut stages = Vec::new();
    for (w, h, hints) in [(100, 30, false), (100, 24, true), (100, 24, false), (160, 50, false)] {
        for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
            stages.push((format!("{w}x{h}, hints {hints}, at {ppp}"), Stage::sized(w, h, ppp), hints));
        }
    }
    for (w, h, ppp) in [(1003.0, 487.0, 1.25), (802.0, 389.0, 1.0), (1604.0, 778.0, 2.0), (1203.0, 585.0, 1.5)] {
        let stage = Stage::sized(101, 26, ppp);
        let cells = Cells { points: egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(w / ppp, h / ppp)), ..stage.cells };
        stages.push((format!("{w}x{h} pixels at {ppp}, 101x26 cells of {:?}", cells.cell()), Stage { cells, ..stage }, false));
    }
    // A room, the crumb's first word, the room's name or the album's and its
    // credit, and its count.
    type Room = (fn() -> Gui, String, String);
    let rooms: [Room; 4] = [
        (|| frame_gui(3), ROOMS[FILES_NAV].label(), two("gui.files.items")),
        (|| list_gui(ARTISTS_NAV, artists(2)), ROOMS[ARTISTS_NAV].label(), two("gui.files.items")),
        (|| walls_gui(2, None), ROOMS[ALBUMS_NAV].label(), two("gui.alb.count")),
        (|| album_gui(2, None), "A 00 \u{2014} Vela".into(), two("gui.files.items")),
    ];
    for ((what, stage, hints), (up, title, items)) in stages.iter().flat_map(|stage| rooms.iter().map(move |room| (stage, room))) {
        let what = format!("{title}, {what}");
        let mut gui = up();
        std::mem::swap(&mut gui.app.queue, &mut frame_gui(3).app.queue);
        let hints = *hints;
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        gui.queue_open = true;
        stage.turn(&mut gui, Vec::new());
        let (_, full) = stage.shot(&gui, Vec::new(), false);
        let parts = gui.middle.mark.as_ref().expect("the frame's slot").parts;
        let room = room_paint(stage, &gui);
        let queue = stage.cells.rect(parts.queue.expect("the queue's part"));
        // Where the first text of `part`'s that `says` drew its letters'
        // baseline: a letter of its line's own, where egui drew it.
        let baseline = |part: egui::Rect, says: &dyn Fn(&str) -> bool| -> f32 {
            let drawn = full.shapes.iter().filter(|clipped| clipped.clip_rect == part).find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if says(text.galley.text()) => {
                    let row = text.galley.rows.first()?;
                    let glyph = row.row.glyphs.iter().find(|g| g.chr.is_ascii_alphanumeric())?;
                    Some(text.pos.y + row.pos.y + glyph.pos.y)
                }
                _ => None,
            });
            drawn.unwrap_or_else(|| panic!("{what}: no such text in the part {part:?}"))
        };
        let one = baseline(room, &|words| words == title);
        let line = [
            (items, baseline(room, &|words| words == items)),
            (&clear, baseline(queue, &|words| words == clear)),
            (&tracks, baseline(queue, &|words| words.starts_with(tracks.as_str()))),
        ];
        for (words, on) in line {
            assert!((on - one).abs() < 0.01, "{what}: {words:?} on {on}, the room's {title:?} on {one}");
        }
    }
}

// ── The modal layers and the scrim ──────────────────────────────────────────

/// The modal layers' mark stands after the screen, its tips row and the bar,
/// and before the first modal (D-S3-2), so the scrim's holes are what the
/// cells registered from there on and nothing beneath: the Playlists room's
/// name dialog's window, and its close's tooltip once it ripens; the Seeds
/// sheet and its row's menu; a playlist's delete gate and the quit's gate's
/// box over it. Now Playing's Auto-DJ picker, an overlay of the screen's own,
/// stays under the song's sheet with the screen. A mark laid before the
/// screen would leave what it registered bright under the scrim; one laid
/// after the first modal, its window dimmed.
#[test]
fn the_modal_layers_mark_comes_after_the_bar_and_before_the_first_modal() {
    use crate::gui::PLAYLISTS_NAV;
    use crate::tui::app::{GenrePicker, Origin, SeedKey, SeedList};
    let _en = crate::setup::tests::in_locale("en");
    // The scrim's holes, which with no row spared (key hints off, no clip, no
    // quit waiting) are the windows the cells registered since the mark; and
    // the overlays registered before it.
    let read = |gui: &Gui| -> (Vec<Rect>, Vec<Rect>) {
        let mark = gui.chrome.layers.expect("the layers' mark");
        let scrim = holes(gui, grid()).scrim;
        assert_eq!(scrim, gui.ui.windows_since(mark), "the windows since the mark");
        let all = gui.ui.overlays_since(Mark::default());
        (scrim, all[..all.len() - gui.ui.overlays_since(mark).len()].to_vec())
    };

    let mut gui = frame_gui(3);
    gui.active = PLAYLISTS_NAV;
    gui.act(Act::PlNew);
    draw(&mut gui);
    let mark = gui.chrome.layers.expect("the layers' mark");
    let bar = gui.chrome.bar.as_ref().expect("the bar's marks");
    let since = |mark: Mark| gui.ui.clicks_since(mark).len();
    assert!(since(bar.before) > since(bar.after) && since(mark) <= since(bar.after), "the mark after the bar's registrations");
    assert_eq!(gui.ui.clicks_since(mark).first(), Some(&(grid(), Act::PlCancel)), "and before the dialog's first, its catcher");
    let (scrim, before) = read(&gui);
    assert!(before.is_empty(), "the Library's room and bar register no overlay: {before:?}");
    assert!(scrim.len() == 1 && (scrim[0].width, scrim[0].height) == (52, 7), "the name dialog's window: {scrim:?}");
    let dialog = scrim[0];
    let close = rust_i18n::t!("path_modal.tip_close").split(" \u{2014} ").next().unwrap_or_default().to_string();
    let found = gui.ui.tips.iter().find(|(_, text)| text.starts_with(&close)).cloned();
    let (target, _) = found.expect("the dialog's close and its tip");
    gui.ui.pointer = Some(Position { x: target.x + 1, y: target.y });
    draw(&mut gui);
    gui.ui.dwell_tick();
    gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
    draw(&mut gui);
    let tip = *gui.ui.overlays_since(Mark::default()).last().expect("the tooltip's footprint");
    assert_ne!(tip, dialog, "the close's tooltip ripened");
    assert_eq!(read(&gui).0, [dialog, tip], "the dialog and its own tooltip over it");

    let mut gui = frame_gui(3);
    let key = SeedKey::new(&Origin { server: gui.app.session.server.clone(), peer: None }, "music/0.mp3");
    let song = gui.app.queue.items[0].track.clone();
    assert!(gui.app.seeds.add_manual(SeedList::MoreLike, key, song, crate::clock::Instant::now()));
    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Press(crate::gui::dj::quick::QStop::Seeds)));
    draw(&mut gui);
    let (sheet, before) = read(&gui);
    assert!(sheet.len() == 1 && before.is_empty(), "the Seeds sheet's window: {sheet:?}, {before:?}");
    let dots = gui.ui.clicks_since(Mark::default()).iter().find(|(_, act)| format!("{act:?}").contains("Press(Menu(")).cloned();
    gui.act(dots.expect("a row's [\u{22ef}]").1);
    draw(&mut gui);
    let (scrim, _) = read(&gui);
    assert!(scrim.len() == 2 && scrim[0] == sheet[0], "the sheet and its row's menu over it: {scrim:?}");

    let mut gui = frame_gui(3);
    gui.active = PLAYLISTS_NAV;
    gui.playlists.confirm = Some("Road trip".into());
    gui.device.quit_gate = true;
    draw(&mut gui);
    let (scrim, _) = read(&gui);
    assert!(scrim.len() == 2 && (scrim[0].width, scrim[0].height) == (52, 6), "the delete gate first: {scrim:?}");
    assert_eq!(scrim[1].width, 74, "then the quit's gate's box: {scrim:?}");

    // The cells' sheet, whose window stands bright among the holes.
    let mut gui = frame_gui(3);
    gui.chrome.forced = Some(LAYERS_CELLS);
    gui.act(Act::Screen(Screen::NowPlaying));
    gui.app.dj_panel.sources = Some(GenrePicker::default());
    gui.app.now_playing = Some(gui.app.queue.items[0].track.clone());
    gui.act(Act::NowMore);
    assert!(gui.dims_the_window(), "the song's sheet over Now Playing");
    draw(&mut gui);
    let (scrim, before) = read(&gui);
    assert!(!before.is_empty(), "the Auto-DJ picker, the screen's own overlay");
    assert!(!scrim.is_empty() && before.iter().all(|rect| !scrim.contains(rect)), "the picker dims with the screen: {scrim:?}, {before:?}");
}

/// The scrim spares what must read bright under it: Peer recs' band row
/// while a clip's band stands there (D-S3-6), under a song's sheet opened
/// from the queue in the room and under the DJ's opening question, a small
/// modal centred clear of the row, but not the verbs line that stands there
/// with no clip; the window's last row while it carries the key hints
/// (Q-S3-2 b) or the quit's countdown (D-S3-35). With the scrim off there is
/// no hole at all, as slice 1 left it. A band dimmed puts a clip out of sight
/// of its attribution; a tips row dimmed reads as dead while it names the
/// open modal's keys.
#[test]
fn the_scrim_spares_the_band_the_tips_row_and_the_countdown() {
    use crate::gui::peer_recs::{PeerAct, kit as room};
    let _en = crate::setup::tests::in_locale("en");
    let off = Faces { scrim: false, ..FRAME };
    // What the scrim spares of a frame drawn: its holes but the windows.
    let spared = |gui: &Gui| -> Vec<Rect> {
        let windows = gui.ui.windows_since(gui.chrome.layers.expect("the layers' mark"));
        holes(gui, grid()).scrim.into_iter().filter(|hole| !windows.contains(hole)).collect()
    };
    // A song queued, and its sheet opened from the queue.
    fn from_the_queue(gui: &mut Gui) {
        let song = crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, room::HOST);
        gui.app.queue.items.push(song);
        gui.act(Act::QueueMore(0));
    }
    type Up = fn(&mut Gui);
    let modals: [(&str, Up); 2] = [
        ("a song's sheet from the queue", from_the_queue),
        ("the DJ's question", |gui| gui.app.dj_chooser = Some(Default::default())),
    ];
    let band = Rect { x: 17, y: 6, width: 80, height: 1 };
    for (what, up) in modals {
        // The room with Signal Fires' clip sounding, its band on row 6.
        let mut gui = room::admin_room();
        gui.chrome.forced = Some(FRAME);
        gui.act(Act::Peer(PeerAct::Slot(2)));
        let ticket = room::resolve(&mut gui).expect("Signal Fires plays");
        room::sounding(&mut gui, ticket, crate::player::AsidePhase::Playing, 12.0);
        gui.pending.clear();
        draw(&mut gui);
        assert_eq!(gui.peer_recs.band_row, Some((band, true)), "{what}: the band on its row");
        assert!(holes(&gui, grid()).scrim.is_empty(), "{what}: nothing up, no scrim");
        up(&mut gui);
        assert!(gui.dims_the_window(), "{what} is up");
        draw(&mut gui);
        assert_eq!(gui.peer_recs.band_row, Some((band, true)), "{what}: the band stands under it");
        assert!(holes(&gui, grid()).scrim.iter().all(|hole| hole == &band || !hole.intersects(band)), "{what}: no window over the row");
        assert_eq!(spared(&gui), [band], "{what}: the band row spared");
        gui.chrome.forced = Some(off);
        draw(&mut gui);
        assert!(holes(&gui, grid()).scrim.is_empty(), "{what}: the scrim off, no hole");
    }
    let mut gui = room::admin_room();
    gui.chrome.forced = Some(FRAME);
    from_the_queue(&mut gui);
    draw(&mut gui);
    assert_eq!(gui.peer_recs.band_row, Some((band, false)), "no clip: the verbs line on the row");
    assert_eq!(spared(&gui), Vec::<Rect>::new(), "the verbs line dims");

    // The last row: the tips with the key hints on, the countdown with a quit
    // waiting for a sync's save, else dimmed with the window.
    let last = Rect { x: 0, y: 29, width: 100, height: 1 };
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    assert_eq!(spared(&gui), Vec::<Rect>::new(), "key hints off, no quit: nothing spared");
    gui.config.gui.key_hints = true;
    gui.ui.key_hints = true;
    let rows = draw(&mut gui);
    assert!(!rows[29].trim().is_empty(), "the sheet's keys on the last row");
    assert_eq!(spared(&gui), [last], "the tips row spared");
    gui.chrome.forced = Some(off);
    draw(&mut gui);
    assert!(holes(&gui, grid()).scrim.is_empty(), "the scrim off, no hole");
    gui.chrome.forced = Some(FRAME);
    gui.config.gui.key_hints = false;
    gui.ui.key_hints = false;
    let (host, _inbox, tell) = device::TransferHost::quiet();
    gui.device.transfer = Some(host);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    tell.send(crate::device::worker::Event::Watched { failed: None }).unwrap();
    tell.send(crate::device::worker::Event::Card(Box::new(crate::device::worker::fixtures::syncing("E:", now)))).unwrap();
    let _ = device::frame(&mut gui);
    gui.device.quit_since = Some(std::time::Instant::now());
    let words = device::quit_words(&gui).expect("the quit waits for the sync's save");
    let rows = draw(&mut gui);
    assert!(rows[29].contains(words.split(' ').next().unwrap_or_default()), "the countdown on the last row: {:?}", rows[29]);
    assert!(gui.dims_the_window(), "the sheet still up");
    assert_eq!(spared(&gui), [last], "the countdown spared");
    gui.chrome.forced = Some(off);
    draw(&mut gui);
    assert!(holes(&gui, grid()).scrim.is_empty(), "the scrim off, no hole");
}

/// The shapes of a pass that fill in the scrim's colour, by their place.
fn scrim_shapes(full: &egui::FullOutput) -> Vec<usize> {
    let scrim = |shape: &egui::Shape| matches!(shape, egui::Shape::Rect(rect) if rect.fill == studio::SCRIM);
    full.shapes.iter().enumerate().filter(|(_, clipped)| scrim(&clipped.shape)).map(|(k, _)| k).collect()
}

/// Whether a primitive is the scrim's paint: a mesh in its colour alone,
/// the feathered rim's transparent.
fn is_scrim(job: &egui::epaint::ClippedPrimitive) -> bool {
    let egui::epaint::Primitive::Mesh(mesh) = &job.primitive else { return false };
    let clear = egui::Color32::TRANSPARENT;
    mesh.vertices.iter().any(|v| v.color == studio::SCRIM) && mesh.vertices.iter().all(|v| v.color == studio::SCRIM || v.color == clear)
}

/// A Seeds sheet over `gui` with a row its menu hangs from: a song of the
/// queue's added to More like, the sheet opened from quick config.
fn seeds_up(gui: &mut Gui) {
    use crate::tui::app::{Origin, SeedKey, SeedList};
    let key = SeedKey::new(&Origin { server: gui.app.session.server.clone(), peer: None }, "music/0.mp3");
    let song = gui.app.queue.items[0].track.clone();
    assert!(gui.app.seeds.add_manual(SeedList::MoreLike, key, song, crate::clock::Instant::now()));
    gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Press(crate::gui::dj::quick::QStop::Seeds)));
}

/// [`seeds_up`], and the menu of its row down: the press its `[⋯]`
/// registered, once a frame drew it.
fn seeds_menu(gui: &mut Gui) {
    seeds_up(gui);
    draw(gui);
    let dots = gui.ui.clicks_since(Mark::default()).iter().find(|(_, act)| format!("{act:?}").contains("Press(Menu(")).cloned();
    gui.act(dots.expect("a row's [\u{22ef}]").1);
}

/// Peer recs with Signal Fires' clip sounding, its band standing on the
/// verbs line's row, every part of the chrome egui's.
fn band_gui() -> Gui {
    use crate::gui::peer_recs::{PeerAct, kit as room};
    let mut gui = room::admin_room();
    gui.chrome.forced = Some(FRAME);
    gui.act(Act::Peer(PeerAct::Slot(2)));
    let ticket = room::resolve(&mut gui).expect("Signal Fires plays");
    room::sounding(&mut gui, ticket, crate::player::AsidePhase::Playing, 12.0);
    gui.pending.clear();
    gui
}

/// The scrim lies over the whole window while a modal that dims it is up
/// (D-S3-1): one fill in the scrim's colour over the window's points,
/// painted through a clip of exactly them, after all the strip, the bar and
/// the frame paint and before the server menu over it, in a part of the
/// whole window cut round the scrim's holes. None with nothing up, under
/// quick config, the server menu, Recently played (Q-S3-3 b) or the quit's
/// gate alone. The bar or the strip left bright under a modal, or a popup
/// dimmed under its own scrim, fails here.
#[test]
fn the_scrim_lies_over_the_whole_window_under_every_popup() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let window = stage.cells.points;

    let mut gui = frame_gui(3);
    gui.playlists.confirm = Some("Road trip".into());
    gui.servers.drop_open = true;
    draw(&mut gui);
    assert!(gui.dims_the_window() && gui.servers.drop_open, "a delete gate up, the menu over it");
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    let at = scrim_shapes(&full);
    assert_eq!(at.len(), 1, "one scrim: {at:?}");
    let scrim = &full.shapes[at[0]];
    let egui::Shape::Rect(fill) = &scrim.shape else { unreachable!("a fill") };
    assert_eq!((fill.rect, scrim.clip_rect), (window, window), "over the whole window, clipped to it");
    let part = out.parts.iter().position(|part| part.rect == window).expect("the scrim's part");
    let cuts: Vec<egui::Rect> = holes(&gui, grid()).scrim.iter().map(|rect| stage.cells.hole(*rect)).collect();
    assert!(!cuts.is_empty(), "the gate's window a hole");
    assert_eq!(out.parts[part].holes, cuts, "cut round the scrim's holes");
    // Under it all the strip, the bar and the frame paint; over it the menu.
    let strip = stage.cells.rect(row0());
    let bar = stage.cells.rect(gui.chrome.bar.as_ref().expect("the bar").layout.rect);
    let frame: Vec<egui::Rect> = gui.middle.mark.as_ref().expect("the frame's slot").parts.all().map(|part| stage.cells.rect(part)).collect();
    let menu = out.parts.get(part + 1).expect("the menu's part after the scrim's").rect;
    let (mut under, mut over) = (0, 0);
    for (k, clipped) in full.shapes.iter().enumerate() {
        let clip = clipped.clip_rect;
        if clip == strip || clip == bar || frame.contains(&clip) {
            assert!(k < at[0], "{k}, clipped to {clip:?}, is under the scrim at {}", at[0]);
            under += 1;
        }
        if clip == menu {
            assert!(k > at[0], "{k}, the menu's, is over the scrim at {}", at[0]);
            over += 1;
        }
    }
    assert!(under > 0 && over > 0, "the strip's, the bar's and the frame's shapes ({under}), the menu's ({over})");

    type Up = fn(&mut Gui);
    let undimmed: [(&str, Up); 5] = [
        ("nothing up", |_| {}),
        ("quick config", |gui| {
            gui.act(Act::DjQuick(crate::gui::dj::QuickAct::Toggle));
        }),
        ("the server menu", |gui| gui.servers.drop_open = true),
        ("Recently played", |gui| {
            *gui = openers_gui(3);
            gui.middle.recent_chip = Some(Rect::new(68, 12, 17, 3));
            gui.act(Act::DjRecentOpen);
            assert!(gui.dj.recent.is_some(), "the list down");
        }),
        ("the quit's gate", |gui| gui.device.quit_gate = true),
    ];
    for (what, up) in undimmed {
        let mut gui = frame_gui(3);
        up(&mut gui);
        draw(&mut gui);
        assert!(!gui.dims_the_window(), "{what}: dims nothing");
        let (out, full) = stage.shot(&gui, Vec::new(), false);
        assert!(scrim_shapes(&full).is_empty(), "{what}: no scrim");
        assert!(out.parts.iter().all(|part| part.rect != window), "{what}: no part of the whole window");
    }
}

/// Under the scrim a cells modal and what stacks on it stand bright: the
/// pass's paint cut as the window's panel cuts it (`panel::holed`) leaves no
/// piece of the scrim on the Playlists dialog, the Seeds sheet or its row's
/// menu, the Copies list's window, a delete gate or the quit's gate's box
/// over it, while the Copies list's band, the blank ground beside its window,
/// dims with the screen (D-S3-4). Its paint lands in its own part and no
/// other primitive does, so nothing else is cut round the scrim's holes.
/// And on windows whose points the root's clip rounds past a part's slack,
/// 1001 by 601 pixels at 125 % and 1001 by 577 at 150 % (D-S3-40), the scrim
/// still lands in its part: the band dims there, and Peer recs' band row and
/// the tips row under a song's sheet stay bright. Painted through the root's
/// clip, the scrim fell out of its part there and was cut round every
/// overlay: the band bright, the spared rows dimmed.
#[test]
fn under_the_scrim_a_cells_modal_and_what_stacks_on_it_stand_bright() {
    use crate::gui::PLAYLISTS_NAV;
    let _en = crate::setup::tests::in_locale("en");
    // The pass over `gui` cut as the panel cuts it: the pieces of the scrim's
    // paint left. Its one primitive lands in the scrim's part, the window's,
    // and no other primitive does.
    let pieces = |stage: &Stage, gui: &Gui, what: &str| -> Vec<egui::Rect> {
        let (out, full) = stage.shot(gui, Vec::new(), false);
        let jobs = stage.ctx.tessellate(full.shapes, full.pixels_per_point);
        let window = stage.cells.points;
        let smallest = |clip: egui::Rect| {
            let holding = out.parts.iter().filter(|part| part.rect.expand(0.01).contains_rect(clip));
            holding.min_by(|a, b| a.rect.area().total_cmp(&b.rect.area())).map(|part| part.rect)
        };
        let own: Vec<egui::Rect> = jobs.iter().filter(|job| is_scrim(job)).map(|job| job.clip_rect).collect();
        assert_eq!(own.len(), 1, "{what}: one primitive of the scrim's");
        assert_eq!(smallest(own[0]), Some(window), "{what}: the scrim's, clipped to {:?}, lands in its part", own[0]);
        for job in jobs.iter().filter(|job| !is_scrim(job)) {
            assert_ne!(smallest(job.clip_rect), Some(window), "{what}: a primitive clipped to the screen, {:?}", job.clip_rect);
        }
        let every: Vec<egui::Rect> = holes(gui, stage.cells.grid).every.iter().map(|rect| stage.cells.hole(*rect)).collect();
        let cut = crate::gui::window::panel::holed(jobs, &out.parts, &every);
        cut.iter().filter(|job| is_scrim(job)).map(|job| job.clip_rect).collect()
    };
    let bright = |stage: &Stage, pieces: &[egui::Rect], rect: Rect| {
        let hole = stage.cells.hole(rect);
        pieces.iter().all(|piece| !piece.intersect(hole).is_positive())
    };
    let dimmed = |stage: &Stage, pieces: &[egui::Rect], cell: Position| {
        let at = stage.cells.rect(Rect { x: cell.x, y: cell.y, width: 1, height: 1 }).center();
        pieces.iter().any(|piece| piece.contains(at))
    };
    // The windows since the layers' mark, and the overlays (a band as itself).
    let since = |gui: &Gui| {
        let mark = gui.chrome.layers.expect("the layers' mark");
        (gui.ui.windows_since(mark), gui.ui.overlays_since(mark).to_vec())
    };
    // The Copies list over Files with the queue folded: its window, and the
    // band it clears on its rows.
    let copies = |gui: &mut Gui, w: u16, h: u16| -> (Rect, Rect) {
        gui.queue_open = false;
        gui.discover.copies = Some(crate::gui::keep::CopiesUi::default());
        draw_at(gui, w, h);
        let (windows, overlays) = since(gui);
        let at = overlays.iter().position(|rect| !windows.contains(rect)).expect("a band");
        assert!(overlays[at].x < windows[at].x, "the window inside its band: {windows:?} in {overlays:?}");
        (windows[at], overlays[at])
    };

    let stage = Stage::new();
    type Up = fn(&mut Gui);
    let states: [(&str, Up); 3] = [
        ("the Playlists room's name dialog", |gui| {
            gui.active = PLAYLISTS_NAV;
            gui.act(Act::PlNew);
        }),
        ("the Seeds sheet and its row's menu", seeds_menu),
        ("the quit's gate over a delete gate", |gui| {
            gui.playlists.confirm = Some("Road trip".into());
            gui.device.quit_gate = true;
        }),
    ];
    for (what, up) in states {
        let mut gui = frame_gui(3);
        up(&mut gui);
        draw(&mut gui);
        let (windows, _) = since(&gui);
        assert!(!windows.is_empty() && gui.dims_the_window(), "{what}: up, its windows registered");
        let pieces = pieces(&stage, &gui, what);
        for window in &windows {
            assert!(bright(&stage, &pieces, *window), "{what}: {window:?} bright");
        }
        assert!(dimmed(&stage, &pieces, Position { x: 10, y: 0 }) && dimmed(&stage, &pieces, Position { x: 30, y: 27 }), "{what}: the strip and the bar dim");
    }

    let mut gui = frame_gui(3);
    let (window, band) = copies(&mut gui, 100, 30);
    let pieces_now = pieces(&stage, &gui, "the Copies list");
    assert!(bright(&stage, &pieces_now, window), "the Copies list's window bright");
    assert!(dimmed(&stage, &pieces_now, Position { x: band.x, y: band.y + 1 }), "its band's ground dims");

    // Windows whose points the root's clip rounds past the slack.
    for (px, py, ppp, w, h) in [(1001.0, 601.0, 1.25, 100, 30), (1001.0, 577.0, 1.5, 100, 24)] {
        let at = format!("{px}x{py} pixels at {ppp}");
        let stage = Stage::sized(w, h, ppp);
        let cells = Cells { points: egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(px / ppp, py / ppp)), ..stage.cells };
        let stage = Stage { cells, ..stage };
        assert!((stage.cells.points.max.x * 32.0).fract() != 0.0, "{at}: the window's width falls off a 32nd of a point");

        let mut gui = frame_gui(3);
        let (window, band) = copies(&mut gui, w, h);
        let cut = pieces(&stage, &gui, &at);
        assert!(bright(&stage, &cut, window), "{at}: the Copies list's window bright");
        assert!(dimmed(&stage, &cut, Position { x: band.x, y: band.y + 1 }), "{at}: its band's ground dims");

        let mut gui = band_gui();
        gui.config.gui.key_hints = true;
        gui.ui.key_hints = true;
        let host = crate::gui::peer_recs::kit::HOST;
        gui.app.queue.items.push(crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, host));
        gui.act(Act::QueueMore(0));
        draw_at(&mut gui, w, h);
        let (row, true) = gui.peer_recs.band_row.expect("the band's row") else { panic!("{at}: the band stands") };
        let cut = pieces(&stage, &gui, &at);
        let last = Rect { x: 0, y: h - 1, width: w, height: 1 };
        assert!(bright(&stage, &cut, row), "{at}: the band row {row:?} bright");
        assert!(bright(&stage, &cut, last), "{at}: the tips row bright");
        assert!(dimmed(&stage, &cut, Position { x: 10, y: 0 }), "{at}: the strip dims");
    }
}

/// Under the scrim a press off a cells modal is still the modal's, as
/// ruling 3 has it, modal by modal (D-S3-5): on the strip, the bar and the
/// room the cells' registry answers with the modal's catcher (a close or its
/// Guard), the chrome claims nothing, and the pass, the scrim in it, takes
/// no act of its own for a press there. A guard: the scrim is paint alone,
/// and one that took a press would eat what closes the modal.
#[test]
fn a_press_under_the_scrim_is_the_cells_modals_as_ruling_3_says() {
    use crate::gui::{DJ_NAV, PLAYLISTS_NAV, torrent};
    let _en = crate::setup::tests::in_locale("en");
    let left = egui::PointerButton::Primary;
    type Up = fn(&mut Gui);
    let modals: [(&str, Up); 14] = [
        ("a playlist's name dialog", |gui| {
            gui.active = PLAYLISTS_NAV;
            gui.act(Act::PlNew);
        }),
        ("a playlist's delete gate", |gui| gui.playlists.confirm = Some("Road trip".into())),
        ("Sonic path's menu", |gui| {
            gui.active = SONIC_NAV;
            gui.sonic.menu = Some(SonicSide::Start);
        }),
        ("Sonic path's save prompt", |gui| gui.app.sonic_playlist_name = Some("Departure".into())),
        ("the DJ's question", |gui| gui.app.dj_chooser = Some(Default::default())),
        ("a DJ sheet", |gui| {
            gui.active = DJ_NAV;
            gui.act(Act::DjRowKey(crate::gui::dj::Row::Batch));
        }),
        ("the Seeds sheet", seeds_up),
        ("its row's menu", seeds_menu),
        ("the mood filters", |gui| {
            *gui = mood_wall_gui();
            gui.act(Act::Mood(moods::MoodAct::Open { key: false }));
        }),
        ("the Copies list", |gui| gui.discover.copies = Some(crate::gui::keep::CopiesUi::default())),
        ("Add torrent's Metadata sheet", |gui| {
            gui.torrent.sheet = Some(torrent::Sheet::Metadata(torrent::MetaStop::Artist));
        }),
        ("the servers' form", |gui| {
            gui.act(Act::SrvAdd);
        }),
        ("a server's remove confirm", |gui| {
            gui.config.servers.push(ServerEntry { url: "http://host:3000".into(), ..Default::default() });
            gui.servers.confirm = Some("http://host:3000".into());
        }),
        ("a server's QR", |gui| {
            gui.servers.qr = Some(servers::Qr { code: "ABCD-EFGH".into(), lines: Vec::new(), art: None, label: "Home".into() });
        }),
    ];
    let stage = Stage::new();
    for (what, up) in modals {
        let mut gui = frame_gui(3);
        up(&mut gui);
        draw(&mut gui);
        assert!(gui.dims_the_window(), "{what} is up");
        let catcher = gui.ui.clicks_since(Mark::default()).iter().rev().find(|(rect, _)| *rect == grid()).map(|(_, act)| act.clone());
        let catcher = catcher.unwrap_or_else(|| panic!("{what}: a catcher over the window"));
        let windows = gui.ui.overlays_since(gui.chrome.layers.expect("the layers' mark")).to_vec();
        let play = gui.chrome.bar.as_ref().expect("the bar").layout.group[2].0;
        let points = [Position { x: 10, y: 0 }, Position { x: play.x + 1, y: play.y + 1 }, Position { x: 18, y: 2 }, Position { x: 62, y: 23 }];
        let off: Vec<Position> = points.into_iter().filter(|at| !windows.iter().any(|window| window.contains(*at))).collect();
        assert!(off.len() >= 3, "{what}: the strip, the bar and some of the room off its windows: {off:?} of {windows:?}");
        for at in off {
            let hit = gui.ui.hit(at);
            assert!(hit == Some(catcher.clone()) || hit == Some(Act::Guard), "{what}: a press at {at:?} is the modal's, not {hit:?}");
            let point = stage.cells.rect(Rect { x: at.x, y: at.y, width: 1, height: 1 }).center();
            let out = stage.pass(&gui, vec![button(point, left, true), button(point, left, false)]);
            assert!(out.parts.iter().any(|part| part.rect == stage.cells.points), "{what}: the scrim stands");
            assert!(out.presses.iter().all(|(_, act)| act.is_none()), "{what}: the pass takes no act at {at:?}: {:?}", out.presses);
        }
        assert_eq!(gui.chrome.claims, Claims::default(), "{what}: the chrome claims nothing");
    }
}

// ── The modal layer egui draws ──────────────────────────────────────────────

/// While egui draws the modal layer, a song's sheet or the empty queue's
/// Recently played list, it holds the whole grid less what the cells stacked
/// over its slot, the quit's gate's box, and nothing else of the
/// chrome's is live: not the strip's row 0, not the server menu put up under
/// the sheet, not the Library's frame. The router hears it as a popup, so
/// the page is told the pointer went; the bar lights nothing, the strip does
/// not hover and the frame does not light. Its slot registers nothing over
/// the layers' mark, no click and no overlay, and through a pass a press
/// anywhere off the sheet's window is its catcher's. Left to the frame or the
/// strip, a press meant for the scrim would work what lies under it.
#[test]
fn the_modal_layer_holds_the_grid_less_what_stacks_over_it() {
    let _en = crate::setup::tests::in_locale("en");
    let left = egui::PointerButton::Primary;
    // What the layer holds, nothing else of the chrome's live with it.
    let only_the_layer = |gui: &Gui, what: &str| -> Vec<Rect> {
        let live = live(gui, grid());
        assert!(live.strip.is_empty() && live.popup.is_empty() && live.middle.is_empty(), "{what}: {live:?}");
        assert_eq!(gui.chrome.claims, Claims { live: live.layer.clone(), context: Vec::new(), popup: true }, "{what}: the router's");
        assert_eq!(bar_hot(gui, &gui.chrome.claims), None, "{what}: nothing of the bar lights");
        let views = views(gui, grid(), None, live.clone(), None, holes(gui, grid()));
        assert!(!views.hover && !views.lit, "{what}: the strip and the frame unlit");
        live.layer
    };

    let mut gui = frame_gui(3);
    gui.ui.pointer = Some(Position { x: 30, y: 10 });
    gui.servers.drop_open = true;
    gui.act(Act::QueueMore(0));
    assert!(!gui.servers.drop_open, "the sheet's opening closed the menu");
    draw(&mut gui);
    assert_eq!(only_the_layer(&gui, "a song's sheet"), [grid()]);
    let (layers, sheet) = (gui.chrome.layers.expect("the layers' mark"), gui.chrome.sheet.expect("the sheet's slot"));
    assert!(gui.ui.overlays_since(layers).is_empty() && gui.ui.clicks_since(sheet).is_empty(), "the slot registers nothing");

    // Through a pass: on the strip, in the room, on the queue and on the bar
    // a press is the catcher's, and nothing of what lies under it acts. The
    // sheet's area takes presses from the pass after the one it appeared in.
    let stage = Stage::new();
    for (x, y) in [(5, 0), (30, 3), (90, 10), (50, 27)] {
        let at = stage.at(x, y);
        for _ in 0..2 {
            let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
        }
        let out = stage.pass(&gui, vec![button(at, left, true), button(at, left, false)]);
        assert_eq!(out.presses, [(at, Some(Act::SheetClose))], "a press on ({x}, {y})");
    }

    // The menu put up under the sheet, which no press can do: the layer
    // holds still.
    gui.servers.drop_open = true;
    draw(&mut gui);
    assert_eq!(only_the_layer(&gui, "the menu under the sheet"), [grid()]);
    gui.servers.drop_open = false;

    gui.device.quit_gate = true;
    draw(&mut gui);
    let sheet = gui.chrome.sheet.expect("the sheet's slot");
    let over: Vec<Rect> = gui.ui.clicks_since(sheet).iter().map(|(rect, _)| *rect).collect();
    assert!(!over.is_empty(), "the gate's box, stacked over the sheet");
    let held = only_the_layer(&gui, "the quit's gate over the sheet");
    for at in grid().positions() {
        let theirs = over.iter().any(|rect| rect.contains(at));
        assert_eq!(held.iter().any(|rect| rect.contains(at)), !theirs, "{at:?}");
    }

    let mut gui = openers_gui(3);
    gui.middle.recent_chip = Some(Rect::new(68, 12, 17, 3));
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    assert!(gui.dj.recent.is_some(), "Recently played stands");
    assert_eq!(only_the_layer(&gui, "Recently played"), [grid()]);
    let recent = gui.chrome.recent.expect("its slot");
    assert!(gui.ui.overlays_since(recent).is_empty() && gui.ui.clicks_since(recent).is_empty(), "its slot registers nothing");
    let at = stage.at(40, 10);
    for _ in 0..2 {
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
    }
    let out = stage.pass(&gui, vec![button(at, left, true), button(at, left, false)]);
    assert_eq!(out.presses, [(at, Some(Act::DjRecentClose))], "a press off the list closes it");
}

/// The sheet's slot keeps the sheet's duties where egui draws it, as the
/// cells' draw keeps them: the cover the sheet names on record, so the cache
/// keeps it, and the cells' own cover slot let go, egui drawing the cover;
/// the keys the modal's, so Files' open filter under it notes no caret and
/// the input method stays off; Open elsewhere's rect for the wheel cleared,
/// no cells list drawn to set it; a lead's sheet closed once its lead is out
/// of view. What it laid out stands for its own frame alone, none on a frame
/// that ran no slot. It registers nothing: no click, no tip, no overlay. A
/// slot that skipped them left the input method on under the sheet, or the
/// wheel scrolling a list no longer drawn.
#[test]
fn the_sheets_slot_keeps_its_duties_whichever_face_draws() {
    use crate::gui::{FILES_NAV, actions};
    let _en = crate::setup::tests::in_locale("en");
    let mut gui = frame_gui(3);
    gui.app.art.insert("0.jpeg".into(), crate::tui::art::Art::from_rgb(2, 2, vec![90; 12]));
    gui.chrome.forced = Some(LAYERS_CELLS);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    assert!(gui.app.sheet_on_view_is(Some("0.jpeg")), "the cells': the cover on record");
    assert!(actions::cover_slot_held(&gui), "the cells' cover slot drawn");
    assert!(gui.actions.laid.is_none() && gui.chrome.sheet.is_none(), "no slot where the cells draw");

    gui.chrome.forced = Some(FRAME);
    gui.discover.links.at = Some(Rect::new(40, 8, 30, 6));
    draw(&mut gui);
    assert!(gui.app.sheet_on_view_is(Some("0.jpeg")), "egui's: the cover on record still");
    assert!(!actions::cover_slot_held(&gui), "the cells' cover slot let go");
    assert_eq!(gui.discover.links.at, None, "no rect for the wheel");
    let laid = gui.actions.laid.as_ref().expect("the slot laid the sheet out");
    assert_eq!((laid.counts.rows, laid.cells), (6, Cells::opening(grid())), "a queue item's six rows, on the opening cells");
    let sheet = gui.chrome.sheet.expect("the sheet's slot");
    assert!(gui.ui.clicks_since(sheet).is_empty() && gui.ui.overlays_since(sheet).is_empty(), "nothing registered after it");
    let cells_sheet = |act: &Act| matches!(act, Act::SheetClose | Act::SheetVerb(_) | Act::Rate(_) | Act::Guard);
    assert!(!gui.ui.clicks_since(Mark::default()).iter().any(|(_, act)| cells_sheet(act)), "no click of the cells' sheet");
    assert!(gui.ui.tips.is_empty(), "no tip: the screen's dropped, and the slot registers none");
    assert!(gui.ui.overlays_since(Mark::default()).is_empty(), "no overlay");

    gui.act(Act::SheetClose);
    draw(&mut gui);
    assert!(gui.actions.laid.is_none() && gui.chrome.sheet.is_none(), "the sheet closed: no slot, none laid");
    assert!(gui.app.sheet_on_view_is(None), "nor a cover on record");

    // The open filter under the sheet holds the keys no more.
    let mut gui = frame_gui(3);
    gui.app.files.apply_filter("night drive".into());
    gui.app.filtering = true;
    draw(&mut gui);
    assert!(gui.ui.caret_at().is_some(), "the open filter holds the keys");
    gui.act(Act::More(Tab::Files, 0));
    draw(&mut gui);
    assert!(gui.actions.laid.is_some(), "egui's sheet over it");
    assert_eq!(gui.ui.caret_at(), None, "the sheet holds them");

    // A lead's sheet whose room is left: its lead out of view, it closes.
    let mut gui = crate::gui::peer_recs::kit::admin_room();
    gui.chrome.forced = Some(FRAME);
    draw(&mut gui);
    actions::open_lead(&mut gui, 0, false);
    draw(&mut gui);
    assert!(gui.actions.laid.as_ref().is_some_and(|laid| laid.counts.rows > 0), "a lead's sheet laid out");
    gui.active = FILES_NAV;
    draw(&mut gui);
    assert!(gui.actions.sheet.is_none() && gui.actions.laid.is_none(), "the room left: the sheet closed, none laid");
}

/// Under the modal layer egui draws no tip registered beneath ripens: the
/// pointer resting on the sheet over a DJ row whose value is cut, a row
/// whose tip ripens with nothing up, ripens nothing past the dwell, so no
/// cells tooltip is cut out of the sheet. And every window of the layer is
/// cut round what stands over it or must read bright beside it: the quit's
/// gate over the sheet, the window's last row while it carries the key
/// hints, Peer recs' band row while the band stands, each among the holes of
/// the sheet's window's part of the pass, in points. A cells tooltip bright
/// through a hole in the sheet, or the sheet painted over the quit's gate,
/// fails here.
#[test]
fn under_the_layer_no_tip_beneath_ripens_and_the_windows_are_cut_round_the_quit_gate() {
    use crate::gui::DJ_NAV;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    // The holes of the sheet's window's part of a pass.
    let window_holes = |gui: &Gui| -> Vec<egui::Rect> {
        let window = gui.actions.laid.as_ref().expect("the sheet's slot").geom.sheet;
        let out = stage.pass(gui, Vec::new());
        let part = window.part(stage.cells.points);
        out.parts.iter().find(|of| of.rect == part).unwrap_or_else(|| panic!("the sheet's part {part:?}: {:?}", out.parts)).holes.clone()
    };
    let in_points = |rects: &[Rect]| rects.iter().map(|rect| stage.cells.hole(*rect)).collect::<Vec<egui::Rect>>();
    // The tip that ripens with the pointer resting on `at`.
    let ripe = |gui: &mut Gui, at: Position| {
        gui.ui.pointer = Some(at);
        draw(gui);
        gui.ui.dwell_tick();
        gui.ui.dwell_backdate(crate::kit::TIP_DELAY);
        draw(gui);
        let tip = gui.ui.ripe_tooltip().map(|(_, text)| text.to_string());
        gui.ui.dismiss_tooltip();
        tip
    };

    let mut gui = frame_gui(3);
    gui.active = DJ_NAV;
    gui.app.dj.keyword_filter = true;
    gui.app.dj.keywords = (0..12).map(|i| format!("keyword{i}")).collect();
    draw(&mut gui);
    let found = gui.ui.tips.iter().find(|(_, text)| text.starts_with("keyword0 \u{b7} ")).cloned();
    let (row, words) = found.expect("Skip words' tip, its value cut");
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let frame = gui.actions.laid.as_ref().expect("the sheet's slot").geom.sheet.frame;
    let under = |at: &Position| frame.contains(stage.cells.rect(Rect { x: at.x, y: at.y, width: 1, height: 1 }).center());
    let on = row.positions().find(under).expect("the row under the sheet's window");
    gui.act(Act::SheetClose);
    assert_eq!(ripe(&mut gui, on), Some(words), "with nothing up the row's tip ripens");
    gui.act(Act::QueueMore(0));
    assert_eq!(ripe(&mut gui, on), None, "under the sheet it never does");
    assert!(holes(&gui, grid()).layer.is_empty(), "and nothing is cut out of the sheet");
    assert!(window_holes(&gui).is_empty(), "its window's part whole");

    gui.device.quit_gate = true;
    draw(&mut gui);
    let gate = gui.ui.overlays_since(gui.chrome.sheet.expect("the sheet's slot")).to_vec();
    assert_eq!(gate.len(), 1, "the quit's gate's box over the sheet");
    assert_eq!(holes(&gui, grid()).layer, gate, "the windows cut round it");
    assert_eq!(window_holes(&gui), in_points(&gate), "the sheet's part");
    gui.device.quit_gate = false;

    gui.config.gui.key_hints = true;
    gui.ui.key_hints = true;
    draw(&mut gui);
    let last = Rect { x: 0, y: 29, width: 100, height: 1 };
    assert_eq!(holes(&gui, grid()).layer, [last], "the tips row spared");
    assert_eq!(window_holes(&gui), in_points(&[last]), "the sheet's part");

    let mut gui = band_gui();
    let song = crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, crate::gui::peer_recs::kit::HOST);
    gui.app.queue.items.push(song);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let band = Rect { x: 17, y: 6, width: 80, height: 1 };
    assert_eq!(gui.peer_recs.band_row, Some((band, true)), "the band stands under the sheet");
    assert_eq!(holes(&gui, grid()).layer, [band], "its row spared");
    assert_eq!(window_holes(&gui), in_points(&[band]), "the sheet's part");
}

/// A press anywhere off the sheet's window closes the sheet, through the
/// pass and the frame's duties, as a press on the cells' backdrop does
/// (ruling 3): on the strip, the room, the queue and the bar, and in Peer
/// recs on the band's row, which the scrim leaves bright but which is the
/// modal's to answer. A press on the window's frame off its controls (the
/// head beside its words, the badge row's gap after its last word) does
/// nothing and the sheet stays, as the cells' guard holds. A press under
/// the scrim left to what lies there would work it; one on the frame left
/// to the catcher would close the sheet, or take another press's act.
#[test]
fn a_press_on_the_scrim_closes_the_sheet_and_one_on_its_frame_does_nothing() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let mut gui = frame_gui(3);
    for (x, y, what) in [(5, 0, "the strip"), (30, 2, "the room"), (90, 10, "the queue"), (50, 27, "the bar")] {
        gui.act(Act::QueueMore(0));
        let at = stage.at(x, y);
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::SheetClose))], "a press on {what}");
        assert!(gui.actions.sheet.is_none(), "{what}: the sheet closed");
    }

    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let geom = gui.actions.laid.as_ref().expect("the sheet's slot").geom.clone();
    let words_end = geom.head.min.x + 56.0 + 12.0 + 120.0;
    for (at, what) in [
        (egui::pos2(words_end, geom.head.min.y + 30.0), "the head, beside its words"),
        (egui::pos2(geom.badges.max.x - 20.0, geom.badges.center().y), "the badge row's gap"),
    ] {
        assert!(geom.sheet.frame.contains(at) && !geom.sheet.close_rect().contains(at), "{what} on the frame");
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, None)], "a press on {what}");
        assert!(gui.actions.sheet.is_some(), "{what}: the sheet stays");
    }

    // Peer recs' band's row, the window's right of it: the sheet stands
    // held under the row.
    let mut gui = band_gui();
    let song = crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, crate::gui::peer_recs::kit::HOST);
    gui.app.queue.items.push(song);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    assert_eq!(gui.peer_recs.band_row, Some((Rect { x: 17, y: 6, width: 80, height: 1 }, true)), "the band stands");
    let at = stage.at(90, 6);
    let frame = gui.actions.laid.as_ref().expect("the sheet's slot").geom.sheet.frame;
    assert!(!frame.contains(at), "off the window: {frame:?}");
    let (presses, ..) = stage.press(&mut gui, at, left);
    assert_eq!(presses, [(at, Some(Act::SheetClose))], "a press on the band's row");
    assert!(gui.actions.sheet.is_none(), "the band's row: the sheet closed");
}

/// The sheet's close works as the cells' [X]: the act the cells register
/// there (`SheetClose`) is its press's, through the pass and the frame's
/// duties, and the sheet closes; after the cells' dwell its tooltip hangs
/// 4 under it with the words the cells' tip has, "Close" with key hints
/// off and "Close — Esc" with them on. A close of its own wording, or one
/// that acted on the release, would part the faces.
#[test]
fn the_sheets_close_works_as_the_cells_x() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    for hints in [false, true] {
        // The cells' [X]: its act and its tip.
        let mut gui = frame_gui(3);
        gui.config.gui.key_hints = hints;
        gui.ui.key_hints = hints;
        gui.chrome.forced = Some(LAYERS_CELLS);
        gui.act(Act::QueueMore(0));
        draw(&mut gui);
        let clicks = gui.ui.clicks_since(Mark::default()).to_vec();
        let x = clicks.iter().find(|(rect, act)| rect.width == 3 && rect.height == 1 && *act == Act::SheetClose).expect("the cells' [X]").0;
        let words = gui.ui.tips.iter().find(|(rect, _)| *rect == x).expect("its tip").1.clone();
        assert_eq!(words, if hints { "Close \u{2014} Esc" } else { "Close" }, "the cells' tip, key hints {hints}");

        gui.chrome.forced = Some(FRAME);
        draw(&mut gui);
        let close = gui.actions.laid.as_ref().expect("the sheet's slot").geom.sheet.close_rect();
        let at = close.center();
        // The area sized in the pass it appears in, the close hovered from
        // the pass after the one that laid it out, then the dwell.
        let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            let _ = stage.pass(&gui, Vec::new());
        }
        stage.clock.set(stage.clock.get() + 1.0);
        let (out, full) = stage.shot(&gui, Vec::new(), false);
        let tip = full.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Close") => Some((clipped.clip_rect, text.galley.text().to_string())),
            _ => None,
        });
        let (rect, said) = tip.expect("the close's tooltip, after the dwell");
        assert_eq!(said, words, "the cells' words, key hints {hints}");
        assert!((rect.min.y - (close.max.y + 4.0)).abs() < 0.51, "4 under the close: {rect:?} under {close:?}");
        assert!(out.parts.iter().any(|part| part.rect == rect && part.holes.is_empty()), "a part of its own: {:?}", out.parts);

        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::SheetClose))], "its press, key hints {hints}");
        assert!(gui.actions.sheet.is_none(), "the sheet closed");
    }
}

/// A star sets its whole star and the star that is the rating clears it,
/// through the pass and the frame's duties, by the rating the pass drew:
/// on an unrated song the third star's press rates it three (6 on the
/// wire), and the next pass lights three stars; a press on the third again
/// clears it. The pointer resting on a star hangs "Rate" 4 under its box,
/// centred on it, after the dwell. A write the server refuses puts the
/// last rating back, and the stars drawn with it. A star that set the
/// wrong value, or stars that kept a refused rating, fail here.
#[test]
fn a_star_sets_its_whole_star_the_rating_clears_and_rate_hangs_under_it() {
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let file = "music/0.mp3";
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let badges = gui.actions.laid.as_ref().expect("the sheet's slot").geom.badges;
    // Star k's box: 11 points from the badge row's left.
    let star = |k: usize| egui::Rect::from_min_size(egui::pos2(badges.min.x + 11.0 * k as f32, badges.min.y), egui::vec2(11.0, badges.height()));
    // The stars a pass draws lit, whole or by half: their fills.
    let lit = |gui: &Gui| {
        let (_, full) = stage.shot(gui, Vec::new(), false);
        let fill = |shape: &egui::Shape| matches!(shape, egui::Shape::Mesh(mesh) if badges.contains(mesh.calc_bounds().center()));
        full.shapes.iter().filter(|clipped| fill(&clipped.shape)).count()
    };
    assert_eq!(gui.app.rating_of(file), None, "unrated");
    assert_eq!(lit(&gui), 0);

    let third = star(2).center();
    let (presses, ..) = stage.press(&mut gui, third, left);
    assert_eq!(presses, [(third, Some(Act::Rate(6)))], "the third star sets three");
    assert_eq!((gui.app.rating_of(file), lit(&gui)), (Some(6), 3), "three stars lit");
    let (presses, ..) = stage.press(&mut gui, third, left);
    assert_eq!(presses, [(third, Some(Act::Rate(0)))], "the star that is the rating clears it");
    assert_eq!((gui.app.rating_of(file), lit(&gui)), (None, 0), "none lit");

    // Rate, after the dwell, 4 under the fifth star's box.
    let fifth = star(4);
    let _ = stage.pass(&gui, vec![egui::Event::PointerMoved(fifth.center())]);
    for _ in 0..2 {
        let _ = stage.pass(&gui, Vec::new());
    }
    stage.clock.set(stage.clock.get() + 1.0);
    let (_, full) = stage.shot(&gui, Vec::new(), false);
    let tip = full.shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Text(text) if text.galley.text() == "Rate" && clipped.clip_rect.min.y > badges.max.y => Some(clipped.clip_rect),
        _ => None,
    });
    let tip = tip.expect("Rate, the star's tooltip");
    assert!((tip.min.y - (fifth.max.y + 4.0)).abs() < 0.51, "4 under the star's box: {tip:?} under {fifth:?}");
    assert!((tip.center().x - fifth.center().x).abs() < 0.51, "centred on it: {tip:?} on {fifth:?}");

    // A refused write puts the last rating back, and its stars.
    let _ = stage.press(&mut gui, star(1).center(), left);
    let _ = stage.press(&mut gui, fifth.center(), left);
    assert_eq!((gui.app.rating_of(file), lit(&gui)), (Some(10), 5), "five stars");
    let seq = gui.pending.iter().rev().find_map(|effect| match effect {
        Effect::Api(ApiCmd::RateSong { seq, .. }) => Some(*seq),
        _ => None,
    });
    let refused = News::Rated { filepath: file.into(), rating: Some(10), seq: seq.expect("the write"), error: Some("refused".into()) };
    let effects = gui.app.apply_event(refused);
    gui.pend(effects);
    assert_eq!((gui.app.rating_of(file), lit(&gui)), (Some(4), 2), "refused: two stars again");
}

/// A press on a row runs what the last pass drew there, once: Add to end
/// of queue, pressed in a pass egui runs twice, puts the song at the
/// queue's end one time, and the sheet closes. A press on a place whose
/// row changed between the pass the hand saw and the one that hears it
/// takes nothing: the song no longer yours, Add to playlist goes, the
/// window shrinks a row and Remove from queue comes to stand where Song
/// Info stood, and the press removes nothing. A second press in the pass
/// that opens the picker takes nothing on it: a press on Add to playlist
/// never lands on a name. A press reported twice, or run on the row that
/// came to stand in its place, fails here.
#[test]
fn a_press_on_a_row_acts_what_the_last_pass_drew_and_a_new_layer_takes_none() {
    use crate::gui::actions::SheetAction;
    use crate::tui::app::{Effect, PlaylistNames};
    use crate::tui::worker::ApiCmd;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let tap = |at: egui::Pos2| vec![button(at, left, true), button(at, left, false)];
    let moved = |gui: &mut Gui, at: egui::Pos2| {
        for _ in 0..2 {
            stage.turn(gui, vec![egui::Event::PointerMoved(at)]);
        }
    };
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let rows = gui.actions.laid.as_ref().expect("the sheet's slot").geom.rows;
    let place = |k: usize, down: f32| egui::pos2(rows.center().x, rows.min.y + 28.0 * k as f32 + down);

    // Add to end of queue, its pass run twice.
    let at = place(2, 14.0);
    moved(&mut gui, at);
    draw(&mut gui);
    let out = stage.pass_again(&gui, tap(at), true);
    assert_eq!(out.presses, [(at, Some(Act::SheetVerb(SheetAction::AddEnd)))], "Add to end of queue, once");
    note_pass(&mut gui, stage.cells, out);
    after_draw(&mut gui);
    assert_eq!(gui.app.queue.items.len(), 4, "one song more");
    assert!(gui.actions.sheet.is_none(), "the sheet closed");

    // Song Info's place, which Remove from queue takes as the rows change.
    gui.act(Act::QueueMore(0));
    let at = place(4, 20.0);
    moved(&mut gui, at);
    gui.actions.sheet.as_mut().expect("the sheet").origin.peer = Some(3);
    let (presses, ..) = stage.turn(&mut gui, tap(at));
    let now = gui.actions.laid.as_ref().expect("the sheet's slot").geom.rows;
    assert!(now.min.y + 28.0 * 4.0 <= at.y && at.y < now.min.y + 28.0 * 5.0, "Remove from queue now there: {now:?}");
    assert_eq!(presses, [(at, None)], "a press on a row that changed takes nothing");
    assert_eq!(gui.app.queue.items.len(), 4, "nothing removed");
    assert!(gui.actions.sheet.is_some() && !gui.actions.info, "the sheet stands, Song Info not open");

    // The picker opened, and a press where its name stands in the pass that
    // first draws it.
    gui.actions.sheet.as_mut().expect("the sheet").origin.peer = None;
    draw(&mut gui);
    let at = place(3, 14.0);
    moved(&mut gui, at);
    let (presses, ..) = stage.turn(&mut gui, tap(at));
    assert_eq!(presses, [(at, Some(Act::SheetVerb(SheetAction::AddPlaylist)))], "Add to playlist");
    assert!(gui.actions.picker.is_some(), "the picker opens");
    // The server's names land before the next pass.
    gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into()]);
    draw(&mut gui);
    let picker = gui.actions.laid.as_ref().and_then(|laid| laid.geom.layer).expect("the picker's window");
    let name = egui::pos2(picker.inner.center().x, picker.inner.min.y + 40.0 + 28.0 + 14.0);
    let (presses, ..) = stage.turn(&mut gui, tap(name));
    assert_eq!(presses, [(name, None)], "a press where its name stands takes nothing");
    let added = gui.pending.iter().any(|effect| matches!(effect, Effect::Api(ApiCmd::AddToPlaylist { .. })));
    assert!(gui.actions.picker.is_some() && !added, "the picker stands, nothing added");
}

/// Where the sheet's layer paints of a pass, cut as the panel cuts it: the
/// scrim's and its windows' primitives, the sheet's and the one over it,
/// each where its mesh meets its clip. The sheet's area lays itself out
/// unseen in the pass it first appears in, so a pass runs first.
fn layer_paint(stage: &Stage, gui: &Gui) -> Vec<egui::Rect> {
    let _ = stage.pass(gui, Vec::new());
    let (out, full) = stage.shot(gui, Vec::new(), false);
    let geom = &gui.actions.laid.as_ref().expect("the sheet's slot").geom;
    let screen = stage.cells.points;
    let ours: Vec<egui::Rect> = [Some(screen), Some(geom.sheet.part(screen)), geom.layer.map(|window| window.part(screen))].into_iter().flatten().collect();
    assert!(out.parts.iter().any(|part| part.rect == ours[1]), "the sheet drawn: {:?}", out.parts);
    let smallest = |clip: egui::Rect| {
        let holding = out.parts.iter().filter(|part| part.rect.expand(0.01).contains_rect(clip));
        holding.min_by(|a, b| a.rect.area().total_cmp(&b.rect.area())).map(|part| part.rect)
    };
    let jobs = stage.ctx.tessellate(full.shapes, full.pixels_per_point);
    let jobs: Vec<_> = jobs.into_iter().filter(|job| smallest(job.clip_rect).is_some_and(|rect| ours.contains(&rect))).collect();
    let every: Vec<egui::Rect> = holes(gui, stage.cells.grid).every.iter().map(|rect| stage.cells.hole(*rect)).collect();
    let cut = crate::gui::window::panel::holed(jobs, &out.parts, &every);
    cut.iter()
        .map(|job| match &job.primitive {
            egui::epaint::Primitive::Mesh(mesh) => mesh.calc_bounds().intersect(job.clip_rect),
            _ => job.clip_rect,
        })
        .filter(|painted| painted.is_positive())
        .collect()
}

/// Every window of the layer in Peer recs stands under the band's row
/// (D-S3-7, §6.5): the lead's form, a track's sheet from the bar's card or
/// from a queue item, the picker and Song Info over the card's, each its
/// top 4 points under the row's foot and its foot 16 clear of the window's,
/// at 100×30 and at the floor with the key hints off and on; from the counts
/// alone, at 800×480 a seven-row sheet stands 116-460, the picker 116-456
/// with eight names on view and Song Info 116-456 with fourteen facts, and
/// at the floor a seven-row sheet shows four rows and Song Info ten facts.
/// Through the pass, cut as the panel cuts it, nothing the scrim or a window
/// paints meets the band's row, every window's shadow cut round it, nor the
/// tips row while it carries the keys. Centred, the card's sheet stood on
/// the band; flush on its row, a window's shadow shaded it.
#[test]
fn every_window_in_peer_recs_stands_under_its_band_row() {
    use crate::gui::actions::egui_view::{Counts, LayerKind, geom};
    use crate::gui::actions::{self, Picker};
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    let band = |y: u16| Rect::new(17, y, 80, 1);
    let edges = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    let laid = |h: u16, y: u16, rows: usize, layer: LayerKind, n: usize| {
        let counts = Counts { rows, cursor: 0, held: Some(band(y)), layer, n, links_row: None, state_lines: 1 };
        geom(Cells::opening(Rect::new(0, 0, 100, h)), &counts)
    };
    for (h, y, rows, frame, on_view) in [(30, 6, 5, edges(136.0, 116.0, 664.0, 404.0), 5), (30, 6, 7, edges(136.0, 116.0, 664.0, 460.0), 7), (24, 5, 7, edges(136.0, 100.0, 664.0, 360.0), 4)] {
        let at = laid(h, y, rows, LayerKind::None, 0);
        assert_eq!((at.sheet.frame, at.rows_fit), (frame, on_view), "a {rows}-row sheet at 100×{h}");
    }
    for (h, y, layer, n, frame, fit) in [
        (30, 6, LayerKind::Picker, 30, edges(192.0, 116.0, 608.0, 456.0), 8),
        (30, 6, LayerKind::Info, 19, edges(120.0, 116.0, 680.0, 456.0), 14),
        (24, 5, LayerKind::Info, 19, edges(120.0, 100.0, 680.0, 368.0), 10),
    ] {
        let at = laid(h, y, 5, layer, n);
        assert_eq!((at.layer.map(|window| window.frame), at.fit), (Some(frame), fit), "{layer:?} over {n} at 100×{h}");
    }

    // The bar's card's song, of the room's server, its sheet opened.
    fn from_the_card(gui: &mut Gui) {
        let metadata = TrackMetadata { title: Some("Glass Hours".into()), duration: Some(232.0), ..TrackMetadata::default() };
        gui.app.now_playing = Some(Track { filepath: "music/glass.flac".into(), metadata });
        gui.act(Act::NowMore);
    }
    type Up = fn(&mut Gui);
    let windows: [(&str, Up); 5] = [
        ("the lead's form", |gui| actions::open_lead(gui, 0, false)),
        ("the card's sheet", from_the_card),
        ("the picker over it", |gui| {
            from_the_card(gui);
            gui.actions.picker = Some(Picker::default());
            gui.app.playlist_names = PlaylistNames::Listed((0..30).map(|k| format!("Mix {k}")).collect());
        }),
        ("Song Info over it", |gui| {
            from_the_card(gui);
            gui.actions.info = true;
        }),
        ("a queue item's sheet", |gui| {
            let host = crate::gui::peer_recs::kit::HOST;
            gui.app.queue.items.push(crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, host));
            gui.act(Act::QueueMore(0));
        }),
    ];
    for (h, hints, y) in [(30, false, 6), (30, true, 6), (24, false, 5), (24, true, 4)] {
        let stage = Stage::sized(100, h, 1.0);
        for (what, up) in windows {
            let what = format!("{what} at 100×{h}, key hints {hints}");
            let mut gui = band_gui();
            gui.config.gui.key_hints = hints;
            gui.ui.key_hints = hints;
            up(&mut gui);
            draw_at(&mut gui, 100, h);
            assert!(gui.dims_the_window(), "{what}: up");
            let (row, true) = gui.peer_recs.band_row.unwrap_or_else(|| panic!("{what}: no band row")) else { panic!("{what}: the band stands") };
            assert_eq!(row.y, y, "{what}: the band's row");
            let laid = gui.actions.laid.as_ref().expect("the sheet's slot");
            let top = 16.0 * f32::from(y + 1) + 4.0;
            let foot = 16.0 * f32::from(h) - 16.0;
            for window in [Some(laid.geom.sheet), laid.geom.layer].into_iter().flatten() {
                assert_eq!(window.frame.min.y, top, "{what}: {:?} 4 under the band row", window.frame);
                assert!(window.frame.max.y <= foot, "{what}: {:?} 16 clear of the foot", window.frame);
            }
            let fit = ((foot - top - 148.0) / 28.0).floor() as usize;
            assert_eq!(laid.geom.rows_fit, laid.counts.rows.min(fit), "{what}: the rows the room holds");
            assert_eq!(laid.geom.sheet.frame.height(), 148.0 + 28.0 * laid.geom.rows_fit as f32, "{what}: as tall as they");
            let last = Rect { x: 0, y: h - 1, width: 100, height: 1 };
            let spared: &[Rect] = if hints { &[row, last] } else { &[row] };
            for painted in layer_paint(&stage, &gui) {
                for spared in spared {
                    assert!(!painted.intersect(stage.cells.hole(*spared)).is_positive(), "{what}: {painted:?} on {spared:?}");
                }
            }
        }
    }
}

/// The slot between Peer recs' band row and a window held under it shows
/// the ground as the scrim leaves it, not the letters the window cuts
/// (D-S3-7; PeerRecs.dc.html:191-193 draws the slot clean): under the
/// lead's form, a track's sheet from the bar's card and Song Info over it,
/// at 100×30 and at the floor, the queue folded and open, the points from
/// the band row's foot to each window's top, where the window spans the
/// row, are filled in that colour through a clip of the window's part,
/// under its shadow, and nothing else of the window's part is; and nothing
/// the layer paints, cut as the panel cuts it, lands on the band row. Left
/// bare, the slot showed the tops of the room's column heads, which the
/// window cut, as a dimmed dashed rule right under the bright band; filled
/// across the whole window, the fill ran on past the row's end over the
/// open queue, where no band stands above, and cut the title of a queue
/// item standing there mid-glyph.
#[test]
fn the_slot_under_the_band_row_shows_the_dimmed_ground_not_cut_letters() {
    let _en = crate::setup::tests::in_locale("en");
    let ground = studio::under_scrim(Pal::now().ground);
    fn from_the_card(gui: &mut Gui) {
        let metadata = TrackMetadata { title: Some("Glass Hours".into()), duration: Some(232.0), ..TrackMetadata::default() };
        gui.app.now_playing = Some(Track { filepath: "music/glass.flac".into(), metadata });
        gui.act(Act::NowMore);
    }
    type Up = fn(&mut Gui);
    let windows: [(&str, Up); 3] = [
        ("the lead's form", |gui| crate::gui::actions::open_lead(gui, 0, false)),
        ("the card's sheet", from_the_card),
        ("Song Info over it", |gui| {
            from_the_card(gui);
            gui.actions.info = true;
        }),
    ];
    for (h, queue) in [(30, true), (24, true), (30, false), (24, false)] {
        let stage = Stage::sized(100, h, 1.0);
        let screen = stage.cells.points;
        for (what, up) in windows {
            let what = format!("{what} at 100×{h}, the queue open {queue}");
            let mut gui = band_gui();
            gui.queue_open = queue;
            up(&mut gui);
            draw_at(&mut gui, 100, h);
            let (row, true) = gui.peer_recs.band_row.unwrap_or_else(|| panic!("{what}: no band row")) else { panic!("{what}: the band stands") };
            let band = stage.cells.hole(row);
            let geom = gui.actions.laid.as_ref().expect("the sheet's slot").geom.clone();
            let _ = stage.pass(&gui, Vec::new());
            let (_, full) = stage.shot(&gui, Vec::new(), false);
            for window in [Some(geom.sheet), geom.layer].into_iter().flatten() {
                // Beside the queue every window reaches past the row's end.
                assert!(!queue || window.frame.max.x > band.max.x, "{what}: {:?} past the end of {band:?}", window.frame);
                let (left, right) = (window.frame.min.x.max(band.min.x), window.frame.max.x.min(band.max.x));
                let slot = egui::Rect::from_min_max(egui::pos2(left, band.max.y), egui::pos2(right, window.frame.min.y));
                let part = window.part(screen);
                let at = |is: &dyn Fn(&egui::epaint::RectShape) -> bool| {
                    full.shapes.iter().position(|clipped| clipped.clip_rect == part && matches!(&clipped.shape, egui::Shape::Rect(r) if is(r)))
                };
                let fills: Vec<egui::Rect> = full
                    .shapes
                    .iter()
                    .filter(|clipped| clipped.clip_rect == part)
                    .filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Rect(r) if r.fill == ground => Some(r.rect),
                        _ => None,
                    })
                    .collect();
                let beside = fills.iter().filter(|fill| fill.min.x < band.min.x || fill.max.x > band.max.x).collect::<Vec<_>>();
                assert!(beside.is_empty(), "{what}: nothing filled beside the band row {band:?}: {beside:?}");
                assert_eq!(fills, [slot], "{what}: the slot under {band:?} filled where the window spans it");
                let fill = at(&|r| r.fill == ground && r.rect == slot).unwrap_or_else(|| panic!("{what}: the slot {slot:?} under {band:?} filled"));
                let shadow = at(&|r| r.blur_width > 0.0 && r.rect == window.frame.translate(egui::vec2(0.0, 10.0))).expect("the window's shadow");
                assert!(fill < shadow, "{what}: the fill under the window's shadow");
            }
            for painted in layer_paint(&stage, &gui) {
                assert!(!painted.intersect(band).is_positive(), "{what}: {painted:?} on the band row {band:?}");
            }
        }
    }
}

/// Under a layer the sheet rests (D-S3-11, B5): under the picker and under
/// Song Info, the pointer on one of the sheet's rows beside the layer,
/// nothing of the sheet is raised and the pass lists none of its controls,
/// while the keyboard's ring and its semibold stay on the row that opened
/// the layer, Add to playlist under the picker and Song Info under Song
/// Info. A press on the sheet beside the picker closes the picker alone,
/// and beside Song Info it closes Song Info alone, through the pass and the
/// frame's duties, the sheet staying (ruling 4). The sheet lighting under
/// the picker, as the cells' sheet does, its ring dropped, or a press beside
/// a layer taken by the sheet, fails here.
#[test]
fn under_a_layer_the_sheet_rests_and_a_press_off_the_layer_closes_it_alone() {
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let key = |gui: &mut Gui, code: KeyCode| {
        crate::gui::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
    };
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    let rows = gui.actions.laid.as_ref().expect("the sheet's slot").geom.rows;
    let row = |k: usize| egui::Rect::from_min_size(rows.min + egui::vec2(0.0, 28.0 * k as f32), egui::vec2(rows.width(), 28.0));
    // The pointer on Remove from queue, the sheet's last row, beside the
    // layer over it.
    let at = egui::pos2(row(5).min.x + 6.0, row(5).max.y - 4.0);
    // A pass with the pointer resting there: its shapes and what it lists.
    let rest = |gui: &mut Gui| {
        for _ in 0..2 {
            stage.turn(gui, vec![egui::Event::PointerMoved(at)]);
        }
        draw(gui);
        stage.shot(gui, Vec::new(), false)
    };
    let sheets = |act: &Act| matches!(act, Act::SheetVerb(_) | Act::Rate(_) | Act::SheetClose);
    let at_rest = |gui: &mut Gui, opened: usize, words: &str, what: &str| {
        let layer = gui.actions.laid.as_ref().and_then(|laid| laid.geom.layer);
        assert!(layer.is_none_or(|layer| !layer.frame.contains(at)), "{what}: the pointer beside the layer");
        let (out, full) = rest(gui);
        let rects = |pick: &dyn Fn(&egui::epaint::RectShape) -> bool| {
            full.shapes.iter().filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(r) if pick(r) => Some(r.rect),
                _ => None,
            }).collect::<Vec<_>>()
        };
        assert!(!rects(&|r| r.fill == pal.raised).contains(&row(5)), "{what}: the sheet's row unlit under the pointer");
        assert!(rects(&|r| r.stroke == egui::Stroke::new(1.0, pal.accent)).contains(&row(opened)), "{what}: the ring kept on {words}");
        let semibold = full.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => text.galley.text() == words && text.galley.job.sections[0].format.font_id == studio::strong(14.0),
            _ => false,
        });
        assert!(semibold, "{what}: {words} in the semibold");
        assert!(!out.spots.iter().any(|(_, act)| sheets(act)), "{what}: none of the sheet's controls listed: {:?}", out.spots);
    };

    // The picker, opened by the keys on Add to playlist.
    for _ in 0..3 {
        key(&mut gui, KeyCode::Down);
    }
    key(&mut gui, KeyCode::Enter);
    assert!(gui.actions.picker.is_some(), "the picker opens");
    gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into()]);
    draw(&mut gui);
    at_rest(&mut gui, 3, "Add to playlist", "under the picker");
    let (presses, ..) = stage.press(&mut gui, at, left);
    assert_eq!(presses, [(at, Some(Act::PickClose))], "a press beside the picker");
    assert!(gui.actions.picker.is_none() && gui.actions.sheet.is_some(), "the picker closed, the sheet stays");

    // Song Info, opened by the keys on its row.
    key(&mut gui, KeyCode::Down);
    key(&mut gui, KeyCode::Enter);
    assert!(gui.actions.info, "Song Info opens");
    at_rest(&mut gui, 4, "Song Info", "under Song Info");
    let (presses, ..) = stage.press(&mut gui, at, left);
    assert_eq!(presses, [(at, Some(Act::InfoClose))], "a press beside Song Info");
    assert!(!gui.actions.info && gui.actions.sheet.is_some(), "Song Info closed, the sheet stays");
}

/// A queue item's sheet with the picker's New playlist form over it, opened
/// as the keys and the pointer open it, `typed` typed in it by the keys.
fn naming_gui(typed: &str) -> Gui {
    use crate::gui::actions::SheetAction;
    use crate::tui::app::PlaylistNames;
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
    // The server's names land after the ask.
    gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into()]);
    gui.act(Act::PickNew);
    for c in typed.chars() {
        crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    gui
}

/// The New playlist field in the window's loop (T39's other half). The keys
/// move its caret and each pass draws it where they left it, inside the
/// field: Home to the name's start, End to its end, Ctrl+← a word back. The
/// input method's composition shows on the loop's next pass, underlined
/// after what was typed with the caret after it, and the cell the window
/// floats the input method's candidates by moves past it in that pass; with
/// the composition gone, both are as they were. The window hands a
/// composition over with no input and the field's caret is steady, so a
/// gated pass that found nothing new would skip its draw, the field showing
/// the name alone until something else drew. A press on Create adds the
/// song to the name typed, through the pass and the frame's duties, and the
/// sheet closes.
#[test]
fn the_new_playlist_field_shows_a_composition_on_the_loops_next_pass_and_create_adds() {
    use crate::gui::window::face::Face;
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    struct Quiet;
    impl crate::gui::Host for Quiet {
        fn pointer(&mut self, _hand: bool) {}
    }
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let cell = |foot: egui::Pos2| crate::gui::window::panel::caret_cell(foot, stage.cells.points, stage.cells.grid);
    let left = egui::PointerButton::Primary;

    // The keys move the caret; each pass draws it where they left it.
    let mut gui = naming_gui("Late night drive");
    let mut feet = Vec::new();
    for (code, modifiers) in [(KeyCode::Home, KeyModifiers::NONE), (KeyCode::End, KeyModifiers::NONE), (KeyCode::Left, KeyModifiers::CONTROL)] {
        crate::gui::handle_key(&mut gui, KeyEvent::new(code, modifiers));
        draw(&mut gui);
        let _ = stage.pass(&gui, Vec::new());
        let out = stage.pass(&gui, Vec::new());
        let row = gui.actions.laid.as_ref().and_then(|laid| laid.geom.field).expect("the field's row");
        let foot = out.name_caret.expect("the field's caret");
        assert!(row.x_range().contains(foot.x) && row.y_range().contains(foot.y), "{code:?}: the caret in the field: {foot:?} in {row:?}");
        feet.push(foot.x);
    }
    assert!(feet[0] < feet[2] && feet[2] < feet[1], "Home, then a word back from End, then End: {feet:?}");

    let gui = naming_gui("Fresh");
    let ctx = crate::gui::tests::quiet_ctx(&gui);
    let mut face = crate::gui::GuiFace { gui, ctx };
    face.ctx.gate = true;
    let mut terminal = Terminal::new(crate::gui::tests::IoTest(TestBackend::new(100, 30))).unwrap();
    // A turn of the window's loop: the gated frame half, and where it draws,
    // the chrome's pass: what egui drew, and the field's caret's foot.
    let mut turn = |face: &mut crate::gui::GuiFace| {
        let before = face.ctx.drawn;
        crate::gui::frame(&mut terminal, &mut face.gui, &mut face.ctx, &mut Quiet).unwrap();
        (face.ctx.drawn > before).then(|| {
            let (out, full) = stage.shot(&face.gui, Vec::new(), false);
            let foot = out.name_caret.expect("the field's caret");
            note_pass(&mut face.gui, stage.cells, out);
            (full, foot)
        })
    };
    // Where egui drew `words`, and its underlined runs.
    let drawn = |full: &egui::FullOutput, words: &str| -> Option<(egui::Rect, Vec<String>)> {
        full.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == words => {
                let job = &text.galley.job;
                let under = job.sections.iter().filter(|s| s.format.underline.width > 0.0);
                let underlined = under.map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect();
                Some((egui::Rect::from_min_size(text.pos, text.galley.size()), underlined))
            }
            _ => None,
        })
    };

    let (mut full, mut foot) = turn(&mut face).expect("the first pass draws");
    for _ in 0..8 {
        let Some(again) = turn(&mut face) else { break };
        (full, foot) = again;
    }
    assert!(turn(&mut face).is_none(), "nothing new: the pass skips its draw");
    assert!(drawn(&full, "Fresh").is_some(), "the field shows what was typed");
    let typed = face.caret_at().expect("the field holds the keys");
    assert_eq!(typed, cell(foot), "noted under the caret's foot");

    face.set_composition("\u{306a}\u{306b}");
    let (full, composing) = turn(&mut face).expect("a composition: the loop's next pass draws");
    let (words, underlined) = drawn(&full, "Fresh\u{306a}\u{306b}").expect("the composition drawn in the field");
    assert_eq!(underlined, ["\u{306a}\u{306b}"], "underlined after what was typed");
    assert!(composing.x > foot.x && composing.x >= words.max.x - 1.0, "the caret after it: {foot:?} then {composing:?}, the words to {}", words.max.x);
    let floated = face.caret_at().expect("still the field's");
    assert!(floated == cell(composing) && floated.x > typed.x, "the input method's cell past the composition: {typed:?} then {floated:?}");

    face.set_composition("");
    let (full, gone) = turn(&mut face).expect("the composition gone: the loop's next pass draws");
    assert!(drawn(&full, "Fresh").is_some() && gone == foot, "the field as it was: {gone:?}");
    assert_eq!(face.caret_at(), Some(typed), "and the input method's cell");

    // Create adds the song to the name typed.
    let gui = &mut face.gui;
    let out = stage.pass(gui, Vec::new());
    let create = out.spots.iter().find(|(_, act)| *act == Act::PickCreate).expect("Create's spot").0;
    let at = create.center();
    let (presses, ..) = stage.press(gui, at, left);
    assert_eq!(presses, [(at, Some(Act::PickCreate))], "Create's press");
    let added = gui.pending.iter().any(|effect| matches!(effect, Effect::Api(ApiCmd::AddToPlaylist { playlist, .. }) if playlist == "Fresh"));
    assert!(added && gui.actions.sheet.is_none(), "added to Fresh, the sheet closed");
}

/// The New playlist field's caret is where the window floats the input
/// method's words, and nobody's while the quit's gate holds the keys. The
/// sheet's slot notes it in the cells' order, where their field would:
/// before any pass in the cell where the field's words start, and after one
/// in the cell the last pass drew it in. After a pass the cell under the
/// caret's foot is noted, past the letters typed, where nothing drawn
/// after the slot touched the caret. Under the quit's gate over the form it
/// is nobody's, before the pass and after it, though egui still draws the
/// field. With Files' open filter under the sheet it is the name field's
/// alone: the filter's caret is never noted under the sheet, with or
/// without the form. With the form gone there is none, and the slot notes
/// none. Noted after the pass alone, the caret would turn the input method
/// back on under the gate and let a paste into a field without the keys.
#[test]
fn the_name_fields_caret_is_noted_where_the_cells_note_it_and_refined_after_the_pass() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let slot = |gui: &Gui| gui.actions.laid.as_ref().and_then(|laid| laid.caret);
    let cell = |foot: egui::Pos2| crate::gui::window::panel::caret_cell(foot, stage.cells.points, stage.cells.grid);
    let mut gui = naming_gui("");
    draw(&mut gui);
    let field = gui.actions.laid.as_ref().and_then(|laid| laid.geom.field).expect("the field's row");
    let start = stage.cells.under(egui::pos2(field.min.x + 10.0, field.center().y));
    assert_eq!(start, Position { x: 28, y: 15 }, "where the field's words start at 100×30");
    assert_eq!(slot(&gui), Some((start, gui.ui.caret_seq())), "the slot's note, where the field's words start");
    assert_eq!(gui.ui.caret_at(), Some(start), "noted on the surface");

    for c in "Fresh mix".chars() {
        crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    draw(&mut gui);
    let out = stage.pass(&gui, Vec::new());
    let foot = out.name_caret.expect("the field's caret");
    assert!(foot.x > field.min.x + 10.0 + 40.0 && cell(foot).x > start.x, "after the letters: {foot:?}");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!((gui.ui.caret_at(), gui.actions.caret), (Some(cell(foot)), Some(cell(foot))), "the cell under its foot");
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(cell(foot)), "the next frame's slot notes where the last pass drew it");

    gui.device.quit_gate = true;
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), None, "the quit's gate holds the keys");
    let out = stage.pass(&gui, Vec::new());
    assert!(out.name_caret.is_some(), "the field still drawn under it");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!(gui.ui.caret_at(), None, "and the pass notes nothing under it");
    gui.device.quit_gate = false;

    crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    draw(&mut gui);
    assert!(gui.actions.picker.as_ref().is_some_and(|picker| picker.naming.is_none()), "Esc: back to the names");
    assert_eq!((slot(&gui), gui.actions.caret, gui.ui.caret_at()), (None, None, None), "the form gone");
    assert_eq!(stage.pass(&gui, Vec::new()).name_caret, None, "and no caret drawn");

    // Files' open filter under the sheet: never its caret.
    let mut gui = frame_gui(3);
    gui.app.files.apply_filter("night drive".into());
    gui.app.filtering = true;
    draw(&mut gui);
    let out = stage.pass(&gui, Vec::new());
    note_pass(&mut gui, stage.cells, out);
    let filter = gui.ui.caret_at().expect("the open filter holds the keys");
    gui.act(Act::More(Tab::Files, 0));
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), None, "the sheet holds the keys");
    let out = stage.pass(&gui, Vec::new());
    assert!(out.caret.is_some() && out.name_caret.is_none(), "the filter still drawn under it, no name field");
    note_pass(&mut gui, stage.cells, out);
    assert_eq!(gui.ui.caret_at(), None, "and the pass notes neither");
    gui.act(Act::SheetVerb(crate::gui::actions::SheetAction::AddPlaylist));
    gui.app.playlist_names = crate::tui::app::PlaylistNames::Listed(vec!["Mix".into()]);
    gui.act(Act::PickNew);
    draw(&mut gui);
    assert_eq!(gui.ui.caret_at(), Some(start), "the name field's, noted by the slot");
    let out = stage.pass(&gui, Vec::new());
    let (filter_foot, foot) = (out.caret.expect("the filter drawn"), out.name_caret.expect("the field drawn"));
    note_pass(&mut gui, stage.cells, out);
    assert_eq!(gui.ui.caret_at(), Some(cell(foot)), "the name field's, refined after the pass");
    assert!(cell(filter_foot) != cell(foot) && gui.middle.caret == Some(filter), "never the filter's: {filter:?}");
}

/// A queue item's sheet with Song Info over it, the server's full block
/// landed with every one of its nineteen facts.
fn every_fact_gui() -> Gui {
    use crate::gui::actions::SheetAction;
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    gui.act(Act::SheetVerb(SheetAction::Info));
    let filepath = gui.actions.sheet.as_ref().expect("the sheet").track.filepath.clone();
    let metadata = TrackMetadata {
        title: Some("Mysterons".into()),
        artist: Some("Portishead".into()),
        album: Some("Dummy".into()),
        year: Some(1994),
        track: Some(1),
        track_total: Some(11),
        disk: Some(1),
        disc_total: Some(2),
        duration: Some(306.0),
        bpm: Some(70),
        musical_key: Some("8A".into()),
        genres: vec!["Trip hop".into()],
        format: Some("flac".into()),
        bitrate: Some(912_000),
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        file_size: Some(31_234_567),
        play_count: Some(42),
        rating: Some(9),
        ..TrackMetadata::default()
    };
    gui.app.track_info = Some(Track { filepath, metadata });
    gui
}

/// Song Info's facts scroll by the model in egui too (Q-S3-7 c). At the
/// floor, where fourteen of the full block's nineteen fit, the slot windows
/// them on its view and hands PgUp and PgDn its count; a press on the
/// thumb's track beside the thumb brings the view there, through the pass
/// and the frame's duties; the thumb taken and moved two rows gives two
/// plain acts, one a row, the view following; the wheel moves it a fact.
/// As the facts scroll no value moves sideways: every value on view stands
/// from one place at the top of the facts and at their foot. A thumb that
/// cannot be dragged, or values that move, fail here.
#[test]
fn song_info_scrolls_in_egui_by_the_model() {
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::sized(100, 24, 1.0);
    let left = egui::PointerButton::Primary;
    let mut gui = every_fact_gui();
    draw_at(&mut gui, 100, 24);
    let laid = gui.actions.laid.as_ref().expect("the sheet's slot");
    assert_eq!((laid.info, gui.actions.info_fit), (Some((0, 14)), 14), "fourteen of nineteen on view, PgUp and PgDn's step");
    let window = laid.geom.layer.expect("Song Info's window");
    assert_eq!(window.frame, egui::Rect::from_min_max(egui::pos2(120.0, 22.0), egui::pos2(680.0, 362.0)), "Song Info at the floor");
    // The thumb's track in the padding at the facts' right, beside them.
    let (top, foot) = (86.0, 86.0 + 18.0 * 14.0);
    let on_track = |y: f32| egui::pos2(669.0, y);
    let first = |gui: &Gui| gui.actions.laid.as_ref().and_then(|laid| laid.info).map(|(first, _)| first);

    // A press on the track under the thumb, which stands at the top.
    let at = on_track(foot - 4.0);
    let (presses, ..) = stage.press(&mut gui, at, left);
    let jumped = match presses.as_slice() {
        [(pos, Some(Act::ScrollTo(List::Info, row)))] if *pos == at => *row,
        other => panic!("a press on the track: {other:?}"),
    };
    assert!(jumped > 0 && gui.actions.info_view.scroll == jumped, "the view brought there: {jumped}");
    assert_eq!(first(&gui), Some(jumped), "and the slot windows it there");

    // The thumb taken at the top and moved down two rows, a row at a time.
    gui.act(Act::ScrollTo(List::Info, 0));
    let grip = on_track(top + 20.0);
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip)]);
    }
    let (presses, _, plain) = stage.turn(&mut gui, vec![button(grip, left, true)]);
    assert_eq!((presses.as_slice(), plain.as_slice()), ([(grip, None)].as_slice(), [].as_slice()), "a press on the thumb takes hold of it");
    let travel = {
        let thumb = (foot - top) * 14.0 / 19.0;
        (foot - top) - thumb
    };
    let row = travel / 5.0;
    let mut plains = Vec::new();
    for k in 1..=2 {
        let (_, _, plain) = stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip + egui::vec2(0.0, row * k as f32 + 1.0))]);
        plains.extend(plain);
        assert_eq!(gui.actions.info_view.scroll, k, "row {k}: the view follows");
    }
    assert_eq!(plains, [Act::ScrollTo(List::Info, 1), Act::ScrollTo(List::Info, 2)], "two rows, two plain acts");
    stage.turn(&mut gui, vec![button(grip + egui::vec2(0.0, 2.0 * row + 1.0), left, false)]);

    // The wheel, a fact.
    gui.wheel(Position { x: 50, y: 12 }, 1);
    draw_at(&mut gui, 100, 24);
    assert_eq!(first(&gui), Some(3), "the wheel");

    // No value moves sideways as the facts scroll.
    let values = |gui: &mut Gui, scroll: usize| -> Vec<f32> {
        gui.act(Act::ScrollTo(List::Info, scroll));
        draw_at(gui, 100, 24);
        let _ = stage.pass(gui, Vec::new());
        let (_, full) = stage.shot(gui, Vec::new(), false);
        let Some(crate::gui::actions::SheetView { layer: crate::gui::actions::Layer::Info(info), .. }) = crate::gui::actions::view(gui) else {
            panic!("Song Info's view")
        };
        let on_view: Vec<String> = info.facts[scroll..scroll + 14]
            .iter()
            .filter_map(|(_, fact)| match fact {
                crate::gui::actions::Fact::Words(words) | crate::gui::actions::Fact::Figures(words) => Some(words.clone()),
                crate::gui::actions::Fact::Path(path) => Some(path.clone()),
                crate::gui::actions::Fact::Rating(_) => None,
            })
            .collect();
        on_view
            .iter()
            .map(|words| {
                // A value's face, not the head's title's, which names the
                // song too.
                let value = |font: &egui::FontId| *font == studio::body(13.0) || *font == studio::mono(12.0);
                let drawn = full.shapes.iter().find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == words && value(&text.galley.job.sections[0].format.font_id) => {
                        Some(text.pos.x)
                    }
                    _ => None,
                });
                drawn.unwrap_or_else(|| panic!("scrolled {scroll}: {words:?} drawn"))
            })
            .collect()
    };
    let (top_xs, foot_xs) = (values(&mut gui, 0), values(&mut gui, 5));
    let x = top_xs[0];
    assert!(x > 144.0 + 104.0 - 0.01, "after the labels' column: {x}");
    assert!(top_xs.iter().chain(&foot_xs).all(|at| (at - x).abs() < 0.01), "every value from {x}: {top_xs:?}, {foot_xs:?}");
}

/// A link of Open elsewhere's answer, `kind` canonical or search.
fn web_link(k: usize, label: &str, kind: &str) -> crate::api::types::PluginLink {
    crate::api::types::PluginLink { id: format!("link-{k}"), label: label.into(), url: format!("https://links.example/{k}"), kind: kind.into() }
}

/// An answer of a canonical link and six searches: nine lines with their
/// heads, one more than a six-row sheet's list holds at 100×30.
fn seven_links() -> Vec<crate::api::types::PluginLink> {
    let searches = ["Search MusicBrainz", "Search Deezer", "Search Apple Music", "Search YouTube", "Search Bandcamp", "Search Discogs"];
    let searches = searches.iter().enumerate().map(|(k, label)| web_link(k + 1, label, "search"));
    std::iter::once(web_link(0, "MusicBrainz ISRC", "canonical")).chain(searches).collect()
}

/// A connected server's song's sheet in Discover, every part of the chrome
/// egui's, its six rows the last Open elsewhere…, whose list the pointer
/// opened (no line held) and `links` answered.
fn hanging_gui(links: Vec<crate::api::types::PluginLink>) -> Gui {
    use crate::gui::actions::SheetAction;
    use crate::gui::discover::DiscAct;
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    let mut gui = crate::gui::keep::tests::canvas_gui(&crate::gui::keep::tests::canvas_jobs());
    gui.chrome.forced = Some(FRAME);
    draw(&mut gui);
    gui.act(Act::Disc(DiscAct::More(2)));
    draw(&mut gui);
    gui.act(Act::SheetVerb(SheetAction::OpenElsewhere));
    let ask = gui.pending.iter().rev().find_map(|effect| match effect {
        Effect::Api(ApiCmd::PluginLinks { seq, generation, .. }) => Some((*seq, *generation)),
        _ => None,
    });
    let (seq, generation) = ask.unwrap_or_else(|| panic!("Open elsewhere asks: {:?}", gui.pending));
    gui.pending.clear();
    let effects = gui.app.apply_event(News::PluginLinks { seq, generation, answer: Ok(links) });
    gui.pend(effects);
    gui
}

/// Open elsewhere's list scrolls by the model in egui (D-S3-25, C4). With
/// thirty searches on a connected server's song's six-row sheet at 100×30,
/// eight of its thirty-one lines on view, the pass says where the list
/// stood, in cells, for the wheel (`links.at`), and the wheel over it moves
/// its view a line. A press on the thumb's track beside the thumb brings the
/// view there, through the pass and the frame's duties; the thumb taken and
/// moved two lines gives two plain acts, one a line, the view following.
/// Once the list folds, the pass leaves no rect for the wheel; where the
/// cells draw the list, the pass leaves theirs. A thumb that cannot be
/// dragged, or a wheel dead over the list or alive where it no longer
/// stands, fails here.
#[test]
fn the_links_list_scrolls_by_its_thumb_and_the_wheel_where_it_stands() {
    use crate::gui::discover::DiscAct;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let searches = || (0..30).map(|k| web_link(k, &format!("Search engine {k:02}"), "search")).collect::<Vec<_>>();
    let mut gui = hanging_gui(searches());
    stage.turn(&mut gui, Vec::new());
    let on_view = |gui: &Gui| gui.actions.laid.as_ref().and_then(|laid| laid.links);
    assert_eq!(on_view(&gui), Some((0, 8)), "eight of thirty-one lines on view");
    let frame = stage.pass(&gui, Vec::new()).links_at.expect("the list stands");
    assert_eq!(frame, egui::Rect::from_min_max(egui::pos2(384.0, 148.0), egui::pos2(640.0, 376.0)), "beside the sixth row, under the close");
    assert_eq!(gui.discover.links.at, Some(Rect { x: 48, y: 9, width: 32, height: 15 }), "where it stood, in cells, for the wheel");

    // The wheel over it.
    gui.wheel(Position { x: 60, y: 15 }, 1);
    assert_eq!(gui.discover.links.view.scroll, 1, "the wheel over the list moves its view");
    stage.turn(&mut gui, Vec::new());
    assert_eq!(on_view(&gui), Some((1, 8)), "and the slot windows it there");

    // A press on the track under the thumb, which stands at the top: the
    // thumb's track in the middle of its gutter, 4 in from the frame.
    gui.act(Act::Disc(DiscAct::LinksJump(0)));
    let (top, foot) = (frame.min.y + 4.0, frame.max.y - 4.0);
    let on_track = |y: f32| egui::pos2(frame.max.x - 4.0 - studio::THUMB_W / 2.0, y);
    let at = on_track(foot - 12.0);
    let (presses, ..) = stage.press(&mut gui, at, left);
    let jumped = match presses.as_slice() {
        [(pos, Some(Act::Disc(DiscAct::LinksJump(row))))] if *pos == at => *row,
        other => panic!("a press on the track: {other:?}"),
    };
    assert!(jumped > 0 && gui.discover.links.view.scroll == jumped, "the view brought there: {jumped}");
    assert_eq!(on_view(&gui), Some((jumped, 8)), "and the slot windows it there");

    // The thumb taken at the top and moved down two lines, a line at a time.
    gui.act(Act::Disc(DiscAct::LinksJump(0)));
    let grip = on_track(top + 20.0);
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip)]);
    }
    let (presses, _, plain) = stage.turn(&mut gui, vec![button(grip, left, true)]);
    assert_eq!((presses.as_slice(), plain.as_slice()), ([(grip, None)].as_slice(), [].as_slice()), "a press on the thumb takes hold of it");
    let travel = (foot - top) - (foot - top) * 8.0 / 31.0;
    let line = travel / 23.0;
    let mut plains = Vec::new();
    for k in 1..=2 {
        let (_, _, plain) = stage.turn(&mut gui, vec![egui::Event::PointerMoved(grip + egui::vec2(0.0, line * k as f32 + 1.0))]);
        plains.extend(plain);
        assert_eq!(gui.discover.links.view.scroll, k, "line {k}: the view follows");
    }
    assert_eq!(plains, [Act::Disc(DiscAct::LinksJump(1)), Act::Disc(DiscAct::LinksJump(2))], "two lines, two plain acts");
    stage.turn(&mut gui, vec![button(grip + egui::vec2(0.0, 2.0 * line + 1.0), left, false)]);

    // Folded, it stands nowhere.
    gui.act(Act::Disc(DiscAct::LinksFold));
    stage.turn(&mut gui, Vec::new());
    assert!(gui.actions.sheet.is_some(), "the sheet stays");
    assert_eq!(gui.discover.links.at, None, "folded: no rect for the wheel");

    // Where the cells draw the list, the pass leaves their rect.
    let mut gui = hanging_gui(searches());
    gui.chrome.forced = Some(LAYERS_CELLS);
    stage.turn(&mut gui, Vec::new());
    let overlays = gui.ui.overlays_since(Mark::default()).to_vec();
    let at = gui.discover.links.at.expect("the cells' list's rect, after the pass");
    assert!(overlays.contains(&at), "the cells' list's own: {at:?} in {overlays:?}");
}

/// A press off Open elsewhere's list folds it and the sheet stays, in egui
/// too (D-S3-38), through the pass and the frame's duties: on Play now
/// beside it, on the sheet's close, on the room beside the sheet and on the
/// strip, the list's catcher takes it (`LinksFold`), as the cells' catcher
/// does: the list folds, asked no more, the sheet stands, and nothing is
/// queued or asked. A press on its frame off its links, on a head, does
/// nothing; one on a link opens it, the list staying. A press beside the
/// list that played Play now, or closed the sheet, fails here.
#[test]
fn a_press_off_the_links_list_folds_it_in_egui_too() {
    use crate::gui::discover::DiscAct;
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let fold = Act::Disc(DiscAct::LinksFold);
    let mut probe = hanging_gui(seven_links());
    stage.turn(&mut probe, Vec::new());
    let geom = probe.actions.laid.as_ref().expect("the sheet's slot").geom.clone();
    let out = stage.pass(&probe, Vec::new());
    let frame = out.links_at.expect("the list stands");
    let play_now = egui::pos2(geom.rows.min.x + 20.0, geom.rows.min.y + 14.0);
    let close = geom.sheet.close_rect().center();
    assert!(!frame.contains(play_now) && !frame.contains(close), "Play now and the close beside the list {frame:?}");
    for (what, at) in [("Play now", play_now), ("the sheet's close", close), ("the room beside the sheet", stage.at(30, 2)), ("the strip", stage.at(50, 0))] {
        let mut gui = hanging_gui(seven_links());
        let queued = gui.app.queue.items.len();
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(fold.clone()))], "a press on {what}: the list's catcher");
        let sheet = gui.actions.sheet.as_ref().unwrap_or_else(|| panic!("{what}: the sheet stays"));
        assert!(!sheet.links && gui.app.keep.links.is_none(), "{what}: the list folds, asked no more");
        assert_eq!(gui.app.queue.items.len(), queued, "{what}: nothing queued");
        let asked = gui.pending.iter().any(|effect| matches!(effect, Effect::Api(ApiCmd::PluginLinks { .. })));
        assert!(!asked, "{what}: the links not asked again");
    }

    // On the list its own presses stand: a head is its frame's, a link
    // opens and keeps it.
    let mut gui = probe;
    let head = egui::pos2(frame.center().x - 20.0, frame.min.y + 2.0 + 14.0);
    let (presses, ..) = stage.press(&mut gui, head, left);
    assert_eq!(presses, [(head, None)], "a press on a head");
    assert!(gui.actions.sheet.as_ref().is_some_and(|sheet| sheet.links), "a press on a head keeps the list");
    let deezer = out.spots.iter().find(|(_, act)| *act == Act::Disc(DiscAct::LinkOpen(2))).expect("Search Deezer's line").0.center();
    let (presses, ..) = stage.press(&mut gui, deezer, left);
    assert_eq!(presses, [(deezer, Some(Act::Disc(DiscAct::LinkOpen(2))))], "a press on Search Deezer");
    assert!(gui.actions.sheet.as_ref().is_some_and(|sheet| sheet.links), "a link opened, the list stays");
}

/// The empty queue with twenty songs played last at 100×30, every part of
/// the chrome egui's, its Recently played list opened by a press on its
/// chip, the chip the pass drew.
fn recent_gui(stage: &Stage) -> (Gui, egui::Rect) {
    let mut gui = openers_gui(20);
    stage.turn(&mut gui, Vec::new());
    let chip = stage.pass(&gui, Vec::new()).recent_chip.expect("the chip");
    let _ = stage.press(&mut gui, chip.center(), egui::PointerButton::Primary);
    assert_eq!(gui.dj.recent, Some(0), "the list opens");
    (gui, chip)
}

/// A press anywhere off the Recently played list egui draws closes it,
/// through the pass and the frame's duties, as the cells' catcher does: on
/// the chip it hangs from, the strip, the room and the bar
/// (`DjRecentClose`), nothing queued. A press on its frame off its songs,
/// in the thumb's gutter, does nothing; one on a song picks it, the song's
/// place in the list, and the list closes. ↑ ↓ and the wheel step its
/// cursor, the list keeping it in sight, and the next pass fills the song
/// it stands on in the accent: at 100×30, as many of the twenty as stand
/// whole on view, the eleventh brought to the foot. A press beside the list that worked
/// what lies under it, a song that picked another, or a cursor walked out
/// of sight, fails here.
#[test]
fn a_press_off_recently_played_closes_it_and_on_a_song_picks_it() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let stage = Stage::new();
    let left = egui::PointerButton::Primary;
    let (probe, chip) = recent_gui(&stage);
    let out = stage.pass(&probe, Vec::new());
    let song = |out: &Out, index: usize| out.spots.iter().find(|(_, act)| *act == Act::DjRecentPick(index)).map(|(rect, _)| *rect);
    // As many songs as stand whole from the chip's foot over the bar.
    let floor = stage.cells.rect(Rect { x: 0, y: bar::top(stage.cells.grid, false), width: 1, height: 1 }).min.y - 4.0;
    let n = studio::hung_fits(chip.max.y, floor);
    assert!((5..20).contains(&n), "fewer than twenty songs on view, five at least: {n}");
    let frame = egui::Rect::from_min_max(egui::pos2(chip.min.x, chip.max.y), egui::pos2(792.0, chip.max.y + 28.0 * n as f32 + 4.0));
    assert!(out.spots.contains(&(frame, Act::Guard)), "{n} songs from the chip's foot: {:?}", out.spots);
    for (what, at) in [("the chip", chip.center()), ("the strip", stage.at(50, 0)), ("the room", stage.at(30, 10)), ("the bar", stage.at(50, 27))] {
        let (mut gui, _) = recent_gui(&stage);
        let (presses, ..) = stage.press(&mut gui, at, left);
        assert_eq!(presses, [(at, Some(Act::DjRecentClose))], "a press on {what}");
        assert_eq!(gui.dj.recent, None, "{what}: the list closed");
        assert!(gui.app.queue.items.is_empty(), "{what}: nothing queued");
    }

    // Its frame off its songs: the thumb's gutter.
    let (mut gui, _) = recent_gui(&stage);
    let gutter = egui::pos2(frame.max.x - 6.0, frame.min.y + 30.0);
    assert!(!song(&out, 0).is_some_and(|rect| rect.contains(gutter)), "the gutter is no song's");
    let (presses, ..) = stage.press(&mut gui, gutter, left);
    assert_eq!(presses, [(gutter, None)], "a press on its frame");
    assert_eq!(gui.dj.recent, Some(0), "the list stands");
    // A song.
    let at = song(&out, 2).expect("the third song").center();
    let (presses, ..) = stage.press(&mut gui, at, left);
    assert_eq!(presses, [(at, Some(Act::DjRecentPick(2)))], "a press on the third song");
    assert_eq!(gui.dj.recent, None, "picked: the list closed");

    // The keys and the wheel walk the cursor.
    let (mut gui, _) = recent_gui(&stage);
    let filled = |gui: &Gui| {
        let (_, full) = stage.shot(gui, Vec::new(), false);
        let fills = full.shapes.iter().filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(r) if r.fill == pal.accent && frame.contains_rect(r.rect) => Some(r.rect),
            _ => None,
        });
        fills.collect::<Vec<_>>()
    };
    crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    stage.turn(&mut gui, Vec::new());
    let out = stage.pass(&gui, Vec::new());
    assert_eq!(gui.dj.recent, Some(1), "Down: the second song");
    assert_eq!(filled(&gui), [song(&out, 1).expect("the second song on view")], "the second song filled");
    gui.wheel(Position { x: 80, y: 18 }, 9);
    assert_eq!(gui.dj.recent, Some(10), "the wheel walks the cursor");
    stage.turn(&mut gui, Vec::new());
    let out = stage.pass(&gui, Vec::new());
    let on_view: Vec<usize> = (0..20).filter(|index| song(&out, *index).is_some()).collect();
    assert_eq!(on_view, (11 - n..=10).collect::<Vec<_>>(), "the eleventh song brought into sight, at the foot");
    assert_eq!(filled(&gui), [song(&out, 10).expect("the eleventh song")], "and filled");
    crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(gui.dj.recent, Some(9), "Up: back a song");
}

/// Recently played lays no scrim (Q-S3-3 b), a guard: while egui's list
/// hangs the pass paints no scrim and pushes no part of the whole window,
/// the window beneath at rest; the chip it hangs from stands lit, its words
/// in the accent's semibold, and takes no press of its own, its spot gone:
/// a press on it is the list's catcher's, which closes the list. A scrim
/// under a list that hangs, or a chip that opened it again, fails here.
#[test]
fn recently_played_lays_no_scrim_and_its_chip_stays_lit() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let stage = Stage::new();
    let (mut gui, chip) = recent_gui(&stage);
    stage.turn(&mut gui, Vec::new());
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    assert!(scrim_shapes(&full).is_empty(), "no scrim under the list");
    assert!(!out.parts.iter().any(|part| part.rect == stage.cells.points), "no part of the whole window: {:?}", out.parts);
    let words = rust_i18n::t!("gui.dj.first_recent").to_string();
    let lit = full.shapes.iter().any(|clipped| match &clipped.shape {
        egui::Shape::Text(text) => {
            let format = &text.galley.job.sections[0].format;
            text.galley.text() == words && format.font_id == studio::strong(13.0) && format.color == pal.accent
        }
        _ => false,
    });
    assert!(lit, "the chip lit: its words in the accent's semibold");
    assert!(!out.spots.iter().any(|(_, act)| *act == Act::DjRecentOpen), "the chip lists no press of its own: {:?}", out.spots);
    let at = chip.center();
    let (presses, ..) = stage.press(&mut gui, at, egui::PointerButton::Primary);
    assert_eq!(presses, [(at, Some(Act::DjRecentClose))], "a press on the chip is the list's catcher's");
    assert_eq!(gui.dj.recent, None, "which closes it");
}

// ── The modal layer in the window ───────────────────────────────────────────

/// Whether `act` is one a press on the track sheet or on a layer over it
/// works, a scroll bar's apart.
fn the_layers(act: &Act) -> bool {
    use crate::gui::discover::DiscAct;
    matches!(
        act,
        Act::SheetClose
            | Act::SheetVerb(_)
            | Act::Rate(_)
            | Act::Guard
            | Act::PickClose
            | Act::PickNew
            | Act::PickPlaylist(_)
            | Act::PickCreate
            | Act::InfoClose
            | Act::Disc(DiscAct::LinkOpen(_) | DiscAct::LinksRetry | DiscAct::LinksFold)
    )
}

/// `acts` by name, those of the sheet and its layers alone.
fn layer_acts(acts: impl IntoIterator<Item = Act>) -> BTreeSet<String> {
    acts.into_iter().filter(the_layers).map(|act| format!("{act:?}")).collect()
}

/// The track sheet and every layer over it drawn by egui offer the controls
/// the cells' offer, state by state: an own song's sheet, a queue item's
/// rated three stars, a connected server's song's, a Peer recs lead's form,
/// the picker over a sheet with three names, its New playlist form, Song
/// Info with the full block's nineteen facts, and Open elsewhere's list with
/// an answer of three links. Each is drawn by the window's loop (a turn: the
/// frame, its pass and the duties), and what the dumps say a press works on
/// the layer's controls is what the cells' registry works on theirs in the
/// same Gui drawn with the layer in cells, the scroll bars' acts apart: the
/// catcher's, the frame's guard, the close, each star by the rating it sets
/// or clears, each row's verb, the picker's names and Create, the links. A
/// control egui forgot or invented, or a star that set another value, fails
/// here.
#[test]
fn the_sheets_controls_are_the_cells_controls_state_by_state() {
    use crate::gui::actions::{self, SheetAction};
    use crate::gui::discover::DiscAct;
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    type State = fn() -> Gui;
    let states: [(&str, State); 8] = [
        ("an own song's sheet", || {
            let mut gui = frame_gui(3);
            gui.act(Act::More(Tab::Files, 1));
            gui
        }),
        ("a queue item's sheet, rated three", || {
            let mut gui = frame_gui(3);
            gui.app.queue.items[0].track.metadata.rating = Some(6);
            gui.act(Act::QueueMore(0));
            gui
        }),
        ("a connected server's song's sheet", || {
            let mut gui = crate::gui::keep::tests::canvas_gui(&crate::gui::keep::tests::canvas_jobs());
            gui.chrome.forced = Some(FRAME);
            draw(&mut gui);
            gui.act(Act::Disc(DiscAct::More(2)));
            gui
        }),
        ("a lead's form", || {
            let mut gui = crate::gui::peer_recs::kit::admin_room();
            gui.chrome.forced = Some(FRAME);
            draw(&mut gui);
            actions::open_lead(&mut gui, 0, false);
            gui
        }),
        ("the picker", || {
            let mut gui = frame_gui(3);
            gui.act(Act::QueueMore(0));
            gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
            gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into(), "Road trip".into(), "Night".into()]);
            gui
        }),
        ("the New playlist form", || naming_gui("Late")),
        ("Song Info", every_fact_gui),
        ("Open elsewhere's list", || hanging_gui(seven_links()[..3].to_vec())),
    ];
    for (what, state) in states {
        let stage = Stage::new();
        let (mut gui, mut cells) = (state(), state());
        cells.chrome.forced = Some(LAYERS_CELLS);
        for _ in 0..2 {
            stage.turn(&mut gui, Vec::new());
        }
        assert!(gui.actions.laid.is_some(), "{what}: egui's");
        let shown = layer_acts(gui.chrome.spots.iter().map(|(_, act)| act.clone()));
        draw(&mut cells);
        assert!(cells.actions.laid.is_none() && cells.actions.sheet.is_some(), "{what}: the cells'");
        let oracle = layer_acts(grid().positions().filter_map(|at| cells.ui.hit(at)));
        assert!(shown.len() >= 2, "{what}: {shown:?}");
        assert_eq!(shown, oracle, "{what}: egui's controls, then the cells'");
    }
}

/// What the sheet's keys move, as both faces read the model: the sheet's
/// cursor, whether Open elsewhere's list hangs, the link the keys hold and
/// the song's rating; the picker's cursor, and the name typed with its
/// caret; whether Song Info stands; the queue's songs; whether a modal dims
/// the window.
fn sheet_model(gui: &Gui) -> String {
    let sheet = gui.actions.sheet.as_ref().map(|sheet| (sheet.row, sheet.links, gui.app.rating_of(&sheet.track.filepath)));
    let held = gui.actions.sheet.as_ref().filter(|sheet| sheet.links).and(gui.discover.links.held);
    let named = |picker: &crate::gui::actions::Picker| picker.naming.as_ref().map(|name| (name.value().to_string(), name.cursor()));
    let picker = gui.actions.picker.as_ref().map(|picker| (picker.row, named(picker)));
    format!("{sheet:?} {held:?} {picker:?} {} {} {}", gui.actions.info, gui.app.queue.items.len(), gui.dims_the_window())
}

/// The boxes the next pass rings in the accent, as the keyboard's cursor
/// is ringed.
fn layer_rings(stage: &Stage, gui: &Gui) -> Vec<egui::Rect> {
    let ring = egui::Stroke::new(1.0, Pal::now().accent);
    let (_, full) = stage.shot(gui, Vec::new(), false);
    let ringed = |clipped: &egui::epaint::ClippedShape| match &clipped.shape {
        egui::Shape::Rect(rect) if rect.stroke == ring => Some(rect.rect),
        _ => None,
    };
    full.shapes.iter().filter_map(ringed).collect()
}

/// Open elsewhere's answer to the last ask, `links`, landed.
fn answer_links(gui: &mut Gui, links: Vec<crate::api::types::PluginLink>) {
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    let ask = gui.pending.iter().rev().find_map(|effect| match effect {
        Effect::Api(ApiCmd::PluginLinks { seq, generation, .. }) => Some((*seq, *generation)),
        _ => None,
    });
    let (seq, generation) = ask.unwrap_or_else(|| panic!("Open elsewhere asks: {:?}", gui.pending));
    gui.pending.clear();
    let effects = gui.app.apply_event(News::PluginLinks { seq, generation, answer: Ok(links) });
    gui.pend(effects);
}

/// The sheet's keys drive the model the face draws, as they drive the
/// cells': through the window's loop, a turn after each key, the sheet in
/// egui and the same Gui with the sheet in cells stand alike after each of
/// ↓ ↑ (the cursor), → ← and the digits (the stars), Enter on Add to
/// playlist (the picker), the picker's ↓ ↑ and Enter on New playlist, the
/// field's letters, Home and End, Esc back to the names and Esc again, Enter
/// on Song Info and Esc out of it, and Esc closing the sheet; on a connected
/// server's song ↓ to Open elsewhere…, → hanging its list, ↓ walking its
/// links, ← folding it and `c` giving way to Keep a copy. After each the
/// face rings the row the model's cursor is on, the sheet's and the
/// picker's. At the floor, where Song Info shows fewer facts than the full
/// block's nineteen, ↓, End, Home and PgDn scroll them in either face by
/// its own window, which the face draws. Guards a key that reached egui, a
/// stale cursor, and a face that drew another row than the model's.
#[test]
fn the_sheets_keys_drive_the_model_the_face_draws() {
    use crate::gui::discover::DiscAct;
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    let key = |gui: &mut Gui, code: KeyCode| {
        crate::gui::handle_key(gui, KeyEvent::new(code, KeyModifiers::NONE));
        if gui.actions.picker.is_some() && gui.app.playlist_names.listed().is_none() {
            gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into(), "Road trip".into()]);
        }
    };
    let (stage, beside) = (Stage::new(), Stage::new());
    let (mut gui, mut cells) = (frame_gui(3), frame_gui(3));
    cells.chrome.forced = Some(LAYERS_CELLS);
    for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
        gui.act(Act::QueueMore(0));
        stage.turn(gui, Vec::new());
    }
    use KeyCode::{Char, Down, End, Enter, Esc, Home, Left, Right, Up};
    let script: [(KeyCode, &str); 29] = [
        (Down, "down"),
        (Down, "down again"),
        (Up, "up"),
        (Right, "a star"),
        (Right, "another"),
        (Left, "a star back"),
        (Char('4'), "four stars"),
        (Char('0'), "none"),
        (Down, "down"),
        (Down, "down to Add to playlist"),
        (Enter, "the picker"),
        (Down, "its first name"),
        (Down, "the next"),
        (Up, "back"),
        (Up, "New playlist"),
        (Enter, "the New playlist form"),
        (Char('M'), "a letter"),
        (Char('i'), "a letter"),
        (Char('x'), "a letter"),
        (Home, "the caret home"),
        (End, "the caret to the end"),
        (Esc, "back to the names"),
        (Esc, "the picker closed"),
        (Down, "down to Song Info"),
        (Enter, "Song Info"),
        (Down, "a fact on, where none is past the window"),
        (Esc, "Song Info closed"),
        (Up, "up"),
        (Esc, "the sheet closed"),
    ];
    for (code, what) in script {
        for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
            key(gui, code);
            stage.turn(gui, Vec::new());
        }
        assert_eq!(sheet_model(&gui), sheet_model(&cells), "{what}: egui's model, then the cells'");
        let Some(laid) = gui.actions.laid.as_ref() else {
            assert!(gui.actions.sheet.is_none(), "{what}: a sheet egui did not lay out");
            continue;
        };
        let geom = laid.geom.clone();
        let rings = layer_rings(&stage, &gui);
        let row = |k: usize| egui::Rect::from_min_size(geom.rows.min + egui::vec2(0.0, 28.0 * (k - geom.rows_first) as f32), egui::vec2(geom.rows.width(), 28.0));
        let sheet = gui.actions.sheet.as_ref().map_or(0, |sheet| sheet.row);
        assert!(rings.contains(&row(sheet)), "{what}: the sheet's row {sheet} ringed: {rings:?}");
        if let (Some(picker), Some(window)) = (gui.actions.picker.as_ref().filter(|picker| picker.naming.is_none()), geom.layer) {
            let top = window.inner.min.y + 40.0 + 28.0 * picker.row as f32;
            let at = egui::Rect::from_min_max(egui::pos2(window.inner.min.x, top), egui::pos2(window.inner.max.x, top + 28.0));
            assert!(rings.contains(&at), "{what}: the picker's row {} ringed: {rings:?}", picker.row);
        }
    }

    // A connected server's song: Open elsewhere's list by the keys, then Keep
    // a copy by `c`.
    let connected = || {
        let mut gui = crate::gui::keep::tests::canvas_gui(&crate::gui::keep::tests::canvas_jobs());
        gui.chrome.forced = Some(FRAME);
        draw(&mut gui);
        gui.act(Act::Disc(DiscAct::More(2)));
        gui
    };
    let (mut gui, mut cells) = (connected(), connected());
    cells.chrome.forced = Some(LAYERS_CELLS);
    let script: [(KeyCode, &str); 9] = [
        (Down, "down"),
        (Down, "down"),
        (Down, "down"),
        (Down, "down"),
        (Down, "down to Open elsewhere"),
        (Right, "its list hangs"),
        (Down, "the next link"),
        (Left, "the list folds"),
        (Char('c'), "Keep a copy"),
    ];
    for (code, what) in script {
        for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
            key(gui, code);
            if code == Right {
                answer_links(gui, seven_links()[..3].to_vec());
            }
            stage.turn(gui, Vec::new());
        }
        assert_eq!(sheet_model(&gui), sheet_model(&cells), "{what}: egui's model, then the cells'");
        if code == Right {
            assert!(gui.actions.laid.as_ref().is_some_and(|laid| laid.links.is_some()), "{what}: egui hangs the list");
        }
    }
    assert!(gui.actions.sheet.is_none() && gui.dims_the_window(), "`c`: the sheet gave way to Keep a copy");

    // Song Info at the floor: its facts scroll in either face by its own
    // window, and egui draws its window.
    let (stage, beside) = (Stage::sized(100, 24, 1.0), Stage::sized(100, 24, 1.0));
    let (mut gui, mut cells) = (every_fact_gui(), every_fact_gui());
    cells.chrome.forced = Some(LAYERS_CELLS);
    for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
        stage.turn(gui, Vec::new());
    }
    type Check = fn(usize, usize) -> bool;
    let script: [(KeyCode, &str, Check); 4] = [
        (Down, "down: a fact on", |first, _| first == 1),
        (End, "End: the last fact on view", |first, fit| first + fit == 19),
        (Home, "Home: the first", |first, _| first == 0),
        (KeyCode::PageDown, "PgDn: a window on, at most to the last", |first, fit| first == fit.min(19 - fit)),
    ];
    for (code, what, check) in script {
        for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
            key(gui, code);
            stage.turn(gui, Vec::new());
            let (first, fit) = (gui.actions.info_view.scroll, gui.actions.info_fit);
            assert!(fit < 19 && check(first, fit), "{what}: {first} of {fit}, layers {}", gui.faces.layers);
        }
        assert_eq!(gui.actions.laid.as_ref().and_then(|laid| laid.info), Some((gui.actions.info_view.scroll, gui.actions.info_fit)), "{what}: egui draws its window");
    }
    for (gui, stage) in [(&mut gui, &stage), (&mut cells, &beside)] {
        key(gui, Esc);
        stage.turn(gui, Vec::new());
        assert!(!gui.actions.info && gui.actions.sheet.is_some(), "Esc closes Song Info, layers {}", gui.faces.layers);
    }
}

/// The track sheet opens over Now Playing and over Admin as egui's, on the
/// scrim (Q-S3-4 a, D-S3-34). On Now Playing, by `m`: the sheet's slot
/// laid it out, the layer holds the whole
/// grid as a popup holds it, and the pass paints the scrim over the whole
/// window and the sheet's window; the screen's cells beneath draw as with
/// the pointer elsewhere, the transport's play under it lit by nothing. On
/// Admin, from the bar's card's right press with a room up: the same, the
/// router's popup claim telling the page the pointer went (the proxy for
/// `PointerGone`, which only a real window's pass sends), and no overlay of
/// the cells' after the modal layers' mark, so the page stays drawn under
/// the scrim (`covers`' Board stands it down under an overlay alone). With
/// one of Admin's own page modals up (the Users room's add form) the card's
/// right press opens nothing: the room's modal has every press under the top
/// bar, so two scrims never lie over Admin. A page blanked under the sheet,
/// a second look off the Library, or a sheet over a page modal, fails here.
#[test]
fn the_sheet_opens_over_now_playing_and_admin_under_the_scrim() {
    use crate::admin::RoomId;
    use crate::gui::admin::{AdmAct, Hall};
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let playing = |gui: &mut Gui| {
        let metadata = TrackMetadata { title: Some("Glass Hours".into()), duration: Some(232.0), ..TrackMetadata::default() };
        gui.app.now_playing = Some(Track { filepath: "music/glass.flac".into(), metadata });
    };
    // A right press through the GUI's own loop, as the grid hears it.
    let right_press = |gui: &mut Gui, at: Position| {
        let event = MouseEvent { kind: MouseEventKind::Down(MouseButton::Right), column: at.x, row: at.y, modifiers: KeyModifiers::NONE };
        let mut ctx = crate::gui::tests::quiet_ctx(gui);
        crate::gui::input(gui, &mut ctx, TermEvent::Mouse(event));
    };
    // The sheet stands as egui's: laid out by its slot, the layer holding
    // the grid as a popup does, nothing of the cells' after the layers' mark,
    // and the pass painting the scrim and the sheet's window.
    let egui_sheet = |gui: &mut Gui, what: &str| {
        stage.turn(gui, Vec::new());
        let laid = gui.actions.laid.as_ref().unwrap_or_else(|| panic!("{what}: the sheet's slot laid it out"));
        let part = laid.geom.sheet.part(stage.cells.points);
        assert_eq!(live(gui, grid()).layer, [grid()], "{what}: the layer holds the grid");
        assert!(gui.chrome.claims.popup, "{what}: the page is told the pointer went");
        let layers = gui.chrome.layers.expect("the modal layers' mark");
        assert!(gui.ui.overlays_since(layers).is_empty(), "{what}: no overlay of the cells' over the screen");
        let out = stage.pass(gui, Vec::new());
        let rects: Vec<egui::Rect> = out.parts.iter().map(|part| part.rect).collect();
        assert!(rects.contains(&stage.cells.points) && rects.contains(&part), "{what}: the scrim's part and the sheet's: {rects:?}");
    };
    let card = Position { x: grid().width - 20, y: bar::top(grid(), false) + 1 };

    // Now Playing: the transport's play lights with nothing up, and under
    // the sheet it draws as with the pointer elsewhere.
    let mut gui = frame_gui(3);
    playing(&mut gui);
    gui.act(Act::Screen(Screen::NowPlaying));
    draw(&mut gui);
    let top = bar::top(grid(), false);
    let found = gui.ui.clicks_since(Mark::default()).iter().find(|(rect, act)| *act == Act::PlayPause && rect.y < top).map(|(rect, _)| *rect);
    let play = found.expect("Now Playing's own play");
    let at = Position { x: play.x + play.width / 2, y: play.y };
    // The screen's cells under the strip and over the bar, words and looks.
    let screen = |gui: &mut Gui, pointer: Option<Position>| {
        gui.ui.pointer = pointer;
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| render(frame, gui)).unwrap();
        let buffer = terminal.backend().buffer();
        (1..top).flat_map(|y| (0..100).map(move |x| (x, y))).map(|at| buffer[at].clone()).collect::<Vec<_>>()
    };
    let away = Some(Position { x: 2, y: top - 2 });
    let rest = screen(&mut gui, away);
    assert!(screen(&mut gui, away) == rest, "drawn alike at rest");
    assert!(screen(&mut gui, Some(at)) != rest, "with nothing up play lights under the pointer");
    crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
    assert!(gui.actions.sheet.is_some(), "`m` opens the sheet on Now Playing");
    let rest = screen(&mut gui, away);
    assert!(screen(&mut gui, Some(at)) == rest, "under the sheet Now Playing lights nothing");
    egui_sheet(&mut gui, "on Now Playing");

    // Admin, a room up: the card's right press opens egui's sheet over it.
    let mut gui = frame_gui(3);
    playing(&mut gui);
    gui.act(Act::Screen(Screen::Admin));
    assert_eq!(gui.screen, Screen::Admin);
    gui.act(Act::Adm(AdmAct::Open(Hall::Room(RoomId::Users))));
    draw(&mut gui);
    right_press(&mut gui, card);
    assert!(gui.actions.sheet.is_some(), "the card's right press opens the sheet over Admin");
    egui_sheet(&mut gui, "over Admin");
    gui.act(Act::SheetClose);
    draw(&mut gui);

    // The Users room's add form up: the card's right press opens nothing.
    crate::gui::handle_key(&mut gui, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    draw(&mut gui);
    let modal = |gui: &Gui| gui.admin.room.as_ref().is_some_and(|room| room.modal_up());
    assert!(modal(&gui), "the add form is up");
    right_press(&mut gui, card);
    assert!(gui.actions.sheet.is_none() && modal(&gui), "under Admin's own modal the card's right press opens no sheet");
}

/// The sheet opened by a right press under a still pointer lights the row
/// that comes up under it without a move of the hand: the pass its area
/// appears in, which egui lays out unseen, owes the next at once (the
/// panel repaints where an area appears), as does the pass the row first
/// stands in, which egui lights only from the pass after (a wake of none);
/// then the row is raised, with the hand. At rest after that it asks for no
/// pass, nor does egui. On the close the tooltip's dwell asks for the pass
/// it ends in, which hangs the tooltip as a part of its own. A sheet whose
/// rows stayed dim until the hand moved, or one that asked for a pass at
/// rest and drew the player a hundred times a second, fails here.
#[test]
fn the_sheet_lights_at_once_under_a_still_pointer_and_asks_no_pass_at_rest() {
    let _en = crate::setup::tests::in_locale("en");
    let pal = Pal::now();
    let (stage, mut gui) = (Stage::new(), frame_gui(9));
    let right = egui::PointerButton::Secondary;
    // Item 3's words, where Play now comes to stand as its sheet opens.
    let at = egui::pos2(630.0, 56.0 + 48.0 * 3.0 + 30.0);
    gui.ui.pointer = Some(stage.cells.under(at));
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
    }
    let (_, contexts, _) = stage.turn(&mut gui, vec![button(at, right, true)]);
    assert_eq!(contexts, [(at, Some(Act::QueueMore(3)))], "the item's right press");
    assert!(gui.actions.sheet.is_some(), "its sheet opens");
    let hand = |full: &egui::FullOutput| full.platform_output.cursor_icon == egui::CursorIcon::PointingHand;
    // The release comes with the first pass of the sheet.
    let mut events = vec![button(at, right, false)];
    let mut lit = None;
    for k in 0..3 {
        let before = visible_in(&stage);
        draw(&mut gui);
        let (out, full) = stage.shot(&gui, std::mem::take(&mut events), false);
        let rows = gui.actions.laid.as_ref().expect("the sheet's slot").geom.rows;
        let row = egui::Rect::from_min_size(rows.min, egui::vec2(rows.width(), 28.0));
        assert!(row.contains(at), "Play now under the pointer: {row:?}");
        let raised = full.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Rect(r) if r.fill == pal.raised && r.rect == row));
        if raised && hand(&full) {
            lit = Some((k, out.wake, full));
            break;
        }
        let appeared = visible_in(&stage).iter().any(|layer| !before.contains(layer));
        assert!(appeared || out.wake == Some(Duration::ZERO), "pass {k}: unlit, and the next owed at once: {:?}, appeared {appeared}", out.wake);
    }
    let (k, wake, _) = lit.expect("the row lit, with the hand, with no move");
    assert!(k > 0 && wake.is_none(), "lit on a pass after the first, owing nothing more: {k}, {wake:?}");
    let (out, full) = stage.shot(&gui, Vec::new(), false);
    assert_eq!(out.wake, None, "at rest");
    assert_eq!(full.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX, "nor does egui ask for a pass");

    // The close: its tooltip's dwell.
    let close = gui.actions.laid.as_ref().expect("the sheet's slot").geom.sheet.close_rect().center();
    let settle = |gui: &Gui| {
        let _ = stage.pass(gui, vec![egui::Event::PointerMoved(close)]);
        let _ = stage.pass(gui, Vec::new());
        stage.shot(gui, Vec::new(), false)
    };
    let dwell = crate::kit::TIP_DELAY;
    let (out, _) = settle(&gui);
    let parts = out.parts.len();
    assert!(out.wake.is_some_and(|wake| wake > Duration::ZERO && wake <= dwell), "on the close: {:?}", out.wake);
    stage.clock.set(stage.clock.get() + dwell.as_secs_f64());
    let (out, _) = stage.shot(&gui, Vec::new(), false);
    assert_eq!((out.parts.len(), out.wake), (parts + 1, None), "its tooltip, a part of its own");
    assert!(out.parts.last().is_some_and(|part| part.holes.is_empty()), "with nothing cut out of it");

    // Recently played, opened at the floor by a press on its chip, rises
    // over the chip: the song that comes up under the still pointer lights
    // the same way.
    let left = egui::PointerButton::Primary;
    let stage = Stage::sized(100, 24, 1.0);
    let mut gui = openers_gui(20);
    stage.turn(&mut gui, Vec::new());
    let at = stage.pass(&gui, Vec::new()).recent_chip.expect("the chip").center();
    for _ in 0..2 {
        stage.turn(&mut gui, vec![egui::Event::PointerMoved(at)]);
    }
    stage.turn(&mut gui, vec![button(at, left, true)]);
    assert_eq!(gui.dj.recent, Some(0), "the list opens");
    let mut events = vec![button(at, left, false)];
    let mut lit = None;
    for k in 0..3 {
        let before = visible_in(&stage);
        draw_at(&mut gui, 100, 24);
        let (out, full) = stage.shot(&gui, std::mem::take(&mut events), false);
        let on = out.spots.iter().find(|(rect, act)| matches!(act, Act::DjRecentPick(_)) && rect.contains(at)).map(|(rect, _)| *rect);
        let raised = on.is_some_and(|song| full.shapes.iter().any(|clipped| matches!(&clipped.shape, egui::Shape::Rect(r) if r.fill == pal.raised && r.rect == song)));
        if raised && hand(&full) {
            lit = Some((k, out.wake));
            break;
        }
        let appeared = visible_in(&stage).iter().any(|layer| !before.contains(layer));
        assert!(appeared || out.wake == Some(Duration::ZERO), "Recently played, pass {k}: unlit, and the next owed at once: {:?}", out.wake);
    }
    let (k, wake) = lit.expect("the song under the pointer lit, with the hand, with no move");
    assert!(k > 0 && wake.is_none(), "Recently played: lit on a pass after the first, owing nothing more: {k}, {wake:?}");
}

/// The egui sheet asks for the cover its head names (D-S3-16): Files' song
/// with a cover nothing else on screen asked for, its sheet opened where
/// egui draws it, leaves one ask for that cover, the small copy, as Keep a
/// copy's subject asks for its own, and the next frame asks no more; where
/// the cells draw the sheet, whose head draws no cover in the window,
/// nothing is asked. A head that kept an empty hairline box for good, where
/// the server had the cover, fails here.
#[test]
fn the_egui_sheet_asks_for_the_cover_its_head_names() {
    use crate::tui::app::Effect;
    use crate::tui::worker::ApiCmd;
    let _en = crate::setup::tests::in_locale("en");
    let asks = |gui: &Gui| -> Vec<bool> {
        let asked = gui.pending.iter().filter_map(|effect| match effect {
            Effect::Api(ApiCmd::AlbumArt { file, small, .. }) if file == "night-drive.jpeg" => Some(*small),
            _ => None,
        });
        asked.collect()
    };
    for (faces, asked) in [(FRAME, vec![true]), (LAYERS_CELLS, vec![])] {
        let what = if faces.layers { "egui" } else { "the cells" };
        let mut gui = frame_gui(0);
        gui.chrome.forced = Some(faces);
        if let Some(Entry::Track { track, .. }) = gui.app.files.entries.get_mut(1) {
            track.metadata.album_art = Some("night-drive.jpeg".into());
        }
        draw(&mut gui);
        gui.pending.clear();
        gui.act(Act::More(Tab::Files, 1));
        assert!(gui.actions.sheet.is_some(), "{what}: Night Drive's sheet");
        draw(&mut gui);
        assert_eq!(asks(&gui), asked, "{what}: the cover asked for as the sheet opens");
        draw(&mut gui);
        assert_eq!(asks(&gui), asked, "{what}: and no more");
    }
}

/// The layers egui shows after `stage`'s last pass.
fn visible_in(stage: &Stage) -> Vec<egui::LayerId> {
    stage.ctx.memory(|memory| memory.areas().visible_layer_ids().into_iter().collect())
}

/// The script's dumps name the sheet's controls by what a press there
/// works: off the window, on the strip, the room, the queue and the bar,
/// the catcher's close; on its frame off its controls, the guard; its close
/// on its cells; each row its verb, a cell two rows share going by the
/// lower, which is listed after; each star the rating it sets. With the
/// picker over it, the picker's: its catcher's close on the sheet's rows and
/// on the sheet's close beside it, its guard, New playlist and a name. Read
/// otherwise, the tour would take a press meant to close the picker for one
/// that plays.
#[test]
fn hit_debug_names_the_sheets_controls() {
    use crate::gui::actions::SheetAction;
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let mut gui = frame_gui(3);
    gui.act(Act::QueueMore(0));
    for _ in 0..2 {
        stage.turn(&mut gui, Vec::new());
    }
    let named = |gui: &Gui, at: egui::Pos2| hit_debug(gui, stage.cells.under(at));
    let geom = gui.actions.laid.as_ref().expect("the sheet's slot").geom.clone();
    for (x, y, what) in [(5, 0, "the strip"), (30, 2, "the room"), (90, 10, "the queue"), (50, 27, "the bar")] {
        assert_eq!(hit_debug(&gui, Position { x, y }), Some(Some(Act::SheetClose)), "{what}: the catcher's");
    }
    let gap = egui::pos2(geom.badges.max.x - 20.0, geom.badges.center().y);
    assert_eq!(named(&gui, gap), Some(Some(Act::Guard)), "the badge row's gap: the frame's");
    assert_eq!(named(&gui, geom.sheet.close_rect().center()), Some(Some(Act::SheetClose)), "the close");
    let view = crate::gui::actions::view(&gui).expect("the sheet's view");
    for (k, row) in view.rows.iter().enumerate() {
        let at = egui::pos2(geom.rows.center().x, geom.rows.min.y + 28.0 * (k - geom.rows_first) as f32 + 1.0);
        assert_eq!(named(&gui, at), Some(Some(Act::SheetVerb(row.action))), "row {k}, {:?}", row.words);
    }
    for k in 0..5_u32 {
        let at = egui::pos2(geom.badges.min.x + 11.0 * k as f32 + 1.0, geom.badges.center().y);
        assert_eq!(named(&gui, at), Some(Some(Act::Rate(2 * (k + 1)))), "star {k}");
    }

    gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
    gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into()]);
    for _ in 0..2 {
        stage.turn(&mut gui, Vec::new());
    }
    let window = gui.actions.laid.as_ref().and_then(|laid| laid.geom.layer).expect("the picker's window");
    let beside = egui::pos2(geom.rows.min.x + 6.0, geom.rows.max.y - 6.0);
    assert!(!window.frame.contains(beside), "the sheet's last row beside the picker");
    assert_eq!(named(&gui, beside), Some(Some(Act::PickClose)), "the sheet's row, beside it: the picker's catcher");
    assert_eq!(named(&gui, geom.sheet.close_rect().center()), Some(Some(Act::PickClose)), "the sheet's close, beside it");
    assert_eq!(named(&gui, egui::pos2(window.inner.min.x + 200.0, window.inner.min.y + 10.0)), Some(Some(Act::Guard)), "its title: its frame's");
    let top = window.inner.min.y + 40.0;
    assert_eq!(named(&gui, egui::pos2(window.inner.center().x, top + 1.0)), Some(Some(Act::PickNew)), "New playlist");
    assert_eq!(named(&gui, egui::pos2(window.inner.center().x, top + 29.0)), Some(Some(Act::PickPlaylist("Mix".into()))), "a name");
}

/// Without a panel, as `MSTREAM_WINDOW_CELLS=1` leaves the window, the
/// sheet and its layers and the empty queue's Recently played list are the
/// cells' as a terminal draws them (a guard): no slot of the chrome's, no
/// layer laid out, nothing the chrome claims; the sheet's backdrop, its
/// rows and its stars registered by the cells, the picker's New playlist
/// and names, Song Info's backdrop, Open elsewhere's list with its rect for
/// the wheel and its links, Recently played's catcher and songs. An egui
/// layer there would leave the window blank under no pass.
#[test]
fn the_window_keeps_the_terminals_sheet_and_lists_without_the_panel() {
    use crate::gui::actions::SheetAction;
    use crate::gui::discover::DiscAct;
    use crate::tui::app::PlaylistNames;
    if crate::setup::tests::in_own_process(&["en"]).is_none() {
        return;
    }
    // SAFETY: this process runs this test alone (`in_own_process`).
    unsafe { std::env::set_var("MSTREAM_WINDOW_CELLS", "1") };
    assert!(!crate::gui::window::panel::wanted(), "the variable sets the panel aside");
    unsafe { std::env::remove_var("MSTREAM_WINDOW_CELLS") };
    let cells = |mut gui: Gui| {
        gui.chrome.forced = None;
        assert_eq!(faces(&gui), Faces::default());
        gui
    };
    let acts = |gui: &Gui| -> Vec<Act> { grid().positions().filter_map(|at| gui.ui.hit(at)).collect() };
    let none_of_the_chromes = |gui: &Gui, what: &str| {
        assert!(gui.actions.laid.is_none() && gui.chrome.sheet.is_none() && gui.chrome.recent.is_none(), "{what}: no slot of the chrome's");
        assert_eq!(gui.chrome.claims, Claims::default(), "{what}: nothing claimed");
    };

    let mut gui = cells(frame_gui(3));
    gui.act(Act::QueueMore(0));
    draw(&mut gui);
    none_of_the_chromes(&gui, "the sheet");
    let all = acts(&gui);
    assert_eq!(gui.ui.hit(Position { x: 5, y: 0 }), Some(Act::SheetClose), "its backdrop");
    for act in [Act::SheetVerb(SheetAction::PlayNow), Act::SheetVerb(SheetAction::Remove), Act::Rate(10), Act::Guard] {
        assert!(all.contains(&act), "the sheet's {act:?}");
    }
    gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
    gui.app.playlist_names = PlaylistNames::Listed(vec!["Mix".into()]);
    draw(&mut gui);
    none_of_the_chromes(&gui, "the picker");
    let all = acts(&gui);
    assert!(all.contains(&Act::PickNew) && all.contains(&Act::PickPlaylist("Mix".into())), "the picker's: {all:?}");

    let mut gui = cells(every_fact_gui());
    draw(&mut gui);
    none_of_the_chromes(&gui, "Song Info");
    assert_eq!(gui.ui.hit(Position { x: 5, y: 0 }), Some(Act::InfoClose), "Song Info's backdrop");

    let mut gui = cells(hanging_gui(seven_links()[..3].to_vec()));
    draw(&mut gui);
    none_of_the_chromes(&gui, "Open elsewhere's list");
    let at = gui.discover.links.at.expect("the cells' list, its rect for the wheel");
    assert!(gui.ui.overlays_since(Mark::default()).contains(&at), "the cells' list's own: {at:?}");
    assert!(acts(&gui).contains(&Act::Disc(DiscAct::LinkOpen(0))), "its links");

    let mut gui = cells(openers_gui(3));
    draw(&mut gui);
    gui.act(Act::DjRecentOpen);
    draw(&mut gui);
    draw(&mut gui);
    assert!(gui.dj.recent.is_some(), "Recently played stands");
    none_of_the_chromes(&gui, "Recently played");
    let all = acts(&gui);
    assert_eq!(gui.ui.hit(Position { x: 5, y: 0 }), Some(Act::DjRecentClose), "its catcher");
    assert!(all.contains(&Act::DjRecentPick(0)), "its songs: {all:?}");
}

// ── The modal layer at every size and scale ─────────────────────────────────

/// The modal layer stands at the floor, wide and on odd windows at every
/// scale (§6.10): at 100×24 with key hints off and on, at 100×30 and at
/// 160×50, at 1, 1.25, 1.5, 2 and 3 pixels a point, and on windows whose
/// cells are no whole number of points, 101×26 cells over 1003×487 pixels
/// at 125 %, 100×30 over 1001×601 at 125 % and 100×24 over 1001×577 at
/// 150 %: a queue item's sheet, the picker over it with thirty names, Song
/// Info with the full block, Open elsewhere's list, Recently played, and in
/// Peer recs a queue item's sheet held under the band's row. Every
/// primitive the pass paints lands in a part, none cut round every overlay
/// instead; under the scrim, whose part is the whole window and so holds
/// every clip, the scrim's fill alone lands in that part, each window's
/// paint in a smaller one of its own, none cut round the scrim's holes in
/// place of the layer's. Each window of the layer stands where its geometry
/// on the pass's own cells puts it, its part pushed, its edges on whole
/// pixels, 16 points kept from the window's sides and foot, a held window's
/// top 4 under the band's row and a centred one's 16 from the window's top;
/// where a cell is 8 by 16 points, on §6's places (the six-row sheet 136-664
/// by 82-398 at 100×30, by 34-350 at the floor, 376-904 by 242-558 at
/// 160×50; the picker with eleven names on view, eight at the floor and
/// twenty-three wide; Song Info with all nineteen facts, fourteen at the
/// floor), within half a pixel where §6's place falls between two. And
/// nothing the scrim or a window of the layer paints, cut as the panel cuts
/// it, meets a row the scrim spares: the tips row with key hints on, Peer
/// recs' band row. Paint past its part, a window's paint clipped to the
/// whole window, a window off its pixels or a shadow on the band fails
/// here.
#[test]
fn the_modal_layer_stands_at_the_floor_wide_and_odd_windows_at_every_scale() {
    use crate::gui::actions::SheetAction;
    use crate::gui::actions::egui_view::geom;
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    // Each window, its key hints, and whether its cells are 8 by 16 points.
    let mut stages = Vec::new();
    for (w, h, hints) in [(100, 24, false), (100, 24, true), (100, 30, false), (160, 50, false)] {
        for ppp in [1.0, 1.25, 1.5, 2.0, 3.0] {
            stages.push((format!("{w}x{h}, hints {hints}, at {ppp}"), Stage::sized(w, h, ppp), hints, true));
        }
    }
    for (px, py, ppp, w, h) in [(1003.0, 487.0, 1.25, 101, 26), (1001.0, 601.0, 1.25, 100, 30), (1001.0, 577.0, 1.5, 100, 24)] {
        let stage = Stage::sized(w, h, ppp);
        let cells = Cells { points: egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(px / ppp, py / ppp)), ..stage.cells };
        stages.push((format!("{px}x{py} pixels at {ppp}, {w}x{h} cells"), Stage { cells, ..stage }, false, false));
    }
    let edges = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    type Up = fn(&Stage) -> Gui;
    let states: [(&str, Up); 6] = [
        ("a queue item's sheet", |_| {
            let mut gui = frame_gui(3);
            gui.act(Act::QueueMore(0));
            gui
        }),
        ("the picker with thirty names", |_| {
            let mut gui = frame_gui(3);
            gui.act(Act::QueueMore(0));
            gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
            gui.app.playlist_names = PlaylistNames::Listed((0..30).map(|k| format!("Mix {k:02}")).collect());
            gui
        }),
        ("Song Info", |_| every_fact_gui()),
        ("Open elsewhere's list", |_| hanging_gui(seven_links())),
        ("Recently played", |stage| recent_gui(stage).0),
        ("a queue item's sheet in Peer recs", |_| {
            let mut gui = band_gui();
            let host = crate::gui::peer_recs::kit::HOST;
            gui.app.queue.items.push(crate::gui::queue::tests::queued("music/q.mp3", "Night Drive", Some("Vela"), None, 180.0, host));
            gui.act(Act::QueueMore(0));
            gui
        }),
    ];
    for (at, stage, hints, whole) in &stages {
        let ppp = stage.cells.ppp;
        let (w, h) = (stage.cells.grid.width, stage.cells.grid.height);
        let screen = stage.cells.points;
        for (k, (state, up)) in states.iter().enumerate() {
            let what = format!("{state}, {at}");
            let mut gui = up(stage);
            gui.config.gui.key_hints = *hints;
            gui.ui.key_hints = *hints;
            for _ in 0..2 {
                stage.turn(&mut gui, Vec::new());
            }
            let (out, full) = stage.shot(&gui, Vec::new(), false);
            // The smallest part that holds a clip: the one whose holes
            // `panel::holed` cuts a primitive so clipped round.
            let smallest = |clip: egui::Rect| {
                let holding = out.parts.iter().filter(|part| part.rect.expand(0.01).contains_rect(clip));
                holding.min_by(|a, b| a.rect.area().total_cmp(&b.rect.area())).map(|part| part.rect)
            };
            // The scrim's part is the whole window and holds every clip: its
            // fill alone lands there, each window's paint in a part of its own.
            let scrimmed = out.parts.iter().any(|part| part.rect == screen);
            for clipped in full.shapes.iter().filter(|clipped| !matches!(clipped.shape, egui::Shape::Noop)) {
                let landed = smallest(clipped.clip_rect);
                assert!(landed.is_some(), "{what}: drawn in no part, clipped to {:?}: {:?}", clipped.clip_rect, clipped.shape);
                let scrim = matches!(&clipped.shape, egui::Shape::Rect(rect) if rect.fill == studio::SCRIM);
                if scrim {
                    assert_eq!(landed, Some(screen), "{what}: the scrim's fill in its part, clipped to {:?}", clipped.clip_rect);
                } else if scrimmed {
                    let shape = &clipped.shape;
                    assert_ne!(landed, Some(screen), "{what}: cut round the scrim's holes, clipped to {:?}: {shape:?}", clipped.clip_rect);
                }
            }

            // Each window where the pass's own geometry puts it.
            if let Some(laid) = gui.actions.laid.as_ref() {
                let pass = geom(stage.cells, &laid.counts);
                let parts: Vec<egui::Rect> = out.parts.iter().map(|part| part.rect).collect();
                let held = gui.peer_recs.band_row.map(|(row, _)| stage.cells.hole(row).max.y + 4.0);
                for window in [Some(pass.sheet), pass.layer].into_iter().flatten() {
                    let frame = window.frame;
                    assert!(parts.contains(&window.part(screen)), "{what}: {frame:?}'s part pushed: {parts:?}");
                    for edge in [frame.min.x, frame.min.y, frame.max.x, frame.max.y] {
                        assert!((edge * ppp - (edge * ppp).round()).abs() < 0.01, "{what}: {frame:?}'s edge {edge} on no whole pixel");
                    }
                    let kept = frame.min.x >= 16.0 - 0.01 && frame.max.x <= screen.max.x - 16.0 + 0.01 && frame.max.y <= screen.max.y - 16.0 + 0.01;
                    assert!(kept, "{what}: {frame:?} keeps 16 from the window's sides and foot, {screen:?}");
                    match held {
                        Some(top) => assert!(frame.min.y >= top - 0.01 && frame.min.y < top + 1.0 / ppp, "{what}: {frame:?} 4 under the band's row, {top}"),
                        None => assert!(frame.min.y >= 16.0 - 0.01, "{what}: {frame:?} 16 from the window's top"),
                    }
                }
                if *whole {
                    let room = (w, h);
                    match k {
                        0 => {
                            let frame = match room {
                                (100, 30) => edges(136.0, 82.0, 664.0, 398.0),
                                (100, 24) => edges(136.0, 34.0, 664.0, 350.0),
                                _ => edges(376.0, 242.0, 904.0, 558.0),
                            };
                            // Where §6's place falls between two pixels, on the
                            // nearer of them.
                            let off = (pass.sheet.frame.min - frame.min).abs().max_elem().max((pass.sheet.frame.max - frame.max).abs().max_elem());
                            assert!(off <= 0.5 / ppp + 0.01, "{what}: the six-row sheet at {:?}, §6's {frame:?}", pass.sheet.frame);
                        }
                        1 => {
                            let fit = match room {
                                (100, 30) => 11,
                                (100, 24) => 8,
                                _ => 23,
                            };
                            assert_eq!(pass.fit, fit, "{what}: the names on view");
                        }
                        2 => assert_eq!(pass.fit, if room == (100, 24) { 14 } else { 19 }, "{what}: the facts on view"),
                        _ => {}
                    }
                }
            }

            // Nothing painted meets a row the scrim spares.
            let mut spared = Vec::new();
            if *hints {
                spared.push(Rect { x: 0, y: h - 1, width: w, height: 1 });
            }
            if let Some((row, true)) = gui.peer_recs.band_row {
                spared.push(row);
            }
            if spared.is_empty() {
                continue;
            }
            // The layer's paint and the scrim's: what lands in a part of
            // neither the strip, the bar nor the frame, whose own paint
            // meets the band's row on a pixel the two share where a cell is
            // no whole number of them.
            let mut theirs = vec![stage.cells.rect(Rect { x: 0, y: 0, width: w, height: 1 })];
            theirs.extend(gui.chrome.bar.as_ref().map(|mark| stage.cells.rect(mark.layout.rect)));
            if let Some(mark) = gui.middle.mark.as_ref() {
                theirs.extend(mark.parts.all().map(|part| stage.cells.rect(part)));
            }
            let jobs = stage.ctx.tessellate(full.shapes, full.pixels_per_point);
            let jobs: Vec<_> = jobs.into_iter().filter(|job| smallest(job.clip_rect).is_some_and(|rect| !theirs.contains(&rect))).collect();
            let every: Vec<egui::Rect> = holes(&gui, stage.cells.grid).every.iter().map(|rect| stage.cells.hole(*rect)).collect();
            for job in crate::gui::window::panel::holed(jobs, &out.parts, &every) {
                let painted = match &job.primitive {
                    egui::epaint::Primitive::Mesh(mesh) => mesh.calc_bounds().intersect(job.clip_rect),
                    _ => job.clip_rect,
                };
                for row in &spared {
                    assert!(!painted.intersect(stage.cells.hole(*row)).is_positive(), "{what}: {painted:?} on the spared {row:?}");
                }
            }
        }
    }
}

/// Titles in kana, hanzi and hangul stand on the line's baseline as Latin
/// ones do, in every script the system has a face for (a script with no
/// face here is skipped): the sheet's title on its head's first row, a
/// playlist's name on its picker row and a song's on its Recently played
/// entry, the Latin letters after the script on the baseline the UI face
/// stands on by its capitals in the row, and the line's ink inside the row.
/// On its fallback face's own baseline such a line stood a point or more
/// off the words of any other line.
#[test]
fn kana_hanzi_and_hangul_titles_stand_on_the_heads_baseline() {
    use crate::gui::actions::SheetAction;
    use crate::tui::app::PlaylistNames;
    let _en = crate::setup::tests::in_locale("en");
    let stage = Stage::new();
    let ruler = egui::Context::default();
    crate::gui::window::panel::fonts_for_titles(&ruler);
    // What `read` says in the faces, over the stage's window.
    let measure = |read: &dyn Fn(&egui::Ui) -> f32| {
        let mut said = 0.0;
        let input = egui::RawInput { screen_rect: Some(stage.cells.points), ..Default::default() };
        let mut output = ruler.run_ui(input, |ui| said = read(ui));
        output.textures_delta.clear();
        said
    };
    // Where a line in `font` stands on its baseline by its capitals on `row`.
    let on_row = |row: egui::Rangef, font: egui::FontId| measure(&|ui| studio::caps_mid(ui, row, &font) + studio::centred_baseline(ui, font.size));
    // Where the text of `full` in `window` that begins with `words` has its
    // first Latin letter's baseline, and where its ink fell.
    let latin = |full: &egui::FullOutput, window: egui::Rect, words: &str| -> (f32, egui::Rect) {
        let found = full.shapes.iter().find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with(words) && window.contains(text.pos) => {
                let row = text.galley.rows.first()?;
                let glyph = row.row.glyphs.iter().find(|g| g.chr.is_ascii_alphanumeric())?;
                Some((text.pos.y + row.pos.y + glyph.pos.y, text.galley.mesh_bounds.translate(text.pos.to_vec2())))
            }
            _ => None,
        });
        found.unwrap_or_else(|| panic!("{words:?} drawn in {window:?}"))
    };
    let stands = |full: &egui::FullOutput, window: egui::Rect, words: &str, row: egui::Rangef, font: egui::FontId, what: &str| {
        let (baseline, ink) = latin(full, window, words);
        let on = on_row(row, font);
        assert!((baseline - on).abs() < 0.01, "{what}: {words:?} on {baseline}, the row's {on}");
        assert!(ink.min.y >= row.min - 0.01 && ink.max.y <= row.max + 0.01, "{what}: {words:?}'s ink {:?} in {row:?}", ink.y_range());
    };
    // The faces laid out once before they are asked.
    let _ = on_row(egui::Rangef::new(0.0, 20.0), studio::body(13.0));
    for script in ["\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6b4c}", "\u{4e2d}\u{6587}\u{6b4c}\u{66f2}", "\u{d55c}\u{ad6d}\u{c5b4}\u{b178}\u{b798}"] {
        if !ruler.fonts_mut(|fonts| fonts.has_glyphs(&studio::body(13.0), script)) {
            continue;
        }
        // The sheet of a queue item titled in the script.
        let title = format!("{script} Vela");
        let mut gui = frame_gui(3);
        gui.app.queue.items[0].track.metadata.title = Some(title.clone());
        gui.act(Act::QueueMore(0));
        for _ in 0..2 {
            stage.turn(&mut gui, Vec::new());
        }
        let (_, full) = stage.shot(&gui, Vec::new(), false);
        let geom = gui.actions.laid.as_ref().expect("the sheet's slot").geom.clone();
        let head = geom.head;
        stands(&full, geom.sheet.frame, &title, egui::Rangef::new(head.min.y, head.min.y + 20.0), studio::strong(16.0), "the sheet's title");

        // A playlist named in it, in the picker.
        let name = format!("{script} Mix");
        gui.act(Act::SheetVerb(SheetAction::AddPlaylist));
        gui.app.playlist_names = PlaylistNames::Listed(vec![name.clone()]);
        for _ in 0..2 {
            stage.turn(&mut gui, Vec::new());
        }
        let (_, full) = stage.shot(&gui, Vec::new(), false);
        let window = gui.actions.laid.as_ref().and_then(|laid| laid.geom.layer).expect("the picker's window");
        let top = window.inner.min.y + 40.0 + 28.0;
        stands(&full, window.frame, &name, egui::Rangef::new(top, top + 28.0), studio::body(14.0), "the picker's name");

        // A song played last titled in it, in Recently played.
        let mut gui = openers_gui(3);
        if let Some((_, Some(songs))) = gui.app.dj_recent.as_mut() {
            songs[0].metadata.title = Some(title.clone());
        }
        stage.turn(&mut gui, Vec::new());
        let chip = stage.pass(&gui, Vec::new()).recent_chip.expect("the chip");
        let _ = stage.press(&mut gui, chip.center(), egui::PointerButton::Primary);
        stage.turn(&mut gui, Vec::new());
        let (out, full) = stage.shot(&gui, Vec::new(), false);
        let frame = out.spots.iter().rev().find(|(_, act)| *act == Act::Guard).map(|(rect, _)| *rect).expect("the list's frame");
        let entry = egui::Rangef::new(frame.min.y + 2.0, frame.min.y + 30.0);
        stands(&full, frame, &title, entry, studio::body(13.0), "Recently played's song");
    }
}
